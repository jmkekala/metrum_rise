// SPDX-License-Identifier: GPL-3.0-or-later

//! The hospitals' ambulances (`CIV-04`, `docs/economy.md#illness-and-hospitals-civ-04`): a hospital
//! with loading bays has as many, each belonging to one bay, and they fetch one patient in three of
//! those who hold its beds (`economy/fetches.rs`).
//!
//! A patient with an open fetch is marked (`AgentSystem::ambulance_called`) and waits at home. The
//! mark and the fetch end together, here and nowhere else: when the ambulance has brought the
//! patient, when it cannot, and when the bed or the illness ends first ([`Hospitals::drop_call`]).
//! An ambulance out for a bed that ended drives on for nobody and comes home.
//!
//! An ambulance at home is drawn in its bay: each change marks its hospital, and the snapshot shows
//! the marked ones ([`Hospitals::take_changed`]).

use super::fetches::{Changed, Fetch, Fetches, base_of, serves_as};
use super::schools::HEALTHCARE_SERVICE_CLASS;
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::agents::{AgentHandle, AgentSystem, VEHICLE_AMBULANCE};
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::parking::ParkingSystem;
use std::collections::HashMap;

/// Who an ambulance fetches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Patient {
    /// The resident, or none once the bed ended with the ambulance out.
    pub agent: AgentHandle,
    /// The day the ambulance was called.
    pub asked_day: u32,
}

impl Patient {
    // No ambulance comes for the patient any longer: it travels itself. O(1).
    fn end_call(self, agents: &mut AgentSystem) {
        if let Some(i) = agents.resolve_agent(self.agent) {
            agents.set_ambulance_called(i, false);
        }
    }
}

/// A patient to be fetched from the building it lives in.
pub type PatientFetch = Fetch<Patient>;

/// One hospital's fetches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hospital {
    /// The hospital's building index.
    pub building: usize,
    // The open fetches in the order they were asked for: at most one a bed, and one an ambulance
    // that is out for nobody. Saved.
    fetches: Fetches<Patient>,
}

impl Hospital {
    /// The row of `building` and its saved fetches in order.
    pub(crate) fn restore(building: usize, fetches: Vec<PatientFetch>) -> Self {
        Self { building, fetches: Fetches::new(VEHICLE_AMBULANCE, fetches) }
    }

    /// The open fetches; those with an ambulance out come first, then the longest waiting.
    pub fn fetches(&self) -> &[PatientFetch] {
        &self.fetches.open
    }

    /// Whether the ambulance of the loading bay `bay` is at home. O(ambulances out).
    pub fn ambulance_at_home(&self, bay: u32) -> bool {
        self.fetches.at_home(bay)
    }

    // Sends the ambulances at home for the longest waiting ([`Fetches::send`]) and returns whether
    // anything changed. O(open fetches + bays × ambulances out) and one route plan a fetch sent or
    // given up.
    fn send(
        &mut self,
        agents: &mut AgentSystem,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> bool {
        self.follow_homes(agents, allocator);
        self.fetches.send(
            self.building, 0, agents, parking, allocator, network, graph, Patient::end_call,
        )
    }

    // Who still waits is fetched from the home it has now. O(open fetches).
    fn follow_homes(&mut self, agents: &AgentSystem, allocator: &BuildingAllocator) {
        for fetch in self.fetches.open.iter_mut().filter(|fetch| fetch.vehicle.is_none()) {
            if let Some(i) = agents.resolve_agent(fetch.who.agent) {
                fetch.home = allocator.building_handles.handle(agents.home_building[i]);
            }
        }
    }
}

/// Every hospital's ambulances.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hospitals {
    // One a placed hospital, in building index order.
    rows: Vec<Hospital>,
    /// Patients whose daily phase, on the day after an ambulance was called for them, still found
    /// them waiting, today and yesterday. Saved.
    pub waited_a_day: [u32; 2],
    // The hospitals whose ambulances at home may have changed since the last snapshot.
    changed: Changed,
}

