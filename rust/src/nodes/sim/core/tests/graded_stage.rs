// SPDX-License-Identifier: GPL-3.0-or-later

//! `TERRAIN-07-E` acceptance, the Rust half: the graded tiles of every drag frame, the commit,
//! the undo, a recommit of the same stroke and a saved and loaded city each equal the fresh bake
//! of the state they stand for, bitwise, on the T, the Y, the four-way and the split trunk, flat
//! and on the 2.5% slope. A drag's poses are staged as whole sets on the background pool
//! (`TERRAIN-14`): every set is the exact bake of one pose, and once the poses stop the last
//! pose's set lands and displays; the commit then adopts them all,
//! a commit right after the drag bakes what the preview had not, undo adopts the kept tiles,
//! and a commit with a stale context bakes and equals a fresh bake. Also the drag harness the
//! Kuopio and populated drag benchmarks share.

use super::road_edit_order_fixtures::{ARM_M, Stroke, committed, committed_on};
use super::*;
use crate::nodes::sim::core::graded_stage::GradedPose;
use crate::nodes::simulation_node::graded_tiles_api::PackedTile;
use crate::nodes::sim::core::road_commit::RoadCommitRequest;
use crate::nodes::sim::core::road_preview::{RoadPreview, RoadPreviewRequest};
use crate::nodes::sim::core::road_tool_context::RoadPreviewContext;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::terrain::graded::TileStage;
use godot::prelude::Vector2;
use std::sync::Arc;
use super::graded_stage_fixtures::{
    StageBits, commit, converge_graded, cut_frame, drag, fresh, last_tiles, live_fresh, preview, stage_bits,
};

const THROUGH: Stroke = ([Vector2::new(-ARM_M, 0.0), Vector2::new(ARM_M, 0.0)], 1);

// A fixture: its name, the world's width, the committed roads and the dragged stroke's ends.
struct Case {
    name: &'static str,
    world_m: f32,
    roads: Vec<Stroke>,
    drag: [Vector2; 2],
}

fn cases() -> Vec<Case> {
    let (s, c) = 60f32.to_radians().sin_cos();
    vec![
        Case {
            name: "t",
            world_m: 512.0,
            roads: vec![THROUGH],
            drag: [Vector2::ZERO, Vector2::new(0.0, ARM_M)],
        },
        Case {
            name: "y",
            world_m: 512.0,
            roads: vec![THROUGH],
            drag: [Vector2::ZERO, Vector2::new(ARM_M * c, ARM_M * s)],
        },
        Case {
            name: "four_way",
            world_m: 512.0,
            roads: vec![THROUGH, ([Vector2::ZERO, Vector2::new(0.0, ARM_M)], 1)],
            drag: [Vector2::ZERO, Vector2::new(0.0, -ARM_M)],
        },
        Case {
            name: "split_trunk",
            world_m: 1024.0,
            roads: vec![([Vector2::new(-330.0, 0.0), Vector2::new(330.0, 0.0)], 1)],
            drag: [Vector2::new(0.0, -80.0), Vector2::new(25.0, 0.0)],
        },
    ]
}

fn stroke(core: &SimCore, ends: [Vector2; 2]) -> Vec<Vector3> {
    ends.map(|point| {
        let height = core.get_world_surface_height_internal(point);
        Vector3::new(point.x, height, point.y)
    })
    .to_vec()
}

