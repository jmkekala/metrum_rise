// SPDX-License-Identifier: GPL-3.0-or-later

//! `simulation::parcels::blocks::tests::split` in a whole city.

use crate::nodes::sim::core::PopulatedCity;
use crate::simulation::parcels::blocks::{WorldFrame, blocks_with_large_land};
use crate::simulation::parcels::blocks::tests::split_fixtures::record;

#[test]
#[ignore = "builds the 30k benchmark city; run once in release under the run lock"]
fn the_benchmark_citys_blocks_split_and_timed() {
    let (core, _) = PopulatedCity::build(30_000).into_core();
    let world = WorldFrame::of_world(&core.config);
    let (graph, roadbed) = (&core.region_graph, &core.transit_network.roadbed);
    let faults = record("benchmark_city", || {
        blocks_with_large_land(graph, roadbed, &world)
    });
    assert_eq!(faults, 0);
    let blocks = blocks_with_large_land(graph, roadbed, &world);
    assert_eq!(crate::simulation::parcels::blocks::tests::reach_fixtures::record_reach("benchmark_city", &blocks), 0);
}

// Round B5: a road network drawn on real ground. The repository's Kuopio reference save
// (`benchmarks/fixtures/kuopio-terrain`: 70 curved roads of 8.3 km on hills between 89 and
// 207 m, no bridge, no roundabout, no building) is loaded as the terrain tests load it; its
// blocks are made from nothing and every block is cut with the four profiles and put through
// both checks. A record: the faults are counted and printed, not asserted.
#[test]
#[ignore = "loads the Kuopio reference save; a record, run once in release"]
fn the_kuopio_reference_saves_blocks_split_and_timed() {
    let mut core = crate::nodes::sim::core::street_scene::scene_core();
    core.load_game_internal(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../benchmarks/fixtures/kuopio-terrain/kuopio-terrain-map.sqlite"
    ))
    .expect("the reference save loads");
    let world = WorldFrame::of_world(&core.config);
    let (graph, roadbed) = (&core.region_graph, &core.transit_network.roadbed);
    let roads = graph.edges().iter().filter(|e| !e.deleted).count();
    eprintln!("PARCEL06_KUOPIO roads {roads}, world {world:?}");
    let faults = record("kuopio_reference_save", || {
        blocks_with_large_land(graph, roadbed, &world)
    });
    eprintln!("PARCEL06_KUOPIO blocks with a fault, all profiles: {faults}");
    let blocks = blocks_with_large_land(graph, roadbed, &world);
    let faults = crate::simulation::parcels::blocks::tests::reach_fixtures::record_reach("kuopio_reference_save", &blocks);
    eprintln!("PARCEL06_KUOPIO blocks with a fault under the reach rule: {faults}");
}
