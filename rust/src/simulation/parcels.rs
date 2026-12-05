// SPDX-License-Identifier: GPL-3.0-or-later

//! The parcel system: land between roads split into parcels by an exact geometry kernel
//! (`docs/parcels.md`).
//!
//! Nothing in the running game calls this module yet; today's zoning stays live until the last
//! phase (`PARCEL-12`). What is here so far (`PARCEL-02`) is the foundation the split methods
//! stand on: the shared types, the exact integer tests, the kernel's checker, a separate check
//! that shares no code with them, the geometry hash and the test blocks.

pub mod blocks;
pub mod check;
#[cfg(test)]
pub(crate) mod fixtures;
#[cfg(test)]
pub(crate) mod generate;
pub mod geom;
pub mod hash;
#[cfg(test)]
pub(crate) mod slab_check;
#[cfg(test)]
mod tests;
pub mod types;

pub use check::{Violations, check_parcels};
pub use hash::{block_hash, list_hash, mix};
pub use types::{
    Block, BlockError, BlockInput, BlockSide, BuiltParcel, DRIVE_WIDTH_MM, EdgeKind,
    MAX_BLOCK_EXTENT_MM, NO_SIDE, Parcel, ParcelKind, Point, Profile, SplitMethod, StreetSide,
};
