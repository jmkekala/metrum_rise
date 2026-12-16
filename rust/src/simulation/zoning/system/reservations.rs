// SPDX-License-Identifier: GPL-3.0-or-later

//! Local external-placement queries against both authored parcels and reserved cell interiors.

use super::ZoningSystem;
use crate::simulation::agriculture::PolygonFootprint;
use crate::simulation::network::roadbed::PieceMesh;
use crate::simulation::zoning::cells::{
    CellBounds, CellMaps, CellStore, cell_road_contact_interior, road_contact_interior,
};
use glam::DVec2;

// Whether a piece's top triangles overlap a polygon with positive area. Only a piece on the
// ground covers land: a buried piece's top lies in the hill under the cells (`ROAD-61` round
// R8h), a bridge's deck above them (`ZONE-09`, decision D2), and neither covers any.
fn piece_covers(mesh: &PieceMesh, polygon: &PolygonFootprint) -> bool {
    if !mesh.grounded() {
        return false;
    }
    let bounds = [polygon.min.x, polygon.min.y, polygon.max.x, polygon.max.y].map(f64::from);
    mesh.any_top_triangle_in_bounds(bounds, |triangle| {
        let points = mesh
            .triangle_points(triangle)
            .map(|point| [point.x, point.z]);
        polygon.overlaps_precise_points(&points)
    })
}

/// Which road-contact interior a four-cornered footprint tests roads against (`ZONE-16`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RoadContact {
    /// A zoning cell or a cell lot: [`cell_road_contact_interior`], the interior less its corner
    /// cuts, so a junction's sidewalk rounding the corner does not meet it. The uncut square is
    /// tested first and the cut interior only when the square is met: a footprint clear of
    /// roads costs one test, as before the cuts.
    Cell,
    /// An authored parcel (`ZONE-01`) or an explicit site's lot: the uncut
    /// [`road_contact_interior`] (a 4 m parcel would lose most of itself to the cuts).
    Plot,
}

// Whether `meets` holds for the footprint's road-contact interior under `contact`, and that
// interior's points (the square's in the first four for a plot). O(1) beside `meets`.
fn contact_interior(
    corners: &[DVec2; 4],
    contact: RoadContact,
    mut meets: impl FnMut(&[[f64; 2]]) -> bool,
) -> Option<([[f64; 2]; 8], usize)> {
    let square = road_contact_interior(corners).map(|p| [p.x, p.y]);
    if !meets(&square) {
        return None;
    }
    match contact {
        RoadContact::Plot => {
            let mut points = [[0.0; 2]; 8];
            points[..4].copy_from_slice(&square);
            Some((points, 4))
        }
        RoadContact::Cell => {
            let cut = cell_road_contact_interior(corners);
            meets(&cut).then_some((cut, 8))
        }
    }
}

/// Whether one of an edit's road pieces newly covers a four-cornered footprint (a cell, a lot or
/// a parcel): its top triangles overlap the footprint's road-contact interior under `contact`
/// and those of no piece in `before`, the pieces the edit replaces, do. A footprint that only
/// touches the road along its frontage, or a cell only inside a corner cut, is not covered.
/// O(top triangles of `mesh` and `before` in the footprint's bounds).
pub(crate) fn road_piece_newly_covers(
    mesh: &PieceMesh,
    before: &[&PieceMesh],
    corners: &[DVec2; 4],
    contact: RoadContact,
) -> bool {
    contact_interior(corners, contact, |points| {
        piece_covers(mesh, &PolygonFootprint::from_precise_slice(points))
    })
    .is_some_and(|(points, len)| {
        let interior = PolygonFootprint::from_precise_slice(&points[..len]);
        !before.iter().any(|old| piece_covers(old, &interior))
    })
}

/// [`road_piece_newly_covers`] for land an edit takes beyond its pieces (`ZONE-10`, a
/// roundabout's island): `footprint` overlaps the four-cornered footprint's road-contact interior
/// under `contact` with positive area and no piece in `before` covers it. O(`footprint` vertices
/// + top triangles of `before` in the footprint's bounds).
pub(crate) fn footprint_newly_covers(
    footprint: &PolygonFootprint,
    before: &[&PieceMesh],
    corners: &[DVec2; 4],
    contact: RoadContact,
) -> bool {
    contact_interior(corners, contact, |points| {
        footprint.overlaps_precise_points(points)
    })
    .is_some_and(|(points, len)| {
        let interior = PolygonFootprint::from_precise_slice(&points[..len]);
        !before.iter().any(|old| piece_covers(old, &interior))
    })
}

impl ZoningSystem {
    /// Tests arbitrary (including concave) field/site footprints against both zoning workflows.
    pub(crate) fn overlaps_reservation(&self, footprint: &PolygonFootprint) -> bool {
        self.parcels.overlaps_polygon(footprint) || self.cells_overlap_footprint(footprint, false)
    }

    /// Tests an external saved site against cell authority without changing legacy parcel policy.
    pub(crate) fn cells_overlap_site(&self, footprint: &PolygonFootprint) -> bool {
        self.cells_overlap_footprint(footprint, false)
    }

    /// Whether a top triangle of the road piece `mesh` overlaps the road-contact interior of a
    /// reserved cell, less its corner cuts ([`RoadContact::Cell`]), with positive area: the load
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

    fn cells_overlap_footprint(&self, footprint: &PolygonFootprint, road_contact: bool) -> bool {
        if !self.cells.has_reservations() {
            return false;
        }
        let bounds = CellBounds {
            min: DVec2::new(f64::from(footprint.min.x), f64::from(footprint.min.y)),
            max: DVec2::new(f64::from(footprint.max.x), f64::from(footprint.max.y)),
        };
        Self::reserved_cells_overlap(&self.cells, bounds, road_contact, |corners| {
            footprint.overlaps_precise_points(corners)
        })
    }

    fn reserved_cells_overlap<M: CellMaps>(
        cells: &CellStore<M>,
        bounds: CellBounds,
        road_contact: bool,
        mut test: impl FnMut(&[[f64; 2]]) -> bool,
    ) -> bool {
        let mut overlaps = false;
        cells.visit_reserved_footprints_in_bounds(bounds, |_, corners| {
            if overlaps {
                return;
            }
            overlaps = if road_contact {
                contact_interior(&corners, RoadContact::Cell, &mut test).is_some()
            } else {
                test(&corners.map(|p| [p.x, p.y]))
            };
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
