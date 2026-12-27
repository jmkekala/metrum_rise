// SPDX-License-Identifier: GPL-3.0-or-later

//! Sampled visible service visits layered over aggregate commercial service demand.
//!
//! Residents visit the services whose resource states `visits = true` (`ECON-67`). A household's
//! hourly phase draws, at the summed rate of those its home's level buys, whether it visits that
//! hour, and queues the visit; the same hash picks the service in proportion to the rates. The
//! `visit requests` queue serves them oldest first at `VISIBLE_SERVICE_VISITS_PER_HOUR`, the
//! cap the hourly pass applied, against the service's destination front of the hour
//! (`SIM-02-J`).

use std::sync::atomic::AtomicU32;

use super::candidate_visits::CandidateVisits;
use super::data::{Household, HouseholdSystem};
use super::destinations::{DestinationIndex, service_hosts_visits, service_kind};
use super::home_level::home_level_index;
use super::metrics::OPERATIONAL_HOURS_PER_DAY;
use super::replenishment::{
    ModeBounds, QuickestScanCounts, QuickestSearch, REPLENISHMENT_FULFILLED,
    REPLENISHMENT_SHOPPING_RETURNING, REPLENISHMENT_SHOPPING_TO_STORE, REPLENISHMENT_STABLE,
    ShoppingRoutes, ShoppingShortlist, first_eligible_shopper, prepare_walking_access,
    scan_quickest,
};
use super::requests::QueueStats;
use crate::debug_log;
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::core::scheduler::SLOTS_PER_HOUR;
use crate::simulation::economy::accessibility::ModeComponentIndex;
use crate::simulation::economy::agents::tick::{
    BuildingWalkingAccess, PedestrianReachability, ResidentMobility,
};
use crate::simulation::economy::agents::{
    ACTIVITY_HOME, ACTIVITY_SHOPPING, AgentSystem, TRANSIT_IN_BUILDING,
};
use crate::simulation::economy::definitions::load_runtime_economy_catalog;
use crate::simulation::economy::definitions::{
    EconomyProfileRuntimeKind, ResourceRuntimeId, RuntimeEconomyCatalog,
};
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::types::TransitFlags;
use rayon::prelude::*;

/// Visible service visits served an hour, one per 15 slots; also the most that wait.
pub(crate) const VISIBLE_SERVICE_VISITS_PER_HOUR: u32 = 64;
const SERVICE_VISIT_SEARCH_CANDIDATES: usize = 8;
const SERVICE_VISIT_ROUTE_SCAN_CANDIDATES: usize = 128;

#[derive(Default)]
pub(super) struct ServiceVisitDiagnostics {
    attempts: u32,
    successes: u32,
    returns_scheduled: u32,
    failed_no_shopper: u32,
    pub(super) failed_no_car: u32,
    failed_no_service_candidates: u32,
    scan: QuickestScanCounts,
    candidate_count: u32,
}

impl ServiceVisitDiagnostics {
    fn has_signal(&self) -> bool {
        self.attempts > 0 || self.returns_scheduled > 0 || self.failed_no_shopper > 0
    }

    fn merge(&mut self, other: Self) {
        self.attempts += other.attempts;
        self.successes += other.successes;
        self.returns_scheduled += other.returns_scheduled;
        self.failed_no_shopper += other.failed_no_shopper;
        self.failed_no_car += other.failed_no_car;
        self.failed_no_service_candidates += other.failed_no_service_candidates;
        self.scan.merge(other.scan);
        self.candidate_count += other.candidate_count;
    }
}

#[derive(Clone, Copy)]
struct ServiceVisitPlan {
    household_id: usize,
    visitor_agent_id: usize,
    service_building_id: usize,
}

// One service's stores in the hour's destination front (`households/destinations.rs`), read
// through their handles: a store that left or stopped hosting visits is skipped.
struct ServiceVisitIndex<'a> {
    services: &'a DestinationIndex,
    catalog: &'a RuntimeEconomyCatalog,
    resource_runtime_id: ResourceRuntimeId,
    by_car: bool,
    walking: Option<&'a PedestrianReachability>,
}

