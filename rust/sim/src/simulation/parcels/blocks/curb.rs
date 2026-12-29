// SPDX-License-Identifier: GPL-3.0-or-later

//! Large land's curb by place (`docs/parcels.md` sections 3.5 and 3.11): the chains of large
//! land inside one world cell, cut at the cell's lines and thinned.
//!
//! Large land has no loop that can be held whole: the loop round a town is as long as the
//! town. Its unit is the **stretch**: the chain edges of one loop that follow each other inside
//! one world cell, from where the loop comes in over one of the cell's lines to where it goes
//! out again, or all round when the loop lies in the cell. A chain edge that crosses a line is
//! given a vertex there, and both cells beside the line compute it from the same edge, so they
//! share it. Within a stretch the edges are thinned run by run as a loop's are (section 3.3); a
//! run that goes on beyond a line is cut there, so thinning never reads past the cell.
//!
//! A stretch is a function of the chains that touch its cell and of nothing else. That is what
//! lets the block store make one cell again after an edit without walking a loop.

use super::super::types::{EdgeKind, Point};
use super::chains::{Chain, NO_PASS, Pass, Section};
use super::large::{cell_rectangle, line_splits};
use super::loops::{bounds_of, mend_chain, thin_run};
use super::{CURB_SAG_MM, WorldFrame};

/// How far beyond its bounding box a chain counts as touching a cell: a chain that ends on a
/// cell's line is read by both cells beside it, since each must know what its stretches run on
/// into.
pub(super) const CURB_TOUCH_MM: i64 = 1;

/// The world cells the box `bounds` grown by `grow` touches, in ascending order.
pub(super) fn cells_of(
    world: &WorldFrame,
    bounds: [i64; 4],
    grow: i64,
) -> impl Iterator<Item = (i32, i32)> {
    let lo = world.cell_of([bounds[0] - grow, bounds[1] - grow]);
    let hi = world.cell_of([bounds[2] + grow, bounds[3] + grow]);
    (lo.0..=hi.0).flat_map(move |i| (lo.1..=hi.1).map(move |j| (i, j)))
}

/// The cells whose curb reads `chain`: those its bounding box touches.
pub(super) fn chain_cells(world: &WorldFrame, chain: &Chain) -> impl Iterator<Item = (i32, i32)> {
    cells_of(world, bounds_of(&chain.points), CURB_TOUCH_MM)
}

/// The kind a section's edges have on large land: a road end's cap is a land edge there
/// (section 3.8).
pub(super) fn large_kind(section: &Section) -> EdgeKind {
    if section.cap {
        EdgeKind::Land
    } else {
        section.kind
    }
}

/// One thinned edge of a stretch, from point `i` to point `i + 1`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CurbEdge {
    /// Its kind on large land.
    pub(super) kind: EdgeKind,
    /// The run it was thinned in, counted along the stretch: neighbouring edges of one kind
    /// have one number.
    pub(super) run: u32,
    /// The sections of the first and the last chain edge it stands for, by value: a stretch
    /// names nothing outside itself.
    pub(super) sections: [Section; 2],
    /// The passes of the chain edges it stands for: a range of [`Stretch::passes`].
    pub(super) passes: [u32; 2],
}

/// The chain edges of one loop that follow each other inside one world cell, thinned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Stretch {
    /// The thinned vertices on the world lattice, in the chains' direction (the road on the
    /// left): one more than the edges, or as many when the stretch is closed.
    pub(super) points: Vec<Point>,
    /// The edges.
    pub(super) edges: Vec<CurbEdge>,
    /// Every pass of the stretch through a node, in its order.
    pub(super) passes: Vec<Pass>,
    /// A whole loop inside the cell: its last edge runs back to its first point.
    pub(super) closed: bool,
    /// The smallest node id among its sections' nodes.
    pub(super) smallest_node: u32,
    /// The section of the chain edge the stretch comes from, in the cell before it. `None`
    /// for a closed stretch.
    pub(super) before: Option<Section>,
    /// The section of the chain edge the stretch goes on into.
    pub(super) after: Option<Section>,
}

impl Stretch {
    /// The end of edge `edge`.
    pub(super) fn end(&self, edge: usize) -> Point {
        self.points[(edge + 1) % self.points.len()]
    }

    /// The edge after `edge` in the stretch, if it has one.
    pub(super) fn next(&self, edge: usize) -> Option<usize> {
        match edge + 1 {
            next if next < self.edges.len() => Some(next),
            _ if self.closed => Some(0),
            _ => None,
        }
    }

