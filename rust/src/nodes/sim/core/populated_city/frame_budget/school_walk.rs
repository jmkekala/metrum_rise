// SPDX-License-Identifier: GPL-3.0-or-later

//! The prepared city with a school place for every child and universities for those who finish
//! (`ECON-78`, `docs/economy.md#schools-econ-78`): the scene in which pupils walk to school and,
//! as its control, the same city with every pupil kept at home. `METRUM_PERF07_SCHOOLS=walk` or
//! `home` runs [`super::perf07_frame_budget`] in it; unset, that benchmark is as it was.
//! [`foot_trip_counters`] counts a day's trips on foot, walked and ridden (`ROAD-153`).

use super::super::super::frame::FRAME_DT_S;
use super::super::super::scenario::school;
use super::super::super::state::SimCore;
use super::super::contract::{cache_dir, residents, timing_mode};
use super::super::snapshot;
use crate::config::AGENT_WALK_SPEED_MS;
use crate::debug::work::{WORK_NAMES, snapshot as work_snapshot};
use crate::simulation::economy::agents::ages::age_on;
use crate::simulation::economy::agents::cycling::{FootWay, foot_speed, foot_way};
use crate::simulation::economy::agents::tick::agent_arrival_minute;
use crate::simulation::economy::agents::walker_gait::walker_pace;
use crate::simulation::economy::agents::{
    ACTIVITY_SCHOOL, ACTIVITY_WORK, AGE_CHILD, MODE_CAR, MODE_WALK, TRANSIT_IN_BUILDING,
};
use crate::simulation::economy::definitions::{
    load_runtime_economy_catalog, load_runtime_economy_tuning,
};
use crate::simulation::parking::ParkingTripPhase;
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

// One pupil's way to school on the measured day, in minutes of the day.
struct Way {
    // The minute its seed gives it to be there, and whether it has had its place and home since
    // midnight.
    due: u32,
    settled: bool,
    // The minutes the schedule takes the walk to last.
    estimate: u16,
    pace: f32,
    left: Option<u32>,
    arrived: Option<u32>,
    // The metres walked, and the seconds it stood on the way.
    metres: f32,
    stood_s: f32,
    at: (f32, f32),
}

const SCHOOL_PLACES: usize = 150;
// One university per this many schools: four years of students to eleven of pupils.
const SCHOOLS_PER_UNIVERSITY: usize = 8;
// Days the city lives with its schools before the measured one: every child has a place after the
// first, and each later one brings a year of students.
const SETTLED_DAYS: u32 = 5;

/// Stages the scene `METRUM_PERF07_SCHOOLS` asks for, if any, and stops at a midnight.
pub(super) fn stage_from_env(core: &mut SimCore) {
    if let Ok(form) = std::env::var("METRUM_PERF07_SCHOOLS") {
        let walking = match form.as_str() {
            "walk" => true,
            "home" => false,
            other => panic!("METRUM_PERF07_SCHOOLS must be walk or home, not {other}"),
        };
        stage(core, walking);
    }
}

fn children_of_school_age(core: &SimCore) -> usize {
    let a = &core.agents;
    (0..a.len())
        .filter(|&i| {
            a.age_group[i] == AGE_CHILD
                && a.home_building[i] != usize::MAX
                && age_on(a.birth_day[i], core.time.day_index)
                    .is_some_and(|age| (7..=17).contains(&age))
        })
        .count()
}

fn run_to(core: &mut SimCore, day: u32, minute: u16) {
    while (core.time.day_index, core.time.minute_of_day) < (day, minute) {
        core.step_frame(FRAME_DT_S);
    }
}

// Places `asset` near `at`: on free or zoned land, else where up to six of the nearest buildings
// stood. The city takes the same steps in both forms.
fn place_near(core: &mut SimCore, asset: &str, at: (f32, f32)) -> bool {
    for ring in 0..4 {
        for step in 0..(8 * ring).max(1) {
            let angle = step as f32 / (8 * ring).max(1) as f32 * std::f32::consts::TAU;
            let r = 30.0 * ring as f32;
            let (x, z) = (at.0 + r * angle.cos(), at.1 + r * angle.sin());
            if core.place_service_building_internal(asset, x, z).is_ok() {
                return true;
            }
        }
    }
    for _ in 0..6 {
        let nearest = (core.allocator.buildings.iter().enumerate())
            .filter(|&(index, _)| core.allocator.household_capacity(index) > 0)
            .min_by(|(_, a), (_, b)| {
                let away = |x: f32, z: f32| (x - at.0).hypot(z - at.1);
                away(a.center_x, a.center_y).total_cmp(&away(b.center_x, b.center_y))
            })
            .map(|(index, b)| (index, (b.center_x, b.center_y)));
        let Some((index, (x, z))) = nearest else {
            return false;
        };
        core.bulldoze_building(index);
        for (dx, dz) in [(0.0, 0.0), (10.0, 0.0), (-10.0, 0.0), (0.0, 10.0), (0.0, -10.0)] {
            if core.place_service_building_internal(asset, x + dx, z + dz).is_ok() {
                return true;
            }
        }
    }
    false
}

