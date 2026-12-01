// SPDX-License-Identifier: GPL-3.0-or-later

//! Road network: graph data, topology operations, rendering, and pathfinding integration.
//!
//! The public entry point for road edits is [`TransitNetwork`], which manages the
//! pre-computed routing hierarchy and coordinates updates to the [`graph::RegionGraph`].
//! All structural modifications (add, split, merge, remove) go through `TransitNetwork` methods
//! so that the CCH graph is rebuilt atomically after each change.
//!
//! **Never modify [`graph::RegionGraph`] directly from outside this module.**

use godot::prelude::*;
pub(crate) mod grade;
pub mod graph;
/// Road tool guide geometry: exact lines, arcs and Bezier spans and their flattening (`ROAD-112`).
pub mod guide;
pub mod render;
pub mod roadbed;
pub mod types;
pub mod validate;
pub use render::NetworkMeshData;
pub mod interaction;
/// Physical lane geometry and connectivity system.
pub mod lanes;
pub(crate) mod cch_adoption;
mod congestion;
pub(crate) mod pockets;
pub(crate) mod road_edit;
pub(crate) mod road_types;
pub(crate) mod roundabouts;
pub mod topology;
use crate::config;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::simulation::core::config::WorldConfig;
use crate::simulation::pathing::cch::CchGraph;
use crate::simulation::pathing::flow_field::FlowFieldSystem;
use graph::*;
use render::road::RoadRenderer;
use roadbed::{RoadbedSystem, SurfaceChunkKey};
use types::*;

/// A stroke's edge: its lanes, median, kerbside parking (`PARK-05`) and class, and the road
/// type's `attributes` (`ROAD-101`): a car road carries the sidewalk sides `attributes.sidewalks`
/// (`ROAD-107`), `FOOT` exactly when it has one, and its speed limit; a walkway is always walked
/// and keeps the default limit, which walking ignores; zoning off sets `no_building_spawn`,
/// street lights off `no_street_lights`. `base_cost` is left 0 for the caller's `CostCalculator`
/// pass.
#[allow(clippy::too_many_arguments)]
pub(in crate::simulation::network) fn build_surface_edge(
    start_node: u32,
    end_node: u32,
    points: Vec<Vector3>,
    fwd_lanes: u8,
    bkw_lanes: u8,
    class: EdgeClass,
    median: Option<RoadMedian>,
    parking: RoadParking,
    attributes: road_types::RoadAttributes,
) -> graph::Edge {
    let is_walkway = fwd_lanes == 0 && bkw_lanes == 0;
    let mut allowed_types = TransitFlags::NONE;
    if !is_walkway {
        allowed_types |= TransitFlags::CAR;
    }
    let sidewalks = if is_walkway {
        SidewalkSides::NONE
    } else {
        attributes.sidewalks
    };
    if is_walkway || sidewalks.any() {
        allowed_types |= TransitFlags::FOOT;
    }
    let speed_limit = if is_walkway {
        config::DEFAULT_URBAN_ROAD_SPEED_MS
    } else {
        attributes.speed_ms
    };
    let vehicle_frontage_access = if is_walkway {
        VehicleFrontageAccess::SameSideOnly
    } else {
        VehicleFrontageAccess::BothSides
    };
    let physical_length = points
        .windows(2)
        .map(|segment| segment[0].distance_to(segment[1]))
        .sum();

    graph::Edge {
        start_node,
        end_node,
        primary_type: if is_walkway {
            TransitType::Foot
        } else {
            TransitType::Road
        },
        allowed_types,
        class,
        width: attributes.carriageway_width_m(fwd_lanes, bkw_lanes, median, parking),
        fwd_lanes,
        bkw_lanes,
        speed_limit,
        base_cost: 0.0,
        physical_length,
        start_clip: 0.0,
        end_clip: 0.0,
        geometry: points.clone(),
        physical_geometry: points,
        deleted: false,
        no_building_spawn: !attributes.zoning,
        no_street_lights: !attributes.street_lights,
        vehicle_frontage_access,
        median,
        parking,
        pocket: None,
        sidewalks,
        sidewalk_widths: attributes.sidewalk_widths.for_sides(sidewalks),
        roundabout: None,
    }
}

