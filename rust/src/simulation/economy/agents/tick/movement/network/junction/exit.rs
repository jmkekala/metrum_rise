// SPDX-License-Identifier: GPL-3.0-or-later

//! Connector-lane exit handling.

use super::super::super::super::claims::LaneClaimContext;
use super::super::super::super::slices::{MovementSlices, enter_lane};
use super::super::super::super::traffic::{
    claim_lane_entry, lane_body, lane_entry_slot_clear,
};
use super::LaneEndAction;
use crate::simulation::economy::agents::LaneEntry;
use crate::simulation::economy::agents::MODE_CAR;
use crate::simulation::network::TransitNetwork;
use crate::traffic_log;

pub(super) unsafe fn exit_connector_lane(
    i: usize,
    lane_id: usize,
    remaining_dist: f32,
    transit_network: &TransitNetwork,
    lane_buckets: &[Vec<LaneEntry>],
    lane_claims: &LaneClaimContext<'_>,
    slices: &MovementSlices,
) -> LaneEndAction {
    unsafe {
        let s_speed = &slices.speed;
        let s_path = &slices.path;
        let s_path_idx = &slices.path_idx;
        let s_lane_id = &slices.lane_id;
        let s_lane_d = &slices.lane_d;

        let lane = &transit_network.lane_system.lanes[lane_id];
        if !lane.next_lanes.is_empty() {
            let tgt_road_lane = lane.next_lanes[0];
            if tgt_road_lane < transit_network.lane_system.lanes.len() {
                // Distinct connectors can merge into the same road lane. Reserve that lane's
                // entry just as we do for connector entry and direct road continuations.
                if *slices.tmode.get(i) == MODE_CAR
                    && (!lane_entry_slot_clear(
                        tgt_road_lane,
                        lane_body(*slices.tmode.get(i), *slices.vehicle_type.get(i)),
                        lane_claims.tails(),
                        lane_buckets,
                    ) || !claim_lane_entry(i, tgt_road_lane, lane_claims))
                {
                    *s_lane_d.get_mut(i) = lane.length;
                    return LaneEndAction::Break;
                }
                let target_edge = transit_network.lane_system.lanes[tgt_road_lane].edge_id;
                traffic_log!(
                    "[JUNCTION_EXIT] agent={} node={} conn_lane={} conn_len={:.2} to_lane={} to_edge={} speed={:.2} remaining_dist={:.2} path_idx={}/{}",
                    i,
                    lane.node_id,
                    lane_id,
                    lane.length,
                    tgt_road_lane,
                    target_edge,
                    *s_speed.get(i),
                    remaining_dist,
                    *s_path_idx.get(i),
                    s_path.get(i).len(),
                );
                enter_lane!(
                    slices,
                    i,
                    transit_network,
                    tgt_road_lane,
                    0.0,
                    *slices.cur_n.get(i)
                );
                return LaneEndAction::KeepMoving;
            }
            traffic_log!(
                "[JUNCTION_MISSING_EXIT] agent={} node={} conn_lane={} conn_len={:.2} next_lane={} reason=invalid-target-lane",
                i,
                lane.node_id,
                lane_id,
                lane.length,
                tgt_road_lane,
            );
        } else {
            traffic_log!(
                "[JUNCTION_MISSING_EXIT] agent={} node={} conn_lane={} conn_len={:.2} reason=no-next-lane",
                i,
                lane.node_id,
                lane_id,
                lane.length,
            );
        }
        s_path.get_mut(i).clear();
        *s_lane_id.get_mut(i) = usize::MAX;
        LaneEndAction::Break
    }
}
