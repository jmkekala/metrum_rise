// SPDX-License-Identifier: GPL-3.0-or-later

//! The zoned-land raster (`PARCEL-09`, `docs/parcels.md` sections 20.8 and 20.15): one land use
//! or none per 2 m texel, derived by the parcel book from its parcels and never saved, and the
//! exact row scan of a block's outline that writes it.
//!
//! - `raster`: one land use or none per 2 m texel, fixed to the world, in sparse 512 m chunks.
//! - `scan`: the row scan of a block's outline over the texel centres, exact; its half-open
//!   rule ([`holds`]) is also the test of which block holds a point.
//! - `change`: a texel whose land use came, went or changed, as the book hands them on.
//! - `zone`: what the block store offers by world cell (the blocks of a chunk, a block by key).
//!
//! Round F5 removed the paint's gestures (brush, block fill, the stroke along a road side, the
//! paint session) and the park: zoning is by frontage lines (`frontage`, section 20). The module
//! keeps its `paint` name; a rename is listed as open in section 20.18.

mod change;
mod raster;
mod scan;
mod zone;

pub use change::TexelChange;
pub use raster::{PaintRaster, TEXEL_MM, Texel};
pub use raster::{CHUNK_BYTES, CHUNK_TEXELS, ChunkKey, RASTER_CODES, chunk_of};
pub use scan::holds;
pub use scan::{ScanScratch, outline_spans};
pub use zone::PaintBlocks;
