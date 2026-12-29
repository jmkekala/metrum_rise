// SPDX-License-Identifier: GPL-3.0-or-later

//! A house that does not follow a deep stroke (`TERRAIN-94`): the rendered brush test's street
//! (a generated street across a 10 % slope, a frozen house on each side) under Raise and Lower
//! strokes of growing depth with "Roads follow" on. Prints, per building, how it moved, what
//! each rule of the re-seat's height solve allows, and how its walk and drive then lie.

use super::hillside_kinds_fixtures::register_kinds;
use super::*;
use crate::assets::test_pack::frozen_entries;
use crate::nodes::sim::core::street_scene::{door_line, place_kind_at, register_entries};
use crate::nodes::sim::core::tests::road_pockets::buildings_fixtures::register_frozen_houses;
use crate::nodes::sim::core::tests::{road_edit_order_fixtures, road_reference_probe_fixtures};
use crate::nodes::sim::editing::TerrainBrushMode;
use crate::simulation::buildings::allocator::{
    BuildingSiteEnvironment, SETBACK_RAMP_CAP_OVERRIDE, resolve_ramps_unruled,
};
use crate::simulation::terrain::graded::eased_steepest_grade;

// The street of `record_terrain_brush_street_fixture` with `buildings` as (asset, side, metres
// along it from its middle), built, "Roads follow" on.
fn street_of(
    register: impl Fn(&mut SimCore) -> Vec<String>,
    buildings: &[(&str, f32, f32)],
) -> (SimCore, Vec<Option<usize>>) {
    let (_, strokes, _) = road_reference_probe_fixtures::reference_fixtures().swap_remove(0);
    let mut core = road_edit_order_fixtures::committed_with(512.0, &strokes, &[0], |core| {
        core.slope_terrain_internal(
            Vector2::ZERO,
            256.0,
            Vector2::new(0.0, -128.0),
            0.0,
            Vector2::new(0.0, 128.0),
            25.6,
            20.0,
        );
    });
    register(&mut core);
    let placed: Vec<Option<usize>> = buildings
        .iter()
        .map(|&(asset, side, along)| {
            place_kind_at(&mut core, asset, 0, along, side, None)
                .map_err(|why| eprintln!("DIG {asset} side {side} refused at placement: {why}"))
                .ok()
        })
        .collect();
    core.rebuild_building_entrances_internal();
    core.prepare_site_queries();
    core.publish_pending_building_site_changes();
    core.game_terrain_roads_follow = true;
    (core, placed)
}

// Runs a release or a redo, which re-seats again. With `METRUM_DIG_UNCAPPED=1` (one test thread)
// it re-seats without the setback cap: only the 1:2 rules of driveway, road seam and ground hold.
fn as_released(run: impl FnOnce() -> bool) -> bool {
    let set = |bits| SETBACK_RAMP_CAP_OVERRIDE.store(bits, std::sync::atomic::Ordering::Relaxed);
    if std::env::var("METRUM_DIG_UNCAPPED").is_ok() {
        set(f64::INFINITY.to_bits());
    }
    let done = run();
    set(0);
    done
}

// Holds a Normal stroke at `at` until the ground there has moved `depth` metres, or no more.
// Returns how far it moved and whether the stroke stands.
fn dig(core: &mut SimCore, mode: TerrainBrushMode, at: Vector2, radius: f32, depth: f32) -> (f32, bool) {
    let start = core.get_height_at_internal(at);
    core.begin_game_terrain_stroke(mode, at, radius, 1.0, Vector3::ZERO, Vector3::ZERO);
    let mut moved = 0.0f32;
    for _ in 0..4_000 {
        core.game_terrain_stroke_step(at, 1.0 / 240.0);
        let now = (core.get_height_at_internal(at) - start).abs();
        let stalled = now - moved < 1.0e-5;
        moved = now;
        if moved >= depth || stalled {
            break;
        }
    }
    as_released(|| core.finish_game_terrain_stroke());
    (moved, core.game_terrain_rejection.take().is_none())
}

// The steepest grade the drawn ground takes along `building`'s walk, door to kerb.
fn walk_grade(core: &SimCore, building: usize) -> f32 {
    let line = door_line(core, building);
    let mut steepest = 0.0f32;
    for leg in line.windows(2) {
        let n = (leg[0].distance_to(leg[1]) / 0.5).ceil().max(1.0) as usize;
        let h = |k: usize| core.get_world_surface_height_internal(leg[0].lerp(leg[1], k as f32 / n as f32));
        let step = leg[0].distance_to(leg[1]) / n as f32;
        if step > 0.1 {
            steepest = (0..n).fold(steepest, |s, k| s.max((h(k + 1) - h(k)).abs() / step));
        }
    }
    steepest
}

