// SPDX-License-Identifier: GPL-3.0-or-later

//! One cut of the strips (`docs/parcels.md` section 7.3): the skeleton's faces made into
//! strips, corners, pieces, side lines, groups, their tests and the output.
//!
//! The skeleton and every line drawn after it live in one half-edge [`Mesh`]; a group's
//! polygon is read from its face. Lines are proposed in floating point (the restricted set of
//! [`mesh`](super::mesh)); a parcel is output only through the exact integer tests.
//!
//! **Cost.** For an outline of `n` edges the mesh has `H = O(n + events)` half-edges. A side
//! line looks at every half-edge of its strip (`O(H)`), and there is one per boundary, so the
//! side lines of a block cost `O(k H)` for `k` pieces. A group's test reads its face and runs
//! the exact tests: simple (`O(v^2)` for `v` vertices), the building rectangle
//! (`O(f v log v)`), inside the land (`O(v n)`). Joining tries at most two neighbours per
//! failing group in each of four rounds. So one block is `O(k (H + v n + v^2))`.

use super::StripsStats;
use super::mesh::{
    F2, K_ARC, K_CHORD, K_CURB, Mesh, NONE, fabs, fadd, fcross, fdot, flen, floor_to_i64, fmax,
    fmin, fmul, fp, fsub, round_to_i64, to_f64,
};
use super::prep::Prep;
use super::rim;
use super::skeleton::skeleton;
use crate::simulation::parcels::box_split::cut::CutScratch;
use crate::simulation::parcels::check::rectangle_fits;
use crate::simulation::parcels::geom::{
    bounds, boxes_apart, cross, dot, inside_land, is_simple, len2, polygons_overlap, round_len,
    sub, twice_area,
};
use crate::simulation::parcels::rect::RectScratch;
use crate::simulation::parcels::types::{EdgeKind, Parcel, Point, UnzonedCurb};
use std::collections::BTreeMap;

const INF: f64 = f64::INFINITY;
/// A side line's end within this distance of an existing wall point is that point, so that no
/// two points of one wall round to neighbouring lattice points.
const POINT_SNAP_MM: f64 = 1.5;
/// Cosine of 45 degrees: how far the line to a wall point may lean from the square line it
/// replaces.
const FALLBACK_COSINE: f64 = std::f64::consts::FRAC_1_SQRT_2;
/// Flat rear: the greatest bulge that is cut off, and the least that is worth cutting.
const FLAT_REAR_MM: f64 = 3_000.0;
const FLAT_REAR_LEAST_MM: f64 = 50.0;

// What stands at an end of a piece of frontage.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Bd {
    // the end of the strip, a corner cut or frontage that gave up: no side line
    End,
    // a boundary of the side: a side line square to the curb
    Cut,
    // the curb corner of a built parcel, and the direction of the parcel's own edge from it
    Built(Point, Option<Point>),
}

impl Bd {
    fn corner(self) -> Option<Point> {
        match self {
            Bd::Built(p, _) => Some(p),
            _ => None,
        }
    }
}

// A piece of frontage: side, start and end along it, the curb points there, what stands at
// its ends.
struct Piece {
    side: usize,
    s0: i64,
    s1: i64,
    p0: Point,
    p1: Point,
    b0: Bd,
    b1: Bd,
}

// A side line: curb point, through points, far point, where it starts and its half-edges from
// the curb to the far point.
struct Chord {
    p: usize,
    vias: Vec<usize>,
    q: usize,
    side: usize,
    s: i64,
    hs: Vec<usize>,
}

// The result of a group's test: passes, or the first rule it fails.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Verdict {
    Pass,
    // too little curb
    Width,
    // the face is no simple polygon of positive area, or does not begin with its whole curb
    Polygon,
    // not inside the land
    Outside,
    // the building rectangle does not fit
    Rectangle,
    // overlaps a built parcel
    Built,
    // a joined group is too wide
    TooWide,
}

impl Verdict {
    // the faults the last resort may mend
    fn mendable(self) -> bool {
        matches!(self, Verdict::Polygon | Verdict::Outside | Verdict::Built)
    }
}

// A fraction held within 0 to 1, by comparisons.
fn clamp01(t: f64) -> f64 {
    fmin(fmax(t, 0.0), 1.0)
}

// More than 120 degrees apart: two rows of one side that face each other.
fn over_120_degrees(a: Point, b: Point) -> bool {
    let d = dot(a, b);
    d < 0 && 4 * d * d > len2(a) * len2(b)
}

/// The width at the building line (section 6): the extent of `poly` along the chord `a -> b`
/// on the line parallel to it at the distance `d` into the land, in units of the chord's frame
/// (crossings rounded down once), with the chord's rounded length. `None` when the polygon
/// does not reach that line. `O(n)`.
fn width_at(poly: &[Point], a: Point, b: Point, d: i64) -> Option<(i128, i128)> {
    let c = sub(b, a);
    let l2 = len2(c);
    if l2 == 0 {
        return None;
    }
    let lr = round_len(l2) as i128;
    let hl = d as i128 * lr;
    let n = poly.len();
    let (mut lo, mut hi) = (i128::MAX, i128::MIN);
    for i in 0..n {
        let (u, w) = (sub(poly[i], a), sub(poly[(i + 1) % n], a));
        let (h0, h1) = (cross(c, u), cross(c, w));
        if (h0 >= hl) == (h1 >= hl) {
            continue;
        }
        let (t0, t1) = (dot(c, u), dot(c, w));
        let x = t0 + ((hl - h0) * (t1 - t0)).div_euclid(h1 - h0);
        lo = lo.min(x);
        hi = hi.max(x);
    }
    (lo != i128::MAX).then(|| (hi - lo, lr))
}

// The state of one cut: the mesh, the curb points and the pieces.
struct Rows<'a> {
    v: &'a Prep<'a>,
    m: Mesh,
    n: usize,
    // per outline edge: its curb half-edges by start offset along the edge
    curb: Vec<Vec<(i64, usize)>>,
    // longest side line: one and a half times the profile depth
    maxlen: f64,
    // per side: the frontage intervals of its pieces
    piece_iv: Vec<Vec<(i64, i64)>>,
    pieces: Vec<Piece>,
    // per piece: the curb half-edge that starts at its start
    ph: Vec<usize>,
    built_box: Vec<[i64; 4]>,
    rect: RectScratch,
    front: Vec<bool>,
    chain: Vec<Point>,
    // work buffers: a face as it is read from the mesh, and the backward half-edges of a wall
    // being added
    face: Vec<Point>,
    backward: Vec<usize>,
}

