// SPDX-License-Identifier: GPL-3.0-or-later

//! The neighbour rule between level pads (`TERRAIN-83`, `docs/terrain.md` "Sites, pads and
//! paving"): two pads of different buildings may differ in height by at most half the distance
//! between their outlines plus the wall limit. The 1:2 bank between them grades half the
//! distance; the rest stands as a wall at the lower pad's edge, at most [`PAD_WALL_LIMIT_M`]
//! tall. Touching pads (distance 0) may therefore terrace by the wall limit.

use super::geometry::point_in_polygon_slice;
use super::grading::segment_distance;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::terrain::graded::{CAP_M, TIE_IN_SLOPE};
use godot::prelude::Vector2;

/// The tallest wall a pad may raise at its lower neighbour's edge, metres (the user's E2 (a),
/// 2026-11-30).
pub(crate) const PAD_WALL_LIMIT_M: f64 = 2.0;
/// How far a building's pad reads its neighbours: the graded terrain's cap, beyond which a pad
/// cannot shape the ground at all.
pub(crate) const NEIGHBOUR_REACH_M: f32 = CAP_M as f32;
/// The zoning check's reach: a lot's whole interior stands for every design that may build on
/// it, so it reads only the pads that touch it (within the 5 cm contact tolerance), the rule's
/// zero-distance case, as `TERRAIN-82` keeps the zoning check off the road rule.
// Tests' entry since `PARCEL-12` round Z1a: goes with its tests.
#[cfg(test)]
pub(crate) const NEIGHBOUR_TOUCH_M: f32 = 0.05;
// A site's outline is read when its cone at the distance of its indexed box (never farther than
// its pad) comes within this of narrowing the band: the band a site is skipped from cannot be
// narrowed by it by more than rounding, so the result does not depend on the visiting order.
const NARROW_MARGIN_M: f64 = 1.0e-3;

impl BuildingAllocator {
    /// `[low, high]` narrowed to the heights a level pad over `footprint` may take beside
    /// every standing pad within `reach` of it (`skip` names the ones that are none: the
    /// building being replaced, those a placement demolishes or re-seats with it): within
    /// `0.5 d + W` of each, `d` the distance between the two outlines, `W` the wall limit.
    /// `(INF, -INF)` when no height is left. The sites come from the 64 m site cells over the
    /// pad's box grown by `reach`; a site whose height range (support and ramp heights, as
    /// indexed) cannot narrow the band at its box distance is skipped without reading it, so
    /// on level ground no outline is read. `O(cells met + entries in them + sites read x pad
    /// corners x site corners)`, no allocation. The result is a function of the sites alone:
    /// `max` and `min` are exact, and a skipped site lies outside the band by the margin.
    pub(crate) fn neighbour_support_band(
        &self,
        footprint: &[Vector2],
        (low, high): (f32, f32),
        reach: f32,
        skip: impl Fn(usize) -> bool,
    ) -> (f32, f32) {
        const EMPTY: (f32, f32) = (f32::INFINITY, f32::NEG_INFINITY);
        if low > high || footprint.len() < 3 {
            return EMPTY;
        }
        let pad_box = footprint.iter().fold(
            [
                f32::INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::NEG_INFINITY,
            ],
            |b, p| [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)],
        );
        let rect = [
            pad_box[0] - reach,
            pad_box[1] - reach,
            pad_box[2] + reach,
            pad_box[3] + reach,
        ];
        let box_distance = |b: [f32; 4]| {
            let dx = f64::from((b[0] - pad_box[2]).max(pad_box[0] - b[2]).max(0.0));
            let dz = f64::from((b[1] - pad_box[3]).max(pad_box[1] - b[3]).max(0.0));
            (dx * dx + dz * dz).sqrt()
        };
        let cone = |d: f64| TIE_IN_SLOPE * d + PAD_WALL_LIMIT_M;
        // Both closures read the band as it narrows.
        let band = std::cell::Cell::new((f64::from(low), f64::from(high)));
        let could_narrow = |b: [f32; 4], [lowest, highest]: [f32; 2]| {
            let (low, high) = band.get();
            let c = cone(box_distance(b));
            low <= high
                && (f64::from(highest) - c > low - NARROW_MARGIN_M
                    || f64::from(lowest) + c < high + NARROW_MARGIN_M)
        };
        self.site_cells.visit_where(rect, could_narrow, |idx| {
            if skip(idx) {
                return;
            }
            let Some(site) = self.building_sites.get(idx) else {
                return;
            };
            let d = outline_distance(footprint, &site.footprint_world);
            if d > f64::from(reach) {
                return;
            }
            let (h, c) = (f64::from(site.support_height_m), cone(d));
            let (low, high) = band.get();
            band.set((low.max(h - c), high.min(h + c)));
        });
        let (low, high) = band.get();
        if low > high {
            EMPTY
        } else {
            (low as f32, high as f32)
        }
    }
}

