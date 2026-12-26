// SPDX-License-Identifier: GPL-3.0-or-later

//! The roundabout edit (`ROAD-62`) on the turn pocket's transaction shape (`ROAD-95`): the plan
//! ([`RoundaboutLayout`]) is checked against water, applied to the graph, the ring nodes and the
//! arms' far nodes are laid out, their closure is compiled into a scratch roadbed (plotted land
//! under the pieces or the island, the zoned land they take, steepened profiles, node pieces) and
//! the graph is put back. The preview is that check, so the verdict is the commit's (D11). The
//! commit applies the plan again, takes the zoned land under the ring and its island
//! (`ZONE-10`), moves the trimmed arms' surviving buildings and occupancy (journaled), rebuilds
//! lanes, cars and entrances locally, pushes the check's checkpoint with the dependents journal
//! and the erased paint as its undo record and charges the ring's build cost. The check is `O(arm points + ring points + closure pieces)`; the
//! commit adds `O(the arms' buildings + occupancy + local lanes)` and the undo's parallel
//! `O(A / P + B / P)` membership passes. Nothing here runs per tick.

use super::core::{RoadEditSite, RoadLandTake, RoadRejection, SimCore, TriedGraphEdit};

use crate::debug_log;
use crate::nodes::sim::core::RoadLandSource;
use crate::simulation::network::graph::{RegionGraph, RegionGraphUndoDelta};
use crate::simulation::network::pockets::{PocketDependentsUndo, migrate_arm_trims};
use crate::simulation::network::road_types::cost::BUILD_COST_PER_M;
use crate::simulation::network::roadbed::{
    LayoutError, NodeError, check_node, sole_edge, visual_roadbed_half_width_m,
};
use crate::simulation::network::turning_circles::{self, circle_at};
use crate::simulation::network::roundabouts::{
    ArmTrim, RoundaboutApplied, RoundaboutLayout, RoundaboutRequest, RoundaboutSite,
    default_diameter_m, ring_walk,
};
use godot::prelude::Vector3;
use std::collections::HashSet;

/// How near a node the tool's point must be to replace it, the select tool's reach (D13).
const SITE_NODE_REACH_M: f32 = 8.0;

/// How far from the tool's point its node markers reach (`ROAD-112` R2-8): the nodes around the
/// pointer, never the whole network. Fixed, so a query visits at most the 16 m node grid's cells
/// of its square (21 x 21).
pub(crate) const NODE_MARKER_REACH_M: f32 = 160.0;

/// What the roundabout tool reads under its point (D12): the site the point means, the ring's
/// lanes there and the diameters it takes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RoundaboutSiteView {
    /// The site at the point: a turning circle or the node within reach, else empty ground.
    pub(crate) site: RoundaboutSite,
    /// The ring's lanes at this site.
    pub(crate) lanes: u8,
    /// The smallest diameter here.
    pub(crate) min_diameter_m: f32,
    /// The largest diameter here (D14 caps a replacement).
    pub(crate) max_diameter_m: f32,
    /// The diameter a ring of these lanes starts at.
    pub(crate) default_diameter_m: f32,
}

/// What an accepted roundabout edit builds and takes, for the tool's overlay and label; `B`
/// names the buildings as the site's land does ([`RoadLandSource::Building`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RoundaboutVerdict<B = usize> {
    /// What the commit charges: the ring's build cost. The arms give back nothing.
    pub(crate) cost: f64,
    /// The ring's centreline as one closed polyline.
    pub(crate) ring: Vec<Vector3>,
    /// Each arm's id with the point it is cut at.
    pub(crate) arms: Vec<(usize, Vector3)>,
    /// The zoned land the ring and its island take (`ZONE-10`): its buildings and lots.
    pub(crate) take: RoadLandTake<B>,
}

// One tried edit: its undo checkpoint, the land it takes, the plan, the closure and the verdict.
pub(crate) struct TriedRoundabout<B = usize> {
    checkpoint: RegionGraphUndoDelta,
    take: RoadLandTake<B>,
    layout: RoundaboutLayout,
    edges: HashSet<usize>,
    nodes: HashSet<u32>,
    verdict: RoundaboutVerdict<B>,
}

