// SPDX-License-Identifier: GPL-3.0-or-later

//! The parcels of the land being painted, once the pointer rests (`PARCEL-09` part 2, round X1;
//! `docs/parcels.md` sections 2 and 19.27): the blocks a gesture's preview touches, cut as the
//! commit of the same texels will cut them, drawn in place of the standing outlines of those
//! blocks.
//!
//! **Under the core** ([`RestPlan::of`]) only copies are made: the blocks of the store whose
//! bounding boxes meet the box of the changed texels (every block that holds a changed texel's
//! centre is among them), the raster's chunks under those blocks, the built parcels and taken
//! land of their world cells ([`BuiltParcels::near`], indexed off the core), and, for each render
//! chunk that draws one of them, its standing parcels by block ([`parcels_in_chunk`]). No count,
//! no cut.
//!
//! [`BuiltParcels::near`]: crate::simulation::parcels::book::BuiltParcels::near
//!
//! **Off the core** ([`RestPlan::cut`]) the copy of the raster takes the gesture's changes, the
//! blocks to count again are found as the commit finds them ([`blocks_to_count`] over the copies)
//! and each is cut from nothing ([`entry_from_nothing`]: its count, the majority, the reach rule's
//! cut, each parcel's land use at its rectangle's centre), in parallel. By the cache's rule (its
//! entries equal cuts from nothing, bar W2-1) that is the entry the commit gives each block: a
//! block whose majority stands keeps its polygons and reads its land uses again. Each render chunk
//! that draws a touched block then gets its whole parcel list in [`parcels_in_chunk`]'s order,
//! the touched blocks' parcels in place of their standing ones, so it equals that chunk's list
//! after the commit, polygon for polygon, and its outlines are laid as the standing ones are.

use super::push_free_parcels;
use super::{CHUNK_MM, ChunkParcels, OutlineMesh, OutlinePlan, OutlineStrips, parcels_in_chunk};
use crate::nodes::sim::core::FrameQueries;
use crate::simulation::parcels::blocks::{RoadBlock, WorldFrame};
use crate::simulation::parcels::book::free::entry_from_nothing;
use crate::simulation::parcels::book::{FreeBlock, NearBuilt, ParcelBook};
use crate::simulation::parcels::paint::{
    ChunkKey, PaintBlocks, PaintCounters, PaintRaster, ScanScratch, TEXEL_MM, Texel, TexelChange,
    blocks_to_count,
};
use crate::simulation::parcels::types::Point;
use rayon::prelude::*;
use std::collections::BTreeMap;

/// What a rest preview copies under the core: nothing of it borrows the core or the book, so it
/// is cut and laid after the core is released.
pub(crate) struct RestPlan {
    world: WorldFrame,
    changes: Vec<TexelChange>,
    // the blocks whose boxes meet the changes' box, by key
    blocks: BTreeMap<u64, RoadBlock>,
    // per world cell the changes' box touches, the keys of those blocks there, as the store
    // lists them (ascending)
    cells: Vec<(ChunkKey, Vec<u64>)>,
    // the raster's chunks under those blocks, then the changes written
    raster: PaintRaster,
    // the built parcels and taken land of those blocks' world cells, indexed off the core
    built: NearBuilt,
    // the standing parcels of each render chunk that draws one of those blocks, ascending
    standing: Vec<([i32; 2], ChunkParcels)>,
    // the plan's parts' milliseconds (blocks, raster, built land, standing parcels), for the record
    #[cfg(test)]
    pub(crate) parts_ms: [f64; 4],
}

/// One render chunk's parcels with the touched blocks cut as the commit will cut them.
pub(crate) struct RestChunk {
    /// The render chunk (`x`, `z`, 512 m from the world's centre).
    pub(crate) chunk: [i32; 2],
    /// Its whole parcel list, as [`parcels_in_chunk`] will give it after the commit.
    pub(crate) parcels: ChunkParcels,
}

/// What [`RestPlan::cut`] gives: the render chunks that draw a touched block, ascending, and the
/// count of blocks the changes touch.
pub(crate) struct RestCut {
    /// The chunks to draw in place of the standing ones.
    pub(crate) chunks: Vec<RestChunk>,
    /// Blocks counted again and cut.
    pub(crate) touched: usize,
}

/// The texels at the least and greatest corners of the box holding every change, `None` for no
/// change. `O(c)`; no core needed.
pub(crate) fn texel_box(changes: &[TexelChange]) -> Option<[Texel; 2]> {
    let first = changes.first()?.texel;
    Some(changes.iter().fold([first, first], |[lo, hi], c| {
        let t = c.texel;
        [
            [lo[0].min(t[0]), lo[1].min(t[1])],
            [hi[0].max(t[0]), hi[1].max(t[1])],
        ]
    }))
}

