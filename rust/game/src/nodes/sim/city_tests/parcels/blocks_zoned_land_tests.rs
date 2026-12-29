// SPDX-License-Identifier: GPL-3.0-or-later

//! `simulation::parcels::blocks::zoned::land_tests` in a whole city.

use crate::nodes::sim::city_tests::parcel_book::fixtures::{fill, grid_city};
use crate::simulation::parcels::blocks::BlockLand;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;

/// The plain case equals the overlay on every free parcel of the grid city's nine closed blocks
/// zoned for houses (the shapes built parcels take, their fronts on the blocks' rings), and at
/// least 95 % of those inside closed land are answered with no overlay.
#[test]
fn the_plain_case_answers_the_grid_citys_parcels() {
    let mut core = grid_city();
    for x in [-100.0, 0.0, 100.0] {
        for z in [-100.0, 0.0, 100.0] {
            fill(&mut core, LineValue::Land(LandUse::ResidentialLow), x, z);
        }
    }
    core.adopt_book_and_seal_take();
    let book = &core.parcels;
    let store = book.store();
    let (mut total, mut inside, mut plain) = (0usize, 0usize, 0usize);
    for (key, _) in book.painted_blocks() {
        if book.block(key).is_none_or(|b| b.land != BlockLand::Closed) {
            continue;
        }
        for parcel in book.free_parcels(key) {
            let polygon = book.to_world(key, &parcel.polygon).expect("the block's frame");
            let [(fast, ran), (overlay, _)] = store.closed_land_both(&polygon);
            assert_eq!(fast, overlay, "block {key}: {polygon:?}");
            total += 1;
            inside += usize::from(fast);
            plain += usize::from(fast && ran == 0);
        }
    }
    eprintln!("PA44c grid city: {total} parcels in closed blocks, {inside} inside, {plain} with no overlay");
    assert!(total >= 72, "{total} parcels");
    assert!(plain * 100 >= inside * 95, "{plain} of {inside} with no overlay");
}
