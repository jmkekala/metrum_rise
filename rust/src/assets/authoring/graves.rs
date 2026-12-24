// SPDX-License-Identifier: GPL-3.0-or-later

//! A document's grave beds (`PARCEL-98`): the rows they lay, for the editor's preview and the
//! asset check, from the game's own plan ([`plan_grave_rows`]) and the row props' manifests in
//! the pack's `assets` folder. Read on a document change, never in a frame.

use crate::assets::AssetManifest;
use crate::assets::asset::{
    GRAVES_A_ROW, GRAVES_MAX, GraveBed, MeshPart, bed_cell, geometry::intersection_area,
    grave_count, grave_props, plan_grave_rows,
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
    let found: Vec<Option<(AssetManifest, PathBuf)>> = (ids.iter())
        .map(|id| {
            let dir = assets.join(id);
            let text = std::fs::read_to_string(dir.join("asset.toml")).ok()?;
            Some((text.parse::<AssetManifest>().ok()?, dir))
        })
        .collect();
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
    let models = (found.iter())
        .map(|f| f.as_ref().and_then(|(m, dir)| Some(dir.join(&m.lods.first()?.file))))
        .collect();
    Some(DocumentGraves {
        issues,
        plan: GravePlan { rows, props },
        models,
        graves,
    })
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
    let (boxes, walls) = super::yard_walls(parts);
    let mut shapes: Vec<Vec<[f32; 2]>> = Vec::new();
    match walls.as_ref().filter(|walls| walls.has_footprint()) {
        Some(walls) => {
            shapes.extend(walls.outer_rings().map(<[_]>::to_vec));
            shapes.extend(walls.solids().map(<[_]>::to_vec));
        }
        None => shapes.extend(boxes.iter().map(|[a, b]| vec![*a, [b[0], a[1]], *b, [a[0], b[1]]])),
    }
    // a bed may touch a wall; a square centimetre is rounding
    let over = |bed: &GraveBed| shapes.iter().any(|s| intersection_area(&bed.corners(), s) > 1.0e-4);
    (beds.iter().enumerate())
        .filter(|(_, bed)| over(bed))
        .map(|(index, _)| format!("grave bed {} lies over the building", index + 1))
        .collect()
}
