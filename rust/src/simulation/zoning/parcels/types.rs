// SPDX-License-Identifier: GPL-3.0-or-later

//! Core parcel identity, placement geometry, and placement error types.

use crate::assets::CornerSide;
use crate::simulation::zoning::cells::CellLot;
use godot::prelude::Vector2;

/// A road a cell lot fronts along one of its sides, beside its front road (`ZONE-15`). Eight
/// bytes with its `None` (a 32-bit edge id and a nonzero side): every building carries one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SideRoad {
    edge: u32,
    side: std::num::NonZeroI8,
}

impl SideRoad {
    /// The road `edge_idx` on road side `side`; `None` unless the side is `1` or `-1` and the
    /// edge id fits 32 bits.
    pub fn new(edge_idx: usize, side: i8) -> Option<Self> {
        Some(Self {
            edge: u32::try_from(edge_idx).ok()?,
            side: std::num::NonZeroI8::new(side).filter(|side| side.get().abs() == 1)?,
        })
    }

    /// Road edge index running along the lot side.
    pub fn edge_idx(self) -> usize {
        self.edge as usize
    }

    /// Road side the lot stands on: `1` or `-1`.
    pub fn side(self) -> i8 {
        self.side.get()
    }
}

/// The roads along a cell lot's right and left sides, seen from its front road facing the lot
/// (`ZONE-15` rule C1): a side has a road only when every cell of that side column holds whole,
/// eligible frontage to it. Authored parcels have none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CornerRoads {
    /// Road along the lot's right side.
    pub right: Option<SideRoad>,
    /// Road along the lot's left side.
    pub left: Option<SideRoad>,
}

impl CornerRoads {
    /// The road along the side a corner asset of `hand` needs.
    pub fn on(self, hand: CornerSide) -> Option<SideRoad> {
        match hand {
            CornerSide::Right => self.right,
            CornerSide::Left => self.left,
        }
    }
}

/// Stable parcel identifier persisted in saves and referenced by buildings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ParcelId(u64);

impl ParcelId {
    /// Reserved non-parcel value used by explicit non-zoned buildings.
    pub const NONE: Self = Self(0);

    /// Creates a parcel id from its persisted integer representation.
    pub fn from_raw(value: u64) -> Self {
        Self(value)
    }

    /// Returns the persisted integer representation of this parcel id.
    pub fn raw(self) -> u64 {
        self.0
    }

    /// Returns true when this is the reserved non-parcel value.
    pub fn is_none(self) -> bool {
        self.0 == 0
    }
}

/// Authored parcel or cell-derived lot used as building-spawn authority.
#[derive(Clone, Debug)]
pub struct ZoningParcel {
    id: ParcelId,
    edge_idx: usize,
    side: i8,
    frontage_center_t: f32,
    frontage_m: f32,
    depth_m: f32,
    zone_profile_runtime_id: u16,
    occupied_building: Option<usize>,
    cell_lot: Option<CellLot>,
    corner_roads: CornerRoads,
    // Times a building has been cleared from this parcel. Mixed into spawn asset and colour
    // scheme selection so redeveloping a plot can draw a different valid asset and colour
    // instead of repeating the one the player just demolished.
    build_generation: u32,
    front_center: Vector2,
    center: Vector2,
    tangent: Vector2,
    normal: Vector2,
    corners: [Vector2; 4],
    aabb_min: Vector2,
    aabb_max: Vector2,
}

impl ZoningParcel {
    /// Returns the stable parcel id.
    pub fn id(&self) -> ParcelId {
        self.id
    }

    /// Returns the road edge this parcel fronts.
    pub fn edge_idx(&self) -> usize {
        self.edge_idx
    }

    /// Returns the side of the road this parcel occupies: `1` or `-1`.
    pub fn side(&self) -> i8 {
        self.side
    }

    /// Returns the center `t` coordinate of the parcel frontage on its road edge.
    pub fn frontage_center_t(&self) -> f32 {
        self.frontage_center_t
    }

    /// Returns the frontage width in metres.
    pub fn frontage_m(&self) -> f32 {
        self.frontage_m
    }

    /// Returns the parcel depth in metres.
    pub fn depth_m(&self) -> f32 {
        self.depth_m
    }

    /// Returns the assigned zoning-profile runtime id, or `0` for free/unzoned parcels.
    pub fn zone_profile_runtime_id(&self) -> u16 {
        self.zone_profile_runtime_id
    }

    /// Returns the occupied building index when a private zoned building claims this parcel.
    pub fn occupied_building(&self) -> Option<usize> {
        self.occupied_building
    }

    /// Returns true when no building currently claims this parcel.
    pub fn is_available(&self) -> bool {
        self.occupied_building.is_none()
    }

    /// Returns the canonical coverage for a cell-derived lot; authored parcels have none.
    pub(crate) fn cell_lot(&self) -> Option<CellLot> {
        self.cell_lot
    }

    /// Returns the roads along a cell lot's sides (`ZONE-15`); none for an authored parcel.
    pub fn corner_roads(&self) -> CornerRoads {
        self.corner_roads
    }

    /// Restores a loaded cell lot's side streets (`ZONE-15`).
    pub(crate) fn set_corner_roads(&mut self, roads: CornerRoads) {
        self.corner_roads = roads;
    }

    pub(super) fn set_cell_lot(&mut self, lot: CellLot) {
        self.cell_lot = Some(lot);
    }

