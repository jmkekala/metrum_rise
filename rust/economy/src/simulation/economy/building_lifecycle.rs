// SPDX-License-Identifier: GPL-3.0-or-later

//! Building removal, admission and level changes across the live stores (agents, households,
//! freight): the allocator in `sim` holds the buildings alone, so these steps extend it here.

use crate::simulation::buildings::allocator::{BuildingAllocator, BuildingSiteEnvironment};
use crate::simulation::economy::agents::AgentSystem;
use crate::simulation::economy::definitions::{RuntimeEconomyCatalog, load_runtime_economy_tuning};
use crate::simulation::economy::demand::{
    DemandBuildingActionPlan, DemandLevelChangeAction, DemandLevelChangeGuard,
};
use crate::simulation::economy::households::HouseholdSystem;
use crate::simulation::economy::logistics::ShipmentSystem;
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::zoning::ZoningProfileRegistry;

#[cfg(test)]
mod tests;

/// The allocator's operations that also change the live stores.
pub trait BuildingLifecycle {
    /// Maintains building legality and derived caches after daily updates or immediate edits.
    ///
    /// Pass one elapsed day for daily settlement, or zero for an edit that does not advance time.
    /// Newly detected incompatible zoning starts its full grace period in either case.
    #[allow(clippy::too_many_arguments)]
    fn maintain(
        &mut self,
        elapsed_days: u8,
        zone_cell_m: f32,
        profiles: &ZoningProfileRegistry,
        agents: &mut crate::simulation::economy::agents::AgentSystem,
        households: &mut crate::simulation::economy::households::HouseholdSystem,
        logistics: &mut crate::simulation::economy::logistics::ShipmentSystem,
        treasury_balance: &mut f64,
        network: &mut crate::simulation::network::TransitNetwork,
        graph: &mut RegionGraph,
        day: u32,
    );

    /// Tries a bounded deterministic applicant batch, claiming income before reserving homes.
    fn execute_demand_household_admission_with_income(
        &mut self,
        households_to_admit_today: u32,
        next_household_id: usize,
        agents: &mut crate::simulation::economy::agents::AgentSystem,
        transit_network: &crate::simulation::network::TransitNetwork,
        graph: &RegionGraph,
        claim_income: impl FnMut(
            crate::simulation::economy::agents::HouseholdAgeComposition,
            u16,
            u8,
        ) -> bool,
    ) -> u32;

    /// Swap-removes building `i`, whose compatibility expired ([`BuildingAllocator::compatibility_expired`]),
    /// with every reference repair of a removal: whoever is inside leaves by the street handoff
    /// first, as from a bulldozed building (`TRAFFIC-63`). The caller bumps the building revision
    /// and repairs the derived caches once. O(1) plus the removal's parallel O(A + H) remaps, the
    /// evacuees' trips and, when it was a home, one zone index rebuild, O(B).
    #[allow(clippy::too_many_arguments)]
    fn remove_incompatible_building(
        &mut self,
        i: usize,
        agents: &mut AgentSystem,
        households: &mut HouseholdSystem,
        logistics: &mut ShipmentSystem,
        treasury_balance: &mut f64,
        graph: &RegionGraph,
        network: &TransitNetwork,
        day: u32,
    );

    /// Removes building `building_idx` for planned clearance (`SIM-02-J`) when it may still be
    /// cleared ([`BuildingAllocator::can_demand_despawn`]): its remaining occupants leave through the street
    /// handoff first, then the removal repairs every reference. Returns whether it was removed;
    /// the caller repairs the derived caches once. O(1) plus the removal's parallel remaps.
    #[allow(clippy::too_many_arguments)]
    fn remove_cleared_building(
        &mut self,
        building_idx: usize,
        agents: &mut AgentSystem,
        households: &mut HouseholdSystem,
        logistics: &mut ShipmentSystem,
        treasury_balance: &mut f64,
        graph: &RegionGraph,
        network: &TransitNetwork,
        day: u32,
    ) -> bool;

