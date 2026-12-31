// SPDX-License-Identifier: GPL-3.0-or-later

//! `query SAVE happiness [--days D] [--trip A:B:C,...]` (`CIV-03`): runs the save's clock `D`
//! days on (14 when left out) and counts at every household's own daily phase what the causes of
//! its happiness read and the points the game's own table gives them (`docs/happiness.md`). Beside
//! the game's score stand what-ifs, each walked from the start score of the first day: for every
//! set of trip limits `A:B:C` (minutes: a short trip to `A`, a long one over `B`, a very long one
//! over `C`; the game's when left out), as if garbage were collected, and as if nobody lacked a
//! school place or a grave and there was no smoke. A row a day; the summary has the causes over
//! all days and on the last, and a day's dead, leavers, the housing reviews of unhappy families, how
//! happy the city was and how many of its hours had which pace of newcomers. The run only watches
//! ([`EconomyObserver`]), so the city goes as it goes without the question.

use super::super::Outcome;
use super::super::stage::{Clock, RunTo, run_to_observed};
use crate::nodes::sim::core::{EconomyObserver, SimCore};
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::agents::AGE_CHILD;
use crate::simulation::economy::agents::ages::{ADULT_AGE, SCHOOL_AGE, age_on};
use crate::simulation::economy::definitions::{
    EducationTier, HappinessRuntimeTuning, RuntimeEconomyCatalog, RuntimeEconomyTuning,
    load_runtime_economy_catalog, load_runtime_economy_tuning,
};
use crate::simulation::economy::households::happiness::{
    CAUSES, CauseInputs, HomeInputs, Surroundings, step, target,
};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// The scores kept for a set of trip limits: with every cause; as if garbage were collected; and
/// as if the city also had school places and graves for all, swept streets and no smoke, which
/// shows what the causes of the household itself, its trip, shops and noise give.
const SCORES: [&str; 3] = ["score", "score_if_collected", "score_if_served"];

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
        Ok(Self { days, limits })
    }
}

/// One household at its daily phase: what the causes read, and what only the tool counts.
#[derive(Clone, Copy, Debug, Default)]
struct Seen {
    // Days since the run began.
    day: u32,
    inputs: CauseInputs,
    // The game's score after this day's step.
    score: u8,
    // The pantry is empty and the shopper has the basket paid for.
    basket_coming: bool,
    power_owed: f32,
    // Residents of 18 to 21 at a university; they are in the child group, never among the adults.
    students: u16,
    pupils: u16,
    // Workers whose workplace is their own home, and those without an estimate.
    at_home: u16,
    unknown: u16,
    // Garbage beside the bins, however long they have been full.
    garbage: bool,
}

impl Seen {
    // The household as score `kind` of [`SCORES`] takes it.
    fn for_score(&self, kind: usize) -> CauseInputs {
        let served = |home: HomeInputs| HomeInputs {
            lacks_school: home.lacks_school && kind < 2,
            around: Surroundings {
                smoke: if kind < 2 { home.around.smoke } else { 0.0 },
                garbage_left: home.around.garbage_left && kind == 0,
                unswept_min: if kind < 2 { home.around.unswept_min } else { 0 },
                ..home.around
            },
            ..home
        };
        let dead = if kind < 2 { self.inputs.dead } else { [0; 2] };
        CauseInputs { dead, home: self.inputs.home.map(served), ..self.inputs }
    }

    fn home(&self, test: impl Fn(&HomeInputs) -> bool) -> bool {
        self.inputs.home.as_ref().is_some_and(test)
    }

    fn trip(&self) -> Option<u16> {
        self.inputs.home.and_then(|home| home.trip_minutes)
    }

    // The words the cause `name` gives it.
    fn word(&self, name: &str, tuning: &HappinessRuntimeTuning) -> &'static str {
        let cause = CAUSES.iter().find(|(cause, _)| *cause == name);
        cause.map_or("", |(_, points)| points(&self.inputs, tuning).word)
    }
}

// A household between two of its days.
struct Track {
    scores: Vec<u8>,
    housed: bool,
    unhoused_days: u32,
}

