// SPDX-License-Identifier: GPL-3.0-or-later

//! A cell's zoned land (`docs/parcels.md` section 20.32, rules 3 to 5, and step 2 of the window
//! rule of "Amendment: round SU2"): the zoned curb, the shapes it lays, each cell's land within
//! the cell less its road land, and the cells' pieces joined into parts.
//!
//! What is read, and by which list: the curb per world cell from the store (`curb_of`), the
//! rings of closed blocks per cell from its chunk index (`rings_of`), the lines listed in a cell
//! by `FrontageLines::in_box`, the built land meeting a cell by the caller's `built`.

use super::super::super::frontage::{
    FrontageLine, FrontageLines, LINE_TOLERANCE_MM, LineValue, edge_interval, resolve,
};
use super::super::super::geom::{
    Place, cross_properly, dot, is_simple, len2, midpoint_in_polygon, on_segment, point_in_polygon,
    round_inward, round_len, segments_touch, sub, twice_area,
};
use super::super::super::types::{EdgeKind, NO_SIDE, Point};
use super::super::corner::convex_meet;
use super::super::curb::{Curb, Stretch, cells_of};
use super::super::large::{
    Cell, Lookup, Near, Piece, SEAM_MM, apron_reach, cell_rectangle, corner_triangle,
    cut_return_to_streets, has_apron, neighbourhood, road_clip, seam_hull_by, street_shapes,
    winding_about,
};
use super::super::loops::{Loop, LoopClass, bounds_of};
use super::super::overlay::{OVERLAY_EXTENT_MM, Shape, difference, difference_of, intersection};
use super::super::{APRON_DEPTH_MM, WorldFrame};
use super::{POOL_CELLS, ZonedCounters};
use std::collections::{BTreeMap, BTreeSet};

// How many curb edges a walk over a curb return reads at most, as large land's walk.
const RETURN_WALK: usize = 64;

/// What the maker reads, each by its own list: never the city.
pub(in crate::simulation::parcels) struct Reads<'a> {
    /// A world cell's curb of open land, as the block store holds it.
    pub(super) curb_of: &'a (dyn Fn(Cell) -> Option<&'a Curb> + Sync),
    /// The rings of closed blocks and the island loops inside them that touch a cell.
    pub(super) rings_of: &'a (dyn Fn(Cell) -> Vec<&'a Loop> + Sync),
    /// The frontage lines, read through their cell list.
    pub(super) lines: &'a FrontageLines,
    /// The built parcels and taken land whose boxes meet a box, world millimetres.
    pub(super) built: &'a dyn Fn([i64; 4]) -> Vec<Vec<Point>>,
    /// The world.
    pub(super) world: &'a WorldFrame,
}

// Where a curb edge stands on its side: the side's number and where the edge starts along
// it, in millimetres in the chain's direction from the first edge read, by section 7.2's
// lengths (each edge's rounded to the millimetre).
type SidePlace = (u32, i64);

// The curb the maker reads: the stretches of the cells read, with their cells, the sides
// (runs of street edges walked across cell lines) and each edge's place on its side.
pub(super) struct Sides<'a> {
    pub(super) near: Near<'a>,
    pub(super) cell_of: Vec<Cell>,
    // per stretch, per edge: its place, for street edges of the cells of the lines
    place: Vec<Vec<Option<SidePlace>>>,
    // per side, its edges in order: stretch, edge, start, rounded length
    edges: Vec<Vec<(u32, usize, i64, i64)>>,
}

