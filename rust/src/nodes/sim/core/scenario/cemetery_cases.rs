// SPDX-License-Identifier: GPL-3.0-or-later

//! Cemeteries in a running town (`ECON-74`): the deaths take their graves, the city pays their
//! workers, a save continues the yards, and a yard goes and comes back with its building.

use super::balance_cases::assert_growth_continues_after_reload_into;
use super::*;
use crate::assets::asset::AssetManifest;
use crate::assets::asset::grave_row::tests::row_toml;
use crate::nodes::sim::core::populated_city::envelope::MoneyCheck;
use crate::simulation::economy::definitions::{TestEconomy, stand_on_test_economy};
use crate::simulation::economy::households::assert_worker_counts_match_assignments;

const CHURCHYARD: &str = "graves:churchyard";
// Where the town's two churchyards stand: on the trunk west of the homes, and on a street of
// their own north-east of them.
const YARDS_AT: [(f32, f32); 2] = [(-450.0, 8.0), (208.0, 550.0)];

// A churchyard of one line of three grave rows on a 30 x 30 m lot, or without its bed.
fn churchyard(bed: bool) -> AssetManifest {
    let bed = if bed {
        r#"
[[building.grave_beds]]
min = [-9.5, -12]
max = [9.5, -8]
lines = "x"
rows = ["prop.grave.hautarivi_1"]
"#
    } else {
        ""
    };
    let mut manifest: AssetManifest = format!(
        r#"asset_id = "churchyard"
display_name = "Churchyard"

[building]
placement_mode = "explicit"
service_class = "cemetery"
economy_profile = "churchyard_test"
lot_width_cells = 3
lot_depth_cells = 3
frontage_forward = [0, 0, 1]
worker_capacity = 5
household_capacity = 0
window_brightness = 0
{bed}
[[mesh_parts]]
name = "chapel"
position = [0, 0, 5]
scale = 1
[[mesh_parts.lods]]
file = "chapel.glb"
distance_min_m = 0

[[anchors]]
type = "entrance"
name = "main"
position = [0, 0, 7.1]
forward = [0, 0, 1]

[[anchors]]
type = "loading_bay"
position = [10, 0, 6]
forward = [-1, 0, 0]
width_m = 3
length_m = 8
vehicle_class = "freight"
"#
    )
    .parse()
    .unwrap();
    manifest.mesh_parts[0].imported_bounds = Some([[-4.0, 0.0, -2.0], [4.0, 5.0, 2.0]]);
    manifest
}

fn register(core: &mut SimCore, bed: bool) {
    let registry = &mut core.allocator.registry;
    registry.register("graves", row_toml(1).parse().unwrap(), String::new());
    registry.register("graves", churchyard(bed), String::new());
    core.refresh_after_asset_registry();
}

// The starter town whose registry holds the churchyard.
fn town() -> GrowthScenario {
    stand_on_test_economy(TestEconomy::Churchyard);
    let mut town = GrowthScenario::starter_town();
    register(&mut town.core, true);
    town
}

// `town` with a churchyard of 15 graves at each of `YARDS_AT` since its founding.
fn town_with_yards() -> GrowthScenario {
    let mut town = town();
    commit_road(&mut town.core, (200.0, 400.0), (200.0, 700.0));
    for (x, z) in YARDS_AT {
        town.core.place_service_building_internal(CHURCHYARD, x, z).unwrap();
    }
    assert_eq!(graves(&town.core), [(0, 0, 15), (1, 0, 15)]);
    town
}

// Each yard's building, graves taken and graves.
fn graves(core: &SimCore) -> Vec<(usize, u32, u32)> {
    (core.households.graveyards.yards().iter())
        .map(|yard| (yard.building, yard.used(), yard.graves()))
        .collect()
}

