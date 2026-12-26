// SPDX-License-Identifier: GPL-3.0-or-later

//! The hole cut (`docs/parcels.md` section 3.6): land that goes round road land is cut along
//! straight lines through its holes until every piece is a simple polygon.
//!
//! A closed block with a road standing in it, and a part of large land that goes round road
//! land or round land out of reach, come here as an outer ring with holes. Each cut is the
//! split's own cut of a piece along a line (section 8.4), on a line of constant x or constant
//! y through the middle of one hole. A cut end on a curb is made on the curb's own edge as the
//! land was given it, however often that stretch is cut again, and both sides of a cut use the
//! same end points, so the pieces share no area. Land that holds built parcels (a root of the
//! reach rule) has its line kept off them (round F1b).
//!
//! Keys (section 3.9). A street side that a cut parts ends at the cut: that end's key is made
//! of the key of the land before the cut, the end's role and its rank along the cut. Every end
//! a cut does not touch keeps the key it had. Piece `k` of a cut has the key the split gives
//! the pieces of its own hole cuts.

use super::super::box_split::cut::{
    CutPiece, CutScratch, Ring, TAG_BLOCKED, TAG_CUT, cut_along_line,
};
use super::super::geom::{
    Place, cross, cross_properly, dot, is_simple, len2, point_in_polygon, polygons_overlap, sub,
    twice_area,
};
use super::super::types::{EdgeKind, NO_SIDE, Point, StreetSide};
use super::BlockLand;
use super::closed::Draft;
use super::keys::{Role, hole_cut_key, hole_piece_key};
use super::loops::bounds_of;
use super::reach::nearest_edge;

/// One ring of a piece of land, with the land on the left of every edge: the outer ring
/// counter-clockwise, a hole clockwise.
pub(super) struct LandRing {
    /// The vertices on the world lattice.
    pub(super) points: Vec<Point>,
    /// The kind of each edge.
    pub(super) kinds: Vec<EdgeKind>,
    /// Per edge its side in [`Land::sides`], or [`NO_SIDE`].
    pub(super) edge_side: Vec<u32>,
}

/// Land as the roads bound it, before the hole cut: one outer ring and the holes in it.
pub(super) struct Land {
    pub(super) land: BlockLand,
    /// The key the land has as one block: a closed block's key, or a part of large land's.
    pub(super) key: u64,
    /// Ring 0 is the outer ring; any others are holes.
    pub(super) rings: Vec<LandRing>,
    /// The street sides of all rings, in any order.
    pub(super) sides: Vec<StreetSide>,
    /// The outer street corners on its rings (section 3.9, round P80): each the first and the
    /// last vertex of a rounding on the world lattice, in the rings' direction (the land on
    /// the left). A piece of a cut keeps those whose two vertices it holds.
    pub(super) corners: Vec<[Point; 2]>,
}

impl Land {
    /// The draft of land without a hole: its one ring.
    pub(super) fn into_draft(mut self) -> Draft {
        let ring = self.rings.swap_remove(0);
        Draft {
            land: self.land,
            key: self.key,
            outline: ring.points,
            kinds: ring.kinds,
            edge_side: ring.edge_side,
            sides: self.sides,
            corners: self.corners,
        }
    }
}

/// What the hole cut made of a piece of land.
#[derive(Default)]
pub(super) struct HoleCut {
    /// The pieces that have a street edge, each a simple outline with its sides and its key.
    pub(super) drafts: Vec<Draft>,
    /// The smallest vertex of each piece that still has a hole and that no line could cut.
    pub(super) uncut: Vec<Point>,
}

// The edges of the land as it was given: what the tag of a piece's edge stands for. A crossing
// is made on `edges[tag]`, not on the piece's shorter part of it.
struct Given {
    edges: Vec<(Point, Point)>,
    kinds: Vec<EdgeKind>,
    // the side of a street edge, or `NO_SIDE`
    sides: Vec<u32>,
    // whether the edge is the first of its side's run (its start is the side's start), and
    // whether it is the last; a side that is a whole ring has neither
    first: Vec<bool>,
    last: Vec<bool>,
}

// A side end that a cut made: where, which role, and its key.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct CutEnd {
    at: Point,
    role: u8,
    key: u64,
}

