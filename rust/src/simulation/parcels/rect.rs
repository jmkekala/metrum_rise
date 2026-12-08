// SPDX-License-Identifier: GPL-3.0-or-later

//! The building rectangle (`docs/parcels.md` section 6): the exact test that a rectangle of the
//! profile's `W x D` fits in a polygon with one side along its street frontage, or anywhere in
//! it at a dead end, and the rectangle found.
//!
//! Integers only. The rectangle is searched in a frame of its own: for an integer direction `u`
//! and an anchor `a`, a point `x` has `t = dot(u, x - a)` along `u` and `h = cross(u, x - a)`
//! across it. That map is a turn and a scaling by `|u|`, so shapes are kept exactly and every
//! lattice point has whole frame coordinates. In those units the rectangle is
//! `ceil(W |u|)` by `ceil(D |u|)`, under 1 mm larger than stated.
//!
//! Number sizes: frame coordinates stay under `2^44`, their doubled values under `2^45`, and
//! every product formed here under `2^92`; `i128` holds all of it.

use super::geom::{cross, dot, isqrt, len2, sub, twice_area};
use super::types::Point;

// A point in a frame: (along, across).
type Frame = (i128, i128);

// A run edge of 5 m or more also carries the rectangle set back to the level of any vertex of
// its run (a rounded corner rises in front of it).
const LONG_EDGE_MM: i128 = 5_000;
// At a dead end the rectangle may stand on the line of any polygon edge of 1 m or more.
const DEAD_END_EDGE_MM: i128 = 1_000;

/// A building rectangle found in a polygon, in the frame it was searched in.
///
/// A frame point `(t, h)` is the block point `anchor + (t * dir + h * left(dir)) / |dir|^2`,
/// where `left(dir) = (-dir.y, dir.x)`. The rectangle covers `along ..= along + width` in `t`
/// and `across ..= across + depth` in `h`; its street side is the side at `h = across`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoundRect {
    /// The frame's origin: the first vertex of the frontage run or edge the frame lies along.
    pub anchor: Point,
    /// The frame's direction: the chord of a frontage run, or one polygon edge. Not a unit
    /// vector; frame units are `1 / |dir|` millimetres.
    pub dir: Point,
    /// Where the rectangle starts along `dir`, in frame units.
    pub along: i128,
    /// The height of the rectangle's street side over the frame's line, in frame units.
    pub across: i128,
    /// The rectangle's width in frame units: `ceil(W |dir|)`.
    pub width: i128,
    /// The rectangle's depth in frame units: `ceil(D |dir|)`.
    pub depth: i128,
}

impl FoundRect {
    /// The rectangle's centre as an exact fraction: the block point
    /// `(numerator.x / denominator, numerator.y / denominator)`. The denominator is positive.
    ///
    /// This is the point the paint is read at when a parcel is zoned (`docs/parcels.md`
    /// section 2).
    pub fn centre(&self) -> ([i128; 2], i128) {
        let l2 = len2(self.dir);
        let t = 2 * self.along + self.width;
        let h = 2 * self.across + self.depth;
        let (ux, uy) = (self.dir[0] as i128, self.dir[1] as i128);
        (
            [
                2 * l2 * self.anchor[0] as i128 + t * ux - h * uy,
                2 * l2 * self.anchor[1] as i128 + t * uy + h * ux,
            ],
            2 * l2,
        )
    }
}

/// Buffers of the rectangle search, kept by the caller so that a run of tests allocates once.
#[derive(Clone, Debug, Default)]
pub struct RectScratch {
    frame: Vec<Frame>,
    intervals: Vec<Frame>,
    heights: Vec<i128>,
}

// The least whole `r` with `r^2 >= v`.
fn ceil_sqrt(v: i128) -> i128 {
    let v = v as u128;
    let r = isqrt(v);
    (if r * r < v { r + 1 } else { r }) as i128
}

