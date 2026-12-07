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

use super::super::box_split::cut::{CutScratch, Ring, TAG_BLOCKED, cut_along_line};
use super::super::geom::polygons_overlap;
use super::super::types::{EdgeKind, NO_SIDE, Point, StreetSide};
use super::BlockLand;
use super::closed::Draft;
use super::keys::{Role, hole_cut_key, hole_piece_key};
use super::loops::bounds_of;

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
        let cut = [across, 1 - across].into_iter().find_map(|axis| {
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
        });
    }
    Ok(Some(Draft {
        land: land.land,
        key: piece.key,
        outline: ring.points.clone(),
        kinds,
        edge_side,
        sides,
    }))
}
