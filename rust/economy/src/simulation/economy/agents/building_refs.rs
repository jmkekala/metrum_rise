// SPDX-License-Identifier: GPL-3.0-or-later

//! Agent references to building allocator indices.

use super::data::{AMBULANCE_CALLED, AgentSystem};
use super::tick::{BuiltTripPlan, plan_building_origin_trip, plan_building_to_border_trip};
use super::{
    ACCESS_FREIGHT_BORDER_DESTINATION, ACTIVITY_CARE, ACTIVITY_HOME, ACTIVITY_SCHOOL,
    ACTIVITY_SHOPPING, ACTIVITY_WORK, MODE_WALK,
    TRANSIT_ACCESS_EGRESS, TRANSIT_ACCESS_INGRESS, TRANSIT_IN_BUILDING, TRANSIT_NETWORK,
    age_group_can_work,
};
use crate::simulation::buildings::allocator::{BuildingAllocator, baseline_private_zone_slot};
use crate::simulation::economy::households::HouseholdSystem;
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::types::{NodeType, TransitFlags, TransitType};
use crate::simulation::zoning::ZoneType;
use godot::prelude::Vector2;
use rayon::prelude::*;
use std::collections::HashMap;

impl AgentSystem {
    // Agents any of whose building references name `building_id`, ascending: the only agents
    // a removal's eviction and evacuation change, found on the pool. O(A/p) (`SIM-02-K`).
    fn agents_referencing_building(&self, building_id: usize) -> Vec<usize> {
        self.agents_referencing_buildings(building_id, building_id)
    }

    /// Agents any of whose building references name `first` or `second`, ascending, in one
    /// scan on the pool (`SIM-02-K`): a removal of `first` that moves building `second` into its
    /// index finds here every agent its evacuation, eviction and remap change, and passes them
    /// to [`Self::evacuate_building_among`], [`Self::evict_building_unhousing_arrivals`] and
    /// [`Self::remap_building_among`]. O(A/p).
    pub(crate) fn agents_referencing_buildings(&self, first: usize, second: usize) -> Vec<usize> {
        let agents = &self.agents;
        crate::thread_pools::install(|| {
            (0..agents.len())
                .into_par_iter()
                .filter(|&i| {
                    self.building_columns()
                        .iter()
                        .any(|column| column[i] == first || column[i] == second)
                })
                .collect()
        })
    }

    /// Agents any of whose building references name one of `buildings` (ascending, unique),
    /// ascending, in one scan on the pool: the candidates of a batch of removals (`ZONE-09`'s
    /// road demolition), which name every agent the batch's evacuations, evictions and remaps
    /// change when `buildings` holds the removed buildings and every building their
    /// swap-removes move. O(A/p * log buildings).
    pub fn agents_referencing_any_building(&self, buildings: &[usize]) -> Vec<usize> {
        debug_assert!(buildings.is_sorted());
        let agents = &self.agents;
        crate::thread_pools::install(|| {
            (0..agents.len())
                .into_par_iter()
                .filter(|&i| {
                    self.building_columns()
                        .iter()
                        .any(|column| buildings.binary_search(&column[i]).is_ok())
                })
                .collect()
        })
    }

    // The agent columns that hold building indices, as `remap_building_indices` remaps them.
    pub(super) fn building_columns(&self) -> [&Vec<usize>; 10] {
        let agents = &self.agents;
        [
            &agents.home_building,
            &agents.work_building,
            &agents.school_building,
            &agents.care_building,
            &agents.current_building,
            &agents.target_building,
            &agents.planned_target_building,
            &agents.next_departure_origin_building,
            &agents.next_departure_target_building,
            &agents.cached_schedule_work_building,
        ]
    }

    // Whether agent `i` names `building_id` in any building column. O(1).
    fn references_building(&self, i: usize, building_id: usize) -> bool {
        self.building_columns()
            .iter()
            .any(|column| column[i] == building_id)
    }

    // `candidates` (ascending) that name `building_id` now, ascending. O(candidates).
    fn referencing_among(&self, building_id: usize, candidates: &[usize]) -> Vec<usize> {
        candidates
            .iter()
            .copied()
            .filter(|&i| self.references_building(i, building_id))
            .collect()
    }

    /// Clears schedule-derived building cache fields for one agent.
    pub(crate) fn clear_schedule_building_cache(&mut self, agent_idx: usize) {
        self.agents.cached_commute_minutes[agent_idx] = 0;
        self.agents.next_commute_refresh_time[agent_idx] = 0.0;
        self.agents.next_departure_day[agent_idx] = u32::MAX;
        self.agents.next_departure_minute[agent_idx] = 0;
        self.agents.next_departure_origin_building[agent_idx] = usize::MAX;
        self.agents.next_departure_target_building[agent_idx] = usize::MAX;
        self.agents.next_departure_activity[agent_idx] = 0;
        self.agents.cached_schedule_work_building[agent_idx] = usize::MAX;
        self.agents.cached_work_profile_index[agent_idx] = u16::MAX;
    }

    /// Assigns an agent to a household (`usize::MAX` for none) without touching movement state,
    /// keeping the household member lists sorted. O(household sizes).
    pub fn assign_household_id(&mut self, agent_idx: usize, household_id: usize) {
        if agent_idx < self.agents.len() {
            self.set_household_membership(agent_idx, household_id);
        }
    }

    /// Converts a border household carrier into an ordinary resident inside its home building.
    pub(crate) fn materialize_household_carrier(
        &mut self,
        agent_idx: usize,
        household_id: usize,
        age_group: u8,
        door_pos: Option<Vector2>,
    ) {
        if agent_idx >= self.agents.len() {
            return;
        }
        self.leave_lane_buckets(agent_idx);
        self.set_household_membership(agent_idx, household_id);
        self.agents.age_group[agent_idx] = age_group;
        self.agents.pending_household_size[agent_idx] = 0;
        self.agents.pending_household_adults[agent_idx] = 0;
        self.agents.pending_household_elders[agent_idx] = 0;
        self.agents.pending_household_schooling[agent_idx] = 0;
        self.agents.target_building[agent_idx] = usize::MAX;
        self.agents.planned_target_building[agent_idx] = usize::MAX;
        self.clear_route_and_lane_state(agent_idx);
        self.agents.next_replan_time[agent_idx] = 0.0;
        self.agents.network_replan_failures[agent_idx] = 0;
        self.agents.transit_mode[agent_idx] = MODE_WALK;
        self.agents.activity[agent_idx] = 0;
        self.agents.planned_activity[agent_idx] = 0;
        self.agents.transit[agent_idx] = TRANSIT_IN_BUILDING;
        if let Some(door) = door_pos {
            self.agents.pos_x[agent_idx] = door.x;
            self.agents.pos_y[agent_idx] = door.y;
        }
        self.clear_schedule_building_cache(agent_idx);
    }

    /// Makes border household carrier `agent_idx`, whose home goes before it arrives
    /// (`ECON-29`), the first member of its new household `household_id`, where it stands: it
    /// carries no household any more, and the removal then treats it as any resident of the
    /// home (`evacuate_referencing` or `evict_referencing` clear its home and its trip there).
    /// One still held at its border never set out: it settles there in no building, as a
    /// resident displaced indoors waits for its household's next home. O(household size).
    pub(crate) fn unhouse_household_carrier(
        &mut self,
        agent_idx: usize,
        household_id: usize,
        age_group: u8,
    ) {
        self.adopt_household_carrier(agent_idx, household_id, age_group);
        if self.held_at_border(agent_idx) {
            self.release_departure(agent_idx);
            // Held at the border it is in no lane bucket, and its trip was never planned.
            self.agents.target_building[agent_idx] = usize::MAX;
            self.agents.planned_target_building[agent_idx] = usize::MAX;
            self.clear_route_and_lane_state(agent_idx);
            self.agents.transit_mode[agent_idx] = MODE_WALK;
            self.agents.transit[agent_idx] = TRANSIT_IN_BUILDING;
            self.agents.current_building[agent_idx] = usize::MAX;
        }
    }

    /// Makes border household carrier `agent_idx` the first member of its new household
    /// `household_id` where it is, its trip untouched: it carries no household any more. The
    /// family arrival makes it so as its car parks, on its walk to the door (`PARK-35`). O(1)
    /// plus the household's member list.
    pub(crate) fn adopt_household_carrier(
        &mut self,
        agent_idx: usize,
        household_id: usize,
        age_group: u8,
    ) {
        self.set_household_membership(agent_idx, household_id);
        self.agents.age_group[agent_idx] = age_group;
        self.agents.pending_household_size[agent_idx] = 0;
        self.agents.pending_household_adults[agent_idx] = 0;
        self.agents.pending_household_elders[agent_idx] = 0;
        self.agents.pending_household_schooling[agent_idx] = 0;
        self.clear_schedule_building_cache(agent_idx);
    }

    /// Drops the trip of agent `agent_idx`, loaded from a save, whose destination is gone, as an
    /// evacuation drops it (`evacuate_referencing`): no destination, no plan, so a walker on the
    /// road waits at its lane end for its household's next home (`TRAFFIC-24`) instead of
    /// replanning to nowhere. Load only, before the lane buckets are built. O(1).
    pub(crate) fn drop_taken_trip(&mut self, agent_idx: usize) {
        self.agents.target_building[agent_idx] = usize::MAX;
        self.agents.planned_target_building[agent_idx] = usize::MAX;
        self.agents.planned_activity[agent_idx] = 0;
        self.clear_access_plan_and_path(agent_idx);
        self.agents.next_replan_time[agent_idx] = 0.0;
    }

