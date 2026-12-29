// SPDX-License-Identifier: GPL-3.0-or-later

//! `query SAVE happiness [--days D] [--trip A:B:C,...]` (`CIV-03` round HAP-M0): runs the save's
//! clock `D` days on (14 when left out) and measures at every household's own daily phase what
//! the causes of a happiness score would read, the points of the design's table, the target and
//! the score's course from 50 by at most 3 a day, once for every set of trip limits `A:B:C`
//! (minutes: a short trip to `A`, a long one over `B`, a very long one over `C`). A row a day;
//! the summary has the causes over all days and on the last, and the city's dead and leavers.
//! The points stand here alone: no rule of the game reads them, and the run only watches
//! ([`EconomyObserver`]), so the city goes as it goes without the question.

use super::super::Outcome;
use super::super::stage::{Clock, RunTo, run_to_observed};
use crate::nodes::sim::core::{EconomyObserver, SimCore};
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::agents::AGE_CHILD;
use crate::simulation::economy::agents::ages::{ADULT_AGE, SCHOOL_AGE, age_on};
use crate::simulation::economy::definitions::{
    EconomyProfileRuntimeKind, EducationTier, RuntimeEconomyCatalog, RuntimeEconomyTuning,
    load_runtime_economy_catalog, load_runtime_economy_tuning,
};
use crate::simulation::economy::households::{
    Household, household_is_housed, household_reserve_days,
};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// The provisional trip limits of the design, minutes.
const TRIP_LIMITS: [u16; 3] = [20, 45, 75];
const START_SCORE: i32 = 50;
const STEP: i32 = 3;
const SAVED_DAYS: f32 = 12.0;
const NEAR_M: f32 = 400.0;
const FAR_M: f32 = 1_500.0;
/// Days garbage lies before it counts.
const GARBAGE_DAYS: u32 = 2;
/// Money owed from which a power bill counts as unpaid. A bill paid in full may leave less than
/// a thousandth behind, what `f32` cash lost in the subtraction (`ElectricityBill::pay`).
const UNPAID: f32 = 0.01;
/// The scores kept for a set of trip limits: with every cause; as if garbage were collected; and
/// as if the city also had school places and graves for all and no smoke, which shows what the
/// causes of the household itself, its trip, shops and noise give.
const SCORES: [&str; 3] = ["score", "score_if_collected", "score_if_served"];

/// The causes in the design's order.
const CAUSES: [&str; 14] = [
    "food", "food_aid", "savings", "power_bill", "work", "trip", "grocery", "school", "services",
    "smoke", "noise", "no_home", "garbage", "the_dead",
];

/// What to measure: days, and the trip limits a score each is kept for.
pub(in super::super) struct Question {
    days: u32,
    limits: Vec<[u16; 3]>,
}

