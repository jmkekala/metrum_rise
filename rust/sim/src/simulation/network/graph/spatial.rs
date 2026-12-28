// SPDX-License-Identifier: GPL-3.0-or-later

//! Spatial indexing for nodes and edges using R-Trees and chunked grids.

use super::data::{EdgeEntry, RegionGraph};
use godot::prelude::*;
use rstar::AABB;

impl RegionGraph {
    /// Dimension of a single routing chunk (512m). Used for CCH hierarchy partitioning.
    pub const CHUNK_SIZE: f32 = 512.0;
    /// Dimension of a single node lookup chunk (16m). Used for fast proximity searches.
    pub const NODE_CHUNK_SIZE: f32 = 16.0;

    /// Returns the routing chunk coordinates for a given world-space position.
    pub fn get_chunk_coords(pos: godot::prelude::Vector3) -> (i32, i32) {
        (
            (pos.x / Self::CHUNK_SIZE).floor() as i32,
            (pos.z / Self::CHUNK_SIZE).floor() as i32,
        )
    }

    /// Returns the node lookup chunk coordinates for a given world-space position.
    pub fn get_node_chunk_coords(pos: godot::prelude::Vector3) -> (i32, i32) {
        (
            (pos.x / Self::NODE_CHUNK_SIZE).floor() as i32,
            (pos.z / Self::NODE_CHUNK_SIZE).floor() as i32,
        )
    }

    /// Returns the routing chunk coordinates for the given node.
    pub fn get_node_chunk(&self, node_id: u32) -> (i32, i32) {
        Self::get_chunk_coords(self.nodes[node_id as usize].pos)
    }

