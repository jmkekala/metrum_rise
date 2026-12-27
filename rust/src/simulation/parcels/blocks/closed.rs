// SPDX-License-Identifier: GPL-3.0-or-later

//! A closed block from its ring and the island loops inside it, and the last step every block
//! goes through (`docs/parcels.md` sections 3.4, 3.6 and 3.9).

use super::super::geom::is_simple;
use super::super::types::{Block, BlockInput, EdgeKind, NO_SIDE, Point, StreetSide};
use super::chains::{Gathered, NO_PASS, Pass, ring_corners};
use super::holes::{Land, LandRing, cut_holes};
use super::keys::{Role, closed_block_key, node_key, visit};
use super::loops::Loop;
use super::{BlockLand, Defect, DefectCause, RoadBlock, WorldFrame};
use crate::simulation::network::roadbed::PieceId;

/// A block before its last step: the outline counter-clockwise on the world lattice, written
/// from any vertex, with its sides in any order.
pub(super) struct Draft {
    pub(super) land: BlockLand,
    pub(super) key: u64,
    pub(super) outline: Vec<Point>,
    pub(super) kinds: Vec<EdgeKind>,
    /// Per edge its side in `sides`, or [`NO_SIDE`].
    pub(super) edge_side: Vec<u32>,
    pub(super) sides: Vec<StreetSide>,
    /// The outer street corners of its land (section 3.9, round P80), as [`Land::corners`]:
    /// `finish` keeps those whose two vertices the outline holds.
    pub(super) corners: Vec<[Point; 2]>,
}

/// Gives a draft its one written form and tests it: the outline from its smallest vertex, the
/// sides in the order of their start vertices (the split's normal form), coordinates counted from the corner of the world
/// cell that holds the smallest vertex; then the split's exact test of a simple polygon and its
/// own check of the input.
///
/// `O(n^2)` for `n` outline vertices (the exact test).
pub(super) fn finish(draft: Draft, world: &WorldFrame) -> Result<RoadBlock, DefectCause> {
    let smallest = draft.outline.iter().copied().min().unwrap_or([0, 0]);
    finish_at(draft, world.cell_corner(world.cell_of(smallest)))
}

/// [`finish`] with the coordinates counted from `origin`, a world lattice point, in place of
/// the corner of the smallest vertex's world cell: a root of the reach rule is written in its
/// block's own frame (section 3.10). `O(n^2)`, as [`finish`].
pub(super) fn finish_at(draft: Draft, origin: Point) -> Result<RoadBlock, DefectCause> {
    let n = draft.outline.len();
    if n < 3 || !is_simple(&draft.outline) {
        return Err(DefectCause::OutlineNotSimple);
    }
    let start = (0..n).min_by_key(|&i| draft.outline[i]).unwrap_or(0);
    let at = |j: usize| (j + start) % n;
    let label = |j: usize| {
        if draft.kinds[at(j)] == EdgeKind::Street {
            draft.edge_side[at(j)]
        } else {
            NO_SIDE
        }
    };
    // Each side's first edge in the turned outline: where its run starts. A side on every edge
    // starts at edge 0.
    let mut first_edge = vec![0usize; draft.sides.len()];
    for j in 0..n {
        let side = label(j);
        if side != NO_SIDE && label((j + n - 1) % n) != side {
            first_edge[side as usize] = j;
        }
    }
    let mut order: Vec<u32> = (0..draft.sides.len() as u32).collect();
    order.sort_by_key(|&side| draft.outline[at(first_edge[side as usize])]);
    let mut number = vec![NO_SIDE; draft.sides.len()];
    for (rank, &side) in order.iter().enumerate() {
        number[side as usize] = rank as u32;
    }
    let input = BlockInput {
        key: draft.key,
        outline: (0..n)
            .map(|j| {
                let p = draft.outline[at(j)];
                [p[0] - origin[0], p[1] - origin[1]]
            })
            .collect(),
        edge_kind: (0..n).map(|j| draft.kinds[at(j)]).collect(),
        edge_side: (0..n)
            .map(|j| match label(j) {
                NO_SIDE => NO_SIDE,
                side => number[side as usize],
            })
            .collect(),
        sides: order
            .iter()
            .map(|&side| draft.sides[side as usize].moved([-origin[0], -origin[1]]))
            .collect(),
        built: Vec::new(),
        corners: corners_on(&draft.outline, &draft.corners, origin),
    };
    Block::new(&input).map_err(DefectCause::Refused)?;
    Ok(RoadBlock {
        land: draft.land,
        origin,
        input,
    })
}