/// The watcher of the run.
struct Watch {
    catalog: Arc<RuntimeEconomyCatalog>,
    tuning: Arc<RuntimeEconomyTuning>,
    // The game's tuning with each set of trip limits.
    sets: Vec<HappinessRuntimeTuning>,
    start_minute: u64,
    tracks: HashMap<u64, Track>,
    seen: Vec<Seen>,
    // One of each `SCORES` for each of `sets` a sample of `seen`.
    scores: Vec<u8>,
    // Hours of the running day by the newcomers' pace, in thirds of the usual one.
    newcomer_hours: BTreeMap<u32, u32>,
    days: Vec<Value>,
}

fn minute(core: &SimCore) -> u64 {
    super::super::stage::absolute_minute(core)
}

impl Watch {
    fn new(core: &SimCore, limits: &[[u16; 3]]) -> Outcome<Self> {
        let tuning = load_runtime_economy_tuning()?;
        let mut sets: Vec<HappinessRuntimeTuning> = limits
            .iter()
            .map(|&trip_minutes| HappinessRuntimeTuning { trip_minutes, ..tuning.happiness.clone() })
            .collect();
        if sets.is_empty() {
            sets.push(tuning.happiness.clone());
        }
        Ok(Self {
            catalog: load_runtime_economy_catalog()?,
            tuning,
            sets,
            start_minute: minute(core),
            tracks: HashMap::new(),
            seen: Vec::new(),
            scores: Vec::new(),
            newcomer_hours: BTreeMap::new(),
            days: Vec::new(),
        })
    }

    // Household `hid` as it stands. O(members + its home's bins).
    fn see(&self, core: &SimCore, hid: usize) -> Seen {
        let household = &core.households.households[hid];
        let inputs = core.cause_inputs(hid, &self.catalog, &self.tuning);
        let mut seen = Seen {
            day: ((minute(core) - self.start_minute) / 1_440) as u32,
            inputs,
            score: household.happiness.score,
            basket_coming: inputs.no_food && household.reserved_amount > 0.0,
            power_owed: household.power_arrears.total(),
            garbage: inputs.home.is_some() && core.garbage_is_left(household.home_building_id, 0),
            ..Seen::default()
        };
        let a = &core.agents;
        for i in a.household_members(hid) {
            if a.age_group[i] == AGE_CHILD {
                let age = age_on(a.birth_day[i], core.time.day_index).unwrap_or(0);
                let studies = a.school_building[i] != usize::MAX
                    && a.education[i] != EducationTier::None as u8;
                seen.pupils += u16::from((SCHOOL_AGE..ADULT_AGE).contains(&age));
                seen.students += u16::from(age >= ADULT_AGE && studies);
            } else if a.work_building[i] != usize::MAX {
                let at_home = a.work_building[i] == a.home_building[i];
                seen.at_home += u16::from(at_home);
                seen.unknown += u16::from(!at_home && a.cached_commute_minutes[i] == 0);
            }
        }
        seen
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
        let tuning = &self.sets[set];
        let targets = picks.iter().map(|&k| f32::from(target(&self.seen[k].inputs, tuning)));
        let trip = |word: &str| {
            let given = picks.iter().filter(|&&k| self.seen[k].word("trip", tuning) == word);
            share(given.count(), picks.len())
        };
        let mut row = json!({"limits": tuning.trip_minutes, "target": spread(targets),
            "trip": {"short": trip("trip_short"), "long": trip("trip_long"),
                "very_long": trip("trip_very_long")}});
        for (kind, name) in SCORES.iter().enumerate() {
            let at = |k: usize| SCORES.len() * (k * self.sets.len() + set) + kind;
            row[*name] = spread(picks.iter().map(|&k| f32::from(self.scores[at(k)])));
        }
        row
    }

