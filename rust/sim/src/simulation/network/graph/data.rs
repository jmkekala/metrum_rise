// SPDX-License-Identifier: GPL-3.0-or-later

//! Core graph data structures: Nodes, Edges, and the RegionGraph container.

use super::super::types::*;
use super::{RoadMedian, RoadParking, RoadPocket, RoundaboutRing, SidewalkSides, SidewalkWidths};
use godot::prelude::*;
use rayon::prelude::*;
use rstar::{AABB, PointDistance, RTree, RTreeObject};
use std::collections::{HashMap, HashSet};

/// A spatial index entry for a road edge.
#[derive(Clone, Copy, Debug)]
pub struct EdgeEntry {
    /// The index of the edge in the [`RegionGraph::edges`] list.
    pub edge_idx: usize,
    /// The tightest possible axis-aligned bounding box (AABB) in the XZ plane.
    pub envelope: AABB<[f32; 2]>,
}

impl PartialEq for EdgeEntry {
    fn eq(&self, other: &Self) -> bool {
        self.edge_idx == other.edge_idx
    }
}

impl Eq for EdgeEntry {}

impl RTreeObject for EdgeEntry {
    type Envelope = AABB<[f32; 2]>;
    fn envelope(&self) -> Self::Envelope {
        self.envelope
    }
}

impl PointDistance for EdgeEntry {
    fn distance_2(&self, point: &[f32; 2]) -> f32 {
        self.envelope.distance_2(point)
    }
}

/// A junction or endpoint in the road graph.
#[derive(Clone)]
pub struct Node {
    /// World-space 3-D position (metres). Y component reflects terrain height.
    pub pos: Vector3,
    /// Classification of the node (junction or road end, border connection, lane transition, etc.).
    pub node_type: NodeType,
    /// Turn restriction table for vehicles at this junction.
    ///
    /// Key `(from_edge, from_lane)` -> list of `(to_edge, to_lane)` pairs that are permitted.
    /// If the key is absent, all turns from that edge/lane are allowed (open junction).
    /// Pedestrians bypass this table entirely.
    pub lane_connections: HashMap<(usize, i8), Vec<(usize, i8)>>,
    /// Manually enforced crosswalks: Key `edge_id` -> bool override (true = force, false = disable).
    /// If an edge ID is missing, default procedural generation decides.
    pub crosswalk_overrides: HashMap<usize, bool>,
    /// Whether an edit retired this node (`ROAD-124`): a node the player never placed, left
    /// without a road by its tool (a removed pocket's transition, the junction a ring replaced,
    /// a removed ring's node without an arm). It is a hole, as a merged node is but without an
    /// alias: in no index, never snapped to, its other fields read by no one, saved as no row
    /// and loaded as a retired hole. Ids are never reused, so only an undo brings it back.
    pub retired: bool,
    /// The surface radius in metres of the turning circle at this road end (`ROAD-149`), `None`
    /// at every other node. The player places it; the road's one arm ends in an open paved disc
    /// about the node instead of its round cap ([`super::super::turning_circles`]).
    pub turning_circle: Option<f32>,
}

