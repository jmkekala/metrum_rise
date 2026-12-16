// SPDX-License-Identifier: GPL-3.0-or-later

//! Projection from world points to buildable road frontage positions.

use crate::simulation::network::graph::RegionGraph;
use godot::prelude::Vector2;

/// A point's projection onto a road: its station along the physical 3D polyline.
#[derive(Clone, Copy)]
pub(crate) struct ProjectedRoadPoint {
    /// Distance along the physical 3D road polyline.
    pub(crate) s_m: f32,
    /// Total physical polyline length.
    pub(crate) edge_len_m: f32,
}

/// Projects a cursor onto a known edge without requiring it to remain in the frontage band.
pub(crate) fn project_point_to_edge(
    graph: &RegionGraph,
    edge_idx: usize,
    point: Vector2,
) -> Option<ProjectedRoadPoint> {
    let edge = graph.edge(edge_idx);
    if edge.physical_geometry.len() < 2 || edge.physical_length <= 1e-6 {
        return None;
    }

    let mut best_dist2 = f32::INFINITY;
    let mut best_s = 0.0;
    let mut accumulated = 0.0;

    for window in edge.physical_geometry.windows(2) {
        let p0 = Vector2::new(window[0].x, window[0].z);
        let p1 = Vector2::new(window[1].x, window[1].z);
        let segment = p1 - p0;
        let len2 = segment.length_squared();
        let seg_len = window[0].distance_to(window[1]);
        if len2 <= 1e-12 || seg_len <= 1e-6 {
            continue;
        }
        let local_t = ((point - p0).dot(segment) / len2).clamp(0.0, 1.0);
        let closest = p0 + segment * local_t;
        let dist2 = (point - closest).length_squared();
        if dist2 < best_dist2 {
            best_dist2 = dist2;
            best_s = accumulated + seg_len * local_t;
        }
        accumulated += seg_len;
    }

    if !best_dist2.is_finite() {
        return None;
    }
    Some(ProjectedRoadPoint {
        s_m: best_s,
        edge_len_m: edge.physical_length,
    })
}
