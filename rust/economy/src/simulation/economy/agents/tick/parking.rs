// SPDX-License-Identifier: GPL-3.0-or-later

//! Ordered private-car departures and parking phase boundaries; movement uses the existing FSM.

use super::super::cycling::{rider_group, takes_bicycle};
use super::super::{
    ACTIVITY_HOME, ACTIVITY_SHOPPING, AGE_CHILD, AgentHandle, AgentSystem, MODE_CAR, MODE_WALK,
    TRANSIT_ACCESS_EGRESS, TRANSIT_ACCESS_INGRESS, TRANSIT_IN_BUILDING,
};
use super::planning::{
    BuiltTripPlan, ParkingLegQuote, quote_bay_walk, ParkingQuote, SharedNetworkQuotes, TripQueryScratch,
    ParkingTripBays, parking_trip_bays, quote_parking_between_places, quote_parking_leg,
};
use super::trip_failures::FailureOutcome;
use crate::simulation::buildings::allocator::{BuildingAllocator, BuildingEntrance};
use crate::simulation::core::handles::Handle;
use crate::simulation::network::{TransitNetwork, graph::RegionGraph};
use crate::simulation::parking::stats::DepartureOutcome;
use crate::simulation::parking::{
    ParkingSystem, ParkingTrip, ParkingTripPhase, Vehicle, route_budget,
};
use std::sync::atomic::AtomicU32;
mod candidates;
mod displaced;
mod drop_off;
mod exit_line;
mod prepared;
mod recovery;
mod yard;
pub(crate) use candidates::ParkingWork;
pub(super) use exit_line::exit_hold;
#[cfg(test)]
pub(in crate::simulation::economy::agents) use prepared::AnswerCounts;
#[cfg(test)]
pub(in crate::simulation::economy::agents) use prepared::take_answer_counts;
use prepared::{KnownVisit, LegEnd, LegKey};

// Candidates answered and committed at a time. An answer pass costs about 0.1 ms of waking and
// joining, and a trip quoted again after a bay moved 15 to 30 us on the one thread. At 30k a burst
// of 374 departures had 74 trips quoted again in one block, 18 in blocks of 96.
const ANSWER_BLOCK: usize = 96;

// The leg an agent starts when its current one ends, and everything a quote of it reads.
struct NextParkingLeg {
    mode: u8,
    // The walk's length across the yard, for a walk from a place to its own building's door
    // with a yard way (`PARK-40` round W3): the leg has no network part.
    yard: Option<f32>,
    origin: BuildingEntrance,
    destination: BuildingEntrance,
    maneuvers: [f32; 2],
    key: LegKey,
}

impl NextParkingLeg {
    fn quote(
        &self,
        network: &TransitNetwork,
        graph: &RegionGraph,
        count: &AtomicU32,
        quotes: Option<&SharedNetworkQuotes>,
    ) -> Option<ParkingLegQuote> {
        if let Some(metres) = self.yard {
            return Some(ParkingLegQuote::yard(metres));
        }
        quote_parking_leg(
            self.mode,
            &self.origin,
            &self.destination,
            self.maneuvers,
            network,
            graph,
            count,
            quotes,
        )
    }
}

// O(1) plus the entrances' frontage projection; `None` when an end has no usable entrance.
fn next_parking_leg(
    trip: ParkingTrip,
    phase: ParkingTripPhase,
    target: usize,
    parking: &ParkingSystem,
    allocator: &BuildingAllocator,
    network: &TransitNetwork,
    graph: &RegionGraph,
) -> Option<NextParkingLeg> {
    let origin = parking.trip_entrance(ParkingTrip { phase, ..trip }, true, allocator, network, graph)?;
    let pulling_out = phase == ParkingTripPhase::PullOut;
    let destination = if pulling_out {
        // Its bay's, or the kerb stop's with none (`TRAFFIC-64`).
        parking.trip_entrance(ParkingTrip { phase, ..trip }, false, allocator, network, graph)?
    } else {
        allocator.entrances.get(target).cloned()?
    };
    let yard = (!pulling_out)
        .then(|| {
            parking.yard_metres(trip.destination, allocator.building_handles.handle(target).to_bits())
        })
        .flatten();
    let (mode, maneuvers, key) = if pulling_out {
        let (from, to) = (LegEnd::Bay(trip.source), LegEnd::Bay(trip.destination));
        let to = if trip.bound_for_kerb() { LegEnd::Kerb(target) } else { to };
        let maneuvers = [
            parking.maneuver_seconds(trip.source),
            parking.maneuver_seconds(trip.destination),
        ];
        (MODE_CAR, maneuvers, LegKey { mode: MODE_CAR, from, to })
    } else {
        let key = LegKey::on_foot(LegEnd::Bay(trip.destination), LegEnd::Door(target));
        (MODE_WALK, [0.0; 2], key)
    };
    Some(NextParkingLeg { mode, yard, origin, destination, maneuvers, key })
}

