// SPDX-License-Identifier: GPL-3.0-or-later

//! `{"op":"zone"}` and `{"op":"place_parcel"}` (`PARCEL-08` round G3, `PARCEL-09` round F2,
//! `docs/parcels.md` sections 19.24 and 20): the parcel system's land zoned by frontage lines
//! through the game's line step (`nodes/sim/paint.rs`: a stretch of one street side, or every
//! side of a block, one undo step each), and one building put on an exact plot of a zoned block,
//! the free parcel named by its key or by a point in it, through growth's placement
//! (`street_scene::place_on_free_parcel`); with `"joined": true` the plot growth gives the asset
//! there, a joined plot when the parcel alone does not hold it (round X2).

use super::{Outcome, known};
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::street_scene::{free_parcel_at, place_on_free_land};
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
/// `from` in the block holding it) or `{"op":"zone","value":V,"block":[x,z]}` (every street side
/// of the block holding the point).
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
    core.adopt_pending_cell_lots();
    let mut row = json!({"op": "zone", "value": zoning.value.code()});
    match written {
        Some(Ok(lines)) => {
            row["lines"] = lines.into();
            row["held"] = core.parcels.lines().len().into();
            row["zoned_blocks"] = core.parcels.painted_block_count().into();
        }
        Some(Err(e)) => {
            row["verdict"] = "refused".into();
            row["reason"] = format!("{e:?}").into();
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
