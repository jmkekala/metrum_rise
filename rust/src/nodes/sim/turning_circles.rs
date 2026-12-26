// SPDX-License-Identifier: GPL-3.0-or-later

//! Placing and removing a turning circle (`ROAD-149`, round CD3a) on the roundabout edit's
//! transaction shape: the plan ([`TurningCirclePlan`]) lengthens the road by the circle's mouth and
//! sets the circle on the graph, both ends of the road are laid out, their closure is compiled into
//! a scratch roadbed and the graph is put back; the preview is that check, so the verdict is the
//! commit's. The commit applies it again, takes the zoned land under the new pieces, moves the
//! road's buildings when it grew at its start (journaled), rebuilds lanes and doors locally and
//! charges the price on the one undo record. `O(arm points + the disc's points + closure pieces +
//! nearby roads)` for the check; the commit adds `O(the road's buildings + local lanes)` and the
//! undo's parallel `O(A / P + B / P)` membership passes. Nothing here runs per tick.

use super::core::{RoadEditSite, RoadLandSource, RoadLandTake, RoadRejection, SimCore, TriedGraphEdit};

use crate::debug_log;
use crate::simulation::network::graph::{RegionGraph, RegionGraphUndoDelta};
use crate::simulation::network::pockets::migrate_arm_trims;
use crate::simulation::network::road_types::cost::BUILD_COST_PER_M;
use crate::simulation::network::roadbed::sole_edge;
use crate::simulation::network::turning_circles::{TurningCirclePlan, circle_lines};
use godot::prelude::Vector3;
use std::collections::HashSet;

/// What an accepted turning circle builds and takes, for the tool's overlay and label; `B` names
/// the buildings as the site's land does ([`RoadLandSource::Building`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TurningCircleVerdict<B = usize> {
    /// What the commit charges: the road's new metres, and the disc's surface as metres of the
    /// same road.
    pub(crate) cost: f64,
    /// The rim of the surface with its fillets, closed over the mouth.
    pub(crate) rim: Vec<Vector3>,
    /// The outer edge of the walk or shoulder round it, closed over the mouth.
    pub(crate) walk: Vec<Vector3>,
    /// The zoned land the edit takes: its buildings and lots.
    pub(crate) take: RoadLandTake<B>,
}

/// One tried circle: its undo checkpoint, the plan, the closure and the verdict.
pub(crate) struct TriedTurningCircle<B = usize> {
    checkpoint: RegionGraphUndoDelta,
    plan: TurningCirclePlan,
    edges: HashSet<usize>,
    nodes: HashSet<u32>,
    verdict: TurningCircleVerdict<B>,
}

impl<B> TriedTurningCircle<B> {
    /// The verdict of the tried edit.
    pub(crate) fn verdict(self) -> TurningCircleVerdict<B> {
        self.verdict
    }
}

impl SimCore {
    /// Places a turning circle of `diameter_m` at road end `node`, with one undo record. Returns
    /// whether it was applied; a refused edit ([`RoadEditSite::try_turning_circle`]) changes
    /// nothing and leaves its reason in `last_road_rejection`. The caller publishes the rebuilt
    /// pieces ([`Self::finalize_network_render_products`]). The price is charged outside
    /// `benchmark_mode`, and undo gives it back.
    pub(crate) fn place_turning_circle_internal(&mut self, node: u32, diameter_m: f32) -> bool {
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_book_and_seal_take();
        // The take reads the explicit sites through the site index, as a stroke's commit does.
        self.allocator
            .prepare_building_site_query_index(self.config.zone_cell_m);
        let tried = match self.road_edit_site().try_turning_circle(node, diameter_m) {
            Ok(tried) => tried,
            Err(rejection) => {
                debug_log!(
                    "road",
                    "turning_circle_rejected node={node} diameter={diameter_m} reason={} detail={}",
                    rejection.reason,
                    rejection.detail
                );
                self.last_road_rejection = Some(rejection);
                return false;
            }
        };
        let TriedTurningCircle {
            checkpoint,
            plan,
            mut edges,
            nodes,
            verdict,
        } = tried;
        edges.extend(self.road_edit_site().apply_turning_circle(&plan, &nodes));
        // The land under the disc and the growth, before the road's dependents move.
        let crate::nodes::sim::editing::TakenLand { buildings: taken } =
            self.take_land_for_edit(verdict.take);
        let growth = plan.growth(&self.region_graph);
        let dependents = migrate_arm_trims(
            &self.region_graph,
            &[growth],
            self.config.zone_cell_m,
            &mut self.allocator,
        );
        self.push_pocket_undo(checkpoint, dependents);
        self.keep_taken_buildings(taken);
        // The record keeps the charge, which undo refunds (U5).
        if verdict.cost > 0.0 {
            self.charge_undoable_build_cost(verdict.cost);
        }
        self.publish_circle_edit(&edges, &nodes);
        true
    }

