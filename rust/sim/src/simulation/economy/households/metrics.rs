// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared household economy metrics and profile helpers.

use crate::simulation::buildings::allocator::Building;
#[cfg(any(test, feature = "test-support"))]
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::agents::ages::arrival_schooling;
use crate::simulation::economy::agents::{
    AdultSchooling, HouseholdAgeComposition, MAX_ADULTS_PER_HOUSEHOLD, household_age_composition,
};
use crate::simulation::economy::definitions::{
    EconomyProfileRuntime, EconomyProfileRuntimeKind, HOUSEHOLD_DEMAND_PROFILE_ID,
    HOUSEHOLD_SUPPLY_RESOURCE_ID, ResourceRuntimeId, RuntimeEconomyCatalog, RuntimeEconomyTuning,
    RuntimeResourcePort, SchoolingShares, TierCounts,
};
use crate::simulation::economy::resource_totals::add_resource_amount;
use crate::simulation::work_area::{
    minimum_work_area_workers, profile_kind_uses_explicit_work_area, sanitize_work_area_scale,
    scaled_work_area_worker_capacity,
};
use crate::simulation::zoning::ZoneType;

/// The most members of an arriving household.
pub const MAX_STARTER_IMMIGRANT_HOUSEHOLD_SIZE: u16 = 6;
const STARTER_IMMIGRANT_HOUSEHOLD_SIZE_BUCKETS: [u16; 16] =
    [1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 3, 3, 4, 5, 6];
const HOUSEHOLD_BASE_AREA_M2: f32 = 25.0;
const HOUSEHOLD_ADULT_AREA_M2: f32 = 22.0;
const HOUSEHOLD_CHILD_AREA_M2: f32 = 12.0;
const MIN_POSITIVE_VALUE: f32 = 0.000_1;
/// `utility_service` of a plant that sells electricity.
pub const UTILITY_SERVICE_POWER: &str = "power";
const UTILITY_SERVICE_WATER: &str = "water";
const UTILITY_SERVICE_SEWAGE: &str = "sewage";
/// Every `utility_service` a plant may sell, in the order the city counts them.
pub const UTILITY_SERVICES: [&str; 3] = [
    UTILITY_SERVICE_POWER,
    UTILITY_SERVICE_WATER,
    UTILITY_SERVICE_SEWAGE,
];

/// Shared conversion from authored daily recipe rates to operational-hour production.
pub const OPERATIONAL_HOURS_PER_DAY: f32 = 24.0;

/// Days that `stock` lasts `member_count` members who each use `consumption_rate` a day; 0 when
/// nobody uses any.
pub fn stock_days(stock: f32, member_count: u16, consumption_rate: f32) -> f32 {
    let daily_consumption = member_count as f32 * consumption_rate;
    if daily_consumption <= 0.0 {
        0.0
    } else {
        stock / daily_consumption
    }
}

/// The profile `building` works by; `None` without one, or when its binding is broken. O(1).
pub fn economy_profile_for_building<'a>(
    catalog: &'a RuntimeEconomyCatalog,
    building: &Building,
) -> Option<&'a EconomyProfileRuntime> {
    if building.economy_broken || building.economy_profile_runtime_id == 0 {
        return None;
    }
    catalog.profile_by_runtime_id(building.economy_profile_runtime_id)
}

/// The profile of what every home uses, [`HOUSEHOLD_DEMAND_PROFILE_ID`], which a catalog must have.
/// O(log profiles).
pub fn household_demand_profile(catalog: &RuntimeEconomyCatalog) -> &EconomyProfileRuntime {
    catalog
        .profile_for_id(HOUSEHOLD_DEMAND_PROFILE_ID)
        .unwrap_or_else(|| {
            panic!(
                "runtime economy catalog missing required profile '{}'",
                HOUSEHOLD_DEMAND_PROFILE_ID
            )
        })
}

/// The resource households shop for, [`HOUSEHOLD_SUPPLY_RESOURCE_ID`], which a catalog must have.
/// O(log resources).
pub fn household_supply_resource_runtime_id(
    catalog: &RuntimeEconomyCatalog,
) -> ResourceRuntimeId {
    catalog
        .resource_runtime_id_for_id(HOUSEHOLD_SUPPLY_RESOURCE_ID)
        .unwrap_or_else(|| {
            panic!(
                "runtime economy catalog missing required resource '{}'",
                HOUSEHOLD_SUPPLY_RESOURCE_ID
            )
        })
}

/// Catalog price of one unit of the resource households shop for. O(log resources).
pub fn household_supply_unit_price(catalog: &RuntimeEconomyCatalog) -> f32 {
    let resource_runtime_id = household_supply_resource_runtime_id(catalog);
    catalog
        .unit_price_for_resource(resource_runtime_id)
        .unwrap_or_else(|| {
            panic!(
                "runtime economy catalog missing unit price for '{}'",
                HOUSEHOLD_SUPPLY_RESOURCE_ID
            )
        })
}

