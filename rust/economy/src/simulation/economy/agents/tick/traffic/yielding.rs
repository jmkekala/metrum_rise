// SPDX-License-Identifier: GPL-3.0-or-later

//! One immutable set of approach decisions for the speed and handoff passes.

use super::{braking_speed_for_distance, lane_entry_slot_clear, occupancy::LaneBody, tail::TailRule};
use super::super::speed::lane_speed_limit;
use crate::simulation::economy::agents::{AgentSystem, LaneEntry, TRANSIT_NETWORK, MODE_CAR};
use crate::simulation::network::{TransitNetwork, graph::RegionGraph, lanes::{Lane, LaneSystem}};
use rayon::prelude::*;
use std::cmp::Ordering;

const NONE: usize = usize::MAX;
const NO_SLOT: [u32; 2] = [u32::MAX; 2];
// Lanes of the snapshot one worker looks through at a time for the heads near a junction.
const SCAN_CHUNK: usize = 1_024;
// A jam: this many vehicles behind the head stand within this many metres of the junction. Its
// head then goes without regard to crossing traffic, as does one that waited this long, seconds:
// strict right of way passes far fewer vehicles than a border road brings in.
const JAM_BEHIND: usize = 6;
const JAM_M: f32 = 70.;
const PATIENCE_S: f32 = 12.;
// A head this much over the standstill gap behind the body ahead stands behind it, metres.
const TOUCHING_M: f32 = 0.05;

/// First vehicle still short of clearing the shared stretch, including its rear
/// after it has moved onto the exit. Buckets are sorted from the entry end.
pub(crate) fn occupied(
    id: usize, half: f32, ls: &LaneSystem, buckets: &[Vec<LaneEntry>],
) -> Option<usize> {
    walked(id, ls, buckets).or_else(|| crossed(id, half, ls, buckets))
}

/// The walkers' lane with somebody on the zebra crossing `id` drives over.
pub(crate) fn walked(id: usize, ls: &LaneSystem, buckets: &[Vec<LaneEntry>]) -> Option<usize> {
    for &(walk, [start, end]) in &ls.movement(id)?.zebras {
        if let Some(bucket) = buckets.get(walk) {
            let at = bucket.partition_point(|&(d, _, h)| d + h < start);
            if bucket.get(at).is_some_and(|&(d, _, h)| d - h <= end) {
                return Some(walk);
            }
        }
    }
    None
}

fn crossed(
    id: usize, half: f32, ls: &LaneSystem, buckets: &[Vec<LaneEntry>],
) -> Option<usize> {
    for zone in &ls.movement(id)?.conflicts {
        let other = zone.other;
        if buckets.get(other).and_then(|b| b.first()).is_some_and(|&(d, _, h)| d - h <= zone.there[1]) {
            return Some(other);
        }
        let turn = &ls.lanes[other];
        let exit = turn.next_lanes[0];
        if buckets.get(exit).and_then(|b| b.first()).is_some_and(|&(d, _, h)| {
            let ours = &ls.lanes[id];
            if exit == ours.next_lanes[0] {
                // On the common exit this is a leader, regardless of which
                // connector it took. Measure room along our own path.
                ours.length + d - h < half + crate::config::IDM_S_MIN
            } else {
                turn.length + d - h <= zone.there[1]
            }
        }) {
            return Some(exit);
        }
    }
    None
}

/// The body just ahead of a head on `turn` whose front lies at station `front` of it, below zero
/// before the mouth: the rearmost on the turn, or on one that parts from it while its rear still
/// stands on the shared way. A body's bucket is its centre's, so the head's own lane no longer
/// holds it. Returns the gap, bumper to bumper, and the lane that holds it. O(partings).
fn leader(
    turn: usize, front: f32, ls: &LaneSystem, buckets: &[Vec<LaneEntry>],
) -> Option<(f32, usize)> {
    let own = (turn, f32::MAX);
    ls.movement(turn)?.partings.iter().copied().chain([own]).filter_map(|(lane, reach)| {
        let &(d, _, h) = buckets.get(lane)?.first()?;
        (d - h < reach).then_some((d - h - front, lane))
    }).min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
}

#[derive(Clone, Copy)]
struct Bid {
    car: usize,
    from: usize,
    turn: usize,
    body: LaneBody,
    wait: f32,
    eta: f32,
    speed: f32,
    blocker: usize,
    following: bool,
    presses: bool,
    pending: bool,
    // It gave way to another bid; `blocker` is then the least approach of those it met.
    lost: bool,
    owed: usize,
    // The gap to the body that left this lane before it, `f32::MAX` with none, and its lane.
    ahead: f32,
    leader: usize,
}

