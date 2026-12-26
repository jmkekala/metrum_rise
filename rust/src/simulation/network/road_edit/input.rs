// SPDX-License-Identifier: GPL-3.0-or-later

//! Road-tool input preparation: alignment simplification, endpoint snapping and the vertical
//! profile solve shared by preview and committed placement.

use crate::config;
use crate::simulation::network::graph::{Edge, RegionGraph, RoadMedian};
use crate::simulation::network::road_types::RoadAttributes;
use super::support::{RebuiltPieces, StrokeSupport};
use crate::simulation::network::roadbed::{PieceId, RoadbedSystem, ground_seat_m};
use crate::simulation::network::topology::StrokeGrade;
use crate::simulation::network::types::EdgeClass;
use crate::simulation::network::types::TransitType;
use crate::simulation::network::grade::{
    GradeScratch, ROAD_GRADE_MAX, ROAD_GRADE_WARNING, SourcePoint, construct_within_grade,
    least_grade, maximum_envelope, source_bounds, source_ground_m,
};
use crate::simulation::terrain::TerrainSystem;
use godot::prelude::Vector3;
use std::cell::RefCell;

// Road profile preparation thresholds shared by preview and committed placement.
const ROAD_POINT_SIMPLIFY_DISTANCE_M: f32 = 0.5;
const ROAD_PROFILE_SAMPLE_STEP_M: f32 = 6.0;
const ROAD_PROFILE_SOLVER_ITERS: usize = 64;
const ROAD_PROFILE_SMOOTH_WEIGHT: f32 = 0.22;
const ROAD_PROFILE_TERRAIN_WEIGHT: f32 = 0.30;
const ROAD_PROFILE_MAX_GRADE_CHANGE_PER_M: f32 = 0.018;
/// How far a stroke's end stands above its support before the follow-ground profile makes it a
/// bridge, the least clearance across its section where a draft's grade line spans as a bridge
/// (`ROAD-143`), and how deep below the ground it must reach to be a tunnel or cut run
/// (`ROAD-112` round H), metres.
pub(crate) const PREVIEW_CLEARANCE_M: f32 = 1.0;
// The solve's design grade, which it relaxes span by span towards the ground's slope, up to the
// hard maximum (`ROAD-68` open question 37).
pub(super) const ROAD_PROFILE_MAX_GRADE: f32 = ROAD_GRADE_WARNING;

/// How a stroke's heights are made: the profile field of a stroke request (`ROAD-112` round H,
/// plan section 4), part of the preview's and the plan's identity, the refusal report and the
/// replay record. A draft's grade line is cut into strokes of these by the road tool's
/// segmentation (`nodes/sim/road_tool/height.rs`); a stroke drawn without one is `FollowGround`, or
/// `Tunnel` with the tunnel intent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum RoadProfile {
    /// Today's solve: the ends and met carriageways pin, the rest is the smoothed profile within
    /// the source band of the ground; the authored heights decide only the class, a bridge when
    /// an end stands more than [`PREVIEW_CLEARANCE_M`] above its support and none that far below
    /// it (and a ramp from an elevated bridge terminal down to the ground).
    #[default]
    FollowGround,
    /// A ground road holding the authored heights: the same solve with the stroke's own heights
    /// (linear along each segment) as its targets in place of the ground, the ends pinned at them
    /// (a joined node's at its graph height) and met carriageways pinned as in `FollowGround`;
    /// never a bridge. The grade line's parts above the ground that are no bridge (on fill, up
    /// to 5 m at the centreline), and the shallow cuts.
    HeldGround,
    /// A bridge keeping its authored heights whatever its ends' clearance: the grade line's
    /// spans, between the points where its section clears the ground by
    /// [`PREVIEW_CLEARANCE_M`] (`ROAD-143`), over water and above 5 m. Clearance, the
    /// ground-transition rule and `bridge_too_low` judge it as they judge an inferred bridge.
    Bridge,
    /// The tunnel intent (`ROAD-61`, [`super::tunnel`]): the authored profile on the tunnel
    /// lattice, a bore where the section cover reaches the cover rule, approaches in a cut.
    Tunnel,
}

impl RoadProfile {
    /// The profile of a stroke drawn with the retired tunnel toggle (`ROAD-61`; tests still name
    /// strokes by it): `Tunnel` or `FollowGround`.
    #[cfg(test)]
    pub(crate) fn from_tunnel(tunnel: bool) -> Self {
        if tunnel { Self::Tunnel } else { Self::FollowGround }
    }

    /// The profile's code in the refusal report's replay record and the bridge: 0 follow ground,
    /// 1 held ground, 2 bridge, 3 tunnel.
    pub(crate) fn code(self) -> i32 {
        match self {
            Self::FollowGround => 0,
            Self::HeldGround => 1,
            Self::Bridge => 2,
            Self::Tunnel => 3,
        }
    }

