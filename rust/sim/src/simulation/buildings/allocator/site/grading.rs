// SPDX-License-Identifier: GPL-3.0-or-later

//! Building-site apron grading and road/terrain tie-in validation.

use super::geometry::{SITE_POINT_EPS_M, point_in_polygon_slice, signed_polygon_area};
use crate::simulation::buildings::allocator::{BuildingAllocator, DemandSpawnPlacementRejection};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::{RoadVec3, RoadbedSystem, side_band_width_m};
use crate::simulation::network::types::EdgeClass;
use crate::simulation::terrain::TerrainSystem;
use godot::prelude::{Vector2, Vector3};

const BUILDING_SITE_GRADING_RING_MULTIPLIERS: [f32; 5] = [0.5, 1.0, 2.0, 4.0, 8.0];
const BUILDING_SITE_SUPPORT_TIE_IN_SAMPLE_STEP_M: f32 = 2.0;
const BUILDING_SITE_SUPPORT_TIE_IN_EPS_M: f32 = 0.05;
// A road seam's point nearer a pad than this meets it within 1:2 of this distance, 5 cm
// (`TERRAIN-82`): a pad touching its sidewalk (a sign on the lot's front corner) meets a road
// that climbs along the touch. Farther points meet it within 1:2 of their own distance.
pub(super) const ROAD_TOUCH_M: f64 = 0.1;
pub(super) const BUILDING_SITE_NEAREST_ROAD_SURFACE_MIN_RADIUS_M: f32 = 3.0;
pub(super) const BUILDING_SITE_NEAREST_ROAD_SURFACE_MAX_RADIUS_M: f32 = 8.0;
const BUILDING_SITE_ROAD_SURFACE_PROBE_INSET_M: f32 = 0.05;
// How far a pad's tie-in rays reach (`docs/terrain.md` T12 (a)): the graded terrain's cap, the
// farthest a pad's cone grades the ground.
const BUILDING_SITE_SUPPORT_TIE_IN_REACH_M: f32 = crate::simulation::terrain::graded::CAP_M as f32;

/// Roads seen by site grading: the graph for nearest-edge probes, the roadbed for heights.
#[derive(Clone, Copy)]
pub(crate) struct SiteRoads<'a> {
    graph: &'a RegionGraph,
    roadbed: &'a RoadbedSystem,
}

impl<'a> SiteRoads<'a> {
    /// Binds the live graph and the roadbed built from it.
    pub(crate) fn new(graph: &'a RegionGraph, roadbed: &'a RoadbedSystem) -> Self {
        Self { graph, roadbed }
    }

    // The visible road height at a point: a tunnel's buried deck lies in the hill under it
    // (`ROAD-61` round R8h), so a pad over a bore reads the ground as if no tunnel ran there.
    fn sample_visible_height(self, x: f32, z: f32) -> Option<f32> {
        self.roadbed.exposed_height_at(x, z)
    }

    // Visits R-tree candidates in ascending edge order for deterministic nearest-edge ties.
    // Cost is O(log(resident edges) + local candidates log(local candidates)).
    fn visit_edges_near_point(
        self,
        pos: Vector3,
        radius_m: f32,
        mut visit: impl FnMut(&RegionGraph, usize),
    ) {
        let mut edges = self.graph.get_edges_near_point(pos, radius_m);
        edges.sort_unstable();
        edges.dedup();
        for edge in edges {
            visit(self.graph, edge);
        }
    }
}
pub(super) struct SiteGradingContext<'a> {
    terrain: &'a TerrainSystem,
    roads: SiteRoads<'a>,
    safe_step_m: f32,
    max_distance_m: f32,
}

impl<'a> SiteGradingContext<'a> {
    pub(super) fn new(
        terrain: &'a TerrainSystem,
        graph: &'a RegionGraph,
        road_surface: &'a RoadbedSystem,
        safe_step_m: f32,
        max_distance_m: f32,
    ) -> Self {
        Self {
            terrain,
            roads: SiteRoads::new(graph, road_surface),
            safe_step_m,
            max_distance_m,
        }
    }
}

#[derive(Clone, Copy)]
struct FootprintEdge {
    start: Vector2,
    end: Vector2,
    outward: Vector2,
    sample_count: u32,
}

