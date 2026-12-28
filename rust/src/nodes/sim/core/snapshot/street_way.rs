// SPDX-License-Identifier: GPL-3.0-or-later

//! The way of a waiting line along the street, for those who have no place in the yard
//! (`ECON-62`): from the gate along the sidewalk of the building's own street towards the lower
//! end of the road, [`LOT_CLEAR_M`] inside the sidewalk's edge at the lots, and round the corners
//! of the same block. It ends where it could go on only over a carriageway, at a dead end, where
//! the road has no sidewalk on that side, or back at the gate. Places at a driveway, a gate or a
//! footpath stay empty: the line goes on behind it.
//!
//! Derived from the lanes, the building's entrance and the sites along the way; never saved. It
//! is traced when a line in view first needs it and kept ([`StreetWays`]). When the lanes, the
//! entrances or the buildings of the world changed since, what it was traced from is compared,
//! and only a change there traces it again.
//!
//! Cost: a trace or a comparison O(lane points + sites along at most [`TRACE_M`]); nothing a
//! frame but three compares a line.

use crate::nodes::sim::core::state::SimCore;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::buildings::allocator::walk_ways::way_length;
use crate::simulation::core::handles::Handle;
use crate::simulation::core::wait_line::PLACE_SPACING_M;
use crate::simulation::network::graph::Edge;
use crate::simulation::network::lanes::pedestrian_junctions::segment_distance_xz;
use crate::simulation::network::lanes::rebuild::sidewalk_offset;
use crate::simulation::network::lanes::{Lane, LanePlanarBox, LaneType};
use crate::simulation::network::roadbed::RoadProfile;
use crate::simulation::network::types::TransitType;
use godot::prelude::{Vector2, Vector3};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

/// The most places a line is drawn with, those in the yard included: a full day's servings.
pub(super) const MAX_PLACES: usize = 420;
/// How far inside the sidewalk's edge at the lots the line stands, metres.
pub(super) const LOT_CLEAR_M: f32 = 0.35;
/// Over this length before the gate and behind the last one those who pass move to the road's
/// side and back, metres.
pub(super) const LEAD_M: f32 = 4.0;
/// Before its turn at the gate a line has this much of the yard's way at most, metres: half the
/// widest sidewalk, a little more where the way meets it at a slant.
pub(super) const TURN_MAX_M: f32 = 2.0;
// With fewer places than this towards the road's lower end the line goes the other way.
const FEW_PLACES: usize = 10;
// Nothing is traced beyond this, metres: every place with a third of the way at mouths.
const TRACE_M: f32 = 1.5 * MAX_PLACES as f32 * PLACE_SPACING_M;
// Half the room of a neighbour's gate, and what a waiting person leaves free beside a mouth, metres.
const GATE_HALF_M: f32 = 0.75;
const BODY_M: f32 = 0.3;
// A line that comes round the block to its own gate ends this far before it, metres.
const ROUND_CLEAR_M: f32 = 1.6;
// How far beside a road the sites along it are looked for, metres.
const SITE_REACH_M: f32 = 8.0;
// A loop of the offset line is looked for among this many of its last points.
const LOOP_POINTS: usize = 32;
const EPSILON_M: f32 = 1e-3;

/// One place on the street.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Spot {
    pub(super) at: Vector2,
    /// Unit direction along the line to the gate.
    pub(super) faces: Vector2,
    /// Metres along the street from the gate.
    pub(super) s: f32,
    // The planar box of the places up to this one.
    bounds: LanePlanarBox,
}

/// A foot lane whose walkers come by the line.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct WayLane {
    pub(super) lane: usize,
    /// Whether it leads along the line towards the gate.
    pub(super) approaches: bool,
    /// The way's points beside it.
    pub(super) points: Range<usize>,
}

/// A line's way along the street.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct StreetWay {
    // From LEAD_M before the gate on, and each point's distance from the first.
    points: Vec<Vector2>,
    cum: Vec<f32>,
    // The gate's distance from the first point.
    gate_m: f32,
    // The road's side of the way: 1 its left, -1 its right.
    road: f32,
    /// How far along the yard's way the line turns into the street, metres.
    pub(super) turn_m: f32,
    /// How many places the yard has up to there.
    pub(super) yard_places: usize,
    /// The places on the street, in order: none where the building has no sidewalk to stand on.
    pub(super) spots: Vec<Spot>,
    /// The lanes along it, nearest the gate first.
    pub(super) lanes: Vec<WayLane>,
    // Every lane the trace has read, and what it read of them and of the sites.
    read: Vec<usize>,
    stamp: u64,
}

