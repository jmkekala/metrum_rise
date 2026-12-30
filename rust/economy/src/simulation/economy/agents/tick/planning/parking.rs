// SPDX-License-Identifier: GPL-3.0-or-later

//! Parking endpoint quotes and reusable-route materialization using ordinary exact routing.

use super::super::super::{ACCESS_PLAN_VALID, ACCESS_ZERO_HOP_NODE_PATH, MODE_CAR};
use super::candidate::{
    PlannedTripCandidate, RouteStart, SharedNetworkQuotes, TripQueryScratch, parking_candidate, walk_is_over,
};
use super::trip::{ChosenTrip, OverBudget};
use super::types::BuiltTripPlan;
use crate::simulation::buildings::allocator::BuildingEntrance;
use crate::simulation::economy::agents::cycling::FootTrip;
use crate::simulation::network::{TransitNetwork, graph::RegionGraph};
use std::sync::atomic::AtomicU32;

/// Exact endpoint quote. O(Q) route work for four endpoint pairs, independent of parking
/// candidate count. Drive costs use free-flow weights and fixed swept paths, never live traffic.
#[allow(clippy::too_many_arguments)]
pub fn quote_parking_leg(
    mode: u8,
    origin: &BuildingEntrance,
    destination: &BuildingEntrance,
    maneuvers: [f32; 2],
    network: &TransitNetwork,
    graph: &RegionGraph,
    count: &AtomicU32,
    shared: Option<&SharedNetworkQuotes>,
) -> Option<ParkingLegQuote> {
    parking_candidate(
        mode,
        origin,
        destination,
        maneuvers,
        network,
        graph,
        count,
        None,
        shared,
    )
    .map(ParkingLegQuote)
}

/// Proven endpoint pair; no persistent route allocation until the phase starts.
#[derive(Clone)]
pub struct ParkingLegQuote(PlannedTripCandidate);

impl ParkingLegQuote {
    /// The quote's every field as bits, to compare two quotes exactly.
    #[cfg(any(test, feature = "test-support"))]
    pub fn bits(&self) -> [u64; 9] {
        let c = &self.0;
        [
            u64::from(c.total_cost_s.to_bits()),
            u64::from(c.mode_choice_cost_s.to_bits()),
            u64::from(c.origin_rank) << 8 | u64::from(c.destination_rank),
            u64::from(c.mode),
            u64::from(c.planned_attach_node) << 32 | u64::from(c.planned_detach_node),
            c.planned_attach_lane_id as u64,
            c.planned_detach_lane_id as u64,
            u64::from(c.planned_attach_lane_d.to_bits()),
            u64::from(c.planned_detach_lane_d.to_bits()),
        ]
    }

    /// A walk across a plot's yard between a place and its own building's door (`PARK-40` round
    /// W3): `metres` at the quotes' walking speed, the whole cost, with no network part: no node,
    /// no lane and no route, so it materializes as a yard walk plan. O(1).
    pub(crate) fn yard(metres: f32) -> Self {
        let seconds = metres / crate::config::AGENT_WALK_SPEED_MS;
        Self(PlannedTripCandidate {
            total_cost_s: seconds,
            mode_choice_cost_s: seconds,
            origin_rank: 0,
            destination_rank: 0,
            mode: super::super::super::MODE_WALK,
            planned_attach_node: u32::MAX,
            planned_detach_node: u32::MAX,
            planned_attach_lane_id: u32::MAX as usize,
            planned_detach_lane_id: u32::MAX as usize,
            planned_attach_lane_d: 0.0,
            planned_detach_lane_d: 0.0,
            on_foot: FootTrip {
                sidewalk_m: 0.0,
                paced_m: metres,
            },
            #[cfg(test)]
            network_path: None,
        })
    }

    /// Physical travel seconds, excluding the unchanged mode-choice preference penalty.
    pub fn seconds(&self) -> f32 {
        self.0.total_cost_s
    }

    /// Cost with the existing car preference overhead; walking wins an exact tie.
    pub(crate) fn mode_choice_seconds(&self) -> f32 {
        self.0.mode_choice_cost_s
    }

