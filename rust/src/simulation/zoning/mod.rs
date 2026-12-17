// SPDX-License-Identifier: GPL-3.0-or-later

//! The built-in zoning-profile registry and the broad land-use families.
//!
//! The parcel book (`simulation::parcels`) is the zoning authority for private building spawn;
//! the old rectangle parcels and zoning cells are gone (`PARCEL-12`). Broad zoning-family
//! values remain derived helpers for systems that consume residential/commercial/industrial
//! families.

pub mod profiles;
mod system;
mod zone_type;

pub use profiles::{
    ZoneDensity, ZoneProfileRuntime, ZoningProfileRegistry, load_builtin_profile_registry,
};
pub use system::ZoningSystem;
pub use zone_type::ZoneType;
