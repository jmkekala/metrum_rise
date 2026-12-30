// SPDX-License-Identifier: GPL-3.0-or-later

//! The free parcels of the zoned blocks (`docs/parcels.md` sections 19.4 and 20.3): a cache of
//! the cut by frontage lines, kept per block key beside the block store, and the zoned-land
//! raster derived from it (section 20.8).
//!
//! An entry is kept for every block whose street sides the lines zone with a land use (a zoned
//! block; the book's readers still call it painted): its zoning ([`match_block`]), its cut
//! ([`FrontageCut`]: the free parcels cut by cut, then the built ones, each parcel's land use,
//! the blocks the kernel was given with the box split's trees) and each free parcel's key
//! (section 19.5). A block with no land use zoned has no entry and nothing is cut for it.
//!
//! **The blocks** (section 20.32, "As built: round U2b"): the store's closed blocks and the
//! book's zoned blocks of open land ([`Land`]); the store's blocks of large land are never cut.
//!
//! **When an entry is made again.** After a road edit, every closed key the store reports
//! changed (`BlockStore::changed_keys`) is matched and cut again, or dropped, and so is every
//! zoned block of open land the window rule dropped or made round the cells the store marked.
//! After a line step, every closed block of the world cells its lines touch (`blocks_of_line`)
//! is matched again (one whose zoning is unchanged keeps its entry, any other is cut again or
//! dropped), and the window rule runs on the boxes of its lines: the zoned blocks it dropped or
//! made are cut again or dropped, those it kept matched again. After a built parcel or taken
//! land is added or released, the window rule runs on its box and the blocks it lies in are cut
//! again with their zoning. So the cache always equals [`cut_block`] on the zoning of every
//! block that can hold parcels, with the built parcels that lie in it.
//!
//! **The zoned-land raster** (section 20.8). Each 2 m texel whose centre a parcel of an entry
//! holds (by the row scan's half-open rule) holds that parcel's land use: a free parcel's, or a
//! built parcel's as the cut reads it (the land use with the most zoned frontage along it, none
//! without any; sections 20.3 step 3 and 20.5), so the lifecycle's read at a building's
//! rectangle finds its parcel's land use. Every other texel holds none. It is written when an
//! entry is made or dropped (the old entry's texels cleared, then the new one's written, every
//! clear before every write, so blocks that changed shape never clear each other) and never
//! saved. The texels whose value came or went are kept for the vegetation
//! (`FreeParcels::take_changes`).
//!
//! **Cost.** An update matches and cuts only the blocks named: the store's changed keys, the
//! blocks of a line step's cells, the blocks a built parcel lies in. The matches and cuts run in
//! parallel in the extension's shared pool (or the caller's own pool when the caller is a pool's
//! worker) and are installed in ascending key order, so the result does not depend on the worker
//! count. The raster is written for the entries installed, `O(rows x n + texels)` each. Nothing
//! is called on an idle frame.

use super::super::blocks::{BlockLand, RoadBlock, WorldFrame};
use super::open::Land;
use super::super::box_split::BoxSplit;
use super::super::frontage::{
    BlockZoning, Cut, FrontageCut, FrontageLines, MatchCounters, NoParcels, cut_block,
    match_block,
};
use super::super::geom::{polygons_overlap, sub, twice_area};
use super::super::hash::{Fnv1a, mix};
use super::super::joined::sites::{StripPlot, StripSites, strip_candidates, strip_sites};
use super::super::joined::tree::{TreeScratch, is_free_piece, node_is_sound, rect_fits_node};
use super::super::joined::{Candidate, PlotRequest, UnionScratch, pick_plot, union_of};
use super::super::land_use::LandUse;
use super::super::lot::{GroupEnds, beside_cut_stands, plot_cut_stands, runs_with};
use super::super::place::street_side;
use super::super::paint::{PaintBlocks, PaintRaster, ScanScratch, TexelChange, outline_spans};
#[cfg(any(test, feature = "test-support"))]
use super::super::paint::ChunkKey;
use super::super::types::{Block, BuiltParcel, Parcel, ParcelKind, Point, SplitMethod};
use crate::simulation::buildings::allocator::LandId;
use crate::thread_pools::map_short_on_caller;
use super::built::BuiltParcels;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

/// Round PF4 (`docs/parcels.md` 20.32): blocks to match and cut (the book's matches and cuts
/// after a step, the preview's cuts) go to the worker pool only from this count; under it they
/// run on the calling thread by the same function in the same order, the same bits. A step or a
/// preview move on a town cuts 1 to 7 entries, one cut taking 0.03 to 3.5 ms; a load cuts every
/// entry. Measured on the release test build with the window's cells (`POOL_CELLS` of
/// `blocks::zoned`), eight workers against one: see that constant.
pub const POOL_ENTRIES: usize = 16;

/// The key of a free parcel, or of a joined plot, of polygon `polygon` (in its block's frame)
/// in the block `block_key` (section 19.5): [`LandId::FREE_BIT`], the top bit that is
/// `LandId`'s range of free parcels, and 63 bits of
/// `mix(block key ^ geometry hash of the polygon)`. The geometry hash is FNV-1a over the
/// vertices written as the geometry hash of section 13 writes them (`x,y;` each, in order). A
/// function of the block's key and the parcel's polygon only, so a loaded game gives the same
/// keys. `O(n)` for `n` vertices, no allocation.
pub fn free_parcel_key(block_key: u64, polygon: &[Point]) -> u64 {
    free_parcel_key_at(block_key, [0, 0], polygon)
}

/// The block key every free parcel and joined plot of zoned open land is keyed under (section
/// 20.32, "Identity"): a zoned block's key changes when a stroke joins more land to it, so its
/// free parcels are keyed by this one constant and their polygons in world millimetres, and a
/// parcel that did not change keeps its key.
pub const OPEN_LAND_KEY: u64 = 0x09E4_1A4D_0B10_C539;

// [`free_parcel_key`] of the polygon `polygon` counted from `origin`: the vertices hashed as
// `origin + q`. `O(n)`, no allocation.
fn free_parcel_key_at(block_key: u64, origin: Point, polygon: &[Point]) -> u64 {
    let mut h = Fnv1a::new();
    for q in polygon {
        // writing into the hash cannot fail
        let _ = write!(h, "{},{};", q[0] + origin[0], q[1] + origin[1]);
    }
    LandId::FREE_BIT | (mix(block_key ^ h.finish()) & !LandId::FREE_BIT)
}

/// The key of a free parcel or joined plot of polygon `polygon` (in the frame of the block
/// `block`): [`free_parcel_key`] of the block's key in a closed block; on zoned open land
/// (`BlockLand::Large`, section 20.32) of [`OPEN_LAND_KEY`] and the polygon in world
/// millimetres. `O(n)`, no allocation.
pub fn parcel_key_in(block: &RoadBlock, polygon: &[Point]) -> u64 {
    open_parcel_key(block.input.key, is_open(block), block.origin, polygon)
}

// The key of a parcel of a block of key `key`, open land or not, with origin `origin`.
fn open_parcel_key(key: u64, open: bool, origin: Point, polygon: &[Point]) -> u64 {
    if open {
        free_parcel_key_at(OPEN_LAND_KEY, origin, polygon)
    } else {
        free_parcel_key(key, polygon)
    }
}

/// Whether `block` is a zoned block of open land (section 20.32): the book's blocks of
/// `BlockLand::Large`. The store's own blocks of large land are never cut since round U2b.
pub fn is_open(block: &RoadBlock) -> bool {
    matches!(block.land, BlockLand::Large { .. })
}

/// One zoned block's entry: what [`cut_block`] gives for its zoning, with its free parcels'
/// keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FreeBlock {
    /// The block's origin (`RoadBlock::origin`), world millimetres: where the zoned-land raster
    /// holds its parcels, kept so the entry is cleared from the raster after its block is gone.
    pub origin: Point,
    /// The zoning of the block's street sides by the lines ([`match_block`]).
    pub zoning: BlockZoning,
    /// The cut by that zoning, with the built parcels that lie in the block.
    pub cut: FrontageCut,
    /// For each free parcel of the cut (the first [`FrontageCut::free`] parcels), its key
    /// ([`parcel_key_in`]).
    pub keys: Vec<u64>,
    /// Whether the block is zoned open land (section 20.32): its parcels and joined plots are
    /// keyed by [`OPEN_LAND_KEY`] and their world polygons.
    pub open: bool,
}

