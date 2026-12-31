// SPDX-License-Identifier: GPL-3.0-or-later

//! Main simulation loop for agents: transit state machine and movement.

mod access;
mod arrivals;
mod claims;
#[cfg(any(test, feature = "test-support"))]
mod contract_fixtures;
#[cfg(test)]
mod contract;
mod frontage;
#[cfg(test)]
mod give_way_tests;
#[cfg(test)]
mod junction_tests;
mod gridlock;
mod lane_buckets;
mod lane_nav;
mod movement;
pub use movement::WALK_PHASE_CYCLES_PER_METER;
mod movement_pass;
mod planning;
mod parking;
#[cfg(test)]
mod ring_capacity_tests;
pub(crate) use access::LocalAccessPath as ParkingAccessPath;
pub use access::{MANEUVER_POINTS, ManeuverPath};
pub(crate) use access::AccessPath;
pub(crate) use parking::ParkingWork;
#[cfg(test)]
pub(in crate::simulation::economy::agents) use parking::{AnswerCounts, take_answer_counts};
pub use planning::quote_parking_leg;
#[cfg(any(test, feature = "test-support"))]
pub use planning::quote_bay_walk;
#[cfg(test)]
pub(crate) use planning::quote_parking_trip;
pub use planning::ResidentMobility;
pub(crate) use planning::estimate_parking_trip_seconds_within;
#[cfg(test)]
pub(crate) use planning::{estimate_commute_seconds, estimate_parking_trip_seconds};
pub use access::local_access_target_segment as parking_path_target_segment;
pub use access::local_access_path;
pub use access::CROSSING_GAVE_UP;
pub use access::CROSSING_GIVE_UP_S;
pub(crate) use access::NO_JOIN_HOLD;
pub use access::{
    DROP_OFF_KERB_INSET_M, FREIGHT_KERB_INSET_M, heading_on_pull_over, kerb_stop_beside,
    kerb_stop_entrance, pull_over_stand,
};
pub(crate) use access::{LinePlaces, gate_line_d, kerb_queue_entrance};
mod route_preview;
mod runtime;
mod schedule;
#[cfg(any(test, feature = "test-support"))]
pub use schedule::agent_arrival_minute;
pub use schedule::{agent_out_for_work, car_return_minutes};
pub(crate) use schedule::{NoCarReturn, agent_shift_end_minutes, agent_shift_end_slot};
mod scrub;
mod slices;
mod speed;
mod stranded;
mod traffic;
pub(crate) use traffic::{Junctions, RoadBodies};
pub use traffic::road_bodies::RoadBody;
mod trip_failures;
mod walk_lanes;

use super::data::AgentSystem;
use super::{
    MODE_CAR, TRANSIT_ACCESS_EGRESS, TRANSIT_ACCESS_INGRESS, TRANSIT_IMMIGRATING,
    TRANSIT_IN_BUILDING, TRANSIT_INTERSECTION, TRANSIT_NETWORK, transit_is_visible,
};
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::core::time::TimeSystem;
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::traffic_log;

const TRAFFIC_DEBUG_STATIONARY_EPS_M: f32 = 0.02;
const TRAFFIC_DEBUG_STATIONARY_AFTER_S: f32 = 3.0;
const TRAFFIC_DEBUG_STATIONARY_LOG_INTERVAL_S: f32 = 5.0;

#[cfg(any(test, feature = "test-support"))]
pub use planning::estimate_trip_seconds_between;
pub use planning::{
    BuildingTripEnds, SharedNetworkQuotes, TripEstimate, TripQueryScratch,
    estimate_building_origin_trip_seconds,
};
pub(crate) use planning::{
    BuildingWalkingAccess, BuiltTripPlan, PedestrianReachability, building_origin_trip_is_feasible,
    estimate_building_origin_trip_seconds_with_scratch, estimate_trip_seconds_with_scratch,
    plan_border_arrival, plan_building_origin_trip, plan_building_to_border_trip,
    plan_car_trip_between_entrances, plan_entrance_to_border_trip,
};
// The agent inspector draws the route the movement rules below would follow.
pub use route_preview::{PlannedRoute, RouteEnd, planned_route, yard_walk_path, yard_walk_points};
// Shared with the junction debug view and its stall detector.
pub(crate) use lane_buckets::LaneBucketScratch;
pub use gridlock::GridlockReport;
pub(crate) use gridlock::{GridlockChecker, SavedGridlock};
pub(crate) use stranded::StrandedWalkers;
pub use traffic::{connector_turn_speed, idm_acceleration};
pub(in crate::simulation::economy::agents) use traffic::lane_attach_slot_clear;
#[cfg(any(test, feature = "test-support"))]
pub use traffic::lane_half_length;
pub use traffic::LaneBody;
// The lane-entry audit sizes its lane fit with it.
#[cfg(any(test, feature = "test-support"))]
pub use traffic::lane_body;
#[cfg(test)]
pub(in crate::simulation::economy::agents) use traffic::tail_looks;
#[cfg(test)]
pub(in crate::simulation::economy::agents) use lane_nav::{
    EntryLanes, lane_hosts_turn_preparation, preferred_entry_lanes,
};
pub(crate) use trip_failures::TripFailureLog;
#[cfg(any(test, feature = "test-support"))]
pub use trip_failures::FailurePlaces;
#[cfg(any(test, feature = "test-support"))]
pub use trip_failures::probe_tally;

