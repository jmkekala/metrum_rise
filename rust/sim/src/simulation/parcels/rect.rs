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

use super::geom::{cross, dot, isqrt, len2, round_len, sub, twice_area};
use super::hash::point_key;
use super::types::Point;

// A point in a frame: (along, across).
type Frame = (i128, i128);

// A run edge of 5 m or more also carries the rectangle set back to the level of any vertex of
// its run (a rounded corner rises in front of it).
const LONG_EDGE_MM: i128 = 5_000;
// At a dead end the rectangle may stand on the line of any polygon edge of 1 m or more.
const DEAD_END_EDGE_MM: i128 = 1_000;
// A generated plot stands along one street (round P13u): a frontage run's chord is its frame
// only while every edge of the run runs with the chord within the angle whose tangent is
// `1 / STRAIGHT_RUN`, `dot > 0` and `STRAIGHT_RUN |cross| <= dot` (26.57 degrees). Such a run
// turns at most 53.13 degrees end to end, so a circular one sags off its chord by at most
// `tan(13.28 deg) / 2 = 0.118` of the chord; a run that holds a street corner of more than
// 53.13 degrees always turns.
const STRAIGHT_RUN: i128 = 2;

/// Which of the two tests at the street a building rectangle is tried with: the one its
/// placement uses (`docs/parcels.md` section 10.1, round NP2), so a plot picked for a building
/// is one it can stand on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RectRule {
    /// [`rect_fit`]: the split's test and an authored site's placement.
    #[default]
    Street,
    /// [`rect_fit_room`]: a generated plot's placement, along one street.
    OneStreet,
}

impl RectRule {
    /// Whether a rectangle `w` by `d` millimetres fits `polygon` at its frontage `front` by
    /// this rule. The cost of the one fit.
    pub fn fits(
        self,
        polygon: &[Point],
        front: &[bool],
        w: i64,
        d: i64,
        scratch: &mut RectScratch,
    ) -> bool {
        let frames = match self {
            RectRule::Street => Frames::Run,
            RectRule::OneStreet => Frames::OneStreet,
        };
        fit_at_street(polygon, front, (w, d), frames, &mut every, scratch).is_some()
    }
}

// Which frames a frontage run offers (`docs/parcels.md` section 6).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Frames {
    // Section 6 as the split and the authored sites read it: the run's chord, then its edges.
    Run,
    // A generated plot (round P13u): as `Run` for a run that does not turn; for a run that
    // turns, its edges of `LONG_EDGE_MM` or more alone, never its chord nor a curb return's
    // chords.
    OneStreet,
}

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

