// SPDX-License-Identifier: GPL-3.0-or-later

//! Water rendering and water-patch Godot API methods.

use super::*;
use crate::nodes::sim::core::SurfaceView;

pub(super) fn first_water_surfaces_for_rays(
    surface: &SurfaceView,
    origin: Vector3,
    directions: &[Vector3],
    max_distance_m: f32,
) -> Vec<f32> {
    if !surface.water().has_water() {
        return vec![f32::NAN; directions.len()];
    }
    crate::thread_pools::install(|| {
        directions
            .par_iter()
            .map(|&direction| {
                crate::nodes::sim::render::water_reflection::first_water_surface(
                    surface.water(),
                    surface.terrain(),
                    origin,
                    direction,
                    max_distance_m,
                )
            })
            .collect()
    })
}

// Exact source revisions, not render acknowledgements: the march reads base terrain and depth.
// An open gameplay stroke holds the published terrain until release (`terrain_copy_key`,
// `TERRAIN-67`).
fn reflection_sources(surface: &SurfaceView) -> [i64; 3] {
    [
        surface.terrain().source_generation() as i64,
        surface.water().render_generation() as i64,
        i64::from(surface.water().has_water()),
    ]
}

#[godot_api(secondary)]
impl SimulationNode {
    /// Returns whether the water mesh needs rebuilding.
    #[func]
    pub fn is_water_dirty(&self) -> bool {
        self.snapshot.read().unwrap().water_dirty
    }

    /// Acknowledges rendered water patch revisions without erasing newer mutations.
    #[func]
    pub fn acknowledge_water_patches(&mut self, flat_states: PackedInt64Array) -> bool {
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
        let acknowledged_keys = acknowledged
            .iter()
            .filter_map(|&(patch_x, patch_z, generation)| {
                (core.watermap.render_patch_generation(patch_x, patch_z) == generation)
                    .then_some((patch_x, patch_z))
            })
            .collect::<Vec<_>>();
        for (patch_x, patch_z, generation) in acknowledged {
            core.watermap
                .acknowledge_render_patch(patch_x, patch_z, generation);
        }
        core.water_dirty = !core.watermap.dirty_render_patches().is_empty();
        let water_dirty = core.water_dirty;
        let states = core.watermap.dirty_render_patch_states();
        let generation = core.watermap.render_generation();
        drop(core);

        let mut snapshot = self.snapshot.write().unwrap();
        snapshot.water_dirty = water_dirty;
        snapshot.water_dirty_patch_states = Arc::new(states);
        snapshot.water_payload_generation = generation;
        drop(snapshot);
        let mut mesh_jobs = self.lock_water_patch_mesh_jobs();
        for (patch_x, patch_z) in acknowledged_keys {
            mesh_jobs.forget_unrequested(patch_x, patch_z);
        }
        true
    }

    /// Returns the currently dirty water render patches as flat `(x, z)` pairs.
    #[func]
    pub fn get_dirty_water_patches(&self) -> PackedInt32Array {
        let snapshot = self.snapshot.read().unwrap();
        let mut packed = PackedInt32Array::new();
        for &(patch_x, patch_z, _) in snapshot.water_dirty_patch_states.iter() {
            packed.push(i32::try_from(patch_x).unwrap_or(i32::MAX));
            packed.push(i32::try_from(patch_z).unwrap_or(i32::MAX));
        }
        packed
    }

    /// Returns dirty water patches as flat `(x, z, payload_generation)` triples.
    #[func]
    pub fn get_dirty_water_patch_payload_states(&self) -> PackedInt64Array {
        let snapshot = self.snapshot.read().unwrap();
        let mut packed = PackedInt64Array::new();
        for &(patch_x, patch_z, generation) in snapshot.water_dirty_patch_states.iter() {
            packed.push(i64::try_from(patch_x).unwrap_or(i64::MAX));
            packed.push(i64::try_from(patch_z).unwrap_or(i64::MAX));
            packed.push(i64::try_from(generation).unwrap_or(i64::MAX));
        }
        packed
    }

