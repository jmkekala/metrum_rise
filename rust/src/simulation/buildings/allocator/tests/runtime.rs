// SPDX-License-Identifier: GPL-3.0-or-later

//! Runtime accumulator, attachment repair, and allocator maintenance tests.

use super::support::*;
use super::*;

#[test]
fn reset_daily_accumulators_rolls_power_output_for_summaries() {
    let mut allocator = BuildingAllocator::new();
    allocator.buildings.push(Building {
        build_generation: 0,
        center_x: 0.0,
        center_y: 0.0,
        support_height_m: 0.0,
        width_cells: 1,
        depth_cells: 1,
        zone_profile_runtime_id: 0,
        parcel_id: LandId::NONE,
        applicant_seed: 0,
        zone_type: ZoneType::Industrial,
        facing_dir: Vector2::new(0.0, 1.0),
        frontage_t: 0.0,
        side_offset: 0.0,
        front_gap_m: [0.0; 3],
        is_deserted: false,
        budget_distress: false,
        side_road: None,
        plot_choice: None,
        edge_idx: 0,
        side: 1,
        cell_x: 0,
        cell_y: 0,
        occupancy: 0,
        worker_count: 0,
        service_funding_override: -1.0,
        asset_id: "base:power".to_owned(),
        level: 1,
        construction_total_hours: 0,
        construction_complete_slot: 0,
        broken: false,
        economy_profile_runtime_id: 0,
        economy_broken: false,
        resource_inventory: Vec::new(),
        revenue: 0.0,
        operating_budget: 0.0,
        profit_tax_budget_baseline: 0.0,
        last_day_profit: 0.0,
        shipment_cooldown_until_slot: 0,
        daily_owa_input_value: 4.0,
        daily_local_input_value: 3.0,
        daily_city_funded_input_cost: 2.0,
        daily_household_sales_value: 1.0,
        daily_power_service_units: 78.0,
        daily_electricity: Default::default(),
        recent_electricity: Default::default(),
        hourly_economy_activity: 0.0,
        daily_power_served_units: 56.0,
        recent_power_service_units: 0.0,
        recent_power_served_units: 0.0,
        paid_workers_in_window: 0,
        funded_job_capacity: 0,
        unpaid_cash_wages_in_window: 0,
        recent_household_sales_value: 0.0,
        commercial_activity_floor_scale: 0.0,
        service_sales_capacity: 0.0,
        service_sales_profile_runtime_id: 0,
        funded_activity: 0.0,
        work_area_scale: 1.0,
        pending_redevelopment: false,
        rezone_grace_days_remaining: 0,
    });

    allocator.reset_daily_input_accumulators();

    let building = &allocator.buildings[0];
    assert_eq!(building.daily_power_service_units, 0.0);
    assert_eq!(building.recent_power_service_units, 78.0);
    assert_eq!(building.daily_power_served_units, 0.0);
    assert_eq!(building.recent_power_served_units, 56.0);
    assert_eq!(building.daily_city_funded_input_cost, 0.0);
    assert_eq!(building.recent_household_sales_value, 1.0);
}

#[test]
fn test_tick_does_not_auto_spawn_private_buildings_from_zones() {
    use crate::simulation::network::TransitNetwork;
    use crate::simulation::zoning::ZoningSystem;
    use godot::prelude::Vector3;

    let mut allocator = BuildingAllocator::new();
    register_test_asset(
        &mut allocator,
        "base",
        "b.res.house",
        ZoneClass::Residential,
    );

    let map_cfg = WorldConfig::default();
    let mut zoning = ZoningSystem::new(&map_cfg);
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
        &mut zoning,
        &mut allocator,
    );
    // The street's both sides zoned on parcels (`PARCEL-12`, round p12-P1-4): the book holds
    // the land; the allocator's tick reads none of it.
    let mut book = crate::simulation::economy::demand::tests::parcel_book(&graph);
    zone_both_sides(&mut book, 0.0, 100.0, ZoneType::Residential);
    assert!(book.painted_block_count() > 0);

    allocator.maintain(
        1,
        &mut zoning,
        &mut agents,
        &mut households,
        &mut logistics,
        &mut 0.0,
        &mut network,
        &mut graph,
    );

    assert_eq!(
        allocator.buildings.len(),
        0,
        "Zoning alone should not create buildings when the founding prerequisites are incomplete"
    );
}

