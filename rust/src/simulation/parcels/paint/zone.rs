// SPDX-License-Identifier: GPL-3.0-or-later

//! What the block store offers by world cell (`docs/parcels.md` section 3.13): the blocks of a
//! chunk and a block by key. The zoning drag's pick, the Block control's block and the drawing's
//! chunk plans read it (`nodes/sim/paint/run.rs`, `render/paint_mask.rs`).
//!
//! Round F2 moved what paint zoned onto frontage lines (section 20): the count of a block's
//! paint, its majority, each parcel's land use at its building rectangle's centre and the blocks
//! to count again went; the cut by lines is `frontage::cut_block`, cached by the book.

use super::super::blocks::RoadBlock;
use super::raster::ChunkKey;

/// What the block store offers by world cell (`docs/parcels.md` section 3.13): the blocks of a
/// chunk, and a block by key.
pub trait PaintBlocks {
    /// Puts into `out` (cleared first) the keys of the blocks whose outlines' bounding boxes
    /// touch world cell `chunk`, ascending.
    fn blocks_in_chunk(&self, chunk: ChunkKey, out: &mut Vec<u64>);
    /// The block with key `key`.
    fn block(&self, key: u64) -> Option<&RoadBlock>;
}
