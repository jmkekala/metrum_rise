// SPDX-License-Identifier: GPL-3.0-or-later

//! What blocks Validate & export, in the editor's words and order (`TOOLS-52`): the document's
//! inspection issues, the colour schemes' textures, each mesh part's LOD files and chain, the
//! parts' fit on the lot, the lot check's rejected access points (`PARK-18`, `PARK-19`) and its
//! passage issues. Its non-blocking entries are the editor's warnings (a `level`, `TOOLS-50`) and
//! the access list's notes (a loading bay without a freight gate), then the walk plan's warnings
//! (`PARK-40`: a main entrance without a paved way to the street). The asset editor's Validate
//! and the asset command-line tool's `check` both call it, so they cannot disagree. O(the lot
//! check + document size), once per validation.

use crate::assets::asset::geometry::fits_lot;
use serde_json::{Value, json};
use std::path::Path;

/// The editor's fit tolerance for a mesh part's footprint on the lot, metres
/// (`Rect2.grow(0.01)`).
pub(crate) const PART_FIT_TOLERANCE_M: f32 = 0.01;

/// Validate & export's entries for one document.
#[derive(Debug, Default)]
pub(crate) struct ExportIssues {
    /// What blocks export: `{section, field, message}`, with `anchor` for an access point.
    pub(crate) issues: Vec<Value>,
    /// Listed under the issues and never blocking (a side-edge `warning` or `note`).
    pub(crate) warnings: Vec<Value>,
    /// The access list's notes that Validate & export does not list (a loading bay of an asset
    /// without a freight gate).
    pub(crate) notes: Vec<Value>,
    /// The lot check's payload the entries came from (`editor_lot_payload`).
    pub(crate) lot: Value,
    /// The walk plan the foot-way warnings came from (`walk_plan::document_payload`, `PARK-40`).
    pub(crate) foot_ways: Value,
}

