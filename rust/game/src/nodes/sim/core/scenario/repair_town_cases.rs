// SPDX-License-Identifier: GPL-3.0-or-later

//! Car repairs on industrial land (`ECON-85`) in a growing town with service stations on
//! commercial land: both are service stores of one good, `car_services`, and share its customers.
//! See `docs/economy.md#a-service-store-on-industrial-land-econ-85`.

use super::service_town_fixtures::{build_town, main_street_end, residents_by_level, serve, town};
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
const DAYS: u32 = 30;
// Units a day of either store at full crew.
const STORE_UNITS: f32 = 80.0;

// Register both twins before growth. Hold back low-density shop land until the first repair
// starts, since the commercial slot would otherwise offer the first customers to a station. A visit
// goes to the quickest store, so the repair's street lies beside the last home street and no
// station land does: some homes are nearer to either.
fn repair_town(size: [usize; 3], warm: u32, later: &mut Vec<[[i64; 2]; 2]>) -> GrowthScenario {
    let mut scenario = build_town(true, true, size, warm, Some(later));
    serve(&mut scenario.core);
    let core = &mut scenario.core;
    let registry = &mut core.allocator.registry;
    let mut manifest = registry.get(HALL).unwrap().manifest.clone();
    manifest.asset_id = REPAIR.to_owned();
    manifest.building.as_mut().unwrap().economy_profile = Some(REPAIR.to_owned());
    registry.register("test", manifest, String::new());
    // Let the first level-two families move in before factories can fill the new street.
    scenario.run_days(1);
    let core = &mut scenario.core;
    let end = i64::from(main_street_end(size[1]));
    later.retain(|[_, to]| to[0] < (end - 400) * 1000);
    commit_road(core, (end as f32, 0.0), (end as f32, -900.0));
    for x in [end - 12, end + 12] {
        let land = [-60, -300].map(|z| [x * 1000, z * 1000]);
        let done = core.zone_stretch(land[0], land[1], LineValue::Land(LandUse::IndustrialLow));
        assert!(matches!(done, Some(Ok(lines)) if lines > 0), "{x}: {done:?}");
    }
    scenario
}

// A store of car services by parcel and generation.
#[derive(Default)]
struct Store {
    repair: bool,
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
    visitors: [BTreeSet<u64>; 2],
    // Peak count including construction, and demand when first reached.
    most_stores: (usize, f32),
    over: Vec<String>,
}

impl EconomyObserver for Watch {
    fn buildings_changed(&mut self, core: &SimCore) {
        self.standing(core);
    }

    fn hourly_economy(&mut self, core: &SimCore) {
        self.standing(core);
    }
}

impl Watch {
    // Check between midnights too, including a site as soon as construction starts.
    fn standing(&mut self, core: &SimCore) {
        let mut standing = BTreeSet::new();
        for b in &core.allocator.buildings {
            if !self.profiles.contains(&b.economy_profile_runtime_id) {
                continue;
            }
            let key = (b.parcel_id.raw(), b.build_generation);
            let store = self.stores.entry(key).or_default();
            store.repair = b.economy_profile_runtime_id == self.profiles[1];
            let zone = if store.repair { ZoneType::Industrial } else { ZoneType::Commercial };
            assert_eq!(b.zone_type, zone);
            if !b.is_deserted {
                standing.insert(key);
            }
        }
        for (key, store) in &mut self.stores {
            store.failed |= !standing.contains(key);
        }
        let residents = residents_by_level(core);
        let demand = (residents[1] + residents[2]) as f32 * 0.10;
        let count = standing.len();
        if count > (demand / STORE_UNITS).ceil() as usize + 1 {
            let day = core.time.day_index;
            self.over.push(format!("day {day}: {count} stores, {demand:.1} units"));
        }
        if count > self.most_stores.0 {
            self.most_stores = (count, demand);
        }
    }

    // A visit can begin and end between hourly samples. Count distinct residents actually
    // inside either shop, excluding freight carriers, which share the shopping activity.
    fn visits(&mut self, core: &SimCore) {
        let a = &core.agents;
        for i in 0..a.len() {
            if a.activity[i] == ACTIVITY_SHOPPING
                && a.transit[i] == TRANSIT_IN_BUILDING
                && a.household_id[i] != usize::MAX
                && a.freight_shipment_id[i] == u64::MAX
                && let Some(b) = core.allocator.buildings.get(a.current_building[i])
                && let Some(kind) = self.profiles.iter().position(|&id| id == b.economy_profile_runtime_id)
            {
                self.visitors[kind].insert(a.handles.handle(i).to_bits());
            }
        }
    }
}

