// SPDX-License-Identifier: GPL-3.0-or-later

//! The parcels of the land being zoned, live during the drag (`PARCEL-09`, round F3;
//! `docs/parcels.md` sections 20.6 and 20.16): the blocks the drag's lines can zone, cut as the
//! commit of the same lines will cut them, drawn in place of the standing outlines of those
//! blocks. Round X1 built it for the paint's texels at rest; round F3 feeds it the drag's lines
//! at every move.
//!
//! **Under the core** ([`RestCopy::of`]) only copies are made, once a press: the blocks of the
//! store whose bounding boxes meet the drag's area (the box of every line the drag can write,
//! grown by the tolerance `T`), the frontage lines, the built parcels and taken land that meet
//! those blocks' box ([`BuiltParcels::near`]) and, for each render chunk that draws one of the
//! blocks, its standing parcels by block ([`parcels_in_chunk`]). No match, no cut. For zoned
//! open land it copies what a move's window rule can read and the chunks its blocks can draw in,
//! bounded by the zonings round the area where they are under rule 7's bound (section 20.32,
//! "As built: round U2c"), else by the window rule's own reach, the store's part of it by
//! pointer ("As built: round U4c").
//!
//! [`BuiltParcels::near`]: crate::simulation::parcels::book::BuiltParcels::near
//!
//! **Off the core** the built land is indexed once ([`RestCopy::index`]) and each move's lines
//! are cut ([`RestPlan::cut`]): a copy of the lines takes the gesture's lines under the ids the
//! commit will give them, and every copied block whose box meets a gesture line's box grown by
//! `T` (the blocks a line step matches again, `book/lines.rs`, `blocks_near`) is cut from
//! nothing ([`entry_from_nothing`]), in parallel from `POOL_ENTRIES` blocks. Each render chunk
//! that draws a touched block then gets its whole parcel list in [`parcels_in_chunk`]'s order,
//! the touched blocks' parcels in place of their standing ones, so it equals that chunk's list
//! after the commit, polygon for polygon, and its outlines are laid as the standing ones are.
//!
//! **The hover's preview** (round F8) is the same cut of a Block click's lines
//! ([`RestPlan::cut_hover`]), with each zoned free parcel that the click adds or changes (none
//! of its block's standing parcels has its polygon and land use) in [`OutlineLook::FreePreview`],
//! so it is drawn quieter than standing zoning; the drag's preview keeps the standing looks.

use super::open_kept::{KeptLines, chunk_of, piece_kept, piece_key};
use super::push_free_parcels;
use super::{
    CHUNK_MM, ChunkParcels, OutlineLook, OutlineMesh, OutlinePlan, OutlineStrips, parcels_in_chunk,
};
use crate::nodes::sim::core::FrameQueries;
use crate::simulation::parcels::blocks::{
    CurbCopy, OpenBlocks, RoadBlock, WORLD_CELL_MM, WorldFrame, ZONED_BLOCK_BOUND_MM,
    ZONED_EDIT_REACH_MM, ZonedEdit,
};
use crate::simulation::parcels::book::free::{POOL_ENTRIES, entry_from_nothing};
use crate::thread_pools::map_short_on_caller;
use crate::simulation::parcels::book::{BuiltParcels, FreeBlock, NearBuilt, ParcelBook};
use crate::nodes::sim::paint::zoned_curbs;
use crate::simulation::parcels::frontage::{
    BlockZoning, FrontageLines, LINE_TOLERANCE_MM, LineValue, MatchCounters, match_block,
};
use crate::simulation::parcels::types::Block;
use crate::simulation::parcels::types::Point;
use std::collections::{BTreeMap, BTreeSet};

/// What the drag copies under the core at its press: nothing of it borrows the core or the book.
pub(crate) struct RestCopy {
    world: WorldFrame,
    // the store's closed blocks whose boxes meet the drag's area, by key, cut as the commit cuts
    // them
    blocks: BTreeMap<u64, RoadBlock>,
    // the street sides of open land with an edge in the drag's area, by key: the sides whose
    // keep-empty frontage the gesture's lines can change (`open_kept`, round U4)
    open_sides: BTreeMap<u64, Vec<[Point; 2]>>,
    // the frontage lines, copied
    lines: FrontageLines,
    // the built parcels and taken land that meet the copied land's box, not yet indexed
    built: NearBuilt,
    // the standing parcels of each render chunk that draws one of those blocks or may draw a
    // zoned block of open land the window makes or drops, ascending
    standing: Vec<([i32; 2], ChunkParcels)>,
    // what the window rule reads of the store and the standing open entries round the area
    open: OpenCopy,
    // what was copied (tests and the record read it)
    #[cfg(test)]
    copied: CopyCounters,
}