// Walking wins an exact tie against the car's cost with its preference overhead.
fn walk_is_quicker(walk: Option<&ParkingLegQuote>, car: &ParkingQuote) -> bool {
    walk.is_some_and(|walk| walk.seconds() <= car.mode_choice_seconds)
}

// Whether `driver` leaves building `origin` (handle bits) on foot although `quote` offers the car.
// The driver who brought the car takes it along while it stands by the door they leave from, or it
// would stay there when the way back is long by road (`PARK-47`). O(1), plus O(k) over the origin's
// catchment for a driver holding the car.
fn walks_instead(
    walk: Option<&ParkingLegQuote>,
    quote: &ParkingQuote,
    car: Handle<Vehicle>,
    driver: AgentHandle,
    origin: u64,
    parking: &ParkingSystem,
) -> bool {
    walk_is_quicker(walk, quote)
        && !(parking.borrowed_by(car) == Some(driver)
            && parking.walk_to_car_seconds(origin, quote.source).is_some())
}

impl ParkingTripPhase {
    // The leg the commit starts when this one ends, for a leg the commit ends.
    fn next_transition(self) -> Option<Self> {
        match self {
            Self::WalkToCar => Some(Self::PullOut),
            Self::PullIn => Some(Self::WalkToDoor),
            _ => None,
        }
    }
}

impl AgentSystem {
    /// O(C log C + T × Q) deterministic resource phase, for C candidates and T transitions:
    /// sleeping cars and idle agents are never visited. Exclusive resource commits use ascending
    /// agent order, whatever the worker count (`candidates.rs`). Routing runs before the walk, on
    /// every worker (`prepared.rs`); the walk costs O(C log C + C × k + R × Q), R the trips an
    /// earlier visit of the tick sent to another bay.
    pub(super) fn commit_parking_transitions(
        &mut self,
        delta: f32,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        let candidates = self.take_parking_candidates();
        #[cfg(all(any(test, feature = "test-support"), debug_assertions))]
        self.audit_parking_candidates(&candidates, parking);
        // Docks freed since the last tick go to the trucks waiting at kerb stops first, in
        // arrival order, before any truck at a gate is visited (`PARK-36`).
        self.grant_docks_at_kerbs(&candidates, delta, parking, allocator, network, graph);
        // A block's answers see what the blocks before it committed, so a burst of departures for
        // one door loses few to a bay an earlier visit took.
        let mut quotes = std::mem::take(&mut self.parking_work.quotes);
        quotes.sync(network);
        for block in candidates.chunks(ANSWER_BLOCK) {
            let answers =
                self.prepare_parking_answers(block, &quotes, parking, allocator, network, graph);
            // The existing movement phase already prepares route scratch for this revision.
            let mut scratch = std::mem::take(&mut self.movement_serial_query);
            TripQueryScratch::with_owned(&mut scratch, || {
                for (k, &i) in block.iter().enumerate() {
                    let known = answers.visit(k, &quotes);
                    let trip_leg = self.trip_leg_before(i);
                    self.commit_parking_visit(i, known, parking, allocator, network, graph);
                    self.note_trip_arrival(i, trip_leg);
                }
            });
            self.movement_serial_query = scratch;
            self.parking_work.answers = answers;
        }
        // A visit may have started a pull-out: its vehicle joins its mouth's leaving line
        // (`PARK-32`).
        for &i in &candidates {
            self.note_exit_line_member(i);
        }
        self.parking_work.quotes = quotes;
        // The lines before the gates as the next tick's arrivals find them (`PARK-36`).
        self.keep_kerb_lines();
        self.finish_parking_candidates(candidates, parking);
    }

