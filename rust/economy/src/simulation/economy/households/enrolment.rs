// SPDX-License-Identifier: GPL-3.0-or-later

//! A child's place at a school (`ECON-78`, `docs/economy.md#schools-econ-78`): at its own daily
//! phase a child of 7 to 17 without a place asks for one and gets it at the school with a free
//! place that is the quickest on foot from its home. It keeps the place until it is 18, leaves
//! the city or the school goes; after its home changed it asks for a quicker one meanwhile. Each
//! day at a school with half its staff counts, and enough of them give a child of 18 its
//! schooling; it then asks once, the same way, for a university, where it studies until it is
//! 22, in the child group. The schools come from the hour's destination front
//! (`households/destinations.rs`), their free places from the live buildings.

use super::HouseholdSystem;
use super::destinations::{DestinationFront, school_of};
use super::places::has_half_its_staff;
use super::replenishment::ModeBounds;
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::economy::agents::ages::{
    ADULT_AGE, HIGHER_DAYS, SCHOOL_AGE, SECONDARY_DAYS, STUDENT_END_AGE, age_on,
};
use crate::simulation::economy::agents::tick::TripQueryScratch;
use crate::simulation::economy::agents::{AGE_CHILD, AgentSystem};
use crate::simulation::economy::definitions::{
    EDUCATION_TIERS, EducationTier, RuntimeEconomyCatalog,
};
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::parking::ParkingSystem;

/// What one slot's requests for a school read: the hour's destination front, lent until
/// [`HouseholdSystem::close_enrolment`], and the city's free places.
pub struct EnrolmentRound {
    front: DestinationFront,
    bounds: ModeBounds,
    // Free places at the front's schools as the round opened, less those given since, by the
    // schooling the school gives.
    free: [u32; EDUCATION_TIERS],
}

/// Counts resident `agent_idx`'s school day at its daily phase, before its age and its illness are
/// applied: one when its school has at least half the workers its enrolment funds and it is not ill
/// (`CIV-04`), which costs no place. A child who is 18 on `day`
/// with [`SECONDARY_DAYS`] of them leaves school with secondary schooling and asks for a
/// university, this once ([`HouseholdSystem::wants_school`]). O(1).
pub fn attend_school(
    agent_idx: usize,
    day: u32,
    agents: &mut AgentSystem,
    allocator: &mut BuildingAllocator,
    catalog: &RuntimeEconomyCatalog,
) {
    if agents.age_group[agent_idx] != AGE_CHILD {
        return;
    }
    if agents.ill[agent_idx] == 0
        && holds_classes(catalog, allocator, agents.school_building[agent_idx])
    {
        let days = &mut agents.agents.schooling[agent_idx];
        *days = days.saturating_add(1);
    }
    if can_finish_school(agent_idx, agents, 0)
        && age_on(agents.birth_day[agent_idx], day).is_some_and(|age| age >= ADULT_AGE)
    {
        finish_studies(agent_idx, agents, allocator);
        agents.agents.school_asks[agent_idx] = true;
    }
}

/// Whether child `agent_idx` without schooling has the days for secondary schooling, with
/// `more` further ones. O(1).
pub(super) fn can_finish_school(agent_idx: usize, agents: &AgentSystem, more: u8) -> bool {
    agents.education[agent_idx] == EducationTier::None as u8
        && agents.schooling[agent_idx].saturating_add(more) >= SECONDARY_DAYS
}

/// Whether child `agent_idx` of `age` is a student: it has finished school, has a place at a
/// university and is not yet [`STUDENT_END_AGE`]. O(1).
pub(super) fn is_student(agent_idx: usize, age: i32, agents: &AgentSystem) -> bool {
    agents.education[agent_idx] != EducationTier::None as u8
        && agents.school_building[agent_idx] != usize::MAX
        && age < STUDENT_END_AGE
}

/// Ends the studies of `agent_idx` with the schooling its days have earned, and its place. O(1).
pub(super) fn finish_studies(
    agent_idx: usize,
    agents: &mut AgentSystem,
    allocator: &mut BuildingAllocator,
) {
    let days = std::mem::take(&mut agents.agents.schooling[agent_idx]);
    let education = &mut agents.agents.education[agent_idx];
    *education = match EducationTier::from_u8(*education) {
        EducationTier::None if days >= SECONDARY_DAYS => EducationTier::Secondary,
        EducationTier::Secondary if days >= HIGHER_DAYS => EducationTier::Higher,
        same => same,
    } as u8;
    agents.set_school(agent_idx, usize::MAX, allocator);
}

// Whether a day at building `school` counts: an operating school with at least half the workers
// its enrolment funds. O(1).
fn holds_classes(
    catalog: &RuntimeEconomyCatalog,
    allocator: &BuildingAllocator,
    school: usize,
) -> bool {
    (allocator.buildings.get(school))
        .is_some_and(|building| school_has_staff(catalog, building) == Some(true))
}

