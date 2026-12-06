// SPDX-License-Identifier: GPL-3.0-or-later

//! Large land (`docs/parcels.md` section 3.5): the land beside roads that no closed block
//! holds, made into blocks by reach, one world cell at a time.
//!
//! For a cell `Q`: every street edge and curb return of a large-land loop lays an **apron** on
//! its land side, as deep as the reach and half a metre. The cell's region is the union of the
//! aprons, cut to `Q`, less the road land and the closed blocks. Each connected part with a
//! street edge is a block. Its edges that lie on a chain take the chain's kind and side; all
//! others are land edges: the rear, the end edges, the cell's lines. A part that goes round a
//! hole (road land with reach all round it, or land out of reach) is cut along a line through
//! the hole (`holes`).
//!
//! Road land and closed blocks are taken away in one step: with the non-zero winding rule the
//! large-land loops alone say it. An island loop runs counter-clockwise round road land and
//! everything inside it (winding 1); a large ring runs clockwise round its land (winding back
//! to 0). A closed block's ring is left out, so its inside keeps the winding of the island
//! round it.

use super::super::geom::{cross, dot, isqrt, len2, round_inward, sub, twice_area};
use super::super::types::{EdgeKind, NO_SIDE, Point, StreetSide};
use super::chains::{Gathered, Pass};
use super::closed::{end_of_run, finish};
use super::holes::{Land, LandRing, cut_holes};
use super::keys::{Role, fold, large_block_key, line_key, node_key, visit};
use super::loops::{Loop, LoopClass, Traced, bounds_of, thin_run};
use super::overlay::{Shape, difference, intersection};
use super::{
    APRON_DEPTH_MM, BlockLand, Defect, DefectCause, REAR_SAG_MM, RoadBlock, WORLD_CELL_MM,
    WorldFrame,
};
use crate::simulation::network::roadbed::PieceId;
use rayon::prelude::*;

// How far beyond the cell the loops are read: any margin does, since the region lies in the
// cell; a metre keeps every edge that touches the cell's lines.
const WINDOW_MARGIN_MM: i64 = 1_000;
// Side of the cells in which a cell's chain edges are looked up by place.
const LOOKUP_CELL_MM: i64 = 8_000;

/// An apron and a cell it touches: the cell, the loop (an index into the large-land loops) and
/// the loop's edge.
pub(super) type Source = ((i32, i32), u32, u32);

/// Every apron of the large-land loop `l` with the cells its bounding box shares area with,
/// as `(cell, edge)`, appended to `out` in the order of the edges. `O(n + cells touched)` for
/// the loop's `n` edges.
pub(super) fn loop_sources(l: &Loop, world: &WorldFrame, out: &mut Vec<((i32, i32), u32)>) {
    let mut shape: Vec<Point> = Vec::new();
    for edge in 0..l.edges.len() {
        if !has_apron(l, edge) {
            continue;
        }
        shape.clear();
        apron(l, edge, &[], &mut shape);
        corner_triangle(l, edge, &mut shape);
        let b = bounds_of(&shape);
        let lo = [b[0].max(world.origin[0]), b[1].max(world.origin[1])];
        let hi = [b[2].min(world.far[0]) - 1, b[3].min(world.far[1]) - 1];
        if lo[0] > hi[0] || lo[1] > hi[1] {
            continue;
        }
        let (first, last) = (world.cell_of(lo), world.cell_of(hi));
        for i in first.0..=last.0 {
            for j in first.1..=last.1 {
                out.push(((i, j), edge as u32));
            }
        }
    }
}

/// The blocks of all large land, cell by cell in ascending order of the cells, and the land
/// that gave none.
///
/// A cell is worked when an apron touches it. Cells are independent and are worked in parallel;
/// the result is in the cells' order. The cost per cell is stated at [`cell_blocks`].
pub(super) fn large_land(
    traced: &Traced,
    gathered: &Gathered,
    world: &WorldFrame,
) -> (Vec<RoadBlock>, Vec<Defect>) {
    let large: Vec<&Loop> = traced
        .loops
        .iter()
        .filter(|l| matches!(l.class, LoopClass::Island | LoopClass::LargeRing))
        .collect();
    // every apron with the cells its bounding box shares area with
    let mut sources: Vec<Source> = Vec::new();
    let mut of_loop: Vec<((i32, i32), u32)> = Vec::new();
    for (index, l) in large.iter().enumerate() {
        of_loop.clear();
        loop_sources(l, world, &mut of_loop);
        sources.extend(
            of_loop
                .iter()
                .map(|&(cell, edge)| (cell, index as u32, edge)),
        );
    }
    sources.sort_unstable();
    let cells: Vec<&[Source]> = sources.chunk_by(|a, b| a.0 == b.0).collect();
    let made: Vec<(Vec<RoadBlock>, Vec<Defect>)> = crate::thread_pools::install(|| {
        cells
            .par_iter()
            .map(|sources| cell_blocks(sources[0].0, sources, &large, gathered, world))
            .collect()
    });
    let mut blocks = Vec::new();
    let mut defects = Vec::new();
    for (b, d) in made {
        blocks.extend(b);
        defects.extend(d);
    }
    (blocks, defects)
}