    /// The profile of a [`Self::code`]; `None` out of range.
    pub(crate) fn from_code(code: i32) -> Option<Self> {
        Some(match code {
            0 => Self::FollowGround,
            1 => Self::HeldGround,
            2 => Self::Bridge,
            3 => Self::Tunnel,
            _ => return None,
        })
    }
}

/// Solved road-tool geometry plus optional profile edits to an existing terminal edge.
#[derive(Clone, Debug)]
pub(crate) struct PreparedRoadInput {
    /// Physical geometry for the new edge that will be previewed or committed.
    pub(crate) points: Vec<Vector3>,
    /// Road class inferred from the input heights.
    pub(crate) class: EdgeClass,
    /// True when endpoint proximity to existing graph nodes is treated as an authored snap.
    pub(crate) endpoint_snap_enabled: bool,
    /// The road tool's tunnel intent (`ROAD-61`): the authored profile is kept on the tunnel
    /// lattice and the validation graph splits the stroke at its portals
    /// ([`super::tunnel`]). False for every stroke drawn without the toggle.
    pub(crate) tunnel: bool,
    /// The stroke was drawn with [`RoadProfile::Bridge`] (a draft's span, `ROAD-143`): its
    /// validation is the ground-transition rule over all its points, not the mid-point
    /// clearance an inferred bridge needs, since a merged gap or a wet margin may hold its middle
    /// under [`PREVIEW_CLEARANCE_M`]. False for every other stroke.
    pub(crate) explicit_bridge: bool,
    /// The least maximum grade a standard profile can keep under the stroke's pins and the
    /// source-delta limit, when that exceeds the hard maximum (`ROAD-68` open question 37):
    /// the stroke is refused as `road_too_steep`. `None` when the solve constructed the profile
    /// within the maximum.
    pub(crate) forced_grade: Option<f32>,
    /// The ends, start then end, that stand above the ground (`ROAD-99`): a bridge's ends the
    /// class inference found above their support, which join no road mid-span. A standard
    /// stroke has none; a tunnel stroke's approach ends follow from its bore.
    pub(crate) elevated_ends: [bool; 2],
    /// The structure span each end, start then end, is snapped onto (`ROAD-99` follow-up B1,
    /// [`super::bridge::snapped_structure_span`]), in the committed graph's edge ids: a bridge's
    /// span is split there and the end joins it at a junction on the deck; a tunnel's is refused
    /// (`tunnel_join`). `None` for an end at a node or on no structure's level.
    pub(crate) joined_spans: [Option<usize>; 2],
    /// The live nodes a plan joined the ends to, start then end (`ROAD-118` rounds JS3, JS5a,
    /// [`super::built_stroke`]): the built ends stand on them whatever the snap. The preparers
    /// leave `None`.
    pub(crate) joined_nodes: [Option<u32>; 2],
    /// The road ends a plan grows to the ends' corners, start then end (`ROAD-118` round JS5c,
    /// [`super::Growth`]): such an end stands where the stroke's line meets the road's, joins
    /// that road through its growth and nothing by the topology's end join. The preparers leave
    /// `None`.
    pub(crate) growths: [Option<super::Growth>; 2],
    /// The stroke's median (`ROAD-80`), which its edge carries and its corridor checks widen
    /// by. Preparation never reads it: the preparers leave it `None` and
    /// [`super::plan_road_edit`] and the road tool's checks set the tool's.
    pub(crate) median: Option<RoadMedian>,
    /// The stroke's kerbside parking (`PARK-05`), set like `median`.
    pub(crate) parking: crate::simulation::network::graph::RoadParking,
    /// The stroke's road-type attributes (`ROAD-101`: speed, sidewalks, zoning), which its edge
    /// and every piece a crossing splits it into carry. Set beside the median, never read by
    /// preparation; the preparers leave the default.
    pub(crate) attributes: RoadAttributes,
}

// A stroke's prepared points, its inferred class, the grade a refused standard solve was forced
// to, and which ends the class inference found above their support (a bridge's elevated ends).
type PreparedPoints = (Vec<Vector3>, EdgeClass, Option<f32>, [bool; 2]);

impl PreparedRoadInput {
    /// How the stroke meets the roads it reaches (`ROAD-99`): a standard stroke on the ground, a
    /// bridge as a structure joining roads mid-span at the ends its class inference found at
    /// its support, a tunnel stroke with its `bore` (knot indices) a structure between ground
    /// approaches.
    pub(crate) fn grade(&self, bore: Option<[usize; 2]>) -> StrokeGrade {
        match (bore, self.class) {
            (Some(bore), _) => StrokeGrade::tunnel(self.points.len(), bore),
            (None, EdgeClass::Bridge) => {
                StrokeGrade::bridge(self.elevated_ends.map(|elevated| !elevated))
            }
            (None, class) => StrokeGrade::of_class(class),
        }
        .joining_spans(self.joined_spans)
        .holding_ends(self.growths.map(|growth| growth.is_some()))
    }
}