// Whether the point `p`, given in doubled frame coordinates, is inside the polygon `q` (frame
// coordinates) by winding count with the half-open rule. A point on the outline is not told
// apart here; the search only asks at positions no edge passes through.
fn inside_doubled(q: &[Frame], p: Frame) -> bool {
    let n = q.len();
    let mut winding = 0i32;
    for i in 0..n {
        let a = (2 * q[i].0, 2 * q[i].1);
        let b = (2 * q[(i + 1) % n].0, 2 * q[(i + 1) % n].1);
        let o = (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
        if a.1 <= p.1 {
            if b.1 > p.1 && o > 0 {
                winding += 1;
            }
        } else if b.1 <= p.1 && o < 0 {
            winding -= 1;
        }
    }
    winding != 0
}

// One search: the leftmost whole `t0` in `tlo ..= thi - wn` at which the rectangle
// `t0 .. t0 + wn` by `h0 .. h0 + dn` lies in the polygon `q` (frame coordinates,
// counter-clockwise), if there is one; with it the last whole start of the same gap, `room`:
// every start in `t0 ..= room` passes too (the room a generated plot is centred in,
// `docs/parcels.md` section 21.3 step 1).
//
// Every polygon edge with a point strictly inside the band `h0 < h < h0 + dn` forbids the open
// interval `(a - wn, b)` of `t0`, where `a .. b` is the extent along `t` of the edge's part in
// the closed band (`a` rounded down, `b` rounded up to whole frame units). Where no interval
// forbids, no edge enters the open rectangle, and the rectangle is inside exactly when its
// centre is. The gap ends at the next interval's open start, or at `thi - wn`: no edge enters
// the open rectangle anywhere in it, so its centre crosses no edge and every start passes.
// `O(n log n)` for `n` vertices: the intervals are sorted once and walked.
fn place(
    q: &[Frame],
    wn: i128,
    dn: i128,
    h0: i128,
    tlo: i128,
    thi: i128,
    intervals: &mut Vec<Frame>,
) -> Option<(i128, i128)> {
    if thi - tlo < wn {
        return None;
    }
    let h1 = h0 + dn;
    let last = thi - wn;
    intervals.clear();
    let n = q.len();
    for i in 0..n {
        let (p, r) = (q[i], q[(i + 1) % n]);
        if p.1.max(r.1) <= h0 || p.1.min(r.1) >= h1 {
            continue;
        }
        let (a, b);
        if p.1 == r.1 {
            a = p.0.min(r.0);
            b = p.0.max(r.0);
        } else {
            let (mut den, mut dt) = (r.1 - p.1, r.0 - p.0);
            if den < 0 {
                den = -den;
                dt = -dt;
            }
            // (rounded down, rounded up) position along t of an edge end, moved along the edge
            // into the closed band when it lies outside it
            let clip = |e: Frame| -> Frame {
                let hh = if e.1 < h0 {
                    h0
                } else if e.1 > h1 {
                    h1
                } else {
                    return (e.0, e.0);
                };
                let num = (hh - p.1) * dt;
                (p.0 + num.div_euclid(den), p.0 - (-num).div_euclid(den))
            };
            let (c1, c2) = (clip(p), clip(r));
            a = c1.0.min(c2.0);
            b = c1.1.max(c2.1);
        }
        if b <= tlo || a - wn >= last {
            continue;
        }
        intervals.push((a - wn, b));
    }
    intervals.sort_unstable();
    let centre = |t0: i128| (2 * t0 + wn, 2 * h0 + dn);
    let mut cur = tlo;
    for &(lo, hi) in intervals.iter() {
        if cur > last {
            return None;
        }
        if lo >= cur {
            if inside_doubled(q, centre(cur)) {
                return Some((cur, lo.min(last)));
            }
            cur = cur.max(hi);
        } else if hi > cur {
            cur = hi;
        }
    }
    (cur <= last && inside_doubled(q, centre(cur))).then_some((cur, last))
}

fn to_frame(polygon: &[Point], anchor: Point, u: Point, out: &mut Vec<Frame>) {
    out.clear();
    for &x in polygon {
        let d = sub(x, anchor);
        out.push((dot(u, d), cross(u, d)));
    }
}

// Which heights a direction is searched at.
#[derive(Clone, Copy)]
enum Heights {
    // On the frame's own line only.
    Line,
    // At every distinct height of the run's vertices that is at least the floor, lowest first.
    RunVertices { floor: i128 },
}

// The searches of one direction `u` from `anchor` for the frontage run that starts at vertex
// `s` and has `len` edges: over the run's own extent along `u`, at the given heights.
#[allow(clippy::too_many_arguments)]
fn search_run(
    polygon: &[Point],
    s: usize,
    len: usize,
    anchor: Point,
    u: Point,
    heights: Heights,
    w: i64,
    d: i64,
    scratch: &mut RectScratch,
) -> Option<(FoundRect, i128)> {
    let l2 = len2(u);
    if l2 == 0 {
        return None;
    }
    let m = polygon.len();
    let wn = ceil_sqrt(w as i128 * w as i128 * l2);
    let dn = ceil_sqrt(d as i128 * d as i128 * l2);
    to_frame(polygon, anchor, u, &mut scratch.frame);
    let q = &scratch.frame;
    let (mut tlo, mut thi) = (i128::MAX, i128::MIN);
    for j in 0..=len {
        let t = q[(s + j) % m].0;
        tlo = tlo.min(t);
        thi = thi.max(t);
    }
    let found = |along: i128, across: i128| FoundRect {
        anchor,
        dir: u,
        along,
        across,
        width: wn,
        depth: dn,
    };
    match heights {
        Heights::Line => place(q, wn, dn, 0, tlo, thi, &mut scratch.intervals)
            .map(|(t0, room)| (found(t0, 0), room)),
        Heights::RunVertices { floor } => {
            let hs = &mut scratch.heights;
            hs.clear();
            for j in 0..=len {
                let h = q[(s + j) % m].1;
                if h >= floor {
                    hs.push(h);
                }
            }
            hs.sort_unstable();
            hs.dedup();
            for &h0 in hs.iter() {
                if let Some((t0, room)) = place(q, wn, dn, h0, tlo, thi, &mut scratch.intervals) {
                    return Some((found(t0, h0), room));
                }
            }
            None
        }
    }
}

// Whether the edge from `ea` along `u` lies on the line of the edge tried before it and runs
// the same way: the same searches would be made again.
fn repeats(prev: Option<(Point, Point)>, ea: Point, u: Point) -> bool {
    prev.is_some_and(|(pa, pu)| cross(pu, u) == 0 && dot(pu, u) > 0 && cross(pu, sub(ea, pa)) == 0)
}

/// The building-rectangle test at the street: whether a rectangle `w` by `d` millimetres (`w`
/// along the street) fits in the counter-clockwise `polygon` with one side along its street
/// frontage, and the first rectangle found.
///
/// `front[i]` says that edge `i` (vertex `i` to vertex `i + 1`) is street frontage. The polygon's
/// area must be at least `w x d`. Then, for each run of consecutive frontage edges, in polygon
/// order:
///
/// - along the run's chord (first vertex to last), one search for each distinct height of the
///   run's vertices, lowest first, over the run's own extent along the chord;
/// - along each run edge that is not parallel to the chord (and does not repeat the line of the
///   edge tried before it), on that edge's line, and for an edge of 5 m or more also at each
///   height of the run's vertices at or above the line.
///
/// A pass is exact: the rectangle returned lies in the polygon. A fit with less than one frame
/// unit of play can be missed.
///
/// `O(n log n)` per search for `n` vertices; a run of `f` edges takes at most `2 f + 1`
/// searches, plus `f` more per edge of 5 m or more. No allocation once `scratch` has grown.
pub fn rect_fit(
    polygon: &[Point],
    front: &[bool],
    w: i64,
    d: i64,
    scratch: &mut RectScratch,
) -> Option<FoundRect> {
    rect_fit_room(polygon, front, w, d, scratch).map(|(found, _)| found)
}

/// [`rect_fit`] with the room the rectangle found stands in: the last whole start `room` along
/// its frame's direction, in frame units, such that the rectangle fits at every whole start in
/// `found.along ..= room` at the same height (the gap of the one search that found it, within the
/// run's extent). The rectangle found is the same as [`rect_fit`]'s, bit for bit.
///
/// A generated plot stands centred in this room (`docs/parcels.md` section 21.3, step 1). The
/// cost of [`rect_fit`].
pub fn rect_fit_room(
    polygon: &[Point],
    front: &[bool],
    w: i64,
    d: i64,
    scratch: &mut RectScratch,
) -> Option<(FoundRect, i128)> {
    let m = polygon.len();
    if m < 3 || front.len() != m || twice_area(polygon) < 2 * w as i128 * d as i128 {
        return None;
    }
    let all = front.iter().all(|&f| f);
    for s in 0..m {
        // a run starts at a frontage edge that follows an edge that is none; a polygon that is
        // frontage all round is one run from vertex 0
        if !front[s] || (!all && front[(s + m - 1) % m]) || (all && s > 0) {
            continue;
        }
        let mut len = 1;
        while len < m && front[(s + len) % m] {
            len += 1;
        }
        let a = polygon[s];
        let chord = sub(polygon[(s + len) % m], a);
        let on_chord = Heights::RunVertices { floor: i128::MIN };
        if let Some(r) = search_run(polygon, s, len, a, chord, on_chord, w, d, scratch) {
            return Some(r);
        }
        let mut prev: Option<(Point, Point)> = None;
        for j in 0..len {
            let (ea, eb) = (polygon[(s + j) % m], polygon[(s + j + 1) % m]);
            let u = sub(eb, ea);
            if len2(u) == 0 || (len2(chord) != 0 && cross(chord, u) == 0 && dot(chord, u) > 0) {
                continue;
            }
            if repeats(prev, ea, u) {
                continue;
            }
            prev = Some((ea, u));
            let heights = if len2(u) >= LONG_EDGE_MM * LONG_EDGE_MM {
                Heights::RunVertices { floor: 0 }
            } else {
                Heights::Line
            };
            if let Some(r) = search_run(polygon, s, len, ea, u, heights, w, d, scratch) {
                return Some(r);
            }
        }
    }
    None
}

/// The building-rectangle test at a dead end: whether a rectangle `w` by `d` millimetres fits
/// in the counter-clockwise `polygon` with one side on the line of any polygon edge of 1 m or
/// more (the land on the rectangle's side of it), over the polygon's whole extent along that
/// edge; and the first rectangle found, in polygon order.
///
/// At most `n` searches of `O(n log n)`. No allocation once `scratch` has grown.
pub fn rect_any(polygon: &[Point], w: i64, d: i64, scratch: &mut RectScratch) -> Option<FoundRect> {
    let m = polygon.len();
    if m < 3 || twice_area(polygon) < 2 * w as i128 * d as i128 {
        return None;
    }
    let mut prev: Option<(Point, Point)> = None;
    for j in 0..m {
        let (ea, eb) = (polygon[j], polygon[(j + 1) % m]);
        let u = sub(eb, ea);
        let l2 = len2(u);
        if l2 < DEAD_END_EDGE_MM * DEAD_END_EDGE_MM {
            continue;
        }
        if repeats(prev, ea, u) {
            continue;
        }
        prev = Some((ea, u));
        let wn = ceil_sqrt(w as i128 * w as i128 * l2);
        let dn = ceil_sqrt(d as i128 * d as i128 * l2);
        to_frame(polygon, ea, u, &mut scratch.frame);
        let q = &scratch.frame;
        let (mut tlo, mut thi) = (i128::MAX, i128::MIN);
        for x in q {
            tlo = tlo.min(x.0);
            thi = thi.max(x.0);
        }
        if let Some((t0, _)) = place(q, wn, dn, 0, tlo, thi, &mut scratch.intervals) {
            return Some(FoundRect {
                anchor: ea,
                dir: u,
                along: t0,
                across: 0,
                width: wn,
                depth: dn,
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rectangle(w: i64, h: i64) -> Vec<Point> {
        vec![[0, 0], [w, 0], [w, h], [0, h]]
    }

    fn fits(polygon: &[Point], front: &[bool], w: i64, d: i64) -> bool {
        rect_fit(polygon, front, w, d, &mut RectScratch::default()).is_some()
    }

    #[test]
    fn a_rectangle_fits_in_itself_and_in_nothing_smaller() {
        let f = [true, false, false, false];
        assert!(fits(&rectangle(14_000, 18_000), &f, 14_000, 18_000));
        assert!(!fits(&rectangle(13_999, 18_000), &f, 14_000, 18_000));
        assert!(!fits(&rectangle(14_000, 17_999), &f, 14_000, 18_000));
        assert!(fits(&rectangle(30_000, 18_000), &f, 14_000, 18_000));
    }

    #[test]
    fn a_thin_l_fails_and_a_roomy_triangle_passes() {
        // an L whose legs are 10 m wide: its surrounding rectangle is 40 x 40 m, no 14 x 18 fits
        let l: Vec<Point> = vec![
            [0, 0],
            [40_000, 0],
            [40_000, 10_000],
            [10_000, 10_000],
            [10_000, 40_000],
            [0, 40_000],
        ];
        let f = [true, false, false, false, false, false];
        assert!(!fits(&l, &f, 14_000, 18_000));
        // a triangle 60 m at the street and 60 m deep
        let t: Vec<Point> = vec![[0, 0], [60_000, 0], [30_000, 60_000]];
        assert!(fits(&t, &[true, false, false], 14_000, 18_000));
        // a triangle 20 m at the street and 30 m deep: at 18 m it is 8 m wide
        let t: Vec<Point> = vec![[0, 0], [20_000, 0], [10_000, 30_000]];
        assert!(!fits(&t, &[true, false, false], 14_000, 18_000));
    }

    #[test]
    fn the_frontage_must_carry_the_rectangle_except_at_a_dead_end() {
        // a flag: 6 m of street, the room behind; fits anywhere, not at the street
        let p: Vec<Point> = vec![
            [0, 0],
            [6_000, 0],
            [6_000, 20_000],
            [30_000, 20_000],
            [30_000, 50_000],
            [0, 50_000],
        ];
        let f = [true, false, false, false, false, false];
        assert!(!fits(&p, &f, 14_000, 18_000));
        assert!(rect_any(&p, 14_000, 18_000, &mut RectScratch::default()).is_some());
    }

    #[test]
    fn a_turned_frame_is_exact_to_the_millimetre() {
        // a 20 x 20 m square turned by 3-4-5
        let p: Vec<Point> = vec![[0, 0], [16_000, 12_000], [4_000, 28_000], [-12_000, 16_000]];
        let f = [true, false, false, false];
        assert!(fits(&p, &f, 14_000, 18_000));
        assert!(fits(&p, &f, 20_000, 20_000));
        assert!(!fits(&p, &f, 20_001, 20_000));
    }

    #[test]
    fn the_found_rectangle_says_where_it_stands() {
        // a 30 x 40 m parcel with a 10 x 10 m notch at the street's start: the rectangle
        // starts behind the notch
        let p: Vec<Point> = vec![
            [0, 0],
            [30_000, 0],
            [30_000, 40_000],
            [0, 40_000],
            [0, 10_000],
            [-5_000, 10_000],
            [-5_000, 0],
        ];
        let mut front = vec![false; p.len()];
        front[0] = true;
        front[6] = true;
        let r = rect_fit(&p, &front, 14_000, 18_000, &mut RectScratch::default()).unwrap();
        // the run is edge 6 then edge 0, from (-5 m, 0) to (30 m, 0): 35 m of chord
        assert_eq!(r.anchor, [-5_000, 0]);
        assert_eq!(r.dir, [35_000, 0]);
        assert_eq!((r.width, r.depth), (14_000 * 35_000, 18_000 * 35_000));
        // leftmost place on the street line: the notch is only 10 m deep, so the rectangle
        // starts where the full depth does, at x = 0
        assert_eq!((r.along, r.across), (5_000 * 35_000, 0));
        let (num, den) = r.centre();
        assert_eq!([num[0] / den, num[1] / den], [7_000, 9_000]);
    }
}
