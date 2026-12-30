// SPDX-License-Identifier: GPL-3.0-or-later

//! The street sweepers (`docs/traffic.md` "Service vehicles"): each depot has two out, day and
//! night. The garbage trucks are carriers (`service_rounds.rs`), and the sweepers are to become
//! some too (`TRAFFIC-61`).
//!
//! They are no agents. They drive on the lanes under the same rules, are bodies on the road to the
//! cars, and are drawn with them. At each lane's end a sweeper takes the street served longest
//! ago, so it needs no plan and every street near its base has its turn. Cars brake for them, so
//! they are a part of the day: they move by the agents' step, read nothing of what is drawn or
//! looked at, and a save keeps them ([`saved`]). A frame costs O(vehicles), and O(buildings) when
//! a building came or went.

mod passing;
pub(crate) mod saved;

use std::collections::HashMap;

use godot::prelude::{Vector2, Vector3};
use serde::{Deserialize, Serialize};

use super::SimCore;
use super::service_rounds::{Closer, Doing, Duty, Seen};
use crate::assets::AnchorType;
use crate::nodes::sim::render::lane_pose::sample_lane_pose;
use crate::nodes::sim::render::vehicle_catalogue::{LAMP_BEACON, TIERS};
use crate::simulation::buildings::allocator::building_local_xz_pos;
use crate::simulation::economy::agents::tick::connector_turn_speed;
use crate::simulation::economy::agents::{BodySource, RoadBody};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::lanes::{Lane, LaneSystem, LaneType};

// The vehicles: where they are based, what they are and how they drive.
struct Trade {
    base: &'static str,
    vehicle: &'static str,
    count: u32,
    half_length: f32,
    half_width: f32,
    cruise_ms: f32,
    // What it adds to a road's day of traffic, as the nearest of `traffic_weight`'s vehicles.
    traffic: u32,
}

const SWEEPER: Trade = Trade {
    base: "building.government.katuvarikko",
    vehicle: "vehicle.utility.katuharja",
    count: 2,
    half_length: 2.31,
    half_width: 0.93,
    cruise_ms: 3.0,
    traffic: 3,
};

const SPEED_UP_MS2: f32 = 1.2;
const BRAKE_MS2: f32 = 2.0;
const YARD_MS: f32 = 2.5;
/// Left before the end of a street that ends there, to turn round in.
const TURN_ROOM_M: f32 = 6.0;
/// Left between it and what stands in front.
const STAND_OFF_M: f32 = 1.5;
/// It keeps within this of its base while other streets lead back.
const REACH_M: f32 = 700.0;
/// It joins the lane this far past its gate.
const TURN_IN_M: f32 = 7.0;
/// The lane is free for it from this far behind to this far ahead.
const JOIN_BEHIND_M: f32 = 28.0;
const JOIN_AHEAD_M: f32 = 9.0;
/// The vehicles come out this long after each other.
const APART_S: f32 = 45.0;
/// Above every agent's render id, and still exact as one.
const RENDER_IDS: i64 = 1 << 61;
/// Lamp bits (`docs/vehicles.md` "Per-car data").
const LIGHTS: u32 = 1;
const BRAKE: u32 = 2;

// One way over a yard, driven forwards or backwards, and how long it stands at its end.
#[derive(Serialize, Deserialize)]
struct Leg {
    #[serde(with = "saved::line")]
    line: Vec<Vector2>,
    back: bool,
    stand_s: f32,
}

#[derive(Serialize, Deserialize)]
enum Place {
    Lane { lane: usize, d: f32 },
    Yard { legs: Vec<Leg>, d: f32 },
}

#[derive(Serialize, Deserialize)]
struct ServiceVehicle {
    id: u32,
    base: i64,
    #[serde(with = "saved::flat")]
    base_at: Vector2,
    place: Place,
    // Turning round at the end of a street: its yard way is on the road.
    turns: bool,
    speed: f32,
    slows: bool,
    #[serde(with = "saved::point")]
    at: Vector3,
    #[serde(with = "saved::flat")]
    dir: Vector2,
    // How far its lane rises on a metre of the ground.
    rise: f32,
    // The connector it takes at the lane's end, or `usize::MAX` before it chose.
    next: usize,
    stand_s: f32,
    // How long the player's standing vehicle has held it up, and its way round that.
    waited_s: f32,
    #[serde(skip)]
    pass: Option<passing::Pass>,
}

