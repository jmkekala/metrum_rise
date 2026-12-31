// SPDX-License-Identifier: GPL-3.0-or-later

//! Trips as timed events (`SIM-02-E`, `docs/simulation.md#deadlines-and-timed-events`).
//!
//! The hour's actions slot decides which households arrive, and the `admissions` queue
//! creates their carriers over the hour (`SIM-02-J`); none leaves at once: each slot's carriers
//! are held and listed, and [`SimCore::schedule_arrival_departures`] spaces them evenly over
//! the hour after their slot. Freight, shoppers and
//! visitors are planned by request queues in any slot (`SIM-02-J`); each carrier the freight
//! queue loads leaves near its shipment id's slot of the hour ahead (`spread_slot`), moved to
//! the least busy nearby minute (`MinuteLeveler`), and shoppers and visitors leave as
//! `household_requests.rs` schedules them. A shipment has one live trip event, whose slot it
//! records; another event of it is a leftover and does nothing. A trip is checked when its agent
//! gets there (`PERF-40`): the agent tick notes an agent whose step ends its leg
//! (`agents/tick/arrivals.rs`), and [`SimCore::schedule_trip_arrivals`] schedules the owner's
//! check at the next slot, so deliveries, pickups and move-ins happen when the agent arrives
//! and nothing polls a trip under way. A leg that never arrives ends at its deadline: a
//! freight leg's check re-arms at the hour its timeout runs out, a shopping leg times out in
//! the household's hourly phase, and a visit that ran its hour on the way ends at the visitor's
//! arrival. Each event costs O(log S) plus the arrival it settles, so a trip costs a fixed
//! handful of events, not one every few minutes.

use super::frame::EconomyObserver;
use super::schedule::{SimEvent, event_slot};
use super::state::SimCore;
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::core::handles::Handle;
use crate::simulation::core::scheduler::{
    SLOTS_PER_HOUR, SLOTS_PER_MINUTE, TRIP_CHECK_SLOTS, day_of_slot, paced_slot,
    spread_slot,
};
use crate::simulation::economy::agents::{
    AgentHandle, TRANSIT_IN_BUILDING, VEHICLE_AMBULANCE, fetch_base, service_base,
};
use crate::simulation::economy::fiscal::FiscalRevenue;
use crate::simulation::economy::households::Household;
use crate::simulation::economy::logistics::Shipment;
use crate::simulation::economy::logistics::ShipmentStatus;

/// One step of a trip, keyed by the entity that owns it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TripEvent {
    /// Event-driven parking departure/recovery retry at the agent's actual position.
    ParkingRetry { agent: AgentHandle },
    /// Bounded continuation of a local stored-car supply wake cycle.
    StoredCarArrival { chunk: (i32, i32) },
    /// Loaded shipment `shipment` sends its carrier.
    FreightDispatch { shipment: u64 },
    /// Checks whether shipment `shipment`'s carrier arrived.
    FreightCheck { shipment: u64 },
    /// `household`'s held shopper sets out for the reserved store.
    ShopperDeparture { household: Handle<Household> },
    /// Checks whether `household`'s shopper reached the store or got home.
    ShopperCheck { household: Handle<Household> },
    /// A held service visitor sets out.
    VisitDeparture { visitor: AgentHandle },
    /// The visit ends: the visitor heads home once it got there.
    VisitReturn { visitor: AgentHandle },
    /// A household arrival carrier leaves the border.
    ArrivalDeparture { carrier: AgentHandle },
    /// Checks whether an arrival carrier reached its home.
    ArrivalCheck { carrier: AgentHandle },
    /// Checks where the hearse or the ambulance `carrier` stands: at the home it turns back, back at
    /// its cemetery or its hospital its fetch is done (`ECON-74`, `CIV-04`).
    FetchCheck { carrier: AgentHandle },
    /// Checks where the garbage truck `carrier` stands once its time there is over: it drives on, or
    /// stays in its bay (`TRAFFIC-61`).
    ServiceCheck { carrier: AgentHandle },
    /// The next family in the food aid line of `church` is served (`ECON-62`).
    AidServe { church: Handle<Building> },
}