    /// The edge before `edge` in the stretch, if it has one.
    pub(super) fn previous(&self, edge: usize) -> Option<usize> {
        match edge {
            0 if self.closed => Some(self.edges.len() - 1),
            0 => None,
            _ => Some(edge - 1),
        }
    }

    /// Whether the run of edge `edge` ends at that edge's end: the next chain edge is of
    /// another kind, in this stretch or in the cell the stretch goes on into. A run that is
    /// only cut by a cell's line does not end there.
    pub(super) fn run_ends_after(&self, edge: usize) -> bool {
        match self.next(edge) {
            Some(next) => self.edges[next].run != self.edges[edge].run,
            None => (self.after.as_ref()).is_none_or(|s| large_kind(s) != self.edges[edge].kind),
        }
    }

    /// Whether the run of edge `edge` starts at that edge's start.
    pub(super) fn run_starts_at(&self, edge: usize) -> bool {
        match self.previous(edge) {
            Some(previous) => self.edges[previous].run != self.edges[edge].run,
            None => (self.before.as_ref()).is_none_or(|s| large_kind(s) != self.edges[edge].kind),
        }
    }

    /// The kind on large land and the section of the chain edge after edge `edge`: the
    /// stretch's next edge, or the one the stretch goes on into in the next cell. `None` where
    /// the chains do not link.
    #[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
    pub(super) fn kind_after(&self, edge: usize) -> Option<(EdgeKind, &Section)> {
        match self.next(edge) {
            Some(next) => Some((self.edges[next].kind, &self.edges[next].sections[0])),
            None => (self.after.as_ref()).map(|s| (large_kind(s), s)),
        }
    }

    /// The kind and the section of the chain edge before edge `edge`, as
    /// [`Stretch::kind_after`].
    #[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
    pub(super) fn kind_before(&self, edge: usize) -> Option<(EdgeKind, &Section)> {
        match self.previous(edge) {
            Some(previous) => Some((self.edges[previous].kind, &self.edges[previous].sections[1])),
            None => (self.before.as_ref()).map(|s| (large_kind(s), s)),
        }
    }

    /// The node and the pass at one end of a run: at the start of edge `edge` when `at_start`,
    /// else at its end. Where the edge's own section leaves the pass to its neighbour (a
    /// span's end at a node that has a piece), the neighbouring chain edge's section gives it.
    pub(super) fn end_of_run(&self, edge: usize, at_start: bool) -> (u32, Pass) {
        let which = usize::from(!at_start);
        let section = &self.edges[edge].sections[which];
        let mut pass = section.passes[which];
        if pass == NO_PASS {
            let other = if at_start {
                (self.previous(edge).map(|e| &self.edges[e].sections[1])).or(self.before.as_ref())
            } else {
                (self.next(edge).map(|e| &self.edges[e].sections[0])).or(self.after.as_ref())
            };
            if let Some(other) = other {
                pass = other.passes[which ^ 1];
            }
        }
        (section.nodes[which], pass)
    }

    /// Whether `next` is the stretch this one goes on into across a cell's line: it starts
    /// where this one stops, and each names the other's chain edge there.
    pub(super) fn runs_on_into(&self, next: &Stretch) -> bool {
        let (Some(last), Some(first)) = (self.edges.last(), next.edges.first()) else {
            return false;
        };
        !self.closed
            && !next.closed
            && self.points[self.points.len() - 1] == next.points[0]
            && self.after == Some(first.sections[0])
            && next.before == Some(last.sections[1])
    }
}

/// Large land's curb in one world cell: its stretches, the open ones in the order of their
/// first chain edge, then the closed ones.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Curb {
    /// The stretches.
    pub(super) stretches: Vec<Stretch>,
}

// A chain edge as a cell reads it: cut at the cell's lines, and owned by the cell or not.
struct Sub {
    a: Point,
    b: Point,
    section: u32,
    owned: bool,
}

// No chain edge: the edge before a stretch's first, or after its last, when the chains do not
// link there.
const NONE: u32 = u32::MAX;

// Whether the edge from `a` to `b`, which crosses none of the cell's lines, belongs to the cell
// `q`: its middle lies in the cell, and a middle on a line belongs to the cell that begins
// there, as a point does (`WorldFrame::cell_of`). So an edge that runs along a line is one
// cell's. At the world's far border, where no cell begins, it is the last cell's.
fn owns(q: [i64; 4], world: &WorldFrame, a: Point, b: Point) -> bool {
    (0..2).all(|axis| {
        let middle = a[axis] + b[axis];
        let (least, most) = (2 * q[axis], 2 * q[axis + 2]);
        least <= middle && (middle < most || (middle == most && q[axis + 2] == world.far[axis]))
    })
}

