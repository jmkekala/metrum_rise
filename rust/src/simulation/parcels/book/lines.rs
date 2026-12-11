// SPDX-License-Identifier: GPL-3.0-or-later

//! The book's frontage lines (`docs/parcels.md` section 20.2, round F2): the step that writes a
//! gesture's lines, its undo record, and the lines of the two gestures the agent tools and the
//! tests make (a stretch of one street side, every side of a block) and the lines of a Block
//! click (`lines/fill.rs`, round F7: the unzoned run of curb at the pointer).
//!
//! **The step.** Each new line takes the next id. Of the older lines that the new ones cover in
//! part, every one that then zones nothing anywhere is dropped; a new erase line that hides
//! nothing is not kept. "Zones" is "wins somewhere": a line wins a place of a street side when
//! it is the line of the greatest id that zones it (20.2, rule 4), which is when giving it
//! another value changes the zoning of one of its blocks. An older line counts as covered by
//! the step when it won somewhere before the step and wins nowhere after it, so a line under a
//! removed road (it wins nowhere before or after) is kept, as 20.2 says. The undo record holds
//! the new lines kept and the lines dropped; undo takes the new ones out and puts the dropped
//! ones back under their ids, redo the reverse; the counter never goes back.
//!
//! **Where a line can zone** (round U3, `docs/parcels.md` 20.32): the store's closed blocks of
//! the world cells its box touches whose own boxes meet it, and on open land the street sides
//! of the store's curb (node to node, across cell lines: `BlockStore::open_side`) with an edge
//! in its box. The store's blocks of large land are not read: a line on open land wins where it
//! changes the zoning of a street side, whatever world cells the side runs through.
//!
//! **Cost.** A step reads the older lines whose boxes meet a new line's box (the lines' cell
//! index) and, for each of them and each new line, the closed blocks and open sides near it
//! (above), matched twice. No other block, side or line is read.

use super::super::blocks::{BlockLand, BlockStore, OpenStreet, RoadBlock};
use super::super::frontage::{
    BlockZoning, FrontageLine, FrontageLines, LINE_TOLERANCE_MM, LineError, LineValue,
    MatchCounters, Zoned, blocks_of_line, edge_starts, match_block, match_run, side_lengths,
};
use std::collections::BTreeSet;
use super::super::geom::{cmp_products, cross, dot, len2, sub};
use super::super::paint::holds;
use super::super::types::{Block, EdgeKind, Point};
use std::cmp::Ordering;

mod fill;

pub use fill::{BlockFill, RunFill, block_fill, run_fill};

/// One line step as the undo history keeps it (`docs/parcels.md` section 20.2): the lines it
/// drew and kept, and the older lines it dropped, each with its id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineStep {
    /// The new lines kept, by ascending id.
    pub added: Vec<FrontageLine>,
    /// The older lines that won somewhere before the step and nowhere after it, by ascending id.
    pub dropped: Vec<FrontageLine>,
}

impl LineStep {
    /// Whether the step changed no line: nothing to undo.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.dropped.is_empty()
    }
}

// The zoning of the store's block `key` by `lines`; `None` for a key the store does not offer
// or a block the split's normal form refuses. `O(n)` for the normal form and `match_block`'s.
pub(super) fn zoning_of(
    store: &BlockStore,
    lines: &FrontageLines,
    key: u64,
    counters: &mut MatchCounters,
) -> Option<BlockZoning> {
    let block = store.block(key)?;
    let normal = Block::new(&block.input).ok()?;
    Some(match_block(block, &normal, lines, counters))
}

// The closed blocks a line can zone: those of the cells its grown box touches
// (`blocks_of_line`) whose bounding boxes meet that box, as `match_block` reads a line only for
// such a block. Exact: no other closed block's zoning depends on the line. `O(c log B + k (log B
// + n))` for the `c` cells, the `k` blocks they hold and each one's `n` outline vertices.
fn blocks_near(
    lines: &FrontageLines,
    line: &FrontageLine,
    store: &BlockStore,
    out: &mut Vec<u64>,
    counters: &mut MatchCounters,
) {
    blocks_of_line(lines, line, store, out, counters);
    let b = grown_box(&line.points);
    out.retain(|&key| {
        store.block(key).is_some_and(|block| {
            if block.land != BlockLand::Closed {
                return false;
            }
            let mut c = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
            for p in &block.input.outline {
                let p = [p[0] + block.origin[0], p[1] + block.origin[1]];
                c = [c[0].min(p[0]), c[1].min(p[1]), c[2].max(p[0]), c[3].max(p[1])];
            }
            boxes_meet(b, c)
        })
    });
}

