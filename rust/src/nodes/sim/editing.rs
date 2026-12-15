// SPDX-License-Identifier: GPL-3.0-or-later

//! Logic for modifying simulation state (road placement, terrain sculpt, zoning, edge editing).

mod terrain_brush;

pub(crate) use terrain_brush::{
    BuildingHandle, GameTerrainStroke, TerrainBrushMode, TerrainProtection, TerrainStrokeHeights,
};

use crate::config;
use crate::debug_log;
use crate::nodes::sim::core::{
    CoreLand, RoadEditPlan, RoadEditSite, RoadLandTake, RoadRejection,
    SERVICE_BUILD_COST_PER_LOT_CELL, SimCore, TriedGraphEdit, compile_closure, edge_grade,
    steepened_profile,
};
use crate::simulation::zoning::CellPaintUndo;
use crate::simulation::zoning::cells::CellBounds;
use crate::nodes::sim::benchmark::road_edit::RoadEditMetrics;
use crate::nodes::sim::road_tool::validate_road_candidate_against_water;
use crate::nodes::simulation_node::vegetation_api::{self, CANOPY_CLEAR_RADIUS_M};
use crate::simulation::agriculture::PolygonFootprint;
use crate::simulation::buildings::allocator::{
    ExplicitPlacementKind, ExplicitServicePlacementPreview, ExplicitServicePlacementRejection,
    VacatedLot,
};
use crate::simulation::economy::definitions::{
    load_runtime_economy_catalog, load_runtime_economy_tuning,
};
use crate::simulation::network::road_types::cost as road_cost;
use crate::simulation::network::road_edit::{
    FinalizedRoadGeometry, plan_road_edit,
    validate_road_candidate_fast, validate_road_edit,
};
use crate::simulation::network::roadbed::{
    RoadbedDelta, RoadbedRestore, crossing_arm_eligible, visual_roadbed_half_width_m,
};
use crate::simulation::network::roundabouts::ring_near_stroke;
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::vegetation::edits::pack_patch_key;
use crate::traffic_log;
use godot::prelude::*;
use std::collections::HashSet;
use std::time::Instant;

pub(crate) const BULLDOZE_HIGHLIGHT_Y_OFFSET_M: f32 = 0.08;
const BULLDOZE_ROAD_PICK_RADIUS_M: f32 = 24.0;
const BULLDOZE_ROAD_PICK_MARGIN_M: f32 = 0.75;
const ROAD_UNDO_TOPOLOGY_MARGIN_M: f32 = 40.0;

// The land under an explicit building's lot (`ZONE-11`): its take, or the refusal of the
// plotted land it holds.
fn explicit_lot_take(
    land: &CoreLand,
    lot: &[Vector2; 4],
) -> Result<RoadLandTake, ExplicitServicePlacementRejection> {
    let take = RoadLandTake::of_footprint(land, &PolygonFootprint::new(lot), None);
    match take.plotted {
        Some(overlap) => Err(overlap.placement_rejection()),
        None => Ok(take),
    }
}

// The land under a field (`field`) or an extraction area of `owner` (`ZONE-11`): its take, the
// owner's own polygon and lot excepted, or the refusal of the plotted land it holds.
fn work_area_take(
    land: &CoreLand,
    footprint: &PolygonFootprint<'static>,
    owner: usize,
    field: bool,
) -> Result<RoadLandTake, String> {
    let take = RoadLandTake::of_footprint(land, footprint, Some(owner));
    match take.plotted {
        Some(overlap) => Err(overlap.work_area_refusal(field)),
        None => Ok(take),
    }
}

/// An explicit building's hover (`ZONE-11`): the allocator's preview and the zoned land the
/// placement would take, as its commit takes it; empty when the preview is refused, as a
/// refused placement takes nothing.
pub(crate) struct ExplicitPlacementHover {
    /// The pose, the lot's corners and the first refusal.
    pub(crate) preview: ExplicitServicePlacementPreview,
    /// The cells, lots and buildings the placement takes.
    pub(crate) take: RoadLandTake,
}

/// A field's or extraction area's hover (`ZONE-11`): its area and the zoned land it would take,
/// as its commit takes it.
pub(crate) struct WorkAreaPreview {
    /// The polygon's area in square metres.
    pub(crate) area_m2: f32,
    /// The cells, lots and buildings the polygon takes.
    pub(crate) take: RoadLandTake,
}

/// Axis-aligned world bounds of one player polygon, or `None` for fewer than three points.
pub(crate) fn polygon_world_bounds(points: &[Vector2]) -> Option<(Vector2, Vector2)> {
    if points.len() < 3 {
        return None;
    }
    Some(points.iter().fold((points[0], points[0]), |(lo, hi), p| {
        (
            Vector2::new(lo.x.min(p.x), lo.y.min(p.y)),
            Vector2::new(hi.x.max(p.x), hi.y.max(p.y)),
        )
    }))
}

// The cell bounds of a [`polygon_world_bounds`] pair.
fn vector_pair_bounds((min, max): (Vector2, Vector2)) -> CellBounds {
    CellBounds::from_points([min, max].map(|p| glam::DVec2::new(f64::from(p.x), f64::from(p.y))))
}

/// What a road edit's land take wrote, for its undo record (`ZONE-09`, `PARCEL-10`).
#[derive(Default)]
pub(crate) struct TakenLand {
    /// The cell paint it erased, which undo restores.
    pub(crate) cells: Option<CellPaintUndo>,
    /// The buildings on built parcels it removed, each with its removal's journal, in the order
    /// removed ([`crate::nodes::sim::core::TakenBuildings`]): the edit's undo restores them.
    pub(crate) buildings: Vec<crate::nodes::sim::core::BuildingRemovalUndo>,
}

/// Result of a road placement attempt after synchronous input validation.
#[derive(Clone, Debug)]
pub(crate) struct RoadAddOutcome {
    /// True when topology was mutated and the command must run road finalization.
    pub(crate) committed: bool,
    /// Deferred treasury charge for the committed physical road length.
    pub(crate) build_cost: f64,
    /// Already adopted local geometry; absent when authoritative preparation must finalize it.
    pub(crate) finalized_geometry: Option<FinalizedRoadGeometry>,
    /// New-stroke descendants from unplanned insertion; adopted geometry carries its own.
    pub(crate) stroke_edges: Vec<usize>,
    /// Wall-clock milliseconds of the undo record, the topology mutation (graph, parcels and
    /// adopted plan) and the cell-lot marks, for the commit breakdown (`ROAD-68-G`).
    pub(crate) stage_ms: RoadAddStageTimes,
    /// The envelopes the cell-lot marks invalidated: the region the stroke regenerates, whose
    /// free paint its land take releases (`ZONE-14`).
    pub(crate) regeneration: Vec<CellBounds>,
}

/// Wall-clock cost of the stages of one accepted road addition.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RoadAddStageTimes {
    pub(crate) undo_ms: f64,
    pub(crate) topology_ms: f64,
    pub(crate) zoning_ms: f64,
}

impl RoadAddOutcome {
    fn rejected() -> Self {
        Self {
            committed: false,
            build_cost: 0.0,
            finalized_geometry: None,
            stroke_edges: Vec::new(),
            stage_ms: RoadAddStageTimes::default(),
            regeneration: Vec::new(),
        }
    }
}

impl SimCore {
    /// Accepts a road only after its roadbed builds, restoring the staged checkpoint otherwise.
    #[cfg(test)]
    pub(crate) fn validate_staged_road_render(&mut self) -> bool {
        self.validate_staged_road_render_installing(
            None,
            None,
            &[],
            false,
            &mut Default::default(),
            true,
        )
    }

    /// As [`Self::validate_staged_road_render`], installing a preview's pieces when they still
    /// apply (`ROAD-68-E`). The installed pieces must not newly cover a plotted reservation (a
    /// field, an extraction area or an explicit building's lot), and every node piece must build;
    /// either refusal rolls the staged edit back with nothing else changed. Then the zoned land
    /// the pieces newly cover is taken (`ZONE-09`, [`RoadLandTake`]): the buildings on its lots
    /// are demolished, the lots removed and the covered cells' paint erased, none of which can
    /// refuse; with them the free paint of `regeneration`, the envelopes the stroke's marks
    /// invalidated, is released to re-lay (`ZONE-14`). No terrain failure rejects the road
    /// (`TERRAIN-07-E`): an accepted edit stages its
    /// graded tiles, adopting the preview's `graded` tiles whose inputs equal the committed ones.
    /// The undo record keeps what the install replaced and the erased paint. True when the edit
    /// is accepted. `plotted_judged`: a batch's dry run already gave `delta`'s plotted verdict
    /// (`ROAD-112` round F2), which holds when `delta` is the one installed. `metrics` receives
    /// the sub-stages' times (`surface_roadbed_ms`, `surface_overlap_ms`, `surface_land_ms`,
    /// `surface_graded_ms`). A stroke with pockets defers grading (`stage_graded` false) until
    /// its final local roadbed has been installed.
    pub(crate) fn validate_staged_road_render_installing(
        &mut self,
        delta: Option<&RoadbedDelta>,
        graded: Option<&crate::nodes::sim::core::GradedPose>,
        regeneration: &[CellBounds],
        plotted_judged: bool,
        metrics: &mut RoadEditMetrics,
        stage_graded: bool,
    ) -> bool {
        let roadbed_start = Instant::now();
        // The graded selection reads the roadbeds before and after the install (`O(1)`).
        let roadbed_before = self.transit_network.roadbed.snapshot();
        let (_, restore, installed_delta) = self.publish_network_surface(false, delta);
        metrics.surface_roadbed_ms = roadbed_start.elapsed().as_secs_f64() * 1000.0;
        let overlap_start = Instant::now();
        // The explicit sites are queried through the site index.
        self.allocator
            .prepare_building_site_query_index(self.config.zone_cell_m);
        let roadbed = &self.transit_network.roadbed;
        let before: Vec<_> = restore.replaced_pieces().collect();
        let installed: Vec<_> = roadbed.installed_pieces(&restore).collect();
        let take = if plotted_judged && installed_delta {
            RoadLandTake::in_core_judged(self, &installed, &before)
        } else {
            RoadLandTake::in_core(self, &installed, &before)
        };
        metrics.surface_overlap_ms = overlap_start.elapsed().as_secs_f64() * 1000.0;
        if let Some(overlap) = take.plotted {
            self.rollback_staged_road_edit(Some(&restore));
            let rejection = overlap.rejection(self);
            self.last_road_timing = format!("rejected={}", rejection.reason);
            debug_log!(
                "road",
                "road_commit_rejected reason={} rollback=true",
                rejection.reason
            );
            self.last_road_rejection = Some(rejection);
            return false;
        }
        if let Some(&node) = roadbed.failed_nodes().first() {
            let reason = format!(
                "node_piece_failed node={node} error={:?}",
                roadbed.node_error(node)
            );
            self.rollback_staged_road_edit(Some(&restore));
            self.last_road_timing = format!("rejected=render_geometry_invalid {reason}");
            self.last_road_rejection = Some(RoadRejection::new(
                "render_geometry_invalid",
                format!(
                    "the road surface failed to build after the edit ({reason}); the edit was \
                     rolled back"
                ),
            ));
            debug_log!(
                "road",
                "road_commit_rejected reason=render_geometry_invalid detail={} rollback=true",
                reason
            );
            return false;
        }
        // Nothing below refuses the edit.
        let land_start = Instant::now();
        let TakenLand {
            cells: erased_paint,
            buildings: taken,
        } = self.take_land_for_edit(take, Some(regeneration));
        metrics.surface_land_ms = land_start.elapsed().as_secs_f64() * 1000.0;
        let graded_start = Instant::now();
        let graded = if stage_graded {
            self.stage_committed_graded_tiles(roadbed_before, graded)
        } else {
            None
        };
        metrics.surface_graded_ms = graded_start.elapsed().as_secs_f64() * 1000.0;
        let stats = self.last_graded_stats;
        metrics.graded_select_ms = stats.select_ms;
        metrics.graded_bake_ms = stats.bake_ms;
        metrics.graded_adopted = stats.adopted;
        metrics.graded_baked = stats.baked;
        if self.transit_network.road_edit_is_staged()
            && let Some(record) = self.undo_stack.back_mut()
        {
            record.roadbed = Some(restore);
            record.graded = graded;
            record.cells = erased_paint;
        }
        if self.transit_network.road_edit_is_staged() {
            self.keep_taken_buildings(taken);
        }
        self.accept_staged_road_edit();
        true
    }

    // Takes the zoned land of an accepted road edit, applied on the graph (`ZONE-09`; the
    // in-place edits, `ZONE-10`; the placements, `ZONE-11`): demolishes the buildings on the
    // lots it covers, removes those lots and the authored parcels it covers, then releases the
    // free paint of `regeneration`, the envelopes the edit's marks invalidated, and of the
    // covered cells' and removed authored parcels' halos, which the take invalidates
    // (`ZONE-14`, PLAN-RL 2.1; `Some(&[])` those halos only: a crossing toggle, a class change
    // off the ground; `None` nothing: a placement taking no zoned land): the empty lots there
    // are removed, and one erase takes the covered cells' paint and the released cells', whose
    // inverse it returns for the undo record. The edit's lot plan re-lays the released cells as
    // unpainted ones and hands their paint on to the cells it lays over them. Lot regions around
    // the removed lots and covered cells are queued for that plan. O(the take's buildings, lots
    // and cells + reserved cells in the envelopes) plus one parallel agent scan per batch
    // (`demolish_for_road`). Runs in the shared pool: the in-place edits (cross-section,
    // pocket, roundabout, class, crossing) call it on Godot's main thread, and the
    // demolition's remaps are parallel (CODE-17); a caller already in the pool runs it inline.
    //
    // The buildings on built parcels the edit covers (`PARCEL-10`) are removed after the batch,
    // each as the bulldoze removes one, its journal kept for the edit's undo record
    // (`TakenLand::buildings`; [`Self::keep_taken_buildings`]), their parcels released through
    // the one release path (`vacate_land`) at once, on the blocks of the roads before the edit's
    // store follows it, which the journal keeps (`remove_building_journaled`).
    pub(super) fn take_land_for_edit(
        &mut self,
        take: RoadLandTake,
        regeneration: Option<&[CellBounds]>,
    ) -> TakenLand {
        self.take_land(take, regeneration, true)
    }

    // [`Self::take_land_for_edit`]; without `journals`, a placement's take (which has no undo),
    // the buildings on built parcels go with the batch.
    fn take_land(
        &mut self,
        take: RoadLandTake,
        regeneration: Option<&[CellBounds]>,
        journals: bool,
    ) -> TakenLand {
        debug_assert!(take.plotted.is_none());
        self.last_land_release_ms = 0.0;
        if take.is_empty()
            && (regeneration.is_none_or(<[_]>::is_empty) || !self.zoning.cells.has_paint())
        {
            return TakenLand::default();
        }
        crate::thread_pools::install(|| self.take_land_for_edit_in_pool(take, regeneration, journals))
    }

    fn take_land_for_edit_in_pool(
        &mut self,
        take: RoadLandTake,
        regeneration: Option<&[CellBounds]>,
        journals: bool,
    ) -> TakenLand {
        let start = Instant::now();
        // The buildings on built parcels, by handle: the batch's swap-removes renumber them.
        let (on_parcels, batch): (Vec<usize>, Vec<usize>) =
            take.buildings.iter().partition(|&&index| {
                journals
                    && matches!(
                        self.allocator.buildings[index].parcel_id.kind(),
                        crate::simulation::buildings::allocator::LandKind::Built(_)
                    )
            });
        let on_parcels: Vec<_> = (on_parcels.iter())
            .map(|&index| self.allocator.building_handles.handle(index))
            .collect();
        let [removals_ms, sites_ms] = self.demolish_for_road(&batch);
        // A placement's take (no journals) removes buildings on built parcels with the batch:
        // their parcels are released now, so the land under the placement is free when it is
        // placed (round R1b). O(1) with nothing noted.
        if !take.built.is_empty() {
            self.adopt_parcel_book();
        }
        // Test builds audit the parking of each removal's published sites against a rebuild on
        // the edited roads, whose doors the edit refreshes only after its lane rebuild: the
        // audit waits for the edit's end (the tests audit every door there).
        #[cfg(all(test, debug_assertions))]
        let audit = crate::nodes::sim::core::pause_parking_audit(true);
        let journals: Vec<_> = (on_parcels.into_iter())
            .filter_map(|handle| {
                let index = self.allocator.building_handles.resolve(handle)?;
                self.remove_building_journaled(index)
            })
            .collect();
        #[cfg(all(test, debug_assertions))]
        crate::nodes::sim::core::pause_parking_audit(audit);
        // A removed authored parcel's halo is regenerated (`remove_parcels_under_road`), so it
        // is released with the edit's own envelopes (round RL1's deviation 5: a road edit's
        // envelopes contain it; a placement's lot or polygon marks need not).
        let region = regeneration.map(|region| {
            let mut region = region.to_vec();
            region.extend(self.zoning.authored_parcel_halos(&take.lots));
            region
        });
        let lots_start = Instant::now();
        if !take.lots.is_empty() {
            self.zoning.remove_parcels_under_road(&take.lots);
            // Pending spawns resolve their parcel when they start, so a spawn queued for a
            // removed lot is refused there (its door changed); ids are never reused.
            self.allocator.dirty = true;
        }
        let covered = take
            .cells
            .iter()
            .filter(|&&(_, profile)| profile != 0)
            .map(|&(key, _)| key)
            .collect::<Vec<_>>();
        let release_start = Instant::now();
        let (released, released_lots) = region.map_or_else(Default::default, |region| {
            self.zoning.release_painted_cells(&region, &covered)
        });
        if self.zoning.remove_parcels_under_road(&released_lots) > 0 {
            self.allocator.dirty = true;
        }
        let mut painted = covered.clone();
        painted.extend(released);
        painted.sort_unstable();
        painted.dedup();
        let erase_start = Instant::now();
        self.last_land_release_ms = (erase_start - release_start).as_secs_f64() * 1000.0;
        let erased = (!painted.is_empty())
            .then(|| self.zoning.erase_cells_under_road(painted, covered))
            .flatten();
        debug_log!(
            "road",
            "road_commit_land buildings={} built={} lots={} cells={} released_lots={} painted={} removals_ms={:.3} sites_ms={:.3} lots_ms={:.3} release_ms={:.3} erase_ms={:.3} total_ms={:.3}",
            take.buildings.len(),
            take.built.len(),
            take.lots.len(),
            take.cells.len(),
            released_lots.len(),
            erased.as_ref().map_or(0, |undo| undo.erased().len()),
            removals_ms,
            sites_ms,
            (release_start - lots_start).as_secs_f64() * 1000.0,
            (erase_start - release_start).as_secs_f64() * 1000.0,
            erase_start.elapsed().as_secs_f64() * 1000.0,
            start.elapsed().as_secs_f64() * 1000.0
        );
        TakenLand {
            cells: erased,
            buildings: journals,
        }
    }

    // Demolishes `buildings` (descending indices) through the building lifecycle, as the
    // bulldoze does but without undo records (a road undo does not restore them): every one is
    // evacuated first, its households rehoused outside the batch while the zone index that finds
    // their homes is current, then each is removed with its agents, households, shipments,
    // electricity and parcel occupancy. In descending order no swap-remove moves a building
    // still to be removed, so one parallel scan for the agents naming any of them or of the
    // buildings their swap-removes move (the last `buildings.len()` indices) serves the batch,
    // and one for the households; each is repeated only after a removal renumbered its store
    // (no removal renumbers households). Then the site changes are published once (graded
    // terrain, parking, production sites, yards) and the sites' terrain and lot regions are
    // marked. The commit rebuilds the entrances. O(A/p + H/p) per batch plus the removals' own
    // remaps. Returns the removals' and the site publication's times in ms, for the commit's
    // log.
    fn demolish_for_road(&mut self, buildings: &[usize]) -> [f64; 2] {
        if buildings.is_empty() {
            return [0.0; 2];
        }
        let start = Instant::now();
        debug_assert!(buildings.windows(2).all(|pair| pair[0] > pair[1]));
        let mut candidates = Vec::new();
        let mut households_among = Vec::new();
        let mut scanned = None;
        let mut site_bounds = Vec::with_capacity(buildings.len());
        let mut field_bounds = Vec::new();
        for (position, &building_idx) in buildings.iter().enumerate() {
            let stores = (self.agents.agents.len(), self.households.households.len());
            if scanned != Some(stores) {
                let remaining = &buildings[position..];
                let count = self.allocator.buildings.len();
                let mut named: Vec<usize> = remaining
                    .iter()
                    .copied()
                    .chain(count.saturating_sub(remaining.len())..count)
                    .collect();
                named.sort_unstable();
                named.dedup();
                candidates = self.agents.agents_referencing_any_building(&named);
                households_among = self.households.households_referencing_any_building(&named);
                if scanned.is_none() {
                    self.agents.evacuate_buildings_among(
                        buildings,
                        &candidates,
                        &mut self.households,
                        &mut self.allocator,
                        &self.transit_network,
                        &self.region_graph,
                    );
                }
                scanned = Some(stores);
            }
            site_bounds.extend(self.allocator.site_dirty_bounds(building_idx));
            field_bounds.extend(
                self.agriculture
                    .site_for_building(building_idx)
                    .and_then(|site| polygon_world_bounds(&site.polygon_world)),
            );
            let removed = self.allocator.remove_building_for_road(
                building_idx,
                &mut self.zoning,
                &mut self.agents,
                &mut self.households,
                &mut self.logistics,
                &mut self.treasury.balance,
                &candidates,
                &households_among,
            );
            debug_assert!(removed, "a lot's occupant is a building");
        }
        let sites_start = Instant::now();
        self.publish_pending_building_site_changes();
        for bounds in field_bounds {
            self.invalidate_vegetation_over(bounds);
        }
        for bounds in site_bounds {
            self.mark_building_site_terrain_dirty_bounds(bounds);
        }
        self.transit_network.flow_fields.mark_all_dirty();
        self.terrain_dirty = true;
        [
            (sites_start - start).as_secs_f64() * 1000.0,
            sites_start.elapsed().as_secs_f64() * 1000.0,
        ]
    }

    /// Removes every building among `candidates` (ascending; the whole city with `None`) whose
    /// road an edit removed (`SAVE-07`), as the stale building cleanup removes it at its next
    /// daily phase, but now: the cleanup's removal (`remove_incompatible_building`: occupants
    /// evicted, households, freight and electricity settled, the swap remapped through every
    /// store), in descending order so no swap moves a building still to be removed, then once
    /// the building revision, the entrance cache and the site publication. Every edit that
    /// deletes edges calls it after its attachment repair, which reattaches the buildings a live
    /// road takes, so after the edit no building names a removed edge; road undo does not bring
    /// a lot's building back (`ZONE-09`). With `journal` (a street's removal, whose undo record
    /// is the newest), the buildings on built parcels among them go after the rest as a road
    /// edit's take removes one (`remove_building_journaled`, by handle, in descending order),
    /// their journals kept on that record ([`Self::keep_taken_buildings`]), so its undo gives
    /// them back with their parcels, yards and households (`PARCEL-31`). Returns whether it
    /// removed any. `O(candidates / P)`; a removal adds its parallel remaps and one entrance
    /// rebuild, `O(B)`, as the cleanup's; a journaled one the bulldoze's capture,
    /// `O(A / P + H)`.
    pub(crate) fn remove_buildings_of_removed_roads(
        &mut self,
        candidates: Option<&[usize]>,
        journal: bool,
    ) -> bool {
        let mut stale = self
            .allocator
            .buildings_on_removed_roads(&self.region_graph, candidates);
        // Test builds prove the edit's candidates hold every such building of the city.
        #[cfg(test)]
        if candidates.is_some() && crate::debug::work::city_checks() {
            assert_eq!(
                stale,
                self.allocator
                    .buildings_on_removed_roads(&self.region_graph, None),
                "the edit's candidates hold every building naming a removed road"
            );
        }
        if stale.is_empty() {
            return false;
        }
        debug_log!(
            "economy",
            "buildings of removed roads removed at the edit: {:?}",
            stale
        );
        // The buildings on built parcels the undo is to give back, by handle: the lots'
        // removals below renumber them.
        let on_parcels: Vec<_> = if journal {
            let allocator = &self.allocator;
            let built = |&index: &usize| {
                matches!(
                    allocator.buildings[index].parcel_id.kind(),
                    crate::simulation::buildings::allocator::LandKind::Built(_)
                )
            };
            let handles = (stale.iter().filter(|index| built(index)))
                .map(|&index| allocator.building_handles.handle(index))
                .collect();
            stale.retain(|index| !built(index));
            handles
        } else {
            Vec::new()
        };
        if !stale.is_empty() {
            crate::thread_pools::install(|| {
                for &building_idx in stale.iter().rev() {
                    // The edit takes or retires their lots itself (`ZONE-09`).
                    self.allocator.remove_incompatible_building(
                        building_idx,
                        &mut self.zoning,
                        &mut self.agents,
                        &mut self.households,
                        &mut self.logistics,
                        &mut self.treasury.balance,
                        VacatedLot::Keep,
                    );
                }
                self.allocator.bump_building_ref_revision();
                self.allocator
                    .rebuild_entrance_cache(&self.region_graph, &self.transit_network.lane_system);
            });
            self.publish_pending_building_site_changes();
        }
        if !on_parcels.is_empty() {
            let mut indices: Vec<usize> = (on_parcels.iter())
                .filter_map(|&handle| self.allocator.building_handles.resolve(handle))
                .collect();
            indices.sort_unstable_by(|a, b| b.cmp(a));
            let journals = crate::thread_pools::install(|| {
                (indices.into_iter())
                    .filter_map(|index| self.remove_building_journaled(index))
                    .collect()
            });
            self.keep_taken_buildings(journals);
        }
        self.mark_changed_zone_flow_fields();
        true
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BulldozeTargetKind {
    Building,
    Road,
    Vegetation,
}

impl BulldozeTargetKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Building => "building",
            Self::Road => "road",
            Self::Vegetation => "vegetation",
        }
    }
}

/// One resolved object and its immutable hover geometry for a queued bulldoze command.
#[derive(Clone, Debug)]
pub(crate) struct BulldozeTarget {
    kind: BulldozeTargetKind,
    vegetation: Option<vegetation_api::PlantTarget>,
    id: usize,
    center: Vector3,
    points: Vec<Vector3>,
    width_m: f32,
    // What the hover calls the target, when it is more than its kind: a roundabout's ring.
    label: String,
}

