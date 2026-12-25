// SPDX-License-Identifier: GPL-3.0-or-later

//! Isolated roadbed span- and node-piece build and publish costs (`ROAD-68-B`, `ROAD-68-C`).
//!
//! Span cases are one edge between two terminal nodes: `build` measures sections, mesh, outer
//! chains, triangle grid and chunk footprint for one span; `publish` adds the dirty-closure
//! compile and chunk-index update for that span inside a T junction. The target is a 100 m span
//! in 0.05 ms.
//!
//! Junction cases (`roadbed_junction`) build one node piece from the graph: arms, layout, plane,
//! mouth sections, core CDT, strips, curb faces, chains, grid and footprint. Arms are 100 m
//! two-lane roads with sidewalks and crosswalks, 12 m knots, on a 2.5% slope. Targets: a
//! four-way in 0.1 ms and a six-way in 0.3 ms. `build/t_footpath` adds an 80 m footpath in one
//! of the T's corners, at sidewalk height (D5). `build/transition_right_pocket` is a right turn
//! pocket's laid-out lane transition on a 2+2 road (`ROAD-95`), `_divided` the same on a 5 m
//! grass median, which its piece carries through (round R5b1a); `build/transition_left_pocket`
//! a left pocket's on the undivided 2+2 road (round R5c1). `publish/t_closure` marks a T's
//! node dirty and compiles its closure: the node piece and its three incident spans.

use criterion::{BenchmarkId, Criterion, black_box, criterion_group, criterion_main};
use godot::prelude::Vector3;
use metrum_rise::simulation::network::graph::{Edge, RegionGraph, RoadMedian, RoadPocket};
use metrum_rise::simulation::network::roadbed::{CURB_STEP_HEIGHT_M, EdgeEnd, RoadbedSystem};
use metrum_rise::simulation::network::types::{
    EdgeClass, NodeType, TransitFlags, TransitType, VehicleFrontageAccess,
};
use std::time::Duration;

const SLOPE: f32 = 0.025;
// Physical knots every 12 m, the profile solver's sample spacing.
const KNOT_SPACING_M: f32 = 12.0;
const RENDER_CHUNK_SPAN_M: f32 = 512.0;

#[derive(Clone, Copy)]
enum Shape {
    Straight,
    // A circular arc turning 90 degrees over the span.
    Curved,
}

struct Case {
    name: &'static str,
    length_m: f32,
    shape: Shape,
    edge: fn(Edge) -> Edge,
}

fn standard(edge: Edge) -> Edge {
    edge
}

fn four_lane(mut edge: Edge) -> Edge {
    edge.width = 14.0;
    edge.fwd_lanes = 2;
    edge.bkw_lanes = 2;
    edge
}

fn rural(mut edge: Edge) -> Edge {
    edge.allowed_types = TransitFlags::CAR;
    edge.sidewalks = metrum_rise::simulation::network::graph::SidewalkSides::NONE;
    edge
}

fn footpath(mut edge: Edge) -> Edge {
    edge.primary_type = TransitType::Foot;
    edge.allowed_types = TransitFlags::FOOT;
    edge.sidewalks = metrum_rise::simulation::network::graph::SidewalkSides::NONE;
    edge.width = 2.5;
    edge.fwd_lanes = 0;
    edge.bkw_lanes = 0;
    edge
}

fn bridge(mut edge: Edge) -> Edge {
    edge.class = EdgeClass::Bridge;
    edge
}

// A 2+2 road with a 4 m kerbed grass median (`ROAD-80`): a nose at each end.
fn divided(edge: Edge) -> Edge {
    let mut edge = four_lane(edge);
    edge.median = RoadMedian::from_tool(2, 4.0).unwrap();
    edge.width = 18.0;
    edge
}

// A 2+2 road with a 5 m kerbed grass median, wide enough for a left pocket (`ROAD-95`).
fn divided_5m(edge: Edge) -> Edge {
    let mut edge = four_lane(edge);
    edge.median = RoadMedian::from_tool(2, 5.0).unwrap();
    edge.width = 19.0;
    edge
}

