// SPDX-License-Identifier: GPL-3.0-or-later

//! The region step of the box split (`docs/parcels.md` section 9.2 (b)): the free land of a
//! piece that still holds built parcels, as the piece's outer ring minus those parcels.
//!
//! No new point is made except the feet of blocked frontage: a region's vertices are vertices
//! of the ring and of the built parcels. Integers only. The step runs once per leaf that holds
//! built parcels which did not fit the split tree, not per parcel (the strips run it once per
//! cut, over every built and kept parcel), so the points to put in are kept in ordered maps.
//! The directed edges, of which there is one per vertex and more, are looked up in sorted
//! lists.

use super::cut::{Ring, TAG_BLOCKED, TAG_BUILT, clean_ring};
use crate::simulation::parcels::geom::{
    Place, cross, dot, is_simple, len2, orient, point_in_polygon, round_inward, sub, twice_area,
};
use crate::simulation::parcels::hash::mix;
use crate::simulation::parcels::types::{BuiltParcel, Point};
use std::collections::BTreeMap;

/// One region of free land: a counter-clockwise outer ring that starts at its smallest vertex,
/// then any clockwise holes (built parcels that touch nothing else), and the region's key.
pub(in crate::simulation::parcels) struct Region {
    pub rings: Vec<Ring>,
    pub key: u64,
}

/// What the region step reads of the block.
pub(in crate::simulation::parcels) struct RegionInput<'a> {
    /// The outline's edges: what a tag below [`TAG_BLOCKED`] stands for.
    pub outline_edges: &'a [(Point, Point)],
    /// Whether each outline edge is a street edge.
    pub street: &'a [bool],
    /// The blocked frontage reach in millimetres: the smaller of `W` and `D`.
    pub blocked_reach: i64,
    /// All built parcels of the block; a piece names its own by index.
    pub built: &'a [BuiltParcel],
}

fn bounds(p: &[Point]) -> [i64; 4] {
    let mut r = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    for q in p {
        r[0] = r[0].min(q[0]);
        r[1] = r[1].min(q[1]);
        r[2] = r[2].max(q[0]);
        r[3] = r[3].max(q[1]);
    }
    r
}

fn boxes_apart(a: &[i64; 4], b: &[i64; 4]) -> bool {
    a[2] <= b[0] || b[2] <= a[0] || a[3] <= b[1] || b[3] <= a[1]
}

// Order of the directions `d1` and `d2` clockwise from the reference direction `r`, for the
// face walk: the first edge clockwise from the way back is the next edge of the same face.
fn clockwise_before(r: Point, d1: Point, d2: Point) -> bool {
    let half = |d: Point| -> i32 {
        let c = cross(r, d);
        if c < 0 {
            0
        } else if c == 0 && dot(r, d) < 0 {
            1
        } else if c > 0 {
            2
        } else {
            3
        }
    };
    let (h1, h2) = (half(d1), half(d2));
    if h1 != h2 {
        return h1 < h2;
    }
    cross(d1, d2) < 0
}

// Points to put into the edges of the rings: per ring and edge, (position along the edge,
// point).
type Inserts = Vec<BTreeMap<usize, Vec<(i128, Point)>>>;

// Step 1, points made common. A built parcel's vertex that is no vertex of another ring, lies
// strictly within the extent of one of its edges, and is within the lattice rounding of that
// edge (inside the piece's ring: on its line or left of it; outside another built parcel: on
// its line or right of it) is put into the nearest such edge, so that edges which are one line
// on the ground are one line here. Against a ring edge that is a part of an outline edge the
// distance is measured to the outline's own edge, as the checker measures frontage.
fn common_points(
    input: &RegionInput,
    rings: &[(Vec<Point>, Vec<u32>)],
    boxes: &[[i64; 4]],
    inserts: &mut Inserts,
) {
    for ri in 1..rings.len() {
        for &p in &rings[ri].0 {
            for hj in 0..rings.len() {
                let b = &boxes[hj];
                if hj == ri
                    || p[0] < b[0] - 2
                    || p[0] > b[2] + 2
                    || p[1] < b[1] - 2
                    || p[1] > b[3] + 2
                {
                    continue;
                }
                let h = &rings[hj].0;
                let m = h.len();
                if h.contains(&p) {
                    continue;
                }
                // (cross^2, |edge|^2, edge, position along it) of the nearest edge so far
                let mut best: Option<(i128, i128, usize, i128)> = None;
                for e in 0..m {
                    let (a, b) = (h[e], h[(e + 1) % m]);
                    let d = sub(b, a);
                    let t = dot(sub(p, a), d);
                    if t <= 0 || t >= len2(d) {
                        continue;
                    }
                    let tag = rings[hj].1[e];
                    let (c, l2) = if hj == 0 && tag < TAG_BLOCKED {
                        let (ra, rb) = input.outline_edges[tag as usize];
                        (cross(sub(rb, ra), sub(p, ra)), len2(sub(rb, ra)))
                    } else {
                        (cross(d, sub(p, a)), len2(d))
                    };
                    if (hj == 0 && c < 0) || (hj > 0 && c > 0) {
                        continue;
                    }
                    if c * c > 2 * l2 {
                        continue;
                    }
                    if best.is_none_or(|b| c * c * b.1 < b.0 * l2) {
                        best = Some((c * c, l2, e, t));
                    }
                }
                if let Some((_, _, e, t)) = best {
                    inserts[hj].entry(e).or_default().push((t, p));
                }
            }
        }
    }
}

