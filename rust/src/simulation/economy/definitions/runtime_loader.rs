// SPDX-License-Identifier: GPL-3.0-or-later

//! Cached loading of shipped runtime economy tuning and catalog data.

use super::io::parse_shipped_profiles;
use super::runtime::{RuntimeEconomyCatalog, RuntimeEconomyTuning};
use super::runtime_compile::compile_runtime_catalog;
#[cfg(test)]
use super::schema::ProfilesFile;
use super::validation::validate_runtime_tuning;
use std::sync::{Arc, OnceLock};

struct RuntimeDefinitions {
    tuning: Arc<RuntimeEconomyTuning>,
    catalog: Arc<RuntimeEconomyCatalog>,
}

static BUILTIN_RUNTIME: OnceLock<Result<RuntimeDefinitions, String>> = OnceLock::new();

/// Compiles an isolated authored catalog for market tests without changing cached definitions.
#[cfg(test)]
pub(crate) fn compile_test_catalog(source: &str) -> Result<RuntimeEconomyCatalog, String> {
    let profiles: ProfilesFile = toml::from_str(source).map_err(|error| error.to_string())?;
    validate_runtime_tuning(&profiles.runtime_tuning)?;
    compile_runtime_catalog(
        &profiles.profiles,
        &profiles.resources,
        &profiles.runtime_tuning,
    )
}

/// The shipped catalog plus a business-service town (`ECON-41`): service `svc` (id 18), office
/// `svc_office` (service store, 20 workers, 120 a day at 40) and buyer `svc_buyer` (processor,
/// 24 workers, the steel mill's recipe plus 6 `svc` a day).
#[cfg(test)]
pub(crate) fn business_service_town_source() -> String {
    let shipped = include_str!("../../../../../economy/profiles.toml");
    let mill = shipped
        .split("[[profiles]]\n")
        .find(|block| block.starts_with("id = \"steel_mill_basic\""))
        .expect("steel mill profile");
    let buyer = mill
        .replace("id = \"steel_mill_basic\"", "id = \"svc_buyer\"")
        .replace("worker_capacity = 12", "worker_capacity = 24");
    format!(
        "{shipped}
[[resources]]
id = \"svc\"
quantity_unit = \"service\"
shipment_batch_kg = 0.0
runtime_id = 18

[[profiles]]
id = \"svc_office\"
electricity = {{ idle_kwh_per_day = 2.0, operating_kwh_per_day = 4.0, per_resident_kwh_per_day = 0.0 }}
display_name = \"Office\"
kind = \"service_store\"
description = \"Business-service office.\"
worker_capacity = 20
base_rate_units_per_day = 120.0
wage_min_currency_per_day = 50.0
wage_max_currency_per_day = 70.0
unit_price_currency = 40.0
stock_target_days = 0.0
reorder_threshold_days = 0.0
critical_threshold_days = 0.0
consumption_rate_per_resident = 0.0
starting_inventory_days = 0.0
work_schedule_profile = \"daytime_work\"
inputs = []

[[profiles.outputs]]
resource = \"svc\"
units_per_day = 120.0

[[profiles]]
{buyer}
[[profiles.inputs]]
resource = \"svc\"
units_per_day = 6.0
"
    )
}

/// Loads the shipped economy-side runtime tuning from `economy/profiles.toml`.
pub(crate) fn load_runtime_economy_tuning() -> Result<Arc<RuntimeEconomyTuning>, String> {
    Ok(Arc::clone(&runtime_definitions()?.tuning))
}

/// Loads the shipped compiled runtime economy catalog from `economy/profiles.toml`.
pub(crate) fn load_runtime_economy_catalog() -> Result<Arc<RuntimeEconomyCatalog>, String> {
    Ok(Arc::clone(&runtime_definitions()?.catalog))
}

fn runtime_definitions() -> Result<&'static RuntimeDefinitions, String> {
    match BUILTIN_RUNTIME.get_or_init(load_runtime_definitions) {
        Ok(definitions) => Ok(definitions),
        Err(err) => Err(err.clone()),
    }
}

fn load_runtime_definitions() -> Result<RuntimeDefinitions, String> {
    let profiles = parse_shipped_profiles()?;
    validate_runtime_tuning(&profiles.runtime_tuning)?;
    let catalog = compile_runtime_catalog(
        &profiles.profiles,
        &profiles.resources,
        &profiles.runtime_tuning,
    )?;
    Ok(RuntimeDefinitions {
        tuning: Arc::new(profiles.runtime_tuning),
        catalog: Arc::new(catalog),
    })
}
