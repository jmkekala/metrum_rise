// SPDX-License-Identifier: GPL-3.0-or-later

//! `metrum-asset plot` (`PARCEL-13` round P13f, `docs/parcels.md` sections 21.5 and 21.6): an
//! asset's generated plot on five sample parcels, through the game's own Rust. The asset is
//! registered as the game registers it (its plots made once, `AssetPlots::read`) and each sample
//! is laid out by `AssetPlots::plot_on`, the call growth's legality test and placement make (the
//! house, shop and industry recipes, `RECIPES`). Read only, but for the images.
//!
//! The samples are the kernel's test shapes (`simulation/parcels/plot/tests.rs`), sized to the
//! recipe rectangle `W x D`: a plain parcel, a corner parcel with its curb return, a curved
//! frontage, one just large enough and one much larger. Each stands on no block, so a house's
//! street's line is the least front gap (6 m) and its drive side the hash of a fixed key; on flat
//! land the first rung of the house's ladder stands. O(samples × the recipe's `plot_on`).

use super::check::exported_manifest;
use super::document::Asset;
use super::raster::{Canvas, Rgb};
use crate::assets::asset::PlotNeed;
use crate::assets::{Anchor, AnchorType, AssetEntry, AssetRegistry, SiteSurfaceMaterial};
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::place::{PlacedSite, Plot};
use crate::simulation::parcels::plot::{AssetPlots, PlotSite};
use crate::simulation::parcels::rect::RectScratch;
use crate::simulation::parcels::types::{BlockInput, Point};
use serde_json::{Value, json};

/// The block origin every sample stands at, world millimetres (the plot tests').
const ORIGIN: Point = [1_000_000, 2_000_000];
/// The free key and generation of every sample: a house's drive side is their hash.
const KEY: u64 = 0x5EED;
const GENERATION: u32 = 3;

// A rectangle `w x d` from the origin, its edge 0 the street.
fn rectangle(w: i64, d: i64) -> Vec<Point> {
    vec![[0, 0], [w, 0], [w, d], [0, d]]
}

// `v` millimetres rounded up to the whole metre.
fn metre(v: i64) -> i64 {
    (v + 999).div_euclid(1_000) * 1_000
}

/// The five sample parcels for a recipe rectangle `w x d` (millimetres): name, polygon in the
/// block's frame (counter-clockwise), and which edges are street frontage. O(1).
pub(super) fn samples(w: i64, d: i64) -> Vec<(&'static str, Vec<Point>, Vec<bool>)> {
    let street_first = |n: usize| (0..n).map(|i| i == 0).collect::<Vec<_>>();
    let side = metre(w.max(d)) + 12_000;
    let (long, deep) = (metre(w).max(30_000) + 10_000, metre(d).max(30_000) + 10_000);
    vec![
        (
            "plain",
            rectangle(metre(w) + 5_000, metre(d) + 15_000),
            street_first(4),
        ),
        // the side street along x = 0, the curb return and the front street, all frontage
        (
            "corner",
            vec![[0, 6_000], [6_000, 0], [side, 0], [side, side], [0, side]],
            vec![true, true, false, false, true],
        ),
        // a frontage bowed 1.1 m over its length, on four edges
        (
            "curved",
            vec![
                [0, 0],
                [long / 4, -800],
                [long / 2, -1_100],
                [3 * long / 4, -800],
                [long, 0],
                [long, deep],
                [0, deep],
            ],
            vec![true, true, true, true, false, false, false],
        ),
        ("just_large_enough", rectangle(w, d), street_first(4)),
        (
            "much_larger",
            rectangle(w + 40_000, d + 40_000),
            street_first(4),
        ),
    ]
}

