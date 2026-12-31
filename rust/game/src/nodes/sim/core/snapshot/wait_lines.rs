// SPDX-License-Identifier: GPL-3.0-or-later

//! The people of a waiting line, drawn where they stand (`ECON-62`). For the simulation they are
//! inside the building they wait at; here place `k` stands `k` times [`PLACE_SPACING_M`] from its
//! door along the building's own walked way ([`WalkWays`]) up to its kerb point, facing the door.
//! A line that may outgrow the yard turns onto the sidewalk and goes on along the street
//! ([`StreetWay`]). Whoever has no place on either is not drawn.
//!
//! Nothing is saved. All but the last point is read off the state of the moment:
//!
//! - After a serving the line takes [`STEP_SLOTS`] slots to walk up one place, by the clock.
//! - Who is still walking to the line goes no further than the place it will get: the line's end,
//!   and one place more for each one ahead of it. A walk over the yard from a parking place is
//!   drawn onto the way and along it to that place, in the time the simulated walk to the door
//!   takes.
//! - Whoever else walks the way passes the line [`CLEAR_M`] beside it, on the street at the road's
//!   side. A walker on a lane along the line is found through that lane's bucket. The end of the
//!   line moves on with whoever comes to it, not by a whole place at once ([`reach_m`]), so nobody
//!   who passes there is moved aside in one frame.
//! - Who comes along the line stops at its place on the street. Who comes to the gate from
//!   elsewhere has the line still before it: it is drawn walking along the line to its place at
//!   its own pace, however soon the simulated walk ends. How far it got is remembered from one
//!   snapshot to the next ([`Walk`]); whoever comes into view, or is loaded, stands at its place.
//!
//! Cost a snapshot: O(1) a building somebody waits at or is bound for, to see that the camera
//! does not see its way. With such a way in view, O(1) an agent to find those walking to it, then
//! O(way points) each person drawn on it, O(1) for one who stands on the street. The walkers of the
//! lanes along a line on the street are listed once, and an agent of no such lane costs one
//! compare. The buffers are kept: nothing is allocated once they have grown.
//!
//! [`WalkWays`]: crate::simulation::buildings::allocator::walk_ways::WalkWays

use super::agents::{AgentView, Ride, WalkerPose, ride_of};
use super::street_way::{LEAD_M, MAX_PLACES, StreetWay, StreetWays, TURN_MAX_M};
use super::{AGENT_SURFACE_CLEARANCE_M, RenderSnapshot};
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::buildings::allocator::walk_ways::{WALK_WAY_POINTS, way_length};
use crate::simulation::core::handles::Handle;
use crate::simulation::core::scheduler::SLOTS_PER_MINUTE;
use crate::simulation::core::wait_line::PLACE_SPACING_M;
use crate::simulation::economy::agents::tick::{WALK_PHASE_CYCLES_PER_METER, yard_walk_path};
use crate::simulation::economy::agents::walker_gait::{walker_speed, walker_step_beat};
use crate::simulation::economy::agents::{
    MODE_CAR, TRANSIT_ACCESS_EGRESS, TRANSIT_ACCESS_INGRESS, TRANSIT_IN_BUILDING,
};
use crate::simulation::economy::households::Household;
use crate::simulation::network::lanes::LanePlanarBox;
use godot::prelude::{Vector2, Vector3};
use std::sync::Arc;

// The slots a line takes to walk up one place, or the serving interval when that is shorter: half
// a second at 1x, 1.6 m/s.
const STEP_SLOTS: f64 = 8.0;
// The walk phase at which the feet pass each other; half a cycle on they pass the other way round.
const FEET_PASS_PHASE: f32 = 0.3;
// The whole part of a drawn walk phase is how much the walker stands, of this (the walker shader).
const STAND_PARTS: f32 = 16.0;
// Who passes a line keeps this far from its middle, metres.
const CLEAR_M: f32 = 0.65;
// A walk over the yard turns onto the way once this near it, metres.
const TURN_IN_M: f32 = 2.0;
// The step of the search along a yard's walk for that point, metres.
const TURN_SEARCH_M: f32 = 0.5;
// Where a line on the street ends without anybody in it: before every place.
const NOBODY: f32 = f32::NEG_INFINITY;
// Rounding of a place's distance against the way's length, metres.
const ROUNDING_M: f32 = 1e-3;
// Who comes along the street steps into the line over its last metres before its place.
const STEP_IN_M: f32 = 2.0;
// Over this much of the yard's way before its kerb point walkers turn aside from a line that goes
// on along the street, metres.
const KERB_LEAD_M: f32 = 1.5;

/// A building's walked way, door first and kerb point last; the straight line between the two
/// where it has no paved one.
#[derive(Clone, Copy)]
pub(super) struct LineWay {
    points: [Vector2; WALK_WAY_POINTS],
    count: usize,
    metres: f32,
}

impl LineWay {
    // The way of `building`; `None` without a sidewalk to come from.
    fn of(allocator: &BuildingAllocator, building: usize) -> Option<Self> {
        let entrance = allocator.entrances.get(building)?;
        if allocator.buildings.get(building)?.broken
            || (entrance.foot_lane_fwd == usize::MAX && entrance.foot_lane_bkw == usize::MAX)
        {
            return None;
        }
        let straight = [entrance.door_pos, entrance.curb_pos];
        let way = match allocator.walk_ways.way(building) {
            [] => &straight[..],
            way => way,
        };
        Some(Self::from_points(way))
    }

