// SPDX-License-Identifier: GPL-3.0-or-later

//! Car repairs on industrial land (`ECON-85`) in a growing town with service stations on
//! commercial land: both are service stores of one good, `car_services`, and share its customers.
//! See `docs/economy.md#a-service-store-on-industrial-land-econ-85`.

use super::service_town_cases::{residents_by_level, town};
use super::*;
use crate::nodes::sim::core::frame::EconomyObserver;
use crate::simulation::economy::agents::{ACTIVITY_SHOPPING, TRANSIT_IN_BUILDING};
use crate::simulation::economy::definitions::load_runtime_economy_catalog;
use crate::simulation::parcels::hash::fnv1a;
use crate::simulation::parcels::{frontage::LineValue, land_use::LandUse};
use std::collections::{BTreeMap, BTreeSet};

const STATION: &str = "service_station";
const REPAIR: &str = "car_repair_small";
// The test building's hall: the smallest industrial lot of the frozen pack.
const HALL: &str = "kuopio-test:building.industrial.machinery_factory_1";
const DAYS: u32 = 60;
// Units a day of either store at full crew.
const STORE_UNITS: f32 = 80.0;

// The town of the better homes' services after `warm` days, all of them buildable on its shop
// land; if `repairs`, also the repair's test building and a street of free industrial land at the
// main street's end, beside the last home street.
fn repair_town(repairs: bool, size: [usize; 3], warm: u32) -> GrowthScenario {
    let mut scenario = town(true, true, size, warm);
    if !repairs {
        return scenario;
    }
    let core = &mut scenario.core;
    let registry = &mut core.allocator.registry;
    let mut manifest = registry.get(HALL).unwrap().manifest.clone();
    manifest.asset_id = REPAIR.to_owned();
    manifest.building.as_mut().unwrap().economy_profile = Some(REPAIR.to_owned());
    registry.register("test", manifest, String::new());
    commit_road(core, (100.0, 0.0), (100.0, -900.0));
    for x in [88, 112] {
        let land = [-60, -850].map(|z| [x * 1000, z * 1000]);
        let done = core.zone_stretch(land[0], land[1], LineValue::Land(LandUse::IndustrialLow));
        assert!(matches!(done, Some(Ok(lines)) if lines > 0), "{x}: {done:?}");
    }
    scenario
}

// A store of car services by parcel and generation.
#[derive(Default)]
struct Store {
    repair: bool,
    industrial: bool,
    failed: bool,
    // Units claimed at the end of each day it stood open.
    claimed: Vec<f64>,
    workers: u32,
    cash: f32,
}

// The stores of car services, and the residents seen inside a repair on a visit.
struct Watch {
    profiles: [u16; 2],
    stores: BTreeMap<(u64, u32), Store>,
    visitors: BTreeSet<u64>,
    // The most stores open or under construction beyond the demand's own count and one more.
    most_stores: (usize, f32),
    over: Vec<String>,
}

impl EconomyObserver for Watch {
    fn hourly_economy(&mut self, core: &SimCore) {
        let a = &core.agents;
        for i in 0..a.len() {
            if a.activity[i] == ACTIVITY_SHOPPING
                && a.transit[i] == TRANSIT_IN_BUILDING
                && (core.allocator.buildings.get(a.current_building[i]))
                    .is_some_and(|b| b.economy_profile_runtime_id == self.profiles[1])
            {
                self.visitors.insert(a.handles.handle(i).to_bits());
            }
        }
    }
}

