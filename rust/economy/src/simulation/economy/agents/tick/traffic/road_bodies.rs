// SPDX-License-Identifier: GPL-3.0-or-later

//! External road users: the player's vehicle and scene, published by drive mode. Project once per
//! tick through the road R-tree, then read the same sorted spans on all workers.

mod siren;

use super::{connector_turn_speed, lane_entry_slot_clear, occupied, occupancy::{LaneBody, ring_entry_clear}, tail::TailRule};
use crate::config::{IDM_S_MIN, LANE_WIDTH};
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::agents::{AgentSystem, LaneEntry, TRANSIT_NETWORK};
use crate::simulation::network::{TransitNetwork, graph::RegionGraph};
use crate::simulation::network::lanes::{Lane, LaneType, LaneSystem, geometry::agent_lane_position};
use godot::prelude::{Vector2, Vector3};

/// An oriented road vehicle moved by a controller outside the agent tick.
#[derive(Clone, Copy, Debug)]
pub struct RoadBody {
    /// Stable vehicle id, also used to ignore the caller in gap queries.
    pub id: u32,
    /// Centre of the vehicle in world metres.
    pub pos: Vector3,
    /// Unit forward vector in the XZ plane.
    pub dir: Vector2,
    /// Distance from the centre to either bumper in metres.
    pub half_length: f32,
    /// Distance from the centre to either side in metres.
    pub half_width: f32,
    /// Forward speed in metres per second.
    pub speed: f32,
    /// Whether the vehicle requests emergency priority.
    pub siren: bool,
}

#[derive(Clone, Copy)]
struct Span {
    lane: usize,
    body: RoadBody,
    d: f32,
    half: f32,
    side: f32,
    width: f32,
    along: f32,
}

impl Span {
    fn project(body: RoadBody, lane: &Lane, id: usize) -> Option<Self> {
        if lane.lane_type != LaneType::Vehicle || lane.geometry.len() < 2 {
            return None;
        }
        let point = Vector2::new(body.pos.x, body.pos.z);
        let d = BuildingAllocator::project_point_to_polyline_s(&lane.geometry, point);
        let p = agent_lane_position(lane, d, None)?;
        if (p.y - body.pos.y).abs() > 2. {
            return None;
        }
        let chord = agent_lane_position(lane, d + 0.1, None)?
            - agent_lane_position(lane, d - 0.1, None)?;
        let dir = Vector2::new(chord.x, chord.z).try_normalized()?;
        let delta = point - Vector2::new(p.x, p.z);
        let along = dir.dot(body.dir);
        let across = dir.cross(body.dir).abs();
        let half = along.abs() * body.half_length + across * body.half_width;
        let width = across * body.half_length + along.abs() * body.half_width;
        let side = dir.cross(delta);
        let d = d + dir.dot(delta);
        if d + half < 0. || d - half > lane.length || side.abs() > width + LANE_WIDTH * 0.5 {
            return None;
        }
        Some(Self { lane: id, body, d, half, side, width, along })
    }

    fn blocks(self, offset: f32) -> bool {
        (self.side - offset).abs() < self.width + 1.05
    }

    // Of two that overlap, as after a join, the one whose middle is ahead goes first: each would
    // wait for the other for ever otherwise.
    fn gap(self, d: f32, half: f32) -> f32 {
        if self.d + self.half <= d - half || self.d < d {
            return f32::MAX;
        }
        (self.d - self.half - d - half).max(0.)
    }
}

// A service vehicle stops this far before a stop line at the least, metres: a line nearer to its
// front, or under it, is one it was past already when the line came.
const PAST_LINE_M: f32 = 0.25;

// Free metres before a service vehicle's front to the next car of `bucket`, or to the next stop line
// of one that waits to join (`join_hold`) that its front is not past: it waits for the vehicle to
// be gone from its slot, so the vehicle goes on (`TRAFFIC-59`), as a car across the line does.
// O(log cars + lines under the vehicle).
fn cars_ahead(bucket: &[LaneEntry], d: f32, half: f32) -> f32 {
    let at = bucket.partition_point(|entry| entry.0 < d);
    (bucket[at..].iter())
        .find(|&&(x, _, h)| h > 0. || x - d - half >= PAST_LINE_M)
        .map_or(f32::MAX, |&(x, _, h)| (x - d - h - half).max(0.))
}

// A car leaves its yard only when a body on the lane is this far away in time, seconds.
const JOIN_S: f32 = 2.5;
// Metres of a lane's start that a car needs free to leave the junction.
const CLEAR_MOUTH_M: f32 = 6.;

/// Transient input and reusable traffic projection buffers.
#[derive(Default)]
pub(crate) struct RoadBodies {
    bodies: Vec<RoadBody>,
    spans: Vec<Span>,
    passes: Vec<Pass>,
    guards: Vec<(usize, f32, f32)>,
    // Stretches of lanes that vehicles outside the agent tick pass others in.
    held: Vec<(usize, f32, f32)>,
    // The turns that service vehicles are on (`hold_turns`), sorted.
    turns: Vec<usize>,
    dirty: bool,
    sirens: siren::Sirens,
}