impl TripEvent {
    // The economy contract's phase of this event's kind (`PERF-40`).
    #[cfg(test)]
    fn contract_phase(self) -> &'static str {
        match self {
            Self::ParkingRetry { .. } => "trip: parking retry",
            Self::StoredCarArrival { .. } => "trip: stored car arrival",
            Self::FreightDispatch { .. } => "trip: freight dispatch",
            Self::FreightCheck { .. } => "trip: freight check",
            Self::ShopperDeparture { .. } => "trip: shopper departure",
            Self::ShopperCheck { .. } => "trip: shopper check",
            Self::VisitDeparture { .. } => "trip: visit departure",
            Self::VisitReturn { .. } => "trip: visit return",
            Self::ArrivalDeparture { .. } => "trip: arrival departure",
            Self::ArrivalCheck { .. } => "trip: arrival check",
            Self::FetchCheck { .. } => "trip: fetch check",
            Self::ServiceCheck { .. } => "trip: service check",
            Self::AidServe { .. } => "trip: food aid serving",
        }
    }

    // Saved kinds 2..=14 follow the construction events in `SimEvent::to_saved`.
    pub(super) fn to_saved(self) -> (u16, u64) {
        match self {
            Self::ParkingRetry { agent } => (10, agent.to_bits()),
            Self::StoredCarArrival { chunk: (x, z) } => (11, (u64::from(x as u32) << 32) | u64::from(z as u32)),
            Self::FreightDispatch { shipment } => (2, shipment),
            Self::FreightCheck { shipment } => (3, shipment),
            Self::ShopperDeparture { household } => (4, household.to_bits()),
            Self::ShopperCheck { household } => (5, household.to_bits()),
            Self::VisitDeparture { visitor } => (6, visitor.to_bits()),
            Self::VisitReturn { visitor } => (7, visitor.to_bits()),
            Self::ArrivalDeparture { carrier } => (8, carrier.to_bits()),
            Self::ArrivalCheck { carrier } => (9, carrier.to_bits()),
            Self::FetchCheck { carrier } => (12, carrier.to_bits()),
            Self::AidServe { church } => (13, church.to_bits()),
            Self::ServiceCheck { carrier } => (14, carrier.to_bits()),
        }
    }

    pub(super) fn from_saved(kind: u16, a: u64) -> Option<Self> {
        Some(match kind {
            11 => Self::StoredCarArrival { chunk: ((a >> 32) as u32 as i32, a as u32 as i32) },
            10 => Self::ParkingRetry { agent: Handle::from_bits(a) },
            2 => Self::FreightDispatch { shipment: a },
            3 => Self::FreightCheck { shipment: a },
            4 => Self::ShopperDeparture {
                household: Handle::from_bits(a),
            },
            5 => Self::ShopperCheck {
                household: Handle::from_bits(a),
            },
            6 => Self::VisitDeparture {
                visitor: Handle::from_bits(a),
            },
            7 => Self::VisitReturn {
                visitor: Handle::from_bits(a),
            },
            8 => Self::ArrivalDeparture {
                carrier: Handle::from_bits(a),
            },
            9 => Self::ArrivalCheck {
                carrier: Handle::from_bits(a),
            },
            12 => Self::FetchCheck {
                carrier: Handle::from_bits(a),
            },
            13 => Self::AidServe {
                church: Handle::from_bits(a),
            },
            14 => Self::ServiceCheck {
                carrier: Handle::from_bits(a),
            },
            _ => return None,
        })
    }
}

impl SimCore {
    /// One slot of the `freight requests` queue (`SIM-02-J`): plans up to `quota` queued
    /// requests, then schedules each loaded carrier's departure at its shipment id's slot of the
    /// hour ahead. O(1) with nothing queued; see `ShipmentSystem::serve_freight_requests`.
    pub(super) fn serve_freight_request_queue(&mut self, slot: u64, quota: usize) {
        let (_, minute_of_day) = super::schedule::slot_calendar(slot);
        self.logistics.serve_freight_requests(
            quota,
            &mut self.allocator,
            &self.transit_network,
            &self.region_graph,
            minute_of_day,
            &mut self.treasury.balance,
        );
        self.schedule_freight_dispatches(slot);
    }

    // Each carrier loaded since the last call leaves near its shipment id's offset in the hour
    // after `slot`, in the least busy minute nearby. The list is drained in place so its
    // capacity is reused. O(window) per carrier.
    fn schedule_freight_dispatches(&mut self, slot: u64) {
        let mut dispatches = std::mem::take(&mut self.logistics.held_dispatches);
        for shipment in dispatches.drain(..) {
            let departure = self
                .logistics
                .departure_minutes
                .place(slot, spread_slot(slot, shipment));
            self.schedule_freight_trip(
                departure,
                shipment,
                TripEvent::FreightDispatch { shipment },
            );
        }
        self.logistics.held_dispatches = dispatches;
    }

    // Schedules `trip` of shipment `shipment` at `slot`, or the wheel's next slot if that is
    // later, moved out of a queue-free slot (`event_slot`), and records the slot on the shipment
    // as its one live trip event. O(log S).
    fn schedule_freight_trip(&mut self, slot: u64, shipment: u64, trip: TripEvent) {
        let slot = event_slot(slot.max(self.events.next_slot()));
        self.logistics.set_trip_event_slot(shipment, slot);
        self.schedule_trip(slot, trip);
    }

