// SPDX-License-Identifier: GPL-3.0-or-later

//! The parcel system: land between roads split into parcels by an exact geometry kernel
//! (`docs/parcels.md`).
//!
//! Today's zoning stays live until the last phase (`PARCEL-12`). The running game holds one
//! [`book::ParcelBook`] beside it (`PARCEL-06` round W1, section 19): the block store kept in
//! step with the roads, and the empty places of the paint and the built parcels; nothing else
//! of this module is called by the game yet. `PARCEL-02` built the foundation the split
//! methods stand on: the shared types, the exact integer tests, the kernel's checker, a separate
//! check that shares no code with them, the geometry hash and the test blocks.
//!
//! `PARCEL-03` added the building rectangle ([`rect`]) and the box split
//! ([`box_split`](mod@box_split)): the split method for large-lot land, with built parcels
//! kept, its split tree as data, and the cut of a piece along a line as a function of its own
//! ([`box_split::cut`]).
//!
//! `PARCEL-04` added the strips ([`strips`](mod@strips)): the split method for house land, a
//! skeleton grown from the street edges and sliced by side lines, with built parcels kept; and
//! [`split_block`], which cuts a block by the method of its profile.
//!
//! `PARCEL-05` added the joined plots ([`joined`]): the pieces of the box split's tree and the
//! groups of neighbouring strips parcels a larger building may take, and the rule that picks
//! one.
//!
//! `PARCEL-06` adds [`blocks`]: the blocks themselves, made from the road graph and the roadbed
//! by a pure function, and a store that keeps them between road edits, which the game's
//! [`book`] holds (round W1).
//!
//! `PARCEL-07` adds [`land_use`]: the land uses (seven since `PARCEL-82`), the profile each is
//! cut with, and the profile values computed from the installed assets' plot needs, which
//! replace nothing yet.
//!
//! `PARCEL-09` adds [`paint`]: the ground raster, the three gestures that write it and what the
//! paint zones, called by its tests only so far; and [`frontage`]: zoning by street frontage,
//! which is to replace the paint's gestures for land uses (round F1, called by its tests only).
//!
//! `PARCEL-11` round 11a adds [`place`]: where an asset's authored site stands in a plot, its
//! pose in integers, the one conversion to the engine's floats and the saved form.
//!
//! `PARCEL-13` round P13a adds [`plot`]: the house recipe of generated plots, pure, called by its
//! tests only.
//!
//! `PARCEL-28` adds [`lot`]: the lot a shop or a factory cuts of the free parcel it lands on.

pub mod blocks;
pub mod book;
pub mod box_split;
pub mod check;
pub mod corner_cut;
#[cfg(test)]
mod cost_record;
#[cfg(any(test, feature = "test-support"))]
pub mod fixtures;
pub mod frontage;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod generate;
pub mod geom;
pub mod hash;
pub mod joined;
pub mod land_use;
pub mod lot;
pub mod paint;
pub mod place;
pub mod plot;
#[cfg(any(test, feature = "test-support"))]
mod price_list_fixtures;
#[cfg(test)]
mod price_list;
pub mod rect;
pub mod strips;
#[cfg(test)]
mod rect_audit;
#[cfg(any(test, feature = "test-support"))]
pub mod slab_check;
#[cfg(test)]
mod tests;
pub mod types;

pub use box_split::{box_split, box_split_tree};
pub use box_split::{BoxSplit, BoxStats, TreeNode};
pub use check::{Violations, check_parcels};
pub use hash::mix;
pub use hash::{block_hash, list_hash};
pub use joined::{
    PlotRequest, StripPlot, StripSite, StripSites, pick_node, pick_plot, pick_strip_plot,
    strip_sites,
};
pub use place::{
    EnginePose, PlacedSite, Plot, SavedSite, SitePose, place_site, side_frontage,
};
pub use rect::{FoundRect, RectScratch, rect_any, rect_fit};
pub use strips::strips;
pub use strips::{StripsStats, strips_with_stats};
pub use types::{
    Block, BlockInput, BuiltParcel, EdgeKind, NO_SIDE, Parcel, Point, Profile, StreetSide,
};
pub use types::{
    BlockError, BlockSide, DRIVE_WIDTH_MM, MAX_BLOCK_EXTENT_MM, ParcelKind, SplitMethod,
};

/// Cuts one block by the method of its profile (`docs/parcels.md` section 4): the strips for
/// house land, the box split for large-lot land. Returns the free parcels; the block's built
/// parcels are kept out of them and the caller passes those through unchanged.
pub fn split_block(block: &Block, profile: &Profile) -> Vec<Parcel> {
    match profile.method {
        SplitMethod::Strips => strips(block, profile),
        SplitMethod::BoxSplit => box_split(block, profile),
    }
}
