// SPDX-License-Identifier: GPL-3.0-or-later

//! The stores contest rounds open (`ECON-36`, `ECON-49`) in the two-district scene: each fills
//! half its volume, the next census funds them, and a queued one survives a reload.

use super::*;
use crate::nodes::sim::game_cli::scene_core;
use crate::simulation::economy::definitions::{
    TestEconomy, load_runtime_economy_catalog, load_runtime_economy_tuning, stand_on_test_economy,
};
use crate::simulation::economy::hiring::JobFunding;
use serde_json::{Value, json};

// A row of `count` homes of one kind, `gap` metres apart, on `side` of street `edge` from
// `along`.
fn homes(kind: &str, gap: i32, count: usize, side: i32, along: i32, edge: usize) -> Value {
    json!({"row": vec![format!("building.residential.{kind}"); count], "side": side,
        "along": along, "gap": gap, "edge": edge})
}

// Two districts 2.5 km apart on one road from a border: A (14 homes stand) and B (the rows `far`),
// jobs on the first `industry` of three industrial frontages, every home full. A's shops are
// zoned on day 7, on the main street's sides `shops` (-12, the side of A's homes, which the shops
// replace; 12, the free side), and serve both districts; `ops` follow, on day 11.
fn two_districts(far: &[Value], industry: usize, shops: &[i32], ops: &[Value]) -> GrowthScenario {
    let street = |from: [i32; 2], to: [i32; 2]| json!({"points": [from, to]});
    let mut lots = vec![homes("house_1", 0, 15, 1, -190, 1)];
    lots.extend_from_slice(far);
    let frontages = [
        zone("industrial_low", [-1950, 12], [-1450, 12]),
        zone("industrial_low", [-1950, -12], [-1450, -12]),
        zone("industrial_low", [-1412, -850], [-1412, -60]),
    ];
    let mut all_ops = vec![json!({"op": "border", "at": [-2047, 0]}), json!("move_in")];
    all_ops.extend_from_slice(&frontages[..industry]);
    all_ops.push(json!({"op": "run", "days": 6}));
    all_ops.extend(shops.iter().map(|&z| zone("commercial_low", [-1380, z], [-1020, z])));
    all_ops.push(json!({"op": "run", "days": 4}));
    all_ops.extend_from_slice(ops);
    let spec = json!({
        "v": 1,
        "world": {"size": 4096},
        "streets": [
            street([-2047, 0], [-1400, 0]),
            street([-1400, 0], [-1000, 0]),
            street([-1000, 0], [900, 0]),
            street([900, 0], [1700, 0]),
            street([1700, 0], [1700, 700]),
            street([-1400, 0], [-1400, -900]),
            street([-1400, 0], [-1400, 900]),
        ],
        "packs": ["../godot/tests/mods/kuopio-test"],
        "lots": lots,
        "ops": all_ops,
    });
    GrowthScenario {
        core: scene_core(&spec.to_string()),
        departures: 0,
    }
}

fn zone(value: &str, from: [i32; 2], to: [i32; 2]) -> Value {
    json!({"op": "zone", "value": value, "from": from, "to": to})
}

// The industrial frontages beside the small district. The planner opens a shop only with workers no
// workplace has claimed, and the factories open first: on all three frontages four food and six
// machinery factories (192 jobs, `ECON-44`) hire every one of the scene's 188 adults and no shop
// opens in A or B. One frontage of 500 m holds at most six factories of at most 24, 144 jobs, and
// leaves the 40 workers of A's three shops and B's grocery at full crews.
const SMALL_TOWN_INDUSTRY: usize = 1;

// B's 80 homes: fewer residents than half a pharmacy's or a barber's customers.
fn small_district() -> [Value; 3] {
    [
        homes("house_1", 0, 30, 1, -350, 3),
        homes("house_1", 0, 25, -1, -350, 3),
        homes("house_1", 0, 25, 1, -300, 4),
    ]
}

// B with 47 row houses, 564 residents on day 11: more residents than half a pharmacy's customers,
// fewer than a whole one's.
fn large_district() -> [Value; 4] {
    [
        homes("rowhouse_1", 8, 9, 1, -350, 3),
        homes("rowhouse_1", 8, 14, -1, -350, 3),
        homes("rowhouse_1", 8, 12, 1, -300, 4),
        homes("rowhouse_1", 8, 12, -1, -300, 4),
    ]
}

