// SPDX-License-Identifier: GPL-3.0-or-later

//! `query SAVE KIND`: a save loaded with its packs (as the game loads one: the registry first,
//! then the save), optional operations (`--free-lots`, `--bulldoze`), and one question answered
//! from the simulation's own state: `summary`, `buildings` (pad, lot, setback ramps), `lots`
//! (every candidate of every free lot with its site verdict and its lot's, the allocator's
//! [`lot_verdicts`](crate::simulation::buildings::allocator::BuildingAllocator::lot_verdicts)),
//! `ways` (each building's walked way from its door to its kerb), `yards` (each building
//! place's yard way to its door, `PARK-40` round W3), `tiles` (the graded terrain's finest
//! tiles, each payload's SHA-256 and its walled pad sides' counts; `tiles_gl1` and `tiles_gl2`
//! the same tiles at the next two levels, where the walled pad sides are drawn too,
//! `TERRAIN-84`), and the moving city's
//! `agents`, `trips` and `day` (its `SIM-02` day records), after `--at` runs the save's clock on;
//! `plants` and `edges` (`BUILD-06` F3: each building's yard hedge and planted plants, and its
//! paving's kerb and flush stretches, with what stands inside its parts' boxes); `ground` (each
//! `GL0` lattice point of a box as baked and as queried, with the road over it, `TERRAIN-90`);
//! `parcels` (the parcel book: every frontage line, every free parcel of the zoned blocks with its
//! cut and every built parcel, `PARCEL-08` round G3, `PARCEL-09` round F2); `paving` (what covers
//! the land of each building on a generated plot and how smooth its ground is, `PARCEL-42`
//! round YD1); `lamps` (the lots' lamp heads and the fullest lamp cell, `PARCEL-101`);
//! `happiness` (`CIV-03`: what the causes of a household's happiness measure over days it runs).

mod agents;
mod day;
mod ground;
pub(super) mod happiness;
mod land;
pub(super) mod parcels;
mod paving;
mod stores;
mod trips;
mod yard;

use super::output::{answer, filters, passes, sha256};
use super::packs::{Entry, guard_path, load_packs, resolve};
use super::stage::{Clock, Stage};
use super::{Args, Failure, Outcome};
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::BuildingSiteEnvironment;
use crate::simulation::core::handles::Handle;
use crate::simulation::core::config::WorldConfig;
use crate::simulation::terrain::graded::{Level, TILE_M, TileKey, TilePayload, WallFace, bake_tiles};
use godot::prelude::Vector2;
use serde_json::{Value, json};
use std::path::Path;

/// The questions this build answers.
pub(super) const QUERIES: [&str; 22] = [
    "summary", "buildings", "lots", "ways", "yards", "tiles", "tiles_gl1", "tiles_gl2", "agents",
    "trips", "day", "plants", "edges", "ground", "parcels", "land", "paving", "stores", "shoppers",
    "standing", "lamps", "happiness",
];

// The side file beside a save (`NAME.side.json`), when there is one.
fn side(save: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(super::scene::side_path(save)).ok()?;
    serde_json::from_str(&text).ok()
}

/// A save's clock: the departures its scene's runs sampled (its side file), no day records yet.
pub(super) fn save_clock(save: &Path) -> Clock {
    let departures = side(save).and_then(|s| s["departures"].as_u64()).unwrap_or(0) as u32;
    Clock { departures, days: Vec::new() }
}

/// Loads the save at `path` with `entries` as the registry, its derived state settled; a scene
/// save keeps its scene's benchmark mode (its side file).
pub(super) fn load_save(path: &Path, entries: &[Entry]) -> Outcome<SimCore> {
    guard_path(path)?;
    let text = path.to_str().ok_or("a save path must be UTF-8")?;
    let mut core = SimCore::new(WorldConfig::default());
    core.benchmark_mode = side(path).and_then(|s| s["benchmark_mode"].as_bool()).unwrap_or(false);
    core.replace_asset_registry(entries.iter().cloned());
    core.load_game_internal(text).map_err(|e| format!("{}: {e}", path.display()))?;
    settle(&mut core);
    Ok(core)
}

// Builds snapshots until the parking paint and the lot edges are settled (at most 16).
fn settle(core: &mut SimCore) {
    for _ in 0..16 {
        core.build_snapshot();
        if !core.parking.has_paint_dirty() && !core.lot_edges.has_dirty() {
            break;
        }
    }
}

