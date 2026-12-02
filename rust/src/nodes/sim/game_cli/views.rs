// SPDX-License-Identifier: GPL-3.0-or-later

//! `views SAVE`: camera views of a save's lots and ground, the ones the rounds' stills took (the
//! `views.py` copies): per lot `street` (from the far sidewalk), `oblique` (from about 35 m up
//! the street), `drive` (a setback drive or walk from its side and from its gate); `overview`
//! (the town from the north and the south), `wall@D` (the tallest walled pad face from `D`
//! metres on its low side), `point:X:Z@D`, and per building the walker stills' views (`PARK-40`):
//! `walkers` (beside its door leg's middle, and low on the street looking back up the leg) and
//! `yard` (across its yard walks, and from above). A scene's save takes its lots from
//! `NAME.scene.json` beside it, refused lots too; any other save its buildings' lots. Each view
//! is world coordinates (`eye`, `target`, heights absolute) and the stills scripts'
//! `name:cx,cz,eye,tx,tz,at` form (heights above the drawn ground).

use super::output::answer;
use super::packs::{load_packs, resolve};
use super::query::{LotFrame, bake, load_save, save_packs, town_box};
use super::{Args, Outcome};
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::street_scene::{door_line, point_along, yard_places};
use crate::simulation::terrain::graded::TILE_M;
use godot::prelude::Vector2;
use serde_json::{Value, json};

// One view: eye and target in plan, each with its height above the drawn ground.
struct View {
    name: String,
    eye: (Vector2, f32),
    target: (Vector2, f32),
}

impl View {
    fn row(&self, core: &SimCore) -> Value {
        let world = |(p, h): (Vector2, f32)| [p.x, core.get_world_surface_height_internal(p) + h, p.y];
        let (e, t) = (self.eye, self.target);
        json!({"name": self.name, "eye": world(e), "target": world(t),
            "h": format!("{}:{:.2},{:.2},{:.1},{:.2},{:.2},{:.1}", self.name, e.0.x, e.0.y, e.1, t.0.x, t.0.y, t.1)})
    }
}

// The views of one lot named `name`; `drive_x` is its setback drive or walk's centre across,
// asset-local x (the asset's +x is `right`).
fn lot_views(lot: &LotFrame, drive_x: Option<f32>, name: &str, presets: &[String]) -> Vec<View> {
    let LotFrame { centre, front, facing, right, depth } = *lot;
    let mut views = Vec::new();
    let has = |p: &str| presets.iter().any(|q| q == p);
    if has("street") {
        views.push(View { name: format!("{name}_street"), eye: (front + facing * 19.0, 1.7), target: (centre, 3.0) });
    }
    if has("oblique") {
        views.push(View {
            name: format!("{name}_oblique"),
            eye: (front + facing * 26.0 + right * 22.0, 16.0),
            target: (front - facing * (depth * 0.35), 2.0),
        });
    }
    if let (true, Some(x)) = (has("drive"), drive_x) {
        let gate = front + right * x;
        let middle = gate - facing * 5.0;
        let side = if x > 0.0 { -1.0 } else { 1.0 };
        views.push(View { name: format!("{name}_drive_side"), eye: (middle + right * (8.0 * side), 1.6), target: (middle, 0.3) });
        views.push(View { name: format!("{name}_drive_gate"), eye: (gate + facing * 6.0, 1.7), target: (gate - facing * 12.0, 0.5) });
    }
    views
}

// The lots views are taken of: a scene's lots (built or refused) from `NAME.scene.json` beside
// the save, else the save's buildings. Each with its short name, frame and drive.
fn lots(core: &SimCore, scene: Option<&Value>, buildings: Option<&[usize]>) -> Vec<(String, LotFrame, Option<f32>)> {
    let short = |id: &str| id.rsplit(['.', ':']).next().unwrap_or(id).to_owned();
    let point = |v: &Value| Vector2::new(v[0].as_f64().unwrap_or(0.0) as f32, v[1].as_f64().unwrap_or(0.0) as f32);
    let mut out: Vec<(usize, String, LotFrame, Option<f32>)> = match scene.and_then(|s| s["lots"].as_array()) {
        Some(rows) => rows
            .iter()
            .enumerate()
            .map(|(k, row)| {
                let lot = LotFrame::new(point(&row["centre"]), point(&row["facing"]), row["depth"].as_f64().unwrap_or(0.0) as f32);
                (k, short(row["asset"].as_str().unwrap_or("lot")), lot, row["drive_x"].as_f64().map(|x| x as f32))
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
                (idx, short(asset), LotFrame::of_building(core, idx), drive_x)
            })
            .collect(),
    };
    if let Some(keep) = buildings {
        out.retain(|(k, ..)| keep.contains(k));
    }
    let names: Vec<String> = out.iter().map(|(_, n, ..)| n.clone()).collect();
    out.into_iter()
        .map(|(k, name, lot, drive)| {
            let shared = names.iter().filter(|n| **n == name).count() > 1;
            (if shared { format!("{name}_{k}") } else { name }, lot, drive)
        })
        .collect()
}