// The scene with commercial land zoned in B, whose households A's stores hold: the contest
// rounds open there each store whose half they fill.
fn far_district_with_land(far: &[Value], industry: usize, shops: &[i32]) -> GrowthScenario {
    two_districts(far, industry, shops, &[zone("commercial_low", [1490, -12], [1680, -12])])
}

// The stores the contest rounds open in B in `days` days, by asset, each with the fewer jobs of
// two censuses at its door. `ECON-36`, the gate rule: a store a contest round opened is funded
// by its next census whatever the hour. On the city of the first census that saw the store
// operating, the census priced for a receiving hour and the one priced for an hour outside the
// window (dearer inputs) both fund it on households the claim passes gave it: a store the claim
// financing refused would hold only whole claims of the staffing sweeps (tag 255), or none.
fn funded_contest_stores(scenario: &mut GrowthScenario, days: u32) -> Vec<(String, u32)> {
    let first_day = scenario.day();
    // Each opening's asset and door; `None` once judged.
    let mut openings: Vec<Option<(String, Vector2)>> = Vec::new();
    let mut funded = Vec::new();
    while scenario.day() < first_day + days || openings.iter().any(Option::is_some) {
        assert!(scenario.day() < first_day + days + 3, "contest stores are judged: {openings:?}");
        let hourly_ticks = scenario.core.step_frame(FRAME_DT_S).hourly_ticks;
        let core = &scenario.core;
        for (action, _) in &core.demand.contest_openings[openings.len()..] {
            let door = core
                .allocator
                .demand_site_entrance(
                    action.parcel_id,
                    &action.asset_id,
                    Some(&core.parcels),
                    &core.region_graph,
                    &core.transit_network.lane_system,
                )
                .unwrap()
                .door_pos;
            assert!(door.x > 900.0, "{} opened at {door}, outside B", action.asset_id);
            openings.push(Some((action.asset_id.clone(), door)));
        }
        if hourly_ticks == 0 {
            continue;
        }
        for opening in &mut openings {
            let Some((asset, door)) = opening else {
                continue;
            };
            let Some(store) = (0..core.allocator.buildings.len()).find(|&index| {
                core.allocator.buildings[index].asset_id == *asset
                    && core.allocator.entrances[index].door_pos.distance_to(*door) < 2.0
                    && core.households.job_funding.saw_operating(index)
            }) else {
                continue;
            };
            let mut jobs = u32::MAX;
            for minute in [720, 120] {
                let mut census = JobFunding::default();
                census.refresh(
                    &core.allocator,
                    &core.households.households,
                    &mut core.logistics.clone(),
                    &core.transit_network,
                    &core.region_graph,
                    &load_runtime_economy_catalog().unwrap(),
                    &load_runtime_economy_tuning().unwrap(),
                    &core.fiscal_policy,
                    &core.service_funding_by_building(),
                    core.treasury.balance,
                    minute,
                );
                let mut claimed = 0.0;
                census.customers.visit_committed(|owner, household, resource, units| {
                    if owner == store
                        && census.customers.claim_tag_for_tool(household, resource) != Some(u8::MAX)
                    {
                        claimed += units;
                    }
                });
                assert!(
                    census.capacities[store] > 0 && claimed > 0.0,
                    "minute {minute}: {} jobs on {claimed} units of the claim passes for {asset}",
                    census.capacities[store]
                );
                jobs = jobs.min(census.capacities[store]);
            }
            funded.push((asset.clone(), jobs));
            *opening = None;
        }
    }
    funded.sort_unstable();
    funded
}

// `ECON-49`: a contest store fills half its daily volume. A district of 80 homes fills its
// grocery's half and neither a pharmacy's nor a barber's, which it is served by from A.
#[test]
fn a_small_far_district_opens_its_grocery_alone_funded_by_day_and_by_night() {
    let mut scenario = far_district_with_land(&small_district(), SMALL_TOWN_INDUSTRY, &[-12]);
    let funded = funded_contest_stores(&mut scenario, 3);
    let assets: Vec<&str> = funded.iter().map(|(asset, _)| asset.as_str()).collect();
    assert_eq!(assets, ["kuopio-test:building.commercial.grocery_store_1"]);
}

