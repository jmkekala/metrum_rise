// SPDX-License-Identifier: GPL-3.0-or-later

//! The strips' skeleton (`docs/parcels.md` section 7.4): a wavefront grown into the land from
//! the street edges only, up to the profile depth.
//!
//! Every outline edge is a line `n . x = c + w t` with speed `w` 1 (it moves) or 0 (it
//! stands). A *node* joins two consecutive wavefront edges and moves in a straight line until
//! an *event*: the wavefront segment between two neighbouring nodes shrinks to nothing (an edge
//! event), or a node reaches the line of another edge inside one of that edge's segments (a
//! split event). The land an edge sweeps is its face. The faces are a half-edge [`Mesh`] from
//! the start, linked at the events; no polygon is assembled from coordinates.
//!
//! The skeleton only proposes walls. Whether a parcel is output is decided afterwards by the
//! integer tests, so a different skeleton would give other parcels, never an unchecked one.
//!
//! Floating point here is the restricted set of [`mesh`](super::mesh). The open-end angle is
//! a written constant, not a library call.
//!
//! **Cost.** For an outline of `n` edges there are at most `60 n + 600` events. A new node
//! lists the lines it can reach (`O(E)` for `E` edges and standing walls, sorted); a split
//! event looks through the segments of one edge; a new standing wall is offered to every live
//! node. So one growth is `O(n^2 log n)` at worst, and `O(n^2)` on every block, real ones
//! included: a growth makes about two nodes per outline edge (at most 2.7 on the test
//! blocks), and each of them is set against every edge line, however few nodes are alive at
//! once. Measured in `docs/parcels.md` section 13.5.
//!
//! The lists of the nodes are made once for about three nodes per outline edge. The loop
//! being looked at, the lines a new node reaches and a ridge's points are read into buffers
//! kept for the whole growth; what is still allocated per node is its own list of lines (at
//! its final length), and per edge its list of segments.

use super::mesh::{
    F2, K_CURB, Mesh, NONE, Time, fabs, fadd, fcmp, fcross, fdot, flen, fmax, fmin, fmul, fp, fsub,
};
use crate::simulation::parcels::types::Point;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

const INF: f64 = f64::INFINITY;

/// The tangent of 180 degrees less the open-end angle of 135 degrees, as the research
/// prototype's platform computed it (one unit in the last place under 1). Where a moving and a
/// standing edge meet at an interior angle of the open-end angle or more, a standing wall
/// square to the moving edge is put between them.
pub(super) const TAN_OPEN_END: f64 = 0.999_999_999_999_999_9;

/// Why a growth failed. The block then gets no parcels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SkeletonFault {
    /// An outline edge has no length.
    EdgeWithoutLength,
    /// Two outline edges fold back onto each other at a vertex.
    FoldAtVertex,
    /// A wavefront loop does not close.
    BrokenLoop,
    /// More than `60 n + 600` events.
    EventLimit,
    /// More than 64 folds in one settle.
    FoldLimit,
    /// A face was left open.
    OpenFace,
}

type Res<T> = Result<T, SkeletonFault>;

// Wavefront simulation: every edge moves inward at speed 1 (it grows a strip) or 0.
struct Wavefront<'a> {
    m: &'a mut Mesh,
    // outline edges; edges from `n` on are standing walls added during the growth
    n: usize,
    // per edge: unit direction, left normal, the line's offset at time 0, speed
    ed: Vec<F2>,
    en: Vec<F2>,
    ec: Vec<f64>,
    ew: Vec<f64>,
    // per edge: how many wavefront segments it has, and the latest time one of its nodes died
    segcnt: Vec<u32>,
    etmax: Vec<f64>,
    // per node: birth point and time, velocity, the edges before and after it, its neighbours
    // in its loop, alive, a fold (it joins two facing edges on one line), its birth mesh point,
    // the half-edges of its path (up: on the face of `ein`; down: on the face of `eout`)
    p0: Vec<F2>,
    t0: Vec<f64>,
    vel: Vec<F2>,
    ein: Vec<usize>,
    eout: Vec<usize>,
    prv: Vec<usize>,
    nxt: Vec<usize>,
    alive: Vec<bool>,
    fold: Vec<bool>,
    pb: Vec<usize>,
    hu: Vec<usize>,
    hd: Vec<usize>,
    // per node: when its segment to the next node vanishes; when it reaches the line `es`
    tc: Vec<f64>,
    ts: Vec<f64>,
    es: Vec<usize>,
    // per node: the edge lines it reaches before the growth stops, in time order, and how far
    // down that list it has been refused
    cands: Vec<Vec<(f64, usize)>>,
    ci: Vec<usize>,
    // per edge: the nodes that start one of its wavefront segments
    segs: Vec<Vec<usize>>,
    heap_e: BinaryHeap<Reverse<(Time, usize, u32)>>,
    heap_s: BinaryHeap<Reverse<(Time, usize, u32)>>,
    stamp_e: Vec<u32>,
    stamp_s: Vec<u32>,
    // work buffers kept for the whole growth: the lines a new node reaches before they are
    // sorted, and the nodes of the loop being looked at
    cand_buf: Vec<(f64, usize)>,
    loop_ids: Vec<usize>,
    // of a ridge being closed: each node's end point, its position and its next node
    ridge_ends: Vec<usize>,
    ridge_at: Vec<F2>,
    ridge_next: Vec<usize>,
    t: f64,
    tmax: f64,
    // outline edges at which no standing wall is put (a run's open corner, section 7.3 step 2):
    // a moving edge's end slides along them; empty, none
    slides: &'a [bool],
}

