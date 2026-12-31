// SPDX-License-Identifier: GPL-3.0-or-later

//! Geometry helpers for sampling world-space positions along road edges.

use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::network::graph::{Edge, RegionGraph};
use crate::simulation::network::lanes::Lane;
use godot::prelude::{Vector2, Vector3};

/// Closest road-centerline projection used to bind a building frontage to an edge.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RoadFrontageProjection {
    /// Projected road edge index.
    pub(crate) edge_idx: usize,
    /// Fractional distance along the edge physical geometry.
    pub(crate) t: f32,
    /// Road side relative to the edge tangent, encoded as `-1` or `1`.
    pub(crate) side: i8,
    /// Squared distance from the source point to the projected centerline point.
    pub(crate) dist_sq: f32,
}

impl BuildingAllocator {
    /// Reconstructs an explicit site's center, outward normal and road setback from its attachment.
    pub(crate) fn explicit_frontage_transform(
        graph: &RegionGraph,
        edge_idx: usize,
        frontage_t: f32,
        side: i8,
        depth_m: f32,
    ) -> Option<(Vector2, Vector2, f32)> {
        let edge = graph.get_edge(edge_idx)?;
        let centerline = Self::sample_pos_on_edge(graph, edge_idx, frontage_t);
        let tangent = Self::sample_tangent_on_edge(graph, edge_idx, frontage_t);
        if tangent.length_squared() <= 1e-12 {
            return None;
        }
        let outward = Vector2::new(tangent.y, -tangent.x).normalized() * side as f32;
        // The curb on this side: a pocket edge's kerbs lie off its centreline (`ROAD-95`, D17).
        let setback = frontage_side_offset_m(edge, side);
        let frontage_center = centerline + outward * setback;
        Some((
            frontage_center + outward * (depth_m * 0.5),
            outward,
            setback,
        ))
    }

    /// Returns the world-space (X, Z) position at fractional distance `t` along an edge.
    pub fn get_pos_on_edge(&self, graph: &RegionGraph, edge_idx: usize, t: f32) -> Vector2 {
        Self::sample_pos_on_edge(graph, edge_idx, t)
    }

    /// Point on an edge's roadbed line at share `t` (0 to 1) of its length.
    pub fn sample_pos_on_edge(graph: &RegionGraph, edge_idx: usize, t: f32) -> Vector2 {
        let edge = graph.edge(edge_idx);
        Self::sample_pos_on_polyline(
            &edge.physical_geometry,
            edge.physical_length,
            t.clamp(0.0, 1.0) * edge.physical_length,
        )
    }

    /// Returns the tangent vector (X, Z) at fractional distance `t` along an edge.
    pub fn get_tangent_on_edge(&self, graph: &RegionGraph, edge_idx: usize, t: f32) -> Vector2 {
        Self::sample_tangent_on_edge(graph, edge_idx, t)
    }

    /// Direction of an edge's roadbed line at share `t` (0 to 1) of its length.
    pub fn sample_tangent_on_edge(graph: &RegionGraph, edge_idx: usize, t: f32) -> Vector2 {
        let edge = graph.edge(edge_idx);
        Self::sample_tangent_on_polyline(
            &edge.physical_geometry,
            edge.physical_length,
            t.clamp(0.0, 1.0) * edge.physical_length,
        )
    }

    /// Point on a lane `lane_d` metres from its start, held to its ends.
    pub fn sample_pos_on_lane(lane: &Lane, lane_d: f32) -> Vector2 {
        Self::sample_pos_on_polyline(&lane.geometry, lane.length, lane_d.clamp(0.0, lane.length))
    }

