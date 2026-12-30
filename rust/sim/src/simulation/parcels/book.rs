// SPDX-License-Identifier: GPL-3.0-or-later

//! The parcel book (`docs/parcels.md` section 19.2): the parcel system's state in the running
//! game, one field of the simulation core beside the old zoning.
//!
//! The book holds the block store, the frontage lines (section 20.2), the built parcels and the
//! free parcels of the zoned blocks (a cache, [`free`], with the zoned-land raster derived from
//! it, section 20.8), and the marks of the road edits the store has not read yet. Round W1 keeps
//! the store in step with the roads; round W2 keeps the free parcels in step with the store and
//! the built parcels; round F2 cuts them by the lines ([`ParcelBook::write_lines`], its undo
//! [`ParcelBook::apply_lines`]). Round S1 saves the built parcels with their counters (section
//! 19.6), round F2 the lines in place of the paint; a load makes the store from nothing, puts
//! them back ([`ParcelBook::restore_saved`]) and cuts the zoned blocks once the buildings' land
//! is told ([`ParcelBook::cut_loaded`]). Round G1b places buildings on parcels through the
//! allocator (`BuildingAllocator::place_on_parcel`), which records their built parcels here,
//! and tells the book the land of every other building ([`ParcelBook::set_taken_land`]) and
//! every built parcel released, at each adoption (`BuildingAllocator::tell_book`).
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
//! it adopts a commit's cell lots (`SimCore::adopt_book_and_seal_take` adopts both). Reading the
//! contents while a job holds them is a bug and panics.
//!
//! **Free parcels** (section 19.4). Every update of the store cuts the zoned blocks it reports
//! changed, in the commit's job or in place; a line step ([`ParcelBook::write_lines`], its undo
//! and redo) and a built parcel added or released ([`ParcelBook::add_built`],
//! [`ParcelBook::release_built`]) match and cut their blocks in place at once. So no reader ever
//! finds a stale block. The texels of the zoned-land raster whose value came or went wait for
//! the vegetation ([`ParcelBook::take_zoned_changes`]).
//!
//! **Zoned open land** (section 20.32, "As built: round U2b"). The book keeps the zoned blocks of
//! open land itself ([`OpenBlocks`], read through [`Land`]): the window rule
//! (`BlockStore::zoned_window`) runs after a line step (the boxes of its lines), a built parcel
//! or taken land added or released (its polygon's box), a road update (every cell the store
//! marked) and a load (the whole world, once the buildings' land is told); the blocks it drops
//! and makes are cut again or dropped, those it keeps matched again. Every reader of parcels
//! asks [`ParcelBook::block`], [`ParcelBook::block_at`] or [`ParcelBook::entries_meeting`]; the
//! store's blocks of large land serve the zoning tool's curb only. Test builds check the open
//! blocks against the window rule from nothing after every edit.
//!
//! **Cost.** Noting is `O(owners log pieces)`; a job or an in-place update costs the store's
//! update (`BlockStore::update`, section 3.12) and the cut of the painted blocks it changed;
//! spawning and adopting move the contents, `O(1)`. With no edit nothing is called: an idle
//! frame costs the book nothing.

pub mod built;
pub mod free;
pub mod lines;
pub mod open;
mod trim;
#[cfg(any(test, feature = "test-support"))]
pub mod open_fixtures;
#[cfg(test)]
mod kept_land_tests;
#[cfg(any(test, feature = "test-support"))]
pub mod fixtures;
#[cfg(test)]
pub(crate) mod tests;

pub use built::{BuiltParcels, BuiltRecord, NearBuilt};
use super::place::SavedSite;
pub use free::{EmptyStretch, FreeBlock, empty_stretch, free_parcel_key};
pub use free::{FreeCounters, FreeParcelRef, FreePlot};
pub use lines::{BlockFill, LineStep, block_fill, block_lines, run_fill, stretch_line};
pub use lines::RunFill;
pub use open::Land;

use super::blocks::{
    APRON_DEPTH_MM, BlockStore, OpenBlocks, RoadBlock, WorldFrame, ZonedCounters, ZonedEdit,
};
use super::frontage::{
    Cut, FrontageLine, FrontageLines, LINE_TOLERANCE_MM, LineError, LineValue, MatchCounters,
    blocks_of_line,
};
use super::joined::PlotRequest;
use super::land_use::LandUse;
use super::lot::GroupEnds;
use super::paint::{ChunkKey, PaintRaster, TexelChange};
use super::types::{Parcel, ParcelKind, Point};
use crate::assets::asset::PlotNeed;
use free::FreeParcels;
use crate::simulation::core::pure_job::{JobCompletion, PureJob};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::{RebuiltOwners, RoadbedSystem};
use std::collections::BTreeMap;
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
    /// Line steps written, undone or redone.
    pub line_steps: u64,
}

/// What the book was told of buildings' land (round G1b): the proof that a building placed
/// with nothing painted near it costs a counter and no cut. Never saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LandCounters {
    /// Owners whose taken land was told ([`ParcelBook::set_taken_land`]).
    pub taken_told: u64,
    /// Of those, the owners whose taken land changed.
    pub taken_changed: u64,
    /// Built parcels added.
    pub built_added: u64,
    /// Built parcels released.
    pub built_released: u64,
    /// Built parcels restored by an undo.
    pub built_restored: u64,
    /// Painted blocks cut again for a change of buildings' land.
    pub blocks_cut: u64,
    /// Built parcels recorded as lots cut of a free parcel (`PARCEL-28`): the kernel's trial
    /// stood and its cut is the block's, no second cut.
    pub lots: u64,
    /// Lots the kernel's trial refused: the whole parcel was built instead, a second cut.
    pub lots_refused: u64,
    /// Of [`Self::lots`], those cut of a joined plot of the box split (`PARCEL-77`). Test
    /// builds only.
    #[cfg(any(test, feature = "test-support"))]
    pub joined_lots: u64,
    /// Of those, the lots whose built parcel kept the land the cut left in no parcel
    /// (`PARCEL-77`, option T): the cut's leaf round the lot. Test builds only.
    #[cfg(any(test, feature = "test-support"))]
    pub kept_lots: u64,
    /// Of [`Self::lots_refused`], joined plots' lots whose kept land was refused
    /// (`free::KeptRefusal`): the whole plot was built. Test builds only.
    #[cfg(any(test, feature = "test-support"))]
    pub kept_refused: u64,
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

/// What the book owns and a road commit's job takes while it runs.
#[cfg_attr(any(test, feature = "test-support"), derive(Clone))]
pub struct Contents {
    /// The block store: blocks of land and their releases.
    pub store: BlockStore,
    /// The frontage lines along the streets.
    pub lines: FrontageLines,
    /// The parcels with a building on them.
    pub built: BuiltParcels,
    /// The free plots offered to new buildings.
    pub free: FreeParcels,
    /// the zoned blocks of open land (section 20.32), kept by the window rule round every edit
    pub open: OpenBlocks,
    // Whether the open blocks wait to be made from nothing: from the book's making or a load's
    // lines until the first edit that is not taken land (or `cut_loaded`, or the telling of
    // every building's land). Taken land told before then is read by that one window, so a
    // load or a city's first telling makes the zoned land once, not once a building.
    open_pending: bool,
    // what the window rule did, summed (section 20.32, round U2b's cost by counts)
    zoned: ZonedCounters,
    // the keys of the blocks the store's updates changed since the last take, for the border
    // of a generated plot whose frontage a road edit moved (round P13k)
    road_changed: Vec<u64>,
    // what the test builds' check of the free parcels keeps between two steps (`CODE-45`)
    #[cfg(any(test, feature = "test-support"))]
    kept_wanted: free::KeptWanted,
}

