// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `families` that other test modules use too.

use crate::simulation::network::graph::{RegionGraph, SidewalkSides};
use crate::simulation::network::roadbed::fixtures::finalize;
use crate::simulation::network::roadbed::node::tests::{
    ARM_M, FOUR_LANE_M, TWO_LANE_M, curve_arm, star,
};
use crate::simulation::network::types::{EdgeClass, TransitFlags};
use godot::prelude::Vector3;

// What one fixture arm is: a car road with sidewalks, without them (shoulders), a bridge or a
// tunnel (with sidewalks), or a 1 + 1 road with one sidewalk, on its edge's left or right
// (`ROAD-107`; the shoulder on the other side), or the fixtures' one-way road with its sidewalk
// on the right. `OneSided` is how `arm_kind` reads any of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Arm {
    Sidewalks,
    Rural,
    Bridge,
    Tunnel,
    Left,
    Right,
    OneWayRight,
    OneSided,
}

// One fixture arm: its angle in degrees, its carriageway width and its kind.
type ArmSpec = (f32, f32, Arm);

// Bridges climb and tunnels descend by this much over their arm, from the hub out.
const STRUCTURE_RISE_M: f32 = 6.0;

// `star` with each arm made its kind; arm `i` is edge `i`, its far node `i + 1`. Then the clips
// and the profile solve, as an edit runs them.
pub(super) fn family(arms: &[ArmSpec], sloped: bool) -> RegionGraph {
    let widths: Vec<_> = arms
        .iter()
        .map(|&(angle, width, _)| (angle, width))
        .collect();
    let mut graph = star((37.5, -12.25), &widths, sloped);
    for (edge, &(_, _, arm)) in arms.iter().enumerate() {
        make(&mut graph, edge, arm);
    }
    finalize(&mut graph);
    graph
}

fn make(graph: &mut RegionGraph, edge: usize, arm: Arm) {
    let rise_m = match arm {
        Arm::Sidewalks => return,
        Arm::OneWayRight => {
            graph.edge_mut(edge).set_sidewalks(SidewalkSides::RIGHT);
            return;
        }
        Arm::Left | Arm::Right | Arm::OneSided => {
            let sides = if arm == Arm::Right {
                SidewalkSides::RIGHT
            } else {
                SidewalkSides::LEFT
            };
            let edge = graph.edge_mut(edge);
            edge.set_sidewalks(sides);
            (edge.fwd_lanes, edge.bkw_lanes) = (1, 1);
            return;
        }
        Arm::Rural => {
            graph.edge_mut(edge).allowed_types = TransitFlags::CAR;
            graph.edge_mut(edge).sidewalks = crate::simulation::network::graph::SidewalkSides::NONE;
            return;
        }
        Arm::Bridge => STRUCTURE_RISE_M,
        Arm::Tunnel => -STRUCTURE_RISE_M,
    };
    let hub = graph.node(0).pos;
    let far = graph.edge(edge).start_node.max(graph.edge(edge).end_node);
    let raise = |point: Vector3| {
        let run = Vector3::new(point.x - hub.x, 0.0, point.z - hub.z).length();
        point + Vector3::UP * (rise_m * run / ARM_M)
    };
    graph.nodes[far as usize].pos = raise(graph.node(far).pos);
    let edge = graph.edge_mut(edge);
    edge.class = if arm == Arm::Bridge {
        EdgeClass::Bridge
    } else {
        EdgeClass::Tunnel
    };
    edge.geometry
        .iter_mut()
        .for_each(|point| *point = raise(*point));
    edge.physical_geometry = edge.geometry.clone();
}