// One drag frame's graded tiles (`TERRAIN-14`): the newest landed set is one pose's whole
// selection, each tile the fresh bake of that pose (`roadbeds`: every staged pose's roadbed, the
// latest last), or none before the first set lands; what the renderer draws is the latest pose's
// whole set or nothing (T60, T61 (1) (a)). Returns the set.
fn check_frame(
    label: &str,
    context: &RoadPreviewContext,
    core: &SimCore,
    graded: &GradedPose,
    roadbeds: &[RoadbedSystem],
) -> Arc<TileStage> {
    let stage = graded.stage.as_ref().expect("the frame's tiles bake");
    let displayed = context.graded.displayed();
    let Some(behind) = graded.behind else {
        assert!(stage.is_empty(), "{label}: no set landed, none shown");
        assert!(displayed.is_empty(), "{label}: no set landed, none displayed");
        return Arc::clone(stage);
    };
    let roadbed = &roadbeds[roadbeds.len() - 1 - behind as usize];
    assert_eq!(stage.len(), graded.stats.wanted, "{label}: a whole set");
    assert_eq!(
        stage_bits(stage),
        fresh(&context.view.terrain, roadbed, &core.allocator, stage),
        "{label}: the set is its pose's exact bake"
    );
    // TERRAIN-12 (T60, T61 (1) (a)): the renderer draws the latest pose's whole set or nothing,
    // never a part of it beside published tiles, nor an earlier pose's whose road lies elsewhere.
    if !displayed.is_empty() {
        assert_eq!(behind, 0, "{label}: only the latest pose's set is displayed");
        assert_eq!(
            stage_bits(displayed),
            stage_bits(stage),
            "{label}: the displayed tiles are the whole set"
        );
    }
    Arc::clone(stage)
}

// T65 option (c) (`ROAD-112` round G2), the Rust-only replay: on every drag of the junction
// fixtures, flat and sloped, a frame of a pose that replaces published pieces draws the pose's
// pieces alone (the drawn roadbed holds each replaced owner's rebuilt piece, never the published
// one: one road version), and every point of the published cut the drawn road leaves open (no
// drawn road there, or a drawn top other than the published one, which lets the background show
// past the cut's edge) lies in the frame's backstop tiles, whose cut ground draws behind every
// drawn surface. The poses and their catch-up frames, sampled every 0.25 m.
#[test]
fn a_pose_replacing_published_pieces_leaves_no_open_cut_outside_its_backstop() {
    let mut replacing = 0;
    for case in cases() {
        for sloped in [false, true] {
            let name = format!("{} sloped {sloped}", case.name);
            let order: Vec<usize> = (0..case.roads.len()).collect();
            let mut core = committed_on(case.world_m, &case.roads, &order, sloped);
            core.benchmark_mode = false;
            core.refresh_road_terrain_inputs();
            let mut context = RoadPreviewContext::capture(
                road_tool_snapshot_from_core(&core).expect("current roadbed"),
            );
            let [start, end] = case.drag;
            let poses: Vec<_> = [0.4, 0.6, 0.8, 1.0]
                .map(|u| stroke(&core, [start, start.lerp(end, u)]))
                .to_vec();
            let mut last = None;
            for (index, points) in poses.iter().enumerate() {
                let pose = preview(&mut context, points);
                let label = format!("{name} pose {index}");
                let pieces = pose.pieces.as_ref().unwrap_or_else(|| panic!("{label}: no pieces"));
                for (id, rebuilt) in pieces.delta.pieces() {
                    let drawn = pieces.roadbed.piece_mesh(id);
                    assert!(
                        match (drawn, rebuilt) {
                            (Some(drawn), Some(rebuilt)) => std::ptr::eq(drawn, rebuilt),
                            (drawn, rebuilt) => drawn.is_none() && rebuilt.is_none(),
                        },
                        "{label}: owner {id:?} draws a piece other than its rebuilt one"
                    );
                }
                let frame = cut_frame(&mut context, &pose, 0.25).expect("the pose's pieces");
                assert_eq!(frame.open_outside, 0, "{label}: {frame:?}");
                replacing += usize::from(frame.replaced > 0);
                last = Some(pose);
            }
            let last = last.expect("a pose");
            assert!(converge_graded(&mut context).is_some(), "{name}: the last set lands");
            let frame = cut_frame(&mut context, &last, 0.25).expect("the pose's pieces");
            assert_eq!(frame.open_outside, 0, "{name} converged: {frame:?}");
        }
    }
    assert!(replacing > 0, "no pose replaced a published piece");
}

