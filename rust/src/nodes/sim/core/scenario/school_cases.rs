// SPDX-License-Identifier: GPL-3.0-or-later

//! Children take places at the city's schools, whose jobs follow their pupils (`ECON-78`).

use super::balance_cases::assert_growth_continues_after_reload_into;
use super::{GrowthScenario, commit_road};
use crate::assets::asset::AssetManifest;
use crate::nodes::sim::core::frame::FRAME_DT_S;
use crate::nodes::sim::core::populated_city::envelope::MoneyCheck;
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::buildings::allocator::ExplicitServicePlacementRejection;
use crate::simulation::economy::agents::ages::age_on;
use crate::simulation::economy::agents::tick::estimate_building_origin_trip_seconds;
use crate::simulation::economy::agents::{AGE_CHILD, AgentHandle};
use crate::simulation::economy::definitions::{
    EducationTier, TestEconomy, load_runtime_economy_catalog, stand_on_test_economy,
};
use crate::simulation::economy::households::assert_worker_counts_match_assignments;
use crate::simulation::economy::schools::SchoolFault;
use std::collections::BTreeSet;

const SMALL: &str = "schools:small";
const TOWN: &str = "schools:town";
const UNIVERSITY: &str = "schools:university";
// On the trunk west of the homes, and on a street of its own north-east of them.
const AT: [(f32, f32); 2] = [(-450.0, 8.0), (208.0, 550.0)];

fn school(name: &str, class: &str, profile: Option<(&str, u32)>) -> AssetManifest {
    let profile = profile.map_or(String::new(), |(id, workers)| {
        format!("economy_profile = \"{id}\"\nworker_capacity = {workers}\n")
    });
    let mut manifest: AssetManifest = format!(
        r#"asset_id = "{name}"
display_name = "School"

[building]
placement_mode = "explicit"
service_class = "{class}"
{profile}lot_width_cells = 3
lot_depth_cells = 3
frontage_forward = [0, 0, 1]
household_capacity = 0
window_brightness = 0

[[mesh_parts]]
name = "school"
position = [0, 0, 5]
scale = 1
[[mesh_parts.lods]]
file = "school.glb"
distance_min_m = 0

[[anchors]]
type = "entrance"
name = "main"
position = [0, 0, 7.1]
forward = [0, 0, 1]
"#
    )
    .parse()
    .unwrap();
    manifest.mesh_parts[0].imported_bounds = Some([[-4.0, 0.0, -2.0], [4.0, 5.0, 2.0]]);
    manifest
}

// The starter town with the school assets and a street to the second of `AT`.
fn town() -> GrowthScenario {
    stand_on_test_economy(TestEconomy::SchoolTown);
    let mut town = GrowthScenario::starter_town();
    for (name, class, profile) in [
        ("small", "education", Some(("school_test", 3))),
        ("town", "education", Some(("school_town", 15))),
        ("university", "education", Some(("university", 52))),
        ("bare", "education", None),
        ("utility", "education", Some(("water_plant_basic", 9))),
        ("parks", "parks", Some(("school_town", 15))),
    ] {
        town.core.allocator.registry.register(
            "schools",
            school(name, class, profile),
            String::new(),
        );
    }
    town.core.refresh_after_asset_registry();
    commit_road(&mut town.core, (200.0, 400.0), (200.0, 700.0));
    town
}

fn place(core: &mut SimCore, asset: &str, (x, z): (f32, f32)) -> usize {
    core.place_service_building_internal(asset, x, z).unwrap()
}

fn town_with_a_small_school() -> GrowthScenario {
    let mut town = town();
    place(&mut town.core, SMALL, AT[0]);
    town
}

