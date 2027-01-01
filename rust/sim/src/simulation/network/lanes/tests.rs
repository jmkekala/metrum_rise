// SPDX-License-Identifier: GPL-3.0-or-later

//! Lane geometry and junction-connectivity regression tests.

use super::super::graph::{Edge, RegionGraph};
use super::super::roadbed::{BandKind, CURB_STEP_HEIGHT_M, RoadbedSystem};
use super::super::types::{EdgeClass, NodeType, TransitFlags, TransitType};
use super::{LaneSystem, LaneType};
use godot::prelude::*;
use std::collections::HashSet;
use std::f32::consts::PI;

#[test]
fn test_lane_geometry_and_length() {
    let mut graph = RegionGraph::new();
    let n1 = graph.add_node(Vector3::new(0.0, 0.0, 0.0), NodeType::Junction);
    let n2 = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);

    graph.add_edge(Edge {
        sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
        parking: Default::default(),
        start_node: n1,
        end_node: n2,
        primary_type: TransitType::Road,
        allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
        class: EdgeClass::Standard,
        width: 7.0,
        fwd_lanes: 1,
        bkw_lanes: 1,
        speed_limit: 50.0,
        base_cost: 2.0,
        physical_length: 100.0,
        start_clip: 0.0,
        end_clip: 0.0,
        geometry: vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)],
        physical_geometry: vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)],
        deleted: false,
        no_building_spawn: false,
        no_street_lights: false,
        gravel: false,
        vehicle_frontage_access:
            crate::simulation::network::types::VehicleFrontageAccess::BothSides,
        median: None,
        pocket: None,
        sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
        roundabout: None,
    });
    graph.rebuild_adjacency_list();

    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);

    let physical: Vec<_> = lanes
        .lanes
        .iter()
        .filter(|l| l.edge_id != usize::MAX)
        .collect();
    assert_eq!(
        physical.len(),
        6,
        "Expected 2 vehicle and 4 foot physical lanes"
    );

    let l_fwd = &lanes.lanes[0];
    assert!(l_fwd.is_fwd, "Lane 0 should be forward");
    assert!(
        (l_fwd.length - 100.0).abs() < 1.0,
        "FWD lane length should be roughly 100m, was {}",
        l_fwd.length
    );

    let l_bkw = &lanes.lanes[1];
    assert!(!l_bkw.is_fwd, "Lane 1 should be backward");
    assert!(
        (l_bkw.length - 100.0).abs() < 1.0,
        "BKW lane length should be roughly 100m, was {}",
        l_bkw.length
    );
}

#[test]
fn lane_height_sync_matches_compiled_visible_surface() {
    let mut graph = RegionGraph::new();
    let n1 = graph.add_node(Vector3::new(-20.0, 0.0, 0.0), NodeType::Junction);
    let n2 = graph.add_node(Vector3::new(20.0, 0.0, 0.0), NodeType::Junction);

    graph.add_edge(Edge {
        sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
        parking: Default::default(),
        start_node: n1,
        end_node: n2,
        primary_type: TransitType::Road,
        allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
        class: EdgeClass::Standard,
        width: 10.0,
        fwd_lanes: 1,
        bkw_lanes: 1,
        speed_limit: 13.0,
        base_cost: 2.0,
        physical_length: 40.0,
        start_clip: 0.0,
        end_clip: 0.0,
        geometry: vec![Vector3::new(-20.0, 0.0, 0.0), Vector3::new(20.0, 0.0, 0.0)],
        physical_geometry: vec![Vector3::new(-20.0, 0.0, 0.0), Vector3::new(20.0, 0.0, 0.0)],
        deleted: false,
        no_building_spawn: false,
        no_street_lights: false,
        gravel: false,
        vehicle_frontage_access:
            crate::simulation::network::types::VehicleFrontageAccess::BothSides,
        median: None,
        pocket: None,
        sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
        roundabout: None,
    });
    graph.rebuild_adjacency_list();

    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);
    for lane in &mut lanes.lanes {
        for point in &mut lane.geometry {
            point.y -= 2.0;
        }
    }

    let mut road_surface = RoadbedSystem::new(RegionGraph::CHUNK_SIZE);
    road_surface.compile_dirty(&graph);
    lanes.sync_heights_to_visible_surface(&graph, &road_surface);

    let vehicle_lane = lanes
        .lanes
        .iter()
        .find(|lane| lane.edge_id == 0 && lane.lane_type == LaneType::Vehicle)
        .expect("vehicle lane");
    for point in &vehicle_lane.geometry {
        let expected_y = road_surface
            .carriageway_height_at(point.x, point.z)
            .expect("vehicle lane vertex should be over carriageway");
        assert!((point.y - expected_y).abs() <= 1e-4);
    }

    let sidewalk_lane = lanes
        .lanes
        .iter()
        .find(|lane| lane.edge_id == 0 && lane.lane_type == LaneType::Foot && lane.lane_idx == 100)
        .expect("sidewalk lane");
    for point in &sidewalk_lane.geometry {
        let expected_top_y = road_surface
            .height_at(point.x, point.z)
            .expect("sidewalk lane vertex should be over visible sidewalk");
        assert!((point.y + CURB_STEP_HEIGHT_M - expected_top_y).abs() <= 1e-4);
    }
}

#[test]
fn incremental_lane_rebuild_is_lifted_without_the_renderer() {
    let mut graph = RegionGraph::new();
    let n1 = graph.add_node(Vector3::new(-20.0, 0.0, 0.0), NodeType::Junction);
    let n2 = graph.add_node(Vector3::new(20.0, 0.0, 0.0), NodeType::Junction);
    graph.add_edge(Edge {
        start_node: n1,
        end_node: n2,
        primary_type: TransitType::Road,
        allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
        sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
        class: EdgeClass::Standard,
        width: 10.0,
        fwd_lanes: 1,
        bkw_lanes: 1,
        speed_limit: 13.0,
        base_cost: 2.0,
        physical_length: 40.0,
        geometry: vec![Vector3::new(-20.0, 0.0, 0.0), Vector3::new(20.0, 0.0, 0.0)],
        physical_geometry: vec![Vector3::new(-20.0, 0.0, 0.0), Vector3::new(20.0, 0.0, 0.0)],
        ..Default::default()
    });
    graph.rebuild_adjacency_list();
    let mut road_surface = RoadbedSystem::new(RegionGraph::CHUNK_SIZE);
    road_surface.compile_dirty(&graph);

    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);
    lanes.sync_heights_to_visible_surface(&graph, &road_surface);
    assert!(!lanes.has_unsynced_lanes());

    // A local rebuild appends flat lanes; the sim-side sync must match a load-time full sync.
    lanes.rebuild_edges_incremental(&mut graph, &HashSet::from([0]));
    assert!(lanes.has_unsynced_lanes());
    lanes.sync_new_lanes_to_visible_surface(&graph, &road_surface);
    assert!(!lanes.has_unsynced_lanes());

    let mut loaded = LaneSystem::new();
    loaded.rebuild(&mut graph);
    loaded.sync_heights_to_visible_surface(&graph, &road_surface);
    let sidewalk = |system: &LaneSystem| {
        let id = system.edge_lanes[&0]
            .iter()
            .copied()
            .find(|&id| system.lanes[id].lane_type == LaneType::Foot)
            .expect("sidewalk lane");
        (system.lanes[id].geometry.clone(), system.lanes[id].length)
    };
    let (live_geometry, live_length) = sidewalk(&lanes);
    let (loaded_geometry, loaded_length) = sidewalk(&loaded);
    // Lifted: every point sits the curb step below the visible sidewalk top.
    assert!(live_geometry.iter().all(|point| {
        road_surface
            .height_at(point.x, point.z)
            .is_some_and(|top| (top - CURB_STEP_HEIGHT_M - point.y).abs() <= 1e-5)
    }));
    assert_eq!(live_geometry, loaded_geometry);
    assert_eq!(live_length, loaded_length);
}

#[test]
fn test_highway_no_sidewalks() {
    let mut graph = RegionGraph::new();
    let n1 = graph.add_node(Vector3::new(0.0, 0.0, 0.0), NodeType::Junction);
    let n2 = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);

    graph.add_edge(Edge {
        sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
        parking: Default::default(),
        start_node: n1,
        end_node: n2,
        primary_type: TransitType::Road,
        allowed_types: TransitFlags::CAR, // No FOOT
        class: EdgeClass::Standard,
        width: 14.0,
        fwd_lanes: 2,
        bkw_lanes: 2,
        speed_limit: 100.0,
        base_cost: 1.0,
        physical_length: 100.0,
        start_clip: 0.0,
        end_clip: 0.0,
        geometry: vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)],
        physical_geometry: vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)],
        deleted: false,
        no_building_spawn: false,
        no_street_lights: false,
        gravel: false,
        vehicle_frontage_access:
            crate::simulation::network::types::VehicleFrontageAccess::BothSides,
        median: None,
        pocket: None,
        sidewalks: crate::simulation::network::graph::SidewalkSides::NONE,
        roundabout: None,
    });
    graph.rebuild_adjacency_list();

    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);

    let physical: Vec<_> = lanes
        .lanes
        .iter()
        .filter(|l| l.edge_id != usize::MAX)
        .collect();
    assert_eq!(physical.len(), 4, "Highways should have no foot lanes");
    for lane in &physical {
        assert_eq!(lane.lane_type, LaneType::Vehicle);
    }
}

