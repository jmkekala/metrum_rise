// SPDX-License-Identifier: GPL-3.0-or-later

//! `ROAD-74`: the per-arm crossing toggle on a city. What turning a zebra off removes and turning
//! it on restores, the preview being the commit, undo, overrides carried through a split and a
//! road removed and drawn again, and the overrides surviving a save file.

use super::*;
use crate::nodes::sim::query::network::RoadPick;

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

fn crossing_lanes(core: &SimCore, node: u32, edge: usize) -> usize {
    let lanes = &core.transit_network.lane_system;
    lanes.node_lanes.get(&(node as usize)).map_or(0, |ids| {
        ids.iter()
            .filter(|&&id| lanes.crosswalk(id).is_some_and(|c| c.edge_id == edge))
            .count()
    })
}

// `points`, a road running along +x, with `point` added in order unless it is one of them: the
// road a removed zebra leaves (one point at its cut, as a removed turn pocket leaves).
fn with_point(points: &[Vector3], point: Vector3) -> Vec<Vector3> {
    let mut out = points.to_vec();
    if !out.contains(&point) {
        out.insert(out.partition_point(|p| p.x < point.x), point);
    }
    out
}

// Whether two `products` texts agree: the same text, each decimal number within a micrometre.
// The zebra tool's rejoin re-derives the road's physical profile at the far junction, which on a
// road off zero height lands up to 1.5e-8 m off the drawn one (`ROAD-141`; dev's T at 0.12 m
// already did): since `TERRAIN-77` the flat street lies at -0.12 m.
fn products_match(a: &str, b: &str) -> bool {
    let split = |text: &str| -> Vec<String> {
        let mut tokens = Vec::new();
        let mut word = String::new();
        for c in text.chars() {
            if c.is_ascii_digit() || matches!(c, '.' | '-' | 'e') {
                word.push(c);
            } else {
                tokens.extend((!word.is_empty()).then(|| std::mem::take(&mut word)));
                tokens.push(c.to_string());
            }
        }
        tokens.extend((!word.is_empty()).then_some(word));
        tokens
    };
    let (a, b) = (split(a), split(b));
    a.len() == b.len()
        && a.iter().zip(&b).all(|(x, y)| {
            x == y
                || (x.contains('.')
                    && y.contains('.')
                    && matches!((x.parse::<f64>(), y.parse::<f64>()),
                        (Ok(x), Ok(y)) if (x - y).abs() <= 1.0e-6))
        })
}

// `profile` and `expected` point for point, within a micrometre in height (`products_match`).
fn assert_profile_near(profile: &[Vector3], expected: &[Vector3], label: &str) {
    assert_eq!(profile.len(), expected.len(), "{label}");
    for (p, q) in profile.iter().zip(expected) {
        assert!(
            p.x == q.x && p.z == q.z && (p.y - q.y).abs() <= 1.0e-6,
            "{label}: {p:?} vs {q:?}"
        );
    }
}

fn crossing_signs(core: &mut SimCore) -> usize {
    core.precompute_road_mesh_data();
    let mesh = core
        .transit_network
        .try_generate_mesh_data(&core.region_graph, &core.heightmap)
        .expect("current roadbed");
    format!("{:?}", mesh.road_signs).matches("Crossing").count()
}

