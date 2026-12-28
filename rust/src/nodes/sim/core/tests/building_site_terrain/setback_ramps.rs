// SPDX-License-Identifier: GPL-3.0-or-later

//! Lawn setbacks on the `TERRAIN-82` hillside fixture (`BUILD-05`): the frozen test pack's
//! (`TOOLS-57`) 10 m setback designs `rowhouse_1` (4 x 3 cells), `machinery_factory_1` (5 x 4,
//! its yard redesigned in round L2) and `food_processing_factory_1` (6 x 4, its car places
//! behind the hall, round L3), and round L1's 3 m and 5 m test versions (test-only manifests
//! `assets/test_pack/setback_versions.json`), each with its walk or drive across the lawn
//! marked `setback`, on streets climbing up to 25 %, level and 10 %
//! across, on both sides. A built site's drive or walk lies on one eased ramp whose steepest
//! grade is within the cap, sampled every 0.5 m along its centreline and both edges from the
//! sidewalk into the yard: no step steeper than the cap, no grade change between neighbouring
//! steps above 8 points, no wall face at its sides.

use super::hillside_kinds::{
    hillside_street, measure_site, own_walls, place_kind, tiles_about, walls,
};
use super::*;
use crate::simulation::buildings::allocator::{SETBACK_RAMP_CAP_OVERRIDE, setback_ramp_cap};
use crate::nodes::sim::core::street_scene::register_entries;
use crate::assets::test_pack::hillside_setback_entries;
use crate::simulation::terrain::graded::{TileKey, eased_steepest_grade};
use std::sync::atomic::Ordering;

// The sampling step along the drive, metres.
const STEP_M: f32 = 0.5;
// The largest grade change allowed between neighbouring steps.
const GRADE_CHANGE: f32 = 0.08;
// How far outside its edges the ground beside the drive is read, metres.
const BESIDE_M: f32 = 0.1;

// Registers the setback versions; returns their qualified ids.
pub(super) fn register_setback_kinds(core: &mut SimCore) -> Vec<String> {
    register_entries(core, hillside_setback_entries())
}

// [`register_setback_kinds`] with each version made an explicit asset (`make_explicit`,
// `PARCEL-12` round EX): a building on a parcel takes a generated plot, so the tests of a
// version's own authored setback, drive, walk and yard place it through the explicit tool,
// which keeps its site.
pub(super) fn register_explicit_setback_kinds(core: &mut SimCore) -> Vec<String> {
    let entries = hillside_setback_entries().map(|entries| {
        entries
            .into_iter()
            .map(|(pack, mut manifest, dir)| {
                crate::nodes::sim::core::street_scene::make_explicit(&mut manifest);
                (pack, manifest, dir)
            })
            .collect()
    });
    register_entries(core, entries)
}

// What a built site's setback drive or walk measures, sampled every `STEP_M` from 0.5 m out on
// the sidewalk to 2.5 m into the yard along its centreline and both edges (5 cm inside).
#[derive(Debug, Default, serde::Serialize)]
struct Profile {
    // The paving's width across.
    width_m: f32,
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
    // On the centreline within the ramp: the largest difference between the drawn surface and
    // the exact eased profile; a car's support pose there (`vehicle_ground_pose_exact`, heading
    // in) less the drawn surface under it, its least and greatest, and its largest change between
    // neighbouring steps.
    drawn_vs_exact_m: f32,
    pose_gap_m: [f32; 2],
    pose_gap_jump_m: f32,
    // How far the walker's straight leg from the door to the kerb (`MODE_WALK`, `door_pos` to
    // `curb_pos`) strays from the paving between the pad's edge and the road's, sampled every
    // 0.25 m; 0 on it.
    walk_off_m: f32,
    // The building's loading docks the lot proof kept (`PlaceSource::Dock`), and its car bays
    // (`PlaceSource::Building`).
    docks: usize,
    bays: usize,
}

