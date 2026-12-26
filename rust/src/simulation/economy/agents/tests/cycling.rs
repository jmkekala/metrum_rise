// SPDX-License-Identifier: GPL-3.0-or-later

//! Residents on bicycles (`cycling`, `ROAD-150`).

use super::support::*;
use super::*;
use crate::simulation::economy::agents::cycling::{
    FootWay, OWN_KIND_MAX, foot_speed, foot_way, has_cycle_half, own_kind, rides_scooter,
    split_shift_m, takes_bicycle,
};
use crate::simulation::economy::agents::walker_gait::walker_speed;
use crate::simulation::network::graph::{SidewalkSides, SidewalkWidths};
use crate::simulation::network::lanes::LaneType;

// The straight 500 m road with cycling on both sidewalks, 4 m wide, and its foot lanes.
fn split_road(cycling: bool) -> (TransitNetwork, RegionGraph, Vec<usize>) {
    let (mut network, mut graph, _, _) = setup_straight_road();
    if cycling {
        graph.edge_mut(0).sidewalk_widths = SidewalkWidths::new(4.0, 4.0)
            .unwrap()
            .with_cycling(SidewalkSides::BOTH);
        network.lane_system.rebuild(&mut graph);
    }
    let lanes = &network.lane_system;
    let foot = lanes.edge_lanes[&0]
        .iter()
        .copied()
        .filter(|&id| lanes.lanes[id].lane_type == LaneType::Foot)
        .collect();
    (network, graph, foot)
}

fn seed_that_cycles(graph: &RegionGraph) -> u32 {
    (0..)
        .find(|&seed| !rides_scooter(seed) && takes_bicycle(seed, AGE_ADULT, &[0, 1], graph))
        .unwrap()
}

#[test]
fn residents_cycle_only_where_there_is_cycling_and_the_same_ones_every_time() {
    let (_, plain, _) = split_road(false);
    let (_, split, _) = split_road(true);
    let riders = |graph: &RegionGraph, age: u8| {
        (0..2_000)
            .filter(|&seed| !rides_scooter(seed) && takes_bicycle(seed, age, &[0, 1], graph))
            .count()
    };
    assert_eq!(riders(&plain, AGE_ADULT), 0, "no cycling half, no cyclists");
    let (adults, elders) = (riders(&split, AGE_ADULT), riders(&split, AGE_ELDER));
    assert!((930..1_130).contains(&adults), "{adults} of 2000 adults");
    assert!((430..600).contains(&elders), "{elders} of 2000 elders");
    let seed = seed_that_cycles(&split);
    assert!(
        takes_bicycle(seed, AGE_ADULT, &[1, 0], &split),
        "and back again"
    );
    assert!(
        !takes_bicycle(seed, AGE_ADULT, &[0], &split),
        "a trip without a road"
    );
}

#[test]
fn some_adults_go_by_scooter_with_or_without_cycling_and_ride_past_the_walkers() {
    for cycling in [false, true] {
        let (network, graph, foot) = split_road(cycling);
        let riders = |age: u8| {
            (0..2_000)
                .filter(|&seed| rides_scooter(seed) && takes_bicycle(seed, age, &[0, 1], &graph))
                .count()
        };
        assert!((380..500).contains(&riders(AGE_ADULT)));
        assert_eq!(riders(AGE_CHILD) + riders(AGE_ELDER), 0);
        let way = foot_way(&network.lane_system.lanes[foot[0]], &graph);
        assert!(way == if cycling { FootWay::Cycling } else { FootWay::Plain });
    }
    for seed in (0..500).filter(|&seed| rides_scooter(seed)) {
        let kmh = |way| foot_speed(seed, true, way) * 3.6;
        for way in [FootWay::Plain, FootWay::Cycling] {
            assert!((19.9..22.0).contains(&kmh(way)), "{} km/h", kmh(way));
        }
        assert_eq!(foot_speed(seed, true, FootWay::Crossing), walker_speed(seed));
        assert_eq!(foot_speed(seed, false, FootWay::Plain), walker_speed(seed));
    }
}

#[test]
fn a_short_trip_is_walked() {
    let (_, mut graph, _) = split_road(true);
    let seed = seed_that_cycles(&graph);
    graph.edge_mut(0).physical_length = 150.0;
    assert!(!takes_bicycle(seed, AGE_ADULT, &[0, 1], &graph));
    graph.edge_mut(0).physical_length = 5_000.0;
    assert!(!takes_bicycle(seed, AGE_ADULT, &[0, 1], &graph));
}

