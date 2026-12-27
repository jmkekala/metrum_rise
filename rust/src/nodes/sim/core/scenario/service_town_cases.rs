// SPDX-License-Identifier: GPL-3.0-or-later

//! The services only better homes buy (`ECON-67`) in a growing town: a restaurant, a clinic, a
//! service station and a home goods store open once level 2 homes stand, never before.
//! See `docs/economy.md#services`.

use super::generated_industry_cases::FACTORIES;
use super::generated_shop_cases::force_on;
use super::*;
use crate::nodes::sim::core::frame::EconomyObserver;
use crate::nodes::sim::game_cli::scene_core;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::agents::{ACTIVITY_SHOPPING, ACTIVITY_WORK, TRANSIT_IN_BUILDING};
use crate::simulation::economy::definitions::load_runtime_economy_catalog;
use crate::simulation::economy::logistics::{Shipment, ShipmentEndpoint};
use crate::simulation::parcels::{frontage::LineValue, land_use::LandUse};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

const ROW_HOUSE: &str = "kuopio-test:building.residential.rowhouse_1";
// Each service's profile, the stock shop whose lot and doors its test building takes, and the
// density its land has.
const SERVICES: [(&str, &str, &str); 4] = [
    ("restaurant_small", "pharmacy_1", "medium"),
    ("clinic_small", "pharmacy_1", "medium"),
    ("service_station", "grocery_store_1", "low"),
    ("home_goods_store", "grocery_store_1", "low"),
];

// Registers a building of each service, and with `better_homes` a level 2 row house of no
// family, which waiting families fill (`ECON-52`).
fn register(core: &mut SimCore, services: bool, better_homes: bool) {
    let registry = &mut core.allocator.registry;
    if services {
        for (profile, shop, density) in SERVICES {
            let stock = format!("kuopio-test:building.commercial.{shop}");
            let mut manifest = registry.get(&stock).unwrap().manifest.clone();
            manifest.asset_id = profile.to_owned();
            let building = manifest.building.as_mut().unwrap();
            building.economy_profile = Some(profile.to_owned());
            building.density = Some(density.to_owned());
            registry.register("test", manifest, String::new());
        }
    }
    if better_homes {
        let mut manifest = registry.get(ROW_HOUSE).unwrap().manifest.clone();
        manifest.asset_id = "better_row_house".to_owned();
        manifest.asset_set = None;
        manifest.building.as_mut().unwrap().level = 2;
        registry.register("test", manifest, String::new());
    }
}

// Keep the original road through four home streets. Leave 200 m beyond the last junction.
pub(super) fn main_street_end(streets: usize) -> i32 {
    (300 * streets as i32 - 1100).max(100)
}

// `rows` sides of 16 full row houses, six homes each, on the south halves of `streets` streets
// along a main street from the border, `works` sides of factory land on two streets west of them,
// and `warm` days (none at 0) to fill the jobs; then the buildings `register` adds, shop land on the main
// street and free land for row houses on the streets' north halves.
pub(super) fn town(
    services: bool,
    better_homes: bool,
    size: [usize; 3],
    warm: u32,
) -> GrowthScenario {
    build_town(services, better_homes, size, warm, None)
}

