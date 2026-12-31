// SPDX-License-Identifier: GPL-3.0-or-later

//! Unsafe SoA slice wrappers used by the parallel agent movement pass.

use super::trip_failures::FailureSink;
use crate::simulation::economy::agents::data::AgentVec;
use crate::simulation::economy::agents::{MODE_CAR, traffic_weight};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::lanes::LaneSystem;

// Expand inside the caller's existing unsafe movement scope: no additional raw-pointer
// access boundary or unsafe helper is needed. Evaluate inputs before borrowing the fields.
macro_rules! enter_lane {
    ($s:expr, $i:expr, $network:expr, $id:expr, $distance:expr, $node:expr) => {{
        let (s, i, id, distance, node) = ($s, $i, $id, $distance, $node);
        let mode = *s.tmode.get(i);
        s.count_road_entry(i, &$network.lane_system, id);
        crate::simulation::economy::agents::lane_state::LaneStateMut {
            agent: i,
            lane: s.lane_id.get_mut(i),
            edge: s.cur_e.get_mut(i),
            node: s.cur_n.get_mut(i),
            distance: s.lane_d.get_mut(i),
            transit: s.transit.get_mut(i),
        }
        .enter(&$network.lane_system, mode, id, distance, node);
        // On a lane, a crossing is over (`PARK-32`).
        *s.crossing_lane.get_mut(i) = u32::MAX;
    }};
}
pub(super) use enter_lane;

// Stands a vehicle off every lane at an attach point until movement finds the slot clear
// (`LaneHoldMut::hold`). Same expansion rules as `enter_lane!`.
macro_rules! hold_for_lane_attach {
    ($s:expr, $i:expr, $network:expr, $id:expr, $distance:expr, $node:expr) => {{
        let (s, i, id, distance, node) = ($s, $i, $id, $distance, $node);
        let mode = *s.tmode.get(i);
        s.count_road_entry(i, &$network.lane_system, id);
        crate::simulation::economy::agents::lane_state::LaneHoldMut {
            agent: i,
            lane: s.lane_id.get_mut(i),
            edge: s.cur_e.get_mut(i),
            node: s.cur_n.get_mut(i),
            distance: s.lane_d.get_mut(i),
            transit: s.transit.get_mut(i),
            attach_lane: s.planned_attach_lane.get_mut(i),
            attach_d: s.planned_attach_lane_d.get_mut(i),
            flags: s.access_flags.get_mut(i),
            speed: s.speed.get_mut(i),
        }
        .hold(&$network.lane_system, mode, id, distance, node);
        *s.crossing_lane.get_mut(i) = u32::MAX;
    }};
}
pub(super) use hold_for_lane_attach;

// Safety invariant upheld by callers:
// Rayon's `(0..n).into_par_iter()` visits each index `i` exactly once. All
// mutable field accesses below index into disjoint SoA slots, so the raw
// pointers do not alias for a given field during one parallel pass. The wrapper
// is never stored beyond the lifetime of the tick scope.
/// Raw pointer view over one mutable SoA column during a parallel tick pass.
pub(super) struct RawSlice<T> {
    ptr: *mut T,
    len: usize,
}

unsafe impl<T: Send> Send for RawSlice<T> {}
unsafe impl<T: Send> Sync for RawSlice<T> {}

impl<T> RawSlice<T> {
    /// Creates a raw view over a vector that is borrowed by the surrounding tick scope.
    pub(super) fn new(v: &mut Vec<T>) -> Self {
        Self {
            ptr: v.as_mut_ptr(),
            len: v.len(),
        }
    }

    #[inline(always)]
    /// Returns an immutable reference to one index after caller-proven bounds and alias checks.
    pub(super) unsafe fn get(&self, i: usize) -> &T {
        debug_assert!(i < self.len);
        unsafe { &*self.ptr.add(i) }
    }