impl Contents {
    /// The land the book cuts: the store's closed blocks and the open blocks.
    pub fn land(&self) -> Land<'_> {
        Land::new(&self.store, &self.open)
    }

    // The window rule for `edit` (section 20.32, "Amendment: round SU2") on the state after it,
    // put in place; returns the keys whose entries follow: those dropped and made (cut again,
    // `false`) and those kept (matched again, `true`: a kept block whose lines changed is cut
    // again). Nothing while the open blocks wait to be made from nothing. The window's cost.
    fn open_edit(&mut self, edit: &ZonedEdit) -> Vec<(u64, bool)> {
        if self.open_pending {
            return Vec::new();
        }
        let done = open::window(&self.store, &self.lines, &self.built, &self.open, edit);
        add_zoned(&mut self.zoned, &done.counters);
        let mut keys: Vec<(u64, bool)> = (done.drop.iter().map(|&k| (k, false)))
            .chain(done.make.iter().map(|m| (m.block.input.key, false)))
            .chain(done.keep.iter().map(|&k| (k, true)))
            .collect();
        self.open.apply(done);
        keys.sort_unstable();
        // a key dropped and made again is cut again once
        keys.dedup_by_key(|k| k.0);
        keys
    }

    // The open blocks made from nothing when they wait (`open_pending`), with their entries:
    // the window rule over the whole world. The window's cost for every line and built land.
    fn open_catch_up(&mut self, world: &WorldFrame) {
        if !self.open_pending {
            return;
        }
        self.open_pending = false;
        let keys = self.open_edit(&ZonedEdit::world());
        let land = Land::new(&self.store, &self.open);
        (self.free).recount(&keys, land, &self.lines, &self.built, world);
    }

    // The open entries whose block's box meets a box of `lines` grown by `T`, to be matched again
    // (`true`): those a line can zone by their outline, as `match_block` reads a line only for a
    // block whose box meets its grown box (the closed blocks' `blocks_near`). A step that leaves
    // the open blocks as they stand needs no more: an entry kept is cut again only where its
    // match changed. `O(l c k log B)` for the `l` lines, the `c` cells of each and the `k`
    // entries listed there.
    fn open_matched(&self, lines: &[&FrontageLine], world: &WorldFrame) -> Vec<(u64, bool)> {
        let land = self.land();
        let t = LINE_TOLERANCE_MM;
        let mut keys: Vec<(u64, bool)> = Vec::new();
        for line in lines {
            let b = polygon_box(&line.points);
            let grown = [b[0] - t, b[1] - t, b[2] + t, b[3] + t];
            let open = land.entries_meeting(world, grown).into_iter();
            keys.extend(open.filter(|&k| self.open.get(k).is_some()).map(|k| (k, true)));
        }
        keys
    }

    // The free parcels after the store's update: the closed blocks it changed cut again, and the
    // window rule on the cells it marked. Test builds then check the store and the cache
    // against blocks and cuts from nothing.
    fn after_update(&mut self, graph: &RegionGraph, roadbed: &RoadbedSystem, world: &WorldFrame) {
        let store = &self.store;
        let mut keys: Vec<(u64, bool)> = (store.changed_keys().iter())
            .map(|&k| (k, false))
            .collect();
        let edit = match store.last_dirty_cells() {
            Some(cells) => ZonedEdit {
                cells: cells.to_vec(),
                ..ZonedEdit::default()
            },
            None => ZonedEdit::world(),
        };
        let open = if edit.world || !edit.cells.is_empty() {
            self.open_edit(&edit)
        } else {
            Vec::new()
        };
        (self.road_changed).extend(keys.iter().map(|k| k.0));
        (self.road_changed).extend(open.iter().filter(|k| !k.1).map(|k| k.0));
        keys.extend(open);
        merge_keys(&mut keys);
        let land = Land::new(&self.store, &self.open);
        (self.free).recount(&keys, land, &self.lines, &self.built, world);
        #[cfg(all(any(test, feature = "test-support"), debug_assertions))]
        {
            let want = check_store(&self.store, graph, roadbed, world);
            self.check_free(&want, world);
        }
        #[cfg(not(all(any(test, feature = "test-support"), debug_assertions)))]
        let _ = (graph, roadbed);
    }

    // The free parcels after a line step touched the store's blocks `keys` (its closed ones are
    // matched again) and changed the lines of `step` (the window rule on their boxes), checked
    // in test builds. A step whose lines cannot change the zoned land of open land (round PF2's
    // fix 1, `BlockStore::step_moves_open_land`: decided from this step's lines on the store's
    // curb as it stands, which a line step does not change) runs no window: the open blocks are
    // the blocks from nothing as they were, and only the open entries a line can still match by
    // their outline are matched again (`open_matched`).
    fn after_lines(&mut self, keys: &[u64], step: &LineStep, world: &WorldFrame) {
        self.open_catch_up(world);
        let store = &self.store;
        let mut all: Vec<(u64, bool)> = (keys.iter())
            .filter(|&&k| store.block(k).is_some())
            .map(|&k| (k, true))
            .collect();
        let changed: Vec<&FrontageLine> = step.added.iter().chain(&step.dropped).collect();
        #[cfg(any(test, feature = "test-support"))]
        step_split::lap(1);
        let moves = store.step_moves_open_land(&self.lines, &changed);
        #[cfg(any(test, feature = "test-support"))]
        step_split::lap(2);
        if moves {
            all.extend(self.open_edit(&ZonedEdit {
                boxes: step_boxes(step),
                ..ZonedEdit::default()
            }));
        } else {
            all.extend(self.open_matched(&changed, world));
        }
        merge_keys(&mut all);
        #[cfg(any(test, feature = "test-support"))]
        step_split::lap(3);
        let land = Land::new(&self.store, &self.open);
        (self.free).recount(&all, land, &self.lines, &self.built, world);
        #[cfg(any(test, feature = "test-support"))]
        step_split::lap(4);
        #[cfg(all(any(test, feature = "test-support"), debug_assertions))]
        self.check_free(&self.store.road_blocks(), world);
        #[cfg(any(test, feature = "test-support"))]
        step_split::lap(5);
    }

    // The free parcels after built land whose polygons are `polygons` (world millimetres) was
    // added or released: the window rule on the boxes of those the zoned curb's shapes do not
    // cover, then the blocks under them before (`before`) and after cut again with their
    // zoning; checked in test builds.
    //
    // Rule PF1-b (section 20.32, "As built: round PF5"): a covered polygon is no input of the
    // zoned land's rules 5 to 7, so adding or releasing it changes no zoned block and its step is
    // local: the cover test (`BlockStore::built_covered`: rules 3 and 4 on the curb of the cells
    // within three of its cells, one overlay), then the entries under it cut again with it as
    // built land. Nothing of it grows with the zoning's length or the city. Rule 4 as amended
    // by the user on 2026-12-14 (round PA44b): a polygon inside closed blocks' land
    // (`BlockStore::built_in_closed_land`) is no input either, so it runs no window; that test
    // runs first, as it reads only the rings of the polygon's cells and no curb.
    fn after_built(&mut self, before: &[u64], polygons: &[&[Point]], world: &WorldFrame) {
        let boxes: Vec<[i64; 4]> = if self.open_pending {
            Vec::new()
        } else {
            (polygons.iter())
                .filter(|p| !self.store.built_in_closed_land(p))
                .filter(|p| !self.store.built_covered(&self.lines, p))
                .map(|p| polygon_box(p))
                .collect()
        };
        let mut keys = if boxes.is_empty() {
            Vec::new()
        } else {
            self.open_edit(&ZonedEdit {
                built: boxes,
                ..ZonedEdit::default()
            })
        };
        keys.extend(before.iter().map(|&k| (k, false)));
        let mut under = Vec::new();
        for polygon in polygons {
            free::blocks_under(&self.land(), world, polygon, &mut under);
            keys.extend(under.iter().map(|&k| (k, false)));
        }
        merge_keys(&mut keys);
        let land = Land::new(&self.store, &self.open);
        (self.free).recount(&keys, land, &self.lines, &self.built, world);
        #[cfg(all(any(test, feature = "test-support"), debug_assertions))]
        self.check_free(&self.store.road_blocks(), world);
    }

    // Test builds: the open blocks against the window rule from nothing (blocks, parted keys,
    // defects; skipped while they wait), and the cache against cuts from nothing on the closed
    // blocks of `blocks` (which the store equals) and the open blocks.
    #[cfg(any(test, feature = "test-support"))]
    pub fn check_free(&self, blocks: &super::blocks::RoadBlocks, world: &WorldFrame) {
        let open: Vec<RoadBlock> = if self.open_pending {
            Vec::new()
        } else {
            let want = self.store.zoned_blocks(&self.lines, &self.built.all_land());
            let held = self.open.zoned();
            assert_eq!(
                (&held.blocks, &held.parted, &held.defects),
                (&want.blocks, &want.parted, &want.defects),
                "the book's open blocks against the window rule from nothing"
            );
            want.blocks
        };
        let closed = (blocks.blocks.iter()).filter(|b| b.land == super::blocks::BlockLand::Closed);
        let all: Vec<&RoadBlock> = closed.chain(open.iter()).collect();
        let (lines, built) = (&self.lines, &self.built);
        free::check_free(&self.free, &all, self.land(), lines, built, world, &self.kept_wanted);
    }
}

