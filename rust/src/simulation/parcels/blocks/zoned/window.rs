// SPDX-License-Identifier: GPL-3.0-or-later

//! The window rule (`docs/parcels.md` section 20.32, "Amendment: round SU2", item 1): the
//! window's walk (step 3), the scope (step 4), the blocks made (step 5, through `make`), the
//! tie ranks, and the entries kept, dropped and made (step 6); and the standing entries
//! ([`OpenBlocks`]) the rule reads and its result updates.

use super::super::super::geom::{Place, point_in_polygon};
use super::super::super::types::Point;
use super::super::curb::cells_of;
use super::super::large::{Cell, cell_rectangle, meets};
use super::super::loops::bounds_of;
use super::super::overlay::{Shape, difference};
use super::super::{Defect, DefectCause, WORLD_CELL_MM, WorldFrame, in_order};
use super::land::{Ground, Inputs, Reads, grown_cells, rings};
use super::make::{Whole, fall_back, fall_back_corners, finish_whole, whole};
use super::{
    Held, OpenBlock, OpenBlocks, OpenDefect, POOL_CELLS, POOL_PARTS, ZONED_BLOCK_BOUND_MM,
    ZONED_EDIT_REACH_MM, ZonedBlocks, ZonedClass, ZonedCounters, ZonedEdit, ZonedWindow,
};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    // A test's switch: every whole block's base key is one, so that the tie ranks are read
    // (two blocks with equal keys have not been seen on real land).
    static ONE_KEY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Test only: makes every whole block's base key one value on this thread, so that the tie
/// ranks of the window rule are exercised.
#[cfg(test)]
pub(in crate::simulation::parcels) fn one_key_for_ties(on: bool) {
    ONE_KEY.with(|k| k.set(on));
}

// The box that holds every point.
const EVERYWHERE: [i64; 4] = [i64::MIN, i64::MIN, i64::MAX, i64::MAX];

// `E'`: the edit's boxes grown by `G`, its cells' rectangles, and the boxes of entries a tie
// brought into scope; or the whole world.
struct Region {
    world: bool,
    boxes: Vec<[i64; 4]>,
    // the world cells `E'` touches: `C0`
    cells: BTreeSet<Cell>,
}

impl Region {
    // `E'`: the edit's boxes grown by `G` and its cells' rectangles; then every curb edge of
    // the cells they touch that meets them, whole, grown by `G` (a zoned piece's shape runs the
    // piece's whole length along its curb edge, and an edge runs up to a cell's side, so the
    // shapes an edit changes reach `G` past the edges whose zoning or neighbours it changes,
    // not past the edit); the boxes of the built land that meets those (rule PF1-b: its cover
    // can change); the boxes of built land placed or released, as they are; and the boxes of
    // entries a tie brought in. `O(c E + b)` for the `c` cells, their `E` curb edges and the `b`
    // built polygons meeting the boxes.
    fn of(edit: &ZonedEdit, joined: &[[i64; 4]], reads: &Reads) -> Region {
        let world = reads.world;
        let g = ZONED_EDIT_REACH_MM;
        let grow = |b: [i64; 4]| [b[0] - g, b[1] - g, b[2] + g, b[3] + g];
        let mut boxes: Vec<[i64; 4]> = edit.boxes.iter().map(|&b| grow(b)).collect();
        boxes.extend(edit.cells.iter().map(|&c| cell_rectangle(c, world)));
        let mut cells: BTreeSet<Cell> = edit.cells.iter().copied().collect();
        for &b in &boxes {
            cells.extend(cells_of(world, b, 0));
        }
        let mut edges: BTreeSet<[i64; 4]> = BTreeSet::new();
        for &c in &cells {
            for st in (reads.curb_of)(c)
                .into_iter()
                .flat_map(|curb| &curb.stretches)
            {
                for e in 0..st.edges.len() {
                    let b = bounds_of(&[st.points[e], st.end(e)]);
                    if boxes.iter().any(|r| meets(&b, *r)) {
                        edges.insert(grow(b));
                    }
                }
            }
        }
        boxes.extend(edges);
        // Rule PF1-b (round PF5): every zoned shape the edit changes lies in the boxes so far
        // (`G`'s sufficiency), and a built polygon's cover reads only the shapes that share a
        // point with it, so a polygon whose cover the edit can change meets them. Such a polygon
        // lays its shape or stops laying it: its box joins `E'`, as a built record's would.
        if !edit.world {
            let shaped = boxes.clone();
            let mut held: BTreeSet<[i64; 4]> = BTreeSet::new();
            for b in shaped {
                held.extend((reads.built)(b).iter().map(|p| bounds_of(p)));
            }
            boxes.extend(held);
        }
        // Built land's boxes as they are (rule PF1-a, section 20.32, "As built: round PF2"):
        // rules 3 and 4 do not read built land, so the one zoned shape a built record added or
        // released changes is its own polygon, which lies in its box; no curb edge's shape
        // changes for it, so neither `G` nor the whole edges are added.
        boxes.extend(edit.built.iter().copied());
        boxes.extend(joined);
        for &b in &boxes {
            cells.extend(cells_of(world, b, 0));
        }
        if edit.world {
            // every cell that holds land: those of the lines and of the built land
            for line in reads.lines.iter() {
                cells.extend(reads.lines.cells_of_line(line));
            }
            let all = [world.origin[0], world.origin[1], world.far[0], world.far[1]];
            for polygon in (reads.built)(all) {
                cells.extend(cells_of(world, bounds_of(&polygon), 0));
            }
        }
        Region {
            world: edit.world,
            boxes,
            cells,
        }
    }

