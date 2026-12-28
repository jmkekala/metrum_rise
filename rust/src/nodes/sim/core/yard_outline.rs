// SPDX-License-Identifier: GPL-3.0-or-later

//! Resolves drawn paving before publishing a site or road edit (`RENDER-108`).

use rayon::prelude::*;

use super::SimCore;
use super::lot_edges::{NEIGHBOUR_REACH_M, grown};
use crate::simulation::buildings::allocator::SiteChange;
use crate::simulation::buildings::allocator::outline::PreviousOutline;

/// Outline-only site changes carried on a road edit and their pre-edit outlines for undo.
#[derive(Clone, Default)]
pub(crate) struct RoadOutlineChanges {
    pub(super) sites: Vec<SiteChange>,
    pub(super) previous: Vec<PreviousOutline>,
}

impl RoadOutlineChanges {
    // For a stroke with pockets, retain each site's state before the first change.
    pub(super) fn extend(&mut self, next: &Self) {
        self.sites.extend_from_slice(&next.sites);
        self.previous.extend_from_slice(&next.previous);
        self.previous.sort_by_key(|(handle, _)| handle.to_bits());
        self.previous.dedup_by_key(|(handle, _)| handle.to_bits());
    }
}

impl SimCore {
    /// Loads every outline after the ramps, yard and road surface are ready, before the
    /// terrain's full reset. Each site reads its authored neighbours through the site cells.
    pub(crate) fn resolve_all_site_outlines(&mut self) {
        let outlines: Vec<_> = crate::thread_pools::install(|| {
            (0..self.allocator.building_sites.len())
                .into_par_iter()
                .map(|index| self.plan_site_outline(index).map(Into::into))
                .collect()
        });
        for (site, outline) in self.allocator.building_sites.iter_mut().zip(outlines) {
            site.outline = outline;
        }
    }

    // Resolve the union of the edited sites, their neighbours and the roads' sites. All reads
    // use the final authored inputs, so one outline change cannot trigger another resolve.
    pub(super) fn resolve_publication_outlines(
        &mut self,
        publish_sites: bool,
        road_pieces: &[[f64; 4]],
    ) -> RoadOutlineChanges {
        let allocator = &self.allocator;
        if allocator.building_sites.len() != allocator.buildings.len() {
            return RoadOutlineChanges::default();
        }
        let mut own = Vec::new();
        let mut neighbours = Vec::new();
        if publish_sites {
            own.extend(
                allocator
                    .parking_site_changes
                    .iter()
                    .filter_map(|&id| allocator.building_handles.resolve(id)),
            );
            own.sort_unstable();
            own.dedup();
            for change in &allocator.graded_site_changes {
                allocator
                    .site_cells
                    .visit(grown(change.bounds, NEIGHBOUR_REACH_M), |index| {
                        neighbours.push(index);
                    });
            }
        }
        let mut roads = Vec::new();
        for rect in road_pieces {
            allocator
                .site_cells
                .visit(grown(rect.map(|v| v as f32), NEIGHBOUR_REACH_M), |index| {
                    roads.push(index);
                });
        }
        roads.sort_unstable();
        roads.dedup();
        neighbours.extend_from_slice(&own);
        neighbours.extend_from_slice(&roads);
        neighbours.sort_unstable();
        neighbours.dedup();
        if neighbours.is_empty() {
            return RoadOutlineChanges::default();
        }
        #[cfg(test)]
        {
            self.outline_resolves += neighbours.len();
        }
        let changed: Vec<_> = crate::thread_pools::install(|| {
            neighbours
                .into_par_iter()
                .filter_map(|index| {
                    let outline = self.plan_site_outline(index);
                    let site = &self.allocator.building_sites[index];
                    (site.outline.as_deref() != outline.as_deref()).then_some((index, outline))
                })
                .collect()
        });
        let mut road_changes = RoadOutlineChanges::default();
        let mut road_boxes = Vec::new();
        for (index, outline) in changed {
            let site = &mut self.allocator.building_sites[index];
            let previous = std::mem::replace(&mut site.outline, outline.map(Into::into));
            if own.binary_search(&index).is_ok() {
                // This site's existing change already covers the outline.
                continue;
            }
            if roads.binary_search(&index).is_ok() {
                let change = self
                    .allocator
                    .site_change(index)
                    .expect("a resolved site is live");
                road_changes.sites.push(change);
                road_boxes.push(change.bounds.into());
                road_changes
                    .previous
                    .push((self.allocator.building_handles.handle(index), previous));
            } else {
                self.allocator.record_site_outline_change(index);
            }
        }
        road_changes
            .previous
            .sort_unstable_by_key(|(handle, _)| handle.to_bits());
        if !road_boxes.is_empty() {
            self.mark_building_site_terrain_only_boxes(&road_boxes, false);
        }
        road_changes
    }
}
