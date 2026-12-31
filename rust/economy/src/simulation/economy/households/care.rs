// SPDX-License-Identifier: GPL-3.0-or-later

//! A patient's bed at a hospital (`CIV-04`, `docs/economy.md#illness-and-hospitals-civ-04`): at its
//! hourly phase an ill resident idle at home without a bed asks for one and gets it at the
//! hospital with a free bed that is the quickest on foot from its home. It travels there at once by
//! its schedule, but for one in three, for whom the hospital's ambulance is called
//! (`economy/hospitals.rs`): that one lies in its bed when the ambulance is back. The bed is one saved column of the agent (`Agent::care_building`), which only
//! `AgentSystem::set_care` and the hospital's removal change; the illness (`households/illness.rs`)
//! ends it. The hospitals come from the hour's destination front, their free beds from the live
//! buildings.

use super::HouseholdSystem;
use super::destinations::{DestinationFront, hospital_of};
use super::places::has_half_its_staff;
use super::replenishment::ModeBounds;
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::core::phases::daily_phase;
use crate::simulation::core::scheduler::day_of_slot;
use crate::simulation::economy::agents::ages::needs_ambulance;
use crate::simulation::economy::agents::tick::TripQueryScratch;
use crate::simulation::economy::agents::{AgentHandle, AgentSystem};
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
pub(super) fn hospital_has_staff(catalog: &RuntimeEconomyCatalog, building: &Building) -> Option<bool> {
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

    /// Calls the ambulance for resident `agent_idx`, at its hourly phase in `slot`, if it has just
    /// got a bed and its illness is one of the `one_in` that need one ([`needs_ambulance`]). O(1),
    /// and for those `Hospitals::call`.
    #[allow(clippy::too_many_arguments)]
    pub fn call_ambulance(
        &mut self,
        agent_idx: usize,
        slot: u64,
        one_in: u32,
        agents: &mut AgentSystem,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        if agents.care_building[agent_idx] == usize::MAX {
            return;
        }
        // The day of its last daily phase, which follows its hourly one in the same slot.
        let phase = daily_phase(agents.agent_handle(agent_idx));
        let lived = day_of_slot(slot.saturating_sub(u64::from(phase) + 1));
        let began = (lived + 1).saturating_sub(u32::from(agents.ill_day(agent_idx)));
        if needs_ambulance(agents.schedule_seed[agent_idx], began, one_in) {
            let day = day_of_slot(slot);
            self.hospitals.call(agent_idx, day, agents, parking, allocator, network, graph);
        }
    }

    /// One check of `ambulance` where a leg of its trip ended (`Hospitals::check`): when it is back
    /// in its bay, the patient it was sent for, idle inside its home, lies in its bed at the
    /// hospital. A patient who is anywhere else keeps its bed and travels there itself.
    pub fn check_ambulance(
        &mut self,
        ambulance: AgentHandle,
        agents: &mut AgentSystem,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        let brought =
            self.hospitals.check(ambulance, agents, parking, allocator, network, graph);
        if let Some(patient) = brought.filter(|&i| self.is_idle_at_home(i, agents)) {
            agents.lie_in_bed(patient);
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
