// SPDX-License-Identifier: GPL-3.0-or-later

//! Undo/Redo system for simulation state.

use crate::nodes::sim::core::{
    BuildingRemovalUndo, SimCore, SimulationRuntimeSnapshot, SimulationSnapshot,
    VegetationEditUndo, WaterRuntimeSnapshot,
};
use crate::simulation::agriculture::PolygonFootprint;
use crate::simulation::buildings::allocator::LandKind;
use crate::simulation::network::graph::RegionGraphUndoDelta;
use crate::simulation::network::lanes::LaneSystem;
use crate::simulation::network::roadbed::RebuiltOwners;
use crate::simulation::zoning::{CellPaintUndo, ZoningParcelRemovalUndo};
use godot::prelude::Vector3;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

// The undo history keeps this many groups: actions, a batch commit counting once.
const UNDO_GROUP_CAP: usize = 30;

/// The player's line for a redo after an undo that ended the redo history (`UI-18`).
pub(crate) const REDO_ENDED: &str =
    "Nothing to redo: the last undo took back an edit that cannot be redone";

/// What an undo or a redo did (round X1, `docs/parcels.md` 19.27): the simulation thread answers
/// the bridge with it, and a refusal's reason is shown to the player in one line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UndoOutcome {
    /// The edit was taken back, or applied again.
    Done,
    /// Nothing to undo or redo.
    Nothing,
    /// Nothing to redo, because the last undo took back an edit that has no redo (a road edit, a
    /// bulldoze, a cell gesture) and so ended the redo history (`UI-18`): said to the player,
    /// where a plain [`Self::Nothing`] is silent.
    RedoEnded,
    /// The edit's record no longer matches the city: nothing changed and the record stays where
    /// it was.
    Refused(UndoRefusal),
}

/// Why an undo or a redo was refused: each check the undo makes before it restores anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UndoRefusal {
    /// A building removal (a bulldoze, or the buildings on built parcels a road edit took) is
    /// taken back only on the day it was made: its utility bills closed at midnight.
    NextDay,
    /// A bulldoze's journal no longer names the city's buildings: buildings, residents or
    /// freight changed since, or its land is taken.
    BuildingsChanged,
    /// A road edit took buildings on built parcels, and the city's buildings, households or
    /// residents changed since (round R1b's refused batch among them).
    RoadTakeChanged,
    /// The zoning cells a cell gesture changed are reserved or built on now.
    CellsTaken,
    /// The zoning a road edit erased (cells or parcels) cannot come back: its land is taken now.
    ZoningTaken,
    /// A building placed since needs the sidewalk the undo would take away.
    SidewalkInUse,
    /// A redone terrain stroke's roads could not follow the ground (its reason as the terrain
    /// brush gives it).
    Terrain(&'static str),
}

impl UndoOutcome {
    /// The player's line for a refusal, `None` otherwise: the one place its wording is decided.
    pub(crate) fn refusal_text(self, redo: bool) -> Option<String> {
        let refusal = match self {
            UndoOutcome::Refused(refusal) => refusal,
            UndoOutcome::RedoEnded => return Some(REDO_ENDED.to_owned()),
            UndoOutcome::Done | UndoOutcome::Nothing => return None,
        };
        let verb = if redo { "redo" } else { "undo" };
        let why = match refusal {
            UndoRefusal::NextDay => "the buildings were removed before midnight".to_owned(),
            UndoRefusal::BuildingsChanged => {
                "the city has changed since the building was removed".to_owned()
            }
            UndoRefusal::RoadTakeChanged => {
                "the city has changed since the road took the buildings on its parcels".to_owned()
            }
            UndoRefusal::CellsTaken => "the zoned land is reserved or built on now".to_owned(),
            UndoRefusal::ZoningTaken => {
                "the zoning the road erased cannot come back: its land is taken".to_owned()
            }
            UndoRefusal::SidewalkInUse => {
                "a building placed since needs the sidewalk it would remove".to_owned()
            }
            UndoRefusal::Terrain(reason) => reason.to_owned(),
        };
        Some(format!("Cannot {verb}: {why}"))
    }
}

impl SimCore {
    /// Stores a stroke and its optional pockets as one local inverse (`ROAD-128`): `records` the
    /// stroke's record, then each accepted pocket's, in the order made. The graph and paint
    /// journals keep pre-stroke values; dependent migrations undo in reverse. The pockets' build
    /// charges stay on the folded record, so its undo refunds them with the road's (U5). Nothing
    /// is pushed for an empty `records`.
    /// O(journal records log journal records), with no city scan or snapshot.
    pub(crate) fn push_stroke_pocket_undo(&mut self, records: Vec<SimulationSnapshot>) {
        let mut records = records.into_iter();
        let Some(mut first) = records.next() else {
            return;
        };
        let mut records = records.peekable();
        if records.peek().is_none() {
            self.push_undo_snapshot(first);
            return;
        }
        let mut graphs = Vec::new();
        let mut paints: Vec<_> = first.cells.take().into_iter().collect();
        let mut dependents = Vec::new();
        for record in records {
            first.charged += record.charged;
            // The pockets' takes came after the stroke's: removal order is kept.
            first.taken.journals.extend(record.taken.journals);
            first.taken.open |= record.taken.open;
            graphs.extend(record.trans_graph);
            paints.extend(record.cells);
            if let Some(SimulationRuntimeSnapshot::RoadDependents(edit)) = record.runtime {
                dependents.push(edit);
            }
        }
        // A stroke's record always holds its graph checkpoint (`push_network_undo_for_*`).
        first.trans_graph = first
            .trans_graph
            .take()
            .map(|base| RegionGraphUndoDelta::combine(base, graphs));
        first.cells = CellPaintUndo::combine(paints);
        first.runtime = Some(SimulationRuntimeSnapshot::RoadDependents(
            crate::simulation::network::pockets::PocketDependentsUndo::combine(dependents),
        ));
        // These caches describe the plain stroke only. Undo recompiles the combined local scope.
        first.roadbed = None;
        first.graded = None;
        self.push_undo_snapshot(first);
    }

    /// Adds one local paint inverse after a completed cell gesture; cancellation adds no entry.
    pub(crate) fn push_cell_zoning_undo(
        &mut self,
        edit: crate::simulation::zoning::CellZoningEdit,
    ) {
        if edit.paint.previous.is_empty() {
            return;
        }
        self.push_undo_snapshot(SimulationSnapshot {
            roadbed: None,
            graded: None,
            terrain: None,
            water: None,
            trans_graph: None,
            zoning: None,
            cells: None,
            alignments: None,
            runtime: Some(SimulationRuntimeSnapshot::CellZoningEdit(edit)),
            group: 0,
            charged: 0.0,
            taken: Default::default(),
        });
    }

    /// Adds one committed parcel paint gesture (`PARCEL-09` part 2) as an undo step of its own,
    /// so Ctrl+Z takes it back like any other edit; a cancelled or empty gesture adds none. O(1).
    pub(crate) fn push_paint_undo(&mut self, step: crate::nodes::sim::paint::PaintStep) {
        self.push_undo_snapshot(SimulationSnapshot {
            roadbed: None,
            graded: None,
            terrain: None,
            water: None,
            trans_graph: None,
            zoning: None,
            cells: None,
            alignments: None,
            runtime: Some(SimulationRuntimeSnapshot::ParcelPaint(step)),
            group: 0,
            charged: 0.0,
            taken: Default::default(),
        });
    }

    /// Pushes a new state snapshot onto the undo stack.
    ///
    /// Parameters select which dense authoring systems are included in the snapshot.
    pub fn push_undo_state(&mut self, inc_terrain: bool, inc_water: bool, inc_trans_graph: bool) {
        self.push_undo_state_internal(inc_terrain, inc_water, inc_trans_graph, false);
    }

    /// Pushes an undo snapshot that may include building/economy runtime state.
    #[cfg(test)]
    pub(crate) fn push_undo_state_with_runtime(
        &mut self,
        inc_terrain: bool,
        inc_water: bool,
        inc_trans_graph: bool,
        inc_runtime: bool,
    ) {
        self.push_undo_state_internal(inc_terrain, inc_water, inc_trans_graph, inc_runtime);
    }