    // One candidate's turn in the ordered phase. O(k), plus O(Q) for what `known` leaves open.
    fn commit_parking_visit(
        &mut self,
        i: usize,
        known: KnownVisit<'_>,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        let trip = self.agents.parking_trip[i];
        // A freight carrier's yard trip (`PARK-20`): one byte test for every other candidate.
        if trip.freight_gate {
            self.commit_freight_yard_visit(i, parking, allocator, network, graph);
            return;
        }
        if trip.retry_pending {
            return;
        }
        if trip.replan_needed
            || (trip.phase == ParkingTripPhase::WalkToCar
                && trip.ready
                && ((!trip.bound_for_kerb()
                    && !parking.trip_reserved(trip.vehicle, trip.destination))
                    || parking.vehicle_place(trip.vehicle) != Some(trip.source)))
        {
            self.recover_parking_trip(i, parking, allocator, network, graph);
            return;
        }
        if trip.phase == ParkingTripPhase::None {
            if trip.ready {
                self.finish_parking_custody_at_home(i, parking, allocator);
                self.agents.parking_trip[i].ready = false;
            }
            if self.parking_departure_due(i) {
                self.depart_with_parking(i, known, parking, allocator, network, graph);
            }
            return;
        }
        // A drop-off's `vehicle` is the household's own car, stored, not the car it drives
        // (`PARK-34`).
        if trip.phase == ParkingTripPhase::Drive && !trip.drop_off {
            parking.release(trip.vehicle);
        }
        if trip.phase == ParkingTripPhase::WalkToDoor
            && self.agents.transit[i] == TRANSIT_IN_BUILDING
        {
            self.finish_parking_custody_at_home(i, parking, allocator);
            // A member who stepped out beside the driver (`PARK-35`) leaves the car's retired
            // places to the driver, who may still be walking from one.
            if parking
                .borrowed_by(trip.vehicle)
                .is_none_or(|borrower| borrower == self.handles.handle(i))
            {
                parking.clear_retired_places(trip.vehicle);
            }
            self.agents.parking_trip[i] = ParkingTrip {
                vehicle: trip.vehicle,
                arrival_ownership: trip.arrival_ownership,
                ..Default::default()
            };
            return;
        }
        if !trip.ready {
            return;
        }
        if trip.drop_off && trip.phase == ParkingTripPhase::PullIn {
            // At its stop: the household steps out and the car leaves after the tick
            // (`SimCore::settle_parked_arrivals`, `PARK-34`). It stands meanwhile.
            self.agents.parking_trip[i].ready = false;
            self.agents.speed[i] = 0.0;
            self.parked_arrivals.push(self.handles.handle(i));
            return;
        }
        if trip.bound_for_kerb() && trip.phase == ParkingTripPhase::PullIn {
            self.get_out_at_the_kerb(i, parking, allocator, network, graph);
            return;
        }
        if trip.delivery_only && trip.phase == ParkingTripPhase::PullIn {
            if parking.occupy(trip.vehicle, trip.destination) {
                parking.set_moving(trip.vehicle, false);
                parking.finish_outing(trip.vehicle, self.handles.handle(i));
                parking.clear_retired_places(trip.vehicle);
                self.agents.transit[i] = TRANSIT_IN_BUILDING;
                self.agents.current_building[i] = usize::MAX;
                self.agents.parking_trip[i].phase = ParkingTripPhase::None;
                self.agents.parking_trip[i].ready = false;
                self.completed_parking_deliveries.push(self.handles.handle(i));
            }
            return;
        }
        let target = allocator.building_handles.resolve(
            crate::simulation::core::handles::Handle::from_bits(trip.target),
        );
        let Some(target) = target else {
            self.recover_parking_trip(i, parking, allocator, network, graph);
            return;
        };
        let Some(next) = trip.phase.next_transition() else {
            return;
        };
        let Some(leg) = next_parking_leg(trip, next, target, parking, allocator, network, graph)
        else {
            self.queue_parking_retry(i, 30);
            return;
        };
        let count = &self.pathfind_count;
        let Some(quote) = known.leg_or(leg.key, |quotes| leg.quote(network, graph, count, quotes))
        else {
            if next == ParkingTripPhase::WalkToDoor {
                self.walk_cut_off(i, target, &leg.origin, parking, allocator, network, graph);
            } else {
                self.queue_parking_retry(i, 30);
            }
            return;
        };
        let Some(plan) = self.materialize_parking_leg(
            i,
            &quote,
            target,
            self.agents.activity[i],
            known.route(leg.key),
            network,
            graph,
        ) else {
            return;
        };
        if next == ParkingTripPhase::PullOut {
            if !trip.bound_for_kerb() && !parking.trip_reserved(trip.vehicle, trip.destination) {
                self.agents.current_path[i] = plan.current_path;
                return;
            }
            parking.set_moving(trip.vehicle, true);
        } else {
            if !parking.occupy(trip.vehicle, trip.destination) {
                self.agents.current_path[i] = plan.current_path;
                return;
            }
            parking.set_moving(trip.vehicle, false);
        }
        self.agents.parking_trip[i].phase = next;
        self.agents.parking_trip[i].ready = false;
        self.apply_parking_leg(i, plan, &leg.origin);
        // A moving-in household's car is parked: its family steps out after the tick (`PARK-35`).
        if next == ParkingTripPhase::WalkToDoor && self.agents.pending_household_size[i] > 0 {
            self.parked_arrivals.push(self.handles.handle(i));
        }
    }