/// The entries for the editor document `state` (`params`, `sources`, `colour_sources`), given
/// `inspection` (the policy's `inspect_json` issues), the lot check's `lot_params` (the editor's
/// access points, paving, parts, frontage, lot half extents), the parts'
/// imported bounds (six floats each) and whether an image file decodes.
pub(crate) fn export_issues(
    state: &Value,
    inspection: Vec<Value>,
    lot_params: &Value,
    part_bounds: &[f32],
    decodes: &dyn Fn(&Path) -> bool,
) -> ExportIssues {
    let params = &state["params"];
    let mut out = ExportIssues {
        issues: inspection,
        ..ExportIssues::default()
    };
    let issue = |section: &str, field: &str, message: String| {
        json!({"section": section, "field": field, "message": message})
    };
    if let Err(error) = super::colours::checked_dependencies(state, decodes) {
        out.issues.push(issue("model", "appearance", error));
    }
    let parts = params["mesh_parts"].as_array().map(Vec::as_slice).unwrap_or_default();
    for (index, part) in parts.iter().enumerate() {
        if let Some(error) = part_error(part, &state["sources"][index]) {
            out.issues.push(issue("model", "mesh_parts", error));
        }
    }
    if let Some(name) = first_part_off_lot(params, part_bounds) {
        out.issues.push(issue(
            "site",
            "lot_width_cells",
            format!(
                "Mesh part '{name}' footprint crosses the lot/plot bounds. Move, rotate, scale it \
                 down, or enlarge the lot before exporting."
            ),
        ));
    }
    let lot = crate::simulation::parking::validation::editor_lot_payload(lot_params, part_bounds);
    let anchors = lot_params["anchors"].as_array().map(Vec::as_slice).unwrap_or_default();
    let labels = access_point_labels(anchors);
    for key in ["rejected", "dock_rejected"] {
        for rejected in lot[key].as_array().into_iter().flatten() {
            let anchor = rejected["anchor"].as_u64().unwrap_or(0) as usize;
            let reason = rejected["reason"].as_str().unwrap_or_default();
            if rejected["blocks"] == false {
                let entry = match rejected["level"].as_str() {
                    Some(level) => {
                        let word = if level == "warning" { "Warning" } else { "Note" };
                        format!("{word}: {reason}")
                    }
                    None => format!("Note: {reason}"),
                };
                let entry = json!({"section": "site", "field": "anchors", "anchor": anchor,
                    "message": entry});
                if rejected.get("level").is_some() {
                    out.warnings.push(entry);
                } else {
                    out.notes.push(entry);
                }
                continue;
            }
            let name = labels
                .get(anchor)
                .cloned()
                .unwrap_or_else(|| format!("Access point {}", anchor + 1));
            out.issues.push(json!({"section": "site", "field": "anchors", "anchor": anchor,
                "message": format!("{name} is rejected: {reason}")}));
        }
    }
    for passage in lot["passage_issues"].as_array().into_iter().flatten() {
        let message = passage["message"].as_str().unwrap_or_default().to_owned();
        out.issues.push(issue("model", "mesh_parts", message));
    }
    // Footprints (`BUILD-06`): a broken one blocks, a passage that cuts none of it is a note.
    for wall in lot["wall_issues"].as_array().into_iter().flatten() {
        let message = wall["message"].as_str().unwrap_or_default().to_owned();
        out.issues.push(issue("model", "mesh_parts", message));
    }
    for note in lot["wall_notes"].as_array().into_iter().flatten() {
        let message = format!("Note: {}", note["message"].as_str().unwrap_or_default());
        out.warnings.push(issue("model", "mesh_parts", message));
    }
    loading_door_issues(parts, part_bounds, anchors, &labels, &mut out.issues);
    if params["grave_beds"].is_array() || params["pile_bed"].is_object() {
        // the walls as the yard hedge reads them: the document's, footprints and all
        let (walls, _, _) =
            crate::simulation::parking::validation::document_mesh_parts(params, part_bounds);
        for message in super::graves::beds_over_building(params, &walls) {
            out.issues.push(issue("site", "grave_beds", message));
        }
        for message in super::graves::pile_over_site(params, &walls) {
            out.issues.push(issue("site", "pile_bed", message));
        }
    }
    out.lot = lot;
    // The walk plan's warnings (`PARK-40`): never blocking.
    out.foot_ways = crate::simulation::buildings::walk_plan::document_payload(lot_params, part_bounds);
    out.warnings.extend(crate::simulation::buildings::walk_plan::foot_way_warnings(&out.foot_ways));
    if params["pull_over"].is_object() {
        let (walls, _, _) =
            crate::simulation::parking::validation::document_mesh_parts(params, part_bounds);
        for message in super::graves::pull_over_over_site(params, &walls, &out.foot_ways) {
            out.issues.push(issue("site", "pull_over", message));
        }
    }
    out
}

// Each loading door and service door on the building's outer wall within
// `DOOR_WALL_TOLERANCE_M` (`PARCEL-13` rounds P13f and P13m): a recipe puts the dock or the path
// in front of it. Nothing for an asset without one. O(doors × parts × wall points).
fn loading_door_issues(
    parts: &[Value],
    part_bounds: &[f32],
    anchors: &[Value],
    labels: &[String],
    issues: &mut Vec<Value>,
) {
    let doors = (anchors.iter().enumerate())
        .filter(|(_, a)| a["anchor_type"] == "loading_door" || a["anchor_type"] == "service_door");
    if doors.clone().next().is_none() {
        return;
    }
    let placed: Vec<_> = (parts.iter().enumerate())
        .map(|(index, part)| {
            let mut placed = placed_part(part);
            if let Some(b) = part_bounds.get(index * 6..index * 6 + 6)
                && b[3] - b[0] >= 0.001
                && b[5] - b[2] >= 0.001
            {
                placed.imported_bounds = Some([[b[0], b[1], b[2]], [b[3], b[4], b[5]]]);
            }
            placed
        })
        .collect();
    let tolerance = crate::assets::asset::DOOR_WALL_TOLERANCE_M;
    for (index, anchor) in doors {
        let at = |c: usize| anchor["position"][c].as_f64().unwrap_or(0.0) as f32;
        let message = match crate::assets::asset::wall_distance(&placed, [at(0), at(2)]) {
            Some(distance) if distance <= tolerance => continue,
            Some(distance) => format!(
                "{} stands {distance:.2} m off the building's wall: a door is on the wall, within {tolerance} m",
                labels[index]
            ),
            None => format!("{} has no building wall to stand on", labels[index]),
        };
        issues.push(json!({"section": "site", "field": "anchors", "anchor": index,
            "message": message}));
    }
}

