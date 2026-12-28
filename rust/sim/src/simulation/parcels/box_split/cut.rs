// SPDX-License-Identifier: GPL-3.0-or-later

//! The cut of a piece of land along a straight line (`docs/parcels.md` section 8.4).
//!
//! The box split cuts every piece with it, and the block maker cuts land round a hole with it
//! (section 3.6). Integers only: a cut end is a lattice point made once, by inward rounding
//! against the outline's own edge, and both sides of the cut use that one point, so the pieces
//! of a cut cannot overlap after rounding.

use super::shape::axis_value;
use crate::simulation::parcels::geom::{
    Place, dot, is_simple, len2, orient, point_in_polygon, round_inward, sub, twice_area,
};
use crate::simulation::parcels::types::Point;

/// Edge tag: the edge was made by a cut.
pub const TAG_CUT: u32 = u32::MAX;
/// Edge tag: the edge of a built parcel.
pub const TAG_BUILT: u32 = u32::MAX - 1;
/// Edge tag: a stretch of a street edge with a built parcel close behind it; it is no street
/// frontage for anyone else.
pub const TAG_BLOCKED: u32 = u32::MAX - 2;

/// A closed ring of lattice points with a tag on every edge.
///
/// `tags[i]` belongs to the edge from `points[i]` to `points[i + 1]` (the last edge back to
/// point 0). A tag below [`TAG_BLOCKED`] is the number of an outline edge the ring edge is a
/// part of; the three highest values are [`TAG_CUT`], [`TAG_BUILT`] and [`TAG_BLOCKED`].
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ring {
    /// The ring's vertices: counter-clockwise for an outer ring, clockwise for a hole.
    pub points: Vec<Point>,
    /// One tag per edge; as long as `points`.
    pub tags: Vec<u32>,
}

impl Ring {
    /// Turns the ring to start at its smallest vertex (x, then y). `O(n)`.
    pub fn start_at_smallest(&mut self) {
        let m = (0..self.points.len())
            .min_by_key(|&i| self.points[i])
            .unwrap_or(0);
        self.points.rotate_left(m);
        self.tags.rotate_left(m);
    }
}

/// One piece of a cut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CutPiece {
    /// Ring 0 is the piece's counter-clockwise outer ring; any others are clockwise holes the
    /// cut did not touch.
    pub rings: Vec<Ring>,
    /// Which side of the line the piece lies on: -1 the negative side, 1 the positive side.
    pub side: i32,
    /// The least value, on the axis along the line, of the piece's cut end points.
    pub first_along: i128,
    /// The end points of the cut segments on the piece's outer ring, two per segment.
    pub cut_ends: Vec<Point>,
}

/// Buffers of the cut, kept by the caller so that a run of cuts allocates only its results.
#[derive(Clone, Debug, Default)]
pub struct CutScratch {
    points: Vec<Point>,
    tags: Vec<u32>,
    side: Vec<i128>,
    crossing: Vec<bool>,
    next: Vec<usize>,
    order: Vec<(i128, usize)>,
    partner: Vec<usize>,
    seen: Vec<bool>,
    values: Vec<i128>,
    // the loop being walked and its cut end points; a loop that is kept is copied out of them
    // at its own length
    ring: Ring,
    ends: Vec<Point>,
}

#[cfg(any(test, feature = "test-support"))]
impl CutScratch {
    // Each buffer's address and capacity, for the tests that show a run of cuts allocates
    // nothing once the buffers have grown.
    pub(crate) fn buffer_marks(&self, out: &mut Vec<(usize, usize)>) {
        macro_rules! mark {
            ($($v:expr),*) => { $(out.push(($v.as_ptr() as usize, $v.capacity()));)* };
        }
        mark!(
            self.points,
            self.tags,
            self.side,
            self.crossing,
            self.next,
            self.order
        );
        mark!(
            self.partner,
            self.seen,
            self.values,
            self.ring.points,
            self.ring.tags,
            self.ends
        );
    }
}

const NONE: usize = usize::MAX;