#[derive(Clone, Copy)]
struct RoadVerticalProfileSample {
    x: f32,
    z: f32,
    target_y: f32,
    // The source terrain under the sample, which the source-delta limit measures from.
    ground_y: f32,
    y: f32,
    pinned: bool,
}

// The stroke solve's buffers, reused between solves so that a solve allocates only the polyline
// it returns once they have grown to its stroke (`ROAD-68-K16`): the solve runs on every
// preview pose.
#[derive(Default)]
struct StrokeScratch {
    alignment: Vec<Vector3>,
    samples: Vec<RoadVerticalProfileSample>,
    grade_limits: Vec<f32>,
    previous_y: Vec<f32>,
    grade: GradeScratch,
}

thread_local! {
    // One per thread: pool workers keep theirs between solves.
    static STROKE_SCRATCH: RefCell<StrokeScratch> = RefCell::default();
}

// Prepares road-tool input into the physical geometry used by preview and committed roads.
//
// Standard roads keep the authored XZ alignment, are densified against terrain samples, and
// receive a constrained smooth vertical profile. Bridge and tunnel strokes preserve authored
// heights after light XZ simplification when an authored endpoint is intentionally off terrain.
fn prepare_road_input_points(
    raw_points: &[Vector3],
    terrain: &TerrainSystem,
    profile: RoadProfile,
    seat_m: f32,
) -> PreparedPoints {
    prepare_road_input_points_with_support(
        raw_points,
        terrain,
        |_, _| None,
        [None; 2],
        profile,
        seat_m,
    )
}

// Prepares road-tool input while using visible carriageways as hard profile pins.
//
// This keeps snapped/intersection road connections continuous while open-terrain samples stay
// near source terrain. Only carriageways pin: a centreline joins the carriageway it meets and
// never climbs onto the raised sidewalk, curb or cap of a piece the edit itself rebuilds, so
// its profile does not depend on which roads were drawn first (`ROAD-68` open question 15).
// The carriageways of pieces the edit rebuilds do not pin at all (question 16, `StrokeSupport`).
fn prepare_road_input_points_to_visible_surface(
    raw_points: &[Vector3],
    terrain: &TerrainSystem,
    support: &mut StrokeSupport,
    profile: RoadProfile,
    seat_m: f32,
) -> PreparedPoints {
    let end_heights = [support.end_height(0), support.end_height(1)];
    prepare_road_input_points_with_support(
        raw_points,
        terrain,
        |x, z| support.height_at(x, z),
        end_heights,
        profile,
        seat_m,
    )
}

// Prepares road-tool input pinned to the visible surface and snaps its ends to existing nodes.
// A stroke from a road end joins it like any node, at the node's graph height: the road it
// extends keeps its own profile (`ROAD-68` open question 30), and the node's plane solve joins
// the two.
fn prepare_snapped_road_input_to_visible_surface(
    raw_points: &[Vector3],
    terrain: &TerrainSystem,
    graph: &RegionGraph,
    support: &mut StrokeSupport,
    profile: RoadProfile,
    seat_m: f32,
) -> PreparedRoadInput {
    let (mut points, mut class, forced_grade, mut elevated_ends) =
        prepare_road_input_points_to_visible_surface(raw_points, terrain, support, profile, seat_m);
    snap_road_endpoints_to_existing_nodes(&mut points, graph);
    let joined_spans = snap_road_endpoints_to_structure_spans(
        &mut points,
        raw_points,
        terrain,
        graph,
        support,
    );
    // Only the follow-ground profile infers the ramp: a held ground stroke is never a bridge,
    // also where it starts at a bridge's end 1 m up (`ROAD-143`).
    if profile == RoadProfile::FollowGround
        && class == EdgeClass::Standard
        && is_terminal_bridge_transition(&points, terrain, graph)
    {
        // The ramp's elevated end is the bridge terminal it joins; its other end is grounded.
        elevated_ends = [points[0], points[points.len() - 1]]
            .map(|end| source_terrain_clearance_m(end, terrain).abs() > PREVIEW_CLEARANCE_M);
        solve_structural_transition_profile(&mut points);
        class = EdgeClass::Bridge;
    }
    PreparedRoadInput {
        points,
        class,
        endpoint_snap_enabled: true,
        tunnel: false,
        explicit_bridge: profile == RoadProfile::Bridge,
        median: None,
        parking: crate::simulation::network::graph::RoadParking::NONE,
        attributes: RoadAttributes::DEFAULT,
        forced_grade: forced_grade.filter(|_| class == EdgeClass::Standard),
        elevated_ends,
        joined_spans,
        joined_nodes: [None; 2],
        growths: [None; 2],
    }
}

