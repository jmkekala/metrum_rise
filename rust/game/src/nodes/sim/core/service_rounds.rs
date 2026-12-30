// SPDX-License-Identifier: GPL-3.0-or-later

//! The rounds of the waste stations' garbage trucks (`TRAFFIC-61`, `docs/traffic.md` "Service
//! vehicles").
//!
//! A truck on the road is an agent, a carrier as a delivery lorry or a hearse is: it drives by the
//! traffic's rules, leaves its lane for the kerb stop of the building it empties, where nobody
//! waits behind it, and goes back into its own bay to tip. This module only says where it goes
//! next. It acts on events alone, one check where each leg ends ([`TripEvent::ServiceCheck`]) and
//! once a game hour for the trucks at home, reads nothing drawn, and a save keeps it. A truck at
//! home is no agent: it is drawn in its bay with the parked cars.

use std::collections::HashMap;

use godot::prelude::{Vector2, Vector3};
use serde::{Deserialize, Serialize};

use super::SimCore;
use super::service_fleet::ServiceFleet;
use super::trips::TripEvent;
use crate::nodes::sim::render::agent_inspection::{agent_position, route_lines};
use crate::simulation::buildings::allocator::Building;
use crate::simulation::core::handles::Handle;
use crate::simulation::core::scheduler::SLOTS_PER_MINUTE;
use crate::simulation::economy::agents::{
    AgentHandle, VEHICLE_GARBAGE_TRUCK, hearse_identity, service_base, service_trip,
};
use crate::simulation::parking::{ParkingTripPhase, Place};

/// The way through the waste station in its own frame, for the player's truck: the lane in through
/// its gate, the weighbridge, where a truck turns, where it tips with its nose along +X, and its
/// gate out.
pub(crate) const STATION_WAY: [[f32; 3]; 5] = [
    [5.1, 0.0, 45.0],
    [5.1, 0.0, 25.5],
    [15.0, 0.0, 7.0],
    [-20.2, 0.0, 7.0],
    [-2.3, 0.0, 45.0],
];

/// The trucks of a station, each with the bay of its number.
const TRUCKS: usize = 2;
/// How far a building's middle may be from the kerb its bins are asked for at.
pub(crate) const LAND_M: f32 = 45.0;
/// The helper fetches bins brought to the kerb up to this far from the truck.
const KERB_REACH_M: f32 = 9.0;
/// The next stop is looked for this far off before the whole city is: a building chunk.
const NEAR_M: f32 = 512.0;
/// The helper's trip, with one or two bins; two trips at a stop at most.
const TRIP_S: f32 = 9.0;
/// Longer for each bin with its garbage on the ground.
const SPILL_S: f32 = 3.0;
const TIP_S: f32 = 14.0;
/// Loads as the player's truck counts them.
const FULL_LOAD: u32 = 40;
/// Bins are left to the player for this long after they are full.
const LEFT_FULL_MIN: u32 = 480;
/// A truck sets out for the same building again after this long.
const SEEK_AGAIN_MIN: u32 = 1_440;
/// The buildings without a way there that one check tries before its truck goes home.
const TRIES: usize = 8;
/// The first truck's number for the scripts, past every sweeper's and still exact as a float.
const FIRST_ID: u32 = 1 << 20;

/// What a service vehicle is out for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Duty {
    /// Sweeps the streets.
    Sweep = 0,
    /// Empties the garbage bins.
    Collect = 1,
}

/// What a service vehicle is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Doing {
    /// Drives round the streets.
    Round,
    /// On its way to bins.
    ToBins,
    /// Stands at bins.
    AtBins,
    /// On its way to its base.
    Home,
    /// In its base's yard.
    AtBase,
}

/// One service vehicle for its card.
pub(crate) struct Closer {
    pub(crate) render_id: i64,
    pub(crate) duty: Duty,
    pub(crate) at: Vector3,
    pub(crate) doing: Doing,
    /// The building that goes with it.
    pub(crate) place: Option<usize>,
    /// How far it still drives there, metres.
    pub(crate) left_m: f32,
    /// How full it is, 0 to 1.
    pub(crate) load: f32,
}

