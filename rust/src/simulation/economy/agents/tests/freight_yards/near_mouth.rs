// SPDX-License-Identifier: GPL-3.0-or-later

//! Crossing a truck length from a junction mouth (`PARK-37`): a 1+1 road, edge 0, between two
//! T junctions whose arms run north, away from the buildings on its south side (side -1, the
//! eastbound lane their near lane). A gate 8 m from the lanes' end is crossed to and from: a truck
//! leaves one 8.6 m before the east mouth across the road, and one enters one 8 m past the west
//! mouth from the far lane while a car comes off the connector onto the lane it crosses, which
//! the gap test cannot see there: the bodies never overlap and the car is held. The 30 s give-up
//! still drives on, and with no dock free the truck turns for the line on the gate's side.

use super::super::support::{bkw_vehicle_lanes, create_test_edge, fwd_vehicle_lanes};
use super::*;
use crate::config::CAR_BODY_LENGTH_M;
use crate::simulation::economy::agents::tick::{CROSSING_GAVE_UP, CROSSING_GIVE_UP_S};
use crate::simulation::network::types::VehicleFrontageAccess;

// Edge 0 runs from the west junction at x 0 to the east junction at `ROAD_M`.
const ROAD_M: f32 = 300.0;
// The arms' length beyond each junction.
const ARM_M: f32 = 100.0;
// Edge 1, the west arm: from its dead end at x -`ARM_M` into the west junction.
const WEST_ARM: usize = 1;

// The road and its junctions: edge 0, then per junction the arm on (west arm into the junction,
// east arm out of it) and the arm north.
fn road_between_junctions() -> (TransitNetwork, RegionGraph) {
    let mut graph = RegionGraph::new();
    let node = |graph: &mut RegionGraph, x: f32, z: f32| {
        graph.add_node(Vector3::new(x, 0.0, z), NodeType::Junction)
    };
    let edge = |graph: &mut RegionGraph, s: u32, e: u32| {
        let (a, b) = (graph.node(s).pos, graph.node(e).pos);
        let length = a.distance_to(b);
        graph.add_edge(Edge {
            base_cost: length / 14.0,
            speed_limit: 14.0,
            physical_length: length,
            geometry: vec![a, b],
            physical_geometry: vec![a, b],
            ..create_test_edge(s, e)
        })
    };
    let west = node(&mut graph, 0.0, 0.0);
    let east = node(&mut graph, ROAD_M, 0.0);
    assert_eq!(edge(&mut graph, west, east), 0);
    let west_end = node(&mut graph, -ARM_M, 0.0);
    assert_eq!(edge(&mut graph, west_end, west), WEST_ARM);
    let north = node(&mut graph, 0.0, -ARM_M);
    edge(&mut graph, west, north);
    let east_end = node(&mut graph, ROAD_M + ARM_M, 0.0);
    edge(&mut graph, east, east_end);
    let north = node(&mut graph, ROAD_M, -ARM_M);
    edge(&mut graph, east, north);
    graph.rebuild_adjacency_list();
    graph.rebuild_intersection_clips();
    let mut network = TransitNetwork::new();
    network.lane_system.rebuild(&mut graph);
    network.cch_graph = CchGraph::build(&graph);
    (network, graph)
}

// The x of edge 0's vehicle lanes' ends nearest its middle, at the west and east mouths: the
// clearance counts from these.
fn mouths(network: &TransitNetwork) -> (f32, f32) {
    let ends: Vec<f32> = [fwd_vehicle_lanes(network, 0), bkw_vehicle_lanes(network, 0)]
        .concat()
        .into_iter()
        .flat_map(|lane| {
            let geometry = &network.lane_system.lanes[lane].geometry;
            [geometry[0].x, geometry[geometry.len() - 1].x]
        })
        .collect();
    let west = ends
        .iter()
        .copied()
        .filter(|&x| x < ROAD_M * 0.5)
        .fold(f32::MIN, f32::max);
    let east = ends
        .iter()
        .copied()
        .filter(|&x| x > ROAD_M * 0.5)
        .fold(f32::MAX, f32::min);
    // Both junctions clip the lanes: the gates below lie near real mouths.
    assert!(
        west > 1.0 && east < ROAD_M - 1.0,
        "unclipped lanes: {west} {east}"
    );
    (west, east)
}