// The repair town reserves the station's stretches to zone after industry starts building.
pub(super) fn build_town(
    services: bool,
    better_homes: bool,
    [rows, streets, works]: [usize; 3],
    warm: u32,
    mut later: Option<&mut Vec<[[i64; 2]; 2]>>,
) -> GrowthScenario {
    let zone = |from: [i32; 2], to: [i32; 2]| {
        json!({"op": "zone", "value": "industrial_low", "from": from, "to": to})
    };
    let homes_x: Vec<i32> = (0..streets as i32).map(|street| -1000 + 300 * street).collect();
    let mut ops = vec![json!({"op": "border", "at": [-2047, 0]}), json!("move_in")];
    let sides = [-1612, -1588, -1862, -1838]
        .into_iter()
        .flat_map(|x| [(x, 1), (x, -1)]);
    ops.extend(
        sides
            .take(works)
            .map(|(x, half)| zone([x, 60 * half], [x, 850 * half])),
    );
    if warm > 0 {
        ops.push(json!({"op": "run", "days": warm}));
    }
    let end = main_street_end(streets);
    let mut roads = vec![json!({"points": [[-2047, 0], [end, 0]]})];
    for x in homes_x.iter().copied().chain([-1600, -1850]) {
        roads.push(json!({"points": [[x, 0], [x, 900]]}));
        roads.push(json!({"points": [[x, 0], [x, -900]]}));
    }
    let lots: Vec<_> = (0..rows)
        .map(|row| {
            json!({"row": vec!["building.residential.rowhouse_1"; 16], "along": -340, "gap": 8,
                "side": if row % 2 == 0 { 1 } else { -1 }, "edge": 1 + row / 2 * 2})
        })
        .collect();
    let spec = json!({
        "v": 1,
        "world": {"size": 4096},
        "streets": roads,
        "packs": ["../godot/tests/mods/kuopio-test"],
        "lots": lots,
        "ops": ops,
    });
    let mut core = scene_core(&spec.to_string());
    register(&mut core, services, better_homes);
    let mut zone = |land_use, from: [i32; 2], to: [i32; 2]| {
        let mm = |at: [i32; 2]| at.map(|m| i64::from(m) * 1000);
        if land_use == LandUse::CommercialLow && let Some(sites) = &mut later {
            sites.push([mm(from), mm(to)]);
            return;
        }
        let done = core.zone_stretch(mm(from), mm(to), LineValue::Land(land_use));
        assert!(matches!(done, Some(Ok(lines)) if lines > 0), "{land_use:?} {from:?}: {done:?}");
    };
    for z in [-12, 12] {
        zone(LandUse::CommercialLow, [-1540, z], [-1300, z]);
    }
    for &x in &homes_x {
        for z in [-12, 12] {
            zone(LandUse::CommercialLow, [x - 260, z], [x - 160, z]);
            zone(LandUse::CommercialMedium, [x - 140, z], [x - 40, z]);
        }
        for side in [-12, 12] {
            zone(LandUse::ResidentialMedium, [x + side, -850], [x + side, -90]);
        }
    }
    GrowthScenario {
        core,
        departures: 0,
    }
}

// One of the services' stores: its kind, the day it opened, whether it went bankrupt or was
// removed, and a row per day it stood open.
#[derive(Default)]
struct Store {
    kind: usize,
    opened: Option<u32>,
    failed: bool,
    days: Vec<StoreDay>,
}

struct StoreDay {
    cash: f32,
    // Its stock and its goods paid for and on the way, at what they cost without the carrier.
    goods: f64,
    revenue: f32,
    workers: u32,
    funded_jobs: u32,
    // Units a day the census claimed for it.
    claimed: f64,
}

impl Store {
    // Mean change a day of its cash and goods from its open day `from` to the last: goods bought
    // are no loss (`ECON-81`).
    fn earned_a_day(&self, from: usize) -> f64 {
        let last = self.days.len() - 1;
        assert!(last > from, "open for {} days, none after day {from}", self.days.len());
        let worth = |day: &StoreDay| f64::from(day.cash) + day.goods;
        (worth(&self.days[last]) - worth(&self.days[from])) / (last - from) as f64
    }
}

// What every business has bought, by parcel and generation and by resource: the price without the
// carrier and the kilograms.
#[derive(Default)]
struct Purchases(BTreeMap<(u64, u32), BTreeMap<u16, [f64; 2]>>);

impl EconomyObserver for Purchases {
    fn freight_delivered(&mut self, shipment: &Shipment, allocator: &BuildingAllocator) {
        if let ShipmentEndpoint::Building(buyer) = shipment.destination {
            let building = &allocator.buildings[buyer];
            let key = (building.parcel_id.raw(), building.build_generation);
            let bought = self.0.entry(key).or_default();
            let sum = bought.entry(shipment.resource_runtime_id).or_default();
            sum[0] += f64::from(shipment.total_cost - shipment.freight_cost);
            sum[1] += f64::from(shipment.amount);
        }
    }
}

// What `watch` saw: every store of the four services by parcel and generation; how many families
// left level 2, and at how many midnights a level 2 family stood below its stay rule.
#[derive(Default)]
struct Watched {
    stores: BTreeMap<(u64, u32), Store>,
    left_level_2: usize,
    stay_failures: usize,
}

pub(super) fn residents_by_level(core: &SimCore) -> [u32; 3] {
    let mut residents = [0; 3];
    for family in &core.households.households {
        if let Some(home) = core.allocator.buildings.get(family.home_building_id) {
            residents[usize::from(home.level) - 1] += u32::from(family.member_count);
        }
    }
    residents
}

