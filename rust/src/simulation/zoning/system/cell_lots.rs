// SPDX-License-Identifier: GPL-3.0-or-later

//! Atomic cell claims shared with the existing parcel allocator and redevelopment lifecycle.

mod derivation;
mod dirty;
mod plot;
pub(crate) use derivation::{CellLotGeneration, CellLotPlanner, PlannedCellLots};
pub(super) use dirty::CellLotQueue;

use super::ZoningSystem;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::types::TransitType;
use crate::simulation::zoning::cells::{CellBounds, CellLot, overlaps_road_corridors};
use crate::simulation::zoning::{ParcelId, ParcelPlacementError, ZoningParcel, parcels};

/// Local lot state needed to undo demolition without losing erased coverage or its generation.
pub(crate) struct CellLotRemovalUndo {
    parcel: ZoningParcel,
    expected_cell_revision: u64,
}

impl ZoningSystem {
    /// Captures only the cell-derived lot owned by the building being removed.
    pub(crate) fn capture_cell_lot_removal_undo(
        &self,
        parcel_id: u64,
    ) -> Option<CellLotRemovalUndo> {
        let parcel = self.parcel_by_raw_id(parcel_id)?;
        parcel.cell_lot()?;
        Some(CellLotRemovalUndo {
            parcel: parcel.clone(),
            expected_cell_revision: self.cells.revision(),
        })
    }

    /// Seals the local inverse after demolition has released its cell reservations.
    pub(crate) fn seal_cell_lot_removal_undo(&self, undo: &mut CellLotRemovalUndo) {
        undo.expected_cell_revision = self.cells.revision();
    }

    /// Rejects restoration across paint edits, replacement claims or a new overlapping parcel.
    /// The cell revision is sealed after the demolition's own lot service, so the empty lots it
    /// cut from a released lot's cells do not refuse it; a building on one does (`ZONE-22`).
    pub(crate) fn can_restore_cell_lot_removal_undo(&self, undo: &CellLotRemovalUndo) -> bool {
        if undo.expected_cell_revision != self.cells.revision() {
            return false;
        }
        let before = &undo.parcel;
        let Some(lot) = before.cell_lot() else {
            return false;
        };
        if let Some(current) = self.parcels.get(before.id()) {
            current.is_available()
                && current.cell_lot() == Some(lot)
                && current.zone_profile_runtime_id() == before.zone_profile_runtime_id()
                && current.corners() == before.corners()
                && current.build_generation() == before.build_generation().wrapping_add(1)
                && lot
                    .cells()
                    .all(|key| self.cells.lot(key) == Some(before.id().raw()))
        } else {
            // The released cells are free, or held by empty lots the demolition's own lot
            // service cut from them (`ZONE-22`); those go with the undo.
            let Some(cut) = self.lots_cut_from(lot) else {
                return false;
            };
            let mut skipped = cut.iter().map(|&id| ParcelId::from_raw(id)).collect();
            !self
                .parcels
                .overlaps_existing_with_scratch(&parcels::geometry_for_parcel(before), &mut skipped)
        }
    }

    /// Restores the parcel/coverage before the building lifecycle restores its occupant index.
    /// The empty lots cut from a released lot's cells are removed first, and their regions
    /// queued, so their other cells are cut again beside the restored lot (`ZONE-22`).
    pub(crate) fn restore_cell_lot_removal_undo(&mut self, undo: CellLotRemovalUndo) {
        debug_assert!(self.can_restore_cell_lot_removal_undo(&undo));
        let mut before = undo.parcel;
        if let Some(parcel) = self.parcels.get_mut(before.id()) {
            parcel.set_build_generation(before.build_generation());
        } else if let Some(lot) = before.cell_lot() {
            let cut = self.lots_cut_from(lot).unwrap_or_default();
            let regions: Vec<_> = cut
                .iter()
                .filter_map(|&id| {
                    let cut = self.parcels.get(ParcelId::from_raw(id))?.cell_lot()?;
                    let frame = self.cells.frame(cut.origin().grid)?;
                    Some(CellBounds::from_points(cut.corners(frame)))
                })
                .collect();
            self.remove_parcels_under_road(&cut);
            before.set_occupied_building(None);
            let restored = self.cells.restore_lot(lot, before.id().raw());
            debug_assert!(restored);
            let restored = self.parcels.restore_local(before);
            debug_assert!(restored);
            // Their cells keep their paint: only their lots derive again (see
            // `release_empty_cell_lot`).
            for bounds in regions {
                self.mark_cell_lots_for_derivation(bounds);
            }
        }
        self.bump_overlay_revision();
    }

    // The empty cell lots holding cells of `lot` (ascending ids): after its demolition released
    // it, the lots its lot service cut from its cells (`ZONE-22`). `None` when a cell is missing
    // or held by anything else. O(lot cells).
    fn lots_cut_from(&self, lot: CellLot) -> Option<Vec<u64>> {
        let mut cut = Vec::new();
        for key in lot.cells() {
            let owner = self.cells.lot(key)?;
            if owner == 0 || cut.contains(&owner) {
                continue;
            }
            let parcel = self.parcels.get(ParcelId::from_raw(owner))?;
            if parcel.cell_lot().is_none() || !parcel.is_available() {
                return None;
            }
            cut.push(owner);
        }
        cut.sort_unstable();
        Some(cut)
    }

