// SPDX-License-Identifier: GPL-3.0-or-later

//! Junction connector trajectory invariants (`TRAFFIC-12`) on the compiled roadbed: every vehicle
//! connector stays on the carriageway, never steps backwards against its chord, never
//! counter-steers and has no kink, and every lane meets its arm's mouth frame. The measurement
//! ([`measure_connectors`]) also serves the save sweep (`nodes::sim::core::tests::
//! junction_connector_sweep`), which runs it on every node of a loaded city.

use super::super::graph::{RegionGraph, SidewalkSides};
use super::super::roadbed::fixtures::{finalize, footpath_fixtures, point, road_edge};
use super::super::roadbed::RoadbedSystem;
use super::super::types::NodeType;
use super::*;
use crate::config;
use std::fmt::Write;
use super::trajectory_fixtures::measure_connectors;

// A node at the origin with one arm per `(angle in degrees, lanes per direction)`, each 80 m to a
// road end, the reference screenshot fixtures' arm length. Even arms leave the hub from their
// edge's start, odd ones from its end.
fn star(arms: &[(f32, u8)]) -> RegionGraph {
    let arms: Vec<_> = arms
        .iter()
        .map(|&(angle, lanes)| (angle, lanes, lanes))
        .collect();
    uneven_star(&arms)
}

// As [`star`], with `(angle in degrees, forward lanes, backward lanes)` per arm (`ROAD-100`):
// forward runs away from the hub on even arms and towards it on odd ones.
fn uneven_star(arms: &[(f32, u8, u8)]) -> RegionGraph {
    let mut graph = RegionGraph::new();
    let hub = graph.add_node(point(0.0, 0.0, false), NodeType::Junction);
    for (index, &(angle_deg, fwd_lanes, bkw_lanes)) in arms.iter().enumerate() {
        let (sin, cos) = angle_deg.to_radians().sin_cos();
        let far = graph.add_node(point(cos * 80.0, sin * 80.0, false), NodeType::Junction);
        let (a, b) = if index % 2 == 0 {
            (hub, far)
        } else {
            (far, hub)
        };
        let (pa, pb) = (graph.node(a).pos, graph.node(b).pos);
        let mut edge = road_edge(
            a,
            b,
            vec![pa, pb],
            f32::from(fwd_lanes + bkw_lanes) * config::LANE_WIDTH,
        );
        edge.fwd_lanes = fwd_lanes;
        edge.bkw_lanes = bkw_lanes;
        graph.add_edge(edge);
    }
    finalize(&mut graph);
    graph
}

// `graph` with the sidewalk sides of `edges` set (`ROAD-107`), laid out again.
fn with_sidewalks(mut graph: RegionGraph, edges: &[(usize, SidewalkSides)]) -> RegionGraph {
    for &(edge, sides) in edges {
        graph.edge_mut(edge).set_sidewalks(sides);
    }
    finalize(&mut graph);
    graph
}

