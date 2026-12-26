// SPDX-License-Identifier: GPL-3.0-or-later

//! The pull-over of a log landing (`ECON-82`): where a truck called to a building with
//! `[building.pull_over]` stands instead of at the kerb (`PARK-36`), and its way there and back.
//!
//! The strip lies along the lot's front, on the building's own side of the road. A truck on the
//! near lane leaves it early, swings over onto the strip's centre line and stands there headed as
//! its lane; it leaves forwards, by a second swing, onto the same lane further on. The strip's
//! length less a truck and trailer's body is split evenly before and behind the body, so a trailer
//! is straight behind its truck where it stands. Any other truck there (from the far lane, or on a
//! road with no room for the swings) keeps the kerb stop.
//!
//! Nothing is stored: a truck uses the strip when its plan leaves or joins the lane exactly at the
//! swing's own lane point ([`PullOverStand::way`]), so a save needs nothing new. The plan is still
//! made to the building's door; the leaving point is set when it is made
//! (`AgentSystem::leave_by_pull_over`) and the arriving one on the lane
//! (`movement/network/detach.rs`, `aim_at_pull_over`).

use super::geometry::same_side_car_lane;
use super::path::{MANEUVER_POINTS, local_access_target_segment};
use crate::config::{COMBINATION_BODY_LENGTH_M, COMBINATION_LEAD_M};
use crate::simulation::buildings::allocator::{BuildingAllocator, building_local_xz_pos};
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::lanes::Lane;
use godot::prelude::Vector2;

/// The tightest radius of a swing between parallel lines, metres: a truck and trailer's own.
const SWING_RADIUS_M: f32 = 12.5;
/// The shortest swing along the road, metres.
const SWING_MIN_M: f32 = 12.0;
/// The straight legs a swing is driven in: under a metre each, within a centimetre of the curve.
const SWING_LEGS: usize = 20;
/// The least cosine between the strip and its lane: a road turned further from the lot's front
/// (18 degrees) keeps the kerb stop.
const ALONG_COS: f32 = 0.95;

const _: () = assert!(SWING_LEGS + 2 <= MANEUVER_POINTS);

/// Where a truck stands on a building's pull-over and where it leaves and joins its lane for it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PullOverStand {
    /// The near lane, the only one the strip is reached from.
    pub(crate) lane: usize,
    /// The truck's point where it stands, on the strip's centre line.
    pub(crate) stand: Vector2,
    /// The lane distance beside the stand.
    pub(crate) stand_d: f32,
    /// The lane distance at which a truck leaves its lane for the stand.
    pub(crate) enter_d: f32,
    /// The lane distance at which one that stood here joins its lane again.
    pub(crate) exit_d: f32,
    /// The heading along the strip, the lane's travel.
    pub(crate) along: Vector2,
    // The strip's end a truck comes from, on its centre line, and where the swing in ends.
    start: Vector2,
    swung_in: Vector2,
}

/// A truck's way between its lane and its stand: one swing and a straight, walked by the access
/// path's own code.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PullOverWay {
    points: [Vector2; MANEUVER_POINTS],
    count: usize,
    // The swing's control points, and the place in `points` of its first point.
    swing: [Vector2; 4],
    first: usize,
    along: Vector2,
}

/// The pull-over stand of building `building`; `None` for a building without one, or where the
/// near lane has no room for the swings: every truck there keeps the kerb stop. One flag test
/// where no registered asset has a pull-over, else one asset lookup and O(lane points); no
/// allocation.
pub(crate) fn pull_over_stand(
    building: usize,
    allocator: &BuildingAllocator,
    network: &TransitNetwork,
) -> Option<PullOverStand> {
    if !allocator.registry.has_pull_over() {
        return None;
    }
    let placed = allocator.buildings.get(building)?;
    let manifest = &allocator.registry.get(&placed.asset_id)?.manifest;
    let strip = manifest.building.as_ref()?.pull_over?;
    let (front, _) = manifest.front_edge()?;
    let frontage = manifest.building_frontage_forward();
    let [mut start, mut end] = strip
        .centre_line(front)
        .map(|[x, z]| building_local_xz_pos(placed, [x, 0.0, z], frontage));
    let lane_id = same_side_car_lane(allocator.entrances.get(building)?);
    let lane = network.lane_system.lanes.get(lane_id)?;
    let travel = tangent(lane, project(lane, (start + end) * 0.5));
    if travel.dot(end - start) < 0.0 {
        std::mem::swap(&mut start, &mut end);
    }
    let length = start.distance_to(end);
    let along = (end - start) / length;
    if travel.dot(along) < ALONG_COS {
        return None;
    }
    let before = ((length - COMBINATION_BODY_LENGTH_M) * 0.5).max(0.0);
    let swung_in = start + along * before;
    let stand = swung_in + along * (COMBINATION_BODY_LENGTH_M - COMBINATION_LEAD_M);
    let stand_d = project(lane, stand);
    let enter_d = project(lane, swung_in) - swing_m(lane, swung_in);
    let exit_d = stand_d + swing_m(lane, stand);
    (enter_d > 0.0 && exit_d < lane.length).then_some(PullOverStand {
        lane: lane_id,
        stand,
        stand_d,
        enter_d,
        exit_d,
        along,
        start,
        swung_in,
    })
}

