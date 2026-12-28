// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `open_tests` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::simulation::core::config::WorldConfig;
use crate::simulation::economy::city_books::CityTreasury;
use crate::simulation::parcels::book::fixtures::commit;
use crate::simulation::parcels::frontage::LineValue;

// The main street of the open town: along z = 100 m from x = -800 to 800 m, across the world
// cell lines x = -512, 0 and 512 m.
pub(super) const STREET_Z: f32 = 100.0;

pub(super) const SOUTH_Z: f32 = STREET_Z - 8.0;

/// The game's core on a flat world of 2,048 m (cell lines at -1,024, -512, 0, 512 and 1,024 m)
/// with one street of 1,600 m along z = 100 m, committed in pieces of 200 m, and a side street
/// north from it at x = 100 m: all of it open land, no closed block.
pub(crate) fn open_town() -> SimCore {
    let mut core = SimCore {
        treasury: CityTreasury::new(1.0e9),
        ..SimCore::new(WorldConfig::new(2048.0, 2048.0, 40.0, 10.0))
    };
    core.benchmark_mode = false;
    core.precompute_road_mesh_data();
    for x in (-800..800).step_by(200) {
        commit(&mut core, (x as f32, STREET_Z), (x as f32 + 200.0, STREET_Z));
    }
    commit(&mut core, (100.0, STREET_Z), (100.0, STREET_Z + 200.0));
    core.adopt_book_and_seal_take();
    core
}

// One line step through the game's path (`SimCore::zone_stretch`): the stretch of the street
// side nearest `from`, from `from`'s place on it to `to`'s. False when nothing was zoned.
pub(super) fn zone(core: &mut SimCore, value: LineValue, from: (f32, f32), to: (f32, f32)) -> bool {
    crate::simulation::parcels::book::fixtures::zone(core, value, from, to)
}

/// The south side of the main street zoned from x = -650 to 650 m in six steps that meet end to
/// end (a stretch whose far point lies past a cell line ends where its large land's side ends,
/// on the line): one zoning of 1,300 m, over the bound of rule 7.
pub(crate) fn zone_over_the_bound(core: &mut SimCore, value: LineValue) {
    for (a, b) in [
        (-650.0, -500.0),
        (-300.0, -520.0),
        (-300.0, 5.0),
        (300.0, -5.0),
        (300.0, 520.0),
        (650.0, 505.0),
    ] {
        assert!(zone(core, value, (a, SOUTH_Z), (b, SOUTH_Z)), "{a} to {b}");
    }
}
