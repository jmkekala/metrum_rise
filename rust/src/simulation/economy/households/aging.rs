// SPDX-License-Identifier: GPL-3.0-or-later

//! Residents' lives (`ECON-69`, `docs/economy.md#ages-econ-69`): a child comes of age, an adult
//! retires and an elder dies by its age, one game day being one year. Each is decided at the
//! resident's own daily phase, after its wage; the dead leave from a queue in the removal
//! window. A resident without a birth day never ages.

use super::HouseholdSystem;
use super::employment::release_worker;
use super::service_visits::active_household_replenishment_carrier;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::agents::ages::{ADULT_AGE, ELDER_AGE, NO_BIRTH_DAY, death_age};
use crate::simulation::economy::agents::{
    ACTIVITY_HOME, ACTIVITY_SHOPPING, AGE_ADULT, AGE_CHILD, AGE_ELDER, AgentHandle, AgentSystem,
    NO_MEMBER, TRANSIT_IN_BUILDING,
};
use crate::simulation::economy::definitions::{
    RuntimeEconomyCatalog, load_runtime_economy_catalog,
};
use crate::simulation::parking::ParkingSystem;

impl HouseholdSystem {
    /// Applies resident `agent_idx`'s age on `day` at its daily phase: a child of 18 becomes an
    /// adult; an adult of 65 loses its job, then becomes an elder; a resident at its death age
    /// queues its death, once, after its household's children of 18 came of age, whose own
    /// phases may be later in the day. Returns whether a child came of age, whose access to the
    /// household car the caller republishes. O(1), O(members) on a change; no allocation but the
    /// queue's growth.
    pub(crate) fn age_resident(
        &mut self,
        agent_idx: usize,
        day: u32,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
    ) -> bool {
        let birth_day = agents.birth_day[agent_idx];
        let household_id = agents.household_id[agent_idx];
        if birth_day == NO_BIRTH_DAY || household_id >= self.households.len() {
            return false;
        }
        let age = day as i32 - birth_day;
        match agents.age_group[agent_idx] {
            AGE_CHILD if age >= ADULT_AGE => {
                agents.agents.age_group[agent_idx] = AGE_ADULT;
                self.day_totals.came_of_age += 1;
                self.recount_household(household_id, agents, allocator, catalog);
                true
            }
            AGE_ADULT if age >= ELDER_AGE => {
                // The job goes first: the workplace's count and the household's employed adults
                // both follow a worker of working age only.
                let work = agents.work_building[agent_idx];
                if work < allocator.buildings.len() {
                    release_worker(&mut self.households, agents, allocator, agent_idx, work);
                }
                agents.agents.age_group[agent_idx] = AGE_ELDER;
                self.day_totals.retired += 1;
                self.recount_household(household_id, agents, allocator, catalog);
                false
            }
            AGE_ELDER if age == death_age(agents.schedule_seed[agent_idx]) => {
                self.deaths.push_back(agents.agent_handle(agent_idx));
                self.bring_children_of_age(household_id, day, agents, allocator, catalog)
            }
            _ => false,
        }
    }

    // Makes adults of household `household_id`'s children who are 18 on `day`; whether any was.
    // O(members).
    fn bring_children_of_age(
        &mut self,
        household_id: usize,
        day: u32,
        agents: &mut AgentSystem,
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
    ) -> bool {
        let mut came_of_age = 0;
        let mut member = agents.first_household_member(household_id);
        while member != NO_MEMBER {
            let birth_day = agents.birth_day[member];
            if agents.age_group[member] == AGE_CHILD
                && birth_day != NO_BIRTH_DAY
                && day as i32 - birth_day >= ADULT_AGE
            {
                agents.agents.age_group[member] = AGE_ADULT;
                came_of_age += 1;
            }
            member = agents.next_household_member(member);
        }
        if came_of_age > 0 {
            self.day_totals.came_of_age += came_of_age;
            self.recount_household(household_id, agents, allocator, catalog);
        }
        came_of_age > 0
    }

    /// One slot of the `deaths` queue: takes up to `quota` of the residents at the end of their
    /// lives, oldest first, and removes each who may die now ([`Self::may_die_now`]); another
    /// goes back to the tail. A last member's household leaves the city with its money, as a
    /// departing one does. The caller serves only in the hour's removal window. Returns how many
    /// died. O(1) with nothing queued, else O(quota × members), plus a household removal's
    /// parallel remaps per last member.
    pub(crate) fn serve_deaths(
        &mut self,
        quota: usize,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        parking: &ParkingSystem,
    ) -> u32 {
        let due = quota.min(self.deaths.len());
        if due == 0 {
            return 0;
        }
        let catalog = load_runtime_economy_catalog()
            .unwrap_or_else(|err| panic!("could not load built-in runtime economy catalog: {err}"));
        agents.register_appended_household_members();
        let mut died = 0;
        // A request put back goes behind the `due` ones, so none is taken twice.
        for _ in 0..due {
            let Some(handle) = self.deaths.pop_front() else {
                break;
            };
            // One whose household left the city meanwhile resolves to nobody.
            let Some(agent_idx) = agents.resolve_agent(handle) else {
                continue;
            };
            if !self.may_die_now(agent_idx, handle, agents, parking) {
                self.deaths.push_back(handle);
                continue;
            }
            let household_id = agents.household_id[agent_idx];
            agents.remove_dead_resident(agent_idx, allocator);
            died += 1;
            if agents.first_household_member(household_id) == NO_MEMBER {
                self.remove_households(&mut vec![household_id], agents, allocator);
                continue;
            }
            self.recount_household(household_id, agents, allocator, &catalog);
            let household = &self.households[household_id];
            debug_assert!(
                household.adult_count + household.elder_count > 0,
                "a death left household {household_id} with children only"
            );
        }
        self.day_totals.died += died;
        self.death_stats.record_slot(due, self.deaths.len());
        died
    }