    /// Updates a household member after their household relocates to a new home.
    pub fn relocate_household_member_home(
        &mut self,
        agent_idx: usize,
        old_home: usize,
        new_home: usize,
        old_home_live: bool,
    ) {
        if agent_idx >= self.agents.len() {
            return;
        }

        if self.agents.home_building[agent_idx] != new_home {
            self.agents.home_building[agent_idx] = new_home;
            self.ask_for_a_nearer_school(agent_idx);
            self.clear_schedule_building_cache(agent_idx);
        }

        // On its way out (`TRANSIT_ACCESS_EGRESS`) an agent still names the building it left, and a
        // driver pulling out the one it drives to: it keeps the trip (`PARK-51`).
        if old_home_live && self.is_inside(agent_idx, old_home) {
            self.stand_inside(agent_idx, new_home, ACTIVITY_HOME);
        } else {
            let mut needs_replan = false;
            let on_access = self.on_access_path(agent_idx);
            if old_home_live && self.agents.target_building[agent_idx] == old_home {
                if on_access {
                    self.agents.planned_target_building[agent_idx] = new_home;
                } else {
                    self.agents.target_building[agent_idx] = new_home;
                    needs_replan = true;
                }
            }
            if old_home_live && self.agents.planned_target_building[agent_idx] == old_home {
                self.agents.planned_target_building[agent_idx] = new_home;
                needs_replan = !on_access;
            }
            let current = self.agents.current_building[agent_idx];
            let target = self.agents.target_building[agent_idx];
            let work = self.agents.work_building[agent_idx];
            let school = self.agents.school_building[agent_idx];
            let care = self.agents.care_building[agent_idx];
            let bound_home_or_work = [new_home, work, school, care]
                .into_iter()
                .any(|place| place != usize::MAX && (current == place || target == place));
            if !old_home_live && current == usize::MAX && target == usize::MAX {
                self.agents.target_building[agent_idx] = new_home;
                self.agents.planned_target_building[agent_idx] = new_home;
                self.agents.activity[agent_idx] = 0;
                // Its way to the new home is a new journey (`TRAFFIC-42`): the trip it was on
                // when it lost its home ended there, possibly days ago, and an arrival is
                // charged its time on the road.
                self.agents.journey_start_time[agent_idx] = self.sim_time;
                // Invalid ingress settles an unhoused resident without a current building.
                // Rehousing must resume ingress, since building-origin planning needs one.
                if self.agents.transit[agent_idx] == TRANSIT_IN_BUILDING {
                    self.agents.transit[agent_idx] = TRANSIT_ACCESS_INGRESS;
                }
                needs_replan = true;
            } else if !old_home_live
                && !bound_home_or_work
                && self.agents.planned_target_building[agent_idx] == usize::MAX
                && self.agents.activity[agent_idx] != ACTIVITY_SHOPPING
            {
                // A member evicted while away (a shopper released at or on the way to the
                // store) goes to the new home after its current trip: the schedule only moves
                // agents at home, at work or at school.
                self.agents.planned_target_building[agent_idx] = new_home;
                self.agents.planned_activity[agent_idx] = ACTIVITY_HOME;
            }
            if needs_replan {
                self.clear_plan_in_place(agent_idx);
                self.agents.next_replan_time[agent_idx] = 0.0;
                self.agents.network_replan_failures[agent_idx] = 0;
                self.clear_schedule_building_cache(agent_idx);
            }
        }
    }

    /// Updates a household member after their household loses its home.
    pub fn evict_household_member_home(&mut self, agent_idx: usize, old_home: usize) {
        if agent_idx >= self.agents.len() {
            return;
        }

        if self.agents.home_building[agent_idx] != usize::MAX {
            self.agents.home_building[agent_idx] = usize::MAX;
            self.clear_schedule_building_cache(agent_idx);
        }

        if self.is_inside(agent_idx, old_home) {
            self.leave_lane_buckets(agent_idx);
            self.agents.current_building[agent_idx] = usize::MAX;
            self.agents.target_building[agent_idx] = usize::MAX;
            self.agents.planned_target_building[agent_idx] = usize::MAX;
            self.agents.transit[agent_idx] = TRANSIT_ACCESS_INGRESS;
            self.clear_route_and_lane_state(agent_idx);
        } else {
            let mut needs_replan = false;
            let on_access = self.on_access_path(agent_idx);
            if self.agents.target_building[agent_idx] == old_home && !on_access {
                self.agents.target_building[agent_idx] = usize::MAX;
                needs_replan = true;
            }
            if self.agents.planned_target_building[agent_idx] == old_home {
                self.agents.planned_target_building[agent_idx] = usize::MAX;
                needs_replan = !on_access;
            }
            // The eviction cancelled this shopper's trip and its return home, and a visitor has no
            // home to return to when its visit ends; the schedule skips an agent on an errand, so
            // hand it back explicitly: it goes to the household's next home (`PARK-54`).
            if self.agents.activity[agent_idx] == ACTIVITY_SHOPPING {
                self.agents.activity[agent_idx] = ACTIVITY_HOME;
            }
            if needs_replan {
                self.clear_plan_in_place(agent_idx);
                self.agents.next_replan_time[agent_idx] = 0.0;
                self.agents.network_replan_failures[agent_idx] = 0;
                self.clear_schedule_building_cache(agent_idx);
            }
            // A walker whose trip home this cancelled waits on the road for the household's next
            // home and is reported (`TRAFFIC-19`).
            self.note_waiting_for_home(agent_idx);
        }
    }

    // Puts the agent, inside another building, into `building` at `activity` without a trip. O(1).
    fn stand_inside(&mut self, agent_idx: usize, building: usize, activity: u8) {
        self.leave_lane_buckets(agent_idx);
        self.agents.current_building[agent_idx] = building;
        self.agents.target_building[agent_idx] = usize::MAX;
        self.agents.planned_target_building[agent_idx] = usize::MAX;
        self.agents.transit[agent_idx] = TRANSIT_IN_BUILDING;
        self.agents.activity[agent_idx] = activity;
        self.clear_route_and_lane_state(agent_idx);
    }

    /// Whether the agent stands inside `building`, not on an access path that names it. O(1).
    pub(crate) fn is_inside(&self, agent_idx: usize, building: usize) -> bool {
        self.agents.transit[agent_idx] == TRANSIT_IN_BUILDING
            && self.agents.current_building[agent_idx] == building
    }

    // An agent on its access path keeps the trip it is on (`TRAFFIC-29`): off the road it has no
    // lane to plan from, and a pull-in or a walk to a door ends at its own bay or door. Once
    // inside, the ordinary schedule sends it on. O(1).
    fn on_access_path(&self, agent_idx: usize) -> bool {
        matches!(
            self.agents.transit[agent_idx],
            TRANSIT_ACCESS_EGRESS | TRANSIT_ACCESS_INGRESS
        )
    }

    /// Gives child `agent_idx` a place at school `school` (`usize::MAX` for none) in place of its
    /// present one, and keeps both schools' numbers of pupils (`ECON-78`). A pupil in or on its way
    /// to the old one goes home as a worker does whose job ends. O(1).
    pub fn set_school(
        &mut self,
        agent_idx: usize,
        school: usize,
        allocator: &mut BuildingAllocator,
    ) {
        let old = self.agents.school_building[agent_idx];
        self.give_up_place(agent_idx, allocator);
        self.agents.school_building[agent_idx] = school;
        if let Some(new) = allocator.buildings.get_mut(school) {
            new.enrolled += 1;
        }
        if old != school {
            self.clear_schedule_building_cache(agent_idx);
            if old != usize::MAX {
                self.leave_day_place(agent_idx, old, ACTIVITY_SCHOOL);
            }
        }
    }

    /// Ends the place at a school of `agent_idx`, who is leaving the city or changing schools, and
    /// nothing else of it. O(1).
    pub(super) fn give_up_place(&mut self, agent_idx: usize, allocator: &mut BuildingAllocator) {
        let old = std::mem::replace(&mut self.agents.school_building[agent_idx], usize::MAX);
        self.agents.school_asks[agent_idx] = false;
        if let Some(old) = allocator.buildings.get_mut(old) {
            old.enrolled = old.enrolled.saturating_sub(1);
        }
    }

    // A child with a place whose home changed asks for a quicker school. O(1).
    fn ask_for_a_nearer_school(&mut self, agent_idx: usize) {
        self.agents.school_asks[agent_idx] = self.agents.school_building[agent_idx] != usize::MAX;
    }

