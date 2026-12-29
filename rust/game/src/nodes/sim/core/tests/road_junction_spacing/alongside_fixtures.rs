// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `alongside` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::road_commit::{RoadCommitOutcome, RoadCommitRequest};
use crate::nodes::sim::core::road_preview::RoadPreview;
use crate::nodes::sim::core::tests::saved_and_loaded;
use crate::nodes::sim::core::tests::road_junction_spacing::roadbed_digest;
use crate::nodes::sim::core::tests::road_junction_spacing::contacts_fixtures::{
    city, lay, preview_parked,
};
use crate::nodes::sim::core::tests::road_junction_spacing::lead_ins_fixtures::drawn_of;
use crate::nodes::sim::core::tests::road_junction_spacing::stubs_and_joins_fixtures::edgeless_nodes;
use crate::nodes::sim::core::tests::road_junction_spacing_fixtures::graph_hash;
use crate::nodes::sim::core::tests::road_preview_fixtures::{
    assert_preview_composes_committed, context,
};
use crate::simulation::network::graph::RoadParking;
use crate::simulation::network::road_edit::RoadProfile;
use crate::simulation::network::road_types::RoadAttributes;
use godot::prelude::{Vector2, Vector3};
use std::sync::Arc;

pub(super) fn commit_2_lane(
    core: &mut SimCore,
    points: &[Vector3],
    preview: Option<Arc<RoadPreview>>,
) -> RoadCommitOutcome {
    core.commit_road(
        RoadCommitRequest {
            parking: RoadParking::NONE,
            points: points.to_vec(),
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: false,
            profile: RoadProfile::FollowGround,
            median: None,
            attributes: RoadAttributes::DEFAULT,
            preview,
        },
        std::time::Instant::now(),
        Default::default(),
    )
}

// The same on a flat city of the 2-lane `roads` (`ROAD-126`'s cases at the arm limit).
pub(super) fn build_on(
    roads: &[[(f32, f32); 2]],
    ends: [Vector2; 2],
    label: &str,
) -> (SimCore, Arc<RoadPreview>, Vec<Vector3>) {
    let mut core = city(roads, 1);
    let points = lay(&core, &ends);
    let drawn = drawn_of(&mut core, &points);
    let state_before = (graph_hash(&core), roadbed_digest(&core));
    let chunks = context(&mut core).view.road_mesh_chunks.clone();
    let (preview, _) = preview_parked(&mut core, &points, (1, 1), false, RoadParking::NONE);
    assert!(
        preview.validation.is_valid,
        "{label}: {}",
        preview.validation.invalid_reason
    );
    let pieces = preview.pieces.as_ref().expect("a valid stroke compiles");
    let outcome = commit_2_lane(&mut core, &points, Some(Arc::clone(&preview)));
    assert!(outcome.committed, "{label}: {}", outcome.rejection);
    assert_preview_composes_committed(&core, &chunks, pieces, label);
    assert!(
        core.transit_network.roadbed.failed_nodes().is_empty(),
        "{label}"
    );
    assert_eq!(edgeless_nodes(&core), 0, "{label}");
    let state_after = (graph_hash(&core), roadbed_digest(&core));
    let loaded = saved_and_loaded(&mut core, label);
    assert_eq!(edgeless_nodes(&loaded), 0, "{label}: loaded");
    assert!(core.undo_action_internal(), "{label}");
    core.precompute_road_mesh_data();
    assert_eq!(
        (graph_hash(&core), roadbed_digest(&core)),
        state_before,
        "{label}: undo"
    );
    assert!(
        commit_2_lane(&mut core, &points, None).committed,
        "{label}: redo"
    );
    core.precompute_road_mesh_data();
    assert_eq!(
        (graph_hash(&core), roadbed_digest(&core)),
        state_after,
        "{label}: redo"
    );
    (core, preview, drawn)
}
