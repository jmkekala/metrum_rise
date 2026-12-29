// SPDX-License-Identifier: GPL-3.0-or-later

//! The strips' preparation (`docs/parcels.md` section 7.2): lengths along a side, hashed
//! widths and boundaries, rank, legs, the live outer street corners and the curb intervals of
//! built parcels. Integers only.

use crate::simulation::parcels::corner_cut::{LiveMark, live_marks};
use crate::simulation::parcels::geom::{cross, dot, len2, round_inward, round_len, sub};
use crate::simulation::parcels::hash::{mix, point_key};
use crate::simulation::parcels::types::{
    Block, BuiltParcel, EdgeKind, NO_SIDE, ParcelKind, Point, Profile,
};

/// "No side".
pub(super) const NONE: usize = usize::MAX;

/// Direction mark of a hashed width counted from a side's end.
const FROM_END: u64 = 1 << 63;
/// Direction mark of a hashed width counted forward from a built parcel's corner.
const FROM_BUILT_FORWARD: u64 = 1 << 62;
/// Direction mark of a hashed width counted backward from a built parcel's corner.
const FROM_BUILT_BACKWARD: u64 = 3 << 62;

/// One street side with its lengths.
pub(super) struct Side {
    /// The side's edges in outline order.
    pub edges: Vec<usize>,
    /// `arc[k]` is the length along the side at the start of `edges[k]`: the sum of the edges
    /// before it, each rounded to the nearest millimetre. One longer than `edges`; the last
    /// value is the side's length.
    pub arc: Vec<i64>,
    /// The side's length.
    pub len: i64,
    /// The side's start vertex.
    pub start: Point,
    pub start_key: u64,
    pub end_key: u64,
    /// The side is the whole outline.
    pub closed: bool,
    /// The side goes round the end of a dead-end road.
    pub dead: bool,
    /// The side is a turning circle's rim: its disc's centre.
    pub rim: Option<Point>,
}

/// The curb interval of one built parcel on one side: where it starts and ends as lengths
/// along the side, the parcel's own corner points there, and from each corner the direction of
/// the parcel's edge that leaves the curb (when exactly one does).
pub(super) type BuiltRange = (i64, i64, Point, Point, Option<Point>, Option<Point>);

/// What one cut of the strips reads of its block.
pub(super) struct Prep<'a> {
    pub block: &'a Block,
    pub pts: &'a [Point],
    pub kinds: &'a [EdgeKind],
    pub prof: &'a Profile,
    pub sides: Vec<Side>,
    /// Per edge its side, or [`NONE`] for an edge that is no street edge.
    pub side_of: Vec<usize>,
    /// Per edge the leg of its side it lies on (a number that differs between two legs of one
    /// side), and whether it is a bend edge.
    pub leg: Vec<i32>,
    pub bend_edge: Vec<bool>,
    /// The block's live outer street corners (`PARCEL-80`, rule 2) for the profile's width, in
    /// outline order.
    pub marks: Vec<LiveMark>,
    /// The built parcels this cut works round.
    pub built: &'a [BuiltParcel],
}

// Is the turn from direction `p` to direction `q` a turn to the left of 45 degrees or more
// (and under 180)?
fn left45(p: Point, q: Point) -> bool {
    let (c, d) = (cross(p, q), dot(p, q));
    c > 0 && (d <= 0 || c >= d)
}

// Is the vector `ahead` within 45 degrees of the direction `d` (either side)?
fn within45(d: Point, ahead: Point) -> bool {
    let (c, t) = (cross(d, ahead), dot(d, ahead));
    t > 0 && c.abs() < t
}

