// SPDX-License-Identifier: GPL-3.0-or-later

//! Chains linked into loops, loops told apart, and the thinning (`docs/parcels.md` sections
//! 3.2 to 3.4).
//!
//! A chain ends at a corner where exactly one other begins; the corners are compared by their
//! bits, which the roadbed guarantees. Following the links gives closed loops in the chains'
//! own direction, the road on the left. In the block's frame (`x` is world x, `y` is world z) a
//! loop with negative area has its land inside (a ring), one with positive area runs round road
//! land (an island loop).

use super::super::geom::{
    Place, cross, dot, len2, orient, point_in_polygon, segments_touch, sub, twice_area,
};
use super::super::types::{EdgeKind, Point};
use super::chains::{Chain, Gathered, NO_PASS, Pass};
use super::{CLOSED_BLOCK_LIMIT_MM, CURB_SAG_MM, Defect, DefectCause, WorldFrame};
use crate::simulation::network::roadbed::PieceId;
use rayon::prelude::*;
use std::collections::BTreeMap;

/// What a loop bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LoopClass {
    /// A ring within the closed-block limit: a closed block.
    ClosedBlock,
    /// A larger ring: its inside is large land.
    LargeRing,
    /// An island loop in large land: its outside is large land.
    Island,
    /// An island loop inside a closed block: road land that makes a hole in the block.
    EnclosedIsland,
}

/// One edge of a thinned loop, from point `i` to point `i + 1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LoopEdge {
    /// Its kind on this loop's land: a cap is a street edge on a closed block and a land edge
    /// on large land.
    pub(super) kind: EdgeKind,
    /// A street edge of a road end's cap: a dead-end side.
    pub(super) cap: bool,
    /// The run it was thinned in: neighbouring edges of one kind (and, for street edges, one
    /// side) have one number.
    pub(super) run: u32,
    /// The sections of the first and the last chain edge it stands for.
    pub(super) sections: [u32; 2],
    /// The passes of the chain edges it stands for: a range of [`Loop::passes`].
    pub(super) passes: [u32; 2],
}

/// One loop of chains, thinned.
#[derive(Clone, Debug)]
pub(super) struct Loop {
    /// What it bounds.
    pub(super) class: LoopClass,
    /// The thinned vertices on the world lattice, in the chains' direction.
    pub(super) points: Vec<Point>,
    /// The edges, as many as the points.
    pub(super) edges: Vec<LoopEdge>,
    /// Every pass of the loop through a node, in the loop's order.
    pub(super) passes: Vec<Pass>,
    /// `[min x, min y, max x, max y]` of the chains before thinning.
    #[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
    pub(super) bounds: [i64; 4],
    /// The owners of its chains, ascending and without repeats.
    pub(super) owners: Vec<PieceId>,
    /// The smallest node id among its sections' nodes.
    pub(super) smallest_node: u32,
    /// Its smallest vertex.
    pub(super) at: Point,
    /// A closed block's island loops: the loops of road land that stands inside it and in no
    /// closed block within it, as indices into [`Traced::loops`], in ascending order.
    pub(super) islands: Vec<u32>,
    /// A closed block with an island loop inside it that gave no loop (a defect of its own).
    pub(super) island_lost: bool,
}

/// The loops of a roadbed.
#[derive(Default)]
pub(super) struct Traced {
    /// The loops no larger than the closed-block limit, thinned, in the order of their first
    /// chain: the rings of closed blocks and the small island loops.
    pub(super) loops: Vec<Loop>,
    /// The chains of large land's curb, as indices into [`Gathered::chains`], ascending: the
    /// chains of every larger ring, of every larger island loop, and of the small island
    /// loops that stand in no closed block. Large land reads them by place (`curb`), never as
    /// whole loops.
    pub(super) large_chains: Vec<u32>,
}

/// A loop before thinning: its lattice points without repeats, the section of each edge.
#[derive(Clone)]
pub(super) struct RawLoop {
    /// The vertices, from the first vertex of the loop's first chain.
    pub(super) points: Vec<Point>,
    /// The section of each edge.
    pub(super) sections: Vec<u32>,
    /// The owners of its chains, ascending and without repeats.
    pub(super) owners: Vec<PieceId>,
    /// `[min x, min y, max x, max y]` of the vertices.
    pub(super) bounds: [i64; 4],
    /// Twice the signed area: negative for a ring, positive for an island loop.
    pub(super) twice_area: i128,
}

