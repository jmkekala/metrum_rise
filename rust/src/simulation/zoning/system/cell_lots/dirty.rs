// SPDX-License-Identifier: GPL-3.0-or-later

//! The cell lot queue's chunks, grouped by the existing 512 m world chunk convention, and the
//! road marks that fill it. Nothing serves the queue since `PARCEL-12` round Z1h: its saved
//! form stays until the cell store goes.

use super::ZoningSystem;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::zoning::cells::{CellBounds, CellLotSize, CellStore};
use crate::simulation::zoning::{MAX_PARCEL_FRONTAGE_M, cells::CELL_DEPTH};
use glam::DVec2;
use std::collections::{BTreeSet, HashSet, VecDeque};

/// Pending dirty lot regions, one per 512 m world chunk: those a loaded save queued in service
/// order and those marked since, in a batch saved in coordinate order. A chunk marked again
/// while pending keeps its place.
#[derive(Clone, Default)]
pub(crate) struct CellLotQueue {
    // Every chunk in `queue` or `batch`.
    pending: HashSet<(i32, i32)>,
    queue: VecDeque<(i32, i32)>,
    batch: Vec<(i32, i32)>,
}

impl CellLotQueue {
    fn mark(&mut self, bounds: CellBounds) {
        for_each_chunk(bounds, |chunk| {
            if self.pending.insert(chunk) {
                self.batch.push(chunk);
            }
        });
    }

    pub(crate) fn clear(&mut self) {
        self.pending.clear();
        self.queue.clear();
        self.batch.clear();
    }
}

impl ZoningSystem {
    /// The asset sizes every lot was derived with, for saving: as a loaded save left them, or
    /// `None`.
    pub(crate) fn saved_cell_lot_sizes(&self) -> Option<&[CellLotSize]> {
        self.cell_lot_sizes.as_deref()
    }

    /// Queues the lot regions of an externally edited area without scanning background roads,
    /// cells or parcels.
    pub(crate) fn mark_cell_lots_dirty(&mut self, bounds: CellBounds) {
        self.cell_lot_queue.mark(bounds);
    }

    /// Queues the supplied topology edit's road corridors, including retained deleted geometry,
    /// and those of every road at their endpoints, whose curb frames the edit refreshes.
    pub(crate) fn mark_cell_lots_for_roads(
        &mut self,
        graph: &RegionGraph,
        edges: impl IntoIterator<Item = usize>,
    ) {
        let edges: BTreeSet<_> = edges.into_iter().collect();
        let scope = CellStore::road_alignment_scope(graph, &edges);
        self.mark_cell_lots_for_road_edit(graph, &edges, &scope)
    }

    /// [`Self::mark_cell_lots_for_roads`] for an edit that knows which of its `dirty` roads
    /// changed geometry, endpoints or deletion (`changed`): a road commit. All of `dirty`
    /// refresh their curb frames, which the saved alignment records follow (a load refuses a
    /// record that no longer fits its road); a road whose geometry and frames are unchanged
    /// queues nothing of its own (`ROAD-68-G` part 4). Queues nothing when no cell is painted
    /// or cached. O(dirty roads + their incidences).
    pub(crate) fn mark_cell_lots_for_road_edit(
        &mut self,
        graph: &RegionGraph,
        dirty: &BTreeSet<usize>,
        changed: &BTreeSet<usize>,
    ) {
        let realigned =
            self.cells
                .refresh_road_alignments(graph, &self.config, dirty.iter().copied());
        if !self.cells.has_paint() && !self.cells.has_cached_chunks() {
            return;
        }
        let mut edges: Vec<_> = changed.iter().copied().chain(realigned).collect();
        edges.sort_unstable();
        edges.dedup();
        for id in edges {
            let Some(edge) = graph.get_edge(id) else {
                continue;
            };
            if edge.physical_geometry.is_empty() {
                continue;
            }
            // The road's candidate rows. Its lots reach a parcel frontage further along their
            // cells, but cell generation reads a road only through its own candidates and
            // corridor, so only the lot regions take that reach (`ROAD-68-G` part 4).
            let rows = CellBounds::from_points(
                edge.physical_geometry
                    .iter()
                    .map(|p| DVec2::new(f64::from(p.x), f64::from(p.z))),
            )
            .expanded(
                f64::from(edge.width) * 0.5
                    // A pocket edge's widened curb (`ROAD-95`, D17).
                    + f64::from(edge.kerb_shift_m().abs())
                    + f64::from(edge.sidewalk_widths.widest_m())
                    + f64::from(self.config.zone_cell_m) * CELL_DEPTH as f64,
            );
            self.cell_lot_queue
                .mark(rows.expanded(f64::from(MAX_PARCEL_FRONTAGE_M)));
        }
    }

    /// Pending chunks as saved: queued ones in service order (`true`), then the ones marked
    /// since in coordinate order (`false`).
    pub(crate) fn saved_cell_lot_queue(&self) -> Vec<((i32, i32), bool)> {
        let queue = &self.cell_lot_queue;
        let mut batch = queue.batch.clone();
        batch.sort_unstable();
        queue
            .queue
            .iter()
            .map(|&chunk| (chunk, true))
            .chain(batch.into_iter().map(|chunk| (chunk, false)))
            .collect()
    }

    /// Replaces every pending region with saved entries in saved order; `false` on a chunk
    /// saved twice.
    pub(crate) fn restore_cell_lot_queue(
        &mut self,
        entries: impl IntoIterator<Item = ((i32, i32), bool)>,
    ) -> bool {
        let queue = &mut self.cell_lot_queue;
        queue.clear();
        for (chunk, queued) in entries {
            if !queue.pending.insert(chunk) {
                return false;
            }
            if queued {
                queue.queue.push_back(chunk);
            } else {
                queue.batch.push(chunk);
            }
        }
        true
    }
}

// Visits the 512 m chunks `bounds` touches, in coordinate order.
fn for_each_chunk(bounds: CellBounds, mut visit: impl FnMut((i32, i32))) {
    if !bounds.is_valid() {
        return;
    }
    let size = f64::from(RegionGraph::CHUNK_SIZE);
    let min = (bounds.min / size).floor();
    let max = (bounds.max / size).floor();
    for x in min.x as i32..=max.x as i32 {
        for y in min.y as i32..=max.y as i32 {
            visit((x, y));
        }
    }
}
