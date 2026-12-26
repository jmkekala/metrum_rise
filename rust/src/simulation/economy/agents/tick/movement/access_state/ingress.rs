// SPDX-License-Identifier: GPL-3.0-or-later

//! Local access-ingress movement from the planned network lane to a building door.

use super::super::super::super::{ACCESS_PLAN_VALID, MODE_WALK, TRANSIT_NETWORK, yard_walk_plan};
use super::super::super::access::{
    AccessPath, FREIGHT_KERB_INSET_M, ManeuverPath, kerb_stop_beside, kerb_stop_entrance,
    local_access_path, local_access_point,
    local_access_should_log_step, local_access_side_label, local_access_target_segment,
    opposite_side_car_lane, planned_detach_is_legal, pull_over_stand, pull_over_swing_in,
    pull_over_way_on, same_side_car_lane,
};
use super::super::super::lane_nav::lane_origin_node;
use super::super::super::planning::plan_network_replan;
use super::super::super::slices::{MovementSlices, enter_lane, hold_for_lane_attach};
use super::super::super::trip_failures::FailureCause;
use super::super::network::apply_network_replan;
use super::super::replan_watchdog::delay_or_recover_after_network_replan_failure;
use super::super::{NETWORK_REPLAN_DELAY_S, transit_mode_label};
use super::{arrive_in_building, point, reset_invalid_access_plan, step_along_access_path};
use crate::simulation::buildings::allocator::{BuildingAllocator, BuildingEntrance};
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::parking::{ParkingTrip, ParkingTripPhase};
use crate::traffic_log;
use godot::prelude::*;
use std::sync::atomic::AtomicU32;

