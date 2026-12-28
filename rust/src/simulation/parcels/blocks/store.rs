// SPDX-License-Identifier: GPL-3.0-or-later

//! The block store (`PARCEL-06` rounds B4 and B4b, `docs/parcels.md` section 3.11): the
//! blocks of a road graph kept between edits, and brought up to date by working only the land
//! an edit touches.
//!
//! The store holds what [`blocks_from_roads`] computes, in the units an edit changes:
//!
//! - per grounded **piece** its chains on the lattice, linked by their corners;
//! - per **loop** no larger than the closed-block limit (a closed block's ring, a small island
//!   loop) its vertices and, thinned, its edges; a loop is named by the smallest of its
//!   chains, which is the chain the pure function starts it at;
//! - of every larger loop only that its chains are **large land's curb**: such a loop is never
//!   walked whole;
//! - one **entry** per closed block (its ring and the island loops inside it) with the blocks
//!   and defects it gives, and per world cell the **curb** of large land in it (`curb`): open
//!   land's curb, which the book's zoned blocks and the zoning tool read (section 20.32). No
//!   block of large land is made here since round U4: open land has no block until it is zoned;
//! - the **chain index** (each chain's loop, or that it is large land's) and the **chunk
//!   index** (per 512 m world cell the rings, the small island loops and the chains of large
//!   land's curb that touch it).
//!
//! An edit is told to the store as the roadbed tells it: the owners whose pieces were rebuilt
//! ([`BlockStore::note_rebuilt`]), and an edge whose sides start or stop being streets without
//! a new piece ([`BlockStore::note_edge`]). [`BlockStore::update`] then reads those pieces
//! again, drops the loops their old chains were on, follows the new chains and the chains the
//! dropped loops leave behind, each until it comes back or leaves a 512 m window, and makes
//! again the closed blocks those loops bound and the curb of the cells the changed chains touch,
//! and marks the cells within reach of a curb edge that changed (the cells the book's window rule
//! makes its zoned land again in). Every step calls the functions the
//! pure function calls, on the same inputs in the same order, so the result is the pure
//! function's bit for bit; the store keeps no history, and no key, order or outline depends
//! on what a block was before.
//!
//! The running game holds one store in its parcel book (`parcels::book`, `docs/parcels.md`
//! section 19): a road commit's job brings it up to date, every other road edit in place.
//!
//! Beside its entries the store keeps what the paint asks of it (section 3.13): per world cell
//! the keys of the blocks whose bounding boxes touch it, a block by its key, and the keys of the
//! blocks the last update made new, dropped or changed.
//!
//! **The bound.** An update costs the chain vertices of the walks from the edit's chains, each
//! within a 512 m window; the closed blocks those walks bound; and the chains of large land that
//! touch the cells the edit's chains touch. It does not grow with the length of the loop round a
//! town.

use super::super::geom::{Place, point_in_polygon};
use super::super::paint::{ChunkKey, PaintBlocks};
use super::super::types::{EdgeKind, Point};
use super::chains::{Chain, ChainScratch, Gathered, Pass, PieceChains, Section, piece_chains};
use super::closed::closed_block;
use super::curb::{Curb, cell_curb, cells_of, chain_cells};
use super::large::LARGE_REACH_MM;
use super::loops::{Loop, LoopClass, RawLoop, base_class, bounds_of, raw_loop, thin_loop};
use super::{
    CLOSED_BLOCK_LIMIT_MM, Defect, RoadBlock, RoadBlocks, WorldFrame, blocks_from_roads, in_order,
};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::{PieceId, RebuiltOwners, RoadbedSystem};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

// A chain of the store: its piece and its number among the piece's chains. The order of these
// is the order in which the pure function gathers the chains.
type ChainId = (PieceId, u32);
// A loop of the store: the smallest of its chains.
type LoopId = ChainId;
// A world cell.
type Cell = (i32, i32);

// The loop of a chain that is on none yet.
const NO_LOOP: LoopId = (PieceId::Span(usize::MAX), u32::MAX);
// The loop of a chain whose loop is larger than the closed-block limit: large land's curb,
// which no table holds whole.
const LARGE_LOOP: LoopId = (PieceId::Span(usize::MAX), u32::MAX - 1);

/// What the store did, counted: the proof that an update's work follows the edit (`docs/
/// parcels.md` section 3.12, "idle is free" and "cost follows the edit").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoreCounters {
    /// Updates that found something to do.
    pub updates: u64,
    /// Updates that made every block from nothing: the first, one after a full rebuild of the
    /// roadbed, and every one while the chains do not link into loops.
    pub full_rebuilds: u64,
    /// Pieces whose chains were read from the roadbed.
    pub pieces_read: u64,
    /// Of those, the pieces whose chains or sections were not what the store held.
    pub pieces_changed: u64,
    /// Walks from a seed chain: each follows the chains from corner to corner until it comes
    /// back (a loop) or leaves a 512 m window (large land's curb).
    pub loops_traced: u64,
    /// Chain vertices walked by those walks.
    pub vertices_traced: u64,
    /// Loops thinned.
    pub loops_thinned: u64,
    /// Island loops whose closed block was looked for.
    pub islands_resolved: u64,
    /// Closed blocks made: one per ring, whatever number of blocks its hole cuts give.
    pub closed_made: u64,
    /// World cells whose curb of large land was read again from their chains.
    pub curbs_made: u64,
    /// World cells marked for the book's zoned land: within reach of a curb edge that came out
    /// otherwise (no block is made for them here since round U4).
    pub cells_marked: u64,
}

impl StoreCounters {
    // The counts of `self` that `before` does not have yet.
    fn since(&self, before: &StoreCounters) -> StoreCounters {
        StoreCounters {
            updates: self.updates - before.updates,
            full_rebuilds: self.full_rebuilds - before.full_rebuilds,
            pieces_read: self.pieces_read - before.pieces_read,
            pieces_changed: self.pieces_changed - before.pieces_changed,
            loops_traced: self.loops_traced - before.loops_traced,
            vertices_traced: self.vertices_traced - before.vertices_traced,
            loops_thinned: self.loops_thinned - before.loops_thinned,
            islands_resolved: self.islands_resolved - before.islands_resolved,
            closed_made: self.closed_made - before.closed_made,
            curbs_made: self.curbs_made - before.curbs_made,
            cells_marked: self.cells_marked - before.cells_marked,
        }
    }
}

// Where a block of the store is: its closed entry, or the pure function's result held whole
// while the chains do not link. With the block's number in the entry's list it names one block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum EntryId {
    Closed(LoopId),
    Whole,
}

// The least entry, for a range over one key or one cell in the block indices.
const FIRST_ENTRY: EntryId = EntryId::Closed((PieceId::Span(0), 0));

// The world cells a block's outline's bounding box touches, from the least to the greatest.
fn block_cells(world: &WorldFrame, block: &RoadBlock) -> (Cell, Cell) {
    let (mut lo, mut hi) = ([i64::MAX; 2], [i64::MIN; 2]);
    for p in &block.input.outline {
        for axis in 0..2 {
            lo[axis] = lo[axis].min(p[axis] + block.origin[axis]);
            hi[axis] = hi[axis].max(p[axis] + block.origin[axis]);
        }
    }
    (world.cell_of(lo), world.cell_of(hi))
}