impl RoadBodies {
    fn on(&self, lane: usize) -> &[Span] {
        let start = self.spans.partition_point(|s| s.lane < lane);
        let rest = &self.spans[start..];
        &rest[..rest.partition_point(|s| s.lane == lane)]
    }

    fn project(&mut self, network: &TransitNetwork, graph: &RegionGraph) {
        let spans = &mut self.spans;
        spans.clear();
        let ls = &network.lane_system;
        for &body in self.bodies.iter() {
            // Edge envelopes contain the centreline. Include the farthest
            // lane on an eight-lane road and the junction mouth.
            let extent = Vector3::splat(32. + body.half_length + body.half_width);
            graph.visit_edges_near_aabb(body.pos - extent, body.pos + extent, |edge| {
                let Some(ids) = ls.edge_lanes.get(&edge) else { return };
                for &id in ids {
                    let lane = &ls.lanes[id];
                    if lane.lane_type != LaneType::Vehicle {
                        continue;
                    }
                    if let Some(span) = Span::project(body, lane, id) {
                        spans.push(span);
                    }
                    for &turn in &lane.next_lanes {
                        let connector = &ls.lanes[turn];
                        if connector.edge_id == usize::MAX
                            && let Some(span) = Span::project(body, connector, turn)
                        {
                            spans.push(span);
                        }
                    }
                }
            });
        }
        spans.sort_unstable_by(|a, b| a.lane.cmp(&b.lane)
            .then_with(|| a.d.total_cmp(&b.d)).then(a.body.id.cmp(&b.body.id)));
        self.dirty = false;
    }

    /// Whether a vehicle of half length `half` may join `lane` at `d`: no body stands there or
    /// reaches the place within `JOIN_S`.
    pub(crate) fn join_clear(&self, lane: usize, d: f32, half: f32) -> bool {
        self.on(lane).iter().filter(|s| s.blocks(0.)).all(|s| {
            let room = s.half + half + IDM_S_MIN;
            let comes = if s.d < d { s.along.max(0.) * s.body.speed * JOIN_S } else { 0. };
            (s.d - d).abs() >= room + comes
        })
    }

    /// Whether a vehicle of half length `half` that waits off the road may join `lane` at `d`:
    /// [`Self::join_clear`], and nobody passes a body through that stretch of the lane. Whoever
    /// passes goes first (`TRAFFIC-59`): in front of it the two would wait for each other for good.
    /// O(log guards + spans of the lane).
    pub(crate) fn may_join(&self, lane: usize, d: f32, half: f32) -> bool {
        self.guard(lane).is_none_or(|(start, end)| d + half < start || d - half > end)
            && self.join_clear(lane, d, half)
    }

    /// The rear of a car on its way past a body that has still to pass, or to turn in at, the stop
    /// line `line` of one that waits to join `lane`: it is let through (`TRAFFIC-59`). O(log passes).
    pub(crate) fn passer_before(&self, lane: usize, line: f32) -> Option<f32> {
        let i = self.passes.binary_search_by_key(&lane, |p| p.home).ok()?;
        let (rear, finish) = self.passes[i].stretch;
        (self.passes[i].out() && rear < line && line < finish).then_some(rear.max(0.))
    }

    pub(crate) fn gap(&self, lane: usize, d: f32, half: f32, ignore: Option<u32>) -> f32 {
        self.on(lane).iter().filter(|s| Some(s.body.id) != ignore && s.blocks(0.))
            .map(|s| s.gap(d, half)).fold(self.guard_gap(lane, d, half), f32::min)
    }
}

impl AgentSystem {
    /// Replaces the external vehicles, retained until the next call or load.
    pub fn set_road_bodies(&mut self, bodies: &[RoadBody]) {
        self.road_bodies.bodies.clear();
        self.road_bodies.bodies.extend_from_slice(bodies);
        self.road_bodies.dirty = true;
    }

    /// The cars on their way past a body, for a save: of the road bodies the part that no
    /// controller publishes and no tick derives. O(such cars).
    pub fn saved_passes(&self) -> serde_json::Result<String> {
        serde_json::to_string(&self.road_bodies.passes)
    }

    /// Puts back [`Self::saved_passes`] once the cars have their handles; the next tick drops
    /// those whose lane is gone.
    pub(crate) fn restore_passes(&mut self, saved: &str) -> serde_json::Result<()> {
        let mut passes: Vec<Pass> = serde_json::from_str(saved)?;
        passes.retain_mut(|p| {
            let car = self.resolve_agent(p.car);
            p.render = car.map_or(0, |i| self.render_id[i]);
            car.is_some()
        });
        self.road_bodies.passes = passes;
        Ok(())
    }

    /// Keeps cars out of the stretches `held` (lane, from, to) that service vehicles pass others in.
    pub fn hold_lanes(&mut self, held: impl Iterator<Item = (usize, f32, f32)>) {
        self.road_bodies.held.clear();
        self.road_bodies.held.extend(held);
    }

