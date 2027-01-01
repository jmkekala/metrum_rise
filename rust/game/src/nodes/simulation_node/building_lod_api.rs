// SPDX-License-Identifier: GPL-3.0-or-later

//! Thin main-thread bridge for shared building resources and coherent spatial LOD batches.

use super::*;
use crate::nodes::lod_policy::quality_from_id;
use crate::nodes::sim::render::building_lod::spatial::{Pose, query_bounds};
use crate::nodes::sim::render::building_lod::{BatchKey, Part, View};
use crate::nodes::sim::render::stream::backend::{GodotBackend, slot_census};
use crate::nodes::sim::render::stream::probe;
use crate::nodes::sim::render::stream::schedule::{Owner, with_ledger};
use crate::nodes::sim::render::stream::view::camera_planes;
use crate::nodes::sim::render::stream::layers::buildings::{
    Applied, BuildingLayer, Look, SLOT_LIMIT, SPARE_LIMIT,
};
use glam::{Mat3, Mat4, Vec2, Vec3};
use godot::classes::Camera3D;

#[godot_api(secondary)]
impl SimulationNode {
    /// The construction sites within `radius_m` of `near`, the nearest first, for who works there:
    /// `key`, `pose`, `runs` (the game is not paused), and in the pose's frame `walk` and `deck` (two
    /// ends each, or empty), `gate` and `helper` (x, y, z and yaw, or null), `lamps` (transforms) and
    /// `solid` (middle x and z, half size x and z each). As of the last drawn frame. `O(active sites)`.
    #[func]
    pub fn get_sites_near(&self, near: Vector3, radius_m: f32) -> VarArray {
        self.building_lods.sites.sites_near(glam::Vec3::new(near.x, near.y, near.z), radius_m)
    }

    /// Five numbers for each construction site within `radius_m` of `near`: the middle of its street
    /// side (x, z), the way to the street (x, z) and its progress. As of the last drawn frame, once its
    /// plot is planned. `O(active sites)`.
    #[func]
    pub fn get_site_mouths(&self, near: Vector3, radius_m: f32) -> PackedFloat32Array {
        self.building_lods.sites.site_mouths(glam::Vec3::new(near.x, near.y, near.z), radius_m)
    }

    /// The models of the things on a construction site by number (`SITE_MODELS`).
    #[func]
    pub fn get_site_models() -> PackedStringArray {
        crate::nodes::sim::render::building_sites::SITE_MODELS.iter().map(|&name| GString::from(name)).collect()
    }

    /// One real placement per asset for paused construction stills.
    #[cfg(debug_assertions)]
    #[func]
    pub fn debug_site_candidates(&self) -> VarArray {
        use crate::simulation::zoning::ZoneType;

        let core = self.lock_core();
        let mut result = VarArray::new();
        let mut seen = std::collections::BTreeSet::new();
        for (i, b) in core.allocator.buildings.iter().enumerate() {
            if b.broken || b.is_deserted || b.is_under_construction() || !seen.insert(&b.asset_id) {
                continue;
            }
            let Some(entry) = core.allocator.registry.get(&b.asset_id) else { continue };
            let mut top = 0.0_f32;
            let mut slant = false;
            for part in &entry.manifest.mesh_parts {
                if let Some([_, high]) = part.imported_bounds {
                    top = top.max(part.local_transform().transform_point3(high.into()).y);
                }
                if let Some(ring) = part.footprint.first() {
                    slant |= ring.iter().zip(ring.iter().cycle().skip(1))
                        .any(|(a, b)| (a[0] - b[0]).abs().min((a[1] - b[1]).abs()) > 1.5);
                }
                slant |= part.name.contains("corner");
            }
            let kind = match b.zone_type {
                ZoneType::Residential if top < 11.0 => "house",
                ZoneType::Residential if top > 14.0 => "block",
                ZoneType::Commercial if slant => "shop",
                _ => continue,
            };
            let lot = core.allocator.sites().lot_of(b, core.config.zone_cell_m);
            let mut item = VarDictionary::new();
            item.set("kind", kind);
            item.set("id", i as i64);
            item.set("asset", b.asset_id.as_str());
            item.set("base", Vector3::new(b.center_x, b.support_height_m, b.center_y));
            item.set("front", Vector3::new(b.facing_dir.x, 0.0, b.facing_dir.y));
            item.set("height", top);
            item.set("size", Vector2::new(lot.size()[0], lot.size()[1]));
            item.set("center", Vector2::new(lot.centre()[0], lot.centre()[1]));
            result.push(&item.to_variant());
        }
        result
    }

