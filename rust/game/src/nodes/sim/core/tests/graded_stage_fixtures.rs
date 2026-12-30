// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `graded_stage` that other test modules use too.

use crate::nodes::sim::core::{SimCore, road_tool_snapshot_from_core};
use crate::nodes::sim::core::graded_stage::GradedPose;
use crate::nodes::sim::core::road_commit::RoadCommitRequest;
use crate::nodes::sim::core::road_preview::{RoadPreview, RoadPreviewRequest};
use crate::nodes::sim::core::road_tool_context::RoadPreviewContext;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::terrain::graded::{Level, SiteSource, TilePayload, TileStage, bake_tiles};
use godot::prelude::Vector3;
use std::sync::Arc;

pub(crate) fn preview(context: &mut RoadPreviewContext, points: &[Vector3]) -> RoadPreview {
    let surface_generation = context.view.surface_generation;
    context.preview_road(RoadPreviewRequest {
        surface_generation,
        points: points.to_vec(),
        fwd_lanes: 1,
        bkw_lanes: 1,
        snap_to_existing_roads: true,
        profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
        median: None,
        parking: crate::simulation::network::graph::RoadParking::NONE,
        attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
    })
}

pub(crate) fn commit(core: &mut SimCore, points: &[Vector3], preview: Option<Arc<RoadPreview>>) {
    let outcome = core.commit_road(
        RoadCommitRequest {
            points: points.to_vec(),
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview,
        },
        std::time::Instant::now(),
        Default::default(),
    );
    assert!(outcome.committed, "{}", outcome.rejection);
}

// What a tile's bytes and inputs are, bit for bit.
pub(crate) type TileBits = (
    Vec<[u32; 4]>,
    Vec<[u32; 4]>,
    Vec<[u32; 4]>,
    String,
    bool,
    String,
);

// Each tile's bits by level and tile, in stage order.
pub(crate) type StageBits = Vec<((Level, (i32, i32)), TileBits)>;

fn tile_bits(payload: &TilePayload) -> TileBits {
    let bits = |rows: &[[f32; 4]]| rows.iter().map(|row| row.map(f32::to_bits)).collect();
    (
        bits(&payload.texels),
        bits(&payload.seams),
        bits(payload.edges.as_flattened()),
        // `Debug` prints each float's shortest round-trip form: equal text is equal bits.
        format!("{:?}", payload.walls),
        payload.graded,
        format!("{:?}", payload.inputs),
    )
}

pub(crate) fn stage_bits(stage: &TileStage) -> StageBits {
    stage
        .tiles()
        .iter()
        .map(|held| {
            (
                (held.level, (held.tile.x, held.tile.z)),
                tile_bits(&held.payload),
            )
        })
        .collect()
}

// The fresh bake of `stage`'s tiles over the given state.
pub(crate) fn fresh(
    terrain: &TerrainSystem,
    roadbed: &RoadbedSystem,
    sites: &impl SiteSource,
    stage: &TileStage,
) -> StageBits {
    stage
        .tiles()
        .iter()
        .map(|held| {
            let mut out = Vec::new();
            bake_tiles(terrain, roadbed, sites, &[held.tile], held.level, &mut out)
                .expect("the tile bakes");
            ((held.level, (held.tile.x, held.tile.z)), tile_bits(&out[0]))
        })
        .collect()
}

pub(crate) fn live_fresh(core: &mut SimCore, stage: &TileStage) -> StageBits {
    if !core.allocator.building_site_query_index_ready() {
        core.allocator
            .prepare_building_site_query_index(core.config.zone_cell_m);
    }
    fresh(
        &core.heightmap,
        &core.transit_network.roadbed,
        &core.allocator,
        stage,
    )
}

pub(crate) fn last_tiles(core: &SimCore) -> Arc<TileStage> {
    Arc::clone(
        core.last_graded_tiles
            .as_ref()
            .expect("the graded tiles bake"),
    )
}

/// A digest of a stage's products, untimed, to compare builds bitwise.
pub(crate) fn stage_digest(stage: &TileStage) -> String {
    let payloads = stage.tiles().iter().map(|held| &*held.payload);
    let digest = crate::simulation::terrain::graded::fixtures::payload_digest(payloads);
    format!("{digest:016x}")
}