// Every building's number of pupils is its recount, and only children have a place.
fn assert_pupils_match_recount(core: &SimCore) {
    let mut pupils = vec![0; core.allocator.buildings.len()];
    for i in (0..core.agents.len()).filter(|&i| core.agents.school_building[i] != usize::MAX) {
        assert_eq!(core.agents.age_group[i], AGE_CHILD, "agent {i}");
        pupils[core.agents.school_building[i]] += 1;
    }
    let enrolled: Vec<_> = core
        .allocator
        .buildings
        .iter()
        .map(|b| b.enrolled)
        .collect();
    assert_eq!(enrolled, pupils);
}

fn pupils_of(core: &SimCore, school: usize) -> Vec<usize> {
    (0..core.agents.len())
        .filter(|&i| core.agents.school_building[i] == school)
        .collect()
}

// Housed children of 7 to 17.
fn of_school_age(core: &SimCore) -> Vec<usize> {
    let a = &core.agents;
    (0..a.len())
        .filter(|&i| {
            a.age_group[i] == AGE_CHILD
                && a.home_building[i] < core.allocator.buildings.len()
                && age_on(a.birth_day[i], core.time.day_index)
                    .is_some_and(|age| (7..=17).contains(&age))
        })
        .collect()
}

fn run_to_hour(core: &mut SimCore, day: u32, hour: u16) {
    while (core.time.day_index, core.time.minute_of_day) < (day, hour * 60) {
        core.step_frame(FRAME_DT_S);
    }
}

// Day after day more children than the 30 places: the school fills, the others ask again, the
// places of those who left are taken within the next day, the jobs follow the pupils and the
// treasury pays each its level's wage; no money appears.
#[test]
fn a_small_school_fills_and_its_places_pass_on() {
    let mut town = town_with_a_small_school();
    let catalog = load_runtime_economy_catalog().unwrap();
    let profile = catalog.profile_for_id("school_test").unwrap();
    let mut money = MoneyCheck::new(&town.core);
    let pupils = |core: &mut SimCore| -> BTreeSet<AgentHandle> {
        pupils_of(core, 0)
            .into_iter()
            .map(|i| core.agents.agent_handle(i))
            .collect()
    };
    // The school's staff by job level, with who they are.
    let staff = |core: &mut SimCore| -> Vec<(u64, u8)> {
        let staff: Vec<_> = (0..core.agents.len())
            .filter(|&i| core.agents.work_building[i] == 0)
            .collect();
        (staff.into_iter())
            .map(|i| {
                (
                    core.agents.agent_handle(i).to_bits(),
                    core.agents.job_level[i],
                )
            })
            .collect()
    };
    let (mut before, mut waited, mut staffed) = (BTreeSet::new(), BTreeSet::new(), Vec::new());
    let (mut full_days, mut passed_on, mut paid_days, mut waiting_days) = (0, 0, 0, 0);
    let mut log = Vec::new();
    for _ in 0..40 {
        town.run_days(1);
        let now = pupils(&mut town.core);
        let now_staffed = staff(&mut town.core);
        let without: Vec<_> = (of_school_age(&town.core).into_iter())
            .filter(|&i| town.core.agents.school_building[i] == usize::MAX)
            .collect();
        let waiting: BTreeSet<_> = without
            .into_iter()
            .map(|i| town.core.agents.agent_handle(i))
            .collect();
        let core = &town.core;
        let day = core.time.day_index;
        let (residual, _) = money.advance(core);
        assert!(residual.abs() < 0.5, "day {day}: {residual} appeared");
        assert_pupils_match_recount(core);
        assert_worker_counts_match_assignments(&core.agents, &core.allocator, &core.households);
        let school = &core.allocator.buildings[0];
        assert_eq!(
            (school.operating_budget, school.last_day_profit),
            (0.0, 0.0)
        );
        assert!(!school.is_deserted && !school.budget_distress);
        assert!(now.len() <= 30);
        let left = before.difference(&now).count();
        if full_days > 0 && !waited.is_disjoint(&waiting) {
            // A child asked today in vain: every place still free was given up after that.
            assert!(
                30 - now.len() <= left,
                "day {day}: {} free, {left} left",
                30 - now.len()
            );
            passed_on += now.difference(&before).count();
        }
        full_days += u32::from(now.len() == 30);
        waiting_days += u32::from(!waiting.is_empty());
        assert!(school.funded_job_capacity <= 3 && school.worker_count <= 3);
        let wages = core.households.last_day_totals.city_service_wages.total;
        if now_staffed == staffed && now_staffed.len() == 3 && school.funded_job_capacity == 3 {
            let level_wages: f32 = now_staffed
                .iter()
                .map(|&(_, level)| profile.daily_wage(EducationTier::from_u8(level)))
                .sum();
            paid_days += u32::from((wages - level_wages).abs() < 0.01);
        }
        log.push((now.len(), waiting.len(), left, school.worker_count, wages));
        (before, waited, staffed) = (now, waiting, now_staffed);
    }
    eprintln!(
        "SMALL_SCHOOL full={full_days} passed_on={passed_on} paid={paid_days} waiting={waiting_days} {log:?}"
    );
    assert!(full_days > 10 && passed_on > 10 && waiting_days > 10 && paid_days > 10);
}