/// Every asset of the pack folder `pack` as the editor opens it (the manifest as its export
/// writes it, each part's imported bounds read from its model), as `(pack id, manifest, asset
/// folder)` entries for a test registry: what a test grows from a pack outside the repository
/// (round P13m's pack copy). Assets in sorted folder order. O(assets × the models' read).
#[cfg(any(test, feature = "test-support"))]
pub fn pack_entries(
    pack: &std::path::Path,
) -> Result<Vec<(String, crate::assets::AssetManifest, String)>, String> {
    pack_entries_of(pack, |_| true)
}

/// [`pack_entries`] of the asset folders whose names `keep` accepts (a pack copy's buildings,
/// its props aside: the editor's export takes buildings only).
#[cfg(any(test, feature = "test-support"))]
pub fn pack_entries_of(
    pack: &std::path::Path,
    keep: impl Fn(&str) -> bool,
) -> Result<Vec<(String, crate::assets::AssetManifest, String)>, String> {
    let mut folders: Vec<_> = std::fs::read_dir(pack.join("assets"))
        .map_err(|e| format!("{}: {e}", pack.display()))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|path| path.file_name().and_then(|n| n.to_str()).is_some_and(&keep))
        .collect();
    folders.sort();
    folders
        .iter()
        .map(|folder| {
            let asset = Asset::open(folder)?;
            let manifest = exported_manifest(&asset)?;
            let id = asset.params()["pack_id"].as_str().unwrap_or_default().to_owned();
            Ok((id, manifest, folder.to_string_lossy().into_owned()))
        })
        .collect()
}

/// The asset registered as the game registers it: its manifest as the editor's export writes
/// it, each part's imported bounds from its model, its walls and plots made by `register`.
pub(super) fn registered(asset: &Asset) -> Result<AssetEntry, String> {
    let manifest = exported_manifest(asset)?;
    let pack = asset.params()["pack_id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let id = manifest.qualified_id(&pack);
    let mut registry = AssetRegistry::new();
    registry.register(&pack, manifest, asset.dir.to_string_lossy().into_owned());
    registry
        .get(&id)
        .cloned()
        .ok_or_else(|| format!("{id}: not registered"))
}

fn land_use(entry: &AssetEntry) -> Option<LandUse> {
    let building = entry.manifest.building.as_ref()?;
    LandUse::of(building.zone_type?, building.density_key().unwrap_or("low"))
}

// The plots of the recipe serving `entry` (made at its registration); `Err` with the refusal's
// words, `Ok(None)` for a land use without a recipe.
fn recipe(entry: &AssetEntry) -> Result<Option<Box<AssetPlots>>, String> {
    entry
        .plots
        .clone()
        .transpose()
        .map_err(|refusal| refusal.words().to_owned())
}

fn need_json(need: PlotNeed) -> Value {
    json!({"width_mm": need.width, "depth_mm": need.depth, "origin_mm": need.origin,
        "front": need.front})
}

fn anchor_kind(anchor: &Anchor) -> &'static str {
    match anchor.anchor_type {
        AnchorType::Entrance => "entrance",
        AnchorType::Driveway => "driveway",
        AnchorType::Parking => "parking",
        AnchorType::LoadingBay => "loading_bay",
        AnchorType::LoadingDoor => "loading_door",
        AnchorType::ServiceDoor => "service_door",
        AnchorType::Helipad => "helipad",
        AnchorType::AmbulanceBay => "ambulance_bay",
    }
}

