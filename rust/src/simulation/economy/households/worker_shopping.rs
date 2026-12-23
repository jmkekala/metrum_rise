// SPDX-License-Identifier: GPL-3.0-or-later

//! The adult at work who could shop on the way home (`ECON-38`,
//! `docs/economy.md#household-replenishment`): the pick of the worker, and unsaved counts of
//! the restocks it could carry. No dispatch sends a worker yet.

use super::Household;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::agents::tick::agent_shift_end_minutes;
use crate::simulation::economy::agents::{
    ACTIVITY_WORK, AgentSystem, TRANSIT_IN_BUILDING, age_group_can_shop,
};
use crate::simulation::economy::definitions::{
    OperationalClockRuntimeTuning, RuntimeEconomyCatalog,
};
use crate::simulation::parking::ParkingSystem;

/// A worker takes a restock at most this many minutes before its shift ends: the period of a
/// waiting household's dispatch, so each shift end falls in one dispatch.
pub(super) const WORKER_TRIP_MINUTES: u32 = 60;

/// Counts by cause, each split into a shift ending within `WORKER_TRIP_MINUTES` and later: due
/// household phases with no member free at home, waits for the car with its driver on shift, and
/// trips reserved from home while a member is on shift; last, all trips reserved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WorkerTripCounts(pub(crate) [u64; 7]);

/// A due household phase with no member free at home.
pub(super) const WORKER_NO_ONE_HOME: usize = 0;
/// A dispatch that waits for the household car (`ECON-37`).
pub(super) const WORKER_CAR_WAIT: usize = 2;
const WORKER_HOME_TRIP: usize = 4;
const RESERVED_TRIPS: usize = 6;

impl WorkerTripCounts {
    /// Counts one case of `cause` with the worker's shift ending in `left` minutes, if any.
    pub(super) fn count(&mut self, cause: usize, left: Option<u32>) {
        if let Some(left) = left {
            self.0[cause + usize::from(left > WORKER_TRIP_MINUTES)] += 1;
        }
    }

    /// Counts a trip reserved from home, and as one with a member on shift when `left` is some.
    pub(super) fn count_reserved(&mut self, left: Option<u32>) {
        self.count(WORKER_HOME_TRIP, left);
        self.0[RESERVED_TRIPS] += 1;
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
    /// Household `hid`'s first member, in agent order, at work with its shift ending within
    /// `WORKER_TRIP_MINUTES`, and the minutes left: the worker `ECON-38` gives the restock.
    /// Without one, the first whose shift ends later. O(members), pure.
    pub(super) fn first_worker(
        &self,
        agents: &AgentSystem,
        allocator: &BuildingAllocator,
        hid: usize,
        household: &Household,
    ) -> Option<(usize, u32)> {
        let mut later = None;
        for agent in agents.household_members(hid) {
            let Some(left) = self.minutes_left(agents, agent, allocator, hid, household) else {
                continue;
            };
            if left <= WORKER_TRIP_MINUTES {
                return Some((agent, left));
            }
            later = later.or(Some((agent, left)));
        }
        later
    }

    /// Minutes until the shift of household `hid`'s car's driver ends, `None` unless it is at work
    /// as `first_worker` asks. O(members), pure.
    pub(super) fn driver_minutes(
        &self,
        agents: &AgentSystem,
        parking: &ParkingSystem,
        allocator: &BuildingAllocator,
        hid: usize,
        household: &Household,
    ) -> Option<u32> {
        let car = agents
            .household_members(hid)
            .map(|member| agents.parking_trip[member].vehicle)
            .find(|car| !car.is_none())?;
        let driver = agents.resolve_agent(parking.borrowed_by(car)?)?;
        self.minutes_left(agents, driver, allocator, hid, household)
    }

    // Minutes until `agent`'s shift ends when it could shop after it: in its workplace, not its
    // home, at work, old enough and without another trip. O(1).
    fn minutes_left(
        &self,
        agents: &AgentSystem,
        agent: usize,
        allocator: &BuildingAllocator,
        hid: usize,
        household: &Household,
    ) -> Option<u32> {
        let home = household.home_building_id;
        let at_work = agents.household_id[agent] == hid
            && agents.home_building[agent] == home
            && agents.current_building[agent] == agents.work_building[agent]
            && agents.current_building[agent] != home
            && agents.transit[agent] == TRANSIT_IN_BUILDING
            && agents.activity[agent] == ACTIVITY_WORK
            && age_group_can_shop(agents.age_group[agent])
            && agents.target_building[agent] == usize::MAX
            && agents.planned_target_building[agent] == usize::MAX;
        if !at_work {
            return None;
        }
        agent_shift_end_minutes(agents, agent, allocator, self.clock, self.catalog, self.minute)
    }
}
