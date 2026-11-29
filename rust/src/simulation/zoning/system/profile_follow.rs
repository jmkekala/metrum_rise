// SPDX-License-Identifier: GPL-3.0-or-later

//! Road-attached parcels keep their plan place when their road's profile moves (`SAVE-13`).
//!
//! A parcel's saved attachment is a fraction of its road's 3D length, and a load rebuilds the
//! parcel from it (`geometry_from_attachment`). A move that changes only the road's heights
//! ("Roads follow") keeps its plan polyline but changes its 3D length, so the same fraction
//! names another plan point: re-expressing it on the new profile keeps the attachment exact.

use super::ZoningSystem;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::zoning::ParcelId;
use crate::simulation::zoning::parcels::{self, ParcelGeometry};

impl ZoningSystem {
    /// The new geometry of every road-attached parcel on `edges` whose plan polylines are
    /// unchanged but whose profiles moved: the parcel's road point, projected onto the new
    /// profile, gives its fraction there, and the geometry is rebuilt from it as a load does,
    /// so a save reproduces it bit for bit. The plan place moves only by rounding (well under
    /// a millimetre, the overlap tolerance). Cell lots stand on their lattice and are skipped;
    /// unchanged parcels are left out. Ascending by id. O(parcels on `edges` x their roads'
    /// segments), through the per-edge index.
    pub(crate) fn parcels_on_moved_profiles(
        &self,
        graph: &RegionGraph,
        edges: impl IntoIterator<Item = usize>,
    ) -> Vec<(ParcelId, ParcelGeometry)> {
        let mut moved = Vec::new();
        for edge_idx in edges {
            let edge = graph.edge(edge_idx);
            for &id in self.parcels.ids_on_edge(edge_idx) {
                let Some(parcel) = self.parcels.get(id).filter(|p| p.cell_lot().is_none()) else {
                    continue;
                };
                let side = parcel.side();
                // `geometry_from_attachment`'s kerb offset, taken back off the front centre.
                let offset =
                    edge.frontage_half_width_m(side) + edge.sidewalk_widths.on_building_side(side);
                let road_point = parcel.front_center() - parcel.normal() * offset;
                let Some(projected) = parcels::project_point_to_edge(graph, edge_idx, road_point)
                else {
                    continue;
                };
                let mut t = projected.s_m / projected.edge_len_m;
                // As the run spacing does: a legal end lot whose fraction rounds outside the
                // saved-attachment bounds moves one representable float inward.
                let half = parcel.frontage_m() * 0.5;
                if t * edge.physical_length < half {
                    t = t.next_up();
                } else if t * edge.physical_length > edge.physical_length - half {
                    t = t.next_down();
                }
                let mut geometry = parcels::geometry_from_attachment(
                    graph,
                    edge_idx,
                    side,
                    t,
                    parcel.frontage_m(),
                    parcel.depth_m(),
                );
                geometry.corner_roads = parcel.corner_roads();
                if geometry.frontage_center_t.to_bits() != parcel.frontage_center_t().to_bits()
                    || geometry.corners != parcel.corners()
                {
                    moved.push((id, geometry));
                }
            }
        }
        moved.sort_unstable_by_key(|&(id, _)| id);
        moved
    }

    /// Gives each parcel of `rows` its geometry there and returns the geometries it had, for
    /// the undo. The cell lots around each footprint, old and new, re-derive. O(rows).
    pub(crate) fn set_parcel_geometries(
        &mut self,
        rows: &[(ParcelId, ParcelGeometry)],
    ) -> Vec<(ParcelId, ParcelGeometry)> {
        let mut previous = Vec::with_capacity(rows.len());
        for &(id, geometry) in rows {
            let Some(parcel) = self.parcels.get(id) else {
                continue;
            };
            let old = parcels::geometry_for_parcel(parcel);
            self.invalidate_cell_geometry_for_parcel(&old);
            self.invalidate_cell_geometry_for_parcel(&geometry);
            self.parcels.replace_geometry(id, geometry);
            previous.push((id, old));
        }
        if !previous.is_empty() {
            self.bump_overlay_revision();
        }
        previous
    }
}
