// SPDX-License-Identifier: GPL-3.0-or-later

//! Runtime economy tuning and compiled catalog contracts used by live simulation systems.

use super::serde_helpers::{
    deserialize_u16_from_number, deserialize_u16_vec_from_numbers, deserialize_u32_from_number,
};
use crate::simulation::zoning::ZoneType;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Authored economy-side runtime tuning used by the live simulation.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct RuntimeEconomyTuning {
    /// Shared operational clock state and authored schedule profiles.
    pub operational_clock: OperationalClockRuntimeTuning,
    /// Household relocation and eviction thresholds.
    pub households: HouseholdRuntimeTuning,
    /// The happiness score of a household and the points of its causes (`CIV-03`).
    pub happiness: HappinessRuntimeTuning,
    /// How often residents fall ill and for how long (`CIV-04`).
    pub illness: IllnessRuntimeTuning,
    /// Building viability thresholds used by demand-owned level changes.
    pub viability: BuildingViabilityRuntimeTuning,
    /// Freight batching, border terminal, and failure escalation limits.
    pub logistics: LogisticsRuntimeTuning,
    /// Private building construction durations for fresh demand-owned spawns.
    pub construction: ConstructionRuntimeTuning,
    /// City revenue policy applied to wages, consumption, freight purchases, and new buildings.
    pub fiscal: FiscalRuntimeTuning,
    /// Pay by job level and the arrivals' schooling.
    pub education: EducationRuntimeTuning,
    /// Multiplier applied to the local resource price when the OWA supplies an import.
    /// Values above 1.0 make OWA imports more expensive than local sourcing, giving local
    /// producers a cost advantage once they are operational. Must be >= 1.0; values below
    /// 1.0 are rejected at validation time.
    pub owa_import_price_multiplier: f32,
    /// Multiplier applied to the local resource price when an industrial building exports surplus
    /// output to the finite regional market. Must be in
    /// `[0.0, 1.0]`; values outside this range are rejected at validation time.
    pub owa_export_price_multiplier: f32,
    /// Multiplier applied when a distressed building fire-sells unreserved output inventory.
    /// Must be no higher than scheduled exports; shipped tuning keeps it lower so bankruptcy
    /// liquidation is a last resort, not a profitable operating model.
    pub owa_distress_liquidation_multiplier: f32,
    /// Starting city treasury balance at new-game creation.
    /// Migrated from the `STARTUP_TREASURY_BALANCE` Rust constant to make it tunable per-profile.
    pub startup_treasury_balance: f64,
    /// Currency paid per unemployed household member per day from the city treasury.
    /// Must cover at least one day's household supply cost to generate real purchase activity.
    pub unemployment_daily_benefit_per_member: f32,
    /// Days a household may receive unemployment benefit before becoming emigration-eligible.
    /// Prevents infinite treasury drain when no jobs exist in the city.
    #[serde(default, deserialize_with = "deserialize_u32_from_number")]
    pub unemployment_max_days: u32,
    /// Currency paid per elder resident per day from the city treasury.
    pub pension_daily_benefit_per_elder: f32,
    /// Currency paid per child resident per day from the city treasury.
    pub child_support_daily_benefit_per_child: f32,
    /// Days of food a family in need gets per visit from the city (`ECON-62`); 0 is no service.
    #[serde(deserialize_with = "deserialize_u32_from_number")]
    pub food_aid_days: u32,
}

/// Shared operational-clock tuning used by labor, replenishment, and freight.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct OperationalClockRuntimeTuning {
    /// Real seconds required to advance one authored operational day at `1.0x`.
    pub seconds_per_day: f64,
    /// Minutes between cached commute-estimate refreshes.
    #[serde(default, deserialize_with = "deserialize_u16_from_number")]
    pub travel_estimate_refresh_minutes: u16,
    /// Hours between household replenishment checks.
    #[serde(default, deserialize_with = "deserialize_u16_from_number")]
    pub household_replenishment_check_interval_hours: u16,
    /// Hours to wait before retrying a failed household replenishment.
    #[serde(default, deserialize_with = "deserialize_u16_from_number")]
    pub household_replenishment_retry_cooldown_hours: u16,
    /// Consecutive failed household replenishment attempts before terminal shortage.
    #[serde(default, deserialize_with = "deserialize_u16_from_number")]
    pub household_replenishment_terminal_failure_count: u16,
    /// Extra operational hours allowed beyond estimated physical travel for each shopping leg.
    #[serde(default, deserialize_with = "deserialize_u16_from_number")]
    pub household_shopping_leg_timeout_hours: u16,
    /// Hours to wait before retrying a failed freight request.
    #[serde(default, deserialize_with = "deserialize_u16_from_number")]
    pub shipment_retry_cooldown_hours: u16,
    /// Named work timing profiles keyed by authored id.
    pub work_profiles: Vec<WorkTimingProfile>,
    /// Named freight timing preference profiles keyed by authored id.
    pub freight_profiles: Vec<FreightTimingProfile>,
    /// Broad zone-type to work profile mapping for the live baseline runtime.
    pub work_profile_by_zone_type: BTreeMap<String, String>,
    /// Broad zone-type to freight profile mapping for the live baseline runtime.
    pub freight_profile_by_zone_type: BTreeMap<String, String>,
}

/// Runtime controls for batched freight.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct LogisticsRuntimeTuning {
    /// Maximum cargo mass of one truck, independent of batching.
    pub truck_payload_kg: f32,
    /// Maximum cargo mass of one truck and trailer (`carrier = "combination"` or
    /// `"bulk_combination"`).
    pub combination_payload_kg: f32,
    /// Heaviest shipment a delivery van carries, kg; a heavier one goes by truck.
    pub van_payload_kg: f32,
    /// Carrier contract fee per dispatched vehicle, independent of cargo mass.
    pub dispatch_fee_currency: f32,
    /// Carrier price per operational vehicle-hour, including the return journey.
    pub vehicle_hour_cost_currency: f32,
    /// Failed request attempts before a building/resource request becomes terminal.
    #[serde(default, deserialize_with = "deserialize_u16_from_number")]
    pub terminal_failure_attempts: u16,
}

/// Runtime controls for fresh private building construction.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct ConstructionRuntimeTuning {
    /// Fresh residential construction hours by target level, indexed from level 1.
    #[serde(deserialize_with = "deserialize_u16_vec_from_numbers")]
    pub residential_hours_by_level: Vec<u16>,
    /// Fresh commercial construction hours by target level, indexed from level 1.
    #[serde(deserialize_with = "deserialize_u16_vec_from_numbers")]
    pub commercial_hours_by_level: Vec<u16>,
    /// Fresh industrial construction hours by target level, indexed from level 1.
    #[serde(deserialize_with = "deserialize_u16_vec_from_numbers")]
    pub industrial_hours_by_level: Vec<u16>,
}