// T65 option (c) (`ROAD-112` round G2): what one drawn frame of a pose shows where it replaces
// published pieces. The road draws the pose's roadbed (the published chunks with the replaced runs
// collapsed and the rebuilt pieces over them); the terrain draws the displayed pose tiles, else the
// published tiles, which discard the published grounded coverage. Sampled every `step` metres
// over the replaced pieces' bounds (outside them every published cut lies under a piece the road
// still draws, at the published top): `holes` the published cut's points with no drawn road,
// `open` those where the drawn road's top differs from the published one (a hole, or a step at the
// cut: the background shows past it), `open_outside` those outside the backstop tiles
// (`GradedPreview::cut_tiles`), `steps` the open points at the cut's edge (a neighbour a step away
// lies outside it) with the most the drawn top lies below (`drop_max_m`) and above (`rise_max_m`)
// the published one there, and `over_road` the backstop tiles' cut points where the published
// ground (the inside rule) stands above the drawn top, which a backstop at the ground's own
// depth would show over the road (the most: `over_max_m`); `rule_us` the backstop tiles' cost.
#[derive(Debug, Default)]
pub(crate) struct CutFrame {
    pub(crate) replaced: usize,
    pub(crate) rule_tiles: usize,
    pub(crate) rule_us: f64,
    pub(crate) displayed: usize,
    pub(crate) holes: usize,
    pub(crate) open: usize,
    pub(crate) open_outside: usize,
    pub(crate) steps: usize,
    pub(crate) drop_max_m: f64,
    pub(crate) rise_max_m: f64,
    pub(crate) over_road: usize,
    pub(crate) over_max_m: f64,
}

impl CutFrame {
    fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "replaced": self.replaced, "rule_tiles": self.rule_tiles, "rule_us": self.rule_us,
            "displayed": self.displayed, "holes": self.holes, "open": self.open,
            "open_outside": self.open_outside, "steps": self.steps,
            "drop_max_m": self.drop_max_m, "rise_max_m": self.rise_max_m,
            "over_road": self.over_road, "over_max_m": self.over_max_m,
        })
    }
}

pub(crate) fn cut_frame(
    context: &mut RoadPreviewContext,
    preview: &RoadPreview,
    step: f64,
) -> Option<CutFrame> {
    use crate::simulation::terrain::graded::TileKey;
    let pieces = preview.pieces.as_ref()?;
    let published = Arc::clone(&context.view.roadbed);
    let drawn = &pieces.roadbed;
    let started = std::time::Instant::now();
    let rule = context
        .graded
        .cut_tiles(&published, Some(&pieces.delta))
        .to_vec();
    let mut frame = CutFrame {
        rule_us: started.elapsed().as_secs_f64() * 1e6,
        rule_tiles: rule.len(),
        ..CutFrame::default()
    };
    let mut displayed: Vec<TileKey> = (context.graded.displayed().tiles().iter())
        .map(|tile| tile.tile)
        .collect();
    displayed.sort_unstable();
    frame.displayed = displayed.len();
    let replaced: Vec<_> = (pieces.delta.pieces())
        .filter_map(|(id, _)| published.piece_mesh(id))
        .collect();
    frame.replaced = replaced.len();
    if replaced.is_empty() {
        return Some(frame);
    }
    let mut bounds = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    for mesh in &replaced {
        let [a, b, c, d] = mesh.bounds_xz();
        bounds = [bounds[0].min(a), bounds[1].min(b), bounds[2].max(c), bounds[3].max(d)];
    }
    let (nx, nz) = (
        ((bounds[2] - bounds[0]) / step).ceil() as i64,
        ((bounds[3] - bounds[1]) / step).ceil() as i64,
    );
    let cut = |x: f64, z: f64| published.grounded_height_at(x as f32, z as f32).is_some();
    context.view.with_graded_surface(|surface, scratch| {
        for i in 0..=nx {
            for j in 0..=nz {
                let (x, z) = (bounds[0] + i as f64 * step, bounds[1] + j as f64 * step);
                if !cut(x, z) {
                    continue;
                }
                let tile = TileKey::at(x, z);
                if displayed.binary_search(&tile).is_ok() {
                    // The pose's exact tile: its cut is the drawn road's.
                    continue;
                }
                let in_rule = rule.binary_search(&tile).is_ok();
                let (old, new) = (
                    published.height_at(x as f32, z as f32),
                    drawn.height_at(x as f32, z as f32),
                );
                frame.holes += usize::from(new.is_none());
                if old != new {
                    frame.open += 1;
                    frame.open_outside += usize::from(!in_rule);
                    let edge = [(step, 0.0), (-step, 0.0), (0.0, step), (0.0, -step)]
                        .iter()
                        .any(|&(dx, dz)| !cut(x + dx, z + dz));
                    if edge && let (Some(old), Some(new)) = (old, new) {
                        let drop = f64::from(old) - f64::from(new);
                        frame.steps += 1;
                        frame.drop_max_m = frame.drop_max_m.max(drop);
                        frame.rise_max_m = frame.rise_max_m.max(-drop);
                    }
                }
                if let (true, Some(top)) = (in_rule, new) {
                    let above = surface.ground_height_at(x, z, scratch) - f64::from(top);
                    if above > 0.0 {
                        frame.over_road += 1;
                        frame.over_max_m = frame.over_max_m.max(above);
                    }
                }
            }
        }
    });
    Some(frame)
}