/// Handles local access movement from a planned network detach lane to the target building door.
///
/// Safety: `i` must be unique to the current worker for every raw slice in `slices`.
#[allow(clippy::too_many_arguments)]
pub(in crate::simulation::economy::agents::tick::movement) unsafe fn handle_access_ingress(
    i: usize,
    delta: f32,
    sim_time: f32,
    allocator: &BuildingAllocator,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    pathfind_count: &AtomicU32,
    slices: &MovementSlices,
) {
    unsafe {
        let s_pos_x = &slices.pos_x;
        let s_pos_y = &slices.pos_y;
        let s_activity = &slices.activity;
        let s_tgt_b = &slices.tgt_b;
        let s_plan_detach_n = &slices.planned_detach_n;
        let s_plan_detach_lane = &slices.planned_detach_lane;
        let s_plan_detach_lane_d = &slices.planned_detach_lane_d;
        let s_access_flags = &slices.access_flags;
        let s_tmode = &slices.tmode;
        let s_speed = &slices.speed;

        let trip = *slices.parking_trip.get(i);
        // `freight_gate` and the phase are the tests a carrier without a yard trip, and every
        // resident, pays here (`PARK-20`): bytes of the row this step reads anyway.
        if trip.phase == ParkingTripPhase::AtKerb
            || (trip.freight_gate && trip.phase == ParkingTripPhase::AtDock)
        {
            // Standing in the bay or at the kerb stop (`PARK-36`) until its shipment's check
            // delivers or a dock is granted; nothing moves it.
            *s_speed.get_mut(i) = 0.0;
            return;
        }
        let b_id = *s_tgt_b.get(i);
        if b_id == usize::MAX || b_id >= allocator.buildings.len() {
            // A carrier's yard trip ends with its building: the hold it had goes with the trip.
            if trip.freight_gate {
                *slices.parking_trip.get_mut(i) = Default::default();
            }
            // The building went under a parking leg: its recovery owns the car and the bay.
            if slices.parking_trip.get(i).phase != crate::simulation::parking::ParkingTripPhase::None {
                let trip = slices.parking_trip.get_mut(i);
                trip.ready = true;
                trip.replan_needed = true;
                *slices.speed.get_mut(i) = 0.0;
                return;
            }
            let pos = Vector2::new(*s_pos_x.get(i), *s_pos_y.get(i));
            reset_invalid_access_plan(i, usize::MAX, pos, 0.0, slices);
            return;
        }
        let mut plan_valid =
            (*s_access_flags.get(i) & ACCESS_PLAN_VALID) != 0 && b_id < allocator.entrances.len();
        let freight = *slices.freight_shipment_id.get(i) != u64::MAX;
        // A road edit dropped the plan of a truck that swings onto a pull-over (`ECON-82`): it has
        // left its lane and does not go back. It swings on where its swing still stands; else it
        // drives on without a lane point, the same step every tick, and stands there.
        if !plan_valid
            && freight
            && !trip.freight_gate
            && trip.phase == ParkingTripPhase::None
            && allocator.registry.has_pull_over()
            && b_id < allocator.entrances.len()
        {
            plan_valid = regain_swing_in(i, b_id, allocator, transit_network, graph, slices);
            let at = Vector2::new(*s_pos_x.get(i), *s_pos_y.get(i));
            if !plan_valid
                && let Some(way) = pull_over_way_on(b_id, at, allocator, transit_network)
            {
                if step_along_access_path(i, &way, delta, false, slices).2 {
                    stand_at_kerb(i, b_id, sim_time, allocator, slices);
                }
                return;
            }
        }
        // A freight carrier never enters a building (`PARK-36`): one whose plan a road edit
        // dropped, or one the gate commit sent on to the kerb stop (`ToKerb`, its plan dropped
        // there), goes back onto the lane at its lane point and plans again. A truck pulling
        // into its dock is in its yard, off the road: it ends in its bay below (`PARK-20`), as
        // one whose way in went stale does; its lane point may be gone with the edit, which
        // left it on the road with no place to plan from.
        let pulling_in = trip.freight_gate && trip.phase == ParkingTripPhase::PullIn;
        if !plan_valid && freight && !pulling_in && b_id < allocator.entrances.len() {
            return_to_lane(
                i,
                b_id,
                *s_plan_detach_lane.get(i) as usize,
                *s_plan_detach_lane_d.get(i),
                sim_time,
                allocator,
                transit_network,
                graph,
                pathfind_count,
                slices,
            );
            return;
        }
        if !plan_valid {
            // A road edit drops the access plan of an agent already on its access path
            // (`PARK-11`). A walk to the car or a pull-in ends where it was going, as one that
            // reaches its end below does, and the parking phase plans the next leg from the bay;
            // only a leg that ends at a door arrives there.
            if matches!(
                slices.parking_trip.get(i).phase,
                crate::simulation::parking::ParkingTripPhase::WalkToCar
                    | crate::simulation::parking::ParkingTripPhase::PullIn
            ) {
                slices.parking_trip.get_mut(i).ready = true;
                *s_speed.get_mut(i) = 0.0;
                return;
            }
            let ingress_target = allocator
                .entrances
                .get(b_id)
                .map(|entrance| entrance.door_pos)
                .unwrap_or(Vector2::new(*s_pos_x.get(i), *s_pos_y.get(i)));
            arrive_in_building(i, b_id, ingress_target, sim_time, slices);
            return;
        }
        if trip.freight_gate && trip.phase == ParkingTripPhase::None && slices.parking.is_some() {
            // At the gate's lane point, holding the dock granted to it at the end of the line
            // before the gate (`PARK-36`): the parking phase's ordered commit sends it in this
            // tick (`PARK-20`). It stands meanwhile.
            slices.parking_trip.get_mut(i).ready = true;
            *s_speed.get_mut(i) = 0.0;
            return;
        }
        // A walk across the yard between a place and its own building's door (`PARK-40` round
        // W3): no lane at either end. Three compares for every other agent here.
        if yard_walk_plan(
            *s_access_flags.get(i),
            *slices.planned_attach_lane.get(i),
            *s_plan_detach_lane.get(i),
        ) {
            walk_the_yard(i, b_id, trip, delta, sim_time, allocator, slices);
            return;
        }
        // Off a parking leg there is no endpoint to look up: most agents here, every tick.
        let parking_entrance = slices
            .parking
            .filter(|_| trip.phase != ParkingTripPhase::None)
            .and_then(|p| p.trip_entrance(trip, false, allocator, transit_network, graph));
        let detach_lane_id = *s_plan_detach_lane.get(i) as usize;
        let detach_lane_d = *s_plan_detach_lane_d.get(i);
        // A truck bound for a building's door stops at its kerb instead (`PARK-36`); one a save
        // from before the line moved to the gate sent on to wait for a dock at the door's kerb
        // stop, at its place in the line there, beside where it leaves the lane.
        let at_kerb = freight && !trip.freight_gate && trip.phase == ParkingTripPhase::None;
        let door = &allocator.entrances[b_id];
        // A building with a pull-over (`ECON-82`): its swing for a truck that left the lane there,
        // the kerb beside its lane point for any other.
        let pull_over = at_kerb
            .then(|| pull_over_stand(b_id, allocator, transit_network))
            .flatten();
        let swing = pull_over
            .and_then(|stand| stand.way(detach_lane_id, detach_lane_d, false, transit_network));
        let kerb_entrance = if at_kerb && pull_over.is_none() {
            kerb_stop_entrance(door, graph, FREIGHT_KERB_INSET_M)
        } else if at_kerb || (trip.freight_gate && trip.phase == ParkingTripPhase::ToKerb) {
            transit_network.lane_system.lanes.get(detach_lane_id).and_then(|lane| {
                let point = BuildingAllocator::sample_pos_on_lane(lane, detach_lane_d);
                kerb_stop_beside(door, graph, point)
            })
        } else {
            None
        };
        // The building's own door, and its walked way (`PARK-40`); a place or a kerb stop has
        // none.
        let own_door = kerb_entrance.is_none() && parking_entrance.is_none();
        let entrance = kerb_entrance
            .as_ref()
            .or(parking_entrance.as_ref())
            .unwrap_or(door);
        let way = if own_door { allocator.walk_ways.way(b_id) } else { &[] };
        let legal_detach = planned_detach_is_legal(
            *s_tmode.get(i),
            entrance,
            detach_lane_id,
            detach_lane_d,
            *s_plan_detach_n.get(i),
            transit_network,
            graph,
        );
        // The walked polyline, borrowed from whichever path was built: a bay's or a dock's
        // manoeuvre (`PARK-21`: a dock's way, on the stack) or the door's access path.
        let maneuver;
        let access;
        // A drop-off's kerb stop (`PARK-34`) is reached by the door's access path, its door point
        // at the kerb: no place, no manoeuvre.
        let kerb_stop = trip.drop_off && trip.destination.is_none();
        let exact_path = if trip.phase == crate::simulation::parking::ParkingTripPhase::PullIn && !kerb_stop {
            maneuver = slices.parking.and_then(|p| p.maneuver_path(trip.destination, detach_lane_id, detach_lane_d, transit_network, true, trip.freight_gate));
            maneuver.as_ref().map(ManeuverPath::as_slice)
        } else if let Some(swing) = &swing {
            Some(swing.as_slice())
        } else if legal_detach {
            access = local_access_path(
                *s_tmode.get(i),
                entrance,
                way,
                detach_lane_id,
                detach_lane_d,
                transit_network,
                graph,
                true,
            );
            access.as_ref().map(AccessPath::as_slice)
        } else {
            None
        };

        if let (true, Some(path)) = (legal_detach, exact_path) {
            // A truck granted a dock while it waits at the kerb before the gate (`PARK-36`)
            // stands beside its pull-in's first point: it heads for the gate and follows the
            // way in from there. Every other pull-in starts on its polyline.
            let (current, next_pos, reached_door) = step_along_access_path(
                i,
                path,
                delta,
                trip.freight_gate && trip.phase == ParkingTripPhase::PullIn,
                slices,
            );
            // Past the near kerb, the hop's second point, it has crossed (`PARK-32`).
            if *slices.crossing_lane.get(i) != u32::MAX
                && (reached_door
                    || local_access_target_segment(next_pos, path).is_none_or(|next| next > 1))
            {
                *slices.crossing_lane.get_mut(i) = u32::MAX;
            }
            if crate::debug::Channel::Traffic.enabled()
                && local_access_should_log_step(current, next_pos, path, reached_door)
            {
                let seg_before = local_access_target_segment(current, path);
                let seg_after = local_access_target_segment(next_pos, path);
                traffic_log!(
                    "[ACCESS_INGRESS_STEP] agent={} bldg={} mode={} lane={}({}) lane_d={:.2} seg_before={:?} seg_after={:?} reached_door={} current=({:.2},{:.2}) next=({:.2},{:.2}) p0=({:.2},{:.2}) p1=({:.2},{:.2}) p2=({:.2},{:.2}) p3=({:.2},{:.2}) count={}",
                    i,
                    b_id,
                    transit_mode_label(*s_tmode.get(i)),
                    detach_lane_id,
                    local_access_side_label(*s_tmode.get(i), entrance, detach_lane_id),
                    detach_lane_d,
                    seg_before,
                    seg_after,
                    reached_door,
                    current.x,
                    current.y,
                    next_pos.x,
                    next_pos.y,
                    point(path, 0).x,
                    point(path, 0).y,
                    point(path, 1).x,
                    point(path, 1).y,
                    point(path, 2).x,
                    point(path, 2).y,
                    point(path, 3).x,
                    point(path, 3).y,
                    path.len(),
                );
            }
            if reached_door {
                let ingress_target = path[path.len() - 1];
                if crate::debug::Channel::Traffic.enabled() {
                    traffic_log!(
                        "[ACCESS_INGRESS_DONE] agent={} bldg={} pos=({:.2},{:.2}) activity_before={} flags=0x{:02x}",
                        i,
                        b_id,
                        ingress_target.x,
                        ingress_target.y,
                        *s_activity.get(i),
                        *s_access_flags.get(i),
                    );
                }
                if matches!(trip.phase, crate::simulation::parking::ParkingTripPhase::WalkToCar | crate::simulation::parking::ParkingTripPhase::PullIn) {
                    slices.parking_trip.get_mut(i).ready = true;
                    *s_speed.get_mut(i) = 0.0;
                } else if at_kerb || trip.phase == ParkingTripPhase::ToKerb {
                    stand_at_kerb(i, b_id, sim_time, allocator, slices);
                } else {
                    arrive_in_building(i, b_id, ingress_target, sim_time, slices);
                }
            }
        } else if trip.freight_gate && trip.phase == ParkingTripPhase::PullIn {
            // A truck pulling into its dock whose way in went stale (`PARK-20`): it ends in its
            // bay, as one whose plan was dropped does above, and is never put back on the road.
            slices.parking_trip.get_mut(i).ready = true;
            *s_speed.get_mut(i) = 0.0;
        } else {
            return_to_lane(
                i,
                b_id,
                detach_lane_id,
                detach_lane_d,
                sim_time,
                allocator,
                transit_network,
                graph,
                pathfind_count,
                slices,
            );
        }
    }
}

