// SPDX-License-Identifier: GPL-3.0-or-later

//! Event-driven resident recovery preserves the driver's actual position and vehicle identity.

use super::*;
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::agents::tick::lane_nav::{
    car_route_start, is_connector, lane_origin_node, road_lane_ahead,
};
use crate::simulation::economy::agents::tick::movement::retry_after_s;
use crate::simulation::economy::agents::tick::{DROP_OFF_KERB_INSET_M, kerb_stop_entrance};
use crate::simulation::economy::agents::tick::planning::{
    BuiltNetworkReplan, ReplanFailure, plan_network_replan, quote_parking_leg_from_lane,
};
use crate::simulation::economy::agents::tick::trip_failures::{FailureCause, FailureOutcome};
use crate::simulation::economy::agents::remap::nearest_sidewalk;
use crate::simulation::economy::agents::walker_gait::walker_speed;
use crate::simulation::economy::agents::{
    ACCESS_LANE_ATTACH_PENDING, ACCESS_WALK_TO_SIDEWALK, ACTIVITY_HOME, TRANSIT_ACCESS_INGRESS,
    TRANSIT_NETWORK, traffic_weight,
};
use crate::simulation::network::lanes::LaneType;
use crate::simulation::parking::Place;
use godot::prelude::Vector2;

// A rewritten itinerary keeps retired geometry only for the endpoints it still names. O(1).
fn release_superseded_links(parking: &mut ParkingSystem, trip: ParkingTrip) {
    parking.retain_retired_places(
        trip.vehicle,
        [trip.walk_origin, trip.source, trip.destination],
    );
}

impl AgentSystem {
    // The building agent `i`'s itinerary leads to, once its trip may have been taken from it
    // (`TRAFFIC-29`): the job or home it went to ended, or the building went. The destination it
    // holds comes first, a move home after a demolition; then its home; with neither it goes on
    // to the building it was going to, which still shelters it. With no building left it leaves
    // the car and `None` comes back. A car still on the road takes a bay at the new building if
    // one is free, else parks where it is booked and walks. O(k).
    fn parking_trip_target(
        &mut self,
        i: usize,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
    ) -> Option<usize> {
        let mut trip = self.agents.parking_trip[i];
        let named = allocator
            .building_handles
            .resolve(Handle::from_bits(trip.target));
        let live = |building: usize| (building < allocator.buildings.len()).then_some(building);
        let held = live(self.agents.target_building[i]);
        if named.is_some() && named == held {
            return named;
        }
        let home = live(self.agents.home_building[i]);
        let Some(target) = held.or(home).or(named) else {
            self.settle_without_car(i, parking);
            return None;
        };
        if Some(target) != named {
            trip.target = allocator.building_handles.handle(target).to_bits();
            if matches!(trip.phase, ParkingTripPhase::PullOut | ParkingTripPhase::Drive)
                && let Some(candidate) = parking.first_free_candidate(trip.target)
            {
                parking.cancel_reservation(trip.vehicle);
                if parking.reserve(trip.vehicle, candidate.place) {
                    trip.destination = candidate.place;
                }
            }
            self.agents.parking_trip[i] = trip;
            release_superseded_links(parking, trip);
        }
        if held.is_none() {
            crate::debug::work::add(crate::debug::work::Work::DriversHomeAfterCancel, 1);
            let a = &mut self.agents;
            a.target_building[i] = target;
            a.planned_target_building[i] = usize::MAX;
            a.journey_start_time[i] = self.sim_time;
            if Some(target) == home {
                a.activity[i] = ACTIVITY_HOME;
                a.planned_activity[i] = ACTIVITY_HOME;
            }
        }
        Some(target)
    }