// Sorts `keys` by key, one each: a key asked to be cut again (`false`) wins over one asked to
// be matched again (`true`).
fn merge_keys(keys: &mut Vec<(u64, bool)>) {
    keys.sort_unstable();
    keys.dedup_by_key(|k| k.0);
}

// Adds what one window did to the sums.
fn add_zoned(sum: &mut ZonedCounters, c: &ZonedCounters) {
    sum.cells_read += c.cells_read;
    sum.curb_edges += c.curb_edges;
    sum.zoned_edges += c.zoned_edges;
    sum.shapes += c.shapes;
    sum.covered += c.covered;
    sum.closed_overlays += c.closed_overlays;
    sum.overlays += c.overlays;
    sum.overlay_vertices += c.overlay_vertices;
    sum.parts += c.parts;
    sum.dropped += c.dropped;
    sum.parted += c.parted;
    sum.largest_outline = sum.largest_outline.max(c.largest_outline);
    sum.window_cells += c.window_cells;
    sum.fall_back_cells += c.fall_back_cells;
    sum.in_scope += c.in_scope;
    sum.made += c.made;
    sum.kept += c.kept;
}

/// A free plot as a placement reads it ([`ParcelBook::plot_to_build`]): everything
/// `parcels::place::place_site` and the built parcel's record need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlotToBuild {
    /// The key of its block.
    pub block: u64,
    /// The plot's free key (section 19.5): a free parcel's, or a joined plot's.
    pub key: u64,
    /// The block's origin (`RoadBlock::origin`), world millimetres.
    pub origin: Point,
    /// The plot's polygon, counter-clockwise, in the block's frame.
    pub polygon: Vec<Point>,
    /// Per polygon edge, whether it is frontage the plot was picked with.
    pub front: Vec<bool>,
    /// The land use the plot is zoned with.
    pub land_use: LandUse,
    /// The block's release count: the generation a building placed now is built under.
    pub generation: u32,
    /// The free parcels it takes, as places among the block's parcels.
    pub parcels: Vec<u32>,
    /// For a lot cut of the free parcel `parcels[0]` at a landing (`docs/parcels.md` section
    /// 20.28), or of the joined plot of the box split `parcels` (`PARCEL-77`): the rest left
    /// free, in the block's frame, which the kernel's trial holds the cut to
    /// ([`ParcelBook::add_built_lot`]). `None` for a whole plot.
    pub rest: Option<Vec<Point>>,
    /// For a strips' group of a land use that takes turns (`PARCEL-86`, section 20.34): its side
    /// and the free parcels beside it, what the lot function cuts a lot of it by; else `None`.
    pub ends: Option<GroupEnds>,
    /// The free parcel the lot's rest goes to, as a place among the block's parcels (`PARCEL-86`);
    /// `None` when the rest is free land of its own.
    pub beside: Option<u32>,
}

/// A built parcel as a save keeps it (section 19.6): its id, its record and the rectangle that
/// placed its building.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedBuilt {
    /// The book's id (its counter, from 0).
    pub id: u64,
    /// The polygon, land use and generation.
    pub record: BuiltRecord,
    /// The rectangle that placed its building; `None` only for a parcel recorded without one.
    pub site: Option<SavedSite>,
}

/// Why a saved built parcel is left out at a load (section 19.3, "a load"); the running game
/// writes neither, and the save's reader refuses the load for either (`save/parcels.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltLeftOut {
    /// It shares area with no block of the loaded roads.
    NoBlock,
    /// It shares area with the built parcel of this lower id, already put back.
    Overlaps(u64),
}

// A finished job: the contents back, and how long its work took.
struct Done {
    contents: Contents,
    ms: f64,
}

/// Test switches of the book.
#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct BookTestHooks {
    /// The book notes nothing and runs nothing, as the game was before it (bar W1-2).
    pub off: bool,
    /// Edits are noted but no update runs until the hold is let go ([`ParcelBook::let_go`]):
    /// the marks of several edits pile up for one update.
    pub hold: bool,
    /// Every job sleeps this long first, so the next adoption finds it running.
    pub job_delay: Option<std::time::Duration>,
    /// The keys every update reported changed, in the order of the updates.
    pub changed: Vec<u64>,
    /// The kernel's trial of a lot refuses every lot after its cut (`add_built_lot`): the
    /// fall-back to the whole parcel, which no fixture's lot needs.
    pub refuse_lots: bool,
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
    land: LandCounters,
    // Whether the allocator has told the book every building's land since the book was made
    // (`BuildingAllocator::tell_book` tells them all once, then only the changes).
    told_all_land: bool,
    // The world cells whose built parcels last changed at each revision (a built parcel added,
    // released or put back, its box's cells): the road tool's land republishes only those
    // (`PARCEL-10`). Derived, never saved; kept outside the contents, which a job may hold.
    built_marks: BTreeMap<(i32, i32), u64>,
    built_revision: u64,
    /// Test switches.
    #[cfg(any(test, feature = "test-support"))]
    pub hooks: BookTestHooks,
}