    fn push_undo_state_internal(
        &mut self,
        inc_terrain: bool,
        inc_water: bool,
        inc_trans_graph: bool,
        inc_runtime: bool,
    ) {
        self.push_undo_snapshot(SimulationSnapshot {
            roadbed: None,
            graded: None,
            // The authoritative source terrain: the stroke solve, the lots and the graded base
            // read it (`TERRAIN-07-E`, authoritative undo). Shared chunks, not a dense copy:
            // `O(chunks)` to take, and `O(edited chunks)` extra memory as later edits copy the
            // chunks they write. The water is one shared `Arc`, `O(1)` to take.
            terrain: if inc_terrain {
                Some(self.heightmap.source_snapshot())
            } else {
                None
            },
            water: if inc_water {
                Some(WaterRuntimeSnapshot {
                    baseline_depth: self.watermap.baseline_depth_snapshot(),
                })
            } else {
                None
            },
            trans_graph: if inc_trans_graph {
                Some(self.region_graph.capture_full_undo())
            } else {
                None
            },
            zoning: None,
            cells: None,
            alignments: None,
            runtime: if inc_runtime {
                Some(SimulationRuntimeSnapshot::PendingDemandSpawns(
                    self.pending_demand_spawns.clone(),
                ))
            } else {
                None
            },
            group: 0,
            charged: 0.0,
            taken: Default::default(),
        });
    }

    /// Captures only graph records that a road polyline and its junction solve can mutate.
    pub(crate) fn push_network_undo_for_polyline(&mut self, points: &[Vector3], margin_m: f32) {
        let graph = self
            .region_graph
            .capture_undo_for_polyline(points, margin_m);
        self.push_road_edit_undo(graph);
    }

    /// Captures a known local graph mutation set plus its incident junction ring.
    pub(crate) fn push_network_undo_for_local_topology(
        &mut self,
        edge_ids: HashSet<usize>,
        node_ids: HashSet<u32>,
    ) {
        let graph = self
            .region_graph
            .capture_undo_for_local_topology(edge_ids, node_ids);
        self.push_road_edit_undo(graph);
    }

    // A road edit's undo record, pushed before the edit changes anything: its graph checkpoint
    // and the curb frames as they stand (`ROAD-118` round JS5c), which its undo puts back before
    // refreshing them. `O(1)` beyond the checkpoint: the frames are a shared persistent map.
    fn push_road_edit_undo(&mut self, graph: RegionGraphUndoDelta) {
        self.push_undo_snapshot(SimulationSnapshot {
            roadbed: None,
            graded: None,
            terrain: None,
            water: None,
            trans_graph: Some(graph),
            zoning: None,
            cells: None,
            alignments: Some(self.zoning.cells.road_alignment_records()),
            runtime: None,
            group: 0,
            charged: 0.0,
            taken: Default::default(),
        });
    }

    /// Pushes a graph edit's undo record: its local graph checkpoint, the parcels it removed and
    /// the paint its land take erased (`ZONE-10`).
    pub(crate) fn push_network_undo_delta(
        &mut self,
        graph: RegionGraphUndoDelta,
        zoning: Option<ZoningParcelRemovalUndo>,
        cells: Option<CellPaintUndo>,
    ) {
        self.push_undo_snapshot(SimulationSnapshot {
            roadbed: None,
            graded: None,
            terrain: None,
            water: None,
            trans_graph: Some(graph),
            zoning,
            cells,
            alignments: None,
            runtime: None,
            group: 0,
            charged: 0.0,
            taken: Default::default(),
        });
    }

    /// Records one vegetation brush stamp, folding it into its own stroke's open entry.
    ///
    /// The journal carries the gesture that produced it, and a stamp folds in only when the
    /// entry on top of the stack belongs to that same gesture. A stamp that changed nothing
    /// journals nothing and pushes nothing, so the entry on top can be an older action, and
    /// merging on "not the first stamp" alone would attach a clear to the planting under it.
    /// Merging is expected O(1) per changed cell and never grows the stack.
    pub(crate) fn push_vegetation_undo(&mut self, journal: VegetationEditUndo) {
        if journal.is_empty() {
            return;
        }
        if let Some(SimulationSnapshot {
            runtime: Some(SimulationRuntimeSnapshot::VegetationEdit(open)),
            ..
        }) = self.undo_stack.back_mut()
            && open.accepts(journal.stroke())
        {
            open.merge(journal);
            return;
        }
        self.push_undo_snapshot(SimulationSnapshot {
            roadbed: None,
            graded: None,
            terrain: None,
            water: None,
            trans_graph: None,
            zoning: None,
            cells: None,
            alignments: None,
            runtime: Some(SimulationRuntimeSnapshot::VegetationEdit(journal)),
            group: 0,
            charged: 0.0,
            taken: Default::default(),
        });
    }

    pub(super) fn push_undo_snapshot(&mut self, mut snapshot: SimulationSnapshot) {
        // Every edit adopts a commit's deferred lots before it records its undo (`ROAD-68-G`
        // part 7), so the record holds them.
        debug_assert!(!self.cell_lots_pending());
        snapshot.group = match self.undo_batch_group {
            Some(group) => group,
            None => self.next_undo_group(),
        };
        let opens_group = self
            .undo_stack
            .back()
            .is_none_or(|back| back.group != snapshot.group);
        if opens_group
            && self.undo_group_count() >= UNDO_GROUP_CAP
            && !self.transit_network.road_edit_is_staged()
        {
            self.pop_oldest_undo_group();
        }
        self.terrain_redo.clear();
        self.redo_ended = false;
        self.undo_stack.push_back(snapshot);
    }

    /// Records one Zebra click, including any frontage changes caused by its topology edit.
    pub(super) fn push_zebra_undo(
        &mut self,
        graph: RegionGraphUndoDelta,
        alignments: crate::simulation::zoning::RoadAlignmentRecords,
        cells: Option<CellPaintUndo>,
        dependents: Option<crate::simulation::network::pockets::PocketDependentsUndo>,
    ) {
        self.push_undo_snapshot(SimulationSnapshot {
            roadbed: None,
            graded: None,
            terrain: None,
            water: None,
            trans_graph: Some(graph),
            zoning: None,
            cells,
            alignments: Some(alignments),
            runtime: dependents.map(SimulationRuntimeSnapshot::RoadDependents),
            group: 0,
            charged: 0.0,
            taken: Default::default(),
        });
    }

    /// A fresh undo group id (`ROAD-112` round F). O(1).
    pub(crate) fn next_undo_group(&mut self) -> u64 {
        self.undo_group_counter = self.undo_group_counter.wrapping_add(1);
        self.undo_group_counter
    }

    // The groups in the history: records of one group are adjacent. O(records), at most the cap
    // times a batch's strokes.
    fn undo_group_count(&self) -> usize {
        let mut previous = None;
        self.undo_stack
            .iter()
            .filter(|record| previous.replace(record.group) != Some(record.group))
            .count()
    }

    // Drops the oldest group's records. O(its records).
    fn pop_oldest_undo_group(&mut self) {
        if let Some(group) = self.undo_stack.front().map(|record| record.group) {
            while self
                .undo_stack
                .front()
                .is_some_and(|record| record.group == group)
            {
                self.undo_stack.pop_front();
            }
        }
    }

    /// Charges an edit's build cost and keeps it on the edit's undo record, the newest, which
    /// undo refunds (decision U5). Benchmark mode charges nothing. O(1).
    pub(crate) fn charge_undoable_build_cost(&mut self, amount: f64) {
        if self.benchmark_mode {
            return;
        }
        self.treasury.deduct_build_cost(amount);
        if let Some(record) = self.undo_stack.back_mut() {
            record.charged += amount;
        }
    }

    /// Rejects a staged road before lane, routing, entrance, or parcel maintenance runs. With
    /// the install's `restore`, the roadbed swaps its replaced pieces back instead of
    /// recompiling them (`ROAD-68-E`).
    pub(crate) fn rollback_staged_road_edit(
        &mut self,
        restore: Option<&crate::simulation::network::roadbed::RoadbedRestore>,
    ) {
        let state = self
            .undo_stack
            .pop_back()
            .expect("staged road has a graph checkpoint");
        let graph = state
            .trans_graph
            .expect("staged road checkpoint contains topology");
        let (edge_ids, node_ids) = graph.affected_topology_ids(
            self.region_graph.node_count(),
            self.region_graph.edge_count(),
        );
        self.transit_network
            .rollback_road_edit_dependents(&mut self.allocator);
        self.region_graph.restore_undo_delta_local(&graph);
        if let Some(alignments) = &state.alignments {
            let edges = edge_ids.iter().copied().collect();
            self.zoning
                .cells
                .restore_road_alignments(&self.region_graph, alignments, &edges);
        }
        self.zoning
            .mark_cell_lots_for_roads(&self.region_graph, edge_ids.iter().copied());
        self.transit_network.bulk_dirty_edges.clear();
        self.reset_local_network_render_state(&edge_ids, &node_ids, restore, None, None);
        self.rebuild_network_surface_terrain_internal_with_entrance_rebuild(false);
    }

