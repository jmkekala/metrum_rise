// SPDX-License-Identifier: GPL-3.0-or-later

//! Minimal road graphs for roadbed tests: no lanes, zoning or terrain, only edges, nodes and the
//! graph clips that place the span mouths. Also the product probe ([`ProductProbe`]): bitwise
//! hashes of everything the roadbed publishes, which refactors must leave unchanged.

use super::{
    ArmKey, BandKind, EdgeEnd, JunctionLayout, NodeError, NodeWalkways, PieceId, PieceMesh,
    RoadSurfaceTriangleQueryIndex, RoadVec2, RoadVec3, RoadbedSystem,
    triangulate_constrained_rings_xz,
};
use crate::config;
use crate::simulation::network::graph::{Edge, RegionGraph, RoadMedian};
#[cfg(any(test, feature = "test-support"))]
use crate::simulation::network::graph::{RoadParking, RoadPocket, SidewalkSides};
use crate::simulation::network::lanes::LaneSystem;
use crate::simulation::network::roundabouts::{
    RoundaboutApplied, RoundaboutLayout, RoundaboutRequest, RoundaboutSite,
};
use crate::simulation::network::types::{
    EdgeClass, NodeType, TransitFlags, TransitType, VehicleFrontageAccess,
};
use godot::prelude::Vector3;
use std::collections::HashSet;

/// Grade of the sloped fixtures along +X.
pub const SLOPE: f32 = 0.025;

/// A two-way road edge (car and foot) through `points`, used for geometry and physical profile.
pub fn road_edge(start_node: u32, end_node: u32, points: Vec<Vector3>, width: f32) -> Edge {
    let length = points
        .windows(2)
        .map(|segment| segment[0].distance_to(segment[1]))
        .sum();
    Edge {
        sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
        parking: Default::default(),
        start_node,
        end_node,
        primary_type: TransitType::Road,
        allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
        class: EdgeClass::Standard,
        width,
        fwd_lanes: ((width / config::LANE_WIDTH).round() as u8).max(1),
        bkw_lanes: 0,
        speed_limit: 50.0,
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
        pocket: None,
        sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
        roundabout: None,
    }
}

/// Point on the sloped plane `y = SLOPE * x`, or on the flat plane.
pub fn point(x: f32, z: f32, sloped: bool) -> Vector3 {
    Vector3::new(x, if sloped { SLOPE * x } else { 0.0 }, z)
}

/// Points from `a` to `b` with a knot every `step_m` metres.
pub(crate) fn polyline(a: (f32, f32), b: (f32, f32), step_m: f32, sloped: bool) -> Vec<Vector3> {
    let length = (b.0 - a.0).hypot(b.1 - a.1);
    let count = (length / step_m).ceil().max(1.0) as usize;
    (0..=count)
        .map(|i| {
            let t = i as f32 / count as f32;
            point(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, sloped)
        })
        .collect()
}

/// Adds an edge between two existing nodes along a knotted polyline.
pub fn connect(graph: &mut RegionGraph, a: u32, b: u32, width: f32, sloped: bool) -> usize {
    let (pa, pb) = (graph.node(a).pos, graph.node(b).pos);
    let points = polyline((pa.x, pa.z), (pb.x, pb.z), 20.0, sloped);
    graph.add_edge(road_edge(a, b, points, width))
}

/// A T junction at the origin: arms west, east and south of 60 m, then the graph clips.
/// Edges: 0 west to centre, 1 centre to east, 2 south to centre.
pub fn t_junction(sloped: bool) -> RegionGraph {
    let mut graph = RegionGraph::new();
    let center = graph.add_node(point(0.0, 0.0, sloped), NodeType::Junction);
    let west = graph.add_node(point(-60.0, 0.0, sloped), NodeType::Junction);
    let east = graph.add_node(point(60.0, 0.0, sloped), NodeType::Junction);
    let south = graph.add_node(point(0.0, 60.0, sloped), NodeType::Junction);
    connect(&mut graph, west, center, 7.0, sloped);
    connect(&mut graph, center, east, 7.0, sloped);
    connect(&mut graph, south, center, 7.0, sloped);
    graph.rebuild_intersection_clips();
    graph
}

#[cfg(any(test, feature = "test-support"))]
/// A right-angle bend of two-lane roads with sidewalks at the origin, each arm ending at a road
/// end: edge 0 leaves the bend eastward for `first_m` (its legacy-first arm, D8), edge 1 arrives
/// from `second_m` to the north (+z). Then the graph clips.
pub fn bend(first_m: f32, second_m: f32, sloped: bool) -> RegionGraph {
    let mut graph = RegionGraph::new();
    let hub = graph.add_node(point(0.0, 0.0, sloped), NodeType::Junction);
    let east = graph.add_node(point(first_m, 0.0, sloped), NodeType::Junction);
    let north = graph.add_node(point(0.0, second_m, sloped), NodeType::Junction);
    for (a, b) in [(hub, east), (north, hub)] {
        let edge = connect(&mut graph, a, b, 7.0, sloped);
        let edge = graph.edge_mut(edge);
        edge.fwd_lanes = 1;
        edge.bkw_lanes = 1;
    }
    graph.rebuild_intersection_clips();
    graph
}

