// SPDX-License-Identifier: GPL-3.0-or-later

//! A gravel road lies level (`ROAD-148`, round G2) on a city: walkers stand on the surface along
//! it, round junctions of gravel, of gravel and pavement, and beside structures, flat and on
//! slopes; and a street turned to gravel and back in place keeps the walkers on it.

use super::road_gravel::{attributes_of, gravel, plain};
use super::*;
use crate::nodes::sim::core::street_scene::plane;
use crate::nodes::sim::render::lane_pose::sample_lane_pose;
use crate::simulation::economy::agents::MODE_WALK;
use crate::simulation::network::graph::SidewalkWidths;
use crate::simulation::network::lanes::LaneType;
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::network::roadbed::{NodeKind, PieceId};
use crate::simulation::network::types::EdgeClass;
use godot::prelude::Vector2;

// A plane of `gradient` with, west to east along x, a crossroads of gravel, one
// where the side roads are gravel on a paved street, and one where the through road is gravel and
// the side roads paved; every road end free.
fn crossroads(gradient: Vector2) -> SimCore {
    let mut core = test_core();
    plane(&mut core, gradient);
    core.treasury.balance = 1.0e7;
    let paved = attributes_of("builtin:road_2l");
    for (x, through, side) in [
        (-150.0, gravel(), gravel()),
        (0.0, paved, gravel()),
        (150.0, gravel(), paved),
    ] {
        plain(&mut core, &[(x - 60.0, 0.0), (x + 60.0, 0.0)], through);
        plain(&mut core, &[(x, -60.0), (x, 60.0)], side);
    }
    core.precompute_road_mesh_data();
    assert!(core.transit_network.roadbed.failed_nodes().is_empty());
    core
}

// The worst difference between where a walker on lane `id` is drawn and the surface of the lane's
// own piece under it (under the end of a road's lane, the node's piece), every 5 cm, millimetres.
// Without the steps over a kerb: between the end of a crossing on the carriageway and the pavement
// beside it, where the walker's line is a ramp, and the 2 cm across a raised corner's face.
pub(super) fn walker_off_surface_mm(core: &SimCore, id: usize) -> f32 {
    let lane = &core.transit_network.lane_system.lanes[id];
    let roadbed = &core.transit_network.roadbed;
    let query = roadbed.lane_query(lane.edge_id, lane.node_id, false);
    let mut kerb_ends = Vec::new();
    if lane.edge_id == usize::MAX {
        roadbed.for_each_crossing(&core.region_graph, lane.node_id as u32, |_, kerbs| {
            kerb_ends.extend(kerbs.map(|kerb| (kerb.x.to_bits(), kerb.z.to_bits())));
        });
    }
    let at_kerb = |point: Vector3| kerb_ends.contains(&(point.x.to_bits(), point.z.to_bits()));
    let mut worst = 0.0_f32;
    let steps = (lane.length / 0.05) as usize;
    for step in 1..steps {
        let at = step as f32 * 0.05;
        let next = lane.cum_dist.partition_point(|&d| d < at).max(1);
        let (from, to) = (lane.geometry[next - 1], lane.geometry[next]);
        let steps = at_kerb(from) != at_kerb(to)
            || Vector2::new(from.x - to.x, from.z - to.z).length() < 0.03;
        if steps && (from.y - to.y).abs() > 0.05 {
            continue;
        }
        let (pos, _) = sample_lane_pose(lane, at).expect("a pose");
        let drawn = pedestrian_lane_surface_height(lane, pos.y);
        let surface = (query.height_at(pos.x, pos.z)).or_else(|| roadbed.height_at(pos.x, pos.z));
        if let Some(surface) = surface {
            worst = worst.max((drawn - surface).abs() * 1000.0);
        }
    }
    worst
}