// The sidewalk's middle as traced: point, how far from it the line stands, piece.
type Middle = (Vector2, f32, u32);

// A stretch of the trace: along road edge `edge` on foot lane `lane`, or a corner.
struct Piece {
    lane: usize,
    edge: Option<usize>,
}

#[derive(Default)]
struct Trace {
    middle: Vec<Middle>,
    pieces: Vec<Piece>,
    read: Vec<usize>,
}

fn ground(p: &Vector3) -> Vector2 {
    Vector2::new(p.x, p.z)
}

// The left of `direction` on the ground, seen from above.
fn left_of(direction: Vector2) -> Vector2 {
    Vector2::new(direction.y, -direction.x)
}

// The part of `line` from `from` to `to` metres along it. O(points).
fn stretch(line: &[Vector2], from: f32, to: f32) -> Vec<Vector2> {
    let (mut before, mut out) = (0.0, Vec::new());
    for w in line.windows(2) {
        let leg = w[0].distance_to(w[1]);
        let (a, b) = ((from - before).max(0.0), (to - before).min(leg));
        if leg > 0.0 && b > a {
            if out.is_empty() {
                out.push(w[0] + (w[1] - w[0]) * (a / leg));
            }
            out.push(w[0] + (w[1] - w[0]) * (b / leg));
        }
        before += leg;
    }
    out
}

// Where segment `a`-`b` crosses `c`-`d`, as the shares of the two. O(1).
fn crossing(a: Vector2, b: Vector2, c: Vector2, d: Vector2) -> Option<(f32, f32)> {
    let cross = |p: Vector2, q: Vector2| p.x * q.y - p.y * q.x;
    let (r, s) = (b - a, d - c);
    let det = cross(r, s);
    if det.abs() < 1e-9 {
        return None;
    }
    let (t, u) = (cross(c - a, s) / det, cross(c - a, r) / det);
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some((t, u))
}

// The line beside `middle`, each point as far from it as it says, to the left for `side` 1 and to
// the right for -1. Inside a bend narrower than that the legs meet where they cross. O(points).
fn beside_middle(middle: &[Middle], side: f32) -> Vec<(Vector2, u32)> {
    let mut out: Vec<(Vector2, u32)> = Vec::with_capacity(middle.len());
    let mut push = |p: Vector2, piece: u32| {
        if let Some(&(last, _)) = out.last() {
            if last.distance_to(p) < EPSILON_M {
                return;
            }
            let first = out.len().saturating_sub(LOOP_POINTS);
            let met = (first..out.len().saturating_sub(2)).find_map(|k| {
                let (a, b) = (out[k].0, out[k + 1].0);
                crossing(a, b, last, p).map(|(t, _)| (k, a + (b - a) * t))
            });
            if let Some((k, at)) = met {
                out.truncate(k + 1);
                out.push((at, piece));
            }
        }
        out.push((p, piece));
    };
    for w in middle.windows(2) {
        let ((a, a_off, a_piece), (b, b_off, b_piece)) = (w[0], w[1]);
        if a.distance_to(b) < EPSILON_M {
            continue;
        }
        let aside = left_of((b - a).normalized()) * side;
        push(a + aside * a_off, a_piece);
        push(b + aside * b_off, b_piece);
    }
    out
}

// How far from the middle of its sidewalk a line stands on foot lane `lane` of `edge`.
fn inset_m(edge: &Edge, lane: &Lane) -> f32 {
    let positive = sidewalk_offset(edge, lane.lane_idx) > 0.0;
    let (kerb, outer) = RoadProfile::for_edge(edge).side_half_widths_m(positive);
    (0.5 * (outer - kerb) - LOT_CLEAR_M).max(0.0)
}

impl SimCore {
    fn lane(&self, id: usize) -> Option<&Lane> {
        self.transit_network.lane_system.lanes.get(id)
    }

    // The road edge of foot lane `id`.
    fn sidewalk_edge(&self, id: usize) -> Option<(usize, &Edge)> {
        let edge = self.lane(id).filter(|lane| lane.lane_type == LaneType::Foot)?.edge_id;
        let road = self.region_graph.get_edge(edge)?;
        (!road.deleted && road.primary_type == TransitType::Road).then_some((edge, road))
    }