impl<'a> Sides<'a> {
    // Walks every run of street edges of the stretches of `walk` cells, across cell lines,
    // from its first edge read. `O(E)` for the `E` edges of those stretches.
    fn new(near: Near<'a>, cell_of: Vec<Cell>, walk: &BTreeSet<Cell>) -> Sides<'a> {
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
        walk: &BTreeSet<Cell>,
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
    fn walk(&mut self, seed: (u32, usize), walk: &BTreeSet<Cell>) {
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

    pub(super) fn ends(&self, (s, e): (u32, usize)) -> (Point, Point) {
        let st = self.near.stretches[s as usize];
        (st.points[e], st.end(e))
    }
}

// Per stretch, per edge, its parts zoned with a land use, as offsets along it.
pub(super) type Zoned = Vec<Vec<Vec<(i64, i64)>>>;

// A shape of the zoned land (rule 4): the cell of the curb edge that lays it and that edge (as
// stretch and edge of the maker's `Near`), none for a built parcel or taken land.
pub(super) type Laid = (Cell, Option<(u32, usize)>, Vec<Point>);

/// The curb, its zoning and the shapes it lays, read for a window of cells: what the steps
/// after rule 5 read of the ground.
pub(super) struct Ground<'a> {
    pub(super) sides: Sides<'a>,
    pub(super) zoned: Zoned,
    pub(super) shapes: Vec<Laid>,
    // the shapes by the cells their boxes touch, indices ascending
    pub(super) by_cell: BTreeMap<Cell, Vec<usize>>,
    // the shapes by the cell of the curb edge (or built polygon) that laid them, ascending
    pub(super) by_owner: BTreeMap<Cell, Vec<usize>>,
    // the built parcels and taken land read, ascending
    pub(super) built: Vec<Vec<Point>>,
    pub(super) pieces: Vec<Piece>,
    pub(super) lookup: Lookup,
}

// The box of world cell `c` less one millimetre at its far sides: it touches `c` alone.
fn inner_box(c: Cell, world: &WorldFrame) -> [i64; 4] {
    let corner = world.cell_corner(c);
    let far = super::super::WORLD_CELL_MM - 1;
    [corner[0], corner[1], corner[0] + far, corner[1] + far]
}

// The cells within `k` cells of any of `cells`.
pub(super) fn grown_cells(cells: &BTreeSet<Cell>, k: i32) -> BTreeSet<Cell> {
    let mut out = BTreeSet::new();
    for &(x, y) in cells {
        for i in -k..=k {
            for j in -k..=k {
                out.insert((x + i, y + j));
            }
        }
    }
    out
}

/// What the ground of a window reads: the built land meeting the window's cells, the lines
/// listed in the cells within two of the window and of that land's cells, the cells of those
/// lines within those cells, and the cells whose curb is read. Two windows with equal inputs
/// have the same ground.
#[derive(PartialEq, Eq)]
pub(super) struct Inputs {
    lines: BTreeSet<u64>,
    line_cells: BTreeSet<Cell>,
    built: Vec<Vec<Point>>,
    read_cells: BTreeSet<Cell>,
}

impl Inputs {
    /// The inputs of the window `window`. `O(c (log L + k))` for its `c` cells within two.
    pub(super) fn of(reads: &Reads, window: &BTreeSet<Cell>) -> Inputs {
        let world = reads.world;
        let mut built: Vec<Vec<Point>> = Vec::new();
        for &c in window {
            let r = cell_rectangle(c, world);
            if r[0] < r[2] && r[1] < r[3] {
                built.extend((reads.built)(r));
            }
        }
        built.sort_unstable();
        built.dedup();
        let built_cells: BTreeSet<Cell> = (built.iter())
            .flat_map(|p| cells_of(world, bounds_of(p), 0))
            .collect();
        // Rule PF1-b (round PF5): the lines listed within two cells of the window and of every
        // built polygon's cells, so that the curb edges within one cell of a built polygon, whose
        // shapes are all that can meet it, are zoned as from every line and its cover reads
        // the shapes it reads from nothing.
        let mut around = window.clone();
        around.extend(&built_cells);
        let zone = grown_cells(&around, 2);
        let mut lines: BTreeSet<u64> = BTreeSet::new();
        let mut found = Vec::new();
        for &c in &zone {
            reads.lines.in_box(inner_box(c, world), &mut found);
            lines.extend(&found);
        }
        // the cells whose curb the lines can zone (their boxes grown by `T`), within the zone
        let mut line_cells: BTreeSet<Cell> = BTreeSet::new();
        for line in lines.iter().filter_map(|&id| reads.lines.get(id)) {
            line_cells.extend(reads.lines.cells_of_line(line).filter(|c| zone.contains(c)));
        }
        let mut read_cells: BTreeSet<Cell> = BTreeSet::new();
        for c in line_cells.iter().copied().chain(built_cells) {
            read_cells.extend(neighbourhood(c));
        }
        Inputs {
            lines,
            line_cells,
            built,
            read_cells,
        }
    }
}

impl<'a> Ground<'a> {
    /// The ground of the window `window`: the lines listed in the cells within two of it and of
    /// the cells of the built land meeting its cells (so that every curb edge within one cell
    /// of the window or of that land, and the edges after it that its shapes read, is zoned as
    /// from every line: a line that zones an edge is listed in the edge's cell); that built
    /// land, each polygon laid only where the zoned curb's shapes do not cover it (rule PF1-b,
    /// [`covers`]); the curb of the cells round those lines' cells and that built land.
    ///
    /// **Bound**, for the `c` cells within three of the window and their `E` curb edges, the
    /// `L` lines listed there and their `l` segments: the lines by `O(c (log L + k))`; the sides
    /// `O(E log E)`; rule 3 `O(l E_c log L)` against the `E_c` street edges of each line's
    /// cells; rule 4 `O(z)` shapes for the `z` zoned edge parts.
    pub(super) fn new(
        reads: &Reads<'a>,
        inputs: &Inputs,
        counters: &mut ZonedCounters,
    ) -> Ground<'a> {
        let world = reads.world;
        let Inputs {
            lines,
            line_cells,
            built,
            read_cells,
        } = inputs;
        let (sides, zoned, mut shapes) = lay_curb(reads, lines, line_cells, read_cells, counters);

        // Rule 4 as amended by rule PF1-b (round PF5): a built parcel or taken land lays its own
        // polygon, owned by the cell of its smallest vertex, only where the shapes of the zoned
        // curb do not cover it (`covers`); a covered one is no input of rules 5 to 7.
        let near = by_cells(world, &shapes);
        let mut uncovered: Vec<Vec<Point>> = Vec::new();
        //
        // Amended by the user on 2026-12-14 (round PA44b): built land inside closed blocks' land
        // (`in_closed_land`) is no input of rules 5 to 7 either. The polygons that are no input
        // are those of either test, each a function of the polygon and of what it reads alone,
        // so the order of the two tests changes only which counter counts a polygon.
        for polygon in built {
            let ccw_polygon = ccw(polygon.clone());
            if covers(world, &shapes, &near, &ccw_polygon) {
                counters.covered += 1;
                continue;
            }
            if in_closed_land(reads.rings_of, world, polygon, counters) {
                counters.closed += 1;
                continue;
            }
            let smallest = ccw_polygon.iter().copied().min().unwrap_or([0, 0]);
            shapes.push((world.cell_of(smallest), None, ccw_polygon));
            uncovered.push(polygon.clone());
        }
        let built = uncovered;
        counters.shapes += shapes.len() as u64;
        let mut by_cell: BTreeMap<Cell, Vec<usize>> = BTreeMap::new();
        let mut by_owner: BTreeMap<Cell, Vec<usize>> = BTreeMap::new();
        for (index, (owner, _, shape)) in shapes.iter().enumerate() {
            for c in cells_of(world, bounds_of(shape), 0) {
                by_cell.entry(c).or_default().push(index);
            }
            by_owner.entry(*owner).or_default().push(index);
        }

        // the curb edges for rule 6's labels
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
        Ground {
            sides,
            zoned,
            shapes,
            by_cell,
            by_owner,
            built,
            pieces,
            lookup,
        }
    }

    /// Rule 5 for the cells `cells`, in parallel from `POOL_CELLS` cells holding a shape: each
    /// cell's shapes within it less its road land and closed blocks, by the integer overlay;
    /// `None` where a coordinate is out of the overlay's range. Per cell one overlay of its
    /// shapes and one less its road land, `O((v + P) log (v + P))` for its `v` shape vertices
    /// and the `P` points of its curb. Returns per cell the overlays run, the vertices given
    /// them and the pieces.
    pub(super) fn cell_land(
        &self,
        reads: &Reads<'a>,
        cells: &[Cell],
    ) -> Vec<(u64, u64, Option<Vec<Shape>>)> {
        let world = reads.world;
        let holding = cells.iter().filter(|c| self.by_cell.contains_key(c)).count();
        crate::thread_pools::map_short_on_caller(cells, holding, POOL_CELLS, |&c| {
            let Some(indices) = self.by_cell.get(&c) else {
                return (0, 0, Some(Vec::new()));
            };
            let r = cell_rectangle(c, world);
            if r[0] >= r[2] || r[1] >= r[3] {
                return (0, 0, Some(Vec::new()));
            }
            let origin = [r[0], r[1]];
            let rectangle = vec![[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]];
            let subject: Vec<Vec<Point>> =
                indices.iter().map(|&i| self.shapes[i].2.clone()).collect();
            let mut vertices = subject.iter().map(Vec::len).sum::<usize>() as u64 + 4;
            let Some(reach) = intersection(origin, &subject, &[rectangle]) else {
                return (1, vertices, None);
            };
            if reach.is_empty() {
                return (1, vertices, Some(Vec::new()));
            }
            let reach = rings(reach);
            let own: Vec<&Stretch> = (reads.curb_of)(c)
                .map_or(Vec::new(), |curb| curb.stretches.iter().collect());
            let clip = road_clip(&own, &(reads.rings_of)(c), r);
            vertices += (reach.iter().chain(&clip)).map(Vec::len).sum::<usize>() as u64;
            (2, vertices, difference(origin, &reach, &clip))
        })
    }
}

// Rules 3 and 4 on the curb of `read_cells`: the sides walked in `line_cells`, each curb edge's
// parts zoned by the lines `lines`, and the shapes they lay, each with the cell and the curb
// edge that lay it. The bounds of `Ground::new`.
fn lay_curb<'a>(
    reads: &Reads<'a>,
    lines: &BTreeSet<u64>,
    line_cells: &BTreeSet<Cell>,
    read_cells: &BTreeSet<Cell>,
    counters: &mut ZonedCounters,
) -> (Sides<'a>, Zoned, Vec<Laid>) {
    let lines: Vec<&FrontageLine> = lines.iter().filter_map(|&id| reads.lines.get(id)).collect();
    let mut stretches: Vec<&Stretch> = Vec::new();
    let mut cell_of: Vec<Cell> = Vec::new();
    for &c in read_cells {
        if let Some(curb) = (reads.curb_of)(c) {
            counters.cells_read += 1;
            for st in &curb.stretches {
                counters.curb_edges += st.edges.len() as u64;
                stretches.push(st);
                cell_of.push(c);
            }
        }
    }
    let sides = Sides::new(Near::indexed(stretches), cell_of, line_cells);

    // Rule 3: per curb edge, the parts zoned with a land use, as offsets along it in the
    // chain's direction.
    let zoned = zoning(&sides, &lines, reads.lines, line_cells);
    counters.zoned_edges += zoned.iter().flatten().filter(|z| !z.is_empty()).count() as u64;

    // Rule 4: the shapes of the zoned curb, each with the cell and the curb edge that lay it.
    let mut shapes: Vec<Laid> = Vec::new();
    lay(&sides, &zoned, &mut shapes);
    (sides, zoned, shapes)
}

