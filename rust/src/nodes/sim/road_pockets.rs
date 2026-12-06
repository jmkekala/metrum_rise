// SPDX-License-Identifier: GPL-3.0-or-later

//! The turn pocket edit (`ROAD-95`, PLAN-R5 2.5) on the cross-section edit's transaction shape
//! (`ROAD-80`, `ROAD-74`): the plan ([`PocketPlan`]) is applied to the graph, the junction, the
//! transition and the base road's far node are laid out again, their closure is compiled into a
//! scratch roadbed (plotted land, the zoned land it takes, steepened profiles, node pieces) and
//! the graph is put back; a pocket that widens the road is also checked against water and the
//! curve radius on its carriageway's own axis (D17: the offset polyline, exact on both sides).
//! The preview is that check, so the verdict is the commit's (D11). The commit applies the plan
//! again, takes the zoned land the pocket newly covers (`ZONE-10`), moves the surviving
//! buildings and occupancy of the pair (journaled), rebuilds lanes, cars and entrances locally
//! and pushes the check's checkpoint with the dependents journal and the erased paint as its
//! undo record. The check is `O(edge points + closure pieces)`; the commit adds `O(the pair's
//! buildings + occupancy + local lanes)` and the undo's parallel `O(A / P + B / P)` membership
//! passes. Nothing here runs per tick.

use super::core::{
    RoadEditSite, RoadLandSource, RoadLandTake, RoadRejection, SimCore, SimulationRuntimeSnapshot,
    SimulationSnapshot, TriedGraphEdit,
};
use crate::debug_log;
use crate::simulation::network::graph::RegionGraphUndoDelta;
use crate::simulation::zoning::CellPaintUndo;
use crate::simulation::network::graph::{Edge, RegionGraph};
use crate::simulation::network::pockets::{
    PocketApplied, PocketDependentsUndo, PocketEndView, PocketPlan, PocketRequest, PocketState,
    migrate_pocket_dependents,
};
use crate::simulation::network::road_types::cost::BUILD_COST_PER_M;
use crate::simulation::network::road_types::{RoadAttributes, RoadCrossSection};
use crate::simulation::network::roadbed::{EdgeEnd, widest_side_band_width_m};
use crate::simulation::network::types::{EdgeClass, TransitFlags, TransitType};
use crate::simulation::network::validate::{
    RoadGeometryLimits, RoadGeometryTier, RoadGeometryViolation, centreline, validate_edge,
};
use godot::prelude::Vector3;
use std::collections::HashSet;

/// What an accepted pocket edit charges and takes, for the Junction window's Apply label and
/// highlight.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PocketVerdict<B = usize> {
    /// The build cost of the pair after the edit less before it, floored at 0 (D14: the
    /// in-place rule, never refunded).
    pub(crate) cost_delta: f64,
    /// The zoned land the pocket takes (`ZONE-10`): its buildings and lots.
    pub(crate) take: RoadLandTake<B>,
}

/// How far out along an arm the Junction window reads the direction it comes from (round R5c2).
const ARM_BEARING_RUN_M: f32 = 20.0;

/// One road arm of a junction as the Junction window's Turn pockets section lists it (`ROAD-95`,
/// round R5c2): its end at the junction, the direction it comes from and the road it belongs to.
pub(crate) struct JunctionPocketArm {
    /// The arm's edge at the junction (a pocket edge when the arm has a pocket).
    pub(crate) edge: usize,
    /// Its end at the junction.
    pub(crate) end: EdgeEnd,
    /// The bearing from the junction to the arm's point [`ARM_BEARING_RUN_M`] out along it (or
    /// its far end), degrees clockwise from north (-Z) in `[0, 360)`.
    pub(crate) bearing_deg: f32,
    /// The pocket query's view of this end ([`PocketEndView::of`]).
    pub(crate) view: PocketEndView,
    /// The road's cross-section without its pocket, its speed (km/h) and street lights: what
    /// the window names the road by.
    pub(crate) base: (RoadCrossSection, u16, bool),
}

