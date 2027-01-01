// SPDX-License-Identifier: GPL-3.0-or-later

//! `SimulationNode` helpers for the water mesh jobs, and the world reset of every render job.

use super::super::*;
use super::state::*;

impl SimulationNode {
    pub(in crate::nodes::simulation_node) fn lock_water_patch_mesh_jobs(
        &self,
    ) -> std::sync::MutexGuard<'_, WaterPatchMeshAsyncState> {
        self.water_patch_mesh_jobs
            .lock()
            .expect("water mesh job lock poisoned")
    }

    pub(in crate::nodes::simulation_node) fn clear_runtime_render_async_jobs(&mut self) {
        self.building_lods.invalidate_world();
        self.patch_payloads.clear();
        self.land_cover_jobs.lock().unwrap().clear();
        self.floor_readings.lock().unwrap().clear();
        self.backdrop.reset_world();
        self.lock_water_patch_mesh_jobs().clear();
    }

    pub(in crate::nodes::simulation_node) fn drain_completed_water_patch_mesh_jobs(
        &self,
    ) -> Vec<CachedWaterPatchMesh> {
        let mut jobs = self.lock_water_patch_mesh_jobs();
        std::mem::take(&mut jobs.completed)
    }

    pub(in crate::nodes::simulation_node) fn water_patch_mesh_requests_from_flat(
        flat_requests: &PackedInt32Array,
    ) -> Vec<(usize, usize, usize)> {
        let request_values = flat_requests.as_slice();
        if request_values.len() < 3 {
            return Vec::new();
        }
        let mut requests = Vec::new();
        for chunk in request_values.as_chunks::<3>().0 {
            let Ok(patch_x) = usize::try_from(chunk[0]) else {
                continue;
            };
            let Ok(patch_z) = usize::try_from(chunk[1]) else {
                continue;
            };
            let lod_step = usize::try_from(chunk[2]).unwrap_or(1).max(1);
            requests.push((patch_x, patch_z, lod_step));
        }
        requests
    }

    // The patches in flat (x, z) pairs; a pair outside the unsigned range is left out.
    pub(in crate::nodes::simulation_node) fn patch_keys_from_flat(
        flat: &PackedInt32Array,
    ) -> Vec<(usize, usize)> {
        flat.as_slice()
            .as_chunks::<2>()
            .0
            .iter()
            .filter_map(|&[x, z]| Some((usize::try_from(x).ok()?, usize::try_from(z).ok()?)))
            .collect()
    }

    // The cache key of a water patch's mesh at `lod_step`, with the patch it is built from:
    // the patch's depth and its terrain payload generation, which every road or site change
    // that could drop one of its cells bumps (`docs/terrain.md` T32 (a)). None until the
    // roadbed is current.
    pub(in crate::nodes::simulation_node) fn water_patch_mesh_key_for_request(
        core: &SimCore,
        patch_x: usize,
        patch_z: usize,
        lod_step: usize,
    ) -> Option<(WaterPatchMeshCacheKey, WaterPatchSnapshot)> {
        if !core.transit_network.roadbed.is_current() {
            return None;
        }
        let patch = core.watermap.visible_patch_snapshot(patch_x, patch_z)?;
        let key = WaterPatchMeshCacheKey {
            patch_x,
            patch_z,
            lod_step,
            cover_generation: core.terrain_payload_generation_for_patch(patch_x, patch_z),
            depth_signature: water_patch_depth_signature(&patch),
        };
        Some((key, patch))
    }

    // The input of a mesh the cache misses: the cells the roads and sites drop, decided under
    // the lock, so the builder off it reads no core. A dry patch drops none. The site index
    // must be ready.
    pub(in crate::nodes::simulation_node) fn water_patch_mesh_build_input(
        core: &SimCore,
        key: WaterPatchMeshCacheKey,
        patch: WaterPatchSnapshot,
    ) -> WaterPatchMeshBuildInput {
        let dropped = if patch.depth_nonzero_count == 0 {
            Vec::new()
        } else {
            core.water_cells_under_roads_and_pads(&patch, key.lod_step)
        };
        WaterPatchMeshBuildInput {
            key,
            patch,
            dropped,
        }
    }
}