pub(crate) fn building_site_support_tie_in_is_valid(
    footprint_world: &[Vector2],
    support_height_m: f32,
    terrain: &TerrainSystem,
    graph: &RegionGraph,
    road_surface: &RoadbedSystem,
) -> bool {
    if !support_height_m.is_finite() {
        return false;
    }
    let safe_step_m = BUILDING_SITE_SUPPORT_TIE_IN_SAMPLE_STEP_M.max(f32::EPSILON);
    let context = SiteGradingContext::new(
        terrain,
        graph,
        road_surface,
        safe_step_m,
        BUILDING_SITE_SUPPORT_TIE_IN_REACH_M,
    );
    visit_footprint_grading_rays(footprint_world, safe_step_m, |seam, outward| {
        building_site_support_tie_in_ray_is_valid(support_height_m, seam, outward, &context)
    })
}

/// Chooses the closest feasible level pad to the preferred road-connection height.
/// Intersects exact unions of the existing ray-height intervals, plus driveway grade intervals;
/// it does not raise the slope limit or move the road. Ties choose the lower height. The rays
/// read the base terrain and the roads out to the graded terrain's cap (`docs/terrain.md` T12
/// (a)). With `meet_roads` (a building's placement, `TERRAIN-82`) the pad must also meet every
/// grounded road seam within the reach within 1:2 (`road_seam_support_bounds`); the zoning
/// check of a whole lot's interior does without, as no design levels all of it.
/// `neighbours` narrows the driveway and road interval to the heights the standing pads near it
/// allow (`TERRAIN-83`, `BuildingAllocator::neighbour_support_band`), so a pad shifts within
/// what its street allows before it is refused. That band is intersected with the rays' result:
/// the same heights as starting the rays from it (each ray step intersects with a union, which
/// distributes), and a refusal names its cause: `SiteSupportTieInInvalid` when the driveways,
/// roads and rays leave nothing, `NeighborSiteHeightConflict` when only the neighbours do.
/// `setback` is the band a setback ramp's grade cap allows (`BUILD-05`,
/// `ramp::placement_setback_band`; unbounded without one), intersected with the rays' result
/// before the neighbours' band, so the pad shifts within it too; `SetbackRampTooSteep` when the
/// driveways, roads and rays leave heights but none within it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn solve_building_site_support_height(
    footprint: &[Vector2],
    preferred: f32,
    connections: &[(Vector2, f32)],
    meet_roads: bool,
    setback: (f32, f32),
    neighbours: impl FnOnce(f32, f32) -> (f32, f32),
    terrain: &TerrainSystem,
    graph: &RegionGraph,
    surface: &RoadbedSystem,
) -> Result<f32, DemandSpawnPlacementRejection> {
    use DemandSpawnPlacementRejection::{
        NeighborSiteHeightConflict, SetbackRampTooSteep, SiteSupportTieInInvalid,
    };
    if footprint.len() < 3 || !preferred.is_finite() || connections.is_empty() {
        return Err(SiteSupportTieInInvalid);
    }
    let mut low = f32::NEG_INFINITY;
    let mut high = f32::INFINITY;
    for &(point, height) in connections {
        let distance = if point_in_polygon_slice(point, footprint) {
            0.0
        } else {
            (0..footprint.len())
                .map(|i| {
                    let a = footprint[i];
                    let delta = footprint[(i + 1) % footprint.len()] - a;
                    let t = ((point - a).dot(delta) / delta.length_squared()).clamp(0.0, 1.0);
                    point.distance_to(a + delta * t)
                })
                .fold(f32::INFINITY, f32::min)
        };
        let budget = distance * crate::simulation::terrain::graded::TIE_IN_SLOPE as f32;
        low = low.max(height - budget);
        high = high.min(height + budget);
    }
    if meet_roads && low <= high {
        let (lo, hi) =
            road_seam_support_bounds(footprint, surface, f64::from(low), f64::from(high));
        (low, high) = (lo as f32, hi as f32);
    }
    if low > high {
        return Err(SiteSupportTieInInvalid);
    }
    let (band_low, band_high) = neighbours(low, high);
    let context = SiteGradingContext::new(
        terrain,
        graph,
        surface,
        BUILDING_SITE_SUPPORT_TIE_IN_SAMPLE_STEP_M,
        BUILDING_SITE_SUPPORT_TIE_IN_REACH_M,
    );
    let mut intervals = vec![(low, high)];
    let mut next = Vec::new();
    let valid = visit_footprint_grading_rays(footprint, context.safe_step_m, |seam, outward| {
        next.clear();
        for d in grading_ring_distances(context.safe_step_m, context.max_distance_m) {
            let target =
                building_site_raw_tie_in_target_height(seam + outward * d, d, terrain, context.roads);
            let budget = d * crate::simulation::terrain::graded::TIE_IN_SLOPE as f32;
            for &(lo, hi) in &intervals {
                let a = lo.max(target - budget);
                let b = hi.min(target + budget);
                if a <= b {
                    next.push((a, b));
                }
            }
        }
        next.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        intervals.clear();
        for &(lo, hi) in &next {
            if let Some(last) = intervals.last_mut().filter(|last| lo <= last.1) {
                last.1 = last.1.max(hi);
            } else {
                intervals.push((lo, hi));
            }
        }
        !intervals.is_empty()
    });
    if !valid {
        return Err(SiteSupportTieInInvalid);
    }
    intervals.retain_mut(|(lo, hi)| {
        (*lo, *hi) = (lo.max(setback.0), hi.min(setback.1));
        lo <= hi
    });
    if intervals.is_empty() {
        return Err(SetbackRampTooSteep);
    }
    intervals
        .into_iter()
        .filter_map(|(lo, hi)| {
            let (lo, hi) = (lo.max(band_low), hi.min(band_high));
            (lo <= hi).then(|| preferred.clamp(lo, hi))
        })
        .min_by(|a, b| {
            (a - preferred)
                .abs()
                .total_cmp(&(b - preferred).abs())
                .then(a.total_cmp(b))
        })
        .ok_or(NeighborSiteHeightConflict)
}