/// Every walking lane of the three crossroads, flat and on slopes: the walker is drawn within 1 mm
/// of the surface on gravel spans, round all-gravel crossroads and road ends, and round the mixed
/// ones, whose raised corners it walks up to the gravel's mouth. On the slope along neither road
/// the spans twist into their junctions, and a walker's straight line passes the twisted surface
/// by as much on a street: there gravel may be as far off as the streets of the same scene.
#[test]
fn walkers_stand_on_the_gravel_and_on_the_pavement_beside_it() {
    for gradient in [
        Vector2::ZERO,
        Vector2::new(0.08, 0.0),
        Vector2::new(0.05, -0.04),
    ] {
        let core = crossroads(gradient);
        let graph = &core.region_graph;
        let lanes = &core.transit_network.lane_system;
        // worst, by gravel span, paved span, all-gravel node, mixed node, all-paved node
        let mut worst = [(0, 0.0_f32); 5];
        let mut add = |kind: usize, id: usize| {
            let off = walker_off_surface_mm(&core, id);
            worst[kind].0 += 1;
            worst[kind].1 = worst[kind].1.max(off);
        };
        for (&edge, ids) in &lanes.edge_lanes {
            let on_gravel = graph.edge(edge).gravel;
            for &id in ids
                .iter()
                .filter(|&&id| lanes.lanes[id].lane_type == LaneType::Foot)
            {
                add(usize::from(!on_gravel), id);
            }
        }
        for (&node, ids) in &lanes.node_lanes {
            let arms = super::road_crosswalks::live_arms(&core, node as u32);
            let gravel = arms.iter().filter(|&&edge| graph.edge(edge).gravel).count();
            let kind = match gravel {
                0 => 4,
                n if n == arms.len() => 2,
                _ => 3,
            };
            for &id in ids
                .iter()
                .filter(|&&id| lanes.lanes[id].lane_type == LaneType::Foot)
            {
                add(kind, id);
            }
        }
        eprintln!(
            "ROAD-148 walkers {gradient:?}: (lanes, worst mm) gravel span {:?}, paved span {:?}, \
             gravel node {:?}, mixed node {:?}, paved node {:?}",
            worst[0], worst[1], worst[2], worst[3], worst[4]
        );
        let twisted = gradient.x != 0.0 && gradient.y != 0.0;
        let span_limit = if twisted { worst[1].1 } else { 1.0 };
        for ((count, off), limit) in [(worst[0], span_limit), (worst[2], 1.0), (worst[3], 1.0)] {
            assert!(count > 0 && off <= limit, "{off} mm off the surface");
        }
    }
}

/// The lanes tell a walkway's level themselves (`Lane::walk_level`), in the record's padding, and
/// a gravel deck is kerbed as a paved one is.
#[test]
fn a_lane_holds_its_walkways_level_in_its_padding() {
    use crate::simulation::network::roadbed::Level;
    // 112 bytes before `ROAD-148`.
    assert_eq!(size_of::<Lane>(), 112);
    let core = crossroads(Vector2::ZERO);
    for lane in &core.transit_network.lane_system.lanes {
        let level = (core.region_graph.get_edge(lane.edge_id))
            .filter(|_| lane.lane_type == LaneType::Foot)
            .map_or(Level::Ground, |edge| {
                if edge.gravel {
                    Level::Ground
                } else {
                    Level::Raised
                }
            });
        assert_eq!(lane.walk_level, level);
    }
    let mut deck = core.region_graph.edges()[0].clone();
    assert!(deck.gravel && deck.lies_level());
    for class in [EdgeClass::Bridge, EdgeClass::Tunnel] {
        deck.class = class;
        assert!(!deck.lies_level() && deck.roadside_level() == Level::Raised);
    }
}

