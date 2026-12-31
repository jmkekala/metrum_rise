// SPDX-License-Identifier: GPL-3.0-or-later

//! Network topology modification and intersection processing.
//!
//! Handles the logic for detecting road crossings, splitting edges at
//! intersections, and migrating associated data (zoning, buildings).

use super::TransitNetwork;
use super::graph::{Edge, Node, RegionGraph, RoadPocket};
use super::roadbed::{self, EdgeEnd};
use super::interaction;
use super::types::*;
use crate::config;
use godot::prelude::*;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

mod node_geometry;
mod stub;

pub(crate) use stub::{StubRemoval, remove_stub_graph};
pub(super) use stub::migrate_stub_dependents;

/// The distance within which a road end stands on another road's centreline (metres): the end
/// join keeps the end's own projection there and the split merges a knot this close into the
/// junction. The road tool's contacts (`ROAD-118` round JS5a, fix B1) leave only such an end to
/// that join.
pub(super) const INTERSECTION_NODE_CAPTURE_EPSILON: f32 = 0.05;

/// How a new edge meets the roads it reaches (`ROAD-99`, grade separation by structure): two
/// roads meet, at a crossing, a mid-span end join or a node the edge passes through, only where
/// both are on the ground. A structure (a bridge, or a tunnel's bore) meets other roads at its
/// own nodes, and at the end of a road snapped onto its span (follow-up B1), and crosses
/// everything else without a node, whatever the heights; the road tool's clearance rules refuse
/// the crossings too close to keep (`road_edit`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokeGrade {
    // The geometry factors (segment index + t) of the edge's structure, inclusive: the whole of
    // a bridge, a tunnel stroke's bore between its portals. `None` for a ground road.
    structure: Option<[f32; 2]>,
    // Whether each end, start then end, stands on the ground and may join a ground road's span
    // mid-span: a ground road's ends, a tunnel stroke's approach ends, a bridge's ends the class
    // inference found at its support.
    ground_ends: [bool; 2],
    // The structure span each end, start then end, joins mid-span whatever its class (follow-up
    // B1): the bridge span the road tool snapped it onto. Such an end joins no other span.
    joined_spans: [Option<usize>; 2],
}

impl StrokeGrade {
    /// A ground road: it meets every ground road it reaches.
    pub(crate) const GROUND: Self = Self {
        structure: None,
        ground_ends: [true, true],
        joined_spans: [None; 2],
    };

    /// A bridge, all structure, with the ends at its support that `ground_ends` names.
    pub(crate) fn bridge(ground_ends: [bool; 2]) -> Self {
        Self {
            structure: Some([0.0, f32::INFINITY]),
            ground_ends,
            joined_spans: [None; 2],
        }
    }

    /// A tunnel stroke of `knots` knots whose bore runs from knot `first` to knot `last`: its
    /// approaches before and after are ground roads, its ends on them ground ends.
    pub(crate) fn tunnel(knots: usize, [first, last]: [usize; 2]) -> Self {
        Self {
            structure: Some([first as f32, last as f32]),
            ground_ends: [first > 0, last + 1 < knots],
            joined_spans: [None; 2],
        }
    }

    /// This grade with its ends joining the structure spans `spans` (start, end) mid-span
    /// (`ROAD-99` follow-up B1): the spans the road tool snapped them onto, in the ids of the
    /// graph the edge is added to.
    pub(crate) fn joining_spans(self, joined_spans: [Option<usize>; 2]) -> Self {
        Self {
            joined_spans,
            ..self
        }
    }

    /// This grade with the ends `held` (start, end) joining no road by the end join: a corner a
    /// road end grows to (`ROAD-118` round JS5c) is joined through that growth only.
    pub(crate) fn holding_ends(self, held: [bool; 2]) -> Self {
        Self {
            ground_ends: [
                self.ground_ends[0] && !held[0],
                self.ground_ends[1] && !held[1],
            ],
            ..self
        }
    }

    /// The joined spans renamed by `local` (a committed edge id to its copy in an excerpt).
    pub(crate) fn map_joined_spans(self, local: impl Fn(usize) -> usize) -> Self {
        self.joining_spans(self.joined_spans.map(|span| span.map(&local)))
    }

    /// The grade of an edge of `class` added without a road-tool plan: a standard edge is a
    /// ground road; a bridge or tunnel is all structure and joins other roads at its own nodes
    /// only.
    pub(crate) fn of_class(class: EdgeClass) -> Self {
        match class {
            EdgeClass::Standard => Self::GROUND,
            EdgeClass::Bridge | EdgeClass::Tunnel => Self::bridge([false, false]),
        }
    }

    // Whether the edge is on the ground at geometry factor `factor` of its full geometry.
    fn ground_at(&self, factor: f32) -> bool {
        self.structure
            .is_none_or(|[from, to]| factor < from || factor > to)
    }
}

/// Inverse of the dependent records changed by one staged edge split, by one dissolved joint's
/// transfer (`ROAD-118` round JS2), or by one removed stub's (round JS3).
pub(super) enum RoadSplitDependentsUndo {
    Split {
        edge_id: usize,
        new_edge_id: usize,
        buildings: Vec<crate::simulation::buildings::allocator::FrontageRow>,
        occupancy: Option<crate::simulation::buildings::allocator::EdgeOccupancy>,
    },
    Dissolve {
        // Each moved building's previous edge, cell, frontage and side.
        buildings: Vec<crate::simulation::buildings::allocator::DissolveRow>,
        // Both edges' occupancy before the transfer.
        occupancy: [(usize, Option<crate::simulation::buildings::allocator::EdgeOccupancy>); 2],
    },
    // A removed stub's road that kept its id on the rest (`ROAD-118` round JS3).
    Stub {
        edge: usize,
        // Each moved building's previous edge, cell and frontage.
        buildings: Vec<crate::simulation::buildings::allocator::FrontageRow>,
        occupancy: Option<crate::simulation::buildings::allocator::EdgeOccupancy>,
    },
}

impl TransitNetwork {
    /// Starts a bounded journal while a road edit is awaiting render-product validation.
    pub fn begin_road_edit(&mut self) {
        assert!(self.road_edit_split_undo.is_none());
        self.road_edit_split_undo = Some(Vec::new());
    }

    /// Reports whether dependent mutations are currently journaled for rollback.
    pub fn road_edit_is_staged(&self) -> bool {
        self.road_edit_split_undo.is_some()
    }

    /// Accepts the staged building and occupancy references after validation.
    pub fn accept_road_edit(&mut self) {
        self.road_edit_split_undo = None;
    }

    /// Restores split dependents in reverse order without touching lanes or agent state.
    pub fn rollback_road_edit_dependents(
        &mut self,
        allocator: &mut crate::simulation::buildings::allocator::BuildingAllocator,
    ) {
        if let Some(journal) = self.road_edit_split_undo.take() {
            for undo in journal.into_iter().rev() {
                undo.restore(allocator);
            }
        }
    }
}

impl RoadSplitDependentsUndo {
    /// Puts back the buildings and occupancy of the split or transfer this entry journaled.
    /// O(rows).
    pub(super) fn restore(
        self,
        allocator: &mut crate::simulation::buildings::allocator::BuildingAllocator,
    ) {
        match self {
            Self::Split {
                edge_id,
                new_edge_id,
                buildings,
                occupancy,
            } => {
                allocator.restore_split_frontages(&buildings);
                allocator.edge_occupancy.remove(&new_edge_id);
                if let Some(occupancy) = occupancy {
                    allocator.edge_occupancy.insert(edge_id, occupancy);
                } else {
                    allocator.edge_occupancy.remove(&edge_id);
                }
            }
            Self::Dissolve {
                buildings,
                occupancy,
            } => {
                allocator.restore_dissolve_frontages(&buildings);
                for (edge, cells) in occupancy {
                    match cells {
                        Some(cells) => allocator.edge_occupancy.insert(edge, cells),
                        None => allocator.edge_occupancy.remove(&edge),
                    };
                }
            }
            Self::Stub {
                edge,
                buildings,
                occupancy,
            } => {
                allocator.restore_split_frontages(&buildings);
                match occupancy {
                    Some(cells) => allocator.edge_occupancy.insert(edge, cells),
                    None => allocator.edge_occupancy.remove(&edge),
                };
            }
        }
    }
}

/// Maximum distance between consecutive geometry points used for the O(segs²)
/// crossing-detection inner loop. Mouse-tracked polylines can have a point
/// every ~0.5 m; 5 m is accurate enough for roads wider than 7 m and gives a
/// ~100× reduction in comparisons.
const ISECT_MIN_STEP: f32 = 5.0;

/// Returns the indices of geometry knots downsampled by `min_step`.
/// Always keeps the first and last point.
fn downsample(geo: &[Vector3], min_step: f32) -> Vec<usize> {
    let mut out = Vec::with_capacity(geo.len());
    out.push(0);
    let mut acc = 0.0_f32;
    for (i, w) in geo.windows(2).enumerate() {
        acc += w[0].distance_to(w[1]);
        if acc >= min_step {
            out.push(i + 1);
            acc = 0.0;
        }
    }
    if out.last() != Some(&(geo.len() - 1)) {
        out.push(geo.len() - 1);
    }
    out
}

/// Returns the float segment-index factor (seg + t) in `geo` closest to `pos` in XZ.
///
/// Used to convert an approximate topological intersection position (from downsampled
/// detection) back to an exact factor in the original full-resolution geometry,
/// so `split_edge` receives the correct segment index. Intersections are decided
/// on road centerlines in XZ; Y is checked separately for bridge/tunnel rejection.
fn find_geo_factor(geo: &[Vector3], pos: Vector3) -> f32 {
    let mut best_factor = 0.0_f32;
    let mut best_dist_sq = f32::MAX;
    for (i, w) in geo.windows(2).enumerate() {
        let t = segment_factor_xz(pos, w[0], w[1]);
        let closest_x = w[0].x + (w[1].x - w[0].x) * t;
        let closest_z = w[0].z + (w[1].z - w[0].z) * t;
        let dx = pos.x - closest_x;
        let dz = pos.z - closest_z;
        let dist_sq = dx * dx + dz * dz;
        if dist_sq < best_dist_sq {
            best_dist_sq = dist_sq;
            best_factor = i as f32 + t;
        }
    }
    best_factor
}