    /// Returns how many times this parcel has been redeveloped.
    ///
    /// Read-only during parallel spawn candidate evaluation, so selection stays deterministic
    /// without a shared counter. A world reload restores it rather than restarting it.
    pub fn build_generation(&self) -> u32 {
        self.build_generation
    }

    /// Returns the world-space center of the parcel frontage line.
    pub fn front_center(&self) -> Vector2 {
        self.front_center
    }

    /// Returns the world-space center of the parcel rectangle.
    pub fn center(&self) -> Vector2 {
        self.center
    }

    /// Returns the unit vector along the road frontage.
    pub fn tangent(&self) -> Vector2 {
        self.tangent
    }

    /// Returns the unit vector pointing from the road into the parcel.
    pub fn normal(&self) -> Vector2 {
        self.normal
    }

    /// Returns parcel corners in front-left, front-right, rear-right, rear-left order.
    pub fn corners(&self) -> [Vector2; 4] {
        self.corners
    }

    /// Returns the minimum XZ corner of the parcel AABB.
    pub fn aabb_min(&self) -> Vector2 {
        self.aabb_min
    }

    /// Returns the maximum XZ corner of the parcel AABB.
    pub fn aabb_max(&self) -> Vector2 {
        self.aabb_max
    }

    pub(crate) fn set_zone_profile_runtime_id(&mut self, runtime_id: u16) {
        self.zone_profile_runtime_id = runtime_id;
    }

    pub(crate) fn set_occupied_building(&mut self, building_idx: Option<usize>) {
        self.occupied_building = building_idx;
    }

    pub(crate) fn advance_build_generation(&mut self) {
        self.build_generation = self.build_generation.wrapping_add(1);
    }

    pub(crate) fn set_build_generation(&mut self, generation: u32) {
        self.build_generation = generation;
    }

    pub(crate) fn replace_geometry(&mut self, geometry: ParcelGeometry) {
        self.edge_idx = geometry.edge_idx;
        self.side = geometry.side;
        self.frontage_center_t = geometry.frontage_center_t;
        self.frontage_m = geometry.frontage_m;
        self.depth_m = geometry.depth_m;
        self.front_center = geometry.front_center;
        self.center = geometry.center;
        self.tangent = geometry.tangent;
        self.normal = geometry.normal;
        self.corners = geometry.corners;
        self.aabb_min = geometry.aabb_min;
        self.aabb_max = geometry.aabb_max;
        self.corner_roads = geometry.corner_roads;
    }

    /// Constructs a detached parcel value, including for non-mutating feasibility checks.
    pub(crate) fn new(
        id: ParcelId,
        geometry: ParcelGeometry,
        zone_profile_runtime_id: u16,
    ) -> Self {
        Self {
            id,
            edge_idx: geometry.edge_idx,
            side: geometry.side,
            frontage_center_t: geometry.frontage_center_t,
            frontage_m: geometry.frontage_m,
            depth_m: geometry.depth_m,
            zone_profile_runtime_id,
            occupied_building: None,
            cell_lot: None,
            corner_roads: geometry.corner_roads,
            build_generation: 0,
            front_center: geometry.front_center,
            center: geometry.center,
            tangent: geometry.tangent,
            normal: geometry.normal,
            corners: geometry.corners,
            aabb_min: geometry.aabb_min,
            aabb_max: geometry.aabb_max,
        }
    }
}

/// Geometry for a parcel that has been projected onto a road edge.
#[derive(Clone, Copy, Debug)]
pub struct ParcelGeometry {
    /// Road edge index that owns the parcel frontage.
    pub edge_idx: usize,
    /// Road side: `1` or `-1`.
    pub side: i8,
    /// Center `t` coordinate along the road edge.
    pub frontage_center_t: f32,
    /// Parcel frontage width in metres.
    pub frontage_m: f32,
    /// Parcel depth in metres.
    pub depth_m: f32,
    /// World-space center of the parcel frontage line.
    pub front_center: Vector2,
    /// World-space center of the parcel rectangle.
    pub center: Vector2,
    /// Unit vector along the road frontage.
    pub tangent: Vector2,
    /// Unit vector pointing from the road into the parcel.
    pub normal: Vector2,
    /// Corners in front-left, front-right, rear-right, rear-left order.
    pub corners: [Vector2; 4],
    /// Minimum XZ corner of the parcel AABB.
    pub aabb_min: Vector2,
    /// Maximum XZ corner of the parcel AABB.
    pub aabb_max: Vector2,
    /// Roads along a cell lot's sides (`ZONE-15`); none for an authored parcel.
    pub corner_roads: CornerRoads,
}

/// Reason a parcel placement request was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParcelPlacementError {
    /// The selected profile id was not present in the zoning-profile registry.
    UnknownProfile,
    /// No buildable road edge was close enough to attach the requested parcel.
    NoRoadAttachment,
    /// The projected frontage would extend beyond the road edge ends.
    FrontageOutOfBounds,
    /// The requested parcel dimensions are outside the supported first-slice edit range.
    InvalidDimensions,
    /// The requested drag-run gap is outside the supported first-slice edit range.
    InvalidGap,
    /// The requested rectangle overlaps an existing parcel.
    OverlapsExistingParcel,
    /// The requested rectangle overlaps another road-owned corridor.
    OverlapsRoad,
    /// One or more parcel corners would sit outside the authored world extent.
    OutsideWorld,
}
