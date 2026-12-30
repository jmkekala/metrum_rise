// SPDX-License-Identifier: GPL-3.0-or-later

//! Graded terrain surface (`TERRAIN-07`, approach B): the base heightmap plus a grading and
//! footprint distance layer per 64 m tile near roads and building sites, sampled on four level
//! lattices, with material classes, conflict walls, and the point and ray queries every
//! consumer moves to. `docs/terrain.md` "Graded terrain surface"
//! owns the contract.
//!
//! Every value is a pure function of its world position, the base heightmap, the grounded road
//! seams and top triangles and the building sites within the cap: `f64` geometry, exact pruning,
//! seams and sites in canonical order, so a tile's bytes never depend on the batch, the order,
//! the worker count or the edit history. Nothing here is cached; baked tiles are the caller's to
//! keep (`stage`: the road tool's poses, the commit and undo, `TERRAIN-07-E`). `TERRAIN-07-A`
//! runs beside the legacy exact cut.

mod behind;
mod coverage;
mod deck;
mod ditch;
mod edge;
mod extras;
#[cfg(any(test, feature = "test-support"))]
pub mod full_compare;
mod grade;
mod paving_edges;
mod paving_lists;
mod portal;
mod prune;
mod query;
mod query_index;
mod residency;
mod sample;
mod seams;
mod select;
mod graded_sites;
mod stage;
mod tile;
mod pad_walls;
mod walls;

pub use grade::{CAP_M, TIE_IN_SLOPE};
pub use grade::{INSIDE_REACH_M, overlap};
pub(crate) use paving_edges::bare_sides;
pub use query::{GradedSurface, GroundClass, QueryScratch};
pub use query::{LatticeBlock, clip_xz, ray_triangle, walk_cells};
pub use query_index::{GRADED_CHANGE_REACH_M, TerrainQueryIndex};
pub use residency::{
    ATLAS_WIDTH, PatchTilesScratch, WALL_FACE_BYTES, graded_tiles_in_rect, pack_slot, pack_walls,
    slot_side,
};
pub use residency::seam_channel;
pub use seams::{Seam, SeamKind};
pub use select::{
    SelectScratch, dirty_tiles_for_base_area, dirty_tiles_for_road_changes,
    dirty_tiles_for_site_changes, dirty_tiles_for_site_changes_where, selection_site_reach_m,
    site_change_reaches,
};
pub use select::{
    dirty_tiles_for_base_change, dirty_tiles_for_road_changes_where, road_change_extent,
    site_change_extent,
};
pub use graded_sites::{
    NoSites, RampRuling, SiteBuffer, SiteSource, eased_fraction, eased_steepest_grade, ramp_ease_m,
};
pub use graded_sites::{FirstPass, RAMP_EASE_M, ramp_holds};
pub use stage::{
    ALL_LEVELS, LevelRule, LevelView, StageScratch, StageStats, StagedTile, TileStage, stage_selected,
    stage_tiles,
};
pub use tile::{BakeError, Level, TILE_M, TileKey, TilePayload, bake_tiles, bake_window};
pub use tile::{BakeStats, TileInputs, tile_inputs};
pub use walls::WallFace;

/// Maximum local reach considered by road and site grading selection.
pub const INPUT_MAX_MARGIN_M: f32 = TILE_M as f32;

#[cfg(any(test, feature = "test-support"))]
pub mod edge_census_fixtures;
#[cfg(test)]
pub(crate) mod edge_census;
#[cfg(test)]
mod edge_tests;
#[cfg(test)]
mod portal_tests;
#[cfg(test)]
pub(crate) mod mask_fixtures;
#[cfg(test)]
pub(crate) mod grass_mask_fixtures;
#[cfg(test)]
mod render_tests;
#[cfg(any(test, feature = "test-support"))]
pub mod pad_wall_fixtures;
#[cfg(test)]
pub(crate) mod pad_wall_tests;
#[cfg(test)]
mod pad_wall_random_tests;
#[cfg(any(test, feature = "test-support"))]
pub mod site_fixtures;
#[cfg(test)]
pub(crate) mod site_tests;
#[cfg(any(test, feature = "test-support"))]
pub mod fixtures;
#[cfg(test)]
pub(crate) mod tests;
