// SPDX-License-Identifier: GPL-3.0-or-later

//! Building allocator placement, indexing, lifecycle, and demand tests.

use super::*;
use crate::assets::AssetManifest;
use crate::assets::asset::{Anchor, AnchorType, BuildingData, MeshPart, PlacementMode, ZoneClass};
#[cfg(test)]
use crate::simulation::core::config::WorldConfig;
#[cfg(any(test, feature = "test-support"))]
use crate::simulation::network::TransitNetwork;
#[cfg(test)]
use crate::simulation::network::types::VehicleFrontageAccess;
#[cfg(any(test, feature = "test-support"))]
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::zoning::ZoneType;
use godot::prelude::Vector2;
#[cfg(test)]
use godot::prelude::Vector3;

pub mod curved_yards_fixtures;
#[cfg(test)]
pub(crate) mod curved_yards;
#[cfg(test)]
mod entrances;
#[cfg(test)]
mod indexing;
#[cfg(test)]
mod lifecycle;
#[cfg(test)]
mod placement;
#[cfg(test)]
mod ramps;
#[cfg(test)]
mod runtime;
pub mod support;