    fn from_points(way: &[Vector2]) -> Self {
        let mut points = [Vector2::ZERO; WALK_WAY_POINTS];
        points[..way.len()].copy_from_slice(way);
        Self { points, count: way.len(), metres: way_length(way) }
    }

    fn points(&self) -> &[Vector2] {
        &self.points[..self.count]
    }

    // Whether a place `d` metres from the door lies on the way.
    fn holds(&self, d: f32) -> bool {
        d <= self.metres + ROUNDING_M
    }

    // How far from the middle of the way somebody `d` metres from the door passes a line whose
    // last one stands `end` metres from it: the full distance beside the line, nothing a place
    // beyond it and at the kerb point, where the sidewalk's own walk begins.
    fn clear_m(&self, d: f32, end: f32) -> f32 {
        CLEAR_M * ((end + PLACE_SPACING_M).min(self.metres) - d).clamp(0.0, PLACE_SPACING_M)
            / PLACE_SPACING_M
    }

    // The planar box of the way and of those beside it.
    fn bounds(&self) -> LanePlanarBox {
        let far = f32::INFINITY;
        self.points().iter().fold([far, far, -far, -far], |b, p| {
            [
                b[0].min(p.x - CLEAR_M),
                b[1].min(p.y - CLEAR_M),
                b[2].max(p.x + CLEAR_M),
                b[3].max(p.y + CLEAR_M),
            ]
        })
    }
}

// The point `d` metres along `line` and the unit direction of its leg there. O(points).
fn point_at(line: &[Vector2], d: f32) -> (Vector2, Vector2) {
    let mut left = d.max(0.0);
    let mut end = (line.first().copied().unwrap_or(Vector2::ZERO), Vector2::ZERO);
    for w in line.windows(2) {
        let leg = w[0].distance_to(w[1]);
        if leg <= 0.0 {
            continue;
        }
        let along = (w[1] - w[0]) / leg;
        if left <= leg {
            return (w[0] + along * left, along);
        }
        left -= leg;
        end = (w[1], along);
    }
    end
}

// How far along `line` the point of it nearest `p` lies, how far `p` lies from it, positive on the
// left of the line's direction, both metres. O(points).
fn project(line: &[Vector2], p: Vector2) -> (f32, f32) {
    let (mut before, mut best) = (0.0, (f32::INFINITY, 0.0, 0.0));
    for w in line.windows(2) {
        let leg = w[0].distance_to(w[1]);
        if leg <= 0.0 {
            continue;
        }
        let along = (w[1] - w[0]) / leg;
        let d = (p - w[0]).dot(along).clamp(0.0, leg);
        let off = p - (w[0] + along * d);
        let far = off.length();
        if far < best.0 {
            best = (far, before + d, if off.dot(left_of(along)) < 0.0 { -far } else { far });
        }
        before += leg;
    }
    (best.1, best.2)
}

// The point `off` metres to the left of `way`, `d` metres along it: the middle's direction there is
// the chord's round it, so that somebody beside the way comes round a bend without a jump.
// O(points).
fn beside(way: &[Vector2], d: f32, off: f32) -> Vector2 {
    let chord = point_at(way, d + CLEAR_M).0 - point_at(way, (d - CLEAR_M).max(0.0)).0;
    point_at(way, d).0 + left_of(chord.normalized_or_zero()) * off
}

// How far a line reaches with one who comes to its place at `place`, now at `from`, in metres from
// the line's head: to that place for one who is there, short of it by what it has still to walk.
fn reach_m(place: f32, from: f32) -> f32 {
    place - (from - place).max(0.0)
}

// The left of `direction` on the ground, seen from above.
fn left_of(direction: Vector2) -> Vector2 {
    Vector2::new(direction.y, -direction.x)
}

/// One line with its way in the camera's view.
pub(super) struct LineInView {
    building: usize,
    way: LineWay,
    // Its way along the street, when it may need one.
    street: Option<Arc<StreetWay>>,
    // How many stand in it.
    waiting: usize,
    // How far each still is from its place after the last serving, in places: 1 to 0.
    behind: f32,
}

// Where a waiting person stands, the way it faces, and how far from the gate for one on the street.
struct Stand {
    at: Vector2,
    faces: Vector2,
    street_m: Option<f32>,
}

// How far from the gate place `k` of the line of `street` lies, below 0 in the yard.
fn place_from_gate_m(street: &StreetWay, k: usize) -> Option<f32> {
    match k.checked_sub(street.yard_places) {
        Some(on_street) => street.spots.get(on_street).map(|spot| spot.s),
        None => Some(k as f32 * PLACE_SPACING_M - street.turn_m),
    }
}

