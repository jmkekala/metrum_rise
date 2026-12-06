// SPDX-License-Identifier: GPL-3.0-or-later

//! The parcel book (`docs/parcels.md` section 19.2): the parcel system's state in the running
//! game, one field of the simulation core beside the old zoning.
//!
//! The book holds the block store, the paint raster and the built parcels, and the marks of the
//! road edits the store has not read yet. Round W1 keeps the store in step with the roads and
//! leaves the rest empty: no paint is written (round T1), no building is placed on a parcel
//! (round G1), nothing of the book is saved (round S1).
//!
//! **How the store follows the roads** (section 19.3). Every publication of the road tool's view
//! hands the book the roadbed's record of rebuilt owners ([`ParcelBook::note_rebuilt`]), and a
//! change of the no-build flag names its edge ([`ParcelBook::note_edge`]). A road commit then
//! moves the book's contents into a pure job on the published view's graph and roadbed
//! ([`ParcelBook::spawn`]), which brings the store up to date off the commit; every other edit
//! brings it up to date at once ([`ParcelBook::update_in_place`]). The first adoption point after
//! the commit (the next frame, or any editor path, save or load before it) takes the contents
//! back ([`ParcelBook::adopt`]) and applies the marks noted while they were away.
//!
//! **Rule of access.** Every routine that reads or writes the book's contents adopts first, as
//! it adopts a commit's cell lots (`SimCore::adopt_pending_cell_lots` adopts both). Reading the
//! contents while a job holds them is a bug and panics.
//!
//! **Cost.** Noting is `O(owners log pieces)`; a job or an in-place update costs the store's
//! update (`BlockStore::update`, section 3.12); spawning and adopting move the contents, `O(1)`.
//! With no road edit nothing is called: an idle frame costs the book nothing.

mod built;

pub use built::{BuiltParcels, BuiltRecord};

use super::blocks::{BlockStore, WorldFrame};
use super::paint::{PaintRaster, TexelChange};
use super::types::Parcel;
use crate::simulation::core::pure_job::{JobCompletion, PureJob};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::{RebuiltOwners, RoadbedSystem};
use std::sync::Arc;
use std::time::Instant;

/// What the book did, counted: the proof that a game without edits calls nothing (section 3.12,
/// "idle is free"). Never saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BookCounters {
    /// Calls that noted a road edit: rebuilt owners, or an edge whose sides changed.
    pub notes: u64,
    /// Store updates run in place: on an editor path other than a commit, or at an adoption for
    /// the marks noted while a job held the store.
    pub updates_in_place: u64,
    /// Road commit jobs started.
    pub jobs: u64,
    /// Jobs adopted.
    pub adoptions: u64,
    /// Paint changes noted.
    pub paint_notes: u64,
}

/// What one adoption did, with its times in milliseconds.
#[derive(Clone, Copy, Debug, Default)]
pub struct BookAdoption {
    /// Whether a job was adopted.
    pub adopted: bool,
    /// The job's own work, as it ran off the frame.
    pub job_ms: f64,
    /// How long the adoption waited for a job not done yet; zero when the caller waited first
    /// (`ParcelBook::completion`).
    pub wait_ms: f64,
    /// Taking the contents back from the finished job: what the frame pays.
    pub adopt_ms: f64,
    /// The update of the marks noted while the job held the store, in place; zero without one.
    pub in_place_ms: f64,
}

// What the book owns and a road commit's job takes while it runs.
struct Contents {
    store: BlockStore,
    raster: PaintRaster,
    built: BuiltParcels,
}

// A finished job: the contents back, and how long its work took.
struct Done {
    contents: Contents,
    ms: f64,
}

/// Test switches of the book.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct BookTestHooks {
    /// The book notes nothing and runs nothing, as the game was before it (bar W1-2).
    pub(crate) off: bool,
    /// Edits are noted but no update runs until the hold is let go ([`ParcelBook::let_go`]):
    /// the marks of several edits pile up for one update.
    pub(crate) hold: bool,
    /// Every job sleeps this long first, so the next adoption finds it running.
    pub(crate) job_delay: Option<std::time::Duration>,
    /// The keys every update reported changed, in the order of the updates.
    pub(crate) changed: Vec<u64>,
}

