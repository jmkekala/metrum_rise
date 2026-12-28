// SPDX-License-Identifier: GPL-3.0-or-later

//! Turning circles (`ROAD-149`) in a city, flat and on slopes: a save and its load give the same
//! circles, clips and pieces; walkers stand on the pavement all round the rim; and an edit beside a
//! circle leaves its piece alone, or is refused where it would take the circle's room.

use super::road_gravel_fixtures::{attributes_of, draw, gravel, plain};
use super::road_gravel_level_fixtures::walker_off_surface_mm;
use super::*;
use crate::nodes::sim::core::street_scene::plane;
use crate::nodes::sim::render::lane_pose::sample_lane_pose;
use crate::simulation::network::graph::RoadParking;
use crate::simulation::network::lanes::LaneType;
use crate::simulation::network::roadbed::NodeKind;
use godot::prelude::Vector2;

mod houses;
mod placing_fixtures;
mod placing;

// Where the circles stand and their radii: a street's 18 m, a side street's 30 m and a gravel
// road's 30 m.
const CIRCLES: [((f32, f32), f32); 3] = [((150.0, 0.0), 9.0), ((0.0, 120.0), 15.0), ((150.0, 120.0), 15.0)];

fn node_at(core: &SimCore, (x, z): (f32, f32)) -> u32 {
    (0..core.region_graph.node_count() as u32)
        .find(|&node| {
            let pos = core.region_graph.node(node).pos;
            (pos.x - x).hypot(pos.z - z) < 0.1
        })
        .expect("a road end")
}