    // The connector and the sidewalk by which foot lane `id` goes on along its block: the
    // shortest walk to another road that crosses no carriageway. O(routes x arms' points).
    fn round_the_corner(&self, id: usize) -> Option<(usize, usize)> {
        let lanes = &self.transit_network.lane_system;
        let lane = self.lane(id)?;
        let goes_on = |&&connector: &&usize| {
            let Some(walk) = self.lane(connector).filter(|walk| walk.length > EPSILON_M) else {
                return false;
            };
            let next = walk.next_lanes.first().and_then(|&next| self.sidewalk_edge(next));
            lanes.crosswalk(connector).is_none()
                && next.is_some_and(|(edge, _)| edge != lane.edge_id)
                && !self.crosses_a_carriageway(walk)
        };
        let connector = *lane.next_lanes.iter().filter(goes_on).min_by(|&&a, &&b| {
            lanes.lanes[a].length.total_cmp(&lanes.lanes[b].length).then(a.cmp(&b))
        })?;
        Some((connector, lanes.lanes[connector].next_lanes[0]))
    }

    // Whether junction walk `walk` crosses the middle of a road at its node.
    fn crosses_a_carriageway(&self, walk: &Lane) -> bool {
        self.region_graph.node_adjacency(walk.node_id as u32).iter().any(|&edge| {
            let road = self.region_graph.edge(edge);
            !road.deleted
                && road.primary_type == TransitType::Road
                && walk.geometry.windows(2).any(|w| {
                    (road.physical_geometry.windows(2))
                        .any(|m| segment_distance_xz(w[0], w[1], m[0], m[1]) == 0.0)
                })
        })
    }

    // The sidewalk's middle from LEAD_M before `gate_m` on foot lane `start` on, round the block.
    fn trace_street(&self, start: usize, gate_m: f32) -> Trace {
        let mut trace = Trace::default();
        let middle = |id: usize| -> Vec<Vector2> {
            self.lane(id).map_or(Vec::new(), |lane| lane.geometry.iter().map(ground).collect())
        };
        let inset = |id: usize| {
            let lane = self.lane(id);
            lane.zip(self.sidewalk_edge(id)).map_or(0.0, |(lane, (_, edge))| inset_m(edge, lane))
        };
        let mut add = |points: Vec<Vector2>, insets: [f32; 2], lane, edge| {
            let piece = trace.pieces.len() as u32;
            let (all, mut along) = (way_length(&points).max(EPSILON_M), 0.0);
            for (i, &p) in points.iter().enumerate() {
                along += if i > 0 { points[i - 1].distance_to(p) } else { 0.0 };
                let inset = insets[0] + (insets[1] - insets[0]) * (along / all);
                trace.middle.push((p, inset, piece));
            }
            trace.pieces.push(Piece { lane, edge });
            trace.read.push(lane);
            all
        };
        let Some((edge, _)) = self.sidewalk_edge(start) else {
            return trace;
        };
        let own = middle(start);
        let first = stretch(&own, (gate_m - LEAD_M).max(0.0), f32::INFINITY);
        let mut metres = add(first, [inset(start); 2], start, Some(edge));
        let (mut lane, mut walked) = (start, vec![start]);
        while metres < TRACE_M {
            let Some((connector, next)) = self.round_the_corner(lane) else {
                break;
            };
            if next != start && walked.contains(&next) {
                break;
            }
            metres += add(middle(connector), [inset(lane), inset(next)], connector, None);
            let edge = self.sidewalk_edge(next).map(|(edge, _)| edge);
            if next == start {
                let back = stretch(&own, 0.0, gate_m - ROUND_CLEAR_M);
                add(back, [inset(start); 2], start, edge);
                break;
            }
            metres += add(middle(next), [inset(next); 2], next, edge);
            walked.push(next);
            lane = next;
        }
        trace
    }