// A road along x from the ground over a bridge and back to the ground, in three strokes.
fn over_a_bridge(ground: RoadAttributes, deck: RoadAttributes) -> SimCore {
    use crate::nodes::sim::core::road_commit::RoadCommitRequest;
    use crate::simulation::network::graph::RoadParking;
    use crate::simulation::network::road_edit::RoadProfile;
    let mut core = test_core();
    core.treasury.balance = 1.0e7;
    let mut stroke = |points: &[(f32, f32)], profile, attributes| {
        core.precompute_road_mesh_data();
        let outcome = core.commit_road(
            RoadCommitRequest {
                points: points
                    .iter()
                    .map(|&(x, y)| Vector3::new(x, y, 0.0))
                    .collect(),
                fwd_lanes: 1,
                bkw_lanes: 1,
                snap_to_existing_roads: true,
                profile,
                median: None,
                parking: RoadParking::NONE,
                attributes,
                preview: None,
            },
            std::time::Instant::now(),
            Default::default(),
        );
        assert_eq!(outcome.rejection_reason, "");
    };
    stroke(
        &[(-150.0, 0.0), (-60.0, 0.0)],
        RoadProfile::FollowGround,
        ground,
    );
    stroke(
        &[(-60.0, 0.0), (0.0, 6.0), (60.0, 0.0)],
        RoadProfile::Bridge,
        deck,
    );
    stroke(
        &[(60.0, 0.0), (150.0, 0.0)],
        RoadProfile::FollowGround,
        ground,
    );
    core.precompute_road_mesh_data();
    assert!(core.transit_network.roadbed.failed_nodes().is_empty());
    core
}

/// A gravel road over a bridge: the ground spans lie level, the deck is kerbed, each abutment's
/// piece ends the pavement in its faces, and walkers stand on all of it. On the bridge's vertical
/// curves a walker's straight line between two lane points passes the finer mesh by as much as on
/// a street's bridge.
#[test]
fn a_gravel_road_over_a_bridge_is_kerbed_on_its_deck_only() {
    let core = over_a_bridge(gravel(), gravel());
    let roadbed = &core.transit_network.roadbed;
    let mut decks = 0;
    for (edge, record) in core.region_graph.edges().iter().enumerate() {
        if record.deleted {
            continue;
        }
        assert!(record.gravel);
        let mesh = roadbed.piece_mesh(PieceId::Span(edge)).expect("a span");
        assert_eq!(
            mesh.curb_face_triangles().is_empty(),
            record.class == EdgeClass::Standard
        );
        decks += usize::from(record.class == EdgeClass::Bridge);
    }
    assert!(decks > 0, "the road has a deck");
    let abutments = (0..core.region_graph.node_count() as u32)
        .filter_map(|node| roadbed.node_piece(node))
        .filter(|piece| piece.kind() == NodeKind::Bend && !piece.mesh().wall_runs().is_empty())
        .count();
    assert_eq!(abutments, 2);
    // Ground spans, decks and node pieces.
    let worst = |core: &SimCore| {
        let mut worst = [0.0_f32; 3];
        let lanes = &core.transit_network.lane_system.lanes;
        for (id, lane) in lanes.iter().enumerate() {
            if lane.length > 0.0 && lane.lane_type == LaneType::Foot {
                let kind = match core.region_graph.get_edge(lane.edge_id) {
                    Some(edge) => usize::from(edge.class == EdgeClass::Bridge),
                    None => 2,
                };
                worst[kind] = worst[kind].max(walker_off_surface_mm(core, id));
            }
        }
        worst
    };
    // Of another section than its approaches, so that its abutments have node pieces too.
    let street = attributes_of("builtin:road_2l");
    let wider = street.with_sidewalk_widths(SidewalkWidths::new(2.5, 2.5).expect("widths"));
    let (gravel, street) = (worst(&core), worst(&over_a_bridge(wider, street)));
    eprintln!("ROAD-148 bridge (ground, deck, nodes) mm: gravel {gravel:?}, street {street:?}");
    assert!(gravel[0] <= 1.0 && gravel[2] <= 1.0, "{gravel:?}");
    assert!(gravel[1] <= street[1] + 1.0, "{gravel:?} {street:?}");
}

