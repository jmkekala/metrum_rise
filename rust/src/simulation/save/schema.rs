// SPDX-License-Identifier: GPL-3.0-or-later

//! SQLite schema and enum mapping for persistent storage.

use super::SaveLoadError;
use crate::simulation::network::types::{EdgeClass, NodeType, TransitType, VehicleFrontageAccess};

/// Current save format version (`SIM-02` broke older saves).
pub const SAVE_VERSION: i64 = 134;

/// Format 133, saved before route costs lost their steepness term (`TRAFFIC-46`): each edge's
/// saved `base_cost` may hold the old slope penalty. It loads as format 134 does, with every
/// edge's cost recomputed from its geometry and speed limit.
pub const PRE_FLAT_ROUTE_COST_SAVE_VERSION: i64 = 133;

/// Format 132, before per-side sidewalk widths: each sidewalk loads as exactly 1.5 m.
pub const PRE_SIDEWALK_WIDTH_SAVE_VERSION: i64 = 132;

/// Format 131, saved before corner lots recorded their side streets (`ZONE-15`): it has no
/// `cell_lot_side_roads` or `building_side_roads` table. It loads as format 132 does with no side
/// street on any lot or building; a corner lot records its side streets at its next lot refresh.
pub const PRE_CORNER_SAVE_VERSION: i64 = 131;

/// Format 130, saved before terrain heights were metres: its terrain heights and base elevation
/// are in units of 20 m (`LEGACY_HEIGHT_UNIT_M`), as are those of every older format below. It
/// loads as format 131 does, with the heights multiplied by 20 at load.
pub const PRE_METRES_SAVE_VERSION: i64 = 130;

/// Format 129, saved before a car or truck could cross its road to a far-side access
/// (`PARK-32`): it has no `agent_crossings` table. It loads as format 130 does with no vehicle
/// crossing or waiting to cross: none could under its format.
pub const PRE_CROSSING_SAVE_VERSION: i64 = 129;

/// Format 128, saved before a freight truck could stand at a kerb stop (`PARK-36`): its trip
/// rows hold no `AtKerb` phase, and a truck sent on from a full yard is `GateToDoor`, loaded as
/// `ToKerb`. It loads as format 129 does: a truck it holds inside a building without a dock
/// delivers there at its next check and leaves from the kerb stop, and one on its way from a
/// gate to the door goes to the kerb stop and waits there for a dock.
pub const PRE_KERB_FREIGHT_SAVE_VERSION: i64 = 128;

/// Format 127, saved before a drop-off was saved state (`PARK-34`): its parking trip rows carry
/// no `drop_off`. It loads as formats 128 and 129 do: no arrival under its format rode a drop-off, and
/// a carrier walking in from the border keeps walking to its home's door.
pub const PRE_DROP_OFF_SAVE_VERSION: i64 = 127;

/// Format 126, saved before an authored plant's variant byte could carry the fixed-look flag
/// (`VEG-29`, bit 7 of the saved `variant`): every plant it holds has the bit clear. It loads
/// as formats 127 and 128 do, validating nothing: an older reader rejected the bit as an invalid
/// pin. No arrival under it rode a drop-off either.
pub const PRE_FIXED_LOOK_SAVE_VERSION: i64 = 126;

/// Format 125, saved before a car place's long way was saved state (`PARK-25`): its car rows
/// carry no way beyond the row's four points. It loads as formats 126 to 128 do, validating nothing:
/// nothing could give a car place a longer way under its format.
pub const PRE_CAR_WAYS_SAVE_VERSION: i64 = 125;

/// Format 124, saved before a dock's stand was saved state (`PARK-23`): its dock rows carry no
/// `tail_in`. It loads as formats 125 and 126 do, validating nothing: no asset could mark a
/// loading bay backed into under its format, so every dock it holds is driven into nose first.
pub const PRE_STANDS_SAVE_VERSION: i64 = 124;

/// Format 123, saved before a dock's authored drive was saved state (`PARK-21`): its dock rows
/// carry no way in or out beyond the row's four points. It loads as format 124 and 125 do, validating
/// nothing: its format had no drive to save, because no asset could author one, so every dock
/// it holds is a stage A dock.
pub const PRE_ROUTES_SAVE_VERSION: i64 = 123;

/// Format 122, saved before docks were saved state (`PARK-19`): its parking rows hold no dock.
/// It loads as before, and the load validates the lots of the buildings whose asset has a
/// freight Driveway and a loading bay once, publishing their docks as an edit would.
pub const PRE_DOCKS_SAVE_VERSION: i64 = 122;

/// Format 121, saved before a tool's own node left without a road was retired (`ROAD-124`):
/// every hole is a merged node with its alias. It loads as before; a node such a game left
/// without a road (a removed pocket's transition, the junction a ring replaced, a removed ring's
/// node without an arm) loads as a node without a road, as that game saved it, since a load
/// cannot tell it from a player's road end.
pub const PRE_RETIRED_NODES_SAVE_VERSION: i64 = 121;

/// Format 120, saved before node, edge and lane ids were saved state (`SAVE-11`): its ids are
/// contiguous (the save compacted nodes and edges, and a load numbers lanes anew). It loads as
/// before, with the loaded game's ids compacted.
pub const PRE_SAVED_IDS_SAVE_VERSION: i64 = 120;

/// Format 119, saved before a save kept the freight route cache's validity (`SAVE-08`), the
/// daily budget ledger's build-cost baseline and the daily input telemetry (`SAVE-09`). It loads
/// as before: the request failures clear at the first freight refresh, and the ledger baseline
/// and the telemetry start at the load.
pub const PRE_CONTINUATION_SAVE_VERSION: i64 = 119;