    // The bays of agent `i`'s trip by car to `target`, asked where it has no walk there and no bay
    // is free: a driver on its way home then takes its car all the same (`TRAFFIC-64`), and no bay
    // (`Handle::NONE`) stands for the kerb stop at the door. With a walk home it takes that and
    // leaves the car where it stands, which keeps the car for its household: one at the kerb goes
    // off the map until a bay is free. None when the car stands in one of home's bays. O(k).
    fn kerb_departure(
        &self,
        i: usize,
        target: usize,
        parking: &ParkingSystem,
        allocator: &BuildingAllocator,
    ) -> Option<ParkingTripBays> {
        let (car, driver) = (self.agents.parking_trip[i].vehicle, self.handles.handle(i));
        let home = allocator.building_handles.handle(target).to_bits();
        if self.agents.age_group[i] == AGE_CHILD
            || target != self.agents.home_building[i]
            || parking.borrowed_by(car) != Some(driver)
            || !parking.available_to(car, driver)
            || parking.first_free_candidate(home).is_some()
        {
            return None;
        }
        let source = parking.vehicle_place(car)?;
        (parking.catchment(home).iter().all(|bay| bay.place != source))
            .then_some((source, Handle::NONE))
    }

    // Whether agent `i`, with no itinerary, is due to leave its building. O(1).
    fn parking_departure_due(&self, i: usize) -> bool {
        self.agents.freight_shipment_id[i] == u64::MAX
            && self.agents.pending_household_size[i] == 0
            && self.agents.transit[i] == TRANSIT_IN_BUILDING
            && self.agents.planned_target_building[i] != usize::MAX
            && self.sim_time >= self.agents.next_replan_time[i]
    }

    // O(1) only on an actual home-arrival event, never a sleeping borrower poll.
    fn finish_parking_custody_at_home(
        &mut self,
        i: usize,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
    ) {
        let home = self.agents.home_building[i];
        if self.agents.current_building[i] != home || home >= allocator.buildings.len() {
            return;
        }
        let car = self.agents.parking_trip[i].vehicle;
        let borrower = self.handles.handle(i);
        if parking.borrowed_by(car) != Some(borrower) {
            return;
        }
        parking.finish_outing(car, borrower);
        parking.clear_retired_places(car);
    }

