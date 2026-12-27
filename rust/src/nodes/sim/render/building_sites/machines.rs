// SPDX-License-Identifier: GPL-3.0-or-later

//! How the digger and the crane of a site move. Joints and pins are those of the models
//! (`tools/construction_models.py`): metres, +Z ahead, each part's origin on its axle.

use glam::{Mat4, Vec2, Vec3};
use std::f32::consts::TAU;

/// The digger's parts in the order [`digger`] gives their poses.
pub(super) const DIGGER_PARTS: usize = 13;
/// The parts its far model has too: they come first.
pub(super) const DIGGER_LOW_PARTS: usize = 5;
pub(super) const DIG_S: f64 = 14.0;
/// The crane's round there and back.
const SWING_S: f64 = 46.0;
pub(super) const SECTION_M: f32 = 3.0;
const BASE_M: f32 = 1.2;

// Share of the round, then degrees: the house to its left, and boom, stick and bucket down from straight
// ahead of what carries each.
const DIG: [[f32; 5]; 8] = [
    [0.0, 0.0, -34.0, 62.0, 25.0],
    [0.16, 0.0, -14.0, 62.0, 10.0],
    [0.34, 0.0, -10.0, 104.0, 42.0],
    [0.46, 0.0, -40.0, 112.0, 74.0],
    [0.62, 62.0, -42.0, 92.0, 76.0],
    [0.72, 62.0, -42.0, 72.0, -5.0],
    [0.80, 62.0, -42.0, 72.0, -5.0],
    [1.0, 0.0, -34.0, 62.0, 25.0],
];
const IDLE: [f32; 4] = [0.0, -30.0, 100.0, 60.0];

fn dig(share: f32) -> [f32; 4] {
    let i = (1..DIG.len() - 1).find(|&i| share <= DIG[i][0]).unwrap_or(DIG.len() - 1);
    let (a, b) = (DIG[i - 1], DIG[i]);
    let q = ((share - a[0]) / (b[0] - a[0])).clamp(0.0, 1.0);
    let q = q * q * (3.0 - 2.0 * q);
    std::array::from_fn(|k| a[k + 1] + (b[k + 1] - a[k + 1]) * q)
}

/// The digger's parts at `time_s`, or at rest without one: `digger`, `house`, `boom`, `stick`, `bucket`,
/// then the rams' barrels and rods, each turned towards the other's pin.
pub(super) fn digger(time_s: Option<f64>) -> [Mat4; DIGGER_PARTS] {
    let [turn, boom, stick, bucket] = time_s.map_or(IDLE, |t| dig((t / DIG_S).fract() as f32));
    let joint = |at: Vec3, degrees: f32| Mat4::from_translation(at) * Mat4::from_rotation_x(degrees.to_radians());
    let base = Mat4::IDENTITY;
    let house = Mat4::from_translation(Vec3::new(0.0, 0.92, 0.0)) * Mat4::from_rotation_y(turn.to_radians());
    let boom = house * joint(Vec3::new(-0.12, 0.66, 0.35), boom);
    let stick = boom * joint(Vec3::new(0.0, 0.0, 4.6), stick);
    let bucket = stick * joint(Vec3::new(0.0, 0.0, 2.36), bucket);
    let ram = |a: Mat4, pin: Vec3, b: Mat4, other: Vec3| {
        let turned = |frame: Mat4, at: Vec3, to: Vec3| {
            let d = frame.inverse().transform_point3(to) - at;
            frame * Mat4::from_translation(at) * Mat4::from_rotation_x((-d.y).atan2(d.z))
        };
        [turned(a, pin, b.transform_point3(other)), turned(b, other, a.transform_point3(pin))]
    };
    let [left, left_rod] = ram(house, Vec3::new(0.17, 0.30, 1.12), boom, Vec3::new(0.29, 0.72, 1.90));
    let [right, right_rod] = ram(house, Vec3::new(-0.41, 0.30, 1.12), boom, Vec3::new(-0.29, 0.72, 1.90));
    let [arm, arm_rod] = ram(boom, Vec3::new(0.0, 1.17, 2.0), stick, Vec3::new(0.0, 0.26, -0.5));
    let [scoop, scoop_rod] = ram(stick, Vec3::new(0.0, 0.48, 0.54), bucket, Vec3::new(0.0, 0.48, -0.03));
    [base, house, boom, stick, bucket, left, left_rod, right, right_rod, arm, arm_rod, scoop, scoop_rod]
}

