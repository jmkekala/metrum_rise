// SPDX-License-Identifier: GPL-3.0-or-later

//! A closed block from its ring, and the last step every block goes through
//! (`docs/parcels.md` sections 3.4 and 3.9).

use super::super::geom::is_simple;
use super::super::types::{Block, BlockInput, EdgeKind, NO_SIDE, Point, StreetSide};
use super::chains::{Gathered, NO_PASS, Pass};
use super::keys::{Role, closed_block_key, node_key, visit};
use super::loops::Loop;
use super::{BlockLand, Defect, DefectCause, RoadBlock, WorldFrame};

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
}

/// Gives a draft its one written form and tests it: the outline from its smallest vertex, the
/// sides in the order of their start vertices (the split's normal form), coordinates counted from the corner of the world
/// cell that holds the smallest vertex; then the split's exact test of a simple polygon and its
/// own check of the input.
///
/// `O(n^2)` for `n` outline vertices (the exact test).
pub(super) fn finish(draft: Draft, world: &WorldFrame) -> Result<RoadBlock, DefectCause> {
    let n = draft.outline.len();
    if n < 3 || !is_simple(&draft.outline) {
        return Err(DefectCause::OutlineNotSimple);
    }
    let start = (0..n).min_by_key(|&i| draft.outline[i]).unwrap_or(0);
    let origin = world.cell_corner(world.cell_of(draft.outline[start]));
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
            .map(|&side| draft.sides[side as usize])
            .collect(),
        built: Vec::new(),
    };
    Block::new(&input).map_err(DefectCause::Refused)?;
    Ok(RoadBlock {
        land: draft.land,
        origin,
        input,
    })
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

/// The closed block of ring `l`, or `None` when it has no street edge.
///
/// The ring runs with the road on its left, clockwise round its land; the block is written the
/// other way round. A side that starts in the block's direction therefore ends in the ring's.
/// `O(n^2)` for `n` thinned vertices (the exact test), `O(n)` before it.
pub(super) fn closed_block(
    l: &Loop,
    gathered: &Gathered,
    world: &WorldFrame,
) -> Result<Option<RoadBlock>, Defect> {
    let defect = |cause| Defect {
        cause,
        at: l.at,
        owners: l.owners.clone(),
    };
    let n = l.points.len();
    if !l.edges.iter().any(|e| e.kind == EdgeKind::Street) {
        return Ok(None);
    }
    if l.holed {
        return Err(defect(DefectCause::RoadInsideClosedBlock));
    }
    let passes = sorted_passes(&l.passes);
    let mut sides: Vec<StreetSide> = Vec::new();
    let mut side_of_edge = vec![NO_SIDE; n];
    let mut end_keys: Vec<u64> = Vec::new();
    let mut first = 0;
    while first < n {
        let run = l.edges[first].run;
        let mut end = first + 1;
        while end < n && l.edges[end].run == run {
            end += 1;
        }
        if l.edges[first].kind == EdgeKind::Street {
            let cap = l.edges[first].cap;
            let (start_key, end_key) = if end - first == n {
                let key = node_key(l.smallest_node, Role::Closed, 0);
                (key, key)
            } else {
                let key = |edge: usize, at_start: bool, role: Role| {
                    let (node, pass) = end_of_run(l, gathered, edge, at_start);
                    node_key(node, role, visit(&passes, pass))
                };
                // the block's direction is the ring's reversed
                let (starts, ends) = if cap {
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
            });
        }
        first = end;
    }
    // Reversed: vertex `j` is the ring's vertex `n - 1 - j`, edge `j` its edge `n - 2 - j`.
    let edge_at = |j: usize| (2 * n - 2 - j) % n;
    let draft = Draft {
        land: BlockLand::Closed,
        key: closed_block_key(&mut end_keys),
        outline: (0..n).map(|j| l.points[n - 1 - j]).collect(),
        kinds: (0..n).map(|j| l.edges[edge_at(j)].kind).collect(),
        edge_side: (0..n).map(|j| side_of_edge[edge_at(j)]).collect(),
        sides,
    };
    finish(draft, world).map(Some).map_err(defect)
}