    /// Overrides drawing only. A negative index or completed progress clears the override.
    #[cfg(debug_assertions)]
    #[func]
    pub fn debug_site_progress(&mut self, index: i64, progress: f32) {
        let next = (index >= 0 && (0.0..1.0).contains(&progress))
            .then_some((index as usize, progress));
        if self.building_lods.sites.forced_index() != next.map(|v| v.0) {
            self.building_lods.invalidate_world();
        }
        self.building_lods.sites.forced = next;
    }

    /// Enumerate complete tier chains once at world loading/pack refresh. Returned slot IDs
    /// are presentation-local and valid only for the accompanying catalog generation.
    #[func]
    pub fn get_building_lod_catalog(&mut self) -> VarDictionary {
        let (shared, turnstile) = (Arc::clone(&self.core), Arc::clone(&self.core_turnstile));
        let core = Self::wait_for_shared_core(&turnstile, &shared);
        self.building_lods.load_catalog(&core.allocator.registry);
        drop(core);
        self.reset_building_draw();
        let mut parts = VarArray::new();
        for (id, part) in self.building_lods.catalog.iter().enumerate() {
            let mut item = VarDictionary::new();
            item.set("id", id as i64);
            item.set("asset_id", part.asset.as_str());
            item.set("part_index", part.index as i64);
            item.set(
                "paths",
                PackedStringArray::from_iter(
                    part.paths.iter().map(|path| GString::from(path.as_str())),
                ),
            );
            item.set("schemes", scheme_bindings(part));
            item.set("window_brightness", part.window_brightness);
            item.set("lamp", part.lamp);
            item.set("interior", part.interior.as_str());
            parts.push(&item.to_variant());
        }
        let mut result = VarDictionary::new();
        result.set("generation", self.building_lods.generation as i64);
        result.set("parts", parts);
        result
    }

    /// Install import availability once, preserving authored ordinals across failed tiers.
    /// Godot supplies a visible placeholder at slot zero if no source tier can be imported.
    #[func]
    pub fn configure_building_lod_resources(
        &mut self,
        generation: i64,
        availability: Array<PackedByteArray>,
        resource_bounds: Array<Aabb>,
    ) -> bool {
        if generation as u64 != self.building_lods.generation
            || availability.len() != self.building_lods.parts.len()
            || resource_bounds.len() != availability.len()
        {
            return false;
        }
        // Validate the complete transaction before replacing any table.
        for (id, loaded) in availability.iter_shared().enumerate() {
            let bounds = resource_bounds.at(id);
            if loaded.len() != self.building_lods.parts[id].fallback.len()
                || !loaded.as_slice().iter().any(|&value| value != 0)
                || !bounds.position.is_finite()
                || !bounds.size.is_finite()
                || bounds.size.x < 0.0
                || bounds.size.y < 0.0
                || bounds.size.z < 0.0
            {
                return false;
            }
        }
        for (id, loaded) in availability.iter_shared().enumerate() {
            let available: Vec<_> = loaded.as_slice().iter().map(|&value| value != 0).collect();
            let resource = resource_bounds.at(id);
            let to_vec = |p: Vector3| Vec3::new(p.x, p.y, p.z);
            let cull_bounds = [
                to_vec(resource.position),
                to_vec(resource.position + resource.size),
            ];
            let mut bounds = self.building_lods.parts[id].bounds;
            // If LOD0 itself failed, retain the available geometry rather than a zero-size
            // policy reference. Normal successful chains always keep imported LOD0 bounds.
            if bounds == [Vec3::ZERO; 2] {
                bounds = cull_bounds;
            }
            self.building_lods.parts[id] = Part::new(bounds, &available).unwrap();
            self.building_lods.parts[id].cull_bounds = cull_bounds;
        }
        let (shared, turnstile) = (Arc::clone(&self.core), Arc::clone(&self.core_turnstile));
        let core = Self::wait_for_shared_core(&turnstile, &shared);
        self.building_lods
            .refresh_geometry_margins(&core.allocator.registry);
        self.building_lods.invalidate_world();
        true
    }