// The residents indoors who have nothing to do where they are (`PARK-54`): not at home, at work,
// set to leave or on an errand. An errand is none when they stood there on it a day before, which
// `errands`, kept from day to day, holds; so does a workplace whose worker changed jobs or lost
// its own in the frame looked at, which it leaves in the next.
fn idle_elsewhere(core: &SimCore, errands: &mut BTreeSet<(u64, usize)>) -> Vec<String> {
    let a = &core.agents;
    let before = std::mem::take(errands);
    (0..a.len())
        .filter(|&i| {
            let here = a.current_building[i];
            let away = a.household_id[i] != usize::MAX
                && a.pending_household_size[i] == 0
                && a.transit[i] == TRANSIT_IN_BUILDING
                && a.home_building[i] != usize::MAX
                && here != a.home_building[i]
                && here != a.work_building[i]
                && a.planned_target_building[i] == usize::MAX;
            let stay = (a.handles.handle(i).to_bits(), here);
            let errand = away
                && matches!(a.activity[i], ACTIVITY_SHOPPING | ACTIVITY_WORK)
                && errands.insert(stay);
            away && (!errand || before.contains(&stay))
        })
        .map(|i| {
            format!(
                "agent {i} in {} of home {} work {}",
                a.current_building[i], a.home_building[i], a.work_building[i]
            )
        })
        .collect()
}

// Runs the town `days` days, a row a day of the services' stores and the level 2 families; the
// report's lines with `print`. Nobody is ever left idle in a building it has nothing to do in.
fn watch(scenario: &mut GrowthScenario, days: u32, print: bool) -> Watched {
    let catalog = load_runtime_economy_catalog().unwrap();
    let profiles = SERVICES.map(|(id, ..)| catalog.profile_for_id(id).unwrap());
    let mut seen = Watched::default();
    let mut better_off = Vec::new();
    let mut errands = BTreeSet::new();
    let mut purchases = Purchases::default();
    let mut on_the_way = Vec::new();
    for _ in 0..days {
        while scenario.core.step_frame_observed(FRAME_DT_S, &mut purchases).daily_ticks == 0 {}
        let record = scenario.record();
        let core = &scenario.core;
        let idle = idle_elsewhere(core, &mut errands);
        assert!(idle.is_empty(), "day {}: {idle:?}", record.day);
        let mut claimed = BTreeMap::<usize, f64>::new();
        core.households
            .job_funding
            .customers
            .visit_committed(|owner, _, _, units| *claimed.entry(owner).or_default() += units);
        on_the_way.resize(core.allocator.buildings.len(), 0.0);
        core.logistics.write_freight_working_capital(&mut on_the_way);
        let mut standing = BTreeMap::new();
        for (index, building) in core.allocator.buildings.iter().enumerate() {
            let Some(kind) = (profiles.iter())
                .position(|p| p.runtime_id == building.economy_profile_runtime_id)
            else {
                continue;
            };
            let key = (building.parcel_id.raw(), building.build_generation);
            let store = seen.stores.entry(key).or_default();
            store.kind = kind;
            standing.insert(key, building.is_deserted);
            if !building.is_under_construction() {
                store.opened.get_or_insert(record.day);
                let stock = purchases.0.get(&key).into_iter().flatten();
                let stock = stock.map(|(&good, [price, kg])| {
                    f64::from(building.inventory_units(good)) * price / kg
                });
                store.days.push(StoreDay {
                    cash: building.operating_budget,
                    goods: on_the_way[index] + stock.sum::<f64>(),
                    revenue: building.revenue,
                    workers: building.worker_count,
                    funded_jobs: building.funded_job_capacity,
                    claimed: claimed.get(&index).copied().unwrap_or(0.0),
                });
            }
        }
        for (key, store) in &mut seen.stores {
            store.failed |= standing.get(key).is_none_or(|&deserted| deserted);
        }
        let mut now = Vec::new();
        for (id, family) in core.households.households.iter().enumerate() {
            let home = core.allocator.buildings.get(family.home_building_id);
            if family.member_count > 0 && home.is_some_and(|home| home.level >= 2) {
                seen.stay_failures += usize::from(family.stay_failure_days > 0);
                now.push(core.households.handles.handle(id).to_bits());
            }
        }
        now.sort_unstable();
        seen.left_level_2 += (better_off.iter())
            .filter(|id| now.binary_search(id).is_err())
            .count();
        better_off = now;
        if print {
            eprintln!(
                "day {} residents by level {:?} employed {} of {} jobs, left level 2: {}, stay failures {}",
                record.day,
                residents_by_level(core),
                record.employed,
                record.jobs,
                seen.left_level_2,
                seen.stay_failures
            );
            for store in seen.stores.values() {
                let Some(day) = store.days.last() else {
                    continue;
                };
                eprintln!(
                    "  {} open since {:?}: {} workers of {} funded jobs, {:.1} units claimed, cash {:.0}, goods {:.0}, sales {:.0}{}",
                    SERVICES[store.kind].0,
                    store.opened,
                    day.workers,
                    day.funded_jobs,
                    day.claimed,
                    day.cash,
                    day.goods,
                    day.revenue,
                    if store.failed { ", failed" } else { "" }
                );
            }
        }
    }
    seen
}