// The marks of `corners` whose two vertices `outline` holds, counted from `origin`, in their
// order. `O(n k)` for `n` vertices and `k` marks.
fn corners_on(outline: &[Point], corners: &[[Point; 2]], origin: Point) -> Vec<[Point; 2]> {
    (corners.iter())
        .filter(|c| c.iter().all(|p| outline.contains(p)))
        .map(|c| c.map(|p| [p[0] - origin[0], p[1] - origin[1]]))
        .collect()
}

// The outer street corners on loop `l` (section 3.9, round P80), appended to `out` as the
// block's land has them: the loop runs with the road on its left, so a rounding that the loop
// runs from vertex `i` to vertex `j` runs from `j` to `i` round the land. A thinned vertex is
// a sample of the corner section of the chain edge that ends at it or begins at it (the last
// chain edge of the loop edge before it, the first of the one after it). `O(n)`.
fn loop_corners(l: &Loop, gathered: &Gathered, out: &mut Vec<[Point; 2]>) {
    let n = l.points.len();
    let sample = |i: usize| {
        let (before, after) = (l.edges[(i + n - 1) % n].sections[1], l.edges[i].sections[0]);
        [before, after]
            .into_iter()
            .find(|&s| gathered.sections[s as usize].corner)
    };
    out.extend(ring_corners(n, sample).into_iter().map(|[i, j]| [l.points[j], l.points[i]]));
}

/// The sorted passes of a loop, without repeats: what a pass's visit number is counted in.
pub(super) fn sorted_passes(passes: &[Pass]) -> Vec<Pass> {
    let mut sorted = passes.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    sorted
}

/// The node and the pass at one end of a run of loop `l`: at the start of edge `edge` when
/// `at_start`, else at its end. Where the edge's own section leaves the pass to its neighbour
/// (a span's end at a node that has a piece), the neighbouring edge's section gives it.
pub(super) fn end_of_run(
    l: &Loop,
    gathered: &Gathered,
    edge: usize,
    at_start: bool,
) -> (u32, Pass) {
    let n = l.edges.len();
    let which = usize::from(!at_start);
    let section = &gathered.sections[l.edges[edge].sections[which] as usize];
    let mut pass = section.passes[which];
    if pass == NO_PASS {
        let beside = if at_start {
            (edge + n - 1) % n
        } else {
            (edge + 1) % n
        };
        let other = &gathered.sections[l.edges[beside].sections[which ^ 1] as usize];
        pass = other.passes[which ^ 1];
    }
    (section.nodes[which], pass)
}

// The street sides of loop `l` as a closed block's land has them, appended to `sides` with
// their end keys in `end_keys`; returns each loop edge's side. The loop runs with the road on
// its left and the block's rings run the other way: a side that starts in the block's
// direction ends in the loop's. `passes` are the sorted passes of all the land's loops. A loop
// that is one street side from end to end is closed: both its keys name the smallest node on
// that loop. `O(n)`.
fn loop_sides(
    l: &Loop,
    gathered: &Gathered,
    passes: &[Pass],
    sides: &mut Vec<StreetSide>,
    end_keys: &mut Vec<u64>,
) -> Vec<u32> {
    let n = l.points.len();
    let mut side_of_edge = vec![NO_SIDE; n];
    let mut first = 0;
    while first < n {
        let run = l.edges[first].run;
        let mut end = first + 1;
        while end < n && l.edges[end].run == run {
            end += 1;
        }
        if l.edges[first].kind == EdgeKind::Street {
            let cap = l.edges[first].cap;
            // a turning circle's rim: a run of its own between its two fillets
            let rim = gathered.sections[l.edges[first].sections[0] as usize].centre();
            let (start_key, end_key) = if end - first == n {
                let key = node_key(l.smallest_node, Role::Closed, 0);
                (key, key)
            } else {
                let key = |edge: usize, at_start: bool, role: Role| {
                    let (node, pass) = end_of_run(l, gathered, edge, at_start);
                    node_key(node, role, visit(passes, pass))
                };
                // the block's direction is the loop's reversed
                let (starts, ends) = if cap || rim.is_some() {
                    (Role::CapStart, Role::CapEnd)
                } else {
                    (Role::Start, Role::End)
                };
                (key(end - 1, false, starts), key(first, true, ends))
            };
            end_keys.extend([start_key, end_key]);
            side_of_edge[first..end].fill(sides.len() as u32);
            sides.push(StreetSide {
                start_key,
                end_key,
                dead_end: cap,
                rim,
            });
        }
        first = end;
    }
    side_of_edge
}

