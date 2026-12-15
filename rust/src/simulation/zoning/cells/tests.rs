// SPDX-License-Identifier: GPL-3.0-or-later

//! Cell geometry, sparse spatial lookup, selection and atomic painting regressions.

mod reservations;

use super::*;
use glam::DVec2;

fn rectangular_cells(width: i32, depth: i32) -> (CellStore, u64) {
    let mut store = CellStore::default();
    let grid = store.register_frame(GridFrame::new(DVec2::ZERO, DVec2::X, 10.0).unwrap());
    for x in 0..width {
        for y in 0..depth {
            assert!(store.insert(CellKey { grid, x, y }));
        }
    }
    (store, grid)
}
