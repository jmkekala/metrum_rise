// SPDX-License-Identifier: GPL-3.0-or-later

//! The free parcels of the painted blocks (`docs/parcels.md` section 19.4): a cache of the
//! paint's cut, kept per block key beside the block store.
//!
//! An entry is kept for every block whose paint holds a land use (a painted block): its paint
//! counts, its cut ([`PaintedCut`]: the majority's land use, the free parcels and then the
//! built ones, each parcel's land use and building-rectangle centre, the blocks the split was
//! given with the box split's trees), and each free parcel's key (section 19.5). An unpainted
//! block has no entry and nothing is cut for it.
//!
//! **When an entry is made again.** After a road edit, every key the store reports changed
//! ([`BlockStore::changed_keys`]) is counted and cut again, or dropped. After a paint gesture,
//! every block whose outline holds a changed texel is counted again ([`blocks_to_count`]): one
//! whose majority stands has its parcels' land uses read again at their rectangles' centres,
//! one whose majority changed, or that became painted, is cut again, one with no land use left
//! is dropped. After a built parcel is added or released, the painted blocks it lies in are cut
//! again. So the cache always equals [`cut_painted`] on every painted block of the store, with
//! the built parcels that lie in it.
//!
//! **Cost.** An update counts and cuts only the blocks named: the store's changed keys, the
//! blocks a gesture's changes touch (section 2's bound), the blocks a built parcel lies in.
//! The cuts run in parallel in the extension's shared pool (or the caller's own pool when the
//! caller is a pool's worker) and are installed in ascending key order, so the result does not
//! depend on the worker count. A block whose world cells hold no paint is not scanned: its
//! counts are zero for `O(cells)` lookups. Nothing is called on an idle frame.

use super::super::blocks::{BlockStore, RoadBlock, WorldFrame};
use super::super::box_split::BoxSplit;
use super::super::geom::{polygons_overlap, twice_area};
use super::super::hash::{Fnv1a, mix};
use super::super::joined::sites::{StripPlot, pick_strip_plot, strip_sites};
use super::super::joined::tree::{TreeScratch, is_free_piece, node_is_sound, rect_fits_node};
use super::super::joined::{Candidate, PlotRequest, pick_plot};
use super::super::land_use::LandUse;
use super::super::paint::{
    PaintCounters, PaintCounts, PaintRaster, PaintedCut, ScanScratch, TexelChange, blocks_to_count,
    count_block, cut_painted, reread_zoned,
};
use super::super::types::{BuiltParcel, Parcel, ParcelKind, Point};
use crate::simulation::buildings::allocator::LandId;
use super::built::BuiltParcels;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

/// The key of a free parcel, or of a joined plot, of polygon `polygon` (in its block's frame)
/// in the block `block_key` (section 19.5): [`LandId::FREE_BIT`], the top bit that is
/// `LandId`'s range of free parcels, and 63 bits of
/// `mix(block key ^ geometry hash of the polygon)`. The geometry hash is FNV-1a over the
/// vertices written as the geometry hash of section 13 writes them (`x,y;` each, in order). A
/// function of the block's key and the parcel's polygon only, so a loaded game gives the same
/// keys. `O(n)` for `n` vertices, no allocation.
pub fn free_parcel_key(block_key: u64, polygon: &[Point]) -> u64 {
    let mut h = Fnv1a::new();
    for q in polygon {
        // writing into the hash cannot fail
        let _ = write!(h, "{},{};", q[0], q[1]);
    }
    LandId::FREE_BIT | (mix(block_key ^ h.finish()) & !LandId::FREE_BIT)
}

/// One painted block's entry: what [`cut_painted`] gives for it, with its paint counts and its
/// free parcels' keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FreeBlock {
    /// The block's paint, counted.
    pub counts: PaintCounts,
    /// The cut by the profile of the majority's land use, with the built parcels that lie in
    /// the block.
    pub cut: PaintedCut,
    /// For each free parcel of the cut (the first [`PaintedCut::free`] parcels), its key
    /// ([`free_parcel_key`]).
    pub keys: Vec<u64>,
}

impl FreeBlock {
    /// The free parcels, in the cut's order.
    pub fn free_parcels(&self) -> &[Parcel] {
        &self.cut.parcels[..self.cut.free as usize]
    }
}

