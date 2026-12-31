// SPDX-License-Identifier: GPL-3.0-or-later

//! Workplace assignment, worker counts, and daily wage payment.

use std::cmp::Ordering as CmpOrdering;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::AtomicU32;

use super::building_economy::liquidate_outputs_until_budget;
use super::candidate_visits::CandidateVisits;
use super::data::{Household, HouseholdSystem};
use super::job_targets::keep_workplace_targets;
use super::metrics::{
    HouseholdEssentials, UTILITY_SERVICE_POWER,
    demand_sink_cash_cost_per_resident_excluding_resource,
    household_demand_profile, household_supply_resource_runtime_id, household_supply_unit_price,
    ServiceFunding, physical_worker_capacity_for_profile, service_funded_worker_capacity,
};
use crate::simulation::buildings::allocator::{Building, BuildingAllocator, BuildingEntranceKey};
use crate::simulation::core::handles::Handle;
use crate::simulation::core::scheduler::SLOTS_PER_HOUR;
use crate::simulation::economy::accessibility::{
    BuildingModeComponents, ModeComponentIndex, ReachableBucketIndex, ReachableBucketScanEvent,
    chunk_for_point, lower_bound_travel_seconds,
};
use crate::simulation::economy::agents::tick::{
    BuildingTripEnds, SharedNetworkQuotes, TripEstimate, TripQueryScratch,
    estimate_building_origin_trip_seconds_with_scratch, estimate_parking_trip_seconds_within,
    estimate_trip_seconds_with_scratch,
};
use crate::simulation::economy::agents::{
    AgentHandle, AgentSystem, TRANSIT_IN_BUILDING, age_group_can_work,
};
use crate::simulation::economy::definitions::{
    EDUCATION_TIERS, EconomyProfileRuntime, EconomyProfileRuntimeKind, EducationTier,
    RuntimeEconomyCatalog, RuntimeEconomyTuning, load_runtime_economy_catalog, load_runtime_economy_tuning,
};
use crate::simulation::economy::fiscal::{CityFiscalPolicy, daily_property_tax, tax_amount};
#[cfg(test)]
use crate::simulation::economy::logistics::ShipmentSystem;
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::types::TransitFlags;
use crate::simulation::parking::{ParkingSystem, Vehicle};
use crate::simulation::work_area::profile_kind_uses_explicit_work_area;
use crate::simulation::zoning::ZoneType;
use crate::{debug, debug_log};
use rayon::prelude::*;
use std::time::Instant;

const W_INCOME: f32 = 0.35;
const W_STOCK: f32 = 0.35;
const W_JOB: f32 = 0.20;
const W_COMMUTE: f32 = 0.10;
const GO_TO_WORK_THRESHOLD: f32 = 0.45;
// A new job, or a search that keeps the current one, locks the worker for 5–9 days (mean 7),
// spread per agent so workers hired together do not all reconsider on the same day.
const JOB_LOCK_MIN_DAYS: u8 = 5;
const JOB_LOCK_MAX_DAYS: u8 = 9;
const JOB_UNPAID_ABANDON_DAYS: u8 = 2;
/// Workplace passes a complete commute quote stays valid: one per operational hour, a day.
pub(crate) const WORKPLACE_QUOTE_PASSES: u32 = 24;
const JOB_SEARCH_CANDIDATES: usize = 24;
// Most options that workplaces serving households take while other workplaces want the rest, so
// that a job whose wage carries the household stays in the list (`ECON-23`, `ECON-44`).
const JOB_SEARCH_SERVING_CANDIDATES: usize = 16;
const JOB_ROUTE_SCAN_CANDIDATES: usize = JOB_SEARCH_CANDIDATES * 4;
const COMMUTE_PENALTY_MAX_SECONDS: f32 = 30.0 * 60.0;
const EMPTY_JOB_CHOICE: JobChoice = JobChoice {
    serves: false,
    building_idx: usize::MAX,
    carries: false,
    level: EducationTier::None,
    empty: false,
    score: 0.0,
};
const EMPTY_HOME_JOB_OPTION: HomeJobOption = HomeJobOption {
    serves: false,
    building_idx: usize::MAX,
    commute_penalty: 1.0,
    daily_wage: 0.0,
    effective_capacity: 0,
    open_slots: 0,
};
const EMPTY_WORKPLACE_ROUTE_ENTRY: WorkplaceRouteCacheEntry =
    ((usize::MAX, usize::MAX, false), WorkplaceCommute::legacy(None));

pub(super) type WorkplaceRouteCacheKey = (usize, usize, bool);
type WorkplaceRouteCacheEntry = (WorkplaceRouteCacheKey, WorkplaceCommute);
/// Exact home/workplace/car quotations. Consumers only perform keyed lookups, so the
/// existing fixed fast hasher changes neither choice order nor daily price invalidation.
pub(super) type WorkplaceRouteCache =
    HashMap<WorkplaceRouteCacheKey, WorkplaceCommute, foldhash::fast::FixedState>;
/// One bounded home/work/mode cache value. Parking endpoint stamps replace the value when
/// occupancy selects another bay; they do not create new cache keys or an availability epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WorkplaceCommute {
    /// Physical seconds of the preferred feasible mode, or no feasible route.
    pub seconds: Option<u16>,
    /// Actual origin place, or MAX for a walking-only/legacy query.
    pub source: u64,
    /// Selected destination place, or MAX when driving has no fitting free place.
    pub destination: u64,
    /// Derived geometry stamp of those endpoints, unchanged by unrelated parking edits.
    pub geometry: u64,
}

impl WorkplaceCommute {
    /// Unstamped walking-only or isolated legacy quote; O(1), allocation-free.
    pub(crate) const fn legacy(seconds: Option<u16>) -> Self {
        Self { seconds, source: u64::MAX, destination: u64::MAX, geometry: 0 }
    }
}

// Test counts of the job searches by the level sought: keys, board members looked at and
// commutes asked for, cached ones included.
#[cfg(any(test, feature = "test-support"))]
static SEARCH_WORK: [[std::sync::atomic::AtomicU64; 3]; EDUCATION_TIERS] =
    [const { [const { std::sync::atomic::AtomicU64::new(0) }; 3] }; EDUCATION_TIERS];

/// Keys, board members looked at and commutes asked for by the job searches since the process
/// started, for each level sought, lowest first.
#[cfg(any(test, feature = "test-support"))]
pub fn job_search_work() -> [[u64; 3]; EDUCATION_TIERS] {
    SEARCH_WORK
        .each_ref()
        .map(|level| level.each_ref().map(|count| count.load(std::sync::atomic::Ordering::Relaxed)))
}

// Adds one to count `_kind` of [`SEARCH_WORK`]. Test builds only; otherwise compiled out.
#[inline(always)]
fn count_search_work(_level: EducationTier, _kind: usize) {
    #[cfg(any(test, feature = "test-support"))]
    SEARCH_WORK[_level as usize][_kind].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

type CurrentJobOptionKey = (HomeJobOptionsKey, usize);

#[derive(Clone, Copy)]
struct JobChoice {
    building_idx: usize,
    // Whether its wage carries the household (`ECON-23`); such jobs rank first.
    carries: bool,
    // The job's level (`ECON-35`); a higher one ranks next, and pays more in every workplace of
    // one wage band.
    level: EducationTier,
    // Whether it serves households (`ECON-44`); such jobs rank next.
    serves: bool,
    // Whether the workplace has no worker and the adult no job (`ECON-76`); such jobs rank next,
    // so that a lack of workers does not leave the workplace farthest from the homes with none.
    empty: bool,
    score: f32,
}

// What a job's wage is held to (`ECON-23`): the figures admission priced the household against.
#[derive(Clone, Copy)]
struct CarryTerms<'a> {
    essentials: HouseholdEssentials,
    fiscal: &'a CityFiscalPolicy,
}

impl CarryTerms<'_> {
    fn net_wage(&self, gross: f32) -> f32 {
        gross - tax_amount(gross, self.fiscal.income_tax_rate)
    }

    // The net wage one adult must earn for `household` to meet its essentials, utilities and
    // property tax. Permanent transfers and the wages of its other adults count first; the rest
    // falls evenly on the adults not yet earning, this one included, as admission expects every
    // adult to work. Unemployment benefit and savings do not count. `own_gross` is the part of
    // the household's wages this adult earns now. O(1).
    fn required_net_wage(
        &self,
        household: &Household,
        home_level: u8,
        own_gross: f32,
        employed: bool,
    ) -> f32 {
        let cost = f32::from(household.member_count) * self.essentials.per_member
            + self.essentials.per_home
            + daily_property_tax(ZoneType::Residential, home_level.max(1), self.fiscal);
        let transfers = f32::from(household.elder_count) * self.fiscal.pension_per_elder_per_day
            + f32::from(household.child_count) * self.fiscal.child_support_per_child_per_day;
        let others = self.net_wage((household.gross_daily_wages - own_gross).max(0.0));
        let other_earners = household.employed_adults.saturating_sub(u16::from(employed));
        let earners = household.adult_count.saturating_sub(other_earners).max(1);
        (cost - transfers - others) / f32::from(earners)
    }
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct HomeJobOptionsKey {
    home_idx: usize,
    has_car: bool,
    car: u64,
    // The level of the jobs sought (`ECON-35`): each has its own list, since in one list the only
    // open job of a level would be hidden behind the nearer ones of the others.
    level: EducationTier,
}

#[derive(Clone, Copy)]
struct HomeJobOption {
    building_idx: usize,
    // Whether the workplace serves households (`ECON-44`).
    serves: bool,
    commute_penalty: f32,
    // Of its job of the key's level.
    daily_wage: f32,
    effective_capacity: u32,
    open_slots: u32,
}

struct HomeJobOptions {
    option_count: u8,
    options: [HomeJobOption; JOB_SEARCH_CANDIDATES],
}

struct HomeJobOptionsBuild {
    key: HomeJobOptionsKey,
    options: HomeJobOptions,
    route_entry_count: u8,
    route_entries: [WorkplaceRouteCacheEntry; JOB_ROUTE_SCAN_CANDIDATES],
}

struct CurrentJobOptionBuild {
    key: CurrentJobOptionKey,
    option: Option<HomeJobOption>,
    route_entry_count: u8,
    route_entries: [WorkplaceRouteCacheEntry; JOB_ROUTE_SCAN_CANDIDATES],
}

/// Stable workplace-query ownership with reusable result buffers, independent of worker scheduling.
#[derive(Default)]
pub(super) struct WorkplaceQueryShard {
    query: TripQueryScratch,
    home: Vec<HomeJobOptionsBuild>,
    current: Vec<CurrentJobOptionBuild>,
}

struct JobSupplyEntry {
    building: Handle<Building>,
    // Whether the workplace serves households; decides which buckets hold it.
    serves: bool,
    // The door the arrival ends were derived from.
    entrance: Option<BuildingEntranceKey>,
    chunk: (i32, i32),
    foot_components: BuildingModeComponents,
    car_components: BuildingModeComponents,
    // Arrival ends shared by every home's commute estimate to this workplace.
    trip_ends: BuildingTripEnds,
}

// The buckets of one group of a job board's members.
struct JobSupplyBuckets {
    foot: ReachableBucketIndex,
    car: ReachableBucketIndex,
}

// The road-network side of a job board: each member's buckets and arrival ends, the
// targets kept for them and the top commute speeds. A pure function of the members, the
// road topology and network and the members' doors, so it is rebuilt when its key or one of
// its members' doors changes and never saved.
pub(super) struct JobSupplySnapshot {
    key: JobSupplyKey,
    entries: Vec<JobSupplyEntry>,
    // The members split by `JobSupplyEntry::serves` (`ECON-44`): each is in one of the two.
    serving: JobSupplyBuckets,
    other: JobSupplyBuckets,
    // Farthest network node any workplace's trips use, measured from its bucketed centre.
    node_slack_m: f32,
    max_walk_commute_speed: f32,
    max_car_commute_speed: f32,
}

// Board hour, component generation, CCH build and metric, and lane count and revision that a
// supply snapshot was built for.
type JobSupplyKey = (u64, Option<u32>, u32, u64, usize, u64, u64);

/// One day's wage paid at a worker's daily phase (`SIM-02-G`).
#[derive(Clone, Copy, Debug)]
pub struct WagePayment {
    /// The employer.
    pub building: usize,
    /// Gross wage, before income tax.
    pub gross: f32,
    /// Income tax withheld for the treasury.
    pub income_tax: f32,
    /// Whether the treasury paid it.
    pub city_funded: bool,
}

// Ends `agent_idx`'s assignment to `work` and updates the workplace's count. O(1).
pub(super) fn release_worker(
    households: &mut [Household],
    agents: &mut AgentSystem,
    allocator: &mut BuildingAllocator,
    agent_idx: usize,
    work: usize,
) {
    let level = EducationTier::from_u8(agents.job_level[agent_idx]);
    allocator.remove_worker(work, level, agents.ill[agent_idx] > 0);
    reassign_worker(households, agents, agent_idx, usize::MAX, EducationTier::None, 0);
}