/// Large land's curb in world cell `cell`, from `chains`: every chain of large land that
/// touches the cell ([`chain_cells`]), in ascending order of the chains. `sections` holds the
/// chains' sections.
///
/// Each chain is mended ([`mend_chain`]) and cut at the cell's four lines: an edge that crosses
/// a line gets a vertex there, the crossing by its exact fraction rounded once by inward
/// rounding against the edge, towards the land ([`line_splits`]). The cut edges that belong to
/// the cell are joined, from chain to chain by the bits of their corners, into stretches, and
/// each stretch is thinned run by run with the curb sag. A closed stretch that is one run is
/// thinned from its smallest vertex, as a closed side is.
///
/// A function of those chains alone: no chain that does not touch the cell is read, and
/// nothing depends on what the loop does elsewhere. `O(v log c)` for the `v` vertices of the
/// `c` chains given, besides the thinning ([`thin_run`]).
pub(super) fn cell_curb(
    cell: (i32, i32),
    chains: &[&Chain],
    sections: &[Section],
    world: &WorldFrame,
) -> Curb {
    let q = cell_rectangle(cell, world);
    if q[0] >= q[2] || q[1] >= q[3] {
        return Curb::default();
    }
    // 1. Every chain mended and cut, its edges in order; `first_of[c]..first_of[c + 1]` are
    // chain `c`'s.
    let mut subs: Vec<Sub> = Vec::new();
    let mut first_of: Vec<usize> = Vec::with_capacity(chains.len() + 1);
    let (mut points, mut of_edge, mut splits) = (Vec::new(), Vec::new(), Vec::new());
    for chain in chains {
        first_of.push(subs.len());
        mend_chain(chain, &mut points, &mut of_edge);
        for (edge, pair) in points.windows(2).enumerate() {
            line_splits(pair[0], pair[1], q, &mut splits);
            let mut from = pair[0];
            for &to in splits.iter().chain([&pair[1]]) {
                subs.push(Sub {
                    a: from,
                    b: to,
                    section: of_edge[edge],
                    owned: owns(q, world, from, to),
                });
                from = to;
            }
        }
    }
    first_of.push(subs.len());

    // 2. The edge after and before each: within a chain its neighbour, at a chain's end the
    // first edge of the one chain that begins where it ends. A chain without an edge of any
    // length is passed over.
    let mut starts: Vec<([u64; 2], u32)> = (0..chains.len())
        .map(|c| (chains[c].corners[0], c as u32))
        .collect();
    starts.sort_unstable();
    let chain_after = |c: usize| {
        let corner = chains[c].corners[1];
        let from = starts.partition_point(|s| s.0 < corner);
        let to = starts.partition_point(|s| s.0 <= corner);
        (to - from == 1).then(|| starts[from].1 as usize)
    };
    let mut next = vec![NONE; subs.len()];
    let mut previous = vec![NONE; subs.len()];
    for c in 0..chains.len() {
        let (from, to) = (first_of[c], first_of[c + 1]);
        for k in from..to.saturating_sub(1) {
            next[k] = k as u32 + 1;
            previous[k + 1] = k as u32;
        }
        if from == to {
            continue;
        }
        // on through chains without edges, at most once round
        let mut after = chain_after(c);
        for _ in 0..chains.len() {
            match after {
                Some(a) if first_of[a] == first_of[a + 1] => after = chain_after(a),
                _ => break,
            }
        }
        if let Some(a) = after.filter(|&a| first_of[a] < first_of[a + 1]) {
            // a corner where two chains end is one the block maker refuses elsewhere
            if previous[first_of[a]] == NONE {
                next[to - 1] = first_of[a] as u32;
                previous[first_of[a]] = to as u32 - 1;
            }
        }
    }

    // 3. Stretches: from every owned edge that no owned edge runs into, then the loops that
    // lie in the cell, each from its first edge.
    let mut curb = Curb::default();
    let mut seen = vec![false; subs.len()];
    let mut walk: Vec<u32> = Vec::new();
    let owned = |k: u32| k != NONE && subs[k as usize].owned;
    for closed in [false, true] {
        for first in 0..subs.len() as u32 {
            if !owned(first) || seen[first as usize] || (!closed && owned(previous[first as usize]))
            {
                continue;
            }
            walk.clear();
            let mut at = first;
            while owned(at) && !seen[at as usize] {
                seen[at as usize] = true;
                walk.push(at);
                at = next[at as usize];
            }
            let ends = (!closed).then(|| {
                let (first, last) = (walk[0] as usize, walk[walk.len() - 1] as usize);
                [previous[first], next[last]]
            });
            curb.stretches
                .extend(thin_stretch(&subs, &walk, ends, sections));
        }
    }
    curb
}

