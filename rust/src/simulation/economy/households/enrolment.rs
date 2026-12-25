// SPDX-License-Identifier: GPL-3.0-or-later

//! A child's place at a school (`ECON-78`, `docs/economy.md#schools-econ-78`): at its own daily
//! phase a child of 7 to 17 without a place asks for one and gets it at the school with a free
//! place that is the quickest on foot from its home. It keeps the place until it is 18, leaves
//! the city or the school goes; after its home changed it asks for a quicker one meanwhile. The
//! schools come from the hour's destination front (`households/destinations.rs`), their free
//! places from the live buildings.

use std::cell::Cell;

use super::HouseholdSystem;
use super::candidate_visits::CandidateVisits;
use super::destinations::{DestinationFront, school_of};
use super::replenishment::{
    ModeBounds, QuickestScanCounts, QuickestSearch, ShoppingRoutes, ShoppingShortlist,
    prepare_walking_access, scan_quickest,
};
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::agents::ages::{ADULT_AGE, SCHOOL_AGE, age_on};
use crate::simulation::economy::agents::tick::TripQueryScratch;
use crate::simulation::economy::agents::{AGE_CHILD, AgentSystem};
use crate::simulation::economy::definitions::RuntimeEconomyCatalog;
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::types::TransitFlags;
use crate::simulation::parking::ParkingSystem;

/// What one slot's requests for a school read: the hour's destination front, lent until
/// [`HouseholdSystem::close_enrolment`], and the city's free places.
pub(crate) struct EnrolmentRound {
    front: DestinationFront,
    bounds: ModeBounds,
    // Free places at the front's schools as the round opened, less those given since.
    free: u32,
}

impl HouseholdSystem {
    /// Whether resident `agent_idx` asks for a school on `day`: a child of 7 to 17 with a home
    /// and without a place, or with one it got at an earlier home. O(1).
    pub(crate) fn wants_school(
        &self,
        agent_idx: usize,
        day: u32,
        agents: &AgentSystem,
        allocator: &BuildingAllocator,
    ) -> bool {
        agents.age_group[agent_idx] == AGE_CHILD
            && (agents.school_building[agent_idx] == usize::MAX || agents.school_asks[agent_idx])
            && agents.home_building[agent_idx] < allocator.buildings.len()
            && age_on(agents.birth_day[agent_idx], day)
                .is_some_and(|age| (SCHOOL_AGE..ADULT_AGE).contains(&age))
    }

    /// Opens the round of `slot`'s requests for a school, unless no destination front has listed
    /// one: a city without a school builds no front for it and changes nothing. O(schools) once
    /// a slot with a request, and a front built at once if the hour had none.
    pub(crate) fn open_enrolment(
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
        let free = (front.schools.entries.iter())
            .filter_map(|entry| allocator.building_handles.resolve(entry.building))
            .filter_map(|school| free_places(catalog, allocator, school))
            .sum();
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
    pub(crate) fn close_enrolment(&mut self, round: EnrolmentRound) {
        self.destinations.restore_front(round.front);
    }

    /// Serves the request of child `agent_idx` ([`Self::wants_school`]): it takes a place at the
    /// school with a free one that is the quickest on foot from its home, ties to the lower
    /// building index, by [`scan_quickest`]; no distance limit. A child that has a place gives it
    /// up only for a quicker one, and goes on asking while a quicker school is full. With no
    /// free place in the city it asks again the next day, in O(1); else O(inspected schools) and
    /// one trip estimate per school inside the scan's bound, allocation-free.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn seek_school(
        &self,
        agent_idx: usize,
        round: &mut EnrolmentRound,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
    ) {
        if round.free == 0 {
            return;
        }
        let home = agents.home_building[agent_idx];
        let own = agents.school_building[agent_idx];
        let has_place = own != usize::MAX;
        let walking = self.job_funding.customers.walking_proofs(network);
        let access =
            walking.map(|walking| prepare_walking_access(home, allocator, network, graph, walking));
        let routes = ShoppingRoutes {
            mobility: None,
            origin_idx: home,
            home_idx: home,
            has_car: false,
            walking,
            origin: access,
            home: access,
            allocator,
            transit_network: network,
            graph,
            pathfind_count: &agents.pathfind_count,
        };
        let has_free =
            |school| free_places(catalog, allocator, school).is_some_and(|free| free > 0);
        let mut quickest = ShoppingShortlist::<1>::default();
        // The present school is the time to beat.
        let own_time = has_place.then(|| routes.seconds(own)).flatten();
        if let Some(time) = own_time {
            quickest.insert(0, own, f32::from(time));
        }
        let quicker_full = Cell::new(false);
        let search = QuickestSearch::new(allocator, home, home, false, round.bounds);
        let schools = &round.front.schools;
        CandidateVisits::with(|visits| {
            visits.begin_query(schools.entries.len());
            let foot = self.destination_topology.foot();
            scan_quickest(
                &schools.foot_buckets,
                foot.building_components(allocator, graph, home, TransitFlags::FOOT),
                &search,
                allocator,
                usize::MAX,
                &mut quickest,
                visits,
                &mut [0; 2],
                &mut QuickestScanCounts::default(),
                |position| {
                    let school = allocator
                        .building_handles
                        .resolve(schools.entries.get(position)?.building)?;
                    // A full school is timed only for a child that may go on asking for it.
                    let free = free_places(catalog, allocator, school)?;
                    (free > 0 || has_place).then_some(school)
                },
                |school| {
                    let time = routes.seconds(school)?;
                    if school != own
                        && !has_free(school)
                        && own_time.is_none_or(|own_time| (time, school) < (own_time, own))
                    {
                        quicker_full.set(true);
                    }
                    Some(time)
                },
                |school| has_free(school) && routes.feasible(school),
            );
        });
        match quickest.first() {
            Some(school) if school != own => {
                agents.set_school(agent_idx, school, allocator);
                round.free -= u32::from(!has_place);
            }
            _ => agents.agents.school_asks[agent_idx] = has_place && quicker_full.get(),
        }
    }
}

// Free places at building `school` for a child, `None` when it is no operating school that gives
// secondary schooling. O(1).
fn free_places(
    catalog: &RuntimeEconomyCatalog,
    allocator: &BuildingAllocator,
    school: usize,
) -> Option<u32> {
    let building = &allocator.buildings[school];
    Some(
        school_of(catalog, building)?
            .places
            .saturating_sub(building.enrolled),
    )
}
