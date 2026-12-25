// SPDX-License-Identifier: GPL-3.0-or-later

//! Pupils and students walk to their school and home again (`ECON-78`, round AE-S2), on the
//! schedule that sends workers to work.

use super::*;
use crate::simulation::economy::agents::tick::probe_tally;
use crate::simulation::economy::agents::walker_gait::walker_pace;
use crate::simulation::economy::agents::{
    ACTIVITY_HOME, ACTIVITY_SCHOOL, MODE_WALK, TRANSIT_IN_BUILDING,
};

const DAY: u32 = 24 * 60;
const OPEN: u32 = 8 * 60;
const LAST_ARRIVAL: u32 = 9 * 60;

// One pupil's way to school and back, in minutes since day 0.
#[derive(Clone, Copy, Debug)]
struct Walk {
    // The minute of the day its seed gives it to be there, whether it had its place and home at
    // midnight already, and its pace: the estimate it leaves by is a mean walker's.
    due: u32,
    settled: bool,
    pace: f32,
    left: u32,
    arrived: Option<u32>,
    released: Option<u32>,
    home: u32,
}

impl Walk {
    // Minutes on foot to school.
    fn minutes(&self) -> u32 {
        self.arrived.map_or(u32::MAX, |arrived| arrived - self.left)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Place {
    Home,
    School,
    Away,
}

// What a pupil was about as the last frame ended.
struct Watched {
    home: usize,
    school: usize,
    place: Place,
    walk: Option<Walk>,
}

fn minutes(core: &SimCore) -> u32 {
    core.time.day_index * DAY + u32::from(core.time.minute_of_day)
}

fn inside(core: &SimCore, i: usize, building: usize) -> bool {
    core.agents.transit[i] == TRANSIT_IN_BUILDING && core.agents.current_building[i] == building
}

// Steps to midnight of `days` days and returns every walk to school and home of a pupil that kept
// its place and its home meanwhile, and how many days such pupils had. No child is ever in a car
// and nobody without business there is left in a school.
fn follow(core: &mut SimCore, days: u32) -> (Vec<Walk>, u32) {
    let end = core.time.day_index + days;
    let (mut walks, mut pupil_days) = (Vec::new(), 0);
    let mut watched: BTreeMap<u64, Watched> = BTreeMap::new();
    let mut left_over: BTreeMap<u64, u32> = BTreeMap::new();
    let mut since_midnight = BTreeMap::new();
    while core.time.day_index < end {
        let day = core.time.day_index;
        core.step_frame(FRAME_DT_S);
        let now = minutes(core);
        let a = &core.agents;
        let mut pupils = BTreeMap::new();
        for i in 0..a.len() {
            if a.age_group[i] != AGE_CHILD || a.household_id[i] == usize::MAX {
                continue;
            }
            assert!(a.transit[i] == TRANSIT_IN_BUILDING || a.transit_mode[i] == MODE_WALK);
            assert!(!a.has_car[i]);
            let (home, school) = (a.home_building[i], a.school_building[i]);
            if school == usize::MAX || home == usize::MAX {
                continue;
            }
            let handle = a.handles.handle(i).to_bits();
            pupils.insert(handle, (home, school));
            let place = if inside(core, i, home) {
                Place::Home
            } else if inside(core, i, school) {
                Place::School
            } else {
                Place::Away
            };
            let fresh = || Watched { home, school, place, walk: None };
            let was = watched.entry(handle).or_insert_with(fresh);
            if (was.home, was.school) != (home, school) {
                *was = fresh();
            }
            match (was.place, place) {
                (Place::Home, Place::Away) => {
                    let seed = a.schedule_seed[i];
                    was.walk = Some(Walk {
                        due: OPEN + (seed ^ "school_day".len() as u32) % (LAST_ARRIVAL - OPEN),
                        settled: since_midnight.get(&handle) == Some(&(home, school)),
                        pace: walker_pace(seed),
                        left: now,
                        arrived: None,
                        released: None,
                        home: 0,
                    });
                }
                (Place::Away, Place::School) => {
                    if let Some(walk) = &mut was.walk {
                        walk.arrived = Some(now);
                    }
                }
                (Place::School, Place::Away) => {
                    if let Some(walk) = &mut was.walk {
                        walk.released = Some(now);
                    }
                }
                (Place::Away, Place::Home) => {
                    walks.extend(was.walk.take().map(|walk| Walk { home: now, ..walk }));
                }
                _ => {}
            }
            was.place = place;
        }
        watched.retain(|handle, _| pupils.contains_key(handle));
        // A resident in a school that is not its own any more is on its way out.
        let mut still = BTreeMap::new();
        for i in 0..a.len() {
            let here = a.current_building[i];
            if a.transit[i] != TRANSIT_IN_BUILDING
                || a.household_id[i] == usize::MAX
                || a.home_building[i] == usize::MAX
                || !core.allocator.buildings.get(here).is_some_and(|b| b.asset_id.starts_with("schools:"))
                || [a.school_building[i], a.work_building[i]].contains(&here)
            {
                continue;
            }
            let handle = a.handles.handle(i).to_bits();
            let since = left_over.get(&handle).copied().unwrap_or(now);
            assert!(now - since <= 5, "resident {i} stays in school {here} since {since}, now {now}");
            still.insert(handle, since);
        }
        left_over = still;
        if core.time.day_index > day {
            pupil_days +=
                since_midnight.iter().filter(|(handle, at)| pupils.get(handle) == Some(at)).count();
            since_midnight = pupils;
        }
    }
    (walks, pupil_days as u32)
}

fn town_with_a_school_and_a_university() -> SimCore {
    let mut town = town();
    place(&mut town.core, TOWN, AT[0]);
    place(&mut town.core, UNIVERSITY, AT[1]);
    town.run_days(12);
    town.core
}

// How the walks went, longest first, and the walkers' failed trips.
fn report(name: &str, walks: &[Walk], pupil_days: u32) {
    let done: Vec<_> = walks.iter().filter(|walk| walk.arrived.is_some()).collect();
    let arrival = |walk: &Walk| walk.arrived.unwrap() % DAY;
    let count = |test: &dyn Fn(&Walk) -> bool| done.iter().filter(|walk| test(walk)).count();
    let mut longest: Vec<_> =
        done.iter().map(|walk| (walk.minutes(), arrival(walk), walk.home % DAY)).collect();
    longest.sort_unstable_by(|a, b| b.cmp(a));
    eprintln!(
        "SCHOOL_WALKS {name} pupil_days {pupil_days} walks {} arrived {} in_window {} early {} late {} home_same_day {} home_by_18 {} mean {:.1} longest(minutes,arrival,home) {:?}",
        walks.len(),
        done.len(),
        count(&|walk| (OPEN..=LAST_ARRIVAL).contains(&arrival(walk))),
        count(&|walk| arrival(walk) < OPEN),
        count(&|walk| arrival(walk) > LAST_ARRIVAL),
        count(&|walk| walk.home / DAY == walk.arrived.unwrap() / DAY),
        count(&|walk| walk.home / DAY == walk.arrived.unwrap() / DAY && walk.home % DAY < 18 * 60),
        done.iter().map(|walk| f64::from(walk.minutes())).sum::<f64>() / done.len().max(1) as f64,
        &longest[..longest.len().min(12)],
    );
    // Of the pupils who had their place since midnight, by length: walks, those that ended before
    // eight and after nine, the most minutes off the authored one, and the most left of that when
    // the walker's own pace is taken for the mean one the estimate reads.
    let mut off: BTreeMap<u32, (u32, u32, u32, u32, u32)> = BTreeMap::new();
    for walk in done.iter().filter(|walk| walk.settled) {
        let slip = f64::from(arrival(walk)) - f64::from(walk.due);
        let by_pace = f64::from(walk.minutes()) * (1.0 - f64::from(walk.pace));
        let row = off.entry(walk.minutes() / 60 * 60).or_default();
        row.0 += 1;
        row.1 += u32::from(arrival(walk) < OPEN);
        row.2 += u32::from(arrival(walk) > LAST_ARRIVAL);
        row.3 = row.3.max(slip.abs().round() as u32);
        row.4 = row.4.max((slip - by_pace).abs().round() as u32);
        assert!((slip - by_pace).abs() <= 20.0, "{walk:?} {slip} off, {by_pace} by its pace");
    }
    eprintln!("SCHOOL_WALKS {name} settled, by minutes (walks, early, late, off, off less pace) {off:?}");
    let unsettled: Vec<_> = done.iter().filter(|walk| !walk.settled).collect();
    eprintln!(
        "SCHOOL_WALKS {name} on the day of the place or home {} of them outside {}",
        unsettled.len(),
        unsettled.iter().filter(|walk| !(OPEN..=LAST_ARRIVAL).contains(&arrival(walk))).count(),
    );
    let (tally, samples) = probe_tally::take();
    eprintln!("SCHOOL_WALKS {name} failures {tally:?} {samples:?}");
}

// Thirty days of a town with a school and a university: every pupil and student walks there and
// home again on every day of its place.
#[test]
fn pupils_and_students_walk_to_school_and_home() {
    probe_tally::enable();
    let mut core = town_with_a_school_and_a_university();
    probe_tally::take();
    let (walks, pupil_days) = follow(&mut core, 30);
    assert_pupils_match_recount(&core);
    report("walking", &walks, pupil_days);
    assert!(walks.iter().all(|walk| walk.home / DAY == walk.left / DAY), "home the same day");
    assert!(pupil_days > 1_000);
    assert!(walks.len() as u32 >= pupil_days);

    let mut core = town_with_a_school_and_a_university();
    core.agents.pupils_stay_home = true;
    probe_tally::take();
    let (walks, pupil_days) = follow(&mut core, 30);
    report("at home", &walks, pupil_days);
    assert!(walks.is_empty(), "the switch keeps them at home");
}

// The same town with its pupils walking and at home, side by side: what differs first.
#[test]
fn the_school_days_do_not_read_the_walks() {
    let mut walking = town_with_a_school_and_a_university();
    let mut control = town_with_a_school_and_a_university();
    control.agents.pupils_stay_home = true;
    let start = minutes(&walking);
    let mut first: BTreeMap<&str, u32> = BTreeMap::new();
    while minutes(&walking) < start + 10 * DAY {
        walking.step_frame(FRAME_DT_S);
        control.step_frame(FRAME_DT_S);
        let after = minutes(&walking) - start;
        let (a, b) = (&walking.agents, &control.agents);
        let mut differs = |what, differs: bool| {
            if differs {
                first.entry(what).or_insert(after);
            }
        };
        differs("residents", a.household_id != b.household_id);
        differs("school", a.school_building != b.school_building);
        differs("schooling", (&a.schooling, &a.education) != (&b.schooling, &b.education));
        differs("jobs", a.work_building != b.work_building);
        if a.len() == b.len() {
            let adults = || (0..a.len()).filter(|&i| a.age_group[i] != AGE_CHILD);
            differs("adults' place", adults().any(|i| {
                (a.current_building[i], a.transit[i]) != (b.current_building[i], b.transit[i])
            }));
            differs("adults' position", adults().any(|i| {
                (a.pos_x[i].to_bits(), a.pos_y[i].to_bits())
                    != (b.pos_x[i].to_bits(), b.pos_y[i].to_bits())
            }));
            differs("children's place", (0..a.len()).any(|i| {
                a.age_group[i] == AGE_CHILD && a.current_building[i] != b.current_building[i]
            }));
        }
        let books = |core: &SimCore| -> Vec<_> {
            (core.households.households.iter())
                .map(|h| (h.budget.to_bits(), h.stock.to_bits(), h.member_count))
                .collect()
        };
        differs("household books", books(&walking) != books(&control));
        let tills = |core: &SimCore| -> Vec<_> {
            (core.allocator.buildings.iter())
                .map(|b| (b.operating_budget.to_bits(), b.worker_count, b.enrolled))
                .collect()
        };
        differs("business books", tills(&walking) != tills(&control));
    }
    let mut order: Vec<_> = first.iter().map(|(what, at)| (*at, *what)).collect();
    order.sort_unstable();
    eprintln!("SCHOOL_WALKS first differences after minutes from {start} {order:?}");
    let at = |what| first.get(what).copied().unwrap_or(u32::MAX);
    assert!(at("children's place") < DAY, "they walk");
    let touched = at("adults' position").min(at("adults' place"));
    for what in ["residents", "school", "schooling", "household books", "business books", "jobs"] {
        assert!(at(what) >= touched, "{what} differs before any adult was met: {order:?}");
    }
}

// Pupils who are on the way at half past eight and at school at eleven, from a save of each.
#[test]
fn a_town_saved_while_its_pupils_walk_continues_identically() {
    let mut core = town_with_a_school_and_a_university();
    let day = core.time.day_index;
    run_to_hour(&mut core, day, 8);
    while core.time.minute_of_day < 8 * 60 + 30 {
        core.step_frame(FRAME_DT_S);
    }
    let count = |walks: bool| {
        (0..core.agents.len())
            .filter(|&i| {
                let school = core.agents.school_building[i];
                core.agents.activity[i] == ACTIVITY_SCHOOL
                    && walks != (school != usize::MAX && inside(&core, i, school))
            })
            .count()
    };
    let (walking, there) = (count(true), count(false));
    eprintln!("SCHOOL_WALKS at 08:30 walking {walking} at school {there}");
    assert!(walking > 0 && there > 0);
    assert_growth_continues_after_reload_into(GrowthScenario { core, departures: 0 }, town);
}

// At eleven, pupils in their schools: the end of a place takes its pupil home as the end of a job
// takes a worker, whatever ended it, and the town goes on from a save as it runs.
#[test]
fn whatever_ends_a_place_takes_its_pupil_home() {
    let (mut core, [first, second]) = two_schools();
    for child in of_school_age(&core) {
        ask(&mut core, child);
    }
    let day = core.time.day_index;
    run_to_hour(&mut core, day, 11);
    let at_school = |core: &SimCore, school| -> Vec<usize> {
        pupils_of(core, school).into_iter().filter(|&i| inside(core, i, school)).collect()
    };
    let there = at_school(&core, second);
    let far = at_school(&core, first);
    eprintln!("SCHOOL_WALKS at 11:00 {} and {} at school", there.len(), far.len());
    assert!(there.len() >= 6 && !far.is_empty());
    let handle = |core: &SimCore, i: usize| core.agents.handles.handle(i);

    // Eighteen today, without days enough: an adult, out of school.
    let grown = there[0];
    let days = core.agents.schooling[grown];
    core.agents.agents.birth_day[grown] = day as i32 - 18;
    core.agents.agents.schooling[grown] = days.min(3);
    live_a_day(&mut core, grown);
    assert_eq!((core.agents.age_group[grown], core.agents.school_building[grown]), (AGE_ADULT, usize::MAX));
    let grown = handle(&core, grown);
    // A place at the other school from now on.
    let moved = handle(&core, there[1]);
    core.agents.set_school(there[1], first, &mut core.allocator);
    // A household that leaves the city.
    let left = there[2];
    let household = core.agents.household_id[left];
    let left = handle(&core, left);
    let residents = core.agents.len();
    let removed = core.households.remove_households(
        &mut vec![household],
        &mut core.agents,
        &mut core.allocator,
    );
    assert_eq!(removed, 1);
    assert!(core.agents.len() < residents && core.agents.resolve_agent(left).is_none());
    assert_pupils_match_recount(&core);
    // A home that goes while its child is at school.
    let homeless = at_school(&core, second)[1];
    let home = core.agents.home_building[homeless];
    let homeless = handle(&core, homeless);
    assert!(core.bulldoze_building(home));
    let last = core.allocator.buildings.len();
    // The last building took the home's index.
    let resolve = |school: usize| if school == last { home } else { school };
    let (first, second) = (resolve(first), resolve(second));
    assert_pupils_match_recount(&core);

    // The school itself, with those in it and one on its way.
    let mut pupils: Vec<_> =
        pupils_of(&core, second).into_iter().map(|i| handle(&core, i)).collect();
    pupils.extend([grown, moved, homeless]);
    pupils.extend(pupils_of(&core, first).into_iter().take(3).map(|i| handle(&core, i)));
    assert!(core.bulldoze_building(second));
    let last = core.allocator.buildings.len();
    let first = if first == last { second } else { first };
    assert_eq!(core.allocator.buildings[first].asset_id, SMALL);
    assert_pupils_match_recount(&core);
    run_to_hour(&mut core, day, 23);
    for pupil in pupils {
        let i = core.agents.resolve_agent(pupil).unwrap();
        let home = core.agents.home_building[i];
        assert!(
            home == usize::MAX || inside(&core, i, home) || core.agents.activity[i] != ACTIVITY_SCHOOL,
            "{i} is not home: {:?}",
            (home, core.agents.current_building[i], core.agents.transit[i], core.agents.activity[i])
        );
        if core.agents.age_group[i] == AGE_CHILD && home != usize::MAX {
            assert!(inside(&core, i, home), "child {i}");
            assert_eq!(core.agents.activity[i], ACTIVITY_HOME);
        }
    }
    // The other school the next day, demolished at eleven too, saved in the same minute.
    run_to_hour(&mut core, day + 1, 11);
    assert!(!at_school(&core, first).is_empty());
    assert!(core.bulldoze_building(first));
    assert_pupils_match_recount(&core);
    assert_growth_continues_after_reload_into(GrowthScenario { core, departures: 0 }, town);
}

// The undo of a demolition at eleven puts its pupils back into the school, and they go home in the
// afternoon.
#[test]
fn the_undo_of_a_demolished_school_returns_the_pupils_inside() {
    let (mut core, [_, second]) = two_schools();
    for child in of_school_age(&core) {
        ask(&mut core, child);
    }
    let day = core.time.day_index;
    run_to_hour(&mut core, day, 11);
    let there: Vec<_> =
        pupils_of(&core, second).into_iter().filter(|&i| inside(&core, i, second)).collect();
    assert!(there.len() > 5);
    let there: Vec<_> = there.into_iter().map(|i| core.agents.handles.handle(i)).collect();
    assert!(core.bulldoze_building(second));
    for _ in 0..20 {
        core.step_frame(FRAME_DT_S);
    }
    assert!(core.undo_action_internal());
    assert_pupils_match_recount(&core);
    for &pupil in &there {
        let i = core.agents.resolve_agent(pupil).unwrap();
        assert!(core.agents.school_building[i] == second && inside(&core, i, second));
    }
    run_to_hour(&mut core, day, 23);
    for pupil in there {
        let i = core.agents.resolve_agent(pupil).unwrap();
        assert!(inside(&core, i, core.agents.home_building[i]), "pupil {i}");
    }
}
