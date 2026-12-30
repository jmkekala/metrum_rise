// SPDX-License-Identifier: GPL-3.0-or-later

//! Deterministic lane reservations and dynamic-handoff dispatch for movement.

use super::super::{
    ACCESS_FREIGHT_BORDER_DESTINATION, ACCESS_PLAN_VALID, ACCESS_ZERO_HOP_NODE_PATH, MODE_CAR,
    MODE_WALK, TRANSIT_ACCESS_EGRESS, TRANSIT_IMMIGRATING, TRANSIT_INTERSECTION, TRANSIT_NETWORK,
};
use super::access::{CROSSING_GIVE_UP_S, planned_detach_is_legal};
use super::lane_nav::{
    held_attach_origin, junction_approach_lane, junction_approach_node, lane_origin_node,
    route_lane_group,
};
use super::traffic::{
    LaneBody, LaneChangeParams, TailRule, choose_lane_change, join_hold, junction_car_speed,
    lane_attach_slot_clear, lane_body, lane_change_finished, lane_entry_slot_clear,
    planned_lane_change_target,
};
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::agents::LaneEntry;
use crate::simulation::economy::agents::cycling::{FootWay, foot_speed, foot_way};
use crate::simulation::economy::agents::data::{AgentSystem, AgentVec, MovementClaimMode};
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::lanes::{LaneSystem, LaneType};
use rayon::prelude::*;
use std::sync::atomic::{AtomicUsize, Ordering};

const CLAIM_REACH_EPS_M: f32 = 0.05;
// Batch independent classification and fixed lateral reservations to amortize Rayon dispatch.
const CLAIM_CLASSIFICATION_CHUNK: usize = 4_096;

/// Per-tick lane reservations and dispatch ownership.
pub(in crate::simulation::economy::agents::tick) struct LaneClaimContext<'a> {
    owners: &'a [AtomicUsize],
    modes: &'a [MovementClaimMode],
    pub(super) bodies: Option<&'a super::RoadBodies>,
    pub(super) junctions: Option<&'a super::Junctions>,
    // The serial part: an `Egress` step left to it may claim (`PERF-33`).
    serial_pass: bool,
    // The tail rule of the tick, for the entry tests that lead to a claim (`TRAFFIC-50`).
    tails: TailRule<'a>,
}

impl<'a> LaneClaimContext<'a> {
    /// Builds a context after fixed lateral reservations have completed.
    pub(in crate::simulation::economy::agents::tick) fn new(
        owners: &'a [AtomicUsize],
        modes: &'a [MovementClaimMode],
    ) -> Self {
        Self {
            owners,
            modes,
            bodies: None,
            junctions: None,
            serial_pass: false,
            tails: TailRule::OFF,
        }
    }

    /// The same context with the tick's tail rule.
    pub(in crate::simulation::economy::agents::tick) fn with_tails(
        self,
        tails: TailRule<'a>,
    ) -> Self {
        Self { tails, ..self }
    }