/// Whether the school at `building` has at least half the workers its enrolment funds, without
/// which a day there does not count; `None` when it is no operating school. O(1).
pub fn school_has_staff(
    catalog: &RuntimeEconomyCatalog,
    building: &Building,
) -> Option<bool> {
    school_of(catalog, building)?;
    has_half_its_staff(catalog, building)
}

impl HouseholdSystem {
    /// Whether resident `agent_idx` asks for a school on `day`, after its school day
    /// ([`attend_school`]): a child of 7 to 17 with a home and without a place, one that has just
    /// finished school, or a pupil or student with a place it got at an earlier home. O(1).
    pub fn wants_school(
        &self,
        agent_idx: usize,
        day: u32,
        agents: &AgentSystem,
        allocator: &BuildingAllocator,
    ) -> bool {
        let has_place = agents.school_building[agent_idx] != usize::MAX;
        let finished = agents.education[agent_idx] != EducationTier::None as u8;
        let end = if finished { STUDENT_END_AGE } else { ADULT_AGE };
        agents.age_group[agent_idx] == AGE_CHILD
            && (agents.school_asks[agent_idx] || !(has_place || finished))
            && agents.home_building[agent_idx] < allocator.buildings.len()
            && age_on(agents.birth_day[agent_idx], day)
                .is_some_and(|age| (SCHOOL_AGE..end).contains(&age))
    }

    /// Opens the round of `slot`'s requests for a school, unless no destination front has listed
    /// one: a city without a school builds no front for it and changes nothing. O(schools) once
    /// a slot with a request, and a front built at once if the hour had none.
    pub fn open_enrolment(
        &mut self,
        slot: u64,
        allocator: &mut BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
        parking: &ParkingSystem,
    ) -> Option<EnrolmentRound> {
        if !self.destinations.knows_a_school() {
            return None;
        }
        let front = self.destination_front(slot, allocator, network, graph, catalog, Some(parking));
        TripQueryScratch::prepare_thread(network, graph);
        let mut free = [0; EDUCATION_TIERS];
        for school in (front.schools.entries.iter())
            .filter_map(|entry| allocator.building_handles.resolve(entry.building))
        {
            for gives in [EducationTier::Secondary, EducationTier::Higher] {
                free[gives as usize] += free_places(catalog, allocator, school, gives).unwrap_or(0);
            }
        }
        let bounds = ModeBounds {
            speeds: self.destination_topology.max_commute_speeds(network, graph),
            destination_door_offset: front.schools.max_door_offset(allocator),
        };
        Some(EnrolmentRound {
            front,
            bounds,
            free,
        })
    }

    /// Gives back the front of `round`. O(1).
    pub fn close_enrolment(&mut self, round: EnrolmentRound) {
        self.destinations.restore_front(round.front);
    }

    /// Serves the request of child `agent_idx` ([`Self::wants_school`]), for a university when it
    /// has finished school: it takes a place at the school with a free one that is the quickest on
    /// foot from its home ([`Self::quickest_place`]). A child that has a place gives it up only for a
    /// quicker one, and goes on asking while a quicker school is full. With no free place in the
    /// city it asks again the next day, in O(1).
    #[allow(clippy::too_many_arguments)]
    pub fn seek_school(
        &self,
        agent_idx: usize,
        round: &mut EnrolmentRound,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
    ) {
        let gives = match EducationTier::from_u8(agents.education[agent_idx]) {
            EducationTier::None => EducationTier::Secondary,
            _ => EducationTier::Higher,
        };
        if round.free[gives as usize] == 0 {
            return;
        }
        let own = agents.school_building[agent_idx];
        let has_place = own != usize::MAX;
        let (quickest, quicker_full) = self.quickest_place(
            agents.home_building[agent_idx],
            own,
            &round.front.schools,
            round.bounds,
            |school| free_places(catalog, allocator, school, gives),
            agents,
            allocator,
            network,
            graph,
        );
        match quickest {
            Some(school) if school != own => {
                agents.set_school(agent_idx, school, allocator);
                round.free[gives as usize] -= u32::from(!has_place);
            }
            _ => agents.agents.school_asks[agent_idx] = has_place && quicker_full,
        }
    }
}

// Free places at building `school`, `None` when it is no operating school that gives `gives`. O(1).
fn free_places(
    catalog: &RuntimeEconomyCatalog,
    allocator: &BuildingAllocator,
    school: usize,
    gives: EducationTier,
) -> Option<u32> {
    let building = &allocator.buildings[school];
    school_of(catalog, building)
        .filter(|school| school.gives == gives)
        .map(|school| school.places.saturating_sub(building.enrolled))
}
