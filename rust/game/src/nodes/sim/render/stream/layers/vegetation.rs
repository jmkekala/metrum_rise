// SPDX-License-Identifier: GPL-3.0-or-later

//! Vegetation patches drawn through the streaming backend (`RENDER-32-E`, `docs/terrain.md`
//! "Streaming core"): a prepared patch product (`RENDER-32-C`/`-D`) installs as one unit, every
//! batch into a pooled slot, and draws exactly what `vegetation.gd`'s patch nodes drew: the
//! same buffers, meshes, materials, bounds, ranges, shadow settings and the canopy's
//! `hands_over` parameter, at the patch origin; impostors also in the water reflection's world,
//! as `water_reflection.gd` mirrored them; each impostor's shadow caster as a second instance on
//! the impostor's own `MultiMesh` (the node path gave it a copy of the same buffer).
//!
//! In the game the colour of the batches is drawn together by look over all patches ([`merged`],
//! `RENDER-158`); a batch's own instance then only casts.
//!
//! The residency ([`residency`], `RENDER-32-F`) keeps the wanted set, the tiers, the bands and
//! the staleness: it requests, forgets, shows, hides and frees patches by key, and takes the
//! install events this layer emits. The layer owns what follows the camera inside a patch: the
//! near canopy's detail level (the mesh on the buffer already written) and its branched shadow,
//! and each garden variant's mesh (merged, middle or far, `VEG-41`), each patch re-checked when
//! the camera has travelled as far as its nearest boundary ([`TravelBuckets`]). A garden tree's
//! far tier (round V41b) has a slot kind of its own and no detail choice.
//!
//! One version of a patch draws at a time: an install hides and releases the patch's previous
//! version in the same unit that shows the new one, so neither a hole nor two overlapping
//! versions are ever drawn. One grid draws over an area: a patch is kept hidden while a larger
//! one over it (its block's coarse patch, or the 128 m patch over a 64 m one, `RENDER-136`) is
//! installed and shown, and is shown in the same call that hides or frees that patch. Costs: an install is
//! `O(batches + instances)` (the buffer copy); show, hide and free `O(batches)`, a coarse patch's
//! `O(batches x subdivision²)`; the camera refresh `O(patches due + buckets passed)` on frames the
//! camera moved and zero otherwise; nothing allocates once the storage has grown.

use super::super::backend::{
    Drawn, RenderBackend, Role, Shadow, SlotId, SlotKind, SlotPool, capacity_class,
};
use super::super::rings::TravelBuckets;
use super::super::schedule::{Class, Clock, FrameBudget, UnitSource, predicted_us};
use super::super::status::LayerStatus;
use crate::nodes::sim::render::vegetation_product::godot_math::{Aabb, add3};
use crate::nodes::sim::render::vegetation_product::{
    Batch, GARDEN_END_VARIANT, HEDGE_VARIANTS, LOD_GARDEN_FAR, LOD_HEDGE_RUN, LOD_IMPOSTOR,
    LOD_NEAR, SCATTER_VARIANTS, VARIANT_COUNTS, VegetationProduct,
};
use crate::simulation::vegetation::edits::GARDEN_FIRST_VARIANT;
use merged::{MergedPlants, Planes, Shown};
use std::collections::HashMap;

type Map<K, V> = HashMap<K, V, foldhash::fast::FixedState>;

pub(crate) mod merged;
pub(crate) mod residency;

/// A vegetation patch key: grid column, row and subdivision (`vegetation.gd`'s `Vector3i`).
pub(crate) type PatchKey = [i32; 3];

const BUSH: u8 = 2;
const ROCK: u8 = 3;
/// Near levels registered per variant (full, reduced, both; one level species repeat theirs).
pub(crate) const NEAR_LEVELS: u32 = 3;
const NEAR_BUCKETS: u32 =
    (VARIANT_COUNTS[0] + VARIANT_COUNTS[1] + VARIANT_COUNTS[2] + VARIANT_COUNTS[3]) as u32;
/// Mesh index of the impostor quad; the near meshes come first, `bucket x NEAR_LEVELS + level`.
pub(crate) const IMPOSTOR_MESH: u32 = NEAR_BUCKETS * NEAR_LEVELS;
/// Mesh index of the distant hedge run.
pub(crate) const HEDGE_RUN_MESH: u32 = IMPOSTOR_MESH + 1;
/// Mesh index of the first garden variant's far tier (`VEG-41` round V41b), one a garden variant
/// in variant order (a shrub's or a reserved slot's has no surface).
pub(crate) const GARDEN_FAR_MESH: u32 = HEDGE_RUN_MESH + 1;
/// Meshes the catalogue registers.
pub(crate) const MESH_COUNT: usize =
    GARDEN_FAR_MESH as usize + GARDEN_END_VARIANT - GARDEN_FIRST_VARIANT as usize;
/// Materials the catalogue registers: the impostor material per canopy species, then its shadow
/// caster material.
pub(crate) const MATERIAL_COUNT: usize = 4;
const SHADOW_MATERIAL: u32 = 2;
/// The instance parameter index of `hands_over`.
pub(crate) const HANDS_OVER: u32 = 0;
/// Its value on a canopy stand-in ([`stand_canopy_in`]): the reduced level casts at any distance.
const CASTS_REDUCED: f32 = 2.0;
/// The near canopy's detail levels (`vegetation.gd`'s `DETAIL_*`).
pub(crate) const DETAIL_FULL: u8 = 0;
const DETAIL_REDUCED: u8 = 1;
const DETAIL_BLEND: u8 = 2;
/// The distance within which a hedge can cast with its middle level: a little past the end of
/// `TreeSpecies.HEDGE_SHADOW_SWITCH_M`'s, which hedge.gdshader decides by, module by module.
const HEDGE_SHADOW_M: f64 = 18.0;
// Install events: key, serial, plants drawn, install time.
const EVENT_LANES: usize = 6;
// Predicted backend calls of one batch's install (fill, draw, the reflection or caster).
const CALLS_PER_BATCH: usize = 12;
// Travel per bucket of the detail and branched shadow checks, metres.
const DETAIL_BUCKET_M: f64 = 4.0;
// What a margin to a detail or shadow boundary gives up for single precision distances.
const DETAIL_SLACK_M: f64 = 0.01;

/// The renderer's draw rules the layer applies (`vegetation.gd`, `tree_species.gd`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct VegetationRules {
    /// Where the near canopy hands over to its reduced level (`near_detail_m`).
    pub(crate) near_detail_m: f64,
    /// The width of that handover (`TREE_DETAIL_FADE_M`).
    pub(crate) detail_fade_m: f64,
    /// Within this of the camera the branched canopy casts (`TREE_SHADOW_HANDOVER_M`).
    pub(crate) shadow_handover_m: f64,
    /// The first garden plant variant of the bush species, which casts (`LANDSCAPE_FIRST_VARIANT`).
    pub(crate) landscape_first_variant: u8,
}

/// The garden plants' draw rules (`VEG-41`), packed after [`VegetationRules`]' lanes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GardenRules {
    /// The first garden plant variant of the bush species (`GARDEN_FIRST_VARIANT`; `u8::MAX`:
    /// none).
    pub(crate) first_variant: u8,
    /// Per garden variant from the first, the distance past which each of its plants draws its
    /// last tier alone (`TreeSpecies.garden_near_reach_m`): a patch whose garden plants all stand
    /// farther draws the variant's far mesh. Unused entries are zero.
    pub(crate) reach_m: [f64; GARDEN_VARIANTS_MAX],
    /// Per garden variant, the distance past which each of its plants draws only its two last
    /// tiers (`TreeSpecies.garden_middle_m`, round V41b): a patch whose garden plants all stand
    /// farther, and one can stand nearer than the reach, draws the variant's middle mesh. Zero: no
    /// middle mesh (a shrub).
    pub(crate) middle_m: [f64; GARDEN_VARIANTS_MAX],
    /// The same pair (reach, middle) per scattered variant ([`SCATTER_VARIANTS`]), whose pack
    /// models merge three levels as the garden's tiers. Zeros, one mesh at every distance, until
    /// [`VegetationLayer::set_scatter_detail`].
    pub(crate) scatter_m: [(f64, f64); 2],
    /// The same pair for the hedge's models ([`HEDGE_VARIANTS`]), set with them.
    pub(crate) hedge_m: (f64, f64),
}

/// Garden variants the rules can carry a detail distance for.
pub(crate) const GARDEN_VARIANTS_MAX: usize = 16;

impl Default for GardenRules {
    fn default() -> Self {
        Self {
            first_variant: u8::MAX,
            reach_m: [0.0; GARDEN_VARIANTS_MAX],
            middle_m: [0.0; GARDEN_VARIANTS_MAX],
            scatter_m: [(0.0, 0.0); 2],
            hedge_m: (0.0, 0.0),
        }
    }
}

impl GardenRules {
    /// The bridge's packing after [`VegetationRules`]' four lanes: nothing without garden
    /// plants, else their first variant and two detail distances each, the reach and the middle
    /// mesh's distance. `None` when malformed.
    pub(crate) fn from_lanes(lanes: &[f64]) -> Option<Self> {
        let mut rules = Self::default();
        match lanes.get(4..)? {
            [] => {}
            [first, pairs @ ..] if pairs.len() % 2 == 0 && pairs.len() <= 2 * GARDEN_VARIANTS_MAX => {
                for (index, pair) in pairs.as_chunks::<2>().0.iter().enumerate() {
                    rules.reach_m[index] = pair[0];
                    rules.middle_m[index] = pair[1];
                }
                rules.first_variant = *first as u8;
            }
            _ => return None,
        }
        Some(rules)
    }