#[test]
fn zebra_tool_round_trips_products_and_connects_both_sidewalks() {
    let (mut core, _, _, west) = t_junction();
    let point = Vector3::new(-56.5, 0.0, 0.0);
    let before = products(&mut core);
    let control = core.region_graph.edge(west).geometry.clone();
    let profile = core.region_graph.edge(west).physical_geometry.clone();
    let node = core.region_graph.node_count() as u32;
    let tail = core.region_graph.edge_count();
    let preview = core.road_edit_site().preview_zebra(point);
    assert!(preview.rejection.is_none(), "{:?}", preview.rejection);
    assert_eq!(products(&mut core), before);

    core.edit_zebra(point).unwrap();
    let added = products(&mut core);
    assert_ne!(added, before);
    assert_eq!(crossing_lanes(&core, node, tail), 2);
    let lane_system = &core.transit_network.lane_system;
    let crossing = lane_system.node_lanes[&(node as usize)]
        .iter()
        .find_map(|&lane| lane_system.crosswalk(lane)?.marking)
        .unwrap();
    assert!((crossing.start.z - crossing.end.z).abs() > 5.0);
    for &id in &lane_system.node_lanes[&(node as usize)] {
        if lane_system.crosswalk(id).is_none() {
            continue;
        }
        let connector = &lane_system.lanes[id];
        let from = lane_system.edge_lanes[&tail]
            .iter()
            .find(|&&lane| lane_system.lanes[lane].next_lanes.contains(&id))
            .expect("an inbound sidewalk can route onto the zebra");
        let to = &lane_system.lanes[connector.next_lanes[0]];
        let from = &lane_system.lanes[*from];
        let xz = |point: &Vector3| (point.x.to_bits(), point.z.to_bits());
        assert_eq!(
            from.geometry.last().map(xz),
            connector.geometry.first().map(xz)
        );
        assert_eq!(
            to.geometry.first().map(xz),
            connector.geometry.last().map(xz)
        );
        assert!(from.geometry.last().unwrap().z * to.geometry.first().unwrap().z < 0.0);
    }
    let centre = (crossing.start + crossing.end) * 0.5;
    assert!((centre.x - point.x).abs() < 0.001);

    core.edit_zebra(centre).unwrap();
    assert!(core.region_graph.is_retired_node(node));
    let cut = core.region_graph.node(node).pos;
    let road = core.region_graph.edge(west);
    let label = "removal rejoins the road with one point at the cut";
    assert_eq!(road.geometry, with_point(&control, cut), "{label}");
    assert_profile_near(&road.physical_geometry, &with_point(&profile, cut), label);
    assert_eq!(crossing_lanes(&core, node, west), 0);
    let removed = products(&mut core);
    assert!(removed != added && removed != before);
    assert!(core.undo_action_internal());
    assert!(
        products(&mut core) == added,
        "undo removal restores the zebra bitwise"
    );
    assert!(core.undo_action_internal());
    assert!(
        products(&mut core) == before,
        "undo removes the split bitwise"
    );
}

#[test]
fn zebra_tool_half_millimetre_cut_snaps_and_restores_original_knots_bitwise() {
    use crate::simulation::network::roadbed::CROSSWALK_DEPTH_M;

    let (mut core, _, _, west) = t_junction();
    let source = core.region_graph.edge(west);
    let knot = *source
        .physical_geometry
        .iter()
        .find(|p| (-65.0..-55.0).contains(&p.x))
        .unwrap();
    let click = knot + Vector3::RIGHT * (0.5 * CROSSWALK_DEPTH_M as f32 + 0.0005);
    let node = core.region_graph.node_count() as u32;
    let tail = core.region_graph.edge_count();
    let before = products(&mut core);
    let control = core.region_graph.edge(west).geometry.clone();
    core.edit_zebra(click).unwrap();
    assert_eq!(core.region_graph.node(node).pos, knot);
    for edge in [west, tail] {
        let profile = &core.region_graph.edge(edge).physical_geometry;
        assert!(
            profile
                .windows(2)
                .all(|pair| pair[0].distance_to(pair[1]) > 0.001)
        );
    }
    let split = products(&mut core);
    core.edit_zebra(click).unwrap();
    assert!(core.region_graph.is_retired_node(node));
    assert_eq!(core.region_graph.edge(west).geometry, control);
    assert!(
        products_match(&products(&mut core), &before),
        "the direct join restores the road (its knots bitwise, its profile within a micrometre)"
    );
    assert!(core.undo_action_internal());
    assert!(
        products(&mut core) == split,
        "undo restores the snapped split bitwise"
    );
    assert!(core.undo_action_internal());
    assert!(
        products(&mut core) == before,
        "undo restores the original road bitwise"
    );
}