// The shapes by the world cells their boxes touch, indices ascending.
fn by_cells(world: &WorldFrame, shapes: &[Laid]) -> BTreeMap<Cell, Vec<usize>> {
    let mut by_cell: BTreeMap<Cell, Vec<usize>> = BTreeMap::new();
    for (index, (_, _, shape)) in shapes.iter().enumerate() {
        for c in cells_of(world, bounds_of(shape), 0) {
            by_cell.entry(c).or_default().push(index);
        }
    }
    by_cell
}

/// Rule PF1-b's tolerance (section 20.32, "As built: round PF5"): a piece of a built polygon
/// outside the zoned curb's shapes whose mean width (twice its area over its perimeter) is at
/// most this many millimetres is no land of its own. Section 20.4 lets a free parcel's corners
/// be rounded points within 2 mm of its block, so a parcel cut of the zoned land can leave the
/// overlay's land by that much. Round P74-B1: a hole of a part no wider on average than this is
/// the overlay's rounding, not a hole (`large::Part::read`).
pub(in super::super) const COVER_TOLERANCE_MM: i64 = 2;

// Whether two closed polygons share a point: an edge of one meets an edge of the other, or a
// vertex of one lies in the other. Exact integer tests, `O(n m)`.
fn polygons_meet(a: &[Point], b: &[Point]) -> bool {
    let (Some(&a0), Some(&b0)) = (a.first(), b.first()) else {
        return false;
    };
    point_in_polygon(b, a0) != Place::Outside
        || point_in_polygon(a, b0) != Place::Outside
        || (0..a.len()).any(|i| {
            let (p, q) = (a[i], a[(i + 1) % a.len()]);
            (0..b.len()).any(|j| segments_touch(p, q, b[j], b[(j + 1) % b.len()]))
        })
}

