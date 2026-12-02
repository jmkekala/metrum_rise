// SPDX-License-Identifier: GPL-3.0-or-later

//! `views SAVE`: camera views of a save's lots and ground, the ones the rounds' stills took (the
//! `views.py` copies): per lot `street` (from the far sidewalk), `oblique` (from about 35 m up
//! the street), `drive` (a setback drive or walk from its side and from its gate); `overview`
//! (the town from the north and the south), `wall@D` (the tallest walled pad face from `D`
//! metres on its low side), `point:X:Z@D`, `local:NAME:EX:EZ:EH:TX:TZ:TH` (per lot, an eye
//! and a target in the lot's own metres: `right` x, `facing` z from the lot's centre, each
//! height above the drawn ground), and per building the walker stills' views (`PARK-40`):
//! `walkers` (beside its door leg's middle, and low on the street looking back up the leg) and
//! `yard` (across its yard walks, and from above). A scene's save takes its lots from
//! `NAME.scene.json` beside it, refused lots too; any other save its buildings' lots. Each view
//! is world coordinates (`eye`, `target`, heights absolute) and the stills scripts'
//! `name:cx,cz,eye,tx,tz,at` form (heights above the drawn ground); a lot's view also names its
//! `lot` (scene lot or building index), `verdict` and `kind` (the preset, or the `local` name).

use super::output::answer;
use super::packs::{load_packs, resolve};
use super::query::{LotFrame, bake, load_save, save_packs, town_box};
use super::{Args, Outcome};
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::street_scene::{door_line, point_along, yard_places};
use crate::simulation::terrain::graded::{Level, TILE_M};
use godot::prelude::Vector2;
use serde_json::{Value, json};

// One view: eye and target in plan, each with its height above the drawn ground; a lot's view
// names its lot and verdict, `kind` the preset that made it.
struct View {
    name: String,
    kind: String,
    lot: Option<(usize, String)>,
    eye: (Vector2, f32),
    target: (Vector2, f32),
}

impl View {
    fn plain(name: String, kind: &str, eye: (Vector2, f32), target: (Vector2, f32)) -> Self {
        Self { name, kind: kind.to_owned(), lot: None, eye, target }
    }
}

impl View {
    fn row(&self, core: &SimCore) -> Value {
        let world = |(p, h): (Vector2, f32)| [p.x, core.get_world_surface_height_internal(p) + h, p.y];
        let (e, t) = (self.eye, self.target);
        let mut row = json!({"name": self.name, "kind": self.kind, "eye": world(e), "target": world(t),
            "h": format!("{}:{:.2},{:.2},{:.1},{:.2},{:.2},{:.1}", self.name, e.0.x, e.0.y, e.1, t.0.x, t.0.y, t.1)});
        if let Some((lot, verdict)) = &self.lot {
            row["lot"] = json!(lot);
            row["verdict"] = json!(verdict);
        }
        row
    }
}

