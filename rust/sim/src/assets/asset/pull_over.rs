// SPDX-License-Identifier: GPL-3.0-or-later

//! A log landing's pull-over (`[building.pull_over]`, `ECON-82`): the strip along the lot's front
//! kept for a truck called to the building to stand on beside its pile, off the driving lane
//! (`PARK-36`; the trucks' ways there are `agents/tick/access/pull_over.rs`).
//!
//! It is ground, not a surface: what the strip is paved with is its own site surface's.

use super::pile_bed::PileBed;
use super::validation::ZONE_CELL_M;
use super::{AssetManifest, BuildingData, grave_row::rect_corners};
use crate::assets::ManifestError;
use crate::config::COMBINATION_BODY_LENGTH_M;
use serde::{Deserialize, Serialize};

/// Two edges a millimetre apart touch.
const LOT_EPS_M: f32 = 0.001;

/// The narrowest pull-over, metres: a truck's 2.6 m body and 0.3 m each side of it.
pub const PULL_OVER_WIDTH_M: f32 = 3.2;

/// The rectangle a truck pulls over onto, its long side along the lot's front.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PullOver {
    /// The rectangle's least corner, asset-local `[x, z]` metres.
    pub min: [f32; 2],
    /// The rectangle's greatest corner.
    pub max: [f32; 2],
}

impl PullOver {
    /// The four corners, asset-local `[x, z]`, in order round it.
    pub fn corners(&self) -> [[f32; 2]; 4] {
        rect_corners(self.min, self.max)
    }

    /// The ends of its centre line along a front that faces `front` (a cardinal axis). O(1).
    pub(crate) fn centre_line(&self, front: [f32; 2]) -> [[f32; 2]; 2] {
        let mid: [f32; 2] = std::array::from_fn(|i| (self.min[i] + self.max[i]) * 0.5);
        if front[0] == 0.0 {
            [[self.min[0], mid[1]], [self.max[0], mid[1]]]
        } else {
            [[mid[0], self.min[1]], [mid[0], self.max[1]]]
        }
    }

    /// Whether the leg from `a` to `b` runs through the strip, more than along its edge. O(1).
    pub(crate) fn crossed_by(&self, a: [f32; 2], b: [f32; 2]) -> bool {
        // The part of the leg inside both spans (Liang and Barsky's clip).
        let (mut from, mut to) = (0.0_f32, 1.0_f32);
        for i in 0..2 {
            let (run, lo, hi) = (b[i] - a[i], self.min[i] + LOT_EPS_M, self.max[i] - LOT_EPS_M);
            if run.abs() < 1e-6 {
                if a[i] <= lo || a[i] >= hi {
                    return false;
                }
                continue;
            }
            let (p, q) = ((lo - a[i]) / run, (hi - a[i]) / run);
            from = from.max(p.min(q));
            to = to.min(p.max(q));
        }
        from < to
    }

    // What is wrong with the strip on a lot of half sides `half` whose front faces `front`, beside
    // the pile bed `bed`. O(1).
    fn fault(&self, half: [f32; 2], front: [f32; 2], bed: &PileBed) -> Option<String> {
        let corners = self.corners();
        if !corners.iter().flatten().all(|v| v.is_finite()) || !(0..2).all(|k| self.min[k] < self.max[k]) {
            return Some("needs a finite min below its max".into());
        }
        if corners.iter().any(|c| (0..2).any(|k| c[k].abs() > half[k] + LOT_EPS_M)) {
            return Some(format!("must lie inside the lot (x ±{}, z ±{} m)", half[0], half[1]));
        }
        let along = usize::from(front[0] != 0.0);
        let side = |k: usize| self.max[k] - self.min[k];
        if side(along) < COMBINATION_BODY_LENGTH_M - LOT_EPS_M {
            return Some(format!(
                "is {} m long, too short for a truck and trailer's {COMBINATION_BODY_LENGTH_M} m",
                side(along)
            ));
        }
        if side(1 - along) < PULL_OVER_WIDTH_M - LOT_EPS_M {
            return Some(format!(
                "is {} m wide, a truck needs {PULL_OVER_WIDTH_M} m (2.6 m and 0.3 m a side)",
                side(1 - along)
            ));
        }
        let out = |c: &[f32; 2]| front[0] * c[0] + front[1] * c[1];
        let bed_front = bed.corners().iter().map(out).fold(f32::NEG_INFINITY, f32::max);
        (corners.iter().map(out).fold(f32::INFINITY, f32::min) < bed_front - LOT_EPS_M)
            .then(|| "must lie in front of the pile bed, clear of it".into())
    }
}

