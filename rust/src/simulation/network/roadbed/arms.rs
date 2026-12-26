// SPDX-License-Identifier: GPL-3.0-or-later

//! Node arms from the graph (`ROAD-68-C`): one [`ArmInput`] per live incident edge end, oriented
//! away from the node, the rule that decides which nodes get a layout, and the D8 rule that
//! decides which arms cross ([`pass_through_crossings`] for nodes without one).
//!
//! An arm's knots are its edge's control polyline points in world XZ, walked away from the node,
//! with exact duplicates dropped: authored geometry only, so the layout, and the clips it sets,
//! never read the knots the profile solve inserts into the physical profile (`ROAD-68`
//! invariant 6). Stations are horizontal metres from the node. Heights and span stations come
//! from the physical profile, the roadbed centreline spans section, which follows the same
//! alignment with extra knots on its segments. Each knot's lateral
//! axis is the span frame's: the centred secant at interior knots and the segment direction at
//! the two ends, rotated a quarter turn to the left of the outward direction. Bands come from the
//! edge's [`RoadProfile`]: for an arm leaving from its edge's start, the layout's left is the
//! profile's positive lateral side; at the edge's end both the axis and the sides swap.
//!
//! An arm may use its edge up to what the far end needs (`ROAD-118` round JS1,
//! [`arm_max_station_m`]): a road end needs only its cap's `MIN_MOUTH_STATION_M`, a structure
//! joint its reserve (`ROAD-145`, [`joint_reserve_m`]), any other node half the edge. A layout so
//! reads one node beyond its own: what each arm's far end is ([`far_end_reserve_m`]), which edits
//! that make or unmake a road end or a structure joint bring into their affected set
//! ([`road_end_neighbours`], [`nodes_beyond_joints`]).
//!
//! Collection is `O(degree * arm points)`. [`NodeArms::collect`] and [`NodeArms::layout`]
//! allocate the returned buffers; collecting and laying out again in reused arms, layout and
//! `ArmsScratch` (`NodeArms::collect_into`, `NodeArms::layout_into`) allocates nothing once
//! they have grown to the node (`ROAD-68-K18`).

use super::layout::{
    ArmBand, ArmInput, ArmKey, ArmKnot, ArmSide, CROSSWALK_DEPTH_M, EdgeEnd, JunctionLayout,
    LayoutError, LayoutScratch, MIN_MOUTH_STATION_M,
};
use super::mesh::{SpanEnd, StripKind};
use super::profile::{Level, MedianEdges, PocketNarrowing, ProfileBand, RoadProfile};
use super::span::{
    NOSE_CLEARANCE_M, PASS_THROUGH_DOT_THRESHOLD, edge_points, incident_direction, is_surface_edge,
};
use super::{BandKind, RoadVec2};
use crate::simulation::network::graph::{Edge, RegionGraph, RoadParking, SidewalkSides};
use crate::simulation::network::turning_circles::mouth_reserve_m;
use crate::simulation::network::types::{EdgeClass, NodeType, TransitFlags, TransitType};
use godot::prelude::Vector3;
use std::ops::Range;

/// Where a mouth lies on its edge's centreline points: between `points[lo]` and `points[hi]`
/// (`lo < hi`) at fraction `t` from `lo`, so span stations can be measured the span's way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CentrelinePosition {
    pub(super) lo: usize,
    pub(super) hi: usize,
    pub(super) t: f64,
}

// One arm's slices of the shared buffers.
#[derive(Clone, Debug)]
struct ArmRecord {
    key: ArmKey,
    knots: Range<usize>,
    centreline: Range<usize>,
    // Left, then right: the side's bands and its core band count.
    sides: [(Range<usize>, usize); 2],
    max_station_m: f64,
    crossable: bool,
    // The level of the sidewalk ring an attached footpath joins (D5, `ring_level`); `None` for
    // every other arm.
    attached: Option<Level>,
    // A bridge or tunnel: at a grounded node its mouth is a structure mouth (`TERRAIN-07-C`).
    structure: bool,
    // A bridge: its span hangs the abutment face below that mouth (`TERRAIN-07-C` round 4).
    bridge: bool,
    // The surface radius of the turning circle this road's end carries (`ROAD-149`).
    turning_circle_m: Option<f64>,
}

/// The arms of one node, owning the knot and band buffers their [`ArmInput`]s borrow.
#[derive(Clone, Debug, Default)]
pub(crate) struct NodeArms {
    /// Node id.
    pub(super) node: u32,
    /// Node position in world XZ; every arm's first knot.
    pub(super) position: RoadVec2,
    arms: Vec<ArmRecord>,
    knots: Vec<ArmKnot>,
    // Per arm, its edge's physical centreline walked away from the node: horizontal station,
    // index into the edge's centreline points, and height.
    centreline: Vec<(f64, usize, f64)>,
    bands: Vec<ArmBand>,
    // A bend's default crossing that its layout cannot hold, on arm `.0` (input order): it moves
    // to arm `.1`, or with `None` (the other arm's crossing is authored, `ROAD-74`) is dropped
    // (`ROAD-68` open question 13).
    crossing_fallback: Option<(usize, Option<usize>)>,
    // Whether a standard edge meets the node. Where only bridges and tunnels meet, the piece is
    // part of the structure and stands off the terrain (`TERRAIN-07-C`).
    grounded: bool,
    // Whether only tunnels meet the node: the piece lies under the ground with them.
    buried: bool,
}

// The buffers arms are collected and laid out in, reused between nodes (`ROAD-68-K18`).
#[derive(Default)]
pub(super) struct ArmsScratch {
    // The node's live surface edge ends, sorted by key, with their directions away from it.
    incidents: Vec<(ArmKey, RoadVec2)>,
    // The road arms' input indices and incidents.
    roads: Vec<usize>,
    road_incidents: Vec<(ArmKey, RoadVec2)>,
    // Empty between layouts: kept only for its allocation (`recycle`).
    inputs: Vec<ArmInput<'static>>,
    layout: LayoutScratch,
}

impl NodeArms {
    /// Arms of `node`, or `None` when the node has no layout in this gate: merged into another
    /// node, no surface arm, a pass-through pair (its spans share one bisected section), or a
    /// bridge or tunnel terminal. At a node with a road arm, footpath arms are attached (D5):
    /// they bound no sector and join the sidewalk ring; where only footpaths meet, they are
    /// ordinary arms. The crossing rule counts road arms only.
    pub(crate) fn collect(graph: &RegionGraph, node: u32) -> Option<Self> {
        let mut arms = Self::default();
        arms.collect_into(graph, node, &mut ArmsScratch::default())
            .then_some(arms)
    }

    /// The one arm `key` of `node` (its valid node), with the knots, laterals and centreline
    /// [`Self::collect`] gives it, whatever the node's other arms: an arm's knots depend on its
    /// own edge and the node's position only. `None` for an edge without two distinct points.
    /// `O(edge points)`.
    pub(super) fn single(graph: &RegionGraph, node: u32, key: ArmKey) -> Option<Self> {
        let pos = graph.node(graph.get_valid_node(node)).pos;
        let mut arms = Self {
            node,
            position: RoadVec2::new(f64::from(pos.x), f64::from(pos.z)),
            ..Self::default()
        };
        arms.push_arm(graph, key, false, None);
        (arms.knots.len() >= 2 && arms.centreline.len() >= 2).then_some(arms)
    }

