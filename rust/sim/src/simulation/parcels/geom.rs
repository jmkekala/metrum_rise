// SPDX-License-Identifier: GPL-3.0-or-later

//! Exact geometry on whole-millimetre points (`docs/parcels.md` section 11).
//!
//! Every test here is decided in integers and has no tolerance. Number sizes: a block is at most
//! 2 km across ([`MAX_BLOCK_EXTENT_MM`](super::types::MAX_BLOCK_EXTENT_MM)) and its coordinates
//! are counted from an origin of its own, so a coordinate difference is under `2^21`, also when
//! a midpoint is tested in doubled coordinates (`2^22`). A cross or dot product of two
//! differences is under `2^44` and a product of two of those under `2^88`: `i128` holds every
//! comparison in this file. The one comparison of the split that needs more, the areas of two
//! oriented rectangles, goes through [`cmp_products`].
//!
//! The only floating-point operation is the first guess of [`isqrt`], which is then corrected
//! in integers.
//!
//! This file must stay free of any code shared with the separate check
//! (`slab_check`): the two answer the same questions by different means.

use super::types::Point;
use std::cmp::Ordering;

/// `a - b`, component by component.
#[inline]
pub fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

/// The cross product `a x b`: positive when `b` points left of `a`.
#[inline]
pub fn cross(a: Point, b: Point) -> i128 {
    a[0] as i128 * b[1] as i128 - a[1] as i128 * b[0] as i128
}

/// The dot product `a . b`.
#[inline]
pub fn dot(a: Point, b: Point) -> i128 {
    a[0] as i128 * b[0] as i128 + a[1] as i128 * b[1] as i128
}

/// `(b - a) x (c - a)`: positive when `c` lies left of the directed line from `a` to `b`, zero
/// when it lies on the line.
#[inline]
pub fn orient(a: Point, b: Point, c: Point) -> i128 {
    cross(sub(b, a), sub(c, a))
}

/// The squared length of a vector.
#[inline]
pub fn len2(a: Point) -> i128 {
    dot(a, a)
}

/// The sign of a number: 1, 0 or -1.
#[inline]
pub fn sgn(v: i128) -> i32 {
    (v > 0) as i32 - (v < 0) as i32
}

/// The integer square root: the `r` with `r^2 <= v < (r + 1)^2`.
///
/// The first guess is a 64-bit floating-point square root; it is then stepped down and up in
/// integers until both inequalities hold, so the result does not depend on how the guess was
/// rounded. `O(1)`: the guess is off by at most a few units for the sizes of this module.
pub fn isqrt(v: u128) -> u128 {
    let mut r = (v as f64).sqrt() as u128;
    while r * r > v {
        r -= 1;
    }
    while (r + 1) * (r + 1) <= v {
        r += 1;
    }
    r
}

/// The length of a vector with squared length `v2`, rounded to the nearest millimetre.
///
/// A half cannot occur: `(r + 1/2)^2` is never a whole number.
pub fn round_len(v2: i128) -> i64 {
    let v = v2 as u128;
    let r = isqrt(v);
    (if v - r * r > r { r + 1 } else { r }) as i64
}

/// Twice the signed area of a polygon: positive when it runs counter-clockwise. `O(n)`.
pub fn twice_area(polygon: &[Point]) -> i128 {
    let n = polygon.len();
    let mut sum = 0i128;
    for i in 0..n {
        sum += cross(polygon[i], polygon[(i + 1) % n]);
    }
    sum
}

/// Whether `q` lies on the closed segment from `a` to `b`.
pub fn on_segment(a: Point, b: Point, q: Point) -> bool {
    orient(a, b, q) == 0
        && q[0] >= a[0].min(b[0])
        && q[0] <= a[0].max(b[0])
        && q[1] >= a[1].min(b[1])
        && q[1] <= a[1].max(b[1])
}

/// Where a point lies against a polygon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// Strictly outside.
    Outside,
    /// On an edge or a vertex.
    OnOutline,
    /// Strictly inside.
    Inside,
}

