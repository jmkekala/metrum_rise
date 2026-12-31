// SPDX-License-Identifier: GPL-3.0-or-later

//! Simulation snapshot persistence regressions.


use crate::simulation::parcels::{blocks::WorldFrame, book::ParcelBook};
use super::*;
use crate::assets::AssetManifest;
use crate::assets::asset::{BuildingData, MeshPart, PlacementMode, ZoneClass};
use crate::config::DEFAULT_URBAN_ROAD_SPEED_MS;
use crate::simulation::economy::city_books::PendingDemandSpawnAction;
use crate::simulation::economy::city_books::{CityServicePolicy, DailyBudgetLedgerEntry};
use crate::simulation::agriculture::{AgricultureSystem, FieldSite};
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::core::time::TimeSystem;
use crate::simulation::core::weather::WeatherScenario;
use crate::simulation::economy::agents::AgentSystem;
use crate::simulation::economy::agents::{
    ACCESS_PLAN_VALID, AGE_ADULT, MODE_CAR, MODE_WALK, NO_BIRTH_DAY, TRANSIT_NETWORK,
};
use crate::simulation::economy::definitions::load_runtime_economy_catalog;
use crate::simulation::economy::demand::{DemandSpawnAction, DemandSystem};
use crate::simulation::economy::fiscal::CityFiscalPolicy;
use crate::simulation::core::wait_line::WaitLine;
use crate::simulation::economy::graveyards::{Body, BodyFetch, Graveyards, Yard};
use crate::simulation::economy::hospitals::{Hospital, Hospitals, Patient, PatientFetch};
use crate::simulation::economy::households::food_aid::HouseholdFoodAid;
use crate::simulation::economy::households::happiness::HouseholdHappiness;
use crate::simulation::economy::households::{
    DestinationRoll, Household, HouseholdSystem, JobBoardRoll, REPLENISHMENT_SHOPPING_TO_STORE,
    SavedDestinationRoll, SavedDestinationSweep, SavedJobBoard, SavedJobBoardSweep,
};
use crate::simulation::economy::logistics::{
    CarrierClass, FreightRequest, FreightRequestFailure, FreightRequestKey, FreightRequestKind,
    SavedSupplierRoll, SavedSupplierSweep, Shipment, ShipmentEndpoint, ShipmentStatus,
    ShipmentSystem, SupplierRoll,
};
use crate::simulation::extraction::{ExtractorSite, ResourceExtractionSystem};
use crate::simulation::grid::noise::NoiseSystem;
use crate::simulation::grid::pollution::PollutionSystem;
use crate::simulation::grid::sweep::{EnvironmentSweep, SweepCapacities};
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::{Edge, RegionGraph};
use crate::simulation::network::types::{
    EdgeClass, NodeType, TransitFlags, TransitType, VehicleFrontageAccess,
};
use crate::simulation::resources::{COAL_RESOURCE_ID, DepositKind, ResourceDepositSystem};
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::vegetation::VegetationConfig;
use crate::simulation::vegetation::edits::{
    AuthoredPlant, VARIANT_FROM_SEED, VegetationCell, VegetationEdits, VegetationLayer,
};
use crate::simulation::water::WaterSystem;
use crate::simulation::zoning::{ZoneType};
use godot::prelude::{Vector2, Vector3};
use std::collections::VecDeque;
use std::fs;
use crate::simulation::buildings::allocator::LandId;

fn temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "metrum_rise_{name}_{}_{}.sqlite",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

// The Load list's verdict (`UI-16`) is the load's outcome, with the load's message.
fn listing_agrees(
    path: &Path,
    registry: &crate::assets::AssetRegistry,
    expected: Option<RefusalKind>,
    case: &str,
) {
    let listed = check_save(path);
    let loaded = load_from_sqlite(path, registry);
    assert_eq!(listed.as_ref().err().map(|r| r.kind), expected, "{case}");
    assert_eq!(
        listed.err().map(|r| r.message),
        loaded.err().map(|e| e.to_string()),
        "{case}"
    );
}

fn register_test_asset(
    allocator: &mut BuildingAllocator,
    pack_id: &str,
    asset_id: &str,
    zone: ZoneClass,
) -> String {
    let (household_capacity, worker_capacity) = match zone {
        ZoneClass::Residential => (Some(6), None),
        ZoneClass::Commercial | ZoneClass::Industrial | ZoneClass::Office => (None, Some(4)),
        ZoneClass::Mixed => (Some(4), Some(2)),
    };
    allocator.registry.register(
        pack_id,
        AssetManifest {
            asset_id: asset_id.to_owned(),
            display_name: "Test".to_owned(),
            asset_set: None,
            tags: vec![],
            thumbnail: None,
            icon: None,
            lods: vec![],
            mesh_parts: vec![MeshPart::single_lod0("main", "lod0.glb")],
            anchors: vec![],
            site_surfaces: vec![],
            building: Some(BuildingData {
                window_brightness: 3.0,
                appearance: None,
                flat_size_m2: None,
                placement_mode: PlacementMode::ZonedPrivate,
                zone_type: Some(zone),
                density: Some("low".to_owned()),
                lot_width_cells: 3,
                lot_depth_cells: 3,
                frontage_forward: None,
                min_zone_width_cells: None,
                min_zone_depth_cells: None,
                level: 1,
                household_capacity,
                worker_capacity,
                service_class: None,
                economy_profile: None,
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
        },
        String::new(),
    );
    format!("{pack_id}:{asset_id}")
}

#[test]
fn loaded_runtime_preserves_saved_road_grade() {
    let config = WorldConfig::new(256.0, 256.0, 10.0, 10.0);
    let mut graph = RegionGraph::new();
    let points = vec![Vector3::new(-40.0, 1.0, 0.0), Vector3::new(40.0, 3.0, 0.0)];
    let start = graph.add_node(points[0], NodeType::Junction);
    let end = graph.add_node(points[1], NodeType::Junction);
    let length = points[0].distance_to(points[1]);
    let edge_idx = graph.add_edge(Edge {
        sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
        parking: Default::default(),
        start_node: start,
        end_node: end,
        primary_type: TransitType::Road,
        allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
        class: EdgeClass::Standard,
        width: 7.0,
        fwd_lanes: 1,
        bkw_lanes: 1,
        speed_limit: DEFAULT_URBAN_ROAD_SPEED_MS,
        base_cost: length / DEFAULT_URBAN_ROAD_SPEED_MS,
        physical_length: length,
        start_clip: 0.0,
        end_clip: 0.0,
        geometry: points.clone(),
        physical_geometry: points.clone(),
        deleted: false,
        no_building_spawn: false,
        no_street_lights: false,
        gravel: false,
        vehicle_frontage_access: VehicleFrontageAccess::BothSides,
        median: None,
        pocket: None,
        sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
        roundabout: None,
    });
    let mut network = TransitNetwork::new_for_world(&config);
    network::rebuild_loaded_graph_runtime(&graph, &mut network).unwrap();
    network.lane_system.rebuild(&mut graph);
    assert_eq!(graph.node(start).pos, points[0]);
    assert_eq!(graph.node(end).pos, points[1]);
    assert_eq!(graph.edge(edge_idx).geometry, points);
    assert_eq!(graph.edge(edge_idx).physical_geometry, points);
    assert_eq!(graph.edge(edge_idx).physical_length, length);
    assert!(network.roadbed.sections(edge_idx).is_some());
}

fn snapshot_test_graph() -> (RegionGraph, usize) {
    let mut graph = RegionGraph::new();
    let n0 = graph.add_node(Vector3::new(-20.0, 0.0, 0.0), NodeType::Junction);
    let n1 = graph.add_node(Vector3::new(20.0, 0.0, 0.0), NodeType::Junction);
    let edge_id = graph.add_edge(Edge {
        sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
        parking: Default::default(),
        start_node: n0,
        end_node: n1,
        primary_type: TransitType::Road,
        allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
        class: EdgeClass::Standard,
        width: 7.0,
        fwd_lanes: 1,
        bkw_lanes: 1,
        speed_limit: DEFAULT_URBAN_ROAD_SPEED_MS,
        base_cost: 40.0,
        physical_length: 40.0,
        start_clip: 0.0,
        end_clip: 0.0,
        geometry: vec![Vector3::new(-20.0, 0.0, 0.0), Vector3::new(20.0, 0.0, 0.0)],
        physical_geometry: vec![Vector3::new(-20.0, 0.0, 0.0), Vector3::new(20.0, 0.0, 0.0)],
        deleted: false,
        no_building_spawn: false,
        no_street_lights: false,
        gravel: false,
        vehicle_frontage_access: VehicleFrontageAccess::BothSides,
        median: None,
        pocket: None,
        sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
        roundabout: None,
    });
    graph.add_lane_connection(n0, edge_id, 0, edge_id, 0);
    (graph, edge_id)
}

fn snapshot_test_building(
    edge_id: usize,
    residential_profile: u16,
    residential_asset: String,
) -> Building {
    Building {
        build_generation: 0,
        center_x: 0.0,
        center_y: 0.0,
        support_height_m: 0.0,
        width_cells: 3,
        depth_cells: 3,
        zone_profile_runtime_id: residential_profile,
        parcel_id: LandId::from_raw(1),
        applicant_seed: 0,
        zone_type: ZoneType::Residential,
        facing_dir: Vector2::new(0.0, 1.0),
        frontage_t: 0.5,
        side_offset: 1.0,
        front_gap_m: [0.0; 3],
        budget_distress: false,
        plot_choice: None,
        is_deserted: false,
        edge_idx: edge_id,
        side: 1,
        cell_x: 0,
        cell_y: 0,
        occupancy: 2,
        worker_count: 0,
        schooled_workers: [0; 2],
        ill_workers: 0,
        enrolled: 0,
        patients: 0,
        service_funding_override: 0.65,
        asset_id: residential_asset,
        level: 1,
        construction_total_hours: 0,
        construction_complete_slot: 0,
        broken: false,
        economy_profile_runtime_id: 0,
        economy_broken: false,
        resource_inventory: {
            let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
            let packaged_food = catalog
                .resource_runtime_id_for_id("packaged_food")
                .expect("packaged food resource");
            let mut inventory = vec![0.0; catalog.resource_count()];
            inventory[packaged_food as usize - 1] = 42.0;
            inventory
        },
        revenue: 0.0,
        operating_budget: 500.0,
        profit_tax_budget_baseline: 375.0,
        last_day_profit: 125.0,
        shipment_cooldown_until_slot: 0,
        daily_owa_input_value: 0.0,
        daily_local_input_value: 0.0,
        daily_city_funded_input_cost: 0.0,
        daily_household_sales_value: 123.0,
        daily_power_service_units: 78.0,
        daily_electricity: Default::default(),
        recent_electricity: Default::default(),
        hourly_economy_activity: 0.0,
        daily_activity_hours: 7.25,
        recent_activity: 0.625,
        daily_power_served_units: 77.0,
        recent_power_service_units: 79.0,
        recent_power_served_units: 76.0,
        paid_workers_in_window: 0,
        funded_job_capacity: 0,
        unpaid_cash_wages_in_window: 0,
        recent_household_sales_value: 456.0,
        commercial_activity_floor_scale: 0.0,
        service_sales_capacity: 0.0,
        service_sales_profile_runtime_id: 0,
        funded_activity: 0.0,
        work_area_scale: 1.0,
        pending_redevelopment: false,
        rezone_grace_days_remaining: 0,
    }
}

#[test]
fn non_canonical_vacancy_order_survives_save() {
    let (_, edge) = snapshot_test_graph();
    let mut allocator = BuildingAllocator::new();
    let asset = register_test_asset(
        &mut allocator,
        "test",
        "vacancy_home",
        ZoneClass::Residential,
    );
    for _ in 0..3 {
        allocator
            .buildings
            .push(snapshot_test_building(edge, 0, asset.clone()));
    }
    allocator.rebuild_zone_index();
    // Filling the first home and freeing a place moves it behind the others (`SIM-02`).
    while allocator.buildings[0].occupancy < allocator.household_capacity(0) {
        allocator.claim_vacancy(0);
    }
    allocator.release_vacancy(0);
    let order = allocator.vacancy_index.clone();
    assert_eq!(order[0], vec![2, 1, 0]);
    let save = |allocator: &BuildingAllocator| {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(schema::SCHEMA).unwrap();
        let tx = conn.transaction().unwrap();
        world::save_vacancy_order(&tx, allocator).unwrap();
        tx.commit().unwrap();
        world::load_vacancy_order(&conn, allocator.buildings.len()).unwrap()
    };
    let saved = save(&allocator);
    let mut loaded = allocator.clone();
    loaded.rebuild_zone_index();
    assert_eq!(loaded.vacancy_index[0], vec![0, 1, 2]);
    loaded.restore_vacancy_order(&saved);
    assert_eq!(loaded.vacancy_index, order);
    assert_eq!(loaded.vacancy_pos, allocator.vacancy_pos);
    assert!(!loaded.dirty_index);
    // The restored order rebuilds the admission order that upkeep kept incrementally.
    assert!(loaded.admission_order.same_as(&allocator.admission_order));

    // Lists that do not hold exactly the loaded buildings' vacancies, as after the asset packs
    // changed capacities, leave the rebuild in place.
    let mut rebuilt = allocator.clone();
    rebuilt.rebuild_zone_index();
    let mut missing = saved.clone();
    missing.lists[0].pop();
    let mut repeated = saved.clone();
    repeated.lists[0][0] = 1;
    for mismatch in [missing, repeated] {
        rebuilt.restore_vacancy_order(&mismatch);
        assert_eq!(rebuilt.vacancy_index[0], vec![0, 1, 2]);
    }

    // A stale index keeps no order and is stale again after loading.
    allocator.dirty_index = true;
    let saved = save(&allocator);
    assert!(saved.stale && saved.lists.iter().all(Vec::is_empty));
    rebuilt.restore_vacancy_order(&saved);
    assert!(rebuilt.dirty_index);
}

#[test]
fn pending_household_composition_survives_save() {
    let (graph, edge) = snapshot_test_graph();
    let mut allocator = BuildingAllocator::new();
    let asset = register_test_asset(
        &mut allocator,
        "test",
        "arrival_home",
        ZoneClass::Residential,
    );
    allocator
        .buildings
        .push(snapshot_test_building(edge, 0, asset));
    let mut agents = AgentSystem::new();
    let carrier = agents.spawn_household_arrival_carrier(
        0,
        6,
        crate::simulation::economy::agents::household_age_composition(0, 17, 6),
        0,
        -20.0,
        0.0,
    );
    let approved = agents.pending_household_composition(carrier);
    let maps = build_snapshot_maps(&graph, &allocator).unwrap();
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(schema::SCHEMA).unwrap();
    let tx = conn.transaction().unwrap();
    agents::save_agents(&tx, &agents, &graph, &TransitNetwork::new(), &maps).unwrap();
    tx.commit().unwrap();
    let restored = agents::load_agents(&conn, 0.0).unwrap();
    assert_eq!(restored.pending_household_composition(carrier), approved);
    conn.execute("UPDATE agents SET pending_household_adults = 7", [])
        .unwrap();
    assert!(agents::load_agents(&conn, 0.0).is_err());
}

// A vehicle crossing its road, or waiting to, keeps that state through a save (`PARK-32`).
#[test]
fn crossing_state_survives_save() {
    let (graph, _) = snapshot_test_graph();
    let allocator = BuildingAllocator::new();
    let mut agents = AgentSystem::new();
    let crossing = agents.spawn_border_arrival_agent(usize::MAX, 0, 0.0, 0.0);
    let waiting = agents.spawn_border_arrival_agent(usize::MAX, 0, 0.0, 0.0);
    let neither = agents.spawn_border_arrival_agent(usize::MAX, 0, 0.0, 0.0);
    let gave_up = agents.spawn_border_arrival_agent(usize::MAX, 0, 0.0, 0.0);
    agents.crossing_lane[crossing] = 7;
    agents.crossing_wait_s[waiting] = 12.5;
    // A car that gave up a crossing on its leg keeps the mark across a save.
    agents.crossing_wait_s[gave_up] = crate::simulation::economy::agents::tick::CROSSING_GAVE_UP;
    let maps = build_snapshot_maps(&graph, &allocator).unwrap();
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(schema::SCHEMA).unwrap();
    let tx = conn.transaction().unwrap();
    agents::save_agents(&tx, &agents, &graph, &TransitNetwork::new(), &maps).unwrap();
    tx.commit().unwrap();
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM agent_crossings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 3, "only the three with state have a row");
    let restored = agents::load_agents(&conn, 0.0).unwrap();
    assert_eq!(restored.crossing_lane[crossing], 7);
    assert_eq!(restored.crossing_wait_s[waiting], 12.5);
    assert_eq!(
        restored.crossing_wait_s[gave_up],
        crate::simulation::economy::agents::tick::CROSSING_GAVE_UP
    );
    assert_eq!(restored.crossing_lane[neither], u32::MAX);
    assert_eq!(restored.crossing_wait_s[neither], 0.0);
}

#[test]
fn extractor_load_rejects_invalid_depletion_without_clamping() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(schema::SCHEMA).unwrap();
    conn.execute(
        "INSERT INTO resource_extractor_sites VALUES (0, 0, 'coal', 100.0, 480.0, 20.0)",
        [],
    )
    .unwrap();
    for (index, (x, z)) in [(0.0, 0.0), (10.0, 0.0), (0.0, 10.0)]
        .into_iter()
        .enumerate()
    {
        conn.execute(
            "INSERT INTO resource_extractor_site_points VALUES (0, ?1, ?2, ?3)",
            params![index, x, z],
        )
        .unwrap();
    }
    for (total, extracted, valid) in [
        (100.0, 20.0, true),
        (20.0, 20.0, true),
        (0.0, 0.0, true),
        (-1.0, 0.0, false),
        (100.0, -1.0, false),
        (20.0, 21.0, false),
        (f64::INFINITY, 0.0, false),
        (100.0, f64::INFINITY, false),
    ] {
        conn.execute(
            "UPDATE resource_extractor_sites SET total_reserve_units = ?1, extracted_units = ?2",
            params![total, extracted],
        )
        .unwrap();
        let result = world::load_resource_extraction(&conn, 1);
        assert_eq!(
            result.is_ok(),
            valid,
            "total={total}, extracted={extracted}"
        );
        if let Ok(extraction) = result {
            assert_eq!(extraction.sites()[0].total_reserve_units, total as f32);
            assert_eq!(extraction.sites()[0].extracted_units, extracted as f32);
        }
    }
}