    /// Accepts a staged road and only then applies the undo-history size limit.
    pub(crate) fn accept_staged_road_edit(&mut self) {
        self.transit_network.accept_road_edit();
        if self.benchmark_mode {
            self.undo_stack.pop_back();
        } else if self.undo_group_count() > UNDO_GROUP_CAP {
            self.pop_oldest_undo_group();
        }
    }

    /// Captures a bounded inverse journal for one building deletion.
    pub(crate) fn push_building_removal_undo(&mut self, building_idx: usize) -> bool {
        let Some(runtime) = self.capture_building_removal_undo(building_idx) else {
            return false;
        };
        self.push_undo_snapshot(SimulationSnapshot {
            roadbed: None,
            graded: None,
            terrain: None,
            water: None,
            trans_graph: None,
            zoning: None,
            cells: None,
            alignments: None,
            runtime: Some(SimulationRuntimeSnapshot::BuildingRemoval(Box::new(
                runtime,
            ))),
            group: 0,
            charged: 0.0,
            taken: Default::default(),
        });
        true
    }

    pub(super) fn capture_building_removal_undo(
        &mut self,
        building_idx: usize,
    ) -> Option<BuildingRemovalUndo> {
        let original_building_count = self.allocator.buildings.len();
        let last_idx = original_building_count.checked_sub(1)?;
        if building_idx >= original_building_count {
            return None;
        }

        let households = self.households.capture_building_undo(building_idx);
        let logistics = self
            .logistics
            .capture_building_undo(building_idx, &self.agents);
        let rehoused_household_count = households
            .records
            .iter()
            .filter(|(_, household, _)| household.home_building_id == building_idx)
            .count();

        let mut building_ids = BTreeSet::from([building_idx, last_idx]);
        // The preview reads the vacancy list the removal's rehousing will claim from, which
        // rebuilds a stale index first (`SIM-02`; inside a road edit's removal span it repairs a
        // kept one, `PARCEL-67`).
        if self.allocator.dirty_index {
            self.allocator.repair_stale_zone_index();
        }
        building_ids.extend(
            self.allocator
                .preview_vacancy_claims_except(building_idx, rehoused_household_count),
        );
        building_ids.extend(households.mutated_building_ids.iter().copied());
        building_ids.extend(logistics.mutated_building_ids.iter().copied());
        let buildings = building_ids
            .into_iter()
            .filter_map(|idx| {
                self.allocator
                    .buildings
                    .get(idx)
                    .cloned()
                    .map(|building| (idx, building))
            })
            .collect();

        let sites = [building_idx, last_idx]
            .into_iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter_map(|idx| {
                self.allocator
                    .building_sites
                    .get(idx)
                    .cloned()
                    .map(|site| (idx, site))
            })
            .collect();

        let carrier_ids = logistics
            .carrier_agent_ids
            .iter()
            .copied()
            .collect::<HashSet<_>>();
        let agent_store = &self.agents.agents;
        // Main-thread building edits reach here outside any pool (CODE-17).
        let agents = crate::thread_pools::install(|| {
            (0..agent_store.len())
                .into_par_iter()
                .filter(|&idx| {
                    !carrier_ids.contains(&idx)
                        && Self::agent_record_touches_building(agent_store, idx, building_idx)
                })
                .map(|idx| (idx, agent_store.get(idx).expect("agent index").to_owned()))
                .collect()
        });
        let removed_carriers = logistics
            .carrier_agent_ids
            .iter()
            .filter_map(|&idx| agent_store.get(idx).map(|agent| (idx, agent.to_owned())))
            .collect();
        let extractor_sites = [building_idx, last_idx]
            .into_iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter_map(|idx| self.resource_extraction.site_for_building(idx).cloned())
            .collect();
        let field_sites = [building_idx, last_idx]
            .into_iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter_map(|idx| self.agriculture.site_for_building(idx).cloned())
            .collect();

        let land = self.allocator.buildings[building_idx].parcel_id;
        // A built parcel of the parcel book: its record and placing rectangle as they stand,
        // read before the removal releases it (the book is adopted: every editor path adopts
        // first).
        let built_parcel = match land.kind() {
            LandKind::Built(id) => (self.parcels.built().get(id).cloned())
                .map(|record| (id, record, self.parcels.built().site(id).copied())),
            _ => None,
        };
        Some(BuildingRemovalUndo {
            released_from: None,
            // Zoning lookup: a zoning lot's cell lot, none for land of the parcel system or no
            // land.
            cell_lot: self
                .zoning
                .capture_cell_lot_removal_undo(land.zoning().map_or(0, |lot| lot.raw())),
            built_parcel,
            treasury_refund: 0.0,
            day_index: self.time.day_index,
            building_idx,
            original_building_count,
            expected_post_building_ref_revision: self
                .allocator
                .building_ref_revision
                .wrapping_add(1),
            original_site_count: self.allocator.building_sites.len(),
            original_agent_count: self.agents.agents.len(),
            original_household_count: self.households.households.len(),
            buildings,
            sites,
            agents,
            removed_carriers,
            households,
            logistics,
            extractor_sites,
            field_sites,
            dirty_bounds: self.allocator.site_dirty_bounds(building_idx),
        })
    }

    /// Keeps the journals of the buildings on built parcels a road edit took (`PARCEL-10`,
    /// [`super::editing::TakenLand`]) on the edit's undo record, the newest: its undo restores
    /// them. The newest journal is sealed again when the edit has finished
    /// ([`Self::seal_road_take`]). Nothing for none, or without a record (benchmark mode keeps
    /// no undo). O(journals).
    pub(crate) fn keep_taken_buildings(&mut self, journals: Vec<BuildingRemovalUndo>) {
        if journals.is_empty() {
            return;
        }
        if let Some(record) = self.undo_stack.back_mut() {
            record.taken.journals.extend(journals);
            record.taken.open = true;
        }
    }

    /// Seals the newest road edit's taken buildings (`PARCEL-10`) as the edit has left the
    /// city: the newest journal of the newest undo group (a batch's strokes share one, round
    /// R1b) expects the building revision as it stands, as a bulldoze's journal expects the one
    /// its removal left, so any later change to the buildings refuses the undo whole. Called at
    /// each adoption of the book and the cell lots, which every editor path, the undo and every
    /// frame make first, so the edit's own repairs and deferred lot plan are inside it; the
    /// group stays open (sealed again at the next adoption) until a frame closes it
    /// ([`Self::close_road_take`]) before the simulation moves on. Should buildings have been
    /// removed or placed since the take within the edit (a later stroke of the batch or a pocket
    /// took a lot's building, a removed road's buildings went), the journals no longer name the
    /// stores' indices: the newest is left unsealed, so the undo refuses, as a bulldoze's does
    /// once the city moved on, and the road and the buildings stay (logged with the reason).
    /// O(group records) with an open take, O(1) without.
    pub(crate) fn seal_road_take(&mut self) {
        let count = self.allocator.buildings.len();
        let revision = self.allocator.building_ref_revision;
        let Some(group) = self.undo_stack.back().map(|record| record.group) else {
            return;
        };
        let Some(record) = (self.undo_stack.iter_mut().rev())
            .take_while(|record| record.group == group)
            .find(|record| record.taken.open)
        else {
            return;
        };
        let Some(newest) = record.taken.journals.last_mut() else {
            record.taken.open = false;
            return;
        };
        if newest.original_building_count != count + 1 {
            crate::debug_log!(
                "road",
                "road_take_unsealed buildings={} expected={}: buildings were placed or removed after the take, its undo refuses",
                count,
                newest.original_building_count - 1
            );
            return;
        }
        newest.expected_post_building_ref_revision = revision;
    }

    /// Seals the newest road edit's taken buildings a last time and closes its group
    /// (`PARCEL-10`): a frame calls it after its adoption, before its slots change anything.
    /// O(group records).
    pub(crate) fn close_road_take(&mut self) {
        self.seal_road_take();
        let Some(group) = self.undo_stack.back().map(|record| record.group) else {
            return;
        };
        for record in (self.undo_stack.iter_mut().rev()).take_while(|record| record.group == group)
        {
            record.taken.open = false;
        }
    }

