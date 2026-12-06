// SPDX-License-Identifier: GPL-3.0-or-later

//! The block store (`PARCEL-06` round B4, `docs/parcels.md` section 3.11): the blocks of a road
//! graph kept between edits, and brought up to date by working only the land an edit touches.
//!
//! The store holds what [`blocks_from_roads`] computes, in the units an edit changes:
//!
//! - per grounded **piece** its chains on the lattice, linked by their corners;
//! - per **loop** of chains its vertices and, thinned, its edges; a loop is named by the
//!   smallest of its chains, which is the chain the pure function starts it at;
//! - one **entry** per closed block (its ring and the island loops inside it) and one per world
//!   cell of large land, each with the blocks and defects it gives;
//! - the **chain index** (each chain's loop) and the **chunk index** (per 512 m world cell the
//!   rings, the small island loops and the large-land loops near it).
//!
//! An edit is told to the store as the roadbed tells it: the owners whose pieces were rebuilt
//! ([`BlockStore::note_rebuilt`]), and an edge whose sides start or stop being streets without
//! a new piece ([`BlockStore::note_edge`]). [`BlockStore::update`] then reads those pieces
//! again, drops the loops their old chains were on, traces the new loops from the new chains
//! and from the chains the dropped loops leave behind, and makes again the closed blocks and
//! the cells those loops bound. Every step calls the functions the pure function calls, on the
//! same inputs in the same order, so the result is the pure function's bit for bit; the store
//! keeps no history, and no key, order or outline depends on what a block was before.
//!
//! Nothing in the running game calls the store: no commit, job, frame or save. Only its tests
//! do.
//!
//! **The bound, and where it is not met.** For closed blocks an update costs the chain vertices
//! of the loops through the edit's pieces, each within a 512 m window, and the closed blocks
//! those loops bound. For large land it does not follow the edit yet: a large-land loop that
//! lost or gained a chain is traced and thinned whole (a loop that is one run is thinned from
//! its smallest vertex, and the window read of a cell walks the loop), and every cell its
//! bounding box reaches is made again. Section 3.11 states what closes this.

use super::super::geom::{Place, point_in_polygon};
use super::chains::{Chain, Gathered, PieceChains, Section, piece_chains};
use super::closed::closed_block;
use super::large::{Source, cell_blocks, loop_sources};
use super::loops::{Loop, LoopClass, RawLoop, base_class, raw_loop, thin_loop};
use super::{
    APRON_DEPTH_MM, CLOSED_BLOCK_LIMIT_MM, Defect, RoadBlock, RoadBlocks, WorldFrame,
    blocks_from_roads, in_order,
};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::{PieceId, RebuiltOwners, RoadbedSystem};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

// A chain of the store: its piece and its number among the piece's chains. The order of these
// is the order in which the pure function gathers the chains.
type ChainId = (PieceId, u32);
// A loop of the store: the smallest of its chains.
type LoopId = ChainId;
// A world cell.
type Cell = (i32, i32);

// The loop of a chain that is on none yet.
const NO_LOOP: LoopId = (PieceId::Span(usize::MAX), u32::MAX);

// How far round a large-land loop's bounding box a cell can read it: an apron reaches the
// reach and half a metre from its edge, and a cell's window a metre past the cell.
const LARGE_REACH_MM: i64 = APRON_DEPTH_MM + 1_000;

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
    /// Loops traced from a seed chain.
    pub loops_traced: u64,
    /// Chain vertices walked by those traces.
    pub vertices_traced: u64,
    /// Loops thinned.
    pub loops_thinned: u64,
    /// Island loops whose closed block was looked for.
    pub islands_resolved: u64,
    /// Closed blocks made: one per ring, whatever number of blocks its hole cuts give.
    pub closed_made: u64,
    /// World cells of large land made.
    pub cells_made: u64,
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
            cells_made: self.cells_made - before.cells_made,
        }
    }
}