    // Where people or vehicles cross the sidewalk along `pieces`: piece, a point beside it and
    // half its width, but for the gate of `church` itself. O(sites along them).
    fn mouths(&self, church: usize, pieces: &[Piece]) -> Vec<(u32, Vector2, f32)> {
        let mut out = Vec::new();
        for (at, piece) in pieces.iter().enumerate() {
            let Some(lane) = self.lane(piece.lane) else {
                continue;
            };
            let at = at as u32;
            let Some(edge) = piece.edge else {
                // A corner: the footpaths that meet its walk.
                let comes_from = at.checked_sub(1).and_then(|k| self.lane(pieces[k as usize].lane));
                for &walk in comes_from.into_iter().flat_map(|lane| lane.next_lanes.iter()) {
                    let path = self.lane(walk).and_then(|walk| self.lane(*walk.next_lanes.first()?));
                    let road = path.and_then(|path| self.region_graph.get_edge(path.edge_id));
                    if let (Some(path), Some(road)) = (path, road)
                        && road.primary_type == TransitType::Foot
                        && let Some(end) = path.geometry.first()
                    {
                        out.push((at, ground(end), 0.5 * road.width));
                    }
                }
                continue;
            };
            let road = self.region_graph.edge(edge);
            let right = sidewalk_offset(road, lane.lane_idx) > 0.0;
            let far = f32::INFINITY;
            let bounds = lane.geometry.iter().fold([far, far, -far, -far], |b, p| {
                [b[0].min(p.x), b[1].min(p.z), b[2].max(p.x), b[3].max(p.z)]
            });
            let reach = [-SITE_REACH_M, -SITE_REACH_M, SITE_REACH_M, SITE_REACH_M];
            let rect = std::array::from_fn(|k| bounds[k] + reach[k]);
            self.allocator.site_cells.visit(rect, |index| {
                let fronts = |b: &&crate::simulation::buildings::allocator::Building| {
                    b.edge_idx == edge && (b.side == -1) == right
                };
                if self.allocator.buildings.get(index).filter(fronts).is_none() {
                    return;
                }
                let drives = self.parking.driveway_mouths(&self.allocator, index, &self.region_graph);
                out.extend(drives.into_iter().map(|drive| {
                    let share = drive.s_m / road.physical_length;
                    let at_road = BuildingAllocator::sample_pos_on_edge(&self.region_graph, edge, share);
                    (at, at_road, drive.half_m)
                }));
                let entrance = self.allocator.entrances.get(index);
                if let Some(gate) = entrance.filter(|gate| {
                    index != church && gate.edge_idx == edge && gate.foot_lane_fwd != usize::MAX
                }) {
                    out.push((at, gate.curb_pos, GATE_HALF_M));
                }
            });
        }
        out.sort_unstable_by(|a, b| {
            a.0.cmp(&b.0).then(a.1.x.total_cmp(&b.1.x)).then(a.1.y.total_cmp(&b.1.y)).then(a.2.total_cmp(&b.2))
        });
        out
    }

    // What a way depends on: the yard's way, the lanes `read` and the mouths beside them.
    fn street_stamp(&self, church: usize, yard: &[Vector2], read: &[usize]) -> u64 {
        let mut hash = DefaultHasher::new();
        let bits = |p: Vector2| [p.x.to_bits(), p.y.to_bits()];
        yard.iter().for_each(|&p| bits(p).hash(&mut hash));
        if let Some(gate) = self.allocator.entrances.get(church) {
            [gate.foot_lane_fwd, gate.foot_lane_bkw].hash(&mut hash);
        }
        let mut pieces = Vec::with_capacity(read.len());
        for &id in read {
            let edge = self.sidewalk_edge(id);
            if let Some(lane) = self.lane(id) {
                (lane.edge_id, lane.node_id, &lane.next_lanes[..]).hash(&mut hash);
                lane.geometry.iter().for_each(|p| bits(ground(p)).hash(&mut hash));
                edge.map(|(_, edge)| inset_m(edge, lane).to_bits()).hash(&mut hash);
            }
            pieces.push(Piece { lane: id, edge: edge.map(|(edge, _)| edge) });
        }
        for (piece, at, half) in self.mouths(church, &pieces) {
            (piece, bits(at), half.to_bits()).hash(&mut hash);
        }
        hash.finish()
    }
}

/// A way as the tests see it: the places in the yard, those on the street with the way each faces,
/// and the street's lanes along it.
#[cfg(test)]
pub(crate) type StreetPlaces = (usize, Vec<(Vector2, Vector2)>, Vec<usize>);

#[cfg(test)]
impl StreetWay {
    fn places(&self) -> StreetPlaces {
        let spots = self.spots.iter().map(|spot| (spot.at, spot.faces)).collect();
        (self.yard_places, spots, self.lanes.iter().map(|lane| lane.lane).collect())
    }
}

