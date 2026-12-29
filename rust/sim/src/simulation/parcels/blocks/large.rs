// SPDX-License-Identifier: GPL-3.0-or-later

//! Large land (`docs/parcels.md` section 3.5): the land beside roads that no closed block
//! holds, made into blocks by reach, one world cell at a time.
//!
//! **Since round U4** (section 20.32) the game makes no block of large land: open land has no
//! block until it is zoned. What stays in the game is large land's rule per cell as rule 7's
//! fall-back of zoned blocks reads it (`zoned/make.rs`: the parts, their labels, sides, keys and
//! holes, decision 51's corners) and the shapes and lookups the zoned land is made of. The maker
//! of every street edge's aprons ([`large_land`], [`cell_blocks`] and what only they call,
//! marked `cfg_attr(not(test), allow(dead_code))`) stays as the tests' reference: the blocks the
//! store made before round U4 (`blocks_with_large_land`), which the fall-back is held to.
//!
//! For a cell `Q`: every street edge and curb return of large land's curb lays an **apron** on
//! its land side, as deep as the reach and half a metre; a street side whose frontage stops at
//! a land edge lays a quarter circle round its end, and a curb return beside a land edge is cut
//! to its street's apron. The cell's land is what the aprons of its own curb reach: within `Q`,
//! and within each cell round it the part that neither that cell's own aprons nor those of a
//! lesser cell reach; less the road land and the closed blocks. Each connected part with a
//! street edge is a block. Its edges that lie on a chain take the chain's kind and side; all
//! others are land edges: the rear, the end edges, the cell lines. A part that goes round a
//! hole (road land with reach all round it, or land out of reach) is cut along a line through
//! the hole (`holes`).
//!
//! **By place.** A cell reads the curb of its own cell and of the eight cells round it
//! (`curb`), and the rings of the closed blocks that touch those cells, and nothing else. Road
//! land and closed blocks are what the non-zero winding rule gives for large land's loops: an
//! island loop runs counter-clockwise round road land and everything inside it (winding 1), a
//! large ring runs clockwise round its land (back to 0), and a closed block's ring is left out,
//! so its inside keeps the winding of the island round it. A cell has no loop whole, only the
//! stretches inside it. Each stretch is closed outside the cell, round it, and the stretches so
//! closed give the winding of every point of the cell up to one number that is the same all
//! over the cell. That number is read at one point where the winding is known: beside an edge
//! of large land's curb, on its land side, it is 0. Each cell the land reaches into is read so
//! from its own curb.

use super::super::geom::{
    Place, cross, dot, is_simple, isqrt, len2, point_in_polygon, round_inward, round_len, sub,
    twice_area,
};
use super::super::hash::mix;
use super::super::types::{EdgeKind, NO_SIDE, Point, StreetSide};
use super::chains::{Chain, Gathered, Pass, ring_corners};
use super::closed::finish;
use super::corner::{self, Corner};
use super::curb::{Curb, Stretch, cell_curb, cells_of, chain_cells};
use super::holes::{Land, LandRing, cut_holes};
use super::keys::{Role, fold, large_block_key, line_key, node_key, visit};
use super::loops::{Loop, LoopClass, Traced, bounds_of, thin_run};
use super::overlay::{Shape, difference, intersection};
use super::zoned::COVER_TOLERANCE_MM;
use super::{
    APRON_DEPTH_MM, BlockLand, Defect, DefectCause, REAR_SAG_MM, RoadBlock, WORLD_CELL_MM,
    WorldFrame,
};
use crate::simulation::network::roadbed::PieceId;
use rayon::prelude::*;
use std::collections::BTreeMap;

// How far outside the cell the stretches are closed, and how far beyond it the curb of the
// cells round it is read for the labels: a metre keeps every edge that touches the cell's lines.
const WINDOW_MARGIN_MM: i64 = 1_000;

// How thin a needle of a part's ring is that leaves it (round S1, fix F): a slit or a spike
// thinner than a metre, as section 20.24 row 3 found beside a dead-end stub at a cell's line.
const NEEDLE_MM: i64 = 1_000;
// Side of the cells in which a cell's chain edges are looked up by place.
const LOOKUP_CELL_MM: i64 = 8_000;

// How much the shapes of another cell's curb are widened on every side where they are taken
// out of a cell's land: more than twice the overlay's rounding of a crossing (0.71 mm), so
// that two cells' parts, made in two overlays, share no area (section 3.5, step 3).
pub(super) const SEAM_MM: i64 = 2;

/// How far from a changed edge of large land's curb a cell's blocks can change: a cell's land
/// reaches the apron's depth past its lines, the aprons that take land from it reach as far
/// again, and a cell reads the curb a metre past its land for the labels. The one distance for
/// marking cells after an edit.
pub(super) const LARGE_REACH_MM: i64 = 2 * APRON_DEPTH_MM + SEAM_MM + WINDOW_MARGIN_MM;

/// A world cell `(i, j)`.
pub(super) type Cell = (i32, i32);

/// The cells round `cell` and the cell itself, in ascending order: the cells whose curb a
/// cell's blocks are made of.
pub(super) fn neighbourhood(cell: (i32, i32)) -> impl Iterator<Item = (i32, i32)> {
    (-1..=1).flat_map(move |i| (-1..=1).map(move |j| (cell.0 + i, cell.1 + j)))
}

/// The blocks of all large land, cell by cell in ascending order of the cells, and the land
/// that gave none.
///
/// The curb of every cell that a chain of large land touches is made, then the blocks of every
/// cell that has curb of its own. Cells are independent and are worked in parallel;
/// the result is in the cells' order. The costs are stated at [`cell_curb`] and
/// [`cell_blocks`].
#[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
pub(super) fn large_land(
    traced: &Traced,
    gathered: &Gathered,
    world: &WorldFrame,
) -> (Vec<RoadBlock>, Vec<Defect>) {
    let mut by_cell: BTreeMap<(i32, i32), Vec<&Chain>> = BTreeMap::new();
    for &chain in &traced.large_chains {
        let chain = &gathered.chains[chain as usize];
        for cell in chain_cells(world, chain) {
            by_cell.entry(cell).or_default().push(chain);
        }
    }
    let cells: Vec<(&(i32, i32), &Vec<&Chain>)> = by_cell.iter().collect();
    let curbs: Vec<Curb> = crate::thread_pools::install(|| {
        cells
            .par_iter()
            .map(|&(&cell, chains)| cell_curb(cell, chains, &gathered.sections, world))
            .collect()
    });
    let curbs: BTreeMap<(i32, i32), Curb> = (cells.iter().map(|&(&cell, _)| cell))
        .zip(curbs)
        .filter(|(_, curb)| !curb.stretches.is_empty())
        .collect();
    // the rings of closed blocks, and the road land inside them, by the cells they touch
    let mut inner: BTreeMap<(i32, i32), Vec<&Loop>> = BTreeMap::new();
    for l in &traced.loops {
        if matches!(l.class, LoopClass::ClosedBlock | LoopClass::EnclosedIsland) {
            for cell in cells_of(world, l.bounds, 0) {
                inner.entry(cell).or_default().push(l);
            }
        }
    }
    let worked: Vec<Cell> = curbs.keys().copied().collect();
    let made: Vec<Option<(Vec<RoadBlock>, Vec<Defect>)>> = crate::thread_pools::install(|| {
        worked
            .par_iter()
            .map(|&cell| {
                let near: Vec<(Cell, &Curb)> = neighbourhood(cell)
                    .filter_map(|c| curbs.get(&c).map(|curb| (c, curb)))
                    .collect();
                let rings: Vec<(Cell, &[&Loop])> = neighbourhood(cell)
                    .filter_map(|c| inner.get(&c).map(|rings| (c, &rings[..])))
                    .collect();
                cell_blocks(cell, &near, &rings, world)
            })
            .collect()
    });
    let mut blocks = Vec::new();
    let mut defects = Vec::new();
    for (b, d) in made.into_iter().flatten() {
        blocks.extend(b);
        defects.extend(d);
    }
    (blocks, defects)
}

// A street edge and a curb return lay aprons; land edges do not.
pub(super) fn has_apron(kind: EdgeKind) -> bool {
    matches!(kind, EdgeKind::Street | EdgeKind::CurbReturn)
}

// sin(10 k degrees) for k = 0 to 9, scaled by 2^30: the samples of a quarter circle, without
// the platform's trigonometry.
const SIN_TENS: [i64; 10] = [
    0,
    186_453_311,
    367_241_333,
    536_870_912,
    690_187_940,
    822_533_958,
    929_887_697,
    1_008_987_269,
    1_057_429_273,
    1_073_741_824,
];

// The quarter circle round the centre `c` from the reach `from` counter-clockwise to the reach
// `to`, a right angle further: the centre, then ten points on the circle 10 degrees apart, each
// rounded to the nearest millimetre, the first and last exactly `c + from` and `c + to`.
// Appended counter-clockwise. `O(1)`.
fn quarter_circle(c: Point, from: Point, to: Point, out: &mut Vec<Point>) {
    out.push(c);
    for k in 0..10 {
        let (cos, sin) = (i128::from(SIN_TENS[9 - k]), i128::from(SIN_TENS[k]));
        let at = |axis: usize| {
            round_div(
                i128::from(from[axis]) * cos + i128::from(to[axis]) * sin,
                1 << 30,
            )
        };
        out.push([c[0] + at(0), c[1] + at(1)]);
    }
}

