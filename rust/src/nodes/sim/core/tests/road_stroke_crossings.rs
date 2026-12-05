// SPDX-License-Identifier: GPL-3.0-or-later

//! Stroke crossings keep both routes, compile the same preview and commit, and undo exactly.

use super::road_junction_spacing::graph_hash;
use super::road_preview::{assert_preview_composes_committed, commit, context, preview};
use super::*;
use crate::simulation::network::types::TransitFlags;
use crate::simulation::pathing::cch::CchGraph;
use godot::prelude::Vector2;
use std::collections::HashSet;
use std::sync::Arc;

// East, up, back west, then south across the first leg.
pub(super) const SELF_CROSSING: [Vector2; 5] = [
    Vector2::new(-90.0, 0.0),
    Vector2::new(50.0, 0.0),
    Vector2::new(50.0, -40.0),
    Vector2::new(0.0, -40.0),
    Vector2::new(0.0, 60.0),
];

fn blank_core() -> SimCore {
    let mut core = test_core();
    core.create_blank_world_internal(512.0, 512.0, 8.0, 0.0)
        .expect("blank world");
    core.treasury.balance = 1.0e9;
    core.benchmark_mode = false;
    core
}

fn on_ground(core: &SimCore, points: &[Vector2]) -> Vec<Vector3> {
    points
        .iter()
        .map(|&p| Vector3::new(p.x, core.get_world_surface_height_internal(p), p.y))
        .collect()
}

fn commit_preview_and_cold(core: &mut SimCore, points: &[Vector3], label: &str) {
    let before = graph_hash(core);
    let mut context = context(core);
    let view_chunks = context.view.road_mesh_chunks.clone();
    let preview = Arc::new(preview(&mut context, points));
    assert!(
        preview.validation.is_valid,
        "{}",
        preview.validation.invalid_reason
    );
    let pieces = preview.pieces.as_ref().expect("a valid stroke compiles");
    commit(core, points, Some(Arc::clone(&preview)));
    assert!(core.last_road_edit_metrics.preview_plan_reused);
    assert_preview_composes_committed(core, &view_chunks, pieces, label);
    let previewed = graph_hash(core);
    assert!(core.undo_action_internal());
    assert_eq!(graph_hash(core), before, "undo restores the graph");
    commit(core, points, None);
    assert_eq!(
        graph_hash(core),
        previewed,
        "cold commit builds the preview graph"
    );
    assert!(core.transit_network.roadbed.failed_nodes().is_empty());
}

fn node_at(core: &SimCore, x: f32, z: f32, degree: usize) -> u32 {
    let graph = &core.region_graph;
    let node = graph
        .find_node_within(Vector3::new(x, 0.0, z), 0.5)
        .unwrap_or_else(|| panic!("expected a node at ({x}, {z})"));
    assert_eq!(
        graph.live_node_connection_count(node),
        degree,
        "node at ({x}, {z})"
    );
    node
}

fn assert_unique_pairs(core: &SimCore, edge_count: usize) {
    let graph = &core.region_graph;
    let mut pairs = HashSet::new();
    for (id, edge) in graph
        .edges()
        .iter()
        .enumerate()
        .filter(|(_, edge)| !edge.deleted)
    {
        let (a, b) = (edge.start_node, edge.end_node);
        assert_ne!(a, b);
        assert!(pairs.insert((a.min(b), a.max(b))));
        assert_eq!(graph.get_edge_between_nodes(a, b), Some(id));
        assert_eq!(graph.get_edge_between_nodes(b, a), Some(id));
    }
    assert_eq!(pairs.len(), edge_count);
}

// A C open to the east: a top arm, a half circle of radius 60 m through the west, a bottom arm.
fn c_shape() -> Vec<Vector2> {
    let mut points = vec![Vector2::new(90.0, -60.0)];
    for step in 0..=18 {
        let angle = (90.0 + 10.0 * step as f32).to_radians();
        points.push(Vector2::new(60.0 * angle.cos(), -60.0 * angle.sin()));
    }
    points.push(Vector2::new(90.0, 60.0));
    points
}

#[test]
fn a_straight_road_through_a_c_keeps_its_middle_piece() {
    let mut core = blank_core();
    let points = on_ground(&core, &c_shape());
    commit(&mut core, &points, None);
    let points = on_ground(
        &core,
        &[Vector2::new(40.0, -110.0), Vector2::new(40.0, 110.0)],
    );
    commit_preview_and_cold(&mut core, &points, "straight through C");

    let north = node_at(&core, 40.0, -60.0, 4);
    let south = node_at(&core, 40.0, 60.0, 4);
    let middle = node_at(&core, 40.0, 0.0, 2);
    let north_end = node_at(&core, 40.0, -110.0, 1);
    let south_end = node_at(&core, 40.0, 110.0, 1);
    assert_unique_pairs(&core, 7);

    let graph = &mut core.region_graph;
    let arc = graph
        .get_edge_between_nodes(south, north)
        .expect("the C's arc");
    assert!(graph.edge(arc).geometry.iter().any(|point| point.x < -59.0));
    let approach = graph.get_edge_between_nodes(south_end, south).unwrap();
    let straight = graph.get_edge_between_nodes(middle, south).unwrap();
    // Require the car arriving from the south to take the arc. In the other direction it
    // can still take the shorter straight road through the midpoint.
    graph.add_lane_connection(south, approach, 0, arc, 0);
    graph.add_lane_connection(south, straight, 0, approach, 0);
    let routing = CchGraph::build(graph);
    let route = |from, to| {
        routing
            .find_path(
                from,
                to,
                usize::MAX,
                usize::MAX,
                &core.region_graph,
                TransitFlags::CAR,
            )
            .expect("a car can route along the retained piece")
            .2
    };
    assert_eq!(
        route(south_end, north_end),
        [south_end, south, north, north_end]
    );
    assert_eq!(
        route(north_end, south_end),
        [north_end, north, middle, south, south_end]
    );
}

#[test]
fn a_stroke_crossing_itself_gets_a_junction() {
    let mut core = blank_core();
    let points = on_ground(&core, &SELF_CROSSING);
    commit_preview_and_cold(&mut core, &points, "self-crossing");

    let junction = node_at(&core, 0.0, 0.0, 4);
    let first = node_at(&core, 50.0, -10.0, 2);
    let second = node_at(&core, 20.0, -40.0, 2);
    assert_unique_pairs(&core, 5);
    let graph = &core.region_graph;
    for (a, b) in [(junction, first), (first, second), (second, junction)] {
        let id = graph
            .get_edge_between_nodes(a, b)
            .expect("one third of the loop");
        assert!((graph.calculate_length(&graph.edge(id).geometry) - 60.0).abs() < 0.5);
    }
}

#[test]
fn retracing_a_centreline_keeps_only_the_original_road() {
    let mut core = blank_core();
    let points = on_ground(&core, &[Vector2::new(-70.0, 0.0), Vector2::new(70.0, 0.0)]);
    commit(&mut core, &points, None);
    let before = graph_hash(&core);
    let retraced = on_ground(&core, &[Vector2::new(45.0, 0.0), Vector2::new(-45.0, 0.0)]);
    // Both ends are already on the centreline. Contact validation lets topology handle them.
    let preview = preview(&mut context(&mut core), &retraced);
    assert!(!preview.validation.is_valid);
    assert_eq!(
        preview.validation.invalid_reason,
        "surface_geometry_invalid"
    );
    assert_eq!(graph_hash(&core), before);
}
