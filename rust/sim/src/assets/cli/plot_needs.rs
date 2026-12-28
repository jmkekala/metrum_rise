// SPDX-License-Identifier: GPL-3.0-or-later

//! `metrum-asset plot-needs` (`PARCEL-07` part 1, `docs/parcels.md` section 5): every zoned
//! building asset of a pack with its land use, its cell lot and its plot need, then per profile
//! the building rectangle and grain computed from the assets beside the values in force.
//!
//! Read only: the command scans manifests and writes nothing, so it may be pointed at a pack copy
//! or at the repository's frozen test pack. The need is the cell lot; each part's LOD0 bounds are
//! read from its model only for the recipe's rectangle (`PARCEL-13` round P13f), which is null
//! for a land use without a recipe and a refusal where the models cannot be read.

use crate::assets::asset::PlotNeed;
use crate::assets::authoring::glb_bounds::glb_bounds;
use crate::assets::scanner::{scan_pack, scan_pack_dir};
use crate::assets::AssetRegistry;
use crate::simulation::parcels::land_use::{AssetProfile, LandUse, profiles_from_assets};
use crate::simulation::parcels::types::{Profile, SplitMethod};
use serde_json::{Value, json};
use std::path::Path;

/// The report on the pack folder or folder of packs `path`: `{assets, profiles, warnings}`.
/// `O(a)` for its `a` assets, plus the registry's own registration of each.
pub(super) fn report(path: &Path) -> Result<Value, String> {
    let mut warnings = Vec::new();
    let packs = if path.join("pack.toml").is_file() {
        scan_pack(path, &mut warnings).into_iter().collect()
    } else {
        let scan = scan_pack_dir(path);
        warnings.extend(scan.warnings);
        scan.packs
    };
    if packs.is_empty() {
        return Err(format!("no pack in '{}'", path.display()));
    }
    let mut registry = AssetRegistry::new();
    // The same assets with each part's LOD0 bounds read from its model, so `register` makes the
    // recipes' plots (`PARCEL-13` round P13f): the recipe rectangles, beside the cell lots.
    let mut bounded = AssetRegistry::new();
    for pack in packs {
        for (manifest, dir) in pack.assets {
            let mut with_bounds = manifest.clone();
            for part in &mut with_bounds.mesh_parts {
                part.imported_bounds = (part.lods.first())
                    .and_then(|lod| glb_bounds(&Path::new(&dir).join(&lod.file)).ok());
            }
            bounded.register(&pack.pack.pack_id, with_bounds, dir.clone());
            registry.register(&pack.pack.pack_id, manifest, dir);
        }
    }
    let mut assets = Vec::new();
    for use_ in LandUse::ALL {
        for id in registry.buildings_for_zone_density(use_.zone(), use_.density().as_str()) {
            let Some(entry) = registry.get(id) else { continue };
            let Some(building) = entry.manifest.building.as_ref() else { continue };
            assets.push(json!({
                "asset": id,
                "land_use": format!("{:?} {}", use_.zone(), use_.density().as_str()).to_lowercase(),
                "lot_cells": [building.lot_width_cells, building.lot_depth_cells],
                "need": entry.plot_need().map(need_json),
                "profile": use_.profile().name(),
                "recipe": recipe_json(bounded.get(id)),
            }));
        }
    }
    let profiles: Vec<Value> = profiles_from_assets(&registry).iter().map(profile_json).collect();
    Ok(json!({"assets": assets, "profiles": profiles, "warnings": warnings}))
}

// The recipe's rectangle `R` of an asset with its models' bounds: `{recipe, rect_mm}`, or
// `{recipe, refusal}` in plain words; null for a land use without a recipe.
fn recipe_json(entry: Option<&crate::assets::AssetEntry>) -> Value {
    match entry.and_then(|entry| entry.plots.as_ref()) {
        None => Value::Null,
        Some(Ok(plots)) => {
            let need = plots.need();
            json!({"recipe": format!("{:?}", plots.recipe()).to_lowercase(),
                "rect_mm": [need.width, need.depth]})
        }
        Some(Err(refusal)) => json!({"refusal": refusal.words()}),
    }
}

fn need_json(need: PlotNeed) -> Value {
    json!({
        "width_mm": need.width,
        "depth_mm": need.depth,
        "origin_mm": need.origin,
        "front": need.front,
    })
}

// A profile's rectangle and grain in millimetres and square metres; the strips have no grain of
// their own (their re-cut limit).
fn values(profile: &Profile) -> Value {
    json!({
        "rect_mm": [profile.rect_width, profile.rect_depth],
        "grain_m2": (profile.method == SplitMethod::BoxSplit)
            .then_some(profile.greatest_area / 1_000_000),
    })
}

fn profile_json(p: &AssetProfile) -> Value {
    json!({
        "profile": p.name.name(),
        "method": format!("{:?}", p.profile.method).to_lowercase(),
        "land_uses": p.name.land_uses()
            .map(|u| format!("{:?} {}", u.zone(), u.density().as_str()).to_lowercase())
            .collect::<Vec<_>>(),
        "assets": p.assets,
        "smallest": p.smallest.as_ref().map(|s| s.asset.clone()),
        "from_assets": values(&p.profile),
        "in_force": values(&p.name.in_force()),
    })
}