// The spike's record of a frame, with `METRUM_CUT_SPIKE` set (sampled every
// `METRUM_CUT_SPIKE_STEP` metres, 0.25 by default).
fn cut_spike(context: &mut RoadPreviewContext, preview: &RoadPreview) -> Option<serde_json::Value> {
    std::env::var_os("METRUM_CUT_SPIKE")?;
    let step = std::env::var("METRUM_CUT_SPIKE_STEP")
        .ok()
        .and_then(|step| step.parse().ok())
        .unwrap_or(0.25);
    cut_frame(context, preview, step).map(|frame| frame.json())
}

/// A dragged stroke's frames on the road tool's preview (`TERRAIN-14`).
pub(crate) struct Drag {
    /// Per frame what its graded terrain did: `pose` (1-based; `null` for a catch-up frame),
    /// `frame_ms` (the frame's terrain work), the newest landed set's `select_ms`, `bake_ms`,
    /// `wanted`, `adopted` and `baked` (its job's), `pending` (sets still to land), `behind`
    /// (poses the set is behind the latest), `job_ms` (a set that landed in the frame: its job
    /// from start to landing), `displayed` (tiles the renderer draws), the set's `digest` and
    /// the call's `span_ms` on the benchmark clock. A catch-up frame that landed no set has
    /// `landed: false` and its `frame_ms` only.
    pub(crate) frames: Vec<serde_json::Value>,
    /// The slowest frame's terrain work, milliseconds.
    pub(crate) frame_max_ms: f64,
    /// The catch-up frames after the last pose (polls, with or without a set landing).
    pub(crate) catch_up_frames: usize,
    /// The last pose's points and preview, its graded tiles those shown after the last frame.
    pub(crate) points: Vec<Vector3>,
    pub(crate) preview: RoadPreview,
}

fn frame_record(
    pose: Option<usize>,
    graded: &GradedPose,
    displayed: usize,
    span: serde_json::Value,
) -> serde_json::Value {
    let stats = graded.stats;
    serde_json::json!({
        "pose": pose, "span_ms": span, "frame_ms": graded.frame_ms,
        "select_ms": stats.select_ms, "bake_ms": stats.bake_ms, "wanted": stats.wanted,
        "adopted": stats.adopted, "baked": stats.baked, "pending": graded.pending,
        "behind": graded.behind, "job_ms": graded.job_ms, "displayed": displayed,
        "error": graded.stage.as_ref().err().map(|e| format!("{e:?}")),
        "digest": graded.stage.as_deref().ok().map(stage_digest),
    })
}

// The drag benchmarks' frame pacing (`METRUM_DRAG_FRAME_MS`, milliseconds a frame): none by
// default.
fn frame_pacing() -> Option<std::time::Duration> {
    let ms: f64 = std::env::var("METRUM_DRAG_FRAME_MS").ok()?.parse().ok()?;
    Some(std::time::Duration::from_secs_f64(ms / 1000.0))
}

/// The drag benchmarks' poses a stroke (`METRUM_DRAG_POSES`, 8 by default): more poses are a
/// slower drag in smaller steps.
pub(crate) fn drag_pose_count() -> usize {
    std::env::var("METRUM_DRAG_POSES")
        .ok()
        .and_then(|poses| poses.parse().ok())
        .filter(|&poses| poses > 0)
        .unwrap_or(8)
}

/// The tests' synchronous path to the preview's converged terrain: waits for each set in flight
/// and lands it until none is pending. Returns the last frame that landed a set.
pub(crate) fn converge_graded(context: &mut RoadPreviewContext) -> Option<GradedPose> {
    let mut last = None;
    while context.graded.pending_sets() > 0 {
        context.graded.wait();
        last = context.catch_up_graded().or(last);
    }
    last
}