impl Rows<'_> {
    // The curb point at length `s` of side `si` (made if `make` and it is not there):
    // (point, half-edge ending at it, half-edge starting at it), along the outline.
    fn node_at(
        &mut self,
        si: usize,
        s: i64,
        exact: Option<Point>,
        make: bool,
    ) -> Option<(usize, usize, usize)> {
        let (je, o) = self.v.locate(si, s);
        if o == 0 {
            let pe = (je + self.n - 1) % self.n;
            return Some((
                je,
                self.curb[pe][self.curb[pe].len() - 1].1,
                self.curb[je][0].1,
            ));
        }
        let idx = self.curb[je].partition_point(|x| x.0 < o);
        if idx < self.curb[je].len() && self.curb[je][idx].0 == o {
            let h = self.curb[je][idx].1;
            return Some((self.m.from[h], self.curb[je][idx - 1].1, h));
        }
        if !make {
            return None;
        }
        let h = self.curb[je][idx - 1].1;
        let q = exact.unwrap_or_else(|| self.v.at(si, s).0);
        let pid = self.m.pt(fp(q), NONE, Some(q));
        let h2 = self.m.split(h, pid);
        self.curb[je].insert(idx, (o, h2));
        Some((pid, h, h2))
    }

    // Direction of the side line at length `s` of side `si`: square to the curb; at an outline
    // vertex, square to the chord between the vertex's two neighbours.
    fn square(&self, si: usize, s: i64) -> Point {
        let v = self.v;
        let sd = &v.sides[si];
        let s = if sd.closed && s >= sd.len { 0 } else { s };
        let (_, e, vertex) = v.at(si, s);
        let d = match vertex {
            None => {
                let (a, b) = v.edge(e);
                sub(b, a)
            }
            Some(vi) => sub(v.pts[(vi + 1) % self.n], v.pts[(vi + self.n - 1) % self.n]),
        };
        [-d[1], d[0]]
    }

    // How much of side `si`'s curb at one of its ends has less than the rectangle's depth of land
    // behind it because a turning circle's rim has the land beyond: the length from that end to
    // where the wall between the two strips first stands at the depth. None: no rim's strip lies
    // there. `O(w)` for the returns and the wall's `w` half-edges.
    fn shallow_beside_rim(&self, si: usize, at_end: bool) -> Option<i64> {
        let (m, edges) = (&self.m, &self.v.sides[si].edges);
        let e = if at_end { edges[edges.len() - 1] } else { edges[0] };
        let (a, b) = self.v.edge(e);
        let along = fmul(fp(sub(b, a)), 1.0 / flen(fp(sub(b, a))));
        // (length from the end back along the curb, height over the curb)
        let place = |x: F2| {
            let d = fsub(x, fp(if at_end { b } else { a }));
            (if at_end { -fdot(d, along) } else { fdot(d, along) }, fcross(along, d))
        };
        let step = |h: usize| if at_end { m.next[h] } else { m.prev[h] };
        let curb = self.curb[e][if at_end { self.curb[e].len() - 1 } else { 0 }].1;
        let mut h = step(curb);
        let mut steps = 0;
        // the returns the side took
        while m.kind[h] == K_CURB && m.strip[h] == m.strip[curb] && steps < self.n {
            h = step(h);
            steps += 1;
        }
        let depth = to_f64(self.v.prof.rect_depth);
        let mut from = place(m.p(if at_end { m.from[h] } else { m.to[h] }));
        let mut most = from.0;
        for _ in 0..m.len() {
            let beyond = if m.twin[h] == NONE { NONE } else { m.strip[m.twin[h]] };
            if m.kind[h] == K_CURB || beyond == NONE || self.v.sides[beyond].rim.is_none() {
                return None;
            }
            let to = place(m.p(if at_end { m.to[h] } else { m.from[h] }));
            if to.1 >= depth {
                let at = from.0 + (to.0 - from.0) * (depth - from.1) / (to.1 - from.1);
                return Some(round_to_i64(fmax(most, at)));
            }
            most = fmax(most, to.0);
            from = to;
            h = step(h);
        }
        None
    }

    // The street's last piece beside a turning circle's zoned rim (`ROAD-149`): it holds the
    // building rectangle clear of the rim's strip. A last piece narrower than `W` and the shallow
    // curb takes what it lacks from its neighbour, or all of it when under `W` would be left.
    // `ends`: which ends of the boundaries `c` are the side's own. `O(w)`, see above.
    fn widen_beside_rim(&self, si: usize, c: &mut Vec<i64>, ends: [bool; 2]) {
        let sd = &self.v.sides[si];
        if sd.closed || sd.dead || sd.rim.is_some() {
            return;
        }
        let w = self.v.prof.rect_width;
        for at_end in [false, true] {
            if !ends[at_end as usize] || c.len() < 3 {
                continue;
            }
            let Some(shallow) = self.shallow_beside_rim(si, at_end) else {
                continue;
            };
            // 2 mm for the wall's rounding to the lattice
            let least = w + shallow.max(0) + 2;
            let k = c.len() - 1;
            let (end, own, next) = if at_end { (c[k], k - 1, c[k - 2]) } else { (c[0], 1, c[2]) };
            if (end - c[own]).abs() >= least {
                continue;
            }
            if (end - next).abs() - least >= w {
                c[own] = if at_end { end - least } else { end + least };
            } else {
                c.remove(own);
            }
        }
    }

    // The first wall met by the ray from `org` (mesh point `org_pid`) along `dir` among the
    // walls of the strip of half-edge `a` that face the origin. Returns the far point and the
    // half-edge that ends at it: the wall is split there, or an existing point within the
    // point snap is taken. A curb is a rear when the hit is on no piece's frontage. If the
    // first wall is further than the longest side line (or is frontage), the line goes to the
    // wall point of the strip nearest in direction, within 45 degrees and within reach, if no
    // wall stands between; else there is no line. `O(H)` for the mesh's `H` half-edges.
    fn cast(&mut self, a: usize, org_pid: usize, org: F2, dir: F2) -> Option<(usize, usize)> {
        let l = flen(dir);
        if l == 0.0 {
            return None;
        }
        let d = fmul(dir, 1.0 / l);
        let ro = self.m.find(org_pid);
        let mut best: Option<(f64, usize)> = None;
        // every wall of the strip is looked at: the face may have a second boundary (the land
        // beyond the profile depth inside a street that runs round the block), and the first
        // wall along the ray is the face's own
        let strip = self.m.strip[a];
        for g in 0..self.m.len() {
            if self.m.dead[g] || self.m.strip[g] != strip {
                continue;
            }
            let (fa, fb) = (self.m.find(self.m.from[g]), self.m.find(self.m.to[g]));
            if fa == ro || fb == ro {
                continue;
            }
            let (pa, pb) = (self.m.pos[fa], self.m.pos[fb]);
            let w = fsub(pb, pa);
            // only walls that face the ray's origin (the face is on their left)
            if fcross(w, fsub(org, pa)) <= 0.0 {
                continue;
            }
            let den = fcross(d, w);
            let lw = flen(w);
            if fabs(den) > 1e-12 * fmax(lw, 1.0) {
                let s = fcross(fsub(pa, org), w) / den;
                let lam = fcross(fsub(pa, org), d) / den;
                let tol = POINT_SNAP_MM / fmax(lw, POINT_SNAP_MM);
                if s > 1e-3
                    && lam >= -tol
                    && lam <= 1.0 + tol
                    && best.is_none_or(|b| s < b.0 - 1e-9)
                {
                    best = Some((s, g));
                }
            }
        }
        // a curb that is no piece's frontage (a curb return, a street edge that gave up, the
        // part of a street that a corner owner took) is a rear like any wall
        let usable = best.filter(|b| {
            b.0 <= self.maxlen
                && (self.m.kind[b.1] != K_CURB || self.curb_is_rear(b.1, fadd(org, fmul(d, b.0))))
        });
        let Some((s, g)) = usable else {
            return self.cast_to_wall_point(strip, ro, org, d);
        };
        let x = fadd(org, fmul(d, s));
        let (pa, pb) = (self.m.p(self.m.from[g]), self.m.p(self.m.to[g]));
        if flen(fsub(x, pa)) <= POINT_SNAP_MM {
            return Some((self.m.from[g], self.m.prev[g]));
        }
        if flen(fsub(x, pb)) <= POINT_SNAP_MM {
            return Some((self.m.to[g], g));
        }
        if self.m.kind[g] == K_CURB {
            // the new point goes into the edge's list of curb points as well
            let je = self.m.hcon[g];
            let o = round_to_i64(flen(fsub(x, fp(self.v.pts[je]))));
            let idx = self.curb[je].partition_point(|e| e.0 < o);
            if idx == 0
                || self.curb[je][idx - 1].1 != g
                || (idx < self.curb[je].len() && self.curb[je][idx].0 == o)
            {
                return None;
            }
            let pid = self.m.pt(x, je, None);
            let h2 = self.m.split(g, pid);
            self.curb[je].insert(idx, (o, h2));
            return Some((pid, g));
        }
        let pid = self.m.pt(x, self.m.hcon[g], None);
        self.m.split(g, pid);
        Some((pid, g))
    }

    // The fallback of `cast`: the wall point of the strip nearest in direction to `d`, at
    // least 1 m away, within the longest side line and 45 degrees, at which the face opens
    // towards the origin, if no wall of the strip stands between. `O(H)`: two passes over the
    // mesh's half-edges.
    fn cast_to_wall_point(
        &self,
        strip: usize,
        ro: usize,
        org: F2,
        d: F2,
    ) -> Option<(usize, usize)> {
        let m = &self.m;
        let mut cand: Option<(f64, usize, f64)> = None;
        for g in 0..m.len() {
            if m.dead[g] || m.strip[g] != strip || m.kind[g] == K_CURB {
                continue;
            }
            let x = m.find(m.to[g]);
            if x == ro {
                continue;
            }
            let px = m.pos[x];
            let v = fsub(px, org);
            let dist = flen(v);
            if dist < 1000.0 || dist > self.maxlen {
                continue;
            }
            let c = fdot(v, d) / dist;
            if c < FALLBACK_COSINE {
                continue;
            }
            // the face at that point must open towards the origin: between the wall that
            // arrives and the wall that leaves
            let gn = m.next[g];
            let (pa, pc) = (m.p(m.from[g]), m.p(m.to[gn]));
            let (arrives, leaves, back) = (fsub(px, pa), fsub(pc, px), fsub(org, px));
            let reversed = fmul(arrives, -1.0);
            let open = if fcross(arrives, leaves) > 0.0 {
                fcross(leaves, back) >= 0.0 && fcross(back, reversed) >= 0.0
            } else {
                !(fcross(reversed, back) > 0.0 && fcross(back, leaves) > 0.0)
            };
            if open && cand.is_none_or(|b| c > b.0) {
                cand = Some((c, g, dist));
            }
        }
        let (_, g, dist) = cand?;
        let x = m.find(m.to[g]);
        let dv = fmul(fsub(m.pos[x], org), 1.0 / dist);
        for h in 0..m.len() {
            if m.dead[h] || m.strip[h] != strip {
                continue;
            }
            let (fa, fb) = (m.find(m.from[h]), m.find(m.to[h]));
            if fa == ro || fb == ro || fa == x || fb == x {
                continue;
            }
            let (pa, pb) = (m.pos[fa], m.pos[fb]);
            let w = fsub(pb, pa);
            let den = fcross(dv, w);
            if fabs(den) > 1e-12 * fmax(flen(w), 1.0) {
                let sv = fcross(fsub(pa, org), w) / den;
                let lam = fcross(fsub(pa, org), dv) / den;
                if sv > 1e-3 && sv < dist - 1e-3 && (0.0..=1.0).contains(&lam) {
                    return None;
                }
            }
        }
        Some((m.to[g], g))
    }

    // May a side line end on the curb half-edge `g` at the point `x`? Not within 2 mm of the
    // frontage of a piece on that curb's side.
    fn curb_is_rear(&self, g: usize, x: F2) -> bool {
        let je = self.m.hcon[g];
        if je >= self.n {
            return false;
        }
        let si = self.v.side_of[je];
        if si == NONE {
            return true;
        }
        let sd = &self.v.sides[si];
        let Some(kk) = sd.edges.iter().position(|&q| q == je) else {
            return true;
        };
        let a = sd.arc[kk] + round_to_i64(flen(fsub(x, fp(self.v.pts[je]))));
        !self.piece_iv[si]
            .iter()
            .any(|&(s0, s1)| a >= s0 - 2 && a <= s1 + 2)
    }

    // Adds the wall `p -> vias -> q` across a face: `a` and `b` are the half-edges of the
    // face's cycle that end at `p` and at `q`. Returns the half-edges from `p` to `q`.
    fn add_chord(&mut self, a: usize, b: usize, vias: &[usize], strip: usize) -> Vec<usize> {
        let m = &mut self.m;
        let (p, q) = (m.to[a], m.to[b]);
        let (an, bn) = (m.next[a], m.next[b]);
        let mut fwd = Vec::with_capacity(vias.len() + 1);
        let bwd = &mut self.backward;
        bwd.clear();
        let mut from = p;
        for i in 0..=vias.len() {
            let to = if i < vias.len() { vias[i] } else { q };
            let c = m.he(from, to, NONE, NONE);
            let c2 = m.he(to, from, NONE, NONE);
            m.pair(c, c2);
            for h in [c, c2] {
                m.kind[h] = K_CHORD;
                m.strip[h] = strip;
            }
            fwd.push(c);
            bwd.push(c2);
            from = to;
        }
        m.link(a, fwd[0]);
        for i in 1..fwd.len() {
            m.link(fwd[i - 1], fwd[i]);
            m.link(bwd[i], bwd[i - 1]);
        }
        m.link(fwd[fwd.len() - 1], bn);
        m.link(b, bwd[bwd.len() - 1]);
        m.link(bwd[0], an);
        fwd
    }

    // Does the face already have a wall along the straight line from the end of `a` to the
    // end of `b` (one way round the face or the other, within a millimetre)? `O(face)`.
    fn already_wall(&self, a: usize, b: usize) -> bool {
        let m = &self.m;
        let (pg, pf) = (m.p(m.to[a]), m.p(m.to[b]));
        let l = fmax(flen(fsub(pf, pg)), 1e-9);
        for (h0, h1) in [(m.next[a], b), (m.next[b], a)] {
            let mut h = h0;
            let mut steps = 0;
            let mut ok = true;
            loop {
                let x = m.p(m.to[h]);
                if fabs(fcross(fsub(pf, pg), fsub(x, pg)) / l) > 1.0 || steps > m.len() {
                    ok = false;
                    break;
                }
                if h == h1 {
                    break;
                }
                h = m.next[h];
                steps += 1;
            }
            if ok {
                return true;
            }
        }
        false
    }

    // The half-edge of the cycle through `a` that ends at point `q` (first met from `a` on).
    // `O(face)`.
    fn ending_at(&self, a: usize, q: usize) -> Option<usize> {
        let m = &self.m;
        let rq = m.find(q);
        let mut g = m.next[a];
        let lim = m.len() + 4;
        let mut steps = 0;
        while g != a && steps < lim {
            if m.find(m.to[g]) == rq {
                return Some(g);
            }
            g = m.next[g];
            steps += 1;
        }
        None
    }

    fn width_of(&self, g: &[usize]) -> i64 {
        g.iter()
            .map(|&i| self.pieces[i].s1 - self.pieces[i].s0)
            .sum()
    }

    // The exact tests of a group's polygon (section 7.3, step 10, tests 3 to 7).
    fn judge(&mut self, g: &[usize], poly: &[Point]) -> Verdict {
        let v = self.v;
        let pr = v.prof;
        let first = &self.pieces[g[0]];
        let last = &self.pieces[g[g.len() - 1]];
        if twice_area(poly) <= 0 || !is_simple(poly) {
            return Verdict::Polygon;
        }
        let (kind, need) = (v.kind_on(first.side), (pr.rect_width, pr.rect_depth));
        if !rectangle_fits(v.block, kind, poly, need, &mut self.front, &mut self.rect) {
            return Verdict::Rectangle;
        }
        if g.len() > 1 {
            // greatest size of a joined group: its width where the building's rear stands (a
            // group inside a street bend narrows towards it); a group that is not `W` wide
            // there is measured by its curb
            let wide = match width_at(poly, first.p0, last.p1, pr.rect_depth) {
                Some((wd, lr)) if wd >= pr.rect_width as i128 * lr => {
                    wd > pr.greatest_width as i128 * lr
                }
                _ => self.width_of(g) > pr.greatest_width,
            };
            if wide {
                return Verdict::TooWide;
            }
        }
        if !inside_land(v.pts, poly) {
            return Verdict::Outside;
        }
        if !v.built.is_empty() {
            let bb = bounds(poly);
            for (pi, q) in v.built.iter().enumerate() {
                if !boxes_apart(&bb, &self.built_box[pi]) && polygons_overlap(poly, &q.polygon) {
                    return Verdict::Built;
                }
            }
        }
        Verdict::Pass
    }

    // The test of a group (section 7.3, step 10): its curb, then its face read from the mesh
    // and judged; a face that is no polygon or leaves the land is judged once more without
    // every vertex behind its curb that lies within 1 mm in both coordinates of the vertex kept
    // before it or of the first vertex.
    fn test(&mut self, g: &[usize]) -> (Verdict, Vec<Point>) {
        // the face is read into a buffer of the cut, and the polygon returned is a copy at its
        // own length
        let mut face = std::mem::take(&mut self.face);
        let result = self.test_face(g, &mut face);
        self.face = face;
        result
    }

    fn test_face(&mut self, g: &[usize], poly: &mut Vec<Point>) -> (Verdict, Vec<Point>) {
        let v = self.v;
        let pr = v.prof;
        let (side, p0) = (self.pieces[g[0]].side, self.pieces[g[0]].p0);
        let width = self.width_of(g);
        let least = if v.sides[side].dead || v.sides[side].rim.is_some() {
            pr.drive_width
        } else {
            pr.rect_width
        };
        if width < least {
            return (Verdict::Width, Vec::new());
        }
        if g.len() > 1 && width > 2 * pr.greatest_width {
            return (Verdict::TooWide, Vec::new());
        }
        if !self.m.cycle_poly(self.ph[g[0]], v.pts, poly) {
            return (Verdict::Polygon, Vec::new());
        }
        let mut keep = 1;
        if let Some(i) = poly.iter().position(|&q| q == p0) {
            poly.rotate_left(i);
        }
        // the face must hold the group's whole curb, from the start of its first piece to the
        // end of its last: the frontage that was counted is frontage of this polygon
        if (1..g.len()).all(|i| self.pieces[g[i - 1]].s1 == self.pieces[g[i]].s0) {
            let mut chain = std::mem::take(&mut self.chain);
            chain.clear();
            for &i in g {
                let pc = &self.pieces[i];
                let from = chain.len();
                v.chain(pc.side, pc.s0, pc.s1, &mut chain);
                chain[from] = pc.p0;
                let end = chain.len() - 1;
                chain[end] = pc.p1;
            }
            chain.dedup();
            let whole = poly.len() >= chain.len() && poly[..chain.len()] == chain[..];
            keep = chain.len();
            self.chain = chain;
            if !whole {
                return (Verdict::Polygon, poly.to_vec());
            }
        }
        let verdict = self.judge(g, poly);
        if matches!(verdict, Verdict::Polygon | Verdict::Outside) {
            let near = |a: Point, b: Point| (a[0] - b[0]).abs() <= 1 && (a[1] - b[1]).abs() <= 1;
            let keep = keep.min(poly.len());
            let mut q: Vec<Point> = poly[..keep].to_vec();
            for &p in &poly[keep..] {
                if !near(p, q[q.len() - 1]) && !near(p, q[0]) {
                    q.push(p);
                }
            }
            if q.len() < poly.len() && q.len() >= 3 {
                return (self.judge(g, &q), q);
            }
        }
        (verdict, poly.to_vec())
    }
}