impl<B> TriedRoundabout<B> {
    /// The verdict of the tried edit.
    pub(crate) fn verdict(self) -> RoundaboutVerdict<B> {
        self.verdict
    }
}

/// What the roundabout tool reads at `point` on `graph` for a road type of `type_lanes` lanes
/// per direction: a junction within reach decides the ring's lanes by its arms, empty ground by
/// the type, capped at two; a node one road meets, or a turning circle under the point, takes a
/// turning circle (`ROAD-149`), whose refusals name why it does not. The live core's graph or the
/// road tool's replica. `O(log N + degree)`, and at a road's end what the room for its circle
/// takes ([`turning_circles::site_diameter_range_m`]).
pub(crate) fn roundabout_site_at(
    graph: &RegionGraph,
    point: Vector3,
    type_lanes: u8,
) -> RoundaboutSiteView {
    let node = crate::simulation::network::interaction::get_closest_node_xz(
        graph,
        point,
        SITE_NODE_REACH_M,
    );
    // A node a bulldozed road left without arms is no site, and no obstacle.
    let node = node.filter(|&node| graph.live_node_connection_count(node) > 0);
    let site = match circle_at(graph, point).or(node) {
        Some(node) if sole_edge(graph, node, None).is_some() => RoundaboutSite::End(node),
        Some(node) => RoundaboutSite::Junction(node),
        None => RoundaboutSite::Ground {
            centre: point,
            lanes: type_lanes.clamp(1, 2),
        },
    };
    let lanes = site.lanes(graph);
    let (min_diameter_m, max_diameter_m) = site.diameter_range_m(graph);
    let start_m = match site {
        RoundaboutSite::End(node) => sole_edge(graph, node, None)
            .map_or(min_diameter_m, |edge| {
                let range_m = [min_diameter_m, max_diameter_m];
                turning_circles::default_diameter_m(graph.edge(edge), range_m)
            }),
        _ => default_diameter_m(lanes).clamp(min_diameter_m, max_diameter_m),
    };
    RoundaboutSiteView {
        site,
        lanes,
        min_diameter_m,
        max_diameter_m,
        default_diameter_m: start_m,
    }
}

/// The live canonical nodes of `graph` within [`NODE_MARKER_REACH_M`] of `point` in XZ (the
/// edge included), by id, into `out` (cleared): the roundabout tool's node markers. Through the
/// 16 m node grid: `O(cells of the reach's square + their nodes + k log k)` for `k` markers; no
/// allocation once `out` has grown.
pub(crate) fn node_markers_near(graph: &RegionGraph, point: Vector3, out: &mut Vec<u32>) {
    out.clear();
    let reach = Vector3::new(NODE_MARKER_REACH_M, 0.0, NODE_MARKER_REACH_M);
    let reach_sq = NODE_MARKER_REACH_M * NODE_MARKER_REACH_M;
    graph.visit_nodes_near_aabb(point - reach, point + reach, |node| {
        let pos = graph.node(node).pos;
        let (dx, dz) = (pos.x - point.x, pos.z - point.z);
        if dx * dx + dz * dz <= reach_sq && graph.is_live_canonical_node(node) {
            out.push(node);
        }
    });
    out.sort_unstable();
    out.dedup();
}

impl SimCore {
    /// What the roundabout tool reads at `point` on the live graph ([`roundabout_site_at`]).
    pub(crate) fn roundabout_site_at(&self, point: Vector3, type_lanes: u8) -> RoundaboutSiteView {
        roundabout_site_at(&self.region_graph, point, type_lanes)
    }