/// The vehicles out in the city.
#[derive(Default)]
pub(crate) struct ServiceFleet {
    vehicles: Vec<ServiceVehicle>,
    bodies: Vec<RoadBody>,
    // What the bases and the lanes were last read at.
    buildings: Option<(u64, u64)>,
    lanes: u64,
    // The revision up to which it is known that no other base came or went, `None` while a base may
    // still have to send its vehicles out, and the bases that are not finished: neither is saved.
    read: Option<(u64, u64)>,
    unfinished: Vec<i64>,
    changed: Vec<usize>,
    // When a street was last served by [`street_key`], as a count of choices.
    served: HashMap<u64, u64>,
    choices: u64,
    next_id: u32,
}

impl ServiceFleet {
    /// The sweepers as the scripts see them.
    pub(super) fn seen(&self) -> impl Iterator<Item = Seen> + '_ {
        self.vehicles.iter().map(|v| Seen {
            id: v.id,
            duty: Duty::Sweep,
            at: v.at,
            dir: v.dir,
            speed: v.speed,
            half_length: SWEEPER.half_length,
            works: false,
            on_lane: v.on_street(),
        })
    }
}

impl ServiceVehicle {
    fn on_street(&self) -> bool {
        self.turns || matches!(self.place, Place::Lane { .. })
    }

    // The turn it is on: from the moment its front is over the line until its middle is on the lane
    // behind, where its rear is in the way as a body.
    fn turn(&self, lanes: &LaneSystem) -> Option<usize> {
        let Place::Lane { lane, d } = self.place else { return None };
        let is_turn = |id: usize| lanes.lanes.get(id).is_some_and(|l| l.edge_id == usize::MAX);
        let front = d + SWEEPER.half_length;
        if is_turn(lane) {
            Some(lane)
        } else {
            (is_turn(self.next) && front > lanes.lanes[lane].length).then_some(self.next)
        }
    }
}

fn flat(p: Vector3) -> Vector2 {
    Vector2::new(p.x, p.z)
}

// A lane's name while the road stays: ids move when roads are rebuilt.
fn street_key(lane: &Lane) -> u64 {
    let middle = lane.geometry[lane.geometry.len() / 2];
    let (x, z) = (middle.x.round() as i32, middle.z.round() as i32);
    (u64::from(x as u32) << 32) | u64::from(z as u32)
}

// The curve from `a` facing `u` to `b` facing `v`.
fn bend(a: Vector2, u: Vector2, b: Vector2, v: Vector2) -> Vec<Vector2> {
    const STEPS: usize = 14;
    let pull = a.distance_to(b) * 0.39;
    let (p, q) = (a + u * pull, b - v * pull);
    (0..=STEPS)
        .map(|i| {
            let t = i as f32 / STEPS as f32;
            let s = 1.0 - t;
            a * (s * s * s) + p * (3.0 * s * s * t) + q * (3.0 * s * t * t) + b * (t * t * t)
        })
        .collect()
}

fn length_of(line: &[Vector2]) -> f32 {
    line.windows(2).map(|p| p[0].distance_to(p[1])).sum()
}

// The point `d` along `line` and the direction there.
fn along(line: &[Vector2], mut d: f32) -> (Vector2, Vector2) {
    let mut way = Vector2::new(0.0, 1.0);
    for pair in line.windows(2) {
        let step = pair[0].distance_to(pair[1]);
        if step < 1e-4 {
            continue;
        }
        way = (pair[1] - pair[0]) / step;
        if d <= step {
            return (pair[0] + way * d.max(0.0), way);
        }
        d -= step;
    }
    (line[line.len() - 1], way)
}

// How far along `lane` it is nearest `to`, and how far off.
fn beside(lane: &Lane, to: Vector2) -> (f32, f32) {
    let mut best = (0.0, f32::MAX);
    for (i, pair) in lane.geometry.windows(2).enumerate() {
        let (a, way) = (flat(pair[0]), flat(pair[1]) - flat(pair[0]));
        let share = ((to - a).dot(way) / way.length_squared().max(1e-6)).clamp(0.0, 1.0);
        let off = (a + way * share).distance_to(to);
        if off < best.1 {
            best = (lane.cum_dist[i] + way.length() * share, off);
        }
    }
    best
}

// The outermost lane of road lane `id`'s street that runs the other way.
fn lane_back(lanes: &LaneSystem, id: usize) -> Option<usize> {
    let lane = &lanes.lanes[id];
    (lanes.edge_lanes.get(&lane.edge_id)?.iter().copied())
        .filter(|&back| is_road_lane(&lanes.lanes[back]) && lanes.lanes[back].is_fwd != lane.is_fwd)
        .max_by_key(|&back| from_middle(&lanes.lanes[back]))
}

