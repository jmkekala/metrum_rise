// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `road_junction_spacing` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use godot::prelude::Vector3;
use std::hash::{Hash, Hasher};

// Every live node and edge record, bit for bit: positions, aliases, ends, both polylines, clips.
pub(super) fn graph_hash(core: &SimCore) -> u64 {
    use std::hash::{Hash, Hasher};
    let graph = &core.region_graph;
    let mut hasher = std::hash::DefaultHasher::new();
    let bits = |point: &Vector3| point.to_array().map(f32::to_bits);
    for id in 0..graph.node_count() as u32 {
        (graph.get_valid_node(id), bits(&graph.node(id).pos)).hash(&mut hasher);
    }
    for edge in graph.edges().iter().filter(|edge| !edge.deleted) {
        (edge.start_node, edge.end_node).hash(&mut hasher);
        edge.geometry
            .iter()
            .map(bits)
            .for_each(|point| point.hash(&mut hasher));
        edge.physical_geometry
            .iter()
            .map(bits)
            .for_each(|point| point.hash(&mut hasher));
        [edge.start_clip, edge.end_clip]
            .map(f32::to_bits)
            .hash(&mut hasher);
    }
    hasher.finish()
}