// `ROAD-107`: a road with one sidewalk builds that side's two foot lanes (one per direction,
// lane 100 on the left, -100 on the right) and none on the shoulder side; the built side's lanes
// lie exactly where a two-sided road's lanes of that side lie.
#[test]
fn a_one_sided_road_builds_foot_lanes_on_its_sidewalk_side_only() {
    use crate::simulation::network::graph::SidewalkSides;
    let foot_lanes = |sides: SidewalkSides| {
        let mut graph = RegionGraph::new();
        let n1 = graph.add_node(Vector3::new(0.0, 0.0, 0.0), NodeType::Junction);
        let n2 = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);
        let points = vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)];
        let mut edge = Edge {
            start_node: n1,
            end_node: n2,
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR,
            width: 7.0,
            fwd_lanes: 1,
            bkw_lanes: 1,
            speed_limit: 13.9,
            base_cost: 1.0,
            physical_length: 100.0,
            geometry: points.clone(),
            physical_geometry: points,
            ..Default::default()
        };
        edge.set_sidewalks(sides);
        graph.add_edge(edge);
        graph.rebuild_adjacency_list();
        let mut lanes = LaneSystem::new();
        lanes.rebuild(&mut graph);
        let mut found: Vec<_> = lanes
            .lanes
            .iter()
            .filter(|lane| lane.edge_id == 0 && lane.lane_type == LaneType::Foot)
            .map(|lane| (lane.lane_idx, lane.is_fwd, lane.geometry.clone()))
            .collect();
        found.sort_by_key(|(idx, fwd, _)| (*idx, *fwd));
        found
    };
    let both = foot_lanes(SidewalkSides::BOTH);
    assert_eq!(both.len(), 4);
    for (sides, idx) in [(SidewalkSides::LEFT, 100), (SidewalkSides::RIGHT, -100)] {
        let one = foot_lanes(sides);
        let expected: Vec<_> = both.iter().filter(|lane| lane.0 == idx).cloned().collect();
        assert_eq!(one.len(), 2, "{sides:?}");
        assert_eq!(one, expected, "{sides:?}");
    }
    // The left sidewalk is on the negative lateral side: -z for a road along +x.
    let left = foot_lanes(SidewalkSides::LEFT);
    assert!(left.iter().all(|lane| lane.2.iter().all(|point| point.z < -3.5)));
    assert!(foot_lanes(SidewalkSides::NONE).is_empty());
}

#[test]
fn test_dedicated_footpath_centering() {
    let mut graph = RegionGraph::new();
    let n1 = graph.add_node(Vector3::new(0.0, 0.0, 0.0), NodeType::Junction);
    let n2 = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);

    graph.add_edge(Edge {
        sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
        parking: Default::default(),
        start_node: n1,
        end_node: n2,
        primary_type: TransitType::Foot,
        allowed_types: TransitFlags::FOOT,
        class: EdgeClass::Standard,
        width: 3.0,
        fwd_lanes: 0,
        bkw_lanes: 0,
        speed_limit: 5.0,
        base_cost: 20.0,
        physical_length: 100.0,
        start_clip: 0.0,
        end_clip: 0.0,
        geometry: vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)],
        physical_geometry: vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)],
        deleted: false,
        no_building_spawn: false,
        no_street_lights: false,
        gravel: false,
        vehicle_frontage_access:
            crate::simulation::network::types::VehicleFrontageAccess::BothSides,
        median: None,
        pocket: None,
        sidewalks: crate::simulation::network::graph::SidewalkSides::NONE,
        roundabout: None,
    });
    graph.rebuild_adjacency_list();

    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);

    // Each dead end adds only its stationary turn-back connector.
    let edge_lanes: Vec<_> = lanes.lanes.iter().filter(|lane| lane.edge_id == 0).collect();
    assert_eq!(
        edge_lanes.len(),
        2,
        "Dedicated footpaths should have 2 bidirectional lanes"
    );
    for lane in edge_lanes {
        assert_eq!(lane.lane_type, LaneType::Foot);
        assert_eq!(lane.lane_idx, 0);
        assert!((lane.geometry[0].z - 0.0).abs() < 0.1);
    }
}

fn distance_to_segment_xz(point: Vector3, start: Vector3, end: Vector3) -> f32 {
    let point = Vector2::new(point.x, point.z);
    let start = Vector2::new(start.x, start.z);
    let end = Vector2::new(end.x, end.z);
    let segment = end - start;
    let length_squared = segment.length_squared();
    if length_squared <= f32::EPSILON {
        return point.distance_to(start);
    }
    let t = ((point - start).dot(segment) / length_squared).clamp(0.0, 1.0);
    point.distance_to(start + segment * t)
}

fn points_approximately_equal(a: Vector3, b: Vector3) -> bool {
    a.distance_squared_to(b) <= 1.0e-6
}

fn build_pedestrian_junction(
    arm_positions: &[Vector3],
) -> (RegionGraph, LaneSystem, u32, Vec<usize>) {
    let mut graph = RegionGraph::new();
    let center = graph.add_node(Vector3::ZERO, NodeType::Junction);
    let mut edge_ids = Vec::new();
    for &arm_position in arm_positions {
        let arm = graph.add_node(arm_position, NodeType::Junction);
        let start = graph.node(center).pos;
        let end = graph.node(arm).pos;
        edge_ids.push(graph.add_edge(Edge {
            sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
            parking: Default::default(),
            start_node: center,
            end_node: arm,
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
            class: EdgeClass::Standard,
            width: 7.0,
            fwd_lanes: 1,
            bkw_lanes: 1,
            speed_limit: 50.0,
            base_cost: 1.0,
            physical_length: start.distance_to(end),
            start_clip: 8.0,
            end_clip: 0.0,
            geometry: vec![start, end],
            physical_geometry: vec![start, end],
            deleted: false,
            no_building_spawn: false,
            no_street_lights: false,
            gravel: false,
            vehicle_frontage_access:
                crate::simulation::network::types::VehicleFrontageAccess::BothSides,
            median: None,
            pocket: None,
            sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
            roundabout: None,
        }));
    }
    graph.rebuild_adjacency_list();

    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);
    (graph, lanes, center, edge_ids)
}

#[test]
fn pedestrian_junction_routes_cross_only_at_rendered_crosswalks() {
    let (graph, lanes, center, edge_ids) = build_pedestrian_junction(&[
        Vector3::new(100.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 100.0),
        Vector3::new(-100.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, -100.0),
    ]);
    let junction_lanes = &lanes.node_lanes[&(center as usize)];
    let pedestrian_connections = junction_lanes
        .iter()
        .copied()
        .filter(|&lane_id| lanes.lanes[lane_id].lane_type == LaneType::Foot)
        .collect::<Vec<_>>();

    for &edge_id in &edge_ids {
        let crossings = pedestrian_connections
            .iter()
            .copied()
            .filter(|&lane_id| lanes.crosswalk(lane_id).map(|c| c.edge_id) == Some(edge_id))
            .collect::<Vec<_>>();
        assert_eq!(
            crossings.len(),
            2,
            "each visible crossing must have two directional walking lanes"
        );
        let marking = crossings
            .iter()
            .find_map(|&lane_id| lanes.crosswalk_marking(lane_id))
            .expect("crossing must own one visible zebra segment");
        assert_eq!(
            crossings
                .iter()
                .filter(|&&lane_id| lanes.crosswalk_marking(lane_id).is_some())
                .count(),
            1,
            "the two directions must share one visual marking"
        );
        for lane in crossings.into_iter().map(|lane_id| &lanes.lanes[lane_id]) {
            assert!(
                lane.geometry.windows(2).any(|pair| {
                    (points_approximately_equal(pair[0], marking.start)
                        && points_approximately_equal(pair[1], marking.end))
                        || (points_approximately_equal(pair[0], marking.end)
                            && points_approximately_equal(pair[1], marking.start))
                }),
                "both directions must traverse the exact rendered asphalt segment"
            );
        }
    }

    for &edge_id in &edge_ids {
        let edge = graph.edge(edge_id);
        for &lane_id in &lanes.edge_lanes[&edge_id] {
            let lane = &lanes.lanes[lane_id];
            let arrives_at_center =
                lane.lane_type == LaneType::Foot && lane.is_fwd == (edge.end_node == center);
            if !arrives_at_center {
                continue;
            }
            let sidewalk_end = *lane.geometry.last().expect("physical sidewalk endpoint");
            for &connector_id in &lane.next_lanes {
                let connector = &lanes.lanes[connector_id];
                assert!(
                    connector.geometry.first().is_some_and(|connector_start| {
                        points_approximately_equal(*connector_start, sidewalk_end)
                    }),
                    "walker must enter a junction connector at the sidewalk endpoint without passing and returning to the crosswalk"
                );
                let target_lane_id = connector.next_lanes[0];
                let target_start = lanes.lanes[target_lane_id].geometry[0];
                assert!(
                    connector.geometry.last().is_some_and(|connector_end| {
                        points_approximately_equal(*connector_end, target_start)
                    }),
                    "pedestrian connector must end exactly at its outbound sidewalk"
                );
            }
        }
    }

    // A 7 m orthogonal road with 8 m graph clips has its rounded sidewalk centerline
    // outside 6.5 m. The old three-point miter reached (±4.25, ±4.25), radius 6.01 m,
    // and produced the visible walk-into-asphalt / 90-degree-turn defect.
    let minimum_rounded_sidewalk_radius = 6.5;
    for lane in pedestrian_connections
        .iter()
        .copied()
        .filter(|&lane_id| lanes.crosswalk(lane_id).is_none())
        .map(|lane_id| &lanes.lanes[lane_id])
        .filter(|lane| lane.length > 0.001)
    {
        assert!(
            lane.geometry.len() >= 9,
            "non-crossing turns must use the sampled rounded sidewalk, not a three-point miter"
        );
        for segment in lane.geometry.windows(2) {
            assert!(
                distance_to_segment_xz(Vector3::ZERO, segment[0], segment[1])
                    >= minimum_rounded_sidewalk_radius,
                "a non-crosswalk pedestrian connector left the rounded sidewalk for the old sharp miter"
            );
        }
    }
}