/// A directed road segment connecting two [`Node`]s.
#[derive(Clone, Default)]
pub struct Edge {
    /// Index of the start node in [`RegionGraph::nodes`].
    pub start_node: u32,
    /// Index of the end node in [`RegionGraph::nodes`].
    pub end_node: u32,
    /// The dominant transit mode this edge was built for (Road, Foot, etc.).
    pub primary_type: TransitType,
    /// Bitmask of permitted transit modes. Bit 0 = Foot, Bit 1 = Road/Car.
    pub allowed_types: u8,
    /// Classification (Standard, Bridge, Tunnel). Multi-modal foundation (Item 26).
    pub class: EdgeClass,
    /// Carriageway width in metres, the median included (`ROAD-80`), kerbs and sidewalks
    /// excluded: the roadbed profile adds those (`roadbed::RoadProfile::for_edge`).
    pub width: f32,
    /// Number of forward (start->end) vehicle lanes.
    pub fwd_lanes: u8,
    /// Number of backward (end->start) vehicle lanes.
    pub bkw_lanes: u8,
    /// Design speed in m/s used for pathfinding cost calculation.
    pub speed_limit: f32,
    /// Pre-computed traversal cost (seconds): the length at `speed_limit`, with no grade term.
    /// Updated by [`crate::simulation::pathing::cost::CostCalculator::calculate_costs`].
    pub base_cost: f32,
    /// Arc length of `physical_geometry` in metres.
    pub physical_length: f32,
    /// Horizontal metres along the roadbed centreline from the start node to this arm's mouth in
    /// that node's junction layout; zero at plain road ends and pass-through nodes. Lanes stop here,
    /// and the junction profile solve pins the arm to its node plane up to it.
    pub start_clip: f32,
    /// As `start_clip`, from the end node.
    pub end_clip: f32,
    /// Unclipped polyline control points (may extend into junction areas), used for zoning placement.
    pub geometry: Vec<Vector3>,
    /// Independently eased height profile on the control polyline's XZ alignment, used for
    /// road rendering and agent movement. Support knots may differ; rendering applies clips.
    pub physical_geometry: Vec<Vector3>,
    /// All O(E) scans must skip edges where `deleted == true`.
    pub deleted: bool,
    /// When `true` the building allocator will not place buildings along this edge.
    /// Set by a road type with zoning off (`ROAD-101`; never from the speed) and
    /// player-toggleable in the road inspector. A side without a sidewalk takes no buildings
    /// whatever this says ([`Edge::zones_side`], `ROAD-109`).
    pub no_building_spawn: bool,
    /// When `true` the road has no street lights (`ROAD-59`): set by a road type with street
    /// lights off (`ROAD-101`). Visual only: no simulation system reads it.
    pub no_street_lights: bool,
    /// When `true` the road is gravel (`ROAD-148`): a plain road ([`Edge::validate_gravel`])
    /// without paint or a posted limit, at a fifth of a paved road's cost weight, its walking
    /// room at the carriageway's level ([`Edge::lies_level`]). Edits, meshes, costs and the
    /// build of the walking lanes read it; routing, parcels and the tick never do.
    pub gravel: bool,
    /// Controls whether buildings along this edge may directly use only same-side lanes or both carriageways for car access.
    pub vehicle_frontage_access: VehicleFrontageAccess,
    /// The median between the two lane groups, if any (`ROAD-80`).
    pub median: Option<RoadMedian>,
    /// Kerbside parking lanes (`PARK-05`), included in `width`.
    pub parking: RoadParking,
    /// The turn pocket at one of the edge's ends, if any (`ROAD-95`); its lanes are counted in
    /// `fwd_lanes` / `bkw_lanes` and `width`.
    pub pocket: Option<RoadPocket>,
    /// The sides of a car road that carry a sidewalk (`ROAD-107`); `FOOT` is set exactly when it
    /// has one ([`Edge::set_sidewalks`]). `NONE` on a walkway and on a road without sidewalks.
    pub sidewalks: SidewalkSides,
    /// Per-side widths including the kerb, in the same forward frame as `sidewalks`.
    pub sidewalk_widths: SidewalkWidths,
    /// The roundabout ring this edge belongs to, if any (`ROAD-62`). A ring edge is one-way in
    /// the ring's sense of travel, carries its sidewalk on the outer side only and keeps its
    /// shape: only the roundabout's own edits change it (`network::roundabouts`).
    pub roundabout: Option<RoundaboutRing>,
}

// Routing and lanes read edges in bulk: growth here costs them all.
const _: () = assert!(std::mem::size_of::<Edge>() == 120);

impl Edge {
    /// Whether a door on `side` (1 left, -1 right) is reached on foot (`ROAD-109`): that side of
    /// a road has a sidewalk, and a walkway is its own path on both. `O(1)`.
    pub(crate) fn walked_on_side(&self, side: i8) -> bool {
        self.primary_type == TransitType::Foot || self.sidewalk_sides().on_building_side(side)
    }

    /// Whether `side` (1 left, -1 right) of this edge zones (`ROAD-109`): it is walked
    /// ([`Self::walked_on_side`]) and the road is not closed to buildings. Cells, lots and
    /// [`RegionGraph::takes_buildings`] all read this. `O(1)`.
    pub(crate) fn zones_side(&self, side: i8) -> bool {
        !self.no_building_spawn && self.walked_on_side(side)
    }

    /// Whether either side zones ([`Self::zones_side`]). `O(1)`.
    pub(crate) fn zones_any_side(&self) -> bool {
        self.zones_side(1) || self.zones_side(-1)
    }

    /// Returns permitted traversal modes in one direction of a live edge.
    /// Walking is bidirectional; every other mode requires a lane in that direction.
    #[inline]
    pub(crate) fn traversal_flags(&self, is_fwd: bool) -> u8 {
        let lanes = if is_fwd {
            self.fwd_lanes
        } else {
            self.bkw_lanes
        };
        if lanes > 0 {
            self.allowed_types
        } else {
            self.allowed_types & TransitFlags::FOOT
        }
    }
}

