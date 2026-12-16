// SPDX-License-Identifier: GPL-3.0-or-later

//! Gesture materialization independent of previously viewed or generated neighborhoods.

use super::{CellBounds, CellGeneration, CellMaps, CellStore};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::network::graph::RegionGraph;
use glam::DVec2;

impl<M: CellMaps> CellStore<M> {
    /// Materializes cold chunks or retained dirty envelopes in a bounded query region.
    /// Ready chunks cost one lookup; generation and publication use the existing local cache.
    pub(crate) fn ensure_generated_in_bounds(
        &mut self,
        graph: &RegionGraph,
        config: &WorldConfig,
        bounds: CellBounds,
        blocked: impl Fn(&[DVec2; 4]) -> bool + Sync,
    ) -> CellGeneration {
        let mut report = CellGeneration::default();
        if !bounds.is_valid() {
            return report;
        }
        let size = f64::from(RegionGraph::CHUNK_SIZE);
        let min = (bounds.min / size).floor();
        let max = (bounds.max / size).floor();
        for x in min.x as i32..=max.x as i32 {
            for y in min.y as i32..=max.y as i32 {
                if let Some(dirty) = self.chunk_generation_bounds((x, y)) {
                    let generated = self.generate_in_bounds(graph, config, dirty, &blocked);
                    report.roads += generated.roads;
                    report.candidates += generated.candidates;
                    report.comparisons += generated.comparisons;
                    report.accepted += generated.accepted;
                    self.complete_generated_chunk((x, y), dirty);
                }
            }
        }
        report
    }
}