// Sixty days with two churchyards too small for the town: each day the graves taken are the
// burials of the last 25 days, every other death counts as outside, the city pays the workers'
// wages and no money appears; the churchyards keep no cash, pay no tax and never go bankrupt.
#[test]
fn a_town_buries_its_dead_and_the_city_pays_its_churchyards() {
    let mut town = town_with_yards();
    let mut money = MoneyCheck::new(&town.core);
    let mut buried: Vec<u32> = Vec::new();
    let mut outside = 0;
    let mut wage_days = 0;
    for _ in 0..60 {
        town.run_days(1);
        let core = &town.core;
        let day = core.time.day_index;
        let (residual, _) = money.advance(core);
        assert!(residual.abs() < 0.5, "day {day}: {residual} appeared");
        assert_worker_counts_match_assignments(&core.agents, &core.allocator);
        let totals = &core.households.last_day_totals;
        let [today, yesterday] = core.households.graveyards.outside_full;
        assert_eq!(today, 0, "day {day} just began");
        buried.push(totals.died - yesterday);
        outside += yesterday;
        let yards = graves(core);
        let used: u32 = yards.iter().map(|yard| yard.1).sum();
        // The burials of the day 25 days ago left as this day began.
        assert_eq!(used, buried.iter().rev().take(24).sum::<u32>(), "day {day}: {yards:?}");
        assert!(yards.iter().all(|yard| yard.1 <= 15), "day {day}: {yards:?}");
        let wages = totals.city_service_wages;
        assert_eq!((wages.total % 90.0, wages.power), (0.0, 0.0));
        wage_days += u32::from(wages.total == 900.0);
        for &(building, ..) in &yards {
            let building = &core.allocator.buildings[building];
            assert_eq!(building.asset_id, CHURCHYARD);
            assert_eq!((building.operating_budget, building.last_day_profit), (0.0, 0.0));
            assert!(!building.is_deserted && !building.budget_distress);
        }
    }
    let last = town.record();
    let core = &town.core;
    eprintln!(
        "CHURCHYARDS buried={buried:?} outside={outside} wage_days={wage_days} yards={:?} last={last:?}",
        graves(core)
    );
    assert!(buried.iter().sum::<u32>() > 30 && outside > 0 && wage_days > 20);
    // Each home's dead go to the churchyard on its own side.
    let empty = |core: &SimCore| {
        let mut yards = core.households.graveyards.clone();
        (0..25).for_each(|day| yards.close_day(day));
        yards
    };
    let mut sides = [0; 2];
    for household in &core.households.households {
        let home = household.home_building_id;
        if home >= core.allocator.buildings.len() {
            continue;
        }
        let distances = [0, 1].map(|yard| {
            let building = &core.allocator.buildings[graves(core)[yard].0];
            let home = &core.allocator.buildings[home];
            (building.center_x - home.center_x).hypot(building.center_y - home.center_y)
        });
        let side = usize::from(distances[1] < distances[0]);
        let yard = empty(core).bury(home, 0, &core.allocator);
        assert_eq!(yard, Some(graves(core)[side].0));
        sides[side] += 1;
    }
    assert!(sides.iter().all(|&homes| homes > 0), "{sides:?}");
}

// Saved in mid-day with graves taken that day and before, the town goes on for thirty days as the
// running one, its yards the same on every frame.
#[test]
fn a_town_saved_in_mid_day_with_graves_taken_continues_identically() {
    let mut town = town_with_yards();
    let end = town.day() + 60;
    loop {
        assert!(town.day() < end, "somebody dies before noon within sixty days");
        town.core.step_frame(FRAME_DT_S);
        let day = town.core.time.day_index;
        let today = |ring: &[u16; 25]| ring[day as usize % 25];
        let yards = town.core.households.graveyards.yards();
        let (used, taken) = (yards.iter())
            .fold((0, 0), |(used, taken), yard| (used + yard.used(), taken + today(&yard.ring)));
        if town.core.time.minute_of_day >= 600 && taken > 0 && used > u32::from(taken) {
            break;
        }
    }
    eprintln!("CHURCHYARD_SAVE day={} yards={:?}", town.day(), graves(&town.core));
    assert_growth_continues_after_reload_into(town, self::town);
}

// Demolishing a churchyard drops its row and the other's follows its building; the undo brings it
// back empty. An asset that loses its bed keeps the graves taken and takes no more dead.
#[test]
fn a_yard_goes_and_comes_back_with_its_building() {
    let mut core = town_with_yards().core;
    let bury = |core: &mut SimCore, building: usize| {
        core.households.graveyards.bury(building, 3, &core.allocator)
    };
    for (building, burials) in [(0, 2), (1, 4)] {
        for _ in 0..burials {
            assert_eq!(bury(&mut core, building), Some(building));
        }
    }
    assert!(core.bulldoze_building(0));
    assert_eq!(graves(&core), [(0, 4, 15)]);
    assert!(core.undo_action_internal());
    assert_eq!(graves(&core), [(0, 0, 15), (1, 4, 15)]);
    register(&mut core, false);
    assert_eq!(graves(&core), [(0, 0, 0), (1, 4, 0)]);
    assert_eq!(bury(&mut core, 1), None);
    assert_eq!(core.households.graveyards.outside_full, [1, 0]);
    register(&mut core, true);
    assert_eq!(graves(&core), [(0, 0, 15), (1, 4, 15)]);
}
