// SPDX-License-Identifier: GPL-3.0-or-later

//! Zoned blocks on open land (`PARCEL-39` round U1, `docs/parcels.md` section 20.32, rules 3
//! to 7): the land of hand-painted stretches made from the painted curb alone, beside the
//! blocks of large land of `large`. Called by its tests and the query's `--zoned-blocks` only:
//! the game cuts the store's blocks as before.
//!
//! The rules as the design states them, and where each is built:
//!
//! 3. *The zoned curb.* A frontage line is matched to the curb of open land by the rule of
//!    20.2, unchanged (`T` = 4 m, 45 degrees, gaps under `T` joined, the greatest id gives the
//!    value). A side of open land is a curb run from node to node; it runs through cell lines,
//!    and the vertex the curb has on a line is a vertex like any other (`Sides`, `zoning`).
//! 4. *The zoned land.* For every piece of curb zoned with a land use, the shapes of 3.5 step 2
//!    at the reach: the piece's rectangle on the land side, and the fill where the curb turns
//!    outward between two zoned edges. A run's end is square. Where a run reaches its side's
//!    end at a curb return, the return's shapes and the last edge's shape produced through the
//!    corner up to the next street's curb (`lay`). Keep empty and erase give no land. Every
//!    built parcel and taken land is zoned land with its own polygon.
//! 5. *Less road land*: per world cell, the shapes within the cell less the road land and the
//!    closed blocks of the cell (`large::road_clip`, by the integer overlay with the block
//!    maker's settings); the cells' pieces joined by one more overlay.
//! 6. *The connected parts are the zoned blocks*; a part with no zoned curb and no built parcel
//!    is dropped. Edge kinds and labels as large land's; sides and keys by 3.9, a side's end
//!    where the zoned land ends keyed by its point, `mix(mix(x) ^ y)` in world millimetres.
//! 7. *The bound*: a part whose box is over [`ZONED_BLOCK_BOUND_MM`] on an axis is parted at
//!    world cell lines by 3.5's rule of the cell whose own shapes reach a place, with round
//!    CL2's corner rule (decision 51) through `corner` (`parted`).
//!
//! **No new spatial structure.** The curb is read per world cell from the store
//! (`BlockStore::held_curb`), the rings of closed blocks per cell from its chunk index
//! (`BlockStore::rings_in`), the lines by the cells of their boxes (`FrontageLines`'s cell
//! index); the outline's labels use large land's 8 m lookup of curb edges (`large::Lookup`).

use super::super::frontage::{FrontageLines, LINE_TOLERANCE_MM, edge_interval, resolve};
use super::super::geom::{
    Place, cross, dot, len2, point_in_polygon, round_inward, round_len, sub, twice_area,
};
use super::super::hash::mix;
use super::super::types::{EdgeKind, NO_SIDE, Point};
use super::closed::{Draft, finish};
use super::corner::{self, Corner, convex_meet};
use super::curb::{Curb, Stretch, cells_of};
use super::holes::{Land, cut_holes};
use super::keys::{closed_block_key, large_block_key};
use super::large::{
    CornerEnd, Ends, Lookup, Near, Part, Piece, Read, SEAM_MM, apron_reach, cell_rectangle,
    corner_triangle, cut_return_to_streets, has_apron, meets, neighbourhood, road_clip,
    seam_hull_by, street_shapes,
};
use super::loops::{Loop, bounds_of};
use super::overlay::{Shape, difference, intersection};
use super::{
    APRON_DEPTH_MM, BlockLand, BlockStore, Defect, DefectCause, RoadBlock, WORLD_CELL_MM,
    WorldFrame, in_order,
};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

/// Rule 7's bound in millimetres: a zoned block whose box is at most this on both axes is made
/// whole; a larger one is parted at world cell lines. The user's value for now (2026-12-11),
/// to be set finally by timed rows.
pub const ZONED_BLOCK_BOUND_MM: i64 = 1_024_000;

// How many curb edges a walk over a curb return reads at most, as large land's walk.
const RETURN_WALK: usize = 64;

// A rectangle no point lies on the lines of: a zoned block's land edges are all rear.
const NO_LINES: [i64; 4] = [i64::MIN, i64::MIN, i64::MAX, i64::MAX];

/// What the maker did, counted: the proof that its work follows the lines and land it is
/// given, and the counts of round U1's cost probe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ZonedCounters {
    /// World cells whose curb was read.
    pub cells_read: u64,
    /// Curb edges read (the edges of those cells' stretches).
    pub curb_edges: u64,
    /// Curb edges zoned with a land use, in whole or in part.
    pub zoned_edges: u64,
    /// Shapes laid (rule 4), the built parcels and taken land among them.
    pub shapes: u64,
    /// Overlays run.
    pub overlays: u64,
    /// Vertices given to those overlays.
    pub overlay_vertices: u64,
    /// Connected parts of the zoned land (rule 6) before any is dropped.
    pub parts: u64,
    /// Parts dropped: no zoned curb and no built parcel on them, or no street edge.
    pub dropped: u64,
    /// Parts over the bound, parted at cell lines (rule 7).
    pub parted: u64,
    /// The most outline vertices of a block made.
    pub largest_outline: u64,
}