/// The family fixtures by name; node 0 is the hub.
pub(super) fn family_fixtures(sloped: bool) -> Vec<(String, RegionGraph)> {
    use crate::simulation::network::roadbed::node::tests::families_fixtures::Arm::{
        Bridge, Left, OneWayRight, Right, Rural, Sidewalks as Walk, Tunnel,
    };
    let (two, four) = (TWO_LANE_M, FOUR_LANE_M);
    let mut set: Vec<(&str, Vec<ArmSpec>)> = vec![
        // Roads without sidewalks, and where they meet roads with sidewalks.
        (
            "rural_t",
            vec![(0.0, two, Rural), (180.0, two, Rural), (270.0, two, Rural)],
        ),
        (
            "rural_four_way",
            [0.0, 90.0, 180.0, 270.0]
                .map(|angle| (angle, two, Rural))
                .to_vec(),
        ),
        (
            "rural_y_40",
            vec![(270.0, two, Rural), (70.0, two, Rural), (110.0, two, Rural)],
        ),
        (
            "rural_bend_90",
            vec![(15.0, two, Rural), (105.0, two, Rural)],
        ),
        (
            "rural_bend_150",
            vec![(15.0, two, Rural), (165.0, two, Rural)],
        ),
        (
            "rural_side_road",
            vec![(0.0, two, Walk), (180.0, two, Walk), (270.0, two, Rural)],
        ),
        (
            "rural_through_road",
            vec![(0.0, two, Rural), (180.0, two, Rural), (270.0, two, Walk)],
        ),
        (
            "rural_wide_t",
            vec![(0.0, four, Rural), (180.0, four, Rural), (270.0, two, Walk)],
        ),
        (
            "rural_bend_mixed",
            vec![(15.0, two, Rural), (115.0, two, Walk)],
        ),
        // Mixed profiles across a straight sector: band-only and band-and-width tapers (D4).
        (
            "band_step",
            vec![(0.0, two, Rural), (180.0, two, Walk), (270.0, two, Walk)],
        ),
        (
            "band_width_step",
            vec![(0.0, four, Rural), (180.0, two, Walk), (270.0, two, Walk)],
        ),
        (
            "band_four_way",
            vec![
                (0.0, two, Rural),
                (90.0, two, Walk),
                (180.0, two, Walk),
                (270.0, two, Rural),
            ],
        ),
        // Straight degree-two width and band changes: no pass-through (their spans would share
        // no mouth row), so a layout with D4 tapers on both straight sectors.
        (
            "band_pass_through",
            vec![(0.0, two, Rural), (180.0, two, Walk)],
        ),
        (
            "width_pass_through",
            vec![(0.0, four, Walk), (180.0, two, Walk)],
        ),
        (
            "width_bridge_pass_through",
            vec![(0.0, two, Walk), (180.0, four, Bridge)],
        ),
        // Bridge decks and tunnel road pieces at a junction, a bend and a pass-through.
        (
            "bridge_t",
            vec![(0.0, two, Walk), (180.0, two, Walk), (270.0, two, Bridge)],
        ),
        ("bridge_bend", vec![(15.0, two, Walk), (135.0, two, Bridge)]),
        (
            "bridge_pass_through",
            vec![(0.0, two, Walk), (180.0, two, Bridge)],
        ),
        (
            "bridge_rural_t",
            vec![(0.0, two, Rural), (180.0, two, Rural), (270.0, two, Bridge)],
        ),
        (
            "tunnel_t",
            vec![(0.0, two, Walk), (180.0, two, Walk), (270.0, two, Tunnel)],
        ),
        ("tunnel_bend", vec![(15.0, two, Walk), (135.0, two, Tunnel)]),
        (
            "tunnel_pass_through",
            vec![(0.0, two, Walk), (180.0, two, Tunnel)],
        ),
        // One sidewalk (`ROAD-107`, round S1): a straight pair of one-sided roads (both edges
        // run east, so one side), a T whose stem (leaving the hub) has its sidewalk on its left
        // and on its right, a one-sided road continuing a two-sided one (D4's band taper) and a
        // T whose stem is a one-sided one-way road (D23).
        (
            "one_sided_pass_through",
            vec![(0.0, two, Left), (180.0, two, Left)],
        ),
        (
            "one_sided_stem_left",
            vec![(0.0, two, Walk), (180.0, two, Walk), (270.0, two, Left)],
        ),
        (
            "one_sided_stem_right",
            vec![(0.0, two, Walk), (180.0, two, Walk), (270.0, two, Right)],
        ),
        (
            "one_sided_continues_two_sided",
            vec![(0.0, two, Walk), (180.0, two, Right)],
        ),
        (
            "one_sided_one_way_t",
            vec![
                (0.0, two, Walk),
                (180.0, two, Walk),
                (270.0, two, OneWayRight),
            ],
        ),
    ];
    // The two straight-sector steps with their changing arm curving away (D4 on curved arms).
    set.push((
        "band_step_curved",
        vec![(0.0, two, Rural), (180.0, two, Walk), (270.0, two, Walk)],
    ));
    set.push((
        "band_width_step_curved",
        vec![(0.0, four, Rural), (180.0, two, Walk), (270.0, two, Walk)],
    ));
    set.into_iter()
        .map(|(name, arms)| {
            let mut graph = family(&arms, sloped);
            if name.ends_with("_curved") {
                curve_arm(&mut graph, 0, 120.0, sloped);
                finalize(&mut graph);
            }
            (format!("{name}/{sloped}"), graph)
        })
        .collect()
}
