// SPDX-License-Identifier: GPL-3.0-or-later

//! Authored economy definitions compiled into the runtime catalog.
//!
//! The runtime household/building simulation owns live economic state. This module loads the
//! hand-authored `economy/profiles.toml`, validates it, and compiles the runtime catalog and
//! tuning used by asset bindings and simulation.

mod io;
mod runtime;
mod runtime_compile;
mod runtime_loader;
mod schema;
mod serde_helpers;
mod supply_order;
#[cfg(test)]
mod tests;
mod validation;

pub use runtime::{
    EDUCATION_TIERS, EconomyProfileRuntime, EconomyProfileRuntimeKind, EducationTier,
    EmissionSource, FoodAidProfile, FreightTimingProfile, HOME_LEVELS, HappinessRuntimeTuning,
    HospitalProfile, HouseholdRuntimeTuning, LogisticsRuntimeTuning, MinuteWindow, OperationalClockRuntimeTuning, QuantityUnit,
    ResourceRuntimeId, RuntimeEconomyCatalog, RuntimeEconomyTuning, RuntimeResourcePort,
    RuntimeServiceNeed, SchoolProfile, SchoolingShares, TierCounts, WorkTimingProfile, by_tier,
    fill_jobs,
};
#[cfg(any(test, feature = "test-support"))]
pub use runtime_loader::{
    TestEconomy, business_service_town_source, compile_test_catalog, fixture_economy_catalog,
    fixture_profiles_source, gated_service_town_source, goods_barber_source, stand_on_test_economy,
    test_economy,
};
#[cfg(test)]
pub(crate) use runtime_loader::{churchyard_town_source, school_town_source};
pub use runtime_loader::{load_runtime_economy_catalog, load_runtime_economy_tuning};
pub(crate) use serde_helpers::deserialize_unsigned_from_number;

/// Required demand-sink profile that owns household supply consumption and stock targets.
pub const HOUSEHOLD_DEMAND_PROFILE_ID: &str = "basic_household_demand";
/// Required physical resource used by household shopping and consumption.
pub const HOUSEHOLD_SUPPLY_RESOURCE_ID: &str = "household_supplies";
/// Work profile of pupils and students at any school (`ECON-78`); a catalog with a school has it.
pub const SCHOOL_DAY_WORK_PROFILE: &str = "school_day";

/// Most days of food one visit to the food aid gives (`ECON-62`).
pub const FOOD_AID_DAYS_MAX: f32 = 7.0;
