// SPDX-License-Identifier: GPL-3.0-or-later

//! Lawn setbacks on the `TERRAIN-82` hillside fixture (`BUILD-05` round L1): test-only 10 m
//! setback versions of `rowhouse_1`, `rowhouse_2` (4 x 3 cells) and `machinery_factory_1`
//! (5 x 4, its yard as the probe left it), each with its walk or drive across the lawn marked
//! `setback` (`hillside-setback-kinds.json`), on streets climbing up to 25 %, level and 10 %
//! across, on both sides. A built site's drive or walk lies on one eased ramp whose steepest
//! grade is within the cap, sampled every 0.5 m along its centreline and both edges from the
//! sidewalk into the yard: no step steeper than the cap, no grade change between neighbouring
//! steps above 8 points, no wall face at its sides.

use super::hillside_kinds::{
    hillside_street, measure_site, own_walls, place_kind, tiles_about, walls,
};
use super::*;
use crate::simulation::buildings::allocator::{SETBACK_RAMP_CAP_OVERRIDE, setback_ramp_cap};
use crate::simulation::terrain::graded::{TileKey, eased_steepest_grade};
use std::collections::HashMap;
use std::sync::atomic::Ordering;

// The sampling step along the drive, metres.
const STEP_M: f32 = 0.5;
// The largest grade change allowed between neighbouring steps.
const GRADE_CHANGE: f32 = 0.08;
// How far outside its edges the ground beside the drive is read, metres.
const BESIDE_M: f32 = 0.1;

#[derive(serde::Deserialize)]
struct Kinds {
    assets: Vec<Kind>,
}

#[derive(serde::Deserialize)]
struct Kind {
    pack: String,
    manifest: String,
    bounds: HashMap<String, [[f32; 3]; 2]>,
}

// Registers the setback versions; returns their qualified ids.
fn register_setback_kinds(core: &mut SimCore) -> Vec<String> {
    let kinds: Kinds = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../benchmarks/fixtures/kuopio-terrain/hillside-setback-kinds.json"
    )))
    .unwrap();
    kinds
        .assets
        .into_iter()
        .map(|kind| {
            let mut manifest: AssetManifest = toml::from_str(&kind.manifest).unwrap();
            manifest.validate().expect("a valid setback manifest");
            for part in &mut manifest.mesh_parts {
                part.imported_bounds = Some(kind.bounds[&part.name]);
            }
            let id = manifest.qualified_id(&kind.pack);
            core.allocator
                .registry
                .register(&kind.pack, manifest, String::new());
            id
        })
        .collect()
}

// What a built site's setback drive or walk measures, sampled every `STEP_M` from 0.5 m out on
// the sidewalk to 2.5 m into the yard along its centreline and both edges (5 cm inside).
#[derive(Debug, Default, serde::Serialize)]
struct Profile {
    // The pad's height less the road edge's at the ramp's middle ruling, and the ruling's length.
    fall_m: f32,
    run_m: f32,
    // The steepest eased grade of its rulings.
    ruling_grade: f32,
    // Over the three lines: the steepest step, the largest grade change between neighbouring
    // steps, and the largest at the road end (the first 2.5 m) and the yard end (the last).
    steepest_step: f32,
    largest_change: f32,
    road_end_change: f32,
    yard_end_change: f32,
    // Across its width: the fall from edge to edge over the width at the road edge, and the
    // largest anywhere along it.
    cross_fall_road: f32,
    cross_fall_max: f32,
    // The largest height difference between an edge and the ground `BESIDE_M` outside it.
    edge_step_m: f32,
    // Each line's grades (one edge, the centreline, the other edge), road end first.
    grades: [Vec<f32>; 3],
}

