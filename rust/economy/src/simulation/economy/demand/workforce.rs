// SPDX-License-Identifier: GPL-3.0-or-later

//! Completion-time labour reservations shared by all private projects in one planning pass.

use std::ops::Range;
use std::sync::atomic::{AtomicU32, Ordering};

use rayon::prelude::*;

use super::actions::DemandSpawnAction;
use super::queued::QueuedConstruction;
use super::snapshot::{DailyDemandSnapshot, UnhousedWorkforce};
use super::spawn_need::StoreShelves;
use super::supply::is_contest_store;
use crate::simulation::buildings::allocator::{
    Building, BuildingAllocator, construction_duration_hours,
};
use crate::simulation::economy::agents::MAX_ADULTS_PER_HOUSEHOLD;
use crate::simulation::economy::definitions::{
    EDUCATION_TIERS, EconomyProfileRuntime, EconomyProfileRuntimeKind, HOME_LEVELS,
    RuntimeEconomyCatalog, RuntimeEconomyTuning, SchoolingShares, TierCounts, by_tier, fill_jobs,
};
#[cfg(test)]
use crate::simulation::economy::households::applicant_workers;
use crate::simulation::economy::households::{
    applicant_places, home_level_index, income_allows_level, level_tuning_value,
};
use crate::simulation::zoning::ZoneType;

// Who may take a job of each level, lowest level first, in the order the calendar draws on them
// (`ECON-35`): a higher job only higher adults, a secondary job secondary adults and then spare
// higher ones, a job without schooling anyone, as `ReadySupply::take` finds them.
// Each is a list of ranges, two of them of one.
#[allow(clippy::single_range_in_vec_init)]
const LEVEL_TIERS: [&[Range<usize>]; EDUCATION_TIERS] = [&[0..3], &[1..2, 2..3], &[2..3]];

// Percent of a new private workplace's jobs that adults who may hold them must be found for
// before it opens (`ECON-35`), rounded up over its whole crew: a crew under five needs everybody.
const OPENING_CREW_PERCENT: u32 = 80;

// A sum tree of workers by schooling over operational hours, not buildings. A claim consumes the
// latest eligible supply first, leaving early homes available for projects with earlier completion
// dates, and the lowest schooling first within an hour.
#[derive(Default)]
struct ReadySupply {
    sums: Vec<[u64; EDUCATION_TIERS]>,
    // Jobs of each level claimed from each hour's workers.
    claimed: Vec<TierCounts>,
    leaves: usize,
}

impl ReadySupply {
    fn reset(&mut self, hours: usize) {
        self.leaves = hours.next_power_of_two();
        self.sums.clear();
        self.sums.resize(self.leaves * 2, Default::default());
        self.claimed.clear();
        self.claimed.resize(hours, Default::default());
    }

    fn add(&mut self, hour: usize, workers: TierCounts) {
        let mut node = self.leaves + hour;
        while node > 0 {
            for (sum, workers) in self.sums[node].iter_mut().zip(workers) {
                *sum += u64::from(workers);
            }
            node /= 2;
        }
    }

    fn available(&self, hour: usize) -> [u64; EDUCATION_TIERS] {
        let mut left = self.leaves;
        let mut right = self.leaves + hour + 1;
        let mut total = [0; EDUCATION_TIERS];
        let mut add = |node: usize| {
            for (total, sum) in total.iter_mut().zip(self.sums[node]) {
                *total += sum;
            }
        };
        while left < right {
            if left % 2 == 1 {
                add(left);
                left += 1;
            }
            if right % 2 == 1 {
                right -= 1;
                add(right);
            }
            left /= 2;
            right /= 2;
        }
        total
    }

    // Workers of every schooling left at `hour`.
    fn at_hour(&self, hour: usize) -> u64 {
        self.sums[self.leaves + hour].iter().sum()
    }

    // Takes up to `workers` adults of schooling `tiers` ready by `hour` into jobs of `level`.
    // O(log H) per hour drawn on.
    fn take(&mut self, hour: usize, level: usize, tiers: Range<usize>, workers: u32) -> u32 {
        let of = |counts: [u64; EDUCATION_TIERS]| counts[tiers.clone()].iter().sum::<u64>();
        let take = of(self.available(hour)).min(u64::from(workers));
        let mut remaining = take;
        while remaining > 0 {
            // Find the final positive leaf in the eligible prefix by its cumulative rank.
            let mut rank = of(self.available(hour));
            let mut node = 1;
            while node < self.leaves {
                let left_sum = of(self.sums[node * 2]);
                node *= 2;
                if rank > left_sum {
                    rank -= left_sum;
                    node += 1;
                }
            }
            let mut consumed = [0; EDUCATION_TIERS];
            for tier in tiers.clone() {
                consumed[tier] = self.sums[node][tier].min(remaining);
                remaining -= consumed[tier];
            }
            self.claimed[node - self.leaves][level] += consumed.iter().sum::<u64>() as u32;
            while node > 0 {
                for (sum, consumed) in self.sums[node].iter_mut().zip(consumed) {
                    *sum -= consumed;
                }
                node /= 2;
            }
        }
        take as u32
    }
}

// `workers` less `taken` of them, the lowest schooling first.
fn without(mut workers: TierCounts, mut taken: u32) -> TierCounts {
    for workers in &mut workers {
        let less = taken.min(*workers);
        *workers -= less;
        taken -= less;
    }
    workers
}

/// The jobs a workplace changing from `previous` to `target` with a crew of `workers` still has
/// to staff once the `reserved` jobs it has are carried over, by level: with one level, the
/// difference (`ECON-35`). O(1).
pub(super) fn added_crew(
    previous: &EconomyProfileRuntime,
    reserved: u32,
    target: &EconomyProfileRuntime,
    workers: u32,
) -> TierCounts {
    let mut jobs = target.jobs_by_level(workers);
    fill_jobs(&mut jobs, previous.jobs_by_level(reserved));
    jobs
}

// `order` is the building index, or the parcel id before placement. `seed` seeds the applicant
// offered each place: the building's applicant seed, or a proposed or queued home's parcel id,
// the seed it is placed with. Places `first_slot..first_slot + slots` are free.
struct FutureHome {
    hour: usize,
    level: u8,
    order: u64,
    seed: usize,
    slots: u32,
    first_slot: u32,
    flat_size_m2: f32,
    threshold: f32,
    optional: Option<usize>,
    // Adults supplied by arrivals after displaced residents claim their places, by schooling.
    arrival_workers: TierCounts,
}

// Leaves retain household order; subtree maxima find the first affordable claimant
// in O(log U), even when authored thresholds are not monotone by housing level. Each home level
// keeps its own maxima, over the households whose income test it passes (`ECON-40`); a claim
// leaves every level's, O(levels x log U).
#[derive(Default)]
struct DisplacedHouseholds {
    households: Vec<UnhousedWorkforce>,
    maxima: [Vec<f32>; HOME_LEVELS],
    leaves: usize,
}