fn fixtures() -> Vec<(String, RegionGraph)> {
    let mut fixtures = vec![
        (
            "four_way_1x1".to_string(),
            star(&[(0.0, 1), (90.0, 1), (180.0, 1), (270.0, 1)]),
        ),
        (
            "t_1x1".to_string(),
            star(&[(0.0, 1), (90.0, 1), (180.0, 1)]),
        ),
        (
            "four_way_2x2".to_string(),
            star(&[(0.0, 2), (90.0, 2), (180.0, 2), (270.0, 2)]),
        ),
        (
            "skew_60".to_string(),
            star(&[(0.0, 1), (60.0, 1), (180.0, 1), (240.0, 1)]),
        ),
        ("bend_45".to_string(), star(&[(180.0, 1), (45.0, 1)])),
        // `ROAD-126`: a Y and a T at `ROAD-54`'s arm limit, 20 degrees between two arms; the Y
        // also with two lanes each way, its inner corner farthest out.
        (
            "y_20".to_string(),
            star(&[(180.0, 1), (10.0, 1), (350.0, 1)]),
        ),
        (
            "y_20_2x2".to_string(),
            star(&[(180.0, 2), (10.0, 2), (350.0, 2)]),
        ),
        (
            "t_20".to_string(),
            star(&[(0.0, 1), (180.0, 1), (200.0, 1)]),
        ),
        // `ROAD-100`: a one-way through road (west to east) with a two-way side road, and a
        // 2+1 crossroads; their lanes end mid-lane on the mouths, not on the kerb.
        (
            "t_one_way".to_string(),
            uneven_star(&[(0.0, 1, 0), (90.0, 1, 1), (180.0, 0, 1)]),
        ),
        (
            "four_way_2x1".to_string(),
            uneven_star(&[(0.0, 2, 1), (90.0, 2, 1), (180.0, 2, 1), (270.0, 2, 1)]),
        ),
    ];
    // `ROAD-95`: a T whose west arm has a right turn pocket (the junction is node 0, the
    // transition node 1).
    fixtures.push((
        "t_right_pocket".to_string(),
        super::super::roadbed::fixtures::t_right_pocket(),
    ));
    // Round R5b1: a divided four-way whose west arm has a left pocket in its median.
    fixtures.push((
        "four_way_2x2_left_pocket".to_string(),
        super::super::roadbed::fixtures::four_way_2x2_left_pocket(),
    ));
    // Round R5b1a: a right pocket on a divided road, alone and beside a left one; the median
    // runs through the laid-out transition.
    fixtures.push((
        "four_way_2x2_right_pocket".to_string(),
        super::super::roadbed::fixtures::four_way_2x2_right_pocket(),
    ));
    fixtures.push((
        "four_way_2x2_left_right_pocket".to_string(),
        super::super::roadbed::fixtures::four_way_2x2_left_right_pocket(),
    ));
    // Round R5c1: left pockets on undivided roads: the oncoming lanes shift a full lane across
    // the transition's piece.
    {
        use super::super::roadbed::fixtures as pockets;
        for (name, graph) in [
            (
                "four_way_1x1_left_pocket",
                pockets::four_way_1x1_left_pocket(),
            ),
            (
                "four_way_1x1_left_right_pocket",
                pockets::four_way_1x1_left_right_pocket(),
            ),
            (
                "undivided_2x2_left_pocket",
                pockets::undivided_2x2_left_pocket(),
            ),
            (
                "undivided_2x2_left_right_pocket",
                pockets::undivided_2x2_left_right_pocket(),
            ),
        ] {
            fixtures.push((name.to_string(), graph));
        }
    }
    // `PARK-05`: pockets on streets with a parking lane, each side and both, on both edges.
    {
        use super::super::graph::RoadParking;
        use super::super::roadbed::fixtures as pockets;
        for code in 1..=3 {
            let parking = RoadParking::from_code(code).unwrap();
            for (name, graph) in [
                ("t_right_pocket", pockets::t_right_pocket()),
                ("four_way_1x1_left_right_pocket", pockets::four_way_1x1_left_right_pocket()),
                ("four_way_2x2_left_pocket", pockets::four_way_2x2_left_pocket()),
                ("four_way_2x2_right_pocket", pockets::four_way_2x2_right_pocket()),
            ] {
                let graph = pockets::with_parking(graph, &[(0, parking), (1, parking)]);
                fixtures.push((format!("parked{code}_{name}"), graph));
            }
        }
    }
    fixtures.extend(footpath_fixtures(false).into_iter().filter(|(name, _)| {
        name.starts_with("t_beside_arm/") || name.starts_with("through_road/")
    }));
    // `ROAD-107`: one-sided roads (round S1, PLAN-R7 2.2's fixtures): a T whose stem has its
    // sidewalk on its left and on its right, a one-sided road continuing a two-sided one and a
    // one-sided one-way stem. A straight pair of equal one-sided roads passes through: its lanes
    // join with no connector to measure. The carriageway is unchanged, so the connectors hold
    // to it whatever the sides.
    use SidewalkSides as Sides;
    let straight = || star(&[(0.0, 1), (180.0, 1)]);
    let t = || star(&[(0.0, 1), (180.0, 1), (270.0, 1)]);
    let one_way_t = || uneven_star(&[(0.0, 1, 1), (180.0, 1, 1), (270.0, 1, 0)]);
    for (name, graph) in [
        ("one_sided_stem_left", with_sidewalks(t(), &[(2, Sides::LEFT)])),
        (
            "one_sided_stem_right",
            with_sidewalks(t(), &[(2, Sides::RIGHT)]),
        ),
        (
            "one_sided_continues_two_sided",
            with_sidewalks(straight(), &[(1, Sides::RIGHT)]),
        ),
        (
            "one_sided_one_way_stem",
            with_sidewalks(one_way_t(), &[(2, Sides::RIGHT)]),
        ),
    ] {
        fixtures.push((name.to_string(), graph));
    }
    fixtures
}

#[test]
fn junction_connectors_stay_on_the_carriageway_without_backward_steps_or_kinks() {
    let mut report = String::new();
    let mut clean = true;
    for (name, mut graph) in fixtures() {
        let mut roadbed = RoadbedSystem::new(64.0);
        roadbed.compile_dirty(&graph);
        let mut lanes = LaneSystem::new();
        lanes.rebuild(&mut graph);
        // A pocket fixture's transition is measured too.
        let nodes = if name.ends_with("_pocket") {
            vec![0, 1]
        } else {
            vec![0]
        };
        let counts = measure_connectors(&graph, &roadbed, &lanes, nodes, true);
        assert!(counts.connectors > 0, "{name}: no connectors measured");
        clean &= counts.clean();
        report.push_str(&counts.report(&name));
        for line in &counts.lines {
            writeln!(report, "  {line}").unwrap();
        }
    }
    assert!(clean, "junction connector violations:\n{report}");
}

