// SPDX-License-Identifier: GPL-3.0-or-later

//! IDM speed update phase for live vehicle traffic.

use super::super::{ACCESS_PLAN_VALID, MODE_CAR, TRANSIT_INTERSECTION, TRANSIT_NETWORK};
use super::gridlock::ring_approach_clear;
use super::lane_nav::planned_next_connector;
use super::runtime::{dispatch_agents, outlined};
use super::slices::RawSlice;
use super::traffic::{
    LANE_CHANGE_MIN_LENGTH_M, LaneBody, OVERTAKE_MIN_SPEED_GAIN_MS, TailRule,
    braking_speed_for_distance, idm_gap_bucket, idm_new_speed, lane_body,
    lane_change_gap_clear, lane_entry_slot_clear, limit_speed_change, live_lane_bucket_transit,
    on_call_gap_m,
    overtake_follow_gap, planned_lane_change_target, stopping_speed,
};
use crate::config::{
    CAR_JUNCTION_SPEED_MS, COMBINATION_BODY_LENGTH_M, DEFAULT_URBAN_ROAD_SPEED_MS, IDM_B,
};
use crate::simulation::economy::agents::{LaneEntry, ON_CALL_SPEED_FACTOR, on_call, top_speed};
use crate::simulation::economy::agents::data::AgentSystem;
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;

impl AgentSystem {
    /// Updates car speeds with IDM, turn braking, lane-change gating, and overtake timers.
    pub(super) fn update_idm_speeds(
        &mut self,
        delta: f32,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        n: usize,
        live_lane_agent_count: usize,
    ) {
        #[cfg(any(test, feature = "test-support"))]
        crate::simulation::economy::agents::tick::contract_fixtures::add(crate::simulation::economy::agents::tick::contract_fixtures::Phase::SpeedAgents, n);
        if live_lane_agent_count == 0 {
            self.reset_inactive_traffic_timers(delta, n);
            return;
        }
        // Two copies of the pass, chosen once a tick, so that a car in a city without a
        // combination pays nothing for the tail rule, not even a compare (`TRAFFIC-50`).
        if self.combinations > 0 {
            self.update_live_speeds::<true>(delta, transit_network, graph, n);
        } else {
            self.update_live_speeds::<false>(delta, transit_network, graph, n);
        }
    }