#[test]
fn acute_pedestrian_corner_falls_back_outside_junction_core() {
    let angle = 2.0_f32.to_radians();
    let (_graph, lanes, center, _edge_ids) = build_pedestrian_junction(&[
        Vector3::new(100.0, 0.0, 0.0),
        Vector3::new(100.0 * angle.cos(), 0.0, 100.0 * angle.sin()),
    ]);
    let non_crossing_routes = lanes.node_lanes[&(center as usize)]
        .iter()
        .filter(|&&lane_id| lanes.crosswalk(lane_id).is_none())
        .map(|lane_id| &lanes.lanes[*lane_id])
        .filter(|lane| lane.lane_type == LaneType::Foot && lane.length > 0.001)
        .collect::<Vec<_>>();

    assert!(!non_crossing_routes.is_empty());
    assert!(
        non_crossing_routes
            .iter()
            .any(|lane| lane.geometry.len() > 3),
        "the rejected acute miter must use an explicit outside arc"
    );
    for lane in non_crossing_routes {
        assert!(lane.geometry.len() >= 3);
        for segment in lane.geometry.windows(2) {
            assert!(
                distance_to_segment_xz(Vector3::ZERO, segment[0], segment[1]) >= 4.249,
                "acute-corner fallback entered the asphalt junction core"
            );
        }
    }
}

// A road arm from the node: a circular arc of `radius_m` (positive turns left) leaving at
// `heading` radians, sampled every 2 m like the spline tool's roads.
fn curved_arm(graph: &mut RegionGraph, node: u32, heading: f32, radius_m: f32) -> usize {
    let origin = graph.node(node).pos;
    let points: Vec<Vector3> = (0..=50)
        .map(|i| {
            let angle = i as f32 * 2.0 / radius_m;
            let (along, side) = (radius_m * angle.sin(), radius_m * (1.0 - angle.cos()));
            let (c, s) = (heading.cos(), heading.sin());
            origin + Vector3::new(along * c - side * s, 0.0, along * s + side * c)
        })
        .collect();
    let end = graph.add_node(*points.last().unwrap(), NodeType::Junction);
    let edge = add_road_edge(graph, node, end);
    let edge = graph.edge_mut(edge);
    edge.physical_length = points.windows(2).map(|w| w[0].distance_to(w[1])).sum();
    edge.geometry = points.clone();
    edge.physical_geometry = points;
    graph.edge_count() - 1
}

#[test]
fn sidewalks_through_bends_between_curved_roads_stay_on_the_sidewalk() {
    // TRAFFIC-04: where curved roads meet, the walk between the sidewalk ends of the two
    // through roads swung round a wide arc about the node, out over the verge: at a gentle
    // bend between two curved roads, and along the straight side of a curved road's Y. Walks
    // now follow the layout's sidewalk corners (`ROAD-68-C`), so every point and segment
    // midpoint lies on the compiled sidewalk, except where a walk crosses a road on a zebra.
    let cases = [
        (PI - 0.23, None, "13 degree bend"),
        (PI, Some(PI + 0.65), "straight side of a Y"),
    ];
    for (second_heading, branch_heading, label) in cases {
        let mut graph = RegionGraph::new();
        let center = graph.add_node(Vector3::ZERO, NodeType::Junction);
        let through = [
            curved_arm(&mut graph, center, 0.0, 150.0),
            curved_arm(&mut graph, center, second_heading, 150.0),
        ];
        if let Some(heading) = branch_heading {
            curved_arm(&mut graph, center, heading, -150.0);
        }
        graph.rebuild_adjacency_list();
        graph.rebuild_intersection_clips();
        let mut roadbed = RoadbedSystem::new(64.0);
        roadbed.compile_dirty(&graph);
        assert!(roadbed.failed_nodes().is_empty(), "{label}");
        let mut lanes = LaneSystem::new();
        lanes.rebuild(&mut graph);

        let from_arm = |p: Vector3, edge: usize| {
            graph
                .edge(edge)
                .physical_geometry
                .windows(2)
                .map(|w| distance_to_segment_xz(p, w[0], w[1]))
                .fold(f32::INFINITY, f32::min)
        };
        let nearest_arm = |p: Vector3| {
            (0..graph.edge_count())
                .min_by(|&a, &b| from_arm(p, a).total_cmp(&from_arm(p, b)))
                .unwrap()
        };
        let node_lanes = &lanes.node_lanes[&(center as usize)];
        let kerbs: Vec<Vector3> = node_lanes
            .iter()
            .filter_map(|&lane_id| lanes.crosswalk_marking(lane_id))
            .flat_map(|marking| [marking.start, marking.end])
            .collect();
        let on_sidewalk = |p: Vector3| roadbed.band_at(p.x, p.z) == Some(BandKind::Sidewalk);
        let mut checked = 0;
        for &lane_id in node_lanes {
            let lane = &lanes.lanes[lane_id];
            if lane.lane_type != LaneType::Foot || lanes.crosswalk(lane_id).is_some() {
                continue;
            }
            let ends = [
                nearest_arm(lane.geometry[0]),
                nearest_arm(*lane.geometry.last().unwrap()),
            ];
            if !(ends.contains(&through[0]) && ends.contains(&through[1])) {
                continue;
            }
            checked += 1;
            for pair in lane.geometry.windows(2) {
                let [kerb_a, kerb_b] = [pair[0], pair[1]].map(|p| kerbs.contains(&p));
                for point in [pair[0], (pair[0] + pair[1]) * 0.5] {
                    if (point == pair[0] && kerb_a) || (point != pair[0] && kerb_a && kerb_b) {
                        continue;
                    }
                    assert!(
                        on_sidewalk(point),
                        "{label}: walking connector {lane_id} leaves the sidewalk at {point:?}"
                    );
                }
            }
        }
        assert!(checked > 0, "{label}: no walk between the through roads");
    }
}

#[test]
fn test_rht_lane_offsets() {
    let mut graph = RegionGraph::new();
    let n1 = graph.add_node(Vector3::new(0.0, 0.0, 0.0), NodeType::Junction);
    let n2 = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);

    graph.add_edge(Edge {
        sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
        parking: Default::default(),
        start_node: n1,
        end_node: n2,
        primary_type: TransitType::Road,
        allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
        class: EdgeClass::Standard,
        width: 7.0,
        fwd_lanes: 1,
        bkw_lanes: 1,
        speed_limit: 50.0,
        base_cost: 1.0,
        physical_length: 100.0,
        start_clip: 0.0,
        end_clip: 0.0,
        geometry: vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)],
        physical_geometry: vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)],
        deleted: false,
        no_building_spawn: false,
        no_street_lights: false,
        gravel: false,
        vehicle_frontage_access:
            crate::simulation::network::types::VehicleFrontageAccess::BothSides,
        median: None,
        pocket: None,
        sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
        roundabout: None,
    });
    graph.rebuild_adjacency_list();

    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);

    let l_fwd = &lanes.lanes[0];
    assert!(l_fwd.is_fwd);
    assert!(
        l_fwd.geometry[0].z > 0.0,
        "Forward lane should be at positive Z (Right)"
    );

    let l_bkw = &lanes.lanes[1];
    assert!(!l_bkw.is_fwd);
    assert!(l_bkw.geometry[0].z < 0.0);
}