#[test]
fn repair_road_attachments_reprojects_far_stored_edge() {
    use godot::prelude::Vector3;

    let mut network = TransitNetwork::new();
    let mut graph = RegionGraph::new();
    let config = WorldConfig::default();
    let mut zoning = ZoningSystem::new(&config);
    let mut allocator = BuildingAllocator::new();

    network.add_road(
        &mut graph,
        vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)],
        1,
        1,
        crate::simulation::network::types::EdgeClass::Standard,
        &mut zoning,
        &mut allocator,
    );
    let near_edge = graph.edge_count() - 1;
    network.add_road(
        &mut graph,
        vec![Vector3::new(300.0, 0.0, 0.0), Vector3::new(400.0, 0.0, 0.0)],
        1,
        1,
        crate::simulation::network::types::EdgeClass::Standard,
        &mut zoning,
        &mut allocator,
    );
    let far_edge = graph.edge_count() - 1;

    let zone_cell_m = zoning.config.zone_cell_m;
    let side = -1;
    let depth_cells = 2;
    let frontage_t = 0.5;
    let near_centerline = BuildingAllocator::sample_pos_on_edge(&graph, near_edge, frontage_t);
    let tangent = BuildingAllocator::sample_tangent_on_edge(&graph, near_edge, frontage_t);
    let outward = Vector2::new(tangent.y, -tangent.x).normalized() * side as f32;
    let road_offset = graph.edge(near_edge).width * 0.5 + crate::config::SIDEWALK_WIDTH;
    let frontage_center = near_centerline + outward * road_offset;
    let center = frontage_center + outward * (depth_cells as f32 * zone_cell_m * 0.5);

    allocator.buildings.push(Building {
        build_generation: 0,
        center_x: center.x,
        center_y: center.y,
        support_height_m: 0.0,
        width_cells: 2,
        depth_cells,
        zone_profile_runtime_id: 0,
        parcel_id: LandId::NONE,
        applicant_seed: 0,
        zone_type: ZoneType::Residential,
        facing_dir: -outward,
        frontage_t: 0.5,
        side_offset: graph.edge(far_edge).width * 0.5 + crate::config::SIDEWALK_WIDTH,
        front_gap_m: [0.0; 3],
        is_deserted: false,
        budget_distress: false,
        side_road: None,
        plot_choice: None,
        edge_idx: far_edge,
        side,
        cell_x: 0,
        cell_y: 0,
        occupancy: 0,
        worker_count: 0,
        service_funding_override: -1.0,
        asset_id: "test:repair".to_owned(),
        level: 1,
        construction_total_hours: 0,
        construction_complete_slot: 0,
        broken: false,
        economy_profile_runtime_id: 0,
        economy_broken: false,
        resource_inventory: Vec::new(),
        revenue: 0.0,
        operating_budget: 500.0,
        profit_tax_budget_baseline: 500.0,
        last_day_profit: 0.0,
        shipment_cooldown_until_slot: 0,
        daily_owa_input_value: 0.0,
        daily_local_input_value: 0.0,
        daily_city_funded_input_cost: 0.0,
        daily_household_sales_value: 0.0,
        daily_power_service_units: 0.0,
        daily_electricity: Default::default(),
        recent_electricity: Default::default(),
        hourly_economy_activity: 0.0,
        daily_power_served_units: 0.0,
        recent_power_service_units: 0.0,
        recent_power_served_units: 0.0,
        paid_workers_in_window: 0,
        funded_job_capacity: 0,
        unpaid_cash_wages_in_window: 0,
        recent_household_sales_value: 0.0,
        commercial_activity_floor_scale: 0.0,
        service_sales_capacity: 0.0,
        service_sales_profile_runtime_id: 0,
        funded_activity: 0.0,
        work_area_scale: 1.0,
        pending_redevelopment: false,
        rezone_grace_days_remaining: 0,
    });

    let repaired = allocator.repair_road_attachments_after_topology_edit(&graph, &mut zoning);

    assert_eq!(repaired, 1);
    assert_eq!(allocator.buildings[0].edge_idx, near_edge);
    assert_eq!(allocator.buildings[0].side, side);
    assert!((allocator.buildings[0].frontage_t - frontage_t).abs() <= 0.001);
}

