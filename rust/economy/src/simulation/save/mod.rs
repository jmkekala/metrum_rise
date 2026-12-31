// SPDX-License-Identifier: GPL-3.0-or-later

//! SQLite save/load infrastructure for simulation snapshots.

use crate::simulation::economy::city_books::PendingDemandSpawnAction;
use crate::simulation::economy::city_books::{
    CityServicePolicy, CityTreasury, DailyBudgetLedgerEntry,
};
use crate::simulation::agriculture::AgricultureSystem;
use crate::simulation::buildings::allocator::{BuildingAllocator, SavedVacancyOrder};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::core::handles::Handle;
use crate::simulation::core::time::{
    MINUTES_PER_DAY, TimeSystem, validate_day_duration, validated_simulation_speed,
};
use crate::simulation::core::weather::WeatherState;
use crate::simulation::economy::agents::AgentSystem;
use crate::simulation::economy::demand::DemandSystem;
use crate::simulation::economy::fiscal::CityFiscalPolicy;
use crate::simulation::economy::households::HouseholdSystem;
use crate::simulation::economy::logistics::ShipmentSystem;
use crate::simulation::extraction::ResourceExtractionSystem;
use crate::simulation::grid::noise::NoiseSystem;
use crate::simulation::grid::pollution::PollutionSystem;
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::parcels::blocks::WorldFrame;
use crate::simulation::parcels::book::ParcelBook;
use crate::simulation::pathing::cch::CchGraph;
use crate::simulation::biome::BiomeMap;
use crate::simulation::economy::building_lifecycle::BuildingLifecycle as _;
use crate::simulation::resources::ResourceDepositSystem;
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::vegetation::{VegetationConfig, edits::VegetationEdits};
use crate::simulation::water::WaterSystem;
use crate::simulation::zoning::ZoningProfileRegistry;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::VecDeque;
use std::sync::Arc;
use std::fmt::{Display, Formatter};
use std::path::Path;

// The build that wrote a save (`save_meta.game_build`). Release builds get `METRUM_VERSION` from CI
// (`YYYY.M.N`, or `test-<sha7>` on the test branch; docs/release.md); a local build says `dev`.
const GAME_BUILD: &str = match option_env!("METRUM_VERSION") {
    Some(version) => version,
    None => "dev",
};

pub mod agents;
mod camera;
mod census_inputs;
mod congestion;
mod demand_queues;
pub mod garbage;
mod service_rounds;
pub(crate) mod gridlock;
mod handles;
pub mod network;
pub mod parcels;
pub use metrum_rise_sim::simulation::save::{refusal, sqlite};
mod scheduler;
pub mod schema;
#[cfg(test)]
pub mod tests;
mod vegetation;
mod weather;
mod workplace_quotes;
pub mod world;

pub use camera::SavedCameraState;
use refusal::{RefusalKind, Refused};
use schema::*;

/// View of the live simulation state for serialization. A save is a function of this view
/// alone: every table is written in an order that the state, not a hash map's iteration, fixes,
/// so equal views save byte-equal files (`ROAD-68-K16`).
pub struct SaveGameView<'a> {
    /// Active orbit camera, absent for simulation-only snapshots.
    pub camera: Option<SavedCameraState>,
    /// The header's save time, in Unix seconds: the save's one wall-clock value, which the game
    /// takes from the clock and fixture recorders and tests fix.
    pub saved_at_unix: i64,
    /// Size, seed and terrain settings of the world.
    pub config: &'a WorldConfig,
    /// Settings of the forests and plants.
    pub vegetation: &'a VegetationConfig,
    /// Player placements and generated-cell tombstones.
    pub vegetation_edits: &'a VegetationEdits,
    /// Game time.
    pub time: &'a TimeSystem,
    /// Weather and its generator.
    pub weather: &'a WeatherState,
    /// How full the garbage bins are.
    pub garbage: &'a garbage::SavedGarbage,
    /// The service vehicles, as text their owner reads back.
    pub services: &'a str,
    /// Ground heights and the player's terrain edits.
    pub terrain: &'a TerrainSystem,
    /// Water bodies.
    pub water: &'a WaterSystem,
    /// Natural resources in the ground.
    pub resource_deposits: &'a ResourceDepositSystem,
    /// The resolved biome map (`VEG-53`).
    pub biome_map: &'a BiomeMap,
    /// Road nodes and edges.
    pub graph: &'a RegionGraph,
    /// The parcel system's book (`docs/parcels.md` section 19.6): its paint and built parcels;
    /// no job may hold it.
    pub parcels: &'a ParcelBook,
    /// Pollution grid.
    pub pollution: &'a PollutionSystem,
    /// Noise grid.
    pub noise: &'a NoiseSystem,
    /// Growth state of the three land uses.
    pub demand: &'a DemandSystem,
    /// New buildings chosen but not started.
    pub pending_demand_spawns: &'a VecDeque<PendingDemandSpawnAction>,
    /// Timing wheel and counters (`SIM-02`).
    pub scheduler: SavedScheduler,
    /// Buildings, with their occupants and stock.
    pub allocator: &'a BuildingAllocator,
    /// Households and their money.
    pub households: &'a HouseholdSystem,
    /// Shipments under way.
    pub logistics: &'a ShipmentSystem,
    /// Work state of the resource extractors.
    pub resource_extraction: &'a ResourceExtractionSystem,
    /// Fields and their crops.
    pub agriculture: &'a AgricultureSystem,
    /// Every agent.
    pub agents: &'a AgentSystem,
    /// Parking places and cars.
    pub parking: &'a crate::simulation::parking::ParkingSystem,
    /// Lanes and the routing data on them.
    pub network: &'a TransitNetwork,
    /// The city's money.
    pub treasury: &'a CityTreasury,
    /// Funding of the city services.
    pub service_policy: &'a CityServicePolicy,
    /// Taxes and the rest of the city's fiscal settings.
    pub fiscal_policy: &'a CityFiscalPolicy,
    /// Closed days of the city's budget, oldest first.
    pub budget_history: &'a VecDeque<DailyBudgetLedgerEntry>,
}

pub use scheduler::SavedScheduler;