/// Opens schools for every child, spread evenly over the homes, and a university per eight, lets
/// the city live [`SETTLED_DAYS`] with its pupils at home, and stops at a midnight with them
/// `walking` or not from that evening on: both forms measure the same city.
fn stage(core: &mut SimCore, walking: bool) {
    core.allocator.registry.register(
        "schools",
        school("town", "education", Some(("school_town", 15))),
        String::new(),
    );
    core.allocator.registry.register(
        "schools",
        school("university", "education", Some(("university", 52))),
        String::new(),
    );
    core.refresh_after_asset_registry();
    let schools = children_of_school_age(core).div_ceil(SCHOOL_PLACES) * 5 / 4 + 1;
    let universities = schools.div_ceil(SCHOOLS_PER_UNIVERSITY);
    // The homes from west to east, cut into columns, each cut from north to south.
    let mut homes: Vec<(f32, f32)> = (core.allocator.buildings.iter().enumerate())
        .filter(|&(index, _)| core.allocator.household_capacity(index) > 0)
        .map(|(_, b)| (b.center_x, b.center_y))
        .collect();
    let total = schools + universities;
    let columns = (total as f32).sqrt().ceil() as usize;
    homes.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut spots = Vec::new();
    let width = homes.len().div_ceil(columns);
    for (c, column) in homes.chunks_mut(width).enumerate() {
        column.sort_unstable_by(|a, b| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0)));
        let rows = total / columns + usize::from(c < total % columns);
        spots.extend((0..rows).map(|row| column[(2 * row + 1) * column.len() / (2 * rows)]));
    }
    let every = total / universities;
    core.agents.pupils_stay_home = true;
    let mut placed = [0; 2];
    for (n, spot) in spots.into_iter().enumerate() {
        let university = n % every == every / 2 && placed[1] < universities;
        let asset = if university { "schools:university" } else { "schools:town" };
        placed[usize::from(university)] += usize::from(place_near(core, asset, spot));
    }
    let day = core.time.day_index + SETTLED_DAYS;
    run_to(core, day, 20 * 60);
    core.agents.pupils_stay_home = !walking;
    run_to(core, day + 1, 0);
    let a = &core.agents;
    let with_place = (0..a.len()).filter(|&i| a.school_building[i] != usize::MAX);
    let students = with_place.clone().filter(|&i| a.education[i] != 0).count();
    eprintln!(
        "SCHOOL_SCENE walking {walking} residents {} schools {} universities {} of_school_age {} \
         pupils {} students {students}",
        a.len(),
        placed[0],
        placed[1],
        children_of_school_age(core),
        with_place.count() - students,
    );
}