// A piece of the land between two cuts.
struct Piece {
    key: u64,
    rings: Vec<Ring>,
    // the ends earlier cuts made, of this piece and of its siblings, sorted: a vertex has one
    // edge that leaves it and one that arrives, so a place and a role name one end
    ends: Vec<CutEnd>,
}

// A run of street edges of one side in a ring of a piece: `count` edges from edge `first`.
#[derive(Clone, Copy)]
struct Run {
    first: usize,
    count: usize,
    side: u32,
}

impl Given {
    fn of(rings: &[LandRing]) -> (Given, Vec<Ring>) {
        let total = rings.iter().map(|r| r.points.len()).sum();
        let mut given = Given {
            edges: Vec::with_capacity(total),
            kinds: Vec::with_capacity(total),
            sides: Vec::with_capacity(total),
            first: Vec::with_capacity(total),
            last: Vec::with_capacity(total),
        };
        let mut tagged = Vec::with_capacity(rings.len());
        for ring in rings {
            let n = ring.points.len();
            let base = given.edges.len() as u32;
            let side = |i: usize| {
                if ring.kinds[i] == EdgeKind::Street {
                    ring.edge_side[i]
                } else {
                    NO_SIDE
                }
            };
            for i in 0..n {
                given.edges.push((ring.points[i], ring.points[(i + 1) % n]));
                given.kinds.push(ring.kinds[i]);
                given.sides.push(side(i));
                given
                    .first
                    .push(side(i) != NO_SIDE && side((i + n - 1) % n) != side(i));
                given
                    .last
                    .push(side(i) != NO_SIDE && side((i + 1) % n) != side(i));
            }
            tagged.push(Ring {
                points: ring.points.clone(),
                tags: (base..base + n as u32).collect(),
            });
        }
        (given, tagged)
    }

    // The side of a piece's edge with tag `tag`: a cut edge has none.
    fn side(&self, tag: u32) -> u32 {
        if tag < TAG_BLOCKED {
            self.sides[tag as usize]
        } else {
            NO_SIDE
        }
    }

    fn kind(&self, tag: u32) -> EdgeKind {
        if tag < TAG_BLOCKED {
            self.kinds[tag as usize]
        } else {
            EdgeKind::Land
        }
    }

    // The runs of street edges in `ring`, in the ring's order from the first edge at which a
    // run starts. Neighbouring edges of one side are one run: nothing but a cut edge comes
    // between two stretches of one side. `O(n)`.
    fn runs(&self, ring: &Ring, out: &mut Vec<Run>) {
        out.clear();
        let n = ring.tags.len();
        let side = |i: usize| self.side(ring.tags[i % n]);
        let Some(start) = (0..n).find(|&i| side(i + n - 1) != side(i)) else {
            // one side all round: a ring no cut has touched
            if n > 0 && side(0) != NO_SIDE {
                out.push(Run {
                    first: 0,
                    count: n,
                    side: side(0),
                });
            }
            return;
        };
        let mut first = start;
        while first < start + n {
            let mut end = first + 1;
            while end < start + n && side(end) == side(first) {
                end += 1;
            }
            if side(first) != NO_SIDE {
                out.push(Run {
                    first: first % n,
                    count: end - first,
                    side: side(first),
                });
            }
            first = end;
        }
    }

    // Whether `run` of `ring` starts where its side starts (`starts`), or ends where its side
    // ends: at the end of the side as the land was given, not at a cut.
    fn at_own_end(&self, ring: &Ring, run: Run, starts: bool) -> bool {
        let n = ring.points.len();
        if run.count == n {
            // a whole ring: the side has no end
            return true;
        }
        if starts {
            let tag = ring.tags[run.first] as usize;
            self.first[tag] && ring.points[run.first] == self.edges[tag].0
        } else {
            let edge = (run.first + run.count - 1) % n;
            let tag = ring.tags[edge] as usize;
            self.last[tag] && ring.points[(edge + 1) % n] == self.edges[tag].1
        }
    }
}

// The place of an end of `run`: its first vertex when `starts`, else the vertex after its last
// edge.
fn end_point(ring: &Ring, run: Run, starts: bool) -> Point {
    let n = ring.points.len();
    if starts {
        ring.points[run.first]
    } else {
        ring.points[(run.first + run.count) % n]
    }
}

fn cut_end_key(ends: &[CutEnd], at: Point, role: Role) -> Option<u64> {
    let probe = (at, role as u8);
    let index = ends.partition_point(|e| (e.at, e.role) < probe);
    ends.get(index)
        .filter(|e| (e.at, e.role) == probe)
        .map(|e| e.key)
}