/// A locally tried edit, restored after checking and ready for application.
pub(crate) struct TriedPocket<B = usize> {
    /// Original local graph state for rollback and undo.
    pub(crate) checkpoint: RegionGraphUndoDelta,
    take: RoadLandTake<B>,
    /// Validated edit to replay on the authoritative graph.
    pub(crate) plan: PocketPlan,
    /// Edges in the checked geometry closure.
    pub(crate) edges: HashSet<usize>,
    /// Nodes whose geometry must be laid out again.
    pub(crate) nodes: HashSet<u32>,
    verdict: PocketVerdict<B>,
}

impl SimCore {
    /// The turn pocket at end `end` of road `edge_id` (or reached through its transition), if
    /// any. `O(degree)`.
    pub(crate) fn get_road_pocket_internal(
        &self,
        edge_id: i32,
        end: EdgeEnd,
    ) -> Option<PocketState> {
        let edge = usize::try_from(edge_id)
            .ok()
            .filter(|&edge| edge < self.region_graph.edge_count())?;
        PocketState::find(&self.region_graph, edge, end)
    }

    /// The Junction window's Turn pockets rows at `node_id` (`ROAD-95`, round R5c2): one
    /// [`JunctionPocketArm`] per car road arm with a lane into the junction (an arm without one
    /// has no approach to take a pocket), clockwise from north by
    /// [`JunctionPocketArm::bearing_deg`] (ties: edge id, then the start end first). A pocket
    /// edge arm has its pocket end here. Empty for a lane transition node (a pocket's own,
    /// edited from its junction) or an id that is not a node. `O(degree + arm points)`,
    /// allocating: a UI query.
    pub(crate) fn junction_pocket_arms_internal(&self, node_id: u32) -> Vec<JunctionPocketArm> {
        let graph = &self.region_graph;
        if node_id as usize >= graph.node_count() {
            return Vec::new();
        }
        let node = graph.get_valid_node(node_id);
        if graph.is_lane_transition(node) {
            return Vec::new();
        }
        let mut arms: Vec<JunctionPocketArm> = graph
            .node_adjacency(node)
            .iter()
            .flat_map(|&edge| [(edge, EdgeEnd::Start), (edge, EdgeEnd::End)])
            .filter(|&(edge, end)| is_car_approach(graph, edge, end, node))
            .filter_map(|(edge, end)| {
                let view = PocketEndView::of(graph, edge, end)?;
                debug_assert_eq!(view.junction, node, "an arm's pocket end is its junction");
                Some(JunctionPocketArm {
                    edge,
                    end,
                    bearing_deg: bearing_out(&view.road),
                    base: base_section(graph.edge(edge)),
                    view,
                })
            })
            .collect();
        arms.sort_by(|a, b| {
            a.bearing_deg
                .total_cmp(&b.bearing_deg)
                .then(a.edge.cmp(&b.edge))
                .then((a.end == EdgeEnd::End).cmp(&(b.end == EdgeEnd::End)))
        });
        arms
    }

    /// Gives a road end the turn pocket `request` asks for, resizes or changes its pocket, or
    /// removes it (both roles off), with an undo record (`ROAD-95`). A pocket takes the zoned
    /// land its pieces newly cover as a road stroke does (`ZONE-10`). Returns whether it was
    /// applied; a refused edit ([`Self::preview_road_pocket_internal`]) changes nothing and
    /// leaves its reason in `last_road_rejection`. The caller publishes the rebuilt pieces
    /// ([`Self::finalize_network_render_products`]), as after a crossing toggle. The verdict's
    /// cost is charged outside `benchmark_mode`.
    pub(crate) fn set_road_pocket_internal(&mut self, request: PocketRequest) -> bool {
        self.apply_road_pocket(request, None)
    }

    /// Applies one stroke pocket with the existing rules, deferring shared dependent rebuilds.
    /// Adds its local dirty edges to `dirty`; no graph publication or city membership pass.
    pub(crate) fn set_stroke_pocket_internal(
        &mut self,
        request: PocketRequest,
        dirty: &mut HashSet<usize>,
    ) -> bool {
        self.apply_road_pocket(request, Some(dirty))
    }