    /// Requests async water patch payload preparation for flat `(patch_x, patch_z)` pairs.
    #[func]
    pub fn request_water_patch_payloads(
        &mut self,
        flat_requests: PackedInt32Array,
    ) -> VarDictionary {
        let requests = Self::water_patch_payload_keys_from_flat(&flat_requests);
        let raw_count = requests.len();
        let mut stats = VarDictionary::new();
        stats.set("raw_count", i64::try_from(raw_count).unwrap_or(i64::MAX));
        stats.set("accepted_count", 0_i64);
        stats.set("duplicate_count", 0_i64);
        stats.set("in_flight_count", 0_i64);
        stats.set("build_queued_count", 0_i64);
        if requests.is_empty() {
            return stats;
        }

        let (source_generation, surface_generation) = {
            let snapshot = self.snapshot.read().unwrap();
            (
                snapshot.water_payload_generation,
                snapshot.network_generation,
            )
        };
        let mut accepted_count = 0_usize;
        let mut duplicate_count = 0_usize;
        let mut in_flight_count = 0_usize;
        let mut build_queued_count = 0_usize;
        let mut build_requests = Vec::new();
        {
            let mut jobs = self.lock_water_patch_payload_jobs();
            let mut requested_key_lookup = HashSet::new();
            for key in requests {
                if !requested_key_lookup.insert(key) {
                    duplicate_count += 1;
                    continue;
                }
                jobs.drop_stale_key_for_generation(key, source_generation, surface_generation);
                jobs.drop_missing_ready_payload(key);
                let in_flight = jobs.in_flight.contains_key(&key);
                if jobs.has_current_pending_or_ready(key, source_generation, surface_generation) {
                    duplicate_count += 1;
                    in_flight_count += usize::from(in_flight);
                    continue;
                }
                let request_id = jobs.request(key, source_generation, surface_generation);
                build_requests.push(WaterPatchPayloadRequest {
                    key,
                    request_id,
                    source_generation,
                    surface_generation,
                });
                accepted_count += 1;
                build_queued_count += 1;
            }
        }

        if !build_requests.is_empty() {
            let core = Arc::clone(&self.core);
            let jobs = Arc::clone(&self.water_patch_payload_jobs);
            self.async_jobs.spawn(move || {
                let (built, failed) =
                    SimulationNode::try_prepare_water_patch_payloads(&core, build_requests);
                let mut job_state = jobs
                    .lock()
                    .expect("water payload job lock poisoned during result publication");
                job_state.completed.extend(built);
                job_state.failed.extend(failed);
            });
        }

        stats.set(
            "accepted_count",
            i64::try_from(accepted_count).unwrap_or(i64::MAX),
        );
        stats.set(
            "duplicate_count",
            i64::try_from(duplicate_count).unwrap_or(i64::MAX),
        );
        stats.set(
            "in_flight_count",
            i64::try_from(in_flight_count).unwrap_or(i64::MAX),
        );
        stats.set(
            "build_queued_count",
            i64::try_from(build_queued_count).unwrap_or(i64::MAX),
        );
        stats
    }

