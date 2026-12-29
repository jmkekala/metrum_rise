// SPDX-License-Identifier: GPL-3.0-or-later

//! Spatial grid subsystems: smoke, noise and the generic grid primitive.
//!
//! All grids use [`data_grid::DataGrid<T>`] as their storage primitive — a flat `Vec<T>`
//! with row-major indexing.
//!
//! The simulation runs smoke and noise as one rolling sweep per day ([`sweep`]).

/// Generic 2D data grid primitive.
pub mod data_grid;
/// Noise of the day's traffic and of workplaces.
pub mod noise;
/// Smoke of workplaces.
pub mod pollution;
/// The day-long rolling sweep of smoke and noise.
pub mod sweep;

// The cells of an axis of `cells` whose centres lie from `first` to `last`, in cells.
fn cells_between(first: f32, last: f32, cells: usize) -> std::ops::Range<usize> {
    let start = first.ceil().max(0.0) as usize;
    let end = (last.floor() + 1.0).max(0.0) as usize;
    start.min(cells)..end.min(cells)
}
