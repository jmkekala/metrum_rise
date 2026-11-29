// SPDX-License-Identifier: GPL-3.0-or-later

//! Road-aligned parcel zoning system state.

mod cell_editing;
mod cell_lots;
mod editing;
mod occupancy;
mod preview;
mod queries;
mod reservations;
mod profile_follow;
mod restore;
mod validation;

use super::profiles::{ZoningProfileRegistry, load_builtin_profile_registry};
use super::{SharedParcelStore, ZoningParcel};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::network::graph::SidewalkSides;
use glam::DVec2;
use godot::prelude::Vector3;
use std::collections::HashSet;
use std::sync::Arc;

pub(crate) use cell_editing::{CellPaintUndo, CellZoningEdit, RoadPaint};
pub(crate) use cell_lots::{
    CellLotGeneration, CellLotPlanner, CellLotRemovalUndo, PlannedCellLots,
};
pub(crate) use restore::respace_legacy_followed_attachments;
pub(crate) use reservations::{
    RoadContact, footprint_newly_covers, road_piece_newly_covers, road_piece_newly_meets,
};

/// Road-aligned parcel zoning system.
#[derive(Clone)]
pub struct ZoningSystem {
    /// Validated built-in zoning-profile registry shared by the parcel tool, allocator, and saves.
    pub profiles: Arc<ZoningProfileRegistry>,
    /// Stable road-aligned parcel store used as zoning authority.
    pub parcels: SharedParcelStore,
    /// Road-generated cell paint and derived lot coverage; unpainted cells reserve no land.
    pub(crate) cells: super::cells::CellStore,
    // Pending dirty lot regions, served by the `cell lots` queue (`SIM-02-H`).
    cell_lot_queue: cell_lots::CellLotQueue,
    cell_external_revision: u64,
    /// Cached compatible footprints, invalidated by the asset registry's explicit refresh hook.
    pub(crate) cell_lot_sizes: Option<Vec<super::cells::CellLotSize>>,
    // The paint a road stroke erased, until its commit's lot plan takes it (`ZONE-09`).
    road_paint_sources: Option<RoadPaint>,
    /// World configuration used for parcel bounds validation.
    pub config: WorldConfig,
    overlay_revision: u64,
    overlay_occupancy_revision: u64,
    // Parcel storage indices changed at each occupancy revision, for incremental tables.
    occupancy_changes: crate::simulation::core::change_log::IndexChangeLog,
    // Test builds can mark every road a road edit refreshes and invalidate their cells as far
    // as their lot regions, as before `ROAD-68-G` parts 3 and 4, to compare the narrower marks
    // against (`mark_cell_lots_for_road_edit`).
    #[cfg(test)]
    pub(crate) full_road_marks: bool,
}

/// Operation-local parcel records removed by one road bulldoze.
pub(crate) struct ZoningParcelRemovalUndo {
    original_parcel_count: usize,
    parcels: Vec<(usize, ZoningParcel)>,
}

impl ZoningParcelRemovalUndo {
    pub(crate) fn is_empty(&self) -> bool {
        self.parcels.is_empty()
    }

    /// The raw ids of the parcels the undo restores, in capture order.
    #[cfg(test)]
    pub(crate) fn parcel_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.parcels.iter().map(|(_, parcel)| parcel.id().raw())
    }
}

impl ZoningSystem {
    /// Creates a new, empty parcel zoning system for `config`.
    pub fn new(config: &WorldConfig) -> Self {
        let profiles = load_builtin_profile_registry()
            .unwrap_or_else(|err| panic!("could not load built-in zoning profiles: {err}"));
        Self {
            profiles,
            parcels: SharedParcelStore::default(),
            cells: super::cells::CellStore::default(),
            cell_lot_queue: Default::default(),
            cell_external_revision: 0,
            cell_lot_sizes: None,
            road_paint_sources: None,
            config: *config,
            overlay_revision: 0,
            overlay_occupancy_revision: 0,
            occupancy_changes: Default::default(),
            #[cfg(test)]
            full_road_marks: false,
        }
    }

    /// Clears both authored parcels and generated cell paint.
    pub fn clear(&mut self) {
        let had_parcels = !self.parcels.parcels().is_empty();
        self.parcels.clear();
        self.cells.clear();
        self.cell_lot_queue.clear();
        self.cell_external_revision = self.cell_external_revision.wrapping_add(1);
        self.cell_lot_sizes = None;
        self.road_paint_sources = None;
        if had_parcels {
            self.bump_overlay_revision();
        }
    }

    pub(crate) fn remove_parcels_attached_to_edge(&mut self, edge_idx: usize) -> usize {
        self.remove_parcels_attached_to_edge_on_sides(edge_idx, SidewalkSides::BOTH)
    }