#[test]
fn sqlite_round_trip_preserves_authoritative_state() {
    let config = WorldConfig::new(128.0, 128.0, 10.0, 10.0);
    let mut time = TimeSystem::new();
    time.speed_multiplier = 2.0;
    time.time_elapsed = 0.001;
    time.day_index = 3;
    time.minute_of_day = 480;
    time.seconds_per_day = 60.0;
    let mut terrain = TerrainSystem::from_world_config(&config);
    terrain.set_height(0, 0, 1.0);
    terrain.set_height(1, 0, 1.0);
    terrain.set_height(0, 1, 1.0);
    terrain.set_height(1, 1, 1.0);
    let mut water = WaterSystem::from_world_config(&config);
    let mut baseline_depth = water.clone_baseline_depth_dense();
    baseline_depth[0] = 2.0;
    water
        .replace_baseline_depth_from_dense(&baseline_depth)
        .expect("baseline water depth dimensions should match");
    let mut resource_deposits = ResourceDepositSystem::from_world_config(&config);
    resource_deposits.set_richness_at(DepositKind::Coal, 2, 3, 450);
    resource_deposits.set_richness_at(DepositKind::Coal, 8, 7, 900);
    resource_deposits.set_richness_at(DepositKind::Peat, 8, 7, 300);
    resource_deposits.set_richness_at(DepositKind::Peat, 11, 4, 1000);
    let biome_map = {
        use crate::simulation::biome::{BIOME_COUNT, BiomeMap, LandCover};
        let mut map = BiomeMap::from_world_config(&config).with_land_cover(LandCover::Surveyed);
        let (w, h) = map.grid_dimensions();
        let dense: Vec<u8> = (0..w * h).map(|i| ((i / 7) % BIOME_COUNT) as u8).collect();
        map.replace_from_dense(&dense).unwrap();
        map
    };
    let (mut graph, edge_id) = snapshot_test_graph();
    // As many units on each road that no two are alike (`CIV-02`).
    for edge in 0..graph.edge_count() {
        graph.count_traffic(edge, 100 + edge as u32);
    }
    let n0 = graph.edge(edge_id).start_node;
    let n1 = graph.edge(edge_id).end_node;
    let profiles = crate::simulation::zoning::load_builtin_profile_registry().unwrap();
    let residential_profile = profiles
        .default_runtime_id_for_zone_type(ZoneType::Residential)
        .expect("residential runtime id");
    // The land on parcels (`PARCEL-12` round p12-P1-6): a Street stroke zones the street's north
    // side; building 0 stands on its first free parcel, built with a rectangle, and the pending
    // spawn names the free parcel the cut leaves beside it.
    let mut parcels = {
        let mut road_surface = crate::simulation::network::roadbed::RoadbedSystem::new(512.0);
        road_surface.compile_dirty(&graph);
        ParcelBook::from_roads(WorldFrame::of_world(&config), &graph, &road_surface)
    };
    crate::simulation::economy::demand::fixtures::zone_stretch_in(
        &mut parcels,
        [-20_000, 10_000],
        [20_000, 10_000],
        ZoneType::Residential,
    );
    let land = crate::simulation::economy::demand::fixtures::free_land(&parcels, ZoneType::Residential);
    let free_key = |land: LandId| match land.kind() {
        crate::simulation::buildings::allocator::LandKind::Free(key) => key,
        other => panic!("free land: {other:?}"),
    };
    let built_parcel = {
        let free = parcels.free_parcel(free_key(land[0])).expect("a free parcel");
        let (block, polygon) = (free.block, free.parcel.polygon.clone());
        let record = crate::simulation::parcels::book::BuiltRecord {
            polygon: parcels.to_world(block, &polygon).expect("its block"),
            land_use: crate::simulation::parcels::land_use::LandUse::ResidentialLow,
            build_generation: 0,
        };
        let site = crate::simulation::parcels::place::SavedSite {
            block_origin: [0, 0],
            anchor: [0, 10_000],
            dir: [1, 0],
            along: -15_000,
            across: 30_000,
        };
        parcels.add_built_site(record, site)
    };
    let spawn_land =
        crate::simulation::economy::demand::fixtures::free_land(&parcels, ZoneType::Residential)[0];
    let mut pollution = PollutionSystem::new(&config);
    pollution.grid.data[0] = 3.0;
    pollution.back.data[1] = 4.0;
    let mut noise = NoiseSystem::new(&config);
    noise.grid.data[0] = 7.0;
    noise.back.data[1] = 6.0;
    // A sweep in progress; frozen edges past the network are roads added since its start.
    let environment = EnvironmentSweep {
        frozen: Some(SweepCapacities {
            building_handles: 2,
            edges: 3,
        }),
        next_chunk: 12_000,
        next_edge: 1,
    };
    let mut demand = DemandSystem::new();
    demand.households_to_admit_today = 2;
    demand.persistent_exit_action_credit = 0.75;
    demand.enable_max_demand_cheat();
    let mut allocator = BuildingAllocator::new();
    let residential_asset = register_test_asset(
        &mut allocator,
        "test",
        "save_residential",
        ZoneClass::Residential,
    );
    allocator.buildings.push(snapshot_test_building(
        edge_id,
        residential_profile,
        residential_asset,
    ));
    allocator.buildings[0].parcel_id = LandId::built(built_parcel);
    allocator
        .recompute_derived_transforms(&graph, config.zone_cell_m)
        .expect("transforms");
    // An explicit site has no parcel/grid station; its fractional frontage owns placement.
    let mut explicit = allocator.buildings[0].clone();
    explicit.parcel_id = LandId::NONE;
    explicit.frontage_t = 0.7;
    explicit.side = -1;
    explicit.center_x = 8.0;
    explicit.center_y = 20.0;
    explicit.facing_dir = Vector2::new(0.0, -1.0);
    explicit.support_height_m = 17.25;
    explicit.occupancy = 0;
    allocator.buildings.push(explicit);
    allocator.rebuild_zone_index();
    let resource_extraction = ResourceExtractionSystem::from_sites(vec![ExtractorSite {
        building_idx: 0,
        resource_id: COAL_RESOURCE_ID.to_owned(),
        polygon_world: vec![
            Vector2::new(-5.0, -5.0),
            Vector2::new(5.0, -5.0),
            Vector2::new(5.0, 5.0),
            Vector2::new(-5.0, 5.0),
        ],
        area_m2: 100.0,
        total_reserve_units: 1234.0,
        reserve_density_kg_per_m2: crate::simulation::extraction::COAL_UNITS_PER_FULL_RICHNESS_M2,
        extracted_units: 321.0,
    }]);
    let agriculture = AgricultureSystem::from_sites(vec![FieldSite {
        building_idx: 0,
        resource_id: "grain".to_owned(),
        polygon_world: vec![
            Vector2::new(-8.0, -4.0),
            Vector2::new(8.0, -4.0),
            Vector2::new(8.0, 4.0),
            Vector2::new(-8.0, 4.0),
        ],
        area_m2: 128.0,
        productive_m2: 96.0,
        opened_day: 7,
    }]);
    let mut households = HouseholdSystem::new();
    households.households.push(Household {
        home_building_id: 0,
        power_arrears: Default::default(),
        budget: 178.0,
        stock: 3.0,
        member_count: 2,
        child_count: 0,
        adult_count: 2,
        employed_adults: 1,
        unemployed_schooled: [0; 2],
        gross_daily_wages: 137.125,
        shopping_has_car: true,
        elder_count: 0,
        consumption_rate: 1.0,
        stock_days: 1.5,
        replenishment_state: REPLENISHMENT_SHOPPING_TO_STORE,
        cooldown_hours: 0,
        replenishment_failure_count: 1,
        reserved_store_building_id: 0,
        reserved_amount: 2.5,
        reserved_total_cost: 15.0,
        shopping_agent: crate::simulation::economy::agents::AgentHandle::from_parts(0, 1),
        shopping_timeout_hours_remaining: 4,
        supply_store: 0,
        stay_failure_days: 1,
        unhoused_days_elapsed: 0,
        replenishment_offset_hours: 0,
        unemployment_days_elapsed: 0,
        food_aid: Default::default(),
        happiness: HouseholdHappiness { score: 43, services_served: 0b10_0001 },
    });
    households.restore_utility_payments(0, [3.25, 2.5, 1.75]);
    let meter = crate::simulation::economy::electricity::ElectricityUsage {
        consumed_kwh: 11.0,
        local_kwh: 7.0,
    };
    households.restore_electricity_account(0, meter, 1.5, 2.0);
    households.households[0].power_arrears.local = 0.5;
    households.households[0].power_arrears.imported = 1.0;
    allocator.buildings[0].daily_electricity.residential = meter;
    allocator.buildings[0].recent_electricity.workplace = meter;
    allocator.buildings[0].daily_city_funded_input_cost = 17.25;
    households.removed_electricity.settlement.demand_units = 12.0;
    households.removed_electricity.settlement.served_units = 10.0;
    // Daily settlement windows and the calendar day's totals span a save (`SIM-02-G`).
    households.day_totals.coal_consumed_kg = 4.5;
    households.day_totals.unemployment_benefits = 3.25;
    households.day_totals.hospital_fees = 140.5;
    households.day_totals.utility_providers = [0, 1, 2];
    // A sum of wages the default float parser reads as ...0317 (`SAVE-20`).
    households.last_day_totals.private_payroll = 1427.5427415260315;
    // The six counts of lives the population page shows for yesterday (`ECON-69`).
    let lives = &mut households.last_day_totals;
    (lives.born, lives.died, lives.arrived) = (1, 2, 3);
    (lives.departed, lives.came_of_age, lives.retired) = (4, 5, 6);
    (lives.died_without_care, lives.ill_without_bed) = (7, 8);
    households.last_day_totals.utility_local_revenue = [0.0, 1.5, 0.75];
    households.coal_inventory_kg = 11.0;
    // Ten days of households that left (`CIV-03`).
    households.left_by_day = [1, 0, 3, 0, 0, 6, 0, 0, 0, 10];
    // The hour in progress spans a save bit for bit (`SIM-02-I`).
    households.electricity_hour.dispatch = 0.625;
    households.electricity_hour.coverage = 0.875;
    households.electricity_hour.demand_kwh = 0.1 + 0.2;
    households.electricity_hour.capacity_kwh = 1.0 / 3.0;
    households.electricity_hour.coal_burned_kg = 2.0_f64.sqrt();
    households.electricity_hour.coal_stock_kg = 7.25;
    households.service_sales.residents = [9, 5, 2];
    households.service_sales.gross_by_class = [1.0 / 3.0, 1.0 / 7.0, 0.0];
    households.service_sales.gross_revenue = 1.0 / 3.0;
    households.service_sales.gross_by_resource = vec![0.0, 1.0 / 3.0];
    households.service_sales.capacity_by_resource = vec![0.5, 0.1];
    households.service_sales.drawable_by_resource = vec![0.0, 0.1 + 0.2];
    households.service_sales.undrawn_by_resource = vec![-1e-9, 0.7_f64.sqrt()];
    households.service_sales.hour_residents = [4, 3, 1];
    households.service_sales.hour_capacity_by_resource = vec![0.25, 0.0];
    households.service_sales.hour_collected = 1.0 / 7.0;
    // A business-service pool holding money across the save (`ECON-41`).
    households.service_sales.business_need_by_resource = vec![0.0, 2.5 / 3.0];
    households.service_sales.hour_business_need_by_resource = vec![0.1, 0.0];
    households.service_sales.hour_business_collected_by_resource = vec![0.3_f64.sqrt(), 1e-12];
    allocator.buildings[0].service_sales_capacity = 1.0 / 3.0;
    allocator.buildings[0].service_sales_profile_runtime_id = 7;
    allocator.buildings[0].funded_activity = 0.375;
    allocator.city_input_day.total = -2.5;
    allocator.city_input_day.power = -1.25;
    allocator.buildings[0].paid_workers_in_window = 3;
    allocator.buildings[0].funded_job_capacity = 4;
    allocator.buildings[0].unpaid_cash_wages_in_window = 5;
    households.restore_paid_workers(0, 2);
    households
        .handles
        .register_appended(households.households.len());
    let first_household = households.handles.handle(0);
    households.housing_reviews.push(17, first_household);
    households.rehousing.push(23, first_household);
    households.restock_requests.push(29, first_household);
    households.visit_requests.push(31, first_household);
    households.visit_credit = 448;
    households.shopper_departures.place(960, 1_200);
    // A destination front and a sweep in progress (`SIM-02-J`), each kind saved in order.
    let destinations = SavedDestinationRoll {
        current: [true, false],
        front: Some((
            7,
            vec![
                vec![(1 << 32 | 3, -1, 0, ([4, 0], 1), ([2, 5], 2), vec![2, 5, 9])],
                vec![(0, 2, 2, ([0, 0], 0), ([1, 0], 1), vec![]) ],
                // The stores of the four services of better homes: none here.
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                // The schools (`ECON-78`).
                vec![(3, 1, 1, ([4, 0], 1), ([0, 0], 0), vec![])],
                // The hospitals (`CIV-04`).
                vec![(5, 1, 1, ([4, 0], 1), ([0, 0], 0), vec![])],
            ],
        )),
        sweep: Some(SavedDestinationSweep {
            building_handles: 2,
            hour: 8,
            next_chunk: 300,
            entries: vec![
                vec![(1, 0, -3, ([6, 0], 1), ([0, 0], 0), vec![6])],
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
            ],
        }),
    };
    households.destinations = DestinationRoll::restore(destinations.clone()).unwrap();
    let job_board = SavedJobBoard {
        front: Some((9, vec![Handle::from_parts(0, 0), Handle::from_parts(1, 2)])),
        sweep: Some(SavedJobBoardSweep {
            building_handles: 2,
            hour: 10,
            next_chunk: 200,
            members: vec![Handle::from_parts(1, 2)],
        }),
    };
    households.job_board = JobBoardRoll::restore(job_board.clone()).unwrap();
    households.job_requests.push(37, Handle::from_parts(0, 0));
    households.exits.push_back(first_household);
    households.deaths.push_back(Handle::from_parts(1, 0));
    households.move_outs.extend([Handle::from_parts(1, 0), Handle::from_parts(0, 0)]);
    // Its shopper stands in the food aid line of the first building (`ECON-62`).
    households.households[0].food_aid =
        HouseholdFoodAid { church: 0, last_day: Some(4), in_line: true };
    let mut line = WaitLine::default();
    line.join(first_household, 1_234);
    households.aid_lines.restore(0, line, 1_300, 7, true);
    households.aid_lines.settle(&mut households.households, &households.handles);
    let ring = std::array::from_fn(|day| 300 + day as u16);
    // One body with the hearse of bay 6 out, one waiting (`ECON-74`).
    let home = Handle::from_parts(0, 0);
    let who = Body { death_day: 4 };
    let fetch = |vehicle, bay| BodyFetch { home, who, vehicle, bay };
    let fetches = vec![fetch(Handle::from_parts(1, 0), 6), fetch(Handle::NONE, 0)];
    households.graveyards =
        Graveyards::restore(vec![Yard::restore(0, ring, fetches)], [7, 9], [3, 5]);
    households.graveyards.buried_at_close = 2;
    let mut logistics = ShipmentSystem::new();
    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    let household_supplies = catalog
        .resource_runtime_id_for_id("household_supplies")
        .expect("household supplies resource");
    logistics.shipments.push(Shipment {
        id: 0,
        resource_runtime_id: household_supplies,
        amount: 80.0,
        source: ShipmentEndpoint::OwaBorder(0),
        destination: ShipmentEndpoint::Building(0),
        carrier_class: CarrierClass::Truck,
        status: ShipmentStatus::InTransit,
        carrier: crate::simulation::economy::agents::AgentHandle::NONE,
        total_cost: 640.0,
        freight_cost: 16.0,
        eta_hours: 1,
        leg_started_hour: 0,
        trip_event_slot: 0,
        cargo_loaded: false,
    });
    // A full truck and trailer of logs under way (`ECON-47`).
    logistics.shipments.push(Shipment {
        id: 1,
        resource_runtime_id: catalog.resource_runtime_id_for_id("logs").unwrap(),
        amount: 40_000.0,
        carrier_class: CarrierClass::Combination,
        total_cost: 5_052.0,
        ..logistics.shipments[0].clone()
    });
    // Ids continue past dropped shipments, and the request queue keeps its order (`SIM-02-J`).
    logistics.next_shipment_id = 5;
    for (slot, kind) in [
        (90, FreightRequestKind::Export),
        (91, FreightRequestKind::Inbound),
    ] {
        logistics.freight_requests.push_back(FreightRequest {
            slot,
            building: crate::simulation::core::handles::Handle::from_parts(0, 2),
            kind,
        });
    }
    logistics.request_failures.insert(
        FreightRequestKey {
            destination_building_id: 0,
            resource_runtime_id: household_supplies,
        },
        FreightRequestFailure {
            failures: 2,
            terminal: true,
        },
    );
    // A supplier index front and a sweep in progress (`SIM-02-I`), each saved sorted.
    let supplier_roll = SavedSupplierRoll {
        current: [true, false],
        front: Some((
            12,
            vec![(1, 0, -1, 0, 1 << 32 | 3), (household_supplies, 2, 0, 5, 0)],
        )),
        sweep: Some(SavedSupplierSweep {
            building_handles: 2,
            hour: 13,
            next_chunk: 480,
            entries: vec![(1, 0, 0, 0, 0), (household_supplies, 1, 3, -2, 1)],
        }),
    };
    logistics.supplier_roll = SupplierRoll::restore(supplier_roll.clone()).unwrap();
    let mut network_sys = TransitNetwork::new();
    network_sys.lane_system.rebuild(&mut graph);
    let planned_lane_id = network_sys.lane_system.edge_lanes[&edge_id][0] as u32;
    let mut agents_sys = AgentSystem::new();
    agents_sys.sim_time = 42.0;
    agents::push_loaded_agent(
        &mut agents_sys,
        agents::LoadedAgentRecord {
            home_building: 0,
            household_id: 0,
            age_group: AGE_ADULT,
            birth_day: -29,
            education: 1,
            schooling: 2,
            job_level: 3,
            ill: 4,
            pending_household_size: 0,
            pending_household_adults: 0,
            pending_household_elders: 0,
            pending_household_schooling: 0,
            freight_shipment_id: u64::MAX,
            work_building: usize::MAX,
            school_building: usize::MAX,
            school_asks: false,
            care_building: 0,
            current_building: usize::MAX,
            target_building: 0,
            freight_target_border_node: u32::MAX,
            current_node: n0,
            planned_attach_node: n0,
            planned_detach_node: n1,
            planned_attach_lane_id: planned_lane_id,
            planned_detach_lane_id: planned_lane_id,
            planned_attach_lane_d: 3.5,
            planned_detach_lane_d: 7.5,
            access_flags: ACCESS_PLAN_VALID,
            next_replan_time: 9.5,
            current_edge: edge_id,
            current_lane_id: 0,
            lane_distance: 0.0,
            pos_x: -5.0,
            pos_y: 0.0,
            activity: 1,
            transit: TRANSIT_NETWORK,
            transit_mode: MODE_CAR,
            journey_start_time: 12.5,
            schedule_seed: 1,
            cached_commute_minutes: 12,
            next_commute_refresh_time: 24.0,
            next_departure_day: u32::MAX,
            next_departure_minute: 0,
            next_departure_origin_building: usize::MAX,
            next_departure_target_building: usize::MAX,
            next_departure_activity: 0,
            cached_schedule_work_building: usize::MAX,
            cached_work_profile_index: u16::MAX,
            has_car: true,
            parking_trip: Default::default(),
            vehicle_type: 0,
            current_path_index: 1,
            current_path: vec![n0, n1],
            pedestrian_type: 0,
            cycling: false,
            walk_phase: 0.0,
        },
    );
    agents::push_loaded_agent(
        &mut agents_sys,
        agents::LoadedAgentRecord {
            home_building: 0,
            household_id: 0,
            age_group: AGE_ADULT,
            birth_day: NO_BIRTH_DAY,
            education: 0,
            schooling: 0,
            job_level: 0,
            ill: 0,
            pending_household_size: 0,
            pending_household_adults: 0,
            pending_household_elders: 0,
            pending_household_schooling: 0,
            freight_shipment_id: u64::MAX,
            work_building: usize::MAX,
            school_building: usize::MAX,
            school_asks: false,
            care_building: usize::MAX,
            current_building: usize::MAX,
            target_building: usize::MAX,
            freight_target_border_node: u32::MAX,
            current_node: n1,
            planned_attach_node: u32::MAX,
            planned_detach_node: u32::MAX,
            planned_attach_lane_id: u32::MAX,
            planned_detach_lane_id: u32::MAX,
            planned_attach_lane_d: 0.0,
            planned_detach_lane_d: 0.0,
            access_flags: 0,
            next_replan_time: 9.5,
            current_edge: edge_id,
            current_lane_id: -1,
            lane_distance: 0.0,
            pos_x: 5.0,
            pos_y: 0.0,
            activity: 0,
            transit: TRANSIT_NETWORK,
            transit_mode: MODE_WALK,
            journey_start_time: 6.0,
            schedule_seed: 2,
            cached_commute_minutes: 8,
            next_commute_refresh_time: 18.0,
            next_departure_day: u32::MAX,
            next_departure_minute: 0,
            next_departure_origin_building: usize::MAX,
            next_departure_target_building: usize::MAX,
            next_departure_activity: 0,
            cached_schedule_work_building: usize::MAX,
            cached_work_profile_index: u16::MAX,
            has_car: false,
            parking_trip: Default::default(),
            vehicle_type: 0,
            current_path_index: 1,
            current_path: Vec::new(),
            pedestrian_type: 0,
            cycling: false,
            walk_phase: 0.0,
        },
    );
    agents_sys.planned_target_building[0] = 0;
    // The hospital's first ambulance is out for nobody, the ill resident waits for one (`CIV-04`).
    agents_sys.set_ambulance_called(0, true);
    let fetch = |agent, asked_day, vehicle, bay| PatientFetch {
        home,
        who: Patient { agent, asked_day },
        vehicle,
        bay,
    };
    let fetches = vec![
        fetch(Handle::NONE, 3, Handle::from_parts(1, 0), 6),
        fetch(agents_sys.agent_handle(0), 4, Handle::NONE, 0),
    ];
    households.hospitals = Hospitals::restore(vec![Hospital::restore(0, fetches)], [2, 5]);
    agents_sys.planned_activity[0] = 1;
    let mut treasury = CityTreasury::new(1_000.0);
    treasury.lifetime_tax_revenue = 250.0;
    treasury.last_daily_business_profit_tax = 12.5;
    treasury.last_daily_property_tax = 30.0;
    treasury.last_daily_residential_property_tax = 10.0;
    treasury.last_daily_commercial_property_tax = 12.0;
    treasury.last_daily_industrial_property_tax = 8.0;
    treasury.pending_business_profit_tax = 3.25;
    treasury.pending_property_tax = 15.0;
    treasury.pending_residential_property_tax = 4.0;
    treasury.pending_commercial_property_tax = 5.0;
    treasury.pending_industrial_property_tax = 6.0;
    let service_policy = CityServicePolicy {
        electricity_funding: 0.35,
    };
    let fiscal_policy = CityFiscalPolicy {
        pension_per_elder_per_day: 42.0,
        child_support_per_child_per_day: 11.0,
        income_tax_rate: 0.22,
        hospital_fee: 140.0,
        ..Default::default()
    };
    let mut budget_history = VecDeque::new();
    budget_history.push_back(DailyBudgetLedgerEntry {
        day_index: 3,
        income: 120.0,
        expenses: 80.0,
        net: 40.0,
        treasury: 1_040.0,
        tax_income: 80.0,
        income_tax: 30.0,
        household_vat: 20.0,
        business_profit_tax: 12.0,
        property_tax: 18.0,
        residential_property_tax: 7.0,
        commercial_property_tax: 6.0,
        industrial_property_tax: 5.0,
        utility_service_revenue: 25.0,
        benefits: 10.0,
        unemployment_benefits: 4.0,
        pensions: 5.0,
        child_support: 1.0,
        food_aid: 2.5,
        hospital_fees: 280.0,
        city_wages: 20.0,
        fuel_input_purchases: 15.0,
        imports_owa: 5.0,
        construction_service_costs: 30.0,
        power_produced: 70.0,
        power_consumed: 60.0,
        power_unmet: 2.0,
        power_coverage: 0.95,
        coal_inventory: 300.0,
        coal_consumed: 35.0,
        electricity_fuel_cost: 12.0,
        electricity_wage_cost: 8.0,
        electricity_revenue: 30.0,
        electricity_net: 10.0,
        electricity_consumption_cost: 12.5,
    });
    let mut pending_demand_spawns = VecDeque::new();
    pending_demand_spawns.push_back(PendingDemandSpawnAction {
        id: 0,
        due_minute: 1234,
        zone_type: ZoneType::Residential,
        action: DemandSpawnAction {
            parcel_id: spawn_land,
            asset_id: "building.residential.save_test".to_owned(),
        },
        planned_day_index: 2,
        planned_minute_of_day: 180,
        permit: Default::default(),
        counted: false,
    });
    // A finished demand snapshot sweep and part of the next (`SIM-02-I`).
    for slot in 0..crate::simulation::core::scheduler::SLOTS_PER_HOUR + 37 {
        demand.advance_snapshot_sweep(
            slot,
            &allocator,
            &households,
            &fiscal_policy,
            treasury.balance,
        );
    }
    let demand_snapshot = demand.saved_snapshot_sweep();
    assert!(demand_snapshot.front.is_some() && demand_snapshot.sweep.is_some());

    let path = temp_path("round_trip");
    // Not the defaults: the generator parameters are the vegetation population, so a save that
    // silently reverted them would regenerate a different forest under an existing city.
    let vegetation = VegetationConfig {
        enabled: true,
        seed: 0xfeed_1234,
        coverage: 0.37,
        canopy_stems_per_ha: 61.5,
    };
    let camera = SavedCameraState {
        pivot: [45.25, 32.5, -61.75],
        yaw: 2.4,
        pitch: -0.6,
        distance: 235.0,
        orthogonal: false,
    };
    // One pinned and one unpinned authored plant, so the vegetation delta travels the real
    // save path rather than the empty default, and the format bump that added the pin is
    // exercised end to end instead of only against a hand-built connection.
    let planted = VegetationCell {
        layer: VegetationLayer::Canopy,
        x: 2,
        z: -5,
    };
    let authored = |variant: u8| AuthoredPlant {
        x: 34.5,
        z: -76.25,
        yaw: 0.5,
        scale: 1.125,
        species: 0,
        variant,
    };
    let mut vegetation_edits = VegetationEdits::default();
    vegetation_edits.add(planted, authored(6));
    vegetation_edits.add(planted, authored(VARIANT_FROM_SEED));
    // Mid-transition weather with drift, so every stored field differs from the default.
    let mut weather = WeatherState::new(11);
    weather.transition_to(WeatherScenario::Storm, 300.0);
    weather.advance(42.0);
    let save_snapshot = |allocator: &BuildingAllocator,
                         resource_extraction: &ResourceExtractionSystem| {
        save_to_sqlite(
            &path,
            SaveGameView {
                parking: &Default::default(),
                camera: Some(camera),
                saved_at_unix: 0,
                garbage: &Default::default(),
                services: "",
                config: &config,
                vegetation_edits: &vegetation_edits,
                vegetation: &vegetation,
                time: &time,
                weather: &weather,
                terrain: &terrain,
                water: &water,
                resource_deposits: &resource_deposits,
                biome_map: &biome_map,
                graph: &graph,
                parcels: &parcels,
                pollution: &pollution,
                noise: &noise,
                demand: &demand,
                pending_demand_spawns: &pending_demand_spawns,
                scheduler: crate::simulation::save::SavedScheduler {
                    environment,
                    demand_snapshot: demand_snapshot.clone(),
                    logistics_next_shipment_id: logistics.next_shipment_id,
                    ..Default::default()
                },
                allocator,
                households: &households,
                logistics: &logistics,
                resource_extraction,
                agriculture: &agriculture,
                agents: &agents_sys,
                network: &network_sys,
                treasury: &treasury,
                service_policy: &service_policy,
                fiscal_policy: &fiscal_policy,
                budget_history: &budget_history,
            },
        )
    };
    save_snapshot(&allocator, &resource_extraction).expect("save");
    let original_bytes = fs::read(&path).unwrap();
    let original_edge = allocator.buildings[0].edge_idx;
    let original_revenue = allocator.buildings[0].revenue;
    for invalid_edge in [false, true] {
        // Exercise both preflight reference failure and a late NOT NULL SQL failure.
        allocator.buildings[0].edge_idx = if invalid_edge {
            usize::MAX
        } else {
            original_edge
        };
        allocator.buildings[0].revenue = if invalid_edge {
            original_revenue
        } else {
            f32::NAN
        };
        assert!(save_snapshot(&allocator, &resource_extraction).is_err());
        allocator.buildings[0].edge_idx = original_edge;
        allocator.buildings[0].revenue = original_revenue;
        assert!(
            fs::read(&path).unwrap() == original_bytes,
            "failed save replaced the previous snapshot (invalid_edge={invalid_edge})"
        );
    }
    let mut invalid_sites = resource_extraction.sites().to_vec();
    invalid_sites[0].extracted_units = invalid_sites[0].total_reserve_units + 1.0;
    let invalid_extraction = ResourceExtractionSystem::from_sites(invalid_sites);
    assert!(save_snapshot(&allocator, &invalid_extraction).is_err());
    assert!(
        fs::read(&path).unwrap() == original_bytes,
        "invalid depletion replaced the previous save"
    );
    let loaded = load_from_sqlite(&path, &allocator.registry).expect("load");
    assert_eq!(loaded.agents.planned_target_building[0], 0);
    assert_eq!(loaded.agents.planned_activity[0], 1);
    assert_eq!(loaded.camera, Some(camera));
    assert_eq!(loaded.vegetation, vegetation);
    let (_, loaded_plants) = loaded.vegetation_edits.cell(planted);
    assert_eq!(
        loaded_plants,
        [authored(6), authored(VARIANT_FROM_SEED)],
        "the authored delta and its pins must survive the current format in authored order"
    );
    let paid = loaded
        .households
        .daily_ledgers()
        .first()
        .expect("restored utility payments");
    assert_eq!(paid.power_consumption_cost, 3.25);
    assert_eq!(paid.water_consumption_cost, 2.5);
    assert_eq!(paid.sewage_consumption_cost, 1.75);
    assert_eq!(paid.electricity.consumed_kwh, 11.0);
    assert_eq!(paid.electricity.local_kwh, 7.0);
    assert_eq!(paid.power_unpaid_cost, 1.5);
    assert_eq!(paid.power_local_payment, 2.0);
    assert_eq!(loaded.households.households[0].power_arrears.total(), 1.5);
    assert_eq!(
        loaded.allocator.buildings[0].daily_city_funded_input_cost,
        17.25
    );
    assert_eq!(
        serde_json::to_string(&loaded.households.removed_electricity).unwrap(),
        serde_json::to_string(&households.removed_electricity).unwrap(),
    );
    for (loaded, saved) in [
        (&loaded.households.day_totals, &households.day_totals),
        (
            &loaded.households.last_day_totals,
            &households.last_day_totals,
        ),
    ] {
        assert_eq!(
            serde_json::to_string(loaded).unwrap(),
            serde_json::to_string(saved).unwrap()
        );
    }
    assert_eq!(loaded.households.left_by_day, households.left_by_day);
    let lives = &loaded.households.last_day_totals;
    assert_eq!(
        lives.private_payroll.to_bits(),
        1427.5427415260315_f64.to_bits()
    );
    assert_eq!((lives.born, lives.died, lives.arrived), (1, 2, 3));
    assert_eq!((lives.departed, lives.came_of_age, lives.retired), (4, 5, 6));
    assert_eq!((lives.died_without_care, lives.ill_without_bed), (7, 8));
    assert_eq!(loaded.households.coal_inventory_kg, 11.0);
    let (saved_hour, loaded_hour) = (
        &households.electricity_hour,
        &loaded.households.electricity_hour,
    );
    for (restored, saved) in [
        (loaded_hour.demand_kwh, saved_hour.demand_kwh),
        (loaded_hour.capacity_kwh, saved_hour.capacity_kwh),
        (loaded_hour.coal_burned_kg, saved_hour.coal_burned_kg),
        (loaded_hour.coal_stock_kg, saved_hour.coal_stock_kg),
    ] {
        assert_eq!(restored.to_bits(), saved.to_bits());
    }
    assert_eq!(
        (loaded_hour.dispatch, loaded_hour.coverage),
        (saved_hour.dispatch, saved_hour.coverage)
    );
    let (saved, restored) = (&households.service_sales, &loaded.households.service_sales);
    assert_eq!(
        (
            restored.residents,
            restored.hour_residents,
            restored.gross_revenue,
            restored.gross_by_class
        ),
        (
            saved.residents,
            saved.hour_residents,
            saved.gross_revenue,
            saved.gross_by_class
        )
    );
    assert_eq!(
        restored.hour_collected.to_bits(),
        saved.hour_collected.to_bits()
    );
    for (restored, saved) in [
        (&restored.gross_by_resource, &saved.gross_by_resource),
        (&restored.capacity_by_resource, &saved.capacity_by_resource),
        (
            &restored.hour_capacity_by_resource,
            &saved.hour_capacity_by_resource,
        ),
    ] {
        assert_eq!(restored, saved);
    }
    for (restored, saved) in [
        (
            &restored.business_need_by_resource,
            &saved.business_need_by_resource,
        ),
        (
            &restored.hour_business_need_by_resource,
            &saved.hour_business_need_by_resource,
        ),
    ] {
        let bits = |values: &[f32]| values.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(restored), bits(saved));
    }
    for (restored, saved) in [
        (&restored.drawable_by_resource, &saved.drawable_by_resource),
        (&restored.undrawn_by_resource, &saved.undrawn_by_resource),
        (
            &restored.hour_business_collected_by_resource,
            &saved.hour_business_collected_by_resource,
        ),
    ] {
        let bits = |values: &[f64]| values.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(restored), bits(saved));
    }
    assert_eq!(
        (
            loaded.allocator.buildings[0].service_sales_capacity,
            loaded.allocator.buildings[0].service_sales_profile_runtime_id,
            loaded.allocator.buildings[0].funded_activity
        ),
        (1.0 / 3.0, 7, 0.375)
    );
    assert_eq!(loaded.households.daily_ledgers()[0].paid_workers, 2);
    assert_eq!(
        loaded.households.housing_reviews.iter().collect::<Vec<_>>(),
        vec![(17, first_household)]
    );
    assert_eq!(
        loaded.households.rehousing.iter().collect::<Vec<_>>(),
        vec![(23, first_household)]
    );
    assert_eq!(
        loaded
            .households
            .restock_requests
            .iter()
            .collect::<Vec<_>>(),
        vec![(29, first_household)]
    );
    assert_eq!(
        loaded.households.visit_requests.iter().collect::<Vec<_>>(),
        vec![(31, first_household)]
    );
    assert_eq!(loaded.households.visit_credit, 448);
    assert_eq!(
        loaded.households.shopper_departures,
        households.shopper_departures
    );
    assert_eq!(loaded.households.destinations.saved(), destinations);
    assert_eq!(loaded.households.job_board.saved(), job_board);
    assert_eq!(loaded.households.job_requests, households.job_requests);
    assert_eq!(loaded.households.exits, [first_household]);
    assert_eq!(loaded.households.deaths, households.deaths);
    assert_eq!(loaded.households.move_outs, households.move_outs);
    assert_eq!(loaded.households.graveyards, households.graveyards);
    assert_eq!(loaded.households.hospitals, households.hospitals);
    assert_eq!(loaded.households.graveyards.yards()[0].used(), 7_800);
    assert_eq!(loaded.households.aid_lines, households.aid_lines);
    assert_eq!(loaded.households.aid_lines.bound(0), 1);
    assert_eq!(loaded.households.households[0].food_aid, households.households[0].food_aid);
    assert_eq!(
        (
            loaded.allocator.city_input_day.total,
            loaded.allocator.city_input_day.power
        ),
        (-2.5, -1.25)
    );
    assert_eq!(
        (
            loaded.allocator.buildings[0].paid_workers_in_window,
            loaded.allocator.buildings[0].funded_job_capacity,
            loaded.allocator.buildings[0].unpaid_cash_wages_in_window
        ),
        (3, 4, 5)
    );
    assert_eq!(
        loaded.allocator.buildings[0]
            .daily_electricity
            .residential
            .consumed_kwh,
        11.0
    );
    assert_eq!(
        loaded.allocator.buildings[0]
            .recent_electricity
            .workplace
            .local_kwh,
        7.0
    );
    let conn = Connection::open(&path).unwrap();
    let mut accepted_corruptions = Vec::new();
    for (column, invalid_values) in [
        ("time_elapsed", &[-1.0, 0.05, f64::INFINITY][..]),
        (
            "speed_multiplier",
            &[-1.0, 32.0001, 1.0e30, f64::INFINITY][..],
        ),
        ("day_index", &[0.0][..]),
        ("minute_of_day", &[1440.0][..]),
        (
            "seconds_per_day",
            &[0.0, -1.0, 60.0 - 1.0e-9, f64::INFINITY][..],
        ),
        ("agent_sim_time", &[-1.0, f64::INFINITY][..]),
    ] {
        let original: rusqlite::types::Value = conn
            .query_row(&format!("SELECT {column} FROM time_state"), [], |row| {
                row.get(0)
            })
            .unwrap();
        for invalid in invalid_values {
            conn.execute(&format!("UPDATE time_state SET {column} = ?1"), [invalid])
                .unwrap();
            if load_from_sqlite(&path, &allocator.registry).is_ok() {
                accepted_corruptions.push(format!("time_state.{column}={invalid}"));
            }
        }
        conn.execute(&format!("UPDATE time_state SET {column} = ?1"), [original])
            .unwrap();
    }
    for (column, excess) in [
        ("width", 65536),
        ("depth", 65536),
        ("cell_y", 65536),
        ("side", 256),
    ] {
        conn.execute(
            &format!("UPDATE buildings SET {column} = {column} + ?1"),
            [excess],
        )
        .unwrap();
        if load_from_sqlite(&path, &allocator.registry).is_ok() {
            accepted_corruptions.push(format!("buildings.{column} overflow"));
        }
        conn.execute(
            &format!("UPDATE buildings SET {column} = {column} - ?1"),
            [excess],
        )
        .unwrap();
    }
    conn.execute(
        "UPDATE agent_path_nodes SET step_index = step_index + 10",
        [],
    )
    .unwrap();
    if agents::load_agents(&conn, 0.0).is_ok() {
        accepted_corruptions.push("agent path sequence gap".to_owned());
    }
    conn.execute(
        "UPDATE agent_path_nodes SET step_index = step_index - 10",
        [],
    )
    .unwrap();
    assert!(
        accepted_corruptions.is_empty(),
        "accepted malformed save fields: {accepted_corruptions:?}"
    );
    for column in ["member_count", "child_count", "adult_count", "elder_count"] {
        conn.execute(
            &format!("UPDATE households SET {column} = {column} + 65536"),
            [],
        )
        .unwrap();
        assert!(
            load_from_sqlite(&path, &allocator.registry).is_err(),
            "oversized {column}"
        );
        conn.execute(
            &format!("UPDATE households SET {column} = {column} - 65536"),
            [],
        )
        .unwrap();
    }
    let payment_fields = [
        ("power_consumption_cost", 3.25),
        ("water_consumption_cost", 2.5),
        ("sewage_consumption_cost", 1.75),
    ];
    for (column, original) in payment_fields {
        for invalid in [-1.0, f64::INFINITY] {
            conn.execute(&format!("UPDATE households SET {column} = ?1"), [invalid])
                .unwrap();
            assert!(
                load_from_sqlite(&path, &allocator.registry).is_err(),
                "invalid {column}"
            );
        }
        conn.execute(&format!("UPDATE households SET {column} = ?1"), [original])
            .unwrap();
    }
    for invalid in [-1.0, f64::INFINITY, 641.0] {
        conn.execute("UPDATE shipments SET freight_cost = ?1", [invalid])
            .unwrap();
        assert!(
            load_from_sqlite(&path, &allocator.registry).is_err(),
            "invalid carrier quote"
        );
    }
    conn.execute("UPDATE shipments SET freight_cost = 16", [])
        .unwrap();
    // Each cargo is held to its own carrier's payload: a truck's, or a truck and trailer's.
    for (id, amount, over) in [(0, 80.0, 20_040.0), (1, 40_000.0, 40_001.0)] {
        let set = "UPDATE shipments SET amount = ?2 WHERE shipment_id = ?1";
        conn.execute(set, rusqlite::params![id, over]).unwrap();
        assert!(
            load_from_sqlite(&path, &allocator.registry).is_err(),
            "shipment {id} of {over} kg"
        );
        conn.execute(set, rusqlite::params![id, amount]).unwrap();
    }
    conn.execute("UPDATE households SET replenishment_offset_hours = 23", [])
        .unwrap();
    let current = load_from_sqlite(&path, &allocator.registry).expect("load current offsets");
    listing_agrees(&path, &allocator.registry, None, "current format");
    assert_eq!(
        current.households.households[0].replenishment_offset_hours,
        23
    );
    // Route costs load as saved (`TRAFFIC-46`): the test's cost is not the recomputed one.
    let repriced =
        crate::simulation::pathing::cost::CostCalculator::calculate_costs(graph.edge(edge_id)).0;
    assert_ne!(graph.edge(edge_id).base_cost, repriced);
    assert_eq!(
        current.graph.edge(edge_id).base_cost,
        graph.edge(edge_id).base_cost
    );
    // A save loads only at the current format (`SAVE-14`): an older or a newer one is refused,
    // its format and the game's named.
    for version in [SAVE_VERSION - 1, SAVE_VERSION + 1] {
        conn.execute("UPDATE save_meta SET version = ?1", [version])
            .unwrap();
        assert!(
            load_from_sqlite(&path, &allocator.registry).is_err(),
            "a format-{version} save must not load"
        );
        let kind = if version > SAVE_VERSION {
            RefusalKind::Newer
        } else {
            RefusalKind::Older
        };
        listing_agrees(&path, &allocator.registry, Some(kind), "refused format");
    }
    // A save off the world rules (the aligned grid) is refused with the rule it breaks.
    conn.execute("UPDATE save_meta SET version = ?1", [SAVE_VERSION])
        .unwrap();
    for (update, rule) in [
        (
            "UPDATE world_config SET terrain_chunk_m = 520.0",
            "terrain chunk span must be 512 m",
        ),
        (
            "UPDATE world_config SET terrain_chunk_m = 512.0, terrain_cell_m = 10.0",
            "terrain_cell_m must be 2, 4 or 8 m",
        ),
    ] {
        conn.execute(update, []).unwrap();
        let error = load_from_sqlite(&path, &allocator.registry)
            .err()
            .expect("a save off the world rules must not load")
            .to_string();
        assert!(error.contains(rule), "{error}");
        listing_agrees(
            &path,
            &allocator.registry,
            Some(RefusalKind::BeforeGrid),
            rule,
        );
    }
    conn.execute("DROP TABLE world_config", []).unwrap();
    listing_agrees(
        &path,
        &allocator.registry,
        Some(RefusalKind::Damaged),
        "no world_config",
    );
    drop(conn);
    for (bytes, case) in [
        (&b""[..], "empty file"),
        (
            &b"not a save, just bytes that are long enough to be no SQLite header"[..],
            "not SQLite",
        ),
    ] {
        fs::write(&path, bytes).unwrap();
        listing_agrees(&path, &allocator.registry, Some(RefusalKind::Damaged), case);
    }
    fs::remove_file(&path).ok();

    assert_eq!(loaded.config.width_m, config.width_m);
    assert_eq!(loaded.config.height_m, config.height_m);
    assert_eq!(loaded.config.terrain_cell_m, config.terrain_cell_m);
    assert_eq!(
        loaded.config.terrain_base_elevation_m,
        config.terrain_base_elevation_m
    );
    assert_eq!(loaded.time.day_index, time.day_index);
    assert_eq!(loaded.time.minute_of_day, time.minute_of_day);
    assert_eq!(loaded.weather, weather);
    assert_eq!(
        loaded.terrain.clone_source_dense(),
        terrain.clone_source_dense()
    );
    assert_eq!(
        loaded.water.clone_baseline_depth_dense(),
        water.clone_baseline_depth_dense()
    );
    for kind in DepositKind::ALL {
        assert!(loaded.resource_deposits.has_deposits(kind));
        assert_eq!(
            loaded.resource_deposits.clone_richness_dense(kind),
            resource_deposits.clone_richness_dense(kind)
        );
    }
    assert_eq!(loaded.biome_map.clone_dense(), biome_map.clone_dense());
    assert_eq!(loaded.biome_map.land_cover(), biome_map.land_cover());
    assert_eq!(
        loaded.demand.households_to_admit_today,
        demand.households_to_admit_today
    );
    assert_eq!(
        loaded.demand.persistent_exit_action_credit,
        demand.persistent_exit_action_credit
    );
    assert!(loaded.demand.cheat_max_demands_enabled);
    assert_eq!(loaded.pending_demand_spawns.len(), 1);
    let loaded_pending = &loaded.pending_demand_spawns[0];
    assert_eq!(loaded_pending.due_minute, 1234);
    assert_eq!(loaded_pending.zone_type, ZoneType::Residential);
    assert_eq!(loaded_pending.action.parcel_id, spawn_land);
    assert_eq!(
        loaded_pending.action.asset_id,
        "building.residential.save_test"
    );
    assert_eq!(loaded_pending.planned_day_index, 2);
    assert_eq!(loaded_pending.planned_minute_of_day, 180);
    assert_eq!(loaded.pollution.grid.data, pollution.grid.data);
    assert_eq!(loaded.noise.grid.data, noise.grid.data);
    assert_eq!(loaded.pollution.back.data, pollution.back.data);
    assert_eq!(loaded.noise.back.data, noise.back.data);
    assert_eq!(loaded.scheduler.environment, environment);
    assert_eq!(loaded.demand.saved_snapshot_sweep(), demand_snapshot);
    assert_eq!(loaded.graph.edge_count(), 1);
    assert_eq!(
        loaded.graph.edge(0).vehicle_frontage_access,
        VehicleFrontageAccess::BothSides
    );
    assert_eq!(
        loaded.parcels.built().get(built_parcel).map(|built| built.land_use.zoning().0),
        Some(ZoneType::Residential)
    );
    assert_eq!(loaded.allocator.buildings.len(), 2);
    let explicit = &loaded.allocator.buildings[1];
    assert_eq!(explicit.parcel_id, LandId::NONE);
    assert_eq!(explicit.frontage_t, 0.7);
    assert_eq!((explicit.center_x, explicit.center_y), (8.0, 20.0));
    assert_eq!(explicit.facing_dir, Vector2::new(0.0, -1.0));
    assert_eq!(explicit.side_offset, 5.0);
    assert_eq!(explicit.support_height_m, 17.25);
    assert_eq!(loaded.resource_extraction.sites().len(), 1);
    let loaded_extractor = &loaded.resource_extraction.sites()[0];
    assert_eq!(loaded_extractor.building_idx, 0);
    assert_eq!(loaded_extractor.resource_id, COAL_RESOURCE_ID);
    assert_eq!(loaded_extractor.polygon_world.len(), 4);
    assert!((loaded_extractor.total_reserve_units - 1234.0).abs() < 0.001);
    assert!((loaded_extractor.extracted_units - 321.0).abs() < 0.001);
    assert_eq!(loaded.agriculture.sites().len(), 1);
    let loaded_field = &loaded.agriculture.sites()[0];
    assert_eq!(loaded_field.building_idx, 0);
    assert_eq!(loaded_field.resource_id, "grain");
    assert_eq!(loaded_field.polygon_world.len(), 4);
    assert!((loaded_field.area_m2 - 128.0).abs() < 0.001);
    assert_eq!((loaded_field.productive_m2, loaded_field.opened_day), (96.0, 7));
    assert_eq!(loaded.households.households.len(), 1);
    assert_eq!(
        loaded.households.households[0].reserved_store_building_id,
        0
    );
    assert_eq!(loaded.households.households[0].reserved_amount, 2.5);
    assert_eq!(loaded.households.households[0].reserved_total_cost, 15.0);
    assert_eq!(
        loaded.households.households[0].replenishment_failure_count,
        1
    );
    assert_eq!(
        loaded.households.households[0].shopping_agent,
        crate::simulation::economy::agents::AgentHandle::from_parts(0, 1)
    );
    assert_eq!(
        loaded.households.households[0].shopping_timeout_hours_remaining,
        4
    );
    // The census claimer is saved (`ECON-22` part C).
    assert_eq!(loaded.households.households[0].supply_store, 0);
    assert_eq!(loaded.households.households[0].stay_failure_days, 1);
    assert_eq!(loaded.households.households[0].unhoused_days_elapsed, 0);
    assert_eq!(loaded.households.households[0].child_count, 0);
    assert_eq!(loaded.households.households[0].adult_count, 2);
    assert_eq!(loaded.households.households[0].employed_adults, 1);
    assert_eq!(loaded.households.households[0].gross_daily_wages, 137.125);
    assert!(
        loaded.households.households[0].shopping_has_car,
        "shopping car eligibility is saved: it changes only at the hourly recount"
    );
    assert_eq!(loaded.households.households[0].elder_count, 0);
    assert_eq!(loaded.agents.len(), 2);
    assert_eq!(loaded.agents.age_group[0], AGE_ADULT);
    assert_eq!(loaded.agents.age_group[1], AGE_ADULT);
    assert_eq!(loaded.agents.birth_day[..], [-29, NO_BIRTH_DAY]);
    assert_eq!(loaded.agents.education[..], [1, 0]);
    assert_eq!(loaded.agents.schooling[..], [2, 0]);
    assert_eq!(loaded.agents.job_level[..], [3, 0]);
    assert_eq!(loaded.agents.ill[..], agents_sys.ill[..]);
    assert_eq!((loaded.agents.ill_day(0), loaded.agents.ambulance_called(0)), (4, true));
    assert_eq!(loaded.agents.care_building[..], [0, usize::MAX]);
    assert_eq!(loaded.allocator.buildings[0].patients, 1);
    assert_eq!(loaded.agents.current_path[0], vec![0, 1]);
    assert_eq!(loaded.agents.transit[1], TRANSIT_NETWORK);
    assert_eq!(loaded.agents.current_lane_id[1], usize::MAX);
    assert_eq!(loaded.agents.current_path[1], Vec::<u32>::new());
    // An empty network route with a saved retry remains pending across loading.
    assert_eq!(loaded.agents.current_path_index[1], 1);
    assert_eq!(loaded.agents.current_edge[1], 0);
    assert_eq!(loaded.agents.target_building[1], usize::MAX);
    assert_eq!(loaded.agents.next_replan_time[1], 9.5);
    assert_eq!(loaded.agents.planned_attach_node[0], 0);
    assert_eq!(loaded.agents.planned_detach_node[0], 1);
    assert_eq!(loaded.agents.planned_attach_lane_id[0], planned_lane_id);
    assert_eq!(loaded.agents.planned_detach_lane_id[0], planned_lane_id);
    assert_eq!(loaded.agents.planned_attach_lane_d[0], 3.5);
    assert_eq!(loaded.agents.planned_detach_lane_d[0], 7.5);
    assert_eq!(loaded.agents.access_flags[0], ACCESS_PLAN_VALID);
    assert_eq!(loaded.agents.next_replan_time[0], 9.5);
    assert_eq!(loaded.agents.sim_time, agents_sys.sim_time);
    assert_eq!(loaded.allocator.buildings[0].frontage_t, 0.5);
    assert!((loaded.allocator.buildings[0].service_funding_override - 0.65).abs() < 0.001);
    assert_eq!(
        loaded.allocator.buildings[0].profit_tax_budget_baseline,
        375.0
    );
    assert_eq!(loaded.allocator.buildings[0].last_day_profit, 125.0);
    assert_eq!(
        loaded.allocator.buildings[0].daily_household_sales_value,
        123.0
    );
    assert_eq!(
        loaded.allocator.buildings[0].daily_power_service_units,
        78.0
    );
    assert_eq!(loaded.allocator.buildings[0].daily_power_served_units, 77.0);
    assert_eq!(loaded.allocator.buildings[0].daily_activity_hours, 7.25);
    assert_eq!(loaded.allocator.buildings[0].recent_activity, 0.625);
    assert!(loaded.graph.traffic_counts().eq((0..graph.edge_count() as u32).map(|edge| 100 + edge)));
    assert_eq!(
        loaded.allocator.buildings[0].recent_power_service_units,
        79.0
    );
    assert_eq!(
        loaded.allocator.buildings[0].recent_power_served_units,
        76.0
    );
    assert_eq!(
        loaded.allocator.buildings[0].recent_household_sales_value,
        456.0
    );
    assert_eq!(loaded.treasury.balance, treasury.balance);
    assert_eq!(
        loaded.treasury.last_daily_business_profit_tax,
        treasury.last_daily_business_profit_tax
    );
    assert_eq!(
        loaded.treasury.last_daily_residential_property_tax,
        treasury.last_daily_residential_property_tax
    );
    assert_eq!(
        loaded.treasury.last_daily_commercial_property_tax,
        treasury.last_daily_commercial_property_tax
    );
    assert_eq!(
        loaded.treasury.last_daily_industrial_property_tax,
        treasury.last_daily_industrial_property_tax
    );
    assert_eq!(
        loaded.treasury.pending_business_profit_tax,
        treasury.pending_business_profit_tax
    );
    assert_eq!(
        loaded.treasury.pending_residential_property_tax,
        treasury.pending_residential_property_tax
    );
    assert_eq!(
        loaded.treasury.pending_commercial_property_tax,
        treasury.pending_commercial_property_tax
    );
    assert_eq!(
        loaded.treasury.pending_industrial_property_tax,
        treasury.pending_industrial_property_tax
    );
    assert!(
        (loaded.service_policy.electricity_funding - service_policy.electricity_funding).abs()
            < 0.001
    );
    assert!((loaded.fiscal_policy.pension_per_elder_per_day - 42.0).abs() < 0.001);
    assert!((loaded.fiscal_policy.child_support_per_child_per_day - 11.0).abs() < 0.001);
    assert!((loaded.fiscal_policy.income_tax_rate - 0.22).abs() < 0.001);
    assert_eq!(loaded.fiscal_policy.hospital_fee, 140.0);
    assert_eq!(loaded.budget_history.len(), 1);
    let loaded_budget = loaded.budget_history[0];
    assert_eq!(loaded_budget.day_index, 3);
    assert_eq!(loaded_budget.income, 120.0);
    assert_eq!(loaded_budget.expenses, 80.0);
    assert_eq!(loaded_budget.net, 40.0);
    assert_eq!(loaded_budget.treasury, 1_040.0);
    assert_eq!(loaded_budget.tax_income, 80.0);
    assert_eq!(loaded_budget.income_tax, 30.0);
    assert_eq!(loaded_budget.household_vat, 20.0);
    assert_eq!(loaded_budget.business_profit_tax, 12.0);
    assert_eq!(loaded_budget.property_tax, 18.0);
    assert_eq!(loaded_budget.residential_property_tax, 7.0);
    assert_eq!(loaded_budget.commercial_property_tax, 6.0);
    assert_eq!(loaded_budget.industrial_property_tax, 5.0);
    assert_eq!(loaded_budget.unemployment_benefits, 4.0);
    assert_eq!(loaded_budget.pensions, 5.0);
    assert_eq!(loaded_budget.child_support, 1.0);
    assert_eq!(loaded_budget.food_aid, 2.5);
    assert_eq!(loaded_budget.hospital_fees, 280.0);
    assert_eq!(loaded_budget.power_coverage, 0.95);
    assert_eq!(loaded_budget.electricity_net, 10.0);
    assert_eq!(loaded_budget.electricity_consumption_cost, 12.5);
    let packaged_food = catalog
        .resource_runtime_id_for_id("packaged_food")
        .expect("packaged food resource");
    assert_eq!(
        loaded.allocator.buildings[0].inventory_units(packaged_food),
        42.0
    );
    assert_eq!(
        format!("{:?}", loaded.logistics.shipments),
        format!("{:?}", logistics.shipments)
    );
    assert_eq!(
        loaded.logistics.shipments[0].destination,
        ShipmentEndpoint::Building(0)
    );
    assert_eq!(
        loaded.logistics.request_failures.get(&FreightRequestKey {
            destination_building_id: 0,
            resource_runtime_id: household_supplies,
        }),
        Some(&FreightRequestFailure {
            failures: 2,
            terminal: true,
        })
    );
    assert_eq!(loaded.logistics.shipments[0].freight_cost, 16.0);
    assert_eq!(loaded.logistics.supplier_roll.saved(), supplier_roll);
    assert_eq!(loaded.logistics.next_shipment_id, 5);
    assert_eq!(
        loaded.logistics.freight_requests,
        logistics.freight_requests
    );
}