    // The detail distances (reach, middle) of a garden, scattered or hedge variant, or `None` for
    // every other batch.
    fn reach(&self, species: u8, variant: u8) -> Option<(f64, f64)> {
        if species != BUSH {
            return None;
        }
        if is_scatter(variant) {
            let pair = self.scatter_m[usize::from(variant) - SCATTER_VARIANTS.start];
            return (pair.0 > 0.0).then_some(pair);
        }
        if is_hedge(variant) {
            return (self.hedge_m.0 > 0.0).then_some(self.hedge_m);
        }
        let index = usize::from(variant.checked_sub(self.first_variant)?);
        Some((*self.reach_m.get(index)?, self.middle_m[index]))
    }

    // Whether a batch casts through a stand-in ([`InstalledBatch::stand_in`]): the hedge, whose
    // leaves need no shadow each. Its full level cast 5 ms of a frame in a street of houses.
    fn casts_apart(&self, species: u8, variant: u8, lod: u8) -> bool {
        lod == LOD_NEAR && species == BUSH && is_hedge(variant) && self.hedge_m.0 > 0.0
    }
}

fn is_scatter(variant: u8) -> bool {
    SCATTER_VARIANTS.contains(&usize::from(variant))
}

fn is_hedge(variant: u8) -> bool {
    HEDGE_VARIANTS.contains(&usize::from(variant))
}

impl VegetationRules {
    /// The bridge's packing: near detail, detail fade, shadow handover and first landscape variant
    /// ([`GardenRules`] follow).
    pub(crate) fn from_lanes(lanes: &[f64]) -> Option<Self> {
        let [near_detail_m, detail_fade_m, shadow_handover_m, landscape] =
            *lanes.first_chunk::<4>()?;
        Some(Self {
            near_detail_m,
            detail_fade_m,
            shadow_handover_m,
            landscape_first_variant: landscape as u8,
        })
    }
}

/// A prepared product with where its patch stands.
pub(crate) struct Delivery {
    /// The patch.
    pub(crate) key: PatchKey,
    /// Its request serial.
    pub(crate) serial: u64,
    /// The product.
    pub(crate) product: VegetationProduct,
    /// The patch's minimum corner, world metres.
    pub(crate) origin: [f32; 2],
    /// The patch's side, metres.
    pub(crate) span: f32,
}

// A delivered product waiting for its install, with its place in the order.
struct Pending {
    delivery: Delivery,
    class: Class,
    distance_sq: f64,
    // The heights its batches' bounds reach, for the frustum test.
    heights: [f32; 2],
    installed: bool,
    // The process frame it was delivered in (`VEG-35`: its wait for the install).
    delivered: u64,
    // This frame's residency keeps it wanted (`VEG-35` R1b): the cursor's units take only these.
    kept: bool,
}

/// What the vegetation's installs waited and cost (`VEG-35` R0): counters only, they never decide.
/// A wait is counted in process frames from the product's delivery to its install.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct InstallWaits {
    /// Installs.
    pub(crate) installs: u64,
    /// Their waits summed, frames.
    pub(crate) wait_frames_sum: u64,
    /// The longest wait, frames.
    pub(crate) wait_frames_max: u64,
    /// Installs that waited more than [`WAIT_BAR_FRAMES`].
    pub(crate) waited_over_bar: u64,
    /// Installs by the [`Class`] of the pass that installed them, in `Class` order.
    pub(crate) by_class: [u64; CLASSES],
    /// Passes that ended with a hole product waiting and no install.
    pub(crate) stalled_passes: u64,
    /// The installs' predicted cost, microseconds.
    pub(crate) predicted_us: f64,
    /// Their measured time, microseconds.
    pub(crate) measured_us: f64,
}

/// The install classes counted ([`Class`]'s variants).
pub(crate) const CLASSES: usize = 5;
/// `VEG-35`'s bar: a product waits at most this many frames from delivery to install.
pub(crate) const WAIT_BAR_FRAMES: u64 = 5;

impl InstallWaits {
    fn add_install(&mut self, wait: u64, class: Class, predicted_us: f64, measured_us: f64) {
        self.installs += 1;
        self.wait_frames_sum += wait;
        self.wait_frames_max = self.wait_frames_max.max(wait);
        self.waited_over_bar += u64::from(wait > WAIT_BAR_FRAMES);
        self.by_class[class as usize] += 1;
        self.predicted_us += predicted_us;
        self.measured_us += measured_us;
    }
}

/// One batch of an installed patch.
#[derive(Clone, Copy, Debug)]
pub(crate) struct InstalledBatch {
    /// The batch's slot.
    pub(crate) slot: SlotId,
    /// Species, level and variant of the batch.
    pub(crate) species: u8,
    /// Level code.
    pub(crate) lod: u8,
    /// Variant.
    pub(crate) variant: u8,
    /// Instances drawn.
    pub(crate) count: u32,
    /// Whether the slot's caster instance is the batch's shadow caster.
    pub(crate) caster: bool,
    /// The near mesh level it draws ([`DETAIL_FULL`], or a garden variant's middle or far mesh).
    pub(crate) detail: u8,
    /// Whether it only casts, the same rows on a coarser mesh: for the hedge batch before it
    /// ([`stand_in_detail`]; hedge.gdshader draws one level alone in the shadow pass), or for a
    /// canopy batch ([`stand_canopy_in`]).
    pub(crate) stand_in: bool,
}

impl InstalledBatch {
    // Whether it draws branched canopy trees.
    fn is_canopy(&self) -> bool {
        self.lod == LOD_NEAR && self.species < BUSH && !self.stand_in
    }
}

/// An installed version of a patch.
pub(crate) struct Installed {
    /// The request it came from.
    pub(crate) serial: u64,
    /// Shown by the residency (hidden: kept for a camera moving back). A fine patch draws only
    /// while no coarse patch of its block is shown as well.
    pub(crate) visible: bool,
    /// Its batches in the product's order.
    pub(crate) batches: Vec<InstalledBatch>,
    /// World box of the canopy tree origins.
    pub(crate) canopy_box: Aabb,
    /// Whether the patch has a shadow caster.
    pub(crate) has_caster: bool,
    /// Whether it holds near canopy batches.
    pub(crate) near_canopy: bool,
    /// The near canopy's level.
    pub(crate) detail: u8,
    /// Whether its branched canopy casts.
    pub(crate) branched: bool,
    /// Whether that canopy casts through stand-ins ([`stand_canopy_in`]).
    pub(crate) apart: bool,
    /// World box of its garden plant origins (`VEG-41`), empty without any: each garden
    /// variant's batch draws its merged tiers while a plant in it can be nearer than the
    /// variant's detail distance, its last tier alone beyond.
    pub(crate) garden_box: Aabb,
    /// The same box of its scattered junipers and saplings.
    pub(crate) scatter_box: Aabb,
    /// The same box of its hedge modules.
    pub(crate) hedge_box: Aabb,
    /// Whether it holds near garden batches, or scattered or hedge ones with levels of their own.
    pub(crate) garden: bool,
    origin: [f32; 2],
    // The install's number, from one: a slot and a stamp name one content.
    stamp: u64,
    // The terrain hides the patch from the camera (`RENDER-112`): its instances that cast no
    // shadow of their own draw nothing. And the world box of all it draws.
    hidden: bool,
    bounds: Option<[[f32; 3]; 2]>,
}

impl Installed {
    // The box a garden, scattered or hedge variant's mesh choice measures.
    fn detail_box(&self, variant: u8) -> Aabb {
        if is_scatter(variant) {
            self.scatter_box
        } else if is_hedge(variant) {
            self.hedge_box
        } else {
            self.garden_box
        }
    }

    // Whether its meshes or shadows follow the camera (the travel buckets keep it).
    fn follows_camera(&self) -> bool {
        self.near_canopy || self.garden
    }
}

/// The vegetation layer: installed patches, the products waiting and the slots they draw with.
pub(crate) struct VegetationLayer {
    rules: Option<VegetationRules>,
    garden: GardenRules,
    pool: SlotPool,
    merged: MergedPlants,
    // Every catalogue mesh's bounds, for the batches whose product states none; empty: unknown.
    mesh_bounds: Vec<Aabb>,
    stamps: u64,
    installed: Map<PatchKey, Installed>,
    pending: Vec<Pending>,
    // Products installed or dropped, for their storage to go back to the jobs.
    spent: Vec<VegetationProduct>,
    // Installed products, for the residency to keep as its patch's retained product
    // (`RENDER-32-N`) or return as spent.
    retained: Vec<Delivery>,
    spare_batches: Vec<Vec<InstalledBatch>>,
    events: Vec<i64>,
    enabled: bool,
    cast_shadows: bool,
    camera: Option<[f32; 3]>,
    refreshed: Option<[f32; 3]>,
    // Shown near canopy patches by the travel at which their detail or shadow can next change.
    detail_due: TravelBuckets<PatchKey>,
    due: Vec<PatchKey>,
    subdivision: i32,
    status: LayerStatus,
    // The process frame of the current pass, its installs so far, and the installs' waits since
    // setup, this frame and since the last take (`VEG-35` R0).
    frame: u64,
    pass_installs: usize,
    // The cursor of the frame's patch units (`VEG-35` R1): the next waiting product in the
    // order, whether the budget closed it for the pass, and whether it ran this pass (the pass's
    // later `install` keeps its slot-limit count).
    cursor: usize,
    cursor_closed: bool,
    units_ran: bool,
    waits_total: InstallWaits,
    waits_frame: InstallWaits,
    waits_window: InstallWaits,
}

