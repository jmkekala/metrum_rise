// SPDX-License-Identifier: GPL-3.0-or-later

//! A worker who came by car, whose workplace goes with the car's bay (`TRAFFIC-66`): the car stays
//! with its driver and brings it home, also where nobody can walk home.

use super::*;
use crate::nodes::sim::city_tests::parcel_slot::fixtures::{painted_town, place_at};
use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::{GROCERY, HOUSE};

impl Commute {
    // A worker at work with its car in the workplace's yard, no way home on foot, and a public lot
    // `x` metres short of the workplace for each `x` in `near_work`.
    fn at_work_without_a_walk_home(near_work: &[f32]) -> Self {
        let mut t = Self::with_lots_near_work(&pieces(), near_work);
        let work = t.work;
        t.on_the_road();
        t.inside(work);
        t.take_the_sidewalks(200.0, 300.0);
        t
    }

    // The same worker in the parcel town, where a road takes the buildings it crosses: a house
    // and a shop two blocks apart, with no sidewalk on the streets between them.
    fn at_a_shop_on_a_parcel() -> Self {
        let mut c = painted_town();
        for z in [-150.0, -50.0, 50.0, 150.0] {
            let end = |x: f32| {
                let nodes = c.region_graph.nodes();
                nodes.iter().position(|n| (n.pos.x - x).hypot(n.pos.z - z) < 0.5).unwrap() as u32
            };
            let street = c.region_graph.get_edge_between_nodes(end(-50.0), end(50.0)).unwrap();
            assert!(c.bulldoze_road_edge_for_test(street));
            let none = crate::simulation::network::graph::SidewalkSides::NONE;
            core_commit_piece(&mut c, (-50.0, z), (50.0, z), 1, none);
        }
        let home = place_at(&mut c, HOUSE, (-100.0, -100.0), 0).expect("a house");
        let work = place_at(&mut c, GROCERY, (100.0, -100.0), 0).expect("a grocery");
        c.adopt_book_and_seal_take();
        c.transit_network.settle_cch();
        for building in [home, work] {
            c.complete_construction_site(building);
        }
        let agent = c.debug_add_parking_commuter(home, work).unwrap();
        c.agents.assign_work_building(agent, work, 0);
        c.agents.release_departure(agent);
        c.agents.agents.planned_activity[agent] = ACTIVITY_WORK;
        let mut t = Self { c, agent, home, work };
        t.on_the_road();
        t.inside(work);
        t
    }

    // A walkpath from the street through the shop takes it and its yard, as the player's click
    // does.
    fn walkpath_through_work(&mut self) {
        let work = self.building_handle(self.work);
        let (curb, building) =
            (self.c.allocator.entrances[self.work].curb_pos, &self.c.allocator.buildings[self.work]);
        let past = |from: f32, centre: f32| centre + 0.5 * (centre - from);
        let end = (past(curb.x, building.center_x), past(curb.y, building.center_y));
        core_commit_walkway(&mut self.c, (curb.x, curb.y), end);
        self.c.transit_network.settle_cch();
        assert!(self.c.allocator.building_handles.resolve(Handle::from_bits(work)).is_none());
    }

    // The driver comes home in its car, which stands by the home and is nobody's again.
    fn comes_home_with_its_car(&mut self) {
        // Home stands at another index once the building before it went.
        self.home = self.c.agents.home_building[self.agent];
        let home = self.home;
        self.tick_until("came home", |c, i| c.agents.current_building[i] == home);
        self.inside(home);
        let (parking, car) = (&self.c.parking, self.car());
        let bay = parking.vehicle_place(car).expect("the car stands in a bay");
        let door = self.building_handle(home);
        assert!(parking.catchment_places(door).contains(&bay), "by its home");
        assert_eq!(parking.borrowed_by(car), None);
        assert!(self.c.agents.stranded_report().places.is_empty());
    }

    // From where the street scene's workplace stands or stood, across the junction from home.
    fn metres_from_work(&self, bay: Handle<crate::simulation::parking::Place>) -> f32 {
        let home = self.c.agents.home_building[self.agent];
        let at = self.c.parking.place_curb(bay).unwrap();
        (at.x + self.c.allocator.buildings[home].center_x.signum() * 450.0).hypot(at.y)
    }
}

// The row's own case: a walkpath takes the shop, nobody can walk home, and the driver comes home
// in its car the same day.
#[test]
fn a_walkpath_over_a_workplace_sends_its_driver_home_by_car() {
    let mut t = Commute::at_a_shop_on_a_parcel();
    let (agent, day) = (t.agent, t.c.time.day_index);
    t.walkpath_through_work();
    assert_eq!(t.c.agents.current_building[agent], usize::MAX, "put out");
    t.tick();
    assert_ne!(t.c.agents.parking_trip[agent].phase, ParkingTripPhase::None);
    t.comes_home_with_its_car();
    assert_eq!(t.c.time.day_index, day);
}