#[test]
fn graded_tiles_of_drags_commits_undo_and_loads_equal_fresh_bakes() {
    for case in cases() {
        for sloped in [false, true] {
            let name = format!("{} sloped {sloped}", case.name);
            let order: Vec<usize> = (0..case.roads.len()).collect();
            let mut core = committed_on(case.world_m, &case.roads, &order, sloped);
            core.benchmark_mode = false;
            core.refresh_road_terrain_inputs();
            let mut context = RoadPreviewContext::capture(
                road_tool_snapshot_from_core(&core).expect("current roadbed"),
            );
            // The drag: the stroke grows from its start towards its end, a frame a pose, each
            // frame after the set in flight landed (the synchronous path), then the catch-up
            // frame that lands the last pose's set.
            let [start, end] = case.drag;
            let poses: Vec<_> = [0.4, 0.6, 0.8, 1.0]
                .map(|u| stroke(&core, [start, start.lerp(end, u)]))
                .to_vec();
            let mut roadbeds = Vec::new();
            let mut last = None;
            for (index, points) in poses.iter().enumerate() {
                context.graded.wait();
                let pose = preview(&mut context, points);
                let pieces = pose.pieces.as_ref().unwrap_or_else(|| {
                    panic!("{name} pose {index}: {}", pose.validation.invalid_reason)
                });
                let label = format!("{name} pose {index}");
                roadbeds.push(pieces.roadbed.snapshot());
                check_frame(&label, &context, &core, &pieces.graded, &roadbeds);
                let behind = (index > 0).then_some(1);
                assert_eq!(pieces.graded.behind, behind, "{label}: the set before shown");
                assert!(context.graded.displayed().is_empty(), "{label}: none under the road");
                assert_eq!(pieces.graded.pending, 1, "{label}: the pose's set in flight");
                last = Some(pose);
            }
            let mut pose = last.unwrap();
            let pieces = pose.pieces.as_mut().unwrap();
            context.graded.wait();
            let graded = context.catch_up_graded().expect("the last pose's set lands");
            let label = format!("{name} catch-up frame");
            let shown = check_frame(&label, &context, &core, &graded, &roadbeds);
            assert_eq!((graded.behind, graded.pending), (Some(0), 0), "{name}: converged");
            assert!(!shown.is_empty(), "{name}: the pose grades tiles");
            assert_eq!(
                stage_bits(context.graded.displayed()),
                stage_bits(&shown),
                "{name}: the converged set is displayed"
            );
            pieces.graded = graded;
            assert_eq!(
                stage_bits(&shown),
                fresh(
                    &context.view.terrain,
                    &pieces.roadbed,
                    &core.allocator,
                    &shown
                ),
                "{name}: the converged tiles are the fresh bake of the last pose"
            );
            let (points, pose) = (poses[poses.len() - 1].clone(), Arc::new(pose));
            let posed = Arc::clone(&shown);

            // Before the commit: the tiles the commit will replace, baked fresh.
            let before = live_fresh(&mut core, &posed);
            commit(&mut core, &points, Some(pose));
            let committed = last_tiles(&core);
            let metrics = &core.last_road_edit_metrics;
            assert_eq!(
                (metrics.graded_adopted, metrics.graded_baked),
                (committed.len(), 0),
                "{name}: the commit adopts the last pose's tiles"
            );
            assert_eq!(
                stage_bits(&committed),
                stage_bits(&posed),
                "{name}: commit = pose"
            );
            assert_eq!(
                stage_bits(&committed),
                live_fresh(&mut core, &committed),
                "{name}: the commit's tiles are the fresh bake of the committed city"
            );

            // Undo: the kept tiles are the pre-commit tiles, adopted.
            let kept = core
                .undo_stack
                .back()
                .and_then(|record| record.graded.as_ref());
            let kept = kept.expect("the commit's undo record keeps its graded tiles");
            let kept = kept.wait().expect("the kept tiles bake").clone();
            assert_eq!(
                stage_bits(&kept),
                before,
                "{name}: the undo record keeps the tiles the commit replaced"
            );
            assert!(core.undo_action_internal(), "{name}: undo");
            let undone = last_tiles(&core);
            assert_eq!(
                (core.last_graded_stats.adopted, core.last_graded_stats.baked),
                (undone.len(), 0),
                "{name}: undo swaps the kept tiles back"
            );
            assert_eq!(
                stage_bits(&undone),
                before,
                "{name}: undo restores the tiles"
            );
            assert_eq!(
                stage_bits(&undone),
                live_fresh(&mut core, &undone),
                "{name}: the undone tiles are the fresh bake of the restored city"
            );

            // The same stroke again, without a preview: the first commit's tiles.
            commit(&mut core, &points, None);
            let recommitted = last_tiles(&core);
            assert_eq!(
                stage_bits(&recommitted),
                stage_bits(&committed),
                "{name}: a recommit equals the commit"
            );

            // Save and load: residency bakes the same tiles on the loaded city.
            let path = temp_save_path("graded_stage");
            core.save_game_settled(path.to_str().unwrap(), None)
                .expect("the fixture saves");
            let mut loaded = test_core();
            let result = loaded.load_game_internal(path.to_str().unwrap());
            std::fs::remove_file(&path).unwrap();
            result.expect("the fixture loads");
            loaded.precompute_road_mesh_data();
            // The base revisions in the inputs are the core's counters, not saved; the tile
            // data is the content.
            let data = |bits: StageBits| -> Vec<_> {
                bits.into_iter()
                    .map(|(key, bits)| (key, (bits.0, bits.1, bits.2, bits.3, bits.4)))
                    .collect()
            };
            assert_eq!(
                data(live_fresh(&mut loaded, &committed)),
                data(stage_bits(&committed)),
                "{name}: the loaded city bakes the committed tiles"
            );
        }
    }
}

