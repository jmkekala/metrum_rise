// SPDX-License-Identifier: GPL-3.0-or-later

//! The store mix of a populated city with a second store size (`ECON-32`): groceries and kiosks
//! standing and built each day, and each kind's share of household-supply sales. The city stock
//! has held no kiosk since `TOOLS-74`: its small store of household supplies is the village gas
//! station (`fuel_station_small`).
//!
//! `METRUM_KIOSK_MIX_RESIDENTS=10000 METRUM_KIOSK_MIX_DAYS=4 $TEST_BINARY
//! nodes::sim::core::populated_city::kiosk_mix::kiosk_mix --exact --ignored --nocapture`

use super::PopulatedCity;
use super::super::state::SimCore;
use crate::simulation::economy::definitions::EconomyProfileRuntimeKind;

fn env_u32(name: &str, default: u32) -> u32 {
    std::env::var(name).map_or(default, |value| {
        value
            .parse()
            .unwrap_or_else(|_| panic!("{name} must be an integer"))
    })
}

// One store profile's stores at a day's end.
#[derive(Debug)]
struct Row {
    profile: String,
    standing: u32,
    constructing: u32,
    // The standing stores' last completed day's household sales, in currency.
    sales: f64,
    // Their workers now, fewest and most in one store.
    workers: u32,
    crew: (u32, u32),
    // Their input stock (packaged food) now, kg: deliveries arrived.
    input_stock: f64,
}

fn census(core: &SimCore) -> Vec<Row> {
    let catalog = core.demand.runtime_catalog();
    let mut rows: Vec<Row> = Vec::new();
    for building in &core.allocator.buildings {
        let Some(profile) = catalog.profile_by_runtime_id(building.economy_profile_runtime_id)
        else {
            continue;
        };
        if profile.kind != EconomyProfileRuntimeKind::Store
            || building.broken
            || building.economy_broken
            || building.is_deserted
        {
            continue;
        }
        let index = match rows.iter().position(|row| row.profile == profile.id) {
            Some(index) => index,
            None => {
                rows.push(Row {
                    profile: profile.id.clone(),
                    standing: 0,
                    constructing: 0,
                    sales: 0.0,
                    workers: 0,
                    crew: (u32::MAX, 0),
                    input_stock: 0.0,
                });
                rows.len() - 1
            }
        };
        let row = &mut rows[index];
        if building.is_under_construction() {
            row.constructing += 1;
        } else {
            row.standing += 1;
            row.sales += f64::from(building.recent_household_sales_value);
            row.workers += building.worker_count;
            row.crew = (
                row.crew.0.min(building.worker_count),
                row.crew.1.max(building.worker_count),
            );
            row.input_stock += profile.inputs.first().map_or(0.0, |port| {
                f64::from(building.inventory_units(port.resource_runtime_id))
            });
        }
    }
    rows.sort_by(|a, b| a.profile.cmp(&b.profile));
    rows
}

#[test]
#[ignore = "builds a populated city; run in a release test build"]
fn kiosk_mix() {
    let residents = env_u32("METRUM_KIOSK_MIX_RESIDENTS", 10_000);
    let days = env_u32("METRUM_KIOSK_MIX_DAYS", 4);
    let mut city = PopulatedCity::build(residents);
    println!("kiosk_mix residents={residents}");
    let mut previous = census(&city.core);
    println!("day {} after build: {previous:?}", city.core.time.day_index);
    for _ in 0..days {
        for _ in 0..24 {
            city.advance_hour();
        }
        let now = census(&city.core);
        let sales: f64 = now.iter().map(|row| row.sales).sum();
        for row in &now {
            let before = previous
                .iter()
                .find(|old| old.profile == row.profile)
                .map_or(0, |old| old.standing + old.constructing);
            println!(
                "day {} {}: standing {} constructing {} (net {:+} on the day before), sales {:.0} \
                 ({:.1}% of household supplies), workers {} (a store {}-{}), input stock {:.0} kg",
                city.core.time.day_index,
                row.profile,
                row.standing,
                row.constructing,
                i64::from(row.standing + row.constructing) - i64::from(before),
                row.sales,
                if sales > 0.0 { 100.0 * row.sales / sales } else { 0.0 },
                row.workers,
                row.crew.0,
                row.crew.1,
                row.input_stock,
            );
        }
        let record = city.record();
        println!("day {} record: {record:?}", city.core.time.day_index);
        previous = now;
    }
}

// The starter town grows from an empty main street through the demand planner, where the store
// size rule decides (`ECON-32`): its daily store census.
//
// `METRUM_KIOSK_TOWN_DAYS=120 $TEST_BINARY
// nodes::sim::core::populated_city::kiosk_mix::starter_town_store_mix --exact --ignored --nocapture`
#[test]
#[ignore = "grows the starter town; run in a release test build"]
fn starter_town_store_mix() {
    use super::super::scenario::GrowthScenario;
    let days = env_u32("METRUM_KIOSK_TOWN_DAYS", 120);
    let mut town = GrowthScenario::starter_town();
    println!("starter_town_store_mix days={days}");
    let mut previous = String::new();
    for _ in 0..days {
        let record = town.run_days(1)[0];
        let rows = census(town.core());
        let sales: f64 = rows.iter().map(|row| row.sales).sum();
        let line = rows
            .iter()
            .map(|row| {
                format!(
                    "{} {}+{} ({:.0}% of sales, {} workers)",
                    row.profile,
                    row.standing,
                    row.constructing,
                    if sales > 0.0 { 100.0 * row.sales / sales } else { 0.0 },
                    row.workers,
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
        let stores: String = rows
            .iter()
            .map(|row| format!("{}{}", row.standing, row.constructing))
            .collect();
        if stores != previous || town.day().is_multiple_of(10) {
            println!(
                "day {} residents {}: {line}",
                town.day(),
                record.residents
            );
        }
        previous = stores;
    }
}
