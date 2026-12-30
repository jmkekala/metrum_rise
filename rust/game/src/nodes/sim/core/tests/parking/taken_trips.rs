// SPDX-License-Identifier: GPL-3.0-or-later

//! A driver whose trip is taken from it on the way (`TRAFFIC-29`): each case starts from the real
//! event, a job ending or a building going, with the car on the road.

use super::*;
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::agents::{
    ACCESS_PLAN_VALID, ACTIVITY_WORK, MODE_CAR, MODE_WALK, TRANSIT_ACCESS_EGRESS,
    TRANSIT_ACCESS_INGRESS, TRANSIT_IN_BUILDING, TRANSIT_INTERSECTION, TRANSIT_NETWORK,
};
use crate::simulation::parking::{ParkingTripPhase, Vehicle};

// A home and a workplace at the two ends of a road, each a lot of its own, and a commuter with its
// car. The road continues past both, so a car that overshoots has somewhere to go on to.
struct Commute {
    c: SimCore,
    agent: usize,
    home: usize,
    work: usize,
}

// The buildings of `with_lots_near_work`'s two extra lots, placed after the home and the workplace.
const CAR_LOT: usize = 2;
const NEW_HOME: usize = 3;

// A road's two ends on the ground, (x, z).
type Road = ((f32, f32), (f32, f32));

impl Commute {
    fn new() -> Self {
        Self::on_roads(&[((-600.0, 0.0), (600.0, 0.0))])
    }

    // The commute on `roads`, committed in order; the lots stand at x = -450 and 450, south of
    // the road along z = 0.
    fn on_roads(roads: &[Road]) -> Self {
        Self::with_lots_near_work(roads, &[])
    }

    // `on_roads` with a public lot of its own `x` metres short of the workplace for each `x` in
    // `near_work`, on the way from home.
    fn with_lots_near_work(roads: &[Road], near_work: &[f32]) -> Self {
        Self::beside_kerbs(roads, near_work, crate::simulation::network::graph::RoadParking::NONE)
    }

    // `with_lots_near_work` on roads with parking lanes `parking`.
    fn beside_kerbs(
        roads: &[Road],
        near_work: &[f32],
        parking: crate::simulation::network::graph::RoadParking,
    ) -> Self {
        let mut c = SimCore::new(
            WorldConfig::new(2048.0, 1024.0, 16.0, 10.0)
                .with_terrain_resolution(2.0),
        );
        c.treasury.balance = 1_000_000.0;
        for &(a, b) in roads {
            commit_with(&mut c, a, b, parking);
        }
        let id = register_lot(&mut c);
        let mut manifest = c.allocator.registry.get(&id).unwrap().manifest.clone();
        manifest.building.as_mut().unwrap().household_capacity = Some(64);
        c.allocator
            .registry
            .register("parking", manifest, String::new());
        c.place_service_building_internal(&id, -450.0, -30.0)
            .unwrap();
        c.place_service_building_internal(&id, 450.0, -30.0)
            .unwrap();
        c.publish_pending_building_site_changes();
        let (home, work) = if c.allocator.entrances[0].side == -1 {
            (0, 1)
        } else {
            (1, 0)
        };
        let side = c.allocator.buildings[work].center_x.signum();
        for &x in near_work {
            c.place_service_building_internal(&id, side * (450.0 - x), -30.0)
                .unwrap();
        }
        c.publish_pending_building_site_changes();
        let agent = c.debug_add_parking_commuter(home, work).unwrap();
        c.agents.assign_work_building(agent, work, 0);
        c.agents.release_departure(agent);
        c.agents.agents.planned_activity[agent] = ACTIVITY_WORK;
        Self {
            c,
            agent,
            home,
            work,
        }
    }

    fn tick(&mut self) {
        let c = &mut self.c;
        crate::thread_pools::install(|| {
            c.agents.tick_with_parking(
                &c.allocator,
                &mut c.transit_network,
                &mut c.region_graph,
                0.1,
                &c.time,
                &mut c.parking,
            )
        });
        c.schedule_parking_retries();
        // A retry waits for its slot; ticks alone do not move the wheel.
        if c.agents.parking_trip[self.agent].retry_pending {
            c.run_slots_through_for_test(c.time.absolute_slot() + 1);
        }
    }

