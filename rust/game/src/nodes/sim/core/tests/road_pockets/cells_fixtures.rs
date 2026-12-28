// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `cells` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::tests::test_core;
use crate::nodes::sim::core::tests::road_crosswalks_fixtures::live_arms;
use godot::prelude::Vector3;

// A four-way crossing at the origin of two 400 m roads of `lanes` + `lanes` lanes: one west to
// east, one north to south turned `skew_deg` off square (the user's dump crosses at about
// 90.45 degrees, so its two roads take independent grid bases). Returns the core and the node.
pub(super) fn four_way(lanes: i32, skew_deg: f64) -> (SimCore, u32) {
    let mut core = test_core();
    core.treasury.balance = 1.0e7;
    let (sin, cos) = skew_deg.to_radians().sin_cos();
    let north = Vector3::new((-200.0 * sin) as f32, 0.0, (-200.0 * cos) as f32);
    for points in [
        vec![
            Vector3::new(-200.0, 0.0, 0.0),
            Vector3::new(200.0, 0.0, 0.0),
        ],
        vec![north, -north],
    ] {
        assert!(core.add_road_internal(points, lanes, lanes).committed);
    }
    core.precompute_road_mesh_data();
    let node = (0..core.region_graph.node_count() as u32)
        .find(|&node| live_arms(&core, node).len() == 4)
        .expect("the crossing");
    (core, node)
}