#[cfg(any(test, feature = "test-support"))]
impl RectScratch {
    // Each buffer's address and capacity, for the tests that show a run of fits allocates
    // nothing once the buffers have grown.
    pub fn buffer_marks(&self, out: &mut Vec<(usize, usize)>) {
        for (p, c) in [
            (self.frame.as_ptr() as usize, self.frame.capacity()),
            (self.intervals.as_ptr() as usize, self.intervals.capacity()),
            (self.heights.as_ptr() as usize, self.heights.capacity()),
        ] {
            out.push((p, c));
        }
    }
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

/// The whole start along `rect`'s frame in `lo ..= hi` nearest to `rect.along` at which `rect`
/// (its size, its frame and its height kept) lies in the counter-clockwise `polygon`, given in
/// the frame of `rect.anchor`'s coordinates; the lower of two starts equally near; `None` when
/// it stands at none. A level change's place (`docs/parcels.md` section 21.2, path 4).
///
/// The gaps of `place` are walked from `lo` up and `rect.along` is clamped to each, so the
/// answer is exact; the walk ends at the first gap that reaches `rect.along`.
/// `O(g n log n)` for `n` vertices and the `g` gaps up to there (one on a parcel without a
/// notch in the band); no allocation once `scratch` has grown.
pub fn rect_start_nearest(
    polygon: &[Point],
    rect: &FoundRect,
    (lo, hi): (i128, i128),
    scratch: &mut RectScratch,
) -> Option<i128> {
    to_frame(polygon, rect.anchor, rect.dir, &mut scratch.frame);
    let (width, depth, across) = (rect.width, rect.depth, rect.across);
    let mut best: Option<i128> = None;
    let mut from = lo;
    while let Some((first, last)) = place(
        &scratch.frame,
        width,
        depth,
        across,
        from,
        hi + width,
        &mut scratch.intervals,
    ) {
        let start = rect.along.clamp(first, last);
        let away = |t: i128| (t - rect.along).abs();
        if best.is_none_or(|kept| away(start) < away(kept)) {
            best = Some(start);
        }
        if last >= rect.along {
            break;
        }
        from = last + 1;
    }
    best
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
// `s` and has `len` edges: over the run's own extent along `u`, at the given heights. Each
// place found (the leftmost start of a height and its room) is offered to `accept`; a place it
// refuses passes the search on to the next height (round P77-L1).
#[allow(clippy::too_many_arguments)]
fn search_run<A: FnMut(&FoundRect, i128) -> bool>(
    polygon: &[Point],
    s: usize,
    len: usize,
    anchor: Point,
    u: Point,
    heights: Heights,
    (w, d): (i64, i64),
    accept: &mut A,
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
    let (es, elen) = (s, len);
    for j in 0..=elen {
        let t = q[(es + j) % m].0;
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
            .map(|(t0, room)| (found(t0, 0), room))
            .filter(|(rect, room)| accept(rect, *room)),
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
                    let rect = found(t0, h0);
                    if accept(&rect, room) {
                        return Some((rect, room));
                    }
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
    fit_at_street(polygon, front, (w, d), Frames::Run, &mut every, scratch).map(|(found, _)| found)
}

/// The generated plots' fit (`docs/parcels.md` section 21.3, step 1; round P13u: a plot stands
/// along one street): [`rect_fit`]'s searches, except that a frontage run that *turns* (some
/// edge of it does not run with its chord within 26.57 degrees, `dot > 0` and
/// `2 |cross| <= dot`) offers neither its chord nor its edges under 5 m as a frame, only its
/// edges of 5 m or more, each searched as [`rect_fit`] searches it. A run that goes round a
/// street corner is two streets, not one curved one; a curb return's chords are never a frame.
/// On a run that does not turn the rectangle found is [`rect_fit`]'s, bit for bit.
///
/// With it the room the rectangle found stands in: the last whole start `room` along its
/// frame's direction, in frame units, such that the rectangle fits at every whole start in
/// `found.along ..= room` at the same height (the gap of the one search that found it, within
/// the run's extent). A generated plot stands centred in this room.
///
/// The cost of [`rect_fit`] and `O(f)` for the turn test of a run of `f` edges; no allocation
/// once `scratch` has grown.
pub fn rect_fit_room(
    polygon: &[Point],
    front: &[bool],
    w: i64,
    d: i64,
    scratch: &mut RectScratch,
) -> Option<(FoundRect, i128)> {
    fit_at_street(polygon, front, (w, d), Frames::OneStreet, &mut every, scratch)
}

/// The building-rectangle test of a parcel on a turning circle's rim
/// ([`ParcelKind::Rim`](super::types::ParcelKind), `ROAD-149`), in place of [`rect_fit`] and of
/// [`rect_fit_room`]. Its frontage is the arc of one disc without a street corner, so the chord is
/// the frame however far the run turns, and the only one. The rectangle's street side lies at the
/// height of the run's highest vertex, across the middle of the chord, and may be wider than the
/// front: the parcel widens behind it between radial side lines. With the rectangle comes its room,
/// as [`rect_fit_room`] has it. `O(n log n)` a run, no allocation once `scratch` has grown.
pub fn rect_fit_rim(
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
    runs(polygon, front).find_map(|(s, len)| {
        let anchor = polygon[s];
        let dir = sub(polygon[(s + len) % m], anchor);
        let l2 = len2(dir);
        if l2 == 0 {
            return None;
        }
        let width = ceil_sqrt(w as i128 * w as i128 * l2);
        let depth = ceil_sqrt(d as i128 * d as i128 * l2);
        to_frame(polygon, anchor, dir, &mut scratch.frame);
        let across = (0..=len).map(|j| scratch.frame[(s + j) % m].1).max()?;
        // the chord runs from 0 to its squared length in frame units
        let (lo, hi) = (l2 / 2 - width, l2 / 2 + width);
        place(&scratch.frame, width, depth, across, lo, hi, &mut scratch.intervals).map(
            |(along, room)| {
                let found = FoundRect {
                    anchor,
                    dir,
                    along,
                    across,
                    width,
                    depth,
                };
                (found, room)
            },
        )
    })
}

// Whether some edge of the run of `len` edges from vertex `s` does not run with the run's
// `chord` within the angle of `STRAIGHT_RUN`: whether the run *turns* (round P13u). `O(len)`.
pub(super) fn run_turns(polygon: &[Point], s: usize, len: usize, chord: Point) -> bool {
    let m = polygon.len();
    (0..len).any(|j| {
        let e = sub(polygon[(s + j + 1) % m], polygon[(s + j) % m]);
        let (k, c) = (dot(chord, e), cross(chord, e));
        k <= 0 || STRAIGHT_RUN * c.abs() > k
    })
}

/// [`rect_fit`] as a placement searches it (`docs/parcels.md` section 18.1, round BG2): the
/// same searches, but the frontage runs are tried **longest first** instead of in polygon
/// order. A run's length is the sum of its edges' lengths, each rounded to the nearest
/// millimetre (`check::frontage_length`'s); on an exact tie the run whose first vertex (where it
/// leaves an edge that is no frontage) has the lower [`point_key`] goes first, so the order
/// depends neither on where the polygon starts nor on the compass. A run that does not hold the
/// rectangle passes it to the next, so the first run that holds it still decides. A polygon
/// with one run, or frontage all round, gives [`rect_fit`]'s rectangle bit for bit; whether a
/// rectangle fits never depends on the order. Placement reads the frontage of a free parcel
/// against the block its own cut was given, so every run is curb its cut zones and a corner
/// parcel zoned on both streets faces its longer frontage.
///
/// [`rect_fit`]'s cost and `O(r m)` to rank the polygon's `r` runs over its `m` edges; no
/// allocation once `scratch` has grown.
pub fn rect_fit_longest(
    polygon: &[Point],
    front: &[bool],
    w: i64,
    d: i64,
    scratch: &mut RectScratch,
) -> Option<FoundRect> {
    fit_longest_first(polygon, front, (w, d), Frames::Run, &mut every, scratch)
        .map(|(found, _)| found)
}

/// [`rect_fit_room`] with its frontage runs tried longest first, as [`rect_fit_longest`] tries
/// them: the generated plots' and the landing lot's fit (round BG2). Its cost and `O(r m)`.
pub fn rect_fit_room_longest(
    polygon: &[Point],
    front: &[bool],
    w: i64,
    d: i64,
    scratch: &mut RectScratch,
) -> Option<(FoundRect, i128)> {
    fit_longest_first(polygon, front, (w, d), Frames::OneStreet, &mut every, scratch)
}

/// [`rect_fit_room_longest`] with a test of the place: every place the searches find, in their
/// own order (the runs longest first, then each run's frames and heights, as
/// [`rect_fit_room_longest`] makes them), is offered to `accept` with its room, and the first
/// it takes is returned; a place it refuses passes the search on as a miss would (the pose's
/// next place, `docs/parcels.md` section 21.3 step 1, `PARCEL-77`). `None` when it takes none.
/// With an `accept` that takes every place this is [`rect_fit_room_longest`], bit for bit.
///
/// One pass: [`rect_fit_room_longest`]'s searches at most, each place offered once, plus
/// `accept`'s cost per place found; no allocation once `scratch` has grown.
pub fn rect_fit_room_longest_where(
    polygon: &[Point],
    front: &[bool],
    (w, d): (i64, i64),
    mut accept: impl FnMut(&FoundRect, i128) -> bool,
    scratch: &mut RectScratch,
) -> Option<(FoundRect, i128)> {
    fit_longest_first(polygon, front, (w, d), Frames::OneStreet, &mut accept, scratch)
}

// The test of a place that takes every place: the plain fits' first place found.
fn every(_: &FoundRect, _: i128) -> bool {
    true
}

// The frontage runs of `polygon` by `front`, in polygon order, as (first vertex, edges): a run
// starts at a frontage edge that follows an edge that is none; a polygon that is frontage all
// round is one run from vertex 0. `O(m)` for the polygon's `m` edges.
fn runs(polygon: &[Point], front: &[bool]) -> impl Iterator<Item = (usize, usize)> {
    let m = polygon.len();
    let all = front.iter().all(|&f| f);
    (0..m)
        .filter(move |&s| front[s] && !(!all && front[(s + m - 1) % m]) && !(all && s > 0))
        .map(move |s| {
            let mut len = 1;
            while len < m && front[(s + len) % m] {
                len += 1;
            }
            (s, len)
        })
}

// The searches at the street of section 6, with the frames `frames` allows.
fn fit_at_street<A: FnMut(&FoundRect, i128) -> bool>(
    polygon: &[Point],
    front: &[bool],
    (w, d): (i64, i64),
    frames: Frames,
    accept: &mut A,
    scratch: &mut RectScratch,
) -> Option<(FoundRect, i128)> {
    let m = polygon.len();
    if m < 3 || front.len() != m || twice_area(polygon) < 2 * w as i128 * d as i128 {
        return None;
    }
    for (s, len) in runs(polygon, front) {
        if let Some(r) = fit_run(polygon, s, len, (w, d), frames, accept, scratch) {
            return Some(r);
        }
    }
    None
}

// [`fit_at_street`] with the runs ranked longest first, ties by the lower `point_key` of the
// run's first vertex, then by that vertex's index (only for two runs whose keys collide).
// The `r` runs are ranked by `r` passes over them, each taking the least rank above the last
// tried: `O(r m)`, no allocation. A place `accept` refuses passes the search on (round P77-L1).
fn fit_longest_first<A: FnMut(&FoundRect, i128) -> bool>(
    polygon: &[Point],
    front: &[bool],
    (w, d): (i64, i64),
    frames: Frames,
    accept: &mut A,
    scratch: &mut RectScratch,
) -> Option<(FoundRect, i128)> {
    let m = polygon.len();
    if m < 3 || front.len() != m || twice_area(polygon) < 2 * w as i128 * d as i128 {
        return None;
    }
    // the rank of a run: its length negated, so the longest is least, then its key and vertex
    let rank = |(s, len): (usize, usize)| {
        let length: i64 = (0..len)
            .map(|j| round_len(len2(sub(polygon[(s + j + 1) % m], polygon[(s + j) % m]))))
            .sum();
        ((-length, point_key(polygon[s]), s), len)
    };
    let mut last = None;
    loop {
        let next = (runs(polygon, front).map(rank))
            .filter(|&(k, _)| last.is_none_or(|l| k > l))
            .min_by_key(|&(k, _)| k);
        let (k, len) = next?;
        if let Some(r) = fit_run(polygon, k.2, len, (w, d), frames, accept, scratch) {
            return Some(r);
        }
        last = Some(k);
    }
}

// The searches of section 6 on the one frontage run of `len` edges from vertex `s`: its chord,
// then its edges, with the frames `frames` allows; the first place `accept` takes.
fn fit_run<A: FnMut(&FoundRect, i128) -> bool>(
    polygon: &[Point],
    s: usize,
    len: usize,
    (w, d): (i64, i64),
    frames: Frames,
    accept: &mut A,
    scratch: &mut RectScratch,
) -> Option<(FoundRect, i128)> {
    let m = polygon.len();
    let a = polygon[s];
    let chord = sub(polygon[(s + len) % m], a);
    // a run that turns offers only its long edges (`Frames::OneStreet`); a polygon that is
    // frontage all round has no chord and is searched as before
    let one_street =
        frames == Frames::OneStreet && len2(chord) != 0 && run_turns(polygon, s, len, chord);
    if !one_street {
        let on_chord = Heights::RunVertices { floor: i128::MIN };
        if let Some(r) = search_run(polygon, s, len, a, chord, on_chord, (w, d), accept, scratch) {
            return Some(r);
        }
    }
    let mut prev: Option<(Point, Point)> = None;
    for j in 0..len {
        let (ea, eb) = (polygon[(s + j) % m], polygon[(s + j + 1) % m]);
        let u = sub(eb, ea);
        if len2(u) == 0
            || (one_street && len2(u) < LONG_EDGE_MM * LONG_EDGE_MM)
            || (!one_street && len2(chord) != 0 && cross(chord, u) == 0 && dot(chord, u) > 0)
        {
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
        let found = search_run(polygon, s, len, ea, u, heights, (w, d), accept, scratch);
        if let Some(r) = found {
            return Some(r);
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

/// The depth's room of a rectangle found in `polygon` (`docs/parcels.md` section 21.3, round
/// P13s): the greatest depth, in whole millimetres, at which a rectangle of `rect`'s width still
/// lies in the polygon at `rect`'s start (`along`, `across`, its street side kept), so how far
/// back the rectangle may grow at its place. `rect` must lie in the polygon, as
/// [`rect_fit`] found it; the answer is then at least its own depth in millimetres.
///
/// Exact, no search. In the rectangle's frame (`t` along, `h` across, frame units) a rectangle
/// `t0 ..= t1` by `h0 ..= h0 + dn` that holds an inside point lies in a simple polygon exactly
/// when no polygon edge has a point strictly inside it (its open inside is connected and crosses
/// no edge, so its closure is in the closed polygon). Growing `dn` from the found depth, the
/// first edge met is the one whose part over the open slab `t0 < t < t1` reaches lowest above
/// `h0`: over each edge's part within the slab's closure (`h` linear in `t` there; an edge along
/// `t = const` inside the slab by its ends) the least height above `h0`, a fraction, rounded
/// down. The least of those over all edges is the room in frame units `rn`; the depth in
/// millimetres is the greatest `D` with `ceil(D |dir|) <= rn`, `isqrt(rn^2 / |dir|^2)`, so the
/// rectangle a need of depth `D` gives in this frame ([`FoundRect::depth`]'s rounding) holds.
///
/// `O(n)` for the polygon's `n` vertices, no allocation; numbers as [`rect_fit`]'s.
pub fn rect_depth_room(polygon: &[Point], rect: &FoundRect) -> i64 {
    let (u, n) = (rect.dir, polygon.len());
    let frame = |x: Point| -> Frame {
        let d = sub(x, rect.anchor);
        (dot(u, d), cross(u, d))
    };
    let (t0, t1, h0) = (rect.along, rect.along + rect.width, rect.across);
    let mut room = i128::MAX;
    for i in 0..n {
        let (p, r) = (frame(polygon[i]), frame(polygon[(i + 1) % n]));
        // the edge's least and greatest height over its part in the closed slab, as fractions
        // (numerator, positive denominator)
        let (low, high): ((i128, i128), (i128, i128)) = if p.0 == r.0 {
            if p.0 <= t0 || p.0 >= t1 {
                continue;
            }
            ((p.1.min(r.1), 1), (p.1.max(r.1), 1))
        } else {
            let (lo, hi) = (t0.max(p.0.min(r.0)), t1.min(p.0.max(r.0)));
            if lo >= hi {
                continue;
            }
            // h(t) = p.h + (t - p.t) (r.h - p.h) / (r.t - p.t), over a positive denominator
            let (mut den, mut dh) = (r.0 - p.0, r.1 - p.1);
            if den < 0 {
                (den, dh) = (-den, -dh);
            }
            let at = |t: i128| (p.1 * den + (t - p.0) * dh, den);
            let (a, b) = (at(lo), at(hi));
            if a.0 <= b.0 { (a, b) } else { (b, a) }
        };
        // nothing of the edge above the street side over the slab
        if high.0 <= h0 * high.1 {
            continue;
        }
        // the least height above `h0`, rounded down: `h0` itself when the edge reaches below it
        let least = if low.0 <= h0 * low.1 {
            h0
        } else {
            low.0.div_euclid(low.1)
        };
        room = room.min(least - h0);
    }
    debug_assert!(room >= rect.depth, "the rectangle lies in its polygon");
    let room = room.max(rect.depth);
    let l2 = len2(u);
    // the greatest D with D^2 l2 <= room^2: floor(sqrt(floor(room^2 / l2)))
    let depth = isqrt((room * room / l2) as u128);
    i64::try_from(depth).unwrap_or(i64::MAX)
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

    // The rectangle `rect` grown to `depth` millimetres in its frame (the need's rounding).
    fn deeper(rect: &FoundRect, depth: i64) -> FoundRect {
        FoundRect {
            depth: ceil_sqrt(i128::from(depth) * i128::from(depth) * len2(rect.dir)),
            ..*rect
        }
    }

    // Whether the rectangle lies in the polygon by the exact test of `geom::inside_land`, in
    // the frame's coordinates.
    fn inside(polygon: &[Point], rect: &FoundRect) -> bool {
        let land: Vec<Point> = polygon
            .iter()
            .map(|&x| {
                let d = sub(x, rect.anchor);
                [dot(rect.dir, d) as i64, cross(rect.dir, d) as i64]
            })
            .collect();
        let (t0, h0) = (rect.along as i64, rect.across as i64);
        let (t1, h1) = (t0 + rect.width as i64, h0 + rect.depth as i64);
        super::super::geom::inside_land(&land, &[[t0, h0], [t1, h0], [t1, h1], [t0, h1]])
    }

    /// Round P13s, the depth's room: by coordinates, on a plain parcel, under a slanted rear
    /// line, a notch over one end of the rectangle, a point reaching down between its ends and a
    /// turned frame; each room the greatest depth the exact test passes, one millimetre more
    /// refused.
    #[test]
    fn the_depth_room_is_the_greatest_depth_that_still_lies_in_the_parcel() {
        let mut scratch = RectScratch::default();
        let cases: [(&str, Vec<Point>, i64); 5] = [
            ("plain", rectangle(20_000, 40_000), 40_000),
            // the rear line falls from 40 m at x = 0 to 30 m at x = 20 m: under the rectangle's
            // right end at x = 14 m it stands at 33 m
            ("slanted rear", vec![[0, 0], [20_000, 0], [20_000, 30_000], [0, 40_000]], 33_000),
            // a notch from the right side over x in 10 .. 20 m down to y = 25 m
            (
                "notch",
                vec![
                    [0, 0],
                    [20_000, 0],
                    [20_000, 25_000],
                    [10_000, 25_000],
                    [10_000, 40_000],
                    [0, 40_000],
                ],
                25_000,
            ),
            // a spike of the rear line down to y = 31 m at x = 7 m
            (
                "spike",
                vec![[0, 0], [20_000, 0], [20_000, 40_000], [7_000, 31_000], [0, 40_000]],
                31_000,
            ),
            // a wedge cut from the rear down to a vertex at y = 28 m exactly on the rectangle's
            // side line x = 14 m: touching the side is no hindrance, the rear line is
            (
                "touching",
                vec![
                    [0, 0],
                    [20_000, 0],
                    [20_000, 40_000],
                    [14_000, 28_000],
                    [14_000, 40_000],
                    [0, 40_000],
                ],
                40_000,
            ),
        ];
        for (name, polygon, want) in cases {
            let front = (0..polygon.len()).map(|i| i == 0).collect::<Vec<_>>();
            let r = rect_fit(&polygon, &front, 14_000, 18_000, &mut scratch).unwrap();
            let room = rect_depth_room(&polygon, &r);
            assert_eq!(room, want, "{name}");
            assert!(inside(&polygon, &deeper(&r, room)), "{name}");
            assert!(!inside(&polygon, &deeper(&r, room + 1)), "{name}");
        }
        // a turned frame: the 20 x 30 m rectangle turned by 3-4-5; the room, rounded down to
        // the millimetre, passes and one more does not
        let p: Vec<Point> = vec![[0, 0], [16_000, 12_000], [-2_000, 36_000], [-18_000, 24_000]];
        let r = rect_fit(&p, &[true, false, false, false], 14_000, 18_000, &mut scratch).unwrap();
        let room = rect_depth_room(&p, &r);
        assert_eq!(room, 30_000);
        assert!(inside(&p, &deeper(&r, room)));
        assert!(!inside(&p, &deeper(&r, room + 1)));
    }

    // A corner parcel `w` along x by `h` along y with a 1.5 m chamfer at the origin (a curb
    // return, no frontage) between its two frontage runs, the x run (`w - 1.5` m) and the y run
    // (`h - 1.5` m, running towards the corner), turned by `quarter` quarter turns about the
    // origin and started at vertex `start` (round BG2).
    fn corner(w: i64, h: i64, quarter: usize, start: usize) -> (Vec<Point>, Vec<bool>) {
        let base = [[1_500, 0], [w, 0], [w, h], [0, h], [0, 1_500]];
        let front = [true, false, false, true, false];
        let turn = |p: Point| (0..quarter).fold(p, |[x, y], _| [-y, x]);
        (
            (0..5).map(|i| turn(base[(start + i) % 5])).collect(),
            (0..5).map(|i| front[(start + i) % 5]).collect(),
        )
    }

    fn turned(p: Point, quarter: usize) -> Point {
        (0..quarter).fold(p, |[x, y], _| [-y, x])
    }

    // Whether `dir` runs the way of `street`.
    fn along(dir: Point, street: Point) -> bool {
        cross(dir, street) == 0 && dot(dir, street) > 0
    }

    // The placement's order (round BG2): the longer run holds the rectangle, so it is the
    // front, from every start and at every quarter turn, for both fits; the polygon order faces
    // the x run from start 0 and the y run from start 3.
    #[test]
    fn a_corner_faces_its_longer_run_from_every_start() {
        let mut scratch = RectScratch::default();
        for (w, h, long) in [(40_000, 50_000, [0, -1]), (50_000, 40_000, [1, 0])] {
            for quarter in 0..4 {
                let mut first = None;
                for start in 0..5 {
                    let (p, f) = corner(w, h, quarter, start);
                    let r = rect_fit_longest(&p, &f, 20_000, 30_000, &mut scratch).unwrap();
                    assert!(along(r.dir, turned(long, quarter)), "{w} {quarter} {start}");
                    let (room, _) =
                        rect_fit_room_longest(&p, &f, 20_000, 30_000, &mut scratch).unwrap();
                    assert_eq!(room, r);
                    assert_eq!(*first.get_or_insert(r), r, "{w} {quarter} {start}");
                }
            }
        }
        let polygon_order = |start| {
            let (p, f) = corner(40_000, 50_000, 0, start);
            rect_fit(&p, &f, 20_000, 30_000, &mut RectScratch::default())
                .unwrap()
                .dir
        };
        assert!(along(polygon_order(0), [1, 0]));
        assert!(along(polygon_order(3), [0, -1]));
    }

    // The first run that holds it still decides: on a 60 x 25 m corner a 20 x 40 m rectangle
    // stands on the 23.5 m y run, as the 58.5 m x run is too shallow for it.
    #[test]
    fn a_corner_faces_its_shorter_run_when_only_that_holds_it() {
        let mut scratch = RectScratch::default();
        for quarter in 0..4 {
            for start in 0..5 {
                let (p, f) = corner(60_000, 25_000, quarter, start);
                let r = rect_fit_longest(&p, &f, 20_000, 40_000, &mut scratch).unwrap();
                assert!(along(r.dir, turned([0, -1], quarter)), "{quarter} {start}");
            }
        }
    }

    // On an exact tie the run whose first vertex has the lower `point_key` is the front, from
    // every start: the rule names no compass direction and no polygon start.
    #[test]
    fn a_corner_s_tie_goes_to_the_lower_key_of_a_run_s_first_vertex() {
        let mut scratch = RectScratch::default();
        for quarter in 0..4 {
            let (x0, y0) = (turned([1_500, 0], quarter), turned([0, 40_000], quarter));
            let want = if point_key(x0) < point_key(y0) {
                turned([1, 0], quarter)
            } else {
                turned([0, -1], quarter)
            };
            for start in 0..5 {
                let (p, f) = corner(40_000, 40_000, quarter, start);
                let r = rect_fit_longest(&p, &f, 20_000, 30_000, &mut scratch).unwrap();
                assert!(along(r.dir, want), "{quarter} {start}");
            }
        }
    }

    // A polygon with one frontage run, or frontage all round, gives `rect_fit`'s rectangle bit
    // for bit; a polygon with no frontage none.
    #[test]
    fn one_run_is_searched_as_the_polygon_order_searches_it() {
        let mut scratch = RectScratch::default();
        for start in 0..5 {
            let (p, mut f) = corner(40_000, 50_000, 1, start);
            f[(8 - start) % 5] = false;
            let one = rect_fit(&p, &f, 20_000, 30_000, &mut scratch);
            assert!(one.is_some());
            assert_eq!(rect_fit_longest(&p, &f, 20_000, 30_000, &mut scratch), one);
            let all = vec![true; 5];
            let whole = rect_fit(&p, &all, 20_000, 30_000, &mut scratch);
            assert_eq!(
                rect_fit_longest(&p, &all, 20_000, 30_000, &mut scratch),
                whole
            );
            let none = vec![false; 5];
            assert_eq!(
                rect_fit_longest(&p, &none, 20_000, 30_000, &mut scratch),
                None
            );
        }
    }
}
