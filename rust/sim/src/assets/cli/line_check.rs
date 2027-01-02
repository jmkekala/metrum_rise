// SPDX-License-Identifier: GPL-3.0-or-later

//! `check` of a line piece (`PARCEL-13` round P13v, `docs/parcels.md` section 21.5): a prop
//! with `[prop.line]` has no site for the editor's Validate & export to read, so its check is the
//! line contract's: the manifest valid, its model's bounds against its pitch (a bay's X extent
//! is its pitch at scale 1, a post's plan extent its diameter, a gate's leaf reaches its park
//! end), and its family read from the pack's other line pieces (`family_issues`: a bay without
//! a post or a half, a scale range that cannot close every length). O(the pack's manifests +
//! one model read).
//!
//! A yard prop (`[prop.yard]`, round P13x, section 21.33) is checked here too: its manifest valid
//! (an invalid block blocks with the manifest's own message, never falling to the site check),
//! and its LOD0 model's bounds against its `bounding_size_m`, its footprint and its lamp's heads
//! (`PARCEL-94`). O(one model read). So are a grave row (`[prop.grave_row]`, `PARCEL-98`) and a log
//! stack (`[prop.log_stack]`, `ECON-82`): the bounds, and the model inside its cell. A prop with none
//! of these blocks has its bounds checked alone.

use crate::assets::{AssetManifest, GateHand, LineRole, family_issues};
use serde_json::{Value, json};
use std::path::Path;

// How far a model's bounds may differ from the stated lengths, metres (the facts' rounding).
const BOUNDS_TOLERANCE_M: f32 = 0.005;

/// Whether the manifest in `dir` states a line piece; read errors fall to the ordinary check.
pub(super) fn is_line_piece(dir: &Path) -> bool {
    (std::fs::read_to_string(dir.join("asset.toml")).ok())
        .and_then(|text| text.parse::<AssetManifest>().ok())
        .is_some_and(|m| m.prop_line().is_some())
}

/// Whether the manifest in `dir` holds a `[prop]` table, valid or not, that is no line piece's: a
/// `[prop.yard]` (round P13x), a `[prop.grave_row]` (`PARCEL-98`), a `[prop.log_stack]` (`ECON-82`)
/// or a plain prop. None has a site for the ordinary check to read.
pub(super) fn is_lot_prop(dir: &Path) -> bool {
    (std::fs::read_to_string(dir.join("asset.toml")).ok())
        .and_then(|text| text.parse::<toml::Table>().ok())
        .and_then(|t| t.get("prop").cloned())
        .is_some_and(|prop| prop.get("line").is_none())
}

/// The yard prop's, grave row's, log stack's or plain prop's report in `check`'s shape (round P13x, `PARCEL-98`):
/// `verdict`, `issues`, `warnings`. An invalid manifest blocks with its error; else LOD0's plan and height are its
/// `bounding_size_m` and its footprint lies inside LOD0's plan (a grave row: the model lies in its
/// cell about its pivot), to the facts' rounding.
pub(super) fn yard_report(dir: &Path) -> Result<Value, String> {
    let file = dir.join("asset.toml");
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let manifest: AssetManifest = match text.parse() {
        Ok(manifest) => manifest,
        Err(e) => {
            return Ok(json!({"asset": name, "verdict": "blocked", "issues": [e.to_string()], "warnings": []}));
        }
    };
    let (yard, row) = (manifest.prop_yard(), manifest.prop_grave_row());
    let stack = manifest.prop_log_stack();
    // the cell and the pivot of a model that fills a bed
    let cell = (row.map(|row| (row.cell_m, row.pivot_m)))
        .or(stack.map(|stack| (stack.cell_m, stack.pivot_m)));
    let Some(prop) = manifest.prop.as_ref().filter(|prop| prop.line.is_none()) else {
        return Err("not a prop, or a line piece".into());
    };
    let mut issues: Vec<String> = Vec::new();
    match manifest.lods.first() {
        None => issues.push("no LOD file".into()),
        Some(lod) => match crate::assets::authoring::glb_bounds::glb_bounds(&dir.join(&lod.file)) {
            Err(e) => issues.push(format!("{}: {e}", lod.file)),
            Ok([min, max]) => {
                let off = |a: f32, b: f32| (a - b).abs() > BOUNDS_TOLERANCE_M;
                let size = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
                if (0..3).any(|i| off(size[i], prop.bounding_size_m[i])) {
                    issues.push(format!(
                        "the model is {:.3} by {:.3} by {:.3} m; its bounding_size_m is {:?}",
                        size[0], size[1], size[2], prop.bounding_size_m
                    ));
                }
                let t = BOUNDS_TOLERANCE_M;
                if let Some((cell_m, pivot_m)) = cell
                    && [(0, 0), (1, 2)].iter().any(|&(i, axis)| {
                        let half = cell_m[i] / 2.0 + t;
                        pivot_m[i] + min[axis] < -half || pivot_m[i] + max[axis] > half
                    })
                {
                    issues.push("the model reaches past its cell_m about its pivot_m".into());
                }
                if (yard.iter().flat_map(|yard| &yard.footprint)).any(|p| {
                    p[0] < min[0] - t || p[0] > max[0] + t || p[1] < min[2] - t || p[1] > max[2] + t
                }) {
                    issues.push("the footprint reaches past the model's plan".into());
                }
                if (yard.iter().filter_map(|yard| yard.lamp)).any(|lamp| !lamp.within(min, max, t)) {
                    issues.push("a lamp head stands outside the model's bounds".into());
                }
            }
        },
    }
    let verdict = if issues.is_empty() { "ready" } else { "blocked" };
    Ok(json!({
        "asset": name,
        "verdict": verdict,
        "issues": issues,
        "warnings": [],
        "yard": yard.map(|yard| json!({"front": yard.front, "variants": yard.variants, "cutout": yard.cutout.as_ref().map(|c| c.file.clone()),
            "lamp_heads": yard.lamp.map(|lamp| lamp.heads().collect::<Vec<_>>())})),
        "grave_row": row.map(|row| json!({"graves": row.graves, "cell_m": row.cell_m, "pivot_m": row.pivot_m, "variants": row.variants})),
        "log_stack": stack.map(|stack| json!({"fill": stack.fill, "cell_m": stack.cell_m, "pivot_m": stack.pivot_m, "variants": stack.variants})),
    }))
}

