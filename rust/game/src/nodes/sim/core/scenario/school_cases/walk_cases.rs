// SPDX-License-Identifier: GPL-3.0-or-later

//! Pupils and students walk to their school and home again (`ECON-78`, round AE-S2), on the
//! schedule that sends workers to work.

use super::*;
use crate::simulation::economy::agents::tick::probe_tally;
use crate::simulation::economy::agents::{
    ACTIVITY_CARE, ACTIVITY_HOME, ACTIVITY_SCHOOL, MODE_WALK, TRANSIT_IN_BUILDING,
};

const DAY: u32 = 24 * 60;
const OPEN: u32 = 8 * 60;
const LAST_ARRIVAL: u32 = 9 * 60;
// The profile's arrival window keeps this many minutes from both.
const MARGIN: u32 = 5;

// One pupil's way to school and back, in minutes since day 0.
#[derive(Clone, Copy, Debug)]
struct Walk {
    // The minute of the day its seed gives it to be there, whether it had its place and home at
    // midnight already and was well (who recovers in the morning, `CIV-04`, leaves at once and may
    // be late), and the seconds it stood on the way there.
    due: u32,
    settled: bool,
    stood_s: f32,
    // By bicycle, which no plan knows of.
    rides: bool,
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
    at: (f32, f32),
    walk: Option<Walk>,
}

fn minutes(core: &SimCore) -> u32 {
    core.time.day_index * DAY + u32::from(core.time.minute_of_day)
}

fn inside(core: &SimCore, i: usize, building: usize) -> bool {
    core.agents.transit[i] == TRANSIT_IN_BUILDING && core.agents.current_building[i] == building
}