// TERRAIN-12 (T60), `TERRAIN-14`: a stroke swung sideways after it converged hands the renderer
// only the latest pose's whole set (checked in check_frame): nothing under a moved road, the
// pose's set once it lands; a set adopts every tile of the set before it whose inputs the move
// left unchanged; a pose that draws no road hands every displayed tile back.
#[test]
fn a_swung_preview_displays_only_exact_tiles_and_an_invalid_pose_none() {
    let case = &cases()[0];
    let mut core = committed_on(case.world_m, &case.roads, &[0], true);
    core.benchmark_mode = false;
    core.refresh_road_terrain_inputs();
    let mut context =
        RoadPreviewContext::capture(road_tool_snapshot_from_core(&core).expect("current roadbed"));
    let start = case.drag[0];
    let mut roadbeds = Vec::new();
    let mut renderer = std::collections::BTreeMap::new();
    let mut changes = crate::nodes::sim::core::ShownChanges::default();
    let mut draw = |context: &mut RoadPreviewContext| {
        context.graded.take_shown_changes(&mut changes);
        for tile in &changes.removed {
            renderer.remove(&(tile.x, tile.z));
        }
        // `TERRAIN-14` commit 2: the set's job packed each tile as the frame packed it before.
        let epoch = i64::try_from(context.graded.epoch()).unwrap();
        let cell_m = f64::from(context.view.terrain.cell_size_m());
        for &index in &changes.changed {
            let tile = &changes.shown.stage.tiles()[index];
            let fresh = PackedTile::pack(tile, epoch, cell_m, Default::default());
            assert_eq!(changes.shown.packed[index].bytes(), fresh.bytes(), "the job's pack");
            renderer.insert((tile.tile.x, tile.tile.z), tile.clone());
        }
        renderer.len()
    };
    for (index, x) in [0.0f32, 12.0, 24.0, 24.0].into_iter().enumerate() {
        let end = Vector2::new(x, case.drag[1].y);
        let pose = preview(&mut context, &stroke(&core, [start, end]));
        let pieces = pose.pieces.as_ref().expect("the swing's poses are valid");
        let label = format!("swing pose {index}");
        roadbeds.push(pieces.roadbed.snapshot());
        check_frame(&label, &context, &core, &pieces.graded, &roadbeds);
        assert_eq!(draw(&mut context), 0, "{label}: nothing under the moved road");
        let graded = converge_graded(&mut context).expect("the pose's set lands");
        let label = format!("swing pose {index} landed");
        let shown = check_frame(&label, &context, &core, &graded, &roadbeds);
        assert_eq!(graded.behind, Some(0), "{label}");
        assert_eq!(draw(&mut context), shown.len(), "{label}: the whole set drawn");
        if index == 3 {
            assert_eq!(
                (graded.stats.adopted, graded.stats.baked),
                (shown.len(), 0),
                "{label}: the repeated pose adopts every tile of the set before it"
            );
        }
    }
    let drawn = draw(&mut context);
    assert!(drawn > 0, "the converged pose's tiles are drawn");
    // A pose that compiles nothing (a stroke too short to plan) draws no road: no preview terrain.
    let pose = preview(&mut context, &stroke(&core, [start, start]));
    assert!(pose.pieces.is_none(), "the degenerate stroke has no pieces");
    let mut changes = crate::nodes::sim::core::ShownChanges::default();
    context.graded.take_shown_changes(&mut changes);
    assert!(changes.changed.is_empty(), "nothing new is shown");
    assert_eq!(changes.removed.len(), drawn, "every drawn tile is handed back");
    assert!(context.graded.displayed().is_empty());
}