impl Wavefront<'_> {
    fn pos(&self, k: usize, t: f64) -> F2 {
        fadd(self.p0[k], fmul(self.vel[k], t - self.t0[k]))
    }

    fn still(&self, k: usize) -> bool {
        self.vel[k][0] == 0.0 && self.vel[k][1] == 0.0
    }

    // Velocity of the node between edges `a` and `b`, and whether it is a fold. Both moving:
    // `(na + nb) / (1 + na . nb)`; one standing: along the standing edge's direction `d` at
    // `d / (n_moving . d)`; both standing: none.
    fn velocity(&self, a: usize, b: usize) -> (F2, bool) {
        let (wa, wb) = (self.ew[a], self.ew[b]);
        if wa == 0.0 && wb == 0.0 {
            return ([0.0, 0.0], false);
        }
        if wa > 0.0 && wb > 0.0 {
            let den = 1.0 + fdot(self.en[a], self.en[b]);
            if den < 1e-12 {
                return ([0.0, 0.0], true);
            }
            return (fmul(fadd(self.en[a], self.en[b]), 1.0 / den), false);
        }
        // one stands still: the node slides along it
        let (mv, st) = if wa > 0.0 { (a, b) } else { (b, a) };
        let s = fdot(self.en[mv], self.ed[st]);
        if fabs(s) < 1e-9 {
            return ([0.0, 0.0], true);
        }
        (fmul(self.ed[st], 1.0 / s), false)
    }

    // Outline edge a point of this node is held to (the standing outline edge it slides along).
    fn held_to(&self, a: usize, b: usize) -> usize {
        if self.ew[a] == 0.0 && a < self.n {
            a
        } else if self.ew[b] == 0.0 && b < self.n {
            b
        } else {
            NONE
        }
    }

    fn new_node(&mut self, a: usize, b: usize, pos: F2, t: f64, pid: usize) -> usize {
        let (vel, fold) = self.velocity(a, b);
        let k = self.p0.len();
        self.p0.push(pos);
        self.t0.push(t);
        self.vel.push(vel);
        self.ein.push(a);
        self.eout.push(b);
        self.prv.push(NONE);
        self.nxt.push(NONE);
        self.alive.push(true);
        self.fold.push(fold);
        self.pb.push(pid);
        self.segcnt[b] += 1;
        self.segs[b].push(k);
        self.cands.push(Vec::new());
        self.ci.push(0);
        self.stamp_e.push(0);
        self.stamp_s.push(0);
        let hc = self.held_to(a, b);
        let hu = self.m.he(pid, NONE, a, hc);
        let hd = self.m.he(NONE, pid, b, hc);
        self.m.pair(hu, hd);
        self.hu.push(hu);
        self.hd.push(hd);
        self.tc.push(INF);
        self.ts.push(INF);
        self.es.push(NONE);
        self.fill_cands(k);
        k
    }

    // A node between edges `a` and `b` at `pos`. Where a moving edge meets a standing edge at
    // an interior angle of the open-end angle or more (straight or reflex included), a standing
    // wall square to the moving edge is put between them: two nodes. Not where the standing
    // edge is an outline edge flagged in `slides` and the outline turns left there (a curb
    // return of a run's open corner, section 7.3 step 2): the node slides along it.
    fn make_node(&mut self, a: usize, b: usize, pos: F2, t: f64, pid: usize) -> (usize, usize) {
        let (wa, wb) = (self.ew[a], self.ew[b]);
        if (wa == 0.0) != (wb == 0.0) {
            let c = fcross(self.ed[a], self.ed[b]);
            let d = fdot(self.ed[a], self.ed[b]);
            let folded = d < 0.0 && fabs(c) < 1e-9;
            let standing = if wa == 0.0 { a } else { b };
            let slides = c > 0.0 && self.slides.get(standing).copied().unwrap_or(false);
            if !folded && !slides && (c <= 0.0 || (d > 0.0 && c <= d * TAN_OPEN_END)) {
                let dir = if wb > 0.0 {
                    self.en[b]
                } else {
                    fmul(self.en[a], -1.0)
                };
                let ev = self.ed.len();
                self.ed.push(dir);
                let nv = [-dir[1], dir[0]];
                self.en.push(nv);
                self.ec.push(fdot(nv, pos));
                self.ew.push(0.0);
                self.segcnt.push(0);
                self.segs.push(Vec::new());
                self.etmax.push(0.0);
                let k1 = self.new_node(a, ev, pos, t, pid);
                let k2 = self.new_node(ev, b, pos, t, pid);
                self.relink(k1, k2);
                let (h1, h2) = (self.hd[k1], self.hu[k2]);
                self.m.link(h1, h2);
                // the new wall can stop nodes that are already under way
                for j in 0..self.alive.len() {
                    if !self.alive[j] || j == k1 || j == k2 {
                        continue;
                    }
                    let Some(th) = self.reach(j, ev) else {
                        continue;
                    };
                    if th >= self.t - 1e-9 && th <= self.tmax + 1e-6 {
                        let at = self.cands[j].partition_point(|c| c.0 <= th).max(self.ci[j]);
                        self.cands[j].insert(at, (th, ev));
                        if at == self.ci[j] {
                            self.set_split(j);
                        }
                    }
                }
                return (k1, k2);
            }
        }
        let k = self.new_node(a, b, pos, t, pid);
        (k, k)
    }

    fn relink(&mut self, a: usize, b: usize) {
        self.nxt[a] = b;
        self.prv[b] = a;
        self.calc_tc(a);
    }

    // When the wavefront segment from `k` to its next node shrinks to nothing.
    fn calc_tc(&mut self, k: usize) {
        let n = self.nxt[k];
        let d = self.ed[self.eout[k]];
        let ell = fdot(fsub(self.pos(n, self.t), self.pos(k, self.t)), d);
        let rate = fdot(fsub(self.vel[n], self.vel[k]), d);
        self.tc[k] = if rate < -1e-12 {
            self.t + fmax(ell, 0.0) / -rate
        } else {
            INF
        };
        self.stamp_e[k] += 1;
        if self.tc[k] <= self.tmax + 1e-6 {
            self.heap_e
                .push(Reverse((Time(self.tc[k]), k, self.stamp_e[k])));
        }
    }

    // When node `k` reaches the line of edge `e` from its front: it was more than a nanometre
    // in front of the line when it was made.
    fn reach(&self, k: usize, e: usize) -> Option<f64> {
        if e == self.ein[k] || e == self.eout[k] {
            return None;
        }
        let s0 = fdot(self.en[e], self.p0[k]) - (self.ec[e] + self.ew[e] * self.t0[k]);
        let r = fdot(self.en[e], self.vel[k]) - self.ew[e];
        (r < -1e-12 && s0 > 1e-6).then(|| self.t0[k] + s0 / -r)
    }

    // The edge lines node `k` reaches before the growth stops, in time order (ties by edge).
    // They are gathered and sorted in the growth's own buffer, so the node's list is made at
    // its final length: one allocation, and none for a node that reaches no line.
    fn fill_cands(&mut self, k: usize) {
        let mut c = std::mem::take(&mut self.cand_buf);
        c.clear();
        for e in 0..self.ed.len() {
            if self.segcnt[e] == 0 {
                continue;
            }
            if let Some(th) = self.reach(k, e)
                && th <= self.tmax + 1e-6
            {
                c.push((th, e));
            }
        }
        c.sort_by(|a, b| fcmp(a.0, b.0).then(a.1.cmp(&b.1)));
        self.cands[k].clear();
        self.cands[k].extend_from_slice(&c);
        self.cand_buf = c;
        self.ci[k] = 0;
        self.set_split(k);
    }

    fn set_split(&mut self, k: usize) {
        let (th, e) = self.cands[k]
            .get(self.ci[k])
            .copied()
            .unwrap_or((INF, NONE));
        self.ts[k] = th;
        self.es[k] = e;
        self.stamp_s[k] += 1;
        if th < INF {
            self.heap_s.push(Reverse((Time(th), k, self.stamp_s[k])));
        }
    }

    fn kill(&mut self, k: usize) {
        self.alive[k] = false;
        let e = self.eout[k];
        self.segcnt[e] -= 1;
        if let Some(i) = self.segs[e].iter().position(|&x| x == k) {
            self.segs[e].swap_remove(i);
        }
        let t = self.t;
        for e in [self.ein[k], self.eout[k]] {
            if self.etmax[e] < t {
                self.etmax[e] = t;
            }
        }
        self.tc[k] = INF;
        self.ts[k] = INF;
    }

    // The mesh point where node `k` ends at the present time. A node that never moved keeps
    // its birth point, so outline vertices stay exact.
    fn end_pid(&mut self, k: usize) -> usize {
        let pid = if self.still(k) || self.t <= self.t0[k] {
            self.pb[k]
        } else {
            let c = self.held_to(self.ein[k], self.eout[k]);
            self.m.pt(self.pos(k, self.t), c, None)
        };
        self.m.to[self.hu[k]] = pid;
        self.m.from[self.hd[k]] = pid;
        pid
    }

    // The nodes of the loop through `k`, from `k` on, into `out`.
    fn loop_into(&self, k: usize, out: &mut Vec<usize>) -> Res<()> {
        out.clear();
        out.push(k);
        let mut j = self.nxt[k];
        while j != k {
            if j == NONE || out.len() > self.alive.len() {
                return Err(SkeletonFault::BrokenLoop);
            }
            out.push(j);
            j = self.nxt[j];
        }
        Ok(())
    }

    // The loop through `j` has nothing left of it: it is closed along its line. Returns `NONE`,
    // the answer of `resolve` when no loop is left.
    fn close_loop_of(&mut self, j: usize) -> Res<usize> {
        let mut ids = std::mem::take(&mut self.loop_ids);
        self.loop_into(j, &mut ids)?;
        self.finish_ridge(&ids);
        self.loop_ids = ids;
        Ok(NONE)
    }

    // A loop has collapsed onto a line when its area is at most
    // `0.001 mm x perimeter + 0.01 mm2`.
    fn flat(&self, ids: &[usize]) -> bool {
        let q0 = self.pos(ids[0], self.t);
        let (mut a, mut per) = (0.0, 0.0);
        for i in 0..ids.len() {
            let j = (i + 1) % ids.len();
            let (qi, qj) = (self.pos(ids[i], self.t), self.pos(ids[j], self.t));
            a += fcross(fsub(qi, q0), fsub(qj, q0));
            per += flen(fsub(qj, qi));
        }
        fabs(a) * 0.5 <= 1e-3 * per + 1e-2
    }

    // A loop that has no area left: its segments lie on one line. Each face is closed along
    // the line, through every loop point that lies between its two ends.
    fn finish_ridge(&mut self, ids: &[usize]) {
        let mut ends = std::mem::take(&mut self.ridge_ends);
        let mut q = std::mem::take(&mut self.ridge_at);
        let mut nx = std::mem::take(&mut self.ridge_next);
        ends.clear();
        for &k in ids {
            let end = self.end_pid(k);
            ends.push(end);
        }
        q.clear();
        q.extend(ends.iter().map(|&p| self.m.p(p)));
        let dist = |i: usize| flen(fsub(q[i], q[0]));
        // the point farthest from the first; of equals the earliest
        let far = (0..ids.len())
            .max_by(|&i, &j| fcmp(dist(i), dist(j)).then(j.cmp(&i)))
            .unwrap_or(0);
        let l = dist(far);
        nx.clear();
        nx.extend(ids.iter().map(|&k| self.nxt[k]));
        let at = |k: usize| ids.iter().position(|&x| x == k).unwrap_or(0);
        if l < 1e-6 {
            for i in 1..ids.len() {
                self.m.union(ends[0], ends[i]);
            }
            for (i, &k) in ids.iter().enumerate() {
                let (a, b) = (self.hu[nx[i]], self.hd[k]);
                self.m.link(a, b);
            }
        } else {
            let dir = fmul(fsub(q[far], q[0]), 1.0 / l);
            let s: Vec<f64> = q.iter().map(|&x| fdot(fsub(x, q[0]), dir)).collect();
            let mut ord: Vec<usize> = (0..ids.len()).collect();
            ord.sort_by(|&i, &j| fcmp(s[i], s[j]).then(i.cmp(&j)));
            // slots along the line; points nearer than a nanometre are one point
            let mut slot = vec![0usize; ids.len()];
            let mut spid: Vec<usize> = Vec::new();
            let mut last = -INF;
            for &i in &ord {
                match spid.last() {
                    Some(&p) if s[i] - last <= 1e-6 => self.m.union(p, ends[i]),
                    _ => spid.push(ends[i]),
                }
                last = s[i];
                slot[i] = spid.len() - 1;
            }
            let mut up: Vec<Vec<usize>> = vec![Vec::new(); spid.len()];
            let mut down: Vec<Vec<usize>> = vec![Vec::new(); spid.len()];
            // the line is an outline edge that stands still: every point on it is held to it
            let mut hc = NONE;
            for &k in ids {
                let e = self.eout[k];
                if hc == NONE && self.ew[e] == 0.0 && e < self.n {
                    hc = e;
                }
            }
            if hc != NONE {
                for &p in &spid {
                    let r = self.m.find(p);
                    if self.m.con[r] == NONE && self.m.lat[r].is_none() {
                        self.m.con[r] = hc;
                    }
                }
            }
            for (i, &k) in ids.iter().enumerate() {
                let (i0, i1) = (slot[at(nx[i])], slot[i]);
                let mut prev = self.hu[nx[i]];
                let mut c = i0;
                while c != i1 {
                    let d = if i1 > c { c + 1 } else { c - 1 };
                    let h = self.m.he(spid[c], spid[d], self.eout[k], hc);
                    if d > c {
                        up[c].push(h);
                    } else {
                        down[d].push(h);
                    }
                    self.m.link(prev, h);
                    prev = h;
                    c = d;
                }
                let hdk = self.hd[k];
                self.m.link(prev, hdk);
            }
            for c in 0..spid.len() {
                for (&a, &b) in up[c].iter().zip(&down[c]) {
                    self.m.pair(a, b);
                }
            }
        }
        for &k in ids {
            self.kill(k);
        }
        self.ridge_ends = ends;
        self.ridge_at = q;
        self.ridge_next = nx;
    }

    // A loop that still has area when the growth stops: each face is closed along the
    // wavefront, and the land inside it is unbuilt.
    fn finish_rest(&mut self, ids: &[usize]) {
        let ends: Vec<usize> = ids.iter().map(|&k| self.end_pid(k)).collect();
        let mut inner = Vec::with_capacity(ids.len());
        for (i, &k) in ids.iter().enumerate() {
            let j = (i + 1) % ids.len();
            let hc = self.held_to(self.eout[k], self.eout[k]);
            let c = self.m.he(ends[j], ends[i], self.eout[k], hc);
            let ic = self.m.he(ends[i], ends[j], NONE, hc);
            self.m.pair(c, ic);
            let (a, b) = (self.hu[ids[j]], self.hd[k]);
            self.m.link(a, c);
            self.m.link(c, b);
            inner.push(ic);
        }
        for i in 0..inner.len() {
            let j = (i + 1) % inner.len();
            self.m.link(inner[i], inner[j]);
        }
        for &k in ids {
            self.kill(k);
        }
    }

    // Node `j` is a fold in a loop that still has area: the shorter of its two wavefront
    // segments lies on the longer one and vanishes at once; the two faces get a common wall
    // along it. Returns a node of the loop that is left, or `NONE` when nothing is left.
    fn resolve(&mut self, j: usize) -> Res<usize> {
        let t = self.t;
        let (p, nx) = (self.prv[j], self.nxt[j]);
        let (qj, qp, qn) = (self.pos(j, t), self.pos(p, t), self.pos(nx, t));
        let (la, lb) = (flen(fsub(qj, qp)), flen(fsub(qn, qj)));
        let ej = self.end_pid(j);
        if la <= lb {
            let pp = self.prv[p];
            if pp == nx || pp == j {
                // three nodes and a fold: nothing is left of the loop
                return self.close_loop_of(j);
            }
            let ep = self.end_pid(p);
            let (a, b) = (self.ein[p], self.eout[j]);
            let (fi, fo) = (self.ein[j], self.eout[j]);
            self.kill(p);
            self.kill(j);
            let (ki, ko) = self.make_node(a, b, qp, t, ep);
            self.relink(pp, ki);
            self.relink(ko, nx);
            let hc = self.held_to(fi, fo);
            let r = self.m.he(ep, ej, fo, hc);
            let r2 = self.m.he(ej, ep, fi, hc);
            self.m.pair(r, r2);
            let (hdko, hdj, huj, hdp, hup, huki) = (
                self.hd[ko],
                self.hd[j],
                self.hu[j],
                self.hd[p],
                self.hu[p],
                self.hu[ki],
            );
            self.m.link(hdko, r);
            self.m.link(r, hdj);
            self.m.link(huj, r2);
            self.m.link(r2, hdp);
            self.m.link(hup, huki);
            Ok(ki)
        } else {
            let nn = self.nxt[nx];
            if nn == p || nn == j {
                // three nodes and a fold: nothing is left of the loop
                return self.close_loop_of(j);
            }
            let en = self.end_pid(nx);
            let (a, b) = (self.ein[j], self.eout[nx]);
            let (fi, fo) = (self.ein[j], self.eout[j]);
            self.kill(j);
            self.kill(nx);
            let (ki, ko) = self.make_node(a, b, qn, t, en);
            self.relink(p, ki);
            self.relink(ko, nn);
            let hc = self.held_to(fi, fo);
            let r = self.m.he(ej, en, fi, hc);
            let r2 = self.m.he(en, ej, fo, hc);
            self.m.pair(r, r2);
            let (huj, huki, hunx, hdj, hdko, hdnx) = (
                self.hu[j],
                self.hu[ki],
                self.hu[nx],
                self.hd[j],
                self.hd[ko],
                self.hd[nx],
            );
            self.m.link(huj, r);
            self.m.link(r, huki);
            self.m.link(hunx, r2);
            self.m.link(r2, hdj);
            self.m.link(hdko, hdnx);
            Ok(ki)
        }
    }

    // After an event: a loop of two nodes or without area is closed along its line; a fold in
    // a loop that still has area is resolved, and the loop is looked at again.
    fn settle(&mut self, mut k: usize) -> Res<()> {
        for _ in 0..=64 {
            if !self.alive[k] {
                return Ok(());
            }
            // the loop's nodes are listed in the growth's buffer, handed back before a fold is
            // resolved (which lists a loop itself)
            let mut ids = std::mem::take(&mut self.loop_ids);
            self.loop_into(k, &mut ids)?;
            if ids.len() <= 2 || self.flat(&ids) {
                self.finish_ridge(&ids);
                self.loop_ids = ids;
                return Ok(());
            }
            let fold = ids.iter().copied().find(|&j| self.fold[j]);
            self.loop_ids = ids;
            let Some(j) = fold else {
                return Ok(());
            };
            k = self.resolve(j)?;
            if k == NONE {
                return Ok(());
            }
        }
        if self.alive[k] {
            Err(SkeletonFault::FoldLimit)
        } else {
            Ok(())
        }
    }

    // The wavefront segment from `a` to its next node has shrunk to nothing: the two nodes end
    // at one point and one new node joins the outer two edges.
    fn edge_event(&mut self, a: usize) -> Res<()> {
        let b = self.nxt[a];
        let (pa, nb) = (self.prv[a], self.nxt[b]);
        if nb == a {
            self.finish_ridge(&[a, b]);
            return Ok(());
        }
        let t = self.t;
        let (pid, q) = if self.still(a) {
            (self.pb[a], self.p0[a])
        } else if self.still(b) {
            (self.pb[b], self.p0[b])
        } else {
            let q = fmul(fadd(self.pos(a, t), self.pos(b, t)), 0.5);
            let mut c = NONE;
            for e in [self.eout[a], self.ein[a], self.eout[b]] {
                if c == NONE && self.ew[e] == 0.0 && e < self.n {
                    c = e;
                }
            }
            (self.m.pt(q, c, None), q)
        };
        for k in [a, b] {
            self.m.to[self.hu[k]] = pid;
            self.m.from[self.hd[k]] = pid;
        }
        let (ea, eb) = (self.ein[a], self.eout[b]);
        self.kill(a);
        self.kill(b);
        let (ki, ko) = self.make_node(ea, eb, q, t, pid);
        self.relink(pa, ki);
        self.relink(ko, nb);
        let (hua, huki, hdko, hdb, hub, hda) = (
            self.hu[a],
            self.hu[ki],
            self.hd[ko],
            self.hd[b],
            self.hu[b],
            self.hd[a],
        );
        self.m.link(hua, huki);
        self.m.link(hdko, hdb);
        self.m.link(hub, hda);
        self.settle(ki)
    }

    // Node `v` has reached the segment of edge `eout[x]` that starts at node `x`: `v` ends
    // there and two new nodes continue, one on each side.
    fn split_event(&mut self, v: usize, x: usize) -> Res<()> {
        let t = self.t;
        let e = self.eout[x];
        let y = self.nxt[x];
        let (pv, nv) = (self.prv[v], self.nxt[v]);
        let (pid, h) = if self.still(v) {
            (self.pb[v], self.p0[v])
        } else {
            let h = self.pos(v, t);
            let mut c = NONE;
            for f in [e, self.ein[v], self.eout[v]] {
                if c == NONE && self.ew[f] == 0.0 && f < self.n {
                    c = f;
                }
            }
            (self.m.pt(h, c, None), h)
        };
        self.m.to[self.hu[v]] = pid;
        self.m.from[self.hd[v]] = pid;
        let (ai, ao) = (self.ein[v], self.eout[v]);
        self.kill(v);
        let (n1i, n1o) = self.make_node(e, ao, h, t, pid);
        let (n2i, n2o) = self.make_node(ai, e, h, t, pid);
        self.relink(x, n1i);
        self.relink(n1o, nv);
        self.relink(pv, n2i);
        self.relink(n2o, y);
        let (huv, hun2, hdn1, hdv, hdn2, hun1) = (
            self.hu[v],
            self.hu[n2i],
            self.hd[n1o],
            self.hd[v],
            self.hd[n2o],
            self.hu[n1i],
        );
        self.m.link(huv, hun2);
        self.m.link(hdn1, hdv);
        self.m.link(hdn2, hun1);
        self.settle(n1i)?;
        self.settle(n2i)
    }

    // Events in time order up to the growth limit; an edge event goes before a split event
    // unless the split is earlier by more than `1e-9`; ties by node number. Then every loop
    // that is left is closed.
    fn run(&mut self) -> Res<()> {
        let limit = 60 * self.n + 600;
        let mut events = 0usize;
        loop {
            let bt = loop {
                match self.heap_e.peek() {
                    None => break INF,
                    Some(&Reverse((tb, k, sp))) => {
                        if self.alive[k] && self.stamp_e[k] == sp {
                            break tb.0;
                        }
                        self.heap_e.pop();
                    }
                }
            };
            let st = loop {
                match self.heap_s.peek() {
                    None => break INF,
                    Some(&Reverse((tb, k, sp))) => {
                        if self.alive[k] && self.stamp_s[k] == sp {
                            break tb.0;
                        }
                        self.heap_s.pop();
                    }
                }
            };
            let use_split = st < bt - 1e-9;
            let tev = if use_split { st } else { bt };
            if tev > self.tmax || tev == INF {
                break;
            }
            if use_split {
                let Some(Reverse((_, v, _))) = self.heap_s.pop() else {
                    break;
                };
                let e = self.es[v];
                let h = self.pos(v, st);
                let d = self.ed[e];
                // the segment of the edge the node lies within (a nanometre of slack at its
                // ends); of several the one whose first node has the smallest number
                let mut hit = NONE;
                for &x in &self.segs[e] {
                    let y = self.nxt[x];
                    if x == v || y == v {
                        continue;
                    }
                    let a = fdot(fsub(h, self.pos(x, st)), d);
                    let b = fdot(fsub(self.pos(y, st), h), d);
                    if a > -1e-6 && b > -1e-6 && (hit == NONE || x < hit) {
                        hit = x;
                    }
                }
                if hit == NONE {
                    self.ci[v] += 1;
                    self.set_split(v);
                    continue;
                }
                events += 1;
                if events > limit {
                    return Err(SkeletonFault::EventLimit);
                }
                self.t = fmax(self.t, st);
                self.split_event(v, hit)?;
            } else {
                let Some(Reverse((_, k, _))) = self.heap_e.pop() else {
                    break;
                };
                events += 1;
                if events > limit {
                    return Err(SkeletonFault::EventLimit);
                }
                self.t = fmax(self.t, bt);
                self.edge_event(k)?;
            }
        }
        self.t = self.tmax;
        let mut ids = std::mem::take(&mut self.loop_ids);
        for k in 0..self.alive.len() {
            if self.alive[k] {
                self.loop_into(k, &mut ids)?;
                if ids.len() <= 2 || self.flat(&ids) {
                    self.finish_ridge(&ids);
                } else {
                    self.finish_rest(&ids);
                }
            }
        }
        self.loop_ids = ids;
        Ok(())
    }
}