impl RawLoop {
    /// Whether the loop's bounding box is within the closed-block limit on both axes. A loop
    /// that is not is large land's curb whatever it bounds, and is never held whole.
    pub(super) fn small(&self) -> bool {
        let [x0, y0, x1, y1] = self.bounds;
        x1 - x0 <= CLOSED_BLOCK_LIMIT_MM && y1 - y0 <= CLOSED_BLOCK_LIMIT_MM
    }
}

/// What a loop bounds by its shape alone: an island loop, a closed block's ring or a larger
/// ring. Whether an island loop stands inside a closed block is found afterwards.
pub(super) fn base_class(l: &RawLoop) -> LoopClass {
    if l.twice_area > 0 {
        LoopClass::Island
    } else if l.small() {
        LoopClass::ClosedBlock
    } else {
        LoopClass::LargeRing
    }
}

/// One chain as large land reads it: its lattice points without repeats (`points`, one more
/// than its edges) and the section of each edge, with the steps back taken out as
/// [`take_out_steps_back`] takes them out of a loop. A step back lies within one section, so
/// within one chain, and a chain's first and last point are never moved: mended chains still
/// meet at their corners. Empty when the chain has no edge of any length. `O(v)` for the
/// chain's `v` vertices, and `O(v)` again for each step.
pub(super) fn mend_chain(chain: &Chain, points: &mut Vec<Point>, sections: &mut Vec<u32>) {
    points.clear();
    sections.clear();
    for (edge, pair) in chain.points.windows(2).enumerate() {
        if pair[0] != pair[1] {
            points.push(pair[0]);
            sections.push(chain.sections[edge]);
        }
    }
    if sections.is_empty() {
        return;
    }
    points.push(chain.points[chain.points.len() - 1]);
    // The first step from the chain's start, then the next from where the last one was taken
    // out, and round to the start: the order in which a loop's steps are found.
    let mut from = 0;
    loop {
        let edges = sections.len();
        if edges < 3 {
            return;
        }
        let last = edges - 3;
        let from_now = from.min(last + 1);
        let found = (from_now..=last).chain(0..from_now).find_map(|i| {
            let one_section = sections[i] == sections[i + 1] && sections[i] == sections[i + 2];
            let mend = step_back(points[i], points[i + 1], points[i + 2], points[i + 3]);
            mend.filter(|_| one_section).map(|mend| (i, mend))
        });
        let Some((i, mend)) = found else {
            return;
        };
        sections.remove(i + 1);
        match mend {
            Mend::DropB => {
                points.remove(i + 1);
            }
            Mend::DropC => {
                points.remove(i + 2);
            }
            Mend::Crossing(x) => {
                points[i + 1] = x;
                points.remove(i + 2);
                if x == points[i] {
                    points.remove(i + 1);
                    sections.remove(i);
                } else if x == points[i + 2] {
                    points.remove(i + 1);
                    sections.remove(i + 1);
                }
            }
        }
        from = i;
    }
}

/// The loop of `chains`, which follow each other from corner to corner and close: one list of
/// points (each edge's start, edges of no length left out; chains share their corners, so the
/// end of one edge is the start of the next), with the steps back taken out. `None` for a
/// loop of fewer than three lattice points or of no area. The loop begins at its first chain,
/// and where it begins decides the numbers of its runs: the pure function and the store both
/// begin it at its smallest chain. `O(v)` for the chains' `v` vertices, and what
/// [`take_out_steps_back`] states.
pub(super) fn raw_loop<'a>(chains: impl Iterator<Item = &'a Chain> + Clone) -> Option<RawLoop> {
    // the two lists are made once, at the count of the chains' edges, which they do not pass
    let edges: usize = chains.clone().map(|chain| chain.sections.len()).sum();
    let mut points = Vec::with_capacity(edges);
    let mut sections = Vec::with_capacity(edges);
    for chain in chains.clone() {
        for (edge, pair) in chain.points.windows(2).enumerate() {
            if pair[0] != pair[1] {
                points.push(pair[0]);
                sections.push(chain.sections[edge]);
            }
        }
    }
    take_out_steps_back(&mut points, &mut sections);
    let twice_area = twice_area(&points);
    if points.len() < 3 || twice_area == 0 {
        return None;
    }
    Some(RawLoop {
        bounds: bounds_of(&points),
        points,
        sections,
        owners: owners_of(chains),
        twice_area,
    })
}