/// Fully hydrated simulation state after loading from disk.
pub struct LoadedSimulation {
    /// Saved presentation state, absent from older or simulation-only snapshots.
    pub camera: Option<SavedCameraState>,
    /// Size, seed and terrain settings of the world.
    pub config: WorldConfig,
    /// Authored vegetation parameters.
    pub vegetation: VegetationConfig,
    /// Sparse player delta.
    pub vegetation_edits: VegetationEdits,
    /// Game time.
    pub time: TimeSystem,
    /// Saved deterministic weather and cloud-drift state.
    pub weather: WeatherState,
    /// How full the garbage bins are, absent in a save from before they were kept.
    pub garbage: Option<garbage::SavedGarbage>,
    /// The service vehicles, as their owner wrote them.
    pub services: String,
    /// Ground heights and the player's terrain edits.
    pub terrain: TerrainSystem,
    /// Water bodies.
    pub water: WaterSystem,
    /// Natural resources in the ground.
    pub resource_deposits: ResourceDepositSystem,
    /// The resolved biome map as saved, at revision 0.
    pub biome_map: BiomeMap,
    /// Road nodes and edges.
    pub graph: RegionGraph,
    /// Lanes and the routing data on them.
    pub transit_network: TransitNetwork,
    /// The built-in zoning-profile registry the loaded buildings were checked against.
    pub zone_profiles: Arc<ZoningProfileRegistry>,
    /// The parcel book: its store made from the loaded roads, the saved paint and built parcels
    /// back in it. Its free parcels are cut once the buildings' land is told
    /// (`SimCore::apply_loaded_simulation`).
    pub parcels: ParcelBook,
    /// Pollution grid.
    pub pollution: PollutionSystem,
    /// Noise grid.
    pub noise: NoiseSystem,
    /// Growth state of the three land uses.
    pub demand: DemandSystem,
    /// New buildings chosen but not started.
    pub pending_demand_spawns: VecDeque<PendingDemandSpawnAction>,
    /// Timing wheel and counters (`SIM-02`).
    pub scheduler: SavedScheduler,
    /// Buildings, with their occupants and stock.
    pub allocator: BuildingAllocator,
    /// The saved vacancy lists' order, restored once the loaded index is rebuilt with the live
    /// asset registry (`SIM-02`).
    pub vacancy_order: SavedVacancyOrder,
    /// Households and their money.
    pub households: HouseholdSystem,
    /// Shipments under way.
    pub logistics: ShipmentSystem,
    /// Work state of the resource extractors.
    pub resource_extraction: ResourceExtractionSystem,
    /// Fields and their crops.
    pub agriculture: AgricultureSystem,
    /// Every agent.
    pub agents: AgentSystem,
    /// Parking places and cars.
    pub parking: crate::simulation::parking::ParkingSystem,
    /// The city's money.
    pub treasury: CityTreasury,
    /// Funding of the city services.
    pub service_policy: CityServicePolicy,
    /// Taxes and the rest of the city's fiscal settings.
    pub fiscal_policy: CityFiscalPolicy,
    /// Closed days of the city's budget, oldest first.
    pub budget_history: VecDeque<DailyBudgetLedgerEntry>,
}

struct DemandStateRow {
    households_to_admit_today: i64,
    households_to_remove_today: i64,
    persistent_exit_action_credit: f32,
    upgrade_action_credit: [f32; 3],
    downgrade_action_credit: [f32; 3],
    despawn_action_credit: [f32; 3],
    cheat_max_demands_enabled: bool,
    exit_eligible_today: bool,
}

fn save_budget_history(
    tx: &rusqlite::Transaction<'_>,
    budget_history: &VecDeque<DailyBudgetLedgerEntry>,
) -> SaveLoadResult<()> {
    let mut stmt = tx.prepare(
        "INSERT INTO city_budget_history(sequence, day_index, income, expenses, net, treasury, tax_income, income_tax, household_vat, business_profit_tax, property_tax, residential_property_tax, commercial_property_tax, industrial_property_tax, utility_service_revenue, benefits, unemployment_benefits, pensions, child_support, city_wages, fuel_input_purchases, imports_owa, construction_service_costs, power_produced, power_consumed, power_unmet, power_coverage, coal_inventory, coal_consumed, electricity_fuel_cost, electricity_wage_cost, electricity_revenue, electricity_net, electricity_consumption_cost, food_aid, hospital_fees) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33, ?34, ?35, ?36)",
    )?;
    for (sequence, entry) in budget_history.iter().enumerate() {
        stmt.execute(params![
            sequence as i64,
            i64::from(entry.day_index),
            entry.income,
            entry.expenses,
            entry.net,
            entry.treasury,
            entry.tax_income,
            entry.income_tax,
            entry.household_vat,
            entry.business_profit_tax,
            entry.property_tax,
            entry.residential_property_tax,
            entry.commercial_property_tax,
            entry.industrial_property_tax,
            entry.utility_service_revenue,
            entry.benefits,
            entry.unemployment_benefits,
            entry.pensions,
            entry.child_support,
            entry.city_wages,
            entry.fuel_input_purchases,
            entry.imports_owa,
            entry.construction_service_costs,
            entry.power_produced,
            entry.power_consumed,
            entry.power_unmet,
            entry.power_coverage,
            entry.coal_inventory,
            entry.coal_consumed,
            entry.electricity_fuel_cost,
            entry.electricity_wage_cost,
            entry.electricity_revenue,
            entry.electricity_net,
            entry.electricity_consumption_cost,
            entry.food_aid,
            entry.hospital_fees,
        ])?;
    }
    Ok(())
}