impl LineInView {
    // Where who is at place `k` stands now; `None` without a place. O(way points) in the yard; on
    // the street O(1), and O(log way points) while the line moves up.
    fn stand(&self, k: usize) -> Option<Stand> {
        let d = self.place_m(k);
        let in_yard = |d: f32| {
            let (at, outward) = point_at(self.way.points(), d);
            Stand { at, faces: -outward, street_m: None }
        };
        let Some(street) = self.street.as_ref().filter(|street| d > street.turn_m + ROUNDING_M) else {
            return self.way.holds(d).then(|| in_yard(d));
        };
        let place = place_from_gate_m(street, k)?;
        if self.behind <= 0.0 {
            let spot = street.spots[k - street.yard_places];
            return Some(Stand { at: spot.at, faces: spot.faces, street_m: Some(place) });
        }
        // Over a mouth between two places it steps in the same time.
        let s = place + (place_from_gate_m(street, k + 1)? - place) * self.behind;
        if s <= 0.0 {
            return Some(in_yard(street.turn_m + s));
        }
        let (at, outward) = street.point(s);
        Some(Stand { at, faces: -outward, street_m: Some(s) })
    }

    // How far from the door the last one in line stands now; a place before the door without
    // anybody, where nobody needs to pass.
    fn end_m(&self) -> f32 {
        self.place_m(self.waiting) - PLACE_SPACING_M
    }

    // How far from the gate somebody `d` metres from the door is on the yard's way, below 0;
    // [`NOBODY`] without a way along the street.
    fn gate_m(&self, d: f32) -> f32 {
        self.street.as_ref().map_or(NOBODY, |street| d - street.turn_m)
    }

    // How far from the door who is at place `k` stands now, metres.
    fn place_m(&self, k: usize) -> f32 {
        (k as f32 + self.behind) * PLACE_SPACING_M
    }

    // The side of the yard's way out away from the street's: 1 its left, -1 its right.
    fn street_side(&self) -> f32 {
        let (_, outward) = point_at(self.way.points(), self.way.metres);
        self.street.as_ref().map_or(-1.0, |street| -street.turns(outward))
    }

    // The drawn walk phase at place `k`: standing, and stepping while the line moves up. The feet
    // pass at each place, the other way round at the next, so one step takes a walker from the
    // pose of its old place into that of the new one.
    fn step(&self, k: usize) -> f32 {
        let phase = FEET_PASS_PHASE + 0.5 * ((k & 1) as f32 - self.behind);
        let stands = 1.0 - (std::f32::consts::PI * self.behind).sin().max(0.0);
        (stands * STAND_PARTS).floor() + phase.rem_euclid(1.0).min(0.999)
    }
}

/// An agent on the way of a line in view, or about to join that line.
#[derive(Clone, Copy)]
pub(super) struct NearLine {
    // The line's index among those in view.
    line: u32,
    agent: u32,
    // Whether it only passes; else it joins the line, `left_m` metres of its walk on.
    passes: bool,
    left_m: f32,
    // The way's lane it walks on, for one on the street.
    lane: Option<u32>,
}

/// A walker on a lane along a line on the street.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct StreetWalker {
    pub(super) agent: u32,
    passes: bool,
    line: u32,
    lane: u32,
}

// How far somebody bound for a place on the street has come, as last drawn.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Walk {
    // The church, and the agent by its drawn identity: indices move.
    church: u64,
    render_id: u64,
    // Metres from the gate, and to the road's side of the line.
    s: f32,
    off: f32,
    pub(crate) at: Vector2,
}

/// What the lines have on the street: their ways, who walks beside them, and who has not come to
/// its place yet.
#[derive(Default)]
pub(crate) struct StreetLines {
    pub(crate) ways: StreetWays,
    // In agent order.
    walkers: Vec<StreetWalker>,
    // By drawn identity: the last snapshot's, and this one's while it is built.
    walks: Vec<Walk>,
    next: Vec<Walk>,
    // The churches whose line the last snapshot had in view, and its time.
    seen: Vec<u64>,
    time: f32,
}

impl StreetLines {
    /// The listed walkers from agent `first` on, in agent order. O(log walkers).
    pub(super) fn walkers_from(&self, first: usize) -> impl Iterator<Item = &StreetWalker> {
        self.walkers[self.walkers.partition_point(|w| (w.agent as usize) < first)..].iter()
    }

    // Who the last snapshot drew on the way to its place at `church`. O(log walks).
    fn walk_of(&self, church: u64, render_id: u64) -> Option<&Walk> {
        let at = self.walks.binary_search_by_key(&render_id, |walk| walk.render_id).ok()?;
        Some(&self.walks[at]).filter(|walk| walk.church == church)
    }
}

impl SimCore {
    /// Lists the lines whose way `view` may see into `lines`, in building index order, and those
    /// who walk along them on the street into `on_street`. O(lines + walkers of those lanes).
    pub(super) fn lines_in_view(
        &self,
        view: AgentView,
        lines: &mut Vec<LineInView>,
        on_street: &mut StreetLines,
    ) {
        lines.clear();
        on_street.walkers.clear();
        for line in self.households.aid_lines.sought() {
            let Some(way) = LineWay::of(&self.allocator, line.church) else {
                continue;
            };
            let bound = self.households.aid_lines.bound(line.church) as usize;
            let street = self.street_of(line.church, &way, bound, view, &mut on_street.ways);
            let on_it = street.as_ref().and_then(|street| {
                street.bounds((bound + 1).saturating_sub(street.yard_places))
            });
            let bounds = on_it.map_or(way.bounds(), |b| wider(way.bounds(), b));
            if view.cut_box(bounds, false).is_some() {
                continue;
            }
            if let Some(street) = &street {
                self.list_street_walkers(lines.len(), line.church, street, bound, on_street);
            }
            lines.push(LineInView {
                building: line.church,
                way,
                street,
                waiting: line.line.len(),
                behind: self.line_behind(line.church),
            });
        }
    }