impl DisplacedHouseholds {
    fn reset(&mut self, households: &[UnhousedWorkforce]) {
        self.households.clear();
        self.households.extend_from_slice(households);
        self.leaves = households.len().max(1).next_power_of_two();
        for (level, maxima) in (1_u8..).zip(&mut self.maxima) {
            maxima.clear();
            maxima.resize(self.leaves * 2, f32::NEG_INFINITY);
            for (index, household) in households.iter().enumerate() {
                if income_allows_level(household.income_levels, level) {
                    maxima[self.leaves + index] = household.reserve_days + f32::EPSILON;
                }
            }
            for node in (1..self.leaves).rev() {
                maxima[node] = maxima[node * 2].max(maxima[node * 2 + 1]);
            }
        }
    }

    // The first household by priority that may take a home of `level`, which asks `threshold`
    // reserve days; its free workers.
    fn claim(&mut self, level: u8, threshold: f32) -> Option<TierCounts> {
        let maxima = &self.maxima[home_level_index(level)];
        if maxima[1] < threshold {
            return None;
        }
        let mut leaf = 1;
        while leaf < self.leaves {
            leaf *= 2;
            if maxima[leaf] < threshold {
                leaf += 1;
            }
        }
        for maxima in &mut self.maxima {
            maxima[leaf] = f32::NEG_INFINITY;
            let mut node = leaf / 2;
            while node > 0 {
                maxima[node] = maxima[node * 2].max(maxima[node * 2 + 1]);
                node /= 2;
            }
        }
        Some(self.households[leaf - self.leaves].workers)
    }
}

/// Reused hourly scratch; no allocations per building or per project reservation.
#[derive(Default)]
pub(super) struct WorkforceReservations {
    homes: Vec<FutureHome>,
    homes_by_hour: Vec<TierCounts>,
    // Ready arrival places by their applicants' adults (`DEM-02-C`): the hour-zero worker
    // supply in places, so claims in workers can still leave a count of free homes.
    ready_places: [AtomicU32; MAX_ADULTS_PER_HOUSEHOLD as usize + 1],
    // Arrival members per hour, whose own shopping needs store workers (`DEM-02-C`).
    members_by_hour: Vec<u32>,
    store_labor_per_resident: f64,
    // Running store labor of individual future homes, in their matching order.
    home_store_labor: f64,
    displaced: DisplacedHouseholds,
    optional_selected: Vec<bool>,
    arrivals_possible: bool,
    jobs_by_hour: Vec<TierCounts>,
    // The crews of the workplaces under construction and queued, over every hour (`UI-21`).
    coming_jobs: TierCounts,
    committed: ReadySupply,
    optional: ReadySupply,
    unemployed: TierCounts,
    // Schooling of the adults who arrive.
    arrivals: SchoolingShares,
    unfilled_existing: u32,
    horizon: usize,
    hours: Vec<u64>,
    new_start_hour: u64,
}