    /// Resumes the trips of shipments an undo restored, whose events may have fired and found
    /// nothing while they were removed: a loaded shipment without a carrier departs at its
    /// recorded slot, or at the next slot if that has passed, and one with a carrier is checked
    /// at the next slot. A departure still pending at the recorded slot fires twice there, and
    /// the second finds the carrier gone; a check still pending is a leftover once the new one
    /// is recorded. O(restored shipments × log S).
    pub(crate) fn resume_restored_freight(&mut self, shipment_ids: &[u64]) {
        let next_slot = self.time.absolute_slot() + 1;
        for &shipment in shipment_ids {
            let Some(idx) = self.logistics.shipment_index(shipment) else {
                continue;
            };
            let restored = &self.logistics.shipments[idx];
            if !restored.status.is_open() {
                continue;
            }
            if !restored.carrier.is_none() {
                self.schedule_freight_trip(
                    next_slot,
                    shipment,
                    TripEvent::FreightCheck { shipment },
                );
            } else if restored.status == ShipmentStatus::InTransit && restored.cargo_loaded {
                let departure = restored.trip_event_slot.max(next_slot);
                self.schedule_freight_trip(
                    departure,
                    shipment,
                    TripEvent::FreightDispatch { shipment },
                );
            }
        }
    }

    /// Settles the freight of every border a topology edit left without a road (`SAVE-06`), or
    /// whose connection an undo took back (`ROAD-122`):
    /// its shipments are cancelled with refunds and their carriers removed, as a removed
    /// building's are, so none names a node the save drops. Every edit that can delete a
    /// border's last edge, alias its node or drop it calls this after its graph change: the
    /// bulldoze, the ring's build and removal, the road commit and undo. O(S) over the
    /// shipments; the trip events of the cancelled ones find nothing when they fire.
    pub(crate) fn settle_freight_of_unreachable_borders(&mut self) {
        let cancelled = self.logistics.invalidate_unreachable_borders(
            &self.region_graph,
            &mut self.allocator,
            &mut self.agents,
            &mut self.treasury.balance,
        );
        if cancelled > 0 {
            crate::debug_log!(
                "economy",
                "freight of an unreachable border settled: {cancelled} shipments cancelled or dropped"
            );
        }
    }

    /// Paces the departures of the arrival carriers admission launched, evenly over the hour
    /// after `slot`, in the order admission listed them. The `admissions` queue creates the
    /// hour's admitted households over the hour and calls this in each slot that created one
    /// (`SIM-02-J`), so no carrier is still held when the slot ends. Freight, shoppers and
    /// visitors leave from their queues.
    pub(super) fn schedule_arrival_departures(&mut self, slot: u64) {
        // The list is drained in place so its capacity is reused the next hour.
        let mut arrivals = std::mem::take(&mut self.agents.held_arrivals);
        let count = arrivals.len();
        for (index, carrier) in arrivals.drain(..).enumerate() {
            self.schedule_trip(
                paced_slot(slot, index, count),
                TripEvent::ArrivalDeparture { carrier },
            );
        }
        self.agents.held_arrivals = arrivals;
    }

    /// The family of each arrival carrier whose car the agent tick just parked steps out beside
    /// it (`PARK-35`), in park order: right after the tick, in the same frame, so the list is
    /// never saved. The points come from the parked place's pose and the simulated car's doors
    /// with the drive-side setting ([`crate::config::LEFT_HAND_DRIVE`]). O(parked arrivals ×
    /// household size × route length).
    pub(super) fn settle_parked_arrivals(&mut self) {
        let mut parked = std::mem::take(&mut self.agents.parked_arrivals);
        for carrier in parked.drain(..) {
            let Some(agent_idx) = self.agents.resolve_agent(carrier) else {
                continue;
            };
            let trip = self.agents.agents.parking_trip[agent_idx];
            if trip.drop_off {
                self.settle_drop_off(agent_idx);
                continue;
            }
            if trip.phase != crate::simulation::parking::ParkingTripPhase::WalkToDoor {
                continue;
            }
            let parking = &self.parking;
            self.households.materialize_parked_carrier(
                agent_idx,
                &mut self.agents,
                &self.allocator,
                self.time.day_index,
                |member| {
                    parking
                        .car_exit_point(trip.destination, member, crate::config::LEFT_HAND_DRIVE, false)
                        .map(|[x, z]| godot::prelude::Vector2::new(x, z))
                },
            );
        }
        self.agents.parked_arrivals = parked;
    }

