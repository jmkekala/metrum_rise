// SPDX-License-Identifier: GPL-3.0-or-later

//! Building-origin trip planning and commute estimates.

use super::super::super::{
    ACCESS_FREIGHT_BORDER_DESTINATION, ACCESS_PLAN_VALID, MODE_CAR, MODE_WALK,
};
use super::super::access::{
    frontage_time_s, local_access_distance, local_access_time_s,
    projected_lane_distance_for_entrance,
};
use super::super::lane_nav::lane_terminal_node;
use super::candidate::{
    NODE_RANK_PAIRS, NODE_RANKS, PlannedTripCandidate, TripEnd, TripLeg,
    best_trip_candidate_for_mode, build_exact_path, build_exact_path_for_candidate,
    candidate_better,
    candidate_lane_id, entrance_pair_supports_mode, mode_choice_cost_for,
    price_trip_without_network,
};
use super::candidate::{SharedNetworkQuotes, TripQueryScratch};
use super::types::BuiltTripPlan;
use crate::simulation::buildings::allocator::{BuildingAllocator, BuildingEntrance};
use crate::simulation::economy::agents::cycling::{FootTrip, takes_bicycle};
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use std::sync::atomic::{AtomicU32, Ordering};

const BOUND_ROUNDING_MARGIN: f32 = 1.0e-3;

/// Builds a full plan for a trip that starts inside a building.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_building_origin_trip(
    current_building: usize,
    target_building: usize,
    activity: u8,
    has_car: bool,
    allocator: &BuildingAllocator,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    pathfind_count: &AtomicU32,
) -> Option<BuiltTripPlan> {
    let mut chosen = building_trip_candidate(
        current_building,
        target_building,
        has_car,
        allocator,
        transit_network,
        graph,
        pathfind_count,
    )?;

    let target_zone = allocator.buildings[target_building].zone_type;
    let (current_path, access_flags) = build_exact_path_for_candidate(
        &mut chosen,
        target_building,
        target_zone,
        transit_network,
        graph,
        pathfind_count,
    )?;

    Some(BuiltTripPlan {
        mode: chosen.mode,
        target_building,
        activity,
        seconds: chosen.total_cost_s,
        planned_attach_node: chosen.planned_attach_node,
        planned_detach_node: chosen.planned_detach_node,
        planned_attach_lane_id: chosen.planned_attach_lane_id,
        planned_detach_lane_id: chosen.planned_detach_lane_id,
        planned_attach_lane_d: chosen.planned_attach_lane_d,
        planned_detach_lane_d: chosen.planned_detach_lane_d,
        current_path,
        access_flags,
    })
}

/// Builds a freight carrier's car plan from `origin` to `destination`, entrances of its own
/// (`PARK-20`): a building's door to a freight gate, or a freight gate to a door or a gate. No
/// flow field (they lead from doors' lane points to doors) is read: the route is the CCH's.
/// `None` when no car route joins them; the caller then plans from or to the door. O(4
/// candidate quotes + one route), as the door's plan.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_car_trip_between_entrances(
    origin: &BuildingEntrance,
    target_building: usize,
    activity: u8,
    destination: &BuildingEntrance,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    pathfind_count: &AtomicU32,
) -> Option<BuiltTripPlan> {
    if !entrance_pair_supports_mode(MODE_CAR, true, origin, destination) {
        return None;
    }
    let mut chosen = best_trip_candidate_for_mode(
        MODE_CAR,
        origin,
        destination,
        transit_network,
        graph,
        pathfind_count,
    )?;
    let (current_path, access_flags) =
        build_exact_path(&mut chosen, None, transit_network, graph, pathfind_count)?;
    Some(BuiltTripPlan {
        mode: MODE_CAR,
        target_building,
        activity,
        seconds: chosen.total_cost_s,
        planned_attach_node: chosen.planned_attach_node,
        planned_detach_node: chosen.planned_detach_node,
        planned_attach_lane_id: chosen.planned_attach_lane_id,
        planned_detach_lane_id: chosen.planned_detach_lane_id,
        planned_attach_lane_d: chosen.planned_attach_lane_d,
        planned_detach_lane_d: chosen.planned_detach_lane_d,
        current_path,
        access_flags,
    })
}

