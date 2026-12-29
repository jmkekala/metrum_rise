// SPDX-License-Identifier: GPL-3.0-or-later

//! The 25 m truck and trailer in its lane and across the lane ends behind it (`TRAFFIC-50`).

use super::support::*;
use super::*;
use crate::config::{CAR_BODY_LENGTH_M, IDM_A_MAX, IDM_S_MIN, TRUCK_BODY_LENGTH_M, VAN_BODY_LENGTH_M};
use crate::simulation::economy::agents::tick::{lane_body, tail_looks};

const CAR: u8 = 0;
const TRUCK: u8 = VEHICLE_FREIGHT_DELIVERY;
const VAN: u8 = VEHICLE_FREIGHT_VAN;
const COMBINATION: u8 = VEHICLE_FREIGHT_COMBINATION;

/// A 1+1 street from node 0 through two four-way junctions (nodes 1 and 2) to node 3, its lanes
/// eastwards of set lengths: the two straight connectors and the block between the junctions.
struct Street {
    network: TransitNetwork,
    graph: RegionGraph,
    /// Street edges west to east.
    edges: [usize; 3],
    /// The way straight on: road lane, connector, block lane, connector, road lane.
    way: [usize; 5],
    /// The way south at the first junction: road lane, connector, arm lane.
    south: [usize; 3],
}

const SOUTH_END: u32 = 5;

fn street(connector_m: f32, block_m: f32) -> Street {
    let mut graph = RegionGraph::new();
    for (x, z) in [
        (-200.0, 0.0),
        (0.0, 0.0),
        (80.0, 0.0),
        (1_500.0, 0.0),
        (0.0, -200.0),
        (0.0, 900.0),
        (80.0, -200.0),
        (80.0, 200.0),
    ] {
        graph.add_node(Vector3::new(x, 0.0, z), NodeType::Junction);
    }
    let mut edge = |a: u32, b: u32| {
        let line = vec![graph.node(a).pos, graph.node(b).pos];
        let length = line[0].distance_to(line[1]);
        graph.add_edge(Edge {
            speed_limit: 14.0,
            physical_length: length,
            geometry: line.clone(),
            physical_geometry: line,
            ..create_test_edge(a, b)
        })
    };
    let edges = [edge(0, 1), edge(1, 2), edge(2, 3)];
    let south_edge = edge(1, SOUTH_END);
    for (a, b) in [(4, 1), (6, 2), (2, 7)] {
        edge(a, b);
    }
    graph.rebuild_adjacency_list();
    graph.rebuild_intersection_clips();
    let mut network = TransitNetwork::new();
    network.lane_system.rebuild(&mut graph);
    network.cch_graph = CchGraph::build(&graph);
    let road = |edge: usize| fwd_vehicle_lanes(&network, edge)[0];
    let connector = |from: usize, to: usize| {
        let lanes = &network.lane_system.lanes;
        *(lanes[from].next_lanes.iter())
            .find(|&&c| lanes[c].next_lanes.first() == Some(&to))
            .expect("a connector")
    };
    let [a, b, c] = edges.map(road);
    let s = road(south_edge);
    let way = [a, connector(a, b), b, connector(b, c), c];
    let south = [a, connector(a, s), s];
    for (lane, length) in [(way[1], connector_m), (way[3], connector_m), (way[2], block_m)] {
        network.lane_system.lanes[lane].length = length;
    }
    Street { network, graph, edges, way, south }
}

impl Street {
    // A vehicle of `class` on its road lane, bound along `path`.
    fn place(&self, agents: &mut AgentSystem, class: u8, d: f32, speed: f32, path: &[u32]) -> usize {
        let i = place_on_lane(agents, self.edges[0], self.way[0], d, speed);
        agents.vehicle_type[i] = class;
        agents.current_path[i] = path.to_vec();
        agents.recount_combinations();
        i
    }

    fn tick(&mut self, agents: &mut AgentSystem, delta: f32) {
        agents.tick(
            &BuildingAllocator::new(),
            &mut self.network,
            &mut self.graph,
            delta,
            &test_clock(0, 0),
        );
    }

    // Rear and front of vehicle `i`, measured along `way`; `None` off it.
    fn body(&self, agents: &AgentSystem, i: usize, way: &[usize]) -> Option<(f32, f32)> {
        let at = way.iter().position(|&lane| lane == agents.current_lane_id[i])?;
        let start: f32 = way[..at]
            .iter()
            .map(|&lane| self.network.lane_system.lanes[lane].length)
            .sum();
        let body = lane_body(agents.transit_mode[i], agents.vehicle_type[i]);
        let centre = start + body.centre(agents.lane_distance[i]);
        Some((centre - body.half, centre + body.half))
    }
}