#[cfg(test)]
impl SimCore {
    /// The street's places of the line before `church`, traced afresh.
    pub(crate) fn traced_street(&self, church: usize) -> StreetPlaces {
        let gate = &self.allocator.entrances[church];
        let straight = [gate.door_pos, gate.curb_pos];
        let yard = self.allocator.walk_ways.way(church);
        StreetWay::trace(self, church, if yard.is_empty() { &straight } else { yard }).places()
    }

    /// The street's places as the drawing keeps them for the line before `church`.
    pub(crate) fn kept_street(&self, church: usize) -> Option<StreetPlaces> {
        self.street_lines().ways.known(self, church).map(|way| way.places())
    }
}

impl StreetWay {
    /// The way of the line whose yard's way is `yard`, door first and kerb point last, before
    /// building `church`; one without places where no sidewalk leads on.
    pub(super) fn trace(core: &SimCore, church: usize, yard: &[Vector2]) -> Self {
        let (mut way, mut read) = (Self::default(), Vec::new());
        if let Some(gate) = core.allocator.entrances.get(church) {
            for start in [gate.foot_lane_bkw, gate.foot_lane_fwd] {
                way = Self::along(core, church, yard, start, &mut read);
                if way.spots.len() >= FEW_PLACES {
                    break;
                }
            }
        }
        way.stamp = core.street_stamp(church, yard, &read);
        way.read = read;
        way
    }

    // The way that leaves the gate on foot lane `start`.
    fn along(
        core: &SimCore,
        church: usize,
        yard: &[Vector2],
        start: usize,
        read: &mut Vec<usize>,
    ) -> Self {
        let (Some(lane), Some(&kerb)) = (core.lane(start), yard.last()) else {
            return Self::default();
        };
        let gate_on_lane = BuildingAllocator::project_point_to_polyline_s(&lane.geometry, kerb);
        let trace = core.trace_street(start, gate_on_lane);
        read.extend(&trace.read);
        let from_yard = yard.iter().rev().find(|p| p.distance_to(kerb) > EPSILON_M);
        let ahead = trace.middle.windows(2).find(|w| w[0].0.distance_to(w[1].0) > EPSILON_M);
        let (Some(&from_yard), Some(ahead)) = (from_yard, ahead) else {
            return Self::default();
        };
        let lots = left_of(ahead[1].0 - ahead[0].0).dot(from_yard - kerb);
        if lots == 0.0 {
            return Self::default();
        }
        let line = beside_middle(&trace.middle, lots.signum());
        let mut way = Self { road: -lots.signum(), ..Self::default() };
        for &(p, _) in &line {
            let before = way.points.last().map_or(0.0, |&last: &Vector2| last.distance_to(p));
            way.cum.push(way.cum.last().map_or(0.0, |m| m + before));
            way.points.push(p);
        }
        if way.points.len() < 2 {
            return Self::default();
        }
        way.turn_in(yard);
        let of_piece = |piece: u32| {
            let first = line.partition_point(|&(_, p)| p < piece).saturating_sub(1);
            first..(line.partition_point(|&(_, p)| p <= piece) + 1).min(line.len())
        };
        let mouths: Vec<_> = (core.mouths(church, &trace.pieces).into_iter())
            .filter_map(|(piece, at, half)| way.mouth(of_piece(piece), at, half))
            .collect();
        way.set_places(mouths);
        way.set_lanes(core, &trace.pieces, of_piece);
        way
    }

    // Finds where the yard's way meets the line: the gate, else the point nearest the kerb point.
    fn turn_in(&mut self, yard: &[Vector2]) {
        let mut before = way_length(yard);
        self.turn_m = before;
        self.gate_m = self.project(yard[yard.len() - 1], 0..self.points.len()).0;
        let near = self.points.iter().zip(&self.cum).filter(|(_, m)| **m <= 2.0 * LEAD_M).count();
        for w in yard.windows(2).rev() {
            let leg = w[0].distance_to(w[1]);
            before -= leg;
            let met = (0..near.min(self.points.len() - 1)).find_map(|k| {
                let (a, b) = (self.points[k], self.points[k + 1]);
                let (t, u) = crossing(w[0], w[1], a, b)?;
                Some((before + leg * t, self.cum[k] + a.distance_to(b) * u))
            });
            if let Some((turn, gate)) = met {
                (self.turn_m, self.gate_m) = (turn, gate);
                break;
            }
        }
        self.yard_places = ((self.turn_m + EPSILON_M) / PLACE_SPACING_M).floor() as usize + 1;
    }