    // `collect` in place: refills these arms with `node`'s, in their own vectors and `scratch`'s
    // incident lists, and returns false where `collect` returns `None` (the arms are then stale).
    pub(super) fn collect_into(
        &mut self,
        graph: &RegionGraph,
        node: u32,
        scratch: &mut ArmsScratch,
    ) -> bool {
        let ArmsScratch {
            incidents,
            roads,
            road_incidents,
            ..
        } = scratch;
        if !node_incidents_into(graph, node, incidents) {
            return false;
        }
        if incidents.is_empty()
            || passes_through(graph, incidents)
            || ends_a_structure(graph, incidents)
        {
            return false;
        }
        let pos = graph.node(node).pos;
        // Input indices of the road arms, which alone cross and, at a road node, bound sectors.
        roads.clear();
        roads.extend((0..incidents.len()).filter(|&index| is_road(graph, incidents[index].0)));
        road_incidents.clear();
        road_incidents.extend(roads.iter().map(|&index| incidents[index]));
        let degree_two = match road_incidents[..] {
            [a, b] => Some(degree_two_crossings(graph, node, [a, b], false)),
            _ => None,
        };
        self.node = node;
        self.position = RoadVec2::new(f64::from(pos.x), f64::from(pos.z));
        self.arms.clear();
        self.arms.reserve(incidents.len());
        self.knots.clear();
        self.centreline.clear();
        self.bands.clear();
        self.crossing_fallback = degree_two
            .as_ref()
            .and_then(|crossings| crossings.fallback)
            .map(|(from, to)| (roads[from], to.map(|road| roads[road])));
        self.grounded = incidents
            .iter()
            .any(|(key, _)| graph.edge(key.edge).class == EdgeClass::Standard);
        self.buried = incidents
            .iter()
            .all(|(key, _)| graph.edge(key.edge).class == EdgeClass::Tunnel);
        for (index, &(key, direction)) in incidents.iter().enumerate() {
            let road = roads.iter().position(|&input| input == index);
            let crossable = road.is_some_and(|road| match &degree_two {
                Some(crossings) => crossings.crosses[road],
                None => junction_arm_crosses(graph, node, road_incidents, road),
            });
            let attached = (road.is_none() && !roads.is_empty()).then(|| {
                let sides = road_incidents
                    .iter()
                    .map(|&(road, along)| (along, graph.edge(road.edge).roadside_level()));
                ring_level(sides, direction)
            });
            self.push_arm(graph, key, crossable, attached);
        }
        // A turning circle closes a road's end: beside a second arm the node has none.
        if let [arm] = &mut self.arms[..]
            && let Some(radius_m) = graph.node(node).turning_circle
        {
            let radius_m = f64::from(radius_m);
            let reserve_m = mouth_reserve_m(graph.edge(arm.key.edge), radius_m);
            arm.turning_circle_m = Some(radius_m);
            arm.max_station_m = arm.max_station_m.min(reserve_m);
        }
        true
    }

    fn push_arm(
        &mut self,
        graph: &RegionGraph,
        key: ArmKey,
        crossable: bool,
        attached: Option<Level>,
    ) {
        let edge = graph.edge(key.edge);
        let knots_start = self.knots.len();
        let mut station_m = 0.0;
        for (_, point) in walk_away(&edge.geometry, key.end) {
            let mut position = RoadVec2::new(f64::from(point.x), f64::from(point.z));
            if self.knots.len() == knots_start {
                position = self.position;
            } else {
                let previous = self.knots[self.knots.len() - 1].position;
                if position == previous {
                    continue;
                }
                station_m += position.distance(previous);
            }
            self.knots.push(ArmKnot {
                position,
                lateral: RoadVec2::ZERO,
                station_m,
            });
        }
        let centreline_start = self.centreline.len();
        let mut centreline_m = 0.0;
        let mut previous = None;
        for (index, point) in walk_away(edge_points(edge), key.end) {
            let position = RoadVec2::new(f64::from(point.x), f64::from(point.z));
            if let Some(previous) = previous {
                centreline_m += position.distance(previous);
            }
            previous = Some(position);
            self.centreline
                .push((centreline_m, index, f64::from(point.y)));
        }
        let knots = knots_start..self.knots.len();
        set_span_frame_laterals(&mut self.knots[knots.clone()]);
        let sides = self.push_bands(edge, key.end);
        self.arms.push(ArmRecord {
            key,
            knots,
            centreline: centreline_start..self.centreline.len(),
            sides,
            max_station_m: arm_max_station_m(station_m, far_end_reserve_m(graph, key)),
            crossable,
            attached,
            structure: edge.class != EdgeClass::Standard,
            bridge: edge.class == EdgeClass::Bridge,
            turning_circle_m: None,
        });
    }

    // The profile split at the centreline into two sides listed outward. A band across the
    // centreline (a footpath) belongs to both.
    fn push_bands(&mut self, edge: &Edge, end: EdgeEnd) -> [(Range<usize>, usize); 2] {
        let profile = RoadProfile::for_edge(edge);
        let bands = profile.bands();
        let arm_band = |band: &ProfileBand, outer_m: f32| ArmBand {
            kind: band.kind,
            level: band.level,
            outer_m: f64::from(outer_m),
        };
        let positive = self.bands.len();
        let outward = bands.iter().filter(|band| band.end_m > 0.0);
        self.bands
            .extend(outward.map(|band| arm_band(band, band.end_m)));
        let negative = self.bands.len();
        let outward = bands.iter().rev().filter(|band| band.start_m < 0.0);
        self.bands
            .extend(outward.map(|band| arm_band(band, -band.start_m)));
        let side = |range: Range<usize>| {
            let listed = self.bands[range.clone()].iter();
            let core = listed.take_while(|band| band.kind == BandKind::Carriageway);
            (range, core.count().max(1))
        };
        let (positive, negative) = (side(positive..negative), side(negative..self.bands.len()));
        match end {
            EdgeEnd::Start => [positive, negative],
            EdgeEnd::End => [negative, positive],
        }
    }

    /// Whether the node's piece stands on the terrain: a standard edge meets the node. Where only
    /// bridges and tunnels meet, the piece is part of the structure: no skirts, no terrain seams,
    /// no coverage (`TERRAIN-07-C`).
    pub(super) fn grounded(&self) -> bool {
        self.grounded
    }

    /// Whether only tunnels meet the node, so its piece is buried with them (`ROAD-61`).
    pub(super) fn buried(&self) -> bool {
        self.buried
    }

    /// Number of arms.
    pub(super) fn len(&self) -> usize {
        self.arms.len()
    }

    /// Key of arm `index`, in ascending key order.
    pub(super) fn key(&self, index: usize) -> ArmKey {
        self.arms[index].key
    }

