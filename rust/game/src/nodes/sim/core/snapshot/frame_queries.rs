// SPDX-License-Identifier: GPL-3.0-or-later

//! The values Godot's per-frame queries read, published with the render snapshot (`CODE-26`):
//! the land cover's revisions, the coal pit overlay revision, the growth summary, the
//! visible surface (terrain and world-surface heights, the water level under the camera), the
//! construction sites' rows (`RENDER-30`), and what the building renderers and the backdrop are
//! current for (`CODE-32`). A query reads the latest publication and never takes
//! the core lock.
//!
//! Freshness: a publication carries the core's state when it was built. The simulation thread
//! publishes with the render snapshot after every frame and edit; a bridge call that took the
//! core on Godot's main thread republishes as it releases the core (`SimulationNode`'s core
//! guard), before the frame's readers run, so an edit is visible to the frame that made it.
//! Publications are ordered by a sequence taken under the core lock, and an older one never
//! replaces a newer one ([`FrameQueries::newer`]).
//!
//! Cost: a key compare, `O(1)` with no allocation, while nothing changed. A change republishes
//! only what moved: the growth strings (the hourly assessment), the vegetation revisions
//! (`O(edited patches)`), the terrain payload revisions (`O(revised patches)`) and the surface:
//! the road tool's terrain inputs of the noted patches, an `O(1)` roadbed copy and terrain and
//! water copies shared with the road tool's view (storage chunk handles, no sample copied), and
//! the site rows, `O(sites)` from their roster when a building revision moved
//! (`render::building_sites`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Weak};

use godot::prelude::{Vector2, Vector2i, Vector3};

use super::super::graded_stage::PreviewSites;
use super::super::road_terrain_inputs::RoadTerrainInputs;
use super::super::state::SimCore;
use super::door_steps::DoorsKey;
use crate::nodes::sim::render::building_sites::SiteRows;
use crate::nodes::sim::render::stream::layers::backdrop::SourceKey;
use crate::nodes::simulation_node::async_backdrop::source_key;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::demand::{GrowthDisplay, GrowthDisplayKey};
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::terrain::graded::{GradedSurface, GroundClass, QueryScratch};
use crate::simulation::vegetation::edits::pack_patch_key;
use crate::simulation::water::WaterSystem;

/// The visible surface as one publication saw it: the heightmap, the roadbed, the building
/// sites the road tool's terrain inputs captured per render patch, and the water, all shared,
/// none copied by a query. Its answers equal the core's while the publication is current.
pub(crate) struct SurfaceView {
    terrain: Arc<TerrainSystem>,
    roadbed: Arc<RoadbedSystem>,
    inputs: RoadTerrainInputs,
    water: Arc<WaterSystem>,
}

/// What a renderer of the buildings is current for (`CODE-32`): the world, the assets and the
/// allocator's two revisions. While it stands, the renderer need not take the core.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct BuildingsKey {
    /// The world epoch.
    pub(crate) world: u64,
    /// The asset registry's revision.
    pub(crate) assets: u64,
    /// `BuildingAllocator::building_ref_revision`.
    pub(crate) buildings: u64,
    /// `BuildingAllocator::building_visual_revision`.
    pub(crate) looks: u64,
}

impl BuildingsKey {
    /// The key of `allocator` in the world of epoch `world`. `O(1)`.
    pub(crate) fn of(allocator: &BuildingAllocator, world: u64) -> Self {
        Self {
            world,
            assets: allocator.registry.revision(),
            buildings: allocator.building_ref_revision(),
            looks: allocator.building_visual_revision,
        }
    }
}

impl SurfaceView {
    /// An upper bound of the ground's heights (`TerrainSystem::source_ceiling`, `VEG-36`). `O(1)`.
    pub(crate) fn source_ceiling(&self) -> f32 {
        self.terrain.source_ceiling()
    }

    /// The published road bands used to reconstruct local rock cuts for camera clearance.
    pub(crate) fn roadbed(&self) -> &RoadbedSystem {
        &self.roadbed
    }

    /// The heightmap elevation at a world X/Z position, as `SimCore::get_height_at_internal`.
    /// O(1).
    pub(crate) fn height_at(&self, pos: Vector2) -> f32 {
        self.terrain.sample_height_world(pos.x, pos.y)
    }

