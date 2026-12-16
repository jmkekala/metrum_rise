// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared whole-cell gesture selection and atomic profile/erase deltas.

use super::CellCurveSource;
use super::{CellBounds, CellKey, CellStore};
use std::sync::Arc;

/// One non-mutating Rust-authored selection, shared by preview and commit.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CellSelection {
    /// Authority epoch at selection time; stale gestures are rejected before any write.
    pub(crate) revision: u64,
    /// Deterministically ordered unique addresses to preview and edit.
    pub(crate) cells: Vec<CellKey>,
}

/// Local inverse information for a single committed gesture, including erase.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CellEdit {
    // The last erased cell may release a group's generated cache before undo.
    sources: Vec<Arc<CellCurveSource>>,
    /// Only changed cells and their previous paint; no world snapshot is captured.
    pub(crate) previous: Vec<(CellKey, u16)>,
    /// New profile assigned to the changed cells, with zero meaning Erase.
    pub(crate) profile: u16,
    /// Epoch after the edit, used to reject undo across a conflicting state change.
    pub(crate) revision: u64,
}

impl CellEdit {
    /// Keeps source frames needed by a composed road paint inverse. O(later sources).
    pub(crate) fn append_sources(&mut self, later: &mut Self) {
        self.sources.append(&mut later.sources);
    }
}

impl CellStore {
    /// Commits validated selection atomically. Registry and land-reservation checks belong to
    /// `ZoningSystem`; this store enforces stable cell identity and returns a local inverse.
    pub(crate) fn paint(&mut self, selection: &CellSelection, profile: u16) -> Option<CellEdit> {
        if selection.revision != self.revision()
            || !selection
                .cells
                .iter()
                .all(|&key| self.profile(key).is_some())
        {
            return None;
        }
        let mut previous = Vec::with_capacity(selection.cells.len());
        for &key in &selection.cells {
            if let Some(old) = self.profile(key)
                && old != profile
            {
                previous.push((key, old));
                self.set_profile(key, profile);
            }
        }
        if !previous.is_empty() {
            self.bump_revision();
        }
        Some(CellEdit {
            sources: self.capture_curve_sources(&selection.cells),
            previous,
            profile,
            revision: self.revision(),
        })
    }

    /// Restores a historical gesture after its caller validates current reservations. Local
    /// Paint must still match. Erased addresses evicted by cache regeneration can be restored
    /// if their exact footprints remain unreserved; generated empty competitors are replaced.
    pub(crate) fn restore_paint_values(&mut self, edit: &CellEdit) -> bool {
        let mut missing = Vec::new();
        for &(key, profile) in &edit.previous {
            if self.profile(key) == Some(edit.profile) {
                continue;
            }
            if edit.profile != 0 || profile == 0 || self.profile(key).is_some() {
                return false;
            }
            let Some(frame) = self.frame(key.grid) else {
                return false;
            };
            let corners = frame.corners(key.x, key.y);
            if self.overlaps_reserved(&corners) {
                return false;
            }
            missing.push((key, corners));
        }
        // All authority checks precede every mutation, including removal of cache-only cells.
        let mut replace = Vec::new();
        for (key, corners) in missing {
            replace.clear();
            self.visit_in_bounds(CellBounds::from_points(corners), |other| {
                if self.frame(other.grid).is_some_and(|frame| {
                    super::geometry::interiors_overlap(&corners, &frame.corners(other.x, other.y))
                }) {
                    replace.push(other);
                }
            });
            for &other in &replace {
                self.remove_unreserved(other);
            }
            self.insert(key);
        }
        for &(key, profile) in &edit.previous {
            self.set_profile(key, profile);
        }
        for source in &edit.sources {
            self.publish_curve_source(Arc::clone(source));
        }
        if !edit.previous.is_empty() {
            self.bump_revision();
        }
        true
    }
}
