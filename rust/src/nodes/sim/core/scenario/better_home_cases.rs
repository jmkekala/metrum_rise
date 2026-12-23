// SPDX-License-Identifier: GPL-3.0-or-later

//! Families of shared homes move up into a new building (`ECON-52` round U2) in a running town.

use super::*;
use crate::nodes::sim::game_cli::scene_core;
use serde_json::json;
use std::collections::BTreeMap;

const ROW_HOUSE: &str = "kuopio-test:building.residential.rowhouse_1";
const BETTER_ROW_HOUSE: &str = "kuopio-test:building.residential.rowhouse_1_better";

// Six row houses on a road from a border, every home full, and factories for their residents;
// after five days a stretch of the free side is zoned that takes one row house.
fn town() -> SimCore {
    let zone = |value: &str, from: [i32; 2], to: [i32; 2]| json!({"op": "zone", "value": value, "from": from, "to": to});
    let spec = json!({
        "v": 1,
        "world": {"size": 2048},
        "streets": [
            {"points": [[-1023, 0], [-400, 0]]},
            {"points": [[-400, 0], [100, 0]]},
            {"points": [[-400, 0], [-400, 500]]},
        ],
        "packs": ["../godot/tests/mods/kuopio-test"],
        "lots": [{"row": vec!["building.residential.rowhouse_1"; 6], "side": 1, "along": -200,
            "gap": 8, "edge": 1}],
        "ops": [
            {"op": "border", "at": [-1023, 0]},
            "move_in",
            zone("industrial_low", [-900, 12], [-440, 12]),
            zone("industrial_low", [-900, -12], [-440, -12]),
            {"op": "run", "days": 5},
        ],
    });
    let mut core = scene_core(&spec.to_string());
    // A second level of the row house, of no family: the old ones cannot rise into it.
    let mut better = core
        .allocator
        .registry
        .get(ROW_HOUSE)
        .unwrap()
        .manifest
        .clone();
    better.asset_id = "building.residential.rowhouse_1_better".to_owned();
    better.asset_set = None;
    better.building.as_mut().unwrap().level = 2;
    core.allocator
        .registry
        .register("kuopio-test", better, String::new());
    core
}

// The waiting families fill one new building: they move at their reviews, no family is without a
// home at any hour, the old buildings stand, and arrivals take only first-level homes.
#[test]
fn families_that_wait_move_into_one_new_building_and_leave_nobody_out() {
    let mut core = town();
    let homes = |core: &SimCore| -> BTreeMap<u64, usize> {
        (core.households.households.iter().enumerate())
            .filter(|(_, family)| family.member_count > 0)
            .map(|(id, family)| {
                (
                    core.households.handles.handle(id).to_bits(),
                    family.home_building_id,
                )
            })
            .collect()
    };
    let before = homes(&core);
    assert_eq!(before.len(), 36);
    let policy = core.fiscal_policy.clone();
    let [_, now] =
        (core.demand).home_level_counts_for_test(&core.allocator, &core.households, &policy);
    assert!(now.waiting[0] >= 6, "{now:?}");
    assert!(
        matches!(core.zone_stretch([-300_000, 12_000], [-250_000, 12_000],
            crate::simulation::parcels::frontage::LineValue::Land(
                crate::simulation::parcels::land_use::LandUse::ResidentialMedium)),
            Some(Ok(lines)) if lines > 0)
    );
    let mut known = before.clone();
    let end = core.time.day_index + 3;
    while core.time.day_index < end {
        if core.step_frame(FRAME_DT_S).hourly_ticks == 0 {
            continue;
        }
        assert_eq!(core.daily_city_flow_diagnostics().unhoused_households, 0);
        for (family, home) in homes(&core) {
            if known.insert(family, home).is_none() {
                assert_eq!(core.allocator.buildings[home].level, 1, "an arrival's home");
            }
        }
    }
    let better: Vec<usize> = (0..core.allocator.buildings.len())
        .filter(|&home| core.allocator.buildings[home].asset_id == BETTER_ROW_HOUSE)
        .collect();
    assert_eq!(better.len(), 1, "one lot, one new building");
    let after = homes(&core);
    let moved = (before.keys())
        .filter(|family| after.get(family) == Some(&better[0]))
        .count();
    assert_eq!(
        (moved, core.allocator.buildings[better[0]].occupancy),
        (6, 6)
    );
    assert!(
        before.keys().all(|family| after.contains_key(family)),
        "nobody left town"
    );
    let old = (core.allocator.buildings.iter())
        .filter(|home| home.asset_id == ROW_HOUSE)
        .count();
    assert_eq!(old, 6, "the old buildings stand");
}
