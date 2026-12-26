// SPDX-License-Identifier: GPL-3.0-or-later

//! A document's grave beds (`PARCEL-98`): the rows they lay, for the editor's preview and the
//! asset check, from the game's own plan ([`plan_grave_rows`]) and the row props' manifests in
//! the pack's `assets` folder. Read on a document change, never in a frame. A log landing's pile
//! bed (`ECON-82`) and its stacks are read here the same way ([`plan_pile`]).

use crate::assets::AssetManifest;
use crate::assets::asset::{
    GRAVES_A_ROW, GRAVES_MAX, GraveBed, MeshPart, PileBed, PullOver, bed_cell, building::cardinal_axis,
    geometry::intersection_area, grave_count, grave_props, pile_fault, plan_grave_rows, plan_pile,
    validation::anchor_rectangle,
};
use crate::assets::registry::GravePlan;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// What a document's beds lay.
pub(crate) struct DocumentGraves {
    /// What is wrong with the beds and their row props, in words.
    pub(crate) issues: Vec<String>,
    /// The rows, in the order they are shown; a row's piece is its prop's place in `models`.
    pub(crate) plan: GravePlan,
    /// Each row prop's nearest model, `None` for a missing one.
    pub(crate) models: Vec<Option<PathBuf>>,
    /// The graves the beds hold together.
    pub(crate) graves: u64,
}

// The document's beds; none when they do not read (the export says why). O(beds).
fn beds_of(params: &Value) -> Vec<GraveBed> {
    serde_json::from_value(params["grave_beds"].clone()).unwrap_or_default()
}

// The document's main entrance on the plan, by the manifest's rule
// (`AssetManifest::main_entrance_xz`). O(anchors).
fn main_entrance(params: &Value) -> [f32; 2] {
    let mut mains = (params["anchors"].as_array().into_iter().flatten())
        .filter(|a| a["anchor_type"] == "entrance" && a["name"] == "main");
    match (mains.next(), mains.next()) {
        (Some(a), None) => [0, 2].map(|i| a["position"][i].as_f64().unwrap_or(0.0) as f32),
        _ => [0.0; 2],
    }
}

/// The rows the beds of the document `params` lay with the row props of the pack folder
/// `assets`; `None` for a document without beds. O(beds + rows log rows), one manifest read a
/// row prop.
pub(crate) fn document_graves(params: &Value, assets: &Path) -> Option<DocumentGraves> {
    let beds = beds_of(params);
    if beds.is_empty() {
        return None;
    }
    let ids = grave_props(&beds);
    let found: Vec<_> = ids.iter().map(|id| read_prop(assets, id)).collect();
    let rows_of = |found: &Option<(AssetManifest, PathBuf)>| {
        found.as_ref().and_then(|(m, _)| m.prop_grave_row().map(|row| row.kind()))
    };
    let kinds: Vec<_> = found.iter().map(rows_of).collect();
    let mut issues = Vec::new();
    for (index, bed) in beds.iter().enumerate() {
        match bed_cell(bed, &ids, &kinds) {
            Err(wrong) => issues.push(format!("grave bed {} {wrong}", index + 1)),
            Ok(_) if grave_count(std::slice::from_ref(bed), &bed_kinds(bed, &ids, &kinds)) == 0 => {
                issues.push(format!("grave bed {} is too small for one row", index + 1));
            }
            Ok(_) => {}
        }
    }
    let graves = grave_count(&beds, &kinds);
    if graves > u64::from(GRAVES_MAX) {
        issues.push(format!("the beds hold {graves} graves, more than the {GRAVES_MAX} a building can"));
    }
    let props = (kinds.iter().enumerate())
        .map(|(index, kind)| Some((index as u32, (*kind)?.cell_mm[0] as f32 / 1000.0)))
        .collect();
    let rows = plan_grave_rows(&beds, &kinds, main_entrance(params));
    debug_assert!(rows.is_empty() || rows.len() as u64 * u64::from(GRAVES_A_ROW) == graves);
    let models = found.iter().map(nearest_model).collect();
    Some(DocumentGraves {
        issues,
        plan: GravePlan { rows, props, ..Default::default() },
        models,
        graves,
    })
}

