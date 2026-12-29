// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `parking` that other test modules use too.

use crate::assets::asset::ZoneClass;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::agents::data::AgentSystem;
use crate::simulation::economy::agents::tests::support::{
    create_test_building, register_test_asset, setup_straight_road,
};
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::parking::{Bay, ParkingSystem, PlaceSource};
use crate::simulation::zoning::ZoneType;
use godot::prelude::Vector2;

/// Minimal resident/lot fixture shared with the blocked-ring parking integration test.
pub(in crate::simulation::economy::agents) fn fixture() -> (
    AgentSystem,
    ParkingSystem,
    BuildingAllocator,
    TransitNetwork,
    RegionGraph,
) {
    fixture_at(45.0, 455.0, 455.0)
}

pub(super) fn fixture_at(
    home_x: f32,
    work_x: f32,
    driveway_x: f32,
) -> (
    AgentSystem,
    ParkingSystem,
    BuildingAllocator,
    TransitNetwork,
    RegionGraph,
) {
    let (network, graph, _, _) = setup_straight_road();
    let mut allocator = BuildingAllocator::new();
    let home_asset = register_test_asset(&mut allocator, "parking", "home", ZoneClass::Residential);
    let work_asset = register_test_asset(&mut allocator, "parking", "work", ZoneClass::Commercial);
    for (x, asset, zone) in [
        (home_x, home_asset, ZoneType::Residential),
        (work_x, work_asset, ZoneType::Commercial),
    ] {
        let mut b = create_test_building(0, -1);
        b.center_x = x;
        b.center_y = -12.0;
        b.facing_dir = Vector2::new(0.0, -1.0);
        b.asset_id = asset;
        b.zone_type = zone;
        allocator.buildings.push(b);
    }
    allocator
        .building_handles
        .register_appended(allocator.buildings.len());
    allocator.rebuild_entrance_cache(&graph, &network.lane_system);
    let mut parking = ParkingSystem::default();
    for b in 0..2 {
        let e = &allocator.entrances[b];
        let pos = e.door_pos + Vector2::new(5.0, 0.0);
        let curb_x = if b == 1 { driveway_x } else { e.curb_pos.x };
        parking.add_place(
            PlaceSource::Building {
                building: allocator.building_handles.handle(b).to_bits(),
                anchor: 0,
            },
            Bay {
                identity: [0, b as u64],
                position: [pos.x, 0.0, pos.y],
                path: [
                    [curb_x, e.curb_pos.y],
                    [pos.x, e.curb_pos.y],
                    [pos.x, pos.y + 3.0],
                    [pos.x, pos.y],
                ],
                heading: 0.0,
                width: 2.5,
                length: 5.0,
            },
        );
    }
    parking.rebuild_candidates(&[0, 1], &allocator, &network, &graph, None);
    let home = allocator.building_handles.handle(0).to_bits();
    let car = parking.assign_household(
        0,
        crate::simulation::zoning::profiles::ZoneDensity::Low,
        [home_x, -12.0],
    );
    parking.park_new_car(car, home);
    parking.seed_fixture_car(car, home);
    assert!(parking.vehicle_place(car).is_some());
    let mut agents = AgentSystem::new();
    for _ in 0..2 {
        let i = agents.spawn_housed_agent(0, home_x, -12.0);
        agents.agents.parking_trip[i].vehicle = car;
        agents.agents.planned_target_building[i] = 1;
        agents.agents.planned_activity[i] = 1;
    }
    (agents, parking, allocator, network, graph)
}

/// Services only route-buffer preparation events at the next tick boundary of these isolated
/// fixtures, matching SimCore's schedule/retry boundary without constructing a gameplay world.
pub(in crate::simulation::economy::agents) fn prepare_requested_routes(agents: &mut AgentSystem) {
    let requests = std::mem::take(&mut agents.parking_retries);
    for (handle, seconds) in requests {
        assert_eq!(
            seconds, 0,
            "fixture unexpectedly needs a timed route/supply retry"
        );
        let i = agents.resolve_agent(handle).unwrap();
        let trip = agents.parking_trip[i];
        trip.prepare_route_buffer(&mut agents.agents.current_path[i]);
        agents.agents.parking_trip[i].retry_pending = false;
        agents.agents.next_replan_time[i] = 0.0;
        agents.wake_parking_agent(handle);
    }
}