    // The way along the street of the line of `church`, whose way in the yard is `way`, when
    // `bound` families may outgrow that and `view` may see so far. O(1) while nothing changed.
    fn street_of(
        &self,
        church: usize,
        way: &LineWay,
        bound: usize,
        view: AgentView,
        ways: &mut StreetWays,
    ) -> Option<Arc<StreetWay>> {
        let fits = ((way.metres - TURN_MAX_M).max(0.0) / PLACE_SPACING_M) as usize + 1;
        if bound <= fits {
            return None;
        }
        // Before it is known the line may lead anywhere so far from the gate.
        let reach = (bound.min(MAX_PLACES) - fits + 1) as f32 * PLACE_SPACING_M;
        let [x0, z0, x1, z1] = way.bounds();
        if ways.known(self, church).is_none()
            && view.cut_box([x0 - reach, z0 - reach, x1 + reach, z1 + reach], false).is_some()
        {
            return None;
        }
        Some(ways.of(self, church, way.points())).filter(|street| !street.spots.is_empty())
    }

    // Lists the walkers on the lanes beside the first `bound` places of `street`, the way of line
    // `line`: those who come to join it, and all others. An agent beside two lines belongs to the
    // one it joins, else to the first. O(those lanes' walkers).
    fn list_street_walkers(
        &self,
        line: usize,
        church: usize,
        street: &StreetWay,
        bound: usize,
        on_street: &mut StreetLines,
    ) {
        let a = &self.agents;
        if !a.lane_bucket_snapshot_valid {
            return;
        }
        let last = (bound.saturating_sub(street.yard_places)).min(street.spots.len() - 1);
        let end = street.spots[last].s + LEAD_M;
        for (at, lane) in street.lanes.iter().enumerate() {
            if street.starts_m(lane) > end {
                break;
            }
            for &(_, i, _) in a.lane_buckets.get(lane.lane).into_iter().flatten() {
                if i >= a.len() || a.transit_mode[i] == MODE_CAR || self.is_taxi_rider(i) {
                    continue;
                }
                let joins = lane.approaches
                    && a.target_building[i] == church
                    && self.households.joins_line_of(church, i, a);
                on_street.walkers.push(StreetWalker {
                    agent: i as u32,
                    passes: !joins,
                    line: line as u32,
                    lane: at as u32,
                });
            }
        }
        on_street.walkers.sort_unstable();
        on_street.walkers.dedup_by_key(|walker| walker.agent);
    }

    /// `walker` with its line, how far it has to go from its simulated place. O(points of its
    /// lane).
    pub(super) fn near_line_on_street(&self, walker: &StreetWalker, lines: &[LineInView]) -> NearLine {
        let line = &lines[walker.line as usize];
        let i = walker.agent as usize;
        let left_m = line.street.as_ref().filter(|_| !walker.passes).map_or(0.0, |street| {
            let here = Vector2::new(self.agents.pos_x[i], self.agents.pos_y[i]);
            let lane = &street.lanes[walker.lane as usize];
            line.way.metres + street.project(here, lane.points.clone()).0.max(0.0)
        });
        NearLine {
            line: walker.line,
            agent: walker.agent,
            passes: walker.passes,
            left_m,
            lane: Some(walker.lane),
        }
    }

    // How far the line of `building` still is behind its last serving, 1 to 0. O(log lines).
    fn line_behind(&self, building: usize) -> f32 {
        let Some((turn, interval)) = self.households.last_aid_turn(building, &self.allocator) else {
            return 0.0;
        };
        let now = self.time.absolute_slot();
        let minute = self.time.time_elapsed / self.time.seconds_per_minute();
        let since = now.saturating_sub(turn) as f64 + (minute * SLOTS_PER_MINUTE as f64).fract();
        (1.0 - since / STEP_SLOTS.min(interval.max(1) as f64)).clamp(0.0, 1.0) as f32
    }

    /// Whether agent `i` is drawn with one of `lines`, and how: `None` without one. O(log lines),
    /// and O(way points) for one that walks to a line.
    pub(super) fn near_line(&self, i: usize, lines: &[LineInView]) -> Option<NearLine> {
        if lines.is_empty() {
            return None;
        }
        let a = &self.agents;
        let indoors = a.transit[i] == TRANSIT_IN_BUILDING;
        let building = match a.transit[i] {
            TRANSIT_IN_BUILDING | TRANSIT_ACCESS_EGRESS => a.current_building[i],
            TRANSIT_ACCESS_INGRESS => a.target_building[i],
            _ => return None,
        };
        let at = lines.binary_search_by_key(&building, |line| line.building).ok()?;
        if (!indoors && a.transit_mode[i] == MODE_CAR) || self.is_taxi_rider(i) {
            return None;
        }
        let joins = a.transit[i] != TRANSIT_ACCESS_EGRESS
            && self.households.joins_line_of(building, i, a);
        if indoors && !joins {
            return None;
        }
        let here = Vector2::new(a.pos_x[i], a.pos_y[i]);
        let left_m = if indoors || !joins {
            0.0
        } else if let Some(yard) = yard_walk_path(a, i, &self.parking) {
            way_length(yard.as_slice()) - project(yard.as_slice(), here).0
        } else {
            // On the way, or beyond its kerb point, still between the sidewalk's middle and it.
            let way = &lines[at].way;
            let (d, off) = project(way.points(), here);
            if d >= way.metres { d + off.abs() } else { d }
        };
        Some(NearLine { line: at as u32, agent: i as u32, passes: !joins, left_m, lane: None })
    }

