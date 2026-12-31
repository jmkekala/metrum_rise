// SPDX-License-Identifier: GPL-3.0-or-later

//! A car whose bay goes stays with its driver (`TRAFFIC-66`).
//!
//! An edit takes a parked car's bay, puts the car's driver out of a building, or both, in several
//! steps: the evacuation, the site's bays, the kerbs. So neither step decides. The car waits on
//! `ParkingSystem::displaced` and the driver on `AgentSystem::put_out` until the edit is over and
//! its routing installed, and both are settled here before anything of the simulation runs.

use super::*;
use crate::simulation::economy::agents::remap::nearest_lane;
use crate::simulation::economy::agents::tick::planning::quote_parking_leg_from_lane;
use crate::simulation::economy::agents::tick::{DROP_OFF_KERB_INSET_M, kerb_stop_entrance};
use crate::simulation::economy::agents::{ACTIVITY_HOME, TRANSIT_INTERSECTION, TRANSIT_NETWORK};
use crate::simulation::network::lanes::LaneType;
use crate::simulation::parking::{Place, Vehicle};
use godot::prelude::Vector2;

// How far from its lost bay, in a straight line, a car is set down for the driver who has it out.
const NEAR_LOST_BAY_M: f32 = 300.0;

// Where a trip home by car ends: a free bay of home's, or no bay and the kerb stop at the door
// (`TRAFFIC-64`).
struct HomeEnd {
    door: u64,
    bay: Handle<Place>,
    entrance: BuildingEntrance,
}

impl AgentSystem {
    /// Settles the parked cars whose bay the edits since the last call took while someone had them
    /// out, and the drivers those edits put out of a building (`TRAFFIC-66`).
    ///
    /// A car whose borrower is out with it is set down in the free bay nearest the lost one within
    /// 300 m that the driver can walk to and drive home from; with none, or with a borrower who has
    /// left it behind, it goes home like any other. A driver put out walks to the car and drives
    /// home, or, with no such bay, sets out in it at once from the street. Called with current
    /// routing, before a tick or a save. O(1) with nothing to settle, else per car O(bays of the
    /// nine chunks round the bay + 8 × Q), Q the routes to and from one bay.
    pub fn settle_displaced_cars(
        &mut self,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        if !self.displaced_cars_wait(parking) {
            return;
        }
        let mut agents = std::mem::take(&mut self.put_out);
        let mut put_out: Vec<usize> = (agents.drain(..))
            .filter_map(|agent| self.resolve_agent(agent))
            .filter(|&i| self.put_out_without_its_car(i, parking, allocator))
            .collect();
        self.put_out = agents;
        put_out.sort_unstable();
        put_out.dedup();
        let mut displaced = std::mem::take(&mut parking.displaced);
        for (car, at) in displaced.drain(..) {
            if !parking.has_no_bay(car) {
                continue;
            }
            let driver = parking.borrowed_by(car).and_then(|agent| self.resolve_agent(agent));
            let left = driver.is_some_and(|i| put_out.binary_search(&i).is_ok());
            let near = driver
                .filter(|&i| left || self.out_with_its_car(i))
                .and_then(|i| self.bay_near(i, at, parking, allocator, network, graph));
            if let Some(bay) = near {
                parking.tow_stored_car(car, bay);
            } else if !left {
                parking.send_home(car);
            }
        }
        parking.displaced = displaced;
        for i in put_out {
            self.send_home_by_car(i, parking, allocator, network, graph);
        }
    }

    /// Whether an edit's cars and drivers still wait for [`Self::settle_displaced_cars`]. O(1).
    pub fn displaced_cars_wait(&self, parking: &ParkingSystem) -> bool {
        !parking.displaced.is_empty() || !self.put_out.is_empty()
    }

    /// Puts to rest the car of agent `i`, whose row an undo gave back from before it drove off: a
    /// row that names no drive leaves no car on the road, nor one booked for it. O(1).
    pub fn recall_restored_car(&self, i: usize, parking: &mut ParkingSystem) {
        use ParkingTripPhase::*;
        let trip = self.agents.parking_trip[i];
        if parking.borrowed_by(trip.vehicle) == Some(self.handles.handle(i))
            && (trip.phase == None
                || (matches!(trip.phase, WalkToCar | WalkToDoor)
                    && parking.is_moving(trip.vehicle)))
        {
            parking.recall(trip.vehicle, [self.agents.pos_x[i], self.agents.pos_y[i]]);
        }
    }

