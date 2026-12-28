// SPDX-License-Identifier: GPL-3.0-or-later

//! The exact union of polygons that share boundary (`docs/parcels.md` section 10.2, item 6).
//!
//! The parts are counter-clockwise lattice polygons without common area: neighbouring parcels
//! of one cut. Their union is found on the edges alone. Every edge is first cut at every vertex
//! of any part that lies exactly on it, so two parts that run along each other have the same
//! pieces of edge there, one the reverse of the other. Such a pair cancels: it is inside the
//! union. What is left must be one closed walk that visits no point twice.
//!
//! Integers only, no tolerance: two parts whose shared boundary differs by a millimetre do not
//! cancel there, and the union is refused.

use crate::simulation::parcels::geom::{dot, is_simple, len2, orient, sub, twice_area};
use crate::simulation::parcels::types::Point;

/// Buffers of [`union_of`], kept by the caller so that a run of unions allocates once.
#[derive(Clone, Debug, Default)]
pub struct UnionScratch {
    // every vertex of every part, sorted, each once
    vertices: Vec<Point>,
    // the vertices lying strictly inside the edge at hand, with their place along it
    on_edge: Vec<(i128, Point)>,
    // the directed pieces of edge, sorted; then those that no reverse cancels
    pieces: Vec<(Point, Point)>,
    left: Vec<(Point, Point)>,
}