/// Steps agent `i` along its walk across the yard (`PARK-40` round W3): on a `WalkToDoor` leg
/// from its place to the door of building `b_id`, which it enters at the end, or on a
/// `WalkToCar` leg from the door to its place, where it stands `ready` for the parking phase to
/// start its pull-out, as a walk to the car ends at its bay. A walker leaves the car beside it
/// and heads for the way's second point first (`PARK-35`). Without the way any more (an asset
/// reload, its place gone) the leg ends where it was going, as one whose plan was dropped does:
/// never stuck. O(way points) on the stack, no allocation.
///
/// Safety: `i` must be unique to the current worker for every raw slice in `slices`.
unsafe fn walk_the_yard(
    i: usize,
    b_id: usize,
    trip: ParkingTrip,
    delta: f32,
    sim_time: f32,
    allocator: &BuildingAllocator,
    slices: &MovementSlices,
) {
    unsafe {
        let to_door = trip.phase == ParkingTripPhase::WalkToDoor;
        let place = if to_door { trip.destination } else { trip.source };
        let path = slices
            .parking
            .filter(|_| to_door || trip.phase == ParkingTripPhase::WalkToCar)
            .and_then(|parking| parking.yard_path(place, to_door));
        let reached = match &path {
            Some(path) => step_along_access_path(i, path.as_slice(), delta, to_door, slices).2,
            None => true,
        };
        if !reached {
            return;
        }
        if to_door {
            let door = path.as_ref().map_or_else(
                || allocator.entrances.get(b_id).map(|e| e.door_pos),
                |path| path.as_slice().last().copied(),
            );
            let here = Vector2::new(*slices.pos_x.get(i), *slices.pos_y.get(i));
            arrive_in_building(i, b_id, door.unwrap_or(here), sim_time, slices);
        } else {
            slices.parking_trip.get_mut(i).ready = true;
            *slices.speed.get_mut(i) = 0.0;
        }
    }
}