/// What one household's recurring income must cover, as admission prices it: a resident's
/// store-sold basket of every home (`home_level_min` 1) with VAT and imported utilities, and one home's electricity allowance
/// (`docs/demand.md#household-admission`). Job choice holds a wage to the same figures
/// (`ECON-23`).
#[derive(Clone, Copy, Debug, Default)]
pub struct HouseholdEssentials {
    /// Daily cost of each member.
    pub per_member: f32,
    /// Daily electricity allowance of the home itself.
    pub per_home: f32,
}

impl HouseholdEssentials {
    /// The figures at `vat`. Admission must stay affordable with imported utilities, before
    /// local coverage exists. O(profile ports²), allocation-free.
    pub fn new(
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
        vat: f32,
    ) -> Self {
        let sold_in_stores = |resource| {
            catalog.all_profiles().iter().any(|profile| {
                matches!(
                    profile.kind,
                    EconomyProfileRuntimeKind::Store | EconomyProfileRuntimeKind::ServiceStore
                ) && profile
                    .outputs
                    .iter()
                    .any(|port| port.resource_runtime_id == resource)
            })
        };
        let mut supplies = 0.0_f32;
        for profile in catalog.all_profiles() {
            if profile.kind != EconomyProfileRuntimeKind::DemandSink || profile.home_level_min > 1
            {
                continue;
            }
            for input in &profile.inputs {
                if !sold_in_stores(input.resource_runtime_id) {
                    continue;
                }
                let price = catalog
                    .unit_price_for_resource(input.resource_runtime_id)
                    .unwrap_or_else(|| {
                        let resource = catalog
                            .resource_id_for_runtime_id(input.resource_runtime_id)
                            .unwrap_or("<unknown>");
                        panic!(
                            "resource '{resource}' used by household demand sink has no catalog price"
                        )
                    });
                supplies += profile.consumption_rate_per_resident.max(0.0) * price.max(0.0);
            }
        }
        let per_home = household_daily_utility_allowance(catalog, tuning, 0.0)
            * tuning.owa_import_price_multiplier;
        Self {
            per_member: supplies * (1.0 + vat)
                + household_daily_utility_allowance(catalog, tuning, 1.0)
                    * tuning.owa_import_price_multiplier
                - per_home,
            per_home,
        }
    }
}

/// A resident's daily cost of what every home buys (`home_level_min` 1) but the excluded
/// resource. It has no level: reserve days must not differ between staying and moving.
pub fn demand_sink_cash_cost_per_resident_excluding_resource(
    catalog: &RuntimeEconomyCatalog,
    excluded_resource_runtime_id: ResourceRuntimeId,
) -> f32 {
    catalog
        .all_profiles()
        .iter()
        .filter(|profile| {
            profile.kind == EconomyProfileRuntimeKind::DemandSink && profile.home_level_min == 1
        })
        .flat_map(|profile| {
            profile.inputs.iter().filter_map(move |input| {
                if input.resource_runtime_id == excluded_resource_runtime_id {
                    return None;
                }
                let resource_price = catalog
                    .unit_price_for_resource(input.resource_runtime_id)
                    .unwrap_or_else(|| {
                        let resource_id = catalog
                            .resource_id_for_runtime_id(input.resource_runtime_id)
                            .unwrap_or("<unknown>");
                        panic!(
                            "resource '{resource_id}' used by profile '{}' has no catalog price",
                            profile.id
                        )
                    });
                Some(profile.consumption_rate_per_resident.max(0.0) * resource_price.max(0.0))
            })
        })
        .sum()
}

/// Units in the building's store of everything its profile produces.
pub fn building_total_output_inventory(
    catalog: &RuntimeEconomyCatalog,
    building: &Building,
) -> f32 {
    let Some(profile) = economy_profile_for_building(catalog, building) else {
        return 0.0;
    };
    profile
        .outputs
        .iter()
        .map(|port| building.inventory_units(port.resource_runtime_id))
        .sum()
}

/// Whether `building` is a store whose crew, stock and output follow its sales: a goods store on
/// commercial land.
pub fn is_sales_scaled_commercial_store(building: &Building, profile: &EconomyProfileRuntime) -> bool {
    matches!(building.zone_type, ZoneType::Commercial)
        && matches!(profile.kind, EconomyProfileRuntimeKind::Store)
}

fn is_service_scaled_commercial_store(
    building: &Building,
    profile: &EconomyProfileRuntime,
) -> bool {
    profile.sells_as_shop(building.zone_type)
        && matches!(profile.kind, EconomyProfileRuntimeKind::ServiceStore)
}

/// Fills `rates` with each service resource's daily purchases per resident, summed over the
/// demand-sink profiles in first-seen order: the household side of service-store sales.
/// O(profiles²) over the small catalog; reuses `rates`.
pub fn service_store_demand_rates_by_resource(
    catalog: &RuntimeEconomyCatalog,
    rates: &mut Vec<(ResourceRuntimeId, f32)>,
) {
    rates.clear();
    let profiles = catalog.all_profiles();
    for profile in profiles {
        if profile.kind != EconomyProfileRuntimeKind::DemandSink {
            continue;
        }
        for input in &profile.inputs {
            let sold_by_service_stores = profiles.iter().any(|store| {
                store.kind == EconomyProfileRuntimeKind::ServiceStore
                    && store
                        .outputs
                        .iter()
                        .any(|output| output.resource_runtime_id == input.resource_runtime_id)
            });
            if sold_by_service_stores {
                add_resource_amount(
                    rates,
                    input.resource_runtime_id,
                    profile.consumption_rate_per_resident.max(0.0),
                );
            }
        }
    }
}