// `ROAD-100`: one-way and uneven roads centre their lane groups in the carriageway, which the
// profile centres on the centreline, so every lane runs mid-lane between the markings and none
// sits on the kerb; symmetric roads keep their offsets. The lane ends on the mouths lie at the
// same offsets.
#[test]
fn one_way_and_uneven_lanes_sit_on_the_carriageway() {
    use super::super::roadbed::RoadProfile;
    // (forward, backward, forward lanes' offsets outwards, backward lanes' offsets outwards), in
    // the forward frame of an edge along +x (right-hand traffic: forward on +z).
    let cases: [(u8, u8, &[f32], &[f32]); 6] = [
        (1, 0, &[0.0], &[]),
        (0, 1, &[], &[0.0]),
        (0, 2, &[], &[1.75, -1.75]),
        (2, 1, &[0.0, 3.5], &[-3.5]),
        (3, 1, &[-1.75, 1.75, 5.25], &[-5.25]),
        (2, 2, &[1.75, 5.25], &[-1.75, -5.25]),
    ];
    let side = if crate::config::DRIVE_ON_LEFT {
        -1.0
    } else {
        1.0
    };
    let mut failures = Vec::new();
    for (fwd, bkw, fwd_offsets, bkw_offsets) in cases {
        let mut graph = RegionGraph::new();
        let a = graph.add_node(Vector3::new(0.0, 0.0, 0.0), NodeType::Junction);
        let b = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);
        let points = vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)];
        let edge = graph.add_edge(Edge {
            start_node: a,
            end_node: b,
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
            sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
            width: f32::from(fwd + bkw) * crate::config::LANE_WIDTH,
            fwd_lanes: fwd,
            bkw_lanes: bkw,
            speed_limit: 50.0,
            physical_length: 100.0,
            geometry: points.clone(),
            physical_geometry: points,
            ..Default::default()
        });
        graph.rebuild_adjacency_list();
        let mut lanes = LaneSystem::new();
        lanes.rebuild(&mut graph);
        let half_m = RoadProfile::for_edge(graph.edge(edge)).carriageway_half_width_m();
        for (is_fwd, expected) in [(true, fwd_offsets), (false, bkw_offsets)] {
            let mut found: Vec<(i8, f32)> = Vec::new();
            for lane in lanes.lanes.iter().filter(|lane| {
                lane.edge_id == edge && lane.lane_type == LaneType::Vehicle && lane.is_fwd == is_fwd
            }) {
                let offset = lane.geometry[0].z;
                for point in &lane.geometry {
                    assert!(
                        (point.z - offset).abs() < 1e-4,
                        "{fwd}+{bkw}: lane {} bends off its offset {offset} at {point:?}",
                        lane.lane_idx
                    );
                }
                if offset.abs() + 0.5 * crate::config::LANE_WIDTH > half_m + 1e-4 {
                    failures.push(format!(
                        "{fwd}+{bkw}: lane {} at {offset} leaves the carriageway (half {half_m})",
                        lane.lane_idx
                    ));
                }
                found.push((lane.lane_idx, offset));
            }
            found.sort_by_key(|&(index, _)| index.unsigned_abs());
            let offsets: Vec<f32> = found.iter().map(|&(_, offset)| offset * side).collect();
            let at_expected = offsets.len() == expected.len()
                && offsets
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| (a - b).abs() < 1e-4);
            if !at_expected {
                failures.push(format!(
                    "{fwd}+{bkw}: {} lanes at {offsets:?}, expected {expected:?}",
                    if is_fwd { "forward" } else { "backward" }
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// `ROAD-80`: each lane group sits half the median's width off the line between the groups, a
// painted median's as a raised one's, so every lane lies on a carriageway band of the divided
// body and none on the median.
#[test]
fn divided_lane_groups_sit_beside_the_median() {
    use super::super::graph::RoadMedian;
    use super::super::roadbed::RoadProfile;
    // (forward, backward, style, width, forward offsets, backward offsets), right-hand traffic.
    type Case = (u8, u8, i32, f32, &'static [f32], &'static [f32]);
    let cases: [Case; 4] = [
        (1, 1, 2, 4.0, &[3.75], &[-3.75]),
        (2, 2, 3, 2.0, &[2.75, 6.25], &[-2.75, -6.25]),
        (2, 1, 2, 4.0, &[2.0, 5.5], &[-5.5]),
        (2, 2, 1, 1.0, &[2.25, 5.75], &[-2.25, -5.75]),
    ];
    let side = if crate::config::DRIVE_ON_LEFT {
        -1.0
    } else {
        1.0
    };
    for (fwd, bkw, style, width, fwd_offsets, bkw_offsets) in cases {
        let median = RoadMedian::from_tool(style, width).unwrap();
        let mut graph = RegionGraph::new();
        let a = graph.add_node(Vector3::new(0.0, 0.0, 0.0), NodeType::Junction);
        let b = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);
        let points = vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)];
        let edge = graph.add_edge(Edge {
            start_node: a,
            end_node: b,
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
            sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
            width: Edge::cross_section_width_m(fwd, bkw, median, Default::default()),
            fwd_lanes: fwd,
            bkw_lanes: bkw,
            median,
            speed_limit: 50.0,
            physical_length: 100.0,
            geometry: points.clone(),
            physical_geometry: points,
            ..Default::default()
        });
        graph.rebuild_adjacency_list();
        let mut lanes = LaneSystem::new();
        lanes.rebuild(&mut graph);
        let edge_ref = graph.edge(edge);
        let profile = if median.is_some_and(RoadMedian::is_raised) {
            RoadProfile::body_for_edge(edge_ref, width)
        } else {
            RoadProfile::for_edge(edge_ref)
        };
        for (is_fwd, expected) in [(true, fwd_offsets), (false, bkw_offsets)] {
            let mut found: Vec<(i8, f32)> = lanes
                .lanes
                .iter()
                .filter(|lane| {
                    lane.edge_id == edge
                        && lane.lane_type == LaneType::Vehicle
                        && lane.is_fwd == is_fwd
                })
                .map(|lane| (lane.lane_idx, lane.geometry[0].z))
                .collect();
            found.sort_by_key(|&(index, _)| index.unsigned_abs());
            let offsets: Vec<f32> = found.iter().map(|&(_, offset)| offset * side).collect();
            assert_eq!(offsets.len(), expected.len(), "{fwd}+{bkw} style {style}");
            for (&offset, &want) in offsets.iter().zip(expected) {
                assert!((offset - want).abs() < 1e-4, "{fwd}+{bkw}: {offsets:?}");
            }
            for &(_, offset) in &found {
                let (low, high) = (
                    offset - 0.5 * crate::config::LANE_WIDTH,
                    offset + 0.5 * crate::config::LANE_WIDTH,
                );
                assert!(
                    profile.bands().iter().any(|band| band.kind == BandKind::Carriageway
                        && band.start_m <= low + 1e-4
                        && high <= band.end_m + 1e-4),
                    "{fwd}+{bkw} style {style}: lane at {offset} leaves its carriageway"
                );
            }
        }
    }
}