    // Ticks until `done`, at most 40 sim minutes.
    fn tick_until(&mut self, what: &str, done: impl Fn(&SimCore, usize) -> bool) {
        for _ in 0..24_000 {
            if done(&self.c, self.agent) {
                return;
            }
            self.tick();
        }
        let a = &self.c.agents;
        let i = self.agent;
        panic!(
            "never {what}: trip {:?} transit {} mode {} lane {} d {} target {} building {}",
            a.parking_trip[i],
            a.transit[i],
            a.transit_mode[i],
            a.current_lane_id[i],
            a.lane_distance[i],
            a.target_building[i],
            a.current_building[i],
        );
    }

    fn driving(&mut self) {
        self.tick_until("drove", |c, i| {
            c.agents.parking_trip[i].phase == ParkingTripPhase::Drive
                && c.agents.current_lane_id[i] != usize::MAX
        });
    }

    fn on_the_road(&mut self) {
        self.driving();
        assert_eq!(self.c.agents.target_building[self.agent], self.work);
        assert_eq!(self.c.agents.transit_mode[self.agent], MODE_CAR);
    }

    fn inside(&mut self, building: usize) {
        self.tick_until("arrived", |c, i| {
            c.agents.transit[i] == TRANSIT_IN_BUILDING
                && c.agents.parking_trip[i].phase == ParkingTripPhase::None
                && !c.agents.parking_trip[i].ready
        });
        let a = &self.c.agents;
        assert_eq!(a.current_building[self.agent], building);
    }

    fn car(&self) -> Handle<Vehicle> {
        self.c.agents.parking_trip[self.agent].vehicle
    }

    fn building_handle(&self, building: usize) -> u64 {
        self.c.allocator.building_handles.handle(building).to_bits()
    }

    fn end_job(&mut self) {
        self.c.agents.assign_work_building(self.agent, usize::MAX, 0);
    }

    fn turned_for(&mut self, building: usize) {
        self.tick_until("turned", |c, i| {
            c.agents.target_building[i] == building
                && c.agents.access_flags[i] & ACCESS_PLAN_VALID != 0
                && !c.agents.parking_trip[i].ready
        });
        let handle = self.building_handle(building);
        assert_eq!(self.c.agents.parking_trip[self.agent].target, handle);
    }

    // The driver's household loses its home while it is out.
    fn lose_home(&mut self) {
        self.c.agents.evict_household_member_home(self.agent, self.home);
    }

    // Parks the household's car in the first free bay by `building`'s door.
    fn park_car_at(&mut self, building: usize) {
        let handle = self.building_handle(building);
        let place = self.c.parking.first_free_candidate(handle).unwrap().place;
        let car = self.car();
        self.c.parking.release(car);
        assert!(self.c.parking.occupy(car, place));
    }

    // A commuter leaving home on foot for its car, which stands at the lot `CAR_LOT` down
    // the road: on its access path it still names the home it left. The second lot is a home to
    // move to.
    fn walking_out_to_its_car() -> Self {
        let mut t = Self::with_lots_near_work(&[((-600.0, 0.0), (600.0, 0.0))], &[700.0, 300.0]);
        t.park_car_at(CAR_LOT);
        t.tick_until("walked out to its car", |c, i| {
            c.agents.parking_trip[i].phase == ParkingTripPhase::WalkToCar
                && c.agents.transit[i] == TRANSIT_ACCESS_EGRESS
        });
        assert_eq!(t.c.agents.current_building[t.agent], t.home);
        t
    }

    // A driver at work pulling out for home: its access path names the home it drives to.
    fn pulling_out_for_home() -> Self {
        let mut t = Self::with_lots_near_work(&[((-600.0, 0.0), (600.0, 0.0))], &[700.0, 300.0]);
        let (home, work) = (t.home, t.work);
        t.on_the_road();
        t.inside(work);
        assert!(t.c.agents.request_parking_fixture_trip(t.agent, home));
        t.c.agents.release_departure(t.agent);
        t.tick_until("pulled out", |c, i| {
            c.agents.parking_trip[i].phase == ParkingTripPhase::PullOut
                && c.agents.transit[i] == TRANSIT_ACCESS_EGRESS
        });
        assert_eq!(t.c.agents.current_building[t.agent], home);
        t
    }

    // The driver is inside, its trip over: the car stands in a bay with no bay booked, and only
    // the driver's own outing may still hold it.
    fn trip_over_at(&mut self, building: usize) {
        self.inside(building);
        self.tick();
        let (car, agent) = (self.car(), self.agent);
        assert!(self.c.parking.vehicle_place(car).is_some(), "the car stands in a bay");
        assert!(
            self.c.parking.available_to(car, self.c.agents.agent_handle(agent)),
            "with no bay booked"
        );
        assert!(self.c.agents.has_car[agent]);
    }