/// Returns the surface nodes dirtied by one road insertion and its topology splits.
pub(in crate::simulation::network) fn road_insert_surface_dirty_nodes(
    graph: &RegionGraph,
    start_node: u32,
    end_node: u32,
    edge_id: usize,
    node_count_before_intersections: usize,
    edge_count_before_intersections: usize,
) -> HashSet<u32> {
    let mut dirty_nodes = HashSet::from([
        graph.get_valid_node(start_node),
        graph.get_valid_node(end_node),
    ]);
    if edge_id < graph.edge_count() && !graph.edge(edge_id).deleted {
        dirty_nodes.insert(graph.get_valid_node(graph.edge(edge_id).start_node));
        dirty_nodes.insert(graph.get_valid_node(graph.edge(edge_id).end_node));
    }
    for new_node_id in node_count_before_intersections as u32..graph.node_count() as u32 {
        dirty_nodes.insert(graph.get_valid_node(new_node_id));
    }
    for new_edge_id in edge_count_before_intersections..graph.edge_count() {
        let edge = graph.edge(new_edge_id);
        if edge.deleted {
            continue;
        }
        dirty_nodes.insert(graph.get_valid_node(edge.start_node));
        dirty_nodes.insert(graph.get_valid_node(edge.end_node));
    }
    dirty_nodes
}

/// Top-level road network manager for pathfinding integration and coordinate conversion.
///
/// Use this struct for all road edits. It ensures the CCH graph is rebuilt after structural changes.
pub struct TransitNetwork {
    /// The Customizable Contraction Hierarchy (CCH) graph for global routing.
    pub cch_graph: CchGraph,
    /// Chunks (512m) that need topology recalculation. If not empty, triggers CCH Phase 1 rebuild.
    pub cch_dirty_chunks: HashSet<(i32, i32)>,
    /// Flags that edge costs have changed, requiring CCH Phase 2 (Metric Customization).
    pub metric_dirty: bool,
    /// Pre-calculated lane geometry graph for fast agent traversal.
    pub lane_system: lanes::LaneSystem,
    /// When true, `create_edge_internal` skips `lane_system.rebuild` and
    /// `rebuild_intersection_clips` on every edge add. The caller must call
    /// `finalize_bulk_load` once all edges have been added.
    pub bulk_load: bool,
    /// Edge IDs that were added or modified during the current bulk-load sequence.
    /// Drained by `finalize_bulk_load` to drive `rebuild_edges_incremental`.
    pub bulk_dirty_edges: HashSet<usize>,
    road_edit_split_undo: Option<Vec<topology::RoadSplitDependentsUndo>>,
    recorded_road_splits: Option<Vec<road_edit::PlannedRoadSplit>>,
    /// Per-zone-type flow fields for O(1) agent routing. Rebuilt lazily when dirty.
    pub flow_fields: FlowFieldSystem,
    /// Fixed-cadence accumulator for the frontage delay cache used by exact access planning.
    pub frontage_delay_elapsed_s: f32,
    /// Derived quote invalidation epoch; advances only when a published economy frontage price
    /// changes. Live per-second delay updates do not advance it.
    pub(crate) frontage_delay_revision: u64,
    /// Roadbed pieces derived from the graph, with their chunk index and generation gate.
    pub roadbed: RoadbedSystem,
    // Routing rebuild waiting for its adoption frame (`ROAD-68-G`, `cch_adoption`).
    pending_cch: Option<cch_adoption::PendingCch>,
    // The car-congestion metric's pending customization (`TRAFFIC-17`, `congestion`).
    congestion: congestion::CongestionRouting,
    #[cfg(test)]
    cch_job_prelude: Option<cch_adoption::CchJobPrelude>,
}

impl Default for TransitNetwork {
    fn default() -> Self {
        Self::new()
    }
}

impl TransitNetwork {
    /// Creates a new, empty transit network.
    pub fn new() -> Self {
        Self::new_with_surface_chunk_span(RegionGraph::CHUNK_SIZE)
    }

    /// Creates a new, empty transit network with the given road-surface chunk span in metres.
    pub fn new_with_surface_chunk_span(chunk_span_m: f32) -> Self {
        Self::new_with_surface_chunk_grid(chunk_span_m, 0.0, 0.0)
    }

    /// Creates a new, empty transit network aligned to the runtime terrain render grid.
    pub fn new_for_world(config: &WorldConfig) -> Self {
        let (origin_x_m, origin_z_m) = config.terrain_world_origin_m();
        Self::new_with_surface_chunk_grid(
            config.terrain_render_chunk_span_m(),
            origin_x_m,
            origin_z_m,
        )
    }