    // Whether the leg stays on one lane, and whether it joins at a node with no route between.
    fn without_route(&self, network: &TransitNetwork) -> (bool, bool) {
        let c = &self.0;
        let direct = c.planned_attach_lane_id == c.planned_detach_lane_id
            && c.planned_attach_lane_d <= c.planned_detach_lane_d + 1e-6;
        let zero = !direct
            && c.planned_attach_node == c.planned_detach_node
            && (c.mode != MODE_CAR
                || network.cch_graph.vehicle_turn_permitted(
                    c.planned_attach_node,
                    network.lane_system.lanes[c.planned_attach_lane_id].edge_id,
                    network.lane_system.lanes[c.planned_detach_lane_id].edge_id,
                ));
        (direct, zero)
    }

    // The leg's node route, handed to `consume`, in the running thread's scratch. O(Q).
    fn route<T>(
        &self,
        network: &TransitNetwork,
        graph: &RegionGraph,
        consume: impl FnOnce(&[u32]) -> T,
    ) -> Result<T, &'static str> {
        let c = &self.0;
        TripQueryScratch::with_routes(|scratch| {
            scratch
                .network_path(
                    c.mode,
                    c.planned_attach_node,
                    c.planned_detach_node,
                    RouteStart::Lane(c.planned_attach_lane_id),
                    c.planned_detach_lane_id,
                    network,
                    graph,
                    consume,
                    None,
                )
                .map(|(_, value)| value)
        })
    }

    /// Appends the nodes [`Self::materialize`] would write to `nodes`, false when the leg has no
    /// route. O(route length + Q); `nodes` grows only past its largest tick so far.
    pub(crate) fn append_route(
        &self,
        nodes: &mut Vec<u32>,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> bool {
        let (direct, zero) = self.without_route(network);
        direct || zero || self.route(network, graph, |path| nodes.extend_from_slice(path)).is_ok()
    }

    /// Writes the next leg into the agent's reusable route buffer; O(route length + Q), or
    /// O(route length) with `known`, the leg's [`Self::append_route`] answer (`None` inside for
    /// no route). Capacity is prepared at a lifecycle boundary; overflow returns the needed size
    /// without allocating or truncating. The caller schedules preparation before retrying.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn materialize(
        &self,
        target: usize,
        activity: u8,
        route: &mut Vec<u32>,
        prepared_nodes: usize,
        known: Option<Option<&[u32]>>,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Result<BuiltTripPlan, usize> {
        let c = &self.0;
        let (direct, zero) = self.without_route(network);
        route.clear();
        if !direct && !zero {
            let mut accept = |path: &[u32]| {
                if prepared_nodes < path.len() {
                    return Err(path.len());
                }
                assert!(
                    route.capacity() >= path.len(),
                    "parking route preparation must precede movement"
                );
                route.extend_from_slice(path);
                Ok(())
            };
            #[cfg(all(any(test, feature = "test-support"), debug_assertions))]
            if let Some(known) = known {
                let fresh = self.route(network, graph, <[u32]>::to_vec).ok();
                assert_eq!(known, fresh.as_deref(), "a prepared route differs from the router's");
            }
            match known {
                Some(Some(path)) => accept(path)?,
                Some(None) => return Err(0),
                None => self.route(network, graph, accept).map_err(|_| 0_usize)??,
            }
        }
        Ok(BuiltTripPlan {
            mode: c.mode,
            target_building: target,
            activity,
            seconds: c.total_cost_s,
            planned_attach_node: c.planned_attach_node,
            planned_detach_node: c.planned_detach_node,
            planned_attach_lane_id: c.planned_attach_lane_id,
            planned_detach_lane_id: c.planned_detach_lane_id,
            planned_attach_lane_d: c.planned_attach_lane_d,
            planned_detach_lane_d: c.planned_detach_lane_d,
            current_path: std::mem::take(route),
            access_flags: ACCESS_PLAN_VALID | if zero { ACCESS_ZERO_HOP_NODE_PATH } else { 0 },
        })
    }
}

