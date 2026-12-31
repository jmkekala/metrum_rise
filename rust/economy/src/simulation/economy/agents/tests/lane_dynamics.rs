// SPDX-License-Identifier: GPL-3.0-or-later

//! Lane buckets, frontage delay, and steady-state congestion tests.

use super::support::*;
use super::*;
use crate::simulation::LANE_CONFIGS;

#[test]
fn test_junction_gate_prevents_stacking() {
    for &(fwd, bkw, label) in LANE_CONFIGS {
        if fwd > 0 {
            check_connection_spacing_two_edge(fwd, bkw, label);
            check_connection_spacing_4way(fwd, bkw, label);
        }
    }
}

#[test]
fn test_frontage_node_no_uturn() {
    for &(fwd, bkw, label) in LANE_CONFIGS {
        if fwd > 0 {
            check_no_uturn_at_frontage(fwd, bkw, label);
        }
    }
}

// ── Lane bucket tests ─────────────────────────────────────────────────────────

/// Agents in the same lane must be sorted by lane_distance (ascending) after
/// each tick — the front agent must never have a smaller distance than the rear.
#[test]
fn test_lane_bucket_preserves_all_agents_in_sorted_order() {
    use crate::config::{CAR_BODY_LENGTH_M, IDM_S_MIN};
    let (mut network, mut graph, edge_idx, fwd_lane) = setup_straight_road();
    let mut agents = AgentSystem::new();
    let allocator = BuildingAllocator::new();

    // Place three agents in deliberately unsorted distance order.
    let _c = place_on_lane(&mut agents, edge_idx, fwd_lane, 80.0, 10.0); // front
    let _b = place_on_lane(&mut agents, edge_idx, fwd_lane, 50.0, 10.0); // middle
    let _a = place_on_lane(&mut agents, edge_idx, fwd_lane, 20.0, 10.0); // rear

    // Run a few ticks so IDM and overlap correction settle.
    for _ in 0..5 {
        agents.tick(&allocator, &mut network, &mut graph, 0.1, &test_clock(0, 0));
    }

    let expected = [_a, _b, _c].map(|i| (agents.lane_distance[i], i, CAR_BODY_LENGTH_M * 0.5));
    let bucket = &agents.lane_buckets[fwd_lane];
    assert_eq!(bucket.as_slice(), expected.as_slice());

    let min_sep = CAR_BODY_LENGTH_M + IDM_S_MIN;
    for pair in bucket.windows(2) {
        assert!(
            pair[1].0 - pair[0].0 >= min_sep - 0.01,
            "gap {:.3} m < min_sep {:.3} m",
            pair[1].0 - pair[0].0,
            min_sep,
        );
    }
}

/// Idle agents must not populate any lane bucket — dirty_lanes stays empty.
#[test]
fn test_lane_bucket_empty_for_idle_agents() {
    let (mut network, mut graph, _, _) = setup_straight_road();
    let mut agents = AgentSystem::new();
    let allocator = BuildingAllocator::new();

    // Spawn idle agents (home/work = MAX → safety scrub keeps them idle).
    for _ in 0..10 {
        agents.spawn_border_arrival_agent(usize::MAX, 0, 0.0, 0.0);
    }
    // Override transit to IDLE so no pathfinding fires.
    for i in 0..agents.agents.len() {
        agents.transit[i] = TRANSIT_IN_BUILDING;
    }

    agents.tick(&allocator, &mut network, &mut graph, 0.1, &test_clock(0, 0));

    assert!(
        agents.dirty_lanes.is_empty(),
        "idle agents must not mark any lane as dirty"
    );
}

/// Agents in lane 0 and lane 1 of a 2-lane road must not interfere.
/// After a tick, each agent's position must be influenced only by agents
/// in the same lane — the cross-lane gap must be unaffected by IDM.
#[test]
fn test_lane_bucket_multi_lane_independence() {
    // build_two_edge_road with fwd=2 gives two forward vehicle lanes.
    let (mut network, mut graph, fwd_lanes) = build_two_edge_road(2, 0);
    assert!(fwd_lanes.len() >= 2, "need at least 2 forward lanes");
    let lane0 = fwd_lanes[0];
    let lane1 = fwd_lanes[1];

    let mut agents = AgentSystem::new();
    let allocator = BuildingAllocator::new();

    // One agent per lane at the same distance, both at full speed.
    let a0 = place_on_lane(&mut agents, 0, lane0, 50.0, 14.0);
    let a1 = place_on_lane(&mut agents, 0, lane1, 50.0, 14.0);

    agents.tick(&allocator, &mut network, &mut graph, 0.5, &test_clock(0, 0));

    // Both should advance by roughly the same amount — neither should be
    // slowed down by the other since they are in separate lanes.
    let d0 = agents.lane_distance[a0];
    let d1 = agents.lane_distance[a1];
    assert!(
        (d0 - d1).abs() < 1.0,
        "lanes are independent: distances should match, got lane0={d0:.2} lane1={d1:.2}"
    );

    // After the tick, each lane's bucket must contain only its own agent.
    // Verify indirectly: neither agent was overlap-corrected by the other.
    assert!(d0 > 50.0, "lane0 agent should have advanced");
    assert!(d1 > 50.0, "lane1 agent should have advanced");
}

