// SPDX-License-Identifier: GPL-3.0-or-later

//! Local asset-sized lot proposals supported by complete generated road frontages, planned
//! by one planner and applied by one installer (`ROAD-68` open question 21 (b)).

use super::{CellLotQueue, ZoningSystem};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::zoning::system::cell_editing::RoadPaint;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::types::TransitType;
use crate::simulation::zoning::cells::{
    CELL_DEPTH, CELL_FRONTAGE_UNITS, CellBounds, CellGeneration, CellKey, CellLot, CellLotSize,
    CellMaps, CellRoadFrontage, CellStore, GridFrame, LiveMaps, SharedMaps,
    convex_overlap_area, overlaps_road_corridors,
};
use crate::simulation::zoning::parcels::{PlannedParcelChange, PlannedParcels};
use crate::simulation::zoning::{
    CornerRoads, MAX_PARCEL_FRONTAGE_M, ParcelGeometry, ParcelId, ParcelStore, SideRoad,
    ZoningProfileRegistry, parcels,
};
use crate::assets::CornerSide;
use crate::simulation::zoning::cells::CellFrontage;
use glam::DVec2;
use godot::prelude::Vector2;
use rayon::prelude::*;
use std::sync::Arc;

mod runs;

/// Work and stable ids changed by one local derivation transaction.
#[derive(Debug, Default)]
pub(crate) struct CellLotGeneration {
    /// Geometrically supported proposals before sequential cell claim arbitration.
    pub(crate) candidates: usize,
    /// New parcel ids, in deterministic installation order, for demand/undo invalidation.
    pub(crate) created: Vec<ParcelId>,
    /// Empty lots retired after their road, paint, asset support or reservation changed.
    pub(crate) retired: Vec<ParcelId>,
    /// Existing lots whose road reference changed while their footprint and claims stayed fixed.
    pub(crate) reattached: Vec<ParcelId>,
    /// The new cells that inherited a road stroke's erased paint (`ZONE-09`), for the stroke's
    /// undo record: the whole plan's, set when it ends ([`CellLotPlanner::take_inherited`]).
    pub(crate) inherited: Option<RoadPaint>,
}

/// One cell-lot plan in progress: cell generation and lot derivation over a cell store and a
/// lot queue it changes in place, against a parcel store it only reads, recording its parcel
/// changes. The commit plans on the live store and queue; [`ZoningSystem::install_cell_lot_plan`]
/// then makes the recorded parcel calls on the parcel store the plan read. Every lot derivation
/// goes through this one planner, generic over the store's map kind (`ROAD-68` open question
/// 32), so a plan made on an equal copy, plain or persistent, installs equal products.
pub(crate) struct CellLotPlanner<'a, M: CellMaps = LiveMaps> {
    config: &'a WorldConfig,
    profiles: &'a ZoningProfileRegistry,
    cells: &'a mut CellStore<M>,
    queue: &'a mut CellLotQueue,
    parcels: PlannedParcels<'a>,
    // Times the plan advanced the zoning overlay revision.
    overlay_bumps: u64,
    // A road stroke's erased paint the plan hands on to its new cells (`ZONE-09`).
    inheritance: Option<Inheritance>,
}

// The paint a road stroke erased, which its commit's plan hands on to the new cells along the
// road (`ZONE-09`, PLAN-RZ 2.4), and what the plan handed on so far.
struct Inheritance {
    erase: u64,
    // The erased cells, sorted by key, with their paint and footprints.
    sources: Vec<(CellKey, u16, [DVec2; 4])>,
    // The erased cells the edit's pieces cover, sorted: they never inherit.
    covered: Vec<CellKey>,
    // The cells painted so far, with their paint.
    inherited: Vec<(CellKey, u16)>,
    // The erased cells the store still holds for generation (`ZONE-29`), sorted.
    held: Vec<CellKey>,
    // The cell store's eligibility epoch at the last pass, `None` before the first.
    passed_epoch: Option<u64>,
}

/// A finished plan's parcel changes, for [`ZoningSystem::install_cell_lot_plan`].
pub(crate) struct CellLotPlan {
    changes: Vec<PlannedParcelChange>,
    overlay_bumps: u64,
}