    /// Draws the building batches in `scenario` from now on (`building_lods.gd`, once): the
    /// `RenderingServer` slots of `RENDER-32-L`. A second call keeps the slots.
    #[func]
    pub fn set_building_lod_scenario(&mut self, scenario: Rid) {
        if self.building_draw.is_none() && scenario.is_valid() {
            let mut backend = GodotBackend::new(scenario);
            backend.set_catalogue(Vec::new(), Vec::new(), reflection_parameters());
            self.building_draw = Some(BuildingDraw {
                backend,
                layer: BuildingLayer::new(SLOT_LIMIT, SPARE_LIMIT),
                applied: Applied::default(),
                waited: 0,
                apart: false,
                merged_us: 0.0,
            });
        }
    }

    /// Sets the water reflection's world (an invalid RID: none); the batches' proxies move
    /// into it.
    #[func]
    pub fn set_building_lod_reflection_scenario(&mut self, scenario: Rid) {
        if let Some(draw) = self.building_draw.as_mut() {
            draw.layer.drop_reflections(&mut draw.backend);
            draw.backend
                .set_reflection_scenario(scenario.is_valid().then_some(scenario));
            draw.layer.redraw_reflections(&mut draw.backend);
        }
    }

    /// Whether reused slots take fresh storage (the viewport draws motion vectors).
    #[func]
    pub fn set_building_lod_fresh_buffers(&mut self, fresh: bool) {
        if let Some(draw) = self.building_draw.as_mut() {
            draw.layer.set_fresh_buffers(fresh);
        }
    }

    /// Whether the building batches cast the sun's shadow (true unless a shadow benchmark's
    /// caster variant clears it, `RENDER-15`).
    #[func]
    pub fn set_building_cast_shadows(&mut self, cast: bool) {
        if let Some(draw) = self.building_draw.as_mut() {
            draw.layer.set_cast_shadows(&mut draw.backend, cast);
        }
    }

    /// Draws the building batches of all chunks together by look for `camera` (`RENDER-159`), just
    /// before the frame draws (`building_lods.gd`): until its first call each batch draws by itself.
    /// Costs as `stream::merged` states.
    #[func]
    pub fn draw_building_looks(&mut self, camera: Gd<Camera3D>) {
        let Some(draw) = self.building_draw.as_mut() else {
            return;
        };
        let start = std::time::Instant::now();
        let seen = camera_planes(&camera).zip(Some(camera.get_global_position().to_array()));
        draw.layer.set_merging(&mut draw.backend, !draw.apart);
        draw.layer.draw_merged(&mut draw.backend, seen);
        draw.merged_us = start.elapsed().as_secs_f64() * 1e6;
    }

    /// Draws the building batches together by look (from the start) or, for a comparison, each by
    /// itself, from the next [`Self::draw_building_looks`].
    #[func]
    pub fn set_building_merging(&mut self, on: bool) {
        if let Some(draw) = self.building_draw.as_mut() {
            draw.apart = !on;
        }
    }

    /// The looks' picking and writing in the last drawn frame, microseconds, then the looks and the
    /// instances written since the start.
    #[func]
    pub fn get_building_merging_stats(&self) -> PackedFloat64Array {
        self.building_draw.as_ref().map_or_else(PackedFloat64Array::new, |draw| {
            let [looks, instances] = draw.layer.merged().written();
            PackedFloat64Array::from([draw.merged_us, looks as f64, instances as f64])
        })
    }