/// An on-road agent with `current_lane_id = usize::MAX` must not crash
/// and must not mark any lane as dirty.
#[test]
fn test_lane_bucket_invalid_lane_id_does_not_crash() {
    let (mut network, mut graph, edge_idx, _) = setup_straight_road();
    let mut agents = AgentSystem::new();
    let allocator = BuildingAllocator::new();

    // Spawn with a valid edge but invalid lane — matches the benchmark default.
    let i = agents.spawn_border_arrival_agent(usize::MAX, 0, 0.0, 0.0);
    agents.transit[i] = TRANSIT_NETWORK;
    agents.current_edge[i] = edge_idx;
    agents.current_lane_id[i] = usize::MAX;
    agents.lane_distance[i] = 10.0;
    agents.speed[i] = 5.0;
    agents.current_path[i] = vec![0u32, 1u32];
    agents.current_path_index[i] = 1;

    // Must not panic or access out-of-bounds memory.
    // The tick may assign the agent to a real lane (expected behaviour),
    // so we only assert the invariant that every entry in dirty_lanes is
    // a valid lane index.
    agents.tick(&allocator, &mut network, &mut graph, 0.1, &test_clock(0, 0));

    let lane_count = network.lane_system.lanes.len();
    for &lid in &agents.dirty_lanes {
        assert!(
            lid < lane_count,
            "dirty lane {lid} is out of bounds (lane_count={lane_count})"
        );
    }
}

/// `dirty_lanes` must contain each occupied lane ID exactly once, regardless
/// of how many agents share that lane.
#[test]
fn test_lane_bucket_dirty_lanes_no_duplicates() {
    let (mut network, mut graph, edge_idx, fwd_lane) = setup_straight_road();
    let mut agents = AgentSystem::new();
    let allocator = BuildingAllocator::new();

    // Place 5 agents spread across the same lane.
    for k in 0..5 {
        place_on_lane(&mut agents, edge_idx, fwd_lane, 10.0 + k as f32 * 15.0, 5.0);
    }

    agents.tick(&allocator, &mut network, &mut graph, 0.1, &test_clock(0, 0));

    let count = agents
        .dirty_lanes
        .iter()
        .filter(|&&l| l == fwd_lane)
        .count();
    assert_eq!(
        count, 1,
        "lane {fwd_lane} must appear in dirty_lanes exactly once, found {count}"
    );
}

#[test]
fn test_frontage_delay_cache_respects_fixed_cadence() {
    let (mut network, graph, edge_idx, fwd_lane) = setup_straight_road();
    let speed_limit = graph.edge(edge_idx).speed_limit;
    let mut agents = AgentSystem::new();
    let observed_speed = speed_limit * 0.5;

    place_on_lane(&mut agents, edge_idx, fwd_lane, 50.0, observed_speed);

    agents.update_frontage_delay_cache(&mut network, &graph, 0.5);
    assert_eq!(
        network.lane_system.lanes[fwd_lane].live_frontage_delay_s,
        0.0
    );

    agents.update_frontage_delay_cache(&mut network, &graph, 0.5);
    let penalty = network.lane_system.lanes[fwd_lane].live_frontage_delay_s;
    let expected =
        expected_frontage_delay_penalty_s(&network, &graph, edge_idx, fwd_lane, observed_speed, 1);
    assert!(
        (penalty - expected).abs() < 0.01,
        "expected first smoothed frontage penalty to be {expected:.3}s, got {penalty:.3}"
    );
}

#[test]
fn test_frontage_delay_cache_keeps_foot_lanes_at_zero() {
    let (mut network, graph, edge_idx, fwd_lane) = setup_straight_road();
    let speed_limit = graph.edge(edge_idx).speed_limit;
    let mut agents = AgentSystem::new();

    place_on_lane(&mut agents, edge_idx, fwd_lane, 50.0, speed_limit * 0.5);
    agents.update_frontage_delay_cache(&mut network, &graph, 1.0);

    let foot_lane = *network.lane_system.edge_lanes[&edge_idx]
        .iter()
        .find(|&&lid| {
            network.lane_system.lanes[lid].lane_type
                == crate::simulation::network::lanes::LaneType::Foot
        })
        .expect("foot lane");
    assert_eq!(
        network.lane_system.lanes[foot_lane].live_frontage_delay_s,
        0.0
    );
}

#[test]
fn test_frontage_delay_cache_applies_multiple_fixed_cadence_steps() {
    let (mut network, graph, edge_idx, fwd_lane) = setup_straight_road();
    let speed_limit = graph.edge(edge_idx).speed_limit;
    let mut agents = AgentSystem::new();
    let observed_speed = speed_limit * 0.5;

    place_on_lane(&mut agents, edge_idx, fwd_lane, 50.0, observed_speed);

    agents.update_frontage_delay_cache(&mut network, &graph, 2.0);
    let penalty = network.lane_system.lanes[fwd_lane].live_frontage_delay_s;
    let expected =
        expected_frontage_delay_penalty_s(&network, &graph, edge_idx, fwd_lane, observed_speed, 2);
    assert!(
        (penalty - expected).abs() < 0.01,
        "expected two fixed-cadence smoothing steps to produce {expected:.3}s, got {penalty:.3}"
    );
}

