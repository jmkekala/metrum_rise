// SPDX-License-Identifier: GPL-3.0-or-later

//! Turning circles (`ROAD-149`): a cul-de-sac's open paved disc at a road's end, placed by the
//! player and never by the game. A circle is one attribute of the road end's node, its surface
//! radius (`Node::turning_circle`); it adds no node, edge or lane. This module owns its sizes and
//! the rule of which node may hold one, and the plan that places one ([`TurningCirclePlan`]): the
//! road grows on its end's line by the circle's mouth, so that its old end is where the mouth
//! lies. The road end's layout draws the circle (`roadbed::CircleRim`); land, dependents, undo and
//! money are the transaction's (`nodes::sim::turning_circles`). `docs/roads.md` ("Turning
//! circles") owns the contract.

use super::graph::{Edge, Node, RegionGraph, RegionGraphUndoDelta, SIDEWALK_WIDTH_MAX_M};
use super::lanes::pedestrian_junctions::segment_distance_xz;
use super::road_edit::{ROAD_OVER_TUNNEL_M, ROAD_UNDER_BRIDGE_M};
use super::roadbed::{
    ArmKey, EdgeEnd, MAX_ROADBED_HALF_WIDTH_M, MIN_MOUTH_STATION_M, NodeArms, RoadProfile,
    arm_max_station_m, far_end_reserve_m, sole_edge, terminal_plane, visual_roadbed_half_width_m,
    widest_side_band_width_m,
};
use super::roundabouts::{ArmTrim, polygon_about};
use super::types::{EdgeClass, NodeType, TransitFlags, TransitType};
use godot::prelude::{Vector2, Vector3};
use std::collections::HashSet;

/// The smallest and the largest diameter between the kerbs, metres.
pub(crate) const DIAMETER_RANGE_M: [f32; 2] = [18.0, 36.0];
/// The diameter a circle starts at: on a street, and on a gravel road, where a truck with a
/// trailer turns.
const DEFAULT_DIAMETER_M: [f32; 2] = [18.0, 30.0];
// From this diameter on a circle's mouth lets a truck with a trailer in between the kerbs, on
// fillets of the second.
const WIDE_MOUTH_DIAMETER_M: f32 = 30.0;
const WIDE_FILLET_M: f64 = 30.0;
// The largest diameter a tool offers below the wide mouth: one step of its slider less.
const NARROW_MOUTH_MAX_M: f32 = WIDE_MOUTH_DIAMETER_M - 1.0;
// The steepest road end a circle carries on, its whole plane at that grade (`ROAD-149`).
const MAX_GRADE: f32 = 0.06;
// The run back from a road's end that its line and grade are read over.
const END_RUN_M: f32 = 1.0;
// Footprints overlapping by no more than this only touch, as a stroke's (`ROAD-118` JS4a).
const MIN_OVERLAP_M: f32 = 0.01;
// From the rim in to the path a vehicle's middle takes round the circle.
const RIM_TO_PATH_M: f32 = 3.0;
// Beyond the mouth of an exactly straight stem, for the rounding of its knots.
const RESERVE_SLACK_M: f64 = 0.01;

/// Radius of the path round a circle of surface radius `radius_m`.
pub(crate) fn path_radius_m(radius_m: f64) -> f64 {
    radius_m - f64::from(RIM_TO_PATH_M)
}

/// Radius of the fillets that lead the road's edges into the rim of a circle of surface radius
/// `radius_m`: the path's own, and from [`WIDE_MOUTH_DIAMETER_M`] on [`WIDE_FILLET_M`], where the
/// trailer of a truck and trailer cuts in behind a truck that steers out to the path.
pub(crate) fn fillet_radius_m(radius_m: f64) -> f64 {
    if 2.0 * radius_m < f64::from(WIDE_MOUTH_DIAMETER_M) {
        path_radius_m(radius_m)
    } else {
        WIDE_FILLET_M
    }
}

/// The nearest a circle's mouth may lie to its centre: a lane on the axis then shifts onto the
/// path on two arcs of the path's own radius.
pub(crate) fn lead_in_m(radius_m: f64) -> f64 {
    path_radius_m(radius_m) * 3.0_f64.sqrt()
}