#[cfg(test)]
/// The T junction plus one edge of every other profile, apart from it: a road without
/// sidewalks, a footpath, a four-lane road and a bridge.
pub(crate) fn mixed_profiles(sloped: bool) -> RegionGraph {
    let mut graph = t_junction(sloped);
    let mut add = |a: (f32, f32), b: (f32, f32), edge: fn(Edge) -> Edge| {
        let start = graph.add_node(point(a.0, a.1, sloped), NodeType::Junction);
        let end = graph.add_node(point(b.0, b.1, sloped), NodeType::Junction);
        let points = polyline(a, b, 20.0, sloped);
        graph.add_edge(edge(road_edge(start, end, points, 7.0)))
    };
    add((-80.0, -60.0), (80.0, -50.0), |mut edge| {
        edge.allowed_types = TransitFlags::CAR;
        edge.sidewalks = crate::simulation::network::graph::SidewalkSides::NONE;
        edge
    });
    add((-80.0, -100.0), (40.0, -140.0), |mut edge| {
        edge.primary_type = TransitType::Foot;
        edge.allowed_types = TransitFlags::FOOT;
        edge.sidewalks = crate::simulation::network::graph::SidewalkSides::NONE;
        edge.width = 2.5;
        edge
    });
    add((100.0, -100.0), (100.0, 100.0), |mut edge| {
        edge.width = 14.0;
        edge.fwd_lanes = 2;
        edge.bkw_lanes = 2;
        edge
    });
    add((-100.0, 100.0), (-160.0, 20.0), |mut edge| {
        edge.class = EdgeClass::Bridge;
        edge
    });
    graph.rebuild_intersection_clips();
    graph
}

/// `edge` as a two-way road of `fwd` + `bkw` lanes with sidewalks and `median` (`ROAD-80`), at
/// the width a stroke gives it.
pub fn divided(mut edge: Edge, fwd: u8, bkw: u8, median: Option<RoadMedian>) -> Edge {
    edge.fwd_lanes = fwd;
    edge.bkw_lanes = bkw;
    edge.median = median;
    edge.width = Edge::cross_section_width_m(fwd, bkw, median, Default::default());
    edge
}

#[cfg(any(test, feature = "test-support"))]
/// A kerbed grass median `width_m` wide.
pub(crate) fn grass(width_m: f32) -> Option<RoadMedian> {
    RoadMedian::from_tool(2, width_m).unwrap()
}

#[cfg(test)]
/// A straight road through a degree-two node at the origin (`ROAD-80`): edge 0 from 80 m west
/// to the node, edge 1 from the node to 80 m east (from the east end to the node when
/// `reversed`), each as `west` and `east` make it from a road edge; each far end a road end.
/// Then the graph clips.
pub(crate) fn straight_pair(
    west: impl Fn(Edge) -> Edge,
    east: impl Fn(Edge) -> Edge,
    reversed: bool,
    sloped: bool,
) -> RegionGraph {
    let mut graph = RegionGraph::new();
    let center = graph.add_node(point(0.0, 0.0, sloped), NodeType::Junction);
    let west_end = graph.add_node(point(-80.0, 0.0, sloped), NodeType::Junction);
    let east_end = graph.add_node(point(80.0, 0.0, sloped), NodeType::Junction);
    let points = polyline((-80.0, 0.0), (0.0, 0.0), 20.0, sloped);
    graph.add_edge(west(road_edge(west_end, center, points, 7.0)));
    let (a, b) = if reversed {
        (east_end, center)
    } else {
        (center, east_end)
    };
    let (pa, pb) = (graph.node(a).pos, graph.node(b).pos);
    let points = polyline((pa.x, pa.z), (pb.x, pb.z), 20.0, sloped);
    graph.add_edge(east(road_edge(a, b, points, 7.0)));
    graph.rebuild_intersection_clips();
    graph
}

#[cfg(any(test, feature = "test-support"))]
/// A junction at the origin whose west arm ends in a turn pocket (`ROAD-95`): edge 0 the base
/// road from 150 m west to the lane transition 60 m west of the junction, edge 1 the pocket edge
/// from there to the junction, both of `fwd` + `bkw` base lanes, edge 1 with `left` and `right`
/// pocket lanes for its forward lanes (they approach the junction heading east); edge 2 the east
/// arm and edge 3 the south arm (the right turn under right-hand traffic), 1+1 and 80 m; with
/// `north`, edge 4 the north arm (the left turn). Every road has sidewalks. Nodes: 0 the
/// junction, 1 the transition, then the far ends. Laid out as an edit does ([`finalize`]).
pub(crate) fn pocket_junction(
    fwd: u8,
    bkw: u8,
    left: bool,
    right: bool,
    north: bool,
) -> RegionGraph {
    pocket_junction_at(fwd, bkw, left, right, north, 60.0)
}

#[cfg(any(test, feature = "test-support"))]
/// [`pocket_junction`] with its lane transition `pocket_m` metres west of the junction.
pub fn pocket_junction_at(
    fwd: u8,
    bkw: u8,
    left: bool,
    right: bool,
    north: bool,
    pocket_m: f32,
) -> RegionGraph {
    let mut graph = RegionGraph::new();
    let center = graph.add_node(point(0.0, 0.0, false), NodeType::Junction);
    let transition = graph.add_node(point(-pocket_m, 0.0, false), NodeType::LaneTransition);
    let mut far = |x: f32, z: f32| graph.add_node(point(x, z, false), NodeType::Junction);
    let (west, east, south) = (far(-150.0, 0.0), far(80.0, 0.0), far(0.0, 80.0));
    let north = north.then(|| far(0.0, -80.0));
    let lanes = |mut edge: Edge, fwd: u8, bkw: u8| {
        edge.fwd_lanes = fwd;
        edge.bkw_lanes = bkw;
        edge.width = Edge::cross_section_width_m(fwd, bkw, None, edge.parking);
        edge
    };
    let add = |graph: &mut RegionGraph, a: u32, b: u32, fwd: u8, bkw: u8| {
        let (pa, pb) = (graph.node(a).pos, graph.node(b).pos);
        let points = polyline((pa.x, pa.z), (pb.x, pb.z), 20.0, false);
        graph.add_edge(lanes(road_edge(a, b, points, 7.0), fwd, bkw))
    };
    add(&mut graph, west, transition, fwd, bkw);
    let pocket = add(&mut graph, transition, center, fwd, bkw);
    add(&mut graph, center, east, 1, 1);
    add(&mut graph, south, center, 1, 1);
    if let Some(north) = north {
        add(&mut graph, center, north, 1, 1);
    }
    graph.set_edge_pocket(
        pocket,
        RoadPocket::of(EdgeEnd::End, left, right),
    );
    finalize(&mut graph);
    graph
}

