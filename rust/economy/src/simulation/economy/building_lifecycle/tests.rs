// SPDX-License-Identifier: GPL-3.0-or-later

//! Building placement, removal and admission with the live stores.

use super::{BuildingLifecycle as _, BuildingLifecycleSteps as _};
use crate::assets::asset::ZoneClass;
use crate::simulation::buildings::allocator::tests::support::*;
use crate::simulation::buildings::allocator::{BuildingAllocator, LandId, LandKind};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::economy::agents::AgentSystem;
use crate::simulation::economy::definitions::load_runtime_economy_catalog;
use crate::simulation::economy::households::HouseholdSystem;
use crate::simulation::economy::logistics::ShipmentSystem;
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::zoning::{ZoneType, ZoningProfileRegistry};
use godot::prelude::Vector3;

mod admission;
mod demand_actions;
mod demand_selection;
mod maintenance;
mod support;