    /// The commit's verdict on a circle of `diameter_m` at `node` now
    /// ([`Self::place_turning_circle_internal`]), run on the live graph and put back; the tool's
    /// hover runs it on the road tool's context instead. Tests compare the two.
    #[cfg(test)]
    pub(crate) fn preview_turning_circle_internal(
        &mut self,
        node: u32,
        diameter_m: f32,
    ) -> Result<TurningCircleVerdict, RoadRejection> {
        self.adopt_book_and_seal_take();
        self.road_edit_site()
            .try_turning_circle(node, diameter_m)
            .map(TriedTurningCircle::verdict)
    }

    /// Clears the turning circle at `node`, one undo record: its road keeps its length and ends
    /// in a plain cap where the disc's middle was. A refused removal changes nothing and leaves its
    /// reason in `last_road_rejection`. `O(the road's closure)`, plus the undo's membership passes.
    pub(super) fn bulldoze_turning_circle(&mut self, node: u32) -> bool {
        let graph = &self.region_graph;
        let edge = sole_edge(graph, node, None);
        let Some(edge) = edge.filter(|_| graph.node(node).turning_circle.is_some()) else {
            return false;
        };
        let nodes = ends_of(graph, edge);
        let mut edges = live_edges_at(graph, &nodes);
        self.allocator
            .prepare_building_site_query_index(self.config.zone_cell_m);
        let tried = self
            .road_edit_site()
            .try_graph_edit(&edges, &nodes, &[], |site| site.apply_circle(node, None, &nodes));
        let TriedGraphEdit { checkpoint, take } = match tried {
            Ok(tried) => tried,
            Err(rejection) => {
                debug_log!(
                    "road",
                    "turning_circle_removal_rejected node={node} reason={} detail={}",
                    rejection.reason,
                    rejection.detail
                );
                self.last_road_rejection = Some(rejection);
                return false;
            }
        };
        edges.extend(self.road_edit_site().apply_circle(node, None, &nodes));
        let crate::nodes::sim::editing::TakenLand { buildings: taken } =
            self.take_land_for_edit(take);
        self.push_network_undo_delta(checkpoint);
        self.keep_taken_buildings(taken);
        self.publish_circle_edit(&edges, &nodes);
        true
    }

    // Rebuilds what stands on the edit's `edges` and `nodes`: their pieces, their lanes with the
    // agents on them, the doors and driveways along them, the routes. The road grew or shrank in
    // place, as a border connection's does. Godot's main thread runs this edit, and the passes are
    // parallel: shared pool (CODE-17).
    fn publish_circle_edit(&mut self, edges: &HashSet<usize>, nodes: &HashSet<u32>) {
        self.transit_network.mark_surface_dirty_from_sets(edges, nodes);
        crate::thread_pools::install(|| self.rebuild_in_place_edit_locally(edges, nodes));
        // Deferred like a commit's (D7, `ROAD-68-G`).
        self.schedule_cch_rebuild_of_live_graph();
        self.transit_network.flow_fields.mark_all_dirty();
        self.mark_local_network_render_dirty();
        self.terrain_dirty = true;
    }
}

// The valid nodes at both ends of `edge`.
fn ends_of(graph: &RegionGraph, edge: usize) -> HashSet<u32> {
    let edge = graph.edge(edge);
    HashSet::from([edge.start_node, edge.end_node].map(|node| graph.get_valid_node(node)))
}

// The live edges at `nodes`. `O(degree)`.
fn live_edges_at(graph: &RegionGraph, nodes: &HashSet<u32>) -> HashSet<usize> {
    nodes
        .iter()
        .flat_map(|&node| graph.node_adjacency(node).iter().copied())
        .filter(|&edge| !graph.edge(edge).deleted)
        .collect()
}