impl Bid {
    fn seniority(self, other: Self) -> Ordering {
        self.wait.total_cmp(&other.wait).then(other.car.cmp(&self.car))
    }

    fn meets(self, other: Self, here: [f32; 2], there: [f32; 2]) -> bool {
        if self.presses && other.presses {
            return false;
        }
        let enter = |b: Self, s: f32| b.eta + (s - b.body.front()).max(0.) / b.speed;
        let leave = |b: Self, s: f32| b.eta + (s + b.body.rear()) / b.speed;
        enter(self, here[0]) <= leave(other, there[1])
            && enter(other, there[0]) <= leave(self, here[1])
    }
}

#[derive(Default)]
struct Contest {
    bids: Vec<Bid>,
    ready: Vec<usize>,
    // Some head is so near the line that a verdict may act on it this tick.
    near: bool,
}

impl Contest {
    fn decide(&mut self, ls: &LaneSystem, slots: &[[u32; 2]]) {
        let bids = &mut self.bids;
        self.ready.clear();
        // The static conflict list doubles as the adjacency list for this
        // tick. Visit each bid once to count, then once to discharge debts.
        let neighbours = |a: Bid| {
            ls.movement(a.turn).unwrap().conflicts.iter().filter_map(|z| {
                let slot = slots[ls.movement(z.other).unwrap().from];
                (slot != NO_SLOT).then_some((slot[1] as usize, z))
            })
        };
        let aged = |x: Bid| x.wait >= (ls.lanes[x.turn].length + 2. * x.body.half) / x.speed;
        for i in 0..bids.len() {
            let a = bids[i];
            if !a.pending {
                continue;
            }
            for (j, zone) in neighbours(a) {
                let b = bids[j];
                if !b.pending || b.turn != zone.other || !a.meets(b, zone.here, zone.there) {
                    continue;
                }
                let order = if a.presses != b.presses {
                    a.presses.cmp(&b.presses)
                } else if aged(a) || aged(b) {
                    a.seniority(b)
                } else {
                    zone.priority.then_with(|| a.seniority(b))
                };
                if order.is_lt() {
                    bids[i].owed += 1;
                }
            }
            if bids[i].owed == 0 {
                self.ready.push(i);
            }
        }
        // A cycle has no free head. Give its longest wait the first move.
        while let Some(winner) = self.ready.pop().or_else(|| {
            (0..bids.len()).filter(|&i| bids[i].pending)
                .max_by(|&i, &j| bids[i].seniority(bids[j]))
        }) {
            if !bids[winner].pending {
                continue;
            }
            bids[winner].pending = false;
            let a = bids[winner];
            for (j, zone) in neighbours(a) {
                let b = bids[j];
                if !(b.pending || b.lost)
                    || b.turn != zone.other
                    || !a.meets(b, zone.here, zone.there)
                {
                    continue;
                }
                // The bids come in the order of the lanes' snapshot, which a load changes. Who
                // wins does not follow from it, so neither may the blocker.
                bids[j].blocker = b.blocker.min(a.from);
                if b.lost {
                    continue;
                }
                (bids[j].pending, bids[j].lost) = (false, true);
                // A waiting head cannot hold anybody else back.
                for (k, z) in neighbours(b) {
                    let c = bids[k];
                    if !c.pending || c.turn != z.other || !b.meets(c, z.here, z.there) {
                        continue;
                    }
                    let order = if b.presses != c.presses {
                        b.presses.cmp(&c.presses)
                    } else if aged(b) || aged(c) {
                        b.seniority(c)
                    } else {
                        z.priority.then_with(|| b.seniority(c))
                    };
                    if order.is_gt() {
                        bids[k].owed -= 1;
                        if bids[k].owed == 0 {
                            self.ready.push(k);
                        }
                    }
                }
            }
        }
    }
}

/// Retained scratch indexed by node and approach. Only occupied approaches
/// take part, and independent junctions run on the simulation pool.
#[derive(Default)]
pub struct Junctions {
    by_node: Vec<usize>,
    // The contest and the place in it of each approach lane's head.
    slots: Vec<[u32; 2]>,
    active: Vec<usize>,
    contests: Vec<Contest>,
    // The junction each lane leads into, `u32::MAX` for a lane without one that has rights of way,
    // with the lanes' revision and count it was built for.
    ahead: Vec<u32>,
    ahead_for: Option<(u64, usize)>,
    heads: Vec<Vec<Head>>,
}

// The first vehicle of an approach lane within reach of its junction.
#[derive(Clone, Copy)]
struct Head {
    node: u32,
    near: bool,
    car: usize,
    from: usize,
    body: LaneBody,
    // As the bid's.
    ahead: f32,
    leader: usize,
}