    /// The turns that service vehicles are on, each from the moment the vehicle's front is over the
    /// line: nobody else sets out over a turn that crosses one (`TRAFFIC-59`). O(such vehicles).
    pub fn hold_turns(&mut self, turns: impl Iterator<Item = usize>) {
        self.road_bodies.turns.clear();
        self.road_bodies.turns.extend(turns);
        self.road_bodies.turns.sort_unstable();
    }

    /// Adds `turn` to [`Self::hold_turns`] as a vehicle's front passes the line, for those that move
    /// after it in the same step.
    pub fn take_turn(&mut self, turn: usize) {
        let turns = &mut self.road_bodies.turns;
        turns.insert(turns.partition_point(|&t| t < turn), turn);
    }

    /// The player's vehicle, driven or left standing.
    pub fn player_body(&self) -> Option<&RoadBody> {
        self.road_bodies.bodies.iter().find(|b| b.id == u32::MAX)
    }

    /// Whether no car and no body but those of `ignore` is on `lane` from `from` to `to`, and nobody
    /// passes in it. O(bodies + log cars).
    pub fn lane_stretch_is_free(
        &self, lane: usize, from: f32, to: f32, ignore: &[u32], network: &TransitNetwork,
    ) -> bool {
        let l = &network.lane_system.lanes[lane];
        let bodies = &self.road_bodies;
        let cars = self.lane_buckets.get(lane).is_some_and(|bucket| {
            let first = bucket.partition_point(|&(x, _, h)| x + h < from);
            bucket.get(first).is_some_and(|&(x, _, h)| x - h <= to)
        });
        !cars && !bodies.passes.iter().any(|p| p.home == lane || p.borrowed == lane)
            && !bodies.held.iter().any(|h| h.0 == lane)
            && !bodies.sirens.corridor(lane)
            && !bodies.bodies.iter().filter(|b| !ignore.contains(&b.id))
                .filter_map(|&b| Span::project(b, l, lane))
                .any(|s| s.blocks(0.) && s.d + s.half >= from && s.d - s.half <= to)
    }

    /// Free metres from the caller's front bumper. Excludes the caller's
    /// external vehicle id. An unobstructed lane returns `f32::MAX`.
    pub fn road_gap_ahead(
        &self, lane: usize, d: f32, half: f32, ignore: u32, network: &TransitNetwork,
    ) -> f32 {
        let Some(l) = network.lane_system.lanes.get(lane) else { return 0. };
        let agents = self.lane_buckets.get(lane).map_or(f32::MAX, |bucket| {
            cars_ahead(bucket, d, half)
        });
        let bodies = &self.road_bodies;
        let agents = agents.min(bodies.guard_gap(lane, d, half));
        if bodies.dirty {
            // The caller can publish and query before the next projection pass.
            return bodies.bodies.iter().filter(|b| b.id != ignore)
                .filter_map(|&b| Span::project(b, l, lane)).filter(|s| s.blocks(0.))
                .map(|s| s.gap(d, half)).fold(agents, f32::min);
        }
        agents.min(bodies.gap(lane, d, half, Some(ignore)))
    }
}

impl RoadBodies {
    // At a mouth the caller's centre may still be on the approach. A body
    // centred on the turn itself is already committed.
    fn across(&self, id: usize, ls: &LaneSystem) -> bool {
        if self.dirty {
            let lane = &ls.lanes[id];
            return self.bodies.iter().any(|&b| {
                Span::project(b, lane, id).is_some_and(|s| s.d >= 0. && s.blocks(0.))
            });
        }
        self.on(id).iter().any(|s| s.d >= 0. && s.blocks(0.))
    }

    /// Whether a service vehicle is on a turn into road lane `lane`. O(vehicles on turns).
    pub(crate) fn turns_into(&self, lane: usize, ls: &LaneSystem) -> bool {
        self.turns.iter().any(|&turn| ls.lanes.get(turn).is_some_and(|t| t.next_lanes.first() == Some(&lane)))
    }

    /// Whether a road body is on turn `id` or on its way over one that crosses it.
    /// O(crossing turns * log turns held + bodies there).
    pub(crate) fn holds_turn(&self, id: usize, ls: &LaneSystem) -> bool {
        if self.spans.is_empty() && !self.dirty {
            return false;
        }
        if self.across(id, ls) {
            return true;
        }
        // Whoever would stop on the turn, as a car passes a body through the lane beyond, waits before it.
        if ls.lanes[id].next_lanes.first().and_then(|&exit| self.guard(exit)).is_some_and(|(start, _)| start < CLEAR_MOUTH_M) {
            return true;
        }
        let Some(turn) = ls.movement(id) else { return false };
        if !self.turns.is_empty()
            && turn.conflicts.iter().any(|z| self.turns.binary_search(&z.other).is_ok())
        {
            return true;
        }
        let speed = connector_turn_speed(&ls.lanes[id], ls);
        turn.conflicts.iter().any(|z| {
            let approach = ls.movement(z.other).unwrap().from;
            let lane = &ls.lanes[approach];
            if !self.dirty && self.sirens.approaching(approach) {
                return true;
            }
            let impending = |s: &Span| {
                s.along > 0. && s.blocks(0.) && s.body.speed > 0.
                    && (z.priority.is_lt() || s.body.siren)
                    && lane.length - s.d - s.half + z.there[0]
                        <= s.body.speed * (z.here[1] + 2.25) / speed
            };
            if self.dirty {
                self.bodies.iter().filter_map(|&b| Span::project(b, lane, approach))
                    .any(|s| impending(&s))
            } else {
                self.on(approach).iter().any(impending)
            }
        })
    }
}

