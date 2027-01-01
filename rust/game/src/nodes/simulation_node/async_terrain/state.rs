// SPDX-License-Identifier: GPL-3.0-or-later

//! The water meshes' jobs.

use super::super::*;

/// Async water mesh preparation state shared with Rayon jobs.
pub(crate) struct WaterPatchMeshAsyncState {
    /// Cache keys that are already being built by Rayon workers.
    pub(crate) in_flight: HashSet<WaterPatchMeshCacheKey>,
    /// Latest mesh variants requested by Godot but not yet emitted back.
    pub(crate) requested: HashSet<WaterPatchMeshCacheKey>,
    /// Ready mesh variants that Godot can poll without resubmitting request keys.
    pub(crate) ready: Vec<WaterPatchMeshCacheKey>,
    /// Deduplication set for `ready`.
    pub(crate) ready_lookup: HashSet<WaterPatchMeshCacheKey>,
    /// Completed meshes waiting to be inserted into the render cache.
    pub(crate) completed: Vec<CachedWaterPatchMesh>,
    /// Derived meshes owned entirely by the renderer job pipeline.
    pub(crate) cache: HashMap<WaterPatchMeshCacheKey, CachedWaterPatchMesh>,
    /// `cache`'s keys by patch (`TERRAIN-41` B1): a patch's meshes leave the cache without a
    /// walk of it, `O(meshes of the patch)`.
    by_patch: HashMap<(usize, usize), Vec<WaterPatchMeshCacheKey>>,
}

impl WaterPatchMeshAsyncState {
    pub(in crate::nodes::simulation_node) fn new() -> Self {
        Self {
            in_flight: HashSet::new(),
            requested: HashSet::new(),
            ready: Vec::new(),
            ready_lookup: HashSet::new(),
            completed: Vec::new(),
            cache: HashMap::new(),
            by_patch: HashMap::new(),
        }
    }

    /// Caches a finished mesh, indexed by its patch. `O(1)` amortised.
    pub(in crate::nodes::simulation_node) fn cache_insert(&mut self, entry: CachedWaterPatchMesh) {
        let key = entry.key;
        if self.cache.insert(key, entry).is_none() {
            self.by_patch
                .entry((key.patch_x, key.patch_z))
                .or_default()
                .push(key);
        }
    }

    /// A mesh job's finished meshes, published under the lock: each only while its key is still
    /// in flight. A key a [`Self::forget_patch`] (a released patch) or a [`Self::clear`] took out
    /// of flight while its job ran is dropped: it used to enter the cache at the next poll and stay
    /// there, a mesh of a patch no longer built (`TERRAIN-63`). A key asked again meanwhile is in
    /// flight again and is answered by whichever job publishes first. `O(entries)`.
    pub(in crate::nodes::simulation_node) fn publish(&mut self, entries: Vec<CachedWaterPatchMesh>) {
        for entry in entries {
            if self.in_flight.remove(&entry.key) {
                self.completed.push(entry);
            }
        }
    }

    pub(in crate::nodes::simulation_node) fn forget_requested_patch(
        &mut self,
        patch_x: usize,
        patch_z: usize,
    ) {
        self.requested
            .retain(|key| key.patch_x != patch_x || key.patch_z != patch_z);
        self.ready_lookup
            .retain(|key| key.patch_x != patch_x || key.patch_z != patch_z);
        self.ready
            .retain(|key| key.patch_x != patch_x || key.patch_z != patch_z);
    }

    pub(in crate::nodes::simulation_node) fn queue_ready(&mut self, key: WaterPatchMeshCacheKey) {
        if self.ready_lookup.insert(key) {
            self.ready.push(key);
        }
    }

    pub(in crate::nodes::simulation_node) fn clear(&mut self) {
        self.in_flight.clear();
        self.requested.clear();
        self.ready.clear();
        self.ready_lookup.clear();
        self.completed.clear();
        self.cache.clear();
        self.by_patch.clear();
    }

    /// Drops the patch's meshes nobody waits for (its water or its roads changed, so most hold a
    /// depth or cover that is gone). A mesh asked for and not yet handed back stays, in flight or
    /// ready: the renderer may have asked for the changed patch's new mesh before this call, and it
    /// never asks twice for what it waits for (`RENDER-153`). An asked mesh of the old state is
    /// dropped by the patch's next request, or by the renderer's own check. `O(work in flight)`.
    pub(in crate::nodes::simulation_node) fn forget_unrequested(
        &mut self,
        patch_x: usize,
        patch_z: usize,
    ) {
        let Self { requested, in_flight, completed, cache, by_patch, .. } = self;
        let stays = |key: &WaterPatchMeshCacheKey| {
            key.patch_x != patch_x || key.patch_z != patch_z || requested.contains(key)
        };
        in_flight.retain(stays);
        completed.retain(|entry| stays(&entry.key));
        if let Some(keys) = by_patch.get_mut(&(patch_x, patch_z)) {
            keys.retain(|key| {
                let stays = requested.contains(key);
                if !stays {
                    cache.remove(key);
                }
                stays
            });
            if keys.is_empty() {
                by_patch.remove(&(patch_x, patch_z));
            }
        }
    }