    // A drop-off at its stop (`PARK-34`): its household steps out at the stopped car's doors
    // and walks to the door, and the car, its driver no carrier any more, leaves for a border,
    // or is removed where it stands when none is reachable. O(household size × route length +
    // B × Q), at the stop.
    fn settle_drop_off(&mut self, agent_idx: usize) {
        use crate::simulation::parking::{ParkingTrip, ParkingTripPhase, doors};
        let trip = self.agents.agents.parking_trip[agent_idx];
        if trip.phase != ParkingTripPhase::PullIn {
            return;
        }
        let (allocator, network, graph) = (&self.allocator, &self.transit_network, &self.region_graph);
        let walking = ParkingTrip { phase: ParkingTripPhase::WalkToDoor, ..trip };
        let stop = self.parking.trip_entrance(walking, true, allocator, network, graph);
        let walk = self.agents.drop_off_walk(agent_idx, &self.parking, allocator, network, graph);
        // The stopped car's pose: its place's, or at the kerb where it stands, nose along the
        // lane it left.
        let a = &self.agents.agents;
        let position = [a.pos_x[agent_idx], 0.0, a.pos_y[agent_idx]];
        let heading = network
            .lane_system
            .lanes
            .get(a.planned_detach_lane_id[agent_idx] as usize)
            .map(|lane| {
                let t = crate::simulation::buildings::allocator::BuildingAllocator::sample_tangent_on_polyline(
                    &lane.geometry,
                    lane.length,
                    a.planned_detach_lane_d[agent_idx],
                );
                (-t.x).atan2(-t.y)
            });
        let parking = &self.parking;
        let drive_side = crate::config::LEFT_HAND_DRIVE;
        self.households.materialize_dropped_off_carrier(
            agent_idx,
            &mut self.agents,
            allocator,
            walk,
            self.time.day_index,
            |member| {
                let [x, z] = if trip.destination.is_none() {
                    let local = doors::exit_point(&doors::CAR_DOORS, member, drive_side, true)?;
                    doors::world_point(position, heading?, local)
                } else {
                    parking.car_exit_point(trip.destination, member, drive_side, true)?
                };
                Some(godot::prelude::Vector2::new(x, z))
            },
        );
        self.logistics.prepare_parking_borders(network, graph);
        let away = stop.is_some_and(|stop| {
            self.agents.drive_drop_off_away(
                agent_idx,
                &stop,
                self.logistics.parking_borders(),
                network,
                graph,
            )
        });
        if !away {
            self.agents.turn_drop_off_back(agent_idx);
            self.agents.retire_drop_off(agent_idx);
        }
    }

    /// Sends the hearses of every cemetery with one at home and a fetch waiting (`ECON-74`), each
    /// for its oldest: after a burial and after the day close, which may have taken a hearse off
    /// the road. A hearse's own return sends its cemetery's next (`Graveyards::check_hearse`).
    /// O(yards + hearses out) plus one route plan a hearse sent.
    pub(crate) fn send_hearses(&mut self) {
        self.households.graveyards.send_hearses(
            &mut self.agents,
            &mut self.parking,
            &self.allocator,
            &self.transit_network,
            &self.region_graph,
        );
    }

    /// Sends the ambulances of every hospital with one at home and a patient waiting (`CIV-04`),
    /// each for its oldest, after the day close, which may have taken one off the road. A call and
    /// an ambulance's own return send their hospital's. O(hospitals + open fetches + bays ×
    /// ambulances out) plus one route plan an ambulance sent.
    pub(crate) fn send_ambulances(&mut self) {
        self.households.hospitals.send(
            &mut self.agents,
            &mut self.parking,
            &self.allocator,
            &self.transit_network,
            &self.region_graph,
        );
    }

    /// Schedules `trip` at `slot`, or the wheel's next slot if that is later, moved out of a
    /// queue-free slot (`event_slot`, `SIM-02-K`). O(log S).
    pub(super) fn schedule_trip(&mut self, slot: u64, trip: TripEvent) {
        let slot = event_slot(slot.max(self.events.next_slot()));
        self.events.schedule(slot, SimEvent::Trip(trip));
    }

    // The first slot after the hour tick that times out shipment `shipment`'s current leg, seen
    // from an event at `slot`: events run before the slot's operational hour, so an hour tick at
    // `slot` itself is still to come. The check there finds the leg overdue (`check_shipment`)
    // unless its carrier arrived first, whose note checks it sooner (`PERF-40`). O(log S).
    fn freight_leg_deadline(&self, shipment: u64, slot: u64) -> u64 {
        let first_tick = slot.div_ceil(SLOTS_PER_HOUR) * SLOTS_PER_HOUR;
        let hours = u64::from(self.logistics.leg_hours_left(shipment));
        first_tick + (hours - 1) * SLOTS_PER_HOUR + 1
    }

    /// Schedules at the next slot the check of each trip whose agent the last tick noted where
    /// its leg ends (`PERF-40`), when that check would settle the leg: a carrier at its
    /// shipment's endpoint (a truck at a kerb stop after its stand's floor), a hearse, a
    /// garbage truck after its time there, an arrival carrier at its home or a drop-off driver done, a shopper where its leg ends, a
    /// visitor whose visit ran its hour on the way. The tick drained its notes in agent order, so
    /// the events are the same at any worker count. Runs after the tick, after the frame's slots
    /// and at the start of a frame and of a settled save, for notes taken outside the tick (a
    /// removal's drop-off stopped where it was, a row an undo restored), so none waits for a save
    /// to miss.
    /// O(A log S) for A notes.
    pub(crate) fn schedule_trip_arrivals(&mut self) {
        let mut arrivals = std::mem::take(&mut self.agents.trip_arrivals);
        let slot = self.events.next_slot();
        for agent in arrivals.drain(..) {
            if let Some(i) = self.agents.resolve_agent(agent) {
                self.schedule_trip_arrival(agent, i, slot);
            }
        }
        self.agents.trip_arrivals = arrivals;
    }