    /// Builds the roundabout `request` asks for, with an undo record (`ROAD-62`). The ring takes
    /// the zoned land its pieces and its island newly cover as a road stroke does (`ZONE-10`,
    /// decision D-ring): a lot inside the island would keep no street. Returns whether it was
    /// applied; a refused edit ([`Self::preview_roundabout_internal`]) changes nothing and
    /// leaves its reason in `last_road_rejection`. The caller publishes the rebuilt pieces
    /// ([`Self::finalize_network_render_products`]), as after a pocket edit. The ring's build
    /// cost is charged outside `benchmark_mode`. At a road's end it is a turning circle's
    /// ([`Self::place_turning_circle_internal`]).
    pub(crate) fn place_roundabout_internal(&mut self, request: RoundaboutRequest) -> bool {
        if let RoundaboutSite::End(node) = request.site {
            return self.place_turning_circle_internal(node, request.diameter_m);
        }
        // A commit's deferred lots first: this edit reads or writes them (`ROAD-68-G` part 7).
        self.adopt_book_and_seal_take();
        // The take reads the explicit sites through the site index, as a stroke's commit does.
        self.allocator
            .prepare_building_site_query_index(self.config.zone_cell_m);
        let tried = match self.road_edit_site().try_roundabout_edit(request) {
            Ok(tried) => tried,
            Err(rejection) => {
                debug_log!(
                    "road",
                    "roundabout_rejected request={:?} reason={} detail={}",
                    request,
                    rejection.reason,
                    rejection.detail
                );
                self.last_road_rejection = Some(rejection);
                return false;
            }
        };
        let TriedRoundabout {
            checkpoint,
            take,
            layout,
            edges,
            nodes,
            verdict,
        } = tried;
        let trims = layout.arm_trims(&self.region_graph);
        let (applied, changed) = self
            .road_edit_site()
            .apply_roundabout_layout(&layout, &nodes);
        let affected: HashSet<usize> = edges
            .into_iter()
            .chain(changed)
            .chain(applied.ring.iter().copied())
            .chain(applied.arms.iter().copied())
            .collect();
        // The land under the ring and its island, before the trimmed arms' dependents move (no
        // building is left on the land a cut drops) and before the lanes rebuild (`ZONE-10`).
        let crate::nodes::sim::editing::TakenLand { buildings: taken } =
            self.take_land_for_edit(take);
        let dependents = self.migrate_trimmed_arms(&trims);
        self.transit_network
            .mark_surface_dirty_for_nodes(&self.region_graph, &nodes);
        self.transit_network
            .mark_surface_dirty_from_sets(&affected, &HashSet::new());
        // The ring's lanes, the arms' and the cars and walkers on them. The retired junction has
        // no arm left to rebuild its connectors from. Godot's main thread runs this edit, and the
        // passes are parallel: shared pool (CODE-17).
        crate::thread_pools::install(|| {
            self.restore_lanes_locally(&affected, &nodes);
            if let Some(old) = layout.old_node() {
                let lanes = &mut self.transit_network.lane_system;
                lanes.retire_node_lanes([old as usize]);
            }
        });
        // A ring built on a border retires its node: the border's freight settles (`SAVE-06`).
        self.settle_freight_of_unreachable_borders();
        self.push_pocket_undo(checkpoint, dependents);
        self.keep_taken_buildings(taken);
        // The record keeps the charge, which undo refunds (U5).
        if verdict.cost > 0.0 {
            self.charge_undoable_build_cost(verdict.cost);
        }
        // Deferred like a commit's (D7, `ROAD-68-G`).
        self.schedule_cch_rebuild_of_live_graph();
        self.transit_network.flow_fields.mark_all_dirty();
        self.mark_local_network_render_dirty();
        self.terrain_dirty = true;
        true
    }

    /// The commit's verdict on `request` now ([`Self::place_roundabout_internal`]): the
    /// [`RoundaboutVerdict`] when it would build it, else why it would refuse it. The commit's own
    /// check, run on the live graph and put back (D11); the tool's hover runs it on the road
    /// tool's context instead. Tests compare the two. `O(arm points + ring points + closure pieces)`.
    #[cfg(test)]
    pub(crate) fn preview_roundabout_internal(
        &mut self,
        request: RoundaboutRequest,
    ) -> Result<RoundaboutVerdict, RoadRejection> {
        self.adopt_book_and_seal_take();
        self.road_edit_site()
            .try_roundabout_edit(request)
            .map(|tried| tried.verdict)
    }