    /// Draws the people of `lines`, and with them the agents of `near` ([`Self::near_line`]),
    /// after the walkers of their buckets. Returns how many it looked at. O(way points) each, and
    /// O(near log near) to order those who join.
    pub(super) fn push_waiting(
        &self,
        view: AgentView,
        lines: &[LineInView],
        near: &mut [NearLine],
        on_street: &mut StreetLines,
        snapshot: &mut RenderSnapshot,
    ) -> usize {
        // After a load or a pause of the drawing nobody is on the way.
        let passed_s = self.agents.sim_time - on_street.time;
        if passed_s < 0.0 {
            on_street.walks.clear();
            on_street.seen.clear();
        }
        on_street.next.clear();
        near.sort_unstable_by(|a, b| {
            (a.line, a.passes).cmp(&(b.line, b.passes))
                .then(a.left_m.total_cmp(&b.left_m))
                .then(a.agent.cmp(&b.agent))
        });
        let (mut rest, mut seen) = (&near[..], near.len());
        for (at, line) in lines.iter().enumerate() {
            let (of_line, others) = rest.split_at(rest.partition_point(|n| n.line as usize == at));
            rest = others;
            let (joining, passing) = of_line.split_at(of_line.partition_point(|n| !n.passes));
            // How far the line reaches, from the door and from the gate, with those who come to it.
            let (mut end, mut street_end) = (line.end_m(), NOBODY);
            let church = self.allocator.building_handles.handle(line.building).to_bits();
            let to_street = StreetEntry {
                church,
                passed_s: passed_s.max(0.0),
                was_in_view: on_street.seen.binary_search(&church).is_ok(),
            };
            for (k, family) in self.line_members(line.building).enumerate() {
                let Some(stand) = line.stand(k) else {
                    break;
                };
                seen += 1;
                let place = stand.street_m.unwrap_or_else(|| line.gate_m(line.place_m(k)));
                let Some(agent) = self.households.shopper_in_line(family, &self.agents) else {
                    street_end = street_end.max(place);
                    continue;
                };
                if stand.street_m.is_some() && !on_street.walks.is_empty() {
                    let waits = Bound { agent, k, comes: None, may_start: false };
                    let s = self.push_to_street(view, line, &to_street, waits, on_street, snapshot);
                    street_end = street_end.max(s);
                } else {
                    street_end = street_end.max(place);
                    self.push_standing(view, line, k, agent, snapshot);
                }
            }
            for (ahead, walker) in joining.iter().enumerate() {
                let k = line.waiting + ahead;
                if line.street.is_some() && (walker.lane.is_some() || !self.in_yard(line, k)) {
                    let reach = self.push_joining_street(
                        view, line, &to_street, k, walker, street_end, on_street, snapshot,
                    );
                    street_end = street_end.max(reach);
                } else {
                    self.push_joining(view, line, k, walker, snapshot);
                }
                if self.in_yard(line, k) {
                    let reach = reach_m(line.place_m(k), walker.left_m);
                    end = end.max(reach);
                    street_end = street_end.max(line.gate_m(reach));
                }
            }
            for walker in passing {
                let i = walker.agent as usize;
                match (&line.street, walker.lane) {
                    (Some(street), Some(lane)) => {
                        self.push_passing_street(view, street, lane, street_end, i, snapshot);
                    }
                    _ => self.push_passing(view, line, end, street_end, i, snapshot),
                }
            }
        }
        if !self.agents.lane_bucket_snapshot_valid {
            // Until the next tick lists the lanes' walkers again, those on the way keep theirs.
            let StreetLines { walks, next, .. } = on_street;
            let drawn = next.len();
            for old in walks.iter() {
                if !next[..drawn].iter().any(|walk| walk.render_id == old.render_id) {
                    next.push(*old);
                }
            }
        }
        std::mem::swap(&mut on_street.walks, &mut on_street.next);
        on_street.walks.sort_unstable_by_key(|walk| walk.render_id);
        on_street.seen.clear();
        on_street.seen.extend(
            lines.iter().map(|line| self.allocator.building_handles.handle(line.building).to_bits()),
        );
        on_street.seen.sort_unstable();
        on_street.time = self.agents.sim_time;
        seen
    }