// Step 2, blocked frontage. For every ring edge that is a street edge and every built parcel:
// the parcel's vertices within the edge's extent, on its inner side and within the blocked
// frontage reach of its line are taken; if they span more than a point along the edge, the
// feet of the two outermost on the outline's own edge (exact fraction, rounded once; a vertex
// already within the rounding of the edge is its own foot) are put into the edge, and the
// stretch between them is returned as blocked: per edge, (start, end) along it.
fn blocked_frontage(
    input: &RegionInput,
    rings: &[(Vec<Point>, Vec<u32>)],
    boxes: &[[i64; 4]],
    inserts: &mut Inserts,
) -> BTreeMap<usize, Vec<(i128, i128)>> {
    let mut blocked: BTreeMap<usize, Vec<(i128, i128)>> = BTreeMap::new();
    let reach = input.blocked_reach;
    let g2 = reach as i128 * reach as i128;
    let h = &rings[0].0;
    let m = h.len();
    for e in 0..m {
        let tag = rings[0].1[e];
        if !(tag < TAG_BLOCKED && input.street[tag as usize]) {
            continue;
        }
        let (a, b) = (h[e], h[(e + 1) % m]);
        let d = sub(b, a);
        let l2 = len2(d);
        let (ra, rb) = input.outline_edges[tag as usize];
        let rd = sub(rb, ra);
        let rl2 = len2(rd);
        let edge_box = [
            a[0].min(b[0]) - reach,
            a[1].min(b[1]) - reach,
            a[0].max(b[0]) + reach,
            a[1].max(b[1]) + reach,
        ];
        for ri in 1..rings.len() {
            if boxes_apart(&edge_box, &boxes[ri]) {
                continue;
            }
            // the outermost vertices of this built parcel in the band behind the edge
            let mut ends: Option<((i128, Point), (i128, Point))> = None;
            for &p in &rings[ri].0 {
                let t = dot(sub(p, a), d);
                let c = cross(d, sub(p, a));
                if t < 0 || t > l2 || c < 0 || c * c > g2 * l2 {
                    continue;
                }
                ends = Some(match ends {
                    None => ((t, p), (t, p)),
                    Some((lo, hi)) => (lo.min((t, p)), hi.max((t, p))),
                });
            }
            let Some((lo, hi)) = ends else { continue };
            if lo.0 == hi.0 {
                continue;
            }
            let mut stretch = [0i128; 2];
            for (k, (_, p)) in [lo, hi].into_iter().enumerate() {
                let tr = dot(sub(p, ra), rd);
                let cr = cross(rd, sub(p, ra));
                let foot = if cr >= 0 && cr * cr <= 2 * rl2 {
                    p
                } else {
                    let num = [
                        ra[0] as i128 * rl2 + rd[0] as i128 * tr,
                        ra[1] as i128 * rl2 + rd[1] as i128 * tr,
                    ];
                    round_inward(num, rl2, ra, rb)
                };
                let tf = dot(sub(foot, a), d);
                stretch[k] = tf.clamp(0, l2);
                if tf > 0 && tf < l2 && foot != a && foot != b {
                    inserts[0].entry(e).or_default().push((tf, foot));
                }
            }
            if stretch[1] > stretch[0] {
                blocked.entry(e).or_default().push((stretch[0], stretch[1]));
            }
        }
    }
    blocked
}

