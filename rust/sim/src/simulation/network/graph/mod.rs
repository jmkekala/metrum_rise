// SPDX-License-Identifier: GPL-3.0-or-later

//! Road network graph data structures and spatial indexing.

mod cross_section;
/// Core data structures for nodes and edges.
pub mod data;
mod foot_metres;
/// Logic for rebuilding adjacency lists and connectivity.
pub mod rebuild;
/// Chunk-based spatial index for fast distance and AABB queries.
pub mod spatial;
mod traffic;

pub(crate) use cross_section::{CycleHalf, MAX_LANES_PER_DIRECTION, POCKET_MEDIAN_STUB_M};
pub use cross_section::{
    CYCLING_MIN_WIDTH_M, MedianStyle, RoadMedian, RoadParking, RoadPocket, RoundaboutRing,
    SIDEWALK_WIDTH_MAX_M, SIDEWALK_WIDTH_MIN_M, SIDEWALK_WIDTH_STEP_M, SidewalkSides,
    SidewalkWidths,
};
pub use cross_section::{CYCLING_NEEDS_WIDTH, PARKING_LANE_WIDTH_M, PocketLanes, cycle_half_width_m};
pub use data::RegionGraphUndoDelta;
pub use data::{Edge, RegionGraph};
pub use data::Node;
pub use foot_metres::FootMetres;