    // Whether agent `i`, which a removed building put out or turned for home, is on foot with its
    // household's car parked, or displaced, in its name. One an undo put back inside is not. O(1).
    fn put_out_without_its_car(
        &self,
        i: usize,
        parking: &ParkingSystem,
        allocator: &BuildingAllocator,
    ) -> bool {
        let a = &self.agents;
        let trip = a.parking_trip[i];
        a.home_building[i] < allocator.buildings.len()
            && a.target_building[i] == a.home_building[i]
            && a.transit[i] != TRANSIT_IN_BUILDING
            && matches!(
                trip.phase,
                ParkingTripPhase::None | ParkingTripPhase::WalkToCar | ParkingTripPhase::WalkToDoor
            )
            && parking.borrowed_by(trip.vehicle) == Some(self.handles.handle(i))
            && !parking.is_moving(trip.vehicle)
    }

    // Whether agent `i`, who borrowed its household's car and parked it, is still out with it: in
    // a building that is not its home, on foot to the car, or on foot to anywhere but home. O(1).
    fn out_with_its_car(&self, i: usize) -> bool {
        let a = &self.agents;
        let home = a.home_building[i];
        if a.transit[i] == TRANSIT_IN_BUILDING {
            return a.current_building[i] != usize::MAX && a.current_building[i] != home;
        }
        a.parking_trip[i].phase == ParkingTripPhase::WalkToCar || a.target_building[i] != home
    }

