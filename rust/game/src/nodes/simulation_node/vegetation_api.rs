// SPDX-License-Identifier: GPL-3.0-or-later

//! Deterministic vegetation queries and bounded player edits over the saved generator.

use super::*;
use crate::nodes::sim::core::VegetationEditUndo;
use crate::nodes::sim::render::building_lod::window_lighting::lamps_round;
use crate::simulation::biome::beach::{BeachField, REACH_M as BEACH_REACH_M};
use crate::simulation::economy::definitions::load_runtime_economy_catalog;
use crate::simulation::network::roadbed::PieceId;
use crate::simulation::terrain::graded::{GradedSurface, GroundClass, QueryScratch};
use crate::simulation::vegetation::edits::{
    ALDER_FIRST_VARIANT, AuthoredPlant as Plant, CanopyKind, FIXED_LOOK, ROWAN_FIRST_VARIANT,
    SEED_VARIANT_COUNTS, SNAG_FIRST_VARIANT, STUMP_FIRST_VARIANT, TRUNK_FIRST_VARIANT,
    VARIANT_FROM_SEED, VegetationCell, VegetationLayer, canopy_model, canopy_model_height_m,
    is_dead_wood, is_fallen_trunk, pack_patch_key,
};
use crate::simulation::vegetation::site::{self, CanopyMix};
use crate::simulation::vegetation::{ROCK_REFERENCE_CELL_M, hash, unit, value_noise};
use brush::preset;
pub(crate) use jobs::VegetationJobs;
pub(crate) use land_cover::PatchLandCover;
pub(crate) use land_cover_jobs::LandCoverJobs;
use water_plant_window::WaterPlantGrid;
pub(crate) use water_plant_window::WaterPlantWindow;
pub(crate) use world::VegetationWorld;

mod beach_litter;
pub(super) mod bedrock;
mod brush;
mod building_hum;
mod built;
mod hedge_runs;
pub(crate) mod jobs;
mod grass;
mod land_cover;
mod land_cover_jobs;

// Texels on each side of the square a tree's stand closure averages over; see
// get_vegetation_stand_cover.
const STAND_RADIUS_TEXELS: usize = 2;
mod painted_land;
mod placement;
mod tree_clearance;
mod water_near;
mod water_plant_window;
mod world;
mod yard_border;
mod yard_props;
#[cfg(test)]
pub(crate) use yard_props::{inside_quad, lot_plan_of, plants_on_props, yard_plan_of};
#[cfg(test)]
pub(crate) use yard_border::hedge_module_clear;
#[cfg(test)]
pub(crate) use yard_border::{border_rows, with_bare_hedged};
pub(crate) use yard_border::{border_of_plot, follow_frontage};
mod yard_planting;
#[cfg(test)]
pub(crate) use yard_planting::{garden_plan, wild_in_gardens, wild_trees_in, with_gardens_off};
pub(crate) mod yard_preview;
pub(crate) use painted_land::bump_painted_patches;

/// Whether `plant` is a hedge module (low, medium or tall), for the border's tests.
#[cfg(test)]
pub(crate) fn is_hedge(plant: &Plant) -> bool {
    brush::is_hedge(plant.species, plant.variant)
}
pub(crate) use placement::publish_yards;
/// The point planting of a brush preset, for the scenario tests (`VEG-41` round V41b).
#[cfg(test)]
pub(crate) fn add_plant_at(core: &mut SimCore, pos: Vector2, option: i64) -> bool {
    add_at(core, pos, option)
}
use placement::{
    AddRefusal, PointAdd, add_at, add_pick_at, hedge_end_at, line_at, paint_at, plan_add_pick,
    stamp_limit,
};

// Lane five of a packed placement carries both the species ordinal and the renderer mesh
// variant pinned over it, because widening the stride would cost the whole scatter buffer a
// seventh float for a field that is zero on every generated plant. The species occupies the
// low two bits and the variant byte (biased pin and fixed-look flag) everything above them.
// The packed ten bits fit exactly in an f32; an unmarked, unpinned plant packs to bare species.
const SPECIES_BITS: u8 = 2;

fn pack_species_variant(species: u8, variant: u8) -> f32 {
    f32::from((u16::from(variant) << SPECIES_BITS) | u16::from(species))
}

/// Species ordinals shared with the renderer's mesh table.
const SPECIES_CONIFER: f32 = 0.0;
const SPECIES_BROADLEAF: f32 = 1.0;
const SPECIES_BUSH: f32 = 2.0;
const SPECIES_ROCK: f32 = 3.0;

// Layer salts keep the two grids independent, so understory placement is not a scaled copy of
// the canopy. The world seed is mixed in on top so two worlds on the same terrain arrange their
// plants differently; the multiply spreads small seeds across the whole word before the per-use
// offsets below are added.
pub(crate) const CANOPY_SALT: u32 = 0;
pub(crate) const UNDERSTORY_SALT: u32 = 64;

fn layer_base(layer_salt: u32, seed: u32) -> u32 {
    layer_salt ^ seed.wrapping_mul(0x9e37_79b9)
}

// Returns [world x, world z, yaw, scale] for one cell of the given grid.
fn candidate(x: i32, z: i32, cell_m: f32, salt: u32) -> [f32; 4] {
    [
        (x as f32 + 0.15 + unit(x, z, salt.wrapping_add(1)) * 0.7) * cell_m,
        (z as f32 + 0.15 + unit(x, z, salt.wrapping_add(2)) * 0.7) * cell_m,
        unit(x, z, salt.wrapping_add(3)) * std::f32::consts::TAU,
        0.75 + unit(x, z, salt.wrapping_add(4)) * 0.6,
    ]
}

/// Room a canopy plant is cleared over, in metres. Also the margin a field polygon grows by
/// before its patches are restaled, because a tree this far outside it can still be affected.
pub(crate) const CANOPY_CLEAR_RADIUS_M: f32 = 6.0;
pub(crate) use tree_clearance::ROADSIDE_REACH_M;
// The open ground an undergrowth tree, at most 9 m tall, keeps around it.
const UNDERGROWTH_CLEAR_RADIUS_M: f32 = 4.0;

// A missing sample means water or an engineered surface owns the position. The radius is
// the plant's own clearance: a bush does not need a canopy tree's room.
fn clear_footprint(
    x: f32,
    z: f32,
    y: f32,
    radius: f32,
    max_relief: f32,
    mut sample: impl FnMut(f32, f32) -> Option<f32>,
) -> bool {
    [-radius, 0.0, radius].into_iter().all(|dz| {
        [-radius, 0.0, radius]
            .into_iter()
            .all(|dx| sample(x + dx, z + dz).is_some_and(|h| (h - y).abs() <= max_relief))
    })
}

#[godot_api(secondary)]
impl SimulationNode {
    /// Asks for terrain patch `key`'s land cover, built on the background pool (`RENDER-40`) and
    /// handed over by [`Self::poll_vegetation_land_covers`] once current; false when it is asked
    /// already. Never waits for the core. `O(1)`. The bridge has no synchronous land cover query:
    /// a patch's land cover comes with its terrain payload or from these jobs.
    #[func]
    pub fn request_vegetation_land_cover(&self, key: Vector2i) -> bool {
        let asked = self.land_cover_jobs.lock().unwrap().request(key);
        land_cover_jobs::pump(&self.land_cover_spawner());
        asked
    }

    /// The asked land covers that are current by the published revisions, at most `max`: each an
    /// RGBA8 texture on the fixed 8 m world grid with a filter border (`width`, `height`,
    /// `channels`, `bytes`, `world_bounds`): R the crown cover, G and B the forest floor's stand
    /// and open-canopy share, A reserved (`Coverage::floor_bytes`); the revisions of the nine contributing
    /// patches (`generations`) and its patch `key`. The terrain payload's `land_cover` has the
    /// same form.
    /// A result made stale since its snapshot is rebuilt without being asked again.
    /// Starts the next snapshot when keys wait. Never waits for the core; `O(landed)`.
    #[func]
    pub fn poll_vegetation_land_covers(&self, max: i32) -> VarArray {
        let published = self.frame_queries();
        let delivered = self
            .land_cover_jobs
            .lock()
            .unwrap()
            .deliver(&published, usize::try_from(max).unwrap_or(0));
        land_cover_jobs::pump(&self.land_cover_spawner());
        let mut covers = VarArray::new();
        for (key, cover) in delivered {
            if let Some(mut data) = cover.payload() {
                data.set("key", key);
                covers.push(&data.to_variant());
            }
        }
        covers
    }

    /// Drops patch `key`'s land cover request: nothing is handed over for it.
    #[func]
    pub fn cancel_vegetation_land_cover(&self, key: Vector2i) {
        self.land_cover_jobs.lock().unwrap().cancel(key);
    }

    /// Drops every land cover request (the terrain renderer's reset; a world load does it too).
    #[func]
    pub fn clear_vegetation_land_covers(&self) {
        self.land_cover_jobs.lock().unwrap().clear();
    }

    /// Land cover requests not yet handed over: waiting, being built or built.
    #[func]
    pub fn get_vegetation_land_covers_asked(&self) -> i64 {
        self.land_cover_jobs.lock().unwrap().asked() as i64
    }

    /// Crown coverage averaged over the `40 m` square around each `8 m` texel of a world
    /// square, without revisions. The tree renderer samples it once per tree at upload for the
    /// tree's stand closure. The square is built `16 m` wider on every side, so a tree at its
    /// edge averages over real neighbours. O(K + A) like the terrain payload, plus O(texels).
    #[func]
    pub fn get_vegetation_stand_cover(&self, origin: Vector2, span: f32) -> VarDictionary {
        jobs::count_main_thread_query();
        if !span.is_finite() || span <= 0.0 || span > 1024.0 || !origin.is_finite() {
            return VarDictionary::new();
        }
        let mut core = self.lock_core();
        // The generator reads the paint: the book adopted first (`docs/parcels.md` 18.4).
        core.adopt_book_and_seal_take();
        core.prepare_site_queries();
        let margin = STAND_RADIUS_TEXELS as f32 * land_cover::TEXEL_M;
        land_cover::Coverage::build(&*core, origin - Vector2::splat(margin), span + 2.0 * margin)
            .stand_grid(STAND_RADIUS_TEXELS)
    }

    /// Linear gains for homes, shops and industry around the camera (`SOUND-01`).
    /// A negative vector means the core or the site clients are busy. Never wait for them.
    #[func]
    pub fn get_building_hum(&self, eye: Vector3) -> Vector3 {
        if !eye.is_finite() {
            return Vector3::ZERO;
        }
        let Some(core) = self.try_lock_core() else {
            return -Vector3::ONE;
        };
        if core.allocator.building_sites.len() != core.allocator.buildings.len() {
            return -Vector3::ONE;
        }
        building_hum::sample(&core.allocator, eye)
    }

    /// Where the lived-in homes within `reach` m (at most 200) of `at` stand, for the sounds of their
    /// yards (`SOUND-01`). Empty while the core or the site clients are busy; never waits for them.
    #[func]
    pub fn get_homes_near(&self, at: Vector2, reach: f32) -> PackedVector3Array {
        if !at.is_finite() || !reach.is_finite() {
            return PackedVector3Array::new();
        }
        match self.try_lock_core() {
            Some(core) if core.allocator.building_sites.len() == core.allocator.buildings.len() => {
                building_hum::homes_round(&core.allocator, at, reach.clamp(0.0, 200.0)).into()
            }
            _ => PackedVector3Array::new(),
        }
    }

    /// Where lamps go out in the evening in the homes for one household within `reach` m (at most 100)
    /// of `at`, with the sun `sun_deg` over the horizon: x, y, z and the hour counted on past midnight,
    /// 22 to 26.5 or a little before (`SOUND-01`). Empty while the core is busy; never waits for it.
    #[func]
    pub fn get_home_lamps_near(&self, at: Vector2, reach: f32, sun_deg: f32) -> PackedVector4Array {
        if !at.is_finite() || !reach.is_finite() {
            return PackedVector4Array::new();
        }
        match self.try_lock_core() {
            Some(core) if core.allocator.building_sites.len() == core.allocator.buildings.len() => {
                let economy = load_runtime_economy_catalog().ok();
                lamps_round(&core.allocator, economy.as_deref(), at, reach.clamp(0.0, 100.0), sun_deg).into()
            }
            _ => PackedVector4Array::new(),
        }
    }

    /// The water nearest to `at` for the sound of the shore (`SOUND-01`): x and y point towards it,
    /// z is the metres to it (negative with none within `reach`), w the share of the ways around
    /// that meet it. A bounded number of reads of the published surface, never the core lock.
    #[func]
    pub fn get_water_near(&self, at: Vector2, reach: f32) -> Vector4 {
        let dry = Vector4::new(0.0, 0.0, -1.0, 0.0);
        if !at.is_finite() || !reach.is_finite() || reach <= 0.0 {
            return dry;
        }
        self.frame_queries().surface.map_or(dry, |surface| {
            water_near::sample(at, reach, |point| surface.has_water_at(point))
        })
    }

    /// The wider ground sample around the focus (`SOUND-01`), independent of the nearby hum.
    /// Returns [forest, water, built] for a square of up to 1024 m, or empty while busy.
    /// O(K + A) for forest cover plus O(buildings) for the built share.
    #[func]
    pub fn get_ambience_sample(&self, center: Vector2, span: f32) -> PackedFloat32Array {
        if !span.is_finite() || span <= 0.0 || !center.is_finite() {
            return PackedFloat32Array::new();
        }
        let span = span.min(1024.0);
        let Some(mut core) = self.try_lock_core() else {
            return PackedFloat32Array::new();
        };
        core.prepare_site_queries();
        let origin = center - Vector2::splat(span * 0.5);
        let forest = land_cover::Coverage::build(&*core, origin, span).mean();
        let half = span * 0.5;
        let buildings = core.allocator.buildings.iter().filter(|b| {
            (b.center_x - center.x).abs() <= half && (b.center_y - center.y).abs() <= half
        }).count();
        drop(core);
        let built = (buildings as f32 * 2500.0 / (span * span)).min(1.0);
        let surface = self.frame_queries().surface;
        let mut wet = 0;
        if let Some(surface) = surface.as_ref() {
            for i in 0..64 {
                let point = origin
                    + Vector2::new((i % 8) as f32 + 0.5, (i / 8) as f32 + 0.5) * (span / 8.0);
                if surface.has_water_at(point) {
                    wet += 1;
                }
            }
        }
        PackedFloat32Array::from(&[forest.clamp(0.0, 1.0), wet as f32 / 64.0, built][..])
    }