impl RestPlan {
    /// The copies for the rest preview of `changes` (a gesture's whole preview, its box
    /// [`texel_box`]) from an adopted book; `None` when no block's box meets the box. `O(c log B
    /// + k v + r + b + s)` for the `c` world cells of the box, the `k` blocks found with `v`
    /// outline vertices, the `r` painted raster chunks under them (32 KiB each), the `b`
    /// polygons of built parcels and taken land copied and the plans of the `s` render chunks
    /// that draw those blocks ([`parcels_in_chunk`] each); no count, no cut, no height.
    pub(crate) fn of(
        book: &ParcelBook,
        changes: Vec<TexelChange>,
        texels: [Texel; 2],
    ) -> Option<RestPlan> {
        #[cfg(test)]
        let (mut parts_ms, mut clock) = ([0.0; 4], std::time::Instant::now());
        // the milliseconds since the last mark into part `k` (test builds)
        #[cfg(test)]
        let mut mark = |k: usize| {
            parts_ms[k] = clock.elapsed().as_secs_f64() * 1000.0;
            clock = std::time::Instant::now();
        };
        #[cfg(not(test))]
        let mark = |_: usize| {};
        let world = *book.world();
        let raster = book.raster();
        let (lo, hi) = (raster.centre(texels[0]), raster.centre(texels[1]));
        let store = book.store();
        let mut cells = Vec::new();
        let mut blocks = BTreeMap::new();
        let mut keys = Vec::new();
        let (first, last) = (world.cell_of(lo), world.cell_of(hi));
        for i in first.0..=last.0 {
            for j in first.1..=last.1 {
                store.blocks_in_chunk((i, j), &mut keys);
                keys.retain(|&key| {
                    store.block(key).is_some_and(|block| {
                        let b = block_box(block);
                        b[0] <= hi[0] && b[2] >= lo[0] && b[1] <= hi[1] && b[3] >= lo[1]
                    })
                });
                for &key in &keys {
                    if let Some(block) = store.block(key) {
                        blocks.entry(key).or_insert_with(|| block.clone());
                    }
                }
                cells.push(((i, j), keys.clone()));
            }
        }
        let union = (blocks.values()).map(block_box).reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        })?;
        let texel = |p: Point| {
            let axis = |k: usize| (p[k] - world.origin[k]).div_euclid(TEXEL_MM) as i32;
            [axis(0), axis(1)]
        };
        mark(0);
        let window = raster.window(texel([union[0], union[1]]), texel([union[2], union[3]]));
        mark(1);
        let built = book.built().near(&world, union);
        mark(2);
        let mut owners: Vec<[i32; 2]> = blocks.values().map(owner_chunk).collect();
        owners.sort_unstable();
        owners.dedup();
        let standing = (owners.into_iter())
            .map(|chunk| {
                let mut parcels = ChunkParcels::default();
                parcels_in_chunk(book, chunk, &mut parcels);
                (chunk, parcels)
            })
            .collect();
        mark(3);
        Some(RestPlan {
            world,
            changes,
            blocks,
            cells,
            raster: window,
            built,
            standing,
            #[cfg(test)]
            parts_ms,
        })
    }

    /// Off the core: writes the changes into the copy of the raster, finds the blocks to count
    /// again as the commit finds them and cuts each from nothing in parallel on the calling pool
    /// (the shared pool from a thread outside the pools), then makes the parcel list of every
    /// render chunk that draws one of them. `O(c log c)` and [`blocks_to_count`]'s tests for the
    /// `c` changes, a count and a cut per touched block, and `O(P)` for the chunks' points.
    pub(crate) fn cut(&mut self) -> RestCut {
        for change in &self.changes {
            self.raster.set(change.texel, change.new);
        }
        let index = Candidates {
            cells: &self.cells,
            blocks: &self.blocks,
        };
        let mut touched = Vec::new();
        blocks_to_count(
            &self.raster,
            &self.changes,
            &[],
            &index,
            &mut PaintCounters::default(),
            &mut touched,
        );
        let built = std::mem::take(&mut self.built).index(&self.world);
        let (raster, built, world, blocks) = (&self.raster, &built, &self.world, &self.blocks);
        let entries: BTreeMap<u64, Option<FreeBlock>> = crate::thread_pools::install(|| {
            (touched.par_iter())
                .map_init(ScanScratch::default, |scratch, &key| {
                    let entry = (blocks.get(&key))
                        .and_then(|block| entry_from_nothing(raster, block, built, world, scratch));
                    (key, entry)
                })
                .collect()
        });
        let mut chunks = Vec::new();
        for (chunk, standing) in &self.standing {
            let mine: Vec<u64> = (entries.keys().copied())
                .filter(|key| blocks.get(key).is_some_and(|b| owner_chunk(b) == *chunk))
                .collect();
            if mine.is_empty() {
                continue;
            }
            chunks.push(RestChunk {
                chunk: *chunk,
                parcels: merged(standing, &mine, &entries, blocks),
            });
        }
        RestCut {
            chunks,
            touched: touched.len(),
        }
    }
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
// when the block is no longer painted), the others as they stand; then its built parcels.
// `O(P + k log k)`.
fn merged(
    standing: &ChunkParcels,
    mine: &[u64],
    entries: &BTreeMap<u64, Option<FreeBlock>>,
    blocks: &BTreeMap<u64, RoadBlock>,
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
                out.blocks.push((key, out.starts.len() as u32));
                push_free_parcels(&mut out, block.origin, entry);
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
    out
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

// A block's bounding box in world millimetres, `[least x, least z, greatest x, greatest z]`.
fn block_box(block: &RoadBlock) -> [i64; 4] {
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

// The store's blocks as the plan copied them: per world cell of the changes' box the blocks whose
// boxes meet that box. A block that holds a changed texel's centre is among them, so the blocks
// to count again are the store's.
struct Candidates<'a> {
    cells: &'a [(ChunkKey, Vec<u64>)],
    blocks: &'a BTreeMap<u64, RoadBlock>,
}

impl PaintBlocks for Candidates<'_> {
    fn blocks_in_chunk(&self, chunk: ChunkKey, out: &mut Vec<u64>) {
        out.clear();
        if let Ok(at) = self.cells.binary_search_by_key(&chunk, |(cell, _)| *cell) {
            out.extend_from_slice(&self.cells[at].1);
        }
    }

    fn block(&self, key: u64) -> Option<&RoadBlock> {
        self.blocks.get(&key)
    }
}

#[cfg(test)]
mod tests;
