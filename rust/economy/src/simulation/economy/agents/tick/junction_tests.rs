// SPDX-License-Identifier: GPL-3.0-or-later

//! Junction priority and throughput on the real roadbed and movement pass.

use super::AgentSystem;
use crate::simulation::economy::agents::{VEHICLE_AMBULANCE, VEHICLE_FREIGHT_COMBINATION, VEHICLE_FREIGHT_DELIVERY, VEHICLE_FREIGHT_VAN, VEHICLE_HEARSE};
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::core::time::TimeSystem;
use crate::simulation::network::{TransitNetwork, graph::RegionGraph, lanes::LaneType};
use crate::simulation::network::roadbed::fixtures::hub_graph;
use godot::prelude::Vector2;

struct Hub {
    cars: AgentSystem,
    network: TransitNetwork,
    graph: RegionGraph,
    buildings: BuildingAllocator,
    time: TimeSystem,
}

impl Hub {
    fn new(arms: usize, main: bool) -> Self {
        let (mut graph, _) = hub_graph(&[0., 90., 180., 270.][..arms], (1, 1), false);
        if main {
            for road in [0, 2] {
                graph.edge_mut(road).fwd_lanes = 2;
                graph.edge_mut(road).bkw_lanes = 2;
                graph.edge_mut(road).width = 14.;
            }
        }
        let mut network = TransitNetwork::new();
        network.lane_system.rebuild(&mut graph);
        Self {
            cars: AgentSystem::new(), network, graph,
            buildings: BuildingAllocator::new(), time: TimeSystem::new(),
        }
    }

    fn add(&mut self, from: usize, to: usize, metres: f32) -> usize {
        let ls = &self.network.lane_system;
        let lane = ls.edge_lanes[&from].iter().copied().find(|&id| {
            let l = &ls.lanes[id];
            l.lane_type == LaneType::Vehicle && l.is_fwd == (self.graph.edge(from).end_node == 0)
                && l.next_lanes.iter().any(|&c| ls.lanes[ls.lanes[c].next_lanes[0]].edge_id == to)
        }).unwrap();
        let path = vec![from as u32 + 1, 0, to as u32 + 1];
        let id = self.cars.spawn_debug_car(path, ls, lane, Vector2::ZERO);
        self.cars.agents.lane_distance[id] = ls.lanes[lane].length - metres;
        self.cars.agents.speed[id] = 6.;
        id
    }

    fn step(&mut self) {
        self.cars.tick(&self.buildings, &mut self.network, &mut self.graph, 0.1, &self.time);
    }
}

#[test]
fn junction_busy_cross_and_tee_drain() {
    for arms in [3, 4] {
        let mut hub = Hub::new(arms, false);
        let mut trips = Vec::new();
        let mut last = 0;
        for tick in 0..3600 {
            if tick < 2400 && tick % 60 == 0 {
                for from in 0..arms {
                    let to = if arms == 3 && from == 1 { (tick / 60) % 2 * 2 } else { (from + 2) % 4 };
                    let car = hub.add(from, to, 65.);
                    trips.push((car, to, false));
                }
            }
            hub.step();
            for (car, to, done) in &mut trips {
                if !*done && hub.cars.agents.current_edge[*car] == *to {
                    last = tick;
                    *done = true;
                }
            }
            if tick >= 2400 && trips.iter().all(|t| t.2) {
                break;
            }
        }
        eprintln!("junction arms={arms} trips={} last tick={last}", trips.len());
        assert!(trips.iter().all(|t| t.2));
        // Same supply on the uncontrolled junctions, at 0.1 s per tick.
        let baseline = if arms == 3 { 2427 } else { 2420 };
        assert!(last * 7 <= baseline * 10, "less than 70% throughput");
    }
}

impl Hub {
    fn rectangle(&self, car: usize) -> (Vector2, Vector2) {
        use crate::simulation::network::lanes::geometry::agent_lane_position;
        let agents = &self.cars.agents;
        let lane = &self.network.lane_system.lanes[agents.current_lane_id[car]];
        let sample = |d| {
            let p = agent_lane_position(lane, d, None).unwrap();
            Vector2::new(p.x, p.z)
        };
        let d = agents.lane_distance[car];
        (sample(d), (sample(d + 0.1) - sample(d - 0.1)).normalized())
    }

    fn assert_separate(&self, a: usize, b: usize) {
        let (p, u) = self.rectangle(a);
        let (q, v) = self.rectangle(b);
        let reach = |axis: Vector2, dir: Vector2| {
            2.25 * dir.dot(axis).abs() + dir.cross(axis).abs()
        };
        assert!([u, v, Vector2::new(-u.y, u.x), Vector2::new(-v.y, v.x)]
            .iter().any(|&axis| (q - p).dot(axis).abs() >= reach(axis, u) + reach(axis, v) - 0.001),
            "overlap {a} at {p:?} {u:?} and {b} at {q:?} {v:?}");
    }

    fn through(&mut self, trips: &[(usize, usize, f32)]) -> Vec<usize> {
        for &(from, to, d) in trips {
            self.add(from, to, d);
        }
        let mut order = Vec::new();
        let mut passed = vec![false; trips.len()];
        for _ in 0..350 {
            self.step();
            for (i, &(_, to, _)) in trips.iter().enumerate() {
                if self.cars.agents.transit[i] == super::TRANSIT_INTERSECTION && !order.contains(&i) {
                    order.push(i);
                }
                passed[i] |= self.cars.agents.current_edge[i] == to;
                for j in 0..i {
                    if !passed[i] || !passed[j] {
                        self.assert_separate(i, j);
                    }
                }
            }
            if passed.iter().all(|&x| x) {
                return order;
            }
        }
        panic!("junction failed to drain {order:?}");
    }
}