    /// Seals the latest building-removal journal after all deletion-side maintenance completes.
    pub(crate) fn seal_building_removal_undo(&mut self, treasury_refund: f64) {
        let Some(SimulationSnapshot {
            runtime: Some(SimulationRuntimeSnapshot::BuildingRemoval(undo)),
            ..
        }) = self.undo_stack.back_mut()
        else {
            return;
        };
        undo.expected_post_building_ref_revision = self.allocator.building_ref_revision;
        if let Some(lot) = &mut undo.cell_lot {
            self.zoning.seal_cell_lot_removal_undo(lot);
        }
        undo.treasury_refund = treasury_refund;
    }

    fn agent_record_touches_building(
        agents: &crate::simulation::economy::agents::AgentVec,
        idx: usize,
        building_idx: usize,
    ) -> bool {
        agents.home_building[idx] == building_idx
            || agents.work_building[idx] == building_idx
            || agents.current_building[idx] == building_idx
            || agents.target_building[idx] == building_idx
            || agents.planned_target_building[idx] == building_idx
            || agents.next_departure_origin_building[idx] == building_idx
            || agents.next_departure_target_building[idx] == building_idx
            || agents.cached_schedule_work_building[idx] == building_idx
    }

    /// Pops the last state snapshot from the undo stack and restores simulation state.
    /// Returns true if an action was undone.
    pub fn undo_action_internal(&mut self) -> bool {
        self.undo_with_outcome() == UndoOutcome::Done
    }

    /// [`Self::undo_action_internal`], saying why an undo was refused (round X1).
    pub(crate) fn undo_with_outcome(&mut self) -> UndoOutcome {
        // A commit's deferred lots first: the undo restores what they changed (`ROAD-68-G`
        // part 7).
        self.adopt_pending_cell_lots();
        // The restore's rebuilds are parallel: shared pool (CODE-17).
        crate::thread_pools::install(|| {
            let forward = self.undo_stack.back().and_then(|record| {
                let Some(SimulationRuntimeSnapshot::TerrainStroke(heights)) = &record.runtime
                else {
                    return None;
                };
                Some(Self::terrain_history_record(Box::new(heights.inverse())))
            });
            // A paint gesture's undo leaves its own record for redo (`undo_action_in_pool`).
            let paint = self.undo_stack.back().is_some_and(|record| {
                matches!(
                    record.runtime,
                    Some(SimulationRuntimeSnapshot::ParcelPaint(_))
                )
            });
            let outcome = self.undo_in_pool();
            if outcome != UndoOutcome::Done {
                return outcome;
            }
            if let Some(forward) = forward {
                self.terrain_redo.push(forward);
            } else if !paint {
                self.terrain_redo.clear();
            }
            // an edit with no redo was taken back: the redo history ends here, and a redo says so
            self.redo_ended = self.terrain_redo.is_empty();
            // The yards over what it restored (round YD2).
            self.publish_pending_yards();
            UndoOutcome::Done
        })
    }

    /// Reapplies the most recently undone gameplay stroke or parcel paint gesture (the redo
    /// history holds both, in the order they were undone), if its history is still current.
    /// The tests' entry; the simulation thread asks [`Self::redo_with_outcome`].
    #[cfg(test)]
    pub(crate) fn redo_terrain_action_internal(&mut self) -> bool {
        self.redo_with_outcome() == UndoOutcome::Done
    }

    /// [`Self::redo_terrain_action_internal`], saying why a redo was refused (round X1): a
    /// terrain stroke whose roads cannot follow the ground again.
    pub(crate) fn redo_with_outcome(&mut self) -> UndoOutcome {
        self.adopt_pending_cell_lots();
        crate::thread_pools::install(|| {
            let Some(forward) = self.terrain_redo.pop() else {
                return if self.redo_ended {
                    UndoOutcome::RedoEnded
                } else {
                    UndoOutcome::Nothing
                };
            };
            if let Some(SimulationRuntimeSnapshot::ParcelPaint(step)) = &forward.runtime {
                self.apply_paint_step(step, true);
                // Back on the undo stack, keeping what is left to redo.
                let remaining = std::mem::take(&mut self.terrain_redo);
                self.push_undo_snapshot(forward);
                self.terrain_redo = remaining;
                return UndoOutcome::Done;
            }
            let Some(SimulationRuntimeSnapshot::TerrainStroke(heights)) = &forward.runtime else {
                unreachable!("redo contains only terrain stroke records");
            };
            let backward = Box::new(heights.inverse());
            let remaining = std::mem::take(&mut self.terrain_redo);
            self.restore_undo_record(forward, true, false);
            // The stroke's roads move with the ground again, in the same group as its terrain.
            let stands = self.record_game_terrain_stroke(backward);
            self.terrain_redo = remaining;
            self.publish_pending_yards();
            if stands {
                UndoOutcome::Done
            } else {
                let reason = (self.game_terrain_rejection).unwrap_or("the roads cannot follow");
                UndoOutcome::Refused(UndoRefusal::Terrain(reason))
            }
        })
    }

    pub(super) fn terrain_history_record(
        heights: Box<crate::nodes::sim::editing::TerrainStrokeHeights>,
    ) -> SimulationSnapshot {
        SimulationSnapshot {
            terrain: None,
            trans_graph: None,
            runtime: Some(SimulationRuntimeSnapshot::TerrainStroke(heights)),
            water: None,
            roadbed: None,
            graded: None,
            zoning: None,
            cells: None,
            alignments: None,
            group: 0,
            charged: 0.0,
            taken: Default::default(),
        }
    }

    pub(super) fn undo_action_in_pool(&mut self) -> bool {
        self.undo_in_pool() == UndoOutcome::Done
    }

    // The newest group's undo, with why it was refused.
    fn undo_in_pool(&mut self) -> UndoOutcome {
        // The newest group, oldest record first (`ROAD-112` round F): one record unless a batch
        // commit pushed several.
        let Some(group) = self.undo_stack.back().map(|record| record.group) else {
            return UndoOutcome::Nothing;
        };
        let count = self
            .undo_stack
            .iter()
            .rev()
            .take_while(|record| record.group == group)
            .count();
        let records: Vec<SimulationSnapshot> = self
            .undo_stack
            .drain(self.undo_stack.len() - count..)
            .collect();
        if let [record] = records.as_slice()
            && let Some(SimulationRuntimeSnapshot::CellZoningEdit(edit)) = &record.runtime
        {
            if !self.restore_cell_gesture_internal(edit) {
                self.undo_stack.extend(records);
                return UndoOutcome::Refused(UndoRefusal::CellsTaken);
            }
            return UndoOutcome::Done;
        }
        // A paint gesture always restores: nothing but paint writes the raster, and every paint
        // write is on this stack. Its record waits for redo.
        if let [record] = records.as_slice()
            && let Some(SimulationRuntimeSnapshot::ParcelPaint(step)) = &record.runtime
        {
            self.apply_paint_step(step, false);
            self.terrain_redo.extend(records);
            return UndoOutcome::Done;
        }
        // Every record's checks before anything is restored: a group restores whole or not at
        // all. A batch's strokes place no site, building or door, so no record's check depends
        // on another's restore, but for the buildings on built parcels they took: those are one
        // chain over the group's records in removal order (round R1b), the newest checked against
        // the city, each older one against the next.
        let taken: Vec<&BuildingRemovalUndo> = (records.iter())
            .flat_map(|record| &record.taken.journals)
            .collect();
        let refusal = self.taken_buildings_refusal(&taken).or_else(|| {
            (records.iter()).find_map(|record| self.undo_record_refusal(record))
        });
        if let Some(refusal) = refusal {
            self.undo_stack.extend(records);
            return UndoOutcome::Refused(refusal);
        }
        // Newest first; the oldest restores last and schedules the group's routing rebuild.
        let mut group_synced = false;
        for (index, record) in records.into_iter().enumerate().rev() {
            group_synced |= self.restore_undo_record(record, index == 0, group_synced);
        }
        UndoOutcome::Done
    }

