// SPDX-License-Identifier: GPL-3.0-or-later

//! Economic permits around allocator-owned physical level changes.

use crate::simulation::zoning::ZoningProfileRegistry;
use super::super::supply::ProjectSupply;
use super::super::types::DemandUse;
use super::super::workforce::added_crew;
use super::*;
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::building_lifecycle::BuildingLifecycleSteps as _;
use crate::simulation::economy::demand::{DemandBuildingActionPlan, DemandLevelChangeAction};
use crate::simulation::economy::definitions::TierCounts;
use crate::simulation::economy::households::output_area_scale_for_building;
use crate::simulation::terrain::TerrainSystem;
use std::sync::Arc;

/// Transaction boundary used by physical execution without transferring allocator ownership.
pub(crate) trait DemandLevelChangeGuard {
    /// A provisional economic proof retained until the allocator reports placement success.
    type Permit;
    /// Checks one resolved incumbent before any live building mutation.
    #[allow(clippy::too_many_arguments)]
    fn prepare(
        &mut self,
        owner: usize,
        action: &DemandLevelChangeAction,
        allocator: &BuildingAllocator,
        households: &HouseholdSystem,
        logistics: &mut ShipmentSystem,
        profiles: &ZoningProfileRegistry,
        treasury: f64,
    ) -> Option<Self::Permit>;
    /// Commits a placed operation or restores the entire rejected proposal.
    fn finish(&mut self, permit: Self::Permit, applied: bool, allocator: &BuildingAllocator);
    /// Ends the proofs after the last level change, before any despawn removes a building.
    fn close(&mut self, households: &mut HouseholdSystem, allocator: &BuildingAllocator);
}

// Mechanical allocator fixtures and populated benchmark setup deliberately test placement
// independently of market admission. Gameplay uses the demand-owned guard below.
impl DemandLevelChangeGuard for () {
    type Permit = ();
    fn prepare(
        &mut self,
        _: usize,
        _: &DemandLevelChangeAction,
        _: &BuildingAllocator,
        _: &HouseholdSystem,
        _: &mut ShipmentSystem,
        _: &ZoningProfileRegistry,
        _: f64,
    ) -> Option<()> {
        Some(())
    }
    fn finish(&mut self, _: (), _: bool, _: &BuildingAllocator) {}
    fn close(&mut self, _: &mut HouseholdSystem, _: &BuildingAllocator) {}
}

struct LevelChangeGuard<'a> {
    demand: &'a mut DemandSystem,
    graph: &'a RegionGraph,
    network: &'a TransitNetwork,
    policy: &'a CityFiscalPolicy,
    // The parcel book, adopted, as the epoch's permits read it: a building on a generated plot
    // has the target's door at the target's pose in its saved rectangle (`docs/parcels.md`
    // 21.12), and the doors kept for free land follow the book's revision.
    parcels: Option<&'a crate::simulation::parcels::book::ParcelBook>,
    minute: u16,
}

enum LevelChangePermit {
    Unchecked,
    Business {
        workers: TierCounts,
        previous: u16,
        area: f32,
        target: u16,
    },
}

