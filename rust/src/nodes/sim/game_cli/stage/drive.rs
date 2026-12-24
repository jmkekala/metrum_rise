// SPDX-License-Identifier: GPL-3.0-or-later

//! `{"op":"truck"}`, `{"op":"commuter"}` and `{"op":"drive"}` (`PARK-41`): a freight truck (or,
//! with `"class":"combination"` or `"bulk_combination"`, a truck and trailer, `TRAFFIC-50`, the
//! second with peat) dispatched between two buildings (`core::street_scene::dispatch_load`) or a resident's car
//! commute between two (`SimCore::debug_add_parking_commuter`), then vehicle movement alone,
//! ticked in the parking tests' 0.1 s steps with the parking phase and its retries (the clock
//! stands), for `seconds`. Every car or truck the snapshot draws is followed through its joins
//! with the road: while its simulated position (its lane pose, or where it stands off the lanes)
//! is within [`JOIN_REACH_M`] of its planned attach (`out`) or detach (`in`) lane point, a row
//! per tick with its pose as the snapshot draws it (`SimCore::posed_car_pose`): the drawn point,
//! its heading, the turn from the tick before and the metres it moved; then a row per vehicle
//! with each join's largest turn in one tick.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::render::lane_pose::sample_lane_pose;
use crate::simulation::economy::agents::{
    VEHICLE_FREIGHT_BULK_COMBINATION, is_combination, is_freight_carrier,
};
use crate::simulation::economy::logistics::CarrierClass;
use godot::prelude::Vector2;
use serde_json::{Value, json};

// The parking tests' tick.
const DELTA_S: f32 = 0.1;

/// How near its lane point a vehicle's join is followed: past a truck's 6 m gate turn on both
/// sides of the lane point, with room for the hop and the yard's first bend.
pub(super) const JOIN_REACH_M: f32 = 12.0;

/// What a truck operation's `class` sends: the carrier class and the resource it is loaded with,
/// which tells the bulk truck and trailer from the other.
#[derive(Debug)]
pub(super) struct TruckLoad {
    word: &'static str,
    class: CarrierClass,
    resource: &'static str,
}

const LOADS: [TruckLoad; 3] = [
    TruckLoad { word: "truck", class: CarrierClass::Truck, resource: "packaged_food" },
    TruckLoad { word: "combination", class: CarrierClass::Combination, resource: "packaged_food" },
    TruckLoad { word: "bulk_combination", class: CarrierClass::Combination, resource: "peat" },
];

/// The load a truck operation's `class` names: a rigid truck's unless it says otherwise.
pub(super) fn truck_load(class: Option<&Value>) -> Result<&'static TruckLoad, String> {
    let word = class.map_or(Some("truck"), Value::as_str);
    (LOADS.iter().find(|load| Some(load.word) == word))
        .ok_or_else(|| "op truck: class is truck, combination or bulk_combination".into())
}

/// A truck with `load` from building `from` to building `to`; the report row.
pub(super) fn truck(core: &mut SimCore, from: usize, to: usize, load: &TruckLoad) -> Value {
    let TruckLoad { word, class, resource } = *load;
    let agent =
        crate::nodes::sim::core::street_scene::dispatch_load(core, from, to, class, resource);
    let mut row = json!({"op": "truck", "from": from, "to": to, "agent": agent});
    if class == CarrierClass::Combination {
        row["class"] = word.into();
    }
    if let Some(i) = agent {
        let trip = core.agents.parking_trip[i];
        row["phase"] = format!("{:?}", trip.phase).into();
        row["dock"] = (!trip.source.is_none()).into();
    }
    row
}

/// A resident of building `home` on a car commute to building `to`, departing now; the report
/// row (`agent` null when the home has no room or no car place).
pub(super) fn commuter(core: &mut SimCore, home: usize, to: usize) -> Value {
    let agent = core.debug_add_parking_commuter(home, to);
    if let Some(i) = agent {
        core.agents.release_departure(i);
    }
    json!({"op": "commuter", "from": home, "to": to, "agent": agent})
}

// Where vehicle `i` is in the simulation: on its lane's centre line, or at its stored position.
fn simulated(core: &SimCore, i: usize) -> Vector2 {
    let a = &core.agents;
    core.transit_network
        .lane_system
        .lanes
        .get(a.current_lane_id[i])
        .and_then(|lane| sample_lane_pose(lane, a.lane_distance[i]))
        .map_or(Vector2::new(a.pos_x[i], a.pos_y[i]), |(p, _)| {
            Vector2::new(p.x, p.z)
        })
}

// The point of lane `lane` at `d`, if it is a lane.
fn lane_point(core: &SimCore, lane: u32, d: f32) -> Option<Vector2> {
    let lane = core.transit_network.lane_system.lanes.get(lane as usize)?;
    sample_lane_pose(lane, d).map(|(p, _)| Vector2::new(p.x, p.z))
}