// `TERRAIN-14`: a set of a pose that a release or a pose without a drawn road invalidated is
// dropped as it lands and never displays; the set it would have replaced stays the adoption pool.
#[test]
fn a_set_of_an_invalidated_pose_never_displays() {
    let case = &cases()[0];
    let core = committed_on(case.world_m, &case.roads, &[0], true);
    let [start, end] = case.drag;
    let snapshot = |core: &mut SimCore| {
        core.refresh_road_terrain_inputs();
        RoadPreviewContext::capture(road_tool_snapshot_from_core(core).expect("current roadbed"))
    };
    let mut core = core;
    for release in [false, true] {
        let mut context = snapshot(&mut core);
        context.graded.defer_jobs();
        let pose = preview(&mut context, &stroke(&core, [start, end]));
        assert_eq!(pose.pieces.as_ref().unwrap().graded.pending, 1);
        if release {
            context.graded.release();
        } else {
            let none = preview(&mut context, &stroke(&core, [start, start]));
            assert!(none.pieces.is_none(), "the degenerate stroke has no pieces");
        }
        assert_eq!(context.graded.run_deferred(), 1, "release {release}: the set ran");
        assert!(context.catch_up_graded().is_none(), "release {release}: dropped as it lands");
        assert_eq!(context.graded.pending_sets(), 0, "release {release}");
        assert!(context.graded.displayed().is_empty(), "release {release}");
        let mut changes = crate::nodes::sim::core::ShownChanges::default();
        context.graded.take_shown_changes(&mut changes);
        assert!(changes.changed.is_empty() && changes.removed.is_empty(), "release {release}");
    }
}

// `TERRAIN-14`: newest wins. While a set is in flight a newer pose replaces the queued one, which
// never starts a job; the set in flight lands (behind, not displayed under the newer road), then
// the newest pose's set runs and displays.
#[test]
fn a_queued_pose_replaced_by_a_newer_one_starts_no_job() {
    let case = &cases()[0];
    let mut core = committed_on(case.world_m, &case.roads, &[0], true);
    core.refresh_road_terrain_inputs();
    let mut context =
        RoadPreviewContext::capture(road_tool_snapshot_from_core(&core).expect("current roadbed"));
    context.graded.defer_jobs();
    let [start, end] = case.drag;
    let mut roadbeds = Vec::new();
    for u in [0.5, 0.75, 1.0] {
        let pose = preview(&mut context, &stroke(&core, [start, start.lerp(end, u)]));
        roadbeds.push(pose.pieces.as_ref().expect("the pose's pieces").roadbed.snapshot());
    }
    assert_eq!(context.graded.pending_sets(), 2, "one set in flight, one pose queued");
    assert_eq!(context.graded.run_deferred(), 1, "the first pose's set");
    let first = context.catch_up_graded().expect("the first set lands");
    check_frame("first", &context, &core, &first, &roadbeds);
    assert_eq!(first.behind, Some(2), "the first pose's set, two poses behind");
    assert!(context.graded.displayed().is_empty(), "not under the newest road");
    assert_eq!(context.graded.run_deferred(), 1, "only the newest pose's set runs");
    let newest = context.catch_up_graded().expect("the newest set lands");
    let shown = check_frame("newest", &context, &core, &newest, &roadbeds);
    assert_eq!((newest.behind, newest.pending), (Some(0), 0));
    assert_eq!(stage_bits(context.graded.displayed()), stage_bits(&shown));
    assert_eq!(context.graded.run_deferred(), 0, "no job for the replaced pose");
}