#[test]
fn test_crosswalk_counts() {
    let mut graph = RegionGraph::new();
    let n0 = graph.add_node(Vector3::new(-100.0, 0.0, 0.0), NodeType::Junction);
    let n1 = graph.add_node(Vector3::new(0.0, 0.0, 0.0), NodeType::Junction);
    let n2 = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);
    let n3 = graph.add_node(Vector3::new(200.0, 0.0, 0.0), NodeType::Junction);
    let n4 = graph.add_node(Vector3::new(100.0, 0.0, 100.0), NodeType::Junction);
    let n5 = graph.add_node(Vector3::new(100.0, 0.0, 200.0), NodeType::Junction);
    let n6 = graph.add_node(Vector3::new(200.0, 0.0, 200.0), NodeType::Junction);
    let n7 = graph.add_node(Vector3::new(100.0, 0.0, 300.0), NodeType::Junction);
    let n8 = graph.add_node(Vector3::new(200.0, 0.0, 300.0), NodeType::Junction);
    let n9 = graph.add_node(Vector3::new(0.0, 0.0, 200.0), NodeType::Junction);

    let edges = [
        (n0, n1),
        (n1, n2),
        (n2, n3),
        (n2, n4),
        (n4, n5),
        (n5, n6),
        (n5, n7),
        (n5, n9),
        (n6, n8),
    ];
    for (s, e) in edges {
        graph.add_edge(Edge {
            sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
            parking: Default::default(),
            start_node: s,
            end_node: e,
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
            class: EdgeClass::Standard,
            width: 7.0,
            fwd_lanes: 1,
            bkw_lanes: 1,
            speed_limit: 50.0,
            base_cost: 1.0,
            physical_length: 100.0,
            start_clip: 0.0,
            end_clip: 0.0,
            geometry: vec![graph.nodes[s as usize].pos, graph.nodes[e as usize].pos],
            physical_geometry: vec![graph.nodes[s as usize].pos, graph.nodes[e as usize].pos],
            deleted: false,
            no_building_spawn: false,
            no_street_lights: false,
            gravel: false,
            vehicle_frontage_access:
                crate::simulation::network::types::VehicleFrontageAccess::BothSides,
            median: None,
            pocket: None,
            sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
            roundabout: None,
        });
    }
    graph.rebuild_adjacency_list();
    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);

    fn count_crosswalks_at(lanes: &LaneSystem, graph: &RegionGraph, node_id: usize) -> usize {
        let mut inbound_lane_ids = Vec::new();
        for &e_idx in &graph.adjacency[node_id] {
            let edge = &graph.edges[e_idx];
            let is_end = edge.end_node as usize == node_id;
            let edge_lanes = &lanes.edge_lanes[&e_idx];
            for &lane_id in edge_lanes {
                let l = &lanes.lanes[lane_id];
                if l.lane_type == LaneType::Foot && l.is_fwd == is_end {
                    inbound_lane_ids.push(lane_id);
                }
            }
        }

        let mut crosswalk_lanes = Vec::new();
        for &lid in &inbound_lane_ids {
            for &next_id in &lanes.lanes[lid].next_lanes {
                let next_l = &lanes.lanes[next_id];
                if lanes.crosswalk_marking(next_id).is_some()
                    && next_l.lane_type == LaneType::Foot
                    && !crosswalk_lanes.contains(&next_id)
                {
                    crosswalk_lanes.push(next_id);
                }
            }
        }
        crosswalk_lanes.len()
    }

    // Crossings follow the D8 rule: none at a terminal, whose sidewalk wraps its cap; one at a
    // degree-two node, here a pass-through node's span-owned crossing; one per arm at junctions.
    assert_eq!(count_crosswalks_at(&lanes, &graph, n0 as usize), 0);
    assert_eq!(count_crosswalks_at(&lanes, &graph, n1 as usize), 1);
    assert_eq!(count_crosswalks_at(&lanes, &graph, n2 as usize), 3);
    assert_eq!(count_crosswalks_at(&lanes, &graph, n5 as usize), 4);
}

/// T-junction helper: west ──── junction ──── east
///                                  │
///                                north
/// Returns (junction_node, edge_west_to_jct, edge_jct_to_east, edge_jct_to_north)
fn build_t_junction() -> (RegionGraph, u32, usize, usize, usize) {
    let mut graph = RegionGraph::new();
    let n_west = graph.add_node(Vector3::new(-100.0, 0.0, 0.0), NodeType::Junction);
    let n_jct = graph.add_node(Vector3::new(0.0, 0.0, 0.0), NodeType::Junction);
    let n_east = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);
    let n_north = graph.add_node(Vector3::new(0.0, 0.0, -100.0), NodeType::Junction);

    let e_w = add_road_edge(&mut graph, n_west, n_jct);
    let e_e = add_road_edge(&mut graph, n_jct, n_east);
    let e_n = add_road_edge(&mut graph, n_jct, n_north);
    graph.rebuild_adjacency_list();
    (graph, n_jct, e_w, e_e, e_n)
}

// Two edits make the same streets whether a frame asks for the new ones between them or not: a city
// is saved with them, and two equal runs must save equal (`TRAFFIC-71`).
#[test]
fn the_new_streets_of_two_edits_do_not_hang_on_when_they_are_asked_for() {
    let made = |asked_between: bool| {
        let mut lanes = LaneSystem::new();
        let mut road = RegionGraph::new();
        let ends = [-100.0, 100.0].map(|x| road.add_node(Vector3::new(x, 0.0, 50.0), NodeType::Junction));
        add_road_edge(&mut road, ends[0], ends[1]);
        road.rebuild_adjacency_list();
        lanes.rebuild(&mut road);
        let mut made = if asked_between { lanes.take_new_streets() } else { Default::default() };
        lanes.rebuild(&mut build_t_junction().0);
        made.extend(lanes.take_new_streets());
        made
    };
    assert_eq!(made(false), made(true));
    assert_eq!(made(true).len(), 2 + 6, "the road's two streets and the junction's six");
}

/// Returns the IDs of vehicle connection lanes from `inbound_edge` (arriving at `junction_node`)
/// that lead to `outbound_edge` (departing from `junction_node`).
fn vehicle_conns_for_turn(
    lanes: &LaneSystem,
    graph: &RegionGraph,
    junction_node: u32,
    inbound_edge: usize,
    outbound_edge: usize,
) -> Vec<usize> {
    // Find the inbound road lane(s) for this edge at the junction.
    let Some(edge_lane_ids) = lanes.edge_lanes.get(&inbound_edge) else {
        return vec![];
    };
    let edge = graph.edge(inbound_edge);
    let is_fwd_arriving = edge.end_node == junction_node;

    let mut result = Vec::new();
    for &lid in edge_lane_ids {
        let lane = &lanes.lanes[lid];
        if lane.lane_type != LaneType::Vehicle {
            continue;
        }
        if lane.is_fwd != is_fwd_arriving {
            continue;
        }
        // Walk next_lanes: each is a connection lane whose next_lanes[0] is the outbound road lane.
        for &conn_id in &lane.next_lanes {
            let conn = &lanes.lanes[conn_id];
            if conn.edge_id != usize::MAX {
                continue;
            } // must be a connection lane
            if let Some(&out_road) = conn.next_lanes.first()
                && lanes.lanes[out_road].edge_id == outbound_edge
            {
                result.push(conn_id);
            }
        }
    }
    result
}

fn vehicle_routes_for_turn(
    lanes: &LaneSystem,
    graph: &RegionGraph,
    junction_node: u32,
    inbound_edge: usize,
    outbound_edge: usize,
) -> Vec<usize> {
    let Some(edge_lane_ids) = lanes.edge_lanes.get(&inbound_edge) else {
        return vec![];
    };
    let edge = graph.edge(inbound_edge);
    let is_fwd_arriving = edge.end_node == junction_node;

    let mut result = Vec::new();
    for &lid in edge_lane_ids {
        let lane = &lanes.lanes[lid];
        if lane.lane_type != LaneType::Vehicle || lane.is_fwd != is_fwd_arriving {
            continue;
        }
        for &next_lane_id in &lane.next_lanes {
            let Some(next_lane) = lanes.lanes.get(next_lane_id) else {
                continue;
            };
            if next_lane.lane_type != LaneType::Vehicle {
                continue;
            }
            if next_lane.edge_id == outbound_edge {
                result.push(next_lane_id);
                continue;
            }
            if next_lane.edge_id == usize::MAX
                && next_lane.next_lanes.first().is_some_and(|&target_lane_id| {
                    lanes
                        .lanes
                        .get(target_lane_id)
                        .is_some_and(|target_lane| target_lane.edge_id == outbound_edge)
                })
            {
                result.push(next_lane_id);
            }
        }
    }
    result
}

fn vehicle_lane_on_edge(lanes: &LaneSystem, edge_id: usize, is_fwd: bool) -> usize {
    lanes.edge_lanes[&edge_id]
        .iter()
        .copied()
        .find(|&lane_id| {
            let lane = &lanes.lanes[lane_id];
            lane.lane_type == LaneType::Vehicle && lane.is_fwd == is_fwd
        })
        .expect("vehicle lane")
}

fn max_polyline_segment_m(points: &[Vector3]) -> f32 {
    points
        .windows(2)
        .map(|window| window[0].distance_to(window[1]))
        .fold(0.0_f32, f32::max)
}

#[test]
fn test_vehicle_pass_through_split_uses_direct_lane_link() {
    let mut graph = RegionGraph::new();
    let n_west = graph.add_node(Vector3::new(-100.0, 0.0, 0.0), NodeType::Junction);
    let n_center = graph.add_node(Vector3::ZERO, NodeType::Junction);
    let n_east = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);

    let west_edge = add_road_edge(&mut graph, n_west, n_center);
    let east_edge = add_road_edge(&mut graph, n_center, n_east);
    graph.rebuild_adjacency_list();
    graph.rebuild_intersection_clips();

    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);

    let inbound_lane = vehicle_lane_on_edge(&lanes, west_edge, true);
    let outbound_lane = vehicle_lane_on_edge(&lanes, east_edge, true);
    assert!(
        lanes.lanes[inbound_lane]
            .next_lanes
            .contains(&outbound_lane),
        "pass-through split should link directly to the next road lane"
    );
    assert!(
        lanes
            .node_lanes
            .get(&(n_center as usize))
            .is_none_or(|node_lanes| {
                node_lanes
                    .iter()
                    .all(|&lane_id| lanes.lanes[lane_id].lane_type != LaneType::Vehicle)
            }),
        "pass-through split should not create zero-length vehicle connector lanes"
    );
}