    /// Removes the whole ring through `edge` with one undo record (D15): every ring edge goes and
    /// the arms stay, each ending at its ring node on the ring's old line as a road end, taking
    /// the zoned land their new ends newly cover (`ZONE-10`). A refused removal changes nothing and leaves its reason in `last_road_rejection`.
    /// `O(ring + the arms' closure)`, plus the undo's membership passes.
    pub(super) fn bulldoze_ring(&mut self, edge: usize) -> bool {
        let Some(walk) = ring_walk(&self.region_graph, edge) else {
            return false;
        };
        // The take reads the explicit sites through the site index (`ZONE-10`).
        self.allocator
            .prepare_building_site_query_index(self.config.zone_cell_m);
        let ring_nodes: HashSet<u32> = walk.iter().map(|&(node, _)| node).collect();
        let ring: Vec<usize> = walk.iter().map(|&(_, edge)| edge).collect();
        let graph = &self.region_graph;
        let edges: HashSet<usize> = ring_nodes
            .iter()
            .flat_map(|&node| graph.node_adjacency(node).iter().copied())
            .filter(|&edge| !graph.edge(edge).deleted)
            .collect();
        let nodes: HashSet<u32> = edges
            .iter()
            .flat_map(|&id| {
                let edge = graph.edge(id);
                [edge.start_node, edge.end_node].map(|node| graph.get_valid_node(node))
            })
            .collect();
        let tried = self
            .road_edit_site()
            .try_graph_edit(&edges, &nodes, &[], |site| {
                let mut changed = HashSet::new();
                for &id in &ring {
                    site.graph.delete_edge_locally(id);
                }
                site.graph.rebuild_intersection_clips_for_nodes(&nodes);
                site.graph.finalize_junction_endpoint_profiles(
                    &ring_nodes,
                    Some(site.terrain),
                    &mut changed,
                );
                changed
            });
        let TriedGraphEdit { checkpoint, take } = match tried {
            Ok(tried) => tried,
            Err(rejection) => {
                debug_log!(
                    "road",
                    "ring_removal_rejected edge={edge} reason={} detail={}",
                    rejection.reason,
                    rejection.detail
                );
                self.last_road_rejection = Some(rejection);
                return false;
            }
        };
        let mut changed = HashSet::new();
        for &id in &ring {
            self.region_graph.delete_edge_locally(id);
        }
        self.region_graph
            .rebuild_intersection_clips_for_nodes(&nodes);
        self.region_graph.finalize_junction_endpoint_profiles(
            &ring_nodes,
            Some(&self.heightmap),
            &mut changed,
        );
        debug_assert!(changed.is_subset(&edges));
        // The zoned land the arms' new ends newly cover (`ZONE-10`), before the lanes rebuild.
        let crate::nodes::sim::editing::TakenLand { buildings: taken } =
            self.take_land_for_edit(take);
        self.push_network_undo_delta(checkpoint);
        self.keep_taken_buildings(taken);
        self.transit_network
            .mark_surface_dirty_from_sets(&edges, &nodes);
        let bare = ring_nodes
            .iter()
            .filter(|&&node| self.region_graph.live_node_connection_count(node) == 0)
            .map(|&node| node as usize);
        let bare: Vec<usize> = bare.collect();
        crate::thread_pools::install(|| {
            self.restore_lanes_locally(&edges, &nodes);
            let lanes = &mut self.transit_network.lane_system;
            lanes.retire_node_lanes(bare.iter().copied());
        });
        // A ring node without an arm was the tool's own: it goes with the ring, a hole that
        // nothing finds, live and loaded alike (`ROAD-124`). The arms' ring nodes stay as their
        // road ends.
        for &node in &bare {
            self.region_graph.retire_node(node as u32);
        }
        // A border on the ring keeps no road: its freight settles (`SAVE-06`).
        self.settle_freight_of_unreachable_borders();
        // A ring never zones (`ROAD-62`), so this finds no building on a removed ring edge; it
        // keeps the removal's invariant all the same (`SAVE-07`).
        let fronting = self.allocator.attachment_repair_candidates(
            &self.region_graph,
            &ring.iter().copied().collect(),
            [],
            self.config.zone_cell_m,
        );
        self.remove_buildings_of_removed_roads(fronting.as_deref(), true);
        // Deferred like a commit's (D7, `ROAD-68-G`); the road tool's view shares its graph
        // copy (`ROAD-68-E`).
        let routing_graph = self.schedule_cch_rebuild_of_live_graph();
        self.road_tool_publisher.offer_graph(routing_graph);
        self.transit_network.flow_fields.mark_all_dirty();
        self.mark_local_network_render_dirty();
        self.terrain_dirty = true;
        true
    }

