// SPDX-License-Identifier: GPL-3.0-or-later

//! No building hangs over or under its street after a deep stroke (`TERRAIN-94`): the rendered
//! brush test's street (a generated street across a 10 % slope, a building of the frozen pack on
//! each side) under Raise and Lower strokes with "Roads follow" on. Each building follows, by a
//! drive steeper than 12 % where nothing else seats it, or the stroke is undone with its reason.
//! The ignored sweeps print, per building, how it moved, what each rule of the re-seat's height
//! solve allows, and how its walk and drive then lie.

use super::hillside_kinds_fixtures::register_kinds;
use super::*;
use crate::assets::test_pack::frozen_entries;
use crate::nodes::sim::core::street_scene::{door_line, place_kind_at, register_entries};
use crate::nodes::sim::core::tests::road_pockets::buildings_fixtures::register_frozen_houses;
use crate::nodes::sim::core::tests::{road_edit_order_fixtures, road_reference_probe_fixtures};
use crate::nodes::sim::editing::TerrainBrushMode;
use crate::simulation::buildings::allocator::{
    BuildingSiteEnvironment, resolve_ramps_unruled,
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

// Holds a Normal stroke at `at` until the ground there has moved `depth` metres, or no more.
// Returns how far it moved and why the stroke was undone, if it was.
fn dig(
    core: &mut SimCore,
    mode: TerrainBrushMode,
    at: Vector2,
    radius: f32,
    depth: f32,
) -> (f32, Option<&'static str>) {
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
    core.finish_game_terrain_stroke();
    (moved, core.game_terrain_rejection.take())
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

// The steepest of `building`'s setback drives and walks with its pad at `height`: over the
// paving itself, its lawn shoulders left out. Between two rulings the fall and the run are
// linear, so the steepest grade lies on a ruling or at the paving's sides.
fn drive_grade(core: &SimCore, building: usize, height: f32) -> f64 {
    let site = &core.allocator.building_sites[building];
    let mut steepest = 0.0f64;
    let ramps = resolve_ramps_unruled(site.ramp_inputs(), &core.transit_network.roadbed);
    for ramp in ramps.iter().filter(|ramp| ramp.eased) {
        let across = |p: Vector2| f64::from(ramp.facing.x * p.y - ramp.facing.y * p.x);
        for paving in site.surfaces.iter().filter(|surface| surface.setback) {
            let points = paving.vertices_world.iter().map(|&p| across(p));
            let (s0, s1) = points
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), s| (a.min(s), b.max(s)));
            for pair in ramp.rulings.windows(2) {
                let ends = [across(pair[0].pad), across(pair[1].pad)];
                let (from, to) = (ends[0].max(s0), ends[1].min(s1));
                for s in [from, to].into_iter().filter(|_| from < to) {
                    let u = ((s - ends[0]) / (ends[1] - ends[0])) as f32;
                    let [a, b] = [pair[0], pair[1]];
                    let run = f64::from(a.pad.lerp(b.pad, u).distance_to(a.road.lerp(b.road, u)));
                    let level = a.road_height_m + (b.road_height_m - a.road_height_m) * u;
                    steepest = steepest.max(eased_steepest_grade(f64::from(level - height), run));
                }
            }
        }
    }
    steepest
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

// What a stroke changes or an undo restores, bit for bit: the ground, the street's profile, the
// pads with their ramps, and how long the undo list is.
fn state(core: &SimCore) -> (Vec<u32>, Vec<u32>, Vec<String>, usize) {
    let edge = core.region_graph.edge(0);
    let street = edge.geometry.iter().chain(&edge.physical_geometry);
    let sites = core.allocator.building_sites.iter();
    (
        core.heightmap.clone_source_dense().iter().map(|h| h.to_bits()).collect(),
        street.map(|p| p.y.to_bits()).collect(),
        sites.map(|s| format!("{} {:?}", s.support_height_m.to_bits(), s.ramps)).collect(),
        core.undo_stack.len(),
    )
}

fn entrances(core: &SimCore) -> Vec<(u8, bool, bool)> {
    core.allocator
        .entrances
        .iter()
        .map(|e| (e.flags, e.foot_lane_fwd != usize::MAX, e.car_lane_fwd != usize::MAX))
        .collect()
}

// One stroke, judged; returns why it was undone, if it was, and per building whether it hangs:
// 1:2 no longer joins it to its street. A stroke undone leaves everything as it was before it.
fn judge(
    label: &str,
    core: &mut SimCore,
    placed: &[Option<usize>],
    mode: TerrainBrushMode,
    at: Vector2,
    radius: f32,
    depth: f32,
) -> Verdict {
    let whole = state(core);
    let (before, doors) = (supports(core), entrances(core));
    let connection = |core: &SimCore, b: usize| {
        core.allocator
            .support_connection_height(b, core.config.zone_cell_m, &core.region_graph, &core.transit_network.roadbed)
            .unwrap_or(f32::NAN)
    };
    let streets: Vec<f32> = placed.iter().map(|b| b.map_or(f32::NAN, |b| connection(core, b))).collect();
    let (moved, undone) = dig(core, mode, at, radius, depth);
    if let Some(why) = undone {
        eprintln!("DIG {label} | asked {depth:.1} moved {moved:.2} | STROKE UNDONE: {why}");
        assert!(state(core) == whole, "{label}: an undone stroke leaves everything as before it");
        assert_eq!(entrances(core), doors);
        return Verdict { undone, hangs: vec![false; placed.len()] };
    }
    core.prepare_site_queries();
    let after = supports(core);
    let made = state(core);
    let environment = BuildingSiteEnvironment {
        road_surface: &core.transit_network.roadbed,
        terrain: &core.heightmap,
        parcels: None,
    };
    let mut hung = Vec::new();
    for (&building, &street) in placed.iter().zip(&streets) {
        let Some(b) = building else {
            hung.push(false);
            continue;
        };
        let (cell, graph) = (core.config.zone_cell_m, &core.region_graph);
        // A building the 12 % rule seats stands at that height, bit for bit.
        if let Some((height, _)) = core.allocator.reseated_support_height(b, cell, graph, environment) {
            assert_eq!(after[b], height.to_bits(), "{label}: b{b}");
        }
        let d = core.allocator.reseat_diagnosis(b, cell, graph, environment);
        let (old, now) = (f32::from_bits(before[b]), f32::from_bits(after[b]));
        let fell = d.preferred - street;
        let kept = after[b] == before[b] && fell.abs() > 0.25;
        let site = &core.allocator.building_sites[b];
        let dropped = resolve_ramps_unruled(site.ramp_inputs(), &core.transit_network.roadbed) != site.ramps;
        // It hangs when its height no longer meets its street within 1:2: ramp rulings dropped.
        hung.push(dropped);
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
            d.uncapped.map_or(f64::NAN, |h| drive_grade(core, b, h) * 100.0),
            d.seamless,
            drive_grade(core, b, now) * 100.0,
            if dropped { " DROPPED" } else { "" },
            walk_grade(core, b) * 100.0,
            d.replaceable,
            fronts(core, b),
        );
    }
    assert_eq!(entrances(core), doors, "{label}: every door keeps its lanes");
    // Undo gives everything back and redo repeats the release, bit for bit, with no ramp stale.
    let stale = |core: &SimCore| core.allocator.stale_site_ramps(&core.transit_network.roadbed);
    assert!(core.undo_action_internal());
    assert!(state(core) == whole, "{label}: undo");
    // As the simulation thread does after a command.
    core.publish_road_tool_view();
    assert_eq!(stale(core), Vec::<usize>::new(), "{label}: undo");
    assert!(core.redo_terrain_action_internal());
    assert!(state(core) == made, "{label}: redo");
    assert_eq!(stale(core), Vec::<usize>::new(), "{label}: redo");
    Verdict { undone, hangs: hung }
}