#[test]
fn test_frontage_delay_cache_decays_without_agents() {
    let (mut network, mut graph, _edge_idx, fwd_lane) = setup_straight_road();
    network.lane_system.lanes[fwd_lane].live_frontage_delay_s = 10.0;

    let mut agents = AgentSystem::new();
    let allocator = BuildingAllocator::new();
    agents.tick(&allocator, &mut network, &mut graph, 1.0, &test_clock(0, 0));

    let penalty = network.lane_system.lanes[fwd_lane].live_frontage_delay_s;
    assert!(
        (penalty - 7.5).abs() < 0.01,
        "expected empty-lane penalty to decay toward zero, got {penalty:.3}"
    );
}

/// Running many ticks with a platoon of cars must not compress distances to zero.
/// Positions must converge and stabilise, not collapse.
#[test]
fn test_overlap_correction_stable_over_many_ticks() {
    use crate::config::{CAR_BODY_LENGTH_M, IDM_S_MIN};
    let (mut network, mut graph, edge_idx, fwd_lane) = setup_straight_road();
    let mut agents = AgentSystem::new();
    let allocator = BuildingAllocator::new();

    let min_sep = CAR_BODY_LENGTH_M + IDM_S_MIN;
    let indices: Vec<usize> = (0..4)
        .map(|k| {
            place_on_lane(
                &mut agents,
                edge_idx,
                fwd_lane,
                20.0 + k as f32 * (min_sep + 1.0),
                5.0,
            )
        })
        .collect();

    for _ in 0..30 {
        agents.tick(&allocator, &mut network, &mut graph, 0.1, &test_clock(0, 0));
    }

    let mut dists: Vec<f32> = indices.iter().map(|&i| agents.lane_distance[i]).collect();
    dists.sort_by(|a, b| a.partial_cmp(b).unwrap());

    for pair in dists.windows(2) {
        assert!(
            pair[1] - pair[0] >= min_sep - 0.01,
            "gap {:.3} m collapsed below min_sep {min_sep:.3} m after 30 ticks",
            pair[1] - pair[0]
        );
    }
    // No agent should be pushed to or past zero.
    assert!(
        dists[0] >= 0.0,
        "rear agent must not be pushed behind start"
    );
}

/// `TRAFFIC-38`: a truck and the cars around it on one lane stand apart by both bodies' half
/// lengths and the standstill gap: 6.35 m between a car's and a truck's centres, 4.6 m between two
/// cars. Overlap correction pushes each rear body back from its leader by that pair's sum.
#[test]
fn traffic38_mixed_bodies_keep_both_half_lengths_apart() {
    use crate::config::{CAR_BODY_LENGTH_M, IDM_S_MIN, TRUCK_BODY_LENGTH_M};
    use crate::simulation::economy::agents::VEHICLE_FREIGHT_DELIVERY;
    let (mut network, mut graph, edge_idx, fwd_lane) = setup_straight_road();
    let mut agents = AgentSystem::new();
    let allocator = BuildingAllocator::new();
    // Rear to front: car, truck, car, car, each 1 m behind the next.
    let cars: Vec<usize> = [40.0, 41.0, 42.0, 43.0]
        .into_iter()
        .map(|d| place_on_lane(&mut agents, edge_idx, fwd_lane, d, 0.0))
        .collect();
    agents.vehicle_type[cars[1]] = VEHICLE_FREIGHT_DELIVERY;
    agents.tick(&allocator, &mut network, &mut graph, 0.1, &test_clock(0, 0));

    let length = |i: usize| {
        if i == cars[1] {
            TRUCK_BODY_LENGTH_M
        } else {
            CAR_BODY_LENGTH_M
        }
    };
    for pair in cars.windows(2) {
        let (rear, front) = (pair[0], pair[1]);
        assert_eq!(agents.current_lane_id[rear], fwd_lane);
        let need = 0.5 * (length(rear) + length(front)) + IDM_S_MIN;
        let gap = agents.lane_distance[front] - agents.lane_distance[rear];
        assert!(
            gap >= need - 0.01,
            "{rear} behind {front}: {gap:.3} < {need:.3}"
        );
    }
    // The bucket carries each body's half length.
    let halves: Vec<f32> = agents.lane_buckets[fwd_lane].iter().map(|e| e.2).collect();
    assert_eq!(halves, [2.25, 4.0, 2.25, 2.25]);
}