impl ServiceVisitIndex<'_> {
    // The live building of entry `position` while it still hosts visits. O(outputs).
    fn live_service(&self, allocator: &BuildingAllocator, position: usize) -> Option<usize> {
        let entry = self.services.entries.get(position)?;
        let building_idx = allocator.building_handles.resolve(entry.building)?;
        service_hosts_visits(
            self.catalog,
            &allocator.buildings[building_idx],
            self.resource_runtime_id,
        )
        .then_some(building_idx)
    }

    // The visit's service store (`ECON-22` part S step 2; no claimer): the
    // `SERVICE_VISIT_SEARCH_CANDIDATES` quickest hosting stores in the visitor's mode, by
    // [`scan_quickest`]. A car-only visit skips the foot buckets and walking proofs entirely.
    #[allow(clippy::too_many_arguments)]
    fn fill_route_feasible_candidates(
        &self,
        home_idx: usize,
        home_access: Option<BuildingWalkingAccess>,
        has_car: bool,
        bounds: ModeBounds,
        allocator: &BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        foot_components: &ModeComponentIndex,
        car_components: &ModeComponentIndex,
        pathfind_count: &AtomicU32,
        candidates: &mut Vec<usize>,
        diagnostics: &mut ServiceVisitDiagnostics,
        mobility: Option<ResidentMobility<'_>>,
    ) {
        candidates.clear();
        if home_idx >= allocator.buildings.len() {
            return;
        }
        let mut shortlist = ShoppingShortlist::<SERVICE_VISIT_SEARCH_CANDIDATES>::default();
        let home = home_access.or_else(|| {
            self.walking.map(|walking| {
                prepare_walking_access(home_idx, allocator, transit_network, graph, walking)
            })
        });
        let routes = ShoppingRoutes {
            origin_idx: home_idx,
            home_idx,
            has_car,
            mobility,
            walking: self.walking,
            origin: home,
            home,
            allocator,
            transit_network,
            graph,
            pathfind_count,
        };
        let search = QuickestSearch::new(allocator, home_idx, home_idx, has_car, bounds);
        CandidateVisits::with(|visits| {
            visits.begin_query(self.services.entries.len());
            // Live stores inspected, and stores passed over because they left or stopped hosting.
            let mut inspected = [0; 2];
            let home_foot_components = (!self.by_car).then(|| {
                foot_components.building_components(allocator, graph, home_idx, TransitFlags::FOOT)
            });
            let home_car_components = has_car.then(|| {
                if let Some(mobility) = mobility {
                    mobility.components(home_idx, car_components, allocator, transit_network, graph)
                } else {
                    car_components.building_components(allocator, graph, home_idx, TransitFlags::CAR)
                }
            });
            for (buckets, components) in [
                (&self.services.foot_buckets, home_foot_components),
                (&self.services.car_buckets, home_car_components),
            ] {
                let Some(components) = components else {
                    continue;
                };
                scan_quickest(
                    buckets,
                    components,
                    &search,
                    allocator,
                    SERVICE_VISIT_ROUTE_SCAN_CANDIDATES,
                    &mut shortlist,
                    visits,
                    &mut inspected,
                    &mut diagnostics.scan,
                    |position| self.live_service(allocator, position),
                    |service_idx| {
                        if self.by_car {
                            ResidentMobility::driven_visit_seconds(
                                mobility, home_idx, service_idx, allocator, transit_network, graph,
                                pathfind_count,
                            )
                        } else {
                            routes.seconds(service_idx)
                        }
                    },
                    // The car quote already proved the way back from the chosen bay.
                    |service_idx| self.by_car || routes.feasible(service_idx),
                );
            }
        });
        shortlist.write_to(candidates);
    }
}