    /// Drops everything of a released patch: its cached meshes and its requests.
    pub(in crate::nodes::simulation_node) fn forget_patch(
        &mut self,
        patch_x: usize,
        patch_z: usize,
    ) {
        self.in_flight
            .retain(|key| key.patch_x != patch_x || key.patch_z != patch_z);
        self.requested
            .retain(|key| key.patch_x != patch_x || key.patch_z != patch_z);
        self.ready_lookup
            .retain(|key| key.patch_x != patch_x || key.patch_z != patch_z);
        self.ready
            .retain(|key| key.patch_x != patch_x || key.patch_z != patch_z);
        self.completed
            .retain(|entry| entry.key.patch_x != patch_x || entry.key.patch_z != patch_z);
        // The cache by its index; the sets above hold work in flight only.
        for key in self.by_patch.remove(&(patch_x, patch_z)).unwrap_or_default() {
            self.cache.remove(&key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // `TERRAIN-41` B1: a released patch's meshes leave the cache by its index; the other
    // patches' stay.
    #[test]
    fn forgetting_a_patch_drops_exactly_its_cached_meshes() {
        let mesh = |patch_x: usize, lod_step: usize| CachedWaterPatchMesh {
            key: WaterPatchMeshCacheKey {
                patch_x,
                patch_z: 3,
                lod_step,
                cover_generation: 1,
                depth_signature: 2,
            },
            vertices: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            indices: Vec::new(),
            world_size_x: 512.0,
            world_size_z: 512.0,
            stats: Default::default(),
        };
        let mut jobs = WaterPatchMeshAsyncState::new();
        for (patch_x, lod_step) in [(1, 1), (1, 2), (2, 1), (1, 2)] {
            jobs.cache_insert(mesh(patch_x, lod_step));
        }
        assert_eq!(jobs.cache.len(), 3);
        jobs.forget_patch(1, 3);
        assert_eq!(jobs.cache.keys().map(|key| key.patch_x).collect::<Vec<_>>(), vec![2]);
        jobs.forget_patch(1, 3);
        jobs.cache_insert(mesh(1, 4));
        jobs.forget_patch(2, 3);
        assert_eq!(jobs.cache.keys().map(|key| key.patch_x).collect::<Vec<_>>(), vec![1]);
    }

    // `TERRAIN-63` risk 2: a patch released (`forget_patch`) while its mesh job runs leaves no cache
    // entry behind when the job publishes, and a new request for the same mesh in the meantime is
    // answered once.
    #[test]
    fn a_patch_forgotten_while_its_mesh_job_runs_keeps_no_cache_entry() {
        let key = WaterPatchMeshCacheKey {
            patch_x: 4,
            patch_z: 3,
            lod_step: 8,
            cover_generation: 1,
            depth_signature: 2,
        };
        let mesh = || CachedWaterPatchMesh {
            key,
            vertices: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            indices: Vec::new(),
            world_size_x: 512.0,
            world_size_z: 512.0,
            stats: Default::default(),
        };
        // The poll's part: completed meshes into the cache.
        let poll = |jobs: &mut WaterPatchMeshAsyncState| {
            for entry in std::mem::take(&mut jobs.completed) {
                jobs.cache_insert(entry);
            }
        };
        let mut jobs = WaterPatchMeshAsyncState::new();
        // Requested, its job running; the patch is released; the job publishes.
        jobs.requested.insert(key);
        jobs.in_flight.insert(key);
        jobs.forget_patch(4, 3);
        jobs.publish(vec![mesh()]);
        poll(&mut jobs);
        assert!(jobs.cache.is_empty(), "a released patch's mesh must not enter the cache");
        // Forgotten, then asked again while the first job runs: the first job's mesh answers it
        // and the second's is dropped.
        jobs.requested.insert(key);
        jobs.in_flight.insert(key);
        jobs.forget_patch(4, 3);
        jobs.requested.insert(key);
        jobs.in_flight.insert(key);
        jobs.publish(vec![mesh()]);
        jobs.publish(vec![mesh()]);
        assert_eq!(jobs.completed.len(), 1);
        poll(&mut jobs);
        assert_eq!(jobs.cache.len(), 1);
        assert!(jobs.in_flight.is_empty());
    }

    // `RENDER-153`: the renderer asks for a changed patch's new mesh, and the change's late
    // acknowledgement drops the patch's old meshes only: the asked one is answered.
    #[test]
    fn a_late_acknowledgement_keeps_the_mesh_the_renderer_waits_for() {
        let mesh = |depth_signature: u64| CachedWaterPatchMesh {
            key: WaterPatchMeshCacheKey {
                patch_x: 4,
                patch_z: 3,
                lod_step: 8,
                cover_generation: 1,
                depth_signature,
            },
            vertices: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            indices: Vec::new(),
            world_size_x: 512.0,
            world_size_z: 512.0,
            stats: Default::default(),
        };
        let (old, superseded, new) = (mesh(1).key, mesh(2).key, mesh(3).key);
        let mut jobs = WaterPatchMeshAsyncState::new();
        jobs.cache_insert(mesh(1));
        jobs.in_flight.extend([superseded, new]);
        jobs.requested.insert(new);
        jobs.forget_unrequested(4, 3);
        assert!(!jobs.cache.contains_key(&old), "the old depth's mesh goes");
        jobs.publish(vec![mesh(2), mesh(3)]);
        assert_eq!(jobs.completed.iter().map(|entry| entry.key).collect::<Vec<_>>(), vec![new]);
        // Finished, or cached and ready, it stays too; handed back, it goes with the next change.
        jobs.forget_unrequested(4, 3);
        let done = std::mem::take(&mut jobs.completed);
        assert_eq!(done.len(), 1);
        done.into_iter().for_each(|entry| jobs.cache_insert(entry));
        jobs.forget_unrequested(4, 3);
        assert!(jobs.cache.contains_key(&new) && jobs.requested.contains(&new));
        jobs.requested.clear();
        jobs.forget_unrequested(4, 3);
        assert!(jobs.cache.is_empty() && jobs.by_patch.is_empty());
    }
}