    /// The forest floor field over a world square, without revisions: RGBA8 on the 8 m land cover
    /// grid with a one-texel border, as the terrain patches' land cover (crown cover, the 40 m
    /// stand mean's square root, the open-canopy share). The 3D floor reads it once per chunk
    /// build, so its plants and the terrain's floor colour end at the same edges (`VEG-52`).
    /// O(K + A) like the terrain payload, plus O(texels * 9) biome reads. Empty for a bad square.
    #[func]
    pub fn get_vegetation_floor_field(&self, origin: Vector2, span: f32) -> VarDictionary {
        jobs::count_main_thread_query();
        if !span.is_finite() || span <= 0.0 || span > 1024.0 || !origin.is_finite() {
            return VarDictionary::new();
        }
        let mut core = self.lock_core();
        core.prepare_site_queries();
        land_cover::Coverage::build_bordered(&*core, origin, span, land_cover::FLOOR_BORDER_TEXELS)
            .floor_grid(core.biome_map())
    }

    /// Advances whenever any terrain payload, water or vegetation patch generation does, so a
    /// renderer can skip its per-patch currency checks while it is unchanged. O(1), from the
    /// published per-frame values (`CODE-26`): never the core lock. Only comparable within one
    /// loaded world: a load restarts the counters.
    #[func]
    pub fn get_land_cover_epoch(&self) -> i64 {
        self.frame_queries().land_cover_epoch as i64
    }

    /// O(1) revision for cached point previews from the per-frame publication. Covers world
    /// replacement, water, terrain, site and vegetation changes without locking the core.
    #[func]
    pub fn get_vegetation_point_revision(&self) -> i64 {
        self.snapshot.read().unwrap().queries.sequence as i64
    }

    /// Compares the two existing revision streams, including neighboring crown contributors,
    /// with the published per-frame values (`CODE-26`): never the core lock. Nine bounded
    /// revision lookups without allocating or evaluating any plants.
    #[func]
    pub fn is_vegetation_land_cover_current(
        &self,
        key: Vector2i,
        generations: PackedInt64Array,
    ) -> bool {
        generations.as_slice() == self.frame_queries().land_cover_generations(key)
    }

    /// Revision of the published source samples used by the floor visibility windows.
    #[func]
    pub fn get_floor_height_revision(&self) -> i64 {
        self.frame_queries()
            .surface
            .map_or(-1, |view| view.terrain().source_generation() as i64)
    }

    /// Maximum source elevation supporting the floor square, or the map ceiling
    /// for a zero span. Reads the published terrain without taking the core lock.
    #[func]
    pub fn get_floor_ceiling(&self, origin: Vector2, span: f32) -> f32 {
        let Some(view) = self.frame_queries().surface else {
            return 0.0;
        };
        let terrain = view.terrain();
        if !origin.is_finite() || !(0.0..=96.0).contains(&span) || span == 0.0 {
            return terrain.source_ceiling();
        }
        floor_ceiling(terrain, origin, span)
    }

    /// The forest floor's revision over the `span` metre square at `origin`, from the per-frame
    /// publication (never the core lock): it moves when a road, pad, field, grading or
    /// vegetation edit lands in a terrain render patch the square touches, the revisions the
    /// land cover already rebuilds by (`VEG-64`). The floor rebuilds a chunk whose revision
    /// moved. O(patches touched); 0 for a bad rect.
    #[func]
    pub fn get_floor_revision(&self, origin: Vector2, span: f32) -> i64 {
        if !origin.is_finite() || !span.is_finite() || span <= 0.0 {
            return 0;
        }
        self.frame_queries()
            .floor_revision(origin, origin + Vector2::splat(span))
    }

    /// Returns scatter records `[x, height, z, yaw, scale, species]` for a patch, in world
    /// coordinates. The renderer draws one plant from patches of more than one size, and its
    /// cosmetic seed is keyed on the position it receives here; a position relative to the patch
    /// gave the same plant a different form in each.
    ///
    /// Species are 0 conifer, 1 broadleaf, 2 bush, 3 rock. Both grids are sized by the world's
    /// saved [`crate::simulation::vegetation::VegetationGenerator`], so the same save generates
    /// the same plants everywhere. The
    /// denser understory grid is generated only when `include_understory` is set, which the
    /// renderer does for near patches, because it draws that layer over a much shorter range.
    /// Sparse edits add one expected O(1) lookup per cell and O(A) authored output work.
    /// Indexed queries cost O(K * (log N + local hits)) for K bounded candidates
    /// after index preparation. A dirty building index can require one existing O(N) rebuild.
    /// Never called per tick.
    #[func]
    pub fn get_decorative_tree_patch(
        &self,
        origin: Vector2,
        span: f32,
        include_understory: bool,
    ) -> PackedFloat32Array {
        jobs::count_main_thread_query();
        if !span.is_finite() || span <= 0.0 || span > 1024.0 || !origin.is_finite() {
            return PackedFloat32Array::new();
        }
        let mut core = self.lock_core();
        // The generator reads the paint: the book adopted first (`docs/parcels.md` 18.4).
        core.adopt_book_and_seal_take();
        core.prepare_site_queries();
        PackedFloat32Array::from(
            decorative_tree_patch(&*core, origin, span, include_understory).as_slice(),
        )
    }

    /// Height for a loose stone on a natural slab, using the camera's triangle query.
    #[func]
    pub fn get_slab_height(&self, pos: Vector2) -> f32 {
        self.camera_ground(pos)
    }

    /// The forest floor's ground over the `span` metre square at `origin`, on a lattice of
    /// `step` metres, `n = round(span / step) + 1` points a side, row-major from `origin`:
    /// `heights` (PackedFloat32Array, the graded ground) and `open` (PackedByteArray, 1 where
    /// wild ground cover may grow, 2 for loose stones only. Both require natural ground: not a road deck, paving, a building pad, a field or water,
    /// the predicates `check_site` applies to wild plants, and not within a road's verge:
    /// Finnish roads run between cleared verges, so the floor keeps off them and the grass
    /// shows; a road's verge grows with its carriageway width, 1.5 to 6 m, else
    /// [`FLOOR_VERGE_M`]). Over water, `water_depth` and `water_level` (PackedFloat32Array) give the visible
    /// water's depth and its surface height at each point, 0 on land, so the shore's water
    /// plants stand in shallow water; water stays closed in `open`. Empty for a bad rect or over
    /// 256 steps a side. O((n + 2k)^2) surface queries, one gather an 8 m block over the pool,
    /// `k = ceil(6 m / step)` (the widest verge), then O(n^2 + r k^2) for the verge over the `r`
    /// road points; main thread, under the core lock.
    ///
    /// The heights are the graded ground, which on ungraded ground is the bilinear source; the
    /// terrain draws that ground as triangles over the source samples, on a diagonal and at a
    /// step only its renderer knows. So the source samples under the square come too, on the
    /// 64 m tile lattice around it: `base` (PackedFloat32Array, row-major), `base_first` (the
    /// first sample's grid index, Vector2i), `base_size` (Vector2i) and `cell_m`, the sample
    /// spacing, with which the floor puts its ground on the drawn triangles. O(samples).
    #[func]
    pub fn get_floor_ground(&self, origin: Vector2, span: f32, step: f32) -> VarDictionary {
        jobs::count_main_thread_query();
        if !origin.is_finite()
            || !span.is_finite()
            || !step.is_finite()
            || step < 0.25
            || span <= 0.0
            || span / step > 256.0
        {
            return VarDictionary::new();
        }
        let mut core = self.lock_core();
        core.prepare_site_queries();
        let world = &*core;
        let lattice = floor_lattice(world, origin, span, step);
        let mut out = VarDictionary::new();
        out.set("n", lattice.n as i64);
        out.set("heights", PackedFloat32Array::from(lattice.heights.as_slice()));
        out.set("open", PackedByteArray::from(lattice.open.as_slice()));
        out.set("margin", PackedByteArray::from(lattice.margin.as_slice()));
        out.set(
            "water_depth",
            PackedFloat32Array::from(lattice.water_depth.as_slice()),
        );
        out.set(
            "water_level",
            PackedFloat32Array::from(lattice.water_level.as_slice()),
        );
        floor_base_samples(&world.heightmap, origin, span, &mut out);
        out
    }

    /// The shore's water plants over `rect` (x world x, y world z) on the patch textures' 8 m
    /// texels, laid out as [`Self::get_biome_grid`]'s (`VEG-47`): `reed` and `lily`
    /// (PackedByteArray, one density a texel, 0 none to 255 full, row-major `width` x `height`),
    /// `sand` (the same of a painted beach's sand, `VEG-58`),
    /// `origin`, `texel_m`, and `revision`, which moves when an edit changed water that these
    /// texels' field reads (up to 512 m away) or a stroke reached the land type about them. Reeds
    /// stand in up to 1.3 m of sheltered water up to 150 m out from the shore, in patches with
    /// clear edges; lilies in 0.6-2.2 m of calmer water around and between them
    /// (`simulation::water::plants`). Each texel mixes the four water
    /// samples around its centre. None stand where a painted beach's sand runs on under the water
    /// (`VEG-58`). Empty for a bad rect, over 4,096 texels a side or before the
    /// first publication. From the per-frame publication, never the core lock: `O(texels)` over
    /// cached 512 m blocks; a block is built on its first read and after a water edit within
    /// reach, `O((B + 2P)^2 x 16)` (`B = P = 64` samples on an 8 m world).
    #[func]
    pub fn get_water_plant_grid(&self, rect: Rect2) -> VarDictionary {
        let mut cache = self.water_plants.lock().unwrap();
        WaterPlantGrid::read(&self.frame_queries(), &self.biome_map(), &mut cache, rect)
            .map_or_else(VarDictionary::new, |grid| grid.to_dictionary())
    }

    /// Reads [`Self::get_water_plant_grid`] over `rect` on the background pool, for a window too
    /// large for a frame (`RENDER-135`); [`Self::take_water_plant_window`] hands it over. False
    /// while an earlier one is out. `O(1)`.
    #[func]
    pub fn request_water_plant_window(&self, rect: Rect2) -> bool {
        self.water_plant_window
            .request(self.frame_queries(), self.biome_map(), rect)
    }

    /// The window asked for, as [`Self::get_water_plant_grid`] returns it, once: empty until it is
    /// read, and only `width` 0 if there was nothing to read or the world changed meanwhile.
    /// `O(texels)` copied.
    #[func]
    pub fn take_water_plant_window(&self) -> VarDictionary {
        self.water_plant_window
            .take(self.snapshot.read().unwrap().queries.world_epoch)
            .map_or_else(VarDictionary::new, |grid| {
                grid.map_or_else(|| vdict! { "width": 0 }, |grid| grid.to_dictionary())
            })
    }

    /// Moves when [`Self::get_water_plant_grid`] over the `span` metre square at `origin` may
    /// have changed: its water, or the land type a painted beach comes from. Dry ground shaped
    /// beside the water leaves it. -1 for a bad square. O(512 m blocks under the square), from
    /// the per-frame publication.
    #[func]
    pub fn get_water_plant_revision(&self, origin: Vector2, span: f32) -> i64 {
        let queries = self.frame_queries();
        let Some(surface) = &queries.surface else {
            return -1;
        };
        if !origin.is_finite() || !span.is_finite() || span <= 0.0 {
            return -1;
        }
        let water = crate::simulation::water::plants::revision_over(
            surface.water(),
            (origin.x, origin.y),
            (origin.x + span, origin.y + span),
        );
        let classes = self.biome_map().class_generation_over(
            (origin.x - BEACH_REACH_M, origin.y - BEACH_REACH_M),
            (
                origin.x + span + BEACH_REACH_M,
                origin.y + span + BEACH_REACH_M,
            ),
        );
        water.wrapping_add(classes) as i64
    }

    /// What brush preset `option` plants, for its menu thumbnail: a fixed handful of plants
    /// around the origin (one for a single kind, a stand of seven for a mix, four modules in a
    /// row for a hedge), packed 6 floats each like `yard_preview_plants`: x, 0, z, yaw, scale,
    /// then species | biased variant << 2. Empty for an unknown ordinal. Reads no world state;
    /// O(1).
    #[func]
    pub fn get_vegetation_preset_sample(&self, option: i64) -> PackedFloat32Array {
        let Some(preset) = preset(option) else {
            return PackedFloat32Array::new();
        };
        let mut packed = PackedFloat32Array::new();
        for plant in preset.sample() {
            for value in [
                plant.x,
                0.0,
                plant.z,
                plant.yaw,
                plant.scale,
                pack_species_variant(plant.species, plant.variant),
            ] {
                packed.push(value);
            }
        }
        packed
    }

    /// Removes generated and authored plants in a bounded disc, returning the actual count.
    /// Visits O((radius / cell_m + 1)^2) cells per layer, plus their authored edits.
    /// Pass the gesture's own `stroke` id on every stamp of a held drag, so the whole drag
    /// reverses as one undo step. Zero is a standalone edit and folds into nothing.
    #[func]
    pub fn remove_vegetation_at(&self, pos: Vector2, radius: f32, stroke: i64) -> i64 {
        remove_at(&mut self.lock_core(), pos, radius, stroke) as i64
    }

    /// Plants one plant of a brush preset, refusing obstructed footprints immediately.
    /// Checks a bounded neighborhood in both layers, including same-class generated plants.
    /// `option` indexes the preset table in `brush.rs`; an unknown ordinal plants nothing.
    #[func]
    pub fn add_vegetation_at(&self, pos: Vector2, option: i64) -> bool {
        add_at(&mut self.lock_core(), pos, option)
    }