const CASES: [Case; 9] = [
    Case {
        name: "span_25m",
        length_m: 25.0,
        shape: Shape::Straight,
        edge: standard,
    },
    Case {
        name: "span_100m",
        length_m: 100.0,
        shape: Shape::Straight,
        edge: standard,
    },
    Case {
        name: "span_400m",
        length_m: 400.0,
        shape: Shape::Straight,
        edge: standard,
    },
    Case {
        name: "span_100m_curved",
        length_m: 100.0,
        shape: Shape::Curved,
        edge: standard,
    },
    Case {
        name: "span_100m_four_lane",
        length_m: 100.0,
        shape: Shape::Straight,
        edge: four_lane,
    },
    Case {
        name: "span_100m_rural",
        length_m: 100.0,
        shape: Shape::Straight,
        edge: rural,
    },
    Case {
        name: "span_100m_footpath",
        length_m: 100.0,
        shape: Shape::Straight,
        edge: footpath,
    },
    Case {
        name: "span_100m_bridge",
        length_m: 100.0,
        shape: Shape::Straight,
        edge: bridge,
    },
    Case {
        name: "span_100m_divided",
        length_m: 100.0,
        shape: Shape::Straight,
        edge: divided,
    },
];

fn centerline(length_m: f32, shape: Shape, origin: (f32, f32)) -> Vec<Vector3> {
    let count = (length_m / KNOT_SPACING_M).ceil().max(1.0) as usize;
    (0..=count)
        .map(|i| {
            let s = length_m * i as f32 / count as f32;
            let (x, z) = match shape {
                Shape::Straight => (s, 0.0),
                Shape::Curved => {
                    let radius = length_m / std::f32::consts::FRAC_PI_2;
                    let angle = s / radius;
                    (radius * angle.sin(), radius * (1.0 - angle.cos()))
                }
            };
            let (x, z) = (origin.0 + x, origin.1 + z);
            Vector3::new(x, SLOPE * x, z)
        })
        .collect()
}

fn edge_through(start_node: u32, end_node: u32, points: Vec<Vector3>) -> Edge {
    let length = points
        .windows(2)
        .map(|segment| segment[0].distance_to(segment[1]))
        .sum();
    Edge {
        start_node,
        end_node,
        primary_type: TransitType::Road,
        allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
        class: EdgeClass::Standard,
        width: 7.0,
        fwd_lanes: 1,
        bkw_lanes: 1,
        speed_limit: 50.0 / 3.6,
        base_cost: 0.0,
        physical_length: length,
        start_clip: 0.0,
        end_clip: 0.0,
        geometry: points.clone(),
        physical_geometry: points,
        deleted: false,
        no_building_spawn: false,
        no_street_lights: false,
        gravel: false,
        vehicle_frontage_access: VehicleFrontageAccess::BothSides,
        median: None,
        parking: Default::default(),
        pocket: None,
        sidewalks: metrum_rise::simulation::network::graph::SidewalkSides::BOTH,
        sidewalk_widths: Default::default(),
        roundabout: None,
    }
}

fn add_edge(graph: &mut RegionGraph, points: Vec<Vector3>, edge: fn(Edge) -> Edge) -> usize {
    let start = graph.add_node(points[0], NodeType::Junction);
    let end = graph.add_node(points[points.len() - 1], NodeType::Junction);
    graph.add_edge(edge(edge_through(start, end, points)))
}

