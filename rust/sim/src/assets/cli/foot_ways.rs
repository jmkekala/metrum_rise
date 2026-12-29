// SPDX-License-Identifier: GPL-3.0-or-later

//! The `check` report's and the `plan` image's foot ways (`PARK-40` round W1): each main
//! entrance's paved way to the street, each parking place's ways, and the straight line a walker
//! keeps where an entrance has no way. The walk plan is the editor's (`walk_plan::document_payload`,
//! through `export_issues`); this module only lists and draws it. O(the ways' points).

use super::document::Asset;
use super::raster::{Canvas, Rgb};
use serde_json::Value;
use std::fmt::Write as _;

const FOOT_WAY: Rgb = [0, 150, 120];
const STOP_WAY: Rgb = [90, 190, 170];
const NO_WAY: Rgb = [230, 20, 20];

fn points(value: &Value) -> Vec<[f64; 2]> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| [p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0)])
        .collect()
}

fn point(value: &Value) -> [f64; 2] {
    [
        value[0].as_f64().unwrap_or(0.0),
        value[1].as_f64().unwrap_or(0.0),
    ]
}

fn route(value: &Value) -> String {
    let shown: Vec<String> = points(value)
        .iter()
        .map(|p| format!("({:.2}, {:.2})", p[0], p[1]))
        .collect();
    shown.join(" -> ")
}

/// Milliseconds the walk plan of `asset` takes to derive, inputs and JSON included (`check`'s
/// `foot_ways_ms`). Derived again for the measurement; nothing else reads it.
pub(super) fn derivation_ms(asset: &Asset) -> f64 {
    let lot_params = asset.lot_params();
    let started = std::time::Instant::now();
    let payload =
        crate::simulation::buildings::walk_plan::document_payload(&lot_params, &asset.part_bounds);
    let elapsed = started.elapsed().as_secs_f64() * 1000.0;
    std::hint::black_box(payload);
    elapsed
}

/// The report's "foot ways" lines: each entry point's way, its length and street end (or why it
/// has none), then each parking place's ways. Its warnings are among the report's warnings.
pub(super) fn text(report: &Value, out: &mut String) {
    let ways = &report["foot_ways"];
    for entry in ways["entry_points"].as_array().into_iter().flatten() {
        let name = entry["label"].as_str().unwrap_or_default();
        let street = entry["street"].as_str().unwrap_or_default();
        let straight = entry["straight_m"].as_f64().unwrap_or(0.0);
        let way = &entry["way"];
        if way.is_null() {
            let _ = writeln!(
                out,
                "  foot way '{name}': none ({}); walkers keep the straight line, {straight:.2} m to the {street} street",
                entry["issue"]
                    .as_str()
                    .unwrap_or_default()
                    .replace('_', " ")
            );
            continue;
        }
        let points = points(&way["points"]);
        let end = points.last().copied().unwrap_or_default();
        let _ = writeln!(
            out,
            "  foot way '{name}': {:.2} m to the {street} street at ({:.2}, {:.2}){} (straight line {straight:.2} m): {}",
            way["length_m"].as_f64().unwrap_or(0.0),
            end[0],
            end[1],
            if way["straight"] == true {
                ", the straight line"
            } else {
                ""
            },
            route(&way["points"])
        );
    }
    for stop in ways["stops"].as_array().into_iter().flatten() {
        let mut parts = Vec::new();
        if let Some(street) = stop["street"].as_object() {
            parts.push(format!(
                "{:.2} m to the {} street",
                street["length_m"].as_f64().unwrap_or(0.0),
                street["street"].as_str().unwrap_or_default()
            ));
        }
        for owner in stop["owners"].as_array().into_iter().flatten() {
            parts.push(format!(
                "{:.2} m to the door",
                owner["length_m"].as_f64().unwrap_or(0.0)
            ));
        }
        let ways = if parts.is_empty() {
            "no paved way (not on the paving)".to_owned()
        } else {
            parts.join(", ")
        };
        let _ = writeln!(
            out,
            "  foot ways from '{}': {ways}",
            stop["label"].as_str().unwrap_or_default()
        );
    }
}

/// Draws the foot ways of `report` onto the plan through `px` (asset-local metres to pixels):
/// each entry point's way bold, the parking places' ways thin (dashed to the door), and the
/// straight line in red where an entry point has none.
pub(super) fn draw(c: &mut Canvas, report: &Value, px: &dyn Fn([f64; 2]) -> [f64; 2]) {
    let poly = |value: &Value| points(value).into_iter().map(px).collect::<Vec<_>>();
    let ways = &report["foot_ways"];
    for stop in ways["stops"].as_array().into_iter().flatten() {
        c.polyline(&poly(&stop["street"]["points"]), STOP_WAY, 1.5, 0.0);
        for owner in stop["owners"].as_array().into_iter().flatten() {
            c.polyline(&poly(&owner["points"]), STOP_WAY, 1.5, 4.0);
        }
    }
    for entry in ways["entry_points"].as_array().into_iter().flatten() {
        if entry["way"].is_null() {
            c.line(
                px(point(&entry["door"])),
                px(point(&entry["station"])),
                NO_WAY,
                3.0,
                0.0,
            );
        } else {
            c.polyline(&poly(&entry["way"]["points"]), FOOT_WAY, 3.0, 0.0);
        }
    }
}