/// Quotes recovery from the actual road/foot-lane position. O(Q), four endpoint pairs;
/// no relocation and no allocation. A car on a junction connector is planned from the end of the
/// road that connector leads onto instead (`car_route_start`, `TRAFFIC-57`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn quote_parking_leg_from_lane(
    mode: u8,
    lane_id: usize,
    distance: f32,
    destination: &BuildingEntrance,
    pull_in_s: f32,
    network: &TransitNetwork,
    graph: &RegionGraph,
    count: &AtomicU32,
) -> Option<ParkingLegQuote> {
    let lane = network.lane_system.lanes.get(lane_id)?;
    let edge = graph.get_edge(lane.edge_id)?;
    let point = crate::simulation::buildings::allocator::BuildingAllocator::sample_pos_on_lane(
        lane, distance,
    );
    let mut origin = BuildingEntrance {
        edge_idx: lane.edge_id,
        side: if lane.is_fwd { -1 } else { 1 },
        door_pos: point,
        curb_pos: point,
        entrance_s_m:
            crate::simulation::buildings::allocator::BuildingAllocator::project_point_to_polyline_s(
                &edge.physical_geometry,
                point,
            ),
        ..Default::default()
    };
    if mode == MODE_CAR {
        if lane.is_fwd {
            origin.car_lane_fwd = lane_id;
        } else {
            origin.car_lane_bkw = lane_id;
        }
    } else if lane.is_fwd {
        origin.foot_lane_fwd = lane_id;
    } else {
        origin.foot_lane_bkw = lane_id;
    }
    parking_candidate(
        mode,
        &origin,
        destination,
        [0.0, pull_in_s],
        network,
        graph,
        count,
        Some((lane_id, distance)),
        None,
    )
    .map(ParkingLegQuote)
}

/// The walk between bay `place` (its access `bay`) and the door of building `door` (its entrance
/// `door_entrance`), towards the door when `to_door`: across the yard when the place is that
/// building's and has a yard way (`PARK-40` round W3), else the ordinary walk between the two
/// entrances. The one choice of every walk between a bay and a door, so a quote is the walk the
/// leg takes. O(1) across a yard, else `quote_parking_leg`'s O(Q).
#[allow(clippy::too_many_arguments)]
pub fn quote_bay_walk(
    place: crate::simulation::core::handles::Handle<crate::simulation::parking::Place>,
    bay: &BuildingEntrance,
    door: usize,
    door_entrance: &BuildingEntrance,
    to_door: bool,
    parking: &crate::simulation::parking::ParkingSystem,
    allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
    network: &TransitNetwork,
    graph: &RegionGraph,
    count: &AtomicU32,
    shared: Option<&SharedNetworkQuotes>,
) -> Option<ParkingLegQuote> {
    let handle = allocator.building_handles.handle(door).to_bits();
    if let Some(metres) = parking.yard_metres(place, handle) {
        return Some(ParkingLegQuote::yard(metres));
    }
    let (origin, destination) = if to_door { (bay, door_entrance) } else { (door_entrance, bay) };
    quote_parking_leg(
        super::super::super::MODE_WALK,
        origin,
        destination,
        [0.0; 2],
        network,
        graph,
        count,
        shared,
    )
}

/// Proven complete car itinerary without claims or route-vector allocation.
/// Destination selection is O(k); the three exact route quotes cost O(Q), independent of k.
#[derive(Clone)]
pub(crate) struct ParkingQuote {
    /// The household car's actual occupied bay.
    pub(crate) source: crate::simulation::core::handles::Handle<crate::simulation::parking::Place>,
    /// First free fitting bay in the destination's published walking catchment.
    pub(crate) destination:
        crate::simulation::core::handles::Handle<crate::simulation::parking::Place>,
    /// First pedestrian leg, ready for the ordinary reusable route materializer.
    pub(crate) to_car: ParkingLegQuote,
    /// Physical travel seconds for all five legs, excluding the mode-choice preference.
    pub(crate) seconds: f32,
    /// Complete cost with the unchanged driving preference penalty.
    pub(crate) mode_choice_seconds: f32,
}

#[cfg(any(test, feature = "test-support"))]
impl ParkingQuote {
    /// The quote's every field as bits, to compare two quotes exactly.
    pub(crate) fn bits(&self) -> ([u64; 4], [u64; 9]) {
        let plain = [
            self.source.to_bits(),
            self.destination.to_bits(),
            u64::from(self.seconds.to_bits()),
            u64::from(self.mode_choice_seconds.to_bits()),
        ];
        (plain, self.to_car.bits())
    }
}

/// Quotes all five resident legs at current supply and custody, without reserving. O(k + Q)
/// with prepared routing scratch and no per-candidate route queries or allocations. Callers
/// pass adult eligibility separately; a child can own a car but cannot borrow it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn quote_parking_trip(
    car: crate::simulation::core::handles::Handle<crate::simulation::parking::Vehicle>,
    borrower: crate::simulation::economy::agents::AgentHandle,
    eligible: bool,
    origin: usize,
    destination: usize,
    parking: &crate::simulation::parking::ParkingSystem,
    allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
    network: &TransitNetwork,
    graph: &RegionGraph,
    count: &AtomicU32,
    shared: Option<&SharedNetworkQuotes>,
) -> Option<ParkingQuote> {
    let (source, target) = parking_trip_bays(car, borrower, eligible, destination, parking, allocator)?;
    quote_parking_between_places(
        source,
        target,
        origin,
        destination,
        parking,
        allocator,
        network,
        graph,
        count,
        shared,
    )
}