    // Takes every free bay at home with the parked cars of new neighbours.
    fn fill_home_bays(&mut self) -> Vec<Handle<Vehicle>> {
        let handle = self.building_handle(self.home);
        let mut cars = Vec::new();
        while self.c.parking.first_free_candidate(handle).is_some() {
            let neighbour = self.c.debug_add_parking_commuter(self.home, self.work).unwrap();
            cars.push(self.c.agents.parking_trip[neighbour].vehicle);
        }
        cars
    }

    // The driver stands in no lane and walks on from where its car stood, and the car waits off
    // the map, given back (`PARK-59`).
    fn left_its_car(&mut self) {
        self.tick_until("left its car", |c, i| c.agents.parking_trip[i].phase == ParkingTripPhase::None);
        let (a, i, car) = (&self.c.agents, self.agent, self.car());
        assert_eq!(
            (a.transit[i], a.transit_mode[i], a.current_lane_id[i], a.current_building[i]),
            (TRANSIT_NETWORK, MODE_WALK, usize::MAX, usize::MAX),
            "on foot, off its lane"
        );
        let parking = &self.c.parking;
        assert_eq!((parking.vehicle_place(car), parking.borrowed_by(car)), (None, None));
        assert!(parking.stored_car_home(car).is_some(), "the car waits off the map");
    }

    // The driver comes home by car with no bay free there, gets out at the kerb by the door and
    // walks in, and only then the car goes off the map (`TRAFFIC-64`). It is never on foot, nor
    // without its car, anywhere else on the way.
    fn drives_home_to_the_kerb(&mut self) {
        let home = self.home;
        self.tick_until("stood at the kerb", |c, i| {
            let (a, trip) = (&c.agents, c.agents.parking_trip[i]);
            assert!(
                a.transit_mode[i] == MODE_CAR
                    || trip.phase == ParkingTripPhase::WalkToCar
                    || a.transit[i] == TRANSIT_IN_BUILDING
            );
            a.transit[i] == TRANSIT_ACCESS_INGRESS && trip.phase == ParkingTripPhase::PullIn
        });
        assert!(self.c.agents.parking_trip[self.agent].destination.is_none(), "no bay is booked");
        self.left_its_car();
        let (a, i) = (&self.c.agents, self.agent);
        let door = self.c.allocator.entrances[home].door_pos;
        let away = (a.pos_x[i] - door.x).hypot(a.pos_y[i] - door.y);
        assert!(away < 40.0, "{away} m from its door");
        assert_eq!(a.target_building[i], home);
        self.inside(home);
    }

    // The agent's whole row as a load must leave it.
    fn row(&self) -> impl PartialEq + std::fmt::Debug + use<> {
        let (a, i) = (&self.c.agents, self.agent);
        (
            (a.transit[i], a.transit_mode[i], a.current_lane_id[i], a.current_node[i]),
            (a.target_building[i], a.current_path_index[i], a.current_path[i].clone()),
            (
                a.lane_distance[i].to_bits(),
                a.speed[i].to_bits(),
                a.next_replan_time[i].to_bits(),
            ),
            serde_json::to_value(a.parking_trip[i]).unwrap(),
        )
    }

    // Saves here, records `ticks` ticks of the running game, loads and asserts the loaded game
    // gives the same rows.
    fn continues_exactly_across_a_save(&mut self, name: &str, ticks: usize) {
        let before = self.row();
        let path = temp_save_path(name);
        self.c
            .save_game_settled_at(path.to_str().unwrap(), None, 0)
            .unwrap();
        let mut straight = Vec::with_capacity(ticks);
        for _ in 0..ticks {
            self.tick();
            straight.push(self.row());
        }
        self.c.load_game_internal(path.to_str().unwrap()).unwrap();
        std::fs::remove_file(path).unwrap();
        assert!(self.row() == before, "a load leaves the row as it stands");
        for (tick, row) in straight.iter().enumerate() {
            self.tick();
            assert_eq!(&self.row(), row, "tick {tick} after the load");
        }
    }
}