fn point_segment_distance_sq_xz(pos: Vector2, a: Vector3, b: Vector3) -> (f32, Vector3) {
    let dx = b.x - a.x;
    let dz = b.z - a.z;
    let len_sq = dx * dx + dz * dz;
    let t = if len_sq > f32::EPSILON {
        (((pos.x - a.x) * dx + (pos.y - a.z) * dz) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let closest = Vector3::new(a.x + dx * t, a.y + (b.y - a.y) * t, a.z + dz * t);
    let off_x = pos.x - closest.x;
    let off_z = pos.y - closest.z;
    (off_x * off_x + off_z * off_z, closest)
}

// How a terrain brush edit ends: a single edit pushes its undo record and runs the rebuilds
// at once; a stroke step joins the stroke's one undo record and leaves the rebuilds to its end.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TerrainBrushEdit {
    Single,
    StrokeStep,
}

// The slope brush's two world-space anchors and their rendered heights.
#[derive(Clone, Copy)]
struct SlopeAnchors {
    start_world: Vector2,
    start_height_m: f32,
    end_world: Vector2,
    end_height_m: f32,
}

impl SlopeAnchors {
    fn apply(&self, terrain: &mut TerrainSystem, x: f32, y: f32, radius: f32, strength: f32) {
        let (start_x, start_y) =
            terrain.world_to_grid_coords(self.start_world.x, self.start_world.y);
        let (end_x, end_y) = terrain.world_to_grid_coords(self.end_world.x, self.end_world.y);
        terrain.slope_to_segment(
            x,
            y,
            radius,
            start_x,
            start_y,
            self.start_height_m,
            end_x,
            end_y,
            self.end_height_m,
            strength,
        );
    }
}

impl SimCore {
    fn road_commit_full_validation_debug_enabled() -> bool {
        std::env::var("METRUM_DEBUG_ROAD_COMMIT_FULL_VALIDATION")
            .map(|value| !value.is_empty() && value != "0")
            .unwrap_or(false)
    }

    fn begin_terrain_stroke_internal(&mut self) {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        self.terrain_stroke_active = true;
        self.terrain_stroke_has_changes = false;
    }

    fn prepare_batched_terrain_edit_internal(&mut self) {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        if !self.terrain_stroke_active {
            self.begin_terrain_stroke_internal();
        }
        if !self.terrain_stroke_has_changes {
            self.push_undo_state(true, false, true);
            self.terrain_stroke_has_changes = true;
        }
    }

    // The one entry of every terrain brush edit (`TERRAIN-28`): the footprint is clamped to
    // the world, and an edit whose footprint holds no sample of it (wholly outside, or a
    // position or radius that is not finite or not above zero) is refused before it pushes an
    // undo record or marks anything. `brush` writes the heightmap from the grid centre and the
    // radius in cells. A single edit finishes at once; a stroke step leaves the rebuilds to the
    // stroke's end. Cost: the brush's clamped samples plus the marks over the clamped bounds.
    fn terrain_brush_edit(
        &mut self,
        pos: Vector2,
        radius: f32,
        edit: TerrainBrushEdit,
        brush: impl FnOnce(&mut TerrainSystem, f32, f32, f32),
    ) -> Option<[f32; 4]> {
        let margin_m = self.heightmap.render_patch_border_margin_m();
        let Some(bounds) = self
            .heightmap
            .brush_world_bounds(pos.x, pos.y, radius, margin_m)
        else {
            debug_log!(
                "world-editor",
                "terrain_edit_refused x={} z={} radius={} reason=outside_world",
                pos.x,
                pos.y,
                radius
            );
            return None;
        };
        match edit {
            TerrainBrushEdit::Single => {
                // A commit's deferred lots first (`ROAD-68-G` part 7).
                self.adopt_pending_cell_lots();
                self.push_undo_state(true, false, true);
            }
            TerrainBrushEdit::StrokeStep => self.prepare_batched_terrain_edit_internal(),
        }
        let (center_x, center_y) = self.heightmap.world_to_grid_coords(pos.x, pos.y);
        let radius_cells = radius / self.config.terrain_cell_m;
        brush(&mut self.heightmap, center_x, center_y, radius_cells);
        self.mark_terrain_authoring_payload_bounds(bounds);
        if edit == TerrainBrushEdit::Single {
            self.finish_terrain_authoring_edit_internal();
        }
        Some(bounds)
    }

    // Marks what a brush that wrote inside `[min_x, min_z, max_x, max_z]` (world metres, the
    // render patches' border margin included) changes: graded tiles, cell lots, render patches
    // and their payload generations.
    fn mark_terrain_authoring_payload_bounds(&mut self, [min_x, min_z, max_x, max_z]: [f32; 4]) {
        self.record_graded_base_edit([min_x, min_z, max_x, max_z].map(f64::from));
        self.zoning
            .mark_cell_lots_dirty(crate::simulation::zoning::cells::CellBounds {
                min: glam::DVec2::new(f64::from(min_x), f64::from(min_z)),
                max: glam::DVec2::new(f64::from(max_x), f64::from(max_z)),
            });
        let patch_keys = self
            .heightmap
            .render_patch_keys_for_world_bounds(min_x, min_z, max_x, max_z);
        for &(patch_x, patch_z) in &patch_keys {
            self.heightmap.mark_render_patch_dirty(patch_x, patch_z);
        }
        self.bump_terrain_payload_patch_generations(&patch_keys);
        self.terrain_dirty = true;
    }

    fn finish_terrain_authoring_edit_internal(&mut self) {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        // Godot's main thread finishes terrain edits; the rebuilds are parallel (CODE-17).
        crate::thread_pools::install(|| self.finish_terrain_authoring_edit_in_pool());
    }

    fn finish_terrain_authoring_edit_in_pool(&mut self) {
        self.terrain_dirty = true;
        self.mark_local_network_render_dirty();

        // The sync re-grades every road; an edit that leaves one steeper than 1:3, and steeper
        // than before, is refused below (`roads.md` question 37, `ROAD-68-K15` (1)). O(edges),
        // like the sync.
        let roads: HashSet<usize> = (0..self.region_graph.edge_count())
            .filter(|&edge| {
                let edge = self.region_graph.edge(edge);
                !edge.deleted
                    && edge.primary_type == crate::simulation::network::types::TransitType::Road
            })
            .collect();
        let grades_before: std::collections::HashMap<usize, f32> = roads
            .iter()
            .map(|&edge| (edge, edge_grade(&self.region_graph, edge)))
            .collect();
        // The sync rebuilds every lane and renumbers them.
        let lane_identities = self
            .agents
            .capture_lane_identities(&self.transit_network.lane_system);
        self.transit_network
            .sync_to_terrain(&mut self.region_graph, &self.heightmap);
        self.agents
            .restore_lane_identities(&lane_identities, &self.transit_network.lane_system);
        // Terrain edits never move placed roads; only the graph sync above re-grades them.
        self.transit_network
            .roadbed
            .compile_dirty(&self.region_graph);
        // An edit that leaves a node without a layout or profile is rolled back from the undo
        // record it pushed before it began, before anything publishes (`ROAD-68` open question
        // 11 (c)).
        if let Some(&node) = self.transit_network.roadbed.failed_nodes().first() {
            let error = self.transit_network.roadbed.node_error(node);
            debug_log!(
                "world-editor",
                "terrain_edit_rolled_back node={} error={:?}",
                node,
                error
            );
            self.last_road_rejection = Some(RoadRejection::new(
                "node_piece_failed",
                format!(
                    "the terrain edit leaves node {node} without a layout or profile: {error:?}"
                ),
            ));
            self.undo_action_in_pool();
            return;
        }
        // Rolled back the same way from the undo record, which restores the source terrain
        // the sync and the lots read (`TERRAIN-07-E`).
        if let Some(rejection) = steepened_profile(&self.region_graph, &roads, &grades_before) {
            debug_log!(
                "world-editor",
                "terrain_edit_rolled_back reason={} {}",
                rejection.reason,
                rejection.detail
            );
            self.last_road_rejection = Some(rejection);
            self.undo_action_in_pool();
            return;
        }
        // Terrain-authoring APIs publish their snapshot immediately rather than passing through the
        // simulation command finalizer. Build the matching road delta here so NetworkRenderer does
        // not repeatedly observe a newer source generation paired with the previous mesh.
        self.precompute_road_mesh_data();
        self.rebuild_building_entrances_internal();
        self.refresh_authored_water_after_terrain_change();
        // The yards over the edited ground (round YD2, marked by its base record).
        self.publish_pending_yards();
    }

    /// Begins one batched terrain brush stroke.
    pub fn start_terrain_stroke_internal(&mut self) {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        if !self.terrain_stroke_active {
            self.begin_terrain_stroke_internal();
        }
    }

    /// Finalizes one batched terrain brush stroke and runs deferred rebuild work once.
    pub fn end_terrain_stroke_internal(&mut self) -> bool {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        if !self.terrain_stroke_active {
            return false;
        }
        self.terrain_stroke_active = false;
        let had_changes = self.terrain_stroke_has_changes;
        self.terrain_stroke_has_changes = false;
        if had_changes {
            self.finish_terrain_authoring_edit_internal();
        }
        had_changes
    }

    pub(crate) fn rebuild_building_entrances_internal(&mut self) {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        // Godot's main thread runs this after its network edits; the lot refresh, attachment
        // repair and entrance rebuild are parallel: shared pool (CODE-17).
        crate::thread_pools::install(|| {
            // Refresh queued frontage links before copying parcel attachments into live
            // buildings. The cell refresh defers all publication while a road transaction is
            // still staged.
            self.prepare_cell_lots_internal();
            self.allocator
                .repair_road_attachments_after_topology_edit(&self.region_graph, &mut self.zoning);
            // The buildings on built parcels take the road their rectangle projects onto
            // (`docs/parcels.md` section 18.2, rebuild path 2, `PARCEL-10`).
            self.allocator.rederive_parcel_attachments(
                &self.parcels,
                &self.region_graph,
                None,
                self.config.zone_cell_m,
            );
            self.allocator
                .rebuild_entrance_cache(&self.region_graph, &self.transit_network.lane_system);
        });
    }

    pub(super) fn run_building_allocator_maintenance_internal(&mut self) {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        // Main-thread edits run maintenance, whose removals reach parallel rebuilds (CODE-17).
        crate::thread_pools::install(|| {
            self.allocator.maintain(
                0,
                &mut self.zoning,
                &mut self.agents,
                &mut self.households,
                &mut self.logistics,
                &mut self.treasury.balance,
                &mut self.transit_network,
                &mut self.region_graph,
            );
            self.publish_pending_production_site_removals();
            self.mark_changed_zone_flow_fields();
        });
    }

    /// Returns the deterministic building, road or vegetation target for the bulldoze cursor.
    pub(crate) fn get_bulldoze_target_at_internal(
        &mut self,
        world_x: f32,
        world_z: f32,
    ) -> VarDictionary {
        // A hover readies only the site part of a stale zone index (`ALLOC-05`).
        self.prepare_site_queries();
        self.resolve_bulldoze_target(world_x, world_z)
            .map(|target| self.bulldoze_target_dict(&target, false))
            .unwrap_or_else(Self::empty_bulldoze_target_dict)
    }

    /// Resolves and captures one immutable bulldoze command for background execution.
    pub(crate) fn prepare_bulldoze_command_internal(
        &mut self,
        world_x: f32,
        world_z: f32,
    ) -> Option<(BulldozeTarget, VarDictionary)> {
        self.prepare_bulldoze_target_indices();
        let target = self.resolve_bulldoze_target(world_x, world_z)?;
        let payload = self.bulldoze_target_dict(&target, false);
        Some((target, payload))
    }

    /// Executes a previously resolved target if it still identifies the same object.
    ///
    /// Returns whether the deleted object was a road, or `None` when validation/deletion failed.
    pub(crate) fn bulldoze_prepared_target_internal(
        &mut self,
        target: BulldozeTarget,
    ) -> Option<bool> {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        // Index repair and the deletion's rebuilds are parallel: shared pool (CODE-17).
        crate::thread_pools::install(|| {
            self.prepare_bulldoze_target_indices();
            let current = self.resolve_bulldoze_target(target.center.x, target.center.z)?;
            if current.kind != target.kind
                || current.id != target.id
                || current.vegetation != target.vegetation
            {
                return None;
            }
            let road_deleted = current.kind == BulldozeTargetKind::Road;
            self.delete_bulldoze_target(&current)
                .then_some(road_deleted)
        })
    }

    fn delete_bulldoze_target(&mut self, target: &BulldozeTarget) -> bool {
        match target.kind {
            BulldozeTargetKind::Building => self.bulldoze_building(target.id),
            BulldozeTargetKind::Road => self.bulldoze_road_edge(target.id),
            BulldozeTargetKind::Vegetation => target
                .vegetation
                .is_some_and(|plant| vegetation_api::remove_target(self, plant)),
        }
    }

    fn prepare_bulldoze_target_indices(&mut self) {
        self.allocator
            .prepare_building_site_query_index(self.zoning.config.zone_cell_m);
    }

    fn resolve_bulldoze_target(&self, world_x: f32, world_z: f32) -> Option<BulldozeTarget> {
        let pos = Vector2::new(world_x, world_z);
        self.resolve_bulldoze_building_target(pos)
            .or_else(|| self.resolve_bulldoze_road_target(pos))
            .or_else(|| self.resolve_bulldoze_vegetation_target(pos))
    }

    fn resolve_bulldoze_vegetation_target(&self, pos: Vector2) -> Option<BulldozeTarget> {
        let (selected, radius) = vegetation_api::plant_at(self, pos)?;
        let plant = selected.plant;
        // Pack the stored f32 position bits, never the compacted authored-vector index.
        // The center retains those exact coordinates, so resolving there selects this
        // zero-distance plant and reproduces its ID after unrelated authored removals.
        let id = ((u64::from(plant.x.to_bits()) << 32) | u64::from(plant.z.to_bits())) as usize;
        let height = |x, z| {
            self.heightmap.sample_height_world(x, z)
                + BULLDOZE_HIGHLIGHT_Y_OFFSET_M
        };
        let points = (0..16)
            .map(|i| {
                let angle = std::f32::consts::TAU * i as f32 / 16.0;
                let x = plant.x + radius * angle.cos();
                let z = plant.z + radius * angle.sin();
                Vector3::new(x, height(x, z), z)
            })
            .collect();
        Some(BulldozeTarget {
            kind: BulldozeTargetKind::Vegetation,
            vegetation: Some(selected),
            id,
            center: Vector3::new(plant.x, height(plant.x, plant.z), plant.z),
            points,
            width_m: 0.0,
            label: String::new(),
        })
    }

    fn resolve_bulldoze_building_target(&self, pos: Vector2) -> Option<BulldozeTarget> {
        let candidates = self
            .allocator
            .site_candidate_indices_for_bounds(pos.x, pos.y, pos.x, pos.y);
        let mut best: Option<(usize, f32, Vector2)> = None;
        for idx in candidates {
            let Some(site) = self.allocator.building_sites.get(idx) else {
                continue;
            };
            if !site.contains_point(pos) {
                continue;
            }
            let center = site
                .footprint_world
                .iter()
                .copied()
                .fold(Vector2::ZERO, |acc, point| acc + point)
                / site.footprint_world.len().max(1) as f32;
            let dist_sq = (center.x - pos.x).mul_add(center.x - pos.x, (center.y - pos.y).powi(2));
            let replace = best
                .map(|(best_idx, best_dist_sq, _)| {
                    dist_sq < best_dist_sq - f32::EPSILON
                        || ((dist_sq - best_dist_sq).abs() <= f32::EPSILON && idx < best_idx)
                })
                .unwrap_or(true);
            if replace {
                best = Some((idx, dist_sq, center));
            }
        }

        let (building_idx, _, center) = best?;
        let site = self.allocator.building_sites.get(building_idx)?;
        let mut points = Vec::with_capacity(site.footprint_world.len());
        for point in &site.footprint_world {
            points.push(Vector3::new(
                point.x,
                site.support_height_m + BULLDOZE_HIGHLIGHT_Y_OFFSET_M,
                point.y,
            ));
        }
        Some(BulldozeTarget {
            kind: BulldozeTargetKind::Building,
            vegetation: None,
            id: building_idx,
            center: Vector3::new(
                center.x,
                site.support_height_m + BULLDOZE_HIGHLIGHT_Y_OFFSET_M,
                center.y,
            ),
            points,
            width_m: 0.0,
            label: String::new(),
        })
    }

    fn resolve_bulldoze_road_target(&self, pos: Vector2) -> Option<BulldozeTarget> {
        let query_pos = Vector3::new(pos.x, 0.0, pos.y);
        let mut best: Option<(usize, f32, Vector3)> = None;
        // The R-tree's order is unspecified, so the candidates ascend by edge id and the strict
        // comparison below picks by exact distance, then the lowest edge id (`ROAD-68` open
        // question 37).
        let mut candidates = self
            .region_graph
            .get_edges_near_point(query_pos, BULLDOZE_ROAD_PICK_RADIUS_M);
        candidates.sort_unstable();
        for edge_idx in candidates {
            if edge_idx >= self.region_graph.edge_count() {
                continue;
            }
            let edge = self.region_graph.edge(edge_idx);
            if edge.deleted || edge.physical_geometry.len() < 2 {
                continue;
            }
            let sidewalk_width = if edge.allowed_types
                & crate::simulation::network::types::TransitFlags::FOOT
                != 0
            {
                edge.sidewalk_widths.widest_m()
            } else {
                0.0
            };
            let half_width = edge.width.max(config::LANE_WIDTH) * 0.5 + sidewalk_width;
            let threshold_sq = (half_width + BULLDOZE_ROAD_PICK_MARGIN_M).powi(2);
            for pair in edge.physical_geometry.windows(2) {
                let (dist_sq, closest) = point_segment_distance_sq_xz(pos, pair[0], pair[1]);
                if dist_sq > threshold_sq {
                    continue;
                }
                if best.is_none_or(|(_, best_dist_sq, _)| dist_sq < best_dist_sq) {
                    best = Some((edge_idx, dist_sq, closest));
                }
            }
        }

        let (edge_idx, _, closest) = best?;
        let edge = self.region_graph.edge(edge_idx);
        let sidewalk_width =
            if edge.allowed_types & crate::simulation::network::types::TransitFlags::FOOT != 0 {
                edge.sidewalk_widths.widest_m()
            } else {
                0.0
            };
        let width_m = edge.width.max(config::LANE_WIDTH) + sidewalk_width * 2.0;
        // A ring goes whole (D15), so the hover shows and names all of it.
        let (label, outline) = self.ring_hover(edge_idx).unwrap_or_default();
        let hovered = if outline.is_empty() {
            &edge.physical_geometry
        } else {
            &outline
        };
        let mut points = Vec::with_capacity(hovered.len());
        for point in hovered {
            let y = self
                .transit_network
                .roadbed
                .height_at(point.x, point.z)
                .unwrap_or(point.y);
            points.push(Vector3::new(
                point.x,
                y + BULLDOZE_HIGHLIGHT_Y_OFFSET_M,
                point.z,
            ));
        }
        let center_y = self
            .transit_network
            .roadbed
            .height_at(closest.x, closest.z)
            .unwrap_or(closest.y);
        Some(BulldozeTarget {
            kind: BulldozeTargetKind::Road,
            vegetation: None,
            id: edge_idx,
            center: Vector3::new(
                closest.x,
                center_y + BULLDOZE_HIGHLIGHT_Y_OFFSET_M,
                closest.z,
            ),
            points,
            width_m,
            label,
        })
    }

    /// Removes one building with an undo entry, as the bulldoze tool does.
    pub(crate) fn bulldoze_building(&mut self, building_idx: usize) -> bool {
        self.remove_building_for_edit(building_idx, true)
    }

    fn remove_building_for_edit(&mut self, building_idx: usize, record_undo: bool) -> bool {
        if building_idx >= self.allocator.buildings.len() {
            return false;
        }
        // The undo capture and the removal's remaps are parallel; Godot's main thread cancels
        // pending industry outside any pool (CODE-17).
        crate::thread_pools::install(|| self.remove_building_in_pool(building_idx, record_undo))
    }

    fn remove_building_in_pool(&mut self, building_idx: usize, record_undo: bool) -> bool {
        let dirty_bounds = self.allocator.site_dirty_bounds(building_idx);
        // Read while the farm still owns its field: removing it gives the ground back, and the
        // plants the field was hiding have to return with it.
        let field_bounds = self
            .agriculture
            .site_for_building(building_idx)
            .and_then(|site| polygon_world_bounds(&site.polygon_world));
        self.allocator
            .accumulate_pending_site_dirty_bounds(dirty_bounds);
        if record_undo && !self.push_building_removal_undo(building_idx) {
            return false;
        }
        let _ = self.allocator.take_pending_site_dirty_bounds();
        let Some(refund) = self.remove_captured_building(building_idx, dirty_bounds, field_bounds)
        else {
            if record_undo {
                self.undo_stack.pop_back();
            }
            return false;
        };
        if record_undo {
            self.seal_building_removal_undo(refund);
        }
        self.transit_network.flow_fields.mark_all_dirty();
        self.terrain_dirty = true;
        true
    }

    // Removes building `building_idx` as the bulldoze does and returns its journal, sealed as
    // the bulldoze seals one, without putting it on the undo stack: a road edit's take of a
    // building on a built parcel (`PARCEL-10`), whose journal joins the edit's record. `None`
    // when it cannot be captured or removed (nothing changed).
    //
    // Unlike the bulldoze it rebuilds no entrance (round R1b): as the lot batch's removals
    // (`demolish_for_road`), the swap-remove keeps a current entrance cache current, and the
    // edit's own repair after its lane rebuild (`repair_commit_entrances`, the undo's and the
    // in-place edits' repair) derives the entrances of the buildings its roads reach, or the
    // whole cache once when it was stale. The bulldoze's capture and removal: their scans of
    // the agents and households, `O(A / P + H)`, and the zone index kept across the
    // swap-removes, `O(V log V)` (`rebuild_kept_zone_index`), per building taken.
    fn remove_building_journaled(
        &mut self,
        building_idx: usize,
    ) -> Option<crate::nodes::sim::core::BuildingRemovalUndo> {
        let dirty_bounds = self.allocator.site_dirty_bounds(building_idx);
        let field_bounds = self
            .agriculture
            .site_for_building(building_idx)
            .and_then(|site| polygon_world_bounds(&site.polygon_world));
        self.allocator
            .accumulate_pending_site_dirty_bounds(dirty_bounds);
        let mut journal = self.capture_building_removal_undo(building_idx)?;
        let _ = self.allocator.take_pending_site_dirty_bounds();
        let refund =
            self.remove_captured_building_in_place(building_idx, dirty_bounds, field_bounds)?;
        // Its built parcel is released now, on the blocks of the roads before the edit's store
        // follows it: the undo takes those blocks' counts back, whatever blocks the edit leaves
        // there.
        self.adopt_parcel_book();
        journal.released_from = (journal.built_parcel.as_ref())
            .map(|(_, record, _)| self.parcels.blocks_of_built(&record.polygon));
        journal.expected_post_building_ref_revision = self.allocator.building_ref_revision;
        if let Some(lot) = &mut journal.cell_lot {
            self.zoning.seal_cell_lot_removal_undo(lot);
        }
        journal.treasury_refund = refund;
        self.transit_network.flow_fields.mark_all_dirty();
        self.terrain_dirty = true;
        Some(journal)
    }

    // The bulldoze's removal once its journal is captured: occupants evacuated, the building
    // removed through the lifecycle, its sites published and its ground marked, the entrances
    // rebuilt. The treasury's change, the journal's refund; `None` when the allocator refused.
    fn remove_captured_building(
        &mut self,
        building_idx: usize,
        dirty_bounds: Option<(f32, f32, f32, f32)>,
        field_bounds: Option<(Vector2, Vector2)>,
    ) -> Option<f64> {
        let refund =
            self.remove_captured_building_in_place(building_idx, dirty_bounds, field_bounds)?;
        self.rebuild_building_entrances_internal();
        Some(refund)
    }

    // [`Self::remove_captured_building`] without the entrance rebuild, for a road edit's take,
    // whose own repair follows (`remove_building_journaled`).
    fn remove_captured_building_in_place(
        &mut self,
        building_idx: usize,
        dirty_bounds: Option<(f32, f32, f32, f32)>,
        field_bounds: Option<(Vector2, Vector2)>,
    ) -> Option<f64> {
        self.agents.evacuate_building_for_removal(
            building_idx,
            &mut self.households,
            &mut self.allocator,
            &self.transit_network,
            &self.region_graph,
        );
        let treasury_before = self.treasury.balance;
        let removed = self.allocator.remove_building_for_bulldoze(
            building_idx,
            &mut self.zoning,
            &mut self.agents,
            &mut self.households,
            &mut self.logistics,
            &mut self.treasury.balance,
        );
        if !removed {
            return None;
        }
        self.publish_pending_building_site_changes();
        if let Some(bounds) = field_bounds {
            self.invalidate_vegetation_over(bounds);
        }
        if let Some(bounds) = dirty_bounds {
            self.mark_building_site_terrain_dirty_bounds(bounds);
        }
        Some(self.treasury.balance - treasury_before)
    }

    /// Test driver: bulldozes road edge `edge_idx` as the bulldoze tool does.
    #[cfg(test)]
    pub(crate) fn bulldoze_road_edge_for_test(&mut self, edge_idx: usize) -> bool {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        self.bulldoze_road_edge(edge_idx)
    }

    fn bulldoze_road_edge(&mut self, edge_idx: usize) -> bool {
        if edge_idx >= self.region_graph.edge_count() || self.region_graph.edge(edge_idx).deleted {
            return false;
        }
        if self.region_graph.edge(edge_idx).roundabout.is_some() {
            return self.bulldoze_ring(edge_idx);
        }

        let edge = self.region_graph.edge(edge_idx).clone();
        let edge_points = edge.physical_geometry.clone();
        let old_chunks = self.region_graph.get_edge_chunks(edge_idx);
        let start_node = self.region_graph.get_valid_node(edge.start_node);
        let end_node = self.region_graph.get_valid_node(edge.end_node);
        let mut affected_nodes = HashSet::from([start_node, end_node]);
        let mut affected_edges = HashSet::from([edge_idx]);
        for node_id in [start_node, end_node] {
            if node_id as usize >= self.region_graph.node_adjacency_count() {
                continue;
            }
            for &adj_edge_idx in self.region_graph.node_adjacency(node_id) {
                affected_edges.insert(adj_edge_idx);
                let adj_edge = self.region_graph.edge(adj_edge_idx);
                affected_nodes.insert(self.region_graph.get_valid_node(adj_edge.start_node));
                affected_nodes.insert(self.region_graph.get_valid_node(adj_edge.end_node));
            }
        }

        // A removal that leaves a node at either end without a layout or profile is refused,
        // with nothing touched (`ROAD-68` open question 11 (c)); the zoned land the re-laid
        // ends newly cover is taken (`ZONE-10`), read through the site index.
        let ends = HashSet::from([start_node, end_node]);
        self.allocator
            .prepare_building_site_query_index(self.config.zone_cell_m);
        let tried = self.road_edit_site().try_graph_edit(
            &affected_edges,
            &affected_nodes,
            &[],
            |site| {
                let graph = &mut *site.graph;
                graph.delete_edge_locally(edge_idx);
                graph.rebuild_intersection_clips_for_nodes(&affected_nodes);
                graph.finalize_junction_endpoint_profiles(
                    &ends,
                    Some(site.terrain),
                    &mut HashSet::new(),
                );
                HashSet::new()
            },
        );
        // The checkpoint holds the closure as it stands: the removal's undo record.
        let (checkpoint, take) = match tried {
            Ok(TriedGraphEdit { checkpoint, take }) => (checkpoint, take),
            Err(rejection) => {
                debug_log!(
                    "road",
                    "road_removal_rejected edge={} reason={} detail={}",
                    edge_idx,
                    rejection.reason,
                    rejection.detail
                );
                self.last_road_rejection = Some(rejection);
                return false;
            }
        };

        // The road goes before the zoning marks, as in every other road edit: the alignment
        // refresh reads the lines the removal leaves. Marked earlier, a pocket piece beside the
        // removed road kept the record of their joined line, which the load refuses (`SAVE-05`).
        self.region_graph.remove_from_spatial_index(edge_idx);
        self.region_graph.edge_mut(edge_idx).deleted = true;
        self.region_graph.rebuild_adjacency_list();
        // A pocket pair's transition left with one arm is a road end (`ROAD-95`).
        self.region_graph
            .reset_stale_lane_transitions([start_node, end_node]);
        self.region_graph
            .rebuild_intersection_clips_for_nodes(&affected_nodes);
        // The arms left at both ends re-derive their profiles (`ROAD-68` invariant 6); every
        // edge the solve derives touches one of them, so it is in the undo record and rebuilt.
        let mut changed = HashSet::new();
        self.region_graph.finalize_junction_endpoint_profiles(
            &ends,
            Some(&self.heightmap),
            &mut changed,
        );
        debug_assert!(changed.is_subset(&affected_edges));
        // The region the removal regenerates, marked before the take releases its paint
        // (`ZONE-14`): the removed road's rows lose their frontage.
        let regeneration = self
            .zoning
            .mark_cell_lots_for_roads(&self.region_graph, affected_edges.iter().copied());
        // The zoned land the re-laid ends newly cover (`ZONE-10`), before the removed road's
        // parcels are captured, so its undo never restores a taken lot onto erased paint, and
        // while the lanes the evacuation reads are valid.
        let TakenLand {
            cells: erased,
            buildings: taken,
        } = self.take_land_for_edit(take, Some(&regeneration));
        let erased_paint = erased.is_some();
        let parcels = self.zoning.capture_parcel_removal_undo(edge_idx);
        self.push_network_undo_delta(checkpoint, (!parcels.is_empty()).then_some(parcels), erased);
        self.keep_taken_buildings(taken);
        self.zoning.remove_parcels_attached_to_edge(edge_idx);
        self.transit_network
            .mark_surface_dirty_from_sets(&affected_edges, &affected_nodes);
        for point in &edge_points {
            self.transit_network.mark_point_dirty(*point);
        }
        for chunk in old_chunks {
            self.transit_network.cch_dirty_chunks.insert(chunk);
        }
        for &adj_edge_idx in &affected_edges {
            if adj_edge_idx >= self.region_graph.edge_count()
                || self.region_graph.edge(adj_edge_idx).deleted
            {
                continue;
            }
            for chunk in self.region_graph.get_edge_chunks(adj_edge_idx) {
                self.transit_network.cch_dirty_chunks.insert(chunk);
            }
        }

        self.agents.invalidate_lane_ids_for_edges(
            &affected_edges,
            &self.transit_network.lane_system,
            &self.region_graph,
        );
        // Rebuild the same closure we invalidated; a full rebuild renumbers distant live lanes.
        self.transit_network
            .lane_system
            .rebuild_edges_incremental(&mut self.region_graph, &affected_edges);
        self.agents.reattach_invalidated_lanes_for_edges(
            &affected_edges,
            &self.transit_network.lane_system,
            &self.region_graph,
        );
        // A border road's removal cuts the border's trade: its freight settles (`SAVE-06`).
        self.settle_freight_of_unreachable_borders();
        // The rebuilt lanes stand on the roadbed before the entrances sample their kerbs on them
        // and the door lists walk them: a later derivation (any removal's cache rebuild, a load)
        // reads them lifted, and a door whose kerb moved by a rounding kept a stale list
        // (`PARK-14`).
        self.transit_network
            .sync_new_lane_heights(&self.region_graph);
        self.rebuild_building_entrances_internal();
        // The buildings the repair could not reattach go with their road (`SAVE-07`): those
        // within a lot's reach of it, through the 512 m chunk index (the city when stale); those
        // on built parcels as a take, on the removal's undo record (`PARCEL-31`).
        let fronting = self.allocator.attachment_repair_candidates(
            &self.region_graph,
            &HashSet::from([edge_idx]),
            [],
            self.config.zone_cell_m,
        );
        self.remove_buildings_of_removed_roads(fronting.as_deref(), true);
        self.transit_network
            .roadbed
            .compile_dirty(&self.region_graph);
        self.reconcile_parking_frontages(&affected_edges.iter().copied().collect());
        // Deferred like a commit's (D7, `ROAD-68-G`); the road tool's view shares its graph
        // copy (`ROAD-68-E`).
        let routing_graph = self.schedule_cch_rebuild_of_live_graph();
        self.road_tool_publisher.offer_graph(routing_graph);
        self.transit_network.flow_fields.mark_all_dirty();
        self.mark_local_network_render_dirty();
        self.terrain_dirty = true;
        if erased_paint {
            self.plan_lots_after_erase();
        }
        true
    }

    fn empty_bulldoze_target_dict() -> VarDictionary {
        let mut dict = VarDictionary::new();
        dict.set("valid", false);
        dict.set("deleted", false);
        dict.set("kind", GString::new());
        dict
    }

    fn bulldoze_target_dict(&self, target: &BulldozeTarget, deleted: bool) -> VarDictionary {
        let mut points = PackedVector3Array::new();
        for point in &target.points {
            points.push(*point);
        }
        let mut dict = VarDictionary::new();
        dict.set("valid", true);
        dict.set("deleted", deleted);
        dict.set("kind", GString::from(target.kind.as_str()));
        dict.set("id", target.id as i64);
        dict.set("center", target.center);
        dict.set("points", points);
        dict.set("width_m", f64::from(target.width_m));
        dict.set("label", GString::from(target.label.as_str()));
        dict
    }

    /// Sculpts the terrain with a given radius and strength.
    pub fn sculpt_terrain_internal(&mut self, pos: Vector2, radius: f32, strength: f32) {
        self.terrain_brush_edit(pos, radius, TerrainBrushEdit::Single, |terrain, x, y, r| {
            terrain.sculpt(x, y, r, strength);
        });
    }

    /// Applies one batched terrain sculpt step without running deferred rebuild work yet.
    pub fn sculpt_terrain_stroke_step_internal(
        &mut self,
        pos: Vector2,
        radius: f32,
        strength: f32,
    ) {
        self.terrain_brush_edit(
            pos,
            radius,
            TerrainBrushEdit::StrokeStep,
            |terrain, x, y, r| {
                terrain.sculpt(x, y, r, strength);
            },
        );
    }

    /// Moves terrain toward one target rendered height in a circular area.
    pub fn level_terrain_internal(
        &mut self,
        pos: Vector2,
        radius: f32,
        target_height_m: f32,
        strength: f32,
    ) {
        self.terrain_brush_edit(pos, radius, TerrainBrushEdit::Single, |terrain, x, y, r| {
            terrain.level_to_height(x, y, r, target_height_m, strength);
        });
    }

    /// Smooths terrain toward the local neighborhood average in a circular area.
    pub fn smooth_terrain_internal(&mut self, pos: Vector2, radius: f32, strength: f32) {
        self.terrain_brush_edit(pos, radius, TerrainBrushEdit::Single, |terrain, x, y, r| {
            terrain.smooth(x, y, r, strength);
        });
    }

    /// Moves terrain toward a slope defined by two clicked world-space anchor points.
    #[allow(clippy::too_many_arguments)]
    pub fn slope_terrain_internal(
        &mut self,
        pos: Vector2,
        radius: f32,
        start_world: Vector2,
        start_height_m: f32,
        end_world: Vector2,
        end_height_m: f32,
        strength: f32,
    ) {
        let slope = SlopeAnchors {
            start_world,
            start_height_m,
            end_world,
            end_height_m,
        };
        self.terrain_brush_edit(pos, radius, TerrainBrushEdit::Single, |terrain, x, y, r| {
            slope.apply(terrain, x, y, r, strength);
        });
    }

    /// Adds an undulation of `range_m` (crest to trough) and period `wavelength_m` along both
    /// axes to every base sample, `range/2 cos(2 pi x / L) cos(2 pi z / L)` at its world point,
    /// as one brush edit over the whole map (the `metrum-game` scene's `world.wave`).
    pub(crate) fn wave_terrain_internal(&mut self, range_m: f32, wavelength_m: f32) {
        let (width, height) = self.heightmap.world_size();
        let radius = width.hypot(height);
        self.terrain_brush_edit(Vector2::ZERO, radius, TerrainBrushEdit::Single, |terrain, _, _, _| {
            let cell = terrain.cell_size_m();
            let k = std::f32::consts::TAU / wavelength_m;
            for gz in 0..=(height / cell).round() as usize {
                for gx in 0..=(width / cell).round() as usize {
                    let (x, z) = terrain.grid_to_world_coords(gx, gz);
                    let wave = 0.5 * range_m * (k * x).cos() * (k * z).cos();
                    terrain.set_height(gx, gz, terrain.get_height(gx, gz) + wave);
                }
            }
        });
    }

    /// Applies one batched terrain-level step without running deferred rebuild work yet.
    pub fn level_terrain_stroke_step_internal(
        &mut self,
        pos: Vector2,
        radius: f32,
        target_height_m: f32,
        strength: f32,
    ) {
        self.terrain_brush_edit(
            pos,
            radius,
            TerrainBrushEdit::StrokeStep,
            |terrain, x, y, r| {
                terrain.level_to_height(x, y, r, target_height_m, strength);
            },
        );
    }

    /// Applies one batched terrain-smooth step without running deferred rebuild work yet.
    pub fn smooth_terrain_stroke_step_internal(
        &mut self,
        pos: Vector2,
        radius: f32,
        strength: f32,
    ) {
        self.terrain_brush_edit(
            pos,
            radius,
            TerrainBrushEdit::StrokeStep,
            |terrain, x, y, r| {
                terrain.smooth(x, y, r, strength);
            },
        );
    }

    /// Applies one batched terrain-slope step without running deferred rebuild work yet.
    #[allow(clippy::too_many_arguments)]
    pub fn slope_terrain_stroke_step_internal(
        &mut self,
        pos: Vector2,
        radius: f32,
        start_world: Vector2,
        start_height_m: f32,
        end_world: Vector2,
        end_height_m: f32,
        strength: f32,
    ) {
        let slope = SlopeAnchors {
            start_world,
            start_height_m,
            end_world,
            end_height_m,
        };
        self.terrain_brush_edit(
            pos,
            radius,
            TerrainBrushEdit::StrokeStep,
            |terrain, x, y, r| {
                slope.apply(terrain, x, y, r, strength);
            },
        );
    }

    /// Sets or clears the no-building-spawn flag on an edge.
    pub fn set_no_building_spawn_internal(&mut self, edge_idx: i32, enabled: bool) {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        if edge_idx < 0 || edge_idx as usize >= self.region_graph.edge_count() {
            return;
        }
        let edge_idx = edge_idx as usize;
        // A ring never zones (`ROAD-62`).
        if self.region_graph.edge(edge_idx).roundabout.is_some() {
            return;
        }
        self.region_graph.edge_mut(edge_idx).no_building_spawn = enabled;
        // The flag rebuilds no roadbed piece, yet decides whether the edge's sides are streets:
        // the block store is told the edge and follows at once (`PARCEL-06` round W1).
        self.parcels.note_edge(&self.region_graph, edge_idx);
        (self.parcels).update_in_place(&self.region_graph, &self.transit_network.roadbed);
        self.zoning
            .mark_cell_lots_for_roads(&self.region_graph, [edge_idx]);
        if enabled {
            self.run_building_allocator_maintenance_internal();
            self.zoning.remove_parcels_attached_to_edge(edge_idx);
        }
        self.allocator.dirty = true;
        self.rebuild_building_entrances_internal();
    }

    /// Sets the frontage-access policy of an edge by integer enum code.
    pub fn set_vehicle_frontage_access_internal(&mut self, edge_idx: i32, access_int: u8) {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        if edge_idx < 0 || edge_idx as usize >= self.region_graph.edge_count() {
            return;
        }

        let access = match access_int {
            0 => crate::simulation::network::types::VehicleFrontageAccess::SameSideOnly,
            1 => crate::simulation::network::types::VehicleFrontageAccess::BothSides,
            _ => return,
        };

        self.region_graph
            .edge_mut(edge_idx as usize)
            .vehicle_frontage_access = access;
        self.allocator.dirty = true;
        self.rebuild_building_entrances_internal();
    }

    /// Sets the classification of an edge by integer class code (0 Standard, 1 Bridge, 2 Tunnel).
    /// Returns whether the change was applied, with an undo record and a new render generation
    /// marked; the caller publishes the rebuilt pieces
    /// ([`Self::finalize_network_render_products`]), as a crossing toggle's are (`ROAD-121`). A
    /// refused change (a ring, a pocket, water under a grounded road, a closure that would not
    /// compile or would cover plotted land) changes nothing. O(the road's two node closures).
    pub fn set_edge_class_internal(&mut self, edge_idx: i32, class_int: u8) -> bool {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        if edge_idx < 0 || edge_idx as usize >= self.region_graph.edge_count() {
            return false;
        }
        let edge_idx = edge_idx as usize;

        let class = match class_int {
            1 => crate::simulation::network::types::EdgeClass::Bridge,
            2 => crate::simulation::network::types::EdgeClass::Tunnel,
            _ => crate::simulation::network::types::EdgeClass::Standard,
        };
        // A ring edge keeps its class (`ROAD-62`, `roundabout_fixed`).
        if self.region_graph.edge(edge_idx).roundabout.is_some() {
            debug_log!(
                "road",
                "edge_class_change_rejected edge={} reason=roundabout_fixed",
                edge_idx
            );
            return false;
        }
        // A turn pocket stays on the ground (`ROAD-95`, `pocket_requires_surface_road`): its
        // pocket is removed first.
        if class != crate::simulation::network::types::EdgeClass::Standard
            && self.region_graph.edge(edge_idx).pocket.is_some()
        {
            debug_log!(
                "road",
                "edge_class_change_rejected edge={} reason=pocket_edit_first",
                edge_idx
            );
            return false;
        }
        if class == crate::simulation::network::types::EdgeClass::Standard {
            let edge = self.region_graph.edge(edge_idx);
            let points = if edge.physical_geometry.len() >= 2 {
                edge.physical_geometry.as_slice()
            } else {
                edge.geometry.as_slice()
            };
            let half_width_m = visual_roadbed_half_width_m(edge);
            if self
                .watermap
                .road_corridor_overlaps_visible_water(points, half_width_m)
            {
                debug_log!(
                    "road",
                    "edge_class_change_rejected edge={} reason=water_requires_bridge",
                    edge_idx
                );
                return false;
            }
        }

        let edge = self.region_graph.edge(edge_idx);
        let mut affected_nodes = HashSet::from([edge.start_node, edge.end_node]);
        // A structure made or unmade makes or unmakes the joints at its ends, whose neighbours'
        // arms reserve only what a joint needs (`ROAD-145`): their far nodes lay out again.
        let beyond: HashSet<u32> = if edge.class
            != crate::simulation::network::types::EdgeClass::Standard
            || class != crate::simulation::network::types::EdgeClass::Standard
        {
            crate::simulation::network::roadbed::nodes_beyond_joints(&self.region_graph, edge_idx)
                .into_iter()
                .collect()
        } else {
            HashSet::new()
        };
        affected_nodes.extend(beyond.iter().copied());
        // A class whose pieces would not compile at either end, or would cover plotted land, is
        // refused (`ROAD-68` open question 11 (c), `ZONE-10`); the zoned land it newly covers is
        // taken. The take reads the explicit sites through the site index.
        self.allocator
            .prepare_building_site_query_index(self.config.zone_cell_m);
        let incident = affected_nodes
            .iter()
            .flat_map(|&node| {
                let node = self.region_graph.get_valid_node(node);
                self.region_graph.node_adjacency(node).iter().copied()
            })
            .filter(|&edge| !self.region_graph.edge(edge).deleted)
            .chain([edge_idx])
            .collect();
        let tried = self
            .road_edit_site()
            .try_graph_edit(&incident, &affected_nodes, &[], |site| {
                site.apply_edge_class(edge_idx, class, &beyond)
            });
        let TriedGraphEdit { checkpoint, take } = match tried {
            Ok(tried) => tried,
            Err(rejection) => {
                debug_log!(
                    "road",
                    "edge_class_change_rejected edge={} reason={}",
                    edge_idx,
                    rejection.reason
                );
                self.last_road_rejection = Some(rejection);
                return false;
            }
        };
        let changed = self
            .road_edit_site()
            .apply_edge_class(edge_idx, class, &beyond);
        let regeneration = self
            .zoning
            .mark_cell_lots_for_roads(&self.region_graph, [edge_idx]);
        // A deck brought down to the ground takes the zoned land it now covers (`ZONE-10`) and
        // releases the paint of the region it regenerates (`ZONE-14`). A road lifted off the
        // ground keeps its paint pinned, so the lots come back with the ground class (decision
        // D-class, round RL1).
        let regeneration = if class == crate::simulation::network::types::EdgeClass::Standard {
            regeneration
        } else {
            Vec::new()
        };
        let TakenLand {
            cells: erased,
            buildings: taken,
        } = self.take_land_for_edit(take, Some(&regeneration));
        let erased_paint = erased.is_some();
        // The checkpoint holds the whole records the change touches: its undo record (R3-k).
        self.push_network_undo_delta(checkpoint, None, erased);
        self.keep_taken_buildings(taken);
        self.transit_network
            .mark_surface_dirty_for_nodes(&self.region_graph, &affected_nodes);
        if !beyond.is_empty() {
            self.transit_network
                .mark_surface_dirty_from_sets(&changed, &HashSet::new());
            // The arms of the nodes beyond may have moved their mouths: their lanes, the cars on
            // them and the entrances fronting them, as an undo restores them. Godot's main
            // thread runs this edit, and the passes are parallel: shared pool (CODE-17).
            let edges: HashSet<usize> = beyond
                .iter()
                .flat_map(|&node| self.region_graph.node_adjacency(node).iter().copied())
                .filter(|&edge| !self.region_graph.edge(edge).deleted)
                .chain(changed.iter().copied())
                .collect();
            crate::thread_pools::install(|| self.restore_lanes_locally(&edges, &beyond));
        }
        // A new render generation, so the renderer fetches the closure's chunks once their pieces
        // publish (`ROAD-121`).
        self.mark_local_network_render_dirty();

        self.rebuild_building_entrances_internal();
        // Deferred like a commit's (D7, `ROAD-68-G`); it supersedes a pending one.
        self.schedule_cch_rebuild_of_live_graph();
        if erased_paint {
            self.plan_lots_after_erase();
        }
        true
    }

    /// Adds a new road segment to the transit network.
    pub(crate) fn add_road_internal(
        &mut self,
        points: Vec<godot::prelude::Vector3>,
        fwd_lanes: i32,
        bkw_lanes: i32,
    ) -> RoadAddOutcome {
        self.add_road_internal_with_snap(points, fwd_lanes, bkw_lanes, true)
    }

    /// Adds a new road segment to the transit network with optional existing-road snapping.
    pub(crate) fn add_road_internal_with_snap(
        &mut self,
        points: Vec<godot::prelude::Vector3>,
        fwd_lanes: i32,
        bkw_lanes: i32,
        snap_to_existing_roads: bool,
    ) -> RoadAddOutcome {
        self.add_road_internal_with_snap_and_validation(
            points,
            fwd_lanes,
            bkw_lanes,
            snap_to_existing_roads,
            None,
        )
    }

    /// Adds a road while reusing an exact preview only when its authoritative inputs still match.
    pub(crate) fn add_road_internal_with_snap_and_validation(
        &mut self,
        points: Vec<godot::prelude::Vector3>,
        fwd_lanes: i32,
        bkw_lanes: i32,
        snap_to_existing_roads: bool,
        edit_plan: Option<&RoadEditPlan>,
    ) -> RoadAddOutcome {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        // Non-preview callers must also validate final junction geometry, not only the stroke.
        // A join may move a ring's bare nodes (D9, `ROAD-62`), which only a plan does.
        let fallback_plan = if edit_plan.is_none()
            && (!self.allocator.field_clearance.is_empty()
                || self.zoning.cells.has_reservations()
                || ring_near_stroke(&self.region_graph, &points))
        {
            self.allocator
                .prepare_building_site_query_index(self.config.zone_cell_m);
            Some(RoadEditPlan::compile(
                self,
                crate::nodes::sim::core::RoadPreviewRequest {
                    surface_generation: self.road_tool_surface_generation,
                    points: points.clone(),
                    fwd_lanes,
                    bkw_lanes,
                    snap_to_existing_roads,
                    // Plan-less callers draw without the tool's tunnel intent or median.
                    profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
                    median: None,
                    parking: crate::simulation::network::graph::RoadParking::NONE,
                    attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
                },
            ))
        } else {
            None
        };
        let edit_plan = edit_plan.or(fallback_plan.as_ref());
        if let Some(plan) = edit_plan
            && (plan.status(self) != "ready"
                || plan
                    .prepared_input_for(
                        self.road_tool_surface_generation,
                        self.heightmap.source_generation(),
                        &points,
                        fwd_lanes,
                        bkw_lanes,
                        snap_to_existing_roads,
                    )
                    .is_none())
        {
            self.last_road_timing = format!("rejected=road_plan_{}", plan.status(self));
            self.last_road_rejection = Some(plan.rejection(self));
            return RoadAddOutcome::rejected();
        }
        let fwd_lanes_u8 = fwd_lanes.clamp(0, i32::from(u8::MAX)) as u8;
        let bkw_lanes_u8 = bkw_lanes.clamp(0, i32::from(u8::MAX)) as u8;
        let planned_input = edit_plan.and_then(|plan| {
            plan.prepared_input_for(
                self.road_tool_surface_generation,
                self.heightmap.source_generation(),
                &points,
                fwd_lanes,
                bkw_lanes,
                snap_to_existing_roads,
            )
        });
        // Borrow the exact ready solve. Interactive stale/missing plans are rebuilt by the
        // command handler before mutation; plan-less subsystem callers retain full validation.
        let fresh_input;
        let prepared_input = if let Some(prepared) = planned_input {
            prepared
        } else {
            fresh_input = plan_road_edit(
                &points,
                fwd_lanes.clamp(0, i32::from(u8::MAX)) as u8,
                bkw_lanes.clamp(0, i32::from(u8::MAX)) as u8,
                (
                    None,
                    Default::default(),
                    crate::simulation::network::road_types::RoadAttributes::DEFAULT,
                ),
                &self.heightmap,
                &self.region_graph,
                &self.transit_network.roadbed,
                &CoreLand::of(self),
                snap_to_existing_roads,
                crate::simulation::network::road_edit::RoadProfile::FollowGround,
            )
            .0;
            &fresh_input
        };
        let fixed_points = prepared_input.points.clone();
        debug_log!(
            "road",
            "road_edit_plan reused={} raw_points={} prepared_points={} generation={}",
            planned_input.is_some(),
            points.len(),
            fixed_points.len(),
            self.road_tool_surface_generation
        );

        let fast_validation =
            validate_road_candidate_fast(
                prepared_input,
                (fwd_lanes_u8, bkw_lanes_u8),
                &self.heightmap,
                &self.region_graph,
            );
        let fast_validation = validate_road_candidate_against_water(
            prepared_input,
            fwd_lanes_u8,
            bkw_lanes_u8,
            &self.watermap,
            fast_validation,
        );
        let mut validation = fast_validation.clone();
        // A plan-less caller's plan, kept when it dissolves a joint (`ROAD-118` round JS2): only
        // the plan joins the roads, so the commit adopts it.
        let mut dissolving_plan = None;
        if validation.is_valid {
            if let Some(plan) = edit_plan.filter(|_| planned_input.is_some()) {
                validation = plan.validation().clone();
            } else {
                let full_validation_start = Instant::now();
                let (full_validation, full_plan) = validate_road_edit(
                    prepared_input,
                    fwd_lanes_u8,
                    bkw_lanes_u8,
                    &self.heightmap,
                    &self.region_graph,
                    &CoreLand::of(self),
                );
                dissolving_plan = full_plan.filter(|plan| plan.dissolves_joints());
                let full_validation = validate_road_candidate_against_water(
                    prepared_input,
                    fwd_lanes_u8,
                    bkw_lanes_u8,
                    &self.watermap,
                    full_validation,
                );
                let full_validation_ms = full_validation_start.elapsed().as_secs_f64() * 1000.0;
                if full_validation.is_valid != fast_validation.is_valid
                    || full_validation.invalid_reason != fast_validation.invalid_reason
                {
                    debug_log!(
                        "road",
                        "road_commit_validation_contract_mismatch prepared_points={} fwd_lanes={} bkw_lanes={} fast_valid={} fast_reason={} full_valid={} full_reason={} fast_endpoint_snap=({},{}) full_endpoint_snap=({},{}) full_validation_ms={:.3}",
                        fixed_points.len(),
                        fwd_lanes_u8,
                        bkw_lanes_u8,
                        fast_validation.is_valid,
                        fast_validation.invalid_reason,
                        full_validation.is_valid,
                        full_validation.invalid_reason,
                        fast_validation.start_endpoint_snapped_node_id,
                        fast_validation.end_endpoint_snapped_node_id,
                        full_validation.start_endpoint_snapped_node_id,
                        full_validation.end_endpoint_snapped_node_id,
                        full_validation_ms
                    );
                } else if Self::road_commit_full_validation_debug_enabled() {
                    debug_log!(
                        "road",
                        "road_commit_full_validation_debug prepared_points={} fwd_lanes={} bkw_lanes={} valid={} reason={} full_validation_ms={:.3}",
                        fixed_points.len(),
                        fwd_lanes_u8,
                        bkw_lanes_u8,
                        full_validation.is_valid,
                        full_validation.invalid_reason,
                        full_validation_ms
                    );
                }
                validation = full_validation;
            }
        }
        if !validation.is_valid {
            debug_log!(
                "road",
                "road_commit_rejected reason={} prepared_points={} max_grade={:.3} allowed_grade={:.3} span=({:.3},{:.3}) run={:.3} dy={:.3} span_y=({:.3},{:.3}) span_terrain=({:.3},{:.3}) span_delta=({:.3},{:.3}) endpoint_snap=({},{}) endpoint_delta=({:.3},{:.3}) clearance={:.3} required_clearance={:.3}",
                validation.invalid_reason,
                fixed_points.len(),
                validation.max_grade,
                validation.allowed_grade,
                validation.offending_span_start_m,
                validation.offending_span_end_m,
                validation.offending_span_run_m,
                validation.offending_span_height_delta_m,
                validation.offending_span_start_height_m,
                validation.offending_span_end_height_m,
                validation.offending_span_start_terrain_height_m,
                validation.offending_span_end_terrain_height_m,
                validation.offending_span_start_support_delta_m,
                validation.offending_span_end_support_delta_m,
                validation.start_endpoint_snapped_node_id,
                validation.end_endpoint_snapped_node_id,
                validation.start_endpoint_support_delta_m,
                validation.end_endpoint_support_delta_m,
                validation.clearance_m,
                validation.required_clearance_m
            );
            self.last_road_timing = format!(
                "rejected={} max_grade={:.3} allowed_grade={:.3} span=({:.3},{:.3}) endpoint_delta=({:.3},{:.3})",
                validation.invalid_reason,
                validation.max_grade,
                validation.allowed_grade,
                validation.offending_span_start_m,
                validation.offending_span_end_m,
                validation.start_endpoint_support_delta_m,
                validation.end_endpoint_support_delta_m
            );
            self.last_road_rejection = Some(RoadRejection::from_validation(
                validation.invalid_reason,
                &validation,
                &fixed_points,
            ));
            return RoadAddOutcome::rejected();
        }

        // A staged edit's pieces take the land under them, or a plotted reservation refuses
        // them, in `validate_staged_road_render_installing` (`ZONE-09`). An unstaged caller
        // (bulk setup) never takes land, so parcels in its corridor still refuse it.
        let road_width_m = prepared_input.attributes.carriageway_width_m(
            fwd_lanes_u8,
            bkw_lanes_u8,
            prepared_input.median,
            prepared_input.parking,
        );
        let corridor_half_width_m = road_width_m * 0.5
            + prepared_input
                .attributes
                .corridor_side_m(fwd_lanes_u8 == 0 && bkw_lanes_u8 == 0);
        let overlapping_parcels = if self.transit_network.road_edit_is_staged() {
            Vec::new()
        } else {
            self.zoning
                .parcel_ids_overlapping_road_corridor(&fixed_points, corridor_half_width_m)
        };
        if !overlapping_parcels.is_empty() {
            debug_log!(
                "road",
                "road_commit_rejected reason=parcel_overlap parcels={} first_parcel={}",
                overlapping_parcels.len(),
                overlapping_parcels[0]
            );
            self.last_road_timing = format!(
                "rejected=parcel_overlap parcels={}",
                overlapping_parcels.len()
            );
            self.last_road_rejection = Some(
                RoadRejection::from_validation("parcel_overlap", &validation, &fixed_points)
                    .with_note(format!(
                        "{} parcels, first {}",
                        overlapping_parcels.len(),
                        overlapping_parcels[0]
                    )),
            );
            return RoadAddOutcome::rejected();
        }

        let t_undo = Instant::now();
        let topology_plan = edit_plan
            .filter(|_| planned_input.is_some())
            .and_then(|plan| plan.topology_for(&self.region_graph))
            .or(dissolving_plan.as_ref());
        if !self.benchmark_mode || self.transit_network.road_edit_is_staged() {
            if let Some(plan) = topology_plan {
                let (edges, nodes) = plan.source_topology_ids();
                self.push_network_undo_for_local_topology(edges, nodes);
            } else {
                self.push_network_undo_for_polyline(&fixed_points, ROAD_UNDO_TOPOLOGY_MARGIN_M);
            }
        }
        let dt_undo_ms = t_undo.elapsed().as_micros();

        // Compute polyline length before fixed_points is moved into add_road.
        let build_length_m: f64 = fixed_points
            .windows(2)
            .map(|w| {
                let dx = (w[1].x - w[0].x) as f64;
                let dy = (w[1].y - w[0].y) as f64;
                let dz = (w[1].z - w[0].z) as f64;
                (dx * dx + dy * dy + dz * dz).sqrt()
            })
            .sum();
        // The road type's cost weight on the stroke's prepared class (`ROAD-101`): exactly 1.0,
        // so 15 / m, for the 2-Lane Road at 50 km/h on the ground.
        let build_weight = road_cost::stroke_weight(
            (fwd_lanes_u8, bkw_lanes_u8),
            prepared_input.median,
            prepared_input.parking,
            prepared_input.attributes,
            prepared_input.class,
        );

        let t_topo = Instant::now();
        // A bulk load keeps every edge it has dirtied until `finalize_bulk_load`; hold those
        // aside so this road's cell lots are marked from its own edges, not the whole load
        // (`ROAD-52`). An adopted plan clears the set itself.
        let earlier_bulk_dirty_edges = if topology_plan.is_none() {
            std::mem::take(&mut self.transit_network.bulk_dirty_edges)
        } else {
            HashSet::new()
        };
        let mut stroke_edges = Vec::new();
        let finalized_geometry = if let Some(plan) = topology_plan {
            Some(
                self.transit_network
                    .adopt_road_topology_plan(
                        &mut self.region_graph,
                        plan,
                        &self.zoning,
                        &mut self.allocator,
                    )
                    .expect("plan source identities checked under the same simulation lock"),
            )
        } else {
            // Plan-less callers draw without the tunnel intent, so the stroke has no bore.
            stroke_edges = self.transit_network.add_road_graded(
                &mut self.region_graph,
                fixed_points,
                fwd_lanes_u8,
                bkw_lanes_u8,
                (
                    prepared_input.median,
                    prepared_input.parking,
                    prepared_input.attributes,
                ),
                prepared_input.class,
                prepared_input.grade(None),
                &mut self.zoning,
                &mut self.allocator,
            );
            None
        };
        debug_log!(
            "road",
            "road_edit_topology adopted={}",
            finalized_geometry.is_some()
        );
        let dt_topo_us = t_topo.elapsed().as_micros();

        let t_zoning = Instant::now();
        let dirty = finalized_geometry
            .as_ref()
            .map(|geometry| &geometry.dirty_edges)
            .unwrap_or(&self.transit_network.bulk_dirty_edges);
        // An adopted plan names the dirty edges whose geometry changed (`ROAD-68-G`); the
        // others' cells change only near those, so they queue no lot regions of their own.
        let regeneration = match finalized_geometry
            .as_ref()
            .and_then(|geometry| geometry.changed_edges.as_ref())
        {
            Some(changed) => self.zoning.mark_cell_lots_for_road_edit(
                &self.region_graph,
                &dirty.iter().copied().collect(),
                changed,
            ),
            None => self
                .zoning
                .mark_cell_lots_for_roads(&self.region_graph, dirty.iter().copied()),
        };
        let road_dirty_edges = std::mem::replace(
            &mut self.transit_network.bulk_dirty_edges,
            earlier_bulk_dirty_edges,
        );
        self.transit_network
            .bulk_dirty_edges
            .extend(road_dirty_edges);
        let zoning_ms = t_zoning.elapsed().as_secs_f64() * 1000.0;

        self.mark_local_network_render_dirty();

        // The AddRoad handler validates staged road/terrain products before refreshing lanes,
        // agents, routing and building references, for both adopted and freshly solved edits.
        self.last_road_timing = format!("undo={}µs topo={}µs", dt_undo_ms, dt_topo_us);
        RoadAddOutcome {
            committed: true,
            build_cost: build_length_m * road_cost::build_per_m(build_weight),
            finalized_geometry,
            stroke_edges,
            stage_ms: RoadAddStageTimes {
                undo_ms: dt_undo_ms as f64 / 1000.0,
                topology_ms: dt_topo_us as f64 / 1000.0,
                zoning_ms,
            },
            regeneration,
        }
    }

    /// Returns a road-frontage snapped preview for one explicit service building asset, with
    /// the zoned land it would take (`ZONE-11`).
    pub(crate) fn get_service_building_placement_preview_internal(
        &mut self,
        asset_id: &str,
        world_x: f32,
        world_z: f32,
    ) -> Result<ExplicitPlacementHover, ExplicitServicePlacementRejection> {
        self.explicit_placement_preview(ExplicitPlacementKind::Service, asset_id, world_x, world_z)
    }

    /// Places one explicit service building, charging its build cost to the city treasury.
    pub(crate) fn place_service_building_internal(
        &mut self,
        asset_id: &str,
        world_x: f32,
        world_z: f32,
    ) -> Result<usize, ExplicitServicePlacementRejection> {
        let building_idx = self.place_explicit_building(
            ExplicitPlacementKind::Service,
            asset_id,
            world_x,
            world_z,
        )?;
        self.register_service_input_capacity(building_idx);
        self.finish_explicit_placement(building_idx);
        Ok(building_idx)
    }

    /// Returns a road-frontage snapped preview for one explicit industry building asset, with
    /// the zoned land it would take (`ZONE-11`).
    pub(crate) fn get_industry_building_placement_preview_internal(
        &mut self,
        asset_id: &str,
        world_x: f32,
        world_z: f32,
    ) -> Result<ExplicitPlacementHover, ExplicitServicePlacementRejection> {
        self.explicit_placement_preview(ExplicitPlacementKind::Industry, asset_id, world_x, world_z)
    }

    /// Places one explicit industry building, charging its build cost to the city treasury.
    pub(crate) fn place_industry_building_internal(
        &mut self,
        asset_id: &str,
        world_x: f32,
        world_z: f32,
    ) -> Result<usize, ExplicitServicePlacementRejection> {
        let building_idx = self.place_explicit_building(
            ExplicitPlacementKind::Industry,
            asset_id,
            world_x,
            world_z,
        )?;
        self.finish_explicit_placement(building_idx);
        Ok(building_idx)
    }

    // The preview of an explicit building, judged as its commit judges it, with the land under
    // its lot read from the live core: the take the commit would make, empty when the preview
    // is refused (`ZONE-11`). The site queries' index is readied as a hover readies it
    // (`prepare_site_query_chunks`: its site part only, never the lists that carry the
    // simulation's order), so the site tests visit the chunks the lot touches. O(the
    // placement's checks + the take), plus an O(B/p) site refresh once after the index is
    // marked stale.
    fn explicit_placement_preview(
        &mut self,
        kind: ExplicitPlacementKind,
        asset_id: &str,
        world_x: f32,
        world_z: f32,
    ) -> Result<ExplicitPlacementHover, ExplicitServicePlacementRejection> {
        let catalog = load_runtime_economy_catalog()
            .unwrap_or_else(|err| panic!("could not load built-in runtime economy catalog: {err}"));
        self.allocator
            .prepare_site_query_chunks(self.config.zone_cell_m);
        let land = CoreLand::of(self);
        let mut taken = None;
        let preview = self.allocator.preview_explicit_placement(
            kind,
            asset_id,
            Vector2::new(world_x, world_z),
            self.config.zone_cell_m,
            &self.region_graph,
            &self.transit_network.roadbed,
            &self.heightmap,
            &catalog,
            |lot| {
                let take = explicit_lot_take(&land, lot)?;
                let buildings = take.buildings.clone();
                taken = Some(take);
                Ok(buildings)
            },
        )?;
        let take = taken.filter(|_| preview.valid).unwrap_or_default();
        Ok(ExplicitPlacementHover { preview, take })
    }

    // Places an explicit building (`ZONE-11`): every check first, the land under its lot among
    // them (plotted land refuses); then the zoned land under the lot is taken, demolishing the
    // growable buildings on it, removing their lots and erasing the covered cells' paint with the
    // free paint of the land that erase regenerates, the covered cells' halos (`ZONE-14`,
    // D-placements (a)), and the site is placed. Nothing after the take refuses. A placement has
    // no undo record (decision D-undo), so the erase is final. O(the placement's checks + the
    // take).
    fn place_explicit_building(
        &mut self,
        kind: ExplicitPlacementKind,
        asset_id: &str,
        world_x: f32,
        world_z: f32,
    ) -> Result<usize, ExplicitServicePlacementRejection> {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        let catalog = load_runtime_economy_catalog()
            .unwrap_or_else(|err| panic!("could not load built-in runtime economy catalog: {err}"));
        let tuning = load_runtime_economy_tuning()
            .unwrap_or_else(|err| panic!("could not load built-in economy runtime tuning: {err}"));
        // The explicit sites are queried through the site index.
        self.allocator
            .prepare_building_site_query_index(self.config.zone_cell_m);
        let land = CoreLand::of(self);
        let mut taken = None;
        let prepared = self.allocator.prepare_explicit_placement(
            kind,
            asset_id,
            Vector2::new(world_x, world_z),
            self.config.zone_cell_m,
            &self.region_graph,
            &self.transit_network.roadbed,
            &self.heightmap,
            &catalog,
            |lot| {
                let take = explicit_lot_take(&land, lot)?;
                let buildings = take.buildings.clone();
                taken = Some((take, *lot));
                Ok(buildings)
            },
        )?;
        // Nothing below refuses the placement. The lot's own mark is its site's publication,
        // after the take: its envelope (the lot and 7 cells) lies within the covered cells'
        // 12-cell halos for any lot up to 5 cells across, so the halos are its region.
        if let Some((take, lot)) = taken {
            self.take_land_for_placement(take, &[]);
            debug_assert!(
                explicit_lot_take(&CoreLand::of(self), &lot).is_ok_and(|take| take.is_empty()),
                "the land under the lot was taken"
            );
        }
        Ok(self
            .allocator
            .place_explicit_site(prepared, &catalog, &tuning))
    }

    // Marks the cell lots of a work area's `footprints` (its old and new polygon bounds) and
    // returns the envelopes the marks invalidated: the region the area regenerates, marked
    // before its take as the road edits mark theirs (`ZONE-14`). O(footprints).
    fn mark_placement_footprints(
        &mut self,
        footprints: impl IntoIterator<Item = CellBounds>,
    ) -> Vec<CellBounds> {
        footprints
            .into_iter()
            .map(|bounds| self.zoning.mark_cell_lots_dirty(bounds))
            .collect()
    }

    // A placement's take (`ZONE-11`) with the release of decision D-placements (a) (`ZONE-14`):
    // the free paint of `region`, the envelopes its marks invalidated, and of the covered cells'
    // and authored parcels' halos goes with the covered paint, so the lot plan re-lays that land
    // around the lot or polygon. A placement that takes no zoned land releases nothing: over
    // unpainted land it erases nothing. Returns the erase, `None` when no paint was erased.
    fn take_land_for_placement(
        &mut self,
        take: RoadLandTake,
        region: &[CellBounds],
    ) -> Option<CellPaintUndo> {
        let release = (!take.is_empty()).then_some(region);
        self.take_land(take, release, false).cells
    }

    // An explicit building's tail: its cost, the lot plan (the entrance rebuild's first step,
    // which re-lays the land the take released around the site and hands its paint on,
    // `ZONE-14`: no new cell inherits under the lot, which the site blocks), entrances and site
    // publication.
    fn finish_explicit_placement(&mut self, building_idx: usize) {
        if !self.benchmark_mode
            && let Some(building) = self.allocator.buildings.get(building_idx)
        {
            let lot_cells = f64::from(building.width_cells) * f64::from(building.depth_cells);
            self.treasury
                .deduct_build_cost(lot_cells * SERVICE_BUILD_COST_PER_LOT_CELL);
        }
        self.rebuild_building_entrances_internal();
        self.publish_pending_building_site_changes();
    }

    // Takes the zoned land a field or an extraction area of `owner` covers (`ZONE-11`), `take`
    // computed on the land as it is, with the free paint of `region`, the envelopes the marks
    // of its old and new polygons invalidated (`ZONE-14`): the take's buildings are demolished,
    // which may swap-remove `owner` to a lower index. Returns the owner's index after the take
    // and whether paint was erased (the edit then plans its lots: decision D-lot-plan). The
    // erase has no undo record (decision D-undo).
    fn take_land_for_work_area(
        &mut self,
        take: RoadLandTake,
        owner: usize,
        region: &[CellBounds],
    ) -> (usize, bool) {
        let handle = self.allocator.building_handles.handle(owner);
        let erased = self.take_land_for_placement(take, region).is_some();
        let owner = self
            .allocator
            .building_handles
            .resolve(handle)
            .expect("a work area's owner is plotted, never taken");
        (owner, erased)
    }

    /// Commits or replaces a resource-extraction polygon for one placed industry building
    /// (`ZONE-11`): validated with the land under it (plotted land refuses), then the zoned land
    /// it covers is taken, demolishing the growable buildings there, and the area written;
    /// nothing after the take refuses. The land of the old and new polygons is replanned, as the
    /// area blocks cells (decision D-extraction-blocks).
    pub(crate) fn commit_extractor_polygon_internal(
        &mut self,
        building_idx: usize,
        polygon_world: Vec<Vector2>,
    ) -> Result<crate::simulation::extraction::ExtractorSiteSummary, String> {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        self.prepare_field_polygon_validation(false)?;
        let land = CoreLand::of(self);
        let mut taken = None;
        self.resource_extraction.validate_site(
            building_idx,
            polygon_world.clone(),
            &self.resource_deposits,
            &self.allocator,
            &self.transit_network.roadbed,
            |footprint| {
                let take = work_area_take(&land, footprint, building_idx, false)?;
                let buildings = take.buildings.clone();
                taken = Some(take);
                Ok(buildings)
            },
        )?;
        // Nothing below refuses the area. The land of the old and new polygons is replanned, as
        // the area blocks cells; marked before the take, whose release follows the marks.
        let previous = self
            .resource_extraction
            .site_for_building(building_idx)
            .map(|site| (site.area_m2, polygon_world_bounds(&site.polygon_world)));
        let committed = polygon_world_bounds(&polygon_world);
        let region = self.mark_placement_footprints(
            [previous.and_then(|(_, bounds)| bounds), committed]
                .into_iter()
                .flatten()
                .map(vector_pair_bounds),
        );
        let (building_idx, erased) =
            self.take_land_for_work_area(taken.unwrap_or_default(), building_idx, &region);
        self.debug_assert_work_area_land_taken(&polygon_world, building_idx, false);
        let summary = self
            .resource_extraction
            .commit_site(
                building_idx,
                polygon_world,
                &self.resource_deposits,
                &mut self.allocator,
                &self.transit_network.roadbed,
                |_| Ok(Vec::new()),
            )
            .expect("an area validated before its land was taken commits");
        let previous_area = previous.map_or(0.0, |(area, _)| area);
        self.charge_industry_area_expansion(building_idx, previous_area, summary.area_m2);
        if erased {
            self.plan_lots_after_erase();
        }
        Ok(summary)
    }

    // Debug builds: after a work area's take, the land under its polygon holds nothing more to
    // take or refuse (`ZONE-11`). O(the take).
    fn debug_assert_work_area_land_taken(&self, polygon: &[Vector2], owner: usize, field: bool) {
        if cfg!(debug_assertions) {
            let footprint = PolygonFootprint::new(polygon);
            let fresh = work_area_take(&CoreLand::of(self), &footprint, owner, field);
            debug_assert!(
                fresh.is_ok_and(|take| take.is_empty()),
                "the land under the area was taken"
            );
        }
    }

    /// Quotes the extra construction charge and all-import daily utilities for a valid area.
    /// The footprint is paid separately; reshaping/shrinking an existing area gives no refund.
    pub(crate) fn industry_area_quote_internal(
        &self,
        building_idx: usize,
        area_m2: f32,
    ) -> Result<(f64, f32), String> {
        if !area_m2.is_finite() || area_m2 < 0.0 {
            return Err("production area must be finite and nonnegative".to_owned());
        }
        let building = self
            .allocator
            .buildings
            .get(building_idx)
            .ok_or_else(|| "industry building does not exist".to_owned())?;
        let catalog = self.demand.runtime_catalog();
        let profile = catalog
            .profile_by_runtime_id(building.economy_profile_runtime_id)
            .filter(|p| crate::simulation::work_area::profile_kind_uses_explicit_work_area(p.kind))
            .ok_or_else(|| "building does not use a production area".to_owned())?;
        profile.validate_field_area(area_m2)?;
        let previous_area = self
            .agriculture
            .site_for_building(building_idx)
            .map(|site| site.area_m2)
            .or_else(|| {
                self.resource_extraction
                    .site_for_building(building_idx)
                    .map(|site| site.area_m2)
            })
            .unwrap_or(0.0);
        let tuning = load_runtime_economy_tuning().expect("runtime tuning loaded");
        let utilities = profile
            .utility_demand_units_per_day(area_m2 / 10_000.0)
            .into_iter()
            .zip(crate::simulation::economy::households::local_utility_service_costs(catalog))
            .map(|(units, price)| units * price * tuning.owa_import_price_multiplier)
            .sum();
        Ok((
            profile.area_expansion_cost(previous_area, area_m2),
            utilities,
        ))
    }

    fn charge_industry_area_expansion(
        &mut self,
        building_idx: usize,
        previous_area: f32,
        area: f32,
    ) {
        if self.benchmark_mode {
            return;
        }
        let profile = self
            .demand
            .runtime_catalog()
            .profile_by_runtime_id(
                self.allocator.buildings[building_idx].economy_profile_runtime_id,
            )
            .expect("committed area has a resolved economy profile");
        self.treasury
            .deduct_build_cost(profile.area_expansion_cost(previous_area, area));
    }

    // The live inputs a field or extraction area is validated against: the current roadbed and
    // the site query index; a hover readies only the index's site part
    // (`prepare_site_query_chunks`), so it leaves the simulation's order alone.
    fn prepare_field_polygon_validation(&mut self, hover: bool) -> Result<(), String> {
        if !self.transit_network.roadbed.is_current() {
            return Err("road surfaces are updating; try again shortly".to_owned());
        }
        let cell_m = self.zoning.config.zone_cell_m;
        if hover {
            self.allocator.prepare_site_query_chunks(cell_m);
        } else {
            self.allocator.prepare_building_site_query_index(cell_m);
        }
        Ok(())
    }

    /// Validates a field or an extraction area of `building_idx` as its commit will
    /// ([`Self::commit_field_polygon_internal`], [`Self::commit_extractor_polygon_internal`]),
    /// without writing anything: the area, or the commit's refusal, and the zoned land the
    /// polygon would take (`ZONE-11`). A farm draws a field, any other owner an extraction area.
    /// For the field editor's drag and the industry tool's polygon. O(the commit's checks +
    /// the take), plus an O(B/p) site refresh once after the site index is marked stale.
    pub(crate) fn preview_work_area_internal(
        &mut self,
        building_idx: usize,
        polygon_world: &[Vector2],
    ) -> Result<WorkAreaPreview, String> {
        self.prepare_field_polygon_validation(true)?;
        let field = self
            .allocator
            .buildings
            .get(building_idx)
            .is_some_and(|building| {
                self.allocator
                    .registry
                    .field_resource(&building.asset_id)
                    .is_some()
            });
        let land = CoreLand::of(self);
        let mut taken = None;
        let land_test = |footprint: &PolygonFootprint<'static>| {
            let take = work_area_take(&land, footprint, building_idx, field)?;
            let buildings = take.buildings.clone();
            taken = Some(take);
            Ok(buildings)
        };
        let area_m2 = if field {
            self.agriculture.validate_site(
                building_idx,
                polygon_world,
                &self.allocator,
                &self.zoning,
                &self.transit_network.roadbed,
                land_test,
            )?
        } else {
            self.resource_extraction
                .validate_site(
                    building_idx,
                    polygon_world.to_vec(),
                    &self.resource_deposits,
                    &self.allocator,
                    &self.transit_network.roadbed,
                    land_test,
                )?
                .area_m2
        };
        Ok(WorkAreaPreview {
            area_m2,
            take: taken.unwrap_or_default(),
        })
    }

    /// Validates a field preview without changing its saved polygon or work area.
    #[cfg(test)]
    pub(crate) fn validate_field_polygon_internal(
        &mut self,
        building_idx: usize,
        polygon_world: &[Vector2],
    ) -> Result<f32, String> {
        self.preview_work_area_internal(building_idx, polygon_world)
            .map(|preview| preview.area_m2)
    }

    /// Replaces only the field and farm identity captured when the drag began.
    pub(crate) fn resize_field_polygon_internal(
        &mut self,
        building_idx: usize,
        expected_center: Vector2,
        expected_polygon: &[Vector2],
        polygon_world: Vec<Vector2>,
    ) -> Result<crate::simulation::agriculture::FieldSiteSummary, String> {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        let same_building = self
            .allocator
            .buildings
            .get(building_idx)
            .is_some_and(|building| {
                Vector2::new(building.center_x, building.center_y) == expected_center
            });
        let same_field = self
            .agriculture
            .site_for_building(building_idx)
            .is_some_and(|site| site.polygon_world == expected_polygon);
        if !same_building || !same_field {
            return Err("the farm or field changed; reopen Edit Field".to_owned());
        }
        self.commit_field_polygon_internal(building_idx, polygon_world)
    }

    /// Commits a validated field and immediately rebuilds its area and placement reservation
    /// (`ZONE-11`): validated with the land under it (plotted land refuses, the farm's own lot
    /// and old field excepted), then the zoned land it covers is taken, demolishing the
    /// growable buildings there, and the field written; nothing after the take refuses.
    pub(crate) fn commit_field_polygon_internal(
        &mut self,
        building_idx: usize,
        polygon_world: Vec<Vector2>,
    ) -> Result<crate::simulation::agriculture::FieldSiteSummary, String> {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        self.prepare_field_polygon_validation(false)?;
        let land = CoreLand::of(self);
        let mut taken = None;
        self.agriculture.validate_site(
            building_idx,
            &polygon_world,
            &self.allocator,
            &self.zoning,
            &self.transit_network.roadbed,
            |footprint| {
                let take = work_area_take(&land, footprint, building_idx, true)?;
                let buildings = take.buildings.clone();
                taken = Some(take);
                Ok(buildings)
            },
        )?;
        // Nothing below refuses the field.
        let previous_area = self
            .agriculture
            .site_for_building(building_idx)
            .map_or(0.0, |site| site.area_m2);
        // Captured before the commit: a resize has to give back the ground the old polygon
        // covered as well as take the ground the new one covers. Marked before the take, whose
        // release follows the marks.
        let previous = self
            .agriculture
            .site_for_building(building_idx)
            .and_then(|site| polygon_world_bounds(&site.polygon_world));
        let committed = polygon_world_bounds(&polygon_world);
        let region = self.mark_placement_footprints(
            [previous, committed]
                .into_iter()
                .flatten()
                .map(vector_pair_bounds),
        );
        let (building_idx, erased) =
            self.take_land_for_work_area(taken.unwrap_or_default(), building_idx, &region);
        self.debug_assert_work_area_land_taken(&polygon_world, building_idx, true);
        let summary = self
            .agriculture
            .commit_site(
                building_idx,
                polygon_world,
                &mut self.allocator,
                &self.zoning,
                &self.transit_network.roadbed,
                |_| Ok(Vec::new()),
            )
            .expect("a field validated before its land was taken commits");
        self.charge_industry_area_expansion(building_idx, previous_area, summary.area_m2);
        for bounds in [previous, committed].into_iter().flatten() {
            self.invalidate_vegetation_over(bounds);
        }
        if erased {
            self.plan_lots_after_erase();
        }
        Ok(summary)
    }

    /// Restales every vegetation patch a world-space box touches, so plants a field now covers
    /// disappear on the next patch fetch rather than on the next load.
    ///
    /// A field hides its plants through the same `placement_clear` predicate a road deck or a
    /// building pad uses. Those two already restale their patches through the terrain surface
    /// generation, because both move ground; a field only paints it, so it advances the
    /// vegetation revision itself. One increment per covered patch, evaluating no plants.
    pub(crate) fn invalidate_vegetation_over(&mut self, bounds: (Vector2, Vector2)) {
        let (min, max) = bounds;
        let keys = self.heightmap.render_patch_keys_for_world_bounds(
            min.x - CANOPY_CLEAR_RADIUS_M,
            min.y - CANOPY_CLEAR_RADIUS_M,
            max.x + CANOPY_CLEAR_RADIUS_M,
            max.y + CANOPY_CLEAR_RADIUS_M,
        );
        for (patch_x, patch_z) in keys {
            self.vegetation_edits
                .bump_patch(pack_patch_key(patch_x as i32, patch_z as i32));
        }
    }

    /// Removes an unfinalized industry area placement before its polygon is committed.
    pub(crate) fn cancel_pending_industry_building_internal(
        &mut self,
        building_idx: usize,
    ) -> bool {
        let Some(building) = self.allocator.buildings.get(building_idx) else {
            return false;
        };
        if self
            .resource_extraction
            .site_for_building(building_idx)
            .is_some()
            || self.agriculture.site_for_building(building_idx).is_some()
            || !self
                .allocator
                .registry
                .is_industry_area_asset(&building.asset_id)
        {
            return false;
        }

        let lot_cells = f64::from(building.width_cells) * f64::from(building.depth_cells);
        let refund = lot_cells * SERVICE_BUILD_COST_PER_LOT_CELL;
        if !self.remove_building_for_edit(building_idx, false) {
            return false;
        }
        if !self.benchmark_mode {
            self.treasury.refund_build_cost(refund);
        }
        true
    }

    // The end of an in-place edit whose take erased paint (`ZONE-10`, decision D-lot-plan): the
    // edit plans its lots at once (the in-commit plan, whose products equal the deferred
    // plan's; its site queries compile the edit's pieces first, which block the cells under
    // them), so the new cells along the road inherit the paint into this edit's undo record
    // before another edit erases any. An edit that erased nothing leaves its regions to the lot
    // queue. O(closure pieces + the queued regions' plan).
    pub(super) fn plan_lots_after_erase(&mut self) {
        self.prepare_cell_lots_internal();
    }

    // Undo restores a graph that compiled when it was published, so its closure compiles again
    // and a failed node there is a bug (`ROAD-68` open question 11 (c)). Debug builds only.
    // O(closure pieces).
    pub(super) fn debug_assert_closure_compiles(
        &self,
        edges: &HashSet<usize>,
        nodes: &HashSet<u32>,
    ) {
        if cfg!(debug_assertions) {
            let delta = compile_closure(
                &self.region_graph,
                &self.transit_network.roadbed,
                None,
                edges,
                nodes,
            );
            let failed: Vec<_> = delta.failed_nodes().collect();
            debug_assert!(failed.is_empty(), "undo restored failing nodes: {failed:?}");
        }
    }

    /// Sets a lane connection rule at a junction node.
    pub fn set_lane_connection_internal(
        &mut self,
        node_id: u32,
        from_edge: i32,
        from_lane: i32,
        to_edge: i32,
        to_lane: i32,
    ) {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        traffic_log!(
            "[LANE_EDIT] set_lane_connection: node={node_id} from_edge={from_edge} from_lane={from_lane} to_edge={to_edge} to_lane={to_lane}"
        );
        if (node_id as usize) < self.region_graph.node_count() {
            self.push_network_undo_for_local_topology(HashSet::new(), HashSet::from([node_id]));
            let key = (from_edge as usize, from_lane as i8);
            let target = (to_edge as usize, to_lane as i8);
            let already = self
                .region_graph
                .node(node_id)
                .lane_connections
                .get(&key)
                .is_some_and(|v| v.contains(&target));
            if !already {
                self.region_graph
                    .add_lane_connection(node_id, key.0, key.1, target.0, target.1);
            }
        }
        let affected: HashSet<usize> = self
            .region_graph
            .node_adjacency(node_id)
            .iter()
            .copied()
            .collect();
        self.agents.invalidate_lane_ids_for_edges(
            &affected,
            &self.transit_network.lane_system,
            &self.region_graph,
        );
        self.transit_network
            .lane_system
            .rebuild_edges_incremental(&mut self.region_graph, &affected);
        self.agents.reattach_invalidated_lanes_for_edges(
            &affected,
            &self.transit_network.lane_system,
            &self.region_graph,
        );
        self.rebuild_building_entrances_internal();
        if crate::debug::Channel::Traffic.enabled()
            && (node_id as usize) < self.region_graph.node_count()
        {
            let conns = &self.region_graph.node(node_id).lane_connections;
            let mut entries: Vec<_> = conns
                .iter()
                .map(|(&(e, l), targets)| format!("  (edge={e},lane={l}) -> {:?}", targets))
                .collect();
            entries.sort();
            eprintln!("[LANE_EDIT] node={node_id} lane_connections after rebuild:");
            for s in &entries {
                eprintln!("{s}");
            }
        }
        // Deferred like a commit's (D7, `ROAD-68-G`): the job's graph copy holds this edit, so
        // no chunk is left marked for a second, synchronous rebuild.
        self.schedule_cch_rebuild_of_live_graph();
        self.transit_network.flow_fields.mark_all_dirty();
        self.repaint_lane_rule_arms(node_id);
    }

    // A lane rule edit changes its node's arms' paint, which reads the whitelist: the solid
    // approach zone (`ROAD-94`) and the turn arrows (`ROAD-75`). The node's closure recompiles
    // with unchanged geometry and a new render generation re-emits its chunks, as a crossing
    // toggle's does; undo marks the same closure from its record. O(node closure).
    fn repaint_lane_rule_arms(&mut self, node_id: u32) {
        if (node_id as usize) < self.region_graph.node_count() {
            self.transit_network
                .mark_surface_dirty_for_nodes(&self.region_graph, &HashSet::from([node_id]));
            self.mark_local_network_render_dirty();
        }
    }

    /// Clears all lane connections at a junction node.
    pub fn clear_lane_connections_internal(&mut self, node_id: u32) {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        if (node_id as usize) < self.region_graph.node_count() {
            self.push_network_undo_for_local_topology(HashSet::new(), HashSet::from([node_id]));
            let keys: Vec<_> = self
                .region_graph
                .node(node_id)
                .lane_connections
                .keys()
                .copied()
                .collect();
            for key in keys {
                self.region_graph.remove_lane_connection(node_id, key);
            }
        }
        let affected: HashSet<usize> = self
            .region_graph
            .node_adjacency(node_id)
            .iter()
            .copied()
            .collect();
        self.agents.invalidate_lane_ids_for_edges(
            &affected,
            &self.transit_network.lane_system,
            &self.region_graph,
        );
        self.transit_network
            .lane_system
            .rebuild_edges_incremental(&mut self.region_graph, &affected);
        self.agents.reattach_invalidated_lanes_for_edges(
            &affected,
            &self.transit_network.lane_system,
            &self.region_graph,
        );
        self.rebuild_building_entrances_internal();
        // Deferred like a commit's (D7, `ROAD-68-G`); its graph copy holds this edit.
        self.schedule_cch_rebuild_of_live_graph();
        self.transit_network.flow_fields.mark_all_dirty();
        self.repaint_lane_rule_arms(node_id);
    }

    /// Clears lane connections for a specific source edge/lane at a junction.
    pub fn clear_lane_source_internal(&mut self, node_id: u32, from_edge: i32, from_lane: i32) {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        if node_id as usize >= self.region_graph.node_count() {
            return;
        }

        self.push_network_undo_for_local_topology(HashSet::new(), HashSet::from([node_id]));
        self.region_graph
            .remove_lane_connection(node_id, (from_edge as usize, from_lane as i8));

        let affected: HashSet<usize> = self
            .region_graph
            .node_adjacency(node_id)
            .iter()
            .copied()
            .collect();
        self.agents.invalidate_lane_ids_for_edges(
            &affected,
            &self.transit_network.lane_system,
            &self.region_graph,
        );
        self.transit_network
            .lane_system
            .rebuild_edges_incremental(&mut self.region_graph, &affected);
        self.agents.reattach_invalidated_lanes_for_edges(
            &affected,
            &self.transit_network.lane_system,
            &self.region_graph,
        );
        self.rebuild_building_entrances_internal();
        // Deferred like a commit's (D7, `ROAD-68-G`); its graph copy holds this edit.
        self.schedule_cch_rebuild_of_live_graph();
        self.transit_network.flow_fields.mark_all_dirty();
        self.repaint_lane_rule_arms(node_id);
    }

    /// Sets the crossing of arm `edge_id` at `node_id` on or off (`ROAD-74`): the node's override,
    /// saved in `road_crosswalks`. Off removes the arm's zebra, its strip and mouth setback (D8),
    /// its pedestrian crossing lanes and the signs that stand for it; on restores them.
    ///
    /// A crossing moves its arm's mouth in the junction layout (D8), so the toggle re-lays the
    /// node out as a road edit does: clips, the profile solve that pins the arms up to them, the
    /// node's roadbed closure and its lanes. An arm that cannot cross
    /// ([`crossing_arm_eligible`]), or a toggle whose closure would not compile or whose pieces
    /// would overlap fields or painted cells, is refused and changes nothing; the refusal is
    /// [`Self::preview_crosswalk_override_internal`]'s, so the preview is the commit's. Returns
    /// whether the toggle was applied, with an undo record and the render marked dirty; the
    /// caller publishes the rebuilt pieces ([`Self::finalize_network_render_products`]), as the
    /// simulation thread does after a removal. O(node closure).
    pub fn set_crosswalk_override_internal(
        &mut self,
        node_id: u32,
        edge_id: i32,
        enabled: bool,
    ) -> bool {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        // The take reads the explicit sites through the site index, as a stroke's commit does.
        self.allocator
            .prepare_building_site_query_index(self.config.zone_cell_m);
        let TriedGraphEdit { checkpoint, take } = match self
            .try_crosswalk_toggle(node_id, edge_id, enabled)
        {
            Ok(tried) => tried,
            Err(rejection) => {
                debug_log!(
                    "road",
                    "crosswalk_override_rejected node={} edge={} reason={}",
                    node_id,
                    edge_id,
                    rejection.reason
                );
                return false;
            }
        };
        let node = self.region_graph.get_valid_node(node_id);
        let edge_id = edge_id as usize;
        let affected: HashSet<usize> = self
            .region_graph
            .node_adjacency(node)
            .iter()
            .copied()
            .filter(|&edge| !self.region_graph.edge(edge).deleted)
            .collect();
        let changed = self
            .road_edit_site()
            .apply_crosswalk_toggle(node, edge_id, enabled);
        // The zoned land the moved mouths newly cover (`ZONE-10`), before the lanes rebuild. A
        // toggle moves no frontage and marks nothing: it releases only around covered cells.
        let TakenLand {
            cells: erased,
            buildings: taken,
        } = self.take_land_for_edit(take, Some(&[]));
        let erased_paint = erased.is_some();
        self.push_network_undo_delta(checkpoint, None, erased);
        self.keep_taken_buildings(taken);
        let nodes = HashSet::from([node]);
        self.transit_network
            .mark_surface_dirty_for_nodes(&self.region_graph, &nodes);
        self.transit_network
            .mark_surface_dirty_from_sets(&changed, &HashSet::new());
        let affected: HashSet<usize> = affected.into_iter().chain(changed).collect();
        // The node's arms' lanes, the cars on them and the entrances fronting them, as an undo
        // restores them (`ROAD-80`'s lane edit): a toggle moves no frontage, so the entrance
        // cache rebuild's city scan (about 10 ms at 100k buildings) is not needed. Godot's main
        // thread runs this edit, and the passes are parallel: shared pool (CODE-17).
        crate::thread_pools::install(|| self.restore_lanes_locally(&affected, &nodes));
        // Deferred like a commit's (D7, `ROAD-68-G`), not left to the next frame's synchronous
        // rebuild of marked chunks.
        self.schedule_cch_rebuild_of_live_graph();
        // A new render generation, so the renderer fetches the node's chunks once their pieces
        // publish ([`Self::finalize_network_render_products`]).
        self.mark_local_network_render_dirty();
        if erased_paint {
            self.plan_lots_after_erase();
        }
        true
    }

    /// Why [`Self::set_crosswalk_override_internal`] would refuse the same toggle now, or `None`
    /// when it would apply it: the commit's own check, run on the graph and put back, so the
    /// select tool's preview of a toggle is its commit (`ROAD-74`). O(node closure).
    pub(crate) fn preview_crosswalk_override_internal(
        &mut self,
        node_id: u32,
        edge_id: i32,
        enabled: bool,
    ) -> Option<RoadRejection> {
        self.adopt_pending_cell_lots();
        self.try_crosswalk_toggle(node_id, edge_id, enabled).err()
    }

    // The toggle's check (`try_graph_edit`), with its undo record: an arm that cannot cross is
    // refused first. The layout reads the overrides of the node's surviving id; a toggle whose
    // node no longer compiles, or whose moved mouths overlap reserved land, is refused
    // (`ROAD-68` open question 11 (c)).
    fn try_crosswalk_toggle(
        &mut self,
        node_id: u32,
        edge_id: i32,
        enabled: bool,
    ) -> Result<TriedGraphEdit, RoadRejection> {
        let edge = usize::try_from(edge_id).ok();
        let node = (node_id as usize) < self.region_graph.node_count();
        let Some(edge) = edge.filter(|&edge| {
            node && crossing_arm_eligible(&self.region_graph, node_id, edge)
        }) else {
            return Err(RoadRejection::new(
                "crosswalk_arm_not_eligible",
                format!(
                    "edge {edge_id} is not a road arm with sidewalks that can cross at node \
                     {node_id}"
                ),
            ));
        };
        let node = self.region_graph.get_valid_node(node_id);
        let edges: HashSet<usize> = self
            .region_graph
            .node_adjacency(node)
            .iter()
            .copied()
            .filter(|&incident| !self.region_graph.edge(incident).deleted)
            .chain([edge])
            .collect();
        self.road_edit_site()
            .try_graph_edit(&edges, &HashSet::from([node_id, node]), &[], |site| {
                site.apply_crosswalk_toggle(node, edge, enabled)
            })
    }

    /// Rebuilds road-surface-driven visual terrain after network edits.
    pub fn rebuild_network_surface_terrain_internal(&mut self) {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        self.rebuild_network_surface_terrain_internal_with_entrance_rebuild(true);
    }

    pub(crate) fn rebuild_network_surface_terrain_internal_with_entrance_rebuild(
        &mut self,
        rebuild_entrances: bool,
    ) -> Vec<(usize, usize)> {
        self.publish_network_surface(rebuild_entrances, None).0
    }

    /// Publishes the roadbed and dirties the terrain patches its changed pieces touch. Installs
    /// `delta` (a preview's pieces, `ROAD-68-E`) when the roadbed still stands where it was
    /// compiled, otherwise compiles the dirty closure. Returns the dirtied patches, what the
    /// install replaced, for undo, and whether `delta` was the one installed.
    pub(crate) fn publish_network_surface(
        &mut self,
        rebuild_entrances: bool,
        delta: Option<&RoadbedDelta>,
    ) -> (Vec<(usize, usize)>, RoadbedRestore, bool) {
        let road_debug = crate::debug::Channel::Road.enabled();
        let total_start = road_debug.then(Instant::now);

        let compile_start = road_debug.then(Instant::now);
        let roadbed = &mut self.transit_network.roadbed;
        let compiled;
        let preview = delta.filter(|delta| roadbed.can_install(delta));
        let installed = preview.is_some();
        let delta = match preview {
            Some(delta) => delta,
            None => {
                compiled = roadbed.compile_delta(&self.region_graph);
                &compiled
            }
        };
        let (changed_chunks, restore) = roadbed.install(delta);
        // The lanes the edit rebuilt stand on the roadbed just installed before anything below
        // reads them (`PARK-14`, `PARK-16`): a moved ramp publishes the site changes waiting
        // with it, whose doors' lists walk these lanes, and the entrances sample their kerbs on
        // them; the mesh precompute after this finds them lifted. An undo's publication rebuilds
        // no entrance here and lifted them only after it (`PARCEL-46`). O(the lanes rebuilt
        // since the last lift); nothing when none waits.
        self.transit_network
            .sync_new_lane_heights(&self.region_graph);
        let road_terrain_patches = self.publish_roadbed_terrain_changes();
        // Generated trees keep clear of walkways and poles beside them, possibly from a
        // neighboring terrain patch; the canopy margin covers both setbacks.
        for &chunk in &changed_chunks {
            let [min_x, min_z, max_x, max_z] = self.transit_network.roadbed.chunk_bounds(chunk);
            self.invalidate_vegetation_over((
                Vector2::new(min_x as f32, min_z as f32),
                Vector2::new(max_x as f32, max_z as f32),
            ));
        }
        let compile_ms = compile_start
            .map(|start| start.elapsed().as_secs_f64() * 1000.0)
            .unwrap_or(0.0);

        let entrances_start = road_debug.then(Instant::now);
        if rebuild_entrances {
            // On the lanes lifted above (`PARK-16`).
            self.rebuild_building_entrances_internal();
        }
        let entrances_ms = entrances_start
            .map(|start| start.elapsed().as_secs_f64() * 1000.0)
            .unwrap_or(0.0);

        self.terrain_dirty = true;
        if road_debug {
            debug_log!(
                "road",
                "terrain_rebuild_detail roadbed_ms={:.3} changed_chunks={} road_terrain_patches={} dirty_render_patches={} entrances_ms={:.3} total_ms={:.3}",
                compile_ms,
                changed_chunks.len(),
                road_terrain_patches.len(),
                self.heightmap.dirty_render_patches().len(),
                entrances_ms,
                total_start
                    .map(|start| start.elapsed().as_secs_f64() * 1000.0)
                    .unwrap_or(0.0)
            );
        }
        (road_terrain_patches, restore, installed)
    }

    /// Publishes every pending canonical roadbed change to its terrain consumers.
    ///
    /// The work is local to the union of each replaced piece's old and new cap/apron reach:
    /// `O(changed inputs * covered tiles * log local inputs)`, independent of city size.
    pub(crate) fn publish_roadbed_terrain_changes(&mut self) -> Vec<(usize, usize)> {
        let changes = self.transit_network.roadbed.take_terrain_changes();
        if changes.pieces.is_empty()
            && changes.chains.is_empty()
            && changes.segments.is_empty()
            && changes.portals.is_empty()
        {
            return Vec::new();
        }
        // The ramps of the sites in front of the changed pieces follow the road's edge
        // (`TERRAIN-78`) before the road edit copies its sites; a ramp that changed is a site
        // change. Its graded side rides on the road's record (round R2), so the commit, its
        // undo and the journal select its tiles with the road's and the preview's tiles are
        // the commit's; the rest of the site publication follows at once.
        let start = self.allocator.graded_site_changes.len();
        let boxes_start = self.allocator.building_site_dirty_bounds.len();
        let ramps = self.allocator.resolve_site_ramps_near(
            changes.pieces.iter().copied(),
            &self.transit_network.roadbed,
        );
        let ramp_changes = self.allocator.graded_site_changes.split_off(start);
        // The yards whose ground the road change can move (round YD2) resolve below.
        self.mark_yards_near_roads(&changes.pieces);
        // Their render patches refresh without a height change: no base sample moved.
        let ramp_boxes = self.allocator.building_site_dirty_bounds.split_off(boxes_start);
        if !ramp_boxes.is_empty() {
            self.mark_building_site_terrain_only_boxes(&ramp_boxes, false);
        }
        let patches = self.bump_road_terrain_payload_generations(&changes);
        self.record_graded_road_edit(&changes, &ramp_changes);
        self.last_road_terrain_changes = changes;
        self.last_road_ramp_changes = ramp_changes;
        if ramps > 0 {
            self.publish_pending_building_site_changes();
        } else {
            self.publish_pending_yards();
        }
        patches
    }

    /// Returns the ID of the nearest node to `pos` if `pos` is within
    /// [`config::BORDER_DETECTION_THRESHOLD`] metres of any map edge, or `-1` if not.
    ///
    /// Call this after road insertion with the road's start or end position to find
    /// out whether a border-connection dialog should be presented to the player.
    pub fn check_border_candidate_internal(&self, pos: Vector3) -> i64 {
        // The actual world-space boundary is derived from the heightmap dimensions, not
        // config.width_m (which is a logical grid size, not the terrain world extent).
        let (half_w, half_h) = self.heightmap.half_world_extents();
        let t = config::BORDER_DETECTION_THRESHOLD;

        let near_border =
            pos.x < -half_w + t || pos.x > half_w - t || pos.z < -half_h + t || pos.z > half_h - t;

        if !near_border {
            debug_log!(
                "economy",
                "border candidate rejected at pos=({:.1}, {:.1}, {:.1}) because it is not near the map boundary",
                pos.x,
                pos.y,
                pos.z
            );
            return -1;
        }

        // Use a generous tolerance: the node was snapped during add_road so it should be
        // very close, but terrain raycast imprecision may add a few metres of offset.
        let candidate = match crate::simulation::network::interaction::get_closest_node(
            &self.region_graph,
            pos,
            config::SNAP_TOLERANCE * 5.0,
        ) {
            Some(id) => id as i64,
            None => -1,
        };
        debug_log!(
            "economy",
            "border candidate check at pos=({:.1}, {:.1}, {:.1}) -> node_id={}",
            pos.x,
            pos.y,
            pos.z,
            candidate
        );
        candidate
    }

    /// Designates the node at `node_id` as an external border connection.
    ///
    /// Marks the node as [`Border`](crate::simulation::network::types::NodeType::Border),
    /// making a live connected road eligible for demand-driven household arrivals and external trips.
    /// A dead end's road is lengthened by [`config::BORDER_EXTENSION_M`] with a new render
    /// generation marked; the caller publishes its rebuilt pieces
    /// ([`Self::finalize_network_render_products`], `ROAD-121`). The connection has an undo
    /// record (the node's and the road's records with their junction ring), and the lengthened
    /// road's lanes, entrances and doors' lists are rebuilt locally, as an in-place edit's and
    /// its undo's are (`ROAD-122`): `O(the road's lane closure)` plus the undo's parallel
    /// `O(A / P + B / P)` membership passes. A node that is already a border changes nothing.
    pub fn set_border_connection_internal(&mut self, node_id: i32) {
        use crate::simulation::network::types::NodeType;
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        if node_id < 0 || (node_id as usize) >= self.region_graph.node_count() {
            debug_log!(
                "economy",
                "set_border_connection ignored for invalid node_id={}",
                node_id
            );
            return;
        }
        let node = node_id as u32;
        let old_pos = self.region_graph.node(node).pos;
        // A second connection would lengthen the road again and push an empty record.
        if self.region_graph.node(node).node_type == NodeType::Border {
            debug_log!(
                "economy",
                "set_border_connection ignored for node_id={}: already a border",
                node_id
            );
            return;
        }
        // Lengthened so agents spawn visually off-screen.
        let extension = self.border_extension(node);
        let edges: HashSet<usize> = extension.iter().map(|&(edge, _)| edge).collect();
        let checkpoint = self
            .region_graph
            .capture_undo_for_local_topology(edges.clone(), HashSet::from([node]));
        self.push_network_undo_delta(checkpoint, None, None);
        self.region_graph.set_node_type(node, NodeType::Border);
        debug_log!(
            "economy",
            "border connection created at node_id={} pos=({:.1}, {:.1}, {:.1})",
            node_id,
            old_pos.x,
            old_pos.y,
            old_pos.z
        );
        let Some((edge, new_pos)) = extension else {
            return;
        };
        self.region_graph.move_dead_end(node, edge, new_pos);
        // Deferred like a commit's (D7, `ROAD-68-G`); it supersedes a pending one.
        self.schedule_cch_rebuild_of_live_graph();
        let record = self.region_graph.edge(edge);
        let nodes = HashSet::from([record.start_node, record.end_node]);
        // The moved end changes the road's grid alignment source; a stale one fails to load.
        self.zoning
            .mark_cell_lots_for_roads(&self.region_graph, [edge]);
        self.transit_network
            .mark_surface_dirty_from_sets(&edges, &nodes);
        // A new render generation for the lengthened road's chunks; the caller publishes them
        // (`ROAD-121`).
        self.mark_local_network_render_dirty();
        // The lanes of the road's closure with the agents on them, then, on the compiled
        // roadbed, the entrances along them, the attachments and the doors' lists (`PARK-16`).
        // Godot's main thread runs this edit, and the passes are parallel: shared pool (CODE-17).
        crate::thread_pools::install(|| self.rebuild_in_place_edit_locally(&edges, &nodes));
        debug_log!(
            "economy",
            "border connection lane/CCH rebuild complete for node_id={} new_pos=({:.1}, {:.1}, {:.1})",
            node_id,
            new_pos.x,
            new_pos.y,
            new_pos.z
        );
    }

    // The road a border connection at `node` lengthens and the node's new place: a dead end's
    // one live road, `BORDER_EXTENSION_M` further along the line from its other end. `None` for
    // a node with more or fewer roads, or one standing on its other end.
    fn border_extension(&self, node: u32) -> Option<(usize, Vector3)> {
        let graph = &self.region_graph;
        let mut live = graph
            .node_adjacency(node)
            .iter()
            .copied()
            .filter(|&edge| !graph.edge(edge).deleted);
        let (Some(edge), None) = (live.next(), live.next()) else {
            return None;
        };
        let record = graph.edge(edge);
        let other = if record.end_node == node {
            record.start_node
        } else {
            record.end_node
        };
        let at = graph.node(node).pos;
        let direction = at - graph.node(other).pos;
        (direction.length_squared() > 0.001).then(|| {
            (
                edge,
                at + direction.normalized() * crate::config::BORDER_EXTENSION_M,
            )
        })
    }
}

