// SPDX-License-Identifier: GPL-3.0-or-later

//! The overlay's crossings, split ahead of the library (`docs/parcels.md` section 20.14).
//!
//! The library's list solver splits every pair of segments at its crossing, rounded to the
//! lattice, and passes over all segments again for as long as one crossing was rounded. Two
//! edges that leave a rounded crossing together can cross again 2 mm further at each pass, like a
//! zip: one such pair made it look through 10,000 settled segments 4,401 times (`PARCEL-106`).
//! Here the same passes are made with the same rounding, and a pass after the first tests only
//! the pairs with a segment the pass before it made: two segments that met and stayed whole leave
//! each other whole again. What is left is the library's own set of segments, given to it as
//! closed contours along them: its one pass over them finds nothing to split, and its answer is
//! the one it gives for the contours as they were.

use super::Contours;
use i_overlay::i_float::int::point::IntPoint;

// A segment in the library's writing: `a < b` by x, then y.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Segment {
    a: IntPoint,
    b: IntPoint,
}

// A segment of the present pass. `winding`: how many contours run along it from `a` to `b` less
// those that run back, of the subject and of the clip; both 0 for one that is gone. `fresh`:
// made by the pass before (every one in the first).
#[derive(Clone, Copy)]
struct Live {
    segment: Segment,
    winding: [i32; 2],
    fresh: bool,
}

impl Live {
    fn new(p: IntPoint, q: IntPoint, winding: [i32; 2]) -> Live {
        let (segment, winding) = if p < q {
            (Segment { a: p, b: q }, winding)
        } else {
            (Segment { a: q, b: p }, winding.map(|w| -w))
        };
        Live {
            segment,
            winding,
            fresh: true,
        }
    }

    fn stands(&self) -> bool {
        self.winding != [0, 0]
    }
}

// A split of the live segment at `index`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Mark {
    index: u32,
    point: IntPoint,
}

// How crowded contours must be for the split to pay ([`crowded`]).
const CROWDED: i128 = 1_000;
// Contours of fewer points than this are never crowded: a box of like sides holds at most
// `4 n^2` of what [`CROWDED`] asks for.
const FEW: usize = 16;

/// Whether the contours cross so often that their crossings are split ahead of the library: the
/// square of their length over the area of their box is at least [`CROWDED`]. Strewn segments
/// cross in proportion to it, about once for each 5. This choice changes no result, only which of
/// the two makes the passes. Under it the library's are over so few segments (2,808 at most on
/// the test blocks, in 16 passes at most) that a second splitter costs more than it saves. `O(n)`.
pub(super) fn crowded(contours: &Contours) -> bool {
    if contours.points.len() < FEW {
        return false;
    }
    let (mut low, mut high) = ([i64::MAX; 2], [i64::MIN; 2]);
    let mut length = 0;
    for (contour, _) in contours.iter() {
        let Some(&last) = contour.last() else { continue };
        let mut before = last;
        for &p in contour {
            let d = vector(before, p);
            length += d[0].abs() + d[1].abs();
            let at = [i64::from(p.x), i64::from(p.y)];
            low = [0, 1].map(|k| low[k].min(at[k]));
            high = [0, 1].map(|k| high[k].max(at[k]));
            before = p;
        }
    }
    let area = i128::from(high[0] - low[0] + 1) * i128::from(high[1] - low[1] + 1);
    length > 0 && i128::from(length) * i128::from(length) >= CROWDED * area
}

