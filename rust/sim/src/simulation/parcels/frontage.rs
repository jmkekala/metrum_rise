// SPDX-License-Identifier: GPL-3.0-or-later

//! Zoning by frontage (`docs/parcels.md` section 20, `PARCEL-09` round F1): the player marks a
//! stretch of a road side with a land use, stored as a frontage line on the ground; a block's
//! street sides are zoned by the lines that run along them; the block is cut once per cut
//! (a profile in force) on a copy whose other curb is land, the later cuts taking what the
//! earlier ones claimed out of their land.
//!
//! Called by its tests only: nothing of the running game reads it yet (round F2 moves the book
//! onto it).
//!
//! - [`lines`](FrontageLines): the lines, their order and their index by world cell;
//! - [`match_block`]: which street edges of a block the lines zone, and with what;
//! - [`cut_block`]: the cut of a block by its zoning;
//! - [`unparcelled`]: the land of a zoned block in no parcel, and why (a reader for the tools).

pub mod cut;
mod leftover;
pub mod lines;
pub mod matching;
#[cfg(any(test, feature = "test-support"))]
pub mod tests;

pub use cut::{Cut, FrontageCut, NoParcels, cut_block};
pub use cut::{CutPart, CutRecord};
pub use leftover::{Leftover, unparcelled};
pub use leftover::{Fronts, Unparcelled};
pub use lines::{FrontageLine, FrontageLines, LINE_TOLERANCE_MM, LineError, LineValue};
pub use matching::{
    BlockZoning, MatchCounters, Zoned, blocks_of_line, edge_starts, match_block, match_run,
    side_lengths,
};
pub(in crate::simulation::parcels) use matching::{edge_interval, resolve};
