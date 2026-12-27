// SPDX-License-Identifier: GPL-3.0-or-later

//! When the yards of shops and factories are resolved on the simulation core (`docs/parcels.md`
//! 21.36, round YD2; the rule in `buildings/allocator/site/paving.rs`). A yard reads the ground
//! over its land, so it is resolved again when its own site was recorded (the allocator copies
//! the ramps' pending list) and when the ground over its land may have moved: a site change's
//! graded reach ([`crate::simulation::terrain::graded::site_change_reaches`]), a changed road
//! piece grown by [`GRADED_CHANGE_REACH_M`], a base edit's rectangle grown by two base cells and
//! 1 m. The plots are found through the parcel book's cell index of built parcels
//! (`BuiltParcels::in_box`, as the factories' fences find theirs) and the allocator's
//! `parcel_lands` and `parcel_buildings`: no index of its own. While a road commit's job holds
//! the book, the rectangles wait for its adoption, which marks and publishes them. The resolve runs in the site publication, after the
//! ramps and before the changes are recorded for the terrain, so its own changes (classes and
//! kerbs, no height) ride on the same publication; a yard moves no ground, so it asks for no
//! second resolve. `O(rectangles x built parcels in their cells)` to mark.
//!
//! **The lines' borders (round YD3).** A yard paves to its land's lines but those that carry a
//! hedge, where it stops [`GROUND_STRIP_MM`](crate::simulation::parcels::plot::GROUND_STRIP_MM)
//! short, and its own fence's street row, where it stops at the fence ([`SimCore::yard_line_insets`]):
//! what stands on a line is the border rule's own answer for the plots standing (`border_of_plot`: the land's own stretches and those of each
//! bordered neighbour touching it). So a yard is also resolved again when a land beside it is
//! placed, released or changed in level (the allocator's `yard_land_marks`, marked here at the
//! publication like any rectangle, grown by the readings' reach so every land sharing a line
//! with it is met).

use super::SimCore;
use crate::nodes::simulation_node::vegetation_api::border_of_plot;
use crate::simulation::buildings::allocator::paving::{YARD_READING_REACH_M, YardCounts};
use crate::simulation::buildings::allocator::LandKind;
use crate::simulation::parcels::plot::GROUND_STRIP_MM;
use crate::simulation::parcels::plot::border::{BorderStretch, STREET_INSET_MM, frontage_of};
use crate::simulation::terrain::graded::{GRADED_CHANGE_REACH_M, TerrainQueryIndex};

// How far a stretch may stand off a land's edge and still stand on it, millimetres: the land
// uses' 5 mm seam with room for the lattice's rounding, the border's own (`plot/border.rs`).
const ON_EDGE_MM: f64 = 10.0;

// Sets `insets[i]` to the hedge's strip for each edge `i` of the counter-clockwise `land` that a stretch of
// `stretches` other than a street row stands on: both its ends within [`ON_EDGE_MM`] of the
// edge's line and their overlap along it longer than that. `O(s v)`.
fn mark_on_edges(land: &[[i64; 2]], stretches: &[BorderStretch], insets: &mut [i64]) {
    let n = land.len();
    for stretch in stretches.iter().filter(|s| !s.street) {
        for (i, inset) in insets.iter_mut().enumerate() {
            let (a, b) = (land[i], land[(i + 1) % n]);
            let e = [(b[0] - a[0]) as f64, (b[1] - a[1]) as f64];
            let length = e[0].hypot(e[1]);
            if length <= 0.0 {
                continue;
            }
            // distance off the line and position along it of a stretch's end, millimetres
            let at = |p: [i64; 2]| {
                let r = [(p[0] - a[0]) as f64, (p[1] - a[1]) as f64];
                ((e[0] * r[1] - e[1] * r[0]) / length, (e[0] * r[0] + e[1] * r[1]) / length)
            };
            let ((off0, t0), (off1, t1)) = (at(stretch.from), at(stretch.to));
            let overlap = t0.max(t1).min(length) - t0.min(t1).max(0.0);
            if off0.abs() <= ON_EDGE_MM && off1.abs() <= ON_EDGE_MM && overlap > ON_EDGE_MM {
                *inset = GROUND_STRIP_MM;
            }
        }
    }
}

// The box of a polygon, world millimetres: `[least x, least y, greatest x, greatest y]`.
fn box_of(polygon: &[[i64; 2]]) -> [i64; 4] {
    polygon.iter().fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, p| {
        [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]
    })
}