/// Rule PF1-b's cover (section 20.32, "As built: round PF5"): whether the shapes of the zoned
/// curb `shapes` (listed by cell in `near`, as [`by_cells`] lists them) cover the built polygon
/// `polygon` (counter-clockwise). The shapes read are those whose boxes meet the polygon's box
/// and that share a point with it; the polygon less their union, by one integer overlay, must
/// leave no piece wider on average than [`COVER_TOLERANCE_MM`]. A function of the polygon and of
/// those shapes alone, given to the overlay in ascending index order (the overlay's output does
/// not hang on the order of its inputs). `O(k (n m))` to pick the `k` shapes of the polygon's
/// cells, then one overlay `O((v + n) log (v + n))`.
fn covers(
    world: &WorldFrame,
    shapes: &[Laid],
    near: &BTreeMap<Cell, Vec<usize>>,
    polygon: &[Point],
) -> bool {
    let b = bounds_of(polygon);
    let mut picked: Vec<usize> = (cells_of(world, b, 0))
        .flat_map(|c| near.get(&c).into_iter().flatten().copied())
        .collect();
    picked.sort_unstable();
    picked.dedup();
    let clip: Vec<Vec<Point>> = (picked.into_iter())
        .map(|i| &shapes[i])
        .filter(|(_, at, s)| {
            at.is_some() && super::super::large::meets(&bounds_of(s), b) && polygons_meet(s, polygon)
        })
        .map(|(_, _, s)| s.clone())
        .collect();
    if clip.is_empty() {
        return false;
    }
    let Some(rest) = difference([b[0], b[1]], &[polygon.to_vec()], &clip) else {
        return false;
    };
    thin(&rest)
}

// Whether every piece of `rest` is no land of its own: its mean width (twice its area over its
// perimeter) is at most [`COVER_TOLERANCE_MM`]. `O(n)` for the pieces' `n` vertices.
fn thin(rest: &[Shape]) -> bool {
    rest.iter().all(|piece| {
        let rings = std::iter::once(&piece.outer).chain(&piece.holes);
        let area: i128 = (std::iter::once(&piece.outer).map(|r| twice_area(r).abs()))
            .chain(piece.holes.iter().map(|r| -twice_area(r).abs()))
            .sum();
        let perimeter: i128 = (rings.flat_map(|r| (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()]))))
            .map(|(p, q)| i128::from(round_len(len2(sub(q, p)))))
            .sum();
        area <= i128::from(COVER_TOLERANCE_MM) * perimeter
    })
}

/// Rule 4 as amended by the user on 2026-12-14 (section 20.32, "As built: round PA44b"):
/// whether the built parcel or taken land `polygon` (world millimetres, either way round) lies
/// inside closed blocks' land, so that it is no input of rules 5 to 7. The land read: the rings
/// of closed blocks and their island loops listed in the cells of the polygon's box
/// (`rings_of`, each once), by the non-zero winding rule (a ring runs clockwise, an island loop
/// counter-clockwise, so a point of a block's island has winding zero and a point of a block
/// inside an island has winding one again). The polygon less that land, by one integer overlay,
/// must leave no piece whose mean width passes [`COVER_TOLERANCE_MM`], rule PF1-b's sliver; with
/// no ring listed, or a coordinate out of the overlay's range, it is not inside. A function of
/// the polygon and of the store's rings alone: every reader (a window, the blocks from nothing,
/// the book) gives the same answer.
///
/// Round PA44c: the plain case, a simple polygon whose inside no listed loop enters (loops may
/// touch or run along its outline, never cross it properly), is answered by the loops' winding
/// just inside it, with no overlay (`inside_without_overlay`); only the other polygons run the
/// overlay, each counted in `counters.closed_overlays`. **Bound**: `O(c log C + r)` to list the
/// `r` rings of the polygon's `c` cells (no copies to drop when it lies in one cell);
/// `O(n^2 + n v)` for the plain case, the polygon's `n` edges against the `v` edges of the listed
/// loops that meet its box; then, on a fall-through only, one overlay `O((n + v) log (n + v))`.
/// Allocates the list of rings, a short list of contacts when a loop touches the polygon, and on
/// a fall-through the list of clips and the overlay's own buffers.
pub(super) fn in_closed_land<'a>(
    rings_of: &(dyn Fn(Cell) -> Vec<&'a Loop> + Sync),
    world: &WorldFrame,
    polygon: &[Point],
    counters: &mut ZonedCounters,
) -> bool {
    closed_land(rings_of, world, polygon, true, counters)
}

