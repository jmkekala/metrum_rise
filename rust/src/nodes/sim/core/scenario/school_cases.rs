// SPDX-License-Identifier: GPL-3.0-or-later

//! Children take places at the city's schools, whose jobs follow their pupils, earn their
//! schooling there and study at a university (`ECON-78`).

use super::balance_cases::assert_growth_continues_after_reload_into;
use super::{GrowthScenario, commit_road};
use crate::assets::asset::AssetManifest;
use crate::nodes::sim::core::frame::FRAME_DT_S;
use crate::nodes::sim::core::populated_city::envelope::MoneyCheck;
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::buildings::allocator::ExplicitServicePlacementRejection;
use crate::simulation::core::phases::PHASES_PER_DAY;
use crate::simulation::core::scheduler::day_of_slot;
use crate::simulation::economy::agents::ages::{age_on, arrival_school_days};
use crate::simulation::economy::agents::tick::estimate_building_origin_trip_seconds;
use crate::simulation::economy::agents::{
    ACTIVITY_SHOPPING, ACTIVITY_WORK, AGE_ADULT, AGE_CHILD, AGE_ELDER, AgentHandle,
};
use crate::simulation::economy::definitions::{
    EducationTier, SchoolingShares, TestEconomy, load_runtime_economy_catalog,
    stand_on_test_economy,
};
use crate::simulation::economy::households::{
    LabourBySchooling, assert_worker_counts_match_assignments, attend_school,
    filled_jobs_by_level, household_is_housed,
};
use crate::simulation::economy::schools::SchoolFault;
use std::collections::{BTreeMap, BTreeSet};

mod walk_cases;

const SMALL: &str = "schools:small";
const TOWN: &str = "schools:town";
const UNIVERSITY: &str = "schools:university";
const PROFESSORS: &str = "schools:professors";
const COLLEGE: &str = "schools:college";
// On the trunk west of the homes, and on a street of its own north-east of them.
const AT: [(f32, f32); 2] = [(-450.0, 8.0), (208.0, 550.0)];