// The structure span each end of the raw stroke is snapped onto (`ROAD-99` follow-up B1): the
// level nearest the end's authored height between the span's graph profile and the ground
// under it (the support, else the terrain). A joined end takes the span's graph height, as an
// end at a node takes the node's (`snap_road_endpoints_to_existing_nodes`). Two span queries.
fn snap_road_endpoints_to_structure_spans(
    prepared_points: &mut [Vector3],
    raw_points: &[Vector3],
    terrain: &TerrainSystem,
    graph: &RegionGraph,
    support: &mut StrokeSupport,
) -> [Option<usize>; 2] {
    let (Some(&first), Some(&last)) = (raw_points.first(), raw_points.last()) else {
        return [None; 2];
    };
    if prepared_points.len() < 2 {
        return [None; 2];
    }
    let last_idx = prepared_points.len() - 1;
    let mut joined = [None; 2];
    for (end, (raw, idx)) in [(first, 0), (last, last_idx)].into_iter().enumerate() {
        if graph
            .find_node_within(prepared_points[idx], config::SNAP_TOLERANCE)
            .is_some()
        {
            continue;
        }
        let (ground_m, _) = road_profile_support_height(
            terrain,
            &mut |x, z| support.height_at(x, z),
            raw.x,
            raw.z,
        );
        if let Some((span, deck_m)) = super::bridge::snapped_structure_span(graph, raw, ground_m)
        {
            prepared_points[idx].y = deck_m;
            joined[end] = Some(span);
        }
    }
    joined
}

/// Prepares road-tool input with optional endpoint snapping to the existing road graph, pinned
/// to every visible carriageway: the first pass of [`super::plan_road_edit`], which the commit,
/// the preview and the editor's checks use (`ROAD-68` open question 16), with the stroke's
/// `profile` ([`RoadProfile`]): a tunnel keeps its authored profile on the tunnel lattice
/// (`ROAD-61`). A `level` road (a stroke with no car lane, or a gravel one, `ROAD-148`) lies on
/// the ground where it takes its height from the ground; a kerbed road lies [`ground_seat_m`]
/// below it (`TERRAIN-77`).
pub(crate) fn prepare_road_input_for_tool(
    raw_points: &[Vector3],
    terrain: &TerrainSystem,
    graph: &RegionGraph,
    roadbed: &RoadbedSystem,
    snap_to_existing_roads: bool,
    profile: RoadProfile,
    level: bool,
) -> PreparedRoadInput {
    let excluded = RebuiltPieces::default();
    prepare_road_input_excluding(
        raw_points,
        terrain,
        graph,
        roadbed,
        snap_to_existing_roads,
        (profile, level),
        &excluded,
    )
    .0
}

// As `prepare_road_input_for_tool`, reading no carriageway of the `excluded` pieces; also
// returns the pieces whose carriageway the preparation read. A tunnel stroke reads none.
pub(super) fn prepare_road_input_excluding(
    raw_points: &[Vector3],
    terrain: &TerrainSystem,
    graph: &RegionGraph,
    roadbed: &RoadbedSystem,
    snap_to_existing_roads: bool,
    (profile, level): (RoadProfile, bool),
    excluded: &RebuiltPieces,
) -> (PreparedRoadInput, Vec<PieceId>) {
    let seat_m = ground_seat_m(level);
    if profile == RoadProfile::Tunnel {
        let prepared =
            super::tunnel::prepare_tunnel_input(raw_points, graph, snap_to_existing_roads);
        return (prepared, Vec::new());
    }
    if snap_to_existing_roads {
        let mut support = StrokeSupport::new(roadbed, graph, excluded);
        let prepared = prepare_snapped_road_input_to_visible_surface(
            raw_points,
            terrain,
            graph,
            &mut support,
            profile,
            seat_m,
        );
        return (prepared, support.into_read());
    }

    let (points, class, forced_grade, elevated_ends) =
        prepare_road_input_points(raw_points, terrain, profile, seat_m);
    let prepared = PreparedRoadInput {
        points,
        class,
        endpoint_snap_enabled: false,
        tunnel: false,
        explicit_bridge: profile == RoadProfile::Bridge,
        median: None,
        parking: crate::simulation::network::graph::RoadParking::NONE,
        attributes: RoadAttributes::DEFAULT,
        forced_grade,
        elevated_ends,
        joined_spans: [None; 2],
        joined_nodes: [None; 2],
        growths: [None; 2],
    };
    (prepared, Vec::new())
}

// Snaps prepared road endpoints to existing graph nodes using the same tolerance as commit.
pub(super) fn snap_road_endpoints_to_existing_nodes(prepared_points: &mut [Vector3], graph: &RegionGraph) {
    if prepared_points.len() < 2 {
        return;
    }

    if let Some(start_id) = graph.find_node_within(prepared_points[0], config::SNAP_TOLERANCE) {
        prepared_points[0] = graph.node(start_id).pos;
    }

    let last_idx = prepared_points.len() - 1;
    if let Some(end_id) = graph.find_node_within(prepared_points[last_idx], config::SNAP_TOLERANCE)
    {
        prepared_points[last_idx] = graph.node(end_id).pos;
    }
}