    /// Plans the held pick a click would plant, without waiting for the core or rebuilding a
    /// stale site index: `false` means busy. A plant comes back as the six lanes of a vegetation
    /// patch record (with the visible ground height and the renderer's root offset) and the
    /// fixed-look flag set; a seventh lane gives the refusal code of a blocked candidate, and
    /// an integer refusal means no candidate. The size step is zero-based and clamped to 0–4.
    /// Visits a fixed neighborhood: O(A + S) for authored entries and local clearance
    /// candidates (terrain, roads, sites and lights), independent of total city population.
    #[func]
    pub fn preview_vegetation_pick_at(
        &self,
        pos: Vector2,
        option: i64,
        pick: i64,
        size_step: i64,
    ) -> Variant {
        // While a road commit's job holds the paint the generator cannot read it: busy.
        let Some(core) = Self::try_lock_shared_core(&self.core).filter(|c| !c.parcels.in_job())
        else {
            return false.to_variant();
        };
        let request = match PointAdd::for_pick(&core, pos, option) {
            Ok(request) => request,
            Err(reason) => return (reason as i64).to_variant(),
        };
        if !core.allocator.building_site_query_index_ready() {
            return false.to_variant();
        }
        let (plant, refusal) = match plan_add_pick(&core, request, pick as u32, size_step) {
            Ok((_, plant)) => (plant, None),
            Err((reason, plant)) => (plant, Some(reason)),
        };
        // The ghost stands where the placed plant will: an authored plant on the visible
        // surface, seated as the render product seats it.
        let surface = |x: f32, z: f32| bedrock::placement_height(&*core, Vector2::new(x, z));
        let mut record = [
            plant.x,
            root_height(&surface, &plant),
            plant.z,
            plant.yaw,
            if is_fallen_trunk(plant.species, plant.variant) {
                trunk_rise(&surface, plant.x, plant.z, plant.yaw)
            } else {
                plant.scale
            },
            pack_species_variant(plant.species, plant.variant),
            0.0,
        ];
        let len = if let Some(reason) = refusal {
            record[6] = f32::from(reason as u8);
            7
        } else {
            6
        };
        PackedFloat32Array::from(&record[..len]).to_variant()
    }

    /// Returns the point planner's full canopy mesh height for a zero-based renderer variant.
    /// The bridge checks this against Godot's built mesh. Unknown models return zero. O(1).
    #[func]
    pub fn get_vegetation_canopy_model_height_m(&self, species: i64, variant: i64) -> f32 {
        canopy_model_height_m(species as usize, variant as usize).unwrap_or(0.0)
    }

    /// Attempts to plant the same held pick shown by `preview_vegetation_pick_at`. Uses the low
    /// 32 bits of `pick` and clamps the zero-based size step to 0–4. O(A + S) in local authored
    /// entries and clearance candidates, plus preparation if the site index is stale.
    #[func]
    pub fn add_vegetation_pick_at(
        &self,
        pos: Vector2,
        option: i64,
        pick: i64,
        size_step: i64,
    ) -> bool {
        add_pick_at(&mut self.lock_core(), pos, option, pick as u32, size_step)
    }

    /// Scatters class-spaced plants immediately and returns the number added or restored.
    /// Tree/rock radii are bounded at 256 m; ground cover at 64 m. Two hashed darts per
    /// proposal cell plus local tombstone visits bound work independently of world size.
    /// Cost is O(P log P + P G + Q + local clearance), for P bounded proposals, G nearby
    /// owner cells and Q authored entries inspected. Candidate evaluation allocates nothing.
    /// One stamp adds at most one plant per 160 spacing squared, 10 stems/ha for trees, taken in
    /// a fixed rank over the 40 m clumping field and soft edge. Repeated stamps therefore thicken
    /// the stand step by step toward the preset's density and add nothing once it is reached.
    /// Calls are ordered input; each call resolves conflicts by rank and integer ties.
    /// Pass the gesture's own `stroke` id on every stamp so the drag reverses as one undo step.
    /// Zero is standalone. `option` selects the preset mix, acceptance and size band.
    #[func]
    pub fn paint_vegetation(&self, pos: Vector2, radius: f32, option: i64, stroke: i64) -> i64 {
        let limit = stamp_limit(option, radius);
        paint_at(&mut self.lock_core(), pos, radius, option, stroke, limit) as i64
    }

    /// Lays a clipped hedge from `from` to `to`, one module per metre facing along the row, and
    /// returns the number of modules planted. The row ends flush with its two ends. An end within
    /// 1.25 m of a hedge already standing moves onto that hedge's free end or side, and where the
    /// rows meet at an angle the new row runs on by half the old one's width to fill the corner.
    /// `option` must name a hedge preset in `brush.rs`; any other ordinal, or a row longer than
    /// 256 m, plants nothing. O(row length). Pass the gesture's `stroke` id so the row reverses
    /// as one undo step.
    #[func]
    pub fn plant_vegetation_line(
        &self,
        from: Vector2,
        to: Vector2,
        option: i64,
        stroke: i64,
    ) -> i64 {
        line_at(&mut self.lock_core(), from, to, option, stroke) as i64
    }

    /// Straight hedge runs standing in the patch at `origin`, for the distant hedge level: the
    /// modules of each row merged into boxes of at most 16 m, packed 6 floats each (centre x,
    /// ground height at the centre, centre z, yaw, length and the ground's rise along the run). O(m log m) in the patch's hedge modules.
    #[func]
    pub fn get_vegetation_hedge_runs(&self, origin: Vector2, span: f32) -> PackedFloat32Array {
        jobs::count_main_thread_query();
        if !span.is_finite() || span <= 0.0 || span > 1024.0 || !origin.is_finite() {
            return PackedFloat32Array::new();
        }
        // The runs stand on the graded surface, which reads the site index.
        let mut core = self.lock_core();
        core.prepare_site_queries();
        PackedFloat32Array::from(hedge_runs::hedge_runs(&*core, origin, span).as_slice())
    }

    /// Where a hedge end drawn at `pos` would land once `plant_vegetation_line` joins it to a
    /// hedge already standing; `pos` itself when no hedge is near. Lets the tool preview the row
    /// it will lay. O(k^2) in the few hedge modules within a couple of metres.
    #[func]
    pub fn snap_vegetation_line_end(&self, pos: Vector2) -> Vector2 {
        hedge_end_at(&self.lock_core(), pos)
    }

    /// Builds a vegetation patch's instance buffers from what the three queries above return
    /// for it (`RENDER-32-C`; [`crate::nodes::sim::render::vegetation_product`]): `placements`
    /// from `get_decorative_tree_patch`, `stand_cover` from `get_vegetation_stand_cover` and
    /// `hedge_runs` from `get_vegetation_hedge_runs` (drawn only outside the near band), for the
    /// patch whose minimum corner is `origin`. `settings` is (density, canopy near, canopy
    /// crossfade begin, canopy far, bush range, rock range); `catalogue` is the renderer's packed
    /// mesh catalogue, see `ProductCatalogue::from_lanes`. Static and pure: it takes no lock.
    ///
    /// Returns `batches` (eight ints a batch: species, level, variant, shadow caster, instance
    /// count, colour lane, custom lane, buffer index), `bounds` (fourteen floats a batch: the
    /// `MultiMesh` bounds, the shared instance bounds, each as position and size, then the
    /// visibility range begin and end), `buffers` (one `PackedFloat32Array` each, a caster sharing
    /// its impostor's), `tree_count` and `canopy_box`. Empty when `settings` or `catalogue` is
    /// malformed. O(P + R + B) for P placements, R runs and B batches.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub fn build_vegetation_product(
        placements: PackedFloat32Array,
        stand_cover: VarDictionary,
        hedge_runs: PackedFloat32Array,
        origin: Vector2,
        near_band: bool,
        caster: bool,
        settings: PackedFloat64Array,
        catalogue: PackedFloat32Array,
    ) -> VarDictionary {
        use crate::nodes::sim::render::vegetation_product as product;
        let (Some(settings), Some(catalogue)) = (
            product::ProductSettings::from_lanes(settings.as_slice()),
            product::ProductCatalogue::from_lanes(catalogue.as_slice()),
        ) else {
            godot_error!("build_vegetation_product: malformed settings or catalogue");
            return VarDictionary::new();
        };
        let cover_bytes = stand_cover
            .get("bytes")
            .and_then(|bytes| bytes.try_to::<PackedByteArray>().ok())
            .unwrap_or_default();
        let lane = |key: &str| {
            stand_cover
                .get(key)
                .and_then(|value| value.try_to::<i64>().ok())
                .unwrap_or(0)
        };
        let bounds = stand_cover
            .get("world_bounds")
            .and_then(|value| value.try_to::<Vector4>().ok())
            .unwrap_or(Vector4::ZERO);
        let inputs = product::ProductInputs {
            placements: placements.as_slice(),
            cover: (!cover_bytes.is_empty()).then(|| product::StandCover {
                bytes: cover_bytes.as_slice(),
                width: lane("width"),
                height: lane("height"),
                bounds: [bounds.x, bounds.y, bounds.z, bounds.w],
            }),
            runs: hedge_runs.as_slice(),
            origin: [origin.x, origin.y],
            span: f32::INFINITY,
            near_band,
            caster,
            settings,
        };
        product::with_product(&inputs, &catalogue, product_dictionary)
    }

    /// Sets the mesh catalogue the background patch products are built against (packed as for
    /// `build_vegetation_product`). Returns false, keeping the previous one, when malformed.
    #[func]
    pub fn set_vegetation_product_catalogue(&self, catalogue: PackedFloat32Array) -> bool {
        use crate::nodes::sim::render::vegetation_product::ProductCatalogue;
        let Some(catalogue) = ProductCatalogue::from_lanes(catalogue.as_slice()) else {
            godot_error!("set_vegetation_product_catalogue: malformed catalogue");
            return false;
        };
        self.vegetation_jobs.lock().unwrap().set_catalogue(catalogue);
        true
    }

    /// Vegetation patch jobs out: running, or finished and not yet polled.
    #[func]
    pub fn get_vegetation_jobs_in_flight(&self) -> i64 {
        self.vegetation_jobs.lock().unwrap().in_flight() as i64
    }

    /// Synchronous vegetation queries (`get_decorative_tree_patch`, `get_vegetation_stand_cover`,
    /// `get_vegetation_hedge_runs`) asked since the extension loaded. The renderer asks none
    /// (`RENDER-32-D`); the stream benchmark records the count each frame.
    #[func]
    pub fn get_vegetation_main_thread_queries(&self) -> i64 {
        jobs::main_thread_queries() as i64
    }

    /// Returns a vegetation-only patch revision; terrain payload generations are unaffected.
    #[func]
    pub fn get_vegetation_patch_generation(&self, key: Vector2i) -> i64 {
        self.lock_core()
            .vegetation_edits
            .patch_generation(pack_patch_key(key.x, key.y)) as i64
    }
}

impl SimulationNode {
    // What the land cover jobs need to start their snapshot taker (`RENDER-40`).
    fn land_cover_spawner(&self) -> land_cover_jobs::LandCoverSpawner {
        land_cover_jobs::LandCoverSpawner {
            core: Arc::clone(&self.core),
            jobs: Arc::clone(&self.land_cover_jobs),
            async_jobs: Arc::clone(&self.async_jobs),
            backdrop: Arc::clone(&self.backdrop),
        }
    }

    /// What the vegetation jobs need to start one another; the stream node pulls finished
    /// products through it (`RENDER-32-E`).
    pub(crate) fn vegetation_spawner(&self) -> jobs::Spawner {
        jobs::Spawner {
            core: Arc::clone(&self.core),
            turnstile: Arc::clone(&self.core_turnstile),
            jobs: Arc::clone(&self.vegetation_jobs),
            async_jobs: Arc::clone(&self.async_jobs),
        }
    }
}

/// What grows in a square of a yard, for what is set down there: the stems, and each straight
/// run of hedge by its ends.
pub(crate) struct YardPlants {
    pub(crate) stems: Vec<Vector2>,
    pub(crate) hedges: Vec<(Vector2, Vector2)>,
}

/// The plants in the square of `span` metres from `origin`, once the site queries are prepared.
/// O(the square's cells + its plants).
pub(crate) fn yard_plants(core: &SimCore, origin: Vector2, span: f32) -> YardPlants {
    let stems = decorative_tree_patch(core, origin, span, true);
    YardPlants {
        stems: stems.as_chunks::<6>().0.iter().map(|p| Vector2::new(p[0], p[2])).collect(),
        hedges: yard_hedges(core, origin, span),
    }
}

/// Hedge segments alone, without scattering trees for a ground clearance check.
pub(crate) fn yard_hedges(core: &SimCore, origin: Vector2, span: f32) -> Vec<(Vector2, Vector2)> {
    let runs = hedge_runs::hedge_runs(core, origin, span);
    (runs.as_chunks::<6>().0.iter())
        .map(|run| {
            let half = Vector2::new(run[3].cos(), -run[3].sin()) * (run[4] * 0.5);
            let at = Vector2::new(run[0], run[2]);
            (at - half, at + half)
        })
        .collect()
}

// `get_decorative_tree_patch` once the site queries are prepared.
fn decorative_tree_patch(
    core: &impl VegetationWorld,
    origin: Vector2,
    span: f32,
    include_understory: bool,
) -> Vec<f32> {
    let generator = *core.generator();
    let mut packed = scatter_layer(
        core,
        origin,
        span,
        generator.canopy_cell_m,
        CANOPY_SALT,
        true,
    );
    if include_understory {
        packed.extend(scatter_layer(
            core,
            origin,
            span,
            generator.understory_cell_m,
            UNDERSTORY_SALT,
            false,
        ));
    }
    packed
}

// The bridge form of a vegetation product; see `build_vegetation_product`.
fn product_dictionary(
    product: &crate::nodes::sim::render::vegetation_product::VegetationProduct,
) -> VarDictionary {
    let mut batches = Vec::with_capacity(product.batches.len() * 8);
    let mut bounds = Vec::with_capacity(product.batches.len() * 14);
    for batch in &product.batches {
        batches.extend_from_slice(&[
            i32::from(batch.species),
            i32::from(batch.lod),
            i32::from(batch.variant),
            i32::from(batch.proxy),
            batch.count as i32,
            i32::from(batch.colors),
            i32::from(batch.custom),
            batch.buffer as i32,
        ]);
        bounds.extend_from_slice(&batch.mesh_bounds.lanes());
        bounds.extend_from_slice(&batch.shared_bounds.lanes());
        bounds.extend_from_slice(&batch.range);
    }
    let mut buffers = VarArray::new();
    for index in 0..product.buffer_count() {
        buffers.push(&PackedFloat32Array::from(product.buffer(index)).to_variant());
    }
    let canopy = product.canopy_box;
    let mut data = VarDictionary::new();
    data.set("batches", PackedInt32Array::from(batches.as_slice()));
    data.set("bounds", PackedFloat32Array::from(bounds.as_slice()));
    data.set("buffers", buffers);
    data.set("tree_count", product.tree_count);
    data.set(
        "canopy_box",
        Aabb::new(
            Vector3::from_array(canopy.position),
            Vector3::from_array(canopy.size),
        ),
    );
    data
}

