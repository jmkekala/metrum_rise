// SPDX-License-Identifier: GPL-3.0-or-later

//! Network replan failure watchdog and deterministic recovery fallbacks.
//!
//! Vehicles only: a walker's failure here goes through the walker's own rules instead
//! (`network::walk_home::walker_lost`, `TRAFFIC-19`), which never move it. Vehicles keep the
//! move home or to a border node until they have somewhere off the lane to go (`TRAFFIC-20`).

use super::super::slices::MovementSlices;
use super::super::trip_failures::{FailureCause, FailureOutcome, TripFailure};
use super::NETWORK_REPLAN_DELAY_S;
use super::access_state::{clear_access_plan, clear_network_state};
use super::network::walker_lost;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::agents::{
    ACCESS_IMMIGRATION_ORIGIN, ACTIVITY_HOME, MODE_CAR, MODE_WALK, TRANSIT_IMMIGRATING,
    TRANSIT_IN_BUILDING, TRANSIT_NETWORK,
};
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::types::NodeType;
use crate::traffic_log;
use godot::prelude::Vector2;
use std::sync::atomic::AtomicU32;

const NETWORK_REPLAN_WATCHDOG_FAILURES: u8 = 3;

/// Clears consecutive network-replan failure state after a route proves usable again.
///
/// Safety: `i` must be unique to the current worker for every raw slice in `slices`.
#[inline(always)]
pub(super) unsafe fn reset_network_replan_watchdog(i: usize, slices: &MovementSlices) {
    unsafe {
        *slices.network_replan_failures.get_mut(i) = 0;
    }
}

/// Returns whether a route-less network actor has enough trip context for watchdog recovery.
///
/// Safety: `i` must be unique to the current worker for every raw slice in `slices`.
#[inline(always)]
pub(super) unsafe fn has_recoverable_network_trip(i: usize, slices: &MovementSlices) -> bool {
    unsafe {
        *slices.tgt_b.get(i) != usize::MAX
            || *slices.planned_tgt_b.get(i) != usize::MAX
            || *slices.freight_target_border_node.get(i) != u32::MAX
            || *slices.pending_household_size.get(i) > 0
            || *slices.freight_shipment_id.get(i) != u64::MAX
            || *slices.transit.get(i) == TRANSIT_IMMIGRATING
    }
}

/// Whether network actor `i` has had its trip taken from it (`TRAFFIC-29`): no destination, and
/// no freight, move-in or immigration errand that owns its route. O(1).
///
/// Safety: `i` must be unique to the current worker for every raw slice in `slices`.
#[inline(always)]
pub(super) unsafe fn network_trip_taken(i: usize, slices: &MovementSlices) -> bool {
    unsafe {
        *slices.tgt_b.get(i) == usize::MAX
            && *slices.freight_target_border_node.get(i) == u32::MAX
            && *slices.pending_household_size.get(i) == 0
            && *slices.freight_shipment_id.get(i) == u64::MAX
            && *slices.transit.get(i) != TRANSIT_IMMIGRATING
    }
}