/// What a circle of `radius_m` takes of its road `edge` at most, from the node to beyond its mouth:
/// the budget of the circle's own layout and the reserve the road's other end leaves it. The
/// mouth on a straight road, and the metre a mouth keeps from the last run that ends short of
/// it. `O(1)`.
pub(crate) fn mouth_reserve_m(edge: &Edge, radius_m: f64) -> f64 {
    straight_mouth_m(edge, radius_m) + MIN_MOUTH_STATION_M + RESERVE_SLACK_M
}

// Where the mouth of a circle of `radius_m` lies on a straight road: the farther of the lead-in and
// the foot of the narrower side's fillet. `O(1)`.
fn straight_mouth_m(edge: &Edge, radius_m: f64) -> f64 {
    let [left_m, right_m] = fillet_feet_m(edge, radius_m);
    left_m.max(right_m).max(lead_in_m(radius_m))
}

// The station of the left and the right fillet's foot on a straight road. `O(1)`.
fn fillet_feet_m(edge: &Edge, radius_m: f64) -> [f64; 2] {
    let profile = RoadProfile::for_edge(edge);
    let fillet_m = fillet_radius_m(radius_m);
    let reach_m = radius_m + fillet_m;
    [true, false].map(|side| {
        let across_m = f64::from(profile.side_half_widths_m(side).0) + fillet_m;
        (reach_m * reach_m - across_m * across_m).max(0.0).sqrt()
    })
}

/// The angle at the node between `edge` and the ray on which the rim of a circle of `radius_m`
/// leaves its mouth's fillet, the later side's, radians: a kerb cut on the rim lies beyond it on
/// both sides. As on a straight road. `O(1)`.
pub(crate) fn rim_touch_angle(edge: &Edge, radius_m: f32) -> f32 {
    let radius_m = f64::from(radius_m);
    let reach_m = radius_m + fillet_radius_m(radius_m);
    let [left_m, right_m] = fillet_feet_m(edge, radius_m);
    (left_m.min(right_m) / reach_m).min(1.0).acos() as f32
}

// The mouth the layout gives a circle of `radius_m` on a straight road: [`straight_mouth_m`], or
// where a foot would lie less than [`MIN_MOUTH_STATION_M`] short of it, that far beyond the
// farther foot. `O(1)`.
fn drawn_mouth_m(edge: &Edge, radius_m: f64) -> f64 {
    let mouth_m = straight_mouth_m(edge, radius_m);
    let feet_m = fillet_feet_m(edge, radius_m);
    let short = |foot_m: f64| foot_m < mouth_m && mouth_m - foot_m < MIN_MOUTH_STATION_M;
    if feet_m.into_iter().any(short) {
        feet_m[0].max(feet_m[1]) + MIN_MOUTH_STATION_M
    } else {
        mouth_m
    }
}

/// The diameters a circle at the end of `edge` may have, `[min, max]`: every lane lies inside the
/// path, so a wide road's floor is its carriageway and 6 m. Empty (`min > max`) for a road too
/// wide. `O(1)`.
pub(crate) fn diameter_range_m(edge: &Edge) -> [f32; 2] {
    let profile = RoadProfile::for_edge(edge);
    let half_m = [true, false].map(|side| profile.side_half_widths_m(side).0);
    let floor_m = 2.0 * (half_m[0].max(half_m[1]) + RIM_TO_PATH_M);
    [DIAMETER_RANGE_M[0].max(floor_m), DIAMETER_RANGE_M[1]]
}

/// The diameters a tool offers at road end `node`, `[min, max]`: [`diameter_range_m`] of its road,
/// ending below the wide mouth where the place has room for a circle just under it and none for
/// one with it, which stands some 8 m farther out. The whole range at a node that is no road's
/// end. `O(the road's points + log E + nearby roads x their points)`.
pub(crate) fn site_diameter_range_m(graph: &RegionGraph, node: u32) -> [f32; 2] {
    let Some(edge) = sole_edge(graph, node, None) else {
        return DIAMETER_RANGE_M;
    };
    let [min_m, max_m] = diameter_range_m(graph.edge(edge));
    let room = |diameter_m: f32| {
        TurningCirclePlan::prepare(graph, node, diameter_m).is_ok_and(|plan| plan.has_room(graph))
    };
    let narrow = min_m <= NARROW_MOUTH_MAX_M
        && !room(WIDE_MOUTH_DIAMETER_M)
        && room(NARROW_MOUTH_MAX_M);
    [min_m, if narrow { NARROW_MOUTH_MAX_M } else { max_m }]
}