    // Whether resident `agent_idx` is in nothing that its death would cut short: at home without
    // a trip, or, with no home to stand in, in no trip; and in neither case shopping for its
    // household or out with its car. O(1).
    fn may_die_now(
        &self,
        agent_idx: usize,
        handle: AgentHandle,
        agents: &AgentSystem,
        parking: &ParkingSystem,
    ) -> bool {
        let home = agents.home_building[agent_idx];
        let free = agents.target_building[agent_idx] == usize::MAX
            && agents.planned_target_building[agent_idx] == usize::MAX
            && !agents.departure_held(agent_idx)
            && !active_household_replenishment_carrier(agent_idx, agents, &self.households);
        let at_home = agents.transit[agent_idx] == TRANSIT_IN_BUILDING
            && agents.activity[agent_idx] == ACTIVITY_HOME
            && agents.current_building[agent_idx] == home;
        let unhoused = home == usize::MAX && agents.activity[agent_idx] != ACTIVITY_SHOPPING;
        let borrows =
            parking.borrowed_by(agents.parking_trip[agent_idx].vehicle) == Some(handle);
        debug_assert!(
            !(free && at_home && home != usize::MAX && borrows),
            "resident {agent_idx} is idle at home and still has the car"
        );
        free && (at_home || unhoused) && !borrows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::economy::agents::household_age_composition;

    // `ECON-69`, the applicant bound: families as the border draws them live to their ends with
    // the oldest member's phase first in each day and each death served at once, the worst order
    // for the children, and no child is ever left alone, also when an adult dies on the day its
    // youngest child turns 18.
    #[test]
    fn no_child_outlives_its_household_even_when_a_parent_dies_on_its_eighteenth_birthday() {
        let catalog = load_runtime_economy_catalog().unwrap();
        let mut allocator = BuildingAllocator::new();
        let mut agents = AgentSystem::new();
        let mut households = HouseholdSystem::new();
        let parking = ParkingSystem::default();
        const FAMILIES: u64 = 3_000;
        for seed in 0..FAMILIES {
            let size = 1 + (seed % 6) as u16;
            let composition = household_age_composition(1, seed as usize, size);
            let carrier =
                agents.spawn_household_arrival_carrier(usize::MAX, size, composition, 0, 0.0, 0.0);
            households.unhouse_arrival_carrier(carrier, &mut agents, &allocator, 0);
        }
        let residents = agents.len() as u32;
        // Nobody has a home: each resident stands in no building, idle.
        for i in 0..agents.len() {
            agents.transit[i] = TRANSIT_IN_BUILDING;
            agents.current_building[i] = usize::MAX;
            agents.next_replan_time[i] = 0.0;
        }
        let mut by_age: Vec<_> = (0..agents.len())
            .map(|i| (agents.birth_day[i], agents.agent_handle(i)))
            .collect();
        by_age.sort_unstable_by_key(|&(birth_day, handle)| (birth_day, handle.to_bits()));
        let mut on_the_birthday = 0;
        for day in 1..=90 {
            for &(_, handle) in &by_age {
                let Some(i) = agents.resolve_agent(handle) else {
                    continue;
                };
                let household = agents.household_id[i];
                let was_child = agents.age_group[i] == AGE_CHILD;
                let grown =
                    households.age_resident(i, day, &mut agents, &mut allocator, &catalog);
                on_the_birthday += u32::from(grown && !was_child);
                households.serve_deaths(2, &mut agents, &mut allocator, &parking);
                assert!(households.deaths.is_empty(), "an idle resident dies at once");
                let mut members = agents.household_members(household).peekable();
                assert!(
                    members.peek().is_none()
                        || members.any(|member| agents.age_group[member] != AGE_CHILD),
                    "day {day}: household {household} is children only"
                );
            }
        }
        assert!(on_the_birthday > 0, "a parent died on its child's eighteenth birthday");
        assert_eq!((agents.len(), households.households.len()), (0, 0), "all lives ended");
        assert_eq!(households.day_totals.died, residents);
    }

    // Without a birth day nobody ages, whatever the day.
    #[test]
    fn a_resident_without_a_birth_day_never_ages() {
        let catalog = load_runtime_economy_catalog().unwrap();
        let mut allocator = BuildingAllocator::new();
        let mut agents = AgentSystem::new();
        let mut households = HouseholdSystem::new();
        let composition = household_age_composition(0, 0, 3);
        let carrier =
            agents.spawn_household_arrival_carrier(usize::MAX, 3, composition, 0, 0.0, 0.0);
        households.unhouse_arrival_carrier(carrier, &mut agents, &allocator, 0);
        agents.birth_day.fill(NO_BIRTH_DAY);
        let groups = agents.age_group.clone();
        for day in [0, 65, 90, 100_000] {
            for i in 0..agents.len() {
                assert!(!households.age_resident(i, day, &mut agents, &mut allocator, &catalog));
            }
        }
        assert_eq!(agents.age_group, groups);
        assert!(households.deaths.is_empty());
    }
}