    /// Creates a new, empty transit network with an explicit road-surface render grid.
    pub fn new_with_surface_chunk_grid(
        chunk_span_m: f32,
        chunk_origin_x_m: f32,
        chunk_origin_z_m: f32,
    ) -> Self {
        Self {
            cch_graph: CchGraph::new(0),
            cch_dirty_chunks: HashSet::new(),
            metric_dirty: false,
            lane_system: lanes::LaneSystem::new(),
            bulk_load: false,
            bulk_dirty_edges: HashSet::new(),
            road_edit_split_undo: None,
            recorded_road_splits: None,
            flow_fields: FlowFieldSystem::new(),
            frontage_delay_elapsed_s: 0.0,
            frontage_delay_revision: 0,
            roadbed: RoadbedSystem::new_with_chunk_grid(
                chunk_span_m,
                chunk_origin_x_m,
                chunk_origin_z_m,
            ),
            pending_cch: None,
            congestion: Default::default(),
            #[cfg(test)]
            cch_job_prelude: None,
        }
    }

    /// Completes a bulk-load sequence started by setting `bulk_load = true`.
    ///
    /// Rebuilds intersection clips incrementally for the dirty edge set. Returns the set of
    /// edges that were rebuilt so the caller can pass it to
    /// [`AgentSystem::invalidate_lane_ids_for_edges`](crate::simulation::economy::agents::AgentSystem::invalidate_lane_ids_for_edges).
    ///
    /// **Callers that need agent invalidation** should call
    /// `agent_system.invalidate_lane_ids_for_edges(&dirty, &self.lane_system, graph)` **before**
    /// calling `lane_system.rebuild_edges_incremental`, i.e. they should inline the steps rather
    /// than using this helper. This method is provided for contexts where agent invalidation is
    /// not required (e.g. save-load restore).
    pub fn finalize_bulk_load(
        &mut self,
        graph: &mut RegionGraph,
        allocator: &mut crate::simulation::buildings::allocator::BuildingAllocator,
    ) -> HashSet<usize> {
        self.bulk_load = false;
        graph.rebuild_intersection_clips();
        let dirty = std::mem::take(&mut self.bulk_dirty_edges);
        self.lane_system.rebuild_edges_incremental(graph, &dirty);
        allocator.rebuild_entrance_cache(graph, &self.lane_system);
        dirty
    }

    /// Clears the entire network, including zoning and building allocations.
    pub fn clear(
        &mut self,
        zoning: &mut crate::simulation::zoning::ZoningSystem,
        allocator: &mut crate::simulation::buildings::allocator::BuildingAllocator,
    ) {
        self.cch_graph = CchGraph::new(0);
        self.cch_dirty_chunks.clear();
        self.metric_dirty = false;
        self.pending_cch = None;
        self.congestion = Default::default();
        self.lane_system.clear();
        self.frontage_delay_elapsed_s = 0.0;
        self.frontage_delay_revision = self.frontage_delay_revision.wrapping_add(1);
        self.roadbed.clear();
        zoning.clear();
        allocator.clear();
    }

    /// Publishes every lane's live frontage delay as the economy frontage price, at the start of
    /// each operational hour.
    ///
    /// Economy quotes, censuses and queued-construction checks key their reuse on
    /// `frontage_delay_revision`. The live delay changes almost every simulated second, so pricing
    /// it directly would rebuild citywide censuses for each check. The revision advances only
    /// when some published price changes. O(lanes), parallel and allocation-free.
    pub fn publish_frontage_prices(&mut self) {
        use rayon::prelude::*;
        let lanes = &mut self.lane_system.lanes;
        let changed = crate::thread_pools::install(|| {
            lanes
                .par_iter_mut()
                .map(|lane| {
                    let changed = lane.frontage_delay_penalty_s != lane.live_frontage_delay_s;
                    lane.frontage_delay_penalty_s = lane.live_frontage_delay_s;
                    changed
                })
                .reduce(|| false, |a, b| a | b)
        });
        self.frontage_delay_revision = self
            .frontage_delay_revision
            .wrapping_add(u64::from(changed));
    }