    /// Distance along `points` of the point nearest to `world_pos`, metres.
    pub fn project_point_to_polyline_s(points: &[Vector3], world_pos: Vector2) -> f32 {
        if points.len() < 2 {
            return 0.0;
        }

        let (px, pz) = (world_pos.x, world_pos.y);
        let mut acc_len = 0.0;
        let mut best_dist2 = f32::INFINITY;
        let mut best_idx = usize::MAX;
        let mut best_t = f32::INFINITY;
        let mut best_s = 0.0;

        for i in 0..points.len() - 1 {
            let (a, b) = (points[i], points[i + 1]);
            let (dx, dz) = (b.x - a.x, b.z - a.z);
            let seg_len2 = dx * dx + dz * dz;
            let local_t = if seg_len2 > 1e-12 {
                (((px - a.x) * dx + (pz - a.z) * dz) / seg_len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let off_x = px - (a.x + dx * local_t);
            let off_z = pz - (a.z + dz * local_t);
            let dist2 = off_x * off_x + off_z * off_z;
            let seg_len = segment_length(points, i);

            let better = dist2 < best_dist2
                || (dist2 == best_dist2 && (i < best_idx || (i == best_idx && local_t < best_t)));
            if better {
                best_dist2 = dist2;
                best_idx = i;
                best_t = local_t;
                best_s = acc_len + seg_len * local_t;
            }
            acc_len += seg_len;
        }

        best_s
    }

    pub(crate) fn project_point_to_edge_centerline(
        edge_idx: usize,
        edge: &Edge,
        point: Vector2,
    ) -> Option<RoadFrontageProjection> {
        if edge.physical_geometry.len() < 2 || edge.physical_length <= 1e-6 {
            return None;
        }
        let mut best_dist_sq = f32::INFINITY;
        let mut best_t = 0.0;
        let mut best_side = 1;
        let mut acc_len = 0.0;
        for segment in edge.physical_geometry.windows(2) {
            let a = Vector2::new(segment[0].x, segment[0].z);
            let b = Vector2::new(segment[1].x, segment[1].z);
            let delta = b - a;
            let seg_len_sq = delta.length_squared();
            // Projection is horizontal, but the attachment fraction uses the same 3D
            // arc length as sample_pos_on_edge, lanes, and saved frontage_t values.
            let physical_seg_len = segment[0].distance_to(segment[1]);
            if seg_len_sq <= 1e-12 {
                acc_len += physical_seg_len;
                continue;
            }
            let local_t = ((point - a).dot(delta) / seg_len_sq).clamp(0.0, 1.0);
            let closest = a + delta * local_t;
            let dist_sq = closest.distance_squared_to(point);
            if dist_sq < best_dist_sq {
                let seg_len = seg_len_sq.sqrt();
                let tangent = delta / seg_len;
                let normal = Vector2::new(tangent.y, -tangent.x);
                let to_point = point - closest;
                best_dist_sq = dist_sq;
                best_t =
                    ((acc_len + physical_seg_len * local_t) / edge.physical_length).clamp(0.0, 1.0);
                best_side = if to_point.dot(normal) >= 0.0 { 1 } else { -1 };
            }
            acc_len += physical_seg_len;
        }
        best_dist_sq.is_finite().then_some(RoadFrontageProjection {
            edge_idx,
            t: best_t,
            side: best_side,
            dist_sq: best_dist_sq,
        })
    }

    pub(crate) fn sample_pos_on_polyline(points: &[Vector3], total_len: f32, s_m: f32) -> Vector2 {
        if points.is_empty() {
            return Vector2::ZERO;
        }
        if points.len() == 1 || total_len <= 1e-6 {
            return Vector2::new(points[0].x, points[0].z);
        }

        let target_s = s_m.clamp(0.0, total_len);
        let mut acc_len = 0.0;

        for i in 0..points.len() - 1 {
            let seg_len = segment_length(points, i);
            if seg_len <= 1e-6 {
                continue;
            }
            if acc_len + seg_len >= target_s {
                let local_t = ((target_s - acc_len) / seg_len).clamp(0.0, 1.0);
                let (x0, z0) = (points[i].x, points[i].z);
                return Vector2::new(
                    x0 + (points[i + 1].x - x0) * local_t,
                    z0 + (points[i + 1].z - z0) * local_t,
                );
            }
            acc_len += seg_len;
        }

        Vector2::new(points.last().unwrap().x, points.last().unwrap().z)
    }

    /// Direction of a line `s_m` metres from its start, held to its ends; `total_len` is its
    /// length.
    pub fn sample_tangent_on_polyline(
        points: &[Vector3],
        total_len: f32,
        s_m: f32,
    ) -> Vector2 {
        if points.len() <= 1 || total_len <= 1e-6 {
            return Vector2::RIGHT;
        }

        let target_s = s_m.clamp(0.0, total_len);
        let mut acc_len = 0.0;

        for i in 0..points.len() - 1 {
            let seg_len = segment_length(points, i);
            if seg_len <= 1e-6 {
                continue;
            }
            let next_acc = acc_len + seg_len;
            if next_acc >= target_s {
                let on_start_vertex = target_s == acc_len;
                let on_end_vertex = target_s == next_acc;
                if !on_start_vertex
                    && !on_end_vertex
                    && let Some(tangent) = projected_tangent(points, i)
                {
                    return tangent;
                }

                let last_seg = points.len() - 2;
                let forward_start = if on_end_vertex { i + 1 } else { i };
                if forward_start <= last_seg
                    && let Some(tangent) = first_projected_tangent(points, forward_start, last_seg)
                {
                    return tangent;
                }
                let backward_end = if on_start_vertex {
                    i.saturating_sub(1)
                } else {
                    i
                };
                if let Some(tangent) = last_projected_tangent(points, backward_end) {
                    return tangent;
                }
                return Vector2::RIGHT;
            }
            acc_len = next_acc;
        }

        if let Some(tangent) = last_projected_tangent(points, points.len() - 2) {
            tangent
        } else {
            Vector2::RIGHT
        }
    }
}

// The lines here are read on plain floats: the engine's vector operators are calls of another
// crate, which a test build does not inline (`CODE-45`), nor these two without being told.

// 3D length of segment `i` of `points`.
#[inline(always)]
fn segment_length(points: &[Vector3], i: usize) -> f32 {
    let (a, b) = (&points[i], &points[i + 1]);
    let (dx, dy, dz) = (b.x - a.x, b.y - a.y, b.z - a.z);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

// Unit direction of segment `i` of `points` on the ground, `None` for one without length there.
#[inline(always)]
fn projected_tangent(points: &[Vector3], i: usize) -> Option<Vector2> {
    let (a, b) = (&points[i], &points[i + 1]);
    let (dx, dz) = (b.x - a.x, b.z - a.z);
    let length_sq = dx * dx + dz * dz;
    (length_sq > 1e-12).then(|| {
        let length = length_sq.sqrt();
        Vector2::new(dx / length, dz / length)
    })
}

fn first_projected_tangent(
    points: &[Vector3],
    start_seg: usize,
    end_seg: usize,
) -> Option<Vector2> {
    for i in start_seg..=end_seg {
        if segment_length(points, i) > 1e-6
            && let Some(tangent) = projected_tangent(points, i)
        {
            return Some(tangent);
        }
    }
    None
}

fn last_projected_tangent(points: &[Vector3], end_seg: usize) -> Option<Vector2> {
    for i in (0..=end_seg).rev() {
        if segment_length(points, i) > 1e-6
            && let Some(tangent) = projected_tangent(points, i)
        {
            return Some(tangent);
        }
    }
    None
}

// Farthest a lot's front line can stand off its road and still front it. On a curve the line is
// a chord of the road and stays within a few metres; past the end of the road there is none.
pub(crate) const MAX_FRONT_GAP_M: f32 = 4.0;
// A gap below this is rounding: the lot line stands on the road's edge.
const MIN_FRONT_GAP_M: f32 = 0.01;

/// How far from each of its points [`lot_front_gaps`] looks for roads, on each axis: the edges
/// whose boxes meet that square are the ones a verge reads (`PARCEL-65`).
pub(crate) const FRONT_GAP_SEARCH_M: f32 = MAX_FRONT_GAP_M + 16.0;

/// The three points of a lot front [`lot_front_gaps`] measures at, in its order: the front
/// line's two ends and its centre. O(1).
pub(crate) fn lot_front_points(
    center: Vector2,
    facing_dir: Vector2,
    half_width_m: f32,
    half_depth_m: f32,
) -> [Vector2; 3] {
    let front = center + facing_dir * half_depth_m;
    let lateral = facing_dir.orthogonal();
    [-1.0, 0.0, 1.0].map(|s| front + lateral * (s * half_width_m))
}

/// How far the outer edge of the road in front of a lot (its sidewalk, as `side_offset` counts
/// it) stands off the lot's front line, at the line's two ends and its centre, in the order
/// `-1, 0, 1` along `facing_dir.orthogonal()`. `facing_dir` points from the lot to the road.
/// Zero where they meet, as along a straight road; on a curve the lot is a rigid rectangle, its
/// front line a chord, and the road bends away from it. A point with no road within
/// `MAX_FRONT_GAP_M`, such as a lot corner past the end of its road, reads zero. O(road points
/// near the line).
pub(crate) fn lot_front_gaps(
    graph: &RegionGraph,
    center: Vector2,
    facing_dir: Vector2,
    half_width_m: f32,
    half_depth_m: f32,
) -> [f32; 3] {
    lot_front_points(center, facing_dir, half_width_m, half_depth_m).map(|point| {
        let reach = FRONT_GAP_SEARCH_M;
        let mut gap = f32::INFINITY;
        graph.visit_edges_near_aabb(
            Vector3::new(point.x - reach, 0.0, point.y - reach),
            Vector3::new(point.x + reach, 0.0, point.y + reach),
            |edge_idx| {
                let edge = graph.edge(edge_idx);
                if edge.deleted
                    || edge.primary_type != crate::simulation::network::types::TransitType::Road
                {
                    return;
                }
                for pair in edge.physical_geometry.windows(2) {
                    // A pocket edge's road spans its respective sidewalks about its carriageway's
                    // axis (`ROAD-95`, D17).
                    let (a, b) = edge.carriageway_segment(
                        Vector2::new(pair[0].x, pair[0].z),
                        Vector2::new(pair[1].x, pair[1].z),
                    );
                    let ab = b - a;
                    let t = if ab.length_squared() > 0.0 {
                        ((point - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let outer = edge.width * 0.5
                        + edge.sidewalk_widths.on_lateral(ab.cross(point - a) > 0.0);
                    gap = gap.min((a + ab * t).distance_to(point) - outer);
                }
            },
        );
        if gap <= MAX_FRONT_GAP_M {
            gap.max(0.0)
        } else {
            0.0
        }
    })
}

/// [`Building::side_offset`](super::Building::side_offset) for a frontage on `side` of `edge`
/// (`1` left of its forward direction, `-1` right): the curb on that side, the carriageway's edge
/// plus that side's sidewalk. A pocket edge's kerbs lie off its centreline (`ROAD-95`, D17). `O(1)`.
pub(crate) fn frontage_side_offset_m(edge: &Edge, side: i8) -> f32 {
    edge.frontage_half_width_m(side) + edge.sidewalk_widths.on_building_side(side)
}

/// The gap of [`lot_front_gaps`] at lateral position `s` in `-1..=1` across the lot front,
/// through its three samples; zero below `MIN_FRONT_GAP_M`. A circular road under a chord is a
/// parabola to within millimetres at lot scale.
pub(crate) fn front_gap_at(gaps: [f32; 3], s: f32) -> f32 {
    let [left, mid, right] = gaps;
    let slope = (right - left) * 0.5;
    let bend = (right + left) * 0.5 - mid;
    let gap = mid + slope * s + bend * s * s;
    if gap < MIN_FRONT_GAP_M { 0.0 } else { gap }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::network::graph::SidewalkWidths;
    use crate::simulation::network::roadbed::fixtures::t_junction;

    #[test]
    fn building_setback_tracks_its_own_sidewalk_width() {
        let mut graph = t_junction(false);
        let setback = |graph: &RegionGraph, side| {
            BuildingAllocator::explicit_frontage_transform(graph, 1, 0.5, side, 10.0)
                .unwrap()
                .2
        };
        assert_eq!([setback(&graph, 1), setback(&graph, -1)], [5.0, 5.0]);
        graph.edge_mut(1).sidewalk_widths = SidewalkWidths::new(4.0, 2.5).unwrap();
        // The left curb moves from 3.5 + 1.5 to 3.5 + 4.0 m. The right moves to 3.5 + 2.5 m.
        assert_eq!([setback(&graph, 1), setback(&graph, -1)], [7.5, 6.0]);
    }

    // The three walks as they stood on vector operators, before `CODE-45`.
    mod on_vectors {
        use godot::prelude::{Vector2, Vector3};

        pub fn project(points: &[Vector3], world_pos: Vector2) -> f32 {
            if points.len() < 2 {
                return 0.0;
            }

            let mut acc_len = 0.0;
            let mut best_dist2 = f32::INFINITY;
            let mut best_idx = usize::MAX;
            let mut best_t = f32::INFINITY;
            let mut best_s = 0.0;

            for i in 0..points.len() - 1 {
                let p0 = Vector2::new(points[i].x, points[i].z);
                let p1 = Vector2::new(points[i + 1].x, points[i + 1].z);
                let seg = p1 - p0;
                let seg_len2 = seg.length_squared();
                let local_t = if seg_len2 > 1e-12 {
                    ((world_pos - p0).dot(seg) / seg_len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let closest = p0 + seg * local_t;
                let dist2 = (world_pos - closest).length_squared();
                let seg_len = points[i].distance_to(points[i + 1]);

                let better = dist2 < best_dist2
                    || (dist2 == best_dist2 && (i < best_idx || (i == best_idx && local_t < best_t)));
                if better {
                    best_dist2 = dist2;
                    best_idx = i;
                    best_t = local_t;
                    best_s = acc_len + seg_len * local_t;
                }
                acc_len += seg_len;
            }

            best_s
        }

        pub fn pos(points: &[Vector3], total_len: f32, s_m: f32) -> Vector2 {
            if points.is_empty() {
                return Vector2::ZERO;
            }
            if points.len() == 1 || total_len <= 1e-6 {
                return Vector2::new(points[0].x, points[0].z);
            }

            let target_s = s_m.clamp(0.0, total_len);
            let mut acc_len = 0.0;

            for i in 0..points.len() - 1 {
                let seg_len = points[i].distance_to(points[i + 1]);
                if seg_len <= 1e-6 {
                    continue;
                }
                if acc_len + seg_len >= target_s {
                    let local_t = ((target_s - acc_len) / seg_len).clamp(0.0, 1.0);
                    let p0 = Vector2::new(points[i].x, points[i].z);
                    let p1 = Vector2::new(points[i + 1].x, points[i + 1].z);
                    return p0.lerp(p1, local_t);
                }
                acc_len += seg_len;
            }

            Vector2::new(points.last().unwrap().x, points.last().unwrap().z)
        }

        pub fn tangent(
            points: &[Vector3],
            total_len: f32,
            s_m: f32,
        ) -> Vector2 {
            if points.len() <= 1 || total_len <= 1e-6 {
                return Vector2::RIGHT;
            }

            let target_s = s_m.clamp(0.0, total_len);
            let mut acc_len = 0.0;

            for i in 0..points.len() - 1 {
                let seg_len = points[i].distance_to(points[i + 1]);
                if seg_len <= 1e-6 {
                    continue;
                }
                let next_acc = acc_len + seg_len;
                if next_acc >= target_s {
                    let projected =
                        Vector2::new(points[i + 1].x - points[i].x, points[i + 1].z - points[i].z);
                    let on_start_vertex = target_s == acc_len;
                    let on_end_vertex = target_s == next_acc;
                    if !on_start_vertex && !on_end_vertex && projected.length_squared() > 1e-12 {
                        return projected.normalized();
                    }

                    let last_seg = points.len() - 2;
                    let forward_start = if on_end_vertex { i + 1 } else { i };
                    if forward_start <= last_seg
                        && let Some(tangent) = first_projected_tangent(points, forward_start, last_seg)
                    {
                        return tangent;
                    }
                    let backward_end = if on_start_vertex {
                        i.saturating_sub(1)
                    } else {
                        i
                    };
                    if let Some(tangent) = last_projected_tangent(points, backward_end) {
                        return tangent;
                    }
                    return Vector2::RIGHT;
                }
                acc_len = next_acc;
            }

            if let Some(tangent) = last_projected_tangent(points, points.len() - 2) {
                tangent
            } else {
                Vector2::RIGHT
            }
        }

        fn first_projected_tangent(
            points: &[Vector3],
            start_seg: usize,
            end_seg: usize,
        ) -> Option<Vector2> {
            for i in start_seg..=end_seg {
                let seg_len = points[i].distance_to(points[i + 1]);
                let projected = Vector2::new(points[i + 1].x - points[i].x, points[i + 1].z - points[i].z);
                if seg_len > 1e-6 && projected.length_squared() > 1e-12 {
                    return Some(projected.normalized());
                }
            }
            None
        }

        fn last_projected_tangent(points: &[Vector3], end_seg: usize) -> Option<Vector2> {
            for i in (0..=end_seg).rev() {
                let seg_len = points[i].distance_to(points[i + 1]);
                let projected = Vector2::new(points[i + 1].x - points[i].x, points[i + 1].z - points[i].z);
                if seg_len > 1e-6 && projected.length_squared() > 1e-12 {
                    return Some(projected.normalized());
                }
            }
            None
        }
    }

    #[test]
    fn walks_along_a_line_equal_their_vector_forms_bit_for_bit() {
        // A fixed xorshift stream: the same lines in every run.
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut unit = move || (next() >> 40) as f32 / (1u64 << 24) as f32;
        let bits = |v: Vector2| [v.x.to_bits(), v.y.to_bits()];
        for case in 0..20_000 {
            // Spans from a hair to a city block; the odd one far from the origin.
            let span = [1e-7, 1e-3, 4.0, 300.0][case % 4];
            let origin = if case % 7 == 0 { 9_000.0 } else { 0.0 };
            let mut points: Vec<Vector3> = Vec::new();
            for _ in 0..case % 12 {
                let last = points.last().copied();
                let at = [unit(), unit(), unit()].map(|u| origin + (u - 0.5) * span);
                points.push(match (last, (unit() * 8.0) as u32) {
                    (Some(last), 0) => last,
                    // Straight up: a length in space, none on the ground.
                    (Some(last), 1) => Vector3::new(last.x, at[1], last.z),
                    (Some(last), 2) => Vector3::new(at[0], last.y, last.z),
                    (_, 3) => Vector3::new(-0.0, at[1], 0.0),
                    _ => Vector3::new(at[0], at[1], at[2]),
                });
            }
            let length: f32 = points.windows(2).map(|pair| pair[0].distance_to(pair[1])).sum();
            let knot = points.get(case % points.len().max(1)).copied().unwrap_or(Vector3::ZERO);
            for from in [
                Vector2::new(knot.x, knot.z),
                Vector2::new(origin + (unit() - 0.5) * span * 3.0, origin + (unit() - 0.5) * span),
            ] {
                assert_eq!(
                    BuildingAllocator::project_point_to_polyline_s(&points, from).to_bits(),
                    on_vectors::project(&points, from).to_bits(),
                    "case {case}: {from:?} on {points:?}",
                );
            }
            // Before the start, both ends, past the end, inside, and exactly on a knot.
            let to_knot: f32 = points
                .windows(2)
                .take(case % points.len().max(1))
                .map(|pair| pair[0].distance_to(pair[1]))
                .sum();
            for s_m in [-1.0, 0.0, length, length + 1.0, unit() * length, to_knot] {
                for total in [length, length * 1.5, 0.0] {
                    assert_eq!(
                        bits(BuildingAllocator::sample_pos_on_polyline(&points, total, s_m)),
                        bits(on_vectors::pos(&points, total, s_m)),
                        "case {case}: {s_m} of {total} on {points:?}",
                    );
                    assert_eq!(
                        bits(BuildingAllocator::sample_tangent_on_polyline(&points, total, s_m)),
                        bits(on_vectors::tangent(&points, total, s_m)),
                        "case {case}: {s_m} of {total} on {points:?}",
                    );
                }
            }
        }
    }
}