    // The families of the line of `building`, in order.
    fn line_members(&self, building: usize) -> impl Iterator<Item = Handle<Household>> + '_ {
        let line = self.households.aid_lines.get(building);
        line.into_iter().flat_map(|line| line.line.iter()).map(|(family, _)| family)
    }

    // Agent `i` at place `k` of `line`, facing the door. O(way points).
    fn push_standing(
        &self,
        view: AgentView,
        line: &LineInView,
        k: usize,
        i: usize,
        snapshot: &mut RenderSnapshot,
    ) {
        if let Some(Stand { at, faces, .. }) = line.stand(k) {
            self.push_walker(view, i, at, faces, line.step(k), None, snapshot);
        }
    }

    // Whether place `k` of `line` lies in the yard.
    fn in_yard(&self, line: &LineInView, k: usize) -> bool {
        line.street.as_ref().is_none_or(|street| k < street.yard_places)
    }

    // `who` on its way to its place on the street, or there: as far on from where it was last
    // drawn as it walks meanwhile, at the road's side of the line but for the last step. Returns
    // how far from the gate it is now. O(way points).
    fn push_to_street(
        &self,
        view: AgentView,
        line: &LineInView,
        entry: &StreetEntry,
        who: Bound,
        on_street: &mut StreetLines,
        snapshot: &mut RenderSnapshot,
    ) -> f32 {
        let Bound { agent: i, k, comes, may_start } = who;
        let (Some(street), Some(stand)) = (&line.street, line.stand(k)) else {
            return NOBODY;
        };
        let place = stand.street_m.unwrap_or(0.0);
        let render_id = self.agents.render_id[i];
        let old = on_street.walk_of(entry.church, render_id).copied();
        let start = match (old, comes) {
            (Some(walk), _) => (walk.s, walk.off),
            (None, Some(from)) if from.0 < place && may_start => from,
            _ => (place, 0.0),
        };
        let seed = self.agents.schedule_seed[i];
        let step = walker_speed(seed) * entry.passed_s;
        // The line comes to meet it; else it walks on.
        let s = if start.0 >= place { place } else { (start.0 + step).min(place) };
        let aside = CLEAR_M * ((place - s) / PLACE_SPACING_M).clamp(0.0, 1.0);
        let off = start.1 + (aside - start.1).clamp(-step, step);
        let stands = s == place && off < ROUNDING_M;
        // Who waits in line and has come to its place needs no more thought.
        let settled = stands && comes.is_none();
        let at = if stands { stand.at } else { street.beside(s, off) };
        if !settled {
            on_street.next.push(Walk { church: entry.church, render_id, s, off, at });
        }
        if stands {
            self.push_walker(view, i, at, stand.faces, line.step(k), None, snapshot);
            return s;
        }
        // A step or two back it takes without turning round.
        let faces = if place - s > 1.5 * PLACE_SPACING_M { street.point(s).1 } else { stand.faces };
        let phase = s * WALK_PHASE_CYCLES_PER_METER + walker_step_beat(seed);
        self.push_walker(view, i, at, faces, phase.rem_euclid(1.0).min(0.999), None, snapshot);
        s
    }

    // `walker`, bound for place `k` of `line`, which it comes to along the street or which lies
    // there. The line before it ends `end` metres from the gate; returns how far it reaches on the
    // street with this one.
    #[allow(clippy::too_many_arguments)]
    fn push_joining_street(
        &self,
        view: AgentView,
        line: &LineInView,
        entry: &StreetEntry,
        k: usize,
        walker: &NearLine,
        end: f32,
        on_street: &mut StreetLines,
        snapshot: &mut RenderSnapshot,
    ) -> f32 {
        let i = walker.agent as usize;
        let Some(street) = &line.street else { return NOBODY };
        let place = line.stand(k).filter(|_| !self.in_yard(line, k));
        let place = place.map(|stand| stand.street_m.unwrap_or(0.0));
        let gate = || {
            let kerb = line.way.points[line.way.count - 1];
            let near = street.lanes.first().map_or(0..0, |lane| lane.points.clone());
            let (s, off) = street.project(kerb, near);
            (s, off.max(CLEAR_M))
        };
        let Some(lane) = walker.lane else {
            let yard = (walker.left_m > 0.0)
                .then(|| yard_walk_path(&self.agents, i, &self.parking))
                .flatten();
            if let Some(yard) = yard {
                // Over the yard to the gate; from there along the line once that walk is done.
                let kerb_m = line.way.metres;
                let past = kerb_m + 2.0 * PLACE_SPACING_M;
                let drawn = yard_detour(yard.as_slice(), &line.way, past, walker.left_m);
                if let Some((at, forward)) = drawn {
                    let (d, _) = project(line.way.points(), at);
                    let at = at + self.kerb_shift(line, d, 0.0);
                    let ride = ride_of(&self.agents, i);
                    self.push_walker(view, i, at, forward, self.walker_step(i), ride, snapshot);
                }
                let (s, off) = gate();
                let render_id = self.agents.render_id[i];
                let at = street.beside(s, off);
                on_street.next.push(Walk { church: entry.church, render_id, s, off, at });
                return place.map_or(NOBODY, |place| s.min(place) - walker.left_m);
            }
            if place.is_none() {
                return NOBODY;
            }
            let who = Bound { agent: i, k, comes: Some(gate()), may_start: entry.was_in_view };
            return self.push_to_street(view, line, entry, who, on_street, snapshot);
        };
        let Ok(posed) = self.pose_agent(i, view) else { return NOBODY };
        let points = street.lanes[lane as usize].points.clone();
        let (s, off) = street.project(posed.ground(), points);
        let Some(place) = place else {
            // Its place is in the yard, or there is none: it goes on to the gate.
            self.push_passing_street(view, street, lane, end, i, snapshot);
            return NOBODY;
        };
        let been = on_street.walk_of(entry.church, self.agents.render_id[i]);
        if s > place && been.is_none_or(|walk| walk.s >= place) {
            let off = off * ((s - place) / STEP_IN_M).min(1.0);
            let at = street.beside(s, off);
            let render_id = self.agents.render_id[i];
            on_street.next.push(Walk { church: entry.church, render_id, s, off, at });
            posed.moved_to(at).push_walker(snapshot);
            return reach_m(place, s);
        }
        let who = Bound { agent: i, k, comes: Some((s, off)), may_start: entry.was_in_view };
        self.push_to_street(view, line, entry, who, on_street, snapshot)
    }

    // Agent `i` on lane `lane` of `street`, moved to the road's side of the line as far as that
    // stands beside it, the last one `end` metres from the gate. O(points beside the lane).
    fn push_passing_street(
        &self,
        view: AgentView,
        street: &StreetWay,
        lane: u32,
        end: f32,
        i: usize,
        snapshot: &mut RenderSnapshot,
    ) {
        let Ok(posed) = self.pose_agent(i, view) else { return };
        let here = posed.ground();
        let at = street.passing(here, &street.lanes[lane as usize], end, CLEAR_M);
        posed.moved_to(at).push_walker(snapshot);
    }

    // How far somebody on the yard's way, `d` metres from the door, is drawn beside it as it comes
    // to the kerb point, for a line that stands on the street up to `end`: at the kerb point where
    // the sidewalk's own walkers are drawn. O(points at the gate).
    fn kerb_shift(&self, line: &LineInView, d: f32, end: f32) -> Vector2 {
        let Some((street, lane)) =
            line.street.as_ref().and_then(|street| Some((street, street.lanes.first()?)))
        else {
            return Vector2::ZERO;
        };
        let kerb = line.way.points[line.way.count - 1];
        let share = (1.0 - (line.way.metres - d) / KERB_LEAD_M).clamp(0.0, 1.0);
        (street.passing(kerb, lane, end, CLEAR_M) - kerb) * share
    }

    // `walker`, on its way to place `k` of `line` or there already. O(way points), and O(way
    // length) for the search along a yard's walk.
    fn push_joining(
        &self,
        view: AgentView,
        line: &LineInView,
        k: usize,
        walker: &NearLine,
        snapshot: &mut RenderSnapshot,
    ) {
        let i = walker.agent as usize;
        let place = line.place_m(k);
        let yard = (walker.left_m > 0.0)
            .then(|| yard_walk_path(&self.agents, i, &self.parking))
            .flatten();
        let Some(yard) = yard else {
            if walker.left_m > place {
                self.push_as_walking(view, i, snapshot);
            } else if line.way.holds(place) {
                self.push_standing(view, line, k, i, snapshot);
            }
            return;
        };
        let drawn = yard_detour(yard.as_slice(), &line.way, place, walker.left_m);
        if let Some((at, forward)) = drawn {
            let step = self.walker_step(i);
            self.push_walker(view, i, at, forward, step, ride_of(&self.agents, i), snapshot);
        }
    }

    // Agent `i` as it walks, moved beside `line` as far as that reaches, `end` metres from the
    // door. It keeps right, and who crosses the yard keeps to the side its car stands on; with a
    // line that goes on along the street, `street_end` metres far, it keeps to the side away from
    // there. O(way points).
    #[allow(clippy::too_many_arguments)]
    fn push_passing(
        &self,
        view: AgentView,
        line: &LineInView,
        end: f32,
        street_end: f32,
        i: usize,
        snapshot: &mut RenderSnapshot,
    ) {
        let here = Vector2::new(self.agents.pos_x[i], self.agents.pos_y[i]);
        let way = line.way.points();
        let (d, off) = project(way, here);
        let clear = line.way.clear_m(d, end);
        let side = match yard_walk_path(&self.agents, i, &self.parking) {
            Some(yard) => yard_side(yard.as_slice(), way),
            None if line.street.is_some() => line.street_side(),
            None if self.agents.transit[i] == TRANSIT_ACCESS_EGRESS => -1.0,
            None => 1.0,
        };
        let shift = self.kerb_shift(line, d, street_end);
        let walks = off * side >= clear;
        if walks && shift == Vector2::ZERO {
            self.push_as_walking(view, i, snapshot);
            return;
        }
        let (_, outward) = point_at(way, d);
        let at = shift + if walks { here } else { beside(way, d, side * clear) };
        let forward = super::access_phase_direction(self, i, here.x, here.y)
            .map_or(outward, |f| Vector2::new(f.x, f.z));
        self.push_walker(view, i, at, forward, self.walker_step(i), ride_of(&self.agents, i), snapshot);
    }

    fn push_as_walking(&self, view: AgentView, i: usize, snapshot: &mut RenderSnapshot) {
        if let Ok(agent) = self.pose_agent(i, view) {
            agent.push_walker(snapshot);
        }
    }

    // Walker `i` at `at` on the ground, facing `forward`, unless the view cuts it.
    #[allow(clippy::too_many_arguments)]
    fn push_walker(
        &self,
        view: AgentView,
        i: usize,
        at: Vector2,
        forward: Vector2,
        step: f32,
        ride: Option<Ride>,
        snapshot: &mut RenderSnapshot,
    ) {
        let y = self.walker_ground_y(i, at) + AGENT_SURFACE_CLEARANCE_M;
        if view.cut_point(at.x, Some(y), at.y, false).is_some() {
            return;
        }
        let pose = WalkerPose {
            at: Vector3::new(at.x, y, at.y),
            forward: Some(Vector3::new(forward.x, 0.0, forward.y)),
            step,
            ride,
        };
        self.walker_instance(i, pose, view).push_walker(snapshot);
    }

    /// Where agent `i` is drawn while it stands in a line; `None` when it stands in none, or has
    /// no place on the way. O(its place).
    pub(crate) fn waiting_spot(&self, i: usize) -> Option<Vector2> {
        let hid = self.agents.household_id[i];
        let aid = &self.households.households.get(hid)?.food_aid;
        let family = self.households.handles.handle(hid);
        if !aid.in_line || self.households.shopper_in_line(family, &self.agents) != Some(i) {
            return None;
        }
        let k = self.households.aid_lines.get(aid.church)?.line.place(family)?;
        let way = LineWay::of(&self.allocator, aid.church)?;
        let on_street = &self.snapshot_agent_scratch.street;
        let church = self.allocator.building_handles.handle(aid.church).to_bits();
        if let Some(walk) = on_street.walk_of(church, self.agents.render_id[i]) {
            return Some(walk.at);
        }
        let street = on_street.ways.known(self, aid.church);
        let street = street.filter(|street| !street.spots.is_empty()).cloned();
        LineInView { building: aid.church, way, street, waiting: k + 1, behind: 0.0 }
            .stand(k)
            .map(|stand| stand.at)
    }
}