/// A generated site as JSON, asset-local metres: its lot `R`, anchors, surfaces and ways.
pub(super) fn site_json(site: &PlotSite) -> Value {
    let anchors: Vec<Value> = (site.anchors.iter())
        .map(|a| {
            json!({"type": anchor_kind(a), "name": a.name, "position": a.position,
                "forward": a.forward, "width_m": a.width_m, "length_m": a.length_m,
                "vehicle_class": a.vehicle_class, "stand": a.backs_in().then_some("tail_in")})
        })
        .collect();
    let surfaces: Vec<Value> = (site.surfaces.iter())
        .map(|s| {
            let material = match s.material {
                SiteSurfaceMaterial::Asphalt | SiteSurfaceMaterial::LotAsphalt => "asphalt",
                SiteSurfaceMaterial::Concrete => "concrete",
                SiteSurfaceMaterial::Gravel => "gravel",
            };
            json!({"material": material, "name": s.name, "vertices": s.vertices,
                "setback": s.setback})
        })
        .collect();
    let stop_ways: Vec<Value> = (site.stop_ways.iter())
        .map(|(anchor, way)| json!({"anchor": anchor, "way": way}))
        .collect();
    json!({"lot": site.lot, "anchors": anchors, "surfaces": surfaces,
        "door_way": site.door_way, "stop_ways": stop_ways})
}

fn placed_json(placed: &PlacedSite) -> Value {
    let r = &placed.rect;
    json!({
        "rect": {"anchor": r.anchor, "dir": r.dir, "along": r.along, "across": r.across,
            "width": r.width, "depth": r.depth},
        "pose": {"origin_mm": placed.pose.origin, "facing": placed.pose.facing},
    })
}

/// The report: `{asset, land_use, recipe, refusal, need, samples: [{name, polygon,
/// front, verdict, refusal?, placed?, choice?, line?, top?, site?}]}`; polygons in the block's
/// frame from [`ORIGIN`], millimetres.
pub(super) fn report(asset: &Asset) -> Result<Value, String> {
    Ok(report_of(&asset.qualified_id(), &registered(asset)?))
}

// [`report`] of the registered `entry`, named `asset`.
fn report_of(asset: &str, entry: &AssetEntry) -> Value {
    let mut out = json!({
        "asset": asset,
        "land_use": land_use(entry).map(|u| format!("{u:?}")),
        "recipe": Value::Null,
        "refusal": Value::Null,
        "need": Value::Null,
        "samples": [],
    });
    let plots = match recipe(entry) {
        Ok(Some(plots)) => plots,
        Ok(None) => {
            out["refusal"] = json!("its land use has no recipe: it keeps its authored site");
            return out;
        }
        Err(words) => {
            out["refusal"] = json!(words);
            return out;
        }
    };
    out["recipe"] = json!(format!("{:?}", plots.recipe()).to_lowercase());
    let need = plots.need();
    out["need"] = need_json(need);
    let mut scratch = RectScratch::default();
    let streets = BlockInput::default();
    let mut rows = Vec::new();
    for (sample, polygon, front) in samples(need.width, need.depth) {
        let plot = Plot {
            origin: ORIGIN,
            polygon: &polygon,
            front: &front,
        };
        let mut row = json!({"name": sample, "polygon": polygon, "front": front});
        let found = plots
            .plot_on(&plot, &streets, KEY, GENERATION, &mut scratch)
            .and_then(|on| Some((on, plots.site(on.choice)?.clone())));
        match found {
            Some((on, site)) => {
                row["verdict"] = json!("placed");
                row["placed"] = placed_json(&on.placed);
                row["choice"] = json!(on.choice.byte());
                row["line"] = json!(on.line);
                row["top"] = json!(on.top);
                row["site"] = site_json(&site);
            }
            None => {
                row["verdict"] = json!("refused");
                row["refusal"] = json!("the recipe rectangle fits no place at the frontage");
            }
        }
        rows.push(row);
    }
    out["samples"] = json!(rows);
    out
}