// The steepest of the setback ramps `building` would have with its pad at `height`.
fn ramp_grade(core: &SimCore, building: usize, height: f32) -> f64 {
    let site = &core.allocator.building_sites[building];
    resolve_ramps_unruled(site.ramp_inputs(), &core.transit_network.roadbed)
        .iter()
        .filter(|ramp| ramp.eased)
        .flat_map(|ramp| ramp.rulings.iter())
        .map(|r| {
            let run = f64::from(r.pad.distance_to(r.road));
            eased_steepest_grade(f64::from(r.road_height_m - height), run)
        })
        .fold(0.0, f64::max)
}

// The street's heights at the ends of `building`'s setback paving, the lengths of the rulings
// there and the fall each may take at the 12 % cap: the band is empty when two heights differ by
// more than their two falls.
fn fronts(core: &SimCore, building: usize) -> String {
    let site = &core.allocator.building_sites[building];
    resolve_ramps_unruled(site.ramp_inputs(), &core.transit_network.roadbed)
        .iter()
        .filter(|ramp| ramp.eased)
        .map(|ramp| {
            let end = |k: usize| {
                let r = ramp.rulings[k];
                let run = f64::from(r.pad.distance_to(r.road));
                format!(
                    "x {:.1} street {:.2} run {run:.1} may fall {:.2}",
                    r.road.x,
                    r.road_height_m,
                    0.12 / eased_steepest_grade(1.0, run)
                )
            };
            format!("[{} .. {}]", end(0), end(ramp.rulings.len() - 1))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn supports(core: &SimCore) -> Vec<u32> {
    core.allocator.buildings.iter().map(|b| b.support_height_m.to_bits()).collect()
}

fn entrances(core: &SimCore) -> Vec<(u8, bool, bool)> {
    core.allocator
        .entrances
        .iter()
        .map(|e| (e.flags, e.foot_lane_fwd != usize::MAX, e.car_lane_fwd != usize::MAX))
        .collect()
}

// One stroke on a fresh street, judged; returns, per building, whether it hangs: it kept its
// height, its street moved by more than 25 cm, and 1:2 no longer joins the two.
fn judge(
    label: &str,
    core: &mut SimCore,
    placed: &[Option<usize>],
    mode: TerrainBrushMode,
    at: Vector2,
    radius: f32,
    depth: f32,
) -> Vec<bool> {
    let (before, doors) = (supports(core), entrances(core));
    let connection = |core: &SimCore, b: usize| {
        core.allocator
            .support_connection_height(b, core.config.zone_cell_m, &core.region_graph, &core.transit_network.roadbed)
            .unwrap_or(f32::NAN)
    };
    let streets: Vec<f32> = placed.iter().map(|b| b.map_or(f32::NAN, |b| connection(core, b))).collect();
    let (moved, stands) = dig(core, mode, at, radius, depth);
    if !stands {
        eprintln!("DIG {label} | asked {depth:.1} moved {moved:.2} | STROKE UNDONE, a road over 1:3");
        assert_eq!(supports(core), before);
        return vec![false; placed.len()];
    }
    core.prepare_site_queries();
    let after = supports(core);
    let mut hung = Vec::new();
    for (&building, &street) in placed.iter().zip(&streets) {
        let Some(b) = building else {
            hung.push(false);
            continue;
        };
        let d = core.allocator.reseat_diagnosis(
            b,
            core.config.zone_cell_m,
            &core.region_graph,
            BuildingSiteEnvironment {
                road_surface: &core.transit_network.roadbed,
                terrain: &core.heightmap,
                parcels: None,
            },
        );
        let (old, now) = (f32::from_bits(before[b]), f32::from_bits(after[b]));
        let fell = d.preferred - street;
        let kept = after[b] == before[b] && fell.abs() > 0.25;
        let site = &core.allocator.building_sites[b];
        let dropped = resolve_ramps_unruled(site.ramp_inputs(), &core.transit_network.roadbed) != site.ramps;
        // It hangs when its height no longer meets its street within 1:2: ramp rulings dropped.
        hung.push(kept && dropped);
        eprintln!(
            "DIG {label} | asked {depth:.1} moved {moved:.2} | b{b} {} | street {fell:+.2} pad {:+.2} over street \
             {:+.2} | {} | band {:.2}..{:.2} (room {:+.2}) ground {:?} | uncapped {:?} its ramp {:.0} % | seamless {:?} | ramp now {:.0} %{} walk {:.0} % | \
             replaceable {} | {}",
            if kept { "KEPT" } else if after[b] == before[b] { "still" } else { "followed" },
            now - old,
            now - d.preferred,
            d.refusal.as_deref().unwrap_or("allowed"),
            d.setback.0,
            d.setback.1,
            d.setback.1 - d.setback.0,
            d.ground,
            d.uncapped,
            d.uncapped.map_or(f64::NAN, |h| ramp_grade(core, b, h) * 100.0),
            d.seamless,
            ramp_grade(core, b, now) * 100.0,
            if dropped { " DROPPED" } else { "" },
            walk_grade(core, b) * 100.0,
            d.replaceable,
            fronts(core, b),
        );
    }
    assert_eq!(entrances(core), doors, "{label}: every door keeps its lanes");
    // Undo gives every height back and redo repeats the release, bit for bit.
    assert!(core.undo_action_internal());
    assert_eq!(supports(core), before, "{label}: undo");
    assert!(as_released(|| core.redo_terrain_action_internal()));
    assert_eq!(supports(core), after, "{label}: redo");
    hung
}

fn name(mode: TerrainBrushMode) -> &'static str {
    if matches!(mode, TerrainBrushMode::Lower) { "Lower" } else { "Raise" }
}

const DEPTHS: [f32; 7] = [1.0, 2.0, 3.4, 4.5, 6.0, 9.0, 12.0];
const RADII: [f32; 3] = [15.0, 30.0, 100.0];

fn left(core: &mut SimCore) -> Vec<String> {
    vec![register_frozen_houses(core)]
}

const HOUSE: &str = "kuopio-test:building.residential.house_1_left";

#[test]
#[ignore = "TERRAIN-94 sweep: prints which houses follow a deep stroke"]
fn houses_under_a_deep_stroke() {
    for mode in [TerrainBrushMode::Lower, TerrainBrushMode::Raise] {
        for radius in RADII {
            for depth in DEPTHS {
                let (mut core, placed) = street_of(left, &[(HOUSE, -1.0, 0.0), (HOUSE, 1.0, 0.0)]);
                let label = format!("houses {} d{:.0}", name(mode), radius * 2.0);
                let at = Vector2::ZERO;
                // The Godot test presses the street in front of the houses' middle.
                let at = placed[0].map_or(at, |b| Vector2::new(core.allocator.buildings[b].center_x, 0.0));
                judge(&label, &mut core, &placed, mode, at, radius, depth);
            }
        }
    }
}

#[test]
#[ignore = "TERRAIN-94 sweep: houses at the edge of the disc"]
fn houses_at_the_edge_of_a_deep_stroke() {
    for mode in [TerrainBrushMode::Lower, TerrainBrushMode::Raise] {
        for radius in RADII {
            for depth in [2.0, 3.4, 6.0, 12.0] {
                let (mut core, placed) = street_of(left, &[(HOUSE, -1.0, 0.0), (HOUSE, 1.0, 0.0)]);
                let x = core.allocator.buildings[placed[0].unwrap()].center_x;
                let label = format!("edge {} d{:.0}", name(mode), radius * 2.0);
                // The house's middle on the disc's edge.
                let at = Vector2::new(x - radius, 0.0);
                judge(&label, &mut core, &placed, mode, at, radius, depth);
            }
        }
    }
}

#[test]
#[ignore = "TERRAIN-94 sweep: the other building kinds"]
fn every_kind_under_a_deep_stroke() {
    let register = |core: &mut SimCore| {
        let mut ids = register_kinds(core);
        ids.extend(register_entries(core, frozen_entries()));
        ids
    };
    for asset in [
        "kuopio-test:building.commercial.barber_1",
        "kuopio-test:building.commercial.grocery_store_1",
        "kuopio-test:building.industrial.machinery_factory_1",
        "kuopio-test:building.residential.rowhouse_1",
    ] {
        for mode in [TerrainBrushMode::Lower, TerrainBrushMode::Raise] {
            for radius in [30.0, 100.0] {
                for depth in [2.0, 3.4, 6.0, 12.0] {
                    let (mut core, placed) = street_of(register, &[(asset, -1.0, 0.0), (asset, 1.0, 0.0)]);
                    let label = format!("{} {} d{:.0}", asset.rsplit('.').next().unwrap(), name(mode), radius * 2.0);
                    judge(&label, &mut core, &placed, mode, Vector2::ZERO, radius, depth);
                }
            }
        }
    }
}

#[test]
#[ignore = "TERRAIN-94 sweep: the depth at which a house or a shop stops following"]
fn the_depth_a_building_stops_following_at() {
    let register = |core: &mut SimCore| {
        let mut ids = register_kinds(core);
        ids.extend(register_entries(core, frozen_entries()));
        ids
    };
    for asset in [
        HOUSE,
        "kuopio-test:building.commercial.barber_1",
        "kuopio-test:building.commercial.grocery_store_1",
        "kuopio-test:building.industrial.machinery_factory_1",
        "kuopio-test:building.residential.rowhouse_1",
    ] {
        for radius in RADII {
            for side in [-1.0, 1.0] {
                let first = (1..=48).map(|k| k as f32 * 0.25).find(|&depth| {
                    let (mut core, placed) = street_of(register, &[(asset, side, 0.0)]);
                    let x = core.allocator.buildings[placed[0].unwrap()].center_x;
                    let at = Vector2::new(x, 0.0);
                    judge("depth", &mut core, &placed, TerrainBrushMode::Lower, at, radius, depth)[0]
                });
                eprintln!("DEPTH {asset} side {side} d{:.0}: hangs from {first:?} m", radius * 2.0);
            }
        }
    }
}

// Eight houses along the street: whether a kept house holds its neighbours.
#[test]
#[ignore = "TERRAIN-94 sweep: a row of houses, and the pit dug in several strokes"]
fn a_row_of_houses_under_a_deep_stroke() {
    let row: Vec<(&str, f32, f32)> = [-46.5, -15.5, 15.5, 46.5]
        .iter()
        .flat_map(|&along| [(HOUSE, -1.0, along), (HOUSE, 1.0, along)])
        .collect();
    for radius in [30.0, 100.0] {
        for depth in [2.0, 3.4, 6.0, 9.0, 12.0] {
            let (mut core, placed) = street_of(left, &row);
            let label = format!("row Lower d{:.0}", radius * 2.0);
            judge(&label, &mut core, &placed, TerrainBrushMode::Lower, Vector2::ZERO, radius, depth);
        }
    }
    let (mut core, placed) = street_of(left, &[(HOUSE, -1.0, 0.0), (HOUSE, 1.0, 0.0)]);
    let at = Vector2::new(core.allocator.buildings[placed[0].unwrap()].center_x, 0.0);
    for stroke in 1..=4 {
        let label = format!("stroke {stroke} of 3.4");
        judge(&label, &mut core, &placed, TerrainBrushMode::Lower, at, 30.0, 3.4);
    }
}

// The refusal reads nothing stale: the hung house's solve answers the same, bit for bit, after a
// save and load, which rebuild the roadbed, the ground and the sites.
#[test]
#[ignore = "TERRAIN-94: the refusal after a load"]
fn a_hung_house_is_refused_the_same_after_a_load() {
    let (mut core, placed) = street_of(left, &[(HOUSE, -1.0, 0.0), (HOUSE, 1.0, 0.0)]);
    let at = Vector2::new(core.allocator.buildings[placed[0].unwrap()].center_x, 0.0);
    dig(&mut core, TerrainBrushMode::Lower, at, 30.0, 12.0);
    core.prepare_site_queries();
    let solve = |core: &SimCore| -> Vec<String> {
        (0..core.allocator.buildings.len())
            .map(|b| {
                let environment = BuildingSiteEnvironment {
                    road_surface: &core.transit_network.roadbed,
                    terrain: &core.heightmap,
                    parcels: None,
                };
                let cell = core.config.zone_cell_m;
                format!("{:?}", core.allocator.reseat_diagnosis(b, cell, &core.region_graph, environment))
            })
            .collect()
    };
    let released = solve(&core);
    let path = temp_save_path("deep_follow");
    core.save_game_settled(path.to_str().unwrap(), None).unwrap();
    core.load_game_internal(path.to_str().unwrap()).unwrap();
    core.precompute_road_mesh_data();
    core.prepare_site_queries();
    let _ = std::fs::remove_file(&path);
    eprintln!("DIG load {released:#?}");
    assert_eq!(solve(&core), released);
}

// The red test of the fix round: after a stroke that stands, no building hangs over or under its
// street. The rendered test's houses under a 12 m Lower, and the default 60 m disc's ordinary
// strokes before a shop, a factory and a row house.
#[test]
#[ignore = "TERRAIN-94: red until a building follows a deep stroke or the stroke is refused"]
fn no_building_hangs_after_a_stroke_that_stands() {
    let register = |core: &mut SimCore| {
        let mut ids = register_kinds(core);
        ids.extend(register_entries(core, frozen_entries()));
        ids
    };
    let mut hanging = Vec::new();
    for (asset, depth) in [
        (HOUSE, 12.0),
        ("kuopio-test:building.commercial.grocery_store_1", 2.0),
        ("kuopio-test:building.industrial.machinery_factory_1", 2.0),
        ("kuopio-test:building.residential.rowhouse_1", 3.4),
    ] {
        for mode in [TerrainBrushMode::Lower, TerrainBrushMode::Raise] {
            let (mut core, placed) = street_of(register, &[(asset, -1.0, 0.0), (asset, 1.0, 0.0)]);
            let x = core.allocator.buildings[placed[0].unwrap()].center_x;
            if judge("red", &mut core, &placed, mode, Vector2::new(x, 0.0), 30.0, depth).contains(&true) {
                hanging.push(format!("{asset} {} {depth} m", name(mode)));
            }
        }
    }
    assert!(hanging.is_empty(), "buildings hang: {hanging:#?}");
}
