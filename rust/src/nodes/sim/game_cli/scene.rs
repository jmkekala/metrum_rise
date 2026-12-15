// SPDX-License-Identifier: GPL-3.0-or-later

//! `scene SPEC --out DIR`: a scene spec built on the real placement path and saved. A `street`
//! scene is a blank 512 m world on a plane (`world.climb` along x, `world.across` along z),
//! street strokes following the ground, and lots placed beside a street by the hillside
//! fixture's builders (`core::street_scene`: since `PARCEL-12` round p12-F3 a lot is a station,
//! a Street stroke of the asset's land use across it and the asset on the free parcel that holds
//! the station's point, named in the lot's row as `parcel`); a `save` scene is a save loaded with its packs; a
//! `city` scene is a populated benchmark city or the starter town ([`super::city`]). Then the
//! spec's `ops`, in order ([`super::stage`]: clearing lots, running hours, parking cars, setting
//! walkers). Writes `NAME.sqlite` (saved at time 0, so the same spec gives the same bytes),
//! `NAME.scene.json` (each lot's front, facing, depth, verdict, refusal reason, pad height,
//! marked surfaces and setback ramps, each operation's report, and the day records of its runs)
//! and `NAME.side.json` (packs,
//! the clock's sampled departures and time: what a product must not hold).

use super::city::CitySpec;
use super::output::{answer, sha256};
use super::packs::{Entry, find_asset, guard_path, load_packs, resolve};
use super::stage::{Clock, Stage};
use super::{Args, Outcome};
use crate::simulation::buildings::allocator::Site;
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::street_scene::{add_street, blank_world, kind_frame, place_station, plane, station_width};
use crate::simulation::terrain::graded::eased_steepest_grade;
use godot::prelude::Vector2;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// A scene spec, version 1.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SceneSpec {
    v: u32,
    #[serde(default)]
    pub(super) world: World,
    #[serde(default)]
    streets: Vec<Street>,
    #[serde(default)]
    pub(super) packs: Vec<String>,
    #[serde(default)]
    lots: Vec<LotSpec>,
    // A save or a city to start from instead of a blank world.
    #[serde(default)]
    save: Option<String>,
    #[serde(default)]
    city: Option<CitySpec>,
    // The operations after the lots ([`super::stage`]).
    #[serde(default)]
    pub(super) ops: Vec<Value>,
}

/// The plane a street scene's world lies on: rise over run along x and along z, and an optional
/// undulation over it, `[range_m, wavelength_m]` (crest to trough, and the period along both
/// axes: `range/2 cos(2 pi x / L) cos(2 pi z / L)` on each base sample, 8 m apart).
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct World {
    #[serde(default)]
    pub(super) climb: f32,
    #[serde(default)]
    pub(super) across: f32,
    #[serde(default)]
    pub(super) wave: Option<[f32; 2]>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Street {
    points: Vec<[f32; 2]>,
}

// One lot, or a row of lots side by side from `along` (each next lot's centre half its width
// and `gap` past the last one's far side; a zoned asset's width is its station's stroke,
// `street_scene::station_width`).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LotSpec {
    #[serde(default)]
    asset: Option<String>,
    #[serde(default)]
    row: Vec<String>,
    side: f32,
    #[serde(default)]
    along: f32,
    #[serde(default)]
    out: Option<f32>,
    #[serde(default)]
    edge: usize,
    #[serde(default)]
    gap: f32,
}

impl SceneSpec {
    /// Reads and checks a spec file.
    pub(super) fn read(path: &Path) -> Outcome<Self> {
        guard_path(path)?;
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(&text)
    }

    pub(super) fn parse(text: &str) -> Outcome<Self> {
        let spec: Self = serde_json::from_str(text).map_err(|e| format!("scene spec: {e}"))?;
        if spec.v != 1 {
            return Err(format!("scene spec version {} (this build reads 1)", spec.v).into());
        }
        if (spec.save.is_some() || spec.city.is_some()) && (!spec.streets.is_empty() || !spec.lots.is_empty()) {
            return Err("a save or city scene takes ops, not streets or lots".into());
        }
        if spec.save.is_some() && spec.city.is_some() {
            return Err("a scene starts from a save or a city, not both".into());
        }
        if let Some(city) = &spec.city {
            city.check()?;
        }
        super::stage::check(&spec.ops)?;
        for lot in &spec.lots {
            if lot.asset.is_some() == !lot.row.is_empty() {
                return Err("each lot names one `asset` or a `row` of them".into());
            }
            if lot.side.abs() != 1.0 {
                return Err(format!("a lot's side is 1 or -1, not {}", lot.side).into());
            }
        }
        Ok(spec)
    }
}