#[test]
fn junction_rectangles_and_priority() {
    for delay in -20..=20 {
        let d = delay as f32 * 0.75;
        let order = Hub::new(4, false).through(&[(0, 2, 8. + d.max(0.)), (3, 1, 8. - d.min(0.))]);
        if delay == 0 {
            assert_eq!(order, [1, 0], "from the right");
        }
    }
    assert_eq!(Hub::new(4, true).through(&[(1, 3, 8.), (0, 2, 8.)]), [1, 0], "larger road");
    assert_eq!(Hub::new(4, false).through(&[(0, 1, 8.), (2, 0, 8.)]), [1, 0], "oncoming");
    assert_eq!(Hub::new(4, false).through(&[(0, 2, 8.), (3, 2, 8.)]), [1, 0], "merge");
    let order = Hub::new(4, false).through(&[(0, 2, 8.), (1, 3, 8.), (2, 0, 8.), (3, 1, 8.)]);
    assert_eq!(order.len(), 4);
    assert_eq!(order[0], 0);
}

#[test]
fn a_follower_keeps_off_the_car_that_starts_from_the_line() {
    // Two cars of one lane, the first standing at the line as a yielding head does: the second
    // stays behind it over the mouth, on the same turn and on one that parts from it.
    for (first, second) in [(2, 2), (1, 1), (3, 3), (2, 1), (2, 3), (1, 2), (3, 2), (1, 3), (3, 1)] {
        for gap in [7., 9., 12.] {
            let mut hub = Hub::new(4, false);
            let lead = hub.add(0, first, 2.3);
            hub.cars.agents.speed[lead] = 0.;
            let car = hub.add(0, second, 2.3 + gap);
            for tick in 0..350 {
                hub.step();
                hub.assert_separate(lead, car);
                if hub.cars.agents.current_edge[car] == second {
                    break;
                }
                assert!(tick < 349, "{first} {second} {gap}: the follower never came through");
            }
        }
    }
}

#[test]
fn the_wait_of_a_head_at_the_line_goes_on_until_it_has_left_it() {
    // It drives half its length on from the line before it is in the junction: a way that comes
    // clear and closes again in between must not cost it the time it has waited.
    let mut hub = Hub::new(4, true);
    let car = hub.add(1, 3, 2.3);
    hub.cars.agents.speed[car] = 0.;
    hub.add(0, 2, 20.);
    let mut waited = 0.;
    for _ in 0..200 {
        hub.step();
        if hub.cars.agents.transit[car] == super::TRANSIT_INTERSECTION {
            assert!(waited > 0.5, "it never waited: {waited}");
            return;
        }
        let now = hub.cars.agents.overtake_blocked_time_s[car];
        assert!(now >= waited, "its wait fell from {waited} to {now}");
        waited = now;
    }
    panic!("it never went");
}

use super::RoadBody;

impl Hub {
    fn body(&self, lane: usize, d: f32, speed: f32) -> RoadBody {
        use crate::simulation::network::lanes::geometry::agent_lane_position;
        let l = &self.network.lane_system.lanes[lane];
        let pos = agent_lane_position(l, d, None).unwrap();
        let ahead = agent_lane_position(l, d + 0.1, None).unwrap() - pos;
        RoadBody {
            id: 17, pos, dir: Vector2::new(ahead.x, ahead.z).normalized(),
            half_length: 2.25, half_width: 1., speed, siren: false,
        }
    }
}

#[test]
fn traffic_body_passes_slow_and_standing_then_returns() {
    for speed in [0., 1.5] {
        let mut hub = Hub::new(4, false);
        hub.graph.edge_mut(0).speed_limit = 12.;
        let car = hub.add(0, 2, 95.);
        let lane = hub.cars.current_lane_id[car];
        let mut followed = false;
        let mut passed = false;
        let mut returned = false;
        let mut was = (hub.cars.lane_distance[car], 0., 0.);
        for tick in 0..300 {
            let at = 39. + tick as f32 * speed * 0.1;
            let body = hub.body(lane, at, speed);
            hub.cars.set_road_bodies(&[body]);
            hub.step();
            let d = hub.cars.lane_distance[car];
            let side = hub.cars.road_offset(car).abs();
            was = assert_steers(&hub, car, was, tick);
            assert!(side >= 2. || (d - at).abs() >= 4.49, "contact at {tick}: {d}, {at}, {side}");
            followed |= d < at && hub.cars.speed[car] < 6.;
            passed |= d > at && side >= 2.;
            if passed && side == 0. {
                returned = true;
                break;
            }
        }
        assert!(followed && passed && returned, "speed {speed}: {followed} {passed} {returned}");
    }
}

#[test]
fn traffic_bodies_kerb_crosswise_and_gap() {
    let mut hub = Hub::new(4, false);
    let car = hub.add(0, 2, 80.);
    let lane = hub.cars.current_lane_id[car];
    let mut body = hub.body(lane, 50., 0.);
    body.dir = Vector2::new(-body.dir.y, body.dir.x);
    let gap = |hub: &mut Hub, bodies: &[RoadBody], ignore| {
        hub.cars.set_road_bodies(bodies);
        hub.step();
        hub.cars.road_bodies.gap(lane, 40., 2., Some(ignore))
    };
    assert!((gap(&mut hub, &[body], 99) - 7.).abs() < 0.01);
    assert_eq!(gap(&mut hub, &[body], 17), f32::MAX);
    let mut kerb = hub.body(lane, 46., 0.);
    kerb.id = 18;
    kerb.pos.x -= kerb.dir.y * 2.2;
    kerb.pos.z += kerb.dir.x * 2.2;
    assert!((gap(&mut hub, &[body, kerb], 99) - 7.).abs() < 0.01);
    assert_eq!(gap(&mut hub, &[kerb], 99), f32::MAX);
}

