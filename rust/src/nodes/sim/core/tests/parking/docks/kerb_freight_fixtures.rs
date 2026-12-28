// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `kerb_freight` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use godot::prelude::Vector2;

// The kerb stop of building `building`.
pub(super) fn kerb_stop(core: &SimCore, building: usize) -> Vector2 {
    crate::simulation::economy::agents::tick::kerb_stop_entrance(
        &core.allocator.entrances[building],
        &core.region_graph,
        crate::simulation::economy::agents::tick::FREIGHT_KERB_INSET_M,
    )
    .unwrap()
    .door_pos
}