/// Slots the vegetation may hold. A canopy instance that hands over takes instance uniform
/// entries of the engine's global shader buffer: 16 an instance (Godot's per-instance uniform
/// limit, as the engine reserves them; not re-read in the engine source), of the
/// `limits/global_shader_variables/buffer_size` entries `godot/project.godot` sets (1,048,576), so
/// 65,536 instances in all. 6,144 slots of at most three instances (main, caster, reflection)
/// take at most 294,912 entries, 28 % of the buffer; a forest hill holds about 2,100 slots on the
/// 64 m grid. If the limit binds (`status.blocked`), the
/// slots are the bound, not the buffer.
pub(crate) const SLOT_LIMIT: usize = 6144;
/// Spare slots kept for reuse.
pub(crate) const SPARE_LIMIT: usize = 1536;

impl VegetationLayer {
    /// An empty layer whose pool holds at most `limit` slots, `spare_limit` of them spare.
    pub(crate) fn new(limit: usize, spare_limit: usize) -> Self {
        Self {
            rules: None,
            garden: GardenRules::default(),
            pool: SlotPool::new(limit, spare_limit),
            merged: MergedPlants::default(),
            mesh_bounds: Vec::new(),
            stamps: 0,
            installed: Map::default(),
            pending: Vec::new(),
            spent: Vec::new(),
            retained: Vec::new(),
            spare_batches: Vec::new(),
            events: Vec::new(),
            enabled: true,
            cast_shadows: true,
            camera: None,
            refreshed: None,
            detail_due: TravelBuckets::new(DETAIL_BUCKET_M),
            due: Vec::new(),
            subdivision: 1,
            status: LayerStatus::default(),
            frame: 0,
            pass_installs: 0,
            cursor: 0,
            cursor_closed: false,
            units_ran: false,
            waits_total: InstallWaits::default(),
            waits_frame: InstallWaits::default(),
            waits_window: InstallWaits::default(),
        }
    }

    /// Starts a pass of process frame `frame` (`VEG-35` R0's counters): a new frame starts the
    /// frame's counts. `O(1)`.
    pub(crate) fn begin_pass(&mut self, frame: u64) {
        if frame != self.frame {
            self.waits_frame = InstallWaits::default();
        }
        self.frame = frame;
        self.pass_installs = 0;
    }

    /// Ends a pass: one stalled pass when a hole product still waits and the pass installed
    /// nothing (by the classes of the pass's last order). `O(pending)`.
    pub(crate) fn end_pass(&mut self) {
        if self.pass_installs == 0 && self.holes_waiting() {
            for waits in [&mut self.waits_total, &mut self.waits_frame, &mut self.waits_window] {
                waits.stalled_passes += 1;
            }
        }
    }

    /// The installs' waits and costs since setup and in this frame.
    pub(crate) fn install_waits(&self) -> [InstallWaits; 2] {
        [self.waits_total, self.waits_frame]
    }

    /// The installs' waits and costs since the last call, then starts over (the stream
    /// benchmark's samples).
    pub(crate) fn take_install_waits(&mut self) -> InstallWaits {
        std::mem::take(&mut self.waits_window)
    }

    /// Sets the draw rules; nothing installs before them.
    pub(crate) fn set_rules(&mut self, rules: VegetationRules) {
        self.rules = Some(rules);
    }

    /// Sets every catalogue mesh's bounds, by mesh index: a batch whose product states no bounds
    /// then draws with its plants' own, as the engine would have measured them, so it can merge
    /// with its look and the terrain can hide its patch. Patches installed later follow them.
    pub(crate) fn set_mesh_bounds(&mut self, bounds: Vec<Aabb>) {
        self.mesh_bounds = bounds;
    }

    // The bounds a batch's product states, or its rows' through its mesh: of every near level's,
    // since the mesh follows the camera. Zero size when neither is known. `O(instances)`.
    fn batch_bounds(&self, batch: &Batch, mesh: u32, rows: &[f32]) -> Aabb {
        if !batch.shared_bounds.is_zero_size() || batch.lod == LOD_IMPOSTOR {
            return batch.shared_bounds;
        }
        let (first, levels) = if mesh < IMPOSTOR_MESH {
            (mesh - mesh % NEAR_LEVELS, NEAR_LEVELS)
        } else {
            (mesh, 1)
        };
        (self.mesh_bounds.get(first as usize..(first + levels) as usize))
            .and_then(|levels| levels.iter().copied().reduce(|all, level| all.merge(&level)))
            .map_or_else(Aabb::default, |all| all.through_instances(rows, batch.count as usize))
    }

    /// Sets the garden plants' rules (`VEG-41`); none until called.
    pub(crate) fn set_garden_rules(&mut self, garden: GardenRules) {
        self.garden = garden;
    }

    /// Sets the scattered variants' and the hedge's detail distances, (reach, middle) each, after
    /// the garden's rules. Patches installed later follow them.
    pub(crate) fn set_scatter_detail(&mut self, scatter_m: [(f64, f64); 2], hedge_m: (f64, f64)) {
        self.garden.scatter_m = scatter_m;
        self.garden.hedge_m = hedge_m;
    }

    /// Gives reused slots fresh storage (motion vectors drawn).
    pub(crate) fn set_fresh_buffers(&mut self, fresh: bool) {
        self.pool.set_fresh(fresh);
        self.merged.set_fresh(fresh);
    }

    /// Draws the near plants of all patches together by look (`RENDER-158`, [`merged`]) or, as
    /// at the start, each batch by itself. `O(batches)` on a change.
    pub(crate) fn set_merging(&mut self, backend: &mut impl RenderBackend, on: bool) {
        if self.merged.is_on() == on {
            return;
        }
        self.merged.set_on(on);
        let keys: Vec<PatchKey> = self.installed.keys().copied().collect();
        for key in keys {
            if let Some(patch) = self.installed.remove(&key) {
                self.apply_shadows(backend, key, &patch);
                self.apply_visibility(backend, key, &patch);
                self.installed.insert(key, patch);
            }
        }
        self.redraw_reflections(backend);
    }

    /// Draws the merged plants for the camera's frustum and eye (`None`: everything), after the
    /// frame's last install ([`merged`] states the costs).
    pub(crate) fn draw_merged(
        &mut self,
        backend: &mut impl RenderBackend,
        view: Option<(Planes, [f32; 3])>,
    ) {
        if !self.merged.is_on() && self.merged.pool().live() == 0 {
            return;
        }
        let mut merged = std::mem::take(&mut self.merged);
        let on = merged.is_on();
        let (all, mut changed) = merged.take_changed();
        if all {
            changed.extend(self.installed.keys());
        }
        if all || !changed.is_empty() {
            let shown = changed.iter().flat_map(|key| self.merging(on, *key));
            merged.list(backend, &self.pool, all, &changed, shown);
        }
        merged.give_back(changed);
        merged.draw(backend, &self.pool, view);
        self.merged = merged;
    }

    // A patch's batches whose colour merges while it is shown.
    fn merging(&self, on: bool, key: PatchKey) -> impl Iterator<Item = Shown> {
        (self.installed.get(&key).into_iter())
            .filter(move |patch| {
                on && self.enabled && patch.visible && !self.covered(key)
            })
            .flat_map(move |patch| {
                (patch.batches.iter())
                    .filter(|batch| self.may_merge(batch))
                    .map(move |batch| Shown {
                        key,
                        slot: batch.slot,
                        stamp: patch.stamp,
                        impostor: batch.lod == LOD_IMPOSTOR,
                        hidden: patch.hidden,
                    })
                    .filter(|shown| shown.impostor || !shown.hidden)
            })
    }

    /// The merged plants, for inspection.
    pub(crate) fn merged(&self) -> &MergedPlants {
        &self.merged
    }

    // Whether a batch is of the kind that merges: a drawn batch of meshes with bounds.
    fn may_merge(&self, batch: &InstalledBatch) -> bool {
        !batch.stand_in
            && (self.pool.slot(batch.slot).drawn(Role::Main)).is_some_and(|drawn| !drawn.aabb.is_zero_size())
    }

    // Whether a batch's colour is drawn with its look, its own instance only casting.
    fn merges(&self, batch: &InstalledBatch) -> bool {
        self.merged.is_on() && self.may_merge(batch)
    }

    /// The camera the detail and shadow choices measure from (`None`: no camera, every patch
    /// takes its nearest choices, as `vegetation.gd` did headless).
    pub(crate) fn set_camera(&mut self, camera: Option<[f32; 3]>) {
        self.camera = camera;
    }

    /// Takes a prepared product: it waits for its install, replacing a waiting one of its patch.
    pub(crate) fn deliver(&mut self, delivery: Delivery) {
        if let Some(old) = self.forget(delivery.key) {
            self.spent.push(old.product);
        }
        let heights = product_heights(&delivery.product);
        self.pending.push(Pending {
            delivery,
            class: Class::Hole,
            distance_sq: 0.0,
            heights,
            installed: false,
            delivered: self.frame,
            kept: false,
        });
    }

    /// Takes back a waiting product of `key` (its request was superseded or cancelled), for the
    /// residency to hold again or spend. `O(pending)`.
    #[must_use]
    pub(crate) fn forget(&mut self, key: PatchKey) -> Option<Delivery> {
        let at = self
            .pending
            .iter()
            .position(|pending| pending.delivery.key == key)?;
        Some(self.pending.swap_remove(at).delivery)
    }