    #[inline(always)]
    // Shared `&self` is intentional: workers share one view and the per-index disjointness
    // invariant above is what makes the returned `&mut` unique.
    #[allow(clippy::mut_from_ref)]
    /// Returns a mutable reference to one index that must be unique to the current worker.
    pub(super) unsafe fn get_mut(&self, i: usize) -> &mut T {
        debug_assert!(i < self.len);
        unsafe { &mut *self.ptr.add(i) }
    }
}

/// Disjoint SoA slices used by `process_agent_movement` for parallel data access.
pub(crate) struct MovementSlices<'a> {
    // The roads whose day's traffic the vehicles add to (`CIV-02`).
    pub(super) roads: Option<&'a RegionGraph>,
    pub(super) parking: Option<&'a crate::simulation::parking::ParkingSystem>,
    pub(super) parking_quotes: Option<&'a super::SharedNetworkQuotes>,
    // The trucks standing in the lines before freight gates, by building, sorted (`PARK-36`,
    // `ParkingWork::kerb_lines`): read only, for where an arriving truck leaves the lane.
    pub(super) kerb_lines: &'a [(u64, crate::simulation::economy::agents::AgentHandle)],
    // The holds of the vehicles waiting in leaving lines, by agent index, sorted (`PARK-32`,
    // `ParkingWork::exit_holds`): read only, by the egress step.
    pub(super) exit_holds: &'a [(usize, f32)],
    pub(super) parking_trip: RawSlice<crate::simulation::parking::ParkingTrip>,
    pub(super) home: RawSlice<usize>,
    pub(super) work: RawSlice<usize>,
    // Read only, by the schedule of a resident who holds no job (`ECON-78`).
    pub(super) school: RawSlice<usize>,
    #[cfg(any(test, feature = "test-support"))]
    pub(super) pupils_stay_home: bool,
    // Read only: who is ill has no work or school to go to, only its bed (`CIV-04`).
    pub(super) ill: RawSlice<u8>,
    pub(super) care: RawSlice<usize>,
    pub(super) age_group: RawSlice<u8>,
    // Read only, for a student's bicycle (`cycling::rider_group`).
    pub(super) education: RawSlice<u8>,
    // Read only, for a walker's drawn stride (`walker_gait::walker_is_child`).
    pub(super) household_id: RawSlice<usize>,
    pub(super) birth_day: RawSlice<i32>,
    pub(super) pos_x: RawSlice<f32>,
    pub(super) pos_y: RawSlice<f32>,
    pub(super) activity: RawSlice<u8>,
    pub(super) transit: RawSlice<u8>,
    pub(super) jstart: RawSlice<f32>,
    pub(super) schedule_seed: RawSlice<u32>,
    pub(super) cached_commute_minutes: RawSlice<u16>,
    pub(super) next_commute_refresh_time: RawSlice<f32>,
    pub(super) next_departure_day: RawSlice<u32>,
    pub(super) next_departure_minute: RawSlice<u16>,
    pub(super) next_departure_origin: RawSlice<usize>,
    pub(super) next_departure_target: RawSlice<usize>,
    pub(super) next_departure_activity: RawSlice<u8>,
    pub(super) cached_schedule_work_building: RawSlice<usize>,
    pub(super) cached_work_profile_index: RawSlice<u16>,
    pub(super) pending_household_size: RawSlice<u16>,
    pub(super) freight_shipment_id: RawSlice<u64>,
    pub(super) cur_b: RawSlice<usize>,
    pub(super) tgt_b: RawSlice<usize>,
    pub(super) planned_tgt_b: RawSlice<usize>,
    pub(super) freight_target_border_node: RawSlice<u32>,
    pub(super) cur_n: RawSlice<u32>,
    pub(super) planned_attach_n: RawSlice<u32>,
    pub(super) planned_detach_n: RawSlice<u32>,
    pub(super) planned_attach_lane: RawSlice<u32>,
    pub(super) planned_detach_lane: RawSlice<u32>,
    pub(super) planned_attach_lane_d: RawSlice<f32>,
    pub(super) planned_detach_lane_d: RawSlice<f32>,
    pub(super) access_flags: RawSlice<u8>,
    pub(super) next_replan_time: RawSlice<f32>,
    pub(super) network_replan_failures: RawSlice<u8>,
    pub(super) cur_e: RawSlice<usize>,
    pub(super) lane_id: RawSlice<usize>,
    pub(super) lane_d: RawSlice<f32>,
    pub(super) lane_change_from_lane: RawSlice<u32>,
    pub(super) lane_change_start_d: RawSlice<f32>,
    pub(super) lane_change_length: RawSlice<f32>,
    pub(super) overtake_blocked_time: RawSlice<f32>,
    // The lane crossed on a far-side access leg and the wait for a gap there (`PARK-32`).
    pub(super) crossing_lane: RawSlice<u32>,
    pub(super) crossing_wait: RawSlice<f32>,
    pub(super) overtake_cooldown: RawSlice<f32>,
    pub(super) tmode: RawSlice<u8>,
    // Read only: with `tmode`, the body in a lane (`lane_body`).
    pub(super) vehicle_type: RawSlice<u8>,
    pub(super) planned_activity: RawSlice<u8>,
    pub(super) path: RawSlice<Vec<u32>>,
    pub(super) path_idx: RawSlice<usize>,
    pub(super) walk_lanes: RawSlice<Vec<i8>>,
    pub(super) has_car: RawSlice<bool>,
    pub(super) speed: RawSlice<f32>,
    pub(super) walk_phase: RawSlice<f32>,
    // Written as an agent sets off from a building, when it is in no lane bucket; read for the
    // agents in the buckets.
    pub(super) cycling: RawSlice<bool>,
    /// Trip failures found during the pass, for the `events` log.
    pub(super) failures: FailureSink,
}

