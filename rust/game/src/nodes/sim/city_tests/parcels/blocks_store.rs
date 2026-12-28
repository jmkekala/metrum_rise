// SPDX-License-Identifier: GPL-3.0-or-later

//! `simulation::parcels::blocks::tests::store` in a whole city.

use crate::simulation::parcels::blocks::bench::{CityStreet, wide_world};
use crate::simulation::parcels::blocks::tests::store_fixtures::{edge_counts, street_counts};

// B4-4 on the benchmark city: one street through one block, with the city's far half removed,
// as it is, and doubled.
#[test]
#[ignore = "builds the 30k benchmark city; run once in release under the run lock"]
fn a_street_through_a_block_of_the_benchmark_city_is_local() {
    let roads = crate::nodes::sim::city_roads::build_city_roads(30_000);
    let city = &roads.graph;
    // a world wide enough for the copy, on the same cell lines
    let (world, shift) = wide_world(roads.world);
    // The roads nearest the middle of the half of the city that every size keeps, nearest
    // first: the first whose street lies inside the city in every size.
    let nearest = CityStreet::Through.candidates(city);
    let found = nearest.into_iter().take(24).find_map(|edge| {
        let whole = street_counts(city, world, edge, 1, shift)?;
        let half = street_counts(city, world, edge, 0, shift)?;
        let double = street_counts(city, world, edge, 2, shift)?;
        Some((edge, half, whole, double))
    });
    let (edge, half, whole, double) = found.expect("a block inside the city");
    for (name, (did, blocks)) in [("half", half), ("whole", whole), ("double", double)] {
        eprintln!("PARCEL06_STORE_LOCAL {name}: edge {edge}, {blocks} blocks before, {did:?}");
    }
    assert_eq!(half.0, whole.0);
    assert_eq!(double.0, whole.0);
}

// B4b-4 on the benchmark city: one street out of the city's west edge into open land, with the
// city's far half removed, as it is, and doubled.
#[test]
#[ignore = "builds the 30k benchmark city; run once in release under the run lock"]
fn a_street_out_of_the_benchmark_citys_edge_is_local() {
    let roads = crate::nodes::sim::city_roads::build_city_roads(30_000);
    let city = &roads.graph;
    // a world wide enough for the copy, on the same cell lines
    let (world, shift) = wide_world(roads.world);
    // the city's roads from the west, the westmost first: the first that runs north and
    // south on the city's edge
    let edges = CityStreet::Out.candidates(city);
    let found = edges.into_iter().take(48).find_map(|edge| {
        let whole = edge_counts(city, world, edge, 1, shift)?;
        let half = edge_counts(city, world, edge, 0, shift)?;
        let double = edge_counts(city, world, edge, 2, shift)?;
        Some((edge, half, whole, double))
    });
    let (edge, half, whole, double) = found.expect("a road on the city's west edge");
    for (name, did) in [("half", half), ("whole", whole), ("double", double)] {
        eprintln!("PARCEL06_STORE_EDGE {name}: edge {edge}, {did:?}");
    }
    assert_eq!(half, whole);
    assert_eq!(double, whole);
}