/// Links the chains, follows them into loops, tells the loops apart and thins them.
///
/// `O(C log C + V)` for `C` chains and `V` chain vertices, plus the thinning ([`thin_run`]) and,
/// for each island loop no larger than the closed-block limit, one point-in-polygon test
/// against each closed block of its world cell whose bounding box holds it. Loops are thinned in parallel and
/// kept in the order of their first chain.
pub(super) fn trace(gathered: &Gathered, world: &WorldFrame, defects: &mut Vec<Defect>) -> Traced {
    let (raw, paths) = raw_loops(gathered, defects);
    let mut classes: Vec<LoopClass> = raw.iter().map(base_class).collect();
    let ring_of = enclose_islands(&raw, &mut classes, world);
    // A loop larger than the closed-block limit is not thinned whole: large land thins its
    // chains cell by cell (`curb`).
    let loops: Vec<Option<Result<Loop, Defect>>> = crate::thread_pools::install(|| {
        raw.par_iter()
            .zip(classes.par_iter())
            .map(|(l, &class)| l.small().then(|| thin_loop(l, class, gathered)))
            .collect()
    });
    // where each raw loop stands among the thinned ones
    const LOST: u32 = u32::MAX;
    let mut index_of = vec![LOST; raw.len()];
    let mut traced = Traced::default();
    for (index, l) in loops.into_iter().enumerate() {
        let large = matches!(classes[index], LoopClass::Island | LoopClass::LargeRing);
        match l {
            Some(Ok(l)) => {
                index_of[index] = traced.loops.len() as u32;
                traced.loops.push(l);
            }
            // a small loop that thins away bounds nothing
            Some(Err(defect)) => {
                defects.push(defect);
                continue;
            }
            None => {}
        }
        if large {
            traced.large_chains.extend(&paths[index]);
        }
    }
    traced.large_chains.sort_unstable();
    // each closed block is told its islands; raw loops ascend, so each list ascends
    for (island, &ring) in ring_of.iter().enumerate() {
        if ring == NO_RING || index_of[ring as usize] == LOST {
            continue;
        }
        let ring = &mut traced.loops[index_of[ring as usize] as usize];
        match index_of[island] {
            LOST => ring.island_lost = true,
            index => ring.islands.push(index),
        }
    }
    traced
}

fn owners_of<'a>(chains: impl Iterator<Item = &'a Chain>) -> Vec<PieceId> {
    let mut owners: Vec<PieceId> = chains.map(|c| c.owner).collect();
    owners.sort_unstable();
    owners.dedup();
    owners
}