// How many lanes of its direction are nearer the middle of the road: forward ones count 0, 1, and
// backward ones -1, -2.
fn from_middle(lane: &Lane) -> i32 {
    let n = i32::from(lane.lane_idx);
    if n < 0 { -1 - n } else { n }
}

fn is_road_lane(lane: &Lane) -> bool {
    lane.edge_id != usize::MAX && lane.lane_type == LaneType::Vehicle && lane.geometry.len() > 1
}

// The road lane nearest `to` within `reach_m`; with `dir`, one that runs that way. O(edges near).
fn nearest_lane(
    graph: &RegionGraph,
    lanes: &LaneSystem,
    to: Vector2,
    dir: Option<Vector2>,
    reach_m: f32,
) -> Option<(usize, f32)> {
    let (at, reach) = (Vector3::new(to.x, 0.0, to.y), Vector3::new(reach_m, 0.0, reach_m));
    let mut best: Option<(f32, usize, f32)> = None;
    graph.visit_edges_near_aabb(at - reach, at + reach, |edge| {
        for &id in lanes.edge_lanes.get(&edge).into_iter().flatten() {
            let lane = &lanes.lanes[id];
            if !is_road_lane(lane) {
                continue;
            }
            let (d, off) = beside(lane, to);
            if off > reach_m
                || dir.is_some_and(|dir| {
                    sample_lane_pose(lane, d).is_none_or(|(_, way)| flat(way).dot(dir) < 0.5)
                })
            {
                continue;
            }
            // The id settles a draw: the index visits in no fixed order.
            if best.is_none_or(|(least, had, _)| off < least || (off == least && id < had)) {
                best = Some((off, id, d));
            }
        }
    });
    best.map(|(_, id, d)| (id, d))
}

impl SimCore {
    /// Moves the service vehicles by `dt` seconds of the simulation and puts them on the road for
    /// the next step of the traffic.
    pub(super) fn tick_services(&mut self, dt: f32) {
        let mut fleet = std::mem::take(&mut self.services);
        self.staff(&mut fleet);
        for k in 0..fleet.vehicles.len() {
            self.drive_service(&mut fleet, k, dt);
        }
        self.publish_services(&mut fleet);
        let borrowed = fleet.vehicles.iter().filter_map(|v| v.pass.as_ref().map(|pass| pass.needs));
        self.agents.hold_lanes(borrowed);
        self.services = fleet;
    }

    // Puts the vehicles on the road for the next step of the traffic.
    fn publish_services(&mut self, fleet: &mut ServiceFleet) {
        let had = !fleet.bodies.is_empty();
        fleet.bodies.clear();
        fleet.bodies.extend(fleet.vehicles.iter().filter_map(|v| {
            v.on_street().then_some(RoadBody {
                id: v.id,
                pos: v.at,
                dir: v.dir,
                half_length: SWEEPER.half_length,
                half_width: SWEEPER.half_width,
                speed: v.speed,
                siren: false,
            })
        }));
        if had || !fleet.bodies.is_empty() {
            self.agents.set_road_bodies(BodySource::Service, &fleet.bodies);
            let lanes = &self.transit_network.lane_system;
            self.agents.hold_turns(fleet.vehicles.iter().filter_map(|v| v.turn(lanes)));
        }
    }

    // Changes when a building came or went.
    fn buildings_revision(&self) -> (u64, u64) {
        (self.world_epoch, self.allocator.building_ref_revision)
    }

    // Whether building `i` is a depot.
    fn is_depot(&self, i: usize) -> bool {
        self.allocator.buildings.get(i).is_some_and(|b| b.asset_id.ends_with(SWEEPER.base))
    }

    // Whether no base came, went or was finished since they were last read. O(buildings changed
    // since, service vehicles and unfinished bases).
    fn bases_stand(&self, fleet: &mut ServiceFleet, buildings: (u64, u64)) -> bool {
        let Some(read) = fleet.read.filter(|read| read.0 == buildings.0) else {
            return false;
        };
        let waits = |&key: &i64| {
            self.building_of(key)
                .is_some_and(|i| self.allocator.buildings[i].is_under_construction())
        };
        if !fleet.unfinished.iter().all(waits) {
            return false;
        }
        if read != buildings
            && (!self.allocator.building_changes_since(read.1, &mut fleet.changed)
                || fleet.changed.iter().any(|&i| self.is_depot(i))
                || !(fleet.vehicles.iter())
                    .all(|v| self.building_of(v.base).is_some_and(|i| self.is_depot(i))))
        {
            return false;
        }
        fleet.read = Some(buildings);
        if fleet.unfinished.is_empty() {
            fleet.buildings = Some(buildings);
        }
        true
    }

