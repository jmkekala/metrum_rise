// SPDX-License-Identifier: GPL-3.0-or-later

//! Per-asset manifest (`asset.toml`) schema and validation API.
//!
//! Every imported asset ships with one manifest describing its class, dimensions,
//! meshes, anchors, and class-specific gameplay metadata. The implementation is
//! split by ownership while this module preserves the established public API.

mod appearance;
pub(crate) mod building;
mod character;
pub(crate) mod door_steps;
mod doors;
pub(crate) mod line;
pub(crate) mod geometry;
pub(crate) mod grave_row;
mod model;
pub(crate) mod pile_bed;
pub(crate) mod passage;
mod plot_need;
mod pull_over;
pub(crate) mod validation;
mod vehicle;
pub(crate) mod walls;
pub(crate) mod windows;
mod yard_hedge;
mod yard_planting;
pub(crate) mod yard_prop;

pub use appearance::{BuildingAppearance, ColourScheme, MaterialOverride, SpawnAppearance};
pub use building::{
    BuildingData, BuildingExtractorData, BuildingFieldData, CornerSide, PlacementMode, ZoneClass,
};
pub use character::{ArchetypeFamily, CharacterData, SkinVariant};
pub use grave_row::{
    GRAVE_BEDS_MAX, GRAVE_WALK_M, GRAVES_A_ROW, GRAVES_MAX, GraveBed, GraveKind, GraveLines,
    GraveRow, PropGraveRow, grave_count, grave_props, plan_grave_rows, shown_rows,
};
pub(crate) use grave_row::{CemeteryFault, bed_cell, cemetery_rule, is_hearse_bay};
pub use line::{GateHand, LineCutout, LineFamily, LineGate, LineRole, PropLine, family_issues, family_of};
pub use doors::{DOOR_WALL_TOLERANCE_M, LoadingDoor, MAIN_ENTRANCE, wall_distance};
pub use model::{
    Anchor, AnchorStreet, AnchorType, AssetClass, AssetManifest, BayStand, LodEntry, MeshPart, PASSAGE_EAVES_MARGIN_M,
    Passage, PropData, SiteSurface, SiteSurfaceEdge, SiteSurfaceMaterial, SnapMode, TerrainBehavior,
};
pub(crate) use pile_bed::{landing_rule, plan_pile, pile_fault, shown_stacks};
pub use pile_bed::{LOG_STACK_KG, LOG_STACKS_MAX, PileBed, PropLogStack, StackFill};
pub use plot_need::{PlotNeed, ZONE_CELL_MM};
pub use pull_over::{PULL_OVER_WIDTH_M, PullOver};
pub use vehicle::{
    BodyClass, DoorRow, DoorSide, LampColour, LampGroup, LampPosition, MAX_PAINTS, MAX_WHEELS,
    Side, VEHICLE_TIERS, VehicleClass, VehicleData, VehicleDoor, VehicleFamily, VehicleLamp,
    VehiclePaint, VehicleVariant, VehicleWheel,
};
pub(crate) use vehicle::{CargoRule, MAX_TOWED, check_coupling_point};
pub use windows::AssetWindows;
pub use yard_hedge::{
    FRONT_INSET_M, LotEdge, YardHedge, YardHedgeKind, YardHedgeRow, YardLot, cut_row, cut_row_least, plan_yard_hedge,
    structure_footprint,
};
pub(crate) use yard_hedge::plan_rectangle;
pub use yard_planting::{YardPlantKind, YardPlanting};
pub(crate) use yard_prop::id_ok;
pub use yard_prop::{LotSlot, LotUse, PropYard, YARD_LAMP_MAX_M, YardKind, YardLamp, YardUse};

#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod tests;
