// SPDX-License-Identifier: GPL-3.0-or-later

//! In-building movement state handling for scheduled trip activation.

use super::super::super::cycling::{rider_group, takes_bicycle};
use super::super::super::{MODE_CAR, TRANSIT_ACCESS_EGRESS};
use super::super::super::lifecycle::DEPARTURE_HOLD;
use super::super::access::local_access_side_label;
use super::super::planning::{plan_building_origin_trip, plan_car_trip_between_entrances};
use super::super::schedule::{ScheduleCacheMut, maybe_schedule_work_trip};
use super::super::slices::MovementSlices;
use super::super::trip_failures::{FailureCause, FailureOutcome, TripFailure};
use super::{BUILDING_REPLAN_DELAY_S, transit_mode_label};
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::core::time::TimeSystem;
use crate::simulation::economy::agents::data::AMBULANCE_CALLED;
use crate::simulation::economy::agents::{
    ACTIVITY_CARE, ACTIVITY_HOME, ACTIVITY_SCHOOL, ACTIVITY_SHOPPING, ACTIVITY_WORK,
    age_group_can_work,
};
use crate::simulation::economy::definitions::{
    OperationalClockRuntimeTuning, RuntimeEconomyCatalog,
};
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::traffic_log;
use std::sync::atomic::AtomicU32;

