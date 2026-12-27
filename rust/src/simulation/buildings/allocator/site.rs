// SPDX-License-Identifier: GPL-3.0-or-later

//! Building-site derivation, grading, terrain ownership, and spatial queries.

mod cells;
mod derive;
pub(crate) mod edging;
mod geometry;
mod grading;
mod gravel;
mod model;
mod neighbours;
// Read by the ground and the kerbs from `RENDER-108`'s next round on.
#[cfg_attr(not(test), expect(dead_code))]
mod outline;
pub(crate) mod paving;
#[cfg(test)]
mod paving_pack;
mod query;
mod ramp;

pub(crate) use cells::SiteCells;
pub(crate) use grading::building_site_support_tie_in_is_valid;
#[cfg(test)]
pub(crate) use grading::SiteRoads;
pub(crate) use grading::{
    site_feasibility_dependency_margin_m, solve_building_site_support_height,
};
pub(crate) use model::BuildingSiteSurfaceClient;
pub(crate) use neighbours::{NEIGHBOUR_REACH_M, PAD_WALL_LIMIT_M};
#[cfg(test)]
pub(crate) use neighbours::outline_distance;
#[cfg(test)]
pub(crate) use model::SiteWalls;
pub(crate) use model::{BuildingSiteClient, BuildingSiteTerrainSnapshot};
#[cfg(test)]
pub(crate) use model::{RampView, SiteRamp, SiteRamps};
#[cfg(test)]
pub(crate) use ramp::resolve_ramps_of as resolve_ramps;
#[cfg(test)]
pub(crate) use ramp::resolve_ramps_unruled;
pub use model::SiteChange;
pub(crate) use query::site_footprint_contains;
pub(crate) use query::{CapturedRamps, RampOverrides, SiteSnapshot};
pub(crate) use ramp::{PoseRamps, RAMP_SEARCH_REACH_M, placement_setback_band};
pub(crate) use ramp::{SETBACK_SHOULDER_M, SetbackLayout, setback_layout};
pub(crate) use derive::{ApronFront, required_flat_support_footprint_local};
#[cfg(test)]
pub(crate) use ramp::SETBACK_RAMP_CAP_OVERRIDE;
pub(crate) use ramp::setback_ramp_cap;

#[cfg(test)]
mod tests;