// The window rule's reads round the drag's area, copied at the press (section 20.32, round
// U2b): the store's curb and rings, the open entries listed there. No curb (`None`) where the
// press proved that no line in its area can move the zoned land of open land (round PF2,
// `BlockStore::area_moves_open_land`): then no move runs the window, and the open entries
// copied are those whose boxes meet the area, which a move's lines can still match by their
// outline.
#[derive(Clone)]
struct OpenCopy {
    curb: Option<CurbCopy>,
    entries: OpenBlocks,
    // the store's update count at the press: the copied curb is the store's while it holds
    store_updates: u64,
}

/// The copy with its built land indexed off the core: what each move's cut reads.
pub(crate) struct RestPlan {
    world: WorldFrame,
    blocks: BTreeMap<u64, RoadBlock>,
    open_sides: BTreeMap<u64, Vec<[Point; 2]>>,
    lines: FrontageLines,
    built: BuiltParcels,
    standing: Vec<([i32; 2], ChunkParcels)>,
    open: OpenCopy,
}

// The press's bound on what a move's window reads (section 20.32, "As built: round U2c"). Every
// move's edit lies in the drag's area, so its region `E'` lies in the area's (`zoned_region` is
// monotone). Where only whole entries are listed round that region and the box `U` of the
// region and their zonings is under rule 7's bound, every part a move can make lies in `U` (a
// move changes zoned land only in its region, and standing zonings join only there), no part
// is over and `Q` is empty: the window holds the cells within one of `U`'s, its ground reads
// the curb of the cells within three of the window, and every block made, kept or dropped lies
// in `U`. Else the rule's own reach for every edit in the area (`BlockStore::zoned_reach`,
// round U4c): the curb and rings of the cells within ten of the region's cells (pointers), the
// open entries listed within four, the built land meeting the cells within seven.
const REACH_READS_MM: i64 = 4 * WORLD_CELL_MM;
// The curb read round the cells of each built polygon a window reads (the window's own reads
// are unchanged): rule PF1-b's cover of a polygon reads the lines listed within two cells of its
// cells and the curb round their cells (section 20.32, "As built: round PF5").
const BUILT_READS_MM: i64 = 3 * WORLD_CELL_MM;

fn over_the_bound(b: [i64; 4]) -> bool {
    b[2] - b[0] > ZONED_BLOCK_BOUND_MM || b[3] - b[1] > ZONED_BLOCK_BOUND_MM
}

fn union(a: [i64; 4], b: [i64; 4]) -> [i64; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// What a press copied (section 20.32, "As built: round U2c"): the counts the round's locality
/// test and record compare.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CopyCounters {
    /// Whether the copy is bounded by the zonings round the area (else by rule 7's bound).
    pub(crate) by_zonings: bool,
    /// World cells in the copied box of curb, rings and open entries.
    pub(crate) cells: u64,
    /// Those of them with curb of open land (one shared pointer each).
    pub(crate) curb_cells: u64,
    /// Those of them with rings of closed blocks (a shared pointer a ring since round U4c).
    pub(crate) ring_cells: u64,
    /// Open entries copied.
    pub(crate) entries: u64,
    /// Render chunks whose standing parcel lists were made.
    pub(crate) chunk_lists: u64,
    /// Parcels (polygons) in those lists.
    pub(crate) chunk_parcels: u64,
    /// Built parcels and taken land copied.
    pub(crate) built: u64,
}

// The part of box `b` in box `o`; `None` when they do not meet.
fn clip(b: [i64; 4], o: [i64; 4]) -> Option<[i64; 4]> {
    let c = [b[0].max(o[0]), b[1].max(o[1]), b[2].min(o[2]), b[3].min(o[3])];
    (c[0] <= c[2] && c[1] <= c[3]).then_some(c)
}

fn grown(b: [i64; 4], by: i64) -> [i64; 4] {
    [b[0] - by, b[1] - by, b[2] + by, b[3] + by]
}

/// One render chunk's parcels with the touched blocks cut as the commit will cut them.
pub(crate) struct RestChunk {
    /// The render chunk (`x`, `z`, 512 m from the world's centre).
    pub(crate) chunk: [i32; 2],
    /// Its whole parcel list, as [`parcels_in_chunk`] will give it after the commit.
    pub(crate) parcels: ChunkParcels,
}

/// What [`RestPlan::cut`] gives: the render chunks that draw a touched block, ascending, and the
/// touched blocks' new entries by key (`None` for a block left with no land use zoned).
pub(crate) struct RestCut {
    /// The chunks to draw in place of the standing ones.
    pub(crate) chunks: Vec<RestChunk>,
    /// The touched blocks and their entries as the commit will make them.
    pub(crate) entries: BTreeMap<u64, Option<FreeBlock>>,
    /// The boxes of the zoned blocks of open land the cut made or kept, by key: what the drag's
    /// words read the open entries along its stretch by (`paint::preview_empty`, round U3).
    pub(crate) open_boxes: BTreeMap<u64, [i64; 4]>,
    /// What the open land's window did (round U2c's locality test).
    #[cfg(test)]
    pub(crate) window: Option<crate::simulation::parcels::blocks::ZonedCounters>,
}