// `ECON-49`: a district whose health need is at least half a pharmacy's volume (60 units a day,
// 375 residents) opens one, with at least half its crew, beside a grocery of its own.
#[test]
fn a_far_district_that_fills_half_a_pharmacy_opens_one_with_half_its_crew() {
    let mut scenario = far_district_with_land(&large_district(), 3, &[-12, 12]);
    let core = &scenario.core;
    let residents: u32 = (core.households.households.iter())
        .filter(|home| {
            (core.allocator.buildings.get(home.home_building_id))
                .is_some_and(|building| building.center_x > 900.0)
        })
        .map(|home| u32::from(home.member_count))
        .sum();
    let funded = funded_contest_stores(&mut scenario, 3);
    assert!(residents >= 375, "B has {residents} residents: {funded:?}");
    let pharmacies: Vec<u32> = (funded.iter())
        .filter(|(asset, _)| asset == "kuopio-test:building.commercial.pharmacy_1")
        .map(|&(_, jobs)| jobs)
        .collect();
    assert!(matches!(pharmacies[..], [jobs] if jobs >= 3), "{residents} residents: {funded:?}");
    let grocery = "kuopio-test:building.commercial.grocery_store_1";
    assert!(funded.iter().any(|(asset, _)| asset == grocery), "{residents} residents: {funded:?}");
}

// `ECON-36`: a save while a store a contest round opened is queued, not yet placed. Its next
// proofs contest the same budget again from the queue order alone, which is all a save keeps of
// it, so the loaded town places it and grows as the saved one does.
#[test]
fn a_queued_contest_store_continues_identically_after_save_load() {
    let mut source = far_district_with_land(&small_district(), SMALL_TOWN_INDUSTRY, &[-12]);
    let first_day = source.day();
    let queued = |core: &SimCore| {
        core.demand.contest_openings.iter().any(|(opened, _)| {
            (core.pending_demand_spawns.iter())
                .any(|queued| queued.action.parcel_id == opened.parcel_id)
        })
    };
    while !queued(&source.core) {
        assert!(source.day() < first_day + 2, "B queues a contest store");
        source.core.step_frame(FRAME_DT_S);
    }
    crate::nodes::sim::core::scenario::balance_fixtures::assert_growth_continues_after_reload_into(source, || {
        two_districts(&small_district(), SMALL_TOWN_INDUSTRY, &[-12], &[])
    });
}

// `ECON-36`: the pass's book holds for a store under construction the units and the crew the next
// census gives it, so the lot beside it finds no customers. In the starter town a contest round
// opens a second grocery on day 2, on households the census first gave the first grocery in a later
// round, while the free budget of the growing town alone would fund it on a third of them.
#[test]
fn a_store_under_construction_holds_what_the_next_census_gives_it() {
    let mut scenario = GrowthScenario::starter_town();
    let grocery = "kuopio-test:building.commercial.grocery_store_1";
    // Workers and share of the full output the last pass before the opening held for it.
    let mut held = None;
    let mut judged = false;
    while scenario.day() < 5 {
        scenario.core.step_frame(FRAME_DT_S);
        let core = &scenario.core;
        let opened = (core.demand.contest_openings.iter())
            .filter(|(action, _)| action.asset_id == grocery)
            .count();
        assert!(opened <= 1, "day {}: a second lot opened beside the new grocery", scenario.day());
        let groceries: Vec<usize> = (0..core.allocator.buildings.len())
            .filter(|&index| core.allocator.buildings[index].asset_id == grocery)
            .collect();
        let [_, store] = groceries[..] else {
            continue;
        };
        if core.allocator.buildings[store].is_under_construction() {
            held = core.demand.constructing_plan_for_test(store).or(held);
        } else if !judged && core.households.job_funding.saw_operating(store) {
            judged = true;
            let (workers, activity) = held.expect("the book held the store's claims");
            let census = &core.households.job_funding;
            let mut units = 0.0;
            census.customers.visit_committed(|owner, _, _, claimed| {
                if owner == store {
                    units += claimed;
                }
            });
            // The grocery's full crew sells 200 units a day.
            let book = f64::from(activity) * 200.0;
            // One worker of difference: the crew is a whole number, and the few units the book may
            // be off by, now that births move the town's demand between the pass and the census
            // (`ECON-69`), can lie across a worker's step.
            let crew = census.capacities[store];
            assert!(workers.abs_diff(crew) <= 1, "{workers} held, {crew} funded: {book} units held, {units} claimed");
            assert!((book - units).abs() < 0.05 * units, "{book} units held, {units} claimed");
        }
    }
    assert!(judged, "a contest round opened a second grocery");
}