    // Sends out vehicles for new bases, takes in those of bases that are gone, and finds each its
    // lane again when the lanes were rebuilt.
    fn staff(&self, fleet: &mut ServiceFleet) {
        let buildings = self.buildings_revision();
        if fleet.buildings != Some(buildings) && !self.bases_stand(fleet, buildings) {
            if fleet.buildings.is_some_and(|(epoch, _)| epoch != self.world_epoch) {
                fleet.vehicles.clear();
                fleet.served.clear();
            }
            fleet.buildings = Some(buildings);
            fleet.read = Some(buildings);
            fleet.unfinished.clear();
            let mut bases = Vec::new();
            for (i, building) in self.allocator.buildings.iter().enumerate() {
                if self.is_depot(i) {
                    bases.push((self.building_key(i), i, building.is_under_construction()));
                }
            }
            fleet.vehicles.retain(|v| bases.iter().any(|&(key, ..)| key == v.base));
            for (key, i, unfinished) in bases {
                if fleet.vehicles.iter().any(|v| v.base == key) {
                    continue;
                }
                if unfinished || key < 0 {
                    // Asked again until it is built and has its number.
                    fleet.buildings = None;
                    if key < 0 {
                        fleet.read = None;
                    } else {
                        fleet.unfinished.push(key);
                    }
                    continue;
                }
                for n in 0..SWEEPER.count {
                    let Some(legs) = self.way_out(i) else {
                        // No street at its gate: asked again whenever any building changes.
                        fleet.read = None;
                        break;
                    };
                    let (at, dir) = along(&legs[0].line, 0.0);
                    fleet.next_id += 1;
                    fleet.vehicles.push(ServiceVehicle {
                        id: fleet.next_id,
                        base: key,
                        base_at: Vector2::new(
                            self.allocator.buildings[i].center_x,
                            self.allocator.buildings[i].center_y,
                        ),
                        place: Place::Yard { legs, d: 0.0 },
                        turns: false,
                        speed: 0.0,
                        slows: false,
                        at: Vector3::new(at.x, 0.0, at.y),
                        dir,
                        rise: 0.0,
                        next: usize::MAX,
                        stand_s: APART_S * n as f32,
                        waited_s: 0.0,
                        pass: None,
                    });
                }
            }
        }
        let lanes = &self.transit_network.lane_system;
        if fleet.lanes == lanes.revision() {
            return;
        }
        fleet.lanes = lanes.revision();
        let mut lost = Vec::new();
        for v in &mut fleet.vehicles {
            v.next = usize::MAX;
            v.pass = None;
            if let Place::Lane { lane, d } = &mut v.place {
                match nearest_lane(&self.region_graph, lanes, flat(v.at), Some(v.dir), 12.0) {
                    Some(found) => (*lane, *d) = found,
                    None => lost.push(v.id),
                }
            }
        }
        for id in lost {
            self.start_again(fleet, id);
        }
    }

    // Puts a vehicle whose road is gone back into its base.
    fn start_again(&self, fleet: &mut ServiceFleet, id: u32) {
        // Its base sends another when a building changes and a street is there again.
        fleet.read = None;
        fleet.vehicles.retain_mut(|v| {
            if v.id != id {
                return true;
            }
            let Some(legs) = self.building_of(v.base).and_then(|i| self.way_out(i)) else {
                return false;
            };
            let (at, dir) = along(&legs[0].line, 0.0);
            (v.at, v.dir) = (Vector3::new(at.x, 0.0, at.y), dir);
            v.place = Place::Yard { legs, d: 0.0 };
            v.turns = false;
            v.pass = None;
            v.speed = 0.0;
            true
        });
    }

    // The way from a depot's inside to the lane beside its gate.
    fn way_out(&self, i: usize) -> Option<Vec<Leg>> {
        let building = &self.allocator.buildings[i];
        let manifest = &self.allocator.registry.get(&building.asset_id)?.manifest;
        let front = manifest.building_frontage_forward();
        let world = |local: [f32; 3]| building_local_xz_pos(building, local, front);
        let gate = (manifest.anchors.iter())
            .find(|anchor| anchor.anchor_type == AnchorType::Driveway)?;
        let [x, y, z] = gate.position;
        let inside = world([x + gate.forward[0] * 13.0, y, z + gate.forward[2] * 13.0]);
        let gate = world([x, y, z]);
        let lanes = &self.transit_network.lane_system;
        let (lane, d) = nearest_lane(&self.region_graph, lanes, gate, None, 40.0)?;
        let lane = &lanes.lanes[lane];
        let (to, way) = sample_lane_pose(lane, (d + TURN_IN_M).min(lane.length))?;
        let (to, way) = (flat(to), flat(way).try_normalized()?);
        let out = (gate - inside).try_normalized()?;
        let mut line = vec![inside, gate];
        line.extend(bend(gate, out, to, way).into_iter().skip(1));
        Some(vec![Leg { line, back: false, stand_s: 0.0 }])
    }