/// The zoned blocks of open land, and the land that gave none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ZonedBlocks {
    /// The blocks, in the order of [`super::RoadBlocks`]: by the world place of their smallest
    /// vertex, then their outlines. Each is `BlockLand::Large` of the cell that holds its
    /// smallest vertex, its origin that cell's corner.
    pub blocks: Vec<RoadBlock>,
    /// The keys of the blocks that rule 7's fall-back made, ascending: parts of one zoning
    /// larger than the bound, parted at world cell lines.
    pub parted: Vec<u64>,
    /// The land that gave no block, ordered as [`super::RoadBlocks`] orders it.
    pub defects: Vec<Defect>,
    /// What the maker did.
    pub counters: ZonedCounters,
}

impl BlockStore {
    /// The zoned blocks of open land that `lines` and `built` give on the store's curb
    /// (`docs/parcels.md` section 20.32, rules 3 to 7), made from nothing; the store does not
    /// change. `built` are the built parcels and taken land, in world millimetres, either way
    /// round: each is zoned land of its own, and those in a closed block are taken out with it.
    ///
    /// Cost as the module's maker states: it reads the curb of the cells the lines and the built
    /// polygons touch and of the cells round them, never the city.
    pub fn zoned_blocks(&self, lines: &FrontageLines, built: &[Vec<Point>]) -> ZonedBlocks {
        zoned_blocks(
            &|c| self.held_curb(c),
            &|c| self.rings_in(c),
            lines,
            built,
            self.frame(),
        )
    }
}

// Where a curb edge stands on its side: the side's number and where the edge starts along
// it, in millimetres in the chain's direction from the first edge read, by section 7.2's
// lengths (each edge's rounded to the millimetre).
type SidePlace = (u32, i64);

// The curb the maker reads: the stretches of the cells read, with their cells, the sides
// (runs of street edges walked across cell lines) and each edge's place on its side.
struct Sides<'a> {
    near: Near<'a>,
    cell_of: Vec<(i32, i32)>,
    // per stretch, per edge: its place, for street edges of the cells of the lines
    place: Vec<Vec<Option<SidePlace>>>,
    // per side, its edges in order: stretch, edge, start, rounded length
    edges: Vec<Vec<(u32, usize, i64, i64)>>,
}

