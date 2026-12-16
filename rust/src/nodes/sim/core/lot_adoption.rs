// SPDX-License-Identifier: GPL-3.0-or-later

//! A commit's cell lots, planned off the commit and adopted the next frame (`ROAD-68-G` part 7,
//! `docs/roads.md` question 33 (c)), as D7 adopts the routing rebuild.
//!
//! A commit whose edit queued lot regions takes them at its entrance stage and publishes its
//! road without planning them. After the publication it starts a pure job on the background
//! pool that plans the regions in order on the road tool view's copy of the cell store, the
//! parcel store as the commit left it (shared copy-on-write), the view's graph and roadbed and
//! snapshots of the fields and explicit cell sites: the inputs the commit's own plan read. The
//! attachment repair and entrance rebuild that followed the plan wait with it.
//!
//! The first frame after the commit adopts the plan, waiting for it outside the pools if it is
//! late; that frame is the routing hold's, which advances nothing (D7). Every editor path that
//! reads or writes the lots, parcels or building attachments before that frame adopts the plan
//! first ([`SimCore::adopt_pending_cell_lots`]); a load or new world drops it once it replaces
//! the world (a refused one keeps it). So the adopted zoning,
//! attachments and entrances equal what planning at the commit would have left, bitwise, and
//! nothing simulated ever reads the state between. Readers that only show the lots (the render
//! snapshot, the cell overlay) show them one frame later.
//!
//! The parcel book's job (`PARCEL-06` round W1, `docs/parcels.md` section 19.3) is adopted at the
//! same points: [`SimCore::adopt_pending_cell_lots`] takes it back first, before it looks for a
//! lot plan, so every caller of it adopts the book too and no call site is added.

use std::collections::HashSet;
use std::sync::Arc;

use super::road_tool_context::RoadToolPublication;
use super::state::SimCore;
use crate::nodes::sim::zoning::footprint_blocked;
use crate::simulation::core::pure_job::{JobCompletion, JobStart, PureJob};
use crate::simulation::parcels::book::BookAdoption;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::zoning::cells::{CellBounds, CellStore, SharedMaps};
use crate::simulation::zoning::{CellLotGeneration, PlannedCellLots};

/// A commit's deferred cell-lot plan, running or finished, with what the commit left to do
/// after it.
pub(crate) struct PendingCellLots {
    job: PureJob<PlannedCellLots>,
    // The commit's dirty edges, for its attachment repair and entrance rebuild.
    dirty: HashSet<usize>,
    // Debug builds check at adoption that nothing wrote the parcel or cell store since the
    // plan read them: the store's identity (a write copies it) and the cell revision.
    #[cfg(debug_assertions)]
    guard: (usize, u64),
}

/// What the road tool view of the commit gives a deferred plan to read.
pub(crate) struct CommitCellLotInputs<'a> {
    /// The graph the commit published.
    pub(crate) graph: &'a Arc<RegionGraph>,
    /// The published view's roadbed and cell copy, when the commit published one.
    pub(crate) view: Option<(&'a Arc<RoadbedSystem>, &'a CellStore<SharedMaps>)>,
}

/// Test switches of the deferral (`ROAD-68-G` part 7).
#[cfg(test)]
#[derive(Default)]
pub(crate) struct CellLotTestHooks {
    /// Plan the lots in the commit, as before the deferral: the reference the deferred lots
    /// must equal.
    pub(crate) in_commit: bool,
    /// Every deferred plan's job sleeps this long first, so the edit after a commit finds it
    /// running.
    pub(crate) job_delay: Option<std::time::Duration>,
}

/// What the adoption timed, for the frame report.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CellLotAdoption {
    /// Whether a plan was adopted.
    pub(crate) adopted: bool,
    /// Installing the plan, reattaching, the repair and the entrance rebuild, in ms.
    pub(crate) install_ms: f64,
    /// Of `install_ms`: the plan's cell entries and parcel calls (`ROAD-68-G` part 8).
    pub(crate) plan_install_ms: f64,
    /// Of `install_ms`: reattaching the lots' occupants.
    pub(crate) reattach_ms: f64,
    /// Of `install_ms`: the commit's attachment repair and entrance rebuild.
    pub(crate) repair_ms: f64,
    /// Publishing the road tool's view of the adopted lots, in ms.
    pub(crate) publish_ms: f64,
    /// The parcel book's adoption, which comes first.
    pub(crate) parcels: BookAdoption,
}