    /// The tick's tail rule.
    #[inline(always)]
    pub(in crate::simulation::economy::agents::tick) fn tails(&self) -> TailRule<'a> {
        self.tails
    }

    /// The same reservations for the serial part, where an `Egress` step runs whole.
    pub(in crate::simulation::economy::agents::tick) fn for_serial_pass(&self) -> Self {
        Self {
            owners: self.owners,
            modes: self.modes,
            bodies: self.bodies,
            junctions: self.junctions,
            serial_pass: true,
            tails: self.tails,
        }
    }

    pub(super) fn entry_clear(&self, lane: usize, body: LaneBody, buckets: &[Vec<LaneEntry>]) -> bool {
        lane_entry_slot_clear(lane, body, self.tails, buckets)
            && self.bodies.is_none_or(|b| b.gap(lane, body.centre(0.), body.half, None) >= crate::config::IDM_S_MIN)
    }

    /// [`Self::entry_clear`] for one that comes onto `lane` from no other lane, as from beyond a
    /// border: it waits while a service vehicle turns into the lane, whose body swings over the
    /// lane's start (`TRAFFIC-59`).
    pub(super) fn arrival_clear(&self, lane: usize, body: LaneBody, lanes: &LaneSystem, buckets: &[Vec<LaneEntry>]) -> bool {
        self.entry_clear(lane, body, buckets) && self.bodies.is_none_or(|b| !b.turns_into(lane, lanes))
    }

    /// [`join_hold`] on `lane`; a car on its way past a body there is let through as well.
    /// O(log bucket + log passes).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn join_hold(
        &self,
        lane: usize,
        bucket: &[LaneEntry],
        attach_d: f32,
        half: f32,
        me: usize,
        speed: impl Fn(usize) -> f32,
        lag: f32,
    ) -> (f32, bool) {
        let (stop, ready) = join_hold(bucket, attach_d, half, me, speed, lag);
        match self.bodies.and_then(|b| b.passer_before(lane, stop)) {
            Some(rear) => (rear, false),
            None => (stop, ready),
        }
    }

    pub(super) fn claimed(&self, lane: usize) -> bool {
        self.owners.get(lane).is_some_and(|o| o.load(Ordering::Relaxed) != usize::MAX)
    }

    /// Returns whether an agent may acquire an unreserved lane during movement.
    #[inline(always)]
    fn agent_is_serial(&self, agent_idx: usize) -> bool {
        self.modes.get(agent_idx).is_some_and(|&mode| {
            mode == MovementClaimMode::Dynamic
                || (self.serial_pass && mode == MovementClaimMode::Egress)
        })
    }

    /// Whether agent `i`'s egress step runs in the parallel part, where a step that may test or
    /// claim a lane is left untouched for the serial part (`PERF-33`). O(1).
    #[inline(always)]
    pub(in crate::simulation::economy::agents::tick) fn defers_egress(&self, agent_idx: usize) -> bool {
        !self.serial_pass
            && self
                .modes
                .get(agent_idx)
                .is_some_and(|&mode| mode == MovementClaimMode::Egress)
    }

    /// Returns whether this step can include a fixed or dynamically discovered lateral move.
    #[inline(always)]
    pub(in crate::simulation::economy::agents::tick) fn agent_may_change_lanes(
        &self,
        agent_idx: usize,
    ) -> bool {
        self.modes
            .get(agent_idx)
            .is_some_and(|&mode| mode != MovementClaimMode::Parallel)
    }

    /// Uses an existing reservation, or acquires a fresh lane in the serial handoff phase.
    /// An owner may reuse its reservation, including an entry followed by a frontage detach.
    #[inline(always)]
    pub(in crate::simulation::economy::agents::tick) fn claim_lane(
        &self,
        agent_idx: usize,
        lane_id: usize,
    ) -> bool {
        let Some(owner) = self.owners.get(lane_id) else {
            return false;
        };
        let current = owner.load(Ordering::Relaxed);
        if current != usize::MAX {
            return current == agent_idx;
        }
        let serial = self.agent_is_serial(agent_idx);
        debug_assert!(
            serial,
            "agent {agent_idx} requested an unreserved lane outside the serial handoff phase"
        );
        serial
            && owner
                .compare_exchange(usize::MAX, agent_idx, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
    }
}

// One read-only view of the current movement inputs; only lane-owner atomics are written here.
struct ClaimPreparation<'a> {
    bodies: &'a super::RoadBodies,
    allocator: &'a BuildingAllocator,
    network: &'a TransitNetwork,
    graph: &'a RegionGraph,
    lane_buckets: &'a [Vec<LaneEntry>],
    owners: &'a [AtomicUsize],
    tails: TailRule<'a>,
    delta: f32,
}

