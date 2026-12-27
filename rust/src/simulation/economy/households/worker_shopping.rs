// SPDX-License-Identifier: GPL-3.0-or-later

//! The adult at work who shops on the way home (`ECON-38`,
//! `docs/economy.md#household-replenishment`): the pick of the worker for a restock that would
//! otherwise wait, its departure slot, and unsaved counts of those trips.

use super::replenishment::{REPLENISHMENT_SHOPPING_RETURNING, REPLENISHMENT_SHOPPING_TO_STORE};
use super::{Household, HouseholdSystem};
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::core::handles::Handle;
use crate::simulation::core::scheduler::{LATEST_PACED_MINUTES, SLOTS_PER_MINUTE};
use super::food_aid::{ChurchService, FIRST_DEPARTURE_MINUTE};
use crate::simulation::economy::agents::tick::{
    agent_out_for_work, agent_shift_end_minutes, agent_shift_end_slot,
};
use crate::simulation::economy::agents::{
    ACTIVITY_WORK, AgentSystem, TRANSIT_IN_BUILDING, age_group_can_shop,
};
use crate::simulation::economy::definitions::{
    OperationalClockRuntimeTuning, RuntimeEconomyCatalog, load_runtime_economy_catalog,
    load_runtime_economy_tuning,
};
use crate::simulation::parking::ParkingSystem;

/// A worker takes a restock at most this many minutes before its shift ends: the period of a
/// waiting household's dispatch, so each shift end falls in one dispatch.
pub(super) const WORKER_TRIP_MINUTES: u32 = 60;

/// Number of [`WorkerTripCounts`] counters.
const WORKER_TRIP_COUNTS: usize = 12;

/// The restocks given to workers since the system was made or loaded, at the `WORKER_*` indices.
/// Diagnostics only: not saved, and nothing in the simulation reads them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WorkerTripCounts(pub(crate) [u64; WORKER_TRIP_COUNTS]);

/// Requests queued for a worker, no member being free at home.
pub(super) const WORKER_QUEUED: usize = 0;
/// Dispatches that found no member free at home and a worker.
pub(super) const WORKER_NO_ONE_HOME: usize = 1;
/// Dispatches whose wait for the household car (`ECON-37`) a worker takes over.
pub(super) const WORKER_CAR_WAIT: usize = 2;
/// Worker dispatches that found no store on the way home: the household waits as without one.
pub(super) const WORKER_NO_STORE: usize = 3;
/// Worker dispatches whose stores sold nothing the household could pay: an ordinary failure.
pub(super) const WORKER_NO_SALE: usize = 4;
/// Trips reserved for a worker.
pub(super) const WORKER_RESERVED: usize = 5;
/// Dispatches that found no member free at home and no worker any more.
pub(super) const WORKER_MISSED: usize = 6;
/// Workers released to the store.
pub(super) const WORKER_LEFT: usize = 7;
/// Of them, before their shift ended.
pub(super) const WORKER_LEFT_EARLY: usize = 8;
/// Worker trips delivered with the household car standing away from home and no one using it.
pub(super) const WORKER_CAR_LEFT: usize = 9;
/// Worker searches that scanned for the quickest stores.
pub(super) const WORKER_SCANS: usize = 10;
/// Stores those scans timed, two trip estimates each.
pub(super) const WORKER_SCAN_STORES: usize = 11;

impl WorkerTripCounts {
    /// Counts one case of `cause`.
    pub(super) fn count(&mut self, cause: usize) {
        self.0[cause] += 1;
    }

    /// Adds another dispatch's counts.
    pub(super) fn merge(&mut self, other: Self) {
        for (total, count) in self.0.iter_mut().zip(other.0) {
            *total += count;
        }
    }
}

/// What members' shifts are read from at `minute` of the day.
#[derive(Clone, Copy)]
pub(super) struct WorkerShift<'a> {
    pub(super) clock: &'a OperationalClockRuntimeTuning,
    pub(super) catalog: &'a RuntimeEconomyCatalog,
    pub(super) minute: u16,
}

impl WorkerShift<'_> {
    /// The worker who takes household `hid`'s restock: its first member, in agent order, free
    /// to shop after work with its shift ending within `WORKER_TRIP_MINUTES`. O(members), pure.
    pub(super) fn first_worker(
        &self,
        agents: &AgentSystem,
        allocator: &BuildingAllocator,
        hid: usize,
        household: &Household,
    ) -> Option<usize> {
        agents.household_members(hid).find(|&agent| {
            free_worker(agents, agent, hid, household)
                && agent_shift_end_minutes(
                    agents, agent, allocator, self.clock, self.catalog, self.minute,
                )
                .is_some_and(|left| left <= WORKER_TRIP_MINUTES)
        })
    }

    /// Whether member `agent`, asking for food aid at minute `asks` of the day, is served at
    /// `church`, `trip` minutes away (`ECON-62`), however late its paced departure falls: before
    /// it closes (`ChurchService::served_at`), and from the ask to the hand-out neither at work
    /// nor on the way. That is read at both ends and half way: they lie less than ten hours
    /// apart and a shift lasts longer than half of it. O(1), pure.
    pub(super) fn reaches_food_aid(
        &self,
        agents: &AgentSystem,
        allocator: &BuildingAllocator,
        agent: usize,
        asks: u16,
        trip: u32,
        church: &ChurchService,
    ) -> bool {
        let arrives = u32::from(asks) + LATEST_PACED_MINUTES + trip;
        asks >= FIRST_DEPARTURE_MINUTE
            && church.served_at(arrives).is_some_and(|served| {
                let served = served as u16;
                ![asks, (asks + served) / 2, served].into_iter().any(|minute| {
                    agent_out_for_work(agents, agent, allocator, self.clock, self.catalog, minute)
                })
            })
    }
}