/// The shapes a curb edge from `a` to `b` of large land lays (section 3.5, step 2), appended
/// to `out` as separate counter-clockwise polygons: its apron; the triangle that fills the turn
/// to the next edge when that lays an apron too (`next` its end point) and the chain turns
/// towards the road; and a quarter circle at the start or the end of a street edge where its
/// street's frontage stops there (`starts`, `ends`). Their union over the curb's edges, with
/// each curb return's cut as [`Near::cut_return`] says, is the land within the reach. The
/// routine the reach rule of section 3.10 needs for a block's own street edges.
///
/// `depth` is how deep the shapes reach: [`APRON_DEPTH_MM`] for large land and the reach rule;
/// a strips profile's depth for the claim of zoning by frontage (section 20.3, step 2.3).
/// `O(1)`.
pub(super) fn street_shapes(
    a: Point,
    b: Point,
    next: Option<Point>,
    starts: bool,
    ends: bool,
    depth: i64,
    out: &mut Vec<Vec<Point>>,
) {
    let mut shape = Vec::with_capacity(4);
    apron(a, b, depth, &mut shape);
    out.push(shape);
    if let Some(w) = next {
        let mut shape = Vec::with_capacity(3);
        corner_triangle(a, b, w, depth, &mut shape);
        if !shape.is_empty() {
            out.push(shape);
        }
    }
    let r = apron_reach(a, b, depth);
    // the reach along the edge, forwards: the land-side normal turned a right angle to the left
    let f = [-r[1], r[0]];
    if starts {
        let mut shape = Vec::with_capacity(11);
        quarter_circle(a, [-f[0], -f[1]], r, &mut shape);
        out.push(shape);
    }
    if ends {
        let mut shape = Vec::with_capacity(11);
        quarter_circle(b, r, f, &mut shape);
        out.push(shape);
    }
}

// `n / d` rounded to the nearest whole number, a half away from zero; `d > 0`.
fn round_div(n: i128, d: i128) -> i64 {
    let q = (2 * n.abs() + d) / (2 * d);
    (if n < 0 { -q } else { q }) as i64
}

/// The apron's depth along the land side of the chain edge from `a` to `b` (the road is on its
/// left, so the land is on its right): `depth` along the right normal, each component rounded
/// to the nearest millimetre, the edge's length taken to `2^-16` mm.
pub(super) fn apron_reach(a: Point, b: Point, depth: i64) -> Point {
    let d = sub(b, a);
    let len16 = isqrt((len2(d) as u128) << 32) as i128;
    let scaled = |v: i64| round_div((i128::from(v) * i128::from(depth)) << 16, len16);
    [scaled(d[1]), scaled(-d[0])]
}

// The apron of the chain edge from `a` to `b`, counter-clockwise: the chain edge backwards (so
// the land is on the left), then its far side.
fn apron(a: Point, b: Point, depth: i64, out: &mut Vec<Point>) {
    let r = apron_reach(a, b, depth);
    out.extend([b, a, [a[0] + r[0], a[1] + r[1]], [b[0] + r[0], b[1] + r[1]]]);
}

// Where the chain edges `a -> v` and `v -> w` both have aprons and the chain turns towards the
// road between them (away from the land), the triangle that fills the gap between the two
// aprons, appended to `out` counter-clockwise. Nothing otherwise.
pub(super) fn corner_triangle(a: Point, v: Point, w: Point, depth: i64, out: &mut Vec<Point>) {
    if cross(sub(v, a), sub(w, v)) <= 0 {
        return;
    }
    let (r1, r2) = (apron_reach(a, v, depth), apron_reach(v, w, depth));
    let triangle = [
        v,
        [v[0] + r1[0], v[1] + r1[1]],
        [v[0] + r2[0], v[1] + r2[1]],
    ];
    match twice_area(&triangle) {
        0 => {}
        area if area > 0 => out.extend(triangle),
        _ => out.extend([triangle[0], triangle[2], triangle[1]]),
    }
}

// How many curb edges a walk over a curb return reads at most: a return is the samples of one
// sector, cut by cell lines at most a few times.
#[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
const RETURN_WALK: usize = 64;

/// The stretches a cell reads, with the stretch each open one runs on into across a cell's
/// line and the one that runs on into it: the curb near the cell, walked edge by edge.
pub(super) struct Near<'a> {
    /// The stretches.
    pub(super) stretches: Vec<&'a Stretch>,
    /// The stretch each runs on into, if the cell reads it.
    pub(super) follower: Vec<Option<u32>>,
    /// The stretch that runs on into each, if the cell reads it.
    leader: Vec<Option<u32>>,
}