// Follows the chains from corner to corner. A walk that does not come back to its first chain
// is a defect of all its chains.
// Returns each loop with its chains, as indices into the gathered chains in the loop's order.
fn raw_loops(gathered: &Gathered, defects: &mut Vec<Defect>) -> (Vec<RawLoop>, Vec<Vec<u32>>) {
    let chains = &gathered.chains;
    let mut starts: Vec<([u64; 2], u32)> = (0..chains.len())
        .map(|c| (chains[c].corners[0], c as u32))
        .collect();
    starts.sort_unstable();
    let mut stops: Vec<[u64; 2]> = chains.iter().map(|c| c.corners[1]).collect();
    stops.sort_unstable();
    // the one chain that begins where chain `c` ends, when both corners are one chain's alone
    let next = |c: usize| -> Result<usize, DefectCause> {
        let corner = chains[c].corners[1];
        let from = starts.partition_point(|s| s.0 < corner);
        let to = starts.partition_point(|s| s.0 <= corner);
        let ending =
            stops.partition_point(|s| *s <= corner) - stops.partition_point(|s| *s < corner);
        match to - from {
            0 => Err(DefectCause::ChainWithoutSuccessor),
            1 if ending == 1 => Ok(starts[from].1 as usize),
            _ => Err(DefectCause::CornerSharedByChains),
        }
    };
    const UNSEEN: u32 = u32::MAX;
    let mut walk_of = vec![UNSEEN; chains.len()];
    let mut loops = Vec::new();
    let mut paths = Vec::new();
    let mut path: Vec<usize> = Vec::new();
    for first in 0..chains.len() {
        if walk_of[first] != UNSEEN {
            continue;
        }
        path.clear();
        let mut at = first;
        let fault = loop {
            walk_of[at] = first as u32;
            path.push(at);
            match next(at) {
                Err(cause) => break Some(cause),
                Ok(n) if n == first => break None,
                // into an earlier walk, or into this one past its first chain: only where a
                // corner is shared, which `next` has refused already
                Ok(n) if walk_of[n] != UNSEEN => break Some(DefectCause::CornerSharedByChains),
                Ok(n) => at = n,
            }
        };
        let on_path = path.iter().map(|&c| &chains[c]);
        let smallest = on_path
            .clone()
            .flat_map(|chain| chain.points.iter().copied())
            .min()
            .unwrap_or([0, 0]);
        let cause = match fault {
            Some(cause) => cause,
            None => match raw_loop(on_path.clone()) {
                Some(l) => {
                    loops.push(l);
                    paths.push(path.iter().map(|&c| c as u32).collect());
                    continue;
                }
                None => DefectCause::DegenerateLoop,
            },
        };
        defects.push(Defect {
            cause,
            at: smallest,
            owners: owners_of(on_path),
        });
    }
    (loops, paths)
}

/// Takes the steps back out of a loop: `points` are its vertices and `sections` the section of
/// each edge. Returns how many were taken out.
///
/// A step back is an edge `b -> c` that runs against the edge before it (`a -> b`) and the edge
/// after it (`c -> d`), all three of one section. The roadbed makes one where two rows of a
/// span stand a few centimetres apart on a bend with different lateral axes: on the inside of
/// the bend the rows cross, and the chain runs to the end of the first row's edge, back to the
/// start of the second row's, and on. The road's land ends where the two edges meet:
///
/// - where `a -> b` and `c -> d` cross, at their crossing `x`: the step is replaced by the
///   lattice point nearest to `x` that is on or on the land's side (the right) of both edges;
/// - where they do not cross and `b` is on or right of the line of `c -> d`, at `b`: `c` lies
///   inside the road and is dropped, and `b -> d` runs on the land's side of `c -> d`;
/// - where they do not cross and `c` is on or right of the line of `a -> b`, at `c`: `b` is
///   dropped, and `a -> c` runs on the land's side of `a -> b`.
///
/// So the outline does not enter the road. Any other step is left as it is; if the outline
/// then fails the exact test it is a defect.
///
/// `O(n)` for a loop of `n` vertices, plus `O(n)` for each step taken out.
pub(super) fn take_out_steps_back(points: &mut Vec<Point>, sections: &mut Vec<u32>) -> usize {
    let mut taken = 0;
    loop {
        let n = points.len();
        if n < 5 {
            return taken;
        }
        // the first vertex `a` from which the next three edges are a step back that can be mended
        let found = (0..n).find_map(|i| {
            let at = |k: usize| (i + k) % n;
            let one_section = sections[i] == sections[at(1)] && sections[i] == sections[at(2)];
            let mend = step_back(points[i], points[at(1)], points[at(2)], points[at(3)]);
            mend.filter(|_| one_section).map(|mend| (i, mend))
        });
        let Some((i, mend)) = found else {
            return taken;
        };
        // Turned to begin at `a`, the loop reads a, b, c, d, and the step's edge is edge 1.
        // Where a loop begins is of no account.
        points.rotate_left(i);
        sections.rotate_left(i);
        sections.remove(1);
        match mend {
            Mend::DropB => {
                points.remove(1);
            }
            Mend::DropC => {
                points.remove(2);
            }
            Mend::Crossing(x) => {
                points[1] = x;
                points.remove(2);
                // the crossing may fall on `a` or on `d`: one vertex then, not two
                if x == points[0] {
                    points.remove(1);
                    sections.remove(0);
                } else if x == points[2] {
                    points.remove(1);
                    sections.remove(1);
                }
            }
        }
        taken += 1;
    }
}