// Puts block `block`, number `at.1` of entry `at.0`, into the block indices (`on`) or takes it
// out. `O(log B)` per world cell its bounding box touches (at most four for a closed block).
fn set_block(
    world: &WorldFrame,
    by_key: &mut BTreeSet<(u64, EntryId, u32)>,
    by_cell: &mut BTreeSet<(Cell, u64, EntryId, u32)>,
    at: (EntryId, u32),
    block: &RoadBlock,
    on: bool,
) {
    let key = block.input.key;
    let (lo, hi) = block_cells(world, block);
    if on {
        by_key.insert((key, at.0, at.1));
    } else {
        by_key.remove(&(key, at.0, at.1));
    }
    for i in lo.0..=hi.0 {
        for j in lo.1..=hi.1 {
            if on {
                by_cell.insert(((i, j), key, at.0, at.1));
            } else {
                by_cell.remove(&((i, j), key, at.0, at.1));
            }
        }
    }
}

// A piece's chains as the store holds them: their sections are slots of the store's table.
#[derive(Clone)]
struct StoredPiece {
    chains: Vec<Chain>,
    // each chain's loop
    loop_of: Vec<LoopId>,
    // whether each chain is in the chunk index of large land's curb
    curb: Vec<bool>,
    // the slots of the piece's sections
    slots: Vec<u32>,
    // a node piece whose chains its layout does not explain
    defect: Option<Defect>,
}

// One loop of chains.
#[derive(Clone)]
struct StoredLoop {
    // its chains in the loop's order, from the smallest
    chains: Vec<ChainId>,
    raw: RawLoop,
    class: LoopClass,
    // an island loop inside a closed block: that block's ring
    ring: Option<LoopId>,
    // a closed block's ring: the island loops inside it, ascending
    islands: BTreeSet<LoopId>,
    // the loop thinned as its class has it; `None` between a change of class and the thinning.
    // Behind a shared pointer, so that the zoning tool's press copies a pointer and no ring
    // (`shared_rings`, round U4c).
    thinned: Option<Arc<Loop>>,
}

impl StoredLoop {
    // an island loop: one that a closed block can hold, since every stored loop is small
    fn island(&self) -> bool {
        self.raw.twice_area > 0
    }
}

// What a walk from a seed chain found.
enum Walk {
    // the chains come back to the seed
    Loop,
    // the chains leave a 512 m window, or run into chains that do: large land's curb
    Large,
}

// The blocks and defects of one entry.
#[derive(Clone, Default)]
struct Made {
    blocks: Vec<RoadBlock>,
    defects: Vec<Defect>,
}

// The chains do not link into loops, or a loop is degenerate: the store cannot follow such
// land by its parts and makes everything from nothing. The text says what was found.
struct Irregular(&'static str);

// What the zoned land read of the store before a rebuild from nothing (`BlockStore::held_reads`):
// each cell's curb, and its rings as `rings_in` lists them. Lives for the update alone.
struct HeldReads {
    curbs: BTreeMap<Cell, Arc<Curb>>,
    rings: BTreeMap<Cell, Vec<Arc<Loop>>>,
}

/// The blocks of a road graph, kept between edits.
///
/// Memory is `O(V)` for the `V` chain vertices of the grounded pieces: the chains, each loop's
/// vertices before and after thinning, and the blocks. A copy ([`Clone`]) is the whole store,
/// `O(V)`: it does not follow an edit (section 3.12 records what it costs).
#[derive(Clone)]
pub struct BlockStore {
    world: WorldFrame,
    // every owner counts as rebuilt: the next update makes everything from nothing
    all: bool,
    // pieces to read again at the next update
    marked: BTreeSet<PieceId>,
    pieces: BTreeMap<PieceId, StoredPiece>,
    // the sections of every stored chain, in slots that are given out again; `chains` is unused
    gathered: Gathered,
    free_slots: Vec<u32>,
    // per corner the chains that begin there and how many end there
    starts: BTreeMap<[u64; 2], Vec<ChainId>>,
    stops: BTreeMap<[u64; 2], u32>,
    loops: BTreeMap<LoopId, StoredLoop>,
    // The chunk index. Rings and small island loops by every cell their bounding box touches
    // (at most four each); the chains of large land's curb by every cell they touch.
    rings_by_cell: BTreeMap<Cell, BTreeSet<LoopId>>,
    islands_by_cell: BTreeMap<Cell, BTreeSet<LoopId>>,
    curb_by_cell: BTreeMap<Cell, BTreeSet<ChainId>>,
    // large land's curb per cell, as its chains give it; a cell without any has no entry
    // (behind a shared pointer: the zoning tool's live preview copies the cells it may read
    // under the core at a press, `CurbCopy`, section 20.32 round U2b)
    curbs: BTreeMap<Cell, Arc<Curb>>,
    // the entries: closed blocks by their ring
    closed: BTreeMap<LoopId, Made>,
    // the pure function's result while the chains do not link, and what was found
    irregular: Option<(RoadBlocks, &'static str)>,
    counters: StoreCounters,
    // the entries the last update that found something to do made, in the order made
    made_closed: Vec<LoopId>,
    // Every cell the last update that found something to do marked in its step 9 (within
    // `LARGE_REACH_MM` of a curb edge that came out otherwise, a cell whose curb went empty
    // too), ascending; after a rebuild from nothing the same compare across the rebuild, with a
    // cell whose rings came out otherwise (`changed_cells`, round PF3); `None` when the update
    // left the pure function's result whole: every cell. What the window rule of zoned open
    // land reads as a road edit's cells (section 20.32, round U2b).
    dirty: Option<Vec<Cell>>,
    // The block indices of section 3.13: every block held by its key, and by every world cell
    // its outline's bounding box touches; each names the block by its entry and number.
    by_key: BTreeSet<(u64, EntryId, u32)>,
    by_cell: BTreeSet<(Cell, u64, EntryId, u32)>,
    // the blocks of the entries the update at hand took out, until it has compared them
    gone: Vec<RoadBlock>,
    // the keys of the blocks the last update that found something to do made new, dropped or
    // changed, ascending
    changed: Vec<u64>,
}

// The bounding box of the curb edges that differ between two curbs of one cell, the one the
// store held and the one its chains give now, or `None` when the two are equal. An edge is
// the same when everything a cell reads of it is: its ends, kind, sections and passes, where
// its run starts and ends, and what its stretch is and runs on into. `O(n log n)` for the
// curbs' `n` edges.
fn changed_bounds(held: &Curb, now: &Curb) -> Option<[i64; 4]> {
    if held == now {
        return None;
    }
    #[derive(PartialEq)]
    struct Mark<'a> {
        ends: [Point; 2],
        edge: (EdgeKind, [Section; 2]),
        passes: &'a [Pass],
        run: [bool; 2],
        closed: Option<u32>,
        beyond: [Option<Section>; 2],
    }
    fn marks(curb: &Curb) -> Vec<Mark<'_>> {
        let edges = curb.stretches.iter().map(|s| s.edges.len()).sum();
        let mut marks = Vec::with_capacity(edges);
        for s in &curb.stretches {
            for (index, edge) in s.edges.iter().enumerate() {
                let [lo, hi] = edge.passes;
                marks.push(Mark {
                    ends: [s.points[index], s.end(index)],
                    edge: (edge.kind, edge.sections),
                    passes: &s.passes[lo as usize..hi as usize],
                    run: [s.run_starts_at(index), s.run_ends_after(index)],
                    closed: s.closed.then_some(s.smallest_node),
                    beyond: [
                        s.before.filter(|_| index == 0),
                        s.after.filter(|_| index + 1 == s.edges.len()),
                    ],
                });
            }
        }
        marks.sort_by_key(|mark| mark.ends);
        marks
    }
    let (held, now) = (marks(held), marks(now));
    let mut bounds = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    let mut differs = false;
    let mut note = |of: &[Mark], other: &[Mark]| {
        for mark in of {
            let from = other.partition_point(|m| m.ends < mark.ends);
            let same = other[from..]
                .iter()
                .take_while(|m| m.ends == mark.ends)
                .any(|m| m == mark);
            if !same {
                differs = true;
                let b = bounds_of(&mark.ends);
                bounds = [
                    bounds[0].min(b[0]),
                    bounds[1].min(b[1]),
                    bounds[2].max(b[2]),
                    bounds[3].max(b[3]),
                ];
            }
        }
    };
    note(&held, &now);
    note(&now, &held);
    if !differs {
        // the same edges in another order of stretches: the cell itself
        let all: Vec<Point> = (now.iter().chain(&held)).flat_map(|m| m.ends).collect();
        bounds = bounds_of(&all);
    }
    Some(bounds)
}

