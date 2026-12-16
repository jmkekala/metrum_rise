// SPDX-License-Identifier: GPL-3.0-or-later

//! A building keeps exactly its asset's declared plot (`ZONE-21`): on a cell lot larger than the
//! plot, the lot is trimmed to the plot when the building is placed, and the rest of the lot
//! returns to free paint.

use super::ZoningSystem;
use crate::assets::CornerSide;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::types::TransitType;
use crate::simulation::zoning::cells::{
    CELL_FRONTAGE_UNITS, CellFrontage, CellKey, CellLot, CellMaps, CellRoadFrontage, CellStore,
    GridFrame,
};
use crate::simulation::zoning::{
    CornerRoads, ParcelGeometry, ParcelId, SideRoad, ZoningParcel, parcels,
};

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
    /// lot's freed front cells stay unclaimed. Returns false, changing nothing, unless the parcel is a free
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
        if self.cells.frame(lot.origin().grid).is_none()
            || !parcel.is_available()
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
        true
    }
}


// A lot's road tests read only the cell store (moved from the lot plan, `PARCEL-12` round
// Z1h).
impl<M: CellMaps> CellStore<M> {
    /// The lot's front road and geometry, with the roads along its sides (`ZONE-15` rule C1).
    fn lot_road_geometry(
        &self,
        lot: CellLot,
        frame: GridFrame,
        graph: &RegionGraph,
        occupied: bool,
    ) -> Option<(CellRoadFrontage, ParcelGeometry)> {
        let frontage =
            self.boundary_road(lot.frontage(), lot.frontage_cells(), graph, occupied)?;
        let mut geometry = lot.geometry(frame, frontage.edge, frontage.side, 0.0);
        let projection =
            parcels::project_point_to_edge(graph, frontage.edge, geometry.front_center)?;
        if projection.side != frontage.side {
            return None;
        }
        geometry.frontage_center_t = projection.s_m / projection.edge_len_m;
        let side_road = |hand| {
            let (boundary, cells) = lot.side_cells(hand);
            self.boundary_road(boundary, cells, graph, occupied)
                .and_then(|link| SideRoad::new(link.edge, link.side))
        };
        geometry.corner_roads = CornerRoads {
            right: side_road(CornerSide::Right),
            left: side_road(CornerSide::Left),
        };
        Some((frontage, geometry))
    }

    // The road a lot fronts along `boundary`: every cell of the boundary's row or column
    // (`cells`, in increasing lattice coordinates) holds whole, eligible link coverage on it,
    // and the centre cell's link names the road. The front row's test, and rule C1's for a
    // side column (`ZONE-15`): links exist only for roads sharing the lot's frame, so a side
    // road holds only on one shared cell grid. O(cells × links).
    fn boundary_road(
        &self,
        boundary: CellFrontage,
        cells: impl Iterator<Item = CellKey> + Clone,
        graph: &RegionGraph,
        occupied: bool,
    ) -> Option<CellRoadFrontage> {
        let mut width = 0;
        for key in cells.clone() {
            if !self.fronts_whole(key, boundary, graph, occupied) {
                return None;
            }
            width += 1;
        }
        let centre = cells.clone().nth(width / 2)?;
        let position = if width % 2 == 0 {
            0
        } else {
            CELL_FRONTAGE_UNITS / 2
        };
        self.frontages(centre)
            .iter()
            .filter(|link| link_eligible(link, boundary, graph, occupied))
            .filter(|link| link.start <= position && link.end >= position)
            .min_by_key(|link| (link.edge, link.side))
            .copied()
    }

    // Whether `key` holds whole, eligible link coverage on `boundary`: one cell of
    // [`Self::boundary_road`]'s test, and a frontage run's cell test (`ZONE-20`).
    fn fronts_whole(
        &self,
        key: CellKey,
        boundary: CellFrontage,
        graph: &RegionGraph,
        occupied: bool,
    ) -> bool {
        let mut end = 0;
        // Store order is by boundary then interval start. Removing an ineligible road cannot
        // leave a falsely complete cell at a split, even before cache regeneration.
        for link in self
            .frontages(key)
            .iter()
            .filter(|link| link_eligible(link, boundary, graph, occupied))
        {
            if link.start > end {
                return false;
            }
            end = end.max(link.end);
        }
        end == CELL_FRONTAGE_UNITS
    }
}

// A link on `boundary` to a ground road that zones its side (any side for an occupied lot).
fn link_eligible(
    link: &CellRoadFrontage,
    boundary: CellFrontage,
    graph: &RegionGraph,
    occupied: bool,
) -> bool {
    link.boundary == boundary
        && graph.get_edge(link.edge).is_some_and(|edge| {
            (occupied || edge.zones_side(link.side))
                && edge.primary_type == TransitType::Road
                && graph.fronts_ground(link.edge)
        })
}