// The yard of [`yard_on`] on this road: the processor (building 0) at `xs[0]` and the grocery at
// `xs[1]`, each gate at `gates[k]` (x), with `docks` bays behind it.
fn mouth_yard(xs: [f32; 2], gates: [f32; 2], docks: [u32; 2]) -> Yard {
    let (network, graph) = road_between_junctions();
    yard_on(
        network,
        graph,
        xs,
        docks,
        [gates[0] - xs[0], gates[1] - xs[1]],
    )
}

fn lanes_of_road(yard: &Yard) -> (usize, usize) {
    (
        fwd_vehicle_lanes(&yard.network, 0)[0],
        bkw_vehicle_lanes(&yard.network, 0)[0],
    )
}

fn gate_access(yard: &Yard, building: usize) -> VehicleFrontageAccess {
    let handle = yard.allocator.building_handles.handle(building).to_bits();
    yard.allocator
        .freight_gate_entrance(handle, &yard.graph, &yard.network.lane_system)
        .unwrap()
        .vehicle_frontage_access
}

// The grocery's gate 8.0 m past the west mouth with one dock, the processor 60 m before the east
// junction: its trucks come west on the far lane.
fn grocery_by_the_west_mouth() -> Yard {
    let (network, _) = road_between_junctions();
    let (west, _) = mouths(&network);
    let gate = west + crate::config::TRUCK_BODY_LENGTH_M;
    let yard = mouth_yard([ROAD_M - 60.0, gate + 10.0], [ROAD_M - 60.0, gate], [0, 1]);
    assert_eq!(gate_access(&yard, 1), VehicleFrontageAccess::BothSides);
    yard
}

// The food factory `b26` of the 2026-11-27 dump: its gate 8.6 m before the lanes' end. Its truck,
// spawned in its dock and bound for a grocery to the west, leaves across the road onto the far
// lane, holding the near lane while it crosses.
#[test]
fn a_truck_leaves_a_gate_8_6_m_before_the_mouth_across_the_road() {
    let (network, _) = road_between_junctions();
    let (_, east) = mouths(&network);
    let gate = east - 8.6;
    let mut yard = mouth_yard([gate - 10.0, 120.0], [gate, 120.0], [1, 0]);
    assert_eq!(gate_access(&yard, 0), VehicleFrontageAccess::BothSides);
    let (eastbound, westbound) = lanes_of_road(&yard);
    let truck = yard.dispatch(0);
    assert_eq!(yard.phase(truck), ParkingTripPhase::PullOut);
    assert_eq!(
        yard.agents.agents.planned_attach_lane_id[truck] as usize, westbound,
        "it plans to join the far lane"
    );
    let mut crossed = false;
    yard.tick_until(|y| {
        let a = &y.agents.agents;
        crossed |= a.transit[truck] == crate::simulation::economy::agents::TRANSIT_ACCESS_EGRESS
            && a.crossing_lane[truck] as usize == eastbound;
        a.transit[truck] == TRANSIT_NETWORK
    });
    assert!(crossed, "it never crossed holding the near lane");
    assert_eq!(yard.agents.agents.current_lane_id[truck], westbound);
    let a = &yard.agents.agents;
    let lane = &yard.network.lane_system.lanes[westbound];
    let start = BuildingAllocator::sample_pos_on_lane(lane, 0.0);
    assert!(
        (Vector2::new(a.pos_x[truck], a.pos_y[truck]).x - (start.x - 8.6)).abs() < 1.0,
        "it joined the far lane beside its gate"
    );
}

// What one run of [`enter_with_a_car_off_the_connector`] saw.
#[derive(Debug, Default)]
struct Seen {
    // The tick the truck started across the eastbound lane.
    crossed_at: Option<usize>,
    // The car was on the junction's connector when the truck started across.
    car_on_connector: bool,
    // The car stood behind the crossing, on the connector or in the lane, while the truck held it.
    car_held: bool,
}

