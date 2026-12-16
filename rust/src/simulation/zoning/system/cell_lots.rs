// SPDX-License-Identifier: GPL-3.0-or-later

//! Atomic cell claims shared with the existing parcel allocator and redevelopment lifecycle.

use super::ZoningSystem;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::types::TransitType;
use crate::simulation::zoning::cells::{CellLot, overlaps_road_corridors};
use crate::simulation::zoning::{ParcelId, ParcelPlacementError, parcels};

impl ZoningSystem {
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
}