/// The distance between two pad outlines in the plane: zero where they meet, else the least
/// distance between their sides. `O(corners x corners)`.
pub(crate) fn outline_distance(a: &[Vector2], b: &[Vector2]) -> f64 {
    if a.len() < 3 || b.len() < 3 {
        return f64::INFINITY;
    }
    // One wholly inside the other: no side crosses.
    if point_in_polygon_slice(a[0], b) || point_in_polygon_slice(b[0], a) {
        return 0.0;
    }
    let p = |v: Vector2| [f64::from(v.x), f64::from(v.y)];
    let mut d = f64::INFINITY;
    for i in 0..a.len() {
        let (a0, a1) = (p(a[i]), p(a[(i + 1) % a.len()]));
        for j in 0..b.len() {
            d = d.min(segment_distance(a0, a1, p(b[j]), p(b[(j + 1) % b.len()])));
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x0: f32, z0: f32, x1: f32, z1: f32) -> Vec<Vector2> {
        vec![
            Vector2::new(x0, z0),
            Vector2::new(x0, z1),
            Vector2::new(x1, z1),
            Vector2::new(x1, z0),
        ]
    }

    fn site(footprint: Vec<Vector2>, height: f32) -> super::super::BuildingSiteClient {
        let lot = [footprint[0], footprint[1], footprint[2], footprint[3]];
        super::super::BuildingSiteClient {
            walls: None,
            front_dir: Default::default(),
            ramps: Default::default(),
            yard: Default::default(),
            outline: None,
            placed: false,
            planting_world: Vec::new(),
            footprint_world: footprint,
            lot_footprint_world: lot,
            support_height_m: height,
            surfaces: Vec::new(),
        }
    }

    #[test]
    fn outlines_measure_side_to_side_and_meet_at_zero() {
        let a = square(0.0, 0.0, 10.0, 10.0);
        assert_eq!(outline_distance(&a, &square(14.0, 0.0, 20.0, 10.0)), 4.0);
        assert_eq!(outline_distance(&a, &square(10.0, 0.0, 20.0, 10.0)), 0.0);
        // Corner to corner: 3, 4, 5.
        let d = outline_distance(&a, &square(13.0, 14.0, 20.0, 20.0));
        assert!((d - 5.0).abs() < 1e-9, "{d}");
        assert_eq!(outline_distance(&a, &square(2.0, 2.0, 4.0, 4.0)), 0.0);
    }

    // The band is each neighbour's `H +- (0.5 d + 2)`, the nearest cone deciding; a site past the
    // reach or skipped reads nothing, and a band left empty is `(INF, -INF)`.
    #[test]
    fn the_band_is_the_neighbours_cones() {
        let mut allocator = BuildingAllocator::new();
        allocator.push_site_client(site(square(14.0, 0.0, 20.0, 10.0), 10.0)); // d = 4
        allocator.push_site_client(site(square(-30.0, 0.0, -20.0, 10.0), 0.0)); // d = 20
        let pad = square(0.0, 0.0, 10.0, 10.0);
        let all = (f32::NEG_INFINITY, f32::INFINITY);
        let band = allocator.neighbour_support_band(&pad, all, NEIGHBOUR_REACH_M, |_| false);
        // [10 - 4, 0 + 12] = [6, 12].
        assert_eq!(band, (6.0, 12.0));
        let band = allocator.neighbour_support_band(&pad, all, NEIGHBOUR_REACH_M, |i| i == 0);
        assert_eq!(band, (-12.0, 12.0));
        let band = allocator.neighbour_support_band(&pad, all, NEIGHBOUR_TOUCH_M, |_| false);
        assert_eq!(band, all);
        // A start the cones leave alone reads them as they are; one they miss is empty.
        let band = allocator.neighbour_support_band(&pad, (7.0, 8.0), NEIGHBOUR_REACH_M, |_| false);
        assert_eq!(band, (7.0, 8.0));
        let band =
            allocator.neighbour_support_band(&pad, (13.0, 20.0), NEIGHBOUR_REACH_M, |_| false);
        assert_eq!(band, (f32::INFINITY, f32::NEG_INFINITY));
        // Touching pads terrace by the wall limit.
        allocator.push_site_client(site(square(10.0, -10.0, 20.0, 0.0), 9.0)); // corner touch
        let band = allocator.neighbour_support_band(&pad, all, NEIGHBOUR_TOUCH_M, |_| false);
        assert_eq!(band, (7.0, 11.0));
    }
}
