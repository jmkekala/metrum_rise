// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests that maintenance places no buildings of its own.

use super::support::*;
use super::*;

#[test]
fn test_tick_does_not_auto_spawn_private_buildings_from_zones() {
    use crate::simulation::network::TransitNetwork;
    use godot::prelude::Vector3;

    let mut allocator = BuildingAllocator::new();
    register_test_asset(
        &mut allocator,
        "base",
        "b.res.house",
        ZoneClass::Residential,
    );

    let map_cfg = WorldConfig::default();
    let profiles = crate::simulation::zoning::load_builtin_profile_registry().unwrap();
    let mut agents = AgentSystem::new();
    let mut households = HouseholdSystem::new();
    let mut network = TransitNetwork::new();
    let mut logistics = ShipmentSystem::new();
    let mut graph = RegionGraph::new();

    network.add_road(
        &mut graph,
        vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)],
        1,
        1,
        crate::simulation::network::types::EdgeClass::Standard,
        map_cfg.zone_cell_m,
        &mut allocator,
    );
    // The street's both sides zoned on parcels (`PARCEL-12`, round p12-P1-4): the book holds
    // the land; the allocator's tick reads none of it.
    let mut book = crate::simulation::economy::demand::fixtures::parcel_book(&graph);
    zone_both_sides(&mut book, 0.0, 100.0, ZoneType::Residential);
    assert!(book.painted_block_count() > 0);

    allocator.maintain(
        1,
        map_cfg.zone_cell_m,
        &profiles,
        &mut agents,
        &mut households,
        &mut logistics,
        &mut 0.0,
        &mut network,
        &mut graph,
        1,
    );

    assert_eq!(
        allocator.buildings.len(),
        0,
        "Zoning alone should not create buildings when the founding prerequisites are incomplete"
    );
}

#[test]
fn test_allocator_tick_does_not_place_founding_buildings() {
    use crate::simulation::network::TransitNetwork;
    use godot::prelude::Vector3;

    let mut allocator = BuildingAllocator::new();
    register_test_asset(
        &mut allocator,
        "base",
        "b.res.house",
        ZoneClass::Residential,
    );
    register_test_asset(&mut allocator, "base", "b.com.shop", ZoneClass::Commercial);
    let map_cfg = WorldConfig::default();
    let profiles = crate::simulation::zoning::load_builtin_profile_registry().unwrap();
    let mut agents = AgentSystem::new();
    let mut households = HouseholdSystem::new();
    let mut logistics = ShipmentSystem::new();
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
    // Houses and shops on parcels (`PARCEL-12`, round p12-P1-4): the book holds the land; the
    // allocator's tick reads none of it.
    let mut book = crate::simulation::economy::demand::fixtures::parcel_book(&graph);
    zone_both_sides(&mut book, 0.0, 45.0, ZoneType::Residential);
    zone_both_sides(&mut book, 55.0, 100.0, ZoneType::Commercial);
    assert!(book.painted_block_count() > 0);

    allocator.maintain(
        1,
        map_cfg.zone_cell_m,
        &profiles,
        &mut agents,
        &mut households,
        &mut logistics,
        &mut 0.0,
        &mut network,
        &mut graph,
        1,
    );

    assert_eq!(
        allocator.buildings.len(),
        0,
        "allocator maintenance should no longer seed founding buildings on its own"
    );
}