impl SimCore {
    /// The lot regions a commit's edit queued, taken at its entrance stage for a deferred plan,
    /// with the site queries prepared as the plan reads them; empty while a road edit is
    /// staged or nothing is queued, when the commit's entrances are rebuilt at once.
    /// `O(regions)` plus the site index repair the commit's own plan would have made.
    pub(super) fn take_commit_cell_lot_regions(&mut self) -> Vec<CellBounds> {
        #[cfg(test)]
        if self.cell_lot_hooks.in_commit {
            return Vec::new();
        }
        if self.transit_network.road_edit_is_staged() || !self.zoning.has_dirty_cell_lots() {
            return Vec::new();
        }
        let regions = self.zoning.take_dirty_cell_lot_regions();
        if !regions.is_empty() {
            self.prepare_cell_site_queries();
        }
        regions
    }

    /// Starts the deferred plan of `regions` after the commit's publication, on the inputs the
    /// commit left (module documentation), and the commit's routing rebuild (`routing`) when
    /// the plan ends (`ROAD-68-G` part 8). Without a published view it copies the cell store
    /// and shares the live roadbed. `O(regions + explicit sites)` with a view.
    pub(super) fn spawn_commit_cell_lots(
        &mut self,
        regions: Vec<CellBounds>,
        dirty: HashSet<usize>,
        inputs: CommitCellLotInputs<'_>,
        routing: JobStart,
    ) {
        let (roadbed, cells) = match inputs.view {
            Some((roadbed, cells)) => (Arc::clone(roadbed), cells.clone()),
            None => (
                Arc::new(self.transit_network.roadbed.snapshot()),
                CellStore::copy_of(&self.zoning.cells),
            ),
        };
        let graph = Arc::clone(inputs.graph);
        let fields = Arc::clone(&self.allocator.field_clearance);
        let extraction = Arc::clone(&self.allocator.extraction_clearance);
        let sites = self.allocator.explicit_site_snapshot();
        let sizes = self.cached_cell_lot_sizes().to_vec();
        let cell_m = self.config.zone_cell_m;
        #[cfg(debug_assertions)]
        let guard = (self.zoning.parcels.identity(), self.zoning.cells.revision());
        let deferred = self.zoning.defer_cell_lots(cells, regions, sizes);
        #[cfg(test)]
        let delay = self.cell_lot_hooks.job_delay;
        let job = PureJob::spawn(move || {
            #[cfg(test)]
            if let Some(delay) = delay {
                std::thread::sleep(delay);
            }
            let planned = deferred.plan(&graph, |corners| {
                footprint_blocked(&fields, &extraction, &sites, &roadbed, cell_m, corners)
            });
            routing.start();
            planned
        });
        self.pending_cell_lots = Some(PendingCellLots {
            job,
            dirty,
            #[cfg(debug_assertions)]
            guard,
        });
    }

