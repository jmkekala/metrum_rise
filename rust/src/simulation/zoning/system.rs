// SPDX-License-Identifier: GPL-3.0-or-later

//! The zoning profiles and the world configuration, as the simulation passes them.

use super::profiles::{ZoningProfileRegistry, load_builtin_profile_registry};
use crate::simulation::core::config::WorldConfig;
use std::sync::Arc;

/// The zoning profiles and the world configuration (`PARCEL-12` round Z3a: the old rectangle
/// parcels and zoning cells are gone).
#[derive(Clone)]
pub struct ZoningSystem {
    /// Validated built-in zoning-profile registry shared by the parcel tool, allocator, and saves.
    pub profiles: Arc<ZoningProfileRegistry>,
    /// World configuration (`zone_cell_m` among it).
    pub config: WorldConfig,
}

impl ZoningSystem {
    /// The built-in zoning profiles for `config`.
    pub fn new(config: &WorldConfig) -> Self {
        let profiles = load_builtin_profile_registry()
            .unwrap_or_else(|err| panic!("could not load built-in zoning profiles: {err}"));
        Self {
            profiles,
            config: *config,
        }
    }
}
