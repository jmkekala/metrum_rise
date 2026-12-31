// SPDX-License-Identifier: GPL-3.0-or-later

//! Traffic movement helpers for car following, junctions, and lane changes.

mod idm;
mod junction;
mod lane_change;
mod occupancy;
pub(super) mod road_bodies;
pub(crate) use road_bodies::RoadBodies;
mod yielding;
pub(crate) use yielding::{Junctions, occupied, walked};
mod tail;

pub use idm::idm_acceleration;
pub(super) use idm::{braking_speed_for_distance, idm_new_speed, limit_speed_change};
pub use junction::connector_turn_speed;
pub(super) use junction::{junction_car_speed, junction_entry_speed};
pub(super) use lane_change::{
    LANE_CHANGE_FINISH_EPS_M, LANE_CHANGE_MIN_LENGTH_M, LaneChangeKind, LaneChangeParams,
    OVERTAKE_COOLDOWN_S, OVERTAKE_EDGE_BUFFER_M, OVERTAKE_MIN_SPEED_GAIN_MS, choose_lane_change,
    lane_change_end, lane_change_finished, lane_change_length_for_speed, lane_change_target_toward,
    overtake_follow_gap, planned_lane_change_target, turn_lane_change_length,
};
#[cfg(test)]
pub(super) use lane_change::{cruise_lane_return_target, overtaking_lane_target};
pub(in crate::simulation::economy::agents) use occupancy::lane_attach_slot_clear;
#[cfg(any(test, feature = "test-support"))]
pub use occupancy::lane_half_length;
pub use occupancy::{LaneBody, lane_body};
pub(in crate::simulation::economy::agents) use occupancy::{OffLaneRow, off_lane_bucket_entries};
pub(super) use occupancy::{
    ConnectorEntry, claim_connector_entry, claim_lane_entry, crossing_gap_clear, entry_lane_d,
    idm_gap_bucket, join_hold, lane_bucket_member,
    lane_change_gap_clear, lane_entry_slot_clear, live_lane_bucket_transit, on_call_gap_m,
    ring_entry_blocker,
};
#[cfg(test)]
pub(in crate::simulation::economy::agents) use tail::tail_looks;
pub(super) use tail::{TailRule, stopping_speed};

#[cfg(test)]
mod tests {
    use super::super::claims::LaneClaimContext;
    use super::{
        ConnectorEntry, LaneBody, claim_connector_entry, connector_turn_speed, cruise_lane_return_target,
        junction_car_speed, junction_entry_speed, lane_change_gap_clear,
        lane_change_length_for_speed, lane_change_target_toward, limit_speed_change,
        overtaking_lane_target,
    };
    use crate::config::{CAR_JUNCTION_SPEED_MS, IDM_B};
    use crate::simulation::economy::agents::data::MovementClaimMode;
    use crate::simulation::network::TransitNetwork;
    use crate::simulation::network::lanes::{Lane, LaneSystem, LaneType};
    use godot::prelude::Vector3;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // A car's half length (`TRAFFIC-38`).
    const CAR_HALF: f32 = crate::config::CAR_BODY_LENGTH_M * 0.5;

    /// The gap a follower drives to is bumper to bumper: a van ahead or behind counts for 3 m.
    #[test]
    fn the_following_gap_of_a_van_is_from_its_six_metre_body() {
        use super::{idm_gap_bucket, lane_half_length};
        use crate::simulation::economy::agents::{
            MODE_CAR, VEHICLE_FREIGHT_DELIVERY, VEHICLE_FREIGHT_VAN,
        };
        let half = |vehicle_type| lane_half_length(MODE_CAR, vehicle_type);
        let ahead = [(50.0, 1, half(VEHICLE_FREIGHT_VAN))];
        assert_eq!(idm_gap_bucket(&ahead, 30.0, half(VEHICLE_FREIGHT_VAN)), 14.0);
        assert_eq!(idm_gap_bucket(&ahead, 30.0, half(VEHICLE_FREIGHT_DELIVERY)), 13.0);
        assert_eq!(idm_gap_bucket(&ahead, 30.0, half(0)), 14.75);
    }

    #[test]
    fn test_junction_car_speed_caps_fast_turns() {
        assert_eq!(junction_car_speed(50.0), CAR_JUNCTION_SPEED_MS);
        assert_eq!(junction_car_speed(0.0), 0.0);
        assert_eq!(junction_car_speed(4.0), 4.0);
    }