    /// Layout input of arm `index`.
    pub(super) fn input(&self, index: usize) -> ArmInput<'_> {
        let arm = &self.arms[index];
        let [left, right] = arm.sides.clone().map(|(bands, core_bands)| ArmSide {
            bands: &self.bands[bands],
            core_bands,
        });
        ArmInput {
            key: arm.key,
            knots: &self.knots[arm.knots.clone()],
            left,
            right,
            max_station_m: arm.max_station_m,
            crossable: arm.crossable,
            attached: arm.attached.is_some(),
            turning_circle_m: arm.turning_circle_m,
        }
    }

    /// Whether arm `index` is a bridge or tunnel: at a grounded node its mouth row closes the
    /// grounded chains with a wall run (`TERRAIN-07-C`, `docs/terrain.md` T22 3 (a)).
    pub(super) fn is_structure(&self, index: usize) -> bool {
        self.arms[index].structure
    }

    /// Whether arm `index` is a bridge, whose span hangs the abutment face below its mouth row
    /// where a grounded piece shares it ([`super::PieceMesh::for_each_abutment_triangle`]).
    pub(super) fn is_bridge(&self, index: usize) -> bool {
        self.arms[index].bridge
    }

    /// Whether arm `index` is a footpath attached to a road node's sidewalk ring (D5), whose
    /// node-piece ribbon and mouth stand at the ring's level.
    pub(super) fn is_attached(&self, index: usize) -> bool {
        self.arms[index].attached.is_some()
    }

    /// The level arm `index`'s band of `level` stands at in the node: an attached footpath at
    /// its sidewalk ring's ([`ring_level`], D5), any other band at its own.
    pub(super) fn level_at_node(&self, index: usize, level: Level) -> Level {
        self.arms[index].attached.unwrap_or(level)
    }

    /// Lays the node out; arm `i` of the input is arm `i` here. A bend's default crossing that
    /// does not fit on its legacy-ordered arm, so that arm is too short or its corner does not
    /// fit (the two errors whose budgets the crossing's depth enters), moves to the other arm,
    /// as the pass-through rule does, or is dropped when the other arm's crossing is authored
    /// (`ROAD-74`); the arms then say so too ([`Self::input`]). Any other error, or the same
    /// after the move, fails the node with the first arm's error (D8, `ROAD-68` open question
    /// 13). Node pieces, clips and lanes all lay out through here.
    pub(crate) fn layout(&mut self) -> Result<JunctionLayout, LayoutError> {
        let mut layout = JunctionLayout::empty();
        self.layout_into(&mut layout, &mut ArmsScratch::default())?;
        Ok(layout)
    }

    // `layout` in place, into `layout` and `scratch`'s buffers; on failure `layout` holds a
    // partial layout.
    pub(super) fn layout_into(
        &mut self,
        layout: &mut JunctionLayout,
        scratch: &mut ArmsScratch,
    ) -> Result<(), LayoutError> {
        let error = match self.build_layout(layout, scratch) {
            Ok(()) => return Ok(()),
            Err(error) => error,
        };
        let Some((from, to)) = self.crossing_fallback else {
            return Err(error);
        };
        let first = self.arms[from].key;
        if !matches!(error, LayoutError::ArmTooShort { arm } | LayoutError::CornerDoesNotFit { arm }
            if arm == first)
        {
            return Err(error);
        }
        self.move_default_crossing(from, to, false);
        let built = self.build_layout(layout, scratch);
        if built.is_err() {
            self.move_default_crossing(from, to, true);
        }
        built.map_err(|_| error)
    }

    // Puts a bend's default crossing back on arm `from` (`back`), or off it onto `to` (dropped
    // with `None`); the fallback stays only while the crossing is on `from`.
    fn move_default_crossing(&mut self, from: usize, to: Option<usize>, back: bool) {
        self.arms[from].crossable = back;
        if let Some(to) = to {
            self.arms[to].crossable = !back;
        }
        self.crossing_fallback = back.then_some((from, to));
    }

    fn build_layout(
        &self,
        layout: &mut JunctionLayout,
        scratch: &mut ArmsScratch,
    ) -> Result<(), LayoutError> {
        let mut inputs = recycle(std::mem::take(&mut scratch.inputs));
        inputs.extend((0..self.len()).map(|index| self.input(index)));
        let built = layout.rebuild(self.position, &inputs, &mut scratch.layout);
        scratch.inputs = recycle(inputs);
        built
    }

    /// Where horizontal station `station_m` of arm `index` lies on its edge's centreline points
    /// (the physical profile), and the finalized centreline height there: the first segment that
    /// reaches the station, interpolated linearly.
    pub(super) fn centreline_at(&self, index: usize, station_m: f64) -> (CentrelinePosition, f64) {
        let points = &self.centreline[self.arms[index].centreline.clone()];
        let segment = points[1..]
            .partition_point(|&(station, _, _)| station < station_m)
            .min(points.len() - 2);
        let ((from_m, from, from_y), (to_m, to, to_y)) = (points[segment], points[segment + 1]);
        let t = if to_m > from_m {
            (station_m - from_m) / (to_m - from_m)
        } else {
            0.0
        };
        let height_m = from_y * (1.0 - t) + to_y * t;
        let (lo, hi, t) = if from < to {
            (from, to, t)
        } else {
            (to, from, 1.0 - t)
        };
        (CentrelinePosition { lo, hi, t }, height_m)
    }

    /// Height of the node's own centreline point.
    pub(super) fn node_height_m(&self, index: usize) -> f64 {
        self.centreline[self.arms[index].centreline.start].2
    }
}

// `inputs` emptied, on the same allocation, for arms of another lifetime: collecting a vector's
// own `IntoIter` reuses its allocation when the item layouts match (std's in-place collection),
// and these items differ only in lifetime. `filter` cannot change the item's lifetime.
#[allow(clippy::unnecessary_filter_map)]
fn recycle<'a>(inputs: Vec<ArmInput<'_>>) -> Vec<ArmInput<'a>> {
    inputs.into_iter().filter_map(|_| None).collect()
}

// An edge's points walked away from the node at `end`, with their indices.
fn walk_away(points: &[Vector3], end: EdgeEnd) -> impl Iterator<Item = (usize, Vector3)> + '_ {
    let last = points.len().saturating_sub(1);
    (0..points.len()).map(move |walked| {
        let index = match end {
            EdgeEnd::Start => walked,
            EdgeEnd::End => last - walked,
        };
        (index, points[index])
    })
}

// Span-frame laterals: left of the centred secant at interior knots, of the first and last
// segment at the ends.
fn set_span_frame_laterals(knots: &mut [ArmKnot]) {
    let count = knots.len();
    if count < 2 {
        return;
    }
    for index in 0..count {
        let (from, to) = (index.saturating_sub(1), (index + 1).min(count - 1));
        let along = knots[to].position - knots[from].position;
        // Divide rather than multiply by the reciprocal: an axis-aligned arm keeps an exact axis
        // (`249 * (1 / 249)` rounds below one), so its runs stay on the span's grid lines.
        let length = along.length();
        knots[index].lateral = if length > 0.0 {
            (along / length).perp()
        } else {
            RoadVec2::ZERO
        };
    }
}

// The live surface edge ends at `node`, sorted by key, each with its direction away from the
// node; `None` for a node merged into another.
fn node_incidents(graph: &RegionGraph, node: u32) -> Option<Vec<(ArmKey, RoadVec2)>> {
    let mut incidents = Vec::with_capacity(4);
    node_incidents_into(graph, node, &mut incidents).then_some(incidents)
}

// `node_incidents` into `incidents`; false for a node merged into another.
fn node_incidents_into(
    graph: &RegionGraph,
    node: u32,
    incidents: &mut Vec<(ArmKey, RoadVec2)>,
) -> bool {
    if graph.get_valid_node(node) != node || node as usize >= graph.node_adjacency_count() {
        return false;
    }
    incidents.clear();
    for &edge_idx in graph.node_adjacency(node) {
        let Some(edge) = graph
            .get_edge(edge_idx)
            .filter(|edge| is_surface_edge(edge))
        else {
            continue;
        };
        let end = if graph.get_valid_node(edge.start_node) == node {
            EdgeEnd::Start
        } else if graph.get_valid_node(edge.end_node) == node {
            EdgeEnd::End
        } else {
            continue;
        };
        if let Some(direction) = incident_direction(edge, end) {
            incidents.push((
                ArmKey {
                    edge: edge_idx,
                    end,
                },
                direction,
            ));
        }
    }
    incidents.sort_by_key(|(key, _)| *key);
    incidents.dedup_by_key(|(key, _)| *key);
    true
}

/// The level of a road node's sidewalk ring where a footpath attached to it runs out along
/// `direction` (D5): raised where either of the two road arms its sector lies between is kerbed,
/// as the sector's own bands stand (`layout::sector_level`), and level between two gravel arms
/// (`ROAD-148`). `roads`: each road arm's direction and roadside level. The node pieces and the
/// profile solve's pins both take it. `O(roads)`, allocation-free.
pub(crate) fn ring_level(
    roads: impl Iterator<Item = (RoadVec2, Level)>,
    direction: RoadVec2,
) -> Level {
    let angle = |d: RoadVec2| d.y.atan2(d.x);
    // The arms just clockwise and just counter-clockwise of the footpath, by the angle from each
    // to it.
    let (mut before, mut after) = ((f64::INFINITY, Level::Raised), (-1.0, Level::Raised));
    for (along, level) in roads {
        let into = (angle(direction) - angle(along)).rem_euclid(std::f64::consts::TAU);
        if into < before.0 {
            before = (into, level);
        }
        if into > after.0 {
            after = (into, level);
        }
    }
    if before.1 == Level::Ground && after.1 == Level::Ground {
        Level::Ground
    } else {
        Level::Raised
    }
}

