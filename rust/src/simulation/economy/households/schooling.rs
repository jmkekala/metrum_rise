// SPDX-License-Identifier: GPL-3.0-or-later

//! What the player reads about schooling (`ECON-78`, `docs/economy.md#schools-econ-78`): the
//! city's school places against those who want one, its open jobs by level against the adults
//! without a job by schooling, and two daily warnings. Reads and unsaved counts only: nothing
//! here decides anything, and a loaded city counts its day anew.

use super::HouseholdSystem;
use super::destinations::school_of;
use super::population::PopulationOverview;
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::economy::agents::AgentSystem;
use crate::simulation::economy::definitions::{
    EDUCATION_TIERS, EconomyProfileRuntime, EducationTier, RuntimeEconomyCatalog, TierCounts,
    fill_jobs,
};

/// Children without a school place from which a city without a school is warned of them.
const FIRST_SCHOOL_CHILDREN: u32 = 100;

/// Open funded jobs by level and housed adults without a job by schooling, lowest first, as the
/// latest demand pass counted them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LabourBySchooling {
    /// Open jobs by level.
    pub(crate) jobs: TierCounts,
    /// Adults without a job by schooling.
    pub(crate) jobless: TierCounts,
}

impl LabourBySchooling {
    /// Open jobs by level that ask for schooling and stay open when every adult without a job
    /// takes the highest it may hold; the lowest level asks for none and is 0. O(1).
    pub(crate) fn jobs_nobody_may_hold(mut self) -> TierCounts {
        fill_jobs(&mut self.jobs, self.jobless);
        self.jobs[0] = 0;
        self.jobs
    }
}

/// Requests for a place that got none, one a resident a day (`ECON-78`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SchoolRefusals {
    /// Children who asked for a school and ask again the next day.
    pub(crate) children: u32,
    /// Those who finished school, asked for a university and became adults instead.
    pub(crate) university: u32,
}

/// The day's refusals and what the last closed day warns of. Not saved: see
/// [`HouseholdSystem::open_loaded_schooling_day`].
#[derive(Clone, Debug, Default)]
pub(crate) struct SchoolingReport {
    today: SchoolRefusals,
    /// Refusals of the last closed day.
    pub(crate) yesterday: SchoolRefusals,
    // Of the last closed day: children without a place and jobs nobody may hold, 0 for no warning.
    warnings: [u32; 2],
    // The day began before the load, so its refusals are not all counted.
    partial: bool,
}

impl SchoolingReport {
    /// The two daily warnings: children without a school place, 0 while a city without a school
    /// has fewer than [`FIRST_SCHOOL_CHILDREN`] of them, and open jobs whose schooling no adult
    /// without a job has. O(1).
    pub(crate) fn warnings(&self) -> [u32; 2] {
        self.warnings
    }
}

/// The places and pupils of the city's operating schools of one kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SchoolPlaces {
    /// Pupils they have room for.
    pub(crate) places: u32,
    /// Pupils they have.
    pub(crate) enrolled: u32,
}

/// The education page's figures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct EducationOverview {
    /// The schools that give secondary schooling.
    pub(crate) schools: SchoolPlaces,
    /// The universities.
    pub(crate) universities: SchoolPlaces,
    /// The residents by age and schooling.
    pub(crate) population: PopulationOverview,
}

impl HouseholdSystem {
    /// Counts the request of `agent_idx` just served, if it left the resident without a place.
    /// O(1).
    pub(crate) fn note_school_request(&mut self, agent_idx: usize, agents: &AgentSystem) {
        if agents.school_building[agent_idx] != usize::MAX {
            return;
        }
        let today = &mut self.schooling.today;
        match EducationTier::from_u8(agents.education[agent_idx]) {
            EducationTier::None => today.children += 1,
            _ => today.university += 1,
        }
    }

    /// Ends the calendar day's schooling figures. A day begun before a load keeps those the load
    /// counted. O(schools).
    pub(crate) fn close_schooling_day(
        &mut self,
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
        labour: LabourBySchooling,
    ) {
        let today = std::mem::take(&mut self.schooling.today);
        if !std::mem::take(&mut self.schooling.partial) {
            self.schooling.yesterday = today;
        }
        self.warn_of_schooling(allocator, catalog, labour);
    }