    // The stretch a mouth at `at`, half `half` metres wide, keeps free, in metres from the gate;
    // `None` for one that lies past the ends of its points.
    fn mouth(&self, points: Range<usize>, at: Vector2, half: f32) -> Option<(f32, f32)> {
        if points.len() < 2 {
            return None;
        }
        let half = half + BODY_M;
        let (s, _) = self.project(at, points);
        let (nearest, along) = self.point(s);
        ((at - nearest).dot(along).abs() <= half).then_some((s - half, s + half))
    }

    // Lays the places a spacing apart, those a mouth would hold behind it. O(places + mouths).
    fn set_places(&mut self, mut mouths: Vec<(f32, f32)>) {
        mouths.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let end = self.cum[self.cum.len() - 1] - self.gate_m + EPSILON_M;
        let (mut mouths, mut skipped) = (mouths.into_iter().peekable(), 0.0);
        let far = f32::INFINITY;
        let mut bounds = [far, far, -far, -far];
        for k in self.yard_places..MAX_PLACES {
            let mut s = k as f32 * PLACE_SPACING_M - self.turn_m + skipped;
            while let Some((_, to)) = mouths.next_if(|mouth| mouth.0 < s) {
                skipped += (to - s).max(0.0);
                s = s.max(to);
            }
            if s > end {
                break;
            }
            let (at, along) = self.point(s);
            bounds = [bounds[0].min(at.x), bounds[1].min(at.y), bounds[2].max(at.x), bounds[3].max(at.y)];
            self.spots.push(Spot { at, faces: -along, s, bounds });
        }
    }

    // Lists the foot lanes beside the way: both of each sidewalk, and every walk at its corners.
    fn set_lanes(&mut self, core: &SimCore, pieces: &[Piece], of_piece: impl Fn(u32) -> Range<usize>) {
        let lanes = &core.transit_network.lane_system;
        for (at, piece) in pieces.iter().enumerate() {
            let points = of_piece(at as u32);
            let mut add = |lane, approaches| {
                self.lanes.push(WayLane { lane, approaches, points: points.clone() });
            };
            if piece.edge.is_some() {
                add(piece.lane, false);
                if let Some(other) = lanes.opposing_foot_lane(piece.lane) {
                    add(other, true);
                }
                continue;
            }
            let back = |k: usize| lanes.opposing_foot_lane(pieces.get(k)?.lane);
            let (to, from) = (at.checked_sub(1).and_then(back), back(at + 1));
            let node = core.lane(piece.lane).map_or(usize::MAX, |walk| walk.node_id);
            for &walk in lanes.node_lanes.get(&node).into_iter().flatten() {
                let Some(route) = core.lane(walk) else { continue };
                if route.lane_type != LaneType::Foot || route.length <= EPSILON_M {
                    continue;
                }
                let comes = from.and_then(|from| core.lane(from));
                let approaches = to.is_some()
                    && route.next_lanes.first().copied() == to
                    && comes.is_some_and(|from| from.next_lanes.contains(&walk));
                add(walk, approaches);
            }
        }
    }

    /// How far from the gate the points beside `lane` begin, metres. O(1).
    pub(super) fn starts_m(&self, lane: &WayLane) -> f32 {
        self.cum[lane.points.start] - self.gate_m
    }

    /// The planar box of the first `count` places on the street. O(1).
    pub(super) fn bounds(&self, count: usize) -> Option<LanePlanarBox> {
        self.spots.get(count.min(self.spots.len()).checked_sub(1)?).map(|spot| spot.bounds)
    }

    /// The point `s` metres from the gate and the direction there, away from it. O(log points).
    pub(super) fn point(&self, s: f32) -> (Vector2, Vector2) {
        let m = (s + self.gate_m).clamp(0.0, self.cum[self.cum.len() - 1]);
        let k = self.cum.partition_point(|&c| c <= m).clamp(1, self.points.len() - 1);
        let (a, b) = (self.points[k - 1], self.points[k]);
        let along = (b - a).normalized_or_zero();
        (a + along * (m - self.cum[k - 1]), along)
    }

    // The direction from the way to the road `s` metres from the gate: across the chord round it,
    // so that somebody beside the way comes round a bend without a jump.
    fn to_road(&self, s: f32) -> Vector2 {
        const CHORD_M: f32 = 0.65;
        let chord = self.point(s + CHORD_M).0 - self.point(s - CHORD_M).0;
        left_of(chord.normalized_or_zero()) * self.road
    }