// The views of one lot named `name`; `drive_x` is its setback drive or walk's centre across,
// asset-local x (the asset's +x is `right`).
fn lot_views(lot: &Lot, presets: &[String]) -> Outcome<Vec<View>> {
    let LotFrame { centre, front, facing, right, depth } = lot.frame;
    let mut views = Vec::new();
    let mut view = |kind: &str, eye: (Vector2, f32), target: (Vector2, f32)| {
        views.push(View {
            name: format!("{}_{kind}", lot.name),
            kind: kind.to_owned(),
            lot: Some((lot.index, lot.verdict.clone())),
            eye,
            target,
        });
    };
    let has = |p: &str| presets.iter().any(|q| q == p);
    if has("street") {
        view("street", (front + facing * 19.0, 1.7), (centre, 3.0));
    }
    if has("oblique") {
        view("oblique", (front + facing * 26.0 + right * 22.0, 16.0), (front - facing * (depth * 0.35), 2.0));
    }
    if let (true, Some(x)) = (has("drive"), lot.drive_x) {
        let gate = front + right * x;
        let middle = gate - facing * 5.0;
        let side = if x > 0.0 { -1.0 } else { 1.0 };
        view("drive_side", (middle + right * (8.0 * side), 1.6), (middle, 0.3));
        view("drive_gate", (gate + facing * 6.0, 1.7), (gate - facing * 12.0, 0.5));
    }
    for preset in presets {
        let Some(rest) = preset.strip_prefix("local:") else { continue };
        let (kind, numbers) = rest.split_once(':').unwrap_or((rest, ""));
        let values: Vec<f32> = numbers.split(':').filter_map(|v| v.parse().ok()).collect();
        let &[ex, ez, eh, tx, tz, th] = values.as_slice() else {
            return Err(format!("local:NAME:EX:EZ:EH:TX:TZ:TH (six numbers), not '{preset}'").into());
        };
        // The lot's own metres: x along `right`, z along `facing`, from the lot's centre.
        let local = |x: f32, z: f32| centre + right * x + facing * z;
        view(kind, (local(ex, ez), eh), (local(tx, tz), th));
    }
    Ok(views)
}

// A lot views are taken of: its index (scene lot or building), short name, verdict, frame and
// setback drive or walk's centre across (asset-local x, the asset's +x is `right`).
struct Lot {
    index: usize,
    name: String,
    verdict: String,
    frame: LotFrame,
    drive_x: Option<f32>,
}

// The lots views are taken of: a scene's lots (built or refused) from `NAME.scene.json` beside
// the save, else the save's buildings.
fn lots(core: &SimCore, scene: Option<&Value>, buildings: Option<&[usize]>) -> Vec<Lot> {
    let short = |id: &str| id.rsplit(['.', ':']).next().unwrap_or(id).to_owned();
    let point = |v: &Value| Vector2::new(v[0].as_f64().unwrap_or(0.0) as f32, v[1].as_f64().unwrap_or(0.0) as f32);
    let mut out: Vec<Lot> = match scene.and_then(|s| s["lots"].as_array()) {
        Some(rows) => rows
            .iter()
            .enumerate()
            .map(|(k, row)| {
                let frame = LotFrame::new(point(&row["centre"]), point(&row["facing"]), row["depth"].as_f64().unwrap_or(0.0) as f32);
                Lot {
                    index: k,
                    name: short(row["asset"].as_str().unwrap_or("lot")),
                    verdict: row["verdict"].as_str().unwrap_or("").to_owned(),
                    frame,
                    drive_x: row["drive_x"].as_f64().map(|x| x as f32),
                }
            })
            .collect(),
        None => (0..core.allocator.buildings.len())
            .map(|idx| {
                let asset = &core.allocator.buildings[idx].asset_id;
                let drive_x = core
                    .allocator
                    .registry
                    .get(asset)
                    .and_then(|entry| entry.manifest.site_surfaces.iter().find(|s| s.setback))
                    .map(|s| s.vertices.iter().map(|v| v[0]).sum::<f32>() / s.vertices.len() as f32);
                Lot { index: idx, name: short(asset), verdict: "built".into(), frame: LotFrame::of_building(core, idx), drive_x }
            })
            .collect(),
    };
    if let Some(keep) = buildings {
        out.retain(|lot| keep.contains(&lot.index));
    }
    let names: Vec<String> = out.iter().map(|lot| lot.name.clone()).collect();
    for lot in &mut out {
        if names.iter().filter(|n| **n == lot.name).count() > 1 {
            lot.name = format!("{}_{}", lot.name, lot.index);
        }
    }
    out
}