/// A unified directed graph representing the road and transit network of the entire region.
///
/// High-performance road network graph using a Structure-of-Arrays (SoA) layout.
/// and global pathfinding (CCH/CRP). It owns all nodes, edges, and the spatial acceleration grid.
///
/// This is the central data structure of the simulation. All pathfinding, zoning,
/// agent movement, and building placement operate on this graph.
#[derive(Clone)]
pub struct RegionGraph {
    /// All road nodes (junctions and endpoints). Indexed by node ID (`u32`).
    pub(in crate::simulation::network) nodes: Vec<Node>,
    /// All road edges (segments). Indexed by edge ID (`usize`). Includes soft-deleted entries.
    pub(in crate::simulation::network) edges: Vec<Edge>,
    /// Node alias map for the union-find structure used during node merging.
    /// Maps a node ID to its canonical representative after `unite_nodes`.
    pub(in crate::simulation::network) node_aliases: HashMap<u32, u32>,
    /// Spatial acceleration structure for edges: RTree of EdgeEntry.
    /// Query via [`get_edges_near_point`](Self::get_edges_near_point); do not access directly.
    pub(in crate::simulation::network) spatial_edge_rt: RTree<EdgeEntry>,
    /// Adjacency list: node ID -> list of outgoing edge indices. Rebuilt after every road edit.
    pub(in crate::simulation::network) adjacency: Vec<Vec<usize>>,
    /// Spatial acceleration structure for nodes: 16 m grid chunks -> node IDs.
    pub(in crate::simulation::network) spatial_node_grid: HashMap<(i32, i32), Vec<u32>>,
    // Bumped by `set_node_type`, which changes a node's role without a topology edit (and so
    // without a CCH rebuild); caches of node roles key on it.
    node_role_revision: u64,
    // By edge, what the lane build measured of it; `None` for a road without walking lanes.
    pub(super) foot_metres: Vec<Option<super::FootMetres>>,
    // By edge, the day's traffic so far (`CIV-02`).
    pub(super) traffic: super::traffic::EdgeTraffic,
}

impl RegionGraph {
    /// [`Clone::clone`] with its fields cloned on the pool (`ROAD-68-G` part 7): each field by its
    /// own `clone`, the node, edge and adjacency records in parallel and collected in order, so
    /// the copy equals `clone()`'s field for field. For the commit's one graph copy, which a
    /// single thread made in about 2.4 ms at 100k residents. Call it on a pool worker or inside
    /// `crate::thread_pools::install`. `O(graph / P)`.
    pub fn clone_on_pool(&self) -> Self {
        // Destructured whole, so a new field cannot be left out of the copy.
        let Self {
            nodes,
            edges,
            node_aliases,
            spatial_edge_rt,
            adjacency,
            spatial_node_grid,
            node_role_revision,
            foot_metres,
            traffic,
        } = self;
        let ((nodes, edges), ((spatial_edge_rt, adjacency), (node_aliases, spatial_node_grid))) =
            rayon::join(
                || {
                    rayon::join(
                        || nodes.par_iter().cloned().collect(),
                        || edges.par_iter().cloned().collect(),
                    )
                },
                || {
                    rayon::join(
                        || {
                            rayon::join(
                                || spatial_edge_rt.clone(),
                                || adjacency.par_iter().cloned().collect(),
                            )
                        },
                        || rayon::join(|| node_aliases.clone(), || spatial_node_grid.clone()),
                    )
                },
            );
        Self {
            nodes,
            edges,
            node_aliases,
            spatial_edge_rt,
            adjacency,
            spatial_node_grid,
            node_role_revision: *node_role_revision,
            foot_metres: foot_metres.clone(),
            traffic: traffic.clone(),
        }
    }
}

/// Local authoritative graph checkpoint used by the bounded undo history.
pub struct RegionGraphUndoDelta {
    original_node_count: usize,
    original_edge_count: usize,
    nodes: Vec<(u32, Node)>,
    edges: Vec<(usize, Edge)>,
    aliases: Vec<(u32, Option<u32>)>,
}

impl RegionGraphUndoDelta {
    /// Combines chronological local edits, keeping the earliest record for each original id.
    /// Appended records disappear at the first checkpoint's counts. O(records log records).
    pub fn combine(mut first: Self, later: impl IntoIterator<Item = Self>) -> Self {
        for delta in later {
            first.nodes.extend(
                delta
                    .nodes
                    .into_iter()
                    .filter(|(id, _)| (*id as usize) < first.original_node_count),
            );
            first.edges.extend(
                delta
                    .edges
                    .into_iter()
                    .filter(|(id, _)| *id < first.original_edge_count),
            );
            first.aliases.extend(
                delta
                    .aliases
                    .into_iter()
                    .filter(|(id, _)| (*id as usize) < first.original_node_count),
            );
        }
        first.nodes.sort_by_key(|(id, _)| *id);
        first.nodes.dedup_by_key(|(id, _)| *id);
        first.edges.sort_by_key(|(id, _)| *id);
        first.edges.dedup_by_key(|(id, _)| *id);
        first.aliases.sort_by_key(|(id, _)| *id);
        first.aliases.dedup_by_key(|(id, _)| *id);
        first
    }