// Assigns `agent_idx` to a job of `level` in `work_building` (`usize::MAX` ends its job) and keeps its household's
// employed adults with it, as callers keep the workplaces' counts: demand and the census read
// the count between the household's hourly phases, whose recount also covers assignments that
// bypass this (`SIM-02-I`). O(1).
fn reassign_worker(
    households: &mut [Household],
    agents: &mut AgentSystem,
    agent_idx: usize,
    work_building: usize,
    level: EducationTier,
    job_lock_days: u8,
) {
    let employed = |agents: &AgentSystem| {
        age_group_can_work(agents.age_group[agent_idx])
            && agents.work_building[agent_idx] != usize::MAX
    };
    let was_employed = employed(agents);
    agents.assign_work_building(agent_idx, work_building, job_lock_days);
    agents.job_level[agent_idx] = level as u8;
    let is_employed = employed(agents);
    if was_employed != is_employed {
        count_employment(households, agents, agent_idx, is_employed);
    }
}

// Moves resident `agent_idx`, who has just gained (`employed`) or lost a job, between its
// household's employed and unemployed adults. O(1).
fn count_employment(
    households: &mut [Household],
    agents: &AgentSystem,
    agent_idx: usize,
    employed: bool,
) {
    let Some(household) = households.get_mut(agents.household_id[agent_idx]) else {
        return;
    };
    household.employed_adults = if employed {
        household.employed_adults.saturating_add(1)
    } else {
        household.employed_adults.saturating_sub(1)
    };
    if let Some(schooled) = usize::from(agents.education[agent_idx]).checked_sub(1) {
        let unemployed = &mut household.unemployed_schooled[schooled];
        *unemployed = if employed {
            unemployed.saturating_sub(1)
        } else {
            unemployed.saturating_add(1)
        };
    }
}

impl HouseholdSystem {
    /// Counts `agent_idx`, whose job goes with its workplace, out of its household's employed
    /// adults (`ECON-79`): the removal takes the workplace's own counts along and clears the
    /// assignment. Call it once, while the resident still holds the job. O(1).
    pub(crate) fn count_job_lost(&mut self, agent_idx: usize, agents: &AgentSystem) {
        if age_group_can_work(agents.age_group[agent_idx]) {
            count_employment(&mut self.households, agents, agent_idx, false);
        }
    }

    /// Test driver: ends the job of every member of household `hid`. O(members).
    #[cfg(any(test, feature = "test-support"))]
    pub fn dismiss_household_for_test(
        &mut self,
        hid: usize,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
    ) {
        let members: Vec<usize> = agents.household_members(hid).collect();
        for member in members {
            let work = agents.work_building[member];
            if work != usize::MAX {
                release_worker(&mut self.households, agents, allocator, member, work);
            }
        }
    }

    #[cfg(test)]
    pub(super) fn assign_agent_workplaces(
        &mut self,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        self.assign_agent_workplaces_with_service_funding(
            agents,
            allocator,
            transit_network,
            graph,
            &[],
            &mut ShipmentSystem::new(),
            &CityFiscalPolicy::from_runtime_tuning(&load_runtime_economy_tuning().unwrap()),
            0.0,
            420,
        );
    }

    /// The funding census (`ECON-17`) of the live city with `service_funding_by_building`,
    /// published, then job search against it: a fixture for hiring tests on a hand-built city,
    /// which run the census on the live stores as the census tests do, not as the slots
    /// copy, step and publish it (`SIM-02-I`).
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn assign_agent_workplaces_with_service_funding(
        &mut self,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        service_funding_by_building: &[ServiceFunding],
        logistics: &mut ShipmentSystem,
        fiscal_policy: &CityFiscalPolicy,
        treasury_balance: f64,
        minute_of_day: u16,
    ) {
        let catalog = load_runtime_economy_catalog()
            .unwrap_or_else(|err| panic!("could not load built-in runtime economy catalog: {err}"));
        let tuning = load_runtime_economy_tuning()
            .unwrap_or_else(|err| panic!("could not load built-in economy runtime tuning: {err}"));
        self.census_run.abandon();
        self.job_funding.refresh(
            allocator,
            &self.households,
            logistics,
            transit_network,
            graph,
            &catalog,
            &tuning,
            fiscal_policy,
            service_funding_by_building,
            treasury_balance,
            minute_of_day,
        );
        self.job_funding
            .set_published(Some(self.census_key(transit_network)));
        self.publish_funded_job_capacities(allocator);
        self.assign_agent_workplaces_from_census(
            agents,
            allocator,
            transit_network,
            graph,
            minute_of_day,
        );
    }

    /// Job search of every agent who may look now, at once, in agent order, as their hourly
    /// phases would queue it, on a board built now from the latest funding census.
    #[cfg(test)]
    pub(crate) fn assign_agent_workplaces_from_census(
        &mut self,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        minute_of_day: u16,
    ) {
        self.expire_workplace_route_cache();
        let catalog = load_runtime_economy_catalog()
            .unwrap_or_else(|err| panic!("could not load built-in runtime economy catalog: {err}"));
        let fiscal = CityFiscalPolicy::from_runtime_tuning(
            &load_runtime_economy_tuning()
                .unwrap_or_else(|err| panic!("could not load built-in runtime tuning: {err}")),
        );
        eject_inactive_work_assignments(&mut self.households, agents, allocator, &catalog);
        agents.handles.register_appended(agents.len());
        self.job_requests.clear();
        for agent_idx in 0..agents.len() {
            if job_search_due(
                agents,
                agent_idx,
                allocator.buildings.len(),
                self.households.len(),
            ) {
                self.job_requests.push(0, agents.agent_handle(agent_idx));
            }
        }
        self.job_board = Default::default();
        self.job_supply = None;
        self.serve_job_requests(
            0,
            usize::MAX,
            agents,
            allocator,
            transit_network,
            graph,
            minute_of_day,
            None,
            &fiscal,
        );
    }

    /// The ranked option buildings of agent `agent_idx`'s home key for jobs of `level`, on a board and supply built now from `catalog`: the live
    /// collection with a synthetic catalog, which the hourly search loads from the shipped
    /// file (`ECON-35`).
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn home_job_option_buildings(
        &mut self,
        agent_idx: usize,
        agents: &AgentSystem,
        allocator: &mut BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
        level: EducationTier,
    ) -> Vec<usize> {
        allocator
            .building_handles
            .register_appended(allocator.buildings.len());
        self.expire_workplace_route_cache();
        self.job_board = Default::default();
        let members = self.job_board.members_for(0, allocator, catalog).to_vec();
        self.refresh_workplace_route_cache(allocator, transit_network);
        self.workplace_network_quotes.sync(transit_network);
        self.destination_topology.refresh(transit_network, graph);
        let speeds = self
            .destination_topology
            .max_commute_speeds(transit_network, graph);
        let key = job_supply_key(
            0,
            self.destination_topology.generation(),
            transit_network,
            None,
        );
        let supply = JobSupplySnapshot::build(
            key,
            &members,
            allocator,
            transit_network,
            graph,
            &self.destination_topology,
            speeds,
            catalog,
            None,
        );
        supply.keep_targets(&mut self.workplace_network_quotes, transit_network, None);
        let key = home_job_key(agents, agent_idx, level, None);
        let (options, _, _) = build_home_job_options(
            &[key],
            &[],
            &supply,
            self.destination_topology.foot(),
            self.destination_topology.car(),
            allocator,
            transit_network,
            graph,
            catalog,
            &self.workplace_route_cache,
            &mut self.workplace_network_quotes,
            &mut self.workplace_query_shards,
            &agents.pathfind_count,
            None,
        );
        options.get(&key).map_or_else(Vec::new, |options| {
            options.options[..usize::from(options.option_count)]
                .iter()
                .map(|option| option.building_idx)
                .collect()
        })
    }

    /// Queues the job searches of the agents in hourly phase `slot` (`SIM-02-J`): first an
    /// assignment to a workplace that stopped operating, or of an agent who cannot work, ends;
    /// then an agent in a building who may look for work queues its search, once its job lock
    /// has passed, while unemployed or after unpaid days. O(phase agents).
    pub fn queue_job_requests(
        &mut self,
        phase_agents: &[AgentHandle],
        slot: u64,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
    ) {
        if phase_agents.is_empty() {
            return;
        }
        let catalog = load_runtime_economy_catalog()
            .unwrap_or_else(|err| panic!("could not load built-in runtime economy catalog: {err}"));
        for &handle in phase_agents {
            let Some(agent_idx) = agents.resolve_agent(handle) else {
                continue;
            };
            let work = agents.work_building[agent_idx];
            if work < allocator.buildings.len()
                && (!age_group_can_work(agents.age_group[agent_idx])
                    || active_work_profile(&catalog, &allocator.buildings[work]).is_none())
            {
                release_worker(&mut self.households, agents, allocator, agent_idx, work);
            }
            if job_search_due(
                agents,
                agent_idx,
                allocator.buildings.len(),
                self.households.len(),
            ) {
                self.job_requests.push(slot, handle);
            }
        }
    }

    /// One slot of the `job requests` queue (`SIM-02-J`): takes up to `quota` searches and
    /// runs them against the hour's job board. A request whose agent left is dropped. Returns
    /// the requests taken. O(1) with nothing queued; see [`Self::search_jobs`].
    #[allow(clippy::too_many_arguments)]
    pub fn serve_job_requests(
        &mut self,
        slot: u64,
        quota: usize,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        minute_of_day: u16,
        parking: Option<&ParkingSystem>,
        fiscal: &CityFiscalPolicy,
    ) -> usize {
        if self.job_requests.is_empty() {
            return 0;
        }
        let mut batch = std::mem::take(&mut self.job_batch);
        batch.clear();
        let mut taken = 0;
        while taken < quota {
            let Some((_, handle)) = self.job_requests.pop() else {
                break;
            };
            taken += 1;
            if let Some(agent_idx) = agents.resolve_agent(handle) {
                batch.push(agent_idx);
            }
        }
        if !batch.is_empty() {
            self.search_jobs(
                slot,
                &batch,
                agents,
                allocator,
                transit_network,
                graph,
                minute_of_day,
                parking,
                fiscal,
            );
        }
        self.job_batch = batch;
        self.job_queue_stats
            .record_slot(taken, self.job_requests.len());
        taken
    }

    /// Logs and resets the hour's job search work, at the hour's last slot.
    pub(super) fn close_job_hour(&mut self) {
        let queue = std::mem::take(&mut self.job_queue_stats);
        let (keys, plans, ms) = std::mem::take(&mut self.job_hour);
        let [_, secondary_keys, higher_keys] = keys;
        if queue.taken > 0 {
            debug_log!(
                debug::Channel::EconomyPhases,
                "job_requests_hour {} home_keys={} secondary_keys={secondary_keys} \
                 higher_keys={higher_keys} plans={} search_ms={:.3} board={} \
                 route_cache_entries={} network_quote_entries={}",
                queue,
                keys.iter().sum::<u32>(),
                plans,
                ms,
                self.job_board.members().len(),
                self.workplace_route_cache.len(),
                self.workplace_network_quotes.len()
            );
        }
    }

    /// Prepares what the first job search after loading would for the network's current
    /// revision (`SIM-02-K`): the network-leg storage and one route scratch per worker of the
    /// current pool, as [`Self::serve_job_requests`] sizes them. Neither changes a result:
    /// legs are exact under one revision and the scratch only memoizes storage. O(lanes) per
    /// scratch on a new revision, O(1) otherwise.
    pub fn prepare_job_search_scratch(
        &mut self,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        self.workplace_network_quotes.sync(transit_network);
        let shards = &mut self.workplace_query_shards;
        crate::thread_pools::install(|| {
            shards.resize_with(rayon::current_num_threads(), WorkplaceQueryShard::default);
            shards
                .par_iter_mut()
                .for_each(|shard| shard.query.prepare(transit_network, graph))
        });
    }