    /// Returns ready async water patch payloads without blocking on patch extraction.
    ///
    /// Failed request keys, and those of requests whose ready payload went stale (its
    /// generations moved) or missing (`TERRAIN-35`), are returned as flat `(patch_x, patch_z)`
    /// pairs and become eligible for a later retry after their matching request state is
    /// cleared.
    #[func]
    pub fn poll_ready_water_patch_payloads(&mut self, max_patches: i32) -> VarDictionary {
        let (completed_payloads, failed_payloads) = self.drain_completed_water_patch_payload_jobs();
        let completed_count = completed_payloads.len();
        let max_patches = usize::try_from(max_patches).unwrap_or(0);
        let mut patches = VarArray::new();
        let mut stats = VarDictionary::new();
        stats.set("patches", patches.to_variant());
        stats.set(
            "completed_count",
            i64::try_from(completed_count).unwrap_or(i64::MAX),
        );
        stats.set("ready_before_count", 0_i64);
        stats.set("emitted_count", 0_i64);
        stats.set("stale_ready_count", 0_i64);
        stats.set("missing_ready_count", 0_i64);
        stats.set("failed_count", 0_i64);
        stats.set("failed_patch_keys", PackedInt32Array::new());
        stats.set("requested_before_count", 0_i64);
        stats.set("requested_after_count", 0_i64);

        let (source_generation, surface_generation) = {
            let snapshot = self.snapshot.read().unwrap();
            (
                snapshot.water_payload_generation,
                snapshot.network_generation,
            )
        };
        let mut jobs = self.lock_water_patch_payload_jobs();
        if !completed_payloads.is_empty() {
            jobs.ingest_completed(completed_payloads);
        }
        let mut failed_keys = jobs.ingest_failed(failed_payloads);
        let ready_before_count = jobs.ready.len();
        let requested_before_count = jobs.requested.len();
        let [emitted_count, stale_ready_count, missing_ready_count] = jobs.take_ready(
            max_patches,
            source_generation,
            surface_generation,
            &mut failed_keys,
            |payload| {
                patches.push(&Self::water_patch_payload_dict(&payload).to_variant());
            },
        );
        let mut failed_patch_keys = PackedInt32Array::new();
        for key in &failed_keys {
            failed_patch_keys.push(i32::try_from(key.patch_x).unwrap_or(i32::MAX));
            failed_patch_keys.push(i32::try_from(key.patch_z).unwrap_or(i32::MAX));
        }
        stats.set(
            "failed_count",
            i64::try_from(failed_keys.len()).unwrap_or(i64::MAX),
        );
        stats.set("failed_patch_keys", failed_patch_keys);
        if max_patches == 0 {
            stats.set(
                "ready_before_count",
                i64::try_from(ready_before_count).unwrap_or(i64::MAX),
            );
            stats.set(
                "requested_before_count",
                i64::try_from(requested_before_count).unwrap_or(i64::MAX),
            );
            stats.set(
                "requested_after_count",
                i64::try_from(jobs.requested.len()).unwrap_or(i64::MAX),
            );
            return stats;
        }

        stats.set("patches", patches.to_variant());
        stats.set(
            "ready_before_count",
            i64::try_from(ready_before_count).unwrap_or(i64::MAX),
        );
        stats.set(
            "emitted_count",
            i64::try_from(emitted_count).unwrap_or(i64::MAX),
        );
        stats.set(
            "stale_ready_count",
            i64::try_from(stale_ready_count).unwrap_or(i64::MAX),
        );
        stats.set(
            "missing_ready_count",
            i64::try_from(missing_ready_count).unwrap_or(i64::MAX),
        );
        stats.set(
            "requested_before_count",
            i64::try_from(requested_before_count).unwrap_or(i64::MAX),
        );
        stats.set(
            "requested_after_count",
            i64::try_from(jobs.requested.len()).unwrap_or(i64::MAX),
        );
        stats
    }

    /// The water mesh jobs' state (`TERRAIN-63`, tests and the debug view): `in_flight` (builds
    /// running), `requested` (variants asked for and not yet handed back), `ready`, `cache`
    /// (variants held) and `cache_patches` (flat x, z pairs of the patches holding a cached variant,
    /// sorted). `O(cache)`: a status read.
    #[func]
    pub fn get_water_mesh_job_counts(&self) -> VarDictionary {
        let jobs = self.lock_water_patch_mesh_jobs();
        let mut patches: Vec<(usize, usize)> =
            jobs.cache.keys().map(|key| (key.patch_x, key.patch_z)).collect();
        patches.sort_unstable();
        patches.dedup();
        let flat: PackedInt32Array = patches
            .iter()
            .flat_map(|&(x, z)| [x as i32, z as i32])
            .collect();
        let mut out = VarDictionary::new();
        out.set("in_flight", jobs.in_flight.len() as i64);
        out.set("requested", jobs.requested.len() as i64);
        out.set("ready", jobs.ready.len() as i64);
        out.set("cache", jobs.cache.len() as i64);
        out.set("cache_patches", flat);
        out
    }

    /// Drops every water mesh and mesh request of the released patches in flat `(patch_x, patch_z)`
    /// keys.
    #[func]
    pub fn clear_water_patch_mesh_cache(&mut self, flat_patch_keys: PackedInt32Array) {
        let mut jobs = self.lock_water_patch_mesh_jobs();
        for (patch_x, patch_z) in Self::patch_keys_from_flat(&flat_patch_keys) {
            jobs.forget_patch(patch_x, patch_z);
        }
    }