#[cfg(any(test, feature = "test-support"))]
/// `graph` with kerbside `parking` (`PARK-05`) on `edges`, each widened for it, laid out again.
pub fn with_parking(mut graph: RegionGraph, edges: &[(usize, RoadParking)]) -> RegionGraph {
    for &(id, parking) in edges {
        let edge = graph.edge_mut(id);
        edge.width += parking.width_m();
        edge.parking = parking;
    }
    finalize(&mut graph);
    graph
}

#[cfg(any(test, feature = "test-support"))]
/// A four-way junction of two divided 2+2 roads (`ROAD-95` round R5b1) whose west arm ends in a
/// turn pocket: the [`pocket_junction`] layout (nodes 0 the junction, 1 the transition 60 m west,
/// then the far ends; edges 0 base, 1 pocket edge, 2 east, 3 south, 4 north) with the west and
/// east arms 2+2 on a `median_m` kerbed grass median and the cross street 1+1, every road with
/// sidewalks; the pocket edge has `left` and `right` pocket lanes for its forward lanes. A left
/// pocket narrows the median by a lane. Laid out as an edit does ([`finalize`]).
pub(crate) fn divided_pocket_junction(median_m: f32, left: bool, right: bool) -> RegionGraph {
    four_way_pocket_junction(2, grass(median_m), left, right)
}

#[cfg(any(test, feature = "test-support"))]
/// [`divided_pocket_junction`]'s four-way with its west and east arms `lanes` + `lanes` on
/// `median` (none: an undivided road, `ROAD-95` round R5c1, where a left pocket moves the kerb on
/// the oncoming side); the cross street 1+1 without one.
pub fn four_way_pocket_junction(
    lanes: u8,
    median: Option<RoadMedian>,
    left: bool,
    right: bool,
) -> RegionGraph {
    let mut graph = RegionGraph::new();
    let center = graph.add_node(point(0.0, 0.0, false), NodeType::Junction);
    let transition = graph.add_node(point(-60.0, 0.0, false), NodeType::LaneTransition);
    let mut far = |x: f32, z: f32| graph.add_node(point(x, z, false), NodeType::Junction);
    let (west, east, south, north) = (
        far(-150.0, 0.0),
        far(80.0, 0.0),
        far(0.0, 80.0),
        far(0.0, -80.0),
    );
    let add = |graph: &mut RegionGraph, a: u32, b: u32, lanes: u8, median: Option<RoadMedian>| {
        let (pa, pb) = (graph.node(a).pos, graph.node(b).pos);
        let points = polyline((pa.x, pa.z), (pb.x, pb.z), 20.0, false);
        graph.add_edge(divided(road_edge(a, b, points, 7.0), lanes, lanes, median))
    };
    add(&mut graph, west, transition, lanes, median);
    let pocket = add(&mut graph, transition, center, lanes, median);
    add(&mut graph, center, east, lanes, median);
    add(&mut graph, south, center, 1, None);
    add(&mut graph, center, north, 1, None);
    graph.set_edge_pocket(
        pocket,
        RoadPocket::of(EdgeEnd::End, left, right),
    );
    finalize(&mut graph);
    graph
}

#[cfg(any(test, feature = "test-support"))]
/// [`four_way_pocket_junction`]: an undivided 1+1 four-way whose west arm has a left pocket
/// (`ROAD-95` round R5c1).
pub fn four_way_1x1_left_pocket() -> RegionGraph {
    four_way_pocket_junction(1, None, true, false)
}

#[cfg(any(test, feature = "test-support"))]
/// [`four_way_pocket_junction`]: an undivided 1+1 four-way whose west arm has a left and a right
/// pocket.
pub fn four_way_1x1_left_right_pocket() -> RegionGraph {
    four_way_pocket_junction(1, None, true, true)
}

#[cfg(any(test, feature = "test-support"))]
/// [`four_way_pocket_junction`]: an undivided 2+2 four-way whose west arm has a left pocket.
pub fn undivided_2x2_left_pocket() -> RegionGraph {
    four_way_pocket_junction(2, None, true, false)
}

#[cfg(test)]
/// [`four_way_pocket_junction`]: an undivided 2+2 four-way whose west arm has a left and a right
/// pocket.
pub(crate) fn undivided_2x2_left_right_pocket() -> RegionGraph {
    four_way_pocket_junction(2, None, true, true)
}

#[cfg(any(test, feature = "test-support"))]
/// [`divided_pocket_junction`] on a 5 m grass median with a left pocket.
pub fn four_way_2x2_left_pocket() -> RegionGraph {
    divided_pocket_junction(5.0, true, false)
}

#[cfg(any(test, feature = "test-support"))]
/// [`divided_pocket_junction`] on a 5 m grass median with a right pocket: its laid-out
/// transition carries the median through its node piece (`ROAD-95` round R5b1a).
pub fn four_way_2x2_right_pocket() -> RegionGraph {
    divided_pocket_junction(5.0, false, true)
}

#[cfg(test)]
/// [`divided_pocket_junction`] on a 5 m grass median with a left and a right pocket: the left
/// pocket's narrowing starts at the laid-out transition's mouth (`ROAD-95` round R5b1a).
pub(crate) fn four_way_2x2_left_right_pocket() -> RegionGraph {
    divided_pocket_junction(5.0, true, true)
}

#[cfg(any(test, feature = "test-support"))]
/// [`pocket_junction`]: a T whose 1+1 west arm has a right pocket.
pub fn t_right_pocket() -> RegionGraph {
    pocket_junction(1, 1, false, true, false)
}