#[test]
fn repair_road_attachments_reprojects_stale_parcel_attachment() {
    use godot::prelude::Vector3;

    let mut network = TransitNetwork::new();
    let mut graph = RegionGraph::new();
    let config = WorldConfig::default();
    let mut zoning = ZoningSystem::new(&config);
    let mut allocator = BuildingAllocator::new();

    network.add_road(
        &mut graph,
        vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)],
        1,
        1,
        crate::simulation::network::types::EdgeClass::Standard,
        &mut zoning,
        &mut allocator,
    );
    let near_edge = graph.edge_count() - 1;
    network.add_road(
        &mut graph,
        vec![Vector3::new(300.0, 0.0, 0.0), Vector3::new(400.0, 0.0, 0.0)],
        1,
        1,
        crate::simulation::network::types::EdgeClass::Standard,
        &mut zoning,
        &mut allocator,
    );
    let far_edge = graph.edge_count() - 1;

    let parcel_id = zoning
        .restore_parcel_from_attachment(77, far_edge, 1, 0.5, 20.0, 20.0, 0, &graph)
        .expect("far test parcel")
        .raw();

    let zone_cell_m = zoning.config.zone_cell_m;
    let side = -1;
    let depth_cells = 2;
    let frontage_t = 0.5;
    let near_centerline = BuildingAllocator::sample_pos_on_edge(&graph, near_edge, frontage_t);
    let tangent = BuildingAllocator::sample_tangent_on_edge(&graph, near_edge, frontage_t);
    let outward = Vector2::new(tangent.y, -tangent.x).normalized() * side as f32;
    let road_offset = graph.edge(near_edge).width * 0.5 + crate::config::SIDEWALK_WIDTH;
    let frontage_center = near_centerline + outward * road_offset;
    let center = frontage_center + outward * (depth_cells as f32 * zone_cell_m * 0.5);

    allocator.buildings.push(Building {
        build_generation: 0,
        center_x: center.x,
        center_y: center.y,
        support_height_m: 0.0,
        width_cells: 2,
        depth_cells,
        zone_profile_runtime_id: 0,
        parcel_id: LandId::from_raw(parcel_id),
        applicant_seed: 0,
        zone_type: ZoneType::Residential,
        facing_dir: -outward,
        frontage_t: 0.5,
        side_offset: graph.edge(far_edge).width * 0.5 + crate::config::SIDEWALK_WIDTH,
        front_gap_m: [0.0; 3],
        is_deserted: false,
        budget_distress: false,
        side_road: None,
        plot_choice: None,
        edge_idx: far_edge,
        side: 1,
        cell_x: 0,
        cell_y: 0,
        occupancy: 0,
        worker_count: 0,
        service_funding_override: -1.0,
        asset_id: "test:parcel_repair".to_owned(),
        level: 1,
        construction_total_hours: 0,
        construction_complete_slot: 0,
        broken: false,
        economy_profile_runtime_id: 0,
        economy_broken: false,
        resource_inventory: Vec::new(),
        revenue: 0.0,
        operating_budget: 500.0,
        profit_tax_budget_baseline: 500.0,
        last_day_profit: 0.0,
        shipment_cooldown_until_slot: 0,
        daily_owa_input_value: 0.0,
        daily_local_input_value: 0.0,
        daily_city_funded_input_cost: 0.0,
        daily_household_sales_value: 0.0,
        daily_power_service_units: 0.0,
        daily_electricity: Default::default(),
        recent_electricity: Default::default(),
        hourly_economy_activity: 0.0,
        daily_power_served_units: 0.0,
        recent_power_service_units: 0.0,
        recent_power_served_units: 0.0,
        paid_workers_in_window: 0,
        funded_job_capacity: 0,
        unpaid_cash_wages_in_window: 0,
        recent_household_sales_value: 0.0,
        commercial_activity_floor_scale: 0.0,
        service_sales_capacity: 0.0,
        service_sales_profile_runtime_id: 0,
        funded_activity: 0.0,
        work_area_scale: 1.0,
        pending_redevelopment: false,
        rezone_grace_days_remaining: 0,
    });
    zoning.restore_parcel_occupancy(parcel_id, 0);

    let repaired = allocator.repair_road_attachments_after_topology_edit(&graph, &mut zoning);

    let repaired_parcel = zoning
        .parcel_by_raw_id(parcel_id)
        .expect("parcel should still exist");
    assert_eq!(repaired, 1);
    assert_eq!(repaired_parcel.edge_idx(), near_edge);
    assert_eq!(repaired_parcel.side(), side);
    assert!((repaired_parcel.frontage_center_t() - frontage_t).abs() <= 0.001);
    assert_eq!(allocator.buildings[0].edge_idx, near_edge);
    assert_eq!(allocator.buildings[0].side, side);
    assert!((allocator.buildings[0].frontage_t - frontage_t).abs() <= 0.001);
}

// Two 100 m roads 4 km apart, each with a building `attached` to the given road (0 or 1).
fn two_distant_roads(attached: [usize; 2]) -> (RegionGraph, ZoningSystem, BuildingAllocator) {
    use godot::prelude::Vector3;

    let mut network = TransitNetwork::new();
    let mut graph = RegionGraph::new();
    let mut zoning = ZoningSystem::new(&WorldConfig::default());
    let mut allocator = BuildingAllocator::new();
    let mut edges = Vec::new();
    for x in [0.0, 4096.0] {
        network.add_road(
            &mut graph,
            vec![Vector3::new(x, 0.0, 0.0), Vector3::new(x + 100.0, 0.0, 0.0)],
            1,
            1,
            crate::simulation::network::types::EdgeClass::Standard,
            &mut zoning,
            &mut allocator,
        );
        edges.push(graph.edge_count() - 1);
    }
    for (idx, x) in [50.0, 4146.0].into_iter().enumerate() {
        let mut building =
            indexed_test_building("test:repair".to_owned(), ZoneType::Residential, idx as i32);
        building.center_x = x;
        building.center_y = -20.0;
        building.parcel_id = LandId::NONE;
        building.edge_idx = edges[attached[idx]];
        allocator.buildings.push(building);
    }
    allocator.rebuild_zone_index();
    (graph, zoning, allocator)
}

