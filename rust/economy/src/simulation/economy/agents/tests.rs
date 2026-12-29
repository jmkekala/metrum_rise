// SPDX-License-Identifier: GPL-3.0-or-later

//! Agent movement, routing, traffic, and congestion tests.

use super::*;
use crate::assets::AssetManifest;
use crate::assets::asset::{Anchor, AnchorType, BuildingData, MeshPart, PlacementMode, ZoneClass};
use crate::simulation::buildings::allocator::{Building, BuildingAllocator, BuildingEntrance};
use crate::simulation::core::time::test_clock;
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::{Edge, RegionGraph};
use crate::simulation::network::types::{EdgeClass, NodeType, TransitFlags, TransitType};
use crate::simulation::pathing::cch::CchGraph;
use crate::simulation::zoning::ZoneType;
use godot::prelude::{Vector2, Vector3};

mod combination;
mod crossing;
mod cycling;
mod joining;
mod departure;
mod freight_yards;
pub(super) mod parking_fixtures;
pub(super) mod parking;
mod parking_answers;
mod parking_candidates;
mod detach;
mod junctions;
mod lane_dynamics;
mod route_preview;
mod support;
mod traffic_count;
mod trip_failures;
mod trips;
mod turn_lanes;
mod u_turns;
mod vehicle_flow;
mod walk_home;
mod walk_witness;
mod walker_crowds;