// One layout calculation, using exactly the fields published by get_terrain_patch_layout.
/// Terrain patch `key`'s land cover texel grid: its world rectangle `(min_x, min_z, size_x,
/// size_z)` and its texel counts, one 8 m texel past the patch on every side; `None` outside the
/// world. `world_size` and `span` are the terrain's and its render patches', as
/// [`PatchLayout::new`] reads them from the core (the render snapshot carries both). The biome
/// texture (`VEG-53`) uses it so its texels are the land cover's. `O(1)`.
pub(crate) fn patch_texel_grid(
    world_size: Vector2,
    span: f32,
    key: Vector2i,
) -> Option<(Vector4, usize, usize)> {
    let layout = PatchLayout {
        span,
        half_w: world_size.x * 0.5,
        half_h: world_size.y * 0.5,
    };
    let (first, end) = land_cover::texel_span(layout.origin(key)?, layout.span);
    let (origin, size) = (first * land_cover::TEXEL_M, (end - first) * land_cover::TEXEL_M);
    let texels = end - first;
    Some((
        Vector4::new(origin.x, origin.y, size.x, size.y),
        texels.x as usize,
        texels.y as usize,
    ))
}

/// Texels a side [`rect_texel_grid`] gives at most: 32 km, past any world.
pub(crate) const RECT_TEXEL_GRID_MAX: usize = 4096;

/// The smallest grid of the patch textures' 8 m texels (multiples of 8 m in world space) that
/// covers `rect` (x world x, y world z): its world rectangle `(min_x, min_z, size_x, size_z)` and
/// texel counts. `None` for a rect without area, not finite, or over [`RECT_TEXEL_GRID_MAX`]
/// texels a side. The CPU biome grid (`VEG-53`) uses it so its texels are the textures'. `O(1)`.
pub(crate) fn rect_texel_grid(rect: Rect2) -> Option<(Vector4, usize, usize)> {
    let end = rect.position + rect.size;
    let finite = [rect.position.x, rect.position.y, end.x, end.y]
        .iter()
        .all(|v| v.is_finite());
    if !finite || rect.size.x <= 0.0 || rect.size.y <= 0.0 {
        return None;
    }
    let first = (rect.position / land_cover::TEXEL_M).floor();
    let texels = (end / land_cover::TEXEL_M).ceil() - first;
    let limit = RECT_TEXEL_GRID_MAX as f32;
    if texels.x > limit || texels.y > limit {
        return None;
    }
    let (origin, size) = (first * land_cover::TEXEL_M, texels * land_cover::TEXEL_M);
    Some((
        Vector4::new(origin.x, origin.y, size.x, size.y),
        texels.x as usize,
        texels.y as usize,
    ))
}

// The share of a beach's sand at each texel's centre, 0 to 255, and the plants taken off the texels
// where it runs on under the water: people keep a beach's water open, and sand is poor ground for
// reeds. Without a beach in reach only an allocation, else O(texels + texels in the beaches' box
// x samples in reach).
fn beach_water(
    map: &crate::simulation::biome::BiomeMap,
    bounds: Vector4,
    width: usize,
    reed: &mut [u8],
    lily: &mut [u8],
) -> Vec<u8> {
    let mut sand = vec![0u8; reed.len()];
    let max = (bounds.x + bounds.z, bounds.y + bounds.w);
    let Some(field) = BeachField::over(map, (bounds.x, bounds.y), max) else {
        return sand;
    };
    let texel_m = bounds.z / width as f32;
    for (at, sand) in sand.iter_mut().enumerate() {
        let x = bounds.x + ((at % width) as f32 + 0.5) * texel_m;
        let z = bounds.y + ((at / width) as f32 + 0.5) * texel_m;
        let share = field.share(x, z);
        if share > 0.0 {
            *sand = (share * 255.0).round() as u8;
            // Open well before the sand ends, so no reeds stand on what is drawn as sand.
            let open = 1.0 - (share * 3.0).min(1.0);
            for plants in [&mut reed[at], &mut lily[at]] {
                *plants = (f32::from(*plants) * open).round() as u8;
            }
        }
    }
    sand
}

/// One class id byte per texel of a [`patch_texel_grid`] or [`rect_texel_grid`] (`bounds`, `width` x `height`),
/// row-major: the primary biome at each texel's centre, the dominant class of the four samples
/// around it (`BiomeMap::sample_grid`). `O(texels)`, one allocation.
pub(crate) fn biome_texels(
    map: &crate::simulation::biome::BiomeMap,
    bounds: Vector4,
    width: usize,
    height: usize,
) -> Vec<u8> {
    let half = land_cover::TEXEL_M * 0.5;
    use crate::simulation::biome::{Biome, BiomeSample};
    let mut samples = vec![BiomeSample::pure(Biome::MesicForest); width * height];
    map.sample_grid(
        bounds.x + half,
        bounds.y + half,
        land_cover::TEXEL_M,
        width,
        height,
        &mut samples,
    );
    samples.iter().map(|sample| sample.primary as u8).collect()
}

struct PatchLayout {
    span: f32,
    half_w: f32,
    half_h: f32,
}

impl PatchLayout {
    fn new(core: &SimCore) -> Self {
        let (w, h) = core.heightmap.world_size();
        Self {
            span: core.config.terrain_cell_m * core.heightmap.render_patch_interval_cells() as f32,
            half_w: w * 0.5,
            half_h: h * 0.5,
        }
    }

    // Patch `key`'s minimum corner, or `None` outside the world.
    fn origin(&self, key: Vector2i) -> Option<Vector2> {
        let inside = key.x >= 0
            && key.y >= 0
            && (key.x as f32 * self.span) < self.half_w * 2.0
            && (key.y as f32 * self.span) < self.half_h * 2.0;
        inside.then(|| {
            Vector2::new(
                key.x as f32 * self.span - self.half_w,
                key.y as f32 * self.span - self.half_h,
            )
        })
    }

    fn key(&self, x: f32, z: f32) -> i64 {
        pack_patch_key(
            ((x + self.half_w) / self.span).floor() as i32,
            ((z + self.half_h) / self.span).floor() as i32,
        )
    }

    fn reserve_count(&self, radius: f32) -> usize {
        ((radius * 2.0 / self.span).ceil() as usize + 2).pow(2)
    }
}

// The site index for the vegetation edits and the yards' publication, the simulation's own
// readers; the vegetation queries Godot asks ready only its site part (`ALLOC-05`).
fn prepare_sites(core: &mut SimCore) {
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
}

// What an edit of the vegetation readies first: the parcel book adopted, since the generator
// reads the paint (`docs/parcels.md` section 18.4, the book's rule of access), then the sites.
fn prepare_edit(core: &mut SimCore) {
    core.adopt_book_and_seal_take();
    prepare_sites(core);
}

fn grid(core: &impl VegetationWorld, layer: VegetationLayer) -> (f32, u32) {
    let generator = core.generator();
    let (cell_m, salt) = match layer {
        VegetationLayer::Canopy => (generator.canopy_cell_m, CANOPY_SALT),
        VegetationLayer::Understory => (generator.understory_cell_m, UNDERSTORY_SALT),
    };
    (cell_m, layer_base(salt, generator.config.seed))
}

fn cell_at(pos: Vector2, layer: VegetationLayer, cell_m: f32) -> VegetationCell {
    VegetationCell {
        layer,
        x: (pos.x / cell_m).floor() as i32,
        z: (pos.y / cell_m).floor() as i32,
    }
}

// Reject non-finite/unbounded bridge inputs before integer conversion or work reservation.
fn valid_disc(core: &SimCore, pos: Vector2, radius: f32) -> bool {
    let (w, h) = core.heightmap.world_size();
    pos.is_finite()
        && radius.is_finite()
        && (0.0..=1024.0).contains(&radius)
        && pos.x.abs() <= w * 0.5 + radius
        && pos.y.abs() <= h * 0.5 + radius
}

fn in_disc(plant: &Plant, pos: Vector2, radius: f32) -> bool {
    (plant.x - pos.x).powi(2) + (plant.z - pos.y).powi(2) <= radius * radius
}

fn disc_cells(
    pos: Vector2,
    radius: f32,
    cell_m: f32,
    layer: VegetationLayer,
) -> impl IndexedParallelIterator<Item = VegetationCell> {
    let first = cell_at(pos - Vector2::splat(radius), layer, cell_m);
    let last = cell_at(pos + Vector2::splat(radius), layer, cell_m);
    let nx = last.x - first.x + 1;
    let nz = last.z - first.z + 1;
    (0..nx * nz).into_par_iter().map(move |i| VegetationCell {
        layer,
        x: first.x + i % nx,
        z: first.z + i / nx,
    })
}

/// Exact source and value of a selected plant; vector compaction cannot retarget a command.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PlantTarget {
    cell: VegetationCell,
    generated: bool,
    /// Stored placement used for hover geometry and validation.
    pub(crate) plant: Plant,
}

/// Removes exactly one validated source, journaling the same cell and patch as area edits.
pub(crate) fn remove_target(core: &mut SimCore, target: PlantTarget) -> bool {
    let (removed, added) = core.vegetation_edits.cell(target.cell);
    let (step, salt) = grid(core, target.cell.layer);
    let valid = if target.generated {
        !removed && evaluate_cell(core, target.cell, step, salt) == Some(target.plant)
    } else {
        added.contains(&target.plant)
    };
    if !valid {
        return false;
    }
    let key = PatchLayout::new(core).key(target.plant.x, target.plant.z);
    let mut undo = VegetationEditUndo::for_stroke(0);
    undo.record_cell(
        target.cell,
        core.vegetation_edits.snapshot_cell(target.cell),
    );
    undo.record_patch(key);
    if target.generated {
        core.vegetation_edits.set_removed(target.cell, true);
        core.vegetation_edits.bump_patch(key);
    } else {
        let mut found = false;
        core.vegetation_edits.remove_added(target.cell, |p| {
            if !found && *p == target.plant {
                found = true;
                Some(key)
            } else {
                None
            }
        });
    }
    core.push_vegetation_undo(undo);
    true
}

/// Finds the nearest visible plant and its hover radius within a fixed 4 m cursor disc.
/// Visits O(K + A) local candidates/additions with indexed footprint queries, where K is
/// bounded by the two grid spacings and A counts additions in those cells, not the world.
/// Allocates nothing per candidate; ties use layer, row-major cell, then authored order.
/// The caller must prepare the building-site query index before this immutable lookup.
pub(crate) fn plant_at(core: &SimCore, pos: Vector2) -> Option<(PlantTarget, f32)> {
    const PICK_RADIUS_M: f32 = 4.0;
    if !valid_disc(core, pos, PICK_RADIUS_M) {
        return None;
    }
    let mut best = None;
    for layer in [VegetationLayer::Canopy, VegetationLayer::Understory] {
        let (cell_m, salt) = grid(core, layer);
        // Godot's main thread picks plants under the cursor: shared pool (CODE-17).
        let nearest = crate::thread_pools::install(|| {
            disc_cells(pos, PICK_RADIUS_M, cell_m, layer)
                .enumerate()
                .filter_map(|(cell_order, cell)| {
                    let (removed, added) = core.vegetation_edits.cell(cell);
                    let generated = if removed {
                        None
                    } else {
                        evaluate_cell(core, cell, cell_m, salt)
                    };
                    generated
                        .iter()
                        .map(|p| (0, p))
                        .chain(added.iter().enumerate().map(|(i, p)| (i + 1, p)))
                        .filter(|(order, p)| {
                            in_disc(p, pos, PICK_RADIUS_M)
                                && (*order == 0 || placement::authored_clear(core, p))
                        })
                        .map(|(order, p)| {
                            let distance = (p.x - pos.x).powi(2) + (p.z - pos.y).powi(2);
                            (
                                distance,
                                cell_order,
                                order,
                                PlantTarget {
                                    cell,
                                    generated: order == 0,
                                    plant: *p,
                                },
                            )
                        })
                        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)))
        });
        if let Some((distance, _, _, plant)) = nearest {
            // Strict replacement retains canopy first on a cross-layer distance tie.
            if best.is_none_or(|(best_distance, _)| distance < best_distance) {
                best = Some((distance, plant));
            }
        }
    }
    let (_, target) = best?;
    Some((target, land_cover::crown_radius(&target.plant)))
}

/// Clears O(K + A) local candidates/additions through the brush's edit and undo journal.
pub(crate) fn remove_at(core: &mut SimCore, pos: Vector2, radius: f32, stroke: i64) -> usize {
    if !valid_disc(core, pos, radius) {
        return 0;
    }
    prepare_edit(core);
    let layout = PatchLayout::new(core);
    let mut removed = 0;
    let mut undo = VegetationEditUndo::for_stroke(stroke);
    for layer in [VegetationLayer::Canopy, VegetationLayer::Understory] {
        let (cell_m, salt) = grid(core, layer);
        // Read-only parallel planning never allocates inside a candidate body. Serialized
        // commits preserve deterministic authored order and exclusive indexed-store ownership.
        // Godot's main thread erases with the brush: shared pool (CODE-17).
        let plans: Vec<_> = crate::thread_pools::install(|| {
            disc_cells(pos, radius, cell_m, layer)
                .map(|cell| {
                    let (tombstoned, added) = core.vegetation_edits.cell(cell);
                    let generated = if tombstoned {
                        None
                    } else {
                        evaluate_cell(core, cell, cell_m, salt).filter(|p| in_disc(p, pos, radius))
                    };
                    (generated.is_some() || added.iter().any(|p| in_disc(p, pos, radius)))
                        .then_some((cell, generated))
                })
                .collect()
        });
        let changed_cells = plans.iter().flatten().count();
        if changed_cells == 0 {
            continue;
        }
        core.vegetation_edits
            .reserve(changed_cells, layout.reserve_count(radius));
        for (cell, generated) in plans.into_iter().flatten() {
            // Recorded before the cell is touched, so the journal holds the state this
            // stroke found rather than the one it leaves behind.
            undo.record_cell(cell, core.vegetation_edits.snapshot_cell(cell));
            if let Some(plant) = generated {
                core.vegetation_edits.set_removed(cell, true);
                let key = layout.key(plant.x, plant.z);
                core.vegetation_edits.bump_patch(key);
                undo.record_patch(key);
                removed += 1;
            }
            removed += core.vegetation_edits.remove_added(cell, |plant| {
                in_disc(plant, pos, radius).then(|| {
                    let key = layout.key(plant.x, plant.z);
                    undo.record_patch(key);
                    key
                })
            });
        }
    }
    core.push_vegetation_undo(undo);
    removed
}