impl Hospitals {
    /// Saved rows, in building index order, and counts; [`Self::refresh`] adds the hospitals
    /// without a fetch.
    pub(crate) fn restore(rows: Vec<Hospital>, waited_a_day: [u32; 2]) -> Self {
        debug_assert!(rows.is_sorted_by(|a, b| a.building < b.building));
        Self { rows, waited_a_day, changed: Changed::default() }
    }

    /// The rows in building index order.
    pub fn rows(&self) -> &[Hospital] {
        &self.rows
    }

    /// The row of `building`, or none. O(log hospitals).
    pub fn row(&self, building: usize) -> Option<&Hospital> {
        let at = self.rows.binary_search_by_key(&building, |row| row.building).ok()?;
        Some(&self.rows[at])
    }

    /// A hospital that changed since it was last taken, or none. O(1).
    pub fn take_changed(&mut self) -> Option<Handle<Building>> {
        self.changed.take()
    }

    /// The loading bay the ambulance `ambulance` of the hospital `building` belongs to, by its
    /// anchor. O(log hospitals + ambulances of this one).
    pub fn bay_of(&self, building: usize, ambulance: AgentHandle) -> Option<u32> {
        self.row(building)?.fetches.bay_of(ambulance)
    }

    // The row of `building`, or none. O(log hospitals).
    fn row_mut(&mut self, building: usize) -> Option<&mut Hospital> {
        let at = self.rows.binary_search_by_key(&building, |row| row.building).ok()?;
        Some(&mut self.rows[at])
    }

    /// Gives `building`, just placed or put back by an undo, a row if it is a hospital.
    /// O(hospitals).
    pub fn place(&mut self, building: usize, allocator: &BuildingAllocator) {
        if serves_as(allocator, building, HEALTHCARE_SERVICE_CLASS)
            && let Err(at) = self.rows.binary_search_by_key(&building, |row| row.building)
        {
            self.rows.insert(at, Hospital::restore(building, Vec::new()));
            self.changed.mark(allocator.building_handles.handle(building));
        }
    }

    /// Gives a row to every hospital without one, after a load or a change of the asset registry,
    /// and marks them all. O(buildings) registry lookups.
    pub fn refresh(&mut self, allocator: &BuildingAllocator) {
        for row in &self.rows {
            self.changed.mark(allocator.building_handles.handle(row.building));
        }
        for building in 0..allocator.buildings.len() {
            self.place(building, allocator);
        }
    }

