// SPDX-License-Identifier: GPL-3.0-or-later

//! Save/load parcel restoration from road attachment data.

use super::ZoningSystem;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::zoning::ParcelId;
use crate::simulation::zoning::parcels::{self, ParcelPlacementError};

impl ZoningSystem {
    /// Restores one saved parcel from road attachment data.
    #[allow(clippy::too_many_arguments)]
    pub fn restore_parcel_from_attachment(
        &mut self,
        parcel_id: u64,
        edge_idx: usize,
        side: i8,
        frontage_center_t: f32,
        frontage_m: f32,
        depth_m: f32,
        runtime_id: u16,
        graph: &RegionGraph,
    ) -> Result<ParcelId, ParcelPlacementError> {
        let (id, geometry) = self.restored_parcel_geometry_from_attachment(
            parcel_id,
            edge_idx,
            side,
            frontage_center_t,
            frontage_m,
            depth_m,
            runtime_id,
            graph,
        )?;
        self.validate_single_parcel_geometry(&geometry, graph)?;
        self.invalidate_cell_geometry_for_parcel(&geometry);
        self.parcels.insert_loaded(id, geometry, runtime_id);
        self.bump_overlay_revision();
        Ok(id)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn restore_saved_parcel_from_attachment(
        &mut self,
        parcel_id: u64,
        edge_idx: usize,
        side: i8,
        frontage_center_t: f32,
        frontage_m: f32,
        depth_m: f32,
        runtime_id: u16,
        graph: &RegionGraph,
    ) -> Result<(bool, bool), ParcelPlacementError> {
        let (id, geometry) = self.restored_parcel_geometry_from_attachment(
            parcel_id,
            edge_idx,
            side,
            frontage_center_t,
            frontage_m,
            depth_m,
            runtime_id,
            graph,
        )?;
        if !parcels::geometry_inside_world(&geometry, self.config.width_m, self.config.height_m) {
            return Err(ParcelPlacementError::OutsideWorld);
        }
        if parcels::geometry_overlaps_road(graph, &geometry) {
            return Ok((true, false));
        }
        if self.parcel_overlaps_cell_reservation(&geometry) {
            return Err(ParcelPlacementError::OverlapsExistingParcel);
        }
        if self.parcels.overlaps_existing(&geometry) {
            return Ok((false, true));
        }
        self.invalidate_cell_geometry_for_parcel(&geometry);
        self.parcels.insert_loaded(id, geometry, runtime_id);
        self.bump_overlay_revision();
        Ok((false, false))
    }

    #[allow(clippy::too_many_arguments)]
    fn restored_parcel_geometry_from_attachment(
        &self,
        parcel_id: u64,
        edge_idx: usize,
        side: i8,
        frontage_center_t: f32,
        frontage_m: f32,
        depth_m: f32,
        runtime_id: u16,
        graph: &RegionGraph,
    ) -> Result<(ParcelId, parcels::ParcelGeometry), ParcelPlacementError> {
        self.validate_profile_id(runtime_id)?;
        Self::validate_parcel_dimensions(frontage_m, depth_m)?;
        if edge_idx >= graph.edge_count() {
            return Err(ParcelPlacementError::NoRoadAttachment);
        }
        let edge = graph.edge(edge_idx);
        // A saved reservation survives a later no-build toggle. New placement and growth
        // enforce eligibility separately; restoration must not silently lose either workflow.
        if edge.deleted || edge.physical_geometry.len() < 2 || edge.physical_length <= frontage_m {
            return Err(ParcelPlacementError::NoRoadAttachment);
        }
        let s_m = frontage_center_t.clamp(0.0, 1.0) * edge.physical_length;
        if s_m < frontage_m * 0.5 || s_m > edge.physical_length - frontage_m * 0.5 {
            return Err(ParcelPlacementError::FrontageOutOfBounds);
        }
        let id = ParcelId::from_raw(parcel_id);
        if id.is_none() {
            return Err(ParcelPlacementError::NoRoadAttachment);
        }
        let geometry = parcels::geometry_from_attachment(
            graph,
            edge_idx,
            if side >= 0 { 1 } else { -1 },
            frontage_center_t,
            frontage_m,
            depth_m,
        );
        Ok((id, geometry))
    }

    pub(crate) fn repair_parcel_attachment(
        &mut self,
        parcel_id: u64,
        edge_idx: usize,
        side: i8,
        frontage_center_t: f32,
        graph: &RegionGraph,
    ) -> Result<(), ParcelPlacementError> {
        let id = ParcelId::from_raw(parcel_id);
        if id.is_none() {
            return Err(ParcelPlacementError::NoRoadAttachment);
        }
        let Some(parcel) = self.parcels.get(id) else {
            return Err(ParcelPlacementError::NoRoadAttachment);
        };
        let frontage_m = parcel.frontage_m();
        let depth_m = parcel.depth_m();
        let cell_lot = parcel.cell_lot();
        let old_bounds = super::super::cells::CellBounds::from_points(
            parcel
                .corners()
                .map(|p| glam::DVec2::new(f64::from(p.x), f64::from(p.y))),
        );

        if cell_lot.is_none() {
            Self::validate_parcel_dimensions(frontage_m, depth_m)?;
        }
        if edge_idx >= graph.edge_count() {
            return Err(ParcelPlacementError::NoRoadAttachment);
        }
        let edge = graph.edge(edge_idx);
        if !graph.takes_buildings(edge_idx, side)
            || edge.physical_geometry.len() < 2
            || edge.physical_length <= frontage_m
        {
            return Err(ParcelPlacementError::NoRoadAttachment);
        }
        let s_m = frontage_center_t.clamp(0.0, 1.0) * edge.physical_length;
        if s_m < frontage_m * 0.5 || s_m > edge.physical_length - frontage_m * 0.5 {
            return Err(ParcelPlacementError::FrontageOutOfBounds);
        }

        let geometry = if let Some(lot) = cell_lot {
            let frame = self
                .cells
                .frame(lot.origin().grid)
                .ok_or(ParcelPlacementError::NoRoadAttachment)?;
            lot.geometry(
                frame,
                edge_idx,
                if side >= 0 { 1 } else { -1 },
                frontage_center_t,
            )
        } else {
            parcels::geometry_from_attachment(
                graph,
                edge_idx,
                if side >= 0 { 1 } else { -1 },
                frontage_center_t,
                frontage_m,
                depth_m,
            )
        };
        if !parcels::geometry_inside_world(&geometry, self.config.width_m, self.config.height_m) {
            return Err(ParcelPlacementError::OutsideWorld);
        }
        if self.parcels.overlaps_existing_except(&geometry, id) {
            return Err(ParcelPlacementError::OverlapsExistingParcel);
        }
        if parcels::geometry_overlaps_road(graph, &geometry) {
            return Err(ParcelPlacementError::OverlapsRoad);
        }
        if cell_lot.is_none() {
            if self.parcel_overlaps_cell_reservation(&geometry) {
                return Err(ParcelPlacementError::OverlapsExistingParcel);
            }
            self.mark_cell_lots_dirty(old_bounds);
            self.invalidate_cell_geometry_for_parcel(&geometry);
        }
        if self.parcels.replace_geometry(id, geometry) {
            self.bump_overlay_revision();
        }
        Ok(())
    }
}

// How far the re-spacing below moves one lot: one run spacing search step. A stroke's drift
// is millimetres to decimetres; a lot overlapping its neighbour by more is malformed saved data
// and is quarantined as before.
const LEGACY_FOLLOW_SLIDE_M: f32 = 0.5;

/// One saved road-attached parcel row as the loader reads it: id, edge, side, frontage
/// fraction, frontage and depth in metres.
pub(crate) type SavedAttachment = (u64, usize, i8, f32, f32, f32);

/// Re-spaces saved road-attached parcels that overlap the one before them on their road side:
/// those of a save made before `SAVE-13` on a road a "Roads follow" stroke moved. Such a save
/// kept each parcel's fraction of its road's 3D length while the stroke changed the length, so
/// the load reads the lots on that road a few millimetres to centimetres from where they stood:
/// the lots on either side of the moved stretch close up and overlap, the others spread. Where
/// they stood is not in the save. Per road side, in station order, a lot that overlaps the one
/// before it moves forward to the first station clear of it, at most 0.5 m (the run spacing
/// solver); where a lot finds none (the side ran out of road), a backward pass moves each lot
/// overlapping the one after it back, as far. A lot that still overlaps is quarantined.
/// Lots clear of their neighbours keep their saved fractions bit for bit, so every other save,
/// and every save this format's live game writes (whose lots never overlap), loads as before.
/// Cell lots (absent from `rows`) and rows the load refuses anyway are left alone. Returns the
/// number of rows moved. O(rows log rows) plus the solver's probes for the moved ones.
pub(crate) fn respace_legacy_followed_attachments(
    graph: &RegionGraph,
    rows: &mut [SavedAttachment],
) -> usize {
    let side_of = |side: i8| if side >= 0 { 1 } else { -1 };
    let usable = |&(_, edge_idx, _, t, frontage_m, _): &SavedAttachment| {
        graph.get_edge(edge_idx).is_some_and(|edge| {
            !edge.deleted
                && edge.physical_geometry.len() >= 2
                && edge.physical_length > frontage_m
                && t.is_finite()
        })
    };
    let mut order: Vec<usize> = (0..rows.len()).filter(|&i| usable(&rows[i])).collect();
    order.sort_unstable_by(|&a, &b| {
        let (ra, rb) = (rows[a], rows[b]);
        (ra.1, side_of(ra.2))
            .cmp(&(rb.1, side_of(rb.2)))
            .then(ra.3.total_cmp(&rb.3))
            .then(ra.0.cmp(&rb.0))
    });
    let geometry = |row: &SavedAttachment| {
        let &(_, edge_idx, side, t, frontage_m, depth_m) = row;
        parcels::geometry_from_attachment(graph, edge_idx, side_of(side), t, frontage_m, depth_m)
    };
    // Each road side's run of `order`, as index ranges: the loop below moves rows.
    let key = |i: usize| (rows[i].1, side_of(rows[i].2));
    let groups: Vec<_> = order
        .chunk_by(|&a, &b| key(a) == key(b))
        .map(|group| group.to_vec())
        .collect();
    let mut moved = 0;
    for group in &groups {
        let (edge_idx, side) = (rows[group[0]].1, side_of(rows[group[0]].2));
        let length = graph.edge(edge_idx).physical_length;
        let mut clear = |rows: &mut [SavedAttachment],
                         index: usize,
                         fixed: &parcels::ParcelGeometry,
                         direction: f32| {
            let cleared = clear_of(graph, &mut rows[index], side, length, fixed, direction);
            moved += usize::from(cleared);
            cleared
        };
        let mut stuck = false;
        let mut previous: Option<parcels::ParcelGeometry> = None;
        for &index in group {
            if let Some(fixed) = previous
                && parcels::geometries_overlap(&fixed, &geometry(&rows[index]))
            {
                stuck |= !clear(rows, index, &fixed, 1.0);
            }
            previous = Some(geometry(&rows[index]));
        }
        if !stuck {
            continue;
        }
        let mut next: Option<parcels::ParcelGeometry> = None;
        for &index in group.iter().rev() {
            if let Some(fixed) = next
                && parcels::geometries_overlap(&fixed, &geometry(&rows[index]))
            {
                clear(rows, index, &fixed, -1.0);
            }
            next = Some(geometry(&rows[index]));
        }
    }
    moved
}

// Moves `row` along its road in `direction` to the first station clear of `fixed`, through the
// run spacing solver; false (and `row` unchanged) when the road ends first.
fn clear_of(
    graph: &RegionGraph,
    row: &mut SavedAttachment,
    side: i8,
    length: f32,
    fixed: &parcels::ParcelGeometry,
    direction: f32,
) -> bool {
    let (_, edge_idx, _, t, frontage_m, depth_m) = *row;
    let station = t * length;
    let limit = if direction > 0.0 {
        (station + LEGACY_FOLLOW_SLIDE_M).min(length - frontage_m * 0.5)
    } else {
        (station - LEGACY_FOLLOW_SLIDE_M).max(frontage_m * 0.5)
    };
    let found = parcels::next_non_overlapping_run_geometry_with(
        graph,
        edge_idx,
        side,
        station,
        limit,
        direction,
        length,
        frontage_m,
        depth_m,
        |candidate| parcels::geometries_overlap(fixed, candidate),
    );
    if let Some((_, placed)) = found {
        row.3 = placed.frontage_center_t;
    }
    found.is_some()
}