// T27 (d), `TERRAIN-14`: a click right after a fast drag, before the last pose's set has landed,
// commits the tiles a click after the converged drag commits, bitwise: the commit adopts the
// landed set's tiles whose inputs match and bakes the rest in its own frame. On the synchronous
// path the two drags' pose frames show the same sets.
#[test]
fn a_commit_right_after_a_fast_drag_bakes_what_the_preview_had_not() {
    let case = &cases()[3];
    let order: Vec<usize> = (0..case.roads.len()).collect();
    let [start, end] = case.drag;
    let mut runs = Vec::new();
    for converge in [false, true] {
        let mut core = committed_on(case.world_m, &case.roads, &order, true);
        core.benchmark_mode = false;
        core.refresh_road_terrain_inputs();
        let mut context = RoadPreviewContext::capture(
            road_tool_snapshot_from_core(&core).expect("current roadbed"),
        );
        let poses: Vec<_> = [0.4, 0.6, 0.8, 1.0]
            .map(|u| stroke(&core, [start, start.lerp(end, u)]))
            .to_vec();
        let drag = drag(&mut context, &poses, [1, 1], converge);
        let pose_digests: Vec<_> = drag.frames[..poses.len()]
            .iter()
            .map(|frame| frame["digest"].clone())
            .collect();
        let pending = drag.preview.pieces.as_ref().unwrap().graded.pending;
        commit(&mut core, &drag.points, Some(Arc::new(drag.preview)));
        let tiles = last_tiles(&core);
        let metrics = &core.last_road_edit_metrics;
        let (adopted, baked) = (metrics.graded_adopted, metrics.graded_baked);
        assert_eq!(adopted + baked, tiles.len(), "converge {converge}");
        assert_eq!(
            stage_bits(&tiles),
            live_fresh(&mut core, &tiles),
            "converge {converge}: the committed tiles are the fresh bake"
        );
        if converge {
            assert_eq!(baked, 0, "the converged preview's tiles are all adopted");
        } else {
            assert!(
                pending > 0 && baked > 0,
                "the fast click bakes the unstaged tiles"
            );
        }
        runs.push((pose_digests, stage_bits(&tiles)));
    }
    assert_eq!(runs[0].0, runs[1].0, "the pose frames show the same tiles");
    assert_eq!(
        runs[0].1, runs[1].1,
        "the fast click commits the converged click's tiles"
    );
}

#[test]
fn a_stale_context_commit_bakes_and_equals_a_fresh_bake() {
    let side = [Vector2::ZERO, Vector2::new(0.0, ARM_M)];
    let elsewhere: Stroke = ([Vector2::new(-ARM_M, 120.0), Vector2::new(ARM_M, 120.0)], 1);
    for sloped in [false, true] {
        let mut core = committed(&[THROUGH], &[0], sloped);
        core.refresh_road_terrain_inputs();
        let mut context = RoadPreviewContext::capture(
            road_tool_snapshot_from_core(&core).expect("current roadbed"),
        );
        let points = stroke(&core, side);
        let stale = Arc::new(preview(&mut context, &points));
        let other = stroke(&core, elsewhere.0);
        commit(&mut core, &other, None);
        commit(&mut core, &points, Some(stale));
        let tiles = last_tiles(&core);
        assert_eq!(
            core.last_road_edit_metrics.graded_adopted, 0,
            "sloped {sloped}: a stale context's tiles are not offered"
        );
        assert_eq!(
            stage_bits(&tiles),
            live_fresh(&mut core, &tiles),
            "sloped {sloped}: the stale commit's tiles are the fresh bake"
        );
        let mut control = committed(&[THROUGH, elsewhere], &[0, 1], sloped);
        commit(&mut control, &points, None);
        assert_eq!(
            stage_bits(&tiles),
            stage_bits(&last_tiles(&control)),
            "sloped {sloped}: the stale commit equals a fresh commit"
        );
    }
}