    fn apply_road_pocket(
        &mut self,
        request: PocketRequest,
        batch: Option<&mut HashSet<usize>>,
    ) -> bool {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_pending_cell_lots();
        // The take reads the explicit sites through the site index, as a stroke's commit does.
        self.allocator
            .prepare_building_site_query_index(self.config.zone_cell_m);
        let tried = match self.try_pocket_edit(request) {
            Ok(tried) => tried,
            Err(rejection) => {
                debug_log!(
                    "road",
                    "pocket_edit_rejected request={:?} reason={} detail={}",
                    request,
                    rejection.reason,
                    rejection.detail
                );
                self.last_road_rejection = Some(rejection);
                return false;
            }
        };
        let TriedPocket {
            checkpoint,
            take,
            plan,
            edges,
            nodes,
            verdict,
        } = tried;
        let (applied, changed) = self.road_edit_site().apply_pocket_plan(&plan, &nodes);
        let affected: HashSet<usize> = edges
            .into_iter()
            .chain(changed.iter().copied())
            .chain(applied.edges())
            .collect();
        // The frontage moves with the split: the pair's lots and its neighbours' mouths, the
        // region whose paint the take releases (`ZONE-14`).
        let regeneration = self
            .zoning
            .mark_cell_lots_for_roads(&self.region_graph, affected.iter().copied());
        // The land the pocket covers, before the dependents move (its journal then holds only
        // the buildings that stay) and before the lanes rebuild (`ZONE-10`).
        let crate::nodes::sim::editing::TakenLand {
            cells: erased,
            buildings: taken,
        } = self.take_land_for_edit(take, Some(&regeneration));
        let erased_paint = erased.is_some();
        let nodes: HashSet<u32> = nodes.into_iter().chain(applied.transition).collect();
        let dependents = migrate_pocket_dependents(
            &self.region_graph,
            &applied,
            &self.zoning,
            &mut self.allocator,
        );
        self.transit_network
            .mark_surface_dirty_for_nodes(&self.region_graph, &nodes);
        self.transit_network
            .mark_surface_dirty_from_sets(&affected, &HashSet::new());
        // The lanes of the three nodes' arms, the cars on them and the entrances fronting them,
        // as an undo restores them. Godot's main thread runs this edit, and the passes are
        // parallel: shared pool (CODE-17).
        let batched = batch.is_some();
        if let Some(dirty) = batch {
            dirty.extend(affected);
        } else {
            crate::thread_pools::install(|| self.restore_lanes_locally(&affected, &nodes));
        }
        self.push_pocket_undo(checkpoint, dependents, erased);
        self.keep_taken_buildings(taken);
        // The record keeps the charge, which undo refunds (U5).
        if verdict.cost_delta > 0.0 {
            self.charge_undoable_build_cost(verdict.cost_delta);
        }
        // Deferred like a commit's (D7, `ROAD-68-G`).
        if !batched {
            self.schedule_cch_rebuild_of_live_graph();
        }
        self.mark_local_network_render_dirty();
        if batched {
            self.rebuild_network_surface_terrain_internal_with_entrance_rebuild(false);
        }
        if erased_paint {
            self.plan_lots_after_erase();
        }
        true
    }

    /// The commit's verdict on `request` now ([`Self::set_road_pocket_internal`]): its
    /// [`PocketVerdict`] when it would apply it, else why it would refuse it. The commit's own
    /// check, run on the graph and put back (D11). `O(edge points + closure pieces)`.
    pub(crate) fn preview_road_pocket_internal(
        &mut self,
        request: PocketRequest,
    ) -> Result<PocketVerdict, RoadRejection> {
        self.adopt_pending_cell_lots();
        self.try_pocket_edit(request).map(|tried| tried.verdict)
    }

    // The edit's check: the plan's cheap refusals, then the graph edit, whose closure must
    // compile (a junction corner that no longer fits beside the wider arm is
    // `pocket_road_too_short`, PLAN-R5 risk 3), keep clear of plotted land and steepen no
    // profile; a widening pocket's corridor must also keep clear of water and fit its curves.
    // The zoned land it newly covers is its take (`ZONE-10`).
    fn try_pocket_edit(&mut self, request: PocketRequest) -> Result<TriedPocket, RoadRejection> {
        self.road_edit_site().try_pocket_edit(request)
    }