// The number of pupils decides the funded jobs, within the workers of the profile.
#[test]
fn a_schools_jobs_are_one_for_ten_pupils() {
    let mut core = town().core;
    let school = place(&mut core, TOWN, AT[0]);
    let university = place(&mut core, UNIVERSITY, AT[1]);
    for (pupils, jobs) in [
        (0, 0),
        (1, 1),
        (10, 1),
        (11, 2),
        (150, 15),
        (400, 15),
        (0, 0),
    ] {
        core.allocator.buildings[school].enrolled = pupils;
        // Past the next hourly census.
        let minutes =
            |core: &SimCore| u32::from(core.time.minute_of_day) + 24 * 60 * core.time.day_index;
        let start = minutes(&core);
        while minutes(&core) < start + 2 * 60 {
            core.step_frame(FRAME_DT_S);
        }
        assert_eq!(
            core.allocator.buildings[school].enrolled, pupils,
            "nobody of age has come yet"
        );
        assert_eq!(
            core.allocator.buildings[school].funded_job_capacity, jobs,
            "{pupils} pupils"
        );
        assert_eq!(core.allocator.buildings[university].funded_job_capacity, 0);
    }
}

// The school with a free place that is the quickest on foot from `home`, by every school.
fn quickest(core: &SimCore, home: usize, schools: &[usize]) -> Option<usize> {
    let seconds = |school| {
        estimate_building_origin_trip_seconds(
            home,
            school,
            false,
            &core.allocator,
            &core.transit_network,
            &core.region_graph,
            &core.agents.pathfind_count,
            None,
        )
    };
    (schools.iter().copied())
        .filter(|&school| core.allocator.buildings[school].enrolled < 30)
        .filter_map(|school| Some((seconds(school)?, school)))
        .min()
        .map(|(_, school)| school)
}

// Asks for a school for `child` now, as its daily phase does.
fn ask(core: &mut SimCore, child: usize) {
    let (day, slot) = (core.time.day_index, core.time.absolute_slot());
    assert!(
        core.households
            .wants_school(child, day, &core.agents, &core.allocator)
    );
    let catalog = load_runtime_economy_catalog().unwrap();
    let mut round = core
        .households
        .open_enrolment(
            slot,
            &mut core.allocator,
            &core.transit_network,
            &core.region_graph,
            &catalog,
            &core.parking,
        )
        .expect("a school is known");
    core.households.seek_school(
        child,
        &mut round,
        &mut core.agents,
        &mut core.allocator,
        &core.transit_network,
        &core.region_graph,
        &catalog,
    );
    core.households.close_enrolment(round);
}