/// A school asset `name` of service class `class` with an economy profile and its workers.
pub(in crate::nodes::sim::core) fn school(
    name: &str,
    class: &str,
    profile: Option<(&str, u32)>,
) -> AssetManifest {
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
        ("professors", "education", Some(("school_professors", 15))),
        ("college", "education", Some(("university_test", 1))),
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

// Every building's number of pupils is its recount, and only children and students, who are in
// the child group, have a place.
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

// The education page is a serial recount: places and pupils of the schools and universities, the
// housed children of school age and adults by schooling, and, counted now, the open jobs by level
// and the housed adults without a job. A workplace shows its workers and funded jobs by level.
fn assert_education_page_matches_recount(core: &mut SimCore) {
    core.demand.count_loaded_labour(&core.allocator, &core.households, &core.fiscal_policy);
    let core = &*core;
    let catalog = load_runtime_economy_catalog().unwrap();
    let day = core.time.day_index;
    let page =
        core.households.education_overview(&core.agents, &core.allocator, &catalog, day);
    let (mut places, mut open) = ([[0; 2]; 2], [0; 3]);
    for (index, b) in core.allocator.buildings.iter().enumerate() {
        let Some(profile) = catalog.profile_by_runtime_id(b.economy_profile_runtime_id) else {
            continue;
        };
        if let Some(school) = profile.school {
            let sum = &mut places[usize::from(school.gives == EducationTier::Higher)];
            sum[0] += school.places;
            sum[1] += pupils_of(core, index).len() as u32;
        }
        if profile.worker_capacity == 0 || b.is_deserted || b.is_under_construction() {
            continue;
        }
        let funded = b.funded_job_capacity.min(profile.worker_capacity);
        if let Some(levels) = filled_jobs_by_level(b, profile, funded) {
            let holders = |level| {
                (0..core.agents.len())
                    .filter(|&i| core.agents.work_building[i] == index)
                    .filter(|&i| usize::from(core.agents.job_level[i]) == level)
                    .count() as u32
            };
            assert_eq!(levels.map(|l| l[0]), [holders(0), holders(1), holders(2)]);
            assert_eq!(levels.iter().map(|l| l[1]).sum::<u32>(), funded);
        }
        let mut free = funded.saturating_sub(b.worker_count);
        for (level, jobs) in b.free_jobs_by_level(profile, funded).into_iter().enumerate() {
            open[level] += jobs.min(free);
            free -= jobs.min(free);
        }
    }
    let shown = [page.schools, page.universities].map(|kind| [kind.places, kind.enrolled]);
    assert_eq!(shown, places, "day {day}");
    assert_eq!(page.population.school_age as usize, of_school_age(core).len(), "day {day}");
    let (mut adults, mut jobless) = ([0; 3], [0; 3]);
    let a = &core.agents;
    for i in (0..a.len())
        .filter(|&i| a.age_group[i] == AGE_ADULT)
        .filter(|&i| {
            (core.households.households.get(a.household_id[i]))
                .is_some_and(|household| household_is_housed(household, &core.allocator))
        })
    {
        adults[usize::from(a.education[i])] += 1;
        jobless[usize::from(a.education[i])] += u32::from(a.work_building[i] == usize::MAX);
    }
    assert_eq!(page.population.adults_by_schooling, adults, "day {day}");
    assert_eq!(core.demand.labour_by_schooling, LabourBySchooling { jobs: open, jobless });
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
    let without_place = |core: &mut SimCore| -> BTreeSet<AgentHandle> {
        (of_school_age(core).into_iter())
            .filter(|&i| core.agents.school_building[i] == usize::MAX)
            .collect::<Vec<_>>()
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
    let (mut before, mut waited) = (BTreeSet::new(), BTreeSet::new());
    let (mut full_days, mut passed_on, mut paid_days, mut waiting_days) = (0, 0, 0, 0);
    let (mut exact_days, mut asked) = (0, BTreeMap::new());
    let mut log = Vec::new();
    for _ in 0..40 {
        // The day hour by hour: whether its crew and the jobs funded for it stayed as they were.
        let staffed = staff(&mut town.core);
        let funded = town.core.allocator.buildings[0].funded_job_capacity;
        let (mut unchanged, start) = (true, town.day());
        while town.day() == start {
            let (day, hour) = (town.day(), town.core.time.minute_of_day / 60);
            let (asking, slot) = (without_place(&mut town.core), town.core.time.absolute_slot());
            run_to_hour(&mut town.core, day + u32::from(hour == 23), (hour + 1) % 24);
            // Who asks in this hour, at its own phase: in vain for sure without a place before
            // and after it, at most also who came or left within the hour.
            let (still, placed) = (without_place(&mut town.core), pupils(&mut town.core));
            for slot in slot + 1..=town.core.time.absolute_slot() {
                let mut phase = Vec::new();
                let daily = (slot % u64::from(PHASES_PER_DAY)) as u32;
                town.core.agents.handles.phases().daily(daily, &mut phase);
                let [least, most] = asked.entry(day_of_slot(slot)).or_insert([0; 2]);
                for child in &phase {
                    let (before, after) = (asking.contains(child), still.contains(child));
                    *least += usize::from(before && after);
                    *most += usize::from((before || after) && !placed.contains(child));
                }
            }
            unchanged &= staff(&mut town.core) == staffed
                && town.core.allocator.buildings[0].funded_job_capacity == funded;
        }
        let now = pupils(&mut town.core);
        let waiting = without_place(&mut town.core);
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
        // Yesterday's refusals are the children who asked in vain, hour by hour.
        let refused = town.core.households.schooling.yesterday.children as usize;
        let [least, most] = asked.remove(&start).unwrap();
        assert!((least..=most).contains(&refused), "day {start}: {refused}, {least} to {most}");
        exact_days += u32::from(least == most && least > 0);
        assert_eq!(town.core.households.schooling.warnings()[0] as usize, refused);
        full_days += u32::from(now.len() == 30);
        waiting_days += u32::from(!waiting.is_empty());
        assert!(school.funded_job_capacity <= 3 && school.worker_count <= 3);
        let wages = core.households.last_day_totals.city_service_wages.total;
        if unchanged && !staffed.is_empty() {
            let level_wages: f32 = staffed
                .iter()
                .map(|&(_, level)| profile.daily_wage(EducationTier::from_u8(level)))
                .sum();
            assert!(
                (wages - level_wages).abs() < 0.01,
                "day {day}: {wages} paid to {staffed:?}, {level_wages} by their levels"
            );
            paid_days += 1;
        }
        log.push((now.len(), waiting.len(), left, school.worker_count, wages));
        assert_education_page_matches_recount(&mut town.core);
        (before, waited) = (now, waiting);
    }
    eprintln!(
        "SMALL_SCHOOL exact={exact_days} full={full_days} passed_on={passed_on} paid={paid_days} waiting={waiting_days} {log:?}"
    );
    assert!(full_days > 10 && passed_on > 10 && waiting_days > 10 && paid_days > 10);
    assert!(exact_days > 10, "days whose refusals the recount fixes exactly");
    // A load counts the children without a place now.
    let core = &mut town.core;
    core.households.open_loaded_schooling_day(
        core.time.day_index,
        &core.agents,
        &core.allocator,
        &catalog,
        core.demand.labour_by_schooling,
    );
    assert_eq!(core.households.schooling.yesterday.children as usize, waited.len());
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

// Whether a day at `school` counts, by the rule read straight from its building and profile.
fn staffed_by_half(core: &SimCore, school: usize) -> bool {
    let building = &core.allocator.buildings[school];
    let catalog = load_runtime_economy_catalog().unwrap();
    let profile = catalog.profile_by_runtime_id(building.economy_profile_runtime_id).unwrap();
    let funded = building.enrolled.div_ceil(10).min(profile.worker_capacity);
    building.worker_count * 2 >= funded
}

// Runs resident `i`'s school day, request and age of the current day, as its daily phase does.
fn live_a_day(core: &mut SimCore, i: usize) {
    let day = core.time.day_index;
    let catalog = load_runtime_economy_catalog().unwrap();
    attend_school(i, day, &mut core.agents, &mut core.allocator, &catalog);
    if core.households.wants_school(i, day, &core.agents, &core.allocator) {
        ask(core, i);
    }
    core.households.age_resident(i, day, &mut core.agents, &mut core.allocator, &catalog);
}

// Makes resident `i` a child of `age` with `education` and `days` school days and a place at
// `school`.
fn make_child(core: &mut SimCore, i: usize, age: i32, education: u8, days: u8, school: usize) {
    core.agents.set_school(i, school, &mut core.allocator);
    let day = core.time.day_index as i32;
    let agents = &mut core.agents.agents;
    agents.age_group[i] = AGE_CHILD;
    agents.birth_day[i] = day - age;
    agents.education[i] = education;
    agents.schooling[i] = days;
    let catalog = load_runtime_economy_catalog().unwrap();
    let household = core.agents.household_id[i];
    core.households.recount_household(household, &core.agents, &core.allocator, &catalog);
}

// A day counts from half of the workers the enrolment funds on, a school's and a university's.
#[test]
fn a_school_day_counts_with_half_the_staff() {
    let (mut core, _) = two_schools();
    let child = of_school_age(&core)[0];
    for (asset, z) in [(TOWN, 480.0), (UNIVERSITY, 620.0)] {
        let school = place(&mut core, asset, (192.0, z));
        core.agents.set_school(child, school, &mut core.allocator);
        for (enrolled, workers, counts) in [
            (1, 0, false),
            (1, 1, true),
            (11, 1, true),
            (21, 1, false),
            (21, 2, true),
            (150, 7, false),
            (150, 8, true),
        ] {
            let building = &mut core.allocator.buildings[school];
            (building.enrolled, building.worker_count) = (enrolled, workers);
            core.agents.agents.schooling[child] = 3;
            let day = core.time.day_index;
            let catalog = load_runtime_economy_catalog().unwrap();
            attend_school(child, day, &mut core.agents, &mut core.allocator, &catalog);
            assert_eq!(
                core.agents.schooling[child],
                3 + u8::from(counts),
                "{asset}: {workers} workers for {enrolled} pupils"
            );
        }
        core.allocator.buildings[school].worker_count = 0;
        core.allocator.count_pupils(&core.agents);
    }
}

// What the days at school and at a university earn, on the birthdays that end them.
#[test]
fn schooling_is_earned_by_nine_days_at_school_and_three_at_a_university() {
    let (mut core, [small, _]) = two_schools();
    let university = place(&mut core, UNIVERSITY, (192.0, 480.0));
    let day = core.time.day_index;
    run_to_hour(&mut core, day, 9);
    let child = of_school_age(&core)[0];
    let none = usize::MAX;
    let mut live = |age, education, days, school, places: bool, workers| {
        make_child(&mut core, child, age, education, days, school);
        core.allocator.buildings[small].worker_count = workers;
        core.allocator.buildings[university].worker_count = workers;
        core.allocator.buildings[university].enrolled = if places { 1 } else { 520 };
        live_a_day(&mut core, child);
        assert!(!core.agents.school_asks[child]);
        let a = &core.agents;
        (a.age_group[child], a.education[child], a.schooling[child], a.school_building[child])
    };
    let (staffed, unstaffed) = (3, 0);
    // At 17 nothing ends, whatever the days.
    assert_eq!(live(17, 0, 9, small, true, staffed), (AGE_CHILD, 0, 10, small));
    // The ninth day may be the last one's.
    assert_eq!(live(18, 0, 8, small, true, staffed), (AGE_CHILD, 1, 0, university));
    assert_eq!(live(18, 0, 8, small, true, unstaffed), (AGE_ADULT, 0, 0, none));
    assert_eq!(live(18, 0, 7, small, true, staffed), (AGE_ADULT, 0, 0, none));
    // Days brought from outside, without a school here.
    assert_eq!(live(18, 0, 9, none, true, staffed), (AGE_CHILD, 1, 0, university));
    // No place: an adult with secondary schooling, at once.
    assert_eq!(live(18, 0, 9, small, false, staffed), (AGE_ADULT, 1, 0, none));
    // A student stays a child until 22, and three days are enough.
    assert_eq!(live(21, 1, 2, university, true, staffed), (AGE_CHILD, 1, 3, university));
    assert_eq!(live(22, 1, 2, university, true, staffed), (AGE_ADULT, 2, 0, none));
    assert_eq!(live(22, 1, 2, university, true, unstaffed), (AGE_ADULT, 1, 0, none));
    // Without its university it is an adult with what it has, and asks for no other.
    assert_eq!(live(20, 1, 2, none, true, staffed), (AGE_ADULT, 1, 0, none));
    assert_eq!(live(21, 1, 3, none, true, staffed), (AGE_ADULT, 2, 0, none));
    // A student whose home changed asks for a university, never for a school.
    core.allocator.buildings[university].enrolled = 0;
    make_child(&mut core, child, 19, 1, 1, university);
    core.agents.agents.school_asks[child] = true;
    live_a_day(&mut core, child);
    assert_eq!(
        (core.agents.school_building[child], core.agents.school_asks[child]),
        (university, false)
    );
}

// An elder's end: with another adult at home the students and a child who finishes school today
// go on; the last one's makes them adults with what they have, so no home is children only.
#[test]
fn students_study_on_while_an_adult_stays_with_them() {
    use crate::simulation::economy::agents::ages::death_age;
    let (mut core, _) = two_schools();
    let university = place(&mut core, UNIVERSITY, (192.0, 480.0));
    let household = (0..core.households.households.len())
        .find(|&h| core.agents.household_members(h).count() >= 4)
        .expect("a family of four");
    let members: Vec<_> = core.agents.household_members(household).collect();
    let day = core.time.day_index;
    for other_adult in [true, false] {
        make_child(&mut core, members[0], 21, 1, 3, university);
        make_child(&mut core, members[1], 18, 0, 8, usize::MAX);
        for &elder in &members[2..] {
            make_child(&mut core, elder, 0, 0, 0, usize::MAX);
            core.agents.agents.age_group[elder] = AGE_ELDER;
            let age = death_age(core.agents.schedule_seed[elder]);
            core.agents.agents.birth_day[elder] = day as i32 - age;
        }
        if other_adult {
            core.agents.agents.age_group[members[3]] = AGE_ADULT;
        }
        live_a_day(&mut core, members[2]);
        let a = &core.agents;
        let now = [0, 1].map(|m| (a.age_group[members[m]], a.education[members[m]]));
        let expected = if other_adult {
            [(AGE_CHILD, 1), (AGE_CHILD, 0)]
        } else {
            [(AGE_ADULT, 2), (AGE_ADULT, 0)]
        };
        assert_eq!(now, expected, "another adult: {other_adult}");
        assert_eq!(a.school_building[members[0]] == university, other_adult);
    }
}

// What a town's residents made of their school days.
#[derive(Debug, Default)]
struct Lives {
    // School days counted, and days at a school that did not count.
    counted: u32,
    missed: u32,
    // Children who turned 18: with nine days, those of them who brought all nine, and without.
    finished: u32,
    brought: u32,
    unschooled: u32,
    // Of the finished: placed at a university.
    placed: u32,
    // Students who turned 22 by the schooling they left with.
    graduated: u32,
    failed: u32,
    // Phases whose school crossed half its staff on their day: either outcome is taken.
    open: u32,
    // Ages of the students seen at the days' ends.
    student_ages: BTreeSet<i32>,
    most_students: usize,
}

// One resident at a day's end.
#[derive(Clone, Copy, Debug)]
struct Resident {
    group: u8,
    education: u8,
    days: u8,
    school: usize,
    birth_day: i32,
}

fn residents(core: &SimCore) -> BTreeMap<u64, Resident> {
    let a = &core.agents;
    (0..a.len())
        .filter(|&i| age_on(a.birth_day[i], 0).is_some())
        .map(|i| {
            let resident = Resident {
                group: a.age_group[i],
                education: a.education[i],
                days: a.schooling[i],
                school: a.school_building[i],
                birth_day: a.birth_day[i],
            };
            (a.handles.handle(i).to_bits(), resident)
        })
        .collect()
}

// Runs `days` days and follows every resident from day's end to day's end: its school day, its
// eighteenth and its twenty-second birthday come out as the staff its school had through the day
// says. On each day every student is a child to its household, nobody with a place works, drives
// or shops, the counts are recounts, the residents changed by the day's born, arrived, died and
// departed, and no money appeared.
fn live(town: &mut GrowthScenario, days: u32) -> Lives {
    let mut lives = Lives::default();
    let mut money = MoneyCheck::new(&town.core);
    let mut before = residents(&town.core);
    let mut brought: BTreeSet<u64> =
        before.iter().filter(|(_, is)| is.days >= 9).map(|(&handle, _)| handle).collect();
    let schools: Vec<_> = (town.core.allocator.buildings.iter().enumerate())
        .filter(|(_, building)| building.asset_id.starts_with("schools:"))
        .map(|(index, building)| (index, building.asset_id.clone()))
        .collect();
    for _ in 0..days {
        let day = town.day();
        // For each school whether a day there counted at the hours' ends: never, always or both.
        let mut staffed: BTreeMap<usize, BTreeSet<bool>> = BTreeMap::new();
        while town.day() == day {
            for (school, asset) in &schools {
                assert_eq!(&town.core.allocator.buildings[*school].asset_id, asset);
                staffed.entry(*school).or_default().insert(staffed_by_half(&town.core, *school));
            }
            let hour = town.core.time.minute_of_day / 60;
            if hour < 23 {
                run_to_hour(&mut town.core, day, hour + 1);
                continue;
            }
            // Slot by slot over midnight: a whole frame would run the new day's first phases, and
            // the residents of those would come out a day older than the day looked at.
            while town.day() == day {
                let last_minute = town.core.time.minute_of_day == 24 * 60 - 1;
                town.core.step_frame(if last_minute { FRAME_DT_S / 16.0 } else { FRAME_DT_S });
            }
        }
        let core = &town.core;
        let now = residents(core);
        let totals = &core.households.last_day_totals;
        let (residual, _) = money.advance(core);
        assert!(residual.abs() < 0.5, "day {day}: {residual} appeared");
        assert_eq!(
            now.len() as i64 - before.len() as i64,
            i64::from(totals.born) + i64::from(totals.arrived)
                - i64::from(totals.died)
                - i64::from(totals.departed),
            "day {day}: {totals:?}"
        );
        assert_pupils_match_recount(core);
        assert_worker_counts_match_assignments(&core.agents, &core.allocator, &core.households);
        let [mut came_of_age, mut retired] = [0; 2];
        let mut students = 0;
        for (handle, is) in &now {
            let age = day as i32 - is.birth_day;
            let Some(was) = before.get(handle) else {
                if is.group == AGE_CHILD {
                    assert_eq!(is.days, arrival_school_days(age), "aged {age}");
                    if is.days >= 9 {
                        brought.insert(*handle);
                    }
                } else {
                    assert_eq!((is.days, is.school), (0, usize::MAX));
                }
                continue;
            };
            came_of_age += u32::from(was.group == AGE_CHILD && is.group == AGE_ADULT);
            retired += u32::from(was.group == AGE_ADULT && is.group == AGE_ELDER);
            if was.group != AGE_CHILD {
                assert_eq!((is.education, is.days, is.school), (was.education, 0, usize::MAX));
                continue;
            }
            // The one phase of `day` it has had since.
            let counts = match staffed.get(&was.school) {
                None => vec![0],
                Some(seen) => seen.iter().map(|&staffed| u8::from(staffed)).collect(),
            };
            lives.open += u32::from(counts.len() > 1);
            if was.school != usize::MAX {
                *if counts == [0] { &mut lives.missed } else { &mut lives.counted } += 1;
            }
            let outcomes = counts.into_iter().map(|more| {
                let days = was.days + more;
                match (was.education, age) {
                    (0, ..=17) => (AGE_CHILD, 0, days),
                    (0, _) if days >= 9 && is.group == AGE_CHILD => (AGE_CHILD, 1, 0),
                    (0, _) => (AGE_ADULT, u8::from(days >= 9), 0),
                    (_, ..=21) => (AGE_CHILD, 1, days),
                    _ => (AGE_ADULT, 1 + u8::from(days >= 3), 0),
                }
            });
            let found = (is.group, is.education, is.days);
            assert!(
                outcomes.clone().any(|outcome| outcome == found),
                "day {day}, aged {age}: {was:?} became {is:?}, not {:?}",
                outcomes.collect::<Vec<_>>()
            );
            if was.education == 0 && age >= 18 {
                if is.education == 1 {
                    lives.finished += 1;
                    lives.brought += u32::from(brought.contains(handle));
                    lives.placed += u32::from(is.group == AGE_CHILD);
                } else {
                    lives.unschooled += 1;
                }
            }
            if was.education == 1 && is.group == AGE_ADULT {
                *if is.education == 2 { &mut lives.graduated } else { &mut lives.failed } += 1;
            }
            if is.education == 1 && is.group == AGE_CHILD {
                assert_ne!(is.school, usize::MAX, "a student has a place");
                lives.student_ages.insert(age);
                students += 1;
            }
        }
        lives.most_students = lives.most_students.max(students);
        assert!(came_of_age <= totals.came_of_age && retired <= totals.retired);
        assert!(totals.came_of_age - came_of_age <= totals.departed + totals.died);
        let a = &core.agents;
        for i in (0..a.len()).filter(|&i| a.school_building[i] != usize::MAX) {
            assert_eq!(a.work_building[i], usize::MAX);
            assert!(!a.has_car[i]);
            assert!(![ACTIVITY_WORK, ACTIVITY_SHOPPING].contains(&a.activity[i]));
        }
        for (h, household) in core.households.households.iter().enumerate() {
            let count = |group| {
                core.agents.household_members(h).filter(|&i| a.age_group[i] == group).count() as u16
            };
            assert_eq!(
                (household.child_count, household.adult_count, household.elder_count),
                (count(AGE_CHILD), count(AGE_ADULT), count(AGE_ELDER)),
                "day {day}: household {h}"
            );
            assert!(count(AGE_ADULT) + count(AGE_ELDER) > 0, "day {day}: household {h}");
        }
        before = now;
    }
    lives
}

// Sixty days with one staffed school for everybody, opened in a town of ten days whose older
// children are too late for nine days: each child's days are the days its school had half its
// staff, and nine of them, no fewer, make its schooling secondary at 18.
#[test]
fn a_staffed_school_gives_its_children_secondary_schooling() {
    let mut town = town();
    town.run_days(10);
    place(&mut town.core, TOWN, AT[0]);
    let lives = live(&mut town, 60);
    eprintln!("ONE_SCHOOL {lives:?} {:?}", town.record());
    assert!(lives.finished - lives.brought > 20 && lives.unschooled > 0);
    assert_eq!((lives.placed, lives.most_students), (0, 0), "there is no university");
}

// Every job of the school asks for higher education, which nobody in this town has: no day
// counts, and nobody has secondary schooling but those who came with nine days.
#[test]
fn a_school_without_half_its_staff_gives_nothing() {
    let mut town = town();
    let professors = SchoolingShares { higher: 100, secondary: 0 };
    let nobody = SchoolingShares::default();
    town.core.demand.set_schooling_for_test("school_professors", professors, nobody);
    place(&mut town.core, PROFESSORS, AT[0]);
    let lives = live(&mut town, 60);
    eprintln!("UNSTAFFED_SCHOOL {lives:?} {:?}", town.record());
    assert_eq!((lives.counted, lives.open), (0, 0));
    assert!(lives.missed > 1_000 && lives.unschooled > 20);
    assert_eq!(lives.finished, lives.brought);
}

// Sixty days with a school and a university of two places: those who finish school while a place
// is free study, the others are adults on that day; three days of four make higher education.
#[test]
fn a_university_takes_those_who_finish_school_while_it_has_places() {
    let mut town = town();
    place(&mut town.core, TOWN, AT[0]);
    place(&mut town.core, COLLEGE, AT[1]);
    let lives = live(&mut town, 60);
    eprintln!("COLLEGE {lives:?} {:?}", town.record());
    assert_eq!(lives.most_students, 2);
    assert!(lives.placed >= 6 && lives.placed + 10 < lives.finished);
    assert!(lives.graduated >= 4);
    assert_eq!(lives.student_ages, BTreeSet::from([18, 19, 20, 21]));
}

// A demolished university's students lose their places, and the undo of the same day gives them
// back, but not to one who has become an adult since; the counts stay the recounts.
#[test]
fn students_lose_a_demolished_university_and_the_undo_returns_them() {
    let (mut core, _) = two_schools();
    let university = place(&mut core, UNIVERSITY, (192.0, 480.0));
    let students = of_school_age(&core);
    for (n, &child) in students.iter().enumerate() {
        let years = (n % 4) as i32;
        make_child(&mut core, child, 18 + years, 1, years as u8, university);
    }
    let students: Vec<_> = students.into_iter().map(|i| core.agents.agent_handle(i)).collect();
    assert!(students.len() >= 10);
    assert_pupils_match_recount(&core);
    assert!(core.bulldoze_building(university));
    assert_pupils_match_recount(&core);
    for (n, &student) in students.iter().enumerate() {
        let i = core.agents.resolve_agent(student).unwrap();
        assert_eq!((core.agents.school_building[i], core.agents.schooling[i]), (usize::MAX, n as u8 % 4));
        if n < 4 {
            live_a_day(&mut core, i);
            assert_eq!(core.agents.age_group[i], AGE_ADULT);
            assert_eq!(core.agents.education[i], 1 + u8::from(n == 3));
        }
    }
    assert!(core.undo_action_internal());
    assert_pupils_match_recount(&core);
    for (n, &student) in students.iter().enumerate() {
        let i = core.agents.resolve_agent(student).unwrap();
        let expected = if n < 4 { (AGE_ADULT, usize::MAX) } else { (AGE_CHILD, university) };
        assert_eq!((core.agents.age_group[i], core.agents.school_building[i]), expected);
    }
    assert_eq!(core.allocator.buildings[university].enrolled as usize, students.len() - 4);
    assert_worker_counts_match_assignments(&core.agents, &core.allocator, &core.households);
    // Without the undo the students are adults after their next daily phase.
    assert!(core.bulldoze_building(university));
    let day = core.time.day_index;
    run_to_hour(&mut core, day + 1, 7);
    assert_pupils_match_recount(&core);
    let a = &core.agents;
    assert!((0..a.len()).all(|i| a.age_group[i] != AGE_CHILD || a.education[i] == 0));
}

// Saved in mid-day with pupils and students of every age, the town goes on for thirty days as
// the running one.
#[test]
fn a_town_saved_with_students_of_every_age_continues_identically() {
    let mut town = town();
    place(&mut town.core, TOWN, AT[0]);
    let university = place(&mut town.core, UNIVERSITY, AT[1]);
    town.run_days(30);
    let ages = |core: &SimCore| -> BTreeSet<i32> {
        (pupils_of(core, university).into_iter())
            .map(|i| core.time.day_index as i32 - core.agents.birth_day[i])
            .collect()
    };
    let end = town.day() + 20;
    loop {
        let day = town.day();
        assert!(day < end, "students of every age by now");
        run_to_hour(&mut town.core, day, 11);
        if [18, 19, 20, 21].iter().all(|age| ages(&town.core).contains(age)) {
            break;
        }
        town.run_days(1);
    }
    eprintln!(
        "STUDENT_SAVE day {} students {} pupils {}",
        town.day(),
        town.core.allocator.buildings[university].enrolled,
        town.core.allocator.buildings[0].enrolled
    );
    assert_growth_continues_after_reload_into(town, self::town);
}