    /// The draw census of the building batches' live slots, or `merged` of their looks' (`RENDER-44`,
    /// the stream benchmark's census only; see `backend::slot_census`). Empty before the batches
    /// draw. `O(slots)`.
    #[func]
    pub fn get_building_draw_census(&self, merged: bool) -> VarDictionary {
        self.building_draw.as_ref().map_or_else(VarDictionary::new, |draw| {
            slot_census(if merged { draw.layer.merged().pool() } else { draw.layer.pool() })
        })
    }

    /// Registers the mesh and material override (an invalid RID: none) a group draws with,
    /// built by `building_lods.gd` when [`Self::update_building_lods`] named it missing, and whether
    /// a surface of it blends over what lies behind (see-through glass).
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub fn register_building_lod_look(
        &mut self,
        part: i64,
        lod: i64,
        deserted: bool,
        scheme: i64,
        mesh: Rid,
        material: Rid,
        blends: bool,
    ) {
        let Some(draw) = self.building_draw.as_mut() else {
            return;
        };
        let look = Look {
            mesh: draw.backend.push_mesh(mesh),
            material: material
                .is_valid()
                .then(|| draw.backend.push_material(material)),
            blends,
        };
        let key = BatchKey {
            part: part as usize,
            deserted,
            scheme: scheme as u16,
            lod: lod as usize,
        };
        draw.layer.register(key, look);
    }