    fn drive_service(&mut self, fleet: &mut ServiceFleet, k: usize, dt: f32) {
        let v = &mut fleet.vehicles[k];
        if v.stand_s > 0.0 {
            v.stand_s -= dt;
            v.speed = 0.0;
            v.slows = true;
            return;
        }
        match v.place {
            Place::Yard { .. } => self.drive_yard(fleet, k, dt),
            Place::Lane { lane, d } => {
                let had = v.turn(&self.transit_network.lane_system);
                self.drive_lane(fleet, k, lane, d, dt);
                // Held at once: another that moves in this step does not set out across it.
                if let Some(turn) = fleet.vehicles[k].turn(&self.transit_network.lane_system)
                    && had != Some(turn)
                {
                    self.agents.take_turn(turn);
                }
            }
        }
    }

    fn drive_yard(&self, fleet: &mut ServiceFleet, k: usize, dt: f32) {
        let v = &mut fleet.vehicles[k];
        let half = SWEEPER.half_length;
        let Place::Yard { legs, d } = &mut v.place else {
            return;
        };
        let leg = &legs[0];
        let whole = length_of(&leg.line);
        let last = legs.len() == 1;
        let end = leg.line[leg.line.len() - 1];
        let left = whole - *d;
        let mut most = YARD_MS.min((2.0 * BRAKE_MS2 * left).sqrt().max(0.3));
        // It waits in the gate for a gap in the traffic.
        const GATE_M: f32 = 13.0;
        let mut join = None;
        if last && left < GATE_M + 4.0 {
            let lanes = &self.transit_network.lane_system;
            let way = along(&leg.line, whole).1;
            join = nearest_lane(&self.region_graph, lanes, end, Some(way), 6.0);
            let free = join.is_some_and(|(lane, at)| self.lane_is_free(lane, at, half));
            if left > GATE_M && !free {
                most = most.min((2.0 * BRAKE_MS2 * (left - GATE_M - 0.3).max(0.0)).sqrt());
            }
        }
        v.speed = (v.speed + SPEED_UP_MS2 * dt).min(most);
        v.slows = most < 1.0;
        *d += v.speed * dt;
        let (at, way) = along(&leg.line, *d);
        v.at = Vector3::new(at.x, v.at.y, at.y);
        v.dir = if leg.back { -way } else { way };
        v.rise = 0.0;
        if *d < whole - 0.05 {
            return;
        }
        if last {
            if let Some((lane, at)) = join {
                // One that turned round is on its street already.
                if !v.turns {
                    self.count_entry(lane);
                }
                v.place = Place::Lane { lane, d: at };
                v.turns = false;
                v.next = usize::MAX;
            } else {
                // The road beside the gate is gone.
                *d = whole;
                v.speed = 0.0;
            }
            return;
        }
        v.stand_s = leg.stand_s;
        v.speed = 0.0;
        legs.remove(0);
        *d = 0.0;
    }

    // Counts a sweeper in the day's traffic of the road of `lane`, if it is one's.
    fn count_entry(&self, lane: usize) {
        let edge = self.transit_network.lane_system.lanes[lane].edge_id;
        if edge != usize::MAX {
            self.region_graph.count_traffic(edge, SWEEPER.traffic);
        }
    }

    // Whether a vehicle of half length `half` can join `lane` at `d`.
    fn lane_is_free(&self, lane: usize, d: f32, half: f32) -> bool {
        let (low, high) = (d - half - JOIN_BEHIND_M, d + half + JOIN_AHEAD_M);
        let cars = self.agents.lane_buckets.get(lane).is_some_and(|bucket| {
            let first = bucket.partition_point(|&(at, _, h)| at + h < low);
            bucket.get(first).is_some_and(|&(at, _, h)| at - h < high)
        });
        let here = d - low;
        !cars
            && self.agents.road_gap_ahead(lane, low.max(0.0), 0.0, 0, &self.transit_network)
                > here.min(high - low.max(0.0))
    }