/// A free parcel found by its key.
#[derive(Clone, Copy, Debug)]
pub struct FreeParcelRef<'a> {
    /// The key of the block it lies in.
    pub block: u64,
    /// Its place among the block's parcels ([`PaintedCut::parcels`]).
    pub index: u32,
    /// The parcel, in the block's frame.
    pub parcel: &'a Parcel,
    /// The land use painted at its building rectangle's centre, or `None`: not zoned.
    pub land_use: Option<LandUse>,
}

/// The plot a request takes in a painted block: one free parcel, or a joined plot of several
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

/// What the cache did, counted: the proof that its cost follows the edit (bar W2-2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FreeCounters {
    /// The paint's own counters over every count and every search for blocks to count.
    pub paint: PaintCounters,
    /// Blocks looked at whose world cells hold no paint: counted as zero without a scan.
    pub blocks_unpainted: u64,
    /// Blocks cut.
    pub cuts: u64,
    /// Blocks whose parcels' land uses were read again, their cut kept.
    pub rereads: u64,
    /// Entries dropped: the block is gone, holds no land use, or its key became held twice.
    pub dropped: u64,
}

// What one block's count decided.
enum Decision {
    // no land use painted, or the block is not offered: no entry
    Drop,
    // the majority stands: the counts and the land uses read again
    Reread(PaintCounts),
    // made again
    Entry(Box<FreeBlock>),
}

/// The cache: per painted block its entry, and every free parcel by key.
#[derive(Clone, Debug, Default)]
pub(super) struct FreeParcels {
    blocks: BTreeMap<u64, FreeBlock>,
    // every free parcel by its key: (key, block key, place among the block's parcels)
    by_key: BTreeSet<(u64, u64, u32)>,
    counters: FreeCounters,
    // Advances with every install that changed an entry (made, dropped or read again): what a
    // reader of the free parcels compares to learn that nothing changed (round G2's owners of
    // supply's rows).
    revision: u64,
    // the keys of the blocks cut, in the order of the updates (test builds)
    #[cfg(test)]
    pub(super) cut_log: Vec<u64>,
}

impl FreeParcels {
    /// Counts and cuts again every block the store's last update reports changed, and drops the
    /// entries of the gone ones (section 19.3, a road commit's step 4). Call right after
    /// [`BlockStore::update`] did work. `O(c log B)` for the `c` changed keys, the count of each
    /// that lies on paint and the cut of each painted one, in parallel.
    pub(super) fn after_roads(
        &mut self,
        store: &BlockStore,
        raster: &PaintRaster,
        built: &BuiltParcels,
        world: &WorldFrame,
    ) {
        self.recount(store.changed_keys(), store, raster, built, world);
    }

    /// Counts and cuts every block among `keys` from nothing: a load's free parcels, after its
    /// paint, built parcels and taken land are in place (section 19.3, "a load"), `keys` the
    /// blocks whose boxes touch a painted chunk. As [`Self::after_roads`] for those keys.
    pub(super) fn after_load(
        &mut self,
        keys: &[u64],
        store: &BlockStore,
        raster: &PaintRaster,
        built: &BuiltParcels,
        world: &WorldFrame,
    ) {
        self.recount(keys, store, raster, built, world);
    }

    // Counts every block of `keys` and cuts the painted ones; a key the store no longer offers
    // drops its entry. In parallel; installed in ascending key order.
    fn recount(
        &mut self,
        keys: &[u64],
        store: &BlockStore,
        raster: &PaintRaster,
        built: &BuiltParcels,
        world: &WorldFrame,
    ) {
        if keys.is_empty() {
            return;
        }
        let made: Vec<(u64, Decision, FreeCounters)> = crate::thread_pools::install(|| {
            keys.par_iter()
                .map_init(ScanScratch::default, |scratch, &key| {
                    let mut counters = FreeCounters::default();
                    let decision = match store.block(key) {
                        Some(block) => {
                            let counts = counted(raster, block, scratch, &mut counters);
                            made_again(raster, block, counts, built, world)
                        }
                        None => Decision::Drop,
                    };
                    (key, decision, counters)
                })
                .collect()
        });
        self.install(made, raster);
    }

