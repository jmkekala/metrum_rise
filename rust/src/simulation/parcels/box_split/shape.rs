// SPDX-License-Identifier: GPL-3.0-or-later

//! Shape measures of a piece of the box split (`docs/parcels.md` sections 8.2 and 8.5): its
//! smallest oriented rectangle, the thin test and the sharp-corner test. Integers only.

use crate::simulation::parcels::geom::{cmp_products, cross, dot, len2, orient, round_len, sub};
use crate::simulation::parcels::types::Point;
use std::cmp::Ordering;

/// The value of a point on one axis of a frame with direction `u`: axis 0 measures
/// `dot(u, v)`, axis 1 measures `cross(u, v)`.
#[inline]
pub fn axis_value(u: Point, axis: usize, v: Point) -> i128 {
    if axis == 0 { dot(u, v) } else { cross(u, v) }
}

/// The smallest-area oriented rectangle of a piece: a direction `u` and the extents of the
/// piece on the two axes of `u` ([`axis_value`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrientedBox {
    /// The rectangle's direction, turned into the half-open first quadrant (`x > 0, y >= 0`).
    pub u: Point,
    /// The least value on each axis.
    pub lo: [i128; 2],
    /// The greatest value on each axis.
    pub hi: [i128; 2],
}

impl OrientedBox {
    /// The axis of the long side: 0 when the extent along `u` is at least the extent across it.
    pub fn long_axis(&self) -> usize {
        if self.hi[0] - self.lo[0] >= self.hi[1] - self.lo[1] {
            0
        } else {
            1
        }
    }

    /// Whether the rectangle is longer than `thousandths / 1000` times its width:
    /// `long^2 x 10^6 > thousandths^2 x short^2`.
    pub fn longer_than(&self, thousandths: i64) -> bool {
        let (d0, d1) = (self.hi[0] - self.lo[0], self.hi[1] - self.lo[1]);
        let (long, short) = (d0.max(d1), d0.min(d1));
        let k = thousandths as i128;
        long * long * 1_000_000 > k * k * short * short
    }
}

// A direction turned by quarter turns into the half-open first quadrant (x > 0, y >= 0).
fn first_quadrant(mut e: Point) -> Point {
    for _ in 0..4 {
        if e[0] > 0 && e[1] >= 0 {
            return e;
        }
        e = [-e[1], e[0]];
    }
    e
}