// The tallest walled pad face over `area`, world ends.
fn tallest_pad_wall(core: &mut SimCore, area: [f32; 4]) -> Outcome<Option<(Vector2, Vector2, f32)>> {
    let (keys, payloads) = bake(core, area, Level::Gl0)?;
    let mut best: Option<(Vector2, Vector2, f32)> = None;
    for (key, payload) in keys.iter().zip(&payloads) {
        let origin = Vector2::new((f64::from(key.x) * TILE_M) as f32, (f64::from(key.z) * TILE_M) as f32);
        for face in &payload.pad_walls {
            let height = (face.top[0] - face.bottom[0]).max(face.top[1] - face.bottom[1]);
            if best.is_none_or(|(_, _, h)| height > h) {
                let a = origin + Vector2::new(face.a[0], face.a[1]);
                let b = origin + Vector2::new(face.b[0], face.b[1]);
                best = Some((a, b, height));
            }
        }
    }
    Ok(best)
}

// The walker stills' views of building `idx` on lot `lot`, named `name` (`PARK-40` rounds W2
// and W3).
fn walker_views(core: &SimCore, idx: usize, lot: usize, name: &str, presets: &[String]) -> Vec<View> {
    let mut views = Vec::new();
    let view = |name: String, kind: &str, eye, target| View { lot: Some((lot, "built".into())), ..View::plain(name, kind, eye, target) };
    let facing = core.allocator.buildings[idx].facing_dir;
    let across = Vector2::new(facing.y, -facing.x);
    if presets.iter().any(|p| p == "walkers") {
        // Beside the leg's middle, 9 m off it and 5 m up; low on the street looking back up it.
        let line = door_line(core, idx);
        let mid = point_along(&line, 0.5);
        let low = line[line.len() - 1] + facing * 5.0 + across * 2.0;
        views.push(view(format!("{name}_walkers"), "walkers", (mid + across * 9.0 + facing * 3.0, 5.0), (mid, 0.8)));
        views.push(view(format!("{name}_slope"), "walkers", (low, 1.7), (point_along(&line, 0.6), 1.0)));
    }
    let places = yard_places(core, idx);
    if let (true, Some(bay)) = (
        presets.iter().any(|p| p == "yard"),
        places.get(places.len() / 2).and_then(|&p| core.parking.yard_path(p, true)),
    ) {
        // Between the door and the middle place's bay: from the side, and from above.
        let mid = (core.allocator.entrances[idx].door_pos + bay.as_slice()[0]) * 0.5;
        views.push(view(format!("{name}_yard"), "yard", (mid + across * 16.0 + facing * 4.0, 7.0), (mid, 0.8)));
        views.push(view(format!("{name}_yard_high"), "yard", (mid + facing * 22.0, 18.0), (mid, 0.5)));
    }
    views
}

