// SPDX-License-Identifier: GPL-3.0-or-later

//! The world reset of every render job.

use super::super::*;

impl SimulationNode {
    pub(in crate::nodes::simulation_node) fn clear_runtime_render_async_jobs(&mut self) {
        self.building_lods.invalidate_world();
        self.patch_payloads.clear();
        self.land_cover_jobs.lock().unwrap().clear();
        self.floor_readings.lock().unwrap().clear();
        self.backdrop.reset_world();
        self.water_meshes.lock().world_gone();
    }
}