/// Gives freight carrier `i`, off its lane without a plan, the plan of the swing onto building
/// `b_id`'s pull-over (`ECON-82`) again, when it stands on that swing as the roads now are; false,
/// with nothing changed, when it does not. A road edit that leaves the lane beside the strip as it
/// was changes nothing for the truck. O(lane points), no allocation.
///
/// Safety: `i` must be unique to the current worker for every raw slice in `slices`.
unsafe fn regain_swing_in(
    i: usize,
    b_id: usize,
    allocator: &BuildingAllocator,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    slices: &MovementSlices,
) -> bool {
    unsafe {
        let at = Vector2::new(*slices.pos_x.get(i), *slices.pos_y.get(i));
        let Some((stand, _)) = pull_over_swing_in(b_id, at, allocator, transit_network) else {
            return false;
        };
        let Some(node) = lane_origin_node(stand.lane, transit_network, graph) else {
            return false;
        };
        *slices.planned_detach_n.get_mut(i) = node;
        *slices.planned_detach_lane.get_mut(i) = stand.lane as u32;
        *slices.planned_detach_lane_d.get_mut(i) = stand.enter_d;
        *slices.access_flags.get_mut(i) |= ACCESS_PLAN_VALID;
        true
    }
}

/// The near lane of the entrance vehicle `i` heads for (its freight gate's, else `door`), the
/// point on it beside where the vehicle stands and the node the lane starts at (`PARK-57`): where
/// one that lost its lane point joins the road again. Beside the left kerb of a one-way road the
/// near lane is the entrance's one lane. `None` where the road is gone. O(lane points), no
/// allocation.
///
/// Safety: `i` must be unique to the current worker for every raw slice in `slices`.
unsafe fn near_lane_beside(
    i: usize,
    door: &BuildingEntrance,
    allocator: &BuildingAllocator,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    slices: &MovementSlices,
) -> Option<(usize, f32, u32)> {
    unsafe {
        let trip = *slices.parking_trip.get(i);
        let gate = slices
            .parking
            .and_then(|p| p.replan_entrance(trip, allocator, transit_network, graph));
        let entrance = gate.as_ref().unwrap_or(door);
        let lanes = &transit_network.lane_system.lanes;
        let (lane_id, lane) = [same_side_car_lane(entrance), opposite_side_car_lane(entrance)]
            .into_iter()
            .find_map(|id| lanes.get(id).map(|lane| (id, lane)))?;
        let node = lane_origin_node(lane_id, transit_network, graph)?;
        let at = Vector2::new(*slices.pos_x.get(i), *slices.pos_y.get(i));
        let d = BuildingAllocator::project_point_to_polyline_s(&lane.geometry, at);
        Some((lane_id, d.min(lane.length), node))
    }
}