impl WorkforceReservations {
    /// Collects already committed housing and workplaces once, in one parallel pass over the
    /// buildings (`SIM-02-K`), O(B / p + Q + hours). A workplace the census did not see
    /// complete (`census_operating`) claims its constructing workers, as one still under
    /// construction does (`SIM-02-I`). Planning passes scan the free places beside their site
    /// preparation instead ([`Self::scan_free_places`], [`Self::reset_scanned`]). Returns the
    /// goods sold out in the standing stores, which the same pass reads (`ECON-75`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn reset(
        &mut self,
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
        snapshot: &DailyDemandSnapshot,
        queued: &[QueuedConstruction],
        new_start_hour: u64,
        reservations: Option<&super::supply::ProjectReservations>,
        census_operating: impl Fn(usize) -> bool + Sync,
    ) -> StoreShelves {
        let mut free_places = Self::scan_free_places(allocator, catalog, tuning, snapshot);
        let shelves = free_places.take_shelves();
        self.reset_scanned(
            free_places,
            allocator,
            catalog,
            tuning,
            snapshot,
            queued,
            new_start_hour,
            reservations,
            census_operating,
        );
        shelves
    }

    /// The part of a reset's pass over the buildings that reads neither the project books nor
    /// the queue (`SIM-02-K`): every building's construction hours left and its free places,
    /// for `snapshot`. A planning pass runs it beside its site preparation and project market,
    /// and hands it to [`Self::reset_scanned`]. O(B / p).
    pub(super) fn scan_free_places(
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
        snapshot: &DailyDemandSnapshot,
    ) -> FreePlaceScan {
        let places = FreePlaces::for_snapshot(snapshot, tuning);
        crate::thread_pools::install(|| {
            allocator
                .buildings
                .par_iter()
                .enumerate()
                .fold(FreePlaceScan::default, |mut scan, (idx, building)| {
                    scan.0.add_free_places(allocator, places, idx, building);
                    scan.1.add_building(catalog, building);
                    scan.2 += u32::from(open_shop(catalog, building));
                    scan
                })
                .reduce(FreePlaceScan::default, |left, right| {
                    FreePlaceScan(
                        left.0.merge(right.0),
                        left.1.merge(right.1),
                        left.2 + right.2,
                    )
                })
        })
    }

    /// [`Self::reset`] on a scan [`Self::scan_free_places`] took of the same buildings and
    /// snapshot. The constructing or not yet operating workplaces' jobs are added from the
    /// project books' constructing rows, which hold every building that predicate selects
    /// (`supply::constructing`), or from every building without books. O(constructing + Q +
    /// hours) with books.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn reset_scanned(
        &mut self,
        free_places: FreePlaceScan,
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
        snapshot: &DailyDemandSnapshot,
        queued: &[QueuedConstruction],
        new_start_hour: u64,
        reservations: Option<&super::supply::ProjectReservations>,
        census_operating: impl Fn(usize) -> bool + Sync,
    ) {
        let arrivals_possible = snapshot.connected_border_count > 0;
        let places = FreePlaces::for_snapshot(snapshot, tuning);
        let FreePlaceScan(mut scan, ..) = free_places;
        scan.add_constructing_jobs(
            allocator,
            catalog,
            snapshot,
            reservations,
            &census_operating,
        );
        self.horizon = scan.horizon.max(
            tuning
                .construction
                .residential_hours_by_level
                .iter()
                .chain(&tuning.construction.commercial_hours_by_level)
                .chain(&tuning.construction.industrial_hours_by_level)
                .copied()
                .max()
                .unwrap_or(0) as usize,
        );
        // Keep the bounded authored/remaining hours dense for O(1) building aggregation.
        // Queue delays add coordinates, not empty hours: a distant saved due date cannot
        // cause an allocation proportional to elapsed time.
        self.hours.clear();
        self.hours.extend(0..=self.horizon as u64);
        self.hours
            .extend(queued.iter().map(|project| project.completion_hour));
        self.hours.extend(
            tuning
                .construction
                .residential_hours_by_level
                .iter()
                .chain(&tuning.construction.commercial_hours_by_level)
                .chain(&tuning.construction.industrial_hours_by_level)
                .map(|&duration| new_start_hour + u64::from(duration)),
        );
        self.hours.sort_unstable();
        self.hours.dedup();
        // The last coordinate, after every deadline, holds the homes about to be freed.
        self.hours.push(self.hours[self.hours.len() - 1].saturating_add(1));
        self.horizon = self.hours.len() - 1;
        self.new_start_hour = new_start_hour;
        let hours = self.hours.len();
        // Every building's hour is at most the horizon, below which hours are dense.
        for (bins, sums) in [
            (&mut self.homes_by_hour, &scan.homes),
            (&mut self.jobs_by_hour, &scan.jobs),
        ] {
            bins.clone_from(sums);
            bins.resize(hours, Default::default());
        }
        self.members_by_hour.clone_from(&scan.members);
        self.members_by_hour.resize(hours, 0);
        for (places, &sum) in self.ready_places.iter().zip(&scan.ready) {
            places.store(sum, Ordering::Relaxed);
        }
        self.home_store_labor = 0.0;
        self.committed.reset(hours);
        self.optional.reset(hours);
        self.arrivals = tuning.education.arrivals;
        self.unemployed = by_tier(
            snapshot.existing_unemployed_member_count,
            snapshot.existing_unemployed_schooled,
        );
        self.unfilled_existing = 0;
        self.arrivals_possible = arrivals_possible;
        self.displaced.reset(&snapshot.unhoused_workforce);
        self.optional_selected.clear();
        let thresholds = &tuning
            .households
            .residential_move_in_min_reserve_days_by_level;
        self.homes.clear();
        self.homes.append(&mut scan.future);
        let match_displaced = matches!(places, FreePlaces::Homes(_));
        for project in queued {
            if !project.active {
                continue;
            }
            let hour = self.hours.binary_search(&project.completion_hour).unwrap();
            if project.household_slots > 0 && !match_displaced {
                if arrivals_possible && offered_to_arrivals(project.level) {
                    add_tiers(&mut self.homes_by_hour[hour], project.household_workers);
                    self.members_by_hour[hour] += project.household_members;
                }
            } else if project.household_slots > 0 {
                self.homes.push(FutureHome {
                    hour,
                    level: project.level,
                    order: project.parcel_id.raw(),
                    seed: project.home_seed,
                    slots: project.household_slots,
                    first_slot: 0,
                    flat_size_m2: project.flat_size_m2,
                    threshold: level_tuning_value(thresholds, project.level),
                    optional: None,
                    arrival_workers: Default::default(),
                });
            }
            if let Some(profile) = catalog.profile_by_runtime_id(project.profile_runtime_id) {
                let crew = reservations.map_or_else(
                    || snapshot.output_absorption.committed_workers(profile),
                    |claims| {
                        claims
                            .queued_workers
                            .binary_search_by_key(&project.parcel_id, |&(parcel, _)| parcel)
                            .ok()
                            .map_or(0, |index| claims.queued_workers[index].1)
                    },
                );
                add_tiers(&mut self.jobs_by_hour[hour], profile.jobs_by_level(crew));
            }
        }
        self.coming_jobs = Default::default();
        for &jobs in &self.jobs_by_hour {
            add_tiers(&mut self.coming_jobs, jobs);
        }
        add_tiers(
            &mut self.jobs_by_hour[0],
            by_tier(snapshot.open_job_slots, snapshot.open_jobs_schooled),
        );
        self.store_labor_per_resident = resident_store_labor(catalog);
        // The store jobs the shopping of residents no census funds yet will open: admitted
        // families' and those of adults without a counted wage (`ECON-28`). They claim workers
        // first, with the incumbents' open jobs, as future arrivals' shopping is charged at
        // their places. Store labour counts as jobs without schooling (`ECON-35`): the size and
        // so the levels of the stores that will sell to these shoppers are not known.
        self.jobs_by_hour[0][0] +=
            (snapshot.unfunded_shoppers * self.store_labor_per_resident).ceil() as u32;
        for (hour, &homes) in self.homes_by_hour.iter().enumerate() {
            let members = self.members_by_hour[hour];
            let store_workers = (f64::from(members) * self.store_labor_per_resident).ceil() as u32;
            self.committed.add(hour, without(homes, store_workers));
        }
    }

    /// Adds a legal home, distinguishing selected construction from conditional pairing.
    pub(super) fn add_home(
        &mut self,
        allocator: &BuildingAllocator,
        tuning: &RuntimeEconomyTuning,
        action: &DemandSpawnAction,
        optional: bool,
    ) {
        let Some(authored) = allocator
            .registry
            .get(&action.asset_id)
            .and_then(|entry| entry.manifest.building.as_ref())
        else {
            return;
        };
        let hour = self.project_hour(construction_duration_hours(
            ZoneType::Residential,
            authored.level,
            tuning,
        ));
        let optional = optional.then(|| {
            let index = self.optional_selected.len();
            self.optional_selected.push(false);
            index
        });
        self.homes.push(FutureHome {
            hour,
            level: authored.level,
            order: action.parcel_id.raw(),
            seed: action.parcel_id.raw() as usize,
            slots: allocator.registry.household_capacity(&action.asset_id),
            first_slot: 0,
            flat_size_m2: allocator.registry.flat_size_m2(&action.asset_id),
            threshold: level_tuning_value(
                &tuning
                    .households
                    .residential_move_in_min_reserve_days_by_level,
                authored.level,
            ),
            optional,
            arrival_workers: Default::default(),
        });
    }

    /// Adds the first-level homes families moving up will free (`ECON-52`), after the homes: one
    /// worker each, of no schooling, for which one is not known, at a coordinate of their own
    /// after every deadline, as the better home must be finished and its family reviewed first. They meet
    /// the jobs that stay open that long, so no more homes are ordered for them, and no project
    /// with a deadline. O(1).
    pub(super) fn add_freed_homes(&mut self, homes: u32) {
        if self.arrivals_possible {
            self.committed.add(self.horizon, [homes, 0, 0]);
        }
    }

    /// The seed, applicant adults and members the calendar credits a proposed home with
    /// ([`Self::add_home`] on a one-hour scratch calendar), as `match_homes` draws them.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn proposed_home_estimate_for_test(
        allocator: &BuildingAllocator,
        tuning: &RuntimeEconomyTuning,
        action: &DemandSpawnAction,
    ) -> Option<(usize, u32, u32)> {
        let mut calendar = Self {
            hours: vec![0],
            ..Default::default()
        };
        calendar.add_home(allocator, tuning, action, false);
        let home = calendar.homes.first()?;
        let end = home.first_slot + home.slots;
        let places = applicant_places(
            home.flat_size_m2,
            home.seed,
            home.first_slot..end,
            tuning.education.arrivals,
        );
        Some((home.seed, places.workers.iter().sum(), places.members))
    }

    /// Reserves incumbents first, including their unmet hiring needs after completion.
    pub(super) fn reserve_existing(&mut self) {
        self.match_homes();
        let mut deficit = TierCounts::default();
        for hour in 0..=self.horizon {
            let jobs = self.jobs_by_hour[hour];
            let taken = self.take(hour, jobs);
            for level in 0..EDUCATION_TIERS {
                deficit[level] = deficit[level].saturating_add(jobs[level] - taken[level]);
            }
        }
        // Incumbent vacancies also claim later homes; a new employer cannot count those
        // workers simply because an existing project's original deadline has passed.
        let taken = self.take(self.horizon, deficit);
        self.unfilled_existing = deficit.iter().sum::<u32>() - taken.iter().sum::<u32>();
    }

    /// The adults of `snapshot` without a job that neither the open jobs nor the crews of the
    /// workplaces in building and queued can take, each adult taking the highest job it may hold
    /// as in the snapshot's own matching; for the growth bar only (`UI-21`). O(1).
    pub(super) fn jobs_lacking(&self, snapshot: &DailyDemandSnapshot) -> u32 {
        let mut jobs = by_tier(snapshot.open_job_slots, snapshot.open_jobs_schooled);
        add_tiers(&mut jobs, self.coming_jobs);
        let jobless = by_tier(
            snapshot.existing_unemployed_member_count,
            snapshot.existing_unemployed_schooled,
        );
        let hired = fill_jobs(&mut jobs, jobless);
        jobless.iter().sum::<u32>() - hired.iter().sum::<u32>()
    }

    /// Whether a new workplace with this crew, its jobs by level, may open: adults are found for
    /// `OPENING_CREW_PERCENT` of it. Consumes nothing before placement can succeed. O(log H).
    pub(super) fn can_claim(&self, completion_hour: u16, crew: TierCounts) -> bool {
        can_open(crew, self.supply(self.project_hour(completion_hour), true))
    }

    /// The largest crew of `profile` a project completing after `completion_hour` could still
    /// claim whole, its levels' jobs with it (`ECON-35`): the crew a part-crew opening plans
    /// with. O(log H + log crew).
    pub(super) fn available(&self, completion_hour: u16, profile: &EconomyProfileRuntime) -> u32 {
        largest_crew(profile, self.supply(self.project_hour(completion_hour), true))
    }

    /// [`Self::available`] for a queued deadline, as [`Self::claim_by_hour`] reads it.
    pub(super) fn available_by_hour(
        &self,
        completion_hour: u64,
        profile: &EconomyProfileRuntime,
    ) -> u32 {
        largest_crew(profile, self.supply(self.deadline_hour(completion_hour), true))
    }

    /// Reserves the adults found for a new workplace's crew, its jobs by level, up to all of
    /// it, when it may open ([`Self::can_claim`]); rejection leaves all supply untouched. The jobs
    /// nobody was found for are open jobs of the project from the next pass on.
    pub(super) fn claim(&mut self, completion_hour: u16, crew: TierCounts) -> bool {
        self.claim_at(self.project_hour(completion_hour), crew)
    }

    /// Reserves a queued deadline against placed housing, including distant saved due dates.
    /// The final prepared source bin covers later deadlines without allocating empty hours.
    pub(super) fn claim_by_hour(&mut self, completion_hour: u64, crew: TierCounts) -> bool {
        self.claim_at(self.deadline_hour(completion_hour), crew)
    }

    /// Immediate upgrades may claim only unemployed adults and homes that are already ready.
    /// Unlike queued construction, this does not inherit the next project's start-hour delay, and
    /// as no workplace opens, the added crew is claimed whole or not at all.
    pub(super) fn claim_ready(&mut self, crew: TierCounts) -> bool {
        if !self.can_claim_ready(crew) {
            return false;
        }
        let taken = self.take(0, crew);
        debug_assert_eq!(taken, crew, "a crew that fits is taken whole");
        true
    }

    /// Checks immediate staffing without spending workers before physical placement succeeds.
    pub(super) fn can_claim_ready(&self, crew: TierCounts) -> bool {
        can_fill(crew, self.supply(0, false))
    }

    fn claim_at(&mut self, hour: usize, crew: TierCounts) -> bool {
        let opens = can_open(crew, self.supply(hour, true));
        if opens {
            self.take(hour, crew);
        }
        opens
    }

    // The adults a claim by `hour` may draw on, by schooling, those of `optional` homes among
    // them or not.
    fn supply(&self, hour: usize, optional: bool) -> TierCounts {
        let committed = self.committed.available(hour);
        let optional = if optional { self.optional.available(hour) } else { [0; EDUCATION_TIERS] };
        std::array::from_fn(|tier| {
            (u64::from(self.unemployed[tier]) + committed[tier] + optional[tier])
                .min(u64::from(u32::MAX)) as u32
        })
    }

    /// Ready vacancies left after all workplace claims; nonworker arrivals may use these.
    /// Claimed workers occupy the fewest-adult worker places first, so as many places stay
    /// reserved as the claims could need; places offered to non-workers are never needed. O(1).
    pub(super) fn unreserved_ready_homes(&self) -> u32 {
        let [idle, singles, couples] = self
            .ready_places
            .each_ref()
            .map(|places| places.load(Ordering::Relaxed));
        let supplied = singles + 2 * couples;
        let claimed = supplied.saturating_sub(self.committed.at_hour(0) as u32);
        let needed = if claimed <= singles {
            claimed
        } else {
            singles + (claimed - singles).div_ceil(2)
        };
        (idle + singles + couples).saturating_sub(needed)
    }

    fn project_hour(&self, duration: u16) -> usize {
        self.hours
            .partition_point(|&hour| hour <= self.new_start_hour + u64::from(duration))
            - 1
    }

    fn deadline_hour(&self, completion_hour: u64) -> usize {
        self.hours.partition_point(|&hour| hour <= completion_hour) - 1
    }

    // Takes what it can of `crew`'s jobs by level, the highest level first, so that no lower job
    // takes an adult a higher one needs: of each group who may hold a job (`LEVEL_TIERS`), adults
    // without a job, then committed homes', then optional homes'. Returns the jobs taken. At
    // most four takes a tree.
    fn take(&mut self, hour: usize, crew: TierCounts) -> TierCounts {
        let mut taken = TierCounts::default();
        for level in (0..EDUCATION_TIERS).rev() {
            let mut open = crew[level];
            for tiers in LEVEL_TIERS[level] {
                for unemployed in &mut self.unemployed[tiers.clone()] {
                    let locals = open.min(*unemployed);
                    *unemployed -= locals;
                    open -= locals;
                }
                for homes in [&mut self.committed, &mut self.optional] {
                    open -= homes.take(hour, level, tiers.clone(), open);
                }
            }
            taken[level] = crew[level] - open;
        }
        taken
    }

    fn match_homes(&mut self) {
        if !self.displaced.households.is_empty() {
            self.homes.sort_unstable_by_key(|home| {
                (
                    home.hour,
                    std::cmp::Reverse(home.level),
                    home.optional.is_some(),
                    home.order,
                )
            });
        }
        // Finite household/home claims are dependent and therefore serial. Each displaced
        // family is removed once: O(F log F + U log U + F log T), reusable scratch.
        for home in &mut self.homes {
            let mut remaining = home.slots;
            let mut workers = TierCounts::default();
            while remaining > 0 && !self.displaced.households.is_empty() {
                let Some(available) = self.displaced.claim(home.level, home.threshold) else {
                    break;
                };
                add_tiers(&mut workers, available);
                remaining -= 1;
            }
            if home.hour == 0 {
                add_tiers(&mut self.unemployed, std::mem::take(&mut workers));
            }
            if self.arrivals_possible && offered_to_arrivals(home.level) {
                // Arrivals bring their applicants' adults, not one worker per place.
                let end = home.first_slot + home.slots;
                let places = applicant_places(
                    home.flat_size_m2,
                    home.seed,
                    end - remaining..end,
                    self.arrivals,
                );
                if home.hour == 0 {
                    add_places(&self.ready_places, &places.by_adults);
                }
                // Whole store workers for the running total of arrivals' shopping.
                let before = self.home_store_labor.ceil();
                self.home_store_labor += f64::from(places.members) * self.store_labor_per_resident;
                let store_workers = (self.home_store_labor.ceil() - before) as u32;
                home.arrival_workers = without(places.workers, store_workers);
                add_tiers(&mut workers, home.arrival_workers);
            }
            if let Some(index) = home.optional {
                // A home claimed by an existing resident must be built even if that
                // resident supplies no workers. Its physical places are not worker credits.
                if remaining < home.slots {
                    self.optional_selected[index] = true;
                    self.committed.add(home.hour, workers);
                } else {
                    self.optional.add(home.hour, workers);
                }
            } else {
                self.committed.add(home.hour, workers);
            }
        }
    }

    /// Materializes displaced residents' homes and whole optional homes claimed by employers.
    pub(super) fn select_optional_homes(&mut self) {
        for home in &self.homes {
            let Some(index) = home.optional else {
                continue;
            };
            if self.optional_selected[index] {
                continue;
            }
            // Its adults fill the jobs claimed from its hour's homes, each the highest it may
            // hold; a home none of whose adults fills one is not needed.
            let claimed = &mut self.optional.claimed[home.hour];
            if fill_jobs(claimed, home.arrival_workers) != TierCounts::default() {
                self.optional_selected[index] = true;
            }
        }
    }

    /// Reads the decision in the original optional-candidate order.
    pub(super) fn needs_home(&self, index: usize) -> bool {
        self.optional_selected[index]
    }
}