impl FreeBlock {
    /// The free parcels, in the cut's order.
    pub fn free_parcels(&self) -> &[Parcel] {
        &self.cut.parcels[..self.cut.free as usize]
    }

    /// The key of a parcel or joined plot of polygon `polygon` (in the block's frame) of this
    /// entry's block `key` ([`parcel_key_in`]). `O(n)`.
    pub fn parcel_key(&self, key: u64, polygon: &[Point]) -> u64 {
        open_parcel_key(key, self.open, self.origin, polygon)
    }

    /// Whether a free node of the box split above leaf height of this entry's block `key` is
    /// keyed `plot_key` ([`Self::parcel_key`]) and takes the free parcels at the places
    /// `parcels` (ascending): the joined plot a lot was cut of stands as it was read
    /// (`PARCEL-77`). `O(t n)` for the `t` nodes of the trees of `n` vertices each, and the
    /// node's parcels once for the node keyed so.
    pub fn holds_node(&self, key: u64, plot_key: u64, parcels: &[u32]) -> bool {
        self.cut.parts.iter().any(|root| {
            let Some(split) = root.tree.as_ref() else {
                return false;
            };
            (split.tree.iter().enumerate()).any(|(i, node)| {
                node.height > 0
                    && is_free_piece(node)
                    && self.parcel_key(key, &node.polygon) == plot_key
                    && {
                        let mut under = parcels_under(split, i as u32, root.first);
                        under.sort_unstable();
                        under == parcels
                    }
            })
        })
    }

    /// Whether the free parcels at the places `parcels` of this entry's block `key` are a strips'
    /// group keyed `plot_key`: their union is one ring of that key ([`Self::parcel_key`]), so the
    /// group a lot was cut of stands as it was read (`PARCEL-86`). The cost of one [`union_of`].
    pub fn holds_group(&self, key: u64, plot_key: u64, parcels: &[u32]) -> bool {
        let free = self.free_parcels();
        let parts: Option<Vec<&[Point]>> = (parcels.iter())
            .map(|&i| free.get(i as usize).map(|p| p.polygon.as_slice()))
            .collect();
        let mut union = Vec::new();
        parts.is_some_and(|parts| union_of(&parts, &mut UnionScratch::default(), &mut union))
            && self.parcel_key(key, &union) == plot_key
    }

    /// The side `side` of the strips' group `plot` in the block `block` its cut was given, and
    /// the free parcels of `land_use` beside it (`docs/parcels.md` section 20.34, the rest of a
    /// group), from its street flags `front`: before it the parcel with a street edge on `side`
    /// that ends where the group's frontage starts, after it the one whose edge starts where the
    /// group's ends, each edge running on from the group's own within 10 degrees, so none lies
    /// round a street corner. `O(F n)` point comparisons for the block's `F` free parcels of `n`
    /// vertices, and one street search per edge met; no allocation.
    pub fn group_ends(
        &self,
        block: &Block,
        plot: &FreePlot,
        side: u32,
        front: &[bool],
        land_use: LandUse,
    ) -> GroupEnds {
        let own = &plot.polygon;
        let n = own.len();
        let edge = |i: usize| (own[i % n], own[(i + 1) % n]);
        // the first and the last edge of the group's frontage, one run
        let first = (0..n).find(|&i| front[i] && !front[(i + n - 1) % n]);
        let last = (0..n).find(|&i| front[i] && !front[(i + 1) % n]);
        let mut beside = [None; 2];
        let (Some(first), Some(last)) = (first, last) else {
            return GroupEnds { side, beside };
        };
        let (start, end) = (edge(first), edge(last));
        for (i, p) in self.free_parcels().iter().enumerate() {
            let at = i as u32;
            if p.kind == ParcelKind::DeadEnd
                || self.cut.land_use[i] != Some(land_use)
                || plot.parcels.contains(&at)
            {
                continue;
            }
            let m = p.polygon.len();
            for k in 0..m {
                let (a, b) = (p.polygon[k], p.polygon[(k + 1) % m]);
                let place = if b == start.0 && runs_with(sub(start.1, start.0), sub(b, a)) {
                    0
                } else if a == end.1 && runs_with(sub(end.1, end.0), sub(b, a)) {
                    1
                } else {
                    continue;
                };
                if street_side(block, a, b) == Some(side) {
                    beside[place] = Some(at);
                }
            }
        }
        GroupEnds { side, beside }
    }
}

/// Why a zoned stretch has no parcel of its land use, as the player is told it (round F6,
/// `docs/parcels.md` 20.6): read off the cut's records ([`CutRecord::no_parcels`]), which are
/// per cut and block, never per stretch.
///
/// [`CutRecord::no_parcels`]: super::super::frontage::CutRecord::no_parcels
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptyStretch {
    /// In every block the stretch zones, its cut gave no free parcel, each for this reason.
    Cut(NoParcels),
    /// The cut gave parcels in a block the stretch zones but none on the stretch, or the
    /// blocks' reasons differ: the honest words are that no parcel fits on this stretch.
    NotHere,
}

/// Why a stretch of `land_use` with no parcel of it stays empty, from the entries of the blocks
/// it zones (`entries`; a block whose cut of `land_use` zoned nothing is passed over). The one
/// reader of the cut's reason: the release, the drag's preview and the hover ask it of the
/// entries they already hold, so no cut is made to answer. `O(k c)` for `k` entries of `c` cuts
/// (at most four), no allocation.
pub fn empty_stretch<'a>(
    entries: impl IntoIterator<Item = &'a FreeBlock>,
    land_use: LandUse,
) -> EmptyStretch {
    let cut = Cut::of(land_use);
    let mut why: Option<NoParcels> = None;
    for entry in entries {
        let Some(record) = entry.cut.cuts.iter().find(|r| r.cut == cut) else {
            continue;
        };
        match (record.no_parcels, why) {
            (None, _) => return EmptyStretch::NotHere,
            (Some(r), None) => why = Some(r),
            (Some(r), Some(w)) if std::mem::discriminant(&r) == std::mem::discriminant(&w) => {}
            (Some(_), Some(_)) => return EmptyStretch::NotHere,
        }
    }
    why.map_or(EmptyStretch::NotHere, EmptyStretch::Cut)
}

/// A free parcel found by its key.
#[derive(Clone, Copy, Debug)]
pub struct FreeParcelRef<'a> {
    /// The key of the block it lies in.
    pub block: u64,
    /// Its place among the block's parcels ([`FrontageCut::parcels`]).
    pub index: u32,
    /// The parcel, in the block's frame.
    pub parcel: &'a Parcel,
    /// Its land use by its zoned frontage, or `None`: not zoned.
    pub land_use: Option<LandUse>,
}

/// The plot a request takes in a zoned block: one free parcel, or a joined plot of several
/// (section 10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FreePlot {
    /// The plot's key: the free parcel's, or for a joined plot that of its polygon
    /// ([`free_parcel_key`]).
    pub key: u64,
    /// The polygon to build, counter-clockwise, in the block's frame.
    pub polygon: Vec<Point>,
    /// The free parcels it takes, as their places among the block's parcels, ascending.
    pub parcels: Vec<u32>,
    /// A strips group's side (its frontage is the union's edges on that side,
    /// `place::side_frontage`); `None` for a single parcel or a box-split node, whose frontage
    /// is found by geometry (`check::frontage_flags`).
    pub side: Option<u32>,
}

/// What the cache did, counted: the proof that its cost follows the edit (bars W2-2, F2-5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FreeCounters {
    /// What matching the blocks named did.
    pub matching: MatchCounters,
    /// Blocks cut.
    pub cuts: u64,
    /// Blocks matched after a line step whose zoning had not changed: their entry kept, no cut.
    pub kept: u64,
    /// Entries dropped: the block is gone, holds no land use, or its key became held twice.
    pub dropped: u64,
    /// Texels of the zoned-land raster written (cleared or set).
    pub texels_written: u64,
}

// What one block's match decided.
enum Decision {
    // no land use zoned, or the block is not offered: no entry
    Drop,
    // the zoning stands: the entry kept
    Keep,
    // made again
    Entry(Box<FreeBlock>),
}

