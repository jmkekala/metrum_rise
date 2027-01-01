// SPDX-License-Identifier: GPL-3.0-or-later

//! Terrain editing and terrain-patch Godot API methods.

use super::*;

#[godot_api(secondary)]
impl SimulationNode {
    /// Applies one immediate terrain sculpt edit: `strength` metres at the brush centre.
    #[func]
    pub fn sculpt_terrain(&mut self, pos: Vector2, radius: f32, strength: f32) {
        self.lock_core()
            .sculpt_terrain_internal(pos, radius, strength);
        self.refresh_snapshot_from_core();
    }

    /// Begins one batched world-editor terrain stroke.
    #[func]
    pub fn begin_terrain_stroke(&mut self) {
        self.lock_core().start_terrain_stroke_internal();
    }

    /// Finalizes one batched world-editor terrain stroke.
    #[func]
    pub fn end_terrain_stroke(&mut self) -> bool {
        let ended = {
            let mut core = self.lock_core();
            core.end_terrain_stroke_internal()
        };
        if ended {
            self.refresh_snapshot_from_core();
        }
        ended
    }

    /// Applies one batched terrain sculpt step during an active editor stroke: `strength` metres
    /// at the brush centre.
    #[func]
    pub fn sculpt_terrain_stroke_step(&mut self, pos: Vector2, radius: f32, strength: f32) {
        let core = {
            let mut core = self.lock_core();
            core.sculpt_terrain_stroke_step_internal(pos, radius, strength);
            core
        };
        Self::publish_terrain_render_state(&mut self.snapshot.write().unwrap(), &core);
    }

    /// Raycasts the committed surface when hovering, or the current edited heights when held.
    #[func]
    pub fn game_terrain_brush_hit(
        &self,
        origin: Vector3,
        direction: Vector3,
        #[opt(default = true)] live: bool,
    ) -> Variant {
        if live {
            Self::terrain_hit(&self.lock_core(), origin, direction)
        } else {
            self.frame_queries()
                .surface
                .and_then(|surface| surface.terrain_hit(origin, direction))
                .map_or_else(Variant::nil, |p| p.to_variant())
        }
    }

    /// Returns Flatten's target height in metres under `pos`: a building's floor height on its
    /// pad or paved yard, otherwise the source terrain height. Waits for the core: for a press.
    #[func]
    pub fn game_terrain_flatten_height(&self, pos: Vector2) -> f32 {
        self.lock_core().game_terrain_flatten_height_m(pos)
    }

    /// The hover preview under `pos`, without waiting for the core (`CODE-26`): the protection
    /// mask's first sample XZ, the footprint's protection kinds, the mask's revision and
    /// Flatten's target height there. `image` receives the mask only when its revision differs
    /// from `seen_revision`. Empty while the simulation holds the core: the tool keeps its last
    /// preview (`TERRAIN-67`).
    #[func]
    pub fn game_terrain_brush_preview(
        &self,
        pos: Vector2,
        radius: f32,
        seen_revision: i32,
        image: Gd<godot::classes::Image>,
    ) -> PackedFloat32Array {
        let Some(mut core) = self.try_lock_core() else {
            return PackedFloat32Array::new();
        };
        Self::game_terrain_preview(&mut core, pos, radius, seen_revision, image)
    }

    /// Captures gameplay brush settings and the flatten target for a new stroke.
    #[func]
    pub fn begin_game_terrain_stroke(
        &mut self,
        mode: i32,
        pos: Vector2,
        radius: f32,
        strength: f32,
        anchor_a: Vector3,
        anchor_b: Vector3,
    ) {
        if let Some(mode) = crate::nodes::sim::editing::TerrainBrushMode::from_index(mode) {
            self.lock_core()
                .begin_game_terrain_stroke(mode, pos, radius, strength, anchor_a, anchor_b);
        }
    }

