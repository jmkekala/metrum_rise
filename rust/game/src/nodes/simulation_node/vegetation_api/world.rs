// SPDX-License-Identifier: GPL-3.0-or-later

//! What the vegetation queries read, live or from a snapshot (`RENDER-32-D`).
//!
//! The scatter, the stand cover and the hedge runs read the world through [`VegetationWorld`]:
//! the simulation core itself on the simulation's own paths (edits, picking, tests), or a
//! [`VegetationPatchInputs`] snapshot that a background worker queries off the simulation lock.
//! The snapshot is the graded bakes' kind (`GradedInputs` in `graded_tiles_api.rs`): the
//! heightmap, roadbed, road mesh chunks, water depth and biome map shared in `O(1)`, and for the
//! patch's window only the building sites, the terrain query index entries, the committed fields,
//! extraction and forest areas, the yard props' footprints, the vegetation edits and the paint chunks
//! copied. Inside its window every answer equals the core's bitwise, so a patch built from a snapshot equals the live patch.

use super::*;
use crate::simulation::agriculture::FieldClearanceIndex;
use crate::simulation::agriculture::felling::{COMPARTMENT_M, FellingCalendar};
use crate::simulation::biome::BiomeMap;
use crate::simulation::buildings::allocator::SiteSnapshot;
use crate::simulation::network::render::RoadChunkMap;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::parcels::paint::PaintRaster;
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::terrain::graded::{GradedSurface, QueryScratch, TerrainQueryIndex};
use crate::simulation::vegetation::VegetationGenerator;
use crate::simulation::vegetation::edits::VegetationEdits;
use crate::simulation::water::VisibleDepth;
use std::cell::RefCell;
use std::sync::Arc;