// Brakes vehicle `i`, nothing ahead of it, at the ordinary rate in the next tick of `delta`
// seconds, or keeps it standing: the speed pass adds its one step of acceleration.
fn hold(agents: &mut AgentSystem, i: usize, delta: f32) {
    agents.speed[i] = (agents.speed[i] - 2.0 * IDM_A_MAX * delta).max(-IDM_A_MAX * delta);
}

type LaneState = (Vec<(u8, usize, u32, u32)>, Vec<Vec<(u32, usize, u32)>>);

// The lane and bucket state, bit for bit.
fn lane_state(agents: &AgentSystem) -> LaneState {
    (
        (0..agents.len())
            .map(|i| {
                (
                    agents.transit[i],
                    agents.current_lane_id[i],
                    agents.lane_distance[i].to_bits(),
                    agents.speed[i].to_bits(),
                )
            })
            .collect(),
        (agents.lane_buckets.iter())
            .map(|b| b.iter().map(|e| (e.0.to_bits(), e.1, e.2.to_bits())).collect())
            .collect(),
    )
}

#[test]
fn every_class_but_the_combination_keeps_its_body_about_its_lane_distance() {
    for vehicle in 0..=6u8 {
        let walker = lane_body(MODE_WALK, vehicle);
        assert_eq!((walker.back.to_bits(), walker.half), (0.0f32.to_bits(), 0.25));
    }
    for (vehicle, length) in [
        (0, CAR_BODY_LENGTH_M),
        (1, CAR_BODY_LENGTH_M),
        (2, CAR_BODY_LENGTH_M),
        (3, CAR_BODY_LENGTH_M),
        (TRUCK, TRUCK_BODY_LENGTH_M),
        (VAN, VAN_BODY_LENGTH_M),
    ] {
        let body = lane_body(MODE_CAR, vehicle);
        assert_eq!((body.back.to_bits(), body.half), (0.0f32.to_bits(), length * 0.5));
        assert_eq!(body.centre(17.3).to_bits(), 17.3f32.to_bits());
    }
    let body = lane_body(MODE_CAR, COMBINATION);
    assert_eq!((body.back, body.half, body.front()), (7.5, 12.5, 5.0));
}

/// Behind a standing combination in one lane a follower of every class stops 20 m, its own front
/// and the standstill gap behind the truck's point.
#[test]
fn a_follower_stops_behind_the_trailer_in_its_lane() {
    for class in [CAR, VAN, TRUCK, COMBINATION] {
        let mut street = street(14.0, 30.0);
        let mut agents = AgentSystem::new();
        let path = [0, 1, 2, 3];
        let lead = street.place(&mut agents, COMBINATION, 150.0, 0.0, &path);
        let follower = street.place(&mut agents, class, 60.0, 10.0, &path);
        for _ in 0..600 {
            hold(&mut agents, lead, 0.1);
            street.tick(&mut agents, 0.1);
        }
        assert_eq!(agents.lane_distance[lead], 150.0);
        let front = lane_body(MODE_CAR, class).front();
        let gap = agents.lane_distance[lead] - 20.0 - front - agents.lane_distance[follower];
        assert!(
            (IDM_S_MIN - 1e-3..IDM_S_MIN + 0.4).contains(&gap),
            "class {class}: {gap} m behind the trailer"
        );
    }
}

// What a convoy run saw.
#[derive(Default)]
struct Seen {
    // The least gap behind a combination.
    least: f32,
    // Ticks a tail lay over the lane end of the body behind it.
    over_a_lane_end: usize,
    // Of those, the ticks that body stood.
    stood_behind: usize,
}