/// `TRAFFIC-38`: a queue standing at the old 2.7 m spacing (a city saved before real lengths)
/// settles in the first tick to the 4.6 m car spacing, every car on its lane, in its order and
/// at or past the lane start.
#[test]
fn traffic38_loaded_jam_at_old_spacing_settles_on_its_lane() {
    use crate::config::{CAR_BODY_LENGTH_M, IDM_S_MIN};
    let (mut network, mut graph, edge_idx, fwd_lane) = setup_straight_road();
    let mut agents = AgentSystem::new();
    let allocator = BuildingAllocator::new();
    // Thirty cars 2.7 m apart, the front one 200 m along the lane, standing.
    let queue: Vec<usize> = (0..30)
        .map(|k| place_on_lane(&mut agents, edge_idx, fwd_lane, 200.0 - k as f32 * 2.7, 0.0))
        .collect();
    agents.tick(&allocator, &mut network, &mut graph, 0.1, &test_clock(0, 0));

    let min_sep = CAR_BODY_LENGTH_M + IDM_S_MIN;
    for pair in queue.windows(2) {
        let (front, rear) = (pair[0], pair[1]);
        assert_eq!(
            agents.current_lane_id[rear], fwd_lane,
            "car {rear} left its lane"
        );
        let gap = agents.lane_distance[front] - agents.lane_distance[rear];
        assert!(gap >= min_sep - 0.01, "{rear} behind {front}: {gap:.3} m");
    }
    assert!(agents.lane_distance[queue[29]] >= 0.0);
}

/// Both arrival and final-agent removal clear retained occupancy.
#[test]
fn test_lane_bucket_cleared_after_agent_leaves_edge() {
    for remove_last_agent in [false, true] {
        let mut graph = RegionGraph::new();
        let start = graph.add_node(Vector3::ZERO, NodeType::Junction);
        let end = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);
        let edge_idx = graph.add_edge(create_test_edge(start, end));
        graph.rebuild_adjacency_list();
        let mut network = TransitNetwork::new();
        network.lane_system.rebuild(&mut graph);
        let fwd_lane = fwd_vehicle_lanes(&network, edge_idx)[0];
        let mut agents = AgentSystem::new();
        let mut allocator = BuildingAllocator::new();
        let i = place_on_lane(&mut agents, edge_idx, fwd_lane, 10.0, 5.0);
        agents.tick(&allocator, &mut network, &mut graph, 0.1, &test_clock(0, 0));
        assert!(!agents.lane_buckets[fwd_lane].is_empty());

        if remove_last_agent {
            agents.kill_agent(i, &mut allocator);
        } else {
            // Isolate the already-completed arrival, without running a new trip plan.
            agents.transit[i] = TRANSIT_IN_BUILDING;
            agents.current_lane_id[i] = usize::MAX;
        }
        for _ in 0..2 {
            agents.tick(&allocator, &mut network, &mut graph, 0.1, &test_clock(0, 0));
            assert!(agents.dirty_lanes.is_empty());
            assert!(agents.lane_buckets[fwd_lane].is_empty());
            assert_eq!(agents.lane_bucket_live_agent_count, 0);
        }
    }
}

/// With >500 distinct occupied lanes (above PAR_THRESHOLD), the parallel sort
/// must produce the same ordering as the sequential path would.
/// We verify by checking that all lane_distance values are monotone ascending
/// within each lane after a tick that exercises the parallel branch.
#[test]
fn test_lane_bucket_parallel_sort_matches_sequential_order() {
    // Build 510 single-lane edges so dirty_lanes will have 510 entries (> PAR_THRESHOLD=500).
    let mut graph = RegionGraph::new();
    let mut edges: Vec<usize> = Vec::new();
    // Chain: n0 → n1, n2 → n3, ... (each edge is independent, 2 nodes each)
    for k in 0..510usize {
        let x = k as f32 * 200.0;
        let na = graph.add_node(Vector3::new(x, 0.0, 0.0), NodeType::Junction);
        let nb = graph.add_node(Vector3::new(x + 100.0, 0.0, 0.0), NodeType::Junction);
        let e = Edge {
            sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
            parking: Default::default(),
            start_node: na,
            end_node: nb,
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
            class: EdgeClass::Standard,
            width: 7.0,
            fwd_lanes: 1,
            bkw_lanes: 1,
            speed_limit: 14.0,
            base_cost: 1.0,
            physical_length: 100.0,
            start_clip: 0.0,
            end_clip: 0.0,
            geometry: vec![Vector3::new(x, 0.0, 0.0), Vector3::new(x + 100.0, 0.0, 0.0)],
            physical_geometry: vec![Vector3::new(x, 0.0, 0.0), Vector3::new(x + 100.0, 0.0, 0.0)],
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
        };
        edges.push(graph.add_edge(e));
    }
    graph.rebuild_adjacency_list();

    let mut network = TransitNetwork::new();
    network.lane_system.rebuild(&mut graph);
    network.cch_graph = CchGraph::build(&graph);

    let mut agents = AgentSystem::new();
    let allocator = BuildingAllocator::new();

    // Place 2 agents per edge in reverse order so the sort has real work to do.
    for &eid in &edges {
        let fwd_lane = *network.lane_system.edge_lanes[&eid]
            .iter()
            .find(|&&lid| {
                let l = &network.lane_system.lanes[lid];
                l.is_fwd && l.lane_type == crate::simulation::network::lanes::LaneType::Vehicle
            })
            .expect("forward vehicle lane");
        let edge = graph.edge(eid);
        let (na, nb) = (edge.start_node, edge.end_node);
        for &(dist, spd) in &[(70.0f32, 5.0f32), (30.0f32, 5.0f32)] {
            let i = agents.spawn_border_arrival_agent(usize::MAX, na, 0.0, 0.0);
            agents.transit[i] = TRANSIT_NETWORK;
            agents.current_edge[i] = eid;
            agents.current_lane_id[i] = fwd_lane;
            agents.lane_distance[i] = dist;
            agents.speed[i] = spd;
            agents.current_path[i] = vec![na, nb];
            agents.current_path_index[i] = 1;
        }
    }

    agents.tick(&allocator, &mut network, &mut graph, 0.1, &test_clock(0, 0));

    // Build an independent sequential reference from authoritative agent state, then compare
    // the actual retained buckets. Sorting a copy and only checking that copy is tautological.
    let mut expected: std::collections::HashMap<usize, Vec<LaneEntry>> =
        std::collections::HashMap::new();
    for i in 0..agents.agents.len() {
        assert_eq!(agents.transit[i], TRANSIT_NETWORK);
        expected
            .entry(agents.current_lane_id[i])
            .or_default()
            .push((agents.lane_distance[i], i, agents.lane_half_length_of(i)));
    }
    assert_eq!(expected.len(), edges.len());
    assert_eq!(agents.dirty_lanes.len(), expected.len());
    for (lid, mut bucket) in expected {
        bucket.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        assert_eq!(agents.lane_buckets[lid], bucket, "lane {lid}");
    }
}