    /// Raycasts the published source terrain without taking the simulation lock.
    pub(crate) fn terrain_hit(
        &self,
        origin: godot::prelude::Vector3,
        direction: godot::prelude::Vector3,
    ) -> Option<godot::prelude::Vector3> {
        self.terrain.raycast_terrain(origin, direction)
    }

    /// The visible world-surface height, as `SimCore::get_world_surface_height_internal`: the
    /// road's where a road covers the point, else the graded ground. The graded query's own
    /// bound over the captured roadbed and sites (the index-free gather, as the road tool's
    /// view queries); allocation-free once this thread's scratch is warm.
    pub(crate) fn surface_height_at(&self, pos: Vector2) -> f32 {
        self.with_graded_surface(|surface, scratch| {
            surface.surface_height_at(f64::from(pos.x), f64::from(pos.y), scratch) as f32
        })
    }

    /// The highest surface at `pos` no higher than `from_y`: the visible one, or, where that is
    /// higher (a deck above, a tunnel's hill), the road or the open ground below. `None` inside a
    /// hill with no road. A road's shoulder answers with the slope it is drawn as, not its raised
    /// band (`RoadbedSystem::shoulder_drop_m`). One surface query, one road ray and that look-up.
    pub(crate) fn surface_below(&self, pos: Vector2, from_y: f32) -> Option<f32> {
        let top = self.surface_height_at(pos);
        let drawn = |y: f32| y - self.roadbed.shoulder_drop_m(pos.x, pos.y, y);
        if top <= from_y {
            return Some(drawn(top));
        }
        let ground = self.with_graded_surface(|surface, scratch| {
            surface.ground_height_at(f64::from(pos.x), f64::from(pos.y), scratch) as f32
        });
        let origin = Vector3::new(pos.x, from_y, pos.y);
        let road = self.roadbed.raycast(origin, Vector3::DOWN).map(|hit| drawn(hit.y));
        let ground = (ground <= from_y).then_some(ground);
        match (road, ground) {
            (Some(road), Some(ground)) => Some(road.max(ground)),
            (road, ground) => road.or(ground),
        }
    }

    /// The kind of ground a wheel at `pos`, height `y`, stands on; a road's deck over the ground
    /// or its tunnel under it is road, and so is a yard's paving. One surface gather and at most
    /// one road ray.
    pub(crate) fn ground_class_at(&self, pos: Vector2, y: f32) -> GroundClass {
        let (x, z) = (f64::from(pos.x), f64::from(pos.y));
        let (class, ground) = self.with_graded_surface(|surface, scratch| {
            surface.gather_near(x, z, 0.01, scratch);
            let class = match surface.mask_near(x, z, scratch) {
                GroundClass::Pad if surface.paved_near(x, z, scratch) => GroundClass::Road,
                class => class,
            };
            (class, surface.ground_height_near(x, z, scratch) as f32)
        });
        if (ground - y).abs() > 1.0 {
            let origin = Vector3::new(pos.x, y + 1.0, pos.y);
            if let Some(road) = self.roadbed.raycast(origin, Vector3::DOWN)
                && (road.y - y).abs() < 1.0
            {
                return GroundClass::Road;
            }
        }
        class
    }

    /// Whether the road at `pos`, height `y`, is gravel (`ROAD-148`). One road ray.
    pub(crate) fn gravel_at(&self, pos: Vector2, y: f32) -> bool {
        let origin = Vector3::new(pos.x, y + 1.0, pos.y);
        self.roadbed
            .raycast_piece(origin, Vector3::DOWN)
            .is_some_and(|(hit, piece)| (hit.y - y).abs() < 1.0 && self.roadbed.is_gravel(piece))
    }