// A truck from the east bound for the grocery's dock 8 m past the west mouth: it crosses the
// eastbound lane from the far lane. With `car_at` a car is put on the west arm 30 m before its
// end at that tick, driving east through the junction onto the eastbound lane. Every tick the
// car on the eastbound lane is clear of the crossing's body; the truck docks and the car passes.
fn enter_with_a_car_off_the_connector(car_at: Option<usize>) -> Seen {
    let mut yard = grocery_by_the_west_mouth();
    let (eastbound, westbound) = lanes_of_road(&yard);
    let truck = yard.dispatch(0);
    let truck = yard.handle(truck);
    let mut seen = Seen::default();
    let mut car = None;
    for tick in 0..4_000 {
        if Some(tick) == car_at {
            car = Some(spawn_car_on_west_arm(&mut yard));
        }
        yard.tick();
        let i = yard
            .agents
            .resolve_agent(truck)
            .expect("the truck is under way");
        let a = &yard.agents.agents;
        if tick == 0 {
            assert_eq!(
                a.planned_detach_lane_id[i] as usize, westbound,
                "it comes on the far lane"
            );
        }
        // The crossing into the grocery's gate (its source's kerb stop is crossed from too).
        let entering =
            a.transit[i] == TRANSIT_ACCESS_INGRESS && a.crossing_lane[i] as usize == eastbound;
        let held = entering
            .then(|| {
                yard.agents.lane_buckets[eastbound]
                    .iter()
                    .find(|e| e.1 == i)
                    .copied()
            })
            .flatten();
        let c = car.and_then(|h| yard.agents.resolve_agent(h));
        if let (Some((crossing_d, _, half)), Some(c)) = (held, c) {
            if seen.crossed_at.is_none() {
                seen.car_on_connector =
                    a.transit[c] == crate::simulation::economy::agents::TRANSIT_INTERSECTION;
            }
            if a.current_lane_id[c] == eastbound {
                let apart = (a.lane_distance[c] - crossing_d).abs();
                assert!(
                    apart >= half + CAR_BODY_LENGTH_M * 0.5 - 1e-3,
                    "tick {tick}: the car at {} overlaps the crossing at {crossing_d}",
                    a.lane_distance[c]
                );
            }
            let behind = a.current_lane_id[c] != eastbound || a.lane_distance[c] < crossing_d;
            seen.car_held |= behind && a.speed[c] < 0.05;
        }
        if held.is_some() && seen.crossed_at.is_none() {
            seen.crossed_at = Some(tick);
        }
        let car_gone = car_at.is_none_or(|at| tick > at)
            && c.is_none_or(|c| a.current_edge[c] != 0 && a.current_edge[c] != WEST_ARM);
        if yard.phase(i) == ParkingTripPhase::AtDock && car_gone {
            assert!(seen.crossed_at.is_some(), "it docked without crossing");
            return seen;
        }
    }
    panic!("the truck never docked or the car never passed: {seen:?}");
}

// A car on the west arm's eastbound lane 30 m before its end at 10 m/s, bound east along the road
// for the east arm's dead end.
fn spawn_car_on_west_arm(yard: &mut Yard) -> AgentHandle {
    let lane = fwd_vehicle_lanes(&yard.network, WEST_ARM)[0];
    let d = yard.network.lane_system.lanes[lane].length - 30.0;
    let (start, junction) = (
        yard.graph.edge(WEST_ARM).start_node,
        yard.graph.edge(0).start_node,
    );
    let (east, end) = (yard.graph.edge(0).end_node, yard.graph.edge(3).end_node);
    let a = &mut yard.agents;
    let idx = a.spawn_border_arrival_agent(usize::MAX, start, 0.0, 0.0);
    a.transit_mode[idx] = MODE_CAR;
    a.agents
        .enter_lane(idx, &yard.network.lane_system, lane, d, start);
    a.speed[idx] = 10.0;
    a.current_path[idx] = vec![start, junction, east, end];
    a.current_path_index[idx] = 1;
    a.access_flags[idx] = ACCESS_PLAN_VALID | ACCESS_FREIGHT_BORDER_DESTINATION;
    a.freight_target_border_node[idx] = end;
    a.planned_detach_node[idx] = end;
    a.agent_handle(idx)
}

// The car comes off the connector at every moment around the truck's crossing, 8 s before it
// to 1 s after: in no tick do the bodies overlap, both get through, and in some runs the car is
// on the connector as the truck starts across (unseen by the gap test) and is held there or
// stopped short behind it.
#[test]
fn a_truck_crossing_8_m_past_a_mouth_holds_a_car_coming_off_the_connector() {
    let alone = enter_with_a_car_off_the_connector(None);
    let crossed_at = alone.crossed_at.unwrap();
    let runs: Vec<Seen> = (crossed_at.saturating_sub(80)..crossed_at + 10)
        .step_by(2)
        .map(|at| enter_with_a_car_off_the_connector(Some(at)))
        .collect();
    assert!(
        runs.iter().any(|s| s.car_on_connector),
        "the car was never on the connector as the truck started across"
    );
    assert!(
        runs.iter().any(|s| s.car_held),
        "the car was never held behind the crossing"
    );
}