impl<'a> Near<'a> {
    /// `O(s^2)` for `s` stretches: each open stretch's follower is found among all of them.
    #[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
    pub(super) fn new(stretches: Vec<&'a Stretch>) -> Near<'a> {
        let follower: Vec<Option<u32>> = (stretches.iter())
            .map(|s| {
                let next = stretches.iter().position(|t| s.runs_on_into(t));
                next.map(|t| t as u32)
            })
            .collect();
        let mut leader = vec![None; stretches.len()];
        for (s, t) in follower.iter().enumerate() {
            if let Some(t) = t {
                leader[*t as usize] = Some(s as u32);
            }
        }
        Near {
            stretches,
            follower,
            leader,
        }
    }

    #[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
    fn kind(&self, (s, e): (u32, usize)) -> EdgeKind {
        self.stretches[s as usize].edges[e].kind
    }

    /// Whether edge `e` of stretch `s` is of a turning circle's rim (`ROAD-149`). `O(1)`.
    pub(super) fn on_rim(&self, (s, e): (u32, usize)) -> bool {
        self.stretches[s as usize].edges[e].sections[0].rim.is_some()
    }

    // The curb edge after (`forward`) or before edge `e` of stretch `s`: in the stretch, or in
    // the stretch it runs on into (or that runs on into it) across a cell's line.
    pub(super) fn step(&self, (s, e): (u32, usize), forward: bool) -> Option<(u32, usize)> {
        let st = self.stretches[s as usize];
        if forward {
            match st.next(e) {
                Some(next) => Some((s, next)),
                None => self.follower[s as usize].map(|t| (t, 0)),
            }
        } else {
            match st.previous(e) {
                Some(previous) => Some((s, previous)),
                None => (self.leader[s as usize])
                    .map(|t| (t, self.stretches[t as usize].edges.len() - 1)),
            }
        }
    }

    // What the curb does past edge `e` of stretch `s`, in the direction `forward`, after any
    // curb return: `Some(true)` where it goes on in a street edge, `Some(false)` where it goes
    // on in a land edge that is no road end's cap, `None` where it ends in a cap, does not
    // link, or goes on past what the cell reads in a curb return (only far from the cell, at a
    // line of the cells round it). `O(length of the curb return)`.
    #[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
    fn past(&self, s: u32, e: usize, forward: bool) -> Option<bool> {
        let mut at = (s, e);
        for _ in 0..RETURN_WALK {
            let (kind, cap) = match self.step(at, forward) {
                Some(n) => {
                    at = n;
                    let edge = &self.stretches[n.0 as usize].edges[n.1];
                    (edge.kind, edge.sections[usize::from(!forward)].cap)
                }
                // past what the cell reads: the section the stretch names there
                None => {
                    let st = self.stretches[at.0 as usize];
                    let (kind, section) = if forward {
                        st.kind_after(at.1)?
                    } else {
                        st.kind_before(at.1)?
                    };
                    if kind == EdgeKind::CurbReturn {
                        return None;
                    }
                    (kind, section.cap)
                }
            };
            match kind {
                EdgeKind::Street => return Some(true),
                EdgeKind::Land => return (!cap).then_some(false),
                EdgeKind::CurbReturn => {}
            }
        }
        None
    }

    /// [`Near::new`] for many stretches: each open stretch's follower is looked up among the
    /// stretches that start at its last point, the least that it runs on into, as `new` finds
    /// it. `O(s log s)` for `s` stretches.
    pub(super) fn indexed(stretches: Vec<&'a Stretch>) -> Near<'a> {
        let mut by_start: Vec<(Point, u32)> = (stretches.iter().enumerate())
            .map(|(t, st)| (st.points[0], t as u32))
            .collect();
        by_start.sort_unstable();
        let follower: Vec<Option<u32>> = (stretches.iter())
            .map(|s| {
                let last = s.points[s.points.len() - 1];
                let from = by_start.partition_point(|e| e.0 < last);
                (by_start[from..].iter())
                    .take_while(|e| e.0 == last)
                    .map(|e| e.1)
                    .find(|&t| s.runs_on_into(stretches[t as usize]))
            })
            .collect();
        let mut leader = vec![None; stretches.len()];
        for (s, t) in follower.iter().enumerate() {
            if let Some(t) = t {
                leader[*t as usize] = Some(s as u32);
            }
        }
        Near {
            stretches,
            follower,
            leader,
        }
    }

    /// The stretch that runs on into stretch `s`, if the cell reads it.
    pub(super) fn leader(&self, s: u32) -> Option<u32> {
        self.leader[s as usize]
    }

    /// The shapes of every curb edge of stretch `s` (see [`street_shapes`]), in the order of
    /// its edges, appended to `out`.
    #[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
    pub(super) fn shapes(&self, s: u32, out: &mut Vec<Vec<Point>>) {
        for e in 0..self.stretches[s as usize].edges.len() {
            self.edge_shapes(s, e, out);
        }
    }

    /// The shapes of curb edge `e` of stretch `s`, appended to `out`: none for a land edge.
    #[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
    pub(super) fn edge_shapes(&self, s: u32, e: usize, out: &mut Vec<Vec<Point>>) {
        let st = self.stretches[s as usize];
        let kind = st.edges[e].kind;
        if !has_apron(kind) {
            return;
        }
        let (a, b) = (st.points[e], st.end(e));
        let next = (self.step((s, e), true))
            .filter(|&n| has_apron(self.kind(n)))
            .map(|(t, n)| self.stretches[t as usize].end(n));
        if kind == EdgeKind::Street {
            // the frontage stops where the curb goes on in land, directly or after a curb
            // return; a curb return between two streets is a street corner
            let starts = self.past(s, e, false) == Some(false);
            let ends = self.past(s, e, true) == Some(false);
            street_shapes(a, b, next, starts, ends, APRON_DEPTH_MM, out);
            return;
        }
        let from = out.len();
        street_shapes(a, b, next, false, false, APRON_DEPTH_MM, out);
        self.cut_return(s, e, from, out);
    }

    /// Cuts the shapes `out[from..]` of the curb return edge `e` of stretch `s` to its two
    /// streets' aprons (section 3.5, step 2), as [`cut_return_to_streets`] says, with the street
    /// edges the curb reaches past the return each way.
    #[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
    pub(super) fn cut_return(&self, s: u32, e: usize, from: usize, out: &mut Vec<Vec<Point>>) {
        let beside = |forward: bool| {
            let mut at = (s, e);
            for _ in 0..RETURN_WALK {
                at = self.step(at, forward)?;
                match self.kind(at) {
                    EdgeKind::CurbReturn => {}
                    EdgeKind::Street => {
                        let st = self.stretches[at.0 as usize];
                        return Some((st.points[at.1], st.end(at.1)));
                    }
                    EdgeKind::Land => return None,
                }
            }
            None
        };
        let origin = self.stretches[s as usize].points[e];
        cut_return_to_streets(
            beside(false),
            beside(true),
            false,
            origin,
            from,
            APRON_DEPTH_MM,
            out,
        );
    }
}

/// Cuts the shapes `out[from..]` of a curb return to its two streets' aprons (section 3.5,
/// step 2). `before` and `after` are the street edges (as chain edges, from `a` to `b`) that
/// the curb reaches before the return and after it, past any other curb return, or `None` where
/// it reaches a land edge first; `at_rim` says that zoned land's return lies at a turning circle's
/// rim (`ROAD-149`), where the strip runs through the curb's own vertices
/// ([`through`]). Between two street sides nothing is cut: the return's aprons lie in the strips
/// of the two street edges beside it produced through the corner. Beside a
/// land edge they are cut to the strip of the one street edge beside them, produced through
/// the corner by the apron's depth, so that they stand out past neither that street's end nor
/// its line; with no street beside them they are dropped. One overlay, on coordinates counted
/// from `origin`, the return edge's start, so every caller cuts alike. `depth` is the shapes'
/// own ([`street_shapes`]). `O(shapes)`, besides the overlay.
pub(super) fn cut_return_to_streets(
    before: Option<(Point, Point)>,
    after: Option<(Point, Point)>,
    at_rim: bool,
    origin: Point,
    from: usize,
    depth: i64,
    out: &mut Vec<Vec<Point>>,
) {
    let curb = before.or(after);
    let mut strip = match (before, after) {
        (Some(_), Some(_)) => return,
        (None, None) => {
            out.truncate(from);
            return;
        }
        (Some((a, b)), None) => produced_strip(a, b, true, depth),
        (None, Some((a, b))) => produced_strip(a, b, false, depth),
    };
    if let Some((a, b)) = curb.filter(|_| at_rim) {
        strip = through(strip, &[a, b]);
    }
    let cut = intersection(origin, &out[from..], &[strip]).unwrap_or_default();
    out.truncate(from);
    for shape in cut {
        out.push(shape.outer);
        out.extend(shape.holes);
    }
}

/// The convex polygon `hull` with those of `points` as vertices that lie on an edge of it within
/// the lattice rounding (`lies_on`'s rule) and strictly between its ends. `O(h p)` for its `h`
/// vertices and the `p` points.
pub(super) fn through(hull: Vec<Point>, points: &[Point]) -> Vec<Point> {
    let n = hull.len();
    let mut out = Vec::with_capacity(n + points.len());
    for (i, &a) in hull.iter().enumerate() {
        out.push(a);
        let d = sub(hull[(i + 1) % n], a);
        let l2 = len2(d);
        let mut on: Vec<(i128, Point)> = (points.iter())
            .filter_map(|&p| {
                let (side, along) = (cross(d, sub(p, a)), dot(d, sub(p, a)));
                (side * side <= 2 * l2 && 0 < along && along < l2).then_some((along, p))
            })
            .collect();
        on.sort_unstable();
        on.dedup();
        out.extend(on.into_iter().map(|(_, p)| p));
    }
    out
}

/// The apron of the street edge from `a` to `b` (a chain edge) produced through a street
/// corner by `depth`: forwards past `b` (`forward`, the street before the corner) or backwards
/// past `a`, as a quadrilateral counter-clockwise. The strip a curb return beside a land edge is
/// cut to (3.5 step 2), and the corner's shape of round CL2 (3.5 step 3). `O(1)`.
pub(super) fn produced_strip(a: Point, b: Point, forward: bool, depth: i64) -> Vec<Point> {
    let r = apron_reach(a, b, depth);
    let (a, b) = if forward {
        // produced forwards past its end
        (a, [b[0] - r[1], b[1] + r[0]])
    } else {
        // produced backwards past its start
        ([a[0] + r[1], a[1] - r[0]], b)
    };
    vec![b, a, [a[0] + r[0], a[1] + r[1]], [b[0] + r[0], b[1] + r[1]]]
}

/// A cell's rectangle `[x0, y0, x1, y1]`, cut to the world.
pub(super) fn cell_rectangle(cell: (i32, i32), world: &WorldFrame) -> [i64; 4] {
    let corner = world.cell_corner(cell);
    [
        corner[0].max(world.origin[0]),
        corner[1].max(world.origin[1]),
        (corner[0] + WORLD_CELL_MM).min(world.far[0]),
        (corner[1] + WORLD_CELL_MM).min(world.far[1]),
    ]
}

/// The vertices a chain edge from `a` to `b` is given on the lines of the rectangle `q`, in
/// order from `a`: for each line the edge crosses (its ends strictly on both sides), the
/// crossing by its exact fraction, rounded once by inward rounding against the edge, towards
/// the land. A function of the edge and the line alone, so every cell beside a line gives the
/// edge the same vertex there. `O(1)`.
pub(super) fn line_splits(a: Point, b: Point, q: [i64; 4], out: &mut Vec<Point>) {
    out.clear();
    // (fraction along the edge as numerator and denominator, the vertex)
    let mut found: [(i128, i128, Point); 4] = [(0, 1, a); 4];
    let mut count = 0;
    for (axis, line) in [(0, q[0]), (0, q[2]), (1, q[1]), (1, q[3])] {
        let (from, to) = (a[axis] - line, b[axis] - line);
        if (from < 0) == (to < 0) || from == 0 || to == 0 {
            continue;
        }
        // the fraction is `from / (from - to)`; the denominator is made positive
        let (mut num, mut den) = (i128::from(from), i128::from(from - to));
        if den < 0 {
            (num, den) = (-num, -den);
        }
        let d = sub(b, a);
        let exact = [
            i128::from(a[0]) * den + i128::from(d[0]) * num,
            i128::from(a[1]) * den + i128::from(d[1]) * num,
        ];
        // the land is on the right of the chain edge: on the left of the edge reversed
        found[count] = (num, den, round_inward(exact, den, b, a));
        count += 1;
    }
    let found = &mut found[..count];
    found.sort_by(|x, y| (x.0 * y.1).cmp(&(y.0 * x.1)).then(x.2.cmp(&y.2)));
    for &(_, _, p) in found.iter() {
        if p != a && p != b && out.last() != Some(&p) {
            out.push(p);
        }
    }
}

// An edge of the curb near the cell: from `a` to `b` in the chain's direction, edge `edge` of
// stretch `s` (an index into the cell's list of stretches, its own first).
#[derive(Clone, Copy)]
pub(super) struct Piece {
    pub(super) a: Point,
    pub(super) b: Point,
    pub(super) s: u32,
    pub(super) edge: u32,
}

// The cells' chain pieces by the lookup cells they pass, sorted.
pub(super) struct Lookup {
    origin: Point,
    entries: Vec<(u64, u32)>,
}

impl Lookup {
    fn key(&self, p: Point) -> (i64, i64) {
        (
            (p[0] - self.origin[0]).div_euclid(LOOKUP_CELL_MM),
            (p[1] - self.origin[1]).div_euclid(LOOKUP_CELL_MM),
        )
    }

    fn pack(cell: (i64, i64)) -> u64 {
        ((cell.0 as u32 as u64) << 32) | cell.1 as u32 as u64
    }

    // Every lookup cell within 3 mm of a piece gets it: column by column, the rows the piece
    // passes there. `O(pieces + cells passed)`, then the sort.
    pub(super) fn new(origin: Point, pieces: &[Piece]) -> Lookup {
        let mut lookup = Lookup {
            origin,
            entries: Vec::new(),
        };
        const SLACK: i64 = 3;
        for (index, piece) in pieces.iter().enumerate() {
            let (a, b) = if piece.a[0] <= piece.b[0] {
                (piece.a, piece.b)
            } else {
                (piece.b, piece.a)
            };
            let first = lookup.key([a[0] - SLACK, 0]).0;
            let last = lookup.key([b[0] + SLACK, 0]).0;
            for column in first..=last {
                // the piece's stretch of y over this column's x, widened by the slack
                let x0 = (origin[0] + column * LOOKUP_CELL_MM - SLACK).clamp(a[0], b[0]);
                let x1 = (origin[0] + (column + 1) * LOOKUP_CELL_MM + SLACK).clamp(a[0], b[0]);
                let y_at = |x: i64| {
                    if b[0] == a[0] {
                        (a[1].min(b[1]), a[1].max(b[1]))
                    } else {
                        let num = i128::from(b[1] - a[1]) * i128::from(x - a[0]);
                        let y = a[1] + num.div_euclid(i128::from(b[0] - a[0])) as i64;
                        (y, y + 1)
                    }
                };
                let (lo, hi) = (y_at(x0), y_at(x1));
                let rows = (
                    lookup.key([0, lo.0.min(hi.0) - SLACK]).1,
                    lookup.key([0, lo.1.max(hi.1) + SLACK]).1,
                );
                for row in rows.0..=rows.1 {
                    lookup
                        .entries
                        .push((Self::pack((column, row)), index as u32));
                }
            }
        }
        lookup.entries.sort_unstable();
        lookup
    }

    fn near(&self, p: Point) -> impl Iterator<Item = u32> + '_ {
        let key = Self::pack(self.key(p));
        let from = self.entries.partition_point(|e| e.0 < key);
        self.entries[from..]
            .iter()
            .take_while(move |e| e.0 == key)
            .map(|e| e.1)
    }
}

// Whether the outline edge from `p` to `q` lies on `piece`: both ends within the lattice
// rounding of its line and inside its extent, running against it (the outline has the land on
// its left, the chain on its right). The second value says whether both ends lie on it exactly.
fn lies_on(p: Point, q: Point, piece: &Piece) -> Option<bool> {
    let d = sub(piece.b, piece.a);
    let l2 = len2(d);
    if dot(sub(q, p), d) >= 0 {
        return None;
    }
    // along the piece a point may pass its ends by the rounding: about a millimetre
    let slack = 2 * (isqrt(l2 as u128) as i128 + 1);
    let mut exact = true;
    for x in [p, q] {
        let off = sub(x, piece.a);
        let (side, along) = (cross(d, off), dot(off, d));
        if side * side > 2 * l2 || along < -slack || along > l2 + slack {
            return None;
        }
        exact &= side == 0 && along >= 0 && along <= l2;
    }
    Some(exact)
}

// What an outline edge runs along.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Along {
    // a chain piece, by its index
    Chain(u32),
    // one of the cell's four lines
    Line(u8),
    // the rear of an apron or its end edge
    Rear,
}