impl DemandLevelChangeGuard for LevelChangeGuard<'_> {
    type Permit = LevelChangePermit;

    fn prepare(
        &mut self,
        owner: usize,
        action: &DemandLevelChangeAction,
        allocator: &BuildingAllocator,
        households: &HouseholdSystem,
        logistics: &mut ShipmentSystem,
        profiles: &ZoningProfileRegistry,
        _: f64,
    ) -> Option<LevelChangePermit> {
        let building = &allocator.buildings[owner];
        if building.zone_type == ZoneType::Residential || self.demand.cheat_max_demands_enabled {
            return Some(LevelChangePermit::Unchecked);
        }
        // Business level changes are proved in the planning slot's epoch only.
        if !self.demand.construction_execution.open {
            return None;
        }
        let catalog = &self.demand.runtime_catalog;
        let tuning = &self.demand.runtime_tuning;
        let previous = catalog.profile_by_runtime_id(building.economy_profile_runtime_id)?;
        let target = candidate_economy_profile(allocator, catalog, &action.target_asset_id)?;
        let level = allocator
            .registry
            .get(&action.target_asset_id)?
            .manifest
            .building
            .as_ref()?
            .level;
        let execution = &mut self.demand.construction_execution;
        let area = output_area_scale_for_building(building, previous);
        let market = execution
            .market
            .as_ref()
            .unwrap()
            .replacement_market(previous, area);
        let reserved = execution.reservations.operations[owner]
            .map_or(building.worker_count, |operation| {
                operation.plan.workers.max(building.worker_count)
            });
        let paid_cargo = if previous.runtime_id == target.runtime_id {
            households.job_funding.paid_cargo_capital(owner)
        } else {
            0.0
        };
        logistics.prepare_site_carrier_quotes(
            allocator,
            self.network,
            self.graph,
            &execution.borders,
        );
        let mut supply = SiteSupply::new(
            &mut execution.book,
            &mut execution.reservations,
            allocator,
            profiles,
            self.parcels,
            self.network,
            self.graph,
            logistics,
            tuning,
            &execution.borders,
            catalog,
            self.minute,
            self.policy.household_vat_rate,
        );
        let carrier = supply.begin_replacement(owner, building.parcel_id, &action.target_asset_id);
        let prices = supply.prices(catalog, building.zone_type, level, self.policy, carrier);
        if !super::super::spawn_need::replacement_market_covers_operation(
            target,
            catalog,
            market,
            prices,
            tuning.owa_export_price_multiplier,
            building,
            paid_cargo,
            &mut supply,
        ) {
            supply.reject();
            return None;
        }
        let workers = added_crew(
            previous,
            reserved,
            target,
            supply.supported_workers(market.candidate_workers(target)),
        );
        if !execution.workforce.can_claim_ready(workers) {
            supply.reject();
            return None;
        }
        Some(LevelChangePermit::Business {
            workers,
            previous: previous.runtime_id,
            area,
            target: target.runtime_id,
        })
    }

    fn finish(&mut self, permit: LevelChangePermit, applied: bool, allocator: &BuildingAllocator) {
        let execution = &mut self.demand.construction_execution;
        let LevelChangePermit::Business {
            workers,
            previous,
            area,
            target,
        } = permit
        else {
            return;
        };
        if !applied {
            execution
                .reservations
                .reject(&mut execution.book, allocator, self.graph);
            return;
        }
        execution.changed = true;
        execution.reservations.accept(&mut execution.book);
        let claimed = execution.workforce.claim_ready(workers);
        debug_assert!(claimed, "placement does not consume the checked workforce");
        let catalog = &self.demand.runtime_catalog;
        execution.market.as_mut().unwrap().reserve_replacement(
            catalog.profile_by_runtime_id(previous).unwrap(),
            area,
            catalog.profile_by_runtime_id(target).unwrap(),
        );
    }

    fn close(&mut self, households: &mut HouseholdSystem, allocator: &BuildingAllocator) {
        self.demand
            .close_construction_epoch(households, allocator, self.graph);
    }
}

/// A level change the hour's actions slot proved, waiting for the `level changes` queue to
/// apply it (`SIM-02-J`). Saved in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedLevelChange {
    /// Slot that queued it.
    pub slot: u64,
    /// The building it replaces in place.
    pub building: Handle<Building>,
    /// The asset one level up or down.
    pub target_asset_id: String,
    /// Digest of the building state the change was proved for ([`level_change_permit`]).
    pub permit: u64,
}

/// Why a queued level change was not applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelChangeRefusal {
    /// The building left.
    Gone,
    /// The building no longer has the door, profile, level or asset the change was proved for.
    StalePermit,
}

