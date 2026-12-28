// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `grid_alignment` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::tests::road_edit_order_fixtures::{Stroke, committed_on};
use crate::simulation::core::config::WorldConfig;
use godot::prelude::Vector2;

// The default world (20,480 m, 8 m, flat) with a junction on the patch corner at the origin, a
// road along x across four patches and a diagonal through a patch corner.
pub(super) fn default_world_with_roads() -> SimCore {
    let strokes: [Stroke; 4] = [
        ([Vector2::new(-1100.0, 0.0), Vector2::new(1100.0, 0.0)], 1),
        ([Vector2::new(0.0, 0.0), Vector2::new(0.0, 300.0)], 1),
        (
            [Vector2::new(400.0, -400.0), Vector2::new(640.0, -640.0)],
            2,
        ),
        (
            [Vector2::new(-512.0, -200.0), Vector2::new(-512.0, 200.0)],
            1,
        ),
    ];
    let config = WorldConfig::default();
    assert_eq!((config.width_m, config.terrain_cell_m), (20_480.0, 8.0));
    committed_on(config.width_m, &strokes, &[0, 1, 2, 3], false)
}