/// The occupancy snapshot kept across appends and swap-removes (`SIM-02-K` part 4) equals a
/// rebuild from every agent, and the ticks after it move every agent as a rebuilt one does.
/// Covers a covered agent leaving, an appended agent taking a covered agent's slot, the last
/// agent leaving and an append read at the tick start.
#[test]
fn lane_buckets_kept_across_appends_and_swap_removes_equal_a_rebuild() {
    let run = |rebuild: bool| {
        let (mut network, mut graph, lanes) = build_two_edge_road(2, 0);
        let mut agents = AgentSystem::new();
        let mut allocator = BuildingAllocator::new();
        let clock = test_clock(0, 0);
        for k in 0..8 {
            place_on_lane(&mut agents, 0, lanes[k % 2], 10.0 + 9.0 * k as f32, 8.0);
            agents.spawn_housed_agent(usize::MAX, 0.0, 0.0);
        }
        agents.tick(&allocator, &mut network, &mut graph, 0.1, &clock);
        agents.kill_agent(2, &mut allocator);
        place_on_lane(&mut agents, 0, lanes[1], 4.0, 8.0);
        agents.kill_agent(4, &mut allocator);
        let last = agents.agents.len() - 1;
        agents.kill_agent(last, &mut allocator);
        place_on_lane(&mut agents, 0, lanes[0], 2.0, 8.0);
        assert!(agents.lane_bucket_snapshot_valid);
        assert_eq!(
            agents.lane_bucket_snapshot_agent_count,
            agents.agents.len() - 1
        );
        if rebuild {
            agents.invalidate_lane_bucket_snapshot();
        }
        // Compares the snapshot with a rebuild from every agent.
        agents.prepare_lane_buckets_for_test(&network);
        let buckets: Vec<_> = lanes
            .iter()
            .map(|&lane| agents.lane_buckets[lane].clone())
            .collect();
        for _ in 0..6 {
            agents.tick(&allocator, &mut network, &mut graph, 0.1, &clock);
        }
        let state: Vec<_> = (0..agents.agents.len())
            .map(|i| {
                (
                    agents.transit[i],
                    agents.current_lane_id[i],
                    agents.lane_distance[i].to_bits(),
                    agents.speed[i].to_bits(),
                )
            })
            .collect();
        (buckets, state)
    };
    assert_eq!(run(false), run(true));
}

/// An agent appended after the snapshot and moved into it by a swap-remove leaves the lane
/// buckets when the prepopulated city places it at home (`ROAD-68-K24`): writing its transit
/// first left its entry behind, and the 13,000-resident city's lane check failed on it.
#[test]
fn arrival_carrier_placed_at_home_leaves_the_lane_snapshot() {
    let (mut network, mut graph, lanes) = build_two_edge_road(2, 0);
    let mut agents = AgentSystem::new();
    let mut allocator = BuildingAllocator::new();
    for k in 0..4 {
        place_on_lane(&mut agents, 0, lanes[k % 2], 10.0 + 9.0 * k as f32, 8.0);
    }
    agents.tick(&allocator, &mut network, &mut graph, 0.1, &test_clock(0, 0));
    place_on_lane(&mut agents, 0, lanes[0], 2.0, 8.0);
    agents.kill_agent(1, &mut allocator);
    assert!(agents.lane_bucket_snapshot_valid);
    assert_eq!(agents.lane_bucket_snapshot_agent_count, agents.agents.len());
    agents.place_arrival_carrier_at_home(1);
    // Compares the snapshot with a rebuild from every agent.
    agents.prepare_lane_buckets_for_test(&network);
}

