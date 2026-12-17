// SPDX-License-Identifier: GPL-3.0-or-later

//! What the roads' cell generation left after `PARCEL-12` rounds Z1h and Z2b1: the road corridor
//! test of a saved cell lot's restore.

use super::geometry::interiors_overlap;
use super::CellBounds;
use crate::simulation::network::graph::{Edge, RegionGraph};
use crate::simulation::network::types::EdgeClass;
use glam::DVec2;
use godot::prelude::Vector3;

// Existing parcel/road-query contract bounds the maximum corridor half-width by 128 m.
const ROAD_QUERY_PAD_M: f64 = 128.0;

/// Tests canonical rectangles against every local standard road, including the supplying edge.
pub(crate) fn overlaps_road_corridors(graph: &RegionGraph, corners: &[DVec2; 4]) -> bool {
    let cell_bounds = CellBounds::from_points(*corners);
    let bounds = cell_bounds.expanded(ROAD_QUERY_PAD_M);
    let min = Vector3::new(bounds.min.x as f32, 0.0, bounds.min.y as f32);
    let max = Vector3::new(bounds.max.x as f32, 0.0, bounds.max.y as f32);
    let mut overlaps = false;
    graph.visit_edges_near_aabb(min, max, |id| {
        let edge: &Edge = graph.edge(id);
        if overlaps || edge.deleted || edge.class != EdgeClass::Standard {
            return;
        }
        let asphalt_half_m = f64::from(edge.width) * 0.5;
        let left_m = asphalt_half_m + f64::from(edge.sidewalk_widths.on_lateral(false));
        let right_m = asphalt_half_m + f64::from(edge.sidewalk_widths.on_lateral(true));
        // A pocket edge's corridor is its carriageway's, about the axis shifted by its kerb
        // shift (`ROAD-95`, D17), segment by segment: exact on both sides, with no allocation.
        let shift = f64::from(edge.kerb_shift_m());
        for segment in edge.physical_geometry.windows(2) {
            let mut a = DVec2::new(f64::from(segment[0].x), f64::from(segment[0].z));
            let mut b = DVec2::new(f64::from(segment[1].x), f64::from(segment[1].z));
            if shift != 0.0 {
                let lateral = (b - a).normalize_or_zero().perp() * shift;
                (a, b) = (a + lateral, b + lateral);
            }
            // The contracted corridor lies inside this full-width envelope. Rounding
            // disjoint coordinate intervals cannot create positive-area intersection.
            if !CellBounds::from_points([a, b])
                .expanded(left_m.max(right_m))
                .intersects(cell_bounds)
            {
                continue;
            }
            let precision = super::geometry::road_source_precision(CellBounds::from_points(
                corners.iter().copied().chain([a, b]),
            ));
            let normal = (b - a).normalize_or_zero().perp();
            let left = normal * (left_m - precision).max(0.0);
            let right = normal * (right_m - precision).max(0.0);
            if (left.length_squared() > 0.0 || right.length_squared() > 0.0)
                && interiors_overlap(corners, &[a - left, b - left, b + right, a + right])
            {
                overlaps = true;
                break;
            }
        }
    });
    overlaps
}