impl<L> RoadEditSite<'_, L> {
    // Sets `edge`'s class, and where that makes or unmakes structure joints (`ROAD-145`),
    // re-lays the nodes `beyond` them out on the graph: their clips and the profile solve that
    // pins their arms up to them, since an arm to a joint reserves only what the joint needs.
    // Returns the edges whose profiles changed. Without `beyond` the class alone changes, as
    // before.
    fn apply_edge_class(
        &mut self,
        edge: usize,
        class: crate::simulation::network::types::EdgeClass,
        beyond: &HashSet<u32>,
    ) -> HashSet<usize> {
        self.graph.edge_mut(edge).class = class;
        let mut changed = HashSet::new();
        if !beyond.is_empty() {
            self.graph.rebuild_intersection_clips_for_nodes(beyond);
            self.graph
                .finalize_junction_endpoint_profiles(beyond, Some(self.terrain), &mut changed);
        }
        changed
    }

    // Sets the override and re-lays the node out on the graph: its clips and the profile solve
    // that pins its arms up to them, since a crossing moves the mouths. Returns the edges whose
    // profiles changed.
    pub(super) fn apply_crosswalk_toggle(
        &mut self,
        node: u32,
        edge: usize,
        enabled: bool,
    ) -> HashSet<usize> {
        self.graph.set_crosswalk_override(node, edge, enabled);
        let nodes = HashSet::from([node]);
        self.graph.rebuild_intersection_clips_for_nodes(&nodes);
        let mut changed = HashSet::new();
        self.graph
            .finalize_junction_endpoint_profiles(&nodes, Some(self.terrain), &mut changed);
        changed
    }
}