// The street sides of open land a line can zone: every side of the store's curb with a street
// edge whose box meets the line's grown box (`match_run` reads a line only for a run whose box
// meets it), each once, by the order of its first edge found, split at road ends; each side's
// edges in the run's order. Exact: no other side's zoning depends on the line. `O(c + E)` for the cells and curb
// edges of the line's box, then `O(e + x s)` a side (`BlockStore::open_side`).
fn sides_near(line: &FrontageLine, store: &BlockStore) -> Vec<Vec<[Point; 2]>> {
    let mut found = Vec::new();
    store.open_streets_in(grown_box(&line.points), &mut found);
    let mut seen: BTreeSet<OpenStreet> = BTreeSet::new();
    let mut out = Vec::new();
    for (street, _) in found {
        if seen.contains(&street) {
            continue;
        }
        if let Some(side) = store.open_side(street) {
            seen.extend(side.streets.iter().copied());
            // each street side between road ends on its own, as its zoned land is
            out.extend(side.pieces().into_iter().map(|r| side.edges[r].to_vec()));
        }
    }
    out
}

// What a line can zone (module documentation): the closed blocks' keys and the open sides.
struct Near {
    closed: Vec<u64>,
    open: Vec<Vec<[Point; 2]>>,
}

impl Near {
    fn of(
        lines: &FrontageLines,
        line: &FrontageLine,
        store: &BlockStore,
        counters: &mut MatchCounters,
    ) -> Near {
        let mut closed = Vec::new();
        blocks_near(lines, line, store, &mut closed, counters);
        Near {
            closed,
            open: sides_near(line, store),
        }
    }

    // The zonings of the closed blocks and of the open sides, in order.
    fn zonings(
        &self,
        store: &BlockStore,
        lines: &FrontageLines,
        counters: &mut MatchCounters,
    ) -> (Vec<Option<BlockZoning>>, Vec<Vec<Zoned>>) {
        (
            (self.closed.iter())
                .map(|&key| zoning_of(store, lines, key, counters))
                .collect(),
            (self.open.iter())
                .map(|edges| match_run(edges, lines, counters))
                .collect(),
        )
    }
}

// Whether line `id` of `lines` wins somewhere: the zoning of one of its closed blocks or open
// sides changes when it is given another value (erase for a land use or keep empty, keep empty
// for erase). The line is taken out and put back under its id, so the set ends as it began.
// `O(k)` matches for the `k` blocks and sides near it.
fn wins(
    lines: &mut FrontageLines,
    store: &BlockStore,
    id: u64,
    counters: &mut MatchCounters,
) -> bool {
    let Some(line) = lines.get(id).cloned() else {
        return false;
    };
    let near = Near::of(lines, &line, store, counters);
    let before = near.zonings(store, lines, counters);
    let other = match line.value {
        LineValue::Erase => LineValue::KeepEmpty,
        _ => LineValue::Erase,
    };
    swap(lines, &line, other);
    let after = near.zonings(store, lines, counters);
    swap(lines, &line, line.value);
    before != after
}

// Whether taking line `id` out of `lines` changes the zoning of one of its blocks or sides: what an
// erase line that "hides nothing" does not do. The set ends as it began.
fn hides(
    lines: &mut FrontageLines,
    store: &BlockStore,
    id: u64,
    counters: &mut MatchCounters,
) -> bool {
    let Some(line) = lines.get(id).cloned() else {
        return false;
    };
    let near = Near::of(lines, &line, store, counters);
    let before = near.zonings(store, lines, counters);
    lines.remove(id);
    let after = near.zonings(store, lines, counters);
    restore(lines, line);
    before != after
}