    /// Gives ill resident `agent_idx` a bed at hospital `hospital`, or with `usize::MAX` ends the one
    /// it holds, and keeps the hospitals' numbers of patients (`CIV-04`). Whatever ends a bed while
    /// its hospital stands comes here: a patient in it or on its way there goes home as a worker does
    /// whose job ends. The commute kept for its job or school stays. O(1).
    pub fn set_care(
        &mut self,
        agent_idx: usize,
        hospital: usize,
        allocator: &mut BuildingAllocator,
    ) {
        let old = self.give_up_bed(agent_idx, allocator);
        self.agents.care_building[agent_idx] = hospital;
        if let Some(new) = allocator.buildings.get_mut(hospital) {
            new.patients += 1;
        }
        if old == usize::MAX || old == hospital {
            return;
        }
        self.leave_day_place(agent_idx, old, ACTIVITY_CARE);
        // The schedule would keep who also works there for a shift.
        if self.is_inside(agent_idx, old) && self.agents.work_building[agent_idx] == old {
            self.agents.planned_target_building[agent_idx] = self.agents.home_building[agent_idx];
            self.agents.planned_activity[agent_idx] = ACTIVITY_HOME;
        }
    }

    /// Ends the bed of `agent_idx`, who is leaving the city or whose bed changes, and nothing else of
    /// it; returns its hospital. An ambulance called for it has been called off before
    /// (`Hospitals::drop_call`). O(1).
    pub(super) fn give_up_bed(
        &mut self,
        agent_idx: usize,
        allocator: &mut BuildingAllocator,
    ) -> usize {
        debug_assert!(!self.ambulance_called(agent_idx), "agent {agent_idx} waits without a bed");
        let old = std::mem::replace(&mut self.agents.care_building[agent_idx], usize::MAX);
        if let Some(old) = allocator.buildings.get_mut(old) {
            old.patients = old.patients.saturating_sub(1);
        }
        old
    }

    /// Whether resident `agent_idx` lies in the hospital bed it holds. O(1).
    pub fn is_in_bed(&self, agent_idx: usize) -> bool {
        let hospital = self.agents.care_building[agent_idx];
        hospital != usize::MAX && self.is_inside(agent_idx, hospital)
    }

    /// Puts patient `agent_idx`, idle at home, into the bed it holds: its ambulance has brought it
    /// (`CIV-04`). O(1).
    pub(crate) fn lie_in_bed(&mut self, agent_idx: usize) {
        self.stand_inside(agent_idx, self.agents.care_building[agent_idx], ACTIVITY_CARE);
    }

    /// The day of resident `agent_idx`'s illness, 1 for the first, 0 for a well one. O(1).
    pub fn ill_day(&self, agent_idx: usize) -> u8 {
        self.agents.ill[agent_idx] & !AMBULANCE_CALLED
    }

    /// Whether patient `agent_idx` waits at home for an ambulance (`CIV-04`). O(1).
    pub fn ambulance_called(&self, agent_idx: usize) -> bool {
        self.agents.ill[agent_idx] & AMBULANCE_CALLED != 0
    }

    /// Marks patient `agent_idx` as waiting for an ambulance or not; only `Hospitals`, whose fetch
    /// it goes with, calls this. O(1).
    pub(crate) fn set_ambulance_called(&mut self, agent_idx: usize, called: bool) {
        let ill = &mut self.agents.ill[agent_idx];
        *ill = *ill & !AMBULANCE_CALLED | if called { AMBULANCE_CALLED } else { 0 };
    }

    /// Ends the bed of a patient who does not lie in it yet, before its home changes or goes: it
    /// asks again from the next one. One waiting for an ambulance keeps it: that brings it from
    /// either home. O(1).
    pub(crate) fn give_up_unreached_bed(
        &mut self,
        agent_idx: usize,
        allocator: &mut BuildingAllocator,
    ) {
        if self.agents.care_building[agent_idx] != usize::MAX
            && !self.is_in_bed(agent_idx)
            && !self.ambulance_called(agent_idx)
        {
            self.set_care(agent_idx, usize::MAX, allocator);
        }
    }

    // Ends the place of a pupil and the bed of a patient of building `building_id`, which goes with
    // its numbers of them; the removal itself sends home whoever is in it or on the way. O(1).
    fn leave_removed_service(&mut self, agent_idx: usize, building_id: usize) {
        if self.agents.school_building[agent_idx] == building_id {
            self.agents.school_building[agent_idx] = usize::MAX;
            self.agents.school_asks[agent_idx] = false;
            self.clear_schedule_building_cache(agent_idx);
        }
        if self.agents.care_building[agent_idx] == building_id {
            debug_assert!(!self.ambulance_called(agent_idx), "agent {agent_idx} waits without a bed");
            self.agents.care_building[agent_idx] = usize::MAX;
        }
    }

    // Takes from the agent its trip to `place`, where its job, its place at a school or its bed has
    // ended; `activity` is what it did there. One inside goes home by its schedule. O(1).
    fn leave_day_place(&mut self, agent_idx: usize, place: usize, activity: u8) {
        let mut needs_replan = false;
        // A farm can also be home: changing jobs must preserve a trip home from shopping. So can a
        // workplace be the hospital its worker is on the way to as a patient.
        let place_is_home = place == self.agents.home_building[agent_idx];
        let has_other_use = place_is_home || place == self.agents.care_building[agent_idx];
        let on_access = self.on_access_path(agent_idx);
        if self.agents.target_building[agent_idx] == place
            && (!has_other_use || self.agents.activity[agent_idx] == activity)
            && !on_access
        {
            self.agents.target_building[agent_idx] = usize::MAX;
            needs_replan = true;
        }
        // Nor does a trip held to shop at the old workplace go with the job (`ECON-38`).
        if self.agents.planned_target_building[agent_idx] == place
            && (!has_other_use || self.agents.planned_activity[agent_idx] == activity)
            && !self.held_at_work(agent_idx)
        {
            self.agents.planned_target_building[agent_idx] = usize::MAX;
            needs_replan = !on_access;
        }
        if needs_replan {
            self.clear_plan_in_place(agent_idx);
            self.agents.next_replan_time[agent_idx] = 0.0;
            self.agents.network_replan_failures[agent_idx] = 0;
            // A homeless walker whose trip this cancelled waits at its lane end for a home
            // (`TRAFFIC-24`): report it as eviction does. Report-only.
            self.note_waiting_for_home(agent_idx);
        }
        if place_is_home
            && self.agents.current_building[agent_idx] == place
            && self.agents.transit[agent_idx] == TRANSIT_IN_BUILDING
            && self.agents.activity[agent_idx] == activity
        {
            self.agents.activity[agent_idx] = ACTIVITY_HOME;
        }
    }

    /// The first day of resident `agent_idx`'s illness (`CIV-04`). A trip to work or school it has
    /// not set off on is off, and one at work in its own home, as a farmer, stops; one on the road
    /// ends its trip as ever. The schedule sends it home from anywhere else and keeps it there. O(1).
    pub(crate) fn fall_ill(&mut self, agent_idx: usize) {
        let by_day = |activity| matches!(activity, ACTIVITY_WORK | ACTIVITY_SCHOOL);
        self.agents.ill[agent_idx] = 1;
        if self.agents.transit[agent_idx] != TRANSIT_IN_BUILDING {
            return;
        }
        if self.agents.planned_target_building[agent_idx] != usize::MAX
            && by_day(self.agents.planned_activity[agent_idx])
        {
            self.agents.planned_target_building[agent_idx] = usize::MAX;
            self.clear_plan_in_place(agent_idx);
            self.agents.next_replan_time[agent_idx] = 0.0;
        }
        if self.agents.current_building[agent_idx] == self.agents.home_building[agent_idx]
            && by_day(self.agents.activity[agent_idx])
        {
            self.agents.activity[agent_idx] = ACTIVITY_HOME;
        }
    }

    /// Assigns or clears an agent's workplace and invalidates derived work-trip caches. The job is
    /// one that asks for no schooling; hiring sets another level after this.
    pub fn assign_work_building(
        &mut self,
        agent_idx: usize,
        mut work_building: usize,
        mut job_lock_days: u8,
    ) {
        if agent_idx >= self.agents.len() {
            return;
        }
        if work_building != usize::MAX && !age_group_can_work(self.agents.age_group[agent_idx]) {
            work_building = usize::MAX;
            job_lock_days = 0;
        }

        self.agents.job_level[agent_idx] = 0;
        let old_work = self.agents.work_building[agent_idx];
        if old_work != work_building {
            self.agents.work_building[agent_idx] = work_building;
            self.clear_schedule_building_cache(agent_idx);
            if old_work != usize::MAX {
                self.leave_day_place(agent_idx, old_work, ACTIVITY_WORK);
            }
        }
        self.agents.job_lock_until_day[agent_idx] = self.settlement_days + u32::from(job_lock_days);
        self.agents.consecutive_unpaid_days[agent_idx] = 0;
    }

    /// Forcefully removes all agents from a building that has been deleted. O(A/p) to find
    /// them, then O(1) each.
    pub fn evict_building(&mut self, building_id: usize) {
        let referencing = self.agents_referencing_building(building_id);
        self.evict_referencing(building_id, referencing);
    }

    /// [`Self::evict_building`] for a removal that found its agents with
    /// [`Self::agents_referencing_buildings`]: only the ascending `candidates` that still name
    /// `building_id` are evicted, which is every agent that does, since the removal changes no
    /// other agent's references before. O(candidates) (`SIM-02-K`). Removals call
    /// [`Self::evict_building_unhousing_arrivals`]; this is its eviction alone.
    #[cfg(test)]
    pub(crate) fn evict_building_among(&mut self, building_id: usize, candidates: &[usize]) {
        let referencing = self.referencing_among(building_id, candidates);
        self.evict_referencing(building_id, referencing);
    }