// Those bound for the street of one line: the church, the time since the last snapshot, and whether
// that had the line in view.
struct StreetEntry {
    church: u64,
    passed_s: f32,
    was_in_view: bool,
}

// Somebody bound for place `k` on the street: where along the line it comes from, for one not in
// line yet, and whether it is to be seen walking from there.
struct Bound {
    agent: usize,
    k: usize,
    comes: Option<(f32, f32)>,
    may_start: bool,
}

// The planar box round both.
fn wider(a: LanePlanarBox, b: LanePlanarBox) -> LanePlanarBox {
    [
        a[0].min(b[0] - CLEAR_M),
        a[1].min(b[1] - CLEAR_M),
        a[2].max(b[2] + CLEAR_M),
        a[3].max(b[3] + CLEAR_M),
    ]
}

// The side of `way` on which the walk `yard` between a parking place and the door has the place:
// 1 for the left of the way out, else -1.
fn yard_side(yard: &[Vector2], way: &[Vector2]) -> f32 {
    let far = |p: &&Vector2| project(way, **p).1.abs();
    let place = yard.first().into_iter().chain(yard.last()).max_by(|a, b| far(a).total_cmp(&far(b)));
    if place.is_some_and(|&p| project(way, p).1 < 0.0) { -1.0 } else { 1.0 }
}