// One grid pass. Kept out of the entry point so the two layers cannot share acceptance state,
// the caller reads as two independent passes, and a test can drive a layer without an engine.
pub(crate) fn scatter_layer(
    core: &impl VegetationWorld,
    origin: Vector2,
    span: f32,
    cell_m: f32,
    layer_salt: u32,
    canopy: bool,
) -> Vec<f32> {
    let generator = core.generator();
    let salt = layer_base(layer_salt, generator.config.seed);
    let x0 = (origin.x / cell_m).floor() as i32;
    let z0 = (origin.y / cell_m).floor() as i32;
    let nx = ((origin.x + span) / cell_m).ceil() as i32 - x0;
    let nz = ((origin.y + span) / cell_m).ceil() as i32 - z0;
    let layer = if canopy {
        VegetationLayer::Canopy
    } else {
        VegetationLayer::Understory
    };
    // An unedited grid range pays nothing for the edit store: a handful of coarse block tests
    // replace a lookup per cell, which is the whole per-cell cost of an untouched patch. An
    // authored plant lives in the cell that contains it, so the cell range covers both kinds.
    let edited = core
        .edits()
        .any_in_cell_range(layer, (x0, x0 + nx - 1), (z0, z0 + nz - 1));
    if !edited && !generator.config.enabled {
        return Vec::new();
    }
    // Indexed collect preserves generator order regardless of Rayon scheduling. Edited patches
    // add one lookup per cell; neither branch allocates in the parallel per-cell body.
    let record = |i: i32| {
        let cell = VegetationCell {
            layer,
            x: x0 + i % nx,
            z: z0 + i / nx,
        };
        let (removed, added): (bool, &[Plant]) = if edited {
            core.edits().cell(cell)
        } else {
            (false, &[])
        };
        let generated = if removed {
            None
        } else {
            evaluate_cell(core, cell, cell_m, salt)
        };
        (generated, added)
    };
    // Godot's main thread asks for patches: shared pool (CODE-17). A background worker's
    // snapshot query runs sequentially (`VegetationWorld::parallel`, `RENDER-32-D`).
    let records: Vec<_> = if core.parallel() {
        crate::thread_pools::install(|| (0..nx * nz).into_par_iter().map(record).collect())
    } else {
        (0..nx * nz).map(record).collect()
    };
    let capacity = records
        .iter()
        .map(|(generated, added)| usize::from(generated.is_some()) + added.len())
        .sum::<usize>()
        * 6;
    // A road, building or terraform placed after an authored plant must clear it, exactly as one
    // placed before it does: clearance is re-evaluated every fetch rather than destroying the
    // stored placement, so a plant under a new surface is hidden and returns if that surface is
    // removed, which is already how a generated candidate behaves. Generated candidates were
    // cleared inside evaluate_cell, so only the authored ones are tested here: one parallel pass
    // and one allocation for the whole patch, and neither for a patch with no authored plant.
    let clearances: Vec<bool> = if !records.iter().any(|(_, added)| !added.is_empty()) {
        Vec::new()
    } else if core.parallel() {
        crate::thread_pools::install(|| {
            records
                .par_iter()
                .flat_map_iter(|(_, added)| added.iter())
                .map(|plant| placement::authored_clear(core, plant))
                .collect()
        })
    } else {
        records
            .iter()
            .flat_map(|(_, added)| added.iter())
            .map(|plant| placement::authored_clear(core, plant))
            .collect()
    };
    let mut remaining = clearances.as_slice();
    let mut packed = Vec::with_capacity(capacity);
    // Flatten in cell/insertion order into one reserved payload. Only current terrain height is
    // sampled for an authored plant's render Y; it keeps its authored position, yaw and scale.
    for (generated, added) in &records {
        // Both walks cover the same records in the same order, so this hands each cell exactly
        // its own verdicts; a desynchronised pass would panic here rather than misplace one.
        let (cell_clearances, rest) = remaining.split_at(added.len());
        remaining = rest;
        for (plant, clear, authored) in generated.iter().map(|plant| (plant, true, false)).chain(
            added
                .iter()
                .zip(cell_clearances)
                .map(|(p, &c)| (p, c, true)),
        ) {
            let &Plant {
                x,
                z,
                yaw,
                scale,
                species,
                variant,
            } = plant;
            if !clear {
                continue;
            }
            if x < origin.x || z < origin.y || x >= origin.x + span || z >= origin.y + span {
                continue;
            }
            // An authored plant stands on the visible surface (a yard's pad or a road deck
            // where one owns the point); a generated plant, cleared off every such surface,
            // stands on the graded ground (`TERRAIN-07-F`).
            let height = |x: f32, z: f32| {
                if authored {
                    bedrock::placement_height(core, Vector2::new(x, z))
                } else {
                    ground_height(core, x, z)
                }
            };
            // A hedge module is never scaled, so its scale lane carries the ground's rise along
            // the row across its one metre instead, and the renderer shears the module to it.
            // Without it every module sat level at its own centre and a row climbed in steps.
            let lane_four = if brush::is_hedge(species, variant) {
                let (dx, dz) = (yaw.cos() * 0.5, -yaw.sin() * 0.5);
                height(x + dx, z + dz) - height(x - dx, z - dz)
            } else if is_fallen_trunk(species, variant) {
                trunk_rise(&height, x, z, yaw)
            } else {
                scale
            };
            packed.extend_from_slice(&[
                x,
                root_height(&height, plant),
                z,
                yaw,
                lane_four,
                pack_species_variant(species, variant),
            ]);
        }
    }
    packed
}

// The graded ground the terrain renders at a point (`TERRAIN-07-F`). The site index must be
// ready.
fn ground_height(core: &impl VegetationWorld, x: f32, z: f32) -> f32 {
    core.with_surface(|surface, scratch| {
        surface.ground_height_at(f64::from(x), f64::from(z), scratch) as f32
    })
}

// A tree's root flare covers slopes; a hedge or yard shrub only settles into the lawn.
// Where a plant's origin stands on the ground `height` answers: a rock on the lowest ground
// under its footprint, not on its centre (at the centre with the fixed sink, a boulder's downhill
// edge floated on any slope steeper than the sink over its half-width), every other plant on its
// centre; then sunk. The render product and the placement preview both take it, so a placed
// plant lands where its ghost stood.
fn root_height(height: &impl Fn(f32, f32) -> f32, plant: &Plant) -> f32 {
    let &Plant {
        x,
        z,
        yaw,
        scale,
        species,
        variant,
    } = plant;
    let y = if is_fallen_trunk(species, variant) {
        height(x, z)
    } else if is_dead_wood(species, variant) {
        rock_seat(height, x, z, yaw, scale * 0.5)
    } else if brush::PlantClass::of(species, variant) == brush::PlantClass::Rock {
        rock_seat(height, x, z, yaw, scale)
    } else {
        height(x, z)
    };
    y - plant_sink(species, variant)
}

// Half the length a fallen trunk is laid by, metres: most of it, less its thin top.
const TRUNK_REST_M: f32 = 3.0;

// The ground's rise a metre along a fallen trunk. O(1), two height reads.
fn trunk_rise(height: &impl Fn(f32, f32) -> f32, x: f32, z: f32, yaw: f32) -> f32 {
    let (dx, dz) = (yaw.cos() * TRUNK_REST_M, -yaw.sin() * TRUNK_REST_M);
    (height(x + dx, z + dz) - height(x - dx, z - dz)) / (2.0 * TRUNK_REST_M)
}

// The half-width of a typical rock model at scale 1, metres: the pack's six run from 0.29 to 1.36
// and the renderer picks one from the plant's seed, after placement.
const ROCK_SEAT_RADIUS_M: f32 = 0.6;

// The ground a rock beds on: the lowest of its centre and four points at its footprint's
// half-width along and across its yaw. O(1), five height reads.
fn rock_seat(height: &impl Fn(f32, f32) -> f32, x: f32, z: f32, yaw: f32, scale: f32) -> f32 {
    let r = ROCK_SEAT_RADIUS_M * scale;
    let (along, across) = (
        (yaw.cos() * r, -yaw.sin() * r),
        (yaw.sin() * r, yaw.cos() * r),
    );
    [along, (-along.0, -along.1), across, (-across.0, -across.1)]
        .into_iter()
        .map(|(dx, dz)| height(x + dx, z + dz))
        .fold(height(x, z), f32::min)
}

// How far a plant's origin sits below the ground. Trunks and rocks go 0.25 m deep so they stay
// seated on a slope; the ground layer's dwarf shrubs are 6-15 cm tall, so they sit only deep
// enough to hide their base (a 0.25 m sink buried them whole).
fn plant_sink(species: u8, variant: u8) -> f32 {
    // Stumps and trunks are modelled with their underside in the ground.
    if is_dead_wood(species, variant) {
        return 0.02;
    }
    match brush::PlantClass::of(species, variant) {
        brush::PlantClass::Landscape | brush::PlantClass::Garden => 0.05,
        brush::PlantClass::Ground => 0.03,
        brush::PlantClass::Tree | brush::PlantClass::Rock => 0.25,
    }
}

/// Plants the loaded world's starting plants (`TERRAIN-106`) and leaves out the lone trees the
/// generator would dot over its meadows, which such a world places itself; the young growth of a
/// forest's edge stays, and a generated plant in a starting plant's way gives way to it. A plant
/// whose site is built over or not level is left out; returns the number left out. Nothing to
/// undo. A world without starting plants, or a new game without vegetation, is untouched.
/// `O(canopy cells + plants)`.
pub(crate) fn lay_starting_plants(core: &mut SimCore) -> usize {
    use crate::simulation::biome::Biome;
    let plants = core.world_starting_plants.clone();
    if plants.is_empty() || !core.vegetation.config.enabled {
        return 0;
    }
    prepare_edit(core);
    let layout = PatchLayout::new(core);
    let (cell_m, salt) = grid(core, VegetationLayer::Canopy);
    let (w, h) = core.heightmap.world_size();
    let half = |side: f32| (side * 0.5 / cell_m).ceil() as i32;
    let (cols, rows) = (half(w), half(h));
    let open_accept = core.vegetation.canopy_accept(false);
    let lone: Vec<_> = crate::thread_pools::install(|| {
        (-rows..rows)
            .into_par_iter()
            .flat_map_iter(|z| {
                (-cols..cols).filter_map(move |x| {
                    (unit(x, z, salt.wrapping_add(6)) <= open_accept).then_some(VegetationCell {
                        layer: VegetationLayer::Canopy,
                        x,
                        z,
                    })
                })
            })
            .filter_map(|cell| Some((cell, generated_candidate(&*core, cell, cell_m, salt)?)))
            .filter(|(_, tree)| core.biome_map.class_at(tree.x, tree.z) == Biome::Meadow)
            .collect()
    });
    core.vegetation_edits.reserve(lone.len() + plants.len(), 0);
    for (cell, tree) in lone {
        core.vegetation_edits.set_removed(cell, true);
        core.vegetation_edits.bump_patch(layout.key(tree.x, tree.z));
    }
    let mut left_out = 0;
    for plant in plants {
        let clear = placement::authored_clear(core, &plant);
        if clear {
            for (cell, other) in placement::generated_in_the_way(core, &plant) {
                core.vegetation_edits.set_removed(cell, true);
                core.vegetation_edits.bump_patch(layout.key(other.x, other.z));
            }
        }
        if !clear || placement::occupied(core, &plant) {
            left_out += 1;
            debug_log!(
                "world-editor",
                "starting plant left out: species {} at {}, {}, {}",
                plant.species,
                plant.x,
                plant.z,
                if clear { "taken" } else { "no clear ground" }
            );
            continue;
        }
        let cell = cell_at(Vector2::new(plant.x, plant.z), VegetationLayer::Canopy, cell_m);
        core.vegetation_edits.add(cell, plant);
        core.vegetation_edits.bump_patch(layout.key(plant.x, plant.z));
    }
    left_out
}

// The generator decision has one implementation for rendering, picking and painting.
fn evaluate_cell(
    core: &impl VegetationWorld,
    cell: VegetationCell,
    cell_m: f32,
    salt: u32,
) -> Option<Plant> {
    // A forest area's bare compartments refuse the generator's plants of both layers, beside the
    // test by which worked land does (`ECON-82` round F3a); a plant of the brush stands.
    generated_candidate(core, cell, cell_m, salt)
        .filter(|plant| !core.felled(Vector2::new(plant.x, plant.z)))
        .filter(|plant| placement_clear(core, plant.x, plant.z, cell.layer))
        .filter(|plant| !core.on_lot(Vector2::new(plant.x, plant.z)))
        .filter(|plant| {
            // An undergrowth tree needs a small tree's room: more than a shrub, less than a stem
            // of the canopy, so a roadside's young trees stand near the verge.
            // A fallen trunk keeps its ends off the verge too.
            cell.layer != VegetationLayer::Understory
                || (f32::from(plant.species) >= SPECIES_BUSH
                    && !is_fallen_trunk(plant.species, plant.variant))
                || (clear_site(
                    core,
                    plant.x,
                    plant.z,
                    UNDERGROWTH_CLEAR_RADIUS_M,
                    3.0,
                    false,
                ) && tree_clearance::clear(core, plant.x, plant.z))
        })
}

