// SPDX-License-Identifier: GPL-3.0-or-later

//! `{"op":"run"}` and `query --at`: whole simulation frames until the clock reaches a time, at
//! the core's speed (the fastest when paused, as the benchmark cities run), and at every day the
//! clock enters, the day record `SIM-02`'s envelope samples (`populated_city::day_record`): its
//! fingerprint, named parts and city totals.

use super::super::Outcome;
use crate::nodes::sim::core::day_record::{
    day_fingerprint, food_aid_counts, sampled_day_departures, semantic_fingerprint, watch_food_aid,
};
use crate::nodes::sim::core::{EconomyObserver, FRAME_DT_S, PopulatedCity, SimCore};
use crate::simulation::core::time::SIMULATION_SPEED_STEPS;
use serde_json::{Map, Value, json};

const MINUTES_PER_DAY: u64 = 24 * 60;

/// What a scene carries beside its core across runs: the departures its sampled days added to
/// the city record (`PopulatedCity`), and the day records of its runs so far.
#[derive(Clone, Debug, Default)]
pub(in super::super) struct Clock {
    pub(in super::super) departures: u32,
    pub(in super::super) days: Vec<Value>,
}

/// Where a run ends: a clock time, or minutes from the start; at a speed or the core's.
#[derive(Clone, Debug)]
pub(in super::super) struct RunTo {
    until: Option<u64>,
    minutes: u64,
    speed: Option<f32>,
}

/// The absolute operational minute of `core`'s clock (day 1, 00:00 is 0).
pub(in super::super) fn absolute_minute(core: &SimCore) -> u64 {
    u64::from(core.time.day_index.saturating_sub(1)) * MINUTES_PER_DAY + u64::from(core.time.minute_of_day)
}

/// `D:HH:MM` (or `D:HH`) as an absolute minute.
pub(in super::super) fn parse_clock(text: &str) -> Outcome<u64> {
    let parts: Vec<u64> = text.split(':').map(str::parse).collect::<Result<_, _>>().map_err(|_| {
        format!("a clock time is DAY:HH:MM, not '{text}'")
    })?;
    match *parts.as_slice() {
        [day, hour, minute] if day >= 1 && hour < 24 && minute < 60 => {
            Ok((day - 1) * MINUTES_PER_DAY + hour * 60 + minute)
        }
        [day, hour] if day >= 1 && hour < 24 => Ok((day - 1) * MINUTES_PER_DAY + hour * 60),
        _ => Err(format!("a clock time is DAY:HH:MM, not '{text}'").into()),
    }
}

/// An absolute minute as `D:HH:MM`.
pub(in super::super) fn clock_text(minute: u64) -> String {
    let day = minute / MINUTES_PER_DAY + 1;
    let of_day = minute % MINUTES_PER_DAY;
    format!("{day}:{:02}:{:02}", of_day / 60, of_day % 60)
}

impl RunTo {
    /// `{"op":"run"}`: `until` a clock time, or `days`, `hours` and `minutes` (summed); `speed`.
    pub(super) fn parse(op: &Value) -> Outcome<Self> {
        let get = |key: &str| op.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        let minutes = ((get("days") * 24.0 + get("hours")) * 60.0 + get("minutes")).round();
        let until = op.get("until").and_then(Value::as_str).map(parse_clock).transpose()?;
        if until.is_some() == (minutes > 0.0) {
            return Err("op run: `until` a clock time, or `days`, `hours` or `minutes` (not both)".into());
        }
        let speed = op.get("speed").and_then(Value::as_f64).map(|s| s as f32);
        Ok(Self { until, minutes: minutes.max(0.0) as u64, speed })
    }

    /// `query --at`: `D:HH:MM`, or `+H` hours from the save's clock.
    pub(in super::super) fn at(text: &str, speed: Option<f32>) -> Outcome<Self> {
        match text.strip_prefix('+') {
            Some(hours) => {
                let hours: f64 = hours.parse().map_err(|_| format!("--at +H expects hours, not '{text}'"))?;
                Ok(Self { until: None, minutes: (hours * 60.0).round().max(0.0) as u64, speed })
            }
            None => Ok(Self { until: Some(parse_clock(text)?), minutes: 0, speed }),
        }
    }
}

/// The day record of `core` now, with the departures sampled so far: the envelope's
/// `SIM02_DAY` fingerprint, its named parts and the city record.
pub(in super::super) fn day_row(core: &SimCore, departures: u32) -> Value {
    let record = PopulatedCity::record_of(core, departures);
    let parts = semantic_fingerprint(core, &record);
    let named: Map<String, Value> = parts.iter().map(|(name, hash)| ((*name).to_owned(), (*hash).into())).collect();
    json!({"day": record.day, "clock": clock_text(absolute_minute(core)),
        "fingerprint": day_fingerprint(&parts), "parts": named,
        "households": record.households, "residents": record.residents, "employed": record.employed,
        "jobs": record.jobs, "buildings": record.buildings, "vacant_homes": record.vacant_homes,
        "unhoused_households": record.unhoused_households, "net_open_jobs": record.net_open_jobs,
        "departures": record.departures, "treasury": record.treasury,
        "food_aid": food_aid_counts(core)})
}

/// Steps whole frames until the clock reaches `to`, recording each day it enters into `clock`
/// (after its sampled departures, as the envelope records a day); the run's report row.
/// O(frames × the frame's own work).
pub(in super::super) fn run_to(core: &mut SimCore, clock: &mut Clock, to: &RunTo) -> Outcome<Value> {
    run_to_observed(core, clock, to, &mut ())
}

/// [`run_to`] with `observer` told of the slots' economy events: the city goes the same way.
pub(in super::super) fn run_to_observed(
    core: &mut SimCore,
    clock: &mut Clock,
    to: &RunTo,
    observer: &mut (impl EconomyObserver + Send),
) -> Outcome<Value> {
    let start = absolute_minute(core);
    let end = to.until.unwrap_or(start + to.minutes);
    if end < start {
        return Err(format!("the clock is at {}, past {}", clock_text(start), clock_text(end)).into());
    }
    let fastest = SIMULATION_SPEED_STEPS[SIMULATION_SPEED_STEPS.len() - 1];
    let speed = to
        .speed
        .unwrap_or(if core.time.speed_multiplier > 0.0 { core.time.speed_multiplier } else { fastest });
    if !(speed > 0.0 && speed <= fastest) {
        return Err(format!("a run's speed is above 0 and at most {fastest}, not {speed}").into());
    }
    core.time.speed_multiplier = speed;
    watch_food_aid(core);
    let mut day = core.time.day_index;
    let mut frames = 0u64;
    let first = clock.days.len();
    while absolute_minute(core) < end {
        core.step_frame_observed(FRAME_DT_S, observer);
        frames += 1;
        if core.time.day_index != day {
            day = core.time.day_index;
            clock.departures += sampled_day_departures(core);
            clock.days.push(day_row(core, clock.departures));
            core.households.take_food_aid_flows();
        }
    }
    let days: Vec<Value> = clock.days[first..].iter().map(|d| d["day"].clone()).collect();
    Ok(json!({"op": "run", "from": clock_text(start), "to": clock_text(absolute_minute(core)),
        "speed": speed, "frames": frames, "days": days}))
}