/// Whether two arm directions away from one node ([`incident_direction`]) are close enough to
/// opposite to be one straight line: the straight-pair test of node layouts, span ends and the
/// profile solve, which [`edges_pass_through`] completes.
pub(crate) fn directions_pass_through(a: RoadVec2, b: RoadVec2) -> bool {
    a.dot(b) <= f64::from(-PASS_THROUGH_DOT_THRESHOLD)
}

/// Whether the two arms of a degree-two node pass through, so their spans share one bisected
/// mouth section and the node has no layout: their directions pass through and their edges have
/// one profile. A road continued by a footpath attaches it to its cap (D5), and one continued by
/// a road of another profile (width, sidewalks or shoulders) is laid out, its straight sectors
/// tapering (D4; `ROAD-68-F` part 2): spans of different profiles share no mouth row. The one
/// pass-through rule of node layouts, span ends and the profile solve.
pub(crate) fn edges_pass_through(a: (&Edge, RoadVec2), b: (&Edge, RoadVec2)) -> bool {
    directions_pass_through(a.1, b.1) && RoadProfile::for_edge(a.0) == RoadProfile::for_edge(b.0)
}

/// The two arms of `node` when it is an empty joint (`ROAD-118` round JS2), in key order: a
/// plain node ([`NodeType::Junction`], no crossing override, no vehicle turn rule) of two pass-through
/// arms ([`edges_pass_through`]) on standard car roads, neither a ring's nor a pocket's, that
/// agree in every authored attribute read in one direction ([`one_road`]). Such a joint has no
/// piece the player sees, so it makes way for a junction beside it by dissolving: its two edges
/// join into one. Anything else is occupied and keeps its place. The turn rules are this graph's
/// (the validation excerpt carries none, so its caller also asks the live node). `O(degree)`.
pub(crate) fn empty_joint(graph: &RegionGraph, node: u32) -> Option<[ArmKey; 2]> {
    if !graph.node(node).crosswalk_overrides.is_empty() {
        return None;
    }
    plain_road_joint(graph, node)
}

/// The physical and lane-role checks for dissolving a two-arm joint, before crossing overrides.
pub(crate) fn plain_road_joint(graph: &RegionGraph, node: u32) -> Option<[ArmKey; 2]> {
    let record = graph.node(node);
    if record.node_type != NodeType::Junction || has_vehicle_turn_rules(graph, node) {
        return None;
    }
    let incidents = node_incidents(graph, node)?;
    let [(a, _), (b, _)] = incidents[..] else {
        return None;
    };
    let plain = |key: ArmKey| {
        let edge = graph.edge(key.edge);
        edge.class == EdgeClass::Standard
            && edge.primary_type == TransitType::Road
            && edge.roundabout.is_none()
            && edge.pocket.is_none()
    };
    (a.edge != b.edge
        && plain(a)
        && plain(b)
        && passes_through(graph, &incidents)
        && one_road((graph.edge(a.edge), a.end), (graph.edge(b.edge), b.end)))
    .then_some([a, b])
}

/// Whether `node` holds a vehicle turn rule ([`RegionGraph::is_vehicle_turn_rule`]): one the
/// player authored, where the lanes' own pedestrian routes are derived. `O(rules at the node)`.
pub(crate) fn has_vehicle_turn_rules(graph: &RegionGraph, node: u32) -> bool {
    graph
        .node(node)
        .lane_connections
        .keys()
        .any(|&(edge, lane)| graph.is_vehicle_turn_rule(edge, lane))
}

// Whether two edges meeting at a node, at ends `a.1` and `b.1`, read as one road through it
// (`ROAD-118`): equal in every authored attribute once `a` is turned to run on into `b` (its
// lanes, sidewalks and parking sides swap when both edges start or both end there). Geometry,
// clips and costs are not compared. `O(1)`.
fn one_road((a, a_end): (&Edge, EdgeEnd), (b, b_end): (&Edge, EdgeEnd)) -> bool {
    // Running on from `a` into `b`, `a` ends where `b` starts; otherwise `a` is read backwards.
    let turned = a_end == b_end;
    let (fwd, bkw) = if turned {
        (a.bkw_lanes, a.fwd_lanes)
    } else {
        (a.fwd_lanes, a.bkw_lanes)
    };
    let sidewalks = if turned {
        SidewalkSides::of_ends(a.sidewalks.right(), a.sidewalks.left())
    } else {
        a.sidewalks
    };
    let parking = if turned {
        RoadParking {
            left: a.parking.right,
            right: a.parking.left,
        }
    } else {
        a.parking
    };
    a.primary_type == b.primary_type
        && a.allowed_types == b.allowed_types
        && a.class == b.class
        && a.width == b.width
        && (fwd, bkw) == (b.fwd_lanes, b.bkw_lanes)
        && a.speed_limit == b.speed_limit
        && a.no_building_spawn == b.no_building_spawn
        && a.no_street_lights == b.no_street_lights
        && a.gravel == b.gravel
        && a.vehicle_frontage_access == b.vehicle_frontage_access
        && a.median == b.median
        && parking == b.parking
        && a.pocket.is_none()
        && b.pocket.is_none()
        && sidewalks == b.sidewalks
        && (if turned {
            a.sidewalk_widths.reversed()
        } else {
            a.sidewalk_widths
        }) == b.sidewalk_widths
        && a.roundabout.is_none()
        && b.roundabout.is_none()
}

/// How the span of `edge_idx` closes its end row at `node` (`TERRAIN-07-C`, `docs/terrain.md`
/// T22), from the node's arms alone:
/// - a structure's free end (a bridge or tunnel is the node's only surface arm, so the end owns
///   no node piece) is capped, a bridge's down to its slab and a tunnel's to the skirt depth, a
///   road end meeting the ground;
/// - a standard edge passing through into a bridge or tunnel (a pass-through pair, so the two
///   spans share the mouth row without a node piece) closes its chains across the row with a
///   wall run;
/// - a bridge whose mouth row a grounded piece shares (another standard edge meets the node, so
///   the node's piece is grounded or the node passes through into a standard span) hangs its
///   abutment face below the slab's end edge, and a tunnel whose mouth row a grounded piece
///   shares marks it a portal row, past which no graded cone reaches and where its collar
///   stands (`ROAD-61`);
/// - any other end is closed by the piece it shares the row with.
///
/// `O(degree)`.
pub(super) fn span_end(graph: &RegionGraph, node: u32, edge_idx: usize) -> SpanEnd {
    let Some(incidents) = node_incidents(graph, node) else {
        return SpanEnd::Shared;
    };
    let others = || {
        incidents
            .iter()
            .filter(|(key, _)| key.edge != edge_idx)
            .map(|(key, _)| graph.edge(key.edge).class)
    };
    match graph.edge(edge_idx).class {
        EdgeClass::Standard
            if passes_through(graph, &incidents)
                && others().any(|class| class != EdgeClass::Standard) =>
        {
            SpanEnd::WallRun {
                abutment: others().any(|class| class == EdgeClass::Bridge),
            }
        }
        EdgeClass::Bridge if ends_a_structure(graph, &incidents) => SpanEnd::Cap(StripKind::Fascia),
        EdgeClass::Tunnel if ends_a_structure(graph, &incidents) => SpanEnd::Cap(StripKind::Skirt),
        EdgeClass::Bridge if others().any(|class| class == EdgeClass::Standard) => {
            SpanEnd::Abutment
        }
        EdgeClass::Tunnel if others().any(|class| class == EdgeClass::Standard) => SpanEnd::Portal,
        _ => SpanEnd::Shared,
    }
}