/// A box `[least x, least z, greatest x, greatest z]` (world millimetres) holding `points`, grown
/// by the line tolerance `T` on every side: the box a line step reads blocks by. `None` for no
/// point. `O(n)`.
pub(crate) fn line_box(points: &[Point]) -> Option<[i64; 4]> {
    let first = points.first()?;
    let b = (points.iter()).fold([first[0], first[1], first[0], first[1]], |b, p| {
        [
            b[0].min(p[0]),
            b[1].min(p[1]),
            b[2].max(p[0]),
            b[3].max(p[1]),
        ]
    });
    let t = LINE_TOLERANCE_MM;
    Some([b[0] - t, b[1] - t, b[2] + t, b[3] + t])
}

/// Whether two boxes `[least x, least z, greatest x, greatest z]` meet, edges included.
pub(crate) fn boxes_meet(a: [i64; 4], b: [i64; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

impl RestCopy {
    /// The copies for the drag's previews over `area` (world millimetres, the box of every line
    /// the drag can write grown by `T`) from an adopted book; `None` for an area of no extent.
    /// `O(c log B + k v + b + s)` for the `c` world cells of the area, the `k` blocks found
    /// with `v` outline vertices, the `b` polygons of built parcels and taken land copied, the
    /// plans of the `s` render chunks that draw those blocks ([`parcels_in_chunk`] each) and a
    /// copy of the lines; no match, no cut, no height. The open land's part (the curb, rings
    /// and entries of the cells within four of the box `U` of the area's region and the zonings
    /// meeting it, the chunks meeting `U`) follows the area and those zonings, not the city;
    /// where `U` passes rule 7's bound or rule 7's fall-back stands round the area it is the
    /// window rule's proven reach about the region's cells (`BlockStore::zoned_reach`, round
    /// U4c: curb and rings by pointer within ten cells, the open entries within four, the built
    /// land within seven), its chunks those meeting the region or a standing open entry there.
    pub(crate) fn of(book: &ParcelBook, area: [i64; 4]) -> Option<RestCopy> {
        Self::of_bounded(book, area, true)
    }

    /// Test only: [`Self::of`] bounded by the window rule's reach whatever the zonings round the
    /// area, with every chunk list of the reach, for the records' and the locality tests' other
    /// side.
    #[cfg(test)]
    pub(crate) fn of_fixed(book: &ParcelBook, area: [i64; 4]) -> Option<RestCopy> {
        Self::of_bounded(book, area, false)
    }

    // The copy, its window's reads bounded by the zonings round the area when `by_zonings` and
    // they allow it, else by the window rule's reach.
    fn of_bounded(book: &ParcelBook, area: [i64; 4], by_zonings: bool) -> Option<RestCopy> {
        let world = *book.world();
        let store = book.store();
        let region = grown(area, ZONED_EDIT_REACH_MM);
        let mut blocks = BTreeMap::new();
        let mut keys = Vec::new();
        let (first, last) = (
            world.cell_of([area[0], area[1]]),
            world.cell_of([area[2], area[3]]),
        );
        for i in first.0..=last.0 {
            for j in first.1..=last.1 {
                store.blocks_in_chunk((i, j), &mut keys);
                for &key in &keys {
                    if let Some(block) = store.block(key)
                        && boxes_meet(block_box(block), area)
                    {
                        blocks.entry(key).or_insert_with(|| block.clone());
                    }
                }
            }
        }
        if area[0] > area[2] || area[1] > area[3] {
            return None;
        }
        // the copied land: the area and the store's blocks it meets (round U3: open land needs
        // no block of the store, its runs are read off the curb)
        let blocks_box = (blocks.values()).map(block_box).fold(area, union);
        if by_zonings && !store.area_moves_open_land(book.lines(), area) {
            return Some(Self::of_quiet(book, area, blocks, blocks_box));
        }
        // the bound on the window's reads and on the blocks it makes, keeps or drops
        let edit = ZonedEdit {
            boxes: vec![area],
            ..ZonedEdit::default()
        };
        // the built land the region reads (rule PF1-b, round PF5: a polygon meeting the region
        // whose cover a move can change joins it)
        let built_in = |b: [i64; 4]| book.built().land_meeting(&world, b);
        let e = (store.zoned_region(book.lines(), &built_in, &edit).into_iter()).fold(region, union);
        let reach = (book.open_blocks().whole_reach(e))
            .filter(|&u| by_zonings && !over_the_bound(u));
        // the boxes of the curb and rings read, of the cells whose open entries are asked for,
        // of the built land read, and of the blocks the window makes, keeps or drops
        let (reads, listed, land, o) = match reach {
            Some(u) => {
                // the built land the window cells read lays shapes whose cells' curb is read, and
                // its cover reads the lines within two cells of its cells and the curb round
                // theirs (rule PF1-b, round PF5)
                let window = grown(u, WORLD_CELL_MM);
                let land = book.built().land_meeting(&world, window);
                let held = (land.iter().map(|p| bounds(p))).fold(window, union);
                let reads = union(grown(u, REACH_READS_MM), grown(held, WORLD_CELL_MM));
                let reads =
                    (land.iter()).fold(reads, |r, p| union(r, grown(bounds(p), BUILT_READS_MM)));
                (reads, reads, reads, u)
            }
            None => {
                // the rule's proven reach for every edit in the area: its window lies in
                // `window`, so the built land it reads meets that, and the curb round that
                // land's cells is read besides
                let reach = store.zoned_reach(book.lines(), &built_in, &edit)?;
                let window = reach.window();
                let land = book.built().land_meeting(&world, window);
                let held = (land.iter().map(|p| bounds(p))).fold(window, union);
                let reads = union(reach.reads(), grown(held, WORLD_CELL_MM));
                let reads =
                    (land.iter()).fold(reads, |r, p| union(r, grown(bounds(p), BUILT_READS_MM)));
                (reads, reach.entries(), held, reach.entries())
            }
        };
        let built = book.built().near(&world, union(blocks_box, land));
        let open = OpenCopy {
            curb: Some(store.curb_copy(reads)),
            entries: book.open_blocks().copy_in(listed),
            store_updates: store.counters().updates,
        };
        // the street sides of open land the area meets: a move's keep-empty curb lines on them
        // start at a standing one's start or in the area, so the chunks drawing their standing
        // ones and those of the area hold every one a move draws (round U4)
        let open_sides: BTreeMap<u64, Vec<[Point; 2]>> = (store.open_pieces_in(area).into_iter())
            .map(|edges| (piece_key(&edges), edges))
            .collect();
        // the chunks of the store's closed blocks the area meets and of the keep-empty curb lines
        // of its open sides, then those of the open land's blocks
        let mut owners: Vec<[i32; 2]> = blocks.values().map(owner_chunk).collect();
        for edges in open_sides.values() {
            let kept = piece_kept(edges, book.lines());
            owners.extend(kept.iter().filter_map(|(_, p)| p.first().map(|&p| chunk_of(p))));
        }
        // the render chunks a zoned block of open land made, kept or dropped can own: within the
        // bound `o`; over rule 7's bound (round U4) only those meeting the area, the region `E'`
        // or a standing entry the window can read, since a block a move makes is zoned land,
        // which is a standing entry's or within the reach of the move's lines (`E'`: `e`, which
        // passes the area grown by `G` where a curb edge runs on, round U4c), and a block kept
        // or dropped is a standing entry
        let chunk = |mm: i64| mm.div_euclid(CHUNK_MM) as i32;
        let mut boxes = vec![area];
        if by_zonings && reach.is_none() {
            boxes.push(e);
            boxes.extend((open.entries.iter()).filter_map(|(_, e)| clip(block_box(&e.block), o)));
        } else {
            boxes.push(o);
        }
        for b in boxes {
            for i in chunk(b[0])..=chunk(b[2]) {
                for j in chunk(b[1])..=chunk(b[3]) {
                    owners.push([i, j]);
                }
            }
        }
        owners.sort_unstable();
        owners.dedup();
        let standing: Vec<([i32; 2], ChunkParcels)> = (owners.into_iter())
            .map(|chunk| {
                let mut parcels = ChunkParcels::default();
                parcels_in_chunk(book, chunk, &mut parcels);
                (chunk, parcels)
            })
            .collect();
        #[cfg(test)]
        let [cells, curb_cells, ring_cells] = open.curb.as_ref().map_or([0; 3], CurbCopy::counts);
        #[cfg(test)]
        let copied = CopyCounters {
            by_zonings: reach.is_some(),
            cells,
            curb_cells,
            ring_cells,
            entries: open.entries.len() as u64,
            chunk_lists: standing.len() as u64,
            chunk_parcels: (standing.iter()).map(|(_, p)| p.starts.len() as u64).sum(),
            built: built.polygons() as u64,
        };
        Some(RestCopy {
            world,
            blocks,
            open_sides,
            lines: book.lines().clone(),
            built,
            standing,
            open,
            #[cfg(test)]
            copied,
        })
    }

    // The copy of a press whose area no line can move the zoned land of open land in (round
    // PF2): the store's closed blocks, the lines and the built land as before `PARCEL-39`, and
    // of open land only the entries whose boxes meet the area (a move's lines match those whose
    // boxes meet theirs again), no curb, no ring and no reach. The chunks: those of the copied
    // blocks and of the entries that meet the area. `O(c log B + k v + b + s)` as
    // [`Self::of`] without its open land's part.
    fn of_quiet(
        book: &ParcelBook,
        area: [i64; 4],
        blocks: BTreeMap<u64, RoadBlock>,
        blocks_box: [i64; 4],
    ) -> RestCopy {
        let world = *book.world();
        let entries = book.open_blocks().copy_meeting(area);
        let meeting: Vec<&RoadBlock> = entries.iter().map(|(_, e)| &e.block).collect();
        let land = meeting.iter().map(|b| block_box(b)).fold(blocks_box, union);
        let built = book.built().near(&world, land);
        // no street edge of open curb meets the area, so it holds no street side of open land
        // to copy (`open_pieces_in`, round U4) and no keep-empty curb line for a move to draw
        let mut owners: Vec<[i32; 2]> = blocks.values().map(owner_chunk).collect();
        owners.extend(meeting.iter().map(|b| owner_chunk(b)));
        owners.sort_unstable();
        owners.dedup();
        let standing: Vec<([i32; 2], ChunkParcels)> = (owners.into_iter())
            .map(|chunk| {
                let mut parcels = ChunkParcels::default();
                parcels_in_chunk(book, chunk, &mut parcels);
                (chunk, parcels)
            })
            .collect();
        #[cfg(test)]
        let copied = CopyCounters {
            by_zonings: true,
            cells: 0,
            curb_cells: 0,
            ring_cells: 0,
            entries: entries.len() as u64,
            chunk_lists: standing.len() as u64,
            chunk_parcels: (standing.iter()).map(|(_, p)| p.starts.len() as u64).sum(),
            built: built.polygons() as u64,
        };
        RestCopy {
            world,
            blocks,
            open_sides: BTreeMap::new(),
            lines: book.lines().clone(),
            built,
            standing,
            open: OpenCopy {
                curb: None,
                entries,
                store_updates: book.store().counters().updates,
            },
            #[cfg(test)]
            copied,
        }
    }

    /// What the press copied.
    #[cfg(test)]
    pub(crate) fn copied(&self) -> CopyCounters {
        self.copied
    }

    /// The copy with its built land indexed, off the core. `O(b log b)`.
    pub(crate) fn index(self) -> RestPlan {
        RestPlan {
            built: self.built.index(&self.world),
            world: self.world,
            blocks: self.blocks,
            open_sides: self.open_sides,
            lines: self.lines,
            standing: self.standing,
            open: self.open,
        }
    }
}

impl RestPlan {
    /// The copied blocks, by key.
    pub(crate) fn blocks(&self) -> &BTreeMap<u64, RoadBlock> {
        &self.blocks
    }

    /// The store's update count when the copy was made: the copied curb of open land is the
    /// store's while the count holds ("the land changed under the drag", section 20.32).
    pub(crate) fn store_updates(&self) -> u64 {
        self.open.store_updates
    }

    /// Off the core: draws `new` (the gesture's lines, each a value and its points, world
    /// millimetres) into a copy of the lines under the ids the commit will give them, cuts from
    /// nothing every copied block whose box meets a new line's box grown by `T` in parallel on
    /// the calling pool (the shared pool from a thread outside the pools), then makes the parcel
    /// list of every render chunk that draws one of them. A line the set refuses draws nothing,
    /// as the commit refuses it. With no line, nothing is touched. `O(L)` for the copy of the `L`
    /// lines, a match and a cut per touched block, and `O(P)` for the chunks' points.
    pub(crate) fn cut(&self, new: &[(LineValue, Vec<Point>)]) -> RestCut {
        self.cut_marked(new, false)
    }

    /// [`Self::cut`] for the hover's preview (round F8): the same parcels, each zoned free one
    /// the lines add or change marked [`OutlineLook::FreePreview`] (module documentation), at
    /// `O(p q v)` more a touched block for its `p` new and `q` standing parcels of `v` vertices.
    pub(crate) fn cut_hover(&self, new: &[(LineValue, Vec<Point>)]) -> RestCut {
        self.cut_marked(new, true)
    }

    /// Test only: the distinct world cells the open land's window of [`Self::cut`] with `new`
    /// asks the copied store for, those of them with curb and those with rings (the unit of
    /// [`CopyCounters`]' cells); zeros when no line is drawn.
    #[cfg(test)]
    pub(crate) fn asked(&self, new: &[(LineValue, Vec<Point>)]) -> [u64; 3] {
        let mut lines = self.lines.clone();
        let mut drawn = Vec::with_capacity(new.len());
        for (value, points) in new {
            if lines.draw(*value, points.clone(), None).is_ok() && line_box(points).is_some() {
                drawn.push(bounds(points));
            }
        }
        if drawn.is_empty() {
            return [0; 3];
        }
        let land = |b: [i64; 4]| built_land(&self.built, &self.world, b);
        let edit = ZonedEdit {
            boxes: drawn,
            ..ZonedEdit::default()
        };
        (self.open.curb.as_ref()).map_or([0; 3], |curb| {
            curb.asked_by(&lines, &land, &self.open.entries, &edit)
        })
    }

    // The cut, its new zoned free parcels marked when `mark`. The store's closed blocks the
    // lines touch are cut from nothing, as today; zoned open land is the window rule on the
    // copies with the gesture's lines as the edit (section 20.32, round U2b), its made and kept
    // blocks cut from nothing and its dropped ones gone: the commit's own call on the same reads;
    // the copied street sides of open land the lines touch draw their keep-empty curb lines
    // again (round U4).
    fn cut_marked(&self, new: &[(LineValue, Vec<Point>)], mark: bool) -> RestCut {
        let mut lines = self.lines.clone();
        let mut boxes = Vec::with_capacity(new.len());
        let mut drawn = Vec::with_capacity(new.len());
        let mut ids = Vec::with_capacity(new.len());
        for (value, points) in new {
            if let Ok(id) = lines.draw(*value, points.clone(), None)
                && let Some(b) = line_box(points)
            {
                boxes.push(b);
                drawn.push(bounds(points));
                ids.push(id);
            }
        }
        let touched: Vec<u64> = (self.blocks.iter())
            .filter(|(_, block)| {
                let b = block_box(block);
                boxes.iter().any(|&l| boxes_meet(l, b))
            })
            .map(|(&key, _)| key)
            .collect();
        let (lines, built, world) = (&lines, &self.built, &self.world);
        // the open land's window, on the copies, where the drawn lines can move the zoned land
        // of open land (round PF2: decided per move from its lines, as the release decides from
        // its step; a press with no curb copied proved no move can)
        let step: Vec<_> = ids.iter().filter_map(|&id| lines.get(id)).collect();
        let window = (self.open.curb.as_ref())
            .filter(|curb| !step.is_empty() && curb.step_moves_open_land(lines, &step))
            .map(|curb| {
                let land = |b: [i64; 4]| built_land(built, world, b);
                let edit = ZonedEdit {
                    boxes: drawn.clone(),
                    ..ZonedEdit::default()
                };
                curb.zoned_window(lines, &land, &self.open.entries, &edit)
            });
        let mut blocks: BTreeMap<u64, &RoadBlock> = BTreeMap::new();
        let mut work: Vec<(u64, &RoadBlock)> = Vec::new();
        for &key in &touched {
            let block = &self.blocks[&key];
            blocks.insert(key, block);
            work.push((key, block));
        }
        let mut dropped = Vec::new();
        let mut open_boxes = BTreeMap::new();
        if let Some(done) = &window {
            for key in (done.drop.iter()).chain(&done.keep) {
                if let Some(entry) = self.open.entries.get(*key) {
                    blocks.insert(*key, &entry.block);
                }
            }
            for &key in &done.drop {
                dropped.push(key);
            }
            for &key in &done.keep {
                if let Some(entry) = self.open.entries.get(key) {
                    work.push((key, &entry.block));
                    open_boxes.insert(key, block_box(&entry.block));
                }
            }
            for made in &done.make {
                blocks.insert(made.block.input.key, &made.block);
                work.push((made.block.input.key, &made.block));
                open_boxes.insert(made.block.input.key, block_box(&made.block));
            }
        } else {
            // the open blocks stand: those whose boxes meet a line's grown box are cut again,
            // as the release matches them again (`ParcelBook`'s `open_matched`)
            for (key, entry) in self.open.entries.iter() {
                let b = block_box(&entry.block);
                if boxes.iter().any(|&l| boxes_meet(l, b)) {
                    blocks.insert(key, &entry.block);
                    work.push((key, &entry.block));
                    open_boxes.insert(key, b);
                }
            }
        }
        // on the calling thread under `POOL_ENTRIES` blocks (round PF4), the same bits
        let made: Vec<(u64, Option<FreeBlock>, Option<BlockZoning>)> =
            map_short_on_caller(&work, work.len(), POOL_ENTRIES, |&(key, block)| {
                let entry = entry_from_nothing(lines, block, built, world);
                // a block with no land use keeps its keep-empty frontage's curb lines
                let kept = if entry.is_none() {
                    Block::new(&block.input)
                        .ok()
                        .map(|normal| {
                            match_block(block, &normal, lines, &mut MatchCounters::default())
                        })
                        .filter(|z| z.sides.iter().any(|s| !s.is_empty()))
                } else {
                    None
                };
                (key, entry, kept)
            });
        let mut entries = BTreeMap::new();
        for &key in &dropped {
            entries.insert(key, None);
        }
        // the touched blocks left with no entry but zoned frontage (kept empty): their curb
        // lines are drawn all the same (round F4)
        let mut kept = BTreeMap::new();
        for (key, entry, zoning) in made {
            entries.insert(key, entry);
            if let Some(zoning) = zoning {
                kept.insert(key, zoning);
            }
        }
        // the copied street sides of open land the lines touch, their keep-empty curb lines
        // again by the render chunk of each one's start
        let open_touched: BTreeSet<u64> = (self.open_sides.iter())
            .filter(|(_, edges)| {
                let b = (edges.iter().flatten()).fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, p| {
                    [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]
                });
                boxes.iter().any(|&l| boxes_meet(l, b))
            })
            .map(|(&key, _)| key)
            .collect();
        let mut open_new: BTreeMap<[i32; 2], BTreeMap<u64, KeptLines>> = BTreeMap::new();
        for &key in &open_touched {
            for (value, points) in piece_kept(&self.open_sides[&key], lines) {
                let Some(&first) = points.first() else {
                    continue;
                };
                (open_new.entry(chunk_of(first)).or_default().entry(key).or_default())
                    .push((value, points));
            }
        }
        // the press's bound holds: every touched block's render chunk was copied
        let copied = |owner: [i32; 2]| self.standing.iter().any(|(chunk, _)| *chunk == owner);
        debug_assert!(
            (entries.keys()).all(|key| blocks.get(key).is_none_or(|b| copied(owner_chunk(b))))
                && open_new.keys().all(|&chunk| copied(chunk)),
            "a touched block's render chunk lies outside the press's copy"
        );
        let none = BTreeMap::new();
        let mut chunks = Vec::new();
        for (chunk, standing) in &self.standing {
            let mine: Vec<u64> = (entries.keys().copied())
                .filter(|key| blocks.get(key).is_some_and(|b| owner_chunk(b) == *chunk))
                .collect();
            let open = open_new.get(chunk).unwrap_or(&none);
            let open_stood =
                (standing.curb_blocks.iter()).any(|(key, _)| open_touched.contains(key));
            if mine.is_empty() && open.is_empty() && !open_stood {
                continue;
            }
            let open = OpenCurbs {
                touched: &open_touched,
                lines: open,
            };
            chunks.push(RestChunk {
                chunk: *chunk,
                parcels: merged(standing, &mine, &entries, &kept, &blocks, &open, mark),
            });
        }
        RestCut {
            chunks,
            entries,
            open_boxes,
            #[cfg(test)]
            window: window.as_ref().map(|done| done.counters),
        }
    }
}

// The built parcels' and taken land's polygons whose boxes meet `b`, by ascending id then owner:
// the built land the window rule reads (the book's own `land_meeting`, on the copy).
fn built_land(built: &BuiltParcels, world: &WorldFrame, b: [i64; 4]) -> Vec<Vec<Point>> {
    built.land_meeting(world, b)
}

// The box of `points`, world millimetres.
fn bounds(points: &[Point]) -> [i64; 4] {
    (points.iter()).fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, p| {
        [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]
    })
}