// The row's own case: the job ends with the car on the road, the car runs to its lane end, turns
// for home from there with the lane it has, parks at home and the driver walks in.
#[test]
fn a_driver_whose_job_ends_on_the_way_drives_home_and_parks() {
    let mut t = Commute::new();
    t.on_the_road();
    t.end_job();
    let (home, agent) = (t.home, t.agent);
    assert_eq!(t.c.agents.target_building[agent], usize::MAX);
    t.turned_for(home);
    assert_ne!(t.c.agents.current_lane_id[agent], usize::MAX, "it keeps its lane");
    assert!(
        t.c.parking.trip_reserved(t.car(), t.c.agents.parking_trip[agent].destination),
        "with a bay at home"
    );
    t.inside(home);
    assert_eq!(t.c.agents.transit_mode[agent], MODE_WALK);
    assert!(t.c.parking.vehicle_place(t.car()).is_some(), "it parked");
    assert_eq!(t.c.parking.borrowed_by(t.car()), None, "and gave the car back");
    assert!(t.c.parking.available_to(t.car(), t.c.agents.agent_handle(agent)));
}

// Saved in the frame where the car, at its lane end, has just turned for home, and again on its
// way home. Its home lot is reached across the road (`PARK-32`), so the recovery the car asks for
// at its lane end plans in that same tick; before, the same-side lot was out of reach from there
// and the car stood at the lane end waiting for a retry (a wait on a retry across a save is
// `a_car_with_no_bay_left_waits_on_its_lane_and_loads_as_it_stands`).
#[test]
fn a_driver_turning_for_home_continues_exactly_across_a_save() {
    let mut t = Commute::new();
    t.on_the_road();
    t.end_job();
    t.tick_until("turned at its lane end", |c, i| {
        c.agents.target_building[i] == c.agents.home_building[i]
    });
    let (a, i) = (&t.c.agents, t.agent);
    let lane = a.current_lane_id[i];
    assert_ne!(lane, usize::MAX);
    let length = t.c.transit_network.lane_system.lanes[lane].length;
    assert!((a.lane_distance[i] - length).abs() < 1e-3, "it turned at its lane end");
    t.continues_exactly_across_a_save("taken-trip-at-lane-end", 300);
    let home = t.home;
    t.turned_for(home);
    t.continues_exactly_across_a_save("taken-trip-on-the-way-home", 300);
    t.inside(home);
}

// The building and its bay go after the job, with the car still on the lane it was on and again
// with the car already turned for home.
#[test]
fn a_driver_whose_workplace_goes_after_the_job_drives_home() {
    let mut t = Commute::new();
    t.on_the_road();
    t.end_job();
    assert!(t.c.bulldoze_building(t.work));
    let home = t.c.agents.home_building[t.agent];
    t.turned_for(home);
    t.inside(home);
    assert!(t.c.parking.vehicle_place(t.car()).is_some());
    assert_eq!(t.c.parking.borrowed_by(t.car()), None);
}

// With the job still running: the demolition points the driver home and takes its bay. Before,
// recovery found its target dead and the car stood on the lane for good.
#[test]
fn a_commuter_whose_workplace_goes_on_the_way_drives_home() {
    let mut t = Commute::new();
    t.on_the_road();
    assert!(t.c.bulldoze_building(t.work));
    let home = t.c.agents.home_building[t.agent];
    assert_eq!(t.c.agents.target_building[t.agent], home);
    t.turned_for(home);
    t.inside(home);
    assert!(t.c.parking.vehicle_place(t.car()).is_some());
}

// No free bay at home, the booked one at the old job still held: it parks there and walks home.
#[test]
fn a_driver_with_no_bay_at_home_parks_where_it_booked_and_walks() {
    let mut t = Commute::new();
    t.on_the_road();
    let booked = t.c.agents.parking_trip[t.agent].destination;
    t.fill_home_bays();
    t.end_job();
    let home = t.home;
    t.turned_for(home);
    assert_eq!(t.c.agents.parking_trip[t.agent].destination, booked);
    t.tick_until("walked", |c, i| {
        c.agents.parking_trip[i].phase == ParkingTripPhase::WalkToDoor
    });
    assert_eq!(t.c.parking.vehicle_place(t.car()), Some(booked));
    assert_eq!(t.c.agents.transit_mode[t.agent], MODE_WALK);
    t.inside(home);
}