// How a judged stroke ended: why it was undone, if it was, and per building whether it hangs.
struct Verdict {
    undone: Option<&'static str>,
    hangs: Vec<bool>,
}

fn name(mode: TerrainBrushMode) -> &'static str {
    if matches!(mode, TerrainBrushMode::Lower) { "Lower" } else { "Raise" }
}

const DEPTHS: [f32; 7] = [1.0, 2.0, 3.4, 4.5, 6.0, 9.0, 12.0];
const RADII: [f32; 3] = [15.0, 30.0, 100.0];

fn left(core: &mut SimCore) -> Vec<String> {
    vec![register_frozen_houses(core)]
}

// The hillside kinds and the frozen pack.
fn every(core: &mut SimCore) -> Vec<String> {
    let mut ids = register_kinds(core);
    ids.extend(register_entries(core, frozen_entries()));
    ids
}

// Why a stroke before a building that would come to hang is undone; the label adds ", so the
// stroke was undone".
const REASON: &str = "A building can't follow this ground";
const HOUSE: &str = "kuopio-test:building.residential.house_1_left";
const BARBER: &str = "kuopio-test:building.commercial.barber_1";
const GROCERY: &str = "kuopio-test:building.commercial.grocery_store_1";
const FACTORY: &str = "kuopio-test:building.industrial.machinery_factory_1";
const ROW_HOUSE: &str = "kuopio-test:building.residential.rowhouse_1";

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
    for asset in [BARBER, GROCERY, FACTORY, ROW_HOUSE] {
        for mode in [TerrainBrushMode::Lower, TerrainBrushMode::Raise] {
            for radius in [30.0, 100.0] {
                for depth in [2.0, 3.4, 6.0, 12.0] {
                    let (mut core, placed) = street_of(every, &[(asset, -1.0, 0.0), (asset, 1.0, 0.0)]);
                    let label = format!("{} {} d{:.0}", asset.rsplit('.').next().unwrap(), name(mode), radius * 2.0);
                    judge(&label, &mut core, &placed, mode, Vector2::ZERO, radius, depth);
                }
            }
        }
    }
}