#[cfg(test)]
mod tests {
    use crate::simulation::buildings::allocator::LandId;
    use super::{BulldozeTargetKind, SimCore, TerrainBrushMode};
    use crate::nodes::sim::core::PendingDemandSpawnAction;

    use crate::simulation::buildings::allocator::Building;
    use crate::simulation::core::config::WorldConfig;

    use crate::simulation::economy::demand::DemandSpawnAction;

    use crate::simulation::network::graph::{Edge, RegionGraph};
    use crate::simulation::network::render::NetworkMeshData;
    use crate::simulation::network::roadbed::PieceId;
    use crate::simulation::network::types::{
        EdgeClass, NodeType, TransitFlags, TransitType, VehicleFrontageAccess,
    };

    use crate::simulation::terrain::TerrainSystem;

    use crate::simulation::zoning::ZoneType;
    use godot::prelude::{Vector2, Vector3};
    use std::collections::HashSet;

    fn test_core() -> SimCore {
        use crate::nodes::sim::core::CityTreasury;
        let config = WorldConfig::default();
        SimCore {
            treasury: CityTreasury::new(0.0),
            terrain_dirty: false,
            water_dirty: false,
            benchmark_mode: true,
            ..SimCore::new(config)
        }
    }

    fn add_test_road_edge(graph: &mut RegionGraph, start_node: u32, end_node: u32) -> usize {
        let start = graph.node(start_node).pos;
        let end = graph.node(end_node).pos;
        graph.add_edge(Edge {
            sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
            start_node,
            end_node,
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
            class: EdgeClass::Standard,
            width: 7.0,
            fwd_lanes: 1,
            bkw_lanes: 1,
            speed_limit: 50.0,
            base_cost: start.distance_to(end),
            physical_length: start.distance_to(end),
            start_clip: 0.0,
            end_clip: 0.0,
            geometry: vec![start, end],
            physical_geometry: vec![start, end],
            deleted: false,
            no_building_spawn: false,
            no_street_lights: false,
            vehicle_frontage_access: VehicleFrontageAccess::BothSides,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            pocket: None,
            sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
            roundabout: None,
        })
    }