/// Returns whole physical worker slots before market or payroll limits, including field area.
pub fn physical_worker_capacity_for_profile(
    building: &Building,
    profile: &EconomyProfileRuntime,
) -> u32 {
    if profile_kind_uses_explicit_work_area(profile.kind) {
        scaled_work_area_worker_capacity(
            profile.workers_per_hectare,
            building.work_area_scale,
            minimum_work_area_workers(profile.kind),
            profile.area_worker_capacity_max,
        )
    } else {
        profile.worker_capacity
    }
}

/// A workplace's activity cap from its funded census `activity` (`DEM-02`): goods and service
/// stores, and explicit work areas; zero for any other building and for one that cannot
/// operate. The census already sizes each to the reachable customers, buyers or exports it
/// reserved and can finance; a citywide demand ratio would also cap the businesses those
/// customers chose. Each building sets its own at its hourly phase (`SIM-02-I`). O(1).
pub fn commercial_activity_floor(
    catalog: &RuntimeEconomyCatalog,
    building: &Building,
    activity: f32,
) -> f32 {
    if building.broken
        || building.economy_broken
        || building.is_deserted
        || building.is_under_construction()
    {
        return 0.0;
    }
    let Some(profile) = economy_profile_for_building(catalog, building) else {
        return 0.0;
    };
    if is_sales_scaled_commercial_store(building, profile)
        || is_service_scaled_commercial_store(building, profile)
        || profile_kind_uses_explicit_work_area(profile.kind)
    {
        activity.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Sets every building's activity cap from `store_activity` (indexed by building) at once, as
/// their hourly phases would.
#[cfg(any(test, feature = "test-support"))]
pub fn refresh_commercial_activity_floor(
    catalog: &RuntimeEconomyCatalog,
    allocator: &mut BuildingAllocator,
    store_activity: &[f32],
) {
    for (index, building) in allocator.buildings.iter_mut().enumerate() {
        let activity = store_activity.get(index).copied().unwrap_or(0.0);
        building.commercial_activity_floor_scale =
            commercial_activity_floor(catalog, building, activity);
    }
}

fn commercial_activity_scale_with_floor(
    _catalog: &RuntimeEconomyCatalog,
    building: &Building,
    profile: &EconomyProfileRuntime,
    floor_scale: f32,
) -> f32 {
    if !is_sales_scaled_commercial_store(building, profile) {
        return 1.0;
    }
    // A bulk household purchase transfers existing stock; its one-day receipt
    // must not open recurring jobs above the store's funded recurring activity.
    floor_scale.clamp(0.0, 1.0)
}

/// Jobs `building` offers under `profile` at its present activity
/// (`commercial_activity_floor_scale`).
pub fn active_worker_capacity_for_profile(
    catalog: &RuntimeEconomyCatalog,
    building: &Building,
    profile: &EconomyProfileRuntime,
) -> u32 {
    active_worker_capacity_for_profile_with_floor_scale(
        catalog,
        building,
        profile,
        building.commercial_activity_floor_scale,
    )
}

/// Workers the building has room for at its present activity, which counts as at least
/// `floor_scale`; 0 where nobody works.
pub fn active_worker_capacity_for_profile_with_floor_scale(
    catalog: &RuntimeEconomyCatalog,
    building: &Building,
    profile: &EconomyProfileRuntime,
    floor_scale: f32,
) -> u32 {
    let worker_capacity = profile.worker_capacity;
    if worker_capacity == 0 {
        return 0;
    }
    if profile_kind_uses_explicit_work_area(profile.kind) {
        let physical_capacity = physical_worker_capacity_for_profile(building, profile);
        let activity_scale = floor_scale.clamp(0.0, 1.0);
        if physical_capacity == 0 || activity_scale <= MIN_POSITIVE_VALUE {
            return 0;
        }
        return ((physical_capacity as f32) * activity_scale)
            .ceil()
            .clamp(1.0, physical_capacity as f32) as u32;
    }
    if is_service_scaled_commercial_store(building, profile) {
        let activity_scale = floor_scale.clamp(0.0, 1.0);
        if activity_scale <= MIN_POSITIVE_VALUE {
            return 0;
        }
        return ((worker_capacity as f32) * activity_scale)
            .ceil()
            .clamp(1.0, worker_capacity as f32) as u32;
    }
    if !is_sales_scaled_commercial_store(building, profile) {
        return worker_capacity;
    }
    sales_store_crew(
        worker_capacity,
        commercial_activity_scale_with_floor(catalog, building, profile, floor_scale),
    )
    .clamp(1, worker_capacity)
}

/// Whole workers a sales-scaled store staffs at census `activity` of its `capacity` jobs
/// (`ECON-24`): the smallest crew whose staffed output exceeds its sales, capped by `capacity`;
/// none without sales. Staffed to its sales alone, a store holds its shelf where it is, so one
/// whose whole workers land exactly on its sales never recovers from a dip. Its refill crew,
/// the one worker above them, refills the shelf at the full staffed rate, and once the shelf
/// holds its target the store produces at its sales. The same as rounding the sales up to whole
/// workers unless they land exactly on a whole crew, so it is a funded job like any other: the
/// census funds it while it pays, and planning reads it with the rest. O(1).
pub fn sales_store_crew(capacity: u32, activity: f32) -> u32 {
    if activity <= 0.0 {
        return 0;
    }
    ((capacity as f32 * activity).floor() as u32 + 1).min(capacity)
}

/// Whole workers an operation of `physical` jobs staffs at census `activity`: a sales-scaled
/// store's crew ([`sales_store_crew`]), any other operation's activity rounded up. O(1).
pub fn operation_crew(
    building: &Building,
    profile: &EconomyProfileRuntime,
    physical: u32,
    activity: f32,
) -> u32 {
    if is_sales_scaled_commercial_store(building, profile) {
        sales_store_crew(physical, activity)
    } else {
        (physical as f32 * activity).ceil() as u32
    }
}

/// Returns one output port's daily rate after explicit work-area scaling.
pub fn scaled_output_units_per_day_for_building(
    building: &Building,
    profile: &EconomyProfileRuntime,
    output_port: &RuntimeResourcePort,
) -> f32 {
    output_port.units_per_day.max(0.0) * output_area_scale_for_building(building, profile)
}

/// Returns one output port's storage capacity after explicit work-area scaling.
pub fn scaled_output_buffer_capacity_units_for_building(
    building: &Building,
    profile: &EconomyProfileRuntime,
    output_port: &RuntimeResourcePort,
) -> f32 {
    let capacity = profile.output_buffer_capacity_units_for(output_port);
    if capacity.is_finite() {
        capacity * output_area_scale_for_building(building, profile)
    } else {
        capacity
    }
}

/// Physical recipe scale, independent of current staffing, stock and customer activity.
pub fn output_area_scale_for_building(
    building: &Building,
    profile: &EconomyProfileRuntime,
) -> f32 {
    if profile_kind_uses_explicit_work_area(profile.kind) {
        sanitize_work_area_scale(building.work_area_scale)
    } else {
        1.0
    }
}

fn scaled_service_worker_capacity(capacity: u32, funding_factor: f32) -> u32 {
    if capacity == 0 {
        return 0;
    }
    let funding_factor = funding_factor.clamp(0.0, 1.0);
    if funding_factor <= f32::EPSILON {
        0
    } else {
        ((capacity as f32) * funding_factor).ceil() as u32
    }
}

/// What limits the positions of one building beside its physical crew.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ServiceFunding {
    /// Every physical position: any building the city does not scale.
    #[default]
    Full,
    /// A power producer's funded share of its positions.
    Share(f32),
    /// Positions a water or sewage plant opens for the residents it serves (`ECON-44`), a school
    /// for its pupils (`ECON-78`) or a hospital for its patients (`CIV-04`).
    Positions(u32),
}

/// Positions the people `building` looks after now fund: a school's pupils or a hospital's
/// patients. `None` for any other profile. O(1).
pub fn positions_for_people_served(
    building: &Building,
    profile: &EconomyProfileRuntime,
) -> Option<u32> {
    let pupils = (profile.school.as_ref()).map(|school| school.positions(building.enrolled));
    pupils.or_else(|| Some(profile.hospital.as_ref()?.positions(building.patients)))
}

/// A service's funding ratio: its own override when set (`>= 0`), else the city's.
pub fn effective_service_funding(building_override: f32, city_funding: f32) -> f32 {
    if building_override >= 0.0 {
        building_override.clamp(0.0, 1.0)
    } else {
        city_funding
    }
}

/// Positions a plant staffed by load (`EconomyProfileRuntime::full_crew_residents`) opens for its
/// part of `residents` shared by `plants` plants: its crew in proportion to the residents a full
/// crew serves, rounded up, at least one shift's crew. O(1).
pub fn load_staffed_positions(
    profile: &EconomyProfileRuntime,
    full_crew_residents: u32,
    residents: u64,
    plants: u64,
) -> u32 {
    let crew = u64::from(profile.worker_capacity);
    (crew * residents)
        .div_ceil(u64::from(full_crew_residents) * plants)
        .clamp(u64::from(profile.shift_crew()), crew) as u32
}

/// Positions of `capacity` that `funding` pays for. O(1).
pub fn service_funded_worker_capacity(capacity: u32, funding: ServiceFunding) -> u32 {
    match funding {
        ServiceFunding::Full => capacity,
        ServiceFunding::Share(share) => scaled_service_worker_capacity(capacity, share),
        ServiceFunding::Positions(positions) => positions.min(capacity),
    }
}

/// Cheap live production factors for one building/profile pair.
#[derive(Clone, Copy, Debug, Default)]
pub struct BuildingOperationFactors {
    /// Demand-responsive worker slots the building is currently willing to staff.
    pub active_worker_capacity: u32,
    /// Workers that can contribute this hour, the ill left out, after active-capacity throttling.
    pub effective_workers: u32,
    /// Input-stock contribution to the current hourly throughput.
    pub input_factor: f32,
    /// Output-buffer contribution to the current hourly throughput.
    pub output_headroom_factor: f32,
    /// Current staffed/input-backed production ratio before output-buffer throttling.
    pub output_capacity_factor: f32,
    /// Final current-hour throughput ratio against authored full capacity.
    pub throughput_factor: f32,
}

/// Returns the same production factors used by the hourly building economy tick.
pub fn building_operation_factors(
    catalog: &RuntimeEconomyCatalog,
    building: &Building,
    profile: &EconomyProfileRuntime,
) -> BuildingOperationFactors {
    building_operation_factors_with_floor_scale(
        catalog,
        building,
        profile,
        building.commercial_activity_floor_scale,
    )
}

// A store's funded crew, whole workers above its funded sales (`sales_store_crew`), refills its
// shelf above those sales until it holds `stock_target_days` of them; bulk pantry purchases
// otherwise find it sold out. It opens no job and stays within the authored output buffer.
// O(output ports).
fn shelf_below_target(
    building: &Building,
    profile: &EconomyProfileRuntime,
    floor_scale: f32,
    production_rate_scale: f32,
) -> bool {
    let days = profile.stock_target_days.max(0.0) * floor_scale.clamp(0.0, 1.0);
    profile.outputs.iter().any(|port| {
        building.inventory_units(port.resource_runtime_id)
            < profile.net_output_units_per_day(port) * production_rate_scale * days
    })
}

/// Returns production factors using an explicit demand-responsive activity floor.
pub fn building_operation_factors_with_floor_scale(
    catalog: &RuntimeEconomyCatalog,
    building: &Building,
    profile: &EconomyProfileRuntime,
    floor_scale: f32,
) -> BuildingOperationFactors {
    let active_worker_capacity = active_worker_capacity_for_profile_with_floor_scale(
        catalog,
        building,
        profile,
        floor_scale,
    );
    let effective_workers = building.workers_present().min(active_worker_capacity);
    let staffing_worker_capacity = physical_worker_capacity_for_profile(building, profile).max(1);
    let mut staffing_factor =
        (effective_workers as f32 / staffing_worker_capacity as f32).clamp(0.0, 1.0);
    let production_rate_scale = output_area_scale_for_building(building, profile);
    if is_sales_scaled_commercial_store(building, profile)
        && !shelf_below_target(building, profile, floor_scale, production_rate_scale)
    {
        staffing_factor = staffing_factor.min(floor_scale.clamp(0.0, 1.0));
    }
    let input_factor =
        hourly_input_availability_factor(profile, building, staffing_factor, production_rate_scale);
    let output_capacity_factor = staffing_factor * input_factor;
    let output_headroom_factor = hourly_output_headroom_factor(
        profile,
        building,
        output_capacity_factor,
        production_rate_scale,
    );
    let throughput_factor = output_capacity_factor * output_headroom_factor;
    BuildingOperationFactors {
        active_worker_capacity,
        effective_workers,
        input_factor,
        output_headroom_factor,
        output_capacity_factor,
        throughput_factor,
    }
}

/// Recurring purchases for an accepted operation, capped by current staff and explicit area.
/// The caller supplies a financially validated activity; staff or stock alone cannot create it.
pub fn funded_input_demand_scale(
    building: &Building,
    profile: &EconomyProfileRuntime,
    funded_activity: f32,
) -> f32 {
    let capacity = physical_worker_capacity_for_profile(building, profile).max(1);
    funded_activity
        .min(building.worker_count as f32 / capacity as f32)
        .clamp(0.0, 1.0)
        * output_area_scale_for_building(building, profile)
}

/// Consumes recipe inputs exactly once for the realized hourly production scale.
/// Work-area callers include hectares and any final reserve/output truncation in the scale.
pub fn consume_hourly_production_inputs(
    building: &mut Building,
    profile: &EconomyProfileRuntime,
    realized_scale: f32,
) {
    for port in &profile.inputs {
        let units = port.units_per_day / OPERATIONAL_HOURS_PER_DAY * realized_scale;
        if units > 0.0 {
            building.remove_inventory_units(port.resource_runtime_id, units);
        }
    }
}

/// Returns a fill ratio across distinct resource buffers, counting shared input/output stock once.
/// A service store's output is capacity, never stock: only its goods count.
pub fn building_inventory_fill_ratio(
    catalog: &RuntimeEconomyCatalog,
    building: &Building,
    profile: &EconomyProfileRuntime,
) -> Option<f32> {
    let mut inventory_units = 0.0f32;
    let mut capacity_units = 0.0f32;

    for input_port in &profile.inputs {
        let (mut target_units, _, _) =
            scaled_input_inventory_targets_for_building(catalog, building, profile, input_port);
        if let Some(output) = profile.output_port(input_port.resource_runtime_id) {
            let output_capacity =
                scaled_output_buffer_capacity_units_for_building(building, profile, output);
            if output_capacity.is_finite() {
                target_units = target_units.max(output_capacity);
            }
        }
        if target_units <= MIN_POSITIVE_VALUE {
            continue;
        }
        inventory_units += building
            .inventory_units(input_port.resource_runtime_id)
            .min(target_units);
        capacity_units += target_units;
    }

    for output_port in &profile.outputs {
        if profile.kind == EconomyProfileRuntimeKind::ServiceStore
            || profile
                .input_port(output_port.resource_runtime_id)
                .is_some()
        {
            continue;
        }
        let capacity =
            scaled_output_buffer_capacity_units_for_building(building, profile, output_port);
        if !capacity.is_finite() || capacity <= MIN_POSITIVE_VALUE {
            continue;
        }
        inventory_units += building
            .inventory_units(output_port.resource_runtime_id)
            .min(capacity);
        capacity_units += capacity;
    }

    if capacity_units <= MIN_POSITIVE_VALUE {
        None
    } else {
        Some((inventory_units / capacity_units).clamp(0.0, 1.0))
    }
}

/// Share of one hour at `base_throughput_factor` that the scarcest input's stock covers, at most
/// 1; 1 for a recipe without inputs. O(input ports).
pub fn hourly_input_availability_factor(
    profile: &EconomyProfileRuntime,
    building: &Building,
    base_throughput_factor: f32,
    production_rate_scale: f32,
) -> f32 {
    if base_throughput_factor <= 0.0 || profile.inputs.is_empty() {
        return 1.0;
    }
    let production_rate_scale = production_rate_scale.max(0.0);
    profile
        .inputs
        .iter()
        .map(|port| {
            let hourly_required = port.units_per_day.max(0.0) * production_rate_scale
                / OPERATIONAL_HOURS_PER_DAY
                * base_throughput_factor;
            if hourly_required <= 0.0 {
                1.0
            } else {
                (building.inventory_units(port.resource_runtime_id) / hourly_required)
                    .clamp(0.0, 1.0)
            }
        })
        .fold(1.0, f32::min)
}

fn hourly_output_headroom_factor(
    profile: &EconomyProfileRuntime,
    building: &Building,
    base_throughput_factor: f32,
    production_rate_scale: f32,
) -> f32 {
    if base_throughput_factor <= 0.0 || profile.outputs.is_empty() {
        return 1.0;
    }
    let production_rate_scale = production_rate_scale.max(0.0);
    profile
        .outputs
        .iter()
        .map(|port| {
            // Inputs are consumed before output enters this same inventory slot.
            let hourly_output = profile.net_output_units_per_day(port) * production_rate_scale
                / OPERATIONAL_HOURS_PER_DAY
                * base_throughput_factor;
            if hourly_output <= 0.0 {
                return 1.0;
            }
            let output_capacity_units =
                scaled_output_buffer_capacity_units_for_building(building, profile, port);
            if !output_capacity_units.is_finite() || output_capacity_units <= 0.0 {
                return 1.0;
            }
            let remaining_headroom = (output_capacity_units
                - building.inventory_units(port.resource_runtime_id))
            .max(0.0);
            (remaining_headroom / hourly_output).clamp(0.0, 1.0)
        })
        .fold(1.0, f32::min)
}

/// The stock levels `building` orders `input_port`'s good by
/// (`EconomyProfileRuntime::input_inventory_targets`), at its area, a power plant's staffing and a
/// store's activity.
pub fn scaled_input_inventory_targets_for_building(
    catalog: &RuntimeEconomyCatalog,
    building: &Building,
    profile: &EconomyProfileRuntime,
    input_port: &RuntimeResourcePort,
) -> (f32, f32, f32) {
    let mut scale = output_area_scale_for_building(building, profile);
    if profile.utility_service.as_deref() == Some("power") {
        // Reserve fuel for staffed capacity, not the entire plant. Dispatch can use less,
        // while the existing shipment-batch floor still keeps deliveries consolidated.
        let capacity = physical_worker_capacity_for_profile(building, profile).max(1);
        scale *= (building.worker_count as f32 / capacity as f32).min(1.0);
    }
    if is_sales_scaled_commercial_store(building, profile) {
        scale *= commercial_activity_scale_with_floor(
            catalog,
            building,
            profile,
            building.commercial_activity_floor_scale,
        );
    }
    profile.input_inventory_targets(input_port, scale)
}

/// Output stock available after retaining a producer's own same-resource input reserve.
/// Local orders, scheduled exports and distress sales must use the same protection.
pub fn saleable_output_stock(
    catalog: &RuntimeEconomyCatalog,
    building: &Building,
    profile: &EconomyProfileRuntime,
    resource: ResourceRuntimeId,
) -> f32 {
    let own_reserve = profile.input_port(resource).map_or(0.0, |input| {
        scaled_input_inventory_targets_for_building(catalog, building, profile, input).0
    });
    (building.inventory_units(resource) - own_reserve).max(0.0)
}

/// Conservative full-home utility allowance for admission, reserves and job seeking.
/// Forecasts reserve the entire base because future occupants of an offered flat are not known.
pub fn household_daily_utility_allowance(
    catalog: &RuntimeEconomyCatalog,
    tuning: &RuntimeEconomyTuning,
    members: f32,
) -> f32 {
    let home = household_demand_profile(catalog);
    members * tuning.households.water_sewage_cost_per_member_per_day
        + (home.electricity.idle_kwh_per_day + members * home.electricity.per_resident_kwh_per_day)
            * local_utility_service_costs(catalog)[0]
}

/// Returns the deterministic starter immigrant household size that fits one residential flat.
///
/// Residential capacity is a household slot count, not a requirement that a new household fills
/// the whole authored home. Starter admissions use a simple area model: each flat reserves a base
/// living area, a two-person household may fit as one adult plus one child-weighted member, and
/// larger households reserve two adult-equivalent members plus child-weighted extra members.
pub fn candidate_immigrant_household_size_from_flat_size(flat_size_m2: f32) -> Option<u16> {
    if flat_size_m2 <= 1.0 {
        return None;
    }
    let mut candidate_size = 1u16;
    for household_size in 2..=MAX_STARTER_IMMIGRANT_HOUSEHOLD_SIZE {
        if starter_household_required_area_m2(household_size) > flat_size_m2 {
            break;
        }
        candidate_size = household_size;
    }
    Some(candidate_size)
}

/// Returns the deterministic starter immigrant household size for one claimable residential slot.
///
/// Flat size is treated as a maximum fit. The requested household comes from a small deterministic
/// starter mix so residential admission can create singles and couples instead of always filling a
/// home to its largest possible family size.
pub fn candidate_immigrant_household_size_for_vacancy(
    flat_size_m2: f32,
    home_building_id: usize,
    occupied_household_slots: u32,
) -> Option<u16> {
    let max_size = candidate_immigrant_household_size_from_flat_size(flat_size_m2)?;
    let seed = 0xD1B5_4A32_D192_ED03_u64
        .wrapping_add((home_building_id as u64).wrapping_mul(0xA24B_AED4_963E_E407))
        .wrapping_add(u64::from(occupied_household_slots).wrapping_mul(0x1656_67B1_9E37_79F9));
    let requested_size = STARTER_IMMIGRANT_HOUSEHOLD_SIZE_BUCKETS
        [stable_index(seed, STARTER_IMMIGRANT_HOUSEHOLD_SIZE_BUCKETS.len())];

    Some(requested_size.min(max_size).max(1))
}

/// Offers examined for a batch of `arrivals`: four per arrival, at least sixteen for a small
/// town. Admission's bound; the housing need's walk takes it for the arrivals its open jobs' levels
/// ask for.
pub fn applicant_offer_limit(arrivals: usize) -> usize {
    arrivals.saturating_mul(4).max(16)
}

/// The deterministic outside household offered one residential place: size, ages and its
/// adults' schooling, drawn in `arrivals`' shares (`ECON-35`).
///
/// `home_seed` is the home's applicant seed ([`Building::applicant_seed`]; a proposed or queued
/// home's parcel id, the seed it is placed with, `DEM-03`) and
/// `household_seed` the applicant's position. The workforce calendar credits each free place
/// with the applicant at the place's ordinal in its home, and admission offers a vacancy that
/// applicant first (`ECON-28`); a refused one is followed by the applicant at the hour's
/// position in the applicant stream, which housing need samples. `None` where the flat fits no
/// household. O(1).
pub fn applicant_offer(
    flat_size_m2: f32,
    home_seed: usize,
    household_seed: usize,
    arrivals: SchoolingShares,
) -> Option<(u16, HouseholdAgeComposition)> {
    let size = candidate_immigrant_household_size_for_vacancy(
        flat_size_m2,
        home_seed,
        household_seed as u32,
    )?;
    let mut composition = household_age_composition(home_seed, household_seed, size);
    composition.schooling = AdultSchooling::new(
        (0..composition.adult_count)
            .map(|adult| arrival_schooling(home_seed, household_seed, adult, arrivals)),
    );
    Some((size, composition))
}

/// The applicants offered a range of one home's places ([`applicant_places`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ApplicantPlaces {
    /// Places by the adults of the applicant offered each, `0..=MAX_ADULTS_PER_HOUSEHOLD`.
    pub by_adults: [u32; MAX_ADULTS_PER_HOUSEHOLD as usize + 1],
    /// The applicants' adults by schooling.
    pub workers: TierCounts,
    /// Their members, children and elders among them.
    pub members: u32,
}