/// A commit's cell-lot plan deferred to a pure job (`ROAD-68-G` part 7, `docs/roads.md` question
/// 33 (c)): the regions the commit took from the lot queue, planned as the commit planned them,
/// on a copy of the cell store and on the parcel store as the commit left them, with the cached
/// asset sizes. Taking it costs `O(regions)`; the copies are shared.
pub(crate) struct DeferredCellLots {
    config: WorldConfig,
    profiles: Arc<ZoningProfileRegistry>,
    cells: CellStore<SharedMaps>,
    parcels: Arc<ParcelStore>,
    regions: Vec<CellBounds>,
    sizes: Vec<CellLotSize>,
    // The paint the commit's stroke erased, for the plan's new cells (`ZONE-09`).
    inherit: Option<RoadPaint>,
}

/// A deferred plan's products, for [`ZoningSystem::adopt_planned_cell_lots`].
pub(crate) struct PlannedCellLots {
    cells: CellStore<SharedMaps>,
    plan: CellLotPlan,
    report: CellLotGeneration,
}

struct Proposal {
    seed: CellKey,
    frame: GridFrame,
    frontage: CellRoadFrontage,
    size: CellLotSize,
    lot: CellLot,
    geometry: ParcelGeometry,
}

impl ZoningSystem {
    /// A planner on the live cell store, lot queue and parcel store; install its plan with
    /// [`Self::install_cell_lot_plan`] before the next lot derivation.
    pub(crate) fn cell_lot_planner(&mut self) -> CellLotPlanner<'_> {
        CellLotPlanner {
            config: &self.config,
            profiles: &self.profiles,
            cells: &mut self.cells,
            queue: &mut self.cell_lot_queue,
            parcels: PlannedParcels::new(&self.parcels),
            overlay_bumps: 0,
            inheritance: None,
        }
    }

    /// Makes a plan's parcel changes on the parcel store it was planned on, in its order, and
    /// advances the overlay revision as the plan did. O(changes).
    pub(crate) fn install_cell_lot_plan(&mut self, plan: CellLotPlan) {
        self.parcels.apply_planned(plan.changes);
        self.overlay_revision = self.overlay_revision.wrapping_add(plan.overlay_bumps);
    }

    /// A deferred plan of `regions`, taken from the lot queue, on `cells`, a copy of the live
    /// cell store as it is now, and the parcel store as it is now, with the cached asset sizes;
    /// it takes the paint the commit's stroke erased, which its new cells inherit (`ZONE-09`).
    /// `O(1)`.
    pub(crate) fn defer_cell_lots(
        &mut self,
        cells: CellStore<SharedMaps>,
        regions: Vec<CellBounds>,
        sizes: Vec<CellLotSize>,
    ) -> DeferredCellLots {
        DeferredCellLots {
            config: self.config,
            profiles: Arc::clone(&self.profiles),
            cells,
            parcels: self.parcels.share(),
            regions,
            sizes,
            inherit: self.take_road_paint_sources(),
        }
    }

    /// Installs a deferred plan: the cell entries it wrote, then its parcel calls, as
    /// [`Self::install_cell_lot_plan`] installs a plan made on the live stores. Neither store
    /// may have changed since [`Self::defer_cell_lots`]; the zoning then equals what planning
    /// at the commit would have left (`ROAD-68-G` part 7). O(written entries + changes).
    pub(crate) fn adopt_planned_cell_lots(
        &mut self,
        planned: PlannedCellLots,
    ) -> CellLotGeneration {
        self.cells.adopt_plan(planned.cells);
        self.install_cell_lot_plan(planned.plan);
        planned.report
    }

    /// Plans, as the commit does, generation of `bounds`' invalid cells and then lot derivation
    /// on `cells`, the live store or a copy of it of either kind, with a scratch queue and the
    /// live parcel store, without blockers; returns the report and the uninstalled plan's
    /// parcel changes. Tests' entry for the planner on the view's persistent copy.
    #[cfg(test)]
    pub(crate) fn plan_cell_lots_on<M: CellMaps>(
        &self,
        cells: &mut CellStore<M>,
        graph: &RegionGraph,
        bounds: CellBounds,
        sizes: &[CellLotSize],
    ) -> (CellLotGeneration, Vec<PlannedParcelChange>) {
        let mut queue = CellLotQueue::default();
        let mut planner = CellLotPlanner {
            config: &self.config,
            profiles: &self.profiles,
            cells,
            queue: &mut queue,
            parcels: PlannedParcels::new(&self.parcels),
            overlay_bumps: 0,
            inheritance: None,
        };
        planner.prepare_generated_cells(
            graph,
            bounds.expanded(f64::from(MAX_PARCEL_FRONTAGE_M)),
            |_| false,
        );
        let report = planner.derive_cell_lots(graph, bounds, sizes, |_, _| false);
        (report, planner.finish().changes)
    }

    /// Derives new disjoint lots around a changed painted area using compatible asset sizes,
    /// planned and installed at once ([`CellLotPlanner::derive_cell_lots`]); tests' entry.
    #[cfg(test)]
    pub(crate) fn derive_cell_lots(
        &mut self,
        graph: &RegionGraph,
        bounds: CellBounds,
        sizes: &[CellLotSize],
        blocked: impl Fn(&[DVec2; 4], u16) -> bool + Sync,
    ) -> CellLotGeneration {
        let mut planner = self.cell_lot_planner();
        let report = planner.derive_cell_lots(graph, bounds, sizes, blocked);
        let plan = planner.finish();
        self.install_cell_lot_plan(plan);
        report
    }
}