/// Drags the stroke through `poses` (each pose's points) on `context`, one frame a pose; with
/// `converge`, then the catch-up frames until no set is pending. With `METRUM_DRAG_FRAME_MS`
/// the frames are paced as a game's (a pose or a poll a frame, the thread asleep between them,
/// so a set lands whenever its job ends); without it each frame first waits for the set in
/// flight (the synchronous path: frame `N` shows pose `N - 1`'s set and the catch-up frame the
/// last pose's), so the frames depend on the poses alone.
pub(crate) fn drag(
    context: &mut RoadPreviewContext,
    poses: &[Vec<Vector3>],
    [fwd_lanes, bkw_lanes]: [i32; 2],
    converge: bool,
) -> Drag {
    drag_with_pockets(
        context,
        poses,
        [fwd_lanes, bkw_lanes],
        converge,
        Default::default(),
    )
}

/// The same bounded drag harness with the selected road type's pocket settings.
pub(crate) fn drag_with_pockets(
    context: &mut RoadPreviewContext,
    poses: &[Vec<Vector3>],
    [fwd_lanes, bkw_lanes]: [i32; 2],
    converge: bool,
    pockets: crate::simulation::network::road_types::RoadTypePockets,
) -> Drag {
    use crate::thread_pools::spans::ms;
    let span =
        |start: std::time::Instant| serde_json::json!([ms(start), ms(std::time::Instant::now())]);
    let pacing = frame_pacing();
    let mut next_frame = std::time::Instant::now();
    let mut frame = |context: &RoadPreviewContext| match pacing {
        Some(period) => {
            next_frame += period;
            let now = std::time::Instant::now();
            if next_frame > now {
                std::thread::sleep(next_frame - now);
            } else {
                next_frame = now;
            }
        }
        None => context.graded.wait(),
    };
    let (mut frames, mut frame_max_ms, mut last) = (Vec::new(), 0.0f64, None);
    for (step, points) in poses.iter().enumerate() {
        frame(context);
        let surface_generation = context.view.surface_generation;
        let called = std::time::Instant::now();
        let preview = context.preview_road_with_hue(
            RoadPreviewRequest {
                surface_generation,
                points: points.clone(),
                fwd_lanes,
                bkw_lanes,
                snap_to_existing_roads: true,
                profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
                median: None,
                parking: crate::simulation::network::graph::RoadParking::NONE,
                attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            },
            pockets,
            None,
        );
        let span = span(called);
        let displayed = context.graded.displayed().len();
        frames.push(match preview.pieces.as_ref() {
            Some(pieces) => {
                frame_max_ms = frame_max_ms.max(pieces.graded.frame_ms);
                frame_record(Some(step + 1), &pieces.graded, displayed, span)
            }
            None => serde_json::json!({
                "pose": step + 1, "span_ms": span, "invalid": preview.validation.invalid_reason,
            }),
        });
        if let Some(cut) = cut_spike(context, &preview) {
            frames.last_mut().unwrap()["cut"] = cut;
        }
        last = Some((points.clone(), preview));
    }
    let (points, mut preview) = last.expect("a pose");
    let mut catch_up_frames = 0;
    while converge && context.graded.pending_sets() > 0 {
        frame(context);
        let called = std::time::Instant::now();
        let graded = context.catch_up_graded();
        let poll_ms = called.elapsed().as_secs_f64() * 1000.0;
        let span = span(called);
        catch_up_frames += 1;
        let Some(graded) = graded else {
            frame_max_ms = frame_max_ms.max(poll_ms);
            frames.push(serde_json::json!({
                "pose": null, "span_ms": span, "frame_ms": poll_ms, "landed": false,
            }));
            continue;
        };
        frame_max_ms = frame_max_ms.max(graded.frame_ms);
        let displayed = context.graded.displayed().len();
        frames.push(frame_record(None, &graded, displayed, span));
        if let Some(pieces) = preview.pieces.as_mut() {
            pieces.graded = graded;
        }
        if let Some(cut) = cut_spike(context, &preview) {
            frames.last_mut().unwrap()["cut"] = cut;
        }
    }
    Drag {
        frames,
        frame_max_ms,
        catch_up_frames,
        points,
        preview,
    }
}