/// Runtime fiscal policy that controls city treasury revenue flows.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct FiscalRuntimeTuning {
    /// Fraction of gross daily wages withheld before household income is received.
    pub income_tax_rate: f32,
    /// Fraction added to household store purchases and remitted to the city at pickup.
    pub household_vat_rate: f32,
    /// Fraction of positive daily business operating-budget growth remitted to the city.
    pub business_profit_tax_rate: f32,
    /// Currency charged per occupied residential home per day.
    pub residential_property_tax_per_home_per_day: f32,
    /// Currency charged per active private commercial building per day.
    pub commercial_property_tax_per_building_per_day: f32,
    /// Currency charged per active private industrial building per day.
    pub industrial_property_tax_per_building_per_day: f32,
    /// Per-level multiplier applied to property tax above level 1.
    pub property_tax_level_multiplier: f32,
}

/// One authored minute range from operational midnight.
#[derive(Clone, Copy, Serialize, Deserialize, Debug)]
pub struct MinuteWindow {
    /// Inclusive start minute from midnight.
    #[serde(default, deserialize_with = "deserialize_u16_from_number")]
    pub start_minute: u16,
    /// Exclusive end minute from midnight.
    #[serde(default, deserialize_with = "deserialize_u16_from_number")]
    pub end_minute: u16,
}

/// Authored arrival and departure windows for one repeated traveler profile.
#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
#[derive(Default)]
pub struct WorkTimingProfile {
    /// Stable id used by the broad zone-type lookup table.
    pub id: String,
    /// Acceptable arrival windows for this schedule.
    pub arrival_windows: Vec<MinuteWindow>,
    /// Acceptable return-home departure windows for this schedule.
    pub departure_windows: Vec<MinuteWindow>,
    /// Fixed authored arrival buffer in minutes.
    #[serde(default, deserialize_with = "deserialize_u16_from_number")]
    pub reliability_buffer_minutes: u16,
}

impl WorkTimingProfile {
    /// Minute the last departure window ends; `None` without windows and where a shift departs
    /// earlier in the day than it arrives, so that the workplace is staffed over midnight.
    pub(super) fn closing_minute(&self) -> Option<u16> {
        let runs_the_night = (self.arrival_windows.iter().zip(&self.departure_windows))
            .any(|(arrival, departure)| departure.start_minute < arrival.start_minute);
        if runs_the_night {
            return None;
        }
        self.departure_windows.iter().map(|window| window.end_minute).max()
    }
}

/// Soft preferred freight receive or dispatch timing profile.
#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct FreightTimingProfile {
    /// Stable id used by the broad zone-type lookup table.
    pub id: String,
    /// Preferred receive or dispatch windows for this profile.
    pub preferred_windows: Vec<MinuteWindow>,
    /// Extra ETA penalty applied outside the preferred window.
    #[serde(default, deserialize_with = "deserialize_u16_from_number")]
    pub outside_window_eta_penalty_minutes: u16,
    /// Cost multiplier applied outside the preferred window.
    pub outside_window_cost_multiplier: f32,
}

/// Residential levels the income test tells apart (`ECON-40`); a higher level counts as the last.
pub const HOME_LEVELS: usize = 3;

/// Household-side runtime tuning values derived from `economy/profiles.toml`.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct HouseholdRuntimeTuning {
    /// Pantry days granted to newly-arrived immigrant households.
    pub immigrant_starting_stock_days: f32,
    /// Starting currency granted per household member when an immigrant household arrives.
    pub immigrant_starting_budget_per_member: f32,
    /// Minimum budget for materialized households that already have a home but no record.
    pub household_starting_budget_floor: f32,
    /// Combined daily water/sewage charge per resident; electricity is metered separately.
    pub water_sewage_cost_per_member_per_day: f32,
    /// Days a household's cash must pay the part of its basket and bills its recurring income
    /// leaves open for the stores' census to count the household as whole customers (`ECON-73`).
    pub customer_savings_days: f32,
    /// Minimum reserve-days required to move into each residential level.
    pub residential_move_in_min_reserve_days_by_level: Vec<f32>,
    /// Minimum recurring net income required to move into each residential level, as a multiple
    /// of the household's essential daily cost there (`ECON-40`); one entry per move-in level.
    pub residential_income_ratio_min_by_level: Vec<f32>,
    /// Minimum reserve-days required to remain in each residential level.
    pub residential_stay_min_reserve_days_by_level: Vec<f32>,
    /// Number of consecutive failed stay checks before eviction is allowed.
    #[serde(deserialize_with = "deserialize_u32_from_number")]
    pub stay_failure_days_before_eviction: u32,
}

/// A household's happiness score, 0 to 100, and the points of every cause
/// (`docs/happiness.md`). A lack is negative or 0, what is good positive or 0.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct HappinessRuntimeTuning {
    /// The score of a new household, and the target of one without any cause.
    pub start: u8,
    /// The most the score moves in a day.
    pub step_per_day: u8,
    /// An empty pantry.
    pub no_food: i8,
    /// Living on the city's food aid.
    pub food_aid: i8,
    /// Savings under what its home's level asks to stay.
    pub savings_low: i8,
    /// Savings of at least [`Self::savings_good_days`].
    pub savings_good: i8,
    /// Days of its essentials a household's savings pay from which they are good.
    pub savings_good_days: f32,
    /// A power bill it could not pay.
    pub power_unpaid: i8,
    /// Money owed from which a power bill counts as unpaid.
    pub power_unpaid_from: f32,
    /// None of its adults has a job.
    pub no_work: i8,
    /// Some of its adults, not all, have no job.
    pub some_without_work: i8,
    /// The city pays nothing of what it would at the starting rates of its transfers, in
    /// proportion to the share that is missing.
    pub support_missing: i8,
    /// Minutes of the longest trip to work: a short one to the first, a long one over the second,
    /// a very long one over the third.
    pub trip_minutes: [u16; 3],
    /// A short trip to work.
    pub trip_short: i8,
    /// A long trip to work.
    pub trip_long: i8,
    /// A very long trip to work.
    pub trip_very_long: i8,
    /// Its grocery store is at most [`Self::store_near_m`] from home.
    pub store_near: i8,
    /// Metres in a straight line to a near grocery store.
    pub store_near_m: f32,
    /// Its grocery store is over [`Self::store_far_m`] from home.
    pub store_far: i8,
    /// Metres in a straight line over which a grocery store is far.
    pub store_far_m: f32,
    /// No grocery store serves it.
    pub no_store: i8,
    /// A child of school age without a place at a school.
    pub no_school_place: i8,
    /// Each service its home buys and gets.
    pub service_near: i8,
    /// Smoke of [`Self::smoke_full`] or more at home, in proportion below it.
    pub smoke: i8,
    /// Smoke that costs all of [`Self::smoke`].
    pub smoke_full: f32,
    /// Noise of [`Self::noise_full`] or more at home, in proportion from [`Self::noise_from`].
    pub noise: i8,
    /// The noise level from which it bothers.
    pub noise_from: f32,
    /// The noise level that costs all of [`Self::noise`].
    pub noise_full: f32,
    /// No home.
    pub no_home: i8,
    /// Garbage beside bins that have been full for [`Self::garbage_left_days`].
    pub garbage_left: i8,
    /// Days a bin has been full before the sacks beside it count.
    pub garbage_left_days: u32,
    /// The home's own street unswept for [`Self::dirty_streets_days`], or never swept.
    pub dirty_streets: i8,
    /// Days since a sweeper last served a street, or it was built, before its dirt counts.
    pub dirty_streets_days: u32,
    /// All of yesterday's dead were buried outside the city, in proportion to their share.
    pub dead_outside: i8,
    /// A member has been ill for more than a day (`CIV-04`).
    pub ill_without_care: i8,
    /// The score under which a household looks for a better home.
    pub seeks_home_under: u8,
    /// Points of smoke and noise a home must cost less than the household's own to be better, and
    /// from which its own is left for them.
    pub seeks_home_gain: i32,
    /// Points a trip to work costs from which the household looks for a home nearer to it.
    pub seeks_work_cost: i32,
    /// The score under which a household with a home may leave the city.
    pub leaves_under: u8,
    /// The city's mean score under which fewer newcomers come, and from which more do.
    pub newcomer_means: [u8; 2],
    /// Households from which the mean changes the newcomers' pace.
    pub newcomers_judge_from: u32,
    /// The mean score of its families from which a home building rises to level 2 and to level 3.
    pub home_rises_from: [u8; 2],
}

