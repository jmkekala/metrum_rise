// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `row_tests` that other test modules use too.

use crate::assets::test_pack::{doors_entries, kuopio_rowhouse_2, town_entries_with_kiosk};
use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::ROW;

/// The Kuopio pack's row house 2 (one entrance for four dwellings, the old form).
pub(crate) const ROW_2: &str = "kuopio:building.residential.rowhouse_2";

/// The doors pack's row house 1 (six entrances, one a dwelling, the new form).
pub(crate) const DOORS_ROW: &str = "kuopio-doors:building.residential.rowhouse_1";

/// Every row house the recipe is proven on.
pub(crate) const ROWS: [&str; 3] = [ROW, ROW_2, DOORS_ROW];

/// The frozen stock with its kiosk, the Kuopio pack's row house 2 and the doors pack's row house
/// (its other assets left out, so the stock's houses, shops and factories are the frozen pack's):
/// the registry of the row houses' tests.
pub(crate) fn row_entries() -> Vec<(String, crate::assets::AssetManifest, String)> {
    let mut entries = town_entries_with_kiosk().unwrap();
    entries.push(kuopio_rowhouse_2());
    let doors = doors_entries().unwrap().into_iter();
    entries.extend(doors.filter(|(pack, m, _)| m.qualified_id(pack) == DOORS_ROW));
    entries
}
