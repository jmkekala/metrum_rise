// SPDX-License-Identifier: GPL-3.0-or-later

//! The strips' half-edge mesh and the floating-point operations the strips may use
//! (`docs/parcels.md` sections 7.4 and 12).
//!
//! Every wall point of a block is one point of the mesh. It is computed once in 64-bit floating
//! point and rounded once to the millimetre lattice; a parcel is a face of the mesh, so
//! neighbours share their vertices exactly.
//!
//! **Floating point.** The strips' files use only `+ - * /`, square root, comparisons and the
//! conversions named here ([`fp`], [`to_f64`], [`round_to_i64`], [`floor_to_i64`]). These are
//! defined bit for bit by IEEE 754, so a block gives the same mesh on every platform. No fused
//! multiply-add, no power, no trigonometric or other library call.

use crate::simulation::parcels::geom::orient;
use crate::simulation::parcels::types::Point;
use std::cmp::Ordering;

/// "No point", "no half-edge", "no edge".
pub(super) const NONE: usize = usize::MAX;

/// A point or vector in floating point, in millimetres.
pub(super) type F2 = [f64; 2];

#[inline]
pub(super) fn fsub(a: F2, b: F2) -> F2 {
    [a[0] - b[0], a[1] - b[1]]
}
#[inline]
pub(super) fn fadd(a: F2, b: F2) -> F2 {
    [a[0] + b[0], a[1] + b[1]]
}
#[inline]
pub(super) fn fmul(a: F2, s: f64) -> F2 {
    [a[0] * s, a[1] * s]
}
#[inline]
pub(super) fn fdot(a: F2, b: F2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
#[inline]
pub(super) fn fcross(a: F2, b: F2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
#[inline]
pub(super) fn flen(a: F2) -> f64 {
    (a[0] * a[0] + a[1] * a[1]).sqrt()
}

/// Integer to floating point: exact, since coordinates and lengths are far under `2^53`.
#[inline]
pub(super) fn to_f64(v: i64) -> f64 {
    v as f64
}

/// A lattice point in floating point (exact).
#[inline]
pub(super) fn fp(p: Point) -> F2 {
    [to_f64(p[0]), to_f64(p[1])]
}

/// The absolute value, by a comparison.
#[inline]
pub(super) fn fabs(x: f64) -> f64 {
    if x < 0.0 { -x } else { x }
}

/// The greater of two numbers, by a comparison (neither is ever not-a-number here).
#[inline]
pub(super) fn fmax(a: f64, b: f64) -> f64 {
    if b > a { b } else { a }
}

/// The smaller of two numbers, by a comparison.
#[inline]
pub(super) fn fmin(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

/// Order of two numbers; equal when neither is smaller.
#[inline]
pub(super) fn fcmp(a: f64, b: f64) -> Ordering {
    if a < b {
        Ordering::Less
    } else if a > b {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

/// Floating point to the nearest integer, halves away from zero. The cast cuts the fraction
/// off; the fraction itself is exact, so the comparison with one half is exact too.
#[inline]
pub(super) fn round_to_i64(x: f64) -> i64 {
    let t = x as i64;
    let frac = x - to_f64(t);
    if frac >= 0.5 {
        t + 1
    } else if frac <= -0.5 {
        t - 1
    } else {
        t
    }
}

/// Floating point to the greatest integer not above it.
#[inline]
pub(super) fn floor_to_i64(x: f64) -> i64 {
    let t = x as i64;
    if to_f64(t) > x { t - 1 } else { t }
}

/// A time of the wavefront as a key that orders: times are never not-a-number.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Time(pub f64);

impl Eq for Time {}
impl PartialOrd for Time {
    fn partial_cmp(&self, other: &Time) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Time {
    fn cmp(&self, other: &Time) -> Ordering {
        fcmp(self.0, other.0)
    }
}

/// A half-edge of the outline (the curb, and the land's other edges).
pub(super) const K_CURB: u8 = 1;
/// A half-edge of the skeleton: a wall between two faces.
pub(super) const K_ARC: u8 = 0;
/// A half-edge of a line added after the skeleton: a side line, a corner cut, a flat rear.
pub(super) const K_CHORD: u8 = 2;

/// Points and half-edges. A point is computed once and rounded once.
///
/// Points that turn out to be one place are joined (`union`), the smaller number standing for
/// both. A half-edge runs from `from` to `to` with its face on the left; `next` and `prev`
/// link the edges of one face, `twin` is the same edge seen from the other face.
#[derive(Default)]
pub(super) struct Mesh {
    /// Position of each point in floating point.
    pub pos: Vec<F2>,
    /// The point's lattice point, once it has one.
    pub lat: Vec<Option<Point>>,
    /// The outline edge the point is held to when it is rounded, or `NONE`.
    pub con: Vec<usize>,
    rep: Vec<usize>,
    pub from: Vec<usize>,
    pub to: Vec<usize>,
    pub next: Vec<usize>,
    pub prev: Vec<usize>,
    pub twin: Vec<usize>,
    /// The wavefront edge whose face the half-edge bounds, or `NONE`.
    pub face: Vec<usize>,
    /// The street side whose strip the half-edge bounds, or `NONE`.
    pub strip: Vec<usize>,
    /// The outline edge a point made on this half-edge is held to, or `NONE`.
    pub hcon: Vec<usize>,
    pub kind: Vec<u8>,
    pub dead: Vec<bool>,
}

impl Mesh {
    /// An empty mesh with room for `points` points and `half_edges` half-edges, so that the
    /// lists of a cut are made once. A cut that needs more lets them grow.
    pub fn with_room(points: usize, half_edges: usize) -> Mesh {
        Mesh {
            pos: Vec::with_capacity(points),
            lat: Vec::with_capacity(points),
            con: Vec::with_capacity(points),
            rep: Vec::with_capacity(points),
            from: Vec::with_capacity(half_edges),
            to: Vec::with_capacity(half_edges),
            next: Vec::with_capacity(half_edges),
            prev: Vec::with_capacity(half_edges),
            twin: Vec::with_capacity(half_edges),
            face: Vec::with_capacity(half_edges),
            strip: Vec::with_capacity(half_edges),
            hcon: Vec::with_capacity(half_edges),
            kind: Vec::with_capacity(half_edges),
            dead: Vec::with_capacity(half_edges),
        }
    }

    /// A new point at `pos`, held to outline edge `con`, with the lattice point `lat` if it is
    /// known exactly.
    pub fn pt(&mut self, pos: F2, con: usize, lat: Option<Point>) -> usize {
        self.pos.push(pos);
        self.lat.push(lat);
        self.con.push(con);
        self.rep.push(self.rep.len());
        self.pos.len() - 1
    }

    /// The point that stands for `p`. The chain of joins is followed as it is, never
    /// shortened: `O(1)` for a point that was never joined, and at worst the number of joins
    /// that led to its stand-in.
    pub fn find(&self, mut p: usize) -> usize {
        while self.rep[p] != p {
            p = self.rep[p];
        }
        p
    }

    /// Makes two points one. The smaller number stands for both and keeps its own position; it
    /// takes the other's lattice point and held edge only where it has none.
    pub fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra == rb {
            return;
        }
        let (lo, hi) = (ra.min(rb), ra.max(rb));
        self.rep[hi] = lo;
        if self.lat[lo].is_none() {
            self.lat[lo] = self.lat[hi];
        }
        if self.con[lo] == NONE {
            self.con[lo] = self.con[hi];
        }
    }

    /// Position of a point.
    pub fn p(&self, pid: usize) -> F2 {
        self.pos[self.find(pid)]
    }

    /// A new half-edge, not yet linked.
    pub fn he(&mut self, from: usize, to: usize, face: usize, hcon: usize) -> usize {
        self.from.push(from);
        self.to.push(to);
        self.next.push(NONE);
        self.prev.push(NONE);
        self.twin.push(NONE);
        self.face.push(face);
        self.strip.push(NONE);
        self.hcon.push(hcon);
        self.kind.push(K_ARC);
        self.dead.push(false);
        self.from.len() - 1
    }

    pub fn link(&mut self, a: usize, b: usize) {
        self.next[a] = b;
        self.prev[b] = a;
    }

    pub fn pair(&mut self, a: usize, b: usize) {
        self.twin[a] = b;
        self.twin[b] = a;
    }

    /// Number of half-edges ever made.
    pub fn len(&self) -> usize {
        self.from.len()
    }

    /// Splits half-edge `h` at point `pid`: `h` then ends at `pid`; returns the new second
    /// half. The twin is split with it.
    pub fn split(&mut self, h: usize, pid: usize) -> usize {
        let h2 = self.he(pid, self.to[h], self.face[h], self.hcon[h]);
        self.strip[h2] = self.strip[h];
        self.kind[h2] = self.kind[h];
        let nh = self.next[h];
        self.to[h] = pid;
        self.link(h2, nh);
        self.link(h, h2);
        let t = self.twin[h];
        if t != NONE {
            let t2 = self.he(pid, self.to[t], self.face[t], self.hcon[t]);
            self.strip[t2] = self.strip[t];
            self.kind[t2] = self.kind[t];
            let nt = self.next[t];
            self.to[t] = pid;
            self.link(t2, nt);
            self.link(t, t2);
            self.pair(h, t2);
            self.pair(h2, t);
        }
        h2
    }

    /// Removes half-edge `h` and its twin; the two faces beside them become one.
    pub fn delete(&mut self, h: usize) {
        let t = self.twin[h];
        let (ph, nh, pt, nt) = (self.prev[h], self.next[h], self.prev[t], self.next[t]);
        if nh == t && nt == h {
        } else if nh == t {
            self.link(ph, nt);
        } else if nt == h {
            self.link(pt, nh);
        } else {
            self.link(ph, nt);
            self.link(pt, nh);
        }
        self.dead[h] = true;
        self.dead[t] = true;
    }

    /// The lattice point of a mesh point: its exact point if it has one, else its position
    /// rounded to the nearest lattice point; a point held to an outline edge is rounded inward
    /// against that edge (the nearest corner of its cell on the edge's line or left of it, ties
    /// to the smaller point), so it cannot leave the land. Rounded once and kept.
    pub fn lattice(&mut self, pid: usize, outline: &[Point]) -> Point {
        let r = self.find(pid);
        if let Some(p) = self.lat[r] {
            return p;
        }
        let x = self.pos[r];
        let c = self.con[r];
        let nearest = [round_to_i64(x[0]), round_to_i64(x[1])];
        let p = if c == NONE {
            nearest
        } else {
            let (a, b) = (outline[c], outline[(c + 1) % outline.len()]);
            let (x0, y0) = (floor_to_i64(x[0]), floor_to_i64(x[1]));
            let mut best: Option<(f64, Point)> = None;
            for dx in 0..2 {
                for dy in 0..2 {
                    let q = [x0 + dx, y0 + dy];
                    if orient(a, b, q) < 0 {
                        continue;
                    }
                    let (ex, ey) = (to_f64(q[0]) - x[0], to_f64(q[1]) - x[1]);
                    let d = ex * ex + ey * ey;
                    if best.is_none_or(|(bd, bp)| d < bd || (d == bd && q < bp)) {
                        best = Some((d, q));
                    }
                }
            }
            best.map_or(nearest, |b| b.1)
        };
        self.lat[r] = Some(p);
        p
    }

    /// The lattice polygon of the face cycle through `h0` into `out`. Repeated points and
    /// spikes (x, y, x) are dropped as they appear. `false` when the cycle is broken or fewer
    /// than three points are left. `O(cycle length)`.
    pub fn cycle_poly(&mut self, h0: usize, outline: &[Point], out: &mut Vec<Point>) -> bool {
        out.clear();
        let mut h = h0;
        let lim = self.from.len() + 4;
        let mut steps = 0;
        loop {
            let q = self.lattice(self.from[h], outline);
            if out.last() != Some(&q) {
                if out.len() >= 2 && out[out.len() - 2] == q {
                    out.pop();
                } else {
                    out.push(q);
                }
            }
            h = self.next[h];
            steps += 1;
            if h == NONE || steps > lim {
                return false;
            }
            if h == h0 {
                break;
            }
        }
        loop {
            let m = out.len();
            if m >= 2 && out[0] == out[m - 1] {
                out.pop();
            } else if m >= 3 && out[1] == out[m - 1] {
                out.remove(0);
                out.pop();
            } else if m >= 3 && out[0] == out[m - 2] {
                out.pop();
                out.pop();
            } else {
                break;
            }
        }
        out.len() >= 3
    }

    /// The smallest half-edge number of the cycle through `h0`: the cycle's name.
    pub fn cycle_name(&self, h0: usize) -> usize {
        let mut h = h0;
        let mut m = h0;
        let lim = self.from.len() + 4;
        let mut steps = 0;
        loop {
            m = m.min(h);
            h = self.next[h];
            steps += 1;
            if h == h0 || h == NONE || steps > lim {
                return m;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_named_conversions_round_halves_away_from_zero_and_floor_downward() {
        // (value, nearest with halves away from zero, floor)
        for &(x, round, floor) in &[
            (0.0, 0, 0),
            (0.25, 0, 0),
            (0.5, 1, 0),
            (0.75, 1, 0),
            (1.0, 1, 1),
            (1.5, 2, 1),
            (2.5, 3, 2),
            (-0.25, 0, -1),
            (-0.5, -1, -1),
            (-0.75, -1, -1),
            (-1.0, -1, -1),
            (-1.5, -2, -2),
            (-2.5, -3, -3),
            (1_000_000_000.5, 1_000_000_001, 1_000_000_000),
            (-1_000_000_000.5, -1_000_000_001, -1_000_000_001),
            (123_456.499_999, 123_456, 123_456),
            (-123_456.500_001, -123_457, -123_457),
            (0.499_999_999_999_999_94, 0, 0),
        ] {
            assert_eq!(round_to_i64(x), round, "{x}");
            assert_eq!(floor_to_i64(x), floor, "{x}");
            assert!(fabs(x) >= 0.0 && (fabs(x) == x || fabs(x) == -x));
        }
        assert_eq!(fmax(1.0, 2.0), 2.0);
        assert_eq!(fmin(1.0, 2.0), 1.0);
        assert_eq!(fcmp(1.0, 1.0), Ordering::Equal);
    }

    #[test]
    fn a_held_point_is_rounded_to_the_lands_side() {
        let outline = [[0, 0], [10, 3], [0, 10]];
        let mut m = Mesh::default();
        // a point a hair right of edge 0 (outside the land), held to it
        let held = m.pt([5.4, 1.5], 0, None);
        let free = m.pt([5.4, 1.5], NONE, None);
        let p = m.lattice(held, &outline);
        assert!(orient(outline[0], outline[1], p) >= 0);
        assert_eq!(p, [5, 2]);
        assert_eq!(m.lattice(free, &outline), [5, 2]);
        let low = m.pt([5.4, 1.4], NONE, None);
        assert_eq!(m.lattice(low, &outline), [5, 1]);
        // rounded once: joining it with another point later does not move it
        let other = m.pt([9.0, 9.0], NONE, None);
        m.union(other, held);
        assert_eq!(m.lattice(other, &outline), [5, 2]);
    }
}
