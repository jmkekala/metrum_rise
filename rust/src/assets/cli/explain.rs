// SPDX-License-Identifier: GPL-3.0-or-later

//! The tool's reading of a rejection's failing shape (`TOOLS-52`): the corridor, turn square or
//! leg the lot check reports with a rejected spot or dock, sampled every 0.1 m and tested
//! against what it may meet: a wall of the vehicle's class (each part less its passages high
//! enough), another bay (trucks keep off parking spots and other loading bays; cars off other
//! spots), the lot's edge and unpaved ground (lawn). The verdict is the lot check's; this only
//! names where its shape meets something. O(shape area / 0.01 m² x (walls + bays + paving
//! vertices)) per rejection.

use super::check::bounded_part;
use super::document::Asset;
use crate::assets::asset::walls::{WallPool, part_walls};
use crate::simulation::parking::validation::ProofClass;
use serde_json::Value;

const STEP_M: f64 = 0.1;
// The assumed street's depth beyond the lot's street edge (the lot check's 8 m).
const STREET_DEPTH_M: f64 = 8.0;

/// One line per kind of thing the failing shape of `rejected` meets, with the first point.
pub(super) fn explain(asset: &Asset, lot: &Value, rejected: &Value, freight: bool) -> Vec<String> {
    let points = |value: &Value| -> Vec<[f64; 2]> {
        value
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| [p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0)])
            .collect()
    };
    let shape = points(&rejected["shape"]);
    let leg = points(&rejected["leg"]);
    let (what, samples) = if shape.len() >= 3 {
        ("the failing shape", sample_polygon(&shape))
    } else if leg.len() == 2 {
        ("the failing leg", sample_segment(leg[0], leg[1]))
    } else {
        return Vec::new();
    };
    let params = asset.params();
    let class = if freight { ProofClass::Freight } else { ProofClass::Car };
    let mut walls = Vec::new();
    for (index, part) in params["mesh_parts"].as_array().into_iter().flatten().enumerate() {
        let bounds = asset.part_bounds.get(index * 6..index * 6 + 6).unwrap_or_default();
        let mut pool = WallPool::default();
        part_walls(&bounded_part(part, bounds), class.proof().clear_height, &mut pool);
        let name = part["name"].as_str().unwrap_or_default().to_owned();
        walls.extend(pool.polygons(0..pool.len()).map(|wall| {
            let wall: Vec<[f64; 2]> = wall.iter().map(|p| p.map(f64::from)).collect();
            (name.clone(), wall)
        }));
    }
    let me = rejected["anchor"].as_u64().map(|v| v as usize);
    let anchors = lot["anchors"].as_array().map(Vec::as_slice).unwrap_or_default();
    let labels = crate::assets::authoring::export_issues::access_point_labels(anchors);
    let bays: Vec<(String, Vec<[f64; 2]>)> = anchors
        .iter()
        .enumerate()
        .filter(|&(i, a)| {
            Some(i) != me
                && (a["anchor_type"] == "parking" || (freight && a["anchor_type"] == "loading_bay"))
        })
        .map(|(i, a)| (labels[i].clone(), bay_rectangle(a)))
        .collect();
    let paving: Vec<Vec<[f64; 2]>> = params["site_surfaces"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["material"] == "asphalt" || s["material"] == "concrete")
        .map(|s| points(&s["vertices"]))
        .collect();
    let half = asset.lot_half();
    let f = &params["frontage_forward"];
    let outward = [f[0].as_f64().unwrap_or(0.0), f[2].as_f64().unwrap_or(1.0)];
    let side = match params["corner_side"].as_str() {
        Some("right") => Some([outward[1], -outward[0]]),
        Some("left") => Some([-outward[1], outward[0]]),
        _ => None,
    };
    let edge = |axis: [f64; 2]| axis[0].abs() * half[0] + axis[1].abs() * half[1];
    let in_lot = |p: [f64; 2]| p[0].abs() <= half[0] + 1e-6 && p[1].abs() <= half[1] + 1e-6;
    let in_street = |p: [f64; 2]| {
        [Some(outward), side].into_iter().flatten().any(|axis| {
            let out = p[0] * axis[0] + p[1] * axis[1] - edge(axis);
            out > 0.0 && out <= STREET_DEPTH_M
        })
    };
    let mut lines = Vec::new();
    let mut first = |label: String, hit: Option<[f64; 2]>| {
        if let Some(p) = hit {
            lines.push(format!("{what} meets {label} at ({:.2}, {:.2})", p[0], p[1]));
        }
    };
    for (name, wall) in &walls {
        // Strictly inside: a shape running along a wall's face does not meet it.
        let hit = samples.iter().copied().find(|&p| inside(wall, p) && !on_outline(wall, p));
        first(format!("the wall of part '{name}'"), hit);
    }
    for (name, rect) in &bays {
        first(format!("bay '{name}'"), samples.iter().copied().find(|&p| inside(rect, p)));
    }
    first(
        "the lot's edge".into(),
        samples.iter().copied().find(|&p| !in_lot(p) && !in_street(p)),
    );
    first(
        "unpaved ground (lawn)".into(),
        samples
            .iter()
            .copied()
            .find(|&p| in_lot(p) && !in_street(p) && !paving.iter().any(|poly| inside(poly, p))),
    );
    if lines.is_empty() {
        lines.push(format!(
            "{what} meets no wall, bay, lot edge or lawn at 0.1 m: the reason names a rule (a bend, a length or a direction)"
        ));
    }
    lines
}

