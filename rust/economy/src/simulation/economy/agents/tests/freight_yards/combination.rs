// SPDX-License-Identifier: GPL-3.0-or-later

//! A truck and trailer in a freight yard (`PARK-49`): it uses only a dock of class `combination`,
//! which every other carrier uses too; at a building without one it stops at the truck's kerb stop.
//! The places of a line for such a dock are 26 m apart, on the way in and at the kerb. It keeps to
//! its own side of the road: it neither crosses to a gate nor joins the far lane from one.

use super::drive_through_fixtures::publish_drive_through_deep;
use super::*;

const SPACING: f32 = 26.0;

// Building `building`'s docks and gate as an asset whose bays are of class `combination` gets them
// (`SimCore::publish_docks`, `rebuild_freight_gate`).
fn open_to_combinations(yard: &mut Yard, building: usize) {
    let handle = yard.allocator.building_handles.handle(building).to_bits();
    yard.parking.set_dock_classes(handle, |_| true);
    yard.allocator.freight_gates.get_mut(&handle).unwrap().combination = true;
}

fn combination(yard: &mut Yard, id: u64) -> usize {
    let i = yard.dispatch_as(id, 0, CarrierClass::Combination);
    assert_eq!(yard.agents.agents.vehicle_type[i], VEHICLE_FREIGHT_COMBINATION);
    i
}

// The grocery's docks are a truck's: the combination plans to the door, passes the gate by, and
// delivers at the kerb stop with the dock free all the while.
#[test]
fn a_combination_passes_a_freight_dock_by_and_stops_at_the_kerb() {
    let mut yard = yard(1);
    let i = combination(&mut yard, 0);
    assert!(!yard.agents.agents.parking_trip[i].freight_gate, "not bound for the gate");
    let dock = yard.dock(0);
    yard.tick_until(|y| {
        assert!(!y.holds(i, dock) && !y.inside_grocery(i));
        y.phase(i) == ParkingTripPhase::AtKerb
    });
    assert!(at(&yard, i).distance_to(kerb_stop(&yard, 1)) < 0.05);
    assert!(yard.check(0));
    assert_eq!(yard.status(0), ShipmentStatus::Returning);
    yard.tick_until(|y| y.at_kerb(i, 0));
    assert!(!yard.check(0));
    assert_eq!(yard.status(0), ShipmentStatus::Fulfilled);
}

// A source whose dock is a truck's is passed by at the dispatch too: the combination starts at
// the kerb, a truck in the dock.
#[test]
fn a_combination_loads_in_a_dock_of_its_class_only() {
    for open in [false, true] {
        let mut yard = yard_with(1, 0);
        if open {
            open_to_combinations(&mut yard, 0);
        }
        let i = combination(&mut yard, 0);
        let dock = yard.dock_of(0, 0);
        assert_eq!(yard.holds(i, dock), open);
        let truck = yard.dispatch(1);
        assert_eq!(yard.holds(truck, dock), !open);
    }
}

// A combination dock is any carrier's: a van, a truck and a combination each drive through it.
#[test]
fn a_van_a_truck_and_a_combination_use_a_combination_dock() {
    for class in [CarrierClass::Van, CarrierClass::Truck, CarrierClass::Combination] {
        let mut yard = yard(0);
        publish_drive_through_deep(&mut yard, 1, 60.0);
        open_to_combinations(&mut yard, 1);
        let i = yard.dispatch_as(0, 0, class);
        let dock = yard.dock(0);
        yard.tick_until(|y| y.phase(i) == ParkingTripPhase::AtDock);
        assert!(yard.holds(i, dock));
        assert!(yard.check(0));
        yard.tick_until(|y| y.at_kerb(i, 0));
        assert!(!yard.check(0));
        assert_eq!(yard.status(0), ShipmentStatus::Fulfilled, "{class:?}");
    }
}

// A full load of peat (`ECON-51`) goes by a vehicle type of its own, and in and out of the dock as
// a full load of logs does: the same place at every tick, bit for bit.
#[test]
fn a_peat_load_docks_where_a_log_load_docks() {
    let run = |resource: &str, vehicle_type: u8| {
        let mut yard = yard(0);
        publish_drive_through_deep(&mut yard, 1, 60.0);
        open_to_combinations(&mut yard, 1);
        let i = yard.dispatch_load(0, 0, CarrierClass::Combination, resource, 40_000.0);
        assert_eq!(yard.agents.agents.vehicle_type[i], vehicle_type);
        assert_eq!(yard.agents.combinations, 1);
        let mut way = Vec::new();
        let mut drive = |yard: &mut Yard, done: &dyn Fn(&Yard) -> bool| {
            yard.tick_until(|y| {
                way.push((at(y, i).x.to_bits(), at(y, i).y.to_bits(), y.phase(i)));
                done(y)
            });
        };
        let dock = yard.dock(0);
        drive(&mut yard, &|y| y.phase(i) == ParkingTripPhase::AtDock);
        assert!(yard.holds(i, dock));
        // The grocery buys neither, so what it unloads is food.
        let shipment = &mut yard.shipments.shipments[0];
        assert_eq!(shipment.amount, 40_000.0);
        let catalog = load_runtime_economy_catalog().unwrap();
        shipment.resource_runtime_id = catalog.resource_runtime_id_for_id(PACKAGED_FOOD).unwrap();
        shipment.amount = 40.0;
        assert!(yard.check(0));
        drive(&mut yard, &|y| y.at_kerb(i, 0));
        assert!(!yard.check(0));
        assert_eq!(yard.status(0), ShipmentStatus::Fulfilled, "{resource}");
        way
    };
    assert!(run("logs", VEHICLE_FREIGHT_COMBINATION) == run("peat", VEHICLE_FREIGHT_BULK_COMBINATION));
}