/// Store workers one resident's authored consumption needs (`DEM-02-C`): for each resource
/// every home buys from stores (an arrival's home is of level 1), the consumption rate times the workers per daily unit of the
/// largest store selling it (`ECON-32`; equal sizes: the first profile). Arrivals offer their adults net of this labor, so stores
/// their shopping needs keep workers. O(profiles x ports), once per calendar reset.
pub(super) fn resident_store_labor(catalog: &RuntimeEconomyCatalog) -> f64 {
    let mut labor = 0.0;
    for sink in catalog.all_profiles() {
        if sink.kind != EconomyProfileRuntimeKind::DemandSink || sink.home_level_min > 1 {
            continue;
        }
        for input in &sink.inputs {
            let largest = catalog
                .all_profiles()
                .iter()
                .filter(|store| {
                    matches!(
                        store.kind,
                        EconomyProfileRuntimeKind::Store | EconomyProfileRuntimeKind::ServiceStore
                    ) && store.worker_capacity > 0
                })
                .filter_map(|store| {
                    let port = store.output_port(input.resource_runtime_id)?;
                    let output = store.net_output_units_per_day(port);
                    (output > 0.0).then_some((output, store.worker_capacity))
                })
                .reduce(|largest, next| if next.0 > largest.0 { next } else { largest });
            if let Some((output, workers)) = largest {
                let per_unit = f64::from(workers) / f64::from(output);
                labor += f64::from(sink.consumption_rate_per_resident) * per_unit;
            }
        }
    }
    labor
}

