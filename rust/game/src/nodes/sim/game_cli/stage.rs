// SPDX-License-Identifier: GPL-3.0-or-later

//! A scene's operations after its lots (`ops`): staging, each through the fixtures' own
//! mutators and the game's own code, each reporting what it did as rows. `free_lots` and
//! `bulldoze:I` clear buildings; `fill_parking` parks a car in every free bay (the stills' and
//! the game's debug fill: these cars are no household's, so a save does not keep them);
//! `{"op":"run"}` steps whole simulation frames, recording each day's `SIM-02` record;
//! `{"op":"walk"}` ticks agent movement alone, as the walker tests do, and measures each leg
//! walked; `{"op":"door_walkers"}` and `{"op":"yard_walkers"}` set walkers on a building's door
//! leg or yard walks (`PARK-40` rounds W2 and W3); `{"op":"truck"}` and `{"op":"commuter"}` send
//! a truck or a resident's car between two buildings and `{"op":"drive"}` ticks vehicle
//! movement, following each vehicle's drawn pose through its joins with the road (`PARK-41`);
//! `grow_full` fills the zoned free land with buildings through growth's own execution
//! (`PARCEL-42`: the land's capacity under today's rules, no demand asked) and `grow_scan`
//! through growth's own scan, hour after hour (`PARCEL-86`: the mix the land gives);
//! `{"op":"street"}` commits a street as the road tool does (`ECON-52`: free land beside a city),
//! plain or of a built-in `type` (`ROAD-148`: gravel), and `{"op":"roundabout"}` clicks the
//! Roundabout tool at a point (`ROAD-149`: a turning circle at a road's end);
//! `{"op":"zone"}` zones the parcel system's land by frontage lines (`PARCEL-09` round F2) and
//! `{"op":"place_parcel"}` puts one building on an exact free parcel (`PARCEL-08` round G3);
//! `{"op":"drag"}`, `{"op":"hover"}`, `{"op":"undo"}` and `{"op":"redo"}` drive the zoning tool
//! as a player does (`PARCEL-09` round F4); `{"op":"work_area"}` draws the field or extraction
//! area of a farm or a mine (`ECON-51` round PT-4b); `{"op":"place"}` puts an explicit building at a
//! point through its tool and `{"op":"bury"}` takes a cemetery's graves (`ECON-74`).

mod drive;
mod parcels;
mod run;
mod services;
mod walk;
mod walkers;
mod work_area;

use super::Outcome;
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::road_tool::intent::type_spec;
use crate::simulation::network::road_types::{BUILTIN_ROAD_TYPES, RoadAttributes, RoadType};
use crate::simulation::network::roundabouts::RoundaboutRequest;
use serde_json::{Value, json};