// Every returned candidate has an exact CCH/connector proof. Feasibility callers can
// use that proof without allocating the persistent route that only a travelling agent needs.
fn building_trip_candidate(
    current_building: usize,
    target_building: usize,
    has_car: bool,
    allocator: &BuildingAllocator,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    pathfind_count: &AtomicU32,
) -> Option<PlannedTripCandidate> {
    if current_building >= allocator.buildings.len()
        || target_building >= allocator.buildings.len()
        || current_building >= allocator.entrances.len()
        || target_building >= allocator.entrances.len()
    {
        return None;
    }

    let origin_entrance = &allocator.entrances[current_building];
    let destination_entrance = &allocator.entrances[target_building];
    let best_walk =
        if entrance_pair_supports_mode(MODE_WALK, has_car, origin_entrance, destination_entrance) {
            best_trip_candidate_for_mode(
                MODE_WALK,
                origin_entrance,
                destination_entrance,
                transit_network,
                graph,
                pathfind_count,
            )
        } else {
            None
        };
    let best_car =
        if entrance_pair_supports_mode(MODE_CAR, has_car, origin_entrance, destination_entrance) {
            best_trip_candidate_for_mode(
                MODE_CAR,
                origin_entrance,
                destination_entrance,
                transit_network,
                graph,
                pathfind_count,
            )
        } else {
            None
        };

    Some(match (best_walk, best_car) {
        (None, None) => return None,
        (Some(walk), None) => walk,
        (None, Some(car)) => car,
        (Some(walk), Some(car)) => {
            if walk.mode_choice_cost_s <= car.mode_choice_cost_s {
                walk
            } else {
                car
            }
        }
    })
}

/// Builds a full car plan from a building door to an outside-world border node.
pub(crate) fn plan_building_to_border_trip(
    current_building: usize,
    border_node: u32,
    allocator: &BuildingAllocator,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    pathfind_count: &AtomicU32,
) -> Option<BuiltTripPlan> {
    if current_building >= allocator.buildings.len()
        || current_building >= allocator.entrances.len()
        || border_node as usize >= graph.node_count()
    {
        return None;
    }

    plan_entrance_to_border_trip(
        &allocator.entrances[current_building],
        border_node,
        transit_network,
        graph,
        pathfind_count,
    )
}

/// [`plan_building_to_border_trip`] from `origin_entrance`, a door's or a freight gate's
/// (`PARK-20`, a truck leaving a dock). O(2 candidate routes), as the door's plan.
pub(crate) fn plan_entrance_to_border_trip(
    origin_entrance: &BuildingEntrance,
    border_node: u32,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    pathfind_count: &AtomicU32,
) -> Option<BuiltTripPlan> {
    if border_node as usize >= graph.node_count()
        || origin_entrance.edge_idx >= graph.edge_count()
        || graph.edge(origin_entrance.edge_idx).deleted
    {
        return None;
    }

    let origin_edge = graph.edge(origin_entrance.edge_idx);
    TripQueryScratch::with_routes(|scratch| {
        let mut best_candidate: Option<PlannedTripCandidate> = None;
        for origin_rank in super::candidate::NODE_RANKS {
            let planned_attach_node = if origin_rank == 0 {
                origin_edge.start_node
            } else {
                origin_edge.end_node
            };
            let planned_attach_lane_id =
                candidate_lane_id(MODE_CAR, origin_entrance, origin_rank == 0, true);
            if planned_attach_lane_id == usize::MAX {
                continue;
            }
            if lane_terminal_node(planned_attach_lane_id, transit_network, graph)?
                != planned_attach_node
            {
                continue;
            }

            let planned_attach_lane_d = projected_lane_distance_for_entrance(
                origin_entrance,
                planned_attach_lane_id,
                transit_network,
                graph,
            )?;
            let egress_local_time_s = local_access_time_s(
                local_access_distance(
                    MODE_CAR,
                    origin_entrance,
                    planned_attach_lane_id,
                    planned_attach_lane_d,
                    transit_network,
                    graph,
                )?,
                MODE_CAR,
            );
            let origin_frontage_time_s = frontage_time_s(
                MODE_CAR,
                planned_attach_lane_id,
                planned_attach_lane_d,
                true,
                transit_network,
                graph,
            )?;

            let network_path_time_s = if planned_attach_node == border_node {
                0.0
            } else {
                pathfind_count.fetch_add(1, Ordering::Relaxed);
                scratch.cch_cost(
                    planned_attach_node,
                    border_node,
                    origin_entrance.edge_idx,
                    usize::MAX,
                    MODE_CAR,
                    transit_network,
                    graph,
                )?
            };
            let total_cost_s = egress_local_time_s + origin_frontage_time_s + network_path_time_s;
            if !total_cost_s.is_finite() {
                continue;
            }

            let candidate = PlannedTripCandidate {
                total_cost_s,
                mode_choice_cost_s: mode_choice_cost_for(MODE_CAR, total_cost_s),
                origin_rank,
                destination_rank: 0,
                mode: MODE_CAR,
                planned_attach_node,
                planned_detach_node: border_node,
                planned_attach_lane_id,
                planned_detach_lane_id: usize::MAX,
                planned_attach_lane_d,
                planned_detach_lane_d: 0.0,
                on_foot: FootTrip::default(),
                #[cfg(test)]
                network_path: None,
            };
            if best_candidate
                .as_ref()
                .is_none_or(|best| candidate_better(&candidate, best))
            {
                scratch.retain_network_path(planned_attach_node == border_node);
                best_candidate = Some(candidate);
            }
        }

        let chosen = best_candidate?;
        let current_path = scratch.finish_path();
        if chosen.planned_attach_node != border_node && current_path.len() < 2 {
            return None;
        }

        Some(BuiltTripPlan {
            mode: MODE_CAR,
            target_building: usize::MAX,
            activity: 2,
            seconds: chosen.total_cost_s,
            planned_attach_node: chosen.planned_attach_node,
            planned_detach_node: border_node,
            planned_attach_lane_id: chosen.planned_attach_lane_id,
            planned_detach_lane_id: usize::MAX,
            planned_attach_lane_d: chosen.planned_attach_lane_d,
            planned_detach_lane_d: 0.0,
            current_path,
            access_flags: ACCESS_PLAN_VALID | ACCESS_FREIGHT_BORDER_DESTINATION,
        })
    })
}

