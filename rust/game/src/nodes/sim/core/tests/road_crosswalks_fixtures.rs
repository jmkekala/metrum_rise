// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `road_crosswalks` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::tests::test_core;
use godot::prelude::Vector3;

// A T junction: a through road from (-100, 0) to (100, 0) and a side road from its middle to
// (0, 100). Returns the core, the T node, the side road's edge and the west arm's edge.
pub(super) fn t_junction() -> (SimCore, u32, usize, usize) {
    t_junction_with_side(test_core(), 1, 1)
}

// [`t_junction`] on `core`, its side road drawn with `fwd` + `bkw` lanes.
pub(super) fn t_junction_with_side(
    core: SimCore,
    fwd: u8,
    bkw: u8,
) -> (SimCore, u32, usize, usize) {
    t_junction_at(core, Vector3::ZERO, fwd, bkw)
}

// [`t_junction_with_side`] with every point moved by `at`.
pub(super) fn t_junction_at(
    mut core: SimCore,
    at: Vector3,
    fwd: u8,
    bkw: u8,
) -> (SimCore, u32, usize, usize) {
    core.treasury.balance = 1.0e7;
    for (points, lanes) in [
        (
            vec![
                at + Vector3::new(-100.0, 0.0, 0.0),
                at + Vector3::new(100.0, 0.0, 0.0),
            ],
            (1, 1),
        ),
        (
            vec![at, at + Vector3::new(0.0, 0.0, 100.0)],
            (i32::from(fwd), i32::from(bkw)),
        ),
    ] {
        assert!(core.add_road_internal(points, lanes.0, lanes.1).committed);
    }
    core.precompute_road_mesh_data();
    let node = (0..core.region_graph.node_count() as u32)
        .find(|&node| live_arms(&core, node).len() == 3)
        .expect("T junction");
    let side = arm_towards(&core, node, at + Vector3::new(0.0, 0.0, 100.0));
    let west = arm_towards(&core, node, at + Vector3::new(-100.0, 0.0, 0.0));
    (core, node, side, west)
}

pub(super) fn live_arms(core: &SimCore, node: u32) -> Vec<usize> {
    let graph = &core.region_graph;
    if graph.get_valid_node(node) != node || node as usize >= graph.node_adjacency_count() {
        return Vec::new();
    }
    graph
        .node_adjacency(node)
        .iter()
        .copied()
        .filter(|&edge| !graph.edge(edge).deleted)
        .collect()
}

// The arm of `node` whose far end lies nearest `towards`.
pub(super) fn arm_towards(core: &SimCore, node: u32, towards: Vector3) -> usize {
    let graph = &core.region_graph;
    let far = |edge: usize| {
        let edge = graph.edge(edge);
        let points = &edge.geometry;
        let point = if graph.get_valid_node(edge.start_node) == node {
            points[points.len() - 1]
        } else {
            points[0]
        };
        point.distance_to(towards)
    };
    live_arms(core, node)
        .into_iter()
        .min_by(|&a, &b| far(a).total_cmp(&far(b)))
        .unwrap()
}

// Everything a crossing decides, independent of lane ids (an incremental lane rebuild renumbers
// them): the road payload (paint, signs, lights, pavement), every edge's clips and profile, and
// each live lane with its crossing and its successors' first points.
pub(super) fn products(core: &mut SimCore) -> String {
    core.precompute_road_mesh_data();
    assert!(core.transit_network.roadbed.failed_nodes().is_empty());
    let mesh = core
        .transit_network
        .try_generate_mesh_data(&core.region_graph, &core.heightmap)
        .expect("current roadbed");
    let mut out = format!(
        "{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n",
        mesh.road_crossings,
        mesh.road_signs,
        mesh.street_lights,
        mesh.marking_vertices,
        mesh.road_vertices,
        mesh.sidewalk_vertices
    );
    for edge in core.region_graph.edges().iter().filter(|edge| !edge.deleted) {
        out += &format!(
            "{} {} {:?}\n",
            edge.start_clip.to_bits(),
            edge.end_clip.to_bits(),
            edge.physical_geometry
        );
    }
    let lanes = &core.transit_network.lane_system;
    let mut live: Vec<String> = lanes
        .edge_lanes
        .values()
        .chain(lanes.node_lanes.values())
        .flatten()
        .map(|&id| {
            let lane = &lanes.lanes[id];
            let mut next: Vec<String> = lane
                .next_lanes
                .iter()
                .map(|&next| format!("{:?}", lanes.lanes[next].geometry.first()))
                .collect();
            next.sort();
            format!(
                "{} {:?} {:?} {:?} {:?}",
                lane.edge_id,
                lane.lane_type,
                lane.geometry,
                lanes.crosswalk(id),
                next
            )
        })
        .collect();
    live.sort();
    out + &live.join("\n")
}

// The published road chunks: every emitted field, less `current_owner`, the emitter's cursor,
// which a chunk keeps from its last write.
pub(super) fn published_chunks(core: &SimCore) -> String {
    let text = format!("{:?}", core.cached_road_mesh_chunks);
    let mut kept = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(at) = rest.find("current_owner: ") {
        kept.push_str(&rest[..at]);
        rest = &rest[at..];
        rest = &rest[rest.find(", crosswalks: ").expect("field order")..];
    }
    kept + rest
}

// The chunks a full emission of every piece draws, as [`published_chunks`] prints them.
pub(super) fn fully_emitted_chunks(core: &mut SimCore) -> String {
    core.mark_network_render_dirty();
    core.precompute_road_mesh_data();
    published_chunks(core)
}