// `PARCEL-12` round Z3a, decision D5: a building whose saved land is in the retired zoning lots'
// range (non-zero, below bit 62) is refused at load by name; the save's own writer never makes
// one, so the test writes the old id into the saved row.
#[test]
fn a_building_on_a_retired_zoning_lot_is_refused_by_name() {
    let config = WorldConfig::new(256.0, 256.0, 10.0, 10.0);
    let time = TimeSystem::new();
    let terrain = TerrainSystem::from_world_config(&config);
    let water = WaterSystem::from_world_config(&config);
    let resource_deposits = ResourceDepositSystem::from_world_config(&config);
    let pollution = PollutionSystem::new(&config);
    let noise = NoiseSystem::new(&config);
    let demand = DemandSystem::new();
    let mut graph = RegionGraph::new();
    let n0 = graph.add_node(Vector3::new(-60.0, 0.0, 0.0), NodeType::Junction);
    let n1 = graph.add_node(Vector3::new(60.0, 0.0, 0.0), NodeType::Junction);
    let edge_id = graph.add_edge(Edge {
        sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
        parking: Default::default(),
        start_node: n0,
        end_node: n1,
        primary_type: TransitType::Road,
        allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
        class: EdgeClass::Standard,
        width: 7.0,
        fwd_lanes: 1,
        bkw_lanes: 1,
        speed_limit: DEFAULT_URBAN_ROAD_SPEED_MS,
        base_cost: 120.0,
        physical_length: 120.0,
        start_clip: 0.0,
        end_clip: 0.0,
        geometry: vec![Vector3::new(-60.0, 0.0, 0.0), Vector3::new(60.0, 0.0, 0.0)],
        physical_geometry: vec![Vector3::new(-60.0, 0.0, 0.0), Vector3::new(60.0, 0.0, 0.0)],
        deleted: false,
        no_building_spawn: false,
        no_street_lights: false,
        gravel: false,
        vehicle_frontage_access: VehicleFrontageAccess::BothSides,
        median: None,
        pocket: None,
        sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
        roundabout: None,
    });

    let profiles = crate::simulation::zoning::load_builtin_profile_registry().unwrap();
    let residential_profile = profiles
        .default_runtime_id_for_zone_type(ZoneType::Residential)
        .expect("residential runtime id");

    let mut allocator = BuildingAllocator::new();
    let residential_asset = register_test_asset(
        &mut allocator,
        "test",
        "legacy_overlap_residential",
        ZoneClass::Residential,
    );
    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    allocator.buildings.push(Building {
        build_generation: 0,
        center_x: 0.0,
        center_y: 0.0,
        support_height_m: 0.0,
        width_cells: 2,
        depth_cells: 2,
        zone_profile_runtime_id: residential_profile,
        parcel_id: LandId::NONE,
        applicant_seed: 0,
        zone_type: ZoneType::Residential,
        facing_dir: Vector2::new(0.0, 1.0),
        frontage_t: 0.5,
        side_offset: 1.0,
        front_gap_m: [0.0; 3],
        budget_distress: false,
        plot_choice: None,
        is_deserted: false,
        edge_idx: edge_id,
        side: 1,
        cell_x: 0,
        cell_y: 0,
        occupancy: 0,
        worker_count: 0,
        schooled_workers: [0; 2],
        ill_workers: 0,
        enrolled: 0,
        patients: 0,
        service_funding_override: -1.0,
        asset_id: residential_asset,
        level: 1,
        construction_total_hours: 0,
        construction_complete_slot: 0,
        broken: false,
        economy_profile_runtime_id: 0,
        economy_broken: false,
        resource_inventory: vec![0.0; catalog.resource_count()],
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
        daily_activity_hours: 7.25,
        recent_activity: 0.625,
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

    let households = HouseholdSystem::new();
    let logistics = ShipmentSystem::new();
    let resource_extraction = ResourceExtractionSystem::new();
    let agriculture = AgricultureSystem::new();
    let agents_sys = AgentSystem::new();
    let mut network_sys = TransitNetwork::new();
    network_sys.lane_system.rebuild(&mut graph);
    let treasury = CityTreasury::new(1_000.0);
    let service_policy = CityServicePolicy::default();
    let fiscal_policy = CityFiscalPolicy::default();
    let budget_history = VecDeque::new();
    let pending_demand_spawns = VecDeque::new();

    let path = temp_path("retired_lot_land");
    save_to_sqlite(
        &path,
        SaveGameView {
            parking: &Default::default(),
            camera: None,
            saved_at_unix: 0,
            garbage: &Default::default(),
                services: "",
            config: &config,
            vegetation_edits: &Default::default(),
            vegetation: &crate::simulation::vegetation::VegetationConfig::default(),
            time: &time,
            weather: &WeatherState::default(),
            terrain: &terrain,
            water: &water,
            resource_deposits: &resource_deposits,
            biome_map: &crate::simulation::biome::BiomeMap::from_world_config(&config),
            graph: &graph,
            parcels: &ParcelBook::new(WorldFrame::of_world(&config)),
            pollution: &pollution,
            noise: &noise,
            demand: &demand,
            pending_demand_spawns: &pending_demand_spawns,
            scheduler: crate::simulation::save::SavedScheduler::default(),
            allocator: &allocator,
            households: &households,
            logistics: &logistics,
            resource_extraction: &resource_extraction,
            agriculture: &agriculture,
            agents: &agents_sys,
            network: &network_sys,
            treasury: &treasury,
            service_policy: &service_policy,
            fiscal_policy: &fiscal_policy,
            budget_history: &budget_history,
        },
    )
    .expect("save");

    let conn = rusqlite::Connection::open(&path).expect("open saved sqlite");
    conn.execute("UPDATE buildings SET parcel_id = 1", []).unwrap();
    match load_from_sqlite(&path, &allocator.registry) {
        Ok(_) => panic!("a building on a retired zoning lot loaded"),
        Err(err) => assert!(
            err.to_string()
                .contains("building 0 stands on the retired zoning lot 1"),
            "{err}"
        ),
    }
    drop(conn);
    fs::remove_file(&path).ok();
}

#[test]
#[ignore = "manual matched release benchmark for save reference bookkeeping"]
fn benchmark_snapshot_reference_bookkeeping() {
    use std::hint::black_box;
    use std::time::Instant;

    let (graph, edge_id) = snapshot_test_graph();
    let mut allocator = BuildingAllocator::new();
    let building = snapshot_test_building(edge_id, 0, String::new());
    for count in [1_024, 8_192, 65_536] {
        // Isolated serialization input: no placement, zoning, routing or per-agent setup.
        allocator.buildings.resize(count, building.clone());
        let maps = build_snapshot_maps(&graph, &allocator).unwrap();
        for index in [0, count / 2, count - 1] {
            assert_eq!(optional_building_to_db(index, &maps).unwrap(), index as i64);
        }
        assert_eq!(
            optional_building_to_db(usize::MAX, &maps).unwrap(),
            NONE_REF
        );
        assert!(optional_building_to_db(count, &maps).is_err());
        let mut build_samples = Vec::with_capacity(11);
        let mut reference_samples = Vec::with_capacity(11);
        for sample in 0..14 {
            let start = Instant::now();
            for _ in 0..20 {
                black_box(
                    build_snapshot_maps(black_box(&graph), black_box(&allocator)).unwrap(),
                );
            }
            let build_ms = start.elapsed().as_secs_f64() * 1000.0 / 20.0;
            let start = Instant::now();
            for _ in 0..20 {
                // Six references per building approximates household/member save references.
                for reference in 0..count * 6 {
                    black_box(
                        optional_building_to_db(black_box(reference % count), black_box(&maps))
                            .unwrap(),
                    );
                }
            }
            let references_ms = start.elapsed().as_secs_f64() * 1000.0 / 20.0;
            if sample >= 3 {
                build_samples.push(build_ms);
                reference_samples.push(references_ms);
            }
        }
        build_samples.sort_by(f64::total_cmp);
        reference_samples.sort_by(f64::total_cmp);
        eprintln!(
            "snapshot_references buildings={count} build_ms={:.6} references_ms={:.6}",
            build_samples[5], reference_samples[5]
        );
    }
}

#[test]
fn sqlite_graph_rejects_malformed_references_before_publication() {
    let (graph, _) = snapshot_test_graph();
    let allocator = BuildingAllocator::new();
    let maps = build_snapshot_maps(&graph, &allocator).unwrap();
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    let tx = conn.transaction().unwrap();
    network::save_network(&tx, &graph, &maps, 0).unwrap();
    tx.commit().unwrap();
    let mut accepted_corruptions = Vec::new();
    for column in ["allowed_types", "fwd_lanes", "bkw_lanes"] {
        conn.execute(
            &format!("UPDATE network_edges SET {column} = {column} + 256"),
            [],
        )
        .unwrap();
        if network::load_graph(&conn).is_ok() {
            accepted_corruptions.push(format!("{column} overflow"));
        }
        conn.execute(
            &format!("UPDATE network_edges SET {column} = {column} - 256"),
            [],
        )
        .unwrap();
    }
    conn.execute(
        "UPDATE network_edge_geometry SET point_index = point_index + 10",
        [],
    )
    .unwrap();
    if network::load_graph(&conn).is_ok() {
        accepted_corruptions.push("geometry sequence gap".to_owned());
    }
    conn.execute(
        "UPDATE network_edge_geometry SET point_index = point_index - 10",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO network_edge_geometry VALUES (10, 0, 1.0, 0.0, 0.0, 0)",
        [],
    )
    .unwrap();
    if network::load_graph(&conn).is_ok() {
        accepted_corruptions.push("orphan geometry".to_owned());
    }
    conn.execute("DELETE FROM network_edge_geometry WHERE edge_id = 10", [])
        .unwrap();
    // A bad endpoint used to panic while mutating the graph's adjacency index.
    conn.execute("UPDATE network_edges SET end_node = 100", [])
        .unwrap();
    let invalid_endpoint =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| network::load_graph(&conn)));
    assert!(
        matches!(invalid_endpoint, Ok(Err(_))),
        "bad endpoint must return a load error"
    );
    assert!(
        accepted_corruptions.is_empty(),
        "accepted malformed graph fields: {accepted_corruptions:?}"
    );
}

