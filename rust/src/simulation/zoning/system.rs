// SPDX-License-Identifier: GPL-3.0-or-later

//! Road-aligned parcel zoning system state.

mod cell_editing;
mod cell_lots;
mod occupancy;
mod queries;
mod reservations;
mod profile_follow;
mod restore;
mod validation;

use super::profiles::{ZoningProfileRegistry, load_builtin_profile_registry};
use super::SharedParcelStore;
use crate::simulation::core::config::WorldConfig;
use godot::prelude::Vector3;
use std::collections::HashSet;
use std::sync::Arc;

pub(crate) use restore::respace_legacy_followed_attachments;
pub(crate) use reservations::{RoadContact, footprint_newly_covers, road_piece_newly_covers};

/// Road-aligned parcel zoning system.
#[derive(Clone)]
pub struct ZoningSystem {
    /// Validated built-in zoning-profile registry shared by the parcel tool, allocator, and saves.
    pub profiles: Arc<ZoningProfileRegistry>,
    /// Stable road-aligned parcel store used as zoning authority.
    pub parcels: SharedParcelStore,
    /// Road-generated cell paint and derived lot coverage; unpainted cells reserve no land.
    pub(crate) cells: super::cells::CellStore,
    /// World configuration used for parcel bounds validation.
    pub config: WorldConfig,
    overlay_revision: u64,
    overlay_occupancy_revision: u64,
}

impl ZoningSystem {
    /// Creates a new, empty parcel zoning system for `config`.
    pub fn new(config: &WorldConfig) -> Self {
        let profiles = load_builtin_profile_registry()
            .unwrap_or_else(|err| panic!("could not load built-in zoning profiles: {err}"));
        Self {
            profiles,
            parcels: SharedParcelStore::default(),
            cells: super::cells::CellStore::default(),
            config: *config,
            overlay_revision: 0,
            overlay_occupancy_revision: 0,
        }
    }

    /// Clears both authored parcels and generated cell paint.
    pub fn clear(&mut self) {
        let had_parcels = !self.parcels.parcels().is_empty();
        self.parcels.clear();
        self.cells.clear();
        if had_parcels {
            self.bump_overlay_revision();
        }
    }

    pub(crate) fn remove_parcels_by_raw_ids(&mut self, raw_ids: &HashSet<u64>) -> usize {
        let ids = raw_ids
            .iter()
            .map(|&raw_id| crate::simulation::zoning::ParcelId::from_raw(raw_id))
            .collect();
        let cells = &mut self.cells;
        let removed = self.parcels.remove_ids(&ids, |parcel| {
            if let Some(lot) = parcel.cell_lot() {
                cells.release_lot(lot, parcel.id().raw());
            }
        });
        if removed > 0 {
            self.bump_overlay_revision();
        }
        removed
    }

    pub(crate) fn parcel_ids_overlapping_road_corridor(
        &self,
        points: &[Vector3],
        half_width_m: f32,
    ) -> Vec<u64> {
        self.parcels
            .ids_overlapping_road_corridor(points, half_width_m)
            .into_iter()
            .map(|id| id.raw())
            .collect()
    }

    pub(crate) fn overlay_revision(&self) -> u64 {
        self.overlay_revision
    }

    pub(crate) fn overlay_occupancy_revision(&self) -> u64 {
        self.overlay_occupancy_revision
    }

    pub(crate) fn bump_overlay_revision(&mut self) {
        self.overlay_revision = self.overlay_revision.wrapping_add(1);
    }

    // A parcel's occupancy changed. The log of the changed storage rows went with its only
    // reader, the demand's site rows (`PARCEL-12` round Z2a1).
    fn bump_overlay_occupancy_revision(&mut self) {
        self.overlay_occupancy_revision = self.overlay_occupancy_revision.wrapping_add(1);
    }
}