/// The applicants offered places `slots` of one home. A flat that fits no household counts
/// nowhere. O(places).
pub fn applicant_places(
    flat_size_m2: f32,
    home_seed: usize,
    slots: std::ops::Range<u32>,
    arrivals: SchoolingShares,
) -> ApplicantPlaces {
    let mut places = ApplicantPlaces::default();
    for slot in slots {
        if let Some((size, composition)) =
            applicant_offer(flat_size_m2, home_seed, slot as usize, arrivals)
        {
            places.by_adults[usize::from(composition.adult_count)] += 1;
            for (workers, adults) in places.workers.iter_mut().zip(composition.adults_by_tier()) {
                *workers += adults;
            }
            places.members += u32::from(size);
        }
    }
    places
}

/// Adults the applicants for places `slots` of one home would bring. O(places).
#[cfg(any(test, feature = "test-support"))]
pub fn applicant_workers(
    flat_size_m2: f32,
    home_seed: usize,
    slots: std::ops::Range<u32>,
) -> u32 {
    applicant_places(flat_size_m2, home_seed, slots, SchoolingShares::default())
        .workers
        .iter()
        .sum()
}

fn starter_household_required_area_m2(household_size: u16) -> f32 {
    let size = household_size.max(1);
    let adult_equivalent_members = if size <= 2 {
        1.0
    } else {
        MAX_ADULTS_PER_HOUSEHOLD as f32
    };
    let child_equivalent_members = size as f32 - adult_equivalent_members;
    HOUSEHOLD_BASE_AREA_M2
        + adult_equivalent_members * HOUSEHOLD_ADULT_AREA_M2
        + child_equivalent_members * HOUSEHOLD_CHILD_AREA_M2
}