#[test]
#[ignore = "ECON-78 walking legs, walkers under way and searches of a school day on a prepared snapshot; release or quick"]
fn school_walk_counters() {
    timing_mode();
    let mut city = snapshot::load_snapshot(residents(), &cache_dir());
    let core = &mut city.core;
    stage_from_env(core);
    let (day, work) = (core.time.day_index, work_snapshot());
    let searches = core.agents.pathfind_count.load(Ordering::Relaxed);
    let (mut out, mut at_half_past_eight) = (vec![false; 0], (0, 0));
    let (mut walks, mut school_walks) = (0_u32, 0_u32);
    let (mut most, mut most_at) = ((0, 0), 0);
    let (mut frames, mut walker_frames) = (0_u64, 0_u64);
    let mut ways: BTreeMap<u64, Way> = BTreeMap::new();
    let frame_s = FRAME_DT_S as f32 * core.time.speed_multiplier;
    let place = |core: &SimCore, i: usize| {
        (core.agents.home_building[i], core.agents.school_building[i])
    };
    let since_midnight: BTreeMap<u64, _> = (0..core.agents.len())
        .map(|i| (core.agents.handles.handle(i).to_bits(), place(core, i)))
        .collect();
    loop {
        core.step_frame(FRAME_DT_S);
        // The frame that crosses into the next day is not this day's.
        if core.time.day_index != day {
            break;
        }
        let a = &core.agents;
        out.resize(a.len(), false);
        let (mut walkers, mut pupils) = (0, 0);
        for i in 0..a.len() {
            let walks_now = a.household_id[i] != usize::MAX
                && a.transit[i] != TRANSIT_IN_BUILDING
                && a.transit_mode[i] == MODE_WALK;
            let pupil = a.school_building[i] != usize::MAX;
            walkers += u32::from(walks_now);
            pupils += u32::from(walks_now && pupil);
            // A removal's swap can start or end one of these; there are few of them in a day.
            if walks_now && !out[i] {
                walks += 1;
                school_walks += u32::from(pupil);
            }
            out[i] = walks_now;
            if !pupil {
                continue;
            }
            let inside = a.transit[i] == TRANSIT_IN_BUILDING;
            let handle = a.handles.handle(i).to_bits();
            let at = (a.pos_x[i], a.pos_y[i]);
            let way = ways.entry(handle).or_insert_with(|| Way {
                // The profile's arrival window, 08:05 to 08:55.
                due: 485 + (a.schedule_seed[i] ^ "school_day".len() as u32) % 50,
                settled: true,
                estimate: 0,
                pace: walker_pace(a.schedule_seed[i]),
                left: None,
                arrived: None,
                metres: 0.0,
                stood_s: 0.0,
                at,
            });
            way.settled &= since_midnight.get(&handle) == Some(&place(core, i));
            let now = u32::from(core.time.minute_of_day);
            if way.left.is_none() && !inside && a.activity[i] == ACTIVITY_SCHOOL {
                (way.left, way.estimate) = (Some(now), a.cached_commute_minutes[i]);
            } else if way.left.is_some() && way.arrived.is_none() && !inside {
                let moved = (at.0 - way.at.0).hypot(at.1 - way.at.1);
                way.metres += moved;
                way.stood_s += if moved < 1.0e-3 { frame_s } else { 0.0 };
            }
            way.at = at;
            if way.arrived.is_none() && inside && a.current_building[i] == a.school_building[i] {
                way.arrived = Some(now);
            }
        }
        frames += 1;
        walker_frames += u64::from(walkers);
        if walkers > most.0 {
            (most, most_at) = ((walkers, pupils), core.time.minute_of_day);
        }
        if core.time.minute_of_day <= 8 * 60 + 30 {
            at_half_past_eight = (walkers, pupils);
        }
    }
    // Those who have had their place and home since midnight and left when the schedule says.
    let mut arrivals: BTreeMap<u32, [u32; 2]> = BTreeMap::new();
    let (mut slips, mut paths, mut stood) = (Vec::new(), Vec::new(), Vec::new());
    for way in ways.values() {
        if let (true, Some(left), Some(arrived)) = (way.settled, way.left, way.arrived) {
            arrivals.entry(way.due / 10 * 10).or_default()[0] += 1;
            arrivals.entry(arrived / 10 * 10).or_default()[1] += 1;
            slips.push(arrived as f32 - way.due as f32);
            if left + u32::from(way.estimate) <= way.due + 1 {
                let walked_s = way.metres / (AGENT_WALK_SPEED_MS * way.pace);
                paths.push(walked_s - f32::from(way.estimate));
                stood.push(way.stood_s);
            }
        }
    }
    let in_window = |way: &&Way| way.settled && way.arrived.is_some_and(|at| (480..=540).contains(&at));
    eprintln!(
        "SCHOOL_ARRIVALS settled {} between eight and nine {} by ten minutes (due, arrived) {arrivals:?}",
        slips.len(),
        ways.values().filter(in_window).count(),
    );
    for (what, mut values) in [
        ("minutes off the due one", slips),
        ("walk beyond its estimate, s", paths),
        ("stood on the way, s", stood),
    ] {
        if values.is_empty() {
            continue;
        }
        values.sort_unstable_by(f32::total_cmp);
        let at = |share: f32| values[(share * (values.len() - 1) as f32) as usize];
        eprintln!("SCHOOL_ARRIVALS {what} {:?}", [0.0, 0.05, 0.5, 0.95, 1.0].map(at));
    }
    let counts: Vec<_> = (WORK_NAMES.iter().zip(work_snapshot().iter().zip(work)))
        .filter(|(_, (after, before))| *after != before)
        .map(|(name, (after, before))| (*name, after - before))
        .collect();
    let a = &core.agents;
    let at_school = (0..a.len()).filter(|&i| a.activity[i] == ACTIVITY_SCHOOL).count();
    eprintln!(
        "SCHOOL_WALK_DAY residents {} walks {walks} by pupils {school_walks} most (walkers, pupils) \
         {most:?} at minute {most_at} at 08:30 {at_half_past_eight:?} mean walkers {:.1} searches {} \
         still at school {at_school} work {counts:?}",
        a.len(),
        walker_frames as f64 / frames as f64,
        core.agents.pathfind_count.load(Ordering::Relaxed) - searches,
    );
}

