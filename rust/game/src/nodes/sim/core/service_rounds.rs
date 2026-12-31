// SPDX-License-Identifier: GPL-3.0-or-later

//! The rounds of the city's own vehicles (`TRAFFIC-61`, `docs/traffic.md` "Service vehicles"): the
//! waste stations' garbage trucks and the depots' street sweepers.
//!
//! One on the road is an agent, a carrier as a delivery lorry or a hearse is: it drives by the
//! traffic's rules, leaves its lane for the kerb stop of the building it goes to, where nobody
//! waits behind it, and goes back into its own bay. This module only says where it goes next. It
//! acts on events alone, one check where each leg ends ([`TripEvent::ServiceCheck`]) and once a game
//! hour for those at home, reads nothing drawn, and a save keeps it. One at home is no agent: it is
//! drawn in its bay with the parked cars. Where a sweeper goes is in [`sweeping`]; what it leaves
//! clean is drawn from where it is, and nothing here knows of it.

mod sweeping;

use std::collections::HashMap;

use godot::prelude::{Vector2, Vector3};
use serde::{Deserialize, Serialize};

use super::SimCore;
use super::trips::TripEvent;
use crate::nodes::sim::render::agent_inspection::{agent_position, route_lines};
use crate::simulation::buildings::allocator::Building;
use crate::simulation::core::handles::Handle;
use crate::simulation::core::scheduler::SLOTS_PER_MINUTE;
use crate::simulation::economy::agents::{
    AgentHandle, VEHICLE_AMBULANCE, VEHICLE_GARBAGE_TRUCK, VEHICLE_SWEEPER, hearse_identity, service_base, service_trip,
};
use crate::simulation::parking::lots::dock_anchor_count;
use crate::simulation::parking::{ParkingTripPhase, Place};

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
/// A vehicle stands in its bay for this long before it is sent out again: a truck tips.
const TIP_S: f32 = 14.0;
/// Loads as the player's truck counts them.
const FULL_LOAD: u32 = 40;
/// Bins are left to the player for this long after they are full.
const LEFT_FULL_MIN: u32 = 480;
/// A truck sets out for the same building again after this long.
const SEEK_AGAIN_MIN: u32 = 1_440;
/// The buildings without a way there that one check tries before its vehicle goes home.
const TRIES: usize = 8;

/// What a service vehicle is out for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Duty {
    /// Sweeps the streets.
    Sweep = 0,
    /// Empties the garbage bins.
    Collect = 1,
}

impl Duty {
    // The asset its vehicles are based at, without the pack's name.
    fn base(self) -> &'static str {
        match self {
            Self::Sweep => "building.government.katuvarikko",
            Self::Collect => super::garbage::STATION,
        }
    }

    fn vehicle(self) -> u8 {
        match self {
            Self::Sweep => VEHICLE_SWEEPER,
            Self::Collect => VEHICLE_GARBAGE_TRUCK,
        }
    }

    // Half its vehicle's length, metres.
    fn half_length(self) -> f32 {
        match self {
            Self::Sweep => 2.31,
            Self::Collect => 4.0,
        }
    }
}

/// What a service vehicle is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Doing {
    /// Sweeps along the streets.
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

// One vehicle of a base.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Vehicle {
    id: u32,
    duty: Duty,
    // Its base (`building_key`), and which of the base's vehicles and bays it is and has.
    base: i64,
    bay: usize,
    // The bits of its agent's handle, those of none while it is at home.
    agent: u64,
    load: u32,
    // The building it drives to or stands at; none on its way home and there.
    to: Option<i64>,
}