/// [`in_closed_land`] by the overlay alone, with no plain case: the form the plain case is
/// proved equal to (round PA44c's equality test).
#[cfg(test)]
pub(super) fn in_closed_land_by_overlay<'a>(
    rings_of: &(dyn Fn(Cell) -> Vec<&'a Loop> + Sync),
    world: &WorldFrame,
    polygon: &[Point],
    counters: &mut ZonedCounters,
) -> bool {
    closed_land(rings_of, world, polygon, false, counters)
}

// `in_closed_land`, with or without the plain case in front of the overlay.
fn closed_land<'a>(
    rings_of: &(dyn Fn(Cell) -> Vec<&'a Loop> + Sync),
    world: &WorldFrame,
    polygon: &[Point],
    plain: bool,
    counters: &mut ZonedCounters,
) -> bool {
    let b = bounds_of(polygon);
    let mut cells = cells_of(world, b, 0);
    let Some(first) = cells.next() else {
        return false;
    };
    let mut rings = rings_of(first);
    let mut several = false;
    for c in cells {
        several = true;
        rings.extend(rings_of(c));
    }
    rings.retain(|l| {
        matches!(l.class, LoopClass::ClosedBlock | LoopClass::EnclosedIsland)
            && super::super::large::meets(&bounds_of(&l.points), b)
    });
    // A cell lists a loop once (the store's cell indices are sets); a ring listed in several
    // cells counts once, two copies would wind a block's land twice.
    if several {
        first_listings(&mut rings);
    }
    if rings.is_empty() {
        return false;
    }
    if plain && inside_without_overlay(polygon, b, rings.iter().map(|l| l.points.as_slice())) {
        return true;
    }
    let clip: Vec<&[Point]> = rings.iter().map(|l| l.points.as_slice()).collect();
    counters.closed_overlays += 1;
    match difference_of([b[0], b[1]], &[polygon], &clip) {
        Some(rest) => thin(&rest),
        None => false,
    }
}

// Each loop of `rings` once, at its first listing, in the cells' order: the overlay's input
// never depends on where the store's loops lie in memory. `O(k d)` for the `k` listings and
// their `d` loops on a short list, a sort `O(k log k)` on a long one.
fn first_listings(rings: &mut Vec<&Loop>) {
    if rings.len() <= 32 {
        let mut kept = 0;
        for i in 0..rings.len() {
            let l = rings[i];
            if !rings[..kept].iter().any(|&k| std::ptr::eq(k, l)) {
                rings[kept] = l;
                kept += 1;
            }
        }
        rings.truncate(kept);
        return;
    }
    let mut listed: Vec<(usize, &Loop)> = rings.drain(..).enumerate().collect();
    listed.sort_unstable_by_key(|&(at, l)| (std::ptr::from_ref::<Loop>(l) as usize, at));
    listed.dedup_by(|a, b| std::ptr::eq(a.1, b.1));
    listed.sort_unstable_by_key(|&(at, _)| at);
    rings.extend(listed.into_iter().map(|(_, l)| l));
}

