// SPDX-License-Identifier: GPL-3.0-or-later

//! A building keeps exactly its asset's declared plot (`ZONE-21`): on a cell lot larger than the
//! plot, the lot is trimmed to the plot when the building is placed, and the rest of the lot
//! returns to free paint for the next lot service to cut.

use super::ZoningSystem;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::zoning::cells::{CellBounds, CellLot};
use crate::simulation::zoning::{ParcelGeometry, ParcelId, ZoningParcel, parcels};

/// Where a building of an asset's plot stands on a free lot ([`ZoningSystem::building_plot`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct BuildingPlot {
    /// The cells the lot is trimmed to when the building is placed; `None` when the building
    /// keeps the whole lot (an authored parcel, or a cell lot the plot fills).
    pub(crate) trim: Option<CellLot>,
    /// The plot's geometry and road attachment: the parcel's own for a whole lot.
    pub(crate) geometry: ParcelGeometry,
}

impl ZoningSystem {
    /// Where a building whose asset declares a plot of `width` x `depth` cells stands on
    /// `parcel` (`ZONE-21`). On a cell lot larger than the plot it keeps the lot's front `depth`
    /// rows and `width` of its front cells, flush to the end whose neighbouring front cell is
    /// not free paint of the lot's profile (the low end when both are or neither is), with the
    /// geometry and road a new lot of those cells takes. `None` when that plot fronts no
    /// eligible road whole. A plot larger than the lot is the caller's refusal; it is answered
    /// as the whole lot. O(1) for a whole lot; else two cell lookups and the plot's road test,
    /// O(plot cells × links + front road segments).
    pub(crate) fn building_plot(
        &self,
        parcel: &ZoningParcel,
        width: usize,
        depth: usize,
        graph: &RegionGraph,
    ) -> Option<BuildingPlot> {
        let Some(plot) = self.plot_cells(parcel, width, depth) else {
            return Some(BuildingPlot {
                trim: None,
                geometry: parcels::geometry_for_parcel(parcel),
            });
        };
        let frame = self.cells.frame(plot.origin().grid)?;
        let (_, geometry) = self.cells.lot_road_geometry(plot, frame, graph, false)?;
        Some(BuildingPlot {
            trim: Some(plot),
            geometry,
        })
    }

    // The cells of [`Self::building_plot`]'s trimmed plot; `None` when the building keeps the
    // whole lot.
    fn plot_cells(&self, parcel: &ZoningParcel, width: usize, depth: usize) -> Option<CellLot> {
        let lot = parcel.cell_lot()?;
        let width = u16::try_from(width).ok()?;
        let depth = u8::try_from(depth).ok()?;
        if (width, depth) == (lot.width(), lot.depth())
            || width > lot.width()
            || depth > lot.depth()
        {
            return None;
        }
        let profile = parcel.zone_profile_runtime_id();
        let free = |key| self.cells.profile(key) == Some(profile) && self.cells.lot(key) == Some(0);
        let [low, high] = lot.frontage_neighbours();
        // Flush to the high end only when free paint waits beside the low end alone, so the
        // freed cells join it in one run.
        let offset = if free(low) && !free(high) {
            lot.width() - width
        } else {
            0
        };
        let first = lot.frontage_cells().nth(usize::from(offset))?;
        CellLot::from_frontage(first, width, depth, lot.frontage())
    }

    /// Trims free cell lot `parcel_id` to its plot `plot` ([`Self::building_plot`]) just
    /// before a building takes it (`ZONE-21`): the lot's other cells return to free paint, the
    /// parcel takes the plot's cells and `geometry` (a parcel layout change), and the old
    /// lot's halo regenerates and derives again at the next lot service, which cuts the freed
    /// front cells into new lots. Returns false, changing nothing, unless the parcel is a free
    /// cell lot holding every cell of `plot` with its own paint. O(lot cells + touched chunks).
    pub(crate) fn trim_cell_lot(
        &mut self,
        parcel_id: u64,
        plot: CellLot,
        geometry: ParcelGeometry,
    ) -> bool {
        let id = ParcelId::from_raw(parcel_id);
        let Some(parcel) = self.parcels.get(id) else {
            return false;
        };
        let Some(lot) = parcel.cell_lot() else {
            return false;
        };
        let Some(frame) = self.cells.frame(lot.origin().grid) else {
            return false;
        };
        if !parcel.is_available()
            || self.cells.lot_profile(plot) != Some(parcel.zone_profile_runtime_id())
            || !plot
                .cells()
                .all(|key| self.cells.lot(key) == Some(parcel_id))
            || !self.cells.release_lot(lot, parcel_id)
        {
            return false;
        }
        let claimed = self.cells.restore_lot(plot, parcel_id);
        debug_assert!(claimed);
        self.parcels.set_cell_lot(id, plot);
        self.parcels.replace_geometry(id, geometry);
        self.bump_overlay_revision();
        // Released claims are an input of cell generation: their halo regenerates.
        self.mark_cell_lots_dirty(CellBounds::from_points(lot.corners(frame)));
        true
    }
}