/// Legs of every side (section 7.2). For each side (a closed side as a ring) and each edge
/// `i`: walk whole edges after `i`, at least the next and further ones while the walked length
/// stays at most `look`; if the vector from `i`'s end to the end of the last walked edge is
/// within 45 degrees of `i`'s direction, `i` starts no bend. Otherwise, for each later edge `j`
/// with at most `reach` of edges strictly between, `j` closes a bend when it is turned left of
/// `i` by 45 degrees or more and the vector over one `look` of whole edges up to `j`'s start is
/// not within 45 degrees of `j`'s direction. Every edge strictly between is a bend edge. The
/// other edges are numbered into legs, apart on either side of each run of bend edges.
///
/// `lens[e]` is the rounded length of edge `e`, made once by the caller: the walks below read
/// each length many times.
///
/// Returns the leg number of each edge (-1 for a bend edge and for an edge without a side) and
/// the bend flags. `O(n k)` for `n` edges with `k` edges inside `reach` and `look`.
fn legs(
    pts: &[Point],
    kinds: &[EdgeKind],
    side_of: &[usize],
    lens: &[i64],
    side_count: usize,
    reach: i64,
    look: i64,
) -> (Vec<i32>, Vec<bool>) {
    let n = pts.len();
    let label = |e: usize| {
        if side_of[e] == NONE {
            -1
        } else {
            side_of[e] as i32
        }
    };
    let mut leg: Vec<i32> = (0..n).map(label).collect();
    let mut bend = vec![false; n];
    let dir = |e: usize| sub(pts[(e + 1) % n], pts[e]);
    let elen = |e: usize| lens[e];
    let street = |e: usize| kinds[e] == EdgeKind::Street && side_of[e] != NONE;
    let mut next = side_count as i32;
    let whole = (0..n).all(|e| street(e) && side_of[e] == side_of[0]);
    let mut marked: Vec<bool> = Vec::new();
    for s in 0..n {
        // runs of one side, each from its first edge
        let run_start = if whole {
            s == 0
        } else {
            street(s) && !(street((s + n - 1) % n) && side_of[(s + n - 1) % n] == side_of[s])
        };
        if !run_start {
            continue;
        }
        let mut m = 1;
        while m < n && street((s + m) % n) && side_of[(s + m) % n] == side_of[s] {
            m += 1;
        }
        let es = |i: usize| (s + i % m) % n;
        marked.clear();
        marked.resize(m, false);
        for i in 0..if whole { m } else { m.saturating_sub(1) } {
            let jmax = if whole { i + m } else { m };
            // a step in the street line turns back: the bend counts only when the way the
            // side runs over one `look` of curb after this edge is not within 45 degrees of
            // this edge's direction
            let mut f = i + 1;
            let mut far = elen(es(f));
            while f + 1 < jmax && far + elen(es(f + 1)) <= look {
                f += 1;
                far += elen(es(f));
            }
            if i + 1 >= jmax {
                continue;
            }
            let ahead = sub(pts[(es(f) + 1) % n], pts[(es(i) + 1) % n]);
            if within45(dir(es(i)), ahead) {
                continue;
            }
            let mut between = 0i64;
            let mut j = i + 1;
            while j < jmax && between <= reach {
                // ... and the same looking back from the later edge
                let back_ok = || {
                    let lo = if whole { j as i64 - m as i64 + 1 } else { 0 };
                    let at = |g: i64| es(g.rem_euclid(m as i64) as usize);
                    let mut g = j as i64 - 1;
                    let mut far = elen(at(g));
                    while g > lo && far + elen(at(g - 1)) <= look {
                        g -= 1;
                        far += elen(at(g));
                    }
                    let behind = sub(pts[es(j)], pts[at(g)]);
                    !within45(behind, dir(es(j)))
                };
                if left45(dir(es(i)), dir(es(j))) && back_ok() {
                    for x in i + 1..j {
                        marked[x % m] = true;
                    }
                }
                between += elen(es(j));
                j += 1;
            }
        }
        if !marked.iter().any(|&x| x) {
            continue;
        }
        // the part before the first bend keeps the side's number; on a closed side the part
        // after the last bend runs on into it
        let first = leg[s];
        let mut cur = first;
        let mut fresh = false;
        for i in 0..m {
            if marked[i] {
                bend[es(i)] = true;
                leg[es(i)] = -1;
                fresh = true;
                continue;
            }
            if fresh {
                cur = next;
                next += 1;
                fresh = false;
            }
            leg[es(i)] = cur;
        }
        if whole && !marked[0] && !marked[m - 1] && cur != first {
            for i in (0..m).rev() {
                if leg[es(i)] != cur {
                    break;
                }
                leg[es(i)] = first;
            }
        }
    }
    (leg, bend)
}