impl Junctions {
    // Written once a tick; the slots go with the lanes and are looked up by lane alone. O(1).
    fn bid(&self, from: usize, car: usize) -> Option<&Bid> {
        let &[contest, slot] = self.slots.get(from).filter(|&&slot| slot != NO_SLOT)?;
        let bid = self.contests.get(contest as usize)?.bids.get(slot as usize)?;
        (bid.car == car && bid.from == from).then_some(bid)
    }

    fn waiting(&self, from: usize, car: usize) -> Option<&Bid> {
        self.bid(from, car).filter(|bid| bid.blocker != NONE)
    }

    pub(crate) fn blocker(&self, from: usize, car: usize) -> Option<usize> {
        self.waiting(from, car).map(|bid| bid.blocker)
    }

    /// Whether the head goes on without regard to crossing vehicles.
    pub fn presses(&self, from: usize, car: usize) -> bool {
        self.bid(from, car).is_some_and(|bid| bid.presses)
    }

    // O(lanes) once after the lanes were rebuilt, else O(1).
    fn note_lanes(&mut self, ls: &LaneSystem) {
        let key = (ls.revision(), ls.lanes.len());
        if self.ahead_for == Some(key) {
            return;
        }
        self.ahead_for = Some(key);
        let ahead = |lane: &Lane| {
            lane.next_lanes.first()
                .filter(|&&turn| ls.movement(turn).is_some())
                .map_or(u32::MAX, |&turn| ls.lanes[turn].node_id as u32)
        };
        crate::thread_pools::install(|| {
            ls.lanes.par_iter().with_min_len(4_096).map(ahead).collect_into_vec(&mut self.ahead);
        });
    }

    /// The gap to the body ahead of the head that has left its lane, `f32::MAX` with none.
    pub(crate) fn gap_ahead(&self, from: usize, car: usize) -> f32 {
        self.bid(from, car).map_or(f32::MAX, |bid| bid.ahead)
    }

    /// The lane that holds the body the head stands right behind, short of its own line.
    pub(crate) fn behind(&self, from: usize, car: usize) -> Option<usize> {
        self.bid(from, car)
            .filter(|bid| bid.ahead <= crate::config::IDM_S_MIN + TOUCHING_M)
            .map(|bid| bid.leader)
    }

    /// Whether the head has no room yet behind the body that left its lane before it.
    pub(crate) fn follows(&self, from: usize, car: usize) -> bool {
        self.waiting(from, car).is_some_and(|bid| bid.following)
    }

    // The usual connector slot brake already holds a follower. Only a
    // separate conflicting stream needs a stop short of that entry.
    pub(crate) fn yields(&self, from: usize, car: usize) -> bool {
        self.waiting(from, car).is_some_and(|bid| !bid.following)
    }
}