// A released visit names the store on the outward leg and leaves from it on the return.
// The activity pair excludes employees at that same store. O(1), no saved trip flag.
fn visit_requires_car(
    current: usize,
    activity: u8,
    target: usize,
    planned_activity: u8,
    allocator: &BuildingAllocator,
) -> bool {
    use super::{ACTIVITY_HOME, ACTIVITY_SHOPPING};
    use crate::simulation::economy::definitions::load_runtime_economy_catalog;
    let store = match (activity, planned_activity) {
        (ACTIVITY_HOME, ACTIVITY_SHOPPING) => target,
        (ACTIVITY_SHOPPING, ACTIVITY_HOME) => current,
        _ => return false,
    };
    let Some(building) = allocator.buildings.get(store) else { return false };
    let catalog = load_runtime_economy_catalog()
        .unwrap_or_else(|err| panic!("could not load built-in runtime economy catalog: {err}"));
    catalog.profile_by_runtime_id(building.economy_profile_runtime_id)
        .is_some_and(|profile| profile.visits_by_car)
}

impl AgentSystem {
    /// Advances the agent simulation by `delta` seconds.
    pub fn tick(
        &mut self,
        allocator: &BuildingAllocator,
        transit_network: &mut TransitNetwork,
        graph: &mut RegionGraph,
        delta: f32,
        time: &TimeSystem,
    ) {
        self.tick_internal(allocator, transit_network, graph, delta, time, None);
    }

    /// Advances residents with persistent parking. Its own phases are O(candidates + transitions
    /// × route query work): only the movement pass the city always runs visits every agent.
    /// Shared parking mutations commit in stable agent order after parallel movement.
    #[allow(clippy::too_many_arguments)]
    pub fn tick_with_parking(
        &mut self, allocator: &BuildingAllocator, transit_network: &mut TransitNetwork, graph: &mut RegionGraph, delta: f32, time: &TimeSystem, parking: &mut crate::simulation::parking::ParkingSystem,
    ) {
        self.settle_displaced_cars(parking, allocator, transit_network, graph);
        self.tick_internal(allocator, transit_network, graph, delta, time, Some(parking));
    }

    #[allow(clippy::too_many_arguments)]
    fn tick_internal(
        &mut self, allocator: &BuildingAllocator, transit_network: &mut TransitNetwork, graph: &mut RegionGraph, delta: f32, time: &TimeSystem, mut parking: Option<&mut crate::simulation::parking::ParkingSystem>,
    ) {
        self.sim_time += delta;
        let n = self.agents.len();
        if n == 0 {
            if !self.dirty_lanes.is_empty() {
                self.rebuild_lanes(transit_network.lane_system.lanes.len(), 0);
            }
            self.update_frontage_delay_cache(transit_network, graph, delta);
            return;
        }

        self.scrub_building_refs_if_revised(allocator, n);
        let (lane_count, live_lane_agent_count) =
            self.prepare_lane_buckets_for_tick(transit_network, n);
        transit_network.lane_system.refresh_turn_speeds();
        transit_network.lane_system.refresh_frontage_lanes(graph);
        self.prepare_road_bodies(transit_network, graph, delta);
        self.prepare_junctions(transit_network, graph, delta);
        self.update_idm_speeds(delta, transit_network, graph, n, live_lane_agent_count);

        if let Some(parking) = parking.as_deref_mut() {
            self.prepare_parking_movement(parking,transit_network);
        }
        self.dispatch_movement_pass(allocator, transit_network, graph, delta, time, n, parking.as_deref());
        self.note_stranded_walkers();
        if let Some(parking) = parking {
            self.commit_parking_transitions(delta, parking, allocator, transit_network, graph);
        }
        self.collect_trip_arrivals();
        self.report_trip_failures(allocator);
        self.log_stationary_visible_pedestrians(delta, n);

        self.rebuild_lanes(lane_count, n);
        self.update_frontage_delay_cache(transit_network, graph, delta);
    }

    /// Builds at load what the first tick would otherwise build (`SIM-02-K` part 4): the
    /// building-reference scrub against the loaded buildings and the lane-bucket snapshot of
    /// the loaded agents. Both are functions of the loaded state, which the tick would read
    /// unchanged, so its results are the same and the first tick finds both current.
    /// O(agents + lanes).
    pub fn prepare_loaded_tick(
        &mut self,
        allocator: &BuildingAllocator,
        transit_network: &TransitNetwork,
    ) {
        self.gridlock.bind_loaded_lanes(transit_network);
        self.rebuild_parking_work();
        let n = self.agents.len();
        if n == 0 {
            return;
        }
        self.scrub_building_refs_if_revised(allocator, n);
        self.prepare_lane_buckets_for_tick(transit_network, n);
    }