/// A street turned to gravel and back beside its house, with a walker each way on each side: every
/// walker keeps its place on its walkway, stands on the surface after each step, and the house
/// keeps its walking and driving lanes; undo gives back the street.
#[test]
fn walkers_stay_on_a_street_turned_to_gravel_and_back() {
    let mut core = test_core();
    core.treasury.balance = 1.0e7;
    core.benchmark_mode = false;
    let paved = attributes_of("builtin:road_2l");
    plain(&mut core, &[(-200.0, 0.0), (200.0, 0.0)], paved);
    plain(&mut core, &[(0.0, 0.0), (0.0, 150.0)], paved);
    core.precompute_road_mesh_data();
    let side = (0..core.region_graph.edge_count())
        .find(|&e| {
            let edge = core.region_graph.edge(e);
            !edge.deleted && edge.geometry.iter().any(|p| p.z > 100.0)
        })
        .expect("the side road");
    let (house, _) = super::road_in_place::house_fronting(&mut core, side, (12.0, 60.0));
    let foot = |core: &SimCore| -> Vec<usize> {
        let lanes = &core.transit_network.lane_system;
        (lanes.edge_lanes[&side].iter().copied())
            .filter(|&id| lanes.lanes[id].lane_type == LaneType::Foot)
            .collect()
    };
    let ends = {
        let road = core.region_graph.edge(side);
        (road.start_node, road.end_node)
    };
    let mut walkers = Vec::new();
    for lane_id in foot(&core) {
        let lane = &core.transit_network.lane_system.lanes[lane_id];
        let (at, _) = sample_lane_pose(lane, 40.0).unwrap();
        let from = if lane.is_fwd { ends.0 } else { ends.1 };
        let walker = core.agents.spawn_housed_agent(usize::MAX, at.x, at.z);
        core.agents.agents.transit_mode[walker] = MODE_WALK;
        (core.agents.agents).enter_lane(
            walker,
            &core.transit_network.lane_system,
            lane_id,
            40.0,
            from,
        );
        walkers.push((walker, (at.x.to_bits(), at.z.to_bits())));
    }
    assert_eq!(walkers.len(), 4);
    let check = |core: &SimCore, stage: &str, edits: u8| {
        let agents = &core.agents.agents;
        for &(walker, at) in &walkers {
            let id = agents.current_lane_id[walker];
            let lane = &core.transit_network.lane_system.lanes[id];
            assert_eq!(
                (lane.edge_id, lane.lane_type),
                (side, LaneType::Foot),
                "{stage}"
            );
            let now = (agents.pos_x[walker], agents.pos_y[walker]);
            let was = (f32::from_bits(at.0), f32::from_bits(at.1));
            // A walker keeps its distance along the lane, which the step at the corner's face
            // lengthens by less than its height.
            assert!(
                now.0 == was.0 && (now.1 - was.1).abs() <= 0.12 * f32::from(edits),
                "{stage}: {was:?} to {now:?}"
            );
            let off = walker_off_surface_mm(core, id);
            assert!(off <= 1.0, "{stage}: {off} mm off the surface");
        }
        let entrance = &core.allocator.entrances[house];
        assert_eq!(entrance.edge_idx, side, "{stage}");
        assert!(entrance.foot_lane_fwd != usize::MAX && entrance.foot_lane_bkw != usize::MAX);
        assert!(entrance.car_lane_fwd != usize::MAX || entrance.car_lane_bkw != usize::MAX);
    };
    check(&core, "street", 0);
    for (to, stage, edits) in [(gravel(), "gravel", 1), (paved, "paved again", 2)] {
        assert_eq!(
            super::road_in_place::edit(&mut core, side, (1, 1, None), to),
            ""
        );
        core.finalize_network_render_products();
        check(&core, stage, edits);
    }
    for (stage, edits) in [("undone to gravel", 3), ("undone to the street", 4)] {
        assert!(core.undo_action_internal());
        core.finalize_network_render_products();
        check(&core, stage, edits);
    }
    assert!(!core.region_graph.edge(side).gravel);
}