/// The parcel system's state in the running game (module documentation).
pub struct ParcelBook {
    world: WorldFrame,
    // `None` while a road commit's job holds them
    contents: Option<Contents>,
    job: Option<PureJob<Done>>,
    // The road edits noted since the store last took them, as the roadbed records them, with the
    // nodes at each edge's two ends added when it is noted, in the graph of that edit: the
    // store reads them later, in a graph that may have moved on (`note_owners`).
    marks: RebuiltOwners,
    // The roadbed generation the store was made from at a load or a new world. The roadbed's
    // record of that rebuild says "every owner", which the store has read: the first such record
    // at this generation is not noted again.
    made_at: Option<u64>,
    counters: BookCounters,
    /// Test switches.
    #[cfg(test)]
    pub(crate) hooks: BookTestHooks,
}

impl ParcelBook {
    /// An empty book for the world `world`: no block until the first update, no paint, no built
    /// parcel. `O(1)`.
    pub fn new(world: WorldFrame) -> ParcelBook {
        ParcelBook {
            world,
            contents: Some(Contents {
                store: BlockStore::new(world),
                raster: PaintRaster::new(world),
                built: BuiltParcels::default(),
            }),
            job: None,
            marks: RebuiltOwners::default(),
            made_at: None,
            counters: BookCounters::default(),
            #[cfg(test)]
            hooks: BookTestHooks::default(),
        }
    }

    /// The book of a world whose roads were just loaded or made: its store made from nothing on
    /// `graph` and `roadbed` (which must be compiled from it), as a load makes it (section
    /// 19.3). The store's cost from nothing (section 3.12: 40 ms on one worker, 10 ms on eight,
    /// for the benchmark city).
    pub fn from_roads(
        world: WorldFrame,
        graph: &RegionGraph,
        roadbed: &RoadbedSystem,
    ) -> ParcelBook {
        let mut book = ParcelBook::new(world);
        book.update_in_place(graph, roadbed);
        if roadbed.is_current() {
            book.made_at = Some(roadbed.generation());
        }
        book
    }

    /// Notes the owners whose pieces the roadbed rebuilt (`RoadbedSystem::take_rebuilt_owners`),
    /// in the edited graph `graph`, with the roadbed's `generation`. Nothing is computed:
    /// the next update reads them. Works while a job holds the store. `O(owners log pieces)`;
    /// nothing at all for an empty record.
    pub fn note_rebuilt(&mut self, graph: &RegionGraph, rebuilt: &RebuiltOwners, generation: u64) {
        #[cfg(test)]
        if self.hooks.off {
            return;
        }
        if rebuilt.is_empty() {
            return;
        }
        // the record of the rebuild the store was made from at a load
        let made = self.made_at.take() == Some(generation) && rebuilt.all;
        if made {
            return;
        }
        self.counters.notes += 1;
        if rebuilt.all {
            self.marks.all = true;
            return;
        }
        self.marks.nodes.extend(rebuilt.nodes.iter().copied());
        for &edge in &rebuilt.edges {
            self.note_owners(graph, edge);
        }
    }

    // Marks `edge` and the nodes at its two ends in `graph`: the store marks the node pieces at
    // a rebuilt edge's ends (section 3.11), and those are the ends of the edit's graph, which
    // the store may no longer read when it takes the marks (a later edit may have moved them).
    // Marking more pieces than an edit changed costs their read and changes nothing.
    fn note_owners(&mut self, graph: &RegionGraph, edge: usize) {
        self.marks.edges.insert(edge);
        if let Some(e) = graph.get_edge(edge) {
            for node in [e.start_node, e.end_node] {
                self.marks.nodes.insert(graph.get_valid_node(node));
            }
        }
    }

    /// Notes that the sides of `edge` may have started or stopped being streets without a new
    /// piece: its no-build flag changed (section 3.11). `O(log pieces)`.
    pub fn note_edge(&mut self, graph: &RegionGraph, edge: usize) {
        #[cfg(test)]
        if self.hooks.off {
            return;
        }
        self.counters.notes += 1;
        self.made_at = None;
        self.note_owners(graph, edge);
    }

    /// Brings the store up to date at once with `graph` and `roadbed`, for an edit that is not
    /// a road commit, as parking reconciles in place on that path (section 19.3). Does nothing
    /// while a job holds the store (the marks wait for its adoption), while the roadbed is not
    /// compiled from the graph (they wait for the next publication), or when nothing was noted.
    /// The store's update (section 3.12); `O(1)` with nothing to do.
    pub fn update_in_place(&mut self, graph: &RegionGraph, roadbed: &RoadbedSystem) -> f64 {
        #[cfg(test)]
        if self.hooks.off || self.hooks.hold {
            return 0.0;
        }
        let Some(contents) = self.contents.as_mut() else {
            return 0.0;
        };
        if (self.marks.is_empty() && contents.store.is_current()) || !roadbed.is_current() {
            return 0.0;
        }
        let start = Instant::now();
        self.counters.updates_in_place += 1;
        contents
            .store
            .note_rebuilt(graph, &std::mem::take(&mut self.marks));
        contents.store.update(graph, roadbed);
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        #[cfg(test)]
        self.hooks
            .changed
            .extend_from_slice(contents.store.changed_keys());
        #[cfg(all(test, debug_assertions))]
        check_store(&contents.store, graph, roadbed, &self.world);
        ms
    }