    /// Adopts a pending deferred lot plan: installs it, reattaches the lots' occupants, runs the
    /// commit's attachment repair and entrance rebuild, and publishes the road tool's view of
    /// the lots, which the caller hands to the road tool. Waits for a late plan: call it outside
    /// the extension's pools, or after [`Self::cell_lot_completion`] finished it. O(1) without
    /// a pending plan; otherwise the plan's install and the commit's repair.
    pub(crate) fn adopt_pending_cell_lots(&mut self) -> CellLotAdoption {
        // The parcel book first, before the early return: every reader and writer of the book
        // calls this (`docs/parcels.md` section 19.2, the rule of access).
        let parcels = self.adopt_parcel_book();
        let Some(pending) = self.pending_cell_lots.take() else {
            // A road edit's taken buildings, as it has left the city so far (`PARCEL-10`).
            self.seal_road_take();
            return CellLotAdoption {
                parcels,
                ..CellLotAdoption::default()
            };
        };
        let start = std::time::Instant::now();
        let planned = pending.job.take();
        #[cfg(debug_assertions)]
        assert_eq!(
            pending.guard,
            (self.zoning.parcels.identity(), self.zoning.cells.revision()),
            "nothing writes the parcels or cells before a deferred lot plan is adopted"
        );
        // The entrance cache's state before the plan, as the commit read it.
        let cache_current = self.entrance_cache_current();
        let lap = std::time::Instant::now();
        let mut lots = self.zoning.adopt_planned_cell_lots(planned);
        let plan_install_ms = lap.elapsed().as_secs_f64() * 1000.0;
        let lap = std::time::Instant::now();
        self.attach_regenerated_cell_lots(&mut lots);
        let reattach_ms = lap.elapsed().as_secs_f64() * 1000.0;
        let lap = std::time::Instant::now();
        crate::thread_pools::install(|| {
            self.repair_commit_entrances(&pending.dirty, cache_current, &lots, &[])
        });
        let repair_ms = lap.elapsed().as_secs_f64() * 1000.0;
        let install_ms = start.elapsed().as_secs_f64() * 1000.0;
        // The commit's deferred plan, its last step, is inside its taken buildings' seal
        // (`PARCEL-10`).
        self.seal_road_take();
        let start = std::time::Instant::now();
        self.adopted_road_tool_view = self.publish_road_tool_view();
        CellLotAdoption {
            adopted: true,
            install_ms,
            plan_install_ms,
            reattach_ms,
            repair_ms,
            publish_ms: start.elapsed().as_secs_f64() * 1000.0,
            parcels,
        }
    }

    /// Takes the parcel book's contents back from a road commit's job, waiting for a late one
    /// (outside the extension's pools, or after [`Self::parcel_book_completion`] finished it),
    /// and applies the edits noted while the job held them. `O(1)` without a job or such edits.
    pub(crate) fn adopt_parcel_book(&mut self) -> BookAdoption {
        let adoption = (self.parcels).adopt(&self.region_graph, &self.transit_network.roadbed);
        // The buildings' land changed since the last adoption (`docs/parcels.md` section 19.5,
        // round G1b): `O(1)` with nothing noted.
        (self.allocator).tell_book(&mut self.parcels, self.zoning.config.zone_cell_m);
        // The yards beside ground changed while a job held the book (round YD2): `O(1)` with
        // none held.
        self.publish_held_yards();
        // The borders of generated plots whose frontage a road edit moved are laid again
        // (`docs/parcels.md` section 21.3, step 8, round P13k): `O(1)` with no block changed.
        crate::nodes::simulation_node::vegetation_api::follow_frontage(self);
        // The zoned land a road edit's or a building's re-cut changed (`docs/parcels.md` 20.8).
        self.tell_vegetation_of_zoned_land();
        adoption
    }

    /// The parcel book's running job's completion, so a caller can finish it outside the
    /// extension's pools (and the sim thread without the core lock) before adopting it. O(1).
    pub(crate) fn parcel_book_completion(&self) -> Option<JobCompletion> {
        self.parcels.completion()
    }

    /// The pending plan's completion, so a caller can finish it outside the extension's pools
    /// (and the sim thread without the core lock) before adopting it. O(1).
    pub(crate) fn cell_lot_completion(&self) -> Option<JobCompletion> {
        self.pending_cell_lots
            .as_ref()
            .map(|pending| pending.job.completion())
    }

    /// Whether a commit's lot plan waits to be adopted.
    pub(crate) fn cell_lots_pending(&self) -> bool {
        self.pending_cell_lots.is_some()
    }

    /// The road tool view an adoption published, for the caller to hand to the road tool.
    pub(crate) fn take_adopted_road_tool_view(&mut self) -> Option<RoadToolPublication> {
        self.adopted_road_tool_view.take()
    }

    // Whether the entrance cache covers every building and nothing marked it dirty.
    pub(in crate::nodes::sim) fn entrance_cache_current(&self) -> bool {
        let allocator = &self.allocator;
        !allocator.entrances_dirty && allocator.entrances.len() == allocator.buildings.len()
    }

