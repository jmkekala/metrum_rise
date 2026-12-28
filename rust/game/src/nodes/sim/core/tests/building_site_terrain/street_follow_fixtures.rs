// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `street_follow` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::editing::TerrainBrushMode;
use godot::prelude::{Vector2, Vector3};

// Holds a stroke at `at` for `seconds` in 60 Hz frames and releases it.
pub(super) fn hold(
    core: &mut SimCore,
    mode: TerrainBrushMode,
    at: Vector2,
    radius: f32,
    strength: f32,
    seconds: f64,
) -> bool {
    core.begin_game_terrain_stroke(mode, at, radius, strength, Vector3::ZERO, Vector3::ZERO);
    for _ in 0..(seconds * 60.0).round() as usize {
        core.game_terrain_stroke_step(at, 1.0 / 60.0);
    }
    core.finish_game_terrain_stroke()
}