impl PullOverStand {
    /// The way of a truck whose plan leaves (`egress` false) or joins lane `lane` at `lane_d`, in
    /// travel order: from the lane point to the stand, or from the strip's far end past the stand
    /// to the lane point. `None` when the plan's lane point is not the swing's own. O(lane
    /// points), on the stack.
    pub(crate) fn way(
        &self,
        lane: usize,
        lane_d: f32,
        egress: bool,
        network: &TransitNetwork,
    ) -> Option<PullOverWay> {
        if lane != self.lane || lane_d != if egress { self.exit_d } else { self.enter_d } {
            return None;
        }
        let lane = network.lane_system.lanes.get(lane)?;
        let point = BuildingAllocator::sample_pos_on_lane(lane, lane_d);
        let travel = tangent(lane, lane_d);
        let mut points = [Vector2::ZERO; MANEUVER_POINTS];
        let (from, from_travel, to, to_travel, first) = if egress {
            points[0] = self.start;
            (self.stand, self.along, point, travel, 1)
        } else {
            points[SWING_LEGS + 1] = self.stand;
            (point, travel, self.swung_in, self.along, 0)
        };
        // Handles of a third of the chord: the way along the road runs evenly, the way over eases
        // in and out.
        let handle = from.distance_to(to) / 3.0;
        let swing = [from, from + from_travel * handle, to - to_travel * handle, to];
        for (leg, slot) in points[first..=first + SWING_LEGS].iter_mut().enumerate() {
            *slot = on_swing(&swing, leg as f32 / SWING_LEGS as f32);
        }
        (points[first], points[first + SWING_LEGS]) = (from, to);
        Some(PullOverWay { points, count: SWING_LEGS + 2, swing, first, along: self.along })
    }

    /// Where the truck `behind` metres behind the one at the stand waits on the strip, or `None`
    /// when its trailer would reach past the strip's end: it waits at the kerb. O(1).
    pub(crate) fn line_place(&self, behind: f32) -> Option<Vector2> {
        let rear = COMBINATION_BODY_LENGTH_M - COMBINATION_LEAD_M;
        (self.start.distance_to(self.stand) >= behind + rear)
            .then(|| self.stand - self.along * behind)
    }
}

impl PullOverWay {
    /// The points, in travel order. O(1).
    pub(crate) fn as_slice(&self) -> &[Vector2] {
        &self.points[..self.count]
    }

    /// The heading (unit) and the curvature, 1/m, positive to the driver's left, of a truck at
    /// `at` on the way: the swing's own, not its legs'. O(points).
    pub(crate) fn pose(&self, at: Vector2) -> (Vector2, f32) {
        let path = self.as_slice();
        let u = match local_access_target_segment(at, path) {
            Some(k) if k > self.first && k <= self.first + SWING_LEGS => {
                let (a, leg) = (path[k - 1], path[k] - path[k - 1]);
                let t = ((at - a).dot(leg) / leg.length_squared().max(1e-8)).clamp(0.0, 1.0);
                ((k - 1 - self.first) as f32 + t) / SWING_LEGS as f32
            }
            // At the end of its way out, on its lane point.
            None if self.first > 0 => 1.0,
            _ => return (self.along, 0.0),
        };
        let [b0, b1, b2, b3] = self.swing;
        let v = 1.0 - u;
        let run = ((b1 - b0) * (v * v) + (b2 - b1) * (2.0 * v * u) + (b3 - b2) * (u * u)) * 3.0;
        let bend = ((b2 - b1 * 2.0 + b0) * v + (b3 - b2 * 2.0 + b1) * u) * 6.0;
        let speed = run.length().max(1e-6);
        (run / speed, -run.cross(bend) / (speed * speed * speed))
    }
}

fn on_swing(&[b0, b1, b2, b3]: &[Vector2; 4], u: f32) -> Vector2 {
    let v = 1.0 - u;
    b0 * (v * v * v) + b1 * (3.0 * v * v * u) + b2 * (3.0 * v * u * u) + b3 * (u * u * u)
}

fn project(lane: &Lane, point: Vector2) -> f32 {
    BuildingAllocator::project_point_to_polyline_s(&lane.geometry, point)
}

fn tangent(lane: &Lane, d: f32) -> Vector2 {
    BuildingAllocator::sample_tangent_on_polyline(&lane.geometry, lane.length, d)
}

// How far along the road a swing between `lane` and `point` beside it runs: over `gap` metres the
// swing `gap (3 u² - 2 u³)` bends hardest at its ends, by `6 gap / length²`. O(lane points).
fn swing_m(lane: &Lane, point: Vector2) -> f32 {
    let gap = BuildingAllocator::sample_pos_on_lane(lane, project(lane, point)).distance_to(point);
    (6.0 * gap * SWING_RADIUS_M).sqrt().max(SWING_MIN_M)
}