fn add_tiers(sums: &mut TierCounts, adults: TierCounts) {
    for (sum, adults) in sums.iter_mut().zip(adults) {
        *sum = sum.wrapping_add(adults);
    }
}

// Whether `people` can fill every one of `jobs`.
fn can_fill(mut jobs: TierCounts, people: TierCounts) -> bool {
    fill_jobs(&mut jobs, people);
    jobs == TierCounts::default()
}

// Whether `people` can fill `OPENING_CREW_PERCENT` of `jobs`, counted over all levels. O(1).
fn can_open(mut jobs: TierCounts, people: TierCounts) -> bool {
    let crew = jobs.iter().map(|&jobs| u64::from(jobs)).sum::<u64>();
    let found = fill_jobs(&mut jobs, people).iter().map(|&jobs| u64::from(jobs)).sum::<u64>();
    found * 100 >= crew * u64::from(OPENING_CREW_PERCENT)
}

// The largest crew of `profile` that `people` can fill: the jobs of each level or above never
// fall as a crew grows, so every smaller one fits too. O(log people).
fn largest_crew(profile: &EconomyProfileRuntime, people: TierCounts) -> u32 {
    let fits = |crew: u32| can_fill(profile.jobs_by_level(crew), people);
    let all = people.iter().fold(0_u32, |sum, &tier| sum.saturating_add(tier));
    if fits(all) {
        return all;
    }
    let (mut fit, mut short) = (0, all);
    while short - fit > 1 {
        let crew = fit + (short - fit) / 2;
        *(if fits(crew) { &mut fit } else { &mut short }) = crew;
    }
    fit
}

fn add_places(
    ready: &[AtomicU32; MAX_ADULTS_PER_HOUSEHOLD as usize + 1],
    places: &[u32; MAX_ADULTS_PER_HOUSEHOLD as usize + 1],
) {
    for (ready, &count) in ready.iter().zip(places) {
        ready.fetch_add(count, Ordering::Relaxed);
    }
}

// Whether admission offers arrivals a home of `level`, as its order does
// (`BuildingAllocator::admission_size`): better homes wait for residents (`ECON-52`) and supply
// no arriving workers.
fn offered_to_arrivals(level: u8) -> bool {
    level <= 1
}

// A building's first free place and capacity: a constructing building's places are all its
// asset's, an operating one's those above its occupancy.
fn free_places(allocator: &BuildingAllocator, idx: usize, building: &Building) -> (u32, u32) {
    if building.is_under_construction() {
        (0, allocator.registry.household_capacity(&building.asset_id))
    } else {
        (building.occupancy, allocator.household_capacity(idx))
    }
}

// A reset's one pass over the buildings (`SIM-02-K`): the latest construction hour of every
// building and, by construction hours left, the workers and members of arrival places and the
// jobs of constructing or not yet operating workplaces, summed per thread and merged. The sums
// wrap, as the shared atomic adds they replace did, so they are exact in any order.
#[derive(Default)]
struct BuildingHours {
    horizon: usize,
    homes: Vec<TierCounts>,
    members: Vec<u32>,
    jobs: Vec<TierCounts>,
    ready: [u32; MAX_ADULTS_PER_HOUSEHOLD as usize + 1],
    // The future homes displaced households may claim, in building order.
    future: Vec<FutureHome>,
}

/// The free places of every building, taken for one workforce reset
/// ([`WorkforceReservations::scan_free_places`]), and the goods sold out (`ECON-75`) and the open
/// shops (`UI-21`), which the same pass over the buildings reads.
#[derive(Default)]
pub(super) struct FreePlaceScan(BuildingHours, StoreShelves, u32);

// Whether `building` is an open shop households buy from: no office, no closed or deserted store.
fn open_shop(catalog: &RuntimeEconomyCatalog, building: &Building) -> bool {
    matches!(building.zone_type, ZoneType::Commercial | ZoneType::Industrial)
        && !building.broken
        && !building.economy_broken
        && !building.is_deserted
        && !building.is_under_construction()
        && (catalog.profile_by_runtime_id(building.economy_profile_runtime_id))
            .is_some_and(|profile| is_contest_store(building.zone_type, profile, catalog))
}

impl FreePlaceScan {
    /// The city's open shops, which scale the commercial growth bar.
    pub(super) fn open_shops(&self) -> u32 {
        self.2
    }

    /// Takes the goods sold out in the standing stores, for the slot's store proofs and permits.
    pub(super) fn take_shelves(&mut self) -> StoreShelves {
        std::mem::take(&mut self.1)
    }
}