// Keep intrinsic generation separate so occupancy rejects distant stems before querying
// their surface footprint. Rendering still evaluates the same decision and clearance.
fn generated_candidate(
    core: &impl VegetationWorld,
    cell: VegetationCell,
    cell_m: f32,
    salt: u32,
) -> Option<Plant> {
    let generator = core.generator();
    if !generator.config.enabled {
        return None;
    }
    let (cx, cz) = (cell.x, cell.z);
    let canopy = cell.layer == VegetationLayer::Canopy;
    let [x, z, yaw, scale] = candidate(cx, cz, cell_m, salt);
    if !inside_world(core, x, z) {
        return None;
    }
    // The biome sets what grows (`VEG-03`); the world's land cover whether it is forest.
    let biome_map = core.biome_map();
    let biome = biome_map.class_at(x, z);
    let land_cover = biome_map.land_cover();
    use crate::simulation::biome::{Biome, LandCover};
    // The one rule of painted land (`docs/parcels.md` section 18.4): where the parcel paint is not
    // none the generator reads "not in a stand", so a yard, green land and a park take the open
    // planting. The paint is read only inside a stand: at most one raster read a candidate.
    let in_stand = land_cover == LandCover::StandField
        && generator.in_stand(x, z)
        && !core.painted(x, z);
    let forest = site::forested(land_cover, biome, in_stand);
    let mut profile = generator.stand_profile(biome, land_cover, forest);
    let rock = !canopy && hash(cx, cz, salt.wrapping_add(5)).is_multiple_of(8);
    let roll = unit(cx, cz, salt.wrapping_add(6));
    let mut clump = 0.0;
    // Keep established stems intact. Only a rejected, non-rock meadow
    // candidate can become young growth. No new cells or clearance path.
    if biome == Biome::Meadow && !forest && !rock {
        let base = if canopy { profile.canopy } else { profile.understory };
        if roll > base {
            profile = profile.meadow_fringe(biome_map.biome_at(x, z));
            // Young birch and alder gather in clumps along a road through open land. The roads
            // are asked only inside a clump.
            clump = roadside_clump(x, z, generator.config.seed);
            if clump > 0.0 && tree_clearance::road_edge(core, x, z, ROADSIDE_REACH_M) {
                profile = profile.roadside_growth(clump);
            } else {
                clump = 0.0;
            }
        }
    }
    // One field for both layers, so a stand's young trees follow its old ones.
    let lead = || stand_lead(x, z, generator.config.seed);
    let (species, variant, density) = if canopy {
        let mut mix = profile.mix;
        if forest && roll <= profile.canopy {
            if biome == Biome::MesicForest {
                mix = mix.in_stand(lead());
            }
            mix = mix.toward_meadow(|| biome_map.biome_at(x, z));
        }
        let (species, variant) = canopy_tree(mix, cx, cz, salt);
        (species, variant, profile.canopy)
    } else if rock {
        // Rocks are an accent, not ground cover: at bush density they read as
        // scattered debris across every open field. They are geology rather than
        // forest, so the density dial does not move them: the rate is per area, scaled
        // by the grid's cell against the one it was set on.
        let area = (cell_m / ROCK_REFERENCE_CELL_M).powi(2);
        (
            SPECIES_ROCK,
            VARIANT_FROM_SEED,
            (profile.rock * area).min(1.0),
        )
    } else {
        (SPECIES_BUSH, VARIANT_FROM_SEED, profile.understory)
    };
    if roll > density {
        return None;
    }
    // The lot of a building the player placed reads as painted land does (`VEG-44`). Asked only of
    // a plant that stands by its forest alone: one bounded site lookup.
    let open = if canopy {
        generator.canopy_accept(false)
    } else {
        generator.understory_accept(false)
    };
    if forest && !rock && roll > open && core.on_placed_lot(Vector2::new(x, z)) {
        return None;
    }

    // Resolve only wild bushes here, before clearance, occupancy or
    // publication. Authored plants and yards keep their original choices.
    let variant = if species == SPECIES_BUSH {
        // Painted lawns clear volunteer shrubs, leaving authored plantings intact.
        if biome.grass_care()[0] != 0 {
            return None;
        }
        match crate::nodes::sim::render::vegetation_product::scattered_bush_pin(x, z) {
            Some(pin) => pin,
            None => {
                // The slots of the retired ground forms: undergrowth trees take a few of them,
                // and a roadside clump all the slots its density let through.
                if clump > 0.0 {
                    let (species, pin, scale) =
                        undergrowth_tree(biome, profile.mix, ROADSIDE_LEAD, || true, cx, cz, salt)?;
                    return Some(Plant {
                        x,
                        z,
                        yaw,
                        scale,
                        species,
                        variant: pin,
                    });
                }
                if !forest
                    || land_cover != LandCover::Surveyed
                    || bedrock::reserved(core, Vector2::new(x, z))
                {
                    return None;
                }
                let slots = profile.understory * EMPTY_SLOT_SHARE * 10_000.0 / (cell_m * cell_m);
                if let Some(dead) = dead_wood(core, biome, slots, cell, salt, [x, z, scale]) {
                    return Some(dead);
                }
                if profile.height < STOREY_MIN_HEIGHT {
                    return None;
                }
                if biome == Biome::MesicForest
                    && let Some((species, pin, scale)) =
                        grove_stem(profile.mix, lead(), slots, cx, cz, salt)
                {
                    return Some(Plant {
                        x,
                        z,
                        yaw,
                        scale,
                        species,
                        variant: pin,
                    });
                }
                let edge =
                    || tree_clearance::road_edge(core, x, z, tree_clearance::ROAD_EDGE_REACH_M);
                let (species, pin, scale) =
                    undergrowth_tree(biome, profile.mix, lead(), edge, cx, cz, salt)?;
                return Some(Plant {
                    x,
                    z,
                    yaw,
                    scale,
                    species,
                    variant: pin,
                });
            }
        }
    } else {
        variant
    };
    let pos = Vector2::new(x, z);
    if bedrock::reserved(core, pos) {
        return None;
    }
    // Exact on the generic profile (a factor of 1).
    let mut scale = scale * profile.height;
    let mut variant = variant;
    if forest && land_cover == LandCover::Surveyed && profile.height >= STOREY_MIN_HEIGHT {
        if canopy {
            if let Some((pin, size)) = dead_tree(biome, species, variant, cx, cz, salt) {
                return Some(Plant {
                    x,
                    z,
                    yaw,
                    scale: size,
                    species: SPECIES_BROADLEAF as u8,
                    variant: pin,
                });
            }
            (scale, variant) = storey_tree(species, variant, scale, cx, cz, salt);
        } else if species == SPECIES_BUSH {
            scale = wild_shrub_scale(variant, cx, cz, salt);
        }
    }

    Some(Plant {
        x,
        z,
        yaw,
        scale,
        species: species as u8,
        variant,
    })
}

// Stands lower than this (mires, clearcuts) are small already and keep their one storey.
const STOREY_MIN_HEIGHT: f32 = 0.75;
// The upper storey of a surveyed forest against the generator's scale band: it puts the drawn
// stems at 10-25 m around 17 m, the stand mean heights of 474 plots in Varkaus (17.0 m, standard
// deviation 5.1 m; Silva Fennica 42(4), article 237).
const UPPER_STOREY_SCALE: f32 = 0.88;
// Share of the canopy stems that stand under the others, and their heights in metres.
const LOWER_STOREY_SHARE: f32 = 0.25;
const LOWER_STOREY_M: (f32, f32) = (4.0, 11.0);
// Share of the lower storey's broadleaves that are rowan.
const LOWER_STOREY_ROWAN: f32 = 0.4;
// Share of the retired ground forms' understory slots that grow an undergrowth tree in the middle
// of a grove, and the trees' heights in metres. They stand on the understory grid, so they add stems.
const UNDERGROWTH_SHARE: f32 = 0.08;
// The same in a mesic forest, where spruce seeds itself under every stand.
const MESIC_UNDERGROWTH_SHARE: f32 = 0.18;
// The share of those slots that grow a tree of the forest's edge beside a road.
const ROAD_EDGE_SHARE: f32 = 0.70;
// The stand lead of a roadside clump in a meadow: birch, alder and rowan, few spruces.
const ROADSIDE_LEAD: f32 = 1.0;
const UNDERGROWTH_M: (f32, f32) = (2.2, 6.5);
const ROAD_EDGE_M: (f32, f32) = (2.4, 9.0);

// A surveyed stand's stem: one of the upper storey, or a young or suppressed tree under it, drawn
// from the smallest model of its kind. The stem count and the positions do not change.
fn storey_tree(species: f32, pin: u8, scale: f32, cx: i32, cz: i32, salt: u32) -> (f32, u8) {
    let kind = |pin: u8| canopy_model(species as usize, usize::from(pin).wrapping_sub(1));
    let Some((tree, _)) = kind(pin) else {
        return (scale, pin);
    };
    if !matches!(tree, CanopyKind::Alder | CanopyKind::Rowan)
        && unit(cx, cz, salt.wrapping_add(20)) < LOWER_STOREY_SHARE
    {
        let small = match tree {
            CanopyKind::Pine => 4,
            CanopyKind::Spruce => 9,
            _ if unit(cx, cz, salt.wrapping_add(21)) < LOWER_STOREY_ROWAN => {
                ROWAN_FIRST_VARIANT + 3
            }
            _ => 4,
        };
        let (low, high) = LOWER_STOREY_M;
        let height = low + (high - low) * unit(cx, cz, salt.wrapping_add(22));
        if let Some((_, model)) = kind(small) {
            return (height / model, small);
        }
    }
    (scale * UPPER_STOREY_SCALE, pin)
}

// The share of the understory's slots that neither a rock nor a scattered shrub takes.
const EMPTY_SLOT_SHARE: f32 = 7.0 / 8.0 * 4.0 / 6.0;

// Stumps and fallen trunks a hectare, and the share of the canopy's stems that died standing. A
// thinned Finnish stand has several hundred stumps a hectare, nearly all sunk into the moss; these
// are the ones that still show.
fn dead_wood_rates(biome: crate::simulation::biome::Biome) -> (f32, f32, f32) {
    use crate::simulation::biome::Biome;
    match biome {
        Biome::MesicForest => (45.0, 14.0, 0.020),
        Biome::HerbRichForest => (25.0, 16.0, 0.025),
        Biome::DryHeathForest => (35.0, 6.0, 0.015),
        Biome::RockyForest => (8.0, 5.0, 0.030),
        Biome::SpruceMire => (8.0, 16.0, 0.050),
        Biome::PineMire => (0.0, 5.0, 0.040),
        Biome::Lakeshore => (0.0, 8.0, 0.030),
        Biome::Esker => (25.0, 4.0, 0.010),
        Biome::Clearcut => (90.0, 4.0, 0.0),
        _ => (0.0, 0.0, 0.0),
    }
}

// A canopy stem that died standing, as (pin, scale): a spruce keeps its fine twigs for years, a
// pine stands bare and silver, and either may have snapped.
fn dead_tree(
    biome: crate::simulation::biome::Biome,
    species: f32,
    pin: u8,
    cx: i32,
    cz: i32,
    salt: u32,
) -> Option<(u8, f32)> {
    if unit(cx, cz, salt.wrapping_add(28)) >= dead_wood_rates(biome).2 {
        return None;
    }
    let snapped = unit(cx, cz, salt.wrapping_add(29)) < 0.3;
    let model = match canopy_model(species as usize, usize::from(pin).wrapping_sub(1))?.0 {
        _ if snapped => 1,
        CanopyKind::Spruce => 0,
        CanopyKind::Pine => 2,
        _ => 1,
    };
    let scale = 0.80 + 0.45 * unit(cx, cz, salt.wrapping_add(30));
    Some((SNAG_FIRST_VARIANT + model + 1, scale))
}

// How far a fallen trunk's ground may bend from a straight line under it, metres.
const TRUNK_BEND_M: f32 = 0.14;
// The room between a fallen trunk's axis and a standing stem, metres.
const TRUNK_STEM_ROOM_M: f32 = 0.7;

// A stump or a fallen trunk in one of the understory's empty slots, `slots` of them a hectare. A
// trunk lies roughly along the contour, where the ground carries it and no stem stands in its way.
fn dead_wood(
    core: &impl VegetationWorld,
    biome: crate::simulation::biome::Biome,
    slots: f32,
    cell: VegetationCell,
    salt: u32,
    [x, z, scale]: [f32; 3],
) -> Option<Plant> {
    use crate::simulation::biome::Biome;
    let (stumps, trunks, _) = dead_wood_rates(biome);
    let roll = |k: u32| unit(cell.x, cell.z, salt.wrapping_add(k));
    let slot = roll(31) * slots;
    if slot >= stumps + trunks {
        return None;
    }
    let plant = |variant: u8, yaw: f32, scale: f32| Plant {
        x,
        z,
        yaw,
        scale,
        species: SPECIES_ROCK as u8,
        variant: variant + 1,
    };
    let kind = roll(32);
    if slot < stumps {
        let fresh = if biome == Biome::Clearcut { 0.75 } else { 0.18 };
        let model = if kind < fresh {
            0
        } else if kind < fresh + (1.0 - fresh) * 0.45 {
            1
        } else {
            2
        };
        return Some(plant(STUMP_FIRST_VARIANT + model, roll(33) * std::f32::consts::TAU, scale));
    }
    let height = |x: f32, z: f32| core.terrain().sample_height_world(x, z);
    let slope = Vector2::new(
        height(x + 2.0, z) - height(x - 2.0, z),
        height(x, z + 2.0) - height(x, z - 2.0),
    );
    // Yaw turns +X towards -Z. On near-level ground a trunk lies any way it fell.
    let contour = if slope.length() > 0.12 {
        slope.x.atan2(slope.y) + (roll(34) - 0.5) * 1.2
    } else {
        roll(34) * std::f32::consts::TAU
    };
    let yaw = contour + if roll(35) < 0.5 { std::f32::consts::PI } else { 0.0 };
    let along = Vector2::new(yaw.cos(), -yaw.sin());
    let model = if kind < 0.32 {
        0
    } else if kind < 0.75 {
        1
    } else {
        2
    };
    let half = [4.8, 3.5, 2.5][usize::from(model)];
    let middle = height(x, z);
    let rise = trunk_rise(&height, x, z, yaw);
    for t in [-1.0, -0.5, 0.5, 1.0f32] {
        let p = Vector2::new(x, z) + along * (t * half);
        if (height(p.x, p.y) - middle - rise * t * half).abs() > TRUNK_BEND_M
            || bedrock::reserved(core, p)
        {
            return None;
        }
    }
    // The canopy's own candidates stand where their cells put them, whether or not one grew.
    let (stem_cell_m, stem_salt) = grid(core, VegetationLayer::Canopy);
    let (sx, sz) = ((x / stem_cell_m).floor() as i32, (z / stem_cell_m).floor() as i32);
    for i in sx - 1..=sx + 1 {
        for j in sz - 1..=sz + 1 {
            let [px, pz, ..] = candidate(i, j, stem_cell_m, stem_salt);
            let to = Vector2::new(px - x, pz - z);
            let t = to.dot(along).clamp(-half, half);
            if (to - along * t).length() < TRUNK_STEM_ROOM_M {
                return None;
            }
        }
    }
    Some(plant(TRUNK_FIRST_VARIANT + model, yaw, 1.0))
}