    /// Whether [`Self::prepare_job_search_scratch`] left its storage current for `network`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn job_search_scratch_prepared_for_test(&self, network: &TransitNetwork) -> bool {
        self.workplace_network_quotes.synced_for_test(network)
            && !self.workplace_query_shards.is_empty()
            && self
                .workplace_query_shards
                .iter()
                .all(|shard| shard.query.prepared_for_test(network, false))
    }

    /// Drops the job search's scratch and network-leg storage, as before the first search.
    #[cfg(any(test, feature = "test-support"))]
    pub fn discard_job_search_scratch_for_test(&mut self) {
        self.workplace_network_quotes = Default::default();
        self.workplace_query_shards.clear();
        self.job_targets = Default::default();
    }

    /// Route targets of the job boards kept and still to search (`PERF-47`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn job_target_counts_for_test(&self) -> (usize, usize) {
        let quotes = &self.workplace_network_quotes;
        (quotes.targets_for_test(), quotes.unsearched_targets())
    }

    // The searches of `batch`, agents in queue order: each eligible agent's best options from
    // its home, ranked as before, against the hour's job board with live funded jobs and
    // workers; homes shared within the batch are searched once. Plans apply resident workers
    // with a job at home first, then in agent order, against live slot counts; a searcher who
    // keeps its job is locked again. O(batch homes × scanned workplaces) plus a board built at
    // the hour's first search, O(B) on Rayon, and its network side after a road change.
    #[allow(clippy::too_many_arguments)]
    fn search_jobs(
        &mut self,
        slot: u64,
        batch: &[usize],
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        minute_of_day: u16,
        parking: Option<&ParkingSystem>,
        fiscal: &CityFiscalPolicy,
    ) {
        let start = Instant::now();
        let catalog = load_runtime_economy_catalog()
            .unwrap_or_else(|err| panic!("could not load built-in runtime economy catalog: {err}"));
        let tuning = load_runtime_economy_tuning()
            .unwrap_or_else(|err| panic!("could not load built-in economy runtime tuning: {err}"));
        let target_days = household_demand_profile(&catalog).stock_target_days;
        allocator
            .building_handles
            .register_appended(allocator.buildings.len());
        let hour = slot / SLOTS_PER_HOUR;
        if self
            .job_board
            .members_for(hour, allocator, &catalog)
            .is_empty()
        {
            // No open job: every employed searcher keeps its job under a new lock.
            relock_settled_workers(
                agents,
                batch,
                allocator.buildings.len(),
                self.households.len(),
                &[],
            );
            return;
        }
        let (mut home_option_keys, current_job_keys) = collect_home_job_option_keys(
            agents,
            batch,
            allocator.buildings.len(),
            self.households.len(),
            parking,
        );
        if home_option_keys.is_empty() && current_job_keys.is_empty() {
            return;
        }
        self.refresh_workplace_route_cache(allocator, transit_network);
        self.workplace_network_quotes.sync(transit_network);
        self.destination_topology.refresh(transit_network, graph);
        let key = job_supply_key(
            hour,
            self.destination_topology.generation(),
            transit_network,
            parking,
        );
        if self
            .job_supply
            .as_ref()
            .is_none_or(|supply| supply.key != key || !supply.entries_current(allocator, &catalog))
        {
            let speeds = self
                .destination_topology
                .max_commute_speeds(transit_network, graph);
            let supply = JobSupplySnapshot::build(
                key,
                self.job_board.members(),
                allocator,
                transit_network,
                graph,
                &self.destination_topology,
                speeds,
                &catalog,
                parking,
            );
            supply.keep_targets(&mut self.workplace_network_quotes, transit_network, parking);
            self.job_supply = Some(supply);
        }
        let job_supply = self.job_supply.take().unwrap();
        if job_supply.entries.is_empty() {
            self.job_supply = Some(job_supply);
            relock_settled_workers(
                agents,
                batch,
                allocator.buildings.len(),
                self.households.len(),
                &[],
            );
            return;
        }
        // A level with no open job in the city makes no key while another level has one; with every
        // job of the board filled since, the keys without schooling are searched as ever.
        let mut open = job_supply.open_jobs_by_level(allocator, &catalog);
        if open == [0; EDUCATION_TIERS] {
            open[EducationTier::None as usize] = 1;
        }
        home_option_keys.retain(|key| open[key.level as usize] > 0);
        let (home_job_options, current_job_options, new_route_entries) = build_home_job_options(
            &home_option_keys,
            &current_job_keys,
            &job_supply,
            self.destination_topology.foot(),
            self.destination_topology.car(),
            allocator,
            transit_network,
            graph,
            &catalog,
            &self.workplace_route_cache,
            &mut self.workplace_network_quotes,
            &mut self.workplace_query_shards,
            &agents.pathfind_count,
            parking,
        );
        self.job_supply = Some(job_supply);
        // Reserve the completed batch before ordered insertion; no per-quote growth.
        self.workplace_route_cache.reserve(new_route_entries.len());
        for (key, result) in new_route_entries {
            if self.workplace_route_cache.insert(key, result).is_none() {
                self.workplace_route_cache_order
                    .push_back((self.workplace_route_cache_pass, key));
            }
        }
        let carry = CarryTerms {
            essentials: HouseholdEssentials::new(&catalog, &tuning, fiscal.household_vat_rate),
            fiscal,
        };
        let mut plans: Vec<_> = crate::thread_pools::install(|| {
            batch
                .par_iter()
                .filter_map(|&agent_idx| {
                    plan_agent_workplace(
                        agent_idx,
                        agents,
                        &allocator.buildings,
                        carry,
                        &catalog,
                        &tuning,
                        target_days,
                        &self.households,
                        &home_job_options,
                        &current_job_options,
                        parking,
                    )
                })
                .collect()
        });
        // Resolve resident workers first when their best available job is at home.
        plans.sort_unstable_by_key(|plan| {
            (
                plan.choices[0].building_idx != agents.home_building[plan.agent_idx],
                plan.agent_idx,
            )
        });
        let mut planned_agents: Vec<usize> = plans.iter().map(|plan| plan.agent_idx).collect();
        planned_agents.sort_unstable();
        let plan_count = plans.len();
        for plan in plans {
            apply_workplace_plan(plan, &mut self.households, agents, allocator, &catalog);
        }
        relock_settled_workers(
            agents,
            batch,
            allocator.buildings.len(),
            self.households.len(),
            &planned_agents,
        );
        let (keys, plan_total, ms) = &mut self.job_hour;
        for key in &home_option_keys {
            keys[key.level as usize] += 1;
        }
        *plan_total += plan_count as u32;
        *ms += start.elapsed().as_secs_f64() * 1000.0;
        debug_log!(
            debug::Channel::EconomyWorkplace,
            "workplace_assignment_detail minute={} batch={} home_keys={} current_keys={} plans={} total_ms={:.3}",
            minute_of_day,
            batch.len(),
            home_option_keys.len(),
            current_job_keys.len(),
            plan_count,
            start.elapsed().as_secs_f64() * 1000.0,
        );
    }

    /// Lets go the workers a power plant's funding no longer covers. Buildings of other kinds keep
    /// theirs.
    pub fn enforce_service_funding_staffing(
        &mut self,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        service_funding_by_building: &[ServiceFunding],
    ) {
        if service_funding_by_building.is_empty() {
            return;
        }
        let catalog = load_runtime_economy_catalog()
            .unwrap_or_else(|err| panic!("could not load built-in runtime economy catalog: {err}"));
        // The activity floor stays as the hour pass set it: production at each building's phase
        // reads it until the next hour, and a load restores it.
        // Main-thread funding changes reach here outside any pool (CODE-17).
        let funded_capacity_by_building: Vec<Option<u32>> = crate::thread_pools::install(|| {
            allocator
                .buildings
                .par_iter()
                .enumerate()
                .map(|(building_idx, building)| {
                    let profile = active_work_profile(&catalog, building)?;
                    if profile.utility_service.as_deref() != Some(UTILITY_SERVICE_POWER) {
                        return None;
                    }
                    // The same fiscal ceiling the funding census advertises to hiring (`ECON-17`).
                    let capacity = physical_worker_capacity_for_profile(building, profile);
                    Some(service_funded_worker_capacity(
                        capacity,
                        service_funding_by_building
                            .get(building_idx)
                            .copied()
                            .unwrap_or_default(),
                    ))
                })
                .collect()
        });
        enforce_worker_capacities(
            &mut self.households,
            agents,
            allocator,
            &funded_capacity_by_building,
        );
    }

    /// Pays wages into each employed agent's household budget.
    #[cfg(test)]
    pub(super) fn pay_daily_wages(
        &mut self,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        income_tax_rate: f32,
        treasury_balance: &mut f64,
    ) -> f32 {
        let empty_logistics = ShipmentSystem::new();
        self.pay_funded_daily_wages(
            agents,
            allocator,
            income_tax_rate,
            treasury_balance,
            &empty_logistics,
        )
    }

    /// Every worker's daily wage at once, in agent order, as their daily phases would pay it
    /// within one fresh window of each workplace.
    #[cfg(test)]
    pub(crate) fn pay_funded_daily_wages(
        &mut self,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        income_tax_rate: f32,
        treasury_balance: &mut f64,
        _logistics: &ShipmentSystem,
    ) -> f32 {
        let catalog = load_runtime_economy_catalog()
            .unwrap_or_else(|err| panic!("could not load built-in runtime economy catalog: {err}"));
        let tuning = load_runtime_economy_tuning()
            .unwrap_or_else(|err| panic!("could not load built-in economy runtime tuning: {err}"));
        self.publish_funded_job_capacities(allocator);
        for building in &mut allocator.buildings {
            building.paid_workers_in_window = 0;
        }
        self.ensure_daily_ledger_len();
        self.day_totals.city_service_wages = Default::default();
        let mut income_tax = 0.0;
        for agent_idx in 0..agents.len() {
            if let Some(payment) = self.pay_agent_daily_wage(
                agent_idx,
                agents,
                allocator,
                &catalog,
                tuning.owa_distress_liquidation_multiplier,
                income_tax_rate,
                treasury_balance,
            ) {
                income_tax += payment.income_tax;
            }
        }
        self.last_day_totals.city_service_wages = self.day_totals.city_service_wages;
        income_tax
    }

    /// Copies the latest census's funded jobs and activity onto the buildings, where wages at
    /// each worker's daily phase and the activity floor at each building's hourly phase read
    /// them until the next census (`SIM-02-G`, `SIM-02-I`). O(buildings).
    pub(super) fn publish_funded_job_capacities(&self, allocator: &mut BuildingAllocator) {
        let capacities = &self.job_funding.capacities;
        let activities = self.job_funding.activities();
        crate::thread_pools::install(|| {
            allocator
                .buildings
                .par_iter_mut()
                .enumerate()
                .for_each(|(building_idx, building)| {
                    building.funded_job_capacity =
                        capacities.get(building_idx).copied().unwrap_or(0);
                    building.funded_activity = activities.get(building_idx).copied().unwrap_or(0.0);
                })
        });
    }

    /// Settles agent `agent_idx`'s workday at its daily phase (`SIM-02-G`, `ECON-17`). An
    /// assignment to a workplace that no longer operates, or of an agent who cannot work, ends.
    /// A store, school or work area above its funded staff releases a worker once its funded jobs have
    /// been paid in the window. Otherwise the worker is
    /// paid one day's wage while the workplace has paid fewer than its funded jobs in its own
    /// 24-hour window: a short private employer first sells output at distress price, and a
    /// worker left unpaid on `JOB_UNPAID_ABANDON_DAYS` days in a row quits. Wages never push a
    /// private budget negative. Returns the wage paid. O(output ports).
    #[allow(clippy::too_many_arguments)]
    pub fn pay_agent_daily_wage(
        &mut self,
        agent_idx: usize,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
        liquidation_multiplier: f32,
        income_tax_rate: f32,
        treasury_balance: &mut f64,
    ) -> Option<WagePayment> {
        let work = agents.work_building[agent_idx];
        if work >= allocator.buildings.len() {
            return None;
        }
        let profile = if age_group_can_work(agents.age_group[agent_idx]) {
            active_work_profile(catalog, &allocator.buildings[work])
        } else {
            None
        };
        let Some(profile) = profile else {
            release_worker(&mut self.households, agents, allocator, agent_idx, work);
            return None;
        };
        let building = &allocator.buildings[work];
        let capacity = building
            .funded_job_capacity
            .min(physical_worker_capacity_for_profile(building, profile));
        // Like the midnight shedding, the first workers keep the funded jobs: once the window
        // has paid them, an overstaffed store, school, hospital or work area releases the rest.
        if (matches!(
            profile.kind,
            EconomyProfileRuntimeKind::ServiceStore
                | EconomyProfileRuntimeKind::School
                | EconomyProfileRuntimeKind::Hospital
        ) || profile_kind_uses_explicit_work_area(profile.kind))
            && building.worker_count > capacity
            && building.paid_workers_in_window >= capacity
        {
            release_worker(&mut self.households, agents, allocator, agent_idx, work);
            agents.consecutive_unpaid_days[agent_idx] = 0;
            return None;
        }
        let household_id = agents.household_id[agent_idx];
        let wage = profile.daily_wage(EducationTier::from_u8(agents.job_level[agent_idx]));
        if household_id >= self.households.len() || wage <= 0.0 {
            return None;
        }
        self.ensure_daily_ledger_len();
        let power_plant = profile.utility_service.as_deref() == Some(UTILITY_SERVICE_POWER);
        let city_funded = allocator.is_city_service_building(building);
        let within_paid_capacity = building.paid_workers_in_window < capacity;
        let building = &mut allocator.buildings[work];
        if within_paid_capacity && !city_funded && building.operating_budget < wage {
            // Outside the logistics hour no shipment holds unloaded source stock.
            liquidate_outputs_until_budget(
                work,
                building,
                catalog,
                &[],
                catalog.resource_count(),
                liquidation_multiplier,
                wage,
            );
        }
        if !within_paid_capacity || (!city_funded && building.operating_budget < wage) {
            if within_paid_capacity {
                building.unpaid_cash_wages_in_window =
                    building.unpaid_cash_wages_in_window.saturating_add(1);
            }
            let unpaid = &mut agents.consecutive_unpaid_days[agent_idx];
            *unpaid = unpaid.saturating_add(1);
            if *unpaid >= JOB_UNPAID_ABANDON_DAYS {
                release_worker(&mut self.households, agents, allocator, agent_idx, work);
                debug_log!(
                    "economy",
                    "agent_idx={} fired self from insolvent building={} due to consecutive unpaid days",
                    agent_idx,
                    work
                );
            }
            return None;
        }
        let income_tax = tax_amount(wage, income_tax_rate);
        let net_wage = wage - income_tax;
        if city_funded {
            *treasury_balance -= f64::from(wage);
            self.day_totals.city_service_wages.total += wage;
            if power_plant {
                self.day_totals.city_service_wages.power += wage;
            }
        } else {
            building.operating_budget -= wage;
            self.day_totals.private_payroll += f64::from(wage);
        }
        building.paid_workers_in_window = building.paid_workers_in_window.saturating_add(1);
        self.households[household_id].budget += net_wage;
        let ledger = &mut self.daily_ledgers[household_id];
        ledger.wage_income += net_wage;
        ledger.paid_workers = ledger.paid_workers.saturating_add(1);
        agents.consecutive_unpaid_days[agent_idx] = 0;
        Some(WagePayment {
            building: work,
            gross: wage,
            income_tax,
            city_funded,
        })
    }

    // Job searches repeat for a worker only after a multi-day lock, so a commute priced a day
    // ago is rarely asked again. Expiring each quote a day after it was added bounds the cache
    // to one day's searches (it grew to 7.4M entries at 30k by day 15 without a limit) and
    // keeps the daily pricing cadence without a midnight clear (`SIM-02-G`). O(expired).
    pub(super) fn expire_workplace_route_cache(&mut self) {
        self.workplace_route_cache_pass = self.workplace_route_cache_pass.wrapping_add(1);
        while let Some(&(pass, key)) = self.workplace_route_cache_order.front() {
            if self.workplace_route_cache_pass.wrapping_sub(pass) < WORKPLACE_QUOTE_PASSES {
                break;
            }
            self.workplace_route_cache_order.pop_front();
            self.workplace_route_cache.remove(&key);
        }
    }

    fn refresh_workplace_route_cache(
        &mut self,
        allocator: &BuildingAllocator,
        transit_network: &TransitNetwork,
    ) {
        let building_revision = allocator.building_ref_revision();
        let entrance_revision = allocator.entrance_ref_revision();
        let cch_generation = transit_network.cch_graph.build_generation;
        if self.workplace_route_cache_building_revision != building_revision
            || self.workplace_route_cache_entrance_revision != entrance_revision
            || self.workplace_route_cache_cch_generation != cch_generation
        {
            self.workplace_route_cache.clear();
            self.workplace_route_cache_order.clear();
            self.workplace_route_cache_building_revision = building_revision;
            self.workplace_route_cache_entrance_revision = entrance_revision;
            self.workplace_route_cache_cch_generation = cch_generation;
        }
    }
}