/// The contours of one overlay split at each other's crossings as the library splits them, as
/// other contours along the same lines. `None` when no pair crosses: the contours stand as they
/// are.
///
/// `n` edges that end as `m` segments after `p` passes: `O(n log n)` and the pairs that meet in
/// x for the first pass; then per pass `O(m)` steps through the settled segments, and the pairs
/// one of whose two is new; `O(m log m)` for the contours.
pub(in crate::simulation::parcels::blocks) fn split_ahead(contours: &Contours) -> Option<Contours> {
    let mut fresh: Vec<Live> = Vec::with_capacity(contours.points.len());
    for (contour, clip) in contours.iter() {
        let winding = if clip { [0, 1] } else { [1, 0] };
        edges_of(contour, |p, q| fresh.push(Live::new(p, q, winding)));
    }
    // ascending by segment
    let mut live: Vec<Live> = Vec::new();
    let mut marks: Vec<Mark> = Vec::new();
    settle(&mut live, &mut fresh);
    let mut any = false;
    loop {
        marks.clear();
        let rounded = pairs(&live, &mut marks);
        if marks.is_empty() {
            break;
        }
        any = true;
        marks.sort_unstable();
        marks.dedup();
        live.iter_mut().for_each(|l| l.fresh = false);
        fresh.clear();
        for group in marks.chunk_by_mut(|x, y| x.index == y.index) {
            split(&mut live[group[0].index as usize], group, &mut fresh);
        }
        settle(&mut live, &mut fresh);
        if !rounded || live.len() < 2 {
            break;
        }
    }
    any.then(|| along(&live))
}

// The edges the library reads of a closed contour, in order, given to `edge`: a repeated point
// is left out, and so is the point of a spike, where the contour turns back along its own line.
// A copy of the library's reading with collinear points kept, its start included. `O(v)`.
fn edges_of(contour: &[IntPoint], mut edge: impl FnMut(IntPoint, IntPoint)) {
    let mut points = contour.iter().copied();
    let Some(mut p0) = points.next() else { return };
    let Some(mut p1) = points.find(|&p| p != p0) else {
        return;
    };
    let kept = |p0: IntPoint, p1: IntPoint, p2: IntPoint| {
        let (a, b) = (vector(p0, p1), vector(p2, p1));
        a[0] * b[1] != a[1] * b[0] || a[0] * b[0] + a[1] * b[1] < 0
    };
    let q0 = p0;
    for p2 in points.by_ref() {
        let stands = kept(p0, p1, p2);
        if stands {
            p0 = p1;
        }
        p1 = p2;
        if stands {
            break;
        }
    }
    let q1 = p0;
    for p2 in points.chain([q0, q1]) {
        if kept(p0, p1, p2) {
            edge(p0, p1);
            p0 = p1;
        }
        p1 = p2;
    }
    if p1 != p0 {
        edge(p0, p1);
    }
}

// Drops the segments of the ascending `live` that are gone and puts `fresh` in its place among
// them: of equal segments one stands for all, their windings added, and one whose windings come
// to nothing leaves the overlay, as in the library. `O(m + f log f)` for the `m` live and the
// `f` fresh segments.
fn settle(live: &mut Vec<Live>, fresh: &mut Vec<Live>) {
    let join = |kept: &mut Live, x: &Live| {
        let same = kept.segment == x.segment;
        if same {
            kept.winding = [0, 1].map(|k| kept.winding[k] + x.winding[k]);
        }
        same
    };
    live.retain(Live::stands);
    fresh.sort_unstable_by_key(|l| l.segment);
    fresh.dedup_by(|x, kept| join(kept, x));
    let mut at = 0;
    let mut emptied = false;
    fresh.retain(|x| {
        at += live[at..].partition_point(|l| l.segment < x.segment);
        let joined = live.get_mut(at).is_some_and(|l| join(l, x));
        emptied |= joined && !live[at].stands();
        !joined && x.stands()
    });
    if emptied {
        live.retain(Live::stands);
    }
    // from the back, so no segment is moved twice
    let (mut i, mut j) = (live.len(), fresh.len());
    live.extend_from_slice(fresh);
    while j > 0 {
        if i > 0 && live[i - 1].segment > fresh[j - 1].segment {
            i -= 1;
            live[i + j] = live[i];
        } else {
            j -= 1;
            live[i + j] = fresh[j];
        }
    }
}