// Whether the roadbed has a grounded piece `id`: asked of the roadbed's own index by the
// piece's bounds, which is where the pure function's list of pieces comes from. `near` is a
// buffer. `O(pieces whose bounds touch the piece's)`.
fn grounded(roadbed: &RoadbedSystem, id: PieceId, near: &mut Vec<PieceId>) -> bool {
    let Some(mesh) = roadbed.piece_mesh(id) else {
        return false;
    };
    roadbed.grounded_pieces_in_bounds(mesh.bounds_xz(), near);
    near.binary_search(&id).is_ok()
}

impl BlockStore {
    /// An empty store for the world `world`. Its first update makes every block.
    pub fn new(world: WorldFrame) -> BlockStore {
        BlockStore {
            world,
            all: true,
            marked: BTreeSet::new(),
            pieces: BTreeMap::new(),
            gathered: Gathered::default(),
            free_slots: Vec::new(),
            starts: BTreeMap::new(),
            stops: BTreeMap::new(),
            loops: BTreeMap::new(),
            rings_by_cell: BTreeMap::new(),
            islands_by_cell: BTreeMap::new(),
            curb_by_cell: BTreeMap::new(),
            curbs: BTreeMap::new(),
            closed: BTreeMap::new(),
            irregular: None,
            counters: StoreCounters::default(),
            made_closed: Vec::new(),
            dirty: Some(Vec::new()),
            by_key: BTreeSet::new(),
            by_cell: BTreeSet::new(),
            gone: Vec::new(),
            changed: Vec::new(),
        }
    }

    /// Tells the store which owners' pieces the roadbed rebuilt, swapped or dropped: what
    /// [`RoadbedSystem::take_rebuilt_owners`] gives after a commit, a bulldoze, an undo or an
    /// in-place edit. `graph` is the edited graph. Nothing is computed here.
    ///
    /// A rebuilt edge marks the node pieces at its two ends as well: whether a sector of a
    /// node piece is a street edge or a curb return is read from the node's arms (section 3.8),
    /// and an edge can change that (a tunnel met at its far end makes it an approach) while the
    /// node at its near end keeps its piece. `O(log pieces)` per owner.
    pub fn note_rebuilt(&mut self, graph: &RegionGraph, rebuilt: &RebuiltOwners) {
        if rebuilt.all {
            self.all = true;
            return;
        }
        for &node in &rebuilt.nodes {
            self.marked.insert(PieceId::Node(node));
        }
        for &edge in &rebuilt.edges {
            self.note_edge(graph, edge);
        }
    }

    /// Tells the store that the sides of `edge` may have started or stopped being streets
    /// without a new piece: the no-build flag was set or cleared. Marks the edge's span and the
    /// node pieces at its two ends. `O(log pieces)`.
    pub fn note_edge(&mut self, graph: &RegionGraph, edge: usize) {
        self.marked.insert(PieceId::Span(edge));
        if let Some(e) = graph.get_edge(edge) {
            for node in [e.start_node, e.end_node] {
                self.marked
                    .insert(PieceId::Node(graph.get_valid_node(node)));
            }
        }
    }

