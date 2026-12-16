// SPDX-License-Identifier: GPL-3.0-or-later

//! The parcel book's adoption and the entrance repair after a road edit (`PARCEL-06` round W1,
//! `docs/parcels.md` section 19.3).
//!
//! A road commit's job holds the parcel book; [`SimCore::adopt_pending_cell_lots`] takes it back
//! and seals the edit's road take, at every point where an editor path reads or writes the
//! parcels or building attachments. A commit's deferred cell-lot plan (`ROAD-68-G` part 7) was
//! adopted at the same points until `PARCEL-12` round Z1h took the cells' lot plan away; the
//! name stays until round Z2a.

use std::collections::HashSet;

use super::road_tool_context::RoadToolPublication;
use super::state::SimCore;
use crate::simulation::core::pure_job::JobCompletion;
use crate::simulation::parcels::book::BookAdoption;

/// What the adoption did, for the frame report.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CellLotAdoption {
    /// The parcel book's adoption.
    pub(crate) parcels: BookAdoption,
}

impl SimCore {
    /// Adopts the parcel book's job ([`Self::adopt_parcel_book`]) and seals the road edit's
    /// taken buildings as it has left the city so far (`PARCEL-10`). Waits for a late job: call
    /// it outside the extension's pools, or after [`Self::parcel_book_completion`] finished it.
    /// O(1) without a job.
    pub(crate) fn adopt_pending_cell_lots(&mut self) -> CellLotAdoption {
        // Every reader and writer of the book calls this (`docs/parcels.md` section 19.2, the
        // rule of access).
        let parcels = self.adopt_parcel_book();
        self.seal_road_take();
        CellLotAdoption { parcels }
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

    /// The road tool view an adoption published, for the caller to hand to the road tool.
    pub(crate) fn take_adopted_road_tool_view(&mut self) -> Option<RoadToolPublication> {
        self.adopted_road_tool_view.take()
    }

    // Whether the entrance cache covers every building and nothing marked it dirty.
    pub(in crate::nodes::sim) fn entrance_cache_current(&self) -> bool {
        let allocator = &self.allocator;
        !allocator.entrances_dirty && allocator.entrances.len() == allocator.buildings.len()
    }

    // The commit's attachment repair and entrance update (`ROAD-68-G`): of the buildings the
    // repair visits and the buildings fronting the lane rebuild closure of `dirty`, whose
    // geometry and lanes changed, only these entrances are derived again. The repair's pass
    // also finds the fronting buildings: a building the repair moves is among its visits, so
    // testing the attachment before the repair finds the same set. A cache already stale
    // before the edit (`cache_current`) rebuilds whole. A parallel test of the buildings in the 512 m chunks the edit reaches
    // plus the local work: `O(local)`, independent of the city's size, except while the
    // building chunk index is stale, when the test is the whole city's `O(B / P)`. An undo's
    // `fronting` adds the buildings of edges that no longer exist, which no live edge reaches.
    // [`Self::repair_entrances_near`] with the removal of the buildings left on removed roads
    // between its two halves.
    pub(in crate::nodes::sim) fn repair_commit_entrances(
        &mut self,
        dirty: &HashSet<usize>,
        cache_current: bool,
        fronting: &[usize],
    ) {
        // A commit always derives its listed entrances, an empty list included, as it did.
        let Some(changed) = self.repair_attachments_near(dirty, fronting) else {
            self.update_entrances_after_repair(Vec::new(), cache_current, true);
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
        self.update_entrances_after_repair(changed, cache_current, true);
    }

    // The entrance repair after an edit that changed the edge records `dirty` (a removed edge
    // keeps its record) and named the buildings `fronting` (`PARCEL-65`, `docs/parcels.md`
    // section 18.2): the attachment repair and the rederive of the buildings on built parcels
    // on the candidates alone (`repair_attachments_near`), then the entrances of the buildings
    // they changed, or the whole cache when it was not current before the edit
    // (`cache_current`). With no edge and no named building it only rebuilds a cache that is
    // not current. Removes nothing.
    // `O(|K| x box cells x log n + k)` for the rederive's candidates and `O(candidates / P)`
    // for the repair's test (the city's `O(B / P)` while the chunk index is stale and edges are
    // named), then `k` derivations, against the whole pass's `O(B)`.
    pub(in crate::nodes::sim) fn repair_entrances_near(
        &mut self,
        dirty: &HashSet<usize>,
        cache_current: bool,
        fronting: &[usize],
    ) {
        let changed = self.repair_attachments_near(dirty, fronting);
        let any = changed.is_some();
        self.update_entrances_after_repair(changed.unwrap_or_default(), cache_current, any);
    }

    // `rebuild_building_entrances_for_commit` without the removal step, for the in-place edits
    // and the publication (`PARCEL-65`): the cache state and [`Self::repair_entrances_near`]
    // for the edit's changed edge records `edges` and its named buildings `fronting`.
    pub(in crate::nodes::sim) fn repair_entrances_after_edit(
        &mut self,
        edges: &HashSet<usize>,
        fronting: &[usize],
    ) {
        // The parcel book first: this edit reads or writes it.
        self.adopt_pending_cell_lots();
        crate::thread_pools::install(|| {
            let cache_current = self.entrance_cache_current();
            self.repair_entrances_near(edges, cache_current, fronting);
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
        fronting: &[usize],
    ) -> Option<Vec<usize>> {
        let closure =
            crate::simulation::network::lanes::LaneSystem::incremental_rebuild_edge_closure(
                &self.region_graph,
                dirty,
            );
        let len = self.allocator.buildings.len();
        let named = fronting.iter().copied();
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
    // edit, else the entrances of `changed`; with nothing repaired (`repaired` false) a current
    // cache stays. Test builds then check the repair.
    fn update_entrances_after_repair(
        &mut self,
        mut changed: Vec<usize>,
        cache_current: bool,
        repaired: bool,
    ) {
        let lanes = &self.transit_network.lane_system;
        if !cache_current {
            self.allocator
                .rebuild_entrance_cache(&self.region_graph, lanes);
        } else if repaired {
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