// Takes repeated points and spikes (an edge that folds back exactly onto the one before it)
// out of a ring. What is left of two folded edges carries the longer edge's tag. `O(n)` per
// point taken out.
pub(super) fn clean_ring(r: &mut Ring) {
    loop {
        let n = r.points.len();
        if n < 3 {
            return;
        }
        // (vertex to take out, whether it is the tip of a spike)
        let mut hit = None;
        for i in 0..n {
            let (a, b, c) = (
                r.points[(i + n - 1) % n],
                r.points[i],
                r.points[(i + 1) % n],
            );
            if b == c {
                hit = Some((i, false));
                break;
            }
            if orient(a, b, c) == 0 && dot(sub(b, a), sub(c, b)) < 0 {
                hit = Some((i, true));
                break;
            }
        }
        let Some((i, spike)) = hit else { return };
        if spike {
            let before = (i + n - 1) % n;
            let (a, b, c) = (r.points[before], r.points[i], r.points[(i + 1) % n]);
            if len2(sub(c, b)) > len2(sub(b, a)) {
                r.tags[before] = r.tags[i];
            }
        }
        // an edge without length: the vertex goes and the edge before it ends at the same point
        r.points.remove(i);
        r.tags.remove(i);
    }
}

/// Cuts a piece along the line `axis value = tc`, where the axis values are those of the
/// direction `u` ([`axis_value`]: axis 0 is `dot(u, x)`, axis 1 is `cross(u, x)`); the other
/// axis measures position along the line. Returns the pieces, or `None` when the cut cannot be
/// made.
///
/// `rings[0]` is the piece's counter-clockwise outer ring and any others are clockwise holes.
/// `outline_edges[t]` is the segment a tag `t` below [`TAG_BLOCKED`] stands for.
///
/// 1. **Sides.** `s(v) = axis value of v - tc`; a vertex with `s = 0` counts as on the positive
///    side.
/// 2. **Crossings.** A vertex with `s = 0` is a crossing once for each of its two ring
///    neighbours with `s < 0`; twice (the line only touches the ring there) the cut cannot be
///    made. An edge whose ends have `s` of opposite strict signs gets one new point: the
///    meeting point of the line with the outline's own edge when the ring edge is tagged with
///    one, else with the ring edge, as an exact fraction rounded once by inward rounding. The
///    new point carries the edge's tag. Because the reference is the outline's own edge, a
///    point on a street edge is never more than one rounding inside the street line, however
///    often that stretch is cut again.
/// 3. **Pairs.** The crossings are sorted by their lattice points' value on the other axis.
///    Two with the same value, fewer than two, or an odd number: the cut cannot be made. The
///    1st and 2nd, the 3rd and 4th and so on are the ends of the cut segments.
/// 4. **Loops.** Every ring edge is walked once: follow the ring; on arriving at a crossing, go
///    along its cut segment to the partner (that edge is tagged [`TAG_CUT`]) and follow the
///    ring from there.
/// 5. **Clean-up.** Repeated points and spikes are taken out of a loop; a loop with fewer than
///    three points or no area is dropped.
/// 6. **Pieces.** A loop of positive area must be a simple polygon, else the cut cannot be
///    made. A loop of negative area must hold no cut segment; it is an untouched hole and goes
///    to the smallest positive loop that holds all its points. Fewer than two positive loops:
///    the cut cannot be made. The pieces are ordered negative side first, then by the least
///    other-axis value of their cut end points.
///
/// `O(n log n)` for `n` vertices, plus the simple-polygon test of each piece, which is
/// `O(n^2)`. The results are new rings, each made at its final length after it has passed the
/// tests of steps 5 and 6; nothing else is allocated once `scratch` has grown. Steps 1 to 5
/// and step 6's tests are [`cut_in_two`]'s too (one walk, `walk_loops`).
pub fn cut_along_line(
    rings: &[Ring],
    outline_edges: &[(Point, Point)],
    u: Point,
    axis: usize,
    tc: i128,
    scratch: &mut CutScratch,
) -> Option<Vec<CutPiece>> {
    let mut outers: Vec<CutPiece> = Vec::new();
    let mut holes: Vec<Ring> = Vec::new();
    walk_loops(rings, outline_edges, u, axis, tc, scratch, |ring, outer| {
        match outer {
            Some((side, first_along, ends)) => outers.push(CutPiece {
                rings: vec![ring.clone()],
                side,
                first_along,
                cut_ends: ends.to_vec(),
            }),
            None => holes.push(ring.clone()),
        }
        Some(())
    })?;
    if outers.len() < 2 {
        return None;
    }
    for hole in holes {
        // an untouched hole lies in exactly one piece: the smallest that holds all its points
        let mut best: Option<(i128, usize)> = None;
        for (k, c) in outers.iter().enumerate() {
            let outer = &c.rings[0].points;
            let place = |q: &Point| point_in_polygon(outer, *q);
            if hole.points.iter().all(|q| place(q) != Place::Outside)
                && hole.points.iter().any(|q| place(q) == Place::Inside)
            {
                let area = twice_area(outer);
                if best.is_none_or(|b| area < b.0) {
                    best = Some((area, k));
                }
            }
        }
        outers[best?.1].rings.push(hole);
    }
    outers.sort_by_key(|piece| (piece.side, piece.first_along));
    Some(outers)
}