    // The three-point turn at the end of road lane `id` onto the lane back, when that is free;
    // `None` too where no lane leads back.
    fn turn_round(&self, v: &ServiceVehicle, id: usize) -> Option<Vec<Leg>> {
        let lanes = &self.transit_network.lane_system.lanes;
        let back = lane_back(&self.transit_network.lane_system, id)?;
        let (at, way) = (flat(v.at), v.dir);
        let (d, _) = beside(&lanes[back], at);
        let across = flat(sample_lane_pose(&lanes[back], d)?.0) - at;
        let half = SWEEPER.half_length;
        if !self.lane_is_free(back, d, half) {
            return None;
        }
        let side = across.try_normalized()?;
        let turned = |degrees: f32| {
            let (s, c) = degrees.to_radians().sin_cos();
            way * c + side * s
        };
        let first = at + across * 0.7 + way * 5.0;
        let second = at + across * 0.3 + way * 4.3;
        let leg = |line: Vec<Vector2>, back: bool| Leg {
            line,
            back,
            stand_s: 0.6,
        };
        Some(vec![
            leg(bend(at, way, first, turned(65.0)), false),
            leg(bend(first, -turned(65.0), second, -turned(125.0)), true),
            leg(bend(second, turned(125.0), at + across - way * 4.0, -way), false),
        ])
    }

    fn drive_lane(&mut self, fleet: &mut ServiceFleet, k: usize, id: usize, mut d: f32, dt: f32) {
        // Chosen at each street's start while there is no way there.
        let ends = self.transit_network.lane_system.lanes[id].next_lanes.is_empty();
        let chosen = fleet.vehicles[k].next != usize::MAX || ends;
        if !chosen {
            let next = self.choose(fleet, k, id);
            fleet.vehicles[k].next = next;
        }
        let v = &mut fleet.vehicles[k];
        let trade = &SWEEPER;
        let half = trade.half_length;
        let (lanes, graph) = (&self.transit_network.lane_system, &self.region_graph);
        let lane = &lanes.lanes[id];
        let brake_from = |v: f32, m: f32| (v * v + 2.0 * BRAKE_MS2 * m.max(0.0)).sqrt();
        let on_road = lane.edge_id != usize::MAX;
        let mut most = trade.cruise_ms.min(if on_road {
            graph.edge(lane.edge_id).speed_limit
        } else {
            connector_turn_speed(lane, lanes)
        });
        let agents = &self.agents;
        let player = self.player_before(v, id, d);
        let (pace, past) = self.pass_player(v, id, &mut d, player, dt);
        most = most.min(pace);
        let mut free = past.unwrap_or_else(|| {
            // Behind the player's vehicle it keeps room to steer out.
            let room = player.filter(|p| p.d - p.half > d + half).map_or(f32::MAX, |p| {
                p.d - p.half - d - half - (passing::PLAYER_ROOM_M - STAND_OFF_M)
            });
            agents.road_gap_ahead(id, d, half, v.id, &self.transit_network).min(room)
        });
        let front = lane.length - d - half;
        // How far it may drive at the most: one that may not enter a turn stays before the line.
        let mut line = f32::MAX;
        if v.next == usize::MAX {
            free = free.min(front - TURN_ROOM_M + STAND_OFF_M);
            if front < TURN_ROOM_M + 0.5
                && let Some(legs) = self.turn_round(v, id)
            {
                v.place = Place::Yard { legs, d: 0.0 };
                v.turns = true;
                return;
            }
        } else if front < 30.0 {
            let next = &lanes.lanes[v.next];
            // A lane may lead straight on into another without a junction.
            if on_road && next.edge_id == usize::MAX && front > 0.0 {
                most = most.min(brake_from(connector_turn_speed(next, lanes), front));
                // One that turns back swings over the start of the lane back.
                let swings = |&back: &usize| {
                    lanes.lanes[back].edge_id == lane.edge_id
                        && !agents.lane_stretch_is_free(back, 0.0, half, &[v.id], &self.transit_network)
                };
                if !agents.connector_may_enter(v.next, half, &self.transit_network, graph)
                    || next.next_lanes.first().is_some_and(swings)
                {
                    free = free.min(front + STAND_OFF_M - 0.5);
                    line = (front - 0.1).max(0.0);
                }
            }
            // What stands in the next lane; its own body reaches into it by now.
            let into = (-front).max(0.0);
            let ahead = agents.road_gap_ahead(v.next, 0.0, into, v.id, &self.transit_network);
            free = free.min(front.max(0.0) + ahead);
        }
        most = most.min(brake_from(0.0, free - STAND_OFF_M));
        v.slows = most < v.speed - 0.05 || most < 0.3;
        v.speed = (v.speed + SPEED_UP_MS2 * dt).min(most);
        let drove = (v.speed * dt).min((free - 0.3).max(0.0)).min(line);
        d += drove;
        if v.pass.as_mut().is_some_and(|pass| !pass.steer(drove)) {
            v.pass = None;
            v.waited_s = 0.0;
        }
        let mut now = id;
        if d >= lane.length && v.next != usize::MAX {
            d -= lane.length;
            now = v.next;
            if lanes.lanes[now].edge_id != lane.edge_id {
                self.count_entry(now);
            }
            v.pass = None;
            // A connector leads to one lane.
            v.next = if lanes.lanes[now].edge_id == usize::MAX {
                lanes.lanes[now].next_lanes.first().copied().unwrap_or(usize::MAX)
            } else {
                usize::MAX
            };
        }
        let d = d.min(lanes.lanes[now].length);
        v.place = Place::Lane { lane: now, d };
        if let Some((at, way)) = sample_lane_pose(&lanes.lanes[now], d) {
            v.at = at;
            v.dir = flat(way).try_normalized().unwrap_or(v.dir);
            v.rise = way.y / flat(way).length().max(1e-3);
            if let Some(pass) = &v.pass {
                let right = Vector2::new(-v.dir.y, v.dir.x);
                v.at += Vector3::new(right.x, 0.0, right.y) * pass.offset();
                v.dir = (v.dir + right * pass.slope()).normalized();
            }
        }
    }