    // A drop-off's recovery (`PARK-34`), before the shared one: its stop's place gone, it stops
    // at the kerb instead; a pull-out with its plan lost or a home gone ends the trip, and the
    // car goes back to its border ([`AgentSystem::turn_drop_off_back`]). True when the shared
    // recovery plans on from here. O(1) plus one entrance lookup.
    fn prepare_drop_off_recovery(
        &mut self,
        i: usize,
        parking: &ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> bool {
        let trip = self.agents.parking_trip[i];
        let home = allocator.building_handles.resolve(Handle::from_bits(trip.target));
        if trip.phase == ParkingTripPhase::PullOut || home.is_none() {
            self.turn_drop_off_back(i);
            return false;
        }
        if !trip.destination.is_none()
            && parking.place_entrance(trip.destination, allocator, network, graph).is_none()
        {
            self.agents.parking_trip[i].destination = Handle::NONE;
        }
        true
    }

    // No destination, no home and the building gone: the itinerary ends here. The car stays in
    // its bay, or from the road goes off the map until a bay takes it, and the driver settles
    // where it stands for its household's next home, as an evicted resident does. A delivery's
    // carrier retires instead. O(log W).
    fn settle_without_car(&mut self, i: usize, parking: &mut ParkingSystem) {
        let trip = self.agents.parking_trip[i];
        parking.cancel_reservation(trip.vehicle);
        parking.set_moving(trip.vehicle, false);
        parking.finish_outing(trip.vehicle, self.handles.handle(i));
        parking.clear_retired_places(trip.vehicle);
        parking.store_left_car(trip.vehicle);
        self.leave_lane_buckets(i);
        let a = &mut self.agents;
        a.parking_trip[i] = ParkingTrip {
            vehicle: trip.vehicle,
            arrival_ownership: trip.arrival_ownership,
            ..Default::default()
        };
        a.transit_mode[i] = MODE_WALK;
        a.transit[i] = TRANSIT_ACCESS_INGRESS;
        a.target_building[i] = usize::MAX;
        a.current_lane_id[i] = usize::MAX;
        a.lane_distance[i] = 0.0;
        if trip.delivery_only {
            self.completed_parking_deliveries.push(self.handles.handle(i));
        }
    }

    pub(super) fn recover_parking_trip(
        &mut self,
        i: usize,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        self.recover_parking_leg(i, parking, allocator, network, graph);
        // A failure the movement pass handed over and no outcome above reported: the leg was
        // planned again (`TRAFFIC-32`).
        self.record_parking_outcome(i, None, FailureOutcome::Replans);
    }

    fn recover_parking_leg(
        &mut self,
        i: usize,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        if self.agents.parking_trip[i].drop_off
            && !self.prepare_drop_off_recovery(i, parking, allocator, network, graph)
        {
            return;
        }
        let Some(target) = self.parking_trip_target(i, parking, allocator) else {
            return;
        };
        let mut trip = self.agents.parking_trip[i];
        // A pull-in that reached its bay needs no route: the walk to the door is next.
        if trip.phase == ParkingTripPhase::PullIn && trip.ready && !trip.replan_needed {
            return;
        }
        if trip.phase == ParkingTripPhase::WalkToCar && trip.ready && !trip.replan_needed {
            let Some(origin) = parking.place_entrance(trip.source, allocator, network, graph)
            else {
                self.queue_parking_retry(i, 30);
                return;
            };
            if let Some(actual) = parking.vehicle_place(trip.vehicle)
                && actual != trip.source
            {
                let Some(destination) = parking.place_entrance(actual, allocator, network, graph)
                else {
                    self.queue_parking_retry(i, 30);
                    return;
                };
                let Some(quote) = quote_parking_leg(
                    MODE_WALK,
                    &origin,
                    &destination,
                    [0.0; 2],
                    network,
                    graph,
                    &self.pathfind_count,
                    None,
                ) else {
                    self.queue_parking_retry(i, 30);
                    return;
                };
                let Some(plan) = self.materialize_parking_leg(
                    i,
                    &quote,
                    target,
                    self.agents.activity[i],
                    None,
                    network,
                    graph,
                ) else {
                    return;
                };
                trip.walk_origin = trip.source;
                trip.source = actual;
                trip.ready = false;
                trip.replan_needed = false;
                self.agents.parking_trip[i] = trip;
                release_superseded_links(parking, trip);
                self.apply_parking_leg(i, plan, &origin);
                return;
            }
            if parking.vehicle_place(trip.vehicle).is_some()
                && let Some(candidate) = parking.first_free_candidate(trip.target)
                && parking.reserve(trip.vehicle, candidate.place)
            {
                trip.destination = candidate.place;
                trip.replan_needed = false;
                self.agents.parking_trip[i] = trip;
                release_superseded_links(parking, trip);
                return;
            }
            // The reservation vanished before driving. Continue on foot from the actual bay,
            // across the yard to a door of its own building (`PARK-40` round W3).
            let Some(destination) = allocator.entrances.get(target) else {
                self.queue_parking_retry(i, 30);
                return;
            };
            let Some(quote) = quote_bay_walk(
                trip.source,
                &origin,
                target,
                destination,
                true,
                parking,
                allocator,
                network,
                graph,
                &self.pathfind_count,
                None,
            ) else {
                if target == self.agents.home_building[i]
                    && !trip.delivery_only
                    && parking.catchment(trip.target).iter().all(|bay| bay.place != trip.source)
                {
                    // No bay left by its home and no walk there: it drives home to the kerb
                    // (`TRAFFIC-64`).
                    parking.cancel_reservation(trip.vehicle);
                    trip.destination = Handle::NONE;
                    trip.replan_needed = false;
                    self.agents.parking_trip[i] = trip;
                    release_superseded_links(parking, trip);
                    return;
                }
                self.queue_parking_retry(i, 30);
                return;
            };
            let Some(plan) = self.materialize_parking_leg(
                i,
                &quote,
                target,
                self.agents.activity[i],
                None,
                network,
                graph,
            ) else {
                return;
            };
            parking.cancel_reservation(trip.vehicle);
            trip.destination = trip.source;
            trip.phase = ParkingTripPhase::WalkToDoor;
            trip.ready = false;
            trip.replan_needed = false;
            self.agents.parking_trip[i] = trip;
            release_superseded_links(parking, trip);
            self.apply_parking_leg(i, plan, &origin);
            return;
        }
        if matches!(
            trip.phase,
            ParkingTripPhase::PullOut | ParkingTripPhase::Drive | ParkingTripPhase::PullIn
        ) && !trip.drop_off
            && !parking.trip_reserved(trip.vehicle, trip.destination)
        {
            if trip.bound_for_kerb() && trip.phase == ParkingTripPhase::PullIn {
                // Beside its home already.
                self.get_out_at_the_kerb(i, parking, allocator, network, graph);
                return;
            }
            let candidate = parking.first_free_candidate(trip.target);
            let to_kerb = trip.bound_for_kerb()
                // Off the road still, on its way home from its bay (`TRAFFIC-64`).
                || (trip.phase == ParkingTripPhase::PullOut
                    && target == self.agents.home_building[i]
                    && !trip.delivery_only
                    && self.agents.crossing_lane[i] == u32::MAX);
            if let Some(candidate) = candidate {
                if !parking.reserve(trip.vehicle, candidate.place) {
                    self.retry_clear_of_junction(i, network, graph);
                    return;
                }
                if trip.phase == ParkingTripPhase::PullIn {
                    trip.source = trip.destination;
                    trip.phase = ParkingTripPhase::PullOut;
                }
                trip.destination = candidate.place;
            } else if to_kerb {
                parking.cancel_reservation(trip.vehicle);
                trip.destination = Handle::NONE;
            } else {
                self.no_free_bay(i, target, parking, allocator, network, graph);
                return;
            }
            self.agents.parking_trip[i] = trip;
            release_superseded_links(parking, trip);
        }
        let destination = if trip.phase == ParkingTripPhase::WalkToDoor {
            allocator.entrances.get(target).cloned()
        } else {
            parking.trip_entrance(trip, false, allocator, network, graph)
        };
        let Some(destination) = destination else {
            self.retry_clear_of_junction(i, network, graph);
            return;
        };
        if trip.phase == ParkingTripPhase::WalkToCar
            && self.agents.transit[i] == TRANSIT_ACCESS_EGRESS
        {
            // The walk lost its plan before it reached the sidewalk (`PARK-53`): it is planned
            // again from the bay or door it left. With that door gone too it goes on from the
            // car, as a walk across a yard whose plan went does (`PARK-11`).
            let Some(origin) = parking
                .trip_entrance(trip, true, allocator, network, graph)
                .or_else(|| allocator.entrances.get(self.agents.current_building[i]).cloned())
            else {
                self.agents.parking_trip[i].replan_needed = false;
                return;
            };
            let count = &self.pathfind_count;
            let Some(quote) = quote_parking_leg(
                MODE_WALK, &origin, &destination, [0.0; 2], network, graph, count, None,
            ) else {
                self.queue_parking_retry(i, 30);
                return;
            };
            let Some(plan) = self.materialize_parking_leg(
                i, &quote, target, self.agents.activity[i], None, network, graph,
            ) else {
                return;
            };
            let position = (self.agents.pos_x[i], self.agents.pos_y[i]);
            self.apply_parking_leg(i, plan, &origin);
            (self.agents.pos_x[i], self.agents.pos_y[i]) = position;
        } else if trip.phase == ParkingTripPhase::PullOut {
            let Some(origin) = parking.place_entrance(trip.source, allocator, network, graph)
            else {
                self.queue_parking_retry(i, 30);
                return;
            };
            let Some(quote) = quote_parking_leg(
                MODE_CAR,
                &origin,
                &destination,
                [
                    parking.maneuver_seconds(trip.source),
                    parking.maneuver_seconds(trip.destination),
                ],
                network,
                graph,
                &self.pathfind_count,
                None,
            ) else {
                self.queue_parking_retry(i, 30);
                return;
            };
            let Some(plan) = self.materialize_parking_leg(
                i,
                &quote,
                target,
                self.agents.activity[i],
                None,
                network,
                graph,
            ) else {
                return;
            };
            let position = (self.agents.pos_x[i], self.agents.pos_y[i]);
            self.apply_parking_leg(i, plan, &origin);
            self.agents.pos_x[i] = position.0;
            self.agents.pos_y[i] = position.1;
        } else if self.is_in_a_junction_on_its_drive(i, trip, network)
            && let Some(start) = self.drive_start(i, trip, network, graph)
        {
            let planned =
                self.plan_drive_from(i, start, target, destination, allocator, network, graph);
            if planned.is_err() && trip.drop_off {
                // A drop-off cut off from its stop waits and plans again (`PARK-34`): it has no
                // bay to park in nearby and no home to turn to.
                self.retry_clear_of_junction(i, network, graph);
                return;
            }
            if let Err(failure) = planned
                && !self.drive_cut_off(
                    i,
                    target,
                    start,
                    FailureCause::NoRoute(failure),
                    parking,
                    allocator,
                    network,
                    graph,
                )
            {
                return;
            }
        } else {
            let (lane, distance) = if self.agents.current_lane_id[i] != usize::MAX {
                (self.agents.current_lane_id[i], self.agents.lane_distance[i])
            } else if self.agents.access_flags[i] & ACCESS_LANE_ATTACH_PENDING != 0 {
                (
                    self.agents.planned_attach_lane_id[i] as usize,
                    self.agents.planned_attach_lane_d[i],
                )
            } else if trip.phase == ParkingTripPhase::Drive
                && self.agents.transit[i] == TRANSIT_ACCESS_INGRESS
                && !trip.drop_off
            {
                // On its drive but off the road, with no lane, node or attach point to plan
                // from: no retry could ever plan it (`TRAFFIC-54`). It gives the car up and
                // goes on to its target on foot, as a rehoused resident does.
                self.settle_without_car(i, parking);
                self.agents.target_building[i] = target;
                self.agents.planned_target_building[i] = target;
                self.agents.next_replan_time[i] = 0.0;
                return;
            } else {
                self.queue_parking_retry(i, 30);
                return;
            };
            if network
                .lane_system
                .lanes
                .get(lane)
                .is_none_or(|l| l.edge_id == usize::MAX)
            {
                self.queue_parking_retry(i, 30);
                return;
            }
            let mode = self.agents.transit_mode[i];
            let pull_in = if mode == MODE_CAR {
                parking.maneuver_seconds(trip.destination)
            } else {
                0.0
            };
            let Some(quote) = quote_parking_leg_from_lane(
                mode,
                lane,
                distance,
                &destination,
                pull_in,
                network,
                graph,
                &self.pathfind_count,
            ) else {
                if trip.phase != ParkingTripPhase::Drive || mode != MODE_CAR {
                    self.queue_parking_retry(i, 30);
                    return;
                }
                if !self.drive_on_from_lane_end(
                    i,
                    lane,
                    target,
                    destination,
                    parking,
                    allocator,
                    network,
                    graph,
                ) {
                    return;
                }
                self.agents.parking_trip[i].ready = false;
                self.agents.parking_trip[i].replan_needed = false;
                self.agents.next_replan_time[i] = 0.0;
                return;
            };
            let Some(plan) = self.materialize_parking_leg(
                i,
                &quote,
                target,
                self.agents.activity[i],
                None,
                network,
                graph,
            ) else {
                return;
            };
            let a = &mut self.agents;
            a.planned_attach_node[i] = plan.planned_attach_node;
            a.planned_attach_lane_id[i] = plan.planned_attach_lane_id as u32;
            a.planned_attach_lane_d[i] = plan.planned_attach_lane_d;
            a.planned_detach_node[i] = plan.planned_detach_node;
            a.planned_detach_lane_id[i] = plan.planned_detach_lane_id as u32;
            a.planned_detach_lane_d[i] = plan.planned_detach_lane_d;
            a.current_path[i] = plan.current_path;
            a.walk_lanes[i].clear();
            a.current_path_index[i] = usize::from(a.current_path[i].len() >= 2);
            a.access_flags[i] =
                plan.access_flags | (a.access_flags[i] & ACCESS_LANE_ATTACH_PENDING);
            a.transit[i] = TRANSIT_NETWORK;
        }
        self.agents.parking_trip[i].ready = false;
        self.agents.parking_trip[i].replan_needed = false;
        self.agents.next_replan_time[i] = 0.0;
    }

    // `PARK-59`: car `i`'s booked bay is gone and no bay of where it goes is free. A car standing
    // in the road does not wait there for one: on its drive the driver gives the trip up by the
    // cut-off rule (`drive_cut_off`), from its road's end or the node it stands at. One caught on
    // its way across a lane into or out of a bay (`PARK-32`), or on its way into a bay by its own
    // home, leaves the road where it stands, unless no walkway is in reach there: it takes its lane
    // again and gives the trip up by the cut-off rule (`TRAFFIC-64`). Any other car off the road,
    // on its way between its lane and a bay, waits there and asks again every 30 game minutes.
    // O(1) plus the cut-off's queries.
    fn no_free_bay(
        &mut self,
        i: usize,
        target: usize,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        let trip = self.agents.parking_trip[i];
        let cause = FailureCause::NoFreeBay { building: target };
        if trip.phase == ParkingTripPhase::Drive {
            if let Some(start) = self.drive_start(i, trip, network, graph) {
                if self.drive_cut_off(
                    i, target, start, cause, parking, allocator, network, graph,
                ) {
                    let a = &mut self.agents;
                    a.parking_trip[i].ready = false;
                    a.parking_trip[i].replan_needed = false;
                    a.next_replan_time[i] = 0.0;
                }
                return;
            }
        } else if self.agents.crossing_lane[i] != u32::MAX
            || (trip.phase == ParkingTripPhase::PullIn && target == self.agents.home_building[i])
        {
            if trip.delivery_only || self.walkway_in_reach(i, network, graph) {
                self.record_parking_outcome(i, Some(cause), FailureOutcome::ParkingRecovery);
                self.leave_the_road(i, parking, network, graph);
                return;
            }
            if let Some(start) = self.take_its_lane_again(i, parking, network, graph) {
                if self.drive_cut_off(
                    i, target, start, cause, parking, allocator, network, graph,
                ) {
                    self.agents.parking_trip[i].ready = false;
                    self.agents.parking_trip[i].replan_needed = false;
                    self.agents.next_replan_time[i] = 0.0;
                }
                return;
            }
        }
        self.queue_parking_retry(i, 30);
    }

    // Whether someone put on foot where agent `i` stands could walk on: a sidewalk within what a
    // walker crosses the ground (`nearest_sidewalk`). O(log roads + sidewalks in reach).
    fn walkway_in_reach(&self, i: usize, network: &TransitNetwork, graph: &RegionGraph) -> bool {
        let at = Vector2::new(self.agents.pos_x[i], self.agents.pos_y[i]);
        nearest_sidewalk(at, &network.lane_system, graph).is_some()
    }

    // Car `i`, between its lane and a bay, is held for the lane point it left or was to join and
    // is on its drive again. Where it then plans from (`drive_start`), or `None`, with nothing
    // changed, when that lane is gone. O(1).
    fn take_its_lane_again(
        &mut self,
        i: usize,
        parking: &mut ParkingSystem,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Option<(u32, usize)> {
        let a = &mut self.agents;
        let (lane, d, node) = if a.parking_trip[i].phase == ParkingTripPhase::PullIn {
            (a.planned_detach_lane_id[i], a.planned_detach_lane_d[i], a.planned_detach_node[i])
        } else {
            (a.planned_attach_lane_id[i], a.planned_attach_lane_d[i], a.planned_attach_node[i])
        };
        let start = car_route_start(lane as usize, network, graph)?;
        parking.release(a.parking_trip[i].vehicle);
        a.crossing_lane[i] = u32::MAX;
        a.crossing_wait_s[i] = 0.0;
        a.current_building[i] = usize::MAX;
        a.parking_trip[i].phase = ParkingTripPhase::Drive;
        a.hold_for_lane_attach(i, &network.lane_system, lane as usize, d, node);
        Some(start)
    }

    // `TRAFFIC-64`: car `i` stands at the kerb by the door it drove to for want of a bay. The
    // driver gets out and walks in, and only now the car goes off the map (`leave_the_road`). One
    // whose trip was taken as it pulled in goes in all the same, as from a bay. O(as there).
    pub(super) fn get_out_at_the_kerb(
        &mut self,
        i: usize,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        let door = allocator
            .building_handles
            .resolve(Handle::from_bits(self.agents.parking_trip[i].target));
        if self.agents.target_building[i] == usize::MAX
            && let Some(door) = door
        {
            self.agents.target_building[i] = door;
        }
        self.leave_the_road(i, parking, network, graph);
    }

    // `PARK-59`: car `i` stands where its driver gets out and no bay it could park in is free: at
    // the kerb by the door it drove to (`get_out_at_the_kerb`), or on the road with a walkway in
    // reach, which every caller has seen to (`TRAFFIC-64`). The car goes off the map, where the
    // off-map retry brings it back to a bay by its home once one is free, and the driver goes on to
    // its destination on foot: straight across the ground to the nearest sidewalk and on from
    // there, by the walker rules (`walk_to_sidewalk`). A car that carries no driver of its own (a
    // stored car on its way in) ends its delivery and waits off the map again. O(log W + log roads
    // + sidewalks in reach).
    fn leave_the_road(
        &mut self,
        i: usize,
        parking: &mut ParkingSystem,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        let building = self.agents.target_building[i];
        self.record_parking_outcome(i, None, FailureOutcome::LeavesCar { building });
        // One that has just joined the road may still hold the bay it left.
        parking.release(self.agents.parking_trip[i].vehicle);
        let delivery = self.agents.parking_trip[i].delivery_only;
        self.settle_without_car(i, parking);
        let a = &mut self.agents;
        a.crossing_lane[i] = u32::MAX;
        a.crossing_wait_s[i] = 0.0;
        if delivery {
            return;
        }
        a.target_building[i] = building;
        a.current_building[i] = usize::MAX;
        a.transit[i] = TRANSIT_NETWORK;
        a.current_path[i].clear();
        a.walk_lanes[i].clear();
        a.current_path_index[i] = 0;
        a.planned_detach_node[i] = u32::MAX;
        a.planned_detach_lane_id[i] = u32::MAX;
        a.planned_detach_lane_d[i] = 0.0;
        a.lane_change_from_lane_id[i] = u32::MAX;
        a.lane_change_start_d[i] = 0.0;
        a.lane_change_length_m[i] = 0.0;
        a.overtake_blocked_time_s[i] = 0.0;
        a.overtake_cooldown_s[i] = 0.0;
        a.network_replan_failures[i] = 0;
        a.next_replan_time[i] = 0.0;
        a.access_flags[i] = 0;
        a.speed[i] = 0.0;
        let at = Vector2::new(a.pos_x[i], a.pos_y[i]);
        if let Some(sidewalk) = nearest_sidewalk(at, &network.lane_system, graph) {
            // As a walker off every sidewalk sets off for one (`start_sidewalk_walk`).
            a.planned_attach_lane_id[i] = sidewalk.lane_id as u32;
            a.planned_attach_lane_d[i] = sidewalk.lane_d;
            a.current_edge[i] = sidewalk.edge_id;
            a.access_flags[i] = ACCESS_WALK_TO_SIDEWALK;
            a.speed[i] = walker_speed(a.schedule_seed[i]);
        }
        self.join_lane_buckets(i);
    }

    // Whether car `i` on its drive stands at a node with no lane and no attach point to plan
    // from: a road edit dropped it off the junction connector it was crossing
    // (`clear_route_plan_after_road_edit`), or the next road of its path went (`TRAFFIC-31`). O(1).
    fn stands_at_a_node_on_its_drive(&self, i: usize, trip: ParkingTrip) -> bool {
        let a = &self.agents;
        trip.phase == ParkingTripPhase::Drive
            && a.transit[i] == TRANSIT_NETWORK
            && a.current_lane_id[i] == usize::MAX
            && a.access_flags[i] & ACCESS_LANE_ATTACH_PENDING == 0
            && a.current_node[i] != u32::MAX
    }

    // Whether car `i` on its drive is in a junction with no road lane of its own to plan from: at
    // its node, or on a connector (`TRAFFIC-57`). O(1).
    fn is_in_a_junction_on_its_drive(
        &self,
        i: usize,
        trip: ParkingTrip,
        network: &TransitNetwork,
    ) -> bool {
        self.stands_at_a_node_on_its_drive(i, trip)
            || (trip.phase == ParkingTripPhase::Drive
                && is_connector(self.agents.current_lane_id[i], network))
    }

    // Where car `i` on its drive plans from, as the replan gate chooses it (`replan_start`): the
    // node it stands at, else the end of its road lane, of the lane it is held for, or of the road
    // its junction connector leads onto (`car_route_start`). `None` with no lane and no node. O(1).
    fn drive_start(
        &self,
        i: usize,
        trip: ParkingTrip,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Option<(u32, usize)> {
        let a = &self.agents;
        let here = (a.current_node[i], a.current_edge[i]);
        if self.stands_at_a_node_on_its_drive(i, trip) {
            return Some(here);
        }
        let lane = if a.access_flags[i] & ACCESS_LANE_ATTACH_PENDING != 0 {
            a.planned_attach_lane_id[i] as usize
        } else {
            a.current_lane_id[i]
        };
        car_route_start(lane, network, graph)
            .or_else(|| (is_connector(lane, network) && here.0 != u32::MAX).then_some(here))
    }

    // Car `i`'s leg cannot be planned now: it asks again in 30 game minutes. On its drive in a
    // junction it does not stand there meanwhile (`TRAFFIC-57`): it drives to the end of the road
    // ahead, as a cut-off car does (`wait_at_lane_end`), under the same mark, a backoff step, which
    // keeps the replan gates off it (`waits_out_cut_off`) and which a load keeps. O(1) on a
    // connector, O(roads at the node × lanes) at a node.
    fn retry_clear_of_junction(&mut self, i: usize, network: &TransitNetwork, graph: &RegionGraph) {
        if self.is_in_a_junction_on_its_drive(i, self.agents.parking_trip[i], network) {
            self.wait_at_lane_end(i, network, graph);
            let step = &mut self.agents.network_replan_failures[i];
            *step = (*step).max(1);
        }
        self.queue_parking_retry(i, 30);
    }

    // Plans car `i`'s drive from `start` (a node and the road it came in by) to its bay, as the
    // movement pass's replan gate plans a car there (`replan_start`), and installs the route as
    // that gate does. From the node a car stands at (`TRAFFIC-31`) the movement pass then enters
    // the route's first road lane; from a road lane's end node the car drives on along its lane,
    // or over its connector and along that lane (`TRAFFIC-57`).
    // The car keeps its place and stands, speed 0, until it moves. O(Q), one route query; the
    // planner's rejection, with nothing changed, when no route reaches the bay.
    #[allow(clippy::too_many_arguments)]
    fn plan_drive_from(
        &mut self,
        i: usize,
        start: (u32, usize),
        target: usize,
        destination: BuildingEntrance,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Result<(), ReplanFailure> {
        let replan = plan_network_replan(
            start.0,
            start.1,
            None,
            target,
            MODE_CAR,
            0,
            allocator,
            network,
            graph,
            &self.pathfind_count,
            Some((i, "parking-recovery")),
            None,
            Some(destination),
        )?;
        self.install_drive(i, replan);
        Ok(())
    }

    // The replan gate's install (`apply_network_replan`) for a car in the parking commit; a car
    // held for its attach slot keeps waiting there under the new route. O(1).
    pub(super) fn install_drive(&mut self, i: usize, replan: BuiltNetworkReplan) {
        let a = &mut self.agents;
        a.parking_trip[i].route_replaced(replan.current_path.len());
        a.current_path[i] = replan.current_path;
        a.walk_lanes[i].clear();
        a.current_path_index[i] = usize::from(a.current_path[i].len() >= 2);
        a.planned_detach_node[i] = replan.planned_detach_node;
        a.planned_detach_lane_id[i] = replan.planned_detach_lane_id as u32;
        a.planned_detach_lane_d[i] = replan.planned_detach_lane_d;
        a.access_flags[i] = replan.access_flags | (a.access_flags[i] & ACCESS_LANE_ATTACH_PENDING);
        a.network_replan_failures[i] = 0;
        a.speed[i] = 0.0;
    }

    // Car `i` on its drive found no route to its bay from where it stands on road lane `lane`:
    // it plans again from the lane's end node, as the replan gate plans a car on a lane, and with
    // no route from there either the cut-off rule decides (`drive_cut_off`), or a drop-off waits
    // for its retry. Returns whether the car has a route. O(Q) plus the cut-off's queries.
    #[allow(clippy::too_many_arguments)]
    fn drive_on_from_lane_end(
        &mut self,
        i: usize,
        lane: usize,
        target: usize,
        destination: BuildingEntrance,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> bool {
        let Some(start) = car_route_start(lane, network, graph) else {
            self.queue_parking_retry(i, 30);
            return false;
        };
        match self.plan_drive_from(i, start, target, destination, allocator, network, graph) {
            Ok(()) => true,
            // A drop-off has no bay nearby and no home to turn to (`PARK-34`).
            Err(_) if self.agents.parking_trip[i].drop_off => {
                self.queue_parking_retry(i, 30);
                false
            }
            Err(failure) => self.drive_cut_off(
                i,
                target,
                start,
                FailureCause::NoRoute(failure),
                parking,
                allocator,
                network,
                graph,
            ),
        }
    }

    // `TRAFFIC-34`, the user's decision of 2026-11-10: car `i` on its drive finds no road route
    // from `start` to its booked bay, or that bay is gone and none by where it goes is free
    // (`cause`; `PARK-59`). It releases the booking and
    // (a) drives to the nearest free bay of where it was going that it can reach by road, parks
    //     there and the driver walks on;
    // (b) with none, gives the trip up and drives home, to the nearest free bay of home it can
    //     reach;
    // (c) with home cut off too, books the first free bay of its trip's end again (home, or with
    //     no home where it was going), drives to the end of a road lane (`wait_at_lane_end`) and
    //     stands there for its retry on the stranded walkers' backoff (5 s, 30 s, then every
    //     2 min; the step in `network_replan_failures`), which recovery runs as any other: from
    //     the lane's end, by these same rules;
    // (d) with no free bay at home there is none to wait for: it drives home all the same, to the
    //     kerb by the door, where the driver gets out and only then the car goes off the map
    //     (`bound_for_kerb`, `TRAFFIC-64`). With home cut off by road it waits as in (c), with
    //     no bay booked;
    // (e) with no home, and no free bay where it was going, the car leaves the road and the driver
    //     goes on foot (`leave_the_road`, `PARK-59`); with no walkway in reach it drives on to the
    //     kerb by that door instead, as in (d).
    // It never stands in a junction. A failure records once, with what it did:
    // a retry on the backoff records nothing. Returns whether the car has a route. Cost: the
    // searches' route queries, at most one per distinct exit lane of the two catchments (an exit
    // lane the router cannot reach from `start` is not asked again), no city scan.
    #[allow(clippy::too_many_arguments)]
    fn drive_cut_off(
        &mut self,
        i: usize,
        target: usize,
        start: (u32, usize),
        cause: FailureCause,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> bool {
        let step = self.agents.network_replan_failures[i];
        if step == 0 {
            // Taken where the car stands and where it was going, before the trip changes; the
            // outcome below completes it.
            self.record_parking_outcome(i, Some(cause), FailureOutcome::ParkingRecovery);
        }
        let trip = self.agents.parking_trip[i];
        let booked = trip.destination;
        parking.cancel_reservation(trip.vehicle);
        // The booked bay itself failed from this very start.
        if let Some(bay) = self.drive_to_nearest_bay(
            i,
            trip.target,
            target,
            start,
            booked,
            parking,
            allocator,
            network,
            graph,
        ) {
            let at = parking.place_curb(bay).unwrap_or_default();
            self.record_parking_outcome(i, None, FailureOutcome::ParksNearby { at });
            return true;
        }
        let home = self.agents.home_building[i];
        if home < allocator.buildings.len() && home != target {
            let handle = allocator.building_handles.handle(home).to_bits();
            if trip.delivery_only && parking.first_free_candidate(handle).is_none() {
                self.leave_the_road(i, parking, network, graph);
                return false;
            }
            self.turn_trip_home(i, home, handle);
            if self
                .drive_to_nearest_bay(
                    i,
                    handle,
                    home,
                    start,
                    Handle::NONE,
                    parking,
                    allocator,
                    network,
                    graph,
                )
                .is_some()
            {
                self.record_parking_outcome(i, None, FailureOutcome::DrivesHome { building: home });
                return true;
            }
        }
        let mut trip = self.agents.parking_trip[i];
        if let Some(bay) = parking.first_free_candidate(trip.target) {
            if parking.reserve(trip.vehicle, bay.place) {
                trip.destination = bay.place;
            }
        } else {
            let homeless = home >= allocator.buildings.len();
            // A car that carries no driver goes off the map from anywhere.
            if trip.delivery_only || (homeless && self.walkway_in_reach(i, network, graph)) {
                self.leave_the_road(i, parking, network, graph);
                return false;
            }
            trip.destination = Handle::NONE;
        }
        self.agents.parking_trip[i] = trip;
        release_superseded_links(parking, trip);
        if trip.destination.is_none() {
            let building = self.agents.target_building[i];
            let kerb = parking.trip_entrance(trip, false, allocator, network, graph);
            if let Some(kerb) = kerb
                && self.plan_drive_from(i, start, building, kerb, allocator, network, graph).is_ok()
            {
                let outcome = if building == home {
                    FailureOutcome::DrivesHome { building }
                } else {
                    FailureOutcome::LeavesCar { building }
                };
                self.record_parking_outcome(i, None, outcome);
                return true;
            }
        }
        let lane = self.wait_at_lane_end(i, network, graph);
        let after_s = retry_after_s(step);
        self.agents.network_replan_failures[i] = step.saturating_add(1);
        self.record_parking_outcome(i, None, FailureOutcome::WaitsAtLaneEnd { lane, after_s });
        self.queue_parking_retry(i, after_s as u16);
        false
    }

    // `TRAFFIC-34`, the user's rule of 2026-11-10: driver `i` has pulled into its bay (`bay`, its
    // entrance) and finds no walk from there to `target`. It takes the car again and drives home,
    // to the first free bay of home, as a trip home books one, or with none free to the kerb by the
    // door (`TRAFFIC-64`). With home cut off by road too, or home being where it could not walk to,
    // or no home, the car stays in its bay, off the road, and the pull-in's next leg is planned
    // again on the stranded walkers' backoff (5 s, 30 s,
    // then every 2 min): the walk on if it is back, else the drive home. This replaces the walker
    // rule's walk home or stranding for a driver who came by car. A failure records once: a retry
    // on the backoff records nothing. O(k + Q), one car leg quote.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn walk_cut_off(
        &mut self,
        i: usize,
        target: usize,
        bay: &BuildingEntrance,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        let step = self.agents.network_replan_failures[i];
        // Recorded with each outcome below; a retry for the route's buffer records nothing yet.
        let cause = (step == 0).then_some(FailureCause::NoWalkFromBay);
        let mut trip = self.agents.parking_trip[i];
        let home = self.agents.home_building[i];
        let handle = (home < allocator.buildings.len() && home != target)
            .then(|| allocator.building_handles.handle(home).to_bits());
        let drive = handle
            .and_then(|handle| {
                let (place, destination) = match parking.first_free_candidate(handle) {
                    Some(bay) => (
                        bay.place,
                        parking.place_entrance(bay.place, allocator, network, graph)?,
                    ),
                    None if parking.catchment(handle).iter().any(|bay| bay.place == trip.destination) => {
                        return None;
                    }
                    None => (
                        Handle::NONE,
                        kerb_stop_entrance(
                            allocator.entrances.get(home)?,
                            graph,
                            DROP_OFF_KERB_INSET_M,
                        )?,
                    ),
                };
                let maneuvers = [
                    parking.maneuver_seconds(trip.destination),
                    parking.maneuver_seconds(place),
                ];
                let quote = quote_parking_leg(
                    MODE_CAR,
                    bay,
                    &destination,
                    maneuvers,
                    network,
                    graph,
                    &self.pathfind_count,
                    None,
                )?;
                Some((place, quote))
            });
        let (Some(handle), Some((home_bay, quote))) = (handle, drive) else {
            let after_s = retry_after_s(step);
            self.agents.network_replan_failures[i] = step.saturating_add(1);
            self.record_parking_outcome(i, cause, FailureOutcome::StaysParked { after_s });
            self.queue_parking_retry(i, after_s as u16);
            return;
        };
        let Some(plan) =
            self.materialize_parking_leg(i, &quote, home, ACTIVITY_HOME, None, network, graph)
        else {
            return;
        };
        // The car parks in its bay, from which the pull-out leaves for home.
        if !parking.occupy(trip.vehicle, trip.destination)
            || (!home_bay.is_none() && !parking.reserve(trip.vehicle, home_bay))
        {
            self.agents.current_path[i] = plan.current_path;
            self.queue_parking_retry(i, 30);
            return;
        }
        parking.set_moving(trip.vehicle, true);
        trip.source = trip.destination;
        trip.destination = home_bay;
        trip.phase = ParkingTripPhase::PullOut;
        trip.ready = false;
        trip.replan_needed = false;
        self.agents.parking_trip[i] = trip;
        release_superseded_links(parking, trip);
        // Recorded with where it was going, before the trip turns home.
        self.record_parking_outcome(i, cause, FailureOutcome::DrivesHome { building: home });
        self.turn_trip_home(i, home, handle);
        self.apply_parking_leg(i, plan, bay);
    }

    // The trip turns home, as a trip taken on the way does (`parking_trip_target`). O(1).
    fn turn_trip_home(&mut self, i: usize, home: usize, handle: u64) {
        let now = self.sim_time;
        let a = &mut self.agents;
        a.parking_trip[i].target = handle;
        a.target_building[i] = home;
        a.planned_target_building[i] = usize::MAX;
        a.journey_start_time[i] = now;
        a.activity[i] = ACTIVITY_HOME;
        a.planned_activity[i] = ACTIVITY_HOME;
    }

    // The first free bay of `building`'s catchment, in its own order, that car `i` reaches by road
    // from `start`, booked and its route installed; `skip` is not tried. A bay whose exit lanes
    // the router has already found unreachable from `start` (`cch_no_path`) is not asked again:
    // that answer depends only on the start and the exit lane, so the skip is exact. O(k + R × Q)
    // for k catchment entries and R distinct exit lanes tried; no allocation beyond the found
    // route.
    #[allow(clippy::too_many_arguments)]
    fn drive_to_nearest_bay(
        &mut self,
        i: usize,
        handle: u64,
        building: usize,
        start: (u32, usize),
        skip: Handle<Place>,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Option<Handle<Place>> {
        let mut unreachable = [usize::MAX; 16];
        let mut known = 0;
        let mut found = None;
        for candidate in parking.free_candidates(handle) {
            if candidate.place == skip {
                continue;
            }
            let Some(entrance) = parking.place_entrance(candidate.place, allocator, network, graph)
            else {
                continue;
            };
            if [entrance.car_lane_fwd, entrance.car_lane_bkw]
                .iter()
                .all(|lane| *lane == usize::MAX || unreachable[..known].contains(lane))
            {
                continue;
            }
            match plan_network_replan(
                start.0,
                start.1,
                None,
                building,
                MODE_CAR,
                0,
                allocator,
                network,
                graph,
                &self.pathfind_count,
                Some((i, "parking-cut-off")),
                None,
                Some(entrance),
            ) {
                Ok(replan) => {
                    found = Some((candidate.place, replan));
                    break;
                }
                Err(failure) => {
                    for rejected in failure.candidates.iter().flatten() {
                        let lane = rejected.planned_detach_lane_id;
                        if rejected.reason == "cch_no_path"
                            && known < unreachable.len()
                            && !unreachable[..known].contains(&lane)
                        {
                            unreachable[known] = lane;
                            known += 1;
                        }
                    }
                }
            }
        }
        let (bay, replan) = found?;
        let mut trip = self.agents.parking_trip[i];
        if !parking.reserve(trip.vehicle, bay) {
            return None;
        }
        trip.destination = bay;
        self.agents.parking_trip[i] = trip;
        release_superseded_links(parking, trip);
        self.install_drive(i, replan);
        Some(bay)
    }

    // (c) of `drive_cut_off`: car `i` drops its route and drives to the end of a road lane, where
    // it stands for its retry: the lane it is on or held for, the one its junction connector leads
    // onto (`TRAFFIC-57`), or, at a node, the road lane out of it whose start is nearest the car
    // (ties by lane id), which it enters as a held car enters
    // its attach lane (`hold_for_lane_attach`), so it leaves the junction without being moved.
    // The lane's end freezes it (`car_trip_taken`); one already there, or at a node with no road
    // out, is frozen now. Returns the lane, `usize::MAX` for none. O(roads at the node × lanes).
    fn wait_at_lane_end(
        &mut self,
        i: usize,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> usize {
        let a = &mut self.agents;
        a.current_path[i].clear();
        a.walk_lanes[i].clear();
        a.current_path_index[i] = 0;
        a.planned_detach_node[i] = u32::MAX;
        a.planned_detach_lane_id[i] = u32::MAX;
        a.planned_detach_lane_d[i] = 0.0;
        a.access_flags[i] &= ACCESS_LANE_ATTACH_PENDING;
        a.speed[i] = 0.0;
        let current = a.current_lane_id[i];
        let (lane, there) = if is_connector(current, network) {
            (road_lane_ahead(current, network).unwrap_or(usize::MAX), false)
        } else if let Some(value) = network.lane_system.lanes.get(current) {
            (current, a.lane_distance[i] >= value.length)
        } else if a.access_flags[i] & ACCESS_LANE_ATTACH_PENDING != 0 {
            (a.planned_attach_lane_id[i] as usize, false)
        } else {
            let node = a.current_node[i];
            match nearest_lane_out(node, (a.pos_x[i], a.pos_y[i]), network, graph) {
                Some(out) => {
                    let edge = network.lane_system.lanes[out].edge_id;
                    graph.count_traffic(edge, traffic_weight(a.vehicle_type[i]));
                    a.hold_for_lane_attach(i, &network.lane_system, out, 0.0, node);
                    (out, false)
                }
                None => (usize::MAX, true),
            }
        };
        let trip = &mut a.parking_trip[i];
        trip.ready = there;
        trip.replan_needed = there;
        lane
    }
}

// The vehicle road lane out of `node` whose start is nearest `pos`, ties by lane id. O(roads at
// the node × lanes per road), allocation-free.
fn nearest_lane_out(
    node: u32,
    pos: (f32, f32),
    network: &TransitNetwork,
    graph: &RegionGraph,
) -> Option<usize> {
    if node as usize >= graph.node_adjacency_count() {
        return None;
    }
    let lanes = &network.lane_system.lanes;
    let mut best: Option<(f32, usize)> = None;
    for &edge in graph.node_adjacency(node) {
        if graph.get_edge(edge).is_none_or(|value| value.deleted) {
            continue;
        }
        for &lane in network
            .lane_system
            .edge_lanes
            .get(&edge)
            .into_iter()
            .flatten()
        {
            let value = &lanes[lane];
            let Some(first) = value.geometry.first() else {
                continue;
            };
            if value.lane_type != LaneType::Vehicle
                || lane_origin_node(lane, network, graph) != Some(node)
            {
                continue;
            }
            let d2 = (first.x - pos.0).powi(2) + (first.z - pos.1).powi(2);
            if best.is_none_or(|(best_d2, best_lane)| {
                d2.total_cmp(&best_d2).then(lane.cmp(&best_lane)).is_lt()
            }) {
                best = Some((d2, lane));
            }
        }
    }
    best.map(|(_, lane)| lane)
}