impl AgentSystem {
    /// The right of way at every junction with a head near its line. O(lanes with agents) reads of
    /// one table row, plus O(heads within 80 m of a junction), both on the shared pool; the verdicts
    /// cost O(conflicts of the turn) for each head of a junction that has one near the line.
    pub(crate) fn prepare_junctions(
        &mut self, network: &TransitNetwork, graph: &RegionGraph, delta: f32,
    ) {
        let ls = &network.lane_system;
        let mut work = std::mem::take(&mut self.junctions);
        for (index, node) in work.active.drain(..).enumerate() {
            work.by_node[node] = NONE;
            for bid in work.contests[index].bids.drain(..) {
                work.slots[bid.from] = NO_SLOT;
            }
        }
        work.note_lanes(ls);
        work.slots.resize(ls.lanes.len(), NO_SLOT);
        work.by_node.resize(graph.node_count(), NONE);
        // Group the sparse bucket heads once. Each incoming lane belongs
        // to exactly one node and has a single place in that node's contest.
        let agents = &self.agents;
        let ahead = &work.ahead;
        let scan = |(lanes, heads): (&[usize], &mut Vec<Head>)| {
            heads.clear();
            for &from in lanes {
                let node = ahead[from];
                if node == u32::MAX {
                    continue;
                }
                let Some(&(_, car, _)) = self.lane_buckets[from].last() else { continue };
                let dist = ls.lanes[from].length - agents.lane_distance[car];
                if dist > 80. || agents.current_lane_id[car] != from
                    || agents.transit[car] != TRANSIT_NETWORK || agents.transit_mode[car] != MODE_CAR
                {
                    continue;
                }
                let body = self.lane_body_of(car);
                // A verdict acts on nobody who need not brake for the line yet, nor will once this
                // tick has moved it.
                let limit = lane_speed_limit(
                    TRANSIT_NETWORK, from, agents.current_edge[car], agents.vehicle_type[car], network, graph,
                );
                let speed = limit.max(agents.speed[car]);
                let left = dist - body.front() - speed * delta - 0.1;
                let near = left < speed * delta || braking_speed_for_distance(0., left) < speed;
                // It follows the body ahead from any distance, near or not: the turn is planned only
                // with a body on some way out of the lane.
                let (ahead, leader) = ls.lanes[from].next_lanes.iter()
                    .any(|&turn| !self.lane_buckets[turn].is_empty())
                    .then(|| self.planned_connector(car, network, graph))
                    .flatten()
                    .and_then(|turn| leader(turn, body.front() - dist, ls, &self.lane_buckets))
                    .unwrap_or((f32::MAX, NONE));
                heads.push(Head { node, near, car, from, body, ahead, leader });
            }
        };
        let chunks = self.dirty_lanes.len().div_ceil(SCAN_CHUNK);
        if work.heads.len() < chunks {
            work.heads.resize_with(chunks, Vec::new);
        }
        let heads = &mut work.heads[..chunks];
        if chunks <= 1 {
            self.dirty_lanes.chunks(SCAN_CHUNK).zip(heads.iter_mut()).for_each(scan);
        } else {
            crate::thread_pools::install(|| {
                self.dirty_lanes.par_chunks(SCAN_CHUNK).zip(heads.par_iter_mut()).for_each(scan);
            });
        }
        let mut near = 0;
        for head in heads.iter().flatten() {
            let node = head.node as usize;
            if work.by_node[node] == NONE {
                work.by_node[node] = work.active.len();
                work.active.push(node);
                if work.active.len() > work.contests.len() {
                    work.contests.push(Contest::default());
                }
                work.contests[work.by_node[node]].near = false;
            }
            let contest = &mut work.contests[work.by_node[node]];
            near += usize::from(head.near && !contest.near);
            contest.near |= head.near;
            let bids = &mut contest.bids;
            work.slots[head.from] = [work.by_node[node] as u32, bids.len() as u32];
            bids.push(Bid {
                car: head.car, from: head.from, turn: NONE, body: head.body, speed: 0., eta: 0.,
                wait: 0., blocker: NONE, following: false, presses: false, pending: false,
                lost: false, owed: 0, ahead: head.ahead, leader: head.leader,
            });
        }
        let buckets = &self.lane_buckets;
        let tails = TailRule::new(self.combinations, ls);
        let decide = |contest: &mut Contest| {
            if !contest.near {
                return;
            }
            for b in &mut contest.bids {
                let Some(turn) = self.planned_connector(b.car, network, graph) else { continue };
                let Some(movement) = ls.movement(turn) else { continue };
                let dist = ls.lanes[b.from].length - agents.lane_distance[b.car];
                b.turn = turn;
                b.speed = ls.turn_speed(turn);
                b.eta = dist.max(0.) / agents.speed[b.car].max(b.speed);
                if dist <= b.body.front() + 0.1 {
                    b.wait = agents.overtake_blocked_time_s[b.car];
                }
                let queue = &buckets[b.from];
                b.presses = b.wait >= PATIENCE_S || queue.len().checked_sub(1 + JAM_BEHIND)
                    .is_some_and(|k| ls.lanes[b.from].length - queue[k].0 <= JAM_M);
                let exit = ls.lanes[turn].next_lanes[0];
                b.blocker = if self.road_bodies.siren_behind(b.from)
                    || self.road_bodies.holds_turn(turn, ls)
                {
                    b.turn
                } else if let Some(other) = if b.presses {
                    walked(turn, ls, buckets)
                } else {
                    occupied(turn, b.body.front(), ls, buckets)
                } {
                    other
                } else if !lane_entry_slot_clear(turn, b.body, tails, buckets) {
                    b.following = true;
                    turn
                } else if b.ahead - dist < crate::config::IDM_S_MIN {
                    // No slot yet behind a car on a turn that parts from ours.
                    b.following = true;
                    b.leader
                } else if !b.presses && buckets[exit].first().is_some_and(|&(d, i, h)| {
                    agents.speed[i] == 0. && d < h + b.body.front() + crate::config::IDM_S_MIN
                }) && movement.conflicts.iter().any(|z| {
                    z.here[1] + b.body.rear() >= ls.lanes[turn].length
                }) {
                    // A standing exit would leave our rear on a shared stretch.
                    // A moving queue never reserves the box.
                    exit
                } else {
                    NONE
                };
                b.pending = b.blocker == NONE;
            }
            if contest.bids.len() > 1 {
                contest.decide(ls, &work.slots);
            }
        };
        let active = &mut work.contests[..work.active.len()];
        if near < 32 {
            active.iter_mut().for_each(decide);
        } else {
            crate::thread_pools::install(|| active.par_iter_mut().for_each(decide));
        }
        self.junctions = work;
    }
}