    /// Products whose storage can go back to the jobs.
    pub(crate) fn take_spent(&mut self) -> impl Iterator<Item = VegetationProduct> + '_ {
        self.spent.drain(..)
    }

    /// The products installed since the last call, with their keys and serials (`RENDER-32-N`:
    /// the residency keeps them for a patch that leaves and comes back, or returns them as spent).
    pub(crate) fn take_retained(&mut self) -> std::vec::Drain<'_, Delivery> {
        self.retained.drain(..)
    }

    /// The install events since the last call, six lanes each.
    pub(crate) fn events(&self) -> &[i64] {
        &self.events
    }

    /// Forgets the events read.
    pub(crate) fn clear_events(&mut self) {
        self.events.clear();
    }

    /// Whether `key` has an installed version that draws.
    pub(crate) fn is_drawn(&self, key: PatchKey) -> bool {
        self.installed
            .get(&key)
            .is_some_and(|patch| patch.visible && !self.covered(key))
    }

    // Whether a larger patch over `key`'s area is installed and shown.
    fn covered(&self, key: PatchKey) -> bool {
        std::iter::once(1)
            .chain(inner_grids(self.subdivision))
            .filter(|divisor| *divisor < key[2] && key[2] % divisor == 0)
            .any(|divisor| self.shown(patch_over(key, divisor)))
    }

    fn shown(&self, key: PatchKey) -> bool {
        self.installed.get(&key).is_some_and(|patch| patch.visible)
    }

    // Applies the visibility of every installed smaller patch over `key`'s area (its cover moved).
    // `O(subdivision²)`.
    fn apply_under(&mut self, backend: &mut impl RenderBackend, key: PatchKey) {
        for divisor in inner_grids(self.subdivision).filter(|divisor| *divisor > key[2]) {
            for under in patches_under(key, divisor) {
                if let Some(patch) = self.installed.remove(&under) {
                    self.apply_visibility(backend, under, &patch);
                    self.installed.insert(under, patch);
                }
            }
        }
    }

    /// The stream benchmark's drawn probe (`RENDER-32-N`): whether `key` draws, whether another
    /// grid draws over its area (a larger patch over it, smaller stand-ins under it)
    /// and whether a product of it waits for its install. `O(pending + subdivision²)`.
    pub(crate) fn probe_state(&self, key: PatchKey) -> (bool, bool, bool) {
        let covered = self.covered(key)
            || inner_grids(self.subdivision)
                .filter(|divisor| *divisor > key[2])
                .any(|divisor| patches_under(key, divisor).any(|under| self.shown(under)));
        let ready = self.pending.iter().any(|pending| pending.delivery.key == key && !pending.installed);
        (self.is_drawn(key), covered, ready)
    }

    /// The finest grid's subdivision, which names the grids under a coarse patch ([`inner_grids`]).
    pub(crate) fn set_subdivision(&mut self, subdivision: i32) {
        self.subdivision = subdivision;
    }

    /// An installed patch.
    pub(crate) fn installed(&self, key: PatchKey) -> Option<&Installed> {
        self.installed.get(&key)
    }

    /// The capacities of the layer's storage, which a steady frame must leave unchanged (tests).
    #[cfg(test)]
    pub(crate) fn footprint(&self) -> Vec<usize> {
        let mut out = vec![
            self.installed.capacity(),
            self.pending.capacity(),
            self.spent.capacity(),
            self.spare_batches.capacity(),
            self.events.capacity(),
        ];
        let mut batches: Vec<usize> = self.spare_batches.iter().map(Vec::capacity).collect();
        batches.extend(
            self.installed
                .values()
                .map(|patch| patch.batches.capacity()),
        );
        batches.sort_unstable();
        out.extend(batches);
        out.extend(self.pool.footprint());
        out
    }

    /// The slot pool, for inspection.
    pub(crate) fn pool(&self) -> &SlotPool {
        &self.pool
    }

    /// Whether a waiting product would fill a hole (`RENDER-32-Q`: the ledger's reserve), by the
    /// classes of the last install pass. `O(pending)`.
    pub(crate) fn holes_waiting(&self) -> bool {
        self.pending.iter().any(|pending| pending.class <= Class::Hole)
    }

    /// Products waiting.
    pub(crate) fn pending(&self) -> usize {
        self.pending.len()
    }

    /// The layer's status, this frame's spend included.
    pub(crate) fn status(&self) -> LayerStatus {
        let (created, freed) = self.pool.churn();
        LayerStatus {
            installed: self.installed.len(),
            visible: self
                .installed
                .keys()
                .filter(|key| self.is_drawn(**key))
                .count(),
            pending: self.pending.len(),
            slots_live: self.pool.live(),
            slots_spare: self.pool.spares(),
            slots_created: created,
            slots_freed: freed,
            ..self.status
        }
    }

    /// Shows or hides an installed patch. `O(batches)`.
    pub(crate) fn set_visible(
        &mut self,
        backend: &mut impl RenderBackend,
        key: PatchKey,
        visible: bool,
    ) {
        let Some(mut patch) = self.installed.remove(&key) else {
            return;
        };
        if patch.visible == visible {
            self.installed.insert(key, patch);
            return;
        }
        patch.visible = visible;
        if visible {
            self.refresh_patch(backend, key, &mut patch);
        } else {
            self.detail_due.remove(key);
        }
        self.apply_visibility(backend, key, &patch);
        self.installed.insert(key, patch);
        self.apply_under(backend, key);
    }

    /// Asks `hides` of every installed patch whether the terrain hides it from the camera
    /// (`RENDER-112`): its world box and whether it is hidden now. A hidden patch keeps its shadow
    /// casters, whose shadows may fall in sight, and its reflections. `O(patches)`, and `O(batches)`
    /// a patch that changes.
    pub(crate) fn set_hidden(
        &mut self,
        backend: &mut impl RenderBackend,
        hides: impl Fn([f32; 3], [f32; 3], bool) -> bool,
    ) {
        let changed: Vec<PatchKey> = self
            .installed
            .iter()
            .filter(|(_, patch)| {
                patch
                    .bounds
                    .is_some_and(|[low, high]| hides(low, high, patch.hidden) != patch.hidden)
            })
            .map(|(key, _)| *key)
            .collect();
        for key in changed {
            if let Some(mut patch) = self.installed.remove(&key) {
                patch.hidden = !patch.hidden;
                self.apply_visibility(backend, key, &patch);
                self.installed.insert(key, patch);
            }
        }
    }

    /// Frees an installed patch's slots back to the pool. `O(batches)`.
    pub(crate) fn free(&mut self, backend: &mut impl RenderBackend, key: PatchKey) {
        if let Some(patch) = self.installed.remove(&key) {
            self.detail_due.remove(key);
            self.release(backend, patch);
            self.merged.mark_changed(key);
            self.apply_under(backend, key);
        }
    }

    /// Frees everything and drops what waits (a renderer reset).
    pub(crate) fn clear(&mut self, backend: &mut impl RenderBackend) {
        for (_, patch) in self.installed.drain() {
            self.spare_batches.push(patch.batches);
        }
        for pending in self.pending.drain(..) {
            self.spent.push(pending.delivery.product);
        }
        self.spent.extend(self.retained.drain(..).map(|delivery| delivery.product));
        self.pool.clear(backend);
        self.merged.clear(backend);
        self.events.clear();
        self.detail_due.clear();
        self.refreshed = None;
    }

    /// Shows or hides the whole layer (`vegetation.gd`'s `enabled`).
    pub(crate) fn set_enabled(&mut self, backend: &mut impl RenderBackend, enabled: bool) {
        if self.enabled == enabled {
            return;
        }
        self.enabled = enabled;
        let keys: Vec<PatchKey> = self.installed.keys().copied().collect();
        for key in keys {
            if let Some(patch) = self.installed.remove(&key) {
                self.apply_visibility(backend, key, &patch);
                self.installed.insert(key, patch);
            }
        }
    }

    /// The runtime shadow toggle: every installed patch's shadow settings again, the branched
    /// canopy chosen anew (`set_cast_shadows`).
    pub(crate) fn set_cast_shadows(&mut self, backend: &mut impl RenderBackend, cast: bool) {
        self.cast_shadows = cast;
        let keys: Vec<PatchKey> = self.installed.keys().copied().collect();
        for key in keys {
            let Some(mut patch) = self.installed.remove(&key) else {
                continue;
            };
            patch.branched = self.branched_wanted(&patch);
            stand_canopy_in(&mut self.pool, backend, &mut patch);
            self.apply_shadows(backend, key, &patch);
            self.apply_visibility(backend, key, &patch);
            if patch.visible {
                self.bucket_detail(key, &patch);
            }
            self.installed.insert(key, patch);
        }
    }

    /// Drops the reflection instances (the reflection's world went or changed); impostors take
    /// new ones in the world registered next ([`Self::redraw_reflections`]).
    pub(crate) fn drop_reflections(&mut self, backend: &mut impl RenderBackend) {
        self.pool.drop_reflections(backend);
        self.merged.drop_reflections(backend);
    }

    /// Draws every installed impostor in the reflection's world.
    pub(crate) fn redraw_reflections(&mut self, backend: &mut impl RenderBackend) {
        for (key, patch) in &self.installed {
            let shown = self.enabled && patch.visible && !self.covered(*key);
            for batch in &patch.batches {
                if batch.lod == LOD_IMPOSTOR && !self.merges(batch) {
                    let main = self.pool.slot(batch.slot).drawn(Role::Main).expect("drawn");
                    let reflection = reflection_drawn(&main, shown);
                    self.pool
                        .draw(backend, batch.slot, Role::Reflection, reflection);
                }
            }
        }
    }

    /// Moves the near canopy's detail level and branched shadow with the camera on frames it
    /// moved: the shown patches whose nearest boundary the camera's travel reached (all of them
    /// when a camera appears or goes). Returns the patches visited: `O(patches due + buckets
    /// passed)`, zero when the camera did not move.
    pub(crate) fn refresh(&mut self, backend: &mut impl RenderBackend) -> usize {
        if self.camera == self.refreshed {
            return 0;
        }
        let moved = match (self.refreshed, self.camera) {
            (Some(from), Some(to)) => Some(eye_travel(from, to)),
            _ => None,
        };
        self.refreshed = self.camera;
        let mut due = std::mem::take(&mut self.due);
        due.clear();
        match moved {
            Some(moved) => {
                self.detail_due.advance(moved, &mut due);
            }
            None => due.extend(
                self.installed
                    .iter()
                    .filter(|(_, patch)| patch.visible && patch.follows_camera())
                    .map(|(key, _)| *key),
            ),
        }
        let visited = due.len();
        for &key in &due {
            if let Some(mut patch) = self.installed.remove(&key) {
                self.refresh_patch(backend, key, &mut patch);
                self.installed.insert(key, patch);
            }
        }
        due.clear();
        self.due = due;
        visited
    }

    // A shown patch's detail and shadow at the camera, and its next check.
    fn refresh_patch(&mut self, backend: &mut impl RenderBackend, key: PatchKey, patch: &mut Installed) {
        if patch.near_canopy {
            let (branched, detail) = (patch.branched, patch.detail);
            refresh_one(
                &mut self.pool,
                backend,
                self.rules,
                self.camera,
                self.cast_shadows,
                patch,
            );
            if branched != patch.branched {
                self.apply_shadows(backend, key, patch);
            }
            if detail != patch.detail {
                self.merged.mark_changed(key);
            }
        }
        if patch.garden && refresh_garden(&mut self.pool, backend, &self.garden, self.camera, patch) {
            self.merged.mark_changed(key);
        }
        if patch.follows_camera() {
            self.bucket_detail(key, patch);
        }
    }

    // Waits a shown near canopy patch for the travel at which its detail or shadow can change.
    fn bucket_detail(&mut self, key: PatchKey, patch: &Installed) {
        if !patch.follows_camera() {
            return;
        }
        let margin = match (self.rules, self.camera) {
            (Some(rules), Some(camera)) => {
                let canopy = if patch.near_canopy {
                    detail_margin(&rules, camera, self.cast_shadows, patch)
                } else {
                    f64::INFINITY
                };
                canopy.min(garden_margin(&self.garden, camera, patch)) - DETAIL_SLACK_M
            }
            // Without a camera nothing moves; a camera appearing refreshes every patch.
            _ => f64::INFINITY,
        };
        if margin.is_finite() {
            self.detail_due.put(key, margin);
        } else {
            self.detail_due.remove(key);
        }
    }

    /// Installs waiting products within the frame's budget (all of them when `unlimited`), in
    /// class order, nearest first, then by key; `in_view` places a patch's box (x, z of its
    /// square and the heights of its bounds) in the view. Returns the installs. After the cursor
    /// of the frame's patch units (`VEG-35` R1) this is the rest of the pass: what the cursor
    /// left (a replacement held back) and the products pulled since. `O(P log P)` the order, P
    /// products waiting.
    pub(crate) fn install(
        &mut self,
        backend: &mut impl RenderBackend,
        budget: &mut FrameBudget,
        clock: &impl Clock,
        in_view: &impl Fn([f32; 3], [f32; 3]) -> bool,
        unlimited: bool,
    ) -> usize {
        if !std::mem::take(&mut self.units_ran) {
            self.status.blocked = 0;
        }
        if self.pending.is_empty() || self.rules.is_none() {
            return 0;
        }
        self.order(in_view);
        let mut done = 0;
        for at in 0..self.pending.len() {
            let admits = |budget: &FrameBudget, predicted| unlimited || budget.admits(predicted);
            match self.try_install(backend, budget, clock, at, admits) {
                Some(true) => done += 1,
                Some(false) => {}
                None => break,
            }
        }
        self.drop_installed();
        self.status.frame = *budget;
        done
    }

    /// Opens the cursor for the frame's patch units (`VEG-35` R1): the waiting products in the
    /// install order, holes ([`Class::Hole`] and before) then replacements, each only while
    /// `kept` says this frame's residency still wants it (`VEG-35` R1b: the patch units run before
    /// the residency's evaluation, so a product of a patch the camera has since left would install
    /// and then be put away in the same pass; it waits for the install after the evaluation,
    /// which drops it). False (no cursor) when nothing waits or before the rules. One sort,
    /// `O(P log P)`, P products waiting, and `kept` once a product; nothing allocated.
    pub(crate) fn begin_units(
        &mut self,
        in_view: &impl Fn([f32; 3], [f32; 3]) -> bool,
        kept: &impl Fn(PatchKey) -> bool,
    ) -> bool {
        if self.pending.is_empty() || self.rules.is_none() {
            return false;
        }
        self.status.blocked = 0;
        self.order(in_view);
        for pending in &mut self.pending {
            pending.kept = kept(pending.delivery.key);
        }
        self.cursor = 0;
        self.cursor_closed = false;
        self.units_ran = true;
        self.skip_unkept();
        true
    }

    // Moves the cursor past the products this frame's residency does not keep. `O(passed)`.
    fn skip_unkept(&mut self) {
        while self.pending.get(self.cursor).is_some_and(|pending| !pending.kept) {
            self.cursor += 1;
        }
    }

    // The cursor's next unit: its class and squared ground distance from the eye. `O(1)`.
    fn next_unit(&self) -> Option<(Class, f64)> {
        if self.cursor_closed || !self.units_ran {
            return None;
        }
        let pending = self.pending.get(self.cursor)?;
        Some((pending.class, pending.distance_sq))
    }

    // Installs the cursor's unit (a hole as any unit, a replacement as an upgrade leaving
    // `reserve_us`, whatever the budget with `None`), or passes it while the slot limit refuses
    // it (the `install` rule). False when the budget refused it: the cursor closes for the pass.
    fn install_next(
        &mut self,
        backend: &mut impl RenderBackend,
        budget: &mut FrameBudget,
        clock: &dyn Clock,
        reserve_us: Option<f64>,
    ) -> bool {
        let upgrade = self.pending[self.cursor].class >= Class::UpgradeInView;
        let admits = |budget: &FrameBudget, predicted| match (upgrade, reserve_us) {
            (false, _) => budget.admits(predicted),
            (true, Some(reserve_us)) => budget.admits_upgrade(predicted, reserve_us),
            (true, None) => true,
        };
        if self.try_install(backend, budget, clock, self.cursor, admits).is_none() {
            self.cursor_closed = true;
            return false;
        }
        self.cursor += 1;
        self.skip_unkept();
        true
    }

    /// Closes the cursor: the installed leave the waiting list for the residency to take
    /// (`take_installs`). Returns the cursor's installs this pass. `O(P)`.
    pub(crate) fn end_units(&mut self) -> usize {
        let installed = self.pending.iter().filter(|pending| pending.installed).count();
        self.drop_installed();
        self.cursor_closed = true;
        installed
    }

    // The waiting product at `at` as one unit when `admits` takes its predicted cost: `None` when
    // the budget refuses it, `Some(false)` when every slot of the limit is live (it waits; a
    // later one, a replacement that frees its own slots, may still fit), `Some(true)` installed.
    fn try_install(
        &mut self,
        backend: &mut impl RenderBackend,
        budget: &mut FrameBudget,
        clock: &dyn Clock,
        at: usize,
        admits: impl Fn(&FrameBudget, f64) -> bool,
    ) -> Option<bool> {
        let pending = &self.pending[at];
        let product = &pending.delivery.product;
        let predicted = predicted_cost(product);
        if !admits(budget, predicted) {
            return None;
        }
        let needed = (product.batches.iter().filter(|batch| !batch.proxy && batch.count > 0))
            .map(|batch| 1 + usize::from(self.garden.casts_apart(batch.species, batch.variant, batch.lod)))
            .sum::<usize>();
        let key = pending.delivery.key;
        let freed = |layer: &Self| layer.installed.get(&key).map_or(0, |patch| patch.batches.len());
        // Trees go before the stand-ins of others' shadows, asked back once a pass.
        if needed > self.pool.available() + freed(self) && self.status.blocked == 0 {
            self.return_stand_ins(backend);
        }
        if needed > self.pool.available() + freed(self) {
            // Every slot of the limit is live: this patch waits; a later one (a replacement
            // that frees its own slots) may still fit.
            self.status.blocked += 1;
            return Some(false);
        }
        self.install_unit(backend, budget, clock, at, predicted);
        Some(true)
    }

    // Gives every canopy stand-in's slot back ([`stand_canopy_in`]): the drawn canopy casts itself
    // until its patch's next change. `O(patches)`, and `O(batches)` a patch that had some.
    fn return_stand_ins(&mut self, backend: &mut impl RenderBackend) {
        let keys: Vec<PatchKey> =
            self.installed.iter().filter(|(_, patch)| patch.apart).map(|(key, _)| *key).collect();
        for key in keys {
            if let Some(mut patch) = self.installed.remove(&key) {
                drop_canopy_stand_ins(&mut self.pool, backend, &mut patch);
                self.apply_shadows(backend, key, &patch);
                self.installed.insert(key, patch);
            }
        }
    }

    // Installs the waiting product at `at` as one unit charged to `budget` at `predicted`, with
    // its event and its wait counted. `O(batches + instances)`.
    fn install_unit(
        &mut self,
        backend: &mut impl RenderBackend,
        budget: &mut FrameBudget,
        clock: &dyn Clock,
        at: usize,
        predicted: f64,
    ) {
        let start = clock.now_us();
        self.install_one(backend, at);
        let elapsed = clock.now_us() - start;
        budget.record(predicted, elapsed);
        let pending = &mut self.pending[at];
        pending.installed = true;
        let wait = self.frame.saturating_sub(pending.delivered);
        let class = pending.class;
        let delivery = &pending.delivery;
        let [x, y, z] = delivery.key;
        let event: [i64; EVENT_LANES] = [
            i64::from(x),
            i64::from(y),
            i64::from(z),
            delivery.serial as i64,
            delivery.product.tree_count,
            elapsed as i64,
        ];
        self.events.extend_from_slice(&event);
        for waits in [&mut self.waits_total, &mut self.waits_frame, &mut self.waits_window] {
            waits.add_install(wait, class, predicted, elapsed);
        }
        self.pass_installs += 1;
        self.status.installs_total += 1;
    }

    // The installed leave the waiting list by swapping (the order is rebuilt each pass).
    // `O(pending)`.
    fn drop_installed(&mut self) {
        for at in (0..self.pending.len()).rev() {
            if self.pending[at].installed {
                let pending = self.pending.swap_remove(at);
                self.retained.push(pending.delivery);
            }
        }
    }

    // Classes and distances from the camera, then the order.
    fn order(&mut self, in_view: &impl Fn([f32; 3], [f32; 3]) -> bool) {
        let camera = self.camera;
        for pending in &mut self.pending {
            let [ox, oz] = pending.delivery.origin;
            let span = pending.delivery.span;
            let hole = !self
                .installed
                .get(&pending.delivery.key)
                .is_some_and(|patch| patch.visible);
            let low = [ox, pending.heights[0], oz];
            let high = [ox + span, pending.heights[1], oz + span];
            let seen = in_view(low, high);
            pending.class = match (hole, seen) {
                (true, true) => Class::HoleInView,
                (true, false) if pending.delivery.key[2] > 1 => Class::HoleNear,
                (true, false) => Class::Hole,
                (false, true) => Class::UpgradeInView,
                (false, false) => Class::Upgrade,
            };
            pending.distance_sq = camera.map_or(0.0, |[cx, _, cz]| {
                let dx = f64::from(ox) + f64::from(span) * 0.5 - f64::from(cx);
                let dz = f64::from(oz) + f64::from(span) * 0.5 - f64::from(cz);
                dx * dx + dz * dz
            });
        }
        self.pending.sort_unstable_by(|a, b| {
            a.class
                .cmp(&b.class)
                .then(a.distance_sq.total_cmp(&b.distance_sq))
                .then(a.delivery.key.cmp(&b.delivery.key))
        });
    }

    // Installs the waiting product at `at`: the previous version is hidden and released, every
    // batch filled into a slot and drawn, in one unit.
    fn install_one(&mut self, backend: &mut impl RenderBackend, at: usize) {
        let rules = self.rules.expect("rules before installs");
        let key = self.pending[at].delivery.key;
        if let Some(previous) = self.installed.remove(&key) {
            self.release(backend, previous);
        }
        self.stamps += 1;
        let delivery = &self.pending[at].delivery;
        let product = &delivery.product;
        let origin = [delivery.origin[0], 0.0, delivery.origin[1]];
        let mut patch = Installed {
            serial: delivery.serial,
            visible: true,
            batches: self.spare_batches.pop().unwrap_or_default(),
            canopy_box: product.canopy_box,
            has_caster: product.batches.iter().any(|batch| batch.proxy),
            near_canopy: product
                .batches
                .iter()
                .any(|batch| batch.lod == LOD_NEAR && batch.species < BUSH),
            detail: DETAIL_FULL,
            branched: false,
            apart: false,
            garden_box: product.garden_box,
            scatter_box: product.scatter_box,
            hedge_box: product.hedge_box,
            garden: product.batches.iter().any(|batch| {
                batch.lod == LOD_NEAR && self.garden.reach(batch.species, batch.variant).is_some()
            }),
            origin: delivery.origin,
            stamp: self.stamps,
            hidden: false,
            bounds: None,
        };
        patch.batches.clear();
        // The near canopy's level is chosen before its meshes are set (`vegetation.gd` did too).
        if patch.near_canopy {
            patch.detail = near_detail(&rules, patch.canopy_box, self.camera);
        }
        patch.branched = self.branched_wanted(&patch);
        let shown = self.enabled && !self.covered(key);
        for batch in &product.batches {
            if batch.count == 0 {
                continue;
            }
            if batch.proxy {
                // The caster follows its impostor and draws on the impostor's `MultiMesh`.
                let impostor = patch
                    .batches
                    .last_mut()
                    .expect("an impostor before its caster");
                debug_assert!(impostor.lod == LOD_IMPOSTOR && impostor.species == batch.species);
                impostor.caster = true;
                let drawn = caster_drawn(batch, origin, self.cast_shadows, true, shown);
                self.pool.draw(backend, impostor.slot, Role::Caster, drawn);
                continue;
            }
            let (class, _) = capacity_class(batch.count);
            let garden = self
                .garden
                .reach(batch.species, batch.variant)
                .filter(|_| batch.lod == LOD_NEAR);
            let detail = match garden {
                Some((reach, middle)) => {
                    garden_detail(reach, middle, patch.detail_box(batch.variant), self.camera)
                }
                None => patch.detail,
            };
            let kind = SlotKind {
                mesh: mesh_index(self.garden.first_variant, batch, detail, garden.is_some()),
                class,
                colors: batch.colors,
                custom: batch.custom,
                parameter: (batch.lod == LOD_NEAR && batch.species < BUSH)
                    .then_some((HANDS_OVER, 1.0f32.to_bits())),
            };
            let slot = self
                .pool
                .acquire(backend, kind)
                .expect("the install checked the pool's room");
            let multimesh_aabb = if batch.lod == LOD_IMPOSTOR {
                batch.mesh_bounds
            } else {
                Aabb::default()
            };
            // The near canopy's slots keep their rows: its detail swap writes them again with
            // the other mesh instead of the engine reading them back (`RENDER-37`).
            // A garden variant's slot swaps its mesh too, so it keeps its rows as well.
            // So does every batch, to be drawn with its look (`RENDER-158`).
            let rows = product.buffer(batch.buffer);
            self.pool.fill_kept(backend, slot, rows, batch.count, multimesh_aabb);
            let apart = self.garden.casts_apart(batch.species, batch.variant, batch.lod);
            let shadow = if apart {
                Shadow::Off
            } else {
                main_shadow(&rules, batch, self.cast_shadows, patch.branched)
            };
            let bounds = self.batch_bounds(batch, kind.mesh, product.buffer(batch.buffer));
            let merges = self.merged.is_on() && !bounds.is_zero_size();
            let shadow = own_shadow(shadow, merges);
            let drawn = Drawn {
                origin,
                aabb: bounds,
                range: batch.range,
                material: (batch.lod == LOD_IMPOSTOR).then_some(u32::from(batch.species)),
                shadow,
                visible: shown && !(merges && shadow == Shadow::Off),
            };
            // A batch without bounds of its own reaches everywhere: its patch is never hidden.
            let [low, high] = if bounds.is_zero_size() {
                [[f32::NEG_INFINITY; 3], [f32::INFINITY; 3]]
            } else {
                let low = [0, 1, 2].map(|axis| origin[axis] + bounds.position[axis]);
                [low, [0, 1, 2].map(|axis| low[axis] + bounds.size[axis])]
            };
            let [all_low, all_high] = patch.bounds.unwrap_or([low, high]);
            patch.bounds = Some([
                [0, 1, 2].map(|axis| all_low[axis].min(low[axis])),
                [0, 1, 2].map(|axis| all_high[axis].max(high[axis])),
            ]);
            self.pool.draw(backend, slot, Role::Main, drawn);
            if batch.lod == LOD_IMPOSTOR && !merges {
                self.pool.draw(
                    backend,
                    slot,
                    Role::Reflection,
                    reflection_drawn(&drawn, shown),
                );
            }
            patch.batches.push(InstalledBatch {
                slot,
                species: batch.species,
                lod: batch.lod,
                variant: batch.variant,
                count: batch.count,
                caster: false,
                detail,
                stand_in: false,
            });
            if apart {
                let detail = stand_in_detail(patch.hedge_box, self.camera);
                let mesh = near_mesh(batch.species, batch.variant, detail);
                let slot = (self.pool.acquire(backend, SlotKind { mesh, ..kind }))
                    .expect("the install checked the pool's room");
                let rows = product.buffer(batch.buffer);
                self.pool.fill_kept(backend, slot, rows, batch.count, multimesh_aabb);
                let shadow = caster_shadow(self.cast_shadows, true);
                let visible = shown && shadow != Shadow::Off;
                self.pool.draw(backend, slot, Role::Main, Drawn { shadow, visible, ..drawn });
                patch.batches.push(InstalledBatch {
                    slot,
                    species: batch.species,
                    lod: batch.lod,
                    variant: batch.variant,
                    count: 0,
                    caster: false,
                    detail,
                    stand_in: true,
                });
            }
        }
        if patch.branched {
            stand_canopy_in(&mut self.pool, backend, &mut patch);
            self.apply_shadows(backend, key, &patch);
        }
        self.bucket_detail(key, &patch);
        self.installed.insert(key, patch);
        self.merged.mark_changed(key);
        self.apply_under(backend, key);
    }

    // Returns a version's slots to the pool (its key's detail check is the caller's).
    fn release(&mut self, backend: &mut impl RenderBackend, mut patch: Installed) {
        for batch in patch.batches.drain(..) {
            self.pool.release(backend, batch.slot);
        }
        self.spare_batches.push(patch.batches);
    }

    fn branched_wanted(&self, patch: &Installed) -> bool {
        branched_wanted(self.rules, self.camera, self.cast_shadows, patch)
    }

    // Every batch's shadow settings from the patch's choices.
    fn apply_shadows(&mut self, backend: &mut impl RenderBackend, key: PatchKey, patch: &Installed) {
        let Some(rules) = self.rules else {
            return;
        };
        let shown = self.enabled && patch.visible && !self.covered(key);
        for batch in &patch.batches {
            let main = Batch {
                species: batch.species,
                lod: batch.lod,
                variant: batch.variant,
                ..PLAIN_BATCH
            };
            let shadow = if batch.stand_in {
                caster_shadow(self.cast_shadows, true)
            } else if self.garden.casts_apart(batch.species, batch.variant, batch.lod) {
                Shadow::Off
            } else {
                main_shadow(&rules, &main, self.cast_shadows, patch.branched && !patch.apart)
            };
            let merges = self.merges(batch);
            let shadow = own_shadow(shadow, merges);
            let seen = shown && !((patch.hidden || batch.stand_in || merges) && shadow == Shadow::Off);
            self.pool
                .set_shadow(backend, batch.slot, Role::Main, shadow, seen);
            if batch.caster {
                let shadow = caster_shadow(self.cast_shadows, true);
                self.pool.set_shadow(
                    backend,
                    batch.slot,
                    Role::Caster,
                    shadow,
                    shown && shadow != Shadow::Off,
                );
            }
        }
    }

    // Every instance's visibility from the layer's, the patch's and its block's cover.
    fn apply_visibility(&mut self, backend: &mut impl RenderBackend, key: PatchKey, patch: &Installed) {
        self.merged.mark_changed(key);
        let shown = self.enabled && patch.visible && !self.covered(key);
        for batch in &patch.batches {
            let seen = shown
                && !((patch.hidden || batch.stand_in || self.merges(batch))
                    && self.pool.shadow(batch.slot, Role::Main) == Shadow::Off);
            self.pool
                .set_visible(backend, batch.slot, Role::Main, seen);
            if batch.caster {
                let casts = caster_shadow(self.cast_shadows, patch.has_caster) != Shadow::Off;
                self.pool
                    .set_visible(backend, batch.slot, Role::Caster, shown && casts);
            }
            if batch.lod == LOD_IMPOSTOR {
                self.pool
                    .set_visible(backend, batch.slot, Role::Reflection, shown && !self.merges(batch));
            }
        }
    }
}