// Which join vehicle `i` at `at` is in: within reach of its attach point (`out`) or its detach
// point (`in`).
fn join_of(core: &SimCore, i: usize, at: Vector2) -> Option<&'static str> {
    let a = &core.agents;
    let near =
        |lane, d| lane_point(core, lane, d).is_some_and(|p| p.distance_to(at) <= JOIN_REACH_M);
    if near(a.planned_attach_lane_id[i], a.planned_attach_lane_d[i]) {
        Some("out")
    } else if near(a.planned_detach_lane_id[i], a.planned_detach_lane_d[i]) {
        Some("in")
    } else {
        None
    }
}

// One followed tick: the join, the simulated point, the drawn nose.
#[derive(Clone, Copy)]
struct Seen {
    join: &'static str,
    at: Vector2,
    nose: Vector2,
}

// A join's largest turn in one tick: degrees, the tick, and the ticks followed.
#[derive(Default)]
struct Join {
    ticks: u32,
    max_turn: f32,
    at_tick: u32,
    switches: u32,
}

/// Ticks movement for `seconds`; a row per followed tick when `trace`, then a row per vehicle
/// followed. O(ticks × (the movement tick + agents)).
pub(super) fn drive(core: &mut SimCore, seconds: f32, trace: bool) -> Vec<Value> {
    let steps = (seconds / DELTA_S).ceil() as u32;
    let mut rows = Vec::new();
    let mut last: Vec<Option<(Seen, bool)>> = Vec::new();
    // Per agent, its joins in the order first seen.
    let mut joins: Vec<Vec<(&'static str, Join)>> = Vec::new();
    for tick in 1..=steps {
        let c = &mut *core;
        crate::thread_pools::install(|| {
            c.agents.tick_with_parking(
                &c.allocator,
                &mut c.transit_network,
                &mut c.region_graph,
                DELTA_S,
                &c.time,
                &mut c.parking,
            )
        });
        core.schedule_parking_retries();
        core.schedule_stored_parking_arrivals();
        let count = core.agents.len();
        last.resize(count, None);
        joins.resize_with(count, Vec::new);
        for i in 0..count {
            let at = simulated(core, i);
            let Some(((drawn, nose, on_lane, _), join)) = core
                .posed_car_pose(i)
                .and_then(|pose| Some((pose, join_of(core, i, at)?)))
            else {
                last[i] = None;
                continue;
            };
            let before = last[i].filter(|(seen, _)| seen.join == join);
            let turn = before.map_or(0.0, |(seen, _)| {
                seen.nose.dot(nose).clamp(-1.0, 1.0).acos().to_degrees()
            });
            let moved = before.map_or(0.0, |(seen, _)| seen.at.distance_to(at));
            let switched = before.is_some_and(|(_, lane)| lane != on_lane);
            let entry = match joins[i].iter().position(|(name, _)| *name == join) {
                Some(k) => &mut joins[i][k].1,
                None => {
                    joins[i].push((join, Join::default()));
                    &mut joins[i].last_mut().expect("pushed").1
                }
            };
            entry.ticks += 1;
            entry.switches += u32::from(switched);
            if turn > entry.max_turn {
                entry.max_turn = turn;
                entry.at_tick = tick;
            }
            if trace {
                let a = &core.agents;
                rows.push(
                    json!({"op": "drive", "agent": i, "tick": tick, "join": join,
                    "phase": format!("{:?}", a.parking_trip[i].phase), "transit": a.transit[i],
                    "on_lane": on_lane, "at": [at.x, at.y], "drawn": [drawn.x, drawn.y],
                    "heading": nose.y.atan2(nose.x).to_degrees(), "turn": turn, "moved": moved}),
                );
            }
            last[i] = Some((Seen { join, at, nose }, on_lane));
        }
    }
    for (i, followed) in joins.iter().enumerate().filter(|(_, j)| !j.is_empty()) {
        let vehicle = if core.agents.vehicle_type[i] == VEHICLE_FREIGHT_BULK_COMBINATION {
            "bulk_combination"
        } else if is_combination(core.agents.vehicle_type[i]) {
            "combination"
        } else if is_freight_carrier(core.agents.vehicle_type[i]) {
            "truck"
        } else {
            "car"
        };
        let joins: Vec<Value> = followed
            .iter()
            .map(|(name, j)| {
                json!({"join": name, "ticks": j.ticks, "max_turn": j.max_turn,
                "at_tick": j.at_tick, "lane_switches": j.switches})
            })
            .collect();
        rows.push(
            json!({"op": "drive", "agent": i, "vehicle": vehicle, "ticks": steps, "joins": joins}),
        );
    }
    rows
}