impl Vehicle {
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

/// The bases' vehicles and where they went.
#[derive(Default)]
pub(crate) struct ServiceRounds {
    vehicles: Vec<Vehicle>,
    // The buildings a truck set out for in the last day, and the minute it did.
    pub(super) sought: HashMap<i64, u32>,
    // The minute each street was last served by a sweeper, by `sweeping::street_key`.
    served: HashMap<u64, u32>,
    // The last vehicle's number.
    last_id: u32,
    // Whether the bays show who is at home.
    shown: bool,
    /// The player collects the garbage: the trucks leave the bins alone and go home. Not saved.
    pub(crate) player_collects: bool,
}

/// The rounds as a save holds them.
#[derive(Serialize, Deserialize)]
pub(crate) struct SavedRounds {
    vehicles: Vec<Vehicle>,
    // Both in order, so that a city saves the same bytes twice.
    sought: Vec<(i64, u32)>,
    served: Vec<(u64, u32)>,
    last_id: u32,
}

impl SavedRounds {
    /// Reads a save's `text`.
    pub(crate) fn read(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| format!("service vehicles: {e}"))
    }
}

fn in_order<K: Ord + Copy>(minutes: &HashMap<K, u32>) -> Vec<(K, u32)> {
    let mut rows: Vec<_> = minutes.iter().map(|(&key, &since)| (key, since)).collect();
    rows.sort_unstable();
    rows
}

impl ServiceRounds {
    // The vehicle agent `agent` is. O(vehicles).
    fn of_agent(&self, agent: AgentHandle) -> Option<usize> {
        (!agent.is_none()).then(|| self.vehicles.iter().position(|v| v.agent() == agent)).flatten()
    }

    // Whether truck `k` takes no more bins: it is full, or the player collects them.
    fn takes_no_more(&self, k: usize) -> bool {
        self.vehicles[k].load >= FULL_LOAD || self.player_collects
    }
}

impl SimCore {
    /// The rounds as a save keeps them. O(n log n) in the buildings and streets served.
    pub(crate) fn saved_services(&self) -> Result<String, String> {
        let rounds = &self.rounds;
        serde_json::to_string(&SavedRounds {
            vehicles: rounds.vehicles.clone(),
            sought: in_order(&rounds.sought),
            served: in_order(&rounds.served),
            last_id: rounds.last_id,
        })
        .map_err(|e| e.to_string())
    }

    /// Goes on with the rounds of a loaded city, whose agents have the handles they were saved with.
    pub(crate) fn adopt_loaded_services(&mut self, saved: SavedRounds) {
        // The load built every lane; its streets are as old as they were.
        self.transit_network.lane_system.take_new_streets();
        self.rounds = ServiceRounds {
            vehicles: saved.vehicles,
            sought: saved.sought.into_iter().collect(),
            served: saved.served.into_iter().collect(),
            last_id: saved.last_id,
            shown: false,
            player_collects: self.rounds.player_collects,
        };
    }

    // The dock of vehicle `k`: the bay of its number of those its base has published. O(bays).
    fn service_dock(&self, k: usize) -> Option<Handle<Place>> {
        let v = &self.rounds.vehicles[k];
        self.parking.building_docks(v.base as u64).nth(v.bay)
    }

    // The vehicles of base `i`, each with the bay of its number: one for each loading bay of its
    // asset, those no road reaches among them, whose vehicles set out from its kerb. O(anchors).
    fn service_bays(&self, i: usize) -> usize {
        let entry = self.allocator.registry.get(&self.allocator.buildings[i].asset_id);
        entry.map_or(0, |entry| dock_anchor_count(&entry.manifest.anchors))
    }