impl DeferredCellLots {
    /// Plans the regions in order, as the commit would have, with `blocked` answering the
    /// building-site and road tests from the commit's snapshots. Releases the parcel store
    /// before it returns, so adopting the plan writes the live store in place.
    pub(crate) fn plan(
        mut self,
        graph: &RegionGraph,
        blocked: impl Fn(&[DVec2; 4]) -> bool + Sync,
    ) -> PlannedCellLots {
        let mut queue = CellLotQueue::default();
        let mut planner = CellLotPlanner {
            config: &self.config,
            profiles: &self.profiles,
            cells: &mut self.cells,
            queue: &mut queue,
            parcels: PlannedParcels::new(&self.parcels),
            overlay_bumps: 0,
            inheritance: None,
        }
        .inheriting(self.inherit);
        let mut report = CellLotGeneration::default();
        for &bounds in &self.regions {
            report.absorb(planner.plan_region(graph, bounds, &self.sizes, &blocked));
        }
        report.inherited = planner.take_inherited();
        let plan = planner.finish();
        drop(self.parcels);
        PlannedCellLots {
            cells: self.cells,
            plan,
            report,
        }
    }
}

impl CellLotGeneration {
    /// Adds one region's report to a plan's.
    pub(crate) fn absorb(&mut self, report: CellLotGeneration) {
        self.candidates += report.candidates;
        self.created.extend(report.created);
        self.retired.extend(report.retired);
        self.reattached.extend(report.reattached);
    }
}

