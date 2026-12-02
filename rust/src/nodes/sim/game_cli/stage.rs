// SPDX-License-Identifier: GPL-3.0-or-later

//! A scene's operations after its lots (`ops`): staging, each through the fixtures' own
//! mutators and the game's own code, each reporting what it did as rows. `free_lots` and
//! `bulldoze:I` clear buildings; `fill_parking` parks a car in every free bay (the stills' and
//! the game's debug fill: these cars are no household's, so a save does not keep them);
//! `{"op":"run"}` steps whole simulation frames, recording each day's `SIM-02` record;
//! `{"op":"walk"}` ticks agent movement alone, as the walker tests do, and measures each leg
//! walked; `{"op":"door_walkers"}` and `{"op":"yard_walkers"}` set walkers on a building's door
//! leg or yard walks (`PARK-40` rounds W2 and W3).

mod run;
mod walk;
mod walkers;

use super::Outcome;
use crate::nodes::sim::core::SimCore;
use serde_json::{Value, json};

pub(super) use run::{Clock, RunTo, absolute_minute, clock_text, day_row, run_to};

/// The building an operation names: a scene's lot (by its row) or a building by index.
#[derive(Clone, Copy, Debug)]
enum Target {
    Lot(usize),
    Building(usize),
}

/// One operation, parsed.
#[derive(Clone, Debug)]
enum Op {
    FreeLots,
    Bulldoze(usize),
    FillParking,
    Run(run::RunTo),
    Walk { seconds: f32 },
    DoorWalkers { target: Target, at: Vec<f32>, leaving: walkers::Leaving },
    YardWalkers { target: Target, at: walkers::Fractions },
}

/// A scene's state the operations work on: the core, its lot rows, its clock and the reports.
pub(super) struct Stage<'a> {
    pub(super) core: &'a mut SimCore,
    pub(super) lots: &'a [Value],
    pub(super) clock: &'a mut Clock,
    pub(super) report: &'a mut Vec<Value>,
}

// A number field of an operation, if present.
fn number(op: &Value, key: &str) -> Outcome<Option<f64>> {
    match op.get(key) {
        None => Ok(None),
        Some(v) => v
            .as_f64()
            .map(Some)
            .ok_or_else(|| format!("op {}: {key} is a number", op["op"]).into()),
    }
}

fn target(op: &Value) -> Outcome<Target> {
    match (op.get("lot").and_then(Value::as_u64), op.get("building").and_then(Value::as_u64)) {
        (Some(lot), None) => Ok(Target::Lot(lot as usize)),
        (None, Some(building)) => Ok(Target::Building(building as usize)),
        _ => Err(format!("op {}: name one `lot` (a scene lot) or `building` (an index)", op["op"]).into()),
    }
}

// The fractions of `at`, each 0 to 1.
fn fractions(op: &Value, key: &str) -> Outcome<Option<Vec<f32>>> {
    let Some(list) = op.get(key) else { return Ok(None) };
    let values: Vec<f32> = list
        .as_array()
        .ok_or_else(|| format!("op {}: {key} is a list of fractions", op["op"]))?
        .iter()
        .map(|v| v.as_f64().map(|x| x as f32).filter(|x| (0.0..=1.0).contains(x)))
        .collect::<Option<_>>()
        .ok_or_else(|| format!("op {}: {key} holds fractions from 0 to 1", op["op"]))?;
    Ok(Some(values))
}

// The keys an operation may carry beyond `op`.
fn known(op: &Value, keys: &[&str]) -> Outcome<()> {
    for key in op.as_object().into_iter().flat_map(|o| o.keys()) {
        if key != "op" && !keys.contains(&key.as_str()) {
            return Err(format!("op {}: unknown field '{key}' ({})", op["op"], keys.join(", ")).into());
        }
    }
    Ok(())
}

