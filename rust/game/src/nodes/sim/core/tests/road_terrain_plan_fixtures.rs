// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `road_terrain_plan` that other test modules use too.

use crate::nodes::sim::core::{RoadEditPlan, RoadPreviewRequest, SimCore};
use godot::prelude::Vector3;

pub(super) fn prepare_with_lanes(
    core: &mut SimCore,
    points: Vec<Vector3>,
    fwd_lanes: i32,
    bkw_lanes: i32,
) -> RoadEditPlan {
    core.precompute_road_mesh_data();
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let surface_generation = core.road_tool_surface_generation;
    RoadEditPlan::compile(
        core,
        RoadPreviewRequest {
            surface_generation,
            points,
            fwd_lanes,
            bkw_lanes,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
        },
    )
}

pub(super) fn commit_ready(core: &mut SimCore, points: Vec<Vector3>) -> RoadEditPlan {
    commit_ready_with_lanes(core, points, 1, 1)
}

pub(super) fn commit_ready_with_lanes(
    core: &mut SimCore,
    points: Vec<Vector3>,
    fwd_lanes: i32,
    bkw_lanes: i32,
) -> RoadEditPlan {
    let plan = prepare_with_lanes(core, points.clone(), fwd_lanes, bkw_lanes);
    assert_eq!(plan.status(core), "ready", "{:?}", plan.validation());
    core.transit_network.begin_road_edit();
    core.transit_network.bulk_load = true;
    let added = core.add_road_internal_with_snap_and_validation(
        points,
        fwd_lanes,
        bkw_lanes,
        true,
        Some(&plan),
    );
    assert!(added.committed, "{}", core.last_road_timing);
    assert!(added.finalized_geometry.is_some());
    core.transit_network.bulk_load = false;
    assert!(
        core.validate_staged_road_render(),
        "{}",
        core.last_road_timing
    );
    assert!(!core.transit_network.road_edit_is_staged());
    plan
}

pub(super) const KUOPIO_REFERENCE_SAVE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../benchmarks/fixtures/kuopio-terrain/kuopio-terrain-map.sqlite"
);