struct JobAssignmentPlan {
    agent_idx: usize,
    old_job: usize,
    choice_count: u8,
    choices: [JobChoice; JOB_SEARCH_CANDIDATES],
    income_pressure: f32,
    stock_pressure: f32,
}

#[allow(clippy::too_many_arguments)]
fn plan_agent_workplace(
    i: usize,
    agents: &AgentSystem,
    buildings: &[Building],
    carry: CarryTerms,
    catalog: &RuntimeEconomyCatalog,
    tuning: &RuntimeEconomyTuning,
    target_days: f32,
    households: &[Household],
    home_job_options: &BTreeMap<HomeJobOptionsKey, HomeJobOptions>,
    current_job_options: &BTreeMap<CurrentJobOptionKey, HomeJobOption>,
    parking: Option<&ParkingSystem>,
) -> Option<JobAssignmentPlan> {
    if agents.transit[i] != TRANSIT_IN_BUILDING {
        return None;
    }
    if !age_group_can_work(agents.age_group[i]) {
        return None;
    }

    let building_count = buildings.len();
    let home_idx = agents.home_building[i];
    if home_idx == usize::MAX || home_idx >= building_count {
        return None;
    }

    let hid = agents.household_id[i];
    if hid == usize::MAX || hid >= households.len() {
        return None;
    }

    let household = &households[hid];
    let old_job = agents.work_building[i];
    let can_switch = old_job == usize::MAX
        || old_job >= building_count
        || agents.job_lock_until_day[i] <= agents.settlement_days
        || agents.consecutive_unpaid_days[i] >= JOB_UNPAID_ABANDON_DAYS;
    if !can_switch {
        return None;
    }

    // One list of options for each level it may take: from its own job's up to its schooling.
    let employed = old_job < building_count;
    let job_level = EducationTier::from_u8(agents.job_level[i]);
    let home_key = home_job_key(agents, i, job_level, parking);
    let lists: [&[HomeJobOption]; EDUCATION_TIERS] = EducationTier::ALL.map(|level| {
        levels_sought(agents, i, building_count)
            .contains(&level)
            .then(|| home_job_options.get(&HomeJobOptionsKey { level, ..home_key }))
            .flatten()
            .map_or(&[][..], |list| &list.options[..usize::from(list.option_count)])
    });
    let options = || {
        EducationTier::ALL
            .into_iter()
            .zip(lists)
            .flat_map(|(level, list)| list.iter().map(move |option| (level, option)))
    };
    options().next()?;
    let is_current =
        |level, option: &HomeJobOption| option.building_idx == old_job && level == job_level;

    let income_pressure = household_income_pressure(catalog, tuning, household);
    let stock_pressure =
        (1.0 - (household.stock_days / target_days.max(0.1)).clamp(0.0, 1.0)).clamp(0.0, 1.0);

    // `ECON-23`: a job that cannot carry the household gives way to one that can. Below, an
    // adult on a carrying job never takes one that cannot; an adult on one that cannot moves
    // whatever its savings or commute once a carrying job is open; an adult without a job takes
    // a carrying job first and otherwise, as without this rule, the best it has.
    let unpaid_days = agents.consecutive_unpaid_days[i];
    let own_wage = buildings
        .get(old_job)
        .and_then(|work| active_work_profile(catalog, work))
        .map(|profile| profile.daily_wage(job_level));
    let required_net_wage = carry.required_net_wage(
        household,
        buildings[home_idx].level,
        own_wage.filter(|_| unpaid_days == 0).unwrap_or(0.0),
        employed,
    );
    let carries = |wage: f32| carry.net_wage(wage) >= required_net_wage;
    let current_carries = unpaid_days < JOB_UNPAID_ABANDON_DAYS && own_wage.is_some_and(carries);
    let must_move = employed
        && !current_carries
        && options()
            .any(|(level, option)| !is_current(level, option) && carries(option.daily_wage));
    // `ECON-35`, below `ECON-23`: a job of a higher level that its schooling allows, its own
    // workplace's included, is taken whatever its savings or commute and whether or not it
    // serves households. Levels only rise, so such moves do not cycle.
    let must_rise = employed
        && !must_move
        && options().any(|(level, option)| {
            level > job_level && (!current_carries || carries(option.daily_wage))
        });
    // `ECON-44`, below both: an adult on a paid job that serves households keeps to such
    // jobs; any other employed adult moves to one whatever its savings or commute.
    let current_serves = unpaid_days < JOB_UNPAID_ABANDON_DAYS
        && buildings
            .get(old_job)
            .is_some_and(|work| building_serves_households(catalog, work));
    let must_serve = employed
        && !must_move
        && !must_rise
        && !current_serves
        && options().any(|(level, option)| {
            option.serves
                && !is_current(level, option)
                && (!current_carries || carries(option.daily_wage))
        });

    let mut choices = [EMPTY_JOB_CHOICE; JOB_SEARCH_CANDIDATES];
    let mut choice_count = 0usize;
    let mut current_job_score = if old_job < building_count
        && agents.consecutive_unpaid_days[i] < JOB_UNPAID_ABANDON_DAYS
    {
        current_job_options.get(&(home_key, old_job)).map(|option| {
            W_INCOME * income_pressure + W_STOCK * stock_pressure + W_JOB * 1.0
                - W_COMMUTE * option.commute_penalty
        })
    } else {
        None
    };
    for (level, option) in options() {
        let candidate = option.building_idx;
        let score = W_INCOME * income_pressure + W_STOCK * stock_pressure + W_JOB * 1.0
            - W_COMMUTE * option.commute_penalty;
        let option_carries = carries(option.daily_wage);
        if is_current(level, option) {
            current_job_score = Some(score);
        } else if !employed
            || (must_move && option_carries)
            || (!must_move
                && (option_carries || !current_carries)
                && if must_rise {
                    level > job_level
                } else if must_serve {
                    option.serves
                } else {
                    (option.serves || !current_serves) && score >= GO_TO_WORK_THRESHOLD
                })
        {
            // Demand counts unemployed adults as the first available labor supply.
            // Savings must not make those adults refuse every funded, reachable offer;
            // income/stock pressure still controls voluntary switches from an existing job.
            insert_job_choice(
                &mut choices,
                &mut choice_count,
                JobChoice {
                    building_idx: candidate,
                    carries: option_carries,
                    level,
                    serves: option.serves,
                    empty: !employed && option.open_slots == option.effective_capacity,
                    score,
                },
            );
        }
    }

    if choice_count == 0 {
        return None;
    }
    if !must_move
        && !must_rise
        && !must_serve
        && current_job_score.is_some_and(|score| score >= choices[0].score)
    {
        return None;
    }

    Some(JobAssignmentPlan {
        agent_idx: i,
        old_job,
        choice_count: choice_count as u8,
        choices,
        income_pressure,
        stock_pressure,
    })
}

// Lock length for `agent_idx` at `work_building`: a deterministic spread over
// `JOB_LOCK_MIN_DAYS..=JOB_LOCK_MAX_DAYS`, not a random draw.
fn job_lock_days(agent_idx: usize, work_building: usize) -> u8 {
    let mut hash = (agent_idx as u64) ^ (work_building as u64).rotate_left(32);
    hash = (hash ^ (hash >> 33)).wrapping_mul(0xff51_afd7_ed55_8ccd);
    hash ^= hash >> 33;
    let span = u64::from(JOB_LOCK_MAX_DAYS - JOB_LOCK_MIN_DAYS + 1);
    JOB_LOCK_MIN_DAYS + (hash % span) as u8
}

// Employed workers of `batch` who searched and had no better job keep it under a new lock, so
// they do not repeat the same search every hour. `planned_agents` (sorted) found a better job;
// if it was full they stay unlocked and search again at their next phase. Workers leaving an
// unpaid job are never locked. Same eligibility as `job_search_due`. O(batch log batch).
fn relock_settled_workers(
    agents: &mut AgentSystem,
    batch: &[usize],
    building_count: usize,
    household_count: usize,
    planned_agents: &[usize],
) {
    let today = agents.settlement_days;
    for &i in batch {
        let work = agents.work_building[i];
        if agents.job_lock_until_day[i] <= today
            && work < building_count
            && agents.transit[i] == TRANSIT_IN_BUILDING
            && age_group_can_work(agents.age_group[i])
            && agents.home_building[i] < building_count
            && agents.household_id[i] < household_count
            && agents.consecutive_unpaid_days[i] < JOB_UNPAID_ABANDON_DAYS
            && planned_agents.binary_search(&i).is_err()
        {
            agents.job_lock_until_day[i] = today + u32::from(job_lock_days(i, work));
        }
    }
}

fn insert_job_choice(
    choices: &mut [JobChoice; JOB_SEARCH_CANDIDATES],
    choice_count: &mut usize,
    choice: JobChoice,
) {
    let len = (*choice_count).min(JOB_SEARCH_CANDIDATES);
    let mut insert_at = 0;
    let rank = |choice: &JobChoice| {
        (choice.carries, choice.level, choice.serves, choice.empty, choice.score)
    };
    while insert_at < len && rank(&choices[insert_at]) >= rank(&choice) {
        insert_at += 1;
    }
    if len == JOB_SEARCH_CANDIDATES && insert_at == len {
        return;
    }

    let new_len = if len < JOB_SEARCH_CANDIDATES {
        *choice_count = len + 1;
        len + 1
    } else {
        len
    };
    for idx in (insert_at + 1..new_len).rev() {
        choices[idx] = choices[idx - 1];
    }
    choices[insert_at] = choice;
}