#[test]
#[ignore = "manual matched release benchmark for graph loading and index construction"]
fn benchmark_sqlite_graph_loading() {
    use std::hint::black_box;
    use std::time::Instant;

    let (template, _) = snapshot_test_graph();
    for count in [1_024, 8_192] {
        let mut graph = RegionGraph::new();
        for index in 0..count {
            let start = Vector3::new(
                (index % 128) as f32 * 40.0,
                0.0,
                (index / 128) as f32 * 40.0,
            );
            let end = start + Vector3::new(20.0, 0.0, 0.0);
            let mut edge = template.edge(0).clone();
            edge.start_node = graph.add_node(start, NodeType::Junction);
            edge.end_node = graph.add_node(end, NodeType::Junction);
            edge.geometry = vec![start, end];
            edge.physical_geometry = edge.geometry.clone();
            edge.physical_length = 20.0;
            edge.base_cost = 20.0 / edge.speed_limit;
            graph.add_edge(edge);
        }
        let allocator = BuildingAllocator::new();
        let maps = build_snapshot_maps(&graph, &allocator).unwrap();
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        let tx = conn.transaction().unwrap();
        network::save_network(&tx, &graph, &maps, 0).unwrap();
        tx.commit().unwrap();
        // Verify the load's indexed products independently of the timed repetitions.
        let loaded = network::load_graph(&conn).unwrap();
        assert_eq!(loaded.node_count(), count * 2);
        assert_eq!(loaded.edge_count(), count);
        let index = count / 2;
        let edge = loaded.edge(index);
        let position = loaded.node(edge.start_node).pos;
        assert_eq!(loaded.node_adjacency(edge.start_node), &[index]);
        assert_eq!(
            loaded.find_node_within(position, 0.1),
            Some(edge.start_node)
        );
        assert_eq!(loaded.get_edges_near_point(position, 0.1), vec![index]);
        let mut samples = Vec::with_capacity(11);
        for sample in 0..14 {
            let start = Instant::now();
            for _ in 0..3 {
                black_box(network::load_graph(black_box(&conn)).unwrap());
            }
            if sample >= 3 {
                samples.push(start.elapsed().as_secs_f64() * 1000.0 / 3.0);
            }
        }
        samples.sort_by(f64::total_cmp);
        eprintln!("sqlite_graph edges={count} load_ms={:.6}", samples[5]);
    }
}