// A point's distance from a polygon: 0 inside. O(corners).
pub(in crate::nodes::sim::core::tests) fn polygon_distance(p: Vector2, polygon: &[Vector2]) -> f32 {
    let n = polygon.len();
    let mut inside = false;
    let mut nearest = f32::INFINITY;
    for i in 0..n {
        let (a, b) = (polygon[i], polygon[(i + 1) % n]);
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            inside = !inside;
        }
        let ab = b - a;
        let t = ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
        nearest = nearest.min(p.distance_to(a + ab * t));
    }
    if inside { 0.0 } else { nearest }
}

// Each setback ramp of site `idx` measured on the drawn ground, in the order of its setback
// surfaces. `None` unless each setback surface has one eased ramp.
fn setback_profiles(core: &mut SimCore, idx: usize) -> Option<Vec<Profile>> {
    let site = &core.allocator.building_sites[idx];
    let ramps = site.ramps.iter().filter(|ramp| ramp.eased).count();
    if ramps == 0 || ramps != site.surfaces.iter().filter(|s| s.setback).count() {
        return None;
    }
    (0..ramps).map(|which| setback_profile(core, idx, which)).collect()
}

// Site `idx`'s eased ramp `which` and its paving, the setback surface `which`, measured on the
// drawn ground.
fn setback_profile(core: &mut SimCore, idx: usize, which: usize) -> Option<Profile> {
    let site = &core.allocator.building_sites[idx];
    let ramp = site.ramps.iter().filter(|ramp| ramp.eased).nth(which)?;
    let support = site.support_height_m;
    let paving = site.surfaces.iter().filter(|surface| surface.setback).nth(which)?;
    let paving_world = paving.vertices_world.clone();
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
    let (p0, p1) = paving
        .vertices_world
        .iter()
        .map(|&p| along(p))
        .fold((f32::MAX, f32::MIN), |(a, b), s| (a.min(s), b.max(s)));
    let (s0, s1) = (p0 + 0.05, p1 - 0.05);
    let middle = at(0.5 * (s0 + s1));
    let mut profile = Profile {
        width_m: p1 - p0,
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
    // The centreline against the exact eased profile, and a car's pose on it.
    let (pad_c, road_c, height_c) = at(0.5 * (s0 + s1));
    let run_c = pad_c.distance_to(road_c);
    let mut last_gap: Option<f32> = None;
    let reach = core.vehicle_contact_reach_m();
    profile.pose_gap_m = [f32::INFINITY, f32::NEG_INFINITY];
    let heading = Vector3::new(-facing.x, 0.0, -facing.y);
    for k in 0..=steps {
        let p = road_c + facing * 0.5 - facing * (STEP_M * k as f32);
        let drawn = core.get_world_surface_height_internal(p);
        let x = (p - pad_c).dot(facing);
        if (0.0..=run_c).contains(&x) {
            let fraction = crate::simulation::terrain::graded::eased_fraction(
                f64::from(x),
                f64::from(run_c),
            ) as f32;
            let exact = support + fraction * (height_c - support);
            profile.drawn_vs_exact_m = profile.drawn_vs_exact_m.max((drawn - exact).abs());
        }
        // Every wheel on the ramp or the pad: a car whose rear wheels stand on the sidewalk or
        // the carriageway beyond it rides the kerb, not the ramp.
        if x > run_c - reach {
            continue;
        }
        let gap = core.vehicle_ground_pose_exact(0, p, heading).0 - drawn;
        profile.pose_gap_m = [profile.pose_gap_m[0].min(gap), profile.pose_gap_m[1].max(gap)];
        if let Some(last) = last_gap {
            profile.pose_gap_jump_m = profile.pose_gap_jump_m.max((gap - last).abs());
        }
        last_gap = Some(gap);
    }
    // The walker's door-to-kerb leg across the setback, between the pad's edge and the road's.
    let entrance = &core.allocator.entrances[idx];
    let (door, curb) = (entrance.door_pos, entrance.curb_pos);
    let leg = curb - door;
    let samples = (leg.length() / 0.25).ceil().max(1.0) as usize;
    for k in 0..=samples {
        let p = door + leg * (k as f32 / samples as f32);
        let depth = (p - pad_c).dot(facing);
        if depth > 0.0 && depth < run_c {
            profile.walk_off_m = profile.walk_off_m.max(polygon_distance(p, &paving_world));
        }
    }
    let handle = core.allocator.building_handles.handle(idx).to_bits();
    for (source, _, _) in core.parking.every_place() {
        use crate::simulation::parking::PlaceSource;
        match source {
            PlaceSource::Dock { building, .. } if building == handle => profile.docks += 1,
            PlaceSource::Building { building, .. } if building == handle => profile.bays += 1,
            _ => {}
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
) -> Result<(f32, Vec<Profile>, usize, f32), String> {
    let mut core = hillside_street(climb, across);
    register_explicit_setback_kinds(&mut core);
    let tiles: Vec<TileKey> = tiles_about([-60.0, -70.0, 60.0, 70.0]);
    let before = walls(&mut core, &tiles);
    // the setback versions' authored drives and walks: the explicit copies keep them
    let idx = place_kind(&mut core, asset, side)?;
    let (_, dropped, _, _) = measure_site(&mut core, idx);
    assert!(!dropped, "{asset}: the 1:2 rule dropped a ruling");
    let support = core.allocator.buildings[idx].support_height_m;
    let profiles = setback_profiles(&mut core, idx)
        .unwrap_or_else(|| panic!("{asset}: not one eased ramp a setback surface"));
    let (count, tallest) = own_walls(&before, &walls(&mut core, &tiles));
    Ok((support, profiles, count, tallest))
}

// The grades the fixture's streets climb for the setback versions.
const SETBACK_CLIMBS: [f32; 13] = [
    0.0, 0.04, 0.07, 0.08, 0.11, 0.12, 0.13, 0.14, 0.15, 0.16, 0.20, 0.24, 0.25,
];

// The steepest street each setback version (3, 5 and 10 m) builds on at the shipped cap (12 %),
// both sides, level and 10 % across: the rowhouses' walks cost them nothing (the pad shifts
// within its street), the factories' 6 m drives stop their 5 and 10 m versions with the cap's
// own refusal (the 60 m food factory's at its west end from 12 %); every built one's drive or
// walk is smooth within the cap and raises no wall, cars stand on it, the factories keep their
// dock (the 10 m versions their car places too: the machinery factory's six in round L2's yard,
// the food factory's eight behind its hall) and the rowhouses' walkers keep to their walk.
#[test]
fn setback_versions_build_on_the_hillside() {
    let ids = register_setback_kinds(&mut test_core());
    let cap = setback_ramp_cap() as f32;
    let steepest = |asset: &str| match asset.rsplit('.').next().unwrap() {
        "rowhouse_1_setback3" => 0.08,
        "rowhouse_1_setback5" => 0.13,
        // The frozen pack's design (`TOOLS-57`): `BUILD-07` moved its row 6.3 m nearer the street,
        // so its pad meets the street's fall sooner; the hillside mirror's older design built to 24 %.
        "rowhouse_1" => 0.08,
        "machinery_factory_1_setback3" => 0.04,
        "machinery_factory_1_setback5" => 0.07,
        "food_processing_factory_1" => 0.11,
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
                            if (climb == 0.16 && asset.ends_with("factory_1"))
                                || (climb == 0.12
                                    && asset.ends_with("food_processing_factory_1"))
                                || (climb == 0.08 && asset.ends_with("factory_1_setback5"))
                            {
                                assert_eq!(reason, "SetbackRampTooSteep", "{label}");
                            }
                        }
                        Ok((support, profiles, walls, tallest)) => {
                            for p in profiles {
                                eprintln!(
                                    "BUILD-05 {label}: built, support {support:.2}, {:.1} m wide, \
                                     ruling grade {:.1} %, steepest step {:.1} %, change {:.1} pt, \
                                     cross {:.1} %, edge step {:.3} m, {walls} own walls (tallest \
                                     {tallest:.3} m), drawn vs exact {:.4} m, car pose gap \
                                     {:.3}..{:.3} m (jump {:.4}), walker off the walk {:.2} m, {} \
                                     docks, {} bays",
                                    p.width_m,
                                    p.ruling_grade * 100.0,
                                    p.steepest_step * 100.0,
                                    p.largest_change * 100.0,
                                    p.cross_fall_max * 100.0,
                                    p.edge_step_m,
                                    p.drawn_vs_exact_m,
                                    p.pose_gap_m[0],
                                    p.pose_gap_m[1],
                                    p.pose_gap_jump_m,
                                    p.walk_off_m,
                                    p.docks,
                                    p.bays,
                                );
                                assert!(p.ruling_grade <= cap + 1.0e-4, "{label}: {p:?}");
                                assert!(p.steepest_step <= cap + 0.005, "{label}: {p:?}");
                                assert!(p.largest_change <= GRADE_CHANGE, "{label}: {p:?}");
                                // The drawn ramp is the eased profile, where walkers stand; a
                                // car on a drive keeps its clearance, changing smoothly.
                                assert!(p.drawn_vs_exact_m <= 0.01, "{label}: {p:?}");
                                if p.width_m >= 3.0 {
                                    assert!(p.pose_gap_jump_m <= 0.02, "{label}: {p:?}");
                                }
                            }
                            assert!(*tallest <= 0.05 + 0.001, "{label}: walls {tallest}");
                            let first = &profiles[0];
                            if asset.contains("factory") {
                                assert_eq!(first.docks, 1, "{label}: the dock is reached");
                                // Round L2's yard: an aisle behind the six bays; round L3's:
                                // eight behind the hall, their aisle along its back wall.
                                if asset.ends_with("machinery_factory_1") {
                                    assert_eq!(first.bays, 6, "{label}: the car bays are reached");
                                }
                                if asset.ends_with("food_processing_factory_1") {
                                    assert_eq!(first.bays, 8, "{label}: the car bays are reached");
                                }
                            } else {
                                // The walker's leg from the door keeps to the walk (the
                                // factories have none: their door is 32 m from the drive).
                                assert!(first.walk_off_m <= 0.01, "{label}: the walker strays");
                            }
                        }
                    }
                    assert_eq!(placed.is_ok(), climb <= steepest(asset), "{label}");
                }
            }
        }
    }
}

