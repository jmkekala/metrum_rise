// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `road_tunnels` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::tests::test_core;
use crate::simulation::network::TransitNetwork;
use crate::simulation::terrain::TerrainSystem;
use godot::prelude::Vector3;

// A 256 m world, flat at height 0, with no roads.
pub(super) fn flat_core() -> SimCore {
    let mut core = test_core();
    core.treasury.balance = 1.0e9;
    core.benchmark_mode = false;
    core.heightmap = TerrainSystem::with_chunking(257, 257, 1.0, 129, 0.0);
    core.transit_network = TransitNetwork::new_with_surface_chunk_span(64.0);
    core.precompute_road_mesh_data();
    core
}

// A 256 m world with a cone-shaped hill centred on the origin: flat at 0 beyond `foot_m`, rising
// at 1:2 to `0.5 * foot_m` at the top.
pub(super) fn hill_core(foot_m: f32) -> SimCore {
    cone_hill_core(foot_m, 0.5)
}

// `hill_core` with the hill rising at `slope`.
pub(super) fn cone_hill_core(foot_m: f32, slope: f32) -> SimCore {
    let mut core = flat_core();
    for z in 0..257 {
        for x in 0..257 {
            let r = (x as f32 - 128.0).hypot(z as f32 - 128.0);
            let height = (slope * (foot_m - r)).max(0.0);
            core.heightmap
                .set_height(x, z, height);
        }
    }
    core.precompute_road_mesh_data();
    core
}

// The straight stroke through the hill, both ends on the ground beyond its foot.
pub(super) const THROUGH_HILL: [Vector3; 2] = [
    Vector3::new(-100.0, 0.0, 0.0),
    Vector3::new(100.0, 0.0, 0.0),
];

// The natural height of `cone_hill_core(foot_m, slope)` at an XZ point.
pub(super) fn cone_hill(foot_m: f32, slope: f32, x: f32, z: f32) -> f32 {
    (slope * (foot_m - x.hypot(z))).max(0.0)
}
