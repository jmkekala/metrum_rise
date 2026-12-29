// SPDX-License-Identifier: GPL-3.0-or-later

//! Delivery vans in the truck's yard: a van takes a dock, waits at a full dock's places and stands
//! at a building's kerb exactly where a truck would, and the two share one line.

use super::*;
use crate::simulation::economy::agents::{VEHICLE_FREIGHT_DELIVERY, VEHICLE_FREIGHT_VAN};

// Ticks until carrier `i` waits at place `slot` of the line before the grocery's gate.
fn wait_in_line(yard: &mut Yard, i: usize, slot: usize) {
    yard.tick_until(|y| {
        y.phase(i) == ParkingTripPhase::AtKerb
            && at(y, i).distance_to(line_place(y, 1, slot)) < 0.05
    });
}

// A van delivers in the bay a truck delivers in, standing at the same point, and leaves by the
// same gate, the dock its own until it is on its lane.
#[test]
fn a_van_uses_a_dock_as_a_truck_does() {
    let stand = |class: CarrierClass, vehicle: u8| {
        let mut yard = yard(1);
        let carrier = yard.dispatch_as(0, 0, class);
        assert_eq!(yard.agents.agents.vehicle_type[carrier], vehicle);
        let gate = detach_point(&yard, carrier);
        let dock = yard.dock(0);
        yard.tick_until(|y| {
            assert!(!y.inside_grocery(carrier), "never the door");
            y.phase(carrier) == ParkingTripPhase::AtDock
        });
        assert!(yard.holds(carrier, dock));
        let stood = at(&yard, carrier);
        let before = yard.grocery_food();
        assert!(yard.check(0));
        assert_eq!(yard.grocery_food(), before + 40.0);
        assert_eq!(yard.phase(carrier), ParkingTripPhase::PullOut);
        yard.tick_until(|y| {
            y.agents.agents.transit[carrier] == crate::simulation::economy::agents::TRANSIT_NETWORK
        });
        assert!(!yard.holds(carrier, dock));
        assert_eq!(yard.agents.agents.vehicle_type[carrier], vehicle, "its type for the way back");
        yard.tick_until(|y| y.at_kerb(carrier, 0));
        assert!(!yard.check(0));
        assert_eq!(yard.status(0), ShipmentStatus::Fulfilled);
        (gate, stood)
    };
    assert_eq!(
        stand(CarrierClass::Van, VEHICLE_FREIGHT_VAN),
        stand(CarrierClass::Truck, VEHICLE_FREIGHT_DELIVERY)
    );
}

// At a building without a dock a van stands and delivers at the truck's kerb stop.
#[test]
fn a_van_delivers_at_the_kerb_stop_of_a_building_without_a_dock() {
    let mut yard = yard(0);
    let van = yard.dispatch_as(0, 0, CarrierClass::Van);
    yard.tick_until(|y| {
        assert!(!y.inside_grocery(van), "never the door");
        y.phase(van) == ParkingTripPhase::AtKerb
    });
    assert!(at(&yard, van).distance_to(kerb_stop(&yard, 1)) < 0.05);
    assert_eq!(yard.agents.agents.current_lane_id[van], usize::MAX, "out of the driving lane");
    let before = yard.grocery_food();
    assert!(yard.check(0));
    assert_eq!(yard.status(0), ShipmentStatus::Returning);
    assert_eq!(yard.grocery_food(), before + 40.0);
}

// A van, a truck and a van for one dock: the later two wait 9 m apart at the truck's places before
// the gate and take the dock in the order they came. Equal on 1 and 3 workers.
#[test]
fn a_van_and_a_truck_wait_in_one_line_for_a_full_dock() {
    let run = |workers: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .build()
            .unwrap();
        pool.install(|| {
            let mut yard = yard(1);
            let first = yard.dispatch_as(0, 0, CarrierClass::Van);
            yard.tick_until(|y| y.phase(first) == ParkingTripPhase::AtDock);
            let truck = yard.dispatch_as(1, 0, CarrierClass::Truck);
            wait_in_line(&mut yard, truck, 0);
            let van = yard.dispatch_as(2, 0, CarrierClass::Van);
            wait_in_line(&mut yard, van, 1);
            let gap = at(&yard, truck).distance_to(at(&yard, van));
            assert!((gap - 9.0).abs() < 0.1, "{gap}");
            let mut trace = Vec::new();
            for (id, i) in [(0, first), (1, truck), (2, van)] {
                yard.tick_until(|y| {
                    let a = &y.agents.agents;
                    trace.extend([first, truck, van].map(|j| {
                        assert!(!y.inside_grocery(j), "never the door");
                        (a.pos_x[j].to_bits(), a.pos_y[j].to_bits(), format!("{:?}", a.parking_trip[j]))
                    }));
                    if i == truck {
                        assert_ne!(y.phase(van), ParkingTripPhase::PullIn, "out of its turn");
                    }
                    y.phase(i) == ParkingTripPhase::AtDock
                });
                assert!(yard.check(id));
            }
            trace
        })
    };
    assert_eq!(run(1), run(3));
}
