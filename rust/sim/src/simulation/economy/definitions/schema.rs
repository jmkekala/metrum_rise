// SPDX-License-Identifier: GPL-3.0-or-later

//! Authored TOML schema for economy resources, profiles, and runtime tuning.

use super::runtime::{ElectricityDemand, MinuteWindow, QuantityUnit, RuntimeEconomyTuning, SchoolingShares};
use super::serde_helpers::{deserialize_u16_from_number, deserialize_u32_from_number};
use crate::simulation::work_area::EXPLICIT_WORK_AREA_BASE_M2;
use serde::{Deserialize, Serialize};

pub(super) const PROFILE_KIND_PRODUCER: &str = "producer";
pub(super) const PROFILE_KIND_FIELD_PRODUCER: &str = "field_producer";
pub(super) const PROFILE_KIND_PROCESSOR: &str = "processor";
pub(super) const PROFILE_KIND_STORE: &str = "store";
pub(super) const PROFILE_KIND_SERVICE_STORE: &str = "service_store";
pub(super) const PROFILE_KIND_DEMAND_SINK: &str = "demand_sink";
pub(super) const PROFILE_KIND_EXTRACTOR: &str = "extractor";
pub(super) const PROFILE_KIND_UTILITY_PRODUCER: &str = "utility_producer";
pub(super) const PROFILE_KIND_UTILITY_PROCESSOR: &str = "utility_processor";
pub(super) const PROFILE_KIND_CEMETERY: &str = "cemetery";
pub(super) const PROFILE_KIND_SCHOOL: &str = "school";
pub(super) const PROFILE_KIND_HOSPITAL: &str = "hospital";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AuthoredProfileKind {
    Producer,
    FieldProducer,
    Processor,
    Store,
    ServiceStore,
    DemandSink,
    Extractor,
    UtilityProducer,
    UtilityProcessor,
    Cemetery,
    School,
    Hospital,
    Unsupported,
}

impl AuthoredProfileKind {
    pub(super) fn from_str(kind: &str) -> Self {
        match kind {
            PROFILE_KIND_PRODUCER => Self::Producer,
            PROFILE_KIND_FIELD_PRODUCER => Self::FieldProducer,
            PROFILE_KIND_PROCESSOR => Self::Processor,
            PROFILE_KIND_STORE => Self::Store,
            PROFILE_KIND_SERVICE_STORE => Self::ServiceStore,
            PROFILE_KIND_DEMAND_SINK => Self::DemandSink,
            PROFILE_KIND_EXTRACTOR => Self::Extractor,
            PROFILE_KIND_UTILITY_PRODUCER => Self::UtilityProducer,
            PROFILE_KIND_UTILITY_PROCESSOR => Self::UtilityProcessor,
            PROFILE_KIND_CEMETERY => Self::Cemetery,
            PROFILE_KIND_SCHOOL => Self::School,
            PROFILE_KIND_HOSPITAL => Self::Hospital,
            _ => Self::Unsupported,
        }
    }
}

/// Authored stable resource identity and optional import-only reference price.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct EconomyResource {
    /// Authored resource name referenced by recipe ports.
    pub(super) id: String,
    /// Explicit, contiguous one-based identity, independent of name or file ordering.
    #[serde(deserialize_with = "deserialize_u16_from_number")]
    pub(super) runtime_id: u16,
    /// Canonical measure used by every recipe, inventory and price for this resource.
    pub(super) quantity_unit: QuantityUnit,
    /// Minimum ordinary freight batch in kg, independent of vehicle payload; zero for services.
    #[serde(default)]
    pub(super) shipment_batch_kg: f32,
    /// The vehicle every load of this resource goes by, whatever its amount, which also sets the
    /// largest load; absent, the amount chooses a van or a truck.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) carrier: Option<ResourceCarrier>,
    /// Reference price for import-only goods that have no producing profile yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) import_unit_price_currency: Option<f32>,
    /// Whether power plants burn this resource; a power profile has exactly one such input.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) power_fuel: bool,
    /// Whether residents are seen visiting the stores that sell this service (`ECON-67`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) visits: bool,
    /// A visible visit needs the household car, independent of who pays for the service.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) visits_by_car: bool,
}