impl<'a> MovementSlices<'a> {
    /// Borrows the movement columns without allocating; callers must keep their storage
    /// fixed and alive until the parallel pass and its serial claim phase finish.
    #[inline(always)]
    pub(super) fn new(agents: &mut AgentVec) -> Self {
        Self {
            roads: None,
            parking: None,
            parking_quotes: None,
            kerb_lines: &[],
            exit_holds: &[],
            parking_trip: RawSlice::new(&mut agents.parking_trip),
            home: RawSlice::new(&mut agents.home_building),
            work: RawSlice::new(&mut agents.work_building),
            school: RawSlice::new(&mut agents.school_building),
            #[cfg(any(test, feature = "test-support"))]
            pupils_stay_home: false,
            ill: RawSlice::new(&mut agents.ill),
            care: RawSlice::new(&mut agents.care_building),
            age_group: RawSlice::new(&mut agents.age_group),
            education: RawSlice::new(&mut agents.education),
            household_id: RawSlice::new(&mut agents.household_id),
            birth_day: RawSlice::new(&mut agents.birth_day),
            pos_x: RawSlice::new(&mut agents.pos_x),
            pos_y: RawSlice::new(&mut agents.pos_y),
            activity: RawSlice::new(&mut agents.activity),
            transit: RawSlice::new(&mut agents.transit),
            jstart: RawSlice::new(&mut agents.journey_start_time),
            schedule_seed: RawSlice::new(&mut agents.schedule_seed),
            cached_commute_minutes: RawSlice::new(&mut agents.cached_commute_minutes),
            next_commute_refresh_time: RawSlice::new(&mut agents.next_commute_refresh_time),
            next_departure_day: RawSlice::new(&mut agents.next_departure_day),
            next_departure_minute: RawSlice::new(&mut agents.next_departure_minute),
            next_departure_origin: RawSlice::new(&mut agents.next_departure_origin_building),
            next_departure_target: RawSlice::new(&mut agents.next_departure_target_building),
            next_departure_activity: RawSlice::new(&mut agents.next_departure_activity),
            cached_schedule_work_building: RawSlice::new(&mut agents.cached_schedule_work_building),
            cached_work_profile_index: RawSlice::new(&mut agents.cached_work_profile_index),
            pending_household_size: RawSlice::new(&mut agents.pending_household_size),
            freight_shipment_id: RawSlice::new(&mut agents.freight_shipment_id),
            cur_b: RawSlice::new(&mut agents.current_building),
            tgt_b: RawSlice::new(&mut agents.target_building),
            planned_tgt_b: RawSlice::new(&mut agents.planned_target_building),
            freight_target_border_node: RawSlice::new(&mut agents.freight_target_border_node),
            cur_n: RawSlice::new(&mut agents.current_node),
            planned_attach_n: RawSlice::new(&mut agents.planned_attach_node),
            planned_detach_n: RawSlice::new(&mut agents.planned_detach_node),
            planned_attach_lane: RawSlice::new(&mut agents.planned_attach_lane_id),
            planned_detach_lane: RawSlice::new(&mut agents.planned_detach_lane_id),
            planned_attach_lane_d: RawSlice::new(&mut agents.planned_attach_lane_d),
            planned_detach_lane_d: RawSlice::new(&mut agents.planned_detach_lane_d),
            access_flags: RawSlice::new(&mut agents.access_flags),
            next_replan_time: RawSlice::new(&mut agents.next_replan_time),
            network_replan_failures: RawSlice::new(&mut agents.network_replan_failures),
            cur_e: RawSlice::new(&mut agents.current_edge),
            lane_id: RawSlice::new(&mut agents.current_lane_id),
            lane_d: RawSlice::new(&mut agents.lane_distance),
            lane_change_from_lane: RawSlice::new(&mut agents.lane_change_from_lane_id),
            lane_change_start_d: RawSlice::new(&mut agents.lane_change_start_d),
            lane_change_length: RawSlice::new(&mut agents.lane_change_length_m),
            overtake_blocked_time: RawSlice::new(&mut agents.overtake_blocked_time_s),
            crossing_lane: RawSlice::new(&mut agents.crossing_lane),
            crossing_wait: RawSlice::new(&mut agents.crossing_wait_s),
            overtake_cooldown: RawSlice::new(&mut agents.overtake_cooldown_s),
            tmode: RawSlice::new(&mut agents.transit_mode),
            vehicle_type: RawSlice::new(&mut agents.vehicle_type),
            planned_activity: RawSlice::new(&mut agents.planned_activity),
            path: RawSlice::new(&mut agents.current_path),
            path_idx: RawSlice::new(&mut agents.current_path_index),
            walk_lanes: RawSlice::new(&mut agents.walk_lanes),
            has_car: RawSlice::new(&mut agents.has_car),
            speed: RawSlice::new(&mut agents.speed),
            walk_phase: RawSlice::new(&mut agents.walk_phase),
            cycling: RawSlice::new(&mut agents.cycling),
            failures: FailureSink::default(),
        }
    }

    // Counts vehicle `i` in the day's traffic of the road of lane `id`, which it enters or is held
    // for, before its own columns say so: once a road, so not again when a held vehicle attaches or
    // one changes its lane. A junction's lane is no road, and a walker or cyclist no traffic.
    // O(1): one relaxed atomic addition a road entered.
    #[inline]
    pub(super) unsafe fn count_road_entry(&self, i: usize, lanes: &LaneSystem, id: usize) {
        unsafe {
            if *self.tmode.get(i) == MODE_CAR
                && let Some(roads) = self.roads
                && let Some(edge) = lanes.lanes.get(id).map(|lane| lane.edge_id)
                && edge != usize::MAX
                && edge != *self.cur_e.get(i)
            {
                roads.count_traffic(edge, traffic_weight(*self.vehicle_type.get(i)));
            }
        }
    }
}