fn load_budget_history(conn: &Connection) -> SaveLoadResult<VecDeque<DailyBudgetLedgerEntry>> {
    let mut history = VecDeque::new();
    let mut stmt = conn.prepare(
        "SELECT day_index, income, expenses, net, treasury, tax_income, income_tax, household_vat, business_profit_tax, property_tax, residential_property_tax, commercial_property_tax, industrial_property_tax, utility_service_revenue, benefits, unemployment_benefits, pensions, child_support, city_wages, fuel_input_purchases, imports_owa, construction_service_costs, power_produced, power_consumed, power_unmet, power_coverage, coal_inventory, coal_consumed, electricity_fuel_cost, electricity_wage_cost, electricity_revenue, electricity_net, electricity_consumption_cost, food_aid, hospital_fees FROM city_budget_history ORDER BY sequence",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, f64>(1)?,
            row.get::<_, f64>(2)?,
            row.get::<_, f64>(3)?,
            row.get::<_, f64>(4)?,
            row.get::<_, f64>(5)?,
            row.get::<_, f64>(6)?,
            row.get::<_, f64>(7)?,
            row.get::<_, f64>(8)?,
            row.get::<_, f64>(9)?,
            row.get::<_, f64>(10)?,
            row.get::<_, f64>(11)?,
            row.get::<_, f64>(12)?,
            row.get::<_, f64>(13)?,
            row.get::<_, f64>(14)?,
            row.get::<_, f64>(15)?,
            row.get::<_, f64>(16)?,
            row.get::<_, f64>(17)?,
            row.get::<_, f64>(18)?,
            row.get::<_, f64>(19)?,
            row.get::<_, f64>(20)?,
            row.get::<_, f64>(21)?,
            row.get::<_, f64>(22)?,
            row.get::<_, f64>(23)?,
            row.get::<_, f64>(24)?,
            row.get::<_, f64>(25)?,
            row.get::<_, f64>(26)?,
            row.get::<_, f64>(27)?,
            row.get::<_, f64>(28)?,
            row.get::<_, f64>(29)?,
            row.get::<_, f64>(30)?,
            row.get::<_, f64>(31)?,
            row.get::<_, f64>(32)?,
            row.get::<_, f64>(33)?,
            row.get::<_, f64>(34)?,
        ))
    })?;
    for row in rows {
        let (
            day_index,
            income,
            expenses,
            net,
            treasury,
            tax_income,
            income_tax,
            household_vat,
            business_profit_tax,
            property_tax,
            residential_property_tax,
            commercial_property_tax,
            industrial_property_tax,
            utility_service_revenue,
            benefits,
            unemployment_benefits,
            pensions,
            child_support,
            city_wages,
            fuel_input_purchases,
            imports_owa,
            construction_service_costs,
            power_produced,
            power_consumed,
            power_unmet,
            power_coverage,
            coal_inventory,
            coal_consumed,
            electricity_fuel_cost,
            electricity_wage_cost,
            electricity_revenue,
            electricity_net,
            electricity_consumption_cost,
            food_aid,
            hospital_fees,
        ) = row?;
        history.push_back(DailyBudgetLedgerEntry {
            day_index: i64_to_u32(day_index)?,
            income,
            expenses,
            net,
            treasury,
            tax_income,
            income_tax,
            household_vat,
            business_profit_tax,
            property_tax,
            residential_property_tax,
            commercial_property_tax,
            industrial_property_tax,
            utility_service_revenue,
            benefits,
            unemployment_benefits,
            pensions,
            child_support,
            city_wages,
            fuel_input_purchases,
            imports_owa,
            construction_service_costs,
            power_produced,
            power_consumed,
            power_unmet,
            power_coverage,
            coal_inventory,
            coal_consumed,
            electricity_fuel_cost,
            electricity_wage_cost,
            electricity_revenue,
            electricity_net,
            electricity_consumption_cost,
            food_aid,
            hospital_fees,
        });
    }
    Ok(history)
}

/// Why a save could not be written or read, as text for the player and the log.
#[derive(Debug)]
pub struct SaveLoadError(String);
pub(crate) type SaveLoadResult<T> = Result<T, SaveLoadError>;

impl SaveLoadError {
    /// An error with its own text, for a value a save must not hold.
    pub fn custom(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl Display for SaveLoadError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for SaveLoadError {}
impl From<rusqlite::Error> for SaveLoadError {
    fn from(v: rusqlite::Error) -> Self {
        Self(v.to_string())
    }
}
impl From<std::io::Error> for SaveLoadError {
    fn from(v: std::io::Error) -> Self {
        Self(v.to_string())
    }
}
impl From<String> for SaveLoadError {
    fn from(v: String) -> Self {
        Self(v)
    }
}

// The save's view of the city's ids (`SAVE-11`): node, edge and lane ids are saved state,
// written as they are. A live edge is written at its id and a deleted one is a hole; a
// canonical node (one no merge aliases) is written at its id, its live edges or none, an
// aliased one is a hole the alias table resolves, and a retired one (`ROAD-124`) a hole
// without an alias. Bounds checks only: O(1) per reference.
pub(super) struct SnapshotMaps<'a> {
    graph: &'a RegionGraph,
    /// Bounds for building references; storage order is preserved without ID remapping.
    pub building_count: usize,
}

impl SnapshotMaps<'_> {
    // The saved id of edge `edge`: itself when the save writes it (a live edge), else `None`.
    pub(super) fn edge(&self, edge: usize) -> Option<usize> {
        self.graph
            .get_edge(edge)
            .is_some_and(|value| !value.deleted)
            .then_some(edge)
    }

    // The saved id of node `node`'s row: itself when the save writes one (a canonical node
    // not retired), else `None` (out of bounds, merged into another or retired).
    pub(super) fn node(&self, node: u32) -> Option<u32> {
        ((node as usize) < self.graph.node_count()
            && self.graph.get_valid_node(node) == node
            && !self.graph.is_retired_node(node))
        .then_some(node)
    }
}

/// Entry point to save the live simulation state to a SQLite database.
pub fn save_to_sqlite(path: &Path, view: SaveGameView<'_>) -> SaveLoadResult<()> {
    view.config.validate()?;
    view.parking.validate_custody(view.agents,view.households)?;
    validate_time_state(view.time, view.agents.sim_time)?;
    if let Some(camera) = view.camera {
        camera.validate()?;
    }
    let maps = build_snapshot_maps(view.graph, view.allocator)?;
    sqlite::write_sqlite_snapshot(path, SCHEMA, |tx| write_snapshot(tx, view, &maps))
}