// A piece's chains as the store holds them: their sections are slots of the store's table.
struct StoredPiece {
    chains: Vec<Chain>,
    // each chain's loop
    loop_of: Vec<LoopId>,
    // the slots of the piece's sections
    slots: Vec<u32>,
    // a node piece whose chains its layout does not explain
    defect: Option<Defect>,
}

// One loop of chains.
struct StoredLoop {
    // its chains in the loop's order, from the smallest
    chains: Vec<ChainId>,
    raw: RawLoop,
    class: LoopClass,
    // an island loop inside a closed block: that block's ring
    ring: Option<LoopId>,
    // a closed block's ring: the island loops inside it, ascending
    islands: BTreeSet<LoopId>,
    // the loop thinned as its class has it; `None` between a change of class and the thinning
    thinned: Option<Loop>,
    // a large-land loop: each apron's cell and edge, sorted
    sources: Vec<(Cell, u32)>,
}

impl StoredLoop {
    fn small(&self) -> bool {
        let [x0, y0, x1, y1] = self.raw.bounds;
        x1 - x0 <= CLOSED_BLOCK_LIMIT_MM && y1 - y0 <= CLOSED_BLOCK_LIMIT_MM
    }

    // an island loop that a closed block can hold
    fn small_island(&self) -> bool {
        self.raw.twice_area > 0 && self.small()
    }

    fn large_land(&self) -> bool {
        matches!(self.class, LoopClass::Island | LoopClass::LargeRing)
    }
}

// A loop thinned, with the cell and edge of each of its aprons when it is large land.
type Thinned = (Loop, Vec<(Cell, u32)>);

// The blocks and defects of one entry.
#[derive(Default)]
struct Made {
    blocks: Vec<RoadBlock>,
    defects: Vec<Defect>,
}