#[cfg(test)]
/// [`t_right_pocket`] with the west arm's one sidewalk on `sides` (`ROAD-107`): the pocket moves
/// its kerb out with the bands of that side, a shoulder or a sidewalk. Base road and pocket edge
/// alike.
pub(crate) fn t_right_pocket_one_sided(sides: SidewalkSides) -> RegionGraph {
    let mut graph = t_right_pocket();
    for edge in [0, 1] {
        graph.edge_mut(edge).set_sidewalks(sides);
    }
    finalize(&mut graph);
    graph
}

#[cfg(any(test, feature = "test-support"))]
/// [`pocket_junction`]: a T whose one-way west arm (one lane towards the junction) has a right
/// pocket.
pub fn one_way_right_pocket() -> RegionGraph {
    pocket_junction(1, 0, false, true, false)
}

#[cfg(any(test, feature = "test-support"))]
/// [`pocket_junction`]: a T whose 2+1 west arm has a right pocket.
pub fn two_plus_one_right_pocket() -> RegionGraph {
    pocket_junction(2, 1, false, true, false)
}

#[cfg(test)]
/// A 1+1 road continued straight on by a 2+2 road at a plain degree-two node (D16: a lane-count
/// change has no authored transition): [`straight_pair`] with sidewalks on both.
pub(crate) fn straight_1x1_to_2x2() -> RegionGraph {
    let lanes = |fwd: u8, bkw: u8| {
        move |mut edge: Edge| {
            edge.fwd_lanes = fwd;
            edge.bkw_lanes = bkw;
            edge.width = Edge::cross_section_width_m(fwd, bkw, None, edge.parking);
            edge
        }
    };
    let mut graph = straight_pair(lanes(1, 1), lanes(2, 2), false, false);
    finalize(&mut graph);
    graph
}

/// Footpath width in the footpath fixtures.
pub(crate) const FOOTPATH_M: f32 = 2.5;

#[cfg(any(test, feature = "test-support"))]
// A node at the origin with arms of `(angle in degrees, footpath)`, each ending at a terminal:
// two-lane roads with sidewalks of 120 m and footpaths of 80 m. Even arms leave the hub from
// their edge's start, odd ones from its end.
fn footpath_star(arms: &[(f32, bool)], sloped: bool) -> RegionGraph {
    let mut graph = RegionGraph::new();
    let hub = graph.add_node(point(0.0, 0.0, sloped), NodeType::Junction);
    for (index, &(angle_deg, footpath)) in arms.iter().enumerate() {
        let length = if footpath { 80.0 } else { 120.0 };
        let (sin, cos) = angle_deg.to_radians().sin_cos();
        let far = graph.add_node(
            point(cos * length, sin * length, sloped),
            NodeType::Junction,
        );
        let (a, b) = if index % 2 == 0 {
            (hub, far)
        } else {
            (far, hub)
        };
        let edge = connect(&mut graph, a, b, 7.0, sloped);
        let edge = graph.edge_mut(edge);
        if footpath {
            edge.primary_type = TransitType::Foot;
            edge.allowed_types = TransitFlags::FOOT;
            edge.sidewalks = crate::simulation::network::graph::SidewalkSides::NONE;
            edge.width = FOOTPATH_M;
            edge.fwd_lanes = 0;
        } else {
            edge.fwd_lanes = 1;
            edge.bkw_lanes = 1;
        }
    }
    finalize(&mut graph);
    graph
}

/// Computes the graph clips and runs the profile finalizer over every node and edge, as an edit
/// does: attached footpaths are pinned to sidewalk height (D5).
pub fn finalize(graph: &mut RegionGraph) {
    graph.rebuild_adjacency_list();
    graph.rebuild_intersection_clips();
    let nodes: HashSet<u32> = (0..graph.node_count() as u32).collect();
    graph.finalize_junction_endpoint_profiles(&nodes, None, &mut HashSet::new());
}

#[cfg(any(test, feature = "test-support"))]
/// The cross-section of a road with a turning circle (`ROAD-149`): lanes from and to the circle,
/// median, parking lane, sidewalks, gravel.
#[derive(Clone, Copy)]
pub struct Stem {
    pub name: &'static str,
    pub lanes: [u8; 2],
    pub median: Option<RoadMedian>,
    pub parking: RoadParking,
    pub sidewalks: SidewalkSides,
    pub gravel: bool,
}

#[cfg(any(test, feature = "test-support"))]
/// A two-lane street with both sidewalks.
pub const STREET: Stem = Stem {
    name: "1+1",
    lanes: [1, 1],
    median: None,
    parking: RoadParking::NONE,
    sidewalks: SidewalkSides::BOTH,
    gravel: false,
};

#[cfg(any(test, feature = "test-support"))]
/// A straight road `length_m` long that leaves node 0 towards `angle_deg` and climbs at `grade`,
/// with a turning circle at node 0 when `diameter_m` is given; `from_circle`: the edge starts there.
pub fn cul_de_sac(
    stem: Stem,
    diameter_m: Option<f32>,
    (angle_deg, grade, length_m): (f32, f32, f32),
    from_circle: bool,
) -> RegionGraph {
    let mut graph = RegionGraph::new();
    let (sin, cos) = angle_deg.to_radians().sin_cos();
    let at = |along: f32| Vector3::new(37.5 + cos * along, 12.0 + grade * along, -12.25 + sin * along);
    let count = (length_m / 10.0) as usize;
    let mut points: Vec<_> = (0..=count).map(|i| at(length_m * i as f32 / count as f32)).collect();
    let ends = [points[0], points[count]].map(|p| graph.add_node(p, NodeType::Junction));
    let (a, b) = if from_circle { (ends[0], ends[1]) } else { (ends[1], ends[0]) };
    if !from_circle {
        points.reverse();
    }
    let [from, to] = stem.lanes;
    let (fwd, bkw) = if from_circle { (from, to) } else { (to, from) };
    let mut edge = divided(road_edge(a, b, points, 0.0), fwd, bkw, stem.median);
    edge.parking = stem.parking;
    edge.width = Edge::cross_section_width_m(fwd, bkw, stem.median, stem.parking);
    edge.set_sidewalks(stem.sidewalks);
    edge.gravel = stem.gravel;
    graph.add_edge(edge);
    graph.set_turning_circle(0, diameter_m.map(|diameter_m| 0.5 * diameter_m));
    finalize(&mut graph);
    graph
}