    /// [`Self::remove_parcels_attached_to_edge`] for the parcels on `sides` of the road only.
    pub(crate) fn remove_parcels_attached_to_edge_on_sides(
        &mut self,
        edge_idx: usize,
        sides: SidewalkSides,
    ) -> usize {
        let cells = &mut self.cells;
        let removed = self.parcels.remove_attached_to_edge(edge_idx, sides, |parcel| {
            if let Some(lot) = parcel.cell_lot() {
                cells.release_lot(lot, parcel.id().raw());
            } else {
                cells.invalidate_generated_cells(
                    super::cells::CellBounds::from_points(
                        parcel
                            .corners()
                            .map(|p| DVec2::new(f64::from(p.x), f64::from(p.y))),
                    )
                    .expanded(
                        (super::cells::CELL_DEPTH + 1) as f64 * f64::from(self.config.zone_cell_m),
                    ),
                );
            }
        });
        if removed > 0 {
            self.cell_external_revision = self.cell_external_revision.wrapping_add(1);
            self.bump_overlay_revision();
        }
        removed
    }

    pub(crate) fn remove_parcels_by_raw_ids(&mut self, raw_ids: &HashSet<u64>) -> usize {
        let ids = raw_ids
            .iter()
            .map(|&raw_id| crate::simulation::zoning::ParcelId::from_raw(raw_id))
            .collect();
        let cells = &mut self.cells;
        let removed = self.parcels.remove_ids(&ids, |parcel| {
            if let Some(lot) = parcel.cell_lot() {
                cells.release_lot(lot, parcel.id().raw());
            } else {
                cells.invalidate_generated_cells(
                    super::cells::CellBounds::from_points(
                        parcel
                            .corners()
                            .map(|p| DVec2::new(f64::from(p.x), f64::from(p.y))),
                    )
                    .expanded(
                        (super::cells::CELL_DEPTH + 1) as f64 * f64::from(self.config.zone_cell_m),
                    ),
                );
            }
        });
        if removed > 0 {
            self.cell_external_revision = self.cell_external_revision.wrapping_add(1);
            self.bump_overlay_revision();
        }
        removed
    }

    /// Removes the parcels `raw_ids` (ascending) a road stroke takes (`ZONE-09`), after their
    /// buildings were demolished, or the empty lots on the cells its undo gives back: a cell lot
    /// releases its claim and keeps its cells' paint, an authored parcel invalidates the
    /// generated cells around it, as [`Self::remove_parcels_by_raw_ids`] does, but each record
    /// is removed locally instead of rebuilding the parcel indices. Returns how many were
    /// removed. O(ids * their chunks).
    pub(crate) fn remove_parcels_under_road(&mut self, raw_ids: &[u64]) -> usize {
        let mut removed = 0;
        for &raw in raw_ids {
            let id = crate::simulation::zoning::ParcelId::from_raw(raw);
            let Some(parcel) = self.parcels.get(id) else {
                continue;
            };
            debug_assert!(parcel.is_available(), "its building was demolished first");
            match parcel.cell_lot() {
                Some(lot) => {
                    self.cells.release_lot(lot, raw);
                }
                None => {
                    let halo = self.authored_parcel_halo(parcel);
                    self.cells.invalidate_generated_cells(halo);
                }
            }
            self.parcels.remove_local(id);
            removed += 1;
        }
        if removed > 0 {
            self.cell_external_revision = self.cell_external_revision.wrapping_add(1);
            self.bump_overlay_revision();
        }
        removed
    }

    /// The generated cells [`Self::remove_parcels_under_road`] will invalidate around the
    /// authored parcels among `raw_ids`, for the release of the edit removing them (`ZONE-14`).
    /// Cell lots invalidate nothing there. O(ids).
    pub(crate) fn authored_parcel_halos(
        &self,
        raw_ids: &[u64],
    ) -> impl Iterator<Item = super::cells::CellBounds> {
        raw_ids.iter().filter_map(|&raw| {
            let parcel = self
                .parcels
                .get(crate::simulation::zoning::ParcelId::from_raw(raw))?;
            parcel
                .cell_lot()
                .is_none()
                .then(|| self.authored_parcel_halo(parcel))
        })
    }

    // An authored parcel's bounds and the rear rows its removal can free around it.
    fn authored_parcel_halo(&self, parcel: &ZoningParcel) -> super::cells::CellBounds {
        super::cells::CellBounds::from_points(
            parcel
                .corners()
                .map(|p| DVec2::new(f64::from(p.x), f64::from(p.y))),
        )
        .expanded((super::cells::CELL_DEPTH + 1) as f64 * f64::from(self.config.zone_cell_m))
    }

