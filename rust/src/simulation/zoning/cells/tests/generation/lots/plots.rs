// SPDX-License-Identifier: GPL-3.0-or-later

//! A building keeps exactly its asset's plot (`ZONE-21`): the plot's place on a larger lot, the
//! trim, and the freed cells' new lots.

use super::runs::{cut, frontage, sizes};
use super::*;
use crate::simulation::zoning::ParcelId;
use crate::simulation::zoning::cells::{CellStore, SharedMaps};

// The kiosks' strip (`3.png`): 11 cells 3 deep with the commercial sizes 1x1 to 4x4, cut
// 3, 3, 3, 2 from the road's start at x = 0.
fn kiosk_strip() -> (RegionGraph, ZoningSystem, Vec<CellLotSize>) {
    let (graph, mut zoning) = frontage(0.0, 0.0, 11, 3, extent());
    let shapes = sizes(&[(1, 1), (2, 2), (3, 3), (4, 4)]);
    zoning.derive_cell_lots(&graph, extent(), &shapes, |_, _| false);
    assert_eq!(
        cut(&zoning, 0.0),
        [(0, 3, 3), (3, 3, 3), (6, 3, 3), (9, 2, 2)]
    );
    (graph, zoning, shapes)
}

// The lot of the `n`th lot cut (1-based ids rise from the run's low end), trimmed to a plot of
// `width` x `depth`; asserts the trim and returns the plot's first column.
fn trim(zoning: &mut ZoningSystem, graph: &RegionGraph, n: u64, width: usize, depth: usize) -> i32 {
    let parcel = zoning.parcels.get(ParcelId::from_raw(n)).unwrap().clone();
    let plot = zoning.building_plot(&parcel, width, depth, graph).unwrap();
    let lot = plot.trim.expect("a plot smaller than its lot trims it");
    let layout = zoning.parcel_layout_revision();
    assert!(zoning.trim_cell_lot(n, lot, plot.geometry));
    assert_ne!(zoning.parcel_layout_revision(), layout);
    assert!(zoning.has_dirty_cell_lots(), "the old lot derives again");
    let trimmed = zoning.parcels.get(ParcelId::from_raw(n)).unwrap();
    assert_eq!(trimmed.cell_lot(), Some(lot));
    assert_eq!(
        (trimmed.frontage_m(), trimmed.depth_m()),
        (10.0 * width as f32, 10.0 * depth as f32)
    );
    // The released cells keep their paint and no claim; the plot's cells keep the parcel's.
    for key in parcel.cell_lot().unwrap().cells() {
        let owner = zoning.cells.lot(key);
        let mine = lot.cells().any(|plot| plot == key);
        assert_eq!(owner, Some(if mine { n } else { 0 }), "{key:?}");
        assert_eq!(zoning.cells.profile(key), Some(1));
    }
    ((trimmed.aabb_min().x / 10.0).round()) as i32
}

// A kiosk (1x1) on the 3x3 lot between two lots stands at the lot's low end (neither neighbour
// is free paint); the two freed front cells take one 2x2 lot at the next derivation, and the
// cells behind the kiosk, reached by no road, stay free paint.
#[test]
fn a_kiosk_keeps_one_cell_of_its_lot_and_the_freed_front_cells_take_a_new_lot() {
    let (graph, mut zoning, shapes) = kiosk_strip();
    assert_eq!(trim(&mut zoning, &graph, 2, 1, 1), 3);
    zoning.derive_cell_lots(&graph, extent(), &shapes, |_, _| false);
    assert_eq!(
        cut(&zoning, 0.0),
        [(0, 3, 3), (3, 1, 1), (6, 3, 3), (9, 2, 2), (4, 2, 2)]
    );
    let free = zoning
        .cells
        .saved_cells()
        .iter()
        .filter(|&&(key, _)| zoning.cells.lot(key) == Some(0))
        .count();
    // Behind the kiosk, and the rows behind the new 2x2 lot and the strip's last 2x2 lot.
    assert_eq!(free, 2 + 2 + 2);
}

// Free paint beside the lot's low end alone puts the plot flush to its high end, so the freed
// cells join the free ones in one run; a plot that fills its lot, or a lot with free paint at
// both ends, keeps the low end or the whole lot.
#[test]
fn a_plot_stands_flush_to_the_end_without_free_paint_beside_it() {
    let (graph, mut zoning, shapes) = kiosk_strip();
    assert_eq!(trim(&mut zoning, &graph, 2, 1, 1), 3);
    // Lot 3 (columns 6 to 8): free paint at column 5, its high neighbour lot 4.
    assert_eq!(trim(&mut zoning, &graph, 3, 2, 2), 7);
    zoning.derive_cell_lots(&graph, extent(), &shapes, |_, _| false);
    // Columns 4 to 6 between the two plots take one 3x3 lot.
    assert_eq!(
        cut(&zoning, 0.0),
        [(0, 3, 3), (3, 1, 1), (7, 2, 2), (9, 2, 2), (4, 3, 3)]
    );
    let parcel = |n| zoning.parcels.get(ParcelId::from_raw(n)).unwrap();
    // Lot 4 is 2x2: a 2x2 plot fills it, a 3x3 does not fit (the caller refuses it).
    for (width, depth) in [(2, 2), (3, 3)] {
        let plot = zoning
            .building_plot(parcel(4), width, depth, &graph)
            .unwrap();
        assert_eq!(plot.trim, None);
        assert_eq!(
            format!("{:?}", plot.geometry),
            format!(
                "{:?}",
                crate::simulation::zoning::parcels::geometry_for_parcel(parcel(4))
            )
        );
    }
}

// An occupied lot is never trimmed, and a trim the road tool's persistent copy of the cell store
// follows through the store's journal.
#[test]
fn a_trim_refuses_an_occupied_lot_and_the_views_copy_follows_it() {
    let (graph, mut zoning, _) = kiosk_strip();
    let parcel = zoning.parcels.get(ParcelId::from_raw(1)).unwrap().clone();
    let plot = zoning.building_plot(&parcel, 1, 1, &graph).unwrap();
    assert!(zoning.occupy_parcel(1, 0));
    let cells = zoning.cells.state_digest();
    assert!(!zoning.trim_cell_lot(1, plot.trim.unwrap(), plot.geometry));
    assert_eq!(zoning.cells.state_digest(), cells);

    let mut view: CellStore<SharedMaps> = CellStore::copy_of(&zoning.cells);
    zoning.cells.clear_journal();
    trim(&mut zoning, &graph, 2, 1, 1);
    assert_ne!(view.state_digest(), zoning.cells.state_digest());
    view.follow(&mut zoning.cells);
    assert_eq!(view.state_digest(), zoning.cells.state_digest());
}
