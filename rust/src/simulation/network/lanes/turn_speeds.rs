// SPDX-License-Identifier: GPL-3.0-or-later

//! The turn speed of each vehicle lane, kept by lane id: the speed, claim and movement
//! passes and the junctions' right of way read it for every car at a junction on every tick, and it
//! follows from the lane's points alone.

use super::{Lane, LaneSystem, LaneType};
use crate::config::{
    CAR_JUNCTION_LATERAL_ACCEL_MS2, CAR_JUNCTION_MIN_SPEED_MS, CAR_JUNCTION_SPEED_MS,
};
use godot::prelude::Vector3;
use rayon::prelude::*;

/// Turn speeds as last built, with the lane revision and lane count they were built for.
#[derive(Default)]
pub(super) struct TurnSpeeds {
    built_for: Option<(u64, usize)>,
    speeds: Vec<f32>,
}

impl TurnSpeeds {
    /// Lifting a lane onto the road surface changes its length, not the lane revision.
    pub(super) fn forget(&mut self) {
        self.built_for = None;
    }
}

impl LaneSystem {
    /// Rebuilds the turn speeds when the lanes changed since the last build: O(lanes) on the
    /// shared pool, else O(1).
    pub(crate) fn refresh_turn_speeds(&mut self) {
        let key = (self.revision, self.lanes.len());
        if self.turn_speeds.built_for == Some(key) {
            return;
        }
        let mut speeds = std::mem::take(&mut self.turn_speeds.speeds);
        crate::thread_pools::install(|| {
            self.lanes
                .par_iter()
                .with_min_len(2_048)
                .map(|lane| {
                    if lane.lane_type == LaneType::Vehicle {
                        connector_turn_speed(lane, self)
                    } else {
                        CAR_JUNCTION_SPEED_MS
                    }
                })
                .collect_into_vec(&mut speeds);
        });
        self.turn_speeds = TurnSpeeds { built_for: Some(key), speeds };
    }

    /// [`connector_turn_speed`] of vehicle lane `id`, the junction speed for an id out of range.
    /// O(1).
    #[inline(always)]
    pub(crate) fn turn_speed(&self, id: usize) -> f32 {
        if self.turn_speeds.built_for == Some((self.revision, self.lanes.len()))
            && let Some(&speed) = self.turn_speeds.speeds.get(id)
        {
            #[cfg(any(test, feature = "test-support"))]
            debug_assert!(
                self.lanes[id].lane_type != LaneType::Vehicle
                    || speed == connector_turn_speed(&self.lanes[id], self),
                "stale turn speed of lane {id}"
            );
            return speed;
        }
        self.lanes
            .get(id)
            .map_or(CAR_JUNCTION_SPEED_MS, |lane| connector_turn_speed(lane, self))
    }
}

fn flat_unit(v: Vector3) -> Option<Vector3> {
    let flat = Vector3::new(v.x, 0.0, v.z);
    if flat.length_squared() > 1.0e-8 {
        Some(flat.normalized())
    } else {
        None
    }
}

fn lane_end_tangent(lane: &Lane, at_start: bool) -> Option<Vector3> {
    if lane.geometry.len() < 2 {
        return None;
    }
    if at_start {
        for segment in lane.geometry.windows(2) {
            if let Some(tangent) = flat_unit(segment[1] - segment[0]) {
                return Some(tangent);
            }
        }
    } else {
        for idx in (1..lane.geometry.len()).rev() {
            if let Some(tangent) = flat_unit(lane.geometry[idx] - lane.geometry[idx - 1]) {
                return Some(tangent);
            }
        }
    }
    None
}

// Ends this near to opposite are a turn back. A loop's sampled ends lie within 0.15 rad of its lanes.
const TURN_BACK_MAX_DOT: f32 = -0.9;

/// Returns the curvature-limited speed cap for a junction connector lane of `lanes`: a curve as
/// long as the lane that turns as far, and round a turning circle (`ROAD-149`) no wider than the
/// circle's path, as a loop's length counts its way in and out. `O(1)` for a lane's geometry.
pub fn connector_turn_speed(connector_lane: &Lane, lanes: &LaneSystem) -> f32 {
    let Some(start_tangent) = lane_end_tangent(connector_lane, true) else {
        return CAR_JUNCTION_SPEED_MS;
    };
    let Some(end_tangent) = lane_end_tangent(connector_lane, false) else {
        return CAR_JUNCTION_SPEED_MS;
    };

    let dot = start_tangent.dot(end_tangent).clamp(-1.0, 1.0);
    let turn_angle_rad = dot.acos();
    if turn_angle_rad < 0.15 {
        return CAR_JUNCTION_SPEED_MS;
    }

    let mut radius_m = connector_lane.length.max(0.1) / turn_angle_rad;
    if dot < TURN_BACK_MAX_DOT
        && let Some(path_m) = lanes.circle_path_m(connector_lane.node_id)
    {
        radius_m = radius_m.min(path_m);
    }
    (CAR_JUNCTION_LATERAL_ACCEL_MS2 * radius_m)
        .sqrt()
        .clamp(CAR_JUNCTION_MIN_SPEED_MS, CAR_JUNCTION_SPEED_MS)
}