fn write_snapshot(
    tx: &rusqlite::Transaction<'_>,
    view: SaveGameView<'_>,
    maps: &SnapshotMaps,
) -> SaveLoadResult<()> {
    if let Some(camera) = view.camera {
        camera::save_camera_state(tx, camera)?;
    }
    tx.execute(
        "INSERT INTO save_meta(version, saved_at_unix, game_build) VALUES (?1, ?2, ?3)",
        params![SAVE_VERSION, view.saved_at_unix, GAME_BUILD],
    )?;
    tx.execute(
        "INSERT INTO world_config(width_m, height_m, terrain_cell_m, terrain_chunk_m, terrain_base_elevation_m, env_cell_m, zone_cell_m) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            view.config.width_m,
            view.config.height_m,
            view.config.terrain_cell_m,
            WorldConfig::TERRAIN_CHUNK_M,
            view.config.terrain_base_elevation_m,
            view.config.env_cell_m,
            view.config.zone_cell_m
        ],
    )?;
    tx.execute(
        "INSERT INTO vegetation_config(enabled, seed, coverage, canopy_stems_per_ha) VALUES (?1, ?2, ?3, ?4)",
        params![
            i64::from(view.vegetation.enabled),
            i64::from(view.vegetation.seed),
            view.vegetation.coverage,
            view.vegetation.canopy_stems_per_ha
        ],
    )?;
    vegetation::save(tx, view.vegetation_edits)?;
    weather::save_weather_state(tx, view.weather)?;
    garbage::save(tx, view.garbage)?;
    tx.execute("INSERT INTO time_state(time_elapsed, speed_multiplier, day_index, minute_of_day, seconds_per_day, agent_sim_time) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![view.time.time_elapsed, view.time.speed_multiplier, i64::from(view.time.day_index), i64::from(view.time.minute_of_day), view.time.seconds_per_day, view.agents.sim_time])?;
    tx.execute(
        "INSERT INTO city_treasury(balance, lifetime_build_cost, lifetime_tax_revenue, last_daily_upkeep, last_daily_income_tax, last_daily_household_vat, last_daily_business_profit_tax, last_daily_property_tax, last_daily_residential_property_tax, last_daily_commercial_property_tax, last_daily_industrial_property_tax, pending_income_tax, pending_household_vat, pending_business_profit_tax, pending_property_tax, pending_residential_property_tax, pending_commercial_property_tax, pending_industrial_property_tax, ledger_build_cost) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
        params![
            view.treasury.balance,
            view.treasury.lifetime_build_cost,
            view.treasury.lifetime_tax_revenue,
            view.treasury.last_daily_upkeep,
            view.treasury.last_daily_income_tax,
            view.treasury.last_daily_household_vat,
            view.treasury.last_daily_business_profit_tax,
            view.treasury.last_daily_property_tax,
            view.treasury.last_daily_residential_property_tax,
            view.treasury.last_daily_commercial_property_tax,
            view.treasury.last_daily_industrial_property_tax,
            view.treasury.pending_income_tax,
            view.treasury.pending_household_vat,
            view.treasury.pending_business_profit_tax,
            view.treasury.pending_property_tax,
            view.treasury.pending_residential_property_tax,
            view.treasury.pending_commercial_property_tax,
            view.treasury.pending_industrial_property_tax,
            view.treasury.ledger_build_cost,
        ],
    )?;
    tx.execute(
        "INSERT INTO city_service_policy(electricity_funding) VALUES (?1)",
        params![view.service_policy.electricity_funding.clamp(0.0, 1.0)],
    )?;
    tx.execute(
        "INSERT INTO city_fiscal_policy(unemployment_benefit_per_adult_per_day, unemployment_max_days, pension_per_elder_per_day, child_support_per_child_per_day, income_tax_rate, household_vat_rate, business_profit_tax_rate, residential_property_tax_per_home_per_day, commercial_property_tax_per_building_per_day, industrial_property_tax_per_building_per_day, property_tax_level_multiplier, food_aid_days, hospital_fee) VALUES (?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?1, ?13)",
        params![
            i64::from(view.fiscal_policy.food_aid_days),
            view.fiscal_policy.unemployment_benefit_per_adult_per_day,
            i64::from(view.fiscal_policy.unemployment_max_days),
            view.fiscal_policy.pension_per_elder_per_day,
            view.fiscal_policy.child_support_per_child_per_day,
            view.fiscal_policy.income_tax_rate,
            view.fiscal_policy.household_vat_rate,
            view.fiscal_policy.business_profit_tax_rate,
            view.fiscal_policy.residential_property_tax_per_home_per_day,
            view.fiscal_policy.commercial_property_tax_per_building_per_day,
            view.fiscal_policy.industrial_property_tax_per_building_per_day,
            view.fiscal_policy.property_tax_level_multiplier,
            view.fiscal_policy.hospital_fee,
        ],
    )?;
    save_budget_history(tx, view.budget_history)?;

    world::save_world(
        tx,
        view.terrain,
        view.water,
        view.resource_deposits,
        view.allocator,
        view.households,
        view.logistics,
        view.resource_extraction,
        view.agriculture,
        view.demand,
        view.pending_demand_spawns,
        view.pollution,
        view.noise,
        maps,
    )?;
    world::save_biome_map(tx, view.biome_map)?;
    world::save_supplier_roll(tx, &view.logistics.saved_supplier_roll(view.network))?;
    // Rolling buffers count as current while the CCH matches the saved road graph.
    let layout = view
        .network
        .cch_current()
        .then_some(view.network.cch_graph.build_generation);
    world::save_household_queue_state(tx, view.households, layout)?;
    demand_queues::save(
        tx,
        view.allocator,
        view.households,
        view.demand,
        view.graph,
    )?;
    network::save_network(
        tx,
        view.graph,
        maps,
        view.network.lane_system.lanes.len(),
    )?;
    // Kerb bays name their edges by id, which the save keeps (`SAVE-11`). A retired bay can
    // outlive its deleted edge for its borrower; that edge is a hole in the loaded graph, and
    // load validation skips inactive bays.
    let parking = view
        .parking
        .save_json_with_households(|source| source, &view.households.parking_changes)?;
    tx.execute("INSERT INTO parking_state VALUES (1,?1)", [parking])?;
    agents::save_agents(tx, view.agents, view.graph, view.network, maps)?;
    service_rounds::save(tx, view.services, view.agents)?;
    gridlock::save(tx, view.agents, view.graph, view.network)?;
    congestion::save(tx, view.graph, view.network, maps)?;
    workplace_quotes::save(tx, view.households, view.allocator, view.network, maps)?;
    census_inputs::save(
        tx,
        view.households,
        view.allocator,
        view.network,
        view.time,
        maps,
    )?;
    scheduler::save(tx, &view.scheduler)?;
    parcels::save(
        tx,
        view.parcels,
        &view.demand.saved_parcel_owners(),
        view.allocator,
    )?;
    handles::save(
        tx,
        handles::HandleKind::Buildings,
        &view.allocator.building_handles,
        view.allocator.buildings.len(),
    )?;
    handles::save(
        tx,
        handles::HandleKind::Households,
        &view.households.handles,
        view.households.households.len(),
    )?;
    handles::save(
        tx,
        handles::HandleKind::Agents,
        &view.agents.handles,
        view.agents.len(),
    )?;

    Ok(())
}

/// Reads only a snapshot's road graph, without writing to the file, for routing benchmarks.
#[cfg(any(test, feature = "test-support"))]
pub fn load_road_graph(path: &Path) -> SaveLoadResult<RegionGraph> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    read_save_format(&conn).map_err(|refused| SaveLoadError::custom(refused.message))?;
    let mut graph = network::load_graph(&conn)?;
    graph.rebuild_adjacency_list();
    Ok(graph)
}