// The asset editor's lot check counts the marked drive as paving (`BUILD-05`; the placed game's
// lot proof reads every site surface alike, and the hillside test sees the factory version keep
// its dock): a truck reaches a dock straight in from its gate across a lawn setback along the
// drive; with the drive's surface taken away its way in leaves the paved yard.
#[test]
fn the_dock_route_crosses_the_setback_drive() {
    use crate::simulation::parking::validation::editor_lot_payload;
    let lot = |drive: bool| {
        let mut surfaces = vec![serde_json::json!({"material": "asphalt",
            "vertices": [[-8.0, -25.0], [8.0, -25.0], [8.0, 15.0], [-8.0, 15.0]]})];
        if drive {
            surfaces.push(serde_json::json!({"material": "asphalt", "setback": true,
                "vertices": [[-3.0, 15.0], [3.0, 15.0], [3.0, 25.0], [-3.0, 25.0]]}));
        }
        serde_json::json!({
            "frontage_forward": [0.0, 0.0, 1.0],
            "lot_half_extents": [10.0, 25.0],
            "anchors": [
                {"anchor_type": "driveway", "position": [0.0, 0.0, 25.0],
                 "forward": [0.0, 0.0, -1.0], "width_m": 6.0, "vehicle_class": "freight"},
                {"anchor_type": "loading_bay", "position": [0.0, 0.0, -5.0],
                 "forward": [0.0, 0.0, 1.0], "width_m": 3.5, "length_m": 10.0,
                 "vehicle_class": "freight"},
            ],
            "site_surfaces": surfaces,
        })
    };
    let paved = editor_lot_payload(&lot(true), &[]);
    assert_eq!(paved["dock_rejected"], serde_json::json!([]), "{paved}");
    assert_eq!(paved["docks"].as_array().unwrap().len(), 1, "{paved}");
    let lawn = editor_lot_payload(&lot(false), &[]);
    let reason = lawn["dock_rejected"][0]["reason"].as_str().unwrap_or_default();
    assert!(reason.contains("leaves the paved yard"), "{lawn}");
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
                            Ok((support, profiles, walls, tallest)) => {
                                row["support"] = support.into();
                                row["profiles"] = serde_json::to_value(&profiles).unwrap();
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

