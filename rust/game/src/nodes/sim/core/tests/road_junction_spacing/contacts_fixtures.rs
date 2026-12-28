// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `contacts` that other test modules use too.

use crate::nodes::sim::core::{RoadPreviewRequest, SimCore};
use crate::nodes::sim::core::road_commit::{RoadCommitOutcome, RoadCommitRequest};
use crate::nodes::sim::core::road_preview::RoadPreview;
use crate::nodes::sim::core::tests::road_edit_order_fixtures::committed_on;
use crate::nodes::sim::core::tests::road_preview_fixtures::context;
use crate::simulation::network::graph::RoadParking;
use crate::simulation::network::road_types::RoadAttributes;
use godot::prelude::{Vector2, Vector3};
use std::sync::Arc;

pub(super) fn lay(core: &SimCore, points: &[Vector2]) -> Vec<Vector3> {
    points
        .iter()
        .map(|&point| {
            Vector3::new(
                point.x,
                core.get_world_surface_height_internal(point),
                point.y,
            )
        })
        .collect()
}

// As `preview_lanes`, with kerbside `parking`.
pub(super) fn preview_parked(
    core: &mut SimCore,
    points: &[Vector3],
    (fwd, bkw): (u8, u8),
    snap: bool,
    parking: RoadParking,
) -> (
    Arc<RoadPreview>,
    crate::simulation::network::render::RoadChunkMap,
) {
    let mut view = context(core);
    let chunks = view.view.road_mesh_chunks.clone();
    let surface_generation = view.view.surface_generation;
    let preview = view.preview_road(RoadPreviewRequest {
        parking,
        surface_generation,
        points: points.to_vec(),
        fwd_lanes: i32::from(fwd),
        bkw_lanes: i32::from(bkw),
        snap_to_existing_roads: snap,
        profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
        median: None,
        attributes: RoadAttributes::DEFAULT,
    });
    (Arc::new(preview), chunks)
}

// A 2-lane road along `points` with kerbside `parking`, committed without a preview.
pub(super) fn commit_parked(core: &mut SimCore, points: &[Vector3], parking: RoadParking) -> RoadCommitOutcome {
    core.commit_road(
        RoadCommitRequest {
            parking,
            points: points.to_vec(),
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: false,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            attributes: RoadAttributes::DEFAULT,
            preview: None,
        },
        std::time::Instant::now(),
        Default::default(),
    )
}

pub(super) fn v(x: f32, z: f32) -> Vector2 {
    Vector2::new(x, z)
}

// A flat city of roads with `lanes` each way, drawn in order, its edits recording their undo.
pub(super) fn city(roads: &[[(f32, f32); 2]], lanes: i32) -> SimCore {
    let strokes: Vec<_> = roads
        .iter()
        .map(|&[a, b]| ([v(a.0, a.1), v(b.0, b.1)], lanes))
        .collect();
    let order: Vec<usize> = (0..strokes.len()).collect();
    let mut core = committed_on(512.0, &strokes, &order, false);
    core.benchmark_mode = false;
    core
}
