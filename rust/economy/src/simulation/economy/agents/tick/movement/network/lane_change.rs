// SPDX-License-Identifier: GPL-3.0-or-later

//! Active network lane-change and conservative overtaking execution.

use super::super::super::super::{ACCESS_PLAN_VALID, MODE_CAR, TRANSIT_NETWORK};
use super::super::super::claims::LaneClaimContext;
use super::super::super::lane_nav::{
    junction_approach_lane, junction_approach_node, route_lane_group,
};
use super::super::super::slices::{MovementSlices, enter_lane};
use super::super::super::traffic::{
    LaneChangeKind, LaneChangeParams, OVERTAKE_COOLDOWN_S, choose_lane_change, claim_lane_entry,
    lane_body, lane_change_finished, lane_change_gap_clear, on_call_gap_m,
    planned_lane_change_target,
};
use crate::simulation::economy::agents::LaneEntry;
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::traffic_log;

// The lane car `i` must reach before the junction ahead, or `usize::MAX` outside its turn
// preparation window: the same selector as claim classification (`agent_turn_lane_target`).
// Kept out of line so the route column reads stay off the per-agent movement path. O(1) outside
// the window, O(D + L x C) inside it; no allocation, no route query.
//
// Safety: `i` must be unique to the current worker for every raw slice in `slices`.
#[inline(never)]
unsafe fn turn_lane_target(
    i: usize,
    lane_id: usize,
    lane_d: f32,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    slices: &MovementSlices,
) -> usize {
    unsafe {
        junction_approach_node(lane_id, lane_d, transit_network, graph)
            .and_then(|_| {
                junction_approach_lane(
                    lane_id,
                    *slices.cur_n.get(i),
                    slices.path.get(i),
                    *slices.path_idx.get(i),
                    *slices.access_flags.get(i),
                    *slices.planned_detach_n.get(i),
                    *slices.planned_detach_lane.get(i) as usize,
                    transit_network,
                    graph,
                )
            })
            .unwrap_or(usize::MAX)
    }
}