/// The packs of a command on a save: `--packs`, else those its scene used (`NAME.side.json`).
pub(super) fn save_packs(args: &Args, save: &Path) -> Outcome<Vec<String>> {
    let given = args.list("--packs");
    if !given.is_empty() {
        return Ok(given);
    }
    let side = super::scene::side_path(save);
    let text = std::fs::read_to_string(&side).map_err(|_| {
        format!("no --packs and no {} beside the save", side.display())
    })?;
    let side: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", side.display()))?;
    Ok(side["packs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p.as_str().map(str::to_owned))
        .collect())
}

/// The rows of query `kind` on `core` with its `clock`, and its summary. Status 3 for a query
/// this build lacks.
pub(super) fn run(
    core: &mut SimCore,
    clock: &Clock,
    kind: &str,
    bits: bool,
    area: Option<[f32; 4]>,
) -> Outcome<(Vec<Value>, Value)> {
    match kind {
        "summary" => Ok((Vec::new(), summary(core))),
        "buildings" => Ok(buildings(core)),
        "lots" => Ok(lots(core, bits)),
        "ways" => Ok(ways(core)),
        "yards" => Ok(yards(core)),
        "tiles" => tiles(core, area, Level::Gl0),
        "tiles_gl1" => tiles(core, area, Level::Gl1),
        "tiles_gl2" => tiles(core, area, Level::Gl2),
        "agents" => Ok(agents::agents(core)),
        "trips" => Ok(trips::trips(core)),
        "day" => Ok(day::day(core, clock)),
        "plants" => Ok(yard::plants(core)),
        "edges" => Ok(yard::edges(core)),
        "ground" => match area {
            Some(area) => ground::ground(core, area),
            None => Err("ground needs --box X0,Z0,X1,Z1".to_string().into()),
        },
        "parcels" => Ok(parcels::parcels(core, area, false)),
        "land" => Ok(land::land(core)),
        "paving" => Ok(paving::paving(core)),
        "stores" => Ok(stores::stores(core)),
        "shoppers" => Ok(stores::shoppers(core)),
        "standing" => Ok(standing(core)),
        "lamps" => lamps(core),
        "happiness" => Err("happiness runs days on: ask it of a save by `query`".to_string().into()),
        other => Err(Failure::missing_query(other)),
    }
}

// One row per vehicle standing in the open (`ECON-82`'s forest machines) with the models of the
// save's packs: where, its nose's direction, whether its load is hidden and how many days ago the
// forest under it was cut.
fn standing(core: &mut SimCore) -> (Vec<Value>, Value) {
    core.rebuild_vehicle_catalogue();
    core.show_changed_yards();
    let rows: Vec<Value> = (core.parking.standing_vehicles().iter())
        .map(|vehicle| {
            let [x, z] = vehicle.position;
            let model = core.vehicle_catalogue.model_type(vehicle.vehicle_type, vehicle.identity);
            let asset = model.map(|m| core.vehicle_catalogue.models[usize::from(m)].id.as_str());
            let nose = [-vehicle.heading.sin(), -vehicle.heading.cos()];
            json!({"asset": asset, "at": [x, z], "nose": nose, "empty": vehicle.empty,
                "cut_days_ago": core.felled_days_ago(Vector2::new(x, z))})
        })
        .collect();
    let summary = json!({"standing": rows.len(), "day": core.time.day_index});
    (rows, summary)
}

// One row a head of the lots' lamps: where it stands and its height over the lamp's pivot. The
// summary holds the fullest cell.
fn lamps(core: &mut SimCore) -> Outcome<(Vec<Value>, Value)> {
    use crate::nodes::sim::render::street_lights;
    use crate::nodes::sim::render::stream::layers::parked::fences::fence_catalogue;
    let census = street_lights::census::census(core)?;
    let ranges: Vec<f32> = (fence_catalogue(&core.allocator.registry).iter())
        .filter_map(|piece| Some(piece.lamp?.height_m))
        .collect();
    let rows: Vec<Value> = (census.lots.iter())
        .map(|(head, kind)| {
            json!({"head": head.map(f32::from_bits), "height_m": ranges[usize::from(*kind) - street_lights::KINDS]})
        })
        .collect();
    let summary = json!({"lot_heads": rows.len(), "street_lamps": census.streets,
        "fullest_cell": census.fullest.0, "fullest_at": census.fullest.1,
        "cell_limit": street_lights::CAPACITY, "refused": census.refused});
    Ok((rows, summary))
}

fn summary(core: &SimCore) -> Value {
    let graph = &core.region_graph;
    let junctions = (0..graph.node_count() as u32).filter(|&n| graph.node_adjacency(n).len() >= 3);
    // The city's shape (`TOOLS-57` TP3): buildings by asset, lanes, junctions, usable parking
    // places and loading docks, so a cost that grew with the city tells from one that grew per unit.
    let mut by_asset = std::collections::BTreeMap::<&str, u32>::new();
    for building in &core.allocator.buildings {
        *by_asset.entry(building.asset_id.as_str()).or_default() += 1;
    }
    let docks: usize = (0..core.allocator.buildings.len())
        .map(|b| core.parking.building_dock_rows(core.allocator.building_handles.handle(b).to_bits()).count())
        .sum();
    let cut_off = core.households.cut_off_jobs;
    json!({"buildings": core.allocator.buildings.len(), "edges": graph.edge_count(),
        "world_m": [core.config.width_m, core.config.height_m],
        "day": core.time.day_index, "minute": core.time.minute_of_day, "agents": core.agents.len(),
        "assets": core.allocator.registry.len(),
        "lanes": core.transit_network.lane_system.lanes.len(), "junctions": junctions.count(),
        "places": core.parking.counts().0, "docks": docks, "by_asset": by_asset,
        "cut_off_jobs": {"adults": cut_off.adults, "jobs": cut_off.jobs}})
}

/// A lot's frame: its centre, the middle of its front line, the unit direction from the lot
/// towards its street, its right hand (`facing` turned a quarter, the asset's +x) and depth.
#[derive(Clone, Copy, Debug)]
pub(super) struct LotFrame {
    pub(super) centre: Vector2,
    pub(super) front: Vector2,
    pub(super) facing: Vector2,
    pub(super) right: Vector2,
    pub(super) depth: f32,
}

impl LotFrame {
    /// The frame of a lot centred at `centre`, `depth` deep, facing `facing`.
    pub(super) fn new(centre: Vector2, facing: Vector2, depth: f32) -> Self {
        Self {
            centre,
            front: centre + facing * (depth * 0.5),
            facing,
            right: Vector2::new(facing.y, -facing.x),
            depth,
        }
    }

    /// Building `idx`'s lot as its site reserves it.
    pub(super) fn of_building(core: &SimCore, idx: usize) -> Self {
        let site = &core.allocator.building_sites[idx];
        let corners = site.lot_footprint_world;
        let facing = site.front_dir;
        let along = corners.map(|c| c.dot(facing));
        let (near, far) = along
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
        let centre = corners.iter().fold(Vector2::ZERO, |s, &c| s + c) * 0.25;
        Self::new(centre, facing, far - near)
    }
}

fn buildings(core: &SimCore) -> (Vec<Value>, Value) {
    let rows: Vec<Value> = (0..core.allocator.buildings.len())
        .map(|idx| {
            let lot = LotFrame::of_building(core, idx);
            let site = &core.allocator.building_sites[idx];
            let outline: Vec<[f32; 2]> = site.footprint_world.iter().map(|p| [p.x, p.y]).collect();
            let building = &core.allocator.buildings[idx];
            json!({"building": idx, "asset": building.asset_id,
                "households": building.occupancy,
                "places": core.allocator.household_capacity(idx),
                "pad": site.support_height_m, "outline": outline,
                "centre": [lot.centre.x, lot.centre.y], "front": [lot.front.x, lot.front.y],
                "facing": [lot.facing.x, lot.facing.y], "depth": lot.depth,
                "ramps": super::scene::setback_ramps(core, idx)})
        })
        .collect();
    let summary = json!({"buildings": rows.len()});
    (rows, summary)
}

fn lots(core: &SimCore, bits: bool) -> (Vec<Value>, Value) {
    let env = BuildingSiteEnvironment {
        road_surface: &core.transit_network.roadbed,
        terrain: &core.heightmap,
        parcels: (!core.parcels.in_job()).then_some(&core.parcels),
    };
    let catalog = core.demand.runtime_catalog();
    let (verdicts, causes) =
        core.allocator.lot_causes(core.config.zone_cell_m, &core.zone_profiles, &core.region_graph, catalog, env);
    let joins = core.allocator.join_verdicts(core.config.zone_cell_m, &core.zone_profiles, &core.region_graph, catalog, env);
    // one cause for each free-land row, in the rows' order (round NP1)
    let lots: std::collections::BTreeSet<u64> = verdicts.iter().map(|v| v.parcel).collect();
    let ok = verdicts.iter().filter(|v| v.refusal.is_none()).count();
    // a lot no candidate takes, and why: its first candidate's refusal (`docs/parcels.md` 18.3)
    let refused: std::collections::BTreeSet<u64> = (verdicts.iter())
        .filter(|v| v.lot_refusal.is_some())
        .map(|v| v.parcel)
        .collect();
    let rows = verdicts
        .into_iter()
        .enumerate()
        .map(|(i, v)| {
            let mut row = json!({"lot": v.parcel, "asset": v.asset,
                "verdict": v.refusal.unwrap_or_else(|| "ok".into()), "support": v.support_m,
                "lot_verdict": v.lot_refusal.unwrap_or_else(|| "ok".into())});
            if bits {
                row["support_bits"] = v.support_m.to_bits().into();
            }
            if let Some(cause) = causes.get(i) {
                row["parcels"] = json!(cause.parcels);
                if !cause.step.is_empty() {
                    let mut why = json!({"step": cause.step, "want_mm": cause.want_mm});
                    if cause.step.starts_with("alone_") {
                        why["pick"] = json!(cause.pick);
                    }
                    if let Some(fit) = &cause.fit {
                        why["fit"] = fit_numbers(fit);
                    }
                    row["cause"] = why;
                }
            }
            row
        })
        .collect::<Vec<_>>();
    let joins: Vec<Value> = (joins.iter())
        .map(|j| {
            json!({"block": j.block, "land_use": super::stage::land_use_name(j.land_use),
                "asset": j.asset, "want_mm": j.want_mm, "key": j.key, "parcels": j.parcels,
                "fits": j.fits, "sound": j.sound, "picked": j.picked, "order": j.order,
                "name": j.name, "offered": j.offered, "land_m2": j.land_twice_mm2 as f64 / 2.0e6,
                "lot": j.lot, "step": j.step,
                "verdict": j.refusal.clone().unwrap_or_else(|| "ok".into()),
                "fit": fit_numbers(&j.fit)})
        })
        .collect();
    let summary = json!({"free_lots": lots.len(), "candidates": rows.len(), "ok": ok,
        "refused_lots": refused.len(), "joins": joins});
    (rows, summary)
}

// What a plot offers a wanted rectangle (`lot_verdicts::cause::FitNumbers`, round NP1): its
// area in square metres, the greatest width at the wanted depth and depth at the wanted width
// by the fit at the street (`widest_mm`, `deepest_mm`) and by a generated plot's fit along one
// street (`street_*`), the greatest width on any edge's line (`any_widest_mm`), and each
// frontage run as `[edges, length, longest edge, chord]` in millimetres.
fn fit_numbers(
    fit: &crate::simulation::buildings::allocator::FitNumbers,
) -> Value {
    json!({"area_m2": fit.area_mm2 as f64 / 1.0e6,
        "widest_mm": fit.widest_mm, "deepest_mm": fit.deepest_mm,
        "street_widest_mm": fit.street_widest_mm, "street_deepest_mm": fit.street_deepest_mm,
        "any_widest_mm": fit.any_widest_mm, "runs": fit.runs})
}

fn ways(core: &SimCore) -> (Vec<Value>, Value) {
    let allocator = &core.allocator;
    let rows: Vec<Value> = (0..allocator.buildings.len())
        .filter_map(|idx| {
            let way = allocator.walk_ways.way(idx);
            let entrance = allocator.entrances.get(idx)?;
            Some(json!({"building": idx, "asset": allocator.buildings[idx].asset_id,
                "door": [entrance.door_pos.x, entrance.door_pos.y],
                "kerb": [entrance.curb_pos.x, entrance.curb_pos.y],
                "walk_m": entrance.walk_m, "walked_m": entrance.walked_m(), "points": way.len(),
                "way": way.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>()}))
        })
        .collect();
    let summary = json!({"buildings": rows.len(),
        "walked": rows.iter().filter(|r| r["points"].as_u64() > Some(0)).count()});
    (rows, summary)
}

// Each building place's yard way (`PARK-40` round W3), by building and anchor: the place first,
// the door last; no points where the place has none.
fn yards(core: &SimCore) -> (Vec<Value>, Value) {
    let allocator = &core.allocator;
    let mut rows: Vec<(usize, u32, Value)> = core
        .parking
        .building_yard_ways()
        .filter_map(|(bits, anchor, way, metres)| {
            let idx = allocator.building_handles.resolve(Handle::from_bits(bits))?;
            Some((idx, anchor, json!({"building": idx, "asset": allocator.buildings[idx].asset_id,
                "anchor": anchor, "metres": metres, "points": way.len(), "way": way})))
        })
        .collect();
    rows.sort_by_key(|(idx, anchor, _)| (*idx, *anchor));
    let rows: Vec<Value> = rows.into_iter().map(|(_, _, row)| row).collect();
    let summary = json!({"places": rows.len(),
        "walked": rows.iter().filter(|r| r["points"].as_u64() > Some(0)).count()});
    (rows, summary)
}

// The bytes a tile's payload is drawn from, in a fixed order (not its inputs or measurements).
fn payload_bytes(p: &TilePayload) -> Vec<u8> {
    let mut out = Vec::new();
    let mut floats = |values: &mut dyn Iterator<Item = f32>| {
        for v in values {
            out.extend_from_slice(&v.to_bits().to_le_bytes());
        }
    };
    let faces = |faces: &[WallFace]| -> Vec<f32> {
        faces
            .iter()
            .flat_map(|f| f.a.into_iter().chain(f.b).chain(f.bottom).chain(f.top))
            .collect()
    };
    floats(&mut p.samples.iter().map(|&n| n as f32));
    floats(&mut p.texels.iter().flatten().copied());
    floats(&mut p.seams.iter().flatten().copied());
    floats(&mut p.seam_heights.iter().flatten().copied());
    floats(&mut p.edges.iter().flatten().flatten().copied());
    floats(&mut p.extras.iter().flatten().copied());
    floats(&mut p.pad_rows.iter().flatten().copied());
    floats(&mut faces(&p.walls).into_iter());
    floats(&mut faces(&p.pad_walls).into_iter());
    for &(a, b) in &p.square_extras {
        out.extend_from_slice(&a.to_le_bytes());
        out.extend_from_slice(&b.to_le_bytes());
    }
    out.push(u8::from(p.graded));
    out.push(u8::from(p.behind));
    out
}

/// The box a save's buildings' lots lie in, grown by 64 m: `[min_x, min_z, max_x, max_z]`.
pub(super) fn town_box(core: &SimCore) -> Option<[f32; 4]> {
    let points = (core.allocator.building_sites.iter()).flat_map(|s| s.lot_footprint_world);
    points.fold(None, |b: Option<[f32; 4]>, c| {
        let b = b.unwrap_or([c.x, c.y, c.x, c.y]);
        Some([b[0].min(c.x), b[1].min(c.y), b[2].max(c.x), b[3].max(c.y)])
    })
    .map(|b| [b[0] - 64.0, b[1] - 64.0, b[2] + 64.0, b[3] + 64.0])
}

/// The payloads at `level` of the tiles over `area` (`[min_x, min_z, max_x, max_z]`).
pub(super) fn bake(
    core: &mut SimCore,
    area: [f32; 4],
    level: Level,
) -> Outcome<(Vec<TileKey>, Vec<TilePayload>)> {
    let (a, c) = (
        TileKey::at(f64::from(area[0]), f64::from(area[1])),
        TileKey::at(f64::from(area[2]), f64::from(area[3])),
    );
    let keys: Vec<TileKey> = (a.x..=c.x)
        .flat_map(|x| (a.z..=c.z).map(move |z| TileKey { x, z }))
        .collect();
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let mut payloads = Vec::new();
    bake_tiles(
        &core.heightmap,
        &core.transit_network.roadbed,
        &core.allocator,
        &keys,
        level,
        &mut payloads,
    )
    .map_err(|e| format!("bake: {e:?}"))?;
    Ok((keys, payloads))
}

fn tiles(core: &mut SimCore, area: Option<[f32; 4]>, level: Level) -> Outcome<(Vec<Value>, Value)> {
    let Some(area) = area.or_else(|| town_box(core)) else {
        return Ok((Vec::new(), json!({"tiles": 0})));
    };
    let (keys, payloads) = bake(core, area, level)?;
    let mut all = Vec::new();
    let rows: Vec<Value> = keys
        .iter()
        .zip(&payloads)
        .map(|(key, payload)| {
            let bytes = payload_bytes(payload);
            all.extend_from_slice(&bytes);
            let tallest = payload
                .pad_walls
                .iter()
                .map(|f| (f.top[0] - f.bottom[0]).max(f.top[1] - f.bottom[1]))
                .fold(0.0f32, f32::max);
            let stats = &payload.stats;
            json!({"tile": [key.x, key.z], "sha256": sha256(&bytes), "graded": payload.graded,
                "walls": payload.walls.len(), "pad_walls": payload.pad_walls.len(),
                "tallest_pad_wall": tallest, "pad_marks": stats.pad_marks,
                "pad_fallback": stats.pad_fallback, "pad_strips": stats.pad_strips,
                "pad_ends": stats.pad_ends, "pad_ends_skipped": stats.pad_ends_skipped,
                "pad_ends_at_side": stats.pad_ends_at_side, "pad_sides": stats.pad_sides})
        })
        .collect();
    let origin = |k: &TileKey| [k.x as f64 * TILE_M, k.z as f64 * TILE_M];
    let summary = json!({"tiles": rows.len(), "box": area,
        "first_origin": keys.first().map(origin), "sha256": sha256(&all)});
    Ok((rows, summary))
}

// `--box X0,Z0,X1,Z1`.
pub(super) fn area_arg(args: &Args) -> Outcome<Option<[f32; 4]>> {
    let Some(text) = args.value("--box") else {
        return Ok(None);
    };
    let values: Vec<f32> = text.split(',').filter_map(|v| v.parse().ok()).collect();
    match values.as_slice() {
        &[a, b, c, d] => Ok(Some([a.min(c), b.min(d), a.max(c), b.max(d)])),
        _ => Err(format!("--box expects X0,Z0,X1,Z1, not '{text}'").into()),
    }
}

/// `query SAVE KIND [--packs LIST] [--free-lots] [--bulldoze I,J] [--at T] [--speed S]
/// [--box ..] [--where ..]`.
pub(super) fn command(args: &Args) -> Outcome<(String, i32)> {
    args.known(&["--packs", "--bulldoze", "--box", "--where", "--rows", "--at", "--speed", "--days", "--trip"])?;
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let save = resolve(&cwd, args.positional(1, "save")?);
    let kind = args.positional(
        2,
        "query (summary, buildings, lots, ways, yards, tiles[_gl1|_gl2], agents, trips, day, parcels, land)",
    )?;
    if !QUERIES.contains(&kind) {
        return Err(Failure::missing_query(kind));
    }
    let (entries, _) = load_packs(&save_packs(args, &save)?, &cwd)?;
    let mut core = load_save(&save, &entries)?;
    let mut clock = save_clock(&save);
    let mut ops: Vec<Value> = Vec::new();
    let mut bulldoze: Vec<usize> = args
        .list("--bulldoze")
        .iter()
        .map(|i| i.parse().map_err(|_| format!("--bulldoze expects indices, not '{i}'")))
        .collect::<Result<_, _>>()?;
    // Highest first, so each index names the building it named in the save.
    bulldoze.sort_unstable_by(|a, b| b.cmp(a));
    ops.extend(bulldoze.iter().map(|i| Value::from(format!("bulldoze:{i}"))));
    if args.switch("--free-lots") {
        ops.push("free_lots".into());
    }
    let mut report = Vec::new();
    Stage { core: &mut core, lots: &[], clock: &mut clock, report: &mut report }.apply(&ops)?;
    if let Some(at) = args.value("--at") {
        let speed = args
            .value("--speed")
            .map(|s| s.parse::<f32>().map_err(|_| format!("--speed expects a multiplier, not '{s}'")))
            .transpose()?;
        super::stage::run_to(&mut core, &mut clock, &super::stage::RunTo::at(at, speed)?)?;
    }
    // `--zoned-blocks` (round U1) is a no-op alias since round U2b: the book holds the zoned
    // blocks of open land, and the rows without it list them
    let _ = args.switch("--zoned-blocks");
    let (rows, summary) = if kind == "happiness" {
        let question = happiness::Question::parse(args.value("--days"), &args.list("--trip"))?;
        happiness::happiness(&mut core, &mut clock, question)?
    } else if kind == "parcels" && args.switch("--all-blocks") {
        parcels::parcels(&mut core, area_arg(args)?, true)
    } else {
        run(&mut core, &clock, kind, args.switch("--bits"), area_arg(args)?)?
    };
    let filters = filters(args)?;
    let rows: Vec<Value> = rows.into_iter().filter(|r| passes(r, &filters)).collect();
    let mut summary = summary;
    summary["query"] = kind.into();
    summary["rows"] = rows.len().into();
    Ok((answer(args, &rows, &summary, &["building", "lot", "tile", "agent", "day", "asset", "verdict", "state", "kind", "parcel", "built"])?, 0))
}