    // The pass over every agent; with `TAILS` a lane's head also keeps clear of a combination's
    // tail across its lane end. O(n log cars in a lane), plus with `TAILS` O(connectors out of
    // the lane) for a head within its braking distance; allocation-free.
    fn update_live_speeds<const TAILS: bool>(
        &mut self,
        delta: f32,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        n: usize,
    ) {
        {
            let s_transit_idm = RawSlice::new(&mut self.agents.transit);
            let s_tmode_idm = RawSlice::new(&mut self.agents.transit_mode);
            let s_lane_idm = RawSlice::new(&mut self.agents.current_lane_id);
            let s_lane_d_idm = RawSlice::new(&mut self.agents.lane_distance);
            let s_cur_e_idm = RawSlice::new(&mut self.agents.current_edge);
            let s_cur_n_idm = RawSlice::new(&mut self.agents.current_node);
            let s_path_idm = RawSlice::new(&mut self.agents.current_path);
            let s_path_idx_idm = RawSlice::new(&mut self.agents.current_path_index);
            let s_access_flags_idm = RawSlice::new(&mut self.agents.access_flags);
            let s_plan_detach_n_idm = RawSlice::new(&mut self.agents.planned_detach_node);
            let s_plan_detach_lane_idm = RawSlice::new(&mut self.agents.planned_detach_lane_id);
            let s_plan_detach_lane_d_idm = RawSlice::new(&mut self.agents.planned_detach_lane_d);
            let s_lane_change_from_idm = RawSlice::new(&mut self.agents.lane_change_from_lane_id);
            let s_overtake_blocked_idm = RawSlice::new(&mut self.agents.overtake_blocked_time_s);
            let s_overtake_cooldown_idm = RawSlice::new(&mut self.agents.overtake_cooldown_s);
            let s_speed_idm = RawSlice::new(&mut self.agents.speed);
            let vehicle_types: &[u8] = &self.agents.vehicle_type;
            let buckets: &Vec<Vec<LaneEntry>> = &self.lane_buckets;
            let tails = if TAILS {
                TailRule::new(self.combinations, &transit_network.lane_system)
            } else {
                TailRule::OFF
            };

            // The step of car `i`, whose overtake cooldown is `cooldown` after this tick.
            let drive = |i: usize, transit: u8, cooldown: f32| unsafe {
                let cur_spd = *s_speed_idm.get(i);
                let lid = *s_lane_idm.get(i);
                if lid >= transit_network.lane_system.lanes.len() {
                    stand_without_lane(i, &s_speed_idm, &s_overtake_blocked_idm);
                    return;
                }
                let my_d = *s_lane_d_idm.get(i);
                let eid = *s_cur_e_idm.get(i);
                // A car's body (`TRAFFIC-38`): one byte read at this pass's own index.
                let body = lane_body(MODE_CAR, vehicle_types[i]);

                let v_max = lane_speed_limit(transit, lid, eid, vehicle_types[i], transit_network, graph)
                    .min(top_speed(vehicle_types[i]));
                let gap = if lid < buckets.len() {
                    idm_gap_bucket(&buckets[lid], body.centre(my_d), body.half)
                } else {
                    f32::MAX
                };
                let body_gap = if self.road_bodies.active() {
                    self.road_bodies.agent_gap(
                        lid, self.agents.render_id[i], body.centre(my_d), body.half,
                    )
                } else {
                    f32::MAX
                };
                // What a vehicle on a call may drive in this tick: up to the one ahead, as following
                // alone does not stop it in time (`TRAFFIC-70`).
                let room = if on_call(vehicle_types[i]) && gap < f32::MAX {
                    (gap - crate::config::IDM_S_MIN).max(0.)
                } else {
                    f32::MAX
                };
                let gap = gap.min(body_gap.max(crate::config::IDM_S_MIN));
                // A head follows the car that has just left its lane as it did before the mouth.
                let ahead = if transit == TRANSIT_NETWORK && gap >= body_gap {
                    self.junctions.gap_ahead(lid, i)
                } else {
                    f32::MAX
                };
                let mut target_speed =
                    idm_new_speed(cur_spd, v_max, gap.min(ahead.max(crate::config::IDM_S_MIN)), delta);
                if self.road_bodies.active() {
                    target_speed = target_speed.min(self.road_bodies.siren_speed(self.agents.render_id[i], lid, v_max));
                }
                if body_gap < f32::MAX {
                    target_speed = target_speed.min(braking_speed_for_distance(0., body_gap));
                }
                let route = || {
                    let planned_detach_lane_id = *s_plan_detach_lane_idm.get(i) as usize;
                    planned_next_connector(
                        lid,
                        *s_cur_n_idm.get(i),
                        s_path_idm.get(i),
                        *s_path_idx_idm.get(i),
                        *s_access_flags_idm.get(i),
                        *s_plan_detach_n_idm.get(i),
                        planned_detach_lane_id,
                        transit_network,
                        graph,
                    )
                };
                let lane_change = || {
                    (*s_lane_change_from_idm.get(i) == u32::MAX
                        && (*s_access_flags_idm.get(i) & ACCESS_PLAN_VALID) != 0)
                        .then(|| {
                            (
                                *s_plan_detach_lane_idm.get(i) as usize,
                                *s_plan_detach_lane_d_idm.get(i),
                            )
                        })
                };
                if let Some(cap) = braking_cap(
                    transit,
                    lid,
                    my_d,
                    body,
                    cur_spd,
                    v_max,
                    gap,
                    route,
                    lane_change,
                    transit_network,
                    tails,
                    buckets,
                    |behind| on_call_gap_m(vehicle_types[behind], || graph.edge(eid).speed_limit),
                ) {
                    target_speed = target_speed.min(cap);
                }

                let yielding = transit == TRANSIT_NETWORK && gap >= body_gap
                    && self.junctions.yields(lid, i);
                // Metres to the line, read only for one that stops there or has waited.
                let waiting = yielding || (transit == TRANSIT_NETWORK && gap >= body_gap
                    && *s_overtake_blocked_idm.get(i) > 0.);
                let stop = if waiting {
                    let front = body.centre(my_d) + body.half;
                    (transit_network.lane_system.lanes[lid].length - front).max(0.)
                } else {
                    f32::MAX
                };
                if yielding {
                    target_speed = target_speed.min(braking_speed_for_distance(0., stop));
                }
                let traffic_blocked = transit == TRANSIT_NETWORK
                    && *s_lane_change_from_idm.get(i) == u32::MAX
                    && cooldown <= 0.0
                    && gap < overtake_follow_gap(cur_spd, body.half)
                    && cur_spd + OVERTAKE_MIN_SPEED_GAIN_MS < v_max;
                // Inside the end buffer no overtake can start. Keep the saved
                // blocked timer running for a head waiting at the line until it has left it:
                // a tick with its way clear is no start yet, and the next may close it again.
                if traffic_blocked || (waiting && stop <= 0.1) {
                    *s_overtake_blocked_idm.get_mut(i) += delta;
                } else {
                    *s_overtake_blocked_idm.get_mut(i) = 0.0;
                }

                // This phase reads only this agent's speed; the shared lane snapshot holds distances.
                let mut speed = limit_speed_change(cur_spd, target_speed, delta);
                if TAILS
                    && gap == f32::MAX
                    && let Some(stop_m) = tail_stop_m(
                        transit, lid, my_d, body, cur_spd.max(v_max), route, transit_network,
                        tails, buckets,
                    )
                {
                    speed = speed_behind_tail(cur_spd, speed, stop_m, delta);
                }
                let available = if yielding { stop.min(body_gap) } else { body_gap }.min(ahead.max(0.)).min(room);
                if available < f32::MAX && delta > 0. {
                    speed = speed.min(available / delta);
                }
                *s_speed_idm.get_mut(i) = speed;
            };
            // Most agents are no cars on the road: their turn stays a few loads in this loop, and
            // only a car pays for the stack frame of the rules above.
            dispatch_agents(n, |i| unsafe {
                let transit = *s_transit_idm.get(i);
                let cooldown = (*s_overtake_cooldown_idm.get(i) - delta).max(0.0);
                *s_overtake_cooldown_idm.get_mut(i) = cooldown;
                if live_lane_bucket_transit(transit) && *s_tmode_idm.get(i) == MODE_CAR {
                    outlined(|| drive(i, transit, cooldown));
                } else {
                    *s_overtake_blocked_idm.get_mut(i) = 0.0;
                }
            });
        }
    }

