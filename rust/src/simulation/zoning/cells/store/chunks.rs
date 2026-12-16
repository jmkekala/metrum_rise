// SPDX-License-Identifier: GPL-3.0-or-later

//! Paint revisions on the existing cell spatial chunks.

use super::maps::StoreMap;
use super::{CellBounds, CellKey, CellMaps, CellStore, chunks_for_bounds};

impl<M: CellMaps> CellStore<M> {
    /// Constant-time check before enumerating local road geometry for cache invalidation.
    pub(crate) fn has_cached_chunks(&self) -> bool {
        !self.chunks.is_empty()
    }

    /// Stamps every ground-mask chunk intersecting a changed cell, after its authority epoch
    /// advances. Uses the existing chunk index; O(intersected chunks), with no allocation.
    pub(super) fn mark_cell_chunk_changed(&mut self, key: CellKey) {
        let Some(frame) = self.frame(key.grid) else {
            return;
        };
        for chunk in chunks_for_bounds(CellBounds::from_points(frame.corners(key.x, key.y))) {
            self.chunks.entry_or_default(chunk).revision = self.revision;
            self.journal.chunks.push(chunk);
        }
    }
}