// `[low, high]` narrowed to the heights a level pad over `footprint` may take and still meet
// every grounded road seam within the tie-in reach within 1:2 (`TERRAIN-82`, `docs/terrain.md`
// T12): at every point of such a seam, of height `h` and distance `d` from the pad,
// `h - k max(d, t) <= H <= h + k max(d, t)`, `t` the touch distance (`ROAD_TOUCH_M`, so 5 cm
// where a pad touches a road). These are the seams the graded
// terrain grades from (the roadbed's grounded outer chains, as the ramp reads them,
// `site/ramp.rs`), so a pad within them raises no wall at a road's edge and its ramps stay
// within 1:2; a pad below them would stand under a road's bank. A tunnel approach's seams
// (retained) are left out: their structure walls close every step. Exact over each seam:
// `seam_edge_cone` per pad edge on the seam's parts beyond the touch distance, and the ends of
// its part within it (`touch_interval`, the footprint is convex).
// `low > high` when no height meets them all. A run of eight seams is skipped whole when its
// box lies beyond the reach of the pad's box or its heights cannot narrow the interval at that
// box distance, so a solve costs `O(pieces in reach + runs met + seams kept x pad edges)`.
fn road_seam_support_bounds(
    footprint: &[Vector2],
    roadbed: &RoadbedSystem,
    low: f64,
    high: f64,
) -> (f64, f64) {
    use crate::simulation::terrain::graded::TIE_IN_SLOPE;
    let pad: Vec<[f64; 2]> = footprint
        .iter()
        .map(|p| [f64::from(p.x), f64::from(p.y)])
        .collect();
    let pad_box = pad.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])],
    );
    let reach = f64::from(BUILDING_SITE_SUPPORT_TIE_IN_REACH_M);
    let query = [
        pad_box[0] - reach,
        pad_box[1] - reach,
        pad_box[2] + reach,
        pad_box[3] + reach,
    ];
    let box_distance = |b: [f64; 4]| {
        let dx = (b[0] - pad_box[2]).max(pad_box[0] - b[2]).max(0.0);
        let dz = (b[1] - pad_box[3]).max(pad_box[1] - b[3]).max(0.0);
        (dx * dx + dz * dz).sqrt()
    };
    // Both closures read the interval as it narrows.
    let bounds = std::cell::Cell::new((low, high));
    let narrows = |b: [f64; 4], (lowest, highest): (f64, f64)| {
        let d = box_distance(b);
        let budget = TIE_IN_SLOPE * d.max(ROAD_TOUCH_M);
        let (low, high) = bounds.get();
        d <= reach && (highest - budget > low || lowest + budget < high)
    };
    let mut pieces = Vec::new();
    roadbed.for_each_grounded_seam_in_bounds_where(
        query,
        &mut pieces,
        narrows,
        |[a, b], retained| {
            if retained {
                return;
            }
            let ab = [a.x.min(b.x), a.z.min(b.z), a.x.max(b.x), a.z.max(b.z)];
            if !narrows(ab, (a.y.min(b.y), a.y.max(b.y))) {
                return;
            }
            let (mut low, mut high) = bounds.get();
            let mut add = |a: RoadVec3, b: RoadVec3| {
                for i in 0..pad.len() {
                    let (lower, upper) = seam_edge_cone(a, b, pad[i], pad[(i + 1) % pad.len()]);
                    (low, high) = (low.max(lower), high.min(upper));
                }
            };
            // The part of the seam within the touch distance meets the pad within 1:2 of that
            // distance: its height is linear, so its ends bound it. The parts outside, within 1:2
            // of their own distance.
            match touch_interval(a, b, footprint, &pad) {
                None => add(a, b),
                Some((u1, u2)) => {
                    let (p1, p2) = (a.lerp(b, u1), a.lerp(b, u2));
                    if u1 > 0.0 {
                        add(a, p1);
                    }
                    if u2 < 1.0 {
                        add(p2, b);
                    }
                    let budget = TIE_IN_SLOPE * ROAD_TOUCH_M;
                    for p in [p1, p2] {
                        (low, high) = (low.max(p.y - budget), high.min(p.y + budget));
                    }
                }
            }
            bounds.set((low, high));
        },
    );
    bounds.get()
}

