// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared allocator fixtures, asset registration, and startup-demand setup.

use super::*;

#[cfg(test)]
pub(super) fn zone_bucket(zone: ZoneType) -> usize {
    baseline_private_zone_slot(zone).expect("tests should only query baseline private zones")
}

#[cfg(any(test, feature = "test-support"))]
pub(super) fn flat_test_terrain() -> TerrainSystem {
    TerrainSystem::new(32, 32)
}

/// Creates a completed empty building in the deterministic 16-metre index fixture layout.
pub fn indexed_test_building(asset_id: String, zone_type: ZoneType, idx: i32) -> Building {
    Building {
        build_generation: 0,
        center_x: idx as f32 * 16.0,
        center_y: 0.0,
        support_height_m: 0.0,
        width_cells: 3,
        depth_cells: 3,
        zone_profile_runtime_id: 0,
        parcel_id: LandId::from_raw(idx.max(0) as u64),
        applicant_seed: 0,
        zone_type,
        facing_dir: Vector2::new(0.0, 1.0),
        frontage_t: 0.5,
        side_offset: 0.0,
        front_gap_m: [0.0; 3],
        is_deserted: false,
        budget_distress: false,
        plot_choice: None,
        edge_idx: 0,
        side: 1,
        cell_x: idx.max(0) as usize,
        cell_y: 0,
        occupancy: 0,
        worker_count: 0,
        schooled_workers: [0; 2],
        ill_workers: 0,
        enrolled: 0,
        patients: 0,
        service_funding_override: -1.0,
        asset_id,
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
        daily_activity_hours: 0.0,
        recent_activity: 0.0,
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
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn compiled_flat_test_terrain(
    network: &mut TransitNetwork,
    graph: &RegionGraph,
) -> TerrainSystem {
    let terrain = flat_test_terrain();
    network.roadbed.compile_dirty(graph);
    terrain
}

/// Registers a minimal 1×1 building asset for the given zone type so placement tests pass.
pub fn register_test_asset(
    allocator: &mut BuildingAllocator,
    pack_id: &str,
    asset_id: &str,
    zone: ZoneClass,
) -> String {
    register_test_asset_with_family(allocator, pack_id, asset_id, zone, None)
}

pub fn register_test_asset_with_family(
    allocator: &mut BuildingAllocator,
    pack_id: &str,
    asset_id: &str,
    zone: ZoneClass,
    asset_set: Option<&str>,
) -> String {
    register_test_asset_with_family_level(allocator, pack_id, asset_id, zone, asset_set, 1)
}

pub(super) fn register_test_asset_with_family_level(
    allocator: &mut BuildingAllocator,
    pack_id: &str,
    asset_id: &str,
    zone: ZoneClass,
    asset_set: Option<&str>,
    level: u8,
) -> String {
    let (household_capacity, worker_capacity) = match zone {
        ZoneClass::Residential => (Some(6), None),
        ZoneClass::Commercial | ZoneClass::Industrial | ZoneClass::Office => (None, Some(4)),
        ZoneClass::Mixed => (Some(4), Some(2)),
    };
    let manifest = AssetManifest {
        asset_id: asset_id.to_owned(),
        display_name: "Test".to_owned(),
        asset_set: asset_set.map(str::to_owned),
        tags: vec![],
        thumbnail: None,
        icon: None,
        lods: vec![],
        mesh_parts: vec![MeshPart::single_lod0("main", "lod0.glb")],
        anchors: vec![Anchor {
            anchor_type: AnchorType::Entrance,
            name: "main".to_owned(),
            position: [0.0, 0.0, 0.5],
            forward: [0.0, 0.0, 1.0],
            width_m: None,
            length_m: None,
            vehicle_class: None,
            exit: None,
            route_in: Vec::new(),
            route_out: Vec::new(),
            stand: None,
            street: None,
            steps: Vec::new(),
        }],
        site_surfaces: vec![],
        building: Some(BuildingData {
            window_brightness: 3.0,
            appearance: None,
            flat_size_m2: if matches!(zone, ZoneClass::Residential | ZoneClass::Mixed) {
                Some(80.0)
            } else {
                None
            },
            placement_mode: PlacementMode::ZonedPrivate,
            zone_type: Some(zone),
            density: Some("low".to_owned()),
            lot_width_cells: 1,
            lot_depth_cells: 1,
            frontage_forward: None,
            min_zone_width_cells: None,
            min_zone_depth_cells: None,
            level,
            household_capacity,
            worker_capacity,
            service_class: None,
            economy_profile: match zone {
                ZoneClass::Commercial => Some("grocery_basic".to_owned()),
                ZoneClass::Industrial => Some("food_processor_basic".to_owned()),
                _ => None,
            },
            extractor: None,
            field: None,
            yard_hedge: None,
            yard_planting: Vec::new(),
            private_business: false,
            yard_set: None,
            grave_beds: Vec::new(),
            pile_bed: None,
            pull_over: None,
            corner_side: None,
        }),
        prop: None,
        vehicle: None,
        character: None,
    };
    allocator
        .registry
        .register(pack_id, manifest, String::new());
    format!("{pack_id}:{asset_id}")
}

#[cfg(test)]
pub(super) fn register_test_power_service_asset(
    allocator: &mut BuildingAllocator,
    pack_id: &str,
    asset_id: &str,
) -> String {
    let manifest = AssetManifest {
        asset_id: asset_id.to_owned(),
        display_name: "Test Power Service".to_owned(),
        asset_set: None,
        tags: vec![],
        thumbnail: None,
        icon: None,
        lods: vec![],
        mesh_parts: vec![MeshPart::single_lod0("main", "lod0.glb")],
        anchors: vec![Anchor {
            anchor_type: AnchorType::Entrance,
            name: "main".to_owned(),
            position: [0.0, 0.0, 0.5],
            forward: [0.0, 0.0, 1.0],
            width_m: None,
            length_m: None,
            vehicle_class: None,
            exit: None,
            route_in: Vec::new(),
            route_out: Vec::new(),
            stand: None,
            street: None,
            steps: Vec::new(),
        }],
        site_surfaces: vec![],
        building: Some(BuildingData {
            window_brightness: 3.0,
            appearance: None,
            flat_size_m2: None,
            placement_mode: PlacementMode::Explicit,
            zone_type: None,
            density: None,
            lot_width_cells: 2,
            lot_depth_cells: 2,
            frontage_forward: None,
            min_zone_width_cells: None,
            min_zone_depth_cells: None,
            level: 1,
            household_capacity: None,
            worker_capacity: Some(20),
            service_class: Some("power".to_owned()),
            economy_profile: Some("power_plant_basic".to_owned()),
            extractor: None,
            field: None,
            yard_hedge: None,
            yard_planting: Vec::new(),
            private_business: false,
            yard_set: None,
            grave_beds: Vec::new(),
            pile_bed: None,
            pull_over: None,
            corner_side: None,
        }),
        prop: None,
        vehicle: None,
        character: None,
    };
    allocator
        .registry
        .register(pack_id, manifest, String::new());
    format!("{pack_id}:{asset_id}")
}

/// Removes building `building_idx` from the allocator alone: a removal while no live store names it.
#[cfg(test)]
pub(crate) fn remove_building(allocator: &mut BuildingAllocator, building_idx: usize) -> bool {
    let Some(started) = allocator.begin_removal(building_idx) else {
        return false;
    };
    allocator.finish_removal(building_idx, started);
    true
}