#[test]
fn junction_body_blocks_a_car() {
    let mut hub = Hub::new(4, false);
    let car = hub.add(0, 2, 8.);
    let turn = hub.cars.planned_connector(car, &hub.network, &hub.graph).unwrap();
    let body = hub.body(turn, hub.network.lane_system.lanes[turn].length * 0.5, 0.);
    hub.cars.set_road_bodies(&[body]);
    for _ in 0..50 {
        hub.step();
        assert_eq!(hub.cars.current_edge[car], 0);
    }
    hub.cars.set_road_bodies(&[]);
    for _ in 0..60 {
        hub.step();
    }
    assert_eq!(hub.cars.current_edge[car], 2);
}

#[test]
fn traffic_body_pass_waits_for_opposing_corridor() {
    let mut hub = Hub::new(4, false);
    hub.graph.edge_mut(0).speed_limit = 12.;
    let car = hub.add(0, 2, 95.);
    let ls = &hub.network.lane_system;
    let lane = hub.cars.current_lane_id[car];
    let other = ls.edge_lanes[&0].iter().copied()
        .find(|&id| id != lane && ls.lanes[id].lane_type == LaneType::Vehicle).unwrap();
    let stopped = hub.body(lane, 39., 0.);
    let mut oncoming = hub.body(other, ls.lanes[other].length - 53., 6.);
    oncoming.id = 21;
    hub.cars.set_road_bodies(&[stopped, oncoming]);
    for _ in 0..85 {
        hub.step();
        assert_eq!(hub.cars.road_offset(car), 0.);
        assert!(hub.cars.lane_distance[car] <= 34.51);
    }
    hub.cars.set_road_bodies(&[stopped]);
    for _ in 0..65 {
        hub.step();
    }
    assert!(hub.cars.lane_distance[car] > 44.);
}

#[test]
fn traffic_siren_eases_both_directions_aside_and_back() {
    let mut hub = Hub::new(4, false);
    hub.graph.edge_mut(0).speed_limit = 12.;
    let car = hub.add(0, 2, 65.);
    let lane = hub.cars.current_lane_id[car];
    let ls = &hub.network.lane_system;
    let other = ls.edge_lanes[&0].iter().copied()
        .find(|&id| id != lane && ls.lanes[id].lane_type == LaneType::Vehicle).unwrap();
    let oncoming = hub.cars.spawn_debug_car(vec![0, 1], ls, other, Vector2::ZERO);
    hub.cars.lane_distance[oncoming] = 15.;
    hub.cars.speed[oncoming] = 7.;
    let mut siren = hub.body(lane, 25., 14.);
    siren.siren = true;
    hub.cars.set_road_bodies(&[siren]);
    let mut previous = 0.;
    for _ in 0..18 {
        hub.step();
        let now = hub.cars.road_offset(car);
        assert!(now >= previous && now - previous <= 0.051);
        previous = now;
    }
    let facing = hub.cars.road_offset(oncoming);
    assert!(previous > facing && facing > 0.);
    assert!(previous + 1.1 < crate::config::LANE_WIDTH * 0.5);
    assert!(hub.cars.speed[car] <= 4.01);
    siren.pos = hub.body(lane, 95., 14.).pos;
    hub.cars.set_road_bodies(&[siren]);
    for _ in 0..16 {
        hub.step();
        let now = hub.cars.road_offset(car);
        assert!(now <= previous && previous - now <= 0.051);
        previous = now;
    }
    assert_eq!(previous, 0.);
    assert_eq!(hub.cars.road_offset(oncoming), 0.);
}

#[test]
fn a_siren_in_the_oncoming_lane_still_has_the_car_it_overtakes_aside() {
    let mut hub = Hub::new(4, false);
    hub.graph.edge_mut(0).speed_limit = 12.;
    let car = hub.add(0, 2, 65.);
    let lane = hub.cars.current_lane_id[car];
    let ls = &hub.network.lane_system;
    let other = ls.edge_lanes[&0].iter().copied()
        .find(|&id| id != lane && ls.lanes[id].lane_type == LaneType::Vehicle).unwrap();
    let mut siren = hub.body(lane, 45., 14.);
    siren.siren = true;
    siren.pos = hub.body(other, ls.lanes[other].length - 45., 0.).pos;
    hub.cars.set_road_bodies(&[siren]);
    for _ in 0..12 {
        hub.step();
    }
    assert!(hub.cars.road_offset(car) > 0.4, "{}", hub.cars.road_offset(car));
    assert!(hub.cars.speed[car] <= 4.01);
}

#[test]
fn junction_siren_holds_crossing_and_car_in_front() {
    let mut hub = Hub::new(4, false);
    let car = hub.add(0, 2, 9.);
    let other = hub.add(1, 3, 10.);
    let lane = hub.cars.current_lane_id[car];
    let mut siren = hub.body(lane, hub.network.lane_system.lanes[lane].length - 35., 16.);
    siren.siren = true;
    hub.cars.set_road_bodies(&[siren]);
    for _ in 0..50 {
        hub.step();
        assert_eq!(hub.cars.current_edge[car], 0);
        assert_eq!(hub.cars.current_edge[other], 1);
    }
    hub.cars.set_road_bodies(&[]);
    for _ in 0..120 {
        hub.step();
    }
    assert_eq!(hub.cars.current_edge[car], 2);
    assert_eq!(hub.cars.current_edge[other], 3);
}