// The prop `id` of the pack folder `assets` with its own folder; `None` when it does not read.
fn read_prop(assets: &Path, id: &str) -> Option<(AssetManifest, PathBuf)> {
    let dir = assets.join(id);
    let text = std::fs::read_to_string(dir.join("asset.toml")).ok()?;
    Some((text.parse::<AssetManifest>().ok()?, dir))
}

// The nearest tier's model of a prop as `read_prop` gives it.
fn nearest_model(prop: &Option<(AssetManifest, PathBuf)>) -> Option<PathBuf> {
    let (manifest, dir) = prop.as_ref()?;
    Some(dir.join(&manifest.lods.first()?.file))
}

/// What a document's pile bed holds (`ECON-82`).
pub(crate) struct DocumentPile {
    /// What is wrong with the bed and its two props, in words.
    pub(crate) issue: Option<String>,
    /// The stacks, the first to stand first; none for a bed with an issue. A row's piece is its
    /// prop's place in `models`.
    pub(crate) plan: GravePlan,
    /// The full and the low stack's nearest model, `None` for a missing one.
    pub(crate) models: Vec<Option<PathBuf>>,
}

// The document's pile bed; none when it does not read (the export says why).
fn pile_of(params: &Value) -> Option<PileBed> {
    serde_json::from_value(params["pile_bed"].clone()).ok()
}

// A triple `[x, y, z]` of the document.
fn triple(value: &Value) -> [f32; 3] {
    std::array::from_fn(|i| value[i].as_f64().unwrap_or(0.0) as f32)
}

/// The stacks the pile bed of the document `params` holds with the props of the pack folder
/// `assets`; `None` for a document without one. O(anchors), two manifest reads.
pub(crate) fn document_pile(params: &Value, assets: &Path) -> Option<DocumentPile> {
    let bed = pile_of(params)?;
    let found = [&bed.stack, &bed.low].map(|id| read_prop(assets, id));
    let kinds = found.each_ref().map(|f| Some(f.as_ref()?.0.prop_log_stack()?.kind()));
    let front = cardinal_axis(triple(&params["frontage_forward"])).unwrap_or([0.0, 1.0]);
    // as `AssetManifest::driveway_xz`
    let driveway = (params["anchors"].as_array().into_iter().flatten())
        .find(|a| a["anchor_type"] == "driveway")
        .map_or_else(|| main_entrance(params), |a| [triple(&a["position"])[0], triple(&a["position"])[2]]);
    let [rows, low] = plan_pile(&bed, kinds, front, driveway).unwrap_or_default();
    let props = (kinds.iter().enumerate())
        .map(|(at, kind)| Some((at as u32, (*kind)?.1.cell_mm[0] as f32 / 1000.0)))
        .collect();
    Some(DocumentPile {
        issue: pile_fault(&bed, kinds, front).map(|wrong| format!("the pile bed: {wrong}")),
        plan: GravePlan { rows, props, low },
        models: found.iter().map(nearest_model).collect(),
    })
}

/// What a pile bed of the document `params` lies over: the building's walls (as
/// [`beds_over_building`]) and its parking and loading bays' rectangles, a bay without a size
/// 2.5 by 5 m. O(wall vertices + anchors).
pub(crate) fn pile_over_site(params: &Value, parts: &[MeshPart]) -> Vec<String> {
    pile_of(params).map_or_else(Vec::new, |bed| rect_over_site("the pile bed", bed.corners(), params, parts))
}

/// What the pull-over of the document `params` lies over, as [`pile_over_site`], and the walked
/// ways that cross it, from the walk plan's payload `foot_ways` (`PARK-40`): a way it could not
/// lay is not known. O(wall vertices + anchors + way points).
pub(crate) fn pull_over_over_site(params: &Value, parts: &[MeshPart], foot_ways: &Value) -> Vec<String> {
    let Ok(strip) = serde_json::from_value::<PullOver>(params["pull_over"].clone()) else {
        return Vec::new();
    };
    let mut issues = rect_over_site("the pull-over", strip.corners(), params, parts);
    // a Driveway on the lot's front: the drive behind it crosses the strip
    for gate in params["anchors"].as_array().into_iter().flatten() {
        let width = gate["width_m"].as_f64().unwrap_or(3.0) as f32;
        let mouth = (gate["anchor_type"] == "driveway")
            .then(|| anchor_rectangle(triple(&gate["position"]), triple(&gate["forward"]), width, 1.0))
            .flatten();
        if mouth.is_some_and(|mouth| intersection_area(&strip.corners(), &mouth) > TOUCH_M2) {
            issues.push("a Driveway opens onto the pull-over".to_owned());
        }
    }
    for entry in foot_ways["entry_points"].as_array().into_iter().flatten() {
        let points: Vec<[f32; 2]> =
            serde_json::from_value(entry["way"]["points"].clone()).unwrap_or_default();
        if points.windows(2).any(|leg| strip.crossed_by(leg[0], leg[1])) {
            issues.push("a walked way crosses the pull-over".to_owned());
        }
    }
    issues.dedup();
    issues
}

