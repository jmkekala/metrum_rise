// SPDX-License-Identifier: GPL-3.0-or-later

//! Adults without a job and open jobs with no way on foot between them (`UI-26`, `docs/ui.md`): a
//! works beyond a road without sidewalks. For the player only, counted once an hour as the next
//! hour's job board is published, by the foot components the job search keeps. Nothing here decides
//! anything and nothing is saved.

use std::collections::BTreeMap;

use rayon::prelude::*;

use super::HouseholdSystem;
use super::employment::open_job;
use super::metrics::household_is_housed;
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::agents::{AgentSystem, age_group_can_work};
use crate::simulation::economy::definitions::{EDUCATION_TIERS, RuntimeEconomyCatalog, TierCounts};
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::types::TransitFlags;
use crate::simulation::parking::ParkingSystem;

/// Open jobs that no adult without a job and without a car to take can walk to, and such adults.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CutOffJobs {
    /// Adults without a job who may not take their household's car and have the schooling for one
    /// of [`Self::jobs`].
    pub adults: u32,
    /// Open funded jobs that one of those adults has the schooling for, at workplaces that none who
    /// has it can walk to.
    pub jobs: u32,
    /// The workplace with the most of them, of equals the first by handle.
    pub workplace: Handle<Building>,
}

impl CutOffJobs {
    /// People who would have work if they could walk to it: the smaller of the two counts. O(1).
    pub fn people(&self) -> u32 {
        self.adults.min(self.jobs)
    }
}

// Adults on foot who look for work: by schooling, and the highest schooling of those who live at
// each foot component.
#[derive(Default)]
struct Walkers {
    by_schooling: TierCounts,
    highest_at: BTreeMap<u32, usize>,
}

impl Walkers {
    fn add(&mut self, component: u32, schooling: usize) {
        let highest = self.highest_at.entry(component).or_default();
        *highest = schooling.max(*highest);
    }

    fn join(mut self, other: Self) -> Self {
        for (sum, adults) in self.by_schooling.iter_mut().zip(other.by_schooling) {
            *sum += adults;
        }
        for (component, schooling) in other.highest_at {
            self.add(component, schooling);
        }
        self
    }
}

impl HouseholdSystem {
    /// Counts [`Self::cut_off_jobs`] over the job board. The caller links appended household
    /// members first. Components older than the road graph leave the last count: the hour's
    /// searches bring them up to date. O((H + members of jobless households)/p + board members),
    /// with no route query.
    pub fn count_cut_off_jobs(
        &mut self,
        agents: &AgentSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
        parking: &ParkingSystem,
        catalog: &RuntimeEconomyCatalog,
    ) {
        if self.destination_topology.generation() == Some(network.cch_graph.build_generation) {
            self.cut_off_jobs = self.find_cut_off_jobs(agents, allocator, graph, catalog, |i| {
                parking.available_to(agents.parking_trip[i].vehicle, agents.handles.handle(i))
            });
        }
    }

    // `may_drive`: whether an agent may take its household's car, as the job search asks it.
    pub(super) fn find_cut_off_jobs(
        &self,
        agents: &AgentSystem,
        allocator: &BuildingAllocator,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
        may_drive: impl Fn(usize) -> bool + Sync,
    ) -> CutOffJobs {
        let members = self.job_board.members();
        if members.is_empty() {
            return CutOffJobs::default();
        }
        let foot = self.destination_topology.foot();
        let components =
            |building: usize| foot.building_components(allocator, graph, building, TransitFlags::FOOT);
        let looks_on_foot = |i: usize| {
            age_group_can_work(agents.age_group[i])
                && agents.work_building[i] == usize::MAX
                && !may_drive(i)
        };
        let walkers = crate::thread_pools::install(|| {
            (self.households.par_iter().enumerate())
                .filter(|(_, household)| {
                    household.adult_count > household.employed_adults
                        && household_is_housed(household, allocator)
                })
                .fold(Walkers::default, |mut walkers, (id, household)| {
                    for i in agents.household_members(id).filter(|&i| looks_on_foot(i)) {
                        let schooling = usize::from(agents.education[i]).min(EDUCATION_TIERS - 1);
                        walkers.by_schooling[schooling] += 1;
                        for &component in components(household.home_building_id).as_slice() {
                            walkers.add(component, schooling);
                        }
                    }
                    walkers
                })
                .reduce(Walkers::default, Walkers::join)
        });
        let Some(highest) = walkers.by_schooling.iter().rposition(|&adults| adults > 0) else {
            return CutOffJobs::default();
        };

        let mut found = CutOffJobs::default();
        let (mut most, mut lowest) = (0, EDUCATION_TIERS);
        for &workplace in members {
            let Some(building) = allocator.building_handles.resolve(workplace) else {
                continue;
            };
            let Some(job) = open_job(allocator, catalog, building) else {
                continue;
            };
            let reach = components(building);
            // Levels under this one are walked to by somebody who may hold them.
            let from = (reach.as_slice().iter())
                .filter_map(|component| walkers.highest_at.get(component))
                .max()
                .map_or(0, |&schooling| schooling + 1);
            let mut jobs = 0;
            for (level, &free) in job.free[..=highest].iter().enumerate().skip(from) {
                if free > 0 {
                    jobs += free;
                    lowest = lowest.min(level);
                }
            }
            found.jobs += jobs;
            if jobs > most {
                (most, found.workplace) = (jobs, workplace);
            }
        }
        found.adults = walkers.by_schooling[lowest..].iter().sum();
        found
    }
}