impl Question {
    /// `--days` and `--trip` as given.
    pub(in super::super) fn parse(days: Option<&str>, trips: &[String]) -> Outcome<Self> {
        let days = match days {
            Some(text) => text.parse().ok().filter(|&days| days > 0),
            None => Some(14),
        };
        let days = days.ok_or("--days expects a count of days, at least 1")?;
        let limits = trips
            .iter()
            .map(|text| {
                let minutes: Vec<u16> = text.split(':').filter_map(|m| m.parse().ok()).collect();
                match *minutes.as_slice() {
                    [a, b, c] if a <= b && b <= c => Ok([a, b, c]),
                    _ => Err(format!("--trip expects rising minutes A:B:C, not '{text}'")),
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { days, limits: if limits.is_empty() { vec![TRIP_LIMITS] } else { limits } })
    }
}

/// One household at its daily phase.
#[derive(Clone, Copy, Debug, Default)]
struct Seen {
    // Days since the run began.
    day: u32,
    housed: bool,
    empty: bool,
    // The pantry is empty and the shopper has the basket paid for.
    basket_coming: bool,
    on_aid: bool,
    reserve_days: f32,
    stay_days: f32,
    arrears: f32,
    adults: u16,
    jobless: u16,
    // Residents of 18 to 21 at a university; they are in the child group, never among the adults.
    students: u16,
    // Workers whose workplace is their own home, those without an estimate and the others'
    // longest trip, minutes.
    at_home: u16,
    unknown: u16,
    trip_min: Option<u16>,
    store_m: Option<f32>,
    pupils: u16,
    without_school: u16,
    services: u32,
    of_services: u32,
    smoke: f32,
    noise: f32,
    // Garbage beside the bins now; by the days since the bins were emptied, and since they were full.
    garbage: bool,
    since_emptied: bool,
    since_full: bool,
    // Yesterday's dead buried outside the city, and all of them.
    outside: u32,
    dead: u32,
}

impl Seen {
    fn worked_trip(&self, [short, long, very_long]: [u16; 3]) -> i32 {
        match self.trip_min {
            None => 0,
            Some(minutes) if minutes <= short => 4,
            Some(minutes) if minutes > very_long => -12,
            Some(minutes) if minutes > long => -6,
            Some(_) => 0,
        }
    }

    // The table's points by cause. What the home gives counts only for a housed household; the
    // unhoused one has "no home" instead.
    fn points(&self, limits: [u16; 3]) -> [i32; CAUSES.len()] {
        let at_home = |points: i32| if self.housed { points } else { 0 };
        let savings = if self.reserve_days < self.stay_days {
            -10
        } else if self.reserve_days >= SAVED_DAYS {
            4
        } else {
            0
        };
        let work = match self.jobless {
            0 => 0,
            all if all >= self.adults => -16,
            _ => -8,
        };
        let grocery = match self.store_m {
            None => -8,
            Some(m) if m <= NEAR_M => 5,
            Some(m) if m > FAR_M => -5,
            Some(_) => 0,
        };
        let smoke = -(25.0 * self.smoke.min(60.0) / 60.0).round() as i32;
        let noise = -(15.0 * ((self.noise - 50.0) / 40.0).clamp(0.0, 1.0)).round() as i32;
        let dead = if self.dead == 0 { 0 } else { -((5 * self.outside).div_ceil(self.dead) as i32) };
        [
            if self.empty { -15 } else { 0 },
            if self.on_aid { -6 } else { 0 },
            savings,
            if self.arrears >= UNPAID { -6 } else { 0 },
            work,
            self.worked_trip(limits),
            at_home(grocery),
            if self.without_school > 0 { -8 } else { 0 },
            at_home(2 * self.services as i32),
            at_home(smoke),
            at_home(noise),
            if self.housed { 0 } else { -30 },
            at_home(if self.since_emptied { -5 } else { 0 }),
            dead,
        ]
    }

    // The household as score `kind` of [`SCORES`] takes it.
    fn for_score(&self, kind: usize) -> Self {
        let collected = Seen { since_emptied: self.since_emptied && kind == 0, ..*self };
        if kind < 2 { collected } else { Seen { without_school: 0, dead: 0, smoke: 0.0, ..collected } }
    }

    fn target(&self, limits: [u16; 3]) -> i32 {
        (START_SCORE + self.points(limits).iter().sum::<i32>()).clamp(0, 100)
    }
}

// The score after one household-day.
fn step(score: u8, target: i32) -> u8 {
    let score = i32::from(score);
    (score + (target - score).clamp(-STEP, STEP)) as u8
}

// A household between two of its days.
struct Track {
    scores: Vec<u8>,
    housed: bool,
    unhoused_days: u32,
}

/// The watcher of the run.
struct Watch {
    limits: Vec<[u16; 3]>,
    catalog: Arc<RuntimeEconomyCatalog>,
    tuning: Arc<RuntimeEconomyTuning>,
    // The services homes buy: resource and the lowest home class (level less 1) that buys it.
    services: Vec<(u16, usize)>,
    start_minute: u64,
    // The services a household holds a receipt for, a bit each, as of the last hour.
    held: HashMap<u64, u32>,
    tracks: HashMap<u64, Track>,
    seen: Vec<Seen>,
    // One of each `SCORES` for each of `limits` a sample of `seen`.
    scores: Vec<u8>,
    days: Vec<Value>,
}

fn minute(core: &SimCore) -> u64 {
    super::super::stage::absolute_minute(core)
}

impl Watch {
    fn new(core: &SimCore, limits: Vec<[u16; 3]>) -> Outcome<Self> {
        let catalog = load_runtime_economy_catalog()?;
        let tuning = load_runtime_economy_tuning()?;
        let supplies = catalog.resource_runtime_id_for_id("household_supplies");
        let mut services: Vec<(u16, usize)> = catalog
            .all_profiles()
            .iter()
            .filter(|profile| profile.kind == EconomyProfileRuntimeKind::DemandSink)
            .flat_map(|profile| &profile.inputs)
            .map(|input| input.resource_runtime_id)
            .filter(|&resource| Some(resource) != supplies)
            .map(|resource| (resource, catalog.home_class_min(resource)))
            .collect();
        services.sort_unstable();
        services.dedup();
        let mut watch = Self {
            limits,
            catalog,
            tuning,
            services,
            start_minute: minute(core),
            held: HashMap::new(),
            tracks: HashMap::new(),
            seen: Vec::new(),
            scores: Vec::new(),
            days: Vec::new(),
        };
        watch.read_receipts(core);
        Ok(watch)
    }

    // The services each household holds a receipt for in the published census. O(receipts).
    fn read_receipts(&mut self, core: &SimCore) {
        self.held.clear();
        let handles = &core.households.handles;
        let households = core.households.households.len();
        core.households.job_funding.customers.visit_committed(|_, household, resource, units| {
            if units > 0.0
                && household < households
                && let Some(bit) = self.services.iter().position(|&(id, _)| id == resource)
            {
                *self.held.entry(handles.handle(household).to_bits()).or_default() |= 1 << bit;
            }
        });
    }

    // Household `hid` as it stands. O(members + its home's bins).
    fn see(&self, core: &SimCore, hid: usize, h: &Household) -> Seen {
        let day = core.time.day_index;
        let mut seen = Seen {
            day: ((minute(core) - self.start_minute) / 1_440) as u32,
            housed: household_is_housed(h, &core.allocator),
            empty: h.stock_days == 0.0,
            basket_coming: h.stock_days == 0.0 && h.reserved_amount > 0.0,
            on_aid: h.is_on_food_aid(day, core.fiscal_policy.food_aid_days),
            reserve_days: household_reserve_days(&self.catalog, &self.tuning, h),
            arrears: h.power_arrears.total(),
            adults: h.adult_count,
            jobless: h.adult_count.saturating_sub(h.employed_adults),
            ..Seen::default()
        };
        self.see_members(core, hid, day, &mut seen);
        let graveyards = &core.households.graveyards;
        seen.outside = graveyards.outside_full[1] + graveyards.outside_not_fetched[1];
        seen.dead = seen.outside + graveyards.buried_yesterday(day);
        if seen.housed {
            self.see_home(core, hid, h, &mut seen);
        }
        seen
    }

    fn see_members(&self, core: &SimCore, hid: usize, day: u32, seen: &mut Seen) {
        let a = &core.agents;
        for i in a.household_members(hid) {
            if a.age_group[i] == AGE_CHILD {
                let Some(age) = age_on(a.birth_day[i], day) else {
                    continue;
                };
                let has_place = a.school_building[i] != usize::MAX;
                if (SCHOOL_AGE..ADULT_AGE).contains(&age) {
                    seen.pupils += 1;
                    seen.without_school +=
                        u16::from(!has_place && a.home_building[i] < core.allocator.buildings.len());
                } else if age >= ADULT_AGE && has_place && a.education[i] != EducationTier::None as u8 {
                    seen.students += 1;
                }
            } else if a.work_building[i] != usize::MAX {
                match a.cached_commute_minutes[i] {
                    _ if a.work_building[i] == a.home_building[i] => seen.at_home += 1,
                    0 => seen.unknown += 1,
                    minutes => seen.trip_min = seen.trip_min.max(Some(minutes)),
                }
            }
        }
    }

    fn see_home(&self, core: &SimCore, hid: usize, h: &Household, seen: &mut Seen) {
        let home = &core.allocator.buildings[h.home_building_id];
        let class = usize::from(home.level.max(1)) - 1;
        let stay = &self.tuning.households.residential_stay_min_reserve_days_by_level;
        seen.stay_days = stay[class.min(stay.len() - 1)];
        seen.store_m = core.allocator.entrances.get(h.supply_store).map(|store| {
            (home.center_x - store.door_pos.x).hypot(home.center_y - store.door_pos.y)
        });
        let bought = (self.services.iter().enumerate())
            .filter(|(_, (_, least))| *least <= class)
            .fold(0u32, |bits, (bit, _)| bits | 1 << bit);
        let held = self.held.get(&core.households.handles.handle(hid).to_bits());
        seen.services = (held.copied().unwrap_or(0) & bought).count_ones();
        seen.of_services = bought.count_ones();
        let (x, z) = core.config.world_to_env_grid(home.center_x, home.center_y);
        let (x, z) = (x.round().max(0.0) as usize, z.round().max(0.0) as usize);
        seen.smoke = core.pollution.grid.get(x, z).copied().unwrap_or(0.0);
        seen.noise = core.noise.grid.get(x, z).copied().unwrap_or(0.0);
        if let Some((days, since_full)) = core.garbage_waits(h.home_building_id, GARBAGE_DAYS) {
            seen.garbage = true;
            seen.since_emptied = days >= GARBAGE_DAYS;
            seen.since_full = since_full;
        }
    }

    // Forgets the households that are gone and counts them by how they last stood.
    fn take_gone(&mut self, core: &SimCore) -> Value {
        let handles = &core.households.handles;
        let (mut housed, mut seven_days, mut sooner) = (0, 0, 0);
        self.tracks.retain(|&bits, track| {
            let stays = handles.resolve(Handle::from_bits(bits)).is_some();
            if !stays {
                *(if track.housed {
                    &mut housed
                } else if track.unhoused_days >= 7 {
                    &mut seven_days
                } else {
                    &mut sooner
                }) += 1;
            }
            stays
        });
        json!({"housed": housed, "unhoused_7_days": seven_days, "unhoused_sooner": sooner})
    }

    fn score_row(&self, set: usize, picks: &[usize]) -> Value {
        let limits = self.limits[set];
        let targets = picks.iter().map(|&k| self.seen[k].target(limits) as f32);
        let trip = |points: i32| {
            share(picks.iter().filter(|&&k| self.seen[k].worked_trip(limits) == points).count(), picks.len())
        };
        let mut row = json!({"limits": limits, "target": spread(targets),
            "trip": {"short": trip(4), "long": trip(-6), "very_long": trip(-12)}});
        for (kind, name) in SCORES.iter().enumerate() {
            let at = |k: usize| SCORES.len() * (k * self.limits.len() + set) + kind;
            row[*name] = spread(picks.iter().map(|&k| f32::from(self.scores[at(k)])));
        }
        row
    }

    // The causes over the samples `picks`.
    fn causes(&self, picks: &[usize]) -> Value {
        let all: Vec<&Seen> = picks.iter().map(|&k| &self.seen[k]).collect();
        let part = |test: &dyn Fn(&Seen) -> bool| share(all.iter().filter(|s| test(s)).count(), all.len());
        let homes = all.iter().filter(|s| s.housed).count();
        let of_homes = |test: &dyn Fn(&Seen) -> bool| {
            share(all.iter().filter(|s| s.housed && test(s)).count(), homes)
        };
        let mut points = Map::new();
        for (c, name) in CAUSES.iter().enumerate() {
            let given: Vec<i32> = all.iter().map(|s| s.points(self.limits[0])[c]).collect();
            points.insert((*name).into(), json!({
                "plus": share(given.iter().filter(|&&p| p > 0).count(), all.len()),
                "minus": share(given.iter().filter(|&&p| p < 0).count(), all.len()),
                "mean": given.iter().sum::<i32>() as f32 / all.len().max(1) as f32}));
        }
        let mut held = BTreeMap::<String, u32>::new();
        for s in all.iter().filter(|s| s.housed) {
            *held.entry(format!("{} of {}", s.services, s.of_services)).or_default() += 1;
        }
        let workers = |s: &Seen| s.trip_min.is_some() || s.unknown + s.at_home > 0;
        let with_workers = all.iter().filter(|s| workers(s)).count();
        let of_workers = |test: &dyn Fn(&Seen) -> bool| {
            share(all.iter().filter(|s| workers(s) && test(s)).count(), with_workers)
        };
        json!({"samples": all.len(), "points": points,
            "housed": part(&|s| s.housed), "empty_pantry": part(&|s| s.empty),
            "empty_basket_coming": part(&|s| s.basket_coming), "food_aid": part(&|s| s.on_aid),
            "reserve_days": quantiles(all.iter().map(|s| s.reserve_days)),
            "under_stay": of_homes(&|s| s.reserve_days < s.stay_days),
            "over_12_days": part(&|s| s.reserve_days >= SAVED_DAYS),
            "power_arrears": {"unpaid": part(&|s| s.arrears >= UNPAID), "over_0": part(&|s| s.arrears > 0.0),
                "owed": quantiles(all.iter().map(|s| s.arrears).filter(|&owed| owed > 0.0))},
            "without_work": {"all": part(&|s| s.jobless > 0 && s.jobless >= s.adults),
                "some": part(&|s| s.jobless > 0 && s.jobless < s.adults),
                "no_adult": part(&|s| s.adults == 0), "with_student": part(&|s| s.students > 0)},
            "trip_min": quantiles(all.iter().filter_map(|s| s.trip_min).map(f32::from)),
            "of_households_with_workers": {"households": with_workers,
                "no_estimate": of_workers(&|s| s.trip_min.is_none() && s.unknown > 0),
                "only_at_home": of_workers(&|s| s.trip_min.is_none() && s.unknown == 0)},
            "store_m": quantiles(all.iter().filter_map(|s| s.store_m)),
            "store": {"to_400": of_homes(&|s| s.store_m.is_some_and(|m| m <= NEAR_M)),
                "over_1500": of_homes(&|s| s.store_m.is_some_and(|m| m > FAR_M)),
                "none": of_homes(&|s| s.store_m.is_none())},
            "school": {"with_pupil": part(&|s| s.pupils > 0), "without_place": part(&|s| s.without_school > 0)},
            "services": held,
            "smoke": quantiles(all.iter().filter(|s| s.housed).map(|s| s.smoke)),
            "noise": quantiles(all.iter().filter(|s| s.housed).map(|s| s.noise)),
            "garbage": {"beside_bins": of_homes(&|s| s.garbage),
                "2_days_since_emptied": of_homes(&|s| s.since_emptied),
                "2_days_since_full": of_homes(&|s| s.since_full)}})
    }

    fn day_picks(&self, day: u32) -> Vec<usize> {
        (0..self.seen.len()).filter(|&k| self.seen[k].day == day).collect()
    }
}

impl EconomyObserver for Watch {
    fn hourly_economy(&mut self, core: &SimCore) {
        self.read_receipts(core);
    }

    fn household_day_closed(&mut self, core: &SimCore, hid: usize) {
        let household = &core.households.households[hid];
        if household.member_count == 0 {
            return;
        }
        let seen = self.see(core, hid, household);
        let track = self
            .tracks
            .entry(core.households.handles.handle(hid).to_bits())
            .or_insert_with(|| Track {
                scores: vec![START_SCORE as u8; SCORES.len() * self.limits.len()],
                housed: false,
                unhoused_days: 0,
            });
        track.housed = seen.housed;
        track.unhoused_days = household.unhoused_days_elapsed;
        for (scores, &limits) in track.scores.chunks_exact_mut(SCORES.len()).zip(&self.limits) {
            for (kind, score) in scores.iter_mut().enumerate() {
                *score = step(*score, seen.for_score(kind).target(limits));
            }
        }
        self.scores.extend_from_slice(&track.scores);
        self.seen.push(seen);
    }

    fn day_closed(&mut self, core: &SimCore) {
        let gone = self.take_gone(core);
        let day = core.time.day_index;
        let totals = &core.households.last_day_totals;
        let graveyards = &core.households.graveyards;
        self.days.push(json!({"day": day, "died": totals.died, "born": totals.born,
            "arrived": totals.arrived, "departed": totals.departed,
            "buried": graveyards.buried_yesterday(day), "outside_full": graveyards.outside_full[1],
            "outside_not_fetched": graveyards.outside_not_fetched[1], "gone_households": gone}));
    }
}

fn share(count: usize, of: usize) -> f64 {
    if of == 0 { 0.0 } else { count as f64 / of as f64 }
}

// The value at each quantile of `values`, nearest rank below.
fn at_quantiles(values: &mut [f32], quantiles: &[f32]) -> Vec<f32> {
    values.sort_unstable_by(f32::total_cmp);
    let last = values.len().saturating_sub(1) as f32;
    quantiles.iter().map(|q| values.get((q * last) as usize).copied().unwrap_or(0.0)).collect()
}

fn quantiles(values: impl Iterator<Item = f32>) -> Value {
    let mut values: Vec<f32> = values.collect();
    let at = at_quantiles(&mut values, &[0.25, 0.5, 0.75, 0.9, 1.0]);
    json!({"count": values.len(), "p25": at[0], "p50": at[1], "p75": at[2], "p90": at[3], "max": at[4]})
}

// How a score or its target spreads over the households.
fn spread(values: impl Iterator<Item = f32>) -> Value {
    let mut values: Vec<f32> = values.collect();
    let under = |limit: f32| share(values.iter().filter(|&&v| v < limit).count(), values.len());
    let (under_40, under_20) = (under(40.0), under(20.0));
    let mean = values.iter().sum::<f32>() / values.len().max(1) as f32;
    let at = at_quantiles(&mut values, &[0.1, 0.5, 0.9]);
    json!({"p10": at[0], "p50": at[1], "p90": at[2], "mean": mean, "under_40": under_40, "under_20": under_20})
}

/// Runs `question` on `core`: a row a day and the summary. O(the days' frames + household-days ×
/// members + hours × receipts).
pub(in super::super) fn happiness(
    core: &mut SimCore,
    clock: &mut Clock,
    question: Question,
) -> Outcome<(Vec<Value>, Value)> {
    let mut watch = Watch::new(core, question.limits)?;
    let to = RunTo::at(&format!("+{}", 24 * question.days), None)?;
    let first = clock.days.len();
    run_to_observed(core, clock, &to, &mut watch)?;
    let rows: Vec<Value> = (0..question.days)
        .map(|day| {
            let picks = watch.day_picks(day);
            let sets: Vec<Value> = (0..watch.limits.len()).map(|set| watch.score_row(set, &picks)).collect();
            json!({"day": day + 1, "households": picks.len(), "sets": sets})
        })
        .collect();
    // The households that left in a day by the departures queue, and evictions, are counted by
    // the food aid watch the run keeps.
    let flows: Vec<Value> = clock.days[first..].iter().map(|day| day["food_aid"]["flows"].clone()).collect();
    for (day, flows) in watch.days.iter_mut().zip(flows) {
        day["flows"] = flows;
    }
    let all: Vec<usize> = (0..watch.seen.len()).collect();
    let mut receipts = BTreeMap::<&str, (u32, f64)>::new();
    core.households.job_funding.customers.visit_committed(|_, _, resource, units| {
        let row = receipts.entry(watch.catalog.resource_id_for_runtime_id(resource).unwrap_or("?")).or_default();
        row.0 += 1;
        row.1 += units;
    });
    let summary = json!({"days": question.days, "households": core.households.households.len(),
        "homes_by_level": (1..=3).map(|level| {
            core.households.households.iter()
                .filter_map(|h| core.allocator.buildings.get(h.home_building_id))
                .filter(|home| home.level.max(1) == level).count()
        }).collect::<Vec<_>>(),
        "waste_stations": core.waste_stations().count(),
        "cemeteries": core.households.graveyards.yards().len(),
        "receipts": receipts,
        "all_days": watch.causes(&all), "last_day": watch.causes(&watch.day_picks(question.days - 1)),
        "city_days": watch.days});
    Ok((rows, summary))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn well_placed() -> Seen {
        Seen {
            housed: true,
            reserve_days: 14.0,
            stay_days: 3.0,
            adults: 2,
            trip_min: Some(15),
            store_m: Some(300.0),
            services: 4,
            of_services: 6,
            ..Seen::default()
        }
    }

    // The design's worked households (`docs/roadmap.md` `CIV-03`): targets by the table, and the
    // score reaches one in steps of at most 3.
    #[test]
    fn the_table_gives_the_designs_worked_households_their_targets() {
        let well = well_placed();
        assert_eq!(well.target(TRIP_LIMITS), 71);
        let mill = Seen { smoke: 67.5, store_m: Some(900.0), services: 2, ..well };
        assert_eq!(mill.target(TRIP_LIMITS), 50 - 25 + 4 + 4 + 4);
        let jobless = Seen {
            adults: 1, jobless: 1, reserve_days: 0.3, stay_days: 0.5, trip_min: None,
            store_m: Some(900.0), services: 0, ..well
        };
        assert_eq!(jobless.target(TRIP_LIMITS), 24);
        assert_eq!(Seen { arrears: 3.0, ..jobless }.target(TRIP_LIMITS), 18);
        let far = Seen { trip_min: Some(80), noise: 73.0, reserve_days: 5.0, services: 2, ..well };
        assert_eq!(far.target(TRIP_LIMITS), 38);
        assert_eq!(far.target([80, 90, 100]), 54);
        let family = Seen { trip_min: Some(25), reserve_days: 5.0, services: 2, noise: 47.0, ..well };
        assert_eq!(family.target(TRIP_LIMITS), 59);
        let homeless = Seen { housed: false, stay_days: 0.0, ..well };
        assert_eq!(homeless.target(TRIP_LIMITS), 50 + 4 + 4 - 30);
        // What rounding leaves of a paid bill is no debt.
        assert_eq!(Seen { arrears: 1e-5, ..jobless }.target(TRIP_LIMITS), 24);
        let dirty = Seen { since_emptied: true, dead: 3, outside: 1, ..well };
        let dirty = Seen { smoke: 24.0, without_school: 1, ..dirty };
        let targets = [0, 1, 2].map(|kind| dirty.for_score(kind).target(TRIP_LIMITS));
        assert_eq!(targets, [71 - 5 - 2 - 10 - 8, 71 - 2 - 10 - 8, 71]);
        let mut score = START_SCORE as u8;
        for expected in [53, 56, 59, 62, 65, 68, 71, 71] {
            score = step(score, 71);
            assert_eq!(score, expected);
        }
        assert_eq!(step(50, 49), 49);
    }

    #[test]
    fn the_question_reads_its_days_and_rising_limits() {
        let given = Question::parse(Some("3"), &["10:20:30".into(), "20:20:20".into()]).unwrap();
        assert_eq!((given.days, given.limits), (3, vec![[10, 20, 30], [20, 20, 20]]));
        assert_eq!(Question::parse(None, &[]).unwrap().limits, [TRIP_LIMITS]);
        assert!(Question::parse(Some("0"), &[]).is_err());
        assert!(Question::parse(None, &["30:20:40".into()]).is_err());
        assert!(Question::parse(None, &["30:40".into()]).is_err());
    }
}