// Round PA44c's plain case of `in_closed_land`: `true` proves the overlay's answer `true`;
// `false` proves nothing (the overlay decides). `polygon` has the box `b`; `land` are the
// listed loops (each once, rings of closed blocks and their island loops, boxes meeting `b`),
// the overlay's clip. Let `R` be the polygon's land (its points of winding not zero) and `K`
// the loops' edges.
//
// The proof. (1) `R` misses `K`: the polygon is simple, so `R` is its open inside; no loop edge
// crosses an edge of the polygon properly, and every loop edge stays out of `R`
// ([`edge_stays_out`]). That covers a loop wholly inside the polygon and a loop vertex inside
// it. Loop edges whose boxes miss `b` lie outside the polygon's box. (2) One face: `R` is
// connected and misses `K`, so it lies in one face `F` of the plane less the loops. (3) One
// winding: the overlay reads the clip by the non-zero rule, a point being clip land when the
// sum of the clip contours' winding numbers about it is not zero, and the clip contours are
// exactly `land`; that sum is constant on `F` (it changes only across a loop's edge), so one
// point of `R` gives it for all of `R`. The point read is the middle of the polygon's first
// edge moved a vanishing step into the polygon (`winding_about`'s shift, exact in integers: a
// loop edge along that edge is decided by the shift, square to it). (4) No area left: with a
// sum not zero `R` is clip land, so the exact difference has no area. Every meeting of a
// subject edge and a clip edge is then a lattice point (a vertex of one on the other, or the
// ends of a collinear overlap), and the clip's loops bound disjoint lands (a block's ring and
// its islands, other blocks' rings), so they never cross properly: the overlay splits edges
// only at lattice points and rounds nothing. What it may give is pieces of no area (along a
// shared edge), and `thin` of those, area 0 against any perimeter, is `true`. A sum of zero,
// or any check failed, falls through to the overlay.
//
// Arithmetic: exact. Every coordinate is first checked to lie within `OVERLAY_EXTENT_MM`
// (2^29) of the overlay's origin, the box's least corner (one out of range falls through:
// the overlay answers `false` there); differences are then below 2^30, `orient` and `dot`
// products below 2^61 in `i128`, and the doubled world coordinates of `winding_about` and
// `midpoint_in_polygon` stay far inside `i64` (the world frame is tens of kilometres).
// `O(n^2 + n v)` for the polygon's `n` edges (its simplicity) against the `v` edges of `land`
// whose boxes meet `b`; allocates only a short list of contacts when a loop edge touches it.
fn inside_without_overlay<'l>(
    polygon: &[Point],
    b: [i64; 4],
    land: impl Iterator<Item = &'l [Point]>,
) -> bool {
    let in_range = |r: [i64; 4]| {
        r[0] - b[0] >= -OVERLAY_EXTENT_MM
            && r[2] - b[0] <= OVERLAY_EXTENT_MM
            && r[1] - b[1] >= -OVERLAY_EXTENT_MM
            && r[3] - b[1] <= OVERLAY_EXTENT_MM
    };
    let area = twice_area(polygon);
    if !in_range(b) || area == 0 || !is_simple(polygon) {
        return false;
    }
    // the point read: twice the middle of the first edge, and the step into the polygon (left
    // of the edge when the polygon runs counter-clockwise)
    let (p0, p1) = (polygon[0], polygon[1]);
    let at = [p0[0] + p1[0], p0[1] + p1[1]];
    let d0 = sub(p1, p0);
    let shift = if area > 0 { [-d0[1], d0[0]] } else { [d0[1], -d0[0]] };
    let mut contacts: Vec<(i128, Point)> = Vec::new();
    let mut winding = 0;
    for l in land {
        let r = bounds_of(l);
        if !in_range(r) {
            return false;
        }
        for i in 0..l.len() {
            let (a, c) = (l[i], l[(i + 1) % l.len()]);
            let e = [a[0].min(c[0]), a[1].min(c[1]), a[0].max(c[0]), a[1].max(c[1])];
            if !super::super::large::meets(&e, b) {
                continue;
            }
            let in_box = b[0] <= e[0] && b[1] <= e[1] && e[2] <= b[2] && e[3] <= b[3];
            if !edge_stays_out(polygon, a, c, in_box, &mut contacts) {
                return false;
            }
        }
        // a point off a loop's box, and a vanishing step from it, have winding zero about it
        if 2 * r[0] <= at[0] && at[0] <= 2 * r[2] && 2 * r[1] <= at[1] && at[1] <= 2 * r[3] {
            winding += winding_about(std::slice::from_ref(&l), at, shift);
        }
    }
    winding != 0
}

// Whether no point of the loop edge from `a` to `c` lies inside the simple `polygon`, and the
// edge crosses none of its edges properly; `in_box`: the edge's box lies in the polygon's.
// With no proper crossing, the edge meets the polygon's outline only at lattice points (a
// polygon vertex on the edge, an end of the edge on the outline; the ends of a collinear
// overlap are among those): cut there, each piece between two contacts lies wholly on the
// outline or wholly off it, so inside or outside by its middle. An edge with no contact is
// one piece, outside when its box leaves the polygon's. `O(n)` and `O(k n)` for `k` contacts.
fn edge_stays_out(
    polygon: &[Point],
    a: Point,
    c: Point,
    in_box: bool,
    contacts: &mut Vec<(i128, Point)>,
) -> bool {
    let n = polygon.len();
    let d = sub(c, a);
    contacts.clear();
    for j in 0..n {
        let (p, q) = (polygon[j], polygon[(j + 1) % n]);
        if !segments_touch(a, c, p, q) {
            continue;
        }
        if cross_properly(a, c, p, q) {
            return false;
        }
        for x in [p, q].into_iter().filter(|&x| on_segment(a, c, x)) {
            contacts.push((dot(sub(x, a), d), x));
        }
        for x in [a, c].into_iter().filter(|&x| on_segment(p, q, x)) {
            contacts.push((dot(sub(x, a), d), x));
        }
    }
    if contacts.is_empty() {
        return !in_box || midpoint_in_polygon(polygon, a, c) != Place::Inside;
    }
    contacts.extend([(0, a), (len2(d), c)]);
    contacts.sort_unstable();
    contacts.dedup();
    contacts.windows(2).all(|w| midpoint_in_polygon(polygon, w[0].1, w[1].1) != Place::Inside)
}