    /// Calls an ambulance of the hospital whose bed resident `agent_idx`, idle at home, has just
    /// got, and sends one if one is at home; the patient waits for it. A hospital without a
    /// published bay has none, and its patient travels itself. O(log hospitals + open fetches of
    /// this one + bays × ambulances out) and a route plan.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn call(
        &mut self,
        agent_idx: usize,
        day: u32,
        agents: &mut AgentSystem,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        let hospital = agents.care_building[agent_idx];
        let base = allocator.building_handles.handle(hospital);
        let Some(row) = self.row_mut(hospital) else {
            return;
        };
        if !has_bays(base, parking) {
            return;
        }
        let home = allocator.building_handles.handle(agents.home_building[agent_idx]);
        let agent = agents.agent_handle(agent_idx);
        row.fetches.ask(home, Patient { agent, asked_day: day });
        agents.set_ambulance_called(agent_idx, true);
        if row.send(agents, parking, allocator, network, graph) {
            self.changed.mark(base);
        }
    }

    /// Ends the call of resident `agent_idx`, if one is open, before its bed or its illness ends or
    /// it leaves the city: a waiting fetch goes, and an ambulance out for it is out for nobody. One
    /// bit read without a call, else O(log hospitals + open fetches of its own).
    pub(super) fn drop_call(&mut self, agent_idx: usize, agents: &mut AgentSystem) {
        if !agents.ambulance_called(agent_idx) {
            return;
        }
        agents.set_ambulance_called(agent_idx, false);
        let agent = agents.agent_handle(agent_idx);
        let open = (self.row_mut(agents.care_building[agent_idx])).map(|row| &mut row.fetches.open);
        let at = open.and_then(|open| {
            let at = open.iter().position(|fetch| fetch.who.agent == agent)?;
            Some((open, at))
        });
        debug_assert!(at.is_some(), "agent {agent_idx} waits for an ambulance nobody called");
        let Some((open, at)) = at else {
            return;
        };
        if open[at].vehicle.is_none() {
            open.remove(at);
        } else {
            open[at].who.agent = AgentHandle::NONE;
        }
    }

    /// Counts resident `agent_idx` at its daily phase of `day` if it has waited since the day
    /// before. One bit read without a call, else O(log hospitals + open fetches of its own).
    pub(super) fn note_wait(&mut self, agent_idx: usize, day: u32, agents: &mut AgentSystem) {
        if !agents.ambulance_called(agent_idx) {
            return;
        }
        let agent = agents.agent_handle(agent_idx);
        let waits = |fetch: &PatientFetch| fetch.who.agent == agent && fetch.who.asked_day + 1 == day;
        if (self.row_mut(agents.care_building[agent_idx]))
            .is_some_and(|row| row.fetches.open.iter().any(waits))
        {
            self.waited_a_day[0] += 1;
        }
    }

    /// Sends the ambulances at home, each for its hospital's longest waiting patient. O(hospitals +
    /// open fetches + bays × ambulances out) plus one route plan a fetch sent, or given up for want
    /// of a route.
    pub fn send(
        &mut self,
        agents: &mut AgentSystem,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        for row in &mut self.rows {
            if row.send(agents, parking, allocator, network, graph) {
                self.changed.mark(allocator.building_handles.handle(row.building));
            }
        }
    }

    /// One check of `ambulance` where a leg of its trip ended ([`Fetches::check`]); back in its bay
    /// it is at home, and the next patient is sent for. Returns the patient whose call ended with
    /// the ambulance in its bay. O(log hospitals + open fetches of this one) plus a route plan.
    pub(super) fn check(
        &mut self,
        ambulance: AgentHandle,
        agents: &mut AgentSystem,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Option<usize> {
        let row = self.row_mut(base_of(ambulance, agents, allocator)?)?;
        let ended =
            row.fetches.check(ambulance, row.building, agents, parking, allocator, network, graph)?;
        ended.who.end_call(agents);
        row.send(agents, parking, allocator, network, graph);
        let hospital = allocator.building_handles.handle(row.building);
        self.changed.mark(hospital);
        // Read last: the ambulance that is gone may have renumbered it.
        agents.resolve_agent(ended.who.agent).filter(|_| ended.brought)
    }

    /// The docks of `building` (its handle `handle`) were published anew: its ambulances at home
    /// stand in the new ones, those on their way back are named theirs, and with no bay left nobody
    /// waits for one. O(log hospitals + ambulances out × bays + open fetches).
    pub fn docks_published(
        &mut self,
        building: usize,
        handle: Handle<Building>,
        agents: &mut AgentSystem,
        parking: &ParkingSystem,
    ) {
        let Some(row) = self.row_mut(building) else {
            return;
        };
        row.fetches.name_bays(handle, agents, parking);
        if !has_bays(handle, parking) {
            row.fetches.give_up(agents, |fetch| fetch.vehicle.is_none(), Patient::end_call);
        }
        self.changed.mark(handle);
    }

    /// Gives up every open fetch of `building` (its handle `handle`), which is about to be removed,
    /// as the hospital or as the home, with the ambulances out for them; before anybody leaves the
    /// building, as an ambulance taken off the road renumbers the agents. O(hospitals + open
    /// fetches).
    pub fn give_up_building(
        &mut self,
        building: usize,
        handle: Handle<Building>,
        agents: &mut AgentSystem,
        allocator: &BuildingAllocator,
    ) {
        for row in &mut self.rows {
            row.follow_homes(agents, allocator);
            let is_hospital = row.building == building;
            let ends = |fetch: &PatientFetch| is_hospital || fetch.home == handle;
            if row.fetches.give_up(agents, ends, Patient::end_call) {
                self.changed.mark(allocator.building_handles.handle(row.building));
            }
        }
    }

    /// Drops the row of `building`, which is being removed. O(hospitals).
    pub(crate) fn remove(&mut self, building: usize) {
        self.rows.retain(|row| {
            let goes = row.building == building;
            debug_assert!(!goes || row.fetches.open.is_empty(), "removed with open fetches");
            !goes
        });
    }

    /// Follows the building indices of `mapping`, old to new. O(hospitals), sorted again only when
    /// one moved.
    pub(crate) fn remap(&mut self, mapping: &HashMap<usize, usize>) {
        let mut moved = false;
        for row in &mut self.rows {
            if let Some(&new) = mapping.get(&row.building) {
                row.building = new;
                moved = true;
            }
        }
        if moved {
            self.rows.sort_unstable_by_key(|row| row.building);
        }
    }

    /// The city's day close as `day` starts: today's count becomes yesterday's, and an ambulance
    /// still out a day after the last day its patient, ill for `illness_days` at most, can have been
    /// ill has no way home and is taken off the road. The caller then sends ([`Self::send`]).
    /// O(hospitals + open fetches).
    pub fn close_day(
        &mut self,
        day: u32,
        illness_days: u8,
        agents: &mut AgentSystem,
        allocator: &BuildingAllocator,
    ) {
        self.waited_a_day = [0, self.waited_a_day[0]];
        for row in &mut self.rows {
            let lost = |fetch: &PatientFetch| {
                fetch.who.asked_day + u32::from(illness_days) + 1 < day
            };
            if row.fetches.give_up(agents, lost, Patient::end_call) {
                self.changed.mark(allocator.building_handles.handle(row.building));
            }
        }
    }

    /// Makes the marks and the fetches agree after an undo gave the agents `restored` their earlier
    /// state: the fetches are of now, so who holds another bed than its fetch's, or lies in it,
    /// waits no more. O(restored + open fetches).
    pub fn settle_restored(
        &mut self,
        restored: impl Iterator<Item = usize>,
        agents: &mut AgentSystem,
    ) {
        for i in restored {
            agents.set_ambulance_called(i, false);
        }
        for Hospital { building, fetches } in &mut self.rows {
            fetches.open.retain_mut(|fetch| {
                let Some(i) = agents.resolve_agent(fetch.who.agent) else {
                    return true;
                };
                let waits = agents.care_building[i] == *building && !agents.is_in_bed(i);
                agents.set_ambulance_called(i, waits);
                if !waits {
                    fetch.who.agent = AgentHandle::NONE;
                }
                waits || !fetch.vehicle.is_none()
            });
        }
        debug_assert!(self.marks_match(agents));
    }

    /// Whether the residents marked as waiting for an ambulance are exactly those with a fetch, one
    /// each and of the hospital whose bed they hold, and every fetch for nobody has its ambulance
    /// out. O(agents + open fetches), for a load, an undo in debug builds, and tests.
    pub fn marks_match(&self, agents: &AgentSystem) -> bool {
        let mut fetched = Vec::new();
        for (row, fetch) in self.rows.iter().flat_map(|row| row.fetches().iter().map(move |f| (row, f))) {
            match agents.resolve_agent(fetch.who.agent) {
                Some(i) if agents.care_building[i] == row.building => fetched.push(i),
                None if fetch.who.agent.is_none() && !fetch.vehicle.is_none() => {}
                _ => return false,
            }
        }
        fetched.sort_unstable();
        (0..agents.len()).filter(|&i| agents.ambulance_called(i)).eq(fetched)
    }
}

// Whether the building `base` has a published loading bay. O(1).
fn has_bays(base: Handle<Building>, parking: &ParkingSystem) -> bool {
    parking.building_docks(base.to_bits()).next().is_some()
}