/// Cuts `land` until no piece has a hole.
///
/// While a piece has a hole, the hole with the smallest vertex is taken, and the piece is cut
/// along one straight line through the middle of that hole's bounding box (the smaller lattice
/// value when the middle falls between two): the line of constant x when the box is at least as
/// wide as it is tall, else the line of constant y. The line runs through the whole piece, so
/// the piece falls into two or more. If that cut cannot be made, the line of the other axis
/// through the middle of the box is tried; if neither can, the piece is given up
/// ([`HoleCut::uncut`]) and the other pieces stand. A piece without a street edge is not made.
///
/// Each cut that is made takes the hole it was aimed at out, or leaves it whole in a piece the
/// same line cannot cut again, so the work ends. `O(h (n log n + n^2))` at worst for `h` holes
/// and `n` vertices: the cut and the exact test of its pieces, once per hole.
pub(super) fn cut_holes(land: Land) -> HoleCut {
    cut_holes_keeping(land, &[])
}

/// [`cut_holes`] for land that holds built parcels (round F1b, `docs/parcels.md` section 3.6):
/// `built`, counter-clockwise in the land's coordinates, are never cut. On each axis
/// the line is the middle of the hole's box unless that runs through a built parcel of the
/// piece; then it is the nearest value to the middle, inside the hole's box, that runs through
/// none (`line_off_built`), the smaller on a tie. With no built parcel in the way the line
/// is today's. `O(b n)` more per cut for `b` built parcels: the exact overlap test of each with
/// the piece, and `O(b log b)` to place the line.
pub(super) fn cut_holes_keeping(land: Land, built: &[Vec<Point>]) -> HoleCut {
    let (given, rings) = Given::of(&land.rings);
    let mut out = HoleCut::default();
    let mut scratch = CutScratch::default();
    let mut runs: Vec<Run> = Vec::new();
    let mut made: Vec<(u8, i64, usize, Point)> = Vec::new();
    let mut boxes: Vec<[i64; 4]> = Vec::new();
    let mut blocked: Vec<(i64, i64)> = Vec::new();
    let mut values: Vec<i64> = Vec::new();
    let mut work = vec![Piece {
        key: land.key,
        rings,
        ends: Vec::new(),
    }];
    while let Some(piece) = work.pop() {
        if piece.rings.len() == 1 {
            match draft_of(&piece, &given, &land, &mut runs) {
                Ok(Some(draft)) => out.drafts.push(draft),
                Ok(None) => {}
                Err(at) => out.uncut.push(at),
            }
            continue;
        }
        let smallest = |ring: &Ring| ring.points.iter().copied().min();
        let at = smallest(&piece.rings[0]).unwrap_or([0, 0]);
        let Some(hole) = piece.rings[1..].iter().min_by_key(|ring| smallest(ring)) else {
            continue;
        };
        let b = bounds_of(&hole.points);
        // the boxes of the built parcels that share area with the piece: no line runs through
        // one of them
        boxes.clear();
        boxes.extend(
            (built.iter())
                .filter(|p| polygons_overlap(&piece.rings[0].points, p))
                .map(|p| bounds_of(p)),
        );
        // square to the longer side of the hole's box: across x when the box is the wider
        let across = usize::from(b[2] - b[0] < b[3] - b[1]);
        let cut = [across, 1 - across]
            .into_iter()
            .find_map(|axis| {
                let middle = line_off_built(b[axis], b[axis + 2], axis, &boxes, &mut blocked)?;
                let pieces = cut_along_line(
                    &piece.rings,
                    &given.edges,
                    [1, 0],
                    axis,
                    i128::from(middle),
                    &mut scratch,
                )?;
                Some((axis, pieces))
            })
            .or_else(|| {
                // no line clear of the built parcels on either axis (round F1c): the line nearest
                // the middle of the box at which each built parcel it divides can be joined whole
                // to one of its two pieces (`joining_values`); across first, then the other axis
                [across, 1 - across].into_iter().find_map(|axis| {
                    joining_values(b[axis], b[axis + 2], axis, &boxes, &mut values);
                    values.iter().find_map(|&value| {
                        let mut pieces = cut_along_line(
                            &piece.rings,
                            &given.edges,
                            [1, 0],
                            axis,
                            i128::from(value),
                            &mut scratch,
                        )?;
                        for q in
                            (built.iter()).filter(|q| polygons_overlap(&piece.rings[0].points, q))
                        {
                            join_built(&mut pieces, q, axis, value)?;
                        }
                        Some((axis, pieces))
                    })
                })
            });
        let Some((axis, pieces)) = cut else {
            out.uncut.push(at);
            continue;
        };
        // The side ends this cut made: every end of a run that is neither the side's own end
        // nor an end of an earlier cut. They are ranked for each role by their place along the
        // line, over all pieces of the cut.
        made.clear();
        for (k, cut_piece) in pieces.iter().enumerate() {
            for ring in &cut_piece.rings {
                given.runs(ring, &mut runs);
                for &run in &runs {
                    for (starts, role) in [(true, Role::Start), (false, Role::End)] {
                        let p = end_point(ring, run, starts);
                        if !given.at_own_end(ring, run, starts)
                            && cut_end_key(&piece.ends, p, role).is_none()
                        {
                            made.push((role as u8, p[1 - axis], k, p));
                        }
                    }
                }
            }
        }
        made.sort_unstable();
        let mut ends = piece.ends;
        let (mut rank, mut before) = (0, None);
        for &(role, _, _, p) in &made {
            rank = if before == Some(role) { rank + 1 } else { 0 };
            before = Some(role);
            let role_of = if role == Role::Start as u8 {
                Role::Start
            } else {
                Role::End
            };
            ends.push(CutEnd {
                at: p,
                role,
                key: hole_cut_key(piece.key, role_of, rank),
            });
        }
        ends.sort_unstable();
        // the pieces go on in the cut's order: the last pushed is the first taken
        for (k, cut_piece) in pieces.into_iter().enumerate().rev() {
            work.push(Piece {
                key: hole_piece_key(piece.key, k as u32),
                rings: cut_piece.rings,
                ends: ends.clone(),
            });
        }
    }
    out
}