    // The checks a record's restore must pass now: a building removal's journal, the parcels a
    // bulldoze removed, the paint a stroke erased (only onto free land, `ZONE-09` D5), and no
    // building placed since on a sidewalk the restore takes back (`ROAD-109`).
    // `None` when they pass, else why not.
    fn undo_record_refusal(&mut self, state: &SimulationSnapshot) -> Option<UndoRefusal> {
        if let Some(SimulationRuntimeSnapshot::BuildingRemoval(removal)) = &state.runtime
            && !self.can_restore_building_removal_undo(removal)
        {
            return Some(if removal.day_index != self.time.day_index {
                UndoRefusal::NextDay
            } else {
                UndoRefusal::BuildingsChanged
            });
        }
        // The paint restore removes the lots its inherited cells hold before the parcels come
        // back, so those are not counted.
        if let Some(zoning) = &state.zoning
            && !self.zoning.can_restore_parcel_removal_undo(
                zoning,
                state
                    .cells
                    .as_ref()
                    .map_or(0, |cells| self.zoning.inherited_paint_lots(cells).len()),
            )
        {
            return Some(UndoRefusal::ZoningTaken);
        }
        if let Some(cells) = &state.cells
            && !self.can_restore_road_cell_paint(cells)
        {
            return Some(UndoRefusal::ZoningTaken);
        }
        (state.trans_graph.as_ref().is_some_and(|graph| {
            graph.restored_sidewalks().any(|(edge, sidewalks)| {
                edge < self.region_graph.edge_count()
                    && !self.region_graph.edge(edge).deleted
                    && self.door_on_lost_sidewalk(edge, sidewalks).is_some()
            })
        }))
        .then_some(UndoRefusal::SidewalkInUse)
    }

    // Restores one checked record and refunds what its edit charged (U5). `last` is the group's
    // final restore, which schedules the routing rebuild when this record or an earlier one of
    // its group (`group_synced`) restored the graph. True when this record restored the graph.
    fn restore_undo_record(
        &mut self,
        state: SimulationSnapshot,
        last: bool,
        group_synced: bool,
    ) -> bool {
        let SimulationSnapshot {
            terrain,
            water,
            trans_graph,
            roadbed,
            graded,
            zoning,
            cells,
            alignments,
            runtime,
            group: _,
            charged,
            taken,
        } = state;
        // The buildings a road edit took on built parcels come back first, newest first, on the
        // edited roads they were removed from (`PARCEL-10`): their journals name the stores as
        // the edit left them. The graph's restore below then repairs their attachments with the
        // buildings along the restored roads. Their yards are laid again at the end, on the
        // restored roads (`PARCEL-31`).
        let restored: Vec<_> = (taken.journals.into_iter().rev())
            .map(|journal| {
                let index = journal.building_idx;
                self.restore_building_removal_undo(journal, false);
                self.allocator.building_handles.handle(index)
            })
            .collect();
        let restored_dense_terrain = terrain.is_some();
        let mut sync_trans_graph = false;
        let mut restored_topology_scope = None;
        let mut fronting = Vec::new();
        // Whether `fronting` came from a stale chunk index, which names no candidates.
        let mut fronting_stale = false;

        if let Some(t_data) = terrain {
            self.heightmap
                .replace_source_from_snapshot(t_data)
                .expect("undo terrain snapshot must match the live terrain dimensions");
            sync_trans_graph = true;
        }
        if let Some(w_data) = water {
            self.watermap
                .replace_baseline_depth_from_snapshot(w_data.baseline_depth)
                .expect("undo baseline water snapshot must match the live water dimensions");
            // The water no longer is what the kept book solved (`TERRAIN-38`).
            self.authored_water_book = None;
            self.water_dirty = true;
            self.bump_road_tool_query_generation();
        }
        if let Some(tr_graph) = trans_graph {
            restored_topology_scope = Some(tr_graph.affected_topology_ids(
                self.region_graph.node_count(),
                self.region_graph.edge_count(),
            ));
            if let Some((edge_ids, _)) = &restored_topology_scope {
                self.zoning
                    .mark_cell_lots_for_roads(&self.region_graph, edge_ids.iter().copied());
                // Read while the edges the restore takes away still have their geometry.
                let candidates = self.allocator.attachment_repair_candidates(
                    &self.region_graph,
                    edge_ids,
                    [],
                    self.config.zone_cell_m,
                );
                fronting_stale = candidates.is_none();
                fronting = candidates.unwrap_or_default();
            }
            // `O(delta records * log edges)`; the same records as the full restore.
            self.region_graph.restore_undo_delta_local(&tr_graph);
            if let Some((edge_ids, _)) = &restored_topology_scope {
                // The frames the edit's refresh changed come back first, so the refresh below
                // reads the roads' own records as they stood (`ROAD-118` round JS5c).
                if let Some(alignments) = &alignments {
                    let edges = edge_ids.iter().copied().collect();
                    self.zoning.cells.restore_road_alignments(
                        &self.region_graph,
                        alignments,
                        &edges,
                    );
                }
                self.zoning
                    .mark_cell_lots_for_roads(&self.region_graph, edge_ids.iter().copied());
            }
            sync_trans_graph = true;
        }
        // The paint the new cells inherited goes, with its empty lots; lots re-derive from the
        // restored paint (D6); the demolished buildings stay gone. Before the parcels come back:
        // those lots came after the zoning capture, which counted the parcels without them.
        if let Some(cells) = cells
            && self.zoning.restore_cell_paint_undo(cells) > 0
        {
            // Pending spawns resolve their parcel when they start; ids are never reused.
            self.allocator.dirty = true;
        }
        if let Some(zoning) = zoning {
            self.zoning.restore_parcel_removal_undo(zoning);
        }
        if let Some(runtime) = runtime {
            match runtime {
                SimulationRuntimeSnapshot::CellZoningEdit(_) => {
                    unreachable!("handled before restoring snapshot fields")
                }
                SimulationRuntimeSnapshot::TerrainStroke(heights) => {
                    self.restore_game_terrain_heights(&heights);
                }
                SimulationRuntimeSnapshot::BuildingSupports(supports) => {
                    self.restore_building_supports(&supports);
                }
                SimulationRuntimeSnapshot::PendingDemandSpawns(pending) => {
                    self.pending_demand_spawns = pending;
                    self.reschedule_construction_events();
                }
                SimulationRuntimeSnapshot::BuildingRemoval(removal) => {
                    self.restore_building_removal_undo(*removal, true);
                }
                // The graph is restored above; the entrances follow in the local lane
                // rebuild below, which covers the restored roads.
                SimulationRuntimeSnapshot::RoadDependents(dependents) => {
                    dependents.restore(&mut self.allocator);
                }
                // On the restored profiles; the buildings' doors follow below, as above.
                SimulationRuntimeSnapshot::ParcelGeometries(rows) => {
                    self.set_parcel_geometries(&rows);
                }
                // A paint gesture is its own group (`undo_action_in_pool`); taken back the same
                // way should one ever share a group.
                SimulationRuntimeSnapshot::ParcelPaint(step) => {
                    self.apply_paint_step(&step, false);
                }
                SimulationRuntimeSnapshot::VegetationEdit(journal) => {
                    // Every cell restores independently and every patch revision only has
                    // to change, so the hashed iteration order below cannot alter the
                    // resulting state.
                    let (cells, patch_keys) = journal.into_parts();
                    for (cell, prior) in cells {
                        self.vegetation_edits.restore_cell(cell, prior);
                    }
                    for key in patch_keys {
                        self.vegetation_edits.bump_patch(key);
                    }
                }
            }
        }

        if sync_trans_graph {
            match &restored_topology_scope {
                // The entrances along them follow once they stand on the restored roadbed
                // (`reset_local_network_render_state`, `PARK-16`).
                Some((edge_ids, node_ids)) if !restored_dense_terrain => {
                    self.rebuild_lanes_locally(edge_ids, node_ids);
                }
                _ => self.rebuild_all_lanes_keeping_agents(restored_topology_scope.as_ref()),
            }
            // Undoing the road to a border, or the node it ends at, cuts the border's trade:
            // its freight settles (`SAVE-06`).
            self.settle_freight_of_unreachable_borders();
        }
        // Deferred like a commit's (D7, `ROAD-68-G`); it supersedes a pending one. The road
        // tool's view shares its graph copy (`ROAD-68-E`). A group schedules it once, with its
        // last restore (`ROAD-112` round F).
        if last && (sync_trans_graph || group_synced) {
            let routing_graph = self.schedule_cch_rebuild_of_live_graph();
            self.road_tool_publisher.offer_graph(routing_graph);
            self.transit_network.flow_fields.mark_all_dirty();
        }
        if sync_trans_graph {
            if restored_dense_terrain {
                self.zoning.invalidate_cell_lot_assets();
                self.reset_network_render_state();
            } else if let Some((edge_ids, node_ids)) = restored_topology_scope {
                // The book follows the restored edges at once for the yards given back below:
                // their owners as the restore rebuilt them, the nodes with the edges. A node
                // the restore took away (one the edit made) is at no restored edge's end, and
                // a store not told of it holds its chains and leaves its pieces whole, with a
                // window of the world's zoned land after it and another at the publication
                // (round PF3).
                if !restored.is_empty() {
                    let owners = RebuiltOwners {
                        all: false,
                        nodes: node_ids.iter().copied().collect(),
                        edges: edge_ids.iter().copied().collect(),
                    };
                    let generation = self.transit_network.roadbed.generation();
                    (self.parcels).note_rebuilt(&self.region_graph, &owners, generation);
                }
                self.debug_assert_closure_compiles(&edge_ids, &node_ids);
                self.reset_local_network_render_state(
                    &edge_ids,
                    &node_ids,
                    roadbed.as_ref(),
                    graded,
                    Some(&fronting),
                );
            }
            // A restore that repaired no attachment (dense terrain) still leaves no building on
            // an edge it took away (`SAVE-07`); after the repair this finds none.
            self.remove_buildings_of_removed_roads(
                (!fronting_stale).then_some(fronting.as_slice()),
                false,
            );
        }
        // The yards of the buildings taken back above (`PARCEL-31`). A border reads its
        // parcel's frontage from the book, and the restore's roadbed publication lays the yards
        // pending then on the edited roads' blocks, where a street row the edit's road covered
        // lays nothing and no later frontage change finds it to lay again. So the book follows
        // the restored edges, in place, as a no-build flag's edit does (the publication's own
        // note of the rebuilt pieces then changes nothing), on the roadbed the restore
        // published, and each yard is laid again (its removal, then its yard, as a road edit's
        // frontage follow does); a dense terrain restore, whose roadbed waits for the next
        // publication, lays them on the book as it stands. `O(restored)` yards and the store's
        // update of the restored edges' pieces.
        if !restored.is_empty() {
            self.adopt_parcel_book();
            (self.parcels).update_in_place(&self.region_graph, &self.transit_network.roadbed);
            let cell_m = self.zoning.config.zone_cell_m;
            for handle in restored {
                if let Some(index) = self.allocator.building_handles.resolve(handle) {
                    self.allocator.queue_border_again(index, cell_m);
                }
            }
            // the yards beside their lands first (round YD3), as at a removal's undo
            self.publish_pending_yards();
            crate::nodes::simulation_node::vegetation_api::publish_yards(self);
        }
        // The authored water follows the restored ground through the edit's own update
        // (`TERRAIN-37`).
        if restored_dense_terrain {
            self.refresh_authored_water_after_terrain_change();
        }
        if charged > 0.0 {
            self.treasury.refund_build_cost(charged);
        }
        sync_trans_graph
    }