// A road edit that rebuilds the junction lane a walker is crossing leaves it in the network at
// the junction node with no edge, lane or path, and the next movement pass replans from the node.
// A load keeps it there, as the running game does, instead of sending it to its destination.
#[test]
fn a_loaded_walker_at_a_node_without_an_edge_replans_from_the_node() {
    use crate::simulation::network::types::NodeType;
    let mut graph = RegionGraph::new();
    let node = graph.add_node(godot::prelude::Vector3::ZERO, NodeType::Junction);
    let mut allocator = BuildingAllocator::new();
    allocator.buildings.push(snapshot_test_building(
        usize::MAX,
        0,
        "test:home".to_owned(),
    ));
    let mut agents = AgentSystem::new();
    let walker = agents.spawn_housed_agent(0, 0.0, 0.0);
    agents.transit[walker] = TRANSIT_NETWORK;
    agents.transit_mode[walker] = MODE_WALK;
    agents.current_building[walker] = usize::MAX;
    agents.target_building[walker] = 0;
    agents.current_node[walker] = node;
    agents.current_edge[walker] = usize::MAX;
    agents.current_lane_id[walker] = usize::MAX;
    agents.current_path[walker].clear();
    agents::validate_loaded_agents(&mut agents, &graph, &allocator).unwrap();
    assert_eq!(agents.transit[walker], TRANSIT_NETWORK);
    assert_eq!(agents.current_node[walker], node);
    assert_eq!(agents.current_building[walker], usize::MAX);
    assert_eq!(agents.target_building[walker], 0);
}