impl HappinessRuntimeTuning {
    /// The mean score of its families a home building needs to rise to `level` (`CIV-09`).
    pub fn home_rises_from(&self, level: u8) -> u8 {
        self.home_rises_from[usize::from(level > 2)]
    }
}

/// How often residents fall ill and for how long (`CIV-04`, `docs/economy.md`).
#[derive(Clone, Copy, Serialize, Deserialize, Debug)]
pub struct IllnessRuntimeTuning {
    /// Chance in 10,000 a day that a well resident under 65 falls ill.
    pub chance: u32,
    /// The same from 65 on.
    pub elder_chance: u32,
    /// Days after which an illness ends by itself.
    pub days: u8,
    /// Age from which a resident whose illness ended without care may die of it.
    pub dies_from_age: i32,
    /// Age from which the chance of that counts: one in 100 for each year above it.
    pub dies_years_over: i32,
    /// One illness in this many has its patient fetched by an ambulance.
    pub ambulance_one_in: u32,
}

impl IllnessRuntimeTuning {
    /// The chance in 100 that a resident of `age` dies of an illness that ended without care. O(1).
    pub fn death_chance(&self, age: i32) -> u32 {
        if age >= self.dies_from_age { (age - self.dies_years_over) as u32 } else { 0 }
    }
}

/// Building-side viability thresholds derived from `economy/profiles.toml`.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct BuildingViabilityRuntimeTuning {
    /// Minimum occupancy ratio required to upgrade into each residential target level.
    pub residential_min_occupancy_ratio_for_upgrade: Vec<f32>,
    /// Maximum occupancy ratio below which residential downgrade becomes viable for each level.
    pub residential_max_occupancy_ratio_for_downgrade: Vec<f32>,
    /// Minimum staffing ratio required for non-residential upgrades.
    pub nonresidential_min_staffing_ratio_for_upgrade: f32,
    /// Minimum industrial input coverage required for industrial upgrades.
    pub industrial_min_input_coverage_for_upgrade: f32,
    /// Minimum industrial output headroom required for industrial upgrades.
    pub industrial_min_output_headroom_for_upgrade: f32,
}

/// Compact runtime resource id resolved from authored resource names.
pub type ResourceRuntimeId = u16;

/// Canonical resource or utility quantity; rates use these quantities per operational day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuantityUnit {
    /// Physical goods are accounted and carried by mass.
    #[serde(rename = "kg")]
    Kilogram,
    /// Electrical energy supplied during an interval, not instantaneous power.
    #[serde(rename = "kWh")]
    KilowattHour,
    /// Supplied water or treated wastewater volume.
    #[serde(rename = "m3")]
    CubicMetre,
    /// Completed service equivalents, which cannot be stored or shipped as cargo.
    #[serde(rename = "service")]
    Service,
}

/// A person's schooling and the level of a job (`ECON-35`); ordered, so a person of a tier may
/// hold every job at or below it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum EducationTier {
    /// No schooling, or a job that asks for none.
    #[default]
    None = 0,
    /// Secondary schooling.
    Secondary = 1,
    /// Higher education.
    Higher = 2,
}

/// Job levels and schooling tiers.
pub const EDUCATION_TIERS: usize = 3;

impl EducationTier {
    /// Every tier, lowest first; a tier's place is its number.
    pub const ALL: [Self; EDUCATION_TIERS] = [Self::None, Self::Secondary, Self::Higher];

    /// The tier an agent column holds; a number above the highest is the highest.
    pub fn from_u8(value: u8) -> Self {
        Self::ALL[usize::from(value).min(EDUCATION_TIERS - 1)]
    }
}

/// Jobs by level or people by schooling, lowest first.
pub type TierCounts = [u32; EDUCATION_TIERS];

/// `total` by tier, of which `schooled` are secondary and higher ones. O(1).
pub fn by_tier(total: u32, schooled: [u32; 2]) -> TierCounts {
    let [secondary, higher] = schooled;
    [total.saturating_sub(secondary.saturating_add(higher)), secondary, higher]
}

/// Fills `jobs` with `people`, the highest schooling first, each person taking the highest open
/// job it may hold: those left over at a level fall to the one below. Returns the jobs filled;
/// `jobs` keeps the rest. As a person may hold every job at or below its schooling, no other
/// order fills more. O(1).
pub fn fill_jobs(jobs: &mut TierCounts, people: TierCounts) -> TierCounts {
    let mut filled = [0; EDUCATION_TIERS];
    let mut free = 0_u32;
    for level in (0..EDUCATION_TIERS).rev() {
        free = free.saturating_add(people[level]);
        filled[level] = free.min(jobs[level]);
        jobs[level] -= filled[level];
        free -= filled[level];
    }
    filled
}

/// Whole percents of a number of jobs or people with higher and with secondary schooling; the
/// rest has none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SchoolingShares {
    /// Percent with higher schooling.
    pub higher: u8,
    /// Percent with secondary schooling.
    pub secondary: u8,
}

impl SchoolingShares {
    /// Whether both shares fit in the whole.
    pub(crate) fn is_valid(self) -> bool {
        u32::from(self.higher) + u32::from(self.secondary) <= 100
    }

    /// Percent who may hold a job of each level, lowest first: those of its schooling or above.
    pub fn may_hold(self) -> TierCounts {
        [100, u32::from(self.higher) + u32::from(self.secondary), u32::from(self.higher)]
    }

