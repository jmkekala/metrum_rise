// SPDX-License-Identifier: GPL-3.0-or-later

//! `TERRAIN-79` census (diagnostics, never timed): per baked tile at a level, hashes of its
//! products split by what the edge rule may change, its behind-the-road flag and the worst rise
//! of its drawn terrain over the road top along the seams the mask may take, as JSON lines, so
//! two builds' records compare tile by tile.

use super::*;
use super::edge_census_fixtures::edge_census;

// The reference fixtures at every level, to `METRUM_EDGE_CENSUS` (appended).
#[test]
#[ignore = "manual TERRAIN-79 census: METRUM_EDGE_CENSUS=<file>"]
fn edge_census_of_the_reference_fixtures() {
    let path = std::env::var("METRUM_EDGE_CENSUS").expect("METRUM_EDGE_CENSUS");
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .expect("census file");
    for (name, graph, terrain) in crate::simulation::terrain::graded::fixtures::fixtures() {
        let roadbed = crate::simulation::terrain::graded::fixtures::compiled(&graph);
        edge_census(
            name,
            &terrain,
            &roadbed,
            &NoSites,
            &crate::simulation::terrain::graded::fixtures::LEVELS,
            &mut out,
        );
    }
}
