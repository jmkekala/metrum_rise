// SPDX-License-Identifier: GPL-3.0-or-later

//! `{"op":"zone"}` and `{"op":"place_parcel"}` (`PARCEL-08` round G3, `PARCEL-09` round F2,
//! `docs/parcels.md` sections 19.24 and 20): the parcel system's land zoned by frontage lines
//! through the game's line step (`nodes/sim/paint.rs`: a stretch of one street side, or every
//! side of a block, one undo step each), and one building put on an exact plot of a zoned block,
//! the free parcel named by its key or by a point in it, through growth's placement
//! (`street_scene::place_on_free_parcel`); with `"joined": true` the plot growth gives the asset
//! there, a joined plot when the parcel alone does not hold it (round X2). `{"op":"drag"}`,
//! `{"op":"hover"}`, `{"op":"undo"}` and `{"op":"redo"}` drive the zoning tool as a player does
//! (round F4): its session's press, moves and release, its hover, the shared undo and redo, each
//! row with the words the player reads and the book's numbers.

use super::{Outcome, known};
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::street_scene::{free_parcel_at, place_on_free_land};
use crate::nodes::sim::paint::{
    DragControl, Hover, StepRefused, ZoningDrag, stray_free_parcels, words,
};
use crate::nodes::sim::render::paint_mask::{ChunkParcels, parcels_in_chunk};
use crate::simulation::buildings::allocator::LandKind;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;
use godot::prelude::Vector2;
use serde_json::{Value, json};

/// A `zone` operation: the value, and a stretch of one street side or a block.
#[derive(Clone, Debug)]
pub(super) struct Zoning {
    value: LineValue,
    place: ZonePlace,
}

/// Where a `zone` operation writes its lines.
#[derive(Clone, Debug)]
enum ZonePlace {
    // the street side of the block holding `from` nearest to it, from `from`'s place on it to
    // `to`'s
    Stretch { from: [f32; 2], to: [f32; 2] },
    // every street side of the block holding the point, but its runs kept empty
    Block([f32; 2]),
}

/// Where a building goes: a free parcel's key, or the free parcel holding a point.
#[derive(Clone, Debug)]
pub(super) enum Plot {
    Key(u64),
    At([f32; 2]),
}

/// A `place_parcel` operation: the asset, its free parcel, and whether it may take the joined
/// plot growth gives it there.
#[derive(Clone, Debug)]
pub(super) struct Placing {
    pub(super) asset: String,
    pub(super) plot: Plot,
    pub(super) joined: bool,
}

/// A line value by name: a land use (`residential_low` ... `industrial_high`, the land use's
/// name in snake case), `keep_empty` or `erase`.
pub(super) fn line_value(name: &str) -> Option<LineValue> {
    match name {
        "erase" => Some(LineValue::Erase),
        "keep_empty" => Some(LineValue::KeepEmpty),
        _ => (LandUse::ALL.into_iter())
            .find(|use_| land_use_name(*use_) == name)
            .map(LineValue::Land),
    }
}