// What a step back becomes.
enum Mend {
    Crossing(Point),
    DropB,
    DropC,
}

// Whether `b -> c` is a step back between `a -> b` and `c -> d` that can be mended, and how
// (see `take_out_steps_back`); the caller tests that the three edges are of one section.
fn step_back(a: Point, b: Point, c: Point, d: Point) -> Option<Mend> {
    let (before, step, after) = (sub(b, a), sub(c, b), sub(d, c));
    if dot(step, before) >= 0 || dot(step, after) >= 0 {
        return None;
    }
    if segments_touch(a, b, c, d) {
        crossing_towards_land(a, b, c, d).map(Mend::Crossing)
    } else if orient(c, d, b) <= 0 {
        Some(Mend::DropC)
    } else if orient(a, b, c) <= 0 {
        Some(Mend::DropB)
    } else {
        None
    }
}

// Where the edges `a -> b` and `c -> d` cross, as the nearest lattice point that is on or right
// of both (the land's side of a chain); on a tie the smaller point. `None` when they are
// parallel or no corner of the crossing's lattice cell is such a point.
fn crossing_towards_land(a: Point, b: Point, c: Point, d: Point) -> Option<Point> {
    let (r, s) = (sub(b, a), sub(d, c));
    let mut den = cross(r, s);
    let mut num = cross(sub(c, a), s);
    if den == 0 {
        return None;
    }
    if den < 0 {
        (num, den) = (-num, -den);
    }
    // the crossing is `a + r * num / den`
    let exact = [
        i128::from(a[0]) * den + i128::from(r[0]) * num,
        i128::from(a[1]) * den + i128::from(r[1]) * num,
    ];
    let floor = |v: i128| v.div_euclid(den) as i64;
    let mut best: Option<(i128, Point)> = None;
    for dx in 0..2 {
        for dy in 0..2 {
            let p = [floor(exact[0]) + dx, floor(exact[1]) + dy];
            if orient(a, b, p) > 0 || orient(c, d, p) > 0 {
                continue;
            }
            let (ex, ey) = (
                i128::from(p[0]) * den - exact[0],
                i128::from(p[1]) * den - exact[1],
            );
            let far = ex * ex + ey * ey;
            if best.is_none_or(|(least, at)| far < least || (far == least && p < at)) {
                best = Some((far, p));
            }
        }
    }
    best.map(|(_, p)| p)
}

/// `[min x, min y, max x, max y]` of `points`.
pub fn bounds_of(points: &[Point]) -> [i64; 4] {
    let mut b = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    for p in points {
        b[0] = b[0].min(p[0]);
        b[1] = b[1].min(p[1]);
        b[2] = b[2].max(p[0]);
        b[3] = b[3].max(p[1]);
    }
    b
}

// The ring of a loop that stands in no closed block.
const NO_RING: u32 = u32::MAX;