    #[allow(clippy::too_many_arguments)]
    fn materialize_parking_leg(
        &mut self,
        i: usize,
        quote: &ParkingLegQuote,
        target: usize,
        activity: u8,
        known: Option<Option<&[u32]>>,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Option<BuiltTripPlan> {
        match quote.materialize(
            target,
            activity,
            &mut self.agents.current_path[i],
            self.agents.parking_trip[i].route_capacity as usize,
            known,
            network,
            graph,
        ) {
            Ok(plan) => Some(plan),
            Err(needed) => {
                self.agents.parking_trip[i].route_capacity = route_budget(needed);
                self.queue_parking_retry(i, if needed == 0 { 30 } else { 0 });
                None
            }
        }
    }

    /// Releases the visitor and tells the scheduler whether it needs a return event. O(1).
    /// The ordered commit checks again in case an earlier departure took the car this tick.
    pub fn release_visitor(
        &mut self,
        i: usize,
        allocator: &BuildingAllocator,
        parking: &ParkingSystem,
    ) -> bool {
        if !self.release_departure(i) {
            return false;
        }
        if self.visit_requires_car(i, allocator, parking)
            && !super::ResidentMobility::for_agent(parking, self, i).eligible
        {
            self.drop_car_visit(i);
            return false;
        }
        true
    }

    fn drop_car_visit(&mut self, i: usize) {
        self.agents.planned_target_building[i] = usize::MAX;
        self.agents.planned_activity[i] = ACTIVITY_HOME;
        self.agents.next_replan_time[i] = 0.0;
    }

    fn visit_requires_car(&self, i: usize, allocator: &BuildingAllocator, parking: &ParkingSystem) -> bool {
        super::visit_requires_car(
            self.agents.current_building[i],
            self.agents.activity[i],
            self.agents.planned_target_building[i],
            self.agents.planned_activity[i],
            allocator,
        ) && (self.agents.planned_activity[i] == ACTIVITY_SHOPPING
            // Only a visitor who brought the car has to take it home.
            || parking.borrowed_by(self.agents.parking_trip[i].vehicle) == Some(self.handles.handle(i)))
    }

    fn depart_with_parking(
        &mut self,
        i: usize,
        known: KnownVisit<'_>,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        let current = self.agents.current_building[i];
        let target = self.agents.planned_target_building[i];
        if current == target {
            return;
        }
        let car = self.agents.parking_trip[i].vehicle;
        if parking
            .borrowed_by(car)
            .is_none_or(|borrower| borrower == self.handles.handle(i))
        {
            parking.clear_retired_places(car);
        }
        let (Some(origin), Some(destination)) = (
            allocator.entrances.get(current),
            allocator.entrances.get(target),
        ) else {
            return;
        };
        let activity = self.agents.planned_activity[i];
        let count = &self.pathfind_count;
        let walk_key = LegKey::on_foot(LegEnd::Door(current), LegEnd::Door(target));
        let by_car = self.visit_requires_car(i, allocator, parking);
        let mut walk = if by_car {
            None
        } else {
            known.leg_or(walk_key, |quotes| {
                quote_parking_leg(MODE_WALK, origin, destination, [0.0; 2], network, graph, count, quotes)
            })
        };
        let trip = self.agents.parking_trip[i];
        let borrower = self.handles.handle(i);
        let target_handle = allocator.building_handles.handle(target).to_bits();
        let origin_handle = allocator.building_handles.handle(current).to_bits();
        let adult = self.agents.age_group[i] != AGE_CHILD;
        // The bays are read now, from what the visits before this one left: the requote rule.
        let mut bays = parking_trip_bays(trip.vehicle, borrower, adult, target, parking, allocator);
        if bays.is_none()
            && walk.is_none()
            && let Some(kerb) = self.kerb_departure(i, target, parking, allocator)
        {
            if by_car {
                // Its prepared visit left the walk out, so the router is asked.
                walk = quote_parking_leg(MODE_WALK, origin, destination, [0.0; 2], network, graph, count, None);
            }
            bays = walk.is_none().then_some(kerb);
        }
        let quote = bays.and_then(|bays| {
            let parking = &*parking;
            known.trip_or(bays, |quotes| {
                quote_parking_between_places(
                    bays.0, bays.1, current, target, parking, allocator, network, graph, count,
                    quotes,
                )
            })
        });
        // Tentatively `Drove`; corrected below if the drive leg or reservation fails.
        let mut outcome = match &quote {
            None => parking.walk_reason(trip.vehicle, adult, target_handle),
            Some(quote)
                if walks_instead(
                    walk.as_ref(), quote, trip.vehicle, borrower, origin_handle, parking,
                ) =>
            {
                DepartureOutcome::WalkingFaster
            }
            Some(_) => DepartureOutcome::Drove,
        };
        if let Some(quote) = quote
            && outcome == DepartureOutcome::Drove
            && let Some(plan) = self.materialize_parking_leg(
                i,
                &quote.to_car,
                target,
                activity,
                known.route(LegKey::on_foot(LegEnd::Door(current), LegEnd::Bay(quote.source))),
                network,
                graph,
            )
        {
            // With no bay to book the driver has the car already (`kerb_departure`).
            if quote.destination.is_none()
                || parking.reserve_trip(trip.vehicle, borrower, quote.destination)
            {
                parking.departures.record(outcome);
                self.agents.parking_trip[i] = ParkingTrip {
                    vehicle: trip.vehicle,
                    source: quote.source,
                    destination: quote.destination,
                    target: target_handle,
                    phase: ParkingTripPhase::WalkToCar,
                    ready: false,
                    route_capacity: 0,
                    retry_pending: false,
                    arrival_ownership: false,
                    delivery_only: false,
                    replan_needed: false,
                    walk_origin: crate::simulation::core::handles::Handle::NONE,
                    freight_gate: false,
                    drop_off: false,
                    joined_from_left: false,
                    joined_from_pull_over: false,
                    backed_out: false,
                };
                self.set_off_on_parking_leg(i, plan, origin);
                return;
            }
            self.agents.current_path[i] = plan.current_path;
            outcome = DepartureOutcome::ReservationLost;
        } else if outcome == DepartureOutcome::Drove {
            outcome = DepartureOutcome::NoDriveRoute;
        }
        parking.departures.record(outcome);
        if self.agents.parking_trip[i].retry_pending {
            return;
        }
        if by_car && activity == ACTIVITY_SHOPPING {
            // An earlier departure may have taken the car or the last bay. Spend the plan
            // without leaving home.
            self.drop_car_visit(i);
            return;
        }
        // A visitor who cannot drive home now, with every bay there taken for one, walks home as any
        // other driver does: waiting at the store would keep it from its work and its shopping.
        let walk = if by_car && walk.is_none() {
            // Its prepared visit left the walk out, so the router is asked.
            quote_parking_leg(MODE_WALK, origin, destination, [0.0; 2], network, graph, &self.pathfind_count, None)
        } else {
            walk
        };
        if let Some(walk) = walk
            && let Some(plan) = self.materialize_parking_leg(
                i,
                &walk,
                target,
                activity,
                known.route(walk_key),
                network,
                graph,
            )
        {
            self.set_off_on_parking_leg(i, plan, origin);
        } else if !self.agents.parking_trip[i].retry_pending {
            self.queue_parking_retry(i, 30);
        }
    }

    // The trip starts: the plan it was made from is spent. A later leg keeps what a move to a new
    // home planned meanwhile for after the trip.
    fn set_off_on_parking_leg(
        &mut self,
        i: usize,
        plan: BuiltTripPlan,
        origin: &BuildingEntrance,
    ) {
        self.agents.journey_start_time[i] = self.sim_time;
        self.agents.planned_target_building[i] = usize::MAX;
        self.agents.planned_activity[i] = 0;
        let cycling = plan.mode != MODE_CAR
            && self.agents.parking_trip[i].phase == ParkingTripPhase::None
            && takes_bicycle(
                self.agents.schedule_seed[i],
                rider_group(self.agents.age_group[i], self.agents.education[i]),
                plan.seconds,
            );
        self.apply_parking_leg(i, plan, origin);
        self.agents.cycling[i] = cycling;
    }

    fn queue_parking_retry(&mut self, i: usize, seconds: u16) {
        if self.agents.parking_trip[i].retry_pending {
            return;
        }
        self.agents.parking_trip[i].retry_pending = true;
        self.agents.next_replan_time[i] = f32::MAX;
        // A car on its drive stands in the road until then.
        if seconds > 0 && self.agents.parking_trip[i].phase == ParkingTripPhase::Drive {
            self.agents.speed[i] = 0.0;
        }
        self.parking_retries.push((self.handles.handle(i), seconds));
        // A retry at the next slot only prepares the route's buffer: the leg is planned.
        let outcome = if seconds == 0 {
            FailureOutcome::Replans
        } else {
            FailureOutcome::ParkingRetry {
                after_s: f32::from(seconds),
            }
        };
        self.record_parking_outcome(i, None, outcome);
    }

    fn apply_parking_leg(&mut self, i: usize, plan: BuiltTripPlan, origin: &BuildingEntrance) {
        let yard = plan.is_yard_walk();
        let a = &mut self.agents;
        // To and from a car it is a walk; only a trip setting off on foot may take the bicycle.
        a.cycling[i] = false;
        a.transit_mode[i] = plan.mode;
        a.target_building[i] = plan.target_building;
        a.activity[i] = plan.activity;
        a.planned_attach_node[i] = plan.planned_attach_node;
        a.planned_detach_node[i] = plan.planned_detach_node;
        a.planned_attach_lane_id[i] = plan.planned_attach_lane_id as u32;
        a.planned_detach_lane_id[i] = plan.planned_detach_lane_id as u32;
        a.planned_attach_lane_d[i] = plan.planned_attach_lane_d;
        a.planned_detach_lane_d[i] = plan.planned_detach_lane_d;
        a.access_flags[i] = plan.access_flags;
        a.current_node[i] = u32::MAX;
        a.current_edge[i] = usize::MAX;
        a.current_lane_id[i] = usize::MAX;
        a.lane_distance[i] = 0.0;
        a.speed[i] = 0.0;
        a.pos_x[i] = origin.door_pos.x;
        a.pos_y[i] = origin.door_pos.y;
        a.transit[i] = TRANSIT_ACCESS_EGRESS;
        a.current_path[i] = plan.current_path;
        a.walk_lanes[i].clear();
        a.current_path_index[i] = usize::from(a.current_path[i].len() >= 2);
        a.next_departure_day[i] = u32::MAX;
        a.next_departure_minute[i] = 0;
        a.next_departure_origin_building[i] = usize::MAX;
        a.next_departure_target_building[i] = usize::MAX;
        a.next_departure_activity[i] = 0;
        a.next_replan_time[i] = 0.0;
        a.network_replan_failures[i] = 0;
        // A walk across the yard (`PARK-40` round W3) is walked from its start as an ingress is,
        // outside every building: the leg starts at the origin's door (the bay's, or the
        // building's), and ends at the bay or in the building as an ingress ends.
        if yard {
            a.transit[i] = TRANSIT_ACCESS_INGRESS;
            a.current_building[i] = usize::MAX;
            return;
        }
        // Access egress retains a valid origin index while physically outside the building.
        if a.current_building[i] == usize::MAX {
            a.current_building[i] = plan.target_building;
        }
    }
}

impl AgentSystem {
    /// Fixtures (the walker tests and the agent tool's staging, `TOOLS-54`): starts agent `i`
    /// on the walk of its parking trip's phase between a bay and the door of building `door`,
    /// quoted and planned as the commit plans it: `WalkToCar` from
    /// the door to its `source`, `WalkToDoor` from its `destination` to the door. Its quote, or
    /// `None` when the walk could not be planned.
    pub fn start_parking_walk(
        &mut self,
        i: usize,
        door: usize,
        parking: &ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Option<f32> {
        let trip = self.agents.parking_trip[i];
        let to_door = trip.phase == ParkingTripPhase::WalkToDoor;
        let place = if to_door { trip.destination } else { trip.source };
        let bay = parking.place_entrance(place, allocator, network, graph)?;
        let door_entrance = allocator.entrances.get(door)?.clone();
        let quote = quote_bay_walk(
            place, &bay, door, &door_entrance, to_door, parking, allocator, network, graph,
            &self.pathfind_count, None,
        )?;
        let plan = self.materialize_parking_leg(
            i, &quote, door, self.agents.activity[i], None, network, graph,
        )?;
        self.agents.journey_start_time[i] = self.sim_time;
        self.apply_parking_leg(i, plan, if to_door { &bay } else { &door_entrance });
        Some(quote.seconds())
    }
}

impl AgentSystem {
    /// Debug/fixture boundary: requests an ordinary resident trip and holds it for a timed
    /// departure event. O(1); planning, borrowing and reservation remain in the live FSM.
    pub fn request_parking_fixture_trip(&mut self, agent: usize, target: usize) -> bool {
        if agent >= self.agents.len() || self.agents.transit[agent] != TRANSIT_IN_BUILDING {
            return false;
        }
        self.agents.planned_target_building[agent] = target;
        self.agents.planned_activity[agent] = if target == self.agents.home_building[agent] {
            0
        } else {
            2
        };
        self.hold_departure(agent);
        true
    }
}