    fn test_building(asset_id: &str, center_x: f32, support_height_m: f32) -> Building {
        let mut building = crate::simulation::buildings::allocator::indexed_test_building(
            asset_id.to_owned(),
            ZoneType::Residential,
            0,
        );
        building.center_x = center_x;
        building.support_height_m = support_height_m;
        building.width_cells = 2;
        building.depth_cells = 2;
        building.side_offset = 1.0;
        building.edge_idx = usize::MAX;
        building
    }

    #[test]
    fn set_vehicle_frontage_access_internal_updates_edge_and_ignores_invalid_codes() {
        let mut core = test_core();
        let n0 = core
            .region_graph
            .add_node(Vector3::new(0.0, 0.0, 0.0), NodeType::Junction);
        let n1 = core
            .region_graph
            .add_node(Vector3::new(10.0, 0.0, 0.0), NodeType::Junction);
        core.region_graph.add_edge(Edge {
            sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
            start_node: n0,
            end_node: n1,
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
            class: EdgeClass::Standard,
            width: 7.0,
            fwd_lanes: 1,
            bkw_lanes: 1,
            speed_limit: 50.0,
            base_cost: 10.0,
            physical_length: 10.0,
            start_clip: 0.0,
            end_clip: 0.0,
            geometry: vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(10.0, 0.0, 0.0)],
            physical_geometry: vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(10.0, 0.0, 0.0)],
            deleted: false,
            no_building_spawn: false,
            no_street_lights: false,
            vehicle_frontage_access: VehicleFrontageAccess::BothSides,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            pocket: None,
            sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
            roundabout: None,
        });

        core.set_vehicle_frontage_access_internal(0, 0);
        assert_eq!(
            core.region_graph.edge(0).vehicle_frontage_access,
            VehicleFrontageAccess::SameSideOnly
        );

        core.set_vehicle_frontage_access_internal(0, 9);
        assert_eq!(
            core.region_graph.edge(0).vehicle_frontage_access,
            VehicleFrontageAccess::SameSideOnly
        );
    }

    #[test]
    fn set_no_building_spawn_preserves_unrelated_rezone_grace() {
        use crate::assets::AssetManifest;
        use crate::nodes::sim::core::street_scene::built_house_at;
        use crate::simulation::parcels::book::tests::rezone_built;
        use crate::simulation::parcels::frontage::LineValue;
        use crate::simulation::parcels::land_use::LandUse;
        use godot::prelude::Vector2;

        let mut core = test_core();
        let mut manifest: AssetManifest = serde_json::from_value(serde_json::json!({
            "asset_id": "house", "display_name": "House",
            "building": {
                "placement_mode": "zoned_private", "zone_type": "residential", "density": "low",
                "lot_width_cells": 1, "lot_depth_cells": 1,
                "flat_size_m2": 80.0, "household_capacity": 1
            },
            "mesh_parts": [{"name": "main", "lods": [{"file": "lod0.glb", "distance_min_m": 0.0}]}],
            "anchors": [{"type": "entrance", "name": "main", "position": [0.0, 0.0, 0.5], "forward": [0.0, 0.0, 1.0]}]
        })).unwrap();
        manifest.validate().unwrap();
        // a 6 m x 8 m structure box behind its door, without which no recipe makes its plot
        // (`PARCEL-12` rounds p12-P1-2 and p12-P1-3)
        manifest.mesh_parts[0].imported_bounds = Some([[-3.0, 0.0, -7.5], [3.0, 6.0, 0.5]]);
        core.allocator
            .registry
            .register("test", manifest, String::new());
        // A house on a built parcel by each of two roads (`PARCEL-12` round p12-P1-LO): one
        // station's Street stroke and the house on its free parcel.
        let mut edges = Vec::new();
        for z in [0.0, 200.0] {
            let start = core
                .region_graph
                .add_node(Vector3::new(-60.0, 0.0, z), NodeType::Junction);
            let end = core
                .region_graph
                .add_node(Vector3::new(60.0, 0.0, z), NodeType::Junction);
            edges.push((add_test_road_edge(&mut core.region_graph, start, end), z));
        }
        // the roads laid below the road tool: lanes, roadbed and the book made from them, as
        // a load makes it
        core.transit_network
            .lane_system
            .rebuild(&mut core.region_graph);
        core.transit_network
            .roadbed
            .compile_dirty(&core.region_graph);
        core.parcels = crate::simulation::parcels::book::ParcelBook::from_roads(
            crate::simulation::parcels::blocks::WorldFrame::of_world(&core.config),
            &core.region_graph,
            &core.transit_network.roadbed,
        );
        let mut built_ids = Vec::new();
        for (edge, z) in edges {
            let (_, id) = built_house_at(&mut core, "test:house", edge, Vector2::new(0.0, z - 20.0));
            built_ids.push(id);
        }
        // The second house on another use's land: its parcel painted for shops, which starts its
        // grace at its daily phase (19.24, `a_repaint_under_a_building_starts_the_grace_of_a_lot`).
        assert!(rezone_built(&mut core, built_ids[1], LineValue::Land(LandUse::CommercialLow)) > 0);
        assert!(!core.allocator.compatibility_expired(
            1,
            1,
            &core.zoning,
            &core.region_graph,
            Some(&core.parcels)
        ));
        let building = &core.allocator.buildings[1];
        assert_eq!(
            (building.pending_redevelopment, building.rezone_grace_days_remaining),
            (true, 3)
        );

        core.set_no_building_spawn_internal(0, true);
        core.adopt_pending_cell_lots();

        assert!(core.region_graph.edge(0).no_building_spawn);
        assert!(core.parcels.built().get(built_ids[0]).is_none());
        assert_eq!(core.allocator.buildings.len(), 1);
        assert_eq!(core.allocator.buildings[0].parcel_id, LandId::built(built_ids[1]));
        assert_eq!(
            (core.allocator.parcel_buildings.get(&built_ids[1]))
                .and_then(|&handle| core.allocator.building_handles.resolve(handle)),
            Some(0)
        );
        for _ in 0..3 {
            core.set_no_building_spawn_internal(0, false);
            core.set_no_building_spawn_internal(0, true);
            assert_eq!(core.allocator.buildings.len(), 1);
            let building = &core.allocator.buildings[0];
            assert!(building.pending_redevelopment);
            assert_eq!(building.rezone_grace_days_remaining, 3);
        }
        core.allocator.maintain(
            1,
            &mut core.zoning,
            &mut core.agents,
            &mut core.households,
            &mut core.logistics,
            &mut core.treasury.balance,
            &mut core.transit_network,
            &mut core.region_graph,
        );
        // A day of grace passes at the building's daily phase, which reads the book (the
        // editing paths' maintenance holds none and leaves the grace as it stands).
        assert!(!core.allocator.compatibility_expired(
            0,
            1,
            &core.zoning,
            &core.region_graph,
            Some(&core.parcels)
        ));
        assert_eq!(core.allocator.buildings[0].rezone_grace_days_remaining, 2);
    }

    #[test]
    fn bulldoze_preserves_remote_lane_owners() {
        let mut core = test_core();
        for z in [0.0, 200.0] {
            let start = core
                .region_graph
                .add_node(Vector3::new(-60.0, 0.0, z), NodeType::Junction);
            let end = core
                .region_graph
                .add_node(Vector3::new(60.0, 0.0, z), NodeType::Junction);
            add_test_road_edge(&mut core.region_graph, start, end);
        }
        core.region_graph.rebuild_adjacency_list();
        core.transit_network
            .lane_system
            .rebuild(&mut core.region_graph);
        let remote_lanes = core.transit_network.lane_system.edge_lanes[&1].clone();

        assert!(core.bulldoze_road_edge(0));

        assert_eq!(
            core.transit_network.lane_system.edge_lanes[&1], remote_lanes,
            "ROAD-13: local invalidation must not renumber a distant agent's live lane"
        );
        for id in remote_lanes {
            assert_eq!(core.transit_network.lane_system.lanes[id].edge_id, 1);
        }
        assert!(!core.transit_network.lane_system.edge_lanes.contains_key(&0));
    }

    #[test]
    fn bulldoze_road_targets_tightly_deletes_and_undo_restores() {
        let mut core = test_core();
        let n0 = core
            .region_graph
            .add_node(Vector3::new(-60.0, 0.0, 0.0), NodeType::Junction);
        let n1 = core
            .region_graph
            .add_node(Vector3::new(60.0, 0.0, 0.0), NodeType::Junction);
        core.region_graph.add_edge(Edge {
            sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
            start_node: n0,
            end_node: n1,
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
            class: EdgeClass::Standard,
            width: 7.0,
            fwd_lanes: 1,
            bkw_lanes: 1,
            speed_limit: 50.0,
            base_cost: 120.0,
            physical_length: 120.0,
            start_clip: 0.0,
            end_clip: 0.0,
            geometry: vec![Vector3::new(-60.0, 0.0, 0.0), Vector3::new(60.0, 0.0, 0.0)],
            physical_geometry: vec![Vector3::new(-60.0, 0.0, 0.0), Vector3::new(60.0, 0.0, 0.0)],
            deleted: false,
            no_building_spawn: false,
            no_street_lights: false,
            vehicle_frontage_access: VehicleFrontageAccess::BothSides,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            pocket: None,
            sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
            roundabout: None,
        });
        core.region_graph.rebuild_adjacency_list();
        // Free parcels on both sides (`PARCEL-12` round p12-P1-5, where two empty lots stood):
        // the road is laid straight into the graph, so the book is made from the roads first, as
        // a load makes it, then each side zoned by a Street stroke.
        {
            use crate::simulation::parcels::blocks::WorldFrame;
            use crate::simulation::parcels::book::ParcelBook;
            use crate::simulation::parcels::frontage::LineValue;
            use crate::simulation::parcels::land_use::LandUse;
            use crate::simulation::zoning::profiles::ZoneDensity;
            core.transit_network.roadbed.compile_dirty(&core.region_graph);
            let world = WorldFrame::of_world(&core.config);
            core.parcels =
                ParcelBook::from_roads(world, &core.region_graph, &core.transit_network.roadbed);
            let land_use = LandUse::of_zoning(ZoneType::Residential, ZoneDensity::Low).unwrap();
            for z in [-12_000, 12_000] {
                let written =
                    core.zone_stretch([-50_000, z], [50_000, z], LineValue::Land(land_use));
                assert!(matches!(written, Some(Ok(n)) if n > 0), "side {z}: {written:?}");
            }
        }
        // The free parcels at the two points after the edit's publication (as Godot's: it
        // brings the book up to the edit or its undo).
        let free_keys = |core: &mut SimCore| {
            core.adopt_pending_cell_lots();
            core.finalize_network_render_products();
            [-20.0, 20.0].map(|z| {
                crate::nodes::sim::core::street_scene::free_parcel_at(core, Vector2::new(0.0, z))
            })
        };
        let original_parcel_ids = free_keys(&mut core);
        assert!(original_parcel_ids.iter().all(Option::is_some), "{original_parcel_ids:?}");

        let target = core.resolve_bulldoze_target(0.0, 0.0).expect("road target");
        assert_eq!(target.kind, BulldozeTargetKind::Road);
        assert_eq!(target.id, 0);
        assert!(
            core.resolve_bulldoze_target(0.0, 20.0).is_none(),
            "bulldoze targeting must stay close to the actual road footprint"
        );

        assert_eq!(core.bulldoze_prepared_target_internal(target), Some(true));
        assert!(core.region_graph.edge(0).deleted);
        assert!(
            !core
                .region_graph
                .get_edges_near_point(Vector3::new(0.0, 0.0, 0.0), 8.0)
                .contains(&0)
        );
        assert!(core.network_dirty);
        assert!(core.terrain_dirty);
        assert_eq!(free_keys(&mut core), [None, None], "no street side, no free parcel");

        assert!(core.undo_action_internal());
        assert!(!core.region_graph.edge(0).deleted);
        assert_eq!(
            free_keys(&mut core),
            original_parcel_ids,
            "the undo gives the free parcels back under their keys"
        );
        assert!(
            core.region_graph
                .get_edges_near_point(Vector3::new(0.0, 0.0, 0.0), 8.0)
                .contains(&0)
        );
    }

    // `ROAD-68` open question 37 (b): the road pick compares distances exactly, then takes the
    // lower edge id, whichever order the R-tree holds the edges in.
    #[test]
    fn bulldoze_road_pick_compares_exactly_and_ties_take_the_lowest_edge_id() {
        let mut core = test_core();
        // Edges 0 and 1 lie 2 m either side of x = 1000. Edge 3 lies 0.25 m from the origin and
        // edge 2 three ulps further, its squared distance within `f32::EPSILON` of edge 3's.
        let near = f32::from_bits(0.25_f32.to_bits() + 3);
        for x in [998.0, 1002.0, -near, 0.25] {
            let start = core
                .region_graph
                .add_node(Vector3::new(x, 0.0, -60.0), NodeType::Junction);
            let end = core
                .region_graph
                .add_node(Vector3::new(x, 0.0, 60.0), NodeType::Junction);
            add_test_road_edge(&mut core.region_graph, start, end);
        }
        for order in [[0, 1, 2, 3], [3, 2, 1, 0]] {
            for id in 0..4 {
                core.region_graph.remove_from_spatial_index(id);
            }
            for id in order {
                core.region_graph.add_to_spatial_index(id);
            }
            let pick = |x: f32| {
                core.resolve_bulldoze_target(x, 0.0)
                    .map(|target| (target.kind, target.id))
            };
            assert_eq!(
                pick(1000.0),
                Some((BulldozeTargetKind::Road, 0)),
                "exact tie, tree insertion order {order:?}"
            );
            assert_eq!(
                pick(0.0),
                Some((BulldozeTargetKind::Road, 3)),
                "nearer by less than f32::EPSILON, tree insertion order {order:?}"
            );
        }
    }

    #[test]
    fn runtime_undo_restores_pending_demand_spawn_queue() {
        let mut core = test_core();
        core.pending_demand_spawns
            .push_back(PendingDemandSpawnAction {
                id: 0,
                due_minute: 42,
                zone_type: ZoneType::Residential,
                action: DemandSpawnAction {
                    parcel_id: LandId::from_raw(7),
                    asset_id: "building.residential.test".to_owned(),
                },
                planned_day_index: 2,
                planned_minute_of_day: 60,
                permit: Default::default(),
                counted: false,
            });

        core.push_undo_state_with_runtime(false, false, false, true);
        core.pending_demand_spawns.clear();

        assert!(core.undo_action_internal());
        let pending = core
            .pending_demand_spawns
            .front()
            .expect("runtime undo must restore delayed demand spawns");
        assert_eq!(pending.due_minute, 42);
        assert_eq!(pending.zone_type, ZoneType::Residential);
        assert_eq!(pending.action.parcel_id, LandId::from_raw(7));
        assert_eq!(pending.action.asset_id, "building.residential.test");
        assert_eq!(pending.planned_day_index, 2);
        assert_eq!(pending.planned_minute_of_day, 60);
    }

    #[test]
    fn building_bulldoze_undo_restores_erased_cell_lot_and_generation() {
        use crate::simulation::zoning::cells::{
            CellBounds, CellFrontage, CellLot, CellSelectionShape,
        };
        use glam::DVec2;
        let mut core = test_core();
        let start = core
            .region_graph
            .add_node(Vector3::new(-60.0, 0.0, 0.0), NodeType::Junction);
        let end = core
            .region_graph
            .add_node(Vector3::new(60.0, 0.0, 0.0), NodeType::Junction);
        let edge = add_test_road_edge(&mut core.region_graph, start, end);
        core.zoning.generate_cells(
            &core.region_graph,
            CellBounds {
                min: DVec2::splat(-100.0),
                max: DVec2::splat(100.0),
            },
            |_| false,
        );
        let point = DVec2::new(-25.0, 10.0);
        let selection = core.zoning.cells.select(CellSelectionShape::Fill, &[point]);
        core.zoning.paint_cells(&selection, 1, |_| false).unwrap();
        let lot = CellLot::new(
            core.zoning.cells.pick(point).unwrap(),
            2,
            2,
            CellFrontage::MinY,
        )
        .unwrap();
        let id = core
            .zoning
            .install_prevalidated_cell_lot(lot, edge, -1, 1.0 / 3.0, 1)
            .unwrap();
        core.zoning.restore_parcel_build_generation(id.raw(), 9);
        let parcel = core.zoning.parcels.get(id).unwrap();
        let mut building = test_building("building.cell_removed", parcel.center().x, 0.0);
        building.center_y = parcel.center().y;
        building.facing_dir = -parcel.normal();
        building.parcel_id = LandId::from(id);
        building.edge_idx = edge;
        building.side = -1;
        building.frontage_t = parcel.frontage_center_t();
        building.build_generation = 9;
        building.pending_redevelopment = true;
        building.rezone_grace_days_remaining = 11;
        core.allocator.buildings.push(building);
        assert!(core.zoning.occupy_parcel(id.raw(), 0));
        let selection = core.zoning.cells.select(CellSelectionShape::Cell, &[point]);
        core.zoning.paint_cells(&selection, 0, |_| false).unwrap();
        core.allocator
            .rebuild_building_site_clients(core.zoning.config.zone_cell_m);
        core.allocator.rebuild_zone_index();
        let paint = core.zoning.cells.saved_cells();
        assert!(core.bulldoze_building(0));
        assert!(core.zoning.parcels.get(id).is_none());
        assert!(lot.cells().all(|key| core.zoning.cells.lot(key) == Some(0)));
        assert!(core.undo_action_internal());
        let parcel = core.zoning.parcels.get(id).unwrap();
        assert_eq!(parcel.occupied_building(), Some(0));
        assert_eq!(parcel.zone_profile_runtime_id(), 0);
        assert_eq!(parcel.build_generation(), 9);
        assert_eq!(core.zoning.cells.saved_cells(), paint);
        assert!(
            lot.cells()
                .all(|key| core.zoning.cells.lot(key) == Some(id.raw()))
        );
        assert!(core.allocator.buildings[0].pending_redevelopment);
        assert_eq!(core.allocator.buildings[0].rezone_grace_days_remaining, 11);
    }

    // The occupied lot keeps its claim and paint until its building goes, which the bulldoze
    // now does in the same edit (`SAVE-07`); the free paint loses its road column with the road
    // and goes (`ZONE-14`, D-removal), and the undo gives the paint back, not the building
    // (`ZONE-09`).
    #[test]
    fn curved_road_bulldoze_removes_its_building_and_undo_returns_the_paint() {
        use crate::simulation::zoning::cells::{CellBounds, CellLotSize, CellSelectionShape};
        use glam::DVec2;

        for (angle, erased) in [0.0_f64, 0.35]
            .into_iter()
            .flat_map(|angle| [false, true].map(|erased| (angle, erased)))
        {
            let mut core = test_core();
            core.benchmark_mode = false;
            let u = DVec2::new(angle.cos(), angle.sin());
            let points = [(-60.0, 0.0), (-20.0, 2.0), (20.0, 8.0), (60.0, 18.0)]
                .map(|(x, y)| {
                    let p = u * x + u.perp() * y;
                    Vector3::new(p.x as f32, 0.0, p.y as f32)
                })
                .to_vec();
            assert!(core.add_road_internal(points, 1, 1).committed);
            finalize_network_render_for_test(&mut core);
            let bounds = CellBounds {
                min: DVec2::splat(-200.0),
                max: DVec2::splat(200.0),
            };
            core.zoning
                .generate_cells(&core.region_graph, bounds, |_| false);
            let selection = core.zoning.cells.select(
                CellSelectionShape::Brush { radius_m: 200.0 },
                &[DVec2::ZERO],
            );
            core.zoning.paint_cells(&selection, 1, |_| false).unwrap();
            let lots = core.zoning.derive_cell_lots(
                &core.region_graph,
                bounds,
                &[CellLotSize {
                    profile: 1,
                    width: 2,
                    depth: 2,
                    corner: None,
                }],
                |_, _| false,
            );
            let id = lots.created[0];
            let parcel = core.zoning.parcels.get(id).unwrap().clone();
            let lot = parcel.cell_lot().unwrap();
            let mut building =
                test_building("building.curved_road_removed", parcel.center().x, 0.0);
            building.center_y = parcel.center().y;
            building.facing_dir = -parcel.normal();
            building.parcel_id = LandId::from(id);
            building.edge_idx = parcel.edge_idx();
            building.side = parcel.side();
            building.frontage_t = parcel.frontage_center_t();
            core.allocator.buildings.push(building);
            assert!(core.zoning.occupy_parcel(id.raw(), 0));
            core.allocator
                .rebuild_building_site_clients(core.config.zone_cell_m);
            core.allocator.rebuild_zone_index();
            if erased {
                let selection = core.zoning.cells.select(
                    CellSelectionShape::Brush { radius_m: 200.0 },
                    &[DVec2::ZERO],
                );
                core.zoning.paint_cells(&selection, 0, |_| false).unwrap();
            }
            let paint = core.zoning.cells.saved_cells();
            assert!(core.bulldoze_road_edge(0));
            assert!(core.region_graph.edge(0).deleted);
            assert!(
                core.allocator.buildings.is_empty(),
                "the building goes with its road"
            );
            core.prepare_cell_lots_internal();
            assert!(core.zoning.parcels.get(id).is_none());
            assert!(
                lot.cells()
                    .all(|key| core.zoning.cells.lot(key).is_none_or(|id| id == 0))
            );
            assert!(core.undo_action_internal(), "angle={angle} erased={erased}");
            core.rebuild_network_surface_terrain_internal();
            assert!(!core.region_graph.edge(0).deleted);
            assert!(core.allocator.buildings.is_empty());
            // The painted cells come back; an erased cell the lot's claim kept is no paint
            // once the claim is gone.
            let painted = |cells: Vec<_>| -> Vec<_> {
                cells
                    .into_iter()
                    .filter(|&(_, profile)| profile != 0)
                    .collect()
            };
            assert_eq!(painted(core.zoning.cells.saved_cells()), painted(paint));
        }
    }

    #[test]
    fn building_bulldoze_undo_restores_swap_removed_building_and_site() {
        use crate::assets::AssetManifest;
        use crate::nodes::sim::core::street_scene::built_house_at;
        let mut core = test_core();
        let start = core
            .region_graph
            .add_node(Vector3::new(-60.0, 0.0, 0.0), NodeType::Junction);
        let end = core
            .region_graph
            .add_node(Vector3::new(60.0, 0.0, 0.0), NodeType::Junction);
        let edge = add_test_road_edge(&mut core.region_graph, start, end);
        core.region_graph.rebuild_adjacency_list();
        // Two houses on built parcels (`PARCEL-12` round p12-P1-5, where two test buildings
        // stood on lots): the road is laid straight into the graph, so the book is made from the
        // roads first, as a load makes it. Each house has its own asset, named as the buildings
        // were, with a 6 m x 8 m structure box (no recipe makes a plot without one).
        {
            use crate::simulation::parcels::blocks::WorldFrame;
            use crate::simulation::parcels::book::ParcelBook;
            core.transit_network.roadbed.compile_dirty(&core.region_graph);
            let world = WorldFrame::of_world(&core.config);
            core.parcels =
                ParcelBook::from_roads(world, &core.region_graph, &core.transit_network.roadbed);
        }
        for name in ["removed", "moved"] {
            let mut manifest: AssetManifest = serde_json::from_value(serde_json::json!({
                "asset_id": name, "display_name": "House",
                "building": {
                    "placement_mode": "zoned_private", "zone_type": "residential", "density": "low",
                    "lot_width_cells": 1, "lot_depth_cells": 1,
                    "flat_size_m2": 80.0, "household_capacity": 1
                },
                "mesh_parts": [{"name": "main", "lods": [{"file": "lod0.glb", "distance_min_m": 0.0}]}],
                "anchors": [{"type": "entrance", "name": "main", "position": [0.0, 0.0, 0.5], "forward": [0.0, 0.0, 1.0]}]
            }))
            .unwrap();
            manifest.validate().unwrap();
            manifest.mesh_parts[0].imported_bounds = Some([[-3.0, 0.0, -7.5], [3.0, 6.0, 0.5]]);
            core.allocator.registry.register("test", manifest, String::new());
        }
        let mut parcel_ids = Vec::new();
        for (idx, (asset, x)) in [("test:removed", -20.0), ("test:moved", 20.0)]
            .into_iter()
            .enumerate()
        {
            let (index, id) = built_house_at(&mut core, asset, edge, Vector2::new(x, -20.0));
            assert_eq!(index, idx);
            parcel_ids.push(id);
        }
        let original_sites = core.allocator.building_sites.clone();
        // The deadlines the two placements listed (built at once, their entries left to lapse).
        let placed_deadlines = core.allocator.pending_construction.clone();
        // The removed building is still a construction site.
        let complete_slot =
            core.allocator.now_slot + 4 * crate::simulation::core::scheduler::SLOTS_PER_HOUR;
        core.allocator.buildings[0].construction_total_hours = 4;
        core.allocator.buildings[0].construction_complete_slot = complete_slot;
        let removed = core.allocator.building_handles.handle(0);
        let moved = core.allocator.building_handles.handle(1);
        // The built parcel `id`'s building's index, read through its handle.
        let on_parcel = |core: &SimCore, id: u64| {
            core.parcels.built().get(id)?;
            let handle = *core.allocator.parcel_buildings.get(&id)?;
            core.allocator.building_handles.resolve(handle)
        };

        assert!(core.bulldoze_building(0));
        assert_eq!(core.allocator.buildings.len(), 1);
        assert_eq!(core.allocator.buildings[0].asset_id, "test:moved");
        core.adopt_pending_cell_lots();
        assert_eq!(on_parcel(&core, parcel_ids[0]), None);
        assert_eq!(on_parcel(&core, parcel_ids[1]), Some(0));

        assert!(core.undo_action_internal());
        assert_eq!(core.allocator.buildings.len(), 2);
        assert_eq!(core.allocator.buildings[0].asset_id, "test:removed");
        assert_eq!(core.allocator.buildings[1].asset_id, "test:moved");
        // The moved building keeps its handle; the restored one takes a new handle and lists
        // its construction deadline again.
        let handles = &core.allocator.building_handles;
        assert_eq!(handles.resolve(moved), Some(1));
        assert_eq!(handles.resolve(removed), None);
        assert_eq!(handles.resolve(handles.handle(0)), Some(0));
        let mut listed = placed_deadlines;
        listed.push((handles.handle(0), complete_slot));
        assert_eq!(core.allocator.pending_construction, listed);
        core.adopt_pending_cell_lots();
        for (idx, id) in parcel_ids.into_iter().enumerate() {
            assert_eq!(on_parcel(&core, id), Some(idx));
        }
        assert_eq!(core.allocator.building_sites.len(), original_sites.len());
        for (restored, original) in core.allocator.building_sites.iter().zip(&original_sites) {
            assert_eq!(restored.footprint_world, original.footprint_world);
            assert_eq!(restored.lot_footprint_world, original.lot_footprint_world);
            assert_eq!(restored.support_height_m, original.support_height_m);
        }
    }

    #[test]
    fn building_bulldoze_undo_reverses_only_its_city_freight_refund() {
        use crate::assets::AssetManifest;
        use crate::simulation::economy::definitions::load_runtime_economy_catalog;
        use crate::simulation::economy::logistics::{
            CarrierClass, Shipment, ShipmentEndpoint, ShipmentStatus,
        };

        for removed in [0, 1] {
            let mut core = test_core();
            let manifest: AssetManifest = serde_json::from_value(serde_json::json!({
                "asset_id": "water", "display_name": "Water plant",
                "building": {
                    "placement_mode": "explicit", "lot_width_cells": 2, "lot_depth_cells": 2,
                    "service_class": "water", "economy_profile": "water_plant_basic"
                },
                "mesh_parts": [{"name": "main", "lods": [{"file": "lod0.glb", "distance_min_m": 0.0}]}],
                "anchors": [{"type": "entrance", "name": "main", "position": [0.0, 0.0, 0.5], "forward": [0.0, 0.0, 1.0]}]
            })).unwrap();
            manifest.validate().unwrap();
            core.allocator
                .registry
                .register("test", manifest, String::new());
            let catalog = load_runtime_economy_catalog().unwrap();
            let machinery = catalog.resource_runtime_id_for_id("machinery").unwrap();
            let mut water = test_building("test:water", 20.0, 7.0);
            water.zone_type = ZoneType::None;
            water.economy_profile_runtime_id = catalog
                .profile_for_id("water_plant_basic")
                .unwrap()
                .runtime_id;
            water.daily_city_funded_input_cost = 800.0;
            core.allocator.buildings = vec![test_building("supplier", -20.0, 3.0), water];
            core.allocator
                .rebuild_building_site_clients(core.config.zone_cell_m);
            core.allocator.rebuild_zone_index();
            core.treasury.balance = 1_200.0;
            core.logistics.shipments.push(Shipment {
                id: 0,
                resource_runtime_id: machinery,
                amount: 40.0,
                source: ShipmentEndpoint::Building(0),
                destination: ShipmentEndpoint::Building(1),
                carrier_class: CarrierClass::Truck,
                status: ShipmentStatus::InTransit,
                carrier: crate::simulation::economy::agents::AgentHandle::NONE,
                total_cost: 800.0,
                freight_cost: 0.0,
                eta_hours: 1,
                leg_started_hour: 0,
                trip_event_slot: 0,
                cargo_loaded: false,
            });

            assert!(core.bulldoze_building(removed));
            assert_eq!(core.treasury.balance, 2_000.0);
            assert!(core.logistics.shipments.is_empty());
            core.treasury.balance += 9.0;

            assert!(core.undo_action_internal());
            assert_eq!(core.treasury.balance, 1_209.0);
            assert_eq!(core.allocator.buildings[1].asset_id, "test:water");
            assert_eq!(
                core.allocator.buildings[1].daily_city_funded_input_cost,
                800.0
            );
            assert_eq!(core.logistics.shipments.len(), 1);
            assert_eq!(
                core.logistics.shipments[0].destination,
                ShipmentEndpoint::Building(1)
            );
        }
    }

    #[test]
    fn building_bulldoze_undo_rebinds_the_restored_carrier_handle() {
        use crate::simulation::economy::agents::VEHICLE_FREIGHT_DELIVERY;
        use crate::simulation::economy::logistics::{
            CarrierClass, Shipment, ShipmentEndpoint, ShipmentStatus,
        };

        let mut core = test_core();
        core.allocator.buildings = vec![
            test_building("supplier", -20.0, 3.0),
            test_building("buyer", 20.0, 7.0),
        ];
        core.allocator
            .rebuild_building_site_clients(core.config.zone_cell_m);
        core.allocator.rebuild_zone_index();
        let carrier = core.agents.spawn_housed_agent(usize::MAX, 0.0, 0.0);
        core.agents.vehicle_type[carrier] = VEHICLE_FREIGHT_DELIVERY;
        core.agents.freight_shipment_id[carrier] = 0;
        // Removing the carrier moves this agent into its slot; undo moves it to the end.
        let other = core.agents.spawn_housed_agent(usize::MAX, 0.0, 0.0);
        let other_handle = core.agents.agent_handle(other);
        let other_seed = core.agents.schedule_seed[other];
        let carrier_handle = core.agents.agent_handle(carrier);
        core.logistics.shipments.push(Shipment {
            id: 0,
            resource_runtime_id: 1,
            amount: 40.0,
            source: ShipmentEndpoint::Building(0),
            destination: ShipmentEndpoint::Building(1),
            carrier_class: CarrierClass::Truck,
            status: ShipmentStatus::InTransit,
            carrier: carrier_handle,
            total_cost: 0.0,
            freight_cost: 0.0,
            eta_hours: 1,
            leg_started_hour: 0,
            trip_event_slot: 0,
            cargo_loaded: true,
        });

        assert!(core.bulldoze_building(1));
        assert_eq!(core.agents.len(), 1);
        assert!(core.undo_action_internal());
        // The removed shipment's checks found nothing; undo checks the carrier again at the
        // next slot (`SIM-02-J`). A freight check saves as kind 3 with the shipment id.
        let next_slot = core.time.absolute_slot() + 1;
        assert!(
            core.events
                .pending()
                .iter()
                .any(|timed| timed.slot == next_slot && timed.event.to_saved() == (3, 0))
        );
        assert!(core.logistics.trip_event_due(0, next_slot));

        let restored = core
            .agents
            .resolve_agent(core.logistics.shipments[0].carrier)
            .expect("undo rebinds the shipment to its restored carrier");
        assert_eq!(restored, carrier);
        assert_eq!(core.agents.freight_shipment_id[restored], 0);
        assert_eq!(core.agents.resolve_agent(carrier_handle), None);
        let moved = core.agents.resolve_agent(other_handle).unwrap();
        assert_eq!(core.agents.schedule_seed[moved], other_seed);
    }

    #[test]
    fn bulldoze_revalidates_offset_building_footprint() {
        let mut core = test_core();
        core.allocator.buildings = vec![test_building("offset", -20.0, 3.0)];
        core.allocator
            .rebuild_building_site_clients(core.config.zone_cell_m);
        let site = &mut core.allocator.building_sites[0];
        for point in &mut site.footprint_world {
            *point += Vector2::new(0.0, 40.0);
        }
        let point = site.footprint_world.iter().copied().sum::<Vector2>()
            / site.footprint_world.len() as f32;
        core.allocator.recompute_max_site_radius_m();
        core.allocator.reindex_site_clients();
        core.allocator.rebuild_zone_index();
        let target = core.resolve_bulldoze_target(point.x, point.y).unwrap();
        assert_eq!(Vector2::new(target.center.x, target.center.z), point);
        assert_eq!(core.bulldoze_prepared_target_internal(target), Some(false));
        assert!(core.undo_action_internal());
    }

    #[test]
    fn bulldoze_vegetation_matches_brush_clear_and_preserves_neighbours() {
        use crate::nodes::simulation_node::vegetation_api;
        use crate::simulation::vegetation::edits::{
            AuthoredPlant, VegetationCell, VegetationLayer,
        };

        let mut core = test_core();
        core.heightmap = TerrainSystem::with_chunking(257, 257, 10.0, 65, 400.0);
        core.vegetation.config.enabled = false;
        core.prepare_bulldoze_target_indices();
        let cell = VegetationCell {
            layer: VegetationLayer::Canopy,
            x: 0,
            z: 0,
        };
        for species in 0..=3 {
            let plant = AuthoredPlant {
                x: 1.0,
                z: 1.0,
                yaw: 0.0,
                scale: 1.0,
                species,
                variant: 0,
            };
            let neighbour = AuthoredPlant { x: 1.005, ..plant };
            // Insert the neighbour first: clearing it later compacts the target's index.
            core.vegetation_edits.add(cell, neighbour);
            core.vegetation_edits.add(cell, plant);
            let target = core.resolve_bulldoze_target(plant.x, plant.z).unwrap();
            assert_eq!(target.kind, BulldozeTargetKind::Vegetation);
            assert_eq!(target.kind.as_str(), "vegetation");
            assert_eq!(target.points.len(), 16);
            assert!(
                target
                    .points
                    .iter()
                    .all(|p| p.is_finite() && p.y > 400.0)
            );
            let radius = if species == 0 {
                3.0
            } else if species == 1 {
                3.5
            } else {
                1.0
            };
            assert!((target.points[0].x - target.center.x - radius).abs() < 0.001);
            let undo_depth = core.undo_stack.len();
            assert_eq!(core.bulldoze_prepared_target_internal(target), Some(false));
            assert_eq!(core.undo_stack.len(), undo_depth + 1);
            assert_eq!(core.vegetation_edits.cell(cell).1, &[neighbour]);
            let bulldozed = core.vegetation_edits.snapshot_cell(cell);
            assert!(core.undo_action_internal());
            assert_eq!(
                vegetation_api::remove_at(&mut core, Vector2::new(plant.x, plant.z), 0.0, 0),
                1
            );
            assert_eq!(core.vegetation_edits.snapshot_cell(cell), bulldozed);
            assert!(core.undo_action_internal());
            let target = core.resolve_bulldoze_target(plant.x, plant.z).unwrap();
            assert_eq!(
                vegetation_api::remove_at(
                    &mut core,
                    Vector2::new(neighbour.x, neighbour.z),
                    0.0,
                    0
                ),
                1
            );
            let resolved = core
                .resolve_bulldoze_target(target.center.x, target.center.z)
                .unwrap();
            assert_eq!(resolved.id, target.id);
            assert_eq!(core.bulldoze_prepared_target_internal(target), Some(false));
            assert!(core.vegetation_edits.cell(cell).1.is_empty());
        }
    }

    #[test]
    fn bulldoze_coincident_classes_removes_one_and_rejects_stale_target() {
        use crate::simulation::vegetation::edits::{
            AuthoredPlant, VegetationCell, VegetationLayer,
        };
        let mut core = test_core();
        core.vegetation.config.enabled = false;
        core.prepare_bulldoze_target_indices();
        let cell = VegetationCell {
            layer: VegetationLayer::Canopy,
            x: 0,
            z: 0,
        };
        for species in [2, 0] {
            core.vegetation_edits.add(
                cell,
                AuthoredPlant {
                    x: 1.0,
                    z: 1.0,
                    yaw: 0.0,
                    scale: 1.0,
                    species,
                    variant: 0,
                },
            );
        }
        let target = core.resolve_bulldoze_target(1.0, 1.0).unwrap();
        assert_eq!(
            core.bulldoze_prepared_target_internal(target.clone()),
            Some(false)
        );
        assert_eq!(core.vegetation_edits.cell(cell).1.len(), 1);
        assert_eq!(core.bulldoze_prepared_target_internal(target), None);
        assert!(core.undo_action_internal());
        assert_eq!(core.vegetation_edits.cell(cell).1.len(), 2);
    }

    #[test]
    fn bulldoze_generated_vegetation_writes_the_brush_tombstone() {
        use crate::nodes::simulation_node::vegetation_api;
        use crate::simulation::vegetation::edits::{VegetationCell, VegetationLayer};

        let mut core = test_core();
        core.heightmap = TerrainSystem::with_chunking(257, 257, 10.0, 65, 400.0);
        core.prepare_bulldoze_target_indices();
        let (plant, _) = (-16..=16)
            .find_map(|i| vegetation_api::plant_at(&core, Vector2::new(i as f32 * 4.0, 0.0)))
            .expect("generated vegetation on flat ground");
        let plant = plant.plant;
        let pos = Vector2::new(plant.x, plant.z);
        let target = core.resolve_bulldoze_target(pos.x, pos.y).unwrap();
        assert_eq!(target.kind, BulldozeTargetKind::Vegetation);
        assert_eq!(core.bulldoze_prepared_target_internal(target), Some(false));
        let cells = core.vegetation_edits.sorted_cells();
        assert_eq!(cells.len(), 1);
        let cell = cells[0];
        let cell_m = match cell.layer {
            VegetationLayer::Canopy => core.vegetation.canopy_cell_m,
            VegetationLayer::Understory => core.vegetation.understory_cell_m,
        };
        assert_eq!(
            cell,
            VegetationCell {
                layer: cell.layer,
                x: (pos.x / cell_m).floor() as i32,
                z: (pos.y / cell_m).floor() as i32,
            }
        );
        assert!(core.vegetation_edits.cell(cell).0);
        let bulldozed = core.vegetation_edits.snapshot_cell(cell);
        assert!(core.undo_action_internal());
        assert!(!core.vegetation_edits.cell(cell).0);
        assert_eq!(vegetation_api::remove_at(&mut core, pos, 0.0, 0), 1);
        assert_eq!(core.vegetation_edits.snapshot_cell(cell), bulldozed);
    }

    #[test]
    fn border_extension_keeps_the_road_grid_alignment_loadable() {
        let mut core = test_core();
        let n0 = core
            .region_graph
            .add_node(Vector3::new(-10.0, 0.0, 0.0), NodeType::Junction);
        let n1 = core
            .region_graph
            .add_node(Vector3::new(10.0, 0.0, 0.0), NodeType::Junction);
        core.region_graph.add_edge(Edge {
            sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
            start_node: n0,
            end_node: n1,
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
            class: EdgeClass::Standard,
            width: 7.0,
            fwd_lanes: 1,
            bkw_lanes: 1,
            speed_limit: 50.0,
            base_cost: 120.0,
            physical_length: 20.0,
            start_clip: 0.0,
            end_clip: 0.0,
            geometry: vec![Vector3::new(-10.0, 0.0, 0.0), Vector3::new(10.0, 0.0, 0.0)],
            physical_geometry: vec![Vector3::new(-10.0, 0.0, 0.0), Vector3::new(10.0, 0.0, 0.0)],
            deleted: false,
            no_building_spawn: false,
            no_street_lights: false,
            vehicle_frontage_access: VehicleFrontageAccess::BothSides,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            pocket: None,
            sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
            roundabout: None,
        });
        core.region_graph.rebuild_adjacency_list();
        core.zoning
            .mark_cell_lots_for_roads(&core.region_graph, [0]);

        // The border pushes the road's end outward; the saved alignment must describe the
        // extended road, or the save is rejected on load.
        core.set_border_connection_internal(n0 as i32);
        let path = std::env::temp_dir().join(format!(
            "metrum_border_alignment_{}.sqlite",
            std::process::id()
        ));
        // The extension's routing rebuild is pending (D7); the save installs it first.
        core.save_game_settled(path.to_str().unwrap(), None)
            .unwrap();
        let mut loaded = test_core();
        let result = loaded.load_game_internal(path.to_str().unwrap());
        std::fs::remove_file(&path).unwrap();
        result.unwrap();
        assert_eq!(
            loaded.zoning.cells.saved_road_alignments(),
            core.zoning.cells.saved_road_alignments()
        );
    }

    #[test]
    fn terrain_stroke_batching_pushes_one_undo_snapshot_and_finalizes_on_end() {
        let mut core = test_core();
        core.start_terrain_stroke_internal();
        core.sculpt_terrain_stroke_step_internal(Vector2::new(0.0, 0.0), 15.0, 10.0);
        core.sculpt_terrain_stroke_step_internal(Vector2::new(2.0, 1.0), 15.0, 10.0);

        assert_eq!(core.undo_stack.len(), 1);
        assert!(core.terrain_stroke_active);
        assert!(core.terrain_stroke_has_changes);
        assert!(core.terrain_dirty);

        assert!(core.end_terrain_stroke_internal());
        assert!(!core.terrain_stroke_active);
        assert!(!core.terrain_stroke_has_changes);
    }

    #[test]
    fn gameplay_terrain_stroke_batches_undo_and_redo() {
        let mut core = test_core();
        let pos = Vector2::ZERO;
        let before = core.get_height_at_internal(pos);
        let before_samples = core.heightmap.clone_source_dense();
        core.begin_game_terrain_stroke(
            TerrainBrushMode::Raise,
            pos,
            30.0,
            1.0,
            Vector3::ZERO,
            Vector3::ZERO,
        );
        for _ in 0..60 {
            assert_eq!(core.game_terrain_stroke_step(pos, 1.0 / 60.0), 0);
        }
        assert!(!core.terrain_dirty);
        let mut patches = 0;
        assert!(core.visit_game_terrain_visual_patches(|_, _| patches += 1));
        assert!(patches > 0);
        assert!(!core.visit_game_terrain_visual_patches(|_, _| unreachable!()));
        assert!(core.undo_stack.is_empty());
        assert!(core.finish_game_terrain_stroke());
        assert!(core.terrain_dirty);
        assert_eq!(core.undo_stack.len(), 1);
        let after_samples = core.heightmap.clone_source_dense();
        let record = core.undo_stack.back().unwrap();
        assert!(record.terrain.is_none() && record.trans_graph.is_none());
        let raised = core.get_height_at_internal(pos);
        assert!((raised - before - 6.0).abs() < 0.0001);
        assert!(core.undo_action_internal());
        assert_eq!(core.get_height_at_internal(pos).to_bits(), before.to_bits());
        assert!(
            core.heightmap
                .clone_source_dense()
                .iter()
                .zip(&before_samples)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
        assert!(core.redo_terrain_action_internal());
        assert_eq!(core.get_height_at_internal(pos).to_bits(), raised.to_bits());
        assert!(
            core.heightmap
                .clone_source_dense()
                .iter()
                .zip(&after_samples)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
        assert_eq!(core.undo_stack.len(), 1);
    }

    #[test]
    fn gameplay_flatten_uses_the_height_at_press() {
        let mut core = test_core();
        let start = Vector2::ZERO;
        let end = Vector2::new(100.0, 0.0);
        core.sculpt_terrain_internal(start, 55.0, 4.0);
        let target = core.get_height_at_internal(start);
        assert!(target > core.get_height_at_internal(end) + 3.0);
        core.begin_game_terrain_stroke(
            TerrainBrushMode::Flatten,
            start,
            30.0,
            1.0,
            Vector3::ZERO,
            Vector3::ZERO,
        );
        core.game_terrain_stroke_step(end, 1.0 / 60.0);
        for _ in 0..60 {
            core.game_terrain_stroke_step(end, 1.0 / 60.0);
        }
        assert!(core.finish_game_terrain_stroke());
        assert!((core.get_height_at_internal(end) - target).abs() < 0.0001);
    }

    #[test]
    fn gameplay_fast_sweep_leaves_a_continuous_trail() {
        let mut core = test_core();
        let start = Vector2::new(-100.0, 0.0);
        let end = Vector2::new(100.0, 0.0);
        let before = core.get_height_at_internal(start);
        core.begin_game_terrain_stroke(
            TerrainBrushMode::Raise,
            start,
            30.0,
            2.0,
            Vector3::ZERO,
            Vector3::ZERO,
        );
        core.game_terrain_stroke_step(end, 1.0 / 60.0);
        assert!(core.finish_game_terrain_stroke());
        for x in (-100..=100).step_by(10) {
            assert!(core.get_height_at_internal(Vector2::new(x as f32, 0.0)) > before);
        }
    }

    #[test]
    fn gameplay_terrain_applies_substep_pointer_samples_in_order() {
        let mut core = test_core();
        let start = Vector2::new(0.0, 0.0);
        let corner = Vector2::new(50.0, 0.0);
        let end = Vector2::new(50.0, 50.0);
        let witness = Vector2::new(30.0, 0.0);
        let before = core.get_height_at_internal(witness);
        core.begin_game_terrain_stroke(
            TerrainBrushMode::Raise,
            start,
            10.0,
            2.0,
            Vector3::ZERO,
            Vector3::ZERO,
        );
        assert_eq!(core.game_terrain_stroke_step(corner, 1.0 / 480.0), 0);
        assert!(core.visit_game_terrain_visual_patches(|_, _| {}));
        assert!(core.get_height_at_internal(witness) > before);
        assert_eq!(core.game_terrain_stroke_step(end, 1.0 / 480.0), 0);
        assert!(core.visit_game_terrain_visual_patches(|_, _| {}));
        assert!(core.finish_game_terrain_stroke());
    }

    #[test]
    fn gameplay_terrain_rate_matches_across_frame_rates() {
        let run = |rate: usize| {
            let mut core = test_core();
            core.begin_game_terrain_stroke(
                TerrainBrushMode::Raise,
                Vector2::ZERO,
                30.0,
                1.0,
                Vector3::ZERO,
                Vector3::ZERO,
            );
            for frame in 1..=rate {
                let pos = Vector2::new(120.0 * frame as f32 / rate as f32, 0.0);
                core.game_terrain_stroke_step(pos, 1.0 / rate as f64);
            }
            assert!(core.finish_game_terrain_stroke());
            (0..=120)
                .step_by(10)
                .map(|x| core.get_height_at_internal(Vector2::new(x as f32, 0.0)))
                .collect::<Vec<_>>()
        };
        let control = run(60);
        assert_eq!(run(60), control);
        for rate in [30, 120] {
            for (actual, expected) in run(rate).into_iter().zip(&control) {
                assert!((actual - expected).abs() < 0.0001);
            }
        }
    }

    #[test]
    fn gameplay_terrain_keeps_protected_road_samples_and_graph() {
        let mut core = test_core();
        let a = core
            .region_graph
            .add_node(Vector3::new(-50.0, 0.0, 0.0), NodeType::Junction);
        let b = core
            .region_graph
            .add_node(Vector3::new(50.0, 0.0, 0.0), NodeType::Junction);
        add_test_road_edge(&mut core.region_graph, a, b);
        core.region_graph.rebuild_adjacency_list();
        finalize_network_render_for_test(&mut core);
        // The samples on the road's bed are reserved and the ground beside it is free
        // (`TERRAIN-74`): before, the bed's one-sample margin reserved this whole footprint.
        let at = Vector2::ZERO;
        assert_eq!(core.game_terrain_brush_status(at, 10.0, true), 1);

        let at = Vector2::new(0.0, 10.0);
        assert_eq!(core.game_terrain_brush_status(at, 30.0, true), 1);
        let origin = core.terrain_brush_protection.origin;
        let side = core.terrain_brush_protection.side;
        let protected: Vec<_> = core
            .terrain_brush_protection
            .samples
            .iter()
            .enumerate()
            .filter(|&(_, kind)| *kind != 0)
            .map(|(i, _)| {
                let x = (origin[0] + (i % side) as i32) as usize;
                let z = (origin[1] + (i / side) as i32) as usize;
                (x, z, core.heightmap.get_height(x, z).to_bits())
            })
            .collect();
        assert!(!protected.is_empty());
        let positions = [a, b].map(|id| core.region_graph.node(id).pos);
        let edge = core.region_graph.edge(0).clone();
        let bed = core
            .get_world_surface_height_internal(Vector2::ZERO)
            .to_bits();
        let free = Vector2::new(0.0, 30.0);
        let before_free = core.get_height_at_internal(free);
        core.begin_game_terrain_stroke(
            TerrainBrushMode::Raise,
            at,
            30.0,
            1.0,
            Vector3::ZERO,
            Vector3::ZERO,
        );
        assert_eq!(core.game_terrain_stroke_step(at, 0.5), 0);
        assert!(core.finish_game_terrain_stroke());
        assert!(core.get_height_at_internal(free) > before_free);
        for (x, z, before) in protected {
            assert_eq!(core.heightmap.get_height(x, z).to_bits(), before);
        }
        assert_eq!(
            core.get_world_surface_height_internal(Vector2::ZERO)
                .to_bits(),
            bed
        );
        assert_eq!([a, b].map(|id| core.region_graph.node(id).pos), positions);
        assert_eq!(core.region_graph.edge(0).geometry, edge.geometry);
        assert_eq!(
            core.region_graph.edge(0).physical_geometry,
            edge.physical_geometry
        );
        assert_eq!(
            core.region_graph.edge(0).start_clip.to_bits(),
            edge.start_clip.to_bits()
        );
        assert_eq!(
            core.region_graph.edge(0).end_clip.to_bits(),
            edge.end_clip.to_bits()
        );
    }

    // A straight 300 m road along x with a control point every 10 m, its products built.
    fn roads_follow_core() -> SimCore {
        roads_follow_core_with(false)
    }

    // `roads_follow_core` with its one edge a car road or a 2 m walkway (no car lane).
    fn roads_follow_core_with(walkway: bool) -> SimCore {
        let mut core = test_core();
        let a = core
            .region_graph
            .add_node(Vector3::new(-150.0, 0.0, 0.0), NodeType::Junction);
        let b = core
            .region_graph
            .add_node(Vector3::new(150.0, 0.0, 0.0), NodeType::Junction);
        let edge = add_test_road_edge(&mut core.region_graph, a, b);
        let points: Vec<_> = (-15..=15)
            .map(|i| Vector3::new(i as f32 * 10.0, 0.0, 0.0))
            .collect();
        let record = core.region_graph.edge_mut(edge);
        record.geometry.clone_from(&points);
        record.physical_geometry = points;
        if walkway {
            record.primary_type = TransitType::Foot;
            record.allowed_types = TransitFlags::FOOT;
            record.width = 2.0;
            record.fwd_lanes = 0;
            record.bkw_lanes = 0;
            record.sidewalks = crate::simulation::network::graph::SidewalkSides::NONE;
        }
        core.region_graph.rebuild_adjacency_list();
        finalize_network_render_for_test(&mut core);
        core.game_terrain_roads_follow = true;
        core
    }

    fn road_bits(core: &SimCore) -> Vec<u32> {
        let graph = &core.region_graph;
        let edge = graph.edge(0);
        edge.geometry
            .iter()
            .chain(&edge.physical_geometry)
            .chain([&graph.node(0).pos, &graph.node(1).pos])
            .flat_map(|p| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()])
            .collect()
    }

    fn raise_at(core: &mut SimCore, at: Vector2, radius: f32, strength: f32, seconds: f64) -> bool {
        core.begin_game_terrain_stroke(
            TerrainBrushMode::Raise,
            at,
            radius,
            strength,
            Vector3::ZERO,
            Vector3::ZERO,
        );
        core.game_terrain_stroke_step(at, seconds);
        core.finish_game_terrain_stroke()
    }

    #[test]
    fn gameplay_roads_follow_moves_the_road_with_the_ground_and_undo_restores_it() {
        let mut core = roads_follow_core();
        let at = Vector2::ZERO;
        assert_eq!(core.game_terrain_brush_status(at, 30.0, true), 0);
        let before = road_bits(&core);
        let samples = core.heightmap.clone_source_dense();
        let ground = core.get_height_at_internal(at);
        let bed = core.get_world_surface_height_internal(at);
        assert!(raise_at(&mut core, at, 30.0, 1.0, 0.5));
        let rise = core.get_height_at_internal(at) - ground;
        assert!(rise > 1.0);
        let edge = core.region_graph.edge(0);
        let middle = edge.geometry[15];
        assert!((middle.y - rise).abs() < 0.01, "{} vs {rise}", middle.y);
        // The far ends, and the nodes, stand on ground the stroke missed.
        for point in edge.geometry[..3].iter().chain(&edge.geometry[28..]) {
            assert_eq!(point.y.to_bits(), 0.0f32.to_bits());
        }
        assert!(core.get_world_surface_height_internal(at) > bed + 1.0);
        assert_eq!(core.undo_stack.len(), 2);
        let groups: Vec<_> = core.undo_stack.iter().map(|record| record.group).collect();
        assert_eq!(groups[0], groups[1]);
        assert!(core.undo_stack[0].trans_graph.is_some());
        let followed = road_bits(&core);

        assert!(core.undo_action_internal());
        assert_eq!(road_bits(&core), before);
        assert!(
            core.heightmap
                .clone_source_dense()
                .iter()
                .zip(&samples)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
        assert!(core.undo_stack.is_empty());
        assert!(core.redo_terrain_action_internal());
        assert_eq!(road_bits(&core), followed);
        assert_eq!(core.undo_stack.len(), 2);
        assert!(core.undo_action_internal());
        assert_eq!(road_bits(&core), before);
    }

    // "Roads follow" moves only standard roads, so the ground under a bridge's deck and over a
    // tunnel's bed stays protected with it on, as with it off (`TERRAIN-68`): before, a Raise
    // went 6 m through the bridge's bed and a Lower 6 m under the tunnel's, and the stroke stood.
    #[test]
    fn gameplay_roads_follow_keeps_bridge_and_tunnel_ground_protected() {
        use crate::simulation::network::types::EdgeClass;
        for (class, y, mode) in [
            (EdgeClass::Bridge, 6.0, TerrainBrushMode::Raise),
            (EdgeClass::Tunnel, -6.0, TerrainBrushMode::Lower),
        ] {
            let mut core = test_core();
            let a = core
                .region_graph
                .add_node(Vector3::new(-150.0, y, 0.0), NodeType::Junction);
            let b = core
                .region_graph
                .add_node(Vector3::new(150.0, y, 0.0), NodeType::Junction);
            let edge = add_test_road_edge(&mut core.region_graph, a, b);
            core.region_graph.edge_mut(edge).class = class;
            core.region_graph.rebuild_adjacency_list();
            finalize_network_render_for_test(&mut core);
            let at = Vector2::ZERO;
            let held = core.game_terrain_brush_status(at, 10.0, true);
            assert_ne!(held & 1, 0);
            core.game_terrain_roads_follow = true;
            assert_eq!(core.game_terrain_brush_status(at, 10.0, true), held);
            let before = road_bits(&core);
            let samples = core.heightmap.clone_source_dense();
            core.begin_game_terrain_stroke(mode, at, 10.0, 1.0, Vector3::ZERO, Vector3::ZERO);
            assert_eq!(core.game_terrain_stroke_step(at, 0.5), held);
            assert!(!core.finish_game_terrain_stroke(), "nothing to shape");
            assert_eq!(road_bits(&core), before);
            assert!(
                core.heightmap
                    .clone_source_dense()
                    .iter()
                    .zip(&samples)
                    .all(|(a, b)| a.to_bits() == b.to_bits())
            );
        }
    }

    // Roads follow is off by default, and with it on the roads move only at release: the stroke's
    // frames leave the road where it was (`TERRAIN-68`, decision D3).
    #[test]
    fn gameplay_roads_follow_is_off_by_default_and_moves_roads_only_at_release() {
        assert!(!test_core().game_terrain_roads_follow);
        let mut core = roads_follow_core();
        let before = road_bits(&core);
        let at = Vector2::ZERO;
        core.begin_game_terrain_stroke(
            TerrainBrushMode::Raise,
            at,
            30.0,
            1.0,
            Vector3::ZERO,
            Vector3::ZERO,
        );
        for _ in 0..30 {
            assert_eq!(core.game_terrain_stroke_step(at, 1.0 / 60.0), 0);
            assert_eq!(road_bits(&core), before);
        }
        assert!(core.finish_game_terrain_stroke());
        assert_ne!(road_bits(&core), before);
    }

    // A walkway is a standard edge, so with "Roads follow" on it follows the ground as a road
    // does and is held to the same 1:3 limit (walkways merge, analysis recommendation).
    #[test]
    fn gameplay_roads_follow_moves_a_walkway_and_holds_it_to_the_limit() {
        let mut core = roads_follow_core_with(true);
        let walkway = core.region_graph.edge(0);
        assert!(walkway.fwd_lanes == 0 && walkway.bkw_lanes == 0);
        let before = road_bits(&core);
        let at = Vector2::ZERO;
        let ground = core.get_height_at_internal(at);
        assert!(raise_at(&mut core, at, 30.0, 1.0, 0.5));
        let rise = core.get_height_at_internal(at) - ground;
        assert!(rise > 1.0);
        let middle = core.region_graph.edge(0).geometry[15];
        assert!((middle.y - rise).abs() < 0.01, "{} vs {rise}", middle.y);
        assert!(core.undo_action_internal());
        assert_eq!(road_bits(&core), before);

        let mut core = roads_follow_core_with(true);
        raise_at(&mut core, at, 10.0, 2.0, 4.0);
        assert_eq!(
            core.game_terrain_rejection,
            Some("A road or path would be steeper than 1:3")
        );
        assert_eq!(road_bits(&core), before);
        assert!(core.undo_stack.is_empty());
    }

    #[test]
    fn gameplay_roads_follow_undoes_a_stroke_too_steep_for_the_road() {
        let mut core = roads_follow_core();
        let before = road_bits(&core);
        let samples = core.heightmap.clone_source_dense();
        // A 24 m spike 20 m across: no road profile within 1:3 climbs it.
        assert!(raise_at(&mut core, Vector2::ZERO, 10.0, 2.0, 4.0));
        assert_eq!(
            core.game_terrain_rejection,
            Some("A road or path would be steeper than 1:3")
        );
        assert_eq!(road_bits(&core), before);
        assert!(
            core.heightmap
                .clone_source_dense()
                .iter()
                .zip(&samples)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
        assert!(core.undo_stack.is_empty());
    }

    #[test]
    fn gameplay_terrain_strength_scales_with_diameter() {
        for (radius, speed) in [(30.0, 6.0), (100.0, 20.0)] {
            for (mode, sign) in [
                (TerrainBrushMode::Raise, 1.0),
                (TerrainBrushMode::Lower, -1.0),
            ] {
                let mut core = test_core();
                let at = Vector2::ZERO;
                let before = core.get_height_at_internal(at);
                core.begin_game_terrain_stroke(mode, at, radius, 1.0, Vector3::ZERO, Vector3::ZERO);
                core.game_terrain_stroke_step(at, 0.5);
                assert!(core.finish_game_terrain_stroke());
                let runtime = &core.undo_stack.back().unwrap().runtime;
                let Some(crate::nodes::sim::core::SimulationRuntimeSnapshot::TerrainStroke(
                    heights,
                )) = runtime
                else {
                    panic!("gameplay stroke must record a terrain rectangle");
                };
                assert_eq!(
                    heights.sample_bytes(),
                    if radius == 30.0 { 648 } else { 5000 }
                );
                assert!(
                    (core.get_height_at_internal(at) - before - sign * speed * 0.5).abs() < 0.001
                );
            }
        }
    }

    #[test]
    fn gameplay_ramp_and_smooth_reach_the_centre_by_strength_duration() {
        for (strength, seconds) in [(0.0, 2.0), (1.0, 0.7), (2.0, 0.2)] {
            let mut core = test_core();
            core.sculpt_terrain_internal(Vector2::ZERO, 10.0, 10.0);
            let (x, z) = core.heightmap.world_to_grid_coords(0.0, 0.0);
            let mut sum = 0.0;
            for j in (z as usize - 1)..=(z as usize + 1) {
                for i in (x as usize - 1)..=(x as usize + 1) {
                    sum += core.heightmap.get_height(i, j);
                }
            }
            let target = sum / 9.0;
            for mode in [TerrainBrushMode::Smooth, TerrainBrushMode::Ramp] {
                core.begin_game_terrain_stroke(
                    mode,
                    Vector2::ZERO,
                    30.0,
                    strength,
                    Vector3::new(-20.0, 20.0, 0.0),
                    Vector3::new(20.0, 40.0, 0.0),
                );
                core.game_terrain_stroke_step(Vector2::ZERO, seconds);
                assert!(core.finish_game_terrain_stroke());
                let expected = if matches!(mode, TerrainBrushMode::Ramp) {
                    30.0
                } else {
                    target
                };
                assert!((core.get_height_at_internal(Vector2::ZERO) - expected).abs() < 0.001);
            }
        }
    }

    #[test]
    fn terrain_authoring_payload_bounds_include_patch_texture_border() {
        let mut core = test_core();
        let (_, min_z, max_x, max_z) = core
            .heightmap
            .render_patch_world_bounds(0, 0)
            .expect("default test terrain should have patch (0,0)");
        let pos = Vector2::new(max_x - 20.0, (min_z + max_z) * 0.5);
        let neighbor_generation_before = core.terrain_payload_generation_for_patch(1, 0);

        core.start_terrain_stroke_internal();
        core.sculpt_terrain_stroke_step_internal(pos, 1.0, 10.0);

        assert!(core.heightmap.dirty_render_patches().contains(&(0, 0)));
        assert!(
            core.heightmap.dirty_render_patches().contains(&(1, 0)),
            "neighbor patch border ring must be refreshed when nearby samples change"
        );
        assert!(
            core.terrain_payload_generation_for_patch(1, 0) > neighbor_generation_before,
            "neighbor patch payload generation must also advance"
        );
    }

    #[test]
    fn toggling_a_crossing_moves_its_mouth_and_lanes_follow_the_node_piece() {
        use crate::simulation::network::roadbed::{ArmKey, EdgeEnd};
        let mut core = test_core();
        core.treasury.balance = 10_000.0;
        for points in [
            vec![
                Vector3::new(-100.0, 0.0, 0.0),
                Vector3::new(100.0, 0.0, 0.0),
            ],
            vec![Vector3::ZERO, Vector3::new(0.0, 0.0, 100.0)],
        ] {
            assert!(core.add_road_internal(points, 1, 1).committed);
        }
        core.precompute_road_mesh_data();
        let graph = &core.region_graph;
        let live = |node: u32| {
            graph
                .node_adjacency(node)
                .iter()
                .copied()
                .filter(|&edge| !graph.edge(edge).deleted)
                .collect::<Vec<_>>()
        };
        let node = (0..graph.node_count() as u32)
            .find(|&node| graph.get_valid_node(node) == node && live(node).len() == 3)
            .expect("T junction");
        let edge = live(node)[0];
        let key = ArmKey {
            edge,
            end: if graph.get_valid_node(graph.edge(edge).start_node) == node {
                EdgeEnd::Start
            } else {
                EdgeEnd::End
            },
        };
        let clip = |core: &SimCore| {
            let arm = core.region_graph.edge(edge);
            match key.end {
                EdgeEnd::Start => arm.start_clip,
                EdgeEnd::End => arm.end_clip,
            }
        };
        // Lanes publish exactly the node piece's crossings, and only those.
        let agree = |core: &SimCore| {
            let piece = core.transit_network.roadbed.node_piece(node).unwrap();
            let lanes = &core.transit_network.lane_system;
            let mut marked: Vec<_> = lanes.node_lanes[&(node as usize)]
                .iter()
                .filter_map(|&lane| lanes.crosswalk_marking(lane))
                .map(|marking| {
                    let mut kerbs =
                        [marking.start, marking.end].map(|p| p.to_array().map(f32::to_bits));
                    kerbs.sort_unstable();
                    (marking.edge_id, kerbs)
                })
                .collect();
            marked.sort_unstable();
            let mut built: Vec<_> = piece
                .layout()
                .arms
                .iter()
                .filter_map(|arm| {
                    let mut kerbs = piece
                        .crosswalk_kerbs(arm.key)?
                        .map(|p| p.to_array().map(f32::to_bits));
                    kerbs.sort_unstable();
                    Some((arm.key.edge, kerbs))
                })
                .collect();
            built.sort_unstable();
            assert_eq!(marked, built);
            piece.crosswalk_kerbs(key).is_some()
        };
        assert!(core.transit_network.roadbed.failed_nodes().is_empty());
        assert!(agree(&core));
        let crossed = clip(&core);

        core.set_crosswalk_override_internal(node, edge as i32, false);
        core.precompute_road_mesh_data();
        assert!(core.transit_network.roadbed.failed_nodes().is_empty());
        assert!(!agree(&core));
        assert!(
            (crossed - clip(&core) - 3.0).abs() < 1e-4,
            "the mouth moves in 3 m"
        );

        core.set_crosswalk_override_internal(node, edge as i32, true);
        core.precompute_road_mesh_data();
        assert!(core.transit_network.roadbed.failed_nodes().is_empty());
        assert!(agree(&core));
        assert!((clip(&core) - crossed).abs() < 1e-4);
    }

    fn finalize_network_render_for_test(core: &mut SimCore) {
        core.region_graph.rebuild_intersection_clips();
        core.transit_network
            .lane_system
            .rebuild(&mut core.region_graph);
        core.transit_network
            .rebuild_cch_and_check(&core.region_graph);
        core.rebuild_network_surface_terrain_internal();
        core.precompute_road_mesh_data();
    }

    // `TERRAIN-07-E`: the commit stages its graded tiles, and its undo record keeps the ones it
    // replaced, before lanes publish.
    #[test]
    fn accepted_road_has_its_graded_tiles_before_publication() {
        let mut core = test_core();
        core.benchmark_mode = false;
        core.transit_network.begin_road_edit();
        core.transit_network.bulk_load = true;
        assert!(
            core.add_road_internal(
                vec![Vector3::new(-40.0, 0.0, 0.0), Vector3::new(40.0, 0.0, 0.0)],
                1,
                1,
            )
            .committed
        );
        core.transit_network.bulk_load = false;
        core.region_graph.rebuild_intersection_clips();
        assert!(
            core.validate_staged_road_render(),
            "{}",
            core.last_road_timing
        );
        let tiles = core.last_graded_tiles.as_ref().expect("the tiles bake");
        assert!(!tiles.is_empty() && tiles.tiles().iter().all(|held| held.payload.graded));
        assert_eq!(core.undo_stack.len(), 1);
        assert!(core.undo_stack[0].graded.is_some());
        assert!(!core.transit_network.road_edit_is_staged());
        assert!(
            core.transit_network.lane_system.lanes.is_empty(),
            "render validation precedes lane publication"
        );
    }

    // Since `TERRAIN-07-E` no terrain failure refuses a road: a field reserved under the new
    // road after its topology mutation is the refusal.
    #[test]
    fn rejected_commit_restores_split_dependents_and_preserves_undo_history() {
        use crate::simulation::buildings::allocator::EdgeOccupancy;
        let mut core = test_core();
        core.benchmark_mode = false;
        core.treasury.balance = 10_000.0;
        assert!(
            core.add_road_internal(
                vec![
                    Vector3::new(-100.0, 0.0, 0.0),
                    Vector3::new(100.0, 0.0, 0.0)
                ],
                1,
                1
            )
            .committed
        );
        finalize_network_render_for_test(&mut core);
        let original_edge = core.region_graph.edge(0).clone();
        // The book's curbs and loops (`PARCEL-12` round p12-P1-5, where the road's one cell
        // frame record stood).
        let book_land = |core: &mut SimCore| {
            core.adopt_pending_cell_lots();
            core.finalize_network_render_products();
            core.adopt_pending_cell_lots();
            core.parcels.store().state()
        };
        let original_land = book_land(&mut core);
        let mut building = test_building("test", 70.0, 0.0);
        building.edge_idx = 0;
        building.cell_x = 20;
        building.frontage_t = 0.85;
        core.allocator.buildings.push(building);
        let original_building = core.allocator.buildings[0].clone();
        core.allocator.edge_occupancy.insert(
            0,
            EdgeOccupancy {
                cells_long: 32,
                left: vec![false; 32],
                right: vec![true; 32],
            },
        );
        for _ in 1..30 {
            core.push_network_undo_for_polyline(&[], 0.0);
        }
        let lane_count = core.transit_network.lane_system.lanes.len();
        core.transit_network.begin_road_edit();
        core.transit_network.bulk_load = true;
        assert!(
            core.add_road_internal(
                vec![Vector3::new(0.0, 0.0, -80.0), Vector3::new(0.0, 0.0, 0.0)],
                1,
                1
            )
            .committed
        );
        assert_eq!(core.undo_stack.len(), 31);
        assert_ne!(core.allocator.buildings[0].edge_idx, 0);
        core.transit_network.bulk_load = false;
        core.region_graph.rebuild_intersection_clips();
        core.allocator.field_clearance_mut().set(
            0,
            &[
                Vector2::new(-0.5, -40.5),
                Vector2::new(0.5, -40.5),
                Vector2::new(0.5, -39.5),
                Vector2::new(-0.5, -39.5),
            ],
        );
        assert!(!core.validate_staged_road_render());
        assert!(core.last_road_timing.contains("field_overlap"));
        assert_eq!(core.undo_stack.len(), 30);
        assert_eq!(core.region_graph.edge_count(), 1);
        assert_eq!(book_land(&mut core), original_land);
        assert_eq!(
            core.region_graph.edge(0).physical_geometry,
            original_edge.physical_geometry
        );
        let restored = &core.allocator.buildings[0];
        assert_eq!(restored.edge_idx, original_building.edge_idx);
        assert_eq!(restored.cell_x, original_building.cell_x);
        assert_eq!(restored.frontage_t, original_building.frontage_t);
        assert_eq!(core.allocator.edge_occupancy.len(), 1);
        assert_eq!(core.allocator.edge_occupancy[&0].cells_long, 32);
        assert_eq!(core.allocator.edge_occupancy[&0].right, vec![true; 32]);
        assert_eq!(core.transit_network.lane_system.lanes.len(), lane_count);
        assert_eq!(core.treasury.balance, 10_000.0);
        assert_eq!(core.treasury.lifetime_build_cost, 0.0);
        assert!(!core.transit_network.road_edit_is_staged());
    }

    #[test]
    fn undoing_fourth_junction_mouth_restores_exact_pre_edit_surface_topology() {
        let mut core = test_core();
        let center = core
            .region_graph
            .add_node(Vector3::new(0.0, 0.0, 0.0), NodeType::Junction);
        for endpoint in [
            Vector3::new(-36.0, 0.0, 0.0),
            Vector3::new(36.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 36.0),
        ] {
            let endpoint = core.region_graph.add_node(endpoint, NodeType::Junction);
            add_test_road_edge(&mut core.region_graph, center, endpoint);
        }
        core.region_graph.rebuild_adjacency_list();
        finalize_network_render_for_test(&mut core);
        let mesh_vertices = |core: &SimCore| {
            let layer = |vertices: fn(&NetworkMeshData) -> &Vec<Vector3>| {
                core.cached_road_mesh_chunks
                    .values()
                    .flat_map(|mesh| vertices(mesh).iter().copied())
                    .collect::<Vec<_>>()
            };
            [
                layer(|mesh| &mesh.skirt_vertices),
                layer(|mesh| &mesh.curb_vertices),
                layer(|mesh| &mesh.raised_step_vertices),
                layer(|mesh| &mesh.sidewalk_vertices),
                layer(|mesh| &mesh.road_vertices),
                layer(|mesh| &mesh.marking_vertices),
                layer(|mesh| &mesh.concrete_vertices),
                layer(|mesh| &mesh.lining_vertices),
                layer(|mesh| &mesh.median_grass_vertices),
            ]
        };
        let occupied_chunks = |core: &SimCore| {
            core.transit_network
                .roadbed
                .occupied_chunks()
                .collect::<Vec<_>>()
        };
        let baseline_mesh_vertices = mesh_vertices(&core);
        let baseline_chunks = occupied_chunks(&core);
        assert!(
            !baseline_chunks.is_empty(),
            "the three-mouth JunctionN must publish pieces"
        );

        core.benchmark_mode = false;
        let appended_node = core.region_graph.node_count() as u32;
        let appended_edge = core.region_graph.edge_count();
        core.add_road_internal(
            vec![Vector3::new(0.0, 0.0, -36.0), Vector3::new(0.0, 0.0, 0.0)],
            1,
            1,
        );
        finalize_network_render_for_test(&mut core);
        assert_eq!(core.region_graph.node_count(), appended_node as usize + 1);
        assert_eq!(core.region_graph.edge_count(), 4);

        assert!(core.undo_action_internal());
        assert_eq!(core.region_graph.edge_count(), 3);
        core.rebuild_network_surface_terrain_internal();
        core.precompute_road_mesh_data();
        let roadbed = &core.transit_network.roadbed;
        assert!(roadbed.is_current());
        assert!(
            roadbed.sections(appended_edge).is_none()
                && roadbed
                    .pieces_in_bounds([f64::MIN, f64::MIN, f64::MAX, f64::MAX])
                    .all(|(piece, _)| {
                        piece != PieceId::Span(appended_edge)
                            && piece != PieceId::Node(appended_node)
                    }),
            "appended post-edit pieces must be removed"
        );
        assert_eq!(occupied_chunks(&core), baseline_chunks);
        assert_eq!(
            mesh_vertices(&core),
            baseline_mesh_vertices,
            "the final rendered mesh must contain exactly the baseline three-mouth geometry"
        );
    }

    #[test]
    fn network_undo_falls_back_to_owner_recompile_when_surface_capture_is_dirty() {
        let mut core = test_core();
        let start = core
            .region_graph
            .add_node(Vector3::new(-24.0, 0.0, 0.0), NodeType::Junction);
        let end = core
            .region_graph
            .add_node(Vector3::new(24.0, 0.0, 0.0), NodeType::Junction);
        let edge_idx = add_test_road_edge(&mut core.region_graph, start, end);
        core.region_graph.rebuild_adjacency_list();
        finalize_network_render_for_test(&mut core);
        let before = core
            .transit_network
            .roadbed
            .sections(edge_idx)
            .unwrap()
            .to_vec();

        core.transit_network.roadbed.mark_edge_dirty(edge_idx);
        core.push_network_undo_for_local_topology(
            HashSet::from([edge_idx]),
            HashSet::from([start]),
        );

        core.region_graph
            .move_node(start, Vector3::new(-30.0, 0.0, 0.0));
        assert!(core.undo_action_internal());
        assert_eq!(
            core.region_graph.node(start).pos,
            Vector3::new(-24.0, 0.0, 0.0)
        );
        // The undo recompiles the owners itself, so its lanes stand on them before its doors
        // and lists are derived (`PARK-16`).
        assert!(
            core.transit_network.roadbed.is_current(),
            "undo must run the bounded owner recompile"
        );
        assert_eq!(
            core.transit_network.roadbed.sections(edge_idx),
            Some(before.as_slice()),
            "the owner recompile restores the span"
        );
    }

    #[test]
    fn finished_terrain_edit_publishes_matching_road_mesh_generation() {
        let mut core = test_core();
        let outcome = core.add_road_internal(
            vec![Vector3::new(-40.0, 0.0, 0.0), Vector3::new(40.0, 0.0, 0.0)],
            1,
            1,
        );
        assert!(outcome.committed);
        finalize_network_render_for_test(&mut core);
        assert!(core.acknowledge_network_render_generation(core.road_tool_surface_generation));
        let baseline_generation = core.cached_road_mesh_generation;

        core.sculpt_terrain_internal(Vector2::ZERO, 12.0, 1.0);

        assert!(core.road_tool_surface_generation > baseline_generation);
        assert_eq!(
            core.cached_road_mesh_generation, core.road_tool_surface_generation,
            "terrain finalization must publish the road delta before its immediate snapshot"
        );
        assert!(!core.pending_road_mesh_chunks.is_empty());
        assert!(!core.published_road_mesh_chunks.is_empty());
    }
}