// Finds the island loops that lie inside a closed block: they become `EnclosedIsland`, and the
// result names, for each of them, the ring of that block (an index into `raw`; `NO_RING` for
// every other loop). Loops do not cross, so one vertex decides. Where closed blocks lie one
// inside another (a ring road in a block), the island belongs to the innermost: the ring of
// the least area that holds it.
fn enclose_islands(raw: &[RawLoop], classes: &mut [LoopClass], world: &WorldFrame) -> Vec<u32> {
    // closed blocks by every world cell their bounding box touches: at most four each
    let mut by_cell: BTreeMap<(i32, i32), Vec<u32>> = BTreeMap::new();
    for (index, l) in raw.iter().enumerate() {
        if classes[index] != LoopClass::ClosedBlock {
            continue;
        }
        let (lo, hi) = (
            world.cell_of([l.bounds[0], l.bounds[1]]),
            world.cell_of([l.bounds[2], l.bounds[3]]),
        );
        for i in lo.0..=hi.0 {
            for j in lo.1..=hi.1 {
                by_cell.entry((i, j)).or_default().push(index as u32);
            }
        }
    }
    let mut ring_of = vec![NO_RING; raw.len()];
    for index in 0..raw.len() {
        let island = &raw[index];
        if classes[index] != LoopClass::Island {
            continue;
        }
        let Some(rings) = by_cell.get(&world.cell_of(island.points[0])) else {
            continue;
        };
        // a ring's area is negative: the greatest is the least land
        let mut innermost: Option<(i128, u32)> = None;
        for &ring in rings {
            let b = raw[ring as usize].bounds;
            let inside_bounds = island.bounds[0] >= b[0]
                && island.bounds[1] >= b[1]
                && island.bounds[2] <= b[2]
                && island.bounds[3] <= b[3];
            let area = raw[ring as usize].twice_area;
            if inside_bounds
                && innermost.is_none_or(|(least, _)| area > least)
                && point_in_polygon(&raw[ring as usize].points, island.points[0]) == Place::Inside
            {
                innermost = Some((area, ring));
            }
        }
        if let Some((_, ring)) = innermost {
            classes[index] = LoopClass::EnclosedIsland;
            ring_of[index] = ring;
        }
    }
    ring_of
}

/// How many vertices ahead the thinning of a rear run looks for a chord that passes.
const REAR_LOOKAHEAD: usize = 8;

/// Thins one run of an outline: `points` are its vertices in order, the first and the last are
/// kept, and the indices of the kept ones are pushed to `keep`.
///
/// Walking forward from the last kept vertex `a`, the run is extended to the next vertex `c`
/// while every vertex `b` strictly between them lies on the chord, or off it on the giving side
/// by at most `sag_mm`, or off it on the other side within the lattice rounding
/// (`cross^2 <= 2 |c - a|^2`), and, when `inside_chord`, projects strictly inside the chord.
/// The giving side is the left of the run when `gives_left` (a chain: the road is on its left,
/// so the chord gives land up), else its right (a counter-clockwise outline's rear edges). At
/// the first `c` that fails, the vertex before it is kept and the walk goes on from there.
///
/// A chain is thinned with `inside_chord`: a vertex that runs back is no sample of a curve.
/// The rear of large land is thinned without it, and there the run is extended to the farthest
/// of the next [`REAR_LOOKAHEAD`] vertices that passes, not only to the next one: the far
/// corners of two aprons may pass each other by millimetres, which leaves a step of a few
/// millimetres into the land and out again, and the chord over the whole step still only gives
/// land up.
///
/// Integers only. `O(k^2)` for a run of `k` vertices at worst (all in one line), `O(k)` on a
/// curve.
pub(super) fn thin_run(
    points: &[Point],
    sag_mm: i64,
    gives_left: bool,
    inside_chord: bool,
    keep: &mut Vec<u32>,
) {
    let last = points.len() - 1;
    let sag2 = i128::from(sag_mm) * i128::from(sag_mm);
    let passes = |a: Point, c: Point, between: &[Point]| {
        let chord = sub(c, a);
        let l2 = len2(chord);
        between.iter().all(|&b| {
            let off = sub(b, a);
            let along = dot(off, chord);
            let side = cross(chord, off);
            let gives = if gives_left { side >= 0 } else { side <= 0 };
            let limit = if gives { sag2 } else { 2 };
            (!inside_chord || (along > 0 && along < l2)) && side * side <= limit * l2
        })
            // a chord of no length (a ring of one run, back at its start) holds nothing
            && l2 > 0
    };
    let mut a = 0;
    keep.push(0);
    let mut c = 1.min(last);
    let lookahead = if inside_chord { 1 } else { REAR_LOOKAHEAD };
    while c < last {
        let farthest = (c + 1..=(c + lookahead).min(last))
            .rev()
            .find(|&to| passes(points[a], points[to], &points[a + 1..to]));
        match farthest {
            Some(to) => c = to,
            None => {
                keep.push(c as u32);
                a = c;
                c += 1;
            }
        }
    }
    if last > 0 {
        keep.push(last as u32);
    }
}

