// SPDX-License-Identifier: GPL-3.0-or-later

//! Cemeteries in a running town (`ECON-74`): the deaths take their graves, the city pays their
//! workers, a save continues the yards, and a yard goes and comes back with its building; the
//! hearses of a cemetery with loading bays fetch the dead from their homes.

use super::aging_cases::{assert_population_page_matches_recount, joined, residents_by_group};
use super::balance_cases::assert_growth_continues_after_reload_into;
use super::*;
use crate::assets::asset::AssetManifest;
use crate::assets::asset::grave_row::tests::row_toml;
use crate::nodes::sim::core::populated_city::envelope::MoneyCheck;
use crate::simulation::economy::definitions::{
    EducationTier, TestEconomy, load_runtime_economy_catalog, stand_on_test_economy,
};
use crate::simulation::economy::agents::{AgentHandle, AgentSystem, VEHICLE_HEARSE};
use crate::simulation::economy::graveyards::LeftBecause;
use crate::simulation::economy::households::assert_worker_counts_match_assignments;
use crate::simulation::parking::ParkingTripPhase;
use std::collections::HashMap;

pub(super) const CHURCHYARD: &str = "graves:churchyard";
// Where the town's two churchyards stand: on the trunk west of the homes, and on a street of
// their own north-east of them.
const YARDS_AT: [(f32, f32); 2] = [(-450.0, 8.0), (208.0, 550.0)];

// A churchyard of one line of three grave rows on a 30 x 30 m lot, or without its bed.
pub(super) fn churchyard(bed: bool) -> AssetManifest {
    // A cemetery is placed only with a freight bay (`ECON-74`); [`cemetery`] states its own two.
    let toml = churchyard_toml(bed)
        + "\n[[anchors]]\ntype = \"loading_bay\"\nposition = [10, 0, 6]\nforward = [-1, 0, 0]\n\
           width_m = 3\nlength_m = 8\nvehicle_class = \"freight\"\n";
    let mut manifest: AssetManifest = toml.parse().unwrap();
    manifest.mesh_parts[0].imported_bounds = Some([[-4.0, 0.0, -2.0], [4.0, 5.0, 2.0]]);
    manifest
}

fn churchyard_toml(bed: bool) -> String {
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
    format!(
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
"#
    )
}

const CEMETERY: &str = "graves:cemetery";

// The churchyard on a paved 40 x 40 m lot with two stands for hearses behind each other, across
// the yard between a gate in and a gate out: each drives in, stands and leaves forwards.
fn cemetery() -> AssetManifest {
    use crate::simulation::parking::validation::{ProofClass, arc_waypoints};
    use godot::prelude::Vector2;
    let limit = ProofClass::Freight.proof().bend_limit_deg;
    // A left quarter turn on 7 m from `start`, `start` included.
    let turn = |start: Vector2, heading: Vector2| -> Vec<[f32; 2]> {
        std::iter::once(start)
            .chain(arc_waypoints(start, heading, 7.0, 90.0, true, limit).unwrap())
            .map(|p| [p.x, p.y].map(|v| (v * 10_000.0).round() / 10_000.0))
            .collect()
    };
    // The chapel stands at the street between the gates, the graves behind the stands.
    let mut toml = churchyard_toml(true)
        .replace("\"churchyard\"", "\"cemetery\"")
        .replace("_cells = 3", "_cells = 4")
        .replace("position = [0, 0, 5]", "position = [0, 0, 14]")
        .replace("position = [0, 0, 7.1]", "position = [0, 0, 16.1]");
    for (name, x) in [("hearse_in", 14.0), ("hearse_out", -14.0)] {
        toml += &format!(
            "\n[[anchors]]\ntype = \"driveway\"\nname = \"{name}\"\nposition = [{x:.1}, 0.0, 20.0]\n\
             forward = [0.0, 0.0, -1.0]\nwidth_m = 6.0\nvehicle_class = \"freight\"\n"
        );
    }
    for (name, z) in [("stand_1", 2.0), ("stand_2", -2.5)] {
        let route_in = turn(Vector2::new(14.0, z + 7.0), Vector2::new(0.0, -1.0));
        let route_out = turn(Vector2::new(-7.0, z), Vector2::new(-1.0, 0.0));
        toml += &format!(
            "\n[[anchors]]\ntype = \"loading_bay\"\nname = \"{name}\"\nposition = [0.0, 0.0, {z:.1}]\n\
             forward = [-1.0, 0.0, 0.0]\nwidth_m = 3.5\nlength_m = 8.0\nvehicle_class = \"freight\"\n\
             exit = \"hearse_out\"\nroute_in = {route_in:?}\nroute_out = {route_out:?}\n"
        );
    }
    toml += "\n[[site_surfaces]]\nmaterial = \"asphalt\"\n\
             vertices = [[-20.0, -7.0], [20.0, -7.0], [20.0, 20.0], [-20.0, 20.0]]\n";
    let mut manifest: AssetManifest = toml.parse().unwrap();
    manifest.mesh_parts[0].imported_bounds = Some([[-4.0, 0.0, -2.0], [4.0, 5.0, 2.0]]);
    manifest
}

fn register(core: &mut SimCore, bed: bool) {
    let registry = &mut core.allocator.registry;
    registry.register("graves", cemetery(), String::new());
    registry.register("graves", row_toml(1).parse().unwrap(), String::new());
    registry.register("graves", churchyard(bed), String::new());
    core.refresh_after_asset_registry();
}