/// A service vehicle as the game's scripts see it.
pub(crate) struct Seen {
    pub(crate) id: u32,
    pub(crate) duty: Duty,
    pub(crate) at: Vector3,
    pub(crate) dir: Vector2,
    pub(crate) speed: f32,
    /// Half its length, metres.
    pub(crate) half_length: f32,
    /// Whether it stands at bins.
    pub(crate) works: bool,
    /// Whether it is on a street.
    pub(crate) on_lane: bool,
}

// One truck of a station.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Truck {
    id: u32,
    // Its station (`building_key`), and which of the station's trucks and bays it is and has.
    base: i64,
    bay: usize,
    // The bits of its agent's handle, those of none while it is at home.
    agent: u64,
    load: u32,
    // The building whose bins it drives to or stands at; none on its way home and there.
    to: Option<i64>,
}

impl Truck {
    fn agent(&self) -> AgentHandle {
        Handle::from_bits(self.agent)
    }

    fn at_home(&self) -> bool {
        self.agent().is_none()
    }

    fn come_home(&mut self) {
        (self.agent, self.to, self.load) = (AgentHandle::NONE.to_bits(), None, 0);
    }
}

/// The waste stations' trucks and where they went.
#[derive(Default)]
pub(crate) struct ServiceRounds {
    trucks: Vec<Truck>,
    // The buildings a truck set out for in the last day, and the minute it did.
    pub(super) sought: HashMap<i64, u32>,
    next_id: u32,
    // Whether the bays show who is at home.
    shown: bool,
    /// The player collects the garbage: the trucks leave the bins alone and go home. Not saved.
    pub(crate) player_collects: bool,
}

/// The rounds as a save holds them.
#[derive(Serialize, Deserialize)]
pub(super) struct SavedRounds {
    trucks: Vec<Truck>,
    // In order, so that a city saves the same bytes twice.
    sought: Vec<(i64, u32)>,
    next_id: u32,
}

impl ServiceRounds {
    pub(super) fn saved(&self) -> SavedRounds {
        let mut sought: Vec<_> = self.sought.iter().map(|(&key, &since)| (key, since)).collect();
        sought.sort_unstable();
        SavedRounds { trucks: self.trucks.clone(), sought, next_id: self.next_id }
    }

    /// The rounds of a loaded city, whose agents have the handles they were saved with.
    pub(super) fn restored(saved: SavedRounds, player_collects: bool) -> Self {
        Self {
            trucks: saved.trucks,
            sought: saved.sought.into_iter().collect(),
            next_id: saved.next_id,
            shown: false,
            player_collects,
        }
    }

    // The truck agent `agent` is. O(trucks).
    fn of_agent(&self, agent: AgentHandle) -> Option<usize> {
        (!agent.is_none()).then(|| self.trucks.iter().position(|truck| truck.agent() == agent)).flatten()
    }
}

impl SimCore {
    // The dock of truck `k`: the bay of its number of those its station has published. O(bays).
    fn truck_dock(&self, k: usize) -> Option<Handle<Place>> {
        let truck = &self.rounds.trucks[k];
        self.parking.building_docks(truck.base as u64).nth(truck.bay)
    }

    // Gives each finished station its trucks, and takes those of a station that is gone and any
    // that lost its way off the road. O(buildings), once a game hour.
    fn staff_stations(&mut self) {
        let mut stations: Vec<i64> = self.waste_stations().map(|i| self.building_key(i)).collect();
        stations.retain(|&key| key >= 0);
        for k in 0..self.rounds.trucks.len() {
            let truck = &self.rounds.trucks[k];
            let on_way = |i: usize| self.agents.target_building[i] != usize::MAX;
            let lost = !self.agents.resolve_agent(truck.agent()).is_some_and(on_way)
                || truck.to.is_some_and(|to| self.building_of(to).is_none())
                || !stations.contains(&truck.base);
            if lost && !truck.at_home() {
                self.recall_truck(k);
            }
        }
        self.rounds.trucks.retain(|truck| stations.contains(&truck.base));
        for base in stations {
            if self.rounds.trucks.iter().any(|truck| truck.base == base) {
                continue;
            }
            for bay in 0..TRUCKS {
                let id = FIRST_ID + self.rounds.next_id;
                self.rounds.next_id += 1;
                let agent = AgentHandle::NONE.to_bits();
                self.rounds.trucks.push(Truck { id, base, bay, agent, load: 0, to: None });
            }
            self.rounds.shown = false;
        }
    }