// No bay anywhere it can go: the car does not wait in the road for one (`PARK-59`), and its driver
// is not put on foot there (`TRAFFIC-64`). It drives home to the kerb by the door; a load in the
// middle of the drive and one at the stop leave the row as it stands.
#[test]
fn a_car_with_no_bay_left_drives_home_to_the_kerb() {
    let mut t = Commute::new();
    t.on_the_road();
    t.fill_home_bays();
    t.end_job();
    assert!(t.c.bulldoze_building(t.work));
    t.home = t.c.agents.home_building[t.agent];
    let home = t.building_handle(t.home);
    t.tick_until("turned for the kerb at home", |c, i| {
        let trip = c.agents.parking_trip[i];
        trip.target == home && trip.destination.is_none() && !trip.ready
    });
    t.continues_exactly_across_a_save("taken-trip-no-bay", 50);
    t.tick_until("pulled over", |c, i| c.agents.parking_trip[i].phase == ParkingTripPhase::PullIn);
    t.continues_exactly_across_a_save("taken-trip-at-the-kerb", 50);
    assert_eq!(t.c.agents.transit_mode[t.agent], MODE_WALK, "it got out within 5 s");
    t.inside(t.home);
}

// A driver sets out from work for home with every bay there taken: it takes its car and drives home
// to the kerb (`TRAFFIC-64`), and a bay coming free there fetches the car. Before, it walked home
// and left the car at work.
#[test]
fn a_driver_leaving_for_a_full_home_street_drives_to_its_kerb() {
    let mut t = Commute::new();
    let (home, work) = (t.home, t.work);
    t.on_the_road();
    t.inside(work);
    let taken = t.fill_home_bays();
    assert!(t.c.agents.request_parking_fixture_trip(t.agent, home));
    t.c.agents.release_departure(t.agent);
    t.drives_home_to_the_kerb();
    let car = t.car();
    t.c.parking.release(taken[0]);
    t.c.parking.rehouse_near([t.c.allocator.buildings[home].center_x, -30.0]);
    t.c.schedule_stored_parking_arrivals();
    let next = t.c.time.absolute_slot() + 1;
    t.c.run_slots_through_for_test(next);
    t.tick_until("brought the car back", |c, _| c.parking.vehicle_place(car).is_some());
}

// A driver with no home goes on to where it was going, which still stands: it parks in the bay it
// booked and goes in, and waits inside for its household's next home.
#[test]
fn a_driver_with_no_home_parks_where_it_was_going_and_goes_in() {
    let mut t = Commute::new();
    t.on_the_road();
    t.lose_home();
    t.end_job();
    let work = t.work;
    t.turned_for(work);
    t.inside(work);
    assert!(t.c.parking.vehicle_place(t.car()).is_some());
}

// A driver evicted on its way home, its trip home cancelled, parks at the old home and goes in.
#[test]
fn a_driver_evicted_on_its_way_home_parks_there_and_goes_in() {
    let mut t = Commute::new();
    let (home, work) = (t.home, t.work);
    t.on_the_road();
    t.inside(work);
    assert!(t.c.agents.request_parking_fixture_trip(t.agent, home));
    t.c.agents.release_departure(t.agent);
    t.driving();
    assert_eq!(t.c.agents.target_building[t.agent], home);
    t.lose_home();
    assert_eq!(t.c.agents.target_building[t.agent], usize::MAX);
    t.turned_for(home);
    t.inside(home);
    assert_eq!(t.c.agents.home_building[t.agent], usize::MAX);
    assert!(t.c.parking.vehicle_place(t.car()).is_some());
}

// A household moving on a driver's pull-in: the leg ends in its bay, the driver goes in at the old
// door and leaves for the new home from there.
#[test]
fn a_move_during_a_pull_in_waits_for_the_door() {
    let mut t = Commute::new();
    let (home, work) = (t.home, t.work);
    t.on_the_road();
    t.inside(work);
    assert!(t.c.agents.request_parking_fixture_trip(t.agent, home));
    t.c.agents.release_departure(t.agent);
    t.tick_until("pulled in", |c, i| {
        c.agents.parking_trip[i].phase == ParkingTripPhase::PullIn
            && c.agents.transit[i] == TRANSIT_ACCESS_INGRESS
    });
    t.c.agents.relocate_household_member_home(t.agent, home, work, true);
    assert_eq!(t.c.agents.target_building[t.agent], home);
    assert_eq!(t.c.agents.planned_target_building[t.agent], work);
    t.inside(home);
    t.tick_until("left for the new home", |c, i| c.agents.target_building[i] == work);
    t.inside(work);
}

