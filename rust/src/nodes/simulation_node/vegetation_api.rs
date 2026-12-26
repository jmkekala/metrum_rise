// SPDX-License-Identifier: GPL-3.0-or-later

//! Deterministic vegetation queries and bounded player edits over the saved generator.

use super::*;
use crate::nodes::sim::core::VegetationEditUndo;
use crate::simulation::terrain::graded::GroundClass;
use crate::simulation::vegetation::edits::{
    AuthoredPlant as Plant, FIXED_LOOK, VARIANT_FROM_SEED, VegetationCell, VegetationLayer,
    canopy_model_height_m, pack_patch_key,
};
use crate::simulation::vegetation::{hash, unit};
use brush::preset;
pub(crate) use jobs::VegetationJobs;
pub(crate) use land_cover::PatchLandCover;
pub(crate) use land_cover_jobs::LandCoverJobs;
pub(crate) use world::VegetationWorld;

mod brush;
mod hedge_runs;
pub(crate) mod jobs;
mod land_cover;
mod land_cover_jobs;

// Texels on each side of the square a tree's stand closure averages over; see
// get_vegetation_stand_cover.
const STAND_RADIUS_TEXELS: usize = 2;
mod painted_land;
mod placement;
mod tree_clearance;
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
#[cfg(test)]
pub(crate) use hedge_runs::hedge_runs;
#[cfg(test)]
mod product_parity;
pub(crate) use painted_land::bump_painted_patches;

/// Whether `plant` is a hedge module (low, medium or tall), for the border's tests.
#[cfg(test)]
pub(crate) fn is_hedge(plant: &Plant) -> bool {
    brush::hedge_index(plant.species, plant.variant).is_some()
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
    /// R8 forest-floor texture on the fixed 8 m world grid with a filter border (`width`,
    /// `height`, `bytes`, `world_bounds`), the revisions of the nine contributing patches
    /// (`generations`) and its patch `key`; the terrain payload's `land_cover` has the same form.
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

    /// Advances whenever any terrain payload generation or vegetation patch generation does, so
    /// a renderer can skip its per-patch currency checks while it is unchanged. O(1), from the
    /// published per-frame values (`CODE-26`): never the core lock. Only comparable within one
    /// loaded world: a load restarts both counters.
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
        let mut record = [
            plant.x,
            core.surface_height(pos) - plant_sink(plant.species, plant.variant),
            plant.z,
            plant.yaw,
            plant.scale,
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
    /// modules of each row merged into boxes of at most 16 m, packed 7 floats each (centre x,
    /// ground height at the centre, centre z, yaw, length, the ground's rise along the run, and
    /// the hedge index 0 low, 1 medium, 2 tall). O(m log m) in the patch's hedge modules.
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
                    core.surface_height(Vector2::new(x, z))
                } else {
                    ground_height(core, x, z)
                }
            };
            let y = height(x, z);
            // A hedge module is never scaled, so its scale lane carries the ground's rise along
            // the row across its one metre instead, and the renderer shears the module to it.
            // Without it every module sat level at its own centre and a row climbed in steps.
            let lane_four = if brush::hedge_index(species, variant).is_some() {
                let (dx, dz) = (yaw.cos() * 0.5, -yaw.sin() * 0.5);
                height(x + dx, z + dz) - height(x - dx, z - dz)
            } else {
                scale
            };
            packed.extend_from_slice(&[
                x,
                y - plant_sink(species, variant),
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
fn plant_sink(species: u8, variant: u8) -> f32 {
    if brush::PlantClass::of(species, variant) == brush::PlantClass::Landscape {
        0.05
    } else {
        0.25
    }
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
    generated_candidate(core, cell, cell_m, salt).filter(|plant| {
        !core.felled(Vector2::new(plant.x, plant.z))
            && placement_clear(core, plant.x, plant.z, cell.layer)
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
    // The one rule of painted land (`docs/parcels.md` section 18.4): where the paint is not
    // none the generator reads "not in a stand", so a yard, green land and a park take the open
    // planting. The paint is read only inside a stand: at most one raster read a candidate.
    let in_stand = generator.in_stand(x, z) && !core.painted(x, z);
    let (species, density, open) = if canopy {
        let species = if hash(cx, cz, salt.wrapping_add(5)).is_multiple_of(2) {
            SPECIES_CONIFER
        } else {
            SPECIES_BROADLEAF
        };
        (
            species,
            generator.canopy_accept(in_stand),
            generator.canopy_accept(false),
        )
    } else if hash(cx, cz, salt.wrapping_add(5)).is_multiple_of(8) {
        // Rocks are an accent, not ground cover: at bush density they read as
        // scattered debris across every open field. They are geology rather than
        // forest, so the density dial does not move them.
        (SPECIES_ROCK, generator.rock_accept(), generator.rock_accept())
    } else {
        // Undergrowth fills the forest floor, which is where the sparse canopy
        // currently reads as isolated trees standing on lawn.
        (
            SPECIES_BUSH,
            generator.understory_accept(in_stand),
            generator.understory_accept(false),
        )
    };
    let roll = unit(cx, cz, salt.wrapping_add(6));
    if roll > density {
        return None;
    }
    // The lot of a building the player placed reads as painted land does (`VEG-44`). Asked last,
    // and only of a plant that stands by its stand alone: one bounded site lookup.
    if in_stand && roll > open && core.on_placed_lot(Vector2::new(x, z)) {
        return None;
    }

    Some(Plant {
        x,
        z,
        yaw,
        scale,
        species: species as u8,
        // The generator names a species and leaves the modelled tree inside it to the
        // renderer, which is what every scattered plant did before the brush could pin one.
        variant: VARIANT_FROM_SEED,
    })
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
            if built {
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

#[cfg(test)]
mod felling_tests;
#[cfg(test)]
mod paint_record;
#[cfg(test)]
mod snapshot_tests;
#[cfg(test)]
mod tests;