impl DemandSystem {
    /// Proves the hour plan's level changes in the actions slot's construction epoch and
    /// queues those proved, with their permits, for the `level changes` queue (`SIM-02-J`).
    /// Business changes need the epoch open; residential ones need no proof. The epoch closes
    /// before it returns. O(changes × proof).
    #[allow(clippy::too_many_arguments)]
    pub fn queue_level_changes(
        &mut self,
        plan: &DemandBuildingActionPlan,
        slot: u64,
        allocator: &mut BuildingAllocator,
        zone_cell_m: f32,
        profiles: &ZoningProfileRegistry,
        households: &mut HouseholdSystem,
        logistics: &mut ShipmentSystem,
        treasury: f64,
        graph: &RegionGraph,
        network: &TransitNetwork,
        terrain: &TerrainSystem,
        parcels: Option<&crate::simulation::parcels::book::ParcelBook>,
        now: u64,
        policy: &CityFiscalPolicy,
    ) {
        let catalog = Arc::clone(&self.runtime_catalog);
        debug_assert!(
            self.construction_execution.open
                || [&plan.commercial, &plan.industrial]
                    .iter()
                    .all(|plan| plan.downgrades.is_empty() && plan.upgrades.is_empty()),
            "business level changes are proved in the planning slot's construction epoch"
        );
        let mut proved = Vec::new();
        let mut guard = LevelChangeGuard {
            demand: self,
            graph,
            network,
            policy,
            parcels,
            minute: (now % 1440) as u16,
        };
        allocator.prove_demand_level_changes(
            plan,
            zone_cell_m,
            profiles,
            households,
            logistics,
            treasury,
            graph,
            network,
            terrain,
            &catalog,
            parcels,
            &mut guard,
            &mut proved,
        );
        allocator
            .building_handles
            .register_appended(allocator.buildings.len());
        for (building_idx, action) in proved {
            self.level_change_requests.push_back(QueuedLevelChange {
                slot,
                building: allocator.building_handles.handle(building_idx),
                target_asset_id: action.target_asset_id.clone(),
                permit: level_change_permit(
                    &allocator.buildings[building_idx],
                    Some(&allocator.derived_entrance(building_idx, graph, &network.lane_system)),
                    graph,
                    &network.lane_system,
                ),
            });
        }
    }

    /// The building queued level change `request` may replace now: it still stands with the
    /// door, profile, level and asset the change was proved for (a home's door does not
    /// count), its door derived now. Nothing is proved again. O(door derivation + asset id).
    pub fn check_level_change_permit(
        &self,
        request: &QueuedLevelChange,
        allocator: &BuildingAllocator,
        graph: &RegionGraph,
        lanes: &LaneSystem,
    ) -> Result<usize, LevelChangeRefusal> {
        let building_idx = allocator
            .building_handles
            .resolve(request.building)
            .ok_or(LevelChangeRefusal::Gone)?;
        let permit = level_change_permit(
            &allocator.buildings[building_idx],
            Some(&allocator.derived_entrance(building_idx, graph, lanes)),
            graph,
            lanes,
        );
        if permit != request.permit && !self.cheat_max_demands_enabled {
            return Err(LevelChangeRefusal::StalePermit);
        }
        Ok(building_idx)
    }

    /// Gives back the pacing credit the hour's plan spent on a level change of `building` that was
    /// dropped because its lot was in use (`BUILD-09`): the homes behind it get their turn in the
    /// next hour, as past an economic rejection. O(1).
    pub fn return_level_change_credit(&mut self, building: &Building, target_level: u8) {
        let use_kind = match building.zone_type {
            ZoneType::Residential => DemandUse::Residential,
            ZoneType::Commercial => DemandUse::Commercial,
            ZoneType::Industrial => DemandUse::Industrial,
            _ => return,
        };
        let credit = if target_level > building.level {
            &mut self.upgrade_action_credit
        } else {
            &mut self.downgrade_action_credit
        };
        *credit.get_mut(use_kind) += 1.0;
    }