// One resident's trip on foot under way, to or from anywhere.
struct FootTrip {
    rides: bool,
    // The minute it is due, for a trip to a job (`false`) or a school (`true`) from a home without
    // a car, which left in time by its plan, and the seconds of that plan.
    due: Option<(bool, u16, f32)>,
    metres: f32,
    seconds: f32,
    // Metres over crossings and junction corners, and seconds behind a slower walker.
    crossed: f32,
    held: f32,
    // The seconds its metres take at its own speeds.
    own_s: f32,
    at: (f32, f32),
}

// Minutes from `due` of the day to now, the nearer way round the clock.
fn past_due(core: &SimCore, due: u16) -> f32 {
    let minutes = i32::from(core.time.minute_of_day) - i32::from(due);
    ((minutes + 720).rem_euclid(1_440) - 720) as f32
}

// Prints the count, the shares of `values` above 0 and 15, and their spread.
fn print_spread(what: &str, mut values: Vec<f32>) {
    if values.is_empty() {
        return eprintln!("FOOT_TRIPS {what} none");
    }
    values.sort_unstable_by(f32::total_cmp);
    let over = |limit: f32| values.iter().filter(|&&value| value > limit).count();
    let at = |share: f32| values[(share * (values.len() - 1) as f32) as usize];
    eprintln!(
        "FOOT_TRIPS {what} count {} mean {:.1} over 0 {} over 15 {} spread {:?}",
        values.len(),
        values.iter().sum::<f32>() / values.len() as f32,
        over(0.0),
        over(15.0),
        [0.0, 0.05, 0.5, 0.95, 0.99, 1.0].map(at),
    );
}