    // Truck `k` is at home from now on, its agent taken off the road if it is there. O(1).
    fn recall_truck(&mut self, k: usize) {
        let agent = self.rounds.trucks[k].agent();
        if let Some(i) = self.agents.resolve_agent(agent) {
            self.agents.remove_freight_carrier(i, self.agents.freight_shipment_id[i]);
        }
        self.rounds.trucks[k].come_home();
        self.rounds.shown = false;
    }

    /// Takes the trucks off the road that come from, drive to or leave building `index` (its handle
    /// `handle`), which is about to be removed: before its undo journal, which restores the carriers
    /// it names. They are at home. O(trucks).
    pub(crate) fn recall_trucks_of(&mut self, index: usize, handle: Handle<Building>) {
        let key = handle.to_bits() as i64;
        for k in 0..self.rounds.trucks.len() {
            let truck = &self.rounds.trucks[k];
            let leaves = (self.agents.resolve_agent(truck.agent()))
                .is_some_and(|i| self.agents.current_building[i] == index);
            if !truck.at_home() && (truck.base == key || truck.to == Some(key) || leaves) {
                self.recall_truck(k);
            }
        }
    }

    /// Once a game hour: sends out the trucks at home that have bins to empty. O(buildings) a truck
    /// at home, plus a route plan each one sent.
    pub(super) fn send_trucks(&mut self) {
        self.staff_stations();
        for k in 0..self.rounds.trucks.len() {
            if self.rounds.trucks[k].at_home() {
                self.next_stop(k);
            }
        }
    }

    /// The slot at which truck `i`, whose leg just ended, is to be checked: after the time its
    /// helper takes at the bins there, or it takes to tip. O(buildings near).
    pub(super) fn service_check_slot(&self, i: usize, slot: u64) -> u64 {
        let truck = self.rounds.of_agent(self.agents.handles.handle(i)).map(|k| &self.rounds.trucks[k]);
        let stand_s = match truck.map(|truck| truck.to.and_then(|to| self.building_of(to))) {
            Some(Some(building)) => {
                let bins = self.bins_in_reach(i, building);
                let trips = (bins.len() as f32 * 0.5).ceil().clamp(1.0, 2.0);
                let spilled = |&&(key, k): &&(i64, usize)| self.stored_bins(key)[k].spilled();
                TRIP_S * trips + SPILL_S * bins.iter().filter(spilled).count() as f32
            }
            _ => TIP_S,
        };
        let minutes = f64::from(stand_s) / self.time.seconds_per_minute();
        slot + (minutes * SLOTS_PER_MINUTE as f64).ceil() as u64
    }

    /// One check of the truck `carrier` where a leg of its round ended: at a kerb its bins are
    /// empty and it drives on, in its bay it has tipped and is sent out again or stays. Nothing for
    /// one still on its way, waiting at the gate for a bay, or gone.
    pub(super) fn check_truck(&mut self, carrier: AgentHandle) {
        let (Some(k), Some(i)) = (self.rounds.of_agent(carrier), self.agents.resolve_agent(carrier))
        else {
            return;
        };
        let Truck { base, to, .. } = self.rounds.trucks[k];
        let Some(here) = self.building_of(to.unwrap_or(base)) else {
            return;
        };
        if !self.agents.freight_carrier_stands_at(i, here, false, &self.allocator) {
            return;
        }
        if to.is_none() {
            self.rounds.trucks[k].load = 0;
        } else if !self.rounds.player_collects {
            for (key, bin) in self.bins_in_reach(i, here) {
                self.rounds.trucks[k].load += self.stored_bins(key)[bin].load();
                self.truck_empties(key, bin);
            }
        }
        self.next_stop(k);
    }