// The walkers whose path ended with no trip to go on with, by what they were about and what of
// them changed since they were last indoors.
#[derive(Default)]
struct PathEnds {
    // Every resident's group, home, school and work as the last frame ended, and what changed.
    residents: BTreeMap<u64, ([usize; 4], Vec<&'static str>)>,
    handles: Vec<u64>,
    causes: BTreeMap<(String, Vec<&'static str>), u32>,
    tally: probe_tally::Tally,
}

impl PathEnds {
    // Reads what the frame just stepped changed and which walkers' paths ended in it.
    fn note(&mut self, core: &SimCore) {
        let a = &core.agents;
        let handles: Vec<_> = (0..a.len()).map(|i| a.handles.handle(i).to_bits()).collect();
        for (i, &handle) in handles.iter().enumerate() {
            let now = [
                usize::from(a.age_group[i]),
                a.home_building[i],
                a.school_building[i],
                a.work_building[i],
            ];
            let (was, changes) = self.residents.entry(handle).or_insert((now, Vec::new()));
            for (n, what) in ["age group", "home", "school", "job"].into_iter().enumerate() {
                if was[n] != now[n] && !changes.contains(&what) {
                    changes.push(what);
                }
            }
            *was = now;
        }
        let (tally, samples) = probe_tally::take();
        for (key, count) in tally {
            *self.tally.entry(key).or_default() += count;
        }
        for line in samples.iter().filter(|line| line.starts_with("END-OF-PATH")) {
            let word = |after: &str| {
                let mut words = line.split(' ').skip_while(|word| *word != after);
                words.nth(1).unwrap().to_owned()
            };
            let i: usize = word("agent").parse().unwrap();
            let handle = self.handles.get(i).copied().unwrap_or(u64::MAX);
            let changes = self.residents.get(&handle).map(|(_, changes)| changes.clone());
            let about = format!("activity {}", word("activity"));
            *self.causes.entry((about, changes.unwrap_or_default())).or_default() += 1;
        }
        for (i, handle) in handles.iter().enumerate() {
            if a.transit[i] == TRANSIT_IN_BUILDING {
                self.residents.get_mut(handle).unwrap().1.clear();
            }
        }
        self.handles = handles;
    }
}

// Steps to midnight of `days` days and returns every walk to school and home of a pupil that kept
// its place and its home meanwhile, and how many days such pupils had. No child is ever in a car
// and nobody without business there is left in a school.
fn follow(core: &mut SimCore, days: u32, ends: &mut PathEnds) -> (Vec<Walk>, u32) {
    let end = core.time.day_index + days;
    let (mut walks, mut pupil_days) = (Vec::new(), 0);
    let mut watched: BTreeMap<u64, Watched> = BTreeMap::new();
    let mut left_over: BTreeMap<u64, u32> = BTreeMap::new();
    let mut since_midnight = BTreeMap::new();
    let mut ill_at_midnight = BTreeSet::new();
    while core.time.day_index < end {
        let day = core.time.day_index;
        core.step_frame(FRAME_DT_S);
        ends.note(core);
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
            let at = (a.pos_x[i], a.pos_y[i]);
            let fresh = || Watched { home, school, place, at, walk: None };
            let was = watched.entry(handle).or_insert_with(fresh);
            if (was.home, was.school) != (home, school) {
                *was = fresh();
            }
            match (was.place, place) {
                (Place::Home, Place::Away) => {
                    let seed = a.schedule_seed[i];
                    was.walk = Some(Walk {
                        due: OPEN
                            + MARGIN
                            + (seed ^ "school_day".len() as u32)
                                % (LAST_ARRIVAL - OPEN - 2 * MARGIN),
                        settled: since_midnight.get(&handle) == Some(&(home, school))
                            && !ill_at_midnight.contains(&handle),
                        stood_s: 0.0,
                        rides: a.cycling[i],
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
                (Place::Away, Place::Away) if was.at == at => {
                    if let Some(walk) = was.walk.as_mut().filter(|walk| walk.arrived.is_none()) {
                        walk.stood_s += FRAME_DT_S as f32 * core.time.speed_multiplier;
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
            (was.place, was.at) = (place, at);
        }
        watched.retain(|handle, _| pupils.contains_key(handle));
        // A resident in a school that is not its own any more is on its way out, but for a teacher
        // held there to shop, who keeps the trip when the job ends (`ECON-38`).
        let mut still = BTreeMap::new();
        for i in 0..a.len() {
            let here = a.current_building[i];
            if a.transit[i] != TRANSIT_IN_BUILDING
                || a.household_id[i] == usize::MAX
                || a.home_building[i] == usize::MAX
                || !core.allocator.buildings.get(here).is_some_and(|b| b.asset_id.starts_with("schools:"))
                || [a.school_building[i], a.work_building[i]].contains(&here)
                || a.held_at_work(i)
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
            ill_at_midnight = (0..a.len())
                .filter(|&i| a.ill[i] > 0)
                .map(|i| a.handles.handle(i).to_bits())
                .collect();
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
fn report(name: &str, walks: &[Walk], pupil_days: u32, ends: &PathEnds) {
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
    // Of the pupils who had their place and were well since midnight, by length: walks, those that
    // ended before eight and after nine, and the most minutes off the authored one.
    let mut off: BTreeMap<u32, (u32, u32, u32, u32)> = BTreeMap::new();
    let mut outside = BTreeMap::new();
    for walk in done.iter().filter(|walk| walk.settled) {
        let slip = arrival(walk) as i32 - walk.due as i32;
        let row = off.entry(walk.minutes() / 60 * 60).or_default();
        let (early, late) = (arrival(walk) < OPEN, arrival(walk) > LAST_ARRIVAL);
        row.0 += 1;
        row.1 += u32::from(early);
        row.2 += u32::from(late);
        row.3 = row.3.max(slip.unsigned_abs());
        if early || late {
            *outside.entry((slip, walk.stood_s.round() as u32)).or_insert(0) += 1;
        }
        // A rider sets off as for the walk (`ROAD-153`) and goes at most twice as fast, so it saves
        // no more minutes than it rides.
        let saved = if walk.rides { walk.minutes() as i32 } else { 0 };
        assert!((-20 - saved..=20).contains(&slip), "{walk:?} {slip} off");
    }
    eprintln!("SCHOOL_WALKS {name} settled, by minutes (walks, early, late, most off) {off:?}");
    eprintln!("SCHOOL_WALKS {name} settled and outside, by (minutes off, seconds it stood) {outside:?}");
    let unsettled: Vec<_> = done.iter().filter(|walk| !walk.settled).collect();
    eprintln!(
        "SCHOOL_WALKS {name} on the day of the place, home or recovery {} of them outside {}",
        unsettled.len(),
        unsettled.iter().filter(|walk| !(OPEN..=LAST_ARRIVAL).contains(&arrival(walk))).count(),
    );
    eprintln!("SCHOOL_WALKS {name} failures {:?}", ends.tally);
    eprintln!("SCHOOL_WALKS {name} walkers' path ends by cause {:?}", ends.causes);
}

// Thirty days of a town with a school and a university: every pupil and student walks there and
// home again on every day of its place.
#[test]
fn pupils_and_students_walk_to_school_and_home() {
    probe_tally::enable();
    let mut core = town_with_a_school_and_a_university();
    probe_tally::take();
    let mut ends = PathEnds::default();
    let (walks, pupil_days) = follow(&mut core, 30, &mut ends);
    assert_pupils_match_recount(&core);
    report("walking", &walks, pupil_days, &ends);
    assert!(walks.iter().all(|walk| walk.home / DAY == walk.left / DAY), "home the same day");
    assert!(pupil_days > 1_000);
    assert!(walks.len() as u32 >= pupil_days);

    let mut core = town_with_a_school_and_a_university();
    core.agents.pupils_stay_home = true;
    probe_tally::take();
    let mut ends = PathEnds::default();
    let (walks, pupil_days) = follow(&mut core, 30, &mut ends);
    report("at home", &walks, pupil_days, &ends);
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

// The numbers of pupils, and those of staff, of adults with a job and of schooled adults without
// (`ECON-79`), are their recounts.
fn assert_counts_match_recount(core: &SimCore) {
    assert_pupils_match_recount(core);
    assert_worker_counts_match_assignments(&core.agents, &core.allocator, &core.households);
}

// At eleven, pupils in their schools: the end of a place takes its pupil home as the end of a job
// takes a worker, whatever ended it. So does the end of a hospital bed (`CIV-04`), two days later.
#[test]
fn whatever_ends_a_place_takes_its_pupil_home() {
    let (mut core, [first, second], hospitals) = two_schools_and_hospitals();
    let hospitals = hospitals.map(|hospital| core.allocator.building_handles.handle(hospital));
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
    assert_counts_match_recount(&core);

    // The school itself, with those in it and one on its way.
    let mut pupils: Vec<_> =
        pupils_of(&core, second).into_iter().map(|i| handle(&core, i)).collect();
    pupils.extend([grown, moved, homeless]);
    pupils.extend(pupils_of(&core, first).into_iter().take(3).map(|i| handle(&core, i)));
    assert!(core.bulldoze_building(second));
    let last = core.allocator.buildings.len();
    let first = if first == last { second } else { first };
    assert_eq!(core.allocator.buildings[first].asset_id, SMALL);
    assert_counts_match_recount(&core);
    // A family without a home finds one at an hour of its own and walks to it from the map's edge.
    let housed: Vec<bool> = pupils
        .iter()
        .map(|&p| core.agents.home_building[core.agents.resolve_agent(p).unwrap()] != usize::MAX)
        .collect();
    run_to_hour(&mut core, day, 23);
    for (pupil, housed) in pupils.into_iter().zip(housed) {
        let i = core.agents.resolve_agent(pupil).unwrap();
        let home = core.agents.home_building[i];
        assert!(
            home == usize::MAX || inside(&core, i, home) || core.agents.activity[i] != ACTIVITY_SCHOOL,
            "{i} is not home: {:?}",
            (home, core.agents.current_building[i], core.agents.transit[i], core.agents.activity[i])
        );
        if core.agents.age_group[i] == AGE_CHILD && home != usize::MAX {
            assert!(
                inside(&core, i, home)
                    || !housed && core.agents.planned_target_building[i] == home,
                "child {i} of home {home}: {:?}",
                (core.agents.current_building[i], core.agents.transit[i], core.agents.activity[i])
            );
            assert_eq!(core.agents.activity[i], ACTIVITY_HOME);
        }
    }
    // The other school the next day, demolished at eleven too.
    run_to_hour(&mut core, day + 1, 11);
    assert!(!at_school(&core, first).is_empty());
    assert!(core.bulldoze_building(first));
    assert_counts_match_recount(&core);
    // One is enough for what follows: whoever loses its bed there finds no other.
    let [other, hospital] = hospitals;
    assert!(core.bulldoze_building(core.allocator.building_handles.resolve(other).unwrap()));
    let hospital = core.allocator.building_handles.resolve(hospital).unwrap();
    whatever_ends_a_bed_takes_its_patient_home(&mut core, hospital);
}

// The ill set out at six for `hospital`, whatever the hour of their work, and lie there at nine.
fn whatever_ends_a_bed_takes_its_patient_home(core: &mut SimCore, hospital: usize) {
    let day = core.time.day_index + 1;
    run_to_hour(core, day, 6);
    let ill = fall_ill_at_home(core, 20);
    for &patient in &ill {
        assert_eq!(CareState::of(patient, &core.agents), Some(CareState::AtHome));
        core.agents.set_care(patient, hospital, &mut core.allocator);
        assert_eq!(CareState::of(patient, &core.agents), Some(CareState::OnTheWay));
    }
    run_to_hour(core, day, 9);
    let hospital_handle = core.allocator.building_handles.handle(hospital);
    let there: Vec<_> = (patients_of(core, hospital).into_iter())
        .filter(|&i| inside(core, i, hospital))
        .collect();
    eprintln!("BEDS at 9:00 {} of {} in bed", there.len(), ill.len());
    assert!(there.len() >= 6);
    assert!(there.iter().all(|&i| core.agents.activity[i] == ACTIVITY_CARE));
    assert!(there.iter().all(|&i| CareState::of(i, &core.agents) == Some(CareState::InBed)));
    assert_counts_match_recount(core);
    let handle = |core: &SimCore, i: usize| core.agents.handles.handle(i);
    let mut sent: Vec<_> = there.iter().map(|&i| handle(core, i)).collect();

    // Well again.
    core.agents.set_care(there[0], usize::MAX, &mut core.allocator);
    core.agents.agents.ill[there[0]] = 0;
    core.allocator.count_ill_worker(core.agents.work_building[there[0]], false);
    assert_eq!(CareState::of(there[0], &core.agents), None);
    // A household that leaves the city.
    let (left, household) = (sent.remove(1), core.agents.household_id[there[1]]);
    core.households.remove_households(&mut vec![household], &mut core.agents, &mut core.allocator);
    assert!(core.agents.resolve_agent(left).is_none());
    assert_counts_match_recount(core);
    // A home that goes: its patient keeps the bed it lies in, one still at home gives it up.
    let housemate = |core: &SimCore, patient: AgentHandle| {
        let i = core.agents.resolve_agent(patient)?;
        let family = core.agents.household_id[i];
        (0..core.agents.len())
            .find(|&j| j != i && core.agents.household_id[j] == family && !core.agents.is_in_bed(j))
    };
    let (displaced, member) = (sent[1..].iter())
        .find_map(|&patient| Some((patient, housemate(core, patient)?)))
        .expect("a patient lives with somebody");
    if core.agents.ill[member] == 0 {
        core.agents.agents.ill[member] = 1;
        core.allocator.count_ill_worker(core.agents.work_building[member], true);
    }
    core.agents.set_care(member, hospital, &mut core.allocator);
    let member = handle(core, member);
    assert_counts_match_recount(core);
    assert!(core.bulldoze_building(core.agents.home_building[core.agents.resolve_agent(displaced).unwrap()]));
    let hospital = core.allocator.building_handles.resolve(hospital_handle).unwrap();
    let beds = [displaced, member]
        .map(|who| core.agents.care_building[core.agents.resolve_agent(who).unwrap()]);
    assert_eq!(beds, [hospital, usize::MAX]);
    assert_counts_match_recount(core);
    let leaving = fall_ill_at_home(core, 1)[0];
    core.agents.set_care(leaving, hospital, &mut core.allocator);
    let leaving = handle(core, leaving);
    let on_the_way = |core: &SimCore| {
        core.agents.transit[core.agents.resolve_agent(leaving).unwrap()] != TRANSIT_IN_BUILDING
    };
    while !on_the_way(core) {
        core.step_frame(FRAME_DT_S);
        assert!(core.time.minute_of_day < 10 * 60, "it never set out");
    }
    sent.push(leaving);

    assert!(core.bulldoze_building(hospital));
    assert_counts_match_recount(core);
    run_to_hour(core, day, 23);
    for patient in sent {
        let i = core.agents.resolve_agent(patient).unwrap();
        let home = core.agents.home_building[i];
        // A family without a home finds one at an hour of its own; who is well may be out.
        let at_home = inside(core, i, home) && core.agents.activity[i] == ACTIVITY_HOME;
        assert!(
            at_home || patient == displaced || core.agents.ill[i] == 0,
            "{i} is not home: {:?}",
            (home, core.agents.current_building[i], core.agents.transit[i], core.agents.activity[i])
        );
        assert_ne!(core.agents.activity[i], ACTIVITY_CARE);
    }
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
    assert_counts_match_recount(&core);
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