// One end of a street side of a block of large land, before the cell-line ends are ranked.
#[derive(Clone, Copy)]
enum SideEnd {
    Node(u64),
    // role, axis, line number, cell along the line, position along the line
    Line(Role, u8, i32, i32, i64),
    // a zoned block's end where its zoned land ends: the key of the point (section 20.32,
    // rule 6)
    Point(u64),
}

/// What a street side's end that lies at no node takes for its key.
#[derive(Clone, Copy)]
pub(super) enum Ends {
    /// The key of the line of world cell `cell` it lies on (section 3.5): large land.
    #[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
    Lines(Cell),
    /// The key `mix(mix(x) ^ y)` of its point in world millimetres: a zoned block (section
    /// 20.32, rule 6).
    Points,
    /// A line's key where it lies on a line of world cell `cell`, else its point's: the
    /// fall-back of a zoned block over the bound (section 20.32, rule 7).
    LinesThenPoints(Cell),
}

/// The blocks of large land of world cell `cell`, or `None` when the cell has no curb of its
/// own or its streets reach no land.
///
/// `curbs` is the curb of the cell and of the cells round it that have any, in ascending order
/// of the cells, and `rings`, for the same cells, every ring of a closed block and every island
/// loop inside a closed block whose bounding box touches the cell. Nothing else is read: the
/// blocks of a cell are a function of the chains within [`LARGE_REACH_MM`] of it.
///
/// The cell's land is the land its own curb's aprons reach (section 3.5, step 3): within the
/// cell, and within each cell round it the part that neither that cell's own aprons nor those
/// of a lesser cell reach, less road land and closed blocks as each cell's curb gives them.
///
/// `O((A + P) log (A + P))` for the two overlays in the cell and in each cell round it that
/// its `A` aprons reach into, with the `P` edges of that cell's curb and the aprons taken out
/// there, and one overlay that joins the pieces; `O(n c)` to label `n` outline edges against
/// the `c` curb edges in their 8 m lookup cell, and `O(n^2)` for each outline's exact test. A
/// part with a hole costs what [`cut_holes`] states besides. A cell without a curb edge inside
/// it reads the `R` vertices of its rings once, `O(R)`.
#[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
pub(super) fn cell_blocks(
    cell: Cell,
    curbs: &[(Cell, &Curb)],
    rings: &[(Cell, &[&Loop])],
    world: &WorldFrame,
) -> Option<(Vec<RoadBlock>, Vec<Defect>)> {
    let q = cell_rectangle(cell, world);
    if q[0] >= q[2] || q[1] >= q[3] {
        return None;
    }
    let own_curb = curbs.iter().find(|(c, _)| *c == cell)?.1;
    // the land reaches the apron's depth past the cell's lines; the labels read a metre more
    let reach_mm = APRON_DEPTH_MM + SEAM_MM + WINDOW_MARGIN_MM;
    let window = [
        q[0] - reach_mm,
        q[1] - reach_mm,
        q[2] + reach_mm,
        q[3] + reach_mm,
    ];
    let origin = [q[0], q[1]];
    // the stretches the cell reads, its own first, each with its cell
    let own_count = own_curb.stretches.len();
    let mut stretches: Vec<&Stretch> = Vec::new();
    let mut cell_of: Vec<Cell> = Vec::new();
    for (c, curb) in std::iter::once((cell, own_curb))
        .chain(curbs.iter().filter(|(c, _)| *c != cell).copied())
    {
        stretches.extend(&curb.stretches);
        cell_of.extend(curb.stretches.iter().map(|_| c));
    }
    let near = Near::new(stretches);
    let stretches = &near.stretches;

    // The shapes of the cell's own curb, and those of the cells round it that come near the
    // land the cell's own can reach. A shape is made of a whole curb edge, so every cell sees
    // the same one; a curb edge ends at a cell's line, where the next cell's goes on.
    let mut own: Vec<Vec<Point>> = Vec::new();
    // each with its cell, stretch and edge
    let mut others: Vec<(Cell, (u32, usize), Vec<Point>)> = Vec::new();
    let mut shapes: Vec<Vec<Point>> = Vec::new();
    for (index, &c) in cell_of.iter().enumerate() {
        if index < own_count {
            near.shapes(index as u32, &mut own);
            continue;
        }
        for e in 0..stretches[index].edges.len() {
            near.edge_shapes(index as u32, e, &mut shapes);
            let near_land = shapes.drain(..).filter(|s| meets(&bounds_of(s), window));
            others.extend(near_land.map(|s| (c, (index as u32, e), s)));
        }
    }
    if own.is_empty() {
        return None;
    }
    // Round CL2: the street corners across a line whose land this cell takes from a cell round
    // it, or gives to one (section 3.5, step 3, "The corner's land").
    let mut edge_shapes = Vec::new();
    let mut corners = corner::corners(
        &near,
        &cell_of,
        world,
        &|s, e, out| near.edge_shapes(s, e, out),
        &|_, _| true,
        &mut edge_shapes,
    );
    corners.retain(|c| !c.void && (c.q == cell || c.n == cell));

    let no_block = |cause, at| Defect {
        cause,
        at,
        owners: Vec::<PieceId>::new(),
    };
    let out_of_range = || {
        Some((
            Vec::new(),
            vec![no_block(DefectCause::LandOutOfRange, origin)],
        ))
    };
    // The cell's land in itself and in each cell round it that its aprons reach into.
    let own_box = (own.iter())
        .map(|s| bounds_of(s))
        .fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, s| {
            [b[0].min(s[0]), b[1].min(s[1]), b[2].max(s[2]), b[3].max(s[3])]
        });
    let mut pieces: Vec<Vec<Shape>> = Vec::new();
    for c in neighbourhood(cell) {
        let r = cell_rectangle(c, world);
        if r[0] >= r[2] || r[1] >= r[3] || !overlaps(own_box, r) {
            continue;
        }
        let rectangle = vec![[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]];
        // the corners' land in `c` that is ours
        let corner_land = corner::reach_in(&corners, cell, c);
        let reach = if corner_land.is_empty() {
            intersection(origin, &own, &[rectangle])
        } else {
            let mut subject = own.clone();
            subject.extend(corner_land);
            intersection(origin, &subject, &[rectangle])
        };
        let Some(reach) = reach else {
            return out_of_range();
        };
        if reach.is_empty() {
            continue;
        }
        let reach: Vec<Vec<Point>> = reach
            .into_iter()
            .flat_map(|shape| std::iter::once(shape.outer).chain(shape.holes))
            .collect();
        let c_stretches: Vec<&Stretch> = (0..stretches.len())
            .filter(|&i| cell_of[i] == c)
            .map(|i| stretches[i])
            .collect();
        let c_rings = rings.iter().find(|(rc, _)| *rc == c).map_or(&[][..], |(_, l)| l);
        let mut clip = road_clip(&c_stretches, c_rings, r);
        // what the cell's own aprons, or those of a lesser cell, reach in a cell round it is
        // not ours, with the corners' land either way
        let theirs = (others.iter())
            .filter(|(o, _, shape)| (*o == c || *o < cell) && meets(&bounds_of(shape), r))
            .map(|(_, at, shape)| (Some(*at), &shape[..]));
        if corner::take_out(&corners, &near, (cell, c), origin, theirs, &mut clip).is_none() {
            return out_of_range();
        }
        let Some(piece) = difference(origin, &reach, &clip) else {
            return out_of_range();
        };
        if !piece.is_empty() {
            pieces.push(piece);
        }
    }
    // The pieces in two or more cells are joined across the lines by one more overlay.
    let region = if pieces.len() > 1 {
        let contours: Vec<Vec<Point>> = (pieces.into_iter().flatten())
            .flat_map(|shape| std::iter::once(shape.outer).chain(shape.holes))
            .collect();
        let Some(region) = difference(origin, &contours, &[]) else {
            return out_of_range();
        };
        region
    } else {
        pieces.pop().unwrap_or_default()
    };

    // The curb's edges near the cell, for the labels: its own, and those of the cells round
    // it that come within the window.
    let mut pieces: Vec<Piece> = Vec::new();
    for (index, s) in stretches.iter().enumerate() {
        for edge in 0..s.edges.len() {
            let (a, b) = (s.points[edge], s.end(edge));
            let close = a[0].max(b[0]) >= window[0]
                && a[0].min(b[0]) <= window[2]
                && a[1].max(b[1]) >= window[1]
                && a[1].min(b[1]) <= window[3];
            if index < own_count || close {
                pieces.push(Piece {
                    a,
                    b,
                    s: index as u32,
                    edge: edge as u32,
                });
            }
        }
    }
    let lookup = Lookup::new([window[0], window[1]], &pieces);
    let ends = CornerEnd::all(&corners, &cell_of, cell);
    let read = Read {
        pieces: &pieces,
        stretches,
        follower: &near.follower,
        corners: &ends,
    };
    // What a part is before the cell's parts are ranked: a block that only lacks its key, or
    // land with a hole that is cut once it has one.
    enum Made {
        Block(RoadBlock),
        Holed(Land, Vec<PieceId>),
    }
    // each with the fold of its sides' keys and the world place of its smallest vertex
    let mut made: Vec<(u64, Point, Made)> = Vec::new();
    let mut defects = Vec::new();
    for shape in region {
        let at = shape.outer.first().copied().unwrap_or(origin);
        let part = Part::read(&shape, &pieces, &lookup, q);
        if !part.has_street(&read) {
            continue;
        }
        let owners = part.owners(&read);
        let (rings, sides, folded) = match part.land(Ends::Lines(cell), &read) {
            Ok(land) => land,
            Err(cause) => {
                defects.push(Defect { cause, at, owners });
                continue;
            }
        };
        let land = Land {
            land: BlockLand::Large { cell },
            key: 0,
            rings,
            sides,
            corners: part.corners(&read),
        };
        if land.rings.len() > 1 {
            let smallest = land.rings[0].points.iter().copied().min().unwrap_or(at);
            made.push((folded, smallest, Made::Holed(land, owners)));
            continue;
        }
        match finish(land.into_draft(), world) {
            Ok(block) => {
                let first = block.input.outline[0];
                let smallest = [block.origin[0] + first[0], block.origin[1] + first[1]];
                made.push((folded, smallest, Made::Block(block)));
            }
            Err(cause) => defects.push(Defect { cause, at, owners }),
        }
    }

    // Parts of one cell whose sides fold to one value are told apart by their rank by smallest
    // vertex. A part with a hole takes its place in that order before it is cut.
    made.sort_by_key(|&(fold, smallest, _)| (fold, smallest));
    let mut out = Vec::with_capacity(made.len());
    let (mut rank, mut before) = (0, None);
    for (fold, _, part) in made {
        rank = if before == Some(fold) { rank + 1 } else { 0 };
        before = Some(fold);
        let key = large_block_key(cell, fold, rank);
        match part {
            Made::Block(mut block) => {
                block.input.key = key;
                out.push(block);
            }
            Made::Holed(mut land, owners) => {
                land.key = key;
                let cut = cut_holes(land);
                for draft in cut.drafts {
                    let at = draft.outline.iter().copied().min().unwrap_or(origin);
                    match finish(draft, world) {
                        Ok(block) => out.push(block),
                        Err(cause) => defects.push(Defect {
                            cause,
                            at,
                            owners: owners.clone(),
                        }),
                    }
                }
                defects.extend(cut.uncut.into_iter().map(|at| Defect {
                    cause: DefectCause::LargeLandWithHole,
                    at,
                    owners: owners.clone(),
                }));
            }
        }
    }
    Some((out, defects))
}

