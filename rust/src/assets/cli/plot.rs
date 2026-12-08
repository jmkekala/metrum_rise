// SPDX-License-Identifier: GPL-3.0-or-later

//! `metrum-asset plot` (`PARCEL-13` round P13f, `docs/parcels.md` sections 21.5 and 21.6): an
//! asset's generated plot on five sample parcels, through the game's own Rust. The asset is
//! registered as the game registers it (its plots made once, `AssetPlots::read`) and each sample
//! is laid out by `AssetPlots::plot_on`, the call growth's legality test and placement make; an
//! industrial-low asset, whose land use has no row of `RECIPES` yet, by the industry recipe's
//! own entry (`plot_industry_on`), said so in the report. Read only, but for the images.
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
use crate::simulation::parcels::plot::industry::{
    IndustryInputs, IndustryLayout, IndustryRefusal, plot_industry_on,
};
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

// The recipe that lays out `entry` and its plots or why it refuses, for the report.
enum Recipe {
    Game(Box<AssetPlots>),
    Industry(Box<IndustryInputs>),
}

// The industry recipe's refusal in plain words (`IndustryRefusal`'s documentation).
fn industry_words(refusal: IndustryRefusal) -> &'static str {
    match refusal {
        IndustryRefusal::NotAFactory => "not a building with a frontage on an axis",
        IndustryRefusal::NoBox => "no model box to place",
        IndustryRefusal::NoDoor => "no single main entrance",
        IndustryRefusal::SideDoor => "the main entrance does not open on the front face",
        IndustryRefusal::LoadingDoor => "a loading door the recipe does not serve",
        IndustryRefusal::BackDoor => "a loading door on the back face",
        IndustryRefusal::Court => "the court is wider than the building with an apron on each side",
        IndustryRefusal::Workers => "no workers, or more than 255",
        IndustryRefusal::NoFit => "the recipe rectangle fits no place at the frontage",
        IndustryRefusal::NoWalk => "the walk from the door crosses a wall",
    }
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

// The recipe serving `entry`: the game's (`AssetPlots`), else on industrial-low land the industry
// recipe's own entry; `Err` with the refusal's words, `Ok(None)` for no recipe at all.
fn recipe(entry: &AssetEntry) -> Result<Option<(String, Recipe)>, String> {
    if let Some(plots) = entry.plots.clone() {
        let plots = plots.map_err(|refusal| refusal.words().to_owned())?;
        return Ok(Some((
            format!("{:?}", plots.recipe()).to_lowercase(),
            Recipe::Game(plots),
        )));
    }
    if land_use(entry) != Some(LandUse::IndustrialLow) {
        return Ok(None);
    }
    let catalog = crate::simulation::economy::definitions::load_runtime_economy_catalog()?;
    let workers = crate::simulation::buildings::allocator::BuildingAllocator::worker_capacity_of(
        Some(entry),
        &catalog,
    );
    let inputs = IndustryInputs::read(entry, workers.unwrap_or(0))
        .map_err(|refusal| industry_words(refusal).to_owned())?;
    Ok(Some((
        "industry".to_owned(),
        Recipe::Industry(Box::new(inputs)),
    )))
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
                SiteSurfaceMaterial::Asphalt => "asphalt",
                SiteSurfaceMaterial::Concrete => "concrete",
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

/// The report: `{asset, land_use, recipe, in_game, refusal, need, samples: [{name, polygon,
/// front, verdict, refusal?, placed?, choice?, line?, top?, site?}]}`; polygons in the block's
/// frame from [`ORIGIN`], millimetres.
pub(super) fn report(asset: &Asset) -> Result<Value, String> {
    let entry = registered(asset)?;
    let mut out = json!({
        "asset": asset.qualified_id(),
        "land_use": land_use(&entry).map(|u| format!("{u:?}")),
        "recipe": Value::Null,
        "in_game": false,
        "refusal": Value::Null,
        "need": Value::Null,
        "samples": [],
    });
    let (name, recipe) = match recipe(&entry) {
        Ok(Some(found)) => found,
        Ok(None) => {
            out["refusal"] = json!("its land use has no recipe: it keeps its authored site");
            return Ok(out);
        }
        Err(words) => {
            out["refusal"] = json!(words);
            return Ok(out);
        }
    };
    out["recipe"] = json!(name);
    out["in_game"] = json!(matches!(recipe, Recipe::Game(_)));
    let need = match &recipe {
        Recipe::Game(plots) => plots.need(),
        Recipe::Industry(inputs) => IndustryLayout::make(inputs).need(),
    };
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
        let found = match &recipe {
            Recipe::Game(plots) => plots
                .plot_on(&plot, &streets, KEY, GENERATION, &mut scratch)
                .and_then(|on| Some((on, plots.site(on.choice)?.clone()))),
            Recipe::Industry(inputs) => {
                plot_industry_on(&plot, inputs, &mut scratch)
                    .ok()
                    .map(|land| {
                        let on = crate::simulation::parcels::plot::PlotOn {
                            placed: land.placed,
                            choice: crate::simulation::parcels::plot::PlotChoice::NONE,
                            line: 0,
                            top: 0,
                        };
                        (on, land.layout.to_site(inputs))
                    })
            }
        };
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
    Ok(out)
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
        "  {} recipe{}: R {:.3} x {:.3} m",
        report["recipe"].as_str().unwrap_or_default(),
        if report["in_game"] == true {
            ""
        } else {
            " (not yet in the game's RECIPES)"
        },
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
                .join("../godot/tests/mods/kuopio-doors/assets")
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
    /// without, and a factory (the industry recipe's own entry); a refusal is in plain words.
    #[test]
    fn the_plot_on_each_sample_is_the_games() {
        for (id, kind, docks) in [
            ("building.residential.house_1", "house", 0),
            ("building.commercial.grocery_store_1", "shop", 1),
            ("building.commercial.pharmacy_1", "shop", 0),
            ("building.industrial.machinery_factory_1", "industry", 1),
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
                let (placed, site) = match entry.plots.as_ref() {
                    Some(Ok(plots)) => {
                        let on = plots
                            .plot_on(&plot, &BlockInput::default(), KEY, GENERATION, &mut scratch)
                            .unwrap();
                        (on.placed, plots.site(on.choice).unwrap().clone())
                    }
                    _ => {
                        let catalog =
                            crate::simulation::economy::definitions::load_runtime_economy_catalog()
                                .unwrap();
                        let workers = crate::simulation::buildings::allocator::BuildingAllocator::worker_capacity_of(Some(&entry), &catalog).unwrap();
                        let inputs = IndustryInputs::read(&entry, workers).unwrap();
                        let land = plot_industry_on(&plot, &inputs, &mut scratch).unwrap();
                        (land.placed, land.layout.to_site(&inputs))
                    }
                };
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
            let refused = match (entry.plots.as_ref(), super::recipe(&entry).unwrap()) {
                (Some(Ok(plots)), _) => plots
                    .plot_on(&plot, &BlockInput::default(), KEY, GENERATION, &mut scratch)
                    .is_none(),
                (_, Some((_, Recipe::Industry(inputs)))) => {
                    plot_industry_on(&plot, &inputs, &mut scratch) == Err(IndustryRefusal::NoFit)
                }
                _ => false,
            };
            assert!(refused, "{id}: one millimetre less than R");
        }
        // the row house's land use has no recipe: said in words
        let asset = doors_asset("building.residential.rowhouse_1");
        if models(&asset) {
            let report = report(&asset).unwrap();
            assert_eq!(
                report["refusal"],
                "its land use has no recipe: it keeps its authored site"
            );
        }
    }
}
