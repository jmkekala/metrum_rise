// SPDX-License-Identifier: GPL-3.0-or-later

//! The populated benchmark city's roads, for the parcel block benchmark and tests.

use crate::nodes::sim::core::PopulatedCity;
use crate::simulation::parcels::blocks::{WorldFrame, bench::CityRoads};

/// Builds the populated benchmark city of `residents` residents and keeps its road graph
/// and world: about a minute and several gigabytes for 30,000, so a caller that builds it
/// holds the run lock and keeps the build out of any timed part.
pub fn build_city_roads(residents: u32) -> CityRoads {
    let (core, _) = PopulatedCity::build(residents).into_core();
    CityRoads {
        world: WorldFrame::of_world(&core.config),
        graph: core.region_graph,
    }
}