    // The ready bins that truck `i` at the kerb of building `here` empties: that building's, and
    // those of its neighbours on that side whose bins are brought to the kerb beside it.
    // O(buildings of the chunks near).
    fn bins_in_reach(&self, i: usize, here: usize) -> Vec<(i64, usize)> {
        let at = Vector2::new(self.agents.pos_x[i], self.agents.pos_y[i]);
        let street = |b: usize| self.allocator.entrances.get(b).map(|e| (e.edge_idx, e.side));
        let near = |b: usize| {
            b == here
                || street(b) == street(here)
                    && self.bins_kerb(b).is_some_and(|kerb| kerb.distance_to(at) <= KERB_REACH_M)
        };
        let reach = Vector2::splat(LAND_M);
        let mut found = self.buildings_in(at - reach, at + reach);
        found.retain(|&b| b != here);
        (std::iter::once(here).chain(found))
            .filter(|&b| near(b))
            .flat_map(|b| {
                let key = self.building_key(b);
                let bins = self.stored_bins(key).iter().enumerate();
                bins.filter(|(_, bin)| bin.is_ready()).map(move |(k, _)| (key, k))
            })
            .collect()
    }

    // Sends truck `k`, at home or standing where a leg of its ended, to the next bins; with none
    // left or a full load home, where it stays.
    fn next_stop(&mut self, k: usize) {
        let now = self.minutes();
        self.rounds.sought.retain(|_, since| now.saturating_sub(*since) < SEEK_AGAIN_MIN);
        let dock = self.truck_dock(k);
        let truck = &self.rounds.trucks[k];
        let Some(base) = self.building_of(truck.base) else {
            return;
        };
        let from = truck.to.and_then(|to| self.building_of(to)).unwrap_or(base);
        let trip = service_trip(self.allocator.building_handles.handle(base));
        // Another stands in its bay until it has left.
        let held = |dock| self.agents.holds_freight_dock(self.parking.dock_holder(dock), dock);
        if truck.at_home() && dock.is_some_and(held) {
            return;
        }
        for _ in 0..TRIES {
            if self.rounds.trucks[k].load >= FULL_LOAD || self.rounds.player_collects {
                break;
            }
            let Some(next) = self.pick_stop(k) else { break };
            let key = self.building_key(next);
            self.rounds.sought.insert(key, now);
            let sent = if let Some(i) = self.agents.resolve_agent(self.rounds.trucks[k].agent()) {
                self.route_truck(i, from, next)
            } else {
                let sent = self.agents.spawn_city_carrier_in_dock(
                    trip,
                    VEHICLE_GARBAGE_TRUCK,
                    base,
                    dock,
                    next,
                    &mut self.parking,
                    &self.allocator,
                    &self.transit_network,
                    &self.region_graph,
                );
                if let Some(i) = sent {
                    self.rounds.trucks[k].agent = self.agents.agent_handle(i).to_bits();
                    self.rounds.shown = false;
                }
                sent.is_some()
            };
            if sent {
                self.rounds.trucks[k].to = Some(key);
                return;
            }
        }
        let truck = &self.rounds.trucks[k];
        if truck.at_home() {
            return;
        }
        let i = self.agents.resolve_agent(truck.agent()).filter(|_| truck.to.is_some());
        if i.is_some_and(|i| self.route_truck(i, from, base)) {
            self.rounds.trucks[k].to = None;
            self.name_truck_bay(k);
        } else {
            // It stands in its bay, or no road leads there.
            self.recall_truck(k);
        }
    }

    fn route_truck(&mut self, i: usize, from: usize, to: usize) -> bool {
        self.agents.route_freight_carrier_building_to_building(
            i,
            from,
            to,
            &self.allocator,
            &self.transit_network,
            &self.region_graph,
        )
    }