    // Lanes after a topology undo, as a commit rebuilds them (`ROAD-68-E`), or after an in-place
    // cross-section edit (`ROAD-80`): the agents on the edges' lanes are detached, those edges'
    // lane closure is rebuilt on the graph, the connection lanes of nodes the edit dropped are
    // retired, and the agents reattach. `O(restored records + their lane closure)`, independent
    // of the city. The in-place edits mark their roadbed dirty and leave its compile, and the
    // lift onto it, to their publication, whose entrance rebuild follows the lift (`PARK-16`);
    // an undo derives the entrances only after that lift.
    pub(super) fn restore_lanes_locally(
        &mut self,
        edge_ids: &HashSet<usize>,
        node_ids: &HashSet<u32>,
    ) {
        self.rebuild_lanes_locally(edge_ids, node_ids);
        self.derive_entrances_along(edge_ids);
    }

    // [`Self::restore_lanes_locally`]'s lanes and agents, without the entrances.
    pub(super) fn rebuild_lanes_locally(
        &mut self,
        edge_ids: &HashSet<usize>,
        node_ids: &HashSet<u32>,
    ) {
        let lanes = &mut self.transit_network.lane_system;
        self.agents
            .invalidate_lane_ids_for_edges(edge_ids, lanes, &self.region_graph);
        let node_count = self.region_graph.node_count();
        lanes.retire_node_lanes(
            node_ids
                .iter()
                .map(|&node| node as usize)
                .filter(|&node| node >= node_count),
        );
        lanes.rebuild_edges_incremental(&mut self.region_graph, edge_ids);
        self.agents
            .reattach_invalidated_lanes_for_edges(edge_ids, lanes, &self.region_graph);
    }

    // The rebuilt lanes of `edge_ids`' closure have new ids, so the entrances fronting them are
    // derived again, as the commit derives its own; a cache that was already stale waits for
    // the next frame's repair. `O(buildings / P)` for the scan, `O(changed / P)` for the
    // derivation.
    fn derive_entrances_along(&mut self, edge_ids: &HashSet<usize>) {
        let lanes = &self.transit_network.lane_system;
        let allocator = &mut self.allocator;
        if !allocator.entrances_dirty && allocator.entrances.len() == allocator.buildings.len() {
            let closure =
                LaneSystem::incremental_rebuild_edge_closure(&self.region_graph, edge_ids);
            let buildings = &allocator.buildings;
            let changed: Vec<usize> = crate::thread_pools::install(|| {
                (0..buildings.len())
                    .into_par_iter()
                    .filter(|&index| buildings[index].fronts_any(&closure))
                    .collect()
            });
            allocator.rebuild_entrances_of(&changed, &self.region_graph, lanes);
        }
    }

    // An in-place edit that moves a road without taking one away (the border connection's
    // lengthening, `ROAD-122`), in its undo's order: the lanes of `edge_ids`' closure rebuilt
    // with the agents on them carried, then the doors on the lifted lanes. The roadbed compiles
    // in the lift; its terrain changes are left to the edit's publication.
    pub(super) fn rebuild_in_place_edit_locally(
        &mut self,
        edge_ids: &HashSet<usize>,
        node_ids: &HashSet<u32>,
    ) {
        self.rebuild_lanes_locally(edge_ids, node_ids);
        self.place_doors_on_lifted_lanes(edge_ids, &[]);
    }

    // Lifts the rebuilt lanes onto the roadbed (compiling it when it is dirty) before the
    // entrances sample their kerbs on them and the doors' lists walk them: a later derivation
    // (a removal's entrance cache rebuild, a load) reads them lifted (`PARK-16`). Then the
    // entrances along `edge_ids`' closure, the attachments (with `fronting`, the buildings of
    // edges an undo took away) and the doors' lists. The command's publication then compiles
    // and lifts nothing.
    fn place_doors_on_lifted_lanes(&mut self, edge_ids: &HashSet<usize>, fronting: &[usize]) {
        self.transit_network
            .sync_new_lane_heights(&self.region_graph);
        self.derive_entrances_along(edge_ids);
        // Buildings first: a split moved them onto an edge the restore took away, and their
        // lots, kerb blockers and door lists are read from that attachment (`PARK-10`).
        let cache_current = self.entrance_cache_current();
        let lots = self.prepare_cell_lots_internal();
        self.repair_commit_entrances(edge_ids, cache_current, &lots, fronting);
        self.reconcile_parking_frontages(&edge_ids.iter().copied().collect());
    }

    // A dense terrain restore resets every road product, so its lanes rebuild whole. The rebuild
    // renumbers every lane, so agents' lane ids are carried over by identity.
    fn rebuild_all_lanes_keeping_agents(
        &mut self,
        topology_scope: Option<&(HashSet<usize>, HashSet<u32>)>,
    ) {
        let lane_identities = self
            .agents
            .capture_lane_identities(&self.transit_network.lane_system);
        self.transit_network
            .lane_system
            .rebuild(&mut self.region_graph);
        self.agents
            .restore_lane_identities(&lane_identities, &self.transit_network.lane_system);
        // So does every entrance's: the next frame derives them again.
        self.allocator.entrances_dirty = true;
        if let Some((edge_ids, _)) = topology_scope {
            self.agents.reattach_invalidated_lanes_for_edges(
                edge_ids,
                &self.transit_network.lane_system,
                &self.region_graph,
            );
        }
    }

    fn reset_network_render_state(&mut self) {
        self.transit_network.roadbed.clear();
        self.road_terrain_inputs.note_all();
        self.terrain_dirty = true;
        self.mark_network_render_dirty();
    }