fn watch(scenario: &mut GrowthScenario, days: u32, print: bool) -> Watch {
    let catalog = load_runtime_economy_catalog().unwrap();
    let mut seen = Watch {
        profiles: [STATION, REPAIR].map(|id| catalog.profile_for_id(id).unwrap().runtime_id),
        stores: BTreeMap::new(),
        visitors: BTreeSet::new(),
        most_stores: (0, 0.0),
        over: Vec::new(),
    };
    for _ in 0..days {
        while scenario.core.step_frame_observed(FRAME_DT_S, &mut seen).daily_ticks == 0 {}
        let core = &scenario.core;
        let mut claimed = BTreeMap::<usize, f64>::new();
        core.households
            .job_funding
            .customers
            .visit_committed(|owner, _, _, units| *claimed.entry(owner).or_default() += units);
        let mut standing = BTreeSet::new();
        for (index, building) in core.allocator.buildings.iter().enumerate() {
            if !seen.profiles.contains(&building.economy_profile_runtime_id) {
                continue;
            }
            let key = (building.parcel_id.raw(), building.build_generation);
            let store = seen.stores.entry(key).or_default();
            store.repair = building.economy_profile_runtime_id == seen.profiles[1];
            store.industrial = building.zone_type == ZoneType::Industrial;
            store.workers = building.worker_count;
            store.cash = building.operating_budget;
            if !building.is_deserted {
                standing.insert(key);
            }
            if !building.is_under_construction() {
                store.claimed.push(claimed.get(&index).copied().unwrap_or(0.0));
            }
        }
        for (key, store) in &mut seen.stores {
            store.failed |= !standing.contains(key);
        }
        let residents = residents_by_level(core);
        let demand = (residents[1] + residents[2]) as f32 * 0.10;
        let day = core.time.day_index;
        if standing.len() > (demand / STORE_UNITS).ceil() as usize + 1 {
            seen.over.push(format!("day {day}: {} stores, {demand:.1} units", standing.len()));
        }
        if standing.len() > seen.most_stores.0 {
            seen.most_stores = (standing.len(), demand);
        }
        if print {
            eprintln!("day {day} residents by level {residents:?}, {demand:.1} units of demand");
            for store in seen.stores.values() {
                eprintln!(
                    "  {}: open {} days, {} workers, {:.1} units claimed, cash {:.0}{}",
                    if store.repair { REPAIR } else { STATION },
                    store.claimed.len(),
                    store.workers,
                    store.claimed.last().copied().unwrap_or(0.0),
                    store.cash,
                    if store.failed { ", failed" } else { "" }
                );
            }
        }
    }
    seen
}

// Runs `days` days: a digest of each day's record and every building's asset, crew and money.
fn digest(scenario: &mut GrowthScenario, days: u32) -> (GrowthDayRecord, u64) {
    let mut text = String::new();
    let mut last = None;
    for record in scenario.run_days(days) {
        text += &format!("{record:?}\n");
        last = Some(record);
    }
    for b in &scenario.core.allocator.buildings {
        text += &format!(
            "{} {} {} {} {} {:08x} {:08x}\n",
            b.parcel_id.raw(),
            b.build_generation,
            b.asset_id,
            b.worker_count,
            b.funded_job_capacity,
            b.operating_budget.to_bits(),
            b.revenue.to_bits()
        );
    }
    (last.unwrap(), fnv1a(text.as_bytes()))
}

#[test]
#[ignore = "manual ECON-85 report: the stores of car services, by the METRUM_TOWN_* knobs"]
fn repair_town_report() {
    let knob = |name: &str, default: u32| {
        std::env::var(format!("METRUM_TOWN_{name}")).map_or(default, |v| v.parse().unwrap())
    };
    let size = [("ROWS", 2), ("STREETS", 2), ("WORKS", 3)]
        .map(|(name, default)| knob(name, default) as usize);
    let repairs = knob("REPAIRS", 1) == 1;
    let mut scenario = repair_town(repairs, size, knob("WARM", 5));
    if knob("DIGEST", 0) == 1 {
        let (last, digest) = digest(&mut scenario, knob("DAYS", DAYS));
        eprintln!("DIGEST {digest:#018x} {last:?}");
        return;
    }
    let seen = watch(&mut scenario, knob("DAYS", DAYS), true);
    eprintln!(
        "VISITORS {} MOST {:?} OVER {:?}",
        seen.visitors.len(),
        seen.most_stores,
        seen.over
    );
}