// The supplies stores of the town: each asset with the units a day the census gave it, those under
// construction with none.
fn supplies_stores(core: &SimCore) -> Vec<(&str, f64)> {
    let mut claimed = std::collections::BTreeMap::<usize, f64>::new();
    (core.households.job_funding.customers)
        .visit_committed(|owner, _, _, units| *claimed.entry(owner).or_default() += units);
    (core.allocator.buildings.iter().enumerate())
        .filter(|(_, store)| [GROCERY, KIOSK].contains(&store.asset_id.as_str()))
        .map(|(index, store)| {
            (store.asset_id.as_str(), claimed.get(&index).copied().unwrap_or(0.0))
        })
        .collect()
}

const GROCERY: &str = "kuopio-test:building.commercial.grocery_store_1";
const KIOSK: &str = "kuopio-test:building.commercial.kiosk_1";

// `ECON-70`: beside a full grocery the next one opens by today's proof once the supplies left
// over fill half of it. The town of row houses has land for one shop until its grocery is full.
#[test]
fn a_town_whose_only_grocery_is_full_gets_its_next_one() {
    // Its shop land waits on customers alone, as no job asks for schooling (`ECON-35`).
    stand_on_test_economy(TestEconomy::PlainJobs);
    use crate::simulation::parcels::{frontage::LineValue, land_use::LandUse};
    let mut scenario = crate::nodes::sim::core::scenario::service_town_fixtures::town(false, false, [2, 1, 1], 1);
    let zone = |scenario: &mut GrowthScenario, value, z: i64, [from, to]: [i64; 2]| {
        let done = scenario.core.zone_stretch([from * 1000, z], [to * 1000, z], value);
        assert!(matches!(done, Some(Ok(lines)) if lines > 0), "{value:?} {from}: {done:?}");
    };
    for z in [-12_000, 12_000] {
        for land in [[-1540, -1300], [-1260, -1160], [-1140, -1040]] {
            zone(&mut scenario, LineValue::Erase, z, land);
        }
    }
    let shops = LineValue::Land(LandUse::CommercialLow);
    zone(&mut scenario, shops, -12_000, [-1500, -1440]);
    scenario.run_days(1);
    let stores = supplies_stores(&scenario.core);
    assert!(matches!(stores[..], [(GROCERY, units)] if units > 199.0), "{stores:?}");
    zone(&mut scenario, shops, 12_000, [-1540, -1300]);
    scenario.run_days(1);
    let stores = supplies_stores(&scenario.core);
    assert!(
        matches!(stores[..], [(GROCERY, _), (GROCERY, next)] if next >= 100.0),
        "{stores:?}"
    );
    let contests = &scenario.core.demand.contest_openings;
    assert!(contests.is_empty(), "opened by today's proof: {contests:?}");
}

// `ECON-70`, `ECON-32`: kiosks hold the customers of a small town's first grocery and open no
// more once its case is filled, so they must not count as a grocery that stands: 130 residents
// would be left with three kiosks and empty pantries.
#[test]
fn a_small_town_with_kiosks_still_gets_its_first_grocery() {
    let mut strokes = [-12.0, 12.0].map(GrowthScenario::starter_town_residential_side).concat();
    // Row houses on one side of the street, and on 50 m of the other.
    strokes[3].3 = strokes[3].2 + 50.0;
    let mut scenario = GrowthScenario::starter_town_with_west_strokes(WORLD_SIZE_M, &strokes);
    let stock = crate::assets::test_pack::town_entries_with_kiosk().unwrap();
    scenario.core.replace_asset_registry(stock);
    let report = scenario.run_diagnosed_days(4);
    let residents = report.days.last().unwrap().residents;
    let stores = supplies_stores(&scenario.core);
    let selling = |asset| (stores.iter()).any(|&(store, units)| store == asset && units > 0.0);
    assert!((100..175).contains(&residents), "{residents} residents: {stores:?}");
    assert!(selling(KIOSK) && selling(GROCERY), "{residents} residents: {stores:?}");
    assert_eq!(report.empty_household_days(4), 0, "{residents} residents: {stores:?}");
}