/// The union of `parts` as one polygon, written into `out` from its smallest vertex,
/// counter-clockwise. Returns `false` (and leaves `out` unspecified) when the union is not one
/// simple polygon: the parts only touch at a point, do not touch, enclose a hole, or their
/// shared boundary is not exactly common.
///
/// The steps: every edge is cut at every vertex of any part lying strictly inside it; a piece
/// that occurs as often as its exact reverse is dropped; a piece left twice, or two pieces
/// left that start at one point, refuse the union; the rest is walked from its smallest
/// vertex and must close after using every piece, with positive area and as a simple polygon.
///
/// No vertex is dropped: a point where two parts met stays in the outline even when the
/// outline runs straight through it.
///
/// `O(v log v + e k + v^2)` for `v` vertices in all, `e` edges and `k` vertices within the
/// `x` extent of an edge; the last term is the simple-polygon test of the result. No
/// allocation once `scratch` and `out` have grown.
pub fn union_of(parts: &[&[Point]], scratch: &mut UnionScratch, out: &mut Vec<Point>) -> bool {
    let UnionScratch {
        vertices,
        on_edge,
        pieces,
        left,
    } = scratch;
    vertices.clear();
    for part in parts {
        vertices.extend_from_slice(part);
    }
    vertices.sort_unstable();
    vertices.dedup();

    // the directed edges, each cut at the vertices on it
    pieces.clear();
    for part in parts {
        let m = part.len();
        for i in 0..m {
            let (a, b) = (part[i], part[(i + 1) % m]);
            if a == b {
                continue;
            }
            let d = sub(b, a);
            let l2 = len2(d);
            let (lo, hi) = (
                [a[0].min(b[0]), a[1].min(b[1])],
                [a[0].max(b[0]), a[1].max(b[1])],
            );
            on_edge.clear();
            // the list is sorted by x, then y: only the vertices within the edge's x extent
            let first = vertices.partition_point(|q| q[0] < lo[0]);
            for &q in vertices[first..].iter().take_while(|q| q[0] <= hi[0]) {
                if q[1] < lo[1] || q[1] > hi[1] || q == a || q == b || orient(a, b, q) != 0 {
                    continue;
                }
                let t = dot(sub(q, a), d);
                if t > 0 && t < l2 {
                    on_edge.push((t, q));
                }
            }
            on_edge.sort_unstable();
            let mut prev = a;
            for &(_, q) in on_edge.iter() {
                pieces.push((prev, q));
                prev = q;
            }
            pieces.push((prev, b));
        }
    }
    pieces.sort_unstable();

    // a piece cancels against its exact reverse, count for count
    left.clear();
    let count_of = |piece: (Point, Point)| {
        let from = pieces.partition_point(|p| *p < piece);
        pieces[from..].iter().take_while(|p| **p == piece).count()
    };
    let mut i = 0;
    while i < pieces.len() {
        let piece = pieces[i];
        let same = pieces[i..].iter().take_while(|p| **p == piece).count();
        i += same;
        let reversed = count_of((piece.1, piece.0));
        if same <= reversed {
            continue;
        }
        // a piece left twice, or a second piece leaving the same point: no simple outline
        if same - reversed > 1 || left.last().is_some_and(|p| p.0 == piece.0) {
            return false;
        }
        left.push(piece);
    }
    let count = left.len();
    if count < 3 {
        return false;
    }

    // one closed walk from the smallest vertex; `left` is sorted by its start points
    let next = |p: Point| {
        let at = left.partition_point(|piece| piece.0 < p);
        left.get(at)
            .filter(|piece| piece.0 == p)
            .map(|piece| piece.1)
    };
    let start = left[0].0;
    out.clear();
    out.push(start);
    let mut at = left[0].1;
    while at != start {
        if out.len() > count {
            return false;
        }
        out.push(at);
        match next(at) {
            Some(p) => at = p,
            None => return false,
        }
    }
    out.len() == count && twice_area(out) > 0 && is_simple(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn union(parts: &[&[Point]]) -> Option<Vec<Point>> {
        let mut out = Vec::new();
        union_of(parts, &mut UnionScratch::default(), &mut out).then_some(out)
    }

    const A: [Point; 4] = [[0, 0], [10, 0], [10, 20], [0, 20]];
    const B: [Point; 4] = [[10, 0], [25, 0], [25, 30], [10, 30]];
    const C: [Point; 4] = [[25, 0], [40, 0], [40, 30], [25, 30]];

    #[test]
    fn a_shared_edge_is_cut_at_a_vertex_of_the_neighbour() {
        // B's left side is longer than A's right side: it is cut at (10, 20), the lower part
        // cancels against A's side and the upper part stays, so the union keeps that point
        assert_eq!(
            union(&[&A, &B]),
            Some(vec![
                [0, 0],
                [10, 0],
                [25, 0],
                [25, 30],
                [10, 30],
                [10, 20],
                [0, 20]
            ])
        );
        // the order of the parts and where each one starts do not matter
        let b_turned = [[25, 30], [10, 30], [10, 0], [25, 0]];
        assert_eq!(union(&[&b_turned, &A]), union(&[&A, &B]));
    }

    #[test]
    fn an_edge_and_its_exact_reverse_cancel() {
        // B and C share one whole edge, (25, 0) to (25, 30), in opposite directions
        let u = union(&[&B, &C]).expect("one polygon");
        assert_eq!(
            u,
            vec![[10, 0], [25, 0], [40, 0], [40, 30], [25, 30], [10, 30]]
        );
        assert!(!u.windows(2).any(|w| w[0][0] == 25 && w[1][0] == 25));
        // three in a row: the area is the sum of the parts
        let u3 = union(&[&A, &B, &C]).expect("one polygon");
        assert_eq!(
            twice_area(&u3),
            twice_area(&A) + twice_area(&B) + twice_area(&C)
        );
        // a part alone is its own union, from its smallest vertex
        assert_eq!(union(&[&B]), Some(B.to_vec()));
    }

    #[test]
    fn a_union_that_would_touch_itself_is_refused() {
        // apart
        assert_eq!(union(&[&A, &C]), None);
        // touching at one point only, (10, 20): two outlines through one point
        let corner = [[10, 20], [20, 20], [20, 40], [10, 40]];
        assert_eq!(union(&[&A, &corner]), None);
        // a U and the bar that closes it: the union encloses a hole, and its outline would be
        // two walks
        let u_shape = [
            [0, 0],
            [30, 0],
            [30, 30],
            [20, 30],
            [20, 10],
            [10, 10],
            [10, 30],
            [0, 30],
        ];
        let bar = [[0, 30], [30, 30], [30, 40], [0, 40]];
        assert_eq!(union(&[&u_shape, &bar]), None);
        // two parts that meet along an edge and again at a single point further on: the
        // outline would pass that point twice
        let notched = [[0, 0], [40, 0], [40, 10], [30, 20], [20, 10], [0, 10]];
        let over = [[0, 10], [20, 10], [20, 20], [30, 20], [30, 30], [0, 30]];
        assert_eq!(union(&[&notched, &over]), None);
        // the shared boundary is a millimetre apart: nothing cancels
        let shifted = [[11, 0], [25, 0], [25, 30], [11, 30]];
        assert_eq!(union(&[&A, &shifted]), None);
        // the same part twice: every piece is left twice
        assert_eq!(union(&[&A, &A]), None);
    }
}