impl<'a> Sides<'a> {
    // Walks every run of street edges of the stretches of `walk` cells, across cell lines,
    // from its first edge read. `O(E)` for the `E` edges of those stretches.
    fn new(near: Near<'a>, cell_of: Vec<(i32, i32)>, walk: &BTreeSet<(i32, i32)>) -> Sides<'a> {
        let mut sides = Sides {
            place: (near.stretches.iter())
                .map(|s| vec![None; s.edges.len()])
                .collect(),
            near,
            cell_of,
            edges: Vec::new(),
        };
        for s in 0..sides.near.stretches.len() as u32 {
            if !walk.contains(&sides.cell_of[s as usize]) {
                continue;
            }
            for e in 0..sides.near.stretches[s as usize].edges.len() {
                if sides.kind((s, e)) == EdgeKind::Street && sides.place[s as usize][e].is_none() {
                    sides.walk((s, e), walk);
                }
            }
        }
        sides
    }

    fn kind(&self, (s, e): (u32, usize)) -> EdgeKind {
        self.near.stretches[s as usize].edges[e].kind
    }

    // The edge after (`forward`) or before `at` on its run, among the cells `walk`: in the
    // stretch by the run's number, across a cell line a street edge that its stretch runs on
    // into.
    fn along(
        &self,
        at: (u32, usize),
        forward: bool,
        walk: &BTreeSet<(i32, i32)>,
    ) -> Option<(u32, usize)> {
        let n = self.near.step(at, forward)?;
        let st = self.near.stretches[at.0 as usize];
        let same = if n.0 == at.0 {
            st.edges[n.1].run == st.edges[at.1].run
        } else {
            self.kind(n) == EdgeKind::Street && walk.contains(&self.cell_of[n.0 as usize])
        };
        same.then_some(n)
    }

    // One side from the street edge `seed`: back to its first edge read, then forwards, each
    // edge given its place. A run all round a closed stretch starts at `seed`.
    fn walk(&mut self, seed: (u32, usize), walk: &BTreeSet<(i32, i32)>) {
        let mut first = seed;
        while let Some(before) = self.along(first, false, walk) {
            if before == seed {
                break;
            }
            first = before;
        }
        let side = self.edges.len() as u32;
        let mut list = Vec::new();
        let (mut at, mut start) = (first, 0i64);
        loop {
            let st = self.near.stretches[at.0 as usize];
            let length = round_len(len2(sub(st.end(at.1), st.points[at.1])));
            self.place[at.0 as usize][at.1] = Some((side, start));
            list.push((at.0, at.1, start, length));
            start += length;
            match self.along(at, true, walk) {
                Some(next) if next != first => at = next,
                _ => break,
            }
        }
        self.edges.push(list);
    }

    fn ends(&self, (s, e): (u32, usize)) -> (Point, Point) {
        let st = self.near.stretches[s as usize];
        (st.points[e], st.end(e))
    }
}

/// The zoned blocks that `lines` and `built` give on the curb `curb_of` holds (section 20.32,
/// rules 3 to 7). `curb_of` gives a world cell's curb of open land, `rings_of` the rings of
/// closed blocks and the island loops inside them that touch a cell, both as the block store
/// holds them; `built` the built parcels and taken land in world millimetres.
///
/// **Bound**, for the `c` cells the lines' boxes (grown by `T`) and the built polygons touch
/// and the cells round them, holding `E` curb edges: `O(E)` to walk the sides; `O(l E_c log L)`
/// to match the `l` segments of the lines against the `E_c` street edges of their own cells
/// (20.2's halving); `O(z)` shapes for the `z` zoned edges; per cell one overlay of its shapes
/// and one less its road land, `O((v + P) log (v + P))` for its `v` shape vertices and the `P`
/// points of its curb; one overlay joining the pieces, `O(V log V)`; per part `O(n E_8)` labels
/// against the curb edges of each 8 m lookup cell and `O(n^2)` for the outline's exact test.
/// Nothing reads a cell that no line or built polygon comes near. Cells are worked in
/// parallel; the result does not depend on the thread count or on the order of the lines.
pub(super) fn zoned_blocks<'a>(
    curb_of: &(dyn Fn((i32, i32)) -> Option<&'a Curb> + Sync),
    rings_of: &(dyn Fn((i32, i32)) -> Vec<&'a Loop> + Sync),
    lines: &FrontageLines,
    built: &[Vec<Point>],
    world: &WorldFrame,
) -> ZonedBlocks {
    let mut counters = ZonedCounters::default();
    // the cells whose curb the lines can zone (their boxes grown by `T`)
    let mut line_cells: BTreeSet<(i32, i32)> = BTreeSet::new();
    for line in lines.iter() {
        line_cells.extend(lines.cells_of_line(line));
    }
    let built_cells = (built.iter()).flat_map(|p| cells_of(world, bounds_of(p), 0));
    let mut read_cells: BTreeSet<(i32, i32)> = BTreeSet::new();
    for c in line_cells.iter().copied().chain(built_cells) {
        read_cells.extend(neighbourhood(c));
    }
    let mut stretches: Vec<&Stretch> = Vec::new();
    let mut cell_of: Vec<(i32, i32)> = Vec::new();
    for &c in &read_cells {
        if let Some(curb) = curb_of(c) {
            counters.cells_read += 1;
            for st in &curb.stretches {
                counters.curb_edges += st.edges.len() as u64;
                stretches.push(st);
                cell_of.push(c);
            }
        }
    }
    let sides = Sides::new(Near::indexed(stretches), cell_of, &line_cells);

    // Rule 3: per curb edge, the parts zoned with a land use, as offsets along it in the
    // chain's direction.
    let zoned = zoning(&sides, lines, &line_cells);
    counters.zoned_edges = zoned.iter().flatten().filter(|z| !z.is_empty()).count() as u64;

    // Rule 4: the shapes, each with the cell and the curb edge that lay it.
    let mut shapes: Vec<Laid> = Vec::new();
    lay(&sides, &zoned, &mut shapes);
    for polygon in built {
        let mut polygon = polygon.clone();
        if twice_area(&polygon) < 0 {
            polygon.reverse();
        }
        let smallest = polygon.iter().copied().min().unwrap_or([0, 0]);
        shapes.push((world.cell_of(smallest), None, polygon));
    }
    counters.shapes = shapes.len() as u64;

    // Rule 5: per cell, the shapes within it less its road land and closed blocks.
    let mut by_cell: BTreeMap<(i32, i32), Vec<usize>> = BTreeMap::new();
    for (index, (_, _, shape)) in shapes.iter().enumerate() {
        for c in cells_of(world, bounds_of(shape), 0) {
            by_cell.entry(c).or_default().push(index);
        }
    }
    let cells: Vec<(&(i32, i32), &Vec<usize>)> = by_cell.iter().collect();
    let cut: Vec<(u64, u64, Option<Vec<Shape>>)> = crate::thread_pools::install(|| {
        cells
            .par_iter()
            .map(|&(&c, indices)| {
                let r = cell_rectangle(c, world);
                if r[0] >= r[2] || r[1] >= r[3] {
                    return (0, 0, Some(Vec::new()));
                }
                let origin = [r[0], r[1]];
                let rectangle = vec![[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]];
                let subject: Vec<Vec<Point>> =
                    indices.iter().map(|&i| shapes[i].2.clone()).collect();
                let mut vertices = subject.iter().map(Vec::len).sum::<usize>() as u64 + 4;
                let Some(reach) = intersection(origin, &subject, &[rectangle]) else {
                    return (1, vertices, None);
                };
                if reach.is_empty() {
                    return (1, vertices, Some(Vec::new()));
                }
                let reach = rings(reach);
                let own: Vec<&Stretch> =
                    curb_of(c).map_or(Vec::new(), |curb| curb.stretches.iter().collect());
                let clip = road_clip(&own, &rings_of(c), r);
                vertices += (reach.iter().chain(&clip)).map(Vec::len).sum::<usize>() as u64;
                (2, vertices, difference(origin, &reach, &clip))
            })
            .collect()
    });
    let mut defects = Vec::new();
    let mut contours: Vec<Vec<Point>> = Vec::new();
    for (&(&c, _), (overlays, vertices, piece)) in cells.iter().zip(cut) {
        counters.overlays += overlays;
        counters.overlay_vertices += vertices;
        match piece {
            Some(piece) => contours.extend(rings(piece)),
            None => defects.push(Defect {
                cause: DefectCause::LandOutOfRange,
                at: world.cell_corner(c),
                owners: Vec::new(),
            }),
        }
    }
    // the cells' pieces joined across the lines
    counters.overlays += 1;
    counters.overlay_vertices += contours.iter().map(Vec::len).sum::<usize>() as u64;
    let Some(region) = difference(world.origin, &contours, &[]) else {
        defects.push(Defect {
            cause: DefectCause::LandOutOfRange,
            at: world.origin,
            owners: Vec::new(),
        });
        return finish_all(Vec::new(), Vec::new(), defects, counters);
    };

    // Rule 6: the connected parts, labelled.
    let mut pieces: Vec<Piece> = Vec::new();
    for (s, st) in sides.near.stretches.iter().enumerate() {
        for edge in 0..st.edges.len() {
            pieces.push(Piece {
                a: st.points[edge],
                b: st.end(edge),
                s: s as u32,
                edge: edge as u32,
            });
        }
    }
    let lookup = Lookup::new(world.origin, &pieces);
    let read = Read {
        pieces: &pieces,
        stretches: &sides.near.stretches,
        follower: &sides.near.follower,
        corners: &[],
    };
    let zoned_piece = |piece: &Piece| !zoned[piece.s as usize][piece.edge as usize].is_empty();
    let mut made: Vec<(u64, Point, Land)> = Vec::new();
    let mut over: Vec<Shape> = Vec::new();
    for shape in region {
        counters.parts += 1;
        let b = bounds_of(&shape.outer);
        if b[2] - b[0] > ZONED_BLOCK_BOUND_MM || b[3] - b[1] > ZONED_BLOCK_BOUND_MM {
            over.push(shape);
            continue;
        }
        let at = shape.outer[0];
        let part = Part::read(&shape, &pieces, &lookup, NO_LINES);
        let on_zoned_curb = (part.rings.iter())
            .flat_map(|ring| (0..ring.points.len()).filter_map(|e| ring.chain(e, &pieces)))
            .any(zoned_piece);
        let holds_built = built.iter().any(|polygon| {
            let smallest = polygon.iter().copied().min().unwrap_or([0, 0]);
            meets(&bounds_of(polygon), b)
                && point_in_polygon(&shape.outer, smallest) != Place::Outside
        });
        if !(on_zoned_curb || holds_built) || !part.has_street(&read) {
            counters.dropped += 1;
            continue;
        }
        match part.land(Ends::Points, &read) {
            Ok((rings, sides, _)) => {
                let mut keys: Vec<u64> = (sides.iter())
                    .flat_map(|s| [s.start_key, s.end_key])
                    .collect();
                let key = closed_block_key(&mut keys);
                let smallest = rings[0].points.iter().copied().min().unwrap_or(at);
                let land = Land {
                    land: BlockLand::Large {
                        cell: world.cell_of(smallest),
                    },
                    key,
                    rings,
                    sides,
                };
                made.push((key, smallest, land));
            }
            Err(cause) => defects.push(Defect {
                cause,
                at,
                owners: part.owners(&read),
            }),
        }
    }

    // Two zoned blocks whose sides' ends have the same keys (none has been seen) are told
    // apart by their rank by smallest vertex.
    made.sort_by_key(|&(key, smallest, _)| (key, smallest));
    let mut blocks = Vec::with_capacity(made.len());
    let (mut rank, mut before) = (0u64, None);
    for (key, _, mut land) in made {
        rank = if before == Some(key) { rank + 1 } else { 0 };
        before = Some(key);
        if rank > 0 {
            land.key = mix(key ^ mix(0x2B10C + rank));
        }
        let drafts = if land.rings.len() > 1 {
            let cut = cut_holes(land);
            defects.extend(cut.uncut.into_iter().map(|at| Defect {
                cause: DefectCause::LargeLandWithHole,
                at,
                owners: Vec::new(),
            }));
            cut.drafts
        } else {
            vec![land.into_draft()]
        };
        for mut draft in drafts {
            let at = draft.outline.iter().copied().min().unwrap_or([0, 0]);
            join_on_lines(&mut draft, world);
            match finish(draft, world) {
                Ok(block) => blocks.push(block),
                Err(cause) => defects.push(Defect {
                    cause,
                    at,
                    owners: Vec::new(),
                }),
            }
        }
    }

    // Rule 7: the parts over the bound, parted at cell lines.
    let mut parted_keys = Vec::new();
    let corners = if over.is_empty() {
        Vec::new()
    } else {
        fall_back_corners(&sides, &zoned, &shapes, world)
    };
    for shape in over {
        counters.parted += 1;
        let given = (&pieces[..], &lookup, &sides, &corners[..]);
        let (made, faults) = parted(&shape, &shapes, given, world);
        parted_keys.extend(made.iter().map(|b| b.input.key));
        blocks.extend(made);
        defects.extend(faults);
    }
    finish_all(blocks, parted_keys, defects, counters)
}

// The result in its one order, with the largest outline counted.
fn finish_all(
    blocks: Vec<RoadBlock>,
    mut parted: Vec<u64>,
    defects: Vec<Defect>,
    mut counters: ZonedCounters,
) -> ZonedBlocks {
    let made = in_order(blocks, defects);
    counters.largest_outline = (made.blocks.iter())
        .map(|b| b.input.outline.len() as u64)
        .max()
        .unwrap_or(0);
    parted.sort_unstable();
    ZonedBlocks {
        blocks: made.blocks,
        parted,
        defects: made.defects,
        counters,
    }
}

// Every ring of the shapes, outer and holes.
fn rings(shapes: Vec<Shape>) -> Vec<Vec<Point>> {
    (shapes.into_iter())
        .flat_map(|shape| std::iter::once(shape.outer).chain(shape.holes))
        .collect()
}

// Rule 3: per stretch, per edge, its parts zoned with a land use, as `(from, to)` offsets
// along it in the chain's direction, ascending. Each line's segment is matched against the
// street edges of the cells its box (grown by `T`) touches by 20.2's rule, as `match_block`
// matches a block's: the edge as the outline runs (the land on its left), so its offsets
// measured from the chain edge's end. A line's pieces on one side are joined across gaps
// under `T`; at each place the greatest id gives the value (`resolve`). Neighbouring pieces of
// land uses are one piece: every land use lays land at the one reach. `O(l E_c log L)`, then
// `O(k log k)` for the `k` pieces.
fn zoning(
    sides: &Sides,
    lines: &FrontageLines,
    line_cells: &BTreeSet<(i32, i32)>,
) -> Vec<Vec<Vec<(i64, i64)>>> {
    // the street edges by cell, for the lines' lookups
    let mut by_cell: BTreeMap<(i32, i32), Vec<(u32, usize)>> = BTreeMap::new();
    for (s, places) in sides.place.iter().enumerate() {
        let c = sides.cell_of[s];
        if !line_cells.contains(&c) {
            continue;
        }
        for (e, place) in places.iter().enumerate() {
            if place.is_some() {
                by_cell.entry(c).or_default().push((s as u32, e));
            }
        }
    }
    let t = LINE_TOLERANCE_MM;
    let mut zoned: Vec<(u32, i64, i64, u64, super::super::frontage::LineValue)> = Vec::new();
    let mut pieces: Vec<(u32, i64, i64)> = Vec::new();
    for line in lines.iter() {
        pieces.clear();
        for c in lines.cells_of_line(line) {
            for &(s, e) in by_cell.get(&c).into_iter().flatten() {
                let (a, b) = sides.ends((s, e));
                let (side, start) = sides.place[s as usize][e].unwrap_or((NO_SIDE, 0));
                let length = round_len(len2(sub(b, a)));
                for w in line.points.windows(2) {
                    let (p, q) = (w[0], w[1]);
                    if p[0].min(q[0]) - t > a[0].max(b[0])
                        || p[0].max(q[0]) + t < a[0].min(b[0])
                        || p[1].min(q[1]) - t > a[1].max(b[1])
                        || p[1].max(q[1]) + t < a[1].min(b[1])
                    {
                        continue;
                    }
                    // the outline runs from the chain edge's end to its start
                    if let Some((m0, m1)) = edge_interval(p, q, b, a, length) {
                        pieces.push((side, start + length - m1, start + length - m0));
                    }
                }
            }
        }
        pieces.sort_unstable();
        let mut k = 0;
        while k < pieces.len() {
            let (side, start, mut end) = pieces[k];
            k += 1;
            while k < pieces.len() && pieces[k].0 == side && pieces[k].1 - end < t {
                end = end.max(pieces[k].2);
                k += 1;
            }
            zoned.push((side, start, end, line.id, line.value));
        }
    }
    let resolved = resolve(&zoned, sides.edges.len());
    let mut out: Vec<Vec<Vec<(i64, i64)>>> = (sides.near.stretches.iter())
        .map(|st| vec![Vec::new(); st.edges.len()])
        .collect();
    for (side, list) in resolved.sides.iter().enumerate() {
        // neighbouring land-use pieces as one
        let mut runs: Vec<(i64, i64)> = Vec::new();
        for z in list.iter().filter(|z| z.value.land_use().is_some()) {
            match runs.last_mut() {
                Some(last) if last.1 == z.start => last.1 = z.end,
                _ => runs.push((z.start, z.end)),
            }
        }
        for &(s, e, start, length) in &sides.edges[side] {
            for &(from, to) in &runs {
                let (lo, hi) = (from.max(start), to.min(start + length));
                if hi > lo {
                    out[s as usize][e].push((lo - start, hi - start));
                }
            }
        }
    }
    out
}

// Whether the curb edge `(s, e)` is zoned with a land use up to its end, or from its start
// (`start`). `O(k)` for its `k` zoned parts.
fn zoned_at(
    sides: &Sides,
    zoned: &[Vec<Vec<(i64, i64)>>],
    (s, e): (u32, usize),
    start: bool,
) -> bool {
    let (a, b) = sides.ends((s, e));
    let l = round_len(len2(sub(b, a)));
    (zoned[s as usize][e].iter()).any(|&(from, to)| if start { from == 0 } else { to == l })
}

// The point `o` millimetres along the chain edge `a -> b` of rounded length `l`: the inward
// rounding of its fraction of the edge, towards the land on the edge's right (section 20.3,
// step 1).
fn at_offset(a: Point, b: Point, o: i64, l: i64) -> Point {
    if o <= 0 {
        return a;
    }
    if o >= l {
        return b;
    }
    let (o, l128) = (i128::from(o), i128::from(l));
    let num = [
        i128::from(a[0]) * l128 + i128::from(b[0] - a[0]) * o,
        i128::from(a[1]) * l128 + i128::from(b[1] - a[1]) * o,
    ];
    round_inward(num, l128, b, a)
}

// `polygon` counter-clockwise.
fn ccw(mut polygon: Vec<Point>) -> Vec<Point> {
    if twice_area(&polygon) < 0 {
        polygon.reverse();
    }
    polygon
}

// A shape of the zoned land (rule 4): the cell of the curb edge that lays it and that edge (as
// stretch and edge of the maker's `Near`), none for a built parcel or taken land.
type Laid = ((i32, i32), Option<(u32, usize)>, Vec<Point>);

// Rule 4: the shapes of every zoned piece of curb, each with the cell and the curb edge that
// lays it (a curb return's own shapes with the return edge), appended to `out`. `O(z)` shapes
// for the `z` zoned edge parts, besides the walks over curb returns (at most `RETURN_WALK`
// edges each) and one overlay per return cut to one street.
fn lay(sides: &Sides, zoned: &[Vec<Vec<(i64, i64)>>], out: &mut Vec<Laid>) {
    let near = &sides.near;
    let depth = APRON_DEPTH_MM;
    let zoned_at = |at: (u32, usize), start: bool| zoned_at(sides, zoned, at, start);
    let mut shapes: Vec<Vec<Point>> = Vec::new();
    // the curb edge that laid each shape
    let mut owners: Vec<(u32, usize)> = Vec::new();
    for (s, st) in near.stretches.iter().enumerate() {
        for e in 0..st.edges.len() {
            let (a, b) = (st.points[e], st.end(e));
            let l = round_len(len2(sub(b, a)));
            let r = apron_reach(a, b, depth);
            for &(from, to) in &zoned[s][e] {
                // the piece's rectangle: the edge's apron between the piece's ends, square
                let (p0, p1) = (at_offset(a, b, from, l), at_offset(a, b, to, l));
                shapes.push(vec![
                    p1,
                    p0,
                    [p0[0] + r[0], p0[1] + r[1]],
                    [p1[0] + r[0], p1[1] + r[1]],
                ]);
                if to == l {
                    let next = near.step((s as u32, e), true);
                    match next {
                        // the fill where the curb turns outward between two zoned edges
                        Some(n)
                            if near.stretches[n.0 as usize].edges[n.1].kind == EdgeKind::Street =>
                        {
                            if zoned_at(n, true) {
                                let mut triangle = Vec::new();
                                corner_triangle(a, b, sides.ends(n).1, depth, &mut triangle);
                                if !triangle.is_empty() {
                                    shapes.push(triangle);
                                }
                            }
                        }
                        Some(_) => {
                            let laid = (&mut shapes, &mut owners);
                            corner(sides, (s as u32, e), true, &zoned_at, laid)
                        }
                        None => {}
                    }
                }
                if from == 0
                    && let Some(n) = near.step((s as u32, e), false)
                    && near.stretches[n.0 as usize].edges[n.1].kind == EdgeKind::CurbReturn
                {
                    let laid = (&mut shapes, &mut owners);
                    corner(sides, (s as u32, e), false, &zoned_at, laid);
                }
            }
            owners.resize(shapes.len(), (s as u32, e));
            let laid = shapes.drain(..).zip(owners.drain(..));
            out.extend(laid.map(|(shape, at)| (sides.cell_of[at.0 as usize], Some(at), shape)));
        }
    }
}

// A zoned run's end at a curb return (rule 4): the street edge `x` is zoned up to its end
// (`forward`) or from its start, and the curb goes on in curb returns. Lays the returns'
// shapes, cut to the strips of the zoned streets beside them (3.5 step 2: a return between
// two zoned streets is kept whole, one beside a single zoned street is cut to that street's
// strip), and where a street follows the returns, `x`'s apron produced through the corner, up
// to the line of that street's first edge (the claim's shape of 20.3 step 2.3). `owners` holds
// the curb edge that laid each shape of `out`: the returns' shapes are the returns', the rest
// `x`'s.
fn corner(
    sides: &Sides,
    x: (u32, usize),
    forward: bool,
    zoned_at: &dyn Fn((u32, usize), bool) -> bool,
    (out, owners): (&mut Vec<Vec<Point>>, &mut Vec<(u32, usize)>),
) {
    owners.resize(out.len(), x);
    let near = &sides.near;
    let depth = APRON_DEPTH_MM;
    let kind = |at: (u32, usize)| near.stretches[at.0 as usize].edges[at.1].kind;
    let mut returns: Vec<(u32, usize)> = Vec::new();
    let mut street = None;
    let mut at = x;
    for _ in 0..RETURN_WALK {
        let Some(n) = near.step(at, forward) else {
            break;
        };
        match kind(n) {
            EdgeKind::CurbReturn => returns.push(n),
            EdgeKind::Street => {
                street = Some(n);
                break;
            }
            EdgeKind::Land => break,
        }
        at = n;
    }
    if returns.is_empty() {
        return;
    }
    let (xa, xb) = sides.ends(x);
    // the street past the returns, if zoned at the end that meets them
    let other = street
        .filter(|&y| zoned_at(y, forward))
        .map(|y| sides.ends(y));
    let (before, after) = if forward {
        (Some((xa, xb)), other)
    } else {
        (other, Some((xa, xb)))
    };
    // the returns in the chain's order, each with the edge after it
    let mut chain: Vec<(u32, usize)> = returns.clone();
    if !forward {
        chain.reverse();
    }
    if forward {
        // the fill between `x` and the first return
        let mut triangle = Vec::new();
        corner_triangle(xa, xb, sides.ends(chain[0]).1, depth, &mut triangle);
        if !triangle.is_empty() {
            out.push(triangle);
            owners.push(x);
        }
    }
    for (index, &r) in chain.iter().enumerate() {
        let (a, b) = sides.ends(r);
        // the edge after the return as the chain runs: the next return, the street past them,
        // or `x`; each lays an apron, so the turn to it is filled
        let following = (chain.get(index + 1).copied())
            .or(if forward { street } else { Some(x) })
            .filter(|&n| has_apron(kind(n)));
        let next = following.map(|n| sides.ends(n).1);
        let from = out.len();
        street_shapes(a, b, next, false, false, depth, out);
        cut_return_to_streets(before, after, a, from, depth, out);
        owners.resize(out.len(), r);
    }
    // `x`'s apron produced through the corner, up to the next street's first edge's line
    let Some(y) = street else {
        return;
    };
    // The strip starts the seam of 3.5 (`SEAM_MM`) back inside `x`'s own apron: the clip below
    // rounds the strip's far corner off the line it shares with that apron, and the overlap
    // keeps the two from leaving a sliver between them (seen as a hole a millimetre wide at the
    // user's corner, which parted the block).
    let r = apron_reach(xa, xb, depth);
    let along = |r: Point| {
        if forward {
            [-r[1], r[0]]
        } else {
            [r[1], -r[0]]
        }
    };
    let g = along(r);
    let s = along(apron_reach(xa, xb, SEAM_MM));
    let v = if forward { xb } else { xa };
    let v = [v[0] - s[0], v[1] - s[1]];
    let produced = ccw(vec![
        v,
        [v[0] + g[0] + s[0], v[1] + g[1] + s[1]],
        [v[0] + g[0] + s[0] + r[0], v[1] + g[1] + s[1] + r[1]],
        [v[0] + r[0], v[1] + r[1]],
    ]);
    // the land side of the next street's edge at the corner, as far as the produced strip
    // reaches
    let (ya, yb) = sides.ends(y);
    let far = 4 * depth;
    let n = apron_reach(ya, yb, far);
    let d = [-n[1], n[0]];
    let half = ccw(vec![
        [ya[0] - d[0], ya[1] - d[1]],
        [yb[0] + d[0], yb[1] + d[1]],
        [yb[0] + d[0] + n[0], yb[1] + d[1] + n[1]],
        [ya[0] - d[0] + n[0], ya[1] - d[1] + n[1]],
    ]);
    let mut meet = Vec::new();
    convex_meet(&[&produced, &half], &mut meet);
    if meet.len() >= 3 {
        let hull = seam_hull_by(&meet, 0);
        if twice_area(&hull) > 0 {
            out.push(hull);
            owners.push(x);
        }
    }
}

// A zoned block's curb runs through cell lines (rule 3): where two street edges of one side
// meet on a cell line in one straight line (the vertex within the lattice rounding of the line
// through its neighbours, as the curb's cut at the line leaves it on a straight street), the
// vertex goes, as thinning the run across the line would drop it. A turn on the line stays.
// `O(n)`.
fn join_on_lines(draft: &mut Draft, world: &WorldFrame) {
    let on_line =
        |p: Point| (0..2).any(|axis| (p[axis] - world.origin[axis]).rem_euclid(WORLD_CELL_MM) == 0);
    let mut i = 0;
    while draft.outline.len() > 3 && i < draft.outline.len() {
        let n = draft.outline.len();
        let (h, j) = ((i + n - 1) % n, (i + 1) % n);
        let (u, v, w) = (draft.outline[h], draft.outline[i], draft.outline[j]);
        let street = |e: usize| draft.kinds[e] == EdgeKind::Street;
        let d = sub(w, u);
        let off = cross(d, sub(v, u));
        let joins = street(h)
            && street(i)
            && draft.edge_side[h] == draft.edge_side[i]
            && on_line(v)
            && off * off <= 2 * len2(d)
            && dot(sub(v, u), d) > 0
            && dot(sub(w, v), d) > 0;
        if joins {
            draft.outline.remove(i);
            draft.kinds.remove(i);
            draft.edge_side.remove(i);
            if i >= draft.outline.len() {
                i = 0;
            }
        } else {
            i += 1;
        }
    }
}

// Round CL2's corners across a line (decision 51) as rule 7's fall-back reads them: found on
// the maker's curb by `corner::corners`, each curb edge's shapes its zoned shapes, a corner
// given only where its side `C` is zoned up to the curb return. The void ones dropped. Made once
// for all the parts over the bound: `O(z log z)` to list the `z` shapes by edge, then
// `corner::corners`'s cost.
fn fall_back_corners(
    sides: &Sides,
    zoned: &[Vec<Vec<(i64, i64)>>],
    shapes: &[Laid],
    world: &WorldFrame,
) -> Vec<Corner> {
    let mut by_edge: BTreeMap<(u32, usize), Vec<usize>> = BTreeMap::new();
    for (index, (_, at, _)) in shapes.iter().enumerate() {
        if let Some(at) = at {
            by_edge.entry(*at).or_default().push(index);
        }
    }
    let edge_shapes = |s: u32, e: usize, out: &mut Vec<Vec<Point>>| {
        let laid = by_edge.get(&(s, e)).into_iter().flatten();
        out.extend(laid.map(|&index| shapes[index].2.clone()));
    };
    let at_corner = |at: (u32, usize), start: bool| zoned_at(sides, zoned, at, start);
    let mut edge_shapes_made = Vec::new();
    let mut corners = corner::corners(
        &sides.near,
        &sides.cell_of,
        world,
        &edge_shapes,
        &at_corner,
        &mut edge_shapes_made,
    );
    corners.retain(|k| !k.void);
    corners
}

// Rule 7's fall-back: the part `shape`, larger than the bound, parted at world cell lines by
// 3.5's rule read with the zoned curb only. A place of the part belongs to the cell it lies in
// when that cell's own zoned shapes reach it, else to the least cell (by `x`, then `z`) whose
// zoned shapes reach it; the shapes of other cells are taken out widened by 3.5's seam. A
// street corner's land across a line goes to the corner's cell (decision 51, `corners`, by
// `corner::reach_in` and `corner::take_out` as today's maker takes it). Each cell's land is
// labelled with the cell's lines, its sides' ends on them keyed by the line (3.5), a corner's
// crossing side keeping its line's key, any other end by its point; its key is a block of
// large land's of that cell.
//
// `O(c (v log v))` for the `c` cells of the part and the `v` vertices of the shapes near each,
// besides the labels.
fn parted(
    shape: &Shape,
    shapes: &[Laid],
    (pieces, lookup, sides, corners): (&[Piece], &Lookup, &Sides, &[Corner]),
    world: &WorldFrame,
) -> (Vec<RoadBlock>, Vec<Defect>) {
    let part = rings(vec![shape.clone()]);
    let pb = bounds_of(&shape.outer);
    let mut by_cell: BTreeMap<(i32, i32), Vec<&Vec<Point>>> = BTreeMap::new();
    for (c, _, s) in shapes {
        if meets(&bounds_of(s), pb) {
            by_cell.entry(*c).or_default().push(s);
        }
    }
    let mut blocks = Vec::new();
    let mut defects = Vec::new();
    let mut made: Vec<(u64, Point, Land, (i32, i32))> = Vec::new();
    for (&q, own) in &by_cell {
        let mut land: Vec<Vec<Point>> = Vec::new();
        for c in neighbourhood(q) {
            let r = cell_rectangle(c, world);
            if r[0] >= r[2] || r[1] >= r[3] {
                continue;
            }
            let origin = [r[0], r[1]];
            let rectangle = vec![[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]];
            let mut subject: Vec<Vec<Point>> = own
                .iter()
                .filter(|s| meets(&bounds_of(s), r))
                .map(|s| (*s).clone())
                .collect();
            subject.extend(corner::reach_in(corners, q, c));
            if subject.is_empty() {
                continue;
            }
            let Some(reach) = intersection(origin, &subject, &[rectangle]) else {
                continue;
            };
            // what this cell's shapes, or a lesser cell's, reach in a cell round it is not
            // ours, with the corners' land either way
            let mut clip: Vec<Vec<Point>> = Vec::new();
            let theirs = (shapes.iter())
                .filter(|(o, _, s)| (*o == c || *o < q) && meets(&bounds_of(s), r))
                .map(|(_, at, s)| (*at, &s[..]));
            if corner::take_out(corners, &sides.near, (q, c), origin, theirs, &mut clip).is_none() {
                continue;
            }
            let Some(piece) = difference(origin, &rings(reach), &clip) else {
                continue;
            };
            land.extend(rings(piece));
        }
        let Some(region) = intersection(world.origin, &land, &part) else {
            continue;
        };
        let q_rect = cell_rectangle(q, world);
        let ends = CornerEnd::all(corners, &sides.cell_of, q);
        let read = Read {
            pieces,
            stretches: &sides.near.stretches,
            follower: &sides.near.follower,
            corners: &ends,
        };
        for s in region {
            let at = s.outer[0];
            let p = Part::read(&s, pieces, lookup, q_rect);
            if !p.has_street(&read) {
                continue;
            }
            match p.land(Ends::LinesThenPoints(q), &read) {
                Ok((rings, sides, folded)) => {
                    let smallest = rings[0].points.iter().copied().min().unwrap_or(at);
                    let land = Land {
                        land: BlockLand::Large { cell: q },
                        key: 0,
                        rings,
                        sides,
                    };
                    made.push((folded, smallest, land, q));
                }
                Err(cause) => defects.push(Defect {
                    cause,
                    at,
                    owners: p.owners(&read),
                }),
            }
        }
    }
    made.sort_by_key(|&(fold, smallest, _, q)| (q, fold, smallest));
    let (mut rank, mut before) = (0u64, None);
    for (folded, _, mut land, q) in made {
        rank = if before == Some((q, folded)) {
            rank + 1
        } else {
            0
        };
        before = Some((q, folded));
        land.key = large_block_key(q, folded, rank);
        let drafts = if land.rings.len() > 1 {
            let cut = cut_holes(land);
            defects.extend(cut.uncut.into_iter().map(|at| Defect {
                cause: DefectCause::LargeLandWithHole,
                at,
                owners: Vec::new(),
            }));
            cut.drafts
        } else {
            vec![land.into_draft()]
        };
        for draft in drafts {
            let at = draft.outline.iter().copied().min().unwrap_or([0, 0]);
            match finish(draft, world) {
                Ok(block) => blocks.push(block),
                Err(cause) => defects.push(Defect {
                    cause,
                    at,
                    owners: Vec::new(),
                }),
            }
        }
    }
    (blocks, defects)
}