    /// For each point that lies on a yard's paving, not on a road, its ground height and the share of
    /// the four points `beside_m` from it along the axes that are neither paving nor road, 0 to 1:
    /// how near the paving's edge it is. NaN for any other point. One surface gather over the
    /// points' box, then a paving query a point; for a paved one up to nine more and its height.
    pub(crate) fn paved_lot_at(&self, points: &[Vector2], beside_m: f32) -> Vec<Vector2> {
        let Some(&first) = points.first() else {
            return Vec::new();
        };
        let (low, high) = (points.iter()).fold((first, first), |(low, high), p| {
            (low.coord_min(*p), high.coord_max(*p))
        });
        let middle = (low + high) * 0.5;
        let reach = f64::from((high - low).x.max((high - low).y) * 0.5 + beside_m) + 0.01;
        self.with_graded_surface(|surface, scratch| {
            surface.gather_near(f64::from(middle.x), f64::from(middle.y), reach, scratch);
            // Most points lie on no paving, the cheaper of the two to ask for.
            let paved = |p: Vector2, scratch: &mut QueryScratch| {
                surface.paved_near(f64::from(p.x), f64::from(p.y), scratch)
            };
            let road = |p: Vector2, scratch: &mut QueryScratch| {
                surface.mask_near(f64::from(p.x), f64::from(p.y), scratch) == GroundClass::Road
            };
            (points.iter())
                .map(|&p| {
                    if !paved(p, scratch) || road(p, scratch) {
                        return Vector2::new(f32::NAN, 0.0);
                    }
                    let bare = [Vector2::RIGHT, Vector2::LEFT, Vector2::UP, Vector2::DOWN]
                        .into_iter()
                        .map(|way| p + way * beside_m)
                        .filter(|&near| !paved(near, scratch) && !road(near, scratch))
                        .count();
                    let y = surface.ground_height_near(f64::from(p.x), f64::from(p.y), scratch);
                    Vector2::new(y as f32, bare as f32 * 0.25)
                })
                .collect()
        })
    }

    /// The drawn water level under a camera with its 5 cm lift, NaN on dry land, as
    /// `SimulationNode::get_camera_water_surface_at` answered from the core: the water's
    /// bounded wet-neighbour reconstruction against the graded ground.
    pub(crate) fn camera_water_surface_at(&self, pos: Vector2) -> f32 {
        let level = crate::nodes::sim::render::water_reflection::display_water_surface(
            &self.water,
            &self.terrain,
            pos.x,
            pos.y,
        );
        // Most of a map is dry, and the graded ground beside a yard's walls is slow to read.
        if level.is_nan() {
            return f32::NAN;
        }
        // The camera clears the drawn ground, which is graded; the water is drawn over the base.
        let ground = self.with_graded_surface(|surface, scratch| {
            surface.ground_height_at(f64::from(pos.x), f64::from(pos.y), scratch) as f32
        });
        if level > ground {
            level + 0.05
        } else {
            f32::NAN
        }
    }

    /// Whether any water stands at `pos`, without the graded ground a level is held against: for
    /// callers that ask at hundreds of points, as the sound of the shore does. O(1).
    pub(crate) fn has_water_at(&self, pos: Vector2) -> bool {
        self.water.visible_depth_world(pos.x, pos.y) > 0.001
    }

    /// The water as published, shared. O(1).
    pub(crate) fn water(&self) -> &Arc<WaterSystem> {
        &self.water
    }

    /// The heightmap this view was published with: its height revisions say where the source
    /// moved (`TerrainSystem::height_revision_for_chunk`), consistent with every answer the view
    /// gives. `O(1)`.
    pub(crate) fn terrain(&self) -> &TerrainSystem {
        &self.terrain
    }

    /// Every building site's footprint and pad height, a site near several patches once each.
    pub(crate) fn for_each_pad(&self, mut pad: impl FnMut(&[Vector2], f32)) {
        for patch in self.inputs.patches.values() {
            patch.sites.for_each_pad(&mut pad);
        }
    }