impl ParcelBook {
    /// An empty book for the world `world`: no block until the first update, no line, no built
    /// parcel. `O(1)`.
    pub fn new(world: WorldFrame) -> ParcelBook {
        ParcelBook {
            world,
            contents: Some(Contents {
                store: BlockStore::new(world),
                lines: FrontageLines::new(world),
                built: BuiltParcels::default(),
                free: FreeParcels::new(world),
                open: OpenBlocks::new(world),
                open_pending: true,
                zoned: ZonedCounters::default(),
                road_changed: Vec::new(),
                #[cfg(any(test, feature = "test-support"))]
                kept_wanted: free::KeptWanted::default(),
            }),
            job: None,
            marks: RebuiltOwners::default(),
            made_at: None,
            counters: BookCounters::default(),
            land: LandCounters::default(),
            told_all_land: false,
            built_marks: BTreeMap::new(),
            built_revision: 0,
            #[cfg(any(test, feature = "test-support"))]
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
        #[cfg(any(test, feature = "test-support"))]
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
        #[cfg(any(test, feature = "test-support"))]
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
        #[cfg(any(test, feature = "test-support"))]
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
        #[cfg(any(test, feature = "test-support"))]
        self.hooks
            .changed
            .extend_from_slice(contents.store.changed_keys());
        contents.after_update(graph, roadbed, &self.world);
        start.elapsed().as_secs_f64() * 1000.0
    }

    /// Moves the book's contents and marks into a pure job that brings the store up to date on
    /// `graph` and `roadbed`, the published view's copies a road commit's cell lots read
    /// (section 19.3, step 3). Nothing is started when nothing was noted, or while a job holds
    /// the contents. `O(1)`; the job costs the store's update.
    pub fn spawn(&mut self, graph: Arc<RegionGraph>, roadbed: Arc<RoadbedSystem>) {
        #[cfg(any(test, feature = "test-support"))]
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
        #[cfg(any(test, feature = "test-support"))]
        let delay = self.hooks.job_delay;
        let world = self.world;
        self.job = Some(PureJob::spawn(move || {
            #[cfg(any(test, feature = "test-support"))]
            if let Some(delay) = delay {
                std::thread::sleep(delay);
            }
            let start = Instant::now();
            contents.store.note_rebuilt(&graph, &marks);
            contents.store.update(&graph, &roadbed);
            // the cache reads the changed keys right after the update that made them
            contents.after_update(&graph, &roadbed, &world);
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            Done { contents, ms }
        }));
    }

    /// The running job's completion, so a caller can finish it outside the extension's pools
    /// (and the simulation thread outside the core lock) before adopting it. `O(1)`.
    pub fn completion(&self) -> Option<JobCompletion> {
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
        #[cfg(any(test, feature = "test-support"))]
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

    /// A copy of a book no job holds, with its counters, for a test that starts several runs
    /// from one city.
    #[cfg(any(test, feature = "test-support"))]
    pub fn clone_for_test(&self) -> ParcelBook {
        ParcelBook {
            world: self.world,
            contents: Some(self.contents().clone()),
            job: None,
            marks: self.marks.clone(),
            made_at: self.made_at,
            counters: self.counters,
            land: self.land,
            told_all_land: self.told_all_land,
            built_marks: self.built_marks.clone(),
            built_revision: self.built_revision,
            hooks: BookTestHooks::default(),
        }
    }

    /// Lets go of the test hold: the marks of every edit noted under it are read in one update.
    #[cfg(any(test, feature = "test-support"))]
    pub fn let_go(&mut self, graph: &RegionGraph, roadbed: &RoadbedSystem) {
        self.hooks.hold = false;
        self.update_in_place(graph, roadbed);
    }

    /// Writes a gesture's lines `new` (each a value and its points, world millimetres, the land
    /// on the left of each segment) as one line step (`docs/parcels.md` section 20.2): each takes
    /// the next id; an older line the new ones cover in part that then zones nothing anywhere is
    /// dropped; a new erase line that hides nothing is not kept. The blocks of the cells of the
    /// step's lines are matched again in place and at once; one whose zoning changed is cut again
    /// or dropped. Returns the step's undo record (empty when it changed no line), or the reason
    /// a line was refused (then nothing is written). Adopt first: panics while a job holds the
    /// book.
    ///
    /// The step's own matches (`lines::write`: the older lines whose boxes meet a new line's
    /// box and the new lines, each over the blocks of its cells), then the match of each block of
    /// the step's cells and the cut of each whose zoning changed, in parallel. No other block or
    /// line is read.
    pub fn write_lines(&mut self, new: Vec<(LineValue, Vec<Point>)>) -> Result<LineStep, LineError> {
        let world = self.world;
        let contents = self.contents_mut();
        let (mut touched, mut counters) = (Vec::new(), MatchCounters::default());
        #[cfg(any(test, feature = "test-support"))]
        step_split::start();
        let step = lines::write(
            &mut contents.lines,
            &contents.store,
            new,
            &mut touched,
            &mut counters,
        )?;
        contents.free.add_matching(&counters);
        #[cfg(any(test, feature = "test-support"))]
        step_split::lap(0);
        contents.after_lines(&touched, &step, &world);
        self.counters.line_steps += 1;
        Ok(step)
    }

    /// Applies a line step again (`forward`: redo, its dropped lines out and its new ones back
    /// under their ids) or takes it back (undo: the reverse), and matches and cuts the blocks of
    /// the cells of its lines as [`Self::write_lines`] does. The lines must stand as the step
    /// left them (redo) or as it found them (undo), which the undo history's order guarantees.
    /// The counter does not move. Adopt first. `O(l (log L + c))` for the step's `l` lines of `c`
    /// cells, and the matches and cuts of their blocks.
    pub fn apply_lines(&mut self, step: &LineStep, forward: bool) {
        if step.is_empty() {
            return;
        }
        let world = self.world;
        let contents = self.contents_mut();
        let (mut touched, mut counters) = (Vec::new(), MatchCounters::default());
        lines::apply(
            &mut contents.lines,
            &contents.store,
            step,
            forward,
            &mut touched,
            &mut counters,
        );
        contents.free.add_matching(&counters);
        contents.after_lines(&touched, step, &world);
        self.counters.line_steps += 1;
    }

    /// The frontage lines. Adopt first.
    pub fn lines(&self) -> &FrontageLines {
        &self.contents().lines
    }

    /// The texels of the zoned-land raster ([`Self::raster`]) whose value came or went since the
    /// last call (each once a call), for the vegetation patches that read it; the list is
    /// emptied. Adopt first. `O(1)`.
    pub fn take_zoned_changes(&mut self) -> Vec<TexelChange> {
        self.contents_mut().free.take_changes()
    }

    /// The keys of the blocks the road edits made new or changed since the last call (each
    /// once a call, ascending, without repeats), for the borders of generated plots whose
    /// frontage moved (`docs/parcels.md` section 21.3, step 8, round P13k); the list is
    /// emptied. Empty while a job holds the contents. `O(k log k)` for the `k` keys.
    pub fn take_road_changed_blocks(&mut self) -> Vec<u64> {
        let Some(contents) = self.contents.as_mut() else {
            return Vec::new();
        };
        let mut keys = std::mem::take(&mut contents.road_changed);
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    /// Records a built parcel (round G1's placement; hand-made parcels in round W2's tests) and
    /// returns its id: the painted blocks whose land it shares area with are cut again at once,
    /// with it kept (section 9). Adopt first. `O(k (log B + v n))` to find its blocks, and
    /// their cuts.
    pub fn add_built(&mut self, record: BuiltRecord) -> u64 {
        let world = self.world;
        let contents = self.contents_mut();
        contents.open_catch_up(&world);
        let mut keys = Vec::new();
        free::blocks_under(&contents.land(), &world, &record.polygon, &mut keys);
        let polygon = record.polygon.clone();
        let id = contents.built.insert(&world, record);
        contents.after_built(&keys, &[&polygon], &world);
        self.mark_built(polygon_box(&polygon));
        id
    }

    /// Releases the built parcel `id` (a building removed, section 19.3): the record goes, the
    /// release count of every block whose land it shared advances (their free parcels'
    /// generation, section 19.5), and the painted ones among them are cut again at once.
    /// Returns the record, or `None` when no built parcel `id` stands. Adopt first. The cost of
    /// [`Self::add_built`].
    pub fn release_built(&mut self, id: u64) -> Option<BuiltRecord> {
        let world = self.world;
        let contents = self.contents_mut();
        contents.open_catch_up(&world);
        let mut keys = Vec::new();
        free::blocks_under(&contents.land(), &world, &contents.built.get(id)?.polygon, &mut keys);
        let record = contents.built.remove(&world, id)?;
        for &key in &keys {
            contents.built.release_from(key);
        }
        contents.after_built(&keys, &[&record.polygon], &world);
        self.mark_built(polygon_box(&record.polygon));
        Some(record)
    }

    /// Records a built parcel as [`Self::add_built`] does, with the rectangle that placed its
    /// building (section 18.1, step 5: what round S1 saves), and returns its id. Adopt first.
    /// The cost of [`Self::add_built`].
    pub fn add_built_site(&mut self, record: BuiltRecord, site: SavedSite) -> u64 {
        let id = self.add_built(record);
        self.contents_mut().built.set_site(id, Some(site));
        self.land.built_added += 1;
        id
    }

    /// Keeps `site` as the rectangle the building of the built parcel `id` stands on, after a
    /// level change moved it along its street (`BUILD-09`). The parcel's land is unchanged, so
    /// nothing is cut again and no mark is set. Nothing for an id without a parcel. Adopt first.
    /// `O(log n)`.
    pub fn move_built_site(&mut self, id: u64, site: SavedSite) {
        let built = &mut self.contents_mut().built;
        if built.get(id).is_some() {
            built.set_site(id, Some(site));
        }
    }

    /// Records the built parcel of a lot `plot` (a [`PlotToBuild`] with its rest, cut of one
    /// free parcel or of a joined plot at a landing, `docs/parcels.md` section 20.28,
    /// `PARCEL-77`, `PARCEL-86`) as [`Self::add_built_site`] does, when the kernel's trial stands
    /// (rule 6): the lot's block cut once with it built keeps every free parcel outside the
    /// plot and holds the rest in its new free parcels, with the land of the parcel beside a
    /// strips' group when the rest goes to it (`PlotToBuild::beside`), which alone may change;
    /// that cut is then the block's, so a lot costs the one cut a landing costs. On a joined plot
    /// of the box split whose cut leaves land of the plot in no parcel, that land stays with the
    /// building (`free::kept_land`, option T): the built parcel is the cut's leaf round the lot,
    /// the block cut once more with it, and the site in `site` stays the lot's. Returns its id,
    /// or `None` (nothing written, counted) when the trial refuses, the lot lies in more than its
    /// block, or the plot is no longer the one it was cut of (its parcel's key, or a joined
    /// plot's free node or group of its key over its parcels): the caller then builds the whole
    /// plot as today. `record.polygon` is the plot's polygon in world millimetres. Adopt first.
    /// `O(k (log B + v n))` to find its blocks, for a joined plot `O(t n)` to find its node among
    /// the block's `t` tree nodes (a strips' group: one union of its parcels), and one cut (two
    /// with kept land, and `free::kept_land`'s tests).
    pub fn add_built_lot(
        &mut self,
        record: BuiltRecord,
        site: SavedSite,
        plot: &PlotToBuild,
    ) -> Option<u64> {
        let world = self.world;
        #[cfg(any(test, feature = "test-support"))]
        let refuse = self.hooks.refuse_lots;
        let contents = self.contents_mut();
        contents.open_catch_up(&world);
        let trial = match (&plot.rest, plot.parcels.as_slice()) {
            (Some(rest), parcels @ [parcel, more @ ..]) => {
                let mut keys = Vec::new();
                free::blocks_under(&contents.land(), &world, &record.polygon, &mut keys);
                // the plot held: its one free parcel's key, or a joined plot's free node of its
                // key over its parcels (`PARCEL-77`), or a strips' group's union (`PARCEL-86`)
                let held = contents.free.block(plot.block).is_some_and(|e| match more {
                    [] => e.keys.get(*parcel as usize) == Some(&plot.key),
                    _ if plot.ends.is_some() => e.holds_group(plot.block, plot.key, parcels),
                    _ => e.holds_node(plot.block, plot.key, parcels),
                });
                if keys == [plot.block] && held {
                    let lot = (plot.polygon.as_slice(), parcels, rest.as_slice(), plot.beside);
                    let land = contents.land();
                    (contents.free).trial_lot(plot.block, land, &contents.built, &world, lot)
                } else {
                    Err(None)
                }
            }
            _ => Err(None),
        };
        #[cfg(any(test, feature = "test-support"))]
        let trial = trial.and_then(|t| if refuse { Err(None) } else { Ok(t) });
        let free::LotTrial { entry, kept } = match trial {
            Ok(trial) => trial,
            Err(_kept) => {
                self.land.lots_refused += 1;
                #[cfg(any(test, feature = "test-support"))]
                if _kept.is_some() {
                    self.land.kept_refused += 1;
                }
                return None;
            }
        };
        // kept land (`PARCEL-77`, option T): the built parcel is the leaf round the lot; the
        // building's site stays the lot's
        #[cfg(any(test, feature = "test-support"))]
        let widened = kept.is_some();
        let record = match kept {
            Some(leaf) => {
                let origin = contents.land().block(plot.block).map_or([0, 0], |b| b.origin);
                BuiltRecord {
                    polygon: leaf.iter().map(|p| [p[0] + origin[0], p[1] + origin[1]]).collect(),
                    ..record
                }
            }
            None => record,
        };
        let polygon = polygon_box(&record.polygon);
        let id = contents.built.insert(&world, record);
        contents.built.set_site(id, Some(site));
        contents.free.install_entry(plot.block, entry);
        // A lot cut of a free parcel lies in the zoned land that cut it: when the zoned curb's
        // shapes cover it (rule PF1-b) or it lies inside closed blocks' land (rule 4 as amended
        // on 2026-12-14) it changes no zoned block and its trial's cut is the block's; else (its
        // curb's zoning is not the one it was cut by) the window runs.
        let covered = (contents.built.get(id)).is_some_and(|r| {
            let store = &contents.store;
            store.built_in_closed_land(&r.polygon) || store.built_covered(&contents.lines, &r.polygon)
        });
        let keys = if covered {
            Vec::new()
        } else {
            contents.open_edit(&ZonedEdit {
                built: vec![polygon],
                ..ZonedEdit::default()
            })
        };
        let land = Land::new(&contents.store, &contents.open);
        (contents.free).recount(&keys, land, &contents.lines, &contents.built, &world);
        #[cfg(all(any(test, feature = "test-support"), debug_assertions))]
        contents.check_free(&contents.store.road_blocks(), &world);
        self.land.built_added += 1;
        self.land.lots += 1;
        #[cfg(any(test, feature = "test-support"))]
        if plot.parcels.len() > 1 {
            self.land.joined_lots += 1;
        }
        #[cfg(any(test, feature = "test-support"))]
        if widened {
            self.land.kept_lots += 1;
        }
        self.mark_built(polygon);
        Some(id)
    }

    /// Releases the built parcel `id` as [`Self::release_built`] does, counted: a building on a
    /// parcel removed (the allocator's removal, `BuildingAllocator::tell_book`). Adopt first.
    pub fn release_built_of_building(&mut self, id: u64) -> Option<BuiltRecord> {
        let record = self.release_built(id)?;
        self.land.built_released += 1;
        Some(record)
    }

    /// Puts back the built parcel `id` that a removal released, with its record and site as
    /// they were: an undo that restores the building (section 19.3). The release count each of
    /// its blocks advanced goes back: those of `released` when given (the blocks
    /// [`Self::blocks_of_built`] gave when it was released, under roads an edit has changed
    /// since: a road's take, `PARCEL-10`), else those it lies in now. The painted blocks it lies
    /// in now are cut again. `id` must be released, not standing. Adopt first. The cost of
    /// [`Self::add_built`].
    pub fn restore_built(
        &mut self,
        id: u64,
        record: BuiltRecord,
        site: Option<SavedSite>,
        released: Option<&[u64]>,
    ) {
        let world = self.world;
        let contents = self.contents_mut();
        contents.open_catch_up(&world);
        let mut keys = Vec::new();
        free::blocks_under(&contents.land(), &world, &record.polygon, &mut keys);
        for &key in released.unwrap_or(&keys) {
            contents.built.unrelease_from(key);
        }
        let b = polygon_box(&record.polygon);
        let polygon = record.polygon.clone();
        contents.built.restore(&world, id, record);
        contents.built.set_site(id, site);
        contents.after_built(&keys, &[&polygon], &world);
        self.land.built_restored += 1;
        self.mark_built(b);
    }

    /// Sets the taken land of `owner` (section 19.5, built land with id 0: the land of a
    /// building on no built parcel, its polygons in world millimetres) to `land`, none to clear
    /// it. When it changed, the painted blocks whose land the old or the new polygons share
    /// area with are cut again at once, so no free parcel is offered across it. Adopt first.
    ///
    /// `O(log n)` and a compare when nothing changed; else the index update, the lookup of
    /// the painted blocks under the polygons (`free::painted_blocks_under`: an unpainted
    /// block costs its lookup) and their cuts. With nothing painted near: no cut.
    pub fn set_taken_land(&mut self, owner: u64, land: Vec<Vec<Point>>) {
        self.land.taken_told += 1;
        let world = self.world;
        let contents = self.contents_mut();
        if contents.built.taken(owner) == land.as_slice() {
            return;
        }
        let old = contents.built.set_taken(&world, owner, land);
        let mut polygons = old;
        polygons.extend_from_slice(contents.built.taken(owner));
        let mut keys = Vec::new();
        free::painted_blocks_under(contents.land(), &contents.free, &world, &polygons, &mut keys);
        // Taken land is zoned land of its own (section 20.32, rule 4): the window on its boxes.
        // While the open blocks wait (a load's or a new book's telling) the window that makes
        // them reads it; with nothing painted under it and no window, nothing is cut.
        if !keys.is_empty() || !contents.open_pending {
            let polygons: Vec<&[Point]> = polygons.iter().map(Vec::as_slice).collect();
            contents.after_built(&keys, &polygons, &world);
        }
        self.land.taken_changed += 1;
        self.land.blocks_cut += keys.len() as u64;
    }

    /// Puts a save's lines and built parcels into a book just made from the loaded roads
    /// ([`Self::from_roads`]; section 19.3, "a load"): the lines `lines` (made on this book's
    /// world, with their counter), the next built id `next_id`, the release counts `releases` (each above zero) and
    /// the built parcels `built`, by ascending id, each below `next_id`. A built parcel that
    /// shares area with built parcels put back before it gives that land up (`PARCEL-102`,
    /// `trim::trimmed`; `need_of` gives the need its building was placed with, asked only then)
    /// and is logged on the save channel. One that cannot, or that shares area with no block of
    /// the store, is left out and returned with its reason; its blocks' release counts are not
    /// moved. The free
    /// parcels are not cut here: [`Self::cut_loaded`] cuts them once the buildings' taken land
    /// is told, so each painted block is cut once.
    ///
    /// `O(n (k (log B + v m) + b v^2))` for the `n` built parcels, the `k` blocks under each
    /// (`free::blocks_under`) and the `b` built parcels whose boxes touch its cells (the built
    /// parcels' cell index), each overlap test `O(v^2)` for polygons of `v` vertices. Adopt
    /// first (a load's book holds no job).
    pub fn restore_saved(
        &mut self,
        lines: FrontageLines,
        built: Vec<SavedBuilt>,
        next_id: u64,
        releases: std::collections::BTreeMap<u64, u32>,
        need_of: &dyn Fn(u64) -> Option<PlotNeed>,
    ) -> Vec<(u64, BuiltLeftOut)> {
        debug_assert!(lines.world() == &self.world);
        let world = self.world;
        let contents = self.contents_mut();
        contents.lines = lines;
        contents.built = BuiltParcels::loaded(next_id, releases);
        // the open blocks are made once the buildings' land is told (`cut_loaded`)
        contents.open = OpenBlocks::new(world);
        contents.open_pending = true;
        let mut left_out = Vec::new();
        let (mut keys, mut near, mut marked) = (Vec::new(), Vec::new(), Vec::new());
        for SavedBuilt { id, mut record, site } in built {
            debug_assert!(id < next_id);
            // a built parcel on land the roads give no block: none of the store's closed blocks
            // under it, and on open land none of its vertices, and no point a sixteenth along a
            // side from either end, strictly on the land side of the curb edge nearest it within
            // the apron's depth (round U4; the open blocks are made after this, and a built parcel
            // is zoned land of its own, rule 4 of section 20.32). The vertices alone do not do: a
            // lot deeper than the apron has its front ones on the curb and its rear ones out of
            // reach (`PARCEL-103`)
            free::blocks_under(&contents.store, &world, &record.polygon, &mut keys);
            let on_open_land = || {
                let polygon = &record.polygon;
                (0..polygon.len()).any(|i| {
                    let (p, q) = (polygon[i], polygon[(i + 1) % polygon.len()]);
                    let step = [(q[0] - p[0]) / 16, (q[1] - p[1]) / 16];
                    [
                        p,
                        [p[0] + step[0], p[1] + step[1]],
                        [q[0] - step[0], q[1] - step[1]],
                    ]
                    .iter()
                    .any(|&at| contents.store.open_land_at(at, APRON_DEPTH_MM) == Some(true))
                })
            };
            if keys.is_empty() && !on_open_land() {
                left_out.push((id, BuiltLeftOut::NoBlock));
                continue;
            }
            contents
                .built
                .in_box(&world, polygon_box(&record.polygon), &mut near);
            let overlapping: Vec<(u64, &[Point])> = (near.iter())
                .filter_map(|&other| Some((other, &contents.built.get(other)?.polygon[..])))
                .filter(|(_, o)| super::geom::polygons_overlap(o, &record.polygon))
                .collect();
            if let Some(&(first, _)) = overlapping.first() {
                let others: Vec<&[Point]> = overlapping.iter().map(|&(_, o)| o).collect();
                let kept = (site.as_ref().zip(need_of(id)))
                    .and_then(|(site, need)| trim::trimmed(&record.polygon, site, &need, &others));
                let Some(kept) = kept else {
                    left_out.push((id, BuiltLeftOut::Overlaps(first)));
                    continue;
                };
                crate::debug_log!(
                    "save",
                    "parcel_load trimmed_built={id} off_built={:?} area_mm2={} to {}",
                    overlapping.iter().map(|o| o.0).collect::<Vec<_>>(),
                    super::geom::twice_area(&record.polygon) / 2,
                    super::geom::twice_area(&kept) / 2
                );
                record.polygon = kept;
            }
            let b = polygon_box(&record.polygon);
            contents.built.restore(&world, id, record);
            contents.built.set_site(id, site);
            marked.push(b);
        }
        for b in marked {
            self.mark_built(b);
        }
        left_out
    }

    /// Matches and cuts every zoned block of a loaded book (section 19.3, "a load"): the blocks
    /// of the world cells the lines touch, from nothing, in parallel. Call once after
    /// [`Self::restore_saved`] and the telling of every building's taken land
    /// (`BuildingAllocator::tell_book`), which cuts nothing while no block is cut. The raster's
    /// changes are dropped: a load starts the vegetation over. Test builds check the cache
    /// against cuts from nothing. `O(l c log B)` for the `l` lines and the `c` cells of each, and
    /// the match and cut of each block found.
    pub fn cut_loaded(&mut self) {
        let world = self.world;
        let contents = self.contents_mut();
        let (mut keys, mut of_line, mut counters) = (Vec::new(), Vec::new(), MatchCounters::default());
        for line in contents.lines.iter() {
            blocks_of_line(&contents.lines, line, &contents.store, &mut of_line, &mut counters);
            keys.extend_from_slice(&of_line);
        }
        keys.sort_unstable();
        keys.dedup();
        // the store's closed blocks the lines reach; open land by the window over the world
        let store = &contents.store;
        keys.retain(|&k| store.block(k).is_some());
        let land = Land::new(&contents.store, &contents.open);
        (contents.free).after_load(&keys, land, &contents.lines, &contents.built, &world);
        contents.open_catch_up(&world);
        contents.free.take_changes();
        // a load lays no border: the saved yard records hold the hedges
        contents.road_changed.clear();
        #[cfg(all(any(test, feature = "test-support"), debug_assertions))]
        contents.check_free(&contents.store.road_blocks(), &world);
    }

    /// What the book was told of buildings' land since it was made.
    pub fn land_counters(&self) -> LandCounters {
        self.land
    }

    /// Whether the allocator still has to tell the book every building's land: true from the
    /// book's making (a load, a new world) until [`Self::told_all_land`].
    pub fn wants_all_land(&self) -> bool {
        !self.told_all_land
    }

    /// Notes that the allocator told the book every building's land. The open blocks that wait
    /// for it (a new book's: its taken land told whole) are made now, once.
    pub fn told_all_land(&mut self) {
        let world = self.world;
        if let Some(contents) = self.contents.as_mut()
            && !contents.lines.is_empty()
        {
            contents.open_catch_up(&world);
        }
        self.told_all_land = true;
    }

    /// The plot a placement builds on, from a free plot of the block `key`
    /// ([`Self::plot_for`]) or a free parcel ([`Self::free_parcel`]): its polygon and frontage
    /// flags in the block's frame, the block's origin, land use and generation, and its key.
    /// The frontage is the one the plot was picked with (section 18.1, step 1): a strips
    /// group's edges on its side ([`super::place::side_frontage`]), any other plot's by
    /// geometry against the block's street edges ([`super::check::frontage_flags`]). `None`
    /// for a block the store does not offer. Adopt first. `O(n s)` for the plot's `n` vertices
    /// and the block's `s` street edges, and the copy of the block's normal form; for a strips'
    /// group of a land use that takes turns also the free parcels beside it
    /// (`FreeBlock::group_ends`, one pass over the block's free parcels).
    pub fn plot_to_build(
        &self,
        key: u64,
        plot: &FreePlot,
        land_use: LandUse,
    ) -> Option<PlotToBuild> {
        let contents = self.contents();
        let road_block = contents.land().block(key)?;
        let whole = super::types::Block::new(&road_block.input).ok()?;
        let mut front = Vec::new();
        let mut ends = None;
        match plot.side {
            Some(side) => {
                // the strips' own block: the copy of the land use's cut, given whole
                let entry = contents.free.block(key)?;
                let mine = Cut::of(land_use);
                let part = entry.cut.parts.iter().find(|p| p.cut == mine)?;
                super::place::side_frontage(&part.block, &plot.polygon, side, &mut front);
                if land_use.profile().takes_turns() {
                    ends = Some(entry.group_ends(&part.block, plot, side, &front, land_use));
                }
            }
            None => {
                // a free parcel or a box-split node: against the block its parcels' cut was
                // given (round BG1), the whole block for a plot the entry does not hold; a lot on
                // a turning circle's rim fronts on the rim alone (`ROAD-149`)
                let of = (contents.free.block(key)).zip(plot.parcels.first().copied());
                let given = of
                    .and_then(|(entry, first)| entry.cut.given_block(first as usize))
                    .unwrap_or(&whole);
                let kind = of
                    .and_then(|(entry, first)| entry.cut.parcels.get(first as usize))
                    .map_or(ParcelKind::Strip, |parcel| parcel.kind);
                super::check::lot_flags(given, kind, &plot.polygon, &mut front)
            }
        }
        Some(PlotToBuild {
            block: key,
            key: plot.key,
            origin: road_block.origin,
            polygon: plot.polygon.clone(),
            front,
            land_use,
            generation: contents.built.releases(key),
            parcels: plot.parcels.clone(),
            rest: None,
            ends,
            beside: None,
        })
    }

    /// [`Self::plot_to_build`] for the free parcel with key `key`: its block, its polygon, the
    /// land use painted at it. `None` when no single free parcel holds the key or it is not
    /// zoned. Adopt first.
    pub fn free_parcel_to_build(&self, key: u64) -> Option<PlotToBuild> {
        let found = self.free_parcel(key)?;
        let plot = FreePlot {
            key,
            polygon: found.parcel.polygon.clone(),
            parcels: vec![found.index],
            side: None,
        };
        self.plot_to_build(found.block, &plot, found.land_use?)
    }

    /// The block store. Adopt first: panics while a job holds it.
    pub fn store(&self) -> &BlockStore {
        &self.contents().store
    }

    /// The zoned-land raster (`docs/parcels.md` section 20.8): per 2 m texel the land use of
    /// the parcel of a zoned block whose polygon holds its centre, none elsewhere; derived from
    /// the free parcels, never saved. What the drawing's mask, the vegetation and the
    /// lifecycle's grace read. Adopt first.
    pub fn raster(&self) -> &PaintRaster {
        self.contents().free.raster()
    }

    /// The zoned-land raster to write by hand: the vegetation rule's tests by coordinates, which
    /// read any raster. Any later update of the book writes over it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn raster_mut_for_test(&mut self) -> &mut PaintRaster {
        self.contents_mut().free.raster_mut_for_test()
    }

    /// The built parcels: none until round G1. Adopt first.
    pub fn built(&self) -> &BuiltParcels {
        &self.contents().built
    }

    /// The free parcels of the block `key`, in its frame (its `RoadBlock::origin`), in the cut's
    /// order: none for an unpainted block, or a key the store does not offer. Adopt first.
    /// `O(log B)`.
    pub fn free_parcels(&self, key: u64) -> &[Parcel] {
        (self.contents().free.block(key)).map_or(&[], FreeBlock::free_parcels)
    }

    /// The entry of the zoned block `key` (sections 19.4, 20.3): its zoning, its cut (the free
    /// parcels cut by cut and then the built parcels, each parcel's land use, the blocks the
    /// kernel was given with the box split's trees) and its free parcels' keys. `None` for a
    /// block with no land use zoned. Adopt first. `O(log B)`.
    pub fn free_block(&self, key: u64) -> Option<&FreeBlock> {
        self.contents().free.block(key)
    }

    /// Every painted block's key and entry, by ascending key: what growth's scan of free parcels
    /// reads (round G2, section 19.3 "a growth hour", step 1). Adopt first. `O(1)` to start, one
    /// step a block.
    pub fn painted_blocks(&self) -> impl Iterator<Item = (u64, &FreeBlock)> + '_ {
        self.contents().free.iter()
    }

    /// [`Self::painted_blocks`] with each entry's stamp: a number that moves when the entry is made
    /// again or a free parcel of it comes to be offered or not, so an equal stamp of this book
    /// means the same free parcels, cut and answers of [`Self::free_parcel`] for them (`PERF-46`:
    /// growth's kept block scans). Adopt first. `O(1)` to start, one step a block.
    pub fn painted_blocks_stamped(&self) -> impl Iterator<Item = (u64, &FreeBlock, u64)> + '_ {
        self.contents().free.iter_stamped()
    }

