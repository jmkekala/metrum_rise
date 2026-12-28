// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `road_roundabouts` that other test modules use too.

use crate::nodes::sim::core::SimCore;

// Every live road's record the edit may change, in ids, for bitwise comparison.
pub(super) fn graph_state(core: &SimCore) -> String {
    let graph = &core.region_graph;
    let mut out = String::new();
    for (id, node) in graph.nodes().iter().enumerate() {
        let id = id as u32;
        let mut overrides: Vec<_> = node.crosswalk_overrides.iter().collect();
        overrides.sort();
        // Undo restores adjacency ascending, as a load builds it.
        let mut arms = graph.node_adjacency(id).to_vec();
        arms.sort_unstable();
        out += &format!(
            "{id} {:?} {:?} {:?} {overrides:?} {arms:?}\n",
            node.pos, node.node_type, node.turning_circle
        );
    }
    for (id, edge) in graph.edges().iter().enumerate() {
        out += &format!(
            "{id} {} {} {} {} {} {:?} {:?}\n",
            edge.deleted,
            edge.start_node,
            edge.end_node,
            edge.start_clip.to_bits(),
            edge.end_clip.to_bits(),
            edge.geometry,
            edge.physical_geometry
        );
    }
    out
}