/// The line piece's report in `check`'s shape: `verdict`, `issues`, `warnings`, `family`.
pub(super) fn report(dir: &Path) -> Result<Value, String> {
    let file = dir.join("asset.toml");
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let manifest: AssetManifest = text
        .parse()
        .map_err(|e| format!("{}: {e}", file.display()))?;
    let line = manifest.prop_line().ok_or("not a line piece")?;
    let mut issues: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    match manifest.lods.first() {
        None => issues.push("no LOD file".into()),
        Some(lod) => match crate::assets::authoring::glb_bounds::glb_bounds(&dir.join(&lod.file)) {
            Err(e) => issues.push(format!("{}: {e}", lod.file)),
            Ok([min, max]) => {
                let off = |a: f32, b: f32| (a - b).abs() > BOUNDS_TOLERANCE_M;
                let width = max[0] - min[0];
                match line.role {
                    LineRole::Bay if off(width, line.pitch_m) => issues.push(format!(
                        "the model is {width:.3} m along X; its pitch_m is {}",
                        line.pitch_m
                    )),
                    LineRole::Post
                        if off(width, line.post_diameter_m)
                            || off(max[2] - min[2], line.post_diameter_m) =>
                    {
                        issues.push(format!(
                            "the post's plan is {width:.3} by {:.3} m; its diameter {}",
                            max[2] - min[2],
                            line.post_diameter_m
                        ))
                    }
                    LineRole::Gate => {
                        let gate = line.gate.as_ref().ok_or("a gate without its block")?;
                        let reach = match gate.hand {
                            GateHand::Right => max[0],
                            GateHand::Left => -min[0],
                        };
                        if off(reach, gate.park_m) {
                            issues.push(format!(
                                "the leaf reaches {reach:.3} m from its edge; park_m is {}",
                                gate.park_m
                            ));
                        }
                    }
                    _ => {}
                }
            }
        },
    }
    // the family: every line piece of the pack with this one's family name
    let assets = dir.parent().ok_or("not inside a pack's assets folder")?;
    let pack_id = (assets.parent())
        .and_then(|pack| std::fs::read_to_string(pack.join("pack.toml")).ok())
        .and_then(|text| crate::assets::PackManifest::from_str(&text).ok())
        .map(|pack| pack.pack_id)
        .unwrap_or_default();
    let mut members: Vec<(String, AssetManifest)> = Vec::new();
    let mut entries: Vec<_> = std::fs::read_dir(assets)
        .map_err(|e| format!("{}: {e}", assets.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    for path in entries {
        let Some(other) = (std::fs::read_to_string(path.join("asset.toml")).ok())
            .and_then(|text| text.parse::<AssetManifest>().ok())
        else {
            continue;
        };
        if other.prop_line().is_some_and(|l| l.family == line.family) {
            members.push((other.qualified_id(&pack_id), other));
        }
    }
    let refs: Vec<(&str, &AssetManifest)> =
        members.iter().map(|(id, m)| (id.as_str(), m)).collect();
    issues.extend(family_issues(&refs));
    let family = crate::assets::family_of(&refs);
    if let Some(family) = &family {
        let u = family.pitch_mm / 2;
        let [lo, hi] = family.scale_permille;
        // what the family cannot close with one scale: under one half bay at its least, and
        // between one half bay at its greatest and two at their least
        warnings.push(format!(
            "pieces under {} mm and from {} to {} mm stand open between their posts unless they \
             join a neighbour in line",
            u * lo / 1000,
            u * hi / 1000,
            2 * u * lo / 1000
        ));
    }
    let verdict = if issues.is_empty() {
        "ready"
    } else {
        "blocked"
    };
    Ok(json!({
        "asset": manifest.qualified_id(&pack_id),
        "verdict": verdict,
        "issues": issues,
        "warnings": warnings,
        "family": family.map(|f| json!({
            "name": f.family, "bay": f.bay, "half": f.half, "post": f.post,
            "gates": f.gates.iter().map(|g| json!({"opening_mm": g.0, "hand": format!("{:?}", g.1), "park_mm": g.2, "asset": g.3})).collect::<Vec<_>>(),
        })),
        "cutout": line.cutout.as_ref().map(|c| json!({"file": c.file, "alpha_cutoff": c.alpha_cutoff, "coverage": c.coverage})),
    }))
}

/// The report as text: the asset, the verdict line, the issues and the warnings.
pub(super) fn text(report: &Value) -> String {
    let mut out = format!("{}\n", report["asset"].as_str().unwrap_or_default());
    let list = |key: &str| report[key].as_array().cloned().unwrap_or_default();
    if report["verdict"] == "ready" {
        out.push_str("Ready to export: no issues.\n");
    }
    for issue in list("issues") {
        out.push_str(&format!(
            "  issue: {}\n",
            issue.as_str().unwrap_or_default()
        ));
    }
    for warning in list("warnings") {
        out.push_str(&format!(
            "  note: {}\n",
            warning.as_str().unwrap_or_default()
        ));
    }
    out
}