/// Puts agent `i`, on its access path towards building `b_id`, back on its detach lane at its
/// lane point (a car through an attach gap, `TRAFFIC-11`) and plans it again to its entrance:
/// for an invalid ingress plan, and for a freight carrier that never enters a building
/// (`PARK-36`). A vehicle whose lane point a road edit dropped with its plan takes the near lane
/// beside where it stands (`PARK-57`, [`near_lane_beside`]). Without that lane either it is left
/// without a place on the road, and the replan watchdog moves it to a border node.
///
/// Safety: `i` must be unique to the current worker for every raw slice in `slices`.
#[allow(clippy::too_many_arguments)]
unsafe fn return_to_lane(
    i: usize,
    b_id: usize,
    detach_lane_id: usize,
    detach_lane_d: f32,
    sim_time: f32,
    allocator: &BuildingAllocator,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    pathfind_count: &AtomicU32,
    slices: &MovementSlices,
) {
    unsafe {
        let s_pos_x = &slices.pos_x;
        let s_pos_y = &slices.pos_y;
        let s_transit = &slices.transit;
        let s_cur_n = &slices.cur_n;
        let s_plan_detach_n = &slices.planned_detach_n;
        let s_access_flags = &slices.access_flags;
        let s_next_replan_time = &slices.next_replan_time;
        let s_cur_e = &slices.cur_e;
        let s_lane_id = &slices.lane_id;
        let s_lane_d = &slices.lane_d;
        let s_tmode = &slices.tmode;
        let s_path = &slices.path;
        let s_path_idx = &slices.path_idx;
        let s_speed = &slices.speed;
        let entrance = &allocator.entrances[b_id];
        let lane_gone = transit_network.lane_system.lanes.get(detach_lane_id).is_none();
        let (detach_lane_id, detach_lane_d) = if lane_gone
            && *s_tmode.get(i) != MODE_WALK
            && let Some((lane, d, node)) =
                near_lane_beside(i, entrance, allocator, transit_network, graph, slices)
        {
            *s_plan_detach_n.get_mut(i) = node;
            (lane, d)
        } else {
            (detach_lane_id, detach_lane_d)
        };
        if let Some(ingress_origin) = local_access_point(
            *s_tmode.get(i),
            entrance,
            detach_lane_id,
            detach_lane_d,
            transit_network,
        ) {
            *s_pos_x.get_mut(i) = ingress_origin.x;
            *s_pos_y.get_mut(i) = ingress_origin.y;
            // A car returns to the lane through an attach gap, as egress does (`TRAFFIC-11`).
            if *s_tmode.get(i) == MODE_WALK {
                enter_lane!(
                    slices,
                    i,
                    transit_network,
                    detach_lane_id,
                    detach_lane_d,
                    *s_plan_detach_n.get(i)
                );
            } else {
                hold_for_lane_attach!(
                    slices,
                    i,
                    transit_network,
                    detach_lane_id,
                    detach_lane_d,
                    *s_plan_detach_n.get(i)
                );
            }
            *s_speed.get_mut(i) = 0.0;
            s_path.get_mut(i).clear();
            if crate::debug::Channel::Traffic.enabled() {
                traffic_log!(
                    "[ACCESS_INGRESS_ABORT] agent={} bldg={} mode={} lane={} lane_d={:.2} ingress_origin=({:.2},{:.2}) reason=invalid-ingress-plan flags=0x{:02x}",
                    i,
                    b_id,
                    transit_mode_label(*s_tmode.get(i)),
                    detach_lane_id,
                    detach_lane_d,
                    ingress_origin.x,
                    ingress_origin.y,
                    *s_access_flags.get(i),
                );
            }
            *s_path_idx.get_mut(i) = 0;
            *s_transit.get_mut(i) = TRANSIT_NETWORK;
            if sim_time >= *s_next_replan_time.get(i) {
                // One on the near lane beside it is past the lane's start and turned in there from
                // no road: its plan must not ask for the turn from its own road back onto it.
                let came_by = if lane_gone { usize::MAX } else { *s_cur_e.get(i) };
                match plan_network_replan(
                    *s_plan_detach_n.get(i),
                    came_by,
                    None,
                    b_id,
                    *s_tmode.get(i),
                    *s_access_flags.get(i),
                    allocator,
                    transit_network,
                    graph,
                    pathfind_count,
                    Some((i, "invalid-ingress-replan")),
                    None,
                    slices.parking.and_then(|p| p.replan_entrance(*slices.parking_trip.get(i), allocator, transit_network, graph)),
                ) {
                    Ok(replan) => apply_network_replan(i, replan, slices),
                    Err(failure) => delay_or_recover_after_network_replan_failure(
                        i,
                        sim_time,
                        allocator,
                        transit_network,
                        graph,
                        pathfind_count,
                        "invalid-ingress-replan",
                        FailureCause::StaleExit {
                            lane: detach_lane_id,
                            lane_d: detach_lane_d,
                            replan: Some(failure),
                        },
                        slices,
                    ),
                }
            }
        } else {
            *s_cur_n.get_mut(i) = *s_plan_detach_n.get(i);
            *s_cur_e.get_mut(i) = usize::MAX;
            *s_lane_id.get_mut(i) = usize::MAX;
            *s_lane_d.get_mut(i) = 0.0;
            *s_speed.get_mut(i) = 0.0;
            s_path.get_mut(i).clear();
            *s_path_idx.get_mut(i) = 0;
            *s_next_replan_time.get_mut(i) = sim_time + NETWORK_REPLAN_DELAY_S;
            *s_transit.get_mut(i) = TRANSIT_NETWORK;
        }    }
}

/// Stands freight carrier `i` at the kerb stop of building `b_id`, which its access path has
/// reached (`PARK-36`), out of the driving lane and drawn: one with a yard trip waits there,
/// `ready`, for a dock in the order its gate stamped; any other delivers or loads there at its
/// shipment's next check, its stand timed from now. O(1).
///
/// Safety: `i` must be unique to the current worker for every raw slice in `slices`.
unsafe fn stand_at_kerb(
    i: usize,
    b_id: usize,
    sim_time: f32,
    allocator: &BuildingAllocator,
    slices: &MovementSlices,
) {
    unsafe {
        let trip = slices.parking_trip.get_mut(i);
        if trip.freight_gate {
            trip.phase = ParkingTripPhase::AtKerb;
            trip.ready = true;
        } else {
            *trip = ParkingTrip {
                phase: ParkingTripPhase::AtKerb,
                target: allocator.building_handles.handle(b_id).to_bits(),
                ..ParkingTrip::default()
            };
            *slices.jstart.get_mut(i) = sim_time;
        }
        *slices.speed.get_mut(i) = 0.0;
    }
}
