// SPDX-License-Identifier: GPL-3.0-or-later

//! Curve guide lookup and lifetime using the existing cell chunk index.

use super::*;

impl<M: CellMaps> CellStore<M> {
    /// Tests only the bounded group, keeping unrelated city reservations off edit paths.
    pub(crate) fn curve_source_reserved(&self, source: &CellCurveSource) -> bool {
        self.frame_ids
            .get(&source.key.frame)
            .is_some_and(|&grid| source.key.cells(grid).any(|key| self.reserves(key)))
    }

    /// Publishes source provenance after cells pass geometry and reservation validation.
    pub(crate) fn publish_curve_source(&mut self, source: Arc<CellCurveSource>) {
        let key = source.key;
        if !self
            .frame_ids
            .get(&key.frame)
            .is_some_and(|&grid| key.cells(grid).any(|cell| self.profile(cell).is_some()))
        {
            return;
        }
        if !self.curve_sources.contains_key(&key) {
            for chunk in chunks_for_bounds(key.bounds()) {
                self.chunks.entry_or_default(chunk).sources.push(key);
                self.journal.chunks.push(chunk);
            }
        }
        self.curve_sources.insert(key, source);
        self.journal.sources.push(key);
    }

    /// Serializes only authoritative groups; unpainted, unclaimed guides remain rebuildable.
    pub(crate) fn saved_curve_sources(&self) -> Vec<&CellCurveSource> {
        let mut sources: Vec<_> = self
            .curve_sources
            .iter()
            .map(|(_, source)| source)
            .filter(|source| self.curve_source_reserved(source))
            .map(Arc::as_ref)
            .collect();
        sources.sort_unstable_by_key(|source| source.key);
        sources
    }

    /// Rejects malformed or duplicate saved guides before adding their chunk references.
    pub(crate) fn restore_curve_source(&mut self, source: CellCurveSource) -> bool {
        if !source.is_valid()
            || self.curve_sources.contains_key(&source.key)
            || !self.frame_ids.get(&source.key.frame).is_some_and(|&grid| {
                source
                    .key
                    .cells(grid)
                    .any(|key| self.profile(key).is_some())
            })
        {
            return false;
        }
        self.publish_curve_source(Arc::new(source));
        true
    }

}