    fn meets(&self, b: [i64; 4]) -> bool {
        self.world || self.boxes.iter().any(|r| meets(&b, *r))
    }
}

// The reach of the window rule in world cells from `C0`, the cells of `E'` (section 20.32, "As
// built: round U4c", "The reach"; rule 7's bound is two cells).
//
// - A part asked because it meets `E'`, while not over, has a box within the bound that meets
//   a box of `E'`: its cells lie within two of that box's cells, and so do those of a whole
//   entry in scope. `Q` holds the cells of and round such boxes: within 3 of `C0`
//   (`SCOPE_REACH_CELLS`). The entries the rule asks for are listed in `C0`, in those boxes'
//   cells or round `Q`: within 4 (`ENTRY_REACH_CELLS`).
// - A part asked because its box touches a cell `c` round `Q` (within 4), while not over, has
//   a box within the bound that holds a point of `c`: its land lies within two cells of `c`,
//   and a vertex of it on a cell line brings in the cell across, one more. The same count
//   holds a part that meets `E'`. So the window lies within 4 + 3 = 7 cells of `C0`
//   (`WINDOW_REACH_CELLS`).
// - The ground reads the lines listed within two cells of the window and the curb round their
//   cells: within 10 (`READ_REACH_CELLS`). Built land that meets a cell of the window has the
//   curb round its own cells read besides (the caller's to add: a polygon has no bound).
const _: () = assert!(ZONED_BLOCK_BOUND_MM == 2 * WORLD_CELL_MM, "the reach counts the bound as two cells");
pub(super) const SCOPE_REACH_CELLS: i32 = 3;
pub(super) const ENTRY_REACH_CELLS: i32 = 4;
pub(super) const WINDOW_REACH_CELLS: i32 = 7;
pub(super) const READ_REACH_CELLS: i32 = 10;

// The least and greatest cell of the box that holds `cells`; `None` for no cell. `O(c)`.
pub(super) fn cell_box(cells: &BTreeSet<Cell>) -> Option<[Cell; 2]> {
    let first = *cells.first()?;
    Some(cells.iter().fold([first, first], |[lo, hi], c| {
        [(lo.0.min(c.0), lo.1.min(c.1)), (hi.0.max(c.0), hi.1.max(c.1))]
    }))
}

// Whether every cell of `cells` lies within `k` cells of the box `reach` of cells.
fn within_reach(cells: &BTreeSet<Cell>, reach: [Cell; 2], k: i32) -> bool {
    let [lo, hi] = reach;
    (cells.iter()).all(|c| {
        lo.0 - k <= c.0 && c.0 <= hi.0 + k && lo.1 - k <= c.1 && c.1 <= hi.1 + k
    })
}

// A part's class (step 3).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Over,
    Under,
}

fn over(b: [i64; 4]) -> bool {
    b[2] - b[0] > ZONED_BLOCK_BOUND_MM || b[3] - b[1] > ZONED_BLOCK_BOUND_MM
}

// The cells outside `window` that a vertex of `part` touches: where the part runs on to the
// window's edge, the cells across it (a part's land is cut at each cell's rectangle, so land
// that runs on across a line has its vertices on the line). `O(n)` for its `n` vertices.
fn open_cells(part: &Shape, window: &BTreeSet<Cell>, world: &WorldFrame) -> BTreeSet<Cell> {
    let mut open = BTreeSet::new();
    for &p in std::iter::once(&part.outer).chain(&part.holes).flatten() {
        let (x, z) = world.cell_of(p);
        let on = |axis: usize| (p[axis] - world.origin[axis]).rem_euclid(WORLD_CELL_MM) == 0;
        let xs: &[i32] = if on(0) { &[-1, 0] } else { &[0] };
        let zs: &[i32] = if on(1) { &[-1, 0] } else { &[0] };
        for &i in xs {
            for &j in zs {
                let c = (x + i, z + j);
                if !window.contains(&c) {
                    open.insert(c);
                }
            }
        }
    }
    open
}

