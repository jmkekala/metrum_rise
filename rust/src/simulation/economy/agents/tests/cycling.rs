// SPDX-License-Identifier: GPL-3.0-or-later

//! Residents on bicycles and e-scooters (`cycling`, `ROAD-153`).

use super::support::*;
use super::*;
use crate::simulation::core::config::WorldConfig;
use crate::simulation::economy::agents::cycling::{
    FOOT_SPEED_MAX_MS, FootWay, OWN_KIND_MAX, foot_speed, foot_way, has_cycle_half, own_kind,
    rider_group, rides_scooter, split_shift_m, takes_bicycle,
};
use crate::simulation::economy::agents::tick::{
    agent_arrival_minute, estimate_commute_seconds, estimate_parking_trip_seconds,
};
use crate::simulation::economy::agents::walker_gait::walker_speed;
use crate::simulation::economy::definitions::{
    EducationTier, load_runtime_economy_catalog, load_runtime_economy_tuning,
};
use crate::simulation::parking::ParkingSystem;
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

// The planned seconds of a trip on foot of `metres`.
fn walk_s(metres: f32) -> f32 {
    metres / crate::config::AGENT_WALK_SPEED_MS
}

fn seed_of_a_rider(scooter: bool) -> u32 {
    (0..)
        .find(|&seed| rides_scooter(seed) == scooter && takes_bicycle(seed, AGE_ADULT, walk_s(1e3)))
        .unwrap()
}

#[test]
fn whoever_has_a_bicycle_or_a_scooter_rides_from_500_m_on() {
    for scooter in [false, true] {
        let seed = seed_of_a_rider(scooter);
        for (metres, rides) in [
            (30.0, false),
            (499.0, false),
            (501.0, true),
            (6_000.0, true),
            (40_000.0, true),
        ] {
            assert_eq!(
                takes_bicycle(seed, AGE_ADULT, walk_s(metres)),
                rides,
                "scooter {scooter}, {metres} m"
            );
        }
    }
}

#[test]
fn the_same_residents_ride_every_time_and_the_others_never() {
    let riders = |scooter: bool, age: u8, metres: f32| -> Vec<u32> {
        (0..2_000)
            .filter(|&seed| {
                rides_scooter(seed) == scooter && takes_bicycle(seed, age, walk_s(metres))
            })
            .collect()
    };
    for scooter in [false, true] {
        let adults = riders(scooter, AGE_ADULT, 501.0);
        assert_eq!(adults, riders(scooter, AGE_ADULT, 501.0));
        assert_eq!(adults, riders(scooter, AGE_ADULT, 6_000.0), "whatever the length");
        assert!(riders(scooter, AGE_ADULT, 499.0).is_empty());
    }
    let count = |scooter, age| riders(scooter, age, 1_000.0).len();
    let [adults, children, elders] =
        [AGE_ADULT, AGE_CHILD, AGE_ELDER].map(|age| count(false, age));
    assert!((930..1_130).contains(&adults), "{adults} of 2000 adults");
    assert!((680..880).contains(&children), "{children} of 2000 children");
    assert!((430..600).contains(&elders), "{elders} of 2000 elders");
    assert!((380..500).contains(&count(true, AGE_ADULT)));
    assert_eq!(count(true, AGE_CHILD) + count(true, AGE_ELDER), 0);
}

#[test]
fn a_student_rides_as_an_adult_and_a_pupil_as_a_child() {
    let [none, secondary] = [EducationTier::None, EducationTier::Secondary].map(|tier| tier as u8);
    assert_eq!(rider_group(AGE_CHILD, none), AGE_CHILD);
    assert_eq!(rider_group(AGE_CHILD, secondary), AGE_ADULT);
    for education in [none, secondary] {
        assert_eq!(rider_group(AGE_ADULT, education), AGE_ADULT);
        assert_eq!(rider_group(AGE_ELDER, education), AGE_ELDER);
    }
}