impl AgentSystem {
    /// Tests a service vehicle's entry against the current snapshot. This
    /// read-only query cannot reserve the turn on the caller's behalf ([`Self::take_turn`]).
    /// O(crossing turns + service vehicles on turns).
    pub fn connector_may_enter(
        &self, connector: usize, half: f32, network: &TransitNetwork, graph: &RegionGraph,
    ) -> bool {
        let ls = &network.lane_system;
        let Some(lane) = ls.lanes.get(connector) else { return false };
        let buckets = &self.lane_buckets;
        let body = LaneBody { back: 0., half };
        let tails = TailRule::new(self.combinations, ls);
        if lane.edge_id != usize::MAX || lane.lane_type != LaneType::Vehicle
            || lane.next_lanes.is_empty()
            || (!buckets.is_empty() && (!lane_entry_slot_clear(connector, body, tails, buckets)
                || !ring_entry_clear(connector, body, ls, buckets)))
            || occupied(connector, half, ls, buckets).is_some()
            || self.road_bodies.holds_turn(connector, ls)
            // One service vehicle at a time on a junction: long as they are, two are in each other's
            // way on turns that do not cross, too.
            || self.road_bodies.turns.iter().any(|&t| ls.lanes.get(t).is_some_and(|t| t.node_id == lane.node_id))
        {
            return false;
        }
        let Some(turn) = ls.movement(connector) else { return true };
        let speed = connector_turn_speed(lane, ls);
        for z in &turn.conflicts {
            let other = ls.movement(z.other).unwrap().from;
            let Some(&(d, car, _)) = buckets.get(other).and_then(|b| b.last()) else { continue };
            let them = self.lane_body_of(car);
            if z.priority.is_gt() || self.agents.current_lane_id[car] != other
                || self.planned_connector(car, network, graph) != Some(z.other)
                || !lane_entry_slot_clear(z.other, them, tails, buckets)
                || occupied(z.other, them.front(), ls, buckets).is_some()
            {
                continue;
            }
            let cap = connector_turn_speed(&ls.lanes[z.other], ls);
            let eta = (ls.lanes[other].length - them.back - d) / self.agents.speed[car].max(cap);
            if eta + (z.there[0] - them.front()).max(0.) / cap <= (z.here[1] + half) / speed {
                return false;
            }
        }
        true
    }
}

// How much faster than the body a car passes it, m/s: a standing one at 18 km/h, so that a
// street between two junctions is long enough.
const PASS_GAIN_MS: f32 = 5.;
// What a car leaves free behind a body, more than behind another car: room to steer out past it.
const BODY_STAND_OFF_M: f32 = 4.5;
// How near a car comes to the body it steers out past, and how near it plans to come: it creeps the last
// of the way.
const NOSE_M: f32 = 0.3;
const NOSE_ROOM_M: f32 = 0.7;
// The least metres a car moves the whole way across in, and after how long behind the body it tries
// from nearer than its usual distance.
const TIGHT_M: f32 = 2.5;
const TIGHT_AFTER_S: f32 = 8.;
// Metres a car drives while it moves a lane across: at a walking pace, and in seconds of driving.
const STEER_M: f32 = 6.5;
const STEER_S: f32 = 1.8;
// The same with the wheels turned as far as they go.
const SHARPEST_M: f32 = 5.6;
// What a passing car leaves to the body it passes, before it turns in ahead of it.
const CLEAR_AHEAD_M: f32 = 1.;
// A car that gives up falls back by this much, braking no harder than `EASE_MSS`.
const FALL_BACK_MS: f32 = 5.;
const EASE_MSS: f32 = 4.;
// Back behind the body, it opens its usual distance over this time.
const SETTLE_S: f32 = 6.;

// A passing car keeps its route and its place in its home bucket. The
// opposing lane is in the reverse station frame, never a legal route hop.
#[derive(serde::Serialize, serde::Deserialize)]
struct Pass {
    #[serde(with = "handle_bits")]
    car: crate::simulation::economy::agents::data::AgentHandle,
    // Given anew at a load.
    #[serde(skip)]
    render: u64,
    // Its lane; for one that left it beside the body, the turn it is on.
    home: usize,
    borrowed: usize,
    body: u32,
    shift: f32,
    progress: f32,
    // Metres over which a car at a crawl moves the whole way across.
    steer: f32,
    pace: f32,
    returning: bool,
    // The body drove on or the way ahead closed: the car goes back behind it and stays there.
    given_up: bool,
    // How much nearer than usual the car may be to the body, 1 while it passes.
    settle: f32,
    // Free metres before the front bumper in the borrowed lane.
    room: f32,
    // Where along the lane it has to be back at the latest.
    end: f32,
    // Where the car was at the last tick.
    last: f32,
    guard: (f32, f32),
    // The same in its own lane: from its rear to where it is back. Read anew each tick.
    #[serde(skip)]
    stretch: (f32, f32),
}