// The setback ramp of site `idx` measured on the drawn ground. `None` without exactly one eased
// ramp.
fn setback_profile(core: &mut SimCore, idx: usize) -> Option<Profile> {
    let site = &core.allocator.building_sites[idx];
    let mut eased = site.ramps.iter().filter(|ramp| ramp.eased);
    let ramp = eased.next()?;
    if eased.next().is_some() {
        return None;
    }
    let support = site.support_height_m;
    let facing = ramp.facing.normalized();
    let first = ramp.rulings[0];
    let across = (ramp.rulings[ramp.rulings.len() - 1].pad - first.pad).normalized();
    let along = |p: Vector2| (p - first.pad).dot(across);
    // The ramp's pad point, road point and road height at `s` across, between its rulings.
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
    // The paving's extent across (the ramp reaches past it by its shoulders).
    let paving = site.surfaces.iter().find(|surface| surface.setback)?;
    let (p0, p1) = paving
        .vertices_world
        .iter()
        .map(|&p| along(p))
        .fold((f32::MAX, f32::MIN), |(a, b), s| (a.min(s), b.max(s)));
    let (s0, s1) = (p0 + 0.05, p1 - 0.05);
    let middle = at(0.5 * (s0 + s1));
    let mut profile = Profile {
        fall_m: support - middle.2,
        run_m: middle.0.distance_to(middle.1),
        ruling_grade: [s0, 0.5 * (s0 + s1), s1]
            .into_iter()
            .map(|s| {
                let (pad, road, height) = at(s);
                let fall = f64::from(height - support);
                eased_steepest_grade(fall, f64::from(pad.distance_to(road))) as f32
            })
            .fold(0.0, f32::max),
        ..Default::default()
    };
    // The paving's edges 5 cm inside and its centreline, each from 0.5 m past the road edge to
    // 2.5 m past the pad's.
    let lines = [s0, 0.5 * (s0 + s1), s1].map(|s| {
        let (pad, road, _) = at(s);
        (pad, road)
    });
    let length = lines
        .iter()
        .map(|(p, r)| p.distance_to(*r))
        .fold(0.0, f32::max);
    let steps = ((length + 3.0) / STEP_M).ceil() as usize;
    let mut heights = [vec![], vec![], vec![]];
    for (line, (_, road)) in heights.iter_mut().zip(lines) {
        let start = road + facing * 0.5;
        for k in 0..=steps {
            line.push(core.get_world_surface_height_internal(start - facing * (STEP_M * k as f32)));
        }
    }
    let ends = (2.5 / STEP_M) as usize;
    for (n, line) in heights.iter().enumerate() {
        let grades: Vec<f32> = line.windows(2).map(|w| (w[0] - w[1]) / STEP_M).collect();
        for (k, pair) in grades.windows(2).enumerate() {
            let change = (pair[1] - pair[0]).abs();
            profile.largest_change = profile.largest_change.max(change);
            if k < ends {
                profile.road_end_change = profile.road_end_change.max(change);
            }
            if k + ends + 1 >= grades.len() {
                profile.yard_end_change = profile.yard_end_change.max(change);
            }
        }
        profile.steepest_step = grades
            .iter()
            .fold(profile.steepest_step, |m, g| m.max(g.abs()));
        profile.grades[n] = grades;
    }
    let width = s1 - s0;
    for k in 0..=steps {
        let cross = (heights[2][k] - heights[0][k]).abs() / width;
        profile.cross_fall_max = profile.cross_fall_max.max(cross);
        if k == 1 {
            profile.cross_fall_road = cross;
        }
    }
    // The ground just outside each edge of the paving against the edge, along the ramp.
    for ((edge_pad, edge_road), out) in [(lines[0], -across), (lines[2], across)] {
        let run = edge_pad.distance_to(edge_road);
        let count = (run / STEP_M).floor() as usize;
        for k in 1..count {
            let on = edge_road - facing * (STEP_M * k as f32);
            let step = (core.get_world_surface_height_internal(on + out * (BESIDE_M + 0.05))
                - core.get_world_surface_height_internal(on))
            .abs();
            profile.edge_step_m = profile.edge_step_m.max(step);
        }
    }
    Some(profile)
}

// One placement of `asset` on side `side` of a street climbing `climb` and `across`: the refusal,
// or the site's measures, its own wall faces and the steepest of its ramps' rulings.
fn place_and_measure(
    asset: &str,
    climb: f32,
    across: f32,
    side: f32,
) -> Result<(f32, Profile, usize, f32), String> {
    let mut core = hillside_street(climb, across);
    register_setback_kinds(&mut core);
    let tiles: Vec<TileKey> = tiles_about([-60.0, -70.0, 60.0, 70.0]);
    let before = walls(&mut core, &tiles);
    let idx = place_kind(&mut core, asset, side)?;
    let (_, dropped, _, _) = measure_site(&mut core, idx);
    assert!(!dropped, "{asset}: the 1:2 rule dropped a ruling");
    let support = core.allocator.buildings[idx].support_height_m;
    let profile = setback_profile(&mut core, idx)
        .unwrap_or_else(|| panic!("{asset}: not one eased setback ramp"));
    let (count, tallest) = own_walls(&before, &walls(&mut core, &tiles));
    Ok((support, profile, count, tallest))
}