// The pad's distance to a point: zero inside, else to its nearest edge.
fn pad_distance(x: [f64; 2], footprint: &[Vector2], pad: &[[f64; 2]]) -> f64 {
    if point_in_polygon_slice(Vector2::new(x[0] as f32, x[1] as f32), footprint) {
        return 0.0;
    }
    (0..pad.len())
        .map(|i| point_segment_distance(x, pad[i], pad[(i + 1) % pad.len()]))
        .fold(f64::INFINITY, f64::min)
}

// The parameters `[u1, u2]` of the seam `a -> b` within [`ROAD_TOUCH_M`] of the (convex) pad,
// `None` when it keeps farther. The distance is convex along the seam: its least point by a
// ternary search, the interval's ends by bisection on either side, a fixed 48 steps each, only
// for a seam that comes that near (one the pad touches). O(pad edges) otherwise.
fn touch_interval(
    a: RoadVec3,
    b: RoadVec3,
    footprint: &[Vector2],
    pad: &[[f64; 2]],
) -> Option<(f64, f64)> {
    let (pa, pb) = ([a.x, a.z], [b.x, b.z]);
    let nearest = (0..pad.len())
        .map(|i| segment_distance(pa, pb, pad[i], pad[(i + 1) % pad.len()]))
        .fold(f64::INFINITY, f64::min)
        .min(pad_distance(pa, footprint, pad));
    if nearest > ROAD_TOUCH_M {
        return None;
    }
    let at = |u: f64| {
        let x = [pa[0] + (pb[0] - pa[0]) * u, pa[1] + (pb[1] - pa[1]) * u];
        pad_distance(x, footprint, pad)
    };
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..48 {
        let (m1, m2) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
        if at(m1) <= at(m2) {
            hi = m2;
        } else {
            lo = m1;
        }
    }
    let least = 0.5 * (lo + hi);
    // The last parameter on each side whose distance is still within the touch.
    let edge = |inside: f64, outside: f64| {
        if at(outside) <= ROAD_TOUCH_M {
            return outside;
        }
        let (mut i, mut o) = (inside, outside);
        for _ in 0..48 {
            let m = 0.5 * (i + o);
            if at(m) <= ROAD_TOUCH_M {
                i = m;
            } else {
                o = m;
            }
        }
        i
    };
    Some((edge(least, 0.0), edge(least, 1.0)))
}