// The part among `candidates` that holds `piece` (a piece of one cell's land, which lies in
// exactly one part): the first whose box holds the piece's box and that holds one of its
// vertices strictly, else the first such that holds none of them outside. `O(k n)`.
fn owner(piece: &Shape, parts: &[Shape], candidates: &[usize]) -> Option<usize> {
    let pb = bounds_of(&piece.outer);
    let holds = |b: [i64; 4]| b[0] <= pb[0] && b[1] <= pb[1] && pb[2] <= b[2] && pb[3] <= b[3];
    let mut fallback = None;
    for &i in candidates {
        let part = &parts[i];
        if !holds(bounds_of(&part.outer)) {
            continue;
        }
        let place = |p| {
            let outer = point_in_polygon(&part.outer, p);
            let hole = (part.holes.iter())
                .map(|h| point_in_polygon(h, p))
                .max_by_key(|&h| match h {
                    Place::Outside => 0,
                    Place::OnOutline => 1,
                    Place::Inside => 2,
                })
                .unwrap_or(Place::Outside);
            match (outer, hole) {
                (Place::Outside, _) | (_, Place::Inside) => Place::Outside,
                (Place::Inside, Place::Outside) => Place::Inside,
                _ => Place::OnOutline,
            }
        };
        let places: Vec<Place> = piece.outer.iter().map(|&p| place(p)).collect();
        if places.contains(&Place::Inside) {
            return Some(i);
        }
        if fallback.is_none() && !places.contains(&Place::Outside) {
            fallback = Some(i);
        }
    }
    fallback
}

// What the window found when its walk and its scope stopped growing.
struct Found<'a> {
    ground: Ground<'a>,
    parts: Vec<Shape>,
    class: Vec<Option<Class>>,
    // each cell's land in the window, `None` where the overlay found its input out of range
    land: BTreeMap<Cell, Option<Vec<Shape>>>,
    window: BTreeSet<Cell>,
    q: BTreeSet<Cell>,
    join_failed: bool,
}

// Steps 1 to 4: the window grown until every part asked is classed and the scope `Q` holds
// still. A cell's land is made once (`land` keeps it across the window's growths); the curb,
// its zoning and its shapes are read again for each window (they are cheap beside the
// overlays). `O(g)` rounds for the `g` growths, each bounded as `Ground::new` and the overlays.
fn walk<'a>(
    reads: &Reads<'a>,
    standing: &OpenBlocks,
    region: &Region,
    counters: &mut ZonedCounters,
) -> Found<'a> {
    let world = reads.world;
    let near0 = grown_cells(&region.cells, 1);
    let mut window = near0.clone();
    let mut q: BTreeSet<Cell> = BTreeSet::new();
    let mut land: BTreeMap<Cell, Option<Vec<Shape>>> = BTreeMap::new();
    // the last window's ground and join, kept while a growth changes neither (the new cells
    // hold no line, built land or zoned land that they read)
    let mut kept: Option<(Inputs, Ground<'a>)> = None;
    let mut joined: Option<(Vec<Cell>, Vec<Shape>, bool)> = None;
    loop {
        let inputs = Inputs::of(reads, &window);
        let ground = match kept.take() {
            Some((held, ground)) if held == inputs => ground,
            _ => Ground::new(reads, &inputs, counters),
        };
        let todo: Vec<Cell> = (window.iter())
            .filter(|c| !land.contains_key(c))
            .copied()
            .collect();
        for (c, (overlays, vertices, pieces)) in todo.iter().zip(ground.cell_land(reads, &todo)) {
            counters.overlays += overlays;
            counters.overlay_vertices += vertices;
            land.insert(*c, pieces);
        }
        // the cells' pieces joined across the lines, once for one set of pieces
        let holding: Vec<Cell> = (window.iter())
            .filter(|c| {
                land.get(c)
                    .is_some_and(|l| l.as_ref().is_none_or(|p| !p.is_empty()))
            })
            .copied()
            .collect();
        let (parts, join_failed) = match joined.take() {
            Some((cells, parts, failed)) if cells == holding => (parts, failed),
            _ => {
                let contours: Vec<Vec<Point>> = (holding.iter())
                    .filter_map(|c| land.get(c).and_then(Option::as_ref))
                    .flat_map(|pieces| rings(pieces.clone()))
                    .collect();
                counters.overlays += 1;
                counters.overlay_vertices += contours.iter().map(Vec::len).sum::<usize>() as u64;
                match difference(world.origin, &contours, &[]) {
                    Some(parts) => (parts, false),
                    None => (Vec::new(), true),
                }
            }
        };
        match classify(standing, region, &near0, &mut window, &mut q, &parts, world) {
            Some(class) => {
                return Found {
                    ground,
                    parts,
                    class,
                    land,
                    window,
                    q,
                    join_failed,
                };
            }
            None => {
                kept = Some((inputs, ground));
                joined = Some((holding, parts, join_failed));
            }
        }
    }
}