// Step 3, the directed edges with free land on their left: the ring's edges, and the built
// parcels' edges reversed, each with the points of steps 1 and 2 put in; then every edge is cut
// at every vertex of any ring that lies exactly on it, and an edge and its exact reverse cancel.
// Returns the edges and which of them cancelled.
fn directed_edges(
    rings: &[(Vec<Point>, Vec<u32>)],
    inserts: &Inserts,
    blocked: &BTreeMap<usize, Vec<(i128, i128)>>,
) -> (Vec<(Point, Point, u32)>, Vec<bool>) {
    let mut edges: Vec<(Point, Point, u32)> = Vec::new();
    let mut nodes: Vec<Point> = Vec::new();
    let mut chain: Vec<(Point, u32)> = Vec::new();
    for (ri, (pts, tags)) in rings.iter().enumerate() {
        let m = pts.len();
        chain.clear();
        for e in 0..m {
            chain.push((pts[e], tags[e]));
            if let Some(ins) = inserts[ri].get(&e) {
                let mut ins = ins.clone();
                ins.sort_unstable();
                ins.dedup();
                for (_, p) in ins {
                    if chain[chain.len() - 1].0 != p {
                        chain.push((p, tags[e]));
                    }
                }
            }
            if ri != 0 {
                continue;
            }
            if let Some(stretches) = blocked.get(&e) {
                // the parts of this edge that lie inside a blocked stretch
                let (a, b) = (pts[e], pts[(e + 1) % m]);
                let d = sub(b, a);
                let first = chain.iter().rposition(|q| q.0 == a).unwrap_or(0);
                for k in first..chain.len() {
                    let p0 = chain[k].0;
                    let p1 = if k + 1 < chain.len() {
                        chain[k + 1].0
                    } else {
                        b
                    };
                    let (t0, t1) = (dot(sub(p0, a), d), dot(sub(p1, a), d));
                    if stretches.iter().any(|&(lo, hi)| t0 >= lo && t1 <= hi) {
                        chain[k].1 = TAG_BLOCKED;
                    }
                }
            }
        }
        let c = chain.len();
        for k in 0..c {
            let (a, b) = (chain[k].0, chain[(k + 1) % c].0);
            if a == b {
                continue;
            }
            nodes.push(a);
            if ri == 0 {
                edges.push((a, b, chain[k].1));
            } else {
                edges.push((b, a, TAG_BUILT));
            }
        }
    }
    nodes.sort_unstable();
    nodes.dedup();
    let mut fine: Vec<(Point, Point, u32)> = Vec::new();
    let mut on: Vec<(i128, Point)> = Vec::new();
    for &(a, b, t) in &edges {
        let (x0, x1) = (a[0].min(b[0]), a[0].max(b[0]));
        let (y0, y1) = (a[1].min(b[1]), a[1].max(b[1]));
        on.clear();
        let lo = nodes.partition_point(|q| q[0] < x0);
        for &q in &nodes[lo..] {
            if q[0] > x1 {
                break;
            }
            if q[1] < y0 || q[1] > y1 || q == a || q == b {
                continue;
            }
            if orient(a, b, q) == 0 {
                on.push((dot(sub(q, a), sub(b, a)), q));
            }
        }
        on.sort_unstable();
        let mut prev = a;
        for &(_, q) in &on {
            fine.push((prev, q, t));
            prev = q;
        }
        fine.push((prev, b, t));
    }
    // the edges by their two ends and then by their number: the edges from one point to
    // another stand together, in the order in which they were made
    let mut by: Vec<(Point, Point, usize)> = fine
        .iter()
        .enumerate()
        .map(|(i, e)| (e.0, e.1, i))
        .collect();
    by.sort_unstable();
    let mut dead = vec![false; fine.len()];
    for (i, e) in fine.iter().enumerate() {
        if dead[i] {
            continue;
        }
        // the first edge still there that runs the other way between the same two points
        let back = (e.1, e.0);
        let from = by.partition_point(|x| (x.0, x.1) < back);
        let reverse = by[from..]
            .iter()
            .take_while(|x| (x.0, x.1) == back)
            .map(|x| x.2)
            .find(|&j| !dead[j]);
        if let Some(j) = reverse {
            dead[i] = true;
            dead[j] = true;
        }
    }
    (fine, dead)
}

// Step 4, the faces. From every unused edge walk: at the head of an edge take the unused edge
// that leaves it first clockwise from the way back. Whenever the walk returns to a point
// already on its path, the stretch since that point is closed off as a loop of its own.
// Returns the positive loops, the negative loops, and whether every walk closed.
fn walk_faces(fine: &[(Point, Point, u32)], dead: &[bool]) -> (Vec<Ring>, Vec<Ring>, bool) {
    // the edges that are left by their start point and then by their number: the edges that
    // leave one point stand together, in the order in which they were made
    let mut leaving: Vec<(Point, usize)> = fine
        .iter()
        .enumerate()
        .filter(|&(i, _)| !dead[i])
        .map(|(i, e)| (e.0, i))
        .collect();
    leaving.sort_unstable();
    let mut used = dead.to_vec();
    let mut outers: Vec<Ring> = Vec::new();
    let mut holes: Vec<Ring> = Vec::new();
    let mut closed = true;
    for start in 0..fine.len() {
        if used[start] {
            continue;
        }
        let mut path: Vec<(Point, u32)> = Vec::new();
        let mut cur = start;
        let mut steps = 0;
        loop {
            used[cur] = true;
            let (a, b, t) = fine[cur];
            path.push((a, t));
            if let Some(j) = path.iter().position(|q| q.0 == b) {
                let mut ring = Ring::default();
                for (p, t) in path.drain(j..) {
                    ring.points.push(p);
                    ring.tags.push(t);
                }
                clean_ring(&mut ring);
                if ring.points.len() >= 3 {
                    let area = twice_area(&ring.points);
                    if area > 0 {
                        outers.push(ring);
                    } else if area < 0 {
                        holes.push(ring);
                    }
                }
            }
            let back = sub(a, b);
            let mut next: Option<usize> = None;
            let from = leaving.partition_point(|x| x.0 < b);
            for &(_, j) in leaving[from..].iter().take_while(|x| x.0 == b) {
                if used[j] {
                    continue;
                }
                let d = sub(fine[j].1, b);
                if next.is_none_or(|x| clockwise_before(back, d, sub(fine[x].1, b))) {
                    next = Some(j);
                }
            }
            steps += 1;
            match next {
                Some(j) if steps <= 4 * fine.len() + 8 => cur = j,
                _ => break,
            }
        }
        if !path.is_empty() {
            // an open end: the edges did not close (cannot happen with built parcels inside
            // the ring)
            closed = false;
        }
    }
    (outers, holes, closed)
}