// The commit's attachment repair tests the buildings in the chunks its closure reaches, and the
// whole city while the chunk index is stale (`ROAD-68-G` part 9).
#[test]
fn attachment_repair_candidates_follow_the_edited_edges() {
    let (graph, zoning, mut allocator) = two_distant_roads([0, 1]);
    let cell_m = zoning.config.zone_cell_m;
    let closure = std::collections::HashSet::from([0]);
    assert_eq!(
        allocator.attachment_repair_candidates(&graph, &closure, std::iter::empty(), cell_m),
        Some(vec![0])
    );
    assert_eq!(
        allocator.attachment_repair_candidates(&graph, &closure, [1, 7], cell_m),
        Some(vec![0, 1])
    );
    allocator.dirty_index = true;
    assert_eq!(
        allocator.attachment_repair_candidates(&graph, &closure, std::iter::empty(), cell_m),
        None
    );
}

// A building attached to an edited edge far from it is outside the candidates; test builds
// catch it against the whole city's test.
#[test]
#[should_panic(expected = "the attachment repair's candidates hold every building")]
fn attachment_repair_candidates_are_checked_against_the_whole_city() {
    let (graph, mut zoning, mut allocator) = two_distant_roads([0, 0]);
    let closure = std::collections::HashSet::from([0]);
    let candidates = allocator
        .attachment_repair_candidates(&graph, &closure, std::iter::empty(), zoning.config.zone_cell_m)
        .unwrap();
    allocator.repair_road_attachments_that_may_act(&graph, &mut zoning, Some(&candidates), |b| {
        closure.contains(&b.edge_idx)
    });
}

// A split moves the buildings fronting its edge, found in the 512 m chunks within reach of the
// halves (`ROAD-72`), as the whole city's scan finds them, also while the chunk index is stale.
#[test]
fn split_frontages_come_from_the_split_edges_chunks() {
    for stale in [false, true] {
        let (graph, zoning, mut allocator) = two_distant_roads([0, 1]);
        allocator.dirty_index = stale;
        let edge = allocator.buildings[0].edge_idx;
        let far = allocator.buildings[1].frontage_t;
        let mut undo = Vec::new();
        let halves = allocator.migrate_split_frontages(
            &graph,
            [edge, edge],
            usize::MAX,
            [100.0, 100.0],
            zoning.config.zone_cell_m,
            Some(&mut undo),
        );
        assert_eq!(halves, [1, 0], "stale index {stale}");
        assert_eq!(undo.len(), 1);
        assert_eq!(undo[0].0, 0, "only the building fronting the split edge moves");
        assert_eq!(allocator.buildings[1].frontage_t.to_bits(), far.to_bits());
    }
}

// A building attached to the split edge from outside its chunks is not found; test builds
// catch it against the whole city's scan.
#[test]
#[should_panic(expected = "the split's chunk candidates hold every building fronting edge")]
fn split_frontages_are_checked_against_the_whole_city() {
    let (graph, zoning, mut allocator) = two_distant_roads([0, 0]);
    let edge = allocator.buildings[0].edge_idx;
    allocator.migrate_split_frontages(
        &graph,
        [edge, edge],
        usize::MAX,
        [100.0, 100.0],
        zoning.config.zone_cell_m,
        None,
    );
}

#[test]
fn test_allocator_tick_does_not_place_founding_buildings() {
    use crate::simulation::network::TransitNetwork;
    use crate::simulation::zoning::ZoningSystem;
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
    let mut zoning = ZoningSystem::new(&map_cfg);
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
        &mut zoning,
        &mut allocator,
    );
    graph.set_node_type(0, crate::simulation::network::types::NodeType::Border);
    // Houses and shops on parcels (`PARCEL-12`, round p12-P1-4): the book holds the land; the
    // allocator's tick reads none of it.
    let mut book = crate::simulation::economy::demand::tests::parcel_book(&graph);
    zone_both_sides(&mut book, 0.0, 45.0, ZoneType::Residential);
    zone_both_sides(&mut book, 55.0, 100.0, ZoneType::Commercial);
    assert!(book.painted_block_count() > 0);

    allocator.maintain(
        1,
        &mut zoning,
        &mut agents,
        &mut households,
        &mut logistics,
        &mut 0.0,
        &mut network,
        &mut graph,
    );

    assert_eq!(
        allocator.buildings.len(),
        0,
        "allocator maintenance should no longer seed founding buildings on its own"
    );
}