/// The asset editor's plot preview (`PARCEL-13` round P13h, `docs/parcels.md` section 21.6): the
/// [`report`] of the editor document `state` (`params`, `sources`) with each part's imported
/// bounds `part_bounds` (six floats a part, as the editor's loaded meshes give them), registered
/// as the game registers it; each placed sample also carries its parcel in the asset's frame,
/// `parcel_local` (`[x, z]` metres, the polygon's order), so the editor draws the parcel around
/// the model. `Err` with the export's words when the document does not export. Read only; once
/// an edit: O(export + registration + samples × the recipe's `plot_on`).
pub(crate) fn document_report(state: Value, part_bounds: Vec<f32>) -> Result<Value, String> {
    let asset = Asset {
        dir: std::path::PathBuf::new(),
        state,
        part_bounds,
        bounds_errors: Vec::new(),
        text: String::new(),
    };
    let entry = registered(&asset)?;
    let mut out = report_of(&asset.qualified_id(), &entry);
    let frontage = entry.manifest.building_frontage_forward();
    for sample in out["samples"].as_array_mut().into_iter().flatten() {
        let pose = &sample["placed"]["pose"];
        let (Some(origin), Some(facing)) = (pair(&pose["origin_mm"]), pair(&pose["facing"])) else {
            continue;
        };
        let facing = godot::prelude::Vector2::new(facing[0] as f32, facing[1] as f32);
        let (bx, bz) =
            crate::simulation::buildings::allocator::building_local_xz_basis(facing, frontage);
        // world = origin + bx x + bz z with (bx, bz) orthonormal, so x and z are the offset's
        // projections on them; the polygon is in millimetres from the block's origin
        let local: Vec<[f64; 2]> = (sample["polygon"].as_array().into_iter().flatten())
            .filter_map(pair)
            .map(|p| {
                let d = [
                    (ORIGIN[0] as f64 + p[0] - origin[0]) / 1000.0,
                    (ORIGIN[1] as f64 + p[1] - origin[1]) / 1000.0,
                ];
                [
                    d[0] * f64::from(bx.x) + d[1] * f64::from(bx.y),
                    d[0] * f64::from(bz.x) + d[1] * f64::from(bz.y),
                ]
            })
            .collect();
        sample["parcel_local"] = json!(local);
    }
    Ok(out)
}

// A JSON pair of numbers.
fn pair(value: &Value) -> Option<[f64; 2]> {
    Some([value.get(0)?.as_f64()?, value.get(1)?.as_f64()?])
}

/// The report as text: the recipe, its rectangle, and a line a sample.
pub(super) fn text(report: &Value) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let _ = writeln!(out, "{}", report["asset"].as_str().unwrap_or_default());
    if let Some(refusal) = report["refusal"].as_str() {
        let _ = writeln!(out, "  no plot: {refusal}");
        return out;
    }
    let need = &report["need"];
    let _ = writeln!(
        out,
        "  {} recipe: R {:.3} x {:.3} m",
        report["recipe"].as_str().unwrap_or_default(),
        need["width_mm"].as_f64().unwrap_or(0.0) / 1000.0,
        need["depth_mm"].as_f64().unwrap_or(0.0) / 1000.0
    );
    for sample in report["samples"].as_array().into_iter().flatten() {
        let name = sample["name"].as_str().unwrap_or_default();
        if sample["verdict"] != "placed" {
            let why = sample["refusal"].as_str().unwrap_or_default();
            let _ = writeln!(out, "  {name}: refused, {why}");
            continue;
        }
        let anchors = sample["site"]["anchors"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let count = |kind: &str| anchors.iter().filter(|a| a["type"] == kind).count();
        let _ = writeln!(
            out,
            "  {name}: placed, choice {}, {} places, {} docks, {} surfaces",
            sample["choice"],
            count("parking"),
            count("loading_bay"),
            sample["site"]["surfaces"].as_array().map_or(0, Vec::len)
        );
    }
    out
}

const LAWN: Rgb = [196, 222, 170];
const STREET: Rgb = [150, 150, 150];
const ASPHALT: Rgb = [92, 92, 98];
const CONCRETE: Rgb = [200, 198, 190];
const PARCEL: Rgb = [30, 30, 30];
const LOT: Rgb = [40, 90, 220];
const WALL: Rgb = [150, 100, 60];
const SPOT: Rgb = [255, 255, 255];
const BAY: Rgb = [250, 210, 40];
const WAY: Rgb = [30, 110, 255];
const TEXT: Rgb = [10, 10, 10];