    /// The point `off` metres to the road's side of the way, `s` metres from the gate.
    pub(super) fn beside(&self, s: f32, off: f32) -> Vector2 {
        self.point(s).0 + self.to_road(s) * off
    }

    /// How far from the gate `p` stands along `points` of the way, and how far to the road's side
    /// of it. O(points).
    pub(super) fn project(&self, p: Vector2, points: Range<usize>) -> (f32, f32) {
        let mut best = (f32::INFINITY, 0.0, 0.0);
        for k in points.start..(points.end.max(1) - 1) {
            let (a, b) = (self.points[k], self.points[k + 1]);
            let leg = self.cum[k + 1] - self.cum[k];
            let along = (b - a) / leg;
            let d = (p - a).dot(along).clamp(0.0, leg);
            let off = p - (a + along * d);
            let far = off.length();
            if far < best.0 {
                let side = if off.dot(left_of(along)) * self.road < 0.0 { -far } else { far };
                best = (far, self.cum[k] + d, side);
            }
        }
        (best.1 - self.gate_m, best.2)
    }

    /// Where somebody at `p` beside lane `lane` passes the line whose last one stands `end`
    /// metres from the gate, below 0 while it is in the yard: at least `clear` metres to the road's side of it. O(points beside
    /// the lane).
    pub(super) fn passing(&self, p: Vector2, lane: &WayLane, end: f32, clear: f32) -> Vector2 {
        let (s, off) = self.project(p, lane.points.clone());
        let need = self.clear_m(s, end, clear);
        if need <= 0.0 || off >= need {
            return p;
        }
        p + self.to_road(s) * (need - off)
    }

    // `clear` beside the line, less over the lead before the gate and behind its last one.
    fn clear_m(&self, s: f32, end: f32, clear: f32) -> f32 {
        let share = |m: f32| (1.0 + m / LEAD_M).clamp(0.0, 1.0);
        clear * share(s).min(share(end - s))
    }

    /// Which side of the yard's way out the street's way takes: 1 its left, -1 its right.
    pub(super) fn turns(&self, outward: Vector2) -> f32 {
        if left_of(outward).dot(self.point(EPSILON_M).1) < 0.0 { -1.0 } else { 1.0 }
    }
}

// A kept way: whose it is, and the lane, entrance and building revisions it is known to hold at.
struct Kept {
    church: Handle<crate::simulation::buildings::allocator::Building>,
    seen: [u64; 3],
    way: Arc<StreetWay>,
}

/// The ways traced so far.
#[derive(Default)]
pub(crate) struct StreetWays {
    kept: Vec<Kept>,
    /// How often a way was traced, and compared after a change somewhere.
    #[cfg(test)]
    pub(crate) work: [usize; 2],
}

impl StreetWays {
    /// The way of building `church` as kept, if it was needed before. O(ways).
    pub(super) fn known(&self, core: &SimCore, church: usize) -> Option<&Arc<StreetWay>> {
        let church = core.allocator.building_handles.handle(church);
        self.kept.iter().find(|kept| kept.church == church).map(|kept| &kept.way)
    }

    /// The way of building `church` as the world is now. O(ways) while nothing changed.
    pub(super) fn of(&mut self, core: &SimCore, church: usize, yard: &[Vector2]) -> Arc<StreetWay> {
        let handle = core.allocator.building_handles.handle(church);
        let seen = [
            core.transit_network.lane_system.revision(),
            core.allocator.entrance_ref_revision(),
            core.allocator.building_ref_revision(),
        ];
        let at = self.kept.iter().position(|kept| kept.church == handle);
        if let Some(kept) = at.map(|at| &mut self.kept[at]) {
            if kept.seen == seen {
                return kept.way.clone();
            }
            #[cfg(test)]
            {
                self.work[1] += 1;
            }
            if kept.way.stamp == core.street_stamp(church, yard, &kept.way.read) {
                kept.seen = seen;
                return kept.way.clone();
            }
        }
        #[cfg(test)]
        {
            self.work[0] += 1;
        }
        self.kept.retain(|kept| {
            kept.church != handle && core.allocator.building_handles.resolve(kept.church).is_some()
        });
        let way = Arc::new(StreetWay::trace(core, church, yard));
        self.kept.push(Kept { church: handle, seen, way: way.clone() });
        way
    }
}
