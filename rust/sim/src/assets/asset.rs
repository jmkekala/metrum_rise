// SPDX-License-Identifier: GPL-3.0-or-later

//! Per-asset manifest (`asset.toml`) schema and validation API.
//!
//! Every imported asset ships with one manifest describing its class, dimensions,
//! meshes, anchors, and class-specific gameplay metadata. The implementation is
//! split by ownership while this module preserves the established public API.

mod appearance;
pub(crate) mod building;
mod character;
pub mod door_steps;
mod doors;
pub(crate) mod line;
pub mod geometry;
pub mod grave_row;
mod model;
pub mod pile_bed;
pub mod chimney;
pub mod passage;
mod plot_need;
mod pull_over;
pub mod validation;
mod vehicle;
pub mod walls;
pub(crate) mod windows;
mod yard_hedge;
mod yard_planting;
pub(crate) mod yard_prop;

pub use appearance::{BuildingAppearance, ColourScheme, MaterialOverride, SpawnAppearance};
pub use building::{
    BuildingData, BuildingExtractorData, BuildingFieldData, PlacementMode, ZoneClass,
};
pub use building::CornerSide;
pub use character::{ArchetypeFamily, CharacterData, SkinVariant};
pub use grave_row::{
    GRAVE_BEDS_MAX, GraveBed, GraveKind, GraveLines, GraveRow, plan_grave_rows, shown_rows,
};
pub use grave_row::{GRAVES_A_ROW, GRAVES_MAX, GRAVE_WALK_M, PropGraveRow, grave_count, grave_props};
pub use grave_row::CemeteryFault;
pub(crate) use grave_row::{bed_cell, cemetery_rule, is_hearse_bay};
pub use line::{GateHand, LineCutout, LineFamily};
pub use line::{LineGate, LineRole, PropLine, family_issues, family_of};
pub use doors::{DOOR_WALL_TOLERANCE_M, LoadingDoor, MAIN_ENTRANCE, wall_distance};
pub use model::{
    Anchor, AnchorType, AssetManifest, BayStand, LodEntry, MeshPart, SiteSurface, SiteSurfaceEdge,
    SiteSurfaceMaterial,
};
pub use model::{
    AnchorStreet, AssetClass, PASSAGE_EAVES_MARGIN_M, Passage, PropData, SnapMode, TerrainBehavior,
};
pub use model::{Chimney, ChimneyKind};
pub use pile_bed::shown_stacks;
pub(crate) use pile_bed::{landing_rule, pile_fault, plan_pile};
pub use pile_bed::PileBed;
pub use pile_bed::{LOG_STACKS_MAX, LOG_STACK_KG, PropLogStack, StackFill};
pub use plot_need::PlotNeed;
pub use plot_need::ZONE_CELL_MM;
pub use pull_over::PullOver;
pub use pull_over::PULL_OVER_WIDTH_M;
pub use vehicle::{
    BodyClass, LampGroup, VEHICLE_TIERS, VehicleClass, VehicleData, VehicleFamily, VehicleLamp,
    VehicleWheel,
};
pub use vehicle::{
    DoorRow, DoorSide, LampColour, LampPosition, MAX_PAINTS, MAX_WHEELS, Side, VehicleDoor,
    VehiclePaint, VehicleVariant,
};
pub use vehicle::MAX_TOWED;
pub(crate) use vehicle::{CargoRule, check_coupling_point};
pub use windows::AssetWindows;
pub use yard_hedge::{LotEdge, YardHedge, YardHedgeKind, structure_footprint};
pub use yard_hedge::{FRONT_INSET_M, YardHedgeRow, YardLot, cut_row, cut_row_least, plan_yard_hedge};
pub use yard_hedge::plan_rectangle;
pub use yard_planting::{YardPlantKind, YardPlanting};
pub(crate) use yard_prop::id_ok;
pub use yard_prop::{YARD_LAMP_MAX_M, YardKind, YardLamp};
pub use yard_prop::{LotSlot, LotUse, PropYard, YardUse};

#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod tests;