// A free stretch of frontage with what stands at its ends.
type Stretch = (i64, i64, Bd, Bd);

// Cuts the stretches `holes` out of the stretches `free`; the ends beside a hole take the
// hole's end marks. `O(stretches x holes)`, one new list per hole: once per side of a cut.
fn cut_out(mut free: Vec<Stretch>, holes: &[Stretch]) -> Vec<Stretch> {
    for &(a, b, ba, bb) in holes {
        let mut left = Vec::with_capacity(free.len() + 1);
        for (x, y, bx, by) in free {
            if b <= x || a >= y {
                left.push((x, y, bx, by));
            } else {
                if a > x {
                    left.push((x, a, bx, ba));
                }
                if b < y {
                    left.push((b, y, bb, by));
                }
            }
        }
        free = left;
    }
    free.sort_by_key(|f| f.0);
    free
}

// Bends and narrow pieces on the boundaries `c` of one free stretch from `x` to `y` of side
// `si` (section 7.3, step 6). `O(e c)` for the side's `e` edges and `c` boundaries, then at
// most 64 rounds of `O(c)`.
fn tidy(v: &Prep, si: usize, c: &mut Vec<i64>, x: i64, y: i64) {
    let sd = &v.sides[si];
    let pr = v.prof;
    if sd.dead || sd.rim.is_some() {
        return;
    }
    // one piece takes a bend: no boundary lies strictly inside a run of bend edges that has
    // at most the greatest width of curb, so that the piece's side lines stand square to the
    // street before and after it
    let mut k0 = 0;
    while k0 < sd.edges.len() {
        if !v.bend_edge[sd.edges[k0]] {
            k0 += 1;
            continue;
        }
        let mut k1 = k0;
        while k1 + 1 < sd.edges.len() && v.bend_edge[sd.edges[k1 + 1]] {
            k1 += 1;
        }
        let (a0, a1) = (sd.arc[k0], sd.arc[k1 + 1]);
        if a1 - a0 <= pr.greatest_width {
            c.retain(|&b| b == x || b == y || !(b > a0 && b < a1));
        }
        k0 = k1 + 1;
    }
    // no piece under `W` is left to the clean-up: it joins its narrower neighbour on the
    // stretch at once (the earlier on a tie), and a joined piece of twice the least hashed
    // width or more is halved
    for _ in 0..64 {
        if c.len() <= 2 {
            break;
        }
        let Some(i) = (0..c.len() - 1).find(|&i| c[i + 1] - c[i] < pr.rect_width) else {
            break;
        };
        let left = (i > 0).then(|| c[i] - c[i - 1]);
        let right = (i + 2 < c.len()).then(|| c[i + 2] - c[i + 1]);
        let at = match (left, right) {
            (Some(l), Some(r)) if l <= r => i,
            (Some(_), None) => i,
            _ => i + 1,
        };
        c.remove(at);
        let (a, b) = (c[at - 1], c[at]);
        if b - a >= 2 * (pr.middle_width - pr.width_spread) {
            c.insert(at, a + (b - a) / 2);
        }
    }
}