/// One sample's plan, top-down in the block's frame (+x right, +y down) with `scale` pixels a
/// metre: the parcel and its street edges, `R`, the building's walls, the paving, the places
/// and docks, the entrance and the ways, all from the report's site placed by its pose. `None`
/// for a refused sample. O(pixels + drawn shapes).
pub(super) fn draw(entry: &AssetEntry, sample: &Value, scale: f64) -> Option<Canvas> {
    let site = sample.get("site")?;
    let points = |value: &Value| -> Vec<[f64; 2]> {
        (value.as_array().into_iter().flatten())
            .map(|p| [p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0)])
            .collect()
    };
    // the polygon in metres from the block's origin
    let polygon: Vec<[f64; 2]> = points(&sample["polygon"])
        .iter()
        .map(|p| p.map(|v| v / 1000.0))
        .collect();
    let pose = &sample["placed"]["pose"];
    let origin = points(&json!([pose["origin_mm"]]))[0];
    let facing = points(&json!([pose["facing"]]))[0];
    let length = (facing[0] * facing[0] + facing[1] * facing[1])
        .sqrt()
        .max(1e-9);
    let facing =
        godot::prelude::Vector2::new((facing[0] / length) as f32, (facing[1] / length) as f32);
    let (bx, bz) = crate::simulation::buildings::allocator::building_local_xz_basis(
        facing,
        entry.manifest.building_frontage_forward(),
    );
    let block = [ORIGIN[0] as f64 / 1000.0, ORIGIN[1] as f64 / 1000.0];
    let centre = [origin[0] / 1000.0 - block[0], origin[1] / 1000.0 - block[1]];
    // asset-local metres to the block's frame
    let place = |p: [f64; 2]| {
        [
            centre[0] + f64::from(bx.x) * p[0] + f64::from(bz.x) * p[1],
            centre[1] + f64::from(bx.y) * p[0] + f64::from(bz.y) * p[1],
        ]
    };
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in &polygon {
        for c in 0..2 {
            lo[c] = lo[c].min(p[c] - 10.0);
            hi[c] = hi[c].max(p[c] + 4.0);
        }
    }
    let width = ((hi[0] - lo[0]) * scale).ceil().max(320.0) as usize;
    let height = ((hi[1] - lo[1]) * scale).ceil() as usize + 40;
    let mut c = Canvas::new(width, height, LAWN);
    let px = |p: [f64; 2]| [(p[0] - lo[0]) * scale, (p[1] - lo[1]) * scale + 40.0];
    let local = |v: &Value| {
        points(v)
            .into_iter()
            .map(|p| px(place(p)))
            .collect::<Vec<_>>()
    };
    let front = sample["front"].as_array().cloned().unwrap_or_default();
    for (i, edge) in front.iter().enumerate() {
        if edge == true {
            let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
            c.line(px(a), px(b), STREET, 6.0, 0.0);
        }
    }
    c.outline(
        &polygon.iter().map(|&p| px(p)).collect::<Vec<_>>(),
        PARCEL,
        2.0,
        0.0,
    );
    for surface in site["surfaces"].as_array().into_iter().flatten() {
        let colour = if surface["material"] == "asphalt" {
            ASPHALT
        } else {
            CONCRETE
        };
        c.fill(&local(&surface["vertices"]), colour, 0.9);
    }
    if let Some(walls) = entry.walls.as_ref() {
        for wall in walls.yard() {
            let wall: Vec<[f64; 2]> = wall.iter().map(|p| px(place(p.map(f64::from)))).collect();
            c.fill(&wall, WALL, 0.8);
        }
    }
    let lot = points(&site["lot"]);
    if let [a, b] = lot[..] {
        let corners =
            [[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]].map(|p| px(place(p)));
        c.outline(&corners, LOT, 2.0, 6.0);
    }
    for anchor in site["anchors"].as_array().into_iter().flatten() {
        let p = [
            anchor["position"][0].as_f64().unwrap_or(0.0),
            anchor["position"][2].as_f64().unwrap_or(0.0),
        ];
        let f = [
            anchor["forward"][0].as_f64().unwrap_or(0.0),
            anchor["forward"][2].as_f64().unwrap_or(0.0),
        ];
        let (w, l) = (
            anchor["width_m"].as_f64().unwrap_or(1.0),
            anchor["length_m"].as_f64().unwrap_or(1.0),
        );
        let colour = match anchor["type"].as_str() {
            Some("parking") => SPOT,
            Some("loading_bay") => BAY,
            Some("driveway") => WAY,
            _ => TEXT,
        };
        let s = [-f[1] * w * 0.5, f[0] * w * 0.5];
        let rect = [
            [p[0] - s[0], p[1] - s[1]],
            [p[0] + s[0], p[1] + s[1]],
            [p[0] + s[0] + f[0] * l, p[1] + s[1] + f[1] * l],
            [p[0] - s[0] + f[0] * l, p[1] - s[1] + f[1] * l],
        ];
        c.outline(&rect.map(|q| px(place(q))), colour, 2.0, 0.0);
    }
    c.polyline(&local(&site["door_way"]), WAY, 2.0, 0.0);
    for way in site["stop_ways"].as_array().into_iter().flatten() {
        c.polyline(&local(&way["way"]), WAY, 1.0, 4.0);
    }
    c.text(
        [6.0, 6.0],
        &format!(
            "{} {}",
            entry.manifest.asset_id,
            sample["name"].as_str().unwrap_or_default()
        ),
        TEXT,
        2,
    );
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn doors_asset(id: &str) -> Asset {
        Asset::open(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../godot/tests/mods/kuopio-doors/assets")
                .join(id),
        )
        .unwrap()
    }

    // Whether the checkout holds the LFS models (the tool reads each part's bounds from them).
    fn models(asset: &Asset) -> bool {
        asset.bounds_errors.is_empty()
    }

    /// Bar P13f-4: the tool's plot on each sample is the game's (`AssetPlots::plot_on` on the
    /// same polygon, the site of its choice) for a house, a shop with a loading door and one
    /// without, a factory and a row house (round P13r2); one millimetre less than `R` is
    /// refused.
    #[test]
    fn the_plot_on_each_sample_is_the_games() {
        for (id, kind, docks) in [
            ("building.residential.house_1", "house", 0),
            ("building.commercial.grocery_store_1", "shop", 1),
            ("building.commercial.pharmacy_1", "shop", 0),
            ("building.industrial.machinery_factory_1", "industry", 1),
            ("building.residential.rowhouse_1", "row", 0),
        ] {
            let asset = doors_asset(id);
            if !models(&asset) {
                eprintln!("{id}: no LFS models in this checkout");
                continue;
            }
            let report = report(&asset).unwrap();
            assert_eq!(report["recipe"], kind, "{id}: {report:#}");
            let entry = registered(&asset).unwrap();
            let need = &report["need"];
            let polygons = samples(
                need["width_mm"].as_i64().unwrap(),
                need["depth_mm"].as_i64().unwrap(),
            );
            let rows = report["samples"].as_array().unwrap();
            assert_eq!(rows.len(), 5);
            for ((name, polygon, front), row) in polygons.iter().zip(rows) {
                let plot = Plot {
                    origin: ORIGIN,
                    polygon,
                    front,
                };
                let mut scratch = RectScratch::default();
                let plots = entry.plots.as_ref().unwrap().as_ref().unwrap();
                let on = plots
                    .plot_on(&plot, &BlockInput::default(), KEY, GENERATION, &mut scratch)
                    .unwrap();
                let (placed, site) = (on.placed, plots.site(on.choice).unwrap().clone());
                assert_eq!(row["verdict"], "placed", "{id} {name}");
                assert_eq!(row["placed"], placed_json(&placed), "{id} {name}");
                assert_eq!(row["site"], site_json(&site), "{id} {name}");
                let bays = (site.anchors.iter())
                    .filter(|a| a.anchor_type == AnchorType::LoadingBay)
                    .count();
                assert_eq!(bays, docks, "{id} {name}");
            }
            // one millimetre less than R refuses, in plain words
            let w = need["width_mm"].as_i64().unwrap();
            let d = need["depth_mm"].as_i64().unwrap();
            let (polygon, front) = (rectangle(w - 1, d), vec![true, false, false, false]);
            let plot = Plot {
                origin: ORIGIN,
                polygon: &polygon,
                front: &front,
            };
            let mut scratch = RectScratch::default();
            let plots = entry.plots.as_ref().unwrap().as_ref().unwrap();
            let refused = plots
                .plot_on(&plot, &BlockInput::default(), KEY, GENERATION, &mut scratch)
                .is_none();
            assert!(refused, "{id}: one millimetre less than R");
        }
    }

    /// Bar P13h-2: the editor's preview (`document_report`, from the editor document and its
    /// parts' imported bounds) on each sample is the game's: `AssetPlots::plot_on` of the asset
    /// as the game registers it (the doors pack's entries with the frozen models' bounds), for a
    /// house, a shop with a loading door and one without, and both factories; the row house's
    /// plot once its recipe has landed, else its words.
    #[test]
    fn the_editors_preview_is_the_games() {
        use crate::assets::asset_export::manifest_document;
        use crate::assets::test_pack::{DOORS_PACK, doors_entries};
        for (pack, manifest, _) in doors_entries().unwrap() {
            let id = manifest.asset_id.clone();
            let bounds: Vec<f32> = (manifest.mesh_parts.iter())
                .flat_map(|part| {
                    let [lo, hi] = part.imported_bounds.unwrap();
                    [lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]]
                })
                .collect();
            let mut params = manifest_document(DOORS_PACK, &manifest);
            (params["pack_name"], params["pack_author"]) = (json!(DOORS_PACK), json!(""));
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../godot/tests/mods/kuopio-doors/assets")
                .join(&id);
            let colours = crate::assets::authoring::colours::exported_sources(&params, &dir).unwrap();
            let state = json!({"params": params, "sources": [], "colour_sources": colours});
            let report = document_report(state, bounds).unwrap();
            let qualified = manifest.qualified_id(&pack);
            let mut registry = AssetRegistry::new();
            registry.register(&pack, manifest, String::new());
            let entry = registry.get(&qualified).unwrap();
            let Some(Ok(plots)) = entry.plots.as_ref() else {
                assert!(report["refusal"].is_string(), "{id}: {report:#}");
                assert!(report["samples"].as_array().unwrap().is_empty(), "{id}");
                continue;
            };
            let need = plots.need();
            let rows = report["samples"].as_array().unwrap();
            assert_eq!(rows.len(), 5, "{id}");
            for ((name, polygon, front), row) in samples(need.width, need.depth).iter().zip(rows) {
                let plot = Plot {
                    origin: ORIGIN,
                    polygon,
                    front,
                };
                let mut scratch = RectScratch::default();
                let on = plots
                    .plot_on(&plot, &BlockInput::default(), KEY, GENERATION, &mut scratch)
                    .unwrap();
                assert_eq!(row["placed"], placed_json(&on.placed), "{id} {name}");
                assert_eq!(row["choice"], json!(on.choice.byte()), "{id} {name}");
                assert_eq!(row["site"], site_json(plots.site(on.choice).unwrap()), "{id} {name}");
                assert_eq!(
                    row["parcel_local"].as_array().map(Vec::len),
                    Some(polygon.len()),
                    "{id} {name}"
                );
            }
        }
    }
}