// A parking spot's or loading bay's painted rectangle: its entry edge at `position`, running
// `length_m` along `forward`, `width_m` across.
fn bay_rectangle(anchor: &Value) -> Vec<[f64; 2]> {
    let p = [anchor["position"][0].as_f64().unwrap_or(0.0), anchor["position"][2].as_f64().unwrap_or(0.0)];
    let mut f = [anchor["forward"][0].as_f64().unwrap_or(0.0), anchor["forward"][2].as_f64().unwrap_or(1.0)];
    let norm = (f[0] * f[0] + f[1] * f[1]).sqrt().max(1e-9);
    f = [f[0] / norm, f[1] / norm];
    let across = [-f[1], f[0]];
    let w = anchor["width_m"].as_f64().unwrap_or(2.5) * 0.5;
    let l = anchor["length_m"].as_f64().unwrap_or(5.0);
    let at = |a: f64, d: f64| [p[0] + across[0] * a + f[0] * d, p[1] + across[1] * a + f[1] * d];
    vec![at(-w, 0.0), at(w, 0.0), at(w, l), at(-w, l)]
}

/// Even-odd point in polygon.
pub(super) fn inside(polygon: &[[f64; 2]], p: [f64; 2]) -> bool {
    let mut odd = false;
    let n = polygon.len();
    for i in 0..n {
        let (a, b) = (polygon[i], polygon[(i + n - 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) {
            odd = !odd;
        }
    }
    odd
}

// Whether `p` lies exactly on an edge of `polygon`; exact for the edges of an axis-aligned
// rectangle, so a rectangle's strict interior is `inside` less this.
fn on_outline(polygon: &[[f64; 2]], p: [f64; 2]) -> bool {
    let n = polygon.len();
    (0..n).any(|i| {
        let (a, b) = (polygon[i], polygon[(i + 1) % n]);
        let cross = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
        cross == 0.0
            && p[0] >= a[0].min(b[0])
            && p[0] <= a[0].max(b[0])
            && p[1] >= a[1].min(b[1])
            && p[1] <= a[1].max(b[1])
    })
}

fn sample_polygon(polygon: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in polygon {
        for axis in 0..2 {
            lo[axis] = lo[axis].min(p[axis]);
            hi[axis] = hi[axis].max(p[axis]);
        }
    }
    let mut out = Vec::new();
    let mut x = lo[0] + STEP_M * 0.5;
    while x < hi[0] {
        let mut z = lo[1] + STEP_M * 0.5;
        while z < hi[1] {
            if inside(polygon, [x, z]) {
                out.push([x, z]);
            }
            z += STEP_M;
        }
        x += STEP_M;
    }
    out
}

fn sample_segment(a: [f64; 2], b: [f64; 2]) -> Vec<[f64; 2]> {
    let length = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    let steps = (length / STEP_M).ceil().max(1.0) as usize;
    (0..=steps)
        .map(|k| {
            let t = k as f64 / steps as f64;
            [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
        })
        .collect()
}