/// Whether `node` may hold a circle of surface radius `radius_m`: the end of exactly one road, on
/// the ground, with lanes both ways, no border connection, and a diameter in
/// [`diameter_range_m`]. The error is the refusal's key. The load refuses a circle by it; whether
/// the road is long enough is the node layout's answer. `O(degree)`.
pub(crate) fn validate_turning_circle(
    graph: &RegionGraph,
    node: u32,
    radius_m: f32,
) -> Result<(), &'static str> {
    if graph.get_valid_node(node) != node || graph.node(node).node_type != NodeType::Junction {
        return Err("turning_circle_needs_road_end");
    }
    let edge = sole_edge(graph, node, None).ok_or("turning_circle_needs_road_end")?;
    let edge = graph.edge(edge);
    if edge.primary_type != TransitType::Road || edge.allowed_types & TransitFlags::CAR == 0 {
        return Err("turning_circle_footpath");
    }
    if edge.class != EdgeClass::Standard {
        return Err("turning_circle_needs_ground");
    }
    if edge.fwd_lanes == 0 || edge.bkw_lanes == 0 {
        return Err("turning_circle_one_way");
    }
    let [min_m, max_m] = diameter_range_m(edge);
    if min_m > max_m {
        return Err("turning_circle_road_too_wide");
    }
    if !(min_m..=max_m).contains(&(2.0 * radius_m)) {
        return Err("turning_circle_size");
    }
    Ok(())
}

/// The diameter a circle at the end of `edge` starts at, within the site's range `[min_m, max_m]`
/// ([`site_diameter_range_m`]). `O(1)`.
pub(crate) fn default_diameter_m(edge: &Edge, [min_m, max_m]: [f32; 2]) -> f32 {
    DEFAULT_DIAMETER_M[usize::from(edge.gravel)].min(max_m).max(min_m)
}

/// How far the footprint of a circle of `radius_m` at the end of `edge` reaches from its node: the
/// walk or shoulder round the rim included, the wider side's. `O(1)`.
pub(crate) fn outer_radius_m(edge: &Edge, radius_m: f32) -> f32 {
    radius_m + widest_side_band_width_m(edge)
}

/// The turning circles whose node lies within `reach_m` of `point` in XZ: node, surface radius and
/// distance, to `visit` in no order. `O(cells of the reach's square + their nodes)`.
pub(crate) fn visit_circles_near(
    graph: &RegionGraph,
    point: Vector3,
    reach_m: f32,
    mut visit: impl FnMut(u32, f32, f32),
) {
    let reach = Vector3::new(reach_m, 0.0, reach_m);
    graph.visit_nodes_near_aabb(point - reach, point + reach, |node| {
        let record = graph.node(node);
        let distance_m = (record.pos.x - point.x).hypot(record.pos.z - point.z);
        if let Some(radius_m) = record.turning_circle
            && distance_m <= reach_m
            && graph.get_valid_node(node) == node
        {
            visit(node, radius_m, distance_m);
        }
    });
}

/// The turning circle whose surface holds `point`, the nearest by its node, then the lowest node.
/// As [`visit_circles_near`] over the largest radius.
pub(crate) fn circle_at(graph: &RegionGraph, point: Vector3) -> Option<u32> {
    let mut best: Option<(f32, u32)> = None;
    visit_circles_near(graph, point, 0.5 * DIAMETER_RANGE_M[1], |node, radius_m, distance_m| {
        if distance_m <= radius_m && best.is_none_or(|best| (distance_m, node) < best) {
            best = Some((distance_m, node));
        }
    });
    best.map(|(_, node)| node)
}