/// The access list's row for each anchor, as the editor labels them: "Entrance - main", "<Type>
/// - <name>", or "<Type> <n>" for the n-th unnamed one of its type. O(anchors).
pub(crate) fn access_point_labels(anchors: &[Value]) -> Vec<String> {
    let mut counts = std::collections::HashMap::<String, usize>::new();
    anchors
        .iter()
        .map(|anchor| {
            let kind = anchor["anchor_type"].as_str().unwrap_or_default().trim().to_owned();
            let name = anchor["name"].as_str().unwrap_or_default().trim();
            let count = counts.entry(kind.clone()).or_default();
            *count += 1;
            if kind == "entrance" && name == "main" {
                return "Entrance - main".to_owned();
            }
            let label = type_label(&kind);
            if name.is_empty() {
                format!("{label} {count}")
            } else {
                format!("{label} - {name}")
            }
        })
        .collect()
}

// `_site_anchor_type_label`: the four access point types, else Godot's `String.capitalize()`
// (words split at `_`, each capitalised).
fn type_label(kind: &str) -> String {
    match kind {
        "entrance" => "Entrance".into(),
        "driveway" => "Driveway".into(),
        "parking" => "Parking".into(),
        "loading_bay" => "Loading Bay".into(),
        other => other
            .split('_')
            .filter(|word| !word.is_empty())
            .map(|word| {
                let mut chars = word.chars();
                chars.next().map_or_else(String::new, |first| {
                    first.to_uppercase().chain(chars.flat_map(char::to_lowercase)).collect()
                })
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
}

// A mesh part's first missing LOD file ("Missing LOD<n>: <path>", the document's source paths
// in LOD order), else its LOD chain's error. O(LODs).
fn part_error(part: &Value, sources: &Value) -> Option<String> {
    let lods = part["lods"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut entries = Vec::new();
    for (index, lod) in lods.iter().enumerate() {
        let path = sources[index].as_str().unwrap_or_default();
        if !Path::new(path).is_file() {
            return Some(format!("Missing LOD{index}: {path}"));
        }
        entries.push(crate::assets::LodEntry {
            file: lod["file"].as_str().unwrap_or_default().to_owned(),
            distance_min_m: lod["distance_min_m"].as_f64().unwrap_or(0.0) as f32,
            distance_max_m: lod["distance_max_m"].as_f64().map(|v| v as f32),
        });
    }
    super::lod_chain_error(&entries).err()
}

/// The name of the first mesh part of the document `params` whose plan footprint (its imported
/// bounds through its transform) leaves the lot by more than [`PART_FIT_TOLERANCE_M`]; a part
/// without bounds of plan area always fits. O(parts).
pub(crate) fn first_part_off_lot(params: &Value, part_bounds: &[f32]) -> Option<String> {
    let half = ["lot_width_cells", "lot_depth_cells"].map(|key| {
        (params[key].as_f64().unwrap_or(2.0) * f64::from(crate::assets::asset::validation::ZONE_CELL_M)
            * 0.5) as f32
    });
    let parts = params["mesh_parts"].as_array().map(Vec::as_slice).unwrap_or_default();
    parts.iter().enumerate().find_map(|(index, part)| {
        let b = part_bounds.get(index * 6..index * 6 + 6)?;
        if b[3] - b[0] < 0.001 || b[5] - b[2] < 0.001 {
            return None;
        }
        let plan = placed_part(part).plan_bounds([[b[0], b[1], b[2]], [b[3], b[4], b[5]]]);
        (!fits_lot(plan, half, PART_FIT_TOLERANCE_M)).then(|| {
            part["name"]
                .as_str()
                .map_or_else(|| format!("Part {}", index + 1), str::to_owned)
        })
    })
}

/// A document mesh part's placement (position, yaw, scale, pivot) as a [`MeshPart`] without
/// files. O(1).
///
/// [`MeshPart`]: crate::assets::MeshPart
pub(crate) fn placed_part(part: &Value) -> crate::assets::MeshPart {
    let triple = |value: &Value| [0, 1, 2].map(|i| value[i].as_f64().unwrap_or(0.0) as f32);
    let mut placed = crate::assets::MeshPart::single_lod0("", "");
    placed.name = part["name"].as_str().unwrap_or_default().to_owned();
    placed.position = triple(&part["position"]);
    placed.rotation_degrees = triple(&part["rotation_degrees"]);
    placed.scale = part["scale"].as_f64().unwrap_or(1.0) as f32;
    placed.pivot_offset = part.get("pivot_offset").filter(|v| v.is_array()).map(triple);
    placed.footprint = part_footprint(part).unwrap_or_default();
    placed.yard = part["yard"].as_bool().unwrap_or(false);
    placed.lamp = part_lamp(part);
    placed
}

/// A document mesh part's `lamp` (`PARCEL-101`); `None` without one or for one that does not read,
/// which the export refuses. O(1).
pub(crate) fn part_lamp(part: &Value) -> Option<crate::assets::asset::YardLamp> {
    serde_json::from_value(part.get("lamp")?.clone()).ok()
}

/// A document mesh part's `footprint` rings (`BUILD-06`), part-local `[x, z]`; empty without the
/// key, an error when it is not a list of rings of `[x, z]` numbers. Its rules are
/// `walls::check_footprint_shape`'s. O(points).
pub(crate) fn part_footprint(part: &Value) -> Result<Vec<Vec<[f32; 2]>>, String> {
    match part.get("footprint") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(rings) => serde_json::from_value(rings.clone())
            .map_err(|_| "must be a list of rings of [x, z] points".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_follow_the_access_list() {
        let anchors = [
            json!({"anchor_type": "entrance", "name": "main"}),
            json!({"anchor_type": "parking", "name": ""}),
            json!({"anchor_type": "parking", "name": "  "}),
            json!({"anchor_type": "loading_bay", "name": "door"}),
            json!({"anchor_type": "service_hatch", "name": ""}),
        ];
        assert_eq!(
            access_point_labels(&anchors),
            ["Entrance - main", "Parking 1", "Parking 2", "Loading Bay - door", "Service Hatch 1"]
        );
    }

    #[test]
    fn a_part_off_the_lot_is_named_and_one_without_bounds_fits() {
        let params = json!({"lot_width_cells": 2, "lot_depth_cells": 2, "mesh_parts": [
            {"name": "inside", "position": [0, 0, 0], "rotation_degrees": [0, 0, 0], "scale": 1},
            {"name": "shed", "position": [8, 0, 0], "rotation_degrees": [0, 90, 0], "scale": 1},
        ]});
        // A 4 x 2 box: inside at the centre; turned a quarter at x 8 it spans x 7..9 and fits;
        // at x 9.5 it reaches 10.5.
        let bounds = [-2.0, 0.0, -1.0, 2.0, 3.0, 1.0];
        let both: Vec<f32> = bounds.iter().chain(&bounds).copied().collect();
        assert_eq!(first_part_off_lot(&params, &both), None);
        let mut moved = params.clone();
        moved["mesh_parts"][1]["position"] = json!([9.5, 0, 0]);
        assert_eq!(first_part_off_lot(&moved, &both).as_deref(), Some("shed"));
        assert_eq!(first_part_off_lot(&moved, &bounds), None);
        // Within the 1 cm tolerance.
        moved["mesh_parts"][1]["position"] = json!([9.005, 0, 0]);
        assert_eq!(first_part_off_lot(&moved, &both), None);
    }
}
