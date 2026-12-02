// SPDX-License-Identifier: GPL-3.0-or-later

//! `check`'s front report (`BUILD-07`): what meets the lot's front line, the street edge. The
//! site surfaces that reach it and how wide, marked setback drives and walks apart; the parking
//! places and loading bays within the setback minimum of it, with the lot check's kind for each
//! accepted spot (`street`: opening straight onto the street); the Driveways; and the pad's
//! distance from it. `clear` when only marked setback paving reaches the street and every bay
//! lies at least the setback minimum inside. The tool's reading only: no rule of the editor's or
//! the game's. O(surface vertices + anchors).

use super::check::{bounded_manifest, pad};
use super::document::Asset;
use serde_json::{Value, json};

// How near paving must come to the front line to reach the street: the site's paving run-on
// rule (`LOT_LINE_EPS_M`, `allocator/site/derive.rs`), as for the setback mark.
const REACH_EPS_M: f64 = 0.25;
// A bay nearer the front line than this is at the street: the setback minimum (`BUILD-05`).
const BAY_GAP_M: f64 = crate::assets::asset::validation::SETBACK_MIN_RUN_M as f64;

// The lot's frame: `t` along the frontage (towards the street), `s` along the front line.
struct Frame {
    f: [f64; 2],
}

impl Frame {
    fn t(&self, p: [f64; 2]) -> f64 {
        p[0] * self.f[0] + p[1] * self.f[1]
    }

    fn s(&self, p: [f64; 2]) -> f64 {
        p[1] * self.f[0] - p[0] * self.f[1]
    }

    // The asset-local point at `s` on the line `t`.
    fn point(&self, s: f64, t: f64) -> [f64; 2] {
        [self.f[0] * t - self.f[1] * s, self.f[1] * t + self.f[0] * s]
    }
}

fn xz(v: &Value, at: [usize; 2]) -> [f64; 2] {
    at.map(|i| v[i].as_f64().unwrap_or(0.0))
}

// The extent across of `polygon`'s part within `REACH_EPS_M` of the front line `front`: the
// polygon clipped to the half plane `t >= front - eps` (one Sutherland-Hodgman pass). `None`
// where no part of it reaches.
fn reach_across(frame: &Frame, polygon: &[[f64; 2]], front: f64) -> Option<[f64; 2]> {
    let limit = front - REACH_EPS_M;
    let mut extent = [f64::INFINITY, f64::NEG_INFINITY];
    let mut keep = |p: [f64; 2]| {
        let s = frame.s(p);
        extent = [extent[0].min(s), extent[1].max(s)];
    };
    for (i, &a) in polygon.iter().enumerate() {
        let b = polygon[(i + 1) % polygon.len()];
        let (ta, tb) = (frame.t(a), frame.t(b));
        if ta >= limit {
            keep(a);
        }
        if (ta >= limit) != (tb >= limit) {
            let k = (limit - ta) / (tb - ta);
            keep([a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k]);
        }
    }
    (extent[0] <= extent[1]).then_some(extent)
}

// The total length of the union of `spans`.
fn union_length(mut spans: Vec<[f64; 2]>) -> f64 {
    spans.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut total = 0.0;
    let mut open: Option<[f64; 2]> = None;
    for span in spans {
        match open {
            Some(o) if span[0] <= o[1] => open = Some([o[0], o[1].max(span[1])]),
            _ => {
                total += open.map_or(0.0, |o| o[1] - o[0]);
                open = Some(span);
            }
        }
    }
    total + open.map_or(0.0, |o| o[1] - o[0])
}

