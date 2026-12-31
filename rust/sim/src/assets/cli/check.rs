// SPDX-License-Identifier: GPL-3.0-or-later

//! `check`: Validate & export's entries for one asset, from the editor's own Rust
//! (`export_issues`), with the lot check's accepted spots and docks, the tool's reading of each
//! failing shape (`explain`) and the setback report (`BUILD-05`). O(the editor's validation +
//! the explanation's sampling).

use super::document::{Asset, image_signature};
use super::explain::explain;
use crate::assets::authoring::export_issues::{access_point_labels, export_issues};
use crate::assets::{AssetManifest, MeshPart};
use crate::simulation::buildings::allocator::{
    SETBACK_SHOULDER_M, SetbackLayout, required_flat_support_footprint_local, setback_layout,
};
use godot::prelude::Vector2;
use serde_json::{Value, json};

/// The shortest setback drive or walk, metres: the manifest's own rule
/// (`SETBACK_MIN_RUN_M`, on the paving's reach), here measured from the pad's front edge.
const SETBACK_MIN_M: f64 = crate::assets::asset::validation::SETBACK_MIN_RUN_M as f64;

/// The check's report: `verdict` (`ready` or `blocked`), the editor's `issues`, `warnings` and
/// access-list `notes`, `access` (accepted spots and docks), `explanations`, `setback`, what
/// meets the front line (`front`, `BUILD-07`), the walk plan's `foot_ways` (`PARK-40`) and the
/// models' `bounds`, the `graves` its beds hold (`PARCEL-98`), the stacks of its `pile`
/// (`ECON-82`) and its lot's `lamps` (`PARCEL-101`).
pub(super) fn report(asset: &Asset) -> Value {
    let inspection = crate::assets::authoring::inspect(
        &asset.params().to_string(),
        crate::simulation::economy::definitions::load_runtime_economy_catalog()
            .ok()
            .as_deref(),
    );
    let inspection: Vec<Value> = inspection["issues"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| vec![json!({"section": "validate", "field": "", "message": inspection["error"]})]);
    let lot_params = asset.lot_params();
    let mut found = export_issues(
        &asset.state,
        inspection,
        &lot_params,
        &asset.part_bounds,
        &image_signature,
    );
    let (graves, wrong_graves) = graves_report(asset);
    let (pile, wrong_pile) = pile_report(asset);
    let anchors = lot_params["anchors"].as_array().map(Vec::as_slice).unwrap_or_default();
    let labels = access_point_labels(anchors);
    let label = |entry: &Value| {
        entry["anchor"]
            .as_u64()
            .and_then(|i| labels.get(i as usize))
            .cloned()
            .unwrap_or_default()
    };
    let spots: Vec<Value> = found.lot["spots"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|spot| json!({"anchor": spot["anchor"], "name": label(spot), "kind": spot["kind"],
            "route": spot["route"]}))
        .collect();
    let docks: Vec<Value> = found.lot["docks"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|dock| {
            // `route` is the lot check's four-point summary; `way_in` and `way_out` the whole
            // proven ways (Driveway, waypoints, stop), as the editor draws them.
            let mut entry = json!({"anchor": dock["anchor"], "name": label(dock), "route": dock["route"],
                "way_in": dock.get("route_in"), "way_out": dock.get("route_out")});
            // A dock proven for a truck and trailer (`PARK-49`); a truck's names no class.
            if let Some(class) = dock.get("class") {
                entry["class"] = class.clone();
            }
            // One that backs out before it drives forward to its exit (`PARK-61`).
            if let Some(back_to) = dock.get("back_to") {
                entry["back_to"] = back_to.clone();
            }
            entry
        })
        .collect();
    let mut explanations = Vec::new();
    for (key, freight) in [("rejected", false), ("dock_rejected", true)] {
        for rejected in found.lot[key].as_array().into_iter().flatten() {
            if rejected["blocks"] == false {
                continue;
            }
            let hits = explain(asset, &lot_params, rejected, freight);
            if !hits.is_empty() {
                explanations.push(json!({"anchor": rejected["anchor"], "name": label(rejected),
                    "leg": rejected.get("leg"), "shape": rejected["shape"], "hits": hits}));
            }
        }
    }
    found.issues.extend(wrong_graves);
    found.issues.extend(wrong_pile);
    let verdict = if found.issues.is_empty() { "ready" } else { "blocked" };
    json!({
        "asset": asset.qualified_id(),
        "verdict": verdict,
        "issues": found.issues,
        "warnings": found.warnings,
        "notes": found.notes,
        "access": {"spots": &spots, "docks": docks},
        "explanations": explanations,
        "setback": setback_report(asset),
        "front": super::front::report(asset, &spots),
        "foot_ways": found.foot_ways,
        "bounds": asset.part_bounds.chunks(6).collect::<Vec<_>>(),
        "bounds_errors": asset.bounds_errors,
        "doors": doors_report(asset),
        "graves": graves,
        "pile": pile,
        "lamps": lamps_report(asset),
    })
}