// `end_heights` replace the support at the first and last point: the graph height of a node
// the stroke's end joins, when its pieces are excluded from the support. `seat_m`
// ([`ground_seat_m`]): how far below the ground the profile lies off every carriageway.
fn prepare_road_input_points_with_support(
    raw_points: &[Vector3],
    terrain: &TerrainSystem,
    visible_support_height_at: impl FnMut(f32, f32) -> Option<f32>,
    end_heights: [Option<f32>; 2],
    profile: RoadProfile,
    seat_m: f32,
) -> PreparedPoints {
    // Taken for the solve, not borrowed: a solve nested on this thread (a pool job stolen while
    // a support query waits) starts from empty buffers instead of failing a borrow.
    let mut scratch = STROKE_SCRATCH.take();
    let prepared = prepare_road_input_points_in(
        raw_points,
        terrain,
        visible_support_height_at,
        end_heights,
        profile,
        seat_m,
        &mut scratch,
    );
    STROKE_SCRATCH.set(scratch);
    prepared
}

fn prepare_road_input_points_in(
    raw_points: &[Vector3],
    terrain: &TerrainSystem,
    mut visible_support_height_at: impl FnMut(f32, f32) -> Option<f32>,
    end_heights: [Option<f32>; 2],
    profile: RoadProfile,
    seat_m: f32,
    scratch: &mut StrokeScratch,
) -> PreparedPoints {
    let StrokeScratch {
        alignment: simplified_points,
        samples,
        grade_limits,
        previous_y,
        grade,
    } = scratch;
    simplify_road_alignment_points(raw_points, simplified_points);
    if simplified_points.len() < 2 {
        return (simplified_points.clone(), EdgeClass::Standard, None, [false; 2]);
    }

    // Only the tunnel intent makes a tunnel (`ROAD-61` round R8f): an end below the ground is a
    // grounded road's, which the standard profile below cuts in or refuses. It still keeps a
    // stroke with one end above the ground and the other below it off the bridge.
    let mut elevated_ends = [false; 2];
    let mut endpoint_below_clearance = false;
    let last_idx = simplified_points.len() - 1;
    for (end, idx) in [0, last_idx].into_iter().enumerate() {
        let point = simplified_points[idx];
        let support_h = end_heights[end].unwrap_or_else(|| {
            road_profile_support_height(terrain, &mut visible_support_height_at, point.x, point.z)
                .0
        });
        let clearance_m = point.y - support_h;
        elevated_ends[end] = clearance_m > PREVIEW_CLEARANCE_M;
        if clearance_m < -PREVIEW_CLEARANCE_M {
            endpoint_below_clearance = true;
        }
    }

    // The class follows the profile (`ROAD-112` round H): an explicit bridge keeps its heights
    // whatever its ends' clearance, a held ground road is never a bridge, and only the
    // follow-ground profile infers one from its ends.
    let bridge = match profile {
        RoadProfile::Bridge => true,
        RoadProfile::FollowGround => elevated_ends.contains(&true) && !endpoint_below_clearance,
        RoadProfile::HeldGround | RoadProfile::Tunnel => false,
    };
    if bridge {
        return (simplified_points.clone(), EdgeClass::Bridge, None, elevated_ends);
    }

    build_standard_road_profile_samples(
        simplified_points,
        terrain,
        &mut visible_support_height_at,
        profile == RoadProfile::HeldGround,
        seat_m,
        samples,
    );
    // The two ends are pinned already; a joined node's graph height replaces their support.
    let last = samples.len().saturating_sub(1);
    for (end, idx) in [0, last].into_iter().enumerate() {
        if let (Some(height_m), Some(sample)) = (end_heights[end], samples.get_mut(idx)) {
            sample.target_y = height_m;
            sample.y = height_m;
        }
    }
    let forced_grade = solve_standard_road_profile(samples, grade_limits, previous_y, grade);
    let prepared_points = samples
        .iter()
        .map(|sample| Vector3::new(sample.x, sample.y, sample.z))
        .collect();

    (prepared_points, EdgeClass::Standard, forced_grade, [false; 2])
}

fn terminal_incident_surface_edge(
    graph: &RegionGraph,
    node_id: u32,
    required_class: EdgeClass,
) -> Option<usize> {
    let node_id = graph.get_valid_node(node_id);
    if node_id as usize >= graph.node_adjacency_count() {
        return None;
    }

    let mut active_edges = graph
        .node_adjacency(node_id)
        .iter()
        .copied()
        .filter(|&edge_idx| {
            edge_idx < graph.edge_count()
                && is_surface_edge(graph.edge(edge_idx))
                && graph
                    .edge(edge_idx)
                    .geometry
                    .len()
                    .max(graph.edge(edge_idx).physical_geometry.len())
                    >= 2
        });

    let edge_idx = active_edges.next()?;
    (active_edges.next().is_none() && graph.edge(edge_idx).class == required_class)
        .then_some(edge_idx)
}