#[cfg(any(test, feature = "test-support"))]
/// Footpath junction fixtures at node 0 (D5), each with its name: a footpath in a T's corner and
/// beside one of its arms (at 30 and 20 degrees), at a road end straight on, to the side and on both sides (around angle
/// 60 degrees, so the cap's sector holds them out of angle order), across a straight road, on
/// both sides of a bend, and footpaths meeting only footpaths at degree one, two and three.
pub fn footpath_fixtures(sloped: bool) -> Vec<(String, RegionGraph)> {
    let road = |angle: f32| (angle, false);
    let path = |angle: f32| (angle, true);
    [
        (
            "t_corner",
            vec![road(0.0), road(180.0), road(270.0), path(315.0)],
        ),
        (
            "t_beside_arm",
            vec![road(0.0), road(180.0), road(270.0), path(300.0)],
        ),
        // 20 degrees off the arm: its centreline meets the walkway beyond the crossing line.
        (
            "t_beside_arm_shallow",
            vec![road(0.0), road(180.0), road(270.0), path(290.0)],
        ),
        ("road_end", vec![road(0.0), path(180.0)]),
        ("road_end_side", vec![road(0.0), path(90.0)]),
        (
            "road_end_both_sides",
            vec![road(60.0), path(30.0), path(90.0)],
        ),
        ("through_road", vec![road(0.0), road(180.0), path(270.0)]),
        ("bend", vec![road(0.0), road(90.0), path(45.0), path(225.0)]),
        ("path_end", vec![path(0.0)]),
        ("path_bend", vec![path(0.0), path(90.0)]),
        ("path_t", vec![path(0.0), path(180.0), path(270.0)]),
    ]
    .into_iter()
    .map(|(name, arms)| (format!("{name}/{sloped}"), footpath_star(&arms, sloped)))
    .collect()
}

/// A hub at the origin with one arm 120 m long per angle (degrees), `arm` lanes (leaving, entering)
/// the hub. Even arms leave the hub from their edge's start, odd ones from its end. Every road has
/// sidewalks.
pub fn hub_graph(
    angles_deg: &[f32],
    (out, into): (u8, u8),
    sloped: bool,
) -> (RegionGraph, u32) {
    let mut graph = RegionGraph::new();
    let hub = graph.add_node(point(0.0, 0.0, sloped), NodeType::Junction);
    for (index, angle) in angles_deg.iter().enumerate() {
        let (sin, cos) = angle.to_radians().sin_cos();
        let far = graph.add_node(point(cos * 120.0, sin * 120.0, sloped), NodeType::Junction);
        let (a, b, fwd, bkw) = if index % 2 == 0 {
            (hub, far, out, into)
        } else {
            (far, hub, into, out)
        };
        let id = connect(&mut graph, a, b, 7.0, sloped);
        *graph.edge_mut(id) = divided(graph.edge(id).clone(), fwd, bkw, None);
    }
    finalize(&mut graph);
    (graph, hub)
}

/// A hub of [`hub_graph`]'s arms converted into a ring of `diameter_m` (`ROAD-62`), laid out as an
/// edit does: the graph and the plan's ids, or the plan's refusal. The arms keep their ids, 0 up.
pub fn converted_ring(
    diameter_m: f32,
    angles_deg: &[f32],
    arm: (u8, u8),
    sloped: bool,
) -> Result<(RegionGraph, RoundaboutApplied), &'static str> {
    let (mut graph, hub) = hub_graph(angles_deg, arm, sloped);
    let site = RoundaboutSite::Junction(hub);
    let layout = RoundaboutLayout::prepare(&graph, RoundaboutRequest { site, diameter_m })?;
    let applied = layout.apply(&mut graph);
    finalize(&mut graph);
    Ok((graph, applied))
}

#[cfg(test)]
/// [`converted_ring`] with kerbside `parking` (`PARK-05`) on every arm, as a street drawn with it
/// before the junction became a ring.
pub(crate) fn converted_ring_parked(
    diameter_m: f32,
    angles_deg: &[f32],
    arm: (u8, u8),
    parking: RoadParking,
) -> Result<(RegionGraph, RoundaboutApplied), &'static str> {
    let (graph, hub) = hub_graph(angles_deg, arm, false);
    let arms: Vec<_> = (0..angles_deg.len()).map(|id| (id, parking)).collect();
    let mut graph = with_parking(graph, &arms);
    let site = RoundaboutSite::Junction(hub);
    let layout = RoundaboutLayout::prepare(&graph, RoundaboutRequest { site, diameter_m })?;
    let applied = layout.apply(&mut graph);
    finalize(&mut graph);
    Ok((graph, applied))
}

#[cfg(test)]
/// A bare ring of `lanes` lanes and `diameter_m` around the origin, laid out as an edit does.
pub(crate) fn bare_ring(
    diameter_m: f32,
    lanes: u8,
    sloped: bool,
) -> (RegionGraph, RoundaboutApplied) {
    let mut graph = RegionGraph::new();
    let site = RoundaboutSite::Ground {
        centre: point(0.0, 0.0, sloped),
        lanes,
    };
    let applied = RoundaboutLayout::prepare(&graph, RoundaboutRequest { site, diameter_m })
        .expect("empty ground")
        .apply(&mut graph);
    finalize(&mut graph);
    (graph, applied)
}