// The strict convex hull of `points` into `hull`, counter-clockwise from the smallest point:
// monotone chain on the sorted points, collinear points left out. The result does not depend
// on where the polygon starts. `sorted` is a work buffer. `O(n log n)`.
fn convex_hull(points: &[Point], sorted: &mut Vec<Point>, hull: &mut Vec<Point>) {
    sorted.clear();
    sorted.extend_from_slice(points);
    sorted.sort_unstable();
    sorted.dedup();
    hull.clear();
    if sorted.len() < 3 {
        hull.extend_from_slice(sorted);
        return;
    }
    for &p in sorted.iter() {
        while hull.len() >= 2 && orient(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0 {
            hull.pop();
        }
        hull.push(p);
    }
    let lower = hull.len() + 1;
    for &p in sorted.iter().rev().skip(1) {
        while hull.len() >= lower && orient(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0 {
            hull.pop();
        }
        hull.push(p);
    }
    hull.pop();
}

/// Buffers of the shape measures, kept by the caller so that a run of measures allocates once.
#[derive(Clone, Debug, Default)]
pub struct ShapeScratch {
    sorted: Vec<Point>,
    hull: Vec<Point>,
    frame: Vec<(i128, i128)>,
    crossings: Vec<i128>,
}

/// The smallest-area oriented rectangle round a polygon, or `None` when its convex hull has
/// fewer than three points.
///
/// One side of the rectangle lies along an edge of the strict convex hull. Every hull edge `e`
/// is tried: with `dt` the hull's extent along `e` and `ds` its extent across, the area is
/// `dt x ds / |e|^2`, and two areas are compared exactly through 256-bit products. Among equal
/// areas the direction with the smallest angle from the x axis wins, after every direction is
/// turned into the first quadrant; equal directions are the same rectangle. So the result does
/// not depend on where the outline starts, on its direction or on any label.
///
/// `O(n log n)` for `n` vertices (the hull's sort); the farthest points move round the hull
/// with the edge, so the fit itself is linear in the hull.
pub fn oriented_box(points: &[Point], scratch: &mut ShapeScratch) -> Option<OrientedBox> {
    convex_hull(points, &mut scratch.sorted, &mut scratch.hull);
    let h = &scratch.hull;
    let n = h.len();
    if n < 3 {
        return None;
    }
    // (dt x ds, |e|^2, turned direction) of the best edge so far
    let mut best: Option<(i128, i128, Point)> = None;
    // the farthest hull point forward, sideways and backward only moves forward with the edge
    let (mut jt, mut js, mut jb) = (1usize, 1usize, 0usize);
    for i in 0..n {
        let e = sub(h[(i + 1) % n], h[i]);
        if i == 0 {
            for k in 0..n {
                if dot(e, h[k]) > dot(e, h[jt]) {
                    jt = k;
                }
                if cross(e, sub(h[k], h[0])) > cross(e, sub(h[js], h[0])) {
                    js = k;
                }
                if dot(e, h[k]) < dot(e, h[jb]) {
                    jb = k;
                }
            }
        } else {
            while dot(e, h[(jt + 1) % n]) > dot(e, h[jt]) {
                jt = (jt + 1) % n;
            }
            while cross(e, h[(js + 1) % n]) > cross(e, h[js]) {
                js = (js + 1) % n;
            }
            while dot(e, h[(jb + 1) % n]) < dot(e, h[jb]) {
                jb = (jb + 1) % n;
            }
        }
        let dt = dot(e, h[jt]) - dot(e, h[jb]);
        let ds = cross(e, sub(h[js], h[i]));
        let (area, l2) = (dt * ds, len2(e));
        let turned = first_quadrant(e);
        let better = match best {
            None => true,
            Some((best_area, best_l2, best_dir)) => {
                match cmp_products(area, best_l2, best_area, l2) {
                    Ordering::Less => true,
                    Ordering::Greater => false,
                    Ordering::Equal => cross(turned, best_dir) > 0,
                }
            }
        };
        if better {
            best = Some((area, l2, turned));
        }
    }
    let u = best?.2;
    let mut o = OrientedBox {
        u,
        lo: [i128::MAX; 2],
        hi: [i128::MIN; 2],
    };
    for &p in h.iter() {
        for axis in 0..2 {
            let v = axis_value(u, axis, p);
            o.lo[axis] = o.lo[axis].min(v);
            o.hi[axis] = o.hi[axis].max(v);
        }
    }
    Some(o)
}

/// The cut frame of the strips' re-cut (`docs/parcels.md` section 7.3, step 14): a frame along
/// the piece's longest run of street frontage.
///
/// `street[i]` says whether edge `i` of `points` is street frontage. The direction is the chord
/// of the longest run of frontage edges (by the summed rounded lengths; of equals the run met
/// first from the first edge that is no frontage), turned into the first quadrant. The returned
/// axis is the one along the chord; its extent is the run's own, the other axis' extent is the
/// whole piece's. `None` when every edge or no edge is frontage, or the chord has no length.
/// `O(n)`.
pub fn frontage_box(points: &[Point], street: &[bool]) -> Option<(OrientedBox, usize)> {
    let m = points.len();
    let s0 = (0..m).find(|&i| !street[i])?;
    // (length, first vertex, edges) of the longest run
    let mut best: Option<(i64, usize, usize)> = None;
    let mut i = 0;
    while i < m {
        let a = (s0 + i) % m;
        if !street[a] {
            i += 1;
            continue;
        }
        let (mut len, mut j) = (0i64, i);
        while j < m && street[(s0 + j) % m] {
            let e = sub(points[(s0 + j + 1) % m], points[(s0 + j) % m]);
            len += round_len(len2(e));
            j += 1;
        }
        if best.is_none_or(|b| len > b.0) {
            best = Some((len, a, j - i));
        }
        i = j;
    }
    let (_, a, count) = best?;
    let chord = sub(points[(a + count) % m], points[a]);
    if len2(chord) == 0 {
        return None;
    }
    let u = first_quadrant(chord);
    let axis = if cross(u, chord) == 0 { 0 } else { 1 };
    let mut o = OrientedBox {
        u,
        lo: [i128::MAX; 2],
        hi: [i128::MIN; 2],
    };
    for &p in points {
        let v = axis_value(u, 1 - axis, p);
        o.lo[1 - axis] = o.lo[1 - axis].min(v);
        o.hi[1 - axis] = o.hi[1 - axis].max(v);
    }
    for k in 0..=count {
        let v = axis_value(u, axis, points[(a + k) % m]);
        o.lo[axis] = o.lo[axis].min(v);
        o.hi[axis] = o.hi[axis].max(v);
    }
    Some((o, axis))
}

/// The square of the tangent of 10 degrees, in millionths: the angle within which a cut frame
/// counts as square to a street edge (round S2, fix G).
const SQUARE_TAN2_MILLIONTHS: i128 = 31_091;

// Whether the edge `e` lies within 10 degrees of either axis of the frame of direction `u`:
// with `c = cross(u, e)` and `d = dot(u, e)`, `min(c^2, d^2) x 10^6 <= 31,091 x max(c^2, d^2)`.
fn square_to_frame(u: Point, e: Point) -> bool {
    let (c, d) = (cross(u, e), dot(u, e));
    let (c2, d2) = (c * c, d * d);
    c2.min(d2) * 1_000_000 <= SQUARE_TAN2_MILLIONTHS * c2.max(d2)
}

/// Whether the frame of direction `u` lies more than 10 degrees off every long street edge of a
/// piece (`docs/parcels.md` section 8.2, round S2's fix G). A street edge is one with
/// `street[i]`; it is long when it is at least `least` millimetres (exactly,
/// `|e|^2 >= least^2`), so the short edges of a curb's curve at a corner, which turn through
/// every direction between the two streets, are not read. An edge `e` lies within 10 degrees of
/// an axis of the frame when, with `c = cross(u, e)` and `d = dot(u, e)`,
/// `min(c^2, d^2) x 10^6 <= 31,091 x max(c^2, d^2)`. A piece without a long street edge is not
/// off. `O(n)`.
pub fn off_every_street_edge(u: Point, points: &[Point], street: &[bool], least: i64) -> bool {
    let m = points.len();
    let least2 = i128::from(least) * i128::from(least);
    let mut any = false;
    for i in (0..m).filter(|&i| street[i]) {
        let e = sub(points[(i + 1) % m], points[i]);
        if len2(e) < least2 || e == [0, 0] {
            continue;
        }
        if square_to_frame(u, e) {
            return false;
        }
        any = true;
    }
    any
}

/// The street frontage of a piece square to the frame of direction `u`: the summed rounded
/// lengths of its street edges (`street[i]`) that lie within 10 degrees of either axis of the
/// frame (as in [`off_every_street_edge`]), short edges included. `O(n)`.
pub fn square_frontage(u: Point, points: &[Point], street: &[bool]) -> i64 {
    let m = points.len();
    (0..m)
        .filter(|&i| street[i])
        .map(|i| sub(points[(i + 1) % m], points[i]))
        .filter(|&e| e != [0, 0] && square_to_frame(u, e))
        .map(|e| round_len(len2(e)))
        .sum()
}

/// The cut frame of a piece whose rectangle runs off its streets (round S2, fix G): the frame
/// of its longest street edge, so that the first cut runs square to that edge.
///
/// `street[i]` says whether edge `i` of `points` is street frontage. The edge is the longest by
/// its exact squared length; of equals, the one whose direction turned into the first quadrant
/// has the smallest angle from the x axis (the rectangle's own tie rule); equal turned
/// directions are one frame, and of those an edge along axis 0 is taken before one along
/// axis 1, so the result does not depend on where the ring starts. The direction is that
/// edge's, turned into the first quadrant; the returned axis is the one along the edge; both
/// extents are the whole piece's. `None` when no street edge has length. `O(n)`.
pub fn street_edge_box(points: &[Point], street: &[bool]) -> Option<(OrientedBox, usize)> {
    let m = points.len();
    // (|e|^2, turned direction, the axis along the edge) of the longest street edge so far
    let mut best: Option<(i128, Point, usize)> = None;
    for i in (0..m).filter(|&i| street[i]) {
        let e = sub(points[(i + 1) % m], points[i]);
        let l2 = len2(e);
        if l2 == 0 {
            continue;
        }
        let turned = first_quadrant(e);
        let along = usize::from(cross(turned, e) != 0);
        let better = match best {
            None => true,
            Some((best_l2, best_dir, best_along)) => {
                l2 > best_l2
                    || (l2 == best_l2
                        && (cross(turned, best_dir) > 0
                            || (turned == best_dir && along < best_along)))
            }
        };
        if better {
            best = Some((l2, turned, along));
        }
    }
    let (_, u, along) = best?;
    let mut o = OrientedBox {
        u,
        lo: [i128::MAX; 2],
        hi: [i128::MIN; 2],
    };
    for &p in points {
        for axis in 0..2 {
            let v = axis_value(u, axis, p);
            o.lo[axis] = o.lo[axis].min(v);
            o.hi[axis] = o.hi[axis].max(v);
        }
    }
    Some((o, along))
}

/// The thin test: whether more than a fifth of a polygon is thinner than `w` millimetres.
///
/// In the frame of the direction `u` (the piece's rectangle), on 32 evenly spaced lines across
/// each of the two axes, the polygon's chords are measured, each crossing rounded down once. A
/// chord shorter than `w` is thin. The polygon is thin when on either axis the thin chords hold
/// more than a fifth of the summed chord length.
///
/// 64 passes over the polygon's edges: `O(n)` for `n` vertices, with a sort of the few
/// crossings of each line. No allocation once `scratch` has grown.
pub fn is_thin(polygon: &[Point], u: Point, w: i64, scratch: &mut ShapeScratch) -> bool {
    const LINES: i128 = 32;
    let l2 = len2(u);
    if l2 == 0 || polygon.len() < 3 {
        return false;
    }
    let q = &mut scratch.frame;
    q.clear();
    q.extend(polygon.iter().map(|&x| (dot(u, x), cross(u, x))));
    let limit = w as i128 * w as i128 * l2;
    let n = q.len();
    let xs = &mut scratch.crossings;
    for axis in 0..2 {
        // (the value the lines are spaced on, the value chords are measured in)
        let get = |p: (i128, i128)| if axis == 0 { (p.0, p.1) } else { (p.1, p.0) };
        let (mut lo, mut hi) = (i128::MAX, i128::MIN);
        for &p in q.iter() {
            lo = lo.min(get(p).0);
            hi = hi.max(get(p).0);
        }
        let (mut total, mut thin) = (0i128, 0i128);
        for k in 0..LINES {
            let c = lo + ((hi - lo) * (2 * k + 1)).div_euclid(2 * LINES);
            xs.clear();
            for i in 0..n {
                let (a, b) = (get(q[i]), get(q[(i + 1) % n]));
                if (a.0 <= c) == (b.0 <= c) {
                    continue;
                }
                let (mut num, mut den) = ((c - a.0) * (b.1 - a.1), b.0 - a.0);
                if den < 0 {
                    num = -num;
                    den = -den;
                }
                xs.push(a.1 + num.div_euclid(den));
            }
            xs.sort_unstable();
            for &[near, far] in xs.as_chunks::<2>().0 {
                let len = far - near;
                total += len;
                if len * len < limit {
                    thin += len;
                }
            }
        }
        if 5 * thin > total {
            return true;
        }
    }
    false
}

/// Whether the corner at vertex `i` of a polygon is an outward corner sharper than 45 degrees.
///
/// With `a` and `c` the nearest polygon vertices before and after `v = polygon[i]` that are at
/// least 1 m away: an outward corner (`cross(v - a, c - v) > 0`) with `dot(a - v, c - v) > 0`
/// and `2 dot^2 > |a - v|^2 |c - v|^2` is sharp. `O(n)` at worst, `O(1)` where the neighbours
/// are a metre away.
pub fn sharp_corner_at(polygon: &[Point], i: usize) -> bool {
    const REACH2: i128 = 1000 * 1000;
    let n = polygon.len();
    let v = polygon[i];
    let far = |step: &dyn Fn(usize) -> usize| {
        (1..n)
            .map(|k| polygon[step(k)])
            .find(|&q| len2(sub(q, v)) >= REACH2)
    };
    let (Some(a), Some(c)) = (far(&|k| (i + n - k) % n), far(&|k| (i + k) % n)) else {
        return false;
    };
    let (ua, uc) = (sub(a, v), sub(c, v));
    if cross(sub(v, a), uc) <= 0 {
        return false;
    }
    let d = dot(ua, uc);
    d > 0 && d * d * 2 > len2(ua) * len2(uc)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rectangle(w: i64, h: i64) -> Vec<Point> {
        vec![[0, 0], [w, 0], [w, h], [0, h]]
    }

    #[test]
    fn the_box_of_a_rectangle_is_the_rectangle_however_it_is_written() {
        let mut s = ShapeScratch::default();
        let p = rectangle(60_000, 20_000);
        let o = oriented_box(&p, &mut s).unwrap();
        assert_eq!(o.u, [60_000, 0]);
        assert_eq!(o.long_axis(), 0);
        for rot in 0..4 {
            let mut q = p.clone();
            q.rotate_left(rot);
            assert_eq!(oriented_box(&q, &mut s), Some(o));
            q.reverse();
            assert_eq!(oriented_box(&q, &mut s), Some(o));
        }
        // a 20 x 20 m square turned by 3-4-5: equal areas on all four edges, the direction with
        // the smallest angle from the x axis wins
        let sq: Vec<Point> = vec![[0, 0], [16_000, 12_000], [4_000, 28_000], [-12_000, 16_000]];
        assert_eq!(oriented_box(&sq, &mut s).unwrap().u, [16_000, 12_000]);
        // fewer than three hull points: no rectangle
        assert_eq!(oriented_box(&[[0, 0], [5, 5], [9, 9]], &mut s), None);
    }

    #[test]
    fn length_against_width() {
        let mut s = ShapeScratch::default();
        assert!(
            !oriented_box(&rectangle(40_000, 10_000), &mut s)
                .unwrap()
                .longer_than(4000)
        );
        assert!(
            oriented_box(&rectangle(40_001, 10_000), &mut s)
                .unwrap()
                .longer_than(4000)
        );
    }

    #[test]
    fn a_frame_off_the_streets_and_the_longest_street_edge_frame() {
        // a 50 m square turned by 3-4-5 with two street edges, one along the other's normal;
        // the frame of x lies 36.9 degrees off both, the frame of either edge on both
        let p: Vec<Point> = vec![
            [0, 0],
            [40_000, 30_000],
            [10_000, 70_000],
            [-30_000, 40_000],
        ];
        let street = [true, true, false, false];
        assert!(off_every_street_edge([1, 0], &p, &street, 20_000));
        assert!(!off_every_street_edge([4, 3], &p, &street, 20_000));
        // edges under the least length are not read: none is left, so the frame is not off
        assert!(!off_every_street_edge([1, 0], &p, &street, 60_000));
        assert_eq!(square_frontage([1, 0], &p, &street), 0);
        assert_eq!(square_frontage([4, 3], &p, &street), 100_000);
        // two equal edges that turn into one direction are one frame, and attempt 0's axis is
        // axis 0, wherever the ring starts
        for rot in 0..4 {
            let mut q = p.clone();
            q.rotate_left(rot);
            let mut s = street;
            s.rotate_left(rot);
            let (o, along) = street_edge_box(&q, &s).unwrap();
            assert_eq!((o.u, along), ([40_000, 30_000], 0));
        }
        assert_eq!(street_edge_box(&p, &[false; 4]), None);
    }

    #[test]
    fn thin_shapes() {
        let mut s = ShapeScratch::default();
        // an L with 10 m legs in a 40 m box; a 40 x 40 m square; a 10 x 60 m strip; a roomy
        // triangle
        let l: Vec<Point> = vec![
            [0, 0],
            [40_000, 0],
            [40_000, 10_000],
            [10_000, 10_000],
            [10_000, 40_000],
            [0, 40_000],
        ];
        assert!(is_thin(&l, [1, 0], 14_000, &mut s));
        assert!(!is_thin(&rectangle(40_000, 40_000), [1, 0], 14_000, &mut s));
        assert!(is_thin(&rectangle(60_000, 10_000), [1, 0], 14_000, &mut s));
        assert!(!is_thin(
            &[[0, 0], [60_000, 0], [0, 60_000]],
            [1, 0],
            14_000,
            &mut s
        ));
        assert!(!is_thin(&rectangle(40_000, 40_000), [3, 4], 14_000, &mut s));
    }

    #[test]
    fn sharp_corners_are_outward_and_under_45_degrees() {
        // 45 degrees exactly is not sharp; a little less is
        let t: Vec<Point> = vec![[0, 0], [10_000, 0], [10_000, 10_000]];
        assert!(!sharp_corner_at(&t, 0));
        let t: Vec<Point> = vec![[0, 0], [10_000, 0], [10_000, 9_999]];
        assert!(sharp_corner_at(&t, 0));
        assert!(!sharp_corner_at(&t, 1));
        // an inward corner is never sharp
        let dart: Vec<Point> = vec![[0, 0], [10_000, 5_000], [0, 10_000], [8_000, 5_000]];
        assert!(!sharp_corner_at(&dart, 3));
        // neighbours nearer than a metre are passed over
        let near: Vec<Point> = vec![[0, 0], [500, 0], [10_000, 0], [10_000, 9_999]];
        assert!(sharp_corner_at(&near, 0));
    }
}