/// A land use's name in snake case (`ResidentialLow` is `residential_low`).
pub(in crate::nodes::sim::game_cli) fn land_use_name(use_: LandUse) -> String {
    let mut out = String::new();
    for (i, c) in format!("{use_:?}").chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

// A point `[x, z]` field of an operation, metres.
fn point(op: &Value, key: &str) -> Outcome<Option<[f32; 2]>> {
    let Some(v) = op.get(key) else {
        return Ok(None);
    };
    match v
        .as_array()
        .map(|a| a.iter().map(Value::as_f64).collect::<Option<Vec<f64>>>())
    {
        Some(Some(p)) if p.len() == 2 => Ok(Some([p[0] as f32, p[1] as f32])),
        _ => Err(format!("op {}: {key} is a point [x, z]", op["op"]).into()),
    }
}

/// `{"op":"zone","value":V,"from":[x,z],"to":[x,z]}` (a stretch of the street side nearest
/// `from` in the block holding it) or `{"op":"zone","value":V,"block":[x,z]}` (the Block click
/// there: the unzoned run of curb nearest the point, the whole block when nothing is zoned;
/// round F7).
pub(super) fn parse_zone(op: &Value) -> Outcome<Zoning> {
    known(op, &["value", "from", "to", "block"])?;
    let name = op
        .get("value")
        .and_then(Value::as_str)
        .ok_or("op zone: `value` names the land use")?;
    let value = line_value(name).ok_or_else(|| {
        format!("op zone: unknown value '{name}' (a land use such as residential_low, keep_empty, erase)")
    })?;
    let place = match (point(op, "from")?, point(op, "to")?, point(op, "block")?) {
        (Some(from), Some(to), None) => ZonePlace::Stretch { from, to },
        (None, None, Some(at)) => ZonePlace::Block(at),
        _ => {
            return Err(
                "op zone: give `from` and `to` (a stretch of one street side) or `block` (a point in a block)"
                    .into(),
            );
        }
    };
    Ok(Zoning { value, place })
}

/// `{"op":"place_parcel","asset":ID,"parcel":KEY}` or `...,"at":[x,z]}`, and `"joined":true`
/// for growth's plot there (a joined plot when the parcel alone does not hold the asset).
pub(super) fn parse_place(op: &Value) -> Outcome<Placing> {
    known(op, &["asset", "parcel", "at", "joined"])?;
    let joined = match op.get("joined") {
        None => false,
        Some(v) => v.as_bool().ok_or("op place_parcel: joined is true or false")?,
    };
    let asset = op
        .get("asset")
        .and_then(Value::as_str)
        .ok_or("op place_parcel: `asset` names the asset")?;
    let plot =
        match (op.get("parcel").and_then(Value::as_u64), point(op, "at")?) {
            (Some(key), None) => Plot::Key(key),
            (None, Some(at)) => Plot::At(at),
            _ => return Err(
                "op place_parcel: name one `parcel` (a free parcel's key) or `at` (a point in it)"
                    .into(),
            ),
        };
    Ok(Placing { asset: asset.to_owned(), plot, joined })
}

/// Zones `zoning` through the game's line step; the row: the `lines` the step kept (0 for a step
/// that changed nothing), the book's line count and its zoned blocks, or `refused` with the
/// reason.
pub(super) fn zone(core: &mut SimCore, zoning: &Zoning) -> Value {
    let mm = |p: [f32; 2]| {
        [
            (f64::from(p[0]) * 1000.0).round() as i64,
            (f64::from(p[1]) * 1000.0).round() as i64,
        ]
    };
    let written = match zoning.place {
        ZonePlace::Stretch { from, to } => core.zone_stretch(mm(from), mm(to), zoning.value),
        ZonePlace::Block(at) => core.zone_block_at(mm(at), zoning.value),
    };
    core.adopt_book_and_seal_take();
    let mut row = json!({"op": "zone", "value": zoning.value.code()});
    match written {
        Some(Ok(lines)) => {
            row["lines"] = lines.into();
            row["held"] = core.parcels.lines().len().into();
            row["zoned_blocks"] = core.parcels.painted_block_count().into();
        }
        Some(Err(StepRefused::Line(e))) => {
            row["verdict"] = "refused".into();
            row["reason"] = format!("{e:?}").into();
        }
        // `PARCEL-74` fix (ii): the step was taken back
        Some(Err(StepRefused::Defect(at, cause))) => {
            row["verdict"] = "refused".into();
            row["reason"] =
                format!("the step makes a defect of open land ({cause:?} at {at:?})").into();
        }
        None => {
            row["verdict"] = "refused".into();
            row["reason"] = "no block holds the point, or the stretch has no length".into();
        }
    }
    row
}

/// Places `placing.asset` on its plot; the row: `built` with the building, its built parcel, the
/// free parcel's key and how many free parcels the plot took, or `refused` with the reason.
pub(super) fn place(core: &mut SimCore, placing: &Placing) -> Value {
    let asset = placing.asset.as_str();
    let key = match placing.plot {
        Plot::Key(key) => Some(key),
        Plot::At([x, z]) => free_parcel_at(core, Vector2::new(x, z)),
    };
    let mut row = json!({"op": "place_parcel", "asset": asset, "parcel": key});
    let Some(key) = key else {
        row["verdict"] = "refused".into();
        row["reason"] = "no free parcel holds the point".into();
        return row;
    };
    match place_on_free_land(core, asset, key, placing.joined) {
        Ok((idx, taken)) => {
            let b = &core.allocator.buildings[idx];
            row["verdict"] = "built".into();
            row["building"] = idx.into();
            if let LandKind::Built(id) = b.parcel_id.kind() {
                row["built"] = id.into();
            }
            row["parcels"] = taken.into();
            row["centre"] = json!([b.center_x, b.center_y]);
            row["facing"] = json!([b.facing_dir.x, b.facing_dir.y]);
        }
        Err(reason) => {
            row["verdict"] = "refused".into();
            row["reason"] = reason.into();
        }
    }
    row
}

/// A `drag`, `hover`, `undo` or `redo` operation of the zoning tool as a player drives it
/// (`PARCEL-09` round F4, `docs/parcels.md` 20.17): the tool's own session and hover, not a line
/// written by coordinates.
#[derive(Clone, Debug)]
pub(super) enum Gesture {
    // the press at the first point, a move to each other, the release at the last
    Drag {
        control: DragControl,
        value: LineValue,
        points: Vec<[f32; 2]>,
    },
    // what a press of `control` at the point would take, and the parcel under it
    Hover {
        control: DragControl,
        value: LineValue,
        at: [f32; 2],
    },
    // the shared undo, or the redo, of one step
    Undo(bool),
}

fn control(op: &Value) -> Outcome<DragControl> {
    match op.get("control").and_then(Value::as_str).unwrap_or("street") {
        "street" => Ok(DragControl::Street),
        "block" => Ok(DragControl::Block),
        other => Err(format!("op {}: unknown control '{other}' (street, block)", op["op"]).into()),
    }
}

/// `{"op":"drag","value":V,"control":"street"|"block","points":[[x,z],...]}`,
/// `{"op":"hover","control":C,"at":[x,z]}` (with `"value":V`, residential_low when left out:
/// the Block control's lines hang on it), `{"op":"undo"}` and `{"op":"redo"}`.
pub(super) fn parse_gesture(op: &Value) -> Outcome<Gesture> {
    match op["op"].as_str() {
        Some("drag") => {
            known(op, &["value", "control", "points"])?;
            let name = op
                .get("value")
                .and_then(Value::as_str)
                .ok_or("op drag: `value` names the land use")?;
            let value = line_value(name).ok_or_else(|| format!("op drag: unknown value '{name}'"))?;
            let points = (op.get("points").and_then(Value::as_array))
                .map(|a| {
                    a.iter()
                        .map(|p| {
                            let p = p.as_array()?;
                            Some([p.first()?.as_f64()? as f32, p.get(1)?.as_f64()? as f32])
                        })
                        .collect::<Option<Vec<[f32; 2]>>>()
                })
                .and_then(|p| p.filter(|p| !p.is_empty()))
                .ok_or("op drag: `points` lists the press and the moves, [[x, z], ...]")?;
            Ok(Gesture::Drag { control: control(op)?, value, points })
        }
        Some("hover") => {
            known(op, &["control", "value", "at"])?;
            let at = point(op, "at")?.ok_or("op hover: `at` is a point [x, z]")?;
            let value = match op.get("value").and_then(Value::as_str) {
                None => LineValue::Land(LandUse::ResidentialLow),
                Some(name) => {
                    line_value(name).ok_or_else(|| format!("op hover: unknown value '{name}'"))?
                }
            };
            Ok(Gesture::Hover { control: control(op)?, value, at })
        }
        Some(kind) => {
            known(op, &[])?;
            Ok(Gesture::Undo(kind == "undo"))
        }
        None => Err("an object op names its `op`".into()),
    }
}

fn mm(p: [f32; 2]) -> [i64; 2] {
    [
        (f64::from(p[0]) * 1000.0).round() as i64,
        (f64::from(p[1]) * 1000.0).round() as i64,
    ]
}

/// Runs `gesture` through the zoning tool's session (a drag) or hover, or the shared undo and
/// redo; the row: what the player would read (`status`, `line`, `reason`), the drag's numbers
/// (`length_m`, `snaps`, `written`, `click`, `parcels`) or the hover's (`found`, `run_m`,
/// `run_sides`, `block_lines`, `parcel`, `built`), then the book's (`book_summary`).
pub(super) fn gesture(core: &mut SimCore, gesture: &Gesture) -> Value {
    let mut row = match gesture {
        Gesture::Drag { control, value, points } => {
            let mut row = json!({"op": "drag", "value": value.code()});
            let at = mm(points[0]);
            let Some(press) = ZoningDrag::press(core, *control, *value, at) else {
                row["active"] = false.into();
                row["reason"] = match control {
                    DragControl::Street => words::NO_STREET,
                    DragControl::Block => words::NOT_IN_BLOCK,
                }
                .into();
                return row;
            };
            let mut drag = ZoningDrag::default();
            drag.begin(press);
            for &p in &points[1..] {
                drag.move_to(mm(p));
            }
            row["active"] = true.into();
            row["status"] = drag.status().into();
            row["length_m"] = (drag.length() as f64 / 1000.0).into();
            row["snaps"] = drag.marks().len().into();
            let committed = drag.commit(core, mm(points[points.len() - 1]));
            let (line, parcels) = drag.said();
            row["written"] = committed.written.into();
            row["click"] = committed.click.into();
            row["line"] = line.into();
            row["parcels"] = parcels.into();
            row
        }
        Gesture::Hover { control, value, at } => {
            core.adopt_book_and_seal_take();
            let hover = Hover::at(&core.parcels, *control, *value, mm(*at));
            let mut row = json!({"op": "hover", "found": hover.found()});
            if let Some(run) = &hover.run {
                row["run_m"] = (run.length as f64 / 1000.0).into();
                row["run_sides"] = run.pieces.len().into();
            }
            if let Some(lines) = &hover.block {
                row["block_lines"] = lines.len().into();
            }
            if let Some(parcel) = &hover.parcel {
                row["parcel"] = parcel.land_use.map_or("not zoned".to_owned(), land_use_name).into();
                row["built"] = parcel.built.into();
            }
            row["status"] = hover.status(core, *control).into();
            return row;
        }
        Gesture::Undo(undo) => {
            let done = if *undo {
                core.undo_action_internal()
            } else {
                core.redo_with_outcome() == crate::nodes::sim::undo::UndoOutcome::Done
            };
            json!({"op": if *undo { "undo" } else { "redo" }, "done": done})
        }
    };
    core.adopt_book_and_seal_take();
    core.finalize_network_render_products();
    core.adopt_book_and_seal_take();
    row["book"] = book_summary(core);
    row
}

/// The book as the drawing shows it: `lines` held, `zoned_blocks`, `free` parcels by land use,
/// `built` parcels, `curb_lines` (the zoned frontage's lines every drawing chunk lays, keep empty
/// included) and the chunks that draw them, and `stray` (free parcels fronting no line of their
/// own land use: 0 when only the marked stretches are parcelled).
fn book_summary(core: &SimCore) -> Value {
    let book = &core.parcels;
    let mut free = serde_json::Map::new();
    for (_, entry) in book.painted_blocks() {
        for land_use in entry.cut.land_use.iter().take(entry.cut.free as usize) {
            let name = land_use.map_or("not_zoned".to_owned(), land_use_name);
            let n = free.get(&name).and_then(Value::as_u64).unwrap_or(0);
            free.insert(name, (n + 1).into());
        }
    }
    // every block's chunk: the store's closed blocks and the zoned blocks of open land (round
    // U2b), and the chunks round each keep-empty line, which draw open land's keep-empty curb
    // (round U4: a piece is drawn by the chunk of its start, within `T` of its line)
    let blocks = book.store().road_blocks().blocks;
    let open = book.open_blocks().iter().map(|(_, e)| &e.block);
    let chunk = |mm: i64| mm.div_euclid(512_000) as i32;
    let mut chunks: Vec<[i32; 2]> = (blocks.iter().chain(open))
        .map(|b| {
            let p = b.input.outline[0];
            [chunk(p[0] + b.origin[0]), chunk(p[1] + b.origin[1])]
        })
        .collect();
    let t = crate::simulation::parcels::frontage::LINE_TOLERANCE_MM;
    for line in book.lines().iter() {
        if line.value != LineValue::KeepEmpty {
            continue;
        }
        let (xs, zs) = (line.points.iter().map(|p| p[0]), line.points.iter().map(|p| p[1]));
        let (x0, x1) = (xs.clone().min().unwrap_or(0) - t, xs.max().unwrap_or(0) + t);
        let (z0, z1) = (zs.clone().min().unwrap_or(0) - t, zs.max().unwrap_or(0) + t);
        for i in chunk(x0)..=chunk(x1) {
            for j in chunk(z0)..=chunk(z1) {
                chunks.push([i, j]);
            }
        }
    }
    chunks.sort_unstable();
    chunks.dedup();
    let mut parcels = ChunkParcels::default();
    let (mut curbs, mut drawing) = (0, 0);
    for chunk in chunks {
        parcels_in_chunk(book, chunk, &mut parcels);
        curbs += parcels.curb_starts.len();
        drawing += usize::from(!parcels.curb_starts.is_empty());
    }
    json!({
        "lines": book.lines().len(),
        "zoned_blocks": book.painted_block_count(),
        "free": free,
        "built": book.built().len(),
        "curb_lines": curbs,
        "curb_chunks": drawing,
        "stray": stray_free_parcels(book),
    })
}