// `ROAD-61` round R8e: a tunnel stroke through the 1:2 hill, its approaches in walled cuts. The
// preview's converged tiles (with the trough's walls), the commit, the undo and a recommit each
// equal the fresh bake of the state they stand for, bitwise. (The test hill's heightmap is set
// without a world config, so its save does not load; the load is the tunnel-free cases'.)
#[test]
fn tunnel_tiles_of_a_preview_commit_undo_and_load_equal_fresh_bakes() {
    use super::road_tunnels_fixtures::{THROUGH_HILL, hill_core};
    let mut core = hill_core(80.0);
    core.refresh_road_terrain_inputs();
    let points = THROUGH_HILL.to_vec();
    let mut context =
        RoadPreviewContext::capture(road_tool_snapshot_from_core(&core).expect("current roadbed"));
    let request = |context: &RoadPreviewContext| RoadPreviewRequest {
        surface_generation: context.view.surface_generation,
        points: points.clone(),
        fwd_lanes: 1,
        bkw_lanes: 1,
        snap_to_existing_roads: false,
        profile: crate::simulation::network::road_edit::RoadProfile::Tunnel,
        median: None,
        parking: crate::simulation::network::graph::RoadParking::NONE,
        attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
    };
    let mut pose = context.preview_road(request(&context));
    let pieces = pose.pieces.as_mut().expect("the tunnel's pieces");
    pieces.graded = converge_graded(&mut context).expect("the pose's set lands");
    assert_eq!(pieces.graded.pending, 0, "converged");
    let shown = Arc::clone(pieces.graded.stage.as_ref().expect("the pose's tiles bake"));
    assert!(
        shown.tiles().iter().any(|held| !held.payload.walls.is_empty()),
        "the trough's walls are in the pose's tiles"
    );
    assert_eq!(
        stage_bits(&shown),
        fresh(&context.view.terrain, &pieces.roadbed, &core.allocator, &shown),
        "the pose's tiles are the fresh bake"
    );
    let before = live_fresh(&mut core, &shown);
    let commit = |core: &mut SimCore, preview: Option<Arc<RoadPreview>>| {
        let outcome = core.commit_road(
            RoadCommitRequest {
                points: points.clone(),
                fwd_lanes: 1,
                bkw_lanes: 1,
                snap_to_existing_roads: false,
                profile: crate::simulation::network::road_edit::RoadProfile::Tunnel,
                median: None,
                parking: crate::simulation::network::graph::RoadParking::NONE,
                attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
                preview,
            },
            std::time::Instant::now(),
            Default::default(),
        );
        assert!(outcome.committed, "{}", outcome.rejection);
    };
    commit(&mut core, Some(Arc::new(pose)));
    let committed = last_tiles(&core);
    assert_eq!(stage_bits(&committed), stage_bits(&shown), "commit = pose");
    assert_eq!(
        stage_bits(&committed),
        live_fresh(&mut core, &committed),
        "the commit's tiles are the fresh bake of the committed city"
    );
    assert!(core.undo_action_internal(), "undo");
    let undone = last_tiles(&core);
    assert_eq!(stage_bits(&undone), before, "undo restores the tiles");
    assert_eq!(stage_bits(&undone), live_fresh(&mut core, &undone));
    commit(&mut core, None);
    let recommitted = last_tiles(&core);
    assert_eq!(stage_bits(&recommitted), stage_bits(&committed), "recommit = commit");
}