// Whether two boxes touch within [`ON_EDGE_MM`]: across the land uses' 5 mm seam too, where
// the border's own neighbour test (2 mm) finds none but a neighbour's hedge stands on the line.
fn boxes_touch(a: [i64; 4], b: [i64; 4]) -> bool {
    let r = ON_EDGE_MM as i64;
    a[0] <= b[2] + r && b[0] <= a[2] + r && a[1] <= b[3] + r && b[1] <= a[3] + r
}

impl SimCore {
    /// How far short of each line of the land of each site at `indices` its paving stops (round
    /// YD3, `docs/parcels.md` 21.36), millimetres per edge of its land
    /// ([`crate::simulation::buildings::allocator::paving::YardInputs::insets`]); empty for a site
    /// with no yard. By what the border rule lays on the line for the plots as they stand:
    /// - a hedge, [`GROUND_STRIP_MM`]: a stretch of the land's own hedge (a factory's in a pack
    ///   with no fence family, its street rows included: each frontage edge when it lays a street
    ///   row), or of a touching neighbour's hedge on the line (a house's beside a shop, whichever
    ///   holds it by the border's lower-id and fence rules);
    /// - the land's own fence's street row, [`STREET_INSET_MM`] (decided by the coordinator on
    ///   2026-12-12 for the user's review): the row stands that far inside the street line and
    ///   the paving stops at it, so the fence stands on the paving's edge;
    /// - a fence on the line, or no border: 0, the paving reaches it.
    ///
    /// `O(yards x (1 + k) x border)` for `k` touching bordered neighbours each, at a
    /// publication or a load only.
    pub(crate) fn yard_line_insets(&self, indices: &[usize]) -> Vec<Vec<i64>> {
        let book = &self.parcels;
        let (mut stretches, mut ids, mut front) = (Vec::new(), Vec::new(), Vec::new());
        (indices.iter())
            .map(|&idx| {
                let Some(inputs) = self.allocator.yard_inputs(idx) else {
                    return Vec::new();
                };
                let LandKind::Built(id) = self.allocator.buildings[idx].parcel_id.kind() else {
                    return Vec::new();
                };
                let land = inputs.land;
                let mut insets = vec![0; land.len()];
                if let Some(fenced) = border_of_plot(self, id, &mut stretches) {
                    if !fenced {
                        mark_on_edges(land, &stretches, &mut insets);
                    }
                    if stretches.iter().any(|s| s.street) {
                        frontage_of(book, land, &mut front);
                        let row = if fenced { STREET_INSET_MM } else { GROUND_STRIP_MM };
                        for (inset, &street) in insets.iter_mut().zip(&front) {
                            if street {
                                *inset = (*inset).max(row);
                            }
                        }
                    }
                }
                // the standing lands whose boxes touch its own, as the border's neighbours
                let own = box_of(land);
                let r = ON_EDGE_MM as i64;
                book.built().in_box(book.world(), [own[0] - r, own[1] - r, own[2] + r, own[3] + r], &mut ids);
                let touching = (ids.iter()).filter(|&&other| {
                    other != id
                        && (self.allocator.parcel_lands.get(&other))
                            .is_some_and(|other| boxes_touch(own, box_of(other)))
                });
                for &other in touching {
                    if border_of_plot(self, other, &mut stretches) == Some(false) {
                        mark_on_edges(land, &stretches, &mut insets);
                    }
                }
                insets
            })
            .collect()
    }

    /// Resolves every site's yard and installs it without recording a change: a load, whose
    /// graded reset rebuilds every tile and the query index from the live sites afterwards; the
    /// notes the load's own indexing made are its own. The core's query index is not yet the
    /// loaded world's, so the resolve reads through one of its own, built here from the loaded
    /// roads and the sites with their ramps and dropped after (`PARCEL-51`: the gather
    /// reference prepared every reading alone, 37 million of them on the 30k city). A yard
    /// moves no ground, so that index answers as the reset's will, and both as the gather
    /// reference, bitwise. `O(the index's full rebuild + sites x resolve / workers)`.
    pub(crate) fn resolve_all_yards(&mut self) -> YardCounts {
        let indices: Vec<usize> = (0..self.allocator.building_sites.len()).collect();
        let insets = self.yard_line_insets(&indices);
        let mut index = TerrainQueryIndex::default();
        index.rebuild_all(&self.transit_network.roadbed, &self.allocator);
        let counts = (self.allocator).resolve_site_yards(&indices, &insets, &self.heightmap, &self.transit_network.roadbed, Some(&index), false);
        self.allocator.yard_pending.clear();
        self.allocator.yards_all_pending = false;
        self.allocator.yard_land_marks.clear();
        counts
    }