// A truck at its access mouth waiting to join its lane after the give-up time with no place held
// there keeps `NO_JOIN_HOLD` in its `lane_distance` (`TRAFFIC-45`). A save and load keep it at
// its mouth on its way out, as the running game does; the load used to read the negative
// distance as a broken row and send the truck into its destination (`SAVE-19`).
#[test]
fn a_vehicle_waiting_to_join_without_a_hold_loads_at_its_mouth() {
    use crate::simulation::economy::agents::TRANSIT_ACCESS_EGRESS;
    use crate::simulation::economy::agents::tick::{CROSSING_GIVE_UP_S, NO_JOIN_HOLD};
    let (graph, edge) = snapshot_test_graph();
    let mut allocator = BuildingAllocator::new();
    for asset in ["test:factory", "test:shop"] {
        allocator
            .buildings
            .push(snapshot_test_building(edge, 0, asset.to_owned()));
    }
    let mut agents = AgentSystem::new();
    let truck = agents.spawn_housed_agent(usize::MAX, 3.0, 4.0);
    agents.transit[truck] = TRANSIT_ACCESS_EGRESS;
    agents.transit_mode[truck] = MODE_CAR;
    agents.current_building[truck] = 0;
    agents.target_building[truck] = 1;
    agents.planned_attach_node[truck] = 0;
    agents.planned_attach_lane_id[truck] = 0;
    agents.planned_attach_lane_d[truck] = 5.0;
    agents.planned_detach_node[truck] = 1;
    agents.planned_detach_lane_id[truck] = 1;
    agents.planned_detach_lane_d[truck] = 10.0;
    agents.access_flags[truck] = ACCESS_PLAN_VALID;
    agents.current_path[truck] = vec![0, 1];
    agents.current_path_index[truck] = 1;
    agents.crossing_wait_s[truck] = CROSSING_GIVE_UP_S + 1.0;
    agents.lane_distance[truck] = NO_JOIN_HOLD;
    let maps = build_snapshot_maps(&graph, &allocator).unwrap();
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(schema::SCHEMA).unwrap();
    let tx = conn.transaction().unwrap();
    agents::save_agents(&tx, &agents, &graph, &TransitNetwork::new(), &maps).unwrap();
    tx.commit().unwrap();
    let mut loaded = agents::load_agents(&conn, 0.0).unwrap();
    agents::validate_loaded_agents(&mut loaded, &graph, &allocator).unwrap();
    assert_eq!(loaded.transit[truck], TRANSIT_ACCESS_EGRESS);
    assert_eq!(
        (loaded.current_building[truck], loaded.target_building[truck]),
        (0, 1)
    );
    assert_eq!(loaded.lane_distance[truck].to_bits(), NO_JOIN_HOLD.to_bits());
    assert_eq!((loaded.pos_x[truck], loaded.pos_y[truck]), (3.0, 4.0));
    assert_eq!(loaded.access_flags[truck], ACCESS_PLAN_VALID);
    assert_eq!(
        (loaded.planned_attach_lane_id[truck], loaded.planned_detach_lane_id[truck]),
        (0, 1)
    );
    assert_eq!(loaded.crossing_wait_s[truck], CROSSING_GIVE_UP_S + 1.0);
}

// Open question 13: a save holding a bend whose first arm cannot hold the crossing loads, with
// the crossing on the other arm.
#[test]
fn a_bend_whose_crossing_moved_to_its_second_arm_loads() {
    use crate::simulation::network::roadbed::fixtures::bend;
    let graph = bend(9.0, 120.0, true);
    let maps =
        build_snapshot_maps(&graph, &BuildingAllocator::new()).unwrap();
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    let tx = conn.transaction().unwrap();
    network::save_network(&tx, &graph, &maps, 0).unwrap();
    tx.commit().unwrap();
    let loaded = network::load_graph(&conn).unwrap();
    let mut transit = TransitNetwork::new();
    network::rebuild_loaded_graph_runtime(&loaded, &mut transit).unwrap();
    assert!(transit.roadbed.failed_nodes().is_empty());
    let piece = transit.roadbed.node_piece(0).expect("bend node piece");
    let crossing: Vec<usize> = piece
        .layout()
        .arms
        .iter()
        .filter(|arm| arm.crosswalk.is_some())
        .map(|arm| arm.key.edge)
        .collect();
    assert_eq!(crossing, [1]);
}