fn is_terminal_bridge_transition(
    points: &[Vector3],
    terrain: &TerrainSystem,
    graph: &RegionGraph,
) -> bool {
    let (Some(&first), Some(&last)) = (points.first(), points.last()) else {
        return false;
    };
    if points.len() < 2 {
        return false;
    }

    let start_is_elevated_bridge_terminal = graph
        .find_node_within(first, config::SNAP_TOLERANCE)
        .filter(|&node_id| {
            terminal_incident_surface_edge(graph, node_id, EdgeClass::Bridge).is_some()
        })
        .is_some()
        && source_terrain_clearance_m(first, terrain) > PREVIEW_CLEARANCE_M;
    let end_is_elevated_bridge_terminal = graph
        .find_node_within(last, config::SNAP_TOLERANCE)
        .filter(|&node_id| {
            terminal_incident_surface_edge(graph, node_id, EdgeClass::Bridge).is_some()
        })
        .is_some()
        && source_terrain_clearance_m(last, terrain) > PREVIEW_CLEARANCE_M;
    let start_is_grounded = source_terrain_clearance_m(first, terrain).abs() <= PREVIEW_CLEARANCE_M;
    let end_is_grounded = source_terrain_clearance_m(last, terrain).abs() <= PREVIEW_CLEARANCE_M;

    (start_is_elevated_bridge_terminal && end_is_grounded)
        != (end_is_elevated_bridge_terminal && start_is_grounded)
}

fn source_terrain_clearance_m(point: Vector3, terrain: &TerrainSystem) -> f32 {
    point.y - terrain.sample_height_world(point.x, point.z)
}

fn solve_structural_transition_profile(points: &mut [Vector3]) {
    let Some(first) = points.first().copied() else {
        return;
    };
    let Some(last) = points.last().copied() else {
        return;
    };
    let total_length_m: f32 = points
        .windows(2)
        .map(|segment| xz_distance(segment[0], segment[1]))
        .sum();
    if total_length_m <= f32::EPSILON {
        return;
    }

    let mut station_m = 0.0;
    for index in 1..points.len() {
        station_m += xz_distance(points[index - 1], points[index]);
        let t = (station_m / total_length_m).clamp(0.0, 1.0);
        points[index].y = first.y + (last.y - first.y) * t;
    }
}

// Into `simplified_points`, which allocates only to grow.
pub(super) fn simplify_road_alignment_points(points: &[Vector3], simplified_points: &mut Vec<Vector3>) {
    simplified_points.clear();
    if !points.is_empty() {
        simplified_points.push(points[0]);
        for point in points.iter().skip(1) {
            if xz_distance(*point, *simplified_points.last().unwrap())
                > ROAD_POINT_SIMPLIFY_DISTANCE_M
            {
                simplified_points.push(*point);
            }
        }
        if simplified_points.len() > 1
            && simplified_points.last().unwrap() != points.last().unwrap()
        {
            simplified_points.pop();
            simplified_points.push(*points.last().unwrap());
        }
    }
}

// Into `samples`, which allocates only to grow. With `held` (`RoadProfile::HeldGround`) a sample
// off every carriageway targets the alignment's own height, linear along its segment, in place
// of the ground less `seat_m`.
fn build_standard_road_profile_samples(
    alignment_points: &[Vector3],
    terrain: &TerrainSystem,
    visible_support_height_at: &mut impl FnMut(f32, f32) -> Option<f32>,
    held: bool,
    seat_m: f32,
    samples: &mut Vec<RoadVerticalProfileSample>,
) {
    samples.clear();
    for segment in alignment_points.windows(2) {
        let a = segment[0];
        let b = segment[1];
        let len_xz = xz_distance(a, b);
        if len_xz <= f32::EPSILON {
            continue;
        }
        if samples.is_empty() {
            push_standard_road_profile_sample(
                samples,
                terrain,
                visible_support_height_at,
                (a.x, a.z),
                held.then_some(a.y),
                seat_m,
            );
        }
        let segment_count = (len_xz / ROAD_PROFILE_SAMPLE_STEP_M).ceil().max(1.0) as usize;
        for step in 1..=segment_count {
            let t = step as f32 / segment_count as f32;
            push_standard_road_profile_sample(
                samples,
                terrain,
                visible_support_height_at,
                (a.x + (b.x - a.x) * t, a.z + (b.z - a.z) * t),
                held.then_some(a.y + (b.y - a.y) * t),
                seat_m,
            );
        }
    }

    if let Some(first) = samples.first_mut() {
        first.pinned = true;
    }
    if let Some(last) = samples.last_mut() {
        last.pinned = true;
    }
}

