// SPDX-License-Identifier: GPL-3.0-or-later

//! Household membership counts and shopping car access, recounted from each household's
//! member list at its hourly phase (`SIM-02-I`).

use super::data::HouseholdSystem;
use super::employment::active_work_profile;
use super::metrics::stock_days;
use super::replenishment::clear_replenishment_request;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::agents::{
    AGE_ADULT, AGE_CHILD, AGE_ELDER, AgentSystem, age_group_can_shop, age_group_can_work,
};
use crate::simulation::economy::definitions::{EducationTier, RuntimeEconomyCatalog};

impl HouseholdSystem {
    pub(super) fn debug_validate_agent_household_refs(&self, _agents: &AgentSystem) {
        #[cfg(debug_assertions)]
        {
            use rayon::prelude::*;
            let agents = _agents;
            let household_count = self.households.len();
            let households = &self.households;
            let pending_household_size = &agents.agents.pending_household_size;
            let home_building = &agents.agents.home_building;
            crate::thread_pools::install(|| {
                agents
                    .agents
                    .household_id
                    .par_iter()
                    .enumerate()
                    .for_each(|(i, &household_id)| {
                        if pending_household_size[i] > 0 || household_id == usize::MAX {
                            return;
                        }
                        assert!(
                            household_id < household_count,
                            "agent {i} references missing household {household_id}"
                        );
                        let home = home_building[i];
                        assert_eq!(
                            households[household_id].home_building_id, home,
                            "agent {i} household/home mismatch"
                        );
                    })
            });
        }
    }

    /// Recounts household `household_id` from its member list at its hourly phase
    /// (`SIM-02-I`): member, child, adult and elder counts, car access for shopping, the stock
    /// horizon and the cleared request of an empty household, and the employed adults and
    /// expected gross daily wages of its assignments. Members are visited in ascending agent
    /// index, so the wage sum does not depend on how the member list was built. O(members).
    pub fn recount_household(
        &mut self,
        household_id: usize,
        agents: &AgentSystem,
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
    ) {
        let (mut members, mut children, mut adults, mut elders) = (0_u32, 0_u32, 0_u32, 0_u32);
        let mut shopping_has_car = false;
        let mut employed = 0_u16;
        let mut unemployed_schooled = [0_u16; 2];
        let mut wages = 0.0_f64;
        for member in agents.household_members(household_id) {
            let age_group = agents.age_group[member];
            members += 1;
            shopping_has_car |= agents.has_car[member] && age_group_can_shop(age_group);
            match age_group {
                AGE_CHILD => children += 1,
                AGE_ADULT => adults += 1,
                AGE_ELDER => elders += 1,
                _ => {}
            }
            if !age_group_can_work(age_group) {
                continue;
            }
            let work = agents.work_building[member];
            // Transfers count an assignment until employment actually ends,
            // even if the employer has stopped operating or paying wages.
            if work != usize::MAX {
                employed = employed.saturating_add(1);
            } else if let Some(schooled) = usize::from(agents.education[member]).checked_sub(1) {
                unemployed_schooled[schooled] += 1;
            }
            wages += expected_wage(member, agents, allocator, catalog).unwrap_or(0.0);
        }
        let count = |value: u32| value.min(u32::from(u16::MAX)) as u16;
        let household = &mut self.households[household_id];
        household.member_count = count(members);
        household.child_count = count(children);
        household.adult_count = count(adults);
        household.elder_count = count(elders);
        household.shopping_has_car = shopping_has_car;
        household.stock_days = stock_days(
            household.stock,
            household.member_count,
            household.consumption_rate,
        );
        if household.member_count == 0 {
            self.aid_lines.leave(self.handles.handle(household_id), &mut household.food_aid);
            clear_replenishment_request(household);
        }
        household.employed_adults = employed;
        household.unemployed_schooled = unemployed_schooled;
        household.gross_daily_wages = wages as f32;
    }

    /// Counts every household's schooled adults without a job from its members, which the save
    /// keeps with the agents only (`ECON-35`). Load only: O(agents).
    pub(crate) fn count_unemployed_schooled(&mut self, agents: &AgentSystem) {
        for household in &mut self.households {
            household.unemployed_schooled = [0; 2];
        }
        for (agent, &household) in agents.household_id.iter().enumerate() {
            if age_group_can_work(agents.age_group[agent])
                && agents.work_building[agent] == usize::MAX
                && let Some(household) = self.households.get_mut(household)
                && let Some(schooled) = usize::from(agents.education[agent]).checked_sub(1)
            {
                household.unemployed_schooled[schooled] += 1;
            }
        }
    }