    // The pocket edit's undo record: the graph checkpoint (whole records; the transition and
    // second edge an add appended drop past the original counts), the dependents journal and the
    // paint the land take erased (`ZONE-10`).
    pub(super) fn push_pocket_undo(
        &mut self,
        checkpoint: RegionGraphUndoDelta,
        dependents: PocketDependentsUndo,
        cells: Option<CellPaintUndo>,
    ) {
        self.push_undo_snapshot(SimulationSnapshot {
            roadbed: None,
            graded: None,
            terrain: None,
            water: None,
            trans_graph: Some(checkpoint),
            zoning: None,
            cells,
            alignments: None,
            runtime: Some(SimulationRuntimeSnapshot::RoadDependents(dependents)),
            group: 0,
            charged: 0.0,
            taken: Default::default(),
        });
    }
}

impl<L> RoadEditSite<'_, L> {
    /// Applies the checked plan and lays out its local nodes and transition again.
    /// Returns the topology edit and edges whose profiles changed.
    pub(crate) fn apply_pocket_plan(
        &mut self,
        plan: &PocketPlan,
        nodes: &HashSet<u32>,
    ) -> (PocketApplied, HashSet<usize>) {
        let applied = plan.apply_to_graph(self.graph);
        let nodes: HashSet<u32> = nodes
            .iter()
            .copied()
            .filter(|&node| (node as usize) < self.graph.node_count())
            .chain(applied.transition)
            .collect();
        self.graph.rebuild_intersection_clips_for_nodes(&nodes);
        let mut changed = HashSet::new();
        self.graph
            .finalize_junction_endpoint_profiles(&nodes, Some(self.terrain), &mut changed);
        (applied, changed)
    }

    // Why pocket edge `edge_idx` (applied on the graph) cannot stay, read on its carriageway's
    // axis (D17), whose half-width is exact on both sides: a standard road over water, or a
    // curve tighter than the illegal radius at its width. The land its pieces newly cover is the
    // closure's take (`ZONE-10`). O(points).
    fn pocket_corridor_refusal(&self, edge_idx: usize) -> Option<RoadRejection> {
        let edge = self.graph.edge(edge_idx);
        let axis = edge.carriageway_axis(centreline(edge));
        let half_width_m = edge.width * 0.5 + widest_side_band_width_m(edge);
        if edge.class == EdgeClass::Standard
            && self
                .water
                .road_corridor_overlaps_visible_water(&axis, half_width_m)
        {
            return Some(RoadRejection::new(
                "water_requires_bridge",
                format!("pocket edge {edge_idx} would reach visible water"),
            ));
        }
        let mut violations = Vec::new();
        validate_edge(
            self.graph,
            edge_idx,
            &RoadGeometryLimits::default(),
            &mut violations,
        );
        violations.into_iter().find_map(|violation| match violation {
            RoadGeometryViolation::HorizontalRadius {
                measured,
                limit,
                tier: RoadGeometryTier::Illegal,
                ..
            } => Some(RoadRejection::new(
                "cross_section_too_wide_for_curve",
                format!(
                    "pocket edge {edge_idx} turns at a {measured:.1} m radius; its width needs {limit:.1} m"
                ),
            )),
            _ => None,
        })
    }
}

// Whether end `end` of `edge` is a live car road arm at `node` with a lane into it. `O(1)`.
fn is_car_approach(graph: &RegionGraph, edge: usize, end: EdgeEnd, node: u32) -> bool {
    let record = graph.edge(edge);
    let (at, lanes_in) = match end {
        EdgeEnd::Start => (record.start_node, record.bkw_lanes),
        EdgeEnd::End => (record.end_node, record.fwd_lanes),
    };
    !record.deleted
        && record.primary_type == TransitType::Road
        && record.allowed_types & TransitFlags::CAR != 0
        && lanes_in > 0
        && graph.get_valid_node(at) == node
}

