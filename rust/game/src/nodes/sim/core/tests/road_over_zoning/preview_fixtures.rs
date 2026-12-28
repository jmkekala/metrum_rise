// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `preview` that other test modules use too.

use crate::nodes::sim::core::{RoadPreviewContext, SimCore, road_tool_snapshot_from_core};

// The road tool's context as the simulation publishes it: the view, and the land it takes
// (the site query index prepared, as frames leave it before the land refreshes its sites).
pub(in crate::nodes::sim::core::tests) fn tool_context(core: &mut SimCore) -> RoadPreviewContext {
    core.precompute_road_mesh_data();
    core.refresh_road_terrain_inputs();
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let view = road_tool_snapshot_from_core(core).expect("current roadbed");
    let mut context = RoadPreviewContext::capture(view);
    context.land = core.current_road_tool_land();
    context
}
