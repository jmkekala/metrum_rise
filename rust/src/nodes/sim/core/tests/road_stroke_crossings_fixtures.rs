// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `road_stroke_crossings` that other test modules use too.

use godot::prelude::Vector2;

// East, up, back west, then south across the first leg.
pub(super) const SELF_CROSSING: [Vector2; 5] = [
    Vector2::new(-90.0, 0.0),
    Vector2::new(50.0, 0.0),
    Vector2::new(50.0, -40.0),
    Vector2::new(0.0, -40.0),
    Vector2::new(0.0, 60.0),
];