    /// Nonblocking, camera-driven building rendering (`RENDER-34`, `RENDER-32-L`): selects the
    /// tiers of the parts the camera's motion can have changed and draws the changed batches
    /// through the stream backend. `world_to_clip` is `projection` times the inverse of
    /// `camera_transform`, as the camera renders. The core is taken only for what the last frames
    /// do not know (`CODE-32`): changed buildings, chunks never placed, and the construction sites'
    /// machines, which move; while the simulation holds it the tiers follow the camera and those
    /// wait, `site_generation` and `sites` with them. Returns `busy` (the core was busy and nothing
    /// was placed before: the drawn frame stays), `reload`, `evaluated_parts`, `queried_chunks`, `uploaded_bytes` and
    /// `missing`: the groups (part, tier, deserted, scheme; four lanes each) to register before
    /// [`Self::publish_building_lods`] draws this frame. Resource loading never occurs here.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub fn update_building_lods(
        &mut self,
        generation: i64,
        world_to_clip: Projection,
        projection: Projection,
        camera_transform: Transform3D,
        render_size: Vector2,
        quality: i32,
        shadow_to_light: Vector3,
        shadow_distance: f32,
    ) -> VarDictionary {
        let start = std::time::Instant::now();
        let mut result = VarDictionary::new();
        result.set("busy", true);
        let view = View {
            world_to_clip: mat4(world_to_clip),
            render_size: Vec2::new(render_size.x, render_size.y),
            quality: quality_from_id(quality),
        };
        let to_vec = |p: Vector3| Vec3::new(p.x, p.y, p.z);
        let basis = camera_transform.basis;
        let pose = Pose {
            eye: to_vec(camera_transform.origin),
            basis: Mat3::from_cols(
                to_vec(basis.col_a()),
                to_vec(basis.col_b()),
                to_vec(basis.col_c()),
            ),
            projection: mat4(projection),
        };
        let margins = [self.building_lods.horizontal_margin, self.building_lods.top_margin];
        // The chunks in view of a city of `extent`; `None` for an invalid view.
        let bounds_in = |extent: Option<([i32; 4], f32)>| {
            let Some((occupied, support)) = extent else {
                return Some([0, 0, -1, -1]);
            };
            query_bounds(
                view,
                pose.eye,
                -pose.basis.z_axis,
                to_vec(shadow_to_light),
                shadow_distance,
                margins[0],
                support + margins[1],
                occupied,
            )
        };
        let (published, site_rows) = {
            let snapshot = self.snapshot.read().unwrap();
            (snapshot.queries.buildings, Arc::clone(&snapshot.queries.site_rows))
        };
        let lods = &mut self.building_lods;
        let known = bounds_in(lods.extent());
        let needs_core = generation as u64 != lods.generation
            || published.assets != lods.registry_revision
            || site_rows.generation != lods.sites.generation
            || !site_rows.members.is_empty()
            || lods.sites.has_work()
            || known.is_none_or(|bounds| {
                !lods.has_all((published.buildings, published.looks), bounds)
            });
        let shared = Arc::clone(&self.core);
        let core = needs_core.then(|| Self::try_lock_shared_core(&shared)).flatten();
        let update_start;
        let changed = if let Some(mut core) = core {
            if generation as u64 != lods.generation
                || lods.registry_revision != core.allocator.registry.revision()
            {
                result.set("reload", true);
                return result;
            }
            // The view reads the chunk lists and their bounds: the index's site part (`ALLOC-05`).
            core.prepare_site_queries();
            let occupied = core.allocator.building_chunk_bounds;
            let Some(bounds) =
                bounds_in(occupied.map(|chunks| (chunks, core.allocator.max_building_support_m)))
            else {
                return result;
            };
            update_start = std::time::Instant::now();
            core.refresh_site_rows();
            let changed = lods.update(&core.allocator, bounds, view, Some(pose));
            lods.sites.generation = core.site_rows.published().generation;
            result.set("site_generation", lods.sites.generation as i64);
            let sites = lods.site_frame(&core, pose.eye);
            if !sites.is_empty() {
                result.set("sites", sites);
            }
            changed
        } else {
            let (true, Some(bounds)) = (lods.is_placed(), known) else {
                return result;
            };
            update_start = std::time::Instant::now();
            lods.follow_camera(bounds, view, Some(pose))
        };
        let update_us = update_start.elapsed().as_secs_f64() * 1e6;
        result.set("busy", false);
        // Microseconds: the frame before the tier update (lock, site queries, bounds), the update;
        // only while the perf channel is on (each key a Godot string: AUDIT-stream finding 10).
        let perf = crate::debug::Channel::Perf.enabled();
        if perf {
            result.set("prepare_us", (update_start - start).as_secs_f64() * 1e6);
            result.set("update_us", update_us);
            result.set("placing_us", self.building_lods.placing_us);
            result.set("evaluating_us", self.building_lods.evaluating_us);
        }
        result.set("evaluated_parts", self.building_lods.evaluated_parts as i64);
        result.set("queried_chunks", self.building_lods.queried_chunks as i64);
        let waiting = self
            .building_draw
            .as_ref()
            .is_some_and(|draw| draw.layer.waiting());
        if !changed && self.building_lods.removed.is_empty() && !waiting {
            // An unchanged frame: nothing to draw, no batch visited. A frame that waits for
            // slots is offered again instead (`RENDER-42`).
            if let Some(draw) = self.building_draw.as_mut() {
                draw.applied = Applied::default();
            }
            result.set("uploaded_bytes", 0);
            return result;
        }
        let missing = self.missing_building_looks();
        if missing.is_empty() {
            let publish_start = std::time::Instant::now();
            result.set("uploaded_bytes", self.publish_building_lods());
            if perf {
                result.set("publish_us", publish_start.elapsed().as_secs_f64() * 1e6);
            }
        } else {
            result.set("missing", missing);
        }
        result
    }

    /// Draws the frame [`Self::update_building_lods`] left waiting for looks, once every group
    /// has one. Returns the bytes written, or -1 while a group still has no look.
    #[func]
    pub fn publish_building_lods(&mut self) -> i64 {
        let lods = &mut self.building_lods;
        let Some(draw) = self.building_draw.as_mut() else {
            // Nothing draws the batches: the frame is taken as published.
            lods.acknowledge();
            return 0;
        };
        if !draw.layer.missing(lods.changes()).is_empty() {
            return -1;
        }
        let start = std::time::Instant::now();
        let applied = draw
            .layer
            .apply(&mut draw.backend, &lods.removed, lods.changes());
        draw.applied = applied;
        // Charged to the frame's install ledger (`RENDER-32-Q`): a frame's publication is one
        // atomic unit (`RENDER-42`), so it is accounted, not split.
        let us = start.elapsed().as_secs_f64() * 1e6;
        let frame = godot::classes::Engine::singleton().get_process_frames();
        with_ledger(frame, |ledger| ledger.charge(Owner::BuildingPublication, us, us));
        // A chunk the pool could not take keeps its changes for the next offer; the removals
        // and every drawn chunk are done.
        let layer = &draw.layer;
        lods.acknowledge_except(|chunk| layer.waits(chunk));
        draw.waited = if layer.waiting() { draw.waited + 1 } else { 0 };
        if draw.waited == WAIT_NOTICE_FRAMES {
            crate::debug_log!(
                "buildings",
                "building LOD: {} slots short for {} frames; chunks wait undrawn (RENDER-42)",
                applied.blocked,
                WAIT_NOTICE_FRAMES
            );
        }
        applied.bytes as i64
    }

    /// The last published frame's work (the perf channel): batches `written`, `hidden` (emptied
    /// or their chunk left), `blocked` (slots the frame is short of: it waits whole), and the pool's `slots_live`, `slots_spare`,
    /// `slots_created` and `slots_freed` so far.
    #[func]
    pub fn get_building_lod_work(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        if let Some(draw) = self.building_draw.as_ref() {
            let pool = draw.layer.pool();
            let (created, freed) = pool.churn();
            out.set("written", draw.applied.written as i64);
            out.set("hidden", draw.applied.hidden as i64);
            out.set("blocked", draw.applied.blocked as i64);
            out.set("slots_live", pool.live() as i64);
            out.set("slots_spare", pool.spares() as i64);
            out.set("slots_created", created as i64);
            out.set("slots_freed", freed as i64);
        }
        out
    }

    /// The stream benchmark's drawn probe (`RENDER-32-N`): every chunk of the building LOD's
    /// current query with live batches, as `stream::probe` records; drawn when each live batch
    /// is, covered when some is (a chunk waiting for slots keeps its last batches). Benchmark
    /// only, `O(resident batches)`.
    #[func]
    pub fn probe_building_chunks(&self) -> PackedFloat32Array {
        let mut out = Vec::new();
        let size = crate::simulation::network::graph::RegionGraph::CHUNK_SIZE;
        for (&chunk, resident) in &self.building_lods.chunks {
            let live = || resident.batches.batches.iter().filter(|batch| batch.count > 0);
            if live().next().is_none() {
                continue;
            }
            let draws = |batch: &crate::nodes::sim::render::building_lod::Batch| {
                self.building_draw.as_ref().is_some_and(|draw| draw.layer.draws(chunk, batch.key))
            };
            let flags = if live().all(draws) {
                probe::DRAWN
            } else if live().any(draws) {
                probe::COVERED
            } else {
                0
            };
            let [x, z] = [chunk.0 as f32 * size, chunk.1 as f32 * size];
            probe::push_chunk(&mut out, [chunk.0, chunk.1, 0], flags, [x, z, x + size, z + size]);
        }
        PackedFloat32Array::from(out.as_slice())
    }

    /// The drawn building batches (tests and the stream benchmark's digests), one dictionary
    /// each: `chunk`, `part`, `lod`, `deserted`, `scheme`, `count` and `multimesh` (its RID).
    /// `O(batches)`.
    #[func]
    pub fn get_building_lod_batches(&self) -> VarArray {
        let mut out = VarArray::new();
        let Some(draw) = self.building_draw.as_ref() else {
            return out;
        };
        let pool = draw.layer.pool();
        for (chunk, key, slot) in draw.layer.batches() {
            let mut item = batch_identity(chunk, key);
            let slot = pool.slot(slot);
            item.set("multimesh", Rid::new(slot.multimesh));
            let count = self.building_lods.chunks.get(&chunk).map_or(0, |resident| {
                resident
                    .batches
                    .batches
                    .iter()
                    .find(|batch| batch.key == key)
                    .map_or(0, |batch| batch.count)
            });
            item.set("count", count as i64);
            out.push(&item.to_variant());
        }
        out
    }

    /// The building parts of 512 m chunk `chunk`, drawn or not, 14 floats each: a row-major 3×4
    /// pose, the `get_building_lod_catalog` id and the building's support height. For drive
    /// mode's collisions, once per chunk and drive. `O(the chunk's parts)`.
    #[func]
    pub fn get_building_part_rows(&self, chunk: Vector2i) -> PackedFloat32Array {
        let core = self.lock_core();
        let rows = self.building_lods.part_rows(&core.allocator, (chunk.x, chunk.y));
        PackedFloat32Array::from(rows)
    }
}

