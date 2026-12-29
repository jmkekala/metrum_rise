// SPDX-License-Identifier: GPL-3.0-or-later

//! `place --asset DIR|ID`: one asset swept over street grades. Each cell is a fresh hillside
//! street (the `TERRAIN-82` fixture's: 160 m along x on a plane climbing `climb` along it and
//! `across` across it) with the asset placed on one side at its middle on the real placement
//! path (a zoned asset on the free parcel its station's stroke gives, `PARCEL-12` round p12-F3):
//! its verdict, refusal, pad height and each setback ramp's fall and steepest grade. The
//! summary gives the steepest street it builds on on every side and cross slope swept, with no
//! refusal on any gentler street, and the first refusal. Cells are independent and run in
//! parallel; the answer is the same at any worker count.

use super::output::answer;
use super::packs::{Entry, asset_folder_entry, find_asset, load_packs};
use super::{Args, Outcome};
use crate::nodes::sim::core::street_scene::{add_street, blank_world, place_kind_at, plane};
use godot::prelude::Vector2;
use rayon::prelude::*;
use serde_json::{Value, json};
use std::path::Path;

/// One cell's street: rise over run along it and across it, and the side placed on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Cell {
    pub(super) climb: f32,
    pub(super) across: f32,
    pub(super) side: f32,
}

/// `A:B:STEP` (A, A + STEP, ... up to B, each `A + k STEP`) or a comma list.
pub(super) fn grades(text: &str) -> Outcome<Vec<f32>> {
    let number = |s: &str| {
        s.parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("expected a grade, not '{s}'"))
    };
    let parts: Vec<&str> = text.split(':').collect();
    if let [a, b, step] = parts.as_slice() {
        let (a, b, step) = (number(a)?, number(b)?, number(step)?);
        if step <= 0.0 || b < a {
            return Err(format!("'{text}': A:B:STEP needs B >= A and STEP > 0").into());
        }
        let count = ((b - a) / step + 1.0e-3).floor() as usize;
        return Ok((0..=count).map(|k| a + k as f32 * step).collect());
    }
    Ok(text.split(',').map(number).collect::<Result<_, _>>()?)
}

/// Places `asset` in each of `cells` (registered from `entries`) with `along` metres along.
pub(super) fn sweep(entries: &[Entry], asset: &str, cells: &[Cell], along: f32) -> Vec<Value> {
    crate::thread_pools::install(|| {
        cells
            .par_iter()
            .map(|cell| place_cell(entries, asset, *cell, along))
            .collect()
    })
}

// One cell: a fresh street, `entries` registered, `asset` placed.
fn place_cell(entries: &[Entry], asset: &str, cell: Cell, along: f32) -> Value {
    let mut core = blank_world(|c| plane(c, Vector2::new(cell.climb, cell.across)));
    let mut row = json!({"climb": cell.climb, "across": cell.across, "side": cell.side});
    // The fixture's straight street, 80 m either way of the origin along x.
    let dir = Vector2::from_angle(0.0);
    if let Err(e) = add_street(&mut core, &[-dir * 80.0, dir * 80.0]) {
        row["verdict"] = "no street".into();
        row["reason"] = e.into();
        return row;
    }
    for (pack, manifest, dir) in entries {
        core.allocator.registry.register(pack, manifest.clone(), dir.clone());
    }
    match place_kind_at(&mut core, asset, 0, along, cell.side, None) {
        Ok(idx) => {
            row["verdict"] = "built".into();
            row["pad"] = core.allocator.buildings[idx].support_height_m.into();
            row["ramps"] = super::scene::setback_ramps(&core, idx);
        }
        Err(reason) => {
            row["verdict"] = "refused".into();
            row["reason"] = reason.into();
        }
    }
    row
}

/// The steepest climb built in every cell at it and at every gentler climb swept, and the
/// first refusal by climb.
pub(super) fn summarise(asset: &str, rows: &[Value]) -> Value {
    let mut climbs: Vec<f32> = rows.iter().filter_map(|r| r["climb"].as_f64()).map(|c| c as f32).collect();
    climbs.sort_by(f32::total_cmp);
    climbs.dedup();
    let built_at = |climb: f32| {
        rows.iter()
            .filter(|r| r["climb"].as_f64().map(|c| c as f32) == Some(climb))
            .all(|r| r["verdict"] == "built")
    };
    let steepest = climbs.iter().take_while(|&&c| built_at(c)).last().copied();
    let first_refusal = climbs.iter().find_map(|&c| {
        rows.iter()
            .find(|r| r["climb"].as_f64().map(|v| v as f32) == Some(c) && r["verdict"] != "built")
            .map(|r| json!({"climb": c, "across": r["across"], "side": r["side"], "reason": r["reason"]}))
    });
    json!({"asset": asset, "cells": rows.len(), "built": rows.iter().filter(|r| r["verdict"] == "built").count(),
        "steepest_built": steepest, "first_refusal": first_refusal})
}

/// `place --asset DIR|ID [--packs LIST] [--climb ..] [--across LIST] [--sides ..] [--along M]`.
pub(super) fn command(args: &Args) -> Outcome<(String, i32)> {
    args.known(&["--asset", "--packs", "--climb", "--across", "--sides", "--along", "--rows", "--where"])?;
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let wanted = args.value("--asset").ok_or("place needs --asset DIR|ID")?;
    let mut packs = args.list("--packs");
    let folder = Path::new(wanted).join("asset.toml").is_file();
    if packs.is_empty() && !folder {
        packs = vec!["test".into(), "test:setback".into()];
    }
    let (mut entries, _) = load_packs(&packs, &cwd)?;
    let asset = if folder {
        let (entry, warnings) = asset_folder_entry(Path::new(wanted))?;
        if !warnings.is_empty() {
            return Err(format!("the asset's models: {}", warnings.join("; ")).into());
        }
        let id = entry.1.qualified_id(&entry.0);
        // The folder's own version replaces a pack's.
        entries.retain(|(p, m, _)| m.qualified_id(p) != id);
        entries.push(entry);
        id
    } else {
        find_asset(&entries, wanted)?
    };
    let climbs = grades(args.value("--climb").unwrap_or("0:0.26:0.01"))?;
    let acrosses = grades(args.value("--across").unwrap_or("0,0.1"))?;
    let sides: Vec<f32> = match args.value("--sides").unwrap_or("both") {
        "both" => vec![1.0, -1.0],
        "1" | "+1" => vec![1.0],
        "-1" => vec![-1.0],
        other => return Err(format!("--sides is both, 1 or -1, not '{other}'").into()),
    };
    let along = match args.value("--along") {
        Some(v) => v.parse().map_err(|_| format!("--along expects metres, not '{v}'"))?,
        None => 0.0,
    };
    let mut cells = Vec::new();
    for &across in &acrosses {
        for &climb in &climbs {
            cells.extend(sides.iter().map(|&side| Cell { climb, across, side }));
        }
    }
    let rows = sweep(&entries, &asset, &cells, along);
    let summary = summarise(&asset, &rows);
    let filters = super::output::filters(args)?;
    let shown: Vec<Value> = rows.into_iter().filter(|r| super::output::passes(r, &filters)).collect();
    Ok((answer(args, &shown, &summary, &["climb", "across", "side", "verdict"])?, 0))
}