    // Gives each finished base its vehicles, a loaded one those its asset has got since, and takes
    // those of a base that is gone and any that lost its way off the road. O(buildings + vehicles x
    // bases), once a game hour.
    fn staff_bases(&mut self) {
        let core = &*self;
        let bases: Vec<(Duty, i64, usize)> = [Duty::Collect, Duty::Sweep].into_iter()
            .flat_map(|duty| {
                core.finished(duty.base()).map(move |i| (duty, core.building_key(i), core.service_bays(i)))
            })
            .filter(|&(_, key, _)| key >= 0)
            .collect();
        let stands = |v: &Vehicle| {
            bases.iter().any(|&(duty, base, bays)| (duty, base) == (v.duty, v.base) && v.bay < bays)
        };
        for k in 0..self.rounds.vehicles.len() {
            let v = &self.rounds.vehicles[k];
            let on_way = |i: usize| self.agents.target_building[i] != usize::MAX;
            let lost = !self.agents.resolve_agent(v.agent()).is_some_and(on_way)
                || v.to.is_some_and(|to| self.building_of(to).is_none())
                || !stands(v);
            if lost && !v.at_home() {
                self.recall(k);
            }
        }
        self.rounds.vehicles.retain(stands);
        for &(duty, base, bays) in &bases {
            // Its bays are taken from the first on.
            let staffed = self.rounds.vehicles.iter().filter(|v| v.base == base).count();
            for bay in staffed..bays {
                self.rounds.last_id += 1;
                let (id, agent) = (self.rounds.last_id, AgentHandle::NONE.to_bits());
                self.rounds.vehicles.push(Vehicle { id, duty, base, bay, agent, load: 0, to: None });
                self.rounds.shown = false;
            }
        }
    }

    // Vehicle `k` is at home from now on, its agent taken off the road if it is there. O(1).
    fn recall(&mut self, k: usize) {
        let agent = self.rounds.vehicles[k].agent();
        if let Some(i) = self.agents.resolve_agent(agent) {
            self.agents.remove_freight_carrier(i, self.agents.freight_shipment_id[i]);
        }
        self.rounds.vehicles[k].come_home();
        self.rounds.shown = false;
    }

    /// Takes the vehicles off the road that come from, drive to or leave building `index` (its
    /// handle `handle`), which is about to be removed: before its undo journal, which restores the
    /// carriers it names. They are at home. O(vehicles).
    pub(crate) fn recall_services_of(&mut self, index: usize, handle: Handle<Building>) {
        let key = handle.to_bits() as i64;
        for k in 0..self.rounds.vehicles.len() {
            let v = &self.rounds.vehicles[k];
            let leaves = (self.agents.resolve_agent(v.agent()))
                .is_some_and(|i| self.agents.current_building[i] == index);
            if !v.at_home() && (v.base == key || v.to == Some(key) || leaves) {
                self.recall(k);
            }
        }
    }

    /// Once a game hour: sends out the vehicles at home that have somewhere to go. O(buildings) a
    /// vehicle at home, plus a route plan each one sent.
    pub(super) fn send_services(&mut self) {
        self.staff_bases();
        self.forget_streets();
        for k in 0..self.rounds.vehicles.len() {
            if self.rounds.vehicles[k].at_home() {
                self.next_stop(k);
            }
        }
    }

    /// The slot at which vehicle `i`, whose leg just ended, is to be checked: after the time a
    /// truck's helper takes at the bins there, or it takes in its bay. A sweeper drives on from a
    /// kerb at once. O(buildings near).
    pub(super) fn service_check_slot(&self, i: usize, slot: u64) -> u64 {
        let v = self.rounds.of_agent(self.agents.handles.handle(i)).map(|k| &self.rounds.vehicles[k]);
        let stand_s = match v.and_then(|v| Some((v.duty, self.building_of(v.to?)?))) {
            Some((Duty::Sweep, _)) => 0.0,
            Some((Duty::Collect, building)) => {
                let bins = self.bins_in_reach(i, building);
                let trips = (bins.len() as f32 * 0.5).ceil().clamp(1.0, 2.0);
                let spilled = |&&(key, k): &&(i64, usize)| self.stored_bins(key)[k].spilled();
                TRIP_S * trips + SPILL_S * bins.iter().filter(spilled).count() as f32
            }
            None => TIP_S,
        };
        let minutes = f64::from(stand_s) / self.time.seconds_per_minute();
        slot + (minutes * SLOTS_PER_MINUTE as f64).ceil() as u64
    }