    /// Evicts the agents naming `building_id` for its removal, as [`Self::evict_building`] does,
    /// over `candidates` (`SIM-02-K`); each arrival carrier whose home is
    /// `building_id` first becomes its unhoused household
    /// ([`HouseholdSystem::unhouse_arrival_carrier`], `ECON-29`), so no family on its way in is
    /// left carrying a household to nowhere; after an evacuation there is none left. `candidates`
    /// hold every agent naming `building_id` (ascending). O(candidates) plus the households'
    /// sizes.
    pub(crate) fn evict_building_unhousing_arrivals(
        &mut self,
        building_id: usize,
        candidates: &[usize],
        households: &mut HouseholdSystem,
        allocator: &BuildingAllocator,
        day: u32,
    ) {
        let referencing = self.referencing_among(building_id, candidates);
        for &i in &referencing {
            if self.agents.pending_household_size[i] > 0
                && self.agents.home_building[i] == building_id
            {
                households.unhouse_arrival_carrier(i, self, allocator, day);
            }
            if self.agents.work_building[i] == building_id {
                households.count_job_lost(i, self);
            }
        }
        self.evict_referencing(building_id, referencing);
    }

    // A drop-off car pulling out of its stop names the home it left only for its way out
    // (`PARK-34`): with the home gone it ends there, in no building, where its check removes it.
    // O(entries on its lanes).
    fn leaving_drop_off(&mut self, i: usize) -> bool {
        let leaving = self.drives_drop_off_back(i);
        if leaving {
            self.turn_drop_off_back(i);
        }
        leaving
    }

    // Evicts the ascending `referencing` agents, every agent that names `building_id`.
    fn evict_referencing(&mut self, building_id: usize, referencing: Vec<usize>) {
        for i in referencing {
            if self.leaving_drop_off(i) {
                continue;
            }
            let cache_touches_building = self.agents.next_departure_origin_building[i]
                == building_id
                || self.agents.next_departure_target_building[i] == building_id
                || self.agents.cached_schedule_work_building[i] == building_id;
            let mut clear_schedule_cache = cache_touches_building;
            // A worker held to shop on its way home (`ECON-38`) loses the trip with its store,
            // its home or its workplace; a store or home gone leaves it at work.
            self.drop_trip_held_at_work(i);

            self.leave_removed_service(i, building_id);
            if self.agents.work_building[i] == building_id {
                self.agents.work_building[i] = usize::MAX;
                self.agents.job_level[i] = 0;
                clear_schedule_cache = true;
            }
            if self.agents.home_building[i] == building_id {
                self.agents.home_building[i] = usize::MAX;
                // The household survives losing its home; its owner invalidates the address.
                self.agents.pending_household_size[i] = 0;
                clear_schedule_cache = true;
            }
            if self.agents.planned_target_building[i] == building_id {
                self.agents.planned_target_building[i] = usize::MAX;
                clear_schedule_cache = true;
            }

            if self.agents.current_building[i] == building_id {
                self.agents.current_building[i] = usize::MAX;
                self.agents.target_building[i] = usize::MAX;
                self.agents.transit[i] = TRANSIT_ACCESS_INGRESS;
                clear_schedule_cache = true;
            } else if self.agents.target_building[i] == building_id {
                if self.agents.home_building[i] != usize::MAX {
                    self.agents.target_building[i] = self.agents.home_building[i];
                    self.agents.planned_target_building[i] = self.agents.home_building[i];
                    self.agents.activity[i] = 0;
                } else {
                    self.agents.target_building[i] = usize::MAX;
                    self.agents.pending_household_size[i] = 0;
                    self.agents.transit[i] = TRANSIT_ACCESS_INGRESS;
                }
                clear_schedule_cache = true;
            }

            if clear_schedule_cache {
                self.clear_schedule_building_cache(i);
            }
        }
        self.invalidate_lane_bucket_snapshot();
    }

    /// Prepares agents inside a building for visible displacement before that building is removed.
    pub fn evacuate_building_for_removal(
        &mut self,
        building_id: usize,
        households: &mut HouseholdSystem,
        allocator: &mut BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        day: u32,
    ) {
        if building_id >= allocator.buildings.len() {
            return;
        }
        let referencing = self.agents_referencing_building(building_id);
        self.evacuate_referencing(
            building_id,
            referencing,
            &[building_id],
            households,
            allocator,
            transit_network,
            graph,
            day,
        );
    }