#[test]
fn the_driver_behind_a_standing_player_is_told() {
    let mut hub = Hub::new(4, false);
    let car = hub.add(0, 2, 95.);
    let ls = &hub.network.lane_system;
    let lane = hub.cars.current_lane_id[car];
    let other = ls.edge_lanes[&0].iter().copied()
        .find(|&id| id != lane && ls.lanes[id].lane_type == LaneType::Vehicle).unwrap();
    let mut body = hub.body(lane, 39., 0.);
    body.id = u32::MAX;
    // Something stands beside it on the other side, so nobody can pass.
    let beside = hub.body(other, ls.lanes[other].length - 39., 0.);
    hub.cars.set_road_bodies(&[body, beside]);
    for _ in 0..200 {
        hub.step();
    }
    let held = hub.cars.driver_held_by(u32::MAX, &hub.network);
    assert!(held.is_some_and(|(_, waited, _)| waited > 5.), "{held:?}");
    hub.cars.set_road_bodies(&[beside]);
    hub.step();
    assert!(hub.cars.driver_held_by(u32::MAX, &hub.network).is_none());
}

#[test]
fn a_player_at_the_end_of_the_street_is_honked_at_later() {
    let mut hub = Hub::new(4, false);
    let car = hub.add(0, 2, 60.);
    let lane = hub.cars.current_lane_id[car];
    let mut body = hub.body(lane, hub.network.lane_system.lanes[lane].length - 6., 0.);
    body.id = u32::MAX;
    hub.cars.set_road_bodies(&[body]);
    let mut told = None;
    for _ in 0..400 {
        hub.step();
        if told.is_none() && hub.cars.driver_held_by(u32::MAX, &hub.network).is_some() {
            told = Some(hub.cars.agents.overtake_blocked_time_s[car]);
        }
    }
    let held = told.expect("nobody honks");
    assert!((4.0..4.5).contains(&held), "impatient after {held} s");
    assert_eq!(hub.cars.current_lane_id[car], lane, "no room to pass before the junction");
}

#[test]
fn a_car_that_has_waited_passes_close_before_the_junction() {
    let mut hub = Hub::new(4, false);
    let car = hub.add(0, 2, 95.);
    let lane = hub.cars.current_lane_id[car];
    let at = hub.network.lane_system.lanes[lane].length - 20.;
    // No lane changes on the last metres, which a car does not pass on at once.
    hub.network.lane_system.lanes[lane].solid_zone_m = 15.;
    let body = hub.body(lane, at, 0.);
    hub.cars.set_road_bodies(&[body]);
    let mut waited = 0f32;
    for _ in 0..500 {
        hub.step();
        waited = waited.max(hub.cars.agents.overtake_blocked_time_s[car]);
        if hub.cars.current_lane_id[car] != lane {
            assert!(waited > 7.9, "it waits first, not {waited} s");
            return;
        }
        let (d, side) = (hub.cars.lane_distance[car], hub.cars.road_offset(car).abs());
        assert!(side >= 2. || (d - at).abs() >= 4.45, "contact at {d}, {side}");
    }
    panic!("still waits at {}", hub.cars.lane_distance[car]);
}

#[test]
fn a_landed_helicopter_and_its_crew_stop_both_directions() {
    let mut hub = Hub::new(4, false);
    let car = hub.add(0, 2, 80.);
    let lane = hub.cars.current_lane_id[car];
    let ls = &hub.network.lane_system;
    let other = ls.edge_lanes[&0].iter().copied()
        .find(|&id| id != lane && ls.lanes[id].lane_type == LaneType::Vehicle).unwrap();
    let length = ls.lanes[other].length;
    let against = hub.cars.spawn_debug_car(vec![0, 1], &hub.network.lane_system, other, Vector2::ZERO);
    hub.cars.lane_distance[against] = 3.;
    // The helicopter in the car's lane, a medic in the other.
    let mut machine = hub.body(lane, length - 40., 0.);
    (machine.id, machine.half_length, machine.half_width) = (u32::MAX, 6.2, 3.5);
    let mut medic = hub.body(other, 30., 0.);
    (medic.id, medic.half_length, medic.half_width) = (u32::MAX - 1, 0.6, 0.6);
    hub.cars.set_road_bodies(&[medic, machine]);
    for _ in 0..400 {
        hub.step();
        assert!(hub.cars.lane_distance[car] < length - 40. - 6.2 - 2.25);
        assert!(hub.cars.lane_distance[against] < 30. - 0.6 - 2.25);
        assert_eq!(hub.cars.road_offset(car), 0.);
        assert_eq!(hub.cars.road_offset(against), 0.);
    }
    hub.cars.set_road_bodies(&[]);
    for _ in 0..200 {
        hub.step();
    }
    assert_ne!(hub.cars.current_lane_id[car], lane, "it drives on afterwards");
}

#[test]
fn a_car_joins_only_where_no_body_comes() {
    let mut hub = Hub::new(4, false);
    let car = hub.add(0, 2, 80.);
    let lane = hub.cars.current_lane_id[car];
    let mut clear = |d: f32, speed: f32| {
        let body = hub.body(lane, d, speed);
        hub.cars.set_road_bodies(&[body]);
        hub.step();
        hub.cars.road_bodies.join_clear(lane, 40., 2.25)
    };
    assert!(!clear(38., 0.));
    assert!(!clear(43., 0.));
    assert!(clear(25., 0.));
    assert!(!clear(25., 9.));
    assert!(clear(52., 9.));
}

