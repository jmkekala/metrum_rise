// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `road_gravel` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::road_commit::RoadCommitRequest;
use crate::nodes::sim::road_tool::intent::type_spec;
use crate::simulation::network::graph::{RoadMedian, RoadParking};
use crate::simulation::network::road_edit::RoadProfile;
use crate::simulation::network::road_types::{BUILTIN_ROAD_TYPES, RoadAttributes, RoadType};
use godot::prelude::Vector3;

// What a stroke of the built-in type `id` sets.
pub(super) fn attributes_of(id: &str) -> RoadAttributes {
    let ty = (BUILTIN_ROAD_TYPES.iter())
        .find(|ty| ty.id == id)
        .expect("a built-in type");
    type_spec(&RoadType::from_builtin(ty))
        .expect("usable")
        .attributes
}

pub(super) fn gravel() -> RoadAttributes {
    attributes_of("builtin:gravel")
}

// One 1 + 1 stroke through `points` (x, z) as the road tool commits it: `""`, or the refusal.
pub(super) fn draw(
    core: &mut SimCore,
    points: &[(f32, f32)],
    (median, parking): (Option<RoadMedian>, RoadParking),
    attributes: RoadAttributes,
) -> String {
    core.precompute_road_mesh_data();
    let outcome = core.commit_road(
        RoadCommitRequest {
            points: (points.iter())
                .map(|&(x, z)| Vector3::new(x, core.heightmap.sample_height_world(x, z), z))
                .collect(),
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: RoadProfile::FollowGround,
            median,
            parking,
            attributes,
            preview: None,
        },
        std::time::Instant::now(),
        Default::default(),
    );
    outcome.rejection_reason
}

pub(super) fn plain(core: &mut SimCore, points: &[(f32, f32)], attributes: RoadAttributes) {
    assert_eq!(
        draw(core, points, (None, RoadParking::NONE), attributes),
        ""
    );
}
