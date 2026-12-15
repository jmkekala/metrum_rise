// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared allocator fixtures, asset registration, and startup-demand setup.

use super::*;

pub(super) fn zone_bucket(zone: ZoneType) -> usize {
    baseline_private_zone_slot(zone).expect("tests should only query baseline private zones")
}

pub(super) fn flat_test_terrain() -> TerrainSystem {
    TerrainSystem::new(32, 32)
}

/// Creates a completed empty building in the deterministic 16-metre index fixture layout.
pub(crate) fn indexed_test_building(asset_id: String, zone_type: ZoneType, idx: i32) -> Building {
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
        side_road: None,
        plot_choice: None,
        edge_idx: 0,
        side: 1,
        cell_x: idx.max(0) as usize,
        cell_y: 0,
        occupancy: 0,
        worker_count: 0,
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

pub(super) fn compiled_flat_test_terrain(
    network: &mut TransitNetwork,
    graph: &RegionGraph,
) -> TerrainSystem {
    let terrain = flat_test_terrain();
    network.roadbed.compile_dirty(graph);
    terrain
}

pub(super) fn paint_zone_rect(
    zoning: &mut crate::simulation::zoning::ZoningSystem,
    graph: &RegionGraph,
    x0: f32,
    z0: f32,
    x1: f32,
    z1: f32,
    zone: ZoneType,
) {
    let runtime_id = zoning
        .profiles
        .default_runtime_id_for_zone_type(zone)
        .unwrap_or(0);
    let min_x = x0.min(x1);
    let max_x = x0.max(x1);
    let min_z = z0.min(z1);
    let max_z = z0.max(z1);
    let parcel_ids: Vec<u64> = zoning
        .parcels()
        .iter()
        .filter(|parcel| {
            let center = parcel.center();
            center.x >= min_x && center.x <= max_x && center.y >= min_z && center.y <= max_z
        })
        .map(|parcel| parcel.id().raw())
        .collect();
    for parcel_id in parcel_ids {
        if let Some(parcel) = zoning.parcel_by_raw_id_mut(parcel_id) {
            parcel.set_zone_profile_runtime_id(runtime_id);
        }
    }
    for edge_idx in 0..graph.edge_count() {
        let edge = graph.edge(edge_idx);
        if edge.deleted || edge.physical_length < 20.0 || edge.physical_geometry.len() < 2 {
            continue;
        }
        let count = (edge.physical_length / 20.0).floor() as usize;
        for side in [1_i8, -1_i8] {
            for i in 0..count {
                let s_m = (i as f32 + 0.5) * 20.0;
                let t = s_m / edge.physical_length;
                let geometry = crate::simulation::zoning::parcels::geometry_from_attachment(
                    graph, edge_idx, side, t, 20.0, 30.0,
                );
                let center = geometry.center;
                if center.x < min_x || center.x > max_x || center.y < min_z || center.y > max_z {
                    continue;
                }
                let _ = zoning.restore_parcel_from_attachment(
                    edge_idx as u64 * 10_000 + side.max(0) as u64 * 1_000 + i as u64 + 1,
                    edge_idx,
                    side,
                    t,
                    20.0,
                    30.0,
                    runtime_id,
                    graph,
                );
            }
        }
    }
}

/// Registers a minimal 1×1 building asset for the given zone type so placement tests pass.
pub(super) fn register_test_asset(
    allocator: &mut BuildingAllocator,
    pack_id: &str,
    asset_id: &str,
    zone: ZoneClass,
) -> String {
    register_test_asset_with_family(allocator, pack_id, asset_id, zone, None)
}

pub(super) fn register_test_asset_with_family(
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

// Gives the registered asset `qualified_id` (`pack:asset`) the 6 m x 8 m structure box behind
// its door that the demand tests' assets have (`PARCEL-12`, round p12-P1-2): without one no land
// use's recipe makes its plots and no parcel offers it (round p12-P1-4).
pub(super) fn give_structure_box(allocator: &mut BuildingAllocator, qualified_id: &str) {
    let (pack_id, _) = qualified_id.split_once(':').expect("a qualified asset id");
    let mut manifest = allocator.registry.get(qualified_id).unwrap().manifest.clone();
    manifest.mesh_parts = vec![MeshPart {
        imported_bounds: Some([[-3.0, 0.0, -7.5], [3.0, 6.0, 0.5]]),
        ..MeshPart::single_lod0("main", "lod0.glb")
    }];
    allocator.registry.register(pack_id, manifest, String::new());
}

// Places `asset_id` of `zone_type` on the free parcel `land` of `book` as the game places a
// queued spawn on parcels (`execute_single_demand_spawn_action` with the book), on flat ground;
// the new building's index (round p12-P1-4).
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_on_free_parcel(
    allocator: &mut BuildingAllocator,
    book: &mut crate::simulation::parcels::book::ParcelBook,
    zoning: &mut crate::simulation::zoning::ZoningSystem,
    network: &mut TransitNetwork,
    graph: &RegionGraph,
    zone_type: ZoneType,
    land: LandId,
    asset_id: &str,
) -> Result<usize, String> {
    use crate::simulation::economy::demand::{DemandSpawnAction, DemandSystem};
    let demand = DemandSystem::new();
    let terrain = compiled_flat_test_terrain(network, graph);
    let action = DemandSpawnAction {
        parcel_id: land,
        asset_id: asset_id.to_owned(),
    };
    let execution = allocator.execute_single_demand_spawn_action(
        zone_type,
        &action,
        None,
        Some(book),
        zoning,
        graph,
        &network.lane_system,
        &network.roadbed,
        &terrain,
        demand.runtime_catalog(),
        demand.runtime_tuning(),
    );
    let of_use = match zone_type {
        ZoneType::Commercial => execution.commercial,
        ZoneType::Industrial => execution.industrial,
        _ => execution.residential,
    };
    match of_use.spawn_executed {
        1 => Ok(allocator.buildings.len() - 1),
        _ => Err(format!("{:?}", of_use.spawn_rejections)),
    }
}

// A Street stroke of `zone`'s low land use on both sides of a test street laid along +x from
// the origin, between `x0` and `x1` metres (`zone_stretch_in` 20 m off the centre line on each
// side): the parcels' twin of `paint_zone_rect` over a rectangle that holds both sides of that
// stretch (round p12-P1-4).
pub(super) fn zone_both_sides(
    book: &mut crate::simulation::parcels::book::ParcelBook,
    x0: f32,
    x1: f32,
    zone: ZoneType,
) {
    use crate::simulation::economy::demand::tests::zone_stretch_in;
    let mm = |m: f32| (m * 1000.0).round() as i64;
    for z in [-20_000, 20_000] {
        zone_stretch_in(book, [mm(x0), z], [mm(x1), z], zone);
    }
}