/// Returns whether the ordinary building-origin trip planner can build this trip.
#[allow(clippy::too_many_arguments)]
pub(crate) fn building_origin_trip_is_feasible(
    current_building: usize,
    target_building: usize,
    _activity: u8,
    has_car: bool,
    allocator: &BuildingAllocator,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    pathfind_count: &AtomicU32,
) -> bool {
    building_trip_candidate(
        current_building,
        target_building,
        has_car,
        allocator,
        transit_network,
        graph,
        pathfind_count,
    )
    .is_some()
}

/// Estimates physical travel seconds, rounded up and saturated to the commute-cache range.
#[allow(clippy::too_many_arguments)]
pub(crate) fn estimate_building_origin_trip_seconds(
    current_building: usize,
    target_building: usize,
    has_car: bool,
    allocator: &BuildingAllocator,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    pathfind_count: &AtomicU32,
    shared: Option<&SharedNetworkQuotes>,
) -> Option<u16> {
    TripQueryScratch::with(transit_network, graph, |scratch| {
        estimate_building_origin_trip_seconds_with_scratch(
            current_building,
            target_building,
            has_car,
            allocator,
            transit_network,
            graph,
            pathfind_count,
            shared,
            scratch,
        )
    })
}

/// Estimates a building-origin trip using caller-owned prepared scratch.
///
/// The caller must invoke [`TripQueryScratch::prepare`] (or
/// [`TripQueryScratch::prepare_deferred_quotes`]) before entering a query phase. This preserves
/// the exact candidate ordering and result of [`estimate_building_origin_trip_seconds`] while
/// allowing a Rayon worker to retain route scratch across a batch.
#[allow(clippy::too_many_arguments)]
pub(crate) fn estimate_building_origin_trip_seconds_with_scratch(
    current_building: usize,
    target_building: usize,
    has_car: bool,
    allocator: &BuildingAllocator,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    pathfind_count: &AtomicU32,
    shared: Option<&SharedNetworkQuotes>,
    scratch: &mut TripQueryScratch,
) -> Option<u16> {
    let origin = BuildingTripEnds::origin(current_building, allocator, transit_network, graph);
    let destination =
        BuildingTripEnds::destination(target_building, allocator, transit_network, graph);
    match estimate_trip_seconds_with_scratch(
        &origin,
        &destination,
        has_car,
        transit_network,
        graph,
        pathfind_count,
        f32::INFINITY,
        f32::INFINITY,
        shared,
        scratch,
    ) {
        TripEstimate::Seconds(seconds) => seconds,
        TripEstimate::OverBudget => unreachable!("an unbounded estimate has no budget"),
    }
}

