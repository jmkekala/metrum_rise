// SPDX-License-Identifier: GPL-3.0-or-later

//! Local external-placement queries against both authored parcels and reserved cell interiors.

use super::ZoningSystem;
use crate::simulation::agriculture::PolygonFootprint;
use crate::simulation::network::roadbed::PieceMesh;
use crate::simulation::zoning::cells::{
    CellBounds, CellMaps, CellStore, cell_road_contact_interior, road_contact_interior,
};
use glam::DVec2;

impl ZoningSystem {
    /// Tests arbitrary (including concave) field/site footprints against both zoning workflows.
    pub(crate) fn overlaps_reservation(&self, footprint: &PolygonFootprint) -> bool {
        self.parcels.overlaps_polygon(footprint) || self.cells_overlap_footprint(footprint)
    }

    /// Tests an external saved site against cell authority without changing legacy parcel policy.
    pub(crate) fn cells_overlap_site(&self, footprint: &PolygonFootprint) -> bool {
        self.cells_overlap_footprint(footprint)
    }

    /// Whether a top triangle of the road piece `mesh` overlaps the road-contact interior of a
    /// reserved cell, less its corner cuts ([`cell_road_contact_interior`]), with positive area: the load
    /// check of a saved road (`PERF-26`). Visits the reserved cells in the piece's bounds once
    /// through the cell chunk/mask index and each cell's candidate triangles through the piece's
    /// own query grid, the `ROAD-66` method; a triangle-cell pair whose bounds meet takes the
    /// exact test.
    /// O(reserved blocks in the chunks the piece's bounds touch + reserved cells in those
    /// bounds * triangles in their grid cells), allocation-free outside the exact test.
    pub(crate) fn cells_overlap_road_piece(&self, mesh: &PieceMesh) -> bool {
        if !self.cells.has_reservations() {
            return false;
        }
        let mut overlaps = false;
        self.cells
            .visit_reserved_footprints_in_bounds(piece_bounds(mesh), |_, corners| {
                if overlaps {
                    return;
                }
                let cell = CellBounds::from_points(corners);
                let square = road_contact_interior(&corners).map(|p| [p.x, p.y]);
                let cut = cell_road_contact_interior(&corners);
                let query = [cell.min.x, cell.min.y, cell.max.x, cell.max.y];
                overlaps = mesh.any_top_triangle_in_bounds(query, |triangle| {
                    let points = mesh.triangle_points(triangle).map(|p| [p.x, p.z]);
                    // The per-triangle cell query's candidate filter, then its exact test: the
                    // square, and the cut interior only when the square is met.
                    let bounds = CellBounds::from_points(points.map(DVec2::from_array));
                    bounds.is_valid() && bounds.intersects(cell) && {
                        let triangle = PolygonFootprint::from_precise_slice(&points);
                        triangle.overlaps_precise_points(&square)
                            && triangle.overlaps_precise_points(&cut)
                    }
                });
            });
        overlaps
    }

    fn cells_overlap_footprint(&self, footprint: &PolygonFootprint) -> bool {
        if !self.cells.has_reservations() {
            return false;
        }
        let bounds = CellBounds {
            min: DVec2::new(f64::from(footprint.min.x), f64::from(footprint.min.y)),
            max: DVec2::new(f64::from(footprint.max.x), f64::from(footprint.max.y)),
        };
        Self::reserved_cells_overlap(&self.cells, bounds, |corners| {
            footprint.overlaps_precise_points(corners)
        })
    }

    fn reserved_cells_overlap<M: CellMaps>(
        cells: &CellStore<M>,
        bounds: CellBounds,
        mut test: impl FnMut(&[[f64; 2]]) -> bool,
    ) -> bool {
        let mut overlaps = false;
        cells.visit_reserved_footprints_in_bounds(bounds, |_, corners| {
            if overlaps {
                return;
            }
            overlaps = test(&corners.map(|p| [p.x, p.y]));
        });
        overlaps
    }
}

// A piece's XZ bounds as a cell query box.
fn piece_bounds(mesh: &PieceMesh) -> CellBounds {
    let [min_x, min_z, max_x, max_z] = mesh.bounds_xz();
    CellBounds {
        min: DVec2::new(min_x, min_z),
        max: DVec2::new(max_x, max_z),
    }
}