fn parse(op: &Value) -> Outcome<Op> {
    if let Some(name) = op.as_str() {
        return match name.split_once(':') {
            None if name == "free_lots" => Ok(Op::FreeLots),
            None if name == "fill_parking" => Ok(Op::FillParking),
            Some(("bulldoze", which)) => which
                .parse()
                .map(Op::Bulldoze)
                .map_err(|_| format!("bulldoze:I expects a building index, not '{which}'").into()),
            _ => Err(format!("unknown op '{name}' (free_lots, bulldoze:I, fill_parking, or an object)").into()),
        };
    }
    let kind = op.get("op").and_then(Value::as_str).ok_or("an object op names its `op`")?;
    match kind {
        "run" => {
            known(op, &["days", "hours", "minutes", "until", "speed"])?;
            Ok(Op::Run(run::RunTo::parse(op)?))
        }
        "walk" => {
            known(op, &["seconds"])?;
            Ok(Op::Walk { seconds: number(op, "seconds")?.unwrap_or(600.0) as f32 })
        }
        "door_walkers" => {
            known(op, &["lot", "building", "at", "leaving"])?;
            Ok(Op::DoorWalkers {
                target: target(op)?,
                at: fractions(op, "at")?.ok_or("op door_walkers: `at` lists the fractions along the leg")?,
                leaving: walkers::Leaving::parse(op.get("leaving"))?,
            })
        }
        "yard_walkers" => {
            known(op, &["lot", "building", "at", "from", "step"])?;
            let at = match (fractions(op, "at")?, number(op, "from")?, number(op, "step")?) {
                (Some(at), None, None) => walkers::Fractions::List(at),
                (None, Some(from), Some(step)) => walkers::Fractions::Steps(from as f32, step as f32),
                _ => return Err("op yard_walkers: `at` (a fraction per place) or `from` and `step`".into()),
            };
            Ok(Op::YardWalkers { target: target(op)?, at })
        }
        "free_lots" | "fill_parking" => {
            known(op, &[])?;
            parse(&Value::from(kind))
        }
        other => Err(format!(
            "unknown op '{other}' (run, walk, door_walkers, yard_walkers, free_lots, fill_parking, bulldoze:I)"
        )
        .into()),
    }
}

/// Checks every operation of a spec before anything is built.
pub(super) fn check(ops: &[Value]) -> Outcome<()> {
    ops.iter().try_for_each(|op| parse(op).map(|_| ()))
}

impl Stage<'_> {
    // The building `target` names: a built scene lot or a building of the core; `None` for a
    // refused lot (a sweep refuses some), which the operation skips.
    fn building(&self, target: Target) -> Outcome<Option<usize>> {
        let idx = match target {
            Target::Lot(lot) => {
                let row = self
                    .lots
                    .get(lot)
                    .ok_or_else(|| format!("lot {lot}: the scene has {} lots", self.lots.len()))?;
                match row.get("building").and_then(Value::as_u64) {
                    Some(idx) => idx as usize,
                    None => return Ok(None),
                }
            }
            Target::Building(idx) => idx,
        };
        if idx >= self.core.allocator.buildings.len() {
            return Err(format!("building {idx}: the scene has {}", self.core.allocator.buildings.len()).into());
        }
        Ok(Some(idx))
    }

    // The row of an operation skipped on a refused lot.
    fn skipped(op: &str, target: Target) -> Value {
        let lot = match target {
            Target::Lot(lot) | Target::Building(lot) => lot,
        };
        json!({"op": op, "lot": lot, "skipped": "the lot was refused"})
    }

    /// Applies `ops` in order, appending each one's report rows.
    pub(super) fn apply(&mut self, ops: &[Value]) -> Outcome<()> {
        for op in ops {
            match parse(op)? {
                Op::FreeLots => {
                    let before = self.core.allocator.buildings.len();
                    while let Some(last) = self.core.allocator.buildings.len().checked_sub(1) {
                        if !self.core.bulldoze_building(last) {
                            return Err(format!("building {last} would not bulldoze").into());
                        }
                    }
                    self.core.prepare_cell_lots_internal();
                    self.core.build_snapshot();
                    self.report.push(json!({"op": "free_lots", "removed": before}));
                }
                Op::Bulldoze(idx) => {
                    if idx >= self.core.allocator.buildings.len() || !self.core.bulldoze_building(idx) {
                        return Err(format!("building {idx} would not bulldoze").into());
                    }
                    self.core.build_snapshot();
                    self.report.push(json!({"op": "bulldoze", "building": idx}));
                }
                Op::FillParking => {
                    self.core.publish_pending_building_site_changes();
                    let cars = self.core.parking.fill_test_fleet();
                    self.report.push(json!({"op": "fill_parking", "cars": cars}));
                }
                Op::Run(to) => {
                    let row = run_to(self.core, self.clock, &to)?;
                    self.report.push(row);
                }
                Op::Walk { seconds } => self.report.extend(walk::walk(self.core, seconds)),
                Op::DoorWalkers { target, at, leaving } => {
                    let row = match self.building(target)? {
                        Some(idx) => walkers::door_walkers(self.core, idx, &at, leaving),
                        None => Self::skipped("door_walkers", target),
                    };
                    self.report.push(row);
                }
                Op::YardWalkers { target, at } => {
                    let row = match self.building(target)? {
                        Some(idx) => walkers::yard_walkers(self.core, idx, &at)?,
                        None => Self::skipped("yard_walkers", target),
                    };
                    self.report.push(row);
                }
            }
        }
        Ok(())
    }
}