// The save's format, refused unless it is `SAVE_VERSION` (`SAVE-14`): a save loads only at the
// current format, and the refusal names the save's format and the game's.
fn read_save_format(conn: &Connection) -> Result<(), Refused> {
    let version: i64 = conn.query_row("SELECT version FROM save_meta LIMIT 1", [], |row| {
        row.get(0)
    })?;
    if version > SAVE_VERSION {
        return Err(Refused::new(
            RefusalKind::Newer,
            format!(
                "This save is from a newer version of the game (format {version}) and cannot \
                 be loaded; this version reads format {SAVE_VERSION}."
            ),
        ));
    }
    if version < SAVE_VERSION {
        return Err(Refused::new(
            RefusalKind::Older,
            format!(
                "This save is from an older version of the game (format {version}) and cannot \
                 be loaded; this version reads format {SAVE_VERSION}."
            ),
        ));
    }
    Ok(())
}

// The save's format and world config, refused as the load refuses them: the format
// ([`read_save_format`]), then a world from before the aligned grid (10 m cells, 520 m chunks,
// other sides), with the rule it breaks. Two one-row queries: no terrain, network or city table
// is read.
fn read_save_header(conn: &Connection) -> Result<WorldConfig, Refused> {
    read_save_format(conn)?;
    let (config, terrain_chunk_m) = conn.query_row(
        "SELECT width_m, height_m, terrain_cell_m, terrain_chunk_m, terrain_base_elevation_m, env_cell_m, zone_cell_m FROM world_config LIMIT 1",
        [],
        |r| {
            Ok((
                WorldConfig::new(r.get(0)?, r.get(1)?, r.get(5)?, r.get(6)?)
                    .with_terrain_resolution(r.get(2)?)
                    .with_base_elevation(r.get(4)?),
                r.get::<_, f32>(3)?,
            ))
        },
    )?;
    config
        .validate_stored(terrain_chunk_m)
        .map_err(|rule| Refused::new(RefusalKind::BeforeGrid, rule))?;
    Ok(config)
}

/// Whether the game loads the save at `path`, decided from its header as [`load_from_sqlite`]
/// decides it (`UI-16`): the format, then the aligned grid; an unreadable file is damaged.
/// Opens the file read-only and reads two one-row tables: O(1) pages, whatever the city's size.
/// Content damaged past the header is found only by the load.
pub fn check_save(path: &Path) -> Result<(), Refused> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    read_save_header(&conn).map(drop)
}