impl HouseholdSystem {
    /// Ends visitor `agent_idx`'s service visit (`SIM-02-E`): one at the service building heads
    /// home. Returns whether the visit goes on, while the visitor is still on its way. O(1).
    pub(crate) fn end_service_visit(
        &self,
        agent_idx: usize,
        agents: &mut AgentSystem,
        allocator: &BuildingAllocator,
    ) -> bool {
        let catalog = load_runtime_economy_catalog()
            .unwrap_or_else(|err| panic!("could not load built-in runtime economy catalog: {err}"));
        if agent_can_be_returned_from_visible_service_visit(
            agent_idx,
            agents,
            &self.households,
            allocator,
            &catalog,
        ) {
            let home_idx = agents.home_building[agent_idx];
            agents.planned_target_building[agent_idx] = home_idx;
            agents.planned_activity[agent_idx] = ACTIVITY_HOME;
            return false;
        }
        // Still on its way to the service building.
        agents.activity[agent_idx] == ACTIVITY_SHOPPING
            && agents.transit[agent_idx] != TRANSIT_IN_BUILDING
            && agents.current_building[agent_idx] != agents.home_building[agent_idx]
    }

    /// Whether agent `agent_idx` is a service visitor on its way to its service building, as
    /// [`Self::end_service_visit`] finds one still travelling; a shopper on its trip or a
    /// freight carrier, which shares the activity, is not, nor a visitor whose visit ended with
    /// its plan home and whose building went before it left (`PERF-40`). O(1).
    pub(crate) fn visitor_on_its_way(&self, agent_idx: usize, agents: &AgentSystem) -> bool {
        agents.household_id[agent_idx] != usize::MAX
            && agents.freight_shipment_id[agent_idx] == u64::MAX
            && agents.planned_target_building[agent_idx] == usize::MAX
            && agents.activity[agent_idx] == ACTIVITY_SHOPPING
            && agents.transit[agent_idx] != TRANSIT_IN_BUILDING
            && agents.current_building[agent_idx] != agents.home_building[agent_idx]
            && !active_household_replenishment_carrier(agent_idx, agents, &self.households)
    }

    /// Queues household `household_id`'s visible service visit at its hourly phase in the
    /// hour of `slot` (`SIM-02-J`) when the hour's sampled draw picks it, unless an hour of
    /// visits already waits or the hour's front lists no store of the drawn service. The request
    /// does not name the service: its slot gives the same draw again when it is served.
    /// O(visited services).
    pub(super) fn request_service_visit(
        &mut self,
        household_id: usize,
        slot: u64,
        catalog: &RuntimeEconomyCatalog,
        allocator: &BuildingAllocator,
    ) {
        if self.visit_requests.len() >= VISIBLE_SERVICE_VISITS_PER_HOUR as usize {
            return;
        }
        let household = &self.households[household_id];
        let Some(home) = allocator.buildings.get(household.home_building_id) else {
            return;
        };
        let home_class = home_level_index(home.level);
        let hour = slot / SLOTS_PER_HOUR;
        let draw = visit_draw(household_id, household, hour);
        if !visit_due(household, draw, catalog.visit_rate(home_class)) {
            return;
        }
        let Some(service) = drawn_service(catalog, home_class, draw) else {
            return;
        };
        if !self.destinations.lists(hour, service_kind(service)) {
            return;
        }
        self.visit_requests
            .push(slot, self.handles.handle(household_id));
    }

    /// One slot of the `visit requests` queue (`SIM-02-J`): a visit's credit accrues at
    /// `VISIBLE_SERVICE_VISITS_PER_HOUR` an hour, at most one visit's worth while nothing waits,
    /// and each whole credit serves the oldest request. Returns the requests taken. O(1)
    /// without a whole credit or a request; see [`Self::serve_visits`].
    pub(crate) fn serve_visit_requests(
        &mut self,
        slot: u64,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        parking: Option<&crate::simulation::parking::ParkingSystem>,
    ) -> usize {
        let whole = SLOTS_PER_HOUR as u32;
        self.visit_credit = (self.visit_credit + VISIBLE_SERVICE_VISITS_PER_HOUR).min(whole);
        if self.visit_credit < whole || self.visit_requests.is_empty() {
            return 0;
        }
        self.visit_credit -= whole;
        self.serve_visits(slot, 1, agents, allocator, transit_network, graph, parking)
    }