    /// Adds a new road segment to the network from pre-prepared physical geometry. It meets the
    /// roads it reaches as an edge of `class` does (`topology::StrokeGrade::of_class`).
    #[allow(clippy::too_many_arguments)]
    pub fn add_road(
        &mut self,
        graph: &mut RegionGraph,
        points: Vec<Vector3>,
        fwd_lanes: u8,
        bkw_lanes: u8,
        class: EdgeClass,
        zoning: &mut crate::simulation::zoning::ZoningSystem,
        allocator: &mut crate::simulation::buildings::allocator::BuildingAllocator,
    ) {
        let grade = topology::StrokeGrade::of_class(class);
        self.add_road_graded(
            graph,
            points,
            fwd_lanes,
            bkw_lanes,
            (None, RoadParking::NONE, road_types::RoadAttributes::DEFAULT),
            class,
            grade,
            zoning,
            allocator,
        );
    }

    /// As [`Self::add_road`], the road meeting the roads it reaches by `grade` (`ROAD-99`): a
    /// road-tool stroke's, whose bridge ends at its support join roads mid-span, with the
    /// stroke's `median` (`ROAD-80`), kerbside `parking` (`PARK-05`) and road-type attributes
    /// (`ROAD-101`). Returns only the new stroke's surviving descendants, in id order.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn add_road_graded(
        &mut self,
        graph: &mut RegionGraph,
        points: Vec<Vector3>,
        fwd_lanes: u8,
        bkw_lanes: u8,
        (median, parking, attributes): (Option<RoadMedian>, RoadParking, road_types::RoadAttributes),
        class: EdgeClass,
        grade: topology::StrokeGrade,
        zoning: &mut crate::simulation::zoning::ZoningSystem,
        allocator: &mut crate::simulation::buildings::allocator::BuildingAllocator,
    ) -> Vec<usize> {
        let mut physical_points = points;
        let count = physical_points.len();
        if count < 2 {
            return Vec::new();
        }

        // Robust Snapping
        let start_id = graph.find_or_add_node(
            physical_points[0],
            config::SNAP_TOLERANCE,
            NodeType::Junction,
        );
        let end_id = graph.find_or_add_node(
            physical_points[count - 1],
            config::SNAP_TOLERANCE,
            NodeType::Junction,
        );

        // Snap geometry to nodes
        physical_points[0] = graph.node(start_id).pos;
        physical_points[count - 1] = graph.node(end_id).pos;

        let root = graph.edge_count();
        let owns_splits = self.recorded_road_splits.is_none();
        let split_start = self.recorded_road_splits.get_or_insert_with(Vec::new).len();
        // Create a single edge from start to end with the solved dense physical profile.
        {
            let last_idx = physical_points.len() - 1;
            physical_points[last_idx] = graph.node(end_id).pos;
            self.create_edge_internal(
                graph,
                start_id,
                end_id,
                physical_points,
                fwd_lanes,
                bkw_lanes,
                (median, parking, attributes),
                class,
                grade,
                zoning,
                allocator,
            );
        }
        let mut descendants = HashSet::from([root]);
        for split in &self.recorded_road_splits.as_ref().unwrap()[split_start..] {
            if descendants.contains(&split.edge_id) {
                descendants.insert(split.new_edge_id);
            }
        }
        if owns_splits {
            self.recorded_road_splits = None;
        }
        let mut edges: Vec<_> = descendants
            .into_iter()
            .filter(|&id| graph.get_edge(id).is_some_and(|edge| !edge.deleted))
            .collect();
        edges.sort_unstable();
        edges
    }

    /// Helper to consistently add a road edge and handle its side effects
    #[allow(clippy::too_many_arguments)]
    fn create_edge_internal(
        &mut self,
        graph: &mut RegionGraph,
        start: u32,
        end: u32,
        points: Vec<Vector3>,
        fwd: u8,
        bkw: u8,
        (median, parking, attributes): (Option<RoadMedian>, RoadParking, road_types::RoadAttributes),
        class: EdgeClass,
        grade: topology::StrokeGrade,
        zoning: &mut crate::simulation::zoning::ZoningSystem,
        allocator: &mut crate::simulation::buildings::allocator::BuildingAllocator,
    ) {
        if start == end {
            return;
        }

        // Final sanity check on points
        if points.len() < 2 {
            return;
        }

        let edge_id = graph.add_edge(build_surface_edge(
            start, end, points, fwd, bkw, class, median, parking, attributes,
        ));

        let (cost, length) =
            crate::simulation::pathing::cost::CostCalculator::calculate_costs(graph.edge(edge_id));
        graph.edges[edge_id].base_cost = cost;
        graph.edges[edge_id].physical_length = length;

        // Distance-to-road update is deferred to after lane rebuild in non-bulk mode
        // (called below after `process_intersections` and clip rebuild).
        self.mark_point_dirty(graph.node(start).pos);
        self.mark_point_dirty(graph.node(end).pos);

        if self.bulk_load {
            self.bulk_dirty_edges.insert(edge_id);
        }

        let node_count_before = graph.node_count();
        let edges_before = graph.edge_count();
        let joined_road_ends = topology::process_intersections_splitting_at(
            self,
            graph,
            edge_id,
            grade,
            &[],
            zoning,
            allocator,
        );
        self.cleanup_duplicate_edges(graph); // Clean edge_id if it's dup

        let mut surface_dirty_nodes = road_insert_surface_dirty_nodes(
            graph,
            start,
            end,
            edge_id,
            node_count_before,
            edges_before,
        );
        // A joined road end's neighbour lays out again (`ROAD-118`).
        surface_dirty_nodes.extend(joined_road_ends.iter().copied());
        self.mark_surface_dirty_for_nodes(graph, &surface_dirty_nodes);

        if !self.bulk_load {
            // Incremental clip rebuild: only resample edges incident to nodes touched by this
            // road placement instead of doing the full O(E) resample + R-tree rebuild.
            let mut affected_nodes: HashSet<u32> = HashSet::new();
            let mut affected_edges: HashSet<usize> = HashSet::new();
            if !graph.edge(edge_id).deleted {
                affected_nodes.insert(graph.get_valid_node(graph.edge(edge_id).start_node));
                affected_nodes.insert(graph.get_valid_node(graph.edge(edge_id).end_node));
                affected_edges.insert(edge_id);
            }
            affected_nodes.extend(joined_road_ends);
            // Junction nodes and split-half edges created during intersection processing.
            for new_nid in node_count_before as u32..graph.node_count() as u32 {
                affected_nodes.insert(graph.get_valid_node(new_nid));
            }
            for new_eid in edges_before..graph.edge_count() {
                if !graph.edge(new_eid).deleted {
                    affected_nodes.insert(graph.get_valid_node(graph.edge(new_eid).start_node));
                    affected_nodes.insert(graph.get_valid_node(graph.edge(new_eid).end_node));
                    affected_edges.insert(new_eid);
                }
            }
            // Clips come from the junction layouts, and the profile solve pins arms up to them.
            // An insertion outside a bulk edit is graph-only (tests and fixtures without a world):
            // gameplay commits are bulk and finalize with the source terrain
            // (`finalize_road_geometry`), so these blends have no source band.
            graph.rebuild_intersection_clips_for_nodes(&affected_nodes);
            graph.finalize_junction_endpoint_profiles(&affected_nodes, None, &mut affected_edges);
            zoning.mark_cell_lots_for_roads(graph, affected_edges.iter().copied());
            self.lane_system
                .rebuild_edges_incremental(graph, &affected_edges);
        }

        // Mark chunks as dirty
        let chunks = graph.get_edge_chunks(edge_id);
        self.cch_dirty_chunks.extend(chunks);
    }

    /// Lifts lanes appended by rebuilds onto the roadbed.
    ///
    /// Lane heights decide lane lengths, which agents and route costs consume, so they must not
    /// wait for the renderer. Leaves lanes pending while the roadbed lags its source graph.
    pub(crate) fn sync_new_lane_heights(&mut self, graph: &RegionGraph) {
        if !self.lane_system.has_unsynced_lanes() {
            return;
        }
        self.roadbed.compile_dirty(graph);
        if !self.roadbed.is_current() {
            return;
        }
        self.lane_system
            .sync_new_lanes_to_visible_surface(graph, &self.roadbed);
    }

    /// Generates visual mesh data for the entire road network.
    pub fn generate_mesh_data(
        &mut self,
        graph: &RegionGraph,
        terrain: &crate::simulation::terrain::TerrainSystem,
    ) -> NetworkMeshData {
        self.try_generate_mesh_data(graph, terrain)
            .unwrap_or_default()
    }

    /// Generates mesh data only when the roadbed matches the current source graph.
    pub fn try_generate_mesh_data(
        &mut self,
        graph: &RegionGraph,
        terrain: &crate::simulation::terrain::TerrainSystem,
    ) -> Option<NetworkMeshData> {
        self.roadbed.compile_dirty(graph);
        if !self.roadbed.is_current() {
            return None;
        }
        self.lane_system
            .sync_heights_to_visible_surface(graph, &self.roadbed);
        let renderer = RoadRenderer;
        Some(renderer.generate_mesh_data_with_surface(
            graph,
            terrain,
            &self.roadbed,
        ))
    }

    /// Generates complete replacement meshes for the requested road render chunks, first
    /// lifting the lanes of the covered pieces built after roadbed generation
    /// `lanes_built_after` (every covered piece's when `None`) onto the surface. With a
    /// generation, `published` holds every chunk published at it, and only the pieces built
    /// since are emitted again.
    pub fn try_generate_mesh_chunks(
        &mut self,
        graph: &RegionGraph,
        terrain: &crate::simulation::terrain::TerrainSystem,
        sites: &dyn crate::simulation::terrain::graded::SiteSource,
        target_chunks: &BTreeSet<SurfaceChunkKey>,
        lanes_built_after: Option<u64>,
        published: &render::RoadChunkMap,
    ) -> Option<BTreeMap<SurfaceChunkKey, NetworkMeshData>> {
        self.roadbed.compile_dirty(graph);
        if !self.roadbed.is_current() {
            return None;
        }
        let renderer = RoadRenderer;
        Some(renderer.generate_mesh_chunks_with_surface(
            graph,
            &mut self.lane_system,
            terrain,
            sites,
            &self.roadbed,
            target_chunks,
            lanes_built_after,
            published,
        ))
    }

    /// The render chunks beyond `target_chunks` whose street lights or signs the pieces built
    /// after roadbed generation `built_after` may move
    /// ([`RoadRenderer::street_furniture_chunks`]). The roadbed must be current.
    pub(crate) fn street_furniture_chunks(
        &self,
        graph: &RegionGraph,
        target_chunks: &BTreeSet<SurfaceChunkKey>,
        built_after: Option<u64>,
    ) -> BTreeSet<SurfaceChunkKey> {
        RoadRenderer.street_furniture_chunks(graph, &self.roadbed, target_chunks, built_after)
    }

    /// Rebuilds every roadbed piece from the graph, as after a load.
    pub fn rebuild_roadbed(&mut self, graph: &RegionGraph) {
        self.mark_all_surface_dirty(graph);
        self.roadbed.compile_dirty(graph);
    }

    /// Synchronizes road elevations with the terrain heightmap.
    pub fn sync_to_terrain(
        &mut self,
        graph: &mut RegionGraph,
        terrain: &crate::simulation::terrain::TerrainSystem,
    ) {
        graph.sync_to_terrain(terrain);
        self.lane_system.rebuild(graph);

        // `sync_to_terrain` rewrites standard-edge section heights and then rebuilds junction
        // clips globally. The renderer consumes only roadbed pieces, so every visible road edge
        // and its nodes must be marked dirty here.
        self.mark_all_surface_dirty(graph);
    }

    // Marks every live road or footpath edge and its endpoint nodes dirty. O(edges).
    fn mark_all_surface_dirty(&mut self, graph: &RegionGraph) {
        let mut edge_ids = HashSet::new();
        let mut node_ids = HashSet::new();
        for (edge_idx, edge) in graph.edges().iter().enumerate() {
            if edge.deleted || !matches!(edge.primary_type, TransitType::Road | TransitType::Foot) {
                continue;
            }
            edge_ids.insert(edge_idx);
            node_ids.insert(graph.get_valid_node(edge.start_node));
            node_ids.insert(graph.get_valid_node(edge.end_node));
        }
        self.mark_surface_dirty_from_sets(&edge_ids, &node_ids);
        self.roadbed.note_full_rebuild();
    }

    /// Rebuilds the routing CCH hierarchy from scratch or perform incremental customization.
    /// Always marks flow fields dirty when topology changes — caller must call
    /// `flow_fields.rebuild_dirty` afterwards with the building allocator.
    pub fn rebuild_pathing(&mut self, graph: &mut RegionGraph) {
        // Topology changes (Phase 1)
        if !self.cch_dirty_chunks.is_empty() {
            self.supersede_pending_cch();
            self.cch_graph = CchGraph::build(graph);
            self.cch_dirty_chunks.clear();
            self.metric_dirty = false; // Phase 1 includes customize
            self.flow_fields.mark_all_dirty();
            log_road_connectivity(graph);
        } else if self.metric_dirty {
            // Metric-only change (Phase 2)
            self.cch_graph.customize(graph);
            self.metric_dirty = false;
        }
    }

    /// Rebuilds the routing hierarchy if it has been marked dirty.
    pub fn rebuild_pathing_if_dirty(&mut self, graph: &mut RegionGraph) {
        if !self.cch_dirty_chunks.is_empty() || self.metric_dirty {
            self.rebuild_pathing(graph);
        }
    }

    /// What identifies the graph the flow fields are built on (`SIM-02-I`): the routing
    /// hierarchy's build generation and metric revision, which every topology or edge cost
    /// change moves once the hierarchy is rebuilt. O(1).
    pub(crate) fn flow_graph_revision(
        &self,
    ) -> crate::simulation::pathing::flow_field::FlowGraphRevision {
        crate::simulation::pathing::flow_field::FlowGraphRevision {
            cch_build: self.cch_graph.build_generation,
            cch_metric: self.cch_graph.metric_revision,
        }
    }

    /// Builds the CCH from scratch and immediately runs the connectivity check.
    ///
    /// Use this in editor paths that call `CchGraph::build` directly rather than going
    /// through `rebuild_pathing`. This ensures the `[ROAD_NET]` disconnection warning
    /// fires on every structural road edit, not only during simulation ticks.
    pub fn rebuild_cch_and_check(&mut self, graph: &RegionGraph) {
        self.supersede_pending_cch();
        self.cch_graph = CchGraph::build(graph);
        log_road_connectivity(graph);
    }

    /// Marks the chunk containing this world-space point as requiring CCH rebuild.
    pub fn mark_point_dirty(&mut self, pos: Vector3) {
        let coords = RegionGraph::get_chunk_coords(pos);
        self.cch_dirty_chunks.insert(coords);
    }

    /// Marks the provided road edges and nodes dirty in the roadbed.
    pub fn mark_surface_dirty_from_sets(
        &mut self,
        edge_ids: &HashSet<usize>,
        node_ids: &HashSet<u32>,
    ) {
        for &edge_idx in edge_ids {
            self.roadbed.mark_edge_dirty(edge_idx);
        }
        for &node_id in node_ids {
            self.roadbed.mark_node_dirty(node_id);
        }
    }

    /// Marks the provided nodes plus all of their incident non-deleted edges dirty.
    pub fn mark_surface_dirty_for_nodes(&mut self, graph: &RegionGraph, node_ids: &HashSet<u32>) {
        let mut edge_ids = HashSet::new();
        for &node_id in node_ids {
            let valid = graph.get_valid_node(node_id);
            if valid as usize >= graph.node_adjacency_count() {
                continue;
            }
            for &edge_idx in graph.node_adjacency(valid) {
                if !graph.edge(edge_idx).deleted {
                    edge_ids.insert(edge_idx);
                }
            }
        }
        self.mark_surface_dirty_from_sets(&edge_ids, node_ids);
    }

    /// Returns the exact node-profile scope consumed by bulk road finalization.
    pub(crate) fn bulk_surface_profile_nodes(
        &self,
        graph: &RegionGraph,
        dirty_edges: &HashSet<usize>,
    ) -> HashSet<u32> {
        let mut affected_nodes = self
            .roadbed
            .dirty_nodes()
            .iter()
            .copied()
            .map(|node_id| graph.get_valid_node(node_id))
            .collect::<HashSet<_>>();
        for &edge_idx in dirty_edges {
            if edge_idx >= graph.edge_count() || graph.edge(edge_idx).deleted {
                continue;
            }
            let edge = graph.edge(edge_idx);
            affected_nodes.insert(graph.get_valid_node(edge.start_node));
            affected_nodes.insert(graph.get_valid_node(edge.end_node));
        }
        affected_nodes
    }

    fn cleanup_duplicate_edges(&mut self, graph: &mut RegionGraph) {
        let mut seen = std::collections::HashSet::new();
        let mut to_remove = Vec::new();

        for (i, edge) in graph.edges().iter().enumerate() {
            if edge.deleted {
                continue;
            }
            let pair = if edge.start_node < edge.end_node {
                (edge.start_node, edge.end_node)
            } else {
                (edge.end_node, edge.start_node)
            };

            if seen.contains(&pair) || edge.start_node == edge.end_node {
                to_remove.push(i);
            } else {
                seen.insert(pair);
            }
        }

        for &index in &to_remove {
            graph.edges[index].deleted = true;
        }
        if !to_remove.is_empty() {
            graph.rebuild_adjacency_list();
        }
    }
}