/// Prepared ends of one building entrance, by mode and node rank. Ordinary constructors
/// include walking and driving; walking-proof constructors leave driving slots empty.
///
/// Built once per building and reused for each trip estimate to or from it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BuildingTripEnds {
    // Indexed by mode (`MODE_WALK`, `MODE_CAR`), then node rank.
    ends: [[Option<TripEnd>; 2]; 2],
}

impl BuildingTripEnds {
    /// Ends of trips that leave `building`; empty when it has no exact entrance.
    pub(crate) fn origin(
        building: usize,
        allocator: &BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Self {
        Self::new(building, true, allocator, transit_network, graph)
    }

    /// Ends of trips that arrive at `building`; empty when it has no exact entrance.
    pub(crate) fn destination(
        building: usize,
        allocator: &BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Self {
        Self::new(building, false, allocator, transit_network, graph)
    }

    /// Walking departure/arrival geometry for feasibility proofs, without projecting car
    /// lanes. General routing must still use the ordinary all-mode ends on a failed proof.
    pub(crate) fn walking_pair(
        building: usize,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> [Self; 2] {
        if building >= allocator.buildings.len() || building >= allocator.entrances.len() {
            return Default::default();
        }
        Self::walking_pair_at_entrance(&allocator.entrances[building], network, graph)
    }

    fn new(
        building: usize,
        origin: bool,
        allocator: &BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Self {
        if building >= allocator.buildings.len() || building >= allocator.entrances.len() {
            return Self::default();
        }
        let entrance = &allocator.entrances[building];
        Self::at_entrance(entrance, origin, transit_network, graph)
    }

    /// Prepares an actual or proposed door using the ordinary trip planner's lane ends.
    /// `origin` selects departure access; arrival access must be prepared separately.
    pub(crate) fn at_entrance(
        entrance: &BuildingEntrance,
        origin: bool,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Self {
        Self::at_entrance_for_modes(
            entrance,
            origin,
            transit_network,
            graph,
            &[MODE_WALK, MODE_CAR],
        )
    }

    /// Pedestrian departure/arrival ends of an actual or proposed door, sharing projection.
    /// Car fallback must prepare the complete ends through [`Self::at_entrance`].
    pub(crate) fn walking_pair_at_entrance(
        entrance: &BuildingEntrance,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> [Self; 2] {
        TripEnd::pair(MODE_WALK, entrance, network, graph).map(|walk| {
            let mut ends = Self::default();
            ends.ends[usize::from(MODE_WALK)] = walk;
            ends
        })
    }

    fn at_entrance_for_modes(
        entrance: &BuildingEntrance,
        origin: bool,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        modes: &[u8],
    ) -> Self {
        let mut ends = Self::default();
        if entrance.edge_idx >= graph.edge_count() || graph.edge(entrance.edge_idx).deleted {
            return ends;
        }
        for &mode in modes {
            for rank in NODE_RANKS {
                ends.ends[usize::from(mode)][usize::from(rank)] =
                    TripEnd::new(mode, rank, entrance, origin, transit_network, graph);
            }
        }
        ends
    }

    fn get(&self, mode: u8, rank: u8) -> Option<&TripEnd> {
        self.ends[usize::from(mode)][usize::from(rank)].as_ref()
    }

    /// Proves a directed walking trip from a cached cyclic lane component in O(1).
    /// False means unproven, not unreachable; callers must retain ordinary route fallback.
    pub(crate) fn has_proven_walk_to(
        &self,
        destination: &Self,
        reachability: &super::reachability::PedestrianReachability,
    ) -> bool {
        NODE_RANK_PAIRS.into_iter().any(|(from, to)| {
            self.get(MODE_WALK, from)
                .zip(destination.get(MODE_WALK, to))
                .is_some_and(|(from, to)| from.has_proven_walk_to(to, reachability))
        })
    }

    /// Cyclic pedestrian groups for the two validated lane ends; MAX means unproven.
    /// Caching these two ids avoids rebuilding door geometry for each family quote.
    pub(crate) fn walking_groups(
        &self,
        reachability: &super::reachability::PedestrianReachability,
    ) -> [usize; 2] {
        NODE_RANKS.map(|rank| {
            self.get(MODE_WALK, rank)
                .map_or(usize::MAX, |end| end.walking_group(reachability))
        })
    }

    /// Tests shopping feasibility with the ordinary direct-leg rules and exact network
    /// reachability. Cost-only CCH and connector traversal reuse prepared search storage.
    pub(crate) fn can_reach(
        &self,
        destination: &Self,
        has_car: bool,
        network: &TransitNetwork,
        graph: &RegionGraph,
        walking: &mut super::reachability::PedestrianReachability,
        query: &mut crate::simulation::pathing::cch::CchQueryScratch,
    ) -> bool {
        for mode in [MODE_WALK, MODE_CAR] {
            if mode == MODE_CAR && !has_car {
                continue;
            }
            for (from, to) in NODE_RANK_PAIRS {
                let (Some(origin), Some(destination)) =
                    (self.get(mode, from), destination.get(mode, to))
                else {
                    continue;
                };
                match price_trip_without_network(
                    mode,
                    from,
                    to,
                    origin,
                    destination,
                    network,
                    graph,
                    f32::INFINITY,
                ) {
                    TripLeg::Priced(Some(_)) => return true,
                    TripLeg::Priced(None) => {}
                    TripLeg::Network { .. } => {
                        if super::candidate::network_leg_is_reachable(
                            mode,
                            origin,
                            destination,
                            network,
                            graph,
                            walking,
                            query,
                        ) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// Validated attachment nodes and their frontage edges for both ranks of one travel mode,
    /// used as exit-aware batch query targets.
    pub(crate) fn network_targets(&self, mode: u8) -> [Option<(u32, usize)>; 2] {
        NODE_RANKS.map(|rank| {
            self.get(mode, rank)
                .map(|end| (end.network_node(), end.frontage_edge()))
        })
    }

    fn present(&self) -> impl Iterator<Item = &TripEnd> {
        self.ends.iter().flatten().flatten()
    }

    /// Largest distance from `(x, y)` to a network node this building's trips can use.
    pub(crate) fn max_node_distance(&self, x: f32, y: f32) -> f32 {
        self.present()
            .map(|end| node_distance(end, x, y))
            .fold(0.0, f32::max)
    }

    /// Lower bound of the travel time from this origin to any destination `distance_m` from
    /// `(x, y)` whose own network nodes lie within `destination_node_slack_m` of it.
    ///
    /// Network legs are bounded by straight-line travel at `network_speed_bound_ms`, which must
    /// not be below any speed the route cost uses. Destination access counts as zero.
    pub(crate) fn lower_bound_seconds_to_distance(
        &self,
        has_car: bool,
        x: f32,
        y: f32,
        distance_m: f32,
        destination_node_slack_m: f32,
        network_speed_bound_ms: f32,
    ) -> f32 {
        // Within this reach a destination can share a node or a frontage with the origin, and
        // those trips skip the network.
        if distance_m <= self.max_node_distance(x, y) + destination_node_slack_m {
            return 0.0;
        }
        let modes: &[u8] = if has_car {
            &[MODE_WALK, MODE_CAR]
        } else {
            &[MODE_WALK]
        };
        let mut bound = f32::INFINITY;
        for &mode in modes {
            for rank in NODE_RANKS {
                let Some(end) = self.get(mode, rank) else {
                    continue;
                };
                let Some(departure_s) = end.network_departure_s() else {
                    continue;
                };
                let network_m = distance_m - node_distance(end, x, y) - destination_node_slack_m;
                bound = bound.min(departure_s + network_m / network_speed_bound_ms);
            }
        }
        bound
    }
}

fn node_distance(end: &TripEnd, x: f32, y: f32) -> f32 {
    let (node_x, node_z) = end.node_pos();
    (node_x - x).hypot(node_z - y)
}

/// Result of a commute estimate that may stop once it cannot come in under a budget.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TripEstimate {
    /// The exact estimate: rounded-up seconds, or `None` when no mode reaches the destination.
    Seconds(Option<u16>),
    /// The trip takes longer than the budget whichever mode wins.
    OverBudget,
}

/// Estimates door-to-door seconds between two prepared buildings, as
/// [`estimate_building_origin_trip_seconds`] does, without network queries that cannot change the
/// result.
///
/// Every candidate first gets a lower bound from its exact access terms and straight-line travel
/// at `network_speed_bound_ms` between its network nodes. Candidates are routed in bound order and
/// skipped once their bound loses to the best mode-choice cost found, so the chosen candidate is
/// the one an exhaustive search picks. When every bound exceeds `budget_s` the result is
/// [`TripEstimate::OverBudget`] without any query. `shared` lends network legs priced by other
/// workers or earlier passes; it never changes the estimate.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn estimate_trip_seconds_between(
    origin: &BuildingTripEnds,
    destination: &BuildingTripEnds,
    has_car: bool,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    pathfind_count: &AtomicU32,
    network_speed_bound_ms: f32,
    budget_s: f32,
    shared: Option<&SharedNetworkQuotes>,
) -> TripEstimate {
    super::candidate::TripQueryScratch::with(transit_network, graph, |scratch| {
        estimate_trip_seconds_with_scratch(
            origin,
            destination,
            has_car,
            transit_network,
            graph,
            pathfind_count,
            network_speed_bound_ms,
            budget_s,
            shared,
            scratch,
        )
    })
}

/// Estimates a trip from prepared building ends using caller-owned query scratch.
///
/// The caller must prepare `scratch` for the current network and graph before calling. The
/// Uses the same exact candidate ordering as the full trip planner.
#[allow(clippy::too_many_arguments)]
pub(crate) fn estimate_trip_seconds_with_scratch(
    origin: &BuildingTripEnds,
    destination: &BuildingTripEnds,
    has_car: bool,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    pathfind_count: &AtomicU32,
    network_speed_bound_ms: f32,
    budget_s: f32,
    shared: Option<&SharedNetworkQuotes>,
    scratch: &mut TripQueryScratch,
) -> TripEstimate {
    match choose_trip_with_scratch(
        origin,
        destination,
        has_car,
        transit_network,
        graph,
        pathfind_count,
        network_speed_bound_ms,
        budget_s,
        shared,
        scratch,
    ) {
        Ok(best) => TripEstimate::Seconds(best.map(|candidate| {
            candidate.total_cost_s.ceil().clamp(1.0, u16::MAX as f32) as u16
        })),
        Err(OverBudget) => TripEstimate::OverBudget,
    }
}

/// Every way to make the trip is over its budget.
pub(super) struct OverBudget;

/// A trip as the mode choice left it: its price, and what a way on foot is made of.
pub(super) struct ChosenTrip {
    /// Physical seconds at the mean walking speed, or driving.
    pub(super) seconds: f32,
    /// The way when it goes on foot; `None` for a drive.
    pub(super) on_foot: Option<FootTrip>,
}

impl ChosenTrip {
    // The seconds from leaving to being there for the resident of `schedule_seed` and
    // `rider_group` (`ROAD-154`): on foot what the way takes at its own speeds, walked or ridden
    // by the very rule it sets off by. O(1).
    fn commute_seconds(&self, schedule_seed: u32, rider_group: u8) -> u16 {
        let seconds = self.on_foot.map_or(self.seconds, |way| {
            way.seconds(schedule_seed, takes_bicycle(schedule_seed, rider_group, self.seconds))
        });
        seconds.ceil().clamp(1.0, f32::from(u16::MAX)) as u16
    }
}

/// The seconds a resident's commute from `home` to `work` takes from leaving to being there, by
/// the mode it will choose: the choice and its route queries are those of the estimates that price
/// at the mean walk, and only the chosen way on foot is timed as it is walked or ridden
/// (`ROAD-154`). With `parking` the car starts and ends at its bays. O(k + Q), no allocation.
#[allow(clippy::too_many_arguments)]
pub(crate) fn estimate_commute_seconds(
    home: usize,
    work: usize,
    has_car: bool,
    schedule_seed: u32,
    rider_group: u8,
    allocator: &BuildingAllocator,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    pathfind_count: &AtomicU32,
    parking: Option<(
        &crate::simulation::parking::ParkingSystem,
        crate::simulation::core::handles::Handle<crate::simulation::parking::Vehicle>,
        Option<&SharedNetworkQuotes>,
    )>,
) -> Option<u16> {
    let chosen = if let Some((parking, car, shared)) = parking {
        super::parking::choose_parking_trip(
            home,
            work,
            car,
            has_car,
            parking,
            allocator,
            transit_network,
            graph,
            pathfind_count,
            f32::INFINITY,
            shared,
        )
    } else {
        let origin = BuildingTripEnds::origin(home, allocator, transit_network, graph);
        let destination = BuildingTripEnds::destination(work, allocator, transit_network, graph);
        TripQueryScratch::with(transit_network, graph, |scratch| {
            choose_trip_with_scratch(
                &origin,
                &destination,
                has_car,
                transit_network,
                graph,
                pathfind_count,
                f32::INFINITY,
                f32::INFINITY,
                None,
                scratch,
            )
        })
        .map(|best| {
            best.map(|best| ChosenTrip {
                seconds: best.total_cost_s,
                on_foot: (best.mode != MODE_CAR).then_some(best.on_foot),
            })
        })
    };
    let chosen = chosen.ok().flatten()?;
    Some(chosen.commute_seconds(schedule_seed, rider_group))
}

// The candidate `estimate_trip_seconds_with_scratch` prices.
#[allow(clippy::too_many_arguments)]
fn choose_trip_with_scratch(
    origin: &BuildingTripEnds,
    destination: &BuildingTripEnds,
    has_car: bool,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    pathfind_count: &AtomicU32,
    network_speed_bound_ms: f32,
    budget_s: f32,
    shared: Option<&SharedNetworkQuotes>,
    scratch: &mut TripQueryScratch,
) -> Result<Option<PlannedTripCandidate>, OverBudget> {
    let mut best: Option<PlannedTripCandidate> = None;
    let mut networked = [(0.0_f32, MODE_WALK, 0_u8, 0_u8); 8];
    let mut networked_count = 0;
    let mut min_bound_s = f32::INFINITY;
    for mode in [MODE_WALK, MODE_CAR] {
        if mode == MODE_CAR && !has_car {
            continue;
        }
        for (origin_rank, destination_rank) in NODE_RANK_PAIRS {
            let (Some(origin_end), Some(destination_end)) = (
                origin.get(mode, origin_rank),
                destination.get(mode, destination_rank),
            ) else {
                continue;
            };
            match price_trip_without_network(
                mode,
                origin_rank,
                destination_rank,
                origin_end,
                destination_end,
                transit_network,
                graph,
                network_speed_bound_ms,
            ) {
                TripLeg::Priced(Some(candidate)) => {
                    min_bound_s = min_bound_s.min(candidate.total_cost_s);
                    if best
                        .as_ref()
                        .is_none_or(|best| candidate_better(&candidate, best))
                    {
                        best = Some(candidate);
                    }
                }
                TripLeg::Priced(None) => {}
                TripLeg::Network { lower_bound_s } => {
                    min_bound_s = min_bound_s.min(lower_bound_s);
                    networked[networked_count] = (
                        mode_choice_cost_for(mode, lower_bound_s),
                        mode,
                        origin_rank,
                        destination_rank,
                    );
                    networked_count += 1;
                }
            }
        }
    }
    if min_bound_s.is_finite() && exceeds_with_margin(min_bound_s, budget_s) {
        return Err(OverBudget);
    }

    let networked =&mut networked[..networked_count];
    networked.sort_unstable_by(|left, right| left.0.total_cmp(&right.0));
    for &(bound_mode_choice_s, mode, origin_rank, destination_rank) in networked.iter() {
        if best
            .as_ref()
            .is_some_and(|best| exceeds_with_margin(bound_mode_choice_s, best.mode_choice_cost_s))
        {
            // Later candidates have larger bounds still.
            break;
        }
        let (Some(origin_end), Some(destination_end)) = (
            origin.get(mode, origin_rank),
            destination.get(mode, destination_rank),
        ) else {
            continue;
        };
        if let Some(candidate) = scratch.combine(
            mode,
            origin_rank,
            destination_rank,
            origin_end,
            destination_end,
            transit_network,
            graph,
            pathfind_count,
            shared,
        ) && best
            .as_ref()
            .is_none_or(|best| candidate_better(&candidate, best))
        {
            best = Some(candidate);
        }
    }
    Ok(best)
}

// Route costs are f32 sums over many edges; a bound must clear the threshold by more than their
// rounding before a candidate is skipped.
fn exceeds_with_margin(bound_s: f32, threshold_s: f32) -> bool {
    bound_s > threshold_s + BOUND_ROUNDING_MARGIN * threshold_s.abs().max(1.0)
}