// What a reset's free places supply: future homes with move-in thresholds by level, for the
// displaced households to claim first; arrival workers by hour; or nothing (no arrivals).
#[derive(Clone, Copy)]
enum FreePlaces<'a> {
    Homes(&'a [f32]),
    Arrivals(SchoolingShares),
    Ignored,
}

impl<'a> FreePlaces<'a> {
    // Displaced households claim free places first; without them free places only add to
    // the hour bins.
    fn for_snapshot(snapshot: &DailyDemandSnapshot, tuning: &'a RuntimeEconomyTuning) -> Self {
        if !snapshot.unhoused_workforce.is_empty() {
            Self::Homes(
                &tuning
                    .households
                    .residential_move_in_min_reserve_days_by_level,
            )
        } else if snapshot.connected_border_count > 0 {
            Self::Arrivals(tuning.education.arrivals)
        } else {
            Self::Ignored
        }
    }
}

impl BuildingHours {
    fn add(bins: &mut Vec<TierCounts>, hour: usize, value: TierCounts) {
        if bins.len() <= hour {
            bins.resize(hour + 1, Default::default());
        }
        add_tiers(&mut bins[hour], value);
    }

    // Whether a building neither supplies places nor claims jobs.
    fn skipped(building: &Building) -> bool {
        building.broken
            || building.economy_broken
            || building.is_deserted
            || building.pending_redevelopment
    }

    // The jobs of the constructing or not yet operating workplaces, as the reset's pass over
    // the buildings added them: over the books' constructing rows, which hold every building
    // the predicate selects, or over every building without books. The sums wrap, so the
    // order is free.
    fn add_constructing_jobs(
        &mut self,
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
        snapshot: &DailyDemandSnapshot,
        reservations: Option<&super::supply::ProjectReservations>,
        census_operating: &(impl Fn(usize) -> bool + Sync),
    ) {
        let mut add = |idx: usize| {
            let building = &allocator.buildings[idx];
            if !Self::skipped(building)
                && (building.is_under_construction() || !census_operating(idx))
                && matches!(
                    building.zone_type,
                    ZoneType::Commercial | ZoneType::Industrial
                )
                && let Some(profile) =
                    catalog.profile_by_runtime_id(building.economy_profile_runtime_id)
            {
                let crew = reservations.map_or_else(
                    || snapshot.output_absorption.committed_workers(profile),
                    |claims| claims.building_workers.get(idx).copied().unwrap_or(0),
                );
                Self::add(
                    &mut self.jobs,
                    usize::from(building.construction_hours_left(allocator.now_slot)),
                    profile.jobs_by_level(crew),
                );
            }
        };
        match reservations {
            Some(claims) => {
                // Test builds: the rows hold every building the predicate selects.
                #[cfg(any(test, feature = "test-support"))]
                if crate::debug::work::city_checks() {
                    let rows = claims.constructing_rows();
                    for (idx, building) in allocator.buildings.iter().enumerate() {
                        if super::supply::constructing(building, census_operating(idx)) {
                            assert!(
                                rows.binary_search(&idx).is_ok(),
                                "constructing building {idx} missing from the books' rows"
                            );
                        }
                    }
                }
                claims.constructing_rows().iter().for_each(|&idx| add(idx));
            }
            None => (0..allocator.buildings.len()).for_each(add),
        }
    }

    // Building `idx`'s construction hours left and free places, as the reset's pass over the
    // buildings added them.
    fn add_free_places(
        &mut self,
        allocator: &BuildingAllocator,
        places: FreePlaces<'_>,
        idx: usize,
        building: &Building,
    ) {
        let hour = usize::from(building.construction_hours_left(allocator.now_slot));
        self.horizon = self.horizon.max(hour);
        if Self::skipped(building) {
            return;
        }
        if matches!(places, FreePlaces::Ignored) {
            return;
        }
        let (first_slot, capacity) = free_places(allocator, idx, building);
        if capacity <= first_slot {
            return;
        }
        let flat_size_m2 = allocator.registry.flat_size_m2(&building.asset_id);
        if let FreePlaces::Homes(thresholds) = places {
            self.future.push(FutureHome {
                hour,
                level: building.level,
                order: idx as u64,
                seed: allocator.applicant_seed(idx),
                slots: capacity - first_slot,
                first_slot,
                flat_size_m2,
                threshold: level_tuning_value(thresholds, building.level),
                optional: None,
                arrival_workers: Default::default(),
            });
            return;
        }
        let FreePlaces::Arrivals(arrivals) = places else {
            return;
        };
        if !offered_to_arrivals(building.level) {
            return;
        }
        // Each free place supplies the adults of the applicant offered it.
        let places = applicant_places(
            flat_size_m2,
            allocator.applicant_seed(idx),
            first_slot..capacity,
            arrivals,
        );
        Self::add(&mut self.homes, hour, places.workers);
        if self.members.len() <= hour {
            self.members.resize(hour + 1, 0);
        }
        self.members[hour] = self.members[hour].wrapping_add(places.members);
        if hour == 0 {
            for (ready, &count) in self.ready.iter_mut().zip(&places.by_adults) {
                *ready = ready.wrapping_add(count);
            }
        }
    }