/// Performs a BFS over car-accessible nodes and logs connected-component stats.
///
/// BFS connectivity check run after every CCH topology rebuild.
///
/// Disconnected components are always reported to stdout so they appear in any log
/// regardless of which debug flags are active — a disconnected CCH is a P0 routing
/// failure and must never be silently swallowed. The "fully connected" confirmation
/// is kept behind `--debug traffic` (stderr) to avoid log noise in normal runs.
fn log_road_connectivity(graph: &RegionGraph) {
    use std::collections::{HashSet, VecDeque};

    // Collect all canonical nodes that have at least one active car edge.
    let mut car_nodes: HashSet<u32> = HashSet::new();
    let mut total_car_edges = 0usize;
    for edge in graph.edges() {
        if edge.deleted || (edge.allowed_types & TransitFlags::CAR) == 0 {
            continue;
        }
        total_car_edges += 1;
        car_nodes.insert(graph.get_valid_node(edge.start_node));
        car_nodes.insert(graph.get_valid_node(edge.end_node));
    }

    if car_nodes.is_empty() {
        crate::traffic_log!("[ROAD_NET] CCH rebuilt: no car-accessible edges");
        return;
    }

    // BFS to identify connected components (treating each edge as undirected).
    let mut visited: HashSet<u32> = HashSet::new();
    let mut components: Vec<(usize, u32)> = Vec::new(); // (size, anchor_node)

    for &start in &car_nodes {
        if visited.contains(&start) {
            continue;
        }
        let mut queue = VecDeque::new();
        let mut size = 0usize;
        queue.push_back(start);
        visited.insert(start);
        while let Some(node) = queue.pop_front() {
            size += 1;
            if (node as usize) < graph.node_adjacency_count() {
                for &edge_idx in graph.node_adjacency(node) {
                    let e = graph.edge(edge_idx);
                    if e.deleted || (e.allowed_types & TransitFlags::CAR) == 0 {
                        continue;
                    }
                    for &nb_raw in &[e.start_node, e.end_node] {
                        let nb = graph.get_valid_node(nb_raw);
                        if car_nodes.contains(&nb) && !visited.contains(&nb) {
                            visited.insert(nb);
                            queue.push_back(nb);
                        }
                    }
                }
            }
        }
        components.push((size, start));
    }

    let total_nodes = car_nodes.len();
    let n_components = components.len();
    // Sort largest component first.
    components.sort_by_key(|a| std::cmp::Reverse(a.0));

    if n_components == 1 {
        crate::traffic_log!(
            "[ROAD_NET] CCH rebuilt: edges={} car_nodes={} → 1 component, fully connected ✓",
            total_car_edges, total_nodes
        );
    } else {
        crate::traffic_log!(
            "[ROAD_NET] CCH rebuilt: edges={} car_nodes={} → {} DISCONNECTED components ← NET-01",
            total_car_edges, total_nodes, n_components
        );
        for (idx, (size, anchor)) in components.iter().enumerate() {
            let pos = graph.node(*anchor).pos;
            let tag = if idx == 0 { "largest" } else { "ISOLATED" };
            crate::traffic_log!(
                "[ROAD_NET]   component {}: {} nodes, anchor=N{} ({:.1},{:.1}) [{}]",
                idx, size, anchor, pos.x, pos.z, tag
            );
        }
    }
}

/// Automated tests for intersection clipping.
pub mod test_clips;
/// Automated tests for pedestrian movement through junctions.
pub mod test_ped_junction;
/// Automated tests for topology operations (add/split/merge).
pub mod test_topology;
/// Automated tests for vehicle U-turn constraints.
pub mod test_uturn;
#[cfg(test)]
mod test_pockets;