// The commit of a drag's last pose with its preview (`TERRAIN-07-E`): its graded stage, the
// committed tiles' digest and the call's span; with what the undo record keeps, once baked.
fn click(core: &mut SimCore, drag: Drag, [fwd_lanes, bkw_lanes]: [i32; 2]) -> serde_json::Value {
    use crate::thread_pools::spans::ms;
    let called = std::time::Instant::now();
    let outcome = core.commit_road(
        RoadCommitRequest {
            points: drag.points,
            fwd_lanes,
            bkw_lanes,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview: Some(Arc::new(drag.preview)),
        },
        called,
        Default::default(),
    );
    let span = serde_json::json!([ms(called), ms(std::time::Instant::now())]);
    assert!(outcome.committed, "{}", outcome.rejection);
    let stats = core.last_graded_stats;
    let metrics = &core.last_road_edit_metrics;
    let kept = core
        .undo_stack
        .back()
        .and_then(|record| record.graded.as_ref())
        .expect("the commit keeps its replaced tiles")
        .wait()
        .map(|kept| (kept.len(), kept.payload_bytes()))
        .expect("the kept tiles bake");
    serde_json::json!({
        "ms": stats.total_ms(), "select_ms": stats.select_ms, "bake_ms": stats.bake_ms,
        "tiles": stats.wanted, "adopted": stats.adopted, "baked": stats.baked,
        "digest": core.last_graded_tiles.as_deref().ok().map(stage_digest), "span_ms": span,
        "surface_graded_ms": metrics.surface_graded_ms,
        "preview_reused": metrics.preview_plan_reused,
        "kept_tiles": kept.0, "kept_mb": kept.1 as f64 / 1e6,
    })
}

// The undo of the last commit: its graded stage, the restored tiles' digest and the call's span.
fn undo(core: &mut SimCore) -> serde_json::Value {
    use crate::thread_pools::spans::ms;
    let called = std::time::Instant::now();
    assert!(core.undo_action_internal(), "undo");
    let span = serde_json::json!([ms(called), ms(std::time::Instant::now())]);
    let stats = core.last_graded_stats;
    serde_json::json!({
        "ms": stats.total_ms(), "select_ms": stats.select_ms, "bake_ms": stats.bake_ms,
        "tiles": stats.wanted, "adopted": stats.adopted, "baked": stats.baked,
        "digest": core.last_graded_tiles.as_deref().ok().map(stage_digest), "span_ms": span,
    })
}

/// One stroke's drag benchmark (T27 (d)) on `core`, which ends as it began: the drag through
/// `poses` clicked right after its last pose's frame (`fast_commit`, before the preview has
/// caught up) and undone, then the same drag converged (`frames`: every pose frame and
/// catch-up frame) and clicked (`commit`, every tile adopted) and undone (`undo`, the kept
/// tiles adopted). `pose_frames_equal`: the two drags' pose frames showed the same tiles.
/// Commits and undos keep undo records; benchmark mode is restored after.
pub(crate) fn drag_and_click(
    core: &mut SimCore,
    poses: &[Vec<Vector3>],
    lanes: [i32; 2],
) -> serde_json::Value {
    let capture = |core: &mut SimCore| {
        core.refresh_road_terrain_inputs();
        RoadPreviewContext::capture(road_tool_snapshot_from_core(core).expect("current roadbed"))
    };
    let mode = core.benchmark_mode;
    core.benchmark_mode = false;
    let fast = drag(&mut capture(core), poses, lanes, false);
    let (fast_max, fast_digests) = (fast.frame_max_ms, pose_digests(&fast.frames, poses.len()));
    let fast_commit = click(core, fast, lanes);
    let fast_undo = undo(core);
    let converged = drag(&mut capture(core), poses, lanes, true);
    let same = fast_digests == pose_digests(&converged.frames, poses.len());
    let converged_digest = converged.frames.last().map(|frame| frame["digest"].clone());
    let (frames, frame_max_ms, catch_up_frames) = (
        converged.frames.clone(),
        converged.frame_max_ms,
        converged.catch_up_frames,
    );
    let commit = click(core, converged, lanes);
    let undo = undo(core);
    core.benchmark_mode = mode;
    serde_json::json!({
        "frames": frames, "frame_max_ms": frame_max_ms, "catch_up_frames": catch_up_frames,
        "converged_digest": converged_digest, "pose_frames_equal": same,
        "fast_frame_max_ms": fast_max, "fast_commit": fast_commit, "fast_undo": fast_undo,
        "commit": commit, "undo": undo,
    })
}

pub(super) fn pose_digests(frames: &[serde_json::Value], poses: usize) -> Vec<serde_json::Value> {
    frames[..poses]
        .iter()
        .map(|frame| frame["digest"].clone())
        .collect()
}