// Behind a held dock whose way in is 80 m long, two combinations wait on it 26 m apart, the third
// at the kerb; a truck behind them keeps the same spacing. They dock in the order they came.
// Equal on 1 and 3 workers.
#[test]
fn combinations_wait_26_metres_apart_on_the_way_in_and_at_the_kerb() {
    let run = |workers: usize| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(workers).build().unwrap();
        pool.install(|| {
            let mut yard = yard(0);
            publish_drive_through_deep(&mut yard, 1, 80.0);
            open_to_combinations(&mut yard, 1);
            let dock = yard.dock(0);
            let stop = yard.parking.dock_route(dock).unwrap()[3];
            let stop = Vector2::new(stop[0], stop[1]);
            let first = combination(&mut yard, 0);
            yard.tick_until(|y| y.phase(first) == ParkingTripPhase::AtDock);
            let mut line = Vec::new();
            for (id, back) in [(1, 1.0), (2, 2.0)] {
                let i = combination(&mut yard, id);
                let place = stop - Vector2::new(0.0, back * SPACING);
                yard.tick_until(|y| at(y, i).distance_to(place) < 0.05);
                assert!(!yard.holds(i, dock));
                line.push(i);
            }
            for (id, slot, class) in [(3, 0, CarrierClass::Combination), (4, 1, CarrierClass::Truck)] {
                let i = yard.dispatch_as(id, 0, class);
                let place = line_place(&yard, 1, slot);
                yard.tick_until(|y| {
                    y.phase(i) == ParkingTripPhase::AtKerb && at(y, i).distance_to(place) < 0.05
                });
                line.push(i);
            }
            let gap = at(&yard, line[2]).distance_to(at(&yard, line[3]));
            assert!((gap - SPACING).abs() < 0.1, "{gap}");
            let mut trace = Vec::new();
            assert!(yard.check(0));
            for (k, id) in [(0, 1), (1, 2), (2, 3), (3, 4)] {
                yard.tick_until(|y| {
                    let a = &y.agents.agents;
                    trace.extend(line.iter().map(|&j| {
                        (a.pos_x[j].to_bits(), a.pos_y[j].to_bits(), format!("{:?}", a.parking_trip[j]))
                    }));
                    for &later in &line[k + 1..] {
                        assert!(!y.holds(later, dock), "out of its turn");
                    }
                    y.phase(line[k]) == ParkingTripPhase::AtDock
                });
                assert!(yard.check(id));
            }
            trace
        })
    };
    assert_eq!(run(1), run(3));
}

// A mixed yard, one truck dock and one combination dock, both held, a combination first in the
// kerb line and a truck behind it: the truck dock comes free and neither takes it, for the truck
// would have to pass the combination; then the combination dock does, and both go in.
#[test]
fn a_truck_waits_behind_a_combination_at_the_kerb() {
    let mut yard = yard(2);
    let handle = yard.allocator.building_handles.handle(1).to_bits();
    yard.parking.set_dock_classes(handle, |anchor| anchor == 1);
    yard.allocator.freight_gates.get_mut(&handle).unwrap().combination = true;
    let (truck_dock, long_dock) = (yard.dock(0), yard.dock(1));
    let in_truck_dock = yard.dispatch(0);
    yard.tick_until(|y| y.phase(in_truck_dock) == ParkingTripPhase::AtDock);
    let in_long_dock = yard.dispatch(1);
    yard.tick_until(|y| y.phase(in_long_dock) == ParkingTripPhase::AtDock);
    assert!(yard.holds(in_truck_dock, truck_dock) && yard.holds(in_long_dock, long_dock));
    let long = combination(&mut yard, 2);
    yard.tick_until(|y| at(y, long).distance_to(line_place(y, 1, 0)) < 0.05);
    let truck = yard.dispatch(3);
    yard.tick_until(|y| at(y, truck).distance_to(line_place(y, 1, 1)) < 0.05);
    assert!(yard.check(0));
    // Nor does a truck that comes along the road meanwhile: it joins the line's end.
    let late = yard.dispatch(4);
    yard.tick_until(|y| {
        assert_eq!(y.phase(long), ParkingTripPhase::AtKerb);
        assert_eq!(y.phase(truck), ParkingTripPhase::AtKerb);
        at(y, late).distance_to(line_place(y, 1, 2)) < 0.05
    });
    assert!(yard.check(1));
    yard.tick_until(|y| y.phase(long) == ParkingTripPhase::AtDock);
    assert!(yard.holds(long, long_dock));
    yard.tick_until(|y| y.phase(truck) == ParkingTripPhase::AtDock);
    assert!(yard.holds(truck, truck_dock));
}
