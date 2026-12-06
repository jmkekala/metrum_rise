// SPDX-License-Identifier: GPL-3.0-or-later

//! Paint (`PARCEL-09`, `docs/parcels.md` section 2): the ground raster the player paints land
//! uses on, the three gestures that write it, and what the paint zones.
//!
//! - `value`: the paint values, none, the nine land uses
//!   ([`LandUse`](super::land_use::LandUse)), "keep empty" and "park", and their codes.
//! - `raster`: one value per 2 m texel, fixed to the world, in sparse 512 m chunks.
//! - `scan`: the row scan of a block's outline over the texel centres, exact.
//! - `roads`: road land's edge as the brush reads it, and whether a point is road land.
//! - `brush`, `fill`, `stroke`: the three gestures, each a function from the raster and its
//!   inputs to a list of texel changes ([`TexelChange`]).
//! - `session`: one gesture at a time, its preview equal to its commit, and gesture undo.
//! - `zone`: a block's count of paint, the land use that sets its cut, each parcel's land use,
//!   and which blocks to count again.
//!
//! Nothing in the running game calls this module yet, and the raster is not saved: the wiring
//! round (`PARCEL-09` part 2) adds the bridge, the tool, the drawing and the save.

mod brush;
mod change;
mod fill;
mod raster;
mod roads;
mod scan;
mod session;
mod stroke;
#[cfg(test)]
mod tests;
mod value;
mod zone;

pub use brush::{
    BRUSH_DEFAULT_RADIUS_MM, BRUSH_MAX_RADIUS_MM, BRUSH_MIN_RADIUS_MM, Brush, BrushCounters,
    DEAD_BAND_MM, brush_changes, trace,
};
pub use change::{TexelChange, TexelSet};
pub use fill::{block_at, fill_changes};
pub use raster::{CHUNK_BYTES, CHUNK_TEXELS, ChunkKey, PaintRaster, TEXEL_MM, Texel, chunk_of};
pub use roads::{Dist2, Near, ROAD_REACH_MM, RoadEdge, RoadLand, RoadbedLand, near_road};
pub use scan::{ScanScratch, holds, outline_spans};
pub use session::{PaintSession, PaintTool};
pub use stroke::{Stroke, stroke_changes, stroke_depth};
pub use value::{PAINT_VALUES, Paint};
pub use zone::{
    CutRoot, PaintBlocks, PaintCounters, PaintCounts, PaintedCut, blocks_to_count, count_block,
    cut_painted, rect_centre_texel, reread_zoned,
};