// The lamps of the asset's lot (`PARCEL-101`): its `yard` parts with a `lamp` and the heads they
// light the ground with. Null without one, or when the document does not export.
fn lamps_report(asset: &Asset) -> Value {
    let lamps: Vec<_> = (bounded_manifest(asset).iter())
        .flat_map(|manifest| &manifest.mesh_parts)
        .filter_map(MeshPart::yard_lamp)
        .collect();
    if lamps.is_empty() {
        return Value::Null;
    }
    json!({"parts": lamps.len(), "heads": lamps.iter().map(|l| u32::from(l.count)).sum::<u32>()})
}

// The stacks the asset's pile bed holds (`ECON-82`), null without one, and what is wrong with it
// and its props, which the editor's own entries do not read: the pack's other manifests.
fn pile_report(asset: &Asset) -> (Value, Option<Value>) {
    let found = (asset.dir.parent())
        .and_then(|assets| crate::assets::authoring::graves::document_pile(asset.params(), assets));
    let Some(found) = found else {
        return (Value::Null, None);
    };
    let issue = (found.issue)
        .map(|message| json!({"section": "site", "field": "pile_bed", "message": message}));
    (json!({"stacks": found.plan.rows.len()}), issue)
}

// The rows and graves the asset's beds hold (`PARCEL-98`), null without beds, and what is wrong
// with their row props, which the editor's own entries do not read: the pack's other manifests.
fn graves_report(asset: &Asset) -> (Value, Vec<Value>) {
    let found = (asset.dir.parent())
        .and_then(|assets| crate::assets::authoring::graves::document_graves(asset.params(), assets));
    let Some(found) = found else {
        return (Value::Null, Vec::new());
    };
    let issues = (found.issues.iter())
        .map(|message| json!({"section": "site", "field": "grave_beds", "message": message}))
        .collect();
    (json!({"rows": found.plan.rows.len(), "graves": found.graves}), issues)
}

