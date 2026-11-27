// SPDX-License-Identifier: GPL-3.0-or-later

//! Read-only parcel queries exposed by `ZoningSystem`.

use super::ZoningSystem;
use crate::simulation::zoning::parcels::{self, ParcelGeometry};
use crate::simulation::zoning::{ParcelId, ZoningParcel};
use godot::prelude::Vector2;

impl ZoningSystem {
    /// Returns the authored parcel under a point through the existing parcel spatial index.
    pub(crate) fn parcel_at(&self, point: Vector2) -> Option<&ZoningParcel> {
        self.parcels
            .find_at_point(point)
            .and_then(|id| self.parcels.get(id))
    }
    /// Returns authored parcels and cell-derived lots consumed by the building allocator.
    pub fn parcels(&self) -> &[ZoningParcel] {
        self.parcels.parcels()
    }

    /// Returns one authored parcel by stable raw id.
    pub fn parcel_by_raw_id(&self, parcel_id: u64) -> Option<&ZoningParcel> {
        self.parcels.get(ParcelId::from_raw(parcel_id))
    }

    /// Whether the front cell just past either end of a cell lot's front row belongs to a lot
    /// with a building (`ZONE-20` rule G: growth on a road side prefers the free lot beside a
    /// building). Authored parcels have no cell row and answer false. O(1): two cell lookups and
    /// at most two parcel lookups.
    pub(crate) fn lot_beside_building(&self, parcel: &ZoningParcel) -> bool {
        parcel.cell_lot().is_some_and(|lot| {
            lot.frontage_neighbours().into_iter().any(|key| {
                self.cells
                    .lot(key)
                    .filter(|&id| id != 0 && id != parcel.id().raw())
                    .and_then(|id| self.parcels.get(ParcelId::from_raw(id)))
                    .is_some_and(|neighbour| !neighbour.is_available())
            })
        })
    }

    /// Returns one mutable authored parcel by stable raw id.
    pub fn parcel_by_raw_id_mut(&mut self, parcel_id: u64) -> Option<&mut ZoningParcel> {
        self.parcels.get_mut(ParcelId::from_raw(parcel_id))
    }

    /// Returns true when one world-space point is inside an authored parcel.
    pub fn has_parcel_at(&self, world_x: f32, world_z: f32) -> bool {
        self.parcel_at(Vector2::new(world_x, world_z))
            .is_some_and(|parcel| parcel.cell_lot().is_none())
    }

    /// Returns the runtime zoning-profile id of the parcel under one world-space point.
    pub fn parcel_profile_runtime_id_at(&self, world_x: f32, world_z: f32) -> Option<u16> {
        self.parcel_at(Vector2::new(world_x, world_z))
            .map(|parcel| parcel.zone_profile_runtime_id())
    }

    /// Returns the authored parcel geometry under one world-space point.
    pub fn parcel_geometry_at(&self, world_x: f32, world_z: f32) -> Option<ParcelGeometry> {
        self.parcel_at(Vector2::new(world_x, world_z))
            .filter(|parcel| parcel.cell_lot().is_none())
            .map(parcels::geometry_for_parcel)
    }
}