/// A vehicle a resource may name as its only carrier; any other word fails the load.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ResourceCarrier {
    /// The truck and trailer (`CarrierClass::Combination`, `TRAFFIC-50`).
    Combination,
    /// The same truck and trailer, drawn with closed bulk bodies (`ECON-51`).
    BulkCombination,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct EconomyProfile {
    pub(super) id: String,
    pub(super) display_name: String,
    #[serde(default)]
    pub(super) kind: String,
    #[serde(default)]
    pub(super) description: String,
    #[serde(default, deserialize_with = "deserialize_u32_from_number")]
    pub(super) worker_capacity: u32,
    /// Field/extraction area receiving the authored worker count; output stays per hectare.
    #[serde(default = "default_worker_capacity_area_m2")]
    pub(super) worker_capacity_area_m2: f32,
    /// Optional whole-site staffing ceiling for area-backed producers; land rates remain uncapped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) area_worker_capacity_max: Option<u32>,
    /// Minimum area accepted by field placement and edits; zero imposes no economic floor.
    #[serde(default)]
    pub(super) minimum_field_area_m2: f32,
    /// What already stands on the drawn area of a field producer and is its yield (`ECON-82`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) stand: Option<FieldStand>,
    /// Initial preparation cost for each added hectare of field or extraction area.
    #[serde(default)]
    pub(super) area_build_cost_per_hectare: f32,
    /// Additional electricity (kWh), water (m³), sewage (m³) per operational hectare/day.
    #[serde(default)]
    pub(super) area_utility_units_per_hectare: [f32; 3],
    /// Standby, operating and per-resident daily electricity coefficients.
    #[serde(default)]
    pub(super) electricity: ElectricityDemand,
    /// Power profile's maximum output at full staffing, compiled into daily kWh capacity.
    #[serde(default)]
    pub(super) power_capacity_kw: f32,
    #[serde(default)]
    pub(super) base_rate_units_per_day: f32,
    #[serde(default)]
    pub(super) wage_min_currency_per_day: f32,
    #[serde(default)]
    pub(super) wage_max_currency_per_day: f32,
    /// Percent of the jobs that ask for higher and for secondary schooling; the rest, all of
    /// them when absent, ask for none.
    #[serde(default)]
    pub(super) job_shares: SchoolingShares,
    #[serde(default)]
    pub(super) unit_price_currency: f32,
    #[serde(default)]
    pub(super) stock_target_days: f32,
    #[serde(default)]
    pub(super) reorder_threshold_days: f32,
    #[serde(default)]
    pub(super) critical_threshold_days: f32,
    #[serde(default)]
    pub(super) consumption_rate_per_resident: f32,
    /// Lowest home level whose residents buy this demand sink's service (1 to `HOME_LEVELS`).
    #[serde(default = "default_home_level_min")]
    pub(super) home_level_min: i64,
    #[serde(default)]
    pub(super) starting_inventory_days: f32,
    #[serde(default)]
    pub(super) utility_service: Option<String>,
    #[serde(default)]
    pub(super) utility_quantity_unit: Option<QuantityUnit>,
    /// Residents a full crew serves; a water or sewage plant then opens positions by its load.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) full_crew_residents: Option<u32>,
    /// A school's places for pupils (`ECON-78`); only for the kind `school`, which needs both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) places: Option<u32>,
    /// Schooling a school gives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) gives: Option<SchoolGives>,
    /// A hospital's beds (`CIV-04`); only for the kind `hospital`, which needs them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) beds: Option<u32>,
    /// Households a worker hands food aid to in an hour (`ECON-62`); only for the kind `cemetery`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) food_aid_serves_per_worker_hour: Option<u32>,
    /// Hours of the day in which it is handed out; stated with the number above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) food_aid_hours: Option<MinuteWindow>,
    /// Smoke at the workplace at full output (`CIV-02`), 0 to 100; no shop may state it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) smoke: Option<f32>,
    /// Metres at which that smoke has fallen to nothing; stated with the number above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) smoke_reach_m: Option<f32>,
    /// Colour of the smoke drawn over its chimneys (`CIV-07`), 0 white steam to 1 black; only
    /// with the two numbers above, and pale grey (0.12) when they stand alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) smoke_tone: Option<f32>,
    /// Noise at the workplace at full output (`CIV-02`), 0 to 100; no shop may state it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) noise: Option<f32>,
    /// Metres at which that noise has fallen to nothing; stated with the number above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) noise_reach_m: Option<f32>,
    #[serde(default)]
    pub(super) work_schedule_profile: Option<String>,
    #[serde(default)]
    pub(super) freight_timing_profile: Option<String>,
    #[serde(default)]
    pub(super) inputs: Vec<ResourcePort>,
    #[serde(default)]
    pub(super) outputs: Vec<ResourcePort>,
}

/// What a field producer harvests instead of what it grows; any other word fails the load.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum FieldStand {
    /// The world's standing forest (`ECON-82`).
    Forest,
}

/// The schooling a school may give; any other word fails the load.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SchoolGives {
    /// Secondary schooling, to children of 7 to 17.
    Secondary,
    /// Higher education.
    Higher,
}

impl EconomyProfile {
    pub(super) fn authored_kind(&self) -> AuthoredProfileKind {
        AuthoredProfileKind::from_str(self.kind.as_str())
    }

    /// Converts the staffing reference area to the hectare baseline used by production.
    pub(super) fn workers_per_hectare(&self) -> f32 {
        self.worker_capacity as f32 * (EXPLICIT_WORK_AREA_BASE_M2 / self.worker_capacity_area_m2)
    }
}

fn default_home_level_min() -> i64 {
    1
}

fn default_worker_capacity_area_m2() -> f32 {
    EXPLICIT_WORK_AREA_BASE_M2
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct ResourcePort {
    pub(super) resource: String,
    pub(super) units_per_day: f32,
}

#[derive(Serialize, Deserialize)]
pub(super) struct ProfilesFile {
    pub(super) resources: Vec<EconomyResource>,
    #[serde(default)]
    pub(super) profiles: Vec<EconomyProfile>,
    pub(super) runtime_tuning: RuntimeEconomyTuning,
}