/// A built scene: the core, one row per lot, its clock and the operations' reports.
pub(super) struct Built {
    pub(super) core: SimCore,
    pub(super) lots: Vec<Value>,
    pub(super) clock: Clock,
    pub(super) stage: Vec<Value>,
}

impl Built {
    // The scene's operations applied in order.
    fn staged(mut self, ops: &[Value]) -> Outcome<Self> {
        Stage { core: &mut self.core, lots: &self.lots, clock: &mut self.clock, report: &mut self.stage }.apply(ops)?;
        Ok(self)
    }
}

// How a street scene places a lot's asset at its station: the key of the free parcel that held
// it, and the building or the refusal (`street_scene::place_station`).
type PlaceAt = fn(&mut SimCore, &str, usize, f32, f32, Option<f32>) -> (Option<u64>, Result<usize, String>);

/// Builds `spec`, its relative paths against `base`, with `entries` registered.
pub(super) fn build(spec: &SceneSpec, base: &Path, entries: &[Entry]) -> Outcome<Built> {
    build_with(spec, base, entries, place_station)
}

/// [`build`] with each lot on a cell lot (`street_scene::place_kind_on_cell_lot`): the scene
/// tests of an authored site of a spawned asset, until rounds P1 and ZA.
#[cfg(test)]
pub(super) fn build_on_cell_lots(spec: &SceneSpec, base: &Path, entries: &[Entry]) -> Outcome<Built> {
    use crate::nodes::sim::core::street_scene::place_kind_on_cell_lot;
    build_with(spec, base, entries, |core, asset, edge, along, side, out| {
        (None, place_kind_on_cell_lot(core, asset, edge, along, side, out))
    })
}

fn build_with(spec: &SceneSpec, base: &Path, entries: &[Entry], place: PlaceAt) -> Outcome<Built> {
    if let Some(save) = &spec.save {
        let path = resolve(base, save);
        let core = super::query::load_save(&path, entries)?;
        let clock = super::query::save_clock(&path);
        return Built { core, lots: Vec::new(), clock, stage: Vec::new() }.staged(&spec.ops);
    }
    if let Some(city) = &spec.city {
        let repository = super::city::fixture_repository(&spec.packs, base)?;
        let (core, clock) = super::city::build(city, &repository)?;
        return Built { core, lots: Vec::new(), clock, stage: Vec::new() }.staged(&spec.ops);
    }
    let world = spec.world;
    if let Some([range, wavelength]) = world.wave
        && !(range.is_finite() && wavelength.is_finite() && range >= 0.0 && wavelength > 0.0)
    {
        return Err(format!("world.wave [{range}, {wavelength}]: a range of 0 or more and a positive wavelength").into());
    }
    let mut core = blank_world(|c| {
        plane(c, Vector2::new(world.climb, world.across));
        if let Some([range, wavelength]) = world.wave {
            c.wave_terrain_internal(range, wavelength);
        }
    });
    for (k, street) in spec.streets.iter().enumerate() {
        let points: Vec<Vector2> = street.points.iter().map(|p| Vector2::new(p[0], p[1])).collect();
        add_street(&mut core, &points).map_err(|e| format!("street {k}: {e}"))?;
    }
    for (pack, manifest, dir) in entries {
        core.allocator.registry.register(pack, manifest.clone(), dir.clone());
    }
    let mut lots = Vec::new();
    for lot in &spec.lots {
        let assets: Vec<String> = match &lot.asset {
            Some(asset) => vec![find_asset(entries, asset)?],
            None => lot.row.iter().map(|a| find_asset(entries, a)).collect::<Outcome<_>>()?,
        };
        let mut along = lot.along;
        for (k, asset) in assets.iter().enumerate() {
            if k > 0 {
                along += 0.5 * (station_width(&core, &assets[k - 1]) + station_width(&core, asset)) + lot.gap;
            }
            if lot.edge >= core.region_graph.edge_count() {
                return Err(format!("lot on edge {}: the scene has {} edges", lot.edge, core.region_graph.edge_count()).into());
            }
            let row = place_lot(&mut core, lots.len(), asset, (lot.edge, along, lot.side, lot.out), place);
            lots.push(row);
        }
    }
    crate::nodes::simulation_node::vegetation_api::publish_yards(&mut core);
    core.prepare_site_queries();
    core.publish_pending_building_site_changes();
    core.build_snapshot();
    Built { core, lots, clock: Clock::default(), stage: Vec::new() }.staged(&spec.ops)
}

