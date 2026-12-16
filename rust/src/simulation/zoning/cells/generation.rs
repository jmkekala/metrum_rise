// SPDX-License-Identifier: GPL-3.0-or-later

//! What the roads' cell generation left after `PARCEL-12` round Z1h: the straight curb frame of
//! a road's alignment record (the road edits' alignment refresh, which the saved records follow)
//! and the road corridor test of a saved cell lot's restore.

use super::frontage_line::FrontageLine;
use super::geometry::interiors_overlap;
use super::{CellBounds, GridFrame};
use crate::simulation::network::graph::{Edge, RegionGraph};
use crate::simulation::network::types::{EdgeClass, TransitType};
use glam::DVec2;
use godot::prelude::Vector3;

// Existing parcel/road-query contract bounds the maximum corridor half-width by 128 m.
const ROAD_QUERY_PAD_M: f64 = 128.0;

// The first perpendicular road at the ends of `line`, start first: the curb phase it gives a
// side of `line` (the neighbour's curb across it) and whether it leaves on that side. The
// neighbour's curb is its base road's, and a pocketed base road is ordered among a node's arms
// by its lowest piece id, so a pocket edit moves no anchor (`ROAD-95` round R5d1).
fn junction_anchor(
    graph: &RegionGraph,
    line: &FrontageLine,
    tangent: DVec2,
    normal: DVec2,
    half_width: f64,
) -> Option<(DVec2, bool)> {
    for (node_id, inward) in [(line.ends[0], tangent), (line.ends[1], -tangent)] {
        let mut neighbors: Vec<_> = graph
            .node_adjacency(graph.get_valid_node(node_id))
            .iter()
            .copied()
            .filter(|&id| !line.contains(id))
            .map(|id| {
                (
                    FrontageLine::of(graph, id).map_or(id, |line| line.key()),
                    id,
                )
            })
            .collect();
        neighbors.sort_unstable();
        for (_, id) in neighbors {
            let neighbor = graph.edge(id);
            if neighbor.deleted
                || neighbor.physical_geometry.len() < 2
                || neighbor.primary_type != TransitType::Road
            {
                continue;
            }
            let other_node =
                if graph.get_valid_node(neighbor.start_node) == graph.get_valid_node(node_id) {
                    neighbor.end_node
                } else {
                    neighbor.start_node
                };
            let node = graph.node(graph.get_valid_node(node_id)).pos;
            let other = graph.node(graph.get_valid_node(other_node)).pos;
            let node = DVec2::new(f64::from(node.x), f64::from(node.z));
            let other = DVec2::new(f64::from(other.x), f64::from(other.z));
            let direction = other - node;
            let precision =
                super::geometry::road_source_precision(CellBounds::from_points([node, other]))
                    .max(1e-6 * direction.length());
            if direction.length_squared() == 0.0 || direction.dot(tangent).abs() > precision {
                continue;
            }
            let neighbor_width = f64::from(neighbor.base_width_m()) * 0.5
                + f64::from(
                    neighbor
                        .sidewalk_widths
                        .on_building_side(super::frontage_line::side_towards(neighbor, inward)),
                );
            return Some((
                node + normal * half_width + inward * neighbor_width,
                direction.dot(normal) > 0.0,
            ));
        }
    }
    None
}

/// Computes a straight curb's junction phase in an already selected common basis, on the
/// road's frontage line: a pocket piece's is its base road's (`ROAD-95` round R5d1), whose
/// frame its curbs read moved by their kerbs' moves. The boolean identifies a corner on this
/// curb's side, rather than across the road.
pub(super) fn straight_frame(
    graph: &RegionGraph,
    line: &FrontageLine,
    basis: GridFrame,
    side: f64,
) -> (GridFrame, bool) {
    let start = line.first;
    let direction = line.last - start;
    let (u, v) = basis.axes();
    let tangent = if direction.dot(u).abs() > direction.dot(v).abs() {
        u * direction.dot(u).signum()
    } else {
        v * direction.dot(v).signum()
    };
    let normal = DVec2::new(tangent.y, -tangent.x) * side;
    let half_width = line.half_width_m(side as i8);
    let mut origin = start + normal * half_width;
    let anchor = junction_anchor(graph, line, tangent, normal, half_width);
    if let Some((anchor, _)) = anchor {
        origin += tangent * tangent.dot(anchor - origin);
    }
    (
        basis.at_origin(origin),
        anchor.is_some_and(|(_, same_side)| same_side),
    )
}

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