// The distance between two segments in the plane: zero where they cross, else the least of
// their ends' distances to the other.
pub(super) fn segment_distance(a: [f64; 2], b: [f64; 2], p: [f64; 2], q: [f64; 2]) -> f64 {
    let cross = |o: [f64; 2], x: [f64; 2], y: [f64; 2]| {
        (x[0] - o[0]) * (y[1] - o[1]) - (x[1] - o[1]) * (y[0] - o[0])
    };
    let (d1, d2) = (cross(p, q, a), cross(p, q, b));
    let (d3, d4) = (cross(a, b, p), cross(a, b, q));
    if d1 * d2 < 0.0 && d3 * d4 < 0.0 {
        return 0.0;
    }
    point_segment_distance(a, p, q)
        .min(point_segment_distance(b, p, q))
        .min(point_segment_distance(p, a, b))
        .min(point_segment_distance(q, a, b))
}

// The cone bounds one road seam `a -> b` (XZ and height) sets on a level pad's height through
// one pad edge `p -> q`: `max (h - k d)` and `min (h + k d)` over the seam's points, `d` the
// distance to the edge. Exact: `h + k |x - y|` over the seam's points `x` and the edge's `y` is
// convex, so its minimum lies on the seam's ends (against the whole edge), on the seam against
// the edge's ends (closed form: where `k` times the distance's slope cancels the seam's grade),
// or where the two cross (`d = 0`); elsewhere inside, a stationary point in the edge's position
// leaves `h + k d` linear along the seam, so a boundary or the crossing ties it. Likewise the
// maximum of `h - k d`. O(1).
fn seam_edge_cone(a: RoadVec3, b: RoadVec3, p: [f64; 2], q: [f64; 2]) -> (f64, f64) {
    use crate::simulation::terrain::graded::TIE_IN_SLOPE as K;
    let mut lower = f64::NEG_INFINITY;
    let mut upper = f64::INFINITY;
    let mut add = |h: f64, d: f64| {
        lower = lower.max(h - K * d);
        upper = upper.min(h + K * d);
    };
    for end in [a, b] {
        add(end.y, point_segment_distance([end.x, end.z], p, q));
    }
    let (dx, dz) = (b.x - a.x, b.z - a.z);
    let length = (dx * dx + dz * dz).sqrt();
    if length <= 1.0e-9 {
        return (lower, upper);
    }
    let (ux, uz) = (dx / length, dz / length);
    let grade = (b.y - a.y) / length;
    // Along the seam against a fixed point `e`: `h(x) = a.y + grade x`, `d(x)^2 = r^2 + (x -
    // x0)^2`. With `|grade| < k`, `h + k d` is least at `x0 - (grade / k) r / sqrt(1 - (grade /
    // k)^2)` and `h - k d` greatest at the mirror point, each clamped to the seam; otherwise
    // both are monotone and the seam's ends hold them.
    let ratio = grade / K;
    if ratio.abs() < 1.0 {
        let shift = ratio / (1.0 - ratio * ratio).sqrt();
        for e in [p, q] {
            let (ex, ez) = (e[0] - a.x, e[1] - a.z);
            let x0 = ex * ux + ez * uz;
            let r = (ex * uz - ez * ux).abs();
            let at = |x: f64| a.y + grade * x;
            let dist = |x: f64| (r * r + (x - x0) * (x - x0)).sqrt();
            let x = (x0 - shift * r).clamp(0.0, length);
            upper = upper.min(at(x) + K * dist(x));
            let x = (x0 + shift * r).clamp(0.0, length);
            lower = lower.max(at(x) - K * dist(x));
        }
    }
    // Where the seam crosses the edge, at that height.
    let (ex, ez) = (q[0] - p[0], q[1] - p[1]);
    let denom = dx * ez - dz * ex;
    if denom.abs() > 1.0e-12 {
        let (wx, wz) = (p[0] - a.x, p[1] - a.z);
        let t = (wx * ez - wz * ex) / denom;
        let s = (wx * dz - wz * dx) / denom;
        if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&s) {
            let h = a.y + (b.y - a.y) * t;
            lower = lower.max(h);
            upper = upper.min(h);
        }
    }
    (lower, upper)
}

fn point_segment_distance(x: [f64; 2], p: [f64; 2], q: [f64; 2]) -> f64 {
    let (dx, dz) = (q[0] - p[0], q[1] - p[1]);
    let length_sq = dx * dx + dz * dz;
    let t = if length_sq <= 1.0e-18 {
        0.0
    } else {
        (((x[0] - p[0]) * dx + (x[1] - p[1]) * dz) / length_sq).clamp(0.0, 1.0)
    };
    let (ox, oz) = (x[0] - p[0] - dx * t, x[1] - p[1] - dz * t);
    (ox * ox + oz * oz).sqrt()
}