// Families that could pay for a level 2 home, in a town that has none, buy none of the four
// services: no store of one is even started, with shop land and its assets there.
#[test]
fn a_town_of_first_level_homes_opens_no_store_of_the_better_homes_services() {
    let mut scenario = town(true, false, [1, 1, 2], 1);
    let seen = watch(&mut scenario, 8, false);
    assert!(seen.stores.is_empty());
    let core = &scenario.core;
    let [_, now] = (core.demand).home_level_counts_for_test(
        &core.allocator,
        &core.households,
        &core.fiscal_policy,
    );
    assert!(now.waiting[0] > 50, "families pass level 2's test: {now:?}");
    assert!(
        (core.allocator.buildings.iter())
            .any(|shop| shop.zone_type == ZoneType::Commercial && shop.funded_job_capacity > 0),
        "the shops' land serves the goods every home buys"
    );
}

// Families move up into new level 2 homes (`ECON-52`) and one store of each service opens on
// them, staffed and earning more than it costs; no family leaves level 2 for what they charge.
#[test]
fn better_homes_open_one_paying_store_of_each_of_their_services() {
    let mut scenario = town(true, true, [2, 2, 3], 1);
    let seen = watch(&mut scenario, 12, false);
    let residents = residents_by_level(&scenario.core);
    let mut kinds: Vec<usize> = seen.stores.values().map(|store| store.kind).collect();
    kinds.sort_unstable();
    assert_eq!(kinds, [0, 1, 2, 3], "{residents:?}");
    for store in seen.stores.values() {
        let name = SERVICES[store.kind].0;
        let day = store.days.last().expect(name);
        assert!(!store.failed && day.workers > 0, "{name}, {residents:?}");
        assert!(store.earned_a_day(3) > 0.0, "{name} loses money, {residents:?}");
    }
    assert_eq!((seen.left_level_2, seen.stay_failures), (0, 0));
}

// `ECON-70`: while the better homes fill in a day the restaurant in the pipeline holds only what one
// contest round quotes. The rest is no customers for a second one, which the next census would
// leave without any: today's proof wants half its volume beside the first. Without that a second
// restaurant opens here and has no customer; with goods to pay for (`ECON-81`) a town of one row
// of homes opens only one either way, and its home goods store a day later than the others.
#[test]
fn a_store_in_the_pipeline_leaves_no_customers_for_a_second_one() {
    let mut scenario = town(true, true, [2, 1, 2], 5);
    let seen = watch(&mut scenario, 2, false);
    let mut open: Vec<(usize, f64)> = (seen.stores.values())
        .filter_map(|store| Some((store.kind, store.days.last()?.claimed)))
        .collect();
    open.sort_unstable_by_key(|&(kind, _)| kind);
    let kinds: Vec<usize> = open.iter().map(|&(kind, _)| kind).collect();
    assert_eq!(kinds, [0, 1, 2, 3], "{open:?}");
    assert!(open.iter().all(|&(_, claimed)| claimed > 0.0), "{open:?}");
}

// The shops that need goods (`ECON-81`) and the office that uses paper, and the one that uses none.
const SHOPS: [&str; 5] =
    ["restaurant_small", "service_station", "office_small", "home_goods_store", "clinic_small"];
const PAPER_MILL: &str = "kuopio-test:building.industrial.paper_mill_1";
const FURNITURE_FACTORY: &str = "kuopio-test:building.industrial.furniture_factory_1";
const ELECTRONICS_PLANT: &str = "kuopio-test:building.industrial.electronics_plant_1";

// One shop's books by parcel and generation: kilograms delivered from a building of the city
// and from outside, its deliveries, and its cash at each closed day.
#[derive(Default)]
struct Trade {
    profile: usize,
    local: f32,
    imported: f32,
    deliveries: u32,
    cash: Vec<f32>,
    sales: f32,
    stock: f32,
    failed: bool,
}

#[derive(Default)]
struct Trades(BTreeMap<(u64, u32), Trade>);

impl Trades {
    // The books of building `index` if its profile is one of `SHOPS`.
    fn of(&mut self, allocator: &BuildingAllocator, index: usize) -> Option<&mut Trade> {
        let catalog = load_runtime_economy_catalog().unwrap();
        let building = &allocator.buildings[index];
        let profile = SHOPS.into_iter().enumerate().find(|(_, id)| {
            catalog.profile_for_id(id).unwrap().runtime_id == building.economy_profile_runtime_id
        })?;
        let trade = (self.0.entry((building.parcel_id.raw(), building.build_generation))).or_default();
        trade.profile = profile.0;
        Some(trade)
    }
}