fn has_apron(l: &Loop, edge: usize) -> bool {
    matches!(l.edges[edge].kind, EdgeKind::Street | EdgeKind::CurbReturn)
}

// `n / d` rounded to the nearest whole number, a half away from zero; `d > 0`.
fn round_div(n: i128, d: i128) -> i64 {
    let q = (2 * n.abs() + d) / (2 * d);
    (if n < 0 { -q } else { q }) as i64
}

/// The apron's depth along the land side of the chain edge from `a` to `b` (the road is on its
/// left, so the land is on its right): [`APRON_DEPTH_MM`] along the right normal, each
/// component rounded to the nearest millimetre, the edge's length taken to `2^-16` mm.
fn apron_reach(a: Point, b: Point) -> Point {
    let d = sub(b, a);
    let len16 = isqrt((len2(d) as u128) << 32) as i128;
    let scaled = |v: i64| round_div((i128::from(v) * i128::from(APRON_DEPTH_MM)) << 16, len16);
    [scaled(d[1]), scaled(-d[0])]
}

// The apron of loop edge `edge`, counter-clockwise: the chain edge backwards (so the land is on
// the left), through `splits` (the vertices the edge is given on the cell's lines, in the
// chain's order), then its far side.
fn apron(l: &Loop, edge: usize, splits: &[Point], out: &mut Vec<Point>) {
    let (a, b) = (l.points[edge], l.points[(edge + 1) % l.points.len()]);
    let r = apron_reach(a, b);
    out.push(b);
    out.extend(splits.iter().rev());
    out.extend([a, [a[0] + r[0], a[1] + r[1]], [b[0] + r[0], b[1] + r[1]]]);
}