/// Whether `edge_idx` is a tunnel's approach span (`ROAD-61` round R8e): a standard edge that
/// passes through into a tunnel's mouth at one of its ends ([`span_end`]'s wall run that is no
/// abutment), the span the roadbed retains ([`super::PieceMesh::retained`]) and the graded
/// terrain walls wherever its road runs below the ground. From the node's arms alone, no terrain
/// height. `O(degree)` at each end; it allocates only at an end where a tunnel meets the node, so
/// per-parcel callers stay allocation-free away from tunnels.
pub(crate) fn is_tunnel_approach(graph: &RegionGraph, edge_idx: usize) -> bool {
    let edge = graph.edge(edge_idx);
    let meets_tunnel = |node: u32| {
        (node as usize) < graph.node_adjacency_count()
            && graph.node_adjacency(node).iter().any(|&other| {
                let other = graph.edge(other);
                !other.deleted && other.class == EdgeClass::Tunnel
            })
    };
    edge.class == EdgeClass::Standard
        && [edge.start_node, edge.end_node].into_iter().any(|node| {
            let node = graph.get_valid_node(node);
            meets_tunnel(node)
                && matches!(
                    span_end(graph, node, edge_idx),
                    SpanEnd::WallRun { abutment: false }
                )
        })
}

/// Whether only tunnels meet at `node`, two or more: a tunnel span's lining continues there into
/// another tunnel's, or into the lining of the node piece where only tunnels meet (`ROAD-61`).
/// `O(degree)`.
pub(super) fn tunnels_continue(graph: &RegionGraph, node: u32) -> bool {
    node_incidents(graph, node).is_some_and(|incidents| {
        incidents.len() > 1
            && incidents
                .iter()
                .all(|(key, _)| graph.edge(key.edge).class == EdgeClass::Tunnel)
    })
}

fn ends_a_structure(graph: &RegionGraph, incidents: &[(ArmKey, RoadVec2)]) -> bool {
    matches!(incidents, [(key, _)] if graph.edge(key.edge).class != EdgeClass::Standard)
}

// A pass-through pair ([`edges_pass_through`]), so the node has no layout.
fn passes_through(graph: &RegionGraph, incidents: &[(ArmKey, RoadVec2)]) -> bool {
    matches!(incidents, [(a, da), (b, db)]
        if edges_pass_through((graph.edge(a.edge), *da), (graph.edge(b.edge), *db)))
}

/// The two road arms of a pass-through node, each with whether it carries the node's
/// span-owned crossing (the D8 rule of [`NodeArms::collect`]); `None` for any other node.
pub(super) fn pass_through_crossings(
    graph: &RegionGraph,
    node: u32,
) -> Option<[(ArmKey, bool); 2]> {
    let incidents = node_incidents(graph, node)?;
    let [a, b] = incidents[..] else {
        return None;
    };
    passes_through(graph, &incidents).then(|| {
        let crosses = degree_two_crossings(graph, node, [a, b], true).crosses;
        [(a.0, crosses[0]), (b.0, crosses[1])]
    })
}

/// Shortest edge, in horizontal metres, whose raised median continues through a pass-through
/// node (`ROAD-80`): a node layout leaves each end at most half its edge, so each of the pair's
/// spans keeps room for its far end's clearance, crossing strip and nose (at most 6 m, the
/// radius of the widest median's semicircle).
pub(super) const MEDIAN_THROUGH_MIN_EDGE_M: f64 = 20.0;

// Whether a pass-through node's two arms carry one median, raised when `raised` and painted
// otherwise, that lines up across it ([`medians_line_up`]), and both edges are at least
// `MEDIAN_THROUGH_MIN_EDGE_M` long. `O(1)`.
fn median_lines_up(graph: &RegionGraph, arms: [ArmKey; 2], raised: bool) -> bool {
    let [a, b] = arms.map(|key| (graph.edge(key.edge), key.end));
    medians_line_up(a, b, raised)
        && [a.0, b.0]
            .iter()
            .all(|edge| horizontal_length_m(&edge.geometry) >= MEDIAN_THROUGH_MIN_EDGE_M)
}

/// Whether two edges leaving one node at ends `a.1` and `b.1` carry one median there, raised
/// when `raised` and painted otherwise, that lines up across it (`ROAD-80`): equal style and
/// width, the line between the lane groups at one place (each arm's offset taken looking away
/// from the node, so the other's is its mirror), or a left turn pocket's narrowing starting there
/// (`ROAD-95`, [`pocket_narrowing_lines_up`]). A right pocket keeps its edge's lane-group line,
/// since its kerb shift cancels the pocket lane in [`Edge::lane_group_offset`]. The edge rule of
/// a node's arms, without their lengths; the pocket edit checks its planned pair by it. `O(1)`.
pub(crate) fn medians_line_up(a: (&Edge, EdgeEnd), b: (&Edge, EdgeEnd), raised: bool) -> bool {
    let ((a, a_end), (b, b_end)) = (a, b);
    let outward = |edge: &Edge, end: EdgeEnd| match end {
        EdgeEnd::Start => edge.lane_group_offset(),
        EdgeEnd::End => -edge.lane_group_offset(),
    };
    let lines_up = a
        .median
        .zip(b.median)
        .is_some_and(|(median, other)| median.is_raised() == raised && median == other)
        && outward(a, a_end) == -outward(b, b_end);
    lines_up || raised && pocket_narrowing_lines_up([(a, a_end), (b, b_end)])
}

// Whether one arm is a left turn pocket's edge whose median narrowing starts at this node and
// whose median there has exactly the other arm's edges (`ROAD-95`, D3): the pocket's transition,
// where its median continues the base road's of one style, the edge on the far side in line and
// the pocket side a lane further out, so both spans' shared row agrees bit for bit. The other
// arm's median is its own, centred. `O(1)`.
fn pocket_narrowing_lines_up(arms: [(&Edge, EdgeEnd); 2]) -> bool {
    // A median's edges looking away from the node: mirrored at an edge's end.
    let outward = |edges: MedianEdges, end: EdgeEnd| match end {
        EdgeEnd::Start => (edges.left_m, edges.right_m),
        EdgeEnd::End => (-edges.right_m, -edges.left_m),
    };
    let lines_up = |(pocket, pocket_end): (&Edge, EdgeEnd), (base, base_end): (&Edge, EdgeEnd)| {
        let (Some(narrowing), Some(median), Some(base_median)) =
            (PocketNarrowing::of(pocket), pocket.median, base.median)
        else {
            return false;
        };
        let (left, right) = outward(narrowing.at_transition, pocket_end);
        let (base_left, base_right) = outward(
            MedianEdges::centred(base.lane_group_offset(), base_median.width_m),
            base_end,
        );
        narrowing.end == pocket_end
            && base.median_pocket_lanes() == 0
            && median.style == base_median.style
            && base_median.is_raised()
            && (left, right) == (-base_right, -base_left)
    };
    let [a, b] = arms;
    lines_up(a, b) || lines_up(b, a)
}

/// Whether a raised median runs on through `node` without a nose (`ROAD-80`): a pass-through
/// node whose two arms carry one median that lines up ([`median_lines_up`]) and where
/// neither arm crosses. Such a node has no default crossing (R3-f, Z3); an explicit one opens
/// the median around it, both spans nosing out. The spans of both arms read it, so their shared
/// row agrees. `O(degree)`.
pub(super) fn median_continues(graph: &RegionGraph, node: u32) -> bool {
    median_runs_through(graph, node, true)
}