fn apply_workplace_plan(
    plan: JobAssignmentPlan,
    households: &mut [Household],
    agents: &mut AgentSystem,
    allocator: &mut BuildingAllocator,
    catalog: &RuntimeEconomyCatalog,
) {
    if plan.agent_idx >= agents.len()
        || agents.transit[plan.agent_idx] != TRANSIT_IN_BUILDING
        || !age_group_can_work(agents.age_group[plan.agent_idx])
        || agents.work_building[plan.agent_idx] != plan.old_job
    {
        return;
    }

    let can_switch = plan.old_job == usize::MAX
        || plan.old_job >= allocator.buildings.len()
        || agents.job_lock_until_day[plan.agent_idx] <= agents.settlement_days
        || agents.consecutive_unpaid_days[plan.agent_idx] >= JOB_UNPAID_ABANDON_DAYS;
    if !can_switch {
        return;
    }

    for choice in plan
        .choices
        .iter()
        .take(usize::from(plan.choice_count))
        .copied()
    {
        let job = choice.building_idx;
        if job >= allocator.buildings.len() {
            continue;
        }
        let building = &allocator.buildings[job];
        if building.is_deserted
            || building.broken
            || building.economy_broken
            || building.is_under_construction()
        {
            continue;
        }
        let Some(economy_profile) =
            catalog.profile_by_runtime_id(building.economy_profile_runtime_id)
        else {
            continue;
        };
        if !building_offers_work(building, economy_profile) {
            continue;
        }

        // Funded jobs from the workplace's own row, which moves with it (`SIM-02-J`).
        let free = building.free_jobs_by_level(economy_profile, building.funded_job_capacity);
        if free[choice.level as usize] == 0 {
            continue;
        }

        let ill = agents.ill[plan.agent_idx] > 0;
        if plan.old_job < allocator.buildings.len() {
            let old_level = EducationTier::from_u8(agents.job_level[plan.agent_idx]);
            allocator.remove_worker(plan.old_job, old_level, ill);
        }
        allocator.add_worker(job, choice.level, ill);
        let lock_days = job_lock_days(plan.agent_idx, job);
        reassign_worker(households, agents, plan.agent_idx, job, choice.level, lock_days);
        debug_log!(
            "economy",
            "agent_idx={} accepted job building={} zone={:?} score={:.2} income_pressure={:.2} stock_pressure={:.2}",
            plan.agent_idx,
            job,
            allocator.buildings[job].zone_type,
            choice.score,
            plan.income_pressure,
            plan.stock_pressure
        );
        return;
    }
}

#[cfg(test)]
fn eject_inactive_work_assignments(
    households: &mut [Household],
    agents: &mut AgentSystem,
    allocator: &mut BuildingAllocator,
    catalog: &RuntimeEconomyCatalog,
) {
    let ejected_agents: Vec<_> = (0..agents.len())
        .into_par_iter()
        .filter(|&i| {
            let work = agents.work_building[i];
            if work >= allocator.buildings.len() {
                return false;
            }
            if !age_group_can_work(agents.age_group[i]) {
                return true;
            }
            active_work_profile(catalog, &allocator.buildings[work]).is_none()
        })
        .collect();
    for i in ejected_agents {
        let work = agents.work_building[i];
        release_worker(households, agents, allocator, i, work);
    }
}

fn enforce_worker_capacities(
    households: &mut [Household],
    agents: &mut AgentSystem,
    allocator: &mut BuildingAllocator,
    active_capacity_by_building: &[Option<u32>],
) {
    if active_capacity_by_building
        .iter()
        .all(|capacity| capacity.is_none())
    {
        return;
    }

    let mut kept_workers_by_building = vec![0u32; allocator.buildings.len()];
    // Keep lower agent IDs first when workers compete for a limited capacity.
    for agent_idx in 0..agents.len() {
        let work = agents.work_building[agent_idx];
        let Some(active_capacity) = active_capacity_by_building.get(work).copied().flatten() else {
            continue;
        };
        if !age_group_can_work(agents.age_group[agent_idx]) {
            continue;
        }
        let kept_workers = &mut kept_workers_by_building[work];
        if *kept_workers < active_capacity {
            *kept_workers = kept_workers.saturating_add(1);
            continue;
        }
        let level = EducationTier::from_u8(agents.job_level[agent_idx]);
        allocator.leave_job_level(work, level, agents.ill[agent_idx] > 0);
        reassign_worker(households, agents, agent_idx, usize::MAX, EducationTier::None, 0);
        agents.consecutive_unpaid_days[agent_idx] = 0;
    }

    // Publishing one count per building is cheaper than another Rayon dispatch after the
    // ordered retention pass (matched staffing benchmark); capacity evaluation stays parallel.
    for (index, (capacity, kept_workers)) in active_capacity_by_building
        .iter()
        .zip(kept_workers_by_building)
        .enumerate()
    {
        if capacity.is_some() {
            allocator.set_worker_count(index, kept_workers);
        }
    }
}

/// Returns the recipe of a live workplace eligible to pay its assigned employees.
pub(super) fn active_work_profile<'a>(
    catalog: &'a RuntimeEconomyCatalog,
    building: &Building,
) -> Option<&'a EconomyProfileRuntime> {
    if building.broken
        || building.economy_broken
        || building.is_deserted
        || building.is_under_construction()
        || building.edge_idx == usize::MAX
    {
        return None;
    }
    let profile = catalog.profile_by_runtime_id(building.economy_profile_runtime_id)?;
    if profile.worker_capacity == 0 || !building_offers_work(building, profile) {
        return None;
    }
    Some(profile)
}

fn household_income_pressure(
    catalog: &RuntimeEconomyCatalog,
    tuning: &RuntimeEconomyTuning,
    household: &Household,
) -> f32 {
    let profile = household_demand_profile(catalog);
    let target_days = profile.stock_target_days;

    let members = household.member_count.max(1) as f32;
    let household_supply_resource = household_supply_resource_runtime_id(catalog);
    let daily_supply_cost =
        members * household.consumption_rate.max(0.0) * household_supply_unit_price(catalog);
    let daily_service_cost = members
        * demand_sink_cash_cost_per_resident_excluding_resource(catalog, household_supply_resource);
    let daily_utility_cost =
        super::metrics::household_daily_utility_allowance(catalog, tuning, members);
    let reserve_target =
        (daily_supply_cost + daily_service_cost + daily_utility_cost) * target_days;
    (1.0 - ((household.budget - household.power_arrears.total()) / reserve_target.max(1.0))
        .clamp(0.0, 1.0))
    .clamp(0.0, 1.0)
}

fn normalized_commute_penalty_seconds(commute_seconds: f32) -> f32 {
    (commute_seconds / COMMUTE_PENALTY_MAX_SECONDS).clamp(0.0, 1.0)
}

fn building_offers_work(building: &Building, profile: &EconomyProfileRuntime) -> bool {
    matches!(
        building.zone_type,
        ZoneType::Commercial | ZoneType::Industrial
    ) || matches!(
        profile.kind,
        EconomyProfileRuntimeKind::FieldProducer
            | EconomyProfileRuntimeKind::Extractor
            | EconomyProfileRuntimeKind::UtilityProducer
            | EconomyProfileRuntimeKind::UtilityProcessor
            | EconomyProfileRuntimeKind::Cemetery
            | EconomyProfileRuntimeKind::School
            | EconomyProfileRuntimeKind::Hospital
    ) || profile.runs_placed(building.zone_type)
}

// Whether a workplace's customers are the city's households (`ECON-44`): a store, a service store
// that sells to them rather than to businesses, a city utility, a cemetery, a school or a
// hospital. O(1).
fn serves_households(catalog: &RuntimeEconomyCatalog, profile: &EconomyProfileRuntime) -> bool {
    match profile.kind {
        EconomyProfileRuntimeKind::Store => true,
        EconomyProfileRuntimeKind::ServiceStore => !catalog.is_office(profile),
        // City utilities; without this line they rank with the other workplaces.
        EconomyProfileRuntimeKind::UtilityProducer | EconomyProfileRuntimeKind::UtilityProcessor => true,
        // Funded by the city as they are, staffed whatever the town's size (`ECON-74`, `ECON-78`,
        // `CIV-04`).
        EconomyProfileRuntimeKind::Cemetery
        | EconomyProfileRuntimeKind::School
        | EconomyProfileRuntimeKind::Hospital => true,
        _ => false,
    }
}

fn building_serves_households(catalog: &RuntimeEconomyCatalog, building: &Building) -> bool {
    catalog
        .profile_by_runtime_id(building.economy_profile_runtime_id)
        .is_some_and(|profile| serves_households(catalog, profile))
}

// A workplace's open funded jobs now, from its own row: the funded jobs the last census
// copied onto it less its workers, and how many of them each level has free at which wage
// (`ECON-35`), lowest level first.
#[derive(Clone, Copy)]
pub(super) struct OpenJob {
    pub(super) free: [u32; EDUCATION_TIERS],
    daily_wages: [f32; EDUCATION_TIERS],
    effective_capacity: u32,
    open_slots: u32,
}

// Building `idx`'s open jobs, if it is an operational workplace with funded jobs left. Reads only
// the building's own row, so a board member's live state is checked by handle. O(1).
pub(super) fn open_job(
    allocator: &BuildingAllocator,
    catalog: &RuntimeEconomyCatalog,
    idx: usize,
) -> Option<OpenJob> {
    let building = &allocator.buildings[idx];
    if building.broken
        || building.economy_broken
        || building.is_deserted
        || building.is_under_construction()
        || building.edge_idx == usize::MAX
    {
        return None;
    }
    let profile = catalog.profile_by_runtime_id(building.economy_profile_runtime_id)?;
    if !building_offers_work(building, profile) {
        return None;
    }
    let effective_capacity = building.funded_job_capacity;
    let open_slots = effective_capacity.saturating_sub(building.worker_count);
    (open_slots > 0).then(|| OpenJob {
        free: building.free_jobs_by_level(profile, effective_capacity),
        daily_wages: EducationTier::ALL.map(|level| profile.daily_wage(level)),
        effective_capacity,
        open_slots,
    })
}

fn job_supply_key(hour: u64, components: Option<u32>, network: &TransitNetwork, parking: Option<&ParkingSystem>) -> JobSupplyKey {
    (
        hour,
        components,
        network.cch_graph.build_generation,
        network.cch_graph.metric_revision,
        network.lane_system.lanes.len(),
        network.lane_system.revision(),
        parking.map_or(0, ParkingSystem::candidate_revision),
    )
}

// Whether agent `i` may look for work now: in a building, of working age, housed in a
// household, and unemployed, past its job lock or unpaid for too long. O(1).
fn job_search_due(
    agents: &AgentSystem,
    i: usize,
    building_count: usize,
    household_count: usize,
) -> bool {
    if agents.transit[i] != TRANSIT_IN_BUILDING || !age_group_can_work(agents.age_group[i]) {
        return false;
    }
    if agents.home_building[i] >= building_count || agents.household_id[i] >= household_count {
        return false;
    }
    let old_job = agents.work_building[i];
    old_job == usize::MAX
        || old_job >= building_count
        || agents.job_lock_until_day[i] <= agents.settlement_days
        || agents.consecutive_unpaid_days[i] >= JOB_UNPAID_ABANDON_DAYS
}