/// Rule PF1-b's cover of the built polygon `polygon` (world millimetres, either way round) on its
/// own (section 20.32, "As built: round PF5"): rules 3 and 4 on the curb of the cells round the
/// lines listed within two cells of the polygon's cells, then [`covers`]. Every shape that can
/// meet the polygon is laid by a curb edge within one cell of its cells, and those edges are
/// zoned as from every line, so this is the cover a window or the blocks from nothing read.
/// The book's local step for a building. **Bound**: rules 3 and 4 on the cells within three
/// of the polygon's (`Ground::new`'s bound, no built land, no rule 5), then the cover's overlay.
pub(super) fn built_covered<'a>(reads: &Reads<'a>, polygon: &[Point]) -> bool {
    let world = reads.world;
    let none: &'a dyn Fn([i64; 4]) -> Vec<Vec<Point>> = &|_| Vec::new();
    let reads = Reads {
        curb_of: reads.curb_of,
        rings_of: reads.rings_of,
        lines: reads.lines,
        built: none,
        world,
    };
    let window: BTreeSet<Cell> = cells_of(world, bounds_of(polygon), 0).collect();
    let Inputs {
        lines,
        line_cells,
        read_cells,
        ..
    } = Inputs::of(&reads, &window);
    let mut counters = ZonedCounters::default();
    let (_, _, shapes) = lay_curb(&reads, &lines, &line_cells, &read_cells, &mut counters);
    let near = by_cells(world, &shapes);
    covers(world, &shapes, &near, &ccw(polygon.to_vec()))
}

// Every ring of the shapes, outer and holes.
pub(super) fn rings(shapes: Vec<Shape>) -> Vec<Vec<Point>> {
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
    lines: &[&FrontageLine],
    all: &FrontageLines,
    line_cells: &BTreeSet<Cell>,
) -> Zoned {
    // the street edges by cell, for the lines' lookups
    let mut by_cell: BTreeMap<Cell, Vec<(u32, usize)>> = BTreeMap::new();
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
    let mut zoned: Vec<(u32, i64, i64, u64, LineValue)> = Vec::new();
    let mut pieces: Vec<(u32, i64, i64)> = Vec::new();
    for line in lines {
        pieces.clear();
        for c in all.cells_of_line(line) {
            for &(s, e) in by_cell.get(&c).into_iter().flatten() {
                let (a, b) = sides.ends((s, e));
                let (side, start) = sides.place[s as usize][e].unwrap_or((NO_SIDE, 0));
                let length = round_len(len2(sub(b, a)));
                edge_pieces(&line.points, a, b, length, |m0, m1| {
                    pieces.push((side, start + length - m1, start + length - m0));
                });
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
    let mut out: Zoned = (sides.near.stretches.iter())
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

// Rule 3's match of the line `points` on the street edge `a -> b` (the chain's direction) of
// rounded length `length`, by 20.2's rule as `match_block` matches a block's side: the outline
// runs from the chain edge's end to its start, so each segment's zoned interval is given to
// `found` as `(m0, m1)` millimetres from `b`. `O(l log length)` for the line's `l` segments.
fn edge_pieces(points: &[Point], a: Point, b: Point, length: i64, mut found: impl FnMut(i64, i64)) {
    let t = LINE_TOLERANCE_MM;
    for w in points.windows(2) {
        let (p, q) = (w[0], w[1]);
        if p[0].min(q[0]) - t > a[0].max(b[0])
            || p[0].max(q[0]) + t < a[0].min(b[0])
            || p[1].min(q[1]) - t > a[1].max(b[1])
            || p[1].max(q[1]) + t < a[1].min(b[1])
        {
            continue;
        }
        if let Some((m0, m1)) = edge_interval(p, q, b, a, length) {
            found(m0, m1);
        }
    }
}

// Whether world cell `c` holds a street edge of open curb: the only edges rule 3's sides walk.
fn holds_street<'c>(curb_of: &dyn Fn(Cell) -> Option<&'c Curb>, c: Cell) -> bool {
    curb_of(c).is_some_and(|curb| {
        (curb.stretches.iter()).any(|st| st.edges.iter().any(|e| e.kind == EdgeKind::Street))
    })
}

/// Round PF2's fix 1 (section 20.32, "As built: round PF2"): whether the lines `step` (a line
/// step's added and dropped lines, or a gesture's drawn lines; those standing in `lines` are
/// told apart by id) can change the zoned land of open land, from nothing, on the curb that
/// `curb_of` reads. `false` proves they cannot, and the window rule need not run for them:
///
/// - (a) no line of `step` has a piece of rule 3 on a street edge of open curb in its cells
///   (`edge_pieces`, the match `zoning` makes, against every such edge, walked or not); and
/// - (b) no side of rule 3 that a standing line zones runs on into a cell the step's lines
///   alone list: every cell of theirs with a street edge is listed by a line of `lines` not in
///   `step`, or no cell round it with a street edge is.
///
/// Rules 4 to 7 read the lines only through rule 3's pieces and the sides it walks, so with
/// both the zoned shapes are the same before and after the step. **Bound**: `O(l c E n log m)`
/// for the `l` lines of `step` of `n` segments, the `c` cells of each (their boxes grown by
/// `T`) and the `E` curb edges there (`m` an edge's length in millimetres: the match's
/// halving), and nine cell lookups in the lines' cell list (`O(log L + k)`) for each such cell
/// with a street edge: it follows the step's lines and the curb of their cells, never
/// the city.
pub(super) fn step_moves_open_land<'c>(
    curb_of: &dyn Fn(Cell) -> Option<&'c Curb>,
    lines: &FrontageLines,
    step: &[&FrontageLine],
) -> bool {
    let world = *lines.world();
    let mut cells: BTreeSet<Cell> = BTreeSet::new();
    for line in step {
        for c in lines.cells_of_line(line) {
            cells.insert(c);
            let edges = curb_of(c).into_iter().flat_map(|curb| &curb.stretches);
            for st in edges {
                for e in (0..st.edges.len()).filter(|&e| st.edges[e].kind == EdgeKind::Street) {
                    let (a, b) = (st.points[e], st.end(e));
                    let mut matched = false;
                    edge_pieces(&line.points, a, b, round_len(len2(sub(b, a))), |_, _| {
                        matched = true;
                    });
                    if matched {
                        return true;
                    }
                }
            }
        }
    }
    let mut ids: Vec<u64> = step.iter().map(|l| l.id).collect();
    ids.sort_unstable();
    let mut found = Vec::new();
    let mut standing = |c: Cell| {
        lines.in_box(inner_box(c, &world), &mut found);
        found.iter().any(|id| ids.binary_search(id).is_err())
    };
    walk_moves(curb_of, &cells, &mut standing)
}

/// Round PF2's press: whether any line drawn in `area` (world millimetres: the box of every
/// line a gesture can write, grown by `T`) can change the zoned land of open land, the lines of
/// `lines` standing. `false` proves `step_moves_open_land` false for every such line, so the
/// gesture's previews need no copy of open land: no street edge of open curb in the area's
/// cells meets the area (a line's pieces lie within `T` of it, in its grown box), and (b) of
/// `step_moves_open_land` holds for every cell of the area. `O(c E)` for the `c` cells of
/// the area and their `E` curb edges, and nine lookups in the lines' cell list for each cell
/// with a street edge.
pub(super) fn area_moves_open_land<'c>(
    curb_of: &dyn Fn(Cell) -> Option<&'c Curb>,
    lines: &FrontageLines,
    area: [i64; 4],
) -> bool {
    let world = *lines.world();
    let cells: BTreeSet<Cell> = cells_of(&world, area, 0).collect();
    for &c in &cells {
        for st in curb_of(c).into_iter().flat_map(|curb| &curb.stretches) {
            for e in (0..st.edges.len()).filter(|&e| st.edges[e].kind == EdgeKind::Street) {
                let b = bounds_of(&[st.points[e], st.end(e)]);
                if super::super::large::meets(&b, area) {
                    return true;
                }
            }
        }
    }
    let mut found = Vec::new();
    let mut standing = |c: Cell| {
        lines.in_box(inner_box(c, &world), &mut found);
        !found.is_empty()
    };
    walk_moves(curb_of, &cells, &mut standing)
}

// (b) of `step_moves_open_land`: whether a cell of `cells` with a street edge is not `standing`
// (listed by a standing line) while a cell round it with a street edge is. Rule 3 walks a side
// across a cell line only into a cell its lines list (`Sides::along`), and a side crosses only
// into a cell that touches it; so when this is false, a side through a cell the step's lines
// alone list holds edges of such cells only, which no standing line has a piece on, and every
// other side is the same with and without them.
fn walk_moves<'c>(
    curb_of: &dyn Fn(Cell) -> Option<&'c Curb>,
    cells: &BTreeSet<Cell>,
    standing: &mut dyn FnMut(Cell) -> bool,
) -> bool {
    for &c in cells {
        if !holds_street(curb_of, c) || standing(c) {
            continue;
        }
        if neighbourhood(c).any(|n| n != c && holds_street(curb_of, n) && standing(n)) {
            return true;
        }
    }
    false
}