// The value of the cut line on `axis` for a hole whose box runs from `lo` to `hi` on that axis
// (round F1b, `docs/parcels.md` section 3.6): the middle, `(lo + hi)` halved and rounded down,
// unless a built parcel's box in `boxes` blocks it; then the value nearest to the middle, strictly
// between `lo` and `hi`, that none blocks, the smaller on a tie; `None` when there is none.
//
// A box blocks every value from its least to one below its greatest on the axis (the open
// interval from one below its least to its greatest): the line `v` keeps off a parcel lying
// wholly at or past `v + 1` or at or before `v`. The
// cut's crossings are rounded inward onto the lattice, so a cut segment of the line `v` runs
// between `v` and `v + 1` (section 8.4) and so never enters such a parcel. `O(b log b)` for `b`
// boxes; `blocked` is scratch.
fn line_off_built(
    lo: i64,
    hi: i64,
    axis: usize,
    boxes: &[[i64; 4]],
    blocked: &mut Vec<(i64, i64)>,
) -> Option<i64> {
    let middle = (lo + hi).div_euclid(2);
    blocked.clear();
    blocked.extend(boxes.iter().map(|b| (b[axis] - 1, b[axis + 2])));
    if !blocked.iter().any(|&(a, z)| a < middle && middle < z) {
        return Some(middle);
    }
    blocked.sort_unstable();
    // the run of open intervals that overlap one another and hold the middle: its two ends are
    // the nearest values no interval holds
    let (mut from, mut to) = (i64::MAX, i64::MIN);
    for &(a, z) in blocked.iter() {
        if from <= to && a >= to {
            if from < middle && middle < to {
                break;
            }
            (from, to) = (a, z);
            continue;
        }
        if from > to {
            (from, to) = (a, z);
        } else {
            to = to.max(z);
        }
    }
    [from, to]
        .into_iter()
        .filter(|&v| lo < v && v < hi)
        .min_by_key(|&v| ((v - middle).abs(), v))
}