// Point in polygon with the polygon's coordinates multiplied by `scale` (1, or 2 when `q` is
// the sum of two points, which tests their middle without a fraction).
//
// The answer is "on the outline" as soon as `q` lies on an edge. Otherwise edges are counted
// along the horizontal line through `q` with the half-open rule: an edge counts +1 when it
// starts at or below `q`'s height, ends above it and `q` is left of it, and -1 for the reverse.
// A vertex at `q`'s height therefore belongs to exactly one of its two edges. `O(n)`.
fn place_scaled(polygon: &[Point], scale: i64, q: Point) -> Place {
    let n = polygon.len();
    let at = |i: usize| [polygon[i][0] * scale, polygon[i][1] * scale];
    let mut winding = 0i32;
    for i in 0..n {
        let a = at(i);
        let b = at((i + 1) % n);
        let o = orient(a, b, q);
        if o == 0 && on_segment(a, b, q) {
            return Place::OnOutline;
        }
        if a[1] <= q[1] {
            if b[1] > q[1] && o > 0 {
                winding += 1;
            }
        } else if b[1] <= q[1] && o < 0 {
            winding -= 1;
        }
    }
    if winding != 0 {
        Place::Inside
    } else {
        Place::Outside
    }
}

/// Point in polygon by winding count. The polygon may run either way round. `O(n)`.
pub fn point_in_polygon(polygon: &[Point], q: Point) -> Place {
    place_scaled(polygon, 1, q)
}

/// Where the middle of the segment from `a` to `b` lies against a polygon. The middle is tested
/// in doubled coordinates, so it need not be a lattice point. `O(n)`.
pub fn midpoint_in_polygon(polygon: &[Point], a: Point, b: Point) -> Place {
    place_scaled(polygon, 2, [a[0] + b[0], a[1] + b[1]])
}

/// Whether two segments cross properly: each segment's ends are strictly on opposite sides of
/// the other. Touching and running along each other are not a proper crossing.
pub fn cross_properly(a: Point, b: Point, c: Point, d: Point) -> bool {
    let o1 = sgn(orient(a, b, c));
    let o2 = sgn(orient(a, b, d));
    let o3 = sgn(orient(c, d, a));
    let o4 = sgn(orient(c, d, b));
    o1 * o2 < 0 && o3 * o4 < 0
}

/// Whether two closed segments share at least one point: they cross properly, or an end of one
/// lies on the other.
pub fn segments_touch(a: Point, b: Point, c: Point, d: Point) -> bool {
    let o1 = sgn(orient(a, b, c));
    let o2 = sgn(orient(a, b, d));
    // An early answer, the one the rest of the function would give. `orient(a, b, p)` is an
    // exact whole number that changes evenly along a straight line, and it is zero at `a` and
    // at `b`. With `c` and `d` strictly on one side of the line through `a` and `b` it has
    // that side's sign at every point of the closed segment from `c` to `d` (also when
    // `c == d`), so neither `a` nor `b` is a point of that segment. The code below then says
    // "no" as well: it finds no proper crossing (`o1 * o2` is not negative), `o1` and `o2`
    // are not zero, and `on_segment(c, d, a)` and `on_segment(c, d, b)` are false, since they
    // hold only for a point of the closed segment from `c` to `d` (on its line and within
    // its box, which for `c == d` is that one point). A first segment of zero length never
    // takes this answer: with `a == b` both values are zero for every `c` and `d`.
    if o1 * o2 > 0 {
        return false;
    }
    let o3 = sgn(orient(c, d, a));
    let o4 = sgn(orient(c, d, b));
    if o1 * o2 < 0 && o3 * o4 < 0 {
        return true;
    }
    (o1 == 0 && on_segment(a, b, c))
        || (o2 == 0 && on_segment(a, b, d))
        || (o3 == 0 && on_segment(c, d, a))
        || (o4 == 0 && on_segment(c, d, b))
}