// A truck waiting 8 m past the west mouth to cross gives up after `CROSSING_GIVE_UP_S` as
// anywhere else: it drives on through the junction from where it stands, comes back on the
// gate's own lane and docks, never crossing again on that leg.
#[test]
fn a_truck_waiting_to_cross_by_the_mouth_gives_up_and_drives_on() {
    let mut yard = grocery_by_the_west_mouth();
    let (eastbound, westbound) = lanes_of_road(&yard);
    let truck = yard.dispatch(0);
    yard.tick_until(|y| {
        let a = &y.agents.agents;
        a.current_lane_id[truck] == westbound
            && a.planned_detach_lane_d[truck] - a.lane_distance[truck] < 3.0
    });
    // A car just off the connector onto the lane it would cross, its wait all but over.
    let car = spawn_car_on_west_arm(&mut yard);
    let car = yard.agents.resolve_agent(car).unwrap();
    let a = &mut yard.agents;
    a.agents.enter_lane(
        car,
        &yard.network.lane_system,
        eastbound,
        0.5,
        yard.graph.edge(0).start_node,
    );
    a.current_path_index[car] = 2;
    a.speed[car] = crate::config::CAR_JUNCTION_SPEED_MS;
    a.crossing_wait_s[truck] = CROSSING_GIVE_UP_S - 0.05;
    let gave_up = yard.tick_until(|y| y.agents.agents.crossing_wait_s[truck] == CROSSING_GAVE_UP);
    assert!(
        gave_up < 30,
        "it never gave up: waited {}",
        yard.agents.agents.crossing_wait_s[truck]
    );
    let a = &yard.agents.agents;
    assert_eq!(a.transit[truck], TRANSIT_NETWORK);
    assert_eq!(a.current_lane_id[truck], westbound);
    assert_eq!(
        a.planned_detach_lane_id[truck] as usize, eastbound,
        "the new plan reaches the gate from its own side"
    );
    let mut came_back = false;
    let mut moved = false;
    let stood_at = at(&yard, truck);
    yard.tick_until(|y| {
        let a = &y.agents.agents;
        moved |= at(y, truck).distance_to(stood_at) > 1.0;
        came_back |= a.current_lane_id[truck] == eastbound;
        assert!(
            a.crossing_lane[truck] == u32::MAX,
            "it crossed after giving up"
        );
        y.phase(truck) == ParkingTripPhase::AtDock
    });
    assert!(moved && came_back, "it docked without driving round");
}

// The dock held, a truck from the east refused at the end of its line on the far lane takes
// `turn_for_near_line` 8 m past the mouth as anywhere: it drives round, waits in the line on the
// gate's side (its first place clamped to the lane's first half truck length), never across the
// road, and docks once the dock is free.
#[test]
fn a_truck_refused_a_dock_by_the_mouth_turns_for_the_line_on_the_gates_side() {
    let mut yard = grocery_by_the_west_mouth();
    let (eastbound, _) = lanes_of_road(&yard);
    let holder = yard.dispatch(0);
    yard.tick_until(|y| y.phase(holder) == ParkingTripPhase::AtDock);
    let truck = yard.dispatch_from(1, 0);
    let turns =
        || crate::debug::work::snapshot()[crate::debug::work::Work::FarSideGateTurns as usize];
    let before = turns();
    yard.tick_until(|y| {
        if y.phase(truck) == ParkingTripPhase::AtKerb {
            assert!(
                at(y, truck).y > 0.0,
                "it waits across the road at {:?}",
                at(y, truck)
            );
        }
        y.phase(truck) == ParkingTripPhase::AtKerb
            && y.agents.agents.planned_detach_lane_id[truck] as usize == eastbound
            && at(y, truck).distance_to(line_place(y, 1, 0)) < 0.05
    });
    assert!(turns() > before, "it never turned for the line");
    assert!(yard.check(0));
    yard.tick_until(|y| y.phase(truck) == ParkingTripPhase::AtDock);
}