// The ring sweep (`ROAD-62`): every connector of every arm node over the size and arm matrix, a
// two-lane ring's inner lane leaving across the outer one among them (D10).
#[test]
fn ring_connectors_stay_on_the_carriageway_over_the_size_and_arm_matrix() {
    use super::super::graph::RoadParking;
    use super::super::roadbed::fixtures::{
        bare_ring, converted_ring, converted_ring_parked, join_ring_arm,
    };
    let equal =
        |arms: usize| -> Vec<f32> { (0..arms).map(|i| i as f32 * 360.0 / arms as f32).collect() };
    let mut report = String::new();
    let mut clean = true;
    let mut measure = |name: String, mut graph: RegionGraph, nodes: &[u32]| {
        let mut roadbed = RoadbedSystem::new(64.0);
        roadbed.compile_dirty(&graph);
        let mut lanes = LaneSystem::new();
        lanes.rebuild(&mut graph);
        let nodes = nodes.iter().map(|&node| node as usize);
        let counts = measure_connectors(&graph, &roadbed, &lanes, nodes, true);
        assert!(counts.connectors > 0, "{name}: no connectors measured");
        clean &= counts.clean();
        report.push_str(&counts.report(&name));
        for line in &counts.lines {
            writeln!(report, "  {line}").unwrap();
        }
    };
    for (diameter_m, arm) in [
        (30.0, (1, 1)),
        (36.0, (1, 1)),
        (45.0, (1, 1)),
        (60.0, (1, 1)),
        (45.0, (2, 2)),
        (50.0, (2, 2)),
        (60.0, (2, 2)),
    ] {
        for arms in 3..=6 {
            let (graph, applied) = converted_ring(diameter_m, &equal(arms), arm, false).unwrap();
            let name = format!("D{diameter_m} {arm:?} x{arms}");
            measure(name, graph, &applied.nodes);
        }
    }
    for (diameter_m, lanes, arm) in [
        (45.0, 2, (1, 1)),
        (50.0, 2, (1, 1)),
        (80.0, 2, (1, 1)),
        (80.0, 2, (2, 2)),
    ] {
        for arms in 3..=6 {
            let (mut graph, _) = bare_ring(diameter_m, lanes, false);
            let angles = [90.0, 210.0, 330.0, 30.0, 150.0, 270.0];
            let nodes: Vec<u32> = angles[..arms]
                .iter()
                .map(|&angle| join_ring_arm(&mut graph, angle, arm, false).0)
                .collect();
            finalize(&mut graph);
            measure(
                format!("joined D{diameter_m} L{lanes} {arm:?} x{arms}"),
                graph,
                &nodes,
            );
        }
    }
    // `PARK-05`: arms with a parking lane, one-sided lanes shifting their traffic 1.25 m into the
    // ring's trimmed arm: a junction converted under them, and streets joining a bare ring.
    for code in 1..=3 {
        let parking = RoadParking::from_code(code).unwrap();
        for (diameter_m, arm) in [(36.0, (1, 1)), (45.0, (1, 1)), (60.0, (2, 2))] {
            for arms in 3..=4 {
                let (graph, applied) =
                    converted_ring_parked(diameter_m, &equal(arms), arm, parking).unwrap();
                let name = format!("parked{code} D{diameter_m} {arm:?} x{arms}");
                measure(name, graph, &applied.nodes);
            }
        }
        let (mut graph, _) = bare_ring(45.0, 1, false);
        let nodes: Vec<u32> = [90.0, 210.0, 330.0]
            .into_iter()
            .map(|angle| {
                let (node, arm) = join_ring_arm(&mut graph, angle, (1, 1), false);
                let edge = graph.edge_mut(arm);
                edge.width += parking.width_m();
                edge.parking = parking;
                node
            })
            .collect();
        finalize(&mut graph);
        measure(format!("parked{code} joined D45"), graph, &nodes);
    }
    assert!(clean, "ring connector violations:\n{report}");
}

// Every vehicle turn of `lanes`: (road lane, target road lane, through a connector).
fn vehicle_turn_pairs(lanes: &LaneSystem) -> Vec<(usize, usize, bool)> {
    let mut pairs = Vec::new();
    for (id, lane) in lanes.lanes.iter().enumerate() {
        if lane.edge_id == usize::MAX || lane.lane_type != LaneType::Vehicle {
            continue;
        }
        for &next in &lane.next_lanes {
            let successor = &lanes.lanes[next];
            if successor.edge_id == usize::MAX {
                pairs.push((id, successor.next_lanes[0], true));
            } else {
                pairs.push((id, next, false));
            }
        }
    }
    pairs.sort_unstable();
    pairs
}