/// The front report of `asset`; `spots` are the check's accepted spots (`anchor`, `kind`).
pub(super) fn report(asset: &Asset, spots: &[Value]) -> Value {
    let params = asset.lot_params();
    let fw = &params["frontage_forward"];
    let (fx, fz) = (fw[0].as_f64().unwrap_or(0.0), fw[2].as_f64().unwrap_or(1.0));
    let n = fx.hypot(fz).max(1e-9);
    let frame = Frame { f: [fx / n, fz / n] };
    let [hx, hz] = asset.lot_half();
    let corners = [[-hx, -hz], [hx, -hz], [hx, hz], [-hx, hz]];
    let front = corners.iter().map(|&p| frame.t(p)).fold(f64::NEG_INFINITY, f64::max);
    let lot_across = corners.iter().map(|&p| frame.s(p)).fold([f64::INFINITY, f64::NEG_INFINITY], |e, s| [e[0].min(s), e[1].max(s)]);
    // A span on the front line, its ends in asset coordinates, the lesser `[x, z]` first.
    let span_json = |e: [f64; 2]| {
        let mut ends = [frame.point(e[0], front), frame.point(e[1], front)];
        ends.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
        json!({"from": ends[0], "to": ends[1], "width_m": e[1] - e[0]})
    };

    let mut paved = Vec::new();
    let mut surfaces = Vec::new();
    for (index, surface) in params["site_surfaces"].as_array().into_iter().flatten().enumerate() {
        let polygon: Vec<[f64; 2]> = surface["vertices"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| xz(p, [0, 1]))
            .collect();
        let Some(extent) = reach_across(&frame, &polygon, front) else { continue };
        let setback = surface["setback"] == true;
        if !setback {
            paved.push(extent);
        }
        let mut row = span_json(extent);
        row["surface"] = json!(index);
        row["name"] = surface["name"].clone();
        row["material"] = surface["material"].clone();
        row["setback"] = json!(setback);
        surfaces.push(row);
    }

    let labels = crate::assets::authoring::export_issues::access_point_labels(
        params["anchors"].as_array().map(Vec::as_slice).unwrap_or_default(),
    );
    let mut bays = Vec::new();
    let mut gates = Vec::new();
    for (index, anchor) in params["anchors"].as_array().into_iter().flatten().enumerate() {
        let kind = anchor["anchor_type"].as_str().unwrap_or_default();
        let p = xz(&anchor["position"], [0, 2]);
        let mut f = xz(&anchor["forward"], [0, 2]);
        let m = f[0].hypot(f[1]).max(1e-9);
        f = [f[0] / m, f[1] / m];
        let half = anchor["width_m"].as_f64().unwrap_or(3.0) * 0.5;
        let name = labels.get(index).cloned().unwrap_or_default();
        match kind {
            "parking" | "loading_bay" => {
                // The painted rectangle: from the entry edge at `position` along `forward`.
                let length = anchor["length_m"].as_f64().unwrap_or(5.0);
                let across = [-f[1], f[0]];
                let rect: Vec<[f64; 2]> = [(-half, 0.0), (half, 0.0), (half, length), (-half, length)]
                    .iter()
                    .map(|&(a, d)| [p[0] + across[0] * a + f[0] * d, p[1] + across[1] * a + f[1] * d])
                    .collect();
                let gap = front - rect.iter().map(|&q| frame.t(q)).fold(f64::NEG_INFINITY, f64::max);
                if gap >= BAY_GAP_M - 1e-6 {
                    continue;
                }
                let spot = spots
                    .iter()
                    .find(|s| s["anchor"].as_u64() == Some(index as u64))
                    .map(|s| s["kind"].clone());
                let along = rect.iter().map(|&q| frame.s(q)).fold([f64::INFINITY, f64::NEG_INFINITY], |e, s| [e[0].min(s), e[1].max(s)]);
                let mut row = span_json(along);
                row["anchor"] = json!(index);
                row["name"] = json!(name);
                row["kind"] = json!(kind);
                row["spot"] = spot.unwrap_or(Value::Null);
                row["gap_m"] = json!(gap.max(0.0));
                bays.push(row);
            }
            "driveway" => {
                let s = frame.s(p);
                let mut row = span_json([s - half, s + half]);
                row["anchor"] = json!(index);
                row["name"] = json!(name);
                row["class"] = anchor["vehicle_class"].clone();
                gates.push(row);
            }
            _ => {}
        }
    }

    // The pad's front edge: how far the level support stands behind the front line.
    let pad_gap = bounded_manifest(asset).map(|manifest| {
        let edge = pad(&manifest)
            .iter()
            .map(|v| frame.t([f64::from(v.x), f64::from(v.y)]))
            .fold(f64::NEG_INFINITY, f64::max);
        front - edge
    });
    let paved_m = union_length(paved);
    json!({
        "line": front,
        "lot_width_m": lot_across[1] - lot_across[0],
        "paved_m": paved_m,
        "pad_gap_m": pad_gap,
        "surfaces": surfaces,
        "bays": bays,
        "gates": gates,
        "clear": paved_m <= 1e-6 && bays.is_empty(),
    })
}

/// The front report as text lines for `check`.
pub(super) fn text(front: &Value, out: &mut String) {
    use std::fmt::Write as _;
    let num = |v: &Value| v.as_f64().unwrap_or(0.0);
    let _ = writeln!(
        out,
        "  front: {} (unmarked paving {:.2} of {:.2} m along the front line, {} bay(s) within {BAY_GAP_M} m, the pad {} behind it)",
        if front["clear"] == true { "clear" } else { "at the street" },
        num(&front["paved_m"]),
        num(&front["lot_width_m"]),
        front["bays"].as_array().map_or(0, Vec::len),
        front["pad_gap_m"].as_f64().map_or("?".to_owned(), |g| format!("{g:.2} m")),
    );
    let at = |row: &Value| {
        format!(
            "({:.2}, {:.2})..({:.2}, {:.2})",
            num(&row["from"][0]),
            num(&row["from"][1]),
            num(&row["to"][0]),
            num(&row["to"][1])
        )
    };
    for s in front["surfaces"].as_array().into_iter().flatten() {
        let _ = writeln!(
            out,
            "    paving '{}' ({}{}) {:.2} m at {}",
            s["name"].as_str().unwrap_or_default(),
            s["material"].as_str().unwrap_or_default(),
            if s["setback"] == true { ", setback" } else { "" },
            num(&s["width_m"]),
            at(s)
        );
    }
    for b in front["bays"].as_array().into_iter().flatten() {
        let _ = writeln!(
            out,
            "    {} '{}' {:.2} m inside{} at {}",
            b["kind"].as_str().unwrap_or_default(),
            b["name"].as_str().unwrap_or_default(),
            num(&b["gap_m"]),
            b["spot"].as_str().map_or(String::new(), |k| format!(", spot {k}")),
            at(b)
        );
    }
    for g in front["gates"].as_array().into_iter().flatten() {
        let _ = writeln!(
            out,
            "    Driveway '{}' ({}) {:.2} m at {}",
            g["name"].as_str().unwrap_or_default(),
            g["class"].as_str().unwrap_or("car"),
            num(&g["width_m"]),
            at(g)
        );
    }
}
