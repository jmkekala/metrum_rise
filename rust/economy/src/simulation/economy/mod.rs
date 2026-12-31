// SPDX-License-Identifier: GPL-3.0-or-later

//! Economic simulation foundations: explicit households, agent movement, and
//! live economy-pressure counters.
//!
//! [`agents::AgentSystem`] owns movement and transit state in Structure-of-Arrays
//! form. [`households::HouseholdSystem`] owns the first-pass building-centric
//! household economy loop with explicit household budgets, replenishment, and
//! work/home planning. [`logistics::ShipmentSystem`] owns batched building-level
//! freight reservations and delayed deliveries between suppliers, stores, and
//! `OWA` border terminals.
//!
//! [`demand::DemandSystem`] owns growth pressure, household admission and removal,
//! and private building selection from eligible zoned land and authored assets.

pub use metrum_rise_sim::simulation::economy::{
    accessibility, definitions, electricity, reduction, resource_totals, schools,
};

pub mod agents;
#[cfg(test)]
mod balance_tests;
pub mod building_lifecycle;
pub mod city_books;
pub(crate) mod customers;
pub mod demand;
pub(crate) mod fetches;
pub mod fiscal;
pub mod graveyards;
pub mod hiring;
pub mod hospitals;
pub mod households;
pub mod logistics;
pub(crate) mod operation;
