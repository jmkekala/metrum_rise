// SPDX-License-Identifier: GPL-3.0-or-later

//! Dead ends guessed from a block's shape, as the research prototype did on survey blocks
//! (`docs/parcels.md` section 7.2). A preparation of the test blocks.
//!
//! Survey data has no roads, so the prototype took two shapes for the end of a dead-end road.
//! Its recorded results on the test blocks hold only with these guesses applied. In the game a
//! dead end is a road end and comes from the road graph (section 3.9): the split reads
//! [`BlockSide::dead_end`](crate::simulation::parcels::BlockSide) and never calls this file.
//! Only the tests and the benchmark do, to prepare the test blocks.

use crate::simulation::parcels::geom::{cross, dot, len2, round_len, sub, twice_area};
use crate::simulation::parcels::types::{EdgeKind, Point};

// Is the turn from direction `p` to direction `q` a turn to the right of 45 degrees or more
// (and under 180)?
fn right45(p: Point, q: Point) -> bool {
    let (c, d) = (cross(p, q), dot(p, q));
    c < 0 && (d <= 0 || -c >= d)
}

// The total turn along the directions `ds` (each step turns by less than 180 degrees) is a
// turn to the right of 150 degrees or more. Exact: the direction is followed round, counting
// each passage through the direction opposite to the first.
fn right150(ds: &[Point]) -> bool {
    let d0 = ds[0];
    let mut wraps = 0i32;
    for k in 1..ds.len() {
        let (p, q) = (ds[k - 1], ds[k]);
        let (cp, cq) = (cross(d0, p), cross(d0, q));
        let t = cross(p, q);
        if t < 0 && cp < 0 && (cq > 0 || (cq == 0 && dot(d0, q) < 0)) {
            wraps -= 1;
        } else if t > 0 && (cp > 0 || (cp == 0 && dot(d0, p) < 0)) && cq < 0 {
            wraps += 1;
        }
    }
    let q = ds[ds.len() - 1];
    let (c, d) = (cross(d0, q), dot(d0, q));
    // the last direction lies 150 degrees or more to the right of the first
    let far = d < 0 && 4 * d * d >= 3 * len2(d0) * len2(q);
    wraps < 0 || (wraps == 0 && c < 0 && far)
}

// The two guesses on a counter-clockwise ring; `kinds` and `labels` are changed in place.
fn guess_ccw(pts: &[Point], kinds: &mut [EdgeKind], labels: &mut [i32], stub: i64) -> Vec<bool> {
    let n = pts.len();
    let mut dead = vec![false; n];
    let dir = |e: usize| sub(pts[(e + 1) % n], pts[e]);
    let mut next = labels.iter().copied().max().unwrap_or(0).max(0) + 1;
    // a run of curb returns between two street edges over which the outline turns right by
    // 150 degrees or more: its edges become street frontage of a side of their own
    for s in 0..n {
        if kinds[s] != EdgeKind::CurbReturn || kinds[(s + n - 1) % n] == EdgeKind::CurbReturn {
            continue;
        }
        let mut m = 1;
        while m < n && kinds[(s + m) % n] == EdgeKind::CurbReturn {
            m += 1;
        }
        let street = |e: usize| kinds[e] == EdgeKind::Street && labels[e] >= 0;
        let (pe, ne) = ((s + n - 1) % n, (s + m) % n);
        if m >= n || !street(pe) || !street(ne) {
            continue;
        }
        let mut ds: Vec<Point> = vec![dir(pe)];
        ds.extend((0..m).map(|i| dir((s + i) % n)).filter(|d| len2(*d) > 0));
        ds.push(dir(ne));
        if right150(&ds) {
            for i in 0..m {
                let e = (s + i) % n;
                kinds[e] = EdgeKind::Street;
                labels[e] = next;
                dead[e] = true;
            }
            next += 1;
        }
    }
    // a street stub: an unbroken run of street edges with one side label, not the whole
    // outline, at most `stub` long, where the outline turns right by 45 degrees or more at both
    // its first and its last vertex (against the nearest edges of non-zero length)
    let street = |e: usize| kinds[e] == EdgeKind::Street && labels[e] >= 0;
    for s in 0..n {
        let pe = (s + n - 1) % n;
        if !street(s) || (street(pe) && labels[pe] == labels[s]) {
            continue;
        }
        let mut m = 1;
        while m < n && street((s + m) % n) && labels[(s + m) % n] == labels[s] {
            m += 1;
        }
        if m >= n {
            continue;
        }
        let len: i64 = (0..m).map(|i| round_len(len2(dir((s + i) % n)))).sum();
        if len > stub {
            continue;
        }
        let before = (1..n).map(|i| dir((s + n - i) % n)).find(|d| len2(*d) > 0);
        let first = (0..m).map(|i| dir((s + i) % n)).find(|d| len2(*d) > 0);
        let last = (0..m)
            .rev()
            .map(|i| dir((s + i) % n))
            .find(|d| len2(*d) > 0);
        let after = (0..n).map(|i| dir((s + m + i) % n)).find(|d| len2(*d) > 0);
        let (Some(b), Some(f), Some(l), Some(a)) = (before, first, last, after) else {
            continue;
        };
        if right45(b, f) && right45(l, a) {
            for i in 0..m {
                dead[(s + i) % n] = true;
            }
        }
    }
    dead
}

/// The research prototype's two guesses of dead ends from a block's shape. `kinds` and `labels`
/// (one street side label per edge, negative for none) are changed in place: a run of curb
/// returns round a road end becomes street edges with a label of their own. Returns one flag
/// per edge, set on the edges of a dead-end side. The outline may run either way round.
///
/// - A run of curb returns between two street edges over which the outline turns right by 150
///   degrees or more.
/// - A street stub: an unbroken run of street edges with one side label, not the whole
///   outline, at most `stub_limit` long (1.5 times the building rectangle's width), where the
///   outline turns right by 45 degrees or more at both its first and its last vertex.
///
/// Not for the game: there a dead end is a road end and the block maker marks it.
pub fn guess_dead_ends(
    outline: &[Point],
    kinds: &mut [EdgeKind],
    labels: &mut [i32],
    stub_limit: i64,
) -> Vec<bool> {
    let n = outline.len();
    if twice_area(outline) >= 0 {
        return guess_ccw(outline, kinds, labels, stub_limit);
    }
    // a clockwise outline: work on the reversed ring and map back (edge j of the reversed ring
    // is edge n - 2 - j)
    let map = |j: usize| (2 * n - 2 - j) % n;
    let pts: Vec<Point> = outline.iter().rev().copied().collect();
    let mut reversed_kinds: Vec<EdgeKind> = (0..n).map(|j| kinds[map(j)]).collect();
    let mut reversed_labels: Vec<i32> = (0..n).map(|j| labels[map(j)]).collect();
    let reversed_dead = guess_ccw(&pts, &mut reversed_kinds, &mut reversed_labels, stub_limit);
    let mut dead = vec![false; n];
    for j in 0..n {
        kinds[map(j)] = reversed_kinds[j];
        labels[map(j)] = reversed_labels[j];
        dead[map(j)] = reversed_dead[j];
    }
    dead
}