// The key a run is made of: the kind, and for a street edge whether it is a cap's.
fn run_key(gathered: &Gathered, section: u32, closed: bool) -> (EdgeKind, bool) {
    let s = &gathered.sections[section as usize];
    if s.cap && (!closed || s.kind != EdgeKind::Street) {
        (EdgeKind::Land, false)
    } else {
        (s.kind, s.cap)
    }
}

/// Thins a loop run by run and lists its passes. A loop that thins to fewer than three
/// vertices is a defect. `O(n)` for the loop's `n` vertices besides the thinning of each run
/// ([`thin_run`]).
pub(super) fn thin_loop(
    raw: &RawLoop,
    class: LoopClass,
    gathered: &Gathered,
) -> Result<Loop, Defect> {
    let n = raw.points.len();
    // caps are dead-end sides where the land beside them is a closed block's
    let closed = matches!(class, LoopClass::ClosedBlock | LoopClass::EnclosedIsland);
    let key = |edge: usize| run_key(gathered, raw.sections[edge % n], closed);
    let at = raw.points.iter().copied().min().unwrap_or([0, 0]);

    // The walk starts where a run starts. A loop that is one run (a closed side) starts at its
    // smallest vertex, which is so kept.
    let one_run = (0..n).all(|edge| key(edge) == key(0));
    let start = if one_run {
        (0..n).min_by_key(|&i| raw.points[i]).unwrap_or(0)
    } else {
        (0..n).find(|&i| key(i + n - 1) != key(i)).unwrap_or(0)
    };
    // Passes in the walk's order, each with the chain edge (counted from the walk's start) it
    // is met at: a section's first edge for the pass at its start, its last edge for the pass
    // at its end.
    let mut passes: Vec<Pass> = Vec::new();
    let mut pass_edge: Vec<u32> = Vec::new();
    let mut smallest_node = u32::MAX;
    let mut push = |pass: Pass, step: usize| {
        if pass != NO_PASS && passes.last() != Some(&pass) {
            passes.push(pass);
            pass_edge.push(step as u32);
        }
    };
    for step in 0..n {
        let section = raw.sections[(start + step) % n];
        let s = &gathered.sections[section as usize];
        smallest_node = smallest_node.min(s.nodes[0]).min(s.nodes[1]);
        if step == 0 || raw.sections[(start + step - 1) % n] != section {
            push(s.passes[0], step);
        }
        if step + 1 == n || raw.sections[(start + step + 1) % n] != section {
            push(s.passes[1], step);
        }
    }
    let mut points = Vec::new();
    let mut edges: Vec<LoopEdge> = Vec::new();
    let mut run_points: Vec<Point> = Vec::new();
    let mut keep: Vec<u32> = Vec::new();
    let mut run = 0;
    let mut first = start;
    while first < start + n {
        let (kind, cap) = key(first);
        let mut end = first + 1;
        while end < start + n && key(end) == (kind, cap) {
            end += 1;
        }
        run_points.clear();
        run_points.extend((first..=end).map(|i| raw.points[i % n]));
        keep.clear();
        thin_run(&run_points, CURB_SAG_MM, true, true, &mut keep);
        for pair in keep.windows(2) {
            // chain edges `from..to` (counted on from `start`, so `to` may pass `n`)
            let (from, to) = (first + pair[0] as usize, first + pair[1] as usize);
            points.push(raw.points[from % n]);
            // the passes met on those chain edges
            let range =
                |edge: usize| pass_edge.partition_point(|&e| (e as usize) < edge - start) as u32;
            let (lo, hi) = (range(from), range(to));
            edges.push(LoopEdge {
                kind,
                cap,
                run,
                sections: [raw.sections[from % n], raw.sections[(to - 1) % n]],
                passes: [lo, hi],
            });
        }
        run += 1;
        first = end;
    }
    if points.len() < 3 {
        return Err(Defect {
            cause: DefectCause::DegenerateLoop,
            at,
            owners: raw.owners.clone(),
        });
    }
    Ok(Loop {
        class,
        points,
        edges,
        passes,
        bounds: raw.bounds,
        owners: raw.owners.clone(),
        smallest_node,
        at,
        islands: Vec::new(),
        island_lost: false,
    })
}
