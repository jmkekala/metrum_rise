// SPDX-License-Identifier: GPL-3.0-or-later

//! A texel of the zoned-land raster whose land use changed: what the parcel book nets per
//! install and hands on (`ParcelBook::take_zoned_changes`) to the vegetation's bump.

use super::super::land_use::LandUse;
use super::raster::Texel;

/// One texel whose zoned land use changed: its land use before and after (`None` for land in
/// no zoned parcel). A list names a texel at most once, and never one whose value did not
/// change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TexelChange {
    /// The texel.
    pub texel: Texel,
    /// Its land use before the change.
    pub old: Option<LandUse>,
    /// Its land use after the change.
    pub new: Option<LandUse>,
}