pub(crate) use crate::simulation::core::stable_hash64;

#[inline(always)]
fn stable_index(seed: u64, len: usize) -> usize {
    if len <= 1 {
        return 0;
    }
    (stable_hash64(seed) as usize) % len
}

/// The value for `level` in a table by building level from 1; the last one above it, 0 from an
/// empty table.
pub fn level_tuning_value(values: &[f32], level: u8) -> f32 {
    let index = level.saturating_sub(1) as usize;
    values
        .get(index)
        .copied()
        .or_else(|| values.last().copied())
        .unwrap_or(0.0)
}

/// Authored daily unit prices in the shared power, water, sewage order.
pub fn local_utility_service_costs(catalog: &RuntimeEconomyCatalog) -> [f32; 3] {
    let mut costs = [0.0f32; 3];
    for profile in catalog.all_profiles() {
        if let Some(service_idx) = utility_service_index(profile.utility_service.as_deref())
            && costs[service_idx] == 0.0
        {
            costs[service_idx] = profile.unit_price_currency.max(0.0);
        }
    }
    costs
}

/// Maps an authored utility name into the shared power, water, sewage order.
pub fn utility_service_index(service: Option<&str>) -> Option<usize> {
    let service = service?;
    UTILITY_SERVICES
        .iter()
        .position(|candidate| *candidate == service)
}