/// Handles agents waiting inside a building and starts a planned access-egress trip when ready.
///
/// Safety: `i` must be unique to the current worker for every raw slice in `slices`.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn handle_in_building(
    i: usize,
    sim_time: f32,
    time: &TimeSystem,
    allocator: &BuildingAllocator,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    pathfind_count: &AtomicU32,
    operational_clock: &OperationalClockRuntimeTuning,
    economy_catalog: &RuntimeEconomyCatalog,
    slices: &MovementSlices,
) {
    unsafe {
        let s_tmode = &slices.tmode;
        let s_speed = &slices.speed;
        let s_transit = &slices.transit;
        let s_activity = &slices.activity;
        let s_work = &slices.work;
        let s_home = &slices.home;
        let s_age_group = &slices.age_group;
        let s_cur_b = &slices.cur_b;
        let s_tgt_b = &slices.tgt_b;
        let s_plan_b = &slices.planned_tgt_b;
        let s_has_car = &slices.has_car;
        let s_jstart = &slices.jstart;
        let s_schedule_seed = &slices.schedule_seed;
        let s_cached_commute_minutes = &slices.cached_commute_minutes;
        let s_next_commute_refresh_time = &slices.next_commute_refresh_time;
        let s_path = &slices.path;
        let s_path_idx = &slices.path_idx;
        let s_plan_attach_n = &slices.planned_attach_n;
        let s_plan_detach_n = &slices.planned_detach_n;
        let s_plan_attach_lane = &slices.planned_attach_lane;
        let s_plan_detach_lane = &slices.planned_detach_lane;
        let s_plan_attach_lane_d = &slices.planned_attach_lane_d;
        let s_plan_detach_lane_d = &slices.planned_detach_lane_d;
        let s_access_flags = &slices.access_flags;
        let s_next_replan_time = &slices.next_replan_time;
        let s_network_replan_failures = &slices.network_replan_failures;
        let s_lane_id = &slices.lane_id;
        let s_lane_d = &slices.lane_d;
        let s_pos_x = &slices.pos_x;
        let s_pos_y = &slices.pos_y;
        let s_cur_e = &slices.cur_e;
        let s_cur_n = &slices.cur_n;
        let s_plan_act = &slices.planned_activity;

        let curr_bldg = *s_cur_b.get(i);
        if *s_plan_b.get(i) == usize::MAX
            && curr_bldg != usize::MAX
            && curr_bldg < allocator.buildings.len()
            && let Some((work, work_activity)) = if *slices.ill.get(i) > 0 {
                // The ill have neither work nor school to go to (`CIV-04`), only the bed they hold:
                // without one they go home from anywhere else, and at home they stay, as who waits
                // for the hospital's ambulance does.
                let waits = *slices.ill.get(i) & AMBULANCE_CALLED != 0;
                Some((if waits { usize::MAX } else { *slices.care.get(i) }, ACTIVITY_CARE))
            } else if age_group_can_work(*s_age_group.get(i)) {
                Some((*s_work.get(i), ACTIVITY_WORK))
            } else {
                // A pupil's work is its school (`ECON-78`). Away from home anyone may have
                // nothing more to do there (`PARK-54`).
                let school = *slices.school.get(i);
                #[cfg(any(test, feature = "test-support"))]
                let school = if slices.pupils_stay_home { usize::MAX } else { school };
                (school != usize::MAX || curr_bldg != *s_home.get(i))
                    .then_some((school, ACTIVITY_SCHOOL))
            }
        {
            let mut schedule_cache = ScheduleCacheMut {
                cached_commute_minutes: s_cached_commute_minutes.get_mut(i),
                next_commute_refresh_time: s_next_commute_refresh_time.get_mut(i),
                next_departure_day: slices.next_departure_day.get_mut(i),
                next_departure_minute: slices.next_departure_minute.get_mut(i),
                next_departure_origin_building: slices.next_departure_origin.get_mut(i),
                next_departure_target_building: slices.next_departure_target.get_mut(i),
                next_departure_activity: slices.next_departure_activity.get_mut(i),
                cached_schedule_work_building: slices.cached_schedule_work_building.get_mut(i),
                cached_work_profile_index: slices.cached_work_profile_index.get_mut(i),
            };
            if let Some((target_building, activity)) = maybe_schedule_work_trip(
                curr_bldg,
                *s_activity.get(i),
                *s_home.get(i),
                work,
                work_activity,
                *s_has_car.get(i),
                *s_schedule_seed.get(i),
                rider_group(*s_age_group.get(i), *slices.education.get(i)),
                &mut schedule_cache,
                sim_time,
                time,
                allocator,
                transit_network,
                graph,
                pathfind_count,
                operational_clock,
                economy_catalog,
                slices.parking.map(|parking| (parking, slices.parking_trip.get(i).vehicle, slices.parking_quotes)),
            ) {
                *s_plan_b.get_mut(i) = target_building;
                *s_plan_act.get_mut(i) = activity;
            }
        }

        let next_bldg = *s_plan_b.get(i);
        let next_act = *s_plan_act.get(i);
        if next_bldg == usize::MAX
            || next_bldg >= allocator.buildings.len()
            || curr_bldg == usize::MAX
            || curr_bldg >= allocator.buildings.len()
        {
            // No actionable next trip.
            return;
        } else if next_bldg == curr_bldg && *s_next_replan_time.get(i) != DEPARTURE_HOLD {
            // Home and work may share a farm: change activity without entering the road network.
            // A worker held to shop at its own workplace works on until its departure (`ECON-38`).
            *s_activity.get_mut(i) = next_act;
            *s_plan_b.get_mut(i) = usize::MAX;
            *s_plan_act.get_mut(i) = 0;
            *s_next_replan_time.get_mut(i) = 0.0;
            return;
        } else if sim_time < *s_next_replan_time.get(i) {
            // Cooldown gate blocks replanning this tick.
            return;
        } else if slices.parking.is_some()
            && *slices.freight_shipment_id.get(i) == u64::MAX
            && *slices.pending_household_size.get(i) == 0
        {
            // Private departures reserve in the ordered parking transition phase.
            return;
        }

        let by_car = *slices.freight_shipment_id.get(i) == u64::MAX
            && super::super::visit_requires_car(curr_bldg, *s_activity.get(i), next_bldg, next_act, allocator);
        let plan = if by_car {
            if *s_has_car.get(i)
                && let Some(origin) = allocator.entrances.get(curr_bldg)
                && let Some(destination) = allocator.entrances.get(next_bldg)
            {
                plan_car_trip_between_entrances(
                    origin, next_bldg, next_act, destination, transit_network, graph, pathfind_count,
                )
            } else {
                None
            }
        } else {
            plan_building_origin_trip(
                curr_bldg, next_bldg, next_act, *s_has_car.get(i),
                allocator, transit_network, graph, pathfind_count,
            )
        };
        if let Some(plan) = plan {
            let origin_entrance = &allocator.entrances[curr_bldg];
            *s_tgt_b.get_mut(i) = plan.target_building;
            *s_activity.get_mut(i) = plan.activity;
            *s_jstart.get_mut(i) = sim_time;
            *s_tmode.get_mut(i) = plan.mode;
            *s_plan_attach_n.get_mut(i) = plan.planned_attach_node;
            *s_plan_detach_n.get_mut(i) = plan.planned_detach_node;
            *s_plan_attach_lane.get_mut(i) = plan.planned_attach_lane_id as u32;
            *s_plan_detach_lane.get_mut(i) = plan.planned_detach_lane_id as u32;
            *s_plan_attach_lane_d.get_mut(i) = plan.planned_attach_lane_d;
            *s_plan_detach_lane_d.get_mut(i) = plan.planned_detach_lane_d;
            *s_access_flags.get_mut(i) = plan.access_flags;
            *s_next_replan_time.get_mut(i) = 0.0;
            *s_network_replan_failures.get_mut(i) = 0;
            *s_cur_n.get_mut(i) = u32::MAX;
            *s_cur_e.get_mut(i) = usize::MAX;
            *s_lane_id.get_mut(i) = usize::MAX;
            *s_lane_d.get_mut(i) = 0.0;
            *s_speed.get_mut(i) = 0.0;
            *s_pos_x.get_mut(i) = origin_entrance.door_pos.x;
            *s_pos_y.get_mut(i) = origin_entrance.door_pos.y;
            *s_transit.get_mut(i) = TRANSIT_ACCESS_EGRESS;
            slices.parking_trip.get_mut(i).route_replaced(plan.current_path.len());
            *slices.cycling.get_mut(i) = plan.mode != MODE_CAR
                && takes_bicycle(
                    *s_schedule_seed.get(i),
                    rider_group(*s_age_group.get(i), *slices.education.get(i)),
                    plan.seconds,
                );
            *s_path.get_mut(i) = plan.current_path;
            slices.walk_lanes.get_mut(i).clear();
            *s_path_idx.get_mut(i) = if s_path.get(i).len() >= 2 { 1 } else { 0 };
            *s_plan_b.get_mut(i) = usize::MAX;
            *s_plan_act.get_mut(i) = 0;
            *slices.next_departure_day.get_mut(i) = u32::MAX;
            *slices.next_departure_minute.get_mut(i) = 0;
            *slices.next_departure_origin.get_mut(i) = usize::MAX;
            *slices.next_departure_target.get_mut(i) = usize::MAX;
            *slices.next_departure_activity.get_mut(i) = 0;
            if crate::debug::Channel::Traffic.enabled() {
                let target_entrance = allocator.entrances.get(plan.target_building);
                let attach_side = local_access_side_label(
                    plan.mode,
                    origin_entrance,
                    plan.planned_attach_lane_id,
                );
                let detach_side = target_entrance
                    .map(|entrance| {
                        local_access_side_label(plan.mode, entrance, plan.planned_detach_lane_id)
                    })
                    .unwrap_or("unknown-target");
                traffic_log!(
                    "[ACCESS_PLAN] agent={} mode={} origin_bldg={} target_bldg={} attach_lane={}({}) attach_d={:.2} attach_node={} detach_lane={}({}) detach_d={:.2} detach_node={} flags=0x{:02x} node_path={:?}",
                    i,
                    transit_mode_label(plan.mode),
                    curr_bldg,
                    plan.target_building,
                    plan.planned_attach_lane_id,
                    attach_side,
                    plan.planned_attach_lane_d,
                    plan.planned_attach_node,
                    plan.planned_detach_lane_id,
                    detach_side,
                    plan.planned_detach_lane_d,
                    plan.planned_detach_node,
                    plan.access_flags,
                    s_path.get(i),
                );
            }
        } else if by_car && next_act == ACTIVITY_SHOPPING {
            *s_plan_b.get_mut(i) = usize::MAX;
            *s_plan_act.get_mut(i) = ACTIVITY_HOME;
            *s_next_replan_time.get_mut(i) = 0.0;
        } else {
            record_departure_failure(i, next_bldg, slices);
            *s_access_flags.get_mut(i) = 0;
            *s_plan_attach_n.get_mut(i) = u32::MAX;
            *s_plan_detach_n.get_mut(i) = u32::MAX;
            *s_plan_attach_lane.get_mut(i) = u32::MAX;
            *s_plan_detach_lane.get_mut(i) = u32::MAX;
            *s_plan_attach_lane_d.get_mut(i) = 0.0;
            *s_plan_detach_lane_d.get_mut(i) = 0.0;
            *s_next_replan_time.get_mut(i) = sim_time + BUILDING_REPLAN_DELAY_S;
        }
    }
}

// Out of line, so the failure record does not enlarge the frame every agent indoors enters.
#[cold]
#[inline(never)]
unsafe fn record_departure_failure(i: usize, next_bldg: usize, slices: &MovementSlices) {
    unsafe {
        let mut failure = TripFailure::capture(
            i,
            FailureCause::NoDeparture {
                has_car: *slices.has_car.get(i),
            },
            FailureOutcome::RetryDeparture {
                after_s: BUILDING_REPLAN_DELAY_S,
            },
            slices,
        );
        // The trip was never planned: no mode yet, and the destination is the next one.
        failure.mode = u8::MAX;
        failure.destination = next_bldg;
        slices.failures.push(failure);
    }
}