/// Grows the skeleton of the counter-clockwise outline `pts` into the empty mesh `m`.
/// `moves[i]`: edge `i` moves into the land at speed 1; every other edge stands still.
/// `slides[i]` (empty: none): no standing wall is put at standing outline edge `i` where a
/// moving edge meets it turning left (section 7.3, step 2: a run's open corner); one test per
/// new node. The growth stops at time (depth) `tmax`.
///
/// Returns the outline half-edge of every edge and the greatest depth of every edge's face.
/// Mesh points `0..n` are the outline's vertices, exact.
pub(super) fn skeleton(
    m: &mut Mesh,
    pts: &[Point],
    moves: &[bool],
    slides: &[bool],
    tmax: f64,
) -> Res<(Vec<usize>, Vec<f64>)> {
    let n = pts.len();
    for &p in pts {
        m.pt(fp(p), NONE, Some(p));
    }
    // Room for the growth's nodes, made once: on the test blocks a growth makes about two
    // nodes per outline edge and never more than 2.7. A growth that makes more lets the lists
    // grow as any list does.
    let nodes = 3 * n + 8;
    let mut sk = Wavefront {
        m: &mut *m,
        n,
        ed: Vec::with_capacity(n),
        en: Vec::with_capacity(n),
        ec: Vec::with_capacity(n),
        ew: Vec::with_capacity(n),
        segcnt: vec![0; n],
        etmax: vec![0.0; n],
        p0: Vec::with_capacity(nodes),
        t0: Vec::with_capacity(nodes),
        vel: Vec::with_capacity(nodes),
        ein: Vec::with_capacity(nodes),
        eout: Vec::with_capacity(nodes),
        prv: Vec::with_capacity(nodes),
        nxt: Vec::with_capacity(nodes),
        alive: Vec::with_capacity(nodes),
        fold: Vec::with_capacity(nodes),
        pb: Vec::with_capacity(nodes),
        hu: Vec::with_capacity(nodes),
        hd: Vec::with_capacity(nodes),
        tc: Vec::with_capacity(nodes),
        ts: Vec::with_capacity(nodes),
        es: Vec::with_capacity(nodes),
        cands: Vec::with_capacity(nodes),
        ci: Vec::with_capacity(nodes),
        segs: vec![Vec::new(); n],
        heap_e: BinaryHeap::with_capacity(nodes),
        heap_s: BinaryHeap::with_capacity(nodes),
        stamp_e: Vec::with_capacity(nodes),
        stamp_s: Vec::with_capacity(nodes),
        cand_buf: Vec::new(),
        loop_ids: Vec::new(),
        ridge_ends: Vec::new(),
        ridge_at: Vec::new(),
        ridge_next: Vec::new(),
        t: 0.0,
        tmax,
        slides,
    };
    for i in 0..n {
        let (a, b) = (fp(pts[i]), fp(pts[(i + 1) % n]));
        let d = fsub(b, a);
        let l = flen(d);
        if l < 1e-9 {
            return Err(SkeletonFault::EdgeWithoutLength);
        }
        let d = fmul(d, 1.0 / l);
        sk.ed.push(d);
        sk.en.push([-d[1], d[0]]);
        sk.ec.push(fdot([-d[1], d[0]], a));
        sk.ew.push(if moves[i] { 1.0 } else { 0.0 });
    }
    // all first nodes exist before any reach is computed against a full edge table
    for e in sk.segcnt.iter_mut() {
        *e = 1;
    }
    let mut first = vec![(NONE, NONE); n];
    for i in 0..n {
        first[i] = sk.make_node((i + n - 1) % n, i, fp(pts[i]), 0.0, i);
    }
    // (standing walls made at the vertices have their own counts after the first `n`)
    for count in sk.segcnt.iter_mut().take(n) {
        *count -= 1;
    }
    let mut outline_he = vec![NONE; n];
    for i in 0..n {
        let j = (i + 1) % n;
        sk.relink(first[i].1, first[j].0);
        let o = sk.m.he(i, j, i, i);
        sk.m.kind[o] = K_CURB;
        outline_he[i] = o;
        let (hd, hu) = (sk.hd[first[i].1], sk.hu[first[j].0]);
        sk.m.link(hd, o);
        sk.m.link(o, hu);
    }
    for k in 0..sk.alive.len() {
        if sk.fold[k] {
            return Err(SkeletonFault::FoldAtVertex);
        }
        sk.calc_tc(k);
        sk.fill_cands(k);
    }
    sk.run()?;
    let etmax = sk.etmax[..n].to_vec();
    // each standing wall: a point on it and its direction
    let walls: Vec<(F2, F2)> = (n..sk.ed.len())
        .map(|e| (fmul(sk.en[e], sk.ec[e]), sk.ed[e]))
        .collect();
    weld_walls(m, n, &walls);
    for h in 0..m.len() {
        if m.from[h] == NONE || m.to[h] == NONE || m.next[h] == NONE || m.prev[h] == NONE {
            return Err(SkeletonFault::OpenFace);
        }
    }
    Ok((outline_he, etmax))
}

