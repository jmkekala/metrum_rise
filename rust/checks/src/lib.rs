// SPDX-License-Identifier: GPL-3.0-or-later

//! Holds this package's rule: its tests and benchmarks run on the simulation as it ships.
//!
//! Cargo turns a feature on for every target of one command. Built together with the unit tests,
//! the simulation would carry their hooks, and a benchmark would time them. Debug builds may, so
//! that one `cargo clippy --workspace --all-targets` checks everything.

#[cfg(not(debug_assertions))]
const _: () = assert!(
    !metrum_rise_sim::TEST_SUPPORT,
    "benchmarks need the simulation without its test hooks: run cargo with -p metrum_rise_checks"
);