impl AgentSystem {
    /// Reserves fixed lateral moves by minimum agent ID and marks dynamic handoffs for serial work.
    /// Lane occupancy and empty owner slots must already have been prepared for this tick.
    pub(super) fn prepare_lane_claims(
        &mut self,
        allocator: &BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        delta: f32,
        n: usize,
    ) {
        self.movement_claim_modes
            .resize(n, MovementClaimMode::Parallel);
        let agents = &self.agents;
        let preparation = ClaimPreparation {
            bodies: &self.road_bodies,
            allocator,
            network: transit_network,
            graph,
            delta,
            lane_buckets: &self.lane_buckets,
            owners: &self.lane_claim_owner,
            tails: TailRule::new(self.combinations, &transit_network.lane_system),
        };
        let classify = |(chunk_idx, modes): (usize, &mut [MovementClaimMode])| {
            let start = chunk_idx * CLAIM_CLASSIFICATION_CHUNK;
            for (offset, mode) in modes.iter_mut().enumerate() {
                *mode = classify_agent_claims(agents, start + offset, &preparation);
            }
        };
        let modes = &mut self.movement_claim_modes;
        crate::thread_pools::install(|| {
            if n <= CLAIM_CLASSIFICATION_CHUNK || rayon::current_num_threads() == 1 {
                classify((0, modes));
            } else {
                // The commutative minimum selects the same owner regardless of worker scheduling.
                modes
                    .par_chunks_mut(CLAIM_CLASSIFICATION_CHUNK)
                    .enumerate()
                    .for_each(classify);
            }
        });
        #[cfg(any(test, feature = "test-support"))]
        if self.serial_egress {
            for mode in &mut self.movement_claim_modes {
                if *mode == MovementClaimMode::Egress {
                    *mode = MovementClaimMode::Dynamic;
                }
            }
        }
        #[cfg(any(test, feature = "test-support"))]
        crate::simulation::economy::agents::tick::contract_fixtures::add(crate::simulation::economy::agents::tick::contract_fixtures::Phase::ClaimAgents, n);
    }
}

#[inline(always)]
fn classify_agent_claims(
    agents: &AgentVec,
    i: usize,
    preparation: &ClaimPreparation<'_>,
) -> MovementClaimMode {
    match agents.transit[i] {
        TRANSIT_ACCESS_EGRESS => {
            if agents.transit_mode[i] != MODE_CAR {
                MovementClaimMode::Parallel
            } else if agents.crossing_lane[i] != u32::MAX {
                // Crossing, it holds an entry in the crossed lane's bucket, and the serial
                // crossing tests read the speed of every car there (`PARK-32`).
                MovementClaimMode::Dynamic
            } else {
                MovementClaimMode::Egress
            }
        }
        TRANSIT_NETWORK | TRANSIT_IMMIGRATING | TRANSIT_INTERSECTION => {
            classify_network_claims(agents, i, preparation)
        }
        _ => MovementClaimMode::Parallel,
    }
}

// A valid node-origin route whose first lane has no entry gap. `prepare_lane_entry` makes the same
// two checks (first-edge candidates for a path, the planned detach lane for a zero-hop route), so
// a full entry needs no serial handoff and no route retry. Empty or unplanned routes keep the
// ordinary deterministic repair. Cost per held agent and tick: O(node degree + lanes on the first
// edge) lookups plus one O(log bucket) gap test per lane; no allocation.
fn first_entry_is_held(agents: &AgentVec, i: usize, p: &ClaimPreparation<'_>) -> bool {
    if agents.transit_mode[i] == MODE_WALK || (agents.access_flags[i] & ACCESS_PLAN_VALID) == 0 {
        return false;
    }
    let node = agents.current_node[i];
    let path = &agents.current_path[i];
    let body = lane_body(agents.transit_mode[i], agents.vehicle_type[i]);
    let Some(&next) = path.get(agents.current_path_index[i]) else {
        // Zero-hop: the planned detach lane starts at this node.
        let detach_lane = agents.planned_detach_lane_id[i] as usize;
        return path.is_empty()
            && (agents.access_flags[i] & ACCESS_ZERO_HOP_NODE_PATH) != 0
            && detach_lane != usize::MAX
            && node == agents.planned_detach_node[i]
            && lane_origin_node(detach_lane, p.network, p.graph) == Some(node)
            && !lane_entry_slot_clear(detach_lane, body, p.tails, p.lane_buckets);
    };
    let Some(edge_id) = p.graph.get_edge_between_nodes(node, next) else {
        return false;
    };
    let forward = p.graph.edge(edge_id).start_node == node;
    let Some(ids) = p.network.lane_system.edge_lanes.get(&edge_id) else {
        return false;
    };
    let mut any = false;
    for &id in ids {
        let lane = &p.network.lane_system.lanes[id];
        if lane.is_fwd == forward && lane.lane_type == LaneType::Vehicle {
            any = true;
            if lane_entry_slot_clear(id, body, p.tails, p.lane_buckets) {
                return false;
            }
        }
    }
    any
}