/// The vegetation's waiting products as the patch units' source (`VEG-35` R1): the layer's
/// cursor ([`VegetationLayer::begin_units`]) with the backend its installs draw through.
pub(crate) struct VegetationUnits<'a, B: RenderBackend> {
    /// The layer, its cursor open.
    pub(crate) layer: &'a mut VegetationLayer,
    /// The backend.
    pub(crate) backend: &'a mut B,
    /// The squared ground distance from the eye beyond which no terrain patch carries a wanted
    /// vegetation patch ([`residency::VegetationResidency::reach`]).
    pub(crate) reach_sq: f64,
}

impl<B: RenderBackend> UnitSource for VegetationUnits<'_, B> {
    fn next_unit(&self) -> Option<(Class, f64)> {
        self.layer.next_unit()
    }

    fn install_next(&mut self, budget: &mut FrameBudget, clock: &dyn Clock, reserve_us: Option<f64>) -> bool {
        self.layer.install_next(self.backend, budget, clock, reserve_us)
    }

    fn reach_sq(&self) -> f64 {
        self.reach_sq
    }
}

// A template for the shadow rule, which reads species, level and variant only.
const PLAIN_BATCH: Batch = Batch {
    species: 0,
    lod: 0,
    variant: 0,
    proxy: false,
    count: 0,
    colors: false,
    custom: false,
    buffer: 0,
    mesh_bounds: Aabb {
        position: [0.0; 3],
        size: [0.0; 3],
    },
    shared_bounds: Aabb {
        position: [0.0; 3],
        size: [0.0; 3],
    },
    range: [0.0; 2],
};