/// The car's bay and the first free bay at `destination`, the only inputs of a trip quote that
/// current supply and custody decide, or `None` when the car cannot make the trip. O(k).
pub(crate) fn parking_trip_bays(
    car: crate::simulation::core::handles::Handle<crate::simulation::parking::Vehicle>,
    borrower: crate::simulation::economy::agents::AgentHandle,
    eligible: bool,
    destination: usize,
    parking: &crate::simulation::parking::ParkingSystem,
    allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
) -> Option<ParkingTripBays> {
    if !eligible || !parking.available_to(car, borrower) {
        return None;
    }
    let source = parking.vehicle_place(car)?;
    let candidate =
        parking.first_free_candidate(allocator.building_handles.handle(destination).to_bits())?;
    Some((source, candidate.place))
}

/// The bay a car trip leaves from and the bay it parks in.
pub(crate) type ParkingTripBays = (
    crate::simulation::core::handles::Handle<crate::simulation::parking::Place>,
    crate::simulation::core::handles::Handle<crate::simulation::parking::Place>,
);

/// Quotes all five legs between two given bays. O(Q), a pure read of the road and of the bays'
/// published access: occupancy plays no part in it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn quote_parking_between_places(
    source: crate::simulation::core::handles::Handle<crate::simulation::parking::Place>,
    target: crate::simulation::core::handles::Handle<crate::simulation::parking::Place>,
    origin: usize,
    destination: usize,
    parking: &crate::simulation::parking::ParkingSystem,
    allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
    network: &TransitNetwork,
    graph: &RegionGraph,
    count: &AtomicU32,
    shared: Option<&SharedNetworkQuotes>,
) -> Option<ParkingQuote> {
    quote_between_places_within(
        source, target, origin, destination, parking, allocator, network, graph, count,
        f32::INFINITY, shared,
    )
}

// `quote_parking_between_places`, or `None` once the drive alone takes longer than `limit_s`
// (`PERF-49`): the walks to and from the car, which only add to it, then stay unquoted.
#[allow(clippy::too_many_arguments)]
fn quote_between_places_within(
    source: crate::simulation::core::handles::Handle<crate::simulation::parking::Place>,
    target: crate::simulation::core::handles::Handle<crate::simulation::parking::Place>,
    origin: usize,
    destination: usize,
    parking: &crate::simulation::parking::ParkingSystem,
    allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
    network: &TransitNetwork,
    graph: &RegionGraph,
    count: &AtomicU32,
    limit_s: f32,
    shared: Option<&SharedNetworkQuotes>,
) -> Option<ParkingQuote> {
    let from = parking.place_entrance(source, allocator, network, graph)?;
    // No bay: the kerb stop at the door (`TRAFFIC-64`), from where the walk in is a few steps.
    let to = if target.is_none() {
        let door = allocator.entrances.get(destination)?;
        super::super::kerb_stop_entrance(door, graph, super::super::DROP_OFF_KERB_INSET_M)?
    } else {
        parking.place_entrance(target, allocator, network, graph)?
    };
    let drive = quote_parking_leg(
        MODE_CAR,
        &from,
        &to,
        [
            parking.maneuver_seconds(source),
            parking.maneuver_seconds(target),
        ],
        network,
        graph,
        count,
        shared,
    )?;
    if drive.seconds() > limit_s {
        return None;
    }
    let to_car = quote_bay_walk(
        source,
        &from,
        origin,
        allocator.entrances.get(origin)?,
        false,
        parking,
        allocator,
        network,
        graph,
        count,
        shared,
    )?;
    let to_door_s = if target.is_none() {
        0.0
    } else {
        quote_bay_walk(
            target,
            &to,
            destination,
            allocator.entrances.get(destination)?,
            true,
            parking,
            allocator,
            network,
            graph,
            count,
            shared,
        )?
        .seconds()
    };
    let walking = to_car.seconds() + to_door_s;
    Some(ParkingQuote {
        source,
        destination: target,
        seconds: walking + drive.seconds(),
        mode_choice_seconds: walking + drive.mode_choice_seconds(),
        to_car,
    })
}