    /// The bulldoze hover's name for the ring through `edge`, with its centreline as one closed
    /// polyline (D15): "Roundabout, 4 arms". `O(ring)`.
    pub(super) fn ring_hover(&self, edge: usize) -> Option<(String, Vec<Vector3>)> {
        let graph = &self.region_graph;
        let walk = ring_walk(graph, edge)?;
        let arms = walk
            .iter()
            .filter(|&&(node, _)| graph.live_node_connection_count(node) > 2)
            .count();
        let mut points: Vec<Vector3> = walk
            .iter()
            .flat_map(|&(_, id)| {
                let points = &graph.edge(id).physical_geometry;
                points[..points.len() - 1].iter().copied()
            })
            .collect();
        points.extend(points.first().copied());
        let plural = if arms == 1 { "arm" } else { "arms" };
        Some((format!("Roundabout, {arms} {plural}"), points))
    }

    // Moves the buildings and occupancy of the trimmed arms by what the cuts took off them,
    // journaled. `O(the arms' buildings + occupancy cells)`.
    fn migrate_trimmed_arms(&mut self, trims: &[ArmTrim]) -> PocketDependentsUndo {
        migrate_arm_trims(&self.region_graph, trims, self.config.zone_cell_m, &mut self.allocator)
    }
}

impl<L: RoadLandSource> RoadEditSite<'_, L> {
    // The edit's check: the plan's refusals, water under the ring, then the graph edit, whose
    // closure must compile (arms closer than their mouths are `roundabout_arms_too_close`, any
    // other node that fails has too short an approach), keep its pieces and its island clear of
    // plotted land and steepen no profile; the zoned land they newly cover is its take.
    pub(crate) fn try_roundabout_edit(
        &mut self,
        request: RoundaboutRequest,
    ) -> Result<TriedRoundabout<L::Building>, RoadRejection> {
        let layout = RoundaboutLayout::prepare(self.graph, request)
            .map_err(|reason| RoadRejection::new(reason, format!("{request:?}")))?;
        if let Some(rejection) = self.roundabout_water_refusal(&layout) {
            return Err(rejection);
        }
        let (edges, nodes) = self.roundabout_closure(&layout);
        let mut crowded = None;
        let mut cost = 0.0;
        let island = [layout.island_footprint()];
        let tried = self.try_graph_edit(&edges, &nodes, &island, |site| {
            let (applied, changed) = site.apply_roundabout_layout(&layout, &nodes);
            cost = site.build_cost_of(&applied.ring) * BUILD_COST_PER_M;
            crowded = ring_corner_refusal(site.graph, &applied);
            changed
                .into_iter()
                .chain(applied.ring)
                .chain(applied.arms)
                .collect()
        });
        let TriedGraphEdit { checkpoint, take } = tried.map_err(|rejection| {
            if rejection.reason == "node_piece_failed" {
                let reason = crowded.unwrap_or("roundabout_arm_too_short");
                RoadRejection::new(reason, rejection.detail)
            } else {
                rejection
            }
        })?;
        let verdict = RoundaboutVerdict {
            cost,
            ring: layout.outline(),
            arms: layout.arm_cuts().collect(),
            take: take.clone(),
        };
        Ok(TriedRoundabout {
            checkpoint,
            take,
            layout,
            edges,
            nodes,
            verdict,
        })
    }

    // Why the ring cannot stand where it is planned: water under its corridor. The land under
    // its pieces and its island is the closure's take (`ZONE-10`). `O(ring points)`.
    fn roundabout_water_refusal(&self, layout: &RoundaboutLayout) -> Option<RoadRejection> {
        for edge in layout.ring_edges() {
            if self.water.road_corridor_overlaps_visible_water(
                &edge.geometry,
                visual_roadbed_half_width_m(edge),
            ) {
                return Some(RoadRejection::new(
                    "water_requires_bridge",
                    "the ring would reach visible water",
                ));
            }
        }
        None
    }

    // The closure of the edit: the old junction, the arms' far nodes and every arm of them, and
    // the ring nodes the plan appends, the next ids (ids past the graph are skipped until they
    // exist). `O(arms x degree)`.
    fn roundabout_closure(&self, layout: &RoundaboutLayout) -> (HashSet<usize>, HashSet<u32>) {
        let graph = &*self.graph;
        let first_new = graph.node_count() as u32;
        let mut nodes: HashSet<u32> = (first_new..first_new + layout.ring_edges().len() as u32)
            .chain(layout.old_node())
            .collect();
        for (arm, _) in layout.arm_cuts() {
            let edge = graph.edge(arm);
            nodes.extend([edge.start_node, edge.end_node].map(|node| graph.get_valid_node(node)));
        }
        let edges = nodes
            .iter()
            .filter(|&&node| (node as usize) < graph.node_count())
            .flat_map(|&node| graph.node_adjacency(node).iter().copied())
            .filter(|&edge| !graph.edge(edge).deleted)
            .collect();
        (edges, nodes)
    }

    // Applies the plan on the graph and lays out `nodes`: their clips and the profile solve that
    // pins their arms up to them. Returns what the plan installed and the edges whose profiles
    // the solve changed.
    fn apply_roundabout_layout(
        &mut self,
        layout: &RoundaboutLayout,
        nodes: &HashSet<u32>,
    ) -> (RoundaboutApplied, HashSet<usize>) {
        let applied = layout.apply(self.graph);
        self.graph.rebuild_intersection_clips_for_nodes(nodes);
        let mut changed = HashSet::new();
        self.graph
            .finalize_junction_endpoint_profiles(nodes, Some(self.terrain), &mut changed);
        (applied, changed)
    }
}