mod handle_bits {
    use crate::simulation::economy::agents::data::AgentHandle;
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(car: &AgentHandle, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_u64(car.to_bits())
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<AgentHandle, D::Error> {
        u64::deserialize(from).map(AgentHandle::from_bits)
    }
}

// How a car passes a body: its speed, how long it takes and where its front is when it is back.
pub struct Plan {
    pace: f32,
    seconds: f32,
    finish: f32,
}

impl Plan {
    fn new(span: &Span, d: f32, half: f32, limit: f32) -> Option<Self> {
        let slow = span.along * span.body.speed;
        let pace = limit.min(slow + PASS_GAIN_MS);
        if slow < 0. || pace - slow < super::OVERTAKE_MIN_SPEED_GAIN_MS {
            return None;
        }
        let past = span.d + span.half + CLEAR_AHEAD_M;
        let steer = STEER_M.max(STEER_S * pace);
        let abreast = (past + half - d).max(0.) / (pace - slow);
        Some(Self {
            pace,
            seconds: abreast + steer / pace,
            finish: past + abreast * slow + 2. * half + steer,
        })
    }
}

// The stretch of `target` beside `from..to` of `lane`, in the target's own stations.
fn beside(lane: &Lane, target: &Lane, from: f32, to: f32) -> Option<(f32, f32)> {
    let at = |x| {
        let p = agent_lane_position(lane, x, None)?;
        Some(BuildingAllocator::project_point_to_polyline_s(&target.geometry, Vector2::new(p.x, p.z)))
    };
    let (a, b) = (at(from)?, at(to)?);
    Some((a.min(b), a.max(b)))
}

// Metres over which a car with `gap` metres before its nose moves a whole `shift` across, so that it is
// clear of `span` before it reaches it. None if it cannot turn so sharply.
fn steer_out(span: &Span, shift: f32, gap: f32) -> Option<f32> {
    // How far across it is clear, of the whole way, and at which progress: `Pass::offset` backwards.
    let across = (span.width + 1.05 + span.side * shift.signum()) / shift.abs();
    let progress = 0.5 - ((1. - 2. * across.clamp(0., 1.)).asin() / 3.).sin();
    let steer = ((gap - NOSE_ROOM_M) / progress.max(0.01)).min(STEER_M);
    (steer >= TIGHT_M).then_some(steer)
}

impl Pass {
    fn offset(&self) -> f32 {
        let t = self.progress;
        self.shift * t * t * (3. - 2. * t)
    }

    // Metres across for each metre ahead, at speed `v`.
    fn slope(&self, v: f32) -> f32 {
        let t = self.progress;
        let way = if self.returning { -1. } else { 1. };
        way * self.shift * 6. * t * (1. - t) / self.steer.max(STEER_S * v)
    }

    fn out(&self) -> bool {
        self.progress > 0. || !self.returning
    }

    // A car that left its lane beside the body turns in on its way over the junction, `d` metres along
    // turn `now` at speed `v`. False once it is across, or where the lane led nowhere.
    fn turn_in(&mut self, now: usize, d: f32, v: f32, ls: &LaneSystem) -> bool {
        if now != self.home {
            if ls.lanes[self.home].edge_id == usize::MAX || !ls.lanes[self.home].next_lanes.contains(&now) {
                return false;
            }
            (self.home, self.last, self.returning) = (now, 0., true);
            (self.room, self.pace) = (f32::MAX, f32::MAX);
        }
        let steer = STEER_M.max(STEER_S * v).min((ls.lanes[now].length - self.last).max(0.1) / self.progress.max(0.01));
        self.progress = (self.progress - (d - self.last).max(0.) / steer).max(0.);
        self.last = d;
        self.progress > 0.
    }
}

impl RoadBodies {
    // Nothing is or was lately on the road that a car heeds. O(1).
    fn idle(&self) -> bool {
        !self.active() && self.guards.is_empty() && self.sirens.idle()
    }

    pub(crate) fn active(&self) -> bool {
        !self.spans.is_empty() || !self.passes.is_empty()
    }

    pub(crate) fn changing_clear(&self, from: usize, to: usize, d: f32, half: f32, length: f32) -> bool {
        !self.sirens.corridor(from) && !self.sirens.corridor(to)
            && !self.passes.iter().any(|p| p.home == from || p.home == to || p.borrowed == to)
            && !self.held.iter().any(|h| h.0 == to)
            && !self.on(to).iter().chain(self.on(from)).any(|s| {
                s.blocks(0.) && s.d + s.half >= d - half && s.d - s.half <= d + length + half
            })
    }

    fn passing(&self, lane: usize, render: u64) -> Option<&Pass> {
        let i = self.passes.binary_search_by_key(&lane, |p| p.home).ok()?;
        self.passes.get(i).filter(|p| p.render == render)
    }

    // The same wherever the car is: it drives onto the junction before its pass follows it there, a tick
    // later. O(passes), a few beside one vehicle; only for the picture.
    fn pass_of(&self, render: u64) -> Option<&Pass> {
        self.passes.iter().find(|p| p.render == render)
    }