/// Estimates the same complete itinerary offered at departure, without claiming supply.
/// O(k + Q), with walking winning a mode-cost tie; physical seconds exclude preference overhead.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn estimate_parking_trip_seconds(
    origin: usize,
    destination: usize,
    car: crate::simulation::core::handles::Handle<crate::simulation::parking::Vehicle>,
    eligible: bool,
    parking: &crate::simulation::parking::ParkingSystem,
    allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
    network: &TransitNetwork,
    graph: &RegionGraph,
    count: &AtomicU32,
    shared: Option<&SharedNetworkQuotes>,
) -> Option<u16> {
    match estimate_parking_trip_seconds_within(
        origin,
        destination,
        car,
        eligible,
        parking,
        allocator,
        network,
        graph,
        count,
        f32::INFINITY,
        shared,
    ) {
        super::trip::TripEstimate::Seconds(seconds) => seconds,
        super::trip::TripEstimate::OverBudget => None,
    }
}

/// Exact resident mode choice, bounded by physical travel time; O(k + Q), no claims or allocation.
/// A trip whose walk and whose drive alone are both over `budget_s` is over it by either mode, so
/// it is dropped after those two of its four legs, the walk only bounded where that settles it
/// (`PERF-49`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn estimate_parking_trip_seconds_within(
    origin: usize,
    destination: usize,
    car: crate::simulation::core::handles::Handle<crate::simulation::parking::Vehicle>,
    eligible: bool,
    parking: &crate::simulation::parking::ParkingSystem,
    allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
    network: &TransitNetwork,
    graph: &RegionGraph,
    count: &AtomicU32,
    budget_s: f32,
    shared: Option<&SharedNetworkQuotes>,
) -> super::trip::TripEstimate {
    estimate_of(choose_parking_trip(
        origin, destination, car, eligible, parking, allocator, network, graph, count, budget_s,
        shared,
    ))
}

/// The trip [`estimate_parking_trip_seconds_within`] prices, with what its way on foot is made of.
#[allow(clippy::too_many_arguments)]
pub(super) fn choose_parking_trip(
    origin: usize,
    destination: usize,
    car: crate::simulation::core::handles::Handle<crate::simulation::parking::Vehicle>,
    eligible: bool,
    parking: &crate::simulation::parking::ParkingSystem,
    allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
    network: &TransitNetwork,
    graph: &RegionGraph,
    count: &AtomicU32,
    budget_s: f32,
    shared: Option<&SharedNetworkQuotes>,
) -> Result<Option<ChosenTrip>, OverBudget> {
    let borrower = || {
        parking
            .borrowed_by(car)
            .unwrap_or(crate::simulation::core::handles::Handle::NONE)
    };
    choose_with(origin, destination, allocator, network, graph, count, budget_s, shared, |limit_s| {
        let (source, target) =
            parking_trip_bays(car, borrower(), eligible, destination, parking, allocator)?;
        quote_between_places_within(
            source, target, origin, destination, parking, allocator, network, graph, count,
            limit_s, shared,
        )
    })
}

// A chosen trip's price as an estimate gives it, in whole seconds.
fn estimate_of(chosen: Result<Option<ChosenTrip>, OverBudget>) -> super::trip::TripEstimate {
    match chosen {
        Ok(chosen) => {
            super::trip::TripEstimate::Seconds(chosen.map(|trip| whole_seconds(trip.seconds)))
        }
        Err(OverBudget) => super::trip::TripEstimate::OverBudget,
    }
}

// `choose_with`'s trip, as an estimate.
#[allow(clippy::too_many_arguments)]
fn estimate_with(
    origin: usize,
    destination: usize,
    allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
    network: &TransitNetwork,
    graph: &RegionGraph,
    count: &AtomicU32,
    budget_s: f32,
    shared: Option<&SharedNetworkQuotes>,
    car: impl Fn(f32) -> Option<ParkingQuote>,
) -> super::trip::TripEstimate {
    estimate_of(choose_with(
        origin, destination, allocator, network, graph, count, budget_s, shared, car,
    ))
}

