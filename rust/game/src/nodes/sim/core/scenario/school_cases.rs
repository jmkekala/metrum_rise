// SPDX-License-Identifier: GPL-3.0-or-later

//! Children take places at the city's schools, whose jobs follow their pupils, earn their
//! schooling there and study at a university (`ECON-78`).

use super::school_fixtures::{
    AT, COLLEGE, HOSPITAL, PROFESSORS, SMALL, TOWN, UNIVERSITY, patients_of, place, pupils_of,
    register_hospitals, register_schools, run_to_hour,
};
use super::{GrowthScenario, commit_road};
use crate::nodes::sim::core::frame::{EconomyObserver, FRAME_DT_S};
use crate::nodes::sim::core::populated_city::envelope_fixtures::MoneyCheck;
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::buildings::allocator::ExplicitServicePlacementRejection;
use crate::simulation::core::phases::PHASES_PER_DAY;
use crate::simulation::core::scheduler::day_of_slot;
use crate::simulation::economy::agents::ages::{age_on, arrival_school_days};
use crate::simulation::economy::agents::tick::estimate_building_origin_trip_seconds;
use crate::simulation::economy::building_lifecycle::BuildingLifecycle as _;
use crate::simulation::economy::agents::{
    ACTIVITY_SHOPPING, ACTIVITY_WORK, AGE_ADULT, AGE_CHILD, AGE_ELDER, AgentHandle, NO_BIRTH_DAY,
};
use crate::simulation::economy::definitions::{
    EducationTier, SchoolingShares, TestEconomy, load_runtime_economy_catalog,
    load_runtime_economy_tuning, stand_on_test_economy,
};
use crate::simulation::economy::households::happiness::CityAir;
use crate::simulation::economy::households::{
    CareState, HospitalCard, HospitalState, LabourBySchooling, assert_worker_counts_match_assignments, attend_school,
    filled_jobs_by_level, household_is_housed,
};
use crate::simulation::economy::schools::{HospitalFault, SchoolFault};
use std::collections::{BTreeMap, BTreeSet};

mod ambulance_cases;
mod leaving_cases;
mod walk_cases;