    /// Moves the book's contents and marks into a pure job that brings the store up to date on
    /// `graph` and `roadbed`, the published view's copies a road commit's cell lots read
    /// (section 19.3, step 3). Nothing is started when nothing was noted, or while a job holds
    /// the contents. `O(1)`; the job costs the store's update.
    pub fn spawn(&mut self, graph: Arc<RegionGraph>, roadbed: Arc<RoadbedSystem>) {
        #[cfg(test)]
        if self.hooks.off || self.hooks.hold {
            return;
        }
        let Some(contents) = self.contents.as_ref() else {
            return;
        };
        if self.marks.is_empty() && contents.store.is_current() {
            return;
        }
        let Some(mut contents) = self.contents.take() else {
            return;
        };
        let marks = std::mem::take(&mut self.marks);
        self.counters.jobs += 1;
        #[cfg(test)]
        let delay = self.hooks.job_delay;
        #[cfg(all(test, debug_assertions))]
        let world = self.world;
        self.job = Some(PureJob::spawn(move || {
            #[cfg(test)]
            if let Some(delay) = delay {
                std::thread::sleep(delay);
            }
            let start = Instant::now();
            contents.store.note_rebuilt(&graph, &marks);
            contents.store.update(&graph, &roadbed);
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            #[cfg(all(test, debug_assertions))]
            check_store(&contents.store, &graph, &roadbed, &world);
            Done { contents, ms }
        }));
    }

    /// The running job's completion, so a caller can finish it outside the extension's pools
    /// (and the simulation thread outside the core lock) before adopting it. `O(1)`.
    pub(crate) fn completion(&self) -> Option<JobCompletion> {
        self.job.as_ref().map(PureJob::completion)
    }

    /// Whether a job holds the book's contents.
    pub fn in_job(&self) -> bool {
        self.job.is_some()
    }

    /// Whether the store has read every road edit noted: no job holds it, no mark waits and
    /// the store has nothing left to update.
    pub fn is_current(&self) -> bool {
        self.contents
            .as_ref()
            .is_some_and(|contents| self.marks.is_empty() && contents.store.is_current())
    }

    /// Takes the contents back from a road commit's job, waiting for it if it is not done
    /// (outside the extension's pools, or after its completion finished it), then brings
    /// the store up to date in place with the marks noted while the job held it, on `graph` and
    /// `roadbed`, the live ones. `O(1)` to take the contents back; the marks cost an update.
    pub fn adopt(&mut self, graph: &RegionGraph, roadbed: &RoadbedSystem) -> BookAdoption {
        let Some(job) = self.job.take() else {
            return BookAdoption::default();
        };
        let start = Instant::now();
        let Done { contents, ms } = job.take();
        let wait_ms = start.elapsed().as_secs_f64() * 1000.0;
        self.contents = Some(contents);
        self.counters.adoptions += 1;
        let adopt_ms = start.elapsed().as_secs_f64() * 1000.0 - wait_ms;
        #[cfg(test)]
        if let Some(contents) = &self.contents {
            self.hooks
                .changed
                .extend_from_slice(contents.store.changed_keys());
        }
        let in_place_ms = self.update_in_place(graph, roadbed);
        BookAdoption {
            adopted: true,
            job_ms: ms,
            wait_ms,
            adopt_ms,
            in_place_ms,
        }
    }

    /// Lets go of the test hold: the marks of every edit noted under it are read in one update.
    #[cfg(test)]
    pub(crate) fn let_go(&mut self, graph: &RegionGraph, roadbed: &RoadbedSystem) {
        self.hooks.hold = false;
        self.update_in_place(graph, roadbed);
    }

    /// Notes a paint gesture's texel changes (section 19.3, "a paint gesture", step 2): the
    /// blocks they touch are counted again and the stale ones cut by a job. Round W1 holds no
    /// counts and no free parcels to make stale, so the body only counts the call; rounds W2
    /// and T1 give it its work. Adopt first. `O(1)`.
    pub fn note_paint(&mut self, changes: &[TexelChange]) {
        if !changes.is_empty() {
            self.counters.paint_notes += 1;
        }
    }