// A convoy of every class drives the whole street; when `stop_and_go` its first car stands for 5 s
// of every 9 and each edge's limit falls to walking pace and rises again out of step with the
// others. After every tick no body behind a combination is nearer than the standstill gap to its
// tail, measured along the way. Without `rule` the tail rule is off and the gaps are only read.
fn drive_convoy(connector_m: f32, stop_and_go: bool, delta: f32, rule: bool) -> Seen {
    let mut street = street(connector_m, 30.0);
    let mut agents = AgentSystem::new();
    let label = format!("connectors {connector_m} m, stop and go {stop_and_go}, step {delta} s");
    // Front to rear.
    let convoy: Vec<usize> = [
        (CAR, 170.0),
        (COMBINATION, 160.0),
        (CAR, 135.0),
        (VAN, 128.0),
        (COMBINATION, 119.0),
        (TRUCK, 94.0),
        (COMBINATION, 84.0),
        (COMBINATION, 58.0),
        (CAR, 35.0),
        (CAR, 29.0),
    ]
    .into_iter()
    .map(|(class, d)| street.place(&mut agents, class, d, 10.0, &[0, 1, 2, 3]))
    .collect();
    let mut seen = Seen { least: f32::MAX, ..Default::default() };
    let way = street.way;
    let limit_ticks = (400.0 / delta) as usize;
    for tick in 0..limit_ticks {
        if stop_and_go {
            if tick as f32 * delta % 9.0 < 5.0 {
                hold(&mut agents, convoy[0], delta);
            }
            for (k, edge) in street.edges.into_iter().enumerate() {
                let phase = (tick as f32 * delta + 2.7 * k as f32) % (8.0 + k as f32);
                street.graph.edge_mut(edge).speed_limit = if phase < 4.0 { 1.0 } else { 14.0 };
            }
        }
        if !rule {
            agents.combinations = 0;
        }
        street.tick(&mut agents, delta);
        for pair in convoy.windows(2) {
            if agents.vehicle_type[pair[0]] != COMBINATION {
                continue;
            }
            let [lead, rear] = [0, 1].map(|k| street.body(&agents, pair[k], &way).expect(&label));
            let gap = lead.0 - rear.1;
            assert!(
                !rule || gap >= IDM_S_MIN - 1e-3,
                "{label}: tick {tick}, {gap} m between {pair:?}: lanes {:?}, points {:?}, bodies {lead:?} {rear:?}",
                [agents.current_lane_id[pair[0]], agents.current_lane_id[pair[1]]],
                [agents.lane_distance[pair[0]], agents.lane_distance[pair[1]]],
            );
            seen.least = seen.least.min(gap);
            let lane = agents.current_lane_id[pair[1]];
            let at = way.iter().position(|&l| l == lane).unwrap();
            let lane_end: f32 = way[..=at]
                .iter()
                .map(|&l| street.network.lane_system.lanes[l].length)
                .sum();
            if agents.current_lane_id[pair[0]] != lane && lead.0 < lane_end {
                seen.over_a_lane_end += 1;
                seen.stood_behind += usize::from(agents.speed[pair[1]] < 0.05);
            }
        }
        let last = *convoy.last().unwrap();
        if agents.current_lane_id[last] == way[4] {
            return seen;
        }
    }
    let places: Vec<_> = (convoy.iter())
        .map(|&i| (agents.current_lane_id[i], agents.lane_distance[i], agents.speed[i]))
        .collect();
    panic!("{label}: the convoy did not pass; way {way:?}, {places:?}");
}

/// Through junctions with connectors of 8, 14 and 20 m and a 30 m block between two of them, in
/// free flow and in stop and go, nothing ever comes nearer a trailer than the standstill gap.
#[test]
fn no_body_touches_a_trailer_across_the_lane_ends() {
    let mut over = 0;
    for connector_m in [8.0, 14.0, 20.0] {
        for stop_and_go in [false, true] {
            for delta in [1.0 / 60.0, 0.1, 0.25] {
                let seen = drive_convoy(connector_m, stop_and_go, delta, true);
                assert!(seen.least < 5.0, "bodies close up: {}", seen.least);
                over += seen.over_a_lane_end;
                if stop_and_go && connector_m == 8.0 {
                    assert!(seen.stood_behind > 0, "a head stands behind a tail over its lane end");
                }
            }
        }
    }
    assert!(over > 100, "tails lay over lane ends: {over}");
    // The same convoy without the rule drives into the trailers.
    let without = drive_convoy(8.0, true, 0.1, false).least;
    assert!(without < -5.0, "without the rule: {without}");
}