    // Names truck `k` on its way home its own bay. O(bays).
    fn name_truck_bay(&mut self, k: usize) {
        let truck = &self.rounds.trucks[k];
        if let Some(i) = self.agents.resolve_agent(truck.agent())
            && truck.to.is_none()
        {
            let dock = self.truck_dock(k).unwrap_or(Handle::NONE);
            self.agents.name_dock_ahead(i, dock);
        }
    }

    /// The docks of `base` were published anew: its trucks on their way home are named theirs, and
    /// those at home stand in them. O(trucks + bays).
    pub(super) fn truck_docks_published(&mut self, base: u64) {
        for k in 0..self.rounds.trucks.len() {
            if self.rounds.trucks[k].base == base as i64 {
                self.name_truck_bay(k);
                self.rounds.shown = false;
            }
        }
    }

    // The building truck `k` empties next, of those with bins full for `LEFT_FULL_MIN` that no truck
    // set out for in the last day: from a kerb the next one ahead on its street's side, else the
    // nearest within the building chunks about it; from home, and with none near, the one whose bins
    // are full for longest anywhere. O(buildings of the chunks near), else O(buildings).
    fn pick_stop(&self, k: usize) -> Option<usize> {
        let truck = &self.rounds.trucks[k];
        let entrances = &self.allocator.entrances;
        let waits = |i: usize| {
            let key = self.building_key(i);
            let street = entrances.get(i).is_some_and(|e| e.edge_idx != usize::MAX);
            (street && !self.rounds.sought.contains_key(&key))
                .then(|| self.pickup_order(key, LEFT_FULL_MIN))
                .flatten()
        };
        let agent = self.agents.resolve_agent(truck.agent());
        if let Some((here, i)) = truck.to.and_then(|to| self.building_of(to)).zip(agent) {
            let lane = self.agents.planned_detach_lane_id[i] as usize;
            let forward = self.transit_network.lane_system.lanes.get(lane).is_none_or(|l| l.is_fwd);
            let (at, reach) = (&entrances[here], Vector2::splat(NEAR_M));
            let near = self.buildings_in(at.curb_pos - reach, at.curb_pos + reach).into_iter();
            let nearest = near.filter(|&b| waits(b).is_some()).map(|b| {
                let e = &entrances[b];
                let on = (e.entrance_s_m - at.entrance_s_m) * if forward { 1.0 } else { -1.0 };
                let street = (e.edge_idx, e.side) == (at.edge_idx, at.side) && on >= 0.0;
                (!street, if street { on } else { e.curb_pos.distance_to(at.curb_pos) }, b)
            });
            let first = nearest.min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
            if let Some((.., b)) = first {
                return Some(b);
            }
        }
        (0..self.allocator.buildings.len())
            .filter_map(|b| Some((waits(b)?, self.building_key(b), b)))
            .min()
            .map(|(.., b)| b)
    }

    /// Draws the trucks at home in their bays, when one left or came back since the last snapshot.
    /// O(1), else O(trucks x bays).
    pub(super) fn show_trucks_at_home(&mut self) {
        if std::mem::replace(&mut self.rounds.shown, true) {
            return;
        }
        for k in 0..self.rounds.trucks.len() {
            if let Some(dock) = self.truck_dock(k) {
                let home = self.rounds.trucks[k].at_home();
                self.parking.set_dock_parked(dock, home.then_some(VEHICLE_GARBAGE_TRUCK));
            }
        }
    }

    /// The identity garbage truck `i` stands parked in its bay by, so that it keeps its look when it
    /// leaves; none for a station without bays. O(trucks + bays).
    pub(crate) fn truck_of_bay(&self, i: usize) -> Option<u64> {
        let base = service_base(self.agents.freight_shipment_id[i])?;
        let k = self.rounds.of_agent(self.agents.handles.handle(i))?;
        Some(hearse_identity(base.to_bits(), self.parking.dock_anchor(self.truck_dock(k)?)?))
    }