fn segment_factor_xz(pos: Vector3, start: Vector3, end: Vector3) -> f32 {
    let ab_x = end.x - start.x;
    let ab_z = end.z - start.z;
    let ab_sq = ab_x * ab_x + ab_z * ab_z;
    if ab_sq > 1e-10 {
        let ap_x = pos.x - start.x;
        let ap_z = pos.z - start.z;
        ((ap_x * ab_x + ap_z * ab_z) / ab_sq).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn closest_point_on_segment_xz(pos: Vector3, start: Vector3, end: Vector3) -> Vector3 {
    // Keep the projection in f64 until the final world point. Rounding t first can move
    // an exactly-on-road endpoint sideways and turn an orthogonal connection into a bend.
    let convert = |p: Vector3| glam::DVec3::new(f64::from(p.x), f64::from(p.y), f64::from(p.z));
    let start = convert(start);
    let delta = convert(end) - start;
    let offset = convert(pos) - start;
    let length_sq = delta.x * delta.x + delta.z * delta.z;
    let t = if length_sq > 1e-10 {
        ((offset.x * delta.x + offset.z * delta.z) / length_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let point = start + delta * t;
    Vector3::new(point.x as f32, point.y as f32, point.z as f32)
}

impl RegionGraph {
    /// Returns the canonical node ID for a given ID, following any merge aliases.
    pub fn get_valid_node(&self, mut id: u32) -> u32 {
        while let Some(&alias) = self.node_aliases.get(&id) {
            id = alias;
        }
        id
    }

    /// Returns the index of the edge connecting two nodes, if one exists.
    pub fn get_edge_between_nodes(&self, from: u32, to: u32) -> Option<usize> {
        if (from as usize) < self.node_adjacency_count() {
            for &idx in self.node_adjacency(from) {
                let e = self.edge(idx);
                if !e.deleted
                    && ((e.start_node == from && e.end_node == to)
                        || (e.start_node == to && e.end_node == from))
                {
                    return Some(idx);
                }
            }
        }
        None
    }

    /// Adds a new node to the graph at the specified position.
    pub fn add_node(&mut self, pos: Vector3, node_type: NodeType) -> u32 {
        let id = self.node_count() as u32;
        self.nodes.push(Node {
            pos,
            node_type,
            lane_connections: std::collections::HashMap::new(),
            crosswalk_overrides: std::collections::HashMap::new(),
            retired: false,
            turning_circle: None,
        });
        self.adjacency.push(Vec::new());
        self.add_node_to_spatial_index(id);
        id
    }

    /// Finds an existing node within `threshold` distance or adds a new one.
    pub fn find_or_add_node(&mut self, pos: Vector3, threshold: f32, node_type: NodeType) -> u32 {
        if let Some(id) = self.find_node_within(pos, threshold) {
            return id;
        }
        self.add_node(pos, node_type)
    }

    /// Returns an existing valid node within `threshold` distance without mutating the graph.
    pub fn find_node_within(&self, pos: Vector3, threshold: f32) -> Option<u32> {
        let chunk_coords = Self::get_node_chunk_coords(pos);

        // Search current and adjacent chunks.
        for dx in -1..=1 {
            for dz in -1..=1 {
                if let Some(chunk) = self
                    .spatial_node_grid
                    .get(&(chunk_coords.0 + dx, chunk_coords.1 + dz))
                {
                    for &node_id in chunk {
                        if self.node(node_id).pos.distance_to(pos) < threshold {
                            return Some(self.get_valid_node(node_id));
                        }
                    }
                }
            }
        }
        None
    }

    /// Adds a new edge to the graph and updates adjacency and spatial indices.
    pub fn add_edge(&mut self, mut edge: Edge) -> usize {
        edge.deleted = false;
        let start = edge.start_node;
        let end = edge.end_node;
        let id = self.edge_count();
        self.edges.push(edge);
        self.start_traffic(id);
        self.add_to_spatial_index(id);

        // Update Adjacency
        self.adjacency[start as usize].push(id);
        self.adjacency[end as usize].push(id);

        id
    }

    /// Calculates the total physical length of a polyline.
    pub fn calculate_length(&self, pts: &[Vector3]) -> f32 {
        let mut l = 0.0;
        for i in 0..pts.len().saturating_sub(1) {
            l += pts[i].distance_to(pts[i + 1]);
        }
        l
    }

    /// Merges canonical nodes under the lower ID and repairs their incident-edge indices.
    /// Uses O(K log K) local ordering plus per-edge geometry/index work; no full edge scan.
    pub fn unite_nodes(&mut self, id1: u32, id2: u32) {
        let first = self.get_valid_node(id1);
        let second = self.get_valid_node(id2);
        let keep = first.min(second);
        let remove = first.max(second);
        if keep == remove {
            return;
        }

        let new_pos = self.node(keep).pos;
        self.remove_node_from_spatial_index(remove, self.node(remove).pos);
        self.node_aliases.insert(remove, keep);
        self.nodes[keep as usize].node_type = NodeType::Junction;
        self.nodes[keep as usize].lane_connections.clear();
        // The removed node's arms become the survivor's and keep their crossings (`ROAD-74`).
        let overrides = self.nodes[remove as usize].crosswalk_overrides.clone();
        for (edge, marked) in overrides {
            self.nodes[keep as usize]
                .crosswalk_overrides
                .entry(edge)
                .or_insert(marked);
        }

        let mut affected = std::mem::take(&mut self.adjacency[remove as usize]);
        affected.retain(|&edge_id| !self.edges[edge_id].deleted);
        // Preserve incidence multiplicity: a self-loop contributes both endpoints.
        self.adjacency[keep as usize].extend(affected.iter().copied());
        self.adjacency[keep as usize].sort_unstable();
        affected.sort_unstable();
        affected.dedup();

        for edge_id in affected {
            self.remove_from_spatial_index(edge_id);
            let edge = &mut self.edges[edge_id];
            if edge.start_node == remove {
                edge.start_node = keep;
                if let Some(point) = edge.geometry.first_mut() {
                    *point = new_pos;
                }
                if let Some(point) = edge.physical_geometry.first_mut() {
                    *point = new_pos;
                }
            }
            if edge.end_node == remove {
                edge.end_node = keep;
                if let Some(point) = edge.geometry.last_mut() {
                    *point = new_pos;
                }
                if let Some(point) = edge.physical_geometry.last_mut() {
                    *point = new_pos;
                }
            }
            (edge.base_cost, edge.physical_length) =
                crate::simulation::pathing::cost::CostCalculator::calculate_costs(edge);
            self.add_to_spatial_index(edge_id);
        }
    }

    /// Moves a node to a new position, smoothly deforming all connected edges.
    ///
    /// Uses adjacency and O(K log K) local ordering to update each edge once. Profile work is
    /// O(control + physical points), retaining distinct heights at shared horizontal stations.
    /// Does NOT rebuild intersection clips — callers that need visual clip updates must
    /// explicitly rebuild clips at affected endpoints. The topology path
    /// (`process_intersections` → `add_road`) calls it after all splits.
    pub fn move_node(&mut self, node_id: u32, new_pos: Vector3) {
        let node_id = self.get_valid_node(node_id);
        let old_pos = self.node(node_id).pos;
        let delta = new_pos - old_pos;

        self.remove_node_from_spatial_index(node_id, old_pos);
        self.nodes[node_id as usize].pos = new_pos;
        self.add_node_to_spatial_index(node_id);

        // Collect connected edges via adjacency list — O(degree), not O(E).
        let mut connected: Vec<usize> = self
            .node_adjacency(node_id)
            .iter()
            .copied()
            .filter(|&i| !self.edge(i).deleted)
            .collect();

        connected.sort_unstable();
        connected.dedup();

        // Pre-remove from spatial index while geometry/physical_geometry still have old values.
        for &i in &connected {
            self.remove_from_spatial_index(i);
        }

        // Update geometry and physical_geometry with smoothstep deformation.
        for &i in &connected {
            let edge = &mut self.edges[i];
            let count = edge.geometry.len();
            if count < 2 {
                continue;
            }
            let is_start = edge.start_node == node_id;
            let is_end = edge.end_node == node_id;
            if is_start && is_end {
                for pt in edge
                    .geometry
                    .iter_mut()
                    .chain(edge.physical_geometry.iter_mut())
                {
                    *pt += delta;
                }
            } else {
                node_geometry::deform_edge(edge, is_start, delta);
            }
            (edge.base_cost, edge.physical_length) =
                crate::simulation::pathing::cost::CostCalculator::calculate_costs(edge);
        }

        // Re-add to spatial index with updated geometry.
        for &i in &connected {
            self.add_to_spatial_index(i);
        }
    }

    /// Moves dead end `node` of its one road `edge` to `pos`: the node and the road's end point
    /// in both polylines move, the rest of the road stays (the border connection's lengthening,
    /// `ROAD-122`). The road's horizontal length and routing cost follow, and so do both spatial
    /// indices (the 16 m node grid and the edge R-tree). O(the road's points + log edges).
    pub fn move_dead_end(&mut self, node: u32, edge: usize, pos: Vector3) {
        self.remove_node_from_spatial_index(node, self.node(node).pos);
        self.nodes[node as usize].pos = pos;
        self.add_node_to_spatial_index(node);
        self.remove_from_spatial_index(edge);
        let record = &mut self.edges[edge];
        let at_end = record.end_node == node;
        for points in [&mut record.geometry, &mut record.physical_geometry] {
            let end = if at_end {
                points.last_mut()
            } else {
                points.first_mut()
            };
            if let Some(point) = end {
                *point = pos;
            }
        }
        record.physical_length = record
            .physical_geometry
            .windows(2)
            .map(|pair| {
                let (dx, dz) = (pair[1].x - pair[0].x, pair[1].z - pair[0].z);
                (dx * dx + dz * dz).sqrt()
            })
            .fold(0.0, |length, piece| length + piece);
        record.base_cost =
            crate::simulation::pathing::cost::CostCalculator::calculate_costs(record).0;
        self.add_to_spatial_index(edge);
    }
}

fn find_or_add_intersection_node(graph: &mut RegionGraph, pos: Vector3) -> u32 {
    graph.find_or_add_node(pos, INTERSECTION_NODE_CAPTURE_EPSILON, NodeType::Junction)
}

fn snap_new_edge_endpoint_to_intersection(
    graph: &mut RegionGraph,
    edge_id: usize,
    at_start: bool,
    pos: Vector3,
) -> u32 {
    let node_id = graph.get_valid_node(if at_start {
        graph.edge(edge_id).start_node
    } else {
        graph.edge(edge_id).end_node
    });
    let active_degree = graph
        .node_adjacency(node_id)
        .iter()
        .filter(|&&incident_edge| !graph.edge(incident_edge).deleted)
        .count();
    if active_degree == 1 {
        graph.move_node(node_id, pos);
        node_id
    } else {
        find_or_add_intersection_node(graph, pos)
    }
}

/// Finds all edges whose AABB overlaps the new edge's padded AABB.
pub(crate) fn scan_intersection_candidates(graph: &RegionGraph, edge_id: usize) -> Vec<usize> {
    let mut min_x = f32::MAX;
    let mut max_x = f32::MIN;
    let mut min_z = f32::MAX;
    let mut max_z = f32::MIN;
    for p in &graph.edge(edge_id).geometry {
        min_x = min_x.min(p.x);
        max_x = max_x.max(p.x);
        min_z = min_z.min(p.z);
        max_z = max_z.max(p.z);
    }
    let pad = config::SNAP_TOLERANCE + 1.0;
    let mut candidates = graph.get_edges_near_aabb(
        godot::prelude::Vector3::new(min_x - pad, 0.0, min_z - pad),
        godot::prelude::Vector3::new(max_x + pad, 0.0, max_z + pad),
    );
    // Node allocation and snap precedence must not depend on R-tree traversal order.
    // Sort only the indexed local candidates: O(K log K), no additional allocation.
    candidates.sort_unstable();
    candidates
}

// Height at which a new edge meets the existing edge `crossed` at the XZ of `at`: the crossed
// edge's graph profile (`RegionGraph::profile_height_at`). A self-crossing keeps the stroke's own
// height. O(profile points).
fn crossed_road_height_at(
    graph: &RegionGraph,
    crossed: usize,
    new_edge: usize,
    at: Vector3,
) -> f32 {
    if crossed == new_edge {
        return at.y;
    }
    let edge = graph.edge(crossed);
    let profile = if edge.physical_geometry.len() >= 2 {
        &edge.physical_geometry
    } else {
        &edge.geometry
    };
    RegionGraph::profile_height_at(profile, at.x, at.z)
}

/// Identifies all physical road crossings where edges intersect in 2D.
///
/// A crossing is a junction only where both roads are on the ground there (`ROAD-99`): the new
/// edge outside its structure (`grade`), the crossed one a standard edge (or, crossing itself,
/// outside its structure too). A bridge or a tunnel crosses every road, and every road crosses
/// them, without a node or a split at any height (`ROAD-61` round R8h for tunnels); the road
/// tool's clearance rules refuse the crossings that would not keep a bore's cover or a vehicle's
/// clearance under a deck. Two ground roads always meet, at the crossed road's height; the
/// grade and junction rules refuse the junctions whose heights do not fit.
fn collect_crossing_splits(
    graph: &mut RegionGraph,
    edge_id: usize,
    grade: StrokeGrade,
    candidates: &[usize],
    all_splits: &mut HashMap<usize, Vec<(f32, u32)>>,
    self_crossings: &mut HashSet<u32>,
) {
    let edge1_geo_full = graph.edge(edge_id).geometry.clone();
    let edge1_geo_ds = downsample(&edge1_geo_full, ISECT_MIN_STEP);

    for &other_id in candidates {
        let other = graph.edge(other_id);
        if other.deleted || (other_id != edge_id && other.class != EdgeClass::Standard) {
            continue;
        }

        let edge2_geo_full = graph.edge(other_id).geometry.clone();
        let edge2_geo_ds = downsample(&edge2_geo_full, ISECT_MIN_STEP);

        let self_crossing = edge_id == other_id;
        // A self-crossing must find each visit in its own run of control segments. A
        // whole-polyline projection can find the same visit for both sides of the crossing.
        let visit = |knots: &[usize], segment: usize, pos| {
            let first = knots[segment];
            first as f32 + find_geo_factor(&edge1_geo_full[first..=knots[segment + 1]], pos)
        };
        for (i, a) in edge1_geo_ds.windows(2).enumerate() {
            let [a0, a1] = [edge1_geo_full[a[0]], edge1_geo_full[a[1]]];
            let d1 = a1 - a0;
            if d1.length() < 0.001 {
                continue;
            }

            for (j, b) in edge2_geo_ds.windows(2).enumerate() {
                if self_crossing && j <= i + 1 {
                    continue;
                }

                let [b0, b1] = [edge2_geo_full[b[0]], edge2_geo_full[b[1]]];
                let d2 = b1 - b0;
                if d2.length() < 0.001 {
                    continue;
                }

                // The old `v1.dot(v2).abs() > 0.98` guard is intentionally removed.
                // Truly parallel roads return None from find_intersection_2d anyway
                // (denom ≈ 0). Keeping the guard caused shallow-angle intersections
                // (< ~11.5°) between *distinct* edges to be silently skipped.

                if let Some((t, _)) = interaction::find_intersection_2d(a0, a1, b0, b1) {
                    let p1 = a0.lerp(a1, t);
                    let (factor_t, factor_u) = if self_crossing {
                        (visit(&edge1_geo_ds, i, p1), visit(&edge2_geo_ds, j, p1))
                    } else {
                        (
                            find_geo_factor(&edge1_geo_full, p1),
                            find_geo_factor(&edge2_geo_full, p1),
                        )
                    };
                    if !grade.ground_at(factor_t) || (self_crossing && !grade.ground_at(factor_u)) {
                        continue;
                    }

                    // The stroke meets the road it crosses at that road's graph profile, so the
                    // split leaves the crossed road's profile as it was (`ROAD-68` open
                    // questions 16 and 30).
                    let pos = Vector3::new(
                        p1.x,
                        crossed_road_height_at(graph, other_id, edge_id, p1),
                        p1.z,
                    );
                    let junction_id = find_or_add_intersection_node(graph, pos);
                    if self_crossing {
                        self_crossings.insert(junction_id);
                    }
                    all_splits
                        .entry(edge_id)
                        .or_default()
                        .push((factor_t, junction_id));
                    all_splits
                        .entry(other_id)
                        .or_default()
                        .push((factor_u, junction_id));
                }
            }
        }
    }
}

/// Checks endpoints of the new edge for snapping to existing edges or nodes.
///
/// An end joins a span mid-span when both stand on the ground (`ROAD-99`): a ground end of the
/// new edge (`grade`) and a standard span; or when the road tool snapped the end onto the span,
/// a bridge's among them (`grade`'s joined spans, follow-up B1), and then that span only. A
/// structure's span takes no other mid-span join; a road meets it at its nodes.
fn collect_endpoint_snap_splits(
    graph: &mut RegionGraph,
    edge_id: usize,
    grade: StrokeGrade,
    candidates: &[usize],
    all_splits: &mut HashMap<usize, Vec<(f32, u32)>>,
) {
    let edge1_geo_full = graph.edge(edge_id).geometry.clone();
    let original_len = edge1_geo_full.len();

    let snap_guard = config::INTERSECTION_TOLERANCE + ISECT_MIN_STEP;
    let endpoints = [edge1_geo_full[0], edge1_geo_full[original_len - 1]];

    for &other_id in candidates {
        let other = graph.edge(other_id);
        if edge_id == other_id || other.deleted {
            continue;
        }
        let standard = other.class == EdgeClass::Standard;
        let joins = |idx: usize| match grade.joined_spans[idx] {
            Some(span) => span == other_id,
            None => standard && grade.ground_ends[idx],
        };
        if !joins(0) && !joins(1) {
            continue;
        }

        let edge2_geo_full = graph.edge(other_id).geometry.clone();
        let edge2_geo_ds = downsample(&edge2_geo_full, ISECT_MIN_STEP);

        for (idx, &p) in endpoints.iter().enumerate() {
            if !joins(idx) {
                continue;
            }
            let factor_t = if idx == 0 {
                0.0
            } else {
                (original_len - 1) as f32
            };

            let mut best_dist = f32::MAX;
            let mut best_closest = godot::prelude::Vector3::ZERO;
            for knots in edge2_geo_ds.windows(2) {
                let closest = closest_point_on_segment_xz(
                    p,
                    edge2_geo_full[knots[0]],
                    edge2_geo_full[knots[1]],
                );
                let dist = Vector2::new(p.x - closest.x, p.z - closest.z).length();
                if dist < best_dist {
                    best_dist = dist;
                    best_closest = closest;
                }
            }

            // An end snapped onto this span joins it: the road tool found it on the full centre
            // line, which the tolerance tests below would repeat on samples.
            let snapped = grade.joined_spans[idx].is_some();
            if best_dist < snap_guard || snapped {
                let mut factor_u = find_geo_factor(&edge2_geo_full, best_closest);
                let seg = (factor_u.floor() as usize).min(edge2_geo_full.len() - 2);
                // The float segment index is an address, not an exact geometric parameter.
                let (a, b) = (edge2_geo_full[seg], edge2_geo_full[seg + 1]);
                let mut refined = closest_point_on_segment_xz(p, a, b);
                // An endpoint already on the road keeps its projection, and `split_edge` merges
                // a knot this close into the junction. Moving it onto the knot shifted the whole
                // new road sideways after its crossings were placed on its line (`ROAD-51`).
                let on_road = Vector2::new(p.x - refined.x, p.z - refined.z).length()
                    <= INTERSECTION_NODE_CAPTURE_EPSILON;
                if on_road {
                    factor_u = seg as f32 + segment_factor_xz(refined, a, b);
                } else {
                    for vertex_idx in [seg, seg + 1] {
                        let vertex = edge2_geo_full[vertex_idx];
                        if Vector2::new(refined.x - vertex.x, refined.z - vertex.z).length()
                            <= INTERSECTION_NODE_CAPTURE_EPSILON
                        {
                            refined = vertex;
                            factor_u = vertex_idx as f32;
                            break;
                        }
                    }
                }

                if snapped
                    || Vector2::new(p.x - refined.x, p.z - refined.z).length()
                        < config::INTERSECTION_TOLERANCE
                {
                    // Endpoint snaps are topological centerline connections. Use the refined
                    // existing-road XZ so dense baked roads split at the true centerline, at
                    // the existing road's graph profile there: an end that meets a road
                    // mid-span meets it at its height (`ROAD-68` open questions 16 and 30).
                    let junction_pos = Vector3::new(
                        refined.x,
                        crossed_road_height_at(graph, other_id, edge_id, refined),
                        refined.z,
                    );
                    let junction_id = snap_new_edge_endpoint_to_intersection(
                        graph,
                        edge_id,
                        idx == 0,
                        junction_pos,
                    );
                    all_splits
                        .entry(edge_id)
                        .or_default()
                        .push((factor_t, junction_id));
                    all_splits
                        .entry(other_id)
                        .or_default()
                        .push((factor_u, junction_id));
                }
            }
        }
    }
}

/// Applies all identified splits to the graph, handling node unification and edge splitting.
fn apply_splits(
    all_splits: impl IntoIterator<Item = (usize, Vec<(f32, u32)>)>,
    network: &mut TransitNetwork,
    graph: &mut RegionGraph,
    zone_cell_m: f32,
    allocator: &mut crate::simulation::buildings::allocator::BuildingAllocator,
    self_crossings: Option<(usize, &HashSet<u32>)>,
) -> Range<usize> {
    // Split-created edge IDs feed later profile authority decisions. Hash-map iteration
    // must not choose those IDs. O(K log K) time and O(K) temporary storage for touched edges.
    let mut ordered_splits: Vec<_> = all_splits.into_iter().collect();
    ordered_splits.sort_unstable_by_key(|(eid, _)| *eid);
    let mut stroke_halves = 0..0;
    for (eid, mut splits) in ordered_splits {
        let first_half = graph.edge_count();
        let geo_len = graph.edge(eid).geometry.len();
        splits.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap().then(a.1.cmp(&b.1)));
        splits.dedup_by(|a, b| {
            a.1 == b.1
                && (a.0 == b.0
                    || !self_crossings
                        .is_some_and(|(stroke, nodes)| eid == stroke && nodes.contains(&a.1)))
        });

        for (factor, junction_id) in splits {
            let seg_idx = factor.floor() as usize;
            let sub_t = factor.fract();

            if factor < 0.1 {
                let start_node = graph.edge(eid).start_node;
                network.mark_point_dirty(graph.node(start_node).pos);
                crate::traffic_log!(
                    "[ROAD_SPLIT_APPLY] action=unite-start edge={} factor={:.3} junction=N{} start_node=N{} segments={}",
                    eid,
                    factor,
                    junction_id,
                    start_node,
                    geo_len.saturating_sub(1),
                );
                graph.unite_nodes(junction_id, start_node);
                continue;
            }
            if factor > (geo_len - 1) as f32 - 0.1 {
                let end_node = graph.edge(eid).end_node;
                network.mark_point_dirty(graph.node(end_node).pos);
                crate::traffic_log!(
                    "[ROAD_SPLIT_APPLY] action=unite-end edge={} factor={:.3} junction=N{} end_node=N{} segments={}",
                    eid,
                    factor,
                    junction_id,
                    end_node,
                    geo_len.saturating_sub(1),
                );
                graph.unite_nodes(junction_id, end_node);
                continue;
            }
            let valid_junction_id = graph.get_valid_node(junction_id);
            crate::traffic_log!(
                "[ROAD_SPLIT_APPLY] action=split-request edge={} factor={:.3} segment={} t={:.3} junction=N{} valid_junction=N{} segments={}",
                eid,
                factor,
                seg_idx,
                sub_t,
                junction_id,
                valid_junction_id,
                geo_len.saturating_sub(1),
            );
            split_edge(
                network,
                graph,
                eid,
                seg_idx,
                sub_t,
                valid_junction_id,
                zone_cell_m,
                allocator,
            );
        }
        if self_crossings.is_some_and(|(stroke, _)| stroke == eid) {
            stroke_halves = first_half..graph.edge_count();
        }
    }
    stroke_halves
}

/// Migrates zoning occupancy and buildings when an edge is split.
#[allow(clippy::too_many_arguments)]
pub(super) fn migrate_split_dependents(
    graph: &RegionGraph,
    edge_id: usize,
    new_edge_id: usize,
    split_x: usize,
    new_len_first: f32,
    new_len_second: f32,
    zone_cell_m: f32,
    allocator: &mut crate::simulation::buildings::allocator::BuildingAllocator,
    journal: &mut Option<Vec<RoadSplitDependentsUndo>>,
) {
    let mut undo = journal.as_ref().map(|_| {
        (
            Vec::new(),
            allocator.edge_occupancy.get(&edge_id).cloned(),
        )
    });
    let traffic_debug = crate::debug::Channel::Traffic.enabled();
    let old_occ_cells = allocator
        .edge_occupancy
        .get(&edge_id)
        .map(|occ| occ.cells_long)
        .unwrap_or(0);
    let occ_part1_len = split_x.min(old_occ_cells);
    let occ_part2_len = old_occ_cells.saturating_sub(split_x);
    let [buildings_part1, buildings_part2] = allocator.migrate_split_frontages(
        graph,
        [edge_id, new_edge_id],
        split_x,
        [new_len_first, new_len_second],
        zone_cell_m,
        undo.as_mut().map(|(buildings, _)| buildings),
    );

    // Migrate edge occupancy
    if let Some(old_occ) = allocator.edge_occupancy.remove(&edge_id) {
        let part1_len = split_x.min(old_occ.cells_long);
        let part2_len = old_occ.cells_long.saturating_sub(split_x);
        allocator.edge_occupancy.insert(
            edge_id,
            crate::simulation::buildings::allocator::EdgeOccupancy {
                cells_long: part1_len,
                left: old_occ.left[..part1_len].to_vec(),
                right: old_occ.right[..part1_len].to_vec(),
            },
        );
        if part2_len > 0 {
            allocator.edge_occupancy.insert(
                new_edge_id,
                crate::simulation::buildings::allocator::EdgeOccupancy {
                    cells_long: part2_len,
                    left: old_occ.left[split_x..].to_vec(),
                    right: old_occ.right[split_x..].to_vec(),
                },
            );
        }
    }
    if let (Some(journal), Some((buildings, occupancy))) = (journal, undo) {
        journal.push(RoadSplitDependentsUndo::Split {
            edge_id,
            new_edge_id,
            buildings,
            occupancy,
        });
    }
    if traffic_debug {
        crate::traffic_log!(
            "[ROAD_SPLIT_DEPENDENTS] edge={} new_edge={} split_cell={} occ_cells={} occ_part1={} occ_part2={} buildings_part1={} buildings_part2={}",
            edge_id,
            new_edge_id,
            split_x,
            old_occ_cells,
            occ_part1_len,
            occ_part2_len,
            buildings_part1,
            buildings_part2,
        );
    }
}

/// Moves the dependents of a dissolved joint (`ROAD-118` round JS2), journaled like a split's:
/// the mirror of [`migrate_split_dependents`]. The buildings move by
/// [`BuildingAllocator::migrate_dissolve_frontages`](crate::simulation::buildings::allocator::BuildingAllocator::migrate_dissolve_frontages);
/// the piece's occupancy columns (the whole piece, or the split road's head in whole cells) join
/// the taking edge's before or after its own, turned with their sides where the piece runs
/// against it. Runs after the edit's splits moved theirs. `O(the two edges' buildings +
/// occupancy cells)`, plus the chunk candidates' test.
pub(super) fn migrate_dissolve_dependents(
    graph: &RegionGraph,
    dissolve: &JointDissolve,
    zone_cell_m: f32,
    allocator: &mut crate::simulation::buildings::allocator::BuildingAllocator,
    journal: &mut Option<Vec<RoadSplitDependentsUndo>>,
) {
    use crate::simulation::buildings::allocator::EdgeOccupancy;
    let cell_m = zone_cell_m;
    let (from, into) = (dissolve.from, dissolve.into);
    let occupancy = [from, into].map(|edge| (edge, allocator.edge_occupancy.get(&edge).cloned()));
    let mut buildings = Vec::new();
    allocator.migrate_dissolve_frontages(graph, dissolve, cell_m, &mut buildings);
    let cells = |metres: f32| (metres / cell_m).floor() as usize;
    let piece_cells = cells(dissolve.piece_m);
    // The piece's columns in the joined road's direction: the source's, else free ones.
    let piece = match allocator.edge_occupancy.remove(&from) {
        Some(source) => {
            let taken = if dissolve.trim {
                piece_cells.min(source.cells_long)
            } else {
                source.cells_long
            };
            if dissolve.trim {
                allocator.edge_occupancy.insert(
                    from,
                    EdgeOccupancy {
                        cells_long: source.cells_long - taken,
                        left: source.left[taken..].to_vec(),
                        right: source.right[taken..].to_vec(),
                    },
                );
            }
            let (mut left, mut right) =
                (source.left[..taken].to_vec(), source.right[..taken].to_vec());
            if !dissolve.along {
                left.reverse();
                right.reverse();
                std::mem::swap(&mut left, &mut right);
            }
            Some((left, right))
        }
        None => allocator
            .edge_occupancy
            .contains_key(&into)
            .then(|| (vec![false; piece_cells], vec![false; piece_cells])),
    };
    if let Some((mut left, mut right)) = piece {
        let own = cells(dissolve.into_length_m);
        let target = allocator
            .edge_occupancy
            .entry(into)
            .or_insert_with(|| EdgeOccupancy {
                cells_long: own,
                left: vec![false; own],
                right: vec![false; own],
            });
        if dissolve.prepend {
            left.extend_from_slice(&target.left);
            right.extend_from_slice(&target.right);
            target.left = left;
            target.right = right;
        } else {
            target.left.extend_from_slice(&left);
            target.right.extend_from_slice(&right);
        }
        target.cells_long = target.left.len();
    }
    if let Some(journal) = journal {
        journal.push(RoadSplitDependentsUndo::Dissolve {
            buildings,
            occupancy,
        });
    }
}

/// Checks every junction node reachable from candidate edges against the interior of
/// `edge_id`'s geometry and records a split wherever one lies within
/// [`config::INTERSECTION_TOLERANCE`] of the road centreline.
///
/// This catches the case where the new road passes exactly through an existing junction
/// that belongs only to parallel roads: `collect_crossing_splits` skips parallel pairs
/// (and `find_intersection_2d` returns `None` for them regardless), while
/// `collect_endpoint_snap_splits` only tests the *new* edge's own endpoints.
///
/// The edge captures a node only where both stand on the ground (`ROAD-99`): the edge outside
/// its structure (`grade`) and a grounded node ([`RegionGraph::grounded_node`]). A ground road
/// passes under a bridge's bend node and over a tunnel's; it joins a bridge's abutment.
fn collect_interior_node_splits(
    graph: &mut RegionGraph,
    edge_id: usize,
    grade: StrokeGrade,
    candidates: &[usize],
    all_splits: &mut HashMap<usize, Vec<(f32, u32)>>,
) {
    let edge_geo = graph.edge(edge_id).geometry.clone();
    let geo_len = edge_geo.len();
    if geo_len < 2 {
        return;
    }
    let new_start = graph.get_valid_node(graph.edge(edge_id).start_node);
    let new_end = graph.get_valid_node(graph.edge(edge_id).end_node);

    // Collect unique canonical junction nodes from all candidate edges.
    let mut seen: std::collections::HashSet<u32> = std::collections::HashSet::new();
    for &other_id in candidates {
        if other_id == edge_id || graph.edge(other_id).deleted {
            continue;
        }
        let e = graph.edge(other_id);
        for &raw in &[e.start_node, e.end_node] {
            seen.insert(graph.get_valid_node(raw));
        }
    }

    for node_id in seen {
        // Skip the new edge's own terminal nodes (handled by endpoint snap).
        if node_id == new_start || node_id == new_end {
            continue;
        }
        // Skip if this node is already scheduled for a split on this edge.
        if all_splits
            .get(&edge_id)
            .is_some_and(|v| v.iter().any(|&(_, jid)| jid == node_id))
        {
            continue;
        }
        let node_pos = graph.node(node_id).pos;

        // Find the closest point on the new edge's centreline to this node (XZ plane).
        let mut best_dist_xz = f32::MAX;
        let mut best_factor = 0.0_f32;
        for (seg_idx, w) in edge_geo.windows(2).enumerate() {
            let t = segment_factor_xz(node_pos, w[0], w[1]);
            let closest = w[0].lerp(w[1], t);
            let dist_xz =
                godot::prelude::Vector2::new(node_pos.x - closest.x, node_pos.z - closest.z)
                    .length();
            if dist_xz < best_dist_xz {
                best_dist_xz = dist_xz;
                best_factor = seg_idx as f32 + t;
            }
        }

        if best_dist_xz >= config::INTERSECTION_TOLERANCE {
            continue;
        }
        if !grade.ground_at(best_factor) || !graph.grounded_node(node_id) {
            continue;
        }
        // Endpoint cases are handled by collect_endpoint_snap_splits.
        let at_start = best_factor < 0.1;
        let at_end = best_factor > (geo_len - 1) as f32 - 0.1;
        if at_start || at_end {
            continue;
        }

        all_splits
            .entry(edge_id)
            .or_default()
            .push((best_factor, node_id));
    }
}

/// Scans for and processes all intersections for a given edge.
pub fn process_intersections(
    network: &mut TransitNetwork,
    graph: &mut RegionGraph,
    edge_id: usize,
    zone_cell_m: f32,
    allocator: &mut crate::simulation::buildings::allocator::BuildingAllocator,
) {
    let grade = StrokeGrade::of_class(graph.edge(edge_id).class);
    process_intersections_splitting_at(network, graph, edge_id, grade, &[], zone_cell_m, allocator);
}

/// Local consequences of splitting a stroke at its intersections.
pub(super) struct IntersectionEdit {
    /// The nodes one hop beyond the road ends the stroke joined.
    pub(super) joined_road_ends: Vec<u32>,
    /// Pieces discarded during pair cleanup.
    pub(super) discarded_edges: Vec<usize>,
    /// Whether a nonduplicate piece failed the existing split clearance guard.
    pub(super) has_unsplittable_piece: bool,
}

/// As [`process_intersections`], the edge meeting other roads by `grade` (`ROAD-99`), and also
/// splitting `edge_id` at `extra`: `(geometry factor, node)` pairs of nodes the caller placed on
/// the edge, such as a tunnel's portals (`ROAD-61`), applied with the crossings in the same
/// ordered pass. Returns the nodes one hop beyond the road ends and structure joints the edge
/// joined or made (`ROAD-118`, `ROAD-145`, [`roadbed::road_end_neighbours`]), whose layouts the
/// caller adds to the edit's affected set: a joined road end no longer leaves its neighbour's
/// arm all but its cap, and a joint's reserve comes or goes.
/// `O(candidates x degree)` beyond the splits. Pair cleanup reads the touched nodes' incidence
/// and sorts the resulting local edge IDs. It compares centrelines only for a conflicting pair
/// and adds at most two cuts per piece.
pub(super) fn process_intersections_splitting_at(
    network: &mut TransitNetwork,
    graph: &mut RegionGraph,
    edge_id: usize,
    grade: StrokeGrade,
    extra: &[(f32, u32)],
    zone_cell_m: f32,
    allocator: &mut crate::simulation::buildings::allocator::BuildingAllocator,
) -> IntersectionEdit {
    let t0 = std::time::Instant::now();

    // 1. Scan for candidates
    let candidates = scan_intersection_candidates(graph, edge_id);
    let edge = graph.edge(edge_id);
    let direct_connection = graph
        .node_adjacency(edge.start_node)
        .iter()
        .any(|&id| id != edge_id && connects(graph.edge(id), edge.start_node, edge.end_node));
    // The road ends and structure joints the edge may join, before it does: its own ends and
    // every candidate's.
    let mut road_ends = Vec::new();
    let ends = |edge: &Edge| [edge.start_node, edge.end_node];
    roadbed::road_ends_among(
        graph,
        ends(graph.edge(edge_id))
            .into_iter()
            .chain(candidates.iter().flat_map(|&id| ends(graph.edge(id)))),
        Some(edge_id),
        &mut road_ends,
    );
    let mut all_splits: HashMap<usize, Vec<(f32, u32)>> = HashMap::new();
    let mut self_crossings = HashSet::new();

    // 2. Collect all splits: geometric crossings, endpoint snaps, interior-node snaps.
    collect_crossing_splits(
        graph,
        edge_id,
        grade,
        &candidates,
        &mut all_splits,
        &mut self_crossings,
    );
    collect_endpoint_snap_splits(graph, edge_id, grade, &candidates, &mut all_splits);
    collect_interior_node_splits(graph, edge_id, grade, &candidates, &mut all_splits);
    if !extra.is_empty() {
        all_splits
            .entry(edge_id)
            .or_default()
            .extend_from_slice(extra);
    }

    // 3. Emit per-split details before apply_splits consumes the map.
    if crate::debug::Channel::Traffic.enabled() {
        let total_splits: usize = all_splits.values().map(|v| v.len()).sum();
        crate::traffic_log!(
            "[ROAD] place e{}: candidates={} splits={} elapsed={}µs",
            edge_id,
            candidates.len(),
            total_splits,
            t0.elapsed().as_micros()
        );
        for (&eid, splits) in &all_splits {
            let segments = graph.edge(eid).geometry.len().saturating_sub(1);
            for &(factor, jid) in splits {
                if jid < graph.node_count() as u32 {
                    let p = graph.node(jid).pos;
                    crate::traffic_log!(
                        "[ROAD]   split e{} factor={:.3} segments={} junction=N{} ({:.1},{:.1})",
                        eid,
                        factor,
                        segments,
                        jid,
                        p.x,
                        p.z
                    );
                }
            }
        }
    }

    // 4. Apply splits to the graph and dependent systems
    let mut touched_nodes = ends(graph.edge(edge_id)).to_vec();
    touched_nodes.extend(all_splits.values().flatten().map(|&(_, node)| node));
    let stroke_halves = apply_splits(
        all_splits,
        network,
        graph,
        zone_cell_m,
        allocator,
        Some((edge_id, &self_crossings)),
    );
    // Both halves of a split and every arm moved by a merge are incident to one of these nodes.
    for node in &mut touched_nodes {
        *node = graph.get_valid_node(*node);
    }
    touched_nodes.sort_unstable();
    touched_nodes.dedup();
    let mut pieces: Vec<_> = touched_nodes
        .into_iter()
        .flat_map(|node| graph.node_adjacency(node).iter().copied())
        .collect();
    pieces.sort_unstable();
    pieces.dedup();
    let discard_direct = direct_connection && stroke_halves.is_empty();
    let (discarded_edges, has_unsplittable_piece) = resolve_conflicting_pieces(
        network,
        graph,
        &pieces,
        zone_cell_m,
        allocator,
        Some((edge_id, stroke_halves)),
        discard_direct,
    );
    let joined_road_ends = roadbed::road_end_neighbours(graph, &road_ends).collect();

    let dt_total_us = t0.elapsed().as_micros();
    crate::debug_log!(
        "isect",
        "e{} candidates={} total={}µs",
        edge_id,
        candidates.len(),
        dt_total_us
    );
    IntersectionEdit {
        joined_road_ends,
        discarded_edges,
        has_unsplittable_piece,
    }
}

// Node-sequence routes can address only one edge per pair. Plan the fixes before splitting:
// several pieces can share the same endpoints, and each retrace must see the original geometry.
// A resident road's split halves have priority over a redraw, regardless of their appended IDs.
// The input is the sorted local incidence closure. Each conflicting piece needs at most two
// splits; finding conflicts reads endpoint incidence, and testing a retrace reads only the two
// competing polylines.
fn resolve_conflicting_pieces(
    network: &mut TransitNetwork,
    graph: &mut RegionGraph,
    pieces: &[usize],
    zone_cell_m: f32,
    allocator: &mut crate::simulation::buildings::allocator::BuildingAllocator,
    stroke: Option<(usize, Range<usize>)>,
    discard_direct: bool,
) -> (Vec<usize>, bool) {
    let priority = |id| {
        let drawn = stroke
            .as_ref()
            .is_some_and(|(root, halves)| id == *root || halves.contains(&id));
        (drawn, id)
    };
    let mut conflicts = Vec::new();
    for &id in pieces {
        let edge = graph.edge(id);
        if edge.deleted {
            continue;
        }
        let (start, end) = (edge.start_node, edge.end_node);
        if start == end {
            conflicts.push((id, true, false));
            continue;
        }
        let mut parallel = false;
        let mut discard = false;
        for &other in graph
            .node_adjacency(start)
            .iter()
            .filter(|&&other| priority(other) < priority(id))
        {
            let other = graph.edge(other);
            if !connects(other, start, end) {
                continue;
            }
            parallel = true;
            // Connecting ring neighbours keeps the ring's existing refusal even if one of
            // its nodes is added by this edit. Direct placements keep their refusal too.
            if other.roundabout.is_some()
                || (discard_direct && stroke.as_ref().is_some_and(|(root, _)| *root == id))
                || retraces(&edge.geometry, &other.geometry)
            {
                discard = true;
                break;
            }
        }
        if parallel {
            conflicts.push((id, false, discard));
        }
    }

    let mut discarded = Vec::new();
    let mut has_unsplittable = false;
    for (id, closed, discard) in conflicts {
        if !discard && separate_piece(network, graph, id, closed, zone_cell_m, allocator) {
            continue;
        }
        if !discard {
            has_unsplittable = true;
            crate::traffic_log!("[ROAD] piece e{} cannot be split clear of its ends", id);
        }
        graph.delete_edge_locally(id);
        network.roadbed.mark_edge_dirty(id);
        if network.bulk_load {
            network.bulk_dirty_edges.insert(id);
        }
        discarded.push(id);
    }
    (discarded, has_unsplittable)
}

fn connects(edge: &Edge, a: u32, b: u32) -> bool {
    !edge.deleted
        && ((edge.start_node == a && edge.end_node == b)
            || (edge.start_node == b && edge.end_node == a))
}

// Compare the centreline in both directions, including each segment's interior. The tolerance
// is the same one that lets a split merge a nearby control knot. O(a points x b points).
fn retraces(a: &[Vector3], b: &[Vector3]) -> bool {
    let tolerance_sq = INTERSECTION_NODE_CAPTURE_EPSILON.powi(2);
    let along = |samples: &[Vector3], line: &[Vector3]| {
        let near = |p: Vector3| {
            line.windows(2).any(|segment| {
                let delta = segment[1] - segment[0];
                let t = (delta.dot(p - segment[0]) / delta.length_squared().max(f32::MIN_POSITIVE))
                    .clamp(0.0, 1.0);
                p.distance_squared_to(segment[0] + delta * t) <= tolerance_sq
            })
        };
        samples.iter().copied().all(near)
            && samples
                .windows(2)
                .all(|pair| near(pair[0].lerp(pair[1], 0.5)))
    };
    a == b || a.iter().eq(b.iter().rev()) || (along(a, b) && along(b, a))
}

// Make a pair distinct at its midpoint, or a loop into three edges with different node pairs.
// Cut from the end back so both segment indices address the original control polyline.
fn separate_piece(
    network: &mut TransitNetwork,
    graph: &mut RegionGraph,
    id: usize,
    closed: bool,
    zone_cell_m: f32,
    allocator: &mut crate::simulation::buildings::allocator::BuildingAllocator,
) -> bool {
    let points = &graph.edge(id).geometry;
    let length = graph.calculate_length(points);
    let cut = |fraction| {
        let mut remaining = length * fraction;
        for (i, pair) in points.windows(2).enumerate() {
            let run = pair[0].distance_to(pair[1]);
            if run > 0.0 && remaining <= run {
                let t = remaining / run;
                return Some((i, t, pair[0].lerp(pair[1], t)));
            }
            remaining -= run;
        }
        None
    };
    let Some(near) = cut(if closed { 1.0 / 3.0 } else { 0.5 }) else {
        return false;
    };
    if !split_clear_of_ends(points, near.2) {
        return false;
    }
    let mut far = None;
    if closed {
        let Some(cut) = cut(2.0 / 3.0) else {
            return false;
        };
        if !split_clear_of_ends(points, cut.2) || !split_clear_of_ends(&[points[0], cut.2], near.2)
        {
            return false;
        }
        far = Some(cut);
    }
    for (segment, t, point) in far.into_iter().chain([near]) {
        let node = graph.add_node(point, NodeType::Junction);
        split_edge(network, graph, id, segment, t, node, zone_cell_m, allocator);
    }
    true
}

/// Knots within this distance of a split junction merge into it.
pub const SPLIT_KNOT_MERGE_M: f32 = INTERSECTION_NODE_CAPTURE_EPSILON;
const SPLIT_MIN_END_M: f32 = 0.2;

/// Splits an existing edge at a specific segment and junction node.
///
/// Handles the geometric split, re-indexing, and migration of all dependent
/// simulation data including zoning cells and buildings.
#[allow(clippy::too_many_arguments)]
pub fn split_edge(
    network: &mut TransitNetwork,
    graph: &mut RegionGraph,
    edge_id: usize,
    segment_idx: usize,
    t: f32,
    junction_node_id: u32,
    zone_cell_m: f32,
    allocator: &mut crate::simulation::buildings::allocator::BuildingAllocator,
) {
    let split_pos = graph.node(junction_node_id).pos;
    let old_end_node = graph.edge(edge_id).end_node;
    let Some(split) = split_edge_graph(graph, edge_id, segment_idx, junction_node_id, None) else {
        crate::traffic_log!(
            "[ROAD_SPLIT_APPLY] action=skip-too-close edge={} junction=N{} segment={} t={:.3} split=({:.1},{:.1})",
            edge_id,
            junction_node_id,
            segment_idx,
            t,
            split_pos.x,
            split_pos.z,
        );
        return;
    };
    let new_edge_id = split.new_edge_id;

    // --- MIGRATION LOGIC ---
    let new_len_first = split.first_length_m;
    let new_len_second = split.second_length_m;
    crate::traffic_log!(
        "[ROAD_SPLIT_APPLY] action=split edge={} new_edge={} junction=N{} segment={} t={:.3} old_end=N{} len_first={:.2} len_second={:.2} geom_first={} geom_second={}",
        edge_id,
        new_edge_id,
        junction_node_id,
        segment_idx,
        t,
        old_end_node,
        new_len_first,
        new_len_second,
        graph.edge(edge_id).geometry.len(),
        graph.edge(new_edge_id).geometry.len(),
    );
    let split_x = (new_len_first / zone_cell_m).floor() as usize;

    if let Some(splits) = &mut network.recorded_road_splits {
        splits.push(super::road_edit::PlannedRoadSplit {
            edge_id,
            new_edge_id,
            far_node: split.far_node,
            first_length_m: new_len_first,
            second_length_m: new_len_second,
        });
    }

    migrate_split_dependents(
        graph,
        edge_id,
        new_edge_id,
        split_x,
        new_len_first,
        new_len_second,
        zone_cell_m,
        allocator,
        &mut network.road_edit_split_undo,
    );

    network.mark_point_dirty(split_pos);
    if network.bulk_load {
        network.bulk_dirty_edges.insert(edge_id);
        network.bulk_dirty_edges.insert(new_edge_id);
    }
}

/// The halves of a graph-only split ([`split_edge_graph`]).
pub struct SplitHalves {
    /// The second half's edge id; the first half keeps the split edge's.
    pub new_edge_id: usize,
    /// The node the second half reaches, whose turn rules and crossing overrides moved to it;
    /// `None` for a self-loop.
    pub(crate) far_node: Option<u32>,
    /// The halves' physical lengths at the split, before any junction finalization: the lengths
    /// the dependents' migration partitions the frontage by.
    pub(crate) first_length_m: f32,
    /// See [`Self::first_length_m`].
    pub(crate) second_length_m: f32,
}

/// Whether [`split_edge_graph`] can split a road with control points `geometry` at `at`: the
/// point lies 0.2 m or more from both ends. O(1).
pub fn split_clear_of_ends(geometry: &[Vector3], at: Vector3) -> bool {
    at.distance_to(geometry[0]) >= SPLIT_MIN_END_M
        && at.distance_to(*geometry.last().unwrap()) >= SPLIT_MIN_END_M
}

/// Splits edge `edge_id` at node `junction_node_id`, on its control segment `segment_idx`, on
/// the graph alone: the first half keeps the id and runs to the node, the second half runs from
/// it to the old end, in slot `reuse` (a deleted edge's, so an edit that joins and splits again
/// reuses its id) or appended. The far node's crossing overrides (`ROAD-74`) and turn rules
/// (`ROAD-103`) move to the second half, and a turn pocket stays with the half that keeps its end
/// (`ROAD-95`). A ring edge's halves stay on the ring, re-sampled from its circle (`ROAD-62`).
/// Buildings, occupancy and dirty marks are the caller's ([`split_edge`] migrates them; the pocket
/// edit does too). `None`, with nothing changed, when the cut lies within 0.2 m of either end.
/// When the cut revisits that end's node, clearance follows the road around the loop.
/// O(points + far node rules).
pub fn split_edge_graph(
    graph: &mut RegionGraph,
    edge_id: usize,
    segment_idx: usize,
    junction_node_id: u32,
    reuse: Option<usize>,
) -> Option<SplitHalves> {
    let old_edge = graph.edge(edge_id);
    let geometry = &old_edge.geometry;
    let split_pos = graph.node(junction_node_id).pos;
    let segment_to = *geometry.get(segment_idx + 1)?;

    let start_pos = geometry[0];
    let end_pos = *geometry.last().unwrap();
    // Applying a stroke's self-crossing from the end back brings a later visit to the
    // edge's end before splitting at the earlier visit to the same node.
    let clear_start = split_pos.distance_to(start_pos) >= SPLIT_MIN_END_M
        || (junction_node_id == old_edge.start_node
            && graph.calculate_length(&geometry[..=segment_idx])
                + split_pos.distance_to(geometry[segment_idx])
                >= SPLIT_MIN_END_M);
    let clear_end = split_pos.distance_to(end_pos) >= SPLIT_MIN_END_M
        || (junction_node_id == old_edge.end_node
            && graph.calculate_length(&geometry[segment_idx + 1..])
                + split_pos.distance_to(segment_to)
                >= SPLIT_MIN_END_M);
    if !clear_start || !clear_end {
        return None;
    }

    let old_end_node = old_edge.end_node;

    // A knot this close to the junction on either side would leave a split half a degenerate
    // segment with no usable direction. Resampled roads put f32 knots within about a millimetre
    // of crossings several kilometres from the origin. The end guard keeps a later knot.
    let tail_start = if segment_to.distance_to(split_pos) > SPLIT_KNOT_MERGE_M {
        segment_idx + 1
    } else {
        segment_idx + 2
    };
    let mut part2_geo = vec![split_pos];
    part2_geo.extend_from_slice(&old_edge.geometry[tail_start..]);

    let mut part1_geo = old_edge.geometry[..=segment_idx].to_vec();
    // Splitting changes topology, not the solved profile of the retained road. Partition the
    // original physical polyline by horizontal station so its independently materialized
    // junction supports survive even when they do not coincide with control knots.
    let (mut part1_physical, mut part2_physical) =
        split_physical_geometry(old_edge, segment_idx, split_pos);
    if part1_geo.last().unwrap().distance_to(split_pos) > SPLIT_KNOT_MERGE_M {
        part1_geo.push(split_pos);
    } else {
        // An existing control knot can already equal the junction. Both split halves must meet
        // the authoritative node even when the physical profile has an independent height.
        *part1_geo.last_mut().unwrap() = split_pos;
    }
    // A ring edge's halves are re-sampled from its circle with leads at the new node (`ROAD-62`,
    // D7): a cut in the middle of a chord leaves the node's ring arms off their common tangent,
    // and from 60 m its corners do not fit. The caller's solve derives their profiles.
    if let Some(ring) = old_edge.roundabout {
        part1_geo = ring.arc(start_pos, split_pos);
        part2_geo = ring.arc(split_pos, end_pos);
        part1_physical = part1_geo.clone();
        part2_physical = part2_geo.clone();
    }

    let primary_type = old_edge.primary_type;
    let allowed_types = old_edge.allowed_types;
    let width = old_edge.width;
    let fwd_lanes = old_edge.fwd_lanes;
    let bkw_lanes = old_edge.bkw_lanes;
    let speed_limit = old_edge.speed_limit;
    let class = old_edge.class;
    let no_building_spawn = old_edge.no_building_spawn;
    let no_street_lights = old_edge.no_street_lights;
    let gravel = old_edge.gravel;
    let sidewalks = old_edge.sidewalks;
    let sidewalk_widths = old_edge.sidewalk_widths;
    let roundabout = old_edge.roundabout;
    let vehicle_frontage_access = old_edge.vehicle_frontage_access;
    let median = old_edge.median;
    let parking = old_edge.parking;
    // A turn pocket stays with the half that keeps its end (`ROAD-95`); the other half keeps the
    // lanes as a plain road.
    let pocket = old_edge.pocket;
    let (first_pocket, second_pocket) = match pocket {
        Some(RoadPocket {
            end: EdgeEnd::End, ..
        }) => (None, pocket),
        _ => (pocket, None),
    };

    // Remove from spatial index BEFORE updating geometry so the AABB still matches
    // the current entry in the R-tree. Updating geometry first causes a AABB mismatch
    // and the remove silently fails, leaving a stale entry.
    graph.remove_from_spatial_index(edge_id);

    graph.edges[edge_id].end_node = junction_node_id;
    graph.edges[edge_id].geometry = part1_geo;
    graph.edges[edge_id].physical_geometry = part1_physical;
    graph.edges[edge_id].pocket = first_pocket;
    let (cost, length) =
        crate::simulation::pathing::cost::CostCalculator::calculate_costs(&graph.edges[edge_id]);
    graph.edges[edge_id].base_cost = cost;
    graph.edges[edge_id].physical_length = length;

    graph.add_to_spatial_index(edge_id);

    let self_loop = graph.edges[edge_id].start_node == old_end_node;
    let arms = &mut graph.adjacency[old_end_node as usize];
    if let Some(arm) = arms.iter().rposition(|&id| id == edge_id) {
        // A loop's other incidence stays at its start after the cut.
        arms.remove(arm);
    }
    let arms = &mut graph.adjacency[junction_node_id as usize];
    let at = arms.partition_point(|&id| id < edge_id);
    arms.insert(at, edge_id);

    let mut new_edge = Edge {
        start_node: junction_node_id,
        end_node: old_end_node,
        primary_type,
        allowed_types,
        width,
        fwd_lanes,
        bkw_lanes,
        speed_limit,
        base_cost: 0.0,
        physical_length: 0.0,
        start_clip: 0.0,
        end_clip: 0.0,
        geometry: part2_geo,
        physical_geometry: part2_physical,
        class,
        deleted: false,
        no_building_spawn,
        no_street_lights,
        gravel,
        vehicle_frontage_access,
        median,
        parking,
        pocket: second_pocket,
        sidewalks,
        sidewalk_widths,
        roundabout,
    };
    let (cost_new, length_new) =
        crate::simulation::pathing::cost::CostCalculator::calculate_costs(&new_edge);
    new_edge.base_cost = cost_new;
    new_edge.physical_length = length_new;

    let new_edge_id = match reuse {
        Some(slot) => {
            debug_assert!(graph.edges[slot].deleted, "only a deleted slot is reused");
            graph.edges[slot] = new_edge;
            graph.start_traffic(slot);
            // A reused slot can be lower than arms already listed: keep each node's arms in
            // ascending order, as a load rebuilds them and the road tool's replica restores them.
            for node in [junction_node_id, old_end_node] {
                let arms = &mut graph.adjacency[node as usize];
                arms.push(slot);
                arms.sort_unstable();
            }
            graph.add_to_spatial_index(slot);
            slot
        }
        None => graph.add_edge(new_edge),
    };
    // The far end's arm is now the second half (`ROAD-74`); a self-loop's start keeps its arm on
    // the first half too. Its turn rules move with the arm (`ROAD-103`).
    if !self_loop {
        graph.move_node_rules_to_edge(old_end_node, edge_id, new_edge_id);
    }
    let far = &mut graph.nodes[old_end_node as usize].crosswalk_overrides;
    let marked = if self_loop {
        far.get(&edge_id).copied()
    } else {
        far.remove(&edge_id)
    };
    if let Some(marked) = marked {
        graph.nodes[old_end_node as usize]
            .crosswalk_overrides
            .insert(new_edge_id, marked);
    }
    Some(SplitHalves {
        new_edge_id,
        far_node: (!self_loop).then_some(old_end_node),
        first_length_m: graph.edge(edge_id).physical_length,
        second_length_m: graph.edge(new_edge_id).physical_length,
    })
}

/// What [`dissolve_joint_graph`] did (`ROAD-118` round JS2): which edge took the piece, where it
/// came from and how the stations map, for the dependents' transfer
/// ([`migrate_dissolve_dependents`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct JointDissolve {
    /// The joint, now an alias of `junction`.
    pub(crate) joint: u32,
    /// The node at the piece's far end, where the joined road now ends.
    pub(crate) junction: u32,
    /// The joint's other arm, which took the piece; it keeps its id and its direction.
    pub(crate) into: usize,
    /// The edge the piece came from: the deleted piece itself, or the split road whose head it
    /// was, which keeps its id on the rest (`trim`).
    pub(crate) from: usize,
    /// The slot the dissolve deleted: the piece, or the split's second half that `from` took.
    pub(crate) dropped: usize,
    /// The piece's physical length, metres.
    pub(crate) piece_m: f32,
    /// `from`'s physical length before the edit: the piece, or the piece and the rest.
    pub(crate) from_length_m: f32,
    /// `into`'s physical length before the edit.
    pub(crate) into_length_m: f32,
    /// Whether the piece went before `into`'s start (else after its end).
    pub(crate) prepend: bool,
    /// Whether the piece runs `into`'s way (else its stations and sides turn).
    pub(crate) along: bool,
    /// Whether `from` keeps a rest beyond the piece.
    pub(crate) trim: bool,
}

/// Dissolves empty joint `joint` (`ROAD-118` round JS2, [`super::roadbed::empty_joint`]) on a
/// graph that has no turn rules (the validation excerpt): the piece `piece`, from the joint to a
/// junction, joins the joint's other arm, which keeps its id and direction and now runs on to
/// that junction; the joint becomes an alias of the junction and leaves the node index. A piece
/// that is the head of a split road (`rest`: the split's second half, from the junction on) is
/// taken off it instead of deleted: the road keeps its id on the rest and the second half's slot
/// is deleted, with the crossing override at the road's far end moved back to it. `None`, with
/// nothing changed, when the arms are not that shape, the joined road would close a loop, or it
/// would double a road the junction already has. O(points + degree).
pub(crate) fn dissolve_joint_graph(
    graph: &mut RegionGraph,
    joint: u32,
    piece: usize,
    rest: Option<usize>,
) -> Option<JointDissolve> {
    let live = |graph: &RegionGraph, id: usize| graph.get_edge(id).is_some_and(|e| !e.deleted);
    let arms: Vec<usize> = graph
        .node_adjacency(joint)
        .iter()
        .copied()
        .filter(|&id| live(graph, id))
        .collect();
    let [a, b] = arms[..] else {
        return None;
    };
    let into = if a == piece { b } else if b == piece { a } else { return None };
    let piece_edge = graph.edge(piece).clone();
    let piece_starts = piece_edge.start_node == joint;
    let junction = if piece_starts {
        piece_edge.end_node
    } else {
        piece_edge.start_node
    };
    let into_edge = graph.edge(into);
    let prepend = into_edge.start_node == joint;
    let into_far = if prepend {
        into_edge.end_node
    } else {
        into_edge.start_node
    };
    if junction == joint
        || junction == into_far
        || graph.get_edge_between_nodes(junction, into_far).is_some()
    {
        return None;
    }
    if let Some(rest) = rest {
        let rest_edge = graph.get_edge(rest).filter(|_| live(graph, rest))?;
        if !piece_starts || rest_edge.start_node != junction {
            return None;
        }
    }
    let into_length_m = into_edge.physical_length;
    let piece_m = piece_edge.physical_length;
    // The piece from the joint out to the junction, in both polylines.
    let outward = |points: &[Vector3]| -> Vec<Vector3> {
        let mut points = points.to_vec();
        if !piece_starts {
            points.reverse();
        }
        points
    };
    let (geometry, physical) = (
        outward(&piece_edge.geometry),
        outward(&piece_edge.physical_geometry),
    );
    let joined = |into: &[Vector3], piece: Vec<Vector3>| -> Vec<Vector3> {
        if prepend {
            let mut points: Vec<Vector3> = piece.into_iter().rev().collect();
            points.extend_from_slice(&into[1..]);
            points
        } else {
            let mut points = into.to_vec();
            points.extend_from_slice(&piece[1..]);
            points
        }
    };
    for id in [Some(piece), Some(into), rest].into_iter().flatten() {
        graph.remove_from_spatial_index(id);
    }
    let into_record = &mut graph.edges[into];
    into_record.geometry = joined(&into_record.geometry, geometry);
    into_record.physical_geometry = joined(&into_record.physical_geometry, physical);
    if prepend {
        into_record.start_node = junction;
        into_record.start_clip = 0.0;
    } else {
        into_record.end_node = junction;
        into_record.end_clip = 0.0;
    }
    (into_record.base_cost, into_record.physical_length) =
        crate::simulation::pathing::cost::CostCalculator::calculate_costs(into_record);
    let (from, dropped, from_length_m) = match rest {
        Some(rest) => {
            // The road keeps its id on the rest: the second half's record moves into its slot.
            let rest_record = graph.edges[rest].clone();
            let far = rest_record.end_node;
            let from_length_m = piece_m + rest_record.physical_length;
            graph.edges[piece] = rest_record;
            graph.edges[rest].deleted = true;
            let far_arms = &mut graph.adjacency[far as usize];
            far_arms.retain(|&id| id != rest);
            far_arms.push(piece);
            far_arms.sort_unstable();
            graph.adjacency[junction as usize].retain(|&id| id != rest);
            let overrides = &mut graph.nodes[far as usize].crosswalk_overrides;
            if let Some(marked) = overrides.remove(&rest) {
                overrides.insert(piece, marked);
            }
            graph.add_to_spatial_index(piece);
            (piece, rest, from_length_m)
        }
        None => {
            graph.edges[piece].deleted = true;
            graph.adjacency[junction as usize].retain(|&id| id != piece);
            (piece, piece, piece_m)
        }
    };
    let junction_arms = &mut graph.adjacency[junction as usize];
    junction_arms.push(into);
    junction_arms.sort_unstable();
    // The piece's arm at the junction is now `into`'s and the rest's is the road's, each with its
    // crossing.
    let overrides = &mut graph.nodes[junction as usize].crosswalk_overrides;
    let piece_marked = overrides.remove(&piece);
    if let Some(marked) = rest.and_then(|rest| overrides.remove(&rest)) {
        overrides.insert(piece, marked);
    }
    if let Some(marked) = piece_marked {
        overrides.insert(into, marked);
    }
    graph.add_to_spatial_index(into);
    graph.adjacency[joint as usize].clear();
    graph.remove_node_from_spatial_index(joint, graph.node(joint).pos);
    graph.node_aliases.insert(joint, junction);
    Some(JointDissolve {
        joint,
        junction,
        into,
        from,
        dropped,
        piece_m,
        from_length_m,
        into_length_m,
        prepend,
        // Prepended, the joined road runs junction -> joint; appended, joint -> junction.
        along: if prepend { !piece_starts } else { piece_starts },
        trim: rest.is_some(),
    })
}

fn split_physical_geometry(
    edge: &Edge,
    control_segment_idx: usize,
    split_pos: Vector3,
) -> (Vec<Vector3>, Vec<Vector3>) {
    let physical = if edge.physical_geometry.len() >= 2 {
        &edge.physical_geometry
    } else {
        &edge.geometry
    };

    let mut split_station_m = edge.geometry[..=control_segment_idx]
        .windows(2)
        .map(|pair| RegionGraph::edge_profile_point_distance_m(pair[0], pair[1]))
        .sum::<f32>();
    split_station_m +=
        RegionGraph::edge_profile_point_distance_m(edge.geometry[control_segment_idx], split_pos);

    let mut station_m = 0.0;
    let mut physical_segment_idx = physical.len() - 2;
    let mut distance_from_segment_start_m = RegionGraph::edge_profile_point_distance_m(
        physical[physical_segment_idx],
        physical[physical_segment_idx + 1],
    );
    for (index, pair) in physical.windows(2).enumerate() {
        let run_m = RegionGraph::edge_profile_point_distance_m(pair[0], pair[1]);
        if station_m + run_m >= split_station_m {
            physical_segment_idx = index;
            distance_from_segment_start_m = split_station_m - station_m;
            break;
        }
        station_m += run_m;
    }

    let segment_length_m = RegionGraph::edge_profile_point_distance_m(
        physical[physical_segment_idx],
        physical[physical_segment_idx + 1],
    );
    let distance_to_segment_end_m = segment_length_m - distance_from_segment_start_m;
    let first_end = if distance_from_segment_start_m <= SPLIT_KNOT_MERGE_M {
        physical_segment_idx
    } else {
        physical_segment_idx + 1
    };
    let second_start = if distance_to_segment_end_m <= SPLIT_KNOT_MERGE_M {
        physical_segment_idx + 2
    } else {
        physical_segment_idx + 1
    };

    let mut first = Vec::with_capacity(first_end + 1);
    first.extend_from_slice(&physical[..first_end]);
    first.push(split_pos);
    let mut second = Vec::with_capacity(physical.len() - second_start + 1);
    second.push(split_pos);
    second.extend_from_slice(&physical[second_start..]);
    (first, second)
}

#[cfg(test)]
mod node_edit_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::buildings::allocator::LandId;
    use crate::assets::AssetManifest;
    use crate::assets::asset::{BuildingData, MeshPart, PlacementMode, ZoneClass};
    use crate::simulation::buildings::allocator::BuildingAllocator;
    use crate::simulation::core::config::WorldConfig;
    use crate::simulation::network::TransitNetwork;
    use godot::prelude::Vector3;

    fn register_test_asset(
        allocator: &mut BuildingAllocator,
        pack_id: &str,
        asset_id: &str,
        zone: ZoneClass,
    ) -> String {
        let (household_capacity, worker_capacity) = match zone {
            ZoneClass::Residential => (Some(6), None),
            ZoneClass::Commercial | ZoneClass::Industrial | ZoneClass::Office => (None, Some(4)),
            ZoneClass::Mixed => (Some(4), Some(2)),
        };
        allocator.registry.register(
            pack_id,
            AssetManifest {
                asset_id: asset_id.to_owned(),
                display_name: "Test".to_owned(),
                asset_set: None,
                tags: vec![],
                thumbnail: None,
                icon: None,
                lods: vec![],
                mesh_parts: vec![MeshPart::single_lod0("main", "lod0.glb")],
                anchors: vec![],
                site_surfaces: vec![],
                building: Some(BuildingData {
                    window_brightness: 3.0,
                    appearance: None,
                    flat_size_m2: None,
                    placement_mode: PlacementMode::ZonedPrivate,
                    zone_type: Some(zone),
                    density: Some("low".to_owned()),
                    lot_width_cells: 3,
                    lot_depth_cells: 3,
                    frontage_forward: None,
                    min_zone_width_cells: None,
                    min_zone_depth_cells: None,
                    level: 1,
                    household_capacity,
                    worker_capacity,
                    service_class: None,
                    economy_profile: None,
                    extractor: None,
                    field: None,
                    yard_hedge: None,
                    yard_planting: Vec::new(),
                    private_business: false,
                    yard_set: None,
                    grave_beds: Vec::new(),
                    pile_bed: None,
                    pull_over: None,
                    corner_side: None,
                }),
                prop: None,
                vehicle: None,
                character: None,
            },
            String::new(),
        );
        format!("{pack_id}:{asset_id}")
    }

    #[test]
    fn split_preserves_physical_heights_and_pins_both_halves() {
        for split_x in [12.0, 18.0] {
            let mut graph = RegionGraph::new();
            let mut network = TransitNetwork::new();
            let zone_config = WorldConfig::default();
            let mut allocator = BuildingAllocator::new();
            let start = graph.add_node(Vector3::ZERO, NodeType::Junction);
            let end_pos = Vector3::new(36.0, 7.2, 0.0);
            let end = graph.add_node(end_pos, NodeType::Junction);
            let mut edge = crate::simulation::network::build_surface_edge(
                start,
                end,
                vec![
                    Vector3::ZERO,
                    Vector3::new(6.0, 5.0, 0.0),
                    Vector3::new(12.0, 4.0, 0.0),
                    end_pos,
                ],
                1,
                1,
                EdgeClass::Standard,
                None,
                Default::default(),
                crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            );
            // Physical stations differ from the materialized control support stations.
            edge.physical_geometry = vec![
                Vector3::ZERO,
                Vector3::new(9.0, 1.8, 0.0),
                Vector3::new(15.0, 3.0, 0.0),
                Vector3::new(27.0, 5.4, 0.0),
                end_pos,
            ];
            let edge_id = graph.add_edge(edge);
            let split_pos = Vector3::new(split_x, 4.0, 0.0);
            let junction = graph.add_node(split_pos, NodeType::Junction);
            split_edge(
                &mut network,
                &mut graph,
                edge_id,
                2,
                (split_x - 12.0) / 24.0,
                junction,
                zone_config.zone_cell_m,
                &mut allocator,
            );
            let first = &graph.edge(edge_id).physical_geometry;
            let second = &graph.edge(edge_id + 1).physical_geometry;
            assert_eq!(
                first[1],
                Vector3::new(9.0, 1.8, 0.0),
                "the split must retain the independently materialized physical support"
            );
            let retained_after_split = if split_x == 12.0 {
                &second[1..]
            } else {
                assert_eq!(first[2], Vector3::new(15.0, 3.0, 0.0));
                &second[1..]
            };
            let expected_after_split: &[_] = if split_x == 12.0 {
                &[
                    Vector3::new(15.0, 3.0, 0.0),
                    Vector3::new(27.0, 5.4, 0.0),
                    end_pos,
                ]
            } else {
                &[Vector3::new(27.0, 5.4, 0.0), end_pos]
            };
            assert_eq!(retained_after_split, expected_after_split);
            assert_eq!(first.last(), Some(&split_pos));
            assert_eq!(second.first(), Some(&split_pos));
            assert_eq!(second.last(), Some(&end_pos));
        }
    }

    #[test]
    fn deleted_edge_does_not_suppress_redrawn_connection() {
        let mut graph = RegionGraph::new();
        let mut network = TransitNetwork::new();
        let start = graph.add_node(Vector3::ZERO, NodeType::Junction);
        let end = graph.add_node(Vector3::new(40.0, 0.0, 0.0), NodeType::Junction);
        for _ in 0..3 {
            graph.add_edge(crate::simulation::network::build_surface_edge(
                start,
                end,
                vec![graph.node(start).pos, graph.node(end).pos],
                1,
                1,
                EdgeClass::Standard,
                None,
                Default::default(),
                crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            ));
        }
        graph.remove_from_spatial_index(0);
        graph.edge_mut(0).deleted = true;
        graph.rebuild_adjacency_list();

        let zone_config = WorldConfig::default();
        let mut allocator = BuildingAllocator::new();
        let (discarded, unsplittable) = resolve_conflicting_pieces(
            &mut network,
            &mut graph,
            &[1, 2],
            zone_config.zone_cell_m,
            &mut allocator,
            None,
            false,
        );
        assert_eq!(discarded, [2]);
        assert!(!unsplittable);

        assert!(graph.edge(0).deleted);
        assert!(
            !graph.edge(1).deleted,
            "the replacement must survive the tombstone"
        );
        assert!(
            graph.edge(2).deleted,
            "a second live duplicate must still be removed"
        );
        assert_eq!(graph.node_adjacency(start), &[1]);
        assert_eq!(graph.node_adjacency(end), &[1]);
    }

    #[test]
    fn split_edge_ids_do_not_depend_on_batch_iteration_order() {
        for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
            let mut graph = RegionGraph::new();
            let mut network = TransitNetwork::new();
            let zone_config = WorldConfig::default();
            let mut allocator = BuildingAllocator::new();
            let mut junctions = Vec::new();
            for index in 0..3 {
                let z = index as f32 * 30.0;
                let start = graph.add_node(Vector3::new(0.0, 0.0, z), NodeType::Junction);
                let end = graph.add_node(Vector3::new(40.0, 0.0, z), NodeType::Junction);
                junctions.push(graph.add_node(Vector3::new(20.0, 0.0, z), NodeType::Junction));
                graph.add_edge(crate::simulation::network::build_surface_edge(
                    start,
                    end,
                    vec![graph.node(start).pos, graph.node(end).pos],
                    1,
                    1,
                    EdgeClass::Standard,
                    None,
                    Default::default(),
                    crate::simulation::network::road_types::RoadAttributes::DEFAULT,
                ));
            }
            graph.rebuild_adjacency_list();
            apply_splits(
                order.map(|edge_id| (edge_id, vec![(0.5, junctions[edge_id])])),
                &mut network,
                &mut graph,
                zone_config.zone_cell_m,
                &mut allocator,
                None,
            );
            assert_eq!(graph.edge_count(), 6);
            for (index, &junction) in junctions.iter().enumerate() {
                assert_eq!(graph.edge(index).end_node, junction);
                assert_eq!(
                    graph.edge(index + 3).start_node,
                    junction,
                    "order={order:?}"
                );
                assert_eq!(graph.edge(index + 3).geometry[0], graph.node(junction).pos);
            }
        }
    }

    #[test]
    fn split_next_to_a_knot_leaves_no_sub_millimetre_segment() {
        // The f32 knots of a resampled 20 km road beside a crossing at (-4200, 600): one just
        // before the junction, one just past it (1.1 mm away, as measured on the 1M grid).
        for knots in [
            [-4206.0, -4200.0005, -4194.0],
            [-4206.0, -4199.9995, -4194.0],
        ] {
            let mut graph = RegionGraph::new();
            let mut network = TransitNetwork::new();
            let zone_config = WorldConfig::default();
            let mut allocator = BuildingAllocator::new();
            let points: Vec<_> = knots
                .iter()
                .map(|&x| Vector3::new(x, 0.0, if x == knots[1] { 600.001 } else { 600.0 }))
                .collect();
            let start = graph.add_node(points[0], NodeType::Junction);
            let end = graph.add_node(points[2], NodeType::Junction);
            let edge = graph.add_edge(crate::simulation::network::build_surface_edge(
                start,
                end,
                points,
                1,
                1,
                EdgeClass::Standard,
                None,
                Default::default(),
                crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            ));
            graph.rebuild_adjacency_list();
            let junction = graph.add_node(Vector3::new(-4200.0, 0.0, 600.0), NodeType::Junction);
            let segment = usize::from(knots[1] < -4200.0);
            split_edge(
                &mut network,
                &mut graph,
                edge,
                segment,
                0.5,
                junction,
                zone_config.zone_cell_m,
                &mut allocator,
            );
            for edge in [edge, graph.edge_count() - 1] {
                let edge = graph.edge(edge);
                for geometry in [&edge.geometry, &edge.physical_geometry] {
                    assert!(
                        geometry
                            .windows(2)
                            .all(|pair| pair[0].distance_to(pair[1]) > SPLIT_KNOT_MERGE_M),
                        "{knots:?}: {geometry:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn endpoint_on_a_road_beside_a_knot_keeps_the_new_road_on_its_line() {
        // A row ending on two resampled cross streets 27 mm from one of their knots, as on the
        // 300k grid, crossing a third street between them. Moving the ends onto the knots
        // shifted the row sideways after its crossing was placed on the original line.
        let mut graph = RegionGraph::new();
        let mut network = TransitNetwork::new();
        let zone_config = WorldConfig::default();
        let mut allocator = BuildingAllocator::new();
        for x in [-100.0, 0.0, 100.0] {
            let knots: Vec<_> = [-200.0, -80.97, -74.973, -68.97, 200.0]
                .into_iter()
                .map(|z| Vector3::new(x, 0.0, z))
                .collect();
            let start = graph.add_node(knots[0], NodeType::Junction);
            let end = graph.add_node(knots[4], NodeType::Junction);
            graph.add_edge(crate::simulation::network::build_surface_edge(
                start,
                end,
                knots,
                1,
                1,
                EdgeClass::Standard,
                None,
                Default::default(),
                crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            ));
        }
        let row: Vec<_> = (0..=40)
            .map(|i| Vector3::new(-100.0 + i as f32 * 5.0, 0.0, -75.0))
            .collect();
        let start = graph.add_node(row[0], NodeType::Junction);
        let end = graph.add_node(row[40], NodeType::Junction);
        let row_edge = graph.add_edge(crate::simulation::network::build_surface_edge(
            start,
            end,
            row,
            1,
            1,
            EdgeClass::Standard,
            None,
            Default::default(),
            crate::simulation::network::road_types::RoadAttributes::DEFAULT,
        ));
        graph.rebuild_adjacency_list();
        process_intersections(
            &mut network,
            &mut graph,
            row_edge,
            zone_config.zone_cell_m,
            &mut allocator,
        );
        let row_edges: Vec<_> = (row_edge..graph.edge_count())
            .filter(|&id| {
                let edge = graph.edge(id);
                // Split halves of the north-south streets keep one x.
                !edge.deleted && edge.geometry[0].x != edge.geometry.last().unwrap().x
            })
            .collect();
        assert!(
            row_edges.len() >= 2,
            "the row must split at the middle street"
        );
        for id in row_edges {
            for p in &graph.edge(id).geometry {
                assert!(
                    (p.z + 75.0).abs() < 1e-4,
                    "row edge {id} left its line at {p:?}"
                );
            }
        }
    }

    #[test]
    fn geo_factor_uses_xz_distance_for_sloped_crossings() {
        let geo = vec![
            Vector3::new(0.0, 0.0, 0.0),
            Vector3::new(10.0, 100.0, 0.0),
            Vector3::new(20.0, 0.0, 0.0),
        ];

        let factor = find_geo_factor(&geo, Vector3::new(15.0, 100.0, 0.0));

        assert!(
            (factor - 1.5).abs() < 0.001,
            "expected XZ crossing factor 1.5, got {factor}"
        );
    }

    #[test]
    fn closest_point_on_segment_xz_ignores_height_bias() {
        let closest = closest_point_on_segment_xz(
            Vector3::new(15.0, 100.0, 0.0),
            Vector3::new(10.0, 100.0, 0.0),
            Vector3::new(20.0, 0.0, 0.0),
        );

        assert!(
            (closest.x - 15.0).abs() < 0.001,
            "expected XZ projection x=15.0, got {}",
            closest.x
        );
    }

    #[test]
    fn endpoint_projection_retains_exact_orthogonal_coordinates() {
        for offset in [0.0, -5000.0, 5000.0] {
            let a = Vector3::new(offset - 100.0, 0.0, -150.0);
            let b = Vector3::new(offset + 200.0, 0.0, -150.0);
            let p = Vector3::new(offset + 30.0, 1.0, -150.0);
            for (start, end) in [(a, b), (b, a)] {
                let closest = closest_point_on_segment_xz(p, start, end);
                assert_eq!(closest, Vector3::new(p.x, 0.0, p.z));
            }
        }
    }

    #[test]
    fn test_topology_t_junction() {
        let mut net = TransitNetwork::new();
        let mut graph = RegionGraph::new();
        let config = WorldConfig::default();
        let mut allocator = BuildingAllocator::new();
        // straight road
        net.add_road(
            &mut graph,
            vec![Vector3::new(-10.0, 0.0, 0.0), Vector3::new(10.0, 0.0, 0.0)],
            1,
            1,
            crate::simulation::network::types::EdgeClass::Standard,
            config.zone_cell_m,
            &mut allocator,
        );

        // side road connecting to the middle
        net.add_road(
            &mut graph,
            vec![Vector3::new(0.0, 0.0, 10.0), Vector3::new(0.0, 0.0, 0.0)],
            1,
            1,
            crate::simulation::network::types::EdgeClass::Standard,
            config.zone_cell_m,
            &mut allocator,
        );
    }
    #[test]
    fn test_split_edge_recalculates_building_frontage() {
        let mut net = TransitNetwork::new();
        let mut graph = RegionGraph::new();
        let config = WorldConfig::default();
        let mut allocator = BuildingAllocator::new();

        net.add_road(
            &mut graph,
            vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)],
            1,
            1,
            crate::simulation::network::types::EdgeClass::Standard,
            config.zone_cell_m,
            &mut allocator,
        );
        let edge_id = graph.edges.len() - 1;
        let residential_asset = register_test_asset(
            &mut allocator,
            "test",
            "split_edge_residential",
            ZoneClass::Residential,
        );

        // Force a mock building at cell_x = 8, which is at 80m.
        allocator
            .buildings
            .push(crate::simulation::buildings::allocator::Building {
                build_generation: 0,
                center_x: 80.0,
                center_y: 10.0,
                support_height_m: 0.0,
                width_cells: 3,
                depth_cells: 3,
                zone_profile_runtime_id: 0,
                parcel_id: LandId::NONE,
                applicant_seed: 0,
                zone_type: crate::simulation::zoning::ZoneType::Residential,
                facing_dir: godot::prelude::Vector2::new(0.0, 1.0),
                frontage_t: 0.85, // Pre-split frontage_t
                side_offset: 1.0,
                front_gap_m: [0.0; 3],
                is_deserted: false,
                budget_distress: false,
                plot_choice: None,
                edge_idx: edge_id,
                side: 1,
                cell_x: 8,
                cell_y: 0,
                occupancy: 0,
                worker_count: 0,
                schooled_workers: [0; 2],
                ill_workers: 0,
                enrolled: 0,
                patients: 0,
                service_funding_override: -1.0,
                asset_id: residential_asset,
                level: 1,
                construction_total_hours: 0,
                construction_complete_slot: 0,
                broken: false,
                economy_profile_runtime_id: 0,
                economy_broken: false,
                resource_inventory: Vec::new(),
                revenue: 0.0,
                operating_budget: 500.0,
                profit_tax_budget_baseline: 500.0,
                last_day_profit: 0.0,
                shipment_cooldown_until_slot: 0,
                daily_owa_input_value: 0.0,
                daily_local_input_value: 0.0,
                daily_city_funded_input_cost: 0.0,
                daily_household_sales_value: 0.0,
                daily_power_service_units: 0.0,
                daily_electricity: Default::default(),
                recent_electricity: Default::default(),
                hourly_economy_activity: 0.0,
                daily_activity_hours: 0.0,
                recent_activity: 0.0,
                daily_power_served_units: 0.0,
                recent_power_service_units: 0.0,
                recent_power_served_units: 0.0,
                paid_workers_in_window: 0,
                funded_job_capacity: 0,
                unpaid_cash_wages_in_window: 0,
                recent_household_sales_value: 0.0,
                commercial_activity_floor_scale: 0.0,
                service_sales_capacity: 0.0,
                service_sales_profile_runtime_id: 0,
                funded_activity: 0.0,
                work_area_scale: 1.0,
                pending_redevelopment: false,
                rezone_grace_days_remaining: 0,
            });

        // Two buildings placed on parcels, 85 m and 20 m along the road: a parcel building has
        // no frontage cell, its `cell_x` is 0 wherever it stands.
        for (parcel_id, frontage_t) in [(7, 0.85), (8, 0.2)] {
            let mut on_parcel = allocator.buildings[0].clone();
            on_parcel.parcel_id = LandId::from_raw(parcel_id);
            on_parcel.cell_x = 0;
            on_parcel.frontage_t = frontage_t;
            allocator.buildings.push(on_parcel);
        }

        // Split the road exactly at 50m (cell 5).
        let junction_id = graph.add_node(Vector3::new(50.0, 0.0, 0.0), NodeType::Junction);
        split_edge(
            &mut net,
            &mut graph,
            edge_id,
            0,
            0.5, // Used to interpolate inside split_edge (dummy)
            junction_id,
            config.zone_cell_m,
            &mut allocator,
        );

        // The parcel buildings follow where they stand: 85 m is 35 m along the second half,
        // 20 m stays on the first. By their cell both stayed on the first half.
        let (far, near) = (&allocator.buildings[1], &allocator.buildings[2]);
        assert_eq!(far.edge_idx, allocator.buildings[0].edge_idx);
        assert!((far.frontage_t - 0.70).abs() < 1e-3, "{}", far.frontage_t);
        assert_eq!(near.edge_idx, edge_id);
        assert!((near.frontage_t - 0.40).abs() < 1e-3, "{}", near.frontage_t);
        assert_eq!((far.cell_x, near.cell_x), (0, 0));

        let b = &allocator.buildings[0];
        // The edge should have split. The building was at cell 8.
        // It migrated to the new edge, so its cell_x should be 8 - 5 = 3.
        assert_eq!(b.cell_x, 3);
        assert_ne!(b.edge_idx, edge_id);

        // original length = 100m. cell = 10m.
        // New edge length = 50m.
        // frontage_t should be updated to a percentage along the new 50m edge.
        // formula: (3 + 1.5) * 10 / 50 = 45 / 50 = 0.90!
        assert!(
            (b.frontage_t - 0.90).abs() < 0.01,
            "Expected 0.90, got {}",
            b.frontage_t
        );
    }

    // A split records the building rows it moves, and their undo records them again, so the
    // row-indexed tables and the census input copy (`SIM-02-I`) take them.
    #[test]
    fn split_records_the_moved_building_rows_and_their_undo() {
        use crate::simulation::buildings::allocator::indexed_test_building;
        let mut net = TransitNetwork::new();
        let mut graph = RegionGraph::new();
        let zone_config = WorldConfig::default();
        let mut allocator = BuildingAllocator::new();
        net.add_road(
            &mut graph,
            vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)],
            1,
            1,
            crate::simulation::network::types::EdgeClass::Standard,
            zone_config.zone_cell_m,
            &mut allocator,
        );
        let edge_id = graph.edges.len() - 1;
        for (cell_x, edge_idx) in [(2, edge_id), (0, usize::MAX), (8, edge_id)] {
            let mut building = indexed_test_building(
                String::new(),
                crate::simulation::zoning::ZoneType::Residential,
                0,
            );
            building.edge_idx = edge_idx;
            building.cell_x = cell_x;
            allocator.buildings.push(building);
        }
        let rows = |allocator: &BuildingAllocator| {
            allocator
                .buildings
                .iter()
                .map(|b| (b.edge_idx, b.cell_x, b.frontage_t.to_bits()))
                .collect::<Vec<_>>()
        };
        let changed = |allocator: &BuildingAllocator, since| {
            let mut changed = Vec::new();
            assert!(allocator.building_changes_since(since, &mut changed));
            changed
        };
        let before = rows(&allocator);
        let revision = allocator.building_ref_revision();
        net.begin_road_edit();
        let junction_id = graph.add_node(Vector3::new(50.0, 0.0, 0.0), NodeType::Junction);
        split_edge(
            &mut net,
            &mut graph,
            edge_id,
            0,
            0.5,
            junction_id,
            zone_config.zone_cell_m,
            &mut allocator,
        );
        assert_ne!(rows(&allocator), before);
        assert_eq!(changed(&allocator, revision), [0, 2]);
        assert_eq!(allocator.census_copy_changes.rows, [0, 2]);
        let revision = allocator.building_ref_revision();
        net.rollback_road_edit_dependents(&mut allocator);
        assert_eq!(rows(&allocator), before);
        assert_eq!(changed(&allocator, revision), [0, 2]);
    }
}