/// Whether a polygon is simple: at least three vertices, no edge of zero length, no two edges
/// that are not neighbours touch, and no two neighbouring edges fold back onto each other
/// (collinear with a negative dot product). The direction of the polygon does not matter.
///
/// `O(n^2)`: every pair of edges is tested.
pub fn is_simple(p: &[Point]) -> bool {
    let n = p.len();
    if n < 3 {
        return false;
    }
    for i in 0..n {
        let (a, b) = (p[i], p[(i + 1) % n]);
        if a == b {
            return false;
        }
        for j in i + 1..n {
            let (c, d) = (p[j], p[(j + 1) % n]);
            let neighbours = j == i + 1 || (i == 0 && j == n - 1);
            if neighbours {
                // they share one vertex `o`; `s` is the other end of the edge that arrives at
                // it, `t` the other end of the edge that leaves it
                let (s, o, t) = if j == i + 1 { (a, b, d) } else { (c, a, b) };
                if orient(s, o, t) == 0 && dot(sub(o, s), sub(t, o)) < 0 {
                    return false;
                }
                continue;
            }
            if segments_touch(a, b, c, d) {
                return false;
            }
        }
    }
    true
}

/// The axis-aligned box of a polygon: `[least x, least y, greatest x, greatest y]`. `O(n)`.
pub fn bounds(p: &[Point]) -> [i64; 4] {
    let mut r = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    for q in p {
        r[0] = r[0].min(q[0]);
        r[1] = r[1].min(q[1]);
        r[2] = r[2].max(q[0]);
        r[3] = r[3].max(q[1]);
    }
    r
}

/// Whether two boxes ([`bounds`]) share no area; boxes that only touch are apart. Polygons whose
/// boxes are apart cannot overlap, so this is the cheap test before [`polygons_overlap`].
pub fn boxes_apart(a: &[i64; 4], b: &[i64; 4]) -> bool {
    a[2] <= b[0] || b[2] <= a[0] || a[3] <= b[1] || b[3] <= a[1]
}

// Calls `part(u, v)` for every part of the edge `a -> b` between two neighbouring cut points,
// where the cut points are the vertices of `other` lying strictly inside the edge; stops and
// returns true as soon as `part` does. An edge with no such vertex has no parts here: its whole
// length is the caller's first test.
//
// No buffer: the cut points are taken in order by looking for the next one along the edge each
// time. `O(m)` for an edge without cut points and `O(m (k + 1))` with `k` of them, for `m`
// vertices of `other`.
fn any_part_between_vertices(
    a: Point,
    b: Point,
    other: &[Point],
    mut part: impl FnMut(Point, Point) -> bool,
) -> bool {
    let d = sub(b, a);
    let l2 = len2(d);
    let mut prev = a;
    let mut prev_t = 0i128;
    loop {
        // the nearest vertex of `other` on the edge beyond `prev`
        let mut next: Option<(i128, Point)> = None;
        for &v in other {
            if orient(a, b, v) != 0 {
                continue;
            }
            let t = dot(sub(v, a), d);
            if t > prev_t && t < l2 && next.is_none_or(|(nt, _)| t < nt) {
                next = Some((t, v));
            }
        }
        match next {
            Some((t, v)) => {
                if part(prev, v) {
                    return true;
                }
                prev = v;
                prev_t = t;
            }
            // no cut point at all: nothing to add to the whole-edge test
            None if prev_t == 0 => return false,
            None => return part(prev, b),
        }
    }
}

// "Inside the land" without the cut at outline vertices: every vertex is inside or on the
// outline, no edge crosses an outline edge properly, and the middle of every whole edge is
// inside or on the outline.
fn inside_by_whole_edges(land: &[Point], polygon: &[Point]) -> bool {
    let n = polygon.len();
    let m = land.len();
    for i in 0..n {
        if point_in_polygon(land, polygon[i]) == Place::Outside {
            return false;
        }
        let (a, b) = (polygon[i], polygon[(i + 1) % n]);
        for j in 0..m {
            if cross_properly(a, b, land[j], land[(j + 1) % m]) {
                return false;
            }
        }
    }
    (0..n).all(|i| midpoint_in_polygon(land, polygon[i], polygon[(i + 1) % n]) != Place::Outside)
}