// What the rectangle `corners`, named `what`, lies over on the document's lot.
fn rect_over_site(what: &str, corners: [[f32; 2]; 4], params: &Value, parts: &[MeshPart]) -> Vec<String> {
    let over = |shape: &[[f32; 2]]| intersection_area(&corners, shape) > TOUCH_M2;
    let mut issues = Vec::new();
    if wall_shapes(parts).iter().any(|shape| over(shape)) {
        issues.push(format!("{what} lies over the building"));
    }
    for (index, anchor) in params["anchors"].as_array().into_iter().flatten().enumerate() {
        if anchor["anchor_type"] != "parking" && anchor["anchor_type"] != "loading_bay" {
            continue;
        }
        let size = |key: &str, default| anchor[key].as_f64().map_or(default, |v| v as f32);
        let bay = anchor_rectangle(
            triple(&anchor["position"]),
            triple(&anchor["forward"]),
            size("width_m", 2.5),
            size("length_m", 5.0),
        );
        if bay.is_some_and(|bay| over(&bay)) {
            let name = anchor["name"].as_str().filter(|name| !name.is_empty());
            let name = name.map_or_else(|| format!("access point {}", index + 1), |name| format!("'{name}'"));
            issues.push(format!("{what} lies over the bay {name}"));
        }
    }
    issues
}

// The kinds of one bed's own props, in its own order (`grave_props` of that bed alone).
fn bed_kinds(
    bed: &GraveBed,
    ids: &[&str],
    kinds: &[Option<crate::assets::asset::GraveKind>],
) -> Vec<Option<crate::assets::asset::GraveKind>> {
    (grave_props(std::slice::from_ref(bed)).iter())
        .map(|id| ids.iter().position(|other| other == id).and_then(|at| kinds[at]))
        .collect()
}

/// The beds of the document `params` that lie over the building's walls, `parts` its placed
/// parts with their models' bounds, as the yard hedge reads them
/// ([`yard_walls`](super::yard_walls)): each part's footprint, else its box. O(beds x wall
/// vertices).
pub(crate) fn beds_over_building(params: &Value, parts: &[MeshPart]) -> Vec<String> {
    let beds = beds_of(params);
    if beds.is_empty() {
        return Vec::new();
    }
    let shapes = wall_shapes(parts);
    let over = |bed: &GraveBed| {
        shapes.iter().any(|s| intersection_area(&bed.corners(), s) > TOUCH_M2)
    };
    (beds.iter().enumerate())
        .filter(|(_, bed)| over(bed))
        .map(|(index, _)| format!("grave bed {} lies over the building", index + 1))
        .collect()
}

// A bed may touch a wall or a bay; a square centimetre is rounding.
const TOUCH_M2: f64 = 1.0e-4;

// The walls of `parts` on the plan, each part's footprint, else its box. O(wall vertices).
fn wall_shapes(parts: &[MeshPart]) -> Vec<Vec<[f32; 2]>> {
    let (boxes, walls) = super::yard_walls(parts);
    let mut shapes: Vec<Vec<[f32; 2]>> = Vec::new();
    match walls.as_ref().filter(|walls| walls.has_footprint()) {
        Some(walls) => {
            shapes.extend(walls.outer_rings().map(<[_]>::to_vec));
            shapes.extend(walls.solids().map(<[_]>::to_vec));
        }
        None => shapes.extend(boxes.iter().map(|[a, b]| vec![*a, [b[0], a[1]], *b, [a[0], b[1]]])),
    }
    shapes
}