// How undergrowth gathers: 0 between the groves to 1 inside them, a few tens of metres across.
fn undergrowth_grove(cx: i32, cz: i32, salt: u32) -> f32 {
    let field = value_noise(cx as f32 / 9.0, cz as f32 / 9.0, salt.wrapping_add(24));
    ((field - 0.35) / 0.3).clamp(0.0, 1.0)
}

// A wild juniper's or spruce sapling's scale: most stand knee to waist high, and the spruces of a
// grove reach 2.6 m. Past that the sapling's few large sprays show, and a tree model takes over.
fn wild_shrub_scale(pin: u8, cx: i32, cz: i32, salt: u32) -> f32 {
    let age = unit(cx, cz, salt.wrapping_add(23)).powi(2);
    let grove = undergrowth_grove(cx, cz, salt);
    // Over the models' heights: 1.6 m the sapling, 0.97 m the juniper.
    if pin == 6 {
        (0.6 + age * (1.0 + 1.0 * grove)) / 1.6
    } else {
        (0.5 + age * (0.7 + 0.7 * grove)) / 0.97
    }
}

// What leads the mesic stand at a point, 0 to 1: spruce low, birch high, pine and the mean mix
// between. Stands are about 90 m across, as a managed forest's compartments are of one tree.
fn stand_lead(x: f32, z: f32, seed: u32) -> f32 {
    value_noise(x / 90.0, z / 90.0, seed.wrapping_add(0x5a7d_1e4d))
}

// How thickly a meadow's roadside clump grows at a point, 0 between the clumps to 1 inside them:
// clumps a few tens of metres long with longer open stretches between.
fn roadside_clump(x: f32, z: f32, seed: u32) -> f32 {
    let field = value_noise(x / 32.0, z / 32.0, seed.wrapping_add(0x3c61_b2a7));
    ((field - 0.52) / 0.16).clamp(0.0, 1.0)
}

// Slender stems of the middle storey a hectare in a mesic forest, on average, and their heights in
// metres. They stand in the undergrowth's groves, close together, and leave the ground between the
// groves open.
const GROVE_STEMS: f32 = 60.0;
const GROVE_STEM_M: (f32, f32) = (6.5, 14.0);
// The mean of `undergrowth_grove` over the ground.
const GROVE_MEAN: f32 = 0.5;

// A stem of the middle storey in one of the understory's empty slots, `slots` of them a hectare,
// as (species, pin, scale): spruce under every stand, birch or pine where they lead.
fn grove_stem(
    mix: CanopyMix,
    lead: f32,
    slots: f32,
    cx: i32,
    cz: i32,
    salt: u32,
) -> Option<(u8, u8, f32)> {
    let share = GROVE_STEMS * undergrowth_grove(cx, cz, salt) / (GROVE_MEAN * slots);
    if unit(cx, cz, salt.wrapping_add(36)) >= share {
        return None;
    }
    let CanopyMix::Named { spruce, .. } = mix else {
        return None;
    };
    let draw = unit(cx, cz, salt.wrapping_add(37));
    let (species, pin) = if spruce < 0.3 && draw < 0.5 {
        (SPECIES_CONIFER, 4)
    } else if draw < 0.80 - 0.40 * lead {
        (SPECIES_CONIFER, 9)
    } else {
        (SPECIES_BROADLEAF, 4)
    };
    let model = canopy_model_height_m(species as usize, usize::from(pin) - 1)?;
    let (low, high) = GROVE_STEM_M;
    let height = low + (high - low) * unit(cx, cz, salt.wrapping_add(38));
    Some((species as u8, pin, height / model))
}

// An undergrowth tree in one of the understory's empty slots, as (species, pin, scale): mostly
// shade-bearing spruce with some rowan and birch, or young pine where pine leads, from the
// smallest model of each. Beside a road (`road_edge`) it is the forest's edge instead: young
// birch, alder, rowan and spruce close together, green to the ground. None for most slots inside.
fn undergrowth_tree(
    biome: crate::simulation::biome::Biome,
    mix: CanopyMix,
    lead: f32,
    road_edge: impl FnOnce() -> bool,
    cx: i32,
    cz: i32,
    salt: u32,
) -> Option<(u8, u8, f32)> {
    let share = if biome == crate::simulation::biome::Biome::MesicForest {
        MESIC_UNDERGROWTH_SHARE
    } else {
        UNDERGROWTH_SHARE
    } * undergrowth_grove(cx, cz, salt);
    let slot = unit(cx, cz, salt.wrapping_add(25));
    // The roads are asked only where the answer matters.
    let edge = slot < ROAD_EDGE_SHARE && road_edge();
    if slot >= share && !edge {
        return None;
    }
    let CanopyMix::Named {
        conifer, spruce, ..
    } = mix
    else {
        return None;
    };
    let pine_led = spruce < 0.3;
    let draw = unit(cx, cz, salt.wrapping_add(26));
    let conifers = if edge && !pine_led {
        0.50 - 0.35 * lead
    } else {
        0.65
    };
    // Eskers and heaths grow no broadleaf at all.
    let (species, pin) = if draw < conifers || conifer >= 1.0 {
        (SPECIES_CONIFER, if pine_led { 4 } else { 9 })
    } else if draw < conifers + 0.20 {
        (SPECIES_BROADLEAF, ROWAN_FIRST_VARIANT + 3)
    } else if edge && !pine_led && draw < conifers + 0.38 {
        (SPECIES_BROADLEAF, ALDER_FIRST_VARIANT + 1)
    } else {
        (SPECIES_BROADLEAF, 4)
    };
    let model = canopy_model_height_m(species as usize, usize::from(pin) - 1)?;
    let (low, high) = if edge { ROAD_EDGE_M } else { UNDERGROWTH_M };
    let height = low + (high - low) * unit(cx, cz, salt.wrapping_add(27)).powf(1.4);
    Some((species as u8, pin, height / model))
}

// The canopy species and mesh pin of one candidate. The generic mix names a species and leaves
// the modelled tree inside it to the renderer, which is what every scattered plant did before
// the brush could pin one; a named mix pins pine, spruce, birch, aspen, grey alder or rowan.
fn canopy_tree(mix: CanopyMix, cx: i32, cz: i32, salt: u32) -> (f32, u8) {
    let CanopyMix::Named {
        conifer,
        spruce,
        aspen,
        alder,
        rowan,
    } = mix
    else {
        let species = if hash(cx, cz, salt.wrapping_add(5)).is_multiple_of(2) {
            SPECIES_CONIFER
        } else {
            SPECIES_BROADLEAF
        };
        return (species, VARIANT_FROM_SEED);
    };
    let is_conifer = unit(cx, cz, salt.wrapping_add(5)) < conifer;
    let (species, second_share) = if is_conifer {
        (SPECIES_CONIFER, spruce)
    } else {
        (SPECIES_BROADLEAF, aspen)
    };
    // Its own draw, on hashes nothing else reads: a stem it leaves alone stays the tree it was.
    if !is_conifer && unit(cx, cz, salt.wrapping_add(14)) < alder {
        let models = u32::from(ROWAN_FIRST_VARIANT - ALDER_FIRST_VARIANT);
        let model = hash(cx, cz, salt.wrapping_add(15)) % models;
        return (species, ALDER_FIRST_VARIANT + model as u8 + 1);
    }
    // The rowan likewise, among the stems the alder left. The single stem of a forest edge is the
    // usual one; the many-stemmed yard tree is one in four.
    if !is_conifer
        && rowan > 0.0
        && unit(cx, cz, salt.wrapping_add(16)) < rowan * rowan_group(cx, cz, salt)
    {
        const MODELS: [u8; 4] = [1, 1, 2, 0];
        let model = MODELS[(hash(cx, cz, salt.wrapping_add(17)) % 4) as usize];
        return (species, ROWAN_FIRST_VARIANT + model + 1);
    }
    // Of every three variants the third is spruce (aspen) and the other two pine (birch); every
    // one is a tree the appearance seed may draw (`edits::canopy_model`).
    let groups = u32::from(SEED_VARIANT_COUNTS[species as usize]) / 3;
    let slot = if unit(cx, cz, salt.wrapping_add(11)) < second_share {
        2
    } else {
        hash(cx, cz, salt.wrapping_add(13)) % 2
    };
    let variant = (hash(cx, cz, salt.wrapping_add(12)) % groups) * 3 + slot;
    // Biased by one: zero is `VARIANT_FROM_SEED`.
    (species, variant as u8 + 1)
}

// How a mix's rowans gather: 0 to 2 with a mean of 1, over groups of about four candidate cells,
// so some rowans stand two or three together and long stretches have none.
fn rowan_group(cx: i32, cz: i32, salt: u32) -> f32 {
    let field = value_noise(cx as f32 / 4.0, cz as f32 / 4.0, salt.wrapping_add(18));
    2.0 * ((field - 0.35) / 0.3).clamp(0.0, 1.0)
}

/// The generated trees whose stems stand inside the world quadrilateral `lot`, as a patch draws
/// them: `query SAVE plants`' count of wild trees on a lot. The site index must be ready.
/// O(canopy cells of its box).
pub(crate) fn wild_trees_on(core: &SimCore, lot: &[Vector2; 4]) -> usize {
    let (step, salt) = grid(core, VegetationLayer::Canopy);
    let low = lot.iter().fold(lot[0], |a, &b| a.coord_min(b));
    let high = lot.iter().fold(lot[0], |a, &b| a.coord_max(b));
    let first = cell_at(low, VegetationLayer::Canopy, step);
    let last = cell_at(high, VegetationLayer::Canopy, step);
    (first.z..=last.z)
        .flat_map(|z| (first.x..=last.x).map(move |x| (x, z)))
        .filter(|&(x, z)| {
            let layer = VegetationLayer::Canopy;
            let cell = VegetationCell { layer, x, z };
            !core.vegetation_edits.cell(cell).0
                && evaluate_cell(core, cell, step, salt).is_some_and(|p| {
                    let at = Vector2::new(p.x, p.z);
                    let side = |i: usize| (lot[(i + 1) % 4] - lot[i]).cross(at - lot[i]);
                    (0..4).all(|i| side(i) >= 0.0) || (0..4).all(|i| side(i) <= 0.0)
                })
        })
        .count()
}

fn inside_world(core: &impl VegetationWorld, x: f32, z: f32) -> bool {
    let (world_w, world_h) = core.world_size();
    x.is_finite() && z.is_finite() && x.abs() < world_w * 0.5 - 8.0 && z.abs() < world_h * 0.5 - 8.0
}

fn placement_clear(core: &impl VegetationWorld, x: f32, z: f32, layer: VegetationLayer) -> bool {
    placement_clear_for(core, x, z, layer, false)
}

// `yard`: an authored plant, which may stand on a building's lawn (see `clear_site`).
fn placement_clear_for(
    core: &impl VegetationWorld,
    x: f32,
    z: f32,
    layer: VegetationLayer,
    yard: bool,
) -> bool {
    let (radius, max_relief) = if layer == VegetationLayer::Canopy {
        (CANOPY_CLEAR_RADIUS_M, 3.0)
    } else {
        (2.5, 1.6)
    };
    clear_site(core, x, z, radius, max_relief, yard)
        && (layer != VegetationLayer::Canopy || tree_clearance::clear(core, x, z))
}

// Whether a 3x3 footprint of `radius` around a position is open ground within `max_relief` of
// its centre height, on the graded surface (`TERRAIN-07-F`): one gather around the footprint,
// then each sample's class and graded ground. Wild vegetation keeps off a building's whole
// flat support and its paving; with `yard`, an authored plant keeps off only its walls and
// paving, so a yard's lawn can be planted and a house's own hedge stands where its asset put
// it. The site index must be ready.
fn clear_site(
    core: &impl VegetationWorld,
    x: f32,
    z: f32,
    radius: f32,
    max_relief: f32,
    yard: bool,
) -> bool {
    check_site(core, x, z, radius, max_relief, yard).is_ok()
}

fn check_site(
    core: &impl VegetationWorld,
    x: f32,
    z: f32,
    radius: f32,
    max_relief: f32,
    yard: bool,
) -> Result<(), AddRefusal> {
    if !inside_world(core, x, z) {
        return Err(AddRefusal::OutsideMap);
    }
    core.with_surface(|surface, scratch| {
        let (cx, cz) = (f64::from(x), f64::from(z));
        // The slack covers the f32 rounding of the sample offsets; a sample outside the gather
        // would still be answered exactly, by its own query.
        surface.gather_near(cx, cz, f64::from(radius) + 0.01, scratch);
        let y = surface.ground_height_near(cx, cz, scratch) as f32;
        // A 3x3 footprint rejects submerged roots and leaves clearance at shorelines
        // and built surfaces. Check ground samples, not a global sea level.
        let mut refusal = AddRefusal::UnevenGround;
        let clear = clear_footprint(x, z, y, radius, max_relief, |sx, sz| {
            let p = Vector2::new(sx, sz);
            let (px, pz) = (f64::from(sx), f64::from(sz));
            let built = match surface.mask_near(px, pz, scratch) {
                GroundClass::Road | GroundClass::Paved(_) => true,
                GroundClass::Pad => !yard,
                GroundClass::Natural | GroundClass::Graded => false,
            };
            // A committed field or extraction area is worked land, so it clears plants exactly as
            // a road deck or a building pad does: the test is the same predicate, and nothing is
            // destroyed, so the stand returns if the area is redrawn or its building is removed.
            // The mask answers the ground; a bridge deck over it is the roadbed's visible surface. A tunnel's deck
            // lies under the hill, which keeps its plants.
            let road = core.roadbed().exposed_height_at(p.x, p.y);
            if built || surface.ditch_near(px, pz, scratch) {
                refusal = AddRefusal::BuiltSurface;
                return None;
            }
            if core.water_depth(p) > 0.001 {
                refusal = AddRefusal::Water;
                return None;
            }
            if road.is_some()
                || (yard && core.blocks_yard_plant(p))
                || core.work_area_covers(p)
                || core.yard_prop_covers(p)
            {
                refusal = AddRefusal::BuiltSurface;
                return None;
            }
            Some(surface.ground_height_near(px, pz, scratch) as f32)
        });
        if clear { Ok(()) } else { Err(refusal) }
    })
}