// The marks of every pair of live segments with a fresh one among the two whose boxes meet;
// whether one of them was rounded. The pairs and which of the two comes first are the
// library's.
fn pairs(live: &[Live], marks: &mut Vec<Mark>) -> bool {
    let fresh: Vec<u32> = (0..live.len() as u32)
        .filter(|&i| live[i as usize].fresh)
        .collect();
    let mut rounded = false;
    // the first fresh segment after `i`
    let mut next = 0;
    let mut meet = |i: usize, j: usize| {
        let (s, t) = (&live[i].segment, &live[j].segment);
        let (low, high) = (s.a.y.min(s.b.y), s.a.y.max(s.b.y));
        if low.max(t.a.y.min(t.b.y)) <= high.min(t.a.y.max(t.b.y)) {
            #[cfg(test)]
            TESTED.with(|c| c.set(c.get() + 1));
            rounded |= cross(i as u32, j as u32, s, t, marks);
        }
    };
    for (i, l) in live.iter().enumerate() {
        let reaches = |j: usize| live[j].segment.a.x <= l.segment.b.x;
        if l.fresh {
            next += 1;
            (i + 1..live.len()).take_while(|&j| reaches(j)).for_each(|j| meet(i, j));
        } else if next == fresh.len() {
            break;
        } else {
            (fresh[next..].iter().map(|&j| j as usize))
                .take_while(|&j| reaches(j))
                .for_each(|j| meet(i, j));
        }
    }
    rounded
}

fn vector(a: IntPoint, b: IntPoint) -> [i64; 2] {
    [
        i64::from(b.x) - i64::from(a.x),
        i64::from(b.y) - i64::from(a.y),
    ]
}

// Which side of the line `a -> b` the point `p` lies on: 1, -1, or 0 on it. The overlay's
// coordinates are under `2^29`, so the products stay in 64 bits.
fn side(a: IntPoint, b: IntPoint, p: IntPoint) -> i64 {
    let (u, v) = (vector(a, b), vector(a, p));
    (u[0] * v[1] - u[1] * v[0]).signum()
}

// 0 when the two run in one direction. `O(1)`.
fn parallel(s: &Segment, t: &Segment) -> i64 {
    let (u, v) = (vector(s.a, s.b), vector(t.a, t.b));
    u[0] * v[1] - u[1] * v[0]
}

// Marks segments `s` (live at `i`) and `t` (at `j`) where they meet, by the library's rule at
// absolute precision: an end of one within the other splits the other; the rest of a crossing
// is at the lattice point nearest it, or at an end of the two within 1 mm of that point; then
// it was rounded, which is what is returned.
fn cross(i: u32, j: u32, s: &Segment, t: &Segment, marks: &mut Vec<Mark>) -> bool {
    let mut mark = |index: u32, point: IntPoint| marks.push(Mark { index, point });
    if s.b == t.a || ((s.a == t.a || s.b == t.b) && parallel(s, t) != 0) {
        // a common end, and not along one line past it
        return false;
    }
    let (ta, tb) = (side(s.a, s.b, t.a), side(s.a, s.b, t.b));
    if ta == tb {
        if ta != 0 {
            return false;
        }
        // one line: each end strictly within the other segment, by the order along the line
        let within = |p: IntPoint, r: &Segment| r.a < p && p < r.b;
        for p in [s.a, s.b].into_iter().filter(|&p| within(p, t)) {
            mark(j, p);
        }
        for p in [t.a, t.b].into_iter().filter(|&p| within(p, s)) {
            mark(i, p);
        }
        return false;
    }
    let (sa, sb) = (side(t.a, t.b, s.a), side(t.a, t.b, s.b));
    if sa == sb || (ta * tb == 0 && sa * sb == 0) {
        // apart, or at a common end
        return false;
    }
    match (ta, tb, sa, sb) {
        (0, ..) => mark(i, t.a),
        (_, 0, ..) => mark(i, t.b),
        (_, _, 0, _) => mark(j, s.a),
        (_, _, _, 0) => mark(j, s.b),
        _ => {
            let p = crossing(s, t);
            if side(s.a, s.b, p) == 0 && side(t.a, t.b, p) == 0 {
                mark(i, p);
                mark(j, p);
                return false;
            }
            // the nearer end of a segment, the second on a tie, and its squared distance
            let near = |r: &Segment| {
                let [da, db] = [r.a, r.b].map(|e| {
                    let d = vector(e, p);
                    d[0] * d[0] + d[1] * d[1]
                });
                if da < db { (da, r.a) } else { (db, r.b) }
            };
            let ((ds, s_end), (dt, t_end)) = (near(s), near(t));
            if ds.min(dt) <= 1 && ds <= dt && side(t.a, t.b, s_end) != 0 {
                mark(j, s_end);
            } else if ds.min(dt) <= 1 && ds > dt && side(s.a, s.b, t_end) != 0 {
                mark(i, t_end);
            } else {
                mark(i, p);
                mark(j, p);
            }
            return true;
        }
    }
    false
}