impl BuildingData {
    /// Checks the building's pull-over, of the manifest `manifest`: beside a pile bed, inside the
    /// lot and in front of the bed, long and wide enough for a truck and trailer. What lies on it
    /// (walls, bays, walked ways) the asset check reads. O(1).
    pub(crate) fn validate_pull_over(&self, manifest: &AssetManifest) -> Result<(), ManifestError> {
        let Some(strip) = &self.pull_over else {
            return Ok(());
        };
        let half = [self.lot_width_cells, self.lot_depth_cells]
            .map(|cells| f32::from(cells) * ZONE_CELL_M * 0.5);
        let wrong = match (&self.pile_bed, manifest.front_edge()) {
            (None, _) => Some("is only for a building with a pile bed".into()),
            (_, None) => Some("needs a frontage along x or z".into()),
            (Some(bed), Some((front, _))) => strip.fault(half, front, bed),
        };
        wrong.map_or(Ok(()), |wrong| {
            Err(ManifestError::Validation(format!(
                "asset_id '{}': [building.pull_over] {wrong}",
                manifest.asset_id
            )))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::pile_bed::fixtures::pile;
    use super::*;

    /// The strip's own faults, on a lot 70 by 20 m fronting +Z, and turned to front -X.
    #[test]
    fn a_pull_over_is_in_front_of_the_bed_and_takes_a_truck_and_trailer() {
        let bed = pile([-23.5, 0.8], [35.0, 6.3]);
        let fault = |min, max| PullOver { min, max }.fault([35.0, 10.0], [0.0, 1.0], &bed);
        assert_eq!(fault([-23.5, 6.5], [35.0, 10.0]), None);
        assert_eq!(fault([-23.5, 6.8], [1.5, 10.0]), None);
        for (min, max, says) in [
            ([-23.5, 6.5], [1.0, 10.0], "too short"),
            ([-23.5, 6.9], [35.0, 10.0], "3.2 m"),
            ([-23.5, 6.0], [35.0, 10.0], "in front of the pile bed"),
            ([-23.5, -9.0], [35.0, -5.0], "in front of the pile bed"),
            ([-23.5, 6.5], [35.0, 10.5], "inside the lot"),
            ([-23.5, 10.0], [35.0, 6.5], "finite min"),
        ] {
            let said = fault(min, max).unwrap();
            assert!(said.contains(says), "{said}");
        }
        let turned = pile([-6.3, -35.0], [-0.8, 23.5]);
        let strip = PullOver { min: [-10.0, -35.0], max: [-6.5, 23.5] };
        assert_eq!(strip.fault([10.0, 35.0], [-1.0, 0.0], &turned), None);
        assert_eq!(strip.centre_line([-1.0, 0.0]), [[-8.25, -35.0], [-8.25, 23.5]]);
    }

    /// A way through the strip is found, one beside it or along its edge is not.
    #[test]
    fn a_way_across_the_strip_is_found() {
        let strip = PullOver { min: [-23.5, 6.5], max: [35.0, 10.0] };
        for (a, b, crosses) in [
            ([0.0, 0.0], [0.0, 10.0], true),
            ([-25.0, 0.0], [-25.0, 10.0], false),
            ([-23.5, 0.0], [-23.5, 10.0], false),
            ([-25.0, 0.0], [-20.0, 10.0], true),
            ([-25.0, 9.0], [-24.0, 10.0], false),
        ] {
            assert_eq!(strip.crossed_by(a, b), crosses, "{a:?} {b:?}");
        }
    }
}