    /// Takes up to `count` visit requests and sends each household's first member at home to
    /// the nearest reachable store of its drawn service in the hour's destination front; the
    /// visitor is held for its departure. A request whose household left is dropped. Returns the
    /// requests taken. Each costs its household's members and at most
    /// `SERVICE_VISIT_ROUTE_SCAN_CANDIDATES` inspected stores and as many passed over because
    /// they closed, after a front built at once if the hour had none.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn serve_visits(
        &mut self,
        slot: u64,
        count: usize,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        parking: Option<&crate::simulation::parking::ParkingSystem>,
    ) -> usize {
        let mut taken = 0;
        let mut batch = std::mem::take(&mut self.visit_batch);
        batch.clear();
        while taken < count {
            let Some((queued_slot, handle)) = self.visit_requests.pop() else {
                break;
            };
            taken += 1;
            if let Some(household_id) = self.handles.resolve(handle) {
                batch.push((queued_slot, household_id));
            }
        }
        if !batch.is_empty() {
            self.plan_and_hold_visits(slot, &batch, agents, allocator, transit_network, graph, parking);
        }
        self.visit_batch = batch;
        self.visit_queue_stats
            .record_slot(taken, self.visit_requests.len());
        taken
    }

    // Plans the visits of `batch`, request slots and households in queue order, in parallel, then
    // holds the visitors whose plans still hold, in that order.
    #[allow(clippy::too_many_arguments)]
    fn plan_and_hold_visits(
        &mut self,
        slot: u64,
        batch: &[(u64, usize)],
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        parking: Option<&crate::simulation::parking::ParkingSystem>,
    ) {
        let catalog = load_runtime_economy_catalog()
            .unwrap_or_else(|err| panic!("could not load built-in runtime economy catalog: {err}"));
        if catalog.visited_services().is_empty() {
            return;
        }
        agents.register_appended_household_members();
        let front = self.destination_front(slot, allocator, transit_network, graph, &catalog, parking);
        let walking = self.job_funding.customers.walking_proofs(transit_network);
        let speeds = self
            .destination_topology
            .max_commute_speeds(transit_network, graph);
        let mut diagnostics = std::mem::take(&mut self.visit_hour);
        diagnostics.attempts += batch.len() as u32;
        let (foot_components, car_components) = (
            self.destination_topology.foot(),
            self.destination_topology.car(),
        );
        let (households, customers) = (&self.households, &self.job_funding.customers);
        let shared_agents = &*agents;
        let shared_allocator = &*allocator;
        let plans: Vec<_> = crate::thread_pools::install(|| {
            batch
                .par_iter()
                .map_init(
                    || {
                        crate::simulation::economy::agents::tick::TripQueryScratch::prepare_thread(transit_network, graph);
                        Vec::with_capacity(SERVICE_VISIT_SEARCH_CANDIDATES)
                    },
                    |candidates, &(queued_slot, household_id)| {
                        let mut diagnostics = ServiceVisitDiagnostics::default();
                        let visitor = first_eligible_shopper(
                            shared_agents,
                            household_id,
                            &households[household_id],
                        );
                        let plan = if visitor == usize::MAX {
                            diagnostics.failed_no_shopper += 1;
                            None
                        } else if let Some(index) = requested_service(
                            queued_slot,
                            household_id,
                            &households[household_id],
                            &catalog,
                            shared_allocator,
                        ) {
                            let service = catalog.visited_services()[index];
                            let service_index = ServiceVisitIndex {
                                services: &front.services[index],
                                catalog: &catalog,
                                resource_runtime_id: service.resource,
                                by_car: service.by_car,
                                walking: if service.by_car { None } else { walking },
                            };
                            plan_visible_service_visit(
                                household_id,
                                visitor,
                                shared_agents,
                                shared_allocator,
                                &service_index,
                                speeds,
                                customers,
                                transit_network,
                                graph,
                                foot_components,
                                car_components,
                                candidates,
                                &mut diagnostics,
                                parking,
                            )
                        } else {
                            diagnostics.failed_no_service_candidates += 1;
                            None
                        };
                        (plan, diagnostics)
                    },
                )
                .collect()
        });
        for (plan, plan_diagnostics) in plans {
            diagnostics.merge(plan_diagnostics);
            let Some(plan) = plan else {
                continue;
            };
            if !service_plan_still_valid(plan, &self.households, agents, allocator) {
                continue;
            }
            agents.planned_target_building[plan.visitor_agent_id] = plan.service_building_id;
            agents.planned_activity[plan.visitor_agent_id] = ACTIVITY_SHOPPING;
            // The visitor waits at home for its departure (`SIM-02-E`).
            agents.hold_departure(plan.visitor_agent_id);
            self.held_visitors
                .push(agents.agent_handle(plan.visitor_agent_id));
            diagnostics.successes += 1;
        }
        self.visit_hour = diagnostics;
        self.destinations.restore_front(front);
    }

    /// Logs and resets the hour's visit outcomes.
    pub(super) fn close_visit_hour(&mut self) {
        let diagnostics = std::mem::take(&mut self.visit_hour);
        let queue = std::mem::take(&mut self.visit_queue_stats);
        if diagnostics.has_signal() || queue.taken > 0 {
            log_service_visit_diagnostics(&queue, &diagnostics);
        }
    }

    #[cfg(test)]
    pub(super) fn run_visible_service_visits_for_test(
        &mut self,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        absolute_hour: u32,
    ) {
        // One hour: visits end, every drawn household's visitor leaves at once.
        for agent_idx in 0..agents.len() {
            self.end_service_visit(agent_idx, agents, allocator);
        }
        let slot = u64::from(absolute_hour) * SLOTS_PER_HOUR;
        self.queue_every_household_for_test(slot, agents, allocator);
        self.restock_requests.clear();
        self.serve_visits(slot, usize::MAX, agents, allocator, transit_network, graph, None);
        for visitor in std::mem::take(&mut self.held_visitors) {
            if let Some(agent_idx) = agents.resolve_agent(visitor) {
                agents.release_departure(agent_idx);
            }
        }
    }
}