/// One piece of a cut in two ([`cut_in_two`]), in a buffer the caller keeps.
#[derive(Clone, Debug, Default)]
pub struct CutHalf {
    /// The piece's counter-clockwise outer ring, its tags as [`cut_along_line`] gives them.
    pub ring: Ring,
    /// Which side of the line the piece lies on: -1 the negative side, 1 the positive side.
    pub side: i32,
}

/// The cut of [`cut_along_line`] when it makes exactly two pieces of one ring each, written
/// into the caller's `halves` in the order the walk finds them (not sorted: the caller tells
/// them apart by [`CutHalf::side`]); `false` for every other outcome (the cut cannot be made,
/// more than two pieces, or a hole, which `cut_along_line` would give to a piece or refuse).
/// The two rings are `cut_along_line`'s to the bit: the same walk (`walk_loops`) makes them.
/// The same bound; nothing is allocated once `scratch` and `halves` have grown.
pub fn cut_in_two(
    rings: &[Ring],
    outline_edges: &[(Point, Point)],
    u: Point,
    axis: usize,
    tc: i128,
    scratch: &mut CutScratch,
    halves: &mut [CutHalf; 2],
) -> bool {
    let mut count = 0;
    let walked = walk_loops(rings, outline_edges, u, axis, tc, scratch, |ring, outer| {
        // a hole or a third piece: not two pieces of one ring each, whatever the walk finds next
        let (side, _, _) = outer?;
        let half = halves.get_mut(count)?;
        half.ring.points.clear();
        half.ring.points.extend_from_slice(&ring.points);
        half.ring.tags.clear();
        half.ring.tags.extend_from_slice(&ring.tags);
        half.side = side;
        count += 1;
        Some(())
    });
    walked.is_some() && count == 2
}