// A standing wall has no width: the land on its two sides meets along it. Every point on
// either side becomes a point of both sides, and the two sides' half-edges become each other's
// twins. Points nearer than a nanometre along the wall are one point.
//
// `O(H)` to find the half-edges along the walls, then per wall `O(p log p + p^2)` for the `p`
// points on it (each stretch looks its two ends up in the wall's list). Its lists are made per
// wall; a growth on the test blocks has no wall at the median and at most 0.44 per outline
// edge.
fn weld_walls(m: &mut Mesh, n: usize, walls: &[(F2, F2)]) {
    if walls.is_empty() {
        return;
    }
    // per wall: the half-edges of the real faces that lie along it
    let mut per: Vec<Vec<usize>> = vec![Vec::new(); walls.len()];
    for h in 0..m.len() {
        let f = m.face[h];
        if f != NONE && f >= n && m.twin[h] != NONE && m.from[h] != NONE && m.to[h] != NONE {
            let t = m.twin[h];
            if m.face[t] != f {
                per[f - n].push(t);
            }
        }
    }
    for (wi, real) in per.iter().enumerate() {
        if real.len() < 2 {
            continue;
        }
        let (o, d) = walls[wi];
        let par = |m: &Mesh, p: usize| fdot(fsub(m.p(p), o), d);
        // every point on the wall, in order along it
        let mut ps: Vec<(f64, usize)> = Vec::new();
        for &t in real {
            for p in [m.from[t], m.to[t]] {
                let r = m.find(p);
                ps.push((par(m, r), r));
            }
        }
        ps.sort_by(|a, b| fcmp(a.0, b.0).then(a.1.cmp(&b.1)));
        ps.dedup();
        let mut slots: Vec<(f64, usize)> = Vec::new();
        for &(sv, p) in &ps {
            match slots.last() {
                Some(&(ls, lp)) if sv - ls <= 1e-6 => m.union(lp, p),
                _ => slots.push((sv, p)),
            }
        }
        for s in slots.iter_mut() {
            s.1 = m.find(s.1);
        }
        // cut every half-edge along the wall at the points between its ends
        let mut parts: Vec<usize> = Vec::new();
        for &t in real {
            let (a, b) = (par(m, m.from[t]), par(m, m.to[t]));
            let (lo, hi) = (fmin(a, b) + 1e-6, fmax(a, b) - 1e-6);
            let mut inner: Vec<usize> = slots
                .iter()
                .filter(|x| x.0 > lo && x.0 < hi)
                .map(|x| x.1)
                .collect();
            if a >= b {
                inner.reverse();
            }
            let mut h = t;
            for p in inner {
                let h2 = m.split(h, p);
                parts.push(h);
                h = h2;
            }
            parts.push(h);
        }
        // pair the two directions over each stretch between neighbouring points
        let mut up: BTreeMap<usize, usize> = BTreeMap::new();
        let mut down: BTreeMap<usize, usize> = BTreeMap::new();
        for &h in &parts {
            let (a, b) = (m.find(m.from[h]), m.find(m.to[h]));
            let (ia, ib) = (
                slots.iter().position(|x| x.1 == a),
                slots.iter().position(|x| x.1 == b),
            );
            let (Some(ia), Some(ib)) = (ia, ib) else {
                continue;
            };
            if ib == ia + 1 {
                up.entry(ia).or_insert(h);
            } else if ia == ib + 1 {
                down.entry(ib).or_insert(h);
            }
        }
        for (i, &h) in &up {
            if let Some(&g) = down.get(i) {
                // the wall's own half-edges lose their partners
                for x in [h, g] {
                    let o = m.twin[x];
                    if o != NONE && m.twin[o] == x {
                        m.twin[o] = NONE;
                    }
                }
                m.pair(h, g);
            }
        }
    }
}
