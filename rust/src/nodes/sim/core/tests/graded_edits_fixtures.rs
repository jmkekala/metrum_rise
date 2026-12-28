// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `graded_edits` that other test modules use too.

use crate::nodes::sim::core::road_commit::RoadCommitRequest;
use crate::nodes::sim::core::tests::SimCore;
use crate::nodes::sim::core::tests::road_edit_order_fixtures::Stroke;
use godot::prelude::Vector3;

pub(super) fn commit_stroke(core: &mut SimCore, (ends, lanes): Stroke) {
    let points = ends
        .map(|point| {
            Vector3::new(
                point.x,
                core.get_world_surface_height_internal(point),
                point.y,
            )
        })
        .to_vec();
    let outcome = core.commit_road(
        RoadCommitRequest {
            points,
            fwd_lanes: lanes,
            bkw_lanes: lanes,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview: None,
        },
        std::time::Instant::now(),
        Default::default(),
    );
    assert!(outcome.committed, "{}", outcome.rejection);
}