// A T of streets and a gravel road beside it on a plane of `gradient`, with the circles set on
// their ends as a loaded save has them: saved, and loaded into a fresh city.
fn city(gradient: Vector2) -> (SimCore, SimCore) {
    let mut core = test_core();
    plane(&mut core, gradient);
    core.treasury.balance = 1.0e7;
    let paved = attributes_of("builtin:road_2l");
    plain(&mut core, &[(-150.0, 0.0), (150.0, 0.0)], paved);
    plain(&mut core, &[(0.0, 0.0), (0.0, 120.0)], paved);
    plain(&mut core, &[(60.0, 120.0), (150.0, 120.0)], gravel());
    core.precompute_road_mesh_data();
    let nodes = CIRCLES.map(|(at, _)| node_at(&core, at));
    for (node, (_, radius_m)) in nodes.into_iter().zip(CIRCLES) {
        core.region_graph.set_turning_circle(node, Some(radius_m));
    }
    let affected = nodes.into_iter().collect();
    core.region_graph.rebuild_intersection_clips();
    core.region_graph.finalize_junction_endpoint_profiles(
        &affected,
        Some(&core.heightmap),
        &mut Default::default(),
    );
    core.transit_network.rebuild_roadbed(&core.region_graph);
    core.transit_network.lane_system.rebuild(&mut core.region_graph);
    let path = temp_save_path("road_turning_circles");
    core.save_game_settled_at(path.to_str().unwrap(), None, 0).unwrap();
    let mut loaded = test_core();
    loaded.load_game_internal(path.to_str().unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    loaded.precompute_road_mesh_data();
    (core, loaded)
}

#[test]
fn a_city_loads_its_turning_circles_and_walkers_stand_all_round_them() {
    for gradient in [Vector2::ZERO, Vector2::new(0.05, 0.0), Vector2::new(0.04, -0.05)] {
        let (core, loaded) = city(gradient);
        assert!(loaded.transit_network.roadbed.failed_nodes().is_empty());
        for edge in 0..core.region_graph.edge_count() {
            let clips = |core: &SimCore| {
                let edge = core.region_graph.edge(edge);
                (edge.start_clip.to_bits(), edge.end_clip.to_bits())
            };
            assert_eq!(clips(&core), clips(&loaded), "edge {edge}");
        }
        for (at, radius_m) in CIRCLES {
            let node = node_at(&loaded, at);
            assert_eq!(loaded.region_graph.node(node).turning_circle, Some(radius_m));
            let pieces = [&core, &loaded]
                .map(|core| core.transit_network.roadbed.node_piece(node).expect("a piece"));
            assert_eq!(pieces[0].layout(), pieces[1].layout());
            assert_eq!(pieces[0].mesh().positions(), pieces[1].mesh().positions());
            assert_eq!(pieces[1].kind(), NodeKind::Terminal);
            let lanes = &loaded.transit_network.lane_system;
            let of = |kind: LaneType| {
                (lanes.node_lanes[&(node as usize)].iter().copied())
                    .filter(move |&id| lanes.lanes[id].lane_type == kind)
            };
            // Both ways round the rim, on the pavement; the others turn a walker on its own side.
            let (walks, turns): (Vec<_>, Vec<_>) =
                of(LaneType::Foot).partition(|&id| lanes.lanes[id].length > 0.1);
            let lengths: Vec<_> = walks.iter().map(|&id| lanes.lanes[id].length).collect();
            assert_eq!((walks.len(), turns.len()), (2, 2), "{at:?}: {lengths:?}");
            for id in walks {
                let length_m = lanes.lanes[id].length;
                assert!(length_m > 4.5 * radius_m, "{at:?}: a walk of {length_m} m");
                let off = walker_off_surface_mm(&loaded, id);
                assert!(off <= 1.0, "{at:?} on {gradient:?}: {off} mm off the surface");
            }
            // Cars still have their way back.
            assert_eq!(of(LaneType::Vehicle).count(), 1, "{at:?}");
        }
    }
}

/// A truck drawn on its way round the gravel circle (`RENDER-101`'s, wheels to 4.6 m from its lane
/// point) has every wheel on the disc's gravel, within 1 mm on flat ground. No gate, dock or
/// lane change is in the way, so the pose is the lane's, as `pose_agent` draws it.
#[test]
fn a_trucks_wheels_stand_on_the_gravel_all_round() {
    let (_, core) = city(Vector2::ZERO);
    let (at, _) = CIRCLES[2];
    let node = node_at(&core, at);
    let lanes = &core.transit_network.lane_system;
    let round = (lanes.node_lanes[&(node as usize)].iter().copied())
        .find(|&id| lanes.lanes[id].lane_type == LaneType::Vehicle)
        .expect("a way round");
    let stem = lanes.lanes[round].next_lanes[0];
    assert!(core.region_graph.edge(lanes.lanes[stem].edge_id).gravel);
    let (mut worst, mut wheels) = (0.0_f32, 0);
    let on_edge = lanes.edge_lanes[&lanes.lanes[stem].edge_id].iter().copied();
    for id in on_edge.filter(|&id| lanes.lanes[id].lane_type == LaneType::Vehicle).chain([round]) {
        let lane = &lanes.lanes[id];
        for step in 0..=(lane.length / 0.25) as usize {
            let (pos, nose) = sample_lane_pose(lane, step as f32 * 0.25).expect("a pose");
            for along_m in [3.4, -1.6, -3.0] {
                for side_m in [-1.1, 1.1] {
                    let wheel = pos + nose * along_m + Vector3::new(-nose.z, 0.0, nose.x) * side_m;
                    // Past the stem's far end there is no road.
                    let ground = core.transit_network.roadbed.height_at(wheel.x, wheel.z);
                    if let Some(ground) = ground {
                        worst = worst.max((wheel.y - ground).abs() * 1000.0);
                        wheels += 1;
                    } else {
                        assert!(wheel.x < 65.0, "a wheel off the gravel at {wheel}");
                    }
                }
            }
        }
    }
    eprintln!("ROAD-149: {wheels} wheels at most {worst} mm off the gravel");
    assert!(wheels > 1000 && worst <= 1.0, "{worst} mm off the gravel");
}

#[test]
fn an_edit_beside_a_circle_keeps_it_or_is_refused() {
    let (_, mut core) = city(Vector2::new(0.05, 0.0));
    let circle = node_at(&core, (0.0, 120.0));
    let layout = |core: &SimCore| {
        core.transit_network.roadbed.node_piece(circle).expect("a piece").layout().clone()
    };
    let before = layout(&core);
    let paved = attributes_of("builtin:road_2l");
    let side = |core: &mut SimCore, z: f32| {
        draw(core, &[(0.0, z), (-60.0, z)], (None, RoadParking::NONE), paved)
    };
    // 40 m from the circle's middle its road would keep 20 m of it, and it needs 30.05 m.
    let refusal = side(&mut core, 80.0);
    assert!(!refusal.is_empty(), "the circle's room was taken");
    assert_eq!(side(&mut core, 55.0), "");
    core.precompute_road_mesh_data();
    assert!(core.transit_network.roadbed.failed_nodes().is_empty());
    assert_eq!(core.region_graph.node(circle).turning_circle, Some(15.0));
    assert_eq!(layout(&core).samples, before.samples);
}