    // The commit's attachment repair and entrance update after its lot plan (`ROAD-68-G`): of
    // the buildings the repair visits, the lots the plan reattached and the buildings fronting
    // the lane rebuild closure of `dirty`, whose geometry and lanes changed, only these
    // entrances are derived again. The repair's pass also finds the fronting buildings: a
    // building the repair moves is among its visits, so testing the attachment before the
    // repair finds the same set. A cache already stale before the plan (`cache_current`)
    // rebuilds whole. A parallel test of the buildings in the 512 m chunks the edit reaches
    // plus the local work: `O(local)`, independent of the city's size, except while the
    // building chunk index is stale, when the test is the whole city's `O(B / P)`. An undo's
    // `fronting` adds the buildings of edges that no longer exist, which no live edge reaches.
    // [`Self::repair_entrances_near`] with the removal of the buildings left on removed roads
    // between its two halves.
    pub(in crate::nodes::sim) fn repair_commit_entrances(
        &mut self,
        dirty: &HashSet<usize>,
        cache_current: bool,
        lots: &CellLotGeneration,
        fronting: &[usize],
    ) {
        // A commit always derives its listed entrances, an empty list included, as it did.
        let Some(changed) = self.repair_attachments_near(dirty, lots, fronting) else {
            self.update_entrances_after_repair(Vec::new(), cache_current, lots, true);
            return;
        };
        // The visited buildings hold every one of an edge the edit removed (the closure holds
        // the edit's edges), with an undo's `fronting` those of edges it took away; those the
        // repair left on it go now (`SAVE-07`), and their removal rebuilt every entrance.
        let removed = if fronting.is_empty() {
            self.remove_buildings_of_removed_roads(Some(&changed), false)
        } else {
            let mut candidates = changed.clone();
            candidates.extend_from_slice(fronting);
            candidates.sort_unstable();
            candidates.dedup();
            self.remove_buildings_of_removed_roads(Some(&candidates), false)
        };
        if removed {
            #[cfg(test)]
            self.check_attachments_after_repair();
            return;
        }
        self.update_entrances_after_repair(changed, cache_current, lots, true);
    }

    // The entrance repair after an edit that changed the edge records `dirty` (a removed edge
    // keeps its record) and named the buildings `fronting` (`PARCEL-65`, `docs/parcels.md`
    // section 18.2): the attachment repair and the rederive of the buildings on built parcels
    // on the candidates alone (`repair_attachments_near`), then the entrances of the buildings
    // they changed and the lots the plan reattached, or the whole cache when it was not
    // current before the edit (`cache_current`). With no edge, no named building and no
    // reattached lot it only rebuilds a cache that is not current. Removes nothing.
    // `O(|K| x box cells x log n + k)` for the rederive's candidates and `O(candidates / P)`
    // for the repair's test (the city's `O(B / P)` while the chunk index is stale and edges are
    // named), then `k` derivations, against the whole pass's `O(B)`.
    pub(in crate::nodes::sim) fn repair_entrances_near(
        &mut self,
        dirty: &HashSet<usize>,
        cache_current: bool,
        lots: &CellLotGeneration,
        fronting: &[usize],
    ) {
        let changed = self.repair_attachments_near(dirty, lots, fronting);
        let any = changed.is_some();
        self.update_entrances_after_repair(changed.unwrap_or_default(), cache_current, lots, any);
    }

    // `rebuild_building_entrances_for_commit` without the removal step, for the in-place edits
    // and the publication (`PARCEL-65`): the cache state, the lot refresh and
    // [`Self::repair_entrances_near`] for the edit's changed edge records `edges` and its named
    // buildings `fronting`.
    pub(in crate::nodes::sim) fn repair_entrances_after_edit(
        &mut self,
        edges: &HashSet<usize>,
        fronting: &[usize],
    ) {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        crate::thread_pools::install(|| {
            let cache_current = self.entrance_cache_current();
            let lots = self.prepare_cell_lots_internal();
            self.repair_entrances_near(edges, cache_current, &lots, fronting);
        });
    }