    /// Drops the water meshes nobody waits for of the patches in flat `(patch_x, patch_z)` keys,
    /// whose roads changed; a mesh asked for and not yet handed back stays (`RENDER-153`).
    #[func]
    pub fn drop_unrequested_water_patch_meshes(&mut self, flat_patch_keys: PackedInt32Array) {
        let mut jobs = self.lock_water_patch_mesh_jobs();
        for (patch_x, patch_z) in Self::patch_keys_from_flat(&flat_patch_keys) {
            jobs.forget_unrequested(patch_x, patch_z);
        }
    }

    /// Requests async water patch mesh preparation for flat `(patch_x, patch_z, lod_step)` tuples.
    #[func]
    pub fn request_water_patch_meshes(&mut self, flat_requests: PackedInt32Array) -> VarDictionary {
        let requests = Self::water_patch_mesh_requests_from_flat(&flat_requests);
        let raw_count = requests.len();
        let mut stats = VarDictionary::new();
        stats.set("raw_count", i64::try_from(raw_count).unwrap_or(i64::MAX));
        stats.set("accepted_count", 0_i64);
        stats.set("invalid_count", 0_i64);
        stats.set("duplicate_count", 0_i64);
        stats.set("cache_hit_count", 0_i64);
        stats.set("in_flight_count", 0_i64);
        stats.set("build_queued_count", 0_i64);
        stats.set("core_busy", false);
        if requests.is_empty() {
            return stats;
        }
        let mut accepted_count = 0_usize;
        let mut invalid_count = 0_usize;
        let mut duplicate_count = 0_usize;
        let mut cache_hit_count = 0_usize;
        let mut in_flight_count = 0_usize;
        let mut build_queued_count = 0_usize;
        let mut build_inputs = Vec::new();
        {
            // Without a current roadbed no mesh has a key yet: asked again, as with a busy core
            // (a request not taken was never asked again, `RENDER-153`).
            let Some(mut core) = self
                .try_lock_core()
                .filter(|core| core.transit_network.roadbed.is_current())
            else {
                stats.set("core_busy", true);
                return stats;
            };
            // A missed mesh's dropped cells read the sites (`docs/terrain.md` T32 (a)).
            core.prepare_site_queries();
            let mut jobs = self.lock_water_patch_mesh_jobs();
            let mut requested_key_lookup = HashSet::new();
            for (patch_x, patch_z, lod_step) in requests {
                let Some((key, patch)) =
                    Self::water_patch_mesh_key_for_request(&core, patch_x, patch_z, lod_step)
                else {
                    invalid_count += 1;
                    continue;
                };
                if !requested_key_lookup.insert(key) {
                    duplicate_count += 1;
                    continue;
                }
                jobs.forget_requested_patch(patch_x, patch_z);
                jobs.requested.insert(key);
                accepted_count += 1;
                if jobs.cache.contains_key(&key) {
                    jobs.queue_ready(key);
                    cache_hit_count += 1;
                    continue;
                }
                if jobs.in_flight.contains(&key) {
                    in_flight_count += 1;
                    continue;
                }
                jobs.in_flight.insert(key);
                build_inputs.push(Self::water_patch_mesh_build_input(&core, key, patch));
                build_queued_count += 1;
            }
        }

        if !build_inputs.is_empty() {
            let jobs = Arc::clone(&self.water_patch_mesh_jobs);
            self.async_jobs.spawn(move || {
                let entries = SimCore::build_water_patch_mesh_cache_entries(build_inputs);
                let mut job_state = jobs
                    .lock()
                    .expect("water mesh job lock poisoned during result publication");
                job_state.publish(entries);
            });
        }
        stats.set(
            "accepted_count",
            i64::try_from(accepted_count).unwrap_or(i64::MAX),
        );
        stats.set(
            "invalid_count",
            i64::try_from(invalid_count).unwrap_or(i64::MAX),
        );
        stats.set(
            "duplicate_count",
            i64::try_from(duplicate_count).unwrap_or(i64::MAX),
        );
        stats.set(
            "cache_hit_count",
            i64::try_from(cache_hit_count).unwrap_or(i64::MAX),
        );
        stats.set(
            "in_flight_count",
            i64::try_from(in_flight_count).unwrap_or(i64::MAX),
        );
        stats.set(
            "build_queued_count",
            i64::try_from(build_queued_count).unwrap_or(i64::MAX),
        );
        stats
    }

