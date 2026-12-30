// SPDX-License-Identifier: GPL-3.0-or-later

//! Resolves drawn paving before publishing a site or road edit (`RENDER-108`).

use rayon::prelude::*;

use super::SimCore;
use super::lot_edges::{NEIGHBOUR_REACH_M, grown};
use crate::simulation::buildings::allocator::SiteChange;
use crate::simulation::buildings::allocator::outline::{FLARE_REACH_M, PreviousOutline};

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

#[derive(Default)]
pub(super) struct OutlineChanges {
    // These sites need a terrain bake and a kerb mark. Their authored inputs did not move.
    pub(super) sites: Vec<SiteChange>,
    pub(super) road: RoadOutlineChanges,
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

    // Every site's outline is the one a fresh plan gives, so the publications before resolved each
    // site a change reached. Read at a snapshot, not within an edit, which may take buildings away
    // before its road or give them back before it. The debug tests alone; O(sites).
    #[cfg(all(test, debug_assertions))]
    pub(super) fn check_outlines_are_fresh(&self) {
        let sites = &self.allocator.building_sites;
        if sites.len() != self.allocator.buildings.len()
            || !self.allocator.parking_site_changes.is_empty()
            || !self.allocator.graded_site_changes.is_empty()
            || self.transit_network.roadbed.terrain_changes_pending()
        {
            // Changes that wait for a publication of their own.
            return;
        }
        crate::thread_pools::install(|| {
            sites.par_iter().enumerate().for_each(|(index, site)| {
                assert!(
                    site.outline.as_deref() == self.plan_site_outline(index).as_deref(),
                    "the outline of site {index} is not the one a fresh plan gives"
                );
            });
        });
    }

    // Resolve the union of the edited sites, their neighbours and the roads' sites. All reads
    // use the final authored inputs, so one outline change cannot trigger another resolve.
    pub(super) fn resolve_publication_outlines(
        &mut self,
        publish_sites: bool,
        road_pieces: &[[f64; 4]],
    ) -> OutlineChanges {
        let allocator = &self.allocator;
        if allocator.building_sites.len() != allocator.buildings.len() {
            return OutlineChanges::default();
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
                    .visit(grown(change.bounds, FLARE_REACH_M), |index| {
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
            return OutlineChanges::default();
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
        let mut changes = OutlineChanges::default();
        let mut road_boxes = Vec::new();
        for (index, outline) in changed {
            let site = &mut self.allocator.building_sites[index];
            let previous = std::mem::replace(&mut site.outline, outline.map(Into::into));
            if own.binary_search(&index).is_ok() {
                // This site's existing change already covers the outline.
                continue;
            }
            let change = self
                .allocator
                .site_change(index)
                .expect("a resolved site is live");
            let handle = self.allocator.building_handles.handle(index);
            if roads.binary_search(&index).is_ok() {
                changes.road.sites.push(change);
                road_boxes.push(change.bounds.into());
                changes.road.previous.push((handle, previous));
            } else {
                changes.sites.push(change);
                self.allocator
                    .accumulate_pending_site_dirty_bounds(Some(change.bounds.into()));
                self.mark_lot_edge_site(handle);
            }
        }
        changes
            .road
            .previous
            .sort_unstable_by_key(|(handle, _)| handle.to_bits());
        if !road_boxes.is_empty() {
            self.mark_building_site_terrain_only_boxes(&road_boxes, false);
        }
        changes
    }
}
