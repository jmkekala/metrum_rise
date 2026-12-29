// SPDX-License-Identifier: GPL-3.0-or-later

//! The load's repair of two built parcels that share land (`PARCEL-102`, `docs/parcels.md`
//! section 19.6): the later one gives the shared land up and keeps its building's rectangle and
//! its frontage. Integers only, a pure function of the two parcels, so a save gives the same
//! repair at every load.

use super::super::blocks::overlay::difference;
use super::super::geom::{
    Place, cross, dot, inside_land, is_simple, len2, point_in_polygon, polygons_overlap, sub,
};
use super::super::lot::REST_REACH_MM;
use super::super::place::{SavedSite, frame_size};
use super::super::plot::rect_stands_in;
use super::super::types::Point;
use crate::assets::asset::PlotNeed;

// How far, on each axis, a vertex made by the overlay is moved to lie in the lot and off the
// other one, in millimetres.
const NUDGE_MM: i64 = 4;

/// The built parcel `lot` less the built parcels `others` it shares land with (all in world
/// millimetres, counter-clockwise), or `None` where that is no lot for its building: `lot` keeps
/// its frontage (its edges on the street side of the rectangle `site` gives the building's
/// `need`, whole) and that rectangle, is simple, lies in the old lot and shares area with none of
/// `others`. Where the land falls apart, the part with the frontage is the lot.
///
/// One overlay for each of `others` and the exact tests, `O(v m)` for polygons of `v` and `m`
/// vertices; run only for a built parcel that overlaps one put back before it.
pub(super) fn trimmed(
    lot: &[Point],
    site: &SavedSite,
    need: &PlotNeed,
    others: &[&[Point]],
) -> Option<Vec<Point>> {
    let front = frontage(lot, site, need);
    if front.is_empty() {
        return None;
    }
    let mut kept = lot.to_vec();
    for &other in others {
        let shapes = difference(kept[0], std::slice::from_ref(&kept), &[other.to_vec()])?;
        kept = (shapes.into_iter())
            .filter(|shape| shape.holes.is_empty())
            .filter_map(|shape| on_the_lattice(&shape.outer, &kept, other))
            .find(|ring| {
                is_simple(ring)
                    && holds_edges(ring, &front)
                    && inside_land(&kept, ring)
                    && !polygons_overlap(ring, other)
            })?;
    }
    rect_stands_in(&kept, site, need, REST_REACH_MM as i64).then_some(kept)
}

// The edges of `lot` on the street side of the building's rectangle: both ends no farther from
// the street than the rectangle's street side, within the lattice rounding, and running its way.
// `O(v)`.
fn frontage(lot: &[Point], site: &SavedSite, need: &PlotNeed) -> Vec<[Point; 2]> {
    let rect = site.rect(need);
    let line = rect.across + frame_size(2, len2(rect.dir));
    let on = |p: Point| {
        let d = sub([p[0] - site.block_origin[0], p[1] - site.block_origin[1]], rect.anchor);
        cross(rect.dir, d) <= line
    };
    (0..lot.len())
        .map(|i| [lot[i], lot[(i + 1) % lot.len()]])
        .filter(|&[a, b]| on(a) && on(b) && dot(sub(b, a), rect.dir) > 0)
        .collect()
}

fn holds_edges(ring: &[Point], edges: &[[Point; 2]]) -> bool {
    (edges.iter())
        .all(|&[a, b]| (0..ring.len()).any(|i| ring[i] == a && ring[(i + 1) % ring.len()] == b))
}

// `ring`, an overlay's result, with every vertex that the overlay rounded out of `lot` or into
// `other` at the nearest lattice point in `lot` and not strictly in `other` (the smaller on a
// tie), at most `NUDGE_MM` away on each axis; `None` where there is none. A vertex of either
// polygon never moves. `O(r (v + m))`.
fn on_the_lattice(ring: &[Point], lot: &[Point], other: &[Point]) -> Option<Vec<Point>> {
    let fits = |p: Point| {
        point_in_polygon(lot, p) != Place::Outside && point_in_polygon(other, p) != Place::Inside
    };
    (ring.iter())
        .map(|&p| {
            if fits(p) {
                return Some(p);
            }
            (-NUDGE_MM..=NUDGE_MM)
                .flat_map(|x| (-NUDGE_MM..=NUDGE_MM).map(move |y| [p[0] + x, p[1] + y]))
                .filter(|&q| fits(q))
                .min_by_key(|&q| (len2(sub(q, p)), q))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // A building 40 m wide and 30 m deep on a street along `y = 0`, its rectangle's street side
    // 2 m back, on a lot 60 m wide and 60 m deep; the land on the street's left.
    fn need() -> PlotNeed {
        PlotNeed {
            width: 40_000,
            depth: 30_000,
            origin: [20_000, 15_000],
            front: [0, 1],
        }
    }

    const LOT: [Point; 4] = [[0, 0], [60_000, 0], [60_000, 60_000], [0, 60_000]];

    fn site() -> SavedSite {
        SavedSite {
            block_origin: [0, 0],
            anchor: [0, 0],
            dir: [1_000, 0],
            along: 10_000_000,
            across: 2_000_000,
        }
    }

    fn cut(other: &[Point]) -> Option<Vec<Point>> {
        let made = trimmed(&LOT, &site(), &need(), &[other]);
        assert_eq!(made, trimmed(&LOT, &site(), &need(), &[other]), "the same every time");
        if let Some(ring) = &made {
            assert!(is_simple(ring) && inside_land(&LOT, ring) && !polygons_overlap(ring, other));
        }
        made
    }

    #[test]
    fn the_later_lot_gives_up_the_shared_land() {
        // across the lot's back corner, its edges at no lattice crossing of the lot's
        let other = [[70_001, 37_003], [65_000, 70_000], [21_007, 70_000], [29_999, 49_999]];
        let ring = cut(&other).unwrap();
        assert!(ring.starts_with(&LOT[..2]) || holds_edges(&ring, &[[LOT[0], LOT[1]]]));
        // both of the other lot's corners' land gone: its corner in the lot is on the ring
        assert!(ring.contains(&[29_999, 49_999]));
        // a lot over the back edge cuts it off whole
        let back = [[-5_000, 40_000], [70_000, 40_000], [70_000, 80_000], [-5_000, 80_000]];
        assert_eq!(cut(&back).unwrap(), [[0, 0], [60_000, 0], [60_000, 40_000], [0, 40_000]]);
    }

    #[test]
    fn land_the_lot_cannot_give_up_is_refused() {
        // under the building's rectangle
        assert_eq!(cut(&[[-5_000, 31_000], [70_000, 31_000], [70_000, 80_000], [-5_000, 80_000]]), None);
        // the lot's frontage
        assert_eq!(cut(&[[55_000, -5_000], [70_000, -5_000], [70_000, 20_000], [55_000, 20_000]]), None);
        // the whole lot
        assert_eq!(cut(&[[-1, -1], [60_001, -1], [60_001, 60_001], [-1, 60_001]]), None);
    }
}