// The lattice point nearest the crossing of `s` and `t`, as the library rounds it: from `s.a`,
// each axis to the nearest, a half away from it; cut off towards `s.a` where `s` runs along an
// axis.
fn crossing(s: &Segment, t: &Segment) -> IntPoint {
    let (u, c, d) = (vector(s.a, s.b), vector(s.a, t.a), vector(s.a, t.b));
    let v = [c[0] - d[0], c[1] - d[1]];
    let w = c[0] * d[1] - c[1] * d[0];
    let off = if u[0] == 0 {
        [0, w / v[0]]
    } else if u[1] == 0 {
        [-w / v[1], 0]
    } else {
        let by = u[1] * v[0] - u[0] * v[1];
        let sign = by.signum() * w.signum();
        let (w, by) = (u128::from(w.unsigned_abs()), u128::from(by.unsigned_abs()));
        u.map(|x| {
            let n = u128::from(x.unsigned_abs()) * w;
            let q = n / by + u128::from(n % by >= by.div_ceil(2));
            x.signum() * sign * q as i64
        })
    };
    IntPoint::new(
        (i64::from(s.a.x) + off[0]) as i32,
        (i64::from(s.a.y) + off[1]) as i32,
    )
}

// Splits `parent` at its `marks`, ascending and each once, into `fresh`: by x, and points of one
// x in the order the segment passes them, as the library orders them. `parent` is gone.
fn split(parent: &mut Live, marks: &mut [Mark], fresh: &mut Vec<Live>) {
    let Segment { a, b } = parent.segment;
    let mut before = a.y;
    let mut from = 0;
    while from < marks.len() {
        let x = marks[from].point.x;
        let to = from + marks[from..].partition_point(|m| m.point.x == x);
        let after = marks.get(to).map_or(b.y, |m| m.point.y);
        if before > after {
            marks[from..to].reverse();
        }
        before = marks[to - 1].point.y;
        from = to;
    }
    let mut at = a;
    for point in marks.iter().map(|m| m.point).chain([b]) {
        debug_assert!(at != point, "a split at the segment's own end");
        fresh.push(Live::new(at, point, parent.winding));
        at = point;
    }
    parent.winding = [0, 0];
}

// Closed contours that run along the segments as often and in the direction their windings
// say, those of the subject first. As many of a role's edges end at a point as start there
// (closed contours made them, and a split keeps it), so a walk from edge to edge closes. No
// contour turns back on itself, so the library reads every edge: overlapping segments were
// joined. `O(m log m)`.
fn along(live: &[Live]) -> Contours {
    let mut out = Contours::default();
    let mut edges: Vec<(IntPoint, IntPoint, u32)> = Vec::with_capacity(live.len());
    for (role, clip) in [(0, false), (1, true)] {
        edges.clear();
        edges.extend(live.iter().filter(|l| l.winding[role] != 0).map(|l| {
            let (Segment { a, b }, w) = (l.segment, l.winding[role]);
            let (from, to) = if w > 0 { (a, b) } else { (b, a) };
            (from, to, w.unsigned_abs())
        }));
        edges.sort_unstable();
        for first in 0..edges.len() {
            while edges[first].2 > 0 {
                let start = edges[first].0;
                let mut at = first;
                loop {
                    let (from, to, left) = &mut edges[at];
                    *left -= 1;
                    out.points.push(*from);
                    let to = *to;
                    if to == start {
                        break;
                    }
                    at = edges.partition_point(|e| e.0 < to);
                    while edges[at].2 == 0 {
                        at += 1;
                    }
                }
                out.ends.push((out.points.len(), clip));
            }
        }
    }
    out
}

#[cfg(test)]
thread_local! {
    static TESTED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Test only: the pairs of segments this thread has tested for a crossing so far.
#[cfg(test)]
pub(in crate::simulation::parcels) fn pairs_tested() -> u64 {
    TESTED.with(std::cell::Cell::get)
}