#[test]
fn cyclists_and_walkers_keep_to_their_own_halves() {
    let (network, graph, foot) = split_road(true);
    let lanes = &network.lane_system;
    assert_eq!(foot.len(), 4);
    for id in foot {
        let lane = &lanes.lanes[id];
        assert!(has_cycle_half(lane, &graph));
        let rider = split_shift_m(lanes, &graph, id, 50.0, true);
        let walker = split_shift_m(lanes, &graph, id, 50.0, false);
        // Left of travel in the ground plane is (t.z, -t.x); the road runs along x at z 0.
        let along = (lane.geometry[1].x - lane.geometry[0].x).signum();
        let z = |shift: f32| (lane.geometry[0].z - along * shift).abs();
        assert!(
            z(rider) + 1.5 < z(walker),
            "cyclists by the carriageway: {} m and walkers {} m from the middle",
            z(rider),
            z(walker)
        );
        // Both stay on the sidewalk with a body's room.
        let edge = graph.edge(0);
        let inner = edge.frontage_half_width_m(if lane.geometry[0].z > 0.0 { -1 } else { 1 });
        assert!(z(rider) > inner + 0.8 && z(walker) < inner + 4.0 - 0.8);
    }
    let (network, graph, foot) = split_road(false);
    for id in foot {
        assert!(!has_cycle_half(&network.lane_system.lanes[id], &graph));
        assert_eq!(
            split_shift_m(&network.lane_system, &graph, id, 50.0, true),
            0.0
        );
    }
}

#[test]
fn a_cyclist_rides_at_15_to_18_kmh_on_a_cycling_half_and_at_walking_pace_elsewhere() {
    for seed in (0..500).filter(|&seed| !rides_scooter(seed)) {
        let kmh = foot_speed(seed, true, FootWay::Cycling) * 3.6;
        assert!((15.0..=18.1).contains(&kmh), "{kmh} km/h");
        assert_eq!(foot_speed(seed, true, FootWay::Crossing), walker_speed(seed));
        assert_eq!(foot_speed(seed, false, FootWay::Cycling), walker_speed(seed));
        assert_eq!(foot_speed(seed, true, FootWay::Plain), walker_speed(seed));
    }
}

#[test]
fn a_cyclist_rides_past_a_walker_and_keeps_its_own_speed() {
    for cycling in [false, true] {
        let (mut network, mut graph, foot) = split_road(true);
        let lane = foot
            .into_iter()
            .find(|&id| network.lane_system.lanes[id].is_fwd)
            .unwrap();
        let mut agents = AgentSystem::new();
        let seed = seed_that_cycles(&graph);
        // Two slow walkers abreast fill the walking half ahead.
        let slow = (0..)
            .find(|&s| walker_speed(s) < 0.88 * walker_speed(seed))
            .unwrap();
        for (d, seed, cycles) in [
            (100.0, seed, cycling),
            (102.0, slow, false),
            (102.3, slow, false),
        ] {
            let i = place_on_lane(&mut agents, 0, lane, d, 0.0);
            agents.transit_mode[i] = MODE_WALK;
            agents.access_flags[i] = ACCESS_PLAN_VALID;
            agents.current_path[i] = vec![0, 1];
            agents.planned_detach_node[i] = 1;
            agents.planned_detach_lane_id[i] = lane as u32;
            agents.planned_detach_lane_d[i] = 450.0;
            agents.target_building[i] = 0;
            agents.schedule_seed[i] = seed;
            agents.cycling[i] = cycles;
        }
        // Everyone is on the way to a door far ahead on this sidewalk.
        let mut allocator = BuildingAllocator::new();
        let side = network.lane_system.lanes[lane].lane_idx.signum();
        allocator.buildings.push(create_test_building(0, side));
        allocator.entrances.push(BuildingEntrance {
            edge_idx: 0,
            side,
            entrance_s_m: 450.0,
            foot_lane_fwd: lane,
            foot_lane_bkw: network.lane_system.opposing_foot_lane(lane).unwrap(),
            ..BuildingEntrance::default()
        });
        for _ in 0..2 {
            agents.tick(&allocator, &mut network, &mut graph, 0.1, &test_clock(0, 0));
        }
        let expected = if cycling {
            foot_speed(seed, true, FootWay::Cycling)
        } else {
            walker_speed(slow)
        };
        assert!(
            (agents.speed[0] - expected).abs() < 0.01,
            "cycling {cycling}: {} against {expected}",
            agents.speed[0]
        );
    }
}

#[test]
fn own_kind_keeps_the_near_entries_of_ones_kind_in_order() {
    let bucket: Vec<LaneEntry> = (0..100).map(|k| (k as f32, k, 0.25)).collect();
    let mut out = [(0.0, 0, 0.0); OWN_KIND_MAX];
    let near = own_kind(&bucket, 10.0, 20.0, |agent| agent % 2 == 0, &mut out);
    let agents: Vec<usize> = near.iter().map(|&(_, agent, _)| agent).collect();
    assert_eq!(agents, [10, 12, 14, 16, 18, 20]);
    let mut out = [(0.0, 0, 0.0); OWN_KIND_MAX];
    assert_eq!(
        own_kind(&bucket, 0.0, 99.0, |_| true, &mut out).len(),
        OWN_KIND_MAX
    );
}