// `held_m`: the held ground profile's target off the carriageways. Off them a follow-ground
// sample targets the ground less `seat_m` (`TERRAIN-77`: a car road's kerb line at the ground);
// on one it pins to the carriageway, and the support itself (the class inference's and the
// structure snap's) stays the visible surface.
fn push_standard_road_profile_sample(
    samples: &mut Vec<RoadVerticalProfileSample>,
    terrain: &TerrainSystem,
    visible_support_height_at: &mut impl FnMut(f32, f32) -> Option<f32>,
    (x, z): (f32, f32),
    held_m: Option<f32>,
    seat_m: f32,
) {
    let (support_m, visible_support_found) =
        road_profile_support_height(terrain, visible_support_height_at, x, z);
    let target_y = match held_m {
        _ if visible_support_found => support_m,
        Some(held_m) => held_m,
        None => support_m - seat_m,
    };
    samples.push(RoadVerticalProfileSample {
        x,
        z,
        target_y,
        ground_y: source_ground_m(terrain, x, z),
        y: target_y,
        pinned: visible_support_found,
    });
}

fn road_profile_support_height(
    terrain: &TerrainSystem,
    visible_support_height_at: &mut impl FnMut(f32, f32) -> Option<f32>,
    x: f32,
    z: f32,
) -> (f32, bool) {
    if let Some(support_h) = visible_support_height_at(x, z) {
        return (support_h, true);
    }
    (
        terrain.sample_height_world(x, z),
        false,
    )
}

// Solves a standard road's heights through its samples and returns the least maximum grade its
// constraints force, when that exceeds the hard maximum. The pinned samples (the ends and the
// carriageways the stroke meets) and the source-delta limit bound where the profile may lie; when
// a profile within 33% (else within the 1:3 maximum) exists there, the solve constructs one: the
// smoothing solve below, then the nearest heights inside those bounds (`ROAD-68` open question
// 37). The other arguments are working buffers; O(samples), no allocation beyond their growing.
fn solve_standard_road_profile(
    samples: &mut [RoadVerticalProfileSample],
    grade_limits: &mut Vec<f32>,
    previous_y: &mut Vec<f32>,
    scratch: &mut GradeScratch,
) -> Option<f32> {
    let GradeScratch {
        runs,
        sources,
        bounds,
        envelope,
        heights,
        backward,
    } = scratch;
    runs.clear();
    runs.extend(
        samples
            .windows(2)
            .map(|span| profile_sample_run_m(span[0], span[1])),
    );
    // A pinned sample at its target, any other within the source-delta limit of the ground.
    sources.clear();
    sources.extend(samples.iter().map(|sample| SourcePoint {
        ground_m: sample.ground_y,
        held_m: sample.pinned.then_some(sample.target_y),
    }));
    source_bounds(sources, runs, bounds);
    // Built within 33% where the constraints allow it, else within the 1:3 maximum.
    let Some(max_grade) = maximum_envelope(bounds, runs, envelope) else {
        let forced_grade = least_grade(bounds, runs);
        solve_smooth_road_profile(samples, ROAD_GRADE_MAX, grade_limits, previous_y);
        return Some(forced_grade);
    };
    solve_smooth_road_profile(samples, max_grade, grade_limits, previous_y);
    heights.clear();
    heights.extend(samples.iter().map(|sample| sample.y));
    construct_within_grade(heights, envelope, runs, max_grade, backward);
    for (sample, &height) in samples.iter_mut().zip(&*heights) {
        sample.y = height;
    }
    None
}

fn solve_smooth_road_profile(
    samples: &mut [RoadVerticalProfileSample],
    max_grade: f32,
    grade_limits: &mut Vec<f32>,
    previous_y: &mut Vec<f32>,
) {
    if samples.len() <= 2 {
        return;
    }

    // The design grade is a target, not a hard gameplay rejection limit. Preserve
    // a feasible source-supported envelope at EACH interval: equal-height pins can
    // still surround a hill or valley that a uniform design-grade clamp would erase.
    // Local bounds also avoid lending one steep section's allowance to the entire
    // road. Each span relaxes only up to `max_grade`, so steeper ground is cut or
    // filled. Compute once in O(P); the fixed-pass smoothing/curvature solve stays O(P).
    grade_limits.clear();
    grade_limits.extend(samples.windows(2).map(|span| {
        ((span[1].target_y - span[0].target_y).abs() / profile_sample_run_m(span[0], span[1]))
            .clamp(ROAD_PROFILE_MAX_GRADE, max_grade)
    }));
    previous_y.clear();
    previous_y.resize(samples.len(), 0.0);
    for _ in 0..ROAD_PROFILE_SOLVER_ITERS {
        for (dst, sample) in previous_y.iter_mut().zip(samples.iter()) {
            *dst = sample.y;
        }

        for index in 1..samples.len() - 1 {
            if samples[index].pinned {
                continue;
            }
            let neighbor_y = 0.5 * (previous_y[index - 1] + previous_y[index + 1]);
            let smooth_delta = neighbor_y - previous_y[index];
            let terrain_delta = samples[index].target_y - previous_y[index];
            samples[index].y = previous_y[index]
                + smooth_delta * ROAD_PROFILE_SMOOTH_WEIGHT
                + terrain_delta * ROAD_PROFILE_TERRAIN_WEIGHT;
        }
        restore_road_profile_pins(samples);
        enforce_road_profile_grade(samples, grade_limits);
        restore_road_profile_pins(samples);
        enforce_road_profile_curvature(samples);
        restore_road_profile_pins(samples);
        enforce_road_profile_grade(samples, grade_limits);
        restore_road_profile_pins(samples);
    }
}

