// SPDX-License-Identifier: GPL-3.0-or-later

//! Projection from world points to buildable road frontage positions.

use super::super::geometry::sample_pos_on_polyline;
use crate::simulation::network::graph::RegionGraph;
use godot::prelude::Vector2;

/// A cursor projection with a 3D station and XZ frontage side and distance.
#[derive(Clone, Copy)]
pub(crate) struct ProjectedRoadPoint {
    /// Owning graph edge.
    pub(crate) edge_idx: usize,
    /// Signed side of the road's forward tangent.
    pub(crate) side: i8,
    /// Distance along the physical 3D road polyline.
    pub(crate) s_m: f32,
    /// Total physical polyline length.
    pub(crate) edge_len_m: f32,
    /// Horizontal distance from the cursor to the road centerline.
    pub(crate) dist_m: f32,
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
    let mut best_tangent = Vector2::RIGHT;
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
            best_tangent = segment.normalized();
        }
        accumulated += seg_len;
    }

    if !best_dist2.is_finite() {
        return None;
    }
    let side_one_normal = Vector2::new(best_tangent.y, -best_tangent.x);
    let side = if (point
        - sample_pos_on_polyline(&edge.physical_geometry, edge.physical_length, best_s))
    .dot(side_one_normal)
        >= 0.0
    {
        1
    } else {
        -1
    };
    Some(ProjectedRoadPoint {
        edge_idx,
        side,
        s_m: best_s,
        edge_len_m: edge.physical_length,
        dist_m: best_dist2.sqrt(),
    })
}