    /// The live roads this inverse keeps, each with the sidewalks it would give them back: what
    /// an undo must check against the doors on them (`ROAD-109`). O(records).
    pub fn restored_sidewalks(&self) -> impl Iterator<Item = (usize, SidewalkSides)> + '_ {
        self.edges
            .iter()
            .filter(|(_, edge)| !edge.deleted)
            .map(|(id, edge)| (*id, edge.sidewalk_sides()))
    }

    /// The nodes this inverse gives back, as they stood before the edit. O(1) a record.
    pub(crate) fn stored_nodes(&self) -> impl Iterator<Item = (u32, &Node)> + '_ {
        self.nodes.iter().map(|(id, node)| (*id, node))
    }

    /// Returns every topology ID whose pre-edit record is stored by this inverse.
    pub(crate) fn stored_topology_ids(&self) -> (HashSet<usize>, HashSet<u32>) {
        let edge_ids = self
            .edges
            .iter()
            .map(|(edge_idx, _)| *edge_idx)
            .collect::<HashSet<_>>();
        let mut node_ids = self
            .nodes
            .iter()
            .map(|(node_id, _)| *node_id)
            .collect::<HashSet<_>>();
        for &(alias, canonical) in &self.aliases {
            node_ids.insert(alias);
            if let Some(canonical) = canonical {
                node_ids.insert(canonical);
            }
        }
        (edge_ids, node_ids)
    }

    /// Returns every stored or subsequently appended topology ID affected by this inverse.
    pub fn affected_topology_ids(
        &self,
        current_node_count: usize,
        current_edge_count: usize,
    ) -> (HashSet<usize>, HashSet<u32>) {
        let (mut edge_ids, mut node_ids) = self.stored_topology_ids();
        edge_ids.extend(self.original_edge_count..current_edge_count);

        node_ids.extend(
            (self.original_node_count..current_node_count)
                .filter_map(|node_id| u32::try_from(node_id).ok()),
        );
        (edge_ids, node_ids)
    }
}

impl Default for RegionGraph {
    fn default() -> Self {
        Self::new()
    }
}

impl RegionGraph {
    /// Whether `edge_idx` gives frontage on the ground: a live standard road that is no tunnel's
    /// approach. A bridge or tunnel span stands off the ground (`ROAD-61`), and an approach runs
    /// in its walled trench (round R8h, the user's rule: no frontage along a tunnel's entry), so
    /// no zoning cell, lot, parcel, driveway or entrance fronts them. The approach is the whole
    /// span the roadbed retains (`roadbed::is_tunnel_approach`), from topology alone.
    /// `O(degree)` at each end.
    pub fn fronts_ground(&self, edge_idx: usize) -> bool {
        let edge = self.edge(edge_idx);
        !edge.deleted
            && edge.class == EdgeClass::Standard
            && !crate::simulation::network::roadbed::is_tunnel_approach(self, edge_idx)
    }

    /// Whether `node_id` stands on the ground (`ROAD-99`): a live standard edge meets it, the
    /// roadbed's notion of a grounded node piece. A road on the ground meets a structure only at
    /// such a node (a bridge's abutment); a node where only bridges or tunnels meet (a bridge's
    /// bend) stands off the ground. `O(degree)`.
    pub fn grounded_node(&self, node_id: u32) -> bool {
        let node_id = self.get_valid_node(node_id);
        (node_id as usize) < self.adjacency.len()
            && self.adjacency[node_id as usize].iter().any(|&edge_idx| {
                let edge = self.edge(edge_idx);
                !edge.deleted && edge.class == EdgeClass::Standard
            })
    }

    /// Whether a building may stand on `side` of `edge_idx` (`ROAD-109`): that side zones
    /// ([`Edge::zones_side`]) and the road fronts the ground ([`Self::fronts_ground`]). The one
    /// rule lots, parcels, explicit sites, attachment repair and road-side connections read.
    pub fn takes_buildings(&self, edge_idx: usize, side: i8) -> bool {
        self.edge(edge_idx).zones_side(side) && self.fronts_ground(edge_idx)
    }

    /// Creates a new, empty road graph.
    pub fn new() -> Self {
        Self {
            nodes: Vec::new(),
            edges: Vec::new(),
            node_aliases: std::collections::HashMap::new(),
            spatial_edge_rt: RTree::new(),
            adjacency: Vec::new(),
            spatial_node_grid: HashMap::new(),
            node_role_revision: 0,
            foot_metres: Vec::new(),
            traffic: Default::default(),
        }
    }