impl JobSupplySnapshot {
    // The network side of board `members` for `key`: each live member's door, components,
    // chunk and arrival ends, in handle order, and its buckets, with the top walking and car
    // commute speeds `speeds`. O(members + distinct bay component memberships) on Rayon.
    #[allow(clippy::too_many_arguments)]
    fn build(
        key: JobSupplyKey,
        members: &[Handle<Building>],
        allocator: &BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        topology: &super::destinations::HouseholdTopology,
        [max_walk_commute_speed, max_car_commute_speed]: [f32; 2],
        catalog: &RuntimeEconomyCatalog,
        parking: Option<&ParkingSystem>,
    ) -> Self {
        let entries: Vec<_> = crate::thread_pools::install(|| {
            members
                .par_iter()
                .filter_map(|&building| {
                    let idx = allocator.building_handles.resolve(building)?;
                    let entrance = allocator.entrances.get(idx).map(BuildingEntranceKey::new);
                    let foot_components = topology.foot().building_components(
                        allocator,
                        graph,
                        idx,
                        TransitFlags::FOOT,
                    );
                    let car_components = topology.car().building_components(
                        allocator,
                        graph,
                        idx,
                        TransitFlags::CAR,
                    );
                    if foot_components.as_slice().is_empty()
                        && car_components.as_slice().is_empty()
                        && parking.and_then(|p| p.economy_ends(building.to_bits())).is_none_or(|ends| ends.components.is_empty())
                        && allocator.household_capacity(idx) == 0
                    {
                        return None;
                    }
                    let center = &allocator.buildings[idx];
                    Some(JobSupplyEntry {
                        building,
                        serves: building_serves_households(catalog, center),
                        entrance,
                        chunk: chunk_for_point(center.center_x, center.center_y),
                        foot_components,
                        car_components,
                        trip_ends: BuildingTripEnds::destination(
                            idx,
                            allocator,
                            transit_network,
                            graph,
                        ),
                    })
                })
                .collect()
        });
        let parking_slack = parking.map_or(0.0, |parking| entries.iter().filter_map(|entry| parking.economy_ends(entry.building.to_bits())).map(|ends| ends.node_slack_m).fold(0.0, f32::max));
        let node_slack_m = entries
            .iter()
            .filter_map(|entry| {
                let building =
                    &allocator.buildings[allocator.building_handles.resolve(entry.building)?];
                Some(
                    entry
                        .trip_ends
                        .max_node_distance(building.center_x, building.center_y),
                )
            })
            .fold(parking_slack, f32::max);

        let buckets = |serves: bool| {
            let mut foot = Vec::new();
            let mut car = Vec::new();
            for (entry_idx, entry) in entries.iter().enumerate() {
                if entry.serves != serves {
                    continue;
                }
                entry
                    .foot_components
                    .append_bucket_entries(&mut foot, entry.chunk, entry_idx);
                if let Some(parking) = parking {
                    if let Some(ends) = parking.economy_ends(entry.building.to_bits()) {
                        for &component in ends.components.iter() {
                            car.push(crate::simulation::economy::accessibility::ReachableBucketEntry::new(component, entry.chunk, entry_idx));
                        }
                    }
                } else {
                    entry.car_components.append_bucket_entries(&mut car, entry.chunk, entry_idx);
                }
            }
            JobSupplyBuckets {
                foot: ReachableBucketIndex::from_entries(foot),
                car: ReachableBucketIndex::from_entries(car),
            }
        };
        let (serving, other) = (buckets(true), buckets(false));

        Self {
            key,
            entries,
            serving,
            other,
            node_slack_m,
            max_walk_commute_speed,
            max_car_commute_speed,
        }
    }

    // Whether every live entry's door is still the one its arrival ends were derived from, and
    // its kind of work the one its buckets were: another building's placement leaves the
    // snapshot valid. O(entries).
    fn entries_current(&self, allocator: &BuildingAllocator, catalog: &RuntimeEconomyCatalog) -> bool {
        self.entries.iter().all(|entry| {
            allocator
                .building_handles
                .resolve(entry.building)
                .is_none_or(|idx| {
                    allocator.entrances.get(idx).map(BuildingEntranceKey::new) == entry.entrance
                        && building_serves_households(catalog, &allocator.buildings[idx])
                            == entry.serves
                })
        })
    }

    // Keeps the members' arrival targets for this board in the shared network quotes, which have
    // most of them searched already (`PERF-47`), and lets go of those on no board since. Needs
    // [`SharedNetworkQuotes::sync`] first. O(targets), without a search.
    fn keep_targets(
        &self,
        quotes: &mut SharedNetworkQuotes,
        network: &TransitNetwork,
        parking: Option<&ParkingSystem>,
    ) {
        let hour = self.key.0;
        for entry in &self.entries {
            keep_workplace_targets(
                entry.building.to_bits(),
                &entry.trip_ends,
                hour,
                quotes,
                network,
                parking,
            );
        }
        quotes.forget_targets_before(hour);
    }

    // Open jobs of each level at the members now, lowest first. O(entries), over the rows
    // [`Self::entries_current`] has just read for the batch.
    fn open_jobs_by_level(
        &self,
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
    ) -> [u32; EDUCATION_TIERS] {
        let mut open = [0_u32; EDUCATION_TIERS];
        for entry in &self.entries {
            if let Some((_, job)) = self.open_job(entry, allocator, catalog) {
                for (open, free) in open.iter_mut().zip(job.free) {
                    *open = open.saturating_add(free);
                }
            }
        }
        open
    }

    // Entry `entry`'s live building and open job; `None` once it left or filled. O(1).
    fn open_job(
        &self,
        entry: &JobSupplyEntry,
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
    ) -> Option<(usize, OpenJob)> {
        let idx = allocator.building_handles.resolve(entry.building)?;
        open_job(allocator, catalog, idx).map(|job| (idx, job))
    }
}

// The actual eligible household car is part of the batch key; never share one household's
// away car with another household at the same building. O(1) custody lookup.
fn home_job_key(
    agents: &AgentSystem,
    i: usize,
    level: EducationTier,
    parking: Option<&ParkingSystem>,
) -> HomeJobOptionsKey {
    let car = agents.parking_trip[i].vehicle;
    let has_car = parking.map_or(agents.has_car[i], |parking| {
        agents.age_group[i] != crate::simulation::economy::agents::AGE_CHILD
            && parking.available_to(car, agents.handles.handle(i))
    });
    HomeJobOptionsKey { home_idx: agents.home_building[i], has_car, car: if parking.is_some() && has_car { car.to_bits() } else { u64::MAX }, level }
}

// The job levels agent `i` looks at (`ECON-35`): from its own job's, or the lowest without one, up
// to its schooling. One level for an adult without schooling and for one at its own level. O(1).
fn levels_sought(
    agents: &AgentSystem,
    i: usize,
    building_count: usize,
) -> std::ops::RangeInclusive<EducationTier> {
    let lowest = if agents.work_building[i] < building_count {
        EducationTier::from_u8(agents.job_level[i])
    } else {
        EducationTier::None
    };
    lowest..=EducationTier::from_u8(agents.education[i]).max(lowest)
}

// The distinct homes and levels sought from them, and current jobs, of the searchers in `batch`
// who may still look for work, each list sorted: at most three keys a searcher.
// O(batch log batch).
fn collect_home_job_option_keys(
    agents: &AgentSystem,
    batch: &[usize],
    building_count: usize,
    household_count: usize,
    parking: Option<&ParkingSystem>,
) -> (Vec<HomeJobOptionsKey>, Vec<CurrentJobOptionKey>) {
    let requests: Vec<_> = crate::thread_pools::install(|| {
        batch
            .par_iter()
            .filter_map(|&i| {
                if !job_search_due(agents, i, building_count, household_count) {
                    return None;
                }
                let old_job = agents.work_building[i];
                let levels = levels_sought(agents, i, building_count);
                let key = home_job_key(agents, i, *levels.start(), parking);
                let current_job_key = (old_job < building_count).then_some((key, old_job));
                Some((key, *levels.end(), current_job_key))
            })
            .collect()
    });
    let mut keys: Vec<_> = requests
        .iter()
        .flat_map(|&(key, highest, _)| {
            EducationTier::ALL
                .into_iter()
                .filter(move |level| (key.level..=highest).contains(level))
                .map(move |level| HomeJobOptionsKey { level, ..key })
        })
        .collect();
    keys.sort_unstable();
    keys.dedup();
    let mut current_job_keys: Vec<_> = requests
        .into_iter()
        .filter_map(|(_, _, current_job_key)| current_job_key)
        .collect();
    current_job_keys.sort_unstable();
    current_job_keys.dedup();
    (keys, current_job_keys)
}

#[allow(clippy::too_many_arguments)]
fn build_home_job_options(
    keys: &[HomeJobOptionsKey],
    current_job_keys: &[CurrentJobOptionKey],
    job_supply: &JobSupplySnapshot,
    foot_components: &ModeComponentIndex,
    car_components: &ModeComponentIndex,
    allocator: &BuildingAllocator,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    catalog: &RuntimeEconomyCatalog,
    route_cache: &WorkplaceRouteCache,
    network_quotes: &mut SharedNetworkQuotes,
    shards: &mut Vec<WorkplaceQueryShard>,
    pathfind_count: &AtomicU32,
    parking: Option<&ParkingSystem>,
) -> (
    BTreeMap<HomeJobOptionsKey, HomeJobOptions>,
    BTreeMap<CurrentJobOptionKey, HomeJobOption>,
    Vec<WorkplaceRouteCacheEntry>,
) {
    #[cfg(any(test, feature = "test-support"))]
    let _contract_phase = crate::debug::work::phases::enter("workplace_queries");
    let exact_entrance_cache_available = allocator.entrances.len() == allocator.buildings.len();
    // Preparation is outside the per-key loops. Storage is bounded by worker count and
    // graph size; result buffers grow only when the corresponding sorted key slice grows.
    let (home_chunk, current_chunk) = crate::thread_pools::install(|| {
        shards.resize_with(rayon::current_num_threads(), WorkplaceQueryShard::default);
        let home_chunk = keys.len().div_ceil(shards.len()).max(1);
        let current_chunk = current_job_keys.len().div_ceil(shards.len()).max(1);
        shards.par_iter_mut().for_each(|shard| {
            shard
                .query
                .prepare_deferred_quotes(transit_network, graph, network_quotes);
            shard.home.clear();
            shard.home.reserve(home_chunk);
            shard.current.clear();
            shard.current.reserve(current_chunk);
        });
        (home_chunk, current_chunk)
    });
    let shared = &*network_quotes;
    crate::thread_pools::install(|| {
        shards
            .par_iter_mut()
            .zip(keys.par_chunks(home_chunk))
            .for_each(|(shard, keys)| {
                CandidateVisits::with(|scratch| {
                    scratch.begin_query(job_supply.entries.len());
                    for &key in keys {
                        let mut route_entries =
                            [EMPTY_WORKPLACE_ROUTE_ENTRY; JOB_ROUTE_SCAN_CANDIDATES];
                        let mut route_entry_count = 0usize;
                        let options = build_home_job_options_for_key(
                            key,
                            job_supply,
                            foot_components,
                            car_components,
                            allocator,
                            transit_network,
                            graph,
                            catalog,
                            route_cache,
                            shared,
                            pathfind_count,
                            exact_entrance_cache_available,
                            if key.has_car {
                                job_supply.max_car_commute_speed
                            } else {
                                job_supply.max_walk_commute_speed
                            },
                            scratch,
                            &mut shard.query,
                            &mut route_entries,
                            &mut route_entry_count,
                            parking,
                        );
                        shard.home.push(HomeJobOptionsBuild {
                            key,
                            options,
                            route_entry_count: route_entry_count as u8,
                            route_entries,
                        });
                    }
                });
            })
    });
    for shard in shards.iter_mut() {
        shard.query.publish_quotes(network_quotes);
    }

    let mut home_options = BTreeMap::new();
    let mut route_entries = Vec::new();
    for build in shards.iter_mut().flat_map(|shard| shard.home.drain(..)) {
        if build.options.option_count > 0 {
            home_options.insert(build.key, build.options);
        }
        route_entries.extend(
            build
                .route_entries
                .iter()
                .take(usize::from(build.route_entry_count))
                .copied(),
        );
    }

    let shared = &*network_quotes;
    crate::thread_pools::install(|| {
        shards
            .par_iter_mut()
            .zip(current_job_keys.par_chunks(current_chunk))
            .for_each(|(shard, keys)| {
                for &key in keys {
                    let mut route_entries =
                        [EMPTY_WORKPLACE_ROUTE_ENTRY; JOB_ROUTE_SCAN_CANDIDATES];
                    let mut route_entry_count = 0usize;
                    let option = build_current_job_option_for_key(
                        key,
                        allocator,
                        transit_network,
                        graph,
                        catalog,
                        route_cache,
                        shared,
                        pathfind_count,
                        exact_entrance_cache_available,
                        &mut shard.query,
                        &mut route_entries,
                        &mut route_entry_count,
                        parking,
                    );
                    shard.current.push(CurrentJobOptionBuild {
                        key,
                        option,
                        route_entry_count: route_entry_count as u8,
                        route_entries,
                    });
                }
            })
    });
    for shard in shards.iter_mut() {
        shard.query.publish_quotes(network_quotes);
    }

    let mut current_job_options = BTreeMap::new();
    for build in shards.iter_mut().flat_map(|shard| shard.current.drain(..)) {
        if let Some(option) = build.option {
            current_job_options.insert(build.key, option);
        }
        route_entries.extend(
            build
                .route_entries
                .iter()
                .take(usize::from(build.route_entry_count))
                .copied(),
        );
    }

    (home_options, current_job_options, route_entries)
}

