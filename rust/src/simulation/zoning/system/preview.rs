// SPDX-License-Identifier: GPL-3.0-or-later

//! Parcel preview projection for `ZoningSystem`.

use super::ZoningSystem;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::zoning::parcels::{self, ParcelGeometry, ParcelPlacementError};
use godot::prelude::Vector2;

impl ZoningSystem {
    /// Projects a parcel with caller-selected dimensions without mutating storage.
    pub fn preview_parcel_at(
        &self,
        world_x: f32,
        world_z: f32,
        frontage_m: f32,
        depth_m: f32,
        graph: &RegionGraph,
    ) -> Result<ParcelGeometry, ParcelPlacementError> {
        Self::validate_parcel_dimensions(frontage_m, depth_m)?;
        let geometry = parcels::project_default_parcel_at(
            graph,
            Vector2::new(world_x, world_z),
            frontage_m,
            depth_m,
        )?;
        self.validate_single_parcel_geometry(&geometry, graph)?;
        Ok(geometry)
    }
}