// Metres with three decimals from whole millimetres.
fn metres(mm: i64) -> String {
    format!("{}.{:03}", mm / 1000, (mm % 1000).abs())
}

/// The report as text: a line per asset, then a line per profile.
pub(super) fn text(report: &Value) -> String {
    let mut out = String::new();
    let mm = |v: &Value| metres(v.as_i64().unwrap_or_default());
    for a in report["assets"].as_array().into_iter().flatten() {
        let need = &a["need"];
        let need = if need.is_null() {
            "no need (frontage not cardinal)".to_owned()
        } else {
            format!(
                "need {} x {} m, origin {}, {} m, front {}",
                mm(&need["width_mm"]),
                mm(&need["depth_mm"]),
                mm(&need["origin_mm"][0]),
                mm(&need["origin_mm"][1]),
                need["front"]
            )
        };
        let recipe = &a["recipe"];
        let recipe = if let Some(rect) = recipe["rect_mm"].as_array() {
            format!(
                "  {} recipe R {} x {} m",
                recipe["recipe"].as_str().unwrap_or_default(),
                mm(&rect[0]),
                mm(&rect[1])
            )
        } else if let Some(refusal) = recipe["refusal"].as_str() {
            format!("  recipe refuses: {refusal}")
        } else {
            String::new()
        };
        out.push_str(&format!(
            "{}  {}  lot {} x {} cells  {need}  -> {}{recipe}\n",
            a["asset"].as_str().unwrap_or_default(),
            a["land_use"].as_str().unwrap_or_default(),
            a["lot_cells"][0],
            a["lot_cells"][1],
            a["profile"].as_str().unwrap_or_default(),
        ));
    }
    let shown = |v: &Value| {
        let grain = v["grain_m2"].as_i64().map_or(String::new(), |g| format!(", grain {g} m2"));
        format!("{} x {} m{grain}", mm(&v["rect_mm"][0]), mm(&v["rect_mm"][1]))
    };
    for p in report["profiles"].as_array().into_iter().flatten() {
        let from = match p["smallest"].as_str() {
            Some(asset) => format!("{} (smallest: {asset})", shown(&p["from_assets"])),
            None => "placeholder (no asset)".to_owned(),
        };
        out.push_str(&format!(
            "profile {} ({}, {} assets): from assets {from}; in force {}\n",
            p["profile"].as_str().unwrap_or_default(),
            p["method"].as_str().unwrap_or_default(),
            p["assets"],
            shown(&p["in_force"]),
        ));
    }
    for w in report["warnings"].as_array().into_iter().flatten() {
        out.push_str(&format!("warning: {}\n", w.as_str().unwrap_or_default()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // The repository's frozen Kuopio test pack, read in place: the command writes nothing.
    #[test]
    fn the_frozen_packs_needs_are_its_cell_lots_and_its_profiles_follow() {
        let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../godot/tests/mods/kuopio-test");
        let report = report(&pack).expect("the frozen pack reads");
        let assets = report["assets"].as_array().unwrap();
        assert!(!assets.is_empty());
        for a in assets {
            let cells = [&a["lot_cells"][0], &a["lot_cells"][1]].map(|v| v.as_i64().unwrap());
            let need = &a["need"];
            assert_eq!(need["width_mm"].as_i64(), Some(cells[0] * 10_000), "{a}");
            assert_eq!(need["depth_mm"].as_i64(), Some(cells[1] * 10_000), "{a}");
            assert_eq!(need["origin_mm"], json!([cells[0] * 5_000, cells[1] * 5_000]), "{a}");
            assert_eq!(need["front"], json!([0, 1]), "{a}");
        }
        let houses = &report["profiles"][0];
        assert_eq!(houses["profile"], "houses");
        assert_eq!(houses["from_assets"]["rect_mm"], json!([20_000, 20_000]));
        let h = Profile::HOUSES;
        assert_eq!(houses["in_force"]["rect_mm"], json!([h.rect_width, h.rect_depth]));
        assert!(text(&report).lines().count() > assets.len());
        // Round P13f: the recipe rectangles where the LFS models are checked out (house_1's of
        // section 21.10, 17.701 by 23.080 m); none for a land use without a recipe (no spawning
        // kind of the frozen pack since round P13r2).
        let row = |id: &str| assets.iter().find(|a| a["asset"] == id).unwrap()["recipe"].clone();
        if !row("kuopio-test:building.residential.house_1")["rect_mm"].is_null() {
            assert_eq!(row("kuopio-test:building.residential.house_1")["rect_mm"], json!([17_701, 23_080]));
        }
        // round P13r2: the row house's (21.4a's table, 40.781 by 29.626 m)
        if !row("kuopio-test:building.residential.rowhouse_1")["rect_mm"].is_null() {
            assert_eq!(
                row("kuopio-test:building.residential.rowhouse_1")["rect_mm"],
                json!([40_781, 29_626])
            );
        }
    }
}