#[test]
fn test_vehicle_pass_through_at_a_slight_bend_never_runs_backwards() {
    // A 4.6 degree bend: on its inside the offset lanes overlap, so the outgoing lane starts
    // behind the incoming lane's end.
    let mut graph = RegionGraph::new();
    let n_west = graph.add_node(Vector3::new(-100.0, 0.0, 0.0), NodeType::Junction);
    let n_center = graph.add_node(Vector3::ZERO, NodeType::Junction);
    let n_east = graph.add_node(Vector3::new(100.0, 0.0, 8.0), NodeType::Junction);
    let west_edge = add_road_edge(&mut graph, n_west, n_center);
    let east_edge = add_road_edge(&mut graph, n_center, n_east);
    graph.rebuild_adjacency_list();
    graph.rebuild_intersection_clips();
    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);

    for (from, to) in [
        (
            vehicle_lane_on_edge(&lanes, west_edge, true),
            vehicle_lane_on_edge(&lanes, east_edge, true),
        ),
        (
            vehicle_lane_on_edge(&lanes, east_edge, false),
            vehicle_lane_on_edge(&lanes, west_edge, false),
        ),
    ] {
        let route = lanes.lanes[from]
            .next_lanes
            .iter()
            .copied()
            .find(|&next| next == to || lanes.lanes[next].next_lanes.first() == Some(&to))
            .expect("cars drive on through the bend");
        let travel = *lanes.lanes[from].geometry.last().unwrap()
            - lanes.lanes[from].geometry[lanes.lanes[from].geometry.len() - 2];
        for step in lanes.lanes[route].geometry.windows(2) {
            let d = step[1] - step[0];
            assert!(
                d.x * travel.x + d.z * travel.z >= 0.0,
                "lane {route} runs backwards"
            );
        }
    }
}

#[test]
fn test_explicit_degree_two_vehicle_connection_uses_connector_span() {
    let mut graph = RegionGraph::new();
    let n_west = graph.add_node(Vector3::new(-100.0, 0.0, 0.0), NodeType::Junction);
    let n_center = graph.add_node(Vector3::ZERO, NodeType::Junction);
    let n_east = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);

    let west_edge = add_road_edge(&mut graph, n_west, n_center);
    let east_edge = add_road_edge(&mut graph, n_center, n_east);
    graph.add_lane_connection(n_center, west_edge, 0, east_edge, 0);
    graph.rebuild_adjacency_list();
    graph.rebuild_intersection_clips();

    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);

    let inbound_lane = vehicle_lane_on_edge(&lanes, west_edge, true);
    let outbound_lane = vehicle_lane_on_edge(&lanes, east_edge, true);
    assert!(
        !lanes.lanes[inbound_lane]
            .next_lanes
            .contains(&outbound_lane),
        "user-authored vehicle connections must keep connector semantics"
    );

    let conns = vehicle_conns_for_turn(&lanes, &graph, n_center, west_edge, east_edge);
    assert_eq!(conns.len(), 1);
    let conn = &lanes.lanes[conns[0]];
    // The lane ends meet at this pass-through node, so the connector is as long as their chord:
    // a junction-span connector here looped forward and back to the same point (`TRAFFIC-12`).
    let chord = conn.geometry[0].distance_to(*conn.geometry.last().unwrap());
    assert!(
        conn.length <= chord + 1.0e-3,
        "explicit degree-two connector loops: {:.2} m over a {chord:.2} m chord",
        conn.length
    );
    assert!(
        conn.geometry.windows(2).all(|p| p[1].x >= p[0].x),
        "explicit straight connector must advance instead of looping backwards"
    );
    assert!(
        max_polyline_segment_m(&conn.geometry) <= 1.0 + 1.0e-4,
        "explicit degree-two connector segment too long"
    );
}

#[test]
fn test_vehicle_direct_pass_through_skips_true_junctions() {
    let (mut graph, n_jct, e_w, e_e, _e_n) = build_t_junction();
    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);

    let inbound_lane = vehicle_lane_on_edge(&lanes, e_w, true);
    let outbound_lane = vehicle_lane_on_edge(&lanes, e_e, true);
    assert!(
        !lanes.lanes[inbound_lane]
            .next_lanes
            .contains(&outbound_lane),
        "true junctions must not bypass vehicle connector semantics"
    );

    let conns = vehicle_conns_for_turn(&lanes, &graph, n_jct, e_w, e_e);
    assert_eq!(
        conns.len(),
        1,
        "open true junctions should still create an explicit vehicle connector"
    );
}

#[test]
fn test_asymmetric_t_junction_vehicle_connectors_use_junction_span() {
    let mut graph = RegionGraph::new();
    let n_west = graph.add_node(Vector3::new(-100.0, 0.0, 0.0), NodeType::Junction);
    let n_jct = graph.add_node(Vector3::ZERO, NodeType::Junction);
    let n_north = graph.add_node(Vector3::new(0.0, 0.0, -100.0), NodeType::Junction);
    let n_south = graph.add_node(Vector3::new(0.0, 0.0, 100.0), NodeType::Junction);

    let add_edge =
        |graph: &mut RegionGraph, start_node: u32, end_node: u32, fwd_lanes: u8, bkw_lanes: u8| {
            let p0 = graph.nodes[start_node as usize].pos;
            let p1 = graph.nodes[end_node as usize].pos;
            graph.add_edge(Edge {
                sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
                parking: Default::default(),
                start_node,
                end_node,
                primary_type: TransitType::Road,
                allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
                class: EdgeClass::Standard,
                width: ((fwd_lanes + bkw_lanes) as f32 * crate::config::LANE_WIDTH).max(2.0),
                fwd_lanes,
                bkw_lanes,
                speed_limit: 50.0,
                base_cost: 1.0,
                physical_length: p0.distance_to(p1),
                start_clip: 0.0,
                end_clip: 0.0,
                geometry: vec![p0, p1],
                physical_geometry: vec![p0, p1],
                deleted: false,
                no_building_spawn: false,
                no_street_lights: false,
                gravel: false,
                vehicle_frontage_access:
                    crate::simulation::network::types::VehicleFrontageAccess::BothSides,
                median: None,
                pocket: None,
                sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
                roundabout: None,
            })
        };

    let branch_edge = add_edge(&mut graph, n_west, n_jct, 1, 1);
    let _north_edge = add_edge(&mut graph, n_jct, n_north, 2, 2);
    let south_edge = add_edge(&mut graph, n_jct, n_south, 2, 2);
    graph.rebuild_adjacency_list();
    graph.rebuild_intersection_clips();

    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);

    let conns = vehicle_conns_for_turn(&lanes, &graph, n_jct, branch_edge, south_edge);
    assert!(
        !conns.is_empty(),
        "branch-to-arterial turn should create vehicle connector lanes"
    );

    let min_len = conns
        .iter()
        .map(|&conn_id| lanes.lanes[conn_id].length)
        .fold(f32::INFINITY, f32::min);
    assert!(
        min_len >= 12.0,
        "asymmetric true-junction connector is too short: {min_len:.2} m"
    );

    let max_segment = conns
        .iter()
        .map(|&conn_id| max_polyline_segment_m(&lanes.lanes[conn_id].geometry))
        .fold(0.0_f32, f32::max);
    assert!(
        max_segment <= 1.0 + 1.0e-4,
        "asymmetric true-junction connector segment too long: {max_segment:.2} m"
    );
}

#[test]
fn test_vehicle_turn_connection_uses_dense_curve_geometry() {
    let (mut graph, n_jct, e_w, _e_e, e_n) = build_t_junction();
    graph.rebuild_intersection_clips();
    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);

    let conns = vehicle_conns_for_turn(&lanes, &graph, n_jct, e_w, e_n);
    assert_eq!(conns.len(), 1);

    let conn = &lanes.lanes[conns[0]];
    assert_eq!(conn.edge_id, usize::MAX);
    assert_eq!(conn.lane_type, LaneType::Vehicle);
    assert!(
        conn.geometry.len() >= 9,
        "vehicle turn connector should be densely sampled, got {} points",
        conn.geometry.len()
    );

    let max_segment = max_polyline_segment_m(&conn.geometry);
    assert!(
        max_segment <= 1.0 + 1.0e-4,
        "vehicle turn connector segment too long: {max_segment:.2} m"
    );
}