    /// Runs `query` on the view's graded surface with this thread's reused scratch: the graded
    /// query's own bound over the captured roadbed and sites, from any thread, off the core.
    pub(crate) fn with_graded_surface<T>(
        &self,
        query: impl FnOnce(&GradedSurface<'_>, &mut QueryScratch) -> T,
    ) -> T {
        thread_local! {
            static SCRATCH: RefCell<QueryScratch> = RefCell::default();
        }
        let sites = PreviewSites::new(&self.terrain, &self.inputs);
        let surface = GradedSurface {
            terrain: &self.terrain,
            roadbed: &self.roadbed,
            sites: &sites,
            query_index: None,
        };
        SCRATCH.with_borrow_mut(|scratch| query(&surface, scratch))
    }
}

/// The ground height last asked for, and the surface and place it was for. Beside a yard's walls one
/// surface query takes 0.05 ms, and the scripts of a frame ask for the same place.
#[derive(Default)]
pub(crate) struct GroundAsked {
    // Weak: it holds no old world, and while it stands no other surface can take its address.
    surface: Weak<SurfaceView>,
    at: Vector2,
    height: f32,
}

impl GroundAsked {
    /// [`SurfaceView::surface_height_at`] of `surface` at `pos`, asked only when either changed.
    pub(crate) fn height(&mut self, surface: &Arc<SurfaceView>, pos: Vector2) -> f32 {
        if self.at != pos || !std::ptr::eq(self.surface.as_ptr(), Arc::as_ptr(surface)) {
            *self = Self {
                surface: Arc::downgrade(surface),
                at: pos,
                height: surface.surface_height_at(pos),
            };
        }
        self.height
    }
}

/// One publication of the per-frame values. Cloning shares every part.
#[derive(Clone, Default)]
pub(crate) struct FrameQueries {
    /// Orders publications; taken under the core lock.
    pub(crate) sequence: u64,
    /// The core's world epoch: moves when a world is created or loaded, whose revisions
    /// restart.
    pub(crate) world_epoch: u64,
    /// `SimulationNode::get_land_cover_epoch`'s value.
    pub(crate) land_cover_epoch: u64,
    /// The terrain payload revision every patch has at least.
    pub(crate) terrain_payload_global_generation: u64,
    /// Patch terrain payload revisions newer than the global one.
    pub(crate) terrain_payload_patch_generations: Arc<HashMap<(usize, usize), u64>>,
    /// Vegetation patch revisions by packed patch key; an absent key is zero.
    pub(crate) vegetation_patch_generations: Arc<HashMap<i64, u64>>,
    /// The part of those revisions that biome strokes made, by packed patch key.
    pub(crate) vegetation_biome_generations: Arc<HashMap<i64, u64>>,
    /// Revision of the committed coal pit visuals.
    pub(crate) coal_pit_overlay_revision: u64,
    /// The R/C/I growth summary (`DemandSystem::growth_display`).
    pub(crate) growth: Arc<[GrowthDisplay; 3]>,
    /// The visible surface; `None` before the first publication.
    pub(crate) surface: Option<Arc<SurfaceView>>,
    /// The construction sites' rows (`RENDER-30`).
    pub(crate) site_rows: Arc<SiteRows>,
    /// What the doors and the steps before them are current for (`RENDER-149`).
    pub(crate) doors: DoorsKey,
    /// What the building renderers are current for.
    pub(crate) buildings: BuildingsKey,
    /// The simulation's day.
    pub(crate) day_index: u32,
    /// What the backdrop's samples are current for; `None` before the first publication.
    pub(crate) sources: Option<SourceKey>,
}

impl FrameQueries {
    /// Whether this publication is newer than `other`.
    pub(crate) fn newer(&self, other: &Self) -> bool {
        self.sequence > other.sequence
    }

    /// The nine (terrain payload, vegetation) revision pairs a patch's land cover depends on,
    /// as `vegetation_api::land_cover::generations` reads them from the core. Nine lookups.
    pub(crate) fn land_cover_generations(&self, key: Vector2i) -> [i64; 18] {
        let mut result = [0; 18];
        for (i, pair) in result.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let x = key.x + i as i32 % 3 - 1;
            let z = key.y + i as i32 / 3 - 1;
            if x >= 0 && z >= 0 {
                pair[0] = self
                    .terrain_payload_patch_generations
                    .get(&(x as usize, z as usize))
                    .copied()
                    .unwrap_or(0)
                    .max(self.terrain_payload_global_generation) as i64;
                pair[1] = self
                    .vegetation_patch_generations
                    .get(&pack_patch_key(x, z))
                    .copied()
                    .unwrap_or(0) as i64;
            }
        }
        result
    }