/// The one older format that still loads, by the user's request (`TRAFFIC-17`, 2026-11-15):
/// format 118, saved before the car-congestion metric. It has no routing delay per lane and no
/// congestion state, so it loads with every lane's `route_delay_s` 0 and no congestion metric:
/// cars route on free flow until the first running frame customizes one from those zero delays
/// (equal to free flow) and the first periodic adoption brings measured delays.
pub const PRE_CONGESTION_SAVE_VERSION: i64 = 118;

/// Sentinel for an absent reference column.
pub const NONE_REF: i64 = -1;

/// The SQL schema string.
pub const SCHEMA: &str = r#"
CREATE TABLE building_detached_poses(building_id INTEGER PRIMARY KEY, center_x REAL NOT NULL, center_z REAL NOT NULL, facing_x REAL NOT NULL, facing_z REAL NOT NULL, side_offset REAL NOT NULL, gap_left REAL NOT NULL, gap_center REAL NOT NULL, gap_right REAL NOT NULL);
CREATE TABLE parking_state(singleton INTEGER PRIMARY KEY CHECK(singleton = 1), data TEXT NOT NULL);
CREATE TABLE cell_lot_side_roads(parcel_id INTEGER NOT NULL, hand INTEGER NOT NULL, edge_id INTEGER NOT NULL, side INTEGER NOT NULL, PRIMARY KEY(parcel_id, hand));
CREATE TABLE building_side_roads(building_id INTEGER PRIMARY KEY, edge_id INTEGER NOT NULL, side INTEGER NOT NULL);
CREATE TABLE save_meta(
    version INTEGER NOT NULL,
    saved_at_unix INTEGER NOT NULL,
    game_build TEXT NOT NULL
);
CREATE TABLE camera_state(
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    pivot_x REAL NOT NULL,
    pivot_y REAL NOT NULL,
    pivot_z REAL NOT NULL,
    yaw REAL NOT NULL,
    pitch REAL NOT NULL,
    distance REAL NOT NULL,
    orthogonal INTEGER NOT NULL
);
CREATE TABLE saved_lanes(
    lane_id INTEGER PRIMARY KEY,
    edge_id INTEGER NOT NULL,
    is_fwd INTEGER NOT NULL,
    lane_idx INTEGER NOT NULL,
    node_id INTEGER NOT NULL,
    from_lane_id INTEGER NOT NULL,
    to_lane_id INTEGER NOT NULL,
    frontage_delay_penalty_s REAL NOT NULL,
    live_frontage_delay_s REAL NOT NULL,
    route_delay_s REAL NOT NULL
);
CREATE TABLE congestion_routing(
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    adopted BLOB,
    pending BLOB,
    adopt_slot INTEGER
);
CREATE TABLE network_runtime_state(
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    frontage_delay_elapsed_s REAL NOT NULL
);
CREATE TABLE workplace_route_cache(
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    quote_blob BLOB NOT NULL,
    entrance_keys_json BLOB NOT NULL
);
CREATE TABLE world_config(
    width_m REAL NOT NULL,
    height_m REAL NOT NULL,
    terrain_cell_m REAL NOT NULL,
    terrain_chunk_m REAL NOT NULL,
    terrain_base_elevation_m REAL NOT NULL,
    env_cell_m REAL NOT NULL,
    zone_cell_m REAL NOT NULL
);
CREATE TABLE vegetation_config(
    enabled INTEGER NOT NULL,
    seed INTEGER NOT NULL,
    coverage REAL NOT NULL,
    canopy_stems_per_ha REAL NOT NULL
);
CREATE TABLE vegetation_removals(layer INTEGER, cell_x INTEGER, cell_z INTEGER);
CREATE TABLE vegetation_additions(layer INTEGER, cell_x INTEGER, cell_z INTEGER,
                                  x REAL, z REAL, yaw REAL, scale REAL, species INTEGER,
                                  variant INTEGER);
CREATE TABLE yard_hedge_modules(parcel_id INTEGER, build_generation INTEGER, layer INTEGER,
                                cell_x INTEGER, cell_z INTEGER, x REAL, z REAL, yaw REAL,
                                scale REAL, species INTEGER, variant INTEGER);
CREATE TABLE yard_planting_plants(parcel_id INTEGER, build_generation INTEGER, layer INTEGER,
                                  cell_x INTEGER, cell_z INTEGER, x REAL, z REAL, yaw REAL,
                                  scale REAL, species INTEGER, variant INTEGER);