// Whether the box `b` and the rectangle `r` (both `[x0, y0, x1, y1]`) share area.
#[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
pub(super) fn overlaps(b: [i64; 4], r: [i64; 4]) -> bool {
    b[0] < r[2] && r[0] < b[2] && b[1] < r[3] && r[1] < b[3]
}

// Whether the box `b` and the rectangle `r` share a point.
pub(super) fn meets(b: &[i64; 4], r: [i64; 4]) -> bool {
    b[0] <= r[2] && r[0] <= b[2] && b[1] <= r[3] && r[1] <= b[3]
}

// The convex shape `shape` widened by `SEAM_MM` on every side: the convex hull of its vertices
// each moved by `(+-SEAM_MM, +-SEAM_MM)`, counter-clockwise. Every point within `SEAM_MM` of the
// shape is inside. A shape whose every edge runs along a world axis (the apron of a street on
// an axis) is given as it is: a crossing with such an edge is exact across it, so no seam is
// needed there. `O(n log n)` for `n` vertices (Andrew's monotone chain, in integers).
pub(super) fn widened(shape: &[Point]) -> Vec<Point> {
    widened_by(shape, SEAM_MM)
}

/// [`widened`] by `seam` instead of `SEAM_MM`: a shape whose every edge runs along a world axis
/// as it is, any other the hull of its vertices moved by `(+-seam, +-seam)`. `O(n log n)`.
pub(super) fn widened_by(shape: &[Point], seam: i64) -> Vec<Point> {
    let n = shape.len();
    let on_axes = (0..n).all(|i| {
        let (a, b) = (shape[i], shape[(i + 1) % n]);
        a[0] == b[0] || a[1] == b[1]
    });
    if on_axes {
        return shape.to_vec();
    }
    seam_hull_by(shape, seam)
}

/// The convex hull of the points of `points`, each moved by `(+-SEAM_MM, +-SEAM_MM)`,
/// counter-clockwise from its least point: every point within `SEAM_MM` (on each axis) of the
/// hull of `points`. `O(n log n)` for `n` points (Andrew's monotone chain, in integers).
pub(super) fn seam_hull(shape: &[Point]) -> Vec<Point> {
    seam_hull_by(shape, SEAM_MM)
}