/// The cache: per zoned block its entry, every free parcel by key, and the zoned-land raster.
#[derive(Clone, Debug)]
pub struct FreeParcels {
    blocks: BTreeMap<u64, FreeBlock>,
    // every free parcel by its key: (key, block key, place among the block's parcels)
    by_key: BTreeSet<(u64, u64, u32)>,
    // the zoned-land raster (module documentation)
    raster: PaintRaster,
    // the texels whose value came or went since they were last taken, each once
    changes: Vec<TexelChange>,
    counters: FreeCounters,
    // Advances with every install that changed an entry (made or dropped): what a reader of the
    // free parcels compares to learn that nothing changed (round G2's owners of supply's rows).
    revision: u64,
    // Per entry the revision that last changed what a reader of it finds (`PERF-46`): the entry
    // made, or a free parcel's key coming to be or ceasing to be held by another entry too (a key
    // held twice is not offered). The same keys as `blocks`.
    stamps: BTreeMap<u64, u64>,
    // the keys of the blocks cut, in the order of the updates (test builds)
    #[cfg(any(test, feature = "test-support"))]
    pub(super) cut_log: Vec<u64>,
}

impl FreeParcels {
    /// An empty cache on `world`. `O(1)`.
    pub(super) fn new(world: WorldFrame) -> FreeParcels {
        FreeParcels {
            blocks: BTreeMap::new(),
            by_key: BTreeSet::new(),
            raster: PaintRaster::new(world),
            changes: Vec::new(),
            counters: FreeCounters::default(),
            revision: 0,
            stamps: BTreeMap::new(),
            #[cfg(any(test, feature = "test-support"))]
            cut_log: Vec::new(),
        }
    }

    /// Matches and cuts every block among `keys` from nothing: a load's free parcels, after its
    /// lines, built parcels and taken land are in place (section 19.3, "a load"), `keys` the
    /// closed blocks of the cells the lines touch. [`Self::recount`] of those keys.
    pub(super) fn after_load(
        &mut self,
        keys: &[u64],
        land: Land<'_>,
        lines: &FrontageLines,
        built: &BuiltParcels,
        world: &WorldFrame,
    ) {
        let keys: Vec<(u64, bool)> = keys.iter().map(|&k| (k, false)).collect();
        self.recount(&keys, land, lines, built, world);
    }

    /// Matches every block of `keys` and cuts the zoned ones; a key `land` no longer offers
    /// drops its entry; a key given with `true` (reuse) whose block's zoning equals its entry's
    /// keeps it, one given with `false` is cut again. In parallel from `POOL_ENTRIES` keys;
    /// installed in ascending key order.
    pub fn recount(
        &mut self,
        keys: &[(u64, bool)],
        land: Land<'_>,
        lines: &FrontageLines,
        built: &BuiltParcels,
        world: &WorldFrame,
    ) {
        if keys.is_empty() {
            return;
        }
        let entries = &self.blocks;
        let made: Vec<(u64, Decision, FreeCounters)> =
            map_short_on_caller(keys, keys.len(), POOL_ENTRIES, |&(key, reuse)| {
                let mut counters = FreeCounters::default();
                let decision = match land.block(key) {
                    Some(block) => match Block::new(&block.input) {
                        Ok(normal) => {
                            let zoning =
                                match_block(block, &normal, lines, &mut counters.matching);
                            let stands = entries.get(&key).is_some_and(|e| e.zoning == zoning)
                                || (entries.get(&key).is_none() && !zoning.has_land_use());
                            if reuse && stands {
                                Decision::Keep
                            } else {
                                made_again(block, zoning, built, world)
                            }
                        }
                        Err(_) => Decision::Drop,
                    },
                    None => Decision::Drop,
                };
                (key, decision, counters)
            });
        self.install(made);
    }

    // Puts the decisions in place, in ascending key order: every entry dropped or replaced is
    // taken out and its texels cleared first, then every new entry is put in and its texels
    // written, then the raster's changes are netted per texel. `O(d log B + k log K + t log t)`
    // for `d` decisions, the `k` parcels of the entries dropped and made against `K` keys held,
    // and the `t` texels written.
    fn install(&mut self, mut made: Vec<(u64, Decision, FreeCounters)>) {
        made.sort_unstable_by_key(|m| m.0);
        let mut scan = ScanScratch::default();
        let mut spans = Vec::new();
        let mut written: Vec<TexelChange> = Vec::new();
        let mut put = Vec::new();
        let mut changed = false;
        // the other entries that hold a key taken out or put in: stamped too
        let mut shared = Vec::new();
        for (key, decision, counters) in made {
            self.add_counters(&counters);
            match decision {
                Decision::Keep => self.counters.kept += 1,
                Decision::Drop => {
                    if let Some(old) = self.blocks.remove(&key) {
                        self.unindex(key, &old, &mut shared);
                        self.paint(&old, false, &mut scan, &mut spans, &mut written);
                        self.stamps.remove(&key);
                        self.counters.dropped += 1;
                        changed = true;
                    }
                }
                Decision::Entry(entry) => {
                    if let Some(old) = self.blocks.remove(&key) {
                        self.unindex(key, &old, &mut shared);
                        self.paint(&old, false, &mut scan, &mut spans, &mut written);
                    }
                    put.push((key, entry));
                    changed = true;
                }
            }
        }
        for (key, entry) in put {
            for (index, &free) in entry.keys.iter().enumerate() {
                self.other_holders(free, key, &mut shared);
                self.by_key.insert((free, key, index as u32));
            }
            self.stamps.insert(key, self.revision + 1);
            self.paint(&entry, true, &mut scan, &mut spans, &mut written);
            self.counters.cuts += 1;
            #[cfg(any(test, feature = "test-support"))]
            self.cut_log.push(key);
            self.blocks.insert(key, *entry);
        }
        if changed {
            self.revision += 1;
        }
        for key in shared {
            if let Some(stamp) = self.stamps.get_mut(&key) {
                *stamp = self.revision;
            }
        }
        self.counters.texels_written += written.len() as u64;
        // per texel its value before the first write and after the last: came or went
        written.sort_by_key(|c| c.texel);
        for run in written.chunk_by(|a, b| a.texel == b.texel) {
            let (old, new) = (run[0].old, run[run.len() - 1].new);
            if old.is_none() != new.is_none() {
                self.changes.push(TexelChange {
                    texel: run[0].texel,
                    old,
                    new,
                });
            }
        }
    }

    // Writes the parcels of `entry` into the raster (`set`: each its land use; a parcel with
    // none is not written) or clears them (`set` false), logging each texel written. The row
    // scan of each parcel, `O(rows x n + texels)`; the spans' buffer is reused.
    fn paint(
        &mut self,
        entry: &FreeBlock,
        set: bool,
        scan: &mut ScanScratch,
        spans: &mut Vec<[i32; 3]>,
        written: &mut Vec<TexelChange>,
    ) {
        for (parcel, land_use) in entry.cut.parcels.iter().zip(&entry.cut.land_use) {
            let value = match (set, land_use) {
                (false, _) => None,
                (true, Some(u)) => Some(*u),
                (true, None) => continue,
            };
            spans.clear();
            outline_spans(
                &self.raster,
                entry.origin,
                &parcel.polygon,
                (0, i32::MAX),
                scan,
                |j, i0, i1| spans.push([j, i0, i1]),
            );
            for &[j, i0, i1] in spans.iter() {
                for i in i0..=i1 {
                    if let Some(old) = self.raster.set([i, j], value)
                        && old != value
                    {
                        written.push(TexelChange {
                            texel: [i, j],
                            old,
                            new: value,
                        });
                    }
                }
            }
        }
    }

    // Takes the free parcels of `old`, the entry of the block `key`, out of the index; the other
    // blocks that hold one of their keys go to `shared`.
    fn unindex(&mut self, key: u64, old: &FreeBlock, shared: &mut Vec<u64>) {
        for (index, &free) in old.keys.iter().enumerate() {
            self.by_key.remove(&(free, key, index as u32));
            self.other_holders(free, key, shared);
        }
    }