    /// Counts again the blocks a gesture's `changes` touch (section 19.3, a paint gesture's
    /// step 2): one whose majority stands keeps its cut and reads its parcels' land uses again,
    /// one whose majority changed or that became painted is cut again, one with no land use left
    /// is dropped. The bound of [`blocks_to_count`], the count of each block found, `O(k)` for
    /// the `k` parcels of each block read again and the cut of each block cut, in parallel.
    pub(super) fn after_paint(
        &mut self,
        changes: &[TexelChange],
        store: &BlockStore,
        raster: &PaintRaster,
        built: &BuiltParcels,
        world: &WorldFrame,
    ) {
        let mut keys = Vec::new();
        blocks_to_count(
            raster,
            changes,
            &[],
            store,
            &mut self.counters.paint,
            &mut keys,
        );
        if keys.is_empty() {
            return;
        }
        let entries = &self.blocks;
        let made: Vec<(u64, Decision, FreeCounters)> = crate::thread_pools::install(|| {
            keys.par_iter()
                .map_init(ScanScratch::default, |scratch, &key| {
                    let mut counters = FreeCounters::default();
                    // every key found is held by one block of the store (`PaintBlocks`)
                    let decision = match store.block(key) {
                        Some(block) => {
                            let counts = counted(raster, block, scratch, &mut counters);
                            let stands = counts.majority().is_some_and(|u| {
                                entries.get(&key).is_some_and(|e| e.cut.land_use == u)
                            });
                            if stands {
                                Decision::Reread(counts)
                            } else {
                                made_again(raster, block, counts, built, world)
                            }
                        }
                        None => Decision::Drop,
                    };
                    (key, decision, counters)
                })
                .collect()
        });
        self.install(made, raster);
    }

    /// Cuts again the painted blocks among `keys`, with their counts as they stand: the blocks a
    /// built parcel was added to or released from (section 19.3). The cut of each, in parallel.
    pub(super) fn after_built(
        &mut self,
        keys: &[u64],
        store: &BlockStore,
        raster: &PaintRaster,
        built: &BuiltParcels,
        world: &WorldFrame,
    ) {
        let entries = &self.blocks;
        let work: Vec<(u64, &RoadBlock, PaintCounts)> = (keys.iter())
            .filter_map(|&key| Some((key, store.block(key)?, entries.get(&key)?.counts)))
            .collect();
        if work.is_empty() {
            return;
        }
        let made: Vec<(u64, Decision, FreeCounters)> = crate::thread_pools::install(|| {
            work.into_par_iter()
                .map(|(key, block, counts)| {
                    let decision = made_again(raster, block, counts, built, world);
                    (key, decision, FreeCounters::default())
                })
                .collect()
        });
        self.install(made, raster);
    }

    // Puts the decisions in place, in ascending key order. `O(d log B + k log K)` for `d`
    // decisions and the `k` parcels of the entries dropped and made, against `K` keys held.
    fn install(&mut self, mut made: Vec<(u64, Decision, FreeCounters)>, raster: &PaintRaster) {
        made.sort_unstable_by_key(|m| m.0);
        if !made.is_empty() {
            self.revision += 1;
        }
        for (key, decision, counters) in made {
            self.add_counters(&counters);
            match decision {
                Decision::Drop => {
                    if let Some(old) = self.blocks.remove(&key) {
                        self.unindex(key, &old);
                        self.counters.dropped += 1;
                    }
                }
                Decision::Reread(counts) => {
                    if let Some(entry) = self.blocks.get_mut(&key) {
                        entry.counts = counts;
                        reread_zoned(raster, &mut entry.cut);
                        self.counters.rereads += 1;
                    }
                }
                Decision::Entry(entry) => {
                    if let Some(old) = self.blocks.remove(&key) {
                        self.unindex(key, &old);
                    }
                    for (index, &free) in entry.keys.iter().enumerate() {
                        self.by_key.insert((free, key, index as u32));
                    }
                    self.counters.cuts += 1;
                    #[cfg(test)]
                    self.cut_log.push(key);
                    self.blocks.insert(key, *entry);
                }
            }
        }
    }