// The tallest walled pad face over `area`, world ends.
fn tallest_pad_wall(core: &mut SimCore, area: [f32; 4]) -> Outcome<Option<(Vector2, Vector2, f32)>> {
    let (keys, payloads) = bake(core, area)?;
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

// The walker stills' views of building `idx`, named `name` (`PARK-40` rounds W2 and W3).
fn walker_views(core: &SimCore, idx: usize, name: &str, presets: &[String]) -> Vec<View> {
    let mut views = Vec::new();
    let facing = core.allocator.buildings[idx].facing_dir;
    let across = Vector2::new(facing.y, -facing.x);
    if presets.iter().any(|p| p == "walkers") {
        // Beside the leg's middle, 9 m off it and 5 m up; low on the street looking back up it.
        let line = door_line(core, idx);
        let mid = point_along(&line, 0.5);
        let low = line[line.len() - 1] + facing * 5.0 + across * 2.0;
        views.push(View { name: format!("{name}_walkers"), eye: (mid + across * 9.0 + facing * 3.0, 5.0), target: (mid, 0.8) });
        views.push(View { name: format!("{name}_slope"), eye: (low, 1.7), target: (point_along(&line, 0.6), 1.0) });
    }
    let places = yard_places(core, idx);
    if let (true, Some(bay)) = (
        presets.iter().any(|p| p == "yard"),
        places.get(places.len() / 2).and_then(|&p| core.parking.yard_path(p, true)),
    ) {
        // Between the door and the middle place's bay: from the side, and from above.
        let mid = (core.allocator.entrances[idx].door_pos + bay.as_slice()[0]) * 0.5;
        views.push(View { name: format!("{name}_yard"), eye: (mid + across * 16.0 + facing * 4.0, 7.0), target: (mid, 0.8) });
        views.push(View { name: format!("{name}_yard_high"), eye: (mid + facing * 22.0, 18.0), target: (mid, 0.5) });
    }
    views
}

/// The views of `presets` on `core` (its lots from `scene` when given); `buildings` limits the
/// per-lot views to those lots (scene lots or buildings by index).
fn views(core: &mut SimCore, scene: Option<&Value>, presets: &[String], buildings: Option<&[usize]>) -> Outcome<Vec<Value>> {
    let mut views = Vec::new();
    for (name, lot, drive_x) in lots(core, scene, buildings) {
        views.extend(lot_views(&lot, drive_x, &name, presets));
    }
    for idx in (0..core.allocator.buildings.len()).filter(|i| buildings.is_none_or(|keep| keep.contains(i))) {
        let asset = &core.allocator.buildings[idx].asset_id;
        let name = asset.rsplit(['.', ':']).next().unwrap_or(asset).to_owned();
        views.extend(walker_views(core, idx, &name, presets));
    }
    for preset in presets {
        if preset == "overview" {
            let Some(b) = town_box(core) else { continue };
            let centre = Vector2::new(0.5 * (b[0] + b[2]), 0.5 * (b[1] + b[3]));
            let extent = 0.5 * (b[2] - b[0]).max(b[3] - b[1]);
            for (name, dir) in [("overview_north", -1.0), ("overview_south", 1.0)] {
                views.push(View {
                    name: name.into(),
                    eye: (centre + Vector2::new(0.0, dir * extent * 1.1), extent * 0.7),
                    target: (centre, 0.0),
                });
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
            views.push(View { name: format!("wall_{height:.1}m@{distance}"), eye: (middle + normal * horizontal, eye), target: (middle, 0.5) });
        } else if let Some(rest) = preset.strip_prefix("point:") {
            let (at, distance) = rest.split_once('@').unwrap_or((rest, "30"));
            let values: Vec<f32> = at.split(':').filter_map(|v| v.parse().ok()).collect();
            let distance: f32 = distance.parse().map_err(|_| format!("point:X:Z@D expects metres, not '{distance}'"))?;
            let &[x, z] = values.as_slice() else {
                return Err(format!("point:X:Z@D, not '{preset}'").into());
            };
            let p = Vector2::new(x, z);
            views.push(View { name: format!("point_{x}_{z}"), eye: (p + Vector2::new(0.0, distance), (distance * 0.5).max(1.7)), target: (p, 1.0) });
        } else if !["street", "oblique", "drive", "walkers", "yard"].contains(&preset.as_str()) {
            return Err(format!("unknown preset '{preset}' (street, oblique, drive, overview, wall@D, point:X:Z@D, walkers, yard)").into());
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
    let rows = views(&mut core, scene.as_ref(), &presets, buildings.as_deref())?;
    if args.switch("--h") {
        let joined: Vec<&str> = rows.iter().filter_map(|r| r["h"].as_str()).collect();
        return Ok((format!("{}\n", joined.join(";")), 0));
    }
    let summary = json!({"views": rows.len()});
    Ok((answer(args, &rows, &summary, &["name"])?, 0))
}