    // The connector to take at the end of road lane `id`: to the street served longest ago, near its base. O(connectors of the lane).
    fn choose(&self, fleet: &mut ServiceFleet, k: usize, id: usize) -> usize {
        let system = &self.transit_network.lane_system;
        let lanes = &system.lanes;
        if lanes[id].edge_id == usize::MAX {
            return lanes[id].next_lanes.first().copied().unwrap_or(usize::MAX);
        }
        let v = &fleet.vehicles[k];
        fleet.choices += 1;
        fleet.served.insert(street_key(&lanes[id]), fleet.choices);
        let exits = || {
            (lanes[id].next_lanes.iter()).filter_map(|&next| {
                let exit = if lanes[next].edge_id == usize::MAX {
                    *lanes[next].next_lanes.first()?
                } else {
                    next
                };
                Some((next, exit))
            })
        };
        let base = v.base_at;
        let far = |lane: usize| {
            lanes[lane].geometry.last().map_or(f32::MAX, |&p| flat(p).distance_to(base))
        };
        let here = far(id);
        let chosen = exits()
            .min_by_key(|&(next, exit)| {
                let trap = lanes[exit].next_lanes.is_empty() && lane_back(system, exit).is_none();
                let away = far(exit) > REACH_M && far(exit) > here;
                let served = fleet.served.get(&street_key(&lanes[exit]));
                // The kerb lane of a wide street, then the id.
                (trap, away, served.copied().unwrap_or(0), -from_middle(&lanes[exit]), next)
            });
        let Some((next, exit)) = chosen else { return usize::MAX };
        // From now on, so one of its kind close behind takes another street.
        fleet.served.insert(street_key(&lanes[exit]), fleet.choices);
        next
    }

    /// The sweeper `id` for its card, or `None` once it is gone. O(vehicles).
    pub(super) fn sweeper_closer(&self, id: u32) -> Option<Closer> {
        let v = self.services.vehicles.iter().find(|v| v.id == id)?;
        let place = match v.place {
            Place::Yard { .. } if !v.turns => self.building_of(v.base),
            _ => None,
        };
        Some(Closer {
            render_id: RENDER_IDS + i64::from(v.id),
            duty: Duty::Sweep,
            at: v.at,
            doing: if place.is_some() { Doing::AtBase } else { Doing::Round },
            place,
            left_m: 0.0,
            load: 0.0,
        })
    }

    /// Visits the drawn row of each service vehicle `distance_sq` gives a distance from the eye
    /// for: its bucket, whether it is still to be put on the ground, its render id, place, heading
    /// and custom data. O(vehicles and models).
    pub(super) fn service_rows(
        &self,
        distance_sq: impl Fn(Vector3, bool) -> Option<f32>,
        mut visit: impl FnMut(u8, bool, i64, Vector3, Vector3, [f32; 4]),
    ) {
        if self.services.vehicles.is_empty() {
            return;
        }
        let catalogue = &self.vehicle_catalogue;
        let model = (catalogue.models.iter()).position(|model| model.id.ends_with(SWEEPER.vehicle));
        for v in &self.services.vehicles {
            let off_lane = !v.on_street();
            let (Some(model), Some(far)) = (model, distance_sq(v.at, off_lane))
            else {
                continue;
            };
            let Some(drawn) = catalogue.look_of(model as u8, u64::from(v.id)) else {
                continue;
            };
            let lamps = LIGHTS | if v.slows { BRAKE } else { 0 } | LAMP_BEACON;
            let bucket = drawn.look * TIERS as u8 + catalogue.tier(drawn.model, far);
            let id = RENDER_IDS + i64::from(v.id);
            let nose = Vector3::new(v.dir.x, v.rise, v.dir.y).normalized();
            visit(bucket, off_lane, id, v.at, nose, drawn.custom(0.0, lamps));
        }
    }

