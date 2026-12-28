// SPDX-License-Identifier: GPL-3.0-or-later

//! The steps before a door as the manifest keeps them (`RENDER-149`): `steps = [[distance_m,
//! height_m], ...]` on an entrance anchor, the height of the walked surface at growing distances
//! from the door, straight between the points, the ground from the last one on. Measured from the
//! model by [`crate::assets::authoring::door_steps`]; only where a person is drawn reads it.

use super::{Anchor, AnchorType};
use crate::assets::ManifestError;

/// No step lies further from its door, metres.
pub(crate) const STEPS_REACH_M: f32 = 6.0;
/// No step lies higher, metres.
pub(crate) const MAX_STEPS_HEIGHT_M: f32 = 1.0;
// The most points a door's steps are kept as.
const MAX_STEPS_POINTS: usize = 16;

/// The height of the walked surface `d` metres from the door of `steps`, metres above the ground;
/// 0 past them and for a door without. O(points).
pub(crate) fn height_at(steps: &[[f32; 2]], d: f32) -> f32 {
    for w in steps.windows(2) {
        if d < w[1][0] {
            let t = ((d - w[0][0]) / (w[1][0] - w[0][0])).max(0.0);
            return w[0][1] + (w[1][1] - w[0][1]) * t;
        }
    }
    0.0
}

/// Refuses steps on an anchor that is no entrance, and points that are no profile: from the door
/// out, inside the reach and the height a step may have, the last on the ground. O(points).
pub(super) fn validate(asset_id: &str, anchor: &Anchor) -> Result<(), ManifestError> {
    let steps = &anchor.steps;
    let (Some(first), Some(last)) = (steps.first(), steps.last()) else {
        return Ok(());
    };
    let wrong = if anchor.anchor_type != AnchorType::Entrance {
        "has steps, which only an entrance may carry"
    } else if steps.len() < 2 || steps.len() > MAX_STEPS_POINTS {
        "needs 2 to 16 points in its steps"
    } else if first[0] != 0.0 || last[1] != 0.0 {
        "needs steps from the door (distance 0) to the ground (height 0)"
    } else if !steps.windows(2).all(|w| w[0][0] < w[1][0]) || last[0] > STEPS_REACH_M + 1.0 {
        "needs steps at growing distances, at most 7 m out"
    } else if !steps.iter().all(|s| (0.0..=MAX_STEPS_HEIGHT_M).contains(&s[1])) {
        "needs steps 0 to 1 m high"
    } else {
        return Ok(());
    };
    Err(ManifestError::Validation(format!("asset_id '{asset_id}': anchor '{}' {wrong}", anchor.name)))
}

#[cfg(test)]
mod tests {
    use super::height_at;

    #[test]
    fn heights_are_straight_between_the_points_and_the_ground_past_them() {
        let steps = [[0.0, 0.6], [1.0, 0.6], [2.0, 0.0]];
        for (d, h) in [(0.0, 0.6), (0.9, 0.6), (1.5, 0.3), (2.0, 0.0), (5.0, 0.0)] {
            assert!((height_at(&steps, d) - h).abs() < 1e-6, "{d}");
        }
        assert_eq!(height_at(&[], 0.0), 0.0);
    }
}