    /// Returns ready cached water patch meshes without requiring Godot to resubmit pending keys.
    #[func]
    pub fn poll_ready_water_patch_meshes(&mut self, max_meshes: i32) -> VarDictionary {
        let completed_entries = self.drain_completed_water_patch_mesh_jobs();
        let completed_count = completed_entries.len();
        let completed_keys = completed_entries
            .iter()
            .map(|entry| entry.key)
            .collect::<Vec<_>>();
        let max_meshes = usize::try_from(max_meshes).unwrap_or(0);
        let mut meshes = VarArray::new();
        let mut stats = VarDictionary::new();
        stats.set("meshes", meshes.to_variant());
        stats.set(
            "completed_count",
            i64::try_from(completed_count).unwrap_or(i64::MAX),
        );
        stats.set("ready_before_count", 0_i64);
        stats.set("emitted_count", 0_i64);
        stats.set("stale_ready_count", 0_i64);
        stats.set("missing_ready_count", 0_i64);
        stats.set("requested_before_count", 0_i64);
        stats.set("requested_after_count", 0_i64);
        if max_meshes == 0 {
            let mut jobs = self.lock_water_patch_mesh_jobs();
            for entry in completed_entries {
                jobs.cache_insert(entry);
            }
            return stats;
        }

        let mut jobs = self.lock_water_patch_mesh_jobs();
        for entry in completed_entries {
            jobs.cache_insert(entry);
        }
        for key in completed_keys {
            if jobs.requested.contains(&key) {
                jobs.queue_ready(key);
            }
        }

        let ready_before_count = jobs.ready.len();
        let requested_before_count = jobs.requested.len();
        let mut emitted_count = 0_usize;
        let mut stale_ready_count = 0_usize;
        let mut missing_ready_count = 0_usize;
        while emitted_count < max_meshes {
            let Some(key) = jobs.ready.pop() else {
                break;
            };
            jobs.ready_lookup.remove(&key);
            if !jobs.requested.contains(&key) {
                stale_ready_count += 1;
                continue;
            }
            let mesh_variant = {
                let Some(mesh) = jobs.cache.get(&key) else {
                    jobs.requested.remove(&key);
                    missing_ready_count += 1;
                    continue;
                };
                Self::water_patch_mesh_dict(mesh).to_variant()
            };
            jobs.requested.remove(&key);
            meshes.push(&mesh_variant);
            emitted_count += 1;
        }
        stats.set("meshes", meshes.to_variant());
        stats.set(
            "ready_before_count",
            i64::try_from(ready_before_count).unwrap_or(i64::MAX),
        );
        stats.set(
            "emitted_count",
            i64::try_from(emitted_count).unwrap_or(i64::MAX),
        );
        stats.set(
            "stale_ready_count",
            i64::try_from(stale_ready_count).unwrap_or(i64::MAX),
        );
        stats.set(
            "missing_ready_count",
            i64::try_from(missing_ready_count).unwrap_or(i64::MAX),
        );
        stats.set(
            "requested_before_count",
            i64::try_from(requested_before_count).unwrap_or(i64::MAX),
        );
        stats.set(
            "requested_after_count",
            i64::try_from(jobs.requested.len()).unwrap_or(i64::MAX),
        );
        stats
    }

    /// Returns debug-only authored water-depth statistics for one render patch.
    #[func]
    pub fn get_water_patch_debug(&self, patch_x: i32, patch_z: i32) -> VarDictionary {
        let Ok(patch_x) = usize::try_from(patch_x) else {
            return VarDictionary::new();
        };
        let Ok(patch_z) = usize::try_from(patch_z) else {
            return VarDictionary::new();
        };
        let Some(core) = self.try_lock_core() else {
            return VarDictionary::new();
        };
        let Some(stats) = core.watermap.patch_depth_stats(patch_x, patch_z) else {
            return VarDictionary::new();
        };
        Self::water_patch_debug_dict(&stats)
    }