// A registered asset's lot width and depth, metres: its site's lot, not yet placed.
fn lot_size(core: &SimCore, asset: &str) -> (f32, f32) {
    let site = core.allocator.registry.get(asset).map(Site::of_asset);
    let [width, depth] = site.map_or([0.0, 0.0], |site| site.lot(core.config.zone_cell_m).size());
    (width, depth)
}

// Places one lot and describes it.
fn place_lot(
    core: &mut SimCore,
    lot: usize,
    asset: &str,
    (edge, along, side, out): (usize, f32, f32, Option<f32>),
    place: PlaceAt,
) -> Value {
    let (width, depth) = lot_size(core, asset);
    let (centre, outward) = kind_frame(core, asset, edge, along, side, out);
    let facing = -outward;
    let front = centre + facing * (depth * 0.5);
    let right = Vector2::new(facing.y, -facing.x);
    let site = Site::of_asset(core.allocator.registry.get(asset).expect("registered"));
    let marked: Vec<&crate::assets::SiteSurface> =
        site.surfaces.iter().filter(|s| s.setback).collect();
    // The first marked surface's centre across, asset-local x (the asset's +x is `right`).
    let drive_x = marked
        .first()
        .map(|s| s.vertices.iter().map(|v| v[0]).sum::<f32>() / s.vertices.len() as f32);
    let surfaces: Vec<String> = marked.iter().map(|s| s.name.clone()).collect();
    let mut row = json!({"lot": lot, "asset": asset, "along": along, "side": side,
        "centre": [centre.x, centre.y], "front": [front.x, front.y], "facing": [facing.x, facing.y],
        "right": [right.x, right.y], "width": width, "depth": depth, "surfaces": surfaces,
        "drive_x": drive_x});
    let (parcel, placed) = place(core, asset, edge, along, side, out);
    if let Some(key) = parcel {
        row["parcel"] = key.into();
    }
    match placed {
        Ok(idx) => {
            row["verdict"] = "built".into();
            row["building"] = idx.into();
            row["pad"] = core.allocator.buildings[idx].support_height_m.into();
            row["ramps"] = setback_ramps(core, idx);
        }
        Err(reason) => {
            row["verdict"] = "refused".into();
            row["reason"] = reason.into();
        }
    }
    row
}

/// Each setback ramp of building `idx` with its marked surface, in order: its fall (the pad
/// less the road edge at the paving's middle) and its steepest eased grade across the paving's
/// width (its edges 5 cm inside and its middle), as the setback tests measure them.
pub(super) fn setback_ramps(core: &SimCore, idx: usize) -> Value {
    let site = &core.allocator.building_sites[idx];
    let support = site.support_height_m;
    let paving = site.surfaces.iter().filter(|s| s.setback);
    let ramps = site.ramps.iter().filter(|ramp| ramp.eased);
    let rows: Vec<Value> = ramps
        .zip(paving)
        .map(|(ramp, surface)| {
            let first = ramp.rulings[0];
            let last = ramp.rulings[ramp.rulings.len() - 1];
            let across = (last.pad - first.pad).normalized();
            let along = |p: Vector2| (p - first.pad).dot(across);
            // The pad point, road point and road height at `s` across, between rulings.
            let at = |s: f32| {
                let k = ramp
                    .rulings
                    .partition_point(|r| along(r.pad) <= s)
                    .clamp(1, ramp.rulings.len() - 1);
                let (a, b) = (ramp.rulings[k - 1], ramp.rulings[k]);
                let u = ((s - along(a.pad)) / (along(b.pad) - along(a.pad))).clamp(0.0, 1.0);
                (
                    a.pad.lerp(b.pad, u),
                    a.road.lerp(b.road, u),
                    a.road_height_m + u * (b.road_height_m - a.road_height_m),
                )
            };
            let (p0, p1) = surface
                .vertices_world
                .iter()
                .map(|&p| along(p))
                .fold((f32::MAX, f32::MIN), |(a, b), s| (a.min(s), b.max(s)));
            let (s0, s1) = (p0 + 0.05, p1 - 0.05);
            let middle = at(0.5 * (s0 + s1));
            let steepest = [s0, 0.5 * (s0 + s1), s1]
                .into_iter()
                .map(|s| {
                    let (pad, road, height) = at(s);
                    eased_steepest_grade(f64::from(height - support), f64::from(pad.distance_to(road))) as f32
                })
                .fold(0.0, f32::max);
            json!({"surface": surface.name, "width": p1 - p0, "fall": support - middle.2,
                "run": middle.0.distance_to(middle.1), "steepest": steepest})
        })
        .collect();
    Value::Array(rows)
}