impl<'a> Prep<'a> {
    /// The preparation of `block` for `profile`, working round `built`. `O(n)` plus the legs.
    pub fn new(block: &'a Block, prof: &'a Profile, built: &'a [BuiltParcel]) -> Prep<'a> {
        let pts = block.outline();
        let n = pts.len();
        // every edge's length rounded to the millimetre, once for the sides and the legs
        let lens: Vec<i64> = (0..n)
            .map(|e| round_len(len2(sub(pts[(e + 1) % n], pts[e]))))
            .collect();
        let sides: Vec<Side> = block
            .sides()
            .iter()
            .map(|s| {
                let first = s.first_edge as usize;
                let edges: Vec<usize> = (0..s.edge_count as usize)
                    .map(|i| (first + i) % n)
                    .collect();
                let mut arc = Vec::with_capacity(edges.len() + 1);
                arc.push(0i64);
                let mut len = 0;
                for &e in &edges {
                    len += lens[e];
                    arc.push(len);
                }
                Side {
                    edges,
                    arc,
                    len,
                    start: pts[first],
                    start_key: s.start_key,
                    end_key: s.end_key,
                    closed: s.closed,
                    dead: s.dead_end,
                    rim: s.rim,
                }
            })
            .collect();
        let side_of: Vec<usize> = block
            .edge_sides()
            .iter()
            .map(|&s| if s == NO_SIDE { NONE } else { s as usize })
            .collect();
        let (leg, bend_edge) = legs(
            pts,
            block.edge_kinds(),
            &side_of,
            &lens,
            sides.len(),
            prof.rect_width * 3 / 2,
            prof.depth,
        );
        // the marks the block maker made, live ones only: `O(n + m log m)` for `m` marks
        let marks = if block.corners().is_empty() {
            Vec::new()
        } else {
            let given: Vec<(u32, u32)> = block.corners().iter().map(|&[f, l]| (f, l)).collect();
            live_marks(block, &given, prof.rect_width)
        };
        Prep {
            block,
            pts,
            kinds: block.edge_kinds(),
            prof,
            sides,
            side_of,
            leg,
            bend_edge,
            marks,
            built,
        }
    }

    /// The length along side `si` at the start of outline edge `e`, when `e` is an edge of the
    /// side. `O(edges of the side)`.
    pub fn arc_of(&self, si: usize, e: usize) -> Option<i64> {
        let sd = &self.sides[si];
        sd.edges.iter().position(|&x| x == e).map(|k| sd.arc[k])
    }

    /// The legs for the joined plots (section 10.2): [`Prep::leg`], each leg also parted at the
    /// corner point of every live mark on it (`PARCEL-80`, rule 4), so that no group runs round
    /// an outer street corner. The edges of the rounding before the corner point stay on the
    /// leg before it; from the corner point on, the edges of that leg up to the side's last edge
    /// take a fresh number. `O(edges of the marked sides)`.
    pub fn group_legs(self) -> Vec<i32> {
        let mut leg = self.leg;
        let mut next = leg.iter().copied().max().unwrap_or(-1) + 1;
        for m in &self.marks {
            let sd = &self.sides[m.side as usize];
            let Some(k0) = sd.edges.iter().position(|&e| e == m.at as usize) else {
                continue;
            };
            let old = leg[sd.edges[k0]];
            if old < 0 {
                continue;
            }
            for &e in &sd.edges[k0..] {
                if leg[e] != old {
                    break;
                }
                leg[e] = next;
            }
            next += 1;
        }
        leg
    }

    /// The kind of a parcel that fronts on side `si`.
    pub fn kind_on(&self, si: usize) -> ParcelKind {
        let sd = &self.sides[si];
        if sd.dead {
            ParcelKind::DeadEnd
        } else if sd.rim.is_some() {
            ParcelKind::Rim
        } else {
            ParcelKind::Strip
        }
    }

    pub fn edge(&self, e: usize) -> (Point, Point) {
        (self.pts[e], self.pts[(e + 1) % self.pts.len()])
    }

    /// The point at length `s` along side `si`, the edge that holds it, and the vertex index
    /// when the point is an outline vertex. Inside an edge the point is at the fraction
    /// `(s - start of edge) / (rounded edge length)`, rounded inward against the edge.
    pub fn at(&self, si: usize, s: i64) -> (Point, usize, Option<usize>) {
        let sd = &self.sides[si];
        let n = self.pts.len();
        if s >= sd.len {
            let e = sd.edges[sd.edges.len() - 1];
            return (self.pts[(e + 1) % n], e, Some((e + 1) % n));
        }
        // the edge k with arc[k] <= s < arc[k + 1]
        let k = sd.arc.partition_point(|&a| a <= s) - 1;
        let e = sd.edges[k];
        let (a, b) = self.edge(e);
        let o = s - sd.arc[k];
        if o == 0 {
            return (a, e, Some(e));
        }
        let l = (sd.arc[k + 1] - sd.arc[k]) as i128;
        let num = [
            a[0] as i128 * l + (b[0] - a[0]) as i128 * o as i128,
            a[1] as i128 * l + (b[1] - a[1]) as i128 * o as i128,
        ];
        (round_inward(num, l, a, b), e, None)
    }

    /// The point at length `s`, where the end of a closed side is its start vertex.
    pub fn point_at(&self, si: usize, s: i64) -> Point {
        let sd = &self.sides[si];
        if s >= sd.len && sd.closed {
            sd.start
        } else {
            self.at(si, s).0
        }
    }

    /// Edge and offset along it of length `s` on side `si`; at the side's end, the edge after
    /// the side with offset 0.
    pub fn locate(&self, si: usize, s: i64) -> (usize, i64) {
        let sd = &self.sides[si];
        if s >= sd.len {
            let e = sd.edges[sd.edges.len() - 1];
            return ((e + 1) % self.pts.len(), 0);
        }
        let k = sd.arc.partition_point(|&a| a <= s) - 1;
        (sd.edges[k], s - sd.arc[k])
    }

    /// Rank: does side `a` outrank side `b`? The smaller tuple (shorter than twice the profile
    /// depth, start key, start vertex) wins.
    pub fn outranks(&self, a: usize, b: usize) -> bool {
        let key = |i: usize| {
            let sd = &self.sides[i];
            (sd.len < 2 * self.prof.depth, sd.start_key, sd.start)
        };
        key(a) < key(b)
    }

    // Hashed width number `k` of a run with key `key` and direction mark `mark`.
    fn width(&self, key: u64, mark: u64, k: u64) -> i64 {
        let pr = self.prof;
        let h = mix(key ^ mix(pr.id ^ mix(k ^ mark)));
        (pr.middle_width - pr.width_spread + (h % (2 * pr.width_spread as u64 + 1)) as i64)
            .clamp(pr.rect_width, pr.greatest_width)
    }

    // The middle of the gap between a forward run ending at `f` and a backward run starting at
    // `b`, if the gap is at least twice the least hashed width.
    fn middle(&self, f: i64, b: i64) -> Option<i64> {
        (b - f >= 2 * (self.prof.middle_width - self.prof.width_spread)).then(|| f + (b - f) / 2)
    }

    /// The boundaries of side `si` strictly inside `(a, b)`, into `out`: from the start hashed
    /// widths (start key) below half the length; from the end hashed widths (end key) above
    /// it; the middle of the gap between the two runs when it is wide enough. A closed side has
    /// one run from its start. `O(length / least width)`.
    pub fn boundaries(&self, si: usize, a: i64, b: i64, out: &mut Vec<i64>) {
        let sd = &self.sides[si];
        let inside = |s: i64| s > a && s < b;
        if sd.closed {
            let (mut s, mut k) = (0i64, 0u64);
            while s < sd.len {
                s += self.width(sd.start_key, 0, k);
                k += 1;
                if s < sd.len && inside(s) {
                    out.push(s);
                }
            }
            return;
        }
        let half = sd.len / 2;
        let (mut s, mut k) = (0i64, 0u64);
        let mut forward_end = 0;
        loop {
            s += self.width(sd.start_key, 0, k);
            k += 1;
            if s >= half {
                break;
            }
            if inside(s) {
                out.push(s);
            }
            forward_end = s;
        }
        // the backward run is found first so that the output stays in order
        let (mut s, mut k) = (sd.len, 0u64);
        let mut backward_end = sd.len;
        loop {
            s -= self.width(sd.end_key, FROM_END, k);
            k += 1;
            if s <= half {
                break;
            }
            backward_end = s;
        }
        if let Some(mid) = self.middle(forward_end, backward_end)
            && inside(mid)
        {
            out.push(mid);
        }
        let (mut s, mut k) = (sd.len, 0u64);
        let from = out.len();
        loop {
            s -= self.width(sd.end_key, FROM_END, k);
            k += 1;
            if s <= half {
                break;
            }
            if inside(s) {
                out.push(s);
            }
        }
        out[from..].reverse();
    }

    /// The boundaries strictly inside a free stretch `(x, y)` of side `si` whose start and / or
    /// end is the corner of a built parcel (`px`, `py`), into `out`: from a built end hashed
    /// widths run towards the stretch's middle, keyed by the corner point; the half next to an
    /// end that is not built keeps the side's own boundaries; the middle of the gap between the
    /// two halves when it is wide enough.
    pub fn boundaries_beside_built(
        &self,
        si: usize,
        (x, y): (i64, i64),
        px: Option<Point>,
        py: Option<Point>,
        out: &mut Vec<i64>,
    ) {
        let half = x + (y - x) / 2;
        let from = out.len();
        if let Some(p) = px {
            let (mut s, mut k) = (x, 0u64);
            loop {
                s += self.width(point_key(p), FROM_BUILT_FORWARD, k);
                k += 1;
                if s >= half {
                    break;
                }
                out.push(s);
            }
        } else {
            self.boundaries(si, x, half, out);
        }
        let f = out[from..].last().copied().unwrap_or(x);
        let mut back: Vec<i64> = Vec::new();
        if let Some(p) = py {
            let (mut s, mut k) = (y, 0u64);
            loop {
                s -= self.width(point_key(p), FROM_BUILT_BACKWARD, k);
                k += 1;
                if s <= half {
                    break;
                }
                back.push(s);
            }
            back.reverse();
        } else {
            self.boundaries(si, half, y, &mut back);
        }
        let b = back.first().copied().unwrap_or(y);
        if let Some(mid) = self.middle(f, b) {
            out.push(mid);
        }
        out.extend(back);
    }

    /// The curb of side `si` from length `s0` to length `s1`, as points: the two ends and
    /// every outline vertex strictly between them. `O(edges of the side)`.
    pub fn chain(&self, si: usize, s0: i64, s1: i64, out: &mut Vec<Point>) {
        let sd = &self.sides[si];
        let from = out.len();
        out.push(self.at(si, s0).0);
        for k in 1..sd.edges.len() {
            if sd.arc[k] > s0 && sd.arc[k] < s1 {
                out.push(self.pts[sd.edges[k]]);
            }
        }
        out.push(self.point_at(si, s1));
        // repeated points are one point
        let mut w = from + 1;
        for r in from + 1..out.len() {
            if out[r] != out[w - 1] {
                out[w] = out[r];
                w += 1;
            }
        }
        out.truncate(w);
    }

    /// The curb intervals of the built parcels on side `si`, in order. A built parcel's vertex
    /// counts as on the curb when it lies within the extent of a curb edge and under 1 mm from
    /// its line, which is how a parcel's curb corners are stored; an edge of the parcel is on
    /// the curb when both its ends are. `O(built vertices x edges of the side)`.
    pub fn built_ranges(&self, si: usize) -> Vec<BuiltRange> {
        let sd = &self.sides[si];
        let mut out: Vec<BuiltRange> = Vec::new();
        let mut on_curb: Vec<bool> = Vec::new();
        for built in self.built {
            let pin = &built.polygon;
            let m = pin.len();
            let (mut lo, mut hi) = ((i64::MAX, [0, 0]), (i64::MIN, [0, 0]));
            on_curb.clear();
            on_curb.resize(m, false);
            for (kk, &e) in sd.edges.iter().enumerate() {
                let (a, b) = self.edge(e);
                let d = sub(b, a);
                let ee = len2(d);
                let l = sd.arc[kk + 1] - sd.arc[kk];
                let on = |q: Point| {
                    let t = dot(sub(q, a), d);
                    let c = cross(d, sub(q, a));
                    t >= 0 && t <= ee && c * c < ee
                };
                for i in 0..m {
                    let (c, d2) = (pin[i], pin[(i + 1) % m]);
                    if c == d2 || !on(c) || !on(d2) {
                        continue;
                    }
                    on_curb[i] = true;
                    on_curb[(i + 1) % m] = true;
                    for q in [c, d2] {
                        let t = dot(sub(q, a), d).clamp(0, ee);
                        let s = sd.arc[kk] + ((t * l as i128 + ee / 2) / ee) as i64;
                        if s < lo.0 {
                            lo = (s, q);
                        }
                        if s > hi.0 {
                            hi = (s, q);
                        }
                    }
                }
            }
            if lo.0 >= hi.0 {
                continue;
            }
            // the parcel's own side line at a curb corner: its edge from that corner into
            // the land, when exactly one of the corner's two neighbours is off the curb
            let leaving = |v: Point| -> Option<Point> {
                let i = pin.iter().position(|&q| q == v)?;
                let neighbours = [pin[(i + m - 1) % m], pin[(i + 1) % m]];
                let off = |w: Point| {
                    pin.iter()
                        .position(|&q| q == w)
                        .is_some_and(|j| !on_curb[j])
                };
                match (off(neighbours[0]), off(neighbours[1])) {
                    (true, false) => Some(sub(neighbours[0], v)),
                    (false, true) => Some(sub(neighbours[1], v)),
                    _ => None,
                }
            };
            out.push((lo.0, hi.0, lo.1, hi.1, leaving(lo.1), leaving(hi.1)));
        }
        out.sort_unstable();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::parcels::geom::orient;
    use crate::simulation::parcels::types::{BlockInput, StreetSide};

    // A block whose first edges are one street side; every other edge is a land edge.
    fn block(outline: Vec<Point>, street_edges: usize) -> Block {
        let n = outline.len();
        Block::new(&BlockInput {
            corners: Vec::new(),
            key: 3,
            edge_kind: (0..n)
                .map(|e| {
                    if e < street_edges {
                        EdgeKind::Street
                    } else {
                        EdgeKind::Land
                    }
                })
                .collect(),
            edge_side: (0..n)
                .map(|e| if e < street_edges { 0 } else { NO_SIDE })
                .collect(),
            sides: vec![StreetSide {
                start_key: 0xA11CE,
                end_key: 0xB0B,
                dead_end: false,
                rim: None,
            }],
            outline,
            built: Vec::new(),
        })
        .expect("a valid block")
    }

    #[test]
    fn boundaries_keep_every_piece_between_the_hashed_widths() {
        let pr = Profile::HOUSES;
        for len in [30_000i64, 55_000, 120_000, 333_333, 800_000] {
            let b = block(vec![[0, 0], [len, 0], [len, 50_000], [0, 50_000]], 1);
            let prep = Prep::new(&b, &pr, &[]);
            assert_eq!(prep.sides[0].len, len);
            let mut c = vec![0];
            prep.boundaries(0, 0, len, &mut c);
            c.push(len);
            assert!(c.windows(2).all(|w| w[0] < w[1]), "{c:?}");
            let least = pr.middle_width - pr.width_spread;
            let most = pr.middle_width + pr.width_spread;
            // every piece is a hashed width, but the one or two round the middle of the side:
            // a gap under twice the least hashed width stays whole, a wider one is halved
            let odd: Vec<i64> = c
                .windows(2)
                .map(|w| w[1] - w[0])
                .filter(|w| !(least..=most).contains(w))
                .collect();
            assert!(
                odd.len() <= 1 && odd.iter().all(|&w| w < 2 * least),
                "{c:?}"
            );
            // a part of the side holds exactly the boundaries that lie strictly inside it
            let (x, y) = (len / 3, len - 7_000);
            let mut part = Vec::new();
            prep.boundaries(0, x, y, &mut part);
            let inside: Vec<i64> = c.iter().copied().filter(|&s| s > x && s < y).collect();
            assert_eq!(part, inside);
            // beside a built parcel's corner the widths run from the corner
            let mut from_corner = Vec::new();
            prep.boundaries_beside_built(0, (x, y), Some([x, 0]), None, &mut from_corner);
            assert!(from_corner.iter().all(|&s| s > x && s < y));
            assert!(from_corner.windows(2).all(|w| w[0] < w[1]));
        }
    }

    #[test]
    fn a_point_along_a_side_is_rounded_to_the_lands_side_of_its_edge() {
        // a side of two slanted edges
        let b = block(
            vec![
                [0, 0],
                [30_011, 7_003],
                [61_000, 5_001],
                [60_000, 40_000],
                [0, 40_000],
            ],
            2,
        );
        let pr = Profile::HOUSES;
        let prep = Prep::new(&b, &pr, &[]);
        let sd = &prep.sides[0];
        assert_eq!(sd.arc.len(), 3);
        assert_eq!(prep.at(0, 0), ([0, 0], 0, Some(0)));
        assert_eq!(prep.at(0, sd.arc[1]), ([30_011, 7_003], 1, Some(1)));
        assert_eq!(prep.at(0, sd.len), ([61_000, 5_001], 1, Some(2)));
        for s in (1..sd.len).step_by(977) {
            let (p, e, vertex) = prep.at(0, s);
            if vertex.is_some() {
                continue;
            }
            let (a, b) = prep.edge(e);
            // on the edge's line or left of it, under a millimetre and a half away
            let c = orient(a, b, p);
            assert!(c >= 0 && c * c <= 2 * len2(sub(b, a)), "{s}: {p:?}");
            assert_eq!(prep.locate(0, s).0, e);
        }
        let mut chain = Vec::new();
        prep.chain(0, 1_000, sd.len, &mut chain);
        assert_eq!(chain.len(), 3);
        assert_eq!((chain[1], chain[2]), ([30_011, 7_003], [61_000, 5_001]));
    }

    #[test]
    fn a_sharp_bend_parts_a_side_into_legs_and_a_step_in_the_line_does_not() {
        let pr = Profile::HOUSES;
        // east 60 m, a left turn of 90 degrees over five short chords, north 60 m
        let bend = block(
            vec![
                [0, 0],
                [60_000, 0],
                [63_000, 500],
                [66_000, 2_000],
                [68_000, 4_000],
                [69_500, 7_000],
                [70_000, 10_000],
                [70_000, 70_000],
                [0, 70_000],
            ],
            7,
        );
        let prep = Prep::new(&bend, &pr, &[]);
        assert_eq!(
            prep.bend_edge[..7],
            [false, true, true, true, true, true, false]
        );
        assert_ne!(prep.leg[0], prep.leg[6]);
        assert!(prep.leg[1..6].iter().all(|&l| l == -1));
        // one piece takes the bend: no boundary lies strictly inside it
        let sd = &prep.sides[0];
        let mut c = vec![0];
        prep.boundaries(0, 0, sd.len, &mut c);
        c.push(sd.len);
        crate::simulation::parcels::strips::rows::fixtures::tidy_for_tests(&prep, &mut c);
        assert!(c.iter().all(|&s| s <= sd.arc[1] || s >= sd.arc[6]), "{c:?}");
        // a step of 3 m in a street line (two turns that cancel) is no bend
        let step = block(
            vec![
                [0, 0],
                [60_000, 0],
                [61_000, 3_000],
                [120_000, 3_000],
                [120_000, 60_000],
                [0, 60_000],
            ],
            3,
        );
        let prep = Prep::new(&step, &pr, &[]);
        assert!(prep.bend_edge.iter().all(|&b| !b));
        assert!(prep.leg[..3].iter().all(|&l| l == prep.leg[0]));
        assert!(prep.leg[3..].iter().all(|&l| l == -1));
    }

    #[test]
    fn a_built_parcel_on_the_curb_gives_its_interval_and_its_side_lines() {
        let b = block(
            vec![[0, 0], [100_000, 0], [100_000, 50_000], [0, 50_000]],
            1,
        );
        let pr = Profile::HOUSES;
        let built = [
            BuiltParcel {
                polygon: vec![[30_000, 0], [52_000, 0], [52_000, 35_000], [30_000, 35_000]],
            },
            // off the curb: no interval
            BuiltParcel {
                polygon: vec![[60_000, 5], [80_000, 5], [80_000, 30_000], [60_000, 30_000]],
            },
        ];
        let prep = Prep::new(&b, &pr, &built);
        assert_eq!(
            prep.built_ranges(0),
            vec![(
                30_000,
                52_000,
                [30_000, 0],
                [52_000, 0],
                Some([0, 35_000]),
                Some([0, 35_000])
            )]
        );
        // a longer side outranks a shorter one; equal lengths go by key
        assert!(!prep.outranks(0, 0));
    }
}