// The values of the line on `axis` tried when every value is blocked (round F1c, `docs/parcels.md`
// section 3.6), into `out`: the middle of the hole's box from `lo` to `hi` (`(lo + hi)` halved,
// rounded down), then each value just clear of one built parcel's box (one below its least, its
// greatest; see `line_off_built`) strictly inside the hole's box, nearest the middle first, the
// smaller on a tie. `O(b log b)` for `b` boxes.
fn joining_values(lo: i64, hi: i64, axis: usize, boxes: &[[i64; 4]], out: &mut Vec<i64>) {
    let middle = (lo + hi).div_euclid(2);
    out.clear();
    out.push(middle);
    out.extend(
        (boxes.iter())
            .flat_map(|b| [b[axis] - 1, b[axis + 2]])
            .filter(|&v| lo < v && v < hi && v != middle),
    );
    out[1..].sort_unstable_by_key(|&v| ((v - middle).abs(), v));
    out.dedup();
}

// The draft of a piece without a hole, or `None` when it has no street edge. An end that is
// neither its side's own nor a cut's has no key: the piece is given up, with its smallest
// vertex. `O(n + s log e)` for `n` vertices, `s` sides and `e` cut ends.
fn draft_of(
    piece: &Piece,
    given: &Given,
    land: &Land,
    runs: &mut Vec<Run>,
) -> Result<Option<Draft>, Point> {
    let ring = &piece.rings[0];
    let n = ring.points.len();
    let kinds: Vec<EdgeKind> = ring.tags.iter().map(|&tag| given.kind(tag)).collect();
    if !kinds.contains(&EdgeKind::Street) {
        return Ok(None);
    }
    given.runs(ring, runs);
    let mut edge_side = vec![NO_SIDE; n];
    let mut sides = Vec::with_capacity(runs.len());
    for &run in runs.iter() {
        let whole = land.sides[run.side as usize];
        let key = |starts: bool, role: Role, own: u64| {
            if given.at_own_end(ring, run, starts) {
                Some(own)
            } else {
                cut_end_key(&piece.ends, end_point(ring, run, starts), role)
            }
        };
        let (Some(start_key), Some(end_key)) = (
            key(true, Role::Start, whole.start_key),
            key(false, Role::End, whole.end_key),
        ) else {
            return Err(ring.points.iter().copied().min().unwrap_or([0, 0]));
        };
        for edge in run.first..run.first + run.count {
            edge_side[edge % n] = sides.len() as u32;
        }
        sides.push(StreetSide {
            start_key,
            end_key,
            dead_end: whole.dead_end,
            rim: whole.rim,
        });
    }
    Ok(Some(Draft {
        land: land.land,
        key: piece.key,
        outline: ring.points.clone(),
        kinds,
        edge_side,
        sides,
        corners: land.corners.clone(),
    }))
}

