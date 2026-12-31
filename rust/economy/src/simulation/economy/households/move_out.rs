// SPDX-License-Identifier: GPL-3.0-or-later

//! A grown child leaves its parents' home (`ECON-69`, `docs/economy.md#ages-econ-69`): a
//! household keeps two adults, and the youngest beyond them asks at its daily phase to move out
//! once it has a job. The housing requests' spare quota serves it: with a basic home its share
//! of the money and supplies affords, it becomes a household of its own there; without, it stays
//! and its next daily phase asks again.

use super::home_level::HomeLevelTerms;
use super::membership::expected_wage;
use super::metrics::{household_is_housed, household_reserve_days};
use super::service_visits::active_household_replenishment_carrier;
use super::HouseholdSystem;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::agents::{
    ACTIVITY_SHOPPING, AGE_ADULT, AgentHandle, AgentSystem, HouseholdAgeComposition, NO_BIRTH_DAY,
};
use crate::simulation::economy::definitions::{
    RuntimeEconomyCatalog, RuntimeEconomyTuning, load_runtime_economy_catalog,
    load_runtime_economy_tuning,
};
use crate::simulation::economy::fiscal::CityFiscalPolicy;
use crate::simulation::parking::{ParkingSystem, ParkingTripPhase};

// Adults a household keeps.
const KEPT_ADULTS: u16 = 2;

// What came of one request to move out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MoveOut {
    Moved,
    // No longer the youngest adult beyond two of its household.
    Lapsed,
    NoJob,
    Busy,
    NoHome,
    Unaffordable,
}

// An equal share of `amount` for one of `members`, and the rest. With two members or more the
// two add up to `amount` exactly: the rest is at least half of it, so the difference is exact.
fn split_share(amount: f32, members: u16) -> (f32, f32) {
    let rest = amount - amount / f32::from(members);
    (amount - rest, rest)
}

impl HouseholdSystem {
    // The member who moves out next from household `household_id`: the youngest of its adults
    // when it has more than two, ties to the lower handle. An adult without a birth day never
    // is. O(1) for up to two adults, else O(members).
    fn youngest_adult_beyond_two(
        &self,
        household_id: usize,
        agents: &AgentSystem,
    ) -> Option<usize> {
        if self.households.get(household_id)?.adult_count <= KEPT_ADULTS {
            return None;
        }
        agents
            .household_members(household_id)
            .filter(|&member| {
                agents.age_group[member] == AGE_ADULT && agents.birth_day[member] != NO_BIRTH_DAY
            })
            .max_by_key(|&member| {
                let handle = agents.handles.handle(member).to_bits();
                (agents.birth_day[member], std::cmp::Reverse(handle))
            })
    }

    /// Resident `agent_idx`'s daily request to move out, after its age and children: queued when
    /// it is the youngest adult beyond two of its household and has a job. The queue empties
    /// within slots, so none waits in it twice. O(1), O(members) in a household of more than two
    /// adults; no allocation but the queue's growth.
    pub fn request_move_out(&mut self, agent_idx: usize, agents: &AgentSystem) {
        if agents.age_group[agent_idx] != AGE_ADULT
            || self.youngest_adult_beyond_two(agents.household_id[agent_idx], agents)
                != Some(agent_idx)
        {
            return;
        }
        self.move_outs_day.asked += 1;
        if agents.work_building[agent_idx] == usize::MAX {
            self.move_outs_day.no_job += 1;
            return;
        }
        self.move_outs.push_back(agents.handles.handle(agent_idx));
    }

    /// Serves up to `quota` requests to move out, oldest first: what the slot's housing requests
    /// left of theirs, so no household waiting for a home is held up. Each is tested again; one
    /// refused stays at home and asks at its next daily phase. `cursor` is the hour's applicant
    /// seed, from which the vacancy walk of an arriving family starts too. Returns the requests
    /// taken. O(1) with nothing queued, else O(members + sizes × log V) each, after a stale
    /// vacancy index's rebuild.
    pub fn serve_move_outs(
        &mut self,
        quota: usize,
        cursor: usize,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        parking: &ParkingSystem,
        fiscal: &CityFiscalPolicy,
    ) -> usize {
        let due = quota.min(self.move_outs.len());
        if due == 0 {
            return 0;
        }
        let catalog = load_runtime_economy_catalog()
            .unwrap_or_else(|err| panic!("could not load built-in runtime economy catalog: {err}"));
        let tuning = load_runtime_economy_tuning()
            .unwrap_or_else(|err| panic!("could not load built-in economy runtime tuning: {err}"));
        let terms = HomeLevelTerms::new(&catalog, &tuning, fiscal);
        if allocator.dirty_index {
            allocator.rebuild_zone_index();
        }
        agents.handles.register_appended(agents.len());
        agents.register_appended_household_members();
        for _ in 0..due {
            let Some(handle) = self.move_outs.pop_front() else {
                break;
            };
            let outcome = match agents.resolve_agent(handle) {
                Some(agent_idx) => self.move_out(
                    agent_idx, handle, cursor, &catalog, &tuning, &terms, agents, allocator,
                    parking,
                ),
                None => MoveOut::Lapsed,
            };
            let day = &mut self.move_outs_day;
            *match outcome {
                MoveOut::Moved => &mut day.moved,
                MoveOut::Lapsed => &mut day.lapsed,
                MoveOut::NoJob => &mut day.no_job,
                MoveOut::Busy => &mut day.busy,
                MoveOut::NoHome => &mut day.no_home,
                MoveOut::Unaffordable => &mut day.unaffordable,
            } += 1;
        }
        due
    }