    /// One frame of the open stroke in one wait for the core (`TERRAIN-67`): the ray's hit on
    /// the live ground, the stroke's step to it over `elapsed` seconds, the hit again on the
    /// moved ground, the preview there (as [`Self::game_terrain_brush_preview`] gives it) and
    /// the live height textures the step changed, with the stroke's live change when they did
    /// (`TERRAIN-74`: `{"origin": Vector2, "cell_m": float, "size": Vector2i, "bytes"}`, R32F
    /// rows along +z). `{"hit": Vector3, "preview": PackedFloat32Array, "patches": Array,
    /// "change": Dictionary}`, or empty when the ray misses the ground.
    #[func]
    pub fn game_terrain_stroke_frame(
        &mut self,
        origin: Vector3,
        direction: Vector3,
        elapsed: f64,
        radius: f32,
        seen_revision: i32,
        image: Gd<godot::classes::Image>,
    ) -> VarDictionary {
        let mut frame = VarDictionary::new();
        let mut core = self.lock_core();
        let Some(pointer) = core.intersect_terrain_internal(origin, direction) else {
            return frame;
        };
        core.game_terrain_stroke_step(Vector2::new(pointer.x, pointer.z), elapsed);
        // Movement of the ground can move the ray's intersection under a stationary mouse.
        let hit = core
            .intersect_terrain_internal(origin, direction)
            .unwrap_or(pointer);
        let preview = Self::game_terrain_preview(
            &mut core,
            Vector2::new(hit.x, hit.z),
            radius,
            seen_revision,
            image,
        );
        let mut patches = VarArray::new();
        let changed = core.visit_game_terrain_visual_patches(|(x, z), patch| {
            let mut data = VarDictionary::new();
            data.set("key", Vector2i::new(x as i32, z as i32));
            data.set(
                "size",
                Vector2i::new(patch.texture_width as i32, patch.texture_height as i32),
            );
            data.set(
                "bytes",
                PackedByteArray::from(Self::f32_bytes_vec(&patch.height_data).as_slice()),
            );
            patches.push(&data.to_variant());
        });
        if changed && let Some(change) = core.game_terrain_stroke_change() {
            let mut data = VarDictionary::new();
            data.set("origin", Vector2::new(change.origin[0], change.origin[1]));
            data.set("cell_m", change.cell_m);
            data.set(
                "size",
                Vector2i::new(change.size[0] as i32, change.size[1] as i32),
            );
            data.set(
                "bytes",
                PackedByteArray::from(Self::f32_bytes_vec(change.samples).as_slice()),
            );
            frame.set("change", data);
        }
        drop(core);
        frame.set("hit", hit);
        frame.set("preview", preview);
        frame.set("patches", patches);
        frame
    }

    /// Finalizes a gameplay stroke and publishes the committed payload revisions, and the
    /// moved roads' render chunks when "Roads follow" moved any (`ROAD-121`).
    #[func]
    pub fn end_game_terrain_stroke(&mut self) -> bool {
        let (changed, publication) = {
            let mut core = self.lock_core();
            let generation_before = core.road_tool_surface_generation;
            let changed = core.finish_game_terrain_stroke();
            let publication = (core.road_tool_surface_generation != generation_before)
                .then(|| core.finalize_network_render_products())
                .flatten();
            (changed, publication)
        };
        if let Some(publication) = publication {
            self.road_tool.publish(publication);
        }
        if changed {
            self.refresh_snapshot_from_core();
        }
        changed
    }

    /// Sets "Roads follow": while on, gameplay strokes leave road beds free and move the roads
    /// under them with the ground at release, within the road grade rule.
    #[func]
    pub fn set_game_terrain_roads_follow(&mut self, enabled: bool) {
        self.lock_core().game_terrain_roads_follow = enabled;
    }

    /// Why the last released stroke was undone, once; empty when it stood.
    #[func]
    pub fn take_game_terrain_rejection(&mut self) -> GString {
        self.lock_core()
            .game_terrain_rejection
            .take()
            .map_or_else(GString::new, GString::from)
    }

    /// The terrain payload generation a live brush texture hands off to after release.
    #[func]
    pub fn game_terrain_patch_generation(&self, key: Vector2i) -> i64 {
        let queries = self.frame_queries();
        queries
            .terrain_payload_patch_generations
            .get(&(key.x as usize, key.y as usize))
            .copied()
            .unwrap_or(0)
            .max(queries.terrain_payload_global_generation) as i64
    }

    /// Moves terrain toward a clicked rendered heightmap level.
    #[func]
    pub fn level_terrain(
        &mut self,
        pos: Vector2,
        radius: f32,
        target_height_m: f32,
        strength: f32,
    ) {
        self.lock_core()
            .level_terrain_internal(pos, radius, target_height_m, strength);
        self.refresh_snapshot_from_core();
    }

