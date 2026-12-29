// SPDX-License-Identifier: GPL-3.0-or-later

//! The painted lines and zebras near a point, for what the driven vehicle's tyres sound like
//! (`docs/sound.md`, "The driven vehicle"). It only reads the simulation.

use super::*;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::lanes::CrosswalkMarking;
use crate::simulation::network::render::road::lane_line_offsets;
use crate::simulation::network::roadbed::{CROSSWALK_DEPTH_M, RoadbedSystem};
use crate::simulation::network::types::TransitType;

#[godot_api(secondary)]
impl SimulationNode {
    /// The road paint within `radius_m` of `at`, or `false` while the simulation thread holds the
    /// core: `lines` and `zebras`, two points for each piece of a line between lanes and for each
    /// zebra from kerb to kerb, and `zebra_m`, how wide a zebra's strip is.
    /// `O(road sections near it)`, for each few metres driven.
    #[func]
    pub fn get_road_paint(&self, at: Vector2, radius_m: f32) -> Variant {
        let Some(core) = self.try_lock_core() else {
            return false.to_variant();
        };
        let (graph, roadbed) = (&core.region_graph, &core.transit_network.roadbed);
        let (lines, zebras) = road_paint(graph, roadbed, at, radius_m);
        vdict! {
            "lines": PackedVector2Array::from(lines),
            "zebras": PackedVector2Array::from(zebras),
            "zebra_m": CROSSWALK_DEPTH_M as f32,
        }
        .to_variant()
    }
}

fn road_paint(
    graph: &RegionGraph,
    roadbed: &RoadbedSystem,
    at: Vector2,
    radius_m: f32,
) -> (Vec<Vector2>, Vec<Vector2>) {
    let (centre, reach) = (Vector3::new(at.x, 0.0, at.y), Vector3::new(radius_m, 0.0, radius_m));
    let (mut lines, mut zebras, mut nodes) = (Vec::new(), Vec::new(), Vec::new());
    let is_near = |a: Vector2, b: Vector2| {
        let way = b - a;
        let share = ((at - a).dot(way) / way.length_squared().max(1e-6)).clamp(0.0, 1.0);
        at.distance_to(a + way * share) <= radius_m
    };
    graph.visit_edges_near_aabb(centre - reach, centre + reach, |id| {
        let edge = graph.edge(id);
        if edge.deleted || edge.primary_type != TransitType::Road {
            return;
        }
        nodes.extend([edge.start_node, edge.end_node].map(|node| graph.get_valid_node(node)));
        let sections = roadbed.sections(id).unwrap_or_default();
        for offset in lane_line_offsets(edge) {
            let point = |k: usize| {
                let (at, side) = (sections[k].center_xz, sections[k].lateral_xz);
                Vector2::new(at.x as f32 + side.x as f32 * offset, at.y as f32 + side.y as f32 * offset)
            };
            for k in 1..sections.len() {
                let (a, b) = (point(k - 1), point(k));
                if is_near(a, b) {
                    lines.extend([a, b]);
                }
            }
        }
    });
    nodes.sort_unstable();
    nodes.dedup();
    for node in nodes {
        roadbed.for_each_crossing(graph, node, |arm, kerbs| {
            let marking = CrosswalkMarking::of_arm(arm, kerbs);
            let ends = [marking.start, marking.end].map(|p| Vector2::new(p.x, p.z));
            if is_near(ends[0], ends[1]) {
                zebras.extend(ends);
            }
        });
    }
    (lines, zebras)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::network::graph::Edge;
    use crate::simulation::network::types::NodeType;

    // A main street has a line between its two lanes, a residential one none, and a divided road
    // none across its median.
    #[test]
    fn lines_lie_between_the_lanes_of_a_marked_street() {
        let mut graph = RegionGraph::new();
        let line = vec![Vector3::ZERO, Vector3::new(80.0, 0.0, 0.0)];
        let nodes = [line[0], line[1]].map(|pos| graph.add_node(pos, NodeType::Junction));
        let id = graph.add_edge(Edge {
            start_node: nodes[0],
            end_node: nodes[1],
            physical_length: 80.0,
            geometry: line.clone(),
            physical_geometry: line,
            ..Default::default()
        });
        let edge = graph.edge_mut(id);
        (edge.fwd_lanes, edge.bkw_lanes, edge.speed_limit) = (1, 1, 50.0 / 3.6);
        assert_eq!(lane_line_offsets(edge), [0.0]);
        (edge.fwd_lanes, edge.bkw_lanes) = (2, 1);
        assert_eq!(lane_line_offsets(edge).len(), 2);
        (edge.fwd_lanes, edge.bkw_lanes, edge.speed_limit) = (1, 1, 40.0 / 3.6);
        assert!(lane_line_offsets(edge).is_empty());
    }
}