    /// Captures graph records that can be changed by a polyline edit and nearby junction solving.
    pub fn capture_undo_for_polyline(
        &self,
        points: &[Vector3],
        margin_m: f32,
    ) -> RegionGraphUndoDelta {
        let margin_m = margin_m.max(0.0);
        let mut edge_ids = HashSet::new();
        let mut node_ids = HashSet::new();
        for segment in points.windows(2) {
            let min = Vector3::new(
                segment[0].x.min(segment[1].x) - margin_m,
                0.0,
                segment[0].z.min(segment[1].z) - margin_m,
            );
            let max = Vector3::new(
                segment[0].x.max(segment[1].x) + margin_m,
                0.0,
                segment[0].z.max(segment[1].z) + margin_m,
            );
            edge_ids.extend(self.get_edges_near_aabb(min, max));
            node_ids.extend(self.get_nodes_near_aabb(min, max));
        }
        self.capture_undo_for_local_topology(edge_ids, node_ids)
    }

    /// Captures specified topology plus one incident edge ring used by junction profile solving.
    pub fn capture_undo_for_local_topology(
        &self,
        mut edge_ids: HashSet<usize>,
        mut node_ids: HashSet<u32>,
    ) -> RegionGraphUndoDelta {
        for &edge_idx in edge_ids.clone().iter() {
            let Some(edge) = self.edges.get(edge_idx) else {
                continue;
            };
            node_ids.insert(self.get_valid_node(edge.start_node));
            node_ids.insert(self.get_valid_node(edge.end_node));
        }
        for &node_id in node_ids.clone().iter() {
            let canonical = self.get_valid_node(node_id);
            node_ids.insert(canonical);
            if let Some(incident) = self.adjacency.get(canonical as usize) {
                edge_ids.extend(incident.iter().copied());
            }
        }
        for &edge_idx in &edge_ids {
            let Some(edge) = self.edges.get(edge_idx) else {
                continue;
            };
            node_ids.insert(self.get_valid_node(edge.start_node));
            node_ids.insert(self.get_valid_node(edge.end_node));
        }

        let mut nodes = node_ids
            .iter()
            .filter_map(|&node_id| {
                self.nodes
                    .get(node_id as usize)
                    .cloned()
                    .map(|node| (node_id, node))
            })
            .collect::<Vec<_>>();
        nodes.sort_by_key(|(node_id, _)| *node_id);
        let mut edges = edge_ids
            .iter()
            .filter_map(|&edge_idx| {
                self.edges
                    .get(edge_idx)
                    .cloned()
                    .map(|edge| (edge_idx, edge))
            })
            .collect::<Vec<_>>();
        edges.sort_by_key(|(edge_idx, _)| *edge_idx);

        let mut alias_keys = node_ids;
        for (&alias, &canonical) in &self.node_aliases {
            if alias_keys.contains(&canonical) {
                alias_keys.insert(alias);
            }
        }
        let mut aliases = alias_keys
            .into_iter()
            .map(|node_id| (node_id, self.node_aliases.get(&node_id).copied()))
            .collect::<Vec<_>>();
        aliases.sort_by_key(|(node_id, _)| *node_id);

        RegionGraphUndoDelta {
            original_node_count: self.nodes.len(),
            original_edge_count: self.edges.len(),
            nodes,
            edges,
            aliases,
        }
    }

    /// Captures the complete graph for legacy callers that have no spatial edit scope.
    pub fn capture_full_undo(&self) -> RegionGraphUndoDelta {
        self.capture_undo_for_local_topology(
            (0..self.edges.len()).collect(),
            (0..self.nodes.len())
                .map(|node_id| node_id as u32)
                .collect(),
        )
    }