fn log_service_visit_diagnostics(queue: &QueueStats, diagnostics: &ServiceVisitDiagnostics) {
    debug_log!(
        "economy",
        "visible service visit diagnostics: {} attempts={} success={} returns={} candidates={} no_service_candidates={} no_shopper={} no_car={} rejected_unreachable={} rejected_outside_shortlist={} estimates={}",
        queue,
        diagnostics.attempts,
        diagnostics.successes,
        diagnostics.returns_scheduled,
        diagnostics.candidate_count,
        diagnostics.failed_no_service_candidates,
        diagnostics.failed_no_shopper,
        diagnostics.failed_no_car,
        diagnostics.scan.rejected_unreachable,
        diagnostics.scan.rejected_outside_shortlist,
        diagnostics.scan.estimates
    );
}

// Household `household_id`'s visit draw of absolute hour `hour`: a stable hash of household,
// home and hour. O(1).
fn visit_draw(household_id: usize, household: &Household, hour: u64) -> u64 {
    stable_service_visit_hash(
        household_id as u64,
        household.home_building_id as u64,
        u64::from(hour as u32),
    )
}

// The visited service `draw` picks for a home of `home_class`, by its position in the catalog:
// each the class buys in proportion to its rate, by bits of the draw that `visit_due` does not
// read. `None` when the class buys none. O(visited services).
fn drawn_service(catalog: &RuntimeEconomyCatalog, home_class: usize, draw: u64) -> Option<usize> {
    let mut left = stable_hash_unit_interval(draw << 24) * catalog.visit_rate(home_class);
    let mut picked = None;
    for (position, service) in catalog.visited_services().iter().enumerate() {
        if service.home_class_min > home_class || service.rate_per_resident <= 0.0 {
            continue;
        }
        picked = Some(position);
        if left < service.rate_per_resident {
            break;
        }
        left -= service.rate_per_resident;
    }
    picked
}

