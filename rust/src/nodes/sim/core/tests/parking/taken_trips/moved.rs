// SPDX-License-Identifier: GPL-3.0-or-later

//! A household that moves while a member is out with its car (`PARK-54`): whatever leg of the trip
//! the move meets, the driver ends the trip where the car is booked and goes on to the new home
//! with the car.

use super::*;
use crate::simulation::economy::agents::{ACTIVITY_HOME, ACTIVITY_SHOPPING, AGE_ADULT, AGE_ELDER};

// The lots after the home and the workplace: one 200 m from home, one 300 m from work, and two
// homes to move to.
const LOT_BY_WORK: usize = 3;
const FIRST_HOME: usize = 4;
const SECOND_HOME: usize = 5;

// The legs of a drive home, and where on them the driver is.
const LEGS: [(ParkingTripPhase, u8); 8] = [
    (ParkingTripPhase::WalkToCar, TRANSIT_ACCESS_EGRESS),
    (ParkingTripPhase::WalkToCar, TRANSIT_NETWORK),
    (ParkingTripPhase::WalkToCar, TRANSIT_ACCESS_INGRESS),
    (ParkingTripPhase::PullOut, TRANSIT_ACCESS_EGRESS),
    (ParkingTripPhase::Drive, TRANSIT_NETWORK),
    (ParkingTripPhase::PullIn, TRANSIT_ACCESS_INGRESS),
    (ParkingTripPhase::WalkToDoor, TRANSIT_ACCESS_EGRESS),
    (ParkingTripPhase::WalkToDoor, TRANSIT_NETWORK),
];

// How the household comes to its new home.
#[derive(Clone, Copy, Debug)]
enum Move {
    // From one home to the next, as `relocate_household` moves it.
    Relocated,
    // Again before the driver is back.
    Twice,
    // Out of the old home and into another at once, and after a while on the road.
    Rehoused,
    RehousedLater,
}

// A driver on `leg` of its drive home from work: the car stood at a lot down the road from work
// and, with every bay at home taken, is booked at one down the road from home.
fn driving_home_on(leg: (ParkingTripPhase, u8), age_group: u8) -> Commute {
    let mut t = Commute::with_lots_near_work(
        &[((-600.0, 0.0), (600.0, 0.0))],
        &[700.0, 300.0, 500.0, 600.0],
    );
    let (agent, home, work) = (t.agent, t.home, t.work);
    t.on_the_road();
    t.inside(work);
    t.tick();
    if age_group == AGE_ELDER {
        t.end_job();
        t.c.agents.agents.age_group[agent] = AGE_ELDER;
    }
    t.park_car_at(LOT_BY_WORK);
    fill_bays_at(&mut t, home);
    assert!(t.c.agents.request_parking_fixture_trip(agent, home));
    t.c.agents.release_departure(agent);
    t.tick_until("reached the leg", |c, i| {
        (c.agents.parking_trip[i].phase, c.agents.transit[i]) == leg
    });
    let trip = t.c.agents.parking_trip[agent];
    assert_eq!(trip.target, t.building_handle(home), "{leg:?}");
    assert_eq!(t.c.agents.activity[agent], ACTIVITY_HOME, "{leg:?}");
    t
}

// Takes the free bays by `home`'s door, a minute's walk or less, with neighbours' parked cars.
fn fill_bays_at(t: &mut Commute, home: usize) {
    let handle = t.building_handle(home);
    loop {
        let bay = t.c.parking.first_free_candidate(handle).expect("a bay down the road").place;
        if t.c.parking.walk_to_car_seconds(handle, bay).unwrap() > 60.0 {
            return;
        }
        t.c.debug_add_parking_commuter(home, t.work).unwrap();
    }
}

