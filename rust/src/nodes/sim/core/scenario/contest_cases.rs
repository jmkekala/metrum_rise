// SPDX-License-Identifier: GPL-3.0-or-later

//! The stores contest rounds open (`ECON-36`) in the two-district scene: the next census funds
//! them, and a queued one survives a reload.

use super::*;
use crate::nodes::sim::game_cli::scene_core;
use crate::simulation::economy::definitions::{
    load_runtime_economy_catalog, load_runtime_economy_tuning,
};
use crate::simulation::economy::hiring::JobFunding;
use serde_json::{Value, json};

// Two districts 2.5 km apart on one road from a border: A (14 homes stand) and B (80 homes), jobs on
// three industrial streets, every home full. A's shops are zoned on day 7 and serve both
// districts; `ops` follow, on day 11.
fn two_districts(ops: &[Value]) -> GrowthScenario {
    let street = |from: [i32; 2], to: [i32; 2]| json!({"points": [from, to]});
    let homes = |count: usize, side: i32, along: i32, edge: usize| {
        json!({"row": vec!["building.residential.house_1"; count], "side": side, "along": along,
            "gap": 0, "edge": edge})
    };
    let mut all_ops = vec![
        json!({"op": "border", "at": [-2047, 0]}),
        json!("move_in"),
        zone("industrial_low", [-1950, 12], [-1450, 12]),
        zone("industrial_low", [-1950, -12], [-1450, -12]),
        zone("industrial_low", [-1412, -850], [-1412, -60]),
        json!({"op": "run", "days": 6}),
        zone("commercial_low", [-1380, -12], [-1020, -12]),
        json!({"op": "run", "days": 4}),
    ];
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
        "lots": [homes(15, 1, -190, 1), homes(30, 1, -350, 3), homes(25, -1, -350, 3),
            homes(25, 1, -300, 4)],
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

// The scene with commercial land zoned in B, whose households A's stores hold: the contest
// rounds open a grocery, a pharmacy and a barber there.
fn far_district_with_land() -> GrowthScenario {
    two_districts(&[zone("commercial_low", [1490, -12], [1680, -12])])
}

// `ECON-36`, the gate rule: a store a contest round opened is funded by its next census whatever
// the hour. On the city of the first census that saw the store operating, the census priced for a
// receiving hour and the one priced for an hour outside the window (dearer inputs) both fund it
// on households the claim passes gave it: a store the claim financing refused would hold only
// whole claims of the staffing sweeps (tag 255), or none.
#[test]
fn the_next_census_funds_a_contest_opened_store_by_day_and_by_night() {
    let mut scenario = far_district_with_land();
    let first_day = scenario.day();
    // Each opening's asset and door; `None` once judged.
    let mut openings: Vec<Option<(String, Vector2)>> = Vec::new();
    let mut opened = Vec::new();
    while openings.is_empty() || openings.iter().any(Option::is_some) {
        assert!(scenario.day() < first_day + 3, "contest stores stand and are judged: {openings:?}");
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
            opened.push(action.asset_id.clone());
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
                    &core.electricity_funding_by_building(),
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
            }
            *opening = None;
        }
    }
    opened.sort_unstable();
    assert_eq!(
        opened,
        ["barber_1", "grocery_store_1", "pharmacy_1"]
            .map(|name| format!("kuopio-test:building.commercial.{name}")),
        "one store of each kind"
    );
}

// `ECON-36`: a save while a store a contest round opened is queued, not yet placed. Its next
// proofs contest the same budget again from the queue order alone, which is all a save keeps of
// it, so the loaded town places it and grows as the saved one does.
#[test]
fn a_queued_contest_store_continues_identically_after_save_load() {
    let mut source = far_district_with_land();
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
    super::balance_cases::assert_growth_continues_after_reload_into(source, || two_districts(&[]));
}
