// SPDX-License-Identifier: GPL-3.0-or-later

//! A patient's bed at a hospital (`CIV-04`, `docs/economy.md#illness-and-hospitals-civ-04`): at its
//! hourly phase an ill resident idle at home without a bed asks for one and gets it at the
//! hospital with a free bed that is the quickest on foot from its home. It travels there at once by
//! its schedule. The bed is one saved column of the agent (`Agent::care_building`), which only
//! `AgentSystem::set_care` and the hospital's removal change; the illness (`households/illness.rs`)
//! ends it. The hospitals come from the hour's destination front, their free beds from the live
//! buildings.

use super::HouseholdSystem;
use super::destinations::{DestinationFront, hospital_of};
use super::places::has_half_its_staff;
use super::replenishment::ModeBounds;
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::economy::agents::AgentSystem;
use crate::simulation::economy::agents::tick::TripQueryScratch;
use crate::simulation::economy::definitions::RuntimeEconomyCatalog;
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::parking::ParkingSystem;

/// What one slot's requests for a bed read: the hour's destination front, lent until
/// [`HouseholdSystem::close_care`], and the city's free beds.
pub struct CareRound {
    front: DestinationFront,
    bounds: ModeBounds,
    // Free beds at the front's hospitals as the round opened, less those given since.
    free: u32,
}

/// Whether the hospital at `building` has at least half the workers its patients fund, without
/// which nobody heals there; `None` when it is no operating hospital. O(1).
pub fn hospital_has_staff(catalog: &RuntimeEconomyCatalog, building: &Building) -> Option<bool> {
    hospital_of(catalog, building)?;
    has_half_its_staff(catalog, building)
}

impl HouseholdSystem {
    /// Whether resident `agent_idx` asks for a bed: ill, without one and idle at home. A resident
    /// without a home asks for none. O(1), one byte for who is well.
    pub fn wants_bed(&self, agent_idx: usize, agents: &AgentSystem) -> bool {
        agents.ill[agent_idx] > 0
            && agents.care_building[agent_idx] == usize::MAX
            && self.is_idle_at_home(agent_idx, agents)
    }

    /// Opens the round of `slot`'s requests for a bed, unless no destination front has listed a
    /// hospital: a city without one builds no front for it and changes nothing. O(hospitals) once a
    /// slot with a request, and a front built at once if the hour had none.
    pub fn open_care(
        &mut self,
        slot: u64,
        allocator: &mut BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
        parking: &ParkingSystem,
    ) -> Option<CareRound> {
        if !self.destinations.knows_a_hospital() {
            return None;
        }
        let front = self.destination_front(slot, allocator, network, graph, catalog, Some(parking));
        TripQueryScratch::prepare_thread(network, graph);
        let free = (front.hospitals.entries.iter())
            .filter_map(|entry| allocator.building_handles.resolve(entry.building))
            .filter_map(|hospital| free_beds(catalog, allocator, hospital))
            .sum();
        let bounds = ModeBounds {
            speeds: self.destination_topology.max_commute_speeds(network, graph),
            destination_door_offset: front.hospitals.max_door_offset(allocator),
        };
        Some(CareRound { front, bounds, free })
    }

    /// Gives back the front of `round`. O(1).
    pub fn close_care(&mut self, round: CareRound) {
        self.destinations.restore_front(round.front);
    }

    /// Serves the request of ill resident `agent_idx` ([`Self::wants_bed`]): it takes a bed at the
    /// hospital with a free one that is the quickest on foot from its home
    /// ([`Self::quickest_place`]), whichever way it then travels. With no free bed in the city it
    /// asks again the next hour, in O(1).
    #[allow(clippy::too_many_arguments)]
    pub fn seek_bed(
        &self,
        agent_idx: usize,
        round: &mut CareRound,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
    ) {
        if round.free == 0 {
            return;
        }
        let (quickest, _) = self.quickest_place(
            agents.home_building[agent_idx],
            usize::MAX,
            &round.front.hospitals,
            round.bounds,
            |hospital| free_beds(catalog, allocator, hospital),
            agents,
            allocator,
            network,
            graph,
        );
        if let Some(hospital) = quickest {
            agents.set_care(agent_idx, hospital, allocator);
            round.free -= 1;
        }
    }
}

// Free beds at building `hospital`, `None` when it is no operating hospital. O(1).
fn free_beds(
    catalog: &RuntimeEconomyCatalog,
    allocator: &BuildingAllocator,
    hospital: usize,
) -> Option<u32> {
    let building = &allocator.buildings[hospital];
    hospital_of(catalog, building).map(|hospital| hospital.beds.saturating_sub(building.patients))
}