/// The building batches' backend and slots.
pub(crate) struct BuildingDraw {
    backend: GodotBackend,
    layer: BuildingLayer,
    applied: Applied,
    // Consecutive published frames with chunks waiting for slots.
    waited: u32,
    // Each batch draws by itself (a comparison).
    apart: bool,
    // The looks' picking and writing in the last drawn frame, microseconds.
    merged_us: f64,
}

// Published frames a chunk may wait for slots before the debug channel says so, once per wait.
const WAIT_NOTICE_FRAMES: u32 = 60;

impl SimulationNode {
    // The groups of the waiting frame without a look, four lanes each.
    fn missing_building_looks(&mut self) -> PackedInt32Array {
        let Some(draw) = self.building_draw.as_mut() else {
            return PackedInt32Array::new();
        };
        let lods = &self.building_lods;
        let missing = draw.layer.missing(lods.changes());
        let mut out = PackedInt32Array::new();
        for key in missing {
            for lane in [
                key.part as i32,
                key.lod as i32,
                i32::from(key.deserted),
                i32::from(key.scheme),
            ] {
                out.push(lane);
            }
        }
        out
    }

    // A new catalogue or the node leaving the tree: every slot and look goes, and the LOD state
    // forgets what it drew, so a later frame publishes every batch again (AUDIT-stream-2
    // finding 10: a node entering a tree again drew nothing until each batch changed).
    pub(super) fn reset_building_draw(&mut self) {
        if let Some(draw) = self.building_draw.as_mut() {
            draw.layer.reset(&mut draw.backend);
            draw.backend
                .set_catalogue(Vec::new(), Vec::new(), reflection_parameters());
            draw.waited = 0;
        }
        self.building_lods.invalidate_world();
        // No slot is left for the removals to return.
        self.building_lods.removed.clear();
    }
}

