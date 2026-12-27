// SPDX-License-Identifier: GPL-3.0-or-later

//! Yards on a gravel road (`RENDER-107`, `docs/roads.md` "Gravel roads"): a site whose
//! building's own street lies level as gravel (`Edge::lies_level`) has every asphalt surface as
//! [`SiteSurfaceMaterial::Gravel`]; concrete stays. The placed site's surfaces are the only
//! record of it, derived from the street and never saved: a site recorded or derived again is
//! asked at its publication, the sites near a changed road piece at the road's, every site after
//! a load. A turned site is a ground change without a height: its tiles, edges and bay lines
//! follow as they follow a yard's. No shape, height, route or place reads it.

use super::model::{BuildingSiteClient, BuildingSiteSurfaceClient};
use super::ramp::RAMP_SEARCH_REACH_M;
use crate::assets::SiteSurfaceMaterial;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::network::graph::RegionGraph;
use godot::prelude::Vector2;

/// Lays `surfaces` for a street of gravel, or for a paved one: asphalt and gravel turn into one
/// another, concrete stays. The first `lot` of them are a parking lot's own, whose asphalt is
/// [`SiteSurfaceMaterial::LotAsphalt`]. Returns whether one turned. O(surfaces).
pub(super) fn lay_surfaces(
    surfaces: &mut [BuildingSiteSurfaceClient],
    gravel: bool,
    lot: usize,
) -> bool {
    use SiteSurfaceMaterial::{Asphalt, Gravel, LotAsphalt};
    let mut turned = false;
    for (i, surface) in surfaces.iter_mut().enumerate() {
        surface.material = match surface.material {
            Asphalt | LotAsphalt if gravel => Gravel,
            Gravel if !gravel && i < lot => LotAsphalt,
            Gravel if !gravel => Asphalt,
            _ => continue,
        };
        turned = true;
    }
    turned
}

impl BuildingSiteClient {
    /// Whether the site is laid for a gravel street: a surface of it is gravel. O(surfaces).
    pub(super) fn on_gravel(&self) -> bool {
        (self.surfaces.iter()).any(|s| s.material == SiteSurfaceMaterial::Gravel)
    }

    /// Whether the first surface holding `point`, the one the ground is drawn as, is gravel.
    /// O(surface corners).
    pub(crate) fn gravel_at(&self, point: Vector2) -> bool {
        (self.surfaces.iter())
            .find(|s| super::geometry::point_in_polygon_slice(point, &s.vertices_world))
            .is_some_and(|s| s.material == SiteSurfaceMaterial::Gravel)
    }
}

impl BuildingAllocator {
    // Whether the street the building at `idx` is placed on is gravel on the ground. O(1).
    fn fronts_gravel(&self, idx: usize, graph: &RegionGraph) -> bool {
        (graph.get_edge(self.buildings[idx].edge_idx))
            .is_some_and(|edge| !edge.deleted && edge.lies_level())
    }

    // How many of the first surfaces of the site at `idx` are a parking lot's own: all but its
    // yard's, and none of any other building's. O(1).
    fn lot_surfaces(&self, idx: usize) -> usize {
        let site = &self.building_sites[idx];
        match self.is_parking_lot(idx) {
            true => site.surfaces.len() - usize::from(site.yard.surfaces),
            false => 0,
        }
    }

    /// Lays the sites at `indices` for their own streets, recording both sides of each change.
    /// The bounds stand, so the cells and the radius do too. The places and doors do not read
    /// the material: a turned site stays out of parking's journal, as a ramp's change does.
    /// Returns how many turned. O(the sites' surfaces).
    pub(crate) fn lay_sites(&mut self, indices: &[usize], graph: &RegionGraph) -> usize {
        let mut turned = 0;
        for &idx in indices {
            let (gravel, lot) = (self.fronts_gravel(idx, graph), self.lot_surfaces(idx));
            if lay_surfaces(&mut self.building_sites[idx].surfaces, gravel, lot) {
                turned += 1;
                self.record_site_ramp_change(self.site_change(idx));
            }
        }
        turned
    }

    /// Lays every site recorded or derived again since the last publication, before the ramps'
    /// resolve consumes that list ([`Self::note_ramp_pending_yards`]). O(their surfaces).
    pub(crate) fn lay_pending_sites(&mut self, graph: &RegionGraph) -> usize {
        if self.building_sites.len() != self.buildings.len() {
            return 0;
        }
        let indices: Vec<usize> = if self.ramps_all_pending {
            (0..self.building_sites.len()).collect()
        } else {
            (self.ramp_pending.iter())
                .filter_map(|&handle| self.building_handles.resolve(handle))
                .filter(|&idx| idx < self.building_sites.len())
                .collect()
        };
        self.lay_sites(&indices, graph)
    }

    /// Lays the sites within [`RAMP_SEARCH_REACH_M`] of one of `rects`, a road change's pieces: a
    /// street that turned into gravel or back is a changed piece from end to end. O(surfaces of
    /// the sites met), flat in city size. While the site clients are being rebuilt every site is
    /// asked at the next publication.
    pub(crate) fn lay_sites_near(&mut self, rects: &[[f64; 4]], graph: &RegionGraph) -> usize {
        if self.building_sites.len() != self.buildings.len() {
            self.ramps_all_pending |= !self.buildings.is_empty();
            return 0;
        }
        let mut indices = Vec::new();
        for &[min_x, min_z, max_x, max_z] in rects {
            let reach = RAMP_SEARCH_REACH_M;
            let grown = [min_x - reach, min_z - reach, max_x + reach, max_z + reach];
            (self.site_cells).visit(grown.map(|v| v as f32), |idx| indices.push(idx));
        }
        self.lay_sites(&indices, graph)
    }

    /// Lays every site and records nothing: a load, whose graded reset rebuilds every tile from
    /// the live sites. O(surfaces).
    pub(crate) fn lay_all_sites(&mut self, graph: &RegionGraph) {
        for idx in 0..self.building_sites.len().min(self.buildings.len()) {
            let (gravel, lot) = (self.fronts_gravel(idx, graph), self.lot_surfaces(idx));
            lay_surfaces(&mut self.building_sites[idx].surfaces, gravel, lot);
        }
    }

    /// The sites not laid for their streets: none whenever every edit has been published (the
    /// test build's check beside `stale_site_ramps`). O(surfaces).
    #[cfg(test)]
    pub(crate) fn wrongly_laid_sites(&self, graph: &RegionGraph) -> Vec<usize> {
        (0..self.building_sites.len())
            .filter(|&idx| {
                let mut surfaces = self.building_sites[idx].surfaces.clone();
                lay_surfaces(&mut surfaces, self.fronts_gravel(idx, graph), self.lot_surfaces(idx))
            })
            .collect()
    }
}