    /// `jobs` jobs by level, lowest first: every fraction falls to the lower level, so a crew of
    /// one has the lowest level the shares name. The jobs of a level or above never fall when
    /// `jobs` rises. O(1).
    pub(crate) fn split(self, jobs: u32) -> [u32; EDUCATION_TIERS] {
        let part = |percent: u32| (u64::from(jobs) * u64::from(percent) / 100) as u32;
        let higher = part(u32::from(self.higher));
        let schooled = part(u32::from(self.higher) + u32::from(self.secondary));
        [jobs - schooled, schooled - higher, higher]
    }
}

/// Schooling's part in pay and in who arrives (`ECON-35`).
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EducationRuntimeTuning {
    /// Pay of a secondary-level job, as a multiple of the profile's average wage; at least 1.
    pub secondary_wage_factor: f32,
    /// Pay of a higher-level job, as a multiple of the profile's average wage; at least the
    /// secondary one's, so that a higher level always pays more in one workplace.
    pub higher_wage_factor: f32,
    /// Schooling of the adults who arrive from the border.
    pub arrivals: SchoolingShares,
}

impl QuantityUnit {
    /// Display symbol for an already canonical quantity; no numeric conversion is needed.
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Kilogram => "kg",
            Self::KilowattHour => "kWh",
            Self::CubicMetre => "m³",
            Self::Service => "services",
        }
    }
}

/// Immutable dimensional and batching metadata indexed by stable resource id.
#[derive(Clone, Copy, Debug)]
pub struct ResourceMeasure {
    /// Canonical quantity for inventory, rates and prices.
    pub unit: QuantityUnit,
    /// Minimum freight batch in kg; services have no freight batch.
    pub shipment_batch_kg: f32,
    /// Whether every load goes by truck and trailer (`carrier = "combination"` or
    /// `"bulk_combination"`, `TRAFFIC-50`).
    pub by_combination: bool,
    /// Whether that truck and trailer is drawn with closed bulk bodies (`"bulk_combination"`).
    pub drawn_as_bulk: bool,
    /// Largest single load in kg: the payload of the vehicle the resource ships by, the
    /// combination's or the truck's.
    pub payload_kg: f32,
}

/// One compiled runtime resource port.
#[derive(Clone, Copy, Debug)]
pub struct RuntimeResourcePort {
    /// Runtime resource id carried through this port.
    pub resource_runtime_id: ResourceRuntimeId,
    /// Authored throughput in the resource's canonical quantity per operational day.
    pub units_per_day: f32,
    /// Resource-specific ordinary freight batch, precompiled to avoid hot-path lookups.
    pub shipment_batch_kg: f32,
    /// Largest single load in kg ([`ResourceMeasure::payload_kg`]), precompiled as the batch is.
    pub payload_kg: f32,
}

/// One compiled business-service need (`ECON-41`): an authored input whose resource is a service
/// unit, on a business. It is a cost and an aggregate need, never an inventory slot or a routed
/// supplier claim.
#[derive(Clone, Copy, Debug)]
pub struct RuntimeServiceNeed {
    /// Service resource bought.
    pub resource_runtime_id: ResourceRuntimeId,
    /// Units a day at full authored staffing; the hourly need follows staffed workers.
    pub units_per_day: f32,
    /// Local price per unit: the resource's catalog price.
    pub unit_price_currency: f32,
    /// Price per unit of the share no local office covers: the catalog price times the `OWA`
    /// import multiplier.
    pub outside_unit_price_currency: f32,
}

/// Broad runtime behavior class compiled from one authored economy profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EconomyProfileRuntimeKind {
    /// Upstream producing building that writes directly into its output stock buffer.
    Producer,
    /// Renewable producer whose output is scaled by a committed player-drawn field polygon.
    FieldProducer,
    /// Industrial converter that consumes input inventory and writes processed output inventory.
    Processor,
    /// Throughput building that converts one input buffer into one output buffer.
    Store,
    /// Commercial service-capacity building whose outputs are aggregate visits, not inventory.
    ServiceStore,
    /// Non-building aggregate sink profile used by sandbox and household-side graphs.
    DemandSink,
    /// Deposit-backed producer scaled by a committed player-drawn extraction polygon.
    Extractor,
    /// City utility building that generates a service signal (power, water).
    UtilityProducer,
    /// City utility building that processes a service output (sewage treatment).
    UtilityProcessor,
    /// City cemetery or churchyard (`ECON-74`): jobs and electricity, nothing bought or sold.
    Cemetery,
    /// City school or university (`ECON-78`): jobs for its pupils and electricity.
    School,
    /// City hospital (`CIV-04`): jobs for its patients and electricity.
    Hospital,
    /// Authored profile kind that the live starter runtime does not execute yet.
    Unsupported,
}

/// Pupils a member of a school's staff is funded for.
const PUPILS_PER_WORKER: u32 = 10;

/// What a school profile states (`ECON-78`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchoolProfile {
    /// Pupils it has room for.
    pub places: u32,
    /// Schooling it gives, secondary or higher.
    pub gives: EducationTier,
}

impl SchoolProfile {
    /// Jobs funded for `enrolled` pupils: one per ten, rounded up; the caller keeps them within
    /// the profile's workers. O(1).
    pub fn positions(&self, enrolled: u32) -> u32 {
        enrolled.div_ceil(PUPILS_PER_WORKER)
    }
}

/// What a hospital profile states (`CIV-04`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HospitalProfile {
    /// Patients it has room for.
    pub beds: u32,
}

impl HospitalProfile {
    /// Jobs funded for `patients`: one for each bed in use; the caller keeps them within the
    /// profile's workers. O(1).
    pub fn positions(&self, patients: u32) -> u32 {
        patients.min(self.beds)
    }
}

/// The food aid a building of the profile hands out (`ECON-62`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoodAidProfile {
    /// Households one worker serves in an hour.
    pub serves_per_worker_hour: u32,
    /// Minute of the day from which it is handed out.
    pub open_minute: u16,
    /// Minute of the day by which the estimate must have a family served for it to be sent.
    pub close_minute: u16,
}

impl FoodAidProfile {
    /// Households `workers` serve in an hour; 0 is a closed service. O(1).
    pub fn serves_per_hour(&self, workers: u32) -> u32 {
        self.serves_per_worker_hour * workers
    }
}

/// The smoke or the noise a workplace of the profile gives off (`CIV-02`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EmissionSource {
    /// How much of it there is at the workplace at full output, 0 to 100.
    pub strength: f32,
    /// Distance at which it has fallen evenly to nothing, 40 to 1,200 m.
    pub reach_m: f32,
}

/// Daily electricity coefficients; operating load is per hectare for field/mine profiles.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ElectricityDemand {
    /// Standby load once per occupied building, independent of production.
    pub idle_kwh_per_day: f32,
    /// Additional full-activity load, scaled by the existing production activity.
    pub operating_kwh_per_day: f32,
    /// Residential demand per linked resident, independent of their ability to pay.
    pub per_resident_kwh_per_day: f32,
}