/// Clears the circle of `node` when the node may no longer hold it
/// ([`validate_turning_circle`]): an edit joined, removed or changed its road. Whether it did; the
/// node and the one at its road's other end then lay out again. `O(degree)` at a circle, `O(1)`
/// elsewhere.
pub(crate) fn clear_unheld_circle(graph: &mut RegionGraph, node: u32) -> bool {
    let Some(radius_m) = graph.node(node).turning_circle else {
        return false;
    };
    let unheld = validate_turning_circle(graph, node, radius_m).is_err();
    if unheld {
        graph.set_turning_circle(node, None);
    }
    unheld
}

/// A turning circle an edit ended, as it stood before: the buildings round its rim go with it
/// (`docs/parcels.md` section 7.3, "A house on a rim lot").
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EndedCircle {
    /// The disc's node, a road's end or no node any more.
    pub(crate) node: u32,
    /// The disc's centre.
    pub(crate) centre: Vector2,
    /// How far from the centre a lot round the rim begins at most: the widest walk included.
    pub(crate) reach_m: f32,
}

impl EndedCircle {
    /// The circles that stood when `checkpoint` was taken and no longer stand on `graph`, the
    /// edited graph. One comparison for each node of the checkpoint, and nothing allocated unless a
    /// circle ended.
    pub(crate) fn of_edit(checkpoint: &RegionGraphUndoDelta, graph: &RegionGraph) -> Vec<Self> {
        (checkpoint.stored_nodes())
            .filter_map(|(id, node)| Self::before(id, node, node.turning_circle?))
            .filter(|ended| {
                (ended.node as usize) >= graph.node_count()
                    || graph.get_valid_node(ended.node) != ended.node
                    || graph.node(ended.node).turning_circle.is_none()
            })
            .collect()
    }

    /// The circles that stand on `graph` and that restoring `inverse`, an edit's undo record,
    /// ends: those placed since. Costs as [`Self::of_edit`].
    pub(crate) fn of_undo(inverse: &RegionGraphUndoDelta, graph: &RegionGraph) -> Vec<Self> {
        (inverse.stored_nodes())
            .filter(|&(id, node)| node.turning_circle.is_none() && (id as usize) < graph.node_count())
            .filter_map(|(id, _)| Self::at(graph, id))
            .collect()
    }

    /// The circle at `node`, for an edit about to end it. `O(1)`.
    pub(crate) fn at(graph: &RegionGraph, node: u32) -> Option<Self> {
        let record = graph.node(node);
        Self::before(node, record, record.turning_circle?)
    }

    fn before(node: u32, record: &Node, radius_m: f32) -> Option<Self> {
        Some(Self {
            node,
            centre: Vector2::new(record.pos.x, record.pos.z),
            // and a decimetre, for the lots' rounding to the millimetre
            reach_m: radius_m + SIDEWALK_WIDTH_MAX_M + 0.1,
        })
    }
}

/// A circle's plan (`ROAD-149`): the road end that grows into its middle, the line it grows along
/// and its size. Pure and local, applied to the graph alone ([`Self::apply`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct TurningCirclePlan {
    /// The road end, the circle's middle once applied.
    pub(crate) node: u32,
    /// Its one road, which keeps its id.
    pub(crate) edge: usize,
    /// The node at the road's other end, whose arm along it gets another budget.
    pub(crate) far: u32,
    /// Whether the road starts at the node, so that its stations shift by the growth.
    pub(crate) at_start: bool,
    /// The surface radius.
    pub(crate) radius_m: f32,
    // The road's end as it stands, and the run beyond it: one horizontal metre on the end's line
    // and its climb.
    from: Vector3,
    outward: Vector3,
    old_length_m: f32,
}