// The refusal of arms closer than their mouths at a ring node of the applied plan. `O(ring nodes
// x node plan)`.
fn ring_corner_refusal(graph: &RegionGraph, applied: &RoundaboutApplied) -> Option<&'static str> {
    let corner = |&node: &u32| {
        matches!(
            check_node(graph, node),
            Err(NodeError::Layout(LayoutError::CornerDoesNotFit { .. }))
        )
    };
    applied
        .nodes
        .iter()
        .any(corner)
        .then_some("roundabout_arms_too_close")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::network::graph::Edge;
    use crate::simulation::network::types::NodeType;

    #[test]
    fn node_markers_take_the_live_nodes_within_the_reach_and_none_past_it() {
        let point = Vector3::new(1000.0, 4.0, -500.0);
        let mut graph = RegionGraph::new();
        let mut add = |dx: f32, dz: f32| {
            graph.add_node(
                Vector3::new(point.x + dx, 0.0, point.z + dz),
                NodeType::Junction,
            )
        };
        let reach = NODE_MARKER_REACH_M;
        let inside = add(reach - 0.1, 0.0);
        let on_edge = add(0.0, reach);
        let past_edge = add(-(reach + 0.5), 0.0);
        // In the query's square, outside its circle.
        let corner = add(0.95 * reach, -0.95 * reach);
        // At the point, with no road: no marker.
        let orphan = add(0.0, 0.0);
        for (start_node, end_node) in [(inside, on_edge), (past_edge, corner)] {
            let points = vec![graph.node(start_node).pos, graph.node(end_node).pos];
            graph.add_edge(Edge {
                start_node,
                end_node,
                geometry: points.clone(),
                physical_geometry: points,
                ..Default::default()
            });
        }
        graph.rebuild_adjacency_list();
        assert!(graph.is_live_canonical_node(past_edge) && graph.is_live_canonical_node(corner));
        assert!(!graph.is_live_canonical_node(orphan));

        let mut markers = vec![u32::MAX];
        node_markers_near(&graph, point, &mut markers);
        assert_eq!(markers, [inside, on_edge]);

        // A metre west: the node 160.5 m away comes in at 159.5 m, the two others leave.
        node_markers_near(&graph, point + Vector3::new(-1.0, 0.0, 0.0), &mut markers);
        assert_eq!(markers, [past_edge]);
    }
}