impl RestChunk {
    /// Lays the chunk's outlines on the published surface of `queries`, `lift` metres up, as a
    /// standing chunk's are laid ([`OutlinePlan::lay`]). `O(points)` graded queries, off the
    /// core.
    pub(crate) fn lay(self, queries: &FrameQueries, lift: f64) -> OutlineMesh {
        let mut strips = OutlineStrips::default();
        strips.fill(&self.parcels);
        let mut plan = OutlinePlan {
            parcels: self.parcels,
            strips,
            revision: 0,
            bounds: None,
        };
        plan.lay(queries, lift)
    }
}

// A chunk's parcel list after the commit: its standing painted blocks and the touched blocks it
// draws (`mine`), by ascending key, each touched one with its new entry's free parcels (none
// when the block is no longer zoned), the others as they stand; then its built parcels; then the
// curb lines the same way, a touched block's from its new entry's zoning or its kept zoning, a
// touched street side of open land's from `open`. With `mark`, a touched block's zoned free parcels that none of its standing parcels equals
// (polygon and land use) are marked [`OutlineLook::FreePreview`]. `O(P + k log k)` and the curb
// lines' points, and with `mark` `O(p q v)` a touched block.
fn merged(
    standing: &ChunkParcels,
    mine: &[u64],
    entries: &BTreeMap<u64, Option<FreeBlock>>,
    kept: &BTreeMap<u64, BlockZoning>,
    blocks: &BTreeMap<u64, &RoadBlock>,
    open: &OpenCurbs,
    mark: bool,
) -> ChunkParcels {
    let mut out = ChunkParcels::default();
    let ends = |at: usize| {
        (standing.blocks.get(at + 1)).map_or(standing.built_first, |&(_, first)| first) as usize
    };
    let mut keys: Vec<u64> = (standing.blocks.iter().map(|&(key, _)| key))
        .chain(mine.iter().copied())
        .collect();
    keys.sort_unstable();
    keys.dedup();
    for key in keys {
        if mine.binary_search(&key).is_ok() {
            if let (Some(Some(entry)), Some(block)) = (entries.get(&key), blocks.get(&key)) {
                let first = out.starts.len();
                out.blocks.push((key, first as u32));
                push_free_parcels(&mut out, block.origin, entry);
                if mark {
                    let was = (standing.blocks.binary_search_by_key(&key, |&(k, _)| k))
                        .map_or(0..0, |at| standing.blocks[at].1 as usize..ends(at));
                    mark_new(&mut out, first, standing, was);
                }
            }
        } else if let Ok(at) = standing.blocks.binary_search_by_key(&key, |&(k, _)| k) {
            out.blocks.push((key, out.starts.len() as u32));
            copy_polygons(&mut out, standing, standing.blocks[at].1 as usize..ends(at));
        }
    }
    out.built_first = out.starts.len() as u32;
    copy_polygons(
        &mut out,
        standing,
        standing.built_first as usize..standing.starts.len(),
    );
    let curb_end = |at: usize| {
        (standing.curb_blocks.get(at + 1))
            .map_or(standing.curb_starts.len(), |&(_, first)| first as usize)
    };
    let mut keys: Vec<u64> = (standing.curb_blocks.iter().map(|&(key, _)| key))
        .chain(mine.iter().copied())
        .chain(open.lines.keys().copied())
        .collect();
    keys.sort_unstable();
    keys.dedup();
    let mut curbs = Vec::new();
    for key in keys {
        let first = out.curb_starts.len() as u32;
        if open.touched.contains(&key) {
            if let Some(lines) = open.lines.get(&key) {
                out.push_curbs(lines);
            }
        } else if mine.binary_search(&key).is_ok() {
            let zoning = match entries.get(&key) {
                Some(Some(entry)) => Some(&entry.zoning),
                _ => kept.get(&key),
            };
            if let (Some(zoning), Some(block)) = (zoning, blocks.get(&key)) {
                curbs.clear();
                zoned_curbs(block, key, zoning, &mut curbs);
                out.push_curbs(&curbs);
            }
        } else if let Ok(at) = standing.curb_blocks.binary_search_by_key(&key, |&(k, _)| k) {
            for index in standing.curb_blocks[at].1 as usize..curb_end(at) {
                out.curb_starts.push(out.curb_points.len() as u32);
                out.curb_points.extend_from_slice(standing.curb(index));
                out.curb_looks.push(standing.curb_looks[index]);
            }
        }
        if out.curb_starts.len() as u32 > first {
            out.curb_blocks.push((key, first));
        }
    }
    out
}