// Where a walker with `left_m` metres to go of its walk `yard` from a parking place to the door is
// drawn on its way to the place `place` metres along `way`, and where it faces: along `yard` until
// it is near the way, onto it, then along it beside those who wait, all of it in proportion to the
// walk it makes. `None` once that takes it past the way's end. O(points x way length).
fn yard_detour(yard: &[Vector2], way: &LineWay, place: f32, left_m: f32) -> Option<(Vector2, Vector2)> {
    let total = way_length(yard);
    let mut turn = 0.0;
    while turn < total && project(way.points(), point_at(yard, turn).0).1.abs() > TURN_IN_M {
        turn += TURN_SEARCH_M;
    }
    let turn = turn.min(total);
    let (from, _) = point_at(yard, turn);
    let (joins, _) = project(way.points(), from);
    let side = yard_side(yard, way.points());
    let end = place - PLACE_SPACING_M;
    let passing = |d: f32| {
        let clear = if end < 0.0 { 0.0 } else { way.clear_m(d, end) };
        beside(way.points(), d, side * clear)
    };
    let onto = passing(joins);
    let across = from.distance_to(onto);
    let last = place.min(way.metres);
    let all = turn + across + (last - joins).abs();
    let walked = (1.0 - left_m / total.max(f32::EPSILON)).clamp(0.0, 1.0) * all;
    if walked <= turn {
        return Some(point_at(yard, walked));
    }
    if walked <= turn + across {
        let forward = (onto - from) / across;
        return Some((from + forward * (walked - turn), forward));
    }
    if walked + ROUNDING_M >= all && !way.holds(place) {
        return None;
    }
    let gone = walked - turn - across;
    let inward = last < joins;
    let d = if inward { joins - gone } else { joins + gone };
    let (_, outward) = point_at(way.points(), d);
    Some((passing(d), if inward { -outward } else { outward }))
}

#[cfg(test)]
#[path = "wait_lines_tests.rs"]
mod tests;