#[test]
fn a_standing_body_is_passed_slowly_on_a_short_stretch() {
    let mut hub = Hub::new(4, false);
    hub.graph.edge_mut(0).speed_limit = 14.;
    let car = hub.add(0, 2, 95.);
    let lane = hub.cars.current_lane_id[car];
    let road = &hub.network.lane_system.lanes[lane];
    let at = road.length - road.solid_zone_m - 21.;
    let body = hub.body(lane, at, 0.);
    hub.cars.set_road_bodies(&[body]);
    let mut nearest = f32::MAX;
    for _ in 0..400 {
        hub.step();
        let (d, side) = (hub.cars.lane_distance[car], hub.cars.road_offset(car).abs());
        if hub.cars.current_lane_id[car] != lane {
            break;
        }
        if side == 0. && d < at {
            nearest = nearest.min(at - d - 4.5);
        }
        assert!(side == 0. || hub.cars.speed[car] <= 5.01, "passes at {}", hub.cars.speed[car]);
        assert!(side >= 2. || (d - at).abs() >= 4.49, "contact at {d}, {side}");
    }
    assert!((3.8..5.0).contains(&nearest), "stands {nearest} m behind");
    assert_ne!(hub.cars.current_lane_id[car], lane, "it passed and drove on");
}

// The car's sideways moves are steering: never without driving, never steeper than a full lock.
// The offset follows the metres of the tick before: `before` holds those as well.
fn assert_steers(hub: &Hub, car: usize, before: (f32, f32, f32), tick: usize) -> (f32, f32, f32) {
    let (d, offset) = (hub.cars.lane_distance[car], hub.cars.road_offset(car));
    let now = (d, offset, d - before.0);
    let (ahead, across) = (now.2.max(before.2), (offset - before.1).abs());
    assert!(across <= 1. * ahead + 0.03, "slides {across} m in {ahead} m at {tick}");
    now
}

#[test]
fn a_car_that_is_not_let_past_goes_back_behind() {
    // The player drives on as the car comes out (0), beside it (1) and nearly past it (2).
    for stage in 0..3 {
        let mut hub = Hub::new(4, false);
        hub.graph.edge_mut(0).speed_limit = 12.;
        let car = hub.add(0, 2, 95.);
        let lane = hub.cars.current_lane_id[car];
        let ls = &hub.network.lane_system;
        let other = ls.edge_lanes[&0].iter().copied()
            .find(|&id| id != lane && ls.lanes[id].lane_type == LaneType::Vehicle).unwrap();
        let other_length = ls.lanes[other].length;
        let (mut at, mut speed, mut went) = (39., 0., false);
        let mut was = (hub.cars.lane_distance[car], 0., 0.);
        let (mut out, mut back, mut oncoming) = (false, false, None);
        for tick in 0..300 {
            // The player drives off the end of the street.
            if at < 105. {
                let body = hub.body(lane, at, speed);
                hub.cars.set_road_bodies(&[body]);
            } else {
                hub.cars.set_road_bodies(&[]);
            }
            hub.step();
            if hub.cars.current_lane_id[car] != lane || hub.cars.road_offset(car) == 0. && back {
                break;
            }
            was = assert_steers(&hub, car, was, tick);
            let (d, side) = (was.0, was.1.abs());
            assert!(at >= 105. || side >= 2. || (d - at).abs() >= 4.45, "{stage}: contact at {tick}: {d}, {at}, {side}");
            out |= side > 0.5;
            assert!(!went || side < 0.05 || hub.cars.speed[car] > 0.5, "{stage}: stands in the other lane at {tick}");
            let when = [side > 0.8, side > 3., d > at - 1.][stage];
            if when && !went {
                went = true;
                let id = hub.cars.spawn_debug_car(vec![0, 1], &hub.network.lane_system, other, Vector2::ZERO);
                hub.cars.lane_distance[id] = 3.;
                hub.cars.speed[id] = 6.;
                oncoming = Some(id);
            }
            if let Some(id) = oncoming && hub.cars.current_lane_id[id] == other && side > 1.6 {
                let apart = (other_length - hub.cars.lane_distance[id] - d).abs();
                assert!(apart >= 4.4, "{stage}: through the oncoming car at {tick}: {apart}");
            }
            if went {
                speed = (speed + 0.5_f32).min(11.);
            }
            at += speed * 0.1;
            back |= went && side < 0.05 && (d < at || stage == 2);
        }
        assert!(out && went && back, "{stage}: out {out}, drove on {went}, back {back}, {was:?}, {at}");
    }
}

#[test]
fn junction_common_exit_tail_is_a_leader_but_merging_connector_still_blocks() {
    let mut hub = Hub::new(4, false);
    let first = hub.add(0, 2, 8.);
    let second = hub.add(3, 2, 8.);
    let a = hub.cars.planned_connector(first, &hub.network, &hub.graph).unwrap();
    let b = hub.cars.planned_connector(second, &hub.network, &hub.graph).unwrap();
    let ls = &hub.network.lane_system;
    let exit = ls.lanes[a].next_lanes[0];
    assert_eq!(exit, ls.lanes[b].next_lanes[0]);
    let mut buckets = vec![Vec::new(); ls.lanes.len()];
    buckets[b].push((ls.lanes[b].length - 0.1, second, 4.));
    assert_eq!(super::traffic::occupied(a, 4., ls, &buckets), Some(b));
    buckets[b].clear();
    buckets[exit].push((0.1, second, 4.));
    assert!(ls.lanes[a].length > 8.1);
    assert_eq!(super::traffic::occupied(a, 4., ls, &buckets), None);
}