#[test]
fn zebra_tool_split_and_join_survive_save() {
    let (mut core, _, _, _) = t_junction();
    let point = Vector3::new(-57.37, 0.0, 0.0);
    let node = core.region_graph.node_count() as u32;
    let tail = core.region_graph.edge_count();
    core.edit_zebra(point).unwrap();
    let path = temp_save_path("mid_road_zebra");
    core.save_game_settled_at(path.to_str().unwrap(), None, 0)
        .unwrap();
    let mut loaded = test_core();
    loaded.load_game_internal(path.to_str().unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(crossing_lanes(&loaded, node, tail), 2);
    assert!(loaded.road_edit_site().preview_zebra(point).removing);
    loaded.edit_zebra(point).unwrap();
    assert!(loaded.region_graph.is_retired_node(node));
}

// A straight 2-lane street from x -100 to 100 on a blank world, flat or rising 5 % along x
// (12.8 m over the 256 m round the centre), its points on the ground.
fn zebra_street(sloped: bool) -> SimCore {
    use crate::nodes::sim::core::road_commit::RoadCommitRequest;
    use godot::prelude::Vector2;

    let mut core = test_core();
    core.create_blank_world_internal(512.0, 512.0, 8.0, 0.0)
        .unwrap();
    core.treasury.balance = 1.0e7;
    if sloped {
        core.slope_terrain_internal(
            Vector2::ZERO,
            256.0,
            Vector2::new(-128.0, 0.0),
            0.0,
            Vector2::new(128.0, 0.0),
            12.8,
            20.0,
        );
    }
    let points = [-100.0, 100.0]
        .map(|x| {
            let ground = core.get_world_surface_height_internal(Vector2::new(x, 0.0));
            Vector3::new(x, ground, 0.0)
        })
        .to_vec();
    core.precompute_road_mesh_data();
    let outcome = core.commit_road(
        RoadCommitRequest {
            points,
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview: None,
        },
        std::time::Instant::now(),
        Default::default(),
    );
    assert!(outcome.committed, "{}", outcome.rejection);
    let profile = &core.region_graph.edge(0).physical_geometry;
    let grade = (profile[profile.len() - 1].y - profile[0].y) / 200.0;
    assert!((grade - if sloped { 0.05 } else { 0.0 }).abs() < 0.005, "{grade}");
    core
}

// D2 of the walkways merge (no Zebra cut journal): a zebra added, saved, loaded and removed
// leaves the same products as one added and removed in a single session, on flat ground and on
// a 5 % slope. The removal leaves the road one point at the cut either way.
#[test]
fn a_zebra_removed_after_a_load_matches_one_removed_in_the_session() {
    for sloped in [false, true] {
        let point = Vector3::new(-40.0, 0.0, 0.0);
        let mut session = zebra_street(sloped);
        let node = session.region_graph.node_count() as u32;
        session.edit_zebra(point).unwrap();
        let path = temp_save_path(if sloped {
            "zebra_reload_sloped"
        } else {
            "zebra_reload_flat"
        });
        session
            .save_game_settled_at(path.to_str().unwrap(), None, 0)
            .unwrap();
        let mut loaded = test_core();
        loaded.load_game_internal(path.to_str().unwrap()).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(
            products(&mut loaded) == products(&mut session),
            "sloped {sloped}: the load keeps the zebra"
        );
        for core in [&mut session, &mut loaded] {
            assert!(core.road_edit_site().preview_zebra(point).removing);
            core.edit_zebra(point).unwrap();
            assert!(core.region_graph.is_retired_node(node));
        }
        assert!(
            products(&mut loaded) == products(&mut session),
            "sloped {sloped}: the removal after a load equals the session's"
        );
    }
}

// L2 of the walkways merge: a split the graph refuses (a cut within 0.2 m of the road's end)
// returns `zebra_near_junction` on hover and on click, and changes nothing: no node, no edge, no
// undo record, the same products.
#[test]
fn a_refused_zebra_split_returns_its_refusal_on_hover_and_click() {
    let (mut core, _, _, west) = t_junction();
    let cut = core.region_graph.edge(west).geometry[0] + Vector3::RIGHT * 0.1;
    let before = products(&mut core);
    let counts = |core: &SimCore| {
        (
            core.region_graph.node_count(),
            core.region_graph.edge_count(),
            core.undo_stack.len(),
        )
    };
    let unchanged = counts(&core);
    for click in [false, true] {
        let refusal = core.zebra_split_for_test(west, 0, cut, click).unwrap_err();
        assert_eq!(refusal.reason, "zebra_near_junction", "click {click}");
        assert_eq!(counts(&core), unchanged, "click {click}");
    }
    assert!(products(&mut core) == before);
}

#[test]
fn zebra_tool_refusals_match_click_and_leave_history() {
    use crate::simulation::network::graph::SidewalkSides;
    use crate::simulation::network::types::EdgeClass;

    let (mut core, _, _, west) = t_junction();
    let point = Vector3::new(-52.0, 0.0, 0.0);
    let depth = core.undo_stack.len();
    let check = |core: &mut SimCore, point, reason| {
        let preview = core.road_edit_site().preview_zebra(point);
        assert_eq!(preview.rejection.unwrap().reason, reason);
        assert_eq!(core.edit_zebra(point).unwrap_err().reason, reason);
        assert_eq!(core.undo_stack.len(), depth);
    };
    check(&mut core, Vector3::ZERO, "zebra_near_junction");
    core.region_graph.edge_mut(west).class = EdgeClass::Bridge;
    check(&mut core, point, "zebra_bridge");
    core.region_graph.edge_mut(west).class = EdgeClass::Tunnel;
    check(&mut core, point, "zebra_tunnel");
    let road = core.region_graph.edge_mut(west);
    road.class = EdgeClass::Standard;
    road.set_sidewalks(SidewalkSides::NONE);
    check(&mut core, point, "zebra_sidewalks");
    core.region_graph.edge_mut(west).fwd_lanes = 0;
    core.region_graph.edge_mut(west).bkw_lanes = 0;
    check(&mut core, point, "zebra_walkway");
}

#[test]
fn a_zebra_turned_off_removes_its_crossing_and_on_restores_it() {
    let (mut core, node, side, _) = t_junction();
    let before = products(&mut core);
    let signs_before = crossing_signs(&mut core);
    assert!(core.can_toggle_crosswalk_internal(node, side as i32));
    assert!(core.has_crosswalk_internal(node, side as i32));
    assert_eq!(crossing_lanes(&core, node, side), 2, "both walking directions");
    let undo_depth = core.undo_stack.len();

    // The preview is the commit's check and changes nothing.
    assert!(
        core.preview_crosswalk_override_internal(node, side as i32, false)
            .is_none()
    );
    assert_eq!(products(&mut core), before, "a preview leaves the city as it was");
    assert_eq!(core.undo_stack.len(), undo_depth);

    assert!(core.set_crosswalk_override_internal(node, side as i32, false));
    let off = products(&mut core);
    assert!(!core.has_crosswalk_internal(node, side as i32));
    assert_eq!(crossing_lanes(&core, node, side), 0, "no crossing lanes");
    assert!(
        crossing_signs(&mut core) < signs_before,
        "the crossing's own signs go with it"
    );
    assert_ne!(off, before);
    // The other arms keep theirs.
    for arm in live_arms(&core, node).into_iter().filter(|&arm| arm != side) {
        assert!(core.has_crosswalk_internal(node, arm as i32));
    }

    assert!(core.set_crosswalk_override_internal(node, side as i32, true));
    assert_eq!(products(&mut core), before, "on restores every product");
    assert_eq!(crossing_signs(&mut core), signs_before);

    // Undo steps back through both toggles to the city without an override.
    assert!(core.undo_action_internal());
    assert_eq!(products(&mut core), off);
    assert!(core.undo_action_internal());
    assert_eq!(products(&mut core), before);
    assert!(core.region_graph.node(node).crosswalk_overrides.is_empty());
    assert_eq!(core.undo_stack.len(), undo_depth);
}

#[test]
fn an_arm_that_cannot_cross_is_refused_by_preview_and_commit_alike() {
    let (mut core, _, side, _) = t_junction();
    // The side road's far end is a dead end: its sidewalk wraps the cap, nothing crosses.
    let graph = &core.region_graph;
    let end = graph.get_valid_node(graph.edge(side).end_node);
    let end = if live_arms(&core, end).len() == 1 {
        end
    } else {
        graph.get_valid_node(graph.edge(side).start_node)
    };
    let before = products(&mut core);
    let undo_depth = core.undo_stack.len();
    assert!(!core.can_toggle_crosswalk_internal(end, side as i32));
    let refusal = core.preview_crosswalk_override_internal(end, side as i32, true);
    assert_eq!(
        refusal.map(|refusal| refusal.reason).as_deref(),
        Some("crosswalk_arm_not_eligible")
    );
    assert!(!core.set_crosswalk_override_internal(end, side as i32, true));
    assert!(!core.set_crosswalk_override_internal(end, -1, true));
    assert!(!core.set_crosswalk_override_internal(u32::MAX, side as i32, true));
    assert_eq!(products(&mut core), before);
    assert_eq!(core.undo_stack.len(), undo_depth);
    assert!(core.region_graph.node(end).crosswalk_overrides.is_empty());
}

#[test]
fn a_split_through_an_authored_arm_keeps_its_crossing_off() {
    let (mut core, node, side, west) = t_junction();
    assert!(core.set_crosswalk_override_internal(node, west as i32, false));
    let before = products(&mut core);
    let overrides = core.region_graph.node(node).crosswalk_overrides.clone();
    // A game commit, with its undo record.
    core.benchmark_mode = false;
    let undo_depth = core.undo_stack.len();
    // A road across the west arm splits it; the half at the T is a new edge whose start is the
    // new junction, so the T's override moves onto it.
    assert!(
        core.add_road_internal(
            vec![
                Vector3::new(-50.0, 0.0, -60.0),
                Vector3::new(-50.0, 0.0, 60.0)
            ],
            1,
            1
        )
        .committed
    );
    core.precompute_road_mesh_data();
    let arm = arm_towards(&core, node, Vector3::new(-100.0, 0.0, 0.0));
    assert_ne!(arm, west, "the T's west arm is the split's new half");
    assert_eq!(
        core.region_graph.node(node).crosswalk_overrides.get(&arm),
        Some(&false)
    );
    assert!(!core.has_crosswalk_internal(node, arm as i32));
    assert!(core.has_crosswalk_internal(node, side as i32));
    // Every override names an arm of its node; the new junction crosses by default.
    let arms = live_arms(&core, node);
    assert!(
        core.region_graph
            .node(node)
            .crosswalk_overrides
            .keys()
            .all(|edge| arms.contains(edge))
    );
    let new = (0..core.region_graph.node_count() as u32)
        .find(|&n| {
            live_arms(&core, n).len() == 4
                && core.region_graph.node(n).pos.distance_to(Vector3::new(-50.0, 0.0, 0.0)) < 1.0
        })
        .expect("the new junction");
    assert!(core.region_graph.node(new).crosswalk_overrides.is_empty());
    for arm in live_arms(&core, new) {
        assert!(core.has_crosswalk_internal(new, arm as i32), "arm {arm}");
    }
    // Undoing the road puts the override back on the original arm.
    assert_eq!(core.undo_stack.len(), undo_depth + 1);
    assert!(core.undo_action_internal());
    assert_eq!(core.region_graph.node(node).crosswalk_overrides, overrides);
    assert_eq!(products(&mut core), before);
}

#[test]
fn a_road_removed_and_drawn_again_gets_a_new_arm_with_a_zebra() {
    let (mut core, node, side, _) = t_junction();
    assert!(core.set_crosswalk_override_internal(node, side as i32, false));
    let off = products(&mut core);
    assert!(core.bulldoze_road_edge_for_test(side));
    core.precompute_road_mesh_data();
    // Undo brings the arm back with its crossing still off.
    assert!(core.undo_action_internal());
    assert_eq!(products(&mut core), off);
    assert!(!core.has_crosswalk_internal(node, side as i32));
    // Removed and drawn again, it is a new arm: it crosses by default (R6-a).
    assert!(core.bulldoze_road_edge_for_test(side));
    assert!(
        core.add_road_internal(vec![Vector3::ZERO, Vector3::new(0.0, 0.0, 100.0)], 1, 1)
            .committed
    );
    core.precompute_road_mesh_data();
    let node = core.region_graph.get_valid_node(node);
    let again = arm_towards(&core, node, Vector3::new(0.0, 0.0, 100.0));
    assert_ne!(again, side);
    assert!(core.has_crosswalk_internal(node, again as i32));
}

#[test]
fn crosswalk_overrides_survive_a_save_file() {
    let (mut core, node, side, west) = t_junction();
    assert!(core.set_crosswalk_override_internal(node, side as i32, false));
    assert!(core.set_crosswalk_override_internal(node, west as i32, true));
    let arms = live_arms(&core, node);
    let crossings = |core: &SimCore| -> Vec<bool> {
        arms.iter()
            .map(|&arm| core.has_crosswalk_internal(node, arm as i32))
            .collect()
    };
    let saved = crossings(&core);
    let path = temp_save_path("road_crosswalks");
    core.save_game_settled_at(path.to_str().unwrap(), None, 0)
        .unwrap();
    let rows: Vec<(i64, i64, i64)> = {
        let connection = rusqlite::Connection::open(&path).unwrap();
        let mut statement = connection
            .prepare("SELECT node_id, edge_id, marked FROM road_crosswalks ORDER BY node_id, edge_id")
            .unwrap();
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(rows.len(), 2, "{rows:?}");
    let mut loaded = test_core();
    loaded.load_game_internal(path.to_str().unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    loaded.precompute_road_mesh_data();
    // This city saves every node and edge, so the ids are the live ones.
    assert_eq!(
        loaded.region_graph.node(node).crosswalk_overrides,
        core.region_graph.node(node).crosswalk_overrides
    );
    assert_eq!(crossings(&loaded), saved);
    assert_eq!(saved.iter().filter(|&&on| on).count(), 2);
}

// The renderer's path (the user's play-test of round R6): a toggle marks a new render generation,
// and once its pieces publish (`finalize_network_render_products`, which the bridge runs after a
// toggle and the simulation thread after an undo) the emitted road chunks equal a full emission
// of every chunk, bitwise; so does the undo's. Before the fix the toggle marked no generation and
// the drawn zebra stayed.
#[test]
fn a_toggle_and_its_undo_publish_the_chunks_a_full_emission_draws() {
    let (mut core, node, side, _) = t_junction();
    core.benchmark_mode = false;
    core.finalize_network_render_products();
    let chunks = published_chunks;
    let full = fully_emitted_chunks;
    let drawn = chunks(&core);
    assert_eq!(full(&mut core), drawn);

    let generation = core.road_tool_surface_generation;
    assert!(core.set_crosswalk_override_internal(node, side as i32, false));
    assert!(core.network_dirty, "the toggle tells the renderer");
    assert_ne!(core.road_tool_surface_generation, generation);
    core.finalize_network_render_products();
    assert!(core.transit_network.roadbed.is_current());
    let off = chunks(&core);
    assert_ne!(off, drawn, "the zebra's chunks are emitted again");
    assert_eq!(full(&mut core), off);

    let generation = core.road_tool_surface_generation;
    assert!(core.undo_action_internal());
    assert_ne!(core.road_tool_surface_generation, generation);
    core.finalize_network_render_products();
    let undone = chunks(&core);
    assert_eq!(undone, drawn);
    assert_eq!(full(&mut core), undone);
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

// The select tool's junction markers: the T node alone (its road ends have one arm), found only
// when the rectangle holds it.
#[test]
fn junction_markers_mark_the_t_node_inside_the_rectangle() {
    let (core, node, _, _) = t_junction();
    let markers = core.junction_markers_internal(
        Vector3::new(-150.0, 0.0, -150.0),
        Vector3::new(150.0, 0.0, 150.0),
    );
    assert_eq!(markers.len(), 1);
    let (id, pos) = markers[0];
    assert_eq!(id, node);
    assert!(pos.distance_to(Vector3::ZERO) < 0.5, "{pos:?}");
    let elsewhere = core.junction_markers_internal(
        Vector3::new(40.0, 0.0, 40.0),
        Vector3::new(150.0, 0.0, 150.0),
    );
    assert!(elsewhere.is_empty());
}

// The select tool's pick is exact: straight down onto the junction's paved piece picks the
// junction, onto a road's span (its sidewalk too) picks that road, and just past the road's
// outer edge picks nothing, however near. The junction's outline encloses its node.
#[test]
fn road_pick_takes_only_the_piece_under_the_ray() {
    let (mut core, node, _, west) = t_junction();
    let mut pick =
        |x: f32, z: f32| core.pick_road_piece_internal(Vector3::new(x, 50.0, z), Vector3::DOWN);
    assert_eq!(pick(0.0, -1.0).junction, Some(node));
    assert_eq!(pick(-40.0, 0.0).edge, Some(west));
    let half_width =
        crate::simulation::network::roadbed::RoadProfile::for_edge(core.region_graph.edge(west))
            .half_width_m();
    let mut pick =
        |x: f32, z: f32| core.pick_road_piece_internal(Vector3::new(x, 50.0, z), Vector3::DOWN);
    assert_eq!(pick(-40.0, half_width - 0.3).edge, Some(west));
    assert_eq!(pick(-40.0, half_width + 0.5), RoadPick::default());
    assert_eq!(pick(-40.0, -30.0), RoadPick::default());
    let outline = core.junction_outline_internal(node);
    assert!(outline.len() >= 4, "{outline:?}");
    let (min_x, max_x) = outline.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| {
        (lo.min(p.x), hi.max(p.x))
    });
    let (min_z, max_z) = outline.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| {
        (lo.min(p.z), hi.max(p.z))
    });
    assert!(
        min_x < 0.0 && max_x > 0.0 && min_z < 0.0 && max_z > 0.0,
        "{outline:?}"
    );
}