/// Compiled runtime view of one authored `economy_profile`.
#[derive(Clone, Debug)]
pub struct EconomyProfileRuntime {
    /// Stable compact runtime id used on live buildings.
    pub runtime_id: u16,
    /// Authored stable profile id.
    pub id: String,
    /// Broad runtime behavior kind used by the starter live economy.
    pub kind: EconomyProfileRuntimeKind,
    /// Whether a resident visiting this store must drive, including on the way home.
    pub visits_by_car: bool,
    /// Optional authored work schedule profile id.
    pub work_schedule_profile: Option<String>,
    /// Shifts of the work schedule: its arrival windows; 1 without a stated schedule.
    pub shifts: u32,
    /// Minute the last departure window of the work schedule ends; `None` without a schedule and
    /// where a shift runs through the night ([`WorkTimingProfile::closing_minute`]).
    pub closing_minute: Option<u16>,
    /// Optional authored freight timing profile id.
    pub freight_timing_profile: Option<String>,
    /// Fixed baseline unit sale price for the profile's main output.
    pub unit_price_currency: f32,
    /// Authored nominal service or output throughput in units per day.
    pub base_rate_units_per_day: f32,
    /// Fixed minimum daily wage offered by this profile.
    pub wage_min_currency_per_day: f32,
    /// Fixed maximum daily wage offered by this profile.
    pub wage_max_currency_per_day: f32,
    /// How many of its jobs ask for higher and for secondary schooling ([`Self::jobs_by_level`]).
    pub job_shares: SchoolingShares,
    /// Pay of each job level, lowest first, as a multiple of [`Self::average_daily_wage`].
    pub level_wage_factors: [f32; EDUCATION_TIERS],
    /// Authored worker slots, per staffing reference area for field/extraction profiles.
    pub worker_capacity: u32,
    /// Precompiled field/extraction worker density, independent of output per hectare.
    pub workers_per_hectare: f32,
    /// Whole-site staffing ceiling for area-backed producers, independent of land-scaled costs.
    pub area_worker_capacity_max: Option<u32>,
    /// Smallest field that may be newly committed or resized for this crop profile.
    pub minimum_field_area_m2: f32,
    /// Whether the drawn area is standing forest (`stand = "forest"`, `ECON-82`): it keeps its
    /// plants, roads may cross it and only its forested share yields.
    pub harvests_forest: bool,
    /// Initial site preparation cost per added hectare, separate from the building footprint.
    pub area_build_cost_per_hectare: f32,
    /// Additional electricity (kWh), water (m³), sewage (m³) per operational hectare/day.
    pub area_utility_units_per_hectare: [f32; 3],
    /// Profile-authored daily standby, activity and residential electricity rates.
    pub electricity: ElectricityDemand,
    /// Maximum electrical output at full staffing; energy capacity is kW times hours.
    pub power_capacity_kw: f32,
    /// Authored target stock horizon in days for the starter live runtime.
    pub stock_target_days: f32,
    /// Output units pre-seeded into inventory when the building is first placed.
    /// Expressed as days of output throughput. Zero disables seeding.
    pub starting_inventory_days: f32,
    /// Authored reorder threshold in days for the starter live runtime.
    pub reorder_threshold_days: f32,
    /// Authored critical threshold in days for emergency freight.
    pub critical_threshold_days: f32,
    /// Household-demand consumption rate used by abstract sink profiles.
    pub consumption_rate_per_resident: f32,
    /// Lowest home level whose residents buy this demand sink's service; 1 is every home and the
    /// only value of any other profile. A higher one is no essential: a household buys it from
    /// what its essentials leave, and no test of what it can afford counts it.
    pub home_level_min: u8,
    /// Which utility service this building provides ("power", "water", or "sewage").
    /// `None` for non-utility profiles.
    pub utility_service: Option<String>,
    /// Physical measure of utility throughput and billing; absent for non-utilities.
    pub utility_quantity_unit: Option<QuantityUnit>,
    /// The one input a power plant burns, in kg per generated kWh (`ECON-51`); `Some` for every
    /// power profile and `None` for any other.
    pub power_fuel: Option<ResourceRuntimeId>,
    /// Residents a full crew of a water or sewage plant serves; its positions follow the
    /// residents it serves (`ECON-44`). `None` opens every position at any load.
    pub full_crew_residents: Option<u32>,
    /// A school's places and what it gives (`ECON-78`): `Some` for the kind
    /// [`EconomyProfileRuntimeKind::School`] and for no other.
    pub school: Option<SchoolProfile>,
    /// A hospital's beds (`CIV-04`): `Some` for the kind [`EconomyProfileRuntimeKind::Hospital`]
    /// and for no other.
    pub hospital: Option<HospitalProfile>,
    /// The food aid it hands out; `None` for every profile that states none.
    pub food_aid: Option<FoodAidProfile>,
    /// The smoke it gives off; `None` for every profile that states none.
    pub smoke: Option<EmissionSource>,
    /// Colour of that smoke over its chimneys (`CIV-07`), 0 white steam to 1 black. Only the
    /// drawing reads it.
    pub smoke_tone: f32,
    /// The noise it makes; `None` for every profile that states none.
    pub noise: Option<EmissionSource>,
    /// Compiled typed input ports used by the live runtime.
    pub inputs: Vec<RuntimeResourcePort>,
    /// Compiled typed output ports used by the live runtime.
    pub outputs: Vec<RuntimeResourcePort>,
    /// Business-service needs (`ECON-41`), moved out of the authored inputs so that
    /// [`Self::inputs`] stays physical. Empty for a demand sink, whose ports stay in `inputs`.
    pub service_inputs: Vec<RuntimeServiceNeed>,
    /// False when the authored profile exists but the live runtime cannot execute it yet.
    pub runtime_supported: bool,
}

impl EconomyProfileRuntime {
    /// One shift's crew: the authored worker slots shared over the schedule's shifts, rounded up;
    /// every slot of a schedule of one shift. O(1).
    pub fn shift_crew(&self) -> u32 {
        self.worker_capacity.div_ceil(self.shifts)
    }

    /// Fewest workers a private project of this profile opens with when the town cannot house its
    /// crew (`DEM-02-C`): any worker for a store or a service store, one shift's crew for a
    /// factory, whose line needs its hands (`ECON-44`). O(1).
    pub fn least_opening_crew(&self) -> u32 {
        match self.kind {
            EconomyProfileRuntimeKind::Store | EconomyProfileRuntimeKind::ServiceStore => 1,
            _ => self.shift_crew(),
        }
    }

    /// Checks the crop's minimum of the area that yields, for previews and commits, before land or
    /// cash changes.
    pub fn validate_field_area(&self, area_m2: f32) -> Result<(), String> {
        if area_m2 < self.minimum_field_area_m2 {
            if self.harvests_forest {
                return Err(format!(
                    "the area must hold at least {:.1} ha of forest; it holds {:.1}",
                    self.minimum_field_area_m2 / 10_000.0,
                    area_m2 / 10_000.0
                ));
            }
            return Err(format!(
                "field must cover at least {:.1} ha ({:.0} m²)",
                self.minimum_field_area_m2 / 10_000.0,
                self.minimum_field_area_m2
            ));
        }
        Ok(())
    }