#[test]
fn junction_presses_on_only_from_a_standing_queue() {
    let presses = |queue: usize| {
        let mut hub = Hub::new(4, false);
        let head = hub.add(0, 2, 2.2);
        for k in 1..queue {
            hub.add(0, 2, 2.2 + 9. * k as f32);
        }
        hub.step();
        let from = hub.cars.agents.current_lane_id[head + 1];
        hub.cars.prepare_junctions(&hub.network, &hub.graph, 0.);
        let front = hub.cars.lane_buckets[from].last().unwrap().1;
        hub.cars.junctions.presses(from, front)
    };
    assert!(!presses(5), "right of way holds with a short queue");
    assert!(presses(9), "a jammed approach goes on");
}

// The vehicles that join a road from beside it.
const JOINERS: [u8; 6] = [
    0, VEHICLE_FREIGHT_VAN, VEHICLE_FREIGHT_DELIVERY, VEHICLE_FREIGHT_COMBINATION, VEHICLE_HEARSE,
    VEHICLE_AMBULANCE,
];
// Waited this long, one takes its place with a stop line in the next tick (`CROSSING_GIVE_UP_S`).
const LINE_S: f32 = 29.95;

impl Hub {
    // One off the road that has waited `waited` seconds to join `lane` at `d`.
    fn joiner(&mut self, lane: usize, d: f32, kind: u8, waited: f32) -> usize {
        let ls = &self.network.lane_system;
        let edge = self.graph.edge(ls.lanes[lane].edge_id);
        let mut path = vec![edge.start_node, edge.end_node];
        if !ls.lanes[lane].is_fwd {
            path.reverse();
        }
        let from = path[0];
        let id = self.cars.spawn_debug_car(path, ls, lane, Vector2::ZERO);
        let a = &mut self.cars.agents;
        a.vehicle_type[id] = kind;
        a.hold_for_lane_attach(id, ls, lane, d, from);
        a.crossing_wait_s[id] = waited;
        id
    }

    fn joined(&self, car: usize) -> bool {
        self.cars.agents.current_lane_id[car] != usize::MAX
    }
}

// `TRAFFIC-59`: a car on its way past the player's standing vehicle and one that wants to join the
// road before it, in either lane, just come or with its stop line out, before the car sets out or
// while it passes: neither ever waits for the other for good.
#[test]
fn a_car_passing_the_player_and_one_joining_the_road_both_go() {
    let mut stood = Vec::new();
    for kind in JOINERS {
        for (own_lane, waited, passes) in [
            (false, 0., true), (false, LINE_S, true), (false, 0., false), (false, LINE_S, false), (true, LINE_S, true),
        ] {
            let mut hub = Hub::new(4, false);
            hub.graph.edge_mut(0).speed_limit = 14.;
            let car = hub.add(0, 2, 95.);
            let ls = &hub.network.lane_system;
            let lane = hub.cars.current_lane_id[car];
            let other = ls.edge_lanes[&0].iter().copied()
                .find(|&id| id != lane && ls.lanes[id].lane_type == LaneType::Vehicle).unwrap();
            let body = RoadBody { half_length: 5.25, half_width: 1.28, ..hub.body(lane, 45., 0.) };
            // Beside the vehicle's front in its own lane, or just past it in the other one.
            let (at, d) = if own_lane { (lane, 49.) } else { (other, ls.lanes[other].length - 58.) };
            hub.cars.set_road_bodies(&[body]);
            let mut joiner = None;
            let (mut past, mut joined) = (None, None);
            for tick in 0..900 {
                if joiner.is_none() && (!passes || hub.cars.road_offset(car).abs() > 1.) {
                    joiner = Some(hub.joiner(at, d, kind, waited));
                }
                hub.step();
                if past.is_none() && (hub.cars.current_lane_id[car] != lane || hub.cars.lane_distance[car] > 60.) {
                    past = Some(tick);
                    // The vehicle drives on when the car is by.
                    hub.cars.set_road_bodies(&[]);
                }
                if joined.is_none() && joiner.is_some_and(|j| hub.joined(j)) {
                    joined = Some(tick);
                }
            }
            let (Some(past), Some(joined)) = (past, joined) else {
                stood.push((kind, own_lane, waited, passes, past, joined));
                continue;
            };
            assert_eq!(joined > past, passes, "{kind} {own_lane} {waited}: who is on the road goes first");
        }
    }
    assert!(stood.is_empty(), "they stand for good: {stood:?}");
}

// `TRAFFIC-59`: the player's vehicle and one that holds its place to join (`TRAFFIC-45`). The player heeds
// the cars and no stop line, from wherever they come: neither stands for good. `from` is the
// vehicle's middle at the start.
#[test]
fn the_player_and_one_that_holds_its_place_both_go() {
    let mut stood = Vec::new();
    for kind in JOINERS {
        for half in [2.31, 4.] {
            for from in (0..60).map(|k| 25. + 0.5 * k as f32) {
                let mut hub = Hub::new(4, false);
                let ls = &hub.network.lane_system;
                let lane = ls.edge_lanes[&0].iter().copied()
                    .find(|&id| ls.lanes[id].lane_type == LaneType::Vehicle).unwrap();
                let joiner = hub.joiner(lane, 45., kind, LINE_S);
                let (mut at, mut speed, mut joined) = (from, 0.0_f32, false);
                for _ in 0..600 {
                    let free = hub.cars.lane_buckets.get(lane).and_then(|b| b.iter().find(|e| e.2 > 0. && e.0 >= at))
                        .map_or(f32::MAX, |e| (e.0 - e.2 - at - half).max(0.));
                    let most = (4. * (free - 1.5).max(0.)).sqrt().min(9.);
                    speed = (speed + 0.12).min(most);
                    at += (speed * 0.1).min((free - 0.3).max(0.));
                    let body = RoadBody { half_length: half, half_width: 1.28, ..hub.body(lane, at.min(100.), speed) };
                    hub.cars.set_road_bodies(if at < 100. { std::slice::from_ref(&body) } else { &[] });
                    hub.step();
                    joined |= hub.joined(joiner);
                }
                if at < 100. || !joined {
                    stood.push((kind, half, from, at));
                }
            }
        }
    }
    assert!(stood.is_empty(), "{} stand for good: {:?}", stood.len(), &stood[..stood.len().min(12)]);
}