/// The building's doors as the manifest's contract states them (`PARCEL-13` round P13f,
/// `docs/parcels.md` section 21.5): who lays out its site (a recipe on a parcel, or its authored
/// site), the main entrance, the entrances against the households, the service doors (round
/// P13m: the other walked doors, which a recipe paves to), and the loading doors a
/// recipe reads (stated, or read from a `loading_bay`'s far end), each with its plan distance to
/// the building's outer wall. Null when the document does not export. O(anchors × wall points).
fn doors_report(asset: &Asset) -> Value {
    let Ok(entry) = super::plot::registered(asset) else {
        return Value::Null;
    };
    let manifest = &entry.manifest;
    let wall = |p: [f32; 2]| crate::assets::asset::wall_distance(&manifest.mesh_parts, p);
    let site = match entry.plots.as_ref() {
        Some(Ok(plots)) => json!(format!("generated on a parcel by the {:?} recipe", plots.recipe())),
        Some(Err(refusal)) => json!(format!("the recipe refuses it: {}", refusal.words())),
        None => json!("authored: its land use has no recipe"),
    };
    let entrances: Vec<Value> = (manifest.entrances())
        .map(|a| json!({"name": a.name, "position": a.position, "forward": a.forward,
            "wall_m": wall([a.position[0], a.position[2]])}))
        .collect();
    let service: Vec<Value> = (manifest.walked_doors())
        .filter(|a| a.anchor_type == crate::assets::AnchorType::ServiceDoor)
        .map(|a| json!({"name": a.name, "position": a.position, "forward": a.forward,
            "wall_m": wall([a.position[0], a.position[2]])}))
        .collect();
    let households = manifest.building.as_ref().map_or(0, |b| b.effective_household_capacity());
    let loading: Vec<Value> = (manifest.loading_doors(5.0))
        .map(|d| json!({"stated": d.stated, "point": d.point, "outward": d.outward,
            "width_m": d.width_m, "wall_m": wall(d.point)}))
        .collect();
    json!({
        "site": site,
        "main": crate::simulation::buildings::allocator::main_entrance_anchor(&manifest.anchors)
            .map(|a| a.name.clone()),
        "entrances": entrances,
        "households": households,
        "service_doors": service,
        "loading_doors": loading,
    })
}

/// The asset's manifest as exported, with each part's imported bounds; `None` when the
/// document does not export.
pub(super) fn bounded_manifest(asset: &Asset) -> Option<AssetManifest> {
    exported_manifest(asset).ok()
}

/// [`bounded_manifest`], or why the document does not export (the export's own words).
pub(super) fn exported_manifest(asset: &Asset) -> Result<AssetManifest, String> {
    let mut manifest: AssetManifest = asset.export_text()?.parse().map_err(|e| format!("{e}"))?;
    for (part, b) in manifest.mesh_parts.iter_mut().zip(asset.part_bounds.chunks(6)) {
        if b[3] - b[0] >= 0.001 && b[5] - b[2] >= 0.001 {
            part.imported_bounds = Some([[b[0], b[1], b[2]], [b[3], b[4], b[5]]]);
        }
    }
    Ok(manifest)
}

/// The pad (the level support hull, asset-local) of `manifest`.
pub(super) fn pad(manifest: &AssetManifest) -> Vec<Vector2> {
    let building = manifest.building.as_ref();
    let cells = |c: Option<u16>| f32::from(c.unwrap_or(1)) * 5.0;
    required_flat_support_footprint_local(
        manifest,
        cells(building.map(|b| b.lot_width_cells)),
        cells(building.map(|b| b.lot_depth_cells)),
    )
}

/// Each setback surface's ramp layout (`BUILD-05`), by surface index in the document.
pub(super) fn setback_layouts(asset: &Asset) -> Vec<(usize, String, Option<SetbackLayout>)> {
    let Some(manifest) = bounded_manifest(asset) else {
        return Vec::new();
    };
    let pad = pad(&manifest);
    let [hx, hz] = asset.lot_half().map(|v| v as f32);
    let front = manifest.building_frontage_forward();
    let front = Vector2::new(front[0], front[2]);
    let surfaces = asset.params()["site_surfaces"].as_array().cloned().unwrap_or_default();
    surfaces
        .iter()
        .enumerate()
        .filter(|(_, s)| s["setback"] == true)
        .map(|(index, s)| {
            let vertices: Vec<[f32; 2]> = s["vertices"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|p| [p[0].as_f64().unwrap_or(0.0) as f32, p[1].as_f64().unwrap_or(0.0) as f32])
                .collect();
            let name = s["name"].as_str().unwrap_or_default().to_owned();
            (index, name, setback_layout(&pad, [hx, hz], front, &vertices))
        })
        .collect()
}