impl TurningCirclePlan {
    /// The plan of a circle of `diameter_m` at road end `node`, or its refusal's key, nothing
    /// touched: `turning_circle_exists`, those of [`validate_turning_circle`],
    /// `pocket_edit_first` (a road that is a pocket's body) and `turning_circle_too_steep`.
    /// `O(degree + the points of the last metre)`.
    pub(crate) fn prepare(
        graph: &RegionGraph,
        node: u32,
        diameter_m: f32,
    ) -> Result<Self, &'static str> {
        if node as usize >= graph.node_count() {
            return Err("turning_circle_needs_road_end");
        }
        if graph.node(node).turning_circle.is_some() {
            return Err("turning_circle_exists");
        }
        let radius_m = 0.5 * diameter_m;
        validate_turning_circle(graph, node, radius_m)?;
        let edge_id = sole_edge(graph, node, None).ok_or("turning_circle_needs_road_end")?;
        let edge = graph.edge(edge_id);
        if edge.pocket.is_some() {
            return Err("pocket_edit_first");
        }
        let at_start = graph.get_valid_node(edge.start_node) == node;
        let outward = outward(edge, at_start).ok_or("turning_circle_needs_road_end")?;
        if outward.y.abs() > MAX_GRADE + 1.0e-4 {
            return Err("turning_circle_too_steep");
        }
        Ok(Self {
            node,
            edge: edge_id,
            far: graph.get_valid_node(if at_start { edge.end_node } else { edge.start_node }),
            at_start,
            radius_m,
            from: graph.node(node).pos,
            outward,
            old_length_m: edge.physical_length,
        })
    }

    /// Grows the road by the circle's own mouth, sets the circle and lays its node out: the
    /// mouth's station in the layout on a road long enough for it, which a straight end reads at
    /// any length. Where the layout refuses the circle the road is left at its full reserve, and
    /// the closure refuses the node. The far node is the caller's to lay out. `O(the road's
    /// points + the disc's points + log edges)`.
    pub(crate) fn apply(&self, graph: &mut RegionGraph) {
        graph.set_turning_circle(self.node, Some(self.radius_m));
        let reserve_m = mouth_reserve_m(graph.edge(self.edge), f64::from(self.radius_m)) as f32;
        self.grow(graph, reserve_m);
        let nodes = HashSet::from([self.node]);
        graph.rebuild_intersection_clips_for_nodes(&nodes);
        let edge = graph.edge(self.edge);
        let mouth_m = if self.at_start { edge.start_clip } else { edge.end_clip };
        if mouth_m > 0.0 {
            self.grow(graph, mouth_m);
            graph.rebuild_intersection_clips_for_nodes(&nodes);
        }
    }

    fn grow(&self, graph: &mut RegionGraph, by_m: f32) {
        graph.move_dead_end(self.node, self.edge, self.from + self.outward * by_m);
    }

    /// What the growth did to the road's stations, for its dependents, on the applied graph.
    pub(crate) fn growth(&self, graph: &RegionGraph) -> ArmTrim {
        ArmTrim {
            edge: self.edge,
            at_start: self.at_start,
            old_length_m: self.old_length_m,
            new_length_m: graph.edge(self.edge).physical_length,
        }
    }

    /// What the edit builds, as metres of its road: the growth, and the disc's surface at the
    /// roadbed's width. `O(1)`, on the applied graph.
    pub(crate) fn built_m(&self, graph: &RegionGraph) -> f64 {
        let edge = graph.edge(self.edge);
        let profile = RoadProfile::for_edge(edge);
        let width_m: f32 = [true, false].map(|side| profile.side_half_widths_m(side).1).iter().sum();
        let disc_m2 = std::f64::consts::PI * f64::from(self.radius_m).powi(2);
        f64::from(edge.physical_length - self.old_length_m) + disc_m2 / f64::from(width_m)
    }

    /// The two corridors the edit newly covers on the applied graph, each a centreline and its
    /// half width: the road's growth and the disc with its walk. `O(1)`.
    pub(crate) fn corridors(&self, graph: &RegionGraph) -> [([Vector3; 2], f32); 2] {
        self.corridors_to(graph, graph.node(self.node).pos)
    }

    // [`Self::corridors`] with the disc's middle at `centre`, before or after the growth.
    fn corridors_to(&self, graph: &RegionGraph, centre: Vector3) -> [([Vector3; 2], f32); 2] {
        let edge = graph.edge(self.edge);
        // A corridor needs a length: a centimetre at the disc's middle.
        let hair = self.outward * MIN_OVERLAP_M;
        [
            ([self.from, centre], visual_roadbed_half_width_m(edge)),
            ([centre - hair, centre], outer_radius_m(edge, self.radius_m)),
        ]
    }

    /// The disc with its walk on the applied graph as strips across the road's axis, 1 m long at
    /// most, for a query that samples across a corridor: each strip's centreline and its half
    /// width, the disc's widest in it. `O(diameter)`.
    pub(crate) fn disc_strips(&self, graph: &RegionGraph) -> impl Iterator<Item = ([Vector3; 2], f32)> {
        let (centre, outward) = (graph.node(self.node).pos, self.outward);
        let reach_m = outer_radius_m(graph.edge(self.edge), self.radius_m);
        let half = reach_m.ceil() as i32;
        (-half..half).map(move |strip| {
            let along_m = [strip, strip + 1].map(|at| (at as f32).clamp(-reach_m, reach_m));
            let near_m = if strip < 0 { along_m[1] } else { along_m[0] };
            let half_m = (reach_m * reach_m - near_m * near_m).max(0.0).sqrt();
            (along_m.map(|at_m| centre + outward * at_m), half_m)
        })
    }

    /// The road whose footprint, or whose own turning circle, the edit would overlap on the
    /// applied graph, the lowest id: any road or walkway on the ground, a bridge less than a
    /// road's clearance above and a tunnel less than its cover below. `O(log E + nearby roads x
    /// their points)`.
    pub(crate) fn road_in_the_way(&self, graph: &RegionGraph) -> Option<usize> {
        self.road_in_the_way_of(graph, graph.node(self.node).pos)
    }

    // Whether the circle would have its room, read on the graph as it stands: the grown road long
    // enough for the mouth beside what its other end takes, and no road or circle in the way. The
    // edit's own check refuses for either as `turning_circle_no_room`. `O(the road's points + log E
    // + nearby roads x their points)`.
    fn has_room(&self, graph: &RegionGraph) -> bool {
        let edge = graph.edge(self.edge);
        let mouth_m = drawn_mouth_m(edge, f64::from(self.radius_m));
        let run_m = |pair: &[Vector3]| {
            f64::from(pair[1].x - pair[0].x).hypot(f64::from(pair[1].z - pair[0].z))
        };
        let length_m = edge.geometry.windows(2).map(run_m).sum::<f64>() + mouth_m;
        let end = if self.at_start { EdgeEnd::Start } else { EdgeEnd::End };
        let far_m = far_end_reserve_m(graph, ArmKey { edge: self.edge, end });
        arm_max_station_m(length_m, far_m) >= mouth_m
            && self
                .road_in_the_way_of(graph, self.from + self.outward * mouth_m as f32)
                .is_none()
    }

    // [`Self::road_in_the_way`] of a disc whose middle is `centre`.
    fn road_in_the_way_of(&self, graph: &RegionGraph, centre: Vector3) -> Option<usize> {
        let corridors = self.corridors_to(graph, centre);
        let pad_m = corridors[1].1 + MAX_ROADBED_HALF_WIDTH_M;
        let pad = Vector3::new(pad_m, 0.0, pad_m);
        let min = self.from.coord_min(centre) - pad;
        let max = self.from.coord_max(centre) + pad;
        let mut found: Option<usize> = None;
        graph.visit_edges_near_aabb(min, max, |id| {
            let other = graph.edge(id);
            if id == self.edge
                || other.deleted
                || !matches!(other.primary_type, TransitType::Road | TransitType::Foot)
                || found.is_some_and(|found| found < id)
            {
                return;
            }
            let half_m = visual_roadbed_half_width_m(other);
            let meets = other.physical_geometry.windows(2).any(|pair| {
                let apart = match other.class {
                    EdgeClass::Standard => false,
                    EdgeClass::Bridge => pair[0].y.min(pair[1].y) - centre.y >= ROAD_UNDER_BRIDGE_M,
                    EdgeClass::Tunnel => centre.y - pair[0].y.max(pair[1].y) >= ROAD_OVER_TUNNEL_M,
                };
                !apart
                    && corridors.iter().any(|&([a, b], reach_m)| {
                        segment_distance_xz(a, b, pair[0], pair[1])
                            < reach_m + half_m - MIN_OVERLAP_M
                    })
            });
            if meets {
                found = Some(id);
            }
        });
        if found.is_some() {
            return found;
        }
        // Another circle reaches past its own road's footprint. Two circles apart by more than
        // the largest pair, or one from the growth, never meet.
        let largest_m = 0.5 * DIAMETER_RANGE_M[1] + MAX_ROADBED_HALF_WIDTH_M;
        visit_circles_near(graph, centre, 3.0 * largest_m, |node, radius_m, _| {
            let Some(road) = sole_edge(graph, node, None).filter(|_| node != self.node) else {
                return;
            };
            let rim_m = outer_radius_m(graph.edge(road), radius_m);
            let at = graph.node(node).pos;
            let meets = corridors.iter().any(|&([a, b], reach_m)| {
                segment_distance_xz(a, b, at, at) < reach_m + rim_m - MIN_OVERLAP_M
            });
            if meets && found.is_none_or(|found| road < found) {
                found = Some(road);
            }
        });
        found
    }
}

