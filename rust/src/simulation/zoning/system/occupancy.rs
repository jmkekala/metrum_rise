// SPDX-License-Identifier: GPL-3.0-or-later

//! Building occupancy bookkeeping for authored parcels.

use super::ZoningSystem;
use crate::simulation::zoning::ParcelId;

impl ZoningSystem {
    /// Claims one parcel for a building index.
    pub fn occupy_parcel(&mut self, parcel_id: u64, building_idx: usize) -> bool {
        if let Some(parcel) = self.parcels.get(ParcelId::from_raw(parcel_id))
            && let Some(lot) = parcel.cell_lot()
            && (self.cells.lot_profile(lot) != Some(parcel.zone_profile_runtime_id())
                || !lot
                    .cells()
                    .all(|key| self.cells.lot(key) == Some(parcel_id)))
        {
            return false;
        }
        let changed = self
            .parcels
            .set_occupied_building(ParcelId::from_raw(parcel_id), building_idx);
        if changed {
            self.record_parcel_occupancy_change(parcel_id);
        }
        changed
    }

    /// Clears a parcel building claim. A cell lot stays a lot while its paint is intact: for a
    /// road edit, which takes or retires the land itself (`ZONE-09`..`ZONE-11`).
    pub fn clear_parcel_occupancy(&mut self, parcel_id: u64) -> bool {
        self.clear_occupancy(parcel_id, false)
    }

    /// Clears a parcel building claim and returns its cell lot to free paint (`ZONE-22`): the
    /// lot's cells keep their paint and lose the claim, the parcel goes, and the old lot derives
    /// again at the next lot service (its halo regenerates only when its paint changed), which
    /// cuts the freed front cells with the free cells beside them by the frontage-run rule.
    /// Empty lots elsewhere stay as they are.
    /// An authored parcel only loses its claim. O(lot cells + touched chunks).
    pub(crate) fn vacate_parcel(&mut self, parcel_id: u64) -> bool {
        self.clear_occupancy(parcel_id, true)
    }

    // Clears the claim; `release` returns a cell lot with intact paint to free paint too.
    fn clear_occupancy(&mut self, parcel_id: u64, release: bool) -> bool {
        let changed = self
            .parcels
            .clear_occupied_building(ParcelId::from_raw(parcel_id));
        if changed {
            self.release_empty_cell_lot(ParcelId::from_raw(parcel_id), release);
            self.record_parcel_occupancy_change(parcel_id);
        }
        changed
    }

    /// Restores an existing occupant without requiring paint compatibility during rezone grace.
    /// The load/undo caller validates building identity; cell ownership must still be complete.
    pub(crate) fn restore_parcel_occupancy(&mut self, parcel_id: u64, building_idx: usize) -> bool {
        if let Some(parcel) = self.parcels.get(ParcelId::from_raw(parcel_id))
            && let Some(lot) = parcel.cell_lot()
            && !lot
                .cells()
                .all(|key| self.cells.lot(key) == Some(parcel_id))
        {
            return false;
        }
        let changed = self
            .parcels
            .set_occupied_building(ParcelId::from_raw(parcel_id), building_idx);
        if changed {
            self.record_parcel_occupancy_change(parcel_id);
        }
        changed
    }

    /// Remaps the known parcel's building index after allocator swap-remove or its undo.
    /// A missing parcel or stale old occupant leaves both state and revision unchanged.
    pub fn remap_parcel_occupancy(&mut self, parcel_id: u64, old_idx: usize, new_idx: usize) {
        if self
            .parcels
            .remap_occupied_building(ParcelId::from_raw(parcel_id), old_idx, new_idx)
        {
            self.record_parcel_occupancy_change(parcel_id);
        }
    }

    /// Restores a parcel's redevelopment generation when loading a save.
    ///
    /// Loading must not advance the counter, so this assigns rather than bumps.
    pub fn restore_parcel_build_generation(&mut self, parcel_id: u64, generation: u32) {
        if let Some(parcel) = self.parcels.get_mut(ParcelId::from_raw(parcel_id)) {
            parcel.set_build_generation(generation);
        }
    }

    /// Clears every parcel occupancy claim.
    pub fn clear_all_parcel_occupancy(&mut self) {
        if self.parcels.clear_all_occupancy() {
            self.bump_overlay_occupancy_revision();
        }
    }
}