// The vehicle turns the connector builder made at `dev` `9f2808bc`, before the default lane use
// (`ROAD-94`), at every fixture whose approaches have one lane: one lane makes every movement, and
// the fans of a one-lane approach onto one-lane exits are 1:1, so the lane use keeps each of
// them (and every U-turn at the arms' dead ends).
type FixtureTurns = (&'static str, &'static [(usize, usize, bool)]);

const PRE_LANE_USE_TURNS: [FixtureTurns; 7] = [
    (
        "four_way_1x1",
        &[
            (0, 1, true),
            (1, 7, true),
            (1, 12, true),
            (1, 19, true),
            (6, 0, true),
            (6, 12, true),
            (6, 19, true),
            (7, 6, true),
            (12, 13, true),
            (13, 0, true),
            (13, 7, true),
            (13, 19, true),
            (18, 0, true),
            (18, 7, true),
            (18, 12, true),
            (19, 18, true),
        ],
    ),
    (
        "t_1x1",
        &[
            (0, 1, true),
            (1, 7, true),
            (1, 12, true),
            (6, 0, true),
            (6, 12, true),
            (7, 6, true),
            (12, 13, true),
            (13, 0, true),
            (13, 7, true),
        ],
    ),
    (
        "skew_60",
        &[
            (0, 1, true),
            (1, 7, true),
            (1, 12, true),
            (1, 19, true),
            (6, 0, true),
            (6, 12, true),
            (6, 19, true),
            (7, 6, true),
            (12, 13, true),
            (13, 0, true),
            (13, 7, true),
            (13, 19, true),
            (18, 0, true),
            (18, 7, true),
            (18, 12, true),
            (19, 18, true),
        ],
    ),
    (
        "bend_45",
        &[(0, 1, true), (1, 7, true), (6, 0, true), (7, 6, true)],
    ),
    (
        "t_one_way",
        &[(5, 0, true), (6, 5, true), (11, 0, true), (11, 6, true)],
    ),
    (
        "t_beside_arm/false",
        &[
            (0, 1, true),
            (1, 7, true),
            (1, 12, true),
            (6, 0, true),
            (6, 12, true),
            (7, 6, true),
            (12, 13, true),
            (13, 0, true),
            (13, 7, true),
        ],
    ),
    (
        "through_road/false",
        &[(0, 1, true), (1, 7, true), (6, 0, true), (7, 6, true)],
    ),
];

#[test]
fn single_lane_approaches_keep_every_turn_they_had_before_the_default_lane_use() {
    let mut pinned = 0;
    for (name, mut graph) in fixtures() {
        let Some((_, expected)) = PRE_LANE_USE_TURNS.iter().find(|(pin, _)| *pin == name) else {
            continue;
        };
        let mut lanes = LaneSystem::new();
        lanes.rebuild(&mut graph);
        assert_eq!(vehicle_turn_pairs(&lanes), *expected, "{name}");
        pinned += 1;
    }
    assert_eq!(pinned, PRE_LANE_USE_TURNS.len());
}

// Rank of a vehicle lane among its direction's lanes: 0 is the innermost.
fn lane_rank(lane: &Lane) -> i16 {
    if lane.lane_idx >= 0 {
        i16::from(lane.lane_idx)
    } else {
        -i16::from(lane.lane_idx) - 1
    }
}

#[test]
fn two_lane_degree_two_continuations_map_lanes_one_to_one() {
    // A shallow bend (straight sector), a right angle and a sharp bend: each arm offers its
    // approach one movement, so every lane continues on the exit lane of its own rank.
    for exit_deg in [30.0, 90.0, 300.0] {
        let mut graph = star(&[(180.0, 2), (exit_deg, 2)]);
        let mut lanes = LaneSystem::new();
        lanes.rebuild(&mut graph);
        let pairs = vehicle_turn_pairs(&lanes);
        let at_hub: Vec<_> = pairs
            .iter()
            .filter(|&&(from, to, _)| lanes.lanes[from].edge_id != lanes.lanes[to].edge_id)
            .collect();
        assert_eq!(at_hub.len(), 4, "exit {exit_deg}: {pairs:?}");
        for &&(from, to, _) in &at_hub {
            assert_eq!(
                lane_rank(&lanes.lanes[from]),
                lane_rank(&lanes.lanes[to]),
                "exit {exit_deg}: {from} -> {to}"
            );
            assert!(!lanes.needs_turn_preparation(from));
        }
    }
}