/// With no connections configured at a T-junction, every inbound arm should be able
/// to reach every other arm (open-junction fallback).
#[test]
fn test_open_junction_allows_all_turns() {
    let (mut graph, n_jct, e_w, e_e, e_n) = build_t_junction();
    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);

    // west→east, west→north, east→west, east→north, north→west, north→east
    let pairs = [
        (e_w, e_e),
        (e_w, e_n),
        (e_e, e_w),
        (e_e, e_n),
        (e_n, e_w),
        (e_n, e_e),
    ];
    for (from, to) in pairs {
        let conns = vehicle_routes_for_turn(&lanes, &graph, n_jct, from, to);
        assert!(
            !conns.is_empty(),
            "Open junction: expected connection from edge {} to edge {}",
            from,
            to
        );
    }
}

/// Once at least one user vehicle connection is set, the junction enters whitelist mode.
/// Only explicitly-connected turns get a connection lane; all others are blocked.
#[test]
fn test_whitelist_blocks_unset_turns() {
    let (mut graph, n_jct, e_w, e_e, e_n) = build_t_junction();

    // User sets: west-arm inbound → east-arm outbound only (straight through).
    // Edge e_w arrives at n_jct via its forward lane (start=n_west, end=n_jct).
    graph.add_lane_connection(n_jct, e_w, 0, e_e, 0);

    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);

    // The explicitly-connected turn must exist.
    let w_to_e = vehicle_routes_for_turn(&lanes, &graph, n_jct, e_w, e_e);
    assert!(
        !w_to_e.is_empty(),
        "west→east must be routable (explicit connection)"
    );

    // Right turn (west→north) must be blocked.
    let w_to_n = vehicle_routes_for_turn(&lanes, &graph, n_jct, e_w, e_n);
    assert!(
        w_to_n.is_empty(),
        "west→north must be blocked (no connection set)"
    );

    // Global whitelist: any connection on the node blocks all unspecified turns.
    let e_to_n = vehicle_routes_for_turn(&lanes, &graph, n_jct, e_e, e_n);
    assert!(
        e_to_n.is_empty(),
        "east→north must be blocked (global whitelist active)"
    );

    let n_to_e = vehicle_routes_for_turn(&lanes, &graph, n_jct, e_n, e_e);
    assert!(
        n_to_e.is_empty(),
        "north→east must be blocked (global whitelist active)"
    );
}

/// Incremental rebuild must honour the same whitelist semantics as a full rebuild.
#[test]
fn test_incremental_whitelist_matches_full_rebuild() {
    let (mut graph, n_jct, e_w, e_e, e_n) = build_t_junction();
    graph.add_lane_connection(n_jct, e_w, 0, e_e, 0);

    // Full rebuild reference.
    let mut lanes_full = LaneSystem::new();
    lanes_full.rebuild(&mut graph);
    let full_w_e = vehicle_routes_for_turn(&lanes_full, &graph, n_jct, e_w, e_e).len();
    let full_w_n = vehicle_routes_for_turn(&lanes_full, &graph, n_jct, e_w, e_n).len();

    // Incremental rebuild on all edges touching the junction.
    let mut lanes_inc = LaneSystem::new();
    lanes_inc.rebuild(&mut graph); // baseline
    let affected: HashSet<usize> = graph.node_adjacency(n_jct).iter().copied().collect();
    lanes_inc.rebuild_edges_incremental(&mut graph, &affected);

    let inc_w_e = vehicle_routes_for_turn(&lanes_inc, &graph, n_jct, e_w, e_e).len();
    let inc_w_n = vehicle_routes_for_turn(&lanes_inc, &graph, n_jct, e_w, e_n).len();

    assert_eq!(
        inc_w_e, full_w_e,
        "incremental and full rebuild must agree on west→east"
    );
    assert_eq!(
        inc_w_n, full_w_n,
        "incremental and full rebuild must agree on west→north"
    );
    assert_eq!(
        inc_w_n, 0,
        "west→north must be blocked after incremental rebuild too"
    );
}

/// The metres a route on foot counts are those of the lanes built, whichever rebuild built them.
#[test]
fn foot_metres_are_the_same_after_an_incremental_rebuild() {
    let (mut graph, n_jct, e_w, e_e, e_n) = build_t_junction();
    let edges = [e_w, e_e, e_n];
    let read = |graph: &RegionGraph| edges.map(|edge| graph.foot_metres(edge));
    let unbuilt = read(&graph);
    for (edge, metres) in edges.into_iter().zip(unbuilt) {
        assert_eq!(metres.lane_m, graph.edge(edge).physical_length);
        assert_eq!(metres.junction_m, [0.0; 2]);
    }
    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);
    let full = read(&graph);
    for edge in edges {
        let at_junction = graph.foot_junction_m(edge, n_jct);
        assert!((1.0..60.0).contains(&at_junction), "{edge}: {at_junction} m");
        let far = graph.edge(edge).start_node ^ graph.edge(edge).end_node ^ n_jct;
        assert_eq!(graph.foot_junction_m(edge, far), 0.0, "{edge}: a dead end");
    }
    for changed in edges {
        lanes.rebuild_edges_incremental(&mut graph, &HashSet::from([changed]));
        assert_eq!(read(&graph), full, "after {changed}");
    }
}

fn add_road_edge(graph: &mut RegionGraph, s: u32, e: u32) -> usize {
    let p0 = graph.nodes[s as usize].pos;
    let p1 = graph.nodes[e as usize].pos;
    graph.add_edge(Edge {
        sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
        parking: Default::default(),
        start_node: s,
        end_node: e,
        primary_type: TransitType::Road,
        allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
        class: EdgeClass::Standard,
        width: 7.0,
        fwd_lanes: 1,
        bkw_lanes: 1,
        speed_limit: 50.0,
        base_cost: 1.0,
        physical_length: p0.distance_to(p1),
        start_clip: 0.0,
        end_clip: 0.0,
        geometry: vec![p0, p1],
        physical_geometry: vec![p0, p1],
        deleted: false,
        no_building_spawn: false,
        no_street_lights: false,
        gravel: false,
        vehicle_frontage_access:
            crate::simulation::network::types::VehicleFrontageAccess::BothSides,
        median: None,
        pocket: None,
        sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
        roundabout: None,
    })
}

#[test]
fn test_incremental_rebuild_new_edge_gets_lanes() {
    let mut graph = RegionGraph::new();
    let na = graph.add_node(Vector3::new(0.0, 0.0, 0.0), NodeType::Junction);
    let nb = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);
    let nc = graph.add_node(Vector3::new(50.0, 0.0, -100.0), NodeType::Junction);
    let e0 = add_road_edge(&mut graph, na, nb);
    graph.rebuild_adjacency_list();
    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);
    let e1 = add_road_edge(&mut graph, nb, nc);
    graph.rebuild_adjacency_list();
    let mut affected = HashSet::new();
    affected.insert(e1);
    lanes.rebuild_edges_incremental(&mut graph, &affected);
    assert!(lanes.edge_lanes.contains_key(&e1));
    let physical_e1 = lanes.edge_lanes[&e1]
        .iter()
        .filter(|&&id| lanes.lanes[id].edge_id != usize::MAX)
        .count();
    assert_eq!(physical_e1, 6);
    assert!(lanes.edge_lanes.contains_key(&e0));
}

fn lane_rebuild_frontier() -> (RegionGraph, usize, usize, usize) {
    let mut graph = RegionGraph::new();
    let center = graph.add_node(Vector3::ZERO, NodeType::Junction);
    let east = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);
    let south = graph.add_node(Vector3::new(0.0, 0.0, -100.0), NodeType::Junction);
    let farther_south = graph.add_node(Vector3::new(0.0, 0.0, -200.0), NodeType::Junction);
    let changed_edge = add_road_edge(&mut graph, center, east);
    let expanded_edge = add_road_edge(&mut graph, center, south);
    let preserved_edge = add_road_edge(&mut graph, south, farther_south);
    graph.rebuild_adjacency_list();
    graph.rebuild_intersection_clips();
    (graph, changed_edge, expanded_edge, preserved_edge)
}