/// Saves `core` at time 0 to `path`; returns the save's SHA-256.
pub(super) fn save(core: &mut SimCore, path: &Path) -> Outcome<String> {
    guard_path(path)?;
    let text = path.to_str().ok_or("a save path must be UTF-8")?;
    core.save_game_settled_at(text, None, 0)?;
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(sha256(&bytes))
}

/// The side file beside a save: `NAME.side.json` for `NAME.sqlite`.
pub(super) fn side_path(save: &Path) -> PathBuf {
    save.with_extension("side.json")
}

// Pack entries as absolute paths where they are paths, for the side file.
fn absolute_packs(packs: &[String], base: &Path) -> Vec<String> {
    packs
        .iter()
        .map(|p| match p.as_str() {
            "test" | "test:setback" => p.clone(),
            fixture if fixture.starts_with("fixture:") || fixture.starts_with("stock:") => {
                let (form, repository) = fixture.split_once(':').unwrap_or_default();
                std::path::absolute(resolve(base, repository))
                    .map(|a| format!("{form}:{}", a.to_string_lossy()))
                    .unwrap_or_else(|_| fixture.to_owned())
            }
            path => std::path::absolute(resolve(base, path))
                .map(|a| a.to_string_lossy().into_owned())
                .unwrap_or_else(|_| path.to_owned()),
        })
        .collect()
}

/// `scene SPEC --out DIR [--name NAME]`.
pub(super) fn command(args: &Args) -> Outcome<(String, i32)> {
    args.known(&["--name", "--rows", "--where"])?;
    let spec_path = PathBuf::from(args.positional(1, "scene spec")?);
    let dir = PathBuf::from(args.value("--out").ok_or("scene needs --out DIR")?);
    guard_path(&dir)?;
    let name = match args.value("--name") {
        Some(name) => name.to_owned(),
        None => spec_path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.trim_end_matches(".scene").to_owned())
            .ok_or("name the scene with --name")?,
    };
    let started = std::time::Instant::now();
    let spec = SceneSpec::read(&spec_path)?;
    let base = spec_path.parent().map(Path::to_path_buf).unwrap_or_default();
    let (entries, warnings) = load_packs(&spec.packs, &base)?;
    let mut built = build(&spec, &base, &entries)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let save_path = dir.join(format!("{name}.sqlite"));
    let save_sha = save(&mut built.core, &save_path)?;
    let scene = super::output::tidied(&json!({"v": 1, "lots": built.lots, "stage": built.stage, "days": built.clock.days}));
    let scene_text = format!("{scene}\n");
    std::fs::write(dir.join(format!("{name}.scene.json")), &scene_text)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    // A populated city's registry is the stock (`TOOLS-57` TP3): its save names it so.
    let mut packs = absolute_packs(&spec.packs, &base);
    if spec.city.as_ref().is_some_and(super::city::CitySpec::is_populated) {
        packs = packs.iter().map(|p| p.replacen("fixture:", "stock:", 1)).collect();
    }
    let side = json!({"v": 1, "packs": packs,
        "departures": built.clock.departures, "benchmark_mode": built.core.benchmark_mode,
        "spec": std::path::absolute(&spec_path).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
        "seconds": started.elapsed().as_secs_f64(), "model_warnings": warnings});
    std::fs::write(side_path(&save_path), format!("{side}\n"))
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let built_count = built.lots.iter().filter(|l| l["verdict"] == "built").count();
    let summary = json!({"scene": name, "lots": built.lots.len(), "built": built_count,
        "buildings": built.core.allocator.buildings.len(), "agents": built.core.agents.len(),
        "clock": super::stage::clock_text(super::stage::absolute_minute(&built.core)), "save_sha256": save_sha,
        "scene_sha256": sha256(scene_text.as_bytes()), "model_warnings": warnings.len()});
    // The scene's rows are already on disk: `--out` here is the folder, so print them.
    let mut rows: Vec<Value> = built
        .lots
        .iter()
        .map(|l| {
            let mut short = json!({"lot": l["lot"], "asset": l["asset"], "verdict": l["verdict"]});
            for key in ["reason", "pad", "ramps"] {
                if let Some(v) = l.get(key) {
                    short[key] = v.clone();
                }
            }
            short
        })
        .collect();
    rows.extend(built.stage.iter().cloned());
    let filters = super::output::filters(args)?;
    rows.retain(|row| super::output::passes(row, &filters));
    let text_args = Args { values: args.values.iter().filter(|(k, _)| k != "--out").cloned().collect(), ..Args::default() };
    let text_args = Args { switches: args.switches.clone(), positional: args.positional.clone(), ..text_args };
    Ok((answer(&text_args, &rows, &summary, &["lot", "op", "verdict", "asset"])?, 0))
}