// The setback report: per marked surface its run from the pad's front edge to the front line,
// its shoulders and the tool's warnings: the 3 m minimum measured from the pad (the manifest's
// error measures the paving's own reach behind the front line) and 0.75 m shoulders, which the
// editor does not check.
fn setback_report(asset: &Asset) -> Vec<Value> {
    let layouts = setback_layouts(asset);
    let mut rows: Vec<Value> = layouts
        .iter()
        .map(|(index, name, layout)| {
            let Some(layout) = *layout else {
                return json!({"surface": index, "name": name, "warnings": [
                    "no ramp: the surface does not overlap the pad across, or the lot has no frontage"]});
            };
            let run = [layout.front - layout.pad_edge[1], layout.front - layout.pad_edge[0]];
            let shoulders = [layout.paving[0] - layout.ramp[0], layout.ramp[1] - layout.paving[1]];
            let mut warnings = Vec::new();
            if layout.strip {
                warnings.push("the pad reaches the front strip in front of it (a setback of 2 m or less): the strip's straight ramp lays it, with no eased ramp and no cap".to_owned());
            }
            if run[0] < SETBACK_MIN_M - 1e-6 {
                warnings.push(format!(
                    "its run from the pad's front edge to the front line is {:.2} m, under the {SETBACK_MIN_M} m minimum (BUILD-05): leave a shorter one unmarked",
                    run[0]
                ));
            }
            for (side, width) in ["first", "second"].iter().zip(shoulders) {
                if width < SETBACK_SHOULDER_M - 1e-6 {
                    let side = side_name(asset, side);
                    warnings.push(format!(
                        "its {side} shoulder is {width:.2} m, under {SETBACK_SHOULDER_M} m: keep the paving {SETBACK_SHOULDER_M} m inside the pad's {side} side, or the cell over that edge blends paving with lawn"
                    ));
                }
            }
            json!({"surface": index, "name": name, "run_m": run, "shoulders_m": shoulders,
                "paving_across": layout.paving, "ramp_across": layout.ramp,
                "pad_edge": layout.pad_edge, "front": layout.front, "strip": layout.strip,
                "warnings": warnings})
        })
        .collect();
    // Two marked surfaces hold the one level pad within reach of the road at both: on a street
    // falling along the frontage they limit it together.
    for (a, (_, _, layout_a)) in layouts.iter().enumerate() {
        for (_, name_b, layout_b) in &layouts[a + 1..] {
            let (Some(la), Some(lb)) = (layout_a, layout_b) else { continue };
            if la.strip || lb.strip {
                continue;
            }
            let limit = street_fall_limit(la, lb);
            rows[a]["street_fall_limit"] = json!({"with": name_b, "grade": limit});
            rows[a]["warnings"].as_array_mut().unwrap().push(json!(format!(
                "with '{name_b}' it holds the level pad near the road at two places {:.1} m apart along the frontage: within the {:.0} % setback cap the street may fall at most about {:.1} % along the frontage",
                la.paving[1].max(lb.paving[1]) - la.paving[0].min(lb.paving[0]),
                crate::simulation::buildings::allocator::setback_ramp_cap() * 100.0,
                limit * 100.0
            )));
        }
    }
    rows
}

// The steepest fall along the frontage two setback surfaces allow together: each ruling across
// either paving holds the pad within `c (L - e)` of the road's height there (the setback cap's
// band, `e` the ease on a run `L`, its shortest), and the two farthest rulings lie `d` apart
// across, so the street may fall at most `(band_a + band_b) / d`. An estimate from the asset
// alone: the run is measured to the front line, not to the road's outer edge. O(1).
fn street_fall_limit(a: &SetbackLayout, b: &SetbackLayout) -> f64 {
    use crate::simulation::terrain::graded::ramp_ease_m;
    let cap = crate::simulation::buildings::allocator::setback_ramp_cap();
    let band = |l: &SetbackLayout| {
        let run = l.front - l.pad_edge[1];
        cap * (run - ramp_ease_m(run))
    };
    let apart = (a.paving[1] - b.paving[0]).abs().max((b.paving[1] - a.paving[0]).abs());
    (band(a) + band(b)) / apart.max(1e-6)
}