    // The causes over the samples `picks`.
    fn causes(&self, picks: &[usize]) -> Value {
        let tuning = &self.tuning.happiness;
        let all: Vec<&Seen> = picks.iter().map(|&k| &self.seen[k]).collect();
        let part = |test: &dyn Fn(&Seen) -> bool| share(all.iter().filter(|s| test(s)).count(), all.len());
        let homes = all.iter().filter(|s| s.inputs.home.is_some()).count();
        let of_homes = |test: &dyn Fn(&HomeInputs) -> bool| {
            share(all.iter().filter(|s| s.home(test)).count(), homes)
        };
        let mut points = Map::new();
        for (name, cause) in CAUSES {
            let given: Vec<i32> =
                all.iter().map(|s| i32::from(cause(&s.inputs, tuning).points)).collect();
            points.insert(name.into(), json!({
                "plus": share(given.iter().filter(|&&p| p > 0).count(), all.len()),
                "minus": share(given.iter().filter(|&&p| p < 0).count(), all.len()),
                "mean": given.iter().sum::<i32>() as f32 / all.len().max(1) as f32}));
        }
        let mut held = BTreeMap::<String, u32>::new();
        for [served, bought] in all.iter().filter_map(|s| s.inputs.home).map(|home| home.services) {
            *held.entry(format!("{served} of {bought}")).or_default() += 1;
        }
        let workers = |s: &Seen| s.trip().is_some() || s.unknown > 0;
        let with_workers = all.iter().filter(|s| workers(s)).count();
        let of_workers = |test: &dyn Fn(&Seen) -> bool| {
            share(all.iter().filter(|s| workers(s) && test(s)).count(), with_workers)
        };
        let at_homes = |read: fn(&HomeInputs) -> f32| {
            quantiles(all.iter().filter_map(|s| s.inputs.home.as_ref().map(read)))
        };
        json!({"samples": all.len(), "points": points,
            "housed": part(&|s| s.inputs.home.is_some()), "empty_pantry": part(&|s| s.inputs.no_food),
            "empty_basket_coming": part(&|s| s.basket_coming), "food_aid": part(&|s| s.inputs.on_food_aid),
            "reserve_days": quantiles(all.iter().map(|s| s.inputs.reserve_days)),
            "under_stay": part(&|s| s.word("savings", tuning) == "savings_low"),
            "over_12_days": part(&|s| s.word("savings", tuning) == "savings_good"),
            "power_arrears": {"unpaid": part(&|s| s.power_owed >= tuning.power_unpaid_from),
                "over_0": part(&|s| s.power_owed > 0.0),
                "owed": quantiles(all.iter().map(|s| s.power_owed).filter(|&owed| owed > 0.0))},
            "without_work": {"all": part(&|s| s.word("work", tuning) == "no_work"),
                "some": part(&|s| s.word("work", tuning) == "some_without_work"),
                "no_adult": part(&|s| s.inputs.adults == 0), "with_student": part(&|s| s.students > 0)},
            "trip_min": quantiles(all.iter().filter_map(|s| s.trip()).map(f32::from)),
            "of_households_with_workers": {"households": with_workers,
                "no_estimate": of_workers(&|s| s.trip().is_none()),
                "only_at_home": of_workers(&|s| s.trip() == Some(0) && s.at_home > 0)},
            "store_m": quantiles(all.iter().filter_map(|s| s.inputs.home?.store_m)),
            "store": {"to_400": of_homes(&|h| h.store_m.is_some_and(|m| m <= tuning.store_near_m)),
                "over_1500": of_homes(&|h| h.store_m.is_some_and(|m| m > tuning.store_far_m)),
                "none": of_homes(&|h| h.store_m.is_none())},
            "school": {"with_pupil": part(&|s| s.pupils > 0), "without_place": part(&|s| s.home(|h| h.lacks_school))},
            "services": held, "smoke": at_homes(|h| h.around.smoke), "noise": at_homes(|h| h.around.noise),
            "garbage": {"beside_bins": share(all.iter().filter(|s| s.garbage).count(), homes),
                "left": of_homes(&|h| h.around.garbage_left)}})
    }

    fn day_picks(&self, day: u32) -> Vec<usize> {
        (0..self.seen.len()).filter(|&k| self.seen[k].day == day).collect()
    }
}