    pub(crate) fn parcel_ids_overlapping_road_corridor(
        &self,
        points: &[Vector3],
        half_width_m: f32,
    ) -> Vec<u64> {
        self.parcels
            .ids_overlapping_road_corridor(points, half_width_m)
            .into_iter()
            .map(|id| id.raw())
            .collect()
    }

    pub(crate) fn capture_parcel_removal_undo(&self, edge_idx: usize) -> ZoningParcelRemovalUndo {
        self.capture_parcel_removal_undo_on_sides(edge_idx, SidewalkSides::BOTH)
    }

    /// [`Self::capture_parcel_removal_undo`] for the parcels on `sides` of the road only.
    pub(crate) fn capture_parcel_removal_undo_on_sides(
        &self,
        edge_idx: usize,
        sides: SidewalkSides,
    ) -> ZoningParcelRemovalUndo {
        ZoningParcelRemovalUndo {
            original_parcel_count: self.parcels.parcels().len(),
            parcels: self.parcels.capture_attached_to_edge(edge_idx, sides),
        }
    }

    /// Whether `undo` restores onto the current parcels once `removed_first` of them are
    /// removed: the lots an edit derived on the paint its new cells inherited, which the road
    /// undo removes first ([`Self::inherited_paint_lots`], `ZONE-16`: an edit that re-lays a
    /// junction corner derives a lot on its corner cell after its zoning-off capture).
    pub(crate) fn can_restore_parcel_removal_undo(
        &self,
        undo: &ZoningParcelRemovalUndo,
        removed_first: usize,
    ) -> bool {
        self.parcels.can_restore_removed_after(
            undo.original_parcel_count,
            &undo.parcels,
            removed_first,
        ) && undo.parcels.iter().all(|(_, parcel)| {
            parcel
                .cell_lot()
                .is_none_or(|lot| self.cells.can_restore_lot(lot))
        })
    }

    pub(crate) fn restore_parcel_removal_undo(&mut self, undo: ZoningParcelRemovalUndo) {
        debug_assert!(self.can_restore_parcel_removal_undo(&undo, 0));
        for (_, parcel) in &undo.parcels {
            if let Some(lot) = parcel.cell_lot() {
                let restored = self.cells.restore_lot(lot, parcel.id().raw());
                debug_assert!(restored);
            } else {
                self.mark_cell_lots_dirty(super::cells::CellBounds::from_points(
                    parcel
                        .corners()
                        .map(|p| DVec2::new(f64::from(p.x), f64::from(p.y))),
                ));
            }
        }
        self.parcels
            .restore_removed(undo.original_parcel_count, undo.parcels);
        self.bump_overlay_revision();
    }

    pub(crate) fn overlay_revision(&self) -> u64 {
        self.overlay_revision
    }

    pub(crate) fn overlay_occupancy_revision(&self) -> u64 {
        self.overlay_occupancy_revision
    }

    pub(crate) fn bump_overlay_revision(&mut self) {
        self.overlay_revision = self.overlay_revision.wrapping_add(1);
    }

    // Occupancy changes whose parcels are unknown; incremental consumers rebuild.
    fn bump_overlay_occupancy_revision(&mut self) {
        self.overlay_occupancy_revision = self.overlay_occupancy_revision.wrapping_add(1);
        self.occupancy_changes
            .clear(self.overlay_occupancy_revision);
    }

    // One parcel's occupancy changed; its current storage row is logged.
    fn record_parcel_occupancy_change(&mut self, parcel_id: u64) {
        self.overlay_occupancy_revision = self.overlay_occupancy_revision.wrapping_add(1);
        match self
            .parcels
            .storage_index(super::ParcelId::from_raw(parcel_id))
        {
            Some(index) => self
                .occupancy_changes
                .record(self.overlay_occupancy_revision, [index]),
            None => self
                .occupancy_changes
                .clear(self.overlay_occupancy_revision),
        }
    }

    /// Writes parcel storage rows whose occupancy changed since `since` into `out`, sorted.
    /// Returns false when a change in between could not name its rows. Storage rows are
    /// valid only while [`Self::parcel_layout_revision`] is unchanged.
    pub(crate) fn occupancy_changes_since(&self, since: u64, out: &mut Vec<usize>) -> bool {
        self.occupancy_changes
            .changes_since(since, self.overlay_occupancy_revision, out)
    }

    /// Revision of parcel storage order, geometry and zone profiles; occupancy excluded.
    pub(crate) fn parcel_layout_revision(&self) -> u64 {
        self.parcels.layout_revision()
    }
}