/// As [`median_continues`] for a painted median (`ROAD-80`): its hatching runs on through
/// `node` without a marking nose. A painted median keeps D8's default crossing, which stops
/// the hatching on both sides. `O(degree)`.
pub(crate) fn painted_median_continues(graph: &RegionGraph, node: u32) -> bool {
    median_runs_through(graph, node, false)
}

fn median_runs_through(graph: &RegionGraph, node: u32, raised: bool) -> bool {
    pass_through_crossings(graph, node).is_some_and(|[(a, a_crosses), (b, b_crosses)]| {
        !a_crosses && !b_crosses && median_lines_up(graph, [a, b], raised)
    })
}

/// Whether a raised median runs on through the node piece of lane transition `node` without a
/// nose (`ROAD-95`): a laid-out transition (a right turn pocket's, its profiles differing by the
/// pocket lane on the kerb side) whose two road arms carry one raised median that lines up
/// ([`median_lines_up`]). Such a transition has no crossing (D6), so nothing opens the median;
/// its piece carries the median between its two mouths' body rows, each span's own median, and
/// both spans end there without a nose; beside a left pocket too, the piece narrows it by a
/// lane ([`PocketNarrowing::on_span`]). A pass-through transition (a left pocket alone) is
/// [`median_continues`]'s.
/// `O(degree)`, `O(1)` at a node of any other type.
pub(super) fn transition_median_through(graph: &RegionGraph, node: u32) -> bool {
    if !graph.is_lane_transition(node) {
        return false;
    }
    let Some(incidents) = node_incidents(graph, node) else {
        return false;
    };
    match incidents[..] {
        [(a, _), (b, _)] => {
            !passes_through(graph, &incidents)
                && is_road(graph, a)
                && is_road(graph, b)
                && median_lines_up(graph, [a, b], true)
        }
        _ => false,
    }
}

/// Whether arm `edge` of `node` can cross, so its crossing can be turned on or off (`ROAD-74`):
/// a car road with sidewalks on both sides (`ROAD-107`) at a node where two or more road arms
/// meet, which at a pass-through node must also hold the strip on its span. Whether it crosses
/// is the D8 rule's
/// ([`NodeArms::collect`], [`pass_through_crossings`]); this is the set that rule ranges over, so
/// a toggle never stores an override that rule ignores. `O(degree)`.
pub(crate) fn crossing_arm_eligible(graph: &RegionGraph, node: u32, edge: usize) -> bool {
    let node = graph.get_valid_node(node);
    let Some(incidents) = node_incidents(graph, node) else {
        return false;
    };
    // A lane transition never crosses (`ROAD-95`, D6): the crossing would span a taper.
    if ends_a_structure(graph, &incidents) || graph.is_lane_transition(node) {
        return false;
    }
    let span_owned = passes_through(graph, &incidents);
    let roads = incidents
        .iter()
        .filter(|(key, _)| is_road(graph, *key))
        .count();
    roads >= 2
        && incidents.iter().any(|&(key, _)| {
            key.edge == edge
                && has_sidewalks(graph, key)
                && (!span_owned
                    || 0.5 * horizontal_length_m(&graph.edge(key.edge).geometry)
                        >= CROSSWALK_DEPTH_M)
        })
}

// D8 crossings (`ROAD-68-C`). Only car roads with sidewalks on both sides cross (`ROAD-107`).
// - Three or more arms: every such arm, unless a node override of `false` removes it.
// - Two arms, bends and pass-through nodes alike: the legacy `ROAD-64` rule
//   ([`degree_two_crossings`]).
// - One arm: none; the sidewalk wraps the round cap.
fn junction_arm_crosses(
    graph: &RegionGraph,
    node: u32,
    incidents: &[(ArmKey, RoadVec2)],
    index: usize,
) -> bool {
    let key = incidents[index].0;
    incidents.len() >= 3
        && has_sidewalks(graph, key)
        && graph.node(node).crosswalk_overrides.get(&key.edge) != Some(&false)
}

// The legacy `ROAD-64` rule at a degree-two node, per arm in input order, and where a default
// crossing goes when its layout cannot hold it.
struct DegreeTwoCrossings {
    crosses: [bool; 2],
    // `(from, to)`: the default crossing's arm and the other arm when that one may cross by
    // default instead, or `None` when the other arm's crossing is authored and the default is
    // dropped.
    fallback: Option<(usize, Option<usize>)>,
}

// Arms are taken in order of their direction's angle in `(-pi, pi]`, then edge index. The first
// eligible arm is the default arm: without an override it crosses, and the other arm does not;
// a pass-through node where a raised median continues has no default arm (`ROAD-80`).
// An override of `true` always crosses and `false` never does, so a node has exactly one crossing
// by default, and an override of `false` on the default arm removes it rather than moving it
// (`ROAD-74`, the user's decision R6-a: off removes the crossing). A pass-through crossing lies on
// its arm's span (`span_owned`: a pass-through node, which has no layout), so that arm must hold
// the strip within the half of its edge the far node leaves it (`JunctionLayout` gives each end
// at most half), or it is not eligible. A default crossing on a layout that cannot hold it moves
// to the other eligible arm when that arm has no override, and is dropped when it has one
// ([`NodeArms::layout`]). A lane transition (`ROAD-95`, D6) has no crossing at all, overrides
// included: as at a continuing raised median, a crossing would span the taper, and its arms are
// not eligible for the toggle ([`crossing_arm_eligible`]).
fn degree_two_crossings(
    graph: &RegionGraph,
    node: u32,
    arms: [(ArmKey, RoadVec2); 2],
    span_owned: bool,
) -> DegreeTwoCrossings {
    if graph.is_lane_transition(node) {
        return DegreeTwoCrossings {
            crosses: [false; 2],
            fallback: None,
        };
    }
    let overrides = &graph.node(node).crosswalk_overrides;
    let fits = |key: ArmKey| {
        !span_owned
            || 0.5 * horizontal_length_m(&graph.edge(key.edge).geometry) >= CROSSWALK_DEPTH_M
    };
    let angle = |(_, direction): (ArmKey, RoadVec2)| direction.y.atan2(direction.x);
    let order = angle(arms[0]).total_cmp(&angle(arms[1]));
    let first = usize::from(order.then(arms[0].0.cmp(&arms[1].0)).is_gt());
    let eligible = |index: usize| has_sidewalks(graph, arms[index].0) && fits(arms[index].0);
    let free = |index: usize| !overrides.contains_key(&arms[index].0.edge);
    // Where a raised median continues through, no crossing by default (R3-f, Z3): it would cross
    // the median. An override of `true` still crosses, and the median opens around it.
    let median_through = span_owned && median_lines_up(graph, arms.map(|(key, _)| key), true);
    let default_arm = [first, 1 - first]
        .into_iter()
        .find(|&index| eligible(index))
        .filter(|_| !median_through);
    let mut crosses = [false; 2];
    for index in [first, 1 - first] {
        if eligible(index) {
            crosses[index] = overrides
                .get(&arms[index].0.edge)
                .copied()
                .unwrap_or(Some(index) == default_arm);
        }
    }
    let fallback = default_arm
        .filter(|&from| !span_owned && crosses[from] && free(from) && eligible(1 - from))
        .map(|from| (from, free(1 - from).then_some(1 - from)));
    DegreeTwoCrossings { crosses, fallback }
}

/// The furthest station an arm of `edge_m` horizontal metres may use (`ROAD-118` round JS1): the
/// edge less what its far end reserves ([`far_end_reserve_m`]: `MIN_MOUTH_STATION_M` at a road
/// end, its cap's mouth, D2; [`joint_reserve_m`] at a structure joint, `ROAD-145`), and half the
/// edge at any other node (`None`). Any other pass-through far end keeps the half, so a crossing
/// strip on its span (D8, [`degree_two_crossings`]) still has its room and no layout depends on
/// another layout. Never below half: budgets only grow. `O(1)`.
pub(crate) fn arm_max_station_m(edge_m: f64, far_reserve_m: Option<f64>) -> f64 {
    let half_m = 0.5 * edge_m;
    match far_reserve_m {
        Some(reserve_m) => (edge_m - reserve_m).max(half_m),
        None => half_m,
    }
}

