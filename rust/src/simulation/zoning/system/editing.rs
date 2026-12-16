// SPDX-License-Identifier: GPL-3.0-or-later

//! Mutating parcel placement and rezone operations.

use super::ZoningSystem;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::zoning::parcels::ParcelPlacementError;
use crate::simulation::zoning::{DEFAULT_PARCEL_DEPTH_M, DEFAULT_PARCEL_FRONTAGE_M, ParcelId};
use godot::prelude::Vector2;

impl ZoningSystem {
    /// Creates a new parcel or changes the profile of the parcel under the given world position.
    ///
    /// Runtime id `0` creates or assigns a free/unzoned parcel.
    pub fn place_or_rezone_default_parcel_at(
        &mut self,
        world_x: f32,
        world_z: f32,
        runtime_id: u16,
        graph: &RegionGraph,
    ) -> Result<ParcelId, ParcelPlacementError> {
        self.place_or_rezone_parcel_at(
            world_x,
            world_z,
            runtime_id,
            DEFAULT_PARCEL_FRONTAGE_M,
            DEFAULT_PARCEL_DEPTH_M,
            graph,
        )
    }

    /// Creates or rezones a parcel using caller-selected frontage and depth.
    ///
    /// Runtime id `0` creates or assigns a free/unzoned parcel.
    pub fn place_or_rezone_parcel_at(
        &mut self,
        world_x: f32,
        world_z: f32,
        runtime_id: u16,
        frontage_m: f32,
        depth_m: f32,
        graph: &RegionGraph,
    ) -> Result<ParcelId, ParcelPlacementError> {
        self.validate_profile_id(runtime_id)?;
        Self::validate_parcel_dimensions(frontage_m, depth_m)?;
        let point = Vector2::new(world_x, world_z);
        if let Some(existing_id) = self.parcels.find_at_point(point) {
            if self
                .parcels
                .get(existing_id)
                .is_some_and(|parcel| parcel.cell_lot().is_some())
            {
                return Err(ParcelPlacementError::OverlapsExistingParcel);
            }
            if self
                .parcels
                .set_zone_profile_runtime_id(existing_id, runtime_id)
            {
                self.bump_overlay_revision();
            }
            return Ok(existing_id);
        }

        let geometry = self.preview_parcel_at(world_x, world_z, frontage_m, depth_m, graph)?;
        self.invalidate_cell_geometry_for_parcel(&geometry);
        let id = self.parcels.insert_new(geometry, runtime_id);
        self.bump_overlay_revision();
        Ok(id)
    }
}
