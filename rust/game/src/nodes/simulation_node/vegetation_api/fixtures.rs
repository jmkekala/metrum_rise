// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `vegetation_api::tests` that other test modules use too.

use crate::nodes::sim::core::{RoadCommitRequest, SimCore};
use crate::simulation::buildings::allocator::yard::YardEvent;
use crate::simulation::vegetation::VegetationConfig;
use godot::prelude::*;
use std::time::Instant;

pub(super) fn core() -> SimCore {
    crate::nodes::simulation_node::fixtures::vegetation_test_core(VegetationConfig::default())
}

// Only a graph edge and its compiled surface: no zoning, lane rebuild or spawning.
pub(super) fn vegetation_test_path(core: &mut SimCore, from: Vector2, to: Vector2, lanes: u8) {
    use crate::simulation::network::graph::Edge;
    use crate::simulation::network::types::{EdgeClass, NodeType, TransitType};
    let y = core.heightmap.sample_height_world(0.0, 0.0);
    let points = [Vector3::new(from.x, y, from.y), Vector3::new(to.x, y, to.y)];
    let start = core.region_graph.add_node(points[0], NodeType::Junction);
    let end = core.region_graph.add_node(points[1], NodeType::Junction);
    let edge = core.region_graph.add_edge(Edge {
        start_node: start,
        end_node: end,
        primary_type: if lanes == 0 {
            TransitType::Foot
        } else {
            TransitType::Road
        },
        allowed_types: crate::simulation::network::types::TransitFlags::FOOT,
        class: EdgeClass::Standard,
        width: if lanes == 0 {
            2.0
        } else {
            f32::from(lanes * 2) * crate::config::LANE_WIDTH
        },
        fwd_lanes: lanes,
        bkw_lanes: lanes,
        physical_length: points[0].distance_to(points[1]),
        physical_geometry: points.to_vec(),
        geometry: points.to_vec(),
        ..Default::default()
    });
    core.region_graph.rebuild_all_indices();
    core.transit_network.roadbed.mark_edge_dirty(edge);
}

pub(super) fn commit_vegetation_test_road(core: &mut SimCore, points: [Vector3; 2]) {
    core.precompute_road_mesh_data();
    let outcome = core.commit_road(
        RoadCommitRequest {
            points: points.to_vec(),
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview: None,
        },
        Instant::now(),
        Default::default(),
    );
    assert!(outcome.committed, "{}", outcome.rejection);
}

// A yard event lining the square lot from `min` to `max` on all four sides.
pub(super) fn square_yard(key: (u64, u32), min: Vector2, max: Vector2) -> YardEvent {
    use crate::simulation::buildings::allocator::yard::YardHedgeRowWorld;
    let corners = [
        min,
        Vector2::new(max.x, min.y),
        max,
        Vector2::new(min.x, max.y),
    ];
    YardEvent::Placed {
        key,
        hedge: Some(crate::assets::asset::YardHedgeKind::Clipped),
        rows: (0..4)
            .map(|i| YardHedgeRowWorld {
                from: corners[i],
                to: corners[(i + 1) % 4],
                join_from: true,
                join_to: true,
            })
            .collect(),
        planting: Vec::new(),
    }
}

// The floor's lattice read on the live core, its road widths from the graph.
pub(super) fn live_floor_lattice(
    core: &SimCore,
    origin: Vector2,
    span: f32,
    step: f32,
) -> super::FloorLattice {
    super::floor_lattice(core, &|id| super::piece_width_m(&core.region_graph, id), origin, span, step)
}