// The starter town with the school assets and a street to the second of `AT`.
fn town() -> GrowthScenario {
    stand_on_test_economy(TestEconomy::SchoolTown);
    let mut town = GrowthScenario::starter_town();
    register_schools(&mut town.core);
    commit_road(&mut town.core, (200.0, 400.0), (200.0, 700.0));
    town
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

// The number of pupils decides the funded jobs, within the workers of the profile, and a
// hospital's patients one each (`CIV-04`): without any it has no worker to pay and draws its idle
// electricity.
#[test]
fn a_schools_jobs_are_one_for_ten_pupils() {
    let mut core = town().core;
    register_hospitals(&mut core);
    let school = place(&mut core, TOWN, AT[0]);
    let university = place(&mut core, UNIVERSITY, AT[1]);
    let hospital = place(&mut core, HOSPITAL, (192.0, 480.0));
    for (pupils, jobs, patients, beds_in_use) in [
        (0, 0, 0, 0),
        (1, 1, 0, 0),
        (10, 1, 0, 0),
        (11, 2, 1, 1),
        (150, 15, 60, 60),
        (400, 15, 70, 60),
        (0, 0, 0, 0),
    ] {
        core.allocator.buildings[hospital].patients = patients;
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
        let building = &core.allocator.buildings[hospital];
        assert_eq!((building.patients, building.funded_job_capacity), (patients, beds_in_use));
        assert_eq!(hospital_card(&core, school), None);
        // Half of the funded jobs, and one short of it.
        let half = beds_in_use.div_ceil(2);
        let too_few = (beds_in_use > 0).then(|| (half - 1, HospitalState::TooFewStaff));
        let enough = if patients == 0 { HospitalState::NoPatients } else { HospitalState::Open };
        for (workers, state) in too_few.into_iter().chain([(half, enough)]) {
            let held = std::mem::replace(&mut core.allocator.buildings[hospital].worker_count, workers);
            let card = hospital_card(&core, hospital).unwrap();
            assert_eq!(card.state, state, "{workers} workers for {patients} patients");
            assert_eq!((card.beds, card.patients, card.ambulances), (60, patients, 0));
            core.allocator.buildings[hospital].worker_count = held;
        }
        let building = &core.allocator.buildings[hospital];
        if pupils == 10 {
            // Six hours of the day it was placed on, all without a patient.
            let used = building.daily_electricity.workplace.consumed_kwh;
            assert!((used - 20.0 * 6.0 / 24.0).abs() < 0.01, "{used} kWh");
            assert_eq!((building.worker_count, building.paid_workers_in_window), (0, 0));
        }
    }
}

// What the inspector of building `building` reads of a hospital.
fn hospital_card(core: &SimCore, building: usize) -> Option<HospitalCard> {
    let catalog = core.demand.runtime_catalog();
    core.households.hospital_card(building, &core.allocator, catalog, &core.parking)
}

// The school with a free place that is the quickest on foot from `home`, by every school.
fn quickest(core: &SimCore, home: usize, schools: &[usize]) -> Option<usize> {
    let free = |&school: &usize| core.allocator.buildings[school].enrolled < 30;
    quickest_on_foot(core, home, schools.iter().copied().filter(free))
}

fn quickest_on_foot(
    core: &SimCore,
    home: usize,
    places: impl Iterator<Item = usize>,
) -> Option<usize> {
    let seconds = |place| {
        estimate_building_origin_trip_seconds(
            home,
            place,
            false,
            &core.allocator,
            &core.transit_network,
            &core.region_graph,
            &core.agents.pathfind_count,
            None,
        )
    };
    places.filter_map(|place| Some((seconds(place)?, place))).min().map(|(_, place)| place)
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

// Asks for a hospital bed for `patient` now, as its hourly phase does.
fn ask_for_a_bed(core: &mut SimCore, patient: usize) {
    assert!(core.households.wants_bed(patient, &core.agents));
    let catalog = load_runtime_economy_catalog().unwrap();
    let mut round = core
        .households
        .open_care(
            core.time.absolute_slot(),
            &mut core.allocator,
            &core.transit_network,
            &core.region_graph,
            &catalog,
            &core.parking,
        )
        .expect("a hospital is known");
    core.households.seek_bed(
        patient,
        &mut round,
        &mut core.agents,
        &mut core.allocator,
        &core.transit_network,
        &core.region_graph,
        &catalog,
    );
    core.households.close_care(round);
}

// Makes up to `count` well residents idle at home ill who are not of school age, of a household each.
fn fall_ill_at_home(core: &mut SimCore, count: usize) -> Vec<usize> {
    let pupils = of_school_age(core);
    let mut households = BTreeSet::new();
    let mut ill = Vec::new();
    for i in 0..core.agents.len() {
        if ill.len() == count || core.agents.ill[i] > 0 || pupils.contains(&i) {
            continue;
        }
        core.agents.agents.ill[i] = 1;
        if core.households.wants_bed(i, &core.agents) && households.insert(core.agents.household_id[i]) {
            core.allocator.count_ill_worker(core.agents.work_building[i], true);
            ill.push(i);
        } else {
            core.agents.agents.ill[i] = 0;
        }
    }
    ill
}

// A town of two schools a day after they opened, both with pupils and free places.
fn two_schools() -> (SimCore, [usize; 2]) {
    two_schools_after(|_| {})
}

// The same town with two hospitals (`CIV-04`) as well, whose indices come first; nobody is ill yet.
fn two_schools_and_hospitals() -> (SimCore, [usize; 2], [usize; 2]) {
    let (mut core, schools) = two_schools_after(|core| {
        register_hospitals(core);
        // As with the schools, the one near the homes gets the higher index.
        place(core, HOSPITAL, (192.0, 480.0));
        place(core, HOSPITAL, (-490.0, 8.0));
    });
    for i in 0..core.agents.len() {
        core.agents.set_care(i, usize::MAX, &mut core.allocator);
        core.agents.agents.ill[i] = 0;
    }
    core.allocator.count_pupils_and_ill(&core.agents);
    let hospitals: Vec<_> = (0..core.allocator.buildings.len())
        .filter(|&i| core.allocator.buildings[i].asset_id == HOSPITAL)
        .collect();
    (core, schools, hospitals.try_into().unwrap())
}

fn two_schools_after(found: impl FnOnce(&mut SimCore)) -> (SimCore, [usize; 2]) {
    let mut town = town();
    town.run_days(12);
    let core = &mut town.core;
    found(core);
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
// left it asks in vain and goes on wanting one. So does each of the ill with the hospitals' beds.
#[test]
fn a_child_gets_the_quickest_school_with_a_free_place() {
    let (mut core, schools, hospitals) = two_schools_and_hospitals();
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
        core.allocator.count_pupils_and_ill(&core.agents);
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

    let ill = fall_ill_at_home(&mut core, 20);
    assert!(ill.len() >= 10);
    let mut first = BTreeSet::new();
    for &patient in &ill {
        let home = core.agents.home_building[patient];
        let own = quickest_on_foot(&core, home, hospitals.into_iter()).unwrap();
        let other = hospitals.into_iter().find(|&hospital| hospital != own).unwrap();
        first.insert(own);
        // With beds in both, in the other alone, in none.
        for (full, given) in [(vec![], own), (vec![own], other), (vec![own, other], usize::MAX)] {
            for hospital in full {
                core.allocator.buildings[hospital].patients = 60;
            }
            ask_for_a_bed(&mut core, patient);
            assert_eq!(core.agents.care_building[patient], given, "patient {patient}");
            core.agents.set_care(patient, usize::MAX, &mut core.allocator);
            core.allocator.count_pupils_and_ill(&core.agents);
        }
        assert!(core.households.wants_bed(patient, &core.agents));
    }
    assert!(first.contains(&hospitals[1]), "by time, not by index");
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
// So with a hospital's patients and their beds (`CIV-04`), and with the ambulances of one with bays.
#[test]
fn pupils_lose_a_demolished_school_and_the_undo_returns_them() {
    let (mut core, [first, second], [near, far]) = two_schools_and_hospitals();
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

    let ill = fall_ill_at_home(&mut core, 20);
    assert!(ill.len() >= 10);
    for &patient in &ill {
        core.agents.set_care(patient, near, &mut core.allocator);
    }
    let handles = |core: &mut SimCore| -> Vec<AgentHandle> {
        patients_of(core, near).into_iter().map(|i| core.agents.agent_handle(i)).collect()
    };
    let recount = |core: &SimCore| {
        assert_worker_counts_match_assignments(&core.agents, &core.allocator, &core.households);
    };
    let patients = handles(&mut core);
    let last = core.allocator.buildings.len() - 1;
    assert!(core.bulldoze_building(near));
    recount(&core);
    assert!(ill.iter().all(|&patient| core.agents.care_building[patient] == usize::MAX));
    // Half of them find the other hospital, and one gets well, before the undo.
    let [found, well] = [&patients[..patients.len() / 2], &patients[patients.len() - 1..]]
        .map(|some| -> Vec<_> { some.iter().map(|&p| core.agents.resolve_agent(p).unwrap()).collect() });
    for patient in found {
        ask_for_a_bed(&mut core, patient);
        assert_eq!(core.agents.care_building[patient], far);
    }
    core.agents.agents.ill[well[0]] = 0;
    core.allocator.count_ill_worker(core.agents.work_building[well[0]], false);
    recount(&core);
    assert!(core.undo_action_internal());
    recount(&core);
    assert_eq!((core.allocator.buildings.len() - 1, handles(&mut core)), (last, patients));
    assert_eq!(core.allocator.buildings[far].patients, 0);

    // Without the undo a town goes on with the pupils and the patients it has.
    for service in [first, near] {
        assert!(core.bulldoze_building(service));
    }
    core.step_frame(FRAME_DT_S);
    assert_pupils_match_recount(&core);
    recount(&core);

    ambulance_cases::whatever_ends_a_fetch_ends_the_wait(&mut core);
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
    register_hospitals(&mut core);
    for (asset, fault) in [
        ("hospitals:bare", HospitalFault::ProfileKind),
        ("hospitals:utility", HospitalFault::ProfileKind),
        ("hospitals:parks", HospitalFault::ServiceClass),
    ] {
        let refused = core.place_service_building_internal(asset, AT[0].0, AT[0].1);
        let fault = ExplicitServicePlacementRejection::Hospital(fault);
        assert_eq!(refused, Err(fault), "{asset}");
    }
    assert_eq!(place(&mut core, TOWN, AT[0]), 0);
    assert_eq!(place(&mut core, HOSPITAL, AT[1]), 1);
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
    let (mut core, [small, _]) = two_schools();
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
        core.allocator.count_pupils_and_ill(&core.agents);
    }
    a_pupil_gains_no_school_day_while_it_is_ill(&mut core, child, small);
}

// `CIV-04`: of eleven days at a staffed school an illness that is healed in a day costs one, one that
// ends by itself five, and neither the place.
fn a_pupil_gains_no_school_day_while_it_is_ill(core: &mut SimCore, child: usize, school: usize) {
    core.allocator.buildings[school].worker_count = 15;
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    for (healed, counted) in [(true, 10), (false, 6)] {
        make_child(core, child, 10, 0, 0, school);
        // Without a birth day it does not fall ill again.
        core.agents.agents.birth_day[child] = NO_BIRTH_DAY;
        for day in 0..11 {
            attend_school(child, day, &mut core.agents, &mut core.allocator, &catalog);
            if day == 3 {
                core.agents.agents.ill[child] = 1;
                continue;
            }
            if healed {
                core.agents.agents.ill[child] = 0;
            }
            let air = CityAir { config: &core.config, smoke: &core.pollution, noise: &core.noise };
            core.households.live_illness(
                child, day, &mut core.agents, &mut core.allocator, air, &catalog, &tuning,
                core.fiscal_policy.hospital_fee, &mut core.treasury.balance,
            );
        }
        let a = &core.agents;
        assert_eq!((a.schooling[child], a.school_building[child]), (counted, school), "{healed}");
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

// The school of each pupil whose school day has been judged, and whether that school had half its
// staff at that moment: the enrolled change through the day, and with them the staff it needs.
#[derive(Default)]
struct SchoolDays(BTreeMap<u64, (usize, bool)>);

impl EconomyObserver for SchoolDays {
    fn school_day_opened(&mut self, core: &SimCore, i: usize) {
        let school = core.agents.school_building[i];
        if school != usize::MAX {
            let handle = core.agents.handles.handle(i).to_bits();
            let day = (school, staffed_by_half(core, school) && core.agents.ill[i] == 0);
            assert_eq!(self.0.insert(handle, day), None, "one school day a day");
        }
    }
}

// The residents with nine school days or more.
fn with_nine_days(core: &SimCore) -> BTreeSet<u64> {
    residents(core).iter().filter(|(_, is)| is.days >= 9).map(|(&handle, _)| handle).collect()
}

// Runs `days` more days, adds them to `lives` and follows every resident from day's end to day's end:
// its school day, its eighteenth and its twenty-second birthday come out as the staff its school had
// and its own illness (`CIV-04`) when its day was judged say. `brought` holds who had nine school
// days before its first day here. On each day every student is a child to its household, nobody with
// a place works, drives or shops, the counts are recounts, the residents changed by the day's born,
// arrived, died and departed, and no money appeared.
fn live(town: &mut GrowthScenario, days: u32, lives: &mut Lives, brought: &mut BTreeSet<u64>) {
    let mut money = MoneyCheck::new(&town.core);
    let mut before = residents(&town.core);
    let today = &town.core.households.day_totals;
    let mut opened = [today.came_of_age, today.retired];
    for _ in 0..days {
        let day = town.day();
        let mut school_days = SchoolDays::default();
        // Slot by slot over midnight: a whole frame would run the new day's first phases, and
        // the residents of those would come out a day older than the day looked at.
        while town.day() == day {
            let last_minute = town.core.time.minute_of_day == 24 * 60 - 1;
            let frame = if last_minute { FRAME_DT_S / 16.0 } else { FRAME_DT_S };
            town.core.step_frame_observed(frame, &mut school_days);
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
            let counts = match school_days.0.get(handle) {
                Some(&(school, staffed)) => {
                    assert_eq!(school, was.school, "day {day}, aged {age}");
                    staffed
                }
                // The end of the last elder at home made it an adult before its own day.
                None => {
                    assert!(
                        was.school == usize::MAX || (age >= 18 && is.group == AGE_ADULT),
                        "day {day}, aged {age}: {was:?} became {is:?} without a school day"
                    );
                    false
                }
            };
            if was.school != usize::MAX {
                *if counts { &mut lives.counted } else { &mut lives.missed } += 1;
            }
            let days = was.days + u8::from(counts);
            let outcome = match (was.education, age) {
                (0, ..=17) => (AGE_CHILD, 0, days),
                (0, _) if days >= 9 && is.group == AGE_CHILD => (AGE_CHILD, 1, 0),
                (0, _) => (AGE_ADULT, u8::from(days >= 9), 0),
                (_, ..=21) => (AGE_CHILD, 1, days),
                _ => (AGE_ADULT, 1 + u8::from(days >= 3), 0),
            };
            assert_eq!(
                (is.group, is.education, is.days),
                outcome,
                "day {day}, aged {age}: {was:?} became {is:?}"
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
        // Midnight's own slot closes the day and then runs the first residents' phases of the next.
        let open = [core.households.day_totals.came_of_age, core.households.day_totals.retired];
        let adults = totals.came_of_age + open[0] - opened[0];
        assert!(came_of_age <= adults && retired <= totals.retired + open[1] - opened[1]);
        assert!(adults - came_of_age <= totals.departed + totals.died);
        opened = open;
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
}

// Sixty days with one staffed school for everybody, opened in a town of ten days whose older
// children are too late for nine days: each child's days are the days its school had half its
// staff, and nine of them, no fewer, make its schooling secondary at 18. Everybody is an adult on that
// day until a university of two places opens; then those who finish school while a place is free
// study, and three days of four make higher education.
#[test]
fn a_town_schools_its_children_and_its_university_takes_two_at_a_time() {
    let mut town = town();
    town.run_days(10);
    place(&mut town.core, TOWN, AT[0]);
    let (mut lives, mut brought) = (Lives::default(), with_nine_days(&town.core));
    live(&mut town, 15, &mut lives, &mut brought);
    let finished = lives.finished;
    assert!(finished > 0, "nobody finished school before the university: {lives:?}");
    assert_eq!((lives.placed, lives.most_students), (0, 0), "there is no university");
    place(&mut town.core, COLLEGE, AT[1]);
    live(&mut town, 45, &mut lives, &mut brought);
    eprintln!("SCHOOL_AND_COLLEGE finished_before={finished} {lives:?} {:?}", town.record());
    assert!(lives.finished - lives.brought > 20 && lives.unschooled > 0);
    assert_eq!(lives.most_students, 2);
    assert!(lives.placed >= 6 && lives.placed + 10 < lives.finished - finished);
    assert!(lives.graduated >= 4);
    assert_eq!(lives.student_ages, BTreeSet::from([18, 19, 20, 21]));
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
    let (mut lives, mut brought) = (Lives::default(), with_nine_days(&town.core));
    live(&mut town, 60, &mut lives, &mut brought);
    eprintln!("UNSTAFFED_SCHOOL {lives:?} {:?}", town.record());
    assert_eq!(lives.counted, 0);
    assert!(lives.missed > 1_000 && lives.unschooled > 20);
    assert_eq!(lives.finished, lives.brought);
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