fn bench_roadbed_span(c: &mut Criterion) {
    let mut group = c.benchmark_group("roadbed_span");
    group.sample_size(200);
    group.warm_up_time(Duration::from_secs(2));
    group.measurement_time(Duration::from_secs(4));
    let roadbed = RoadbedSystem::new(RENDER_CHUNK_SPAN_M);
    for case in &CASES {
        let mut graph = RegionGraph::new();
        let edge = add_edge(
            &mut graph,
            centerline(case.length_m, case.shape, (10.0, 20.0)),
            case.edge,
        );
        let piece = roadbed.build_span_piece(&graph, edge).expect("span builds");
        assert!(piece.mesh().top_triangle_count() > 0);
        group.bench_function(BenchmarkId::new("build", case.name), |b| {
            b.iter(|| black_box(roadbed.build_span_piece(black_box(&graph), edge)))
        });
    }

    // A left turn pocket's 100 m span (`ROAD-95`, D3): a 2+2 road on a 5 m grass median runs
    // through a lane transition into the pocket edge, whose median narrows to 1.5 m over its
    // first 12 m (six more rows than `span_100m_divided`'s); a nose at its free end.
    let mut graph = RegionGraph::new();
    let (base, body) = (
        centerline(48.0, Shape::Straight, (10.0, 20.0)),
        centerline(100.0, Shape::Straight, (58.0, 20.0)),
    );
    let start = graph.add_node(base[0], NodeType::Junction);
    let transition = graph.add_node(body[0], NodeType::LaneTransition);
    let end = graph.add_node(body[body.len() - 1], NodeType::Junction);
    graph.add_edge(divided_5m(edge_through(start, transition, base)));
    let pocket = graph.add_edge(divided_5m(edge_through(transition, end, body)));
    graph.set_edge_pocket(
        pocket,
        Some(RoadPocket {
            end: EdgeEnd::End,
            left: true,
            right: false,
        }),
    );
    let piece = roadbed
        .build_span_piece(&graph, pocket)
        .expect("span builds");
    assert!(piece.mesh().top_triangle_count() > 0);
    assert_eq!(
        piece.start_mouth().profile.bands().len(),
        9,
        "the median continues through the transition"
    );
    group.bench_function(BenchmarkId::new("build", "span_100m_left_pocket"), |b| {
        b.iter(|| black_box(roadbed.build_span_piece(black_box(&graph), pocket)))
    });

    // Publish one 100 m arm of a T junction: closure, build, chunk index and generation.
    let mut graph = RegionGraph::new();
    let center = graph.add_node(Vector3::ZERO, NodeType::Junction);
    let mut arm = |points: Vec<Vector3>, at_start: bool| {
        let far = points[if at_start { points.len() - 1 } else { 0 }];
        let far = graph.add_node(far, NodeType::Junction);
        let (start, end) = if at_start {
            (center, far)
        } else {
            (far, center)
        };
        graph.add_edge(edge_through(start, end, points))
    };
    let east = arm(centerline(100.0, Shape::Straight, (0.0, 0.0)), true);
    arm(centerline(100.0, Shape::Straight, (-100.0, 0.0)), false);
    arm(
        (0..=8)
            .map(|i| Vector3::new(0.0, 0.0, 12.5 * i as f32))
            .collect(),
        true,
    );
    graph.rebuild_intersection_clips();
    let mut published = RoadbedSystem::new(RENDER_CHUNK_SPAN_M);
    published.compile_dirty(&graph);
    group.bench_function(BenchmarkId::new("publish", "span_100m_t_arm"), |b| {
        b.iter(|| {
            published.mark_edge_dirty(east);
            black_box(published.compile_dirty(black_box(&graph)))
        })
    });
    group.finish();
}

// A node at the origin with one 100 m arm per angle, each ending at a terminal; odd arms run into
// the node.
fn junction(angles_deg: &[f32]) -> RegionGraph {
    let mut graph = RegionGraph::new();
    let center = graph.add_node(Vector3::ZERO, NodeType::Junction);
    for (index, angle) in angles_deg.iter().enumerate() {
        let (sin, cos) = angle.to_radians().sin_cos();
        let mut points: Vec<Vector3> = (0..=9)
            .map(|i| {
                let s = 100.0 * i as f32 / 9.0;
                let (x, z) = (cos * s, sin * s);
                Vector3::new(x, SLOPE * x, z)
            })
            .collect();
        let far = graph.add_node(points[points.len() - 1], NodeType::Junction);
        let (start, end) = if index % 2 == 0 {
            (center, far)
        } else {
            points.reverse();
            (far, center)
        };
        graph.add_edge(edge_through(start, end, points));
    }
    graph.rebuild_intersection_clips();
    graph
}