    /// Removes one building a road stroke takes (`ZONE-09`) through the lifecycle hooks of
    /// [`Self::remove_building_for_bulldoze`], with `candidates` from
    /// [`AgentSystem::agents_referencing_any_building`] and `households_among` from
    /// [`HouseholdSystem::households_referencing_any_building`] over the batch, each taken after
    /// any change that renumbered its store, so eviction, invalidation and the remaps visit
    /// those alone. The caller evacuated the building first. O(candidates) plus the removal's
    /// other remaps.
    #[allow(clippy::too_many_arguments)]
    fn remove_building_for_road(
        &mut self,
        building_idx: usize,
        agents: &mut AgentSystem,
        households: &mut HouseholdSystem,
        logistics: &mut ShipmentSystem,
        treasury_balance: &mut f64,
        candidates: &[usize],
        households_among: &[usize],
        day: u32,
    ) -> bool;

    /// Removes one building through the normal lifecycle hooks used by demand redevelopment;
    /// a built parcel's land is released. `_zoning` no longer acts (`PARCEL-12` round Z2a2);
    /// callers outside this module still pass it.
    fn remove_building_for_bulldoze(
        &mut self,
        building_idx: usize,
        agents: &mut AgentSystem,
        households: &mut HouseholdSystem,
        logistics: &mut ShipmentSystem,
        treasury_balance: &mut f64,
        day: u32,
    ) -> bool;

    /// Counts every school's pupils (`ECON-78`), every hospital's patients and every workplace's ill
    /// workers (`CIV-04`) from the agents, as a load and an undo do, whose agent rows come back as
    /// they were. O(agents).
    fn count_pupils_and_ill(&mut self, agents: &AgentSystem);
}

impl BuildingLifecycle for BuildingAllocator {
    #[allow(clippy::too_many_arguments)]
    fn maintain(
        &mut self,
        elapsed_days: u8,
        zone_cell_m: f32,
        profiles: &ZoningProfileRegistry,
        agents: &mut crate::simulation::economy::agents::AgentSystem,
        households: &mut crate::simulation::economy::households::HouseholdSystem,
        logistics: &mut crate::simulation::economy::logistics::ShipmentSystem,
        treasury_balance: &mut f64,
        network: &mut crate::simulation::network::TransitNetwork,
        graph: &mut RegionGraph,
        day: u32,
    ) {
        // 1. Stale building cleanup.
        self.cleanup_stale_buildings(
            elapsed_days,
            profiles,
            agents,
            households,
            logistics,
            treasury_balance,
            graph,
            network,
            day,
        );

        self.repair_derived_caches(zone_cell_m, network, graph);
        self.dirty = false;
    }

    fn execute_demand_household_admission_with_income(
        &mut self,
        households_to_admit_today: u32,
        next_household_id: usize,
        agents: &mut crate::simulation::economy::agents::AgentSystem,
        transit_network: &crate::simulation::network::TransitNetwork,
        graph: &RegionGraph,
        claim_income: impl FnMut(
            crate::simulation::economy::agents::HouseholdAgeComposition,
            u16,
            u8,
        ) -> bool,
    ) -> u32 {
        self.admit_households_from_demand(
            households_to_admit_today as usize,
            next_household_id,
            load_runtime_economy_tuning()
                .unwrap_or_else(|err| panic!("could not load built-in economy tuning: {err}"))
                .education
                .arrivals,
            transit_network,
            graph,
            claim_income,
            |home, size, composition, border_node| {
                let border_pos = graph.node(border_node).pos;
                agents.spawn_household_arrival_carrier(
                    home,
                    size,
                    composition,
                    border_node,
                    border_pos.x,
                    border_pos.z,
                );
            },
        ) as u32
    }