    /// Returns debug-only authored baseline-water fill contributors for one render patch.
    #[func]
    pub fn get_water_patch_authored_fill_debug(&self, patch_x: i32, patch_z: i32) -> VarArray {
        let Ok(patch_x) = usize::try_from(patch_x) else {
            return VarArray::new();
        };
        let Ok(patch_z) = usize::try_from(patch_z) else {
            return VarArray::new();
        };
        let Some(core) = self.try_lock_core() else {
            return VarArray::new();
        };
        let contributors = core.authored_water_patch_fill_debug_internal(patch_x, patch_z);
        let mut array = VarArray::new();
        for contributor in contributors {
            let dict = Self::authored_water_patch_fill_debug_dict(&contributor);
            array.push(&dict.to_variant());
        }
        array
    }

    /// Generation of the mist map; it changes whenever a rebuild changed the map, so a caller fetches
    /// [`Self::get_mist_map`] only then.
    #[func]
    pub fn get_mist_map_generation(&self) -> i64 {
        self.snapshot.read().unwrap().mist_map.latest().0 as i64
    }

    /// The mist map for upload: `width`, `height`, `cell_m`, `origin_x`, `origin_z` (centre of
    /// cell 0, 0), `top_level` (the highest water level mist lies on, or -inf for none) and
    /// `data`, per cell the presence in `[0, 1]` and presence x water level. The level is
    /// premultiplied so texture filtering weights it by where mist can lie; divide it back out.
    #[func]
    pub fn get_mist_map(&self) -> VarDictionary {
        let map = self.snapshot.read().unwrap().mist_map.latest().1;
        let mut top_level = f32::NEG_INFINITY;
        let mut data = Vec::with_capacity(map.data.len());
        for cell in map.data.as_chunks::<2>().0 {
            if cell[0] > 0.0 {
                top_level = top_level.max(cell[1]);
            }
            data.extend_from_slice(&[cell[0], cell[0] * cell[1]]);
        }
        let mut result = VarDictionary::new();
        result.set("width", map.width as i64);
        result.set("height", map.height as i64);
        result.set("cell_m", crate::nodes::sim::render::mist::MIST_CELL_M);
        result.set("origin_x", map.origin[0]);
        result.set("origin_z", map.origin[1]);
        result.set("top_level", top_level);
        result.set("data", PackedFloat32Array::from(data.as_slice()));
        result
    }

    /// Terrain revision, water revision and whether depth is stored, for the reflection vote.
    /// O(1), from the published surface: empty before the first publication, and never the core
    /// lock. Returns the shared previous array without a heap allocation when unchanged. The
    /// renderer must discard it when replacing the loaded world.
    #[func]
    pub fn get_water_reflection_sources(&self, previous: PackedInt64Array) -> PackedInt64Array {
        let Some(surface) = self.frame_queries().surface else {
            return PackedInt64Array::new();
        };
        let sources = reflection_sources(&surface);
        if previous.as_slice() == sources {
            previous
        } else {
            PackedInt64Array::from(sources.as_slice())
        }
    }

    /// Height of the visible water surface each ray from `origin` along a unit direction first
    /// comes down onto, or NaN where it meets land first or nothing within `max_distance_m`.
    ///
    /// Empty before the first publication; the renderer retries without caching a miss. Reads the
    /// published surface, never the core lock.
    /// O(rays * `max_distance_m` / 4 m), rays in parallel; O(rays) for a dry world.
    #[func]
    pub fn get_first_water_surfaces(
        &self,
        origin: Vector3,
        directions: PackedVector3Array,
        max_distance_m: f32,
    ) -> PackedFloat32Array {
        let Some(surface) = self.frame_queries().surface else {
            return PackedFloat32Array::new();
        };
        let levels =
            first_water_surfaces_for_rays(&surface, origin, directions.as_slice(), max_distance_m);
        PackedFloat32Array::from(levels.as_slice())
    }

    /// Samples the drawn water level under a camera, including the 5 cm surface lift; NaN on
    /// dry land (and before the first publication). Uses the same bounded wet-neighbour
    /// reconstruction as the reflection vote, on the published surface (`CODE-26`): never the
    /// core lock.
    #[func]
    pub fn get_camera_water_surface_at(&self, pos: Vector2) -> f32 {
        self.frame_queries()
            .surface
            .map_or(f32::NAN, |surface| surface.camera_water_surface_at(pos))
    }