#[cfg(test)]
fn flat_distance_m(a: Vector3, b: Vector3) -> f32 {
    (a.x - b.x).hypot(a.z - b.z)
}

#[cfg(test)]
/// Joins an arm 60 m long of `arm` lanes (leaving, entering the ring) to `graph`'s ring at
/// `angle_deg`, as a stroke ending on it does: at a ring node there, else in the middle
/// of the chord nearest the angle, on a split. Returns the ring node and the arm; the caller
/// lays the graph out.
pub(crate) fn join_ring_arm(
    graph: &mut RegionGraph,
    angle_deg: f32,
    (out, into): (u8, u8),
    sloped: bool,
) -> (u32, usize) {
    let (sin, cos) = angle_deg.to_radians().sin_cos();
    let radial = Vector3::new(cos, 0.0, sin);
    let on_ring = |edge: &Edge| !edge.deleted && edge.roundabout.is_some();
    let ring = graph
        .edges()
        .iter()
        .find_map(|edge| edge.roundabout.filter(|_| on_ring(edge)));
    let ring = ring.expect("a ring");
    let centre = Vector3::new(ring.centre.x, 0.0, ring.centre.y);
    let target = centre + radial * ring.radius_m;
    let mut best = (f32::INFINITY, 0, 0);
    for (id, edge) in graph
        .edges()
        .iter()
        .enumerate()
        .filter(|(_, edge)| on_ring(edge))
    {
        for (segment, pair) in edge.geometry.windows(2).enumerate() {
            let middle = pair[0].lerp(pair[1], 0.5);
            let distance_m = flat_distance_m(middle, target);
            if distance_m < best.0 {
                best = (distance_m, id, segment);
            }
        }
    }
    let (_, id, segment) = best;
    let edge = graph.edge(id);
    let (first, last) = (edge.start_node, edge.end_node);
    let ends = [first, last].map(|node| graph.node(node).pos);
    let middle = edge.geometry[segment].lerp(edge.geometry[segment + 1], 0.5);
    let node = if let Some(at) = ends
        .iter()
        .position(|&end| flat_distance_m(end, target) < 2.0)
    {
        [first, last][at]
    } else {
        let node = graph.add_node(middle, NodeType::Junction);
        crate::simulation::network::topology::split_edge_graph(graph, id, segment, node, None)
            .expect("a join away from the ends");
        node
    };
    let at = graph.node(node).pos;
    let far = at + radial * 60.0;
    let far_y = if sloped { SLOPE * far.x } else { at.y };
    let far = Vector3::new(far.x, far_y, far.z);
    let far_node = graph.add_node(far, NodeType::Junction);
    let points = vec![at, at.lerp(far, 1.0 / 3.0), at.lerp(far, 2.0 / 3.0), far];
    let edge = divided(road_edge(node, far_node, points, 7.0), out, into, None);
    (node, graph.add_edge(edge))
}

/// FNV-1a hashes of one network's roadbed products, by component: graph clips and physical
/// profiles, node pieces (meshes, query grids, outer chains, mouth sections, crossings,
/// approaches, and errors by their `Debug` text without punctuation or field names), layouts
/// (every product field, see [`Fnv::layout`]), span pieces, node walkways, lanes with their
/// crossings, and surface queries; and apart from them, the strips every piece hangs from its
/// outer chains (`TERRAIN-07-B`) with the free-end caps and abutment faces (`TERRAIN-07-C`), a
/// layer of its own that the seven top-surface hashes never read, checked by
/// [`assert_strip_probes`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProductProbe {
    pub(crate) graph: u64,
    pub(crate) nodes: u64,
    pub(crate) layouts: u64,
    pub(crate) spans: u64,
    pub(crate) walkways: u64,
    pub(crate) lanes: u64,
    pub(crate) queries: u64,
    pub(crate) strips: u64,
}

#[derive(Clone, Copy)]
struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn word(&mut self, value: u64) {
        for byte in value.to_le_bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    fn f32(&mut self, value: f32) {
        self.word(u64::from(value.to_bits()));
    }

    fn f64(&mut self, value: f64) {
        self.word(value.to_bits());
    }

    fn vec3(&mut self, point: Vector3) {
        point
            .to_array()
            .into_iter()
            .for_each(|value| self.f32(value));
    }

    fn road3(&mut self, point: RoadVec3) {
        point
            .to_array()
            .into_iter()
            .for_each(|value| self.f64(value));
    }

    fn debug(&mut self, value: &impl std::fmt::Debug) {
        let text = format!("{value:?}");
        self.word(text.len() as u64);
        text.bytes().for_each(|byte| self.word(u64::from(byte)));
    }

    // A node error by its `Debug` text with field names and punctuation dropped, so the hash
    // follows the variant and its values, not whether they are named.
    fn error(&mut self, error: Option<NodeError>) {
        let text = format!("{error:?}").replace("arm: ", "");
        let kept: String = text.chars().filter(|c| !" {}(),".contains(*c)).collect();
        self.debug(&kept);
    }

    // A layout's product fields: everything node pieces, clips, the profile solve, walkways and
    // lanes read (and the tests check), field by field.
    fn layout(&mut self, layout: &JunctionLayout) {
        self.debug(&(layout.node, layout.kind));
        for arm in &layout.arms {
            self.debug(&(arm.key, arm.input_index, arm.direction, arm.angle_rad));
            self.debug(&(arm.mouth_station_m, arm.crosswalk));
            self.debug(&(arm.left_corner, arm.right_corner));
        }
        for sector in &layout.sectors {
            self.debug(&(
                sector.kind,
                sector.from_arm,
                sector.to_arm,
                sector.angle_rad,
            ));
            self.debug(&(sector.corner, &sector.boundaries));
        }
        self.debug(&layout.boundaries);
        layout.samples.iter().for_each(|&xz| self.debug(&xz));
        self.debug(&layout.core);
        for attachment in &layout.attachments {
            self.debug(&(attachment.key, attachment.input_index, attachment.direction));
            self.debug(&(
                attachment.sector,
                attachment.mouth_station_m,
                attachment.edges,
            ));
        }
    }

    fn mesh(&mut self, mesh: &PieceMesh) {
        self.word(mesh.positions().len() as u64);
        mesh.positions().iter().for_each(|&point| self.road3(point));
        for [station, lateral] in mesh.road_space() {
            self.f32(*station);
            self.f32(*lateral);
        }
        self.word(mesh.triangles().len() as u64);
        mesh.triangles()
            .iter()
            .flatten()
            .for_each(|&v| self.word(u64::from(v)));
        self.word(mesh.top_triangle_count() as u64);
        self.word(mesh.curb_face_triangles().len() as u64);
        for chain in mesh.outer_chains() {
            self.word(chain.vertices().len() as u64);
            chain
                .vertices()
                .iter()
                .for_each(|&v| self.word(u64::from(v)));
        }
        mesh.bounds_xz()
            .into_iter()
            .for_each(|value| self.f64(value));
        self.debug(mesh.grid());
    }

    // A piece's strip layer: its kind, then every strip triangle's points and bottom flags, then
    // the abutment faces' (`TERRAIN-07-C`), then a buried piece's lining and collars'
    // (`ROAD-61`), which only tunnel pieces have.
    fn strips(&mut self, mesh: &PieceMesh) {
        self.debug(&mesh.strip_kind());
        let mut triangle = |points: [RoadVec3; 3], bottoms: [bool; 3]| {
            points.into_iter().for_each(|point| self.road3(point));
            bottoms
                .into_iter()
                .for_each(|bottom| self.word(u64::from(bottom)));
        };
        mesh.for_each_strip_triangle(&mut triangle);
        mesh.for_each_abutment_triangle(&mut triangle);
        mesh.for_each_lining_triangle(|points, _, _| triangle(points, [false; 3]));
    }
}