/// [`seam_hull`] with the points moved by `(+-seam, +-seam)`: every point within `seam` (on each
/// axis) of the hull of `points`. The take-out seam of zoning by frontage (`reach.rs`,
/// `TAKE_OUT_SEAM_MM`) is wider than section 3.5's. `O(n log n)`.
pub(super) fn seam_hull_by(shape: &[Point], seam: i64) -> Vec<Point> {
    let mut points: Vec<Point> = Vec::with_capacity(4 * shape.len());
    for p in shape {
        for (dx, dy) in [(-1, -1), (1, -1), (1, 1), (-1, 1)] {
            points.push([p[0] + dx * seam, p[1] + dy * seam]);
        }
    }
    points.sort_unstable();
    points.dedup();
    let mut hull: Vec<Point> = Vec::with_capacity(points.len() + 1);
    // the lower chain from the least point, then the upper chain back from the greatest
    for pass in 0..2 {
        let start = hull.len();
        for i in 0..points.len() {
            let p = points[if pass == 0 { i } else { points.len() - 1 - i }];
            while hull.len() >= start + 2 {
                let (o, a) = (hull[hull.len() - 2], hull[hull.len() - 1]);
                if cross(sub(a, o), sub(p, a)) > 0 {
                    break;
                }
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
    }
    hull
}

// Large land's road land and closed blocks in the rectangle `q` of a cell, as contours read by
// the non-zero winding rule: the cell's own stretches `own`, each closed outside the cell, and
// as many frames round the cell as the winding at the one known point asks for. `rings` are
// the cell's rings of closed blocks and island loops inside them. `O(P)` for the `P` points of
// the stretches, besides the rings `known_winding` reads.
pub(super) fn road_clip(own: &[&Stretch], rings: &[&Loop], q: [i64; 4]) -> Vec<Vec<Point>> {
    let mut clip: Vec<Vec<Point>> = Vec::with_capacity(own.len() + 1);
    for s in own {
        let mut contour = s.points.clone();
        if !s.closed {
            close_outside(&mut contour, q);
        }
        clip.push(contour);
    }
    let (at, shift, winding) = known_winding(own, rings, q);
    let missing = winding - winding_about(&clip, at, shift);
    for frame in 0..missing.abs() {
        let g = (2 + frame) * WINDOW_MARGIN_MM;
        let mut contour = vec![
            [q[0] - g, q[1] - g],
            [q[2] + g, q[1] - g],
            [q[2] + g, q[3] + g],
            [q[0] - g, q[3] + g],
        ];
        if missing < 0 {
            contour.reverse();
        }
        clip.push(contour);
    }
    clip
}

// The side of the rectangle `q` that the point `p` of its edge lies on, numbered
// counter-clockwise from the south side; a corner belongs to the side that begins there.
fn side_of(p: Point, q: [i64; 4]) -> Option<u8> {
    let within = q[0] <= p[0] && p[0] <= q[2] && q[1] <= p[1] && p[1] <= q[3];
    if !within {
        None
    } else if p[1] == q[1] && p[0] < q[2] {
        Some(0)
    } else if p[0] == q[2] && p[1] < q[3] {
        Some(1)
    } else if p[1] == q[3] && p[0] > q[0] {
        Some(2)
    } else if p[0] == q[0] && p[1] > q[1] {
        Some(3)
    } else {
        None
    }
}

// Closes an open stretch outside the cell `q`: from its last point out over the cell's line
// there, counter-clockwise round the cell a margin outside it, and back in to its first point.
// That is round the part of the cell on the stretch's left, its road side. Whatever the way
// round, the closing lies outside the cell, so it changes the winding of every point inside
// the cell by one number, which `known_winding` sets right. A stretch whose ends do not lie on
// the cell's lines (chains that do not link, which the block maker refuses before large land)
// is closed by one straight edge.
fn close_outside(contour: &mut Vec<Point>, q: [i64; 4]) {
    let (first, last) = (contour[0], contour[contour.len() - 1]);
    let (Some(from), Some(to)) = (side_of(last, q), side_of(first, q)) else {
        return;
    };
    let g = WINDOW_MARGIN_MM;
    let out = |p: Point, side: u8| match side {
        0 => [p[0], q[1] - g],
        1 => [q[2] + g, p[1]],
        2 => [p[0], q[3] + g],
        _ => [q[0] - g, p[1]],
    };
    // the corner after each side, and how far along its side a point lies
    let corners = [
        [q[2] + g, q[1] - g],
        [q[2] + g, q[3] + g],
        [q[0] - g, q[3] + g],
        [q[0] - g, q[1] - g],
    ];
    let along = |p: Point, side: u8| match side {
        0 => p[0] - q[0],
        1 => p[1] - q[1],
        2 => q[2] - p[0],
        _ => q[3] - p[1],
    };
    contour.push(out(last, from));
    if from != to || along(first, to) <= along(last, from) {
        let mut side = from;
        loop {
            contour.push(corners[side as usize]);
            side = (side + 1) % 4;
            if side == to {
                break;
            }
        }
    }
    contour.push(out(first, to));
}

// Whether the edge from `a` to `b` has a point strictly inside the rectangle `q`. Exact: the
// stretch of the edge inside is kept as two fractions. `O(1)`.
fn meets_inside(a: Point, b: Point, q: [i64; 4]) -> bool {
    // the edge is `a + t (b - a)` for `t` from `lo` to `hi`, each a numerator over a
    // positive denominator
    let (mut lo, mut hi) = ((0i128, 1i128), (1i128, 1i128));
    let less = |x: (i128, i128), y: (i128, i128)| x.0 * y.1 < y.0 * x.1;
    for axis in 0..2 {
        let (p, d) = (i128::from(a[axis]), i128::from(b[axis] - a[axis]));
        let (least, most) = (i128::from(q[axis]), i128::from(q[axis + 2]));
        if d == 0 {
            if p <= least || p >= most {
                return false;
            }
            continue;
        }
        // `least < p + t d < most`
        let (enter, leave) = if d > 0 {
            ((least - p, d), (most - p, d))
        } else {
            ((p - most, -d), (p - least, -d))
        };
        if less(lo, enter) {
            lo = enter;
        }
        if less(leave, hi) {
            hi = leave;
        }
    }
    less(lo, hi)
}

// A point of the cell `q` at which the winding of large land's loops is known: twice its
// coordinates, the direction of a vanishing step it is moved by, and the winding there.
//
// Beside an edge of the cell's own curb, on the edge's right, lies large land: winding 0.
// A cell with no curb edge inside it has one winding all over: 1 when a closed block's ring,
// or road land inside a closed block, runs through it or a closed block holds its middle (it
// is closed blocks and the road land between them, a town's inside), else 0 (open land:
// nothing as wide as a cell is road land).
fn known_winding(own: &[&Stretch], rings: &[&Loop], q: [i64; 4]) -> (Point, Point, i64) {
    let inside =
        |m: Point| 2 * q[0] < m[0] && m[0] < 2 * q[2] && 2 * q[1] < m[1] && m[1] < 2 * q[3];
    for s in own {
        for edge in 0..s.edges.len() {
            let (a, b) = (s.points[edge], s.end(edge));
            let middle = [a[0] + b[0], a[1] + b[1]];
            if inside(middle) {
                return (middle, [b[1] - a[1], a[0] - b[0]], 0);
            }
        }
    }
    let middle = [q[0] + q[2], q[1] + q[3]];
    let held = rings.iter().any(|l| {
        let n = l.points.len();
        let at = [middle[0].div_euclid(2), middle[1].div_euclid(2)];
        (0..n).any(|i| meets_inside(l.points[i], l.points[(i + 1) % n], q))
            || (l.class == LoopClass::ClosedBlock
                && point_in_polygon(&l.points, at) != Place::Outside)
    });
    (middle, [0, 0], i64::from(held))
}

// The winding number of the closed `contours` about the point `at / 2 + e * shift` for a
// vanishing `e > 0`: `at` is given as twice its coordinates, so the middle of an edge is
// exact, and `shift` moves the point off an edge it lies on. Integers only: each test is
// decided at the point itself and, on a tie, by the shift. `O(n)` for `n` contour edges.
pub(super) fn winding_about<C: AsRef<[Point]>>(contours: &[C], at: Point, shift: Point) -> i64 {
    // whether a vertex lies on or below the point's height
    let below = |v: Point| v[1] < at[1] || (v[1] == at[1] && shift[1] >= 0);
    let mut winding = 0;
    for contour in contours {
        let contour = contour.as_ref();
        let n = contour.len();
        for i in 0..n {
            let (p, r) = (contour[i], contour[(i + 1) % n]);
            let (a, b) = ([2 * p[0], 2 * p[1]], [2 * r[0], 2 * r[1]]);
            let (from, to) = (below(a), below(b));
            if from == to {
                continue;
            }
            // the point's side of the edge: left of an edge that runs up past it, one more
            // turn; right of one that runs down, one less
            let d = sub(b, a);
            let side = match cross(d, sub(at, a)) {
                0 => cross(d, shift),
                side => side,
            };
            if from && side > 0 {
                winding += 1;
            } else if !from && side < 0 {
                winding -= 1;
            }
        }
    }
    winding
}

// What a part's labels are read from: the curb's edges near the cell, the stretches they are
// edges of, and the stretch each open stretch runs on into.
pub(super) struct Read<'a> {
    pub(super) pieces: &'a [Piece],
    pub(super) stretches: &'a [&'a Stretch],
    pub(super) follower: &'a [Option<u32>],
    pub(super) corners: &'a [CornerEnd],
}

// The crossing side of a corner across a line (round CL2): its run `run` in stretch `t` keeps
// the key of its crossing at `crossing` wherever the corner's land ends it, and a stretch of
// another cell (`foreign`) gives the corner's block no passes.
pub(super) struct CornerEnd {
    t: u32,
    run: u32,
    crossing: Point,
    foreign: bool,
}

impl CornerEnd {
    /// The crossing sides of the corners of `corners` that the cell `cell` takes part in, as it
    /// reads them, `cell_of` the cell of each stretch. `O(k)`.
    pub(super) fn all(corners: &[Corner], cell_of: &[Cell], cell: Cell) -> Vec<CornerEnd> {
        (corners.iter())
            .filter(|k| k.q == cell || k.n == cell)
            .map(|k| CornerEnd {
                t: k.t,
                run: k.x_run,
                crossing: k.crossing,
                foreign: cell_of[k.t as usize] != cell,
            })
            .collect()
    }
}

impl Read<'_> {
    // The corner whose crossing side edge `edge` of stretch `s` is.
    fn corner_of(&self, s: u32, edge: usize) -> Option<&CornerEnd> {
        let run = self.stretches[s as usize].edges[edge].run;
        self.corners.iter().find(|k| k.t == s && k.run == run)
    }

    fn stretch(&self, piece: &Piece) -> &Stretch {
        self.stretches[piece.s as usize]
    }

    fn kind(&self, piece: &Piece) -> EdgeKind {
        self.stretch(piece).edges[piece.edge as usize].kind
    }

    // Whether the curb edges `x` and `y` (each a stretch and its edge) are of one run: in one
    // stretch by the run's number; across a cell's line where the one stretch runs on into
    // the other without a change of kind.
    fn one_run(&self, x: (u32, u32), y: (u32, u32)) -> bool {
        let runs_on = |x: (u32, u32), y: (u32, u32)| {
            let (s, t) = (self.stretches[x.0 as usize], self.stretches[y.0 as usize]);
            x.1 as usize + 1 == s.edges.len()
                && y.1 == 0
                && self.follower[x.0 as usize] == Some(y.0)
                && s.edges[x.1 as usize].kind == t.edges[0].kind
        };
        if x.0 == y.0 {
            let s = self.stretches[x.0 as usize];
            s.edges[x.1 as usize].run == s.edges[y.1 as usize].run
        } else {
            runs_on(x, y) || runs_on(y, x)
        }
    }
}

// One ring of a part of a cell's region with what each edge runs along, chain pieces joined
// again and land runs thinned. The land is on the left: the outer ring runs counter-clockwise,
// a hole clockwise.
pub(super) struct PartRing {
    pub(super) points: Vec<Point>,
    pub(super) along: Vec<Along>,
}

// One connected part of a cell's region: its outer ring and its holes.
pub(super) struct Part {
    pub(super) rings: Vec<PartRing>,
    q: [i64; 4],
}

impl PartRing {
    // Labels the ring's edges, joins neighbouring edges on one chain piece, and thins the runs
    // of rear edges by the rear sag and the runs on a cell line to their ends.
    pub(super) fn read(
        outline: &[Point],
        pieces: &[Piece],
        lookup: &Lookup,
        q: [i64; 4],
    ) -> PartRing {
        let n = outline.len();
        let mut along: Vec<Along> = Vec::with_capacity(n);
        for i in 0..n {
            let (p, next) = (outline[i], outline[(i + 1) % n]);
            // An exact piece before one within the rounding; among equals the smaller by its
            // coordinates, so that no id decides.
            let mut best: Option<(bool, Point, Point, u32)> = None;
            for index in lookup.near(p) {
                let piece = &pieces[index as usize];
                if let Some(exact) = lies_on(p, next, piece) {
                    let candidate = (!exact, piece.a, piece.b, index);
                    if best.is_none_or(|b| candidate < b) {
                        best = Some(candidate);
                    }
                }
            }
            along.push(match best {
                Some((_, _, _, index)) => Along::Chain(index),
                None => on_line(p, next, q).map_or(Along::Rear, Along::Line),
            });
        }
        // Start where the kind of edge changes, so that no run passes the end of the list. A
        // ring with one kind only is all rear (a hole round land out of reach) and is thinned
        // from its first vertex, its smallest.
        let start = (0..n)
            .find(|&i| along[(i + n - 1) % n] != along[i])
            .unwrap_or(0);
        let mut ring = PartRing {
            points: Vec::with_capacity(n),
            along: Vec::with_capacity(n),
        };
        let mut run: Vec<Point> = Vec::new();
        let mut keep: Vec<u32> = Vec::new();
        let mut first = start;
        while first < start + n {
            let what = along[first % n];
            let mut end = first + 1;
            while end < start + n && along[end % n] == what {
                end += 1;
            }
            run.clear();
            run.extend((first..=end).map(|i| outline[i % n]));
            keep.clear();
            match what {
                // edges on one chain piece are that piece's one edge again
                Along::Chain(_) => keep.extend([0, (end - first) as u32]),
                Along::Line(_) => thin_run(&run, 0, false, false, &mut keep),
                Along::Rear => thin_run(&run, REAR_SAG_MM, false, false, &mut keep),
            }
            for &i in &keep[..keep.len() - 1] {
                ring.points.push(run[i as usize]);
                ring.along.push(what);
            }
            first = end;
        }
        ring
    }