// A side of the setback frame named by its asset axis: `first` is the side of least `s`, the
// frame's across axis `(-f.z, f.x)` (for a +Z frontage `s` is -x, so the first side is +x).
fn side_name(asset: &Asset, side: &str) -> &'static str {
    let f = &asset.params()["frontage_forward"];
    let (fx, fz) = (f[0].as_f64().unwrap_or(0.0), f[2].as_f64().unwrap_or(1.0));
    // s = (-f.z, f.x): for a +Z frontage s is -x.
    let s = [-fz, fx];
    let first = if s[0].abs() > 0.5 {
        if s[0] > 0.0 { "-x" } else { "+x" }
    } else if s[1] > 0.0 {
        "-z"
    } else {
        "+z"
    };
    let second = match first {
        "-x" => "+x",
        "+x" => "-x",
        "-z" => "+z",
        _ => "-z",
    };
    if side == "first" { first } else { second }
}

/// The report as text: the editor's entries, then the tool's.
pub(super) fn text(report: &Value) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let list = |key: &str| report[key].as_array().cloned().unwrap_or_default();
    let _ = writeln!(out, "{}", report["asset"].as_str().unwrap_or_default());
    let issues = list("issues");
    let _ = writeln!(
        out,
        "{}",
        if issues.is_empty() {
            "Ready to export: no issues.".to_owned()
        } else {
            format!("Blocks export: {} issue(s).", issues.len())
        }
    );
    for issue in &issues {
        let _ = writeln!(out, "  issue: {}", issue["message"].as_str().unwrap_or_default());
    }
    for warning in list("warnings") {
        let _ = writeln!(out, "  warning: {}", warning["message"].as_str().unwrap_or_default());
    }
    for note in list("notes") {
        let _ = writeln!(out, "  access list: {}", note["message"].as_str().unwrap_or_default());
    }
    for explanation in list("explanations") {
        let _ = writeln!(out, "  why '{}':", explanation["name"].as_str().unwrap_or_default());
        for hit in explanation["hits"].as_array().into_iter().flatten() {
            let _ = writeln!(out, "    {}", hit.as_str().unwrap_or_default());
        }
    }
    let access = &report["access"];
    for spot in access["spots"].as_array().into_iter().flatten() {
        let _ = writeln!(
            out,
            "  spot '{}': {} route {}",
            spot["name"].as_str().unwrap_or_default(),
            spot["kind"].as_str().unwrap_or_default(),
            route_text(&spot["route"])
        );
    }
    for dock in access["docks"].as_array().into_iter().flatten() {
        let _ = writeln!(
            out,
            "  dock '{}'{}: route {}",
            dock["name"].as_str().unwrap_or_default(),
            if dock["class"] == "combination" { " (truck and trailer)" } else { "" },
            route_text(dock.get("way_in").filter(|way| way.is_array()).unwrap_or(&dock["route"]))
        );
        if let (Some(back_to), Some(way)) = (dock["back_to"].as_u64(), dock["way_out"].as_array()) {
            let (back, on) = (&way[..=back_to as usize], &way[back_to as usize..]);
            let _ = writeln!(out, "    out in reverse {}", route_text(&json!(back)));
            let _ = writeln!(out, "    then forward {}", route_text(&json!(on)));
        }
    }
    for setback in list("setback") {
        let name = setback["name"].as_str().unwrap_or_default();
        if let Some(run) = setback["run_m"].as_array() {
            let shoulders = &setback["shoulders_m"];
            let _ = writeln!(
                out,
                "  setback '{name}': run {:.2}..{:.2} m from the pad's front edge to the front line, shoulders {:.2} / {:.2} m",
                run[0].as_f64().unwrap_or(0.0),
                run[1].as_f64().unwrap_or(0.0),
                shoulders[0].as_f64().unwrap_or(0.0),
                shoulders[1].as_f64().unwrap_or(0.0)
            );
        }
        for warning in setback["warnings"].as_array().into_iter().flatten() {
            let _ = writeln!(out, "  setback '{name}' (tool rule, not an editor check): {}", warning.as_str().unwrap_or_default());
        }
    }
    if let Some(graves) = report["graves"].as_object() {
        let _ = writeln!(out, "  graves: {} in {} row(s)", graves["graves"], graves["rows"]);
    }
    if let Some(pile) = report["pile"].as_object() {
        let _ = writeln!(out, "  pile: {} stack(s) of logs", pile["stacks"]);
    }
    if let Some(lamps) = report["lamps"].as_object() {
        let _ = writeln!(out, "  lamps: {} on the lot, {} head(s) light the ground", lamps["parts"], lamps["heads"]);
    }
    doors_text(&report["doors"], &mut out);
    super::front::text(&report["front"], &mut out);
    super::foot_ways::text(report, &mut out);
    for error in list("bounds_errors") {
        let _ = writeln!(out, "  model: {}", error.as_str().unwrap_or_default());
    }
    out
}

