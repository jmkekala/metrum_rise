// SPDX-License-Identifier: GPL-3.0-or-later

//! The cell grid's chunk span for the visible grid overlay.

use super::*;

#[godot_api(secondary)]
impl SimulationNode {
    /// Shared spatial chunk span used by the visible grid overlay; origins are world-zero aligned.
    #[func]
    pub fn get_zoning_cell_chunk_span() -> f64 {
        f64::from(crate::simulation::network::graph::RegionGraph::CHUNK_SIZE)
    }
}
