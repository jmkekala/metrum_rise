// SPDX-License-Identifier: GPL-3.0-or-later

//! `simulation::parcels::frontage::tests::landing` in a whole city.

use crate::nodes::sim::city_tests::parcels::frontage_sweeps_fixtures::game_blocks;
use crate::simulation::parcels::frontage::tests::landing_fixtures::{RULES, Run, grow, print};
use crate::simulation::parcels::frontage::tests::sweeps_fixtures::zoning_by;
use crate::simulation::parcels::land_use::LandUse;
use rayon::prelude::*;

/// The block maker's sets (the town with bends; the benchmark city when `PARCEL_CITY_ROADS`
/// names its roads), every block zoned whole with one land use, grown to full under each rule.
#[test]
#[ignore = "the landing cut's record (PARCEL-28); PARCEL_CITY_ROADS names the benchmark city's roads"]
fn the_landing_cut_on_the_game_sets() {
    let sets = game_blocks();
    let patterns: [(LandUse, crate::simulation::parcels::frontage::tests::sweeps_fixtures::Pattern); 3] = [
        (LandUse::ResidentialLow, |_, l| vec![(0, l, 0)]),
        (LandUse::CommercialLow, |_, l| vec![(0, l, 2)]),
        (LandUse::IndustrialLow, |_, l| vec![(0, l, 3)]),
    ];
    for (set, blocks) in sets
        .iter()
        .filter(|(name, _)| name.contains("bends") || name.contains("city"))
    {
        for (u, pattern) in patterns {
            for rule in RULES {
                let all = crate::thread_pools::install(|| {
                    (blocks.blocks.par_iter())
                        .filter_map(|b| grow(b, &zoning_by(b, pattern), u, rule))
                        .reduce(Run::default, Run::add)
                });
                print(set, u, rule, &all);
            }
        }
    }
}