    fn guard_gap(&self, lane: usize, d: f32, half: f32) -> f32 {
        self.guard(lane).filter(|&(_, end)| d - half <= end)
            .map_or(f32::MAX, |(start, _)| (start - d - half).max(0.))
    }

    fn guard(&self, lane: usize) -> Option<(f32, f32)> {
        let i = self.guards.binary_search_by_key(&lane, |g| g.0).ok()?;
        let (_, start, end) = self.guards[i];
        Some((start, end))
    }

    pub(crate) fn agent_gap(&self, lane: usize, render: u64, d: f32, half: f32) -> f32 {
        let pass = self.passing(lane, render);
        let mut gap = self.guard_gap(lane, d, half);
        if let Some(p) = pass {
            gap = gap.min(p.room);
        }
        for &s in self.on(lane) {
            let own = pass.filter(|p| p.body == s.body.id);
            if !s.blocks(0.) || own.is_some_and(|p| !s.blocks(p.offset())) {
                continue;
            }
            // The driver who passes knows how fast the body goes, and comes near it.
            let near = own.map_or(0., |p| {
                let slow = (s.along * s.body.speed).max(0.);
                p.settle * (BODY_STAND_OFF_M - NOSE_M - 0.9 * slow.min(1.) + slow * slow / (2. * crate::config::IDM_B))
            });
            gap = gap.min((s.gap(d, half) - BODY_STAND_OFF_M + near).max(0.));
        }
        gap
    }