// A town of two schools a day after they opened, both with pupils and free places.
fn two_schools() -> (SimCore, [usize; 2]) {
    let mut town = town();
    town.run_days(12);
    let core = &mut town.core;
    // The one near the homes gets the higher index: the quickest is not the first by index.
    let schools = [AT[1], AT[0]].map(|at| {
        let index = place(core, SMALL, at);
        core.allocator.building_handles.handle(index)
    });
    let next = core.time.day_index;
    run_to_hour(core, next, 6);
    let schools = schools.map(|school| {
        town.core
            .allocator
            .building_handles
            .resolve(school)
            .unwrap()
    });
    for i in 0..town.core.agents.len() {
        town.core
            .agents
            .set_school(i, usize::MAX, &mut town.core.allocator);
    }
    (town.core, schools)
}

// Each child gets the quickest school with a free place, the full one passed over; with no place
// left it asks in vain and goes on wanting one.
#[test]
fn a_child_gets_the_quickest_school_with_a_free_place() {
    let (mut core, schools) = two_schools();
    let children = of_school_age(&core);
    let [mut given, mut second] = [0; 2];
    for &child in &children {
        let home = core.agents.home_building[child];
        let expected = quickest(&core, home, &schools);
        ask(&mut core, child);
        assert_eq!(
            core.agents.school_building[child],
            expected.unwrap(),
            "child {child}"
        );
        assert!(!core.agents.school_asks[child]);
        given += 1;
        // The first choice full, the same child goes to the other.
        let own = expected.unwrap();
        let full = core.allocator.buildings[own].enrolled;
        core.agents
            .set_school(child, usize::MAX, &mut core.allocator);
        core.allocator.buildings[own].enrolled = 30;
        ask(&mut core, child);
        let other = schools.into_iter().find(|&school| school != own).unwrap();
        assert_eq!(core.agents.school_building[child], other);
        second += 1;
        core.agents
            .set_school(child, usize::MAX, &mut core.allocator);
        // Both full: it keeps asking.
        core.allocator.buildings[other].enrolled = 30;
        ask(&mut core, child);
        assert_eq!(core.agents.school_building[child], usize::MAX);
        assert!(core.households.wants_school(
            child,
            core.time.day_index,
            &core.agents,
            &core.allocator
        ));
        core.allocator.buildings[own].enrolled = full - 1;
        core.allocator.buildings[other].enrolled = 0;
        core.allocator.count_pupils(&core.agents);
    }
    eprintln!(
        "TWO_SCHOOLS children={} given={given} second={second}",
        children.len()
    );
    assert!(children.len() >= 10);
    let homes: BTreeSet<_> = (children.iter())
        .map(|&child| quickest(&core, core.agents.home_building[child], &schools))
        .collect();
    eprintln!("TWO_SCHOOLS first choices {homes:?} of {schools:?}");
    assert!(
        homes.contains(&Some(schools[0].max(schools[1]))),
        "by time, not by index"
    );
}

// A pupil whose home changed asks again: it keeps its place while the quicker school is full and
// takes the first place there; one whose school is still the quickest stops asking.
#[test]
fn a_pupil_that_moved_keeps_its_place_until_a_quicker_one_is_free() {
    let (mut core, schools) = two_schools();
    let child = of_school_age(&core)[0];
    let home = core.agents.home_building[child];
    let near = quickest(&core, home, &schools).unwrap();
    let far = schools.into_iter().find(|&school| school != near).unwrap();
    // As if it had lived elsewhere until now.
    core.agents.set_school(child, far, &mut core.allocator);
    let day = core.time.day_index;
    assert!(
        !core
            .households
            .wants_school(child, day, &core.agents, &core.allocator)
    );
    core.agents.home_building[child] = usize::MAX;
    core.agents
        .relocate_household_member_home(child, usize::MAX, home, false);
    assert!(core.agents.school_asks[child]);
    core.allocator.buildings[near].enrolled = 30;
    ask(&mut core, child);
    assert_eq!(
        (
            core.agents.school_building[child],
            core.agents.school_asks[child]
        ),
        (far, true)
    );
    core.allocator.buildings[near].enrolled = 29;
    ask(&mut core, child);
    assert_eq!(
        (
            core.agents.school_building[child],
            core.agents.school_asks[child]
        ),
        (near, false)
    );
    assert_eq!(
        [near, far].map(|school| core.allocator.buildings[school].enrolled),
        [30, 0]
    );
    core.agents.school_asks[child] = true;
    ask(&mut core, child);
    assert_eq!(
        (
            core.agents.school_building[child],
            core.agents.school_asks[child]
        ),
        (near, false)
    );
}

