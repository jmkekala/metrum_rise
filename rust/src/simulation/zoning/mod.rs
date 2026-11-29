// SPDX-License-Identifier: GPL-3.0-or-later

//! Road-aligned zoning parcels and built-in zoning-profile registry.
//!
//! User-authored parcels are the zoning authority for private building spawn. Broad zoning-family
//! values remain derived helpers for systems that consume residential/commercial/industrial
//! families. The simulation, demand, allocator, and saves consume stable parcel ids.

/// Road-generated cell authority and selection, independent of building-lot allocation.
pub(crate) mod cells;
mod constants;
pub mod parcels;
pub mod profiles;
mod system;
mod zone_type;

pub use constants::{
    DEFAULT_PARCEL_DEPTH_M, DEFAULT_PARCEL_FRONTAGE_M, MAX_PARCEL_DEPTH_M, MAX_PARCEL_FRONTAGE_M,
    MAX_PARCEL_GAP_M, MIN_PARCEL_DEPTH_M, MIN_PARCEL_FRONTAGE_M, MIN_PARCEL_GAP_M,
};
pub use parcels::{
    CornerRoads, ParcelGeometry, ParcelId, ParcelPlacementError, ParcelStore, SharedParcelStore,
    SideRoad, ZoningParcel,
};
pub use profiles::{
    ZoneDensity, ZoneProfileRuntime, ZoningProfileRegistry, load_builtin_profile_registry,
};
pub use system::ZoningSystem;
pub(crate) use system::{
    CellLotGeneration, CellLotPlanner, CellLotRemovalUndo, CellPaintUndo, CellZoningEdit,
    PlannedCellLots, RoadContact, RoadPaint, ZoningParcelRemovalUndo, footprint_newly_covers,
    respace_legacy_followed_attachments, road_piece_newly_covers, road_piece_newly_meets,
};
pub use zone_type::ZoneType;
pub(crate) use cells::RoadAlignmentRecords;

/// Unit tests for the parcel zoning system.
#[cfg(test)]
pub mod tests;