// A save whose junction a commit would reject fails the load with the typed error
// (`ROAD-68-E`), with every arm grounded or with a bridge arm: a load repairs neither
// (`ROAD-68` open question 37, save compatibility). The T's south arm is shorter than the profile solve's 2 m sample, which leaves a junction without
// a plane; its layout fails first (`ArmTooShort`), so the load's plane check
// (`unpinned_nodes`) finds no node whose piece built without a plane.
#[test]
fn a_saved_junction_a_commit_would_reject_fails_the_load() {
    use crate::simulation::network::roadbed::fixtures::{connect, point};
    use crate::simulation::network::types::{EdgeClass, NodeType};
    for bridge in [false, true] {
        let mut graph = RegionGraph::new();
        let center = graph.add_node(point(0.0, 0.0, true), NodeType::Junction);
        let west = graph.add_node(point(-60.0, 0.0, true), NodeType::Junction);
        let east = graph.add_node(point(60.0, 0.0, true), NodeType::Junction);
        let south = graph.add_node(point(0.0, 1.5, true), NodeType::Junction);
        connect(&mut graph, west, center, 7.0, true);
        let east_edge = connect(&mut graph, center, east, 7.0, true);
        connect(&mut graph, south, center, 7.0, true);
        if bridge {
            graph.edge_mut(east_edge).class = EdgeClass::Bridge;
        }
        graph.rebuild_intersection_clips();
        let maps =
            build_snapshot_maps(&graph, &BuildingAllocator::new()).unwrap();
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        let tx = conn.transaction().unwrap();
        network::save_network(&tx, &graph, &maps, 0).unwrap();
        tx.commit().unwrap();
        let loaded = network::load_graph(&conn).unwrap();
        let mut transit = TransitNetwork::new();
        let error = network::rebuild_loaded_graph_runtime(&loaded, &mut transit)
            .expect_err("the junction fails the load")
            .to_string();
        assert!(
            error.contains("node 0 piece did not build") && error.contains("ArmTooShort"),
            "bridge {bridge}: {error}"
        );
        assert!(transit.roadbed.unpinned_nodes(&loaded).is_empty());
    }
}

// A save holding a road steeper than the 1:3 maximum fails the load with `road_too_steep`, the
// rule an edit meets, rather than loading as saved or re-graded (`ROAD-68` open question 37,
// decided 2026-10-26); the same road at 30% loads. The climbing road is edge 1, beside a flat
// edge 0.
#[test]
fn a_saved_road_steeper_than_one_in_three_fails_the_load() {
    use crate::simulation::network::roadbed::fixtures::road_edge;
    use crate::simulation::network::types::NodeType;
    for (grade, refused) in [(0.30_f32, false), (0.40, true)] {
        let mut graph = RegionGraph::new();
        for (z, rise) in [(0.0, 0.0), (100.0, grade)] {
            let points: Vec<_> = (0..4)
                .map(|i| {
                    let x = 20.0 * i as f32;
                    Vector3::new(x, rise * x, z)
                })
                .collect();
            let start = graph.add_node(points[0], NodeType::Junction);
            let end = graph.add_node(points[3], NodeType::Junction);
            graph.add_edge(road_edge(start, end, points, 7.0));
        }
        let maps =
            build_snapshot_maps(&graph, &BuildingAllocator::new()).unwrap();
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        let tx = conn.transaction().unwrap();
        network::save_network(&tx, &graph, &maps, 0).unwrap();
        tx.commit().unwrap();
        let loaded = network::load_graph(&conn).unwrap();
        let mut transit = TransitNetwork::new();
        let result = network::rebuild_loaded_graph_runtime(&loaded, &mut transit);
        if refused {
            let error = result.expect_err("the steep road fails the load").to_string();
            assert!(
                error.contains("edge 1 climbs at 40.0%") && error.contains("(road_too_steep)"),
                "{error}"
            );
        } else {
            result.unwrap();
        }
    }
}

// `ROAD-74`, save format 110: crossing overrides round-trip through `road_crosswalks`, both
// values, in key order; an override on an arm its node no longer has is not saved; a row naming
// an edge that is not an arm of its node does not load.
#[test]
fn crosswalk_overrides_round_trip_through_their_table() {
    let (mut graph, edge) = snapshot_test_graph();
    let start = graph.edge(edge).start_node;
    let end = graph.edge(edge).end_node;
    graph.set_crosswalk_override(start, edge, true);
    graph.set_crosswalk_override(end, edge, false);
    // Stale: edge 7 is not an arm of `end` (nor an edge at all).
    graph.set_crosswalk_override(end, 7, true);
    let maps = build_snapshot_maps(&graph, &BuildingAllocator::new()).unwrap();
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    let tx = conn.transaction().unwrap();
    network::save_network(&tx, &graph, &maps, 0).unwrap();
    tx.commit().unwrap();
    let rows: i64 = conn
        .query_row("SELECT count(*) FROM road_crosswalks", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 2);
    let loaded = network::load_graph(&conn).unwrap();
    assert_eq!(loaded.node(0).crosswalk_overrides.get(&0), Some(&true));
    assert_eq!(loaded.node(1).crosswalk_overrides.get(&0), Some(&false));
    assert_eq!(loaded.node(1).crosswalk_overrides.len(), 1);
    conn.execute_batch("UPDATE road_crosswalks SET edge_id = 999")
        .unwrap();
    assert!(network::load_graph(&conn).is_err());
}

// `ROAD-124`: a retired node is a hole without an alias. The save writes no row for it, and the
// load retires the hole again (out of the node grid, never found).
#[test]
fn a_retired_node_round_trips_as_a_hole_without_an_alias() {
    let (mut graph, _) = snapshot_test_graph();
    let retired = graph.add_node(Vector3::new(0.0, 0.0, 60.0), NodeType::Junction);
    let last = graph.add_node(Vector3::new(0.0, 0.0, 90.0), NodeType::Junction);
    graph.retire_node(retired);
    assert_eq!(graph.find_node_within(Vector3::new(0.0, 0.0, 60.0), 1.0), None);
    let maps = build_snapshot_maps(&graph, &BuildingAllocator::new()).unwrap();
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    let tx = conn.transaction().unwrap();
    network::save_network(&tx, &graph, &maps, 0).unwrap();
    tx.commit().unwrap();
    let rows = |table: &str| -> i64 {
        conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| row.get(0))
            .unwrap()
    };
    assert_eq!((rows("network_nodes"), rows("network_node_aliases")), (3, 0));
    let loaded = network::load_graph(&conn).unwrap();
    assert_eq!(loaded.node_count(), graph.node_count());
    assert!(loaded.is_retired_node(retired) && !loaded.is_retired_node(last));
    assert_eq!(loaded.get_valid_node(retired), retired);
    assert_eq!(loaded.node_grid_cells(), graph.node_grid_cells());
    assert_eq!(loaded.find_node_within(Vector3::new(0.0, 0.0, 60.0), 1.0), None);
}

