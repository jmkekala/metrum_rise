// SPDX-License-Identifier: GPL-3.0-or-later

//! The cell store's half of an authored parcel's edit: its land's mark and the reservation test.

use super::ZoningSystem;
use crate::simulation::zoning::ParcelGeometry;
use crate::simulation::zoning::cells::CellBounds;
use glam::DVec2;

impl ZoningSystem {
    /// Suppresses newly reserved manual land on the next local generated-cell query.
    pub(super) fn invalidate_cell_geometry_for_parcel(&mut self, geometry: &ParcelGeometry) {
        self.mark_cell_lots_dirty(CellBounds::from_points(
            geometry
                .corners
                .map(|p| DVec2::new(f64::from(p.x), f64::from(p.y))),
        ));
    }

    /// Rejects a manual parcel wherever full cell paint or occupied coverage reserves its land.
    pub(super) fn parcel_overlaps_cell_reservation(&self, geometry: &ParcelGeometry) -> bool {
        self.cells.overlaps_reserved(
            &geometry
                .corners
                .map(|point| DVec2::new(f64::from(point.x), f64::from(point.y))),
        )
    }
}