#[allow(clippy::too_many_arguments)]
fn build_home_job_options_for_key(
    key: HomeJobOptionsKey,
    job_supply: &JobSupplySnapshot,
    foot_components: &ModeComponentIndex,
    car_components: &ModeComponentIndex,
    allocator: &BuildingAllocator,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    catalog: &RuntimeEconomyCatalog,
    route_cache: &WorkplaceRouteCache,
    network_quotes: &SharedNetworkQuotes,
    pathfind_count: &AtomicU32,
    exact_entrance_cache_available: bool,
    max_commute_speed: f32,
    scratch: &mut CandidateVisits,
    query: &mut TripQueryScratch,
    new_route_entries: &mut [WorkplaceRouteCacheEntry; JOB_ROUTE_SCAN_CANDIDATES],
    new_route_entry_count: &mut usize,
    parking: Option<&ParkingSystem>,
) -> HomeJobOptions {
    crate::debug::work::add(crate::debug::work::Work::JobSearchKeys, 1);
    count_search_work(key.level, 0);
    let Some(home) = allocator.buildings.get(key.home_idx) else {
        return empty_home_job_options();
    };
    if home.broken || home.economy_broken || home.is_deserted || home.is_under_construction() {
        return empty_home_job_options();
    }

    let mut options = empty_home_job_options();
    let mut option_count = 0usize;
    scratch.begin_query(job_supply.entries.len());

    // The handle-sorted supply snapshot also answers on-site jobs without a road-component
    // query.
    let home_handle = allocator.building_handles.handle(key.home_idx);
    if allocator.household_capacity(key.home_idx) > 0
        && let Ok(entry_idx) = job_supply
            .entries
            .binary_search_by_key(&home_handle, |entry| entry.building)
    {
        scratch.mark_seen(entry_idx);
        if let Some(job) = open_job(allocator, catalog, key.home_idx)
            && job.free[key.level as usize] > 0
        {
            insert_home_job_option(
                &mut options.options,
                &mut option_count,
                HomeJobOption {
                    building_idx: key.home_idx,
                    serves: job_supply.entries[entry_idx].serves,
                    commute_penalty: 0.0,
                    daily_wage: job.daily_wages[key.level as usize],
                    effective_capacity: job.effective_capacity,
                    open_slots: job.open_slots,
                },
            );
        }
    }

    let home_trip_ends = BuildingTripEnds::origin(key.home_idx, allocator, transit_network, graph);
    let home_foot_components =
        foot_components.building_components(allocator, graph, key.home_idx, TransitFlags::FOOT);
    let home_car_components = key.has_car.then(|| {
        if let Some(parking) = parking {
            parking.vehicle_place(Handle::from_bits(key.car))
                .and_then(|place| parking.place_entrance(place, allocator, transit_network, graph))
                .map_or_default(|entrance| car_components.entrance_components(&entrance, graph, TransitFlags::CAR))
        } else { car_components.building_components(allocator, graph, key.home_idx, TransitFlags::CAR) }
    });
    // Workplaces that serve households first, then the others, which take the options past
    // `JOB_SEARCH_SERVING_CANDIDATES` back (`ECON-44`).
    for (buckets, serves) in [(&job_supply.serving, true), (&job_supply.other, false)] {
        for (bucket_index, components) in [
            (&buckets.foot, Some(home_foot_components)),
            (&buckets.car, home_car_components),
        ] {
            let Some(components) = components else {
                continue;
            };
            scan_home_job_bucket(
                bucket_index,
                components,
                key,
                &home_trip_ends,
                job_supply,
                allocator,
                catalog,
                transit_network,
                graph,
                route_cache,
                network_quotes,
                pathfind_count,
                exact_entrance_cache_available,
                home.center_x,
                home.center_y,
                max_commute_speed,
                scratch,
                query,
                &mut options,
                &mut option_count,
                new_route_entries,
                new_route_entry_count,
                parking,
                serves,
            );
        }
    }

    options.option_count = option_count as u8;
    options
}

#[allow(clippy::too_many_arguments)]
fn scan_home_job_bucket(
    bucket_index: &ReachableBucketIndex,
    components: BuildingModeComponents,
    key: HomeJobOptionsKey,
    home_trip_ends: &BuildingTripEnds,
    job_supply: &JobSupplySnapshot,
    allocator: &BuildingAllocator,
    catalog: &RuntimeEconomyCatalog,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    route_cache: &WorkplaceRouteCache,
    network_quotes: &SharedNetworkQuotes,
    pathfind_count: &AtomicU32,
    exact_entrance_cache_available: bool,
    origin_x: f32,
    origin_y: f32,
    max_commute_speed: f32,
    scratch: &mut CandidateVisits,
    query: &mut TripQueryScratch,
    options: &mut HomeJobOptions,
    option_count: &mut usize,
    new_route_entries: &mut [WorkplaceRouteCacheEntry; JOB_ROUTE_SCAN_CANDIDATES],
    new_route_entry_count: &mut usize,
    parking: Option<&ParkingSystem>,
    // Whether the members of `bucket_index` serve households.
    serves: bool,
) {
    bucket_index.scan_nearest(components, origin_x, origin_y, |event| match event {
        ReachableBucketScanEvent::Item { item_idx } => {
            if !scratch.mark_seen(item_idx) {
                return true;
            }
            let Some(entry) = job_supply.entries.get(item_idx) else {
                return true;
            };
            count_search_work(key.level, 1);
            // A workplace that left or filled since the board was built is no option.
            let Some((work_idx, job)) = job_supply.open_job(entry, allocator, catalog) else {
                return true;
            };
            // Only a free job of the level sought is an option (`ECON-35`); checked before the
            // commute is routed or ranked, so the ring stop and the kept options stay exact.
            if job.free[key.level as usize] == 0 {
                return true;
            }
            count_search_work(key.level, 2);
            let Some(commute_seconds) = cached_commute_seconds_within(
                key.home_idx,
                work_idx,
                key.has_car,
                home_trip_ends,
                &entry.trip_ends,
                transit_network,
                graph,
                route_cache,
                network_quotes,
                pathfind_count,
                exact_entrance_cache_available,
                max_commute_speed,
                commute_budget_seconds(options, *option_count, serves),
                query,
                new_route_entries,
                new_route_entry_count,
             parking, Handle::from_bits(key.car), allocator) else {
                return true;
            };
            insert_home_job_option(
                &mut options.options,
                option_count,
                HomeJobOption {
                    building_idx: work_idx,
                    serves,
                    commute_penalty: normalized_commute_penalty_seconds(commute_seconds as f32),
                    daily_wage: job.daily_wages[key.level as usize],
                    effective_capacity: job.effective_capacity,
                    open_slots: job.open_slots,
                },
            );
            true
        }
        ReachableBucketScanEvent::RingComplete {
            next_min_distance_sq,
        } => !home_job_search_can_stop_after(
            options,
            *option_count,
            (if parking.is_some() { 0.0 } else { home_trip_ends
                .lower_bound_seconds_to_distance(
                    key.has_car,
                    origin_x,
                    origin_y,
                    next_min_distance_sq.sqrt(),
                    job_supply.node_slack_m,
                    max_commute_speed,
                ) })
                .max(lower_bound_travel_seconds(
                    next_min_distance_sq,
                    max_commute_speed,
                )),
            serves,
        ),
    });
}

#[cfg(test)]
fn home_job_search_can_stop(
    options: &HomeJobOptions,
    option_count: usize,
    next_min_distance_sq: f32,
    max_commute_speed: f32,
) -> bool {
    home_job_search_can_stop_after(
        options,
        option_count,
        lower_bound_travel_seconds(next_min_distance_sq, max_commute_speed),
        false,
    )
}

// The option of a full list that a new one (`serves`: of a workplace that serves households)
// would push out: the last serving one while the serving ones hold more than their share, or
// exactly it and the new one serves too; else the last of the others. The new option of the same
// group must rank before it; one of the other group enters whatever its commute. O(log options).
fn displaced_home_job_option(
    options: &[HomeJobOption; JOB_SEARCH_CANDIDATES],
    serves: bool,
) -> usize {
    let serving = options.partition_point(|option| option.serves);
    if serving > JOB_SEARCH_SERVING_CANDIDATES
        || (serves && serving == JOB_SEARCH_SERVING_CANDIDATES)
    {
        serving - 1
    } else {
        JOB_SEARCH_CANDIDATES - 1
    }
}

// Stops once every unscanned job takes at least `lower_bound_s` and so cannot displace a ranked
// option. `serves`: the unscanned jobs serve households.
fn home_job_search_can_stop_after(
    options: &HomeJobOptions,
    option_count: usize,
    lower_bound_s: f32,
    serves: bool,
) -> bool {
    if option_count < JOB_SEARCH_CANDIDATES {
        return false;
    }
    let displaced = options.options[displaced_home_job_option(&options.options, serves)];
    // Equal capped penalties can still be beaten by wage, capacity, or building ID.
    displaced.serves == serves
        && normalized_commute_penalty_seconds(lower_bound_s) > displaced.commute_penalty
}

// Longest commute with which a job (`serves`: of households) could still displace a ranked
// option, with one second of slack for rounding; unbounded until the options are full, while it
// would displace one of the other group, or once that one's penalty is capped.
fn commute_budget_seconds(options: &HomeJobOptions, option_count: usize, serves: bool) -> f32 {
    if option_count < JOB_SEARCH_CANDIDATES {
        return f32::INFINITY;
    }
    let displaced = options.options[displaced_home_job_option(&options.options, serves)];
    if displaced.commute_penalty >= 1.0 || displaced.serves != serves {
        return f32::INFINITY;
    }
    displaced.commute_penalty * COMMUTE_PENALTY_MAX_SECONDS + 1.0
}

fn empty_home_job_options() -> HomeJobOptions {
    HomeJobOptions {
        option_count: 0,
        options: [EMPTY_HOME_JOB_OPTION; JOB_SEARCH_CANDIDATES],
    }
}

#[allow(clippy::too_many_arguments)]
fn build_current_job_option_for_key(
    key: CurrentJobOptionKey,
    allocator: &BuildingAllocator,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    catalog: &RuntimeEconomyCatalog,
    route_cache: &WorkplaceRouteCache,
    network_quotes: &SharedNetworkQuotes,
    pathfind_count: &AtomicU32,
    exact_entrance_cache_available: bool,
    query: &mut TripQueryScratch,
    new_route_entries: &mut [WorkplaceRouteCacheEntry; JOB_ROUTE_SCAN_CANDIDATES],
    new_route_entry_count: &mut usize,
    parking: Option<&ParkingSystem>,
) -> Option<HomeJobOption> {
    let (home_key, work_idx) = key;
    let work = allocator.buildings.get(work_idx)?;
    let profile = active_work_profile(catalog, work)?;
    let commute_seconds = cached_commute_seconds(
        home_key.home_idx,
        work_idx,
        home_key.has_car,
        allocator,
        transit_network,
        graph,
        route_cache,
        network_quotes,
        pathfind_count,
        exact_entrance_cache_available,
        query,
        new_route_entries,
        new_route_entry_count,
     parking, Handle::from_bits(home_key.car))?;
    // Funded jobs from the workplace's own row, which moves with it (`SIM-02-J`).
    let effective_capacity = work.funded_job_capacity;
    Some(HomeJobOption {
        building_idx: work_idx,
        serves: serves_households(catalog, profile),
        commute_penalty: normalized_commute_penalty_seconds(commute_seconds as f32),
        daily_wage: profile.daily_wage(home_key.level),
        effective_capacity,
        open_slots: effective_capacity.saturating_sub(work.worker_count),
    })
}

fn insert_home_job_option(
    options: &mut [HomeJobOption; JOB_SEARCH_CANDIDATES],
    option_count: &mut usize,
    option: HomeJobOption,
) {
    let len = (*option_count).min(JOB_SEARCH_CANDIDATES);
    let mut insert_at = 0;
    while insert_at < len && home_job_option_precedes(options[insert_at], option) {
        insert_at += 1;
    }
    if len < JOB_SEARCH_CANDIDATES {
        options.copy_within(insert_at..len, insert_at + 1);
        options[insert_at] = option;
        *option_count = len + 1;
        return;
    }
    let displaced = displaced_home_job_option(options, option.serves);
    if insert_at <= displaced {
        options.copy_within(insert_at..displaced, insert_at + 1);
        options[insert_at] = option;
    } else if options[displaced].serves != option.serves {
        // One of the others takes the last serving option's place, further down the list.
        options.copy_within(displaced + 1..insert_at, displaced);
        options[insert_at - 1] = option;
    }
}

fn home_job_option_precedes(left: HomeJobOption, right: HomeJobOption) -> bool {
    home_job_option_order(left, right) != CmpOrdering::Greater
}

fn home_job_option_order(left: HomeJobOption, right: HomeJobOption) -> CmpOrdering {
    right
        .serves
        .cmp(&left.serves)
        .then_with(|| left.commute_penalty.total_cmp(&right.commute_penalty))
        .then_with(|| right.daily_wage.total_cmp(&left.daily_wage))
        .then_with(|| right.effective_capacity.cmp(&left.effective_capacity))
        .then_with(|| right.open_slots.cmp(&left.open_slots))
        .then_with(|| left.building_idx.cmp(&right.building_idx))
}