    // Tests resident `agent_idx`'s request and, when it passes, gives it a household of its own
    // in the claimed home, with its share of its old one's money and supplies.
    // O(members + sizes × log V).
    #[allow(clippy::too_many_arguments)]
    fn move_out(
        &mut self,
        agent_idx: usize,
        handle: AgentHandle,
        cursor: usize,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
        terms: &HomeLevelTerms<'_>,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        parking: &ParkingSystem,
    ) -> MoveOut {
        let old = agents.household_id[agent_idx];
        if self.youngest_adult_beyond_two(old, agents) != Some(agent_idx) {
            return MoveOut::Lapsed;
        }
        if agents.work_building[agent_idx] == usize::MAX {
            return MoveOut::NoJob;
        }
        if !household_is_housed(&self.households[old], allocator)
            || self.has_errand(agent_idx, handle, agents, parking)
        {
            return MoveOut::Busy;
        }
        // The first vacancy an arriving family would be offered: a basic home (`ECON-52`).
        let Some((_, home)) = allocator.arrival_vacancy(cursor) else {
            return MoveOut::NoHome;
        };
        let members = self.households[old].member_count;
        let (budget, budget_left) = split_share(self.households[old].budget, members);
        let (stock, stock_left) = split_share(self.households[old].stock, members);
        let alone = HouseholdAgeComposition {
            adult_count: 1,
            ..Default::default()
        };
        let mut household = self.new_household(catalog, home, 1, alone, budget, stock);
        household.employed_adults = 1;
        household.gross_daily_wages =
            expected_wage(agent_idx, agents, allocator, catalog).unwrap_or(0.0) as f32;
        let reserve_days = household_reserve_days(catalog, tuning, &household);
        if !terms.qualifies(&household, reserve_days, allocator.buildings[home].level) {
            return MoveOut::Unaffordable;
        }

        allocator.claim_vacancy(home);
        let new = self.found_household(household);
        let parents = &mut self.households[old];
        let old_home = parents.home_building_id;
        parents.budget = budget_left;
        parents.stock = stock_left;
        // The share is no flow of the old household's ledger window, and a wage already paid in
        // it counts for the new household: neither draws a benefit for a paid adult.
        self.daily_ledgers[old].budget_before -= budget;
        if agents.consecutive_unpaid_days[agent_idx] == 0 && self.daily_ledgers[old].paid_workers > 0
        {
            self.daily_ledgers[old].paid_workers -= 1;
            self.daily_ledgers[new].paid_workers = 1;
        }
        agents.assign_household_id(agent_idx, new);
        // The parents' car stays with them; the new household gets its own, or none, at its
        // parking publication, as every new household does.
        agents.agents.parking_trip[agent_idx].vehicle = Default::default();
        agents.agents.has_car[agent_idx] = false;
        agents.give_up_unreached_bed(agent_idx, allocator);
        agents.relocate_household_member_home(agent_idx, old_home, home, true);
        self.recount_household(old, agents, allocator, catalog);
        self.recount_household(new, agents, allocator, catalog);
        let parents = &self.households[old];
        debug_assert!(
            parents.adult_count + parents.elder_count > 0,
            "a move left household {old} with children only"
        );
        MoveOut::Moved
    }

    // Whether resident `agent_idx` is on something for its household that a move would cut
    // short: shopping or visiting, or held for it, or out with the household car. O(1).
    fn has_errand(
        &self,
        agent_idx: usize,
        handle: AgentHandle,
        agents: &AgentSystem,
        parking: &ParkingSystem,
    ) -> bool {
        let trip = &agents.parking_trip[agent_idx];
        agents.activity[agent_idx] == ACTIVITY_SHOPPING
            || agents.departure_held(agent_idx)
            || active_household_replenishment_carrier(agent_idx, agents, &self.households)
            || trip.phase != ParkingTripPhase::None
            || parking.borrowed_by(trip.vehicle) == Some(handle)
    }
}