    /// The vehicles on streets: id, lane, how far along it, how much of it is left, and speed.
    #[cfg(test)]
    pub(crate) fn service_on_lane(&self) -> Vec<(u32, usize, f32, f32, f32)> {
        let lanes = &self.transit_network.lane_system.lanes;
        (self.services.vehicles.iter())
            .filter_map(|v| match v.place {
                Place::Lane { lane, d } if lanes[lane].edge_id != usize::MAX => {
                    Some((v.id, lane, d, lanes[lane].length - d, v.speed))
                }
                _ => None,
            })
            .collect()
    }

    /// Puts vehicle `id` on `lane` at `d` with nothing to do but to drive on over `next`.
    #[cfg(test)]
    pub(crate) fn put_service(&mut self, id: u32, lane: usize, d: f32, next: usize) {
        let (at, way) = sample_lane_pose(&self.transit_network.lane_system.lanes[lane], d).unwrap();
        let v = self.services.vehicles.iter_mut().find(|v| v.id == id).unwrap();
        (v.at, v.dir, v.rise) = (at, flat(way).normalized(), 0.0);
        (v.place, v.next, v.speed, v.stand_s, v.turns) = (Place::Lane { lane, d }, next, 0.0, 0.0, false);
    }

    /// Moves the service vehicles alone, without the traffic.
    #[cfg(test)]
    pub(crate) fn step_services(&mut self, dt: f32) {
        self.tick_services(dt);
    }

    /// The lane of vehicle `id`, connectors too, and how far along it its middle is.
    #[cfg(test)]
    pub(crate) fn service_place(&self, id: u32) -> Option<(usize, f32)> {
        self.services.vehicles.iter().find(|v| v.id == id).and_then(|v| match v.place {
            Place::Lane { lane, d } => Some((lane, d)),
            Place::Yard { .. } => None,
        })
    }

    /// Where each vehicle on a street is in its lane, and what holds it.
    #[cfg(test)]
    pub(crate) fn service_holds(&self) -> Vec<String> {
        let (network, lanes) = (&self.transit_network, &self.transit_network.lane_system.lanes);
        (self.services.vehicles.iter())
            .filter_map(|v| {
                let Place::Lane { lane, d } = v.place else {
                    return None;
                };
                let half = SWEEPER.half_length;
                let free = self.agents.road_gap_ahead(lane, d, half, v.id, network);
                let may = lanes.get(v.next).map(|next| {
                    let enter = self.agents.connector_may_enter(v.next, half, network, &self.region_graph);
                    let beyond = self.agents.road_gap_ahead(v.next, 0.0, 0.0, v.id, network);
                    (next.length, enter, beyond)
                });
                let near: Vec<String> = (self.agents.lane_buckets[lane].iter())
                    .filter(|e| (e.0 - d).abs() < 25.0)
                    .map(|&(at, car, h)| {
                        let a = &self.agents;
                        format!(
                            "{car} at {at:.1}±{h:.1} {:.1} m/s offset {:.1} transit {} gap {:.1}",
                            a.speed[car], a.road_offset(car), a.transit[car],
                            a.body_gap_of(car),
                        )
                    })
                    .collect();
                Some(format!(
                    "{}: {near:?} {:?} edge {:?} d {d:.1} of {:.1}, free {free:.1}, next {may:?}, exits {:?}",
                    v.id,
                    lanes[lane].lane_type,
                    (lanes[lane].edge_id != usize::MAX).then_some(lanes[lane].edge_id),
                    lanes[lane].length,
                    lanes[lane].next_lanes,
                ))
            })
            .collect()
    }

    /// How deep the deepest service vehicle is in a car of its own lane, metres.
    #[cfg(test)]
    pub(crate) fn service_overlap(&self) -> f32 {
        (self.services.vehicles.iter())
            .filter_map(|v| {
                let Place::Lane { lane, d } = v.place else {
                    return None;
                };
                let half = SWEEPER.half_length;
                (self.agents.lane_buckets.get(lane)?.iter())
                    .filter(|entry| self.agents.road_offset(entry.1).abs() < 1.0)
                    .map(|&(at, _, h)| half + h - (at - d).abs())
                    .max_by(f32::total_cmp)
            })
            .fold(0.0, f32::max)
    }
}