#[inline(always)]
fn classify_network_claims(
    agents: &AgentVec,
    i: usize,
    preparation: &ClaimPreparation<'_>,
) -> MovementClaimMode {
    let network = preparation.network;
    let lane_id = agents.current_lane_id[i];
    if lane_id == usize::MAX || lane_id >= network.lane_system.lanes.len() {
        if lane_id == usize::MAX
            && let Some((attach_lane, attach_d)) = agents.pending_lane_attach(i)
        {
            // A car waiting at its attach point stays off the serial pass until the slot is
            // clear or its wait reaches `CROSSING_GIVE_UP_S`, from which it holds its place in
            // the lane (`TRAFFIC-45`); an invalid hold goes to the serial pass, which drops it.
            // O(log bucket), no allocation.
            let attach_lane = attach_lane as usize;
            let held = agents.crossing_wait_s[i].max(0.0) + preparation.delta < CROSSING_GIVE_UP_S
                && held_attach_origin(
                attach_lane,
                attach_d,
                agents.current_edge[i],
                network,
                preparation.graph,
            )
            .is_some()
                && preparation
                    .lane_buckets
                    .get(attach_lane)
                    .is_some_and(|bucket| {
                        let body = lane_body(agents.transit_mode[i], agents.vehicle_type[i]);
                        !lane_attach_slot_clear(bucket, body.centre(attach_d), body.half)
                    });
            return if held {
                MovementClaimMode::HeldEntry
            } else {
                MovementClaimMode::Dynamic
            };
        }
        return if lane_id == usize::MAX && first_entry_is_held(agents, i, preparation) {
            MovementClaimMode::HeldEntry
        } else {
            MovementClaimMode::Dynamic
        };
    }
    let remaining =
        agent_network_claim_distance(agents, i, network, preparation.graph) * preparation.delta;
    if remaining <= 0.0 {
        return MovementClaimMode::Parallel;
    }
    let lane_d = agents.lane_distance[i];
    let lane = &network.lane_system.lanes[lane_id];
    if remaining + CLAIM_REACH_EPS_M >= (lane.length - lane_d).max(0.0) {
        return MovementClaimMode::Dynamic;
    }

    // A replan or a detach can change which lane is claimed. Keep those moves in the dynamic phase.
    let target = agents.target_building[i];
    let entrances = &preparation.allocator.entrances;
    let has_plan = (agents.access_flags[i] & ACCESS_PLAN_VALID) != 0;
    if target != usize::MAX && (target >= entrances.len() || !has_plan) {
        return MovementClaimMode::Dynamic;
    }
    if has_plan {
        let detach_lane = agents.planned_detach_lane_id[i] as usize;
        if (target == usize::MAX
            && (agents.access_flags[i] & ACCESS_FREIGHT_BORDER_DESTINATION) == 0)
            || (target < entrances.len()
                && !planned_detach_is_legal(
                    agents.transit_mode[i],
                    &entrances[target],
                    detach_lane,
                    agents.planned_detach_lane_d[i],
                    agents.planned_detach_node[i],
                    network,
                    preparation.graph,
                ))
        {
            return MovementClaimMode::Dynamic;
        }
        let detach_d = agents.planned_detach_lane_d[i];
        if lane_d + remaining + CLAIM_REACH_EPS_M >= detach_d
            && (lane_id == detach_lane
                || planned_lane_change_target(lane_id, detach_lane, lane_d, detach_d, network)
                    .is_some())
        {
            return MovementClaimMode::Dynamic;
        }
    }

    if lane.edge_id != usize::MAX
        && agents.transit_mode[i] == MODE_CAR
        && agents.transit[i] == TRANSIT_NETWORK
        && let Some(target_lane) = agent_lane_change_target(agents, i, preparation)
    {
        let target_length = network.lane_system.lanes[target_lane].length;
        // Winning a move onto a shorter lane must not reach another handoff this tick.
        if remaining + CLAIM_REACH_EPS_M >= (target_length - lane_d.min(target_length)).max(0.0) {
            return MovementClaimMode::Dynamic;
        }
        preparation.owners[target_lane].fetch_min(i, Ordering::Relaxed);
        return MovementClaimMode::Lateral;
    }
    MovementClaimMode::Parallel
}

