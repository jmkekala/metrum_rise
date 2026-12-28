// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `curved_yards` that other test modules use too.

pub(crate) const RADIUS_M: f32 = 60.0;

// Road half-width plus sidewalk for one lane each way.
pub(crate) const OUTER_M: f32 = 3.5 + crate::config::SIDEWALK_WIDTH;
