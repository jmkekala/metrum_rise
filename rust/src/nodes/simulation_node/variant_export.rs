// SPDX-License-Identifier: GPL-3.0-or-later

//! Variant export helpers for `SimulationNode`.

mod economy;
mod terrain_patch;
mod water;
mod world;

pub(super) use economy::budget_ledger_entry_dict;