/// The free land of the ring `base` round the built parcels `inside` (indices into
/// `input.built`), for a piece with key `key`: regions sorted by their vertex lists, each from
/// its smallest vertex, with the key `mix(key ^ mix(mix(x) ^ y ^ 0x2E6))` of that vertex.
///
/// A positive loop that is no simple polygon is left out (its land stays unbuilt). A negative
/// loop is a hole and goes to the smallest region that holds all its points and one of them
/// strictly; a hole that is no simple ring takes every region that holds it out.
///
/// `O(b n)` to make points common and to find blocked frontage for `b` built vertices and `n`
/// ring vertices, then `O(E log E + E k)` for `E` directed edges with `k` vertices on one edge.
pub(in crate::simulation::parcels) fn free_regions(
    input: &RegionInput,
    base: &Ring,
    inside: &[u32],
    key: u64,
) -> Vec<Region> {
    let mut rings: Vec<(Vec<Point>, Vec<u32>)> = vec![(base.points.clone(), base.tags.clone())];
    for &pi in inside {
        let p = &input.built[pi as usize].polygon;
        rings.push((p.clone(), vec![TAG_BUILT; p.len()]));
    }
    let boxes: Vec<[i64; 4]> = rings.iter().map(|r| bounds(&r.0)).collect();
    let mut inserts: Inserts = vec![BTreeMap::new(); rings.len()];
    common_points(input, &rings, &boxes, &mut inserts);
    let blocked = blocked_frontage(input, &rings, &boxes, &mut inserts);
    let (fine, dead) = directed_edges(&rings, &inserts, &blocked);
    let (mut outers, holes, closed) = walk_faces(&fine, &dead);
    if !closed {
        return Vec::new();
    }
    outers.retain(|r| is_simple(&r.points));
    let mut out: Vec<Vec<Ring>> = outers.into_iter().map(|r| vec![r]).collect();
    let mut spoiled = vec![false; out.len()];
    let holds = |outer: &[Point], q: &Point| point_in_polygon(outer, *q);
    for mut hole in holes {
        let reversed: Vec<Point> = hole.points.iter().rev().copied().collect();
        if !is_simple(&reversed) {
            for (k, o) in out.iter().enumerate() {
                if hole
                    .points
                    .iter()
                    .all(|q| holds(&o[0].points, q) != Place::Outside)
                {
                    spoiled[k] = true;
                }
            }
            continue;
        }
        let mut best: Option<(i128, usize)> = None;
        for (k, o) in out.iter().enumerate() {
            let outer = &o[0].points;
            if hole
                .points
                .iter()
                .all(|q| holds(outer, q) != Place::Outside)
                && hole.points.iter().any(|q| holds(outer, q) == Place::Inside)
            {
                let area = twice_area(outer);
                if best.is_none_or(|b| area < b.0) {
                    best = Some((area, k));
                }
            }
        }
        if let Some((_, k)) = best {
            // a hole starts at its smallest point, so that it does not depend on the walk
            hole.start_at_smallest();
            out[k].push(hole);
        }
    }
    let mut regions: Vec<Region> = out
        .into_iter()
        .zip(spoiled)
        .filter(|(_, spoiled)| !spoiled)
        .map(|(mut rings, _)| {
            rings[0].start_at_smallest();
            let p0 = rings[0].points[0];
            rings[1..].sort_by(|a, b| a.points.cmp(&b.points));
            Region {
                rings,
                key: mix(key ^ mix(mix(p0[0] as u64) ^ p0[1] as u64 ^ 0x2E6)),
            }
        })
        .collect();
    regions.sort_by(|a, b| a.rings[0].points.cmp(&b.rings[0].points));
    regions
}