    fn reset_inactive_traffic_timers(&mut self, delta: f32, n: usize) {
        let s_overtake_blocked = RawSlice::new(&mut self.agents.overtake_blocked_time_s);
        let s_overtake_cooldown = RawSlice::new(&mut self.agents.overtake_cooldown_s);

        dispatch_agents(n, |i| unsafe {
            if *s_overtake_blocked.get(i) != 0.0 {
                *s_overtake_blocked.get_mut(i) = 0.0;
            }
            let cooldown = *s_overtake_cooldown.get(i);
            if cooldown > 0.0 {
                *s_overtake_cooldown.get_mut(i) = (cooldown - delta).max(0.0);
            }
        });
    }
}

/// What the speed pass holds a live car to besides its own following (`RENDER-66`): the brake
/// lamps read it, so they light exactly when the next tick would slow the car down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpeedOutlook {
    /// The lane's limit for the car (`lane_speed_limit`).
    pub v_max: f32,
    /// The IDM gap to the car ahead in the lane, `f32::MAX` with none.
    pub gap: f32,
    /// The lowest braking cap (a blocked exit lane, a junction approach or a blocked lane
    /// change), `f32::INFINITY` with none.
    pub cap: f32,
}

impl AgentSystem {
    /// The speed pass's view of car `i` on the current state, `None` unless it is a car on a
    /// live lane: what the next tick's speed update would read, so a pure function of the
    /// state. The lane buckets are those the last tick rebuilt after its movement. O(log cars
    /// in its lane), plus near its lane end the planned connector and one entry-slot test, as
    /// in the pass; no allocation.
    pub fn speed_outlook(
        &self,
        i: usize,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Option<SpeedOutlook> {
        let agents = &self.agents;
        let transit = agents.transit[i];
        let lid = agents.current_lane_id[i];
        if !live_lane_bucket_transit(transit)
            || agents.transit_mode[i] != MODE_CAR
            || lid >= transit_network.lane_system.lanes.len()
        {
            return None;
        }
        let (my_d, speed) = (agents.lane_distance[i], agents.speed[i]);
        let buckets = &self.lane_buckets;
        let body = self.lane_body_of(i);
        let tails = TailRule::new(self.combinations, &transit_network.lane_system);
        let vehicle = agents.vehicle_type[i];
        let v_max = lane_speed_limit(
            transit, lid, agents.current_edge[i], vehicle, transit_network, graph,
        )
        .min(top_speed(vehicle));
        let gap = buckets
            .get(lid)
            .map_or(f32::MAX, |bucket| idm_gap_bucket(bucket, body.centre(my_d), body.half));
        let gap = gap.min(self.road_bodies.agent_gap(lid, agents.render_id[i], body.centre(my_d), body.half)
            .max(crate::config::IDM_S_MIN));
        let route = || self.planned_connector(i, transit_network, graph);
        let lane_change = || {
            (agents.lane_change_from_lane_id[i] == u32::MAX
                && agents.access_flags[i] & ACCESS_PLAN_VALID != 0)
                .then(|| {
                    (
                        agents.planned_detach_lane_id[i] as usize,
                        agents.planned_detach_lane_d[i],
                    )
                })
        };
        let mut cap = braking_cap(
            transit,
            lid,
            my_d,
            body,
            speed,
            v_max,
            gap,
            route,
            lane_change,
            transit_network,
            tails,
            buckets,
            |behind| {
                on_call_gap_m(agents.vehicle_type[behind], || {
                    graph.edge(agents.current_edge[i]).speed_limit
                })
            },
        )
        .unwrap_or(f32::INFINITY);
        if gap == f32::MAX
            && let Some(stop_m) = tail_stop_m(
                transit, lid, my_d, body, speed.max(v_max), route, transit_network, tails, buckets,
            )
        {
            cap = cap.min(braking_speed_for_distance(0.0, stop_m));
        }
        let v_max = self.road_bodies.siren_speed(agents.render_id[i], lid, v_max);
        if self.junctions.yields(lid, i) {
            let front = body.centre(my_d) + body.half;
            let stop = (transit_network.lane_system.lanes[lid].length - front).max(0.);
            cap = cap.min(braking_speed_for_distance(0., stop));
        }
        let ahead = self.junctions.gap_ahead(lid, i);
        Some(SpeedOutlook { v_max, gap: gap.min(ahead.max(crate::config::IDM_S_MIN)), cap })
    }
}

impl AgentSystem {
    /// The connector car `i` takes after its current road lane, as the speed pass and the
    /// junction step choose it: `planned_next_connector` on its route. `None` off a road lane or
    /// at the end of its trip. O(connectors at the lane's end node); no allocation.
    pub fn planned_connector(
        &self,
        i: usize,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Option<usize> {
        let agents = &self.agents;
        let lid = agents.current_lane_id[i];
        (lid < transit_network.lane_system.lanes.len())
            .then(|| {
                planned_next_connector(
                    lid,
                    agents.current_node[i],
                    &agents.current_path[i],
                    agents.current_path_index[i],
                    agents.access_flags[i],
                    agents.planned_detach_node[i],
                    agents.planned_detach_lane_id[i] as usize,
                    transit_network,
                    graph,
                )
            })
            .flatten()
    }
}

// The most a live car of `vehicle_type` drives on lane `lid` of edge `eid`: a connector's turn speed,
// else its road's limit, or more on a call but not on a roundabout's ring. O(1).
#[inline(always)]
pub(super) fn lane_speed_limit(
    transit: u8,
    lid: usize,
    eid: usize,
    vehicle_type: u8,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
) -> f32 {
    if transit == TRANSIT_INTERSECTION {
        transit_network.lane_system.turn_speed(lid)
    } else if eid != usize::MAX && eid < graph.edge_count() {
        let edge = graph.edge(eid);
        if on_call(vehicle_type) && edge.roundabout.is_none() {
            edge.speed_limit * ON_CALL_SPEED_FACTOR
        } else {
            edge.speed_limit
        }
    } else {
        DEFAULT_URBAN_ROAD_SPEED_MS
    }
}

// How far the head `body` of lane `lid`, at `my_d`, may drive before it stands behind a
// combination's tail across its lane end (`TRAFFIC-50`): its way to the lane end and the room past
// it, below zero once it is nearer than the standstill gap; `None` with no tail there, or with
// the lane end too far off to brake for at `speed` yet. O(connectors out of the lane).
#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn tail_stop_m(
    transit: u8,
    lid: usize,
    my_d: f32,
    body: LaneBody,
    speed: f32,
    route: impl FnOnce() -> Option<usize>,
    transit_network: &TransitNetwork,
    tails: TailRule<'_>,
    buckets: &[Vec<LaneEntry>],
) -> Option<f32> {
    if !tails.is_on() {
        return None;
    }
    let lane = transit_network.lane_system.lanes.get(lid)?;
    let to_end = lane.length - my_d;
    // The tail stands at most a combination's length nearer than the lane end.
    if to_end > junction_brake_lookahead_m(speed) + COMBINATION_BODY_LENGTH_M {
        return None;
    }
    let next = if transit == TRANSIT_INTERSECTION {
        lane.next_lanes.first().copied()
    } else {
        route()
    };
    tails.ahead(lid, next, body, buckets).map(|tail| to_end + tail.room)
}

// The speed of a head that drives at `current` and would drive on at `speed`, `stop_m` short of
// its stop point behind a tail: braking comfortably to stand there, and never past it in one step.
// The tail only moves on, so a head held so from tick to tick never touches it. A tail that comes
// to lie nearer all at once (its truck joined the exit lane from another arm) is braked for at the
// ordinary rate.
#[inline(always)]
fn speed_behind_tail(current: f32, speed: f32, stop_m: f32, delta: f32) -> f32 {
    let braked = speed.min(limit_speed_change(current, stopping_speed(stop_m, delta), delta));
    if stop_m >= 0.0 {
        braked.min(stop_m / delta)
    } else {
        braked
    }
}

// The lowest speed the pass brakes a live car toward, if any: a connector head's blocked exit
// lane, a road lane's junction approach and a blocked planned lane change. `route` gives the
// planned connector and `lane_change` the planned detach lane and distance when a lane change
// toward it may be pending; both are read only where the pass needs them.
#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn braking_cap(
    transit: u8,
    lid: usize,
    my_d: f32,
    body: LaneBody,
    cur_spd: f32,
    v_max: f32,
    gap: f32,
    route: impl FnOnce() -> Option<usize>,
    lane_change: impl FnOnce() -> Option<(usize, f32)>,
    transit_network: &TransitNetwork,
    tails: TailRule<'_>,
    buckets: &[Vec<LaneEntry>],
    behind_m: impl Fn(usize) -> f32,
) -> Option<f32> {
    if transit == TRANSIT_INTERSECTION && gap == f32::MAX {
        // `TRAFFIC-16`: a connector head brakes for its exit lane's entry slot, as a road lane
        // brakes for its connector's below, so it stands at 0 while the exit is blocked. The
        // exit is the lane that `exit_connector_lane` enters. One O(log bucket) slot test per
        // connector head, no allocation.
        let connector = transit_network.lane_system.lanes.get(lid)?;
        let &exit_lane = connector.next_lanes.first()?;
        if lane_entry_slot_clear(exit_lane, body, tails, buckets) {
            return None;
        }
        let dist_to_end = (connector.length - my_d).max(0.0);
        return Some(braking_speed_for_distance(0.0, dist_to_end));
    }
    if transit != TRANSIT_NETWORK {
        return None;
    }
    let lane = transit_network.lane_system.lanes.get(lid)?;
    let mut cap = None::<f32>;
    let dist_to_end = (lane.length - my_d).max(0.0);
    if lane.edge_id != usize::MAX && dist_to_end <= junction_brake_lookahead_m(cur_spd.max(v_max))
        && let Some(connector_id) = route()
    {
        let turn_target = transit_network
            .lane_system
            .lanes
            .get(connector_id)
            .map(|connector| {
                let open = if connector.ring_entry.is_some() {
                    ring_approach_clear(lid, connector_id, body, transit_network, tails, buckets)
                } else {
                    lane_entry_slot_clear(connector_id, body, tails, buckets)
                };
                if open {
                    transit_network.lane_system.turn_speed(connector_id)
                } else {
                    0.0
                }
            })
            .unwrap_or(CAR_JUNCTION_SPEED_MS);
        cap = Some(braking_speed_for_distance(turn_target, dist_to_end));
    }
    if let Some((planned_detach_lane_id, planned_detach_lane_d)) = lane_change()
        && let Some(target_lane_id) = planned_lane_change_target(
            lid,
            planned_detach_lane_id,
            my_d,
            planned_detach_lane_d,
            transit_network,
        )
    {
        let target_gap_clear = buckets
            .get(target_lane_id)
            .map(|bucket| lane_change_gap_clear(bucket, body.centre(my_d), cur_spd, body.half, &behind_m))
            .unwrap_or(false);
        if !target_gap_clear {
            let stop_before_lane_change =
                (planned_detach_lane_d - my_d - LANE_CHANGE_MIN_LENGTH_M).max(0.0);
            let lane_change_cap = braking_speed_for_distance(0.0, stop_before_lane_change);
            cap = Some(cap.map_or(lane_change_cap, |cap| cap.min(lane_change_cap)));
        }
    }
    cap
}