/// Entry point to load a simulation state from a SQLite database.
pub fn load_from_sqlite(
    path: &Path,
    registry: &crate::assets::AssetRegistry,
) -> SaveLoadResult<LoadedSimulation> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    // The format and the grid are checked by the Load list's own header read (`UI-16`).
    let config =
        read_save_header(&conn).map_err(|refused| SaveLoadError::custom(refused.message))?;
    let camera = camera::load_camera_state(&conn)?;
    let vegetation = {
        let row: (i64, i64, f32, f32) = conn.query_row(
            "SELECT enabled, seed, coverage, canopy_stems_per_ha FROM vegetation_config LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        VegetationConfig {
            enabled: row.0 != 0,
            seed: i64_to_u32(row.1)?,
            coverage: row.2,
            canopy_stems_per_ha: row.3,
        }
    };
    let vegetation_edits = vegetation::load(&conn)?;
    let time_r: (f64, f32, i64, i64, f64, f32) = conn.query_row("SELECT time_elapsed, speed_multiplier, day_index, minute_of_day, seconds_per_day, agent_sim_time FROM time_state LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?;
    let time = TimeSystem {
        time_elapsed: time_r.0,
        speed_multiplier: time_r.1,
        day_index: i64_to_u32(time_r.2)?,
        minute_of_day: i64_to_u16(time_r.3)?,
        seconds_per_day: time_r.4,
    };
    validate_time_state(&time, time_r.5)?;
    let weather = weather::load_weather_state(&conn)?;
    let garbage = garbage::load(&conn)?;

    let terrain = world::load_terrain(&conn, &config)?;
    let water = world::load_water(&conn, &config, terrain.width, terrain.height)?;
    let resource_deposits = world::load_resource_deposits(&conn, &config)?;
    let mut biome_map = world::load_biome_map(&conn, &config)?;
    // The exposed bedrock is derived, not saved: rebuilt from what the save holds, as the live
    // game keeps it through its edits (`VEG-48`).
    crate::simulation::biome::bedrock::rebuild_all(
        &mut biome_map,
        &terrain,
        &water,
        vegetation.seed,
    );
    let demand_row = conn.query_row(
        "SELECT households_to_admit_today, households_to_remove_today, persistent_exit_action_credit, upgrade_action_credit_residential, upgrade_action_credit_commercial, upgrade_action_credit_industrial, downgrade_action_credit_residential, downgrade_action_credit_commercial, downgrade_action_credit_industrial, despawn_action_credit_residential, despawn_action_credit_commercial, despawn_action_credit_industrial, cheat_max_demands_enabled, exit_eligible_today FROM demand_state LIMIT 1",
        [],
        |r| {
            Ok(DemandStateRow {
                households_to_admit_today: r.get(0)?,
                households_to_remove_today: r.get(1)?,
                persistent_exit_action_credit: r.get(2)?,
                upgrade_action_credit: [r.get(3)?, r.get(4)?, r.get(5)?],
                downgrade_action_credit: [r.get(6)?, r.get(7)?, r.get(8)?],
                despawn_action_credit: [r.get(9)?, r.get(10)?, r.get(11)?],
                cheat_max_demands_enabled: r.get::<_, i64>(12)? != 0,
                exit_eligible_today: r.get::<_, i64>(13)? != 0,
            })
        },
    )?;
    let mut demand = DemandSystem::with_persisted_state(
        i64_to_u32(demand_row.households_to_admit_today)?,
        i64_to_u32(demand_row.households_to_remove_today)?,
        demand_row.persistent_exit_action_credit,
        demand_row.upgrade_action_credit,
        demand_row.downgrade_action_credit,
        demand_row.despawn_action_credit,
        demand_row.cheat_max_demands_enabled,
    );
    demand.exit_eligible_today = demand_row.exit_eligible_today;
    let (admission, removal): (Vec<u8>, Vec<u8>) = conn.query_row(
        "SELECT admission, removal FROM demand_diagnostics WHERE singleton = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    demand
        .restore_household_diagnostics(&admission, &removal)
        .map_err(SaveLoadError::custom)?;
    world::load_demand_hour_plan(&conn, &mut demand)?;
    let planning_setup: Option<Vec<u8>> = conn
        .query_row(
            "SELECT setup FROM demand_planning_setup WHERE singleton = 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let pending_demand_spawns = world::load_pending_demand_spawns(&conn)?;
    let scheduler = scheduler::load(&conn)?;
    demand
        .restore_snapshot_sweep(&scheduler.demand_snapshot)
        .map_err(SaveLoadError::custom)?;
    let pollution = world::load_grid_system::<PollutionSystem>(&conn, &config, "pollution_state")?;
    let noise = world::load_grid_system::<NoiseSystem>(&conn, &config, "noise_state")?;

    let mut graph = network::load_graph(&conn)?;
    let zone_profiles = crate::simulation::zoning::load_builtin_profile_registry()
        .unwrap_or_else(|err| panic!("could not load built-in zoning profiles: {err}"));
    let mut allocator = world::load_buildings(&conn, registry, &zone_profiles)?;
    parcels::refuse_retired_lot_land(&allocator)?;
    let vacancy_order = world::load_vacancy_order(&conn, allocator.buildings.len())?;
    let mut households = world::load_households(&conn)?;
    households.graveyards = world::load_graveyards(&conn, allocator.buildings.len())?;
    households.hospitals = world::load_hospitals(&conn, allocator.buildings.len())?;
    let mut logistics = world::load_shipments(&conn)?;
    if scheduler.logistics_next_shipment_id < logistics.first_free_shipment_id() {
        return Err(SaveLoadError::custom(
            "saved shipment id counter is behind a saved shipment",
        ));
    }
    logistics.next_shipment_id = scheduler.logistics_next_shipment_id;
    let resource_extraction =
        world::load_resource_extraction(&conn, allocator.buildings.len())?;
    let agriculture = world::load_agriculture(&conn, allocator.buildings.len())?;
    let mut agents = agents::load_agents(&conn, time_r.5)?;
    allocator.building_handles = handles::load(
        &conn,
        handles::HandleKind::Buildings,
        allocator.buildings.len(),
    )?;
    households.handles = handles::load(
        &conn,
        handles::HandleKind::Households,
        households.households.len(),
    )?;
    world::load_food_aid_lines(&conn, &mut households, allocator.buildings.len())?;
    agents.handles = handles::load(&conn, handles::HandleKind::Agents, agents.len())?;
    demand_queues::load(&conn, &mut allocator, &mut households, &mut demand)?;
    if let Some(setup) = planning_setup {
        demand
            .restore_planning_setup(&setup, &allocator, &households)
            .map_err(SaveLoadError::custom)?;
    }
    type TreasuryRow = (
        f64,
        f64,
        f64,
        f64,
        f64,
        f64,
        f64,
        f64,
        f64,
        f64,
        f64,
        f64,
        f64,
        f64,
        f64,
        f64,
        f64,
        f64,
    );
    let treasury_row: TreasuryRow = conn.query_row(
        "SELECT balance, lifetime_build_cost, lifetime_tax_revenue, last_daily_upkeep, last_daily_income_tax, last_daily_household_vat, last_daily_business_profit_tax, last_daily_property_tax, last_daily_residential_property_tax, last_daily_commercial_property_tax, last_daily_industrial_property_tax, pending_income_tax, pending_household_vat, pending_business_profit_tax, pending_property_tax, pending_residential_property_tax, pending_commercial_property_tax, pending_industrial_property_tax FROM city_treasury LIMIT 1",
        [],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
                r.get(10)?,
                r.get(11)?,
                r.get(12)?,
                r.get(13)?,
                r.get(14)?,
                r.get(15)?,
                r.get(16)?,
                r.get(17)?,
            ))
        },
    )?;
    let treasury = CityTreasury {
        balance: treasury_row.0,
        lifetime_build_cost: treasury_row.1,
        lifetime_tax_revenue: treasury_row.2,
        last_daily_upkeep: treasury_row.3,
        last_daily_income_tax: treasury_row.4,
        last_daily_household_vat: treasury_row.5,
        last_daily_business_profit_tax: treasury_row.6,
        last_daily_property_tax: treasury_row.7,
        last_daily_residential_property_tax: treasury_row.8,
        last_daily_commercial_property_tax: treasury_row.9,
        last_daily_industrial_property_tax: treasury_row.10,
        pending_income_tax: treasury_row.11,
        pending_household_vat: treasury_row.12,
        pending_business_profit_tax: treasury_row.13,
        pending_property_tax: treasury_row.14,
        pending_residential_property_tax: treasury_row.15,
        pending_commercial_property_tax: treasury_row.16,
        pending_industrial_property_tax: treasury_row.17,
        ledger_build_cost: conn
            .query_row("SELECT ledger_build_cost FROM city_treasury LIMIT 1", [], |row| {
                row.get(0)
            })?,
    };

    resource_extraction.apply_work_area_scales(&mut allocator);
    agriculture.apply_work_area_scales(&mut allocator);
    (households.census_inputs, households.census_run) = census_inputs::load(&conn)?;

    let mut transit_network = TransitNetwork::new_for_world(&config);
    network::rebuild_loaded_graph_runtime(&graph, &mut transit_network)?;
    transit_network.lane_system.rebuild(&mut graph);
    // The lanes go to their saved ids before anything derives from them (`SAVE-11`).
    let placed_lanes = agents::place_lanes_at_saved_ids(&conn, &mut transit_network)?;
    transit_network
        .lane_system
        .sync_heights_to_visible_surface(&graph, &transit_network.roadbed);

    // The parcel book (`docs/parcels.md` section 19.3, "a load"): its store from nothing on the
    // loaded roads, the saved paint and built parcels put back and checked against the blocks
    // and the buildings (`save/parcels.rs`). Its buildings then take their poses from their
    // saved rectangles, before the derived transforms, which keep them.
    let world_frame = WorldFrame::of_world(&config);
    let mut saved_parcels = parcels::load(&conn, &world_frame)?;
    demand.restore_parcel_owners(&std::mem::take(&mut saved_parcels.owners));
    let mut parcel_book = ParcelBook::from_roads(world_frame, &graph, &transit_network.roadbed);
    let drives = std::mem::take(&mut saved_parcels.drives);
    parcels::restore(&mut parcel_book, saved_parcels, &allocator, registry, &drives)?;
    parcels::attach_buildings(&mut allocator, &parcel_book, registry, &drives)?;

    // The loaded store's own registry is empty until the load hands the live one over: the
    // verges are measured on the live catalogue's sites (`PARCEL-52`).
    let sites = crate::simulation::buildings::allocator::SiteSource::new(registry);
    allocator.recompute_loaded_transforms(&graph, config.zone_cell_m, sites)?;
    allocator.rebuild_loaded_entrance_cache(&graph, &transit_network.lane_system, sites);
    let lane_remap = agents::restore_lane_references(
        &conn,
        &mut agents,
        &graph,
        &mut transit_network,
        placed_lanes,
    )?;
    gridlock::load(&conn, &mut agents, &lane_remap)?;
    let services = service_rounds::load(&conn, &mut agents)?;
    allocator.rebuild_zone_index();
    allocator.dirty = true;
    transit_network.cch_graph = CchGraph::build(&graph);
    congestion::load(&conn, &graph, &mut transit_network)?;
    agents::validate_loaded_agents(&mut agents, &graph, &allocator)?;
    agents::count_workers_by_level(&agents, &mut allocator);
    allocator.count_pupils_and_ill(&agents);
    if !households.hospitals.marks_match(&agents) {
        return Err(SaveLoadError::custom("a patient waits for an ambulance without a fetch"));
    }
    households.count_unemployed_schooled(&agents);
    agents.clear_routes_with_illegal_turns(&transit_network.lane_system, &graph);
    workplace_quotes::load(
        &conn,
        &mut households,
        &allocator,
        &transit_network,
    )?;

    let service_policy = conn.query_row(
        "SELECT electricity_funding FROM city_service_policy LIMIT 1",
        [],
        |r| {
            Ok(CityServicePolicy {
                electricity_funding: r.get::<_, f32>(0)?.clamp(0.0, 1.0),
            })
        },
    )?;
    let fiscal_policy = load_fiscal_policy(&conn)?;
    let budget_history = load_budget_history(&conn)?;
    // Household member lists are derived, in canonical member order (`SIM-02-I`).
    agents.rebuild_household_members();
    agents.recount_combinations();

    let parking_json: String = conn.query_row(
        "SELECT data FROM parking_state WHERE singleton=1",
        [],
        |r| r.get(0),
    )?;
    let mut parking = crate::simulation::parking::ParkingSystem::load_json(&parking_json)?;
    // The saved events come first; a load repair's removal may have queued its own after them.
    let mut parking_changes: Vec<_> = std::mem::take(&mut parking.pending_households).into_iter().map(crate::simulation::core::handles::Handle::from_bits).collect();
    parking_changes.append(&mut households.parking_changes);
    households.parking_changes = parking_changes;
    // After the member lists and the parking events: the households it creates publish their
    // cars as an arrival's do (`ECON-29`).
    households.unhouse_homeless_arrival_carriers(&mut agents, &allocator, time.day_index);
    parking.validate_sources(&allocator, &graph)?;
    parking.validate_custody(&agents,&households)?;
    Ok(LoadedSimulation {
        vegetation,
        vegetation_edits,
        camera,
        config,
        time,
        weather,
        garbage,
        services,
        terrain,
        water,
        resource_deposits,
        biome_map,
        graph,
        transit_network,
        zone_profiles,
        parcels: parcel_book,
        pollution,
        noise,
        demand,
        pending_demand_spawns,
        scheduler,
        allocator,
        vacancy_order,
        households,
        logistics,
        resource_extraction,
        agriculture,
        agents,
        treasury,
        service_policy,
        fiscal_policy,
        budget_history,
        parking,
    })
}

