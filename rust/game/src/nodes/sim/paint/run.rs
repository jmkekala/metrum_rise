// SPDX-License-Identifier: GPL-3.0-or-later

//! The drag's run (`docs/parcels.md` section 20.6, round F3): the curb a press takes, the places
//! along it, the stretch between two places and the ends a stretch snaps to.
//!
//! **The run.** A press takes the street edge nearest to it (exact squared distances) within
//! [`PICK_REACH_MM`] among the store's closed blocks whose boxes lie within that reach (the
//! first in ascending block key and outline order on a tie) and open land's curb round it
//! (`BlockStore::open_street_near`: the first by cell, stretch and edge); a tie between the two
//! goes to the closed block. In a closed block the run is that edge's street side followed on
//! both ways: through a dead end's cap (the outline goes on in a street edge of another side of
//! the same block: section 3.9 breaks a side only there between two street edges) and across a
//! cut of the land (a hole cut: the outline goes on in a land edge, and another closed block's
//! street side begins within [`JOIN_MM`] of the end, running the same way) and over the two
//! fillets of a turning circle, into its rim and out again (`ROAD-149`). It stops at any other
//! curb return and at any other land edge. On open land (`docs/parcels.md` 20.32, round U3) the run is
//! the street side of the curb itself (`BlockStore::open_side`): from node to node, across world
//! cell lines (nothing of the run ends, pauses or changes at one) and round a road end's cap to
//! the road's other side (round F6); no block of the store is read. A side that is a whole ring
//! is a run of its own.
//!
//! **Places** along the run are millimetres from its start: each side's lengths as section 7.2
//! measures them (`edge_starts`, `side_lengths`), the sides one after another. A point's place is
//! at the nearest point of the run's nearest edge (exact; the first edge in run order on a tie);
//! a place's point is the nearest lattice point to its fraction of its edge, as the book's
//! stretch line puts it (`book/lines.rs`, `side_points`).

use crate::simulation::parcels::blocks::{
    APRON_DEPTH_MM, BlockLand, BlockStore, OpenSide, RoadBlock, WorldFrame,
};
use crate::simulation::parcels::book::{BlockFill, run_fill};
use crate::simulation::parcels::frontage::{
    FrontageLines, LINE_TOLERANCE_MM, LineValue, MatchCounters, edge_starts, match_run,
    side_lengths,
};
use crate::simulation::parcels::geom::{cmp_products, cross, dot, len2, round_len, sub};
use crate::simulation::parcels::types::{Block, EdgeKind, Point};
use std::cmp::Ordering;

/// How far from a press the run is looked for, millimetres: the blocks whose boxes lie within it
/// are searched, and a street edge farther than it is not taken.
pub(crate) const PICK_REACH_MM: i64 = 50_000;
/// A side of another block continues the run when it begins within this of the run's end on each
/// axis, millimetres: the two blocks of a cut round their common vertex each on its own lattice
/// (2 mm), and since round CL2 a street corner's land across a cell line leaves a seam on the curb
/// between the corner's block and the next of at most about 7.8 mm over the sine of the angle the
/// two streets meet at (`docs/parcels.md` 3.5, step 3): 20 mm holds it down to 23 degrees.
pub(crate) const JOIN_MM: i64 = 20;
/// A parcel's vertex lies on the run when it is within this of one of the run's edges,
/// millimetres: a parcel's curb vertex is the outline's, or a split's inward rounding.
const ON_RUN_MM: i64 = 5;
// The most sides a run follows: a guard against a malformed store, never reached by a street.
const MOST_PIECES: usize = 256;

/// One side of one block in a run, or a street side of open land's curb.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RunPiece {
    /// The closed block's key in the store; `None` on open land, where the run is the curb.
    pub(crate) block: Option<u64>,
    /// The street side, in the block's normal form.
    pub(crate) side: usize,
    /// The place along the run where the side starts.
    pub(crate) from: i64,
    /// The place where it ends: the next side's start.
    pub(crate) to: i64,
}

/// One street edge of a run, in world millimetres, with its places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RunEdge {
    /// The edge's start.
    pub(crate) a: Point,
    /// The edge's end.
    pub(crate) b: Point,
    /// The place of its start along the run.
    pub(crate) from: i64,
    /// The place of its end.
    pub(crate) to: i64,
}

/// The curb a drag runs along: its sides in order and their edges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    /// The sides, in the run's order (the outline's, the land on the left).
    pub(crate) pieces: Vec<RunPiece>,
    /// The street edges, in order, places ascending.
    pub(crate) edges: Vec<RunEdge>,
    /// The run's length, millimetres.
    pub(crate) length: i64,
    /// Whether the run is a whole ring (its end is its start).
    pub(crate) ring: bool,
}

// A block of the store in its normal form, with its key and origin.
struct Held {
    key: u64,
    origin: Point,
    block: Block,
}

impl Held {
    fn world(&self, p: Point) -> Point {
        [p[0] + self.origin[0], p[1] + self.origin[1]]
    }
}