    /// How many painted blocks there are: zero when nothing is painted anywhere. Adopt first.
    /// `O(1)`.
    pub fn painted_block_count(&self) -> usize {
        self.contents().free.len()
    }

    /// The revision of the free parcels: it advances with every update that made, dropped or
    /// read again a painted block's entry, so an equal revision means the same free parcels
    /// with the same land uses. Adopt first. `O(1)`.
    pub fn free_revision(&self) -> u64 {
        self.contents().free.revision()
    }

    /// Puts into `out` (cleared first) the keys of the painted blocks whose outlines' bounding
    /// boxes touch world cell `chunk`, ascending: what the drawing of a chunk reads, with
    /// [`Self::free_block`] for each and [`Self::built`] for the built parcels. Adopt first.
    /// `O(k log B)` for the `k` blocks of the cell.
    pub fn painted_blocks_in_chunk(&self, chunk: ChunkKey, out: &mut Vec<u64>) {
        let contents = self.contents();
        contents.land().blocks_in_chunk(chunk, out);
        out.retain(|key| contents.free.block(*key).is_some());
    }

    /// The land the book cuts (section 20.32, round U2b): the store's closed blocks and the
    /// zoned blocks of open land, with the three accessors every reader of parcels asks through
    /// ([`Land::block`], [`Land::block_at`], [`Land::entries_meeting`]). Adopt first. `O(1)`.
    pub fn land(&self) -> Land<'_> {
        self.contents().land()
    }

    /// The block of an entry's key: the zoned block of open land of that key, else the store's
    /// closed block ([`Land::block`]). Adopt first. `O(log B)`.
    pub fn block(&self, key: u64) -> Option<&RoadBlock> {
        self.contents().land().block(key)
    }

    /// The block that can hold parcels at the world point `at` ([`Land::block_at`]). Adopt
    /// first.
    pub fn block_at(&self, at: Point) -> Option<(u64, &RoadBlock)> {
        self.contents().land().block_at(&self.world, at)
    }

    /// The keys of the blocks, closed and open, whose outlines' boxes meet the box `b` (world
    /// millimetres), ascending ([`Land::entries_meeting`]). Adopt first.
    pub fn entries_meeting(&self, b: [i64; 4]) -> Vec<u64> {
        self.contents().land().entries_meeting(&self.world, b)
    }

    /// The zoned blocks of open land (section 20.32): every standing block with its class and
    /// listed box. Adopt first.
    pub fn open_blocks(&self) -> &OpenBlocks {
        &self.contents().open
    }

    /// The place and cause of each defect of open land listed in a world cell the box `area`
    /// (world millimetres) touches, into `out` ([`OpenBlocks::defects_in`]): what a line step
    /// compares before and after it (`PARCEL-74` fix (ii)). Open blocks that wait to be made
    /// from nothing (a new book's, before its first line step) are made first, as the step
    /// would make them, so a defect that stood before the step is read as standing. Adopt
    /// first. [`OpenBlocks::defects_in`]'s cost; once a book, the window over the world.
    pub fn open_defects_in(
        &mut self,
        area: [i64; 4],
        out: &mut Vec<(Point, super::blocks::DefectCause)>,
    ) {
        let world = self.world;
        let contents = self.contents_mut();
        contents.open_catch_up(&world);
        contents.open.defects_in(area, out);
    }

    /// What the window rule of zoned open land did since the book was made, summed (section
    /// 20.32, round U2b's cost by counts).
    pub fn zoned_counters(&self) -> ZonedCounters {
        self.contents().zoned
    }

    /// The free parcel with key `key` (section 19.5), when exactly one free parcel of the
    /// painted blocks holds it: its block, its place and its land use. A key held twice is not
    /// offered. Adopt first. `O(log P)` for the `P` free parcels held.
    pub fn free_parcel(&self, key: u64) -> Option<FreeParcelRef<'_>> {
        self.contents().free.parcel(key)
    }

    /// The plot a building asking `request` takes in the painted block `key`, every parcel of
    /// it zoned `land_use`: one free parcel or a joined plot, by the picking rule of section 10
    /// (`free::plot_for`). `None` when the block is not painted or nothing will do. Adopt
    /// first. The cost of `free::plot_for`.
    pub fn plot_for(&self, key: u64, request: &PlotRequest, land_use: LandUse) -> Option<FreePlot> {
        free::plot_for(key, self.contents().free.block(key)?, request, land_use)
    }

    /// The plots a building asking `request` may take in the painted block `key`, every parcel
    /// zoned `land_use`, in the picking rule's own order, each with the free parcel that names
    /// it (`free::PlotOrder`, round NP2): the one order growth tries a block's plots in and a
    /// later read of a land finds its plot by. Its first plot is [`Self::plot_for`]'s. `None`
    /// when the block is not painted. Adopt first. The cost of `free::PlotOrder`.
    pub fn plot_order(
        &self,
        key: u64,
        request: &PlotRequest,
        land_use: LandUse,
    ) -> Option<free::PlotOrder<'_>> {
        let entry = self.contents().free.block(key)?;
        Some(free::PlotOrder::new(key, entry, request, land_use))
    }

    /// Every joined plot the painted block `key` holds for `request` on land zoned `land_use`,
    /// picked or not (`free::joined_pieces`): what [`Self::plot_for`] chooses among, for the lot
    /// query's causes (round NP1). None for a block that is not painted. Adopt first. The cost
    /// of `free::joined_pieces`.
    pub fn joined_pieces(
        &self,
        key: u64,
        request: &PlotRequest,
        land_use: LandUse,
    ) -> Vec<free::JoinedPiece> {
        (self.contents().free.block(key))
            .map(|entry| free::joined_pieces(key, entry, request, land_use))
            .unwrap_or_default()
    }

    /// The polygon of `points` (in the block `key`'s frame) in world millimetres: what a
    /// placement records as a built parcel. `None` for a key the store does not offer. Adopt
    /// first. `O(n + log B)`.
    pub fn to_world(&self, key: u64, points: &[Point]) -> Option<Vec<Point>> {
        let origin = self.contents().land().block(key)?.origin;
        Some(points.iter().map(|p| [p[0] + origin[0], p[1] + origin[1]]).collect())
    }

    /// What the free-parcel cache has done since the book was made.
    pub fn free_counters(&self) -> FreeCounters {
        self.contents().free.counters()
    }

    /// The keys of the blocks the cache cut, in order, since the book was made.
    #[cfg(any(test, feature = "test-support"))]
    pub fn cut_log(&self) -> &[u64] {
        &self.contents().free.cut_log
    }

    /// What the book has done since it was made.
    pub fn counters(&self) -> BookCounters {
        self.counters
    }

    /// The world the book lies on.
    pub fn world(&self) -> &WorldFrame {
        &self.world
    }

    /// The blocks whose land the polygon `polygon` (world millimetres) shares area with,
    /// ascending: those whose release count releasing a built parcel of that polygon advances
    /// now ([`Self::release_built`]). Adopt first. `O(k (log B + v n))`.
    pub fn blocks_of_built(&self, polygon: &[Point]) -> Vec<u64> {
        let contents = self.contents();
        let mut keys = Vec::new();
        free::blocks_under(&contents.land(), &self.world, polygon, &mut keys);
        keys
    }

    /// The revision of the built parcels: it moves whenever one is added, released or put
    /// back. Readable while a job holds the contents. `O(1)`.
    pub fn built_revision(&self) -> u64 {
        self.built_revision
    }

    /// Each world cell whose built parcels ever changed, with the revision of its last change
    /// ([`Self::built_revision`]'s value then), ascending: the road tool's land republishes the
    /// cells whose revision moved (`PARCEL-10`). `O(1)` to make; one entry a cell.
    pub fn built_cell_revisions(&self) -> impl Iterator<Item = ((i32, i32), u64)> + '_ {
        self.built_marks.iter().map(|(&cell, &revision)| (cell, revision))
    }

    // Marks the world cells the box `b` (world millimetres) touches with a new revision of the
    // built parcels. `O(c log m)` for its `c` cells, one to four for a parcel.
    fn mark_built(&mut self, b: [i64; 4]) {
        self.built_revision += 1;
        let (lo, hi) = (self.world.cell_of([b[0], b[1]]), self.world.cell_of([b[2], b[3]]));
        for i in lo.0..=hi.0 {
            for j in lo.1..=hi.1 {
                self.built_marks.insert((i, j), self.built_revision);
            }
        }
    }

    /// The book's data for reading. Panics while a road commit's job holds it.
    pub fn contents(&self) -> &Contents {
        self.contents
            .as_ref()
            .expect("the book is read after its job is adopted (adopt_book_and_seal_take)")
    }

    fn contents_mut(&mut self) -> &mut Contents {
        self.contents
            .as_mut()
            .expect("the book is written after its job is adopted (adopt_book_and_seal_take)")
    }
}