// What outline edge `e` is of the unzoned curb of a cut's copy: a land edge flagged in `unzoned`.
// `O(1)`.
fn unzoned_curb(unzoned: &[UnzonedCurb], kind: &[EdgeKind], e: usize) -> UnzonedCurb {
    match kind[e] {
        EdgeKind::Land => unzoned.get(e).copied().unwrap_or_default(),
        _ => UnzonedCurb::No,
    }
}

/// Cuts one block into strips parcels, working round `v.built`: free parcels only, in side
/// and frontage order, large parcels not yet cut again. The built parcels' curb is cut out of
/// the frontage and nothing overlaps them; they do not change the skeleton.
///
/// `unzoned` flags the outline's land edges that are unzoned curb of a cut's copy (section
/// 20.3, step 2.1; empty: none). A run of curb returns between a live street edge and such an
/// edge is a *run's corner* (section 7.3, step 2): its returns stand still, and where the
/// outline turns left through them by more than 45 degrees (the streets meet at under 135
/// degrees) the skeleton puts no standing wall at them, so the street edge's end slides round
/// the return and on along the unzoned curb. Beside a turning circle's wide rim
/// ([`UnzonedCurb::WideRim`]) no corner is open. A block without unzoned curb is cut as before,
/// byte for byte.
pub(super) fn cut_rows(v: &Prep, unzoned: &[UnzonedCurb], st: &mut StripsStats) -> Vec<Parcel> {
    let n = v.pts.len();
    let ns = v.sides.len();
    let pr = v.prof;
    if ns == 0 {
        return Vec::new();
    }
    let (pts, kind, side_of) = (v.pts, v.kinds, &v.side_of);
    let dirs: Vec<Point> = (0..n).map(|j| sub(pts[(j + 1) % n], pts[j])).collect();
    let street = |j: usize| kind[j] == EdgeKind::Street;
    let curb_return = |j: usize| kind[j] == EdgeKind::CurbReturn;

    // Steps 2 and 3: the skeleton, grown once more if a shallow stretch gave up.
    let shallow = to_f64(2 * pr.rect_depth) / 2.0;
    let mut given = vec![false; n];
    let mut twice = false;
    // the outline edges no standing wall is put at (a run's open corner); made only when the
    // block has unzoned curb, so a block without stays byte for byte
    let mut slides: Vec<bool> = Vec::new();
    let (m, outline_he, strip_of) = loop {
        slides.clear();
        // which edges move: live street edges, and curb returns beside one
        let live: Vec<bool> = (0..n)
            .map(|j| street(j) && side_of[j] != NONE && !given[j])
            .collect();
        let mut strip_of: Vec<usize> = (0..n)
            .map(|j| if live[j] { side_of[j] } else { NONE })
            .collect();
        for j in 0..n {
            if !curb_return(j) || curb_return((j + n - 1) % n) {
                continue;
            }
            // a run of curb returns from j: the outranking live street beside it takes it
            let mut e = j;
            let mut len = 0;
            while curb_return(e) && len < n {
                e = (e + 1) % n;
                len += 1;
            }
            let (pe, ne) = ((j + n - 1) % n, e);
            let own = match (live[pe], live[ne]) {
                (true, true) => {
                    if side_of[pe] == side_of[ne] || v.outranks(side_of[pe], side_of[ne]) {
                        side_of[pe]
                    } else {
                        side_of[ne]
                    }
                }
                (true, false) => side_of[pe],
                (false, true) => side_of[ne],
                _ => NONE,
            };
            // a run's corner (section 7.3, step 2; round U5): a live street edge on one side,
            // unzoned curb on the other. Its returns stand still. Open (the outline turns left
            // from the one to the other by more than 45 degrees, in integers): no standing
            // wall is put at them, the street edge's end slides round them and then along the
            // unzoned curb by the rule as it stands. Closed: that rule puts the wall at the
            // street edge's own end, square to it. A wide rim's corner is closed at any turn.
            let beyond = unzoned_curb(unzoned, kind, if live[pe] { ne } else { pe });
            let own = if live[pe] != live[ne] && beyond != UnzonedCurb::No {
                let (c, d) = (cross(dirs[pe], dirs[ne]), dot(dirs[pe], dirs[ne]));
                if beyond != UnzonedCurb::WideRim && c > 0 && (d <= 0 || c > d) {
                    slides.resize(n, false);
                    for i in 0..len {
                        slides[(j + i) % n] = true;
                    }
                }
                NONE
            } else {
                own
            };
            for i in 0..len {
                strip_of[(j + i) % n] = own;
            }
        }
        let moves: Vec<bool> = strip_of.iter().map(|&s| s != NONE).collect();
        // on the test blocks a cut makes about 2 points and 5 to 8 half-edges per outline edge
        let mut m = Mesh::with_room(3 * n + 32, 8 * n + 64);
        let Ok((outline_he, etmax)) = skeleton(&mut m, pts, &moves, &slides, to_f64(pr.depth))
        else {
            st.skeleton_failed += 1;
            return Vec::new();
        };
        if !twice {
            // shallow blocks: a street edge whose whole face is shallower than half the
            // shallow-block limit and touches the face of an edge of another, outranking
            // side that runs more than 150 degrees from it gives up
            let mut any = false;
            for e in 0..n {
                if !live[e] || etmax[e] >= shallow {
                    continue;
                }
                let mut h = outline_he[e];
                let mut steps = 0;
                let mut faces = false;
                loop {
                    let t = m.twin[h];
                    if t != NONE {
                        let f = m.face[t];
                        if f < n
                            && live[f]
                            && side_of[f] != side_of[e]
                            && v.outranks(side_of[f], side_of[e])
                        {
                            let d = dot(dirs[e], dirs[f]);
                            if d < 0 && 4 * d * d > 3 * len2(dirs[e]) * len2(dirs[f]) {
                                faces = true;
                            }
                        }
                    }
                    h = m.next[h];
                    steps += 1;
                    if h == outline_he[e] || steps > m.len() {
                        break;
                    }
                }
                if faces {
                    given[e] = true;
                    any = true;
                }
            }
            twice = true;
            if any {
                st.grown_twice += 1;
                continue;
            }
        }
        break (m, outline_he, strip_of);
    };
    let live: Vec<bool> = (0..n).map(|j| street(j) && strip_of[j] != NONE).collect();
    let mut rows = Rows {
        v,
        m,
        n,
        curb: (0..n).map(|j| vec![(0i64, outline_he[j])]).collect(),
        maxlen: to_f64(pr.depth) * 1.5,
        piece_iv: vec![Vec::new(); ns],
        pieces: Vec::new(),
        ph: Vec::new(),
        built_box: v.built.iter().map(|b| bounds(&b.polygon)).collect(),
        rect: RectScratch::default(),
        front: Vec::new(),
        chain: Vec::new(),
        face: Vec::new(),
        backward: Vec::new(),
    };

    // Step 4, strips: the faces of one side, with the curb returns it took, become one face.
    for h in 0..rows.m.len() {
        let f = rows.m.face[h];
        rows.m.strip[h] = if f < n { strip_of[f] } else { NONE };
    }
    for h in 0..rows.m.len() {
        let t = rows.m.twin[h];
        let strip = rows.m.strip[h];
        if rows.m.dead[h] || t == NONE || strip == NONE || strip != rows.m.strip[t] {
            continue;
        }
        let (f, g) = (rows.m.face[h], rows.m.face[t]);
        let both = f < n && g < n;
        // the wall between two edges of one side goes, unless their directions differ by
        // more than 120 degrees: where a side faces itself across the block the wall stays
        // as the two rows' rear line (not on a dead-end side, nor on a rim)
        let round = v.sides[strip].dead || v.sides[strip].rim.is_some();
        let facing = both && !round && over_120_degrees(dirs[f], dirs[g]);
        // the wall between two legs of one side (two street edges on either side of a bend,
        // neither of them a bend edge) stays as well
        let apart = both
            && street(f)
            && street(g)
            && !v.bend_edge[f]
            && !v.bend_edge[g]
            && v.leg[f] != v.leg[g];
        if !facing && !apart {
            rows.m.delete(h);
        }
    }

    // Step 5, outward corners: the outranking side owns; the other side is cut by its own
    // side line at the foot of the far end of the wall between the two strips.
    let mut lo = vec![0i64; ns];
    let mut hi: Vec<i64> = v.sides.iter().map(|s| s.len).collect();
    let first_given =
        |sd: &super::prep::Side| sd.edges.iter().position(|&e| given[e]).map(|i| sd.arc[i]);
    let last_given = |sd: &super::prep::Side| {
        sd.edges
            .iter()
            .rposition(|&e| given[e])
            .map(|i| sd.arc[i + 1])
    };
    // (loser, cut at its start?, owner, the owner's edge at the corner)
    let mut cuts: Vec<(usize, bool, usize, usize)> = Vec::new();
    for ai in 0..ns {
        if v.sides[ai].closed {
            continue;
        }
        let la = v.sides[ai].edges[v.sides[ai].edges.len() - 1];
        let mut j = (la + 1) % n;
        let mut steps = 0;
        while curb_return(j) && steps < n {
            j = (j + 1) % n;
            steps += 1;
        }
        if !street(j) || side_of[j] == NONE || side_of[j] == ai {
            continue;
        }
        let bi = side_of[j];
        if v.sides[bi].edges[0] != j || !live[la] || !live[j] {
            continue;
        }
        if cross(dirs[la], dirs[j]) <= 0 {
            continue; // inward corner: nobody owns, nobody is cut
        }
        if v.sides[ai].rim.is_some() || v.sides[bi].rim.is_some() {
            continue; // a turning circle's fillet (`ROAD-149`): as at an inward corner
        }
        let a_owns = v.outranks(ai, bi);
        let (own, lose) = if a_owns { (ai, bi) } else { (bi, ai) };
        // far end of the wall between the two strips, from the loser's corner vertex
        let mut far = NONE;
        let mm = &rows.m;
        let lim = mm.len();
        let mut steps = 0;
        let between =
            |h: usize| mm.kind[h] != K_CURB && mm.twin[h] != NONE && mm.strip[mm.twin[h]] == own;
        if a_owns {
            let mut h = mm.prev[rows.curb[j][0].1];
            while steps < lim && between(h) {
                far = mm.from[h];
                h = mm.prev[h];
                steps += 1;
            }
        } else {
            let mut h = mm.next[rows.curb[la][rows.curb[la].len() - 1].1];
            while steps < lim && between(h) {
                far = mm.to[h];
                h = mm.next[h];
                steps += 1;
            }
        }
        if far == NONE {
            continue;
        }
        // foot of the far point on the loser's curb, as a length along it (floating point,
        // rounded to a whole millimetre once)
        let f = mm.p(far);
        let sd = &v.sides[lose];
        let mut best = (INF, 0i64);
        for (kk, &e) in sd.edges.iter().enumerate() {
            let (a, b) = v.edge(e);
            let (a, b) = (fp(a), fp(b));
            let w = fsub(b, a);
            let t = clamp01(fdot(fsub(f, a), w) / fdot(w, w));
            let d = flen(fsub(fadd(a, fmul(w, t)), f));
            if d < best.0 {
                let along = round_to_i64(t * to_f64(sd.arc[kk + 1] - sd.arc[kk]));
                best = (d, sd.arc[kk] + along);
            }
        }
        // never further along the other street than the profile depth, nor past the end of
        // the loser's frontage that is still live at this corner
        let s = if a_owns {
            let run = first_given(sd).unwrap_or(sd.len);
            best.1.clamp(0, sd.len).min(pr.depth).min(run)
        } else {
            let run = last_given(sd).unwrap_or(0);
            best.1.clamp(0, sd.len).max(sd.len - pr.depth).max(run)
        };
        if a_owns {
            lo[lose] = s;
        } else {
            hi[lose] = s;
        }
        cuts.push((lose, a_owns, own, if a_owns { la } else { j }));
    }
    for s in 0..ns {
        let sd = &v.sides[s];
        let len = sd.len;
        if (lo[s] > 0 || hi[s] < len) && hi[s] - lo[s] < pr.rect_width {
            // what is left is under `W`: the corner owners take it all (two owners: half each)
            if lo[s] > 0 && hi[s] < len {
                let mid = lo[s] + (hi[s] - lo[s]) / 2;
                lo[s] = mid;
                hi[s] = mid;
            } else if lo[s] > 0 && first_given(sd).unwrap_or(len) == len {
                lo[s] = len;
            } else if hi[s] < len && last_given(sd).unwrap_or(0) == 0 {
                hi[s] = 0;
            }
        }
    }
    for &(lose, at_start, own, owner_edge) in &cuts {
        let sd = &v.sides[lose];
        let s = if at_start { lo[lose] } else { hi[lose] };
        if (at_start && s == 0) || (!at_start && s == sd.len) {
            continue;
        }
        let Some((g, he, hs)) = rows.node_at(lose, s, None, true) else {
            continue;
        };
        // the loser's own side line at the cut point, across its strip to the first wall
        let a = if at_start { he } else { rows.m.prev[hs] };
        let u = rows.square(lose, s);
        let org = rows.m.p(g);
        // the whole live frontage at this corner is taken: its face joins the owner's as it is
        let whole = if at_start {
            s == sd.len || first_given(sd) == Some(s)
        } else {
            s == 0 || last_given(sd) == Some(s)
        };
        if !whole {
            let Some((_, b)) = rows.cast(a, g, org, fp(u)) else {
                if at_start {
                    lo[lose] = 0;
                } else {
                    hi[lose] = sd.len;
                }
                continue;
            };
            // the cut may already be there as a wall (the loser's whole face is the corner, or
            // the other owner's cut ends at the same two points): then nothing is added
            if !rows.already_wall(a, b) {
                rows.add_chord(a, b, &[], lose);
            }
        }
        // the corner's side of the cut joins the owner's strip: the wall between them goes
        let start = if at_start { he } else { hs };
        let mut del = Vec::new();
        let mut h = start;
        let mut steps = 0;
        loop {
            let t = rows.m.twin[h];
            if t != NONE && rows.m.kind[h] == K_ARC && rows.m.strip[t] == own {
                // not the wall to a row of the owner that faces the corner from across the
                // block (a street edge of the owner more than 120 degrees from its edge at
                // the corner): that wall is those parcels' rear
                let f = rows.m.face[t];
                let across = f < n && street(f) && over_120_degrees(dirs[f], dirs[owner_edge]);
                if !across {
                    del.push(h);
                }
            }
            h = rows.m.next[h];
            steps += 1;
            if h == start || steps > rows.m.len() {
                break;
            }
        }
        for h in del {
            if !rows.m.dead[h] {
                rows.m.delete(h);
            }
        }
        let mut h = start;
        let mut steps = 0;
        loop {
            rows.m.strip[h] = own;
            h = rows.m.next[h];
            steps += 1;
            if h == start || steps > rows.m.len() {
                break;
            }
        }
        // the cut point is read here, so it is rounded now if it was made by a side line
        rows.m.lattice(g, pts);
    }

    // Step 6, free frontage and pieces.
    // boundaries that get a side line: (side, length along it, what stands there)
    let mut bds: Vec<(usize, i64, Bd)> = Vec::new();
    let mut c: Vec<i64> = Vec::new();
    // the live corner marks of one side: (corner point, rounding's first, its last) as
    // lengths along the side, with the corner point and the bisector for those found
    let mut found: Vec<(i64, i64, i64, Point, Point)> = Vec::new();
    let mut corner_marks: Vec<(i64, i64, i64)> = Vec::new();
    for si in 0..ns {
        let sd = &v.sides[si];
        let (cs, ce) = (lo[si], hi[si]);
        if cs >= ce {
            continue;
        }
        let mut holes: Vec<Stretch> = Vec::new();
        for (kk, &e) in sd.edges.iter().enumerate() {
            if given[e] {
                holes.push((sd.arc[kk], sd.arc[kk + 1], Bd::End, Bd::End));
            }
        }
        let mut free = cut_out(vec![(cs, ce, Bd::End, Bd::End)], &holes);
        if !v.built.is_empty() {
            holes.clear();
            for (a, b, pa, pb, ua, ub) in v.built_ranges(si) {
                if a < b {
                    holes.push((a, b, Bd::Built(pa, ua), Bd::Built(pb, ub)));
                }
            }
            free = cut_out(free, &holes);
        }
        // a live outer street corner (`PARCEL-80`, rule 4) is a boundary of its side, as a
        // built parcel's corner of no width: the free frontage is parted at the corner point
        // and the side line there runs along the bisector to the strip's rear (step 8). Rule
        // 2's frontage of `W` before and after the rounding is counted here to the free
        // frontage's ends (the side's cut points of step 5) and from the mark before; the
        // mark's liveness otherwise is the block's (`Prep::marks`). `O(m e)` for `m` marks on
        // a side of `e` edges.
        found.clear();
        for m in v.marks.iter().filter(|m| m.side as usize == si) {
            let at = |vertex: u32| v.arc_of(si, vertex as usize);
            if let (Some(s), Some(s0), Some(s1)) = (at(m.at), at(m.first), at(m.last))
                && s0 <= s
                && s <= s1
            {
                found.push((s, s0, s1, pts[m.at as usize], m.bisector));
            }
        }
        found.sort_unstable();
        corner_marks.clear();
        holes.clear();
        let mut from = cs;
        for &(s, s0, s1, p, u) in &found {
            if s0 - from >= pr.rect_width && ce - s1 >= pr.rect_width {
                let b = Bd::Built(p, Some(u));
                holes.push((s, s, b, b));
                corner_marks.push((s, s0, s1));
                from = s1;
            }
        }
        if !holes.is_empty() {
            free = cut_out(free, &holes);
        }
        let whole = sd.closed && free.len() == 1 && free[0].0 == 0 && free[0].1 == sd.len;
        for &(x, y, bx, by) in &free {
            if x >= y {
                continue;
            }
            c.clear();
            c.push(x);
            if let Some(centre) = sd.rim {
                // a turning circle's rim (`ROAD-149`): equal pieces, no hashed width
                let pieces = rim::count(v, si, centre, (x, y));
                c.extend((1..pieces).map(|k| x + (y - x) * k / pieces));
            } else if sd.dead {
                // the end of a dead-end road: halved when it has 10 m of curb or more
                let mid = sd.len / 2;
                if sd.len >= 2 * pr.drive_width && mid > x && mid < y {
                    c.push(mid);
                }
            } else if bx.corner().is_some() || by.corner().is_some() {
                // beside a corner mark the hashed widths run from the rounding's end, keyed by
                // the corner point, so the piece at the corner is one hashed width of its leg
                // and its half of the rounding (`PARCEL-80`, rule 4)
                let x2 = (corner_marks.iter().find(|m| m.0 == x && bx.corner().is_some())).map_or(x, |m| m.2);
                let y2 = (corner_marks.iter().find(|m| m.0 == y && by.corner().is_some())).map_or(y, |m| m.1);
                if x2 < y2 {
                    v.boundaries_beside_built(si, (x2, y2), bx.corner(), by.corner(), &mut c);
                }
            } else {
                v.boundaries(si, x, y, &mut c);
            }
            c.push(y);
            tidy(v, si, &mut c, x, y);
            rows.widen_beside_rim(si, &mut c, [bx == Bd::End && x == 0, by == Bd::End && y == sd.len]);
            let last = c.len() - 2;
            // a side line between two pieces: square to the curb, on a rim away from its centre,
            // as a boundary with a direction of its own (the corner mark's)
            let between = |s: i64| match sd.rim {
                Some(centre) => {
                    let p = v.at(si, s).0;
                    Bd::Built(p, Some(rim::radial(p, centre, pr)))
                }
                None => Bd::Cut,
            };
            for (wi, w) in c.windows(2).enumerate() {
                let inner = |b: Bd| if whole { Bd::Cut } else { b };
                let b0 = if wi == 0 { inner(bx) } else { between(w[0]) };
                let b1 = if wi == last { inner(by) } else { between(w[1]) };
                let p0 = b0.corner().unwrap_or_else(|| v.at(si, w[0]).0);
                let p1 = b1.corner().unwrap_or_else(|| v.point_at(si, w[1]));
                if wi == 0 && b0 != Bd::End {
                    bds.push((si, w[0], b0));
                }
                if b1 != Bd::End && !(whole && wi == last) {
                    bds.push((si, w[1], b1));
                }
                rows.pieces.push(Piece {
                    side: si,
                    s0: w[0],
                    s1: w[1],
                    p0,
                    p1,
                    b0,
                    b1,
                });
            }
        }
    }
    if rows.pieces.is_empty() {
        return Vec::new();
    }
    for p in &rows.pieces {
        rows.piece_iv[p.side].push((p.s0, p.s1));
    }
    // a closed side's end is its start
    let wrap = |si: usize, s: i64| {
        if v.sides[si].closed && s >= v.sides[si].len {
            0
        } else {
            s
        }
    };
    // every curb point first, then the walls
    for &(si, s, b) in &bds {
        rows.node_at(si, wrap(si, s), b.corner(), true);
    }
    for i in 0..rows.pieces.len() {
        let (side, s0) = (rows.pieces[i].side, rows.pieces[i].s0);
        rows.node_at(side, s0, None, true);
    }

    // Step 7, built parcels' points: each vertex of a built parcel that lies within the point
    // snap of a wall becomes a point of that wall, at its own exact position.
    let mut built_pid: BTreeMap<Point, usize> = BTreeMap::new();
    if !v.built.is_empty() {
        let mut order: Vec<usize> = (0..v.built.len()).collect();
        order.sort_by(|&a, &b| v.built[a].polygon.cmp(&v.built[b].polygon));
        for pi in order {
            for &w in &v.built[pi].polygon {
                if built_pid.contains_key(&w) {
                    continue;
                }
                let wf = fp(w);
                let m = &mut rows.m;
                for h in 0..m.len() {
                    if m.dead[h] || m.kind[h] == K_CURB {
                        continue;
                    }
                    let t = m.twin[h];
                    if t != NONE && t < h {
                        continue;
                    }
                    let (fa, fb) = (m.find(m.from[h]), m.find(m.to[h]));
                    let (a, b) = (m.pos[fa], m.pos[fb]);
                    if wf[0] < fmin(a[0], b[0]) - 2.0
                        || wf[0] > fmax(a[0], b[0]) + 2.0
                        || wf[1] < fmin(a[1], b[1]) - 2.0
                        || wf[1] > fmax(a[1], b[1]) + 2.0
                    {
                        continue;
                    }
                    if flen(fsub(wf, a)) <= POINT_SNAP_MM {
                        if m.lat[fa].is_none() {
                            m.lat[fa] = Some(w);
                        }
                        built_pid.insert(w, fa);
                        break;
                    }
                    if flen(fsub(wf, b)) <= POINT_SNAP_MM {
                        if m.lat[fb].is_none() {
                            m.lat[fb] = Some(w);
                        }
                        built_pid.insert(w, fb);
                        break;
                    }
                    let d = fsub(b, a);
                    let l2 = fdot(d, d);
                    if l2 <= 0.0 {
                        continue;
                    }
                    let tt = fdot(fsub(wf, a), d) / l2;
                    if tt <= 0.0 || tt >= 1.0 {
                        continue;
                    }
                    if flen(fsub(fadd(a, fmul(d, tt)), wf)) <= POINT_SNAP_MM {
                        let pid = m.pt(wf, NONE, Some(w));
                        m.split(h, pid);
                        built_pid.insert(w, pid);
                        break;
                    }
                }
            }
        }
    }

    // Step 8, side lines.
    let mut chords: Vec<Chord> = Vec::new();
    let mut chord_at: BTreeMap<(usize, i64), usize> = BTreeMap::new();
    for &(si, s, b) in &bds {
        let s = wrap(si, s);
        if chord_at.contains_key(&(si, s)) {
            continue;
        }
        let Some((p, a, _)) = rows.node_at(si, s, None, false) else {
            continue;
        };
        let strip = rows.m.strip[a];
        let org = rows.m.p(p);
        // (half-edges, far point, through points)
        let mut made: Option<(Vec<usize>, usize, Vec<usize>)> = None;
        if let Bd::Built(corner, Some(u)) = b {
            // beside a built parcel the line runs along the built parcel's own edge
            let w1 = [corner[0] + u[0], corner[1] + u[1]];
            if let Some(&wp) = built_pid.get(&w1)
                && let Some(bh) = rows.ending_at(a, wp)
            {
                let q = rows.m.to[bh];
                made = Some((rows.add_chord(a, bh, &[], strip), q, Vec::new()));
            }
            if made.is_none()
                && let Some((q, bh)) = rows.cast(a, p, org, fp(u))
            {
                // through the edge's far corner when that lies inside the strip
                if flen(fp(u)) + 1.0 < flen(fsub(rows.m.p(q), org)) {
                    let via = rows.m.pt(fp(w1), NONE, Some(w1));
                    made = Some((rows.add_chord(a, bh, &[via], strip), q, vec![via]));
                } else {
                    made = Some((rows.add_chord(a, bh, &[], strip), q, Vec::new()));
                }
            }
        } else {
            let u = rows.square(si, s);
            if let Some((q, bh)) = rows.cast(a, p, org, fp(u)) {
                made = Some((rows.add_chord(a, bh, &[], strip), q, Vec::new()));
            }
        }
        match made {
            Some((hs, q, vias)) => {
                chord_at.insert((si, s), chords.len());
                chords.push(Chord {
                    p,
                    vias,
                    q,
                    side: si,
                    s,
                    hs,
                });
            }
            None => st.no_rear += 1,
        }
    }
    // each piece's side line at its end (shared with the next piece) and at its start; lines
    // at strip ends are added later
    let mut pc1: Vec<usize> = Vec::with_capacity(rows.pieces.len());
    let mut pc0: Vec<usize> = Vec::with_capacity(rows.pieces.len());
    for p in &rows.pieces {
        let at = |s: i64| chord_at.get(&(p.side, s)).copied().unwrap_or(NONE);
        pc1.push(if p.b1 != Bd::End {
            at(wrap(p.side, p.s1))
        } else {
            NONE
        });
        pc0.push(if p.b0 != Bd::End { at(p.s0) } else { NONE });
    }

    // Step 9, groups: pieces whose curbs lie on one face.
    for i in 0..rows.pieces.len() {
        let (side, s0) = (rows.pieces[i].side, rows.pieces[i].s0);
        let h = rows.node_at(side, s0, None, false).map_or(NONE, |x| x.2);
        rows.ph.push(h);
    }
    let mut groups: Vec<Vec<usize>> = Vec::new();
    {
        let mut names: Vec<usize> = Vec::new();
        for i in 0..rows.pieces.len() {
            let h = rows.ph[i];
            if h == NONE {
                continue;
            }
            let name = rows.m.cycle_name(h);
            match groups.last_mut() {
                Some(g)
                    if names.last() == Some(&name)
                        && rows.pieces[g[0]].side == rows.pieces[i].side =>
                {
                    g.push(i)
                }
                _ => {
                    groups.push(vec![i]);
                    names.push(name);
                }
            }
        }
        // a closed side's first and last piece may share a face
        let k = groups.len();
        if k >= 2
            && names[0] == names[k - 1]
            && rows.pieces[groups[0][0]].side == rows.pieces[groups[k - 1][0]].side
        {
            let first = groups.remove(0);
            groups[k - 2].extend(first);
        }
    }

    // Step 10, the test of every group.
    let mut res: Vec<(Verdict, Vec<Point>)> = groups.iter().map(|g| rows.test(g)).collect();

    // Step 11, clean-up by joining: a failing group joins a neighbour on its street across a
    // side line if the joined group passes.
    for _round in 0..4 {
        let mut changed = false;
        let mut gi = 0;
        while gi < groups.len() {
            if res[gi].0 == Verdict::Pass {
                gi += 1;
                continue;
            }
            // neighbours across a side line: (width, group, the side line between, before?)
            let mut cand: Vec<(i64, usize, usize, bool)> = Vec::with_capacity(2);
            let first = &rows.pieces[groups[gi][0]];
            let last_i = groups[gi][groups[gi].len() - 1];
            if gi > 0 {
                let pg = &groups[gi - 1];
                let li = pg[pg.len() - 1];
                let lp = &rows.pieces[li];
                if lp.side == first.side && pc1[li] != NONE && lp.s1 == first.s0 {
                    cand.push((rows.width_of(pg), gi - 1, pc1[li], true));
                }
            }
            if gi + 1 < groups.len() {
                let ng = &groups[gi + 1];
                let lp = &rows.pieces[last_i];
                let np = &rows.pieces[ng[0]];
                if lp.side == np.side && pc1[last_i] != NONE && lp.s1 == np.s0 {
                    cand.push((rows.width_of(ng), gi + 1, pc1[last_i], false));
                }
            }
            // a failing neighbour before a passing one, then the narrower
            cand.sort_unstable();
            cand.sort_by_key(|c| res[c.1].0 == Verdict::Pass);
            for (w, oj, ci, before) in cand {
                if w + rows.width_of(&groups[gi]) > 2 * pr.greatest_width {
                    continue;
                }
                // take the side line away, test the joined face, put it back if that fails
                for &h in &chords[ci].hs {
                    rows.m.delete(h);
                }
                let (lead, tail) = if before { (oj, gi) } else { (gi, oj) };
                let joined: Vec<usize> = groups[lead]
                    .iter()
                    .chain(groups[tail].iter())
                    .copied()
                    .collect();
                let t = rows.test(&joined);
                let mut merge = t.0 == Verdict::Pass;
                if merge {
                    st.joins += 1;
                    changed = true;
                } else {
                    let ch = &chords[ci];
                    let (cside, cs, cq) = (ch.side, ch.s, ch.q);
                    let a = rows.node_at(cside, cs, None, false).map(|x| x.1);
                    let bh = a.and_then(|a| rows.ending_at(a, cq));
                    if let (Some(a), Some(bh)) = (a, bh) {
                        let strip = rows.m.strip[a];
                        let vias = std::mem::take(&mut chords[ci].vias);
                        chords[ci].hs = rows.add_chord(a, bh, &vias, strip);
                        chords[ci].vias = vias;
                    } else {
                        // the wall could not be put back: the two groups stay one face and
                        // are tested as one
                        merge = true;
                    }
                }
                if merge {
                    let (a, b) = (gi.min(oj), gi.max(oj));
                    groups[a] = joined;
                    res[a] = t;
                    groups.remove(b);
                    res.remove(b);
                    gi = a;
                    break;
                }
            }
            gi += 1;
        }
        if !changed {
            break;
        }
    }

    // Step 12, flat rears: where the rear between a parcel's two side lines bulges away from
    // the street by 50 mm to 3 m, the parcel is cut straight from one side line's end to the
    // other's (the land beyond stays unbuilt), if it still passes every test. Only a rear whose
    // every edge has land of no strip beyond it (the growth limit, a standing edge) is cut so
    // (round S1, fix A): at a wall shared with another strip's face the row behind ends on that
    // wall, and a straight cut would leave land between the two rows' rears in no parcel.
    for gi in 0..groups.len() {
        if res[gi].0 != Verdict::Pass {
            continue;
        }
        let g = &groups[gi];
        let (c0, c1) = (pc0[g[0]], pc1[g[g.len() - 1]]);
        if c0 == NONE || c1 == NONE || c0 == c1 {
            continue;
        }
        let m = &rows.m;
        let a = chords[c1].hs[chords[c1].hs.len() - 1];
        let back = m.twin[chords[c0].hs[chords[c0].hs.len() - 1]];
        if m.dead[a] || back == NONE || m.dead[back] {
            continue;
        }
        let b = m.prev[back];
        let (q1, q0) = (m.p(m.to[a]), m.p(m.to[b]));
        let l = flen(fsub(q0, q1));
        if l < 1.0 {
            continue;
        }
        // the rear from q1 to q0: every point between must lie beyond the straight line
        let mut h = m.next[a];
        let mut steps = 0;
        let (mut ok, mut far, mut count) = (true, 0.0f64, 0);
        // the land beyond the rear's edge `e` is in a strip's face: the wall is shared
        let shared = |e: usize| {
            let t = m.twin[e];
            t != NONE && !m.dead[t] && m.strip[t] != NONE
        };
        if shared(b) {
            continue;
        }
        while h != b && steps < m.len() {
            if shared(h) {
                ok = false;
                break;
            }
            let x = m.p(m.to[h]);
            let beyond = -fcross(fsub(q0, q1), fsub(x, q1)) / l;
            if beyond < -0.5 {
                ok = false;
                break;
            }
            far = fmax(far, beyond);
            count += 1;
            h = m.next[h];
            steps += 1;
        }
        if !ok || h != b || count == 0 || far < FLAT_REAR_LEAST_MM || far > FLAT_REAR_MM {
            continue;
        }
        let strip = m.strip[a];
        let hs = rows.add_chord(a, b, &[], strip);
        let t = rows.test(g);
        if t.0 == Verdict::Pass {
            res[gi] = t;
            st.flat_rears += 1;
        } else {
            for h in hs {
                rows.m.delete(h);
            }
        }
    }

    // Step 13, the last resort: a group that fails as a polygon, for the land's edge or
    // against a built parcel (a) gets a side line square to the street at a strip end that has
    // none, and (b) is cut straight across between its two straight side lines at the greatest
    // depth, in whole millimetres, at which it passes.
    let mut dirty = false;
    let mut curb: Vec<Point> = Vec::new();
    for gi in 0..groups.len() {
        if !res[gi].0.mendable() {
            continue;
        }
        let g = groups[gi].clone();
        let (fi, li) = (g[0], g[g.len() - 1]);
        let mut added = false;
        for at_end in [false, true] {
            let pi = if at_end { li } else { fi };
            let piece = &rows.pieces[pi];
            let side = piece.side;
            let sd = &v.sides[side];
            if sd.closed {
                continue;
            }
            let (bd, s, have) = if at_end {
                (piece.b1, piece.s1, pc1[pi])
            } else {
                (piece.b0, piece.s0, pc0[pi])
            };
            let at_side_end = if at_end { s == sd.len } else { s == 0 };
            if bd != Bd::End || have != NONE || !at_side_end {
                continue;
            }
            let Some((pid, he, hs)) = rows.node_at(side, s, None, false) else {
                continue;
            };
            let a = if at_end { he } else { rows.m.prev[hs] };
            let e = if at_end {
                sd.edges[sd.edges.len() - 1]
            } else {
                sd.edges[0]
            };
            let (ea, eb) = v.edge(e);
            let d = sub(eb, ea);
            let org = rows.m.p(pid);
            let Some((q, bh)) = rows.cast(a, pid, org, fp([-d[1], d[0]])) else {
                continue;
            };
            if rows.already_wall(a, bh) {
                continue;
            }
            let strip = rows.m.strip[if at_end { he } else { hs }];
            let hsn = rows.add_chord(a, bh, &[], strip);
            chords.push(Chord {
                p: pid,
                vias: Vec::new(),
                q,
                side,
                s,
                hs: hsn,
            });
            if at_end {
                pc1[pi] = chords.len() - 1;
            } else {
                pc0[pi] = chords.len() - 1;
            }
            added = true;
            dirty = true;
        }
        if added {
            res[gi] = rows.test(&g);
            if res[gi].0 == Verdict::Pass {
                st.last_resorts += 1;
                continue;
            }
            if !res[gi].0.mendable() {
                continue;
            }
        }
        let (c0, c1) = (pc0[fi], pc1[li]);
        if c0 == NONE
            || c1 == NONE
            || c0 == c1
            || !chords[c0].vias.is_empty()
            || !chords[c1].vias.is_empty()
        {
            continue;
        }
        if chords[c0]
            .hs
            .iter()
            .chain(chords[c1].hs.iter())
            .any(|&h| rows.m.dead[h])
        {
            continue;
        }
        let (p0f, q0f) = (rows.m.p(chords[c0].p), rows.m.p(chords[c0].q));
        let (p1f, q1f) = (rows.m.p(chords[c1].p), rows.m.p(chords[c1].q));
        let (l0, l1) = (flen(fsub(q0f, p0f)), flen(fsub(q1f, p1f)));
        let deepest = floor_to_i64(fmin(l0, l1) - 3.0);
        // the rectangle tested is up to 1 mm deeper than `D` and the two new points are
        // rounded: 3 mm more
        let least = pr.rect_depth + 3;
        if deepest <= least {
            continue;
        }
        let (first, last) = (&rows.pieces[fi], &rows.pieces[li]);
        curb.clear();
        v.chain(first.side, first.s0, last.s1, &mut curb);
        curb[0] = first.p0;
        let end = curb.len() - 1;
        curb[end] = last.p1;
        curb.dedup();
        let curb_len = curb.len();
        // the point at depth `rho` along a side line from `p` to `q` of length `l`
        let at = |p: F2, q: F2, l: f64, rho: i64| -> Point {
            let x = fadd(p, fmul(fsub(q, p), to_f64(rho) / l));
            [round_to_i64(x[0]), round_to_i64(x[1])]
        };
        let mut passes = |rows: &mut Rows, rho: i64| {
            curb.truncate(curb_len);
            curb.push(at(p1f, q1f, l1, rho));
            curb.push(at(p0f, q0f, l0, rho));
            rows.judge(&g, &curb) == Verdict::Pass
        };
        if !passes(&mut rows, least) {
            continue;
        }
        let (mut lo_d, mut hi_d) = (least, deepest);
        if passes(&mut rows, deepest) {
            lo_d = deepest;
        } else {
            while hi_d - lo_d > 1 {
                let mid = lo_d + (hi_d - lo_d) / 2;
                if passes(&mut rows, mid) {
                    lo_d = mid;
                } else {
                    hi_d = mid;
                }
            }
        }
        let depth = lo_d;
        // put the two points on the side lines and the rear between them: the part of the
        // side line that holds the depth, 2 mm clear of its ends, is split there
        let split_at = |rows: &mut Rows, hs: &mut Vec<usize>, x: Point| -> Option<(usize, usize)> {
            let rho = to_f64(depth);
            let mut acc = 0.0;
            for i in 0..hs.len() {
                let h = hs[i];
                let len = flen(fsub(rows.m.p(rows.m.to[h]), rows.m.p(rows.m.from[h])));
                if rho > acc + 2.0 && rho < acc + len - 2.0 {
                    let pid = rows.m.pt(fp(x), NONE, Some(x));
                    let h2 = rows.m.split(h, pid);
                    hs.insert(i + 1, h2);
                    return Some((h, h2));
                }
                acc += len;
            }
            None
        };
        let mut hs1 = std::mem::take(&mut chords[c1].hs);
        let cut1 = split_at(&mut rows, &mut hs1, at(p1f, q1f, l1, depth));
        chords[c1].hs = hs1;
        let Some((ha, _)) = cut1 else {
            continue;
        };
        dirty = true;
        let mut hs0 = std::mem::take(&mut chords[c0].hs);
        let cut0 = split_at(&mut rows, &mut hs0, at(p0f, q0f, l0, depth));
        chords[c0].hs = hs0;
        let Some((_, h2)) = cut0 else {
            continue;
        };
        let hb = rows.m.twin[h2];
        let strip = rows.m.strip[ha];
        let hs = rows.add_chord(ha, hb, &[], strip);
        let t = rows.test(&g);
        if t.0 == Verdict::Pass {
            res[gi] = t;
            st.last_resorts += 1;
        } else {
            for h in hs {
                rows.m.delete(h);
            }
        }
    }
    // new points on shared side lines change the neighbours' polygons: every passing parcel
    // is read from the mesh and tested once more
    if dirty {
        for gi in 0..groups.len() {
            if res[gi].0 == Verdict::Pass {
                res[gi] = rows.test(&groups[gi]);
            }
        }
    }

    // Step 15, output in side and frontage order; a parcel that overlaps an earlier one is
    // dropped (this happens only where rounding moved a point across a wall).
    let mut out: Vec<Parcel> = Vec::with_capacity(groups.len());
    let mut boxes: Vec<[i64; 4]> = Vec::with_capacity(groups.len());
    let mut line = CutScratch::default();
    for (g, (verdict, mut poly)) in groups.iter().zip(res) {
        if verdict != Verdict::Pass {
            st.unbuilt += 1;
            st.not_polygon += (verdict == Verdict::Polygon) as u32;
            continue;
        }
        // a rim lot is cut straight across behind its house (`ROAD-149`); the land beyond is in no
        // parcel, and the cut only takes land off, so what it leaves is judged once more alone
        if v.sides[rows.pieces[g[0]].side].rim.is_some()
            && let Some(cut) = rim::cut_back(&poly, rows.pieces[g[g.len() - 1]].p1, pr, &mut line)
            && rows.judge(g, &cut) == Verdict::Pass
        {
            poly = cut;
        }
        let bb = bounds(&poly);
        let clash = (0..out.len())
            .any(|j| !boxes_apart(&bb, &boxes[j]) && polygons_overlap(&poly, &out[j].polygon));
        if clash {
            st.dropped += 1;
            continue;
        }
        let first = &rows.pieces[g[0]];
        boxes.push(bb);
        out.push(Parcel {
            polygon: poly,
            kind: v.kind_on(first.side),
            anchor: v.sides[first.side].start,
            front_start: first.s0,
            front_end: first.s0 + rows.width_of(g),
            pieces: g.len() as u32,
        });
    }
    out
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    // The bend and narrow-piece rules on the boundaries of a whole side, for the tests of the
    // preparation.
    pub(in crate::simulation::parcels::strips) fn tidy_for_tests(v: &Prep, c: &mut Vec<i64>) {
        let (x, y) = (c[0], c[c.len() - 1]);
        tidy(v, 0, c, x, y);
    }

    #[test]
    fn the_width_at_the_building_line_is_measured_in_the_chords_frame() {
        // a 30 x 40 m rectangle on its curb: 30 m wide at any depth it reaches
        let poly = [[0, 0], [30_000, 0], [30_000, 40_000], [0, 40_000]];
        let (w, l) = width_at(&poly, poly[0], poly[1], 18_000).expect("reaches the line");
        assert_eq!((w, l), (30_000 * 30_000, 30_000));
        assert_eq!(width_at(&poly, poly[0], poly[1], 40_001), None);
        // a triangle narrows towards its rear: 30 m of curb, 12 m wide at 18 m of 30 m depth
        let wedge = [[0, 0], [30_000, 0], [15_000, 30_000]];
        let (w, l) = width_at(&wedge, wedge[0], wedge[1], 18_000).expect("reaches the line");
        assert_eq!((w / l, l), (12_000, 30_000));
    }

    #[test]
    fn stretches_cut_out_of_frontage_keep_their_end_marks() {
        let free = vec![(0, 100, Bd::End, Bd::End)];
        let built = Bd::Built([1, 2], None);
        let holes = [(40, 60, built, built), (90, 120, Bd::End, Bd::End)];
        assert_eq!(
            cut_out(free, &holes),
            vec![(0, 40, Bd::End, built), (60, 90, built, Bd::End)]
        );
    }
}