// Steps 3 and 4 on the parts of `window`: the class of every part that meets `E'` or lays
// land round a cell of `Q`, and `Q`. `None` when the window must grow (it is grown); else the
// classes, `Q` grown as step 4 says.
fn classify(
    standing: &OpenBlocks,
    region: &Region,
    near0: &BTreeSet<Cell>,
    window: &mut BTreeSet<Cell>,
    q: &mut BTreeSet<Cell>,
    parts: &[Shape],
    world: &WorldFrame,
) -> Option<Vec<Option<Class>>> {
    loop {
        let round_q = grown_cells(q, 1);
        let mut class: Vec<Option<Class>> = vec![None; parts.len()];
        let mut grow: BTreeSet<Cell> = BTreeSet::new();
        for (i, part) in parts.iter().enumerate() {
            let b = bounds_of(&part.outer);
            let asked = region.meets(b) || cells_of(world, b, 0).any(|c| round_q.contains(&c));
            if !asked {
                continue;
            }
            if over(b) {
                class[i] = Some(Class::Over);
                continue;
            }
            let open = open_cells(part, window, world);
            if open.is_empty() {
                class[i] = Some(Class::Under);
            } else {
                grow.extend(open);
            }
        }
        if !grow.is_empty() {
            window.extend(grow);
            return None;
        }
        // Step 4: the fall-back's cells. None when no part is over and no parted entry is
        // listed in `C0` and the cells round it.
        let any_over = class.contains(&Some(Class::Over));
        if any_over || standing.parted_listed(near0) {
            let mut more = near0.clone();
            for entry in standing.whole_in_scope(region) {
                more.extend(grown_cells(&cells_of(world, entry, 0).collect(), 1));
            }
            // Only an under part that meets `E'` widens `Q` (round U4c): parted blocks can stand
            // on its land, which was a zoning over the bound or part of one before the edit. An
            // under part that does not meet `E'` is the zoning that stood, under before as now,
            // so no parted block stands on its land and none beside it changes for its sake;
            // asked because it lies round `Q`, it is classed for the fall-back and no more.
            for (i, part) in parts.iter().enumerate() {
                let b = bounds_of(&part.outer);
                if class[i] != Some(Class::Under) || !region.meets(b) {
                    continue;
                }
                let cells: BTreeSet<Cell> = cells_of(world, b, 0).collect();
                if standing.parted_listed(&cells) {
                    more.extend(grown_cells(&cells, 1));
                }
            }
            if !more.is_subset(q) {
                q.extend(more);
                let need = grown_cells(q, 1);
                if !need.is_subset(window) {
                    window.extend(need);
                    return None;
                }
                // the same window: class the parts round the new cells of `Q`
                continue;
            }
        }
        return Some(class);
    }
}

// Rule 7's land round each cell of `Q`: the pieces of the cells within one of it that lie in
// parts over the bound, as rings, by cell. `O(p k n)` for the `p` pieces against the `k`
// parts listed in their cells.
fn over_land(found: &Found, world: &WorldFrame) -> BTreeMap<Cell, Vec<Vec<Point>>> {
    let mut parts_by_cell: BTreeMap<Cell, Vec<usize>> = BTreeMap::new();
    for (i, part) in found.parts.iter().enumerate() {
        for c in cells_of(world, bounds_of(&part.outer), 0) {
            parts_by_cell.entry(c).or_default().push(i);
        }
    }
    let mut out: BTreeMap<Cell, Vec<Vec<Point>>> = BTreeMap::new();
    for c in grown_cells(&found.q, 1) {
        let (Some(Some(pieces)), Some(candidates)) = (found.land.get(&c), parts_by_cell.get(&c))
        else {
            continue;
        };
        for piece in pieces {
            let part = owner(piece, &found.parts, candidates);
            if part.is_some_and(|i| found.class[i] == Some(Class::Over)) {
                out.entry(c).or_default().extend(rings(vec![piece.clone()]));
            }
        }
    }
    out
}

/// The boxes of `E'` for `edit`, world millimetres.
pub(super) fn region_boxes(reads: &Reads, edit: &ZonedEdit) -> Vec<[i64; 4]> {
    Region::of(edit, &[], reads).boxes
}

/// The least and greatest cell of `C0`, the cells of `E'`, for `edit`; `None` for an edit of
/// no box and no cell.
pub(super) fn region_cell_box(reads: &Reads, edit: &ZonedEdit) -> Option<[Cell; 2]> {
    cell_box(&Region::of(edit, &[], reads).cells)
}