    /// Selects the two planar reflection levels from weighted screen rays, keeping previous
    /// slots and heights through near ties. At most 168 rays; O(rays²), no temporary heap storage.
    #[func]
    pub fn select_water_reflection_planes(
        &self,
        levels: PackedFloat32Array,
        weights: PackedFloat32Array,
        previous: PackedFloat32Array,
    ) -> PackedFloat32Array {
        let chosen = crate::nodes::sim::render::water_reflection::select_planes(
            levels.as_slice(),
            weights.as_slice(),
            previous.as_slice(),
        );
        PackedFloat32Array::from(chosen.as_slice())
    }

    /// Returns the visible water depth along the world-edge perimeter loop.
    #[func]
    pub fn get_water_border_depths(&self) -> PackedFloat32Array {
        PackedFloat32Array::from_iter(
            self.snapshot
                .read()
                .unwrap()
                .water_border_depths
                .iter()
                .copied(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn published(core: &mut SimCore) -> Arc<SurfaceView> {
        core.refresh_frame_queries();
        Arc::clone(core.frame_queries().surface.as_ref().unwrap())
    }

    #[test]
    fn reflection_sources_and_dry_shortcut_follow_water_and_terrain_replacements() {
        let mut core = SimCore::new(crate::simulation::core::config::WorldConfig::new(
            128.0, 128.0, 10.0, 10.0,
        ));
        core.heightmap =
            crate::simulation::terrain::TerrainSystem::with_chunking(8, 8, 10.0, 4, 0.0);
        core.watermap = crate::simulation::water::WaterSystem::with_chunking(8, 8, 10.0, 4);
        let origin = Vector3::new(0.0, 10.0, 0.0);
        let rays = [
            Vector3::DOWN,
            Vector3::UP,
            Vector3::new(0.1, -1.0, 0.0).normalized(),
        ];
        let dry = reflection_sources(&published(&mut core));
        assert_eq!(dry[2], 0);
        for depth in [0.0, 2.0, 0.0] {
            core.watermap
                .replace_baseline_depth_from_dense(&[depth; 64])
                .unwrap();
            let sources = reflection_sources(&published(&mut core));
            assert_ne!(sources[1], dry[1]);
            assert_eq!(sources[2], i64::from(depth != 0.0));
            let expected: Vec<_> = rays
                .iter()
                .map(|&direction| {
                    crate::nodes::sim::render::water_reflection::first_water_surface(
                        &core.watermap,
                        &core.heightmap,
                        origin,
                        direction,
                        128.0,
                    )
                    .to_bits()
                })
                .collect();
            let actual = first_water_surfaces_for_rays(&published(&mut core), origin, &rays, 128.0);
            assert_eq!(
                actual.into_iter().map(f32::to_bits).collect::<Vec<_>>(),
                expected
            );
        }
        core.heightmap.set_height(3, 3, 20.0);
        assert_ne!(reflection_sources(&published(&mut core))[0], dry[0]);
        assert_eq!(reflection_sources(&published(&mut core))[2], 0);
    }

    // A gameplay stroke holds the reflection's terrain source until release (`TERRAIN-67`).
    #[test]
    fn an_open_gameplay_stroke_holds_the_reflection_sources_until_release() {
        use crate::nodes::sim::editing::TerrainBrushMode;

        let mut core = SimCore::new(crate::simulation::core::config::WorldConfig::new(
            640.0, 640.0, 10.0, 10.0,
        ));
        let sources = reflection_sources(&published(&mut core));
        let (at, zero) = (Vector2::ZERO, Vector3::ZERO);
        core.begin_game_terrain_stroke(TerrainBrushMode::Raise, at, 40.0, 1.0, zero, zero);
        assert_eq!(core.game_terrain_stroke_step(at, 0.5), 0);
        assert_eq!(reflection_sources(&published(&mut core)), sources);
        assert!(core.finish_game_terrain_stroke());
        assert_ne!(reflection_sources(&published(&mut core))[0], sources[0]);
    }
}