// The stretch of the cut chain edges `walk` (indices into `subs`), thinned. `ends` names the
// chain edge before the first and after the last of an open stretch (or `NONE`); a closed
// stretch has no ends. `None` for a closed stretch that thins to fewer than three vertices.
//
// The walk of a closed stretch starts where a run starts; one that is one run starts at its
// smallest vertex, which is so kept. An open stretch starts at its first edge: where the cell's
// line cut its first run, or where that run begins.
fn thin_stretch(
    subs: &[Sub],
    walk: &[u32],
    ends: Option<[u32; 2]>,
    sections: &[Section],
) -> Option<Stretch> {
    let n = walk.len();
    let closed = ends.is_none();
    let sub = |i: usize| &subs[walk[i % n] as usize];
    let section = |i: usize| &sections[sub(i).section as usize];
    let key = |i: usize| large_kind(section(i));
    // vertex `i` of the walk: an open stretch has one more than its edges
    let point = |i: usize| {
        if !closed && i == n {
            sub(n - 1).b
        } else {
            sub(i).a
        }
    };
    let start = if !closed {
        0
    } else if (0..n).all(|i| key(i) == key(0)) {
        (0..n).min_by_key(|&i| sub(i).a).unwrap_or(0)
    } else {
        (0..n).find(|&i| key(i + n - 1) != key(i)).unwrap_or(0)
    };
    let outside = |k: u32| (k != NONE).then(|| &subs[k as usize]);
    let [before, after] = ends.unwrap_or([NONE; 2]).map(outside);

    // Passes in the walk's order, each with the chain edge (counted from the walk's start) it
    // is met at: a section's first edge for the pass at its start, its last edge for the pass
    // at its end. A section that a line cut has its far end in the other cell, and its pass
    // there is that cell's.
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
        let (at, s) = (sub(start + step).section, section(start + step));
        smallest_node = smallest_node.min(s.nodes[0]).min(s.nodes[1]);
        let begins = match step {
            0 => before.is_none_or(|b| b.section != at),
            _ => sub(start + step - 1).section != at,
        };
        if begins {
            push(s.passes[0], step);
        }
        let stops = match step + 1 == n {
            true => after.is_none_or(|a| a.section != at),
            false => sub(start + step + 1).section != at,
        };
        if stops {
            push(s.passes[1], step);
        }
    }

    let mut stretch = Stretch {
        points: Vec::new(),
        edges: Vec::new(),
        passes: Vec::new(),
        closed,
        smallest_node,
        before: before.map(|b| sections[b.section as usize]),
        after: after.map(|a| sections[a.section as usize]),
    };
    let mut run_points: Vec<Point> = Vec::new();
    let mut keep: Vec<u32> = Vec::new();
    let mut run = 0;
    let mut first = start;
    while first < start + n {
        let kind = key(first);
        let mut end = first + 1;
        while end < start + n && key(end) == kind {
            end += 1;
        }
        run_points.clear();
        run_points.extend((first..=end).map(|i| point(if closed { i % n } else { i })));
        keep.clear();
        thin_run(&run_points, CURB_SAG_MM, true, true, &mut keep);
        for pair in keep.windows(2) {
            // chain edges `from..to`, counted on from `start`
            let (from, to) = (first + pair[0] as usize, first + pair[1] as usize);
            stretch.points.push(point(from % n));
            let range =
                |edge: usize| pass_edge.partition_point(|&e| (e as usize) < edge - start) as u32;
            stretch.edges.push(CurbEdge {
                kind,
                run,
                sections: [*section(from), *section(to - 1)],
                passes: [range(from), range(to)],
            });
        }
        run += 1;
        first = end;
    }
    if closed {
        if stretch.points.len() < 3 {
            return None;
        }
    } else {
        stretch.points.push(point(n));
    }
    stretch.passes = passes;
    Some(stretch)
}
