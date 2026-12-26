// SPDX-License-Identifier: GPL-3.0-or-later

//! A building on the rim of a turning circle (`ROAD-149`): what stands in for the point on its
//! road's side that every other building has. Its road is the circle's one road, attached to at
//! exactly the end the circle lies at (`frontage_t` 0 or 1); that end and the node's circle are
//! the whole predicate ([`RimEnd::at`]), so nothing is stored. Its point on the road is the rim's,
//! straight ahead of its drive or its front. `docs/parcels.md` section 7.3 owns the contract.

use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::buildings::allocator::geometry::front_gap_at;
use crate::simulation::buildings::allocator::placement::BUILDING_SITE_ROAD_SAMPLE_INSET_M;
use crate::simulation::network::graph::{Edge, RegionGraph};
use crate::simulation::network::roadbed::side_band_width_m;
use crate::simulation::network::turning_circles::rim_touch_angle;
use godot::prelude::Vector2;

/// The end of a road that lies in a turning circle, with the circle round it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RimEnd {
    /// The disc's centre, the road end's node.
    pub(crate) centre: Vector2,
    /// Whether the circle lies at the road's start.
    pub(crate) at_start: bool,
    // The surface's radius, and its walk's or shoulder's outer edge's, the narrower side's.
    radius_m: f32,
    outer_m: f32,
}