#[test]
fn both_ride_at_one_and_a_half_or_twice_the_walking_speed() {
    let (mut sums, n) = ([[0.0_f32; 2]; 2], 4_000);
    let mut kinds = [0.0_f32; 2];
    for seed in 0..n {
        let kind = usize::from(rides_scooter(seed));
        kinds[kind] += 1.0;
        for (k, (way, mean)) in
            [(FootWay::Plain, 6.0), (FootWay::Cycling, 8.0)].into_iter().enumerate()
        {
            let speed = foot_speed(seed, true, way);
            assert!((speed / mean - 1.0).abs() <= 0.0451 && speed <= FOOT_SPEED_MAX_MS);
            assert_eq!(foot_speed(seed, false, way), walker_speed(seed));
            sums[kind][k] += speed;
        }
        assert_eq!(foot_speed(seed, true, FootWay::Crossing), walker_speed(seed));
    }
    for (sums, count) in sums.into_iter().zip(kinds) {
        assert!((sums[0] / count - 6.0).abs() < 0.02 && (sums[1] / count - 8.0).abs() < 0.02);
    }
    for (cycling, on) in [(false, FootWay::Plain), (true, FootWay::Cycling)] {
        let (network, graph, foot) = split_road(cycling);
        assert!(foot_way(&network.lane_system.lanes[foot[0]], &graph) == on);
    }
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

// A home (0) at 50 m along a plain road of 1,200 m and a job or school (1) at `work_x` on the same
// side, with `side_roads` roads off that side evenly between its ends, whose mouths they cross.
fn way_to_work(
    work_x: f32,
    side_roads: usize,
) -> (BuildingAllocator, TransitNetwork, RegionGraph, ParkingSystem) {
    let (mut network, mut graph) = (TransitNetwork::new(), RegionGraph::new());
    let mut allocator = BuildingAllocator::new();
    let mut roads = Vec::new();
    let step_m = 1_200.0 / (side_roads + 1) as f32;
    for part in 0..=side_roads {
        let from = Vector3::new(part as f32 * step_m, 0.0, 0.0);
        roads.push(vec![from, from + Vector3::new(step_m, 0.0, 0.0)]);
        if part > 0 {
            roads.push(vec![from, from + Vector3::new(0.0, 0.0, -200.0)]);
        }
    }
    for points in roads {
        network.add_road(
            &mut graph,
            points,
            1,
            1,
            EdgeClass::Standard,
            WorldConfig::default().zone_cell_m,
            &mut allocator,
        );
    }
    assert_eq!(graph.node_count(), 2 + 2 * side_roads, "the side roads join the road");
    network.cch_graph = CchGraph::build(&graph);
    let mut allocator = BuildingAllocator::new();
    for (name, x, zone, class) in [
        ("home", 50.0, ZoneType::Residential, ZoneClass::Residential),
        ("work", work_x, ZoneType::Commercial, ZoneClass::Commercial),
    ] {
        let mut building = create_test_building(0, -1);
        (building.center_x, building.center_y) = (x, -12.0);
        building.facing_dir = Vector2::new(0.0, -1.0);
        building.zone_type = zone;
        building.asset_id = register_test_asset(&mut allocator, "ride", name, class);
        allocator.buildings.push(building);
    }
    allocator.building_handles.register_appended(2);
    allocator.rebuild_entrance_cache(&graph, &network.lane_system);
    let mut parking = ParkingSystem::default();
    parking.rebuild_candidates(&[0, 1], &allocator, &network, &graph, None);
    (allocator, network, graph, parking)
}

// The seconds a worker on foot plans for its way to work and those it then takes, door to door.
fn planned_and_taken_s(seed: u32, work_x: f32, side_roads: usize) -> (u16, f32, bool) {
    const TICK_S: f32 = 0.1;
    let (allocator, mut network, mut graph, mut parking) = way_to_work(work_x, side_roads);
    let count = std::sync::atomic::AtomicU32::new(0);
    let car = crate::simulation::core::handles::Handle::NONE;
    let planned = estimate_commute_seconds(
        0, 1, false, seed, AGE_ADULT, &allocator, &network, &graph, &count,
        Some((&parking, car, None)),
    )
    .unwrap();
    // The live game's estimate and the one without parking time the same way.
    let plain = estimate_commute_seconds(
        0, 1, false, seed, AGE_ADULT, &allocator, &network, &graph, &count, None,
    );
    assert_eq!(plain, Some(planned));
    // The very route searches of the price at the mean walk, and that price unchanged by them.
    let searches = || count.swap(0, std::sync::atomic::Ordering::Relaxed);
    searches();
    let price = estimate_parking_trip_seconds(
        0, 1, car, false, &parking, &allocator, &network, &graph, &count, None,
    );
    let priced = searches();
    estimate_commute_seconds(
        0, 1, false, seed, AGE_ADULT, &allocator, &network, &graph, &count,
        Some((&parking, car, None)),
    );
    assert_eq!((searches(), price.is_some()), (priced, true));
    let mut agents = AgentSystem::new();
    let i = agents.spawn_housed_agent(0, 50.0, -12.0);
    agents.age_group[i] = AGE_ADULT;
    agents.schedule_seed[i] = seed;
    agents.work_building[i] = 1;
    let (mut taken_s, mut rode) = (0.0, false);
    for tick in 0..24 * 600_u32 {
        let clock = test_clock(1, (tick / 10) as u16);
        agents.tick_with_parking(&allocator, &mut network, &mut graph, TICK_S, &clock, &mut parking);
        if agents.transit[i] != TRANSIT_IN_BUILDING {
            taken_s += TICK_S;
            rode |= agents.cycling[i];
        } else if agents.current_building[i] == 1 {
            return (planned, taken_s, rode);
        }
    }
    panic!("the worker gets to its job");
}

// Whoever leaves for work on foot plans what the way takes it, at its own speed, ridden or walked,
// over crossings or none; one who has a bicycle walks a short way and plans the walk.
#[test]
fn the_way_to_work_is_planned_as_it_is_walked_or_ridden() {
    let rider = seed_of_a_rider(false);
    let walker = (0..)
        .find(|&seed| !takes_bicycle(seed, AGE_ADULT, walk_s(1e4)))
        .unwrap();
    for (work_x, side_roads) in [(1_150.0, 0), (1_150.0, 5), (450.0, 0), (450.0, 5)] {
        for seed in [rider, walker] {
            let (planned, taken_s, rode) = planned_and_taken_s(seed, work_x, side_roads);
            assert_eq!(rode, seed == rider && work_x > 550.0, "{work_x} m, seed {seed}");
            let error_s = f32::from(planned) - taken_s;
            eprintln!("COMMUTE {work_x} m, {side_roads} crossings, ridden {rode}: {planned} s planned, {taken_s:.1} s taken");
            assert!(
                error_s.abs() <= 3.0,
                "to {work_x} m over {side_roads} crossings, ridden {rode}: {planned} s planned, \
                 {taken_s} s taken"
            );
            assert_eq!(
                (planned, taken_s, rode),
                planned_and_taken_s(seed, work_x, side_roads),
                "the same trip again"
            );
        }
    }
}

// A worker, a pupil and a student (on a scooter, which only adults have) who ride and three who
// walk leave a home by the schedule for a place 1,100 m down a plain road. Each sets off by the
// time its own way takes: all are there within the profile's buffer, and who rides leaves later.
#[test]
fn riders_set_off_by_the_ride_and_are_there_in_time() {
    let (allocator, mut network, mut graph, mut parking) = way_to_work(1_150.0, 0);
    let mut agents = AgentSystem::new();
    let commuters: Vec<_> = [
        (AGE_ADULT, EducationTier::None, true),
        (AGE_ADULT, EducationTier::None, false),
        (AGE_CHILD, EducationTier::None, true),
        (AGE_CHILD, EducationTier::None, false),
        (AGE_CHILD, EducationTier::Secondary, true),
        (AGE_CHILD, EducationTier::Secondary, false),
    ]
        .into_iter()
        .map(|(age, education, rides)| {
            let education = education as u8;
            let student = age == AGE_CHILD && education != EducationTier::None as u8;
            let seed = (0..)
                .find(|&seed| {
                    takes_bicycle(seed, rider_group(age, education), walk_s(1_100.0)) == rides
                        && (!student || !rides || rides_scooter(seed))
                })
                .unwrap();
            let i = agents.spawn_housed_agent(0, 50.0, -12.0);
            agents.age_group[i] = age;
            agents.education[i] = education;
            agents.schedule_seed[i] = seed;
            if age == AGE_ADULT {
                agents.work_building[i] = 1;
            } else {
                agents.school_building[i] = 1;
            }
            (i, rides)
        })
        .collect();
    let tuning = load_runtime_economy_tuning().unwrap();
    let catalog = load_runtime_economy_catalog().unwrap();
    let (mut left, mut arrived) = ([None; 6], [None; 6]);
    // Half a second a tick, a half minute of the day.
    for tick in 0..2 * 24 * 60_u32 {
        let clock = test_clock(1, (tick / 2) as u16);
        agents.tick_with_parking(&allocator, &mut network, &mut graph, 0.5, &clock, &mut parking);
        for &(i, rides) in &commuters {
            if agents.transit[i] != TRANSIT_IN_BUILDING {
                left[i].get_or_insert(tick as f32 / 2.0);
                assert_eq!(agents.cycling[i], rides, "commuter {i}");
            } else if agents.current_building[i] == 1 {
                arrived[i].get_or_insert(tick as f32 / 2.0);
            }
        }
    }
    // Minutes before the due one, at leaving and at arriving.
    let early: Vec<[f32; 2]> = commuters
        .iter()
        .map(|&(i, _)| {
            let clock = &tuning.operational_clock;
            let due = agent_arrival_minute(&agents, i, &allocator, clock, &catalog).unwrap();
            [left[i], arrived[i]].map(|at| f32::from(due) - at.expect("everyone arrives"))
        })
        .collect();
    for pair in early.chunks(2) {
        // Everyone keeps the profile's buffer but for the slot it leaves in.
        for [_, arrival] in pair {
            assert!((0.0..=30.0).contains(arrival), "ridden and walked: {pair:?} minutes early");
        }
        assert!(pair[0][0] < pair[1][0], "who rides leaves later: {pair:?} minutes early");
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
        let seed = seed_of_a_rider(false);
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