/// The views of `presets` on `core` (its lots from `scene` when given); `buildings` limits the
/// per-lot views to those lots (scene lots or buildings by index).
fn views(core: &mut SimCore, scene: Option<&Value>, presets: &[String], buildings: Option<&[usize]>) -> Outcome<Vec<Value>> {
    let mut views = Vec::new();
    for lot in lots(core, scene, buildings) {
        views.extend(lot_views(&lot, presets)?);
    }
    // Per building, its lot as the per-lot views count lots: a scene's lot row, else the index.
    let rows = scene.and_then(|s| s["lots"].as_array());
    for idx in 0..core.allocator.buildings.len() {
        let lot = rows
            .and_then(|rows| rows.iter().find(|r| r["building"].as_u64() == Some(idx as u64)))
            .and_then(|r| r["lot"].as_u64())
            .map_or(idx, |lot| lot as usize);
        if buildings.is_some_and(|keep| !keep.contains(&lot)) {
            continue;
        }
        let asset = &core.allocator.buildings[idx].asset_id;
        let name = asset.rsplit(['.', ':']).next().unwrap_or(asset).to_owned();
        views.extend(walker_views(core, idx, lot, &name, presets));
    }
    for preset in presets {
        if preset == "overview" {
            let Some(b) = town_box(core) else { continue };
            let centre = Vector2::new(0.5 * (b[0] + b[2]), 0.5 * (b[1] + b[3]));
            let extent = 0.5 * (b[2] - b[0]).max(b[3] - b[1]);
            for (name, dir) in [("overview_north", -1.0), ("overview_south", 1.0)] {
                views.push(View::plain(name.into(), "overview", (centre + Vector2::new(0.0, dir * extent * 1.1), extent * 0.7), (centre, 0.0)));
            }
        } else if let Some(distance) = preset.strip_prefix("wall@") {
            let distance: f32 = distance.parse().map_err(|_| format!("wall@D expects metres, not '{distance}'"))?;
            let Some(area) = town_box(core) else { continue };
            let Some((a, b, height)) = tallest_pad_wall(core, area)? else { continue };
            // On the face's low side (left of a -> b), 25 degrees off its normal.
            let along = (b - a).normalized();
            let normal = Vector2::new(-along.y, along.x).rotated(0.44);
            let middle = (a + b) * 0.5;
            let horizontal = distance * if distance > 30.0 { 0.94 } else { 1.0 };
            let eye = if distance <= 15.0 { 2.5 } else { distance * if distance <= 40.0 { 0.5 } else { 0.33 } };
            views.push(View::plain(format!("wall_{height:.1}m@{distance}"), "wall", (middle + normal * horizontal, eye), (middle, 0.5)));
        } else if let Some(rest) = preset.strip_prefix("point:") {
            let (at, distance) = rest.split_once('@').unwrap_or((rest, "30"));
            let values: Vec<f32> = at.split(':').filter_map(|v| v.parse().ok()).collect();
            let distance: f32 = distance.parse().map_err(|_| format!("point:X:Z@D expects metres, not '{distance}'"))?;
            let &[x, z] = values.as_slice() else {
                return Err(format!("point:X:Z@D, not '{preset}'").into());
            };
            let p = Vector2::new(x, z);
            views.push(View::plain(format!("point_{x}_{z}"), "point", (p + Vector2::new(0.0, distance), (distance * 0.5).max(1.7)), (p, 1.0)));
        } else if !["street", "oblique", "drive", "walkers", "yard"].contains(&preset.as_str()) && !preset.starts_with("local:") {
            return Err(format!("unknown preset '{preset}' (street, oblique, drive, local:NAME:EX:EZ:EH:TX:TZ:TH, overview, wall@D, point:X:Z@D, walkers, yard)").into());
        }
    }
    Ok(views.iter().map(|v| v.row(core)).collect())
}

/// `views SAVE [--packs LIST] [--preset LIST] [--buildings I,J] [--h]`.
pub(super) fn command(args: &Args) -> Outcome<(String, i32)> {
    args.known(&["--packs", "--preset", "--buildings", "--rows", "--where"])?;
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let save = resolve(&cwd, args.positional(1, "save")?);
    let (entries, _) = load_packs(&save_packs(args, &save)?, &cwd)?;
    let mut core = load_save(&save, &entries)?;
    let mut presets = args.list("--preset");
    if presets.is_empty() {
        presets = ["street", "oblique", "drive", "overview"].map(String::from).to_vec();
    }
    let buildings: Option<Vec<usize>> = match args.value("--buildings") {
        Some(_) => Some(
            args.list("--buildings")
                .iter()
                .map(|i| i.parse().map_err(|_| format!("--buildings expects indices, not '{i}'")))
                .collect::<Result<_, _>>()?,
        ),
        None => None,
    };
    let scene_path = save.with_extension("scene.json");
    let scene: Option<Value> = std::fs::read_to_string(&scene_path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok());
    let filters = super::output::filters(args)?;
    let rows: Vec<Value> = views(&mut core, scene.as_ref(), &presets, buildings.as_deref())?
        .into_iter()
        .filter(|row| super::output::passes(row, &filters))
        .collect();
    if args.switch("--h") {
        let joined: Vec<&str> = rows.iter().filter_map(|r| r["h"].as_str()).collect();
        return Ok((format!("{}\n", joined.join(";")), 0));
    }
    let summary = json!({"views": rows.len()});
    Ok((answer(args, &rows, &summary, &["name"])?, 0))
}