    // One noted agent's check, if its trip's owner would settle anything. O(log S).
    fn schedule_trip_arrival(&mut self, agent: AgentHandle, i: usize, slot: u64) {
        let a = &self.agents.agents;
        let shipment = a.freight_shipment_id[i];
        if fetch_base(shipment).is_some() {
            let at = self.kerb_stand_floor(i, slot).unwrap_or(slot);
            self.schedule_trip(at, TripEvent::FetchCheck { carrier: agent });
            return;
        }
        if service_base(shipment).is_some() {
            self.schedule_service_check(agent, i, slot);
            return;
        }
        if shipment != u64::MAX {
            if self.logistics.carrier_arrived(shipment, &self.agents, &self.allocator) {
                let at = self.kerb_stand_floor_slot(shipment, slot).unwrap_or(slot);
                self.schedule_freight_trip(at, shipment, TripEvent::FreightCheck { shipment });
            }
            return;
        }
        if a.pending_household_size[i] > 0 || a.parking_trip[i].drop_off {
            let home = a.home_building[i];
            let at_home = a.pending_household_size[i] > 0
                && a.transit[i] == TRANSIT_IN_BUILDING
                && a.current_building[i] == home;
            if at_home || self.agents.drop_off_finished(i) {
                self.schedule_trip(slot, TripEvent::ArrivalCheck { carrier: agent });
            }
            return;
        }
        let hid = a.household_id[i];
        if hid < self.households.households.len()
            && self.households.shopper_arrived(hid, i, &self.agents)
        {
            let household = self.households.handles.handle(hid);
            self.schedule_trip(slot, TripEvent::ShopperCheck { household });
            return;
        }
        if a.transit[i] == TRANSIT_IN_BUILDING
            && let Ok(at) = self.overdue_visit(agent)
        {
            self.agents.overdue_visits.remove(at);
            self.schedule_trip(slot, TripEvent::VisitReturn { visitor: agent });
        }
    }

    // Where `visitor` stands in the sorted overdue visits, or would. O(log V).
    fn overdue_visit(&self, visitor: AgentHandle) -> Result<usize, usize> {
        self.agents
            .overdue_visits
            .binary_search_by_key(&visitor.to_bits(), |handle| handle.to_bits())
    }

    /// Rebuilds the overdue visits after a load replaced the agents and the events (`PERF-40`):
    /// each visitor still on its way to its service building, as `end_service_visit` reads it,
    /// whose `VisitReturn` is no longer pending. The list is derived, so a game saved mid-visit
    /// ends the visit at the visitor's arrival as the unbroken game does. O(E + agents).
    pub(crate) fn rebuild_overdue_visits(&mut self) {
        let mut pending: Vec<u64> = self
            .events
            .pending()
            .into_iter()
            .filter_map(|timed| match timed.event {
                SimEvent::Trip(TripEvent::VisitReturn { visitor }) => Some(visitor.to_bits()),
                _ => None,
            })
            .collect();
        pending.sort_unstable();
        let mut overdue = std::mem::take(&mut self.agents.overdue_visits);
        overdue.clear();
        for i in 0..self.agents.len() {
            if self.households.visitor_on_its_way(i, &self.agents) {
                let handle = self.agents.handles.handle(i);
                if pending.binary_search(&handle.to_bits()).is_err() {
                    overdue.push(handle);
                }
            }
        }
        overdue.sort_unstable_by_key(|handle| handle.to_bits());
        self.agents.overdue_visits = overdue;
    }

    // The slot at which the truck of shipment `shipment`, standing at a kerb stop to deliver or
    // be removed (`PARK-36`), has stood `KERB_STAND_FLOOR_MINUTES`, when that is after `slot`: its
    // check then is put off to it, so every delivery at a building without a dock is seen. The
    // stand began at the truck's saved `journey_start_time`; the put-off check is a saved event.
    // `None` for any other carrier. O(log S).
    pub(in crate::nodes::sim::core) fn kerb_stand_floor_slot(&self, shipment: u64, slot: u64) -> Option<u64> {
        let idx = self.logistics.shipment_index(shipment)?;
        let i = self.agents.resolve_agent(self.logistics.shipments[idx].carrier)?;
        self.kerb_stand_floor(i, slot)
    }

    // [`Self::kerb_stand_floor_slot`] of carrier `i`, a truck or a hearse. O(1).
    fn kerb_stand_floor(&self, i: usize, slot: u64) -> Option<u64> {
        use crate::simulation::parking::{KERB_STAND_FLOOR_MINUTES, ParkingTripPhase};
        let trip = &self.agents.parking_trip[i];
        if trip.phase != ParkingTripPhase::AtKerb || trip.freight_gate {
            return None;
        }
        let seconds_per_minute = self.time.seconds_per_minute();
        let stood_s = f64::from((self.agents.sim_time - self.agents.journey_start_time[i]).max(0.0));
        let left_s = KERB_STAND_FLOOR_MINUTES * seconds_per_minute - stood_s;
        (left_s > 0.0).then(|| {
            slot + ((left_s * SLOTS_PER_MINUTE as f64 / seconds_per_minute).ceil() as u64).max(1)
        })
    }