    /// The sites whose yards differ from a fresh resolve with the lines' borders as they stand
    /// (`BuildingAllocator::stale_yards`): the test build's check. `O(sites x resolve)`.
    #[cfg(test)]
    pub(crate) fn stale_yards(&self) -> Vec<usize> {
        let indices: Vec<usize> = (0..self.allocator.building_sites.len()).collect();
        let insets = self.yard_line_insets(&indices);
        (self.allocator).stale_yards(&insets, &self.heightmap, &self.transit_network.roadbed)
    }

    /// Notes for the next yard resolve every shop and factory on a built parcel whose land's
    /// bounding box, grown by the readings' reach, meets one of `rects` grown by `reach` (world
    /// metres, `[min_x, min_z, max_x, max_z]`). While a road commit's job holds the parcel book
    /// the grown rectangles are held and marked when the book is adopted
    /// ([`Self::publish_held_yards`]). `O(rectangles x built parcels in their 512 m cells x v)`.
    pub(crate) fn mark_yards_near(&mut self, rects: impl IntoIterator<Item = [f64; 4]>, reach: f64) {
        if self.allocator.parcel_lands.is_empty() {
            return;
        }
        let grow = reach + YARD_READING_REACH_M;
        let grown = rects.into_iter().map(|[min_x, min_z, max_x, max_z]| {
            [min_x - grow, min_z - grow, max_x + grow, max_z + grow]
        });
        if self.parcels.in_job() {
            self.held_yard_marks.extend(grown);
            return;
        }
        let book = &self.parcels;
        let mut ids = Vec::new();
        for rect in grown {
            let mm = rect.map(|v| (v * 1000.0).round() as i64);
            book.built().in_box(book.world(), mm, &mut ids);
            for id in &ids {
                let (Some(land), Some(&handle)) =
                    (self.allocator.parcel_lands.get(id), self.allocator.parcel_buildings.get(id))
                else {
                    continue;
                };
                let meets = |k: usize| {
                    let (lo, hi) = (land.iter().map(|p| p[k]).min(), land.iter().map(|p| p[k]).max());
                    lo.is_some_and(|lo| lo <= mm[k + 2]) && hi.is_some_and(|hi| hi >= mm[k])
                };
                if meets(0) && meets(1) {
                    self.allocator.yard_pending.push(handle);
                }
            }
        }
    }

    /// Marks the yards of the rectangles held while a job held the book and publishes their
    /// resolve: the parcel book's adoption calls it. `O(1)` with none held.
    pub(crate) fn publish_held_yards(&mut self) {
        if self.held_yard_marks.is_empty() || self.parcels.in_job() {
            return;
        }
        let held = std::mem::take(&mut self.held_yard_marks);
        self.mark_yards_near(held, 0.0);
        self.publish_pending_yards();
    }

    /// Notes the yards a road change's pieces can reach (`GRADED_CHANGE_REACH_M`).
    pub(crate) fn mark_yards_near_roads(&mut self, pieces: &[[f64; 4]]) {
        self.mark_yards_near(pieces.iter().copied(), GRADED_CHANGE_REACH_M);
    }

    /// Resolves the noted yards inside the site publication, after the ramps: first notes the
    /// yards the publication's own site changes reach. Called with the allocator's graded
    /// changes not yet taken, so the graded queries read the live sites (`changes_pending`).
    pub(crate) fn resolve_publication_yards(&mut self) {
        let lands = std::mem::take(&mut self.allocator.yard_land_marks);
        self.mark_yards_near(lands, 0.0);
        if !self.allocator.graded_site_changes.is_empty() && !self.allocator.parcel_lands.is_empty() {
            let mut reaches = Vec::new();
            crate::simulation::terrain::graded::site_change_reaches(
                &self.heightmap,
                &self.transit_network.roadbed,
                &self.allocator,
                &self.allocator.graded_site_changes,
                &mut reaches,
            );
            self.mark_yards_near(reaches, 0.0);
        }
        let indices = self.allocator.take_pending_yards();
        if indices.is_empty() {
            return;
        }
        let insets = self.yard_line_insets(&indices);
        self.allocator.resolve_site_yards(
            &indices,
            &insets,
            &self.heightmap,
            &self.transit_network.roadbed,
            Some(&self.terrain_query_index),
            true,
        );
        // A first yard on a gravel road whose recipe paved nothing (`RENDER-107`).
        self.allocator.lay_sites(&indices, &self.region_graph);
    }

    /// Publishes the site changes when a yard resolve is owed (a road change that moved no
    /// ramp, a terrain stroke, an undo or redo): the publication resolves them.
    pub(crate) fn publish_pending_yards(&mut self) {
        if self.allocator.yards_pending() {
            self.publish_pending_building_site_changes();
        }
    }
}