// Keep the lane-change decision out of the otherwise tiny per-agent classification loop.
#[inline(never)]
fn agent_lane_change_target(
    agents: &AgentVec,
    i: usize,
    preparation: &ClaimPreparation<'_>,
) -> Option<usize> {
    if agents.lane_change_from_lane_id[i] != u32::MAX
        && !lane_change_finished(
            agents.lane_distance[i],
            agents.lane_change_start_d[i],
            agents.lane_change_length_m[i],
        )
    {
        return None;
    }
    let turn_preparation = preparation
        .network
        .lane_system
        .needs_turn_preparation(agents.current_lane_id[i]);
    choose_lane_change(
        LaneChangeParams {
            lane_id: agents.current_lane_id[i],
            lane_d: agents.lane_distance[i],
            speed: agents.speed[i],
            detach_lane_id: agents.planned_detach_lane_id[i] as usize,
            detach_lane_d: agents.planned_detach_lane_d[i],
            has_access_plan: (agents.access_flags[i] & ACCESS_PLAN_VALID) != 0,
            blocked_time: agents.overtake_blocked_time_s[i],
            cooldown: agents.overtake_cooldown_s[i],
            body: lane_body(agents.transit_mode[i], agents.vehicle_type[i]),
        },
        preparation.network,
        preparation.lane_buckets,
        if turn_preparation {
            agent_turn_lane_target(agents, i, preparation)
        } else {
            usize::MAX
        },
        || {
            route_lane_group(
                agents.current_lane_id[i],
                &agents.current_path[i],
                agents.current_path_index[i],
                agents.access_flags[i],
                agents.planned_detach_node[i],
                agents.planned_detach_lane_id[i] as usize,
                preparation.network,
                preparation.graph,
            )
        },
    )
    .filter(|choice| {
        let body = lane_body(agents.transit_mode[i], agents.vehicle_type[i]);
        !preparation.bodies.active() || preparation.bodies.changing_clear(
            agents.current_lane_id[i], choice.target_lane_id, body.centre(agents.lane_distance[i]),
            body.half, choice.length,
        )
    })
    .map(|choice| choice.target_lane_id)
}

// The lane car `i` must reach before the junction ahead, or `usize::MAX` outside its turn
// preparation window; the same selector as the movement step's lane change. Kept out of line so
// the route column reads stay off the ordinary classification path. O(1) outside the window,
// O(D + L x C) inside it; no allocation, no route query.
#[inline(never)]
fn agent_turn_lane_target(
    agents: &AgentVec,
    i: usize,
    preparation: &ClaimPreparation<'_>,
) -> usize {
    junction_approach_node(
        agents.current_lane_id[i],
        agents.lane_distance[i],
        preparation.network,
        preparation.graph,
    )
    .and_then(|_| {
        junction_approach_lane(
            agents.current_lane_id[i],
            agents.current_node[i],
            &agents.current_path[i],
            agents.current_path_index[i],
            agents.access_flags[i],
            agents.planned_detach_node[i],
            agents.planned_detach_lane_id[i] as usize,
            preparation.network,
            preparation.graph,
        )
    })
    .unwrap_or(usize::MAX)
}