    /// Installs a checkpoint's records and record counts and repairs adjacency and both spatial
    /// indices for the records it touches only (`ROAD-68-E`): the records the
    /// checkpoint captured, in `O(delta records * log edges)`. A checkpoint captured
    /// from another graph replicates that graph's records here; it must then cover every record
    /// past this graph's counts. A node whose role the restore changes (a border connection's
    /// undo, `ROAD-122`) moves the role revision, as [`Self::set_node_type`] does.
    pub fn restore_undo_delta_local(&mut self, delta: &RegionGraphUndoDelta) {
        let (edge_count, node_count) = (delta.original_edge_count, delta.original_node_count);
        if delta.nodes.iter().any(|(node_id, node)| {
            self.nodes
                .get(*node_id as usize)
                .is_some_and(|live| live.node_type != node.node_type)
        }) {
            self.node_role_revision += 1;
        }
        // Detach every record whose slot is replaced or dropped, from its current state.
        let replaced_edges: HashSet<usize> = delta
            .edges
            .iter()
            .map(|(edge_idx, _)| *edge_idx)
            .chain(edge_count..self.edges.len())
            .filter(|&edge_idx| edge_idx < self.edges.len())
            .collect();
        let mut touched_nodes: HashSet<u32> = delta.nodes.iter().map(|(id, _)| *id).collect();
        for &edge_idx in &replaced_edges {
            let edge = &self.edges[edge_idx];
            touched_nodes.extend([edge.start_node, edge.end_node]);
            if !edge.deleted {
                self.remove_from_spatial_index(edge_idx);
            }
        }
        let live_nodes = self.nodes.len();
        let detached_nodes: Vec<usize> = delta
            .nodes
            .iter()
            .map(|(id, _)| *id as usize)
            .chain(node_count..live_nodes)
            .filter(|&id| id < live_nodes)
            .collect();
        for node_id in detached_nodes {
            let pos = self.nodes[node_id].pos;
            self.remove_node_from_spatial_index(node_id as u32, pos);
        }
        self.edges.resize_with(edge_count, Edge::default);
        self.traffic.resize(edge_count);
        let placeholder = || Node {
            pos: Vector3::ZERO,
            node_type: NodeType::default(),
            lane_connections: HashMap::new(),
            crosswalk_overrides: HashMap::new(),
            retired: false,
            turning_circle: None,
        };
        self.nodes.resize_with(node_count, placeholder);
        self.adjacency.resize_with(node_count, Vec::new);
        for (node_id, node) in &delta.nodes {
            if let Some(target) = self.nodes.get_mut(*node_id as usize) {
                target.clone_from(node);
            }
        }
        for (edge_idx, edge) in &delta.edges {
            if let Some(target) = self.edges.get_mut(*edge_idx) {
                target.clone_from(edge);
                touched_nodes.extend([edge.start_node, edge.end_node]);
            }
        }
        self.node_aliases
            .retain(|&node_id, _| (node_id as usize) < node_count);
        for &(node_id, previous) in &delta.aliases {
            if let Some(canonical) = previous {
                self.node_aliases.insert(node_id, canonical);
            } else {
                self.node_aliases.remove(&node_id);
            }
        }
        // Adjacency holds the live edges at each raw endpoint in ascending order, as
        // `rebuild_adjacency_list` builds it.
        for &node_id in &touched_nodes {
            if let Some(incident) = self.adjacency.get_mut(node_id as usize) {
                incident.retain(|edge_idx| !replaced_edges.contains(edge_idx));
            }
        }
        for (edge_idx, edge) in &delta.edges {
            if *edge_idx < edge_count && !edge.deleted {
                for node in [edge.start_node, edge.end_node] {
                    self.adjacency[node as usize].push(*edge_idx);
                }
            }
        }
        for &node_id in &touched_nodes {
            if let Some(incident) = self.adjacency.get_mut(node_id as usize) {
                incident.sort_unstable();
                incident.dedup();
            }
        }
        for (edge_idx, _) in &delta.edges {
            if *edge_idx < edge_count {
                self.add_to_spatial_index(*edge_idx);
            }
        }
        for (node_id, _) in &delta.nodes {
            if (*node_id as usize) < node_count {
                self.add_node_to_spatial_index(*node_id);
            }
        }
    }

    /// Whether a node's turn rule keyed by `(edge_idx, lane_idx)` restricts vehicles. Pedestrian
    /// routes through a junction are recorded as rules too, sidewalks under lane index ±100 and
    /// footpaths under their own edge, so neither puts the junction into vehicle whitelist mode.
    pub fn is_vehicle_turn_rule(&self, edge_idx: usize, lane_idx: i8) -> bool {
        lane_idx != 100
            && lane_idx != -100
            && !self
                .edges
                .get(edge_idx)
                .is_some_and(|edge| edge.primary_type == TransitType::Foot)
    }

    /// Returns the total number of nodes in the graph (including any that were merged).
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Returns the total number of nodes in the adjacency list.
    pub fn node_adjacency_count(&self) -> usize {
        self.adjacency.len()
    }

    /// The live edges at a node. `O(1)`.
    pub fn incident_edges(&self, node_id: u32) -> &[usize] {
        &self.adjacency[node_id as usize]
    }

    /// Returns the number of edges incident to a specific node.
    pub fn node_adjacency_count_at(&self, node_id: u32) -> usize {
        self.adjacency[node_id as usize].len()
    }

    /// Whether a vehicle may reverse onto its arrival edge at a node without explicit turn
    /// connections: only at a dead end, matching the lane builder's U-turn connectors.
    pub fn open_node_allows_u_turn(&self, node_id: u32) -> bool {
        self.node_adjacency_count_at(node_id) <= 1
    }

    /// Returns the total number of edges in the graph (including soft-deleted slots).
    pub fn edge_count(&self) -> usize {
        self.edges.len()
    }