#[test]
#[ignore = "TERRAIN-94 sweep: the depth from which the brush refuses before each kind"]
fn the_depth_a_stroke_is_refused_from() {
    for asset in [HOUSE, BARBER, GROCERY, FACTORY, ROW_HOUSE] {
        for radius in RADII {
            for side in [-1.0, 1.0] {
                let first = (1..=48).map(|k| k as f32 * 0.25).find(|&depth| {
                    let (mut core, placed) = street_of(every, &[(asset, side, 0.0)]);
                    let x = core.allocator.buildings[placed[0].unwrap()].center_x;
                    let at = Vector2::new(x, 0.0);
                    judge("depth", &mut core, &placed, TerrainBrushMode::Lower, at, radius, depth).undone.is_some()
                });
                eprintln!("DEPTH {asset} side {side} d{:.0}: refused from {first:?} m", radius * 2.0);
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

// The solves read nothing stale: a deeply sunk house's answer the same, bit for bit, after a
// save and load, which rebuild the roadbed, the ground and the sites.
#[test]
fn a_sunk_house_is_judged_the_same_after_a_load() {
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
    assert_eq!(solve(&core), released);
}

// After a stroke that stands, no building hangs over or under its street, and a stroke that
// would leave one hanging is undone with its reason: every kind, Lower and Raise, the default
// 60 m disc pressed on the street before the two buildings.
#[test]
fn no_building_hangs_after_a_stroke_that_stands() {
    for (asset, depth, stands) in [
        (HOUSE, 12.0, true),
        (BARBER, 12.0, true),
        (GROCERY, 2.0, true),
        (GROCERY, 12.0, false),
        (FACTORY, 2.0, true),
        (FACTORY, 6.0, false),
        (ROW_HOUSE, 6.0, true),
        (ROW_HOUSE, 12.0, false),
    ] {
        for mode in [TerrainBrushMode::Lower, TerrainBrushMode::Raise] {
            let label = format!("{asset} {} {depth} m", name(mode));
            let (mut core, placed) = street_of(every, &[(asset, -1.0, 0.0), (asset, 1.0, 0.0)]);
            let x = core.allocator.buildings[placed[0].unwrap()].center_x;
            let old = supports(&core);
            let verdict = judge("kinds", &mut core, &placed, mode, Vector2::new(x, 0.0), 30.0, depth);
            assert!(!verdict.hangs.contains(&true), "{label}: a building hangs");
            assert_eq!(verdict.undone, (!stands).then_some(REASON), "{label}");
            // Where it stands both moved, by a drive over 12 % and within 1:2.
            for b in placed.iter().flatten().filter(|_| stands) {
                assert_ne!(supports(&core)[*b], old[*b], "{label}: it follows");
                let grade = drive_grade(&core, *b, core.allocator.buildings[*b].support_height_m);
                assert!(grade <= 0.5 + 1.0e-4, "{label}: a drive of {grade}");
            }
        }
    }
}

// A building that hung before the stroke never blocks one: the factory of a street a 6 m Lower
// is refused before, set 9 m over its street first (as an older city may hold one), keeps its
// height and the stroke stands; undo and redo repeat it.
#[test]
fn a_building_that_hung_already_blocks_no_stroke() {
    let (mut core, placed) = street_of(every, &[(FACTORY, -1.0, 0.0)]);
    let factory = placed[0].unwrap();
    let at = Vector2::new(core.allocator.buildings[factory].center_x, 0.0);
    let lower = TerrainBrushMode::Lower;
    assert_eq!(judge("joined", &mut core, &placed, lower, at, 30.0, 6.0).undone, Some(REASON));
    let height = core.allocator.buildings[factory].support_height_m + 9.0;
    core.allocator.set_support_heights(&[(factory, height)], core.config.zone_cell_m);
    core.publish_pending_building_site_changes();
    let verdict = judge("hung", &mut core, &placed, lower, at, 30.0, 6.0);
    assert_eq!((verdict.undone, verdict.hangs), (None, vec![true]));
    assert_eq!(core.allocator.buildings[factory].support_height_m, height);
}

// A house on a drive steeper than 12 % loads as it stood, and the next stroke ends the same with
// and without the save in between.
#[test]
fn a_save_after_a_steep_drive_changes_nothing() {
    let run = |save: bool| {
        let (mut core, placed) = street_of(left, &[(HOUSE, -1.0, 0.0), (HOUSE, 1.0, 0.0)]);
        let house = placed[0].unwrap();
        let at = Vector2::new(core.allocator.buildings[house].center_x, 0.0);
        let lower = TerrainBrushMode::Lower;
        assert_eq!(judge("steep", &mut core, &placed, lower, at, 30.0, 12.0).undone, None);
        let grade = drive_grade(&core, house, core.allocator.buildings[house].support_height_m);
        assert!(grade > 0.12 + 1.0e-4 && grade <= 0.5, "a drive of {grade}");
        if save {
            let before = state(&core);
            let path = temp_save_path("steep_drive");
            core.save_game_settled(path.to_str().unwrap(), None).unwrap();
            core.load_game_internal(path.to_str().unwrap()).unwrap();
            core.precompute_road_mesh_data();
            core.prepare_site_queries();
            let _ = std::fs::remove_file(&path);
            let loaded = state(&core);
            assert!((loaded.0, loaded.1, loaded.2) == (before.0, before.1, before.2), "the load");
            core.game_terrain_roads_follow = true;
        }
        let raise = TerrainBrushMode::Raise;
        assert_eq!(judge("next", &mut core, &placed, raise, at, 30.0, 4.0).undone, None);
        let end = state(&core);
        (end.0, end.1, end.2)
    };
    assert!(run(true) == run(false), "the next stroke");
}

// A building its neighbour holds hangs as one with no allowed height does: of two houses side by
// side whose street sank by 12 m, the one re-seated alone, beside the other at its old height,
// is refused, and nothing changes; both together follow.
#[test]
fn a_building_a_kept_neighbour_holds_does_not_come_to_hang() {
    let (mut core, placed) = street_of(left, &[(HOUSE, 1.0, -15.5), (HOUSE, 1.0, 15.5)]);
    let pair = [placed[0].unwrap(), placed[1].unwrap()];
    let old = supports(&core);
    let ramps = pair.map(|b| core.allocator.building_sites[b].ramps.clone());
    dig(&mut core, TerrainBrushMode::Lower, Vector2::ZERO, 100.0, 12.0);
    let sunk = supports(&core);
    assert!(pair.iter().all(|&b| sunk[b] != old[b]), "both follow");
    // The houses as they stood when the street moved: their old heights and ramps.
    let cell = core.config.zone_cell_m;
    let heights = pair.map(|b| (b, f32::from_bits(old[b])));
    core.allocator.set_support_heights(&heights, cell);
    for (b, ramps) in pair.into_iter().zip(ramps) {
        core.allocator.building_sites[b].ramps = ramps;
    }
    let environment = BuildingSiteEnvironment {
        road_surface: &core.transit_network.roadbed,
        terrain: &core.heightmap,
        parcels: None,
    };
    let graph = &core.region_graph;
    let alone = core.allocator.reseat_support_heights(&pair[..1], cell, graph, environment);
    assert_eq!(alone, None);
    assert_eq!(supports(&core), old);
    let environment = BuildingSiteEnvironment {
        road_surface: &core.transit_network.roadbed,
        terrain: &core.heightmap,
        parcels: None,
    };
    let both = core.allocator.reseat_support_heights(&pair, cell, &core.region_graph, environment);
    assert_eq!(both.map(|moved| moved.len()), Some(2));
    assert_eq!(supports(&core), sunk);
}