// A household moving while its driver walks out to the car (`PARK-51`): it is outside, not in the
// old home, so the trip goes on and the driver comes back to the new home with the car.
#[test]
fn a_move_during_a_walk_to_the_car_keeps_the_trip() {
    let mut t = Commute::walking_out_to_its_car();
    let (agent, home, work) = (t.agent, t.home, t.work);
    t.c.agents.relocate_household_member_home(agent, home, NEW_HOME, true);
    t.tick();
    assert_eq!(t.c.agents.home_building[agent], NEW_HOME);
    assert_eq!(t.c.agents.target_building[agent], work);
    t.trip_over_at(work);
    t.end_job();
    t.c.agents.agents.activity[agent] = ACTIVITY_WORK;
    t.tick_until("left for the new home", |c, i| c.agents.target_building[i] == NEW_HOME);
    t.trip_over_at(NEW_HOME);
    assert_eq!(t.c.parking.borrowed_by(t.car()), None);
}

// Moving while the driver pulls out for the old home: it drives there, goes in and leaves for the
// new home, as one already on its pull-in does.
#[test]
fn a_move_during_a_pull_out_for_home_waits_for_the_door() {
    let mut t = Commute::pulling_out_for_home();
    let (agent, home) = (t.agent, t.home);
    t.c.agents.relocate_household_member_home(agent, home, NEW_HOME, true);
    assert_eq!(t.c.agents.target_building[agent], home);
    assert_eq!(t.c.agents.planned_target_building[agent], NEW_HOME);
    t.inside(home);
    t.tick_until("left for the new home", |c, i| c.agents.target_building[i] == NEW_HOME);
    t.trip_over_at(NEW_HOME);
    assert_eq!(t.c.parking.borrowed_by(t.car()), None);
}

// The household losing its home on the same two legs: the trip goes on to its end.
#[test]
fn an_eviction_during_a_walk_to_the_car_keeps_the_trip() {
    let mut t = Commute::walking_out_to_its_car();
    t.lose_home();
    t.tick();
    let work = t.work;
    assert_eq!(t.c.agents.target_building[t.agent], work);
    assert_eq!(t.c.agents.transit[t.agent], TRANSIT_ACCESS_EGRESS);
    t.trip_over_at(work);
}

#[test]
fn an_eviction_during_a_pull_out_for_home_ends_at_the_old_door() {
    let mut t = Commute::pulling_out_for_home();
    t.lose_home();
    t.tick();
    let home = t.home;
    assert_eq!(t.c.agents.target_building[t.agent], home);
    t.trip_over_at(home);
    assert_eq!(t.c.agents.home_building[t.agent], usize::MAX);
}

// A road edit drops the plan of a driver on either leg out (`PARK-53`): it does not go indoors
// on the leg, but plans it again from where it was and goes on.
#[test]
fn a_road_edit_during_a_walk_to_the_car_keeps_the_trip() {
    let mut t = Commute::walking_out_to_its_car();
    let work = t.work;
    edit_the_road_under(&mut t);
    t.trip_over_at(work);
}

#[test]
fn a_road_edit_during_a_pull_out_keeps_the_trip() {
    let mut t = Commute::pulling_out_for_home();
    let home = t.home;
    edit_the_road_under(&mut t);
    t.trip_over_at(home);
}

// Splits the commute's road by a side road, which drops the agent's access plan.
fn edit_the_road_under(t: &mut Commute) {
    commit(&mut t.c, (0.0, 0.0), (0.0, 300.0));
    assert_eq!(t.c.agents.access_flags[t.agent] & ACCESS_PLAN_VALID, 0, "the edit drops the plan");
    t.tick();
}

// No destination, no home and nothing left of where it was going: the car goes off the map, the
// driver settles for its household's next home, and rehousing takes it there on foot.
#[test]
fn a_driver_with_nothing_left_leaves_the_car_and_settles() {
    let mut t = Commute::new();
    t.on_the_road();
    t.lose_home();
    t.end_job();
    let home = t.building_handle(t.home);
    assert!(t.c.bulldoze_building(t.work));
    t.tick_until("settled", |c, i| {
        c.agents.parking_trip[i].phase == ParkingTripPhase::None
            && c.agents.transit[i] == TRANSIT_IN_BUILDING
    });
    let agent = t.agent;
    let home = t.c.allocator.building_handles.resolve(Handle::from_bits(home)).unwrap();
    let a = &t.c.agents;
    assert_eq!(a.current_building[agent], usize::MAX);
    assert_eq!(a.current_lane_id[agent], usize::MAX);
    assert_eq!(a.transit_mode[agent], MODE_WALK);
    assert_eq!(t.c.parking.borrowed_by(t.car()), None);
    assert_eq!(t.c.parking.vehicle_place(t.car()), None);
    assert!(t.c.parking.stored_car_home(t.car()).is_some(), "the car waits off the map");
    t.continues_exactly_across_a_save("taken-trip-settled", 20);
    t.c.agents.relocate_household_member_home(agent, usize::MAX, home, false);
    t.inside(home);
}