/// The scrub and lane buckets prepared at load leave the first tick nothing to build, and the
/// ticks after it move every agent as without the preparation, bit for bit (`SIM-02-K`).
#[test]
fn lane_buckets_prepared_at_load_equal_the_first_ticks() {
    let run = |prepare: bool| {
        let (mut network, mut graph, lanes) = build_two_edge_road(2, 0);
        let mut agents = AgentSystem::new();
        let allocator = BuildingAllocator::new();
        for k in 0..8 {
            place_on_lane(&mut agents, 0, lanes[k % 2], 6.0 + 9.0 * k as f32, 8.0);
            agents.spawn_housed_agent(usize::MAX, 0.0, 0.0);
        }
        if prepare {
            agents.prepare_loaded_tick(&allocator, &network);
            assert!(agents.lane_bucket_snapshot_valid);
            assert_eq!(
                agents.last_building_ref_scrub_revision,
                allocator.building_ref_revision()
            );
        }
        for _ in 0..6 {
            agents.tick(&allocator, &mut network, &mut graph, 0.1, &test_clock(0, 0));
        }
        (0..agents.agents.len())
            .map(|i| {
                (
                    agents.transit[i],
                    agents.current_lane_id[i],
                    agents.lane_distance[i].to_bits(),
                    agents.speed[i].to_bits(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(run(true), run(false));
}

/// The parallel bucket fill, its overlap correction and the movement after it give the same
/// buckets, dirty-lane order and agent state with 1, 3 and 8 workers.
#[test]
fn parallel_lane_bucket_fill_is_independent_of_the_worker_count() {
    let run = |threads: usize| {
        let (mut network, mut graph, lanes) = build_two_edge_road(2, 0);
        let mut agents = AgentSystem::new();
        let allocator = BuildingAllocator::new();
        for k in 0..1_500 {
            if k % 3 == 0 {
                agents.spawn_housed_agent(usize::MAX, 0.0, 0.0);
            } else {
                place_on_lane(&mut agents, 0, lanes[k % 2], (k as f32 * 7.3) % 95.0, 6.0);
            }
        }
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        pool.install(|| {
            agents.prepare_lane_buckets_for_test(&network);
            for _ in 0..3 {
                agents.tick(&allocator, &mut network, &mut graph, 0.1, &test_clock(0, 0));
            }
        });
        let state: Vec<_> = (0..agents.agents.len())
            .map(|i| (agents.current_lane_id[i], agents.lane_distance[i].to_bits()))
            .collect();
        (
            lanes
                .iter()
                .map(|&lane| agents.lane_buckets[lane].clone())
                .collect::<Vec<_>>(),
            agents.dirty_lanes.clone(),
            state,
        )
    };
    let one = run(1);
    assert!(one.0.iter().all(|bucket| bucket.len() > 100));
    assert_eq!(one, run(3));
    assert_eq!(one, run(8));
}

/// The frontage delays' per-lane speed sums split by lane ranges, one per worker, still add
/// each lane's cars in agent order: the delays are bit for bit those of one worker, the
/// serial pass, with 3 and 8 workers (`SIM-02-K`).
#[test]
fn frontage_delay_sums_are_independent_of_the_worker_count() {
    let run = |threads: usize| {
        let (mut network, graph, _) = build_two_edge_road(3, 2);
        let vehicle_lanes: Vec<(usize, usize)> = network
            .lane_system
            .lanes
            .iter()
            .enumerate()
            .filter(|(_, lane)| {
                lane.lane_type == crate::simulation::network::lanes::LaneType::Vehicle
            })
            .map(|(lane_id, lane)| (lane.edge_id, lane_id))
            .collect();
        assert!(vehicle_lanes.len() >= 8);
        let mut agents = AgentSystem::new();
        // Speeds whose f32 sums depend on the order they are added in.
        for k in 0..2_000 {
            let (edge, lane) = vehicle_lanes[(k * 7) % vehicle_lanes.len()];
            let speed = 0.37 + (k as f32 * 0.618).fract() * 9.0 + 1.0e-4 * (k % 13) as f32;
            place_on_lane(&mut agents, edge, lane, (k as f32 * 3.1) % 95.0, speed);
        }
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| agents.update_frontage_delay_cache(&mut network, &graph, 1.0));
        network
            .lane_system
            .lanes
            .iter()
            .map(|lane| lane.live_frontage_delay_s.to_bits())
            .collect::<Vec<_>>()
    };
    let one = run(1);
    assert!(one.iter().filter(|&&bits| bits != 0).count() >= 8);
    assert_eq!(one, run(3));
    assert_eq!(one, run(8));
}

/// A van takes 6 m of its lane: a truck, a van, a car and a van queue at both half lengths and the
/// standstill gap, and a lane holds as many standing vans as 6.1 m fits into it.
#[test]
fn a_van_follows_and_fills_a_lane_with_a_six_metre_body() {
    use crate::config::{
        CAR_BODY_LENGTH_M, IDM_S_MIN, TRUCK_BODY_LENGTH_M, VAN_BODY_LENGTH_M,
    };
    use crate::simulation::economy::agents::tick::{lane_attach_slot_clear, lane_half_length};
    use crate::simulation::economy::agents::{
        MODE_CAR, MODE_WALK, VEHICLE_AMBULANCE, VEHICLE_FREIGHT_DELIVERY, VEHICLE_FREIGHT_VAN,
        VEHICLE_HEARSE,
    };
    assert_eq!(lane_half_length(MODE_CAR, VEHICLE_FREIGHT_VAN), 3.0);
    assert_eq!(lane_half_length(MODE_CAR, VEHICLE_HEARSE), 3.0);
    assert_eq!(lane_half_length(MODE_CAR, VEHICLE_AMBULANCE), 3.0);
    assert_eq!(lane_half_length(MODE_CAR, VEHICLE_FREIGHT_DELIVERY), 4.0);
    assert_eq!(lane_half_length(MODE_CAR, 3), 2.25);
    assert_eq!(lane_half_length(MODE_WALK, VEHICLE_FREIGHT_VAN), 0.25);

    let (mut network, mut graph, edge_idx, fwd_lane) = setup_straight_road();
    let mut agents = AgentSystem::new();
    let allocator = BuildingAllocator::new();
    // Rear to front, each 1 m behind the next.
    let queue: Vec<(usize, f32)> = [
        (40.0, VEHICLE_FREIGHT_DELIVERY, TRUCK_BODY_LENGTH_M),
        (41.0, VEHICLE_FREIGHT_VAN, VAN_BODY_LENGTH_M),
        (42.0, 0, CAR_BODY_LENGTH_M),
        (43.0, VEHICLE_FREIGHT_VAN, VAN_BODY_LENGTH_M),
    ]
    .into_iter()
    .map(|(d, vehicle, length)| {
        let i = place_on_lane(&mut agents, edge_idx, fwd_lane, d, 0.0);
        agents.vehicle_type[i] = vehicle;
        (i, length)
    })
    .collect();
    agents.tick(&allocator, &mut network, &mut graph, 0.1, &test_clock(0, 0));
    for pair in queue.windows(2) {
        let ((rear, rear_length), (front, front_length)) = (pair[0], pair[1]);
        let need = 0.5 * (rear_length + front_length) + IDM_S_MIN;
        let gap = agents.lane_distance[front] - agents.lane_distance[rear];
        assert!(gap >= need - 0.01, "{rear} behind {front}: {gap:.3} < {need:.3}");
    }
    let halves: Vec<f32> = agents.lane_buckets[fwd_lane].iter().map(|e| e.2).collect();
    assert_eq!(halves, [4.0, 3.0, 2.25, 3.0]);

    // Capacity: standing nose to tail, vans take 6.1 m each and trucks 8.1 m.
    let held = |half: f32| {
        let mut bucket = Vec::new();
        let mut d = half;
        while d + half <= 122.0 {
            if lane_attach_slot_clear(&bucket, d, half) {
                bucket.push((d, bucket.len(), half));
            }
            d += 0.05;
        }
        bucket.len()
    };
    assert_eq!((held(3.0), held(4.0)), (19, 15));
}

// The tick lengths the game runs, in seconds.
fn tick_lengths() -> impl Iterator<Item = f32> {
    use crate::simulation::core::time::SIMULATION_SPEED_STEPS;
    SIMULATION_SPEED_STEPS.into_iter().filter(|&step| step > 0.0).map(|step| step / 60.0)
}

// The least distance between the centres of an ambulance and a car behind or before it.
fn ambulance_to_car() -> f32 {
    use crate::config::{CAR_BODY_LENGTH_M, IDM_S_MIN, VAN_BODY_LENGTH_M};
    0.5 * (VAN_BODY_LENGTH_M + CAR_BODY_LENGTH_M) + IDM_S_MIN
}

/// An ambulance at its full speed comes up to a standing car (`CIV-04`): it stops right behind it by
/// its own speed, so nothing moves it back, at every tick length and on every limit.
#[test]
fn an_ambulance_stops_behind_a_standing_car_at_every_game_speed() {
    use crate::config::{IDM_A_MAX, KMH_TO_MPS};
    use crate::simulation::economy::agents::{ON_CALL_SPEED_FACTOR, VEHICLE_AMBULANCE};
    use crate::simulation::network::road_types::SPEEDS_KMH;
    for kmh in SPEEDS_KMH {
        for dt in tick_lengths() {
            let (mut network, mut graph, edge, lane) = setup_straight_road();
            let limit = f32::from(kmh) * KMH_TO_MPS;
            graph.edge_mut(edge).speed_limit = limit;
            let mut agents = AgentSystem::new();
            let car = place_on_lane(&mut agents, edge, lane, 400.0, 0.0);
            let ambulance = place_on_lane(&mut agents, edge, lane, 20.0, limit);
            agents.vehicle_type[ambulance] = VEHICLE_AMBULANCE;
            let mut fastest = 0.0_f32;
            for _ in 0..(80.0 / dt) as usize {
                // The speed pass adds its one step of acceleration.
                agents.speed[car] = -IDM_A_MAX * dt;
                let was = agents.lane_distance[ambulance];
                agents.tick(&BuildingAllocator::new(), &mut network, &mut graph, dt, &test_clock(0, 0));
                let (now, speed) = (agents.lane_distance[ambulance], agents.speed[ambulance]);
                let gap = agents.lane_distance[car] - now - ambulance_to_car();
                assert!(gap > -1e-3, "{kmh} km/h, {dt} s: {gap} m");
                assert!((now - was - speed * dt).abs() < 1e-3, "{kmh} km/h, {dt} s: moved back");
                fastest = fastest.max(speed / limit);
            }
            assert!(
                fastest > 1.3 && fastest <= ON_CALL_SPEED_FACTOR + 1e-5,
                "{kmh} km/h, {dt} s: {fastest} times the limit"
            );
            assert_eq!(agents.lane_distance[car], 400.0);
            let gap = 400.0 - agents.lane_distance[ambulance] - ambulance_to_car();
            assert!(gap < 0.1 && agents.speed[ambulance] < 0.1, "{kmh} km/h, {dt} s: {gap} m short");
        }
    }
}

/// A car that stands behind another changes into the lane of an ambulance at its full speed, which may
/// be anywhere behind: the two never overlap and the ambulance never drives through it (`CIV-04`).
#[test]
fn an_ambulance_keeps_off_a_car_that_changes_into_its_lane() {
    use crate::config::{IDM_A_MAX, KMH_TO_MPS};
    use crate::simulation::economy::agents::{ON_CALL_SPEED_FACTOR, VEHICLE_AMBULANCE};
    let mut failed = Vec::new();
    for kmh in [50.0, 80.0, 120.0] {
        for dt in tick_lengths() {
            let speed = kmh * KMH_TO_MPS * ON_CALL_SPEED_FACTOR;
            let mut changed = 0;
            for behind in (0..120).map(|k| ambulance_to_car() + 0.05 + 0.5 * k as f32) {
                let (mut network, mut graph) = setup_straight_lanes(2);
                graph.edge_mut(0).speed_limit = kmh * KMH_TO_MPS;
                let lanes = fwd_vehicle_lanes(&network, 0);
                let lane_idx = |lane: &usize| network.lane_system.lanes[*lane].lane_idx.abs();
                let inner = *lanes.iter().min_by_key(|lane| lane_idx(lane)).unwrap();
                let outer = *lanes.iter().max_by_key(|lane| lane_idx(lane)).unwrap();
                let at = 300.0;
                let mut agents = AgentSystem::new();
                let stands = place_on_lane(&mut agents, 0, outer, at + 5.0, 0.0);
                let car = place_on_lane(&mut agents, 0, outer, at, 0.0);
                let ambulance = place_on_lane(&mut agents, 0, inner, at - behind, speed);
                agents.vehicle_type[ambulance] = VEHICLE_AMBULANCE;
                agents.overtake_cooldown_s[ambulance] = f32::MAX;
                agents.overtake_blocked_time_s[car] = 60.0;
                for _ in 0..(3.0 / dt).ceil() as usize {
                    agents.speed[stands] = -IDM_A_MAX * dt;
                    let before = agents.current_lane_id[car] == inner;
                    let was = agents.lane_distance[car] - agents.lane_distance[ambulance];
                    agents.tick(&BuildingAllocator::new(), &mut network, &mut graph, dt, &test_clock(0, 0));
                    if [car, ambulance].iter().any(|&i| agents.current_lane_id[i] != inner) {
                        if before || agents.current_lane_id[ambulance] != inner {
                            break;
                        }
                        continue;
                    }
                    changed += usize::from(!before);
                    let gap = agents.lane_distance[car] - agents.lane_distance[ambulance];
                    if was > 0.0 && gap < ambulance_to_car() - 1e-3 {
                        failed.push((kmh, dt, behind, was, gap));
                        break;
                    }
                }
            }
            assert!(changed > 0, "{kmh} km/h, {dt} s: the car never changed lanes");
        }
    }
    assert!(failed.is_empty(), "{} overlap: {:?}", failed.len(), &failed[..failed.len().min(30)]);
}

/// An ambulance above the limit is no faster than the limit to the lane's delay (`CIV-04`): the slow
/// car beside it counts in full.
#[test]
fn an_ambulance_hides_no_congestion() {
    use crate::simulation::economy::agents::{ON_CALL_SPEED_FACTOR, VEHICLE_AMBULANCE};
    let (mut network, graph, edge, lane) = setup_straight_road();
    let limit = graph.edge(edge).speed_limit;
    let mut agents = AgentSystem::new();
    place_on_lane(&mut agents, edge, lane, 50.0, limit * 0.2);
    let ambulance = place_on_lane(&mut agents, edge, lane, 20.0, limit * ON_CALL_SPEED_FACTOR);
    agents.vehicle_type[ambulance] = VEHICLE_AMBULANCE;
    agents.update_frontage_delay_cache(&mut network, &graph, 1.0);
    let expected = expected_frontage_delay_penalty_s(&network, &graph, edge, lane, limit * 0.6, 1);
    let delay = network.lane_system.lanes[lane].live_frontage_delay_s;
    assert!(expected > 0.0 && (delay - expected).abs() < 1e-3, "{delay} for {expected}");
}