    /// One check of the vehicle `carrier` where a leg of its round ended: at a kerb a truck's bins
    /// are empty and it drives on, in its bay it has tipped and is sent out again or stays. Nothing
    /// for one still on its way, waiting at the gate for a bay, or gone.
    pub(super) fn check_service(&mut self, carrier: AgentHandle) {
        let (Some(k), Some(i)) = (self.rounds.of_agent(carrier), self.agents.resolve_agent(carrier))
        else {
            return;
        };
        let Vehicle { base, to, duty, .. } = self.rounds.vehicles[k];
        let Some(here) = self.building_of(to.unwrap_or(base)) else {
            return;
        };
        if !self.agents.freight_carrier_stands_at(i, here, false, &self.allocator) {
            return;
        }
        if to.is_none() {
            self.rounds.vehicles[k].load = 0;
        } else if duty == Duty::Collect && !self.rounds.player_collects {
            for (key, bin) in self.bins_in_reach(i, here) {
                self.rounds.vehicles[k].load += self.stored_bins(key)[bin].load();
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

    // Sends vehicle `k`, at home or standing where a leg of its ended, to the next bins or street;
    // with none left or a full load home, where it stays.
    fn next_stop(&mut self, k: usize) {
        let now = self.minutes();
        self.rounds.sought.retain(|_, since| now.saturating_sub(*since) < SEEK_AGAIN_MIN);
        let dock = self.service_dock(k);
        let v = &self.rounds.vehicles[k];
        let duty = v.duty;
        let Some(base) = self.building_of(v.base) else {
            return;
        };
        let from = v.to.and_then(|to| self.building_of(to)).unwrap_or(base);
        let trip = service_trip(self.allocator.building_handles.handle(base));
        // Another stands in its bay until it has left.
        let held = |dock| self.agents.holds_freight_dock(self.parking.dock_holder(dock), dock);
        if v.at_home() && dock.is_some_and(held) {
            return;
        }
        for _ in 0..TRIES {
            let next = match duty {
                Duty::Sweep => self.pick_street(base, from),
                Duty::Collect if self.rounds.takes_no_more(k) => None,
                Duty::Collect => self.pick_stop(k),
            };
            let Some(next) = next else { break };
            let key = self.building_key(next);
            match duty {
                Duty::Sweep => self.serve_street_of(next, now),
                Duty::Collect => {
                    self.rounds.sought.insert(key, now);
                }
            }
            let sent = if let Some(i) = self.agents.resolve_agent(self.rounds.vehicles[k].agent()) {
                self.route_service(i, from, next).then_some(i)
            } else {
                let sent = self.agents.spawn_city_carrier_in_dock(
                    trip,
                    duty.vehicle(),
                    base,
                    dock,
                    next,
                    &mut self.parking,
                    &self.allocator,
                    &self.transit_network,
                    &self.region_graph,
                );
                if let Some(i) = sent {
                    self.rounds.vehicles[k].agent = self.agents.agent_handle(i).to_bits();
                    self.rounds.shown = false;
                }
                sent
            };
            if let Some(i) = sent {
                self.rounds.vehicles[k].to = Some(key);
                if duty == Duty::Sweep {
                    self.serve_route(i, now);
                }
                return;
            }
        }
        let v = &self.rounds.vehicles[k];
        if v.at_home() {
            return;
        }
        let i = self.agents.resolve_agent(v.agent()).filter(|_| v.to.is_some());
        if let Some(i) = i.filter(|&i| self.route_service(i, from, base)) {
            self.rounds.vehicles[k].to = None;
            self.name_service_bay(k);
            if duty == Duty::Sweep {
                self.serve_route(i, now);
            }
        } else {
            // It stands in its bay, or no road leads there.
            self.recall(k);
        }
    }

    fn route_service(&mut self, i: usize, from: usize, to: usize) -> bool {
        self.agents.route_freight_carrier_building_to_building(
            i,
            from,
            to,
            &self.allocator,
            &self.transit_network,
            &self.region_graph,
        )
    }

    // Names vehicle `k` on its way home its own bay. O(bays).
    fn name_service_bay(&mut self, k: usize) {
        let v = &self.rounds.vehicles[k];
        if let Some(i) = self.agents.resolve_agent(v.agent())
            && v.to.is_none()
        {
            let dock = self.service_dock(k).unwrap_or(Handle::NONE);
            self.agents.name_dock_ahead(i, dock);
        }
    }

    /// The docks of `base` were published anew: its vehicles on their way home are named theirs, and
    /// those at home stand in them. O(vehicles + bays).
    pub(super) fn service_docks_published(&mut self, base: u64) {
        for k in 0..self.rounds.vehicles.len() {
            if self.rounds.vehicles[k].base == base as i64 {
                self.name_service_bay(k);
                self.rounds.shown = false;
            }
        }
    }

    // The building truck `k` empties next, of those with bins full for `LEFT_FULL_MIN` or spilled that
    // no truck set out for in the last day: from a kerb the next one ahead on its street's side, else,
    // and from home, the nearest in a straight line. The buildings about it are looked at first, the
    // whole city when none of them has any. O(buildings of the chunks near), else O(buildings).
    pub(super) fn pick_stop(&self, k: usize) -> Option<usize> {
        let truck = &self.rounds.vehicles[k];
        let entrances = &self.allocator.entrances;
        let agent = self.agents.resolve_agent(truck.agent());
        let kerb = truck.to.and_then(|to| self.building_of(to)).zip(agent);
        let here = kerb.map(|(here, _)| here).or_else(|| self.building_of(truck.base))?;
        let at = entrances.get(here)?;
        // Which way along the street the lane beside its kerb goes.
        let way = kerb.map(|(_, i)| {
            let lane = self.agents.planned_detach_lane_id[i] as usize;
            let forward = self.transit_network.lane_system.lanes.get(lane).is_none_or(|l| l.is_fwd);
            if forward { 1.0 } else { -1.0 }
        });
        let first = |found: &mut dyn Iterator<Item = usize>, way: Option<f32>| {
            let ranked = found.filter_map(|b| {
                let (e, key) = (entrances.get(b)?, self.building_key(b));
                let waits = e.edge_idx != usize::MAX
                    && !self.rounds.sought.contains_key(&key)
                    && self.bins_are_due(key, LEFT_FULL_MIN);
                let ahead = way
                    .filter(|_| (e.edge_idx, e.side) == (at.edge_idx, at.side))
                    .map(|way| (e.entrance_s_m - at.entrance_s_m) * way)
                    .filter(|&on| on >= 0.0);
                let off = ahead.unwrap_or_else(|| e.curb_pos.distance_to(at.curb_pos));
                waits.then_some((ahead.is_none(), off, key, b))
            });
            ranked
                .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)))
                .map(|(.., b)| b)
        };
        let reach = Vector2::splat(NEAR_M);
        let near = self.buildings_in(at.curb_pos - reach, at.curb_pos + reach);
        first(&mut near.into_iter(), way)
            .or_else(|| first(&mut (0..self.allocator.buildings.len()), None))
    }

