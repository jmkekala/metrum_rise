// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `open_tests` that other test modules use too.

use crate::nodes::sim::city_tests::parcel_book::fixtures::{commit, zone};
use crate::nodes::sim::core::SimCore;
use crate::simulation::core::config::WorldConfig;
use crate::simulation::economy::city_books::CityTreasury;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;

pub(super) const HOUSES: LineValue = LineValue::Land(LandUse::ResidentialLow);

// Round U2c's town on a flat world of 6,144 m (cell and chunk lines every 512 m from x = -3,072
// m): a street of 400 m along z = 100 m from x = -2,900 m, its north side zoned from x = -2,850
// to -2,780 m, and `n` streets of 200 m from x = 400 to 600 m, 350 m apart, each zoned on its
// north side: about 3 km east of the first, past what a stroke on it can read (its zoning's box
// grown by four cells, x up to 0) but within the copy by the window rule's reach (ten cells
// about the region's; before round U4c the drag's region grown by rule 7's bound and five cells).
pub(super) fn background_town(n: usize) -> SimCore {
    let mut core = SimCore {
        treasury: CityTreasury::new(1.0e9),
        ..SimCore::new(WorldConfig::new(6144.0, 6144.0, 40.0, 10.0))
    };
    core.benchmark_mode = false;
    core.precompute_road_mesh_data();
    commit(&mut core, (-2900.0, 100.0), (-2700.0, 100.0));
    commit(&mut core, (-2700.0, 100.0), (-2500.0, 100.0));
    for k in 0..n {
        let z = -2800.0 + 350.0 * k as f32;
        commit(&mut core, (400.0, z), (600.0, z));
        assert!(zone(&mut core, HOUSES, (420.0, z + 8.0), (580.0, z + 8.0)), "{k}");
    }
    assert!(zone(&mut core, HOUSES, (-2850.0, 108.0), (-2780.0, 108.0)));
    core.adopt_book_and_seal_take();
    core
}