// The building layer's instance parameters: `REFLECTION_FLAG` first.
fn reflection_parameters() -> Vec<StringName> {
    vec![StringName::from("water_reflection_proxy")]
}

fn mat4(projection: Projection) -> Mat4 {
    Mat4::from_cols_array_2d(&projection.cols.map(|c| [c.x, c.y, c.z, c.w]))
}

fn batch_identity(
    chunk: (i32, i32),
    batch: crate::nodes::sim::render::building_lod::BatchKey,
) -> VarDictionary {
    let mut item = VarDictionary::new();
    item.set("chunk", Vector2i::new(chunk.0, chunk.1));
    item.set("part", batch.part as i64);
    item.set("lod", batch.lod as i64);
    item.set("deserted", batch.deserted);
    item.set("scheme", batch.scheme as i64);
    item
}

/// Publish one part's scheme table in manifest order; Godot binds the named source
/// materials without deciding which textures belong to which tier.
fn scheme_bindings(
    part: &crate::nodes::sim::render::building_lod::spatial::CatalogPart,
) -> VarArray {
    let mut schemes = VarArray::new();
    for scheme in &part.schemes {
        let mut lods = VarArray::new();
        for bindings in &scheme.lods {
            let mut materials = VarArray::new();
            for binding in bindings {
                let mut item = VarDictionary::new();
                item.set("material", binding.material.as_str());
                for (channel, path) in [
                    ("albedo", &binding.albedo),
                    ("orm", &binding.orm),
                    ("normal", &binding.normal),
                    ("emission", &binding.emission),
                ] {
                    if let Some(path) = path {
                        item.set(channel, path.as_str());
                    }
                }
                materials.push(&item.to_variant());
            }
            lods.push(&materials.to_variant());
        }
        let mut item = VarDictionary::new();
        item.set("id", scheme.id.as_str());
        item.set("lods", lods);
        schemes.push(&item.to_variant());
    }
    schemes
}