    #[allow(clippy::too_many_arguments)]
    fn remove_incompatible_building(
        &mut self,
        i: usize,
        agents: &mut AgentSystem,
        households: &mut HouseholdSystem,
        logistics: &mut ShipmentSystem,
        treasury_balance: &mut f64,
        graph: &RegionGraph,
        network: &TransitNetwork,
        day: u32,
    ) {
        if i >= self.buildings.len() {
            return;
        }
        // Before the agents are listed: an ambulance taken off the road renumbers them.
        households.hospitals.give_up_building(i, self.building_handles.handle(i), agents, self);
        let referencing = agents.agents_referencing_buildings(i, i);
        agents.evacuate_building_among(i, &referencing, households, self, network, graph, day);
        let Some(started) = self.begin_removal(i) else {
            return;
        };

        agents.evict_building_unhousing_arrivals(i, &referencing, households, self, day);
        households.graveyards.give_up_building(i, self.building_handles.handle(i), agents);
        households.invalidate_building(i, self);
        logistics.invalidate_building(i, self, agents, treasury_balance);
        let city_owned = self.is_city_service_building(&self.buildings[i]);
        households.close_building_electricity(&mut self.buildings[i], city_owned, treasury_balance);
        let last_idx = self.buildings.len() - 1;
        if i < last_idx {
            let mut mapping = std::collections::HashMap::new();
            mapping.insert(last_idx, i);
            agents.remap_building_indices(&mapping);
            households.remap_building_indices(&mapping);
            // Land of the parcel system has no claim to remap: its building is found by
            // handle (`parcel_buildings`).
            logistics.remap_building_indices(&mapping);
        }

        self.finish_cleanup_removal(i, started);
    }