// The boxes of the lines a step added or dropped (section 20.32: the window rule's edit of a
// line step). `O(l v)`.
fn step_boxes(step: &LineStep) -> Vec<[i64; 4]> {
    (step.added.iter().chain(&step.dropped))
        .map(|line| polygon_box(&line.points))
        .collect()
}

/// A polygon's bounding box, `[least x, least y, greatest x, greatest y]`. `O(v)`.
pub fn polygon_box(polygon: &[Point]) -> [i64; 4] {
    let mut b = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    for p in polygon {
        b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
    }
    b
}

// Test builds check the store against blocks made from nothing at every update, as today's cells
// are checked against a load's (`ZONE-29`): blocks and defects whole, and the block indices the
// paint reads (section 3.13). `O(B log B)` and the pure function's cost.
// Returns the blocks from nothing.
#[cfg(any(test, feature = "test-support"))]
pub fn check_store(
    store: &BlockStore,
    graph: &RegionGraph,
    roadbed: &RoadbedSystem,
    world: &WorldFrame,
) -> super::blocks::RoadBlocks {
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
    want
}

/// Test builds: round PF4's split of a line step's work in the book (`docs/parcels.md` 20.32,
/// "As built: round PF4"), for the Block click record: per stage the milliseconds since the
/// last lap, summed on the calling thread until taken. Stages: 0 the lines written and matched
/// (`lines::write`), 1 the open land's catch-up and the touched keys, 2 round PF2's test of the
/// step's lines on open curb, 3 the window or the open entries matched by their boxes, 4 the
/// matches and cuts (`recount`), 5 the debug build's check from nothing.
#[cfg(any(test, feature = "test-support"))]
pub mod step_split {
    use std::cell::Cell;
    use std::time::Instant;

    thread_local! {
        static SPLIT: Cell<[f64; 6]> = const { Cell::new([0.0; 6]) };
        static AT: Cell<Option<Instant>> = const { Cell::new(None) };
    }

    /// Starts the clock of a step.
    pub(crate) fn start() {
        AT.set(Some(Instant::now()));
    }

    /// Adds the time since the last lap (or start) to `stage`; nothing before a start.
    pub(crate) fn lap(stage: usize) {
        let now = Instant::now();
        if let Some(at) = AT.get() {
            let mut split = SPLIT.get();
            split[stage] += now.duration_since(at).as_secs_f64() * 1000.0;
            SPLIT.set(split);
            AT.set(Some(now));
        }
    }

    /// The stages summed since the last take; stops the clock.
    pub fn take() -> [f64; 6] {
        AT.set(None);
        SPLIT.replace([0.0; 6])
    }
}