// The doors' lines (round P13f).
fn doors_text(doors: &Value, out: &mut String) {
    use std::fmt::Write as _;
    if doors.is_null() {
        return;
    }
    let metres = |v: &Value| v.as_f64().map_or("no wall".to_owned(), |m| format!("{m:.2} m off the wall"));
    let _ = writeln!(out, "  site: {}", doors["site"].as_str().unwrap_or_default());
    let entrances = doors["entrances"].as_array().cloned().unwrap_or_default();
    let _ = writeln!(
        out,
        "  doors: {} entrance(s) for {} household(s), main '{}'",
        entrances.len(),
        doors["households"],
        doors["main"].as_str().unwrap_or("none")
    );
    for entrance in &entrances {
        let _ = writeln!(
            out,
            "  entrance '{}': {}",
            entrance["name"].as_str().unwrap_or_default(),
            metres(&entrance["wall_m"])
        );
    }
    for door in doors["service_doors"].as_array().into_iter().flatten() {
        let _ = writeln!(
            out,
            "  service door '{}': {}",
            door["name"].as_str().unwrap_or_default(),
            metres(&door["wall_m"])
        );
    }
    for door in doors["loading_doors"].as_array().into_iter().flatten() {
        let p = &door["point"];
        let _ = writeln!(
            out,
            "  loading door at ({:.2}, {:.2}), {:.2} m wide, {}{}",
            p[0].as_f64().unwrap_or(0.0),
            p[1].as_f64().unwrap_or(0.0),
            door["width_m"].as_f64().unwrap_or(0.0),
            metres(&door["wall_m"]),
            if door["stated"] == true { "" } else { " (read from a loading_bay)" }
        );
    }
}

fn route_text(route: &Value) -> String {
    let points: Vec<String> = route
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| format!("({:.2}, {:.2})", p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0)))
        .collect();
    points.join(" -> ")
}

/// A placed part with its imported bounds, for the walls and the plan.
pub(super) fn bounded_part(part: &Value, bounds: &[f32]) -> MeshPart {
    let mut placed = crate::assets::authoring::export_issues::placed_part(part);
    if bounds.len() == 6 && bounds[3] - bounds[0] >= 0.001 && bounds[5] - bounds[2] >= 0.001 {
        placed.imported_bounds = Some([[bounds[0], bounds[1], bounds[2]], [bounds[3], bounds[4], bounds[5]]]);
    }
    placed.passages = part
        .get("passages")
        .and_then(|p| serde_json::from_value(p.clone()).ok())
        .unwrap_or_default();
    placed
}