// A built parcel `q` (counter-clockwise) that the line `axis value = middle` divides, joined
// whole to one of the two pieces of the cut (round F1c, `docs/parcels.md` section 3.6), when no
// line through the hole's box runs clear of the built parcels on either axis. The piece on the
// side the parcel reaches farther past the line (by its box; the negative side on a tie) takes
// it: the cut segment through the parcel, shared by the two pieces, is replaced in both by the
// parcel's boundary on the giver's side, between the exact crossings of the segment with the
// parcel's edges, each rounded off the parcel (`round_off`), so the taker holds the parcel whole
// and the giver none of it. Where an end of the segment lies on the land's own ring within the
// parcel (the parcel stands on the curb, or on the hole's edge, where the line leaves the land:
// that end inside the parcel or within two roundings, 8 mm2, of its edge), the giver's ring
// leaves the land's ring at the parcel's corner instead, and the stretch of the land's ring
// between that corner and the segment's end, with its tags, goes to the taker. The new edges
// are cut edges. `None` when the parcel is not divided by exactly one cut segment, when both
// ends lie at the parcel, or when either ring is then not simple. `O(v + m^2)` for the parcel's
// `v` vertices and the rings' `m`: the simple-polygon test of the two rings.
fn join_built(pieces: &mut [CutPiece], q: &[Point], axis: usize, middle: i64) -> Option<()> {
    // the cut edges through the parcel's interior: (piece, edge of its outer ring)
    let through = |a: Point, b: Point| {
        point_in_polygon(q, a) == Place::Inside
            || point_in_polygon(q, b) == Place::Inside
            || (0..q.len()).any(|k| cross_properly(a, b, q[k], q[(k + 1) % q.len()]))
    };
    let mut hits: Vec<(usize, usize)> = Vec::new();
    for (k, piece) in pieces.iter().enumerate() {
        let ring = &piece.rings[0];
        let m = ring.points.len();
        for e in 0..m {
            if ring.tags[e] == TAG_CUT && through(ring.points[e], ring.points[(e + 1) % m]) {
                hits.push((k, e));
            }
        }
    }
    if hits.is_empty() {
        return Some(());
    }
    let [(k1, e1), (k2, e2)] = hits[..] else {
        return None;
    };
    if k1 == k2 {
        return None;
    }
    let lo = q.iter().map(|p| p[axis]).min()?;
    let hi = q.iter().map(|p| p[axis]).max()?;
    // the giver: the side the parcel reaches less far past the line
    let giver_side = if middle - lo < hi - middle { -1 } else { 1 };
    let ((kg, eg), (kt, et)) = if pieces[k1].side == giver_side {
        ((k1, e1), (k2, e2))
    } else {
        ((k2, e2), (k1, e1))
    };
    let g = pieces[kg].rings[0].clone();
    let t = pieces[kt].rings[0].clone();
    let (mg, mt) = (g.points.len(), t.points.len());
    let (ea, eb) = (g.points[eg], g.points[(eg + 1) % mg]);
    if t.points[et] != eb || t.points[(et + 1) % mt] != ea {
        return None;
    }
    let v = q.len();
    let at = |p: Point| {
        if point_in_polygon(q, p) != Place::Outside {
            return true;
        }
        let k = nearest_edge(q, p);
        let (a, c) = (q[k], q[(k + 1) % v]);
        let (d, w) = (sub(c, a), sub(p, a));
        let (l2, s) = (len2(d), dot(w, d));
        if s <= 0 {
            len2(w) <= 8
        } else if s >= l2 {
            len2(sub(p, c)) <= 8
        } else {
            let x = cross(d, w);
            x * x <= 8 * l2
        }
    };
    let (at_a, at_b) = (at(ea), at(eb));
    if at_a && at_b {
        return None;
    }
    // the parcel's edges where the giver's boundary meets it: the entry's and the exit's
    let (i, c_in) = if at_a {
        (nearest_edge(q, ea), None)
    } else {
        let (i, _, c) = crossing(ea, eb, q, false)?;
        (i, Some(round_off(c, q)))
    };
    let (j, c_out) = if at_b {
        (nearest_edge(q, eb), None)
    } else {
        let (j, _, c) = crossing(ea, eb, q, true)?;
        (j, Some(round_off(c, q)))
    };
    if i == j && !at_a && !at_b {
        return None;
    }
    // the chain in the giver's direction: the entry, the parcel's vertices clockwise from the
    // entry's edge to the exit's (on the giver's side of the segment), the exit
    let mut chain: Vec<Point> = c_in.into_iter().collect();
    let mut k = i;
    loop {
        chain.push(q[k]);
        if k == (j + 1) % v || chain.len() > v + 1 {
            break;
        }
        k = (k + v - 1) % v;
    }
    chain.extend(c_out);
    // the giver's vertices at the parcel before the segment's start and after its end: the land's
    // ring within the parcel's frontage, handed to the taker
    let mut before = 0;
    if at_a {
        while before + 1 < mg && at(g.points[(eg + mg - before - 1) % mg]) {
            before += 1;
        }
    }
    let mut after = 0;
    if at_b {
        while after + 1 < mg && at(g.points[(eg + 2 + after) % mg]) {
            after += 1;
        }
    }
    if before + after + 2 >= mg {
        return None;
    }
    // the giver: its ring from the segment's end (or the first vertex past the run handed over
    // there) round to the segment's start (or the last vertex before the run handed over there),
    // then the chain back to the first
    let s0 = if at_b { eg + 2 + after } else { eg + 1 };
    let s1 = if at_a { eg + mg - before - 1 } else { eg };
    let mut giver = Ring::default();
    for x in s0..=s0 + (s1 + mg - s0 % mg) % mg {
        giver.points.push(g.points[x % mg]);
        giver.tags.push(g.tags[x % mg]);
    }
    let out_of = if at_b {
        g.tags[(eg + 1 + after) % mg]
    } else {
        TAG_CUT
    };
    for (n, &p) in chain.iter().enumerate() {
        giver.points.push(p);
        giver.tags.push(if n + 1 == chain.len() {
            out_of
        } else {
            TAG_CUT
        });
    }
    // the taker: its own ring from the segment's start `ea` round to its end `eb`, the run the
    // giver handed over after `eb`, the chain reversed, the run handed over before `ea`
    let mut taker = Ring::default();
    for x in et + 1..=et + mt {
        taker.points.push(t.points[x % mt]);
        taker.tags.push(t.tags[x % mt]);
    }
    *taker.tags.last_mut()? = if at_b { g.tags[(eg + 1) % mg] } else { TAG_CUT };
    for x in eg + 2..eg + 2 + after {
        taker.points.push(g.points[x % mg]);
        taker.tags.push(g.tags[x % mg]);
    }
    let into = if at_a { g.tags[s1 % mg] } else { TAG_CUT };
    for (n, &p) in chain.iter().enumerate().rev() {
        taker.points.push(p);
        taker.tags.push(if n == 0 { into } else { TAG_CUT });
    }
    for x in eg + mg - before..eg + mg {
        taker.points.push(g.points[x % mg]);
        taker.tags.push(g.tags[x % mg]);
    }
    for ring in [&mut giver, &mut taker] {
        let mut k = 0;
        while k < ring.points.len() && ring.points.len() > 3 {
            if ring.points[k] == ring.points[(k + 1) % ring.points.len()] {
                ring.points.remove(k);
                ring.tags.remove(k);
            } else {
                k += 1;
            }
        }
        if ring.points.len() < 3 || twice_area(&ring.points) <= 0 || !is_simple(&ring.points) {
            return None;
        }
    }
    pieces[kg].rings[0] = giver;
    pieces[kt].rings[0] = taker;
    Some(())
}