// A car in the network with no lane does not move: it stands at a node (dropped off a connector
// by a road edit, or past the end of its path), waits for its attach slot
// (`ACCESS_LANE_ATTACH_PENDING`), is frozen for its parking recovery, or is off the network. Its
// speed is 0 until it enters a lane, which seeds the speed it drives on with (`TRAFFIC-33`).
// Before, the pass accelerated it towards the road's limit while it stood. O(1).
//
// Safety: `i` must be unique to the current worker for both slices.
#[inline(always)]
unsafe fn stand_without_lane(i: usize, speed: &RawSlice<f32>, overtake_blocked: &RawSlice<f32>) {
    unsafe {
        *speed.get_mut(i) = 0.0;
        *overtake_blocked.get_mut(i) = 0.0;
    }
}

#[inline(always)]
fn junction_brake_lookahead_m(speed: f32) -> f32 {
    const JUNCTION_LOOKAHEAD_MARGIN_M: f32 = 20.0;
    let speed = speed.max(0.0);
    speed * speed / (2.0 * IDM_B) + JUNCTION_LOOKAHEAD_MARGIN_M
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::economy::agents::{MODE_WALK, TRANSIT_IN_BUILDING};
    use crate::simulation::network::graph::Edge;
    use crate::simulation::network::lanes::{Lane, LaneType};
    use crate::simulation::network::types::{NodeType, TransitFlags, TransitType};
    use godot::prelude::Vector3;

    fn speed_fixture(
        count: usize,
        mode: &str,
        reverse: bool,
    ) -> (AgentSystem, TransitNetwork, RegionGraph, usize) {
        let length = count as f32 * 16.0 + 1_000.0;
        let geometry = vec![Vector3::ZERO, Vector3::new(length, 0.0, 0.0)];
        let mut graph = RegionGraph::new();
        let start = graph.add_node(geometry[0], NodeType::Junction);
        let end = graph.add_node(geometry[1], NodeType::Junction);
        let edge = graph.add_edge(Edge {
            start_node: start,
            end_node: end,
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
            sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
            fwd_lanes: 1,
            width: 7.0,
            speed_limit: 20.0,
            physical_length: length,
            geometry: geometry.clone(),
            physical_geometry: geometry.clone(),
            ..Default::default()
        });
        let mut network = TransitNetwork::new();
        for edge_id in [edge, usize::MAX] {
            network.lane_system.lanes.push(Lane {
                geometry: geometry.clone(),
                length,
                edge_id,
                lane_type: LaneType::Vehicle,
                ..Default::default()
            });
        }
        let mut agents = AgentSystem::new();
        for slot in 0..count {
            let idx = if reverse { count - 1 - slot } else { slot };
            let i = agents.spawn_housed_agent(usize::MAX, idx as f32 * 16.0, 0.0);
            let kind = if mode == "mixed" { idx % 4 } else { 0 };
            agents.transit[i] = if mode == "idle" || kind == 2 {
                TRANSIT_IN_BUILDING
            } else if kind == 3 {
                TRANSIT_INTERSECTION
            } else {
                TRANSIT_NETWORK
            };
            agents.transit_mode[i] = if kind == 1 { MODE_WALK } else { MODE_CAR };
            agents.current_lane_id[i] = usize::from(kind == 3);
            agents.current_edge[i] = if kind == 3 { usize::MAX } else { edge };
            agents.lane_distance[i] = idx as f32 * 16.0;
            agents.speed[i] = 4.0 + (idx % 16) as f32;
            agents.overtake_blocked_time_s[i] = 5.0;
            agents.overtake_cooldown_s[i] = 0.5;
        }
        let (_, live) = agents.prepare_lane_buckets_for_tick(&network, count);
        (agents, network, graph, live)
    }

    #[test]
    fn speed_updates_are_independent_of_storage_order_and_worker_count() {
        for mode in ["road", "mixed", "idle"] {
            let mut reference = None;
            for workers in [1, 8] {
                let pool = rayon::ThreadPoolBuilder::new()
                    .num_threads(workers)
                    .build()
                    .unwrap();
                for reverse in [false, true] {
                    let (mut agents, network, graph, live) = speed_fixture(32_768, mode, reverse);
                    let initial_speeds = agents.speed.clone();
                    pool.install(|| {
                        for _ in 0..6 {
                            agents.update_idm_speeds(0.1, &network, &graph, 32_768, live);
                        }
                    });
                    assert!(agents.overtake_cooldown_s.iter().all(|&value| value == 0.0));
                    if mode == "idle" {
                        assert_eq!(agents.speed, initial_speeds);
                        assert!(
                            agents
                                .overtake_blocked_time_s
                                .iter()
                                .all(|&value| value == 0.0)
                        );
                    } else {
                        assert_ne!(agents.speed, initial_speeds);
                    }
                    let mut state: Vec<_> = agents
                        .speed
                        .iter()
                        .zip(&agents.overtake_blocked_time_s)
                        .zip(&agents.overtake_cooldown_s)
                        .map(|((&speed, &blocked), &cooldown)| {
                            (speed.to_bits(), blocked.to_bits(), cooldown.to_bits())
                        })
                        .collect();
                    if reverse {
                        state.reverse();
                    }
                    if let Some(expected) = &reference {
                        assert_eq!(
                            &state, expected,
                            "mode={mode} workers={workers} reverse={reverse}"
                        );
                    } else {
                        reference = Some(state);
                    }
                }
            }
        }
    }

    // `CIV-04`: a vehicle on a call drives 1.4 times a road's limit, every other type the limit, and
    // all of them a connector's turn speed and a ring's own.
    #[test]
    fn only_a_vehicle_on_a_call_drives_faster_and_only_on_a_road() {
        use crate::simulation::economy::agents::VEHICLE_AMBULANCE;
        use crate::simulation::network::graph::RoundaboutRing;
        let (_, network, mut graph, _) = speed_fixture(1, "road", false);
        let limit = graph.edge(0).speed_limit;
        let turn = network.lane_system.turn_speed(1);
        for ring in [false, true] {
            graph.edge_mut(0).roundabout =
                ring.then_some(RoundaboutRing { centre: Default::default(), radius_m: 15.0 });
            for vehicle in 0..=u8::MAX {
                let of = |transit, lane, edge| {
                    lane_speed_limit(transit, lane, edge, vehicle, &network, &graph)
                };
                let faster = vehicle == VEHICLE_AMBULANCE && !ring;
                let road = if faster { limit * 1.4 } else { limit };
                assert_eq!(of(TRANSIT_NETWORK, 0, 0), road, "type {vehicle}, ring {ring}");
                assert_eq!(of(TRANSIT_INTERSECTION, 1, usize::MAX), turn, "type {vehicle}");
            }
        }
    }

    // `TRAFFIC-33`: a car in the network with no lane stands at speed 0, one starting from rest
    // and one with a stale speed alike, whether or not other cars are on lanes. Before, the pass
    // accelerated it towards the road's limit (the user's dump: 13.89 m/s in a junction).
    #[test]
    fn a_car_with_no_lane_stands_at_speed_zero() {
        for others_on_lanes in [true, false] {
            let (mut agents, network, graph, _) = speed_fixture(4, "road", false);
            let lane_less = if others_on_lanes { 0..2 } else { 0..4 };
            for i in lane_less.clone() {
                agents.current_lane_id[i] = usize::MAX;
                agents.speed[i] = if i == 0 { 0.0 } else { 9.0 };
            }
            agents.invalidate_lane_bucket_snapshot();
            let (_, live) = agents.prepare_lane_buckets_for_tick(&network, 4);
            for _ in 0..6 {
                agents.update_idm_speeds(0.1, &network, &graph, 4, live);
            }
            for i in 0..4 {
                if lane_less.contains(&i) {
                    assert_eq!(agents.speed[i], 0.0, "lane-less car {i}");
                    assert_eq!(agents.overtake_blocked_time_s[i], 0.0);
                } else {
                    assert!(agents.speed[i] > 0.0, "car {i} on its lane drives");
                }
            }
        }
    }

    #[test]
    #[ignore = "manual matched release timing of the isolated speed-update phase"]
    fn benchmark_speed_update() {
        use std::{hint::black_box, time::Instant};
        for count in [1_024, 16_384, 131_072, 1_048_576] {
            for mode in ["road", "mixed", "idle"] {
                let (mut agents, network, graph, live) = speed_fixture(count, mode, false);
                for _ in 0..3 {
                    agents.update_idm_speeds(0.1, &network, &graph, count, live);
                }
                let mut samples = [0.0; 21];
                for sample in &mut samples {
                    let start = Instant::now();
                    for _ in 0..8 {
                        agents.update_idm_speeds(
                            black_box(0.1),
                            black_box(&network),
                            black_box(&graph),
                            black_box(count),
                            black_box(live),
                        );
                    }
                    *sample = start.elapsed().as_secs_f64() * 1_000.0 / 8.0;
                }
                let checksum = agents
                    .speed
                    .iter()
                    .chain(&agents.overtake_blocked_time_s)
                    .chain(&agents.overtake_cooldown_s)
                    .fold(0_u64, |hash, value| {
                        hash.wrapping_mul(31)
                            .wrapping_add(u64::from(value.to_bits()))
                    });
                black_box(&agents);
                samples.sort_by(f64::total_cmp);
                eprintln!(
                    "speed_update agents={count} mode={mode} median_ms={:.6} checksum={checksum}",
                    samples[10]
                );
            }
        }
    }
}