    // Pushes onto `out` the blocks other than `key` that hold the free parcel key `free`: none
    // but for a key held twice. `O(log P)`.
    fn other_holders(&self, free: u64, key: u64, out: &mut Vec<u64>) {
        let held = (self.by_key.range((free, 0, 0)..)).take_while(|at| at.0 == free);
        out.extend(held.map(|at| at.1).filter(|&block| block != key));
    }

    fn add_counters(&mut self, c: &FreeCounters) {
        let (m, n) = (&mut self.counters.matching, &c.matching);
        m.blocks += n.blocks;
        m.lines += n.lines;
        m.pairs += n.pairs;
        m.cells += n.cells;
        m.block_keys += n.block_keys;
        self.counters.cuts += c.cuts;
        self.counters.kept += c.kept;
        self.counters.dropped += c.dropped;
    }

    /// Adds `c`'s matching to the counters: a line step's own matches (its lines' blocks).
    pub(super) fn add_matching(&mut self, c: &MatchCounters) {
        self.add_counters(&FreeCounters {
            matching: *c,
            ..FreeCounters::default()
        });
    }

    /// The zoned-land raster (module documentation).
    pub(super) fn raster(&self) -> &PaintRaster {
        &self.raster
    }

    /// The raster to write by hand (the book's `raster_mut_for_test`).
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn raster_mut_for_test(&mut self) -> &mut PaintRaster {
        &mut self.raster
    }

    /// The texels whose value came or went since the last call, each once, by ascending texel
    /// within each install; the list is emptied. `O(1)`.
    pub(super) fn take_changes(&mut self) -> Vec<TexelChange> {
        std::mem::take(&mut self.changes)
    }

    /// The entry of the zoned block `key`. `O(log B)`.
    pub fn block(&self, key: u64) -> Option<&FreeBlock> {
        self.blocks.get(&key)
    }

    /// Every entry, by ascending block key.
    #[cfg(any(test, feature = "test-support"))]
    pub fn blocks(&self) -> &BTreeMap<u64, FreeBlock> {
        &self.blocks
    }

    /// Every zoned block's key and entry, by ascending key. `O(1)` to start.
    pub(super) fn iter(&self) -> impl Iterator<Item = (u64, &FreeBlock)> + '_ {
        self.blocks.iter().map(|(&key, entry)| (key, entry))
    }

    /// [`Self::iter`] with each entry's stamp: the revision ([`Self::revision`]) that last
    /// changed what a reader of the entry finds, the entry itself or whether a free parcel of it
    /// is offered ([`Self::parcel`]). An equal stamp of the same cache means the same answers.
    pub fn iter_stamped(&self) -> impl Iterator<Item = (u64, &FreeBlock, u64)> + '_ {
        debug_assert_eq!(self.blocks.len(), self.stamps.len(), "one stamp an entry");
        (self.iter().zip(self.stamps.values())).map(|((key, entry), &stamp)| (key, entry, stamp))
    }

    /// How many zoned blocks hold an entry. `O(1)`.
    pub(super) fn len(&self) -> usize {
        self.blocks.len()
    }

    /// The revision of the cache: it advances with every update that changed an entry.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The free parcel with key `key`, when exactly one free parcel holds it (section 19.5: a
    /// key held twice is not offered). `O(log P)` for the `P` free parcels held.
    pub fn parcel(&self, key: u64) -> Option<FreeParcelRef<'_>> {
        let mut held = (self.by_key.range((key, 0, 0)..)).take_while(|at| at.0 == key);
        let &(_, block, index) = held.next()?;
        if held.next().is_some() {
            return None;
        }
        let entry = self.blocks.get(&block)?;
        Some(FreeParcelRef {
            block,
            index,
            parcel: &entry.cut.parcels[index as usize],
            land_use: entry.cut.land_use[index as usize],
        })
    }

    pub(super) fn counters(&self) -> FreeCounters {
        self.counters
    }

    /// The kernel's trial of a lot (`docs/parcels.md` section 20.28, rule 6): the entry of the
    /// zoned block `key` cut with the lot `lot` (in the block's frame) built after the built
    /// parcels of `built`, when that cut keeps every free parcel of the entry outside the plot
    /// to the bit and holds the rest `rest` of the plot of the free parcels at the places
    /// `parcels` (ascending: one parcel, or a joined plot of the box split, `PARCEL-77`) in its
    /// new free parcels (`lot::plot_cut_stands`); a rest that goes to the free parcel at the
    /// place `beside` lies there with that parcel's land, which alone may change
    /// (`lot::beside_cut_stands`, `PARCEL-86`). On a joined plot of the box split whose cut
    /// leaves land of the plot in no parcel, the land stays with the building ([`kept_land`],
    /// option T): the entry cut once more with the kept leaf, and the leaf, which is then the
    /// built parcel. Writes
    /// nothing: the caller installs the entry ([`Self::install_entry`]) with the built parcel
    /// recorded. Refused when the trial does not stand, the block has no entry, or the kept
    /// land's tests refuse (the refusal's reason). One cut of the block, two with kept land.
    pub(super) fn trial_lot(
        &self,
        key: u64,
        land: Land<'_>,
        built: &BuiltParcels,
        world: &WorldFrame,
        (lot, parcels, rest, beside): (&[Point], &[u32], &[Point], Option<u32>),
    ) -> Result<LotTrial, Option<KeptRefusal>> {
        let entry = self.blocks.get(&key).ok_or(None)?;
        let block = land.block(key).ok_or(None)?;
        let with = with_built_and(block, built, world, Some(lot));
        let cut = cut_block(&with, &entry.zoning).ok_or(None)?;
        let (before, after) = (entry.free_parcels(), &cut.parcels[..cut.free as usize]);
        let stands = match beside {
            Some(beside) => beside_cut_stands(before, (parcels, beside), after, rest),
            None => plot_cut_stands(before, parcels, after, rest),
        };
        let (cut, kept) = if stands {
            (cut, None)
        } else if parcels.len() > 1 {
            // a joined plot of the box split (a strips' group lies in no tree's leaf): the land its lot's cut leaves in no parcel stays with the building
            let width = (entry.cut.land_use.get(parcels[0] as usize).copied().flatten())
                .map_or(0, |u| Cut::of(u).profile().rect_width);
            let (cut, leaf) = kept_land(&with, &entry.zoning, (before, parcels), (&cut, lot), width)
                .map_err(Some)?;
            (cut, Some(leaf))
        } else {
            return Err(None);
        };
        let keys = (cut.parcels[..cut.free as usize].iter())
            .map(|p| parcel_key_in(block, &p.polygon))
            .collect();
        let entry = FreeBlock {
            origin: block.origin,
            zoning: entry.zoning.clone(),
            cut,
            keys,
            open: is_open(block),
        };
        Ok(LotTrial { entry, kept })
    }

    /// Puts the entry `entry` of the block `key` in place as a cut of `Self::after_built`
    /// would: a lot's trial that stands is the block's cut (no second cut). `O(k log K + t)`.
    pub fn install_entry(&mut self, key: u64, entry: FreeBlock) {
        self.install(vec![(key, Decision::Entry(Box::new(entry)), FreeCounters::default())]);
    }
}

/// What the kernel's trial of a lot gives when it stands ([`FreeParcels::trial_lot`]).
pub(super) struct LotTrial {
    /// The block's entry cut with the built parcel: the block's cut once it is recorded.
    pub(super) entry: FreeBlock,
    /// For a joined plot's kept land (`PARCEL-77`, option T): the built parcel, the cut's leaf
    /// round the lot, in the block's frame; `None` when the built parcel is the lot.
    pub(super) kept: Option<Vec<Point>>,
}

/// Why a joined plot's kept land is refused (`docs/parcels.md` section 20.28, rule 6 as amended
/// by `PARCEL-77`): the landing then takes the whole plot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeptRefusal {
    /// No leaf of the cut's box-split trees that is not free holds the lot.
    NoLeaf,
    /// The leaf round the lot is not one simple ring.
    NotOneRing,
    /// The leaf shares area with another built parcel or taken land of the block.
    OtherBuilt,
    /// A point of the leaf lies a profile's width or more from the lot's outline.
    TooWide,
    /// The block cut with the leaf moves a free parcel outside the plot, or leaves land of the
    /// plot outside the leaf in no free parcel.
    CutMoves,
}