impl<M: CellMaps> CellLotPlanner<'_, M> {
    /// One region of a lot plan: generates the invalid cells of `bounds` and its lot reach,
    /// then derives its lots, with `blocked` testing footprints against building sites and
    /// fields. The live plan and a deferred one plan each region through here.
    pub(crate) fn plan_region(
        &mut self,
        graph: &RegionGraph,
        bounds: CellBounds,
        sizes: &[CellLotSize],
        blocked: &(impl Fn(&[DVec2; 4]) -> bool + Sync),
    ) -> CellLotGeneration {
        let phase = crate::debug::Channel::EconomyPhases
            .enabled()
            .then(std::time::Instant::now);
        // Share cell selection's completeness cache, including local dirty envelopes.
        // Growth can depend on a front row just outside the changed paint's chunk.
        let reach = bounds.expanded(f64::from(MAX_PARCEL_FRONTAGE_M));
        self.prepare_generated_cells(graph, reach, blocked);
        let generation_ms = phase.map_or(0.0, |start| start.elapsed().as_secs_f64() * 1000.0);
        let phase = phase.map(|_| std::time::Instant::now());
        // Inherited paint invalidates the cells it pins, which generated while it was erased:
        // they generate again with it before the lots derive, as a load generates them
        // (`ZONE-28`, `ZONE-29`). Each pass paints at least one cell more, so it ends.
        while self.inherit_paint() {
            self.prepare_generated_cells(graph, reach, blocked);
        }
        let inheritance_ms = phase.map_or(0.0, |start| start.elapsed().as_secs_f64() * 1000.0);
        let phase = phase.map(|_| std::time::Instant::now());
        let report = self.derive(graph, bounds, sizes, &|corners, _| blocked(corners), blocked);
        crate::debug_log!(
            "economy_phases",
            "cell_lot_detail generation_ms={:.3} inheritance_ms={:.3} derivation_ms={:.3} candidates={} created={} retired={} reattached={}",
            generation_ms,
            inheritance_ms,
            phase.map_or(0.0, |start| start.elapsed().as_secs_f64() * 1000.0),
            report.candidates,
            report.created.len(),
            report.retired.len(),
            report.reattached.len()
        );
        report
    }

    /// Hands `paint`, the paint a road edit erased (`ZONE-09`, `ZONE-14`; PLAN-RL 2.2), on to the
    /// cells this plan lays over it: after each region's generation, every cell over an erased
    /// one, unpainted and unclaimed, not one the edit's pieces cover (`paint.covered`) and in
    /// chunks whose generation is current (no later region of the plan can still drop it), takes
    /// the paint of the erased cell its footprint overlaps most by area, ties to the lowest
    /// erased key; a released cell regenerated in place takes its own paint back; a cell over no
    /// erased cell stays unpainted. The region's lot derivation follows, so inherited paint gets
    /// lots in the same plan. [`Self::take_inherited`] gives the cells painted. Call before the
    /// first region. O(erased cells).
    pub(crate) fn inheriting(mut self, paint: Option<RoadPaint>) -> Self {
        let Some(paint) = paint else {
            return self;
        };
        let sources: Vec<_> = paint
            .cells
            .iter()
            .filter_map(|&(key, profile)| {
                let frame = self.cells.frame(key.grid)?;
                Some((key, profile, frame.corners(key.x, key.y)))
            })
            .collect();
        debug_assert!(paint.covered.is_sorted());
        // Each released cell is held for generation (`ZONE-29`): it pins and conflicts as the
        // paint it takes back in place will, so the cells around it generate once, as a load
        // generates them, and only where the paint lands elsewhere do they generate again. The
        // erase invalidated every held cell's halo; one generated again since read the cell
        // unreserved and generates once more.
        let mut held = Vec::new();
        for &(key, ..) in &sources {
            if paint.covered.binary_search(&key).is_err() && self.cells.hold(key) {
                held.push(key);
                if let Some(halo) = self.cells.paint_halo(key)
                    && self.cells.generation_partly_current(halo)
                {
                    self.cells.invalidate_generated_cells(halo);
                }
            }
        }
        self.inheritance = Some(Inheritance {
            erase: paint.erase,
            sources,
            covered: paint.covered,
            inherited: Vec::new(),
            held,
            passed_epoch: None,
        });
        self
    }

    /// The paint this plan handed on ([`Self::inheriting`]): the cells it painted with their
    /// paint, sorted by key, named by the stroke's erase; `None` without inheritance or when no
    /// cell inherited.
    pub(crate) fn take_inherited(&mut self) -> Option<RoadPaint> {
        let inheritance = self.inheritance.take()?;
        // A cell still held took no paint in the plan: its land reads unreserved from now on.
        for &key in &inheritance.held {
            self.cells.release_hold(key);
            if let Some(halo) = self.cells.paint_halo(key) {
                self.cells.invalidate_generated_cells(halo);
            }
        }
        let mut cells = inheritance.inherited;
        cells.sort_unstable();
        // The road's pieces block every covered cell, which the plan's generation dropped.
        debug_assert!(
            inheritance
                .covered
                .iter()
                .all(|&key| self.cells.profile(key).is_none()),
            "a covered cell stands after the plan"
        );
        (!cells.is_empty()).then_some(RoadPaint {
            erase: inheritance.erase,
            cells,
            covered: Vec::new(),
        })
    }

    // Paints the new cells over the erased ones as [`Self::inheriting`] says, after a region's
    // generation; a cell decided before is painted or stays unpainted, so deciding again changes
    // nothing. A pass after which no chunk's generation completed and no claim was released
    // (the store's eligibility epoch unchanged) finds no new candidate and is skipped (round
    // RL2: about half of a stroke's regions generate nothing). A held cell that takes its own
    // paint back in place is released and changes nothing generation read (`ZONE-29`). Every
    // other painted cell invalidates its paint halo, as a paint edit does: its cells generated
    // while it stood unpainted, and its paint pins its grid against them; so does a held cell
    // the generation dropped, whose land they read as reserved. Returns whether it invalidated
    // a halo, which the caller generates again. O(erased cells * cells over each) plus the paint
    // writes and the invalidated halos' chunks, O(1) for a skipped pass.
    fn inherit_paint(&mut self) -> bool {
        let Some(inheritance) = self.inheritance.as_mut() else {
            return false;
        };
        let epoch = self.cells.eligibility_epoch();
        if inheritance.passed_epoch == Some(epoch) {
            return false;
        }
        inheritance.passed_epoch = Some(epoch);
        let cells = &*self.cells;
        // (new cell, erased cell, its paint, shared area), the erased cells in key order.
        let mut overlaps = Vec::new();
        for &(source, profile, corners) in &inheritance.sources {
            cells.visit_in_bounds(CellBounds::from_points(corners), |key| {
                if inheritance.covered.binary_search(&key).is_ok()
                    || cells.profile(key) != Some(0)
                    || cells.lot(key) != Some(0)
                {
                    return;
                }
                let Some(frame) = cells.frame(key.grid) else {
                    return;
                };
                let footprint = frame.corners(key.x, key.y);
                // A cell a later region may still regenerate waits for it: painted now, it would
                // pin its old grid against the edit's new one. It inherits at the latest after
                // its own region's generation, before that region's lots derive: a region
                // generates its chunks and those within a lot's reach around it.
                if !cells.generation_current(CellBounds::from_points(footprint)) {
                    return;
                }
                let area = convex_overlap_area(&footprint, &corners);
                if area > 0.0 {
                    overlaps.push((key, source, profile, area));
                }
            });
        }
        // Stable, so each cell's erased cells stay in key order and the first largest area is
        // the lowest key's.
        overlaps.sort_by_key(|&(key, ..)| key);
        let mut chosen: Vec<(u16, CellKey)> = overlaps
            .chunk_by(|a, b| a.0 == b.0)
            .map(|group| {
                let best = group
                    .iter()
                    .fold(group[0], |best, &next| if next.3 > best.3 { next } else { best });
                (best.2, best.0)
            })
            .collect();
        chosen.sort_unstable();
        for run in chosen.chunk_by(|a, b| a.0 == b.0) {
            let keys: Vec<_> = run.iter().map(|&(_, key)| key).collect();
            let painted = self.cells.paint_free_cells(&keys, run[0].0);
            debug_assert!(painted, "new cells are unpainted and unclaimed");
        }
        let mut regenerate = false;
        for &(_, key) in &chosen {
            if !self.cells.release_hold(key)
                && let Some(halo) = self.cells.paint_halo(key)
            {
                self.cells.invalidate_generated_cells(halo);
                regenerate = true;
            }
        }
        // A held cell neither held nor painted now was dropped by a generation.
        let cells = &mut *self.cells;
        inheritance.held.retain(|&key| {
            if cells.held(key) {
                return true;
            }
            if cells.profile(key).is_none_or(|profile| profile == 0)
                && let Some(halo) = cells.paint_halo(key)
            {
                cells.invalidate_generated_cells(halo);
                regenerate = true;
            }
            false
        });
        if !chosen.is_empty() {
            inheritance
                .inherited
                .extend(chosen.iter().map(|&(profile, key)| (key, profile)));
            self.overlay_bumps += 1;
        }
        regenerate
    }

    /// Ends the plan, leaving its parcel changes for the installer.
    pub(crate) fn finish(self) -> CellLotPlan {
        CellLotPlan {
            changes: self.parcels.into_changes(),
            overlay_bumps: self.overlay_bumps,
        }
    }

    /// Takes the next region of the plan's `cell lots` queue (`SIM-02-H`): the oldest queued
    /// chunk, chunks marked together in coordinate order, then chunks awaiting a catalog
    /// refresh. Without reservations nothing needs lots and the queue empties. O(1) amortized.
    pub(crate) fn pop_dirty_cell_lot_region(&mut self) -> Option<CellBounds> {
        self.queue.pop_region(self.cells)
    }

    /// Refreshes only cold or invalidated cell geometry of the plan's cells before deriving
    /// lots, with the same parcel and caller-owned blockers as direct generation. Plans create,
    /// reattach and retire cell lots only, never authored parcels, so the parcel store the plan
    /// started from excludes the same cells as the plan's view of it.
    pub(crate) fn prepare_generated_cells(
        &mut self,
        graph: &RegionGraph,
        bounds: CellBounds,
        blocked: impl Fn(&[DVec2; 4]) -> bool + Sync,
    ) -> CellGeneration {
        let parcels = self.parcels.base();
        self.cells
            .ensure_generated_in_bounds(graph, self.config, bounds, |corners| {
                super::super::cell_editing::overlaps_parcels(parcels, corners) || blocked(corners)
            })
    }

    /// Derives new disjoint lots around a changed painted area using compatible asset sizes.
    /// Existing lots remain fixed. Every free frontage run the area's front cells lie on is cut
    /// whole, also beyond the area (`ZONE-20`, [`runs`]); its cells beyond the generated ones
    /// generate without site blockers, as the tests' entries prepare them. Source frontage and
    /// all coverage are checked before publishing any parcel. Tests' entry; a region plans
    /// through [`Self::plan_region`].
    #[cfg(test)]
    pub(crate) fn derive_cell_lots(
        &mut self,
        graph: &RegionGraph,
        bounds: CellBounds,
        sizes: &[CellLotSize],
        blocked: impl Fn(&[DVec2; 4], u16) -> bool + Sync,
    ) -> CellLotGeneration {
        self.derive(graph, bounds, sizes, &blocked, &|_| false)
    }

    // The one compiled copy of the derivation pipeline per map kind (`CODE-28`): `blocked` is a
    // trait object, so a caller's closure costs one indirect call per tested footprint instead
    // of its own instance of the parallel refresh and proposal passes. `site_blocked` is the
    // generation's blocker for the cells a run reaches beyond the prepared region.
    fn derive(
        &mut self,
        graph: &RegionGraph,
        bounds: CellBounds,
        sizes: &[CellLotSize],
        blocked: &(dyn Fn(&[DVec2; 4], u16) -> bool + Sync),
        site_blocked: &(dyn Fn(&[DVec2; 4]) -> bool + Sync),
    ) -> CellLotGeneration {
        if !bounds.is_valid() {
            return CellLotGeneration::default();
        }
        // Godot's main thread derives lots after its zoning edits, outside any pool (CODE-17).
        crate::thread_pools::install(|| {
            self.derive_cell_lots_in_pool(graph, bounds, sizes, blocked, site_blocked)
        })
    }

    fn derive_cell_lots_in_pool(
        &mut self,
        graph: &RegionGraph,
        bounds: CellBounds,
        sizes: &[CellLotSize],
        blocked: &(dyn Fn(&[DVec2; 4], u16) -> bool + Sync),
        site_blocked: &(dyn Fn(&[DVec2; 4]) -> bool + Sync),
    ) -> CellLotGeneration {
        let cell_m = f64::from(self.config.zone_cell_m);
        let mut sizes: Vec<_> = sizes
            .iter()
            .copied()
            .filter(|size| {
                size.width > 0
                    && size.depth > 0
                    && usize::from(size.depth) <= CELL_DEPTH
                    && f64::from(size.width) * cell_m <= f64::from(MAX_PARCEL_FRONTAGE_M)
                    && size.profile != 0
                    && self.profiles.profile_by_runtime_id(size.profile).is_some()
            })
            .collect();
        sizes.sort_unstable();
        sizes.dedup();
        let (retired, reattached) = self.refresh_existing_cell_lots(graph, bounds, &sizes, blocked);
        let Some(reach) = sizes.iter().map(|s| s.width.max(u16::from(s.depth))).max() else {
            return CellLotGeneration {
                retired,
                reattached,
                ..CellLotGeneration::default()
            };
        };
        // A changed rear cell can enable a lot whose frontage lies outside the edit rectangle.
        // The maximum supported asset extent bounds this dependency; existing lots never move.
        let seeds = self.run_seeds(bounds.expanded(f64::from(reach) * cell_m));
        let depth = sizes.iter().map(|size| i32::from(size.depth)).max().unwrap_or(1);
        let runs = self.frontage_runs(graph, seeds, depth, site_blocked);
        let (candidates, created) = self.cut_runs(graph, &runs, &sizes, blocked);
        CellLotGeneration {
            candidates,
            created,
            retired,
            reattached,
            inherited: None,
        }
    }

    fn refresh_existing_cell_lots(
        &mut self,
        graph: &RegionGraph,
        bounds: CellBounds,
        sizes: &[CellLotSize],
        blocked: &(dyn Fn(&[DVec2; 4], u16) -> bool + Sync),
    ) -> (Vec<ParcelId>, Vec<ParcelId>) {
        let mut candidates = Vec::new();
        self.parcels.visit_in_bounds(
            Vector2::new(bounds.min.x as f32, bounds.min.y as f32),
            Vector2::new(bounds.max.x as f32, bounds.max.y as f32),
            |parcel| {
                if parcel.cell_lot().is_some() {
                    candidates.push(parcel.id());
                }
            },
        );
        let cell_m = self.config.zone_cell_m;
        let mut plans: Vec<_> = candidates
            .par_iter()
            .filter_map(|&id| {
                let parcel = self.parcels.get(id)?;
                let lot = parcel.cell_lot()?;
                let profile = parcel.zone_profile_runtime_id();
                let occupied = !parcel.is_available();
                let attachment = self
                    .cells
                    .frame(lot.origin().grid)
                    .and_then(|frame| self.cells.lot_road_geometry(lot, frame, graph, occupied));
                if occupied {
                    // Geometry refresh preserves occupied reservations; allocator maintenance
                    // owns road-policy removal and redevelopment. Use complete current frontage;
                    // losing support must not transfer them to a nearby unrelated road.
                    return attachment.map(|(_, geometry)| (id, Some(geometry)));
                }
                // A corner size supports only a lot of exactly its size with a road on its hand.
                let supported_asset = sizes.iter().any(|size| match size.corner {
                    None => {
                        size.profile == profile
                            && f32::from(size.width) * cell_m <= parcel.frontage_m()
                            && f32::from(size.depth) * cell_m <= parcel.depth_m()
                    }
                    Some(hand) => {
                        size.profile == profile
                            && size.width == lot.width()
                            && size.depth == lot.depth()
                            && attachment
                                .as_ref()
                                .is_some_and(|(_, geometry)| geometry.corner_roads.on(hand).is_some())
                    }
                });
                let invalid = !supported_asset
                    || attachment.is_none()
                    || self.cells.lot_profile(lot) != Some(profile)
                    || self.cells.frame(lot.origin().grid).is_none_or(|frame| {
                        overlaps_road_corridors(graph, &lot.corners(frame))
                            || blocked(&lot.corners(frame), profile)
                    });
                Some((
                    parcel.id(),
                    attachment
                        .map(|(_, geometry)| geometry)
                        .filter(|_| !invalid),
                ))
            })
            .collect();
        plans.sort_unstable_by_key(|(id, _)| *id);
        let mut retired = Vec::new();
        let mut reattached = Vec::new();
        for (id, geometry) in plans {
            if let Some(geometry) = geometry {
                if self.parcels.get(id).is_some_and(|parcel| {
                    parcel.edge_idx() != geometry.edge_idx
                        || parcel.side() != geometry.side
                        || parcel.frontage_center_t() != geometry.frontage_center_t
                        || parcel.corner_roads() != geometry.corner_roads
                }) {
                    self.parcels.replace_geometry(id, geometry);
                    reattached.push(id);
                }
            } else if let Some(lot) = self.parcels.get(id).and_then(|parcel| parcel.cell_lot()) {
                let released = self.cells.release_lot(lot, id.raw());
                debug_assert!(released);
                self.parcels.remove_local(id);
                retired.push(id);
            }
        }
        if !reattached.is_empty() || !retired.is_empty() {
            self.overlay_bumps += 1;
        }
        (retired, reattached)
    }

    /// Claims a derived lot on the plan after the caller has validated road access and external
    /// sites. Paint, ownership, world bounds and parcel conflicts are rechecked before any
    /// write; the rectangle is always reconstructed from its grid.
    pub(crate) fn claim_prevalidated_cell_lot(
        &mut self,
        lot: CellLot,
        edge_idx: usize,
        side: i8,
        frontage_center_t: f32,
        profile: u16,
        corner_roads: CornerRoads,
    ) -> Option<ParcelId> {
        if super::super::validation::validate_profile(self.profiles, profile).is_err()
            || !self.cells.can_claim_lot(lot, profile)
            || !matches!(side, -1 | 1)
            || !frontage_center_t.is_finite()
            || !(0.0..=1.0).contains(&frontage_center_t)
        {
            return None;
        }
        let frame = self.cells.frame(lot.origin().grid)?;
        let mut geometry = lot.geometry(frame, edge_idx, side, frontage_center_t);
        geometry.corner_roads = corner_roads;
        if !parcels::geometry_inside_world(&geometry, self.config.width_m, self.config.height_m)
            || self.parcels.overlaps_existing(&geometry)
        {
            return None;
        }
        let id = self.parcels.insert_new(geometry, profile);
        if !self.cells.claim_lot(lot, id.raw(), profile) {
            self.parcels.remove_local(id);
            return None;
        }
        self.parcels.set_cell_lot(id, lot);
        self.overlay_bumps += 1;
        Some(id)
    }

    // The lot of `size` whose lowest front cell is `seed` on `boundary`, when its cells are
    // free with the size's paint, its whole front row fronts one eligible road, a corner size
    // has its side road, and no road corridor or blocker meets it.
    fn cell_lot_proposal(
        &self,
        seed: CellKey,
        boundary: CellFrontage,
        size: CellLotSize,
        graph: &RegionGraph,
        blocked: &(dyn Fn(&[DVec2; 4], u16) -> bool + Sync),
    ) -> Option<Proposal> {
        let frame = self.cells.frame(seed.grid)?;
        let lot = CellLot::from_frontage(seed, size.width, size.depth, boundary)?;
        if !self.cells.can_claim_lot(lot, size.profile) {
            return None;
        }
        let (frontage, geometry) = self.cells.lot_road_geometry(lot, frame, graph, false)?;
        let corners = lot.corners(frame);
        if size
            .corner
            .is_some_and(|hand| geometry.corner_roads.on(hand).is_none())
            || overlaps_road_corridors(graph, &corners)
            || blocked(&corners, size.profile)
        {
            return None;
        }
        Some(Proposal {
            seed,
            frame,
            frontage,
            size,
            lot,
            geometry,
        })
    }
}

// A lot's road tests read only the cell store, so a free lot's plot (`ZONE-21`) is tested as a
// planned lot is.
impl<M: CellMaps> CellStore<M> {
    /// The lot's front road and geometry, with the roads along its sides (`ZONE-15` rule C1).
    pub(in crate::simulation::zoning::system) fn lot_road_geometry(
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
