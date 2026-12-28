// SPDX-License-Identifier: GPL-3.0-or-later

//! `simulation::parcels::blocks::tests::reach_fixtures` in a whole city.

use crate::simulation::parcels::blocks::{RoadBlocks, WorldFrame, blocks_with_large_land};
use crate::simulation::parcels::blocks::tests::split_fixtures::split_layouts;

/// The game's blocks the reach records read (and zoning by frontage's sweeps, section 20.12):
/// the twelve layouts (the town with bends the last), then the benchmark city's when
/// `PARCEL_CITY_ROADS` names the file of its roads, then the Kuopio reference save's when
/// `PARCEL_KUOPIO` is set.
pub(crate) fn game_block_sets() -> Vec<(String, RoadBlocks)> {
    let mut sets: Vec<(String, RoadBlocks)> = (split_layouts().into_iter())
        .map(|(name, blocks)| (name.to_string(), blocks))
        .collect();
    if let Ok(path) = std::env::var("PARCEL_CITY_ROADS") {
        let city = crate::simulation::parcels::blocks::bench::CityRoads::read(std::path::Path::new(&path))
            .expect("the city's roads");
        let mut graph = city.graph;
        crate::simulation::parcels::blocks::bench::lay_out(&mut graph);
        let mut roadbed = crate::simulation::network::roadbed::RoadbedSystem::new(512.0);
        roadbed.compile_dirty(&graph);
        sets.push((
            "benchmark city".to_string(),
            blocks_with_large_land(&graph, &roadbed, &city.world),
        ));
    }
    if std::env::var("PARCEL_KUOPIO").is_ok() {
        let mut core = crate::nodes::sim::core::street_scene::scene_core();
        core.load_game_internal(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../benchmarks/fixtures/kuopio-terrain/kuopio-terrain-map.sqlite"
        ))
        .expect("the reference save loads");
        let world = WorldFrame::of_world(&core.config);
        let (graph, roadbed) = (&core.region_graph, &core.transit_network.roadbed);
        sets.push((
            "Kuopio".to_string(),
            blocks_with_large_land(graph, roadbed, &world),
        ));
    }
    sets
}