    /// Restores a cell lot's exact footprint and claim, including mixed paint during grace.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn restore_saved_cell_lot(
        &mut self,
        id: ParcelId,
        lot: CellLot,
        edge_idx: usize,
        side: i8,
        frontage_t: f32,
        frontage_m: f32,
        depth_m: f32,
        profile: u16,
        graph: &RegionGraph,
    ) -> Result<(), ParcelPlacementError> {
        self.validate_profile_id(profile)?;
        if id.is_none()
            || self.parcels.get(id).is_some()
            || !self.cells.can_restore_lot(lot)
            || self.cells.lot_profile(lot).unwrap_or(0) != profile
        {
            return Err(ParcelPlacementError::OverlapsExistingParcel);
        }
        if edge_idx >= graph.edge_count()
            || !matches!(side, -1 | 1)
            || !frontage_t.is_finite()
            || !(0.0..=1.0).contains(&frontage_t)
        {
            return Err(ParcelPlacementError::NoRoadAttachment);
        }
        let edge = graph.edge(edge_idx);
        // Growth eligibility may change while occupied lots retain their saved claims.
        // The allocator and derivation recheck no-build policy before any new construction.
        if edge.primary_type != TransitType::Road
            || !graph.fronts_ground(edge_idx)
            || edge.physical_geometry.len() < 2
            || edge.physical_length <= 0.0
        {
            return Err(ParcelPlacementError::NoRoadAttachment);
        }
        let frame = self
            .cells
            .frame(lot.origin().grid)
            .ok_or(ParcelPlacementError::NoRoadAttachment)?;
        let geometry = lot.geometry(frame, edge_idx, side, frontage_t);
        if geometry.frontage_m != frontage_m || geometry.depth_m != depth_m {
            return Err(ParcelPlacementError::InvalidDimensions);
        }
        if !parcels::geometry_inside_world(&geometry, self.config.width_m, self.config.height_m) {
            return Err(ParcelPlacementError::OutsideWorld);
        }
        if self.parcels.overlaps_existing(&geometry) {
            return Err(ParcelPlacementError::OverlapsExistingParcel);
        }
        if overlaps_road_corridors(graph, &lot.corners(frame)) {
            return Err(ParcelPlacementError::OverlapsRoad);
        }
        self.parcels.insert_loaded(id, geometry, profile);
        self.parcels.set_cell_lot(id, lot);
        let restored = self.cells.restore_lot(lot, id.raw());
        debug_assert!(restored);
        self.bump_overlay_revision();
        Ok(())
    }

    /// Installs a derived lot after the caller has validated road access and external sites.
    /// Paint, ownership, world bounds and parcel conflicts are rechecked here before any write.
    /// The rectangle is always reconstructed from its grid, independently of road tangents.
    /// Planned and installed at once ([`CellLotPlanner::claim_prevalidated_cell_lot`]); tests'
    /// entry.
    #[cfg(test)]
    pub(crate) fn install_prevalidated_cell_lot(
        &mut self,
        lot: CellLot,
        edge_idx: usize,
        side: i8,
        frontage_center_t: f32,
        profile: u16,
    ) -> Option<ParcelId> {
        let mut planner = self.cell_lot_planner();
        let id = planner.claim_prevalidated_cell_lot(
            lot,
            edge_idx,
            side,
            frontage_center_t,
            profile,
            Default::default(),
        );
        let plan = planner.finish();
        self.install_cell_lot_plan(plan);
        id
    }

    /// Releases incompatible paint and queues road revalidation after the occupant is cleared;
    /// with `release`, a lot whose paint is intact is released too (`ZONE-22`).
    pub(super) fn release_empty_cell_lot(&mut self, id: ParcelId, release: bool) {
        let Some(parcel) = self.parcels.get(id) else {
            return;
        };
        let Some(lot) = parcel.cell_lot() else {
            return;
        };
        if !parcel.is_available() {
            return;
        }
        let painted = self.cells.lot_profile(lot).is_some();
        let released = (release || !painted) && self.cells.release_lot(lot, id.raw());
        // A road may have disappeared while the occupied coverage was pinned. Even intact
        // paint needs a local frontage refresh once the building releases its footprint.
        if let Some(frame) = self.cells.frame(lot.origin().grid) {
            let bounds = CellBounds::from_points(lot.corners(frame));
            if released && !painted {
                // Claims on unpainted cells are an input of cell generation: their halo
                // regenerates.
                self.mark_cell_lots_dirty(bounds);
            } else {
                // Paint pins a cell as its claim does, so a kept lot, or one released with its
                // paint (`ZONE-22`), changes no input of cell generation but a claimed cell's
                // link to a no-build road, which no free lot may use: only its lots derive
                // again.
                self.mark_cell_lots_for_derivation(bounds);
            }
        }
        if released {
            self.parcels.remove_local(id);
            self.bump_overlay_revision();
        }
    }
}