CREATE TABLE weather_state(
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    seed INTEGER NOT NULL,
    target INTEGER NOT NULL,
    from_wind_x REAL NOT NULL,
    from_wind_z REAL NOT NULL,
    from_coverage REAL NOT NULL,
    from_optical_depth REAL NOT NULL,
    transition_elapsed_s REAL NOT NULL,
    transition_duration_s REAL NOT NULL,
    cloud_offset_x REAL NOT NULL,
    cloud_offset_z REAL NOT NULL,
    wind_clock_s REAL NOT NULL,
    automatic INTEGER NOT NULL,
    event_index INTEGER NOT NULL,
    until_event_h REAL NOT NULL
);
CREATE TABLE weather_sky(
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    from_high_cover REAL NOT NULL,
    to_wind_x REAL NOT NULL,
    to_wind_z REAL NOT NULL,
    to_high_cover REAL NOT NULL,
    high_offset_x REAL NOT NULL,
    high_offset_z REAL NOT NULL
);
CREATE TABLE time_state(
    time_elapsed REAL NOT NULL,
    speed_multiplier REAL NOT NULL,
    day_index INTEGER NOT NULL,
    minute_of_day INTEGER NOT NULL,
    seconds_per_day REAL NOT NULL,
    agent_sim_time REAL NOT NULL
);
CREATE TABLE terrain_state(
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    height_blob_f32_le BLOB NOT NULL
);
CREATE TABLE water_state(
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    baseline_depth_blob_f32_le BLOB NOT NULL
);
CREATE TABLE resource_deposit_chunks(
    resource_id TEXT NOT NULL,
    chunk_x INTEGER NOT NULL,
    chunk_z INTEGER NOT NULL,
    width_samples INTEGER NOT NULL,
    height_samples INTEGER NOT NULL,
    richness_blob_u16_le BLOB NOT NULL,
    PRIMARY KEY(resource_id, chunk_x, chunk_z)
);
CREATE TABLE demand_state(
    households_to_admit_today INTEGER NOT NULL,
    households_to_remove_today INTEGER NOT NULL,
    persistent_exit_action_credit REAL NOT NULL,
    upgrade_action_credit_residential REAL NOT NULL,
    upgrade_action_credit_commercial REAL NOT NULL,
    upgrade_action_credit_industrial REAL NOT NULL,
    downgrade_action_credit_residential REAL NOT NULL,
    downgrade_action_credit_commercial REAL NOT NULL,
    downgrade_action_credit_industrial REAL NOT NULL,
    despawn_action_credit_residential REAL NOT NULL,
    despawn_action_credit_commercial REAL NOT NULL,
    despawn_action_credit_industrial REAL NOT NULL,
    cheat_max_demands_enabled INTEGER NOT NULL,
    exit_eligible_today INTEGER NOT NULL
);
CREATE TABLE demand_diagnostics(
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    admission BLOB NOT NULL,
    removal BLOB NOT NULL
);
CREATE TABLE pending_demand_spawns(
    sequence INTEGER PRIMARY KEY,
    due_minute INTEGER NOT NULL,
    zone_type INTEGER NOT NULL,
    parcel_id INTEGER NOT NULL,
    asset_id TEXT NOT NULL,
    planned_day_index INTEGER NOT NULL,
    planned_minute_of_day INTEGER NOT NULL,
    spawn_id INTEGER NOT NULL,
    permit BLOB,
    counted INTEGER NOT NULL
);
CREATE TABLE demand_planning_setup(
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    setup BLOB NOT NULL
);
CREATE TABLE demand_hour_plan(
    sequence INTEGER PRIMARY KEY,
    kind INTEGER NOT NULL,
    zone_type INTEGER NOT NULL,
    parcel_id INTEGER NOT NULL,
    edge_id INTEGER NOT NULL,
    side INTEGER NOT NULL,
    cell_x INTEGER NOT NULL,
    width INTEGER NOT NULL,
    depth INTEGER NOT NULL,
    level INTEGER NOT NULL,
    asset_id TEXT NOT NULL,
    target_asset_id TEXT NOT NULL
);
CREATE TABLE scheduler_state(
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    next_slot INTEGER NOT NULL,
    next_event_seq INTEGER NOT NULL,
    next_spawn_id INTEGER NOT NULL,
    logistics_hour_ticks INTEGER NOT NULL,
    agent_settlement_days INTEGER NOT NULL,
    road_upkeep_front_m REAL NOT NULL,
    road_upkeep_back_mm INTEGER NOT NULL,
    road_upkeep_edges INTEGER NOT NULL,
    road_upkeep_next_edge INTEGER NOT NULL,
    road_upkeep_measured INTEGER NOT NULL,
    environment_building_handles INTEGER NOT NULL,
    environment_edges INTEGER NOT NULL,
    environment_next_edge INTEGER NOT NULL,
    environment_next_chunk INTEGER NOT NULL,
    demand_snapshot_front BLOB,
    demand_snapshot_next_chunk INTEGER NOT NULL,
    demand_snapshot_back BLOB,
    logistics_next_shipment_id INTEGER NOT NULL,
    freight_departure_first_minute INTEGER NOT NULL,
    freight_departure_counts BLOB NOT NULL,
    freight_route_validity INTEGER NOT NULL
);
CREATE TABLE gridlock_state(
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    checks INTEGER NOT NULL,
    waiting_lanes INTEGER NOT NULL,
    cycles INTEGER NOT NULL,
    confirmed INTEGER NOT NULL,
    saturated INTEGER NOT NULL,
    detours INTEGER NOT NULL,
    saturation_reports INTEGER NOT NULL,
    junctions BLOB NOT NULL,
    heads BLOB NOT NULL,
    cycle_lengths BLOB NOT NULL,
    cycle_lanes BLOB NOT NULL,
    cycle_cars BLOB NOT NULL
);
CREATE TABLE timed_events(
    slot INTEGER NOT NULL,
    seq INTEGER NOT NULL,
    kind INTEGER NOT NULL,
    a INTEGER NOT NULL,
    PRIMARY KEY(slot, seq)
);
CREATE TABLE pollution_state(
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    grid_blob_f32_le BLOB NOT NULL,
    back_blob_f32_le BLOB NOT NULL
);
CREATE TABLE noise_state(
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    grid_blob_f32_le BLOB NOT NULL,
    back_blob_f32_le BLOB NOT NULL
);
CREATE TABLE network_id_counts(
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    node_count INTEGER NOT NULL,
    edge_count INTEGER NOT NULL,
    lane_count INTEGER NOT NULL
);
CREATE TABLE network_node_aliases(
    node_id INTEGER PRIMARY KEY,
    canonical INTEGER NOT NULL
);
CREATE TABLE network_nodes(
    node_id INTEGER PRIMARY KEY,
    x REAL NOT NULL,
    y REAL NOT NULL,
    z REAL NOT NULL,
    node_type INTEGER NOT NULL
);
CREATE TABLE road_crosswalks(
    node_id INTEGER NOT NULL,
    edge_id INTEGER NOT NULL,
    marked INTEGER NOT NULL CHECK(marked IN (0, 1)),
    PRIMARY KEY(node_id, edge_id)
);
CREATE TABLE roundabout_edges(
    edge_id INTEGER PRIMARY KEY,
    centre_x REAL NOT NULL,
    centre_z REAL NOT NULL,
    radius_m REAL NOT NULL
);
CREATE TABLE network_edges(
    edge_id INTEGER PRIMARY KEY,
    start_node INTEGER NOT NULL,
    end_node INTEGER NOT NULL,
    primary_type INTEGER NOT NULL,
    allowed_types INTEGER NOT NULL,
    class INTEGER NOT NULL,
    width REAL NOT NULL,
    fwd_lanes INTEGER NOT NULL,
    bkw_lanes INTEGER NOT NULL,
    speed_limit REAL NOT NULL,
    base_cost REAL NOT NULL,
    physical_length REAL NOT NULL,
    start_clip REAL NOT NULL,
    end_clip REAL NOT NULL,
    no_building_spawn INTEGER NOT NULL DEFAULT 0,
    vehicle_frontage_access INTEGER NOT NULL DEFAULT 1,
    median_style INTEGER NOT NULL DEFAULT 0,
    median_width REAL NOT NULL DEFAULT 0,
    no_street_lights INTEGER NOT NULL DEFAULT 0,
    pocket_end INTEGER NOT NULL DEFAULT 0,
    pocket_roles INTEGER NOT NULL DEFAULT 0,
    sidewalks INTEGER NOT NULL DEFAULT 0,
    sidewalk_left_m REAL NOT NULL DEFAULT 1.5,
    sidewalk_right_m REAL NOT NULL DEFAULT 1.5,
    parking INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE network_edge_geometry(
    edge_id INTEGER NOT NULL,
    point_index INTEGER NOT NULL,
    x REAL NOT NULL,
    y REAL NOT NULL,
    z REAL NOT NULL,
    physical INTEGER NOT NULL,
    PRIMARY KEY(edge_id, physical, point_index)
);
CREATE TABLE lane_connections(
    node_id INTEGER NOT NULL,
    from_edge INTEGER NOT NULL,
    from_lane INTEGER NOT NULL,
    to_edge INTEGER NOT NULL,
    to_lane INTEGER NOT NULL
);
CREATE TABLE zoning_parcels(
    parcel_id INTEGER PRIMARY KEY,
    edge_id INTEGER NOT NULL,
    side INTEGER NOT NULL,
    frontage_t REAL NOT NULL,
    frontage_m REAL NOT NULL,
    depth_m REAL NOT NULL,
    profile_runtime_id INTEGER NOT NULL,
    build_generation INTEGER NOT NULL DEFAULT 0,
    storage_index INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE zoning_cell_frames(
    grid_id INTEGER PRIMARY KEY,
    frame_json TEXT NOT NULL
);
CREATE TABLE zoning_cells(
    grid_id INTEGER NOT NULL,
    x INTEGER NOT NULL,
    y INTEGER NOT NULL,
    profile_runtime_id INTEGER NOT NULL,
    PRIMARY KEY(grid_id, x, y)
);
CREATE TABLE zoning_cell_lots(
    parcel_id INTEGER PRIMARY KEY,
    coverage_json TEXT NOT NULL
);
CREATE TABLE zoning_cell_curve_sources(
    source_id INTEGER PRIMARY KEY,
    source_json TEXT NOT NULL
);
CREATE TABLE zoning_cell_road_alignments(
    edge_id INTEGER PRIMARY KEY,
    alignment_json TEXT NOT NULL
);
CREATE TABLE zoning_cell_lot_queue(
    position INTEGER PRIMARY KEY,
    chunk_x INTEGER NOT NULL,
    chunk_y INTEGER NOT NULL,
    queued INTEGER NOT NULL
);
CREATE TABLE zoning_cell_lot_catalog(
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    sizes_json TEXT NOT NULL
);
CREATE TABLE buildings(
    building_id INTEGER PRIMARY KEY,
    parcel_id INTEGER NOT NULL,
    edge_id INTEGER NOT NULL,
    frontage_t REAL NOT NULL,
    side INTEGER NOT NULL,
    cell_x INTEGER NOT NULL,
    cell_y INTEGER NOT NULL,
    profile_runtime_id INTEGER NOT NULL,
    occupancy INTEGER NOT NULL,
    worker_count INTEGER NOT NULL,
    service_funding_override REAL NOT NULL DEFAULT -1.0,
    revenue REAL NOT NULL,
    operating_budget REAL NOT NULL,
    profit_tax_budget_baseline REAL NOT NULL,
    last_day_profit REAL NOT NULL,
    shipment_cooldown_until_slot INTEGER NOT NULL,
    width INTEGER NOT NULL,
    depth INTEGER NOT NULL,
    asset_id TEXT NOT NULL,
    level INTEGER NOT NULL,
    construction_total_hours INTEGER NOT NULL,
    construction_complete_slot INTEGER NOT NULL,
    broken INTEGER NOT NULL DEFAULT 0,
    pending_redevelopment INTEGER NOT NULL DEFAULT 0,
    rezone_grace_days_remaining INTEGER NOT NULL DEFAULT 0,
    is_deserted INTEGER NOT NULL DEFAULT 0,
    budget_distress INTEGER NOT NULL DEFAULT 0,
    daily_household_sales_value REAL NOT NULL,
    daily_power_service_units REAL NOT NULL,
    daily_power_served_units REAL NOT NULL,
    recent_power_service_units REAL NOT NULL,
    recent_power_served_units REAL NOT NULL,
    recent_household_sales_value REAL NOT NULL,
    support_height_m REAL NOT NULL,
    build_generation INTEGER NOT NULL DEFAULT 0,
    electricity_usage TEXT NOT NULL,
    hourly_economy_activity REAL NOT NULL,
    commercial_activity_floor_scale REAL NOT NULL,
    paid_workers_in_window INTEGER NOT NULL,
    funded_job_capacity INTEGER NOT NULL,
    unpaid_cash_wages_in_window INTEGER NOT NULL,
    service_sales_capacity REAL NOT NULL,
    service_sales_profile_runtime_id INTEGER NOT NULL,
    funded_activity REAL NOT NULL,
    applicant_seed INTEGER NOT NULL,
    daily_owa_input_value REAL NOT NULL,
    daily_local_input_value REAL NOT NULL
);
CREATE TABLE building_seed_state(
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    next_applicant_seed INTEGER NOT NULL
);
CREATE TABLE building_vacancy_state(
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    stale INTEGER NOT NULL
);
CREATE TABLE building_vacancies(
    zone_slot INTEGER NOT NULL,
    position INTEGER NOT NULL,
    building_id INTEGER NOT NULL,
    PRIMARY KEY(zone_slot, position)
);
CREATE TABLE building_inventories(
    building_id INTEGER NOT NULL,
    resource_runtime_id INTEGER NOT NULL,
    amount REAL NOT NULL,
    PRIMARY KEY(building_id, resource_runtime_id)
);
CREATE TABLE resource_extractor_sites(
    site_id INTEGER PRIMARY KEY,
    building_id INTEGER NOT NULL,
    resource_id TEXT NOT NULL,
    total_reserve_units REAL NOT NULL,
    reserve_density_kg_per_m2 REAL NOT NULL,
    extracted_units REAL NOT NULL
);
CREATE TABLE resource_extractor_site_points(
    site_id INTEGER NOT NULL,
    point_index INTEGER NOT NULL,
    x REAL NOT NULL,
    z REAL NOT NULL,
    PRIMARY KEY(site_id, point_index)
);
CREATE TABLE agriculture_field_sites(
    site_id INTEGER PRIMARY KEY,
    building_id INTEGER NOT NULL,
    resource_id TEXT NOT NULL,
    area_m2 REAL NOT NULL
);
CREATE TABLE agriculture_field_site_points(
    site_id INTEGER NOT NULL,
    point_index INTEGER NOT NULL,
    x REAL NOT NULL,
    z REAL NOT NULL,
    PRIMARY KEY(site_id, point_index)
);
CREATE TABLE electricity_day_state(
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    removed_buildings TEXT NOT NULL,
    day_totals TEXT NOT NULL,
    last_day_totals TEXT NOT NULL,
    coal_inventory_kg REAL NOT NULL,
    city_input_day TEXT NOT NULL
);
CREATE TABLE city_hour_state(
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    electricity_dispatch REAL NOT NULL,
    electricity_coverage REAL NOT NULL,
    electricity_demand_kwh REAL NOT NULL,
    electricity_capacity_kwh REAL NOT NULL,
    electricity_coal_burned_kg REAL NOT NULL,
    electricity_coal_stock_kg REAL NOT NULL,
    service_residents INTEGER NOT NULL,
    service_gross_revenue REAL NOT NULL,
    service_hour_residents INTEGER NOT NULL,
    service_hour_collected REAL NOT NULL
);
CREATE TABLE service_sales_resources(
    resource_slot INTEGER PRIMARY KEY,
    gross REAL NOT NULL,
    capacity REAL NOT NULL,
    drawable REAL NOT NULL,
    undrawn REAL NOT NULL,
    hour_capacity REAL NOT NULL
);
CREATE TABLE household_requests(
    kind INTEGER NOT NULL,
    sequence INTEGER NOT NULL,
    slot INTEGER,
    household_slot INTEGER NOT NULL,
    household_generation INTEGER NOT NULL,
    PRIMARY KEY(kind, sequence)
);
CREATE TABLE household_queue_state(
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    visit_credit INTEGER NOT NULL,
    shopper_departure_first_minute INTEGER NOT NULL,
    shopper_departure_counts BLOB NOT NULL,
    destination_front_hour INTEGER NOT NULL,
    destination_sweep_building_handles INTEGER NOT NULL,
    destination_sweep_hour INTEGER NOT NULL,
    destination_sweep_next_chunk INTEGER NOT NULL,
    destination_front_current INTEGER NOT NULL,
    destination_sweep_current INTEGER NOT NULL,
    job_board_hour INTEGER NOT NULL,
    job_sweep_building_handles INTEGER NOT NULL,
    job_sweep_hour INTEGER NOT NULL,
    job_sweep_next_chunk INTEGER NOT NULL,
    admission_credit INTEGER NOT NULL,
    admission_rate INTEGER NOT NULL,
    pending_households INTEGER NOT NULL,
    pending_adults INTEGER NOT NULL,
    pending_elders INTEGER NOT NULL,
    pending_children INTEGER NOT NULL
);
CREATE TABLE admission_requests(
    sequence INTEGER PRIMARY KEY,
    home_slot INTEGER NOT NULL,
    home_generation INTEGER NOT NULL,
    household_size INTEGER NOT NULL,
    child_count INTEGER NOT NULL,
    adult_count INTEGER NOT NULL,
    elder_count INTEGER NOT NULL,
    border_node INTEGER NOT NULL
);
CREATE TABLE building_removal_requests(
    sequence INTEGER PRIMARY KEY,
    slot INTEGER NOT NULL,
    building_slot INTEGER NOT NULL,
    building_generation INTEGER NOT NULL,
    kind INTEGER NOT NULL
);
CREATE TABLE level_change_requests(
    sequence INTEGER PRIMARY KEY,
    slot INTEGER NOT NULL,
    building_slot INTEGER NOT NULL,
    building_generation INTEGER NOT NULL,
    target_asset_id TEXT NOT NULL,
    permit INTEGER NOT NULL
);
CREATE TABLE job_board_members(
    buffer INTEGER NOT NULL,
    position INTEGER NOT NULL,
    building_slot INTEGER NOT NULL,
    building_generation INTEGER NOT NULL,
    PRIMARY KEY(buffer, position)
);
CREATE TABLE job_requests(
    sequence INTEGER PRIMARY KEY,
    slot INTEGER NOT NULL,
    agent_slot INTEGER NOT NULL,
    agent_generation INTEGER NOT NULL
);
CREATE TABLE household_destinations(
    buffer INTEGER NOT NULL,
    kind INTEGER NOT NULL,
    position INTEGER NOT NULL,
    building_slot INTEGER NOT NULL,
    building_generation INTEGER NOT NULL,
    chunk_x INTEGER NOT NULL,
    chunk_y INTEGER NOT NULL,
    foot_count INTEGER NOT NULL,
    foot_a INTEGER NOT NULL,
    foot_b INTEGER NOT NULL,
    car_count INTEGER NOT NULL,
    car_a INTEGER NOT NULL,
    car_b INTEGER NOT NULL,
    parking_components BLOB NOT NULL,
    PRIMARY KEY(buffer, kind, position)
);
CREATE TABLE households(
    household_id INTEGER PRIMARY KEY,
    home_building INTEGER NOT NULL,
    budget REAL NOT NULL,
    stock REAL NOT NULL,
    member_count INTEGER NOT NULL,
    child_count INTEGER NOT NULL,
    adult_count INTEGER NOT NULL,
    elder_count INTEGER NOT NULL,
    consumption_rate REAL NOT NULL,
    stock_days REAL NOT NULL,
    replenishment_state INTEGER NOT NULL,
    cooldown_hours INTEGER NOT NULL,
    replenishment_failure_count INTEGER NOT NULL,
    reserved_store_building_id INTEGER NOT NULL,
    reserved_amount REAL NOT NULL,
    reserved_total_cost REAL NOT NULL,
    shopping_agent_slot INTEGER NOT NULL,
    shopping_agent_generation INTEGER NOT NULL,
    shopping_timeout_hours_remaining INTEGER NOT NULL,
    replenishment_search_cursor INTEGER NOT NULL,
    stay_failure_days INTEGER NOT NULL,
    unhoused_days_elapsed INTEGER NOT NULL,
    replenishment_offset_hours INTEGER NOT NULL,
    unemployment_days_elapsed INTEGER NOT NULL,
    power_consumption_cost REAL NOT NULL,
    water_consumption_cost REAL NOT NULL,
    sewage_consumption_cost REAL NOT NULL,
    electricity_account TEXT NOT NULL,
    gross_daily_wages REAL NOT NULL,
    employed_adults INTEGER NOT NULL,
    paid_workers_in_window INTEGER NOT NULL,
    shopping_has_car INTEGER NOT NULL
);
CREATE TABLE city_treasury(
    balance REAL NOT NULL,
    lifetime_build_cost REAL NOT NULL,
    lifetime_tax_revenue REAL NOT NULL,
    last_daily_upkeep REAL NOT NULL,
    last_daily_income_tax REAL NOT NULL,
    last_daily_household_vat REAL NOT NULL,
    last_daily_business_profit_tax REAL NOT NULL,
    last_daily_property_tax REAL NOT NULL,
    last_daily_residential_property_tax REAL NOT NULL,
    last_daily_commercial_property_tax REAL NOT NULL,
    last_daily_industrial_property_tax REAL NOT NULL,
    pending_income_tax REAL NOT NULL,
    pending_household_vat REAL NOT NULL,
    pending_business_profit_tax REAL NOT NULL,
    pending_property_tax REAL NOT NULL,
    pending_residential_property_tax REAL NOT NULL,
    pending_commercial_property_tax REAL NOT NULL,
    pending_industrial_property_tax REAL NOT NULL,
    ledger_build_cost REAL NOT NULL
);
CREATE TABLE city_service_policy(
    electricity_funding REAL NOT NULL
);
CREATE TABLE city_fiscal_policy(
    unemployment_benefit_per_adult_per_day REAL NOT NULL,
    unemployment_max_days INTEGER NOT NULL,
    pension_per_elder_per_day REAL NOT NULL,
    child_support_per_child_per_day REAL NOT NULL,
    income_tax_rate REAL NOT NULL,
    household_vat_rate REAL NOT NULL,
    business_profit_tax_rate REAL NOT NULL,
    residential_property_tax_per_home_per_day REAL NOT NULL,
    commercial_property_tax_per_building_per_day REAL NOT NULL,
    industrial_property_tax_per_building_per_day REAL NOT NULL,
    property_tax_level_multiplier REAL NOT NULL
);
CREATE TABLE city_budget_history(
    sequence INTEGER PRIMARY KEY,
    day_index INTEGER NOT NULL,
    income REAL NOT NULL,
    expenses REAL NOT NULL,
    net REAL NOT NULL,
    treasury REAL NOT NULL,
    tax_income REAL NOT NULL,
    income_tax REAL NOT NULL,
    household_vat REAL NOT NULL,
    business_profit_tax REAL NOT NULL,
    property_tax REAL NOT NULL,
    residential_property_tax REAL NOT NULL,
    commercial_property_tax REAL NOT NULL,
    industrial_property_tax REAL NOT NULL,
    utility_service_revenue REAL NOT NULL,
    benefits REAL NOT NULL,
    unemployment_benefits REAL NOT NULL,
    pensions REAL NOT NULL,
    child_support REAL NOT NULL,
    city_wages REAL NOT NULL,
    fuel_input_purchases REAL NOT NULL,
    imports_owa REAL NOT NULL,
    construction_service_costs REAL NOT NULL,
    power_produced REAL NOT NULL,
    power_consumed REAL NOT NULL,
    power_unmet REAL NOT NULL,
    power_coverage REAL NOT NULL,
    coal_inventory REAL NOT NULL,
    coal_consumed REAL NOT NULL,
    electricity_fuel_cost REAL NOT NULL,
    electricity_wage_cost REAL NOT NULL,
    electricity_revenue REAL NOT NULL,
    electricity_net REAL NOT NULL,
    electricity_consumption_cost REAL NOT NULL
);
CREATE TABLE shipments(
    shipment_id INTEGER PRIMARY KEY,
    resource_runtime_id INTEGER NOT NULL,
    amount REAL NOT NULL,
    source_endpoint_kind INTEGER NOT NULL,
    source_building_id INTEGER NOT NULL,
    source_border_node INTEGER NOT NULL,
    destination_endpoint_kind INTEGER NOT NULL,
    destination_building_id INTEGER NOT NULL,
    destination_border_node INTEGER NOT NULL,
    carrier_class INTEGER NOT NULL,
    status INTEGER NOT NULL,
    carrier_slot INTEGER NOT NULL,
    total_cost REAL NOT NULL,
    eta_hours INTEGER NOT NULL,
    leg_started_hour INTEGER NOT NULL,
    freight_cost REAL NOT NULL,
    carrier_generation INTEGER NOT NULL,
    cargo_loaded INTEGER NOT NULL,
    trip_event_slot INTEGER NOT NULL
);
CREATE TABLE entity_handle_slots(
    kind INTEGER NOT NULL,
    slot INTEGER NOT NULL,
    generation INTEGER NOT NULL,
    dense INTEGER NOT NULL,
    PRIMARY KEY(kind, slot)
);
CREATE TABLE entity_handle_free(
    kind INTEGER NOT NULL,
    position INTEGER NOT NULL,
    slot INTEGER NOT NULL,
    PRIMARY KEY(kind, position)
);
CREATE TABLE freight_request_failures(
    destination_building_id INTEGER NOT NULL,
    resource_runtime_id INTEGER NOT NULL,
    failures INTEGER NOT NULL,
    terminal INTEGER NOT NULL,
    PRIMARY KEY(destination_building_id, resource_runtime_id)
);
CREATE TABLE freight_requests(
    position INTEGER PRIMARY KEY,
    slot INTEGER NOT NULL,
    kind INTEGER NOT NULL,
    building_slot INTEGER NOT NULL,
    building_generation INTEGER NOT NULL
);
CREATE TABLE freight_supplier_sweep(
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    front_hour INTEGER NOT NULL,
    sweep_building_handles INTEGER NOT NULL,
    sweep_hour INTEGER NOT NULL,
    sweep_next_chunk INTEGER NOT NULL,
    front_current INTEGER NOT NULL,
    sweep_current INTEGER NOT NULL
);
CREATE TABLE census_inputs(
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    front BLOB,
    back BLOB,
    changes BLOB NOT NULL,
    deferred BLOB NOT NULL,
    census_publish_slot INTEGER,
    census_current INTEGER,
    published BLOB
);
CREATE TABLE freight_supplier_entries(
    buffer INTEGER NOT NULL,
    position INTEGER NOT NULL,
    resource_runtime_id INTEGER NOT NULL,
    component INTEGER NOT NULL,
    chunk_x INTEGER NOT NULL,
    chunk_y INTEGER NOT NULL,
    building_slot INTEGER NOT NULL,
    building_generation INTEGER NOT NULL,
    PRIMARY KEY(buffer, position)
);
CREATE TABLE agents(
    agent_id INTEGER PRIMARY KEY,
    home_building INTEGER NOT NULL,
    household_id INTEGER NOT NULL,
    age_group INTEGER NOT NULL,
    pending_household_size INTEGER NOT NULL DEFAULT 0,
    pending_household_adults INTEGER NOT NULL DEFAULT 0,
    pending_household_elders INTEGER NOT NULL DEFAULT 0,
    freight_shipment_id INTEGER NOT NULL,
    work_building INTEGER NOT NULL,
    current_building INTEGER NOT NULL,
    target_building INTEGER NOT NULL,
    freight_target_border_node INTEGER NOT NULL,
    current_node INTEGER NOT NULL,
    planned_attach_node INTEGER NOT NULL DEFAULT 4294967295,
    planned_detach_node INTEGER NOT NULL DEFAULT 4294967295,
    planned_attach_lane_id INTEGER NOT NULL DEFAULT 4294967295,
    planned_detach_lane_id INTEGER NOT NULL DEFAULT 4294967295,
    planned_attach_lane_d REAL NOT NULL DEFAULT 0.0,
    planned_detach_lane_d REAL NOT NULL DEFAULT 0.0,
    access_flags INTEGER NOT NULL DEFAULT 0,
    next_replan_time REAL NOT NULL DEFAULT 0.0,
    current_edge INTEGER NOT NULL,
    current_lane_id INTEGER NOT NULL,
    lane_distance REAL NOT NULL,
    pos_x REAL NOT NULL,
    pos_y REAL NOT NULL,
    activity INTEGER NOT NULL,
    transit INTEGER NOT NULL,
    transit_mode INTEGER NOT NULL,
    happiness REAL NOT NULL,
    journey_start_time REAL NOT NULL,
    schedule_seed INTEGER NOT NULL,
    cached_commute_minutes INTEGER NOT NULL,
    next_commute_refresh_time REAL NOT NULL,
    next_departure_day INTEGER NOT NULL,
    next_departure_minute INTEGER NOT NULL,
    next_departure_origin_building INTEGER NOT NULL,
    next_departure_target_building INTEGER NOT NULL,
    next_departure_activity INTEGER NOT NULL,
    cached_schedule_work_building INTEGER NOT NULL,
    cached_work_profile_index INTEGER NOT NULL,
    has_car INTEGER NOT NULL,
    vehicle_type INTEGER NOT NULL,
    current_path_index INTEGER NOT NULL,
    speed REAL NOT NULL,
    planned_target_building INTEGER NOT NULL,
    planned_activity INTEGER NOT NULL,
    network_replan_failures INTEGER NOT NULL,
    lane_change_from_lane_id INTEGER NOT NULL,
    lane_change_start_d REAL NOT NULL,
    lane_change_length_m REAL NOT NULL,
    overtake_blocked_time_s REAL NOT NULL,
    overtake_cooldown_s REAL NOT NULL,
    job_lock_until_day INTEGER NOT NULL,
    consecutive_unpaid_days INTEGER NOT NULL,
    parking_trip TEXT NOT NULL
);
CREATE TABLE agent_crossings(
    agent_id INTEGER PRIMARY KEY,
    lane_id INTEGER NOT NULL,
    wait_s REAL NOT NULL
);
CREATE TABLE agent_path_nodes(
    agent_id INTEGER NOT NULL,
    step_index INTEGER NOT NULL,
    node_id INTEGER NOT NULL,
    PRIMARY KEY(agent_id, step_index)
);

"#;

pub fn transit_type_to_i64(value: TransitType) -> i64 {
    match value {
        TransitType::Road => 0,
        TransitType::Rail => 1,
        TransitType::Ship => 2,
        TransitType::Air => 3,
        TransitType::Foot => 4,
    }
}

pub fn transit_type_from_i64(value: i64) -> Result<TransitType, SaveLoadError> {
    match value {
        0 => Ok(TransitType::Road),
        1 => Ok(TransitType::Rail),
        2 => Ok(TransitType::Ship),
        3 => Ok(TransitType::Air),
        4 => Ok(TransitType::Foot),
        _ => Err(SaveLoadError::custom(format!(
            "unknown TransitType value {}",
            value
        ))),
    }
}

pub fn node_type_to_i64(value: NodeType) -> i64 {
    match value {
        NodeType::Junction => 0,
        NodeType::Station => 1,
        NodeType::Harbor => 2,
        NodeType::Airport => 3,
        NodeType::Transfer => 4,
        NodeType::Border => 5,
        NodeType::LaneTransition => 6,
    }
}

pub fn node_type_from_i64(value: i64) -> Result<NodeType, SaveLoadError> {
    match value {
        0 => Ok(NodeType::Junction),
        1 => Ok(NodeType::Station),
        2 => Ok(NodeType::Harbor),
        3 => Ok(NodeType::Airport),
        4 => Ok(NodeType::Transfer),
        5 => Ok(NodeType::Border),
        6 => Ok(NodeType::LaneTransition),
        _ => Err(SaveLoadError::custom(format!(
            "unknown NodeType value {}",
            value
        ))),
    }
}

pub fn edge_class_to_i64(value: EdgeClass) -> i64 {
    match value {
        EdgeClass::Standard => 0,
        EdgeClass::Bridge => 1,
        EdgeClass::Tunnel => 2,
    }
}

pub fn edge_class_from_i64(value: i64) -> Result<EdgeClass, SaveLoadError> {
    match value {
        0 => Ok(EdgeClass::Standard),
        1 => Ok(EdgeClass::Bridge),
        2 => Ok(EdgeClass::Tunnel),
        _ => Err(SaveLoadError::custom(format!(
            "unknown EdgeClass value {}",
            value
        ))),
    }
}

pub fn vehicle_frontage_access_to_i64(value: VehicleFrontageAccess) -> i64 {
    match value {
        VehicleFrontageAccess::SameSideOnly => 0,
        VehicleFrontageAccess::BothSides => 1,
    }
}

pub fn vehicle_frontage_access_from_i64(
    value: i64,
) -> Result<VehicleFrontageAccess, SaveLoadError> {
    match value {
        0 => Ok(VehicleFrontageAccess::SameSideOnly),
        1 => Ok(VehicleFrontageAccess::BothSides),
        _ => Err(SaveLoadError::custom(format!(
            "unknown VehicleFrontageAccess value {}",
            value
        ))),
    }
}
