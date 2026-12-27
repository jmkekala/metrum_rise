// SPDX-License-Identifier: GPL-3.0-or-later

//! Junction and connector speed helpers.

use crate::config::CAR_JUNCTION_SPEED_MS;
pub(crate) use crate::simulation::network::lanes::connector_turn_speed;
use crate::simulation::network::lanes::LaneSystem;

/// Caps a car speed by the global junction design speed.
#[inline(always)]
pub(in crate::simulation::economy::agents::tick) fn junction_car_speed(speed: f32) -> f32 {
    speed.min(CAR_JUNCTION_SPEED_MS)
}

/// Caps a car entering connector `connector` of `lanes` by the connector-specific turn speed.
#[inline(always)]
pub(in crate::simulation::economy::agents::tick) fn junction_entry_speed(
    speed: f32,
    connector: usize,
    lanes: &LaneSystem,
) -> f32 {
    speed.min(lanes.turn_speed(connector))
}
