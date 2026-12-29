// SPDX-License-Identifier: GPL-3.0-or-later

//! Startup demand family and variant selection tests.

use crate::simulation::core::config::WorldConfig;
use crate::simulation::buildings::allocator::placement::stable_parcel_selection_hash;
use super::support::*;
use super::*;

// The pioneer house of the startup demand on parcels (`PARCEL-12`, round p12-P1-4): houses on
// both sides of the street's first 45 m and shops past 55 m, zoned with Street strokes; the hour's
// plan on the book, its spawns placed as the game places a queued spawn on parcels. Returns the
// house's asset, its zone profile, and the free parcel's key and generation its spawn named: the
// selection hash's land on parcels (growth's `spawn_selection_key` over the key the scan reads).
fn startup_residential_selection(mut allocator: BuildingAllocator) -> (String, u16, u64, u32) {
    use crate::simulation::economy::demand::DemandSystem;
    use crate::simulation::economy::demand::fixtures::{parcel_book, run_hourly_pass_on};
    let shop = register_test_asset(&mut allocator, "base", "b.com.shop", ZoneClass::Commercial);
    give_structure_box(&mut allocator, &shop);

    let map_cfg = WorldConfig::default();
    let profiles = crate::simulation::zoning::load_builtin_profile_registry().unwrap();
    let mut households = HouseholdSystem::new();
    let mut graph = RegionGraph::new();
    let mut network = TransitNetwork::new();

    network.add_road(
        &mut graph,
        vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)],
        1,
        1,
        crate::simulation::network::types::EdgeClass::Standard,
        map_cfg.zone_cell_m,
        &mut allocator,
    );
    graph.set_node_type(0, crate::simulation::network::types::NodeType::Border);
    let mut book = parcel_book(&graph);
    zone_both_sides(&mut book, 0.0, 45.0, ZoneType::Residential);
    zone_both_sides(&mut book, 55.0, 100.0, ZoneType::Commercial);

    // Funded construction supplies the housing need. An empty shop cannot promise
    // wages from the spending of households which have not arrived yet.
    let factory_asset = register_test_asset(
        &mut allocator,
        "base",
        "b.ind.factory",
        ZoneClass::Industrial,
    );
    let catalog = crate::simulation::economy::definitions::load_runtime_economy_catalog().unwrap();
    let tuning = crate::simulation::economy::definitions::load_runtime_economy_tuning().unwrap();
    let profile = catalog.profile_for_id("food_processor_basic").unwrap();
    let mut factory = indexed_test_building(factory_asset, ZoneType::Industrial, 0);
    factory.center_x = 90.0;
    factory.center_y = -20.0;
    factory.economy_profile_runtime_id = profile.runtime_id;
    factory.operating_budget =
        profile.zoned_startup_budget(&catalog, tuning.owa_import_price_multiplier);
    factory.construction_total_hours = 12;
    factory.set_construction_hours_left(12);
    allocator.buildings.push(factory);
    allocator.rebuild_zone_index();

    let mut demand = DemandSystem::new();
    for _ in 0..24 {
        run_hourly_pass_on(
            &mut demand,
            &allocator,
            &mut households,
            (&graph, &profiles, &book),
            1_000.0,
        );
        for action in demand.building_actions.residential.spawns.clone() {
            let LandKind::Free(key) = action.parcel_id.kind() else {
                panic!("a spawn on parcels names a free parcel: {action:?}");
            };
            if let Ok(index) = spawn_on_free_parcel(
                &mut allocator,
                &mut book,
                map_cfg.zone_cell_m,
                &profiles,
                &mut network,
                &graph,
                ZoneType::Residential,
                action.parcel_id,
                &action.asset_id,
            ) {
                let house = &allocator.buildings[index];
                assert_eq!(house.asset_id, action.asset_id);
                return (
                    house.asset_id.clone(),
                    house.zone_profile_runtime_id,
                    key,
                    house.build_generation,
                );
            }
        }
    }
    panic!("pioneer demand should place a residential building");
}

#[test]
fn test_startup_demand_residential_family_selection_uses_parcel_hash_order() {
    let mut allocator = BuildingAllocator::new();
    let family_a_id = register_test_asset_with_family(
        &mut allocator,
        "base",
        "b.res.family_a_variant",
        ZoneClass::Residential,
        Some("family_a"),
    );
    let family_b_id = register_test_asset_with_family(
        &mut allocator,
        "base",
        "b.res.family_b_variant",
        ZoneClass::Residential,
        Some("family_b"),
    );
    give_structure_box(&mut allocator, &family_a_id);
    give_structure_box(&mut allocator, &family_b_id);
    let (selected_asset, profile_runtime_id, parcel_id, generation) =
        startup_residential_selection(allocator);
    let expected_asset_id =
        if stable_parcel_selection_hash(profile_runtime_id, parcel_id, generation, "family_a")
            <= stable_parcel_selection_hash(profile_runtime_id, parcel_id, generation, "family_b")
        {
            family_a_id
        } else {
            family_b_id
        };

    assert_eq!(selected_asset, expected_asset_id);
}

#[test]
fn test_startup_demand_residential_variant_selection_uses_parcel_hash_order() {
    let mut allocator = BuildingAllocator::new();
    let variant_a_id = register_test_asset_with_family(
        &mut allocator,
        "base",
        "b.res.shared_family_a",
        ZoneClass::Residential,
        Some("shared_family"),
    );
    let variant_b_id = register_test_asset_with_family(
        &mut allocator,
        "base",
        "b.res.shared_family_b",
        ZoneClass::Residential,
        Some("shared_family"),
    );
    give_structure_box(&mut allocator, &variant_a_id);
    give_structure_box(&mut allocator, &variant_b_id);
    let (selected_asset, profile_runtime_id, parcel_id, generation) =
        startup_residential_selection(allocator);
    let expected_asset_id =
        if stable_parcel_selection_hash(profile_runtime_id, parcel_id, generation, &variant_a_id)
            <= stable_parcel_selection_hash(profile_runtime_id, parcel_id, generation, &variant_b_id)
        {
            variant_a_id
        } else {
            variant_b_id
        };

    assert_eq!(selected_asset, expected_asset_id);
}