/// What a standard edge's far end is to the arm along it (`ROAD-118`, `ROAD-145`), where it
/// reserves less than half the edge.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum FarEnd {
    /// A node no other live surface edge meets (a self-loop meets its node twice).
    RoadEnd,
    /// A straight joint ([`edges_pass_through`]) of the edge and one bridge or tunnel: the
    /// structure's span carries on from it, so it has no layout of its own.
    StructureJoint,
}

/// What node `node` is to standard edge `edge_idx` ending there ([`FarEnd`]), `None` where it is
/// anything else (and for an edge of another class); `ignore` is an edge already added and not
/// yet part of the network (the stroke). `O(degree)`, allocation free.
pub(crate) fn far_end_kind(
    graph: &RegionGraph,
    node: u32,
    edge_idx: usize,
    ignore: Option<usize>,
) -> Option<FarEnd> {
    if graph.edge(edge_idx).class != EdgeClass::Standard {
        return None;
    }
    if sole_edge(graph, node, ignore) == Some(edge_idx) {
        return Some(FarEnd::RoadEnd);
    }
    structure_joint_of(graph, node, edge_idx, ignore).then_some(FarEnd::StructureJoint)
}

// Whether valid node `node` is a straight joint of standard edge `edge_idx` and one bridge or
// tunnel: exactly two live surface edge ends meet there, as `node_incidents` lists them (a
// self-loop once), `ignore` aside, and they pass through. `O(degree)`, allocation free.
fn structure_joint_of(
    graph: &RegionGraph,
    node: u32,
    edge_idx: usize,
    ignore: Option<usize>,
) -> bool {
    if node as usize >= graph.node_adjacency_count() || graph.get_valid_node(node) != node {
        return false;
    }
    let mut ends: [Option<(usize, RoadVec2)>; 2] = [None; 2];
    let mut count = 0;
    for &other in graph.node_adjacency(node) {
        let Some(edge) = graph
            .get_edge(other)
            .filter(|edge| Some(other) != ignore && is_surface_edge(edge))
        else {
            continue;
        };
        let end = if graph.get_valid_node(edge.start_node) == node {
            EdgeEnd::Start
        } else if graph.get_valid_node(edge.end_node) == node {
            EdgeEnd::End
        } else {
            continue;
        };
        let Some(direction) = incident_direction(edge, end) else {
            continue;
        };
        if ends[..count]
            .iter()
            .flatten()
            .any(|&(seen, _)| seen == other)
        {
            continue;
        }
        if count == 2 {
            return false;
        }
        ends[count] = Some((other, direction));
        count += 1;
    }
    let [Some(a), Some(b)] = ends else {
        return false;
    };
    let (own, structure) = if a.0 == edge_idx { (a, b) } else { (b, a) };
    own.0 == edge_idx
        && graph.edge(structure.0).class != EdgeClass::Standard
        && edges_pass_through(
            (graph.edge(own.0), own.1),
            (graph.edge(structure.0), structure.1),
        )
}

/// What a structure joint reserves of the standard edge `edge` beside it (`ROAD-145`): the
/// largest of the cap's `MIN_MOUTH_STATION_M`, a crossing strip's `CROSSWALK_DEPTH_M` where the
/// edge has a sidewalk on both sides (whether the joint's crossing lies on this arm or not, so a
/// crossing toggle never moves it, D8), and, for a raised median, its nose's clearance and its
/// width (the nose's semicircle with the radius to spare, `ROAD-80`). `O(1)`.
pub(crate) fn joint_reserve_m(edge: &Edge) -> f64 {
    let crossing_m = if edge_has_sidewalks(edge) {
        CROSSWALK_DEPTH_M
    } else {
        0.0
    };
    let nose_m = edge
        .median
        .filter(|median| median.is_raised())
        .map_or(0.0, |median| {
            f64::from(NOSE_CLEARANCE_M) + f64::from(median.width_m)
        });
    MIN_MOUTH_STATION_M.max(crossing_m).max(nose_m)
}

/// What arm `key`'s far end reserves of its standard edge (`ROAD-118` round JS1, `ROAD-145`):
/// a road end its cap's `MIN_MOUTH_STATION_M` or its turning circle's [`mouth_reserve_m`]
/// (`ROAD-149`), a structure joint [`joint_reserve_m`]; `None` where the far end takes half the
/// edge. The one input of a layout beyond its own arms
/// ([`arm_max_station_m`]). `O(far degree)`, allocation free.
pub(crate) fn far_end_reserve_m(graph: &RegionGraph, key: ArmKey) -> Option<f64> {
    let edge = graph.edge(key.edge);
    let far = match key.end {
        EdgeEnd::Start => edge.end_node,
        EdgeEnd::End => edge.start_node,
    };
    let far = graph.get_valid_node(far);
    far_end_kind(graph, far, key.edge, None).map(|kind| match kind {
        FarEnd::RoadEnd => match graph.node(far).turning_circle {
            Some(radius_m) => mouth_reserve_m(edge, f64::from(radius_m)),
            None => MIN_MOUTH_STATION_M,
        },
        FarEnd::StructureJoint => joint_reserve_m(edge),
    })
}

/// The one live surface edge end at valid node `node`, `ignore` aside, or `None` where none or
/// more than one meet it. `O(degree)`.
pub(crate) fn sole_edge(graph: &RegionGraph, node: u32, ignore: Option<usize>) -> Option<usize> {
    if node as usize >= graph.node_adjacency_count() {
        return None;
    }
    let mut sole = None;
    let mut ends = 0;
    for &edge_idx in graph.node_adjacency(node) {
        let Some(edge) = graph
            .get_edge(edge_idx)
            .filter(|edge| Some(edge_idx) != ignore && is_surface_edge(edge))
        else {
            continue;
        };
        let meets = [edge.start_node, edge.end_node]
            .into_iter()
            .filter(|&end| graph.get_valid_node(end) == node)
            .count();
        if meets > 0 && sole != Some(edge_idx) {
            ends += meets;
            sole = Some(edge_idx);
        }
    }
    sole.filter(|_| ends == 1)
}

/// The road ends and structure joints among `nodes` (`ROAD-118`, `ROAD-145`), each with its
/// standard edge and what the node is to it ([`far_end_kind`]), as an edit that may add edges
/// there finds them before it does; `ignore` is an edge already added and not yet part of the
/// network (the stroke). Feed them to [`road_end_neighbours`] after the edit. `O(nodes x
/// degree^2)`: each edge end asks [`far_end_kind`].
pub(crate) fn road_ends_among(
    graph: &RegionGraph,
    nodes: impl IntoIterator<Item = u32>,
    ignore: Option<usize>,
    out: &mut Vec<(u32, usize, FarEnd)>,
) {
    for node in nodes {
        let node = graph.get_valid_node(node);
        if node as usize >= graph.node_adjacency_count() {
            continue;
        }
        for &edge in graph.node_adjacency(node) {
            if Some(edge) == ignore || !graph.get_edge(edge).is_some_and(is_surface_edge) {
                continue;
            }
            if let Some(kind) = far_end_kind(graph, node, edge, ignore) {
                out.push((node, edge, kind));
            }
        }
    }
    out.sort_unstable();
    out.dedup();
}