impl EconomyObserver for Trades {
    fn freight_delivered(&mut self, shipment: &Shipment, allocator: &BuildingAllocator) {
        let ShipmentEndpoint::Building(index) = shipment.destination else {
            return;
        };
        let local = shipment.source.building_id().is_some();
        if let Some(trade) = self.of(allocator, index) {
            trade.deliveries += 1;
            *(if local { &mut trade.local } else { &mut trade.imported }) += shipment.amount;
        }
    }

    fn building_day_closed(&mut self, core: &SimCore, index: usize) {
        let building = &core.allocator.buildings[index];
        if building.is_under_construction() {
            return;
        }
        if let Some(trade) = self.of(&core.allocator, index) {
            trade.cash.push(building.operating_budget);
            trade.sales = building.revenue;
            trade.stock = building.resource_inventory.iter().sum();
            trade.failed |= building.is_deserted;
        }
    }
}

// `ECON-81`: with the five factories of their goods in the town the restaurant, the home goods
// store, the service station and the office buy nine tenths of their goods from them, and every
// shop with customers earns more than its costs from its tenth open day.
#[test]
fn shops_that_need_goods_buy_them_from_the_town_and_pay_their_way() {
    // No warm day: growth would fill the industrial land before the factories stand.
    let mut scenario = town(true, true, [2, 2, 3], 0);
    let factories = [FACTORIES[1], FACTORIES[0], PAPER_MILL, FURNITURE_FACTORY, ELECTRONICS_PLANT];
    for asset in factories {
        force_on(&mut scenario.core, asset, LandUse::IndustrialLow);
    }
    let time = &mut scenario.core.time;
    time.speed_multiplier = SIMULATION_SPEED_STEPS[SIMULATION_SPEED_STEPS.len() - 1];
    let mut trades = Trades::default();
    let first_day = scenario.core.time.day_index;
    while scenario.core.time.day_index < first_day + 25 {
        scenario.core.step_frame_observed(FRAME_DT_S, &mut trades);
    }
    let mut seen = [0; 5];
    let (mut local, mut imported) = (0.0, 0.0);
    for (parcel, trade) in &trades.0 {
        let days = trade.cash.len();
        let name = SHOPS[trade.profile];
        let earned = if days > 11 {
            (trade.cash[days - 1] - trade.cash[10]) / (days - 11) as f32
        } else {
            0.0
        };
        let used = trade.local + trade.imported - trade.stock;
        eprintln!(
            "SHOP {name} {parcel:?}: {days} days, sales {:.0}, {used:.1} kg used, {:.1} kg local, {:.1} kg imported, {} deliveries, {earned:.1} a day from day 10, cash {:?}, failed {}",
            trade.sales,
            trade.local,
            trade.imported,
            trade.deliveries,
            trade.cash.last(),
            trade.failed
        );
        local += trade.local;
        imported += trade.imported;
        assert!(!trade.failed, "{name} went bankrupt");
        if trade.sales > 0.0 {
            seen[trade.profile] += 1;
            assert!(days > 11 && earned > 0.0, "{name} loses {earned:.1} a day");
        }
    }
    eprintln!("SHOPS by kind {seen:?}, {local:.1} kg local of {:.1}", local + imported);
    assert!(seen.iter().all(|&shops| shops > 0), "{seen:?}");
    assert!(local >= 0.9 * (local + imported), "{local} of {} kg local", local + imported);
}

#[test]
#[ignore = "manual ECON-67 report: the four services over 60 days, by the METRUM_TOWN_* knobs"]
fn better_homes_services_report() {
    let knob = |name: &str, default: u32| {
        std::env::var(format!("METRUM_TOWN_{name}")).map_or(default, |v| v.parse().unwrap())
    };
    let size = [("ROWS", 1), ("STREETS", 1), ("WORKS", 2)]
        .map(|(name, default)| knob(name, default) as usize);
    let mut scenario = town(
        knob("SERVICES", 1) == 1,
        knob("BETTER", 1) == 1,
        size,
        knob("WARM", 5),
    );
    let seen = watch(&mut scenario, knob("DAYS", 60), true);
    for store in seen.stores.values().filter(|store| store.days.len() > 11) {
        eprintln!(
            "{} open since {:?}: cash and goods a day after 10 days {:.1}",
            SERVICES[store.kind].0,
            store.opened,
            store.earned_a_day(10)
        );
    }
}