/// Whether member `agent` of household `hid` could shop after work: in its workplace, not its
/// home, at work, old enough and without another trip. O(1).
pub(super) fn free_worker(
    agents: &AgentSystem,
    agent: usize,
    hid: usize,
    household: &Household,
) -> bool {
    let home = household.home_building_id;
    agent < agents.len()
        && agents.household_id[agent] == hid
        && agents.home_building[agent] == home
        && agents.current_building[agent] == agents.work_building[agent]
        && agents.current_building[agent] != home
        && agents.transit[agent] == TRANSIT_IN_BUILDING
        && agents.activity[agent] == ACTIVITY_WORK
        && age_group_can_shop(agents.age_group[agent])
        && agents.target_building[agent] == usize::MAX
        && agents.planned_target_building[agent] == usize::MAX
}

impl HouseholdSystem {
    /// The slot at which `household`'s shopper, just reserved at `slot`, leaves its workplace:
    /// its shift end as the scheduler would send it home. `None` for a shopper at home, whose
    /// departure is paced. O(1).
    pub(crate) fn worker_departure_slot(
        &self,
        slot: u64,
        household: Handle<Household>,
        agents: &AgentSystem,
        allocator: &BuildingAllocator,
    ) -> Option<u64> {
        let household = &self.households[self.handles.resolve(household)?];
        let agent = agents
            .resolve_agent(household.shopping_agent)
            .filter(|&agent| agents.held_at_work(agent))?;
        shift_end_slot(agents, agent, allocator, slot)
    }

    /// Where household `hid`'s shopper set out or will set out from: `Some(true)` for its
    /// workplace, `Some(false)` for home; `None` without a shopper, and for one on its way that
    /// is not known to have left work: a home trip, or any trip under way when the save was
    /// loaded. O(trips under way from work).
    pub(crate) fn shops_from_work(&self, hid: usize, agents: &AgentSystem) -> Option<bool> {
        let household = &self.households[hid];
        let agent = agents.resolve_agent(household.shopping_agent)?;
        if agents.held_at_work(agent) || self.worker_trips.contains(&self.handles.handle(hid)) {
            return Some(true);
        }
        agents.departure_held(agent).then_some(false)
    }

    /// Counts worker `agent` of household `hid` leaving for the store at `slot`. O(1).
    pub(super) fn note_worker_left(
        &mut self,
        slot: u64,
        hid: usize,
        agent: usize,
        agents: &AgentSystem,
        allocator: &BuildingAllocator,
    ) {
        self.worker_trip_work.count(WORKER_LEFT);
        // Read a minute back, when a worker on time is still on shift. A job that ended or
        // changed meanwhile has no shift end here.
        let before = slot.saturating_sub(SLOTS_PER_MINUTE);
        if agents.current_building[agent] == agents.work_building[agent]
            && shift_end_slot(agents, agent, allocator, before).is_some_and(|end| end > slot)
        {
            self.worker_trip_work.count(WORKER_LEFT_EARLY);
        }
        self.worker_trips.push(self.handles.handle(hid));
    }

    /// Ends household `hid`'s count as a worker trip at its delivery, and counts the household
    /// car when it stands in no bay of the home and no one uses it. O(worker trips under way).
    pub(super) fn note_worker_home(
        &mut self,
        hid: usize,
        agents: &AgentSystem,
        allocator: &BuildingAllocator,
        parking: Option<&ParkingSystem>,
    ) {
        let handle = self.handles.handle(hid);
        let Some(at) = self.worker_trips.iter().position(|&trip| trip == handle) else {
            return;
        };
        self.worker_trips.swap_remove(at);
        let household = &self.households[hid];
        let (Some(parking), Some(agent)) =
            (parking, agents.resolve_agent(household.shopping_agent))
        else {
            return;
        };
        let car = agents.parking_trip[agent].vehicle;
        let idle = parking
            .borrowed_by(car)
            .is_none_or(|borrower| borrower == household.shopping_agent);
        let home = allocator.building_handles.handle(household.home_building_id).to_bits();
        if idle
            && parking
                .vehicle_place(car)
                .is_some_and(|place| parking.walk_to_car_seconds(home, place).is_none())
        {
            self.worker_trip_work.count(WORKER_CAR_LEFT);
        }
    }

    /// Drops the worker trips that ended without a delivery, once an hour. O(their number).
    pub(super) fn close_worker_trips(&mut self) {
        let (handles, households) = (&self.handles, &self.households);
        self.worker_trips.retain(|&trip| {
            handles.resolve(trip).is_some_and(|hid| {
                matches!(
                    households[hid].replenishment_state,
                    REPLENISHMENT_SHOPPING_TO_STORE | REPLENISHMENT_SHOPPING_RETURNING
                )
            })
        });
    }
}

// `agent_shift_end_slot` with the built-in clock and catalog.
fn shift_end_slot(
    agents: &AgentSystem,
    agent: usize,
    allocator: &BuildingAllocator,
    slot: u64,
) -> Option<u64> {
    let catalog = load_runtime_economy_catalog()
        .unwrap_or_else(|err| panic!("could not load built-in runtime economy catalog: {err}"));
    let tuning = load_runtime_economy_tuning()
        .unwrap_or_else(|err| panic!("could not load built-in economy runtime tuning: {err}"));
    agent_shift_end_slot(agents, agent, allocator, &tuning.operational_clock, &catalog, slot)
}