// The cut at outline vertices of "inside the land": every edge is cut at every outline vertex
// lying strictly inside it, and the middle of each part must be inside or on the outline.
//
// Without this an edge can leave the land between two such vertices unseen: both vertices touch
// the edge, nothing crosses, and the middle of the whole edge is inside.
fn parts_stay_inside(land: &[Point], polygon: &[Point]) -> bool {
    let n = polygon.len();
    !(0..n).any(|i| {
        any_part_between_vertices(polygon[i], polygon[(i + 1) % n], land, |u, v| {
            midpoint_in_polygon(land, u, v) == Place::Outside
        })
    })
}

/// Whether a polygon lies inside the land outline, touching allowed: every vertex is inside or
/// on the outline; no edge crosses an outline edge properly; and for every edge, cut at every
/// outline vertex lying strictly inside it, the middle of each part is inside or on the outline.
///
/// Complete for a simple outline. `O(n m)` for `n` polygon and `m` outline vertices, plus
/// `O(m k)` for an edge that `k` outline vertices lie on.
pub fn inside_land(land: &[Point], polygon: &[Point]) -> bool {
    inside_by_whole_edges(land, polygon) && parts_stay_inside(land, polygon)
}

// "Two polygons overlap" without the cut at vertices: two edges cross properly; or two edges
// run along each other in the same direction over a positive length; or a vertex of one, or the
// middle of a whole edge of one, is strictly inside the other.
fn overlap_by_whole_edges(a: &[Point], b: &[Point]) -> bool {
    let (na, nb) = (a.len(), b.len());
    for i in 0..na {
        let (p0, p1) = (a[i], a[(i + 1) % na]);
        for j in 0..nb {
            let (q0, q1) = (b[j], b[(j + 1) % nb]);
            if cross_properly(p0, p1, q0, q1) {
                return true;
            }
            // collinear edges running the same way: with both polygons counter-clockwise both
            // have their inside on the left, so a shared stretch of positive length is shared
            // area
            if orient(p0, p1, q0) == 0
                && orient(p0, p1, q1) == 0
                && dot(sub(p1, p0), sub(q1, q0)) > 0
            {
                let e = sub(p1, p0);
                let (s0, s1) = (0i128, dot(e, e));
                let (t0, t1) = (dot(e, sub(q0, p0)), dot(e, sub(q1, p0)));
                if t0.max(s0) < t1.min(s1) {
                    return true;
                }
            }
        }
    }
    for (x, y) in [(a, b), (b, a)] {
        let n = x.len();
        for i in 0..n {
            if point_in_polygon(y, x[i]) == Place::Inside {
                return true;
            }
            if midpoint_in_polygon(y, x[i], x[(i + 1) % n]) == Place::Inside {
                return true;
            }
        }
    }
    false
}

// The cut at vertices of "two polygons overlap": every edge of one polygon is cut at every
// vertex of the other lying strictly inside it; the polygons overlap when the middle of a part
// is strictly inside the other.
//
// Without this two polygons that meet only at such vertices can share area unseen: a pinwheel,
// four edges that each run through a corner of the other polygon and on past it. With it the
// test is complete for simple polygons: if they share area and no edges cross properly or run
// along each other in the same direction, the shared region has an edge that is a part of an
// edge of one polygon lying strictly inside the other, and such a part ends at the edge's own
// ends or at vertices of the other polygon on it.
fn overlap_by_parts(a: &[Point], b: &[Point]) -> bool {
    for (x, y) in [(a, b), (b, a)] {
        let n = x.len();
        for i in 0..n {
            if any_part_between_vertices(x[i], x[(i + 1) % n], y, |u, v| {
                midpoint_in_polygon(y, u, v) == Place::Inside
            }) {
                return true;
            }
        }
    }
    false
}