    // Undo restores the graph. The roadbed swaps back the pieces the edit's install replaced
    // when nothing rebuilt them since (`ROAD-68-E`), so it holds the pre-edit pieces themselves;
    // otherwise it rebuilds the restored owners' pieces from the restored graph. With the edit's
    // graded record the restored roadbed is published now and the graded tiles staged from the
    // kept ones (`TERRAIN-07-E`). `fronting` is an undo's: the buildings that fronted the edges
    // it restored. An undo publishes a rebuilt roadbed now, lifts its restored lanes onto it,
    // then derives their entrances, repairs the attachments and publishes the doors' lists
    // (`PARK-16`). A staged rollback has no `fronting`, its journal having put the buildings
    // back already, and rebuilt no lane.
    fn reset_local_network_render_state(
        &mut self,
        edge_ids: &HashSet<usize>,
        node_ids: &HashSet<u32>,
        restore: Option<&crate::simulation::network::roadbed::RoadbedRestore>,
        graded: Option<crate::nodes::sim::core::GradedUndo>,
        fronting: Option<&[usize]>,
    ) {
        let before = graded
            .as_ref()
            .map(|_| self.transit_network.roadbed.snapshot());
        let roadbed = &mut self.transit_network.roadbed;
        match restore.filter(|restore| roadbed.can_restore(restore)) {
            Some(restore) => roadbed.restore(restore),
            None => self
                .transit_network
                .mark_surface_dirty_from_sets(edge_ids, node_ids),
        }
        if let (Some(before), Some(graded)) = (before, graded) {
            self.publish_network_surface(false, None);
            self.restage_graded_tiles_for_undo(&before, graded);
        }
        if let Some(fronting) = fronting {
            // An undo publishes the restored roadbed now when it rebuilt the pieces (its record
            // kept none, or they were rebuilt since), then places the doors on the lanes it
            // restored, lifted onto it (`PARK-16`).
            if !self.transit_network.roadbed.is_current() {
                self.publish_network_surface(false, None);
            }
            self.place_doors_on_lifted_lanes(edge_ids, fronting);
        } else if self.transit_network.roadbed.is_current() {
            // A staged rollback's cached surface restore reconciles now; its dirty fallback is
            // compiled by the rollback's surface publication and its bays reconciled by the
            // road tool's publication.
            self.reconcile_parking_frontages(&edge_ids.iter().copied().collect());
        }
        self.terrain_dirty = true;
        self.mark_local_network_render_dirty();
    }

    // A road edit's taken buildings (`PARCEL-10`), the journals of an undo group in removal
    // order: the newest passes a bulldoze's checks against the city as it stands; each older one
    // was captured before the next removal of the same edit or of a later stroke of its batch,
    // with nothing placed or removed between (a batch's strokes place nothing; a removal between
    // breaks the chain), so its stores' counts are the next one's plus what its removal took,
    // which is checked as a chain. A refusal is logged with its reason, which it returns (`None`
    // when the chain passes). O(journals) beside the newest's check.
    fn taken_buildings_refusal(&self, journals: &[&BuildingRemovalUndo]) -> Option<UndoRefusal> {
        let newest = journals.last()?;
        if !self.can_restore_building_removal_undo(newest) {
            crate::debug_log!(
                "road",
                "road_take_undo_refused taken={}: the newest journal does not match the city (day {} now {}, buildings {} expected {})",
                journals.len(),
                newest.day_index,
                self.time.day_index,
                self.allocator.buildings.len(),
                newest.original_building_count - 1
            );
            return Some(if newest.day_index != self.time.day_index {
                UndoRefusal::NextDay
            } else {
                UndoRefusal::RoadTakeChanged
            });
        }
        let broken = journals.windows(2).position(|pair| {
            let (older, next) = (pair[0], pair[1]);
            !(older.day_index == next.day_index
                && older.original_building_count == next.original_building_count + 1
                && older.original_household_count == next.original_household_count
                && older.original_agent_count
                    == next.original_agent_count + older.removed_carriers.len())
        });
        if let Some(at) = broken {
            crate::debug_log!(
                "road",
                "road_take_undo_refused taken={}: buildings were placed or removed between removals {} and {}",
                journals.len(),
                at,
                at + 1
            );
        }
        broken.map(|_| UndoRefusal::RoadTakeChanged)
    }

    fn can_restore_building_removal_undo(&self, undo: &BuildingRemovalUndo) -> bool {
        if undo
            .cell_lot
            .as_ref()
            .is_some_and(|lot| !self.zoning.can_restore_cell_lot_removal_undo(lot))
        {
            return false;
        }
        if undo.day_index != self.time.day_index
            || undo.original_building_count == 0
            || undo.building_idx >= undo.original_building_count
            || self.allocator.buildings.len().saturating_add(1) != undo.original_building_count
            || self.allocator.building_ref_revision != undo.expected_post_building_ref_revision
            || self
                .agents
                .agents
                .len()
                .saturating_add(undo.removed_carriers.len())
                != undo.original_agent_count
            || self.households.households.len() != undo.original_household_count
            // Freight keeps moving while the bulldoze waits (`SIM-02-J`): the shipments the
            // undo restores must still be gone, and request failures restore by key.
            || undo
                .logistics
                .shipments
                .iter()
                .any(|shipment| self.logistics.shipment_index(shipment.id).is_some())
        {
            return false;
        }

        let expected_site_count =
            undo.original_site_count - usize::from(undo.building_idx < undo.original_site_count);
        if self.allocator.building_sites.len() != expected_site_count {
            return false;
        }

        let last_building_idx = undo.original_building_count - 1;
        // Field resizing does not change building identities. Reject an older demolition
        // inverse if its swap-moved field was edited, rather than overwrite that newer shape.
        let expected_moved_field = undo
            .field_sites
            .iter()
            .find(|site| {
                undo.building_idx != last_building_idx && site.building_idx == last_building_idx
            })
            .map(|site| (&site.resource_id, &site.polygon_world));
        let current_moved_field = self
            .agriculture
            .site_for_building(undo.building_idx)
            .map(|site| (&site.resource_id, &site.polygon_world));
        if current_moved_field != expected_moved_field {
            return false;
        }
        if !undo
            .buildings
            .iter()
            .any(|(idx, _)| *idx == undo.building_idx)
            || (undo.building_idx < last_building_idx
                && !undo
                    .buildings
                    .iter()
                    .any(|(idx, _)| *idx == last_building_idx))
            || undo
                .buildings
                .iter()
                .any(|(idx, _)| *idx >= undo.original_building_count)
        {
            return false;
        }

        if undo.building_idx < undo.original_site_count {
            let last_site_idx = undo.original_site_count - 1;
            if !undo.sites.iter().any(|(idx, _)| *idx == undo.building_idx)
                || (undo.building_idx < last_site_idx
                    && !undo.sites.iter().any(|(idx, _)| *idx == last_site_idx))
                || undo
                    .sites
                    .iter()
                    .any(|(idx, _)| *idx >= undo.original_site_count)
            {
                return false;
            }
        }

        // Parcel and field authoring need not add history entries or change building IDs.
        // Recheck current land owners before restoring either the lot or its larger field.
        if let Some((_, site)) = undo.sites.iter().find(|(idx, _)| *idx == undo.building_idx) {
            let footprint = PolygonFootprint::new(&site.lot_footprint_world);
            let explicit_site = undo
                .buildings
                .iter()
                .any(|(idx, building)| *idx == undo.building_idx && building.parcel_id.is_none());
            if self.allocator.field_clearance.overlaps(&footprint, None)
                || self.allocator.extraction_clearance.overlaps(&footprint, None)
                || (explicit_site && self.zoning.overlaps_reservation(&footprint))
            {
                return false;
            }
        }
        if let Some(field) = undo
            .field_sites
            .iter()
            .find(|field| field.building_idx == undo.building_idx)
        {
            let footprint = PolygonFootprint::new(&field.polygon_world);
            if self.allocator.field_clearance.overlaps(&footprint, None)
                || self.allocator.extraction_clearance.overlaps(&footprint, None)
                || self.zoning.overlaps_reservation(&footprint)
            {
                return false;
            }
        }

        let current_agent_count = self.agents.agents.len();
        if undo
            .removed_carriers
            .iter()
            .enumerate()
            .any(|(offset, (idx, _))| {
                *idx > current_agent_count + offset || *idx >= undo.original_agent_count
            })
            || undo
                .removed_carriers
                .windows(2)
                .any(|pair| pair[0].0 >= pair[1].0)
            || undo
                .agents
                .iter()
                .any(|(idx, _)| *idx >= undo.original_agent_count)
            || undo
                .households
                .records
                .iter()
                .any(|(idx, _, _)| *idx >= undo.original_household_count)
        {
            return false;
        }

        true
    }