    /// The block store. Adopt first: panics while a job holds it.
    pub fn store(&self) -> &BlockStore {
        &self.contents().store
    }

    /// The paint raster: none painted until round T1. Adopt first.
    pub fn raster(&self) -> &PaintRaster {
        &self.contents().raster
    }

    /// The paint raster to write: a paint gesture's commit, its undo and redo (round T1), which
    /// then call [`Self::note_paint`] with the changes. Adopt first: panics while a job holds
    /// it.
    pub fn raster_mut(&mut self) -> &mut PaintRaster {
        &mut self
            .contents
            .as_mut()
            .expect("the book is written after its job is adopted (adopt_pending_cell_lots)")
            .raster
    }

    /// The built parcels: none until round G1. Adopt first.
    pub fn built(&self) -> &BuiltParcels {
        &self.contents().built
    }

    /// The free parcels of the block `key`: none until round W2 cuts painted blocks, and an
    /// unpainted block has none. Adopt first. `O(1)`.
    pub fn free_parcels(&self, key: u64) -> &[Parcel] {
        let _ = (self.contents(), key);
        &[]
    }

    /// What the book has done since it was made.
    pub fn counters(&self) -> BookCounters {
        self.counters
    }

    /// The world the book lies on.
    pub fn world(&self) -> &WorldFrame {
        &self.world
    }

    fn contents(&self) -> &Contents {
        self.contents
            .as_ref()
            .expect("the book is read after its job is adopted (adopt_pending_cell_lots)")
    }
}

// Test builds check the store against blocks made from nothing at every update, as today's cells
// are checked against a load's (`ZONE-29`): blocks and defects whole, and the block indices the
// paint reads (section 3.13). `O(B log B)` and the pure function's cost.
#[cfg(test)]
pub(crate) fn check_store(
    store: &BlockStore,
    graph: &RegionGraph,
    roadbed: &RoadbedSystem,
    world: &WorldFrame,
) {
    use std::collections::BTreeMap;
    let want = super::blocks::blocks_from_roads(graph, roadbed, world);
    let held = store.road_blocks();
    assert_eq!(
        (held.blocks.len(), held.defects.len()),
        (want.blocks.len(), want.defects.len()),
        "the book's store against blocks from nothing: counts"
    );
    for (index, (got, want)) in held.blocks.iter().zip(&want.blocks).enumerate() {
        assert_eq!(
            got, want,
            "the book's store against blocks from nothing: block {index}"
        );
    }
    assert_eq!(held.defects, want.defects, "the book's store: defects");
    // per key the blocks that hold it; per world cell the keys of the blocks that touch it
    let mut holders: BTreeMap<u64, Vec<&super::blocks::RoadBlock>> = BTreeMap::new();
    let mut by_cell: BTreeMap<(i32, i32), Vec<u64>> = BTreeMap::new();
    for block in &want.blocks {
        holders.entry(block.input.key).or_default().push(block);
        let (mut lo, mut hi) = ([i64::MAX; 2], [i64::MIN; 2]);
        for p in &block.input.outline {
            for axis in 0..2 {
                lo[axis] = lo[axis].min(p[axis] + block.origin[axis]);
                hi[axis] = hi[axis].max(p[axis] + block.origin[axis]);
            }
        }
        let (a, b) = (world.cell_of(lo), world.cell_of(hi));
        for i in a.0..=b.0 {
            for j in a.1..=b.1 {
                by_cell.entry((i, j)).or_default().push(block.input.key);
            }
        }
    }
    for (key, blocks) in &holders {
        let unique = (blocks.len() == 1).then(|| blocks[0]);
        assert_eq!(
            store.block(*key),
            unique,
            "the book's store: block {key:#x} by key"
        );
    }
    // every block in the index under each cell its box touches, and nowhere else
    let cells: Vec<(i32, i32)> = by_cell.keys().copied().collect();
    assert_eq!(
        store.indexed_cells(),
        cells,
        "the book's store: the cells of the block index"
    );
    let mut out = Vec::new();
    for (cell, keys) in &mut by_cell {
        keys.sort_unstable();
        keys.dedup();
        keys.retain(|key| holders[key].len() == 1);
        store.blocks_in_chunk(*cell, &mut out);
        assert_eq!(&out, keys, "the book's store: the blocks of cell {cell:?}");
    }
}