// A car right behind the player's standing vehicle, or one that comes up to it, whatever the vehicle's width:
// it passes where it has room to steer out, and never stops half out at the bumper, where it would
// close both lanes for good.
#[test]
fn a_car_never_stops_half_out_at_the_bumper() {
    let mut stood = Vec::new();
    for tight in [false, true] {
        for width in [0.8, 1., 1.28, 1.6] {
            for gap in (0..12).map(|k| 1. + 0.4 * k as f32) {
                let mut hub = Hub::new(4, false);
                hub.graph.edge_mut(0).speed_limit = 14.;
                let car = hub.add(0, 2, 95.);
                let lane = hub.cars.current_lane_id[car];
                let at = hub.cars.lane_distance[car] + 4.5 + gap + if tight { 0. } else { 25. };
                if tight {
                    hub.cars.agents.speed[car] = 0.;
                }
                let body = RoadBody { half_width: width, ..hub.body(lane, at, 0.) };
                hub.cars.set_road_bodies(&[body]);
                let past = (0..400).any(|_| {
                    hub.step();
                    hub.cars.current_lane_id[car] != lane || hub.cars.lane_distance[car] > at
                });
                if !past && (!tight || gap > 2.5 || hub.cars.road_offset(car) != 0.) {
                    stood.push((tight, width, gap, hub.cars.road_offset(car)));
                }
            }
        }
    }
    assert!(stood.is_empty(), "{} stand: {:?}", stood.len(), &stood[..stood.len().min(12)]);
}

// The player drives on as a car is part of the way out past it, or beside it, and stands at the stop line. The
// car goes back behind it, or on over the junction from beside it, and whoever turns into the other
// lane gets by. Only one that is in that lane already as the player stops may stand nose to nose with
// a car beside the player, till the player drives on.
#[test]
fn a_car_out_past_a_player_who_goes_to_the_line_frees_the_other_lane() {
    let (mut stood, mut tried, mut met) = (Vec::new(), 0, 0);
    for half in [2.25, 4.] {
        for out in (0..10).map(|k| 0.15 + 0.3 * k as f32) {
            for to_line in [0.27, 1.5, 4.] {
                for (pull, early) in [(1., false), (2.5, false), (5., false), (1., true), (2.5, true), (5., true)] {
                    let mut hub = Hub::new(4, false);
                    hub.graph.edge_mut(0).speed_limit = 14.;
                    let car = hub.add(0, 2, 95.);
                    let ls = &hub.network.lane_system;
                    let lane = hub.cars.current_lane_id[car];
                    let other = ls.edge_lanes[&0].iter().copied()
                        .find(|&id| id != lane && ls.lanes[id].lane_type == LaneType::Vehicle).unwrap();
                    let length = ls.lanes[other].length;
                    let line = ls.lanes[lane].length - to_line - half;
                    let (mut at, mut speed) = (line - 25., 0.0_f32);
                    let (mut went, mut turning, mut free, mut was) = (false, None, false, 0.);
                    for _ in 0..900 {
                        went |= hub.cars.road_offset(car).abs() >= out;
                        if went {
                            speed = (speed + pull * 0.1).min(8.).min((2. * pull * (line - at).max(0.)).sqrt());
                            at = (at + speed * 0.1).min(line);
                            if line - at < 0.05 {
                                speed = 0.;
                            }
                        }
                        if went && (early || speed == 0.) && turning.is_none() {
                            turning = Some(hub.add(1, 0, 20.));
                        }
                        let body = RoadBody { half_length: half, half_width: 1.28, ..hub.body(lane, at, speed) };
                        hub.cars.set_road_bodies(&[body]);
                        hub.step();
                        let side = hub.cars.road_offset(car);
                        assert!((side - was).abs() < 1.2, "jumps from {was} to {side}");
                        was = side;
                        let by = turning.is_some_and(|t| hub.cars.current_lane_id[t] == other && hub.cars.lane_distance[t] > 50.);
                        free = by && side == 0. && speed == 0.;
                        if free {
                            break;
                        }
                    }
                    tried += usize::from(went);
                    let turning = turning.filter(|&t| early && hub.cars.current_lane_id[t] == other);
                    if turning.is_some_and(|t| length - hub.cars.lane_distance[t] - hub.cars.lane_distance[car] < 6.) {
                        met += usize::from(!free);
                    } else if went && !free {
                        stood.push((half, out, to_line, pull, early));
                    }
                }
            }
        }
    }
    eprintln!("{tried} tried, {met} met nose to nose");
    assert!(tried > 300 && met <= 5, "{tried} set out, {met} met");
    assert!(stood.is_empty(), "{} of {tried} stand for good: {:?}", stood.len(), &stood[..stood.len().min(12)]);
}