// The walk against `car`'s quote, walking on a mode-cost tie; physical seconds within `budget_s`.
// `car` gets the seconds past which its quote no longer matters and may then be `None`: the
// budget once the walk is over it, for the trip is over it whichever mode it takes.
#[allow(clippy::too_many_arguments)]
fn choose_with(
    origin: usize,
    destination: usize,
    allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
    network: &TransitNetwork,
    graph: &RegionGraph,
    count: &AtomicU32,
    budget_s: f32,
    shared: Option<&SharedNetworkQuotes>,
    car: impl Fn(f32) -> Option<ParkingQuote>,
) -> Result<Option<ChosenTrip>, OverBudget> {
    let (Some(from), Some(to)) = (
        allocator.entrances.get(origin),
        allocator.entrances.get(destination),
    ) else {
        return Ok(None);
    };
    let mut within = None;
    if let Some(shared) = shared
        && budget_s.is_finite()
        && walk_is_over(from, to, budget_s, network, graph, count, shared)
    {
        debug_assert!(
            quote_parking_leg(
                super::super::super::MODE_WALK, from, to, [0.0; 2], network, graph, count,
                Some(shared),
            )
            .is_some_and(|walk| walk.seconds() > budget_s),
            "a bounded walk must be over the budget it was bounded by"
        );
        within = car(budget_s).filter(|car| car.seconds <= budget_s);
        if within.is_none() {
            return Err(OverBudget);
        }
    }
    let walk = quote_parking_leg(
        super::super::super::MODE_WALK,
        from,
        to,
        [0.0; 2],
        network,
        graph,
        count,
        shared,
    );
    let limit_s = match &walk {
        Some(walk) if walk.seconds() > budget_s => budget_s,
        _ => f32::INFINITY,
    };
    let driven = |car: ParkingQuote| ChosenTrip {
        seconds: car.seconds,
        on_foot: None,
    };
    let chosen = match (walk, within.or_else(|| car(limit_s))) {
        (Some(walk), Some(car)) if walk.seconds() > car.mode_choice_seconds => driven(car),
        (Some(walk), _) => ChosenTrip {
            seconds: walk.seconds(),
            on_foot: Some(walk.0.on_foot),
        },
        (None, Some(car)) => driven(car),
        _ => return Ok(None),
    };
    if chosen.seconds > budget_s {
        return Err(OverBudget);
    }
    Ok(Some(chosen))
}

// A trip estimate's seconds rounded up and saturated.
fn whole_seconds(seconds: f32) -> u16 {
    seconds.ceil().min(f32::from(u16::MAX)) as u16
}

/// Immutable actor context for resident economy quotes. O(1) construction; no custody mutation.
#[derive(Clone, Copy)]
pub struct ResidentMobility<'a> {
    /// Live parking supply and custody.
    pub(crate) parking: &'a crate::simulation::parking::ParkingSystem,
    /// The household's unique vehicle, including NONE for a carless household.
    pub(crate) car: crate::simulation::core::handles::Handle<crate::simulation::parking::Vehicle>,
    /// Adult borrower eligibility at this planning boundary.
    pub eligible: bool,
    /// Network legs shared with the parking phase; every leg they hold is exact.
    pub(crate) quotes: &'a SharedNetworkQuotes,
    /// The bay the car is taken as standing free in (`ECON-37`), or `None` for its actual bay
    /// and custody.
    pub(crate) assumed_source:
        Option<crate::simulation::core::handles::Handle<crate::simulation::parking::Place>>,
}

impl<'a> ResidentMobility<'a> {
    /// Derives availability from the adult's actual household car and stable identity, O(1).
    pub fn for_agent(
        parking: &'a crate::simulation::parking::ParkingSystem,
        agents: &'a crate::simulation::economy::agents::AgentSystem,
        agent: usize,
    ) -> Self {
        let car = agents.parking_trip[agent].vehicle;
        let eligible = agents.age_group[agent] != crate::simulation::economy::agents::AGE_CHILD
            && parking.available_to(car, agents.handles.handle(agent));
        Self {
            parking,
            car,
            eligible,
            quotes: &agents.parking_work.quotes,
            assumed_source: None,
        }
    }