// The service of household `household_id`'s visit request of `queued_slot`: the draw it was
// queued with, among what its home buys now. O(visited services).
pub(super) fn requested_service(
    queued_slot: u64,
    household_id: usize,
    household: &Household,
    catalog: &RuntimeEconomyCatalog,
    allocator: &BuildingAllocator,
) -> Option<usize> {
    let home = allocator.buildings.get(household.home_building_id)?;
    let draw = visit_draw(household_id, household, queued_slot / SLOTS_PER_HOUR);
    drawn_service(catalog, home_level_index(home.level), draw)
}

// Whether `draw` gives the housed `household` a visible service visit: a stocked household with
// money and no restock pending, picked with its members' hourly visit probability. O(1).
fn visit_due(household: &Household, draw: u64, visit_rate_per_resident: f32) -> bool {
    if visit_rate_per_resident <= 0.0
        || household.member_count == 0
        || household.budget <= 0.0
        || household.stock_days == 0.0
        || !matches!(
            household.replenishment_state,
            REPLENISHMENT_STABLE | REPLENISHMENT_FULFILLED
        )
    {
        return false;
    }
    let hourly_visit_probability =
        household.member_count as f32 * visit_rate_per_resident / OPERATIONAL_HOURS_PER_DAY;
    hourly_visit_probability > 0.0
        && (hourly_visit_probability >= 1.0
            || stable_hash_unit_interval(draw) < hourly_visit_probability)
}

#[allow(clippy::too_many_arguments)]
fn plan_visible_service_visit(
    household_id: usize,
    visitor_agent_id: usize,
    agents: &AgentSystem,
    allocator: &BuildingAllocator,
    service_index: &ServiceVisitIndex,
    speeds: [f32; 2],
    customers: &crate::simulation::economy::customers::ConsumerMarket,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    foot_components: &ModeComponentIndex,
    car_components: &ModeComponentIndex,
    candidates: &mut Vec<usize>,
    diagnostics: &mut ServiceVisitDiagnostics,
    parking: Option<&crate::simulation::parking::ParkingSystem>,
) -> Option<ServiceVisitPlan> {
    let mobility = parking.map(|parking| ResidentMobility::for_agent(parking, agents, visitor_agent_id));
    let has_car = mobility.map_or(agents.has_car[visitor_agent_id], |m| m.eligible);
    if service_index.by_car && !has_car {
        diagnostics.failed_no_car += 1;
        return None;
    }
    if !service_index.services.has_any() {
        diagnostics.failed_no_service_candidates += 1;
        return None;
    }
    let bounds = ModeBounds {
        speeds,
        destination_door_offset: service_index.services.max_door_offset(allocator),
    };
    let home_idx = agents.home_building[visitor_agent_id];
    let home_access = if service_index.by_car {
        None
    } else {
        customers.household_walking_access(household_id, home_idx, allocator, transit_network)
    };
    service_index.fill_route_feasible_candidates(
        home_idx,
        home_access,
        has_car,
        bounds,
        allocator,
        transit_network,
        graph,
        foot_components,
        car_components,
        &agents.pathfind_count,
        candidates,
        diagnostics,
        mobility,
    );
    diagnostics.candidate_count += candidates.len() as u32;
    let Some(&service_building_id) = candidates.first() else {
        diagnostics.failed_no_service_candidates += 1;
        return None;
    };
    Some(ServiceVisitPlan {
        household_id,
        visitor_agent_id,
        service_building_id,
    })
}