    /// Applies one batched terrain-level step during an active editor stroke.
    #[func]
    pub fn level_terrain_stroke_step(
        &mut self,
        pos: Vector2,
        radius: f32,
        target_height_m: f32,
        strength: f32,
    ) {
        let core = {
            let mut core = self.lock_core();
            core.level_terrain_stroke_step_internal(pos, radius, target_height_m, strength);
            core
        };
        Self::publish_terrain_render_state(&mut self.snapshot.write().unwrap(), &core);
    }

    /// Smooths terrain toward the local neighborhood average.
    #[func]
    pub fn smooth_terrain(&mut self, pos: Vector2, radius: f32, strength: f32) {
        self.lock_core()
            .smooth_terrain_internal(pos, radius, strength);
        self.refresh_snapshot_from_core();
    }

    /// Applies one batched terrain-smooth step during an active editor stroke.
    #[func]
    pub fn smooth_terrain_stroke_step(&mut self, pos: Vector2, radius: f32, strength: f32) {
        let core = {
            let mut core = self.lock_core();
            core.smooth_terrain_stroke_step_internal(pos, radius, strength);
            core
        };
        Self::publish_terrain_render_state(&mut self.snapshot.write().unwrap(), &core);
    }

    /// Moves terrain toward a slope defined by two clicked rendered anchor points.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub fn slope_terrain(
        &mut self,
        pos: Vector2,
        radius: f32,
        start_world: Vector2,
        start_height_m: f32,
        end_world: Vector2,
        end_height_m: f32,
        strength: f32,
    ) {
        self.lock_core().slope_terrain_internal(
            pos,
            radius,
            start_world,
            start_height_m,
            end_world,
            end_height_m,
            strength,
        );
        self.refresh_snapshot_from_core();
    }

    /// Applies one batched terrain-slope step during an active editor stroke.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub fn slope_terrain_stroke_step(
        &mut self,
        pos: Vector2,
        radius: f32,
        start_world: Vector2,
        start_height_m: f32,
        end_world: Vector2,
        end_height_m: f32,
        strength: f32,
    ) {
        let core = {
            let mut core = self.lock_core();
            core.slope_terrain_stroke_step_internal(
                pos,
                radius,
                start_world,
                start_height_m,
                end_world,
                end_height_m,
                strength,
            );
            core
        };
        Self::publish_terrain_render_state(&mut self.snapshot.write().unwrap(), &core);
    }

    fn publish_terrain_render_state(snapshot: &mut RenderSnapshot, core: &SimCore) {
        snapshot.terrain_dirty = core.terrain_dirty;
        snapshot.terrain_dirty_patch_states = Arc::new(core.terrain_dirty_patch_states());
        snapshot.terrain_payload_global_generation = core.terrain_payload_global_generation;
        snapshot.terrain_payload_patch_generations =
            Arc::new(core.terrain_payload_patch_generations.clone());
    }

    /// Returns whether the terrain mesh needs rebuilding.
    #[func]
    pub fn is_terrain_dirty(&self) -> bool {
        self.snapshot.read().unwrap().terrain_dirty
    }

    /// Acknowledges rendered terrain patch revisions without erasing newer mutations.
    #[func]
    pub fn acknowledge_terrain_patches(&mut self, flat_states: PackedInt64Array) -> bool {
        let acknowledged = flat_states
            .as_slice()
            .as_chunks::<3>()
            .0
            .iter()
            .filter_map(|state| {
                Some((
                    usize::try_from(state[0]).ok()?,
                    usize::try_from(state[1]).ok()?,
                    u64::try_from(state[2]).ok()?,
                ))
            })
            .collect::<Vec<_>>();
        let Some(mut core) = self.try_lock_core() else {
            return false;
        };
        let accepted = core.acknowledge_terrain_render_patches(&acknowledged);
        let terrain_dirty = core.terrain_dirty;
        let states = core.terrain_dirty_patch_states();
        let global_generation = core.terrain_payload_global_generation;
        let patch_generations = core.terrain_payload_patch_generations.clone();
        drop(core);

        let mut snapshot = self.snapshot.write().unwrap();
        snapshot.terrain_dirty = terrain_dirty;
        snapshot.terrain_dirty_patch_states = Arc::new(states);
        snapshot.terrain_payload_global_generation = global_generation;
        snapshot.terrain_payload_patch_generations = Arc::new(patch_generations);
        accepted
    }

    /// Returns true if the road/rail network was mutated and the visual mesh needs a rebuild.
    ///
    /// `NetworkRenderer._process` polls this each frame. The flag stays `true` until
    /// Godot acknowledges the exact revision it uploaded.
    #[func]
    pub fn is_network_dirty(&self) -> bool {
        self.snapshot.read().unwrap().network_dirty
    }

    /// Returns the exact network mesh revision currently published to the renderer.
    #[func]
    pub fn get_network_render_generation(&self) -> i64 {
        i64::try_from(self.snapshot.read().unwrap().network_generation).unwrap_or(i64::MAX)
    }

    /// Acknowledges one published network revision without erasing a newer road edit.
    #[func]
    pub fn acknowledge_network_render(&mut self, generation: i64) -> bool {
        let Ok(generation) = u64::try_from(generation) else {
            return false;
        };
        let Some(mut core) = self.try_lock_core() else {
            return false;
        };
        // The revision's chunks, for a road hydration still running (`RENDER-32-P`).
        let installed = Arc::clone(&core.pending_road_mesh_chunks);
        let accepted = core.acknowledge_network_render_generation(generation);
        if !accepted {
            return false;
        }

        // Keep the core guard until the matching road fields reach RenderSnapshot. Otherwise the
        // sim thread could publish G+1 between these locks and this acknowledgement could overwrite
        // only its road fields with the already-clean G state.
        let mut snapshot = self.snapshot.write().unwrap();
        snapshot.network_dirty = core.network_dirty;
        snapshot.network_generation = core.cached_road_mesh_generation;
        snapshot.road_mesh_chunks = Arc::clone(&core.published_road_mesh_chunks);
        snapshot.pending_road_mesh_chunks = Arc::clone(&core.pending_road_mesh_chunks);
        snapshot.road_mesh_full_replace = core.road_mesh_full_replace;
        snapshot.road_mesh_chunk_span_m = core.transit_network.roadbed.chunk_span_m();
        let (road_chunk_origin_x_m, road_chunk_origin_z_m) =
            core.transit_network.roadbed.chunk_origin_m();
        snapshot.road_mesh_chunk_origin_x_m = road_chunk_origin_x_m;
        snapshot.road_mesh_chunk_origin_z_m = road_chunk_origin_z_m;
        drop(snapshot);
        drop(core);
        self.road_hydration_acknowledged(generation, &installed);
        true
    }

    /// Returns render-patch layout metadata shared by terrain and water renderers.
    #[func]
    pub fn get_terrain_patch_layout(&self) -> VarDictionary {
        let snapshot = self.snapshot.read().unwrap();
        let mut dict = VarDictionary::new();
        dict.set(
            "patch_cols",
            i64::try_from(snapshot.terrain_patch_cols).unwrap_or(0),
        );
        dict.set(
            "patch_rows",
            i64::try_from(snapshot.terrain_patch_rows).unwrap_or(0),
        );
        dict.set(
            "patch_interval_cells",
            i64::try_from(snapshot.terrain_patch_interval_cells).unwrap_or(0),
        );
        dict.set("terrain_cell_m", f64::from(snapshot.terrain_cell_m));
        dict.set("chunk_span_m", f64::from(snapshot.terrain_chunk_span_m));
        dict.set(
            "patch_border_texels",
            i64::try_from(crate::simulation::terrain::TERRAIN_RENDER_PATCH_BORDER_TEXELS)
                .unwrap_or(0),
        );
        dict
    }

    /// Returns the currently dirty terrain render patches as flat `(x, z)` pairs.
    #[func]
    pub fn get_dirty_terrain_patches(&self) -> PackedInt32Array {
        let snapshot = self.snapshot.read().unwrap();
        let mut packed = PackedInt32Array::new();
        for &(patch_x, patch_z, _) in snapshot.terrain_dirty_patch_states.iter() {
            packed.push(i32::try_from(patch_x).unwrap_or(i32::MAX));
            packed.push(i32::try_from(patch_z).unwrap_or(i32::MAX));
        }
        packed
    }

    /// Returns dirty terrain patches as flat `(x, z, payload_generation)` triples.
    #[func]
    pub fn get_dirty_terrain_patch_payload_states(&self) -> PackedInt64Array {
        let snapshot = self.snapshot.read().unwrap();
        let mut packed = PackedInt64Array::new();
        for &(patch_x, patch_z, generation) in snapshot.terrain_dirty_patch_states.iter() {
            packed.push(i64::try_from(patch_x).unwrap_or(i64::MAX));
            packed.push(i64::try_from(patch_z).unwrap_or(i64::MAX));
            packed.push(i64::try_from(generation).unwrap_or(i64::MAX));
        }
        packed
    }

    /// Takes the payload patch `key` is built or changed from, as it is published now: its
    /// heights, shading masks, land cover and `surface_generation`. Empty when no job has built it
    /// yet (it is asked for then), or when `generation` (-1: any) is no longer the patch's.
    #[func]
    pub fn take_terrain_patch_payload(&self, key: Vector2i, generation: i64) -> VarDictionary {
        let (Ok(x), Ok(z)) = (usize::try_from(key.x), usize::try_from(key.y)) else {
            return VarDictionary::new();
        };
        self.patch_payloads
            .take::<TerrainPatchPayload>((x, z), u64::try_from(generation).ok())
            .map_or_else(VarDictionary::new, |payload| Self::terrain_patch_payload_dict(&payload))
    }

    /// The terrain payloads asked for by something drawn (x), all asked for (y), held until their
    /// patch is built (z) and refused for good (w). `O(asked)`.
    #[func]
    pub fn get_terrain_patch_payload_counts(&self) -> Vector4i {
        self.patch_payloads.counts::<TerrainPatchPayload>()
    }

    /// The terrain payload jobs' worker times since the last call while the perf channel is on
    /// (`TERRAIN-41`): `worker_jobs_queued`, `worker_jobs_running`, `worker_jobs_finished_total`,
    /// `worker_built`, `worker_retried`, and milliseconds `worker_queue_ms`, `worker_source_ms`
    /// (the core held), `worker_bake_ms`, `worker_run_ms` and the longest `worker_run_max_ms`.
    #[func]
    pub fn take_terrain_payload_worker_perf(&self) -> VarDictionary {
        let worker = self.patch_payloads.lock::<TerrainPatchPayload>().take_perf();
        let mut perf = VarDictionary::new();
        perf.set("worker_jobs_queued", worker.spawned.saturating_sub(worker.started) as i64);
        perf.set("worker_jobs_running", worker.started.saturating_sub(worker.finished) as i64);
        perf.set("worker_jobs_finished_total", worker.finished as i64);
        perf.set("worker_built", worker.built as i64);
        perf.set("worker_retried", worker.retried as i64);
        for (name, us) in [
            ("worker_queue_ms", worker.queue_us),
            ("worker_source_ms", worker.source_us),
            ("worker_bake_ms", worker.bake_us),
            ("worker_run_ms", worker.run_us),
            ("worker_run_max_ms", worker.run_max_us),
        ] {
            perf.set(name, us / 1000.0);
        }
        perf
    }

    /// Returns the terrain-border perimeter loop as world-space top positions.
    #[func]
    pub fn get_terrain_border_loop(&self) -> PackedVector3Array {
        PackedVector3Array::from_iter(
            self.snapshot
                .read()
                .unwrap()
                .terrain_border_loop
                .iter()
                .copied(),
        )
    }

    /// Returns the dimensions of the heightmap.
    #[func]
    pub fn get_heightmap_size(&self) -> Vector2 {
        let snapshot = self.snapshot.read().unwrap();
        Vector2::new(
            snapshot.heightmap_width as f32,
            snapshot.heightmap_height as f32,
        )
    }

    /// Returns the terrain world extent in metres.
    #[func]
    pub fn get_terrain_world_size(&self) -> Vector2 {
        self.snapshot.read().unwrap().terrain_world_size
    }

    // ── Terrain Queries ──

    /// Returns the terrain heightmap elevation at a world X/Z position, from the published
    /// surface (`CODE-26`): never the core lock, O(1). Zero before the first publication.
    #[func]
    pub fn get_height_at(&self, pos: Vector2) -> f32 {
        self.frame_queries()
            .surface
            .map_or(0.0, |surface| surface.height_at(pos))
    }

    /// Returns the visible world-surface height at a position: the compiled roadbed where a
    /// road covers it, else the graded surface (`TERRAIN-07-F`). Read from the published
    /// surface (`CODE-26`), never the core lock; zero before the first publication. The last answer
    /// is kept: several scripts a frame ask for the ground under the camera (`PERF-53`).
    #[func]
    pub fn get_world_surface_height(&self, pos: Vector2) -> f32 {
        let surface = self.snapshot.read().unwrap().queries.surface.clone();
        surface.map_or(0.0, |surface| {
            self.ground_asked.borrow_mut().height(&surface, pos)
        })
    }

    /// The surface a car at `from_y` stands on at a position: the visible one, or the road or
    /// open ground below where that is higher (a deck above, a tunnel's hill). NaN inside a hill
    /// with no road. Bare bedrock stands on the ground it covers, as it is drawn. Read from the
    /// published surface (`CODE-26`), never the core lock.
    #[func]
    pub fn get_surface_below(&self, pos: Vector2, from_y: f32) -> f32 {
        let below = self
            .frame_queries()
            .surface
            .and_then(|surface| surface.surface_below(pos, from_y));
        below.map_or(f32::NAN, |y| self.on_bedrock(pos, y))
    }

    /// What someone on foot whom the simulation does not move stands on at a position: `x` the
    /// height, [`Self::get_surface_below`]'s and on it the steps before the nearest door, and `y`
    /// the steps' part of it, 0 off them. Several calls a frame for the player on foot, one for each
    /// person of the player's jobs. Beside the surface query O(doors within 48 m); the core is
    /// taken, never waited for, only after 32 m or a changed building, and until it is free the
    /// doors last read answer.
    #[func]
    pub fn get_walked_surface(&self, pos: Vector2, from_y: f32) -> Vector2 {
        let y = self.get_surface_below(pos, from_y);
        if y.is_nan() {
            return Vector2::new(y, 0.0);
        }
        let mut doors = self.doors_near.borrow_mut();
        if doors.wants_look(pos, self.snapshot.read().unwrap().queries.doors) {
            let look = (self.try_lock_core()).and_then(|mut core| core.look_for_doors(pos));
            if let Some(look) = look {
                doors.keep(look);
            }
        }
        let steps = doors.steps_m(pos, y, from_y);
        Vector2::new(y + steps, steps)
    }

    /// What the driven car at `at` rolls on: `road` (paving too), `verge` (a road's graded side),
    /// `yard` (its unpaved part), or the open ground's biome name. Read from the published surface
    /// (`CODE-26`), never the core lock; `road` before the first publication.
    #[func]
    pub fn get_drive_ground(&self, at: Vector3) -> GString {
        use crate::simulation::terrain::graded::GroundClass;
        let pos = Vector2::new(at.x, at.z);
        let class = self
            .frame_queries()
            .surface
            .map_or(GroundClass::Road, |surface| surface.ground_class_at(pos, at.y));
        GString::from(match class {
            GroundClass::Road | GroundClass::Paved(_) => "road",
            GroundClass::Pad => "yard",
            GroundClass::Graded => "verge",
            GroundClass::Natural => self.biome_map().biome_at(at.x, at.z).primary.name(),
        })
    }

    /// What a foot at `at` comes down on: [`Self::get_drive_ground`]'s answer, with `gravel` for a
    /// gravel road. One call a step: one more road ray where that is a road.
    #[func]
    pub fn get_step_ground(&self, at: Vector3) -> GString {
        let kind = self.get_drive_ground(at);
        let gravel = kind == GString::from("road")
            && (self.frame_queries().surface)
                .is_some_and(|surface| surface.gravel_at(Vector2::new(at.x, at.z), at.y));
        if gravel { GString::from("gravel") } else { kind }
    }

    /// Where on the yards' paving `points` lie, for the leaves on it: each one's height and how
    /// near the paving's edge it is, 0 to 1 (the share of the points `beside_m` from it that are
    /// bare ground), or NaN off the paving and on roads. Read from the published surface
    /// (`CODE-26`), never the core lock. `O(points)` surface queries.
    #[func]
    pub fn get_paved_lot(&self, points: PackedVector2Array, beside_m: f32) -> PackedVector2Array {
        let queries = self.frame_queries();
        let spots = (queries.surface.as_ref())
            .map(|surface| surface.paved_lot_at(points.as_slice(), beside_m));
        PackedVector2Array::from(spots.unwrap_or_default())
    }

    /// Raycasts against the terrain heightmap: the hit, or `null` for none.
    ///
    /// Per-frame callers use it without `wait`: it never stalls the Godot main thread while the
    /// sim thread holds the core (a frame or an edit) and answers `null` then. One-shot input
    /// (a click, a stroke's start) passes `wait` and waits for the core, so it is never taken
    /// for a click on nothing (`CODE-20`, `CODE-25`).
    #[func]
    pub fn intersect_terrain(
        &self,
        ray_origin: Vector3,
        ray_dir: Vector3,
        #[opt(default = false)] wait: bool,
    ) -> Variant {
        self.lock_core_if(wait).map_or_else(Variant::nil, |core| {
            Self::terrain_hit(&core, ray_origin, ray_dir)
        })
    }

    /// [`Self::intersect_terrain`] for a hover: `false` while the sim thread holds the core,
    /// so the hover keeps its last answer instead of clearing (`CODE-25`).
    #[func]
    pub fn hover_terrain(&self, ray_origin: Vector3, ray_dir: Vector3) -> Variant {
        self.try_lock_core().map_or_else(
            || false.to_variant(),
            |core| Self::terrain_hit(&core, ray_origin, ray_dir),
        )
    }

    /// Raycasts against the visible world surface: the closest slab, road or
    /// graded ground, never ground a road covers (`TERRAIN-07-D`). The hit, or `null` for
    /// none; `wait` as for [`Self::intersect_terrain`].
    #[func]
    pub fn intersect_world_surface(
        &self,
        ray_origin: Vector3,
        ray_dir: Vector3,
        #[opt(default = false)] wait: bool,
    ) -> Variant {
        self.lock_core_if(wait)
            .map_or_else(Variant::nil, |mut core| {
                Self::world_surface_hit(&mut core, ray_origin, ray_dir)
            })
    }

    /// [`Self::intersect_world_surface`] for a hover: `false` while the sim thread holds the
    /// core, so the hover keeps its last answer instead of clearing (`CODE-25`).
    #[func]
    pub fn hover_world_surface(&self, ray_origin: Vector3, ray_dir: Vector3) -> Variant {
        self.try_lock_core().map_or_else(
            || false.to_variant(),
            |mut core| Self::world_surface_hit(&mut core, ray_origin, ray_dir),
        )
    }
}