/// Records one failed live network replan and recovers the agent once the watchdog threshold is hit.
/// `reason` names the call site on `traffic`; `cause` is what the `events` log reports. A walker
/// is never recovered here: it plans again from where it stands, walks home or is stranded
/// (`walker_lost`). A car on a parking leg is frozen for the leg's recovery instead, which
/// completes its record.
///
/// Safety: `i` must be unique to the current worker for every raw slice in `slices`.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn delay_or_recover_after_network_replan_failure(
    i: usize,
    sim_time: f32,
    allocator: &BuildingAllocator,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    pathfind_count: &AtomicU32,
    reason: &'static str,
    cause: FailureCause,
    slices: &MovementSlices,
) {
    unsafe {
        if *slices.tmode.get(i) == MODE_WALK {
            traffic_log!(
                "[NETWORK_REPLAN_FAILED] agent={} walker reason={} current_node={} lane={}",
                i,
                reason,
                *slices.cur_n.get(i),
                *slices.lane_id.get(i),
            );
            walker_lost(
                i,
                cause,
                sim_time,
                allocator,
                transit_network,
                graph,
                pathfind_count,
                slices,
            );
            return;
        }
        // Captured before the attempt is cleared, so the log shows where the agent failed.
        let mut failure = TripFailure::capture(i, cause, FailureOutcome::Replans, slices);
        let trip = *slices.parking_trip.get(i);
        if trip.freight_gate && trip.phase != crate::simulation::parking::ParkingTripPhase::None {
            // A truck in a yard never gets here (`PARK-20`): standing in a dock or backing out
            // of one it does not plan on the road, and a pull-in whose way in went stale ends in
            // its bay. Only one an older save sent on from its gate to the door's kerb stop to
            // wait (`PARK-36`, `ToKerb`; the line now lies before the gate) does: it holds no
            // dock, its yard trip ends, and the road's rules below apply to it as to any carrier
            // (`TRAFFIC-20`).
            debug_assert_eq!(trip.phase, crate::simulation::parking::ParkingTripPhase::ToKerb);
            *slices.parking_trip.get_mut(i) = Default::default();
        } else if trip.phase != crate::simulation::parking::ParkingTripPhase::None {
            // A parking leg's failure goes to the leg's recovery in this tick's commit, which
            // gives the record the outcome it takes (`TRAFFIC-32`).
            let trip = slices.parking_trip.get_mut(i);
            trip.ready = true;
            trip.replan_needed = true;
            *slices.speed.get_mut(i) = 0.0;
            failure.outcome = FailureOutcome::ParkingRecovery;
            slices.failures.push(failure);
            return;
        }
        clear_failed_replan_attempt(i, slices);

        let failures = slices.network_replan_failures.get(i).saturating_add(1);
        let failures = failures.min(NETWORK_REPLAN_WATCHDOG_FAILURES);
        *slices.network_replan_failures.get_mut(i) = failures;

        traffic_log!(
            "[NETWORK_REPLAN_FAILED] agent={} failures={}/{} reason={} transit={} mode={} home_bldg={} target_bldg={} current_node={} current_edge={} lane={} flags=0x{:02x}",
            i,
            failures,
            NETWORK_REPLAN_WATCHDOG_FAILURES,
            reason,
            *slices.transit.get(i),
            *slices.tmode.get(i),
            *slices.home.get(i),
            *slices.tgt_b.get(i),
            *slices.cur_n.get(i),
            *slices.cur_e.get(i),
            *slices.lane_id.get(i),
            *slices.access_flags.get(i),
        );

        if failures < NETWORK_REPLAN_WATCHDOG_FAILURES {
            *slices.next_replan_time.get_mut(i) = sim_time + NETWORK_REPLAN_DELAY_S;
            failure.outcome = FailureOutcome::Retry {
                after_s: NETWORK_REPLAN_DELAY_S,
                failure: failures,
                of: NETWORK_REPLAN_WATCHDOG_FAILURES,
            };
            #[cfg(any(test, feature = "test-support"))]
            super::super::trip_failures::probe_tally::add(
                super::super::trip_failures::probe_tally::WATCHDOG,
                &failure,
                reason,
            );
            slices.failures.push(failure);
            return;
        }

        let home = if use_border_recovery(i, allocator, slices) {
            None
        } else {
            recover_to_home(i, sim_time, allocator, reason, slices)
        };
        failure.outcome = match home {
            Some(outcome) => outcome,
            None => recover_to_border(i, sim_time, allocator, graph, reason, slices),
        };
        #[cfg(any(test, feature = "test-support"))]
        super::super::trip_failures::probe_tally::add(
            super::super::trip_failures::probe_tally::WATCHDOG,
            &failure,
            reason,
        );
        slices.failures.push(failure);
    }
}

unsafe fn clear_failed_replan_attempt(i: usize, slices: &MovementSlices) {
    unsafe {
        slices.path.get_mut(i).clear();
        *slices.path_idx.get_mut(i) = 0;
        *slices.speed.get_mut(i) = 0.0;
    }
}