/// Padding needed to capture every terrain and nearest-road dependency of site feasibility:
/// the tie-in reach (the graded terrain's cap), the nearest-road probe radius and one terrain
/// cell of bilinear support.
pub(crate) fn site_feasibility_dependency_margin_m(terrain: &TerrainSystem) -> f32 {
    BUILDING_SITE_SUPPORT_TIE_IN_REACH_M
        + BUILDING_SITE_NEAREST_ROAD_SURFACE_MAX_RADIUS_M
        + terrain.cell_size_m()
}

fn visit_footprint_grading_rays(
    footprint_world: &[Vector2],
    safe_step_m: f32,
    mut visit: impl FnMut(Vector2, Vector2) -> bool,
) -> bool {
    let signed_area = signed_polygon_area(footprint_world);
    if signed_area.abs() <= f32::EPSILON {
        return false;
    }
    let loop_is_ccw = signed_area > 0.0;
    let mut edges = Vec::with_capacity(footprint_world.len());

    for edge_idx in 0..footprint_world.len() {
        let start = footprint_world[edge_idx];
        let end = footprint_world[(edge_idx + 1) % footprint_world.len()];
        let delta = end - start;
        let length_m = delta.length();
        if length_m <= f32::EPSILON {
            return false;
        }
        let outward = if loop_is_ccw {
            Vector2::new(delta.y, -delta.x)
        } else {
            Vector2::new(-delta.y, delta.x)
        } / length_m;
        edges.push(FootprintEdge {
            start,
            end,
            outward: corrected_footprint_outward(footprint_world, (start + end) * 0.5, outward),
            sample_count: ((length_m / safe_step_m).ceil() as u32).max(1),
        });
    }

    for edge in &edges {
        for sample_idx in 0..=edge.sample_count {
            let t = sample_idx as f32 / edge.sample_count as f32;
            if !visit(edge.start.lerp(edge.end, t), edge.outward) {
                return false;
            }
        }
    }

    for vertex_idx in 0..footprint_world.len() {
        let previous = edges[(vertex_idx + edges.len() - 1) % edges.len()].outward;
        let next = edges[vertex_idx].outward;
        let bisector = previous + next;
        if bisector.length_squared() <= f32::EPSILON {
            continue;
        }
        let vertex = footprint_world[vertex_idx];
        let outward = corrected_footprint_outward(footprint_world, vertex, bisector.normalized());
        if !visit(vertex, outward) {
            return false;
        }
    }

    true
}

fn building_site_support_tie_in_ray_is_valid(
    seam_height_m: f32,
    seam: Vector2,
    outward: Vector2,
    context: &SiteGradingContext<'_>,
) -> bool {
    for distance_m in grading_ring_distances(context.safe_step_m, context.max_distance_m) {
        let pos = seam + outward * distance_m;
        let target_height_m = building_site_raw_tie_in_target_height(
            pos,
            distance_m,
            context.terrain,
            context.roads,
        );
        let max_delta_m = distance_m.max(0.0)
            * crate::simulation::terrain::graded::TIE_IN_SLOPE as f32
            + BUILDING_SITE_SUPPORT_TIE_IN_EPS_M;
        if (target_height_m - seam_height_m).abs() <= max_delta_m {
            return true;
        }
    }
    false
}

fn grading_ring_distances(safe_step_m: f32, max_distance_m: f32) -> impl Iterator<Item = f32> {
    let mut previous_distance_m = 0.0_f32;
    BUILDING_SITE_GRADING_RING_MULTIPLIERS
        .into_iter()
        .map(move |multiplier| (safe_step_m * multiplier).min(max_distance_m))
        // The envelope need not be a power-of-two multiple of the render step (Kuopio: 20 m).
        // Validation and guide generation must both reach its actual outer boundary.
        .chain(std::iter::once(max_distance_m))
        .filter(move |&distance_m| {
            if distance_m <= previous_distance_m + f32::EPSILON {
                return false;
            }
            previous_distance_m = distance_m;
            true
        })
}

