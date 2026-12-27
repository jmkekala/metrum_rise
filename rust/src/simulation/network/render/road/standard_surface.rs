// SPDX-License-Identifier: GPL-3.0-or-later

//! Roadbed rendering: piece surfaces, bridge structures and lane markings.

mod bridge;
mod coverage;
mod geometry;
mod markings;
mod outer_edge;
mod shoulder;
mod top_surface;

pub(super) use bridge::emit_bridge_structures;
pub(super) use coverage::{
    CompiledSurfaceCoverage, build_compiled_surface_coverage,
    build_compiled_surface_coverage_for_chunks, coverage_of_pieces,
};
pub(super) use markings::emit_compiled_lane_markings;
pub(crate) use markings::lane_line_offsets;
pub(super) use top_surface::emit_piece_surfaces;