fn bench_roadbed_junction(c: &mut Criterion) {
    let mut group = c.benchmark_group("roadbed_junction");
    group.sample_size(200);
    group.warm_up_time(Duration::from_secs(2));
    group.measurement_time(Duration::from_secs(4));
    let roadbed = RoadbedSystem::new(RENDER_CHUNK_SPAN_M);
    // The T with a footpath leaving its south-east corner, pinned at sidewalk height.
    let mut t_footpath = junction(&[0.0, 180.0, 270.0]);
    let (sin, cos) = 315_f32.to_radians().sin_cos();
    let points = (0..=4)
        .map(|i| {
            let (x, z) = (cos * 20.0 * i as f32, sin * 20.0 * i as f32);
            Vector3::new(x, SLOPE * x + CURB_STEP_HEIGHT_M, z)
        })
        .collect();
    let far = t_footpath.add_node(
        Vector3::new(cos * 80.0, 0.0, sin * 80.0),
        NodeType::Junction,
    );
    t_footpath.add_edge(footpath(edge_through(0, far, points)));
    t_footpath.rebuild_intersection_clips();
    let cases = [
        ("t", junction(&[0.0, 180.0, 270.0])),
        ("four_way", junction(&[0.0, 90.0, 180.0, 270.0])),
        (
            "six_way",
            junction(&[0.0, 60.0, 120.0, 180.0, 240.0, 300.0]),
        ),
        ("t_footpath", t_footpath),
    ];
    for (name, graph) in cases {
        let piece = roadbed.build_node_piece(&graph, 0).expect("node builds");
        assert!(piece.expect("node has a piece").mesh().top_triangle_count() > 0);
        group.bench_function(BenchmarkId::new("build", name), |b| {
            b.iter(|| black_box(roadbed.build_node_piece(black_box(&graph), 0)))
        });
    }
    // A right turn pocket's transition (`ROAD-95`): a 100 m base road into the transition node
    // 0 and a 100 m pocket edge on, undivided and on a 5 m grass median; and a left pocket's on
    // the undivided road, whose oncoming lanes and kerb move out by a lane (round R5c1).
    for (name, edge, divided, left) in [
        (
            "transition_right_pocket",
            four_lane as fn(Edge) -> Edge,
            false,
            false,
        ),
        ("transition_right_pocket_divided", divided_5m, true, false),
        ("transition_left_pocket", four_lane, false, true),
    ] {
        let mut graph = RegionGraph::new();
        let transition = graph.add_node(Vector3::ZERO, NodeType::LaneTransition);
        let (base, body) = (
            centerline(100.0, Shape::Straight, (-100.0, 0.0)),
            centerline(100.0, Shape::Straight, (0.0, 0.0)),
        );
        let start = graph.add_node(base[0], NodeType::Junction);
        let end = graph.add_node(body[body.len() - 1], NodeType::Junction);
        graph.add_edge(edge(edge_through(start, transition, base)));
        let pocket = graph.add_edge(edge(edge_through(transition, end, body)));
        graph.set_edge_pocket(
            pocket,
            Some(RoadPocket {
                end: EdgeEnd::End,
                left,
                right: !left,
            }),
        );
        graph.rebuild_intersection_clips();
        let piece = roadbed
            .build_node_piece(&graph, transition)
            .expect("node builds")
            .expect("a laid-out transition");
        let body_rows = piece
            .mouths()
            .iter()
            .filter(|(_, mouth)| mouth.profile.bands().len() == 9)
            .count();
        assert_eq!(body_rows, 2 * usize::from(divided), "{name}: the median runs through");
        group.bench_function(BenchmarkId::new("build", name), |b| {
            b.iter(|| black_box(roadbed.build_node_piece(black_box(&graph), transition)))
        });
    }

    let graph = junction(&[0.0, 180.0, 270.0]);
    let mut published = RoadbedSystem::new(RENDER_CHUNK_SPAN_M);
    published.compile_dirty(&graph);
    assert!(published.failed_nodes().is_empty());
    group.bench_function(BenchmarkId::new("publish", "t_closure"), |b| {
        b.iter(|| {
            published.mark_node_dirty(0);
            black_box(published.compile_dirty(black_box(&graph)))
        })
    });
    group.finish();
}

criterion_group!(benches, bench_roadbed_span, bench_roadbed_junction);
criterion_main!(benches);