fn refresh_one(
    pool: &mut SlotPool,
    backend: &mut impl RenderBackend,
    rules: Option<VegetationRules>,
    camera: Option<[f32; 3]>,
    cast_shadows: bool,
    patch: &mut Installed,
) {
    let Some(rules) = rules else {
        return;
    };
    let detail = near_detail(&rules, patch.canopy_box, camera);
    let branched = branched_wanted(Some(rules), camera, cast_shadows, patch);
    if detail == patch.detail && branched == patch.branched {
        return;
    }
    let detail_changed = detail != patch.detail;
    patch.detail = detail;
    patch.branched = branched;
    if detail_changed {
        for batch in patch.batches.iter().filter(|batch| batch.is_canopy()) {
            let mesh = near_mesh(batch.species, batch.variant, detail);
            pool.swap_mesh(backend, batch.slot, mesh);
        }
    }
    stand_canopy_in(pool, backend, patch);
}

fn drop_canopy_stand_ins(pool: &mut SlotPool, backend: &mut impl RenderBackend, patch: &mut Installed) {
    patch.batches.retain(|batch| {
        let leaves = batch.stand_in && batch.species < BUSH;
        if leaves {
            pool.release(backend, batch.slot);
        }
        !leaves
    });
    patch.apart = false;
}

