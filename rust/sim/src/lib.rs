// SPDX-License-Identifier: GPL-3.0-or-later

// Fixtures and test hooks, public only so that the crate above can use them, need no docs.
#![cfg_attr(not(any(test, feature = "test-support")), warn(missing_docs))]
// Most items are public only for the bridge, and their docs name the private parts they rest on.
#![allow(rustdoc::private_intra_doc_links)]
//! Metrum Rise's simulation: everything below the Godot bridge (`metrum_rise::nodes`).

pub mod assets;
pub mod config;
pub mod debug;
pub mod simulation;
pub mod thread_pools;
pub mod utils;

/// Whether this build carries the fixtures and hooks of the feature `test-support`; false in
/// everything that ships or is timed.
pub const TEST_SUPPORT: bool = cfg!(feature = "test-support");