    // Where agent `i` ends a drive home. O(k).
    fn home_end(
        &self,
        i: usize,
        parking: &ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Option<HomeEnd> {
        let home = self.agents.home_building[i];
        let door = allocator.entrances.get(home)?;
        let handle = allocator.building_handles.handle(home).to_bits();
        let (bay, entrance) = match parking.first_free_candidate(handle) {
            Some(bay) => {
                (bay.place, parking.place_entrance(bay.place, allocator, network, graph)?)
            }
            None => (Handle::NONE, kerb_stop_entrance(door, graph, DROP_OFF_KERB_INSET_M)?),
        };
        Some(HomeEnd { door: handle, bay, entrance })
    }

    // Whether agent `i` can walk from where it is, the door of the building it is in, its lane or
    // the nearest sidewalk, to bay `bay`. O(Q).
    fn walks_to_bay(
        &self,
        i: usize,
        bay: &BuildingEntrance,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> bool {
        let a = &self.agents;
        let count = &self.pathfind_count;
        if a.transit[i] == TRANSIT_IN_BUILDING {
            return allocator.entrances.get(a.current_building[i]).is_some_and(|door| {
                quote_parking_leg(MODE_WALK, door, bay, [0.0; 2], network, graph, count, None)
                    .is_some()
            });
        }
        let start = if self.on_a_road_lane(i, network) {
            Some((a.current_lane_id[i], a.lane_distance[i]))
        } else {
            let at = Vector2::new(a.pos_x[i], a.pos_y[i]);
            nearest_lane(at, LaneType::Foot, &network.lane_system, graph)
                .map(|sidewalk| (sidewalk.lane_id, sidewalk.lane_d))
        };
        start.is_some_and(|(lane, d)| {
            quote_parking_leg_from_lane(MODE_WALK, lane, d, bay, 0.0, network, graph, count)
                .is_some()
        })
    }

    fn on_a_road_lane(&self, i: usize, network: &TransitNetwork) -> bool {
        (network.lane_system.lanes.get(self.agents.current_lane_id[i]))
            .is_some_and(|lane| lane.edge_id != usize::MAX)
    }

    // Whether bay `bay` serves driver `i`: it can walk there and, with a home, drive home from
    // there. O(Q).
    #[allow(clippy::too_many_arguments)]
    fn bay_serves(
        &self,
        i: usize,
        bay: Handle<Place>,
        home: Option<&HomeEnd>,
        parking: &ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> bool {
        parking.place_entrance(bay, allocator, network, graph).is_some_and(|entrance| {
            self.walks_to_bay(i, &entrance, allocator, network, graph)
                && home.is_none_or(|home| {
                    let maneuvers =
                        [parking.maneuver_seconds(bay), parking.maneuver_seconds(home.bay)];
                    let count = &self.pathfind_count;
                    quote_parking_leg(
                        MODE_CAR, &entrance, &home.entrance, maneuvers, network, graph, count, None,
                    )
                    .is_some()
                })
        })
    }

    // The free bay nearest `at` that serves driver `i`, of those a trip to the building it is in
    // or bound for may take (`PARK-56`). O(bays of nine chunks + 8 × Q).
    fn bay_near(
        &self,
        i: usize,
        at: [f32; 2],
        parking: &ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Option<Handle<Place>> {
        let a = &self.agents;
        let host = if a.transit[i] == TRANSIT_IN_BUILDING {
            a.current_building[i]
        } else {
            a.target_building[i]
        };
        let host = allocator.building_handles.handle(host).to_bits();
        let home = self.home_end(i, parking, allocator, network, graph);
        let (bays, count) = parking.nearest_free_places(at, Some(host), allocator);
        bays[..count].iter().copied().find(|&bay| {
            parking.place_within(bay, at, NEAR_LOST_BAY_M)
                && self.bay_serves(i, bay, home.as_ref(), parking, allocator, network, graph)
        })
    }

    // Driver `i`, put out of a building, goes home by its car: the ordinary trip from the bay it
    // stands in, or from the street when no bay serves. One whose car stands by its home, or for
    // whom no road leads home, walks on as evacuated. O(k + Q).
    fn send_home_by_car(
        &mut self,
        i: usize,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        let car = self.agents.parking_trip[i].vehicle;
        let bay = parking.vehicle_place(car);
        if let Some(home) = self.home_end(i, parking, allocator, network, graph) {
            if let Some(bay) = bay
                && self.bay_serves(i, bay, Some(&home), parking, allocator, network, graph)
            {
                if parking.catchment(home.door).iter().all(|entry| entry.place != bay) {
                    self.walk_to_car_for_home(i, car, bay, &home, parking, network);
                }
                return;
            }
            if self.set_out_from_the_street(i, car, &home, parking, network, graph) {
                return;
            }
        }
        if bay.is_none() {
            parking.send_home(car);
        }
    }

    // Driver `i`'s ordinary trip home begins: a walk to the car, planned by the leg's recovery
    // from the lane it is on, or by the walkers' replan gate once it is on one. O(1).
    fn walk_to_car_for_home(
        &mut self,
        i: usize,
        car: Handle<Vehicle>,
        bay: Handle<Place>,
        home: &HomeEnd,
        parking: &mut ParkingSystem,
        network: &TransitNetwork,
    ) {
        parking.cancel_reservation(car);
        parking.clear_retired_places(car);
        parking.reserve(car, home.bay);
        self.clear_plan_in_place(i);
        if !matches!(self.agents.transit[i], TRANSIT_NETWORK | TRANSIT_INTERSECTION) {
            // Between a bay and a door: across the ground to the nearest sidewalk first.
            self.leave_lane_buckets(i);
            let a = &mut self.agents;
            a.transit[i] = TRANSIT_NETWORK;
            a.current_building[i] = usize::MAX;
            a.current_lane_id[i] = usize::MAX;
            a.current_node[i] = u32::MAX;
        }
        let on_a_lane = self.on_a_road_lane(i, network);
        self.start_trip_home(i, home, ParkingTrip {
            vehicle: car,
            source: bay,
            phase: ParkingTripPhase::WalkToCar,
            ready: on_a_lane,
            replan_needed: on_a_lane,
            ..Default::default()
        });
    }

    // Driver `i` sets out in its car from the road beside it: held off the lane for a clear slot,
    // as any car outside the tick, its route planned by the drive's recovery. False, with nothing
    // changed, when no road there leads home. O(log roads + Q).
    fn set_out_from_the_street(
        &mut self,
        i: usize,
        car: Handle<Vehicle>,
        home: &HomeEnd,
        parking: &mut ParkingSystem,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> bool {
        let at = Vector2::new(self.agents.pos_x[i], self.agents.pos_y[i]);
        let lanes = &network.lane_system;
        let Some(road) = nearest_lane(at, LaneType::Vehicle, lanes, graph).filter(|road| {
            quote_parking_leg_from_lane(
                MODE_CAR,
                road.lane_id,
                road.lane_d,
                &home.entrance,
                parking.maneuver_seconds(home.bay),
                network,
                graph,
                &self.pathfind_count,
            )
            .is_some()
        }) else {
            return false;
        };
        parking.board(car);
        parking.reserve(car, home.bay);
        self.leave_lane_buckets(i);
        self.clear_plan_in_place(i);
        let a = &mut self.agents;
        a.access_flags[i] = 0;
        a.cycling[i] = false;
        a.transit_mode[i] = MODE_CAR;
        a.current_building[i] = usize::MAX;
        (a.pos_x[i], a.pos_y[i]) = (road.pos.x, road.pos.y);
        a.hold_for_lane_attach(i, lanes, road.lane_id, road.lane_d, road.origin_node);
        self.start_trip_home(i, home, ParkingTrip {
            vehicle: car,
            phase: ParkingTripPhase::Drive,
            ready: true,
            replan_needed: true,
            ..Default::default()
        });
        self.invalidate_lane_bucket_snapshot();
        true
    }

    // Driver `i`'s itinerary is `trip`, to `home`. O(1).
    fn start_trip_home(&mut self, i: usize, home: &HomeEnd, trip: ParkingTrip) {
        let now = self.sim_time;
        let a = &mut self.agents;
        a.parking_trip[i] = ParkingTrip {
            destination: home.bay,
            target: home.door,
            ..trip
        };
        a.activity[i] = ACTIVITY_HOME;
        a.planned_target_building[i] = usize::MAX;
        a.planned_activity[i] = 0;
        a.journey_start_time[i] = now;
        a.next_replan_time[i] = 0.0;
        a.network_replan_failures[i] = 0;
    }
}