    // Round S1, fix F (`docs/parcels.md` section 3.5, step 3): needles thinner than a metre
    // leave the ring. A needle is a run where the ring turns back on itself: an edge in, a tip
    // of edges together shorter than `NEEDLE_MM` (none at a single vertex) and an edge out,
    // the two running opposite ways (`dot < 0`), with the far end of the shorter of the two
    // within `NEEDLE_MM` of the longer one's line (section 3.10's needle test, round F6, with a
    // metre for the take-out seam's 10 mm). The tip's vertices are dropped and the edge in runs
    // to the edge out's end, labelled as the longer of the two: a slit into the land is closed,
    // a spike of land cut off. Only land edges (a cell's line, a rear) take part, so no street
    // edge or side end moves; a ring that the drops would leave not simple keeps its needles.
    // `O(m^2)` for the ring's `m` vertices at worst, and the exact test once where one dropped.
    fn drop_needles(&mut self) {
        let w2 = i128::from(NEEDLE_MM) * i128::from(NEEDLE_MM);
        let mut points = self.points.clone();
        let mut along = self.along.clone();
        let mut dropped = false;
        let (mut j, mut quiet) = (0, 0);
        while points.len() >= 4 && quiet < points.len() {
            let m = points.len();
            let land = |e: usize| !matches!(along[e % m], Along::Chain(_));
            // the tip runs from vertex `j` to vertex `j + t`: its `t` edges, all land, together
            // shorter than a metre (each length floored to the millimetre)
            let (mut t, mut tip) = (0, 0);
            while t + 5 <= m && land(j + t) {
                let l = isqrt(len2(sub(points[(j + t + 1) % m], points[(j + t) % m])) as u128);
                if tip + l as i64 >= NEEDLE_MM {
                    break;
                }
                tip += l as i64;
                t += 1;
            }
            let i = (j + m - 1) % m;
            let (k, o) = ((j + t) % m, (j + t + 1) % m);
            let (u, v, x, w) = (points[i], points[j], points[k], points[o]);
            let (d1, d2) = (sub(v, u), sub(w, x));
            let near = |a: Point, b: Point, p: Point| {
                let d = sub(b, a);
                let c = cross(d, sub(p, a));
                c * c <= w2 * len2(d)
            };
            let longer_in = len2(d1) >= len2(d2);
            let needle = land(i)
                && land(k)
                && dot(d1, d2) < 0
                && if longer_in {
                    near(u, v, w)
                } else {
                    near(x, w, u)
                };
            if !needle {
                j = (j + 1) % m;
                quiet += 1;
                continue;
            }
            // edge `i` now runs from `u` to `w`; the tip's vertices `j ..= k` go
            along[i] = if longer_in { along[i] } else { along[k] };
            let gone = |q: usize| (q + m - j) % m <= t;
            let mut q = 0;
            points.retain(|_| {
                q += 1;
                !gone(q - 1)
            });
            let mut q = 0;
            along.retain(|_| {
                q += 1;
                !gone(q - 1)
            });
            let before = (0..i).filter(|&q| gone(q)).count();
            j = i - before;
            dropped = true;
            quiet = 0;
        }
        if dropped && is_simple(&points) {
            self.points = points;
            self.along = along;
        }
    }

    pub(super) fn chain<'a>(&self, edge: usize, pieces: &'a [Piece]) -> Option<&'a Piece> {
        match self.along[edge] {
            Along::Chain(index) => Some(&pieces[index as usize]),
            _ => None,
        }
    }

    fn kind(&self, edge: usize, read: &Read) -> EdgeKind {
        self.chain(edge, read.pieces)
            .map_or(EdgeKind::Land, |piece| read.kind(piece))
    }

    // Every chain piece on the ring.
    fn chains<'a>(&'a self, pieces: &'a [Piece]) -> impl Iterator<Item = &'a Piece> + 'a {
        (0..self.points.len()).filter_map(|e| self.chain(e, pieces))
    }
}

// The vertices of `outline` (counter-clockwise, `land` flagging its land edges) that the needle
// drop of round S1 keeps (`PartRing::drop_needles`), by their index: the town's review
// (`docs/parcels.md` 20.24, row 3) applies it to a saved block's outline.
#[cfg(test)]
pub(in crate::simulation::parcels) fn needles_dropped(outline: &[Point], land: &[bool]) -> Vec<usize> {
    let mut ring = PartRing {
        points: outline.to_vec(),
        along: (land.iter())
            .map(|&l| if l { Along::Rear } else { Along::Chain(0) })
            .collect(),
    };
    ring.drop_needles();
    (ring.points.iter())
        .map(|p| outline.iter().position(|q| q == p).unwrap())
        .collect()
}

// Round P74-B1's report-only count of the holes `Part::read` drops, over the process (test
// builds only): those no wider than the overlay's rounding, and those the rear sag thins to
// nothing (wider than the rounding, as the first are not read). The records print it.
#[cfg(any(test, feature = "test-support"))]
static HOLES_DROPPED: [std::sync::atomic::AtomicU64; 2] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2];