    /// Returns a direct reference to a node by ID.
    /// # Panics
    /// Panics if the ID is out of bounds.
    pub fn node(&self, id: u32) -> &Node {
        &self.nodes[id as usize]
    }

    /// Returns a reference to a node by ID, or None if out of bounds.
    pub fn get_node(&self, id: u32) -> Option<&Node> {
        self.nodes.get(id as usize)
    }

    /// Returns a direct reference to an edge by ID.
    /// # Panics
    /// Panics if the ID is out of bounds.
    pub fn edge(&self, id: usize) -> &Edge {
        &self.edges[id]
    }

    /// Returns a reference to an edge by ID, or None if out of bounds.
    pub fn get_edge(&self, id: usize) -> Option<&Edge> {
        self.edges.get(id)
    }

    /// Returns a reference to the entire node list.
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// Returns a reference to the entire edge list.
    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }

    /// Returns a reference to the adjacency list for a specific node.
    pub fn node_adjacency(&self, node_id: u32) -> &[usize] {
        &self.adjacency[node_id as usize]
    }

    /// Counts non-deleted edges incident to a node's canonical representative.
    pub fn live_node_connection_count(&self, node_id: u32) -> usize {
        let valid = self.get_valid_node(node_id);
        if valid as usize >= self.adjacency.len() {
            return 0;
        }
        self.adjacency[valid as usize]
            .iter()
            .filter(|&&edge_idx| self.edges.get(edge_idx).is_some_and(|edge| !edge.deleted))
            .count()
    }

    /// Returns whether this ID owns a live node rather than a retired alias.
    pub fn is_live_canonical_node(&self, node_id: u32) -> bool {
        self.get_valid_node(node_id) == node_id && self.node_has_live_incident_edge(node_id)
    }

    /// Returns true when a node still participates in at least one non-deleted edge.
    pub fn node_has_live_incident_edge(&self, node_id: u32) -> bool {
        self.live_node_connection_count(node_id) > 0
    }

    /// Returns the full adjacency list.
    pub fn adjacency(&self) -> &[Vec<usize>] {
        &self.adjacency
    }

    /// Returns a mutable reference to the edge at `id`.
    pub fn edge_mut(&mut self, id: usize) -> &mut Edge {
        &mut self.edges[id]
    }

    /// Sets the [`NodeType`] of the node at `node_id`.
    pub fn set_node_type(&mut self, node_id: u32, node_type: NodeType) {
        self.nodes[node_id as usize].node_type = node_type;
        self.node_role_revision += 1;
    }

    /// Revision of node roles set outside topology edits; see [`Self::set_node_type`].
    pub fn node_role_revision(&self) -> u64 {
        self.node_role_revision
    }

    /// Sets the world-space position of the node at `node_id`.
    pub fn set_node_pos(&mut self, node_id: u32, pos: Vector3) {
        self.nodes[node_id as usize].pos = pos;
    }

    /// Removes the lane-routing entry for `key` at node `node_id`.
    pub fn remove_lane_connection(&mut self, node_id: u32, key: (usize, i8)) {
        if let Some(node) = self.nodes.get_mut(node_id as usize) {
            node.lane_connections.remove(&key);
        }
    }

    /// Moves node `node_id`'s turn rules from arm `old_edge` to `new_edge`, in their keys and
    /// targets, lane indices kept: a split whose second half `new_edge` now reaches the node in
    /// the old edge's direction (`ROAD-103`). `new_edge` must not be an arm of the node yet.
    /// O(rules at the node); allocates only when a rule names `old_edge`.
    pub(crate) fn move_node_rules_to_edge(
        &mut self,
        node_id: u32,
        old_edge: usize,
        new_edge: usize,
    ) {
        let rules = &mut self.nodes[node_id as usize].lane_connections;
        let names_old = |rules: &HashMap<(usize, i8), Vec<(usize, i8)>>| {
            rules
                .iter()
                .any(|(key, targets)| key.0 == old_edge || targets.iter().any(|t| t.0 == old_edge))
        };
        if !names_old(rules) {
            return;
        }
        let moved: Vec<_> = rules.drain().collect();
        for ((from, lane), mut targets) in moved {
            for target in &mut targets {
                if target.0 == old_edge {
                    target.0 = new_edge;
                }
            }
            let from = if from == old_edge { new_edge } else { from };
            rules.insert((from, lane), targets);
        }
    }

    /// Appends `(to_edge, to_lane)` to the routing table entry `(from_edge, from_lane)` at node `node_id`.
    pub fn add_lane_connection(&mut self, node_id: u32, fe: usize, fl: i8, te: usize, tl: i8) {
        self.nodes[node_id as usize]
            .lane_connections
            .entry((fe, fl))
            .or_default()
            .push((te, tl));
    }

    /// Sets a user override for a crosswalk at a specific road mouth.
    pub fn set_crosswalk_override(&mut self, node_id: u32, edge_id: usize, enabled: bool) {
        if node_id as usize >= self.nodes.len() {
            return;
        }
        self.nodes[node_id as usize]
            .crosswalk_overrides
            .insert(edge_id, enabled);
    }

    /// Sets or clears the turning circle at road end `node_id` (`ROAD-149`), a surface radius in
    /// metres that [`super::super::turning_circles::validate_turning_circle`] accepts there. The
    /// node's layout and the one at its road's other end read it; the caller lays both out again.
    pub fn set_turning_circle(&mut self, node_id: u32, radius_m: Option<f32>) {
        self.nodes[node_id as usize].turning_circle = radius_m;
    }

    /// Returns a mutable iterator over all edge slots (including soft-deleted ones).
    pub fn edges_iter_mut(&mut self) -> impl Iterator<Item = &mut Edge> {
        self.edges.iter_mut()
    }

    /// Every merge alias as `(alias, canonical)` in alias order: the alias table a save writes
    /// (`SAVE-11`). O(aliases log aliases).
    pub fn node_alias_rows(&self) -> Vec<(u32, u32)> {
        let mut rows: Vec<_> = self
            .node_aliases
            .iter()
            .map(|(&alias, &canonical)| (alias, canonical))
            .collect();
        rows.sort_unstable();
        rows
    }

    /// Appends a node slot that a load recreates as a hole (`SAVE-11`): a merged node's slot,
    /// which the alias table names. It has no position anyone reads, no roads, and is in no
    /// spatial index. `O(1)`.
    pub fn push_node_hole(&mut self) -> u32 {
        let id = self.nodes.len() as u32;
        self.nodes.push(Node {
            pos: Vector3::ZERO,
            node_type: NodeType::default(),
            lane_connections: HashMap::new(),
            crosswalk_overrides: HashMap::new(),
            retired: false,
            turning_circle: None,
        });
        self.adjacency.push(Vec::new());
        id
    }

    /// Appends an edge slot that a load recreates as a hole (`SAVE-11`): a deleted edge, in no
    /// adjacency list or spatial index. `O(1)`.
    pub fn push_edge_hole(&mut self) -> usize {
        self.edges.push(Edge {
            deleted: true,
            ..Edge::default()
        });
        let id = self.edges.len() - 1;
        self.start_traffic(id);
        id
    }

    /// Retires `node` (`ROAD-124`, [`Node::retired`]): its tool has moved or deleted every road
    /// at it, and no merge names another node for it. It leaves the adjacency and the 16 m node
    /// grid, so nothing finds it, and the save writes it as a hole. Its other fields stay as
    /// they were, read by no one, for an undo restoring the record. `O(nodes in its grid cell)`.
    pub fn retire_node(&mut self, node: u32) {
        debug_assert_eq!(self.get_valid_node(node), node, "a merged node is a hole already");
        self.adjacency[node as usize].clear();
        self.remove_node_from_spatial_index(node, self.nodes[node as usize].pos);
        self.nodes[node as usize].retired = true;
    }

    /// Whether `node` is a retired hole ([`Node::retired`]). `O(1)`.
    pub fn is_retired_node(&self, node: u32) -> bool {
        self.nodes[node as usize].retired
    }

    /// Restores a saved merge alias (`SAVE-11`). The caller checks both ids and that the
    /// aliases end at canonical nodes. `O(1)`.
    pub fn restore_node_alias(&mut self, alias: u32, canonical: u32) {
        self.node_aliases.insert(alias, canonical);
    }

    /// Clears all runtime-only caches (node aliases, spatial indices) and rebuilds them from
    /// the current node and edge lists. Call this after bulk-loading nodes/edges from save data.
    pub fn rebuild_all_indices(&mut self) {
        self.node_aliases.clear();
        self.rebuild_adjacency_list();
        self.spatial_edge_rt = RTree::new();
        for i in 0..self.edges.len() {
            self.add_to_spatial_index(i);
        }
        self.spatial_node_grid.clear();
        for i in 0..self.nodes.len() {
            self.add_node_to_spatial_index(i as u32);
        }
    }

    /// Replaces the node and edge lists wholesale. For test setup only — does not update spatial
    /// indices or adjacency; call [`rebuild_adjacency_list`](Self::rebuild_adjacency_list) after.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_nodes_edges_for_test(&mut self, nodes: Vec<Node>, edges: Vec<Edge>) {
        self.nodes = nodes;
        self.edges = edges;
        self.traffic.resize(self.edges.len());
    }
}