    fn unindex(&mut self, key: u64, old: &FreeBlock) {
        for (index, &free) in old.keys.iter().enumerate() {
            self.by_key.remove(&(free, key, index as u32));
        }
    }

    fn add_counters(&mut self, c: &FreeCounters) {
        let (p, q) = (&mut self.counters.paint, &c.paint);
        p.blocks_counted += q.blocks_counted;
        p.texels_counted += q.texels_counted;
        p.blocks_looked_at += q.blocks_looked_at;
        p.texels_tested += q.texels_tested;
        self.counters.blocks_unpainted += c.blocks_unpainted;
        self.counters.cuts += c.cuts;
        self.counters.rereads += c.rereads;
        self.counters.dropped += c.dropped;
    }

    /// The entry of the painted block `key`. `O(log B)`.
    pub(super) fn block(&self, key: u64) -> Option<&FreeBlock> {
        self.blocks.get(&key)
    }

    /// Every entry, by ascending block key.
    #[cfg(test)]
    pub(super) fn blocks(&self) -> &BTreeMap<u64, FreeBlock> {
        &self.blocks
    }

    /// Every painted block's key and entry, by ascending key. `O(1)` to start.
    pub(super) fn iter(&self) -> impl Iterator<Item = (u64, &FreeBlock)> + '_ {
        self.blocks.iter().map(|(&key, entry)| (key, entry))
    }

    /// How many painted blocks hold an entry. `O(1)`.
    pub(super) fn len(&self) -> usize {
        self.blocks.len()
    }

    /// The revision of the cache: it advances with every update that changed an entry.
    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    /// The free parcel with key `key`, when exactly one free parcel holds it (section 19.5: a
    /// key held twice is not offered). `O(log P)` for the `P` free parcels held.
    pub(super) fn parcel(&self, key: u64) -> Option<FreeParcelRef<'_>> {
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
            land_use: entry.cut.zoned[index as usize],
        })
    }

    pub(super) fn counters(&self) -> FreeCounters {
        self.counters
    }
}

// The counts of `block`: zero without a scan when none of the world cells its bounding box
// touches holds paint. `O(cells)` then; else `count_block`'s cost.
fn counted(
    raster: &PaintRaster,
    block: &RoadBlock,
    scratch: &mut ScanScratch,
    counters: &mut FreeCounters,
) -> PaintCounts {
    let world = raster.world();
    let b = world_bounds(&block.input.outline, block.origin);
    let (lo, hi) = (world.cell_of([b[0], b[1]]), world.cell_of([b[2], b[3]]));
    let painted = (lo.0..=hi.0).any(|i| (lo.1..=hi.1).any(|j| raster.painted_in((i, j)) > 0));
    if !painted {
        counters.blocks_unpainted += 1;
        return PaintCounts::default();
    }
    count_block(raster, block, scratch, &mut counters.paint)
}

// The entry a block with `counts` gets: none without a land use, else its cut with the built
// parcels that lie in it and its free parcels' keys.
// `install` counts the cut when it puts the entry in place.
fn made_again(
    raster: &PaintRaster,
    block: &RoadBlock,
    counts: PaintCounts,
    built: &BuiltParcels,
    world: &WorldFrame,
) -> Decision {
    match entry_of(raster, block, counts, built, world) {
        Some(entry) => Decision::Entry(Box::new(entry)),
        None => Decision::Drop,
    }
}

/// The entry of `block` with `counts` from nothing: the block with the built parcels of `built`
/// that lie in it ([`with_built`]), cut by [`cut_painted`], and its free parcels' keys. `None`
/// when no land use is painted in it. The cut's cost.
pub(super) fn entry_of(
    raster: &PaintRaster,
    block: &RoadBlock,
    counts: PaintCounts,
    built: &BuiltParcels,
    world: &WorldFrame,
) -> Option<FreeBlock> {
    counts.majority()?;
    let block = with_built(block, built, world);
    let cut = cut_painted(raster, &block, &counts)?;
    let keys = (cut.parcels[..cut.free as usize].iter())
        .map(|p| free_parcel_key(block.input.key, &p.polygon))
        .collect();
    Some(FreeBlock { counts, cut, keys })
}