// The squared distance from `q` to the segment from `a` to `b`, as a fraction.
fn dist2(a: Point, b: Point, q: Point) -> (i128, i128) {
    let d = sub(b, a);
    let (l2, t) = (len2(d), dot(sub(q, a), d));
    if t <= 0 {
        (len2(sub(q, a)), 1)
    } else if t >= l2 {
        (len2(sub(q, b)), 1)
    } else {
        let c = cross(d, sub(q, a));
        (c * c, l2)
    }
}

// How near a point lies to a run (`Run::frontage_ends`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Nearness {
    On,
    Beside,
    Off,
}

fn less(a: (i128, i128), b: (i128, i128)) -> bool {
    cmp_products(a.0, b.1, b.0, a.1) == Ordering::Less
}

/// The keys of the store's closed blocks whose bounding boxes meet `area` (world millimetres,
/// `[least x, least z, greatest x, greatest z]`), ascending; its blocks of large land are passed
/// over (round U3: the tool reads open land's curb). `O(c log B + k v)` for the `c` world cells
/// of the area and the `k` blocks they list with `v` outline vertices.
fn closed_blocks_meeting(store: &BlockStore, world: &WorldFrame, area: [i64; 4]) -> Vec<u64> {
    let (first, last) = (
        world.cell_of([area[0], area[1]]),
        world.cell_of([area[2], area[3]]),
    );
    let mut keys = Vec::new();
    let mut out = Vec::new();
    for i in first.0..=last.0 {
        for j in first.1..=last.1 {
            store.blocks_in_chunk((i, j), &mut keys);
            out.extend(keys.iter().copied().filter(|&key| {
                store.block(key).is_some_and(|block| {
                    if block.land != BlockLand::Closed {
                        return false;
                    }
                    let b = crate::nodes::sim::render::paint_mask::rest::block_box(block);
                    b[0] <= area[2] && area[0] <= b[2] && b[1] <= area[3] && area[1] <= b[3]
                })
            }));
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

fn hold(store: &BlockStore, key: u64) -> Option<Held> {
    hold_block(store.block(key)?, key)
}

// The block `road` of key `key` held for runs: its normal form.
fn hold_block(road: &RoadBlock, key: u64) -> Option<Held> {
    Some(Held {
        key,
        origin: road.origin,
        block: Block::new(&road.input).ok()?,
    })
}

impl Run {
    /// The run a press at `press` (world millimetres) takes (module documentation); `None` when
    /// no street edge lies within [`PICK_REACH_MM`]. Under the core: `O(c log B + k n)` for the
    /// closed blocks near the press with `n` vertices and `O(c + E)` for the `E` curb edges of
    /// open land in the (at most four) world cells the reach's box touches; then for a closed
    /// run `O(s (log B + k n))` for the `s` sides followed, each end searching the blocks at
    /// that point, and for a run of open land `O(e + x s)` for its `e` curb edges and the
    /// stretches of the cells at its `x` crossings of a cell line (`BlockStore::open_side`).
    pub(crate) fn pick(store: &BlockStore, world: &WorldFrame, press: Point) -> Option<Run> {
        let r = PICK_REACH_MM;
        let area = [press[0] - r, press[1] - r, press[0] + r, press[1] + r];
        let mut best: Option<((i128, i128), u64, usize)> = None;
        let mut held = Vec::new();
        for key in closed_blocks_meeting(store, world, area) {
            let Some(h) = hold(store, key) else {
                continue;
            };
            let q = [press[0] - h.origin[0], press[1] - h.origin[1]];
            for e in 0..h.block.outline().len() {
                if h.block.edge_kinds()[e] != EdgeKind::Street {
                    continue;
                }
                let (a, b) = h.block.edge(e);
                let d = dist2(a, b, q);
                if best.is_none_or(|(b, _, _)| less(d, b)) {
                    best = Some((d, key, e));
                }
            }
            held.push(h);
        }
        let open = store.open_street_near(press, r, &mut Vec::new());
        // the nearer of the two; a tie to the closed block
        let open_first = match (&best, &open) {
            (Some((d, _, _)), Some((_, o))) => less(*o, *d),
            (None, Some(_)) => true,
            _ => false,
        };
        if open_first {
            let street = open?.0;
            let side = store.open_side(street)?;
            let k = side.streets.iter().position(|&s| s == street)?;
            return Run::of_open(&round_from(side, k));
        }
        let (d, key, edge) = best?;
        if less((i128::from(r) * i128::from(r), 1), d) {
            return None;
        }
        let start = held.into_iter().find(|h| h.key == key)?;
        let side = start.block.edge_sides()[edge] as usize;
        Some(Run::follow(store, world, start, side))
    }

    /// The run of a street side of open land (`BlockStore::open_side`): its edges in order, the
    /// places by each edge's rounded length (section 7.2's measure), one piece with no block per
    /// side between road ends (`OpenSide::breaks`). `None` for a side with no edge. `O(e)`.
    pub(crate) fn of_open(side: &OpenSide) -> Option<Run> {
        let mut edges = Vec::with_capacity(side.edges.len());
        let mut at = 0;
        for &[a, b] in &side.edges {
            let length = round_len(len2(sub(b, a)));
            edges.push(RunEdge {
                a,
                b,
                from: at,
                to: at + length,
            });
            at += length;
        }
        if edges.is_empty() {
            return None;
        }
        let pieces = (side.pieces().into_iter().enumerate())
            .map(|(k, range)| RunPiece {
                block: None,
                side: k,
                from: edges[range.start].from,
                to: edges[range.end - 1].to,
            })
            .collect();
        Some(Run {
            pieces,
            edges,
            length: at,
            ring: side.ring,
        })
    }

    /// The run's edges as world segments, in order: what open land's zoning is matched on
    /// ([`match_run`]). `O(e)`.
    fn segments(&self) -> Vec<[Point; 2]> {
        self.edges.iter().map(|e| [e.a, e.b]).collect()
    }

    /// The run of one side of one block alone: what the recolouring click puts a parcel's
    /// frontage on. `None` for a key the store does not hold or a side it does not have.
    pub(crate) fn side(road: &RoadBlock, key: u64, side: usize) -> Option<Run> {
        let held = hold_block(road, key)?;
        (side < held.block.sides().len()).then(|| Run::of(&[(&held, side)]))
    }

    // The side `side` of `start`, followed both ways (module documentation).
    fn follow(store: &BlockStore, world: &WorldFrame, start: Held, side: usize) -> Run {
        let mut held = vec![start];
        let mut order: std::collections::VecDeque<(usize, usize)> = [(0, side)].into();
        for forward in [true, false] {
            loop {
                if order.len() >= MOST_PIECES {
                    break;
                }
                let &(h, s) =
                    if forward { order.back() } else { order.front() }.expect("one piece");
                let Some((next_h, next_s)) = next_piece(store, world, &mut held, h, s, forward)
                else {
                    break;
                };
                let key = held[next_h].key;
                if order
                    .iter()
                    .any(|&(h, s)| held[h].key == key && s == next_s)
                {
                    break;
                }
                if forward {
                    order.push_back((next_h, next_s));
                } else {
                    order.push_front((next_h, next_s));
                }
            }
        }
        let pieces: Vec<(&Held, usize)> = order.iter().map(|&(h, s)| (&held[h], s)).collect();
        Run::of(&pieces)
    }

    // The run of `pieces` in order: their street edges in world millimetres and their places.
    fn of(pieces: &[(&Held, usize)]) -> Run {
        let mut edges = Vec::new();
        let mut runs = Vec::with_capacity(pieces.len());
        let mut offset = 0;
        for &(h, s) in pieces {
            let block = &h.block;
            let n = block.outline().len();
            let side = block.sides()[s];
            let starts = edge_starts(block);
            let length = side_lengths(block)[s];
            let count = side.edge_count as usize;
            for k in 0..count {
                let e = (side.first_edge as usize + k) % n;
                let end = if k + 1 < count {
                    starts[(side.first_edge as usize + k + 1) % n]
                } else {
                    length
                };
                let (a, b) = block.edge(e);
                edges.push(RunEdge {
                    a: h.world(a),
                    b: h.world(b),
                    from: offset + starts[e],
                    to: offset + end,
                });
            }
            runs.push(RunPiece {
                block: Some(h.key),
                side: s,
                from: offset,
                to: offset + length,
            });
            offset += length;
        }
        // a side that is a whole ring, alone in its run
        let ring = matches!(pieces, [(h, s)] if h.block.sides()[*s].closed);
        Run {
            pieces: runs,
            edges,
            length: offset,
            ring,
        }
    }

    /// The place of `q` (world millimetres) along the run: at the nearest point of its nearest
    /// edge (the first in run order on a tie), the edge's start place plus its share of the
    /// edge's places, rounded down. `O(e)` for the run's `e` edges.
    pub(crate) fn place_of(&self, q: Point) -> i64 {
        self.place_rounded(q, false)
    }

    // `place_of`, rounded up (`up`) or down: a recolouring's ends round into the parcel's
    // frontage, so its line never reaches past the zoned run the parcel stands on.
    fn place_rounded(&self, q: Point, up: bool) -> i64 {
        let mut best: Option<((i128, i128), usize)> = None;
        for (k, edge) in self.edges.iter().enumerate() {
            let d = dist2(edge.a, edge.b, q);
            if best.is_none_or(|(b, _)| less(d, b)) {
                best = Some((d, k));
            }
        }
        let Some((_, k)) = best else {
            return 0;
        };
        let edge = self.edges[k];
        let d = sub(edge.b, edge.a);
        let l2 = len2(d);
        let t = dot(sub(q, edge.a), d).clamp(0, l2);
        let (num, den) = (t * i128::from(edge.to - edge.from), l2.max(1));
        let share = if up { (num + den - 1) / den } else { num / den };
        edge.from + share as i64
    }

    /// The point at `place` along the run, world millimetres: an edge's end at its places, else
    /// the nearest lattice point to the place's fraction of its edge (half away from zero).
    /// `O(e)`.
    pub(crate) fn point_at(&self, place: i64) -> Point {
        let k = (self.edges.iter())
            .position(|e| place <= e.to)
            .unwrap_or(self.edges.len() - 1);
        let edge = self.edges[k];
        if place <= edge.from {
            return edge.a;
        }
        if place >= edge.to {
            return edge.b;
        }
        let (num, den) = (
            i128::from(place - edge.from),
            i128::from(edge.to - edge.from),
        );
        let step = |u: i64, v: i64| {
            let d = i128::from(v - u) * num;
            let q = (d.abs() * 2 + den) / (2 * den);
            u + (q * d.signum()) as i64
        };
        [step(edge.a[0], edge.b[0]), step(edge.a[1], edge.b[1])]
    }

    /// The points of the stretch from `lo` to `hi` along the run (`lo < hi`), world millimetres:
    /// the point at `lo`, the run's vertices strictly between, the point at `hi`; a point
    /// repeated next to itself once. Where the run goes on round a road end (an edge that does
    /// not begin within [`JOIN_MM`] of the last one's end), both ends are vertices: the line
    /// crosses the road's end from one side's curb to the other's. The line a drag writes.
    /// `O(e)`.
    pub(crate) fn stretch(&self, lo: i64, hi: i64) -> Vec<Point> {
        // a stretch whose low place is the first place of an edge that does not join the edge
        // before it (a side's first edge, across a road end) starts at that edge's start: the
        // place is also the last place of the edge before it, the other side's across the cap
        let parted = |k: usize| {
            k > 0 && {
                let (last, edge) = (self.edges[k - 1], self.edges[k]);
                (last.b[0] - edge.a[0]).abs() > JOIN_MM || (last.b[1] - edge.a[1]).abs() > JOIN_MM
            }
        };
        let first = (self.edges.iter().position(|e| e.from == lo))
            .filter(|&k| parted(k))
            .map_or_else(|| self.point_at(lo), |k| self.edges[k].a);
        let mut points = vec![first];
        for (k, edge) in self.edges.iter().enumerate() {
            if edge.from > lo && edge.from < hi {
                if let Some(last) = k.checked_sub(1).map(|j| self.edges[j])
                    && ((last.b[0] - edge.a[0]).abs() > JOIN_MM
                        || (last.b[1] - edge.a[1]).abs() > JOIN_MM)
                {
                    points.push(last.b);
                }
                points.push(edge.a);
            }
        }
        points.push(self.point_at(hi));
        points.dedup();
        points
    }

    /// The store keys of the closed blocks whose sides share a length with the stretch from `lo`
    /// to `hi` along the run, ascending, each once (a run through a cap holds one block twice);
    /// none on open land. `O(s log s)` for the run's `s` sides.
    pub(crate) fn blocks_along(&self, lo: i64, hi: i64) -> Vec<u64> {
        let mut keys: Vec<u64> = (self.pieces.iter())
            .filter(|p| p.from < hi && lo < p.to)
            .filter_map(|p| p.block)
            .collect();
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    /// The side of the run at `place` and the place along that side: the first side whose
    /// places hold it. `None` for a run of no side. `O(s)`.
    pub(crate) fn side_at(&self, place: i64) -> Option<(RunPiece, i64)> {
        (self.pieces.iter())
            .find(|p| p.from <= place && place <= p.to)
            .map(|&p| (p, place - p.from))
    }

    // How near `q` (world millimetres) lies to the run: on it (within [`ON_RUN_MM`] of one of
    // its edges), beside it (within `reach`), or neither. `O(e)`.
    fn nearness(&self, q: Point, reach: i64) -> Nearness {
        let near = |t: i64| {
            let t = i128::from(t) * i128::from(t);
            (self.edges.iter()).any(|e| {
                let (num, den) = dist2(e.a, e.b, q);
                num <= t * den
            })
        };
        if near(ON_RUN_MM) {
            Nearness::On
        } else if near(reach) {
            Nearness::Beside
        } else {
            Nearness::Off
        }
    }

    /// Whether `q` (world millimetres) lies on the run: within [`ON_RUN_MM`] of one of its
    /// edges. `O(e)`.
    pub(crate) fn holds_point(&self, q: Point) -> bool {
        matches!(self.nearness(q, ON_RUN_MM), Nearness::On)
    }

    /// The places along the run where a stretch's end may snap beside the parcels of `polygons`
    /// (world millimetres), ascending, each once: each vertex on the run (within [`ON_RUN_MM`])
    /// whose one polygon edge runs along the run (both its ends on it) and whose other does not,
    /// a parcel's frontage end; and since round CL2 (`PARCEL-38`) the foot on the run of each
    /// vertex that stands within `reach` of it without being on it, a parcel's corner beside the
    /// curb (its rear's or side's continuation). `O(V e)` for the `V` vertices of the polygons
    /// that lie in the run's box grown by `reach`.
    pub(crate) fn frontage_ends(&self, polygons: &[Vec<Point>], reach: i64) -> Vec<i64> {
        let Some(area) = self.area(reach.max(ON_RUN_MM)) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut near = Vec::new();
        for polygon in polygons {
            near.clear();
            near.extend(polygon.iter().map(|&p| {
                if p[0] >= area[0] && p[0] <= area[2] && p[1] >= area[1] && p[1] <= area[3] {
                    self.nearness(p, reach)
                } else {
                    Nearness::Off
                }
            }));
            let v = polygon.len();
            for i in 0..v {
                let on = |k: usize| near[k] == Nearness::On;
                match near[i] {
                    Nearness::On if on((i + v - 1) % v) != on((i + 1) % v) => {
                        out.push(self.place_of(polygon[i]))
                    }
                    Nearness::Beside => out.push(self.place_of(polygon[i])),
                    _ => {}
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// A mark across the curb at `place` (world millimetres): from the place's point `length`
    /// millimetres into the land, square to the edge it lies on (the land on the left of the
    /// run's edges). The snap's mark (round F4). `O(e)`.
    pub(crate) fn tick(&self, place: i64, length: i64) -> Vec<Point> {
        let p = self.point_at(place);
        let Some(edge) = (self.edges.iter())
            .find(|e| place <= e.to)
            .or(self.edges.last())
        else {
            return Vec::new();
        };
        let d = sub(edge.b, edge.a);
        let l = ((d[0] as f64).hypot(d[1] as f64)).max(1.0);
        let k = length as f64 / l;
        let n = [(-(d[1] as f64) * k).round() as i64, ((d[0] as f64) * k).round() as i64];
        vec![p, [p[0] + n[0], p[1] + n[1]]]
    }

    /// Whether `q` (world millimetres) lies within [`ON_RUN_MM`] of one of the segments of the
    /// line `line`: a parcel's vertex on a stretch. `O(points)`.
    pub(crate) fn on_line(line: &[Point], q: Point) -> bool {
        let t = i128::from(ON_RUN_MM) * i128::from(ON_RUN_MM);
        line.windows(2).any(|w| {
            let (num, den) = dist2(w[0], w[1], q);
            num <= t * den
        })
    }

    /// The box of the run's edges grown by `grow` millimetres on every side, `None` for a run of
    /// no edge. `O(e)`.
    pub(crate) fn area(&self, grow: i64) -> Option<[i64; 4]> {
        let first = self.edges.first()?.a;
        let b = (self.edges.iter()).fold([first[0], first[1], first[0], first[1]], |b, e| {
            [
                b[0].min(e.a[0]).min(e.b[0]),
                b[1].min(e.a[1]).min(e.b[1]),
                b[2].max(e.a[0]).max(e.b[0]),
                b[3].max(e.a[1]).max(e.b[1]),
            ]
        });
        Some([b[0] - grow, b[1] - grow, b[2] + grow, b[3] + grow])
    }
}

/// The lines of the recolouring click (`docs/parcels.md` section 20.6): one per part of the
/// frontage of the parcel `polygon` (world millimetres, counter-clockwise) on the street sides of
/// the block `road` of key `key` (the book's, closed or zoned open land: a zoned block's street
/// edges are the curb), each from the place of its first curb vertex to its last along the
/// side (each rounded into the frontage), as a drag along that part writes it. A parcel edge is frontage when both its ends lie
/// within [`ON_RUN_MM`] of one street edge and it runs that edge's way, and, when `own` is given
/// (a free parcel's `FrontageCut::own_frontage`), the edge fronts curb its own cut zones (round
/// U5). Empty for a parcel with
/// no frontage or a block with no normal form. `O(v n)` for the parcel's `v` vertices.
pub(crate) fn frontage_parts(
    road: &RoadBlock,
    key: u64,
    polygon: &[Point],
    own: Option<&[bool]>,
) -> Vec<Vec<Point>> {
    let Some(held) = hold_block(road, key) else {
        return Vec::new();
    };
    let block = &held.block;
    let t = i128::from(ON_RUN_MM) * i128::from(ON_RUN_MM);
    let near = |a: Point, b: Point, q: Point| {
        let (num, den) = dist2(a, b, q);
        num <= t * den
    };
    let local = |p: Point| [p[0] - held.origin[0], p[1] - held.origin[1]];
    // each parcel edge's street side, or `None`
    let v = polygon.len();
    let sides: Vec<Option<usize>> = (0..v)
        .map(|i| {
            let (p, q) = (local(polygon[i]), local(polygon[(i + 1) % v]));
            if own.is_some_and(|own| !own.get(i).copied().unwrap_or(false)) {
                return None;
            }
            (0..block.outline().len()).find_map(|e| {
                let (a, b) = block.edge(e);
                (block.edge_kinds()[e] == EdgeKind::Street
                    && near(a, b, p)
                    && near(a, b, q)
                    && dot(sub(q, p), sub(b, a)) > 0)
                    .then(|| block.edge_sides()[e] as usize)
            })
        })
        .collect();
    // start at an edge that begins a part, so no part is cut by the polygon's first vertex
    let Some(start) = (0..v).find(|&i| sides[i].is_some() && sides[(i + v - 1) % v] != sides[i])
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut k = 0;
    while k < v {
        let i = (start + k) % v;
        let Some(side) = sides[i] else {
            k += 1;
            continue;
        };
        let mut j = k;
        while j + 1 < v && sides[(start + j + 1) % v] == Some(side) {
            j += 1;
        }
        let (p, q) = (polygon[i], polygon[(start + j + 1) % v]);
        if let Some(run) = Run::side(road, key, side) {
            let (lo, hi) = (run.place_rounded(p, true), run.place_rounded(q, false));
            if lo < hi {
                out.push(run.stretch(lo, hi));
            }
        }
        k = j + 1;
    }
    out
}

/// The closed block of the store that holds `at` (world millimetres): the first by ascending key
/// among the closed blocks of `at`'s world cell whose outline holds it, with its key. `O(k (log B
/// + n))` for the `k` blocks of the cell with `n` outline vertices.
pub(crate) fn closed_block_at<'a>(
    store: &'a BlockStore,
    world: &WorldFrame,
    at: Point,
) -> Option<(u64, &'a RoadBlock)> {
    let mut keys = Vec::new();
    store.blocks_in_chunk(world.cell_of(at), &mut keys);
    keys.into_iter().find_map(|key| {
        let block = store.block(key).filter(|b| b.land == BlockLand::Closed)?;
        let local = [at[0] - block.origin[0], at[1] - block.origin[1]];
        crate::simulation::parcels::paint::holds(&block.input.outline, local)
            .then_some((key, block))
    })
}

/// What the Block control takes at a point (`docs/parcels.md` 20.6 and 20.32, decision 6).
pub(crate) enum BlockPick<'a> {
    /// A closed block holding the point: the click zones its sides (round F7).
    Closed(&'a RoadBlock),
    /// On open land, the street side of the curb nearest the point within [`APRON_DEPTH_MM`]
    /// (the reach of zoned land): the click zones that side from node to node.
    Open(Run),
}

impl BlockPick<'_> {
    /// The Block control's pick at `at` (world millimetres): the closed block holding it
    /// ([`closed_block_at`]), else the run of open land's street edge nearest it within
    /// [`APRON_DEPTH_MM`] (`BlockStore::open_street_near`, `open_side`). The press, its hover,
    /// the agent tools' block gesture and `zone_block_at` all take it here. `O(k (log B + n))`
    /// for the closed blocks of the cell, else `O(c + E)` for the curb of the (at most four)
    /// cells round the point and `O(e + x s)` for the side.
    pub(crate) fn at<'a>(store: &'a BlockStore, world: &WorldFrame, at: Point) -> Option<BlockPick<'a>> {
        if let Some((_, block)) = closed_block_at(store, world, at) {
            return Some(BlockPick::Closed(block));
        }
        let (street, _) = store.open_street_near(at, APRON_DEPTH_MM, &mut Vec::new())?;
        let side = store.open_side(street)?;
        let k = side.streets.iter().position(|&s| s == street)?;
        // the street side between its junctions or road ends (20.32, decision 6)
        let piece = side.piece_of(k);
        let k = piece.streets.iter().position(|&s| s == street)?;
        Run::of_open(&round_from(piece, k)).map(BlockPick::Open)
    }

    /// The lines a Block click with `value` at `at` writes here: in a closed block its
    /// [`block_fill`](crate::simulation::parcels::book::block_fill); on open land the side's
    /// [`run_fill`] at the place of `at` along the run (its zoning matched on the run,
    /// [`match_run`]), each piece the run's stretch. `O(n + k + s log s)` and one match.
    pub(crate) fn fill(&self, lines: &FrontageLines, value: LineValue, at: Point) -> BlockFill {
        match self {
            BlockPick::Closed(block) => crate::simulation::parcels::book::block_fill(
                block,
                lines,
                value,
                at,
                &mut MatchCounters::default(),
            ),
            BlockPick::Open(run) => {
                let zoning = match_run(&run.segments(), lines, &mut MatchCounters::default());
                let fill = run_fill(&zoning, run.length, run.ring, value, run.place_of(at));
                BlockFill {
                    lines: (fill.pieces.iter())
                        .map(|&(lo, hi)| run.stretch(lo, hi))
                        .collect(),
                    length: fill.length,
                    whole: fill.whole,
                    zoned: fill.zoned,
                }
            }
        }
    }

    /// The box a refused click copies (nothing is cut; the release checks it): the closed
    /// block's, or the run's grown by `T`. `O(n)`.
    pub(crate) fn area(&self) -> Option<[i64; 4]> {
        match self {
            BlockPick::Closed(block) => {
                Some(crate::nodes::sim::render::paint_mask::rest::block_box(block))
            }
            BlockPick::Open(run) => run.area(LINE_TOLERANCE_MM),
        }
    }
}

// A ring of open land's curb (`OpenSide::ring`) begins half its length past its edge `k`, the
// edge a press or pointer took: a drag from the press runs up to half the ring either way, so no
// place of the ring (a cell line, the curb's own first edge) stops it. On a ring with road ends
// (a street standing alone) the half ring is measured from the middle of the pressed street
// side, so the run never starts inside it. Any other side as it is. `O(e)`.
fn round_from(side: OpenSide, k: usize) -> OpenSide {
    if !side.ring || side.edges.len() < 2 {
        return side;
    }
    let n = side.edges.len();
    let length = |e: &[Point; 2]| round_len(len2(sub(e[1], e[0])));
    let half = side.edges.iter().map(length).sum::<i64>() / 2;
    // On a ring with road ends the run begins half the ring past the middle of the pressed
    // street side (the piece between road ends holding edge `k`, read round the ring's start):
    // that is `p / 2 + half >= p` past the side's start for a side of length `p <= 2 half`, so
    // the side is never parted at the run's start. A ring with none keeps the half ring from `k`.
    let (from, reach) = if side.breaks.is_empty() {
        (k, half)
    } else {
        let (first, next) = side.piece_round(k);
        let (mut piece, mut j) = (0, first);
        loop {
            piece += length(&side.edges[j]);
            j = (j + 1) % n;
            if j == next {
                break;
            }
        }
        (first, half + piece / 2)
    };
    let (mut start, mut along) = ((from + 1) % n, length(&side.edges[from]));
    while along < reach && start != from {
        along += length(&side.edges[start]);
        start = (start + 1) % n;
    }
    let mut edges = side.edges.clone();
    let mut streets = side.streets.clone();
    edges.rotate_left(start);
    streets.rotate_left(start);
    let mut breaks: Vec<usize> = (side.breaks.iter())
        .map(|&b| (b + n - start) % n)
        .filter(|&b| b != 0)
        .collect();
    breaks.sort_unstable();
    OpenSide {
        edges,
        streets,
        breaks,
        ..side
    }
}

/// The line of a stretch on open land from `from` to `to` (world millimetres), as the agent
/// tools' `zone_stretch` writes it there (round U3): the run of open land's street edge nearest
/// `from` within [`APRON_DEPTH_MM`] (`BlockPick::at`'s reach), between the places of the two
/// points along it, whichever way, across cell lines. `None` when no street edge of open land
/// lies that near or the stretch has no length. `O(c + E)` and `O(e + x s)` as `BlockPick::at`.
pub(crate) fn open_stretch_line(store: &BlockStore, from: Point, to: Point) -> Option<Vec<Point>> {
    let (street, _) = store.open_street_near(from, APRON_DEPTH_MM, &mut Vec::new())?;
    let side = store.open_side(street)?;
    let k = side.streets.iter().position(|&s| s == street)?;
    let run = Run::of_open(&round_from(side, k))?;
    let (a, b) = (run.place_of(from), run.place_of(to));
    let (lo, hi) = (a.min(b), a.max(b));
    (lo < hi).then(|| run.stretch(lo, hi))
}

/// The zoned frontage of `road` (store key `key`) as curb lines in world millimetres: one line
/// per zoned piece of `zoning` (a value and its points), in side order then along each side, the
/// points as the drag's stretch over the same places puts them ([`Run::stretch`] on the side's
/// own run). What the outlines draw along the curb (`docs/parcels.md` 20.8: zoned frontage, keep
/// empty included; erase and unzoned frontage give no piece). Empty for a block whose outline has
/// no normal form. `O(n + q e)` for the block's `n` vertices and `q` pieces over sides of `e`
/// edges.
pub(crate) fn zoned_curbs(
    road: &RoadBlock,
    key: u64,
    zoning: &crate::simulation::parcels::frontage::BlockZoning,
    out: &mut Vec<(crate::simulation::parcels::frontage::LineValue, Vec<Point>)>,
) {
    if zoning.sides.iter().all(Vec::is_empty) {
        return;
    }
    let Ok(block) = Block::new(&road.input) else {
        return;
    };
    let held = Held {
        key,
        origin: road.origin,
        block,
    };
    for (side, pieces) in zoning.sides.iter().enumerate() {
        if pieces.is_empty() || side >= held.block.sides().len() {
            continue;
        }
        let run = Run::of(&[(&held, side)]);
        for piece in pieces {
            out.push((piece.value, run.stretch(piece.start, piece.end)));
        }
    }
}

/// The pieces of `zoning` (a street side of open land's zoning, [`match_run`] on `edges`, the
/// side's edges in the run's order) whose value `keep` takes, as curb lines in world
/// millimetres: each a value and the points the drag's stretch over the same places puts
/// ([`Run::stretch`] on the side's own run), in order along the side. What the outlines draw of
/// open land's keep-empty frontage (`docs/parcels.md` 20.32, round U4). `O(e + q e)` for the
/// side's `e` edges and the `q` pieces taken.
pub(crate) fn open_curbs(
    edges: &[[Point; 2]],
    zoning: &[crate::simulation::parcels::frontage::Zoned],
    keep: impl Fn(LineValue) -> bool,
    out: &mut Vec<(LineValue, Vec<Point>)>,
) {
    if !zoning.iter().any(|z| keep(z.value)) {
        return;
    }
    let side = OpenSide {
        edges: edges.to_vec(),
        streets: Vec::new(),
        ring: false,
        breaks: Vec::new(),
        cells_read: 0,
    };
    let Some(run) = Run::of_open(&side) else {
        return;
    };
    for piece in zoning.iter().filter(|z| keep(z.value)) {
        out.push((piece.value, run.stretch(piece.start, piece.end)));
    }
}

/// `place` put on the nearest of `ends` (ascending) within `reach` millimetres of it, the smaller
/// place on a tie; `place` itself when none is that near. `O(log m)` for the `m` ends.
pub(crate) fn snap(place: i64, ends: &[i64], reach: i64) -> i64 {
    let at = ends.partition_point(|&e| e < place);
    let below = at.checked_sub(1).map(|i| ends[i]);
    let above = ends.get(at).copied();
    let near = |e: i64| (e - place).abs() <= reach;
    match (below.filter(|&e| near(e)), above.filter(|&e| near(e))) {
        (Some(b), Some(a)) => {
            if place - b <= a - place {
                b
            } else {
                a
            }
        }
        (Some(e), None) | (None, Some(e)) => e,
        (None, None) => place,
    }
}

// The piece after (`forward`) or before side `s` of held block `h` in a run, by index into
// `held` (a block taken from the store is held once), or `None` where the run stops.
fn next_piece(
    store: &BlockStore,
    world: &WorldFrame,
    held: &mut Vec<Held>,
    h: usize,
    s: usize,
    forward: bool,
) -> Option<(usize, usize)> {
    let block = &held[h].block;
    let n = block.outline().len();
    let side = block.sides()[s];
    if side.closed {
        return None;
    }
    let first = side.first_edge as usize;
    let last = (first + side.edge_count as usize - 1) % n;
    let beyond = if forward {
        (last + 1) % n
    } else {
        (first + n - 1) % n
    };
    match block.edge_kinds()[beyond] {
        // a cap's start or end: the next side of the same block
        EdgeKind::Street => Some((h, block.edge_sides()[beyond] as usize)),
        // a turning circle's fillet (`ROAD-149`): on from the road's side into the rim and from
        // the rim into the road's other side, as round a cap; at any other return the run stops
        EdgeKind::CurbReturn => {
            let step = if forward { 1 } else { n - 1 };
            let e = (0..n)
                .map(|k| (beyond + k * step) % n)
                .find(|&e| block.edge_kinds()[e] != EdgeKind::CurbReturn)?;
            let next = block.edge_sides()[e] as usize;
            let round = side.rim.is_some() || block.on_rim(e);
            (block.edge_kinds()[e] == EdgeKind::Street && round).then_some((h, next))
        }
        EdgeKind::Land => {
            // the run's end at the cut, and the direction of its edge there
            let (end, dir) = if forward {
                let (a, b) = block.edge(last);
                (held[h].world(b), sub(b, a))
            } else {
                let (a, b) = block.edge(first);
                (held[h].world(a), sub(b, a))
            };
            let j = JOIN_MM;
            let area = [end[0] - j, end[1] - j, end[0] + j, end[1] + j];
            let this = held[h].key;
            for key in closed_blocks_meeting(store, world, area) {
                if key == this {
                    continue;
                }
                let at = match held.iter().position(|x| x.key == key) {
                    Some(at) => at,
                    None => {
                        let Some(x) = hold(store, key) else {
                            continue;
                        };
                        held.push(x);
                        held.len() - 1
                    }
                };
                if let Some(t) = continuing(&held[at], end, dir, forward) {
                    return Some((at, t));
                }
            }
            None
        }
    }
}

// The side of `other` that continues a run across a cut at `end` (world millimetres) whose edge
// there runs along `dir`: forwards, a side that begins within `JOIN_MM` of `end` after a land
// edge, its first edge running the same way (`dot > 0`); backwards, one that ends there before a
// land edge. The first such side.
fn continuing(other: &Held, end: Point, dir: Point, forward: bool) -> Option<usize> {
    let block = &other.block;
    let n = block.outline().len();
    let kinds = block.edge_kinds();
    (0..block.sides().len()).find(|&t| {
        let side = block.sides()[t];
        if side.closed {
            return false;
        }
        let first = side.first_edge as usize;
        let last = (first + side.edge_count as usize - 1) % n;
        let (edge, vertex, beyond) = if forward {
            (first, block.edge(first).0, (first + n - 1) % n)
        } else {
            (last, block.edge(last).1, (last + 1) % n)
        };
        let v = other.world(vertex);
        let (a, b) = block.edge(edge);
        kinds[beyond] == EdgeKind::Land
            && (v[0] - end[0]).abs() <= JOIN_MM
            && (v[1] - end[1]).abs() <= JOIN_MM
            && dot(sub(b, a), dir) > 0
    })
}