    /// Whether a building of this profile in `zone` is a processor the player placed, which works
    /// as a grown factory does (`ECON-66`): an explicit site has no zone, and of the kinds placed
    /// there only this one is a private business without a drawn area. O(1), no asset lookup.
    pub fn runs_placed(&self, zone: ZoneType) -> bool {
        zone == ZoneType::None && self.kind == EconomyProfileRuntimeKind::Processor
    }

    /// Whether a business of this profile in `zone` is run as a shop, selling to the city's
    /// households: any on commercial land, and a service store on industrial land too, as a car
    /// repair there (`ECON-85`). O(1), no asset lookup.
    pub fn sells_as_shop(&self, zone: ZoneType) -> bool {
        zone == ZoneType::Commercial
            || (zone == ZoneType::Industrial && self.kind == EconomyProfileRuntimeKind::ServiceStore)
    }

    /// Whether an asset the player places may bind this profile as a private business
    /// (`ECON-66`): a processor that hires, buys and sells, with both timing profiles, since
    /// without a zone nothing stands in for one it leaves out (no truck would be sent and no
    /// shift would start). O(1).
    pub(crate) fn can_run_placed(&self) -> bool {
        self.kind == EconomyProfileRuntimeKind::Processor
            && self.worker_capacity > 0
            && !self.inputs.is_empty()
            && !self.outputs.is_empty()
            && self.freight_timing_profile.is_some()
            && self.work_schedule_profile.is_some()
    }

    /// The zone whose property tax a business of this profile in `zone` reckons with: a placed
    /// processor's is a factory's ([`Self::runs_placed`]), any other building's its own. O(1).
    pub fn property_tax_zone(&self, zone: ZoneType) -> ZoneType {
        if self.runs_placed(zone) {
            ZoneType::Industrial
        } else {
            zone
        }
    }

    /// Private-building utility demand, including area maintenance independent of production.
    pub fn utility_demand_units_per_day(&self, hectares: f32) -> [f32; 3] {
        let area = if matches!(
            self.kind,
            EconomyProfileRuntimeKind::FieldProducer | EconomyProfileRuntimeKind::Extractor
        ) {
            crate::simulation::work_area::sanitize_work_area_scale(hectares)
        } else {
            0.0
        };
        [
            self.electricity_demand_kwh_per_day(hectares, 1.0, 0),
            1.0 + area * self.area_utility_units_per_hectare[1],
            1.0 + area * self.area_utility_units_per_hectare[2],
        ]
    }

    /// Physical demand for a building, independent of its cash or electricity supply.
    pub fn electricity_demand_kwh_per_day(
        &self,
        hectares: f32,
        activity: f32,
        residents: u32,
    ) -> f32 {
        let uses_area =
            crate::simulation::work_area::profile_kind_uses_explicit_work_area(self.kind);
        let area = if uses_area {
            crate::simulation::work_area::sanitize_work_area_scale(hectares)
        } else {
            0.0
        };
        self.electricity.idle_kwh_per_day
            + area * self.area_utility_units_per_hectare[0]
            + self.electricity.operating_kwh_per_day
                * activity.clamp(0.0, 1.0)
                * if uses_area { area } else { 1.0 }
            + self.electricity.per_resident_kwh_per_day * residents as f32
    }

    /// Charges added area only; shrinking or recommitting an unchanged site grants no refund.
    pub fn area_expansion_cost(&self, previous_m2: f32, new_m2: f32) -> f64 {
        (f64::from(new_m2) - f64::from(previous_m2)).max(0.0) / 10_000.0
            * f64::from(self.area_build_cost_per_hectare)
    }

    /// The middle of the authored wage band: the daily wage of a job that asks for no schooling,
    /// from which [`Self::daily_wage`] has the others.
    pub fn average_daily_wage(&self) -> f32 {
        ((self.wage_min_currency_per_day + self.wage_max_currency_per_day) * 0.5).max(0.0)
    }

    /// Daily wage of a job of `level`: the job decides it, not its holder's schooling. O(1).
    pub fn daily_wage(&self, level: EducationTier) -> f32 {
        self.average_daily_wage() * self.level_wage_factors[level as usize]
    }

    /// The levels of `funded` jobs, lowest first ([`SchoolingShares::split`]). O(1).
    pub fn jobs_by_level(&self, funded: u32) -> [u32; EDUCATION_TIERS] {
        self.job_shares.split(funded)
    }

    /// Daily wages of `workers_by_level`, lowest first. O(1).
    pub fn wages_of(&self, workers_by_level: [u32; EDUCATION_TIERS]) -> f64 {
        EducationTier::ALL
            .into_iter()
            .map(|level| {
                f64::from(workers_by_level[level as usize]) * f64::from(self.daily_wage(level))
            })
            .sum()
    }

    /// Daily wages of a full crew of `workers` funded jobs; never falls when `workers` rises,
    /// since the crew's jobs of each level or above do not. O(1).
    pub fn daily_payroll(&self, workers: u32) -> f64 {
        self.wages_of(self.jobs_by_level(workers))
    }

    /// Mean daily wage in a full crew of `workers` funded jobs, of one worker for none. O(1).
    pub fn mean_daily_wage(&self, workers: u32) -> f32 {
        let workers = workers.max(1);
        (self.daily_payroll(workers) / f64::from(workers)) as f32
    }

    /// Returns one compiled input port by resource id.
    pub fn input_port(
        &self,
        resource_runtime_id: ResourceRuntimeId,
    ) -> Option<&RuntimeResourcePort> {
        self.inputs
            .iter()
            .find(|port| port.resource_runtime_id == resource_runtime_id)
    }

    /// Returns one compiled output port by resource id.
    pub fn output_port(
        &self,
        resource_runtime_id: ResourceRuntimeId,
    ) -> Option<&RuntimeResourcePort> {
        self.outputs
            .iter()
            .find(|port| port.resource_runtime_id == resource_runtime_id)
    }

    /// Output available to customers after the recipe's same-resource upkeep.
    pub fn net_output_units_per_day(&self, port: &RuntimeResourcePort) -> f32 {
        (port.units_per_day
            - self
                .input_port(port.resource_runtime_id)
                .map_or(0.0, |input| input.units_per_day))
        .max(0.0)
    }

    /// Returns the runtime target units for one tracked inventory port.
    pub fn inventory_target_units_for(&self, port: &RuntimeResourcePort) -> f32 {
        (port.units_per_day.max(0.0) * self.stock_target_days.max(0.0)).max(0.0)
    }

    /// Returns the runtime reorder threshold in units for one tracked inventory port.
    pub(crate) fn inventory_reorder_units_for(&self, port: &RuntimeResourcePort) -> f32 {
        (port.units_per_day.max(0.0) * self.reorder_threshold_days.max(0.0)).max(0.0)
    }

