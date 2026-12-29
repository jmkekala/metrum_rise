// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared demand value types and constants.

use crate::simulation::zoning::ZoneType;

/// Units a day below which demand counts a rate as none.
pub const EPSILON: f32 = 0.0001;

/// The private land use one demand action builds, changes or removes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DemandUse {
    /// Homes.
    Residential,
    /// Stores and services.
    Commercial,
    /// Producers.
    Industrial,
}

impl DemandUse {
    /// The zone this use is built on.
    pub fn zone_type(self) -> ZoneType {
        match self {
            Self::Residential => ZoneType::Residential,
            Self::Commercial => ZoneType::Commercial,
            Self::Industrial => ZoneType::Industrial,
        }
    }
}