impl RimEnd {
    /// The circles at the ends of `edge`. O(1).
    pub(crate) fn ends<'a>(
        graph: &'a RegionGraph,
        edge: &'a Edge,
    ) -> impl Iterator<Item = Self> + 'a {
        [(edge.start_node, true), (edge.end_node, false)]
            .into_iter()
            .filter_map(move |(node, at_start)| {
                let node = graph.node(node);
                let radius_m = node.turning_circle?;
                let band_m = side_band_width_m(edge, -1).min(side_band_width_m(edge, 1));
                Some(Self {
                    centre: Vector2::new(node.pos.x, node.pos.z),
                    at_start,
                    radius_m,
                    outer_m: radius_m + band_m,
                })
            })
    }

    /// The circle a building attached at `t` of edge `edge_idx` stands round: `t` is exactly the
    /// end of the road that a circle lies at. `None` for every other building, whose cost is one
    /// comparison. O(1).
    pub(crate) fn at(graph: &RegionGraph, edge_idx: usize, t: f32) -> Option<Self> {
        if t > 0.0 && t < 1.0 {
            return None;
        }
        let edge = graph.get_edge(edge_idx).filter(|edge| !edge.deleted)?;
        Self::ends(graph, edge).find(|end| end.at_start == (t <= 0.0))
    }

    /// Whether a building attached at `t` of edge `edge_idx` is attached at exactly the end that
    /// lies at `node`: [`Self::at`] for the circle there when an edit has just ended it. O(1).
    pub(crate) fn was_at(graph: &RegionGraph, edge_idx: usize, t: f32, node: u32) -> bool {
        (t <= 0.0 || t >= 1.0)
            && graph.get_edge(edge_idx).is_some_and(|edge| {
                let end = if t <= 0.0 { edge.start_node } else { edge.end_node };
                graph.get_valid_node(end) == graph.get_valid_node(node)
            })
    }

    /// The circle of edge `edge_idx` that the front centre `front` of a lot faces: one whose rim
    /// lies no farther from it than the road's own side. O(1) for a road without a circle, else
    /// O(the road's points).
    pub(crate) fn fronting(graph: &RegionGraph, edge_idx: usize, front: Vector2) -> Option<Self> {
        let edge = graph.get_edge(edge_idx).filter(|edge| !edge.deleted)?;
        let end = Self::ends(graph, edge).min_by(|a, b| a.gap_m(front).total_cmp(&b.gap_m(front)))?;
        let beside = BuildingAllocator::project_point_to_edge_centerline(edge_idx, edge, front)
            .and_then(|at| {
                BuildingAllocator::claimed_road_side_connection_pos(graph, edge_idx, at.side, at.t)
            });
        beside
            .is_none_or(|side| end.gap_m(front).abs() <= side.distance_to(front))
            .then_some(end)
    }

    /// The end's place on its road, `frontage_t` of every building round the circle.
    pub(crate) fn t(&self) -> f32 {
        if self.at_start { 0.0 } else { 1.0 }
    }

    /// How far the walk round the rim reaches from the centre, metres: where a lot's front begins.
    pub(crate) fn reach_m(&self) -> f32 {
        self.outer_m
    }

    /// How far `point` lies outside the walk round the rim, metres (negative within it).
    pub(crate) fn gap_m(&self, point: Vector2) -> f32 {
        self.centre.distance_to(point) - self.outer_m
    }

    // The point `out_m` from the centre towards `toward`.
    fn on_ray(&self, toward: Vector2, out_m: f32) -> Vector2 {
        let ray = toward - self.centre;
        ray.try_normalized().map_or(self.centre, |ray| self.centre + ray * out_m)
    }

    // How far ahead of `from` along the unit vector `facing` the circle of `out_m` round the
    // centre is met. `None` where the line passes it by.
    fn ahead_m(&self, from: Vector2, facing: Vector2, out_m: f32) -> Option<f32> {
        let to = self.centre - from;
        let off = facing.cross(to);
        let half = out_m * out_m - off * off;
        (half >= 0.0).then(|| facing.dot(to) - half.sqrt())
    }

    /// The rim's point straight ahead of `from` along the unit vector `facing`, just inside the
    /// outer edge of its walk or shoulder: what
    /// [`BuildingAllocator::claimed_road_side_connection_pos`] is beside a road. The point towards
    /// `from` where the line passes the circle by.
    pub(crate) fn connection(&self, from: Vector2, facing: Vector2) -> Vector2 {
        let out_m = self.outer_m - BUILDING_SITE_ROAD_SAMPLE_INSET_M;
        match self.ahead_m(from, facing, out_m) {
            Some(ahead) => from + facing * ahead,
            None => self.on_ray(from, out_m),
        }
    }

    /// The verge between the front line of a lot (its centre `front`, `half_width_m` to each side,
    /// facing `facing`, the disc's centre) and the rim's walk, as
    /// [`lot_front_gaps`](super::geometry::lot_front_gaps) gives a road's: at the line's ends and
    /// centre, straight ahead. The parabola through them meets the walk at the line's ends, or at
    /// `VERGE_REACH` of the circle where they lie farther out; where it would fall short of the walk
    /// between, on a lot aside of the middle, all three are the shortfall longer. O(1).
    pub(crate) fn verge_m(&self, front: Vector2, facing: Vector2, half_width_m: f32) -> [f32; 3] {
        let reach = VERGE_REACH * self.outer_m / half_width_m.max(f32::EPSILON);
        let verge = |s: f32| {
            let point = front + facing.orthogonal() * (s * half_width_m);
            self.ahead_m(point, facing, self.outer_m).unwrap_or(0.0).max(0.0)
        };
        let at = reach.min(1.0);
        let mid = verge(0.0);
        let end = |s: f32| mid + (verge(s) - mid) / (at * at);
        let line = [end(-at), mid, end(at)];
        let short = (-4..=4)
            .map(|k| at * k as f32 / 4.0)
            .map(|s| verge(s) - front_gap_at(line, s))
            .fold(0.0, f32::max);
        line.map(|gap| gap + short)
    }

    /// The point towards `toward` that lies `inset_m` inside the rim's kerb.
    pub(crate) fn inside_kerb(&self, toward: Vector2, inset_m: f32) -> Vector2 {
        self.on_ray(toward, (self.radius_m - inset_m).max(0.0))
    }

    /// Whether a kerb cut `width_m` wide at the rim's point `toward` lies on the rim between the
    /// fillets of the mouth of `edge`, the circle's road: the junction rule of a cut on the rim. O(1).
    pub(crate) fn cut_is_clear(&self, edge: &Edge, toward: Vector2, width_m: f32) -> bool {
        let points = &edge.physical_geometry;
        let next = if self.at_start { points.get(1) } else { points.iter().rev().nth(1) };
        let Some(next) = next else {
            return false;
        };
        let stem = Vector2::new(next.x, next.z) - self.centre;
        let off_stem = stem.angle_to(toward - self.centre).abs();
        let half = (0.5 * width_m / self.outer_m).min(1.0).asin();
        off_stem - half >= rim_touch_angle(edge, self.radius_m) - CUT_SLACK_RAD
    }
}

// The float slack of a cut that ends exactly where the rim leaves its fillet.
const CUT_SLACK_RAD: f32 = 1e-4;
// How far to the side of the circle's middle, of its radius, a verge is still measured straight
// ahead: beyond it the walk runs away from the line faster than it runs along it.
const VERGE_REACH: f32 = 0.8;

impl BuildingAllocator {
    /// The road's point of something at `from` that faces `facing` (a unit vector), attached at
    /// `edge_t` of `edge_idx`'s `side`: the rim's ahead of it at a turning circle
    /// ([`RimEnd::connection`]), else the road side's
    /// ([`Self::claimed_road_side_connection_pos`]), whose cost it has.
    pub(crate) fn claimed_connection_ahead(
        graph: &RegionGraph,
        edge_idx: usize,
        side: i8,
        edge_t: f32,
        (from, facing): (Vector2, Vector2),
    ) -> Option<Vector2> {
        match RimEnd::at(graph, edge_idx, edge_t) {
            Some(rim) => Some(rim.connection(from, facing)),
            None => Self::claimed_road_side_connection_pos(graph, edge_idx, side, edge_t),
        }
    }
}