// With a free bay near, the car is set down there; the driver walks to it and drives home. A save
// between the edit and the way home continues the same.
#[test]
fn a_car_put_out_with_its_driver_waits_in_the_lot_next_door() {
    let mut t = Commute::at_work_without_a_walk_home(&[100.0]);
    let car = t.car();
    assert!(t.c.bulldoze_building(t.work));
    assert_eq!(t.c.parking.vehicle_place(car), None, "it waits for the edit's end");
    t.c.settle_displaced_cars();
    let bay = t.c.parking.vehicle_place(car).expect("set down near work");
    assert!(t.metres_from_work(bay) < 150.0, "in the lot next door");
    let trip = t.c.agents.parking_trip[t.agent];
    assert_eq!((trip.phase, trip.source), (ParkingTripPhase::WalkToCar, bay));
    t.tick_until("walked to its car", |c, i| {
        c.agents.parking_trip[i].phase == ParkingTripPhase::WalkToCar
            && c.agents.access_flags[i] & ACCESS_PLAN_VALID != 0
    });
    t.continues_across_a_save("put-out-to-its-car", 50);
    t.comes_home_with_its_car();
}

// With no bay near, the driver sets out from the street by the door at once.
#[test]
fn a_driver_put_out_with_no_bay_near_sets_out_from_the_street() {
    for full_home in [false, true] {
        let mut t = Commute::at_work_without_a_walk_home(&[]);
        if full_home {
            t.fill_home_bays();
        }
        assert!(t.c.bulldoze_building(t.work));
        let (before, i) = (t.position(), t.agent);
        t.tick();
        let (after, a) = (t.position(), &t.c.agents);
        assert_eq!((a.transit_mode[i], a.parking_trip[i].phase), (MODE_CAR, ParkingTripPhase::Drive));
        let moved = (after.0 - before.0).hypot(after.1 - before.1);
        assert!(moved < 15.0, "{moved} m from the door");
        assert_eq!(a.parking_trip[i].destination.is_none(), full_home);
        if full_home {
            t.home = t.c.agents.home_building[i];
            t.drives_home_to_the_kerb();
        } else {
            t.continues_across_a_save("put-out-in-the-street", 50);
            t.comes_home_with_its_car();
        }
    }
}

// With the car in the next lot from the start, it stays there and the driver goes home by it.
#[test]
fn a_bulldozed_workplace_sends_its_driver_to_the_car_where_it_stands() {
    let mut t = Commute::at_work_without_a_walk_home(&[100.0]);
    t.park_car_at(CAR_LOT);
    let bay = t.c.parking.vehicle_place(t.car());
    assert!(t.c.bulldoze_building(t.work));
    t.tick();
    assert_eq!(t.c.parking.vehicle_place(t.car()), bay);
    assert_eq!(t.c.agents.parking_trip[t.agent].phase, ParkingTripPhase::WalkToCar);
    t.comes_home_with_its_car();
}

// The undo of the bulldoze, before anything moved and with the driver on the road: driver and car
// are both back at work, and the day goes on.
#[test]
fn the_undo_of_a_demolished_workplace_brings_driver_and_car_back() {
    for driving in [false, true] {
        let mut t = Commute::at_work_without_a_walk_home(&[]);
        let (home, work, car) = (t.home, t.work, t.car());
        assert!(t.c.bulldoze_building(work));
        if driving {
            t.driving();
        }
        assert!(t.c.undo_action_internal());
        t.c.settle_displaced_cars();
        let bay = t.c.parking.vehicle_place(car).expect("the car stands in a bay");
        assert!(t.metres_from_work(bay) < 40.0, "in the yard it left");
        assert!(t.c.parking.available_to(car, t.c.agents.agent_handle(t.agent)));
        t.trip_over_at(work);
        assert!(t.c.agents.request_parking_fixture_trip(t.agent, home));
        t.c.agents.release_departure(t.agent);
        t.comes_home_with_its_car();
    }
}

// The car's bay alone goes while its driver works on: with a free bay near, the car waits there and
// drives home from there; with none it goes home, as a car nobody is out with.
#[test]
fn a_car_whose_bay_alone_goes_stays_near_its_driver() {
    for near in [true, false] {
        let lots: &[f32] = if near { &[100.0] } else { &[] };
        let mut t = Commute::at_work_without_a_walk_home(lots);
        let (home, car) = (t.home, t.car());
        let work = t.building_handle(t.work);
        t.c.parking.replace_building(work, &[], &[]);
        t.c.settle_displaced_cars();
        let bay = t.c.parking.vehicle_place(car).expect("the car stands in a bay");
        assert_eq!(t.metres_from_work(bay) < 150.0, near);
        assert_eq!(t.c.agents.transit[t.agent], TRANSIT_IN_BUILDING);
        if near {
            assert!(t.c.agents.request_parking_fixture_trip(t.agent, home));
            t.c.agents.release_departure(t.agent);
            t.comes_home_with_its_car();
        }
    }
}

// The workplace goes just as its driver pulls out of its yard for home: driver and car are still
// one, and both come home.
#[test]
fn a_driver_pulling_out_of_a_demolished_workplace_keeps_its_car() {
    let mut t = Commute::pulling_out_for_home();
    assert!(t.c.bulldoze_building(t.work));
    t.comes_home_with_its_car();
}

// The same for one pulling in to it.
#[test]
fn a_driver_pulling_in_at_a_demolished_workplace_keeps_its_car() {
    let mut t = Commute::new();
    t.tick_until("pulled in", |c, i| c.agents.parking_trip[i].phase == ParkingTripPhase::PullIn);
    assert!(t.c.bulldoze_building(t.work));
    t.comes_home_with_its_car();
}