    /// Returns the runtime emergency threshold in units for one tracked inventory port.
    pub(crate) fn inventory_critical_units_for(&self, port: &RuntimeResourcePort) -> f32 {
        (port.units_per_day.max(0.0) * self.critical_threshold_days.max(0.0)).max(0.0)
    }

    /// Input buffers scale with production area and retain two ordinary shipment batches.
    /// A zero-sized producer or disabled port never requests stock.
    pub fn input_inventory_targets(
        &self,
        port: &RuntimeResourcePort,
        scale: f32,
    ) -> (f32, f32, f32) {
        if scale <= 0.0 || port.units_per_day <= 0.0 {
            return (0.0, 0.0, 0.0);
        }
        let batch = port.shipment_batch_kg;
        let target = (self.inventory_target_units_for(port) * scale).max(2.0 * batch);
        let reorder = if self.reorder_threshold_days > 0.0 {
            (self.inventory_reorder_units_for(port) * scale)
                .max(batch)
                .min(target)
        } else {
            0.0
        };
        let critical = (self.inventory_critical_units_for(port) * scale).min(target);
        (target, reorder, critical)
    }

    /// Funds the initial input buffers at OWA prices without pre-seeding free inventory.
    pub fn initial_input_import_cost(
        &self,
        catalog: &RuntimeEconomyCatalog,
        scale: f32,
        import_multiplier: f32,
    ) -> f32 {
        self.inputs
            .iter()
            .map(|port| {
                self.input_inventory_targets(port, scale).0
                    * catalog
                        .unit_price_for_resource(port.resource_runtime_id)
                        .expect("compiled input has a price")
                    * import_multiplier
            })
            .sum()
    }

    /// Initial owner equity for a zoned business: seven payroll days and opening input buffers.
    pub fn zoned_startup_budget(
        &self,
        catalog: &RuntimeEconomyCatalog,
        imports: f32,
    ) -> f32 {
        (self.daily_payroll(self.worker_capacity) as f32 * 7.0
            + self.initial_input_import_cost(catalog, 1.0, imports))
        .max(500.0)
    }

    /// Returns the runtime output buffer cap in units for one output resource.
    pub fn output_buffer_capacity_units_for(&self, port: &RuntimeResourcePort) -> f32 {
        let capacity = port.units_per_day.max(0.0) * self.stock_target_days.max(0.0);
        if capacity <= 0.0 { f32::MAX } else { capacity }
    }
}

/// A service residents are seen visiting: a resource with `visits = true` (`ECON-67`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisitedService {
    /// The service.
    pub resource: ResourceRuntimeId,
    /// Only search for a store when the visitor can drive there.
    pub by_car: bool,
    /// Lowest home class (level less 1) whose residents visit it.
    pub home_class_min: usize,
    /// Visits a resident of such a home makes a day: what its demand sinks consume.
    pub rate_per_resident: f32,
}

/// Cached compiled runtime economy catalog derived from authored `economy_profile` data.
#[derive(Clone, Debug, Default)]
pub struct RuntimeEconomyCatalog {
    // Compiled catalogs are immutable after construction. Retaining this token prevents
    // address reuse from making a replacement catalog look like the cached one.
    identity: std::sync::Arc<()>,
    /// The profiles in the file's order; a profile's runtime id is its place here plus one.
    pub profiles: Vec<EconomyProfileRuntime>,
    pub(super) by_id: BTreeMap<String, u16>,
    pub(super) resource_by_id: BTreeMap<String, ResourceRuntimeId>,
    pub(super) resource_id_by_runtime_id: Vec<String>,
    pub(super) price_by_resource: BTreeMap<ResourceRuntimeId, f32>,
    pub(super) resource_measures: Vec<ResourceMeasure>,
    /// Supplier-before-buyer phases of the authored net-input dependency graph.
    pub(super) funding_phases: Vec<usize>,
    /// Number of dependency phases, including mutually dependent recipes as one phase.
    pub(super) funding_phase_count: usize,
    /// Lowest authored seller price of each output resource, indexed by runtime id.
    pub(super) cheapest_seller_prices: Vec<f32>,
    /// Whether some business needs the resource as a service input, by slot `runtime id - 1`.
    pub(super) business_services: Vec<bool>,
    /// Lowest home level whose residents buy each resource, by slot `runtime id - 1`; 1 for a
    /// resource no demand sink consumes.
    pub(super) home_level_min_by_resource: Vec<u8>,
    /// The services residents are seen visiting, in runtime id order.
    pub(super) visited_services: Vec<VisitedService>,
    /// Summed rate of the visited services residents of each home class buy.
    pub(super) visit_rate_by_class: [f32; HOME_LEVELS],
    /// The bit of each service homes buy, by slot `runtime id - 1`; 0 for every other resource.
    pub(super) home_service_bits: Vec<u16>,
    /// The bits of the services residents of each home class buy.
    pub(super) home_services_by_class: [u16; HOME_LEVELS],
}