// The chains do not link into loops, or a loop is degenerate: the store cannot follow such
// land by its parts and makes everything from nothing. The text says what was found.
struct Irregular(&'static str);

/// The blocks of a road graph, kept between edits.
///
/// Memory is `O(V)` for the `V` chain vertices of the grounded pieces: the chains, each loop's
/// vertices before and after thinning, and the blocks.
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
    // (at most four each); large-land loops by every cell within reach of their bounding box.
    rings_by_cell: BTreeMap<Cell, BTreeSet<LoopId>>,
    islands_by_cell: BTreeMap<Cell, BTreeSet<LoopId>>,
    large_by_cell: BTreeMap<Cell, BTreeSet<LoopId>>,
    // the entries: closed blocks by their ring, large land by its cell
    closed: BTreeMap<LoopId, Made>,
    cells: BTreeMap<Cell, Made>,
    // the pure function's result while the chains do not link, and what was found
    irregular: Option<(RoadBlocks, &'static str)>,
    counters: StoreCounters,
}

// The cells the box `bounds` grown by `grow` touches.
fn cells_of(world: &WorldFrame, bounds: [i64; 4], grow: i64) -> impl Iterator<Item = Cell> {
    let lo = world.cell_of([bounds[0] - grow, bounds[1] - grow]);
    let hi = world.cell_of([bounds[2] + grow, bounds[3] + grow]);
    (lo.0..=hi.0).flat_map(move |i| (lo.1..=hi.1).map(move |j| (i, j)))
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
            large_by_cell: BTreeMap::new(),
            closed: BTreeMap::new(),
            cells: BTreeMap::new(),
            irregular: None,
            counters: StoreCounters::default(),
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
    /// chain vertices of the loops through them, old and new (closed blocks: within a 512 m
    /// window each; large-land loops: the whole loop, the bound not met); the cost of
    /// `closed::closed_block` for each closed block those loops bound; and the cost of
    /// `large::cell_blocks` for each cell within reach of the bounding box of a large-land
    /// loop among them (the bound not met: a long loop reaches cells the edit does not touch).
    pub fn update(&mut self, graph: &RegionGraph, roadbed: &RoadbedSystem) -> StoreCounters {
        let before = self.counters;
        if self.is_current() {
            return StoreCounters::default();
        }
        self.counters.updates += 1;
        let done = if self.all || self.irregular.is_some() {
            self.make_all(graph, roadbed)
        } else {
            let marked = std::mem::take(&mut self.marked);
            self.adopt(graph, roadbed, &marked)
        };
        if let Err(Irregular(found)) = done {
            // land the store cannot follow by its parts: the pure function's result, whole
            self.forget();
            self.all = false;
            self.irregular = Some((blocks_from_roads(graph, roadbed, &self.world), found));
        }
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
        for made in self.closed.values().chain(self.cells.values()) {
            blocks.extend(made.blocks.iter().cloned());
            defects.extend(made.defects.iter().cloned());
        }
        in_order(blocks, defects)
    }

    // Drops everything the store holds.
    fn forget(&mut self) {
        let world = self.world;
        let counters = self.counters;
        *self = BlockStore::new(world);
        self.counters = counters;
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

    // Takes a piece's chains out of the links and gives its section slots back. The loops its
    // chains were on are added to `dead`.
    fn take_out(&mut self, id: PieceId, dead: &mut BTreeSet<LoopId>) {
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
        if l.small_island() {
            out(&mut self.islands_by_cell, 0);
        }
        if l.large_land() {
            out(&mut self.large_by_cell, LARGE_REACH_MM);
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
                .map_init(Vec::new, |near, &id| {
                    if grounded(roadbed, id, near) {
                        piece_chains(graph, roadbed, id)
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
        // them, and the new chains come in as seeds.
        let mut changed: BTreeSet<PieceId> = BTreeSet::new();
        let mut dead: BTreeSet<LoopId> = BTreeSet::new();
        let mut seeds: BTreeSet<ChainId> = BTreeSet::new();
        for (&id, piece) in ids.iter().zip(read) {
            if self.holds(id, &piece) {
                continue;
            }
            self.counters.pieces_changed += 1;
            changed.insert(id);
            self.take_out(id, &mut dead);
            seeds.extend((0..piece.chains.len()).map(|index| (id, index as u32)));
            self.put_in(id, piece);
        }
        let marked = &changed;
        dead.remove(&NO_LOOP);

        // 3. The dead loops leave the tables. Their chains that still stand are seeds. A dead
        // ring's islands look for another closed block; a dead island's ring is made again;
        // dead large land makes its cells again.
        let mut resolve: BTreeSet<LoopId> = BTreeSet::new();
        let mut dirty_rings: BTreeSet<LoopId> = BTreeSet::new();
        let mut dirty_cells: BTreeSet<Cell> = BTreeSet::new();
        let mut gone: Vec<StoredLoop> = Vec::with_capacity(dead.len());
        for &id in &dead {
            let Some(l) = self.loops.remove(&id) else {
                return Err(Irregular("a chain on no loop"));
            };
            self.unindex(id, &l);
            gone.push(l);
        }
        for (&id, l) in dead.iter().zip(&gone) {
            seeds.extend(
                l.chains
                    .iter()
                    .copied()
                    .filter(|chain| !marked.contains(&chain.0)),
            );
            match l.class {
                LoopClass::ClosedBlock => {
                    self.closed.remove(&id);
                    resolve.extend(l.islands.iter().filter(|island| !dead.contains(island)));
                }
                LoopClass::EnclosedIsland => {
                    if let Some(ring) = l.ring.and_then(|ring| self.loops.get_mut(&ring)) {
                        ring.islands.remove(&id);
                        dirty_rings.extend(l.ring);
                    }
                }
                LoopClass::Island | LoopClass::LargeRing => {
                    dirty_cells.extend(cells_of(&world, l.raw.bounds, LARGE_REACH_MM));
                }
            }
        }
        for island in &resolve {
            if let Some(l) = self.loops.get_mut(island) {
                l.ring = None;
            }
        }
        drop(gone);

        // 4. Every seed is followed from corner to corner until it comes back. A walk that
        // does not, or that runs into a loop that stands, is land the store cannot follow.
        let mut walked: BTreeSet<ChainId> = BTreeSet::new();
        let mut paths: Vec<Vec<ChainId>> = Vec::new();
        for &seed in &seeds {
            if walked.contains(&seed) {
                continue;
            }
            let mut path = vec![seed];
            walked.insert(seed);
            let mut at = seed;
            loop {
                let next = self.next(at)?;
                if next == seed {
                    break;
                }
                let stands = self
                    .loops
                    .contains_key(&self.pieces[&next.0].loop_of[next.1 as usize]);
                if stands || !walked.insert(next) {
                    return Err(Irregular("a walk that runs into another loop"));
                }
                path.push(next);
                at = next;
            }
            // from its smallest chain, as the pure function starts it
            let first = (0..path.len()).min_by_key(|&i| path[i]).unwrap_or(0);
            path.rotate_left(first);
            paths.push(path);
        }
        paths.sort_unstable_by_key(|path| path[0]);
        let raws: Vec<Option<RawLoop>> = crate::thread_pools::install(|| {
            paths
                .par_iter()
                .map(|path| raw_loop(path.iter().map(|&chain| self.chain(chain))))
                .collect()
        });
        self.counters.loops_traced += paths.len() as u64;

        // 5. The new loops enter the tables with the class their shape gives them.
        let mut born: Vec<LoopId> = Vec::with_capacity(paths.len());
        for (path, raw) in paths.into_iter().zip(raws) {
            let Some(raw) = raw else {
                return Err(Irregular("a loop of no area"));
            };
            let id = path[0];
            self.counters.vertices_traced += path
                .iter()
                .map(|&chain| self.chain(chain).points.len() as u64)
                .sum::<u64>();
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
                sources: Vec::new(),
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
            if l.small_island() {
                index(&mut self.islands_by_cell);
                resolve.insert(id);
            }
            self.loops.insert(id, l);
            born.push(id);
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
        // that changes hands marks both rings; one that enters or leaves large land marks the
        // cells round it.
        let mut to_thin: BTreeSet<LoopId> = born.iter().copied().collect();
        self.counters.islands_resolved += resolve.len() as u64;
        for &id in &resolve {
            let (before, was_large, bounds) = {
                let l = &self.loops[&id];
                (l.ring, l.thinned.is_some() && l.large_land(), l.raw.bounds)
            };
            let ring = self.ring_round(&self.loops[&id]);
            let class = match ring {
                Some(_) => LoopClass::EnclosedIsland,
                None => LoopClass::Island,
            };
            if was_large && class == LoopClass::EnclosedIsland {
                // it leaves large land
                let l = self
                    .loops
                    .remove(&id)
                    .ok_or(Irregular("a loop missing from the tables"))?;
                self.unindex(id, &l);
                // the small-island index keeps it
                for cell in cells_of(&world, bounds, 0) {
                    self.islands_by_cell.entry(cell).or_default().insert(id);
                }
                self.loops.insert(id, l);
                dirty_cells.extend(cells_of(&world, bounds, LARGE_REACH_MM));
            }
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
                l.sources.clear();
                to_thin.insert(id);
            }
            l.ring = ring;
        }

        // 7. The loops that are new, or that changed class, are thinned; large land gets its
        // aprons' cells.
        let thin: Vec<LoopId> = to_thin.into_iter().collect();
        let thinned: Vec<Result<Thinned, Defect>> = crate::thread_pools::install(|| {
            thin.par_iter()
                .map(|id| {
                    let l = &self.loops[id];
                    let thinned = thin_loop(&l.raw, l.class, &self.gathered)?;
                    let mut sources = Vec::new();
                    if l.large_land() {
                        loop_sources(&thinned, &world, &mut sources);
                        sources.sort_unstable();
                    }
                    Ok((thinned, sources))
                })
                .collect()
        });
        self.counters.loops_thinned += thin.len() as u64;
        for (&id, result) in thin.iter().zip(thinned) {
            let (thinned, sources) = result.map_err(|_| Irregular("a loop that thins away"))?;
            let l = self
                .loops
                .get_mut(&id)
                .ok_or(Irregular("a loop missing from the tables"))?;
            l.thinned = Some(thinned);
            l.sources = sources;
            if l.large_land() {
                for cell in cells_of(&world, l.raw.bounds, LARGE_REACH_MM) {
                    self.large_by_cell.entry(cell).or_default().insert(id);
                    dirty_cells.insert(cell);
                }
            }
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
                        .map(|island| self.loops[island].thinned.as_ref())
                        .collect();
                    let (blocks, defects) = closed_block(
                        ring.thinned.as_ref()?,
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
            self.closed
                .insert(id, made.ok_or(Irregular("a loop missing from the tables"))?);
        }

        // 9. The cells of large land within reach of a loop that came or went. A cell that no
        // apron touches has no entry.
        let cells: Vec<Cell> = dirty_cells.into_iter().collect();
        let made: Vec<Option<Made>> = crate::thread_pools::install(|| {
            cells.par_iter().map(|&cell| self.cell(cell)).collect()
        });
        for (cell, made) in cells.into_iter().zip(made) {
            match made {
                Some(made) => {
                    self.counters.cells_made += 1;
                    self.cells.insert(cell, made);
                }
                None => {
                    self.cells.remove(&cell);
                }
            }
        }
        Ok(())
    }

    // The blocks of large land in `cell` from the large-land loops near it, or `None` when no
    // apron touches the cell. The loops are given in ascending order, which is the order the
    // pure function has them in; a loop that neither reaches the cell's window nor lays an
    // apron on the cell is not read by `cell_blocks`, so leaving the far ones out changes
    // nothing.
    fn cell(&self, cell: Cell) -> Option<Made> {
        let ids = self.large_by_cell.get(&cell)?;
        let mut loops: Vec<&Loop> = Vec::with_capacity(ids.len());
        let mut sources: Vec<Source> = Vec::new();
        for (index, id) in ids.iter().enumerate() {
            let l = &self.loops[id];
            loops.push(l.thinned.as_ref()?);
            let from = l.sources.partition_point(|source| source.0 < cell);
            sources.extend(
                l.sources[from..]
                    .iter()
                    .take_while(|source| source.0 == cell)
                    .map(|&(_, edge)| (cell, index as u32, edge)),
            );
        }
        if sources.is_empty() {
            return None;
        }
        let (blocks, defects) = cell_blocks(cell, &sources, &loops, &self.gathered, &self.world);
        Some(Made { blocks, defects })
    }

    /// The store's entries, the unit of section 3.11: the count of closed blocks (one per
    /// ring, whatever number of blocks its hole cuts give) and of world cells of large land.
    pub fn entries(&self) -> (usize, usize) {
        (self.closed.len(), self.cells.len())
    }
}

#[cfg(test)]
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
            .filter(|&id| !self.holds(id, &piece_chains(graph, roadbed, id)))
            .collect();
        stale.extend(
            self.pieces
                .keys()
                .filter(|id| pieces.binary_search(id).is_err()),
        );
        stale
    }

    /// Everything the store holds besides its blocks, as text: the chains of each piece with
    /// their loops, the loops with their classes, rings, islands and aprons, the three chunk
    /// indices and the entries' keys. Section slots are left out: they are given out in the
    /// order of the edits and name nothing.
    pub(super) fn state(&self) -> String {
        use std::fmt::Write;
        let mut out = String::new();
        for (id, piece) in &self.pieces {
            let corners: Vec<_> = piece.chains.iter().map(|c| c.corners).collect();
            let _ = writeln!(out, "{id:?} {:?} {corners:?}", piece.loop_of);
        }
        for (id, l) in &self.loops {
            let _ = writeln!(
                out,
                "{id:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
                l.class,
                l.chains,
                l.ring,
                l.islands,
                l.raw.points,
                l.thinned.as_ref().map(|t| &t.points),
                l.sources,
            );
        }
        let _ = writeln!(
            out,
            "{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?} {:?} {:?}",
            self.rings_by_cell,
            self.islands_by_cell,
            self.large_by_cell,
            self.closed.keys(),
            self.cells.keys(),
            self.starts,
            self.stops,
            self.irregular(),
        );
        out
    }
}