    /// The forest floor's revision over the world rect `min..max`
    /// (`SimulationNode::get_floor_revision`): the sum, over the terrain render patches the rect
    /// touches, of their terrain payload, water and vegetation revisions, the vegetation's less
    /// what biome strokes made (the floor follows those by `get_biome_generation`). All only
    /// grow, so the sum moves exactly when a road, pad, field, grading, water or vegetation edit
    /// lands in one of them. Water render patches share the terrain's grid.
    /// O(patches touched); 0 before the first publication.
    pub(crate) fn floor_revision(&self, min: Vector2, max: Vector2) -> i64 {
        let Some(surface) = &self.surface else {
            return 0;
        };
        let mut keys = Vec::new();
        surface
            .terrain
            .append_render_patch_keys_for_world_bounds(min.x, min.y, max.x, max.y, &mut keys);
        keys.iter().fold(0u64, |sum, &(x, z)| {
            let terrain = self
                .terrain_payload_patch_generations
                .get(&(x, z))
                .copied()
                .unwrap_or(0)
                .max(self.terrain_payload_global_generation);
            // Biome strokes' share is left out: the floor follows those by the biome map's
            // generations, so a stroke rebuilds only the chunks it reached, not its patches.
            let key = pack_patch_key(x as i32, z as i32);
            let vegetation = self
                .vegetation_patch_generations
                .get(&key)
                .copied()
                .unwrap_or(0)
                .wrapping_sub(
                    self.vegetation_biome_generations
                        .get(&key)
                        .copied()
                        .unwrap_or(0),
                );
            let water = surface.water.render_patch_generation(x, z);
            sum.wrapping_add(terrain)
                .wrapping_add(water)
                .wrapping_add(vegetation)
        }) as i64
    }
}

// Everything a publication reads from the core, compared before anything is rebuilt.
#[derive(Clone, Copy, PartialEq)]
struct PublishedKey {
    world_epoch: u64,
    terrain_payload_counter: u64,
    terrain_payload_global_generation: u64,
    vegetation_epoch: u64,
    coal_pit_overlay_revision: u64,
    growth: GrowthDisplayKey,
    terrain_source_generation: u64,
    roadbed_generation: u64,
    terrain_inputs_site_revision: u64,
    water_generation: u64,
    // A water edit replaces the water whole, restarting its render generation: the surface
    // stamp every water edit bumps tells the replacements apart.
    surface_generation: u64,
    site_rows_generation: u64,
    doors: DoorsKey,
    buildings: BuildingsKey,
    day_index: u32,
    sources: SourceKey,
}

/// The latest publication and what it was built from; derived, never saved.
#[derive(Default)]
pub(crate) struct FrameQueriesPublisher {
    published: FrameQueries,
    key: Option<PublishedKey>,
    // The terrain and water copies the published surface and the road tool's view share, with
    // the world epoch and the terrain source or water render generation they were copied at.
    terrain: Option<((u64, u64), Arc<TerrainSystem>)>,
    water: Option<((u64, u64, u64), Arc<WaterSystem>)>,
}

impl SimCore {
    fn frame_queries_key(&self) -> PublishedKey {
        PublishedKey {
            world_epoch: self.world_epoch,
            terrain_payload_counter: self.terrain_payload_generation_counter,
            terrain_payload_global_generation: self.terrain_payload_global_generation,
            vegetation_epoch: self.vegetation_edits.epoch(),
            coal_pit_overlay_revision: self.get_coal_pit_overlay_revision_internal(),
            growth: self.demand.growth_display_key(),
            terrain_source_generation: self.terrain_copy_key().1,
            roadbed_generation: self.transit_network.roadbed.generation(),
            terrain_inputs_site_revision: self.road_terrain_inputs.site_revision(),
            water_generation: self.watermap.render_generation(),
            surface_generation: self.road_tool_surface_generation,
            site_rows_generation: self.site_rows.published().generation,
            doors: self.doors_key(),
            buildings: BuildingsKey::of(&self.allocator, self.world_epoch),
            day_index: self.time.day_index,
            sources: source_key(self),
        }
    }

    /// The latest publication of the per-frame values.
    pub(crate) fn frame_queries(&self) -> &FrameQueries {
        &self.frame_queries.published
    }

    /// An immutable copy of the heightmap at its current source generation, made once per
    /// generation and shared by the published surface and the road tool's view. The copy
    /// shares the sample chunks: `O(storage chunks)` handles when the generation moved, else
    /// `O(1)`.
    pub(crate) fn shared_terrain_copy(&mut self) -> Arc<TerrainSystem> {
        let key = self.terrain_copy_key();
        match &self.frame_queries.terrain {
            Some((copied, terrain)) if *copied == key => Arc::clone(terrain),
            _ => {
                let terrain = Arc::new(self.heightmap.clone());
                self.frame_queries.terrain = Some((key, Arc::clone(&terrain)));
                terrain
            }
        }
    }

    /// The key a terrain copy is current for: the world epoch and the heightmap's source
    /// generation. A replaced world may restart at an equal generation, so the key holds the
    /// epoch too (`ROAD-115`).
    pub(crate) fn terrain_copy_key(&self) -> (u64, u64) {
        let generation = self
            .game_terrain_stroke
            .as_ref()
            .map_or_else(|| self.heightmap.source_generation(), |stroke| {
                stroke.published_source_generation
            });
        (self.world_epoch, generation)
    }

