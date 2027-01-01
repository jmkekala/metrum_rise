// SPDX-License-Identifier: GPL-3.0-or-later

//! The terrain's and the water's patch payloads and the water's meshes, built on the background
//! pool for `SimulationNode`.

mod node_jobs;
mod patch_payloads;
mod payload_jobs;
mod state;

pub(crate) use patch_payloads::PatchPayloads;
pub(in crate::nodes::simulation_node) use patch_payloads::{TerrainPatchPayload, WaterPatchPayload};
pub(in crate::nodes::simulation_node) use state::WaterPatchMeshAsyncState;

#[cfg(test)]
pub(in crate::nodes::simulation_node) use patch_payloads::{
    CorePayload, PayloadDeferral, build_sources,
};
#[cfg(test)]
pub(in crate::nodes::simulation_node) use payload_jobs::PayloadRequest;