unsafe fn use_border_recovery(
    i: usize,
    allocator: &BuildingAllocator,
    slices: &MovementSlices,
) -> bool {
    unsafe {
        let home = *slices.home.get(i);
        *slices.pending_household_size.get(i) > 0
            || *slices.freight_shipment_id.get(i) != u64::MAX
            || *slices.transit.get(i) == TRANSIT_IMMIGRATING
            || (*slices.access_flags.get(i) & ACCESS_IMMIGRATION_ORIGIN) != 0
            || home >= allocator.buildings.len()
    }
}

unsafe fn recover_to_home(
    i: usize,
    sim_time: f32,
    allocator: &BuildingAllocator,
    reason: &'static str,
    slices: &MovementSlices,
) -> Option<FailureOutcome> {
    unsafe {
        let home = *slices.home.get(i);
        if home >= allocator.buildings.len() {
            return None;
        }

        let pos = home_recovery_position(home, allocator);
        clear_access_plan(i, slices);
        clear_network_state(i, slices);
        *slices.pos_x.get_mut(i) = pos.x;
        *slices.pos_y.get_mut(i) = pos.y;
        *slices.cur_b.get_mut(i) = home;
        *slices.tgt_b.get_mut(i) = usize::MAX;
        *slices.planned_tgt_b.get_mut(i) = usize::MAX;
        *slices.activity.get_mut(i) = ACTIVITY_HOME;
        *slices.planned_activity.get_mut(i) = ACTIVITY_HOME;
        *slices.jstart.get_mut(i) = sim_time;
        *slices.transit.get_mut(i) = TRANSIT_IN_BUILDING;
        *slices.tmode.get_mut(i) = MODE_WALK;
        *slices.next_replan_time.get_mut(i) = 0.0;
        *slices.network_replan_failures.get_mut(i) = 0;

        traffic_log!(
            "[NETWORK_REPLAN_WATCHDOG] agent={} action=home reason={} home_bldg={} pos=({:.2},{:.2})",
            i,
            reason,
            home,
            pos.x,
            pos.y,
        );
        Some(FailureOutcome::Home {
            building: home,
            pos,
            failures: NETWORK_REPLAN_WATCHDOG_FAILURES,
        })
    }
}

unsafe fn recover_to_border(
    i: usize,
    sim_time: f32,
    allocator: &BuildingAllocator,
    graph: &RegionGraph,
    reason: &'static str,
    slices: &MovementSlices,
) -> FailureOutcome {
    unsafe {
        let Some(border_node) = choose_recovery_border_node(i, graph, slices) else {
            *slices.next_replan_time.get_mut(i) = sim_time + NETWORK_REPLAN_DELAY_S;
            traffic_log!(
                "[NETWORK_REPLAN_WATCHDOG] agent={} action=delay_no_border reason={} home_bldg={} target_bldg={} current_node={}",
                i,
                reason,
                *slices.home.get(i),
                *slices.tgt_b.get(i),
                *slices.cur_n.get(i),
            );
            return FailureOutcome::NoBorder {
                after_s: NETWORK_REPLAN_DELAY_S,
            };
        };

        let pos = graph.node(border_node).pos;
        let current_target = *slices.tgt_b.get(i);
        let home = *slices.home.get(i);
        let recovered_target = if current_target < allocator.buildings.len() {
            current_target
        } else if (*slices.pending_household_size.get(i) > 0
            || *slices.transit.get(i) == TRANSIT_IMMIGRATING)
            && home < allocator.buildings.len()
        {
            home
        } else {
            usize::MAX
        };

        clear_access_plan(i, slices);
        clear_network_state(i, slices);
        *slices.pos_x.get_mut(i) = pos.x;
        *slices.pos_y.get_mut(i) = pos.z;
        *slices.cur_b.get_mut(i) = usize::MAX;
        *slices.cur_n.get_mut(i) = border_node;
        *slices.tgt_b.get_mut(i) = recovered_target;
        *slices.planned_tgt_b.get_mut(i) = usize::MAX;
        *slices.planned_activity.get_mut(i) = 0;
        *slices.jstart.get_mut(i) = sim_time;
        *slices.transit.get_mut(i) = if recovered_target < allocator.buildings.len() {
            TRANSIT_IMMIGRATING
        } else {
            TRANSIT_NETWORK
        };
        *slices.tmode.get_mut(i) = if *slices.pending_household_size.get(i) > 0
            || (slices.parking.is_some() && *slices.freight_shipment_id.get(i) == u64::MAX)
        {
            MODE_WALK
        } else {
            MODE_CAR
        };
        *slices.next_replan_time.get_mut(i) = 0.0;
        *slices.network_replan_failures.get_mut(i) = 0;

        traffic_log!(
            "[NETWORK_REPLAN_WATCHDOG] agent={} action=border reason={} border_node={} target_bldg={} freight_target_border_node={} pos=({:.2},{:.2})",
            i,
            reason,
            border_node,
            recovered_target,
            *slices.freight_target_border_node.get(i),
            pos.x,
            pos.z,
        );
        FailureOutcome::Border {
            node: border_node,
            pos: Vector2::new(pos.x, pos.z),
            building: recovered_target,
            failures: NETWORK_REPLAN_WATCHDOG_FAILURES,
        }
    }
}