    /// While the store holds the pure function's result whole because the chains do not link
    /// into loops: what was found. `None` when the store follows edits by their parts.
    pub fn irregular(&self) -> Option<&'static str> {
        self.irregular.as_ref().map(|(_, found)| *found)
    }

    /// Whether an update has anything to do.
    pub fn is_current(&self) -> bool {
        !self.all && self.marked.is_empty()
    }

    /// What the store has done since it was made.
    pub fn counters(&self) -> StoreCounters {
        self.counters
    }

    /// Brings the store up to date with `graph` and `roadbed`, which must be compiled from it,
    /// and returns what this call did. With nothing noted since the last update it does
    /// nothing: no piece is read, no loop traced and no cell made.
    ///
    /// The result does not depend on the thread count, nor on whether several edits were noted
    /// and adopted one by one or together: pieces, loops, closed blocks and cells are worked in
    /// parallel in the extension's shared pool (or the caller's own pool when the caller is a
    /// pool's worker) and installed in ascending order.
    ///
    /// For `p` marked pieces: `O(p log P)` to take their chains out and in; `O(V)` for the
    /// chain vertices of the walks from their chains and from the chains of the loops they
    /// were on, each walk within a 512 m window; the cost of `closed::closed_block` for each
    /// closed block those walks bound; and the cost of `curb::cell_curb` for each cell a changed
    /// chain of large land touches, with `O(n log n)` to compare its `n` curb edges with the
    /// held ones. No block of large land is made (round U4).
    pub fn update(&mut self, graph: &RegionGraph, roadbed: &RoadbedSystem) -> StoreCounters {
        let before = self.counters;
        if self.is_current() {
            return StoreCounters::default();
        }
        self.counters.updates += 1;
        self.made_closed.clear();
        self.changed.clear();
        let whole = self.all || self.irregular.is_some();
        self.dirty = (!whole).then(Vec::new);
        // what the zoned land read of the store before a rebuild from nothing, for the compare
        // after it (round PF3)
        let held = whole.then(|| self.held_reads());
        let done = if whole {
            self.make_all(graph, roadbed)
        } else {
            let marked = std::mem::take(&mut self.marked);
            self.adopt(graph, roadbed, &marked)
        };
        if let (Ok(()), Some(held)) = (&done, held) {
            let cells = self.changed_cells(held);
            self.counters.cells_marked = before.cells_marked + cells.len() as u64;
            self.dirty = Some(cells);
        }
        if let Err(Irregular(found)) = done {
            // land the store cannot follow by its parts: the pure function's result, whole
            self.forget();
            self.all = false;
            self.dirty = None;
            let whole = blocks_from_roads(graph, roadbed, &self.world);
            for (index, block) in whole.blocks.iter().enumerate() {
                let at = (EntryId::Whole, index as u32);
                set_block(&self.world, &mut self.by_key, &mut self.by_cell, at, block, true);
            }
            self.irregular = Some((whole, found));
        }
        self.note_changes();
        self.counters.since(&before)
    }

    /// Every block and defect of the store, in the pure function's order: equal to
    /// [`blocks_from_roads`] on the graph and roadbed of the last update. `O(B log B)` for the
    /// store's `B` blocks; a reader of one place uses the chunk index instead.
    pub fn road_blocks(&self) -> RoadBlocks {
        if let Some((blocks, _)) = &self.irregular {
            return blocks.clone();
        }
        let mut blocks = Vec::new();
        let mut defects: Vec<Defect> = self
            .pieces
            .values()
            .filter_map(|piece| piece.defect.clone())
            .collect();
        for made in self.closed.values() {
            blocks.extend(made.blocks.iter().cloned());
            defects.extend(made.defects.iter().cloned());
        }
        in_order(blocks, defects)
    }

    // Drops everything the store holds. The blocks it held go to `gone`, for the update at hand
    // to compare.
    fn forget(&mut self) {
        let mut gone = std::mem::take(&mut self.gone);
        for made in std::mem::take(&mut self.closed).into_values() {
            gone.extend(made.blocks);
        }
        if let Some((whole, _)) = self.irregular.take() {
            gone.extend(whole.blocks);
        }
        let world = self.world;
        let counters = self.counters;
        *self = BlockStore::new(world);
        self.counters = counters;
        self.gone = gone;
        // everything was forgotten: every cell may differ
        self.dirty = None;
    }

    // What the zoned land of open land reads of the store (`held_curb` and `rings_in` by cell,
    // section 20.32, round PF3), held through a rebuild from nothing: shared pointers, no curb
    // or ring copied. A store that holds the pure function's result whole holds neither, so
    // this is empty then. `O(C + R log L)` for the `C` cells with curb and the `R` ring entries
    // of the chunk index: once per rebuild from nothing, which walks them all again.
    fn held_reads(&self) -> HeldReads {
        let mut rings: BTreeMap<Cell, Vec<Arc<Loop>>> = BTreeMap::new();
        for &cell in self.rings_by_cell.keys().chain(self.islands_by_cell.keys()) {
            rings.entry(cell).or_insert_with(|| self.shared_rings(cell));
        }
        HeldReads {
            curbs: self.curbs.clone(),
            rings,
        }
    }

    // The cells whose zoned land a rebuild from nothing may have changed, ascending and each
    // once: the store's step 9 across the rebuild. A cell whose curb came out otherwise than
    // `held` marks the cells within `LARGE_REACH_MM` of the edges that differ (`changed_bounds`,
    // as an update by parts marks them); a cell whose rings (what `known_winding` reads of
    // them: class and thinned points, in `rings_in`'s order) came out otherwise marks itself,
    // since only that cell's own land reads them. Empty when nothing the zoned land reads
    // changed. `O(C n log n + R v)` for the `C` cells with curb before or after, their `n`
    // curb edges each, and the `R` rings of `v` points before or after: the store's cells once
    // per rebuild from nothing, which already walks them.
    fn changed_cells(&self, held: HeldReads) -> Vec<Cell> {
        let world = self.world;
        let mut dirty: BTreeSet<Cell> = BTreeSet::new();
        let none = Curb::default();
        let cells: BTreeSet<Cell> = held.curbs.keys().chain(self.curbs.keys()).copied().collect();
        for cell in cells {
            let was = held.curbs.get(&cell).map_or(&none, |c| &**c);
            let now = self.curbs.get(&cell).map_or(&none, |c| &**c);
            if let Some(bounds) = changed_bounds(was, now) {
                dirty.extend(cells_of(&world, bounds, LARGE_REACH_MM));
            }
        }
        let same_ring = |a: &Loop, b: &Loop| a.class == b.class && a.points == b.points;
        let cells: BTreeSet<Cell> = (held.rings.keys())
            .chain(self.rings_by_cell.keys())
            .chain(self.islands_by_cell.keys())
            .copied()
            .collect();
        for cell in cells {
            let was = held.rings.get(&cell).map_or(&[][..], Vec::as_slice);
            let now = self.rings_in(cell);
            let same = was.len() == now.len()
                && was.iter().zip(&now).all(|(a, b)| same_ring(a, b));
            if !same {
                dirty.insert(cell);
            }
        }
        dirty.into_iter().collect()
    }

    // Every block from nothing, by the same steps as an edit: every grounded piece is marked.
    fn make_all(&mut self, graph: &RegionGraph, roadbed: &RoadbedSystem) -> Result<(), Irregular> {
        self.forget();
        self.all = false;
        self.counters.full_rebuilds += 1;
        let mut pieces = Vec::new();
        let everywhere = [
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::INFINITY,
        ];
        roadbed.grounded_pieces_in_bounds(everywhere, &mut pieces);
        let marked: BTreeSet<PieceId> = pieces.into_iter().collect();
        self.adopt(graph, roadbed, &marked)
    }

    fn chain(&self, id: ChainId) -> &Chain {
        &self.pieces[&id.0].chains[id.1 as usize]
    }

    // The one chain that begins where `chain` ends, when both corners are one chain's alone.
    fn next(&self, chain: ChainId) -> Result<ChainId, Irregular> {
        let corner = self.chain(chain).corners[1];
        match self.starts.get(&corner).map(Vec::as_slice) {
            Some(&[next]) if self.stops.get(&corner) == Some(&1) => Ok(next),
            _ => Err(Irregular(
                "a corner where not exactly one chain ends and one begins",
            )),
        }
    }

    // Whether the store holds exactly `read` for piece `id`: the same chains, point for point
    // and corner for corner, on sections of the same content. `O(v)` for the piece's vertices.
    fn holds(&self, id: PieceId, read: &PieceChains) -> bool {
        let Some(old) = self.pieces.get(&id) else {
            return read.chains.is_empty() && read.defect.is_none();
        };
        let section = |slot: u32| &self.gathered.sections[slot as usize];
        old.defect == read.defect
            && old.chains.len() == read.chains.len()
            && old.slots.len() == read.sections.len()
            && (old.slots.iter().zip(&read.sections)).all(|(&slot, new)| section(slot) == new)
            && (old.chains.iter().zip(&read.chains)).all(|(a, b)| {
                a.points == b.points
                    && a.corners == b.corners
                    && a.sections.len() == b.sections.len()
                    && (a.sections.iter().zip(&b.sections))
                        .all(|(&slot, &local)| slot == old.slots[local as usize])
            })
    }

    // Puts chain `id` into the chunk index of large land's curb, or takes it out. The cells
    // it touches are added to `touched`: their curb is read again.
    fn set_curb(&mut self, id: ChainId, on: bool, touched: &mut BTreeSet<Cell>) {
        let Some(piece) = self.pieces.get_mut(&id.0) else {
            return;
        };
        if piece.curb[id.1 as usize] == on {
            return;
        }
        piece.curb[id.1 as usize] = on;
        for cell in chain_cells(&self.world, &piece.chains[id.1 as usize]) {
            touched.insert(cell);
            if on {
                self.curb_by_cell.entry(cell).or_default().insert(id);
            } else if let Some(set) = self.curb_by_cell.get_mut(&cell) {
                set.remove(&id);
                if set.is_empty() {
                    self.curb_by_cell.remove(&cell);
                }
            }
        }
    }

    // Takes a piece's chains out of the links and gives its section slots back. The loops its
    // chains were on are added to `dead`, and the cells whose curb they were in to `touched`.
    fn take_out(&mut self, id: PieceId, dead: &mut BTreeSet<LoopId>, touched: &mut BTreeSet<Cell>) {
        for index in 0..self.pieces.get(&id).map_or(0, |piece| piece.chains.len()) {
            self.set_curb((id, index as u32), false, touched);
        }
        let Some(piece) = self.pieces.remove(&id) else {
            return;
        };
        for (index, chain) in piece.chains.iter().enumerate() {
            if let Some(starts) = self.starts.get_mut(&chain.corners[0]) {
                starts.retain(|c| *c != (id, index as u32));
                if starts.is_empty() {
                    self.starts.remove(&chain.corners[0]);
                }
            }
            if let Some(stops) = self.stops.get_mut(&chain.corners[1]) {
                *stops -= 1;
                if *stops == 0 {
                    self.stops.remove(&chain.corners[1]);
                }
            }
            dead.insert(piece.loop_of[index]);
        }
        self.free_slots.extend(piece.slots);
    }

    // Puts a piece's chains in: its sections into slots of the store's table, its chains into
    // the links.
    fn put_in(&mut self, id: PieceId, read: PieceChains) {
        let slots: Vec<u32> = read
            .sections
            .into_iter()
            .map(|section: Section| match self.free_slots.pop() {
                Some(slot) => {
                    self.gathered.sections[slot as usize] = section;
                    slot
                }
                None => {
                    self.gathered.sections.push(section);
                    self.gathered.sections.len() as u32 - 1
                }
            })
            .collect();
        let mut chains = read.chains;
        for (index, chain) in chains.iter_mut().enumerate() {
            for section in &mut chain.sections {
                *section = slots[*section as usize];
            }
            let starts = self.starts.entry(chain.corners[0]).or_default();
            starts.push((id, index as u32));
            starts.sort_unstable();
            *self.stops.entry(chain.corners[1]).or_default() += 1;
        }
        if chains.is_empty() && read.defect.is_none() {
            self.free_slots.extend(slots);
            return;
        }
        self.pieces.insert(
            id,
            StoredPiece {
                loop_of: vec![NO_LOOP; chains.len()],
                curb: vec![false; chains.len()],
                chains,
                slots,
                defect: read.defect,
            },
        );
    }

    // Takes loop `id` out of the chunk index, as its class has it there.
    fn unindex(&mut self, id: LoopId, l: &StoredLoop) {
        let world = self.world;
        let out = |index: &mut BTreeMap<Cell, BTreeSet<LoopId>>, grow: i64| {
            for cell in cells_of(&world, l.raw.bounds, grow) {
                if let Some(set) = index.get_mut(&cell) {
                    set.remove(&id);
                    if set.is_empty() {
                        index.remove(&cell);
                    }
                }
            }
        };
        if l.class == LoopClass::ClosedBlock {
            out(&mut self.rings_by_cell, 0);
        }
        if l.island() {
            out(&mut self.islands_by_cell, 0);
        }
    }

    // The closed block that holds the island loop `island`: of the rings in the world cell of
    // its first vertex whose bounding box holds the loop's and whose polygon holds that vertex,
    // the one of the least area (section 3.4). Loops do not cross, so one vertex decides.
    // `O(rings of the cell * their vertices)`.
    fn ring_round(&self, island: &StoredLoop) -> Option<LoopId> {
        let first = island.raw.points[0];
        let rings = self.rings_by_cell.get(&self.world.cell_of(first))?;
        // a ring's area is negative: the greatest is the least land
        let mut innermost: Option<(i128, LoopId)> = None;
        for &id in rings {
            let ring = &self.loops[&id].raw;
            let (b, own) = (ring.bounds, island.raw.bounds);
            let inside_bounds =
                own[0] >= b[0] && own[1] >= b[1] && own[2] <= b[2] && own[3] <= b[3];
            if inside_bounds
                && innermost.is_none_or(|(least, _)| ring.twice_area > least)
                && point_in_polygon(&ring.points, first) == Place::Inside
            {
                innermost = Some((ring.twice_area, id));
            }
        }
        innermost.map(|(_, id)| id)
    }

    // One update: the pieces `marked` are read again and everything that hangs on their chains
    // is made again. The steps and their order are stated at the module's head.
    fn adopt(
        &mut self,
        graph: &RegionGraph,
        roadbed: &RoadbedSystem,
        marked: &BTreeSet<PieceId>,
    ) -> Result<(), Irregular> {
        let world = self.world;

        // 1. The marked pieces' chains as the roadbed has them now. A piece that is gone, or
        // stands on no ground, has none.
        let ids: Vec<PieceId> = marked.iter().copied().collect();
        let read: Vec<PieceChains> = crate::thread_pools::install(|| {
            ids.par_iter()
                .map_init(<(Vec<PieceId>, ChainScratch)>::default, |(near, scratch), &id| {
                    if grounded(roadbed, id, near) {
                        piece_chains(graph, roadbed, id, scratch)
                    } else {
                        PieceChains::default()
                    }
                })
                .collect()
        });
        self.counters.pieces_read += ids.len() as u64;

        // 2. A piece whose chains and sections are what the store holds is left alone: the
        // roadbed rebuilds the spans round an edited node whether or not their mouths moved,
        // and a node is read again for an edge that may have changed what its sectors are.
        // Of every other marked piece the old chains go, and the loops they were on with
        // them, and the new chains come in as seeds. A chain of large land's curb that goes
        // takes no loop with it: it leaves the curb of the cells it touched.
        let mut changed: BTreeSet<PieceId> = BTreeSet::new();
        let mut dead: BTreeSet<LoopId> = BTreeSet::new();
        let mut seeds: BTreeSet<ChainId> = BTreeSet::new();
        // the cells whose curb of large land is read again
        let mut touched: BTreeSet<Cell> = BTreeSet::new();
        for (&id, piece) in ids.iter().zip(read) {
            if self.holds(id, &piece) {
                continue;
            }
            self.counters.pieces_changed += 1;
            changed.insert(id);
            self.take_out(id, &mut dead, &mut touched);
            seeds.extend((0..piece.chains.len()).map(|index| (id, index as u32)));
            self.put_in(id, piece);
        }
        let marked = &changed;
        dead.remove(&NO_LOOP);
        dead.remove(&LARGE_LOOP);

        // 3. The dead loops leave the tables. Their chains that still stand are seeds, on no
        // loop and in no curb until a walk says what they are. A dead ring's islands look for
        // another closed block; a dead island's ring is made again.
        let mut resolve: BTreeSet<LoopId> = BTreeSet::new();
        let mut dirty_rings: BTreeSet<LoopId> = BTreeSet::new();
        let mut gone: Vec<StoredLoop> = Vec::with_capacity(dead.len());
        for &id in &dead {
            let Some(l) = self.loops.remove(&id) else {
                return Err(Irregular("a chain on no loop"));
            };
            self.unindex(id, &l);
            gone.push(l);
        }
        for (&id, l) in dead.iter().zip(&gone) {
            for &chain in l.chains.iter().filter(|chain| !marked.contains(&chain.0)) {
                if let Some(piece) = self.pieces.get_mut(&chain.0) {
                    piece.loop_of[chain.1 as usize] = NO_LOOP;
                }
                self.set_curb(chain, false, &mut touched);
                seeds.insert(chain);
            }
            match l.class {
                LoopClass::ClosedBlock => {
                    self.set_closed(id, None);
                    resolve.extend(l.islands.iter().filter(|island| !dead.contains(island)));
                }
                LoopClass::EnclosedIsland => {
                    if let Some(ring) = l.ring.and_then(|ring| self.loops.get_mut(&ring)) {
                        ring.islands.remove(&id);
                        dirty_rings.extend(l.ring);
                    }
                }
                LoopClass::Island | LoopClass::LargeRing => {}
            }
        }
        for island in &resolve {
            if let Some(l) = self.loops.get_mut(island) {
                l.ring = None;
            }
        }
        drop(gone);

        // 4. Every seed is followed from corner to corner until it comes back, or until the
        // corners it has passed span more than the closed-block limit: no loop that wide is a
        // closed block or an island a closed block could hold (a chain's corners are points of
        // its loop), so its chains are large land's curb and the walk stops there. A walk that
        // reaches chains another walk of this update found to be large land's is large land's
        // too. One that ends nowhere, or runs into a loop that stands, is land the store
        // cannot follow.
        let mut walked: BTreeSet<ChainId> = BTreeSet::new();
        let mut large: BTreeSet<ChainId> = BTreeSet::new();
        let mut paths: Vec<Vec<ChainId>> = Vec::new();
        // the chains of the walk at hand: one buffer for every walk of the update
        let mut path: Vec<ChainId> = Vec::new();
        for &seed in &seeds {
            if walked.contains(&seed) {
                continue;
            }
            path.clear();
            path.push(seed);
            walked.insert(seed);
            let ends = |chain: ChainId| {
                let points = &self.chain(chain).points;
                [points[0], points[points.len() - 1]]
            };
            let mut window = bounds_of(&ends(seed));
            let mut at = seed;
            let found = loop {
                let wide = window[2] - window[0] > CLOSED_BLOCK_LIMIT_MM
                    || window[3] - window[1] > CLOSED_BLOCK_LIMIT_MM;
                if wide {
                    break Walk::Large;
                }
                let next = self.next(at)?;
                if next == seed {
                    break Walk::Loop;
                }
                if large.contains(&next) {
                    break Walk::Large;
                }
                let stands = self
                    .loops
                    .contains_key(&self.pieces[&next.0].loop_of[next.1 as usize]);
                if stands || !walked.insert(next) {
                    return Err(Irregular("a walk that runs into another loop"));
                }
                path.push(next);
                for p in ends(next) {
                    window = [
                        window[0].min(p[0]),
                        window[1].min(p[1]),
                        window[2].max(p[0]),
                        window[3].max(p[1]),
                    ];
                }
                at = next;
            };
            self.counters.loops_traced += 1;
            self.counters.vertices_traced += path
                .iter()
                .map(|&chain| self.chain(chain).points.len() as u64)
                .sum::<u64>();
            match found {
                Walk::Large => large.extend(path.iter().copied()),
                Walk::Loop => {
                    // from its smallest chain, as the pure function starts it; the loop keeps
                    // a list of its own, made at its length
                    let first = (0..path.len()).min_by_key(|&i| path[i]).unwrap_or(0);
                    path.rotate_left(first);
                    paths.push(path.clone());
                }
            }
        }
        paths.sort_unstable_by_key(|path| path[0]);
        let raws: Vec<Option<RawLoop>> = crate::thread_pools::install(|| {
            paths
                .par_iter()
                .map(|path| raw_loop(path.iter().map(|&chain| self.chain(chain))))
                .collect()
        });

        // 5. The new loops enter the tables with the class their shape gives them. A loop
        // that came back but is wider than the limit after all (its curb bulges past its
        // corners) is large land's curb like the others.
        let mut born: Vec<LoopId> = Vec::with_capacity(paths.len());
        for (path, raw) in paths.into_iter().zip(raws) {
            let Some(raw) = raw else {
                return Err(Irregular("a loop of no area"));
            };
            if !raw.small() {
                large.extend(path);
                continue;
            }
            let id = path[0];
            for &chain in &path {
                if let Some(piece) = self.pieces.get_mut(&chain.0) {
                    piece.loop_of[chain.1 as usize] = id;
                }
            }
            let l = StoredLoop {
                chains: path,
                class: base_class(&raw),
                raw,
                ring: None,
                islands: BTreeSet::new(),
                thinned: None,
            };
            let index = |index: &mut BTreeMap<Cell, BTreeSet<LoopId>>| {
                for cell in cells_of(&world, l.raw.bounds, 0) {
                    index.entry(cell).or_default().insert(id);
                }
            };
            if l.class == LoopClass::ClosedBlock {
                index(&mut self.rings_by_cell);
                dirty_rings.insert(id);
            }
            if l.island() {
                index(&mut self.islands_by_cell);
                resolve.insert(id);
            }
            self.loops.insert(id, l);
            born.push(id);
        }
        for &chain in &large {
            if let Some(piece) = self.pieces.get_mut(&chain.0) {
                piece.loop_of[chain.1 as usize] = LARGE_LOOP;
            }
            self.set_curb(chain, true, &mut touched);
        }
        // a new ring may hold island loops that stood before it
        for &id in &born {
            let ring = &self.loops[&id];
            if ring.class != LoopClass::ClosedBlock {
                continue;
            }
            let b = ring.raw.bounds;
            for cell in cells_of(&world, b, 0) {
                let Some(islands) = self.islands_by_cell.get(&cell) else {
                    continue;
                };
                resolve.extend(islands.iter().copied().filter(|island| {
                    let own = self.loops[island].raw.bounds;
                    own[0] >= b[0] && own[1] >= b[1] && own[2] <= b[2] && own[3] <= b[3]
                }));
            }
        }

        // 6. Each island loop in question finds the closed block that holds it, or none. One
        // that changes hands marks both rings.
        let mut to_thin: BTreeSet<LoopId> = born.iter().copied().collect();
        self.counters.islands_resolved += resolve.len() as u64;
        for &id in &resolve {
            let before = self.loops[&id].ring;
            let ring = self.ring_round(&self.loops[&id]);
            let class = match ring {
                Some(_) => LoopClass::EnclosedIsland,
                None => LoopClass::Island,
            };
            for old in before.into_iter().filter(|old| Some(*old) != ring) {
                if let Some(l) = self.loops.get_mut(&old) {
                    l.islands.remove(&id);
                    dirty_rings.insert(old);
                }
            }
            if let Some(new) = ring.filter(|new| Some(*new) != before) {
                self.loops
                    .get_mut(&new)
                    .ok_or(Irregular("a loop missing from the tables"))?
                    .islands
                    .insert(id);
                dirty_rings.insert(new);
            }
            let l = self
                .loops
                .get_mut(&id)
                .ok_or(Irregular("a loop missing from the tables"))?;
            if l.class != class || l.thinned.is_none() {
                l.class = class;
                l.thinned = None;
                to_thin.insert(id);
            }
            l.ring = ring;
        }
        // An island loop in no closed block is large land's curb; a ring, and an island loop
        // inside a closed block, are not, whatever their chains were before.
        let settled: BTreeSet<LoopId> = born.iter().chain(&resolve).copied().collect();
        for id in settled {
            let Some(l) = self.loops.get(&id) else {
                continue;
            };
            let on = l.class == LoopClass::Island;
            // chain by chain through the loop's own list: `set_curb` changes other tables
            for index in 0..l.chains.len() {
                let chain = self.loops[&id].chains[index];
                self.set_curb(chain, on, &mut touched);
            }
        }

        // 7. The loops that are new, or that changed class, are thinned.
        let thin: Vec<LoopId> = to_thin.into_iter().collect();
        let thinned: Vec<Result<Loop, Defect>> = crate::thread_pools::install(|| {
            thin.par_iter()
                .map(|id| {
                    let l = &self.loops[id];
                    thin_loop(&l.raw, l.class, &self.gathered)
                })
                .collect()
        });
        self.counters.loops_thinned += thin.len() as u64;
        for (&id, result) in thin.iter().zip(thinned) {
            let thinned = result.map_err(|_| Irregular("a loop that thins away"))?;
            self.loops
                .get_mut(&id)
                .ok_or(Irregular("a loop missing from the tables"))?
                .thinned = Some(Arc::new(thinned));
        }

        // 8. The closed blocks whose ring is new or whose islands changed.
        let rings: Vec<LoopId> = dirty_rings
            .into_iter()
            .filter(|id| self.loops.contains_key(id))
            .collect();
        let made: Vec<Option<Made>> = crate::thread_pools::install(|| {
            rings
                .par_iter()
                .map(|id| {
                    let ring = &self.loops[id];
                    let islands: Option<Vec<&Loop>> = ring
                        .islands
                        .iter()
                        .map(|island| self.loops[island].thinned.as_deref())
                        .collect();
                    let (blocks, defects) = closed_block(
                        ring.thinned.as_deref()?,
                        &islands?,
                        false,
                        &self.gathered,
                        &world,
                    );
                    Some(Made { blocks, defects })
                })
                .collect()
        });
        self.counters.closed_made += rings.len() as u64;
        for (id, made) in rings.into_iter().zip(made) {
            self.set_closed(id, Some(made.ok_or(Irregular("a loop missing from the tables"))?));
            self.made_closed.push(id);
        }

        // 9. The curb of every cell that a chain of large land came into or went out of, read
        // again from the cell's chains. Where an edge of it comes out otherwise than the store
        // held it, the cells within reach of that edge are marked: the cells whose zoned land of
        // open land the book's window rule makes again (section 20.32). No block of large land
        // is made for them (round U4): open land has no block until it is zoned.
        let cells: Vec<Cell> = touched.into_iter().collect();
        let curbs: Vec<Curb> = crate::thread_pools::install(|| {
            cells.par_iter().map(|&cell| self.curb(cell)).collect()
        });
        self.counters.curbs_made += cells.len() as u64;
        let mut dirty_cells: BTreeSet<Cell> = BTreeSet::new();
        let none = Curb::default();
        for (cell, curb) in cells.into_iter().zip(curbs) {
            let held = self.curbs.get(&cell).map_or(&none, |c| &**c);
            if let Some(bounds) = changed_bounds(held, &curb) {
                dirty_cells.extend(cells_of(&world, bounds, LARGE_REACH_MM));
            }
            if curb.stretches.is_empty() {
                self.curbs.remove(&cell);
            } else {
                self.curbs.insert(cell, Arc::new(curb));
            }
        }

        self.counters.cells_marked += dirty_cells.len() as u64;
        if let Some(dirty) = self.dirty.as_mut() {
            dirty.extend(dirty_cells);
        }
        Ok(())
    }

    // Puts the closed entry of ring `id` in place of the one held, or drops it (`None`): the
    // old entry's blocks leave the block indices for `gone`, the new one's enter them.
    // `O(blocks x (log B + cells they touch))`.
    fn set_closed(&mut self, id: LoopId, made: Option<Made>) {
        let old = match made {
            Some(made) => self.closed.insert(id, made),
            None => self.closed.remove(&id),
        };
        self.reindex(EntryId::Closed(id), old);
    }

    // The block indices after entry `id` changed from `old` to what the store holds now; `old`'s
    // blocks go to `gone`.
    fn reindex(&mut self, id: EntryId, old: Option<Made>) {
        let BlockStore {
            world,
            closed,
            by_key,
            by_cell,
            gone,
            ..
        } = self;
        if let Some(old) = old {
            for (index, block) in old.blocks.iter().enumerate() {
                set_block(world, by_key, by_cell, (id, index as u32), block, false);
            }
            gone.extend(old.blocks);
        }
        let now = match id {
            EntryId::Closed(ring) => closed.get(&ring),
            EntryId::Whole => None,
        };
        for (index, block) in now.into_iter().flat_map(|made| made.blocks.iter().enumerate()) {
            set_block(world, by_key, by_cell, (id, index as u32), block, true);
        }
    }

    // The keys whose blocks the update at hand changed, from the blocks it took out (`gone`)
    // and the entries it made: a key is changed when the blocks that hold it among the ones
    // taken out are not, as a set, the ones that hold it among the ones made. A block taken out
    // and made again the same, by another entry or the same, changes nothing. `O(c log c)` for
    // the `c` blocks taken out and made; everything after a full rebuild.
    fn note_changes(&mut self) {
        let gone = std::mem::take(&mut self.gone);
        let mut changed = std::mem::take(&mut self.changed);
        let mut was: Vec<&RoadBlock> = gone.iter().collect();
        let made = (self.made_closed.iter().filter_map(|id| self.closed.get(id)))
            .flat_map(|made| &made.blocks);
        let whole = self.irregular.iter().flat_map(|(whole, _)| &whole.blocks);
        let mut now: Vec<&RoadBlock> = made.chain(whole).collect();
        was.sort_by_key(|block| block.input.key);
        now.sort_by_key(|block| block.input.key);
        let (mut a, mut b) = (&was[..], &now[..]);
        while let Some(key) = [a.first(), b.first()]
            .into_iter()
            .flatten()
            .map(|block| block.input.key)
            .min()
        {
            let (old, rest) = a.split_at(a.partition_point(|block| block.input.key == key));
            a = rest;
            let (new, rest) = b.split_at(b.partition_point(|block| block.input.key == key));
            b = rest;
            let same = old.len() == new.len() && old.iter().all(|block| new.contains(block));
            if !same {
                changed.push(key);
            }
        }
        drop(was);
        drop(now);
        self.changed = changed;
        // the buffer is kept for the next update
        self.gone = gone;
        self.gone.clear();
    }

    // Large land's curb in `cell`, from the chains the chunk index names for it, in ascending
    // order: the pure function's own `cell_curb` on the chains it would give it.
    fn curb(&self, cell: Cell) -> Curb {
        let chains: Vec<&Chain> = (self.curb_by_cell.get(&cell).into_iter().flatten())
            .map(|&chain| self.chain(chain))
            .collect();
        cell_curb(cell, &chains, &self.gathered.sections, &self.world)
    }

    // Every ring of a closed block and every island loop inside one whose bounding box touches
    // `cell`, rings first, each list ascending: what a cell of large land reads of closed
    // blocks. `O(k log L)` for the `k` loops of the cell.
    pub(super) fn rings_in(&self, cell: Cell) -> Vec<&Loop> {
        let mut rings: Vec<&Loop> = Vec::new();
        for (index, class) in [
            (&self.rings_by_cell, LoopClass::ClosedBlock),
            (&self.islands_by_cell, LoopClass::EnclosedIsland),
        ] {
            for id in index.get(&cell).into_iter().flatten() {
                let l = &self.loops[id];
                if l.class == class {
                    rings.extend(l.thinned.as_deref());
                }
            }
        }
        rings
    }

    // [`Self::rings_in`] as shared pointers, in its order, for a copy (`CurbCopy`). `O(k log L)`.
    pub(super) fn shared_rings(&self, cell: Cell) -> Vec<Arc<Loop>> {
        let mut rings = Vec::new();
        for (index, class) in [
            (&self.rings_by_cell, LoopClass::ClosedBlock),
            (&self.islands_by_cell, LoopClass::EnclosedIsland),
        ] {
            for id in index.get(&cell).into_iter().flatten() {
                let l = &self.loops[id];
                if l.class == class {
                    rings.extend(l.thinned.clone());
                }
            }
        }
        rings
    }

    // Large land's curb in `cell` as the store holds it, or `None` when the cell has none.
    pub(super) fn held_curb(&self, cell: Cell) -> Option<&Curb> {
        self.curbs.get(&cell).map(|c| &**c)
    }

    // The shared curb of `cell`, for a copy (`CurbCopy`). `O(log C)`.
    pub(super) fn shared_curb(&self, cell: Cell) -> Option<Arc<Curb>> {
        self.curbs.get(&cell).cloned()
    }

    // The world the store's blocks are made in.
    pub(super) fn frame(&self) -> &WorldFrame {
        &self.world
    }

    /// The store's entries, the unit of section 3.11: the count of closed blocks (one per
    /// ring, whatever number of blocks its hole cuts give) and of world cells with curb of
    /// large land (open land's curb; no block of it is made since round U4).
    pub fn entries(&self) -> (usize, usize) {
        (self.closed.len(), self.curbs.len())
    }

    /// The blocks of each entry that the last update with something to do made, entry by
    /// entry: the closed blocks whose ring was new or whose islands changed. An entry that came
    /// out as it was is listed all the same; one
    /// the update only dropped is not. It is what an adoption of that update has to put in
    /// place at least (section 3.12), kept for the benchmark that measures it. Empty while the
    /// store holds the pure function's result whole. `O(1)` to start, `O(log entries)` per
    /// entry read.
    pub fn last_made(&self) -> impl Iterator<Item = &[RoadBlock]> {
        (self.made_closed.iter())
            .filter_map(|id| self.closed.get(id))
            .map(|made| &made.blocks[..])
    }

    /// The world cells the last update with something to do marked for large land (its step 9:
    /// the cells within `LARGE_REACH_MM` of every curb edge that came out otherwise, a cell
    /// whose curb went empty included), ascending and each once. After a rebuild from nothing
    /// the same rule across the rebuild: the curb the store held before it against the curb
    /// after, cell by cell, and every cell whose rings of closed blocks came out otherwise
    /// (round PF3). `None` when the update left the land the store cannot follow by its parts
    /// whole, when every cell may differ. What the book's zoned open land reads as a road
    /// edit's cells (`docs/parcels.md` section 20.32, the window rule). `O(1)`.
    pub fn last_dirty_cells(&self) -> Option<&[(i32, i32)]> {
        self.dirty.as_deref()
    }

    /// The keys of the blocks that the last update with something to do made new, dropped, or
    /// gave another outline, kind, side or key list, ascending and without repeats (section
    /// 3.13): what paint counts again and free parcels cut again. A block made again the same
    /// is not listed. After a full rebuild it is every key that differs from before; after the
    /// first update, every key. `O(1)`.
    pub fn changed_keys(&self) -> &[u64] {
        &self.changed
    }

    /// The block that holds key `key` when exactly one block of the store does, else `None`
    /// (section 3.13: keys must be unique among the blocks the paint reads; two closed blocks
    /// with the same corner nodes share a key, section 3.9, and neither is offered).
    /// `O(log B)`.
    pub fn block(&self, key: u64) -> Option<&RoadBlock> {
        let mut held = (self.by_key.range((key, FIRST_ENTRY, 0)..)).take_while(|at| at.0 == key);
        let &(_, id, index) = held.next()?;
        if held.next().is_some() {
            return None;
        }
        let blocks = match id {
            EntryId::Closed(ring) => &self.closed.get(&ring)?.blocks,
            EntryId::Whole => &self.irregular.as_ref()?.0.blocks,
        };
        blocks.get(index as usize)
    }

    /// Puts into `out` (cleared first) the keys of the blocks whose outlines' bounding boxes
    /// touch world cell `chunk`, ascending, each once; a key that more than one block holds is
    /// left out, as [`Self::block`] leaves it. `O(k log B)` for the `k` blocks that touch the
    /// cell; no allocation once `out` has grown.
    pub fn blocks_in_chunk(&self, chunk: ChunkKey, out: &mut Vec<u64>) {
        out.clear();
        let from = (chunk, 0, FIRST_ENTRY, 0);
        let held = (self.by_cell.range(from..)).take_while(|at| at.0 == chunk);
        for &(_, key, _, _) in held {
            if out.last() != Some(&key) && self.unique(key) {
                out.push(key);
            }
        }
    }

    // Whether exactly one block holds `key`.
    fn unique(&self, key: u64) -> bool {
        let mut held = (self.by_key.range((key, FIRST_ENTRY, 0)..)).take_while(|at| at.0 == key);
        held.next().is_some() && held.next().is_none()
    }
}