    fn merge(mut self, mut other: Self) -> Self {
        self.horizon = self.horizon.max(other.horizon);
        for (bins, others) in [(&mut self.homes, other.homes), (&mut self.jobs, other.jobs)] {
            for (hour, value) in others.into_iter().enumerate() {
                Self::add(bins, hour, value);
            }
        }
        if self.members.len() < other.members.len() {
            self.members.resize(other.members.len(), 0);
        }
        for (bin, value) in self.members.iter_mut().zip(other.members) {
            *bin = bin.wrapping_add(value);
        }
        for (ready, count) in self.ready.iter_mut().zip(other.ready) {
            *ready = ready.wrapping_add(count);
        }
        // `reduce` merges adjacent building ranges in order, so homes stay in building order.
        self.future.append(&mut other.future);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::economy::households::ALL_INCOME_LEVELS;

    // Fits only singles; a single is a working adult four times in five.
    const SINGLE_FLAT_M2: f32 = 50.0;

    // A future home whose applicants are all working singles, so each place supplies one
    // worker. The applicant seed is searched from `order * 64`, preserving the given order.
    fn home(
        hour: usize,
        level: u8,
        order: u64,
        slots: u32,
        threshold: f32,
        optional: Option<usize>,
    ) -> FutureHome {
        let order = (order * 64..)
            .find(|&seed| applicant_workers(SINGLE_FLAT_M2, seed as usize, 0..slots) == slots)
            .unwrap();
        FutureHome {
            hour,
            level,
            order,
            seed: order as usize,
            slots,
            first_slot: 0,
            flat_size_m2: SINGLE_FLAT_M2,
            threshold,
            optional,
            arrival_workers: [0, 0, 0],
        }
    }

    fn calendar(unemployed: u32) -> WorkforceReservations {
        let mut result = WorkforceReservations {
            unemployed: [unemployed, 0, 0],
            horizon: 36,
            hours: (0..37).collect(),
            ..Default::default()
        };
        result.committed.reset(37);
        result.optional.reset(37);
        result.jobs_by_hour.resize(37, Default::default());
        result
    }

    #[test]
    fn ready_claims_reserve_their_homes_and_no_future_supply() {
        let mut supply = calendar(2);
        supply.committed.add(0, [5, 0, 0]);
        *supply.ready_places[1].get_mut() = 5; // Five ready places offered to working singles.
        supply.committed.add(12, [8, 0, 0]);
        assert!(supply.claim_ready([5, 0, 0])); // Two residents and three ready homes.
        assert_eq!(supply.unreserved_ready_homes(), 2);
        assert!(supply.claim_ready([2, 0, 0]));
        assert!(!supply.claim_ready([1, 0, 0]));
        assert!(supply.claim(12, [8, 0, 0]));
    }

    #[test]
    fn projects_cannot_share_workers_or_count_late_homes() {
        let mut supply = calendar(2);
        supply.committed.add(6, [4, 0, 0]);
        supply.committed.add(18, [10, 0, 0]);
        assert!(!supply.claim(12, [8, 0, 0]), "six are under four fifths of eight");
        assert_eq!(supply.unemployed, [2, 0, 0]);
        assert!(supply.claim(12, [6, 0, 0]));
        assert!(!supply.claim(12, [1, 0, 0]));
        assert!(supply.claim(18, [10, 0, 0]));
        assert!(!supply.claim(36, [1, 0, 0]));
    }

    #[test]
    fn later_project_preserves_early_homes() {
        let mut supply = calendar(0);
        supply.committed.add(6, [3, 0, 0]);
        supply.committed.add(18, [5, 0, 0]);
        assert!(supply.claim(24, [5, 0, 0]));
        assert!(supply.claim(8, [3, 0, 0]));
    }

    #[test]
    fn future_homes_match_affordability_deadlines_and_actual_workers() {
        let mut supply = calendar(0);
        supply.arrivals_possible = true;
        supply.displaced.reset(&[
            UnhousedWorkforce {
                reserve_days: 5.0,
                income_levels: ALL_INCOME_LEVELS,
                workers: [0, 0, 0],
            },
            UnhousedWorkforce {
                reserve_days: 40.0,
                income_levels: ALL_INCOME_LEVELS,
                workers: [7, 0, 0],
            },
        ]);
        // Level one is more expensive here: eligibility must not assume monotone levels.
        supply.homes.push(home(18, 2, 1, 2, 2.0, None));
        supply.homes.push(home(18, 1, 3, 1, 2.0, None));
        supply.homes.push(home(6, 1, 2, 1, 30.0, None));
        supply.reserve_existing();
        assert!(!supply.claim(5, [1, 0, 0]));
        assert!(
            supply.claim(6, [7, 0, 0]),
            "existing households are not capped at starter size"
        );
        assert!(!supply.claim(6, [1, 0, 0]));
        assert!(
            supply.claim(18, [1, 0, 0]),
            "only the unclaimed first-level place supports an arrival"
        );
        assert!(!supply.claim(18, [1, 0, 0]));
    }

    #[test]
    fn displaced_households_take_a_level_their_income_allows_and_leave_every_level() {
        let family = |workers, income_levels| UnhousedWorkforce {
            reserve_days: 50.0,
            income_levels,
            workers: [workers, 0, 0],
        };
        let mut displaced = DisplacedHouseholds::default();
        displaced.reset(&[family(1, 0b0010), family(2, 0b0110), family(3, 0b1110)]);
        assert_eq!(
            displaced.claim(2, 6.0),
            Some([2, 0, 0]),
            "the first with level 2's bit"
        );
        assert_eq!(displaced.claim(3, 12.0), Some([3, 0, 0]));
        assert_eq!(displaced.claim(2, 6.0), None, "both are gone from level 2");
        assert_eq!(displaced.claim(1, 0.5), Some([1, 0, 0]), "and from level 1");
        assert_eq!(displaced.claim(1, 0.5), None);
        // The reserve still decides beside the bit, and a reset forgets the claims.
        displaced.reset(&[family(4, 0b0110)]);
        assert_eq!(displaced.claim(2, 60.0), None);
        assert_eq!(displaced.claim(2, 6.0), Some([4, 0, 0]));
    }

    // ECON-52: a home a family moving up will free meets a job that stays open, so no home is
    // ordered for it, and never a project's deadline.
    #[test]
    fn a_home_about_to_be_freed_meets_an_open_job_and_no_deadline() {
        for (freed, ordered) in [(0, 2), (1, 1), (2, 0)] {
            let mut supply = calendar(0);
            supply.arrivals_possible = true;
            supply.jobs_by_hour[0] = [2, 0, 0];
            supply.optional_selected.resize(3, false);
            for index in 0..3 {
                supply
                    .homes
                    .push(home(12, 1, index as u64, 1, 2.0, Some(index)));
            }
            supply.add_freed_homes(freed);
            assert!(!supply.can_claim(35, [1, 0, 0]), "no deadline sees {freed} freed homes");
            supply.reserve_existing();
            supply.select_optional_homes();
            let homes = (0..3).filter(|&index| supply.needs_home(index)).count();
            assert_eq!(homes, ordered, "{freed} freed homes");
        }
    }

    #[test]
    fn optional_nonworker_home_cannot_be_skipped_to_manufacture_arrival_workers() {
        let mut supply = calendar(0);
        supply.arrivals_possible = true;
        supply.displaced.reset(&[UnhousedWorkforce {
            reserve_days: 5.0,
            income_levels: ALL_INCOME_LEVELS,
            workers: [0, 0, 0],
        }]);
        supply.optional_selected.resize(3, false);
        for index in 0..3 {
            supply
                .homes
                .push(home(12, 1, index as u64, 1, 2.0, Some(index)));
        }
        supply.reserve_existing();
        assert!(!supply.claim(12, [3, 0, 0]));
        assert!(supply.claim(12, [1, 0, 0]));
        supply.select_optional_homes();
        assert!(
            supply.needs_home(0),
            "displaced resident's physical home is required"
        );
        assert!(supply.needs_home(1));
        assert!(!supply.needs_home(2));
    }

    #[test]
    fn arrival_places_supply_their_applicants_adults() {
        // DEM-02-C: a place offered to a couple supplies two workers, one offered to an
        // elder none, so employers materialize only the home that staffs them.
        const FAMILY_FLAT_M2: f32 = 200.0;
        let couple = (0..)
            .find(|&seed| applicant_workers(FAMILY_FLAT_M2, seed, 0..1) == 2)
            .unwrap();
        let elder = (0..)
            .find(|&seed| applicant_workers(SINGLE_FLAT_M2, seed, 0..1) == 0)
            .unwrap();
        let mut supply = calendar(0);
        supply.arrivals_possible = true;
        supply.optional_selected.resize(2, false);
        for (index, (seed, flat_size_m2)) in [(elder, SINGLE_FLAT_M2), (couple, FAMILY_FLAT_M2)]
            .into_iter()
            .enumerate()
        {
            supply.homes.push(FutureHome {
                flat_size_m2,
                optional: Some(index),
                ..home(12, 1, 0, 1, 2.0, None)
            });
            supply.homes[index].order = seed as u64;
            supply.homes[index].seed = seed;
        }
        supply.reserve_existing();
        assert!(!supply.claim(12, [3, 0, 0]));
        assert!(supply.claim(12, [2, 0, 0]));
        supply.select_optional_homes();
        assert!(!supply.needs_home(0), "an elder's home supplies no workers");
        assert!(supply.needs_home(1));
    }

    #[test]
    fn disconnected_town_can_rehouse_existing_workers_without_arrival_credits() {
        let mut supply = calendar(0);
        supply.displaced.reset(&[UnhousedWorkforce {
            reserve_days: 5.0,
            income_levels: ALL_INCOME_LEVELS,
            workers: [4, 0, 0],
        }]);
        supply.homes.push(home(12, 1, 0, 3, 2.0, None));
        supply.reserve_existing();
        assert!(supply.claim(12, [4, 0, 0]));
        assert!(!supply.claim(12, [1, 0, 0]));
    }

    #[test]
    #[ignore = "manual release completion-time household matching and prepared-claim scaling"]
    fn benchmark_future_home_matching() {
        use std::{hint::black_box, time::Instant};
        for homes in [1_024, 8_192, 65_536] {
            let households = vec![
                UnhousedWorkforce {
                    reserve_days: 5.0,
                    income_levels: ALL_INCOME_LEVELS,
                    workers: [0, 0, 0]
                };
                128
            ];
            let mut supply = calendar(0);
            supply.arrivals_possible = true;
            supply.homes.reserve(homes);
            let mut samples = [[0.0; 2]; 11];
            for round in 0..14 {
                supply.displaced.reset(&households);
                supply.committed.reset(37);
                supply.homes.clear();
                for index in 0..homes {
                    supply
                        .homes
                        .push(home(6 + index % 24, 1, index as u64, 1, 2.0, None));
                }
                let start = Instant::now();
                supply.reserve_existing();
                let matching_ms = start.elapsed().as_secs_f64() * 1_000.0;
                assert_eq!(supply.committed.available(36)[0], homes as u64 - 128);
                let start = Instant::now();
                for _ in 0..512 {
                    assert!(black_box(supply.claim(36, [1, 0, 0])));
                }
                let claims_ms = start.elapsed().as_secs_f64() * 1_000.0;
                if round >= 3 {
                    samples[round - 3] = [matching_ms, claims_ms];
                }
            }
            let median = |column| {
                let mut values = samples.map(|sample| sample[column]);
                values.sort_by(f64::total_cmp);
                values[5]
            };
            eprintln!(
                "future_home_matching homes={homes} displaced=128 claims=512 matching_ms={:.4} prepared_claims_ms={:.4}",
                median(0),
                median(1)
            );
        }
    }

    #[test]
    fn incumbents_reserve_future_homes_before_new_projects() {
        let mut supply = calendar(2);
        supply.jobs_by_hour[0] = [4, 0, 0];
        supply.jobs_by_hour[12] = [3, 0, 0];
        supply.committed.add(6, [2, 0, 0]);
        supply.optional.add(18, [5, 0, 0]);
        supply.reserve_existing();
        assert!(!supply.claim(12, [1, 0, 0]));
        assert!(supply.claim(24, [2, 0, 0]));
        assert!(!supply.claim(24, [1, 0, 0]));
        assert_eq!(supply.optional.available(36), [0; 3]);
    }

    // Unemployed 1/1/0 by schooling, homes at hour 3 with 2/1/1 adults and at hour 9 with 1/1/1.
    fn mixed_calendar() -> WorkforceReservations {
        let mut supply = WorkforceReservations {
            horizon: 9,
            hours: vec![0, 3, 9],
            unemployed: [1, 1, 0],
            ..Default::default()
        };
        supply.committed.reset(10);
        supply.optional.reset(10);
        supply.committed.add(3, [2, 1, 1]);
        supply.committed.add(9, [1, 1, 1]);
        supply
    }

    #[test]
    fn a_crew_opens_with_four_fifths_of_it_found_among_adults_who_may_hold_its_jobs() {
        // Every crew of up to four jobs a level against the adults who may hold them.
        let mut short = 0;
        for code in 0..125 {
            let crew = [code % 5, code / 5 % 5, code / 25];
            let mut supply = mixed_calendar();
            let people = supply.supply(9, true);
            assert_eq!(people, [4, 3, 2]);
            let jobs: u32 = crew.iter().sum();
            // Jobs of a level or above beyond the adults who may hold them stay open.
            let open = [(crew[2], 2), (crew[1] + crew[2], 5), (jobs, 9)]
                .map(|(jobs, adults): (u32, u32)| jobs.saturating_sub(adults));
            let found = jobs - open.iter().max().unwrap();
            let opens = found >= (jobs * 4).div_ceil(5);
            assert_eq!(supply.claim_at(9, crew), opens, "{crew:?}");
            // It takes every adult it finds, each once, or nobody.
            let left = supply.supply(9, true);
            let taken = if opens { found } else { 0 };
            assert_eq!(left.iter().sum::<u32>(), 9 - taken, "{crew:?}");
            // The higher jobs hold higher adults, the secondary ones secondary or higher ones.
            if opens {
                let schooled = crew[1] + crew[2] - open[0].max(open[1]);
                assert!(left[2] <= 2 - (crew[2] - open[0]) && left[1] + left[2] <= 5 - schooled);
            }
            assert!(jobs >= 5 || opens == (found == jobs), "under five all are needed: {crew:?}");
            short += u32::from(opens && found < jobs);
        }
        assert!(short > 0, "a crew opens short");
    }

    #[test]
    fn an_added_crew_is_claimed_whole_by_ready_adults() {
        let mut supply = calendar(9);
        assert!(!supply.can_claim_ready([10, 0, 0]) && !supply.claim_ready([10, 0, 0]));
        assert!(supply.can_claim(12, [10, 0, 0]), "a new workplace may open with nine of ten");
        assert!(supply.claim_ready([9, 0, 0]));
        assert_eq!(supply.unemployed, [0; 3]);
    }

    #[test]
    fn a_later_project_finds_the_schooled_adults_a_plain_one_left() {
        let mut supply = mixed_calendar();
        assert!(!supply.claim_at(3, [0, 0, 2]), "one higher adult by hour 3");
        // Secondary jobs take the secondary adults of every source before a higher one.
        assert!(supply.claim_at(3, [3, 2, 0]));
        assert_eq!(supply.supply(3, true), [0, 0, 1]);
        assert!(supply.claim_at(3, [0, 0, 1]));
        assert_eq!(supply.supply(9, true), [1, 1, 1]);
        assert!(supply.claim_at(9, [1, 2, 0]), "a spare higher adult takes the other");
        assert_eq!(supply.supply(9, true), [0; 3]);
    }

    #[test]
    fn the_largest_crew_stops_at_its_first_unfilled_level() {
        let catalog = crate::simulation::economy::definitions::load_runtime_economy_catalog();
        let mut office = catalog.unwrap().profile_for_id("office_small").unwrap().clone();
        for (higher, secondary) in [(0, 0), (50, 50), (10, 60), (0, 20), (100, 0)] {
            office.job_shares = SchoolingShares { higher, secondary };
            for people in [[0; 3], [9, 0, 0], [0, 4, 0], [3, 2, 1], [20, 1, 3], [0, 0, 7]] {
                let crews = (0..=people.iter().sum::<u32>())
                    .take_while(|&crew| can_fill(office.jobs_by_level(crew), people));
                assert_eq!(largest_crew(&office, people), crews.last().unwrap(), "{people:?}");
            }
        }
    }
}