impl SimulationNode {
    // The terrain hit as a `Vector3`, or `null` for none.
    // The brush preview under `pos` ([`Self::game_terrain_brush_preview`]): the protection
    // status, the mask exported as one byte per sample in one `set_data` when its revision
    // moved (`TERRAIN-67`; it was one `set_pixel` call a sample), and Flatten's target.
    fn game_terrain_preview(
        core: &mut SimCore,
        pos: Vector2,
        radius: f32,
        seen_revision: i32,
        mut image: Gd<godot::classes::Image>,
    ) -> PackedFloat32Array {
        let status = core.game_terrain_brush_status(pos, radius, true);
        let flatten = core.game_terrain_flatten_height_m(pos);
        let margin = core.heightmap.cell_size_m();
        let (half_x, half_z) = core.heightmap.half_world_extents();
        let mask = &core.terrain_brush_protection;
        let revision = (mask.revision & 0x00ff_ffff) as i32;
        if revision != seen_revision && mask.side != 0 {
            // Binary red coverage; the local kind bits stay in the cache.
            let bytes: PackedByteArray = mask
                .samples
                .iter()
                .map(|&kind| if kind == 0 { 0 } else { 255 })
                .collect();
            let side = mask.side as i32;
            image.set_data(side, side, false, godot::classes::image::Format::R8, &bytes);
        }
        PackedFloat32Array::from(
            [
                mask.origin[0] as f32 * margin - half_x,
                mask.origin[1] as f32 * margin - half_z,
                status as f32,
                revision as f32,
                flatten,
            ]
            .as_slice(),
        )
    }

    fn terrain_hit(core: &SimCore, ray_origin: Vector3, ray_dir: Vector3) -> Variant {
        core.intersect_terrain_internal(ray_origin, ray_dir)
            .map_or_else(Variant::nil, |p| p.to_variant())
    }

    // The visible world surface's hit as a `Vector3`, or `null` for none.
    fn world_surface_hit(core: &mut SimCore, ray_origin: Vector3, ray_dir: Vector3) -> Variant {
        core.prepare_site_queries();
        let ground = core.intersect_world_surface_internal(ray_origin, ray_dir);
        super::vegetation_api::bedrock::pick(core, ray_origin, ray_dir, ground)
            .map_or_else(Variant::nil, |p| p.to_variant())
    }
}