impl PaintBlocks for BlockStore {
    fn blocks_in_chunk(&self, chunk: ChunkKey, out: &mut Vec<u64>) {
        BlockStore::blocks_in_chunk(self, chunk, out);
    }

    fn block(&self, key: u64) -> Option<&RoadBlock> {
        BlockStore::block(self, key)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl BlockStore {
    /// The pieces whose chains in the store are not the roadbed's: a piece the store holds
    /// otherwise than the roadbed has it, or holds and the roadbed lacks. Empty after every
    /// update of a store that was told of every edit.
    pub(super) fn stale_pieces(
        &self,
        graph: &RegionGraph,
        roadbed: &RoadbedSystem,
    ) -> Vec<PieceId> {
        let mut pieces = Vec::new();
        let everywhere = [
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::INFINITY,
        ];
        roadbed.grounded_pieces_in_bounds(everywhere, &mut pieces);
        let mut stale: Vec<PieceId> = pieces
            .iter()
            .copied()
            .filter(|&id| {
                let read = piece_chains(graph, roadbed, id, &mut ChainScratch::default());
                !self.holds(id, &read)
            })
            .collect();
        stale.extend(
            self.pieces
                .keys()
                .filter(|id| pieces.binary_search(id).is_err()),
        );
        stale
    }

    /// The world cells the block index names, ascending.
    pub(crate) fn indexed_cells(&self) -> Vec<Cell> {
        let mut cells: Vec<Cell> = self.by_cell.iter().map(|at| at.0).collect();
        cells.dedup();
        cells
    }

    /// Everything the store holds besides its blocks, as text: the chains of each piece with
    /// their loops, the loops with their classes, rings, islands and aprons, the three chunk
    /// indices and the entries' keys. Section slots are left out: they are given out in the
    /// order of the edits and name nothing.
    pub fn state(&self) -> String {
        use std::fmt::Write;
        let mut out = String::new();
        for (id, piece) in &self.pieces {
            let corners: Vec<_> = piece.chains.iter().map(|c| c.corners).collect();
            let _ = writeln!(
                out,
                "{id:?} {:?} {:?} {corners:?}",
                piece.loop_of, piece.curb
            );
        }
        for (id, l) in &self.loops {
            let _ = writeln!(
                out,
                "{id:?} {:?} {:?} {:?} {:?} {:?} {:?}",
                l.class,
                l.chains,
                l.ring,
                l.islands,
                l.raw.points,
                l.thinned.as_ref().map(|t| &t.points),
            );
        }
        let _ = writeln!(
            out,
            "{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?} {:?} {:?}",
            self.rings_by_cell,
            self.islands_by_cell,
            self.curb_by_cell,
            self.curbs,
            self.closed.keys(),
            self.curbs.keys(),
            self.starts,
            self.stops,
            self.irregular(),
        );
        out
    }
}