/// Samples the road or terrain target used to validate a proposed pad's support height: the
/// visible road, else the base terrain (`docs/terrain.md` T12 (a)), which the graded terrain
/// grades from.
pub(super) fn building_site_raw_tie_in_target_height(
    pos: Vector2,
    distance_m: f32,
    terrain: &TerrainSystem,
    roads: SiteRoads<'_>,
) -> f32 {
    let nearest_radius_m = distance_m.clamp(
        BUILDING_SITE_NEAREST_ROAD_SURFACE_MIN_RADIUS_M,
        BUILDING_SITE_NEAREST_ROAD_SURFACE_MAX_RADIUS_M,
    );
    if let Some(road_height_m) = building_site_visible_road_height(roads, pos, nearest_radius_m) {
        return road_height_m;
    }
    terrain.sample_height_world(pos.x, pos.y)
}

fn building_site_visible_road_height(
    roads: SiteRoads<'_>,
    pos: Vector2,
    nearest_radius_m: f32,
) -> Option<f32> {
    if let Some(height_m) = roads.sample_visible_height(pos.x, pos.y) {
        return Some(height_m);
    }
    nearest_building_site_road_surface_sample(roads, pos, nearest_radius_m)
        .map(|(_, height_m)| height_m)
}

pub(super) fn nearest_building_site_road_surface_sample(
    roads: SiteRoads<'_>,
    pos: Vector2,
    nearest_radius_m: f32,
) -> Option<(Vector2, f32)> {
    let radius_m = nearest_radius_m.max(0.0);
    if radius_m <= f32::EPSILON {
        return None;
    }
    let mut best: Option<(f32, usize, Vector2, f32)> = None;
    roads.visit_edges_near_point(
        Vector3::new(pos.x, 0.0, pos.y),
        radius_m,
        |graph, edge_idx| {
            let Some(edge) = graph.get_edge(edge_idx) else {
                return;
            };
            // A tunnel is no road a site meets at the surface (`ROAD-61` round R8h).
            if edge.deleted
                || edge.class == EdgeClass::Tunnel
                || edge.physical_geometry.len() < 2
                || edge.physical_length <= 1e-6
            {
                return;
            }
            let Some(projection) =
                BuildingAllocator::project_point_to_edge_centerline(edge_idx, edge, pos)
            else {
                return;
            };
            let center = BuildingAllocator::sample_pos_on_edge(graph, edge_idx, projection.t);
            let tangent = BuildingAllocator::sample_tangent_on_edge(graph, edge_idx, projection.t);
            if tangent.length_squared() <= 1e-12 {
                return;
            }
            let normal = Vector2::new(tangent.y, -tangent.x) * projection.side as f32;
            let probe = center
                + normal * building_site_road_connection_lateral_offset_m(edge, projection.side);
            let dist_sq = probe.distance_squared_to(pos);
            if dist_sq > radius_m * radius_m {
                return;
            }
            let Some(height_m) = roads.sample_visible_height(probe.x, probe.y) else {
                return;
            };
            let replace = best
                .as_ref()
                .is_none_or(|(best_dist_sq, best_edge_idx, _, _)| {
                    dist_sq
                        .total_cmp(best_dist_sq)
                        .then(edge_idx.cmp(best_edge_idx))
                        .is_lt()
                });
            if replace {
                best = Some((dist_sq, edge_idx, probe, height_m));
            }
        },
    );
    best.map(|(_, _, probe, height_m)| (probe, height_m))
}

// The road's outer edge on `side` (sidewalk, or shoulder on a road without sidewalks), just
// inside it; a pocket edge's kerbs lie off its centreline (`ROAD-95`, D17).
pub(super) fn building_site_road_connection_lateral_offset_m(
    edge: &crate::simulation::network::graph::Edge,
    side: i8,
) -> f32 {
    (edge.frontage_half_width_m(side) + side_band_width_m(edge, side)
        - BUILDING_SITE_ROAD_SURFACE_PROBE_INSET_M)
        .max(0.0)
}

fn corrected_footprint_outward(
    footprint_world: &[Vector2],
    seam: Vector2,
    outward: Vector2,
) -> Vector2 {
    if point_in_polygon_slice(seam + outward * SITE_POINT_EPS_M * 8.0, footprint_world) {
        -outward
    } else {
        outward
    }
}