// Whether the curb edge `(s, e)` is zoned with a land use up to its end, or from its start
// (`start`). `O(k)` for its `k` zoned parts.
pub(super) fn zoned_at(sides: &Sides, zoned: &Zoned, (s, e): (u32, usize), start: bool) -> bool {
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

// Rule 4: the shapes of every zoned piece of curb, each with the cell and the curb edge that
// lays it (a curb return's own shapes with the return edge), appended to `out`. `O(z)` shapes
// for the `z` zoned edge parts, besides the walks over curb returns (at most `RETURN_WALK`
// edges each) and one overlay per return cut to one street.
fn lay(sides: &Sides, zoned: &Zoned, out: &mut Vec<Laid>) {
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
    // PROTOTYPE P80-D (test builds, off unless `P80_MODE` is set): at an inward corner (the
    // zoned street past the returns turns away from the land) the returns lay their aprons
    // whole and no apron is produced through the corner
    #[cfg(test)]
    let inward = crate::simulation::parcels::p80::block_maker()
        && other.is_some_and(|(ya, yb)| {
            let r = apron_reach(xa, xb, depth);
            let v = if forward { xb } else { xa };
            let m = [ya[0] + yb[0] - 2 * v[0], ya[1] + yb[1] - 2 * v[1]];
            crate::simulation::parcels::geom::dot(m, r) < 0
        });
    #[cfg(not(test))]
    let inward = false;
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
        if !inward {
            cut_return_to_streets(before, after, a, from, depth, out);
        }
        owners.resize(out.len(), r);
    }
    // `x`'s apron produced through the corner, up to the next street's first edge's line
    let Some(y) = street else {
        return;
    };
    if inward {
        return;
    }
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