// The player's vehicle is never there after a load, but the way back of a car that was passing it is part
// of the day: it keeps its pace and the other lane until it is across. So the passes are saved.
#[test]
fn a_pass_outlives_the_player_and_a_load() {
    let run = |load: Option<bool>| {
        let mut hub = Hub::new(4, false);
        hub.graph.edge_mut(0).speed_limit = 14.;
        let car = hub.add(0, 2, 95.);
        let lane = hub.cars.current_lane_id[car];
        let body = hub.body(lane, 45., 0.);
        hub.cars.set_road_bodies(&[body]);
        while hub.cars.road_offset(car).abs() < 3. {
            hub.step();
        }
        hub.cars.set_road_bodies(&[]);
        hub.step();
        if let Some(saved) = load {
            let passes = hub.cars.saved_passes().unwrap();
            hub.cars.road_bodies = Default::default();
            if saved {
                hub.cars.restore_passes(&passes).unwrap();
            }
        }
        (0..60).map(|_| {
            hub.step();
            (hub.cars.lane_distance[car].to_bits(), hub.cars.speed[car].to_bits(), hub.cars.road_offset(car).to_bits())
        }).collect::<Vec<_>>()
    };
    let on = run(None);
    assert_eq!(run(Some(true)), on, "a load goes on the same");
    let without = run(Some(false));
    assert!(on.iter().zip(&without).any(|(a, b)| a.0 != b.0), "without its pass the car drives otherwise");
}

// `CIV-04`: an ambulance at its full speed stops at the line for a car that stands across its way on
// the junction, at every tick length the game runs and on the slow, the fast and the fastest roads.
#[test]
fn an_ambulance_stops_at_the_line_at_every_game_speed() {
    use crate::config::{IDM_A_MAX, KMH_TO_MPS};
    use crate::simulation::core::time::SIMULATION_SPEED_STEPS;
    for kmh in [50., 80., 120.] {
        for dt in SIMULATION_SPEED_STEPS.into_iter().filter(|&step| step > 0.).map(|step| step / 60.) {
            let mut hub = Hub::new(4, false);
            let limit = kmh * KMH_TO_MPS;
            hub.graph.edge_mut(0).speed_limit = limit;
            let ambulance = hub.add(0, 2, 105.);
            let lane = hub.cars.current_lane_id[ambulance];
            let end = hub.network.lane_system.lanes[lane].length;
            hub.cars.agents.vehicle_type[ambulance] = VEHICLE_AMBULANCE;
            hub.cars.agents.speed[ambulance] = limit * 1.4;
            let across = hub.add(1, 3, 3.);
            let turn = hub.cars.planned_connector(across, &hub.network, &hub.graph).unwrap();
            let half_way = hub.network.lane_system.lanes[turn].length * 0.5;
            hub.cars.agents.enter_lane(across, &hub.network.lane_system, turn, half_way, 0);
            let mut fastest = 0.0_f32;
            // Until it has stood at the line for a while; after 12 s its patience is out.
            let mut ticks = (30. / dt) as usize;
            while hub.cars.overtake_blocked_time_s[ambulance] < 8. {
                // The speed pass adds its one step of acceleration.
                hub.cars.agents.speed[across] = -IDM_A_MAX * dt;
                hub.cars.tick(&hub.buildings, &mut hub.network, &mut hub.graph, dt, &hub.time);
                let front = hub.cars.lane_distance[ambulance] + hub.cars.lane_body_of(ambulance).half;
                assert_eq!(hub.cars.current_lane_id[ambulance], lane, "{kmh} km/h, {dt} s");
                assert!(front <= end + 1e-3, "{kmh} km/h, {dt} s: {} m over the line", front - end);
                fastest = fastest.max(hub.cars.speed[ambulance] / limit);
                ticks -= 1;
                assert!(ticks > 0, "{kmh} km/h, {dt} s: it never stood at the line");
            }
            assert!(fastest > 1.2, "{kmh} km/h, {dt} s: {fastest} times the limit");
            assert!(hub.cars.speed[ambulance] < 0.1, "{kmh} km/h, {dt} s");
        }
    }
}

// `CIV-04`: a car that would pass a standing vehicle through the oncoming lane waits for an ambulance
// that is farther off than the farthest car it waits for.
#[test]
fn a_car_passes_a_body_only_with_no_ambulance_near() {
    let sets_out = |vehicle: u8, oncoming: f32| {
        let mut hub = Hub::new(4, false);
        hub.graph.edge_mut(0).speed_limit = 5.;
        let car = hub.add(0, 2, 95.);
        let ls = &hub.network.lane_system;
        let lane = hub.cars.current_lane_id[car];
        let other = ls.edge_lanes[&0].iter().copied()
            .find(|&id| id != lane && ls.lanes[id].lane_type == LaneType::Vehicle).unwrap();
        let body = hub.body(lane, 25., 0.);
        let comes = hub.cars.spawn_debug_car(vec![0, 1], ls, other, Vector2::ZERO);
        let a = &mut hub.cars.agents;
        a.lane_distance[comes] = oncoming;
        a.vehicle_type[comes] = vehicle;
        (a.speed[comes], a.speed[car]) = (5., 0.);
        a.overtake_blocked_time_s[car] = 3.;
        hub.cars.set_road_bodies(&[body]);
        for _ in 0..5 {
            hub.step();
        }
        hub.cars.road_offset(car) != 0.
    };
    // The same length of body: a van and an ambulance.
    let farthest = |vehicle: u8| {
        (3..60).map(|k| k as f32).take_while(|&at| sets_out(vehicle, at)).last().unwrap_or(0.)
    };
    let [van, ambulance] = [VEHICLE_FREIGHT_VAN, VEHICLE_AMBULANCE].map(farthest);
    eprintln!("sets out with a van up to {van} m of its lane, with an ambulance up to {ambulance} m");
    assert!(van > ambulance + 5. && van < 59., "{van} {ambulance}");
}