    /// Counts the adults with a job and the schooled ones without of each of `household_ids` from
    /// its members, whose rows an undo has put back (`ECON-79`). O(members).
    pub fn recount_jobs(&mut self, household_ids: &[usize], agents: &AgentSystem) {
        for &household_id in household_ids {
            let Some(household) = self.households.get_mut(household_id) else {
                continue;
            };
            household.employed_adults = 0;
            household.unemployed_schooled = [0; 2];
            for member in agents.household_members(household_id) {
                if !age_group_can_work(agents.age_group[member]) {
                    continue;
                }
                if agents.work_building[member] != usize::MAX {
                    household.employed_adults = household.employed_adults.saturating_add(1);
                } else if let Some(schooled) =
                    usize::from(agents.education[member]).checked_sub(1)
                {
                    household.unemployed_schooled[schooled] += 1;
                }
            }
        }
    }

    /// Every household's phase recount at once, in household order.
    #[cfg(any(test, feature = "test-support"))]
    pub fn recount_every_household(
        &mut self,
        agents: &AgentSystem,
        allocator: &BuildingAllocator,
    ) {
        let catalog = crate::simulation::economy::definitions::load_runtime_economy_catalog()
            .unwrap_or_else(|err| panic!("could not load built-in runtime economy catalog: {err}"));
        for household_id in 0..self.households.len() {
            self.recount_household(household_id, agents, allocator, &catalog);
        }
    }
}

// The gross daily wage agent `member` of working age may expect: its job's level's, at an employer that
// operates and paid it last. O(1).
pub(super) fn expected_wage(
    member: usize,
    agents: &AgentSystem,
    allocator: &BuildingAllocator,
    catalog: &RuntimeEconomyCatalog,
) -> Option<f64> {
    let building = allocator.buildings.get(agents.work_building[member])?;
    let profile = active_work_profile(catalog, building)?;
    (agents.consecutive_unpaid_days[member] == 0)
        .then(|| {
            f64::from(profile.daily_wage(EducationTier::from_u8(agents.job_level[member])))
        })
}

/// Asserts that every building's `worker_count`, its workers in each job level and its ill
/// workers equal its assigned working-age agents, none in a job above its schooling, and a
/// hospital's patients the ill who hold its beds, those with an open fetch the ones who wait for an
/// ambulance (`CIV-04`). The hiring, release and removal mutators maintain the counts; nothing
/// recounts them (`SIM-02-I`).
#[cfg(any(test, feature = "test-support"))]
pub fn assert_worker_counts_match_assignments(
    agents: &AgentSystem,
    allocator: &BuildingAllocator,
    households: &HouseholdSystem,
) {
    for (index, household) in households.households.iter().enumerate() {
        let mut unemployed = [0_u32; 3];
        for member in agents.household_members(index) {
            if age_group_can_work(agents.age_group[member])
                && agents.work_building[member] == usize::MAX
            {
                unemployed[usize::from(agents.education[member])] += 1;
            }
        }
        assert_eq!(household.unemployed_by_tier(), unemployed, "household {index} without a job");
    }
    let mut counts = vec![0_u32; allocator.buildings.len()];
    let mut by_level = vec![[0_u32; 3]; allocator.buildings.len()];
    let mut ill = vec![0_u32; allocator.buildings.len()];
    let mut patients = ill.clone();
    for (i, (&work, &age_group)) in agents.work_building.iter().zip(&agents.age_group).enumerate() {
        let level = agents.job_level[i];
        if let Some(patients) = patients.get_mut(agents.care_building[i]) {
            *patients += 1;
            assert!(agents.ill[i] > 0, "agent {i} is well and has a bed");
        }
        if age_group_can_work(age_group) && work < counts.len() {
            counts[work] += 1;
            by_level[work][usize::from(level)] += 1;
            ill[work] += u32::from(agents.ill[i] > 0);
            assert!(level <= agents.education[i], "agent {i} works above its schooling");
        } else {
            assert_eq!(level, 0, "agent {i} has a job level and no job");
        }
    }
    for (index, (building, count)) in allocator.buildings.iter().zip(counts).enumerate() {
        assert_eq!(
            building.worker_count, count,
            "building {index} worker count"
        );
        assert_eq!(
            building.workers_by_level(),
            by_level[index],
            "building {index} workers by level"
        );
        assert_eq!(building.ill_workers, ill[index], "building {index} ill workers");
        assert_eq!(building.patients, patients[index], "building {index} patients");
    }
    assert!(households.hospitals.marks_match(agents), "who waits for an ambulance and who is fetched");
}