#[cfg(any(test, feature = "test-support"))]
fn count_hole_dropped(thinned: bool) {
    HOLES_DROPPED[usize::from(thinned)].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// Test only: the holes [`Part::read`] dropped in this process so far, as no wider than the
/// overlay's rounding and as thinned to nothing by the rear sag (round P74-B1, report only).
#[cfg(any(test, feature = "test-support"))]
pub fn holes_dropped() -> [u64; 2] {
    HOLES_DROPPED.each_ref().map(|n| n.load(std::sync::atomic::Ordering::Relaxed))
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    // A test's switch: `Part::read` reads every hole as before round P74-B1 (fix (i) off), so
    // that a gesture on a case it mends makes its defect again (round P74-B2's refusal).
    static EVERY_HOLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Test only: with `on`, [`Part::read`] on this thread reads every hole, as before round
/// P74-B1 (its fix (i) off), so that the cases it mends make their defects again.
#[cfg(any(test, feature = "test-support"))]
pub fn read_every_hole(on: bool) {
    EVERY_HOLE.with(|k| k.set(on));
}

// Whether a hole is the integer overlay's rounding (round P74-B1): its mean width, twice its
// area over its perimeter, is at most `COVER_TOLERANCE_MM` (the perimeter summed from the
// edges' lengths rounded to the millimetre, as rule PF1-b's sliver measures it). Integers only.
// `O(n)` for its `n` vertices.
fn rounding_hole(hole: &[Point]) -> bool {
    let perimeter: i128 = (0..hole.len())
        .map(|i| i128::from(round_len(len2(sub(hole[(i + 1) % hole.len()], hole[i])))))
        .sum();
    twice_area(hole).abs() <= i128::from(COVER_TOLERANCE_MM) * perimeter
}

impl Part {
    // Round P74-B1 (`docs/parcels.md` section 3.6): a hole of the overlay's rounding is no
    // hole. A hole no wider on average than the cover tolerance (`rounding_hole`) is not read,
    // and one that the rear sag and the needle drop thin to fewer than three points or to no
    // area is dropped, so the part is its outer ring and its other holes. Besides the rings
    // read, `O(n_h)` for each hole's `n_h` vertices; no allocation added.
    pub(super) fn read(shape: &Shape, pieces: &[Piece], lookup: &Lookup, q: [i64; 4]) -> Part {
        let mut rings = Vec::with_capacity(1 + shape.holes.len());
        #[cfg(any(test, feature = "test-support"))]
        let every_hole = EVERY_HOLE.with(|k| k.get());
        #[cfg(not(any(test, feature = "test-support")))]
        let every_hole = false;
        for (i, outline) in std::iter::once(&shape.outer).chain(&shape.holes).enumerate() {
            let hole = i > 0 && !every_hole;
            if hole && rounding_hole(outline) {
                #[cfg(any(test, feature = "test-support"))]
                count_hole_dropped(false);
                continue;
            }
            let mut ring = PartRing::read(outline, pieces, lookup, q);
            ring.drop_needles();
            if hole && (ring.points.len() < 3 || twice_area(&ring.points) == 0) {
                #[cfg(any(test, feature = "test-support"))]
                count_hole_dropped(true);
                continue;
            }
            rings.push(ring);
        }
        Part { rings, q }
    }

    pub(super) fn has_street(&self, read: &Read) -> bool {
        self.rings
            .iter()
            .any(|ring| (0..ring.points.len()).any(|e| ring.kind(e, read) == EdgeKind::Street))
    }

    // The owners of the chain sections on the part's rings.
    pub(super) fn owners(&self, read: &Read) -> Vec<PieceId> {
        let mut owners: Vec<PieceId> = self
            .rings
            .iter()
            .flat_map(|ring| ring.chains(read.pieces))
            .flat_map(|piece| read.stretch(piece).edges[piece.edge as usize].sections)
            .map(|section| section.owner)
            .collect();
        owners.sort_unstable();
        owners.dedup();
        owners
    }

    // The outer street corners on the part's rings (section 3.9, round P80), as `Land::corners`
    // has them: the rings run with the land on the left, a rounding from its first vertex to
    // its last. A ring's vertex is a sample of the corner section of the curb edge's chain edge
    // that ends or begins at it, read on the edge before it and the one after it: at the curb
    // edge's start the first chain edge it stands for, at its end the last. A vertex inside a
    // curb edge (where the land leaves the curb) is no sample. `O(n)` for the rings' `n`
    // vertices (`ring_corners`).
    pub(super) fn corners(&self, read: &Read) -> Vec<[Point; 2]> {
        let mut out = Vec::new();
        for ring in &self.rings {
            let n = ring.points.len();
            let at_end = |e: usize, v: Point| {
                let piece = ring.chain(e, read.pieces)?;
                let sections = &read.stretch(piece).edges[piece.edge as usize].sections;
                let section = if v == piece.a {
                    sections[0]
                } else if v == piece.b {
                    sections[1]
                } else {
                    return None;
                };
                section.corner.then_some(section)
            };
            let sample = |i: usize| {
                let v = ring.points[i];
                at_end((i + n - 1) % n, v).or_else(|| at_end(i, v))
            };
            out.extend(
                (ring_corners(n, sample).into_iter())
                    .map(|[i, j]| [ring.points[i], ring.points[j]]),
            );
        }
        out
    }

    // The part's rings with their kinds and sides, the sides with their keys, and the fold of
    // those keys. The block's own key is set by the caller, which knows the cell's other
    // parts.
    pub(super) fn land(
        &self,
        ends_on: Ends,
        read: &Read,
    ) -> Result<(Vec<LandRing>, Vec<StreetSide>, u64), DefectCause> {
        // every pass of the part: the passes of the chain edges that lie on its rings
        let mut passes: Vec<Pass> = Vec::new();
        for piece in self.rings.iter().flat_map(|ring| ring.chains(read.pieces)) {
            // a corner's crossing side in the cell across the line counts for that cell
            if (read.corner_of(piece.s, piece.edge as usize)).is_some_and(|k| k.foreign) {
                continue;
            }
            let s = read.stretch(piece);
            let [lo, hi] = s.edges[piece.edge as usize].passes;
            passes.extend(&s.passes[lo as usize..hi as usize]);
        }
        passes.sort_unstable();
        passes.dedup();

        let mut rings: Vec<LandRing> = Vec::with_capacity(self.rings.len());
        let mut ends: Vec<[SideEnd; 2]> = Vec::new();
        // per side, the centre of the turning circle whose rim it is
        let mut rims: Vec<Option<Point>> = Vec::new();
        let rim_of = |(s, edge): (u32, u32)| {
            read.stretches[s as usize].edges[edge as usize].sections[0].centre()
        };
        for ring in &self.rings {
            let n = ring.points.len();
            let kinds: Vec<EdgeKind> = (0..n).map(|e| ring.kind(e, read)).collect();
            // the curb edge a street edge lies on: its stretch and the stretch's edge
            let on = |e: usize| {
                ring.chain(e % n, read.pieces)
                    .filter(|_| kinds[e % n] == EdgeKind::Street)
                    .map(|piece| (piece.s, piece.edge))
            };
            // whether two outline edges are of one street side, or both of none
            let same = |e: usize, f: usize| match (on(e), on(f)) {
                (None, None) => true,
                (Some(x), Some(y)) => read.one_run(x, y),
                _ => false,
            };
            let mut edge_side = vec![NO_SIDE; n];
            let Some(start) = (0..n).find(|&e| !same(e + n - 1, e)) else {
                // One run all round: a street side that is a whole loop (the outer curb of a
                // ring road), which can only be a hole of the part. It is closed, and both
                // its keys name the smallest node on that loop, as a closed block's closed
                // side does. A ring without a street edge has no side.
                if let Some((s, _)) = on(0) {
                    edge_side.fill(ends.len() as u32);
                    let node = read.stretches[s as usize].smallest_node;
                    ends.push([SideEnd::Node(node_key(node, Role::Closed, 0)); 2]);
                    rims.push(None);
                }
                rings.push(LandRing {
                    points: ring.points.clone(),
                    kinds,
                    edge_side,
                });
                continue;
            };
            let mut first = start;
            while first < start + n {
                let mut end = first + 1;
                while end < start + n && same(end - 1, end) {
                    end += 1;
                }
                if let Some(edge) = on(first) {
                    rims.push(rim_of(edge));
                    for e in first..end {
                        edge_side[e % n] = ends.len() as u32;
                    }
                    let side_end = |e: usize, starts: bool| {
                        self.side_end(ring, e % n, starts, ends_on, read, &passes)
                    };
                    ends.push([side_end(first, true)?, side_end(end - 1, false)?]);
                }
                first = end;
            }
            rings.push(LandRing {
                points: ring.points.clone(),
                kinds,
                edge_side,
            });
        }

        // Ends on a cell line are ranked among the block's ends of one role on one cell edge,
        // by position.
        let mut on_lines: Vec<(u8, u8, i32, i64)> = ends
            .iter()
            .flatten()
            .filter_map(|end| match *end {
                SideEnd::Line(role, axis, line, _, at) => Some((role as u8, axis, line, at)),
                SideEnd::Node(_) | SideEnd::Point(_) => None,
            })
            .collect();
        on_lines.sort_unstable();
        let key = |end: SideEnd| match end {
            SideEnd::Node(key) | SideEnd::Point(key) => key,
            SideEnd::Line(role, axis, line, cell_along, at) => {
                let group = on_lines.partition_point(|e| *e < (role as u8, axis, line, i64::MIN));
                let rank = on_lines.partition_point(|e| *e < (role as u8, axis, line, at)) - group;
                line_key(axis, line, cell_along, role, rank as u32)
            }
        };
        let sides: Vec<StreetSide> = ends
            .iter()
            .zip(rims)
            .map(|(&[start, end], rim)| StreetSide {
                start_key: key(start),
                end_key: key(end),
                dead_end: false,
                rim,
            })
            .collect();
        let mut end_keys: Vec<u64> = sides
            .iter()
            .flat_map(|s| [s.start_key, s.end_key])
            .collect();
        Ok((rings, sides, fold(&mut end_keys)))
    }

    // The end of a street side at the start of edge `e` of `ring` (the side starts there) or
    // at its end (the side ends there). The ring runs against the chain: a side starts where
    // its chain run ends. The end is a node's when the ring reaches the end of the curb's run
    // there; a run that a cell's line only cuts does not end, and the side's end then lies on
    // that line, as it must wherever it is no node's.
    fn side_end(
        &self,
        ring: &PartRing,
        e: usize,
        starts: bool,
        ends_on: Ends,
        read: &Read,
        passes: &[Pass],
    ) -> Result<SideEnd, DefectCause> {
        let n = ring.points.len();
        let p = if starts {
            ring.points[e]
        } else {
            ring.points[(e + 1) % n]
        };
        let piece = ring
            .chain(e, read.pieces)
            .ok_or(DefectCause::SideEndUnanchored)?;
        let (s, edge) = (read.stretch(piece), piece.edge as usize);
        // the curb's vertex on that side of the chain edge, and whether its run ends there
        let (vertex, run_ends) = if starts {
            (s.end(edge), s.run_ends_after(edge))
        } else {
            (s.points[edge], s.run_starts_at(edge))
        };
        // a turning circle's rim has the cap's roles, as the road's two sides end at its node too
        let role = match (starts, s.edges[edge].sections[0].rim.is_some()) {
            (true, false) => Role::Start,
            (false, false) => Role::End,
            (true, true) => Role::CapStart,
            (false, true) => Role::CapEnd,
        };
        if p == vertex && run_ends {
            let (node, pass) = s.end_of_run(edge, !starts);
            return Ok(SideEnd::Node(node_key(node, role, visit(passes, pass))));
        }
        let point = SideEnd::Point(mix(mix(p[0] as u64) ^ p[1] as u64));
        let cell = match ends_on {
            Ends::Points => return Ok(point),
            Ends::Lines(cell) | Ends::LinesThenPoints(cell) => cell,
        };
        let q = self.q;
        let line_of = |p: Point| {
            [
                (0u8, q[0], cell.0, cell.1),
                (0, q[2], cell.0 + 1, cell.1),
                (1, q[1], cell.1, cell.0),
                (1, q[3], cell.1 + 1, cell.0),
            ]
            .into_iter()
            .find(|&(axis, at, _, _)| p[axis as usize] == at)
            .map(|(axis, _, line, along)| {
                SideEnd::Line(role, axis, line, along, p[1 - axis as usize])
            })
        };
        // an end on none of the lines on the crossing side of a corner is where the corner's
        // land ends it: it keeps the key of the side's crossing of the line
        let end = (line_of(p))
            .or_else(|| (read.corner_of(piece.s, edge)).and_then(|k| line_of(k.crossing)));
        match (end, ends_on) {
            (Some(end), _) => Ok(end),
            (None, Ends::LinesThenPoints(_)) => Ok(point),
            (None, _) => Err(DefectCause::SideEndUnanchored),
        }
    }
}

// The line of the rectangle `q` that both `p` and `next` lie on, numbered west, east, south,
// north.
fn on_line(p: Point, next: Point, q: [i64; 4]) -> Option<u8> {
    [(0, q[0]), (0, q[2]), (1, q[1]), (1, q[3])]
        .iter()
        .position(|&(axis, at)| p[axis] == at && next[axis] == at)
        .map(|line| line as u8)
}
