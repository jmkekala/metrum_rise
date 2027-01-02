// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot node wrappers — the bridge between GDScript and the Rust simulation.
//!
//! [`simulation_node::SimulationNode`] exposes all `#[func]` API methods called by GDScript.
//! It owns all simulation subsystems and drives the tick loop from Godot's `_process` callback.
//!
//! **Do not add simulation logic here.** All game-state decisions belong in `simulation/`.
//! This module is thin glue: marshal data in, call into Rust, marshal results out.

pub mod asset_authoring;
pub mod asset_document;
pub mod asset_files;
mod atmosphere;
mod building_texture_mask;
pub mod camera_node;
pub mod debug_bridge;
pub mod garbage_view;
pub mod litter_field;
pub mod lod_policy;
pub mod music_files;
pub mod road_wording;
pub mod save_files;
pub mod sign_board;
pub mod sim;
pub mod simulation_node;
pub mod stream_node;
pub mod vegetation_options;