    fn update_passes(&mut self, agents: &mut AgentSystem, network: &TransitNetwork, graph: &RegionGraph, dt: f32) {
        let ls = &network.lane_system;
        let spans = &self.spans;
        self.passes.retain_mut(|p| {
            let Some(i) = agents.resolve_agent(p.car) else { return false };
            let now = agents.current_lane_id[i];
            if p.home >= ls.lanes.len() || p.borrowed >= ls.lanes.len() {
                return false;
            }
            if now != p.home || ls.lanes[now].edge_id == usize::MAX {
                return p.turn_in(now, agents.lane_distance[i], agents.speed[i], ls);
            }
            let (lane, target) = (&ls.lanes[p.home], &ls.lanes[p.borrowed]);
            let taken = agents.lane_body_of(i);
            let (d, half, v) = (taken.centre(agents.lane_distance[i]), taken.half, agents.speed[i]);
            let limit = graph.edge(lane.edge_id).speed_limit;
            let on = |id: usize| {
                let start = spans.partition_point(|s| s.lane < id);
                spans[start..].iter().take_while(move |s| s.lane == id)
            };
            let body = on(p.home).find(|s| s.body.id == p.body);
            let ahead = body.is_none_or(|s| d - half > s.d + s.half + CLEAR_AHEAD_M);
            let drove = (d - p.last).max(0.);
            p.last = d;
            // It keeps its pace until it is back in its lane.
            let mut pace = p.pace;
            let mut finish = d + half + STEER_M.max(STEER_S * v);
            if let Some(s) = body && !ahead {
                let slow = s.along * s.body.speed;
                let plan = Plan::new(s, d, half, limit);
                // One that gives up needs room to fall back and turn in.
                let nose = s.d - s.half - d - half;
                let back = finish + (NOSE_M - nose).max(0.) / FALL_BACK_MS * v;
                finish = plan.as_ref().filter(|_| !p.given_up).map_or(back, |plan| plan.finish);
                let clear = finish <= p.end && !s.blocks(p.shift)
                    && !agents.lane_buckets[p.home].iter()
                        .any(|&(x, car, h)| car != i && x > s.d && x - h < finish)
                    && beside(lane, target, d - half, finish).is_some_and(|(start, end)| {
                        !agents.lane_buckets[p.borrowed].iter()
                            .any(|&(x, _, h)| h > 0. && x + h >= start && x - h <= end)
                            && !on(p.borrowed).any(|o| o.body.id != p.body
                                && o.d + o.half >= start && o.d - o.half <= end)
                    });
                // Up against the bumper with the body still in its way it cannot drive on, though the
                // way past is free: it is behind the body yet, not beside it.
                let held = nose < NOSE_M + IDM_S_MIN + 0.02 && s.blocks(p.offset());
                let behind = nose > if held { -NOSE_M } else { NOSE_M };
                p.given_up |= plan.is_none() || !clear || held;
                // One that stands is passed even so by a car already beside it.
                p.given_up &= behind || slow > 1.;
                p.returning = p.given_up && behind;
                // Beside one that stands at the line there is no room to turn in before it: the car goes on
                // over the junction from where it is.
                if !p.given_up && !behind && finish > p.end {
                    p.end = f32::MAX;
                }
                pace = limit;
                if !p.given_up {
                    pace = plan.map_or(PASS_GAIN_MS.min(limit), |plan| plan.pace);
                    // Gently until its nose is clear of the body.
                    if s.blocks(p.offset()) {
                        pace = pace.min(slow.max(0.) + (PASS_GAIN_MS * 0.5).min(p.steer / STEER_S));
                    }
                } else if !behind {
                    pace = (slow - FALL_BACK_MS).max(0.5);
                }
            } else {
                p.returning = true;
            }
            p.pace = pace.max(p.pace - EASE_MSS * dt).min(limit);
            // Sideways only as far as the car drives: it steers. Back in its lane before that ends.
            let left = (lane.length - d).min(p.room).max(3.);
            if p.returning {
                let steer = p.steer.max(STEER_S * v).min((left / p.progress.max(0.01)).max(SHARPEST_M));
                // One held where it cannot drive creeps straight rather than close both lanes.
                p.progress = (p.progress - (drove / steer).max(if v < 0.1 { 0.05 * dt } else { 0. })).max(0.);
            } else {
                p.progress = (p.progress + drove / p.steer.max(STEER_S * v)).min(1.);
            }
            p.stretch = (d - half, finish);
            if let Some(guard) = beside(lane, target, d - half, finish) {
                p.guard = guard;
            }
            p.room = f32::MAX;
            if p.progress > 0.3 && let Some((at, _)) = beside(lane, target, d + half, d + half) {
                let opposed = lane.is_fwd != target.is_fwd;
                let before = |x: f32, h: f32| if opposed { at - x - h } else { x - h - at };
                // A stop line there (`join_hold`) is no body: who waits behind it lets the car by.
                let cars = agents.lane_buckets[p.borrowed].iter().map(|&(x, _, h)| (x, h))
                    .filter(|&(_, h)| h > 0.);
                let bodies = on(p.borrowed).filter(|o| o.body.id != p.body).map(|o| (o.d, o.half));
                p.room = cars.chain(bodies)
                    .filter(|&(x, _)| if opposed { x < at } else { x > at })
                    .map(|(x, h)| (before(x, h) - 1.).max(0.))
                    .fold(if p.returning { f32::MAX } else { (p.end - d - half).max(0.) }, f32::min);
            }
            if p.out() {
                return true;
            }
            p.settle -= dt / SETTLE_S;
            !ahead && p.settle > 0.
        });
        // The spans are sorted by lane, station and id. Reserve both lanes
        // together so a pair of opposed attempts cannot select each other.
        for &span in spans {
            let id = span.lane;
            let lane = &ls.lanes[id];
            if lane.edge_id == usize::MAX || !span.blocks(0.) || span.body.siren
                || self.sirens.corridor(id)
                || span.along * span.body.speed < 0.
                || self.passes.iter().any(|p| p.home == id || p.borrowed == id)
            {
                continue;
            }
            let bucket = &agents.lane_buckets[id];
            let at = bucket.partition_point(|&(d, _, _)| d < span.d);
            let Some(&(d, i, half)) = bucket[..at].last() else { continue };
            if agents.transit[i] != TRANSIT_NETWORK || agents.current_lane_id[i] != id
                || agents.lane_change_from_lane_id[i] != u32::MAX
                || agents.overtake_blocked_time_s[i] < super::lane_change::OVERTAKE_STUCK_TIME_S
            {
                continue;
            }
            // A vehicle that cut in may stand against its bumper.
            let gap = span.d - span.half - d - half;
            let tight = agents.overtake_blocked_time_s[i] > TIGHT_AFTER_S;
            if !tight && gap < BODY_STAND_OFF_M - 0.3 {
                continue;
            }
            let edge = graph.edge(lane.edge_id);
            let limit = edge.speed_limit;
            // Reserve room to move out, accelerate from rest, clear the
            // farther bumper and return. A later arrival sees the reservation.
            let Some(Plan { pace, seconds, finish }) = Plan::new(&span, d, half, limit) else { continue };
            let seconds = seconds + STEER_S + pace / crate::config::IDM_A_MAX;
            // One that has waited long may use the street up to the junction.
            let back_by = if tight { lane.length - 1. } else { super::lane_change_end(lane) };
            if finish > back_by
                || (agents.planned_detach_lane_id[i] as usize == id && agents.planned_detach_lane_d[i] < finish)
                || bucket.get(at).is_some_and(|&(x, _, h)| x - h < finish)
                || self.on(id).iter().any(|s| s.body.id != span.body.id
                    && s.d + s.half > d - half && s.d - s.half < finish)
            {
                continue;
            }
            let Some(others) = ls.edge_lanes.get(&lane.edge_id) else { continue };
            let candidate = others.iter().copied().filter_map(|other| {
                let target = &ls.lanes[other];
                let opposed = lane.is_fwd != target.is_fwd;
                if target.lane_type != LaneType::Vehicle || other == id
                    || (lane.lane_idx as i16 - target.lane_idx as i16).abs() != 1
                    || (opposed && edge.median.is_some())
                    || self.passes.iter().any(|p| p.home == other || p.borrowed == other)
                    || self.held.iter().any(|h| h.0 == other || h.0 == id)
                {
                    return None;
                }
                let shift = (target.lane_idx as f32 - lane.lane_idx as f32)
                    * if lane.is_fwd { LANE_WIDTH } else { -LANE_WIDTH };
                if span.blocks(shift) {
                    return None;
                }
                let steer = steer_out(&span, shift, gap)?;
                // Faster than this it would not be across in time.
                if agents.speed[i] - span.along * span.body.speed > steer / STEER_S {
                    return None;
                }
                let (start, end) = beside(lane, target, d - half, finish)?;
                // Shorter on the inside of a bend, but not cut off where the lane ends.
                if end - start < 0.7 * (finish - d + half) {
                    return None;
                }
                let reach = start - limit * seconds;
                let cars = &agents.lane_buckets[other];
                let first = cars.partition_point(|&(x, _, h)| x + h < reach);
                if cars.get(first).is_some_and(|&(x, _, h)| x - h <= end)
                    || self.on(other).iter().any(|s| s.d + s.half >= reach && s.d - s.half <= end)
                {
                    return None;
                }
                Some((opposed, other, shift, steer, start, end))
            }).min_by_key(|&(opposed, id, ..)| (opposed, id));
            if let Some((_, borrowed, shift, steer, start, end)) = candidate {
                self.passes.push(Pass {
                    car: agents.agent_handle(i), render: agents.render_id[i],
                    home: id, borrowed, body: span.body.id, shift, progress: 0.,
                    steer, pace: pace.min(agents.speed[i].max(span.along * span.body.speed + steer / STEER_S)),
                    returning: false, given_up: false,
                    settle: 1., room: f32::MAX, end: back_by, last: d, guard: (start, end),
                    stretch: (d - half, finish),
                });
            }
        }
        self.passes.sort_unstable_by_key(|p| p.home);
        self.guards.clear();
        self.guards.extend(self.passes.iter().filter(|p| p.out() && ls.lanes[p.home].edge_id != usize::MAX)
            .map(|p| (p.borrowed, p.guard.0, p.guard.1)));
        self.guards.extend_from_slice(&self.held);
        self.guards.sort_unstable_by_key(|g| g.0);
    }
}

// Free street ahead of a standing body that makes a driver behind it impatient.
const FREE_M: f32 = 15.;
// The time a driver grants a body near the end of its street, which may have to give way there.
const AT_JUNCTION_S: f32 = 4.;

// How long a driver has been impatient who has waited for `waited` seconds behind a body with its
// front at `front` of `lane`.
fn patience_at(lane: &Lane, front: f32, waited: f32) -> f32 {
    if lane.length - front > FREE_M { waited } else { waited - AT_JUNCTION_S }
}

impl AgentSystem {
    pub(crate) fn prepare_road_bodies(&mut self, network: &TransitNetwork, graph: &RegionGraph, dt: f32) {
        let mut traffic = std::mem::take(&mut self.road_bodies);
        traffic.project(network, graph);
        traffic.sirens.update(self, &network.lane_system, &traffic.spans, dt);
        traffic.update_passes(self, network, graph, dt);
        self.road_bodies = traffic;
    }