/// Bearing of a junction-outward polyline at the shared arm-label distance, clockwise
/// from north (-Z); zero for a degenerate road. O(points).
pub(crate) fn bearing_out(road: &[Vector3]) -> f32 {
    let Some(&origin) = road.first() else {
        return 0.0;
    };
    let mut out = road.last().copied().unwrap_or(origin);
    let mut run = 0.0;
    for pair in road.windows(2) {
        let step = (pair[1].x - pair[0].x).hypot(pair[1].z - pair[0].z);
        if run + step >= ARM_BEARING_RUN_M {
            out = pair[0].lerp(pair[1], (ARM_BEARING_RUN_M - run) / step);
            break;
        }
        run += step;
    }
    let (east, north) = (out.x - origin.x, origin.z - out.z);
    if east.hypot(north) < 1e-4 {
        return 0.0;
    }
    east.atan2(north).to_degrees().rem_euclid(360.0)
}

// The cross-section, speed (km/h) and street lights `edge` names its road by: a pocket edge's
// without its pocket lanes and with the median they narrowed. `O(1)`.
fn base_section(edge: &Edge) -> (RoadCrossSection, u16, bool) {
    let section = RoadCrossSection {
        fwd_lanes: edge.fwd_lanes - edge.pocket_lanes(true),
        bkw_lanes: edge.bkw_lanes - edge.pocket_lanes(false),
        median: edge.base_median(),
        ..RoadCrossSection::of_edge(edge)
    };
    (
        section,
        RoadAttributes::speed_kmh_of(edge.speed_limit),
        !edge.no_street_lights,
    )
}

impl<L: RoadLandSource> RoadEditSite<'_, L> {
    /// Shared pocket verdict on either the live graph or the road tool's local replica.
    pub(crate) fn try_pocket_edit(
        &mut self,
        request: PocketRequest,
    ) -> Result<TriedPocket<L::Building>, RoadRejection> {
        let plan = PocketPlan::prepare(&*self.graph, request)
            .map_err(|reason| RoadRejection::new(reason, format!("{request:?}")))?;
        let graph = &*self.graph;
        // The transition an add appends is the next node id; ids past the graph are skipped
        // until it exists.
        let nodes: HashSet<u32> = plan
            .nodes()
            .into_iter()
            .map(|node| graph.get_valid_node(node))
            .chain([graph.node_count() as u32])
            .collect();
        let edges: HashSet<usize> = plan
            .source_edges()
            .into_iter()
            .chain(
                nodes
                    .iter()
                    .filter(|&&node| (node as usize) < graph.node_count())
                    .flat_map(|&node| graph.node_adjacency(node).iter().copied()),
            )
            .filter(|&edge| !graph.edge(edge).deleted)
            .collect();
        let site = self;
        let cost_before = site.build_cost_of(&plan.source_edges());
        // Any planned pocket is checked: a role added widens the road, a longer body widens more
        // of it.
        let widens = plan.pocket().is_some();
        let mut corridor = None;
        let mut cost_after = 0.0;
        let tried = site.try_graph_edit(&edges, &nodes, &[], |site| {
            let (applied, changed) = site.apply_pocket_plan(&plan, &nodes);
            let pieces: Vec<usize> = applied
                .edges()
                .filter(|&edge| !site.graph.edge(edge).deleted)
                .collect();
            cost_after = site.build_cost_of(&pieces);
            if widens && let Some(pocket_edge) = applied.pocket_edge {
                corridor = site.pocket_corridor_refusal(pocket_edge);
            }
            changed.into_iter().chain(applied.edges()).collect()
        });
        let tried = tried.map_err(|rejection| {
            if rejection.reason == "node_piece_failed" {
                RoadRejection::new("pocket_road_too_short", rejection.detail)
            } else {
                rejection
            }
        });
        if let Some(rejection) = corridor {
            return Err(rejection);
        }
        let TriedGraphEdit { checkpoint, take } = tried?;
        Ok(TriedPocket {
            checkpoint,
            verdict: PocketVerdict {
                cost_delta: (cost_after - cost_before).max(0.0) * BUILD_COST_PER_M,
                take: take.clone(),
            },
            take,
            plan,
            edges,
            nodes,
        })
    }
}