// Ends inside `home` with the car: in a bay `home` parks at, given back.
fn comes_home_with_the_car(t: &mut Commute, home: usize, what: &str) {
    let agent = t.agent;
    for _ in 0..24_000 {
        let a = &t.c.agents;
        if a.transit[agent] == TRANSIT_IN_BUILDING && a.current_building[agent] == home {
            break;
        }
        t.tick();
    }
    let a = &t.c.agents;
    assert_eq!(
        (a.transit[agent], a.current_building[agent]),
        (TRANSIT_IN_BUILDING, home),
        "{what}: trip {:?} target {} planned {} activity {}",
        a.parking_trip[agent],
        a.target_building[agent],
        a.planned_target_building[agent],
        a.activity[agent],
    );
    t.trip_over_at(home);
    let car = t.car();
    let bay = t.c.parking.vehicle_place(car).unwrap();
    assert!(
        t.c.parking.walk_to_car_seconds(t.building_handle(home), bay).is_some(),
        "{what}: the car is at the new home"
    );
    assert_eq!(t.c.parking.borrowed_by(car), None, "{what}");
}

fn move_on_every_leg(how: Move) {
    let mut failed = Vec::new();
    for age_group in [AGE_ADULT, AGE_ELDER] {
        for leg in LEGS {
            let what = format!("{how:?} on {leg:?}, age group {age_group}");
            let result = std::panic::catch_unwind(|| {
                let mut t = driving_home_on(leg, age_group);
                let (agent, home) = (t.agent, t.home);
                let agents = &mut t.c.agents;
                let end = match how {
                    Move::Relocated => {
                        agents.relocate_household_member_home(agent, home, FIRST_HOME, true);
                        FIRST_HOME
                    }
                    Move::Twice => {
                        agents.relocate_household_member_home(agent, home, FIRST_HOME, true);
                        for _ in 0..20 {
                            t.tick();
                        }
                        let agents = &mut t.c.agents;
                        agents.relocate_household_member_home(agent, FIRST_HOME, SECOND_HOME, true);
                        SECOND_HOME
                    }
                    Move::Rehoused | Move::RehousedLater => {
                        agents.evict_household_member_home(agent, home);
                        if matches!(how, Move::RehousedLater) {
                            for _ in 0..300 {
                                t.tick();
                            }
                        }
                        let agents = &mut t.c.agents;
                        agents.relocate_household_member_home(agent, usize::MAX, FIRST_HOME, false);
                        FIRST_HOME
                    }
                };
                comes_home_with_the_car(&mut t, end, &what);
            });
            if result.is_err() {
                failed.push(what.clone());
            }
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn a_move_on_any_leg_of_the_drive_home() {
    move_on_every_leg(Move::Relocated);
}

#[test]
fn a_second_move_before_the_driver_is_back() {
    move_on_every_leg(Move::Twice);
}

#[test]
fn an_eviction_and_a_new_home_on_any_leg() {
    move_on_every_leg(Move::Rehoused);
}

#[test]
fn an_eviction_and_a_later_new_home_on_any_leg() {
    move_on_every_leg(Move::RehousedLater);
}

// A visitor to a shop whose household loses its home on the way there or inside, and gets
// another: its errand ended with the eviction, so it goes to the new home from the shop.
#[test]
fn an_eviction_and_a_new_home_on_an_errand() {
    for on_the_way in [true, false] {
        for later in [false, true] {
            let mut t = Commute::with_lots_near_work(
                &[((-600.0, 0.0), (600.0, 0.0))],
                &[700.0, 300.0, 500.0],
            );
            let (agent, shop) = (t.agent, t.work);
            t.end_job();
            assert!(t.c.agents.request_parking_fixture_trip(agent, shop));
            t.c.agents.release_departure(agent);
            t.on_the_road();
            assert_eq!(t.c.agents.activity[agent], ACTIVITY_SHOPPING);
            if !on_the_way {
                t.inside(shop);
            }
            t.lose_home();
            if later {
                t.inside(shop);
            }
            let agents = &mut t.c.agents;
            agents.relocate_household_member_home(agent, usize::MAX, FIRST_HOME, false);
            let what = format!("errand, on the way {on_the_way}, rehoused later {later}");
            comes_home_with_the_car(&mut t, FIRST_HOME, &what);
        }
    }
}