impl EconomyObserver for Watch {
    fn household_day_closed(&mut self, core: &SimCore, hid: usize) {
        let household = &core.households.households[hid];
        if household.member_count == 0 {
            return;
        }
        let seen = self.see(core, hid);
        let start = self.tuning.happiness.start;
        let track = self
            .tracks
            .entry(core.households.handles.handle(hid).to_bits())
            .or_insert_with(|| Track {
                scores: vec![start; SCORES.len() * self.sets.len()],
                housed: false,
                unhoused_days: 0,
            });
        track.housed = seen.inputs.home.is_some();
        track.unhoused_days = household.unhoused_days_elapsed;
        for (scores, tuning) in track.scores.chunks_mut(SCORES.len()).zip(&self.sets) {
            for (kind, score) in scores.iter_mut().enumerate() {
                *score = step(*score, target(&seen.for_score(kind), tuning), tuning);
            }
        }
        self.scores.extend_from_slice(&track.scores);
        self.seen.push(seen);
    }

    fn hourly_economy(&mut self, core: &SimCore) {
        let city = core.demand.city_happiness(&core.households);
        *self.newcomer_hours.entry(city.newcomer_thirds(&self.tuning.happiness)).or_default() += 1;
    }

    fn day_closed(&mut self, core: &SimCore) {
        let gone = self.take_gone(core);
        let day = core.time.day_index;
        let totals = &core.households.last_day_totals;
        let graveyards = &core.households.graveyards;
        let city = core.demand.city_happiness(&core.households);
        let reviews = core.households.last_unhappy_reviews;
        let of_reviews = |counts: [u32; 2]| json!({"smoke_or_noise": counts[0], "trip": counts[1]});
        self.days.push(json!({"day": day, "city": {"mean": city.mean(), "households": city.households,
                "unhappy": city.unhappy, "left_in_10_days": city.left},
            "left_unhappy_or_homeless": core.households.left_by_day[1],
            "searches": of_reviews(reviews.searches), "moved": of_reviews(reviews.moved),
            "hours_by_newcomer_thirds": std::mem::take(&mut self.newcomer_hours),
            "died": totals.died, "born": totals.born,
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
/// members).
pub(in super::super) fn happiness(
    core: &mut SimCore,
    clock: &mut Clock,
    question: Question,
) -> Outcome<(Vec<Value>, Value)> {
    let mut watch = Watch::new(core, &question.limits)?;
    let to = RunTo::at(&format!("+{}", 24 * question.days), None)?;
    let first = clock.days.len();
    run_to_observed(core, clock, &to, &mut watch)?;
    let rows: Vec<Value> = (0..question.days)
        .map(|day| {
            let picks = watch.day_picks(day);
            let sets: Vec<Value> = (0..watch.sets.len()).map(|set| watch.score_row(set, &picks)).collect();
            json!({"day": day + 1, "households": picks.len(), "sets": sets,
                "happiness": spread(picks.iter().map(|&k| f32::from(watch.seen[k].score)))})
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

    // Each what-if takes away its own causes and nothing else.
    #[test]
    fn the_what_ifs_take_away_garbage_then_what_the_city_lacks() {
        let tuning = load_runtime_economy_tuning().unwrap().happiness.clone();
        let around = Surroundings { smoke: 24.0, noise: 90.0, garbage_left: true, unswept_min: u32::MAX };
        let home = HomeInputs { lacks_school: true, store_m: Some(900.0), around, ..HomeInputs::default() };
        let inputs = CauseInputs { dead: [1, 3], home: Some(home), ..CauseInputs::default() };
        let seen = Seen { inputs, ..Seen::default() };
        let targets = [0, 1, 2].map(|kind| target(&seen.for_score(kind), &tuning));
        assert_eq!(targets, [50 - 15 - 5 - 1 - 2 - 10 - 8, 50 - 15 - 1 - 2 - 10 - 8, 50 - 15]);
        assert_eq!(target(&seen.inputs, &tuning), targets[0]);
    }

    #[test]
    fn the_question_reads_its_days_and_rising_limits() {
        let given = Question::parse(Some("3"), &["10:20:30".into(), "20:20:20".into()]).unwrap();
        assert_eq!((given.days, given.limits), (3, vec![[10, 20, 30], [20, 20, 20]]));
        assert!(Question::parse(None, &[]).unwrap().limits.is_empty());
        assert!(Question::parse(Some("0"), &[]).is_err());
        assert!(Question::parse(None, &["30:20:40".into()]).is_err());
        assert!(Question::parse(None, &["30:40".into()]).is_err());
    }
}