/// Rule 6's kept land (`docs/parcels.md` section 20.28 as amended by `PARCEL-77`, option T): the
/// cut `cut` of the block `with` (its built parcels, the lot `lot` among them) with `zoning`
/// leaves land of the joined plot at the places `plot` (ascending) of the free parcels `before`
/// in no parcel. That land stays with the building: the built parcel is the cut's own leaf
/// round the lot (the least leaf of its box-split trees that is not free and holds the lot's
/// vertices, within the 9 mm a rest is read within: `lot::holds_within_reach`),
/// when that leaf is one ring, shares area with no other built parcel of `with`, and lies
/// nearer than `width` (the profile's) to the lot's outline everywhere; the block cut once more
/// with the leaf in place of the lot stands when every free parcel of `before` outside the plot
/// is a free parcel of it to the bit and its new free parcels hold the plot's land outside the
/// leaf (`lot::kept_rest_in_parcels`). Returns that cut and the leaf, or why not. Bound: the
/// leaves' `O(t n m)` containment tests for `t` tree nodes of `n` vertices and the lot's `m`, the
/// ring test `O(n^2)`, the others' overlap `O(b n k)` on the leaf, the width test `O(n m)` and
/// one cut of the block;
/// only at a landing on a joined plot whose first trial was refused.
pub(crate) fn kept_land(
    with: &RoadBlock,
    zoning: &BlockZoning,
    (before, plot): (&[Parcel], &[u32]),
    (cut, lot): (&FrontageCut, &[Point]),
    width: i64,
) -> Result<(FrontageCut, Vec<Point>), KeptRefusal> {
    use super::super::geom::is_simple;
    use super::super::lot::{
        holds_within_reach, kept_rest_in_parcels, near_outline, plot_kept_outside,
    };
    let leaf = (cut.parts.iter())
        .filter_map(|p| p.tree.as_ref())
        .flat_map(|t| t.tree.iter())
        .filter(|n| n.leaf && !n.free && holds_within_reach(&n.polygon, lot))
        .min_by_key(|n| twice_area(&n.polygon))
        .map(|n| n.polygon.as_slice())
        .ok_or(KeptRefusal::NoLeaf)?;
    if !is_simple(leaf) {
        return Err(KeptRefusal::NotOneRing);
    }
    let at = (with.input.built.iter())
        .position(|b| b.polygon == lot)
        .ok_or(KeptRefusal::NoLeaf)?;
    let others = (with.input.built.iter().enumerate()).filter(|&(i, _)| i != at);
    if others.into_iter().any(|(_, b)| polygons_overlap(&b.polygon, leaf)) {
        return Err(KeptRefusal::OtherBuilt);
    }
    if leaf.iter().any(|&q| !near_outline(lot, q, width)) {
        return Err(KeptRefusal::TooWide);
    }
    let mut again = with.clone();
    again.input.built[at].polygon = leaf.to_vec();
    let second = cut_block(&again, zoning).ok_or(KeptRefusal::CutMoves)?;
    let after = &second.parcels[..second.free as usize];
    let rings: Vec<&[Point]> = plot.iter().map(|&j| before[j as usize].polygon.as_slice()).collect();
    plot_kept_outside(before, plot, after)
        .filter(|&new| kept_rest_in_parcels(&rings, leaf, new))
        .ok_or(KeptRefusal::CutMoves)?;
    Ok((second, leaf.to_vec()))
}

// The entry a block with `zoning` gets: none without a land use, else its cut with the built
// parcels that lie in it and its free parcels' keys.
// `install` counts the cut when it puts the entry in place.
fn made_again(
    block: &RoadBlock,
    zoning: BlockZoning,
    built: &BuiltParcels,
    world: &WorldFrame,
) -> Decision {
    match entry_of(block, zoning, built, world) {
        Some(entry) => Decision::Entry(Box::new(entry)),
        None => Decision::Drop,
    }
}

/// The entry of `block` with `zoning` from nothing: the block with the built parcels of `built`
/// that lie in it ([`with_built`]), cut by [`cut_block`], and its free parcels' keys. `None`
/// when no land use is zoned in it or the split's check refuses it. The cut's cost.
pub(super) fn entry_of(
    block: &RoadBlock,
    zoning: BlockZoning,
    built: &BuiltParcels,
    world: &WorldFrame,
) -> Option<FreeBlock> {
    if !zoning.has_land_use() {
        return None;
    }
    entry_cut(&with_built(block, built, world), zoning)
}

// The entry of the block `with`, its built parcels in it ([`with_built`]), zoned `zoning`: its
// cut and its free parcels' keys. A function of these two alone, which is what lets the test
// builds' check keep an entry it has cut ([`KeptWanted`]). The cut's cost.
fn entry_cut(with: &RoadBlock, zoning: BlockZoning) -> Option<FreeBlock> {
    let cut = cut_block(with, &zoning)?;
    let keys = (cut.parcels[..cut.free as usize].iter())
        .map(|p| parcel_key_in(with, &p.polygon))
        .collect();
    Some(FreeBlock {
        origin: with.origin,
        zoning,
        cut,
        keys,
        open: is_open(with),
    })
}

/// The entry `block` gets from nothing by `lines`: its match, then [`cut_block`] with the built
/// parcels of `built` that lie in it, as every update of the cache makes one. `None` when no
/// land use is zoned in it. A read of nothing but its arguments, so a preview can run it off
/// the core on copies of the lines and of [`BuiltParcels::near`] the block's box; by the cache's
/// rule (it equals cuts from nothing) it is the entry a step writing those lines gives the
/// block. The match's and the cut's cost.
pub fn entry_from_nothing(
    lines: &FrontageLines,
    block: &RoadBlock,
    built: &BuiltParcels,
    world: &WorldFrame,
) -> Option<FreeBlock> {
    let (with, zoning) = cut_inputs(lines, block, built, world)?;
    entry_cut(&with, zoning)
}

// What [`entry_cut`] reads for `block`, from nothing: the block with its built parcels and its
// zoning by `lines`. `None` when no land use is zoned in it. The match's cost and that of
// [`with_built`].
fn cut_inputs(
    lines: &FrontageLines,
    block: &RoadBlock,
    built: &BuiltParcels,
    world: &WorldFrame,
) -> Option<(RoadBlock, BlockZoning)> {
    let normal = Block::new(&block.input).ok()?;
    let zoning = match_block(block, &normal, lines, &mut MatchCounters::default());
    (zoning.has_land_use()).then(|| (with_built(block, built, world), zoning))
}

/// `block` with the built parcels of `built` whose land it shares area with, in its frame, by
/// ascending id (the order of building), then its taken land ([`taken_in_block`]).
/// `O(b (v + n))` for the `b` built parcels whose boxes touch the world cells of the block's box
/// (the built parcels' cell index), each of `v` vertices tested against the outline of `n`,
/// and the cost of [`taken_in_block`].
pub fn with_built(block: &RoadBlock, built: &BuiltParcels, world: &WorldFrame) -> RoadBlock {
    with_built_and(block, built, world, None)
}

// [`with_built`] with the built parcel `next` (in the block's frame) after those of `built`: the
// block as it is cut once `next` is recorded under the next id (a lot's trial, section 20.28
// rule 6). The same cost.
fn with_built_and(
    block: &RoadBlock,
    built: &BuiltParcels,
    world: &WorldFrame,
    next: Option<&[Point]>,
) -> RoadBlock {
    let mut block = block.clone();
    let b = world_bounds(&block.input.outline, block.origin);
    let mut ids = Vec::new();
    built.in_box(world, b, &mut ids);
    let origin = block.origin;
    for id in ids {
        let Some(record) = built.get(id) else {
            continue;
        };
        let polygon: Vec<Point> = (record.polygon.iter())
            .map(|p| [p[0] - origin[0], p[1] - origin[1]])
            .collect();
        if polygons_overlap(&block.input.outline, &polygon) {
            block.input.built.push(BuiltParcel { polygon });
        }
    }
    if let Some(next) = next {
        block.input.built.push(BuiltParcel {
            polygon: next.to_vec(),
        });
    }
    let taken = taken_in_block(&block, built, world, b);
    block.input.built.extend(taken);
    block
}

