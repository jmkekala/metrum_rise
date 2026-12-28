// SPDX-License-Identifier: GPL-3.0-or-later

//! The people of a waiting line, drawn where they stand (`ECON-62`). For the simulation they are
//! inside the building they wait at; here place `k` stands `k` times [`PLACE_SPACING_M`] from its
//! door along the building's own walked way ([`WalkWays`]) up to its kerb point, facing the door.
//! Whoever has no place on the way is not drawn.
//!
//! All of it is read off the state of the moment, so nothing is saved and nothing is remembered:
//!
//! - After a serving the line takes [`STEP_SLOTS`] slots to walk up one place, by the clock.
//! - Who is still walking to the line goes no further than the place it will get: the line's end,
//!   and one place more for each one ahead of it. A walk over the yard from a parking place is
//!   drawn onto the way and along it to that place, in the time the simulated walk to the door
//!   takes.
//! - Whoever else walks the way passes the line [`CLEAR_M`] beside it.
//!
//! Cost a snapshot: O(1) a building somebody waits at or is bound for, to see that the camera
//! does not see its way. With such a way in view, O(1) an agent to find those walking to it, then
//! O(way points) each person drawn on it. The buffers are kept: nothing is allocated once they
//! have grown.
//!
//! [`WalkWays`]: crate::simulation::buildings::allocator::walk_ways::WalkWays

use super::agents::{AgentView, Ride, WalkerPose, ride_of};
use super::{AGENT_SURFACE_CLEARANCE_M, RenderSnapshot};
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::buildings::allocator::walk_ways::{WALK_WAY_POINTS, way_length};
use crate::simulation::core::handles::Handle;
use crate::simulation::core::scheduler::SLOTS_PER_MINUTE;
use crate::simulation::core::wait_line::PLACE_SPACING_M;
use crate::simulation::economy::agents::tick::yard_walk_path;
use crate::simulation::economy::agents::{
    MODE_CAR, TRANSIT_ACCESS_EGRESS, TRANSIT_ACCESS_INGRESS, TRANSIT_IN_BUILDING,
};
use crate::simulation::economy::households::Household;
use crate::simulation::network::lanes::LanePlanarBox;
use godot::prelude::{Vector2, Vector3};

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
// Rounding of a place's distance against the way's length, metres.
const ROUNDING_M: f32 = 1e-3;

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

// The left of `direction` on the ground, seen from above.
fn left_of(direction: Vector2) -> Vector2 {
    Vector2::new(direction.y, -direction.x)
}

/// One line with its way in the camera's view.
pub(super) struct LineInView {
    building: usize,
    way: LineWay,
    // How many stand in it.
    waiting: usize,
    // How far each still is from its place after the last serving, in places: 1 to 0.
    behind: f32,
}

impl LineInView {
    // How far from the door who is at place `k` stands now, metres.
    fn place_m(&self, k: usize) -> f32 {
        (k as f32 + self.behind) * PLACE_SPACING_M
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
}

impl SimCore {
    /// Lists the lines whose way `view` may see into `lines`, in building index order. O(lines).
    pub(super) fn lines_in_view(&self, view: AgentView, lines: &mut Vec<LineInView>) {
        lines.clear();
        for line in self.households.aid_lines.sought() {
            let Some(way) = LineWay::of(&self.allocator, line.church) else {
                continue;
            };
            if view.cut_box(way.bounds(), false).is_some() {
                continue;
            }
            lines.push(LineInView {
                building: line.church,
                way,
                waiting: line.line.len(),
                behind: self.line_behind(line.church),
            });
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
        Some(NearLine { line: at as u32, agent: i as u32, passes: !joins, left_m })
    }

    /// Draws the people of `lines`, and with them the agents of `near` ([`Self::near_line`]),
    /// after the walkers of their buckets. Returns how many it looked at. O(way points) each, and
    /// O(near log near) to order those who join.
    pub(super) fn push_waiting(
        &self,
        view: AgentView,
        lines: &[LineInView],
        near: &mut [NearLine],
        snapshot: &mut RenderSnapshot,
    ) -> usize {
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
            // Where the line ends: its last place with somebody at it.
            let mut end = (line.waiting > 0).then(|| line.place_m(line.waiting - 1));
            for (k, family) in self.line_members(line.building).enumerate() {
                if !line.way.holds(line.place_m(k)) {
                    break;
                }
                seen += 1;
                if let Some(agent) = self.households.shopper_in_line(family, &self.agents) {
                    self.push_standing(view, line, k, agent, snapshot);
                }
            }
            for (ahead, walker) in joining.iter().enumerate() {
                let k = line.waiting + ahead;
                if self.push_joining(view, line, k, walker, snapshot) {
                    end = Some(line.place_m(k));
                }
            }
            for walker in passing {
                self.push_passing(view, line, end, walker.agent as usize, snapshot);
            }
        }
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
        let (at, outward) = point_at(line.way.points(), line.place_m(k));
        self.push_walker(view, i, at, -outward, line.step(k), None, snapshot);
    }

    // `walker`, on its way to place `k` of `line`; whether it stands there already. O(way
    // points), and O(way length) for the search along a yard's walk.
    fn push_joining(
        &self,
        view: AgentView,
        line: &LineInView,
        k: usize,
        walker: &NearLine,
        snapshot: &mut RenderSnapshot,
    ) -> bool {
        let i = walker.agent as usize;
        let place = line.place_m(k);
        let yard = (walker.left_m > 0.0)
            .then(|| yard_walk_path(&self.agents, i, &self.parking))
            .flatten();
        let Some(yard) = yard else {
            if walker.left_m > place {
                self.push_as_walking(view, i, snapshot);
                return false;
            }
            if line.way.holds(place) {
                self.push_standing(view, line, k, i, snapshot);
            }
            return true;
        };
        let drawn = yard_detour(yard.as_slice(), &line.way, place, walker.left_m);
        if let Some((at, forward)) = drawn {
            let step = self.walker_step(i);
            self.push_walker(view, i, at, forward, step, ride_of(&self.agents, i), snapshot);
        }
        false
    }

    // Agent `i` as it walks, moved beside `line` as far as somebody stands there, the last one
    // `end` metres from the door. It keeps right, and who crosses the yard keeps to the side its
    // car stands on. O(way points).
    fn push_passing(
        &self,
        view: AgentView,
        line: &LineInView,
        end: Option<f32>,
        i: usize,
        snapshot: &mut RenderSnapshot,
    ) {
        let here = Vector2::new(self.agents.pos_x[i], self.agents.pos_y[i]);
        let way = line.way.points();
        let (d, off) = project(way, here);
        let clear = end.map_or(0.0, |end| line.way.clear_m(d, end));
        let side = match yard_walk_path(&self.agents, i, &self.parking) {
            Some(yard) => yard_side(yard.as_slice(), way),
            None if self.agents.transit[i] == TRANSIT_ACCESS_EGRESS => -1.0,
            None => 1.0,
        };
        if off * side >= clear {
            self.push_as_walking(view, i, snapshot);
            return;
        }
        let (_, outward) = point_at(way, d);
        let at = beside(way, d, side * clear);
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
        let y = self.get_world_surface_height_internal(at) + AGENT_SURFACE_CLEARANCE_M;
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
        let place = self.households.aid_lines.get(aid.church)?.line.place(family)?;
        let way = LineWay::of(&self.allocator, aid.church)?;
        let d = place as f32 * PLACE_SPACING_M;
        way.holds(d).then(|| point_at(way.points(), d).0)
    }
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
