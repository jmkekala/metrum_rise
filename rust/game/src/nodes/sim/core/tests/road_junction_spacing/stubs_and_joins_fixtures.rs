// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `stubs_and_joins` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::tests::road_junction_spacing::degree;
use godot::prelude::Vector2;

// The canonical node standing within half a metre of `point` with a road.
pub(super) fn node_near(core: &SimCore, point: Vector2) -> u32 {
    let graph = &core.region_graph;
    (0..graph.node_count() as u32)
        .find(|&node| {
            let pos = graph.node(node).pos;
            graph.get_valid_node(node) == node
                && degree(core, node) > 0
                && Vector2::new(pos.x, pos.z).distance_to(point) < 0.5
        })
        .expect("a node there")
}

// Canonical nodes without a live road.
pub(super) fn edgeless_nodes(core: &SimCore) -> usize {
    let graph = &core.region_graph;
    (0..graph.node_count() as u32)
        .filter(|&node| graph.get_valid_node(node) == node && degree(core, node) == 0)
        .count()
}