    /// The adult's household car taken as parked free at `home` (`ECON-37`), in the bay a driver
    /// arriving now would book: the car's own bay and reservation count as free. Its quotes equal
    /// the actual ones once the car stands free in that bay. `None` without a car or a free bay
    /// at home. O(k_home), a pure read; custody is not consulted.
    pub(crate) fn assumed_at_home(
        parking: &'a crate::simulation::parking::ParkingSystem,
        agents: &'a crate::simulation::economy::agents::AgentSystem,
        agent: usize,
        home: usize,
        allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
    ) -> Option<Self> {
        let car = agents.parking_trip[agent].vehicle;
        parking.vehicle_owner(car)?;
        let source = parking
            .first_free_candidate_moving(
                allocator.building_handles.handle(home).to_bits(),
                car,
                crate::simulation::core::handles::Handle::NONE,
            )?
            .place;
        Some(Self {
            parking,
            car,
            eligible: agents.age_group[agent] != crate::simulation::economy::agents::AGE_CHILD,
            quotes: &agents.parking_work.quotes,
            assumed_source: Some(source),
        })
    }

    /// Whether the household has a car this adult may not take now (`ECON-37`): out with
    /// another member, booked or moving. O(1).
    pub(crate) fn car_away(&self) -> bool {
        !self.eligible && self.parking.vehicle_owner(self.car).is_some()
    }