fn home_recovery_position(home: usize, allocator: &BuildingAllocator) -> Vector2 {
    allocator
        .entrances
        .get(home)
        .map(|entrance| entrance.door_pos)
        .unwrap_or_else(|| {
            let building = &allocator.buildings[home];
            Vector2::new(building.center_x, building.center_y)
        })
}

unsafe fn choose_recovery_border_node(
    i: usize,
    graph: &RegionGraph,
    slices: &MovementSlices,
) -> Option<u32> {
    unsafe {
        for candidate in [
            *slices.freight_target_border_node.get(i),
            *slices.cur_n.get(i),
            *slices.planned_attach_n.get(i),
            *slices.planned_detach_n.get(i),
        ] {
            if let Some(border_node) = usable_border_node(candidate, graph) {
                return Some(border_node);
            }
        }
    }

    graph
        .nodes()
        .iter()
        .enumerate()
        .find_map(|(node_id, node)| {
            let node_id = u32::try_from(node_id).ok()?;
            (node.node_type == NodeType::Border && graph.node_has_live_incident_edge(node_id))
                .then_some(node_id)
        })
}

fn usable_border_node(node_id: u32, graph: &RegionGraph) -> Option<u32> {
    if node_id == u32::MAX {
        return None;
    }
    let valid = graph.get_valid_node(node_id);
    if valid as usize >= graph.node_count() {
        return None;
    }
    let node = graph.node(valid);
    (node.node_type == NodeType::Border && graph.node_has_live_incident_edge(valid))
        .then_some(valid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::buildings::allocator::LandId;
    use crate::config::DEFAULT_URBAN_ROAD_SPEED_MS;
    use crate::simulation::buildings::allocator::{Building, BuildingAllocator, BuildingEntrance};
    use crate::simulation::economy::agents::{AgentSystem, TRANSIT_NETWORK};
    use crate::simulation::network::graph::RegionGraph;
    use crate::simulation::network::graph::data::Edge;
    use crate::simulation::network::types::{
        EdgeClass, TransitFlags, TransitType, VehicleFrontageAccess,
    };
    use crate::simulation::zoning::ZoneType;
    use godot::prelude::{Vector2, Vector3};

    #[test]
    fn housed_citizen_watchdog_recovers_to_home_building() {
        let mut allocator = BuildingAllocator::new();
        allocator.buildings.push(test_building(7.0, 9.0));
        allocator
            .entrances
            .push(test_entrance(Vector2::new(12.0, 14.0)));
        let graph = RegionGraph::new();
        let mut agents = AgentSystem::new();
        let agent_idx = agents.spawn_housed_agent(0, -1.0, -2.0);
        agents.transit[agent_idx] = TRANSIT_NETWORK;
        // A driver: a walker never takes the watchdog's recovery (`TRAFFIC-19`).
        agents.transit_mode[agent_idx] = MODE_CAR;
        agents.current_building[agent_idx] = usize::MAX;
        agents.target_building[agent_idx] = 99;
        agents.current_node[agent_idx] = 2;
        agents.current_edge[agent_idx] = 4;
        agents.current_lane_id[agent_idx] = 6;
        agents.current_path[agent_idx] = vec![2, 3];
        agents.current_path_index[agent_idx] = 1;
        agents.speed[agent_idx] = 5.0;

        let slices = MovementSlices::new(&mut agents.agents);
        unsafe {
            delay_or_recover_after_network_replan_failure(
                agent_idx,
                10.0,
                &allocator,
                &TransitNetwork::new(),
                &graph,
                &AtomicU32::new(0),
                "test",
                FailureCause::NoPlan,
                &slices,
            );
            assert_eq!(*slices.network_replan_failures.get(agent_idx), 1);
            assert_eq!(*slices.transit.get(agent_idx), TRANSIT_NETWORK);
            assert_eq!(*slices.next_replan_time.get(agent_idx), 15.0);

            delay_or_recover_after_network_replan_failure(
                agent_idx,
                15.0,
                &allocator,
                &TransitNetwork::new(),
                &graph,
                &AtomicU32::new(0),
                "test",
                FailureCause::NoPlan,
                &slices,
            );
            assert_eq!(*slices.network_replan_failures.get(agent_idx), 2);
            assert_eq!(*slices.transit.get(agent_idx), TRANSIT_NETWORK);

            delay_or_recover_after_network_replan_failure(
                agent_idx,
                20.0,
                &allocator,
                &TransitNetwork::new(),
                &graph,
                &AtomicU32::new(0),
                "test",
                FailureCause::NoPlan,
                &slices,
            );
        }

        assert_eq!(agents.transit[agent_idx], TRANSIT_IN_BUILDING);
        assert_eq!(agents.current_building[agent_idx], 0);
        assert_eq!(agents.target_building[agent_idx], usize::MAX);
        assert_eq!(agents.activity[agent_idx], ACTIVITY_HOME);
        assert_eq!(agents.pos_x[agent_idx], 12.0);
        assert_eq!(agents.pos_y[agent_idx], 14.0);
        assert_eq!(agents.current_node[agent_idx], u32::MAX);
        assert_eq!(agents.current_edge[agent_idx], usize::MAX);
        assert_eq!(agents.current_lane_id[agent_idx], usize::MAX);
        assert!(agents.current_path[agent_idx].is_empty());
        assert_eq!(agents.network_replan_failures[agent_idx], 0);
    }

    #[test]
    fn freight_watchdog_recovers_to_target_border_node() {
        let allocator = BuildingAllocator::new();
        let mut graph = RegionGraph::new();
        let border_node = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Border);
        let city_node = graph.add_node(Vector3::new(0.0, 0.0, 0.0), NodeType::Junction);
        graph.add_edge(test_edge(border_node, city_node));

        let mut agents = AgentSystem::new();
        let agent_idx = agents.spawn_border_arrival_agent(usize::MAX, city_node, 0.0, 0.0);
        agents.transit[agent_idx] = TRANSIT_NETWORK;
        agents.freight_shipment_id[agent_idx] = 42;
        agents.freight_target_border_node[agent_idx] = border_node;
        agents.current_node[agent_idx] = city_node;
        agents.current_path[agent_idx] = vec![city_node, border_node];
        agents.current_path_index[agent_idx] = 1;
        agents.speed[agent_idx] = DEFAULT_URBAN_ROAD_SPEED_MS;

        let slices = MovementSlices::new(&mut agents.agents);
        unsafe {
            delay_or_recover_after_network_replan_failure(
                agent_idx,
                10.0,
                &allocator,
                &TransitNetwork::new(),
                &graph,
                &AtomicU32::new(0),
                "test",
                FailureCause::NoPlan,
                &slices,
            );
            delay_or_recover_after_network_replan_failure(
                agent_idx,
                15.0,
                &allocator,
                &TransitNetwork::new(),
                &graph,
                &AtomicU32::new(0),
                "test",
                FailureCause::NoPlan,
                &slices,
            );
            delay_or_recover_after_network_replan_failure(
                agent_idx,
                20.0,
                &allocator,
                &TransitNetwork::new(),
                &graph,
                &AtomicU32::new(0),
                "test",
                FailureCause::NoPlan,
                &slices,
            );
        }

        assert_eq!(agents.transit[agent_idx], TRANSIT_NETWORK);
        assert_eq!(agents.current_building[agent_idx], usize::MAX);
        assert_eq!(agents.current_node[agent_idx], border_node);
        assert_eq!(agents.current_edge[agent_idx], usize::MAX);
        assert_eq!(agents.current_lane_id[agent_idx], usize::MAX);
        assert_eq!(agents.freight_target_border_node[agent_idx], border_node);
        assert!(agents.current_path[agent_idx].is_empty());
        assert_eq!(agents.pos_x[agent_idx], 100.0);
        assert_eq!(agents.pos_y[agent_idx], 0.0);
        assert_eq!(agents.network_replan_failures[agent_idx], 0);
    }

    fn test_entrance(door_pos: Vector2) -> BuildingEntrance {
        BuildingEntrance {
            door_pos,
            ..BuildingEntrance::default()
        }
    }

    fn test_edge(start_node: u32, end_node: u32) -> Edge {
        Edge {
            sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
            parking: Default::default(),
            start_node,
            end_node,
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
            class: EdgeClass::Standard,
            width: 7.0,
            fwd_lanes: 1,
            bkw_lanes: 1,
            speed_limit: DEFAULT_URBAN_ROAD_SPEED_MS,
            base_cost: 1.0,
            physical_length: 100.0,
            start_clip: 0.0,
            end_clip: 0.0,
            geometry: vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)],
            physical_geometry: vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)],
            deleted: false,
            no_building_spawn: false,
            no_street_lights: false,
            gravel: false,
            vehicle_frontage_access: VehicleFrontageAccess::BothSides,
            median: None,
            pocket: None,
            sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
            roundabout: None,
        }
    }

    fn test_building(center_x: f32, center_y: f32) -> Building {
        Building {
            build_generation: 0,
            center_x,
            center_y,
            support_height_m: 0.0,
            width_cells: 1,
            depth_cells: 1,
            zone_profile_runtime_id: 0,
            parcel_id: LandId::NONE,
            applicant_seed: 0,
            zone_type: ZoneType::Residential,
            facing_dir: Vector2::new(1.0, 0.0),
            frontage_t: 0.5,
            side_offset: 5.0,
            front_gap_m: [0.0; 3],
            is_deserted: false,
            budget_distress: false,
            plot_choice: None,
            edge_idx: 0,
            side: 1,
            cell_x: 0,
            cell_y: 0,
            occupancy: 0,
            worker_count: 0,
            schooled_workers: [0; 2],
            ill_workers: 0,
            enrolled: 0,
            patients: 0,
            service_funding_override: -1.0,
            asset_id: "test:placeholder".to_owned(),
            level: 1,
            construction_total_hours: 0,
            construction_complete_slot: 0,
            broken: false,
            economy_profile_runtime_id: 0,
            economy_broken: false,
            resource_inventory: Vec::new(),
            revenue: 0.0,
            operating_budget: 500.0,
            profit_tax_budget_baseline: 500.0,
            last_day_profit: 0.0,
            shipment_cooldown_until_slot: 0,
            daily_owa_input_value: 0.0,
            daily_local_input_value: 0.0,
            daily_city_funded_input_cost: 0.0,
            daily_household_sales_value: 0.0,
            daily_power_service_units: 0.0,
            daily_electricity: Default::default(),
            recent_electricity: Default::default(),
            hourly_economy_activity: 0.0,
            daily_activity_hours: 0.0,
            recent_activity: 0.0,
            daily_power_served_units: 0.0,
            recent_power_service_units: 0.0,
            recent_power_served_units: 0.0,
            paid_workers_in_window: 0,
            funded_job_capacity: 0,
            unpaid_cash_wages_in_window: 0,
            recent_household_sales_value: 0.0,
            commercial_activity_floor_scale: 0.0,
            service_sales_capacity: 0.0,
            service_sales_profile_runtime_id: 0,
            funded_activity: 0.0,
            work_area_scale: 1.0,
            pending_redevelopment: false,
            rezone_grace_days_remaining: 0,
        }
    }
}