    // A building-reference revision may leave agents holding indices of removed buildings.
    fn scrub_building_refs_if_revised(&mut self, allocator: &BuildingAllocator, n: usize) {
        let building_ref_revision = allocator.building_ref_revision();
        if self.last_building_ref_scrub_revision != building_ref_revision {
            self.scrub_invalid_building_refs(allocator.buildings.len(), n);
            self.last_building_ref_scrub_revision = building_ref_revision;
            self.invalidate_lane_bucket_snapshot();
        }
    }

    fn log_stationary_visible_pedestrians(&mut self, delta: f32, n: usize) {
        if !crate::debug::Channel::Traffic.enabled() {
            return;
        }

        self.traffic_debug_last_pos_x.resize(n, f32::NAN);
        self.traffic_debug_last_pos_y.resize(n, f32::NAN);
        self.traffic_debug_stationary_s.resize(n, 0.0);
        self.traffic_debug_next_log_time.resize(n, 0.0);

        for i in 0..n {
            let transit = self.agents.transit[i];
            let is_visible_pedestrian =
                transit_is_visible(transit) && self.agents.transit_mode[i] != MODE_CAR;
            let x = self.agents.pos_x[i];
            let z = self.agents.pos_y[i];
            if !is_visible_pedestrian {
                self.traffic_debug_last_pos_x[i] = x;
                self.traffic_debug_last_pos_y[i] = z;
                self.traffic_debug_stationary_s[i] = 0.0;
                self.traffic_debug_next_log_time[i] = 0.0;
                continue;
            }

            let last_x = self.traffic_debug_last_pos_x[i];
            let last_z = self.traffic_debug_last_pos_y[i];
            if !last_x.is_finite() || !last_z.is_finite() {
                self.traffic_debug_last_pos_x[i] = x;
                self.traffic_debug_last_pos_y[i] = z;
                continue;
            }

            let moved = (x - last_x).hypot(z - last_z);
            self.traffic_debug_last_pos_x[i] = x;
            self.traffic_debug_last_pos_y[i] = z;

            if moved > TRAFFIC_DEBUG_STATIONARY_EPS_M {
                self.traffic_debug_stationary_s[i] = 0.0;
                self.traffic_debug_next_log_time[i] = 0.0;
                continue;
            }

            let stationary_s = self.traffic_debug_stationary_s[i] + delta.max(0.0);
            self.traffic_debug_stationary_s[i] = stationary_s;
            if stationary_s < TRAFFIC_DEBUG_STATIONARY_AFTER_S
                || self.sim_time < self.traffic_debug_next_log_time[i]
            {
                continue;
            }

            self.traffic_debug_next_log_time[i] =
                self.sim_time + TRAFFIC_DEBUG_STATIONARY_LOG_INTERVAL_S;
            traffic_log!(
                "[VISIBLE_PEDESTRIAN_STATIONARY] agent={} stationary_s={:.1} transit={} pos=({:.2},{:.2}) lane={} lane_d={:.2} node={} edge={} path_idx={}/{} current_bldg={} target_bldg={} flags=0x{:02x} next_replan={:.1}",
                i,
                stationary_s,
                transit_label(transit),
                x,
                z,
                self.agents.current_lane_id[i],
                self.agents.lane_distance[i],
                self.agents.current_node[i],
                self.agents.current_edge[i],
                self.agents.current_path_index[i],
                self.agents.current_path[i].len(),
                self.agents.current_building[i],
                self.agents.target_building[i],
                self.agents.access_flags[i],
                self.agents.next_replan_time[i],
            );
        }
    }
}

fn transit_label(transit: u8) -> &'static str {
    match transit {
        TRANSIT_IN_BUILDING => "in_building",
        TRANSIT_ACCESS_EGRESS => "access_egress",
        TRANSIT_NETWORK => "network",
        TRANSIT_ACCESS_INGRESS => "access_ingress",
        TRANSIT_IMMIGRATING => "immigrating",
        TRANSIT_INTERSECTION => "intersection",
        _ => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::runtime::dispatch_agents;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Verifies that `dispatch_agents` visits every index in `0..n` exactly once,
    /// both below the PAR_THRESHOLD (sequential path) and above it (parallel path).
    #[test]
    fn test_dispatch_agents_visits_each_index_once() {
        for n in [10_usize, 499, 500, 501, 600] {
            let counts: Vec<AtomicUsize> = (0..n).map(|_| AtomicUsize::new(0)).collect();
            dispatch_agents(n, |i| {
                counts[i].fetch_add(1, Ordering::Relaxed);
            });
            for (i, c) in counts.iter().enumerate() {
                assert_eq!(
                    c.load(Ordering::Relaxed),
                    1,
                    "n={n}: index {i} was visited {} time(s), expected 1",
                    c.load(Ordering::Relaxed)
                );
            }
        }
    }
}
