// SPDX-License-Identifier: GPL-3.0-or-later

//! What the player reads about residents' ages (`ECON-69`, `docs/economy.md#ages-econ-69`): the
//! city's age groups and mean age, and one household's ages, with the counts of the education page
//! (`ECON-78`) taken in the same pass. Reads only, for an open window.

use rayon::prelude::*;

use super::HouseholdSystem;
use super::metrics::household_is_housed;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::agents::ages::{ADULT_AGE, SCHOOL_AGE, age_on};
use crate::simulation::economy::agents::{AGE_ADULT, AGE_CHILD, AGE_ELDER, AgentSystem};
use crate::simulation::economy::definitions::{EducationTier, TierCounts};

/// The housed residents of the city by age group, with the sum their mean age is read from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PopulationOverview {
    /// Residents under 18, and students (`ECON-78`).
    pub(crate) children: u32,
    /// Residents of working age.
    pub(crate) adults: u32,
    /// Residents from 65 on.
    pub(crate) elders: u32,
    /// Children of the ages a school takes, 7 to 17 (`ECON-78`).
    pub(crate) school_age: u32,
    /// [`Self::adults`] by schooling, lowest first.
    pub(crate) adults_by_schooling: TierCounts,
    /// Housed households.
    pub(crate) households: u32,
    /// Those of [`Self::households`] on food aid (`ECON-62`, `Household::is_on_food_aid`).
    pub(crate) on_food_aid: u32,
    // Sum of the ages of the `aged` residents, those with a birth day.
    age_sum: i64,
    aged: u32,
}

impl PopulationOverview {
    /// Mean age in years; 0 in a city without residents.
    pub(crate) fn mean_age(&self) -> f64 {
        self.age_sum as f64 / f64::from(self.aged.max(1))
    }

    fn with(mut self, age_group: u8, age: Option<i32>, education: u8) -> Self {
        match age_group {
            AGE_CHILD => {
                self.children += 1;
                let school_age = age.is_some_and(|age| (SCHOOL_AGE..ADULT_AGE).contains(&age));
                self.school_age += u32::from(school_age);
            }
            AGE_ADULT => {
                self.adults += 1;
                self.adults_by_schooling[EducationTier::from_u8(education) as usize] += 1;
            }
            AGE_ELDER => self.elders += 1,
            _ => {}
        }
        if let Some(age) = age {
            self.age_sum += i64::from(age);
            self.aged += 1;
        }
        self
    }

    // Its household, counted at its first member.
    fn with_household(mut self, on_food_aid: bool) -> Self {
        self.households += 1;
        self.on_food_aid += u32::from(on_food_aid);
        self
    }

    fn plus(self, other: Self) -> Self {
        Self {
            children: self.children + other.children,
            adults: self.adults + other.adults,
            elders: self.elders + other.elders,
            school_age: self.school_age + other.school_age,
            adults_by_schooling: std::array::from_fn(|tier| {
                self.adults_by_schooling[tier] + other.adults_by_schooling[tier]
            }),
            households: self.households + other.households,
            on_food_aid: self.on_food_aid + other.on_food_aid,
            age_sum: self.age_sum + other.age_sum,
            aged: self.aged + other.aged,
        }
    }
}

impl HouseholdSystem {
    /// Counts the members of housed households by the age group they are in on `day`; a change of
    /// group comes at the resident's own daily phase; and those households, with the ones on food
    /// aid while the policy gives `food_aid_days` days. One parallel pass, O(agents), no
    /// allocation: integer sums, so the split among workers does not show.
    pub(crate) fn population_overview(
        &self,
        agents: &AgentSystem,
        allocator: &BuildingAllocator,
        day: u32,
        food_aid_days: u32,
    ) -> PopulationOverview {
        let (household_id, age_group, birth_day, education) =
            (&agents.household_id, &agents.age_group, &agents.birth_day, &agents.education);
        crate::thread_pools::install(|| {
            (
                household_id.par_iter(),
                age_group.par_iter(),
                birth_day.par_iter(),
                education.par_iter(),
            )
                .into_par_iter()
                .enumerate()
                .filter_map(|(agent, (&id, &group, &birth_day, &education))| {
                    let household = self.households.get(id)?;
                    household_is_housed(household, allocator).then(|| {
                        let first = agents.first_household_member(id) == agent;
                        let on_food_aid =
                            first.then(|| household.is_on_food_aid(day, food_aid_days));
                        (on_food_aid, group, age_on(birth_day, day), education)
                    })
                })
                .fold(PopulationOverview::default, |sum, (on_food_aid, group, age, education)| {
                    let sum = sum.with(group, age, education);
                    on_food_aid.map_or(sum, |on_food_aid| sum.with_household(on_food_aid))
                })
                .reduce(PopulationOverview::default, PopulationOverview::plus)
        })
    }
}

/// Ages on `day` of household `household_id`'s members, oldest first; one without a birth day
/// is left out. O(members log members).
pub(crate) fn household_ages(household_id: usize, agents: &AgentSystem, day: u32) -> Vec<i32> {
    let mut ages: Vec<i32> = agents
        .household_members(household_id)
        .filter_map(|member| age_on(agents.birth_day[member], day))
        .collect();
    ages.sort_unstable_by(|a, b| b.cmp(a));
    ages
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::economy::agents::HouseholdAgeComposition;
    use crate::simulation::economy::agents::ages::NO_BIRTH_DAY;

    // A family in a home, one without, and a vehicle: the page counts the first alone, its mean
    // leaves out a member without a birth day, and arrivals and departures count both families.
    #[test]
    fn the_population_page_counts_the_housed_and_the_day_counts_everybody() {
        let mut allocator = BuildingAllocator::new();
        allocator.buildings.push(crate::simulation::buildings::allocator::indexed_test_building(
            "test:home".to_owned(),
            crate::simulation::zoning::ZoneType::Residential,
            0,
        ));
        let mut agents = AgentSystem::new();
        let mut households = HouseholdSystem::new();
        let nobody = households.population_overview(&agents, &allocator, 0, 3);
        assert_eq!((nobody, nobody.mean_age()), (PopulationOverview::default(), 0.0));

        let day = 100;
        let family = HouseholdAgeComposition {
            child_count: 1,
            adult_count: 2,
            elder_count: 1,
            ..Default::default()
        };
        for _ in 0..2 {
            let carrier =
                agents.spawn_household_arrival_carrier(usize::MAX, 4, family, 0, 0.0, 0.0);
            households.unhouse_arrival_carrier(carrier, &mut agents, &allocator, day);
        }
        agents.spawn_household_arrival_carrier(0, 4, family, 0, 0.0, 0.0);
        assert_eq!(households.day_totals.arrived, 8, "a carrier on its way is no arrival");
        households.households[0].home_building_id = 0;
        let members: Vec<usize> = agents.household_members(0).collect();
        for (&member, birth_day) in members.iter().zip([90, 60, NO_BIRTH_DAY, 30]) {
            agents.birth_day[member] = birth_day;
        }

        let page = households.population_overview(&agents, &allocator, day, 3);
        assert_eq!((page.children, page.adults, page.elders), (1, 2, 1));
        assert_eq!(page.mean_age(), 40.0);
        assert_eq!(household_ages(0, &agents, day), [70, 40, 10]);

        households.remove_households(&mut vec![1], &mut agents, &mut allocator);
        assert_eq!(households.day_totals.departed, 4);
        assert_eq!(households.day_totals.died, 0);
    }
}