fn restore_road_profile_pins(samples: &mut [RoadVerticalProfileSample]) {
    for sample in samples {
        if sample.pinned {
            sample.y = sample.target_y;
        }
    }
}

fn enforce_road_profile_grade(samples: &mut [RoadVerticalProfileSample], grade_limits: &[f32]) {
    if samples.len() < 2 {
        return;
    }

    for index in 1..samples.len() {
        if samples[index].pinned {
            continue;
        }
        let run_m = profile_sample_run_m(samples[index - 1], samples[index]);
        let max_delta = grade_limits[index - 1] * run_m;
        samples[index].y = samples[index].y.clamp(
            samples[index - 1].y - max_delta,
            samples[index - 1].y + max_delta,
        );
    }

    for index in (0..samples.len() - 1).rev() {
        if samples[index].pinned {
            continue;
        }
        let run_m = profile_sample_run_m(samples[index], samples[index + 1]);
        let max_delta = grade_limits[index] * run_m;
        samples[index].y = samples[index].y.clamp(
            samples[index + 1].y - max_delta,
            samples[index + 1].y + max_delta,
        );
    }
}

fn enforce_road_profile_curvature(samples: &mut [RoadVerticalProfileSample]) {
    if samples.len() < 3 {
        return;
    }

    for index in 1..samples.len() - 1 {
        if samples[index].pinned {
            continue;
        }

        let prev_run_m = profile_sample_run_m(samples[index - 1], samples[index]);
        let next_run_m = profile_sample_run_m(samples[index], samples[index + 1]);
        let max_grade_change =
            ROAD_PROFILE_MAX_GRADE_CHANGE_PER_M * ((prev_run_m + next_run_m) * 0.5);
        let weighted_neighbors =
            samples[index - 1].y / prev_run_m + samples[index + 1].y / next_run_m;
        let weight = 1.0 / prev_run_m + 1.0 / next_run_m;
        let min_y = (weighted_neighbors - max_grade_change) / weight;
        let max_y = (weighted_neighbors + max_grade_change) / weight;
        samples[index].y = samples[index].y.clamp(min_y, max_y);
    }
}

fn profile_sample_run_m(a: RoadVerticalProfileSample, b: RoadVerticalProfileSample) -> f32 {
    ((b.x - a.x).hypot(b.z - a.z)).max(f32::EPSILON)
}

pub(super) fn xz_distance(a: Vector3, b: Vector3) -> f32 {
    (b.x - a.x).hypot(b.z - a.z)
}

// Road and footpath edges carry a visible roadbed; other transit edges do not.
pub(super) fn is_surface_edge(edge: &Edge) -> bool {
    !edge.deleted && matches!(edge.primary_type, TransitType::Road | TransitType::Foot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feasible_endpoints_do_not_flatten_an_interior_hill_or_valley() {
        // Equal endpoint heights satisfy the design grade, but say nothing about
        // the relief between them. This broad curve is already curvature-feasible.
        for sign in [-1.0, 1.0] {
            let mut samples: Vec<_> = (-10_i32..=10)
                .map(|i| {
                    let x = i as f32 * 6.0;
                    // Up to 30% at the ends, within the 1:3 maximum (`ROAD-68` question 37).
                    let y = sign * 0.0025 * x * x;
                    RoadVerticalProfileSample {
                        x,
                        z: 0.0,
                        target_y: y,
                        ground_y: y,
                        y,
                        pinned: i.abs() == 10,
                    }
                })
                .collect();
            let mut scratch = StrokeScratch::default();
            solve_standard_road_profile(
                &mut samples,
                &mut scratch.grade_limits,
                &mut scratch.previous_y,
                &mut scratch.grade,
            );
            for sample in &samples {
                assert!(
                    (sample.y - sample.target_y).abs() < 0.2,
                    "interior relief lost at {}: {} vs {}",
                    sample.x,
                    sample.y,
                    sample.target_y
                );
                if sample.pinned {
                    assert_eq!(sample.y, sample.target_y);
                }
            }
        }
    }
}