fn watch(scenario: &mut GrowthScenario, mut later: Vec<[[i64; 2]; 2]>, days: u32, print: bool) -> Watch {
    let catalog = load_runtime_economy_catalog().unwrap();
    let mut seen = Watch {
        profiles: [STATION, REPAIR].map(|id| catalog.profile_for_id(id).unwrap().runtime_id),
        stores: BTreeMap::new(),
        visitors: Default::default(),
        most_stores: (0, 0.0),
        over: Vec::new(),
    };
    for _ in 0..days {
        loop {
            let frame = scenario.core.step_frame_observed(FRAME_DT_S, &mut seen);
            seen.visits(&scenario.core);
            if frame.daily_ticks > 0 {
                break;
            }
        }
        let core = &scenario.core;
        let mut claimed = BTreeMap::<usize, f64>::new();
        core.households
            .job_funding
            .customers
            .visit_committed(|owner, _, _, units| *claimed.entry(owner).or_default() += units);
        seen.standing(core);
        for (index, building) in core.allocator.buildings.iter().enumerate() {
            if !seen.profiles.contains(&building.economy_profile_runtime_id) {
                continue;
            }
            let key = (building.parcel_id.raw(), building.build_generation);
            let store = seen.stores.get_mut(&key).unwrap();
            store.workers = building.worker_count;
            store.cash = building.operating_budget;
            if !building.is_under_construction() {
                store.claimed.push(claimed.get(&index).copied().unwrap_or(0.0));
            }
        }
        if print {
            let residents = residents_by_level(core);
            let demand = (residents[1] + residents[2]) as f32 * 0.10;
            let day = core.time.day_index;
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
        if !later.is_empty() && seen.stores.values().any(|store| store.repair) {
            for [from, to] in later.drain(..) {
                let done = scenario.core.zone_stretch(from, to, LineValue::Land(LandUse::CommercialLow));
                assert!(matches!(done, Some(Ok(lines)) if lines > 0), "{from:?}: {done:?}");
            }
        }
    }
    seen
}

// Runs `days` days: a digest of each day's record and every building's asset, crew and money.
fn digest(scenario: &mut GrowthScenario, days: u32) -> (GrowthDayRecord, u64) {
    let records = scenario.run_days(days);
    digest_records(scenario, records)
}

fn digest_records(scenario: &GrowthScenario, records: Vec<GrowthDayRecord>) -> (GrowthDayRecord, u64) {
    let mut text = String::new();
    let mut last = None;
    for record in records {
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

// No repair twin or extra industrial street. The station now receives only drivers (ECON-85).
// Before that change: 0x7735_5901_b052_ce6f, 56 station visits. Now 32, with the same
// 82 local, 277 import and 289 export deliveries and no bankruptcies in either run.
// Commuters leaving by their own way's time (ROAD-154) moved it from 0xe047_e0e9_29b5_7f9d: 44
// visits, 77 local, 277 import and 290 export deliveries, no bankruptcies.
// A school, a churchyard and a waste station, with which nearly no family is unhappy (CIV-03), moved
// it from 0x7e77_8556_3723_25aa: 39 visits, 81 local, 277 import and 289 export deliveries, no
// bankruptcies.
// Garbage trucks that no longer stand for good behind or before a car (TRAFFIC-59) moved it from
// 0x57d0_dfff_e602_954d: on day 14, 374 households with 757 residents, 616 at work, before 372 with
// 748 and 620; 645 jobs and 130 buildings both times.
// Garbage trucks that drive as carriers and stop at the kerb (TRAFFIC-61) moved it from
// 0x2079_c4b5_9881_5133: on day 14, 374 households with 755 residents, 618 at work, before 757 and
// 616; 645 jobs and 130 buildings both times.
// Four garbage trucks instead of two (TRAFFIC-58) moved it from 0xadc7_1c4c_e64e_9f47: the same until
// midnight of day 4, on whose day bins first wait for a third truck; on day 14, 380 households with 777
// residents, 618 at work, before 374, 755 and 618; 645 jobs and 130 buildings both times.
// Trucks that go to the nearest due bins first (TRAFFIC-65) moved it from 0x30e5_ebd0_87a6_d368: the
// same until midnight of day 3, after which the first bins are emptied, in another order; on day 14, 381
// households with 760 residents, 620 at work, before 380, 777 and 618; 645 jobs and 130 buildings both times.
// Dirty streets (CIV-10), as the town has no street depot, moved it from 0x1580_e68b_0566_b2eb, which it
// keeps with the cause at 0 points: on day 14, 378 households with 755 residents, 619 at work, before 381,
// 760 and 620; 645 jobs and 130 buildings both times.
// Illness (CIV-04) moved it from 0x9464_58e1_70c5_efe1, which it keeps when nobody falls ill: the same
// until midnight of day 3, after which the first two residents fall ill; on day 14, 382 households with 768
// residents, 620 at work, before 378, 755 and 619; 645 jobs and 130 buildings both times.
// Ill workers who make nothing (CIV-04) moved it from 0x1620_3533_0971_3e65, which it keeps when they
// do: the same families, residents, workers and treasury until midnight of day 5, but the stores and
// works make 0.1 % less on day 4, with two of 596 workers ill; on day 14, 379 households with 760
// residents, 620 at work, before 382, 768 and 620; 645 jobs and 130 buildings both times.
// A hospital beside the school (CIV-04) moved it from 0x2c9f_0397_ef85_703d, which it keeps without one.
// Standing, with no bed given, it moves the first day's record: 434 residents, 418 at work and 115
// buildings before 433, 420 and 114. Its patients move day 5's first, with 589 at work for 588. On day
// 14, 378 households with 756 residents, 622 at work, before 379, 760 and 620; 645 jobs both times, and a
// treasury 2,238 lower.
#[test]
fn commercial_town_keeps_its_growth_record_without_repairs() {
    let mut scenario = town(true, true, [2, 2, 3], 1);
    serve(&mut scenario.core);
    let (last, digest) = digest(&mut scenario, 12);
    assert_eq!(digest, 0xc9f0_127b_2533_6a60, "{last:?}");
}

#[test]
fn repair_and_station_share_the_towns_car_services() {
    let mut later = Vec::new();
    let mut scenario = repair_town([8, 7, 8], 5, &mut later);
    let seen = watch(&mut scenario, later, DAYS, false);
    let mut open = [0; 2];
    let mut empty = 0;
    let mut closed = 0;
    for store in seen.stores.values() {
        let kind = usize::from(store.repair);
        open[kind] += store.claimed.len();
        empty += store.claimed.iter().skip(10).filter(|&&units| units <= 0.0).count();
        closed += usize::from(store.failed);
    }
    let visitors = seen.visitors.each_ref().map(BTreeSet::len);
    eprintln!(
        "Station and repair over {DAYS} days: peak {:?}, excess {}, open days {open:?}, empty after ten {empty}, closed {closed}, visitors {visitors:?}",
        seen.most_stores, seen.over.len()
    );
    assert!(seen.over.is_empty(), "{:?}", seen.over);
    assert_eq!(closed, 0);
    assert!(open.iter().all(|&days| days > 10), "open days {open:?}");
    assert_eq!(empty, 0);
    assert!(visitors[1] > 0, "no resident arrived at a repair");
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
    let warm = knob("WARM", 5);
    let mut later = Vec::new();
    let mut scenario = if repairs {
        repair_town(size, warm, &mut later)
    } else {
        let mut scenario = town(true, true, size, warm);
        serve(&mut scenario.core);
        scenario
    };
    if knob("DIGEST", 0) == 1 {
        // Alongside the recorded product, report cumulative deliveries, failures and distinct
        // visits (resident and start of the outward trip) so a changed day can be traced.
        let catalog = load_runtime_economy_catalog().unwrap();
        let profiles = [STATION, REPAIR].map(|id| catalog.profile_for_id(id).unwrap().runtime_id);
        let mut visits = [BTreeSet::new(), BTreeSet::new()];
        let mut report = GrowthReport::new(&scenario.core);
        for _ in 0..knob("DAYS", DAYS) {
            loop {
                let core = &mut scenario.core;
                let frame = core.step_frame_observed(FRAME_DT_S, &mut report);
                let a = &core.agents;
                for i in 0..a.len() {
                    if a.activity[i] == ACTIVITY_SHOPPING
                        && a.transit[i] == TRANSIT_IN_BUILDING
                        && a.household_id[i] != usize::MAX
                        && a.freight_shipment_id[i] == u64::MAX
                        && let Some(b) = core.allocator.buildings.get(a.current_building[i])
                        && let Some(kind) = profiles.iter().position(|&id| id == b.economy_profile_runtime_id)
                    {
                        visits[kind].insert((a.handles.handle(i).to_bits(), a.journey_start_time[i].to_bits()));
                    }
                }
                if frame.daily_ticks > 0 {
                    break;
                }
            }
            let record = scenario.record();
            report.days.push(record);
            let mut totals = [0; 4];
            for profile in catalog.all_profiles() {
                let flow = report.business_cash_flow(&profile.id, report.days.len());
                totals[0] += flow.local_deliveries;
                totals[1] += flow.import_deliveries;
                totals[2] += flow.export_deliveries;
                totals[3] += flow.bankruptcies;
            }
            eprintln!("{record:?} local/import/export/bankrupt {totals:?} station/repair visits {:?}",
                visits.each_ref().map(BTreeSet::len));
        }
        let (last, digest) = digest_records(&scenario, report.days);
        eprintln!("DIGEST {digest:#018x} {last:?}");
        return;
    }
    let seen = watch(&mut scenario, later, knob("DAYS", DAYS), true);
    eprintln!(
        "VISITORS {:?} MOST {:?} OVER {:?}",
        seen.visitors.each_ref().map(BTreeSet::len),
        seen.most_stores,
        seen.over
    );
}
