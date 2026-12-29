// SPDX-License-Identifier: GPL-3.0-or-later

//! `simulation::parcels::frontage::tests::sweeps_fixtures` in a whole city.

use crate::simulation::parcels::blocks::RoadBlocks;

/// The block maker's blocks of the layouts, and of the city and Kuopio when their variables
/// are set (`game_block_sets`).
pub(crate) fn game_blocks() -> Vec<(String, RoadBlocks)> {
    crate::nodes::sim::city_tests::parcels::blocks_reach_fixtures::game_block_sets()
}