impl ProductProbe {
    /// Hashes `roadbed`'s published pieces over `graph`, the walkways of every node and `lanes`.
    pub fn of(graph: &RegionGraph, roadbed: &RoadbedSystem, lanes: &LaneSystem) -> Self {
        let (mut edges, mut spans, mut strips) = (Fnv::new(), Fnv::new(), Fnv::new());
        for index in 0..graph.edge_count() {
            let Some(edge) = graph.get_edge(index).filter(|edge| !edge.deleted) else {
                continue;
            };
            edges.word(index as u64);
            edges.word(u64::from(edge.start_node) << 32 | u64::from(edge.end_node));
            edges.f32(edge.start_clip);
            edges.f32(edge.end_clip);
            edge.physical_geometry.iter().for_each(|&p| edges.vec3(p));
            if let Some(span) = roadbed.span_piece(index) {
                spans.word(index as u64);
                spans.mesh(span.mesh());
                spans.debug(&span.sections());
                spans.debug(span.start_mouth());
                spans.debug(span.end_mouth());
                spans.debug(&[EdgeEnd::Start, EdgeEnd::End].map(|end| span.crossing_strip_m(end)));
                strips.word(index as u64);
                strips.strips(span.mesh());
            }
        }
        let (mut nodes, mut layouts, mut walks) = (Fnv::new(), Fnv::new(), Fnv::new());
        for node in 0..graph.node_count() as u32 {
            nodes.word(u64::from(node));
            nodes.error(roadbed.node_error(node));
            if let Some(piece) = roadbed.node_piece(node) {
                nodes.debug(&piece.kind());
                nodes.mesh(piece.mesh());
                nodes.debug(&piece.mouths());
                for arm in &piece.layout().arms {
                    nodes.debug(&piece.crosswalk_kerbs(arm.key));
                    nodes.debug(&piece.crosswalk_approach(arm.key));
                }
                layouts.word(u64::from(node));
                layouts.layout(piece.layout());
                strips.word(u64::from(node));
                strips.strips(piece.mesh());
            }
            walks.word(u64::from(node));
            let Some(walkways) = NodeWalkways::collect(graph, node) else {
                continue;
            };
            walks.word(u64::from(walkways.has_layout()));
            walkways
                .crossings()
                .for_each(|crossing| walks.debug(&crossing));
            for corner in walkways.corners() {
                walks.debug(&(corner.from, corner.to));
                corner.points.iter().for_each(|&p| walks.road3(p));
            }
            let incident = if (node as usize) < graph.node_adjacency_count() {
                graph.node_adjacency(node)
            } else {
                &[]
            };
            for &edge in incident {
                for end in [EdgeEnd::Start, EdgeEnd::End] {
                    let key = ArmKey { edge, end };
                    walks.debug(&[true, false].map(|side| walkways.sidewalk_end(key, side)));
                    walks.debug(&walkways.footpath_end(key));
                    let Some(join) = walkways.footpath_join(key) else {
                        continue;
                    };
                    walks.debug(&(join.corner.from, join.corner.to, &join.route, join.segment));
                    join.corner.points.iter().for_each(|&p| walks.road3(p));
                    join.walk.iter().for_each(|&p| walks.road3(p));
                    walks.road3(join.point);
                }
            }
        }
        Self {
            graph: edges.0,
            nodes: nodes.0,
            layouts: layouts.0,
            spans: spans.0,
            walkways: walks.0,
            lanes: lane_hash(lanes),
            queries: query_hash(roadbed),
            strips: strips.0,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    /// Lanes rebuilt on a copy of `graph`, then the roadbed compiled on `graph`: neither reads
    /// the other's products.
    pub fn of_graph(graph: &RegionGraph) -> Self {
        let mut lanes = LaneSystem::new();
        lanes.rebuild(&mut graph.clone());
        let mut roadbed = RoadbedSystem::new(64.0);
        roadbed.compile_dirty(graph);
        Self::of(graph, &roadbed, &lanes)
    }
}

// Queries at every fifth top triangle's centroid of every piece: heights, bands, rays, discs and
// the lane surface; the generic grid and triangulation helpers over the same triangles and the
// node cores; and the bounds walks.
fn query_hash(roadbed: &RoadbedSystem) -> u64 {
    let mut hash = Fnv::new();
    let world = [-1.0e6, -1.0e6, 1.0e6, 1.0e6];
    let pieces: Vec<_> = roadbed.pieces_in_bounds(world).collect();
    for (id, generation) in pieces {
        hash.debug(&(id, generation));
        let (mesh, lane) = match id {
            PieceId::Span(edge) => (roadbed.span_piece(edge).unwrap().mesh(), (edge, usize::MAX)),
            PieceId::Node(node) => (
                roadbed.node_piece(node).unwrap().mesh(),
                (usize::MAX, node as usize),
            ),
        };
        let tops: Vec<[RoadVec3; 3]> = (0..mesh.top_triangle_count())
            .map(|triangle| mesh.triangle_points(triangle))
            .collect();
        let ground = RoadSurfaceTriangleQueryIndex::from_ground_triangles(tops.iter().copied());
        for triangle in tops.iter().step_by(5) {
            let centre = (triangle[0] + triangle[1] + triangle[2]) / 3.0;
            let (x, z) = (centre.x as f32, centre.z as f32);
            let xz = RoadVec2::new(centre.x, centre.z);
            hash.debug(&(roadbed.height_at(x, z), roadbed.carriageway_height_at(x, z)));
            hash.debug(&roadbed.band_at(x, z));
            hash.debug(&roadbed.raycast(Vector3::new(x, 100.0, z), Vector3::new(0.0, -1.0, 0.0)));
            let from = Vector3::new(x - 30.0, 50.0, z - 20.0);
            hash.debug(&roadbed.raycast(from, Vector3::new(30.0, -50.0, 20.0)));
            let carriageway = |kind| kind == BandKind::Carriageway;
            hash.debug(&roadbed.any_band_near_disc(xz, 0.75, carriageway));
            for carriageway_only in [false, true] {
                let query = roadbed.lane_query(lane.0, lane.1, carriageway_only);
                hash.debug(&query.height_at(x, z));
            }
            hash.debug(&ground.sample_ground_height(xz));
        }
        let mut visits = 0_u64;
        roadbed.any_top_triangle_in_bounds(mesh.bounds_xz(), |points, kind| {
            visits += 1;
            hash.road3(points[0]);
            hash.debug(&kind);
            false
        });
        hash.word(visits);
        if let PieceId::Node(node) = id {
            let core = &roadbed.node_piece(node).unwrap().layout().core;
            let ring: Vec<_> = core
                .iter()
                .map(|vertex| RoadVec3::new(vertex.position.x, 0.0, vertex.position.y))
                .collect();
            hash.debug(&triangulate_constrained_rings_xz(&[ring]));
        }
    }
    hash.0
}

fn lane_hash(lanes: &LaneSystem) -> u64 {
    let mut hash = Fnv::new();
    for (id, lane) in lanes.lanes.iter().enumerate() {
        hash.word(lane.edge_id as u64);
        hash.word(u64::from(lane.is_fwd));
        hash.word(lane.lane_idx as u64);
        lane.geometry.iter().for_each(|&p| hash.vec3(p));
        hash.f32(lane.length);
        lane.cum_dist.iter().for_each(|&d| hash.f32(d));
        hash.debug(&lane.lane_type);
        lane.next_lanes
            .iter()
            .for_each(|&next| hash.word(next as u64));
        hash.word(lane.node_id as u64);
        hash.debug(&lanes.crosswalk(id));
    }
    for map in [&lanes.edge_lanes, &lanes.node_lanes] {
        let mut keys: Vec<_> = map.keys().copied().collect();
        keys.sort_unstable();
        for key in keys {
            hash.word(key as u64);
            map[&key].iter().for_each(|&lane| hash.word(lane as u64));
        }
    }
    hash.0
}

#[cfg(test)]
/// Asserts each named probe's strip hash against its recorded value, as [`assert_probes`] the
/// other seven.
pub(crate) fn assert_strip_probes(actual: &[(String, ProductProbe)], expected: &[(&str, u64)]) {
    let table: Vec<String> = actual
        .iter()
        .map(|(name, p)| format!("(\"{name}\", {:#018x}),", p.strips))
        .collect();
    let matches = actual.len() == expected.len()
        && actual
            .iter()
            .zip(expected)
            .all(|((name, p), (want, hash))| name == want && p.strips == *hash);
    assert!(
        matches,
        "strip probe changed; actual:\n{}",
        table.join("\n")
    );
}

/// Asserts each named probe against its recorded value; on any difference, prints the whole
/// table in this function's input format, so an intended change can be re-recorded.
pub fn assert_probes(actual: &[(String, ProductProbe)], expected: &[(&str, [u64; 7])]) {
    let table: Vec<String> = actual
        .iter()
        .map(|(name, p)| {
            format!(
                "(\"{name}\", [{:#018x}, {:#018x}, {:#018x}, {:#018x}, {:#018x}, {:#018x}, {:#018x}]),",
                p.graph, p.nodes, p.layouts, p.spans, p.walkways, p.lanes, p.queries
            )
        })
        .collect();
    let matches = actual.len() == expected.len()
        && actual
            .iter()
            .zip(expected)
            .all(|((name, p), (want, hashes))| {
                name == want
                    && [
                        p.graph, p.nodes, p.layouts, p.spans, p.walkways, p.lanes, p.queries,
                    ] == *hashes
            });
    assert!(
        matches,
        "product probe changed; actual:\n{}",
        table.join("\n")
    );
}