// Has a patch's branched canopy cast through its trees' reduced level, about a fifth of the
// triangles, whatever level is drawn (`RENDER-141`): a second batch of the same rows for each of
// its canopy batches, given back when the camera leaves. Without room in the pool the drawn
// batches cast. The caller applies the patch's shadows. `O(batches + instances)` on a change.
fn stand_canopy_in(pool: &mut SlotPool, backend: &mut impl RenderBackend, patch: &mut Installed) {
    if patch.branched == patch.apart {
        return;
    }
    if !patch.branched {
        drop_canopy_stand_ins(pool, backend, patch);
        return;
    }
    let drawn = patch.batches.len();
    if patch.batches.iter().filter(|batch| batch.is_canopy()).count() > pool.available() {
        return;
    }
    for at in 0..drawn {
        let batch = patch.batches[at];
        if !batch.is_canopy() {
            continue;
        }
        let kind = SlotKind {
            mesh: near_mesh(batch.species, batch.variant, DETAIL_REDUCED),
            parameter: Some((HANDS_OVER, CASTS_REDUCED.to_bits())),
            ..pool.slot(batch.slot).kind()
        };
        let main = pool.slot(batch.slot).drawn(Role::Main).expect("a drawn canopy batch");
        let slot = pool.acquire(backend, kind).expect("the pool's room was checked");
        pool.fill_from(backend, slot, batch.slot);
        let silent = Drawn { shadow: Shadow::ShadowsOnly, visible: false, ..main };
        pool.draw(backend, slot, Role::Main, silent);
        patch.batches.push(InstalledBatch {
            slot,
            count: 0,
            caster: false,
            detail: DETAIL_REDUCED,
            stand_in: true,
            ..batch
        });
    }
    patch.apart = true;
}

// The heights a product's bounds reach (patch-local heights are world heights), or a band
// about the ground when it has none.
fn product_heights(product: &VegetationProduct) -> [f32; 2] {
    let mut low = f32::INFINITY;
    let mut high = f32::NEG_INFINITY;
    for batch in &product.batches {
        for bounds in [batch.mesh_bounds, batch.shared_bounds] {
            if !bounds.is_zero_size() {
                low = low.min(bounds.position[1]);
                high = high.max(bounds.position[1] + bounds.size[1]);
            }
        }
    }
    if low > high {
        [-50.0, 100.0]
    } else {
        [low, high]
    }
}

fn predicted_cost(product: &VegetationProduct) -> f64 {
    let mut bytes = 0;
    for batch in &product.batches {
        if !batch.proxy {
            let stride = 12 + 4 * usize::from(batch.colors) + 4 * usize::from(batch.custom);
            bytes += capacity_class(batch.count).1 as usize * stride * 4;
        }
    }
    predicted_us(product.batches.len() * CALLS_PER_BATCH, bytes)
}

fn bucket(species: u8, variant: u8) -> u32 {
    VARIANT_COUNTS[..usize::from(species)].iter().sum::<usize>() as u32 + u32::from(variant)
}

fn near_mesh(species: u8, variant: u8, level: u8) -> u32 {
    bucket(species, variant) * NEAR_LEVELS + u32::from(level)
}

fn mesh_index(garden_first: u8, batch: &Batch, detail: u8, garden: bool) -> u32 {
    match batch.lod {
        LOD_IMPOSTOR => IMPOSTOR_MESH,
        LOD_HEDGE_RUN => HEDGE_RUN_MESH,
        // No detail choice: the far tier is one mesh at every distance, by the variant's place
        // among the garden variants.
        LOD_GARDEN_FAR => GARDEN_FAR_MESH + u32::from(batch.variant.saturating_sub(garden_first)),
        _ => near_mesh(
            batch.species,
            batch.variant,
            if batch.species < BUSH || garden {
                detail
            } else {
                DETAIL_FULL
            },
        ),
    }
}

// What a batch's own instance does in the shadow pass (`_shadow_setting`): the branched canopy
// casts while near the camera; rocks, garden plants and hedges cast; ground cover and the
// visible impostor never do.
fn main_shadow(
    rules: &VegetationRules,
    batch: &Batch,
    cast_shadows: bool,
    branched: bool,
) -> Shadow {
    if !cast_shadows {
        return Shadow::Off;
    }
    if batch.lod == LOD_NEAR && batch.species < BUSH {
        return if branched { Shadow::On } else { Shadow::Off };
    }
    if batch.species == ROCK
        || (batch.species == BUSH && batch.variant >= rules.landscape_first_variant)
    {
        Shadow::On
    } else {
        Shadow::Off
    }
}

// What a batch's own instance does when its look draws its colour: the shadow alone.
fn own_shadow(shadow: Shadow, merges: bool) -> Shadow {
    match shadow {
        Shadow::On if merges => Shadow::ShadowsOnly,
        other => other,
    }
}

fn caster_shadow(cast_shadows: bool, has_caster: bool) -> Shadow {
    if cast_shadows && has_caster {
        Shadow::ShadowsOnly
    } else {
        Shadow::Off
    }
}