/// The land other buildings take in `block` (section 19.5, built land with id 0): the taken
/// land of `built` whose boxes touch the world cells of the box `b` (the block's, world
/// millimetres), cut to the block's outline and less the built parcels it already holds
/// (`block.input.built`): one built parcel for each piece, in the overlay's order (ascending by
/// polygon). The owners' polygons are joined first, so taken land of two buildings that
/// overlap gives one piece, and none overlaps a built parcel.
///
/// A piece with a hole (a building's land round a built parcel, which the cells' own overlap
/// test of supports does not refuse when the land is larger than both supports) is left out,
/// since a built parcel is one simple polygon; the block then offers free parcels across that
/// land. `O((n + m + k) log (n + m))` for the outline's `n` and the taken and built polygons'
/// `m` vertices with `k` crossings (two integer overlays), nothing when no taken land touches
/// the block's cells.
pub(super) fn taken_in_block(
    block: &RoadBlock,
    built: &BuiltParcels,
    world: &WorldFrame,
    b: [i64; 4],
) -> Vec<BuiltParcel> {
    use super::super::blocks::overlay::{difference, intersection};
    let mut owners = Vec::new();
    built.taken_in_box(world, b, &mut owners);
    let origin = block.origin;
    let outline = &block.input.outline;
    let clip: Vec<Vec<Point>> = (owners.iter())
        .flat_map(|&owner| built.taken(owner))
        .map(|polygon| (polygon.iter()).map(|p| [p[0] - origin[0], p[1] - origin[1]]).collect())
        .filter(|polygon: &Vec<Point>| polygons_overlap(outline, polygon))
        .collect();
    if clip.is_empty() {
        return Vec::new();
    }
    let Some(shared) = intersection([0, 0], std::slice::from_ref(outline), &clip) else {
        return Vec::new();
    };
    let held: Vec<Vec<Point>> = (block.input.built.iter())
        .map(|p| p.polygon.clone())
        .collect();
    let shapes = if held.is_empty() {
        shared
    } else {
        // each shape's outer ring and its clockwise holes, read by the non-zero rule
        let subject: Vec<Vec<Point>> = (shared.into_iter())
            .flat_map(|shape| std::iter::once(shape.outer).chain(shape.holes))
            .collect();
        difference([0, 0], &subject, &held).unwrap_or_default()
    };
    (shapes.into_iter())
        .filter(|shape| shape.holes.is_empty())
        .map(|shape| BuiltParcel {
            polygon: shape.outer,
        })
        .collect()
}