pub(super) use parcels::land_use_name;
pub(super) use run::{Clock, RunTo, absolute_minute, clock_text, day_row, run_to, run_to_observed};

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
    GrowFull,
    GrowScan,
    Bulldoze(usize),
    FillParking,
    MoveIn,
    Border([f32; 2]),
    // Its points, lanes each way (none: a walkway) and attributes.
    Street(Vec<[f32; 2]>, i32, RoadAttributes),
    Roundabout { at: [f32; 2], diameter_m: Option<f32> },
    Run(run::RunTo),
    Walk { seconds: f32 },
    DoorWalkers { target: Target, at: Vec<f32>, leaving: walkers::Leaving },
    YardWalkers { target: Target, at: walkers::Fractions },
    Truck { from: Target, to: Target, load: &'static drive::TruckLoad },
    Commuter { from: Target, to: Target },
    Drive { seconds: f32, trace: bool },
    Zone(parcels::Zoning),
    PlaceParcel(parcels::Placing),
    Gesture(parcels::Gesture),
    WorkArea { target: Target, polygon: Vec<[f32; 2]>, roads: bool },
    Bury { target: Target, graves: u32 },
    OutOfFood { families: usize },
    Place { asset: String, at: [f32; 2] },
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

// A vehicle op's end `key`: an object naming one `lot` or `building`.
fn end(op: &Value, key: &str) -> Outcome<Target> {
    let named = op.get(key).filter(|v| v.is_object()).ok_or_else(|| {
        format!("op {}: `{key}` is an object naming one `lot` or `building`", op["op"])
    })?;
    target(named).map_err(|_| format!("op {}: `{key}` names one `lot` or `building`", op["op"]).into())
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

// A street op's `type`: a built-in road type of one lane each way or the walkway by its id, as its
// lanes each way and attributes; without one the plain street of a scene (1.5 m sidewalks, 50 km/h).
fn street_type(ty: Option<&Value>) -> Outcome<(i32, RoadAttributes)> {
    let Some(ty) = ty else {
        return Ok((1, RoadAttributes::DEFAULT));
    };
    (BUILTIN_ROAD_TYPES.iter())
        .find(|builtin| ty.as_str() == Some(builtin.id))
        .and_then(|builtin| type_spec(&RoadType::from_builtin(builtin)).ok())
        .filter(|spec| matches!((spec.fwd_lanes, spec.bkw_lanes), (1, 1) | (0, 0)))
        .map(|spec| (i32::from(spec.fwd_lanes), spec.attributes))
        .ok_or_else(|| {
            "op street: `type` is builtin:road_2l, builtin:gravel or builtin:walkway".into()
        })
}

fn parse(op: &Value) -> Outcome<Op> {
    if let Some(name) = op.as_str() {
        return match name.split_once(':') {
            None if name == "free_lots" => Ok(Op::FreeLots),
            None if name == "grow_full" => Ok(Op::GrowFull),
            None if name == "grow_scan" => Ok(Op::GrowScan),
            None if name == "fill_parking" => Ok(Op::FillParking),
            None if name == "move_in" => Ok(Op::MoveIn),
            Some(("bulldoze", which)) => which
                .parse()
                .map(Op::Bulldoze)
                .map_err(|_| format!("bulldoze:I expects a building index, not '{which}'").into()),
            _ => Err(format!("unknown op '{name}' (free_lots, grow_full, grow_scan, bulldoze:I, fill_parking, move_in, or an object)").into()),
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
        "truck" => {
            known(op, &["from", "to", "class"])?;
            let load = drive::truck_load(op.get("class"))?;
            Ok(Op::Truck { from: end(op, "from")?, to: end(op, "to")?, load })
        }
        "commuter" => {
            known(op, &["from", "to"])?;
            Ok(Op::Commuter { from: end(op, "from")?, to: end(op, "to")? })
        }
        "drive" => {
            known(op, &["seconds", "trace"])?;
            let trace = match op.get("trace") {
                None => true,
                Some(v) => v.as_bool().ok_or("op drive: trace is true or false")?,
            };
            Ok(Op::Drive { seconds: number(op, "seconds")?.unwrap_or(60.0) as f32, trace })
        }
        "border" => {
            known(op, &["at"])?;
            let at = op.get("at").and_then(Value::as_array).filter(|at| at.len() == 2);
            let point = at
                .and_then(|at| Some([at[0].as_f64()? as f32, at[1].as_f64()? as f32]))
                .ok_or("border expects \"at\": [X, Z], a road end at the world's edge")?;
            Ok(Op::Border(point))
        }
        "street" => {
            known(op, &["points", "type"])?;
            let (lanes, attributes) = street_type(op.get("type"))?;
            let points: Vec<[f32; 2]> = op
                .get("points")
                .and_then(|points| serde_json::from_value(points.clone()).ok())
                .filter(|points: &Vec<[f32; 2]>| points.len() >= 2)
                .ok_or("street expects \"points\": [[X, Z], [X, Z], ...], two or more")?;
            Ok(Op::Street(points, lanes, attributes))
        }
        "roundabout" => {
            known(op, &["at", "diameter"])?;
            let at = (op.get("at").and_then(|at| serde_json::from_value(at.clone()).ok()))
                .ok_or("op roundabout expects the point clicked, \"at\": [X, Z]")?;
            Ok(Op::Roundabout { at, diameter_m: number(op, "diameter")?.map(|m| m as f32) })
        }
        "work_area" => {
            known(op, &["lot", "building", "polygon", "roads"])?;
            let polygon: Vec<[f32; 2]> = op
                .get("polygon")
                .and_then(|points| serde_json::from_value(points.clone()).ok())
                .filter(|points: &Vec<[f32; 2]>| points.len() >= 3)
                .ok_or("work_area expects \"polygon\": [[X, Z], ...], three corners or more")?;
            let roads = match op.get("roads") {
                None => false,
                Some(roads) => roads.as_bool().ok_or("work_area: `roads` is true or false")?,
            };
            Ok(Op::WorkArea { target: target(op)?, polygon, roads })
        }
        "bury" => {
            known(op, &["lot", "building", "graves"])?;
            let graves = (op.get("graves").and_then(Value::as_u64))
                .and_then(|graves| u32::try_from(graves).ok())
                .ok_or("op bury: `graves` is how many graves are taken")?;
            Ok(Op::Bury { target: target(op)?, graves })
        }
        "out_of_food" => {
            known(op, &["families"])?;
            let families = op.get("families").map(|n| n.as_u64().ok_or("op out_of_food: `families` is a count"));
            Ok(Op::OutOfFood { families: families.transpose()?.map_or(usize::MAX, |n| n as usize) })
        }
        "place" => {
            known(op, &["asset", "at"])?;
            let asset = op.get("asset").and_then(Value::as_str).ok_or("op place names its `asset`")?;
            let at = (op.get("at").and_then(|at| serde_json::from_value(at.clone()).ok()))
                .ok_or("op place expects its ground point, \"at\": [X, Z]")?;
            Ok(Op::Place { asset: asset.to_owned(), at })
        }
        "zone" => Ok(Op::Zone(parcels::parse_zone(op)?)),
        "place_parcel" => Ok(Op::PlaceParcel(parcels::parse_place(op)?)),
        "drag" | "hover" | "undo" | "redo" => Ok(Op::Gesture(parcels::parse_gesture(op)?)),
        "free_lots" | "fill_parking" | "grow_full" | "grow_scan" | "move_in" => {
            known(op, &[])?;
            parse(&Value::from(kind))
        }
        other => Err(format!(
            "unknown op '{other}' (run, walk, door_walkers, yard_walkers, truck, commuter, drive, street, \
             roundabout, zone, place_parcel, work_area, place, bury, out_of_food, drag, hover, undo, redo, free_lots, grow_full, grow_scan, \
             fill_parking, bulldoze:I)"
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

    // Operation `name` from building `from` to building `to` by `send`; skipped when either
    // lot was refused.
    fn between(
        &mut self,
        name: &str,
        from: Target,
        to: Target,
        send: impl FnOnce(&mut SimCore, usize, usize) -> Value,
    ) -> Outcome<Value> {
        Ok(match (self.building(from)?, self.building(to)?) {
            (Some(a), Some(b)) => send(self.core, a, b),
            (None, _) => Self::skipped(name, from),
            (_, None) => Self::skipped(name, to),
        })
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
                    // the parcel book's free land the bulldozed buildings left
                    self.core.adopt_book_and_seal_take();
                    self.core.build_snapshot();
                    self.report.push(json!({"op": "free_lots", "removed": before}));
                }
                Op::GrowFull => {
                    let (placed, passes) =
                        crate::nodes::sim::core::street_scene::grow_full(self.core);
                    self.core.build_snapshot();
                    self.report.push(json!({"op": "grow_full", "placed": placed, "passes": passes,
                        "buildings": self.core.allocator.buildings.len()}));
                }
                Op::GrowScan => {
                    let (placed, hours) =
                        crate::nodes::sim::core::street_scene::grow_scan(self.core);
                    self.core.build_snapshot();
                    self.report.push(json!({"op": "grow_scan", "placed": placed, "hours": hours,
                        "buildings": self.core.allocator.buildings.len()}));
                }
                Op::Bulldoze(idx) => {
                    if idx >= self.core.allocator.buildings.len() || !self.core.bulldoze_building(idx) {
                        return Err(format!("building {idx} would not bulldoze").into());
                    }
                    self.core.build_snapshot();
                    self.report.push(json!({"op": "bulldoze", "building": idx}));
                }
                Op::Border([x, z]) => {
                    // The game's border connection of the road end at the point (`ECON-36`'s
                    // two-district scene: stores import their goods across it).
                    let pos = godot::prelude::Vector3::new(x, 0.0, z);
                    let node = self.core.check_border_candidate_internal(pos);
                    if node >= 0 {
                        self.core.set_border_connection_internal(node as i32);
                    }
                    self.report.push(json!({"op": "border", "node": node}));
                }
                Op::Street(points, lanes, attributes) => {
                    let line: Vec<_> = (points.iter())
                        .map(|p| godot::prelude::Vector2::new(p[0], p[1]))
                        .collect();
                    let scene = crate::nodes::sim::core::street_scene::add_typed_road;
                    scene(self.core, &line, lanes, attributes)
                        .map_err(|why| format!("street {points:?}: {why}"))?;
                    self.report.push(json!({"op": "street", "points": points}));
                }
                Op::Roundabout { at: [x, z], diameter_m } => {
                    // The tool's click for a road type of one lane each way.
                    let ground = godot::prelude::Vector2::new(x, z);
                    let y = self.core.get_world_surface_height_internal(ground);
                    let point = godot::prelude::Vector3::new(x, y, z);
                    let view = self.core.roundabout_site_at(point, 1);
                    let diameter_m = diameter_m.unwrap_or(view.default_diameter_m);
                    let request = RoundaboutRequest { site: view.site, diameter_m };
                    if !self.core.place_roundabout_internal(request) {
                        let refusal = self.core.last_road_rejection.as_ref();
                        let why = refusal.map_or("refused", |refusal| refusal.reason.as_str());
                        return Err(format!("roundabout of {diameter_m} m at {x}, {z}: {why}").into());
                    }
                    self.report.push(json!({"op": "roundabout", "at": [x, z], "diameter": diameter_m}));
                }
                Op::MoveIn => {
                    let families = crate::nodes::sim::core::street_scene::move_in(self.core);
                    self.report.push(json!({"op": "move_in", "families": families,
                        "households": self.core.households.households.len()}));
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
                Op::Truck { from, to, load } => {
                    let row = self.between("truck", from, to, |core, a, b| {
                        drive::truck(core, a, b, load)
                    })?;
                    self.report.push(row);
                }
                Op::Commuter { from, to } => {
                    let row = self.between("commuter", from, to, drive::commuter)?;
                    self.report.push(row);
                }
                Op::Drive { seconds, trace } => self.report.extend(drive::drive(self.core, seconds, trace)),
                Op::Zone(zoning) => {
                    let row = parcels::zone(self.core, &zoning);
                    self.report.push(row);
                }
                Op::PlaceParcel(placing) => {
                    let row = parcels::place(self.core, &placing);
                    self.report.push(row);
                }
                Op::Gesture(gesture) => {
                    let row = parcels::gesture(self.core, &gesture);
                    self.report.push(row);
                }
                Op::OutOfFood { families } => {
                    self.report.push(services::out_of_food(self.core, families));
                }
                Op::Bury { target, graves } => {
                    let row = match self.building(target)? {
                        Some(idx) => services::bury(self.core, idx, graves)?,
                        None => Self::skipped("bury", target),
                    };
                    self.report.push(row);
                }
                Op::Place { asset, at } => self.report.push(services::place(self.core, &asset, at)),
                Op::WorkArea { target, polygon, roads } => {
                    let row = match self.building(target)? {
                        Some(idx) => work_area::draw(self.core, idx, &polygon, roads)?,
                        None => Self::skipped("work_area", target),
                    };
                    self.report.push(row);
                }
            }
        }
        Ok(())
    }
}
