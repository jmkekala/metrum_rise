// SPDX-License-Identifier: GPL-3.0-or-later

//! The land the book cuts (`docs/parcels.md` section 20.32, "As built: round U2b"): the store's
//! closed blocks and the zoned blocks of open land the book keeps itself ([`OpenBlocks`], made
//! by the window rule round every edit, `BlockStore::zoned_window`). The store's blocks of large
//! land are never cut: they serve the zoning tool's curb until round U3.
//!
//! [`Land`] answers the three questions every reader of parcels asks, closed and open alike:
//! the block of an entry's key ([`Land::block`]), the blocks listed in a world cell
//! ([`Land::blocks_in_chunk`], what [`Land::block_at`] and [`Land::entries_meeting`] read). No
//! new spatial structure: the store's chunk index for closed blocks, the open entries' cell list
//! (the form of the lines' cell list) for open ones.

use super::super::blocks::{
    BlockLand, BlockStore, OpenBlocks, RoadBlock, WorldFrame, ZonedEdit, ZonedWindow,
};
use super::super::frontage::FrontageLines;
use super::super::paint::{ChunkKey, PaintBlocks, holds};
use super::super::types::Point;
use super::built::BuiltParcels;

/// The blocks that can hold parcels: the store's closed blocks and the book's zoned blocks of
/// open land. `Copy`; two references.
#[derive(Clone, Copy)]
pub struct Land<'a> {
    store: &'a BlockStore,
    open: &'a OpenBlocks,
}

impl<'a> Land<'a> {
    /// The land of `store`'s closed blocks and `open`'s zoned blocks.
    pub fn new(store: &'a BlockStore, open: &'a OpenBlocks) -> Land<'a> {
        Land { store, open }
    }

    /// The block of key `key`: the zoned block of open land of that key, else the store's
    /// closed block that alone holds it. A key of the store's large land is no block here.
    /// `O(log B)`.
    pub fn block(&self, key: u64) -> Option<&'a RoadBlock> {
        match self.open.get(key) {
            Some(entry) => Some(&entry.block),
            None => (self.store.block(key)).filter(|b| b.land == BlockLand::Closed),
        }
    }

    /// Puts into `out` (cleared first) the keys of the blocks listed in world cell `chunk`,
    /// ascending and each once: the store's closed blocks whose outlines' boxes touch it and
    /// the open entries whose listed boxes (their zonings') touch it. `O(k log B)` for the `k`
    /// keys listed; no allocation once `out` has grown.
    pub fn blocks_in_chunk(&self, chunk: ChunkKey, out: &mut Vec<u64>) {
        self.store.blocks_in_chunk(chunk, out);
        let store = self.store;
        out.retain(|&key| store.block(key).is_some_and(|b| b.land == BlockLand::Closed));
        let closed = out.len();
        self.open.push_blocks_in_cell(chunk, out);
        if closed > 0 && out.len() > closed {
            out.sort_unstable();
            out.dedup();
        }
    }

    /// The block that can hold parcels at the world point `at`: among the blocks listed in its
    /// cell, the first by ascending key whose outline holds it (`paint::holds`). `O(k (log B +
    /// n))` for the `k` listed and their `n` outline vertices.
    pub fn block_at(&self, world: &WorldFrame, at: Point) -> Option<(u64, &'a RoadBlock)> {
        let mut keys = Vec::new();
        self.blocks_in_chunk(world.cell_of(at), &mut keys);
        keys.into_iter().find_map(|key| {
            let block = self.block(key)?;
            let local = [at[0] - block.origin[0], at[1] - block.origin[1]];
            holds(&block.input.outline, local).then_some((key, block))
        })
    }

    /// The keys of the blocks whose outlines' boxes meet the box `b` (world millimetres),
    /// closed and open, ascending and each once. `O(c k log B + k n)` for the `c` cells of the
    /// box, the `k` blocks listed there and their `n` outline vertices.
    pub fn entries_meeting(&self, world: &WorldFrame, b: [i64; 4]) -> Vec<u64> {
        let (lo, hi) = (world.cell_of([b[0], b[1]]), world.cell_of([b[2], b[3]]));
        let (mut keys, mut cell) = (Vec::new(), Vec::new());
        for i in lo.0..=hi.0 {
            for j in lo.1..=hi.1 {
                self.blocks_in_chunk((i, j), &mut cell);
                keys.extend_from_slice(&cell);
            }
        }
        keys.sort_unstable();
        keys.dedup();
        keys.retain(|&key| {
            self.block(key).is_some_and(|block| {
                let c = outline_box(block);
                c[0] <= b[2] && b[0] <= c[2] && c[1] <= b[3] && b[1] <= c[3]
            })
        });
        keys
    }

    /// The store.
    pub fn store(&self) -> &'a BlockStore {
        self.store
    }

    /// The zoned blocks of open land.
    pub fn open(&self) -> &'a OpenBlocks {
        self.open
    }
}

impl PaintBlocks for Land<'_> {
    fn blocks_in_chunk(&self, chunk: ChunkKey, out: &mut Vec<u64>) {
        Land::blocks_in_chunk(self, chunk, out);
    }

    fn block(&self, key: u64) -> Option<&RoadBlock> {
        Land::block(self, key)
    }
}

/// A block's outline box in world millimetres. `O(n)`.
pub(crate) fn outline_box(block: &RoadBlock) -> [i64; 4] {
    let mut c = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    for p in &block.input.outline {
        let p = [p[0] + block.origin[0], p[1] + block.origin[1]];
        c = [c[0].min(p[0]), c[1].min(p[1]), c[2].max(p[0]), c[3].max(p[1])];
    }
    c
}

/// The window rule (`BlockStore::zoned_window`) for `edit` on the book's state after it: the
/// lines, the built parcels and taken land as built land (each zoned land of its own, rule 4),
/// the standing open entries. Nothing is written. The cost of `zoned_window` for the edit.
pub(super) fn window(
    store: &BlockStore,
    lines: &FrontageLines,
    built: &BuiltParcels,
    open: &OpenBlocks,
    edit: &ZonedEdit,
) -> ZonedWindow {
    let world = *lines.world();
    let land = |b: [i64; 4]| built.land_meeting(&world, b);
    store.zoned_window(lines, &land, open, edit)
}