    // The attachment half of the repair: the closure of `dirty`, the repair of the buildings
    // the edit can reach and the rederive of the buildings on built parcels among the
    // candidates (`PARCEL-65`: those near the closure by the book, those the repair admits,
    // `fronting`). The buildings the repair admitted and those the rederive changed, ascending
    // and distinct; `None` when there was nothing to repair (no edge, nothing named).
    fn repair_attachments_near(
        &mut self,
        dirty: &HashSet<usize>,
        lots: &CellLotGeneration,
        fronting: &[usize],
    ) -> Option<Vec<usize>> {
        let closure =
            crate::simulation::network::lanes::LaneSystem::incremental_rebuild_edge_closure(
                &self.region_graph,
                dirty,
            );
        let parcels = &self.zoning.parcels;
        let len = self.allocator.buildings.len();
        let named = lots
            .reattached
            .iter()
            .filter_map(|&parcel| parcels.get(parcel)?.occupied_building())
            .chain(fronting.iter().copied());
        // The repair tests the buildings the edit can reach (`ROAD-68-G` part 9); with no edge,
        // the named ones alone, without the chunk index.
        let mut changed = if closure.is_empty() {
            let mut named: Vec<usize> = named.filter(|&index| index < len).collect();
            if named.is_empty() {
                return None;
            }
            named.sort_unstable();
            named.dedup();
            self.allocator
                .repair_named_road_attachments(&self.region_graph, &mut self.zoning, &named)
        } else {
            let candidates = self.allocator.attachment_repair_candidates(
                &self.region_graph,
                &closure,
                named,
                self.config.zone_cell_m,
            );
            self.allocator.repair_road_attachments_that_may_act(
                &self.region_graph,
                &mut self.zoning,
                candidates.as_deref(),
                |building| building.fronts_any(&closure),
            )
        };
        // The buildings on built parcels among them take the road their rectangle projects
        // onto (`docs/parcels.md` section 18.2, rebuild path 2, `PARCEL-10`): those the edit
        // can reach (`PARCEL-65`).
        let mut on_parcels = self.allocator.parcel_attachment_candidates(
            &self.parcels,
            &self.region_graph,
            &closure,
        );
        on_parcels.extend_from_slice(&changed);
        on_parcels.extend(fronting.iter().copied().filter(|&index| index < len));
        on_parcels.sort_unstable();
        on_parcels.dedup();
        let rederived = self.allocator.rederive_parcel_attachments(
            &self.parcels,
            &self.region_graph,
            Some(&on_parcels),
            self.config.zone_cell_m,
        );
        if !rederived.is_empty() {
            changed.extend(rederived);
            changed.sort_unstable();
            changed.dedup();
        }
        Some(changed)
    }

    // The entrance half of the repair: the whole cache when it was not current before the
    // edit, else the entrances of `changed` and the lots the plan reattached; with nothing
    // repaired (`repaired` false) a current cache stays. Test builds then check the repair.
    fn update_entrances_after_repair(
        &mut self,
        mut changed: Vec<usize>,
        cache_current: bool,
        lots: &CellLotGeneration,
        repaired: bool,
    ) {
        let lanes = &self.transit_network.lane_system;
        if !cache_current {
            self.allocator
                .rebuild_entrance_cache(&self.region_graph, lanes);
        } else if repaired || !lots.reattached.is_empty() {
            let buildings = &self.allocator.buildings;
            changed.extend(lots.reattached.iter().filter_map(|&parcel| {
                let index = self.zoning.parcels.get(parcel)?.occupied_building()?;
                (index < buildings.len()).then_some(index)
            }));
            changed.sort_unstable();
            changed.dedup();
            self.allocator
                .rebuild_entrances_of(&changed, &self.region_graph, lanes);
        }
        #[cfg(test)]
        self.check_attachments_after_repair();
    }

    // Test builds, at the end of every entrance repair on candidates (`PARCEL-65`, the claim of
    // `docs/parcels.md` section 18.2): deriving every building on a built parcel again changes
    // none, and every cached entrance equals its derivation. Not in timing runs.
    #[cfg(test)]
    fn check_attachments_after_repair(&mut self) {
        if !crate::debug::work::city_checks() {
            return;
        }
        let again = self.allocator.rederive_parcel_attachments(
            &self.parcels,
            &self.region_graph,
            None,
            self.config.zone_cell_m,
        );
        assert!(
            again.is_empty(),
            "the repair on candidates left these buildings off their derivation: {again:?}"
        );
        self.allocator
            .assert_entrances_derived(&self.region_graph, &self.transit_network.lane_system);
    }
}

#[cfg(test)]
mod tests;