// A demolished school's pupils lose their places and find others; the undo of the same day gives
// them back, also those who had found another school, and the numbers of pupils stay the recount.
#[test]
fn pupils_lose_a_demolished_school_and_the_undo_returns_them() {
    let (mut core, [first, second]) = two_schools();
    for child in of_school_age(&core) {
        if core.allocator.buildings[first].enrolled < 30 {
            core.agents.set_school(child, first, &mut core.allocator);
        }
    }
    let handles = |core: &mut SimCore, school| -> Vec<AgentHandle> {
        pupils_of(core, school)
            .into_iter()
            .map(|i| core.agents.agent_handle(i))
            .collect()
    };
    let pupils = handles(&mut core, first);
    assert!(pupils.len() >= 10);
    let last = core.allocator.buildings.len() - 1;
    assert_eq!(second, last, "it takes the demolished school's index");
    assert!(core.bulldoze_building(first));
    assert_pupils_match_recount(&core);
    assert_eq!(core.allocator.buildings[first].asset_id, SMALL);
    assert_eq!(core.allocator.buildings[first].enrolled, 0);
    // Half of them find the other school before the undo.
    for &pupil in pupils.iter().take(pupils.len() / 2) {
        let child = core.agents.resolve_agent(pupil).unwrap();
        ask(&mut core, child);
        assert_eq!(
            core.agents.school_building[child], first,
            "the other school moved here"
        );
    }
    assert_pupils_match_recount(&core);
    assert!(core.undo_action_internal());
    assert_pupils_match_recount(&core);
    assert_eq!(handles(&mut core, first), pupils);
    assert_eq!(core.allocator.buildings[second].enrolled, 0);
    // Without the undo a town goes on with the pupils it has.
    assert!(core.bulldoze_building(first));
    core.step_frame(FRAME_DT_S);
    assert_pupils_match_recount(&core);
}

// Saved in mid-day with pupils and children who ask, the town goes on for thirty days as the
// running one, every school's pupils the same on every frame.
#[test]
fn a_town_saved_with_a_school_continues_identically() {
    let mut town = town_with_a_small_school();
    town.run_days(20);
    let day = town.day();
    run_to_hour(&mut town.core, day, 11);
    let waiting = of_school_age(&town.core)
        .into_iter()
        .filter(|&i| town.core.agents.school_building[i] == usize::MAX)
        .count();
    let enrolled = town.core.allocator.buildings[0].enrolled;
    eprintln!("SCHOOL_SAVE enrolled={enrolled} waiting={waiting}");
    assert!(enrolled > 10);
    assert_growth_continues_after_reload_into(town, self::town);
}

// The class and the profile kind go together; anything else is refused.
#[test]
fn a_school_is_placed_only_with_a_school_profile() {
    let mut core = town().core;
    for (asset, fault) in [
        ("schools:bare", SchoolFault::ProfileKind),
        ("schools:utility", SchoolFault::ProfileKind),
        ("schools:parks", SchoolFault::ServiceClass),
    ] {
        let refused = core.place_service_building_internal(asset, AT[0].0, AT[0].1);
        assert_eq!(
            refused,
            Err(ExplicitServicePlacementRejection::School(fault)),
            "{asset}"
        );
    }
    assert_eq!(place(&mut core, TOWN, AT[0]), 0);
}