// An impostor's shadow caster: its own range and material; a silent caster is hidden, since an
// instance that casts nothing draws its quads in colour.
fn caster_drawn(
    batch: &Batch,
    origin: [f32; 3],
    cast_shadows: bool,
    has_caster: bool,
    shown: bool,
) -> Drawn {
    let shadow = caster_shadow(cast_shadows, has_caster);
    Drawn {
        origin,
        aabb: batch.shared_bounds,
        range: batch.range,
        material: Some(SHADOW_MATERIAL + u32::from(batch.species)),
        shadow,
        visible: shown && shadow != Shadow::Off,
    }
}

// An impostor in the reflection's world (`water_reflection.gd`'s tree proxies): the bounds and
// material of the scene's, no range, no shadow.
fn reflection_drawn(main: &Drawn, shown: bool) -> Drawn {
    Drawn {
        origin: main.origin,
        aabb: main.aabb,
        range: [0.0; 2],
        material: main.material,
        shadow: Shadow::Off,
        visible: shown,
    }
}

// Godot's `Vector3.clamp(low, high).distance_to(point)` from `point`, and `distance_to` itself,
// in single precision.
fn clamp_distance(point: [f32; 3], low: [f32; 3], high: [f32; 3]) -> f32 {
    let clamped: [f32; 3] = std::array::from_fn(|i| {
        if point[i] < low[i] {
            low[i]
        } else if point[i] > high[i] {
            high[i]
        } else {
            point[i]
        }
    });
    distance(clamped, point)
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

/// The near canopy's level from the box of its tree origins (`_near_detail_lod`): one level
/// where the whole box lies on one side of the handover band, both where it can reach a tree.
pub(crate) fn near_detail(rules: &VegetationRules, trees: Aabb, camera: Option<[f32; 3]>) -> u8 {
    let Some(camera) = camera else {
        return DETAIL_FULL;
    };
    let end = [
        trees.position[0] + trees.size[0],
        trees.position[1] + trees.size[1],
        trees.position[2] + trees.size[2],
    ];
    if f64::from(clamp_distance(camera, trees.position, end))
        >= rules.near_detail_m + rules.detail_fade_m
    {
        return DETAIL_REDUCED;
    }
    let size = trees.size;
    let length = (size[0] * size[0] + size[1] * size[1] + size[2] * size[2]).sqrt();
    if f64::from(distance(trees.center(), camera)) + f64::from(length) * 0.5 <= rules.near_detail_m
    {
        return DETAIL_FULL;
    }
    DETAIL_BLEND
}

// Whether the branched canopy casts (`_refresh_branched_shadow`): the toggle on, a caster, and
// a tree that may stand within the handover of the camera.
fn branched_wanted(
    rules: Option<VegetationRules>,
    camera: Option<[f32; 3]>,
    cast_shadows: bool,
    patch: &Installed,
) -> bool {
    let Some(rules) = rules else {
        return false;
    };
    if !(cast_shadows && patch.near_canopy && patch.has_caster) {
        return false;
    }
    let Some(camera) = camera else {
        return true;
    };
    let trees = patch.canopy_box;
    let end = [
        trees.position[0] + trees.size[0],
        trees.position[1] + trees.size[1],
        trees.position[2] + trees.size[2],
    ];
    f64::from(clamp_distance(camera, trees.position, end)) < rules.shadow_handover_m
}

/// A garden variant's mesh from the box of the patch's garden plant origins (`VEG-41`): its
/// merged tiers while any plant can stand nearer than `middle_m` (round V41b; for a variant
/// without a middle mesh, `middle_m` 0, nearer than `reach_m`), its two last tiers (the middle
/// mesh, [`DETAIL_BLEND`]'s slot) while one can stand nearer than `reach_m`, its last tier alone
/// beyond; the merged tiers without a camera. The choice decides what is submitted, never what
/// is drawn: each mesh holds every tier a plant in its band can draw.
pub(crate) fn garden_detail(reach_m: f64, middle_m: f64, plants: Aabb, camera: Option<[f32; 3]>) -> u8 {
    let Some(camera) = camera else {
        return DETAIL_FULL;
    };
    let clamp = f64::from(clamp_distance(camera, plants.position, add3(plants.position, plants.size)));
    if clamp >= reach_m {
        DETAIL_REDUCED
    } else if middle_m > 0.0 && clamp >= middle_m {
        DETAIL_BLEND
    } else {
        DETAIL_FULL
    }
}

// The mesh a hedge's stand-in casts with: the two last levels while a module can stand within
// [`HEDGE_SHADOW_M`], the last alone beyond.
fn stand_in_detail(hedges: Aabb, camera: Option<[f32; 3]>) -> u8 {
    match garden_detail(HEDGE_SHADOW_M, 0.0, hedges, camera) {
        DETAIL_FULL => DETAIL_BLEND,
        far => far,
    }
}

// Every garden batch of a shown patch at the camera: the mesh swapped where its choice changed.
// Returns whether any did.
fn refresh_garden(
    pool: &mut SlotPool,
    backend: &mut impl RenderBackend,
    rules: &GardenRules,
    camera: Option<[f32; 3]>,
    patch: &mut Installed,
) -> bool {
    let mut changed = false;
    for at in 0..patch.batches.len() {
        let box_ = patch.detail_box(patch.batches[at].variant);
        let batch = &mut patch.batches[at];
        let Some((reach, middle)) = rules.reach(batch.species, batch.variant) else {
            continue;
        };
        if batch.lod != LOD_NEAR {
            continue;
        }
        let detail = if batch.stand_in {
            stand_in_detail(box_, camera)
        } else {
            garden_detail(reach, middle, box_, camera)
        };
        if detail != batch.detail {
            batch.detail = detail;
            pool.swap_mesh(backend, batch.slot, near_mesh(batch.species, batch.variant, detail));
            changed = true;
        }
    }
    changed
}

// The camera travel before a garden batch's choice can change: the nearest of its variants'
// distances (reach and middle) to the clamp of the garden box, which moves no faster than the
// camera.
fn garden_margin(rules: &GardenRules, camera: [f32; 3], patch: &Installed) -> f64 {
    let mut margin = f64::INFINITY;
    for batch in &patch.batches {
        if batch.lod != LOD_NEAR {
            continue;
        }
        if let Some((reach, middle)) = rules.reach(batch.species, batch.variant) {
            let box_ = patch.detail_box(batch.variant);
            let clamp = f64::from(clamp_distance(camera, box_.position, add3(box_.position, box_.size)));
            margin = margin.min((clamp - reach).abs());
            if middle > 0.0 {
                margin = margin.min((clamp - middle).abs());
            }
            if batch.stand_in {
                margin = margin.min((clamp - HEDGE_SHADOW_M).abs());
            }
        }
    }
    margin
}

/// The patch of the larger grid `divisor` (one that divides the key's; 1: the coarse patch) over
/// `key`'s area.
pub(crate) fn patch_over(key: PatchKey, divisor: i32) -> PatchKey {
    let ratio = (key[2] / divisor).max(1);
    [key[0].div_euclid(ratio), key[1].div_euclid(ratio), divisor]
}

/// The patches of the smaller grid `divisor` (a multiple of the key's) over `key`'s area, column
/// by column.
pub(crate) fn patches_under(key: PatchKey, divisor: i32) -> impl Iterator<Item = PatchKey> {
    let ratio = divisor / key[2].max(1);
    (0..ratio * ratio).map(move |at| [key[0] * ratio + at / ratio, key[1] * ratio + at % ratio, divisor])
}

/// The grid of the fine tier's patches away from the near trees (`RENDER-136`): 128 m patches
/// beside the 64 m ones of the shipped subdivision of 8, none for the probes' other grids.
pub(crate) fn outer_grid(subdivision: i32) -> Option<i32> {
    (subdivision == 8).then_some(4)
}

/// The grids a terrain block is cut into below its coarse patch, the larger patches first.
pub(crate) fn inner_grids(subdivision: i32) -> impl Iterator<Item = i32> {
    outer_grid(subdivision)
        .into_iter()
        .chain((subdivision > 1).then_some(subdivision))
}

fn eye_travel(a: [f32; 3], b: [f32; 3]) -> f64 {
    let [dx, dy, dz] = [0, 1, 2].map(|axis| f64::from(b[axis]) - f64::from(a[axis]));
    (dx * dx + dy * dy + dz * dz).sqrt()
}

// The camera travel before `near_detail` or `branched_wanted` can change for the patch: the
// nearest of their boundaries, each a threshold on a distance from the camera to the tree box
// (its clamp, or its centre plus half its diagonal) that moves no faster than the camera.
fn detail_margin(
    rules: &VegetationRules,
    camera: [f32; 3],
    cast_shadows: bool,
    patch: &Installed,
) -> f64 {
    let trees = patch.canopy_box;
    let end = [
        trees.position[0] + trees.size[0],
        trees.position[1] + trees.size[1],
        trees.position[2] + trees.size[2],
    ];
    let clamp = f64::from(clamp_distance(camera, trees.position, end));
    let size = trees.size;
    let length = (size[0] * size[0] + size[1] * size[1] + size[2] * size[2]).sqrt();
    let centre = f64::from(distance(trees.center(), camera)) + f64::from(length) * 0.5;
    let mut margin = (clamp - (rules.near_detail_m + rules.detail_fade_m))
        .abs()
        .min((centre - rules.near_detail_m).abs());
    if cast_shadows && patch.has_caster {
        margin = margin.min((clamp - rules.shadow_handover_m).abs());
    }
    margin
}

impl Installed {
    /// The patch's minimum corner.
    pub(crate) fn origin(&self) -> [f32; 2] {
        self.origin
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod garden_tests;