/// How far the forest floor keeps from a road's surface where the road's size is unknown (a
/// surface classed road with no roadbed piece over it): the cleared verge Finnish roads run
/// between (`VEG-66`), where the grass shows. A roadbed piece sets its own ([`floor_verge_m`]).
pub(crate) const FLOOR_VERGE_M: f32 = 4.0;
// The verge a road clears by its carriageway width (`Edge::width`, the median included): a
// footpath about 1.7 m, a two-lane road about 3.5 m, a four-lane road about 6 m, never past
// FLOOR_VERGE_MAX_M. Finnish trunk roads clear far wider corridors than streets.
const FLOOR_VERGE_BASE_M: f32 = 1.0;
const FLOOR_VERGE_PER_WIDTH: f32 = 0.35;
const FLOOR_VERGE_MIN_M: f32 = 1.5;
const FLOOR_VERGE_MAX_M: f32 = 6.0;

// The verge a carriageway `width_m` wide clears either side. O(1).
fn floor_verge_m(width_m: f32) -> f32 {
    (FLOOR_VERGE_BASE_M + FLOOR_VERGE_PER_WIDTH * width_m)
        .clamp(FLOOR_VERGE_MIN_M, FLOOR_VERGE_MAX_M)
}

// The verge of the road at a lattice point: the roadbed piece over it by its edge's width (a
// junction by its widest arm), else FLOOR_VERGE_M for a surface classed road. `pieces` caches
// each piece's verge for the lattice; a chunk holds a handful, so the scan stays short.
fn road_verge_m(world: &SimCore, piece: Option<PieceId>, pieces: &mut Vec<(PieceId, f32)>) -> f32 {
    let Some(id) = piece else {
        return FLOOR_VERGE_M;
    };
    if let Some(&(_, verge)) = pieces.iter().find(|(seen, _)| *seen == id) {
        return verge;
    }
    let graph = &world.region_graph;
    let width_m = match id {
        PieceId::Span(edge) => graph.get_edge(edge).map(|edge| edge.width),
        PieceId::Node(node) => graph
            .node_adjacency(node)
            .iter()
            .filter_map(|&edge| graph.get_edge(edge).map(|edge| edge.width))
            .reduce(f32::max),
    };
    let verge = width_m.map_or(FLOOR_VERGE_M, floor_verge_m);
    pieces.push((id, verge));
    verge
}

// The floor's lattice for [`SimulationNode::get_floor_ground`]: `n` points a side at `step`
// from `origin`, row-major, with the ground heights, the open ground, and over visible water its
// depth and surface height (0 on land). A point in water stays closed: only the shore's water
// forms read the depth. The caller has prepared the site queries.
struct FloorLattice {
    n: usize,
    heights: Vec<f32>,
    open: Vec<u8>,
    margin: Vec<u8>,
    water_depth: Vec<f32>,
    water_level: Vec<f32>,
}

// The side of the blocks [`floor_lattice`] reads its points in.
const FLOOR_BLOCK_M: f32 = 8.0;

// What one lattice point of [`floor_lattice`] reads: its index in the widened lattice, and in the
// square itself where it lies inside.
struct FloorPoint {
    at: usize,
    inner: Option<usize>,
    blocked: bool,
    verge_m: f32,
    height: f32,
    depth: f32,
}

fn floor_lattice(world: &SimCore, origin: Vector2, span: f32, step: f32) -> FloorLattice {
    let n = (span / step).round() as usize + 1;
    // The lattice widened by the widest verge's reach, so a road just outside the square still
    // clears its verge inside.
    let k = ((FLOOR_VERGE_MAX_M + built::RAMP_M) / step).ceil() as usize;
    let side = n + 2 * k;
    let corner = origin - Vector2::splat(k as f32 * step);
    let mut heights = vec![0.0; n * n];
    let mut water_depth = vec![0.0; n * n];
    let mut water_level = vec![0.0; n * n];
    let mut blocked = vec![false; side * side];
    let mut road = vec![0.0; side * side];
    // Each block of points gathers only the roads and sites around itself. One gather over the
    // whole square made every point scan a town's every seam: 100-160 ms for a far chunk.
    let block = ((FLOOR_BLOCK_M / step) as usize).max(1);
    let blocks = side.div_ceil(block);
    let read = |index: usize| {
        let (left, top) = (index % blocks * block, index / blocks * block);
        let points = (top..(top + block).min(side))
            .flat_map(|j| (left..(left + block).min(side)).map(move |i| (i, j)));
        let mut pieces = Vec::new();
        world.with_surface(|surface, scratch| {
            let half = (block - 1) as f32 * step * 0.5;
            let centre =
                corner + Vector2::new(left as f32, top as f32) * step + Vector2::splat(half);
            // Points outside the gather are still answered exactly, by their own query.
            surface.gather_near(
                f64::from(centre.x),
                f64::from(centre.y),
                f64::from(half) + 1.0,
                scratch,
            );
            points
                .map(|(i, j)| {
                    let p = corner + Vector2::new(i as f32 * step, j as f32 * step);
                    let (px, pz) = (f64::from(p.x), f64::from(p.y));
                    let class = surface.mask_near(px, pz, scratch);
                    let piece = world.roadbed().exposed_piece_at(p.x, p.y);
                    let on_road = matches!(class, GroundClass::Road) || piece.is_some();
                    let built = !matches!(class, GroundClass::Natural | GroundClass::Graded);
                    let inside = inside_world(world, p.x, p.y);
                    // Read only where it decides: off pads, roads and the map's edge.
                    let depth = if built || on_road || !inside {
                        0.0
                    } else {
                        floor_water_depth(world, surface, scratch, p)
                    };
                    let inner = (k..k + n).contains(&i) && (k..k + n).contains(&j);
                    FloorPoint {
                        at: j * side + i,
                        inner: inner.then(|| (j - k) * n + (i - k)),
                        blocked: built
                            || on_road
                            || surface.ditch_near(px, pz, scratch)
                            || !inside
                            || depth > 0.001
                            || world.work_area_covers(p),
                        verge_m: if on_road {
                            road_verge_m(world, piece, &mut pieces)
                        } else {
                            0.0
                        },
                        height: if inner {
                            surface.ground_height_near(px, pz, scratch) as f32
                        } else {
                            0.0
                        },
                        depth,
                    }
                })
                .collect::<Vec<_>>()
        })
    };
    // The caller waits under the core lock, so the blocks share the pool.
    let read: Vec<Vec<FloorPoint>> =
        crate::thread_pools::install(|| (0..blocks * blocks).into_par_iter().map(read).collect());
    for point in read.into_iter().flatten() {
        blocked[point.at] = point.blocked;
        road[point.at] = point.verge_m;
        if let Some(inner) = point.inner {
            heights[inner] = point.height;
            if point.depth > 0.001 {
                water_depth[inner] = point.depth;
                water_level[inner] = point.height + point.depth;
            }
        }
    }
    let (mut open, mut margin) = floor_open(&blocked, &road, n, k, step);
    built::apply_lots(world, origin, n, step, &mut open, &mut margin);
    // Keep the dry, verge-cleared locations for loose stones. No exposed
    // sample supplies a plant root, a duff texel or a water impostor.
    // On the pool: on boulder ground this was most of the call (`TERRAIN-104`).
    let bedrock: Vec<usize> = crate::thread_pools::install(|| {
        (0..n * n)
            .into_par_iter()
            .with_min_len(n)
            .filter(|&index| {
                let p = origin + Vector2::new((index % n) as f32, (index / n) as f32) * step;
                (open[index] != 0 || water_depth[index] != 0.0) && bedrock::reserved(world, p)
            })
            .collect()
    });
    for index in bedrock {
        open[index] *= 2;
        water_depth[index] = 0.0;
        water_level[index] = 0.0;
    }
    FloorLattice {
        n,
        heights,
        open,
        margin,
        water_depth,
        water_level,
    }
}

// The water standing over a point as the renderer draws it: the bilinear depth, but no more than
// the drawn surface (water.gdshader's shoreline cells, at their wet samples' level) stands above
// the ground. The bilinear depth alone stays positive across a shore cell up to its dry corners,
// up to 8 m of bank above the waterline, so the floor closed that bank to land plants and the
// terrain's far colour showed there as flat squares. O(1).
fn floor_water_depth(
    world: &SimCore,
    surface: &GradedSurface<'_>,
    scratch: &mut QueryScratch,
    p: Vector2,
) -> f32 {
    let depth = world.water_depth(p);
    if depth <= 0.001 {
        return depth;
    }
    let Some(level) = world
        .watermap
        .visible_surface_world(p.x, p.y, |x, z| world.heightmap.get_height(x, z))
    else {
        return 0.0;
    };
    let ground = surface.ground_height_near(f64::from(p.x), f64::from(p.y), scratch) as f32;
    depth.min((level - ground).max(0.0))
}

// The inner `n` x `n` of a lattice widened by `k` points a side (`blocked` and `verge` row-major
// over `n + 2k` a side, `verge` the metres a road point clears, 0 off roads, at most `k` steps):
// 1 where the point is not blocked and no road point's verge reaches it. Each road point closes
// its own disc, so the cost is O(n^2 + r k^2) for `r` road points.
fn floor_open(
    blocked: &[bool],
    verge: &[f32],
    n: usize,
    k: usize,
    step: f32,
) -> (Vec<u8>, Vec<u8>) {
    let mut margin = vec![255; n * n];
    let side = n + 2 * k;
    let mut open: Vec<u8> = (k..k + n)
        .flat_map(|j| (k..k + n).map(move |i| (j, i)))
        .map(|(j, i)| u8::from(!blocked[j * side + i]))
        .collect();
    for y in 0..side {
        for x in 0..side {
            let metres = verge[y * side + x];
            if metres <= 0.0 {
                continue;
            }
            let reach = (metres / step).powi(2);
            let r = (((metres + built::RAMP_M) / step).ceil() as usize).min(k);
            // The inner points within `r` steps of the road point, clamped to the square.
            for j in y.saturating_sub(r).max(k)..=(y + r).min(k + n - 1) {
                for i in x.saturating_sub(r).max(k)..=(x + r).min(k + n - 1) {
                    let (dx, dy) = (x.abs_diff(i) as f32, y.abs_diff(j) as f32);
                    let index = (j - k) * n + (i - k);
                    let d2 = dx * dx + dy * dy;
                    if d2 <= reach {
                        open[index] = 0;
                        margin[index] = 0;
                    } else if margin[index] > 0 {
                        let outside = d2.sqrt() * step - metres;
                        margin[index] = margin[index].min(built::ramp(outside));
                    }
                }
            }
        }
    }
    (open, margin)
}

// A triangle or bilinear cell never rises above its highest corner. Include
// the enclosing samples even when the square cuts through the cell.
fn floor_ceiling(
    terrain: &crate::simulation::terrain::TerrainSystem,
    origin: Vector2,
    span: f32,
) -> f32 {
    let Some((x0, x1, z0, z1)) = terrain.grid_rect_for_world_bounds(
        origin.x,
        origin.y,
        origin.x + span,
        origin.y + span,
    ) else {
        return terrain.source_ceiling();
    };
    let mut top = f32::NEG_INFINITY;
    for z in z0..=z1 {
        for x in x0..=x1 {
            top = top.max(terrain.get_height(x, z));
        }
    }
    top
}

// The first and last grid samples, inclusive, of one axis of [`floor_base_samples`]: the grid
// span `lo..hi` widened to whole tiles and clamped to the `size` samples. A span wholly past the
// far edge keeps the edge sample (the floor's ground clamps there), so `first <= last` always;
// unclamped, its start passed the clamped end and the sample count wrapped.
fn floor_base_range(lo: f32, hi: f32, tile: usize, size: usize) -> (usize, usize) {
    let edge = size - 1;
    let first = (((lo.max(0.0) as usize) / tile) * tile).min(edge);
    let last = (((hi.max(0.0) as usize) / tile + 1) * tile).min(edge);
    (first, last)
}

#[cfg(test)]
mod felling_tests;
#[cfg(test)]
mod paint_record;
#[cfg(test)]
mod snapshot_tests;
#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod tests;

// The source samples under `span` at `origin` for [`SimulationNode::get_floor_ground`], widened to
// whole 64 m tiles (the coarsest drawn cell the forest floor's rings meet), clamped to the map.
fn floor_base_samples(
    terrain: &crate::simulation::terrain::TerrainSystem,
    origin: Vector2,
    span: f32,
    out: &mut VarDictionary,
) {
    let cell = terrain.cell_size_m();
    let tile = ((64.0 / cell).round() as usize).max(1);
    let (lo_x, lo_z) = terrain.world_to_grid_coords(origin.x, origin.y);
    let (hi_x, hi_z) = terrain.world_to_grid_coords(origin.x + span, origin.y + span);
    let (x0, x1) = floor_base_range(lo_x, hi_x, tile, terrain.width);
    let (z0, z1) = floor_base_range(lo_z, hi_z, tile, terrain.height);
    let mut base = Vec::with_capacity((x1 + 1 - x0) * (z1 + 1 - z0));
    for z in z0..=z1 {
        for x in x0..=x1 {
            base.push(terrain.get_height(x, z));
        }
    }
    out.set("base", PackedFloat32Array::from(base.as_slice()));
    out.set("base_first", Vector2i::new(x0 as i32, z0 as i32));
    out.set(
        "base_size",
        Vector2i::new((x1 + 1 - x0) as i32, (z1 + 1 - z0) as i32),
    );
    out.set("cell_m", cell);
}
