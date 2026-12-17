// SPDX-License-Identifier: GPL-3.0-or-later

//! Demand spawn, upgrade, and lifecycle action tests.

use crate::simulation::core::config::WorldConfig;
use super::support::*;
use super::*;

#[test]
fn test_demand_building_spawn_plan_executes_from_hourly_budget() {
    use crate::simulation::economy::demand::DemandSystem;
    use godot::prelude::Vector3;

    let mut allocator = BuildingAllocator::new();
    let residential_asset = register_test_asset(
        &mut allocator,
        "base",
        "b.res.house",
        ZoneClass::Residential,
    );
    let employer_asset = register_test_asset(
        &mut allocator,
        "base",
        "b.ind.factory",
        ZoneClass::Industrial,
    );
    let mut employer = indexed_test_building(employer_asset, ZoneType::Industrial, 0);
    employer.center_x = 100.0;
    employer.operating_budget = 10_000.0;
    employer.economy_profile_runtime_id =
        crate::simulation::economy::definitions::load_runtime_economy_catalog()
            .unwrap()
            .profile_for_id("food_processor_basic")
            .unwrap()
            .runtime_id;
    allocator.buildings.push(employer);
    allocator.rebuild_zone_index();
    let zone_config = WorldConfig::default();
    let profiles = crate::simulation::zoning::load_builtin_profile_registry().unwrap();
    let mut graph = RegionGraph::new();
    let mut network = crate::simulation::network::TransitNetwork::new();
    let mut logistics = ShipmentSystem::new();
    let mut households = HouseholdSystem::new();

    network.add_road(
        &mut graph,
        vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(120.0, 0.0, 0.0)],
        1,
        1,
        crate::simulation::network::types::EdgeClass::Standard,
        zone_config.zone_cell_m,
        &mut allocator,
    );
    graph.set_node_type(0, crate::simulation::network::types::NodeType::Border);
    // Houses on both sides of the street's first 80 m, zoned on parcels (`PARCEL-12`, round
    // p12-P1-4); the plan is made on the book and its spawns placed as the game places them.
    give_structure_box(&mut allocator, &residential_asset);
    let mut book = crate::simulation::economy::demand::tests::parcel_book(&graph);
    zone_both_sides(&mut book, 0.0, 80.0, ZoneType::Residential);

    let mut demand = DemandSystem::new();
    network.rebuild_pathing_if_dirty(&mut graph);
    allocator.rebuild_entrance_cache(&graph, &network.lane_system);
    households.job_funding.refresh(
        &allocator,
        &households.households,
        &mut logistics,
        &network,
        &graph,
        demand.runtime_catalog(),
        demand.runtime_tuning(),
        &crate::simulation::economy::fiscal::CityFiscalPolicy::from_runtime_tuning(
            demand.runtime_tuning(),
        ),
        &[],
        100_000.0,
        420,
    );
    for _ in 0..24 {
        crate::simulation::economy::demand::tests::run_hourly_pass_on(
            &mut demand,
            &allocator,
            &mut households,
            (&graph, &profiles, &book),
            1_000.0,
        );
        if !demand.building_actions.residential.spawns.is_empty() {
            break;
        }
    }
    assert!(
        !demand.building_actions.residential.spawns.is_empty(),
        "funded jobs and legal zoning should produce a residential spawn across hourly demand credit"
    );

    for action in demand.building_actions.residential.spawns.clone() {
        let _ = spawn_on_free_parcel(
            &mut allocator,
            &mut book,
            zone_config.zone_cell_m,
            &profiles,
            &mut network,
            &graph,
            ZoneType::Residential,
            action.parcel_id,
            &action.asset_id,
        );
    }

    assert!(
        allocator
            .buildings
            .iter()
            .any(|building| building.asset_id == residential_asset),
        "the demand-owned residential spawn plan should place a real building"
    );
}

#[test]
fn test_commercial_demand_spawn_startup_budget_includes_first_import_cost() {
    use crate::simulation::economy::demand::DemandSystem;
    use godot::prelude::Vector3;

    let mut allocator = BuildingAllocator::new();
    let commercial_asset =
        register_test_asset(&mut allocator, "base", "b.com.shop", ZoneClass::Commercial);
    let zone_config = WorldConfig::default();
    let profiles = crate::simulation::zoning::load_builtin_profile_registry().unwrap();
    let mut graph = RegionGraph::new();
    let mut network = crate::simulation::network::TransitNetwork::new();

    network.add_road(
        &mut graph,
        vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(120.0, 0.0, 0.0)],
        1,
        1,
        crate::simulation::network::types::EdgeClass::Standard,
        zone_config.zone_cell_m,
        &mut allocator,
    );
    // Shops on both sides of the street, zoned on parcels (`PARCEL-12`, round p12-P1-4); the
    // spawn placed as the game places a queued spawn, on the first free parcel that takes it.
    give_structure_box(&mut allocator, &commercial_asset);
    let mut book = crate::simulation::economy::demand::tests::parcel_book(&graph);
    zone_both_sides(&mut book, 0.0, 120.0, ZoneType::Commercial);
    let free = crate::simulation::economy::demand::tests::free_land(&book, ZoneType::Commercial);
    let placed = free.into_iter().find_map(|land| {
        spawn_on_free_parcel(
            &mut allocator,
            &mut book,
            zone_config.zone_cell_m,
            &profiles,
            &mut network,
            &graph,
            ZoneType::Commercial,
            land,
            &commercial_asset,
        )
        .ok()
    });

    let demand = DemandSystem::new();
    let building = &allocator.buildings
        [placed.expect("commercial demand spawn should create a building")];
    let profile = demand
        .runtime_catalog()
        .profile_by_runtime_id(building.economy_profile_runtime_id)
        .expect("spawned commercial building should have a profile");
    let first_import_base_cost = profile
        .inputs
        .iter()
        .map(|port| {
            profile.inventory_target_units_for(port)
                * demand
                    .runtime_catalog()
                    .unit_price_for_resource(port.resource_runtime_id)
                    .expect("input resource should have a unit price")
                * demand.runtime_tuning().owa_import_price_multiplier
        })
        .sum::<f32>();
    assert!(first_import_base_cost > 0.0);
    let expected_startup_budget =
        (profile.worker_capacity as f32 * profile.average_daily_wage() * 7.0
            + first_import_base_cost)
            .max(500.0);
    assert!((building.operating_budget - expected_startup_budget).abs() <= 0.01);
}

#[test]
fn level_change_log_is_bounded_and_never_replays_after_clear() {
    let mut log = LevelChangeLog::default();
    for parcel in 1..=4100 {
        log.record((parcel, 0));
    }
    let (total, keys) = log.since(0);
    let keys: Vec<_> = keys.collect();
    assert_eq!(total, 4100);
    assert_eq!(keys.len(), 4096, "only the newest keys are retained");
    assert_eq!(*keys[0], (5, 0));
    let (_, newest) = log.since(4098);
    assert_eq!(newest.collect::<Vec<_>>(), [&(4099, 0), &(4100, 0)]);
    log.clear();
    assert_eq!(log.since(4100).1.count(), 0);
    log.record((7, 1));
    let (total, keys) = log.since(4100);
    assert_eq!((total, keys.collect::<Vec<_>>()), (4101, vec![&(7, 1)]));
}