    /// Stands in for the last closed day of a city loaded on `day`: the children without a place
    /// now, who asked in vain at their last daily phase. Who was refused a university is not known.
    /// O(residents), at a load.
    pub(crate) fn open_loaded_schooling_day(
        &mut self,
        day: u32,
        agents: &AgentSystem,
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
        labour: LabourBySchooling,
    ) {
        let children = (0..agents.len())
            .filter(|&agent| {
                agents.school_building[agent] == usize::MAX
                    && self.wants_school(agent, day, agents, allocator)
            })
            .count() as u32;
        self.schooling = SchoolingReport {
            yesterday: SchoolRefusals { children, university: 0 },
            partial: true,
            ..Default::default()
        };
        self.warn_of_schooling(allocator, catalog, labour);
    }

    fn warn_of_schooling(
        &mut self,
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
        labour: LabourBySchooling,
    ) {
        let children = self.schooling.yesterday.children;
        let warns = children >= FIRST_SCHOOL_CHILDREN
            || self.school_places(allocator, catalog)[0].places > 0;
        self.schooling.warnings =
            [if warns { children } else { 0 }, labour.jobs_nobody_may_hold().iter().sum()];
    }

    // Places and pupils of the operating schools and of the universities the hour's destination
    // front lists. O(schools).
    fn school_places(
        &self,
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
    ) -> [SchoolPlaces; 2] {
        let mut sums = [SchoolPlaces::default(); 2];
        for building in self
            .destinations
            .listed_schools()
            .filter_map(|school| allocator.building_handles.resolve(school))
            .map(|school| &allocator.buildings[school])
        {
            if let Some(school) = school_of(catalog, building) {
                let sum = &mut sums[usize::from(school.gives == EducationTier::Higher)];
                sum.places += school.places;
                sum.enrolled += building.enrolled;
            }
        }
        sums
    }

    /// The education page's figures on `day`: the population page's pass over the residents
    /// ([`Self::population_overview`]) and O(schools).
    pub(crate) fn education_overview(
        &self,
        agents: &AgentSystem,
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
        day: u32,
    ) -> EducationOverview {
        let [schools, universities] = self.school_places(allocator, catalog);
        EducationOverview {
            schools,
            universities,
            // The page shows no food aid.
            population: self.population_overview(agents, allocator, day, 0),
        }
    }
}

/// Workers holding and jobs at each level of `building`, lowest first, when `funded` jobs of
/// `profile` are funded; `None` for a workplace whose whole crew has jobs of one level. After
/// `funded` fell a level may have more holders than jobs. O(1).
pub(crate) fn filled_jobs_by_level(
    building: &Building,
    profile: &EconomyProfileRuntime,
    funded: u32,
) -> Option<[[u32; 2]; EDUCATION_TIERS]> {
    let crew = profile.jobs_by_level(profile.worker_capacity);
    if crew.iter().filter(|&&jobs| jobs > 0).count() < 2 {
        return None;
    }
    let (holders, jobs) = (building.workers_by_level(), profile.jobs_by_level(funded));
    Some(std::array::from_fn(|level| [holders[level], jobs[level]]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::economy::definitions::load_runtime_economy_catalog;

    // Who has more schooling takes the higher job first; what stays open asks for schooling.
    #[test]
    fn jobs_nobody_may_hold_are_the_schooled_ones_left_open() {
        for (jobs, jobless, left) in [
            ([5, 4, 3], [9, 0, 0], [0, 4, 3]),
            ([0, 4, 3], [0, 5, 1], [0, 0, 2]),
            ([0, 4, 3], [0, 0, 9], [0, 0, 0]),
            ([7, 0, 0], [0, 0, 0], [0, 0, 0]),
        ] {
            let labour = LabourBySchooling { jobs, jobless };
            assert_eq!(labour.jobs_nobody_may_hold(), left, "{labour:?}");
        }
    }

    // A town without a school is warned from a hundred children on; a day begun before a load
    // leaves what the load counted.
    #[test]
    fn a_young_town_is_not_warned_of_its_children() {
        let catalog = load_runtime_economy_catalog().unwrap();
        let allocator = BuildingAllocator::new();
        let mut households = HouseholdSystem::new();
        let labour = LabourBySchooling { jobs: [4, 2, 1], jobless: [9, 0, 0] };
        for (children, warned) in [(99, 0), (100, 100), (0, 0)] {
            households.schooling.today.children = children;
            households.close_schooling_day(&allocator, &catalog, labour);
            assert_eq!(households.schooling.warnings(), [warned, 3]);
        }
        households.schooling.yesterday.children = 120;
        households.schooling.partial = true;
        households.schooling.today.children = 7;
        households.close_schooling_day(&allocator, &catalog, labour);
        assert_eq!(households.schooling.warnings()[0], 120);
        households.close_schooling_day(&allocator, &catalog, labour);
        assert_eq!(households.schooling.warnings()[0], 0);
    }
}