fn agent_network_claim_distance(
    agents: &AgentVec,
    i: usize,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
) -> f32 {
    if agents.transit_mode[i] != MODE_CAR {
        // The walker's own step this tick, as the movement pass takes it.
        let cycling = agents.cycling[i];
        let way = cycling
            .then(|| {
                let lanes = &transit_network.lane_system.lanes;
                Some(foot_way(lanes.get(agents.current_lane_id[i])?, graph))
            })
            .flatten();
        return foot_speed(agents.schedule_seed[i], cycling, way.unwrap_or(FootWay::Crossing));
    }
    if agents.transit[i] == TRANSIT_INTERSECTION {
        let lane_id = agents.current_lane_id[i];
        let turn_speed = transit_network.lane_system.turn_speed(lane_id);
        junction_car_speed(agents.speed[i]).min(turn_speed)
    } else {
        agents.speed[i]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::economy::agents::{MODE_WALK, TRANSIT_IN_BUILDING};
    use crate::simulation::network::lanes::Lane;

    fn claim_fixture(count: usize, idle: bool) -> (AgentSystem, TransitNetwork) {
        let mut network = TransitNetwork::new();
        network.lane_system.lanes.push(Lane {
            length: 1_000.0,
            ..Default::default()
        });
        let mut agents = AgentSystem::new();
        for idx in 0..count {
            let i = agents.spawn_housed_agent(usize::MAX, 0.0, 0.0);
            agents.transit_mode[i] = if idx % 8 == 2 { MODE_WALK } else { MODE_CAR };
            agents.transit[i] = if idle {
                TRANSIT_IN_BUILDING
            } else {
                match idx % 8 {
                    0 => TRANSIT_IN_BUILDING,
                    1 | 2 => TRANSIT_ACCESS_EGRESS,
                    7 => TRANSIT_INTERSECTION,
                    _ => TRANSIT_NETWORK,
                }
            };
            agents.current_lane_id[i] = if idx % 8 == 6 { usize::MAX } else { 0 };
            agents.lane_distance[i] = if matches!(idx % 8, 4 | 5) {
                995.0
            } else {
                10.0
            };
            agents.speed[i] = if idx % 8 == 5 { 0.0 } else { 10.0 };
        }
        (agents, network)
    }

    #[test]
    fn claim_preparation_replaces_every_dynamic_flag() {
        let allocator = BuildingAllocator::new();
        let graph = RegionGraph::new();
        for count in [8, 1_024, 32_768] {
            let (mut agents, network) = claim_fixture(count, false);
            agents
                .movement_claim_modes
                .resize(count, MovementClaimMode::Lateral);
            agents.lane_claim_owner.push(AtomicUsize::new(usize::MAX));
            agents.prepare_lane_claims(&allocator, &network, &graph, 1.0, count);
            for (idx, &mode) in agents.movement_claim_modes.iter().enumerate() {
                let expected = match idx % 8 {
                    1 => MovementClaimMode::Egress,
                    4 | 6 => MovementClaimMode::Dynamic,
                    _ => MovementClaimMode::Parallel,
                };
                assert_eq!(mode, expected, "agent {idx}");
            }
            assert_eq!(
                agents.lane_claim_owner[0].load(Ordering::Relaxed),
                usize::MAX
            );
            agents.transit.fill(TRANSIT_IN_BUILDING);
            agents.prepare_lane_claims(&allocator, &network, &graph, 1.0, count);
            assert!(
                agents
                    .movement_claim_modes
                    .iter()
                    .all(|&mode| mode == MovementClaimMode::Parallel)
            );
            agents.agents.clear();
            agents.prepare_lane_claims(&allocator, &network, &graph, 1.0, 0);
            assert!(agents.movement_claim_modes.is_empty());
        }
    }

    #[test]
    #[ignore = "manual matched release timing of lane-claim preparation"]
    fn benchmark_claim_preparation() {
        use std::{hint::black_box, time::Instant};

        let allocator = BuildingAllocator::new();
        let graph = RegionGraph::new();
        for count in [1_024, 16_384, 131_072, 1_048_576] {
            for idle in [true, false] {
                let (mut agents, network) = claim_fixture(count, idle);
                let mut samples = [0.0; 21];
                for _ in 0..3 {
                    agents.prepare_lane_claims(&allocator, &network, &graph, 1.0, count);
                }
                for sample in &mut samples {
                    let start = Instant::now();
                    for _ in 0..8 {
                        agents.prepare_lane_claims(
                            black_box(&allocator),
                            black_box(&network),
                            black_box(&graph),
                            black_box(1.0),
                            black_box(count),
                        );
                    }
                    *sample = start.elapsed().as_secs_f64() * 1_000.0 / 8.0;
                    black_box(&agents.movement_claim_modes);
                }
                assert_eq!(
                    agents
                        .movement_claim_modes
                        .iter()
                        .filter(|&&mode| mode == MovementClaimMode::Dynamic)
                        .count(),
                    if idle { 0 } else { count / 8 * 3 }
                );
                let checksum = agents
                    .movement_claim_modes
                    .iter()
                    .fold(0_u64, |hash, &mode| {
                        hash.wrapping_mul(31).wrapping_add(u64::from(mode as u8))
                    });
                samples.sort_by(f64::total_cmp);
                eprintln!(
                    "claim_preparation agents={count} mode={} median_ms={:.6} checksum={checksum}",
                    if idle { "idle" } else { "mixed" },
                    samples[10]
                );
            }
        }
    }
}
