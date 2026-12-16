// SPDX-License-Identifier: GPL-3.0-or-later

//! The cell store's half of an authored parcel's edit: its land's mark and the reservation test.

use super::ZoningSystem;
use crate::simulation::zoning::ParcelGeometry;
use glam::DVec2;

impl ZoningSystem {
    /// Rejects a manual parcel wherever full cell paint or occupied coverage reserves its land.
    pub(super) fn parcel_overlaps_cell_reservation(&self, geometry: &ParcelGeometry) -> bool {
        self.cells.overlaps_reserved(
            &geometry
                .corners
                .map(|point| DVec2::new(f64::from(point.x), f64::from(point.y))),
        )
    }
}