/// The reads of the vegetation queries ([`decorative_tree_patch`], the stand cover, the hedge
/// runs and the placement rules under them).
pub(crate) trait VegetationWorld: Sync {
    /// The saved generator.
    fn generator(&self) -> &VegetationGenerator;
    /// The player's edits.
    fn edits(&self) -> &VegetationEdits;
    /// The world's biome map, which sets what the generator grows where (`VEG-03`).
    fn biome_map(&self) -> &BiomeMap;
    /// Source heights under natural slab triangles, shared by live and worker queries.
    fn terrain(&self) -> &TerrainSystem;
    /// The heightmap's world size, metres.
    fn world_size(&self) -> (f32, f32);
    /// The compiled roadbed.
    fn roadbed(&self) -> &RoadbedSystem;
    /// The road mesh chunks, whose street lights set trees back.
    fn road_chunks(&self) -> &RoadChunkMap;
    /// Runs `query` on the graded surface with this thread's scratch.
    fn with_surface<T>(&self, query: impl FnOnce(&GradedSurface<'_>, &mut QueryScratch) -> T) -> T;
    /// The visible surface height (`SimCore::get_world_surface_height_internal`).
    fn surface_height(&self, pos: Vector2) -> f32 {
        self.with_surface(|surface, scratch| {
            surface.surface_height_at(f64::from(pos.x), f64::from(pos.y), scratch) as f32
        })
    }
    /// Authored visible water depth.
    fn water_depth(&self, pos: Vector2) -> f32;
    /// The water surface the renderer draws over the point (`WaterSystem::visible_surface_world`).
    fn drawn_water_surface(&self, pos: Vector2) -> Option<f32>;
    /// Every occupied lot within `built::EDGE_M` of the `span` metre square at `origin`, and
    /// perhaps others farther off.
    fn lots_near(&self, origin: Vector2, span: f32) -> Vec<[Vector2; 4]>;
    /// Whether a committed field or extraction area covers the point.
    fn work_area_covers(&self, pos: Vector2) -> bool;
    /// Whether the point lies in a bare compartment of a forest area (`ECON-82`), where no
    /// generated plant stands. Nothing is looked up where no area is, one chunk beside one.
    fn felled(&self, pos: Vector2) -> bool;
    /// Occupied lot including ground outside the support pad.
    fn on_lot(&self, pos: Vector2) -> bool;
    /// Whether a house's yard prop's grown footprint covers the point (`PARCEL-13` round P13x).
    fn yard_prop_covers(&self, pos: Vector2) -> bool;
    /// Whether a building site stops an authored plant at the point.
    fn blocks_yard_plant(&self, pos: Vector2) -> bool;
    /// Whether the point lies in a building's yard planting area.
    fn in_yard_planting(&self, pos: Vector2) -> bool;
    /// Whether the paint at the point is not none (`docs/parcels.md` section 18.4): the
    /// generator then reads "not in a stand". `O(log C)` for `C` held paint chunks.
    fn painted(&self, x: f32, z: f32) -> bool;
    /// Whether the point lies on the lot of a building the player placed (`VEG-44`), which the
    /// generator reads as painted land.
    fn on_placed_lot(&self, pos: Vector2) -> bool;
    /// Whether the queries split their loops over the Rayon pool: the core's callers wait for
    /// the answer (Godot's main thread, the simulation's own edits); a snapshot's background job
    /// runs them sequentially, so a capped number of jobs bounds the threads the vegetation takes
    /// beside the frame. The answers are the same either way.
    fn parallel(&self) -> bool {
        true
    }
}

impl VegetationWorld for SimCore {
    fn generator(&self) -> &VegetationGenerator {
        &self.vegetation
    }

    fn edits(&self) -> &VegetationEdits {
        &self.vegetation_edits
    }

    fn biome_map(&self) -> &BiomeMap {
        &self.biome_map
    }

    fn terrain(&self) -> &TerrainSystem {
        &self.heightmap
    }

    fn world_size(&self) -> (f32, f32) {
        self.heightmap.world_size()
    }

    fn roadbed(&self) -> &RoadbedSystem {
        &self.transit_network.roadbed
    }

    fn road_chunks(&self) -> &RoadChunkMap {
        &self.cached_road_mesh_chunks
    }

    fn with_surface<T>(&self, query: impl FnOnce(&GradedSurface<'_>, &mut QueryScratch) -> T) -> T {
        self.with_graded_surface(query)
    }

    fn surface_height(&self, pos: Vector2) -> f32 {
        self.get_world_surface_height_internal(pos)
    }

    fn water_depth(&self, pos: Vector2) -> f32 {
        self.watermap.visible_depth_world(pos.x, pos.y)
    }

    fn drawn_water_surface(&self, pos: Vector2) -> Option<f32> {
        self.watermap
            .visible_surface_world(pos.x, pos.y, |x, z| self.heightmap.get_height(x, z))
    }

    fn lots_near(&self, origin: Vector2, span: f32) -> Vec<[Vector2; 4]> {
        let a = &self.allocator;
        let mut lots = Vec::new();
        if a.building_sites.is_empty() {
            return lots;
        }
        // Site cells index the support, which may be inset from the occupied rectangle by up to
        // a site diameter.
        let reach = built::EDGE_M + 2.0 * a.max_site_radius_m;
        let low = origin - Vector2::splat(reach);
        let high = origin + Vector2::splat(span + reach);
        a.site_cells.visit([low.x, low.y, high.x, high.y], |i| {
            lots.push(a.building_sites[i].lot_footprint_world);
        });
        lots
    }

    fn work_area_covers(&self, pos: Vector2) -> bool {
        self.allocator.field_clearance.covers_point(pos)
            || self.allocator.extraction_clearance.covers_point(pos)
    }

    fn felled(&self, pos: Vector2) -> bool {
        self.felled_days_ago(pos).is_some()
    }

    fn on_lot(&self, pos: Vector2) -> bool {
        // The pad can be inset from the lot. Its indexed bounds are at most
        // one site diameter from a point inside that lot.
        let a = &self.allocator;
        if a.building_sites.is_empty() {
            return false;
        }
        let r = 2.0 * a.max_site_radius_m;
        let mut hit = false;
        a.site_cells.visit([pos.x - r, pos.y - r, pos.x + r, pos.y + r], |i| {
            hit |= bedrock::cut::contains(a.building_sites[i].lot_footprint_world, pos);
        });
        hit
    }

    fn yard_prop_covers(&self, pos: Vector2) -> bool {
        self.lot_fences.clearance.covers_point(pos)
    }

    fn blocks_yard_plant(&self, pos: Vector2) -> bool {
        self.allocator.building_site_blocks_yard_plant(pos)
    }

    fn in_yard_planting(&self, pos: Vector2) -> bool {
        self.allocator.in_yard_planting(pos)
    }

    fn on_placed_lot(&self, pos: Vector2) -> bool {
        self.allocator.on_placed_lot(pos)
    }

    // A road commit's job holds the raster until the frame adopts it. Every path that writes
    // vegetation adopts first, and the yards and a snapshot adopt or wait (`paint_readable`), so
    // only a read-only preview in the frame after a commit reads this "none".
    fn painted(&self, x: f32, z: f32) -> bool {
        !self.parcels.in_job() && super::painted_land::painted_at(self.parcels.raster(), x, z)
    }
}

// How far past a patch its queries read, metres: the stand cover's 16 m margin and one 8 m
// texel, the largest crown (4.7 m), one canopy cell, the canopy clearance (6 m) and the lamp
// setback (4 m), rounded up with room to spare.
const QUERY_PAD_M: f32 = 64.0;
// The graded surface's reach past a query point: a whole 64 m tile (a quiet point prepares its
// tile), then the cap, its window pad and a lattice cell.
const TILE_PAD_M: f64 = crate::simulation::terrain::graded::TILE_M;
const SURFACE_PAD_M: f64 = crate::simulation::terrain::graded::CAP_M + 8.0;

thread_local! {
    // One graded query scratch per worker thread, as the core's own.
    static SNAPSHOT_SCRATCH: RefCell<QueryScratch> = RefCell::default();
}

/// What one vegetation patch's queries read (`RENDER-32-D`), taken under `try_lock`
/// ([`Self::take`]) and queried off the simulation lock. See the module header.
pub(crate) struct VegetationPatchInputs {
    generator: VegetationGenerator,
    edits: VegetationEdits,
    biome_map: Arc<BiomeMap>,
    terrain: TerrainSystem,
    roadbed: RoadbedSystem,
    road_chunks: RoadChunkMap,
    sites: SiteSnapshot,
    lots: std::sync::OnceLock<built::Lots>,
    // The ground kept mown about the garbage sheds that reach into the window.
    shed_lawns: Vec<[Vector2; 4]>,
    index: TerrainQueryIndex,
    fields: FieldClearanceIndex,
    extraction: FieldClearanceIndex,
    // the forest areas, the day each was opened by its owner, and the day's cuts (`ECON-82`)
    forests: FieldClearanceIndex,
    opened: Vec<(usize, u32)>,
    felling: FellingCalendar,
    // the houses' yard props' grown footprints (round P13x)
    props: FieldClearanceIndex,
    water: VisibleDepth,
    // The paint chunks the window meets (`docs/parcels.md` section 18.4), and whether it holds
    // any: a window with none answers "none" without a lookup.
    paint: PaintRaster,
    painted: bool,
    // The patch's square, which every query must stay inside (with `QUERY_PAD_M`).
    origin: Vector2,
    span: f32,
}

impl VegetationPatchInputs {
    /// Copies what the patch at `origin` (`span` metres square) reads. `None` when the roadbed
    /// does not match the graph yet, the building site index is being rebuilt or, on a pool
    /// worker, a road commit's job holds the paint (`paint_readable`; elsewhere the book is
    /// adopted first); Godot then asks again. `O(1)` for the shared parts, plus
    /// the window's sites, index tiles, fields, extraction and forest areas, edited cells and paint chunks
    /// (32 KiB a chunk held; nothing where nothing is painted).
    pub(crate) fn take(core: &mut SimCore, origin: Vector2, span: f32) -> Option<Self> {
        if !core.transit_network.roadbed.is_current()
            || !super::painted_land::paint_readable(core)
        {
            return None;
        }
        core.prepare_site_queries();
        let low = origin - Vector2::splat(QUERY_PAD_M);
        let high = origin + Vector2::splat(span + QUERY_PAD_M);
        let grow = |by: f64| {
            [
                f64::from(low.x) - by,
                f64::from(low.y) - by,
                f64::from(high.x) + by,
                f64::from(high.y) + by,
            ]
        };
        let tiles = grow(TILE_PAD_M);
        let sites = core
            .allocator
            .site_snapshot_by_reach(grow(TILE_PAD_M + SURFACE_PAD_M))?;
        let range = |layer| {
            let (cell_m, _) = grid(core, layer);
            let (first, last) = (cell_at(low, layer, cell_m), cell_at(high, layer, cell_m));
            (layer, (first.x, last.x), (first.z, last.z))
        };
        let edits = core.vegetation_edits.window([
            range(VegetationLayer::Canopy),
            range(VegetationLayer::Understory),
        ]);
        let paint = super::painted_land::paint_window(core.parcels.raster(), low, high);
        let painted = paint.chunks().next().is_some();
        // A compartment answers by its centre, at most half its side past a point of the window.
        let reach = Vector2::splat(COMPARTMENT_M * 0.5);
        let forests = core.allocator.forest_clearance.window(low - reach, high + reach);
        let opened = (forests.owners())
            .filter_map(|owner| Some((owner, core.forest_opened_day(owner)?)))
            .collect();
        Some(Self {
            generator: core.vegetation,
            edits,
            biome_map: Arc::clone(&core.biome_map),
            terrain: core.heightmap.clone(),
            roadbed: core.transit_network.roadbed.clone(),
            road_chunks: core.cached_road_mesh_chunks.clone(),
            sites,
            lots: Default::default(),
            shed_lawns: core.shed_lawns(low, high),
            index: core.terrain_query_index.window(tiles),
            fields: core.allocator.field_clearance.window(low, high),
            extraction: core.allocator.extraction_clearance.window(low, high),
            forests,
            opened,
            felling: core.felling_calendar(),
            props: core.lot_fences.clearance.window(low, high),
            water: core.watermap.visible_depth(),
            paint,
            painted,
            origin,
            span,
        })
    }

    pub(super) fn has_shed_lawns(&self) -> bool {
        !self.shed_lawns.is_empty()
    }

    pub(super) fn on_shed_lawn(&self, pos: Vector2) -> bool {
        (self.shed_lawns.iter()).any(|&quad| bedrock::cut::contains(quad, pos))
    }

    pub(super) fn lots(&self) -> &built::Lots {
        self.lots.get_or_init(|| {
            built::Lots::new(
                self.origin - Vector2::splat(QUERY_PAD_M),
                self.span + 2.0 * QUERY_PAD_M,
                &self.sites.grass_lots().collect::<Vec<_>>(),
                built::EDGE_M,
            )
        })
    }

    // Whether a point is inside the window the snapshot answers for.
    fn holds(&self, pos: Vector2) -> bool {
        let low = self.origin - Vector2::splat(QUERY_PAD_M);
        let high = self.origin + Vector2::splat(self.span + QUERY_PAD_M);
        pos.x >= low.x && pos.y >= low.y && pos.x <= high.x && pos.y <= high.y
    }
}

impl VegetationWorld for VegetationPatchInputs {
    fn generator(&self) -> &VegetationGenerator {
        &self.generator
    }

    fn edits(&self) -> &VegetationEdits {
        &self.edits
    }

    fn biome_map(&self) -> &BiomeMap {
        &self.biome_map
    }

    fn terrain(&self) -> &TerrainSystem {
        &self.terrain
    }

    fn world_size(&self) -> (f32, f32) {
        self.terrain.world_size()
    }

    fn roadbed(&self) -> &RoadbedSystem {
        &self.roadbed
    }

    fn road_chunks(&self) -> &RoadChunkMap {
        &self.road_chunks
    }

    fn with_surface<T>(&self, query: impl FnOnce(&GradedSurface<'_>, &mut QueryScratch) -> T) -> T {
        let surface = GradedSurface {
            terrain: &self.terrain,
            roadbed: &self.roadbed,
            sites: &self.sites,
            query_index: Some(&self.index),
        };
        SNAPSHOT_SCRATCH.with_borrow_mut(|scratch| query(&surface, scratch))
    }

    fn water_depth(&self, pos: Vector2) -> f32 {
        self.water.at_world(pos.x, pos.y)
    }

    fn drawn_water_surface(&self, pos: Vector2) -> Option<f32> {
        self.water
            .surface_at_world(pos.x, pos.y, |x, z| self.terrain.get_height(x, z))
    }

    fn lots_near(&self, origin: Vector2, span: f32) -> Vec<[Vector2; 4]> {
        debug_assert!(
            self.holds(origin) && self.holds(origin + Vector2::splat(span)),
            "vegetation snapshot read outside its window"
        );
        self.sites.grass_lots().collect()
    }

    fn work_area_covers(&self, pos: Vector2) -> bool {
        debug_assert!(
            self.holds(pos),
            "vegetation snapshot read outside its window"
        );
        self.fields.covers_point(pos) || self.extraction.covers_point(pos)
    }

    fn felled(&self, pos: Vector2) -> bool {
        debug_assert!(
            self.holds(pos),
            "vegetation snapshot read outside its window"
        );
        let opened = |owner| Some(self.opened.iter().find(|area| area.0 == owner)?.1);
        (self.felling.felled_days_ago(&self.forests, opened, pos)).is_some()
    }

    fn on_lot(&self, pos: Vector2) -> bool {
        self.lots()
            .at(pos)
            .iter()
            .any(|&lot| bedrock::cut::contains(lot, pos))
    }

    fn yard_prop_covers(&self, pos: Vector2) -> bool {
        debug_assert!(
            self.holds(pos),
            "vegetation snapshot read outside its window"
        );
        self.props.covers_point(pos)
    }

    fn blocks_yard_plant(&self, pos: Vector2) -> bool {
        debug_assert!(
            self.holds(pos),
            "vegetation snapshot read outside its window"
        );
        self.sites.blocks_yard_plant(pos)
    }

    fn in_yard_planting(&self, pos: Vector2) -> bool {
        debug_assert!(
            self.holds(pos),
            "vegetation snapshot read outside its window"
        );
        self.sites.in_yard_planting(pos)
    }

    fn on_placed_lot(&self, pos: Vector2) -> bool {
        debug_assert!(
            self.holds(pos),
            "vegetation snapshot read outside its window"
        );
        self.sites.on_placed_lot(pos)
    }

    fn painted(&self, x: f32, z: f32) -> bool {
        debug_assert!(
            self.holds(Vector2::new(x, z)),
            "vegetation snapshot read outside its window"
        );
        self.painted && super::painted_land::painted_at(&self.paint, x, z)
    }

    fn parallel(&self) -> bool {
        false
    }
}