fn service_plan_still_valid(
    plan: ServiceVisitPlan,
    households: &[Household],
    agents: &AgentSystem,
    allocator: &BuildingAllocator,
) -> bool {
    let Some(household) = households.get(plan.household_id) else {
        return false;
    };
    plan.visitor_agent_id < agents.len()
        && plan.service_building_id < allocator.buildings.len()
        && agents.household_id[plan.visitor_agent_id] == plan.household_id
        && agents.transit[plan.visitor_agent_id] == TRANSIT_IN_BUILDING
        && agents.activity[plan.visitor_agent_id] == ACTIVITY_HOME
        && agents.current_building[plan.visitor_agent_id] == household.home_building_id
        && agents.home_building[plan.visitor_agent_id] == household.home_building_id
        && agents.planned_target_building[plan.visitor_agent_id] == usize::MAX
        && agents.target_building[plan.visitor_agent_id] == usize::MAX
}

fn agent_can_be_returned_from_visible_service_visit(
    agent_idx: usize,
    agents: &AgentSystem,
    households: &[Household],
    allocator: &BuildingAllocator,
    catalog: &RuntimeEconomyCatalog,
) -> bool {
    if agent_idx >= agents.len()
        || agents.transit[agent_idx] != TRANSIT_IN_BUILDING
        || agents.activity[agent_idx] != ACTIVITY_SHOPPING
        || agents.planned_target_building[agent_idx] != usize::MAX
        || agents.target_building[agent_idx] != usize::MAX
        || agents.home_building[agent_idx] >= allocator.buildings.len()
        || agents.current_building[agent_idx] == agents.home_building[agent_idx]
        || active_household_replenishment_carrier(agent_idx, agents, households)
    {
        return false;
    }
    allocator
        .buildings
        .get(agents.current_building[agent_idx])
        .is_some_and(|building| {
            sells_visited_service(catalog, building)
        })
}

// Whether agent `agent_idx` is its household's shopper with a purchase under way. O(1).
pub(super) fn active_household_replenishment_carrier(
    agent_idx: usize,
    agents: &AgentSystem,
    households: &[Household],
) -> bool {
    let household_id = agents.household_id[agent_idx];
    let Some(household) = households.get(household_id) else {
        return false;
    };
    agents.resolve_agent(household.shopping_agent) == Some(agent_idx)
        && matches!(
            household.replenishment_state,
            REPLENISHMENT_SHOPPING_TO_STORE | REPLENISHMENT_SHOPPING_RETURNING
        )
}

// Whether `building` is a service store of a visited service. O(visited services × outputs).
fn sells_visited_service(catalog: &RuntimeEconomyCatalog, building: &Building) -> bool {
    catalog
        .profile_by_runtime_id(building.economy_profile_runtime_id)
        .is_some_and(|profile| {
            profile.kind == EconomyProfileRuntimeKind::ServiceStore
                && catalog
                    .visited_services()
                    .iter()
                    .any(|service| profile.output_port(service.resource).is_some())
        })
}

fn stable_service_visit_hash(household_id: u64, home_building_id: u64, absolute_hour: u64) -> u64 {
    mix_u64(
        household_id
            ^ home_building_id.rotate_left(21)
            ^ absolute_hour.rotate_left(42)
            ^ 0x54D2_9B62_1BC7_6A93,
    )
}

fn stable_hash_unit_interval(hash: u64) -> f32 {
    let sample = ((hash >> 40) & 0x00FF_FFFF) as u32;
    sample as f32 / 16_777_216.0
}

fn mix_u64(mut value: u64) -> u64 {
    value ^= value >> 30;
    value = value.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value ^= value >> 27;
    value = value.wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}