fn validate_time_state(time: &TimeSystem, agent_sim_time: f32) -> SaveLoadResult<()> {
    validate_day_duration(time.seconds_per_day).map_err(SaveLoadError::custom)?;
    let seconds_per_minute = time.seconds_per_minute();
    if !time.time_elapsed.is_finite()
        || !(0.0..seconds_per_minute).contains(&time.time_elapsed)
        || validated_simulation_speed(time.speed_multiplier) != Some(time.speed_multiplier)
        || time.day_index == 0
        || time.minute_of_day >= MINUTES_PER_DAY
        || !agent_sim_time.is_finite()
        || agent_sim_time < 0.0
    {
        return Err(SaveLoadError::custom("invalid saved clock state"));
    }
    Ok(())
}

fn load_fiscal_policy(conn: &Connection) -> SaveLoadResult<CityFiscalPolicy> {
    let row: (f32, i64, f32, f32, f32, f32, f32, f32, f32, f32, f32) = conn.query_row(
        "SELECT unemployment_benefit_per_adult_per_day, unemployment_max_days, pension_per_elder_per_day, child_support_per_child_per_day, income_tax_rate, household_vat_rate, business_profit_tax_rate, residential_property_tax_per_home_per_day, commercial_property_tax_per_building_per_day, industrial_property_tax_per_building_per_day, property_tax_level_multiplier FROM city_fiscal_policy LIMIT 1",
        [],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
                r.get(10)?,
            ))
        },
    )?;
    let mut policy = CityFiscalPolicy::default();
    let (food_aid_days, hospital_fee): (i64, f32) = conn.query_row(
        "SELECT food_aid_days, hospital_fee FROM city_fiscal_policy LIMIT 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    policy.set_value(crate::simulation::economy::fiscal::POLICY_HOSPITAL_FEE, hospital_fee);
    policy.set_value(
        crate::simulation::economy::fiscal::POLICY_FOOD_AID_DAYS,
        food_aid_days as f32,
    );
    policy.set_value(
        crate::simulation::economy::fiscal::POLICY_UNEMPLOYMENT_BENEFIT,
        row.0,
    );
    policy.set_value(
        crate::simulation::economy::fiscal::POLICY_UNEMPLOYMENT_MAX_DAYS,
        row.1 as f32,
    );
    policy.set_value(crate::simulation::economy::fiscal::POLICY_PENSION, row.2);
    policy.set_value(
        crate::simulation::economy::fiscal::POLICY_CHILD_SUPPORT,
        row.3,
    );
    policy.set_value(crate::simulation::economy::fiscal::POLICY_INCOME_TAX, row.4);
    policy.set_value(
        crate::simulation::economy::fiscal::POLICY_HOUSEHOLD_VAT,
        row.5,
    );
    policy.set_value(
        crate::simulation::economy::fiscal::POLICY_BUSINESS_PROFIT_TAX,
        row.6,
    );
    policy.set_value(
        crate::simulation::economy::fiscal::POLICY_RESIDENTIAL_PROPERTY_TAX,
        row.7,
    );
    policy.set_value(
        crate::simulation::economy::fiscal::POLICY_COMMERCIAL_PROPERTY_TAX,
        row.8,
    );
    policy.set_value(
        crate::simulation::economy::fiscal::POLICY_INDUSTRIAL_PROPERTY_TAX,
        row.9,
    );
    policy.set_value(
        crate::simulation::economy::fiscal::POLICY_PROPERTY_TAX_LEVEL_MULTIPLIER,
        row.10,
    );
    Ok(policy)
}