    /// The driver who waits close behind body `id` while the street before it is free: where their
    /// car is, for how many seconds they have been held, less `AT_JUNCTION_S` where the body may be
    /// waiting at a junction, and which agent it is. `O(bodies + log cars)`.
    pub fn driver_held_by(&self, id: u32, network: &TransitNetwork) -> Option<(Vector3, f32, usize)> {
        const CLOSE_M: f32 = 8.;
        (self.road_bodies.spans.iter())
            .filter(|s| s.body.id == id && s.blocks(0.) && s.body.speed.abs() < 0.5)
            .find_map(|s| {
                let bucket = self.lane_buckets.get(s.lane)?;
                let &(d, i, half) = bucket[..bucket.partition_point(|e| e.0 < s.d)].last()?;
                let lane = &network.lane_system.lanes[s.lane];
                (s.d - s.half - d - half < CLOSE_M
                    && self.agents.speed[i] < 0.5
                    && self.road_offset(i) == 0.
                    && self.road_gap_ahead(s.lane, s.d, s.half, id, network) > FREE_M)
                    .then(|| patience_at(lane, s.d + s.half, self.agents.overtake_blocked_time_s[i]))
                    .filter(|&waited| waited > 0.)
                    .and_then(|waited| Some((agent_lane_position(lane, d, None)?, waited, i)))
            })
    }

    /// What agent `i` has free before the bodies in its lane.
    #[cfg(any(test, feature = "test-support"))]
    pub fn body_gap_of(&self, i: usize) -> f32 {
        let (lane, d) = (self.current_lane_id[i], self.lane_distance[i]);
        self.road_bodies.agent_gap(lane, self.render_id[i], self.lane_body_of(i).centre(d), self.lane_body_of(i).half)
    }

    /// Signed offset in metres to the right of the simulated travel direction.
    pub fn road_offset(&self, i: usize) -> f32 {
        if self.road_bodies.idle() {
            return 0.;
        }
        let (lane, render) = (self.current_lane_id[i], self.render_id[i]);
        self.road_bodies.pass_of(render)
            .map_or_else(|| self.road_bodies.sirens.offset(render, lane), Pass::offset)
    }

    /// Metres agent `i` moves to the right for each metre ahead while it steers past a body.
    pub fn road_slope(&self, i: usize) -> f32 {
        self.road_bodies.pass_of(self.render_id[i])
            .map_or(0., |p| p.slope(self.speed[i]))
    }
}