#[test]
fn incremental_rebuild_repairs_connectors_at_expanded_edge_far_end() {
    let (mut graph, changed_edge, expanded_edge, preserved_edge) = lane_rebuild_frontier();
    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);
    let old_expanded_lanes = lanes.edge_lanes[&expanded_edge].clone();
    let preserved_inbound = lanes.edge_lanes[&preserved_edge]
        .iter()
        .copied()
        .find(|&lane_id| {
            let lane = &lanes.lanes[lane_id];
            lane.lane_type == LaneType::Foot && !lane.is_fwd && lane.lane_idx == -100
        })
        .expect("preserved edge must have an inbound sidewalk lane");
    let preserved_outbound = lanes.edge_lanes[&preserved_edge]
        .iter()
        .copied()
        .find(|&lane_id| {
            let lane = &lanes.lanes[lane_id];
            lane.lane_type == LaneType::Foot && lane.is_fwd && lane.lane_idx == -100
        })
        .expect("preserved edge must have an outbound sidewalk lane");
    let remote_connections = lanes.lanes[preserved_outbound].next_lanes.clone();
    assert!(!remote_connections.is_empty());
    let center = graph.edge(changed_edge).start_node as usize;
    let old_center_connectors = lanes.node_lanes[&center].clone();
    assert!(
        old_center_connectors
            .iter()
            .any(|&lane_id| lanes.crosswalk(lane_id).is_some())
    );
    // Every lane the rebuild replaces is marked; a rebuilt lane starts unmarked.
    let replaced: HashSet<usize> = old_center_connectors
        .iter()
        .chain(&old_expanded_lanes)
        .copied()
        .collect();
    let identities = lanes.lane_identities(&replaced);
    for &lane_id in &replaced {
        lanes.lanes[lane_id].frontage_delay_penalty_s = 1.0;
    }

    lanes.rebuild_edges_incremental(&mut graph, &HashSet::from([changed_edge]));

    // A rebuilt lane takes the id of the retired lane with its identity (`PERF-28`); the
    // others are tombstones.
    let rebuilt = lanes.lane_identities(&replaced);
    for lane_id in old_center_connectors {
        let lane = &lanes.lanes[lane_id];
        if let Some(identity) = rebuilt.get(&lane_id) {
            assert_eq!(Some(identity), identities.get(&lane_id), "connector {lane_id}");
            assert_eq!(lane.frontage_delay_penalty_s, 0.0, "connector {lane_id} rebuilt");
            continue;
        }
        assert!(
            lane.geometry.capacity() == 0
                && lane.cum_dist.capacity() == 0
                && lane.next_lanes.is_empty()
                && lanes.crosswalk(lane_id).is_none(),
            "a tombstoned connector must free its buffers and drop its crossing"
        );
    }

    assert_eq!(
        lanes.lanes[preserved_outbound].next_lanes, remote_connections,
        "the unedited far-end junction must retain its outgoing connections"
    );
    let current_expanded_lanes = &lanes.edge_lanes[&expanded_edge];
    assert!(
        current_expanded_lanes
            .iter()
            .all(|&lane_id| lanes.lanes[lane_id].frontage_delay_penalty_s == 0.0),
        "the incident arm must be part of the physical-lane rebuild closure"
    );
    // Its lanes are rebuilt unchanged, so they keep their ids (`PERF-28`).
    assert_eq!(current_expanded_lanes, &old_expanded_lanes);
    let expanded_target = lanes.lanes[preserved_inbound]
        .next_lanes
        .iter()
        .filter_map(|&connector_id| lanes.lanes[connector_id].next_lanes.first().copied())
        .find(|&target_lane_id| lanes.lanes[target_lane_id].edge_id == expanded_edge)
        .expect("far-end connector must still reach the expanded edge");
    assert!(
        current_expanded_lanes.contains(&expanded_target),
        "far-end connector must target the rebuilt physical lane, not its orphan"
    );
    let changed_target = lanes.lanes[expanded_target]
        .next_lanes
        .iter()
        .filter_map(|&connector_id| lanes.lanes[connector_id].next_lanes.first().copied())
        .find(|&target_lane_id| lanes.lanes[target_lane_id].edge_id == changed_edge)
        .expect("rebuilt sidewalk must continue through the changed junction");
    assert!(
        lanes.edge_lanes[&changed_edge].contains(&changed_target),
        "changed-junction connector must target the current physical lane"
    );
}

#[test]
fn incremental_rebuild_assigns_repeatable_lane_and_connector_ids() {
    let (graph, center, west, _, _) = build_t_junction();
    let mut expected = None;
    for _ in 0..32 {
        let mut graph = graph.clone();
        let mut lanes = LaneSystem::new();
        lanes.rebuild(&mut graph);
        lanes.rebuild_edges_incremental(&mut graph, &HashSet::from([west]));
        assert!(lanes.node_lanes.contains_key(&(center as usize)));
        let product: Vec<_> = lanes
            .lanes
            .iter()
            .map(|lane| {
                (
                    lane.edge_id,
                    lane.is_fwd,
                    lane.lane_idx,
                    lane.node_id,
                    lane.next_lanes.clone(),
                )
            })
            .collect();
        if let Some(expected) = &expected {
            assert_eq!(
                &product, expected,
                "identical edits must assign identical lane IDs"
            );
        } else {
            expected = Some(product);
        }
    }
}

#[test]
fn test_incremental_rebuild_preserves_unaffected_lane_ids() {
    let mut graph = RegionGraph::new();
    let na = graph.add_node(Vector3::new(0.0, 0.0, 0.0), NodeType::Junction);
    let nb = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);
    let nc = graph.add_node(Vector3::new(50.0, 0.0, -100.0), NodeType::Junction);
    let nd = graph.add_node(Vector3::new(0.0, 0.0, 500.0), NodeType::Junction);
    let ne = graph.add_node(Vector3::new(100.0, 0.0, 500.0), NodeType::Junction);
    let _e0 = add_road_edge(&mut graph, na, nb);
    let e_far = add_road_edge(&mut graph, nd, ne);
    graph.rebuild_adjacency_list();
    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);
    let far_ids_before: Vec<usize> = lanes.edge_lanes[&e_far].clone();
    let e1 = add_road_edge(&mut graph, nb, nc);
    graph.rebuild_adjacency_list();
    let mut affected = HashSet::new();
    affected.insert(e1);
    lanes.rebuild_edges_incremental(&mut graph, &affected);
    assert_eq!(lanes.edge_lanes[&e_far], far_ids_before);
}

#[test]
fn test_incremental_rebuild_connection_lanes_exist_at_junction() {
    let mut graph = RegionGraph::new();
    let na = graph.add_node(Vector3::new(0.0, 0.0, 0.0), NodeType::Junction);
    let nb = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);
    let nc = graph.add_node(Vector3::new(100.0, 0.0, -100.0), NodeType::Junction);
    let e0 = add_road_edge(&mut graph, na, nb);
    graph.rebuild_adjacency_list();
    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);
    let e1 = add_road_edge(&mut graph, nb, nc);
    graph.rebuild_adjacency_list();
    let mut affected = HashSet::new();
    affected.insert(e1);
    lanes.rebuild_edges_incremental(&mut graph, &affected);
    let has_vehicle_conn = lanes.lanes.iter().any(|l| {
        l.edge_id == usize::MAX && l.lane_type == LaneType::Vehicle && !l.next_lanes.is_empty() && {
            let target_edge = lanes.lanes[l.next_lanes[0]].edge_id;
            target_edge == e0 || target_edge == e1
        }
    });
    let e0_lane_has_conns = lanes.edge_lanes[&e0]
        .iter()
        .any(|&lid| !lanes.lanes[lid].next_lanes.is_empty());
    assert!(has_vehicle_conn);
    assert!(e0_lane_has_conns);
}

mod crossings;
mod footpaths;
mod rebuild_benchmark;

#[test]
fn asymmetric_sidewalk_lanes_reach_their_own_crossing_ends() {
    use crate::simulation::network::graph::SidewalkWidths;
    use crate::simulation::network::roadbed::{ArmKey, EdgeEnd, NodeWalkways, fixtures};
    let mut graph = fixtures::t_junction(false);
    graph.edge_mut(1).sidewalk_widths = SidewalkWidths::new(4.0, 1.5).unwrap();
    fixtures::finalize(&mut graph);
    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);
    let walkways = NodeWalkways::collect(&graph, 0).unwrap();
    let arm = ArmKey {
        edge: 1,
        end: EdgeEnd::Start,
    };
    let (_, kerbs) = walkways.crossings().find(|(key, _)| *key == arm).unwrap();
    // The zebra's edges are still the two 3.5 m kerbs. The sidewalk lanes
    // meet it midway across their bands at 3.5 + 4 / 2 and 3.5 + 1.5 / 2 m.
    assert!(kerbs.iter().all(|point| (point.z.abs() - 3.5).abs() < 1e-5));
    for (positive, expected) in [(false, -5.5), (true, 4.25)] {
        let mouth = walkways.sidewalk_end(arm, positive).unwrap();
        assert!((mouth.point.z - f64::from(expected)).abs() < 1e-5);
        let lane_idx = if positive == crate::config::DRIVE_ON_LEFT {
            100
        } else {
            -100
        };
        for &id in &lanes.edge_lanes[&1] {
            let lane = &lanes.lanes[id];
            if lane.lane_idx == lane_idx {
                assert!(
                    lane.geometry
                        .iter()
                        .all(|point| (point.z - expected).abs() < 1e-5)
                );
            }
        }
    }
}