/// The keys of the painted blocks (those with an entry in `free`) whose land any of the
/// `polygons` in world millimetres shares area with, ascending and each once, into `out`
/// (cleared first): the blocks a building's taken land changes. An unpainted block costs its
/// lookup and no overlap test. `O(p k (log B + v n))` for `p` polygons and the `k` painted
/// blocks whose boxes touch the world cells of each polygon's box.
pub(super) fn painted_blocks_under(
    land: Land<'_>,
    free: &FreeParcels,
    world: &WorldFrame,
    polygons: &[Vec<Point>],
    out: &mut Vec<u64>,
) {
    out.clear();
    if free.blocks.is_empty() {
        // nothing painted anywhere: no lookup
        return;
    }
    let mut keys = Vec::new();
    let mut local = Vec::new();
    for polygon in polygons {
        let b = world_bounds(polygon, [0, 0]);
        let (lo, hi) = (world.cell_of([b[0], b[1]]), world.cell_of([b[2], b[3]]));
        for i in lo.0..=hi.0 {
            for j in lo.1..=hi.1 {
                land.blocks_in_chunk((i, j), &mut keys);
                for &key in &keys {
                    if free.block(key).is_none() {
                        continue;
                    }
                    let Some(block) = land.block(key) else {
                        continue;
                    };
                    local.clear();
                    (local).extend(
                        (polygon.iter()).map(|p| [p[0] - block.origin[0], p[1] - block.origin[1]]),
                    );
                    if polygons_overlap(&block.input.outline, &local) {
                        out.push(key);
                    }
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
}

/// The keys of the blocks of `land` (the book's [`Land`], or the store's every block for a
/// load's check) whose land a polygon in world millimetres shares area with, ascending: the
/// blocks a built parcel lies in. `O(k (log B + v n))` for the `k` blocks whose boxes touch the
/// world cells of the polygon's box.
pub(super) fn blocks_under(
    land: &impl PaintBlocks,
    world: &WorldFrame,
    polygon: &[Point],
    out: &mut Vec<u64>,
) {
    out.clear();
    let b = world_bounds(polygon, [0, 0]);
    let (lo, hi) = (world.cell_of([b[0], b[1]]), world.cell_of([b[2], b[3]]));
    let mut keys = Vec::new();
    for i in lo.0..=hi.0 {
        for j in lo.1..=hi.1 {
            land.blocks_in_chunk((i, j), &mut keys);
            for &key in &keys {
                let Some(block) = land.block(key) else {
                    continue;
                };
                let local: Vec<Point> = (polygon.iter())
                    .map(|p| [p[0] - block.origin[0], p[1] - block.origin[1]])
                    .collect();
                if polygons_overlap(&block.input.outline, &local) {
                    out.push(key);
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
}

// A polygon's bounding box in world millimetres, `[least x, least y, greatest x, greatest y]`,
// its points counted from `origin`.
fn world_bounds(polygon: &[Point], origin: Point) -> [i64; 4] {
    let mut b = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    for p in polygon {
        b[0] = b[0].min(p[0] + origin[0]);
        b[1] = b[1].min(p[1] + origin[1]);
        b[2] = b[2].max(p[0] + origin[0]);
        b[3] = b[3].max(p[1] + origin[1]);
    }
    b
}

/// The plot a building asking `request` takes in the painted block `entry` (key `key`), every
/// parcel of it zoned `land_use` (section 2), or `None` when nothing will do: the picking rule
/// of section 10 ([`pick_plot`]) over the free parcels and the joined plots in which the
/// wanted rectangle fits, the first plot of [`PlotOrder`].
///
/// The cost of [`PlotOrder::new`] and of its first plot.
pub fn plot_for(
    key: u64,
    entry: &FreeBlock,
    request: &PlotRequest,
    land_use: LandUse,
) -> Option<FreePlot> {
    PlotOrder::new(key, entry, request, land_use)
        .next()
        .map(|o| o.plot)
}

/// One plot of a block's order for a request ([`PlotOrder`]) and the free parcel that names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderedPlot {
    /// The plot, as [`plot_for`] gives it when it is the first.
    pub plot: FreePlot,
    /// The place among the block's parcels of the free parcel whose key is the plot's land
    /// (round NP2): the least parcel of the plot that names no plot before it in the order. The
    /// first plot's is its first parcel. `None` when every parcel of the plot names one before
    /// it: such a plot is no land.
    pub name: Option<u32>,
}

// A piece the picking rule weighs: a node of a part's tree, or a parcel or group of the strips.
#[derive(Clone, Copy)]
enum Piece {
    Node { root: u32, node: u32 },
    Strip(StripPlot),
}

/// The plots a building asking `request` may take in the painted block `entry` (key `key`),
/// every parcel zoned `land_use`, in the picking rule's own order (round NP2,
/// `docs/parcels.md` section 10.1): the plot [`pick_plot`] picks, then the one it picks with
/// that taken out, and so on. Taking a piece out changes no order among the others, so this is
/// the order of the rule's ranks: the area, then the hash of the piece's key with the
/// request's, then the list's order, among the pieces of at least 0.8 of the wanted area.
///
/// The pieces are one land use's cut's ([`Cut::of`]). Under the box split they are the free
/// pieces of the trees of that cut's parts whose free parcels are all zoned `land_use`, in the
/// order of the parts and of each tree, in which the rectangle fits by the request's rule
/// (`PlotRequest::rule`, [`rect_fits_node`]); a piece above leaf height that fails the
/// output's exact tests ([`node_is_sound`]) is struck when the rule reaches it and is not
/// given. Under the strips the cut's part (its copy of the block) is given, a parcel not zoned
/// `land_use` (another cut's, a built one) is taken land, and the pieces are
/// [`strip_candidates`].
///
/// Each plot comes with its name ([`OrderedPlot::name`]): what growth offers it as and what a
/// later read of that land finds it by, the same from the same land and request whatever was
/// refused on it.
///
/// [`PlotOrder::new`]: box split `O(t (n s + f n log n))` for the rectangle in each of `t` tree
/// nodes; strips the cost of [`strip_sites`] and [`strip_candidates`] with one copy of the
/// parcel list. Each plot given: `O(c)` for the rule over the `c` pieces left, one
/// [`node_is_sound`] per piece above leaf height reached, one polygon copy and `O(k)` for the
/// name among the `k` plots given before.
pub struct PlotOrder<'a> {
    key: u64,
    entry: &'a FreeBlock,
    request: PlotRequest,
    // the pieces not given yet with what the rule reads of each, in the list's order
    left: Vec<(Candidate, Piece)>,
    // the strips' groups, when the cut is the strips'
    sites: Option<StripSites>,
    // the places that name a plot given before, ascending
    named: Vec<u32>,
}

impl<'a> PlotOrder<'a> {
    /// The order of `request`'s plots in the block `entry` (key `key`) on land zoned
    /// `land_use`; nothing is picked until the first plot is asked for.
    pub fn new(
        key: u64,
        entry: &'a FreeBlock,
        request: &PlotRequest,
        land_use: LandUse,
    ) -> PlotOrder<'a> {
        let cut = &entry.cut;
        let mine = Cut::of(land_use);
        let profile = mine.profile();
        let mut left = Vec::new();
        let mut sites = None;
        if profile.method == SplitMethod::BoxSplit {
            let mut scratch = TreeScratch::default();
            let rect = (request.rect_width, request.rect_depth);
            for (r, root) in cut.parts.iter().enumerate() {
                let Some(split) = root.tree.as_ref().filter(|_| root.cut == mine) else {
                    continue;
                };
                let zoned = zoned_under(split, root.first, &cut.land_use, land_use);
                for (i, node) in split.tree.iter().enumerate() {
                    if zoned[i]
                        && is_free_piece(node)
                        && rect_fits_node(&root.block, node, rect, request.rule, &mut scratch)
                    {
                        let candidate = Candidate {
                            twice_area: twice_area(&node.polygon),
                            key: node.key,
                        };
                        let piece = Piece::Node {
                            root: r as u32,
                            node: i as u32,
                        };
                        left.push((candidate, piece));
                    }
                }
            }
        } else if let Some(root) = cut.parts.iter().find(|p| p.cut == mine) {
            // the strips are given their cut's copy whole: one part
            let parcels = taken_but(cut, land_use);
            let found = strip_sites(
                &root.block,
                &profile,
                &parcels,
                request.rect_width,
                request.rect_depth,
            );
            let mut list = Vec::new();
            strip_candidates(&root.block, &parcels, &found, request, &mut list);
            left.extend(list.into_iter().map(|(c, plot)| (c, Piece::Strip(plot))));
            sites = Some(found);
        }
        PlotOrder {
            key,
            entry,
            request: *request,
            left,
            sites,
            named: Vec::new(),
        }
    }

    // The plot of `piece`, or `None` for a node above leaf height that fails the output's exact
    // tests.
    fn plot_of(&self, piece: Piece) -> Option<FreePlot> {
        let cut = &self.entry.cut;
        let one = |i: u32| FreePlot {
            key: self.entry.keys[i as usize],
            polygon: cut.parcels[i as usize].polygon.clone(),
            parcels: vec![i],
            side: None,
        };
        match piece {
            Piece::Node { root, node: at } => {
                let root = &cut.parts[root as usize];
                let split = root.tree.as_ref().expect("a piece of a tree");
                let node = &split.tree[at as usize];
                if node.height == 0 {
                    return Some(one(root.first + node.parcel.expect("a free leaf that is a parcel")));
                }
                if !node_is_sound(&root.block, node) {
                    return None;
                }
                let mut parcels = parcels_under(split, at, root.first);
                parcels.sort_unstable();
                Some(FreePlot {
                    key: self.entry.parcel_key(self.key, &node.polygon),
                    polygon: node.polygon.clone(),
                    parcels,
                    side: None,
                })
            }
            Piece::Strip(StripPlot::Parcel(i)) => Some(one(i)),
            Piece::Strip(StripPlot::Group(g)) => {
                let group = &self.sites.as_ref()?.groups[g as usize];
                let mut members = group.members().to_vec();
                members.sort_unstable();
                Some(FreePlot {
                    key: self.entry.parcel_key(self.key, &group.polygon),
                    polygon: group.polygon.clone(),
                    parcels: members,
                    side: Some(group.side),
                })
            }
        }
    }
}

impl Iterator for PlotOrder<'_> {
    type Item = OrderedPlot;

    fn next(&mut self) -> Option<OrderedPlot> {
        loop {
            let at = pick_plot(&self.request, self.left.iter().map(|l| l.0))?;
            let (_, piece) = self.left.remove(at);
            let Some(plot) = self.plot_of(piece) else {
                continue;
            };
            let name = (plot.parcels.iter().copied()).find(|p| self.named.binary_search(p).is_err());
            if let Some(name) = name {
                let at = self.named.partition_point(|&p| p < name);
                self.named.insert(at, name);
            }
            return Some(OrderedPlot { plot, name });
        }
    }
}

// The cut's parcels as a request of `land_use` reads them under the strips: a parcel of another
// land use (another cut's, a built one) is taken land for it. One copy of the parcel list.
fn taken_but(cut: &FrontageCut, land_use: LandUse) -> Vec<Parcel> {
    (cut.parcels.iter().zip(&cut.land_use))
        .map(|(p, z)| {
            let mut p = p.clone();
            if *z != Some(land_use) {
                p.kind = ParcelKind::Built;
            }
            p
        })
        .collect()
}

/// One joined plot a zoned block holds for a request, picked or not ([`joined_pieces`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinedPiece {
    /// The plot as [`plot_for`] gives it when the rule picks this piece.
    pub plot: FreePlot,
    /// Whether the wanted rectangle fits the piece by the request's test
    /// ([`PlotRequest::rule`], the placement's fit since round NP2): a tree node's
    /// [`rect_fits_node`] against the block its cut was given; a strips group lists only where
    /// it fits (conditions 4 and 7 of section 10.2).
    pub fits: bool,
    /// Whether a tree node passes the output's exact tests ([`node_is_sound`]), which the rule
    /// asks of the piece it picks; a strips group passed them as a group.
    pub sound: bool,
}

/// Every joined plot the painted block `entry` (key `key`) holds for `request` on land zoned
/// `land_use`, picked or not: what [`plot_for`] chooses among, for the lot query's causes
/// (round NP1). Nothing in the game calls it.
///
/// Under the box split: each free node above leaf height of the trees of the land use's cut
/// whose parcels are all zoned `land_use`, in the order of the parts and of each tree, with
/// whether the rectangle fits it and whether it is sound; a node the rectangle does not fit is
/// listed too, so a join that is never offered shows. Under the strips: every valid group of
/// [`strip_sites`]. The single parcels the rule also weighs are not listed.
///
/// The cost of [`plot_for`], and one [`node_is_sound`] and one polygon copy a node listed.
pub fn joined_pieces(
    key: u64,
    entry: &FreeBlock,
    request: &PlotRequest,
    land_use: LandUse,
) -> Vec<JoinedPiece> {
    let cut = &entry.cut;
    let mine = Cut::of(land_use);
    let profile = mine.profile();
    let mut out = Vec::new();
    if profile.method == SplitMethod::BoxSplit {
        let mut scratch = TreeScratch::default();
        for root in &cut.parts {
            let Some(split) = root.tree.as_ref().filter(|_| root.cut == mine) else {
                continue;
            };
            let zoned = zoned_under(split, root.first, &cut.land_use, land_use);
            for (i, node) in split.tree.iter().enumerate() {
                if !(zoned[i] && node.height > 0 && is_free_piece(node)) {
                    continue;
                }
                let mut parcels = parcels_under(split, i as u32, root.first);
                parcels.sort_unstable();
                let (w, d) = (request.rect_width, request.rect_depth);
                out.push(JoinedPiece {
                    plot: FreePlot {
                        key: entry.parcel_key(key, &node.polygon),
                        polygon: node.polygon.clone(),
                        parcels,
                        side: None,
                    },
                    fits: rect_fits_node(&root.block, node, (w, d), request.rule, &mut scratch),
                    sound: node_is_sound(&root.block, node),
                });
            }
        }
        return out;
    }
    let Some(root) = cut.parts.iter().find(|p| p.cut == mine) else {
        return out;
    };
    let parcels = taken_but(cut, land_use);
    let sites = strip_sites(
        &root.block,
        &profile,
        &parcels,
        request.rect_width,
        request.rect_depth,
    );
    for group in &sites.groups {
        let mut members = group.members().to_vec();
        members.sort_unstable();
        out.push(JoinedPiece {
            plot: FreePlot {
                key: entry.parcel_key(key, &group.polygon),
                polygon: group.polygon.clone(),
                parcels: members,
                side: Some(group.side),
            },
            fits: true,
            sound: true,
        });
    }
    out
}

// For each node of a tree, whether every parcel under it (itself, for a leaf) is zoned `u`.
// Parents come before children, so one pass from the end carries each child's answer up.
// `O(t)`.
fn zoned_under(split: &BoxSplit, first: u32, zoned: &[Option<LandUse>], u: LandUse) -> Vec<bool> {
    let mut ok = vec![true; split.tree.len()];
    for (i, node) in split.tree.iter().enumerate().rev() {
        if let Some(p) = node.parcel {
            ok[i] &= zoned[(first + p) as usize] == Some(u);
        }
        if let Some(parent) = node.parent
            && !ok[i]
        {
            ok[parent as usize] = false;
        }
    }
    ok
}

// The parcels under node `at` of a tree, as places among the cut's parcels. `O(t x depth)`.
fn parcels_under(split: &BoxSplit, at: u32, first: u32) -> Vec<u32> {
    let under = |mut i: u32| loop {
        if i == at {
            return true;
        }
        match split.tree[i as usize].parent {
            Some(parent) => i = parent,
            None => return false,
        }
    };
    (split.tree.iter().enumerate())
        .filter_map(|(i, node)| Some(first + node.parcel.filter(|_| under(i as u32))?))
        .collect()
}

/// What [`check_free`] keeps from one call of a book to the next (`CODE-45`): each zoned block's
/// wanted entry with everything it was cut from, so a block is cut from nothing again only when
/// that changed; and the zoned-land raster those entries give. It is no state of the book: never
/// saved, never compared, and a copy of the book takes a copy that shares the entries.
#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub(super) struct KeptWanted(std::sync::Mutex<Wanted>);

#[cfg(any(test, feature = "test-support"))]
impl Clone for KeptWanted {
    fn clone(&self) -> Self {
        Self(std::sync::Mutex::new(self.lock().clone()))
    }
}

#[cfg(any(test, feature = "test-support"))]
impl KeptWanted {
    // A check that failed took what was kept out first, so a poisoned lock holds nothing stale.
    fn lock(&self) -> std::sync::MutexGuard<'_, Wanted> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Default)]
struct Wanted {
    cuts: BTreeMap<u64, std::sync::Arc<WantedCut>>,
    // the raster written from nothing from `cuts`, equal to the cache's when it was kept
    raster: Option<PaintRaster>,
}

// A wanted entry and the block it was cut from with its built parcels and taken land; the
// zoning is the entry's own. These are all the arguments of `entry_cut`, held in full. (The
// strips' test switch `without_amendment` is set round bare cuts only, never round a book's step.)
#[cfg(any(test, feature = "test-support"))]
struct WantedCut {
    with: RoadBlock,
    entry: FreeBlock,
}

#[cfg(any(test, feature = "test-support"))]
impl WantedCut {
    // The chunks the box of the entry's parcels touches: every texel the entry writes lies in
    // one (a chunk of the raster is a world cell).
    fn chunks(&self, world: &WorldFrame) -> impl Iterator<Item = ChunkKey> + use<> {
        let b = (self.entry.cut.parcels.iter())
            .map(|p| world_bounds(&p.polygon, self.entry.origin))
            .reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
        let cells = b.map(|b| (world.cell_of([b[0], b[1]]), world.cell_of([b[2], b[3]])));
        cells.into_iter().flat_map(|(lo, hi)| {
            (lo.0..=hi.0).flat_map(move |i| (lo.1..=hi.1).map(move |j| (i, j)))
        })
    }
}

// The zoned-land raster of the entries `want`: every chunk that an entry made, changed or gone
// since `kept` touches is written from nothing by all the entries that touch it, in the order of
// the whole raster, by ascending key; the other chunks are `kept`'s. The cost of painting the
// entries that touch those chunks.
#[cfg(any(test, feature = "test-support"))]
fn wanted_raster(
    want: &BTreeMap<u64, std::sync::Arc<WantedCut>>,
    kept: Wanted,
    world: &WorldFrame,
) -> PaintRaster {
    let mut stale: BTreeSet<ChunkKey> = BTreeSet::new();
    for (of, other) in [(&kept.cuts, want), (want, &kept.cuts)] {
        for (key, cut) in of {
            if !other.get(key).is_some_and(|o| std::sync::Arc::ptr_eq(o, cut)) {
                stale.extend(cut.chunks(world));
            }
        }
    }
    let mut raster = kept.raster.unwrap_or_else(|| PaintRaster::new(*world));
    if stale.is_empty() {
        return raster;
    }
    let mut scratch = FreeParcels::new(*world);
    let (mut scan, mut spans, mut written) = (ScanScratch::default(), Vec::new(), Vec::new());
    for cut in want.values() {
        if cut.chunks(world).any(|chunk| stale.contains(&chunk)) {
            scratch.paint(&cut.entry, true, &mut scan, &mut spans, &mut written);
        }
    }
    raster.replace_chunks(&stale, scratch.raster);
    raster
}

/// The cache as it must be from nothing (bars W2-1, F2-2 and F2-4): every block of `blocks`
/// (closed blocks and zoned open blocks from nothing, which the book's land equals) that the
/// land offers, matched by `lines` and
/// cut with its built parcels, against what `free` holds, entry by entry, with the index of free
/// parcel keys; and the zoned-land raster against one written from nothing from those entries.
/// Panics on the first difference. Every block is matched and its built parcels are gathered from
/// nothing on every call; its cut is `kept`'s when it was cut from the same inputs, compared in
/// full. Every entry held is compared with the wanted one on every call, whatever the step
/// touched, and the whole raster with the wanted one, of which the chunks that no changed entry
/// touches are kept. The cost of matching every block, of cutting those whose inputs changed and
/// of painting the chunks they touch.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn check_free(
    free: &FreeParcels,
    blocks: &[&RoadBlock],
    land: Land<'_>,
    lines: &FrontageLines,
    built: &BuiltParcels,
    world: &WorldFrame,
    keep: &KeptWanted,
) {
    let kept = std::mem::take(&mut *keep.lock());
    let mut want: BTreeMap<u64, std::sync::Arc<WantedCut>> = BTreeMap::new();
    for &block in blocks {
        let key = block.input.key;
        if land.block(key).is_none() {
            continue;
        }
        let Some((with, zoning)) = cut_inputs(lines, block, built, world) else {
            continue;
        };
        let same = (kept.cuts.get(&key)).filter(|k| k.with == with && k.entry.zoning == zoning);
        if let Some(cut) = same {
            want.insert(key, cut.clone());
        } else if let Some(entry) = entry_cut(&with, zoning) {
            want.insert(key, std::sync::Arc::new(WantedCut { with, entry }));
        }
    }
    let held: Vec<u64> = free.blocks.keys().copied().collect();
    let wanted: Vec<u64> = want.keys().copied().collect();
    assert_eq!(
        held, wanted,
        "the free-parcel cache against cuts from nothing: zoned blocks"
    );
    for (key, cut) in &want {
        assert!(
            free.blocks[key] == cut.entry,
            "the free-parcel cache against a cut from nothing: block {key:#x}"
        );
    }
    let by_key: BTreeSet<(u64, u64, u32)> = (want.iter())
        .flat_map(|(&block, cut)| {
            (cut.entry.keys.iter().enumerate()).map(move |(i, &k)| (k, block, i as u32))
        })
        .collect();
    assert!(
        free.by_key == by_key,
        "the free-parcel cache: the index of free parcel keys"
    );
    let raster = wanted_raster(&want, kept, world);
    assert!(
        raster == free.raster,
        "the zoned-land raster against one written from nothing"
    );
    *keep.lock() = Wanted {
        cuts: want,
        raster: Some(raster),
    };
}