// The save's id view, after checking that every building names a live edge (or is the unzoned
// placeholder). O(buildings).
fn build_snapshot_maps<'a>(
    graph: &'a RegionGraph,
    allocator: &BuildingAllocator,
) -> SaveLoadResult<SnapshotMaps<'a>> {
    let maps = SnapshotMaps {
        graph,
        building_count: allocator.buildings.len(),
    };
    for (index, b) in allocator.buildings.iter().enumerate() {
        if maps.edge(b.edge_idx).is_none()
            && !(b.parcel_id.is_none() && b.zone_type == crate::simulation::zoning::ZoneType::None)
        {
            return Err(SaveLoadError::custom(format!(
                "bld edge missing: building {index} names edge {}",
                b.edge_idx
            )));
        }
    }
    Ok(maps)
}

pub(super) fn pack_f32_slice(v: &[f32]) -> Vec<u8> {
    let mut b = Vec::with_capacity(v.len() * 4);
    for &x in v {
        b.extend_from_slice(&x.to_le_bytes());
    }
    b
}
pub(super) fn unpack_f32_blob(b: &[u8], len: usize) -> SaveLoadResult<Vec<f32>> {
    if b.len() != len * 4 {
        return Err(SaveLoadError::custom("f32 blob size mismatch"));
    }
    let mut v = Vec::with_capacity(len);
    for c in b.as_chunks::<4>().0 {
        v.push(f32::from_le_bytes([c[0], c[1], c[2], c[3]]));
    }
    Ok(v)
}
pub(super) fn pack_u16_slice(v: &[u16]) -> Vec<u8> {
    let mut b = Vec::with_capacity(v.len() * 2);
    for &x in v {
        b.extend_from_slice(&x.to_le_bytes());
    }
    b
}
pub(super) fn unpack_u16_blob(b: &[u8], len: usize) -> SaveLoadResult<Vec<u16>> {
    if b.len() != len * 2 {
        return Err(SaveLoadError::custom("u16 blob size mismatch"));
    }
    let mut v = Vec::with_capacity(len);
    for c in b.as_chunks::<2>().0 {
        v.push(u16::from_le_bytes([c[0], c[1]]));
    }
    Ok(v)
}
pub(super) fn optional_building_to_db(v: usize, m: &SnapshotMaps) -> SaveLoadResult<i64> {
    if v == usize::MAX {
        Ok(NONE_REF)
    } else if v < m.building_count {
        usize_to_i64(v)
    } else {
        Err(SaveLoadError::custom("building reference out of bounds"))
    }
}
pub(super) fn optional_edge_to_db(v: usize, m: &SnapshotMaps) -> SaveLoadResult<i64> {
    if v == usize::MAX {
        Ok(NONE_REF)
    } else {
        usize_to_i64(
            m.edge(v)
                .ok_or_else(|| SaveLoadError::custom("missing edge map"))?,
        )
    }
}
// A node reference is written as it is (`SAVE-11`): a merged node's id loads with its alias.
pub(super) fn optional_node_to_db(graph: &RegionGraph, v: u32) -> SaveLoadResult<i64> {
    if v == u32::MAX {
        Ok(NONE_REF)
    } else {
        network::canonical_existing_node(graph, v)?;
        Ok(i64::from(v))
    }
}
pub(super) fn db_to_optional_usize(v: i64) -> SaveLoadResult<usize> {
    if v == NONE_REF {
        Ok(usize::MAX)
    } else {
        i64_to_usize(v)
    }
}
pub(super) fn db_to_optional_u32(v: i64) -> SaveLoadResult<u32> {
    if v == NONE_REF {
        Ok(u32::MAX)
    } else {
        i64_to_u32(v)
    }
}
pub(super) fn optional_u64_to_db(v: u64) -> SaveLoadResult<i64> {
    if v == u64::MAX {
        Ok(NONE_REF)
    } else {
        u64_to_i64(v)
    }
}
pub(super) fn db_to_optional_u64(v: i64) -> SaveLoadResult<u64> {
    if v == NONE_REF {
        Ok(u64::MAX)
    } else {
        i64_to_u64(v)
    }
}
pub(super) fn usize_to_i64(v: usize) -> SaveLoadResult<i64> {
    i64::try_from(v).map_err(|_| SaveLoadError::custom("usize overflow"))
}
// A land id or an applicant seed, written as its bits (`docs/parcels.md` section 19.6): a free
// parcel key has its top bit set, which a checked conversion would refuse. Read back by
// [`bits_from_db`]; what the bits name is checked where it is read.
pub(super) fn bits_to_db(v: u64) -> i64 {
    v as i64
}
pub(super) fn bits_from_db(v: i64) -> u64 {
    v as u64
}
pub(super) fn u64_to_i64(v: u64) -> SaveLoadResult<i64> {
    i64::try_from(v).map_err(|_| SaveLoadError::custom("u64 overflow"))
}
/// Saved `(slot, generation)` columns of an entity handle; the absent handle is `(-1, 0)`.
pub(super) fn handle_to_db<K>(handle: Handle<K>) -> (i64, i64) {
    if handle.is_none() {
        (NONE_REF, 0)
    } else {
        (i64::from(handle.index()), i64::from(handle.generation()))
    }
}
pub(super) fn handle_from_db<K>(slot: i64, generation: i64) -> SaveLoadResult<Handle<K>> {
    if slot == NONE_REF {
        return Ok(Handle::NONE);
    }
    let slot = i64_to_u32(slot)?;
    if slot == u32::MAX {
        return Err(SaveLoadError::custom("entity handle slot out of range"));
    }
    Ok(Handle::from_parts(slot, i64_to_u32(generation)?))
}
pub(super) fn i64_to_u64(v: i64) -> SaveLoadResult<u64> {
    u64::try_from(v).map_err(|_| SaveLoadError::custom("u64 underflow"))
}
pub(super) fn i64_to_usize(v: i64) -> SaveLoadResult<usize> {
    usize::try_from(v).map_err(|_| SaveLoadError::custom("usize underflow"))
}
pub(super) fn i64_to_u32(v: i64) -> SaveLoadResult<u32> {
    u32::try_from(v).map_err(|_| SaveLoadError::custom("u32 overflow"))
}
pub(super) fn i64_to_u16(v: i64) -> SaveLoadResult<u16> {
    u16::try_from(v).map_err(|_| SaveLoadError::custom("u16 overflow"))
}
pub(super) fn i64_to_u8(v: i64) -> SaveLoadResult<u8> {
    u8::try_from(v).map_err(|_| SaveLoadError::custom("u8 overflow"))
}
pub(super) fn i64_to_i8(v: i64) -> SaveLoadResult<i8> {
    i8::try_from(v).map_err(|_| SaveLoadError::custom("i8 overflow"))
}