// The street sides of open land a move touches (keys) and the keep-empty curb lines of those a
// chunk draws, by key: what `merged` puts in place of the standing ones.
struct OpenCurbs<'a> {
    touched: &'a BTreeSet<u64>,
    lines: &'a BTreeMap<u64, KeptLines>,
}

// The zoned free parcels of `out` from polygon `first` on that no polygon `was` of `standing`
// equals (points and land use): marked [`OutlineLook::FreePreview`]. `O(p q v)` for `p` and `q`
// polygons of `v` points; a pair differing in length or first point costs `O(1)`.
fn mark_new(
    out: &mut ChunkParcels,
    first: usize,
    standing: &ChunkParcels,
    was: std::ops::Range<usize>,
) {
    for index in first..out.starts.len() {
        if out.looks[index] != OutlineLook::Free {
            continue;
        }
        let polygon = out.polygon(index);
        let stands = was.clone().any(|j| {
            standing.land_uses[j] == out.land_uses[index] && standing.polygon(j) == polygon
        });
        if !stands {
            out.looks[index] = OutlineLook::FreePreview;
        }
    }
}

// Polygons `range` of `from`, with their looks and land uses, appended to `out`.
fn copy_polygons(out: &mut ChunkParcels, from: &ChunkParcels, range: std::ops::Range<usize>) {
    for index in range {
        out.starts.push(out.points.len() as u32);
        out.points.extend_from_slice(from.polygon(index));
        out.looks.push(from.looks[index]);
        out.land_uses.push(from.land_uses[index]);
    }
}

// The render chunk that draws a block's free parcels: the one holding its smallest outline
// vertex (`owned_blocks`).
fn owner_chunk(block: &RoadBlock) -> [i32; 2] {
    let p = block.input.outline[0];
    [
        (p[0] + block.origin[0]).div_euclid(CHUNK_MM) as i32,
        (p[1] + block.origin[1]).div_euclid(CHUNK_MM) as i32,
    ]
}

/// A block's bounding box in world millimetres, `[least x, least z, greatest x, greatest z]`.
pub(crate) fn block_box(block: &RoadBlock) -> [i64; 4] {
    let o = block.origin;
    (block.input.outline.iter()).fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, p| {
        [
            b[0].min(p[0] + o[0]),
            b[1].min(p[1] + o[1]),
            b[2].max(p[0] + o[0]),
            b[3].max(p[1] + o[1]),
        ]
    })
}