    // Truck `k` for the scripts: its agent as it is drawn, or its bay while it is at home.
    fn seen_truck(&self, k: usize) -> Option<Seen> {
        let truck = &self.rounds.trucks[k];
        let row = |at, dir, speed, works, on_lane| Seen {
            id: truck.id,
            duty: Duty::Collect,
            at,
            dir,
            speed,
            half_length: 4.0,
            works,
            on_lane,
        };
        if let Some(i) = self.agents.resolve_agent(truck.agent()) {
            let (at, dir, on_lane) = self.drawn_car_place(i)?;
            return Some(row(at, dir, self.agents.speed[i], self.empties_bins(i), on_lane));
        }
        let ([x, y, z], heading) = self.parking.dock_place(self.truck_dock(k)?)?;
        let dir = -Vector2::new(heading.sin(), heading.cos());
        Some(row(Vector3::new(x, y, z), dir, 0.0, false, false))
    }

    /// Whether agent `i` is a garbage truck standing at a kerb with bins. O(1).
    pub(crate) fn empties_bins(&self, i: usize) -> bool {
        self.agents.vehicle_type[i] == VEHICLE_GARBAGE_TRUCK
            && self.agents.parking_trip[i].phase == ParkingTripPhase::AtKerb
            && !self.agents.parking_trip[i].freight_gate
    }

    /// The service vehicles, for the game's scripts. O(vehicles).
    pub(crate) fn seen_services(&self) -> impl Iterator<Item = Seen> + '_ {
        let trucks = (0..self.rounds.trucks.len()).filter_map(|k| self.seen_truck(k));
        ServiceFleet::seen(&self.services).chain(trucks)
    }

    /// The service vehicle on a street or in its yard nearest `at` within `radius_m`: its id and
    /// how far off it is. O(vehicles).
    pub(crate) fn service_near(&self, at: Vector2, radius_m: f32) -> Option<(u32, f32)> {
        self.seen_services()
            .map(|v| {
                let off = Vector2::new(v.at.x, v.at.z) - at;
                // From its body, not its middle: it is long.
                let along = off.dot(v.dir).clamp(-v.half_length, v.half_length);
                (v.id, (off - v.dir * along).length())
            })
            .filter(|&(_, off)| off <= radius_m)
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
    }

    /// Vehicle `id` for its card, or `None` once it is gone. O(vehicles + its route).
    pub(crate) fn service_closer(&self, id: u32) -> Option<Closer> {
        let Some(k) = self.rounds.trucks.iter().position(|truck| truck.id == id) else {
            return self.sweeper_closer(id);
        };
        let truck = &self.rounds.trucks[k];
        let agent = self.agents.resolve_agent(truck.agent());
        let place = self.building_of(truck.to.unwrap_or(truck.base));
        let doing = match agent {
            Some(i) if self.empties_bins(i) => Doing::AtBins,
            Some(_) if truck.to.is_some() => Doing::ToBins,
            Some(i) if !self.agents.parking_trip[i].held_dock().is_none() => Doing::AtBase,
            Some(_) => Doing::Home,
            None => Doing::AtBase,
        };
        let drives = matches!(doing, Doing::ToBins | Doing::Home);
        Some(Closer {
            render_id: agent.map_or(-1, |i| self.agents.render_id[i] as i64),
            duty: Duty::Collect,
            at: match agent {
                Some(i) => agent_position(self, i),
                None => self.seen_truck(k)?.at,
            },
            doing,
            place,
            left_m: agent.filter(|_| drives).map_or(0.0, |i| route_lines(self, i).remaining_m),
            load: (truck.load as f32 / FULL_LOAD as f32).min(1.0),
        })
    }

    /// Schedules the check of truck `agent`, whose leg just ended (`i`), for when it is done there.
    pub(super) fn schedule_service_check(&mut self, agent: AgentHandle, i: usize, slot: u64) {
        let at = self.service_check_slot(i, slot);
        self.schedule_trip(at, TripEvent::ServiceCheck { carrier: agent });
    }

    /// What each truck holds, and whether it is at home.
    #[cfg(test)]
    pub(crate) fn truck_loads(&self) -> Vec<(u32, bool)> {
        self.rounds.trucks.iter().map(|truck| (truck.load, truck.at_home())).collect()
    }
}