// A demolished house's car goes off the map. The undo gives the house a new handle, which the car
// follows: it comes back to it within a minute, by tow where no border is.
#[test]
fn the_undo_of_a_demolished_house_brings_its_car_back() {
    let mut t = Commute::new();
    let car = t.car();
    t.c.agents.hold_departure(t.agent);
    assert!(t.c.parking.vehicle_place(car).is_some());
    assert!(t.c.bulldoze_building(t.home));
    assert_eq!(t.c.parking.vehicle_place(car), None);
    assert!(t.c.undo_action_internal());
    t.c.time.speed_multiplier = 1.0;
    let end = t.c.time.absolute_slot() + crate::simulation::core::scheduler::SLOTS_PER_MINUTE;
    while t.c.parking.vehicle_place(car).is_none() {
        assert!(t.c.time.absolute_slot() < end, "the car is still off the map");
        t.c.step_frame(crate::nodes::sim::core::frame::FRAME_DT_S);
    }
}

// On an access path the leg finishes: a pull-in ends in its own bay, a walk at its own door, and
// the ordinary schedule then sends the driver home.
#[test]
fn a_job_ending_on_an_access_leg_lets_the_leg_finish() {
    for (phase, transit) in [
        // Across the home lot's yard to the car, a walk with no network part (`PARK-40` W3).
        (ParkingTripPhase::WalkToCar, TRANSIT_ACCESS_INGRESS),
        (ParkingTripPhase::PullOut, TRANSIT_ACCESS_EGRESS),
        (ParkingTripPhase::PullIn, TRANSIT_ACCESS_INGRESS),
        (ParkingTripPhase::WalkToDoor, TRANSIT_ACCESS_INGRESS),
    ] {
        let mut t = Commute::new();
        t.tick_until("reached the leg", |c, i| {
            c.agents.parking_trip[i].phase == phase && c.agents.transit[i] == transit
        });
        t.end_job();
        assert_eq!(t.c.agents.target_building[t.agent], t.work, "{phase:?}");
        let work = t.work;
        t.inside(work);
        assert!(t.c.parking.vehicle_place(t.car()).is_some(), "{phase:?}");
        let home = t.home;
        t.c.agents.agents.activity[t.agent] = ACTIVITY_WORK;
        t.tick_until("left for home", |c, i| c.agents.target_building[i] == home);
        t.inside(home);
        assert_eq!(t.c.parking.borrowed_by(t.car()), None, "{phase:?}");
    }
}

// A road edit under a car pulling into its bay drops the car's access plan (`PARK-11`): the
// pull-in still ends in its bay, never at the door, and the driver walks in from there.
#[test]
fn a_road_edit_under_a_pull_in_ends_it_in_its_bay() {
    let mut t = Commute::new();
    t.tick_until("pulled in", |c, i| {
        c.agents.parking_trip[i].phase == ParkingTripPhase::PullIn
            && c.agents.transit[i] == TRANSIT_ACCESS_INGRESS
    });
    // A side road joins the commute's road before the workplace and splits the edge the car
    // left for its bay.
    commit(&mut t.c, (300.0, 0.0), (300.0, 300.0));
    let agent = t.agent;
    assert_eq!(
        t.c.agents.access_flags[agent] & ACCESS_PLAN_VALID,
        0,
        "the edit drops the plan"
    );
    assert_eq!(t.c.agents.transit[agent], TRANSIT_ACCESS_INGRESS);
    t.tick_until("walked from the bay", |c, i| {
        assert!(
            c.agents.transit[i] != TRANSIT_IN_BUILDING
                || c.agents.parking_trip[i].phase != ParkingTripPhase::PullIn,
            "the driver went in at the door with its car on the driveway"
        );
        c.agents.parking_trip[i].phase == ParkingTripPhase::WalkToDoor
    });
    let work = t.work;
    t.inside(work);
    assert_eq!(t.c.agents.transit_mode[agent], MODE_WALK);
    assert!(t.c.parking.vehicle_place(t.car()).is_some(), "it parked");
}

