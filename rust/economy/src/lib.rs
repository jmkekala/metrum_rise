// SPDX-License-Identifier: GPL-3.0-or-later

// Fixtures and test hooks, public only so that the crate above can use them, need no docs.
#![cfg_attr(not(any(test, feature = "test-support")), warn(missing_docs))]
// Most items are public only for the bridge, and their docs name the private parts they rest on.
#![allow(rustdoc::private_intra_doc_links)]
//! Metrum Rise's live economy: people, households, businesses, freight, parking and saves.

pub mod simulation;

pub use metrum_rise_sim::{assets, config, debug};
pub(crate) use metrum_rise_sim::{debug_log, thread_pools, traffic_log, utils};
#[cfg(any(test, feature = "test-support"))]
pub(crate) use metrum_rise_sim::{exact_fingerprint, exact_hash_fields};