// The run beyond the end of `edge` (its start or its end), one horizontal metre with its climb: from
// the nearest point back at least [`END_RUN_M`] away, else from the road's other end. `None` for
// a road of one place. `O(points of that run)`.
fn outward(edge: &Edge, at_start: bool) -> Option<Vector3> {
    let points = &edge.geometry;
    let back = |step: usize| points[if at_start { step } else { points.len() - 1 - step }];
    let end = back(0);
    let run = |point: Vector3| (end.x - point.x).hypot(end.z - point.z);
    let from = (1..points.len()).map(back).find(|&point| run(point) >= END_RUN_M);
    let from = from.unwrap_or(back(points.len() - 1));
    let run_m = run(from);
    (run_m > 1.0e-3).then(|| (end - from) / run_m)
}

/// The outline a tool draws of the circle at `node`: the rim of the surface with its fillets, and
/// the outer edge of the walk or shoulder round it, each from the mouth's left side round to its
/// right and closed over the mouth, at the disc's height. Empty where the node holds none. `O(the
/// disc's points)`.
pub(crate) fn circle_lines(graph: &RegionGraph, node: u32) -> [Vec<Vector3>; 2] {
    let layout = NodeArms::collect(graph, node).and_then(|mut arms| arms.layout().ok());
    let (Some(layout), Some(plane)) = (layout, terminal_plane(graph, node)) else {
        return Default::default();
    };
    let Some(sector) = layout.sectors.first().filter(|sector| sector.circle.is_some()) else {
        return Default::default();
    };
    let boundaries = &layout.boundaries[sector.boundaries.clone()];
    [boundaries.first(), boundaries.last()].map(|boundary| {
        let samples = boundary.map_or(&[][..], |boundary| &layout.samples[boundary.samples.clone()]);
        let point = |sample: &super::roadbed::RoadVec2| {
            let (x, z) = (sample.x as f32, sample.y as f32);
            Vector3::new(x, plane.height_at_xz(x, z), z)
        };
        samples.iter().chain(samples.first()).map(point).collect()
    })
}

/// The outline of a refused circle of `diameter_m` at road end `node`: the rim and the walk's outer
/// edge as plain circles of 64 sides where it would stand, about the node itself where the
/// road's line cannot be read. `O(points of the last metre)`.
pub(crate) fn refused_lines(graph: &RegionGraph, node: u32, diameter_m: f32) -> [Vec<Vector3>; 2] {
    let radius_m = 0.5 * diameter_m;
    let at = graph.node(node).pos;
    let edge = sole_edge(graph, node, None).map(|edge| graph.edge(edge));
    let (centre, outer_m) = edge.map_or((at, radius_m), |edge| {
        let run = outward(edge, graph.get_valid_node(edge.start_node) == node);
        // One that stands is drawn where it stands.
        let grown = graph.node(node).turning_circle.is_none();
        let mouth_m = if grown { straight_mouth_m(edge, f64::from(radius_m)) as f32 } else { 0.0 };
        (at + run.unwrap_or(Vector3::ZERO) * mouth_m, outer_radius_m(edge, radius_m))
    });
    [radius_m, outer_m].map(|radius_m| polygon_about(centre, radius_m))
}