// `ROAD-80`, save format 111: a median round-trips through `network_edges`' two columns, a road
// without one saves style 0 and width 0, and a median no stroke could build does not load.
#[test]
fn medians_round_trip_through_the_edge_table() {
    let (mut graph, edge) = snapshot_test_graph();
    let save = |graph: &RegionGraph| {
        let maps =
            build_snapshot_maps(graph, &BuildingAllocator::new()).unwrap();
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        let tx = conn.transaction().unwrap();
        network::save_network(&tx, graph, &maps, 0).unwrap();
        tx.commit().unwrap();
        conn
    };
    let conn = save(&graph);
    let columns: (i64, f64) = conn
        .query_row(
            "SELECT median_style, median_width FROM network_edges",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(columns, (0, 0.0));
    assert_eq!(network::load_graph(&conn).unwrap().edge(edge).median, None);
    for (style, width) in [(1, 1.5), (2, 6.0), (3, 2.0)] {
        let median = crate::simulation::network::graph::RoadMedian::from_tool(style, width)
            .unwrap();
        graph.edge_mut(edge).median = median;
        let conn = save(&graph);
        assert_eq!(network::load_graph(&conn).unwrap().edge(edge).median, median);
        for bad in [
            "UPDATE network_edges SET median_style = 9",
            "UPDATE network_edges SET median_width = 40.0",
            "UPDATE network_edges SET bkw_lanes = 0",
        ] {
            let conn = save(&graph);
            conn.execute_batch(bad).unwrap();
            assert!(network::load_graph(&conn).is_err(), "{bad} loaded");
        }
    }
}

// `ROAD-95`, save format 115: a turn pocket round-trips through `network_edges`' two columns and
// its transition through node type 6, and the loaded pair builds the same lanes and connectors
// bit for bit; a pocket no pocket edit could build does not load.
#[test]
fn pockets_round_trip_through_the_edge_table() {
    use crate::simulation::network::graph::RoadPocket;
    use crate::simulation::network::lanes::LaneSystem;
    use crate::simulation::network::roadbed::EdgeEnd;
    use crate::simulation::network::roadbed::fixtures::t_right_pocket;
    let mut graph = t_right_pocket();
    let save = |graph: &RegionGraph| {
        let maps =
            build_snapshot_maps(graph, &BuildingAllocator::new()).unwrap();
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        let tx = conn.transaction().unwrap();
        network::save_network(&tx, graph, &maps, 0).unwrap();
        tx.commit().unwrap();
        conn
    };
    let conn = save(&graph);
    let columns: Vec<(i64, i64)> = conn
        .prepare("SELECT pocket_end, pocket_roles FROM network_edges ORDER BY edge_id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(columns, [(0, 0), (2, 2), (0, 0), (0, 0)]);
    let node_type: i64 = conn
        .query_row("SELECT node_type FROM network_nodes WHERE node_id = 1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(node_type, 6);
    let mut loaded = network::load_graph(&conn).unwrap();
    assert_eq!(
        loaded.edge(1).pocket,
        RoadPocket::of(EdgeEnd::End, false, true)
    );
    assert!(loaded.is_lane_transition(1));
    let (mut lanes, mut loaded_lanes) = (LaneSystem::new(), LaneSystem::new());
    lanes.rebuild(&mut graph);
    loaded_lanes.rebuild(&mut loaded);
    assert_eq!(lanes.lanes.len(), loaded_lanes.lanes.len());
    for (lane, loaded) in lanes.lanes.iter().zip(&loaded_lanes.lanes) {
        let bits = |points: &[Vector3]| {
            points
                .iter()
                .map(|p| [p.x, p.y, p.z].map(f32::to_bits))
                .collect::<Vec<_>>()
        };
        assert_eq!(bits(&lane.geometry), bits(&loaded.geometry));
        assert_eq!(
            lane.next_lanes.iter().collect::<Vec<_>>(),
            loaded.next_lanes.iter().collect::<Vec<_>>()
        );
    }
    for bad in [
        "UPDATE network_edges SET pocket_roles = 0 WHERE edge_id = 1",
        "UPDATE network_edges SET pocket_roles = 4 WHERE edge_id = 1",
        "UPDATE network_edges SET pocket_end = 3 WHERE edge_id = 1",
        "UPDATE network_edges SET fwd_lanes = 1 WHERE edge_id = 1",
        "UPDATE network_edges SET class = 1 WHERE edge_id = 1",
        "UPDATE network_nodes SET node_type = 7 WHERE node_id = 1",
    ] {
        let conn = save(&graph);
        conn.execute_batch(bad).unwrap();
        assert!(network::load_graph(&conn).is_err(), "{bad} loaded");
    }
    // Round R5c1: a left role on the undivided two-way road loads (a kerb pocket, as a right one).
    let conn = save(&graph);
    conn.execute_batch("UPDATE network_edges SET pocket_roles = 1 WHERE edge_id = 1")
        .unwrap();
    assert_eq!(
        network::load_graph(&conn).unwrap().edge(1).pocket,
        RoadPocket::of(EdgeEnd::End, true, false)
    );

    // Round R5b1: a left pocket's edge stores its narrowed median (1.5 m, below grass's 2 m
    // minimum), which loads because its base road's (5 m) is valid; a stub the base road could
    // not have had, or a left pocket without a raised median, fails the file.
    let graph = crate::simulation::network::roadbed::fixtures::four_way_2x2_left_pocket();
    let conn = save(&graph);
    let mut loaded = network::load_graph(&conn).unwrap();
    assert_eq!(loaded.edge(1).median, graph.edge(1).median);
    assert_eq!(loaded.edge(1).pocket, graph.edge(1).pocket);
    let (mut graph, mut lanes, mut loaded_lanes) = (graph, LaneSystem::new(), LaneSystem::new());
    lanes.rebuild(&mut graph);
    loaded_lanes.rebuild(&mut loaded);
    assert_eq!(lanes.lanes.len(), loaded_lanes.lanes.len());
    for (lane, loaded) in lanes.lanes.iter().zip(&loaded_lanes.lanes) {
        assert_eq!(lane.geometry, loaded.geometry);
    }
    for bad in [
        "UPDATE network_edges SET median_width = 0.2 WHERE edge_id = 1",
        "UPDATE network_edges SET median_style = 1 WHERE edge_id = 1",
        "UPDATE network_edges SET median_width = 1.5 WHERE edge_id = 0",
    ] {
        let conn = save(&graph);
        conn.execute_batch(bad).unwrap();
        assert!(network::load_graph(&conn).is_err(), "{bad} loaded");
    }
}

// `ROAD-107`, save format 116: a road's sidewalk sides round-trip through `network_edges`'
// `sidewalks` column (0 none, 1 left, 2 right, 3 both), and the loaded one-sided road builds the
// same lanes bit for bit; a code outside 0-3, sidewalks on a walkway, or a mask that disagrees
// with the road's `FOOT` flag does not load.
#[test]
fn sidewalk_sides_round_trip_through_the_edge_table() {
    use crate::simulation::network::graph::SidewalkSides;
    use crate::simulation::network::lanes::LaneSystem;
    use crate::simulation::network::roadbed::fixtures::{footpath_fixtures, t_junction};
    let mut graph = t_junction(false);
    graph.edge_mut(0).set_sidewalks(SidewalkSides::LEFT);
    graph.edge_mut(1).set_sidewalks(SidewalkSides::RIGHT);
    graph.edge_mut(2).set_sidewalks(SidewalkSides::NONE);
    let save = |graph: &RegionGraph| {
        let maps =
            build_snapshot_maps(graph, &BuildingAllocator::new()).unwrap();
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        let tx = conn.transaction().unwrap();
        network::save_network(&tx, graph, &maps, 0).unwrap();
        tx.commit().unwrap();
        conn
    };
    let conn = save(&graph);
    let column: Vec<i64> = conn
        .prepare("SELECT sidewalks FROM network_edges ORDER BY edge_id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(column, [1, 2, 0]);
    let mut loaded = network::load_graph(&conn).unwrap();
    for edge in 0..3 {
        assert_eq!(loaded.edge(edge).sidewalks, graph.edge(edge).sidewalks);
        assert_eq!(loaded.edge(edge).allowed_types, graph.edge(edge).allowed_types);
    }
    let (mut lanes, mut loaded_lanes) = (LaneSystem::new(), LaneSystem::new());
    lanes.rebuild(&mut graph);
    loaded_lanes.rebuild(&mut loaded);
    assert_eq!(lanes.lanes.len(), loaded_lanes.lanes.len());
    for (lane, loaded) in lanes.lanes.iter().zip(&loaded_lanes.lanes) {
        assert_eq!((lane.edge_id, lane.lane_idx), (loaded.edge_id, loaded.lane_idx));
        assert_eq!(lane.geometry, loaded.geometry);
    }
    for bad in [
        "UPDATE network_edges SET sidewalks = 4 WHERE edge_id = 0",
        "UPDATE network_edges SET sidewalks = -1 WHERE edge_id = 0",
        // Walked without a side, and a side without being walked.
        "UPDATE network_edges SET sidewalks = 0 WHERE edge_id = 0",
        "UPDATE network_edges SET sidewalks = 3 WHERE edge_id = 2",
    ] {
        let conn = save(&graph);
        conn.execute_batch(bad).unwrap();
        assert!(network::load_graph(&conn).is_err(), "{bad} loaded");
    }
    // A walkway has no sidewalk: its footpath is not one.
    let (_, paths) = footpath_fixtures(false).swap_remove(0);
    let path = (0..paths.edge_count())
        .find(|&edge| paths.edge(edge).fwd_lanes == 0)
        .unwrap();
    let conn = save(&paths);
    conn.execute_batch(&format!(
        "UPDATE network_edges SET sidewalks = 1 WHERE edge_id = {path}"
    ))
    .unwrap();
    assert!(network::load_graph(&conn).is_err());
}

#[test]
fn sidewalk_widths_round_trip_through_the_edge_table() {
    use crate::simulation::network::graph::SidewalkWidths;
    use crate::simulation::network::roadbed::{RoadProfile, fixtures};

    let mut current = fixtures::t_junction(false);
    let widths = SidewalkWidths::new(4.0, 2.5).unwrap();
    current.edge_mut(1).sidewalk_widths = widths;
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    let maps = build_snapshot_maps(&current, &BuildingAllocator::new()).unwrap();
    let tx = conn.transaction().unwrap();
    tx.execute("INSERT INTO save_meta VALUES (?1, 0, 'test')", [SAVE_VERSION])
        .unwrap();
    network::save_network(&tx, &current, &maps, 0).unwrap();
    tx.commit().unwrap();
    let loaded = network::load_graph(&conn).unwrap();
    assert_eq!(loaded.edge(1).sidewalk_widths, widths);
    assert_eq!(
        RoadProfile::for_edge(loaded.edge(1)),
        RoadProfile::for_edge(current.edge(1))
    );
    conn.execute(
        "UPDATE network_edges SET sidewalk_right_m = 1.25 WHERE edge_id = 1",
        [],
    )
    .unwrap();
    assert!(network::load_graph(&conn).is_err());
}

// `ROAD-153`: cycling is saved beside the sidewalk sides; a row from before it loads as walking
// only, and cycling on too narrow a path is refused.
#[test]
fn cycling_round_trips_through_the_edge_table() {
    use crate::simulation::network::graph::{SidewalkSides, SidewalkWidths};
    use crate::simulation::network::roadbed::fixtures;

    let mut current = fixtures::t_junction(false);
    let widths = SidewalkWidths::new(4.0, 3.5).unwrap();
    current.edge_mut(1).sidewalk_widths = widths.with_cycling(SidewalkSides::LEFT);
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    let maps = build_snapshot_maps(&current, &BuildingAllocator::new()).unwrap();
    let tx = conn.transaction().unwrap();
    tx.execute(
        "INSERT INTO save_meta VALUES (?1, 0, 'test')",
        [SAVE_VERSION],
    )
    .unwrap();
    network::save_network(&tx, &current, &maps, 0).unwrap();
    tx.commit().unwrap();
    let loaded = network::load_graph(&conn).unwrap();
    assert_eq!(
        loaded.edge(1).sidewalk_widths,
        current.edge(1).sidewalk_widths
    );
    assert_eq!(
        loaded.edge(0).sidewalk_widths.cycling(),
        SidewalkSides::NONE
    );

    let set = |column: &str, value: f64| {
        conn.execute(
            &format!("UPDATE network_edges SET {column} = ?1 WHERE edge_id = 1"),
            [value],
        )
        .unwrap();
    };
    set("sidewalk_left_m", 3.0);
    assert!(
        network::load_graph(&conn).is_err(),
        "too narrow for cycling"
    );
    set("sidewalks", 3.0);
    let old = network::load_graph(&conn).unwrap();
    assert_eq!(old.edge(1).sidewalk_widths.cycling(), SidewalkSides::NONE);
}

// `PARK-05`, save format 118: parking and a turn pocket are independent fields of one edge.
#[test]
fn parking_and_pocket_round_trip_together() {
    use crate::simulation::network::graph::RoadParking;
    let mut graph = crate::simulation::network::roadbed::fixtures::t_right_pocket();
    for code in 0..4 {
        let edge = graph.edge_mut(1);
        edge.width -= edge.parking.width_m();
        edge.parking = RoadParking::from_code(code).unwrap();
        edge.width += edge.parking.width_m();
        let maps =
            build_snapshot_maps(&graph, &BuildingAllocator::new()).unwrap();
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        let tx = conn.transaction().unwrap();
        network::save_network(&tx, &graph, &maps, 0).unwrap();
        tx.commit().unwrap();
        let loaded = network::load_graph(&conn).unwrap();
        assert_eq!(loaded.edge(1).parking, graph.edge(1).parking);
        assert_eq!(loaded.edge(1).pocket, graph.edge(1).pocket);
        assert_eq!(loaded.edge(1).width, graph.edge(1).width);
    }
}
// `ROAD-101` RB3e (format 113): a road's street lights round-trip through the edge table, lit
// by default.
// `ROAD-62`, save format 117: a ring round-trips through the sparse `roundabout_edges` table.
#[test]
fn roundabout_rings_round_trip_through_their_table() {
    use crate::simulation::network::graph::SidewalkSides;
    use crate::simulation::network::roadbed::fixtures::converted_ring;
    let (graph, applied) = converted_ring(36.0, &[0.0, 90.0, 180.0, 270.0], (1, 1), false).unwrap();
    let save = |graph: &RegionGraph| {
        let maps =
            build_snapshot_maps(graph, &BuildingAllocator::new()).unwrap();
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        let tx = conn.transaction().unwrap();
        network::save_network(&tx, graph, &maps, 0).unwrap();
        tx.commit().unwrap();
        conn
    };
    let conn = save(&graph);
    let rows: i64 = conn
        .query_row("SELECT count(*) FROM roundabout_edges", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(rows, 4, "ring edges only");
    let loaded = network::load_graph(&conn).unwrap();
    for &id in &applied.ring {
        // Edge ids are saved as they are (`SAVE-11`).
        let (edge, back) = (graph.edge(id), loaded.edge(id));
        assert_eq!(back.roundabout, edge.roundabout);
        assert_eq!(back.sidewalks, SidewalkSides::RIGHT);
        assert_eq!(back.geometry, edge.geometry);
    }
    for &id in &applied.arms {
        assert_eq!(loaded.edge(id).roundabout, None);
    }
    // A table that names a stray edge, an open ring and a two-way ring edge are refused.
    for (name, sql) in [
        (
            "no edge",
            "UPDATE roundabout_edges SET edge_id = 999 WHERE edge_id = (SELECT min(edge_id) FROM roundabout_edges)",
        ),
        (
            "open ring",
            "DELETE FROM roundabout_edges WHERE edge_id = (SELECT min(edge_id) FROM roundabout_edges)",
        ),
        (
            "two way",
            "UPDATE network_edges SET bkw_lanes = 1 WHERE edge_id = (SELECT min(edge_id) FROM roundabout_edges)",
        ),
    ] {
        let conn = save(&graph);
        conn.execute_batch(sql).unwrap();
        assert!(network::load_graph(&conn).is_err(), "{name}");
    }
}

// `ROAD-149`, save format 149: a turning circle round-trips exactly through the sparse
// `turning_circles` table, its road end's piece included, and loads only where the player could
// have placed it.
#[test]
fn turning_circles_round_trip_through_their_table() {
    use crate::simulation::network::roadbed::fixtures::{ProductProbe, finalize, hub_graph};
    let (mut graph, _) = hub_graph(&[0.0, 90.0, 180.0], (1, 1), true);
    graph.set_turning_circle(1, Some(9.1));
    graph.set_turning_circle(2, Some(15.0));
    finalize(&mut graph);
    let save = |graph: &RegionGraph| {
        let maps = build_snapshot_maps(graph, &BuildingAllocator::new()).unwrap();
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        let tx = conn.transaction().unwrap();
        network::save_network(&tx, graph, &maps, 0).unwrap();
        tx.commit().unwrap();
        conn
    };
    let loaded = network::load_graph(&save(&graph)).unwrap();
    let circles = |graph: &RegionGraph| -> Vec<Option<u32>> {
        (0..graph.node_count() as u32)
            .map(|node| graph.node(node).turning_circle.map(f32::to_bits))
            .collect()
    };
    assert_eq!(circles(&loaded), [None, Some(9.1_f32.to_bits()), Some(15.0_f32.to_bits()), None]);
    assert_eq!(ProductProbe::of_graph(&loaded), ProductProbe::of_graph(&graph));
    for (sql, reason) in [
        ("UPDATE turning_circles SET node_id = 0 WHERE node_id = 1", "turning_circle_needs_road_end"),
        ("UPDATE turning_circles SET node_id = 99 WHERE node_id = 1", "names no node"),
        ("UPDATE turning_circles SET radius_m = 8.0", "turning_circle_size"),
        ("UPDATE network_edges SET bkw_lanes = 0", "turning_circle_one_way"),
        ("UPDATE network_edges SET class = 1", "turning_circle_needs_ground"),
    ] {
        let conn = save(&graph);
        conn.execute_batch(sql).unwrap();
        let refusal = network::load_graph(&conn).err().expect("refused");
        assert!(format!("{refusal:?}").contains(reason), "{sql}: {refusal:?}");
    }
}

#[test]
fn street_lights_round_trip_through_the_edge_table() {
    let (mut graph, edge) = snapshot_test_graph();
    for dark in [false, true] {
        graph.edge_mut(edge).no_street_lights = dark;
        let maps =
            build_snapshot_maps(&graph, &BuildingAllocator::new()).unwrap();
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        let tx = conn.transaction().unwrap();
        network::save_network(&tx, &graph, &maps, 0).unwrap();
        tx.commit().unwrap();
        let column: i64 = conn
            .query_row("SELECT no_street_lights FROM network_edges", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(column, i64::from(dark));
        assert_eq!(network::load_graph(&conn).unwrap().edge(edge).no_street_lights, dark);
    }
}

// `ROAD-148`: the gravel flag round trips, and a gravel road with a parking lane is refused.
#[test]
fn gravel_round_trips_and_a_gravel_road_with_parking_is_refused() {
    use crate::simulation::network::graph::SidewalkSides;

    let (mut graph, edge) = snapshot_test_graph();
    for gravel in [false, true] {
        graph.edge_mut(edge).set_sidewalks(SidewalkSides::BOTH);
        graph.edge_mut(edge).gravel = gravel;
        let maps = build_snapshot_maps(&graph, &BuildingAllocator::new()).unwrap();
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        let tx = conn.transaction().unwrap();
        network::save_network(&tx, &graph, &maps, 0).unwrap();
        tx.commit().unwrap();
        assert_eq!(network::load_graph(&conn).unwrap().edge(edge).gravel, gravel);

        conn.execute("UPDATE network_edges SET parking = 3, width = width + 5.0", [])
            .unwrap();
        let loaded = network::load_graph(&conn);
        if gravel {
            let refusal = loaded.err().expect("gravel with parking is refused");
            assert!(format!("{refusal:?}").contains("gravel_plain_only"), "{refusal:?}");
        } else {
            assert!(loaded.is_ok(), "the same paved road loads");
        }
    }
}

#[test]
fn footpath_widths_round_trip_in_the_current_format() {
    use crate::simulation::network::roadbed::{RoadProfile, fixtures};

    let mut graph = fixtures::footpath_fixtures(false)
        .into_iter()
        .find(|(name, _)| name == "path_t/false")
        .unwrap()
        .1;
    let widths = [1.5, 2.0, 5.0];
    for (id, width) in widths.into_iter().enumerate() {
        graph.edge_mut(id).width = width;
    }
    fixtures::finalize(&mut graph);

    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    let maps = build_snapshot_maps(&graph, &BuildingAllocator::new()).unwrap();
    let tx = conn.transaction().unwrap();
    assert_eq!(SAVE_VERSION, 158);
    tx.execute(
        "INSERT INTO save_meta VALUES (?1, 0, 'test')",
        [SAVE_VERSION],
    )
    .unwrap();
    network::save_network(&tx, &graph, &maps, 0).unwrap();
    tx.commit().unwrap();

    let loaded = network::load_graph(&conn).unwrap();
    for (id, width) in widths.into_iter().enumerate() {
        assert_eq!(loaded.edge(id).width, width);
        assert_eq!(
            RoadProfile::for_edge(loaded.edge(id)),
            RoadProfile::for_edge(graph.edge(id))
        );
    }
}

// `ROAD-153`: a resident's trip by bicycle stays one over a save, and a save from before cycling,
// whose transit mode is 0 or 1, loads with everyone on foot.
#[test]
fn a_cyclist_loads_on_its_bicycle_and_a_walker_on_foot() {
    let (graph, _) = snapshot_test_graph();
    let allocator = BuildingAllocator::new();
    let mut agents = AgentSystem::new();
    for cycling in [true, false] {
        let i = agents.spawn_housed_agent(usize::MAX, 0.0, 0.0);
        agents.transit_mode[i] = MODE_WALK;
        agents.cycling[i] = cycling;
    }
    let maps = build_snapshot_maps(&graph, &allocator).unwrap();
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(schema::SCHEMA).unwrap();
    let tx = conn.transaction().unwrap();
    agents::save_agents(&tx, &agents, &graph, &TransitNetwork::new(), &maps).unwrap();
    tx.commit().unwrap();
    let loaded = agents::load_agents(&conn, 0.0).unwrap();
    assert_eq!(loaded.transit_mode[..], [MODE_WALK, MODE_WALK]);
    assert_eq!(loaded.cycling[..], [true, false]);
    conn.execute("UPDATE agents SET transit_mode = 0", [])
        .unwrap();
    let old = agents::load_agents(&conn, 0.0).unwrap();
    assert_eq!(old.cycling[..], [false, false]);
}

// `ECON-67`: the destination lists are saved by the service their stores sell, so each comes
// back to its own; a service residents no longer visit is left out, an unknown one refused.
#[test]
fn the_destinations_of_each_visited_service_round_trip() {
    use crate::simulation::economy::definitions::{TestEconomy, stand_on_test_economy};
    stand_on_test_economy(TestEconomy::LeisureTown);
    let entry = |building: u64| (building, 1, 2, ([3, 0], 1), ([4, 0], 1), vec![4]);
    let kind = |k: u64| if k == 2 { vec![entry(2), entry(3)] } else { vec![entry(k + u64::from(k > 2))] };
    let destinations = SavedDestinationRoll {
        current: [true, false],
        front: Some((7, (1..=5).map(kind).collect())),
        sweep: Some(SavedDestinationSweep {
            building_handles: 5,
            hour: 8,
            next_chunk: 300,
            entries: vec![Vec::new(), Vec::new(), vec![entry(4)], vec![entry(5)], vec![entry(6)]],
        }),
    };
    let mut households = HouseholdSystem::new();
    households.destinations = DestinationRoll::restore(destinations.clone()).unwrap();
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    let tx = conn.transaction().unwrap();
    world::save_household_queue_state(&tx, &households, None).unwrap();
    tx.commit().unwrap();
    let load = || {
        let mut loaded = HouseholdSystem::new();
        world::load_household_queue_state(&conn, &mut loaded).map(|()| loaded.destinations.saved())
    };
    assert_eq!(load().unwrap(), destinations);

    let set_leisure = |kind: i64| {
        conn.execute("UPDATE household_destinations SET kind = ?1 WHERE building_generation = 4", [kind])
            .unwrap();
    };
    // `health_essentials`: a service, but no visited one.
    set_leisure(5);
    let front = load().unwrap().front.unwrap().1;
    assert_eq!(
        front,
        [vec![entry(1)], vec![entry(2), entry(3)], Vec::new(), vec![entry(5)], vec![entry(6)]]
    );
    set_leisure(27);
    assert!(load().is_err());
}