    /// Every edge the R-tree holds with its envelope, sorted by edge id, for index consistency
    /// checks against the live edges.
    #[cfg(any(test, feature = "test-support"))]
    pub fn spatial_edge_entries(&self) -> Vec<(usize, [f32; 4])> {
        let mut entries: Vec<_> = self
            .spatial_edge_rt
            .iter()
            .map(|entry| {
                let (low, high) = (entry.envelope.lower(), entry.envelope.upper());
                (entry.edge_idx, [low[0], low[1], high[0], high[1]])
            })
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.partial_cmp(&b.1).unwrap()));
        entries
    }

    /// Inserts an edge into the R-Tree spatial index.
    pub fn add_to_spatial_index(&mut self, edge_idx: usize) {
        let edge = &self.edges[edge_idx];
        if edge.deleted {
            return;
        }

        // Find the bounding box for this edge
        let mut min_x = f32::MAX;
        let mut max_x = f32::MIN;
        let mut min_z = f32::MAX;
        let mut max_z = f32::MIN;

        for p in &edge.physical_geometry {
            min_x = min_x.min(p.x);
            max_x = max_x.max(p.x);
            min_z = min_z.min(p.z);
            max_z = max_z.max(p.z);
        }

        self.spatial_edge_rt.insert(EdgeEntry {
            edge_idx,
            envelope: AABB::from_corners([min_x, min_z], [max_x, max_z]),
        });
    }

    /// Removes an edge from the R-Tree spatial index.
    pub fn remove_from_spatial_index(&mut self, edge_idx: usize) {
        // Recompute AABB to find the entry in the R-Tree.
        // Assumes this is called while the edge still has its original geometry.
        let edge = &self.edges[edge_idx];
        let mut min_x = f32::MAX;
        let mut max_x = f32::MIN;
        let mut min_z = f32::MAX;
        let mut max_z = f32::MIN;

        for p in &edge.physical_geometry {
            min_x = min_x.min(p.x);
            max_x = max_x.max(p.x);
            min_z = min_z.min(p.z);
            max_z = max_z.max(p.z);
        }

        let entry = EdgeEntry {
            edge_idx,
            envelope: AABB::from_corners([min_x, min_z], [max_x, max_z]),
        };

        self.spatial_edge_rt.remove(&entry);
    }

    /// Registers a canonical node in the chunked node lookup grid; a retired one stays out
    /// (`ROAD-124`).
    pub fn add_node_to_spatial_index(&mut self, node_id: u32) {
        if self.get_valid_node(node_id) != node_id || self.nodes[node_id as usize].retired {
            return;
        }
        let pos = self.nodes[node_id as usize].pos;
        let chunk_coords = Self::get_node_chunk_coords(pos);
        let chunk = self.spatial_node_grid.entry(chunk_coords).or_default();
        if !chunk.contains(&node_id) {
            chunk.push(node_id);
        }
    }

    /// The 16 m node grid's cells with their nodes, both ascending, empty cells left out: what a
    /// loaded graph must rebuild exactly (`ROAD-124`). Tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn node_grid_cells(&self) -> Vec<((i32, i32), Vec<u32>)> {
        let mut cells: Vec<_> = self
            .spatial_node_grid
            .iter()
            .filter(|(_, nodes)| !nodes.is_empty())
            .map(|(&cell, nodes)| {
                let mut nodes = nodes.clone();
                nodes.sort_unstable();
                (cell, nodes)
            })
            .collect();
        cells.sort_unstable();
        cells
    }

    /// Removes a node from the chunked node lookup grid.
    pub fn remove_node_from_spatial_index(&mut self, node_id: u32, pos: Vector3) {
        let chunk_coords = Self::get_node_chunk_coords(pos);
        if let Some(chunk) = self.spatial_node_grid.get_mut(&chunk_coords) {
            chunk.retain(|&id| id != node_id);
        }
    }

    /// Finds all edges whose bounding boxes overlap the circle at `pos` with `radius`, in the
    /// unspecified order of [`get_edges_near_aabb`](Self::get_edges_near_aabb).
    pub fn get_edges_near_point(&self, pos: godot::prelude::Vector3, radius: f32) -> Vec<usize> {
        let min = godot::prelude::Vector3::new(pos.x - radius, 0.0, pos.z - radius);
        let max = godot::prelude::Vector3::new(pos.x + radius, 0.0, pos.z + radius);
        self.get_edges_near_aabb(min, max)
    }

    /// Finds all edges whose bounding boxes intersect the given AABB, each once.
    ///
    /// The order is unspecified: it is the R-tree's traversal order, which follows the tree's
    /// shape and so its insertion and removal history (a loaded graph and the same graph built
    /// by edits can differ). A caller whose result depends on the order sorts the edges first,
    /// by edge id (`ROAD-68` open question 37, decided 2026-10-26).
    pub fn get_edges_near_aabb(
        &self,
        min: godot::prelude::Vector3,
        max: godot::prelude::Vector3,
    ) -> Vec<usize> {
        let envelope = AABB::from_corners([min.x, min.z], [max.x, max.z]);
        self.spatial_edge_rt
            .locate_in_envelope_intersecting(&envelope)
            .map(|e| e.edge_idx)
            .collect()
    }

    /// Visits intersecting edge bounds without allocating traversal or candidate buffers.
    pub fn visit_edges_near_aabb(
        &self,
        min: Vector3,
        max: Vector3,
        mut visit: impl FnMut(usize),
    ) {
        let envelope = AABB::from_corners([min.x, min.z], [max.x, max.z]);
        // Internal iteration uses the call stack, avoiding the external iterator's SmallVec spill.
        // The visiting order is the tree's, unspecified as the collecting query's is.
        let _ = self
            .spatial_edge_rt
            .locate_in_envelope_intersecting_int(&envelope, |entry| {
                visit(entry.edge_idx);
                std::ops::ControlFlow::<()>::Continue(())
            });
    }

    /// Whether `test` holds for an edge whose bounds intersect the AABB, tested in the tree's
    /// unspecified order until one does. Allocation-free.
    pub(crate) fn any_edge_near_aabb(
        &self,
        min: Vector3,
        max: Vector3,
        mut test: impl FnMut(usize) -> bool,
    ) -> bool {
        let envelope = AABB::from_corners([min.x, min.z], [max.x, max.z]);
        self.spatial_edge_rt
            .locate_in_envelope_intersecting_int(&envelope, |entry| {
                if test(entry.edge_idx) {
                    std::ops::ControlFlow::Break(())
                } else {
                    std::ops::ControlFlow::Continue(())
                }
            })
            .is_break()
    }

    /// Visits indexed nodes inside an inclusive XZ rectangle without allocating candidates.
    /// Cost is O(min(covered cells, hash table capacity) + nodes in visited cells).
    pub fn visit_nodes_near_aabb(
        &self,
        min: Vector3,
        max: Vector3,
        mut visit: impl FnMut(u32),
    ) {
        let min_chunk = Self::get_node_chunk_coords(min);
        let max_chunk = Self::get_node_chunk_coords(max);
        if min_chunk.0 > max_chunk.0 || min_chunk.1 > max_chunk.1 {
            return;
        }
        let mut visit_chunk = |node_ids: &[u32]| {
            for &node_id in node_ids {
                if self.nodes.get(node_id as usize).is_some_and(|node| {
                    node.pos.x >= min.x
                        && node.pos.x <= max.x
                        && node.pos.z >= min.z
                        && node.pos.z <= max.z
                }) {
                    visit(node_id);
                }
            }
        };
        let width = (i64::from(max_chunk.0) - i64::from(min_chunk.0) + 1) as u64;
        let height = (i64::from(max_chunk.1) - i64::from(min_chunk.1) + 1) as u64;
        // HashMap iteration scans retained capacity, including empty slots after a rebuild.
        if width.saturating_mul(height) > self.spatial_node_grid.capacity() as u64 {
            for node_ids in self.spatial_node_grid.values() {
                visit_chunk(node_ids);
            }
        } else {
            for chunk_x in min_chunk.0..=max_chunk.0 {
                for chunk_z in min_chunk.1..=max_chunk.1 {
                    if let Some(node_ids) = self.spatial_node_grid.get(&(chunk_x, chunk_z)) {
                        visit_chunk(node_ids);
                    }
                }
            }
        }
    }

    /// Returns sorted, unique node IDs inside an inclusive XZ rectangle.
    pub fn get_nodes_near_aabb(&self, min: Vector3, max: Vector3) -> Vec<u32> {
        let mut nodes = Vec::new();
        self.visit_nodes_near_aabb(min, max, |node_id| nodes.push(node_id));
        nodes.sort_unstable();
        nodes.dedup();
        nodes
    }

    /// Returns the coordinates of all chunks (512m) that an edge's AABB overlaps.
    pub fn get_edge_chunks(&self, edge_idx: usize) -> Vec<(i32, i32)> {
        let mut result = Vec::new();
        if edge_idx >= self.edges.len() {
            return result;
        }
        let edge = &self.edges[edge_idx];
        if edge.deleted {
            return result;
        }

        let mut min_x = f32::MAX;
        let mut max_x = f32::MIN;
        let mut min_z = f32::MAX;
        let mut max_z = f32::MIN;
        for p in &edge.physical_geometry {
            min_x = min_x.min(p.x);
            max_x = max_x.max(p.x);
            min_z = min_z.min(p.z);
            max_z = max_z.max(p.z);
        }

        let min_c = Self::get_chunk_coords(godot::prelude::Vector3::new(min_x, 0.0, min_z));
        let max_c = Self::get_chunk_coords(godot::prelude::Vector3::new(max_x, 0.0, max_z));

        for cx in min_c.0..=max_c.0 {
            for cz in min_c.1..=max_c.1 {
                result.push((cx, cz));
            }
        }
        result
    }
}