    /// Draws the vehicles at home in their bays, when one left or came back since the last snapshot.
    /// O(1), else O(vehicles x bays).
    pub(super) fn show_services_at_home(&mut self) {
        if std::mem::replace(&mut self.rounds.shown, true) {
            return;
        }
        for k in 0..self.rounds.vehicles.len() {
            if let Some(dock) = self.service_dock(k) {
                let v = &self.rounds.vehicles[k];
                self.parking.set_dock_parked(dock, v.at_home().then_some(v.duty.vehicle()));
            }
        }
    }

    /// The identity service vehicle `i` stands parked in its bay by, so that it keeps its look when
    /// it leaves; none for a base without bays. O(vehicles + bays).
    pub(crate) fn service_of_bay(&self, i: usize) -> Option<u64> {
        let base = service_base(self.agents.freight_shipment_id[i])?;
        let k = self.rounds.of_agent(self.agents.handles.handle(i))?;
        Some(hearse_identity(base.to_bits(), self.parking.dock_anchor(self.service_dock(k)?)?))
    }

    // Vehicle `k` for the scripts: its agent as it is drawn, or its bay while it is at home.
    fn seen_service(&self, k: usize) -> Option<Seen> {
        let v = &self.rounds.vehicles[k];
        let row = |at, dir, speed, works, on_lane| Seen {
            id: v.id,
            duty: v.duty,
            at,
            dir,
            speed,
            half_length: v.duty.half_length(),
            works,
            on_lane,
        };
        if let Some(i) = self.agents.resolve_agent(v.agent()) {
            let (at, dir, on_lane) = self.drawn_car_place(i)?;
            return Some(row(at, dir, self.agents.speed[i], self.empties_bins(i), on_lane));
        }
        let ([x, y, z], heading) = self.parking.dock_place(self.service_dock(k)?)?;
        let dir = -Vector2::new(heading.sin(), heading.cos());
        Some(row(Vector3::new(x, y, z), dir, 0.0, false, false))
    }