// The starter town whose registry holds the churchyard.
fn town() -> GrowthScenario {
    town_on(TestEconomy::Churchyard)
}

// `town` whose workplaces, the churchyards too, have jobs of several levels (`ECON-35`).
fn mixed_jobs_town() -> GrowthScenario {
    town_on(TestEconomy::MixedJobs)
}

fn town_on(economy: TestEconomy) -> GrowthScenario {
    stand_on_test_economy(economy);
    let mut town = GrowthScenario::starter_town();
    register(&mut town.core, true);
    town
}

// `town` with a churchyard of 15 graves at each of `YARDS_AT` since its founding.
fn town_with_yards() -> GrowthScenario {
    town_with(CHURCHYARD)
}

fn town_with(asset: &str) -> GrowthScenario {
    with_yards(town(), asset)
}

pub(super) fn with_yards(mut town: GrowthScenario, asset: &str) -> GrowthScenario {
    commit_road(&mut town.core, (200.0, 400.0), (200.0, 700.0));
    for (x, z) in YARDS_AT {
        town.core.place_service_building_internal(asset, x, z).unwrap();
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
        assert_worker_counts_match_assignments(&core.agents, &core.allocator, &core.households);
        let totals = &core.households.last_day_totals;
        let [today, yesterday] = core.households.graveyards.outside_full;
        assert_eq!(today, 0, "day {day} just began");
        buried.push(totals.died - yesterday);
        // The population page's split, and the warning.
        let graveyards = &core.households.graveyards;
        assert_eq!(graveyards.buried_yesterday(day), totals.died - yesterday, "day {day}");
        assert_eq!(graveyards.warnings(day), [yesterday, 0], "day {day}");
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
        (0..25).for_each(|day| yards.close_day(day, &mut AgentSystem::new()));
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
        let yard = empty(core).bury(home, 0, &core.allocator, &core.parking);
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
        core.households.graveyards.bury(building, 3, &core.allocator, &core.parking)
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

// The hearses on the road, by agent.
fn hearses(core: &SimCore) -> Vec<usize> {
    (0..core.agents.len()).filter(|&i| core.agents.vehicle_type[i] == VEHICLE_HEARSE).collect()
}

// The bays of the cemetery at building `index`, and how many of them nobody holds.
fn bays(core: &SimCore, index: usize) -> (usize, usize) {
    let cemetery = core.allocator.building_handles.handle(index).to_bits();
    let free = |&dock: &_| !core.agents.holds_freight_dock(core.parking.dock_holder(dock), dock);
    let docks: Vec<_> = core.parking.building_docks(cemetery).collect();
    (docks.len(), docks.iter().filter(|dock| free(dock)).count())
}

// Somebody who lived in building `home` dies now.
fn die_at(core: &mut SimCore, home: usize) -> Option<usize> {
    let day = core.time.day_index;
    let yard = core.households.graveyards.bury(home, day, &core.allocator, &core.parking);
    core.send_hearses();
    yard
}

// A town on its first day with the cemetery at building 0 and three buildings on its street that
// stand for homes, at a speed whose frames show every phase of a trip.
fn first_day() -> SimCore {
    let mut core = town().core;
    core.time.speed_multiplier = 1.0;
    core.place_service_building_internal(CEMETERY, YARDS_AT[0].0, YARDS_AT[0].1).unwrap();
    for (x, z) in [(-400.0, 8.0), (-360.0, 8.0), (-360.0, -8.0)] {
        core.place_service_building_internal(CHURCHYARD, x, z).unwrap();
    }
    only_the_cemetery_buries(&mut core);
    core.publish_pending_building_site_changes();
    assert_eq!(bays(&core, 0), (2, 2), "{:?}", core.parking.dock_diagnostics);
    core
}

// Takes the yards of the buildings that stand for homes, which are churchyards.
fn only_the_cemetery_buries(core: &mut SimCore) {
    for building in 1..core.allocator.buildings.len() {
        core.households.graveyards.remove(building);
    }
}

// No fetch, hearse or held bay is left, and `taken` graves and `outside` bodies not fetched.
fn assert_quiet(core: &SimCore, taken: u32, outside: u32) {
    let yard = &core.households.graveyards.yards()[0];
    assert_eq!((yard.open_fetches(), hearses(core)), (0, vec![]));
    assert_eq!(bays(core, yard.building), (2, 2));
    assert_eq!(yard.used(), taken);
    assert_eq!(core.households.graveyards.outside_not_fetched, [outside, 0]);
}

// Three deaths, two bays: a hearse leaves each bay, by the gate out, stands at its home's kerb,
// comes back into a bay by the gate in and is gone; the third body waits for the first return. No
// shipment is made and no money moves.
#[test]
fn two_hearses_fetch_three_dead() {
    let mut core = first_day();
    let cemetery = core.allocator.building_handles.handle(0).to_bits();
    for dock in core.parking.building_docks(cemetery) {
        let (arrival, departure) = (core.parking.dock_kerb(dock), core.parking.dock_departure_kerb(dock));
        assert!(arrival.is_some() && departure.is_some() && arrival != departure);
    }
    let shipments = core.logistics.next_shipment_id;
    let rows = core.households.graveyards.yards()[0].fetches().as_ptr();
    for home in 1..=3 {
        assert_eq!(die_at(&mut core, home), Some(0));
    }
    let fetches = core.households.graveyards.yards()[0].fetches().to_vec();
    assert_eq!(core.households.graveyards.yards()[0].fetches().as_ptr(), rows, "it had room");
    assert_eq!((fetches.len(), hearses(&core).len(), bays(&core, 0)), (3, 2, (2, 0)));
    assert!(!fetches[0].hearse.is_none() && !fetches[1].hearse.is_none());
    assert!(fetches[2].hearse.is_none(), "it waits");
    // What each hearse was seen doing, in order: the phase, and whether at its home.
    type Step = (ParkingTripPhase, bool);
    let mut seen: Vec<(AgentHandle, usize, Vec<Step>)> = Vec::new();
    let mut third_sent = None;
    for frame in 0..60_000 {
        let before = core.households.graveyards.yards()[0].fetches().to_vec();
        for fetch in &before {
            let Some(i) = core.agents.resolve_agent(fetch.hearse) else { continue };
            let trip = &core.agents.parking_trip[i];
            let step = (trip.phase, trip.target == fetch.home.to_bits());
            let home = core.allocator.building_handles.resolve(fetch.home).unwrap();
            match seen.iter_mut().find(|row| row.0 == fetch.hearse) {
                Some((.., steps)) if steps.last() == Some(&step) => {}
                Some((.., steps)) => steps.push(step),
                None => seen.push((fetch.hearse, home, vec![step])),
            }
        }
        if before.is_empty() {
            break;
        }
        core.step_frame(FRAME_DT_S);
        let after = core.households.graveyards.yards()[0].fetches();
        assert!(hearses(&core).len() <= 2);
        if third_sent.is_none() && after.last().is_some_and(|fetch| !fetch.hearse.is_none()) {
            assert_eq!((before.len(), after.len()), (3, 2), "sent as the first came home");
            third_sent = Some(frame);
        }
    }
    eprintln!("HEARSE_TRIPS {seen:?}");
    assert_quiet(&core, 3, 0);
    assert!(third_sent.is_some());
    assert_eq!(core.logistics.next_shipment_id, shipments);
    use ParkingTripPhase::{AtDock, AtKerb, PullIn, PullOut};
    assert_eq!(seen.iter().map(|row| row.1).collect::<Vec<_>>(), [1, 2, 3]);
    for (_, home, steps) in &seen {
        // The yard's and the kerb's phases, the road between them left out.
        let stops: Vec<_> = (steps.iter().copied())
            .filter(|step| matches!(step.0, AtDock | PullIn | PullOut) || (step.0 == AtKerb && step.1))
            .map(|step| step.0)
            .collect();
        assert_eq!(stops, [PullOut, AtKerb, PullIn, AtDock], "home {home}: {steps:?}");
    }
}

// A body that cannot be fetched is buried outside the city and leaves no fetch, hearse or held bay:
// at once without a road to the home, when its home or the cemetery is demolished in mid-trip, and
// at the close of the day after the death. The demolitions are undone without the hearse.
#[test]
fn a_fetch_that_cannot_end_is_given_up() {
    let mut core = first_day();
    commit_road(&mut core, (-450.0, 900.0), (-250.0, 900.0));
    let island = core.place_service_building_internal(CHURCHYARD, -350.0, 908.0).unwrap();
    only_the_cemetery_buries(&mut core);
    assert_eq!(die_at(&mut core, island), Some(0));
    assert_quiet(&core, 0, 1);

    let on_the_road = |core: &mut SimCore, home: usize| {
        assert_eq!(die_at(core, home), Some(0));
        let hearse = core.households.graveyards.yards()[0].fetches()[0].hearse;
        for _ in 0..60_000 {
            let i = core.agents.resolve_agent(hearse).expect("under way");
            if core.agents.current_lane_id[i] != usize::MAX {
                return;
            }
            core.step_frame(FRAME_DT_S);
        }
        panic!("the hearse reaches the road");
    };
    // The home, which is not the last building, so another takes its index.
    on_the_road(&mut core, 2);
    assert!(core.bulldoze_building(2));
    assert_quiet(&core, 0, 2);
    assert!(core.undo_action_internal());
    only_the_cemetery_buries(&mut core);
    assert_quiet(&core, 0, 2);

    // The day close, on the day after and the one after that.
    on_the_road(&mut core, 2);
    let day = core.time.day_index;
    let mut late = core.households.graveyards.clone();
    late.close_day(day + 1, &mut AgentSystem::new());
    assert_eq!((late.yards()[0].open_fetches(), late.outside_not_fetched), (1, [0, 2]));
    core.households.graveyards.close_day(day + 2, &mut core.agents);
    core.send_hearses();
    assert_eq!(core.households.graveyards.outside_not_fetched, [0, 3]);
    core.households.graveyards.outside_not_fetched = [3, 0];
    assert_quiet(&core, 0, 3);

    on_the_road(&mut core, 2);
    assert!(core.bulldoze_building(0));
    let graveyards = &core.households.graveyards;
    assert_eq!((graveyards.yards().len(), graveyards.outside_not_fetched), (0, [4, 0]));
    assert!(hearses(&core).is_empty());
    assert!(core.undo_action_internal());
    only_the_cemetery_buries(&mut core);
    assert_quiet(&core, 0, 4);
    // Everything works again.
    on_the_road(&mut core, 2);
}

// While the player drives a hearse the cemetery's own leave the day's latest body to them, and never
// set out for the one they have: it does not run out of time, waits again once given back, and
// fills the one grave it took at the death. A save has it waiting.
#[test]
fn the_player_and_a_hearse_never_fetch_the_same_body() {
    let mut core = first_day();
    let day = core.time.day_index;
    let handle = |core: &SimCore, index: usize| core.allocator.building_handles.handle(index);
    let (cemetery, home) = (handle(&core, 0), handle(&core, 2));
    let waiting = |core: &SimCore| core.households.graveyards.waiting().count();
    assert_eq!((waiting(&core), core.households.graveyards.take(cemetery, home)), (0, false));

    core.households.graveyards.leave_for_player(LeftBecause::Drives, true, day);
    assert_eq!(die_at(&mut core, 2), Some(0));
    assert_eq!((hearses(&core).len(), waiting(&core)), (0, 1), "left for the player");
    assert_eq!(die_at(&mut core, 3), Some(0));
    assert_eq!((hearses(&core).len(), waiting(&core)), (1, 1), "only the latest is");
    let home = handle(&core, 3);
    assert!(!core.households.graveyards.take(home, home), "no cemetery");
    assert!(core.households.graveyards.take(cemetery, home));
    assert!(!core.households.graveyards.take(cemetery, home), "one at a time");
    core.send_hearses();
    let yard = &core.households.graveyards.yards()[0];
    assert_eq!((hearses(&core).len(), yard.open_fetches(), yard.used()), (1, 2, 2));
    let saved = yard.fetches_to_save();
    assert_eq!((saved.len(), saved[1].home, saved[1].hearse.is_none()), (2, home, true));

    // Days later it is still theirs, while the city's own fetch ran out of time.
    core.households.graveyards.close_day(day + 3, &mut core.agents);
    let yard = &core.households.graveyards.yards()[0];
    assert_eq!((yard.open_fetches(), yard.used()), (1, 1));
    assert_eq!(core.households.graveyards.outside_not_fetched, [0, 1]);
    // Given back it waits, too old to be left for them any more, and a hearse sets out for it.
    core.households.graveyards.give_back();
    assert_eq!(waiting(&core), 1);
    assert!(core.households.graveyards.take(cemetery, home));
    core.households.graveyards.give_back();
    core.send_hearses();
    assert_eq!((waiting(&core), hearses(&core).len()), (0, 1));
    core.households.graveyards.close_day(day + 4, &mut core.agents);

    // Brought to the cemetery it lies in the grave it has had from the first.
    core.households.graveyards.leave_for_player(LeftBecause::Drives, true, day);
    assert_eq!(die_at(&mut core, 2), Some(0));
    let home = handle(&core, 2);
    assert!(core.households.graveyards.take(cemetery, home));
    assert!(core.households.graveyards.bury_carried());
    assert!(!core.households.graveyards.bury_carried());
    core.households.graveyards.outside_not_fetched = [0; 2];
    assert_quiet(&core, 1, 0);

    // The player drives something else: the city fetches the body that they had.
    assert_eq!(die_at(&mut core, 2), Some(0));
    assert!(core.households.graveyards.take(cemetery, home));
    core.households.graveyards.leave_for_player(LeftBecause::Drives, false, day);
    core.send_hearses();
    assert_eq!((waiting(&core), hearses(&core).len()), (0, 1));
    // A cemetery that is removed takes the player's body with it.
    core.households.graveyards.leave_for_player(LeftBecause::Drives, true, day);
    assert_eq!(die_at(&mut core, 3), Some(0));
    let home = handle(&core, 3);
    assert!(core.households.graveyards.take(cemetery, home));
    assert!(core.bulldoze_building(0));
    assert_eq!(core.households.graveyards.outside_not_fetched, [2, 0]);
    assert!(!core.households.graveyards.bury_carried());
}

// The two reasons a body is left for the player do not switch each other off, and who leaves the
// hearse gives theirs back though the phone still tells of the dead.
#[test]
fn a_body_is_left_while_the_player_drives_or_is_told() {
    let mut core = first_day();
    let day = core.time.day_index;
    let handle = |core: &SimCore, index: usize| core.allocator.building_handles.handle(index);
    let (cemetery, home) = (handle(&core, 0), handle(&core, 2));
    let state = |core: &SimCore| (core.households.graveyards.waiting().count(), hearses(core).len());
    let leave = |core: &mut SimCore, why: LeftBecause, on: bool| {
        core.households.graveyards.leave_for_player(why, on, day);
        core.send_hearses();
    };
    leave(&mut core, LeftBecause::IsTold, true);
    assert_eq!(die_at(&mut core, 2), Some(0));
    assert_eq!(state(&core), (1, 0), "told of it");
    leave(&mut core, LeftBecause::Drives, true);
    assert!(core.households.graveyards.take(cemetery, home));
    assert_eq!(state(&core), (0, 0));
    leave(&mut core, LeftBecause::Drives, false);
    assert_eq!(state(&core), (1, 0), "given back, and still left for them");
    leave(&mut core, LeftBecause::Drives, true);
    leave(&mut core, LeftBecause::IsTold, false);
    assert_eq!(state(&core), (1, 0), "they still drive");
    leave(&mut core, LeftBecause::Drives, false);
    assert_eq!(state(&core), (0, 1), "neither: as without a player");
}

// The bodies a town's hearses did not fetch in time over `days` at `speed`, with the phone telling a
// player who never comes, or not.
fn not_fetched(days: u32, speed: f32, is_told: bool) -> (u32, u32) {
    let mut town = town_with(CEMETERY);
    let core = &mut town.core;
    core.time.speed_multiplier = speed;
    core.households.graveyards.leave_for_player(LeftBecause::IsTold, is_told, core.time.day_index);
    let end = core.time.day_index + days;
    let (mut died, mut lost) = (0, 0);
    while core.time.day_index < end {
        let day = core.time.day_index;
        core.step_frame(FRAME_DT_S);
        if core.time.day_index != day {
            died += core.households.last_day_totals.died;
            lost += core.households.graveyards.outside_not_fetched[1];
        }
    }
    (died, lost)
}

// A body left for a player who never comes is still fetched in time: the next death or midnight
// sends the hearse, a day before the deadline.
#[test]
fn bodies_nobody_comes_for_are_fetched_in_time() {
    let top = town().core.time.speed_multiplier;
    for (days, speed) in [(60, top), (4, 1.0)] {
        let (without, with) = rayon::join(
            || not_fetched(days, speed, false),
            || not_fetched(days, speed, true),
        );
        eprintln!("LEFT_FOR_PLAYER days={days} speed={speed} without={without:?} with={with:?}");
        assert!(with.1 <= without.1, "{with:?} against {without:?}");
    }
}

// A road through two houses while a hearse is out for each: both fetches are given up before the
// first house's journal, so the undo gives both houses back, without the hearses. The houses are
// new and empty: a household without another home leaves the town, which no undo brings back.
#[test]
fn houses_taken_by_a_road_come_back_without_their_hearses() {
    let mut town = town_with(CEMETERY);
    let core = &mut town.core;
    let at = |core: &SimCore, home: usize| {
        let building = &core.allocator.buildings[home];
        (building.center_x, building.center_y)
    };
    // Two neighbours on one side of a residential street, with nobody in a house near them.
    let pair = loop {
        assert!(core.time.day_index < 5, "empty neighbours within five days");
        core.step_frame(FRAME_DT_S);
        let homes: Vec<_> = (0..core.allocator.buildings.len())
            .filter(|&i| core.allocator.household_capacity(i) > 0)
            .map(|i| (i, at(core, i), core.allocator.buildings[i].occupancy))
            .collect();
        let empty_near = |(x, z): (f32, f32)| {
            homes.iter().all(|home| (home.1.0 - x).hypot(home.1.1 - z) > 60.0 || home.2 == 0)
        };
        let pair = (homes.iter())
            .flat_map(|a| homes.iter().map(move |b| [a, b]))
            .find(|[a, b]| {
                (a.1.0 - b.1.0).abs() < 2.0
                    && (10.0..40.0).contains(&(b.1.1 - a.1.1))
                    && a.1.1.abs() > 60.0
                    && empty_near(a.1)
                    && empty_near(b.1)
            });
        if let Some(pair) = pair {
            break pair.map(|home| home.0);
        }
    };
    let [a, b] = pair.map(|home| at(core, home));
    let handles = pair.map(|home| core.allocator.building_handles.handle(home));
    for home in pair {
        assert!(die_at(core, home).is_some());
    }
    for _ in 0..30 {
        core.step_frame(FRAME_DT_S);
    }
    let out = |core: &SimCore| -> Vec<_> {
        (core.households.graveyards.yards().iter())
            .flat_map(|yard| yard.fetches())
            .filter(|fetch| !fetch.hearse.is_none())
            .map(|fetch| fetch.home)
            .collect()
    };
    assert!(handles.iter().all(|home| out(core).contains(home)), "both are on their way");
    let (buildings, hearses_out) = (core.allocator.buildings.len(), hearses(core).len());
    commit_road(core, (a.0, a.1 - 10.0), (b.0, b.1 + 10.0));
    core.adopt_book_and_seal_take();
    assert!(core.allocator.buildings.len() + 2 <= buildings, "both houses are taken");
    for undone in [false, true] {
        if undone {
            assert_eq!(core.undo_with_outcome(), crate::nodes::sim::undo::UndoOutcome::Done);
        }
        assert!(!out(core).iter().any(|home| handles.contains(home)));
        assert_eq!(hearses(core).len(), out(core).len(), "each hearse has its fetch");
        assert!(hearses(core).len() + 2 <= hearses_out);
        assert!(core.households.graveyards.outside_not_fetched[0] >= 2);
    }
    assert_eq!(core.allocator.buildings.len(), buildings);
    town.run_days(1);
}

// A hundred days of the ageing town with two cemeteries: no fetch outlives the day after its
// death, the graves taken are the burials of the last 25 days less those given up, every hearse on
// the road has its fetch, and no trip lasts two days. Each death is one of the day's counts, buried,
// given up or outside, and the population page counts no hearse.
#[test]
fn hearses_serve_an_ageing_town_for_a_hundred_days() {
    let mut town = town_with(CEMETERY);
    let hour_s = 60.0 * town.core.time.seconds_per_minute();
    // Burials by day less the given up, and the start of each trip under way.
    let mut graves_of: HashMap<u32, i64> = HashMap::new();
    let mut started: HashMap<u64, f64> = HashMap::new();
    let (mut trips, mut trip_hours, mut longest) = (0_u32, 0.0, 0.0_f64);
    let (mut buried, mut given_up) = (0_i64, 0_i64);
    let mut clock_s = 0.0;
    let end = town.day() + 100;
    let mut before: Vec<_> = Vec::new();
    let residents = |core: &SimCore| i64::from(residents_by_group(core).iter().sum::<u32>());
    // The residents without those the open day counts: the books close inside the midnight tick, the
    // residents are counted after its whole frame.
    let mut lived = residents(&town.core) - joined(&town.core.households.day_totals);
    while town.day() < end {
        let day = town.day();
        let lost = town.core.households.graveyards.outside_not_fetched;
        town.core.step_frame(FRAME_DT_S);
        clock_s += FRAME_DT_S * f64::from(town.core.time.speed_multiplier);
        let core = &town.core;
        let graveyards = &core.households.graveyards;
        let now: Vec<_> = graveyards.yards().iter().flat_map(|yard| yard.fetches()).copied().collect();
        let closed = town.day() != day;
        let lost = if closed {
            graveyards.outside_not_fetched[1] - lost[0] + graveyards.outside_not_fetched[0]
        } else {
            graveyards.outside_not_fetched[0] - lost[0]
        };
        let gone: Vec<_> = (before.iter())
            .filter(|old: &&crate::simulation::economy::graveyards::Fetch| {
                !now.iter().any(|new| {
                    (new.home, new.death_day) == (old.home, old.death_day)
                        && (old.hearse.is_none() || new.hearse == old.hearse)
                })
            })
            .copied()
            .collect();
        assert!(lost == 0 || lost as usize == gone.len(), "a frame gives up or ends, not both");
        for fetch in &gone {
            let start = started.remove(&fetch.hearse.to_bits());
            if lost > 0 {
                given_up += 1;
                *graves_of.entry(fetch.death_day).or_default() -= 1;
            } else {
                let hours = (clock_s - start.expect("it was out")) / hour_s;
                trips += 1;
                trip_hours += hours;
                longest = longest.max(hours);
            }
        }
        for fetch in now.iter().filter(|fetch| !fetch.hearse.is_none()) {
            started.entry(fetch.hearse.to_bits()).or_insert(clock_s);
        }
        assert_eq!(hearses(core).len(), started.len(), "each hearse has its fetch");
        if closed {
            let died = core.households.last_day_totals.died;
            let here = i64::from(died - graveyards.outside_full[1]);
            buried += here;
            *graves_of.entry(day).or_default() += here;
            let today = town.day();
            assert!(now.iter().all(|fetch| fetch.death_day + 1 >= today), "day {today}: {now:?}");
            let used: u32 = graveyards.yards().iter().map(|yard| yard.used()).sum();
            let resting: i64 =
                graves_of.iter().filter(|row| row.0 + 25 > today).map(|row| row.1).sum();
            assert_eq!(i64::from(used), resting, "day {today}");
            let totals = &core.households.last_day_totals;
            lived += joined(totals);
            let open = joined(&core.households.day_totals);
            assert_eq!(residents(core), lived + open, "day {today}: {totals:?}");
            assert_population_page_matches_recount(core);
        }
        before = now;
    }
    eprintln!(
        "HEARSES trips={trips} mean_hours={:.2} longest={longest:.2} buried={buried} given_up={given_up} open={} outside_full={:?}",
        trip_hours / f64::from(trips),
        before.len(),
        town.core.households.graveyards.outside_full,
    );
    assert_eq!(buried, i64::from(trips) + given_up + before.len() as i64);
    assert!(trips > 30 && longest < 48.0);
}

// Saved with a hearse on its way to a home, the town goes on for thirty days as the running one,
// its fetches the same on every frame.
#[test]
fn a_town_saved_with_a_hearse_under_way_continues_identically() {
    let town = until_a_hearse_drives(town_with(CEMETERY));
    assert_growth_continues_after_reload_into(town, self::town);
}

// The same with jobs of several levels in every workplace: people of secondary schooling hold the
// cemeteries' jobs that ask for it, and on a day that ends with the crews it began with the city
// pays each job its level's wage (`ECON-35`).
#[test]
fn a_town_with_schooled_cemetery_jobs_pays_them_and_continues_identically() {
    let mut town = with_yards(mixed_jobs_town(), CEMETERY);
    let catalog = load_runtime_economy_catalog().unwrap();
    let profile = catalog.profile_for_id("churchyard_test").unwrap();
    let level_wages = EducationTier::ALL.map(|level| profile.daily_wage(level).round());
    assert_eq!(level_wages, [90.0, 117.0, 180.0]);
    assert_eq!(profile.jobs_by_level(5), [2, 2, 1]);
    let crews = |core: &SimCore| {
        (graves(core).iter())
            .map(|yard| core.allocator.buildings[yard.0].workers_by_level())
            .collect::<Vec<_>>()
    };
    let end = town.day() + 60;
    loop {
        assert!(town.day() < end, "a schooled crew stays for a day within sixty days");
        let before = crews(&town.core);
        town.run_days(1);
        let core = &town.core;
        assert_worker_counts_match_assignments(&core.agents, &core.allocator, &core.households);
        if crews(core) == before && before.iter().any(|crew| crew[1] > 0) {
            let paid = f64::from(core.households.last_day_totals.city_service_wages.total);
            let due: f64 = before.iter().map(|&crew| profile.wages_of(crew)).sum();
            eprintln!("CEMETERY_LEVELS day={} crews={before:?} paid={paid}", core.time.day_index);
            assert!((paid - due).abs() < 0.01, "{before:?}: {paid} paid, {due} due");
            break;
        }
    }
    let town = until_a_hearse_drives(town);
    assert!(crews(&town.core).iter().any(|crew| crew[1] > 0), "{:?}", crews(&town.core));
    assert_growth_continues_after_reload_into(town, mixed_jobs_town);
}

fn until_a_hearse_drives(mut town: GrowthScenario) -> GrowthScenario {
    let end = town.day() + 60;
    loop {
        assert!(town.day() < end, "somebody dies within sixty days");
        town.core.step_frame(FRAME_DT_S);
        let core = &town.core;
        if hearses(core).iter().any(|&i| core.agents.current_lane_id[i] != usize::MAX) {
            break;
        }
    }
    eprintln!("HEARSE_SAVE day={} hearses={:?}", town.day(), hearses(&town.core));
    town
}

// The grave rows shown of the cemetery at building `index`, once the marked yards are.
fn shown(core: &mut SimCore, index: usize) -> usize {
    core.show_changed_yards();
    let key = core.allocator.yard_key(index).unwrap();
    core.lot_fences.graves[&key.0].shown
}

// The formula of `PARCEL-98` on the yard's own books.
fn formula(core: &SimCore, index: usize) -> usize {
    let yard = core.households.graveyards.yard(index).unwrap();
    (yard.used() as usize - yard.open_fetches()).div_ceil(5)
}

// Steps until the cemetery has no open fetch.
fn fetch_all(core: &mut SimCore) {
    for _ in 0..60_000 {
        if core.households.graveyards.yards()[0].open_fetches() == 0 {
            return;
        }
        core.step_frame(FRAME_DT_S);
    }
    panic!("the hearses come home");
}

// `PARCEL-98`: a cemetery shows a row of five graves for each five bodies in them, after a burial,
// a return, a fetch given up, the close of the 25th day, a removal and its undo, and a load. A
// change marks its rows once, and a day without one marks nothing.
#[test]
fn the_graves_shown_follow_the_burials() {
    let mut core = first_day();
    assert_eq!(shown(&mut core, 0), 0);
    let day = core.time.day_index;
    // Seven bodies: none is in its grave until a hearse brings it.
    let mut rows = vec![];
    for n in 0..7 {
        assert_eq!(die_at(&mut core, 1 + n % 3), Some(0));
        assert_eq!((shown(&mut core, 0), formula(&core, 0)), (0, 0));
    }
    for _ in 0..200_000 {
        core.step_frame(FRAME_DT_S);
        let now = shown(&mut core, 0);
        assert_eq!(now, formula(&core, 0));
        if rows.last() != Some(&now) {
            rows.push(now);
        }
        if core.households.graveyards.yards()[0].open_fetches() == 0 {
            break;
        }
    }
    assert_eq!((rows, formula(&core, 0)), (vec![0, 1, 2], 2), "row by row");
    core.show_changed_yards();
    core.build_lot_fences();
    assert_eq!(core.households.graveyards.take_changed(), None);
    core.step_frame(FRAME_DT_S);
    core.show_changed_yards();
    assert!(!core.lot_fences.has_dirty(), "nothing changed");

    // A sixth and seventh grave lie in the second row; a body given up never shows.
    assert_eq!(die_at(&mut core, 2), Some(0));
    assert_eq!(shown(&mut core, 0), 2);
    core.households.graveyards.close_day(day + 2, &mut core.agents);
    assert_eq!((shown(&mut core, 0), formula(&core, 0)), (2, 2));

    // Saved and loaded, the rows stand again; the ring counts from the saved day on.
    let path = std::env::temp_dir().join(format!("metrum-graves-shown-{}.sqlite", std::process::id()));
    core.save_game_settled_at(path.to_str().unwrap(), None, 0).unwrap();
    core.load_game_internal(path.to_str().unwrap()).unwrap();
    std::fs::remove_file(&path).unwrap();
    core.time.speed_multiplier = 1.0;
    only_the_cemetery_buries(&mut core);
    core.publish_pending_building_site_changes();
    assert_eq!((shown(&mut core, 0), formula(&core, 0)), (2, 2));

    // The seven leave together as the 25th day after theirs starts.
    core.households.graveyards.close_day(day + 24, &mut core.agents);
    assert_eq!(shown(&mut core, 0), 2);
    core.households.graveyards.close_day(day + 25, &mut core.agents);
    assert_eq!((shown(&mut core, 0), formula(&core, 0)), (0, 0));

    // Demolished with a row shown, and put back empty.
    assert_eq!(die_at(&mut core, 1), Some(0));
    fetch_all(&mut core);
    assert_eq!(shown(&mut core, 0), 1);
    assert!(core.bulldoze_building(0));
    core.publish_pending_building_site_changes();
    core.show_changed_yards();
    assert!(core.undo_action_internal());
    only_the_cemetery_buries(&mut core);
    core.publish_pending_building_site_changes();
    assert_eq!((shown(&mut core, 0), formula(&core, 0)), (0, 0));
}

// The published hearses at home, by bay in anchor order: identity, bucket and pose, and the
// versions of the parked chunks.
type AtHome = Vec<(u64, u8, [f32; 12])>;
fn at_home(core: &mut SimCore) -> (AtHome, u64) {
    core.show_changed_yards();
    core.build_parked_chunks();
    let mut rows: Vec<_> =
        core.parking.published_hearses().into_iter().map(|(bucket, id, pose)| (id, bucket, pose)).collect();
    rows.sort_by_key(|row| row.0);
    (rows, core.parking.publications(true).iter().map(|(_, chunk)| chunk.version).sum())
}

// Two bays, four deaths: each hearse at home stands in its bay, none in the bay of one that is
// out, and each comes back into the bay it left, where the parked one replaces it in the same pose
// with the same look, whichever comes first. With `reload`, the city is saved and loaded with both
// on their way.
fn hearses_keep_their_bays(reload: bool) {
    use crate::nodes::sim::core::snapshot::off_lane_car_pose;
    use crate::nodes::sim::render::vehicle_signals::CarPath;
    let mut core = first_day();
    let (rest, version) = at_home(&mut core);
    assert_eq!(rest.len(), 2, "both at rest");
    let cemetery = core.allocator.building_handles.handle(0);
    let docks = |core: &SimCore| core.parking.building_docks(cemetery.to_bits()).collect::<Vec<_>>();
    let bays: Vec<u32> = docks(&core).iter().map(|&dock| core.parking.dock_anchor(dock).unwrap()).collect();
    let identity =
        |bay: u32| crate::simulation::economy::agents::hearse_identity(cemetery.to_bits(), bay);
    let resting = |bay: u32| *rest.iter().find(|row| row.0 == identity(bay)).unwrap();
    // The farthest home first, so the second hearse is home before the first.
    for (home, left) in [(3, 1), (1, 0), (2, 0), (2, 0)] {
        let (before, was) = at_home(&mut core);
        assert_eq!(die_at(&mut core, home), Some(0));
        let (now, is) = at_home(&mut core);
        assert_eq!(now.len(), left);
        assert_eq!(is - was, u64::from(before.len() != left), "one rewrite a hearse, none for one waiting");
    }
    assert!(version > 0);
    let out: Vec<_> = core.households.graveyards.yards()[0].fetches().iter().map(|f| f.bay).collect();
    assert_eq!(out[..2], bays, "the first bay's hearse goes first");
    let (mut stands, mut order) = (0, vec![]);
    let mut reloaded = !reload;
    for _ in 0..200_000 {
        core.step_frame(FRAME_DT_S);
        let yard = core.households.graveyards.yards()[0].clone();
        if yard.open_fetches() == 0 {
            break;
        }
        if !reloaded && yard.fetches()[..2].iter().all(|fetch| {
            let i = core.agents.resolve_agent(fetch.hearse).unwrap();
            core.agents.current_lane_id[i] != usize::MAX
        }) {
            let path = std::env::temp_dir().join(format!("metrum-hearse-bays-{}.sqlite", std::process::id()));
            core.save_game_settled_at(path.to_str().unwrap(), None, 0).unwrap();
            core.load_game_internal(path.to_str().unwrap()).unwrap();
            std::fs::remove_file(&path).unwrap();
            core.time.speed_multiplier = 1.0;
            only_the_cemetery_buries(&mut core);
            assert_eq!(core.households.graveyards.yards()[0].fetches(), yard.fetches());
            reloaded = true;
        }
        let (parked, _) = at_home(&mut core);
        let out: Vec<_> = yard.fetches().iter().filter(|f| !f.hearse.is_none()).copied().collect();
        assert_eq!(parked.len(), bays.len() - out.len());
        for fetch in &out {
            assert!(parked.iter().all(|row| row.0 != identity(fetch.bay)), "its bay is empty");
            let i = core.agents.resolve_agent(fetch.hearse).unwrap();
            let trip = core.agents.parking_trip[i];
            let phase = trip.phase;
            // On its way to the home it is bound for no gate, and out of its bay for another's.
            if !trip.freight_gate || trip.target != cemetery.to_bits() {
                continue;
            }
            assert_eq!(core.parking.dock_anchor(trip.destination), Some(fetch.bay), "{phase:?}");
            if phase != ParkingTripPhase::AtDock {
                continue;
            }
            // The driven one stands as the parked one stood.
            let (x, z) = (core.agents.pos_x[i], core.agents.pos_y[i]);
            let (x, z, nose) = off_lane_car_pose(&core, i, x, z);
            let nose = nose.unwrap();
            let (_, bucket, pose) = resting(fetch.bay);
            let away = (f64::from(pose[3] - x)).hypot(f64::from(pose[11] - z));
            let (px, pz) = (f64::from(-pose[2]), f64::from(-pose[10]));
            let (nx, nz) = (f64::from(nose.x), f64::from(nose.z));
            let turned = (px * nz - pz * nx).atan2(px * nx + pz * nz).to_degrees().abs();
            assert!(away < 0.001 && turned < 0.1, "bay {}: {away} m, {turned} degrees", fetch.bay);
            let drawn = core.drawn_car(i, None, CarPath::OffLane { facing: Some(nose), curvature: 0.0 });
            let tiers = crate::nodes::sim::render::vehicle_catalogue::TIERS as u8;
            assert_eq!(drawn.0, bucket * tiers, "its look");
            stands += 1;
            if order.last() != Some(&fetch.bay) {
                order.push(fetch.bay);
            }
        }
    }
    eprintln!("HEARSE_BAYS reload={reload} bays={bays:?} home in the order {order:?}, {stands} frames");
    assert!(reloaded);
    assert_eq!(order[0], bays[1], "the second hearse is home first, in its own bay");
    assert!(order.contains(&bays[0]));
    let (now, _) = at_home(&mut core);
    assert_eq!(now, rest, "both at rest again");
}

#[test]
fn a_hearse_stands_in_its_bay_and_comes_back_to_it() {
    hearses_keep_their_bays(false);
}

#[test]
fn hearses_loaded_on_their_way_come_back_to_their_bays() {
    hearses_keep_their_bays(true);
}