    #[test]
    fn test_connector_turn_speed_slows_tight_turns() {
        let straight = Lane {
            geometry: vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(20.0, 0.0, 0.0)],
            length: 20.0,
            lane_type: LaneType::Vehicle,
            ..Default::default()
        };
        let tight_turn = Lane {
            geometry: vec![
                Vector3::new(0.0, 0.0, 0.0),
                Vector3::new(3.0, 0.0, 0.0),
                Vector3::new(3.0, 0.0, 3.0),
            ],
            length: 6.0,
            lane_type: LaneType::Vehicle,
            ..Default::default()
        };

        let mut lanes = LaneSystem::default();
        lanes.lanes.push(tight_turn.clone());
        assert_eq!(connector_turn_speed(&straight, &lanes), CAR_JUNCTION_SPEED_MS);
        assert!(connector_turn_speed(&tight_turn, &lanes) < CAR_JUNCTION_SPEED_MS);
        assert!(junction_entry_speed(50.0, 0, &lanes) < CAR_JUNCTION_SPEED_MS);
    }

    #[test]
    fn test_limit_speed_change_uses_comfortable_braking() {
        let next = limit_speed_change(14.0, 0.0, 0.1);
        assert!((next - (14.0 - IDM_B * 0.1)).abs() < 1.0e-5);
    }

    #[test]
    fn test_claim_connector_entry_reports_entry_blockers() {
        let no_lanes = crate::simulation::network::lanes::LaneSystem::new();
        let lane_buckets = vec![Vec::new()];
        let lane_claims = [AtomicUsize::new(usize::MAX)];
        let modes = [MovementClaimMode::Dynamic; 2];
        let claim_context = LaneClaimContext::new(&lane_claims, &modes);
        let mut candidates = vec![0];
        assert_eq!(
            claim_connector_entry(
                0,
                LaneBody::CAR,
                &mut candidates,
                true,
                0,
                &no_lanes,
                &lane_buckets,
                &claim_context
            ),
            ConnectorEntry::Enter(0)
        );
        assert_eq!(lane_claims[0].load(Ordering::Relaxed), 0);
        assert!(claim_context.claim_lane(0, 0));

        let mut candidates = vec![0];
        assert_eq!(
            claim_connector_entry(
                1,
                LaneBody::CAR,
                &mut candidates,
                true,
                0,
                &no_lanes,
                &lane_buckets,
                &claim_context
            ),
            ConnectorEntry::ClaimedThisTick
        );

        let occupied_buckets = vec![vec![(0.0, 1, CAR_HALF)]];
        let lane_claims = [AtomicUsize::new(usize::MAX)];
        let claim_context = LaneClaimContext::new(&lane_claims, &modes);
        let mut candidates = vec![0];
        assert_eq!(
            claim_connector_entry(
                0,
                LaneBody::CAR,
                &mut candidates,
                true,
                0,
                &no_lanes,
                &occupied_buckets,
                &claim_context,
            ),
            ConnectorEntry::Occupied
        );

        let mut candidates = Vec::new();
        assert_eq!(
            claim_connector_entry(
                0,
                LaneBody::CAR,
                &mut candidates,
                false,
                0,
                &no_lanes,
                &lane_buckets,
                &claim_context,
            ),
            ConnectorEntry::MissingConnection
        );
    }

    #[test]
    fn test_lane_change_length_scales_with_speed() {
        let slow = lane_change_length_for_speed(4.0);
        let urban = lane_change_length_for_speed(14.0);
        let fast = lane_change_length_for_speed(40.0);

        assert!(urban > slow);
        assert!(fast >= urban);
    }

    #[test]
    fn test_lane_change_gap_clear_requires_speed_scaled_space() {
        // Two cars 7 m apart, centre to centre: 4.5 m of bodies, 0.1 m standstill gap and the
        // headway, 2 m at 4 m/s, fit; 7 m at 14 m/s does not.
        let bucket = vec![(17.0, 0, CAR_HALF)];

        assert!(lane_change_gap_clear(&bucket, 10.0, 4.0, CAR_HALF, |_| 0.0));
        assert!(!lane_change_gap_clear(&bucket, 10.0, 14.0, CAR_HALF, |_| 0.0));
    }

    #[test]
    fn test_lane_change_target_steps_one_lane_at_a_time() {
        let mut network = TransitNetwork::new();
        for lane_idx in 0..3 {
            network.lane_system.lanes.push(Lane {
                edge_id: 7,
                is_fwd: true,
                lane_idx,
                lane_type: LaneType::Vehicle,
                ..Default::default()
            });
        }
        network.lane_system.edge_lanes.insert(7, vec![0, 1, 2]);

        assert_eq!(lane_change_target_toward(0, 2, &network), Some(1));
        assert_eq!(lane_change_target_toward(1, 2, &network), Some(2));
    }

    #[test]
    fn test_overtaking_targets_center_and_returns_outward() {
        let mut network = TransitNetwork::new();
        for (is_fwd, lane_idx) in [(true, 0), (true, 1), (false, -1), (false, -2)] {
            network.lane_system.lanes.push(Lane {
                edge_id: 7,
                is_fwd,
                lane_idx,
                lane_type: LaneType::Vehicle,
                ..Default::default()
            });
        }
        network.lane_system.edge_lanes.insert(7, vec![0, 1, 2, 3]);

        assert_eq!(overtaking_lane_target(1, &network), Some(0));
        assert_eq!(overtaking_lane_target(0, &network), None);
        assert_eq!(cruise_lane_return_target(0, &network), Some(1));
        assert_eq!(overtaking_lane_target(3, &network), Some(2));
        assert_eq!(overtaking_lane_target(2, &network), None);
        assert_eq!(cruise_lane_return_target(2, &network), Some(3));
    }

    #[test]
    fn solid_approach_zone_blocks_turn_and_frontage_lane_changes() {
        use super::{LaneChangeParams, choose_lane_change};
        use crate::config::LANE_WIDTH;
        use crate::simulation::network::graph::RegionGraph;
        use crate::simulation::network::lanes::APPROACH_SOLID_LENGTH_M;
        use crate::simulation::network::roadbed::fixtures::{finalize, road_edge};
        use crate::simulation::network::types::{NodeType, TransitFlags};
        // A 2+2 T: every arm's forward lanes approach the centre, so they serve different
        // movements and are flagged.
        let mut graph = RegionGraph::new();
        let node = graph.add_node(Vector3::ZERO, NodeType::Junction);
        for p in [
            Vector3::new(-180.0, 0.0, 0.0),
            Vector3::new(180.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 180.0),
        ] {
            let end = graph.add_node(p, NodeType::Junction);
            let mut edge = road_edge(end, node, vec![p, Vector3::ZERO], 4.0 * LANE_WIDTH);
            edge.allowed_types = TransitFlags::CAR;
            edge.sidewalks = crate::simulation::network::graph::SidewalkSides::NONE;
            edge.fwd_lanes = 2;
            edge.bkw_lanes = 2;
            graph.add_edge(edge);
        }
        finalize(&mut graph);
        let mut network = TransitNetwork::new();
        network.lane_system.rebuild(&mut graph);
        let lane = |idx| {
            network.lane_system.edge_lanes[&0]
                .iter()
                .copied()
                .find(|&id| {
                    let lane = &network.lane_system.lanes[id];
                    lane.lane_type == LaneType::Vehicle && lane.is_fwd && lane.lane_idx == idx
                })
                .unwrap()
        };
        let (from, to) = (lane(0), lane(1));
        assert!(network.lane_system.needs_turn_preparation(from));
        let length = network.lane_system.lanes[from].length;
        let buckets = vec![Vec::new(); network.lane_system.lanes.len()];
        // The same lanes with the approach's zone cleared (an unflagged lane).
        let mut open = TransitNetwork::new();
        open.lane_system.rebuild(&mut graph);
        open.lane_system.lanes[from].solid_zone_m = 0.0;
        for frontage in [false, true] {
            let params = |d| LaneChangeParams {
                lane_id: from,
                lane_d: d,
                speed: 4.0,
                detach_lane_id: to,
                detach_lane_d: length,
                has_access_plan: frontage,
                blocked_time: 0.0,
                cooldown: 0.0,
                body: LaneBody::CAR,
            };
            let change = |d, flagged| {
                let network = if flagged { &network } else { &open };
                choose_lane_change(params(d), network, &buckets, to, |_| 0.0, || None)
            };
            let early = change(0.0, true).unwrap();
            assert!(early.length <= length - APPROACH_SOLID_LENGTH_M);
            assert!(change(length - 19.0, true).is_none());
            // 35 m before the end an 18 m change fits before the lane end and its buffer, but not
            // before the zone and the buffer it extends.
            assert!(change(length - 35.0, false).is_some());
            assert!(change(length - 35.0, true).is_none());
        }
    }
}