// The grades the fixture's streets climb for the setback versions.
const SETBACK_CLIMBS: [f32; 9] = [0.0, 0.04, 0.08, 0.12, 0.15, 0.16, 0.20, 0.24, 0.25];

// The steepest street each setback version builds on at the shipped cap (12 %), both sides,
// level and 10 % across: the rowhouses' walks cost them nothing (the pad shifts within its
// street), the factory's 6 m drive stops it at 15 % with the cap's own refusal; every built
// one's drive or walk is smooth within the cap and raises no wall.
#[test]
fn setback_versions_build_on_the_hillside() {
    let ids = register_setback_kinds(&mut test_core());
    let cap = setback_ramp_cap() as f32;
    let steepest = |asset: &str| match asset.rsplit(':').next().unwrap() {
        "building.residential.rowhouse_1_setback10" => 0.24,
        "building.residential.rowhouse_2_setback10" => 0.25,
        _ => 0.15,
    };
    for across in [0.0, 0.1] {
        for climb in SETBACK_CLIMBS {
            for asset in &ids {
                for side in [1.0, -1.0] {
                    let label = format!(
                        "climb {:.0} % across {:.0} % side {side:+} {asset}",
                        climb * 100.0,
                        across * 100.0
                    );
                    let placed = place_and_measure(asset, climb, across, side);
                    match &placed {
                        Err(reason) => {
                            eprintln!("BUILD-05 {label}: refused {reason}");
                            // The factory's drive, not its road, refuses it on the next grades.
                            if climb == 0.16 && asset.contains("factory") {
                                assert_eq!(reason, "SetbackRampTooSteep", "{label}");
                            }
                        }
                        Ok((support, p, walls, tallest)) => {
                            eprintln!(
                                "BUILD-05 {label}: built, support {support:.2}, ruling grade \
                                 {:.1} %, steepest step {:.1} %, change {:.1} pt, cross {:.1} %, \
                                 edge step {:.3} m, {walls} own walls (tallest {tallest:.3} m)",
                                p.ruling_grade * 100.0,
                                p.steepest_step * 100.0,
                                p.largest_change * 100.0,
                                p.cross_fall_max * 100.0,
                                p.edge_step_m,
                            );
                            assert!(p.ruling_grade <= cap + 1.0e-4, "{label}: {p:?}");
                            assert!(p.steepest_step <= cap + 0.005, "{label}: {p:?}");
                            assert!(p.largest_change <= GRADE_CHANGE, "{label}: {p:?}");
                            assert!(*tallest <= 0.05 + 0.001, "{label}: walls {tallest}");
                        }
                    }
                    assert_eq!(placed.is_ok(), climb <= steepest(asset), "{label}");
                }
            }
        }
    }
}

// The setback versions under each cap the user chooses from (`BUILD-05` round L1): 12 %, 15 %
// and none, on streets climbing every 1 % to 26 %, level and 10 % across, both sides. One JSON
// line a placement into `SETBACK_OUT`.
#[test]
#[ignore = "BUILD-05 round L1 cap matrix; SETBACK_OUT"]
fn setback_cap_matrix() {
    use std::io::Write;
    let out = std::env::var("SETBACK_OUT").expect("SETBACK_OUT");
    let mut file = std::fs::File::create(out).unwrap();
    let ids = register_setback_kinds(&mut test_core());
    let climbs: Vec<f32> = (0..=26).map(|k| k as f32 * 0.01).collect();
    for cap in [0.12f64, 0.15, f64::INFINITY] {
        SETBACK_RAMP_CAP_OVERRIDE.store(cap.to_bits(), Ordering::Relaxed);
        for across in [0.0f32, 0.1] {
            for &climb in &climbs {
                for asset in &ids {
                    for side in [1.0f32, -1.0] {
                        let mut row = serde_json::json!({ "cap": if cap.is_finite() { cap } else { -1.0 },
                            "asset": asset, "climb": climb, "across": across, "side": side });
                        match place_and_measure(asset, climb, across, side) {
                            Err(reason) => row["refused"] = reason.into(),
                            Ok((support, profile, walls, tallest)) => {
                                row["support"] = support.into();
                                row["profile"] = serde_json::to_value(&profile).unwrap();
                                row["own_walls"] = walls.into();
                                row["tallest_wall"] = tallest.into();
                            }
                        }
                        eprintln!("BUILD-05 matrix {row}");
                        writeln!(file, "{row}").unwrap();
                    }
                }
            }
        }
    }
    SETBACK_RAMP_CAP_OVERRIDE.store(0, Ordering::Relaxed);
}
