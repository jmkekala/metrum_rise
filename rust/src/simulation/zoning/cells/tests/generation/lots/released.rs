// SPDX-License-Identifier: GPL-3.0-or-later

//! A demolished building's lot returns to free paint (`ZONE-22`): its cells are cut again with
//! the free cells beside them, empty lots stay as they are, the demolition's undo takes the new
//! cut away, and the road tool's copy of the cells follows the release.

use super::runs::{cut, frontage, sizes};
use super::*;
use crate::simulation::zoning::ParcelId;
use crate::simulation::zoning::cells::{CellStore, SharedMaps};

// Five cells 3 deep with the commercial sizes 1x1 to 4x4 and one-cell lots at columns 0, 2 and
// 4 alone (ids 1, 2 and 3): a kiosk at column 2 between the free cells 1 and 3.
fn kiosk_between_free_cells() -> (RegionGraph, ZoningSystem, Vec<CellLotSize>) {
    let shapes = sizes(&[(1, 1), (2, 2), (3, 3), (4, 4)]);
    let (graph, mut zoning) = frontage(0.0, 0.0, 5, 3, extent());
    zoning.derive_cell_lots(&graph, extent(), &shapes, |corners, _| {
        let bounds = CellBounds::from_points(*corners);
        let first = (bounds.min.x / 10.0).round() as i32;
        let width = ((bounds.max.x - bounds.min.x) / 10.0).round() as i32;
        width != 1 || ![0, 2, 4].contains(&first)
    });
    assert_eq!(cut(&zoning, 0.0), [(0, 1, 1), (2, 1, 1), (4, 1, 1)]);
    (graph, zoning, shapes)
}

// The bar of the row: the demolished kiosk's cell and the two free cells beside it, three front
// cells of the sizes 1 to 4, take one 3-wide lot; the lots at both ends stay. The demolition's
// undo takes that lot away and returns the kiosk's, refused while a building stands on it.
#[test]
fn a_released_kiosk_lot_joins_the_free_cells_beside_it_and_its_undo_takes_the_cut_away() {
    let (graph, mut zoning, shapes) = kiosk_between_free_cells();
    assert!(zoning.occupy_parcel(2, 0));
    let mut undo = zoning.capture_cell_lot_removal_undo(2).unwrap();
    let layout = zoning.parcel_layout_revision();
    assert!(zoning.vacate_parcel(2));
    assert!(zoning.parcels.get(ParcelId::from_raw(2)).is_none());
    assert_ne!(zoning.parcel_layout_revision(), layout);
    assert!(
        zoning.has_dirty_cell_lots(),
        "the released cells await a lot service"
    );
    zoning.derive_cell_lots(&graph, extent(), &shapes, |_, _| false);
    assert_eq!(cut(&zoning, 0.0), [(0, 1, 1), (4, 1, 1), (1, 3, 3)]);

    zoning.seal_cell_lot_removal_undo(&mut undo);
    assert!(zoning.can_restore_cell_lot_removal_undo(&undo));
    assert!(zoning.occupy_parcel(4, 1));
    assert!(
        !zoning.can_restore_cell_lot_removal_undo(&undo),
        "a building on the cut lot refuses the undo"
    );
    assert!(zoning.clear_parcel_occupancy(4));
    assert!(zoning.can_restore_cell_lot_removal_undo(&undo));
    zoning.restore_cell_lot_removal_undo(undo);
    assert_eq!(cut(&zoning, 0.0), [(0, 1, 1), (2, 1, 1), (4, 1, 1)]);
    assert!(
        zoning.has_dirty_cell_lots(),
        "the cut lot's other cells derive again"
    );
}

// A demolished house beside an empty, never built lot: its cells are cut again alone, the empty
// lot stays as it was, though the two together would take one lot of the larger size.
#[test]
fn a_released_lot_leaves_the_empty_lot_beside_it_as_it_was() {
    let shapes = sizes(&[(3, 2), (6, 2)]);
    let (graph, mut zoning) = frontage(0.0, 0.0, 6, 2, extent());
    zoning.derive_cell_lots(&graph, extent(), &shapes, |corners, _| {
        let bounds = CellBounds::from_points(*corners);
        bounds.max.x - bounds.min.x > 31.0
    });
    assert_eq!(cut(&zoning, 0.0), [(0, 3, 2), (3, 3, 2)]);
    let empty = zoning.parcels.get(ParcelId::from_raw(2)).unwrap().clone();
    assert!(zoning.occupy_parcel(1, 0));
    // A road edit's removal keeps the lot for the edit to take.
    assert!(zoning.clear_parcel_occupancy(1));
    assert!(zoning.parcels.get(ParcelId::from_raw(1)).is_some());
    assert!(zoning.occupy_parcel(1, 0));
    assert!(zoning.vacate_parcel(1));
    zoning.derive_cell_lots(&graph, extent(), &shapes, |_, _| false);
    assert_eq!(cut(&zoning, 0.0), [(3, 3, 2), (0, 3, 2)]);
    let after = zoning.parcels.get(ParcelId::from_raw(2)).unwrap();
    assert_eq!(
        (after.cell_lot(), after.corners()),
        (empty.cell_lot(), empty.corners())
    );
}

// The road tool's persistent copy of the cell store follows a release through the journal.
#[test]
fn the_views_copy_follows_a_release() {
    let (_, mut zoning, _) = kiosk_between_free_cells();
    assert!(zoning.occupy_parcel(2, 0));
    let mut view: CellStore<SharedMaps> = CellStore::copy_of(&zoning.cells);
    zoning.cells.clear_journal();
    assert!(zoning.vacate_parcel(2));
    assert_ne!(view.state_digest(), zoning.cells.state_digest());
    view.follow(&mut zoning.cells);
    assert_eq!(view.state_digest(), zoning.cells.state_digest());
}
