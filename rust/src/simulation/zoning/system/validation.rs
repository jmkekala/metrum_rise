// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared parcel edit validation for `ZoningSystem` operations.

use super::ZoningSystem;
use crate::simulation::zoning::ZoningProfileRegistry;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::zoning::parcels::{self, ParcelGeometry, ParcelPlacementError};
use crate::simulation::zoning::{
    MAX_PARCEL_DEPTH_M, MAX_PARCEL_FRONTAGE_M, MIN_PARCEL_DEPTH_M, MIN_PARCEL_FRONTAGE_M,
};

impl ZoningSystem {
    pub(super) fn validate_single_parcel_geometry(
        &self,
        geometry: &ParcelGeometry,
        graph: &RegionGraph,
    ) -> Result<(), ParcelPlacementError> {
        if !parcels::geometry_inside_world(geometry, self.config.width_m, self.config.height_m) {
            return Err(ParcelPlacementError::OutsideWorld);
        }
        if self.parcels.overlaps_existing(geometry)
            || self.parcel_overlaps_cell_reservation(geometry)
        {
            return Err(ParcelPlacementError::OverlapsExistingParcel);
        }
        if parcels::geometry_overlaps_road(graph, geometry) {
            return Err(ParcelPlacementError::OverlapsRoad);
        }
        Ok(())
    }

    pub(super) fn validate_parcel_dimensions(
        frontage_m: f32,
        depth_m: f32,
    ) -> Result<(), ParcelPlacementError> {
        if !frontage_m.is_finite()
            || !depth_m.is_finite()
            || !(MIN_PARCEL_FRONTAGE_M..=MAX_PARCEL_FRONTAGE_M).contains(&frontage_m)
            || !(MIN_PARCEL_DEPTH_M..=MAX_PARCEL_DEPTH_M).contains(&depth_m)
        {
            return Err(ParcelPlacementError::InvalidDimensions);
        }
        Ok(())
    }

    pub(super) fn validate_profile_id(&self, runtime_id: u16) -> Result<(), ParcelPlacementError> {
        validate_profile(&self.profiles, runtime_id)
    }
}

// Profile zero (unzoned) or a profile the registry knows.
pub(super) fn validate_profile(
    profiles: &ZoningProfileRegistry,
    runtime_id: u16,
) -> Result<(), ParcelPlacementError> {
    if runtime_id == 0 || profiles.profile_by_runtime_id(runtime_id).is_some() {
        Ok(())
    } else {
        Err(ParcelPlacementError::UnknownProfile)
    }
}