    /// The key a water copy is current for: the world epoch, the water's render generation and
    /// the surface stamp. A load replaces the water whole and restarts its render generation
    /// (a fill edit continues it), so the key holds the surface stamp every water edit bumps too
    /// (`ROAD-114`); a
    /// terrain edit updates the water in place and advances the generation when any depth
    /// changed (`TERRAIN-38`).
    pub(crate) fn water_copy_key(&self) -> (u64, u64, u64) {
        (
            self.world_epoch,
            self.watermap.render_generation(),
            self.road_tool_surface_generation,
        )
    }

    /// [`Self::shared_terrain_copy`] for the water, keyed by [`Self::water_copy_key`].
    pub(crate) fn shared_water_copy(&mut self) -> Arc<WaterSystem> {
        let key = self.water_copy_key();
        match &self.frame_queries.water {
            Some((copied, water)) if *copied == key => Arc::clone(water),
            _ => {
                let water = Arc::new(self.watermap.clone());
                self.frame_queries.water = Some((key, Arc::clone(&water)));
                water
            }
        }
    }

    /// Brings the published per-frame values up to the core's state; the new publication when
    /// anything a reader sees moved, else `None`. `O(1)` while nothing changed (see the module
    /// docs for a change). Readies only the site part of a stale building index (`ALLOC-05`).
    pub(crate) fn refresh_frame_queries(&mut self) -> Option<FrameQueries> {
        // The noted patches' inputs first: a rebuild that queried sites moves the key. Any
        // rebuild (this one, the road tool's, a payload drain's) advances the site revision when
        // the inputs' content changed.
        if self.road_terrain_inputs.has_changes() {
            self.refresh_road_terrain_inputs_for_readers();
        }
        // The site rows likewise: a changed buffer moves their generation in the key.
        self.refresh_site_rows();
        let key = self.frame_queries_key();
        let previous = self.frame_queries.key;
        if previous == Some(key) {
            return None;
        }
        let moved =
            |field: fn(&PublishedKey) -> u64| previous.is_none_or(|p| field(&p) != field(&key));
        let world = moved(|k| k.world_epoch);
        let surface = world
            || moved(|k| k.terrain_inputs_site_revision)
            || moved(|k| k.terrain_source_generation)
            || moved(|k| k.roadbed_generation)
            || moved(|k| k.water_generation)
            || moved(|k| k.surface_generation);
        let mut queries = self.frame_queries.published.clone();
        if world || moved(|k| k.terrain_payload_counter) || moved(|k| k.terrain_payload_global_generation)
        {
            queries.terrain_payload_global_generation = self.terrain_payload_global_generation;
            queries.terrain_payload_patch_generations =
                Arc::new(self.terrain_payload_patch_generations.clone());
        }
        if world || moved(|k| k.vegetation_epoch) {
            queries.vegetation_patch_generations =
                Arc::new(self.vegetation_edits.patch_generations().collect());
            queries.vegetation_biome_generations =
                Arc::new(self.vegetation_edits.biome_patch_generations().collect());
        }
        if previous.is_none_or(|p| p.growth != key.growth) {
            queries.growth = Arc::new(self.demand.growth_display());
        }
        queries.land_cover_epoch = self
            .terrain_payload_generation_counter
            .wrapping_add(self.vegetation_edits.epoch())
            .wrapping_add(self.watermap.render_generation());
        queries.coal_pit_overlay_revision = key.coal_pit_overlay_revision;
        queries.world_epoch = key.world_epoch;
        queries.site_rows = Arc::clone(self.site_rows.published());
        queries.doors = key.doors;
        queries.buildings = key.buildings;
        queries.day_index = key.day_index;
        queries.sources = Some(key.sources);
        if surface {
            queries.surface = Some(Arc::new(SurfaceView {
                terrain: self.shared_terrain_copy(),
                roadbed: Arc::new(self.transit_network.roadbed.snapshot()),
                inputs: self.road_terrain_inputs.current(),
                water: self.shared_water_copy(),
            }));
        }
        queries.sequence = self.frame_queries.published.sequence + 1;
        self.frame_queries.published = queries.clone();
        self.frame_queries.key = Some(key);
        Some(queries)
    }
}