    /// The car's five-leg quote from its actual or assumed bay to the first free bay at
    /// `destination`, without claiming. O(k + Q).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn car_quote(
        &self,
        origin: usize,
        destination: usize,
        allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
        count: &AtomicU32,
    ) -> Option<ParkingQuote> {
        let shared = Some(self.quotes);
        let Some(source) = self.assumed_source else {
            let borrower = self
                .parking
                .borrowed_by(self.car)
                .unwrap_or(crate::simulation::core::handles::Handle::NONE);
            return quote_parking_trip(
                self.car, borrower, self.eligible, origin, destination, self.parking, allocator,
                network, graph, count, shared,
            );
        };
        if !self.eligible {
            return None;
        }
        let target = self
            .parking
            .first_free_candidate_moving(
                allocator.building_handles.handle(destination).to_bits(),
                self.car,
                source,
            )?
            .place;
        quote_parking_between_places(
            source, target, origin, destination, self.parking, allocator, network, graph, count,
            shared,
        )
    }

    /// Actual bay's road components, or the empty set when the car cannot be borrowed.
    /// O(1) entrance/component lookup; the exact quote proves the origin walk.
    pub(crate) fn components(
        &self,
        _origin: usize,
        index: &crate::simulation::economy::accessibility::ModeComponentIndex,
        allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> crate::simulation::economy::accessibility::BuildingModeComponents {
        let source = self
            .eligible
            .then(|| {
                self.assumed_source
                    .or_else(|| self.parking.vehicle_place(self.car))
            })
            .flatten();
        source
            .and_then(|source| {
                self.parking
                    .place_entrance(source, allocator, network, graph)
            })
            .map_or_default(|entrance| {
                index.entrance_components(
                    &entrance,
                    graph,
                    crate::simulation::network::types::TransitFlags::CAR,
                )
            })
    }

    /// Exact preferred physical time for a resident leg, O(k + Q), without claiming a bay.
    #[allow(clippy::too_many_arguments)]
    pub fn seconds(
        &self,
        origin: usize,
        destination: usize,
        allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
        count: &AtomicU32,
    ) -> Option<u16> {
        let car = |_| self.car_quote(origin, destination, allocator, network, graph, count);
        let (budget, shared) = (f32::INFINITY, Some(self.quotes));
        let estimate = estimate_with(
            origin, destination, allocator, network, graph, count, budget, shared, car,
        );
        match estimate {
            super::trip::TripEstimate::Seconds(seconds) => seconds,
            super::trip::TripEstimate::OverBudget => None,
        }
    }

    /// Outward seconds for a car-only visit, provided the car can also be driven home.
    /// With parking the return starts at the proposed bay. Without it both legs use the
    /// door-to-door car planner's candidates. O(k + Q), no claims or route allocation.
    pub(crate) fn driven_visit_seconds(
        mobility: Option<Self>,
        home: usize,
        store: usize,
        allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
        count: &AtomicU32,
    ) -> Option<u16> {
        if let Some(driver) = mobility {
            let out = driver.car_quote(home, store, allocator, network, graph, count)?;
            driver.onward_quote(&out, store, home, allocator, network, graph, count)?;
            return Some(whole_seconds(out.seconds));
        }
        let drive = |from, to| {
            super::candidate::best_trip_candidate_for_mode(MODE_CAR, from, to, network, graph, count)
        };
        let home = allocator.entrances.get(home)?;
        let store = allocator.entrances.get(store)?;
        let out = drive(home, store)?;
        drive(store, home)?;
        Some(whole_seconds(out.total_cost_s))
    }

    /// Proves outward and return feasibility using the proposed parked bay on the return.
    /// O(k_origin + k_destination + Q), constant route queries, no claims or allocations.
    /// If the outward mode walks, the car remains at its original bay. The departure bay is
    /// free for the hypothetical return; all other occupancy is read from live supply.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn round_trip(
        &self,
        origin: usize,
        destination: usize,
        allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
        count: &AtomicU32,
    ) -> bool {
        use super::super::super::MODE_WALK;
        let (Some(from), Some(to)) = (
            allocator.entrances.get(origin),
            allocator.entrances.get(destination),
        ) else {
            return false;
        };
        let shared = Some(self.quotes);
        let walk = quote_parking_leg(MODE_WALK, from, to, [0.0; 2], network, graph, count, shared);
        // Walking both ways proves the round trip whatever the car would do.
        let walk_back =
            quote_parking_leg(MODE_WALK, to, from, [0.0; 2], network, graph, count, shared).is_some();
        if walk.is_some() && walk_back {
            return true;
        }
        let car = self.car_quote(origin, destination, allocator, network, graph, count);
        let driving = car.as_ref().filter(|car| {
            walk.as_ref()
                .is_none_or(|walk| walk.seconds() > car.mode_choice_seconds)
        });
        if walk.is_none() && driving.is_none() {
            return false;
        }
        if walk_back {
            return true;
        }
        if let Some(car) = driving {
            self.onward_quote(car, destination, origin, allocator, network, graph, count)
                .is_some()
        } else {
            self.seconds(destination, origin, allocator, network, graph, count)
                .is_some()
        }
    }

    // The car's quote onward from `via`, where the leg `first` parked it, to the bay free at
    // `end` once the car left its first bay. O(k + Q), no claims.
    #[allow(clippy::too_many_arguments)]
    fn onward_quote(
        &self,
        first: &ParkingQuote,
        via: usize,
        end: usize,
        allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
        count: &AtomicU32,
    ) -> Option<ParkingQuote> {
        let door = allocator.building_handles.handle(end).to_bits();
        // The assumed bay is free already; the car's own bays are freed as at the departure.
        let target = match self.assumed_source {
            None => self.parking.first_free_candidate_after_departure(door, first.source),
            Some(_) => self.parking.first_free_candidate_moving(
                door,
                self.car,
                crate::simulation::core::handles::Handle::NONE,
            ),
        }?;
        quote_parking_between_places(
            first.destination,
            target.place,
            via,
            end,
            self.parking,
            allocator,
            network,
            graph,
            count,
            Some(self.quotes),
        )
    }

    /// Physical seconds of `origin` to `via` to `end` (`ECON-38`), each leg as `seconds` rounds
    /// it, the sum saturated: the second leg takes the car from the bay the first books, or
    /// from its actual bay when the first walks. `None` when a leg has no trip; with `end` the
    /// origin, `Some` exactly when `round_trip` holds. O(k + Q), no claims or allocations.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn chain_seconds(
        &self,
        origin: usize,
        via: usize,
        end: usize,
        allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
        count: &AtomicU32,
    ) -> Option<u16> {
        let (from, to) = (allocator.entrances.get(origin)?, allocator.entrances.get(via)?);
        let shared = Some(self.quotes);
        let walk = quote_parking_leg(
            super::super::super::MODE_WALK, from, to, [0.0; 2], network, graph, count, shared,
        );
        // Walking wins a mode-cost tie, as in `estimate_with`.
        let driving = self
            .car_quote(origin, via, allocator, network, graph, count)
            .filter(|car| {
                walk.as_ref()
                    .is_none_or(|walk| walk.seconds() > car.mode_choice_seconds)
            });
        let Some(car) = driving else {
            let first = whole_seconds(walk?.seconds());
            let second = self.seconds(via, end, allocator, network, graph, count)?;
            return Some(first.saturating_add(second));
        };
        let onward = |_| self.onward_quote(&car, via, end, allocator, network, graph, count);
        match estimate_with(
            via, end, allocator, network, graph, count, f32::INFINITY, shared, onward,
        ) {
            super::trip::TripEstimate::Seconds(second) => {
                Some(whole_seconds(car.seconds).saturating_add(second?))
            }
            super::trip::TripEstimate::OverBudget => None,
        }
    }
}