/// The crane's parts on its spot.
pub(super) struct Crane {
    pub sections: usize,
    pub top: Mat4,
    pub trolley: Mat4,
    pub rope: Mat4,
    pub hook: Mat4,
    /// What it carries, on the way to the house.
    pub load: Option<Mat4>,
}

/// The crane beside a building `top` high whose middle is `aim` away, the walls up to `cut`.
/// It swings the other way round when `mirrored`.
pub(super) fn crane(time_s: f64, top: f32, cut: f32, aim: Vec2, mirrored: bool) -> Crane {
    let sections = ((top + 4.5) / SECTION_M).ceil() as usize;
    let q = (time_s / SWING_S).fract() as f32;
    let swing = (1.0 - (q * TAU).cos()) * 0.5;
    // The jib is ahead of the top, so it turns from +Z.
    let turn = swing * 1.5 - 1.0;
    let yaw = aim.x.atan2(aim.y) + if mirrored { -turn } else { turn };
    let foot = BASE_M + sections as f32 * SECTION_M;
    let lowered = (1.0 - q.min(1.0 - q) * 9.0).max(1.0 - (q - 0.5).abs() * 9.0).max(0.0);
    let height = foot + 0.9;
    let over_house = (0.2..0.8).contains(&q);
    let deepest = height - if over_house { cut + 3.4 } else { 3.4 };
    let hangs = if (0.25..=0.75).contains(&q) { height - cut - 3.4 } else { height - 3.6 };
    let rope = (6.0 + (hangs - 6.0) * lowered).min(deepest).max(2.5);
    let top = Mat4::from_translation(Vec3::new(0.0, foot, 0.0)) * Mat4::from_rotation_y(yaw);
    let trolley = top * Mat4::from_translation(Vec3::new(0.0, 0.92, 10.0 + swing * 9.0));
    let hook = trolley * Mat4::from_translation(Vec3::new(0.0, -0.12 - rope, 0.0));
    Crane {
        sections,
        top,
        trolley,
        rope: trolley
            * Mat4::from_translation(Vec3::new(0.0, -0.12, 0.0))
            * Mat4::from_scale(Vec3::new(1.0, rope, 1.0)),
        hook,
        load: (q < 0.5).then(|| hook * Mat4::from_translation(Vec3::new(0.0, -3.5, 0.0))),
    }
}

/// Whether the crane is where it stays over night: on its way back with nothing on the hook.
pub(super) fn crane_rests(time_s: f64) -> bool {
    (0.66..0.70).contains(&(time_s / SWING_S).fract())
}

/// Section `index` of the crane's mast.
pub(super) fn section(index: usize) -> Mat4 {
    Mat4::from_translation(Vec3::new(0.0, BASE_M + index as f32 * SECTION_M, 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_digger_reaches_the_ground_and_its_rams_meet() {
        let mut lowest = f32::MAX;
        for i in 0..140 {
            let parts = digger(Some(f64::from(i) * 0.1));
            let teeth = parts[4].transform_point3(Vec3::new(0.0, -0.5, 1.1));
            lowest = lowest.min(teeth.y);
            assert!(teeth.y > -1.6, "{i}: digs {}", teeth.y);
            for ram in 0..4 {
                let (barrel, rod) = (parts[5 + ram * 2], parts[6 + ram * 2]);
                let between = rod.w_axis - barrel.w_axis;
                assert!(barrel.z_axis.dot(between.normalize()) > 0.999, "{i}: ram {ram} points at its rod");
                assert!(rod.z_axis.dot(barrel.z_axis) < -0.999, "{i}: and the rod back");
            }
        }
        assert!(lowest < 0.2, "the bucket gets down: {lowest}");
    }

    #[test]
    fn the_load_stays_over_the_walls_and_the_ground() {
        for cut in [0.0, 12.0, 24.0] {
            for i in 0..460 {
                let crane = crane(f64::from(i) * 0.1, 24.0, cut, Vec2::new(8.0, -12.0), i % 2 == 0);
                let q = i as f32 / 460.0;
                let lowest = crane.hook.w_axis.y - 3.5;
                assert!(lowest > -0.3, "{i}: over the ground {lowest}");
                if (0.2..0.8).contains(&q) {
                    assert!(lowest > cut - 0.3, "{i}: over the walls {lowest} {cut}");
                }
            }
        }
    }
}