/// The far nodes whose layouts change with a road end or structure joint the edit unmade or
/// turned into the other (`ROAD-118`, `ROAD-145`): for each `(node, edge, kind)`
/// [`road_ends_among`] listed, when `node` is no longer `kind` to `edge`, the node at the other
/// end of `edge`, whose arm along it now has another budget ([`arm_max_station_m`]). One hop,
/// `O(listed x degree)`.
pub(crate) fn road_end_neighbours(
    graph: &RegionGraph,
    road_ends: &[(u32, usize, FarEnd)],
) -> impl Iterator<Item = u32> {
    road_ends.iter().filter_map(|&(node, edge_idx, kind)| {
        let node = graph.get_valid_node(node);
        let edge = graph.get_edge(edge_idx).filter(|edge| is_surface_edge(edge))?;
        let (start, end) = (
            graph.get_valid_node(edge.start_node),
            graph.get_valid_node(edge.end_node),
        );
        let still = far_end_kind(graph, node, edge_idx, None) == Some(kind);
        match (still, start == node, end == node) {
            (false, true, false) => Some(end),
            (false, false, true) => Some(start),
            _ => None,
        }
    })
}

/// The nodes whose layouts read the joints at `edge_idx`'s ends (`ROAD-145`): at each end node
/// where exactly one other live surface edge meets, the node at the far end of the standard one
/// of the pair, whose arm along it reserves what a structure joint needs
/// ([`far_end_reserve_m`]) only while the joint is one: the other edge's far node where that
/// edge is standard, else `edge_idx`'s own far node. An in-place edit of a bridge or tunnel (its
/// class, its cross-section), or one that makes a road one, lays them out again: whether the
/// joint passes through and is a structure joint follows the structures' class and profile. A
/// superset (bends and plain joints included; their layouts come out the same). `O(degree)`.
pub(crate) fn nodes_beyond_joints(graph: &RegionGraph, edge_idx: usize) -> Vec<u32> {
    let edge = graph.edge(edge_idx);
    let far_from = |key: ArmKey| {
        let edge = graph.edge(key.edge);
        graph.get_valid_node(match key.end {
            EdgeEnd::Start => edge.end_node,
            EdgeEnd::End => edge.start_node,
        })
    };
    let mut beyond = Vec::new();
    for node in [edge.start_node, edge.end_node] {
        let node = graph.get_valid_node(node);
        let Some(incidents) = node_incidents(graph, node) else {
            continue;
        };
        let [(a, _), (b, _)] = incidents[..] else {
            continue;
        };
        let (own, other) = if a.edge == edge_idx { (a, b) } else { (b, a) };
        if own.edge != edge_idx || other.edge == edge_idx {
            continue;
        }
        beyond.push(if graph.edge(other.edge).class == EdgeClass::Standard {
            far_from(other)
        } else {
            far_from(own)
        });
    }
    beyond
}

/// What a node is to the road between it and a neighbour (`ROAD-118`): the places a junction
/// refusal names, in the player's words.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NodeRole {
    /// Three or more arms.
    Junction,
    /// Two arms that do not pass through: a turn, or a change of road type.
    Bend,
    /// One arm, closed by its cap.
    RoadEnd,
    /// Two arms of one profile in a straight line: a joint the player does not see.
    Joint,
}

impl NodeRole {
    /// The role's code in a verdict dictionary (`junction_roles`).
    pub fn code(self) -> i32 {
        match self {
            Self::Junction => 0,
            Self::Bend => 1,
            Self::RoadEnd => 2,
            Self::Joint => 3,
        }
    }

    /// The role of [`Self::code`] `code`.
    pub fn from_code(code: i64) -> Option<Self> {
        Some(match code {
            0 => Self::Junction,
            1 => Self::Bend,
            2 => Self::RoadEnd,
            3 => Self::Joint,
            _ => return None,
        })
    }
}

/// The role of `node`, `None` for a node merged into another or with no surface arm.
/// `O(degree)`; it allocates, for refusals only.
pub(crate) fn node_role(graph: &RegionGraph, node: u32) -> Option<NodeRole> {
    let incidents = node_incidents(graph, graph.get_valid_node(node))?;
    Some(match incidents.len() {
        0 => return None,
        1 => NodeRole::RoadEnd,
        2 if passes_through(graph, &incidents) => NodeRole::Joint,
        2 => NodeRole::Bend,
        _ => NodeRole::Junction,
    })
}

// How far the arm whose need is sought runs on straight past its edge's end, so a need longer
// than the edge is still the layout's answer.
const NEED_EXTENSION_M: f64 = 40.0;
// Bisection steps for the need: 2^-18 of the searched interval, under a millimetre for edges up
// to 200 m.
const NEED_BISECTION_STEPS: usize = 18;

/// The shortest edge on which arm `key` of `node` lays out (`ROAD-118` round JS1): the least
/// station budget at which the node's layout succeeds, the arm running on straight past its edge's
/// end and every other arm as it is, plus what the far end reserves ([`arm_max_station_m`]: a road
/// end's cap, else the same again). `None` when the node does not lay out at any budget (another
/// arm or another rule fails it). The layout's own answer, by bisection: for refusals only,
/// `O(NEED_BISECTION_STEPS x (degree x arm points + layout))`.
pub(crate) fn arm_edge_needed_m(graph: &RegionGraph, node: u32, key: ArmKey) -> Option<f64> {
    let node = graph.get_valid_node(node);
    let mut arms = NodeArms::default();
    let mut scratch = ArmsScratch::default();
    let mut layout = JunctionLayout::empty();
    let mut lays_out = |budget_m: f64| {
        if !arms.collect_into(graph, node, &mut scratch) {
            return None;
        }
        let index = arms.arms.iter().position(|arm| arm.key == key)?;
        let knots = arms.arms[index].knots.clone();
        if knots.len() < 2 {
            return None;
        }
        let [before, last] = [knots.end - 2, knots.end - 1].map(|knot| arms.knots[knot]);
        let along = (last.position - before.position).normalize_or_zero();
        arms.knots[knots.end - 1].position += along * NEED_EXTENSION_M;
        arms.knots[knots.end - 1].station_m += NEED_EXTENSION_M;
        arms.arms[index].max_station_m = budget_m;
        Some(arms.layout_into(&mut layout, &mut scratch).is_ok())
    };
    let edge_m = horizontal_length_m(&graph.edge(key.edge).geometry);
    let (mut fails, mut fits) = (0.0, edge_m + NEED_EXTENSION_M);
    if !lays_out(fits)? {
        return None;
    }
    for _ in 0..NEED_BISECTION_STEPS {
        let budget_m = 0.5 * (fails + fits);
        if lays_out(budget_m)? {
            fits = budget_m;
        } else {
            fails = budget_m;
        }
    }
    Some(match far_end_reserve_m(graph, key) {
        Some(reserve_m) => fits + reserve_m,
        None => 2.0 * fits,
    })
}

fn is_road(graph: &RegionGraph, key: ArmKey) -> bool {
    graph.edge(key.edge).primary_type == TransitType::Road
}

// A crossing needs a sidewalk on both sides of its arm (`ROAD-107`, D5): a one-sided arm has
// no zebra, toggle or strip, as an arm without sidewalks.
fn has_sidewalks(graph: &RegionGraph, key: ArmKey) -> bool {
    edge_has_sidewalks(graph.edge(key.edge))
}

fn edge_has_sidewalks(edge: &Edge) -> bool {
    edge.primary_type == TransitType::Road
        && edge.allowed_types & TransitFlags::CAR != 0
        && edge.sidewalk_sides().both()
}

// Horizontal length of a control polyline: the station measure of `NodeArms` (exact duplicates
// add nothing).
fn horizontal_length_m(points: &[Vector3]) -> f64 {
    let xz = |point: Vector3| RoadVec2::new(f64::from(point.x), f64::from(point.z));
    let steps = points
        .windows(2)
        .map(|pair| xz(pair[0]).distance(xz(pair[1])));
    steps.sum()
}
