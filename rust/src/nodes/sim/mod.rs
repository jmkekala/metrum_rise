// SPDX-License-Identifier: GPL-3.0-or-later

//! Simulation node submodules for modular Godot-Rust bridge organization.

// pub mod api; (Moved to simulation_node.rs for macro sanity)
pub mod benchmark;
pub mod bridge;
pub mod city_roads;
#[cfg(test)]
pub(crate) mod city_tests;
pub mod core;
mod cross_section;
pub mod editing;
pub mod game_cli;
/// The parcel paint tool's gesture in the running game, its commit and its undo (`PARCEL-09`).
pub(crate) mod paint;
pub mod query;
/// Rendering bridge sub-modules for Godot-Rust interaction.
pub mod render;
mod road_pockets;
pub(crate) mod roundabouts;
pub(crate) mod turning_circles;
pub mod road_tool;
pub mod save_load;
pub mod undo;
pub mod world_definition;
pub(crate) mod zebra;