    /// [`Self::evacuate_building_for_removal`] for a removal that found its agents with
    /// [`Self::agents_referencing_buildings`]: the ascending `candidates` that name
    /// `building_id` are exactly the agents that the full scan would find (`SIM-02-K`).
    /// O(candidates) plus their trips.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn evacuate_building_among(
        &mut self,
        building_id: usize,
        candidates: &[usize],
        households: &mut HouseholdSystem,
        allocator: &mut BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        day: u32,
    ) {
        if building_id >= allocator.buildings.len() {
            return;
        }
        let referencing = self.referencing_among(building_id, candidates);
        self.evacuate_referencing(
            building_id,
            referencing,
            &[building_id],
            households,
            allocator,
            transit_network,
            graph,
            day,
        );
    }

    /// [`Self::evacuate_building_among`] for each of a batch of removals' `buildings`
    /// (`ZONE-09`'s road demolition), all before the first is removed: each household moves to
    /// a home outside the batch, so the zone index that finds the homes stays current through
    /// the batch instead of being rebuilt after each removal's swap-remove (`O(B)` each).
    /// `candidates` are [`Self::agents_referencing_any_building`]'s over the batch.
    /// O(candidates) per building plus the evacuees' trips.
    #[allow(clippy::too_many_arguments)]
    pub fn evacuate_buildings_among(
        &mut self,
        buildings: &[usize],
        candidates: &[usize],
        households: &mut HouseholdSystem,
        allocator: &mut BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        day: u32,
    ) {
        for &building_id in buildings {
            if building_id >= allocator.buildings.len() {
                continue;
            }
            let referencing = self.referencing_among(building_id, candidates);
            self.evacuate_referencing(
                building_id,
                referencing,
                buildings,
                households,
                allocator,
                transit_network,
                graph,
                day,
            );
        }
    }

    // Evacuates the ascending `referencing` agents, every agent that names `building_id`, and
    // rehouses its households in homes outside `excluded`, which holds `building_id`.
    #[allow(clippy::too_many_arguments)]
    fn evacuate_referencing(
        &mut self,
        building_id: usize,
        referencing: Vec<usize>,
        excluded: &[usize],
        households: &mut HouseholdSystem,
        allocator: &mut BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        day: u32,
    ) {
        // Agents that reference no removed building are left as they are, in both passes.
        let mut household_targets: HashMap<usize, Option<usize>> = HashMap::new();
        for &agent_idx in &referencing {
            if self.agents.home_building[agent_idx] != building_id {
                continue;
            }
            if self.agents.pending_household_size[agent_idx] > 0 {
                // A family on its way in becomes an unhoused household (`ECON-29`): the housing
                // queue finds its home by its own rule, not the first vacancy here. Ascending
                // agent order, so the households are created in a fixed order.
                let household_id = households.unhouse_arrival_carrier(agent_idx, self, allocator, day);
                household_targets.insert(household_id, None);
                continue;
            }
            let household_id = self.agents.household_id[agent_idx];
            if household_id >= households.households.len()
                || household_targets.contains_key(&household_id)
            {
                continue;
            }
            let target_home = Self::claim_available_home_except(allocator, excluded);
            if let Some(home_idx) = target_home {
                let household = &mut households.households[household_id];
                household.home_building_id = home_idx;
                household.stay_failure_days = 0;
                household.unhoused_days_elapsed = 0;
            } else {
                households.households[household_id].home_building_id = usize::MAX;
            }
            household_targets.insert(household_id, target_home);
        }

        // A trip is planned only on the routing hierarchy of the graph it walks (`TRAFFIC-47`):
        // a road edit's take removes buildings after the edit changed the graph and before its
        // routing rebuild is installed (`cch_current` is false), so those occupants leave at the
        // street with no route and the agent tick plans their trips after the adoption. O(1).
        let routing = transit_network.cch_current();
        // Most business removals only need trips home. Resolve a border exit once,
        // and only if a physically displaced occupant has no surviving home.
        let mut border_plan = None;
        for &agent_idx in &referencing {
            if self.leaving_drop_off(agent_idx) {
                continue;
            }
            let household_id = self.agents.household_id[agent_idx];
            let mut home_after_removal = self.agents.home_building[agent_idx];
            // A driver among those put out goes home by its car, once it is known where that
            // stands after the edit (`TRAFFIC-66`).
            if home_after_removal != building_id
                && !self.agents.parking_trip[agent_idx].vehicle.is_none()
                && [
                    self.agents.current_building[agent_idx],
                    self.agents.target_building[agent_idx],
                    self.agents.planned_target_building[agent_idx],
                ]
                .contains(&building_id)
            {
                let agent = self.agent_handle(agent_idx);
                self.put_out.push(agent);
            }
            if home_after_removal == building_id {
                home_after_removal = household_targets
                    .get(&household_id)
                    .copied()
                    .flatten()
                    .unwrap_or(usize::MAX);
                self.give_up_unreached_bed(agent_idx, allocator);
                self.agents.home_building[agent_idx] = home_after_removal;
                self.ask_for_a_nearer_school(agent_idx);
                self.clear_schedule_building_cache(agent_idx);
            }

            self.leave_removed_service(agent_idx, building_id);
            if self.agents.work_building[agent_idx] == building_id {
                households.count_job_lost(agent_idx, self);
                self.agents.work_building[agent_idx] = usize::MAX;
                self.agents.job_level[agent_idx] = 0;
                self.agents.job_lock_until_day[agent_idx] = 0;
                self.clear_schedule_building_cache(agent_idx);
            }

            if self.agents.current_building[agent_idx] == building_id {
                if home_after_removal < allocator.buildings.len() {
                    if routing
                        && let Some(plan) = plan_building_origin_trip(
                            building_id,
                            home_after_removal,
                            ACTIVITY_HOME,
                            // On foot for now: a driver goes to its car once the edit is over
                            // (`put_out` above).
                            // Freight/immigration keep the legacy carrier path until round 2b.
                            self.agents.has_car[agent_idx]
                                && self.agents.parking_trip[agent_idx].vehicle.is_none(),
                            allocator,
                            transit_network,
                            graph,
                            &self.pathfind_count,
                        )
                        && self.start_building_origin_plan_on_network(
                            agent_idx,
                            plan,
                            transit_network,
                            graph,
                        )
                    {
                        continue;
                    }
                    self.place_agent_at_building_street_handoff(
                        agent_idx,
                        building_id,
                        home_after_removal,
                        ACTIVITY_HOME,
                        allocator,
                        transit_network,
                        graph,
                    );
                } else if let Some(plan) = (routing
                    && self.agents.parking_trip[agent_idx].vehicle.is_none())
                .then(|| {
                    // A resident with a persistent car leaves it at its bay here too: the
                    // shared exit plan drives, and a rehousing on the way ends it at a door.
                    border_plan
                        .get_or_insert_with(|| {
                            self.best_border_exit_plan_from_building(
                                building_id,
                                allocator,
                                transit_network,
                                graph,
                            )
                        })
                        .clone()
                })
                .flatten()
                {
                    if !self.start_building_origin_plan_on_network(
                        agent_idx,
                        plan,
                        transit_network,
                        graph,
                    ) {
                        self.place_agent_at_building_street_handoff(
                            agent_idx,
                            building_id,
                            usize::MAX,
                            ACTIVITY_HOME,
                            allocator,
                            transit_network,
                            graph,
                        );
                    }
                } else {
                    self.place_agent_at_building_street_handoff(
                        agent_idx,
                        building_id,
                        usize::MAX,
                        ACTIVITY_HOME,
                        allocator,
                        transit_network,
                        graph,
                    );
                }
            } else if self.agents.planned_target_building[agent_idx] == building_id
                && self.drop_trip_held_at_work(agent_idx)
            {
                // Its store goes, its household is refunded, and it works on to its shift end
                // (`ECON-38`).
            } else if self.agents.target_building[agent_idx] == building_id
                || self.agents.planned_target_building[agent_idx] == building_id
            {
                let target = if home_after_removal < allocator.buildings.len() {
                    home_after_removal
                } else {
                    usize::MAX
                };
                self.agents.target_building[agent_idx] = target;
                self.agents.planned_target_building[agent_idx] = target;
                self.agents.planned_activity[agent_idx] = if target == usize::MAX {
                    0
                } else {
                    ACTIVITY_HOME
                };
                self.clear_access_plan_and_path(agent_idx);
                self.agents.next_replan_time[agent_idx] = 0.0;
                self.agents.network_replan_failures[agent_idx] = 0;
                // A walker with no home left waits on the road for its household's next one
                // (`TRAFFIC-19`), reported as eviction reports it.
                self.note_waiting_for_home(agent_idx);
            }
        }
        self.invalidate_lane_bucket_snapshot();
    }

    fn best_border_exit_plan_from_building(
        &self,
        building_id: usize,
        allocator: &BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Option<BuiltTripPlan> {
        let mut best: Option<(u32, BuiltTripPlan)> = None;
        for (node_idx, node) in graph.nodes().iter().enumerate() {
            if node.node_type != NodeType::Border {
                continue;
            }
            let border_node = node_idx as u32;
            let has_car_connection = graph.node_adjacency(border_node).iter().any(|&edge_idx| {
                let edge = graph.edge(edge_idx);
                !edge.deleted
                    && edge.primary_type == TransitType::Road
                    && (edge.allowed_types & TransitFlags::CAR) != 0
            });
            if !has_car_connection {
                continue;
            }
            let Some(plan) = plan_building_to_border_trip(
                building_id,
                border_node,
                allocator,
                transit_network,
                graph,
                &self.pathfind_count,
            ) else {
                continue;
            };
            if best
                .as_ref()
                .is_none_or(|(best_node, _)| border_node < *best_node)
            {
                best = Some((border_node, plan));
            }
        }
        best.map(|(_, plan)| plan)
    }

    fn start_building_origin_plan_on_network(
        &mut self,
        agent_idx: usize,
        plan: BuiltTripPlan,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> bool {
        if agent_idx >= self.agents.len()
            || plan.planned_attach_lane_id >= transit_network.lane_system.lanes.len()
        {
            return false;
        }
        let lane = &transit_network.lane_system.lanes[plan.planned_attach_lane_id];
        if lane.edge_id >= graph.edge_count() || graph.edge(lane.edge_id).deleted {
            return false;
        }
        let lane_pos = BuildingAllocator::sample_pos_on_lane(lane, plan.planned_attach_lane_d);
        let edge = graph.edge(lane.edge_id);
        let origin_node = if lane.is_fwd {
            edge.start_node
        } else {
            edge.end_node
        };

        self.agents.pos_x[agent_idx] = lane_pos.x;
        self.agents.pos_y[agent_idx] = lane_pos.y;
        self.agents.current_building[agent_idx] = usize::MAX;
        self.agents.target_building[agent_idx] = plan.target_building;
        self.agents.planned_target_building[agent_idx] = usize::MAX;
        self.agents.activity[agent_idx] = plan.activity;
        self.agents.planned_activity[agent_idx] = 0;
        self.agents.journey_start_time[agent_idx] = self.sim_time;
        self.agents.transit_mode[agent_idx] = plan.mode;
        self.agents.transit[agent_idx] = TRANSIT_NETWORK;
        self.agents.planned_attach_node[agent_idx] = plan.planned_attach_node;
        self.agents.planned_detach_node[agent_idx] = plan.planned_detach_node;
        self.agents.planned_attach_lane_id[agent_idx] = plan.planned_attach_lane_id as u32;
        self.agents.planned_detach_lane_id[agent_idx] = plan.planned_detach_lane_id as u32;
        self.agents.planned_attach_lane_d[agent_idx] = plan.planned_attach_lane_d;
        self.agents.planned_detach_lane_d[agent_idx] = plan.planned_detach_lane_d;
        self.agents.access_flags[agent_idx] = plan.access_flags;
        self.agents.next_replan_time[agent_idx] = 0.0;
        self.agents.network_replan_failures[agent_idx] = 0;
        // A vehicle waits at the curb for a clear attach slot, as egress does: every occupant
        // of a removed building shares this attach point (`TRAFFIC-11`). Walkers enter at once.
        if plan.mode == MODE_WALK {
            self.agents.enter_lane(
                agent_idx,
                &transit_network.lane_system,
                plan.planned_attach_lane_id,
                plan.planned_attach_lane_d,
                origin_node,
            );
        } else {
            self.agents.hold_for_lane_attach(
                agent_idx,
                &transit_network.lane_system,
                plan.planned_attach_lane_id,
                plan.planned_attach_lane_d,
                origin_node,
            );
        }
        self.agents.lane_change_from_lane_id[agent_idx] = u32::MAX;
        self.agents.lane_change_start_d[agent_idx] = 0.0;
        self.agents.lane_change_length_m[agent_idx] = 0.0;
        self.agents.overtake_blocked_time_s[agent_idx] = 0.0;
        self.agents.overtake_cooldown_s[agent_idx] = 0.0;
        self.agents.speed[agent_idx] = 0.0;
        self.agents.parking_trip[agent_idx].route_replaced(plan.current_path.len());
        self.agents.current_path[agent_idx] = plan.current_path;
        self.agents.walk_lanes[agent_idx].clear();
        self.agents.current_path_index[agent_idx] =
            if self.agents.current_path[agent_idx].len() >= 2 {
                1
            } else {
                0
            };
        if (self.agents.access_flags[agent_idx] & ACCESS_FREIGHT_BORDER_DESTINATION) != 0 {
            self.agents.target_building[agent_idx] = usize::MAX;
            self.agents.planned_detach_lane_id[agent_idx] = u32::MAX;
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn place_agent_at_building_street_handoff(
        &mut self,
        agent_idx: usize,
        source_building: usize,
        target_building: usize,
        activity: u8,
        allocator: &BuildingAllocator,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        if agent_idx >= self.agents.len() {
            return;
        }
        let mut current_node = u32::MAX;
        let mut current_edge = usize::MAX;
        // Without a derived entrance it leaves from where it stands, for the nearest sidewalk
        // (`stand_on_sidewalk`): nobody stays in a building that goes (`TRAFFIC-63`).
        let entrance = allocator.entrances.get(source_building);
        if let Some(entrance) = entrance
            && entrance.edge_idx < graph.edge_count() && !graph.edge(entrance.edge_idx).deleted {
            let edge = graph.edge(entrance.edge_idx);
            current_edge = entrance.edge_idx;
            let start_pos = graph.node(edge.start_node).pos;
            let end_pos = graph.node(edge.end_node).pos;
            let start_d =
                (start_pos.x - entrance.curb_pos.x).hypot(start_pos.z - entrance.curb_pos.y);
            let end_d = (end_pos.x - entrance.curb_pos.x).hypot(end_pos.z - entrance.curb_pos.y);
            current_node = if start_d <= end_d {
                edge.start_node
            } else {
                edge.end_node
            };
        }
        if let Some(entrance) = entrance {
            self.agents.pos_x[agent_idx] = entrance.curb_pos.x;
            self.agents.pos_y[agent_idx] = entrance.curb_pos.y;
        }
        self.agents.current_building[agent_idx] = usize::MAX;
        self.agents.target_building[agent_idx] = target_building;
        self.agents.planned_target_building[agent_idx] = target_building;
        self.agents.activity[agent_idx] = activity;
        self.agents.planned_activity[agent_idx] = activity;
        self.agents.transit_mode[agent_idx] = MODE_WALK;
        self.agents.transit[agent_idx] = TRANSIT_NETWORK;
        self.agents.current_node[agent_idx] = current_node;
        self.agents.current_edge[agent_idx] = current_edge;
        self.agents.current_lane_id[agent_idx] = usize::MAX;
        self.agents.lane_distance[agent_idx] = 0.0;
        self.agents.access_flags[agent_idx] = 0;
        self.agents.next_replan_time[agent_idx] = 0.0;
        self.agents.network_replan_failures[agent_idx] = 0;
        self.clear_access_plan_and_path(agent_idx);
        self.agents.current_node[agent_idx] = current_node;
        self.agents.current_edge[agent_idx] = current_edge;
        if let Some(entrance) = entrance
            && current_node == u32::MAX
        {
            let lane_id = [
                entrance.foot_lane_fwd,
                entrance.foot_lane_bkw,
                entrance.car_lane_fwd,
                entrance.car_lane_bkw,
            ]
            .into_iter()
            .find(|&lane_id| lane_id < transit_network.lane_system.lanes.len());
            if let Some(lane_id) = lane_id {
                let lane = &transit_network.lane_system.lanes[lane_id];
                // A stale entrance may name a lane of a removed road (`SAVE-04`).
                if let Some(edge) = graph.get_edge(lane.edge_id).filter(|edge| !edge.deleted) {
                    self.agents.current_node[agent_idx] = if lane.is_fwd {
                        edge.start_node
                    } else {
                        edge.end_node
                    };
                    self.agents.current_edge[agent_idx] = lane.edge_id;
                }
            }
        }
    }

    // Claims the first vacant home outside `excluded`, the buildings being removed.
    fn claim_available_home_except(
        allocator: &mut BuildingAllocator,
        excluded: &[usize],
    ) -> Option<usize> {
        let residential_slot = baseline_private_zone_slot(ZoneType::Residential)?;
        // A stale index is rebuilt by its first reader, wherever that is (`SIM-02`).
        if allocator.dirty_index {
            allocator.rebuild_zone_index();
        }
        let building_idx = allocator.vacancy_index[residential_slot]
            .iter()
            .copied()
            .find(|&idx| !excluded.contains(&idx) && idx < allocator.buildings.len())?;
        allocator.claim_vacancy(building_idx);
        Some(building_idx)
    }

    fn clear_route_and_lane_state(&mut self, agent_idx: usize) {
        self.clear_access_plan_and_path(agent_idx);
        self.agents.current_node[agent_idx] = u32::MAX;
        self.agents.current_edge[agent_idx] = usize::MAX;
        self.agents.current_lane_id[agent_idx] = usize::MAX;
        self.agents.lane_distance[agent_idx] = 0.0;
        self.agents.lane_change_from_lane_id[agent_idx] = u32::MAX;
        self.agents.lane_change_start_d[agent_idx] = 0.0;
        self.agents.lane_change_length_m[agent_idx] = 0.0;
        self.agents.overtake_blocked_time_s[agent_idx] = 0.0;
        self.agents.overtake_cooldown_s[agent_idx] = 0.0;
        self.agents.speed[agent_idx] = 0.0;
    }

    // Clears the plan of an agent outside the tick where it stands: a walker on the road keeps
    // its lane but leaves the lane buckets with its plan (`TRAFFIC-37`). O(entries on its lanes).
    pub(super) fn clear_plan_in_place(&mut self, agent_idx: usize) {
        let before = self.lane_bucket_entry_lanes(agent_idx);
        self.clear_access_plan_and_path(agent_idx);
        self.update_lane_bucket_membership(agent_idx, before);
    }

    fn clear_access_plan_and_path(&mut self, agent_idx: usize) {
        let pending_attach = self.agents.pending_lane_attach(agent_idx);
        let sidewalk_walk = self.agents.sidewalk_walk(agent_idx);
        self.agents.planned_attach_node[agent_idx] = u32::MAX;
        self.agents.planned_detach_node[agent_idx] = u32::MAX;
        self.agents.planned_attach_lane_id[agent_idx] = u32::MAX;
        self.agents.planned_detach_lane_id[agent_idx] = u32::MAX;
        self.agents.planned_attach_lane_d[agent_idx] = 0.0;
        self.agents.planned_detach_lane_d[agent_idx] = 0.0;
        self.agents.access_flags[agent_idx] = 0;
        self.agents.current_path[agent_idx].clear();
        self.agents.current_path_index[agent_idx] = 0;
        self.agents.network_replan_failures[agent_idx] = 0;
        self.agents
            .keep_pending_lane_attach(agent_idx, pending_attach);
        self.agents.keep_sidewalk_walk(agent_idx, sidewalk_walk);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::buildings::allocator::LandId;
    use crate::assets::AssetManifest;
    use crate::assets::asset::{
        Anchor, AnchorType, BuildingData, MeshPart, PlacementMode, ZoneClass,
    };
    use crate::simulation::buildings::allocator::Building;
    use crate::simulation::economy::agents::MODE_CAR;
    use crate::simulation::economy::definitions::{
        load_runtime_economy_catalog, load_runtime_economy_tuning,
    };
    use crate::simulation::network::graph::Edge;
    use crate::simulation::network::types::EdgeClass;
    use crate::simulation::pathing::cch::CchGraph;
    use godot::prelude::Vector3;

    fn register_residential_test_asset(
        allocator: &mut BuildingAllocator,
        asset_id: &str,
    ) -> String {
        let manifest = AssetManifest {
            asset_id: asset_id.to_owned(),
            display_name: "Test Home".to_owned(),
            asset_set: None,
            tags: vec![],
            thumbnail: None,
            icon: None,
            lods: vec![],
            mesh_parts: vec![MeshPart::single_lod0("main", "lod0.glb")],
            anchors: vec![Anchor {
                anchor_type: AnchorType::Entrance,
                name: "main".to_owned(),
                position: [0.0, 0.0, 0.5],
                forward: [0.0, 0.0, 1.0],
                width_m: None,
                length_m: None,
                vehicle_class: None,
                exit: None,
                route_in: Vec::new(),
                route_out: Vec::new(),
                stand: None,
                street: None,
                steps: Vec::new(),
            }],
            site_surfaces: vec![],
            building: Some(BuildingData {
                window_brightness: 3.0,
                appearance: None,
                flat_size_m2: None,
                placement_mode: PlacementMode::ZonedPrivate,
                zone_type: Some(ZoneClass::Residential),
                density: Some("low".to_owned()),
                lot_width_cells: 1,
                lot_depth_cells: 1,
                frontage_forward: None,
                min_zone_width_cells: None,
                min_zone_depth_cells: None,
                level: 1,
                household_capacity: Some(6),
                worker_capacity: None,
                service_class: None,
                economy_profile: None,
                extractor: None,
                field: None,
                yard_hedge: None,
                yard_planting: Vec::new(),
                private_business: false,
                yard_set: None,
                grave_beds: Vec::new(),
                pile_bed: None,
                pull_over: None,
                corner_side: None,
            }),
            prop: None,
            vehicle: None,
            character: None,
        };
        allocator.registry.register("test", manifest, String::new());
        format!("test:{asset_id}")
    }

    fn create_test_edge(n0: u32, n1: u32) -> Edge {
        Edge {
            sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
            parking: Default::default(),
            start_node: n0,
            end_node: n1,
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
            class: EdgeClass::Standard,
            width: 7.0,
            fwd_lanes: 1,
            bkw_lanes: 1,
            speed_limit: 50.0,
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
            vehicle_frontage_access:
                crate::simulation::network::types::VehicleFrontageAccess::BothSides,
            median: None,
            pocket: None,
            sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
            roundabout: None,
        }
    }

    fn create_test_building(
        edge_idx: usize,
        asset_id: &str,
        center_x: f32,
        frontage_t: f32,
        occupancy: u32,
    ) -> Building {
        Building {
            build_generation: 0,
            center_x,
            center_y: 8.0,
            support_height_m: 0.0,
            width_cells: 1,
            depth_cells: 1,
            zone_profile_runtime_id: 0,
            parcel_id: LandId::NONE,
            applicant_seed: 0,
            zone_type: ZoneType::Residential,
            facing_dir: Vector2::new(0.0, -1.0),
            frontage_t,
            side_offset: 8.0,
            front_gap_m: [0.0; 3],
            is_deserted: false,
            budget_distress: false,
            plot_choice: None,
            edge_idx,
            side: 1,
            cell_x: 0,
            cell_y: 0,
            occupancy,
            worker_count: 0,
            schooled_workers: [0; 2],
            ill_workers: 0,
            enrolled: 0,
            patients: 0,
            service_funding_override: -1.0,
            asset_id: asset_id.to_owned(),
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

    #[test]
    fn forced_rehoming_rebuilds_a_stale_vacancy_index_first() {
        let mut allocator = BuildingAllocator::new();
        let asset_id = register_residential_test_asset(&mut allocator, "stale_home");
        for (x, t) in [(25.0, 0.25), (75.0, 0.75)] {
            allocator
                .buildings
                .push(create_test_building(0, &asset_id, x, t, 0));
        }
        allocator.rebuild_zone_index();
        // A stale list that misses the first home: a reader must not trust it (`SIM-02`).
        allocator.vacancy_index[0] = vec![1];
        allocator.dirty_index = true;
        assert_eq!(
            AgentSystem::claim_available_home_except(&mut allocator, &[]),
            Some(0)
        );
        assert!(!allocator.dirty_index);
    }

    #[test]
    fn evacuating_deleted_home_rehomes_and_makes_inside_agent_visible() {
        let mut graph = RegionGraph::new();
        let n0 = graph.add_node(Vector3::new(0.0, 0.0, 0.0), NodeType::Junction);
        let n1 = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);
        let edge_idx = graph.add_edge(create_test_edge(n0, n1));
        graph.rebuild_adjacency_list();

        let mut transit_network = TransitNetwork::new();
        transit_network.lane_system.rebuild(&mut graph);
        transit_network.cch_graph = CchGraph::build(&graph);

        let mut allocator = BuildingAllocator::new();
        let asset_id = register_residential_test_asset(&mut allocator, "eviction_home");
        allocator
            .buildings
            .push(create_test_building(edge_idx, &asset_id, 25.0, 0.25, 1));
        allocator
            .buildings
            .push(create_test_building(edge_idx, &asset_id, 75.0, 0.75, 0));
        allocator.rebuild_entrance_cache(&graph, &transit_network.lane_system);
        allocator.rebuild_zone_index();

        assert_eq!(
            AgentSystem::claim_available_home_except(&mut allocator, &[0]),
            Some(1),
            "forced relocation must not claim the building being removed"
        );
        allocator.buildings[1].occupancy = 0;
        allocator.rebuild_zone_index();

        let catalog = load_runtime_economy_catalog().expect("built-in economy catalog loads");
        let tuning = load_runtime_economy_tuning().expect("built-in economy tuning loads");
        let mut households = HouseholdSystem::new();
        let household_id = households.admit_immigrant_household(
            &catalog,
            &tuning,
            0,
            1,
            crate::simulation::economy::agents::household_age_composition(0, 0, 1),
        );

        let mut agents = AgentSystem::new();
        let agent_idx = agents.spawn_housed_agent(0, 25.0, 8.0);
        agents.assign_household_id(agent_idx, household_id);
        agents.agents.work_building[agent_idx] = 0;

        agents.evacuate_building_for_removal(
            0,
            &mut households,
            &mut allocator,
            &transit_network,
            &graph,
            1,
        );

        assert_eq!(households.households[household_id].home_building_id, 1);
        assert_eq!(agents.agents.household_id[agent_idx], household_id);
        assert_eq!(agents.agents.home_building[agent_idx], 1);
        assert_eq!(agents.agents.work_building[agent_idx], usize::MAX);
        assert_eq!(agents.agents.current_building[agent_idx], usize::MAX);
        assert_eq!(agents.agents.target_building[agent_idx], 1);
        assert_eq!(agents.agents.transit[agent_idx], TRANSIT_NETWORK);
        assert_eq!(agents.agents.current_edge[agent_idx], edge_idx);
    }

    // `roads` 1 km one-way car roads, each with an origin building at d 50 m whose `trucks`
    // vehicles stand in egress, and their home at d 950 m on the same lane. Evacuating every origin, then ticking, returns each
    // agent's lane state as exact bits (`TRAFFIC-11`).
    fn run_evacuated_egress_queue(
        roads: usize,
        trucks: usize,
        ticks: usize,
        workers: usize,
    ) -> Vec<(usize, u32, u32)> {
        use crate::config::{CAR_BODY_LENGTH_M, IDM_S_MIN};
        use crate::simulation::core::time::TimeSystem;
        rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .build()
            .unwrap()
            .install(|| {
                let mut graph = RegionGraph::new();
                for road in 0..roads {
                    let z = road as f32 * 40.0;
                    let a = graph.add_node(Vector3::new(0.0, 0.0, z), NodeType::Junction);
                    let b = graph.add_node(Vector3::new(1_000.0, 0.0, z), NodeType::Junction);
                    let mut edge = create_test_edge(a, b);
                    edge.geometry = vec![Vector3::new(0.0, 0.0, z), Vector3::new(1_000.0, 0.0, z)];
                    edge.physical_geometry = edge.geometry.clone();
                    edge.physical_length = 1_000.0;
                    edge.speed_limit = 14.0;
                    edge.bkw_lanes = 0;
                    graph.add_edge(edge);
                }
                graph.rebuild_adjacency_list();
                let mut network = TransitNetwork::new();
                network.lane_system.rebuild(&mut graph);
                network.cch_graph = CchGraph::build(&graph);
                let mut allocator = BuildingAllocator::new();
                let asset_id = register_residential_test_asset(&mut allocator, "egress_queue");
                for road in 0..roads {
                    for (x, t) in [(50.0, 0.05), (950.0, 0.95)] {
                        let mut building = create_test_building(road, &asset_id, x, t, 0);
                        building.center_y += road as f32 * 40.0;
                        allocator.buildings.push(building);
                    }
                }
                allocator.rebuild_entrance_cache(&graph, &network.lane_system);
                allocator.rebuild_zone_index();
                // No walk from these doors: the occupants must drive, and only vehicle lanes
                // have gaps.
                for entrance in &mut allocator.entrances {
                    entrance.foot_lane_fwd = usize::MAX;
                    entrance.foot_lane_bkw = usize::MAX;
                }

                let mut agents = AgentSystem::new();
                for road in 0..roads {
                    let (origin, home) = (2 * road, 2 * road + 1);
                    let door = allocator.entrances[origin].door_pos;
                    for _ in 0..trucks {
                        let i = agents.spawn_housed_agent(home, door.x, door.y);
                        agents.agents.has_car[i] = true;
                        agents.agents.transit_mode[i] = MODE_CAR;
                        agents.agents.transit[i] = TRANSIT_ACCESS_EGRESS;
                        agents.agents.current_building[i] = origin;
                        agents.agents.freight_shipment_id[i] = 1_000 + i as u64;
                    }
                }
                let mut households = HouseholdSystem::new();
                for road in 0..roads {
                    agents.evacuate_building_for_removal(
                        2 * road,
                        &mut households,
                        &mut allocator,
                        &network,
                        &graph,
                        1,
                    );
                }
                let clock = TimeSystem::new();
                // Every queued vehicle is a car by its vehicle type (`TRAFFIC-38`).
                let min_gap = CAR_BODY_LENGTH_M + IDM_S_MIN - 1e-3;
                let lanes = network.lane_system.lanes.len();
                let mut on_lane: Vec<Vec<f32>> = vec![Vec::new(); lanes];
                let mut held = 0;
                for tick in 0..=ticks {
                    if tick > 0 {
                        agents.tick(&allocator, &mut network, &mut graph, 0.25, &clock);
                    }
                    on_lane.iter_mut().for_each(Vec::clear);
                    let a = &agents.agents;
                    held = 0;
                    for i in 0..a.len() {
                        if a.current_lane_id[i] < lanes {
                            on_lane[a.current_lane_id[i]].push(a.lane_distance[i]);
                            continue;
                        }
                        // A truck that could not attach waits at its attach point, trip kept.
                        assert_eq!(a.transit[i], TRANSIT_NETWORK, "agent {i} tick {tick}");
                        assert_eq!(a.transit_mode[i], MODE_CAR, "agent {i}");
                        assert!(a.pending_lane_attach(i).is_some(), "agent {i} tick {tick}");
                        assert_eq!(a.speed[i], 0.0);
                        assert_eq!(a.target_building[i], a.home_building[i]);
                        assert_eq!(a.freight_shipment_id[i], 1_000 + i as u64);
                        held += 1;
                    }
                    for (lane, cars) in on_lane.iter_mut().enumerate() {
                        cars.sort_by(f32::total_cmp);
                        for pair in cars.windows(2) {
                            assert!(
                                pair[1] - pair[0] >= min_gap,
                                "tick {tick} lane {lane}: cars stacked at {} and {} ({} on it)",
                                pair[0],
                                pair[1],
                                cars.len()
                            );
                        }
                    }
                    // Evacuation itself steps no car onto a lane.
                    assert!(tick > 0 || held == roads * trucks, "tick 0: {held} held");
                }
                assert!(held > 0 && held < roads * trucks, "{held} still held");
                let a = &agents.agents;
                (0..a.len())
                    .map(|i| {
                        (
                            a.current_lane_id[i],
                            a.lane_distance[i].to_bits(),
                            a.speed[i].to_bits(),
                        )
                    })
                    .collect()
            })
    }

    #[test]
    fn evacuated_egress_queue_waits_for_attach_gaps() {
        // 80 roads x 64 trucks cross the parallel classification chunk, so 1 and 8 workers
        // schedule the held trucks differently; the results must not differ.
        let one = run_evacuated_egress_queue(80, 64, 40, 1);
        let eight = run_evacuated_egress_queue(80, 64, 40, 8);
        assert!(one == eight, "worker count changed the lane state");
    }

    // The door-leg panic of `PARK-02`: with no home left an evacuated resident took the shared
    // border plan, which drives, though its persistent car stays in its bay.
    #[test]
    fn a_displaced_resident_with_a_persistent_car_and_no_home_left_walks() {
        use crate::simulation::core::handles::Handle;
        for (vehicle, mode) in [(Handle::default(), MODE_CAR), (Handle::from_bits(0), MODE_WALK)] {
            let mut graph = RegionGraph::new();
            let a = graph.add_node(Vector3::new(0.0, 0.0, 0.0), NodeType::Junction);
            let b = graph.add_node(Vector3::new(1_000.0, 0.0, 0.0), NodeType::Border);
            let mut edge = create_test_edge(a, b);
            edge.geometry = vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(1_000.0, 0.0, 0.0)];
            edge.physical_geometry = edge.geometry.clone();
            edge.physical_length = 1_000.0;
            edge.bkw_lanes = 0;
            graph.add_edge(edge);
            graph.rebuild_adjacency_list();
            let mut network = TransitNetwork::new();
            network.lane_system.rebuild(&mut graph);
            network.cch_graph = CchGraph::build(&graph);
            let mut allocator = BuildingAllocator::new();
            let asset_id = register_residential_test_asset(&mut allocator, "displaced_car");
            allocator
                .buildings
                .push(create_test_building(0, &asset_id, 500.0, 0.5, 0));
            allocator.rebuild_entrance_cache(&graph, &network.lane_system);
            allocator.rebuild_zone_index();
            let mut agents = AgentSystem::new();
            let resident = agents.spawn_housed_agent(0, 500.0, 0.0);
            agents.agents.transit[resident] = TRANSIT_IN_BUILDING;
            agents.agents.current_building[resident] = 0;
            agents.agents.parking_trip[resident].vehicle = vehicle;

            agents.evacuate_building_for_removal(
                0,
                &mut HouseholdSystem::new(),
                &mut allocator,
                &network,
                &graph,
                1,
            );

            assert_eq!(agents.agents.transit[resident], TRANSIT_NETWORK);
            assert_eq!(agents.agents.transit_mode[resident], mode);
        }
    }

    #[test]
    fn evict_building_clears_schedule_cache_references() {
        let mut sys = AgentSystem::new();
        let agent_idx = sys.spawn_housed_agent(1, 0.0, 0.0);
        sys.agents.work_building[agent_idx] = 2;
        sys.agents.target_building[agent_idx] = 2;
        sys.agents.planned_target_building[agent_idx] = 2;
        sys.agents.cached_commute_minutes[agent_idx] = 18;
        sys.agents.next_commute_refresh_time[agent_idx] = 12.0;
        sys.agents.next_departure_day[agent_idx] = 3;
        sys.agents.next_departure_minute[agent_idx] = 540;
        sys.agents.next_departure_origin_building[agent_idx] = 1;
        sys.agents.next_departure_target_building[agent_idx] = 2;
        sys.agents.next_departure_activity[agent_idx] = 1;
        sys.agents.cached_schedule_work_building[agent_idx] = 2;
        sys.agents.cached_work_profile_index[agent_idx] = 4;

        sys.evict_building(2);

        assert_eq!(sys.agents.work_building[agent_idx], usize::MAX);
        assert_eq!(sys.agents.target_building[agent_idx], 1);
        assert_eq!(sys.agents.planned_target_building[agent_idx], 1);
        assert_eq!(sys.agents.cached_commute_minutes[agent_idx], 0);
        assert_eq!(sys.agents.next_commute_refresh_time[agent_idx], 0.0);
        assert_eq!(sys.agents.next_departure_day[agent_idx], u32::MAX);
        assert_eq!(
            sys.agents.next_departure_origin_building[agent_idx],
            usize::MAX
        );
        assert_eq!(
            sys.agents.next_departure_target_building[agent_idx],
            usize::MAX
        );
        assert_eq!(
            sys.agents.cached_schedule_work_building[agent_idx],
            usize::MAX
        );
        assert_eq!(sys.agents.cached_work_profile_index[agent_idx], u16::MAX);
    }

    #[test]
    fn a_removal_over_its_scanned_agents_equals_the_full_scans() {
        // Agents naming the removed building 2 or the moved last building 5 in different
        // columns, and agents naming neither.
        let build = || {
            let mut sys = AgentSystem::new();
            for (home, work, target) in [
                (1, 2, 2),
                (5, 3, 5),
                (2, 5, 0),
                (4, 3, 1),
                (5, 2, 4),
                (0, 1, 3),
            ] {
                let i = sys.spawn_housed_agent(home, 0.0, 0.0);
                sys.agents.work_building[i] = work;
                sys.agents.target_building[i] = target;
                sys.agents.next_departure_target_building[i] = target;
            }
            sys
        };
        let (mut full, mut among) = (build(), build());
        let candidates = among.agents_referencing_buildings(2, 5);
        assert_eq!(candidates, [0, 1, 2, 4]);
        full.evict_building(2);
        full.remap_building_indices(&HashMap::from([(5, 2)]));
        among.evict_building_among(2, &candidates);
        among.remap_building_among(5, 2, &candidates);
        assert_eq!(format!("{:?}", among.agents), format!("{:?}", full.agents));
    }

    #[test]
    fn assigning_work_clears_schedule_cache_and_stale_work_trip() {
        let mut sys = AgentSystem::new();
        let agent_idx = sys.spawn_housed_agent(1, 0.0, 0.0);
        sys.agents.work_building[agent_idx] = 2;
        sys.agents.target_building[agent_idx] = 2;
        sys.agents.planned_target_building[agent_idx] = 2;
        sys.agents.access_flags[agent_idx] = crate::simulation::economy::agents::ACCESS_PLAN_VALID;
        sys.agents.current_path[agent_idx] = vec![10, 20];
        sys.agents.next_departure_day[agent_idx] = 1;
        sys.agents.next_departure_origin_building[agent_idx] = 1;
        sys.agents.next_departure_target_building[agent_idx] = 2;
        sys.agents.cached_schedule_work_building[agent_idx] = 2;

        sys.assign_work_building(agent_idx, 3, 7);

        assert_eq!(sys.agents.work_building[agent_idx], 3);
        assert_eq!(sys.agents.job_lock_until_day[agent_idx], 7);
        assert_eq!(sys.agents.target_building[agent_idx], usize::MAX);
        assert_eq!(sys.agents.planned_target_building[agent_idx], usize::MAX);
        assert_eq!(sys.agents.access_flags[agent_idx], 0);
        assert!(sys.agents.current_path[agent_idx].is_empty());
        assert_eq!(sys.agents.next_departure_day[agent_idx], u32::MAX);
        assert_eq!(
            sys.agents.cached_schedule_work_building[agent_idx],
            usize::MAX
        );
    }

    #[test]
    fn relocating_home_clears_schedule_cache_and_stale_home_trip() {
        let mut sys = AgentSystem::new();
        let agent_idx = sys.spawn_housed_agent(1, 0.0, 0.0);
        sys.agents.target_building[agent_idx] = 1;
        sys.agents.planned_target_building[agent_idx] = 1;
        sys.agents.access_flags[agent_idx] = crate::simulation::economy::agents::ACCESS_PLAN_VALID;
        sys.agents.current_path[agent_idx] = vec![10, 20];
        sys.agents.next_departure_day[agent_idx] = 1;
        sys.agents.next_departure_origin_building[agent_idx] = 1;
        sys.agents.next_departure_target_building[agent_idx] = 2;
        sys.agents.cached_schedule_work_building[agent_idx] = 2;

        sys.relocate_household_member_home(agent_idx, 1, 4, true);

        assert_eq!(sys.agents.home_building[agent_idx], 4);
        assert_eq!(sys.agents.current_building[agent_idx], 4);
        assert_eq!(sys.agents.target_building[agent_idx], usize::MAX);
        assert_eq!(sys.agents.planned_target_building[agent_idx], usize::MAX);
        assert_eq!(sys.agents.access_flags[agent_idx], 0);
        assert!(sys.agents.current_path[agent_idx].is_empty());
        assert_eq!(sys.agents.next_departure_day[agent_idx], u32::MAX);
        assert_eq!(
            sys.agents.cached_schedule_work_building[agent_idx],
            usize::MAX
        );
    }
}