    // The turns due at `slot` in the food aid line of the building `church`, and its one event at
    // the next turn while somebody waits (`ECON-62`). O(1) a turn plus O(log S).
    fn serve_food_aid(&mut self, church: usize, slot: u64) {
        let (household_vat, next) = self.households.serve_food_aid(
            slot,
            church,
            &mut self.agents,
            &mut self.allocator,
            &self.transit_network,
            &self.region_graph,
            &self.fiscal_policy,
            &mut self.treasury.balance,
            Some(&self.parking),
        );
        if let Some(next) = next {
            let church = self.allocator.building_handles.handle(church);
            self.schedule_trip(next, TripEvent::AidServe { church });
        }
        self.collect_household_vat(household_vat);
    }

    // Books the VAT of a shopping trip's purchase or basket. O(1).
    fn collect_household_vat(&mut self, household_vat: f32) {
        if household_vat != 0.0 {
            self.collect_fiscal_revenue(FiscalRevenue {
                household_vat,
                ..FiscalRevenue::default()
            });
        }
    }

    /// Runs one trip event due at `slot`.
    pub(super) fn run_trip_event(
        &mut self,
        event: TripEvent,
        slot: u64,
        observer: &mut impl EconomyObserver,
    ) {
        let next_check = slot + TRIP_CHECK_SLOTS;
        #[cfg(test)]
        let _contract_phase = crate::debug::work::phases::enter(event.contract_phase());
        match event {
            TripEvent::StoredCarArrival { chunk } => self.run_stored_parking_arrivals(chunk, slot),
            TripEvent::ParkingRetry { agent } => {
                if let Some(i) = self.agents.resolve_agent(agent) {
                    self.agents.agents.parking_trip[i].retry_pending = false;
                    self.agents.agents.next_replan_time[i] = 0.0;
                    self.agents.wake_parking_agent(agent);
                }
            }
            TripEvent::FreightDispatch { shipment } => {
                if !self.logistics.trip_event_due(shipment, slot) {
                    return;
                }
                if self.logistics.dispatch_shipment(
                    shipment,
                    &mut self.allocator,
                    &mut self.agents,
                    &mut self.parking,
                    &self.transit_network,
                    &self.region_graph,
                    &mut self.treasury.balance,
                ) {
                    // Its arrival is noted; the check at the leg's deadline times it out.
                    let deadline = self.freight_leg_deadline(shipment, slot);
                    self.schedule_freight_trip(
                        deadline,
                        shipment,
                        TripEvent::FreightCheck { shipment },
                    );
                }
            }
            TripEvent::FreightCheck { shipment } => {
                crate::debug::work::add(crate::debug::work::Work::TripChecks, 1);
                if !self.logistics.trip_event_due(shipment, slot) {
                    return;
                }
                if let Some(later) = self.kerb_stand_floor_slot(shipment, slot) {
                    self.schedule_freight_trip(later, shipment, TripEvent::FreightCheck { shipment });
                    return;
                }
                let under_way = {
                    let mut on_delivery = |delivered: &Shipment, allocator: &BuildingAllocator| {
                        observer.freight_delivered(delivered, allocator)
                    };
                    self.logistics.check_shipment(
                        shipment,
                        &mut self.allocator,
                        &mut self.agents,
                        &self.transit_network,
                        &self.region_graph,
                        &mut self.treasury.balance,
                        &mut on_delivery,
                    )
                };
                if under_way {
                    // On a leg, the one just started at a delivery or one a note checked early:
                    // its deadline, unless its arrival is noted first (`PERF-40`).
                    let deadline = self.freight_leg_deadline(shipment, slot);
                    self.schedule_freight_trip(
                        deadline,
                        shipment,
                        TripEvent::FreightCheck { shipment },
                    );
                }
            }
            TripEvent::FetchCheck { carrier } => {
                crate::debug::work::add(crate::debug::work::Work::TripChecks, 1);
                let standing = self.agents.resolve_agent(carrier);
                if let Some(later) = standing.and_then(|i| self.kerb_stand_floor(i, slot)) {
                    self.schedule_trip(later, TripEvent::FetchCheck { carrier });
                    return;
                }
                if standing.is_some_and(|i| self.agents.vehicle_type[i] == VEHICLE_AMBULANCE) {
                    self.households.check_ambulance(
                        carrier,
                        &mut self.agents,
                        &mut self.parking,
                        &self.allocator,
                        &self.transit_network,
                        &self.region_graph,
                    );
                    return;
                }
                self.households.graveyards.check_hearse(
                    carrier,
                    &mut self.agents,
                    &mut self.parking,
                    &self.allocator,
                    &self.transit_network,
                    &self.region_graph,
                );
            }
            TripEvent::ServiceCheck { carrier } => {
                crate::debug::work::add(crate::debug::work::Work::TripChecks, 1);
                self.check_service(carrier);
            }
            TripEvent::ShopperDeparture { household } => {
                if let Some(hid) = self.households.handles.resolve(household)
                    && self
                        .households
                        .release_shopper(
                            slot,
                            hid,
                            &mut self.agents,
                            &mut self.allocator,
                            &self.transit_network,
                            &self.region_graph,
                            Some(&self.parking),
                        )
                {
                    // Its arrival is noted, and the household's hourly phase times its leg out.
                }
            }
            TripEvent::ShopperCheck { household } => {
                crate::debug::work::add(crate::debug::work::Work::TripChecks, 1);
                let Some(hid) = self.households.handles.resolve(household) else {
                    return;
                };
                // A leg still under way is checked again at its arrival (`PERF-40`).
                if self.households.food_aid_under_way(hid) {
                    let unserved = self.households.check_food_aid_trip(
                        slot,
                        hid,
                        &mut self.agents,
                        &mut self.allocator,
                        &self.fiscal_policy,
                    );
                    if let Some(church) = unserved {
                        self.serve_food_aid(church, slot);
                    }
                    return;
                }
                let (_, household_vat) = self.households.check_shopping_trip(
                    hid,
                    &mut self.agents,
                    &mut self.allocator,
                    &self.transit_network,
                    &self.region_graph,
                    self.fiscal_policy.household_vat_rate,
                    Some(&self.parking),
                );
                self.collect_household_vat(household_vat);
            }
            TripEvent::AidServe { church } => {
                crate::debug::work::add(crate::debug::work::Work::TripChecks, 1);
                if let Some(church) = self.allocator.building_handles.resolve(church) {
                    self.serve_food_aid(church, slot);
                }
            }
            TripEvent::VisitDeparture { visitor } => {
                if let Some(agent_idx) = self.agents.resolve_agent(visitor)
                    && self.agents.release_visitor(agent_idx, &self.allocator, &self.parking)
                {
                    // A visit lasts until the hour after the visitor set out, as visits that
                    // all left on the hour ended at the next one.
                    self.schedule_trip(slot + SLOTS_PER_HOUR, TripEvent::VisitReturn { visitor });
                }
            }
            TripEvent::VisitReturn { visitor } => {
                crate::debug::work::add(crate::debug::work::Work::TripChecks, 1);
                if let Some(agent_idx) = self.agents.resolve_agent(visitor)
                    && self.households.end_service_visit(
                        agent_idx,
                        &mut self.agents,
                        &self.allocator,
                    )
                {
                    // Still on its way: its arrival ends the visit (`PERF-40`). Visitors removed
                    // on their way leave the list here, O(V) for V overdue visits.
                    let agents = &mut self.agents;
                    let handles = &agents.handles;
                    agents
                        .overdue_visits
                        .retain(|&handle| handles.resolve(handle).is_some());
                    if let Err(at) = self.overdue_visit(visitor) {
                        self.agents.overdue_visits.insert(at, visitor);
                    }
                }
            }
            TripEvent::ArrivalDeparture { carrier } => {
                // The event of a carrier the prepared city placed at home finds a resident, whose
                // hold is its shopping trip's (`PARK-52`).
                if let Some(agent_idx) = self.agents.resolve_agent(carrier)
                    && self.agents.pending_household_size[agent_idx] > 0
                    && self.agents.departure_held(agent_idx)
                {
                    if !self.agents.start_parking_move_in(agent_idx, &mut self.parking,
                        &self.allocator, &self.transit_network, &self.region_graph) {
                        let home = self.agents.home_building[agent_idx];
                        crate::debug_log!(
                            crate::debug::Channel::Spawn,
                            "arrival departure waits: no road to a stop carrier={} home={} border={} car={} edge={:?}",
                            agent_idx,
                            home,
                            self.agents.current_node[agent_idx],
                            !self.agents.agents.parking_trip[agent_idx].vehicle.is_none(),
                            self.allocator.entrances.get(home).map(|e| (e.edge_idx, e.car_lane_fwd, e.car_lane_bkw)),
                        );
                        self.schedule_trip(next_check, TripEvent::ArrivalDeparture { carrier });
                        return;
                    }
                    self.agents.release_departure(agent_idx);
                    {
                        use crate::debug::work::{Work, add};
                        add(Work::ArrivalLaunches, 1);
                        if self.agents.agents.parking_trip[agent_idx].drop_off {
                            add(Work::ArrivalDropOffs, 1);
                        } else if self.agents.agents.transit_mode[agent_idx]
                            == crate::simulation::economy::agents::MODE_WALK
                        {
                            add(Work::ArrivalBorderWalks, 1);
                        }
                    }
                    // Its arrival at home, or its drop-off's end, is noted (`PERF-40`).
                }
            }
            TripEvent::ArrivalCheck { carrier } => {
                crate::debug::work::add(crate::debug::work::Work::TripChecks, 1);
                let Some(agent_idx) = self.agents.resolve_agent(carrier) else {
                    return;
                };
                if self.agents.pending_household_size[agent_idx] == 0 {
                    // A drop-off car on its way back is checked until it stands at its border
                    // (`PARK-34`).
                    if self.agents.drop_off_finished(agent_idx) {
                        self.agents.retire_drop_off(agent_idx);
                    }
                    return;
                }
                // One still on its way is checked again when it reaches its home.
                self.households.materialize_arrival_carrier(
                    agent_idx,
                    &mut self.agents,
                    &self.allocator,
                    day_of_slot(slot),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::core::config::WorldConfig;
    use crate::simulation::core::scheduler::SLOTS_PER_MINUTE;

    #[test]
    fn trip_events_round_trip_through_saved_rows() {
        let household = Handle::from_parts(7, 3);
        let agent = Handle::from_parts(9, 2);
        for trip in [
            TripEvent::FreightDispatch { shipment: 42 },
            TripEvent::FreightCheck { shipment: 43 },
            TripEvent::ShopperDeparture { household },
            TripEvent::ShopperCheck { household },
            TripEvent::VisitDeparture { visitor: agent },
            TripEvent::VisitReturn { visitor: agent },
            TripEvent::ArrivalDeparture { carrier: agent },
            TripEvent::ArrivalCheck { carrier: agent },
            TripEvent::AidServe { church: Handle::from_parts(5, 1) },
        ] {
            let (kind, a) = SimEvent::Trip(trip).to_saved();
            assert_eq!(SimEvent::from_saved(kind, a), Some(SimEvent::Trip(trip)));
        }
    }

    #[test]
    fn held_trips_leave_evenly_over_the_following_hour() {
        let mut core = SimCore::new(WorldConfig::new(512.0, 512.0, 40.0, 10.0));
        let slot = core.events.next_slot() - 1;
        core.agents
            .held_arrivals
            .extend((0..120).map(|index| Handle::from_parts(index, 0)));
        core.schedule_arrival_departures(slot);
        assert!(core.agents.held_arrivals.is_empty());
        let pending = core.events.pending();
        let mut per_minute = [0_u32; 60];
        for timed in &pending {
            assert!(timed.slot > slot && timed.slot < slot + SLOTS_PER_HOUR);
            assert!(matches!(
                timed.event,
                SimEvent::Trip(TripEvent::ArrivalDeparture { .. })
            ));
            per_minute[((timed.slot - slot - 1) / SLOTS_PER_MINUTE) as usize] += 1;
        }
        assert_eq!(pending.len(), 120);
        assert!(per_minute.iter().all(|&count| count <= 120 / 60 + 2));
    }

    #[test]
    fn only_a_shipments_recorded_trip_event_steps_it() {
        use crate::simulation::economy::logistics::{
            CarrierClass, ShipmentEndpoint, ShipmentStatus,
        };
        let mut core = SimCore::new(WorldConfig::new(512.0, 512.0, 40.0, 10.0));
        let slot = core.events.next_slot();
        // A return leg whose carrier is gone finishes at its next live check.
        core.logistics.shipments.push(Shipment {
            id: 0,
            resource_runtime_id: 1,
            amount: 40.0,
            source: ShipmentEndpoint::OwaBorder(0),
            destination: ShipmentEndpoint::Building(0),
            carrier_class: CarrierClass::Truck,
            status: ShipmentStatus::Returning,
            carrier: Handle::from_parts(3, 1),
            total_cost: 0.0,
            freight_cost: 0.0,
            eta_hours: 1,
            leg_started_hour: 0,
            trip_event_slot: slot + 2,
            cargo_loaded: true,
        });
        let check = TripEvent::FreightCheck { shipment: 0 };
        core.run_trip_event(check, slot + 1, &mut ());
        assert_eq!(
            core.logistics.shipments[0].status,
            ShipmentStatus::Returning
        );
        core.run_trip_event(check, slot + 2, &mut ());
        assert_eq!(
            core.logistics.shipments[0].status,
            ShipmentStatus::Fulfilled
        );
    }

    #[test]
    fn a_clock_set_directly_keeps_trips_in_progress() {
        let mut core = SimCore::new(WorldConfig::new(512.0, 512.0, 40.0, 10.0));
        let slot = core.events.next_slot() - 1;
        core.schedule_trip(slot + 500, TripEvent::FreightCheck { shipment: 5 });
        core.schedule_trip(
            slot + 5 * SLOTS_PER_HOUR,
            TripEvent::FreightCheck { shipment: 6 },
        );
        core.time.minute_of_day += 120;
        core.align_events_to_clock();
        let pending = core.events.pending();
        assert_eq!(
            pending.iter().map(|timed| timed.slot).collect::<Vec<_>>(),
            [core.time.absolute_slot() + 1, slot + 5 * SLOTS_PER_HOUR],
            "an overdue check fires next, a later one keeps its slot"
        );
    }
}