// Steps 1 to 5 of `cut_along_line` and the tests of step 6, giving each loop that is kept to
// `keep` (the loop's ring, and for a piece its side, least along value and cut ends; `None` for
// an untouched hole). `None` when the cut cannot be made or `keep` stops the walk. The bound of
// `cut_along_line`; nothing is allocated once `scratch` has grown.
fn walk_loops(
    rings: &[Ring],
    outline_edges: &[(Point, Point)],
    u: Point,
    axis: usize,
    tc: i128,
    scratch: &mut CutScratch,
    mut keep: impl FnMut(&Ring, Option<(i32, i128, &[Point])>) -> Option<()>,
) -> Option<()> {
    let other = 1 - axis;
    let s = scratch;
    s.points.clear();
    s.tags.clear();
    s.side.clear();
    s.crossing.clear();
    s.next.clear();
    // every edge gets at most one crossing point: room for all of it at once, so that a block's
    // first cut (of its largest piece) makes each list once and no later cut grows one
    let most = 2 * rings.iter().map(|r| r.points.len()).sum::<usize>();
    s.points.reserve(most);
    s.tags.reserve(most);
    s.side.reserve(most);
    s.crossing.reserve(most);
    s.next.reserve(most);
    // the rings with the crossing points put in
    for r in rings {
        let n = r.points.len();
        let base = s.points.len();
        s.values.clear();
        s.values
            .extend(r.points.iter().map(|&p| axis_value(u, axis, p) - tc));
        for i in 0..n {
            let (a, b) = (r.points[i], r.points[(i + 1) % n]);
            let (sa, sb) = (s.values[i], s.values[(i + 1) % n]);
            // a vertex on the line is a crossing once for each neighbour on the negative side
            let count = if sa == 0 {
                (s.values[(i + n - 1) % n] < 0) as u32 + (sb < 0) as u32
            } else {
                0
            };
            if count == 2 {
                return None;
            }
            s.points.push(a);
            s.tags.push(r.tags[i]);
            s.side.push(sa);
            s.crossing.push(count == 1);
            if sa == 0 || sb == 0 || (sa > 0) == (sb > 0) {
                continue;
            }
            // a proper crossing: the point is made on the outline's own edge when the ring edge
            // is a part of one (so that it does not drift from the street line), else on the
            // ring edge itself
            let t = r.tags[i];
            let (ra, rb) = if t < TAG_BLOCKED {
                outline_edges.get(t as usize).copied().unwrap_or((a, b))
            } else {
                (a, b)
            };
            let (ta, tb) = (axis_value(u, axis, ra) - tc, axis_value(u, axis, rb) - tc);
            let mut den = tb - ta;
            if den == 0 {
                return None;
            }
            let mut num = [
                ra[0] as i128 * den - (rb[0] - ra[0]) as i128 * ta,
                ra[1] as i128 * den - (rb[1] - ra[1]) as i128 * ta,
            ];
            if den < 0 {
                den = -den;
                num = [-num[0], -num[1]];
            }
            s.points.push(round_inward(num, den, ra, rb));
            s.tags.push(t);
            s.side.push(0);
            s.crossing.push(true);
        }
        let m = s.points.len() - base;
        for k in 0..m {
            s.next.push(base + (k + 1) % m);
        }
    }
    let total = s.points.len();
    s.order.clear();
    s.order.extend(
        (0..total)
            .filter(|&i| s.crossing[i])
            .map(|i| (axis_value(u, other, s.points[i]), i)),
    );
    if s.order.len() < 2 || !s.order.len().is_multiple_of(2) {
        return None;
    }
    s.order.sort_unstable();
    if s.order.windows(2).any(|w| w[0].0 == w[1].0) {
        return None;
    }
    s.partner.clear();
    s.partner.resize(total, NONE);
    for &[(_, i), (_, j)] in s.order.as_chunks::<2>().0 {
        s.partner[i] = j;
        s.partner[j] = i;
    }
    // walk the loops
    s.seen.clear();
    s.seen.resize(total, false);
    for start in 0..total {
        if s.seen[start] {
            continue;
        }
        s.ring.points.clear();
        s.ring.tags.clear();
        s.ends.clear();
        let mut side = 0i32;
        let mut first_along = i128::MAX;
        let mut cur = start;
        let mut steps = 0;
        loop {
            s.ring.points.push(s.points[cur]);
            s.ring.tags.push(s.tags[cur]);
            s.seen[cur] = true;
            if side == 0 && s.side[cur] != 0 {
                side = if s.side[cur] > 0 { 1 } else { -1 };
            }
            let nx = s.next[cur];
            if s.partner[nx] != NONE {
                s.ring.points.push(s.points[nx]);
                s.ring.tags.push(TAG_CUT);
                let p = s.partner[nx];
                for q in [nx, p] {
                    s.ends.push(s.points[q]);
                    first_along = first_along.min(axis_value(u, other, s.points[q]));
                }
                cur = p;
            } else {
                cur = nx;
            }
            steps += 1;
            if cur == start {
                break;
            }
            if steps > 2 * total + 4 {
                return None;
            }
        }
        clean_ring(&mut s.ring);
        if s.ring.points.len() < 3 {
            continue;
        }
        let area = twice_area(&s.ring.points);
        if area == 0 {
            continue;
        }
        if area > 0 {
            if !is_simple(&s.ring.points) {
                return None;
            }
            let side = if side == 0 { 1 } else { side };
            keep(&s.ring, Some((side, first_along, &s.ends)))?;
        } else {
            if !s.ends.is_empty() {
                return None;
            }
            keep(&s.ring, None)?;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring(points: &[Point]) -> Ring {
        Ring {
            points: points.to_vec(),
            tags: (0..points.len() as u32).collect(),
        }
    }

    fn edges(points: &[Point]) -> Vec<(Point, Point)> {
        (0..points.len())
            .map(|i| (points[i], points[(i + 1) % points.len()]))
            .collect()
    }

    #[test]
    fn a_rectangle_cut_in_two_shares_the_cut_ends() {
        let outline = [[0, 0], [100, 0], [100, 40], [0, 40]];
        let mut s = CutScratch::default();
        // the line x = 30
        let pieces =
            cut_along_line(&[ring(&outline)], &edges(&outline), [1, 0], 0, 30, &mut s).unwrap();
        assert_eq!(pieces.len(), 2);
        assert_eq!(pieces[0].side, -1);
        assert_eq!(pieces[1].side, 1);
        let left = &pieces[0].rings[0];
        let right = &pieces[1].rings[0];
        assert_eq!(left.points, vec![[0, 0], [30, 0], [30, 40], [0, 40]]);
        assert_eq!(left.tags, vec![0, TAG_CUT, 2, 3]);
        // the cut ends are the same two lattice points in both pieces
        assert_eq!(right.points, vec![[30, 0], [100, 0], [100, 40], [30, 40]]);
        assert_eq!(right.tags, vec![0, 1, 2, TAG_CUT]);
        assert_eq!(pieces[0].cut_ends, vec![[30, 0], [30, 40]]);
        assert_eq!(pieces[0].first_along, 0);
    }

    #[test]
    fn a_cut_along_either_world_axis() {
        // as the block maker's hole cut calls it: with `u = (1, 0)` axis 0 is a line x = c and
        // axis 1 a line y = c; with `u = (0, 1)` axis 0 is a line y = c
        let outline = [[0, 0], [100, 0], [100, 40], [0, 40]];
        let mut s = CutScratch::default();
        let by_axis_1 =
            cut_along_line(&[ring(&outline)], &edges(&outline), [1, 0], 1, 10, &mut s).unwrap();
        let by_turned_u =
            cut_along_line(&[ring(&outline)], &edges(&outline), [0, 1], 0, 10, &mut s).unwrap();
        for pieces in [&by_axis_1, &by_turned_u] {
            assert_eq!(pieces.len(), 2);
            // the negative side, y < 10, comes first
            assert_eq!(
                pieces[0].rings[0].points,
                vec![[0, 0], [100, 0], [100, 10], [0, 10]]
            );
            assert_eq!(pieces[0].rings[0].tags, vec![0, 1, TAG_CUT, 3]);
            assert_eq!(
                pieces[1].rings[0].points,
                vec![[100, 10], [100, 40], [0, 40], [0, 10]]
            );
            assert_eq!(pieces[1].rings[0].tags, vec![1, 2, 3, TAG_CUT]);
        }
        // position along the line is `cross(u, x)`: y for a line x = c, -x for `u = (0, 1)`
        assert_eq!(by_axis_1[0].first_along, 0);
        assert_eq!(by_turned_u[0].first_along, -100);
    }

    #[test]
    fn a_line_through_a_vertex_and_a_line_that_only_touches() {
        let outline = [[0, 0], [100, 0], [100, 100], [50, 50], [0, 100]];
        let mut s = CutScratch::default();
        // x = 50 runs through the inward vertex (50, 50): a crossing once, with the bottom edge
        let pieces =
            cut_along_line(&[ring(&outline)], &edges(&outline), [1, 0], 0, 50, &mut s).unwrap();
        assert_eq!(pieces.len(), 2);
        assert_eq!(
            pieces[0].rings[0].points,
            vec![[0, 0], [50, 0], [50, 50], [0, 100]]
        );
        // y = 50 crosses both side edges and its one segment runs through the vertex (50, 50),
        // which is no crossing (both its neighbours are on the positive side): the upper loop
        // touches itself there, so the cut cannot be made
        assert!(
            cut_along_line(&[ring(&outline)], &edges(&outline), [1, 0], 1, 50, &mut s).is_none()
        );
        // a line that misses the piece, or runs along its edge, cannot be made
        assert!(
            cut_along_line(&[ring(&outline)], &edges(&outline), [1, 0], 0, 200, &mut s).is_none()
        );
        assert!(
            cut_along_line(&[ring(&outline)], &edges(&outline), [1, 0], 0, 0, &mut s).is_none()
        );
    }

    #[test]
    fn a_cut_through_a_hole_parts_it_and_an_untouched_hole_goes_to_its_piece() {
        let outline = [[0, 0], [100, 0], [100, 60], [0, 60]];
        let hole = Ring {
            points: vec![[20, 20], [20, 40], [40, 40], [40, 20]],
            tags: vec![TAG_BUILT; 4],
        };
        let rings = [ring(&outline), hole.clone()];
        let mut s = CutScratch::default();
        // x = 30 runs through the hole: two pieces without a hole
        let pieces = cut_along_line(&rings, &edges(&outline), [1, 0], 0, 30, &mut s).unwrap();
        assert_eq!(pieces.len(), 2);
        assert!(pieces.iter().all(|p| p.rings.len() == 1));
        assert_eq!(
            pieces[0].rings[0].points,
            vec![
                [0, 0],
                [30, 0],
                [30, 20],
                [20, 20],
                [20, 40],
                [30, 40],
                [30, 60],
                [0, 60]
            ]
        );
        // x = 70 misses the hole: it stays whole in the left piece
        let pieces = cut_along_line(&rings, &edges(&outline), [1, 0], 0, 70, &mut s).unwrap();
        assert_eq!(pieces.len(), 2);
        assert_eq!(pieces[0].rings.len(), 2);
        assert_eq!(pieces[0].rings[1], hole);
        assert_eq!(pieces[1].rings.len(), 1);
    }

    #[test]
    fn a_crossing_is_made_on_the_outlines_own_edge() {
        // the outline's bottom edge runs from (0, 0) to (1000, 3); the piece holds only a part
        // of it, between two points that were rounded inward, so the part's own line differs
        let outline = [[0, 0], [1000, 3], [1000, 500], [0, 500]];
        let piece = Ring {
            points: vec![[100, 1], [800, 3], [800, 500], [100, 500]],
            tags: vec![0, TAG_CUT, 2, TAG_CUT],
        };
        let mut s = CutScratch::default();
        let pieces = cut_along_line(&[piece], &edges(&outline), [1, 0], 0, 500, &mut s).unwrap();
        // the outline's edge is at y = 1.5 where x = 500: the corners on or left of it are at
        // y = 2; the part's own line would give y = 2.14, also 2 here, so pin the reference by
        // a point where they differ
        assert_eq!(pieces[0].cut_ends[0], [500, 2]);
        let piece = Ring {
            points: vec![[100, 1], [800, 4], [800, 500], [100, 500]],
            tags: vec![0, TAG_CUT, 2, TAG_CUT],
        };
        let pieces = cut_along_line(&[piece], &edges(&outline), [1, 0], 0, 750, &mut s).unwrap();
        // the outline's edge is at y = 2.25 where x = 750 (the point becomes 3, the nearest
        // corner on its left); the part's own line is at y = 3.79 there (it would give 4)
        assert_eq!(pieces[0].cut_ends[0], [750, 3]);
    }

    /// The cut in two gives `cut_along_line`'s two pieces of one ring each, ring and side to the
    /// bit, and refuses every other outcome: more pieces, a piece with a hole, no cut.
    #[test]
    fn the_cut_in_two_is_the_cut_along_a_line_of_two_pieces() {
        let notch = [[0, 0], [100, 0], [100, 100], [50, 50], [0, 100]];
        let square = [[0, 0], [100, 0], [100, 60], [0, 60]];
        let hole = Ring {
            points: vec![[20, 20], [20, 40], [40, 40], [40, 20]],
            tags: vec![TAG_BUILT; 4],
        };
        let mut halves: [CutHalf; 2] = Default::default();
        let (mut s, mut t) = (CutScratch::default(), CutScratch::default());
        let cases: [(Vec<Ring>, &[Point], usize, i128); 6] = [
            (vec![ring(&notch)], &notch, 0, 50),
            (vec![ring(&notch)], &notch, 1, 70),
            (vec![ring(&notch)], &notch, 1, 50),
            (vec![ring(&notch)], &notch, 0, 200),
            (vec![ring(&square), hole.clone()], &square, 0, 30),
            (vec![ring(&square), hole], &square, 0, 70),
        ];
        let mut two = 0;
        for (rings, outline, axis, tc) in cases {
            let e = edges(outline);
            let pieces = cut_along_line(&rings, &e, [1, 0], axis, tc, &mut s)
                .filter(|p| p.len() == 2 && p.iter().all(|c| c.rings.len() == 1));
            let got = cut_in_two(&rings, &e, [1, 0], axis, tc, &mut t, &mut halves);
            assert_eq!(got, pieces.is_some(), "axis {axis} at {tc}");
            if let Some(pieces) = pieces {
                two += 1;
                for piece in pieces {
                    let half = halves.iter().find(|h| h.side == piece.side).unwrap();
                    assert_eq!(half.ring, piece.rings[0]);
                }
            }
        }
        // the notch cut through its inward vertex and the hole cut through: two pieces; the
        // notch's line y = 70 makes three, y = 50 and x = 200 none, the untouched hole a hole
        assert_eq!(two, 2);
    }

    #[test]
    fn spikes_and_repeated_points_are_taken_out() {
        let mut r = Ring {
            points: vec![
                [0, 0],
                [10, 0],
                [20, 0],
                [10, 0],
                [10, 10],
                [10, 10],
                [0, 10],
            ],
            tags: vec![1, 2, 3, 4, 5, 6, 7],
        };
        clean_ring(&mut r);
        assert_eq!(r.points, vec![[0, 0], [10, 0], [10, 10], [0, 10]]);
        assert_eq!(r.tags, vec![1, 4, 6, 7]);
    }
}
