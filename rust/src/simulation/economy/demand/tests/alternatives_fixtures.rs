// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `alternatives` that other test modules use too.

use crate::simulation::buildings::allocator::{
    Building, BuildingAllocator, BuildingSiteEnvironment, LandId,
};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::economy::definitions::fixture_economy_catalog as load_runtime_economy_catalog;
use crate::simulation::economy::demand::actions::DemandSpawnAction;
use crate::simulation::economy::demand::fixtures::free_land;
use crate::simulation::economy::demand::system::DemandSystem;
use crate::simulation::economy::demand::tests::{
    building, graph_with_connected_border, housed_household, parcel_run, parcel_run_both_sides,
    register_test_asset,
};
use crate::simulation::economy::fiscal::CityFiscalPolicy;
use crate::simulation::economy::households::HouseholdSystem;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::parcels::book::ParcelBook;
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::zoning::{ZoneType, ZoningProfileRegistry};
use std::sync::Arc;

// `two_lots` on parcels (round p12-P1-2): `parcel_run`'s two free parcels; industry, which
// cuts one parcel a side of the test street, has both sides zoned.
pub(super) fn two_parcels(graph: &RegionGraph, zone: ZoneType) -> (Arc<ZoningProfileRegistry>, ParcelBook) {
    // the street's one industrial parcel a side: the other side too
    let (profiles, book) = if zone == ZoneType::Industrial {
        parcel_run_both_sides(graph, zone)
    } else {
        parcel_run(graph, zone)
    };
    assert_eq!(free_land(&book, zone).len(), 2);
    (profiles, book)
}

// A town of 1,000 residents, every adult employed, with groceries `stores` standing and free shop
// lots, planned for an hour on its live books: the groceries selected, whether a queued one gets
// its permit, and the lots refused for workers.
pub(super) fn grocery_without_workers(stores: Vec<Building>) -> (usize, bool, usize) {
    use crate::simulation::economy::logistics::ShipmentSystem;
    use crate::simulation::network::TransitNetwork;
    load_runtime_economy_catalog().unwrap();
    let mut demand = DemandSystem::new();
    let policy = CityFiscalPolicy::from_runtime_tuning(&demand.runtime_tuning);
    let mut graph = graph_with_connected_border();
    let (profiles, book) = two_parcels(&graph, ZoneType::Commercial);
    let mut network = TransitNetwork::new();
    network.lane_system.rebuild(&mut graph);
    network.rebuild_cch_and_check(&graph);
    let mut allocator = BuildingAllocator::new();
    let home = register_test_asset(&mut allocator, "employed_home", ZoneType::Residential);
    let grocery = register_test_asset(&mut allocator, "next_grocery", ZoneType::Commercial);
    let homes = building(ZoneType::Residential, 0.0, 1, 0, home);
    for (index, mut site) in std::iter::once(homes).chain(stores).enumerate() {
        if index > 0 {
            site.asset_id = grocery.clone();
            site.operating_budget = 100_000.0;
        }
        site.center_x = 5.0 + index as f32 * 15.0;
        site.center_y = 20.0;
        site.frontage_t = site.center_x / 50.0;
        site.parcel_id = LandId::from_raw(10_000 + index as u64);
        site.cell_x = 100 + 2 * index;
        allocator.buildings.push(site);
    }
    // No free home: nobody arrives to work.
    allocator.buildings[0].occupancy = allocator.household_capacity(0);
    allocator.rebuild_zone_index();
    allocator.rebuild_entrance_cache(&graph, &network.lane_system);
    allocator.prepare_building_site_query_index(5.0);
    let mut family = housed_household(0, 1_000, 1_000_000.0, 10.0);
    family.employed_adults = 1_000;
    family.gross_daily_wages = 100_000.0;
    let mut households = HouseholdSystem::new();
    households.households.push(family);
    let mut logistics = ShipmentSystem::new();
    demand.publish_census_if_stale_for_test(
        &allocator, &mut households, &network, &graph, &mut logistics, &policy, 100_000.0, 420,
    );
    let terrain = TerrainSystem::new(4, 4);
    let mut surface = RoadbedSystem::new(512.0);
    surface.compile_dirty(&graph);
    demand.run_planning_hour_for_test(
        &allocator,
        &mut households,
        &graph,
        WorldConfig::default().zone_cell_m,
        &profiles,
        100_000.0,
        &policy,
        &network,
        &mut logistics,
        BuildingSiteEnvironment {
            road_surface: &surface,
            terrain: &terrain,
            parcels: Some(&book),
        },
        420,
    );
    let selected = demand.building_actions.commercial.spawns.len();
    let refused = demand.last_building_action_diagnostics.commercial.spawn_rejected_workforce;
    let action = DemandSpawnAction {
        parcel_id: free_land(&book, ZoneType::Commercial)[0],
        asset_id: grocery,
    };
    let permits = demand.permits_for_test(
        &[(ZoneType::Commercial, &action)],
        &allocator, &mut households, &profiles, Some(&book), &graph, &network, &mut logistics,
        &policy, 100_000.0, 420,
    );
    (selected, permits[0].is_some(), refused)
}