    /// Test driver (`PARCEL-12`, round p12-P1-2c; the cells' form went in round p12-P1-LO):
    /// `plan`'s level changes as `SimCore` runs them on parcels, with the book `parcels` where
    /// the game passes it. The workforce is counted and the construction epoch lent;
    /// [`Self::queue_level_changes`] proves and queues the changes in it and the epoch closes,
    /// as the hour's first slot runs them. Then the whole
    /// `level changes` queue is served at once, oldest first, as
    /// `SimCore::serve_level_change_queue` serves it a change a minute:
    /// [`Self::check_level_change_permit`], `BuildingAllocator::apply_level_change_action`, and
    /// the derived caches repaired. A plan with despawns or spawns is not this driver's (the
    /// game runs them through its other queues).
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn execute_level_changes_on_book_for_test(
        &mut self,
        plan: &DemandBuildingActionPlan,
        allocator: &mut BuildingAllocator,
        zone_cell_m: f32,
        profiles: &ZoningProfileRegistry,
        households: &mut HouseholdSystem,
        logistics: &mut ShipmentSystem,
        treasury: f64,
        (graph, network, terrain): (&RegionGraph, &TransitNetwork, &TerrainSystem),
        parcels: &mut crate::simulation::parcels::book::ParcelBook,
        now: u64,
        policy: &CityFiscalPolicy,
    ) {
        assert!(
            [&plan.residential, &plan.commercial, &plan.industrial]
                .iter()
                .all(|plan| plan.despawns.is_empty() && plan.spawns.is_empty()),
            "the book form runs level changes only"
        );
        self.workforce_view.count_live(
            allocator,
            households,
            &self.runtime_catalog,
            &self.runtime_tuning,
            policy,
        );
        self.lend_construction_epoch(
            allocator,
            households,
            profiles,
            Some(parcels),
            graph,
            network,
            logistics,
            policy,
            treasury,
            now,
        );
        self.queue_level_changes(
            plan,
            now,
            allocator,
            zone_cell_m,
            profiles,
            households,
            logistics,
            treasury,
            graph,
            network,
            terrain,
            Some(parcels),
            now,
            policy,
        );
        self.close_construction_epoch(households, allocator, graph);

        let cell_m = zone_cell_m;
        allocator.prepare_building_site_query_index(cell_m);
        let catalog = Arc::clone(&self.runtime_catalog);
        let entrances_clean =
            !allocator.entrances_dirty && allocator.entrances.len() == allocator.buildings.len();
        let mut applied_any = false;
        while let Some(request) = self.level_change_requests.pop_front() {
            let Ok(building_idx) =
                self.check_level_change_permit(&request, allocator, graph, &network.lane_system)
            else {
                continue;
            };
            let change = allocator
                .apply_level_change_action(
                    building_idx,
                    &request.target_asset_id,
                    &catalog,
                    cell_m,
                    graph,
                    crate::simulation::buildings::allocator::BuildingSiteEnvironment {
                        road_surface: &network.roadbed,
                        terrain,
                        parcels: Some(parcels),
                    },
                );
            let applied = change.is_some();
            if let Some((id, site)) = change.flatten() {
                parcels.move_built_site(id, site);
            }
            if applied && !parcels.in_job() {
                // its own attachment, as the game's level change derives it (`PARCEL-65`)
                allocator.rederive_parcel_attachments(parcels, graph, Some(&[building_idx]), cell_m);
            }
            if applied && entrances_clean {
                allocator.rebuild_entrances_of(&[building_idx], graph, &network.lane_system);
            }
            applied_any |= applied;
        }
        if applied_any {
            allocator.rebuild_kept_zone_index();
            if allocator.entrances_dirty || allocator.entrances.len() != allocator.buildings.len()
            {
                allocator.rebuild_entrance_cache(graph, &network.lane_system);
            }
        }
    }
}
