// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `replenishment` that other test modules use too.

use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::agents::{AgentHandle, AgentSystem};
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use godot::prelude::Vector2;

// `parking` with one bay five metres beside every building's door.
pub(super) fn door_bays(
    allocator: &mut BuildingAllocator,
    network: &TransitNetwork,
    graph: &RegionGraph,
) -> crate::simulation::parking::ParkingSystem {
    use crate::simulation::parking::{Bay, ParkingSystem, PlaceSource};
    allocator.building_handles.register_appended(allocator.buildings.len());
    let mut parking = ParkingSystem::default();
    for b in 0..allocator.buildings.len() {
        let e = &allocator.entrances[b];
        let pos = e.door_pos + Vector2::new(5.0, 0.0);
        parking.add_place(
            PlaceSource::Building { building: allocator.building_handles.handle(b).to_bits(), anchor: 0 },
            Bay {
                identity: [0, b as u64],
                position: [pos.x, 0.0, pos.y],
                path: [[e.curb_pos.x, e.curb_pos.y], [pos.x, e.curb_pos.y], [pos.x, pos.y + 3.0], [pos.x, pos.y]],
                heading: 0.0,
                width: 2.5,
                length: 5.0,
            },
        );
    }
    let all: Vec<usize> = (0..allocator.buildings.len()).collect();
    parking.rebuild_candidates(&all, allocator, network, graph, None);
    parking
}

// Bays at every door, and one adult living in `home` whose household car stands there.
pub(super) fn one_car_town(
    allocator: &mut BuildingAllocator,
    network: &TransitNetwork,
    graph: &RegionGraph,
    home: usize,
) -> (AgentSystem, crate::simulation::parking::ParkingSystem, Handle<crate::simulation::parking::Vehicle>) {
    let mut parking = door_bays(allocator, network, graph);
    let door = allocator.building_handles.handle(home).to_bits();
    let car = parking.assign_household(0, crate::simulation::zoning::profiles::ZoneDensity::Low, [0.0; 2]);
    parking.park_new_car(car, door);
    parking.seed_fixture_car(car, door);
    let mut agents = AgentSystem::new();
    let agent = agents.spawn_housed_agent(home, 0.0, 0.0);
    agents.parking_trip[agent].vehicle = car;
    (agents, parking, car)
}

// Household car `car` driven by `driver` to the free bay `bay` and left there, still borrowed.
pub(super) fn drive_car(
    parking: &mut crate::simulation::parking::ParkingSystem,
    car: Handle<crate::simulation::parking::Vehicle>,
    driver: AgentHandle,
    bay: Handle<crate::simulation::parking::Place>,
) {
    assert!(parking.reserve_trip(car, driver, bay));
    parking.set_moving(car, true);
    parking.release(car);
    assert!(parking.occupy(car, bay));
    parking.set_moving(car, false);
}