/// Applies active lane-change lifecycle, planned lane changes, and conservative overtaking.
///
/// Safety: `i` must be unique to the current worker for every raw slice in `slices`.
// Compiled in its caller's codegen unit: its inlining does not follow the crate's partition
// (see `handle_network_movement`).
#[inline]
pub(super) unsafe fn prepare_lane_change_and_overtake(
    i: usize,
    lane_id: usize,
    lane_buckets: &[Vec<LaneEntry>],
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    lane_claims: &LaneClaimContext<'_>,
    slices: &MovementSlices,
) -> usize {
    unsafe {
        let transit = *slices.transit.get(i);
        let lane_d = *slices.lane_d.get(i);
        if *slices.lane_change_from_lane.get(i) != u32::MAX
            && (transit != TRANSIT_NETWORK
                || lane_change_finished(
                    lane_d,
                    *slices.lane_change_start_d.get(i),
                    *slices.lane_change_length.get(i),
                ))
        {
            *slices.lane_change_from_lane.get_mut(i) = u32::MAX;
            *slices.lane_change_start_d.get_mut(i) = 0.0;
            *slices.lane_change_length.get_mut(i) = 0.0;
        }
        if *slices.tmode.get(i) != MODE_CAR
            || transit != TRANSIT_NETWORK
            || *slices.lane_change_from_lane.get(i) != u32::MAX
            || !lane_claims.agent_may_change_lanes(i)
        {
            return lane_id;
        }
        let speed = *slices.speed.get(i);
        let detach_lane_id = *slices.planned_detach_lane.get(i) as usize;
        let detach_lane_d = *slices.planned_detach_lane_d.get(i);
        let has_access_plan = (*slices.access_flags.get(i) & ACCESS_PLAN_VALID) != 0;
        let turn_preparation = transit_network.lane_system.needs_turn_preparation(lane_id);
        let body = lane_body(*slices.tmode.get(i), *slices.vehicle_type.get(i));
        let behind_m = |behind: usize| {
            on_call_gap_m(*slices.vehicle_type.get(behind), || {
                graph.edge(transit_network.lane_system.lanes[lane_id].edge_id).speed_limit
            })
        };
        let choice = choose_lane_change(
            LaneChangeParams {
                lane_id,
                lane_d,
                speed,
                detach_lane_id,
                detach_lane_d,
                has_access_plan,
                blocked_time: *slices.overtake_blocked_time.get(i),
                cooldown: *slices.overtake_cooldown.get(i),
                body,
            },
            transit_network,
            lane_buckets,
            if turn_preparation {
                turn_lane_target(i, lane_id, lane_d, transit_network, graph, slices)
            } else {
                usize::MAX
            },
            behind_m,
            || {
                route_lane_group(
                    lane_id,
                    slices.path.get(i),
                    *slices.path_idx.get(i),
                    *slices.access_flags.get(i),
                    *slices.planned_detach_n.get(i),
                    detach_lane_id,
                    transit_network,
                    graph,
                )
            },
        );
        let Some(choice) = choice else {
            if crate::debug::Channel::Traffic.enabled()
                && has_access_plan
                && let Some(target_lane_id) = planned_lane_change_target(
                    lane_id,
                    detach_lane_id,
                    lane_d,
                    detach_lane_d,
                    transit_network,
                )
            {
                let target_d = lane_d.min(transit_network.lane_system.lanes[target_lane_id].length);
                if !lane_buckets
                    .get(target_lane_id)
                    .is_some_and(|bucket| {
                        lane_change_gap_clear(bucket, body.centre(target_d), speed, body.half, behind_m)
                    })
                {
                    traffic_log!(
                        "[LANE_CHANGE_WAIT] agent={} lane={} target_lane={} lane_d={:.2} speed={:.2} reason=target-gap",
                        i,
                        lane_id,
                        target_lane_id,
                        lane_d,
                        speed,
                    );
                }
            }
            return lane_id;
        };
        if lane_claims.bodies.is_some_and(|b| {
            !b.changing_clear(lane_id, choice.target_lane_id, body.centre(lane_d), body.half, choice.length)
        }) {
            return lane_id;
        }
        if !claim_lane_entry(i, choice.target_lane_id, lane_claims) {
            traffic_log!(
                "[LANE_CHANGE_WAIT] agent={} lane={} target_lane={} reason=target-entry-claimed",
                i,
                lane_id,
                choice.target_lane_id,
            );
            return lane_id;
        }
        let target = &transit_network.lane_system.lanes[choice.target_lane_id];
        *slices.lane_change_from_lane.get_mut(i) = lane_id as u32;
        *slices.lane_change_start_d.get_mut(i) = lane_d;
        *slices.lane_change_length.get_mut(i) = choice.length;
        enter_lane!(
            slices,
            i,
            transit_network,
            choice.target_lane_id,
            lane_d.min(target.length),
            *slices.cur_n.get(i)
        );
        if choice.kind != LaneChangeKind::Planned {
            *slices.overtake_blocked_time.get_mut(i) = 0.0;
            *slices.overtake_cooldown.get_mut(i) = OVERTAKE_COOLDOWN_S;
        }
        let label = match choice.kind {
            LaneChangeKind::Planned => "LANE_CHANGE_START",
            LaneChangeKind::Overtake => "OVERTAKE_START",
            LaneChangeKind::Return => "OVERTAKE_RETURN",
        };
        traffic_log!(
            "[{}] agent={} edge={} from_lane={} to_lane={} start_d={:.2} length={:.2} speed={:.2} detach_lane={} detach_d={:.2}",
            label,
            i,
            target.edge_id,
            lane_id,
            choice.target_lane_id,
            lane_d,
            choice.length,
            speed,
            detach_lane_id,
            detach_lane_d,
        );
        choice.target_lane_id
    }
}