// The same edit under a car that leaves its lane for a bay at the kerb, which lies on the edited
// road itself (`PARK-57`'s check): it parks and the driver walks in, where a truck without a plan
// has to join its lane again.
#[test]
fn a_road_edit_under_a_car_leaving_its_lane_for_the_kerb_still_parks_it() {
    use crate::simulation::network::graph::RoadParking;
    use crate::simulation::parking::PlaceSource;
    let both = RoadParking { left: true, right: true };
    let mut t = Commute::beside_kerbs(&[((-600.0, 0.0), (600.0, 0.0))], &[], both);
    let edge = t.c.allocator.entrances[t.work].edge_idx as u32;
    let sides = [true, false].map(|right| PlaceSource::Kerb { edge, right });
    let kerb: Vec<_> =
        sides.into_iter().flat_map(|side| t.c.parking.source_bays(side)).map(|(bay, _)| bay).collect();
    let work = t.building_handle(t.work);
    while !kerb.contains(&t.c.parking.first_free_candidate(work).unwrap().place.to_bits()) {
        t.c.debug_add_parking_commuter(t.work, t.home).unwrap();
    }
    t.tick_until("left its lane", |c, i| {
        c.agents.parking_trip[i].phase == ParkingTripPhase::PullIn
            && c.agents.transit[i] == TRANSIT_ACCESS_INGRESS
    });
    let agent = t.agent;
    let bay = t.c.agents.parking_trip[agent].destination.to_bits();
    assert!(kerb.contains(&bay), "it is bound for the kerb");
    commit(&mut t.c, (300.0, 0.0), (300.0, 300.0));
    assert_eq!(t.c.agents.access_flags[agent] & ACCESS_PLAN_VALID, 0, "the edit drops the plan");
    t.inside(t.work);
    assert!(t.c.parking.vehicle_place(t.car()).is_some(), "it parked");
}

mod cut_off;
mod moved;
mod moving_out;

// `ECON-69`: a worker who turns 65 inside its workplace loses the job there and then, drives
// home and gives the car back. Its death waits while it is out and comes once it stands idle at
// home, and the household it was the last of leaves with the car.
#[test]
fn a_worker_who_retires_at_work_drives_home_and_dies_there() {
    use crate::simulation::economy::agents::{AGE_ELDER, ages::death_age};
    let mut t = Commute::new();
    t.on_the_road();
    let (home, work, agent) = (t.home, t.work, t.agent);
    t.inside(work);
    let day = 200;
    let catalog =
        crate::simulation::economy::definitions::load_runtime_economy_catalog().unwrap();
    let age = |c: &mut SimCore, years: i32| {
        c.agents.agents.birth_day[agent] = day as i32 - years;
        let grown =
            c.households.age_resident(agent, day, &mut c.agents, &mut c.allocator, &catalog);
        assert!(!grown);
    };
    age(&mut t.c, 64);
    assert_eq!(t.c.agents.work_building[agent], work);
    age(&mut t.c, 65);
    assert_eq!(t.c.agents.work_building[agent], usize::MAX);
    assert_eq!(t.c.agents.age_group[agent], AGE_ELDER);
    let household = &t.c.households.households[t.c.agents.household_id[agent]];
    assert_eq!((household.elder_count, household.employed_adults), (1, 0));
    let end = death_age(t.c.agents.schedule_seed[agent]);
    age(&mut t.c, end);
    t.c.serve_death_queue(2, t.c.time.day_index);
    assert_eq!(t.c.households.deaths.len(), 1, "it is not home");
    t.tick_until("set off home", |c, i| c.agents.transit[i] != TRANSIT_IN_BUILDING);
    t.c.serve_death_queue(2, t.c.time.day_index);
    assert_eq!(t.c.households.deaths.len(), 1, "it is on its way");
    t.inside(home);
    let car = t.car();
    assert_eq!(t.c.parking.borrowed_by(car), None, "it gave the car back");
    t.c.serve_death_queue(2, t.c.time.day_index);
    assert!(t.c.households.deaths.is_empty());
    assert_eq!((t.c.agents.len(), t.c.households.households.len()), (0, 0));
    assert_eq!(t.c.allocator.buildings[home].occupancy, 0, "its home is free");
    t.c.publish_parking_households();
    assert_eq!(t.c.parking.vehicle_place(car), None, "its car is gone");
}