// O(k) for the first free destination; O(1) endpoint stamps. Occupancy replaces the bounded
// pair/mode cache value, while local geometry changes refresh only affected endpoint quotes.
fn commute_endpoints(
    parking: Option<&ParkingSystem>,
    car: Handle<Vehicle>,
    has_car: bool,
    work: usize,
    allocator: &BuildingAllocator,
) -> (u64, u64, u64) {
    let Some(parking) = parking else {
        return (u64::MAX, u64::MAX, 0);
    };
    let source = has_car.then(|| parking.vehicle_place(car)).flatten();
    let destination = source.and_then(|_| {
        parking.first_free_candidate(allocator.building_handles.handle(work).to_bits())
    });
    let geometry = source.map_or(0, |source| parking.quote_geometry(source))
        ^ destination.map_or(0, |candidate| {
            parking.quote_geometry(candidate.place).rotate_left(1)
        });
    (
        source.map_or(u64::MAX, |p| p.to_bits()),
        destination.map_or(u64::MAX, |c| c.place.to_bits()),
        geometry,
    )
}

// A commute over `budget_s` cannot enter the ranked options; it is neither returned nor cached.
#[allow(clippy::too_many_arguments)]
fn cached_commute_seconds_within(
    home_idx: usize,
    work_idx: usize,
    has_car: bool,
    home_trip_ends: &BuildingTripEnds,
    work_trip_ends: &BuildingTripEnds,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    route_cache: &WorkplaceRouteCache,
    network_quotes: &SharedNetworkQuotes,
    pathfind_count: &AtomicU32,
    exact_entrance_cache_available: bool,
    network_speed_bound_ms: f32,
    budget_s: f32,
    query: &mut TripQueryScratch,
    new_route_entries: &mut [WorkplaceRouteCacheEntry; JOB_ROUTE_SCAN_CANDIDATES],
    new_route_entry_count: &mut usize,
    parking: Option<&ParkingSystem>,
    car: Handle<Vehicle>,
    allocator: &BuildingAllocator,
) -> Option<u16> {
    if home_idx == work_idx {
        return Some(0);
    }
    let key = (home_idx, work_idx, has_car);
    let (source, destination, geometry) = commute_endpoints(parking, car, has_car, work_idx, allocator);
    if let Some(result) = route_cache.get(&key)
        && result.source == source
        && result.destination == destination
        && result.geometry == geometry
    {
        return result.seconds;
    }
    if !exact_entrance_cache_available {
        return None;
    }
    let estimate = if let Some(parking) = parking {
        TripQueryScratch::with_owned(query, || {
            estimate_parking_trip_seconds_within(
                home_idx, work_idx, car, has_car, parking, allocator,
                transit_network, graph, pathfind_count, budget_s, Some(network_quotes),
            )
        })
    } else { estimate_trip_seconds_with_scratch(
        home_trip_ends,
        work_trip_ends,
        has_car,
        transit_network,
        graph,
        pathfind_count,
        network_speed_bound_ms,
        budget_s,
        Some(network_quotes),
        query,
    ) };
    let TripEstimate::Seconds(result) = estimate else {
        return None;
    };
    if *new_route_entry_count < JOB_ROUTE_SCAN_CANDIDATES {
        new_route_entries[*new_route_entry_count] = (key, WorkplaceCommute { seconds: result, source, destination, geometry });
        *new_route_entry_count += 1;
    }
    result
}

#[allow(clippy::too_many_arguments)]
fn cached_commute_seconds(
    home_idx: usize,
    work_idx: usize,
    has_car: bool,
    allocator: &BuildingAllocator,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    route_cache: &WorkplaceRouteCache,
    network_quotes: &SharedNetworkQuotes,
    pathfind_count: &AtomicU32,
    exact_entrance_cache_available: bool,
    query: &mut TripQueryScratch,
    new_route_entries: &mut [WorkplaceRouteCacheEntry; JOB_ROUTE_SCAN_CANDIDATES],
    new_route_entry_count: &mut usize,
    parking: Option<&ParkingSystem>,
    car: Handle<Vehicle>,
) -> Option<u16> {
    if home_idx == work_idx {
        return Some(0);
    }
    let key = (home_idx, work_idx, has_car);
    let (source, destination, geometry) = commute_endpoints(parking, car, has_car, work_idx, allocator);
    if let Some(result) = route_cache.get(&key)
        && result.source == source
        && result.destination == destination
        && result.geometry == geometry
    {
        return result.seconds;
    }
    if !exact_entrance_cache_available {
        return None;
    }
    let result = if let Some(parking) = parking {
        match TripQueryScratch::with_owned(query, || {
            estimate_parking_trip_seconds_within(
                home_idx, work_idx, car, has_car, parking, allocator,
                transit_network, graph, pathfind_count, f32::INFINITY, Some(network_quotes),
            )
        }) {
            TripEstimate::Seconds(result) => result,
            TripEstimate::OverBudget => None,
        }
    } else { estimate_building_origin_trip_seconds_with_scratch(
        home_idx,
        work_idx,
        has_car,
        allocator,
        transit_network,
        graph,
        pathfind_count,
        Some(network_quotes),
        query,
    ) };
    if *new_route_entry_count < JOB_ROUTE_SCAN_CANDIDATES {
        new_route_entries[*new_route_entry_count] = (key, WorkplaceCommute { seconds: result, source, destination, geometry });
        *new_route_entry_count += 1;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::economy::agents::tick::estimate_trip_seconds_between;

    #[test]
    fn clearing_households_discards_workplace_query_shards() {
        let mut households = HouseholdSystem::new();
        households.workplace_query_shards.push(Default::default());
        households.clear();
        assert!(households.workplace_query_shards.is_empty());
    }

    #[test]
    fn stores_household_services_and_utilities_serve_households() {
        use crate::simulation::economy::definitions::{
            business_service_town_source, compile_test_catalog,
        };
        let catalog = compile_test_catalog(&business_service_town_source()).unwrap();
        let serving: Vec<_> = catalog
            .all_profiles()
            .iter()
            .filter(|profile| serves_households(&catalog, profile))
            .map(|profile| profile.id.as_str())
            .collect();
        assert_eq!(
            serving,
            [
                "grocery_basic",
                "personal_service_small",
                "health_essentials_small",
                "power_plant_basic",
                "water_plant_basic",
                "wastewater_treatment_basic",
                "grocery_kiosk",
                "fuel_station_small",
                "peat_power_plant_basic",
                "restaurant_small",
                "clinic_small",
                "service_station",
                "home_goods_store",
                "churchyard_basic",
                "cemetery_large",
                "school_town",
                "university",
                "car_repair_small",
                "hospital_city",
            ],
            "an office sells to businesses, not to households"
        );
        // An office job ranks with the factories, not with the shops.
        let shipped = crate::simulation::economy::definitions::load_runtime_economy_catalog().unwrap();
        let office = shipped.profile_for_id("office_small").unwrap();
        assert!(!serves_households(&shipped, office));
    }

    #[test]
    fn job_search_keeps_farther_candidates_that_can_win_a_capped_commute_tie() {
        let mut options = empty_home_job_options();
        let mut count = 0;
        for building_idx in 0..JOB_SEARCH_CANDIDATES {
            insert_home_job_option(
                &mut options.options,
                &mut count,
                HomeJobOption {
                    building_idx,
                    serves: false,
                    commute_penalty: 1.0,
                    daily_wage: 100.0,
                    effective_capacity: 4,
                    open_slots: 4,
                },
            );
        }
        let farther = HomeJobOption {
            building_idx: 100,
            serves: false,
            commute_penalty: 1.0,
            daily_wage: 200.0,
            effective_capacity: 4,
            open_slots: 4,
        };
        assert!(home_job_option_order(farther, options.options[count - 1]).is_lt());
        assert!(!home_job_search_can_stop(
            &options,
            count,
            2_500.0_f32.powi(2),
            1.0
        ));
    }

    #[test]
    fn bucket_commutes_preserve_all_twenty_four_ranked_job_options() {
        use crate::simulation::buildings::allocator::BuildingEntrance;
        use crate::simulation::network::graph::Edge;
        use crate::simulation::network::lanes::LaneType;
        use crate::simulation::network::types::NodeType;
        use crate::simulation::pathing::cch::CchGraph;
        use godot::prelude::{Vector2, Vector3};
        use std::sync::atomic::Ordering;

        let mut graph = RegionGraph::new();
        for node in 0..45 {
            graph.add_node(
                Vector3::new(node as f32 * 100.0, 0.0, 0.0),
                NodeType::Junction,
            );
        }
        for edge in 0..44 {
            let geometry = vec![graph.node(edge).pos, graph.node(edge + 1).pos];
            graph.add_edge(Edge {
                start_node: edge,
                end_node: edge + 1,
                fwd_lanes: 1,
                bkw_lanes: 1,
                allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
                sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
                width: 10.0,
                speed_limit: 15.0,
                base_cost: 300.0 + (edge % 3) as f32 / 7.0,
                physical_length: 100.0,
                physical_geometry: geometry.clone(),
                geometry,
                ..Default::default()
            });
        }
        graph.rebuild_adjacency_list();
        let mut network = TransitNetwork::new();
        network.lane_system.rebuild(&mut graph);
        network.cch_graph = CchGraph::build(&graph);
        let entrances: Vec<_> = (0..44)
            .map(|edge| {
                let lane = |kind, forward| {
                    network.lane_system.edge_lanes[&edge]
                        .iter()
                        .copied()
                        .find(|&id| {
                            let lane = &network.lane_system.lanes[id];
                            lane.lane_type == kind && lane.is_fwd == forward
                        })
                        .unwrap()
                };
                BuildingEntrance {
                    edge_idx: edge,
                    entrance_s_m: 50.0,
                    side: 1,
                    door_pos: Vector2::new(edge as f32 * 100.0 + 50.0, 12.0),
                    curb_pos: Vector2::new(edge as f32 * 100.0 + 50.0, 5.0),
                    foot_lane_fwd: lane(LaneType::Foot, true),
                    foot_lane_bkw: lane(LaneType::Foot, false),
                    car_lane_fwd: lane(LaneType::Vehicle, true),
                    car_lane_bkw: lane(LaneType::Vehicle, false),
                    ..Default::default()
                }
            })
            .collect();
        for has_car in [false, true] {
            let origin = BuildingTripEnds::at_entrance(&entrances[0], true, &network, &graph);
            let destinations: Vec<_> = entrances[1..]
                .iter()
                .map(|entrance| BuildingTripEnds::at_entrance(entrance, false, &network, &graph))
                .collect();
            let mut expected = Vec::new();
            let mut rankings = Vec::new();
            let mut counters = Vec::new();
            for batched in [false, true] {
                // Identical recustomization changes the quote revision, ensuring the batch
                // pass cannot accidentally reuse the point pass's worker-local leg cache.
                network.cch_graph.customize(&graph);
                let mut shared = SharedNetworkQuotes::default();
                if batched {
                    shared.prepare_targets(
                        std::array::from_fn(|mode| {
                            destinations
                                .iter()
                                .flat_map(|end| {
                                    end.network_targets(mode as u8).into_iter().flatten()
                                })
                                .collect()
                        }),
                        &network,
                    );
                }
                let counter = AtomicU32::new(0);
                let mut options = empty_home_job_options();
                let mut count = 0;
                for index in 0..43 {
                    let job = index * 17 % 43;
                    let estimate = estimate_trip_seconds_between(
                        &origin,
                        &destinations[job],
                        has_car,
                        &network,
                        &graph,
                        &counter,
                        15.0,
                        commute_budget_seconds(&options, count, false),
                        batched.then_some(&shared),
                    );
                    if batched {
                        assert_eq!(estimate, expected[index], "has_car={has_car}, job={job}");
                    } else {
                        expected.push(estimate);
                    }
                    if let TripEstimate::Seconds(Some(seconds)) = estimate {
                        insert_home_job_option(
                            &mut options.options,
                            &mut count,
                            HomeJobOption {
                                building_idx: job,
                                serves: false,
                                commute_penalty: normalized_commute_penalty_seconds(seconds as f32),
                                daily_wage: 100.0 + (job % 3) as f32 * 10.0,
                                effective_capacity: 2 + job as u32 % 5,
                                open_slots: 1 + job as u32 % 4,
                            },
                        );
                    }
                }
                assert_eq!(count, JOB_SEARCH_CANDIDATES);
                rankings.push(options.options.map(|option| {
                    (
                        option.building_idx,
                        option.commute_penalty.to_bits(),
                        option.daily_wage.to_bits(),
                        option.effective_capacity,
                        option.open_slots,
                    )
                }));
                counters.push(counter.load(Ordering::Relaxed));
            }
            assert_eq!(rankings[0], rankings[1]);
            assert!(
                counters[0] > 4,
                "point pass must perform distinct network searches"
            );
            assert!(
                counters[1] <= 4,
                "each of the two ranks/modes needs at most one forward search: {counters:?}"
            );
        }
    }
}