impl RuntimeEconomyCatalog {
    /// This catalog with `profile`'s jobs of the levels in `shares`, all paid alike, so that only
    /// who may hold them differs.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_job_shares(mut self, profile: &str, shares: SchoolingShares) -> Self {
        self.identity = Default::default();
        let profile = self.profiles.iter_mut().find(|found| found.id == profile).unwrap();
        profile.job_shares = shares;
        profile.level_wage_factors = [1.0; EDUCATION_TIERS];
        self
    }

    /// Lifetime-safe identity for derived caches; immutable catalog clones share the token.
    pub fn cache_identity(&self) -> &std::sync::Arc<()> {
        &self.identity
    }

    /// Stable local-funding phase; mutually dependent recipes share a phase, while
    /// downstream recipes follow all their suppliers. Invalid/non-economic ids use phase zero.
    pub fn funding_phase(&self, runtime_id: u16) -> usize {
        runtime_id
            .checked_sub(1)
            .and_then(|index| self.funding_phases.get(index as usize))
            .copied()
            .unwrap_or(0)
    }

    /// Number of authored dependency phases, independent of placed city size.
    pub fn funding_phase_count(&self) -> usize {
        self.funding_phase_count.max(1)
    }

    /// Returns immutable quantity and batching metadata in O(1) by stable resource id.
    pub fn resource_measure(&self, resource: ResourceRuntimeId) -> Option<ResourceMeasure> {
        resource
            .checked_sub(1)
            .and_then(|slot| self.resource_measures.get(slot as usize))
            .copied()
    }

    /// Whether every load of `resource` goes by truck and trailer. O(1).
    pub fn ships_by_combination(&self, resource: ResourceRuntimeId) -> bool {
        self.resource_measure(resource)
            .is_some_and(|measure| measure.by_combination)
    }

    /// Whether the truck and trailer of `resource` is drawn with closed bulk bodies. O(1).
    pub fn drawn_as_bulk(&self, resource: ResourceRuntimeId) -> bool {
        self.resource_measure(resource)
            .is_some_and(|measure| measure.drawn_as_bulk)
    }

    /// Sets the largest single load of `resource`, on its measure and every port.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_payload_kg(&mut self, resource: ResourceRuntimeId, payload_kg: f32) {
        self.resource_measures[resource as usize - 1].payload_kg = payload_kg;
        for profile in &mut self.profiles {
            for port in profile.inputs.iter_mut().chain(&mut profile.outputs) {
                if port.resource_runtime_id == resource {
                    port.payload_kg = payload_kg;
                }
            }
        }
    }

    /// Returns one compiled runtime profile by authored id.
    pub fn profile_for_id(&self, profile_id: &str) -> Option<&EconomyProfileRuntime> {
        let runtime_id = *self.by_id.get(profile_id)?;
        self.profile_by_runtime_id(runtime_id)
    }

    /// Returns one compiled runtime profile by compact runtime id.
    pub fn profile_by_runtime_id(&self, runtime_id: u16) -> Option<&EconomyProfileRuntime> {
        runtime_id
            .checked_sub(1)
            .and_then(|idx| self.profiles.get(idx as usize))
    }

    /// Returns one compiled runtime resource by authored id.
    pub fn resource_runtime_id_for_id(
        &self,
        resource_id: &str,
    ) -> Option<ResourceRuntimeId> {
        self.resource_by_id.get(resource_id).copied()
    }

    /// Returns the number of compiled runtime resources in the catalog.
    pub fn resource_count(&self) -> usize {
        self.resource_by_id.len()
    }

    /// Returns the authored resource id string for a given compact runtime id, or `None`.
    ///
    pub fn resource_id_for_runtime_id(&self, runtime_id: u16) -> Option<&str> {
        runtime_id
            .checked_sub(1)
            .and_then(|idx| self.resource_id_by_runtime_id.get(idx as usize))
            .map(String::as_str)
    }

    /// Returns the default runtime unit price for one resource when `OWA` imports it.
    pub fn unit_price_for_resource(&self, resource: ResourceRuntimeId) -> Option<f32> {
        self.price_by_resource.get(&resource).copied()
    }

    /// Whether an area that gives `resource_id` is standing forest (`ECON-82`): the resource
    /// alone tells it, since the load refuses one that a sown field gives too. O(profiles), for
    /// edits and loads.
    pub(crate) fn harvested_from_forest(&self, resource_id: &str) -> bool {
        self.resource_runtime_id_for_id(resource_id).is_some_and(|resource| {
            (self.profiles.iter())
                .any(|profile| profile.harvests_forest && profile.output_port(resource).is_some())
        })
    }

    /// Returns a slice of all compiled runtime profiles in this catalog.
    pub fn all_profiles(&self) -> &[EconomyProfileRuntime] {
        &self.profiles
    }

    /// Lowest authored unit price among recipes that output `resource`; infinite when no
    /// recipe sells it. A local purchase never costs less per unit before the buyer's goods
    /// multiplier and carrier fees. O(1).
    pub fn cheapest_seller_price(&self, resource: ResourceRuntimeId) -> f32 {
        self.cheapest_seller_prices
            .get(usize::from(resource))
            .copied()
            .unwrap_or(f32::INFINITY)
    }

    /// Lowest home class (level less 1) whose residents buy `resource`: 0 when every home does.
    /// O(1).
    pub fn home_class_min(&self, resource: ResourceRuntimeId) -> usize {
        resource
            .checked_sub(1)
            .and_then(|slot| self.home_level_min_by_resource.get(usize::from(slot)))
            .map_or(0, |&level| usize::from(level) - 1)
    }

    /// The services residents are seen visiting, in runtime id order. O(1).
    pub fn visited_services(&self) -> &[VisitedService] {
        &self.visited_services
    }

    /// Visits a day of one resident of home class `home_class` to all the visited services it
    /// buys. O(1).
    pub fn visit_rate(&self, home_class: usize) -> f32 {
        self.visit_rate_by_class[home_class]
    }

    /// The bit of `resource` among the services homes buy, in runtime id order, or 0 when it is
    /// none of them. O(1).
    pub fn home_service_bit(&self, resource: ResourceRuntimeId) -> u16 {
        resource
            .checked_sub(1)
            .and_then(|slot| self.home_service_bits.get(usize::from(slot)))
            .copied()
            .unwrap_or(0)
    }

    /// The bits of the services residents of home class `home_class` buy. O(1).
    pub fn home_services(&self, home_class: usize) -> u16 {
        self.home_services_by_class[home_class]
    }

    /// Whether some business needs `resource` as a service input (`ECON-41`); such a resource is
    /// never household demand. O(1).
    pub fn business_service(&self, resource: ResourceRuntimeId) -> bool {
        resource
            .checked_sub(1)
            .and_then(|slot| self.business_services.get(usize::from(slot)))
            .copied()
            .unwrap_or(false)
    }

    /// Whether `profile` is a service store that sells to businesses, not to households: an
    /// office. O(its outputs), one for the shipped offices.
    pub fn is_office(&self, profile: &EconomyProfileRuntime) -> bool {
        profile.kind == EconomyProfileRuntimeKind::ServiceStore
            && (profile.outputs.iter())
                .any(|output| self.business_service(output.resource_runtime_id))
    }

    /// Minute of the day the workplace of a building's profile closes and its windows go dark
    /// (`RENDER-137`): of a school, a cemetery or churchyard and an office ([`Self::is_office`])
    /// that no shift staffs through the night. `None` for every other profile, whose windows stay
    /// lit while it is dark. O(1), no string lookup.
    pub fn closing_minute(&self, runtime_id: u16) -> Option<u16> {
        let profile = self.profile_by_runtime_id(runtime_id)?;
        let closes = matches!(
            profile.kind,
            EconomyProfileRuntimeKind::School | EconomyProfileRuntimeKind::Cemetery
        ) || self.is_office(profile);
        profile.closing_minute.filter(|_| closes)
    }
}

impl Default for FreightTimingProfile {
    fn default() -> Self {
        Self {
            id: String::new(),
            preferred_windows: Vec::new(),
            outside_window_eta_penalty_minutes: 0,
            outside_window_cost_multiplier: 1.0,
        }
    }
}

impl OperationalClockRuntimeTuning {
    /// Returns the authored work profile configured for one broad zone type.
    pub fn work_profile_for_zone_type(&self, zone_type: &str) -> Option<&WorkTimingProfile> {
        let profile_id = self.work_profile_by_zone_type.get(zone_type)?;
        self.work_profiles
            .iter()
            .find(|profile| profile.id == *profile_id)
    }

    /// Returns the authored freight timing profile configured for one broad zone type.
    pub fn freight_profile_for_zone_type(&self, zone_type: &str) -> Option<&FreightTimingProfile> {
        let profile_id = self.freight_profile_by_zone_type.get(zone_type)?;
        self.freight_profiles
            .iter()
            .find(|profile| profile.id == *profile_id)
    }
}