#[test]
#[ignore = "ROAD-153 trips on foot, walked and ridden, and commuters' arrivals over a day of the save METRUM_FOOT_TRIPS_SAVE; release or quick"]
fn foot_trip_counters() {
    timing_mode();
    let save = std::env::var("METRUM_FOOT_TRIPS_SAVE").expect("METRUM_FOOT_TRIPS_SAVE is a save");
    let mut core = snapshot::load_city_save(&save);
    let core = &mut core;
    stage_from_env(core);
    // A day for every resident to plan by this build's own estimates.
    run_to(core, core.time.day_index + 1, 0);
    let tuning = load_runtime_economy_tuning().unwrap();
    let catalog = load_runtime_economy_catalog().unwrap();
    let day = core.time.day_index;
    // The counter starts again at each midnight.
    let at_midnight = core.agents.pathfind_count.load(Ordering::Relaxed);
    let mut searches = at_midnight;
    let frame_s = FRAME_DT_S as f32 * core.time.speed_multiplier;
    let on_foot = |core: &SimCore, i: usize| {
        let a = &core.agents;
        a.household_id[i] != usize::MAX
            && a.transit[i] != TRANSIT_IN_BUILDING
            && a.transit_mode[i] != MODE_CAR
            && a.parking_trip[i].phase == ParkingTripPhase::None
    };
    let mut under_way: BTreeMap<u64, FootTrip> = BTreeMap::new();
    // Those out at midnight started the day before.
    let mut early: std::collections::BTreeSet<u64> = (0..core.agents.len())
        .filter(|&i| core.agents.transit[i] != TRANSIT_IN_BUILDING)
        .map(|i| core.agents.handles.handle(i).to_bits())
        .collect();
    let (mut lengths, mut times) = ([Vec::new(), Vec::new()], [Vec::new(), Vec::new()]);
    let mut late = [const { [const { Vec::new() }; 6] }; 8];
    loop {
        core.step_frame(FRAME_DT_S);
        if core.time.day_index != day {
            break;
        }
        searches = core.agents.pathfind_count.load(Ordering::Relaxed);
        let a = &core.agents;
        for i in 0..a.len() {
            let handle = a.handles.handle(i).to_bits();
            let at = (a.pos_x[i], a.pos_y[i]);
            if on_foot(core, i) && !early.contains(&handle) {
                let trip = under_way.entry(handle).or_insert_with(|| {
                    let commutes = matches!(a.activity[i], ACTIVITY_WORK | ACTIVITY_SCHOOL)
                        && a.parking_trip[i].vehicle.is_none();
                    let clock = &tuning.operational_clock;
                    let due = commutes
                        .then(|| agent_arrival_minute(a, i, &core.allocator, clock, &catalog))
                        .flatten();
                    let planned = a.cached_commute_minutes[i];
                    let in_time = |due: &u16| past_due(core, *due) + f32::from(planned) <= 0.0;
                    let seconds = (f64::from(planned) * core.time.seconds_per_minute()) as f32;
                    FootTrip {
                        rides: a.cycling[i],
                        due: due
                            .filter(in_time)
                            .map(|due| (a.activity[i] == ACTIVITY_SCHOOL, due, seconds)),
                        metres: 0.0,
                        seconds: 0.0,
                        crossed: 0.0,
                        held: 0.0,
                        own_s: 0.0,
                        at,
                    }
                });
                let moved = (at.0 - trip.at.0).hypot(at.1 - trip.at.1);
                let lane = core.transit_network.lane_system.lanes.get(a.current_lane_id[i]);
                let way = lane.map_or(FootWay::Crossing, |lane| foot_way(lane, &core.region_graph));
                let own = foot_speed(a.schedule_seed[i], trip.rides, way);
                trip.own_s += moved / own;
                if lane.is_some() {
                    trip.crossed += if way == FootWay::Crossing { moved } else { 0.0 };
                    trip.held += if a.speed[i] < 0.99 * own { frame_s } else { 0.0 };
                }
                trip.metres += moved;
                trip.seconds += frame_s;
                trip.at = at;
            } else if a.transit[i] == TRANSIT_IN_BUILDING {
                early.remove(&handle);
                let Some(trip) = under_way.remove(&handle) else {
                    continue;
                };
                let ride = usize::from(trip.rides);
                lengths[ride].push(trip.metres);
                times[ride].push(trip.seconds);
                if let Some((school, due, planned)) = trip.due {
                    let long = trip.metres >= 500.0;
                    let row = &mut late[4 * usize::from(school) + 2 * usize::from(long) + ride];
                    row[0].push(past_due(core, due));
                    row[1].push(trip.seconds - planned);
                    row[2].push(trip.metres);
                    row[3].push(trip.crossed);
                    row[4].push(trip.held);
                    row[5].push(trip.own_s - planned);
                }
            }
        }
    }
    let (walked, ridden) = (lengths[0].len(), lengths[1].len());
    eprintln!(
        "FOOT_TRIPS day {day} residents {} trips on foot {} ridden {ridden} ({:.1} %)",
        core.agents.len(),
        walked + ridden,
        100.0 * ridden as f64 / (walked + ridden).max(1) as f64,
    );
    eprintln!(
        "FOOT_TRIPS route searches of the day {}",
        searches - at_midnight
    );
    print_spread("walked, m", std::mem::take(&mut lengths[0]));
    print_spread("ridden, m", std::mem::take(&mut lengths[1]));
    print_spread("walked, s", std::mem::take(&mut times[0]));
    print_spread("ridden, s", std::mem::take(&mut times[1]));
    let whats = [
        "minutes past the due one",
        "seconds beyond the plan",
        "metres",
        "metres over crossings",
        "seconds behind a slower walker",
        "seconds its metres take at its own speed, beyond the plan",
    ];
    for (row, spreads) in late.into_iter().enumerate() {
        let who = ["workers", "pupils"][row / 4];
        let length = ["under 500 m", "from 500 m"][row / 2 % 2];
        let way = ["walking", "riding"][row % 2];
        for (what, values) in whats.into_iter().zip(spreads) {
            print_spread(&format!("{who} {way} {length}, {what}"), values);
        }
    }
}
