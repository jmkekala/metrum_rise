// SPDX-License-Identifier: GPL-3.0-or-later

//! The nearest water around the listener, for the sound of the shore.

use godot::prelude::{Vector2, Vector4};

const WAYS: usize = 24;
// The rings a way is asked at, as shares of the reach, closest first.
const RINGS: [f32; 9] = [0.03, 0.07, 0.12, 0.19, 0.28, 0.39, 0.53, 0.74, 1.0];
const HALVINGS: usize = 4;

/// Where the water around `at` lies: x and y point towards it, shorter the more it lies all
/// around; z is the metres to the closest of it, negative with none within `reach`; w is the
/// share of the ways that meet it. At most 24 * 13 + 1 reads of `wet`, whatever the world holds.
pub(super) fn sample(at: Vector2, reach: f32, wet: impl Fn(Vector2) -> bool) -> Vector4 {
    let in_water = wet(at);
    let mut towards = Vector2::ZERO;
    let mut heard = 0.0;
    let mut nearest = if in_water { 0.0 } else { f32::INFINITY };
    let mut ways = 0;
    for i in 0..WAYS {
        let way = Vector2::from_angle(i as f32 * std::f32::consts::TAU / WAYS as f32);
        let Some(ring) = RINGS.iter().position(|share| wet(at + way * (share * reach))) else {
            continue;
        };
        ways += 1;
        let mut far = RINGS[ring] * reach;
        let mut near = if ring == 0 { 0.0 } else { RINGS[ring - 1] * reach };
        if !in_water {
            for _ in 0..HALVINGS {
                let middle = (near + far) * 0.5;
                if wet(at + way * middle) {
                    far = middle;
                } else {
                    near = middle;
                }
            }
            nearest = nearest.min(far);
        }
        let level = (1.0 - far / reach).max(0.02);
        towards += way * level * level;
        heard += level * level;
    }
    if !nearest.is_finite() {
        return Vector4::new(0.0, 0.0, -1.0, 0.0);
    }
    let towards = if heard > 0.0 && !in_water { towards / heard } else { Vector2::ZERO };
    Vector4::new(towards.x, towards.y, nearest, ways as f32 / WAYS as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shore_is_heard_from_its_side_at_its_distance() {
        let lake = |p: Vector2| p.x > 12.0;
        let near = sample(Vector2::ZERO, 50.0, lake);
        assert!((near.z - 12.0).abs() < 1.0, "{near:?}");
        assert!(near.x > 0.7 && near.y.abs() < 0.01, "{near:?}");
        let closer = sample(Vector2::new(9.0, 0.0), 50.0, lake);
        assert!((closer.z - 3.0).abs() < 0.5 && closer.w >= near.w, "{closer:?}");
        assert_eq!(sample(Vector2::new(-60.0, 0.0), 50.0, lake).z, -1.0);
    }

    #[test]
    fn water_all_around_has_no_side() {
        let out = sample(Vector2::ZERO, 50.0, |_| true);
        assert_eq!((out.x, out.y, out.z, out.w), (0.0, 0.0, 0.0, 1.0));
        let island = sample(Vector2::ZERO, 50.0, |p| p.length() > 10.0);
        assert!(island.x.abs() < 0.01 && island.y.abs() < 0.01 && island.w == 1.0);
    }

    #[test]
    fn a_narrow_river_meets_fewer_ways_than_a_lake() {
        let river = sample(Vector2::ZERO, 50.0, |p| (p.x - 20.0).abs() < 3.0 && p.y.abs() < 15.0);
        let lake = sample(Vector2::ZERO, 50.0, |p| p.x > 17.0);
        assert!(river.w > 0.0 && river.w < lake.w, "{river:?} {lake:?}");
    }
}