// Puts `line` back under its id with the value `value`.
fn swap(lines: &mut FrontageLines, line: &FrontageLine, value: LineValue) {
    lines.remove(line.id);
    restore(
        lines,
        FrontageLine {
            value,
            ..line.clone()
        },
    );
}

// Puts back a line the set held a moment ago: its id is below the counter and free, its
// points were checked when it was drawn.
fn restore(lines: &mut FrontageLines, line: FrontageLine) {
    let restored = lines.restore(line);
    debug_assert!(restored.is_ok(), "a line the set held puts back");
}

// The box of `points` grown by the tolerance `T` on every side, world millimetres: the box the
// line set indexes a line by.
fn grown_box(points: &[Point]) -> [i64; 4] {
    let mut b = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    for p in points {
        b = [
            b[0].min(p[0]),
            b[1].min(p[1]),
            b[2].max(p[0]),
            b[3].max(p[1]),
        ];
    }
    let t = LINE_TOLERANCE_MM;
    [b[0] - t, b[1] - t, b[2] + t, b[3] + t]
}

fn boxes_meet(a: [i64; 4], b: [i64; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

/// Writes the gesture's lines `new` (each a value and its points, world millimetres) into
/// `lines` as one step (module documentation) and returns its undo record; `touched` (cleared
/// first) gets the keys of the closed blocks whose zoning the step may have changed, ascending. A line
/// the set refuses (fewer than two points, a segment of no length, a point off the world)
/// refuses the whole step: nothing is written and the counter does not move.
///
/// `O(c + n)` matches of blocks for the `c` older lines whose boxes meet a new line's and the `n`
/// new lines, each over the blocks of its cells (four matches each at most), and the index
/// lookups of their boxes.
pub(super) fn write(
    lines: &mut FrontageLines,
    store: &BlockStore,
    new: Vec<(LineValue, Vec<Point>)>,
    touched: &mut Vec<u64>,
    counters: &mut MatchCounters,
) -> Result<LineStep, LineError> {
    touched.clear();
    // every line checked before one is drawn
    let mut probe = FrontageLines::new(*lines.world());
    for (value, points) in &new {
        probe.draw(*value, points.clone(), None)?;
    }
    // the older lines the new ones may cover, and whether each wins somewhere now
    let mut found = Vec::new();
    let mut candidates: Vec<u64> = Vec::new();
    for (_, points) in &new {
        let b = grown_box(points);
        lines.in_box(b, &mut found);
        candidates.extend((found.iter().copied()).filter(|&id| {
            lines
                .get(id)
                .is_some_and(|l| boxes_meet(grown_box(&l.points), b))
        }));
    }
    candidates.sort_unstable();
    candidates.dedup();
    let won: Vec<u64> = (candidates.iter().copied())
        .filter(|&id| wins(lines, store, id, counters))
        .collect();
    // the new lines, then an erase that hides nothing taken out again
    let mut added = Vec::with_capacity(new.len());
    for (value, points) in new {
        let id = lines.draw(value, points, None)?;
        added.push(id);
    }
    added.retain(|&id| {
        let erase = lines.get(id).is_some_and(|l| l.value == LineValue::Erase);
        if erase && !hides(lines, store, id, counters) {
            lines.remove(id);
            return false;
        }
        true
    });
    let mut step = LineStep::default();
    for id in won {
        if !wins(lines, store, id, counters)
            && let Some(line) = lines.remove(id)
        {
            step.dropped.push(line);
        }
    }
    step.added = (added.iter())
        .filter_map(|&id| lines.get(id).cloned())
        .collect();
    touched_by(lines, store, &step, touched, counters);
    Ok(step)
}

/// Applies `step` forwards (redo: the dropped lines out, the added ones back under their ids)
/// or backwards (undo: the reverse); `touched` (cleared first) gets the closed blocks near them.
/// The set must hold the step's other side, which the undo history's order guarantees.
/// `O(l (log L + c))` for the step's `l` lines and the `c` cells of each.
pub(super) fn apply(
    lines: &mut FrontageLines,
    store: &BlockStore,
    step: &LineStep,
    forward: bool,
    touched: &mut Vec<u64>,
    counters: &mut MatchCounters,
) {
    let (out, back) = if forward {
        (&step.dropped, &step.added)
    } else {
        (&step.added, &step.dropped)
    };
    for line in out {
        let removed = lines.remove(line.id);
        debug_assert!(removed.as_ref() == Some(line), "the step's line is held");
    }
    for line in back {
        restore(lines, line.clone());
    }
    touched_by(lines, store, step, touched, counters);
}

// The closed blocks near every line of `step`, ascending and each once.
fn touched_by(
    lines: &FrontageLines,
    store: &BlockStore,
    step: &LineStep,
    touched: &mut Vec<u64>,
    counters: &mut MatchCounters,
) {
    touched.clear();
    let mut keys = Vec::new();
    for line in step.added.iter().chain(&step.dropped) {
        blocks_near(lines, line, store, &mut keys, counters);
        touched.extend_from_slice(&keys);
    }
    touched.sort_unstable();
    touched.dedup();
}

// A block in normal form with its sides measured as section 7.2 measures them: where each
// edge starts along its side and each side's length. `O(n)` to make, once a block.
struct Measured<'a> {
    block: &'a Block,
    starts: Vec<i64>,
    lengths: Vec<i64>,
}

impl<'a> Measured<'a> {
    fn of(block: &'a Block) -> Measured<'a> {
        Measured {
            block,
            starts: edge_starts(block),
            lengths: side_lengths(block),
        }
    }

    // The points of side `side` (origin `origin`) from `from` to `to` millimetres along it: the
    // point at `from`, the side's vertices between, the point at `to`, in world millimetres. A
    // place inside an edge is the nearest lattice point to its fraction of the edge; the side's
    // own ends are its vertices. `O(e)` for the side's `e` edges.
    fn side_points(&self, origin: Point, side: usize, from: i64, to: i64) -> Vec<Point> {
        let (block, starts) = (self.block, &self.starts);
        let n = block.outline().len();
        let s = block.sides()[side];
        let length = self.lengths[side];
        let edges: Vec<usize> = (0..s.edge_count as usize)
            .map(|k| (s.first_edge as usize + k) % n)
            .collect();
        // the end of each edge along the side
        let end_of = |k: usize| edges.get(k + 1).map_or(length, |&next| starts[next]);
        let at = |l: i64| -> Point {
            let k = (0..edges.len())
                .find(|&k| l <= end_of(k))
                .unwrap_or(edges.len() - 1);
            let e = edges[k];
            let (a, b) = block.edge(e);
            let (start, end) = (starts[e], end_of(k));
            let p = if l <= start {
                a
            } else if l >= end {
                b
            } else {
                let (num, den) = (i128::from(l - start), i128::from(end - start));
                let step = |u: i64, v: i64| {
                    let d = i128::from(v - u) * num;
                    // the nearest whole millimetre, half away from zero
                    let q = (d.abs() * 2 + den) / (2 * den);
                    u + (q * d.signum()) as i64
                };
                [step(a[0], b[0]), step(a[1], b[1])]
            };
            [p[0] + origin[0], p[1] + origin[1]]
        };
        let mut points = vec![at(from)];
        for &e in edges.iter().skip(1) {
            if starts[e] > from && starts[e] < to {
                let v = block.outline()[e];
                points.push([v[0] + origin[0], v[1] + origin[1]]);
            }
        }
        points.push(at(to));
        points.dedup();
        points
    }
}

// The runs of each street side not kept empty by `zoning`, `(side, from, to)` in side order and
// along each side: round F2's block gesture, the Block click's erase. `O(s + k)`.
fn not_kept_empty(zoning: &BlockZoning, lengths: &[i64]) -> Vec<(usize, i64, i64)> {
    let mut out = Vec::new();
    for (side, &length) in lengths.iter().enumerate() {
        let mut at = 0;
        let kept = (zoning.sides.get(side).into_iter().flatten())
            .filter(|z| z.value == LineValue::KeepEmpty);
        for z in kept.chain(std::iter::once(&super::super::frontage::Zoned {
            start: length,
            end: length,
            value: LineValue::KeepEmpty,
        })) {
            if z.start > at {
                out.push((side, at, z.start));
            }
            at = at.max(z.end);
        }
    }
    out
}

/// The lines of round F2's block gesture: one per run of each street side of `block` that is not
/// kept empty by `lines`, each from the run's start to its end along the curb, in world
/// millimetres. A Block click writes these with erase ([`block_fill`]); fixtures zone a bare
/// block whole by them. Empty for a block the split's normal form refuses or one with no street
/// side. `O(n + k)` and one match.
pub fn block_lines(
    block: &RoadBlock,
    lines: &FrontageLines,
    counters: &mut MatchCounters,
) -> Vec<Vec<Point>> {
    let Ok(normal) = Block::new(&block.input) else {
        return Vec::new();
    };
    let zoning = match_block(block, &normal, lines, counters);
    let measured = Measured::of(&normal);
    (not_kept_empty(&zoning, &measured.lengths).into_iter())
        .map(|(side, from, to)| measured.side_points(block.origin, side, from, to))
        .collect()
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

// The first edge of `edges` nearest to `q` (exact squared distances), by its place in the list.
fn nearest(block: &Block, edges: &[usize], q: Point) -> Option<usize> {
    let mut best: Option<((i128, i128), usize)> = None;
    for (k, &e) in edges.iter().enumerate() {
        let (a, b) = block.edge(e);
        let d = dist2(a, b, q);
        if best.is_none_or(|(b, _)| cmp_products(d.0, b.1, b.0, d.1) == Ordering::Less) {
            best = Some((d, k));
        }
    }
    best.map(|b| b.1)
}

// Where `q` lies along side `side` of `block`: at the nearest point of the side's nearest edge,
// in millimetres from the side's start (the edge's start plus its share of the edge's rounded
// length, rounded down).
fn along(block: &Block, side: usize, q: Point) -> i64 {
    let n = block.outline().len();
    let s = block.sides()[side];
    let starts = edge_starts(block);
    let length = side_lengths(block)[side];
    let edges: Vec<usize> = (0..s.edge_count as usize)
        .map(|k| (s.first_edge as usize + k) % n)
        .collect();
    let Some(k) = nearest(block, &edges, q) else {
        return 0;
    };
    let e = edges[k];
    let end = edges.get(k + 1).map_or(length, |&next| starts[next]);
    let (a, b) = block.edge(e);
    let d = sub(b, a);
    let (l2, t) = (len2(d), dot(sub(q, a), d).clamp(0, len2(d)));
    starts[e] + (t * i128::from(end - starts[e]) / l2.max(1)) as i64
}

/// The line of a stretch of one street side (`docs/parcels.md` section 20.6, the drag, as the
/// agent tools give it): the block of `blocks` whose outline holds `from` (world millimetres),
/// its street edge nearest to `from` (exact squared distances, the first in outline order on a
/// tie) and that edge's side; the stretch runs between the places of `from` and `to` on that
/// side (each at its nearest point of the side), whichever way. Returns the block's key and the
/// line's points, world millimetres; `None` when no block holds `from`, it has no street edge,
/// or the stretch has no length. `O(B + n)` for the `B` vertices of the candidates and the
/// block's `n`.
pub fn stretch_line(blocks: &[&RoadBlock], from: Point, to: Point) -> Option<(u64, Vec<Point>)> {
    let block = (blocks.iter().copied()).find(|b| {
        holds(
            &b.input.outline,
            [from[0] - b.origin[0], from[1] - b.origin[1]],
        )
    })?;
    let normal = Block::new(&block.input).ok()?;
    let local = |p: Point| [p[0] - block.origin[0], p[1] - block.origin[1]];
    let n = normal.outline().len();
    let streets: Vec<usize> = (0..n)
        .filter(|&e| normal.edge_kinds()[e] == EdgeKind::Street)
        .collect();
    let edge = streets[nearest(&normal, &streets, local(from))?];
    let side = normal.edge_sides()[edge] as usize;
    let (a, b) = (
        along(&normal, side, local(from)),
        along(&normal, side, local(to)),
    );
    let (lo, hi) = (a.min(b), a.max(b));
    if lo == hi {
        return None;
    }
    let points = Measured::of(&normal).side_points(block.origin, side, lo, hi);
    (points.len() >= 2).then_some((block.input.key, points))
}