/// The entry `block` gets from nothing on `raster`: its count, then [`cut_painted`] with the
/// built parcels of `built` that lie in it, as every update of the cache makes one. `None` when no
/// land use is painted in it. A read of nothing but its arguments, so the paint tool's preview
/// runs it off the core on a copy of the raster with a gesture's changes written and on
/// [`BuiltParcels::near`] the block's box (`docs/parcels.md` section 2); by the cache's rule
/// (it equals cuts from nothing, bar W2-1) it is the entry the gesture's commit gives the block.
/// The count's and the cut's cost.
pub fn entry_from_nothing(
    raster: &PaintRaster,
    block: &RoadBlock,
    built: &BuiltParcels,
    world: &WorldFrame,
    scratch: &mut ScanScratch,
) -> Option<FreeBlock> {
    let counts = counted(raster, block, scratch, &mut FreeCounters::default());
    entry_of(raster, block, counts, built, world)
}

/// `block` with the built parcels of `built` whose land it shares area with, in its frame, by
/// ascending id (the order of building), then its taken land ([`taken_in_block`]).
/// `O(b (v + n))` for the `b` built parcels whose boxes touch the world cells of the block's box
/// (the built parcels' cell index), each of `v` vertices tested against the outline of `n`,
/// and the cost of [`taken_in_block`].
pub(super) fn with_built(block: &RoadBlock, built: &BuiltParcels, world: &WorldFrame) -> RoadBlock {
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
    store: &BlockStore,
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
                store.blocks_in_chunk((i, j), &mut keys);
                for &key in &keys {
                    if free.block(key).is_none() {
                        continue;
                    }
                    let Some(block) = store.block(key) else {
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

/// The keys of the blocks of `store` whose land a polygon in world millimetres shares area
/// with, ascending: the blocks a built parcel lies in. `O(k (log B + v n))` for the `k` blocks
/// whose boxes touch the world cells of the polygon's box.
pub(super) fn blocks_under(
    store: &BlockStore,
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
            store.blocks_in_chunk((i, j), &mut keys);
            for &key in &keys {
                let Some(block) = store.block(key) else {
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
/// wanted rectangle fits.
///
/// Under the box split the candidates are the free pieces of every root's tree whose free
/// parcels under them are all zoned `land_use`, in the order of the roots and of each tree; the
/// picked piece above leaf height must pass the output's exact tests ([`node_is_sound`]), or it
/// is struck and the rule picks again ([`pick_node`](super::super::pick_node) on one root).
/// Under the strips a parcel not zoned `land_use` is passed to [`strip_sites`] and
/// [`pick_strip_plot`] as taken land, so no group holds it.
///
/// Box split: `O(t (n s + f n log n))` for the rectangle in each of `t` tree nodes and one
/// [`node_is_sound`] per pick tried. Strips: the cost of [`strip_sites`] and
/// [`pick_strip_plot`] with one copy of the parcel list.
pub fn plot_for(
    key: u64,
    entry: &FreeBlock,
    request: &PlotRequest,
    land_use: LandUse,
) -> Option<FreePlot> {
    let cut = &entry.cut;
    if cut.roots.iter().any(|root| root.tree.is_some()) {
        return box_plot(key, entry, request, land_use);
    }
    let root = cut.roots.first()?;
    let profile = cut.land_use.profile_in_force();
    // a parcel of another land use is taken land for this request
    let parcels: Vec<Parcel> = (cut.parcels.iter().zip(&cut.zoned))
        .map(|(p, z)| {
            let mut p = p.clone();
            if *z != Some(land_use) {
                p.kind = ParcelKind::Built;
            }
            p
        })
        .collect();
    let sites = strip_sites(
        &root.block,
        &profile,
        &parcels,
        request.rect_width,
        request.rect_depth,
    );
    match pick_strip_plot(&root.block, &parcels, &sites, request)? {
        StripPlot::Parcel(i) => Some(FreePlot {
            key: entry.keys[i as usize],
            polygon: cut.parcels[i as usize].polygon.clone(),
            parcels: vec![i],
            side: None,
        }),
        StripPlot::Group(g) => {
            let group = &sites.groups[g as usize];
            let mut members = group.members().to_vec();
            members.sort_unstable();
            Some(FreePlot {
                key: free_parcel_key(key, &group.polygon),
                polygon: group.polygon.clone(),
                parcels: members,
                side: Some(group.side),
            })
        }
    }
}

// The box split's pick over the trees of every root (see `plot_for`).
fn box_plot(
    key: u64,
    entry: &FreeBlock,
    request: &PlotRequest,
    land_use: LandUse,
) -> Option<FreePlot> {
    let cut = &entry.cut;
    let mut scratch = TreeScratch::default();
    // (root, node) of every piece the request may take
    let mut pieces: Vec<(u32, u32)> = Vec::new();
    for (r, root) in cut.roots.iter().enumerate() {
        let Some(split) = &root.tree else {
            continue;
        };
        let zoned = zoned_under(split, root.first, &cut.zoned, land_use);
        for (i, node) in split.tree.iter().enumerate() {
            if zoned[i]
                && is_free_piece(node)
                && rect_fits_node(
                    &root.block,
                    node,
                    request.rect_width,
                    request.rect_depth,
                    &mut scratch,
                )
            {
                pieces.push((r as u32, i as u32));
            }
        }
    }
    let node_of = |&(r, i): &(u32, u32)| {
        let root = &cut.roots[r as usize];
        let split = root.tree.as_ref().expect("a piece of a tree");
        (root, split, &split.tree[i as usize])
    };
    loop {
        let candidates = pieces.iter().map(|at| {
            let (_, _, node) = node_of(at);
            Candidate {
                twice_area: twice_area(&node.polygon),
                key: node.key,
            }
        });
        let at = pick_plot(request, candidates)?;
        let (root, split, node) = node_of(&pieces[at]);
        if node.height > 0 && !node_is_sound(&root.block, node) {
            pieces.remove(at);
            continue;
        }
        if node.height == 0 {
            let i = root.first + node.parcel.expect("a free leaf that is a parcel");
            return Some(FreePlot {
                key: entry.keys[i as usize],
                polygon: cut.parcels[i as usize].polygon.clone(),
                parcels: vec![i],
                side: None,
            });
        }
        let mut parcels = parcels_under(split, pieces[at].1, root.first);
        parcels.sort_unstable();
        return Some(FreePlot {
            key: free_parcel_key(key, &node.polygon),
            polygon: node.polygon.clone(),
            parcels,
            side: None,
        });
    }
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

/// The cache as it must be from nothing (bar W2-1): every block of `blocks` (blocks from
/// nothing, which the store equals) that the store offers, counted and cut with its built
/// parcels, against what `free` holds, entry by entry, with the index of free parcel keys.
/// Panics on the first difference. The cost of counting and cutting every painted block.
#[cfg(test)]
pub(super) fn check_free(
    free: &FreeParcels,
    blocks: &super::super::blocks::RoadBlocks,
    store: &BlockStore,
    raster: &PaintRaster,
    built: &BuiltParcels,
    world: &WorldFrame,
) {
    let mut want: BTreeMap<u64, FreeBlock> = BTreeMap::new();
    let (mut scratch, mut counters) = (ScanScratch::default(), FreeCounters::default());
    for block in &blocks.blocks {
        let key = block.input.key;
        if store.block(key).is_none() {
            continue;
        }
        let counts = counted(raster, block, &mut scratch, &mut counters);
        if let Some(entry) = entry_of(raster, block, counts, built, world) {
            want.insert(key, entry);
        }
    }
    let held: Vec<u64> = free.blocks.keys().copied().collect();
    let wanted: Vec<u64> = want.keys().copied().collect();
    assert_eq!(
        held, wanted,
        "the free-parcel cache against cuts from nothing: painted blocks"
    );
    for (key, entry) in &want {
        assert!(
            free.blocks[key] == *entry,
            "the free-parcel cache against a cut from nothing: block {key:#x}"
        );
    }
    let by_key: BTreeSet<(u64, u64, u32)> = (want.iter())
        .flat_map(|(&block, e)| {
            (e.keys.iter().enumerate()).map(move |(i, &k)| (k, block, i as u32))
        })
        .collect();
    assert!(
        free.by_key == by_key,
        "the free-parcel cache: the index of free parcel keys"
    );
}
