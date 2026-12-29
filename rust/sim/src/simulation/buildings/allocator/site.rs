// SPDX-License-Identifier: GPL-3.0-or-later

//! Building-site derivation, grading, terrain ownership, and spatial queries.

mod cells;
mod derive;
pub mod edging;
mod geometry;
mod grading;
mod gravel;
mod model;
mod neighbours;
pub mod outline;
pub mod paving;
#[cfg(test)]
mod mask_tests;
#[cfg(test)]
mod pack_fixtures;
mod query;
mod ramp;

pub(crate) use cells::SiteCells;
pub(crate) use grading::building_site_support_tie_in_is_valid;
#[cfg(test)]
pub(crate) use grading::SiteRoads;
pub(crate) use grading::{
    site_feasibility_dependency_margin_m, solve_building_site_support_height,
};
pub use model::BuildingSiteSurfaceClient;
pub(crate) use neighbours::{NEIGHBOUR_REACH_M, PAD_WALL_LIMIT_M};
#[cfg(test)]
pub(crate) use neighbours::outline_distance;
#[cfg(any(test, feature = "test-support"))]
pub use model::SiteWalls;
pub use model::{BuildingSiteClient, BuildingSiteTerrainSnapshot};
#[cfg(any(test, feature = "test-support"))]
pub use model::{RampView, SiteRamp, SiteRamps};
#[cfg(test)]
pub(crate) use ramp::resolve_ramps_of as resolve_ramps;
#[cfg(any(test, feature = "test-support"))]
pub use ramp::resolve_ramps_unruled;
pub use model::SiteChange;
pub use query::site_footprint_contains;
pub use query::{CapturedRamps, RampOverrides, SiteSnapshot};
pub use ramp::{PoseRamps, RAMP_SEARCH_REACH_M};
pub(crate) use ramp::{HANGING_RAMP_CAP, RampScratch, placement_setback_band, site_hangs};
pub(crate) use ramp::{SETBACK_SHOULDER_M, SetbackLayout, setback_layout};
pub use derive::required_flat_support_footprint_local;
pub(crate) use derive::ApronFront;
#[cfg(any(test, feature = "test-support"))]
pub use ramp::SETBACK_RAMP_CAP_OVERRIDE;
pub use ramp::setback_ramp_cap;

#[cfg(test)]
mod tests;