    /// Whether agent `i` is a garbage truck standing at a kerb with bins. O(1).
    pub(crate) fn empties_bins(&self, i: usize) -> bool {
        self.agents.vehicle_type[i] == VEHICLE_GARBAGE_TRUCK
            && self.agents.parking_trip[i].phase == ParkingTripPhase::AtKerb
            && !self.agents.parking_trip[i].freight_gate
    }

    /// Whether agent `i` has its beacon on: a truck at bins, a sweeper wherever it is out, and an
    /// ambulance (`CIV-04`) from leaving its bay until it stands in it again. O(1).
    pub(crate) fn has_beacon_on(&self, i: usize) -> bool {
        match self.agents.vehicle_type[i] {
            VEHICLE_SWEEPER => true,
            VEHICLE_AMBULANCE => self.agents.parking_trip[i].phase != ParkingTripPhase::AtDock,
            _ => self.empties_bins(i),
        }
    }

    /// The service vehicles, for the game's scripts. O(vehicles).
    pub(crate) fn seen_services(&self) -> impl Iterator<Item = Seen> + '_ {
        (0..self.rounds.vehicles.len()).filter_map(|k| self.seen_service(k))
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
        let k = self.rounds.vehicles.iter().position(|v| v.id == id)?;
        let v = &self.rounds.vehicles[k];
        let agent = self.agents.resolve_agent(v.agent());
        let in_yard = |i: usize| {
            matches!(self.agents.parking_trip[i].phase, ParkingTripPhase::PullIn | ParkingTripPhase::AtDock)
        };
        let doing = match agent {
            Some(i) if self.empties_bins(i) => Doing::AtBins,
            Some(_) if v.to.is_some() && v.duty == Duty::Sweep => Doing::Round,
            Some(_) if v.to.is_some() => Doing::ToBins,
            Some(i) if in_yard(i) => Doing::AtBase,
            Some(_) => Doing::Home,
            None => Doing::AtBase,
        };
        let drives = matches!(doing, Doing::ToBins | Doing::Home);
        Some(Closer {
            render_id: agent.map_or(-1, |i| self.agents.render_id[i] as i64),
            duty: v.duty,
            at: match agent {
                Some(i) => agent_position(self, i),
                None => self.seen_service(k)?.at,
            },
            doing,
            // The building a sweeper turns at is nothing to the player.
            place: (doing != Doing::Round).then(|| self.building_of(v.to.unwrap_or(v.base))).flatten(),
            left_m: agent.filter(|_| drives).map_or(0.0, |i| route_lines(self, i).remaining_m),
            load: (v.load as f32 / FULL_LOAD as f32).min(1.0),
        })
    }

    /// Schedules the check of vehicle `agent`, whose leg just ended (`i`), for when it is done there.
    pub(super) fn schedule_service_check(&mut self, agent: AgentHandle, i: usize, slot: u64) {
        let at = self.service_check_slot(i, slot);
        self.schedule_trip(at, TripEvent::ServiceCheck { carrier: agent });
    }

    /// What each vehicle of a duty holds, and whether it is at home.
    #[cfg(test)]
    pub(crate) fn service_loads(&self, duty: Duty) -> Vec<(u32, bool)> {
        let of_duty = self.rounds.vehicles.iter().filter(|v| v.duty == duty);
        of_duty.map(|v| (v.load, v.at_home())).collect()
    }
}