// The exact crossing of the segment `p -> q` with the boundary of `b`: the one nearest `q`
// (`last`) or nearest `p`; its edge of `b`, its place along that edge as a fraction
// `(numerator, denominator)`, and the point as `(numerator, denominator)`. Edges parallel to the
// segment are passed over. `O(v)`.
#[allow(clippy::type_complexity)]
pub(super) fn crossing(
    p: Point,
    q: Point,
    b: &[Point],
    last: bool,
) -> Option<(usize, (i128, i128), ([i128; 2], i128))> {
    let d = sub(q, p);
    let v = b.len();
    let mut best: Option<(usize, (i128, i128), (i128, i128))> = None;
    for k in 0..v {
        let (c0, c1) = (b[k], b[(k + 1) % v]);
        let e = sub(c1, c0);
        let mut den = cross(d, e);
        if den == 0 {
            continue;
        }
        let r = sub(c0, p);
        let (mut t, mut s) = (cross(r, e), cross(r, d));
        if den < 0 {
            (den, t, s) = (-den, -t, -s);
        }
        if t < 0 || t > den || s < 0 || s > den {
            continue;
        }
        let better = best.is_none_or(|(_, _, (bt, bd))| {
            let order = (t * bd).cmp(&(bt * den));
            if last { order.is_gt() } else { order.is_lt() }
        });
        if better {
            best = Some((k, (s, den), (t, den)));
        }
    }
    let (k, along, (t, den)) = best?;
    let num = [
        i128::from(p[0]) * den + i128::from(d[0]) * t,
        i128::from(p[1]) * den + i128::from(d[1]) * t,
    ];
    Some((k, along, (num, den)))
}

// The rational point `num / den` (`den > 0`) rounded off the polygon `b`: of the four corners of
// its lattice cell, the nearest one not strictly inside `b`; on a tie the smaller point; the
// cell's lower left corner if all four are inside (a cell narrower than nothing the parcel
// holds: not met). `O(v)`.
pub(super) fn round_off((num, den): ([i128; 2], i128), b: &[Point]) -> Point {
    let floor = |v: i128| v.div_euclid(den) as i64;
    let (x0, y0) = (floor(num[0]), floor(num[1]));
    let mut best: Option<(i128, Point)> = None;
    for dx in 0..2 {
        for dy in 0..2 {
            let c = [x0 + dx, y0 + dy];
            if point_in_polygon(b, c) == Place::Inside {
                continue;
            }
            let ex = i128::from(c[0]) * den - num[0];
            let ey = i128::from(c[1]) * den - num[1];
            let d = ex * ex + ey * ey;
            if best.is_none_or(|(bd, bp)| d < bd || (d == bd && c < bp)) {
                best = Some((d, c));
            }
        }
    }
    best.map_or([x0, y0], |b| b.1)
}
