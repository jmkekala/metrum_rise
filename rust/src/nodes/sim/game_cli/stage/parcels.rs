// SPDX-License-Identifier: GPL-3.0-or-later

//! `{"op":"paint"}` and `{"op":"place_parcel"}` (`PARCEL-08` round G3, `docs/parcels.md` section
//! 19.24): the parcel system's paint written by the game's paint gesture (press, moves, release:
//! `nodes/sim/paint.rs`, the paint tool's own Rust), and one building put on an exact plot of a
//! painted block, the free parcel named by its key or by a point in it, through growth's
//! placement (`street_scene::place_on_free_parcel`); with `"joined": true` the plot growth gives
//! the asset there, a joined plot when the parcel alone does not hold it (round X2).

use super::{Outcome, known, number};
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::street_scene::{free_parcel_at, place_on_free_land};
use crate::nodes::sim::paint::PaintGesture;
use crate::simulation::buildings::allocator::LandKind;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::paint::{Paint, PaintTool};
use godot::prelude::Vector2;
use serde_json::{Value, json};

/// A paint gesture: the tool, the value, the press and the moves.
#[derive(Clone, Debug)]
pub(super) struct Gesture {
    tool: PaintTool,
    value: Paint,
    at: [f32; 2],
    to: Vec<[f32; 2]>,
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

/// A paint value by name: a land use (`residential_low` ... `industrial_high`, the land use's
/// name in snake case), `keep_empty`, `park` or `none` (erase).
pub(super) fn paint_value(name: &str) -> Option<Paint> {
    match name {
        "none" => Some(Paint::None),
        "keep_empty" => Some(Paint::KeepEmpty),
        "park" => Some(Paint::Park),
        _ => (LandUse::ALL.into_iter())
            .find(|use_| land_use_name(*use_) == name)
            .map(Paint::Land),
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

/// `{"op":"paint","value":V,"tool":"brush"|"fill"|"stroke","at":[x,z],"to":[[x,z],...],
/// "radius":R}`: the brush's radius in metres (default 20, the game's; held to 5 to 100 m).
pub(super) fn parse_paint(op: &Value) -> Outcome<Gesture> {
    known(op, &["value", "tool", "at", "to", "radius"])?;
    let name = op
        .get("value")
        .and_then(Value::as_str)
        .ok_or("op paint: `value` names the paint")?;
    let value = paint_value(name).ok_or_else(|| {
        format!("op paint: unknown value '{name}' (a land use such as residential_low, keep_empty, park, none)")
    })?;
    let radius = (number(op, "radius")?.unwrap_or(20.0) * 1000.0).round() as i64;
    let tool = match op.get("tool").and_then(Value::as_str).unwrap_or("brush") {
        "brush" => PaintTool::Brush { radius },
        "fill" => PaintTool::Fill,
        "stroke" => PaintTool::Stroke,
        other => {
            return Err(format!("op paint: unknown tool '{other}' (brush, fill, stroke)").into());
        }
    };
    let at = point(op, "at")?.ok_or("op paint: `at` is the press [x, z]")?;
    let to = match op.get("to") {
        None => Vec::new(),
        Some(list) => list
            .as_array()
            .ok_or("op paint: `to` lists points")?
            .iter()
            .map(|p| point(&json!({"op": "paint", "p": p}), "p").map(Option::unwrap))
            .collect::<Outcome<_>>()?,
    };
    Ok(Gesture {
        tool,
        value,
        at,
        to,
    })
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

/// Paints `gesture` through the game's paint gesture; the row: the texels written.
pub(super) fn paint(core: &mut SimCore, gesture: &Gesture) -> Value {
    let mm = |p: [f32; 2]| {
        [
            (f64::from(p[0]) * 1000.0).round() as i64,
            (f64::from(p[1]) * 1000.0).round() as i64,
        ]
    };
    let mut session = PaintGesture::default();
    session.begin(core, gesture.tool, gesture.value, mm(gesture.at));
    for &p in &gesture.to {
        session.move_to(core, mm(p));
    }
    let written = session.commit(core);
    core.adopt_pending_cell_lots();
    json!({"op": "paint", "texels": written, "painted_blocks": core.parcels.painted_block_count()})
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