/// The window rule for `edit` on `standing`: see [`super::BlockStore::zoned_window`].
pub(super) fn window(reads: &Reads, standing: &OpenBlocks, edit: &ZonedEdit) -> ZonedWindow {
    // the boxes of standing entries a tie brings into scope
    let mut joined: Vec<[i64; 4]> = Vec::new();
    loop {
        let mut counters = ZonedCounters::default();
        let region = Region::of(edit, &joined, reads);
        let found = walk(reads, standing, &region, &mut counters);
        // the proven reach holds on every edit but the whole world's (and where the join's
        // overlay failed, whose defect is listed over the whole world)
        debug_assert!(
            region.world
                || found.join_failed
                || standing.defects.values().any(|d| d.zoning == EVERYWHERE)
                || cell_box(&region.cells).is_none_or(|reach| {
                    within_reach(&found.q, reach, SCOPE_REACH_CELLS)
                        && within_reach(&found.window, reach, WINDOW_REACH_CELLS)
                }),
            "the window grew past its proven reach"
        );
        match put_in_place(reads, standing, &region, found, counters) {
            Ok(done) => return done,
            Err(more) => joined.extend(more),
        }
    }
}

// Steps 5 and 6, or the boxes of standing entries out of scope that share a base key with a
// block made or an entry in scope (a tie rank to be read again with them).
fn put_in_place(
    reads: &Reads,
    standing: &OpenBlocks,
    region: &Region,
    found: Found,
    mut counters: ZonedCounters,
) -> Result<ZonedWindow, Vec<[i64; 4]>> {
    let world = reads.world;
    counters.window_cells = found.window.len() as u64;
    counters.fall_back_cells = found.q.len() as u64;
    counters.parts = found.parts.len() as u64;
    counters.parted = found
        .class
        .iter()
        .filter(|c| **c == Some(Class::Over))
        .count() as u64;

    // the scope: whole entries whose box meets `E'`, parted entries of the cells of `Q`
    let scope = standing.in_scope(region, &found.q);
    counters.in_scope = scope.len() as u64;

    // Step 5: every part under the bound whose box meets `E'`, whole (rule 6), in parallel
    // from `POOL_PARTS` parts
    let under: Vec<&Shape> = (found.parts.iter().enumerate())
        .filter(|&(i, p)| found.class[i] == Some(Class::Under) && region.meets(bounds_of(&p.outer)))
        .map(|(_, p)| p)
        .collect();
    type Read = Result<Option<Whole>, (Defect, [i64; 4])>;
    let read: Vec<Read> =
        crate::thread_pools::map_short_on_caller(&under, under.len(), POOL_PARTS, |p| {
            whole(p, &found.ground, world).map_err(|d| (d, bounds_of(&p.outer)))
        });
    let mut wholes: Vec<Whole> = Vec::new();
    let mut defects: Vec<OpenDefect> = Vec::new();
    for r in read {
        match r {
            Ok(Some(w)) => wholes.push(w),
            Ok(None) => counters.dropped += 1,
            Err((defect, zoning)) => defects.push(OpenDefect {
                defect,
                class: ZonedClass::Whole,
                zoning,
            }),
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    if ONE_KEY.with(|k| k.get()) {
        for w in &mut wholes {
            w.base = 0x7E57_B10C;
        }
    }
    // The tie rank among whole blocks of one base key reads every block with that key: a
    // standing entry out of scope that shares one with a block made, or with an entry in
    // scope, joins the scope. One lookup by key each.
    let mut bases: BTreeSet<u64> = wholes.iter().map(|w| w.base).collect();
    bases.extend((scope.iter()).filter_map(|h| {
        match h {
            Held::Block(key) => standing
                .blocks
                .get(key)
                .filter(|b| b.class == ZonedClass::Whole)
                .map(|b| b.base),
            Held::Defect(_) => None,
        }
    }));
    let mut join: Vec<[i64; 4]> = Vec::new();
    for base in bases {
        for &(_, key) in standing.by_base.range((base, 0)..=(base, u64::MAX)) {
            if !scope.contains(&Held::Block(key)) {
                join.push(standing.blocks[&key].zoning);
            }
        }
    }
    if !join.is_empty() {
        return Err(join);
    }
    let (blocks, faults) = finish_whole(wholes, world);
    let mut made: Vec<OpenBlock> = (blocks.into_iter())
        .map(|(block, base, zoning)| OpenBlock {
            block,
            class: ZonedClass::Whole,
            base,
            zoning,
        })
        .collect();
    defects.extend(faults.into_iter().map(|(defect, zoning)| OpenDefect {
        defect,
        class: ZonedClass::Whole,
        zoning,
    }));

    // Rule 7's fall-back for every cell of `Q`, in parallel from `POOL_CELLS` cells, each cell
    // of `Q` counted as the nine cells whose land it reads
    if !found.q.is_empty() {
        let corners = fall_back_corners(&found.ground, world);
        let over = over_land(&found, world);
        let cells: Vec<Cell> = found.q.iter().copied().collect();
        type Parted = Option<(Cell, Vec<super::super::RoadBlock>, Vec<Defect>)>;
        let parted: Vec<Parted> =
            crate::thread_pools::map_short_on_caller(&cells, 9 * cells.len(), POOL_CELLS, |&q| {
                let land: Vec<Vec<Point>> = (grown_cells(&BTreeSet::from([q]), 1).iter())
                    .filter_map(|c| over.get(c))
                    .flatten()
                    .cloned()
                    .collect();
                if land.is_empty() {
                    return None;
                }
                let (blocks, defects) = fall_back(q, &land, &found.ground, &corners, world);
                Some((q, blocks, defects))
            });
        for (q, blocks, faults) in parted.into_iter().flatten() {
            made.extend(blocks.into_iter().map(|block| OpenBlock {
                zoning: world_box(&block),
                block,
                class: ZonedClass::Parted { cell: q },
                base: 0,
            }));
            defects.extend(faults.into_iter().map(|defect| OpenDefect {
                defect,
                class: ZonedClass::Parted { cell: q },
                zoning: cell_rectangle(q, world),
            }));
        }
    }

    // the land that gave no part: a cell's land out of the overlay's range, the join's
    for (&c, pieces) in &found.land {
        let r = cell_rectangle(c, world);
        if pieces.is_none() && region.meets(r) {
            defects.push(OpenDefect {
                defect: Defect {
                    cause: DefectCause::LandOutOfRange,
                    at: world.cell_corner(c),
                    owners: Vec::new(),
                },
                class: ZonedClass::Whole,
                zoning: r,
            });
        }
    }
    if found.join_failed {
        defects.push(OpenDefect {
            defect: Defect {
                cause: DefectCause::LandOutOfRange,
                at: world.origin,
                owners: Vec::new(),
            },
            class: ZonedClass::Whole,
            zoning: EVERYWHERE,
        });
    }

    // Step 6: a standing entry in scope made again the same is kept, any other dropped; a
    // block made that does not stand is made.
    made.sort_by_key(|m| m.block.input.key);
    counters.made = made.len() as u64;
    counters.largest_outline = (made.iter())
        .map(|m| m.block.input.outline.len() as u64)
        .max()
        .unwrap_or(0);
    let mut done = ZonedWindow::default();
    for m in made {
        let key = m.block.input.key;
        debug_assert!(
            scope.contains(&Held::Block(key)) || !standing.blocks.contains_key(&key),
            "a block made has the key of a standing block out of scope"
        );
        if scope.contains(&Held::Block(key)) && standing.blocks.get(&key) == Some(&m) {
            done.keep.push(key);
        } else {
            done.make.push(m);
        }
    }
    for held in &scope {
        match *held {
            Held::Block(key) if done.keep.binary_search(&key).is_err() => done.drop.push(key),
            Held::Defect(number) => done.drop_defects.push(number),
            Held::Block(_) => {}
        }
    }
    counters.kept = done.keep.len() as u64;
    done.make_defects = defects;
    done.counters = counters;
    Ok(done)
}

// A block's outline box in world millimetres.
fn world_box(block: &super::super::RoadBlock) -> [i64; 4] {
    let b = bounds_of(&block.input.outline);
    let o = block.origin;
    [b[0] + o[0], b[1] + o[1], b[2] + o[0], b[3] + o[1]]
}

impl OpenBlocks {
    /// No entry, in `world`.
    pub fn new(world: WorldFrame) -> OpenBlocks {
        OpenBlocks {
            blocks: BTreeMap::new(),
            defects: BTreeMap::new(),
            next_defect: 0,
            by_cell: BTreeSet::new(),
            by_base: BTreeSet::new(),
            world,
        }
    }

    /// Puts a window's result in place: its dropped entries out, its made ones in (the kept
    /// stand). `O((d + m) (log B + c))` for the `d` dropped and `m` made entries and the `c`
    /// cells each box touches.
    pub fn apply(&mut self, done: ZonedWindow) {
        for key in done.drop {
            if let Some(entry) = self.blocks.remove(&key) {
                self.unlist(entry.zoning, Held::Block(key));
                if entry.class == ZonedClass::Whole {
                    self.by_base.remove(&(entry.base, key));
                }
            }
        }
        for number in done.drop_defects {
            if let Some(entry) = self.defects.remove(&number) {
                self.unlist(entry.zoning, Held::Defect(number));
            }
        }
        for entry in done.make {
            let key = entry.block.input.key;
            self.list(entry.zoning, Held::Block(key));
            if entry.class == ZonedClass::Whole {
                self.by_base.insert((entry.base, key));
            }
            self.blocks.insert(key, entry);
        }
        for entry in done.make_defects {
            let number = self.next_defect;
            self.next_defect += 1;
            self.list(entry.zoning, Held::Defect(number));
            self.defects.insert(number, entry);
        }
    }

    /// The entries as the maker gives blocks from nothing (no counters): blocks and defects in
    /// [`super::super::RoadBlocks`]' order, the parted keys ascending. `O(B log B)`.
    pub fn zoned(&self) -> ZonedBlocks {
        let ordered = in_order(
            self.blocks.values().map(|e| e.block.clone()).collect(),
            self.defects.values().map(|e| e.defect.clone()).collect(),
        );
        let parted = (self.blocks.iter())
            .filter(|(_, e)| matches!(e.class, ZonedClass::Parted { .. }))
            .map(|(&key, _)| key)
            .collect();
        ZonedBlocks {
            blocks: ordered.blocks,
            parted,
            defects: ordered.defects,
            counters: ZonedCounters::default(),
        }
    }

    /// The entry with key `key`. `O(log B)`.
    pub fn get(&self, key: u64) -> Option<&OpenBlock> {
        self.blocks.get(&key)
    }

    /// Puts into `out` (cleared first) the keys of the blocks listed in world cell `cell` (by
    /// the boxes they are listed by), ascending, each once. `O(k)` for the `k` entries listed
    /// there and `O(log B)` to find them; no allocation once `out` has grown.
    pub fn blocks_in_cell(&self, cell: (i32, i32), out: &mut Vec<u64>) {
        out.clear();
        self.push_blocks_in_cell(cell, out);
    }

    /// [`Self::blocks_in_cell`] appended to `out` as it stands, with no clearing.
    pub fn push_blocks_in_cell(&self, cell: (i32, i32), out: &mut Vec<u64>) {
        let from = (cell, Held::Block(0));
        for &(_, held) in self.by_cell.range(from..).take_while(|(at, _)| *at == cell) {
            if let Held::Block(key) = held {
                out.push(key);
            }
        }
    }

    /// Puts into `out` (cleared first) the place and cause of each defect listed in a world
    /// cell the box `b` (world millimetres) touches, by place (a defect listed in several of
    /// those cells once a cell): what a line step compares before and after it (`PARCEL-74`
    /// fix (ii)). `O(c log B + d log d)` for the box's `c` cells and the `d` defects listed
    /// there; no allocation with none.
    pub fn defects_in(&self, b: [i64; 4], out: &mut Vec<(Point, DefectCause)>) {
        out.clear();
        for cell in cells_of(&self.world, b, 0) {
            let from = (cell, Held::Defect(0));
            for &(_, held) in self.by_cell.range(from..).take_while(|(at, _)| *at == cell) {
                if let Held::Defect(n) = held {
                    let defect = &self.defects[&n].defect;
                    out.push((defect.at, defect.cause));
                }
            }
        }
        out.sort_unstable_by_key(|d| d.0);
    }

    /// A copy of the entries (blocks and defects) listed in a world cell the box `b` (world
    /// millimetres) touches, each with all its listings: what the zoning tool's live preview
    /// gives the window rule off the core (section 20.32, round U2b). Equal to the whole for
    /// every question the window asks of the cells in the box. `O(c log B + k (log B + c'))`
    /// for the box's `c` cells and the `k` entries listed there.
    pub fn copy_in(&self, b: [i64; 4]) -> OpenBlocks {
        let mut out = OpenBlocks::new(self.world);
        out.next_defect = self.next_defect;
        let cells: BTreeSet<Cell> = cells_of(&self.world, b, 0).collect();
        let held: BTreeSet<Held> = self.listed(&cells).collect();
        for h in held {
            match h {
                Held::Block(key) => {
                    let entry = self.blocks[&key].clone();
                    out.list(entry.zoning, h);
                    if entry.class == ZonedClass::Whole {
                        out.by_base.insert((entry.base, key));
                    }
                    out.blocks.insert(key, entry);
                }
                Held::Defect(n) => {
                    let entry = self.defects[&n].clone();
                    out.list(entry.zoning, h);
                    out.defects.insert(n, entry);
                }
            }
        }
        out
    }

    /// A copy of the blocks whose outline's box meets the box `b` (world millimetres), with
    /// their listings, and no defect: what the zoning tool's press copies where no line in its
    /// area can move the zoned land of open land (round PF2), the entries a gesture's lines can
    /// still match by their outline. `O(c log B + k (log B + c'))` as [`Self::copy_in`].
    pub fn copy_meeting(&self, b: [i64; 4]) -> OpenBlocks {
        let mut out = OpenBlocks::new(self.world);
        out.next_defect = self.next_defect;
        let cells: BTreeSet<Cell> = cells_of(&self.world, b, 0).collect();
        for h in self.listed(&cells) {
            let Held::Block(key) = h else {
                continue;
            };
            let entry = &self.blocks[&key];
            if out.blocks.contains_key(&key) || !meets(&world_box(&entry.block), b) {
                continue;
            }
            out.list(entry.zoning, h);
            if entry.class == ZonedClass::Whole {
                out.by_base.insert((entry.base, key));
            }
            out.blocks.insert(key, entry.clone());
        }
        out
    }

    /// Every standing block by ascending key. `O(1)` to start.
    pub fn iter(&self) -> impl Iterator<Item = (u64, &OpenBlock)> + '_ {
        self.blocks.iter().map(|(&key, entry)| (key, entry))
    }

    /// How many blocks stand.
    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    /// Whether no block stands.
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    fn cells(&self, b: [i64; 4]) -> Vec<Cell> {
        // an entry over the whole world is listed in its origin's cell
        let b = if b == EVERYWHERE {
            [
                self.world.origin[0],
                self.world.origin[1],
                self.world.origin[0],
                self.world.origin[1],
            ]
        } else {
            b
        };
        cells_of(&self.world, b, 0).collect()
    }

    fn list(&mut self, b: [i64; 4], held: Held) {
        for c in self.cells(b) {
            self.by_cell.insert((c, held));
        }
    }

    fn unlist(&mut self, b: [i64; 4], held: Held) {
        for c in self.cells(b) {
            self.by_cell.remove(&(c, held));
        }
    }

    // The entries listed in the cells `cells`. `O(c log B + k)`.
    fn listed<'s>(&'s self, cells: &'s BTreeSet<Cell>) -> impl Iterator<Item = Held> + 's {
        (cells.iter()).flat_map(move |&c| {
            let from = (c, Held::Block(0));
            (self.by_cell.range(from..))
                .take_while(move |(at, _)| *at == c)
                .map(|&(_, held)| held)
        })
    }

    fn class_of(&self, held: Held) -> (ZonedClass, [i64; 4]) {
        match held {
            Held::Block(key) => (self.blocks[&key].class, self.blocks[&key].zoning),
            Held::Defect(n) => (self.defects[&n].class, self.defects[&n].zoning),
        }
    }

    /// The box holding `region` (world millimetres) and the zoning of every whole entry whose
    /// zoning's box meets it; `None` when an entry or defect that is not whole (rule 7's
    /// fall-back) is listed in a world cell within one of those `region` touches. The zoning
    /// tool's press bounds its copy by it (section 20.32, "As built: round U2c"): every part an
    /// edit in `region` can make lies in this box. `O(c log B + k)` for the `c` cells and the
    /// `k` entries listed there.
    pub fn whole_reach(&self, region: [i64; 4]) -> Option<[i64; 4]> {
        let cells = grown_cells(&cells_of(&self.world, region, 0).collect(), 1);
        let mut reach = region;
        for held in self.listed(&cells) {
            let (class, b) = self.class_of(held);
            if class != ZonedClass::Whole {
                return None;
            }
            if meets(&b, region) {
                reach = [
                    reach[0].min(b[0]),
                    reach[1].min(b[1]),
                    reach[2].max(b[2]),
                    reach[3].max(b[3]),
                ];
            }
        }
        Some(reach)
    }

    // Whether a parted entry is listed in one of `cells`.
    fn parted_listed(&self, cells: &BTreeSet<Cell>) -> bool {
        self.listed(cells)
            .any(|h| matches!(self.class_of(h).0, ZonedClass::Parted { .. }))
    }

    // The boxes of the whole entries whose boxes meet `E'`.
    fn whole_in_scope(&self, region: &Region) -> Vec<[i64; 4]> {
        let cells = self.region_cells(region);
        (self.listed(&cells))
            .map(|h| self.class_of(h))
            .filter(|&(class, b)| class == ZonedClass::Whole && region.meets(b))
            .map(|(_, b)| b)
            .collect()
    }

    // The cells to search for entries meeting `E'`: every cell listed, for the whole world.
    fn region_cells(&self, region: &Region) -> BTreeSet<Cell> {
        if region.world {
            self.by_cell.iter().map(|&(c, _)| c).collect()
        } else {
            region.cells.clone()
        }
    }

    // The scope (step 4): whole entries whose boxes meet `E'`, parted entries of the cells of
    // `q`, each once.
    fn in_scope(&self, region: &Region, q: &BTreeSet<Cell>) -> BTreeSet<Held> {
        let mut scope = BTreeSet::new();
        let cells = self.region_cells(region);
        for h in self.listed(&cells) {
            let (class, b) = self.class_of(h);
            if class == ZonedClass::Whole && region.meets(b) {
                scope.insert(h);
            }
        }
        let round = grown_cells(q, 1);
        for h in self.listed(&round) {
            if let ZonedClass::Parted { cell } = self.class_of(h).0
                && q.contains(&cell)
            {
                scope.insert(h);
            }
        }
        scope
    }
}