// Where edge `edge` and the next both have aprons and the chain turns towards the road between
// them (away from the land), the triangle that fills the gap between the two aprons, appended
// to `out` counter-clockwise. Nothing otherwise.
fn corner_triangle(l: &Loop, edge: usize, out: &mut Vec<Point>) {
    let n = l.points.len();
    let next = (edge + 1) % n;
    if !has_apron(l, next) {
        return;
    }
    let (a, v, w) = (l.points[edge], l.points[next], l.points[(next + 1) % n]);
    if cross(sub(v, a), sub(w, v)) <= 0 {
        return;
    }
    let (r1, r2) = (apron_reach(a, v), apron_reach(v, w));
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

// A cell's rectangle `[x0, y0, x1, y1]`, cut to the world.
fn cell_rectangle(cell: (i32, i32), world: &WorldFrame) -> [i64; 4] {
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
fn line_splits(a: Point, b: Point, q: [i64; 4], out: &mut Vec<Point>) {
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

// One vertex of a loop read through a window: the point, and the loop edge that starts at it,
// or `NO_EDGE` when the edge to the next vertex is a shortcut outside the window.
type WindowVertex = (Point, u32);
const NO_EDGE: u32 = u32::MAX;

/// Loop `l` as far as the window `w` needs it: every edge with a vertex inside the window is
/// kept whole, and each stretch that runs wholly on the far side of one of the window's four
/// lines is replaced by one straight edge on that same side. A point inside the window has the
/// same winding about the result as about the loop: a stretch and its shortcut lie in one half
/// plane that does not hold the point. `O(n)` for a loop of `n` vertices; empty when the loop
/// misses the window.
fn through_window(
    l: &Loop,
    w: [i64; 4],
    out: &mut Vec<WindowVertex>,
    spare: &mut Vec<WindowVertex>,
) {
    out.clear();
    out.extend(l.points.iter().enumerate().map(|(i, &p)| (p, i as u32)));
    let outside: [&dyn Fn(Point) -> bool; 4] =
        [&|p| p[0] < w[0], &|p| p[0] > w[2], &|p| p[1] < w[1], &|p| {
            p[1] > w[3]
        }];
    for out_of in outside {
        let n = out.len();
        if n == 0 || out.iter().all(|v| out_of(v.0)) {
            out.clear();
            return;
        }
        if !out.iter().any(|v| out_of(v.0)) {
            continue;
        }
        spare.clear();
        // a vertex beyond the line stays only beside one that is not
        let stays = |i: usize| {
            !out_of(out[i].0) || !out_of(out[(i + n - 1) % n].0) || !out_of(out[(i + 1) % n].0)
        };
        for (i, &(point, own)) in out.iter().enumerate() {
            if !stays(i) {
                continue;
            }
            // the edge from a kept vertex is the loop's own when the next vertex is kept too
            let edge = if stays((i + 1) % n) { own } else { NO_EDGE };
            spare.push((point, edge));
        }
        std::mem::swap(out, spare);
    }
}

// A piece of a chain edge as the cell's overlay was given it: from `a` to `b` in the chain's
// direction, of loop `l` (an index into the cell's loops) and its edge `edge`.
#[derive(Clone, Copy)]
struct Piece {
    a: Point,
    b: Point,
    l: u32,
    edge: u32,
}

// The cells' chain pieces by the lookup cells they pass, sorted.
struct Lookup {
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
    fn new(origin: Point, pieces: &[Piece]) -> Lookup {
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
enum Along {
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
}

/// The blocks of large land in world cell `cell`, given the aprons that touch it (`sources`:
/// the cell, a loop of `large` and its edge).
///
/// `O(L)` to read the large-land loops whose bounding boxes meet the cell through its window
/// (`L` their vertices: a loop that runs through many cells is walked once for each, which the
/// design's bound for a cell does not count; a store that works one cell must find a loop's
/// edges by place instead), then `O((A + P) log (A + P))` for the two overlays of `A` aprons and
/// `P` loop edges near the cell, `O(n c)` to label `n` outline edges against the `c` chain
/// pieces in their 8 m lookup cell, and `O(n^2)` for each outline's exact test. A part with a
/// hole costs what [`cut_holes`] states besides.
///
/// `large` may be any list of large-land loops that holds every loop whose bounding box meets
/// the cell's window and every loop of `sources`, in the order the whole list has them: no
/// other loop is read, and only the order of the loops decides between equals.
pub(super) fn cell_blocks(
    cell: (i32, i32),
    sources: &[Source],
    large: &[&Loop],
    gathered: &Gathered,
    world: &WorldFrame,
) -> (Vec<RoadBlock>, Vec<Defect>) {
    let q = cell_rectangle(cell, world);
    if q[0] >= q[2] || q[1] >= q[3] {
        return (Vec::new(), Vec::new());
    }
    let window = [
        q[0] - WINDOW_MARGIN_MM,
        q[1] - WINDOW_MARGIN_MM,
        q[2] + WINDOW_MARGIN_MM,
        q[3] + WINDOW_MARGIN_MM,
    ];
    let origin = [q[0], q[1]];

    // Road land and closed blocks: the loops through the window, each chain edge with its
    // vertices on the cell's lines.
    let mut clip: Vec<Vec<Point>> = Vec::new();
    let mut pieces: Vec<Piece> = Vec::new();
    let (mut read, mut spare) = (Vec::new(), Vec::new());
    let mut splits: Vec<Point> = Vec::new();
    for (index, l) in large.iter().enumerate() {
        let b = l.bounds;
        if b[0] > window[2] || b[2] < window[0] || b[1] > window[3] || b[3] < window[1] {
            continue;
        }
        through_window(l, window, &mut read, &mut spare);
        if read.len() < 3 {
            continue;
        }
        let mut contour = Vec::with_capacity(read.len() + 4);
        for (i, &(a, edge)) in read.iter().enumerate() {
            let b = read[(i + 1) % read.len()].0;
            contour.push(a);
            if edge == NO_EDGE {
                continue;
            }
            line_splits(a, b, q, &mut splits);
            let mut from = a;
            for &to in splits.iter().chain([&b]) {
                pieces.push(Piece {
                    a: from,
                    b: to,
                    l: index as u32,
                    edge,
                });
                from = to;
            }
            contour.extend(&splits);
        }
        clip.push(contour);
    }

    // The aprons, their curb sides through the same vertices on the cell's lines.
    let mut aprons: Vec<Vec<Point>> = Vec::with_capacity(sources.len());
    for &(_, index, edge) in sources {
        let l = large[index as usize];
        let (a, b) = (
            l.points[edge as usize],
            l.points[(edge as usize + 1) % l.points.len()],
        );
        line_splits(a, b, q, &mut splits);
        let mut shape = Vec::with_capacity(4 + splits.len());
        apron(l, edge as usize, &splits, &mut shape);
        aprons.push(shape);
        let mut triangle = Vec::new();
        corner_triangle(l, edge as usize, &mut triangle);
        if !triangle.is_empty() {
            aprons.push(triangle);
        }
    }
    let rectangle = vec![[q[0], q[1]], [q[2], q[1]], [q[2], q[3]], [q[0], q[3]]];
    let no_block = |cause, at| Defect {
        cause,
        at,
        owners: Vec::<PieceId>::new(),
    };
    let Some(reach) = intersection(origin, &aprons, &[rectangle]) else {
        return (
            Vec::new(),
            vec![no_block(DefectCause::LandOutOfRange, origin)],
        );
    };
    let reach: Vec<Vec<Point>> = reach
        .into_iter()
        .flat_map(|shape| std::iter::once(shape.outer).chain(shape.holes))
        .collect();
    let Some(region) = difference(origin, &reach, &clip) else {
        return (
            Vec::new(),
            vec![no_block(DefectCause::LandOutOfRange, origin)],
        );
    };

    let lookup = Lookup::new([window[0], window[1]], &pieces);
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
        if !part.has_street(&pieces, large) {
            continue;
        }
        let owners = part.owners(&pieces, large, gathered);
        let (rings, sides, folded) = match part.land(cell, &pieces, large, gathered) {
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
    (out, defects)
}

// One ring of a part of a cell's region with what each edge runs along, chain pieces joined
// again and land runs thinned. The land is on the left: the outer ring runs counter-clockwise,
// a hole clockwise.
struct PartRing {
    points: Vec<Point>,
    along: Vec<Along>,
}

// One connected part of a cell's region: its outer ring and its holes.
struct Part {
    rings: Vec<PartRing>,
    q: [i64; 4],
}

impl PartRing {
    // Labels the ring's edges, joins neighbouring edges on one chain piece, and thins the runs
    // of rear edges by the rear sag and the runs on a cell line to their ends.
    fn read(outline: &[Point], pieces: &[Piece], lookup: &Lookup, q: [i64; 4]) -> PartRing {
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

    fn chain<'a>(&self, edge: usize, pieces: &'a [Piece]) -> Option<&'a Piece> {
        match self.along[edge] {
            Along::Chain(index) => Some(&pieces[index as usize]),
            _ => None,
        }
    }

    fn kind(&self, edge: usize, pieces: &[Piece], large: &[&Loop]) -> EdgeKind {
        self.chain(edge, pieces).map_or(EdgeKind::Land, |piece| {
            large[piece.l as usize].edges[piece.edge as usize].kind
        })
    }

    // Every chain piece on the ring.
    fn chains<'a>(&'a self, pieces: &'a [Piece]) -> impl Iterator<Item = &'a Piece> + 'a {
        (0..self.points.len()).filter_map(|e| self.chain(e, pieces))
    }
}

impl Part {
    fn read(shape: &Shape, pieces: &[Piece], lookup: &Lookup, q: [i64; 4]) -> Part {
        Part {
            rings: std::iter::once(&shape.outer)
                .chain(&shape.holes)
                .map(|outline| PartRing::read(outline, pieces, lookup, q))
                .collect(),
            q,
        }
    }

    fn has_street(&self, pieces: &[Piece], large: &[&Loop]) -> bool {
        self.rings.iter().any(|ring| {
            (0..ring.points.len()).any(|e| ring.kind(e, pieces, large) == EdgeKind::Street)
        })
    }

    // The owners of the chain sections on the part's rings.
    fn owners(&self, pieces: &[Piece], large: &[&Loop], gathered: &Gathered) -> Vec<PieceId> {
        let mut owners: Vec<PieceId> = self
            .rings
            .iter()
            .flat_map(|ring| ring.chains(pieces))
            .flat_map(|piece| large[piece.l as usize].edges[piece.edge as usize].sections)
            .map(|section| gathered.sections[section as usize].owner)
            .collect();
        owners.sort_unstable();
        owners.dedup();
        owners
    }

    // The part's rings with their kinds and sides, the sides with their keys, and the fold of
    // those keys. The block's own key is set by the caller, which knows the cell's other
    // parts.
    fn land(
        &self,
        cell: (i32, i32),
        pieces: &[Piece],
        large: &[&Loop],
        gathered: &Gathered,
    ) -> Result<(Vec<LandRing>, Vec<StreetSide>, u64), DefectCause> {
        // every pass of the part: the passes of the chain edges that lie on its rings
        let mut passes: Vec<Pass> = Vec::new();
        for piece in self.rings.iter().flat_map(|ring| ring.chains(pieces)) {
            let l = large[piece.l as usize];
            let [lo, hi] = l.edges[piece.edge as usize].passes;
            passes.extend(&l.passes[lo as usize..hi as usize]);
        }
        passes.sort_unstable();
        passes.dedup();

        let mut rings: Vec<LandRing> = Vec::with_capacity(self.rings.len());
        let mut ends: Vec<[SideEnd; 2]> = Vec::new();
        for ring in &self.rings {
            let n = ring.points.len();
            let kinds: Vec<EdgeKind> = (0..n).map(|e| ring.kind(e, pieces, large)).collect();
            // the run a street edge belongs to: its loop and the loop's run
            let run_of = |e: usize| {
                ring.chain(e, pieces)
                    .filter(|_| kinds[e] == EdgeKind::Street)
                    .map(|piece| {
                        (
                            piece.l,
                            large[piece.l as usize].edges[piece.edge as usize].run,
                        )
                    })
            };
            let mut edge_side = vec![NO_SIDE; n];
            let Some(start) = (0..n).find(|&e| run_of((e + n - 1) % n) != run_of(e)) else {
                // One run all round: a street side that is a whole loop (the outer curb of a
                // ring road), which can only be a hole of the part. It is closed, and both
                // its keys name the smallest node on that loop, as a closed block's closed
                // side does. A ring without a street edge has no side.
                if let Some((l, _)) = run_of(0) {
                    edge_side.fill(ends.len() as u32);
                    let key = node_key(large[l as usize].smallest_node, Role::Closed, 0);
                    ends.push([SideEnd::Node(key); 2]);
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
                let run = run_of(first % n);
                let mut end = first + 1;
                while end < start + n && run_of(end % n) == run {
                    end += 1;
                }
                if run.is_some() {
                    for e in first..end {
                        edge_side[e % n] = ends.len() as u32;
                    }
                    let side_end = |e: usize, starts: bool| {
                        self.side_end(ring, e % n, starts, cell, pieces, large, gathered, &passes)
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
                SideEnd::Node(_) => None,
            })
            .collect();
        on_lines.sort_unstable();
        let key = |end: SideEnd| match end {
            SideEnd::Node(key) => key,
            SideEnd::Line(role, axis, line, cell_along, at) => {
                let group = on_lines.partition_point(|e| *e < (role as u8, axis, line, i64::MIN));
                let rank = on_lines.partition_point(|e| *e < (role as u8, axis, line, at)) - group;
                line_key(axis, line, cell_along, role, rank as u32)
            }
        };
        let sides: Vec<StreetSide> = ends
            .iter()
            .map(|&[start, end]| StreetSide {
                start_key: key(start),
                end_key: key(end),
                dead_end: false,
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
    // its chain run ends. The end is a node's when the ring reaches the end of the loop's run
    // there; otherwise it must lie on one of the cell's lines.
    #[allow(clippy::too_many_arguments)]
    fn side_end(
        &self,
        ring: &PartRing,
        e: usize,
        starts: bool,
        cell: (i32, i32),
        pieces: &[Piece],
        large: &[&Loop],
        gathered: &Gathered,
        passes: &[Pass],
    ) -> Result<SideEnd, DefectCause> {
        let n = ring.points.len();
        let p = if starts {
            ring.points[e]
        } else {
            ring.points[(e + 1) % n]
        };
        let piece = ring
            .chain(e, pieces)
            .ok_or(DefectCause::SideEndUnanchored)?;
        let l = large[piece.l as usize];
        let (edge, count) = (piece.edge as usize, l.edges.len());
        // the loop's vertex and neighbouring edge on that side of the chain edge
        let (vertex, beside) = if starts {
            (l.points[(edge + 1) % count], (edge + 1) % count)
        } else {
            (l.points[edge], (edge + count - 1) % count)
        };
        if p == vertex && l.edges[beside].run != l.edges[edge].run {
            let (node, pass) = end_of_run(l, gathered, edge, !starts);
            let role = if starts { Role::Start } else { Role::End };
            return Ok(SideEnd::Node(node_key(node, role, visit(passes, pass))));
        }
        let role = if starts { Role::Start } else { Role::End };
        let q = self.q;
        for (axis, at, line, along) in [
            (0u8, q[0], cell.0, cell.1),
            (0, q[2], cell.0 + 1, cell.1),
            (1, q[1], cell.1, cell.0),
            (1, q[3], cell.1 + 1, cell.0),
        ] {
            if p[axis as usize] == at {
                return Ok(SideEnd::Line(role, axis, line, along, p[1 - axis as usize]));
            }
        }
        Err(DefectCause::SideEndUnanchored)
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
