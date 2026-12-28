// SPDX-License-Identifier: GPL-3.0-or-later

// Fixtures and test hooks, public only so that the crate above can use them, need no docs.
#![cfg_attr(not(any(test, feature = "test-support")), warn(missing_docs))]
//! Metrum Rise's simulation: everything below the Godot bridge (`metrum_rise::nodes`).

pub mod assets;
pub mod config;
pub mod debug;
pub mod simulation;
pub mod thread_pools;
pub mod utils;