/// Share of `building`'s jobs that are filled, 0 to 1; 0 without a profile or jobs.
pub fn building_staffing_ratio(catalog: &RuntimeEconomyCatalog, building: &Building) -> f32 {
    let Some(profile) = economy_profile_for_building(catalog, building) else {
        return 0.0;
    };
    let worker_capacity = if profile_kind_uses_explicit_work_area(profile.kind) {
        active_worker_capacity_for_profile(catalog, building, profile)
    } else {
        profile.worker_capacity
    };
    if worker_capacity == 0 {
        0.0
    } else {
        (building.worker_count as f32 / worker_capacity as f32).clamp(0.0, 1.0)
    }
}

/// Share of a day that the scarcest input in stock covers, 0 to 1; 1 for a recipe without inputs,
/// 0 without a profile. O(input ports).
pub fn industrial_input_coverage_factor(
    catalog: &RuntimeEconomyCatalog,
    building: &Building,
) -> f32 {
    let Some(profile) = economy_profile_for_building(catalog, building) else {
        return 0.0;
    };
    if profile.inputs.is_empty() {
        1.0
    } else {
        profile
            .inputs
            .iter()
            .map(|port| {
                if port.units_per_day <= 0.0 {
                    1.0
                } else {
                    (building.inventory_units(port.resource_runtime_id) / port.units_per_day)
                        .clamp(0.0, 1.0)
                }
            })
            .fold(1.0, f32::min)
    }
}

/// Free share of the fullest output buffer, 0 to 1; 1 for a recipe without outputs, 0 without a
/// profile. O(output ports).
pub fn industrial_output_headroom_factor(
    catalog: &RuntimeEconomyCatalog,
    building: &Building,
) -> f32 {
    let Some(profile) = economy_profile_for_building(catalog, building) else {
        return 0.0;
    };
    if profile.outputs.is_empty() {
        1.0
    } else {
        profile
            .outputs
            .iter()
            .map(|port| {
                let output_capacity_units =
                    scaled_output_buffer_capacity_units_for_building(building, profile, port);
                if !output_capacity_units.is_finite() || output_capacity_units <= 0.0 {
                    1.0
                } else {
                    let remaining_headroom = (output_capacity_units
                        - building.inventory_units(port.resource_runtime_id))
                    .max(0.0);
                    (remaining_headroom / output_capacity_units).clamp(0.0, 1.0)
                }
            })
            .fold(1.0, f32::min)
    }
}