impl<L: RoadLandSource> RoadEditSite<'_, L> {
    /// The edit's check, the hover's and the commit's: the plan's refusals, then the graph edit
    /// with the map's edge (`turning_circle_off_map`), water (`water_requires_bridge`) and other
    /// roads (`turning_circle_no_room`) judged on it, whose closure must compile (a road too short
    /// for the circle is `turning_circle_no_room` too), keep clear of plotted land and steepen no
    /// profile; the zoned land it newly covers is its take.
    pub(crate) fn try_turning_circle(
        &mut self,
        node: u32,
        diameter_m: f32,
    ) -> Result<TriedTurningCircle<L::Building>, RoadRejection> {
        let plan = TurningCirclePlan::prepare(self.graph, node, diameter_m).map_err(|reason| {
            RoadRejection::new(reason, format!("a circle of {diameter_m} m at node {node}"))
        })?;
        let nodes = HashSet::from([plan.node, plan.far]);
        let edges = live_edges_at(self.graph, &nodes);
        let mut refusal = None;
        let mut cost = 0.0;
        let tried = self.try_graph_edit_with(
            &edges,
            &nodes,
            &[],
            |site| {
                let changed = site.apply_turning_circle(&plan, &nodes);
                refusal = site.circle_refusal(&plan);
                cost = site.graph.edge(plan.edge).cost_weight()
                    * plan.built_m(site.graph)
                    * BUILD_COST_PER_M;
                changed
            },
            |graph, _| circle_lines(graph, plan.node),
        );
        if let Some(refusal) = refusal {
            return Err(refusal);
        }
        let (TriedGraphEdit { checkpoint, take }, [rim, walk]) = tried.map_err(|rejection| {
            if rejection.reason == "node_piece_failed" {
                RoadRejection::new("turning_circle_no_room", rejection.detail)
            } else {
                rejection
            }
        })?;
        Ok(TriedTurningCircle {
            checkpoint,
            plan,
            edges,
            nodes,
            verdict: TurningCircleVerdict {
                cost,
                rim,
                walk,
                take,
            },
        })
    }
}

impl<L> RoadEditSite<'_, L> {
    // Applies the plan and lays out both ends of its road. Returns the edges whose profiles changed.
    fn apply_turning_circle(
        &mut self,
        plan: &TurningCirclePlan,
        nodes: &HashSet<u32>,
    ) -> HashSet<usize> {
        plan.apply(self.graph);
        self.apply_circle(plan.node, Some(plan.radius_m), nodes)
    }

    // Sets or clears the circle at `node` and lays out `nodes`, both ends of its road: the far
    // end's arm has another budget, and the profile solve pins their arms up to the mouths.
    // Returns the edges whose profiles changed.
    fn apply_circle(
        &mut self,
        node: u32,
        radius_m: Option<f32>,
        nodes: &HashSet<u32>,
    ) -> HashSet<usize> {
        self.graph.set_turning_circle(node, radius_m);
        self.graph.rebuild_intersection_clips_for_nodes(nodes);
        let mut changed = HashSet::new();
        self.graph
            .finalize_junction_endpoint_profiles(nodes, Some(self.terrain), &mut changed);
        changed
    }

    // Why the applied plan cannot stand where it is: past the map's edge, over water, or on
    // another road. The land under it is the closure's take. `O(log E + nearby roads x points)`.
    fn circle_refusal(&self, plan: &TurningCirclePlan) -> Option<RoadRejection> {
        let corridors = plan.corridors(self.graph);
        let (half_x, half_z) = self.terrain.half_world_extents();
        let ([_, centre], reach_m) = corridors[1];
        if centre.x.abs() + reach_m > half_x || centre.z.abs() + reach_m > half_z {
            return Some(RoadRejection::new(
                "turning_circle_off_map",
                "the circle would reach past the map's edge",
            ));
        }
        let wet = plan.disc_strips(self.graph).chain([corridors[0]]).any(|(points, half_m)| {
            self.water.road_corridor_overlaps_visible_water(&points, half_m)
        });
        if wet {
            return Some(RoadRejection::new(
                "water_requires_bridge",
                "the circle would reach visible water",
            ));
        }
        plan.road_in_the_way(self.graph).map(|edge| {
            RoadRejection::new("turning_circle_no_room", format!("edge {edge} is in the way"))
        })
    }
}