/// A combination turning south leaves its tail over the end of the road lane: the car going
/// straight on waits behind it, then drives on.
#[test]
fn a_tail_over_the_lane_end_holds_a_car_bound_another_way() {
    for connector_m in [8.0, 20.0] {
        let mut street = street(connector_m, 30.0);
        let (south, way) = (street.south, street.way);
        street.network.lane_system.lanes[south[1]].length = 20.0;
        let mut agents = AgentSystem::new();
        let lead = street.place(&mut agents, COMBINATION, 160.0, 8.0, &[0, 1, SOUTH_END]);
        let car = street.place(&mut agents, CAR, 135.0, 8.0, &[0, 1, 2, 3]);
        let end = street.network.lane_system.lanes[way[0]].length;
        let mut held = 0;
        for tick in 0..600 {
            street.tick(&mut agents, 0.1);
            let tail = street.body(&agents, lead, &south).unwrap().0;
            let front = street.body(&agents, car, &way).unwrap().1;
            if tail < end {
                assert!(
                    tail - front >= IDM_S_MIN - 1e-3,
                    "tick {tick}: front {front}, tail {tail}, lane end {end}"
                );
                held += usize::from(agents.current_lane_id[lead] != way[0]);
            }
        }
        assert!(held > 5, "the tail lay over the lane end for {held} ticks");
        assert_eq!(agents.current_lane_id[car], way[4], "the car drove on");
    }
}

/// A city without a combination never looks for a tail; one combination makes it look.
#[test]
fn no_combination_no_look_for_a_tail() {
    let run = |combination: bool| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .unwrap()
            .install(|| {
                let (mut network, mut graph, arms) = build_4way_junction(1, 1);
                let mut agents = AgentSystem::new();
                for (k, lanes) in arms.iter().enumerate() {
                    for queued in 0..5 {
                        let length = network.lane_system.lanes[lanes[0]].length;
                        let d = length - 5.0 - 9.0 * queued as f32;
                        let i = place_on_lane(&mut agents, k, lanes[0], d, 8.0);
                        agents.vehicle_type[i] = [CAR, TRUCK, VAN][queued % 3];
                        agents.current_node[i] = k as u32 + 1;
                        agents.current_path[i] = vec![k as u32 + 1, 0, (k as u32 ^ 1) + 1];
                    }
                }
                if combination {
                    agents.vehicle_type[4] = COMBINATION;
                    agents.recount_combinations();
                }
                let before = tail_looks();
                for _ in 0..500 {
                    agents.tick(
                        &BuildingAllocator::new(),
                        &mut network,
                        &mut graph,
                        0.1,
                        &test_clock(0, 0),
                    );
                }
                tail_looks() - before
            })
    };
    assert_eq!(run(false), 0);
    assert!(run(true) > 0);
}

/// The convoy's lane and bucket state repeats bit for bit, with 1 and with 3 workers, and goes on
/// alike when the derived lane state and the combination count are rebuilt mid-junction as a load
/// rebuilds them.
#[test]
fn a_combination_repeats_with_any_worker_count_and_after_a_rebuild() {
    let run = |threads: usize, rebuild: bool| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                let mut street = street(14.0, 30.0);
                let mut agents = AgentSystem::new();
                let lead = street.place(&mut agents, COMBINATION, 160.0, 10.0, &[0, 1, 2, 3]);
                for (class, d) in [(CAR, 136.0), (COMBINATION, 128.0), (TRUCK, 100.0), (CAR, 90.0)] {
                    street.place(&mut agents, class, d, 10.0, &[0, 1, 2, 3]);
                }
                let mut rebuilt = false;
                for _ in 0..400 {
                    street.tick(&mut agents, 0.1);
                    if rebuild && !rebuilt && agents.current_lane_id[lead] == street.way[1] {
                        let kept = lane_state(&agents);
                        agents.combinations = 0;
                        agents.recount_combinations();
                        agents.prepare_loaded_tick(&BuildingAllocator::new(), &street.network);
                        assert_eq!(lane_state(&agents), kept, "the rebuilt buckets");
                        rebuilt = true;
                    }
                }
                assert_eq!(rebuild, rebuilt);
                lane_state(&agents)
            })
    };
    let one = run(1, false);
    assert_eq!(one, run(1, false));
    assert_eq!(one, run(3, false));
    assert_eq!(one, run(1, true));
}

/// The count that turns the tail rule on follows spawns and removals.
#[test]
fn the_combination_count_follows_a_removal() {
    let street = street(14.0, 30.0);
    let mut agents = AgentSystem::new();
    let lead = street.place(&mut agents, COMBINATION, 100.0, 0.0, &[0, 1, 2, 3]);
    street.place(&mut agents, CAR, 50.0, 0.0, &[0, 1, 2, 3]);
    assert_eq!(agents.combinations, 1);
    agents.kill_agent(lead, &mut BuildingAllocator::new());
    assert_eq!(agents.combinations, 0);
}