/// Whether two simple counter-clockwise polygons share area: two edges cross properly; or two
/// edges run along each other in the same direction over a positive length; or a vertex of one
/// is strictly inside the other; or, for every edge of one, cut at every vertex of the other
/// lying strictly inside it, the middle of a part is strictly inside the other. Sharing an
/// edge or a point is no overlap.
///
/// `O(n m)` for `n` and `m` vertices, plus `O(m k)` for an edge that `k` vertices of the other
/// polygon lie on; `O(n + m)` when the two bounding boxes share no area.
pub fn polygons_overlap(a: &[Point], b: &[Point]) -> bool {
    if boxes_apart(&bounds(a), &bounds(b)) {
        return false;
    }
    overlap_by_whole_edges(a, b) || overlap_by_parts(a, b)
}

/// Inward rounding: of the four corners of the lattice cell that holds the rational point
/// `num / den` (`den > 0`), the nearest one that is on the directed line from `a` to `b` or left
/// of it; on a tie the smaller point (x first, then y).
///
/// A point made on an outline edge is rounded this way against that edge, so it cannot leave
/// the land. If all four corners are right of the line (the point itself was more than a cell
/// right of it), the cell's lower left corner is returned. `O(1)`.
pub fn round_inward(num: [i128; 2], den: i128, a: Point, b: Point) -> Point {
    let floor = |v: i128| v.div_euclid(den) as i64;
    let (x0, y0) = (floor(num[0]), floor(num[1]));
    let mut best: Option<(i128, Point)> = None;
    for dx in 0..2 {
        for dy in 0..2 {
            let c = [x0 + dx, y0 + dy];
            if orient(a, b, c) < 0 {
                continue;
            }
            let ex = c[0] as i128 * den - num[0];
            let ey = c[1] as i128 * den - num[1];
            let d = ex * ex + ey * ey;
            if best.is_none_or(|(bd, bp)| d < bd || (d == bd && c < bp)) {
                best = Some((d, c));
            }
        }
    }
    best.map_or([x0, y0], |b| b.1)
}

/// `a * b` as its high and low 128-bit halves.
pub fn mul_wide(a: u128, b: u128) -> (u128, u128) {
    const M: u128 = (1u128 << 64) - 1;
    let (a1, a0) = (a >> 64, a & M);
    let (b1, b0) = (b >> 64, b & M);
    let (p00, p01, p10, p11) = (a0 * b0, a0 * b1, a1 * b0, a1 * b1);
    let mid = (p00 >> 64) + (p01 & M) + (p10 & M);
    let lo = (p00 & M) | ((mid & M) << 64);
    let hi = p11 + (p01 >> 64) + (p10 >> 64) + (mid >> 64);
    (hi, lo)
}

/// Compares `a * b` with `c * d` exactly, through 256-bit products.
///
/// For the one comparison whose products pass `i128`: the areas of two oriented rectangles
/// (`docs/parcels.md` section 8.2).
pub fn cmp_products(a: i128, b: i128, c: i128, d: i128) -> Ordering {
    let s1 = sgn(a) * sgn(b);
    let s2 = sgn(c) * sgn(d);
    if s1 != s2 {
        return s1.cmp(&s2);
    }
    if s1 == 0 {
        return Ordering::Equal;
    }
    let m1 = mul_wide(a.unsigned_abs(), b.unsigned_abs());
    let m2 = mul_wide(c.unsigned_abs(), d.unsigned_abs());
    if s1 > 0 { m1.cmp(&m2) } else { m2.cmp(&m1) }
}

#[cfg(test)]
pub(super) mod probe {
    //! The two halves of the tests that were once faulty, for the tests that pin the faults.
    use super::*;

    /// "Inside the land" as it was before the cut at outline vertices.
    pub fn inside_without_the_cut(land: &[Point], polygon: &[Point]) -> bool {
        inside_by_whole_edges(land, polygon)
    }

    /// "Two polygons overlap" as it was before the cut at vertices.
    pub fn overlap_without_the_cut(a: &[Point], b: &[Point]) -> bool {
        let (ra, rb) = (bounds(a), bounds(b));
        if ra[2] <= rb[0] || rb[2] <= ra[0] || ra[3] <= rb[1] || rb[3] <= ra[1] {
            return false;
        }
        overlap_by_whole_edges(a, b)
    }
}