    // `repairs_entrances`: a building bulldoze's undo (`PARCEL-65`, C10). A road edit's undo
    // passes false: the road restore's repair that follows has the building in its `fronting`
    // and rebuilds the stale cache once.
    fn restore_building_removal_undo(&mut self, undo: BuildingRemovalUndo, repairs_entrances: bool) {
        self.treasury.balance -= undo.treasury_refund;
        let building_idx = undo.building_idx;
        let last_idx = undo.original_building_count - 1;
        let mut buildings = undo.buildings.into_iter().collect::<BTreeMap<_, _>>();
        let removed_building = buildings
            .remove(&building_idx)
            .expect("building undo journal was prevalidated");
        let removed_parcel_id = removed_building.parcel_id;
        // The building returns to its old dense slot with a new handle; the building it
        // displaces keeps its handle at the end of the store. A site still under construction
        // completes at its saved deadline, or at the next slot once that has passed.
        let handle = self
            .allocator
            .building_handles
            .insert_displacing(building_idx, self.allocator.buildings.len());
        if removed_building.is_under_construction() {
            self.allocator
                .pending_construction
                .push((handle, removed_building.construction_complete_slot));
        }
        if building_idx < last_idx {
            let moved_building = buildings
                .remove(&last_idx)
                .expect("moved building undo record was prevalidated");
            self.allocator.buildings.push(moved_building);
            self.allocator.buildings[building_idx] = removed_building;
        } else {
            self.allocator.buildings.push(removed_building);
        }
        for (idx, building) in buildings {
            if let Some(target) = self.allocator.buildings.get_mut(idx) {
                *target = building;
            }
        }
        // The store changed under the zone index: a site part a query readied since the
        // removal (`ALLOC-05`) is stale too until the rebuild below.
        self.allocator.mark_index_stale();

        if building_idx < undo.original_site_count {
            let last_site_idx = undo.original_site_count - 1;
            let mut sites = undo.sites.into_iter().collect::<BTreeMap<_, _>>();
            let removed_site = sites
                .remove(&building_idx)
                .expect("building-site undo journal was prevalidated");
            let moved_site = (building_idx < last_site_idx).then(|| {
                sites
                    .remove(&last_site_idx)
                    .expect("moved building-site undo record was prevalidated")
            });
            self.allocator
                .restore_removed_site_client(building_idx, removed_site, moved_site);
        }
        if self.allocator.building_sites.len() != undo.original_site_count {
            self.allocator
                .rebuild_building_site_clients(self.zoning.config.zone_cell_m);
        } else {
            self.allocator.recompute_max_site_radius_m();
        }

        if building_idx < last_idx {
            let inverse = HashMap::from([(building_idx, last_idx)]);
            self.agents.remap_building_indices(&inverse);
            self.households.remap_building_indices(&inverse);
            self.logistics.remap_building_indices(&inverse);
            // A zoning lot's claim follows the moved building; land of the parcel system has no
            // claim to remap.
            if let Some(lot) = self.allocator.buildings[last_idx].parcel_id.zoning() {
                self.zoning
                    .remap_parcel_occupancy(lot.raw(), building_idx, last_idx);
            }
        }
        self.resource_extraction
            .restore_sites_after_building_removal_undo(
                building_idx,
                last_idx,
                undo.extractor_sites,
                &mut self.allocator,
            );
        // Only the removed field changes land coverage. The swap-moved field keeps its
        // polygon, so restoring its owner index must not invalidate distant cells or plants.
        let restored_field_bounds = undo
            .field_sites
            .iter()
            .find(|site| site.building_idx == building_idx)
            .and_then(|site| super::editing::polygon_world_bounds(&site.polygon_world));
        self.agriculture.restore_sites_after_building_removal_undo(
            building_idx,
            last_idx,
            undo.field_sites,
            &mut self.allocator,
        );
        if let Some(bounds) = restored_field_bounds {
            self.zoning.mark_cell_lots_dirty(
                crate::simulation::zoning::cells::CellBounds::from_points(
                    [bounds.0, bounds.1].map(|p| glam::DVec2::new(f64::from(p.x), f64::from(p.y))),
                ),
            );
            self.invalidate_vegetation_over(bounds);
        }

        // Each carrier returns to its old dense slot with a new handle; the agent it displaces
        // keeps its handle at the end of the store.
        let mut restored_carriers = Vec::with_capacity(undo.removed_carriers.len());
        for (carrier_idx, mut carrier) in undo.removed_carriers {
            carrier.parking_trip.prepare_route_buffer(&mut carrier.current_path);
            let current_len = self.agents.agents.len();
            let handle = self
                .agents
                .handles
                .insert_displacing(carrier_idx, current_len);
            restored_carriers.push((carrier.freight_shipment_id, handle));
            if carrier_idx == current_len {
                self.agents.agents.push(carrier);
                continue;
            }
            let mut moved = self
                .agents
                .agents
                .get(carrier_idx)
                .expect("restored carrier slot")
                .to_owned();
            moved.parking_trip.prepare_route_buffer(&mut moved.current_path);
            self.agents.agents.push(moved);
            self.agents.agents.replace(carrier_idx, carrier);
        }
        for (agent_idx, mut agent) in undo.agents {
            agent.parking_trip.prepare_route_buffer(&mut agent.current_path);
            self.agents.agents.replace(agent_idx, agent);
            // A restored row may stand where its leg ends with no step to note it (`PERF-40`).
            self.agents.note_trip_arrival_outside_tick(agent_idx);
        }
        // Restored records and the agents they displaced changed slots directly.
        self.agents.rebuild_household_members();
        self.agents.rebuild_parking_work();
        self.agents.invalidate_lane_bucket_snapshot();

        self.households.restore_building_undo(undo.households);
        let restored_shipments = self.logistics.restore_building_undo(undo.logistics);
        for (shipment_id, handle) in restored_carriers {
            self.logistics.rebind_carrier(shipment_id, handle);
        }
        // Their trip events may have fired while they were removed (`SIM-02-J`).
        self.resume_restored_freight(&restored_shipments);
        self.register_service_input_capacity(building_idx);
        if let Some(lot) = undo.cell_lot {
            self.zoning.restore_cell_lot_removal_undo(lot);
        }
        // A zoning lot's claim comes back; a built parcel comes back under its id, its block's
        // release taken back (the book is adopted: undo adopts first, and the removal's
        // release was told then); the building's land is told again under its new handle.
        if let Some(lot) = removed_parcel_id.zoning() {
            self.zoning.restore_parcel_occupancy(lot.raw(), building_idx);
        }
        if let Some((id, record, site)) = undo.built_parcel {
            let released = undo.released_from.as_deref();
            let land = record.polygon.clone();
            self.parcels.restore_built(id, record, site, released);
            self.allocator.index_built_land(id, handle, &land);
        }
        self.allocator.land_noted.push(handle);

        self.allocator.rebuild_zone_index();
        self.allocator.dirty = true;
        self.allocator.dirty_index = false;
        self.allocator.entrances_dirty = true;
        self.allocator.bump_building_ref_revision();
        self.allocator.entrance_ref_revision = self.allocator.entrance_ref_revision.wrapping_add(1);
        let handle = self.allocator.building_handles.handle(building_idx);
        if repairs_entrances {
            self.repair_entrances_after_edit(&HashSet::new(), &[building_idx]);
        }
        self.allocator.parking_site_changes.push(handle);
        // Its paving is back: it and the sites it touches plan their edges again (`RENDER-83`).
        let bounds = undo
            .dirty_bounds
            .map(|(min_x, min_z, max_x, max_z)| [min_x, min_z, max_x, max_z]);
        self.mark_lot_edge_sites(&[handle], bounds);
        self.publish_parking_sites();
        if let Some(bounds) = undo.dirty_bounds {
            self.mark_building_site_terrain_dirty_bounds(bounds);
            // The restored client above records no site change, so the journal's records never
            // see this ground come back.
            let (min_x, min_z, max_x, max_z) = bounds;
            let ground = [[min_x, min_z, max_x, max_z].map(f64::from)];
            let reach = crate::simulation::terrain::graded::GRADED_CHANGE_REACH_M;
            self.invalidate_parked_ground(ground, reach);
            self.mark_lot_edge_ground_near(ground, reach);
        }
        // The bulldoze took the yard's hedge with it; restoring the building lays it again,
        // skipping whatever of it still stands. Its removal first, as every path that lays a
        // yard again queues it (`PARCEL-53`): the entrance rebuild above has already queued the
        // border of a house whose attachment or front verges it derived again, and a border
        // laid over its own record plans its rows against its own corners, a second row at
        // another pitch beside the first. With no record the removal does nothing.
        self.allocator
            .queue_border_again(building_idx, self.zoning.config.zone_cell_m);
        // The yards beside its land first (round YD3): a shop's paving that reached the line
        // while it was gone stops short of its hedge before the hedge is laid.
        self.publish_pending_yards();
        crate::nodes::simulation_node::vegetation_api::publish_yards(self);
        self.transit_network.flow_fields.mark_all_dirty();
        self.terrain_dirty = true;
    }
}

#[cfg(test)]
mod tests;
