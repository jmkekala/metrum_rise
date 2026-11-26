// SPDX-License-Identifier: GPL-3.0-or-later

//! Road-aligned zoning parcel storage and placement geometry.

mod geometry;
mod placement;
mod store;
mod types;

const OVERLAP_EPSILON_M: f32 = 0.001;
const CURVE_RUN_SPACING_SEARCH_STEP_M: f32 = 0.5;
const CURVE_RUN_SPACING_BINARY_STEPS: usize = 10;
const ROAD_OVERLAP_QUERY_PAD_M: f32 = 128.0;

pub use store::{ParcelStore, SharedParcelStore};
pub(crate) use store::{PlannedParcelChange, PlannedParcels, frontage_meets, road_span_chunks};
pub use types::{
    CornerRoads, ParcelGeometry, ParcelId, ParcelPlacementError, SideRoad, ZoningParcel,
};

pub(crate) use geometry::{
    chunk_key, chunks_for_aabb, geometries_overlap, geometry_for_parcel, geometry_from_attachment,
    geometry_inside_world, geometry_overlaps_road,
};
pub(crate) use placement::{
    ParcelRunProjection, next_non_overlapping_run_geometry_with, project_buildable_road_point_at,
    project_default_parcel_at, project_parcel_run_layouts_at, project_point_to_edge, road_edge_at,
};
