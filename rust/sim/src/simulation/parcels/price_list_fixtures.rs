// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `price_list` that other test modules use too.

#[cfg(test)]
use crate::simulation::network::roadbed::RoadbedSystem;
#[cfg(test)]
use crate::simulation::parcels::blocks::{RoadBlock, blocks_from_roads};
#[cfg(test)]
use crate::simulation::parcels::blocks::bench::{CityRoads, lay_out};
#[cfg(test)]
use std::path::Path;

#[cfg(test)]
// The benchmark city's blocks (`PARCEL_BLOCKS_CITY`) from nothing, as the block store's
// benchmark makes them; their count and defects printed under `tag`.
pub(super) fn city_blocks(tag: &str) -> Vec<RoadBlock> {
    let city = std::env::var_os("PARCEL_BLOCKS_CITY").expect("PARCEL_BLOCKS_CITY names a file");
    let city = CityRoads::read(Path::new(&city)).expect("the file of city roads");
    let mut graph = city.graph.clone();
    lay_out(&mut graph);
    let mut roadbed = RoadbedSystem::new(512.0);
    roadbed.compile_dirty(&graph);
    let made = blocks_from_roads(&graph, &roadbed, &city.world);
    eprintln!(
        "{tag} blocks {} defects {}",
        made.blocks.len(),
        made.defects.len()
    );
    made.blocks
}