// Loop `l` the other way round, with the land on its left: vertex `j` is the loop's vertex
// `n - 1 - j`, edge `j` its edge `n - 2 - j`.
fn ring_against(l: &Loop, side_of_edge: &[u32]) -> LandRing {
    let n = l.points.len();
    let edge_at = |j: usize| (2 * n - 2 - j) % n;
    LandRing {
        points: (0..n).map(|j| l.points[n - 1 - j]).collect(),
        kinds: (0..n).map(|j| l.edges[edge_at(j)].kind).collect(),
        edge_side: (0..n).map(|j| side_of_edge[edge_at(j)]).collect(),
    }
}

/// The blocks of the closed block of ring `l`, and the land of it that gave none.
///
/// The block's land is the ring's inside less the island loops that stand in it (`islands`,
/// in ascending order of their first chains; `island_lost` says that one of them gave no
/// loop). Without one the block is the ring: its outline holds every thinned vertex.
/// With islands the land goes round road land and is cut along a line through each such hole
/// (section 3.6): every piece with a street edge is a block. Nothing is made of land without
/// a street edge on the ring or on an island.
///
/// The ring runs with the road on its left, clockwise round its land, and an island loop
/// counter-clockwise round its road; the block's rings are written the other way round.
/// `O(n^2)` for `n` thinned vertices (the exact test), `O(n)` before it; with islands the cost
/// stated at [`cut_holes`].
pub(super) fn closed_block(
    l: &Loop,
    islands: &[&Loop],
    island_lost: bool,
    gathered: &Gathered,
    world: &WorldFrame,
) -> (Vec<RoadBlock>, Vec<Defect>) {
    let loops: Vec<&Loop> = std::iter::once(l).chain(islands.iter().copied()).collect();
    let street = |l: &&Loop| l.edges.iter().any(|e| e.kind == EdgeKind::Street);
    if !loops.iter().any(street) {
        return (Vec::new(), Vec::new());
    }
    let owners = || {
        let mut owners: Vec<PieceId> = loops.iter().flat_map(|l| l.owners.clone()).collect();
        owners.sort_unstable();
        owners.dedup();
        owners
    };
    let defect = |cause, at| Defect {
        cause,
        at,
        owners: owners(),
    };
    if island_lost {
        return (
            Vec::new(),
            vec![defect(DefectCause::RoadInsideClosedBlock, l.at)],
        );
    }
    // a pass is numbered among the passes of all the land's loops through its node
    let all: Vec<Pass> = loops
        .iter()
        .flat_map(|l| l.passes.iter().copied())
        .collect();
    let passes = sorted_passes(&all);
    let mut sides: Vec<StreetSide> = Vec::new();
    let mut end_keys: Vec<u64> = Vec::new();
    let rings: Vec<LandRing> = loops
        .iter()
        .map(|l| {
            let side_of_edge = loop_sides(l, gathered, &passes, &mut sides, &mut end_keys);
            ring_against(l, &side_of_edge)
        })
        .collect();
    let mut corners = Vec::new();
    for l in &loops {
        loop_corners(l, gathered, &mut corners);
    }
    let land = Land {
        land: BlockLand::Closed,
        key: closed_block_key(&mut end_keys),
        rings,
        sides,
        corners,
    };
    let mut blocks = Vec::new();
    let mut defects = Vec::new();
    let mut finished = |draft: Draft, at: Point| match finish(draft, world) {
        Ok(block) => blocks.push(block),
        Err(cause) => defects.push(defect(cause, at)),
    };
    if land.rings.len() == 1 {
        finished(land.into_draft(), l.at);
    } else {
        let cut = cut_holes(land);
        for draft in cut.drafts {
            let at = draft.outline.iter().copied().min().unwrap_or(l.at);
            finished(draft, at);
        }
        defects.extend(
            cut.uncut
                .into_iter()
                .map(|at| defect(DefectCause::RoadInsideClosedBlock, at)),
        );
    }
    (blocks, defects)
}