    #[allow(clippy::too_many_arguments)]
    fn remove_cleared_building(
        &mut self,
        building_idx: usize,
        agents: &mut AgentSystem,
        households: &mut HouseholdSystem,
        logistics: &mut ShipmentSystem,
        treasury_balance: &mut f64,
        graph: &RegionGraph,
        network: &TransitNetwork,
        day: u32,
    ) -> bool {
        if !self.can_demand_despawn(building_idx) {
            return false;
        }
        self.remove_evacuated_building(
            building_idx,
            agents,
            households,
            logistics,
            treasury_balance,
            graph,
            network,
            day,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn remove_building_for_road(
        &mut self,
        building_idx: usize,
        agents: &mut AgentSystem,
        households: &mut HouseholdSystem,
        logistics: &mut ShipmentSystem,
        treasury_balance: &mut f64,
        candidates: &[usize],
        households_among: &[usize],
        day: u32,
    ) -> bool {
        self.remove_building_at_index(
            building_idx,
            agents,
            households,
            logistics,
            treasury_balance,
            Some(candidates),
            Some(households_among),
            day,
        )
    }

    fn remove_building_for_bulldoze(
        &mut self,
        building_idx: usize,
        agents: &mut AgentSystem,
        households: &mut HouseholdSystem,
        logistics: &mut ShipmentSystem,
        treasury_balance: &mut f64,
        day: u32,
    ) -> bool {
        self.remove_building_at_index(
            building_idx,
            agents,
            households,
            logistics,
            treasury_balance,
            None,
            None,
            day,
        )
    }

    fn count_pupils_and_ill(&mut self, agents: &AgentSystem) {
        for building in &mut self.buildings {
            (building.enrolled, building.patients, building.ill_workers) = (0, 0, 0);
        }
        for i in 0..agents.len() {
            if let Some(school) = self.buildings.get_mut(agents.school_building[i]) {
                school.enrolled += 1;
            }
            if agents.ill[i] == 0 {
                continue;
            }
            if let Some(hospital) = self.buildings.get_mut(agents.care_building[i]) {
                hospital.patients += 1;
            }
            if let Some(work) = self.buildings.get_mut(agents.work_building[i]) {
                work.ill_workers += 1;
            }
        }
    }
}

/// Steps of [`BuildingLifecycle`] and of the hourly demand pass.
pub(crate) trait BuildingLifecycleSteps {
    #[cfg(test)]
    fn execute_demand_household_admission(
        &mut self,
        households_to_admit_today: u32,
        agents: &mut crate::simulation::economy::agents::AgentSystem,
        transit_network: &crate::simulation::network::TransitNetwork,
        graph: &RegionGraph,
    ) -> u32;

    /// Removes invalid attachments and advances incompatible-zoning grace by actual elapsed days.
    #[allow(clippy::too_many_arguments)]
    fn cleanup_stale_buildings(
        &mut self,
        elapsed_days: u8,
        profiles: &ZoningProfileRegistry,
        agents: &mut AgentSystem,
        households: &mut HouseholdSystem,
        logistics: &mut ShipmentSystem,
        treasury_balance: &mut f64,
        graph: &RegionGraph,
        network: &TransitNetwork,
        day: u32,
    );

    /// Checks building `i`'s attachment and zoning compatibility, advancing an incompatible
    /// building's grace by `elapsed_days`, and swap-removes it when its attachment is gone or
    /// its grace has run out. Editing paths call it through [`Self::maintain`]; the caller then
    /// bumps the building revision and rebuilds the entrance cache once. Returns whether the
    /// building was removed. O(1), plus the removal's reference repairs.
    #[allow(clippy::too_many_arguments)]
    fn expire_incompatible_building(
        &mut self,
        i: usize,
        elapsed_days: u8,
        profiles: &ZoningProfileRegistry,
        agents: &mut AgentSystem,
        households: &mut HouseholdSystem,
        logistics: &mut ShipmentSystem,
        treasury_balance: &mut f64,
        graph: &RegionGraph,
        network: &TransitNetwork,
        day: u32,
    ) -> bool;

    /// Proves the hour plan's level changes without applying them (`SIM-02-J`): every zone's
    /// downgrades and upgrades in plan order, each resolved to its building, proved by
    /// `level_changes` and checked to fit now. A proved change keeps its claims in the open
    /// epoch, so the changes after it see them, and joins `proved` with its building for the
    /// level-change queue, which applies it later. The guard closes after the last change.
    /// O(changes × proof).
    #[allow(clippy::too_many_arguments)]
    fn prove_demand_level_changes<'a>(
        &mut self,
        plan: &'a DemandBuildingActionPlan,
        zone_cell_m: f32,
        profiles: &ZoningProfileRegistry,
        households: &mut HouseholdSystem,
        logistics: &mut ShipmentSystem,
        treasury_balance: f64,
        graph: &RegionGraph,
        network: &TransitNetwork,
        terrain: &TerrainSystem,
        catalog: &RuntimeEconomyCatalog,
        parcels: Option<&crate::simulation::parcels::book::ParcelBook>,
        level_changes: &mut impl DemandLevelChangeGuard,
        proved: &mut Vec<(usize, &'a DemandLevelChangeAction)>,
    );

    #[allow(clippy::too_many_arguments)]
    fn remove_evacuated_building(
        &mut self,
        building_idx: usize,
        agents: &mut AgentSystem,
        households: &mut HouseholdSystem,
        logistics: &mut ShipmentSystem,
        treasury_balance: &mut f64,
        graph: &RegionGraph,
        network: &TransitNetwork,
        day: u32,
    ) -> bool;

    #[allow(clippy::too_many_arguments)]
    fn remove_building_at_index(
        &mut self,
        building_idx: usize,
        agents: &mut AgentSystem,
        households: &mut HouseholdSystem,
        logistics: &mut ShipmentSystem,
        treasury_balance: &mut f64,
        candidates: Option<&[usize]>,
        households_among: Option<&[usize]>,
        day: u32,
    ) -> bool;
}

impl BuildingLifecycleSteps for BuildingAllocator {
    #[cfg(test)]
    fn execute_demand_household_admission(
        &mut self,
        households_to_admit_today: u32,
        agents: &mut crate::simulation::economy::agents::AgentSystem,
        transit_network: &crate::simulation::network::TransitNetwork,
        graph: &RegionGraph,
    ) -> u32 {
        self.execute_demand_household_admission_with_income(
            households_to_admit_today,
            0,
            agents,
            transit_network,
            graph,
            |_, _, _| true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn cleanup_stale_buildings(
        &mut self,
        elapsed_days: u8,
        profiles: &ZoningProfileRegistry,
        agents: &mut AgentSystem,
        households: &mut HouseholdSystem,
        logistics: &mut ShipmentSystem,
        treasury_balance: &mut f64,
        graph: &RegionGraph,
        network: &TransitNetwork,
        day: u32,
    ) {
        let mut removed_any = false;
        let mut i = 0;
        while i < self.buildings.len() {
            if self.expire_incompatible_building(
                i,
                elapsed_days,
                profiles,
                agents,
                households,
                logistics,
                treasury_balance,
                graph,
                network,
                day,
            ) {
                removed_any = true;
            } else {
                i += 1;
            }
        }
        if removed_any {
            self.bump_building_ref_revision();
            self.rebuild_entrance_cache(graph, &network.lane_system);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn expire_incompatible_building(
        &mut self,
        i: usize,
        elapsed_days: u8,
        profiles: &ZoningProfileRegistry,
        agents: &mut AgentSystem,
        households: &mut HouseholdSystem,
        logistics: &mut ShipmentSystem,
        treasury_balance: &mut f64,
        graph: &RegionGraph,
        network: &TransitNetwork,
        day: u32,
    ) -> bool {
        // Editing paths hold no book: a building on a built parcel keeps its grace state there,
        // and its building's daily phase reads the paint under it.
        if !self.compatibility_expired(i, elapsed_days, profiles, graph, None) {
            return false;
        }
        // Editing paths' maintenance (the no-build and zoning-off road edits) take the land
        // themselves.
        self.remove_incompatible_building(
            i,
            agents,
            households,
            logistics,
            treasury_balance,
            graph,
            network,
            day,
        );
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn prove_demand_level_changes<'a>(
        &mut self,
        plan: &'a DemandBuildingActionPlan,
        zone_cell_m: f32,
        profiles: &ZoningProfileRegistry,
        households: &mut HouseholdSystem,
        logistics: &mut ShipmentSystem,
        treasury_balance: f64,
        graph: &RegionGraph,
        network: &TransitNetwork,
        terrain: &TerrainSystem,
        catalog: &RuntimeEconomyCatalog,
        parcels: Option<&crate::simulation::parcels::book::ParcelBook>,
        level_changes: &mut impl DemandLevelChangeGuard,
        proved: &mut Vec<(usize, &'a DemandLevelChangeAction)>,
    ) {
        let uses = [&plan.residential, &plan.commercial, &plan.industrial];
        if uses
            .iter()
            .any(|use_plan| !use_plan.downgrades.is_empty() || !use_plan.upgrades.is_empty())
            && self.entrances_dirty
        {
            self.rebuild_entrance_cache(graph, &network.lane_system);
        }
        for use_plan in uses {
            for action in use_plan.downgrades.iter().chain(&use_plan.upgrades) {
                let Some(building_idx) =
                    self.resolve_demand_building_action(&action.building)
                else {
                    continue;
                };
                let Some(permit) = level_changes.prepare(
                    building_idx,
                    action,
                    self,
                    households,
                    logistics,
                    profiles,
                    treasury_balance,
                ) else {
                    continue;
                };
                let fits = self.level_change_fits(
                    building_idx,
                    &action.target_asset_id,
                    catalog,
                    zone_cell_m,
                    graph,
                    BuildingSiteEnvironment {
                        road_surface: &network.roadbed,
                        terrain,
                        parcels,
                    },
                );
                level_changes.finish(permit, fits, self);
                if fits {
                    proved.push((building_idx, action));
                }
            }
        }
        level_changes.close(households, self);
    }

    // Removes building `building_idx` after evacuating its remaining occupants through the
    // street handoff (employment slots can be empty while former employees remain inside, so
    // a physical route home is kept before deletion invalidates the entrance). One parallel
    // scan finds the agents naming it or the last building, which its swap-remove moves into
    // its index; the evacuation, eviction and agent remap visit those alone (`SIM-02-K`).
    // Returns whether it was removed. O(A/p) plus the removal's other remaps.
    #[allow(clippy::too_many_arguments)]
    fn remove_evacuated_building(
        &mut self,
        building_idx: usize,
        agents: &mut AgentSystem,
        households: &mut HouseholdSystem,
        logistics: &mut ShipmentSystem,
        treasury_balance: &mut f64,
        graph: &RegionGraph,
        network: &TransitNetwork,
        day: u32,
    ) -> bool {
        if building_idx >= self.buildings.len() {
            return false;
        }
        // Before the agents are listed: an ambulance taken off the road renumbers them.
        let handle = self.building_handles.handle(building_idx);
        households.hospitals.give_up_building(building_idx, handle, agents, self);
        let candidates =
            agents.agents_referencing_buildings(building_idx, self.buildings.len() - 1);
        agents.evacuate_building_among(building_idx, &candidates, households, self, network, graph, day);
        self.remove_building_at_index(
            building_idx,
            agents,
            households,
            logistics,
            treasury_balance,
            Some(&candidates),
            None,
            day,
        )
    }

    // Removes building `building_idx` and repairs every reference to it and to the last
    // building, which the swap-remove moves into its index. `candidates`, when given, are the
    // agents `AgentSystem::agents_referencing_buildings` found naming either before anything
    // else changed agents' references; eviction and the agent remap then visit them alone,
    // unless a cancelled shipment or fetch removed a carrier meanwhile (the remap then scans every
    // agent). The households are then `households_among`, found as the agents were, or found
    // here by `HouseholdSystem::households_referencing_buildings`. Its land goes too.
    #[allow(clippy::too_many_arguments)]
    fn remove_building_at_index(
        &mut self,
        building_idx: usize,
        agents: &mut AgentSystem,
        households: &mut HouseholdSystem,
        logistics: &mut ShipmentSystem,
        treasury_balance: &mut f64,
        candidates: Option<&[usize]>,
        households_among: Option<&[usize]>,
        day: u32,
    ) -> bool {
        let Some(started) = self.begin_removal(building_idx) else {
            return false;
        };

        let last_idx = self.buildings.len().saturating_sub(1);
        // The households naming either building, found as the agents were: the invalidation
        // and the remap below change no other household.
        let scanned;
        let household_candidates = match (candidates, households_among) {
            (Some(_), Some(among)) => Some(among),
            (Some(_), None) => {
                scanned = households.households_referencing_buildings(building_idx, last_idx);
                Some(scanned.as_slice())
            }
            (None, _) => None,
        };
        let scanned_agents;
        let agent_candidates = match candidates {
            Some(candidates) => candidates,
            None => {
                scanned_agents = agents.agents_referencing_buildings(building_idx, building_idx);
                scanned_agents.as_slice()
            }
        };
        agents.evict_building_unhousing_arrivals(building_idx, agent_candidates, households, self, day);
        let agent_count = agents.agents.len();
        let handle = self.building_handles.handle(building_idx);
        households.graveyards.give_up_building(building_idx, handle, agents);
        match household_candidates {
            Some(candidates) => {
                households.invalidate_building_among(building_idx, candidates, self)
            }
            None => households.invalidate_building(building_idx, self),
        }
        logistics.invalidate_building(building_idx, self, agents, treasury_balance);
        let city_owned = self.is_city_service_building(&self.buildings[building_idx]);
        households.close_building_electricity(
            &mut self.buildings[building_idx],
            city_owned,
            treasury_balance,
        );
        if building_idx < last_idx {
            let mut mapping = std::collections::HashMap::new();
            mapping.insert(last_idx, building_idx);
            match candidates {
                // A removed carrier renumbered agents; the candidates no longer name them.
                Some(candidates) if agents.agents.len() == agent_count => {
                    agents.remap_building_among(last_idx, building_idx, candidates)
                }
                _ => agents.remap_building_indices(&mapping),
            }
            match household_candidates {
                Some(candidates) => {
                    households.remap_building_among(last_idx, building_idx, candidates)
                }
                None => households.remap_building_indices(&mapping),
            }
            // Land of the parcel system has no claim to remap: its building is found by
            // handle (`parcel_buildings`).
            logistics.remap_building_indices(&mapping);
        }

        self.finish_removal(building_idx, started);
        true
    }
}
