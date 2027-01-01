// SPDX-License-Identifier: GPL-3.0-or-later

//! The terrain's and the water's patch payloads and the water's meshes, built on the background
//! pool for `SimulationNode`.

mod node_jobs;
mod patch_payloads;
mod payload_jobs;
mod water_meshes;

pub(crate) use patch_payloads::PatchPayloads;
pub(in crate::nodes::simulation_node) use patch_payloads::{TerrainPatchPayload, WaterPatchPayload};
pub(crate) use water_meshes::{MeshCause, ReadyMesh, WaterMeshes};

#[cfg(test)]
pub(in crate::nodes::simulation_node) use patch_payloads::{
    CorePayload, PayloadDeferral, WaterGeneration, build_sources,
};
#[cfg(test)]
pub(in crate::nodes::simulation_node) use payload_jobs::{PatchAt, PayloadRequest};
#[cfg(test)]
pub(in crate::nodes::simulation_node) use water_meshes::{current_mesh_key, read_mesh_sources};
