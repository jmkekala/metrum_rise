// SPDX-License-Identifier: GPL-3.0-or-later

//! Private building growth, level-change, and despawn planning.

use crate::simulation::zoning::ZoningProfileRegistry;
use super::actions::{
    DemandBuildingActionKey, DemandLevelChangeAction, DemandSpawnAction, DemandSpawnCandidate,
    PlanningSlot, SpawnSiteAvailability, demand_building_action_key,
};
use super::credits::advance_building_action_credit;
use super::diagnostics::BuildingActionDiagnostics;
use super::snapshot::{DailyDemandSnapshot, HomeLevelCounts, ResidentialOccupantSnapshot};
use super::spawn_need::{
    OutputAbsorptionContext, STORE_FILL_SHARE, StoreSizes, candidate_economy_profile,
    homes_lacking, incoming_household_need, project_covers_operation,
    replacement_market_covers_operation, residential_missing_household_slots,
    residential_vacancy_reserve, second_level_homes, select_residential_spawns,
    select_waiting_home_spawns,
};
use super::supply::{ContestRound, ProjectSupply};
use super::system::DemandSystem;
use super::types::{DemandUse, EPSILON};
use super::viability::{
    building_is_viable_for_downgrade, building_is_viable_for_upgrade, level_change_is_compatible,
};
use super::workforce::{WorkforceReservations, added_crew};
use crate::simulation::buildings::allocator::{
    BuildingAllocator, BuildingSiteEnvironment, LandId, SpawnProfileAssetCandidates,
    construction_duration_hours, free_land_available,
};
use crate::simulation::economy::definitions::{
    EconomyProfileRuntimeKind, ResourceRuntimeId, RuntimeEconomyCatalog, RuntimeEconomyTuning,
};
use crate::simulation::economy::fiscal::{CityFiscalPolicy, daily_property_tax};
use crate::simulation::economy::hiring::JobFunding;
use crate::simulation::economy::households::{
    local_utility_service_costs, output_area_scale_for_building,
};
use crate::simulation::economy::operation::OperationPrices;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::zoning::{ZoneType};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub(super) struct LevelChangeCandidate {
    action: DemandLevelChangeAction,
    building_idx: usize,
}

/// A deserted site that is already empty and safe to clear.
#[derive(Clone, Debug)]
pub(super) struct DespawnCandidate {
    pub(super) action: DemandBuildingActionKey,
    building_idx: usize,
}

// Which existing-building actions a planning slot collects (`SIM-02-I`): a zone slot plans its
// zone's upgrades and despawns, the actions slot every zone's downgrades.
#[derive(Clone, Copy)]
struct ExistingActions {
    upgrades: bool,
    downgrades: bool,
    despawns: bool,
}

impl ExistingActions {
    #[cfg(test)]
    const ALL: Self = Self {
        upgrades: true,
        downgrades: true,
        despawns: true,
    };
    const ZONE_SLOT: Self = Self {
        upgrades: true,
        downgrades: false,
        despawns: true,
    };
    const ACTIONS_SLOT: Self = Self {
        upgrades: false,
        downgrades: true,
        despawns: false,
    };
}

/// What a planning slot's scans of the live city found (`SIM-02-K`): a zone slot's legal spawn
/// sites on free lots, their site availability, and its existing buildings' upgrade and despawn
/// candidates; the actions slot's downgrade candidates of every zone, indexed by `DemandUse`.
/// The planning slot's setup slot scans and holds them for its plan
/// (`PLANNING_SETUP_LEAD` slots later); a plan without a setup scans them itself.
#[derive(Debug, Default)]
pub(super) struct PlanningScans {
    // The residential slot's list starts with the homes of level 3, then 2, for the families
    // that wait for them (`ECON-52`); every other candidate is of the first level.
    spawns: Vec<DemandSpawnCandidate>,
    availability: SpawnSiteAvailability,
    existing: ExistingBuildingCandidates,
    downgrades: [Vec<LevelChangeCandidate>; 3],
}

impl PlanningScans {
    // Appends the saved form of a planning setup's scans (`SIM-02-K`): the spawn sites by parcel
    // and asset, the zone's site availability, and the building candidates by dense index with
    // their targets, each list in its order.
    pub(super) fn write_saved(&self, out: &mut Vec<u8>) {
        use super::setup::{put_len, put_str, put_u64};
        put_len(out, self.spawns.len());
        for spawn in &self.spawns {
            put_u64(out, spawn.action.parcel_id.raw());
            put_str(out, &spawn.action.asset_id);
        }
        let availability = &self.availability;
        put_u64(out, u64::from(availability.has_assets));
        put_len(out, availability.free_lots);
        put_len(out, availability.missing_asset_lots);
        put_len(out, availability.unusable_lots);
        let level_changes = |out: &mut Vec<u8>, candidates: &[LevelChangeCandidate]| {
            put_len(out, candidates.len());
            for candidate in candidates {
                put_len(out, candidate.building_idx);
                put_str(out, &candidate.action.target_asset_id);
            }
        };
        level_changes(out, &self.existing.upgrades);
        level_changes(out, &self.existing.downgrades);
        put_len(out, self.existing.despawns.len());
        for despawn in &self.existing.despawns {
            put_len(out, despawn.building_idx);
        }
        for downgrades in &self.downgrades {
            level_changes(out, downgrades);
        }
    }

    // Reads what [`Self::write_saved`] wrote on the loaded `allocator`: each building
    // candidate's key is its building's, which the setup took between the slots that change
    // no building's key. `None` on a malformed buffer or a building the city does not hold.
    pub(super) fn read_saved(
        reader: &mut super::setup::SavedReader<'_>,
        allocator: &BuildingAllocator,
    ) -> Option<Self> {
        let mut scans = Self::default();
        for _ in 0..reader.count()? {
            scans.spawns.push(DemandSpawnCandidate {
                action: DemandSpawnAction {
                    parcel_id: LandId::from_raw(reader.u64()?),
                    asset_id: reader.string()?,
                },
            });
        }
        scans.availability = SpawnSiteAvailability {
            has_assets: reader.u64()? != 0,
            free_lots: usize::try_from(reader.u64()?).ok()?,
            missing_asset_lots: usize::try_from(reader.u64()?).ok()?,
            unusable_lots: usize::try_from(reader.u64()?).ok()?,
        };
        let key = |building_idx: usize| {
            allocator
                .buildings
                .get(building_idx)
                .map(demand_building_action_key)
        };
        let level_changes = |reader: &mut super::setup::SavedReader<'_>| {
            let count = reader.count()?;
            let mut candidates = Vec::with_capacity(count);
            for _ in 0..count {
                let building_idx = usize::try_from(reader.u64()?).ok()?;
                candidates.push(LevelChangeCandidate {
                    action: DemandLevelChangeAction {
                        building: key(building_idx)?,
                        target_asset_id: reader.string()?,
                    },
                    building_idx,
                });
            }
            Some(candidates)
        };
        scans.existing.upgrades = level_changes(reader)?;
        scans.existing.downgrades = level_changes(reader)?;
        let despawns = reader.count()?;
        for _ in 0..despawns {
            let building_idx = usize::try_from(reader.u64()?).ok()?;
            scans.existing.despawns.push(DespawnCandidate {
                action: key(building_idx)?,
                building_idx,
            });
        }
        for downgrades in &mut scans.downgrades {
            *downgrades = level_changes(reader)?;
        }
        Some(scans)
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct ExistingBuildingCandidates {
    pub(super) despawns: Vec<DespawnCandidate>,
    pub(super) downgrades: Vec<LevelChangeCandidate>,
    pub(super) upgrades: Vec<LevelChangeCandidate>,
}

enum CollectedExistingBuildingCandidate {
    Despawn(DespawnCandidate),
    Downgrade(LevelChangeCandidate),
    Upgrade(LevelChangeCandidate),
}

enum SpawnRejection {
    Customers,
    OperatingIncome,
    Workforce,
}

// Which proof of a business spawn `business_spawn_rejection` makes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SpawnProof {
    // Today's proof of a new business: the size choice and the fill share hold.
    New,
    // Today's proof of a planned business again: no fill share judges it.
    Planned,
    // A store's contest round (`ECON-36`), which made its own size choice on the lot's quote.
    Contest,
}

#[allow(clippy::too_many_arguments)]
fn nonresidential_spawn_rejection(
    allocator: &BuildingAllocator,
    catalog: &RuntimeEconomyCatalog,
    absorption: &OutputAbsorptionContext,
    workforce: &WorkforceReservations,
    asset_id: &str,
    completion_hour: u16,
    prices: OperationPrices,
    exports: f32,
    priced: bool,
    sold_out: bool,
    supply: &mut impl ProjectSupply,
) -> Option<SpawnRejection> {
    let Some(profile) = candidate_economy_profile(allocator, catalog, asset_id) else {
        supply.reject();
        return Some(SpawnRejection::Customers);
    };
    let claimable =
        |crew| priced || workforce.can_claim(completion_hour, profile.jobs_by_level(crew));
    if !project_covers_operation(
        profile,
        catalog,
        absorption.market(),
        prices,
        exports,
        &claimable,
        supply,
    ) {
        let workers = supply.supported_workers(absorption.candidate_workers(profile));
        supply.reject();
        return Some(if workers == 0 {
            SpawnRejection::Customers
        } else if !claimable(workers) {
            SpawnRejection::Workforce
        } else {
            SpawnRejection::OperatingIncome
        });
    }
    // A store of a sold-out good does not wait for free workers (`ECON-75`): it serves
    // households, so jobless adults and the workers of firms choose it first (`ECON-44`).
    if !sold_out
        && !workforce.can_claim(
            completion_hour,
            profile.jobs_by_level(supply.supported_workers(absorption.candidate_workers(profile))),
        )
    {
        supply.reject();
        return Some(SpawnRejection::Workforce);
    }
    None
}

// A business spawn's proof on `asset` at `parcel`: the full crew, then, when short only of
// workers, the crew the calendar can house, serving that crew's share, if it is at least the
// profile's least opening crew (`DEM-02-C`, `ECON-44`). Such a proof claims every worker left, so
// no second one of the same completion hour passes. A passing proof leaves its claims staged in
// `supply`. At most two probes.
#[allow(clippy::too_many_arguments)]
fn business_spawn_rejection(
    allocator: &BuildingAllocator,
    catalog: &RuntimeEconomyCatalog,
    absorption: &OutputAbsorptionContext,
    workforce: &WorkforceReservations,
    parcel: LandId,
    asset: &str,
    completion_hour: u16,
    prices: OperationPrices,
    exports: f32,
    store_sizes: &StoreSizes,
    proof: SpawnProof,
    supply: &mut impl ProjectSupply,
) -> Option<SpawnRejection> {
    // The market leaves this store's customers to a store of another size (`ECON-32`): no
    // probe, as for a store without customers.
    if proof != SpawnProof::Contest
        && let Some(profile) = candidate_economy_profile(allocator, catalog, asset)
        && store_sizes.defers(profile.runtime_id, absorption)
    {
        supply.reject();
        return Some(SpawnRejection::Customers);
    }
    // A factory that cannot open even with a part crew needs its crew at once: with nobody left it
    // is refused unread, and with too few to open before its inputs are priced (`PERF-45`), since free
    // industrial land in a town at full employment refuses every lot every hour. A store's reason
    // chooses the lots of the contest rounds (`ECON-36`), so a store is always priced.
    let profile = candidate_economy_profile(allocator, catalog, asset);
    // Beside another store of its good a new store must fill half its volume (`ECON-70`): one in
    // the pipeline holds a contest round's quote, and the next census can give it all the rest.
    // Not when all of them are sold out (`ECON-75`): they cannot serve what is left.
    let fill_share = match profile {
        Some(profile)
            if proof == SpawnProof::New
                && super::supply::is_contest_store(ZoneType::Commercial, profile, catalog) =>
        {
            store_sizes.opening_fill_share(profile, absorption)
        }
        _ => 0.0,
    };
    let sold_out = profile.is_some_and(|profile| store_sizes.sold_out(profile));
    let available = profile.map_or(0, |profile| workforce.available(completion_hour, profile));
    let priced = profile.is_none_or(|profile| {
        matches!(
            profile.kind,
            EconomyProfileRuntimeKind::Store | EconomyProfileRuntimeKind::ServiceStore
        ) || available >= profile.least_opening_crew()
    });
    // Nobody left who may hold the lowest of its jobs fills none of a larger crew either.
    if !priced && available == 0 {
        supply.reject();
        return Some(SpawnRejection::Workforce);
    }
    let mut probe = |crew_cap: Option<u32>| {
        let carrier_quote = supply.begin(parcel, asset);
        if let Some(workers) = crew_cap {
            supply.set_crew_cap(workers);
        }
        supply.set_fill_share(fill_share);
        nonresidential_spawn_rejection(
            allocator,
            catalog,
            absorption,
            workforce,
            asset,
            completion_hour,
            OperationPrices {
                carrier_quote: carrier_quote.unwrap_or(f32::INFINITY),
                ..prices
            },
            exports,
            priced,
            sold_out,
            supply,
        )
    };
    let full = probe(None);
    if matches!(full, Some(SpawnRejection::Workforce))
        && profile.is_some_and(|profile| available >= profile.least_opening_crew())
    {
        return probe(Some(available));
    }
    full
}

// Commits a proved business spawn on `asset`: its workers by `completion_hour` (none for a store
// of a sold-out good, `ECON-75`), its customers (a part crew's share of them) and its staged
// supply. Without the workers it commits nothing and returns false.
#[allow(clippy::too_many_arguments)]
fn commit_business_spawn(
    allocator: &BuildingAllocator,
    catalog: &RuntimeEconomyCatalog,
    asset: &str,
    completion_hour: u16,
    cheat: bool,
    supply: &mut impl ProjectSupply,
    absorption: &mut OutputAbsorptionContext,
    workforce: &mut WorkforceReservations,
    store_sizes: &mut StoreSizes,
) -> bool {
    if let Some(profile) = candidate_economy_profile(allocator, catalog, asset) {
        if !cheat
            && !store_sizes.sold_out(profile)
            && !workforce.claim(
                completion_hour,
                profile
                    .jobs_by_level(supply.supported_workers(absorption.candidate_workers(profile))),
            )
        {
            supply.reject();
            return false;
        }
        let crew_cap = supply.crew_cap();
        if crew_cap < profile.worker_capacity {
            absorption.reserve_scaled_candidate(
                profile,
                crew_cap as f32 / profile.worker_capacity as f32,
            );
        } else {
            absorption.reserve_candidate(profile);
        }
        store_sizes.commit(profile.runtime_id, 1.0);
    }
    supply.accept();
    true
}

// The prices a fresh level-one business of `zone_type` proves its operation with; each
// candidate door replaces the carrier quote.
fn new_business_prices(
    zone_type: ZoneType,
    utility_prices: [f32; 3],
    tuning: &RuntimeEconomyTuning,
    fiscal_policy: &CityFiscalPolicy,
) -> OperationPrices {
    OperationPrices {
        utilities: utility_prices,
        property_tax: daily_property_tax(zone_type, 1, fiscal_policy),
        imports: tuning.owa_import_price_multiplier,
        carrier_quote: f32::INFINITY,
    }
}

// A replacement must operate from its own sales and working capital. Downsizing must also
// repair an unsupported current operation, rather than react to a transient cash/stock dip.
// Shared claims change only after all checks pass. Work is O(P² + log H + C log M + S):
// recipe ports P, homes H, owner/source claims C, source bucket size M and route-query work S.
// Receipt release never scans unrelated buildings; quote buffers are reused.
#[allow(clippy::too_many_arguments)]
fn reserve_business_level_change(
    candidate: &LevelChangeCandidate,
    allocator: &BuildingAllocator,
    catalog: &RuntimeEconomyCatalog,
    tuning: &RuntimeEconomyTuning,
    fiscal_policy: &CityFiscalPolicy,
    funded_jobs: &JobFunding,
    utility_prices: [f32; 3],
    supply: &mut impl ProjectSupply,
    absorption: &mut OutputAbsorptionContext,
    workforce: &mut WorkforceReservations,
) -> bool {
    let building = &allocator.buildings[candidate.building_idx];
    let Some(previous) = catalog.profile_by_runtime_id(building.economy_profile_runtime_id) else {
        return false;
    };
    let Some(target) =
        candidate_economy_profile(allocator, catalog, &candidate.action.target_asset_id)
    else {
        return false;
    };
    let target_level = allocator
        .registry
        .get(&candidate.action.target_asset_id)
        .and_then(|entry| entry.manifest.building.as_ref())
        .unwrap()
        .level;
    let scale = output_area_scale_for_building(building, previous);
    let market = absorption.replacement_market(previous, scale);
    let prices = OperationPrices {
        utilities: utility_prices,
        property_tax: daily_property_tax(building.zone_type, target_level, fiscal_policy),
        imports: tuning.owa_import_price_multiplier,
        carrier_quote: f32::INFINITY,
    };
    let paid_cargo = funded_jobs.paid_cargo_capital(candidate.building_idx);
    if target_level < building.level
        && replacement_market_covers_operation(
            previous,
            catalog,
            market,
            OperationPrices {
                property_tax: daily_property_tax(building.zone_type, building.level, fiscal_policy),
                carrier_quote: supply
                    .begin_replacement(
                        candidate.building_idx,
                        building.parcel_id,
                        &building.asset_id,
                    )
                    .unwrap_or(f32::INFINITY),
                ..prices
            },
            tuning.owa_export_price_multiplier,
            building,
            paid_cargo,
            supply,
        )
    {
        supply.reject();
        return false;
    }
    let reserved_workers = building.worker_count.max(
        funded_jobs
            .capacities
            .get(candidate.building_idx)
            .copied()
            .unwrap_or(0),
    );
    if !replacement_market_covers_operation(
        target,
        catalog,
        market,
        OperationPrices {
            carrier_quote: supply
                .begin_replacement(
                    candidate.building_idx,
                    building.parcel_id,
                    &candidate.action.target_asset_id,
                )
                .unwrap_or(f32::INFINITY),
            ..prices
        },
        tuning.owa_export_price_multiplier,
        building,
        // Changed recipes cannot count old in-flight goods until they settle as usable stock/cash.
        if previous.runtime_id == target.runtime_id {
            paid_cargo
        } else {
            0.0
        },
        supply,
    ) || !workforce.claim_ready(added_crew(
        previous,
        reserved_workers,
        target,
        supply.supported_workers(market.candidate_workers(target)),
    )) {
        supply.reject();
        return false;
    }
    supply.accept();
    absorption.reserve_replacement(previous, scale, target);
    true
}

impl ExistingBuildingCandidates {
    fn push(&mut self, candidate: CollectedExistingBuildingCandidate) {
        match candidate {
            CollectedExistingBuildingCandidate::Despawn(candidate) => {
                self.despawns.push(candidate);
            }
            CollectedExistingBuildingCandidate::Downgrade(candidate) => {
                self.downgrades.push(candidate);
            }
            CollectedExistingBuildingCandidate::Upgrade(candidate) => {
                self.upgrades.push(candidate);
            }
        }
    }

    fn extend(&mut self, other: Self) {
        self.despawns.extend(other.despawns);
        self.downgrades.extend(other.downgrades);
        self.upgrades.extend(other.upgrades);
    }

    fn sort_by_attachment_order(&mut self) {
        self.downgrades
            .sort_unstable_by(compare_level_change_candidates);
        self.upgrades
            .sort_unstable_by(compare_level_change_candidates);
    }
}

impl DemandSystem {
    // Counts a later slot's failed re-proofs (`SIM-02-I`).
    fn count_reproof_drops(&mut self, dropped: usize) {
        crate::debug::work::add(crate::debug::work::Work::ReproofDrops, dropped as u64);
        #[cfg(any(test, feature = "test-support"))]
        {
            self.reproof_drops += dropped as u64;
        }
    }

    /// Plans the hour's planning slot `slot` (`SIM-02-I`). A zone slot plans its zone's spawns,
    /// upgrades and despawns into the hour's plan, as the single pass planned each zone in
    /// turn; the actions slot plans the downgrades and the optional homes the workforce claims.
    /// Nothing is queued before the actions slot, so a later slot first offers the residential
    /// slot's homes and optional homes to the calendar, then reserves the earlier slots'
    /// business spawns and upgrades again, zone by zone, as the single pass held their claims.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn plan_private_building_actions(
        &mut self,
        slot: PlanningSlot,
        allocator: &BuildingAllocator,
        graph: &RegionGraph,
        zone_cell_m: f32,
        profiles: &ZoningProfileRegistry,
        snapshot: &DailyDemandSnapshot,
        funded_jobs: &JobFunding,
        catalog: &RuntimeEconomyCatalog,
        economy_tuning: &RuntimeEconomyTuning,
        fiscal_policy: &CityFiscalPolicy,
        residential_occupants: &ResidentialOccupantSnapshot,
        cadence_fraction: f32,
        environment: BuildingSiteEnvironment<'_>,
        supply: &mut impl ProjectSupply,
        scans: Option<PlanningScans>,
        free_places: Option<super::workforce::FreePlaceScan>,
    ) {
        let timing = crate::debug::Channel::EconomyPhases.enabled();
        let begin = timing.then(std::time::Instant::now);
        let mut phase = begin;
        let mut times = [0.0; 4];
        let mut lap = |slot: usize| {
            if let Some(previous) = phase {
                times[slot] += previous.elapsed().as_secs_f64() * 1_000.0;
                phase = Some(std::time::Instant::now());
            }
        };
        let utility_prices = local_utility_service_costs(catalog)
            .map(|price| price * economy_tuning.owa_import_price_multiplier);
        let commercial_spawn_resource_priorities = commercial_spawn_priorities(snapshot, catalog);
        let zone = slot.zone();
        let spawn_assets = if zone.is_some() {
            allocator.collect_spawn_asset_candidates_by_profile(profiles, catalog)
        } else {
            Default::default()
        };
        // The store sizes the assets can build and the city's stores of each (`ECON-32`). The
        // actions slot has no spawn assets and repeats no size choice: its zone slot made it;
        // the residential slot proves no business.
        let mut store_sizes = BuildingAllocator::spawn_store_sizes(&spawn_assets, catalog);
        if slot != PlanningSlot::Residential {
            store_sizes.count_stores(
            allocator,
            self.queued_construction
                .iter()
                .filter(|project| project.active)
                .map(|project| project.profile_runtime_id),
            );
        }
        lap(0);
        // The setup slot's scans, or this slot's own (`SIM-02-K`).
        let scan_begin = timing.then(std::time::Instant::now);
        let PlanningScans {
            spawns: zone_spawn_candidates,
            availability: zone_availability,
            existing: zone_existing_candidates,
            downgrades: scanned_downgrades,
        } = scans.unwrap_or_else(|| {
            self.scan_with(
                slot,
                allocator,
                graph,
                zone_cell_m,
                profiles,
                catalog,
                economy_tuning,
                residential_occupants,
                environment,
                &commercial_spawn_resource_priorities,
                &spawn_assets,
                snapshot.home_levels,
            )
        });
        let scan_ms = scan_begin.map_or(0.0, |begin| begin.elapsed().as_secs_f64() * 1_000.0);
        lap(1);
        let mut absorption_context = snapshot.output_absorption.clone();
        // The buildings' free places, scanned beside the slot's site preparation, or now.
        let mut free_places = free_places.unwrap_or_else(|| {
            super::workforce::WorkforceReservations::scan_free_places(
                allocator,
                catalog,
                economy_tuning,
                snapshot,
            )
        });
        let open_shops = free_places.open_shops();
        // The goods sold out, for the stores the slot opens (`ECON-75`).
        store_sizes.add_shelves(
            free_places.take_shelves(),
            (self.queued_construction.iter())
                .filter(|project| project.active)
                .filter_map(|project| catalog.profile_by_runtime_id(project.profile_runtime_id)),
        );
        self.workforce_reservations.reset_scanned(
            free_places,
            allocator,
            catalog,
            economy_tuning,
            snapshot,
            &self.queued_construction,
            self.next_construction_start_hour,
            supply.reservations(),
            |index| funded_jobs.saw_operating(index),
        );
        if slot != PlanningSlot::Residential {
            // The residential slot's homes and optional homes, which this slot's employers may
            // claim, as the single pass offered them (`SIM-02-I`). A home whose lot went since
            // supplies nobody: the queue drops it. A home on free land of the parcel system the
            // book no longer holds (round G2) supplies nobody either.
            let available = |action: &DemandSpawnAction| {
                free_land_available(action.parcel_id, environment.parcels)
            };
            self.optional_homes.retain(available);
            for (action, optional) in self
                .building_actions
                .residential
                .spawns
                .iter()
                .filter(|action| available(action))
                .map(|action| (action, false))
                .chain(self.optional_homes.iter().map(|action| (action, true)))
            {
                self.workforce_reservations
                    .add_home(allocator, economy_tuning, action, optional);
            }
            self.workforce_reservations.add_freed_homes(
                (snapshot.home_levels).first_level_homes_freed(second_level_homes(
                    allocator,
                    &self.building_actions.residential.spawns,
                )),
            );
            self.workforce_reservations.reserve_existing();
            // Business spawns, then upgrades, of earlier slots claim their workers, customers
            // and inputs again before this slot's decisions, in the single pass's order. One
            // whose proof now fails would get no permit on these books: it leaves the hour's
            // plan, so its claims are not freed while it stays queued, and a dropped upgrade
            // gets its pacing credit back, as a rejected one does.
            for use_kind in [DemandUse::Commercial, DemandUse::Industrial] {
                if slot.zone().is_some_and(|zone| zone as u8 <= use_kind as u8) {
                    continue;
                }
                let zone_type = use_kind.zone_type();
                let completion_hour = construction_duration_hours(zone_type, 1, economy_tuning);
                let prices =
                    new_business_prices(zone_type, utility_prices, economy_tuning, fiscal_policy);
                let cheat = self.cheat_max_demands_enabled;
                let mut spawns =
                    std::mem::take(&mut self.building_actions.use_plan_mut(use_kind).spawns);
                let planned = spawns.len();
                spawns.retain(|action| {
                    // Cheat mode planned them without proofs. A planned store is proven in the
                    // contest rounds first and by today's proof last (`ECON-36`), as a queued one.
                    (cheat
                        || (zone_type == ZoneType::Commercial
                            && contest_reproof(
                                ContestProof {
                                    allocator,
                                    catalog,
                                    completion_hour,
                                    prices,
                                    exports: economy_tuning.owa_export_price_multiplier,
                                },
                                action,
                                supply,
                                &absorption_context,
                                &self.workforce_reservations,
                                &store_sizes,
                            ))
                        || business_spawn_rejection(
                            allocator,
                            catalog,
                            &absorption_context,
                            &self.workforce_reservations,
                            action.parcel_id,
                            &action.asset_id,
                            completion_hour,
                            prices,
                            economy_tuning.owa_export_price_multiplier,
                            &store_sizes,
                            SpawnProof::Planned,
                            supply,
                        )
                        .is_none())
                        && commit_business_spawn(
                            allocator,
                            catalog,
                            &action.asset_id,
                            completion_hour,
                            cheat,
                            supply,
                            &mut absorption_context,
                            &mut self.workforce_reservations,
                            &mut store_sizes,
                        )
                });
                self.count_reproof_drops(planned - spawns.len());
                self.building_actions.use_plan_mut(use_kind).spawns = spawns;
                if cheat {
                    continue;
                }
                let mut upgrades =
                    std::mem::take(&mut self.building_actions.use_plan_mut(use_kind).upgrades);
                let planned = upgrades.len();
                upgrades.retain(|action| {
                    // A building no longer standing as planned holds no claims, and slot 3
                    // skips it as it does now.
                    let Some(building_idx) =
                        allocator.resolve_demand_building_action(&action.building)
                    else {
                        return true;
                    };
                    reserve_business_level_change(
                        &LevelChangeCandidate {
                            action: action.clone(),
                            building_idx,
                        },
                        allocator,
                        catalog,
                        economy_tuning,
                        fiscal_policy,
                        funded_jobs,
                        utility_prices,
                        supply,
                        &mut absorption_context,
                        &mut self.workforce_reservations,
                    )
                });
                self.count_reproof_drops(planned - upgrades.len());
                *self.upgrade_action_credit.get_mut(use_kind) += (planned - upgrades.len()) as f32;
                self.building_actions.use_plan_mut(use_kind).upgrades = upgrades;
            }
        }
        lap(2);
        if let Some(use_kind) = zone {
            let mut optional_homes = Vec::new();
            let zone_type = use_kind.zone_type();
            let mut spawn_candidates = zone_spawn_candidates;
            spawn_candidates.retain(|candidate| {
                self.queued_construction
                    .binary_search_by_key(&candidate.action.parcel_id, |project| project.parcel_id)
                    .map_or(true, |index| !self.queued_construction[index].active)
            });
            let existing_candidates = zone_existing_candidates;
            // Homes for the families that wait for a better one come first on the free lots
            // (`ECON-52`): each also frees a first-level home. The lots they leave go on.
            let mut selected_homes = Vec::new();
            let mut upper_lands = BTreeSet::new();
            let mut freed_homes = 0;
            if use_kind == DemandUse::Residential {
                let upper = spawn_candidates
                    .iter()
                    .take_while(|c| {
                        (allocator.registry.get(&c.action.asset_id))
                            .and_then(|entry| entry.manifest.building.as_ref())
                            .is_some_and(|building| building.level > 1)
                    })
                    .count();
                upper_lands = select_waiting_home_spawns(
                    allocator,
                    spawn_candidates.drain(..upper),
                    &snapshot.home_levels,
                    &mut selected_homes,
                );
                freed_homes = (snapshot.home_levels)
                    .first_level_homes_freed(second_level_homes(allocator, &selected_homes));
            }
            let spawn_candidate_count = spawn_candidates.len();
            if !upper_lands.is_empty() {
                spawn_candidates.retain(|c| !upper_lands.contains(&c.action.parcel_id));
            }
            let upgrade_candidate_count = existing_candidates.upgrades.len();
            let despawn_candidate_count = existing_candidates.despawns.len();
            // Only households need a capacity target; businesses claim their own shared
            // customers and workforce below. The minute queue paces physical placement.
            // `lack` and `stock` are for the growth bars only: nothing is selected by them.
            let mut wanted_shop = None;
            let (housing_needed_slots, lack, stock) = match use_kind {
                DemandUse::Residential => {
                    let incoming = incoming_household_need(
                        snapshot,
                        allocator,
                        &self.admission_budget,
                        fiscal_policy,
                        self.admission_candidate_seed,
                        &spawn_candidates,
                        &spawn_assets,
                    );
                    self.last_admission_diagnostics.incoming_household_need = incoming as f32;
                    let slots =
                        residential_missing_household_slots(snapshot, incoming, freed_homes);
                    let homes = (snapshot.housed_household_count)
                        .saturating_add(snapshot.vacant_household_slots);
                    (
                        slots.max(u32::from(self.cheat_max_demands_enabled)),
                        homes_lacking(snapshot, incoming, freed_homes) as f32,
                        homes,
                    )
                }
                DemandUse::Commercial => {
                    // Before this pass's own selections, as the homes and the jobs: the market
                    // already holds the queued and constructing stores.
                    let goods = || {
                        (snapshot.committed_unmet_commercial_consumer_demand_by_resource.iter())
                            .map(|&(resource, _)| resource)
                    };
                    wanted_shop = store_sizes.wanted_shop(goods(), &absorption_context);
                    let lack = store_sizes.shops_lacking(goods(), &absorption_context);
                    (0, lack, open_shops)
                }
                DemandUse::Industrial => (
                    0,
                    self.workforce_reservations.jobs_lacking(snapshot) as f32,
                    snapshot.funded_worker_capacity,
                ),
            };
            let mut spawn_rejected_absorption = 0_usize;
            let mut spawn_rejected_viability = 0_usize;
            let mut spawn_rejected_workforce = 0_usize;
            let mut spawn_not_needed = 0_usize;
            let selected_spawns: Vec<_> = if zone_type == ZoneType::Residential {
                let mut selected = selected_homes;
                selected.extend(select_residential_spawns(
                    allocator,
                    spawn_candidates,
                    housing_needed_slots,
                    &mut optional_homes,
                ));
                spawn_not_needed = spawn_candidate_count.saturating_sub(selected.len());
                for action in &selected {
                    self.workforce_reservations
                        .add_home(allocator, economy_tuning, action, false);
                }
                for action in &optional_homes {
                    self.workforce_reservations
                        .add_home(allocator, economy_tuning, action, true);
                }
                self.workforce_reservations.add_freed_homes(freed_homes);
                self.workforce_reservations.reserve_existing();
                // Offered to every later slot's employers (`SIM-02-I`).
                self.optional_homes = std::mem::take(&mut optional_homes);
                selected
            } else {
                // Non-residential openings need customers and a possible source of labor.
                // Cheat mode bypasses these ordinary viability gates explicitly.
                let mut selected = Vec::new();
                // Store lots today's proof refuses for customers or operating income, in
                // candidate order, for the contest rounds (`ECON-36`).
                let mut contest_lots = Vec::new();
                // Fresh zoned assets are level one; preparation excludes higher levels.
                let completion_hour = construction_duration_hours(zone_type, 1, economy_tuning);
                let prices =
                    new_business_prices(zone_type, utility_prices, economy_tuning, fiscal_policy);
                for mut candidate in spawn_candidates {
                    if !self.cheat_max_demands_enabled {
                        let parcel = candidate.action.parcel_id;
                        let workforce = &self.workforce_reservations;
                        let mut rejection = |asset: &str| {
                            business_spawn_rejection(
                                allocator,
                                catalog,
                                &absorption_context,
                                workforce,
                                parcel,
                                asset,
                                completion_hour,
                                prices,
                                economy_tuning.owa_export_price_multiplier,
                                &store_sizes,
                                SpawnProof::New,
                                supply,
                            )
                        };
                        if let Some(reason) = rejection(&candidate.action.asset_id) {
                            let alternative = allocator.select_demand_spawn_alternative(
                                &candidate.action,
                                &spawn_assets,
                                zone_cell_m,
                                profiles,
                                graph,
                                catalog,
                                &commercial_spawn_resource_priorities,
                                environment,
                                |asset| rejection(asset).is_none(),
                            );
                            let Some(alternative) = alternative else {
                                supply.reject();
                                if zone_type == ZoneType::Commercial
                                    && !matches!(reason, SpawnRejection::Workforce)
                                {
                                    contest_lots.push(parcel);
                                }
                                match reason {
                                    SpawnRejection::Customers => spawn_rejected_absorption += 1,
                                    SpawnRejection::OperatingIncome => {
                                        spawn_rejected_viability += 1
                                    }
                                    SpawnRejection::Workforce => spawn_rejected_workforce += 1,
                                }
                                continue;
                            };
                            candidate.action = alternative;
                            // Selection can inspect another asset after finding its winner.
                            // Only the chosen asset may retain staged supplier claims.
                            if rejection(&candidate.action.asset_id).is_some() {
                                spawn_rejected_viability += 1;
                                continue;
                            }
                        }
                    }
                    if !commit_business_spawn(
                        allocator,
                        catalog,
                        &candidate.action.asset_id,
                        completion_hour,
                        self.cheat_max_demands_enabled,
                        supply,
                        &mut absorption_context,
                        &mut self.workforce_reservations,
                        &mut store_sizes,
                    ) {
                        spawn_rejected_workforce += 1;
                        continue;
                    }
                    selected.push(candidate.action);
                }
                if !self.cheat_max_demands_enabled && !contest_lots.is_empty() {
                    let contest = ContestSlot {
                        proof: ContestProof {
                            allocator,
                            catalog,
                            completion_hour,
                            prices,
                            exports: economy_tuning.owa_export_price_multiplier,
                        },
                        zone_cell_m,
                        profiles,
                        graph,
                        environment,
                        spawn_assets: &spawn_assets,
                        priorities: &contest_spawn_priorities(snapshot, catalog),
                    };
                    let opened = contest.select(
                        &contest_lots,
                        supply,
                        &mut absorption_context,
                        &mut self.workforce_reservations,
                        &mut store_sizes,
                    );
                    #[cfg(any(test, feature = "test-support"))]
                    self.contest_openings.extend(opened.iter().cloned());
                    selected.extend(opened.into_iter().map(|(action, _)| action));
                }
                selected
            };
            let spawn_selected = selected_spawns.len();

            // Local viability establishes the opportunity; the configured fraction only paces it.
            let upgrade_budget_units = upgrade_candidate_count as f32
                * self
                    .config
                    .action_budget
                    .upgrade_batch_fraction_by_use
                    .get(use_kind);
            let upgrade_credit_before = self.upgrade_action_credit.get(use_kind);
            let upgrades_today = advance_building_action_credit(
                self.upgrade_action_credit.get_mut(use_kind),
                upgrade_budget_units,
                upgrade_candidate_count,
                cadence_fraction,
            );
            let mut selected_upgrades = Vec::with_capacity(upgrades_today);
            for candidate in &existing_candidates.upgrades {
                if selected_upgrades.len() == upgrades_today {
                    break;
                }
                if zone_type != ZoneType::Residential
                    && !self.cheat_max_demands_enabled
                    && !reserve_business_level_change(
                        candidate,
                        allocator,
                        catalog,
                        economy_tuning,
                        fiscal_policy,
                        funded_jobs,
                        utility_prices,
                        supply,
                        &mut absorption_context,
                        &mut self.workforce_reservations,
                    )
                {
                    continue;
                }
                selected_upgrades.push(candidate.action.clone());
            }
            // Economic rejection must not spend pacing credit or hide later viable proposals.
            *self.upgrade_action_credit.get_mut(use_kind) +=
                (upgrades_today - selected_upgrades.len()) as f32;
            let upgrade_credit_after = self.upgrade_action_credit.get(use_kind);
            let upgrade_selected = selected_upgrades.len();

            // Clearance is paced by eligible failed sites, never a citywide market signal.
            let despawn_budget_units = despawn_candidate_count as f32
                * self
                    .config
                    .action_budget
                    .despawn_batch_fraction_by_use
                    .get(use_kind);
            let despawn_credit_before = self.despawn_action_credit.get(use_kind);
            let despawns_today = advance_building_action_credit(
                self.despawn_action_credit.get_mut(use_kind),
                despawn_budget_units,
                despawn_candidate_count,
                cadence_fraction,
            );
            let despawn_credit_after = self.despawn_action_credit.get(use_kind);
            let selected_despawns: Vec<_> = existing_candidates
                .despawns
                .iter()
                .take(despawns_today)
                .map(|candidate| candidate.action.clone())
                .collect();
            let despawn_selected = selected_despawns.len();

            *self.last_building_action_diagnostics.use_mut(use_kind) = BuildingActionDiagnostics {
                spawn_candidates: spawn_candidate_count,
                assessed: true,
                sites: zone_availability,
                constructing: snapshot.constructing_by_use[use_kind as usize],
                queued: snapshot.queued_by_use[use_kind as usize],
                housing_needed_slots,
                lack,
                stock,
                wanted_shop,
                home_levels: if use_kind == DemandUse::Residential {
                    snapshot.home_levels
                } else {
                    Default::default()
                },
                spawn_planned: spawn_selected,
                spawn_selected,
                spawn_rejected_absorption,
                spawn_rejected_viability,
                spawn_rejected_workforce,
                spawn_not_needed,
                upgrade_candidates: upgrade_candidate_count,
                upgrade_budget_units,
                upgrade_credit_before,
                upgrade_credit_after,
                upgrade_planned: upgrades_today,
                upgrade_selected,
                // The actions slot plans the downgrades and fills these in.
                downgrade_candidates: 0,
                downgrade_budget_units: 0.0,
                downgrade_credit_before: self.downgrade_action_credit.get(use_kind),
                downgrade_credit_after: self.downgrade_action_credit.get(use_kind),
                downgrade_planned: 0,
                downgrade_selected: 0,
                despawn_candidates: despawn_candidate_count,
                despawn_budget_units,
                despawn_credit_before,
                despawn_credit_after,
                despawn_planned: despawns_today,
                despawn_selected,
            };

            let plan = self.building_actions.use_plan_mut(use_kind);
            plan.spawns.extend(selected_spawns);
            plan.upgrades.extend(selected_upgrades);
            plan.despawns.extend(selected_despawns);
        } else {
            // Growth claims first: a smaller home cannot erase housing promised to a new employer.
            let arrivals_possible = snapshot.connected_border_count > 0;
            let protected_homes = residential_vacancy_reserve(snapshot.total_household_count)
                .saturating_add(snapshot.unhoused_household_count)
                .max(u32::from(
                    arrivals_possible && snapshot.total_household_count == 0,
                ));
            let mut retirable_homes = snapshot
                .vacant_household_slots
                .saturating_sub(protected_homes);
            let mut downgrades_by_use = scanned_downgrades;
            // Business replacements also claim ready homes before residential capacity can shrink.
            for use_kind in [
                DemandUse::Commercial,
                DemandUse::Industrial,
                DemandUse::Residential,
            ] {
                let candidates = std::mem::take(&mut downgrades_by_use[use_kind as usize]);
                let downgrade_candidate_count = candidates.len();
                let downgrade_budget_units = if self.cheat_max_demands_enabled {
                    0.0
                } else {
                    downgrade_candidate_count as f32
                        * self
                            .config
                            .action_budget
                            .downgrade_batch_fraction_by_use
                            .get(use_kind)
                };
                let downgrade_credit_before = self.downgrade_action_credit.get(use_kind);
                let planned = advance_building_action_credit(
                    self.downgrade_action_credit.get_mut(use_kind),
                    downgrade_budget_units,
                    downgrade_candidate_count,
                    cadence_fraction,
                );
                if use_kind == DemandUse::Residential && arrivals_possible {
                    // Vacancies not promised to an employer's arrivals: the calendar's, and those
                    // above the first level, which it never promises (`ECON-52`).
                    retirable_homes = self
                        .workforce_reservations
                        .unreserved_ready_homes()
                        .saturating_add(
                            snapshot.vacant_household_slots - snapshot.arrival_household_slots(),
                        )
                        .saturating_sub(protected_homes);
                }
                let mut selected = Vec::with_capacity(planned);
                for candidate in candidates {
                    if selected.len() == planned {
                        break;
                    }
                    // A family may offer both directions; a selected upgrade wins this pass.
                    if self
                        .building_actions
                        .use_plan_mut(use_kind)
                        .upgrades
                        .binary_search_by(|action| {
                            compare_level_change_actions(action, &candidate.action)
                        })
                        .is_ok()
                    {
                        continue;
                    }
                    if use_kind == DemandUse::Residential {
                        let lost = allocator
                            .household_capacity(candidate.building_idx)
                            .saturating_sub(
                                allocator
                                    .registry
                                    .household_capacity(&candidate.action.target_asset_id),
                            );
                        // A home that falls stands above the first level, so its lost places
                        // are none of the calendar's.
                        if lost > retirable_homes {
                            continue;
                        }
                        retirable_homes -= lost;
                    } else if !reserve_business_level_change(
                        &candidate,
                        allocator,
                        catalog,
                        economy_tuning,
                        fiscal_policy,
                        funded_jobs,
                        utility_prices,
                        supply,
                        &mut absorption_context,
                        &mut self.workforce_reservations,
                    ) {
                        continue;
                    }
                    selected.push(candidate.action);
                }
                *self.downgrade_action_credit.get_mut(use_kind) +=
                    (planned - selected.len()) as f32;
                let diagnostics = self.last_building_action_diagnostics.use_mut(use_kind);
                diagnostics.downgrade_candidates = downgrade_candidate_count;
                diagnostics.downgrade_budget_units = downgrade_budget_units;
                diagnostics.downgrade_credit_before = downgrade_credit_before;
                diagnostics.downgrade_planned = planned;
                diagnostics.downgrade_selected = selected.len();
                diagnostics.downgrade_credit_after = self.downgrade_action_credit.get(use_kind);
                self.building_actions
                    .use_plan_mut(use_kind)
                    .downgrades
                    .extend(selected);
            }
            // Only materialize optional housing actually claimed by incumbent or newly selected
            // workplaces. These are the same legal candidates already collected for this pass.
            self.workforce_reservations.select_optional_homes();
            for (index, action) in self.optional_homes.iter().enumerate() {
                if self.workforce_reservations.needs_home(index) {
                    self.building_actions
                        .residential
                        .spawns
                        .push(action.clone());
                    let diagnostics = &mut self.last_building_action_diagnostics.residential;
                    diagnostics.spawn_selected += 1;
                    diagnostics.spawn_planned += 1;
                    diagnostics.spawn_not_needed = diagnostics.spawn_not_needed.saturating_sub(1);
                }
            }
        }
        supply.reject();
        lap(3);
        crate::debug_log!(
            "economy_phases",
            "demand_planning_detail assets_ms={:.3} scans_ms={:.3} workforce_ms={:.3} decisions_ms={:.3}",
            times[0],
            scan_ms,
            times[2],
            times[3]
        );
    }

    /// Scans the live city for planning slot `slot` (`SIM-02-K`): a zone slot's legal spawn sites
    /// on free lots, ranked by the commercial priorities `snapshot`'s committed demand sets, and
    /// its existing buildings' upgrade and despawn candidates; the actions slot's downgrade
    /// candidates of every zone. It reads only the city, the catalog and those priorities, so the
    /// setup slot's scan of a city its plan finds unchanged equals the plan's own.
    /// O(P/p + B/p) in parallel, plus the zone's free lots' assets.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn scan_for_planning(
        &self,
        slot: PlanningSlot,
        allocator: &BuildingAllocator,
        graph: &RegionGraph,
        zone_cell_m: f32,
        profiles: &ZoningProfileRegistry,
        snapshot: &DailyDemandSnapshot,
        catalog: &RuntimeEconomyCatalog,
        economy_tuning: &RuntimeEconomyTuning,
        residential_occupants: &ResidentialOccupantSnapshot,
        environment: BuildingSiteEnvironment<'_>,
    ) -> PlanningScans {
        let priorities = commercial_spawn_priorities(snapshot, catalog);
        let spawn_assets = if slot.zone().is_some() {
            allocator.collect_spawn_asset_candidates_by_profile(profiles, catalog)
        } else {
            Default::default()
        };
        self.scan_with(
            slot,
            allocator,
            graph,
            zone_cell_m,
            profiles,
            catalog,
            economy_tuning,
            residential_occupants,
            environment,
            &priorities,
            &spawn_assets,
            snapshot.home_levels,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn scan_with(
        &self,
        slot: PlanningSlot,
        allocator: &BuildingAllocator,
        graph: &RegionGraph,
        zone_cell_m: f32,
        profiles: &ZoningProfileRegistry,
        catalog: &RuntimeEconomyCatalog,
        economy_tuning: &RuntimeEconomyTuning,
        residential_occupants: &ResidentialOccupantSnapshot,
        environment: BuildingSiteEnvironment<'_>,
        priorities: &[(ResourceRuntimeId, f32)],
        spawn_assets: &BTreeMap<u16, SpawnProfileAssetCandidates>,
        home_levels: HomeLevelCounts,
    ) -> PlanningScans {
        let mut scans = PlanningScans::default();
        match slot.zone() {
            Some(use_kind) => {
                let zone_type = use_kind.zone_type();
                // Independent read-only scans of the lots and the buildings, side by side.
                let lots = |assets: &BTreeMap<u16, SpawnProfileAssetCandidates>| {
                    allocator.collect_demand_spawn_candidates_from_assets(
                        zone_cell_m,
                        profiles,
                        graph,
                        catalog,
                        priorities,
                        environment,
                        assets,
                        Some(zone_type),
                    )
                };
                let ((upper, mut by_use), existing) = crate::thread_pools::install(|| {
                    rayon::join(
                        || {
                            // The lots once more per level families lack homes of (`ECON-52`),
                            // on the same site cache.
                            let mut upper = Vec::new();
                            for level in HomeLevelCounts::levels_desc() {
                                if zone_type == ZoneType::Residential && home_levels.need(level) > 0
                                {
                                    upper.extend(
                                        lots(&allocator.collect_home_candidates_by_profile(
                                            profiles, catalog, level,
                                        ))
                                        .take_zone_type(zone_type),
                                    );
                                }
                            }
                            (upper, lots(spawn_assets))
                        },
                        || {
                            self.collect_existing_actions(
                                allocator,
                                catalog,
                                economy_tuning,
                                residential_occupants,
                                home_levels,
                                Some(zone_type),
                                ExistingActions::ZONE_SLOT,
                            )
                        },
                    )
                });
                scans.spawns = upper;
                scans.spawns.extend(by_use.take_zone_type(zone_type));
                scans.availability = by_use.availability[use_kind as usize];
                scans.existing = existing;
            }
            None => {
                scans.downgrades = self.collect_downgrades_by_use(
                    allocator,
                    catalog,
                    economy_tuning,
                    residential_occupants,
                    home_levels,
                );
            }
        }
        scans
    }

    /// Test driver of the hour's four planning slots on one `supply` without the slot clock or
    /// execution (`SIM-02-I`): the whole hour's plan stays in the plan for the test to read.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn plan_hour_for_test(
        &mut self,
        allocator: &BuildingAllocator,
        graph: &RegionGraph,
        zone_cell_m: f32,
        profiles: &ZoningProfileRegistry,
        snapshot: &DailyDemandSnapshot,
        funded_jobs: &JobFunding,
        catalog: &RuntimeEconomyCatalog,
        economy_tuning: &RuntimeEconomyTuning,
        fiscal_policy: &CityFiscalPolicy,
        residential_occupants: &ResidentialOccupantSnapshot,
        cadence_fraction: f32,
        environment: BuildingSiteEnvironment<'_>,
        mut supply: impl ProjectSupply,
    ) {
        for slot in PlanningSlot::ALL {
            self.plan_private_building_actions(
                slot,
                allocator,
                graph,
                zone_cell_m,
                profiles,
                snapshot,
                funded_jobs,
                catalog,
                economy_tuning,
                fiscal_policy,
                residential_occupants,
                cadence_fraction,
                environment,
                &mut supply,
                None,
                None,
            );
        }
    }

    // Every existing-building action of `zone_type`'s buildings, for tests.
    #[cfg(test)]
    pub(super) fn collect_existing_building_candidates(
        &self,
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
        economy_tuning: &RuntimeEconomyTuning,
        residential_occupants: &ResidentialOccupantSnapshot,
        zone_type: ZoneType,
    ) -> ExistingBuildingCandidates {
        self.collect_existing_actions(
            allocator,
            catalog,
            economy_tuning,
            residential_occupants,
            HomeLevelCounts::default(),
            Some(zone_type),
            ExistingActions::ALL,
        )
    }

    // Slot 3's downgrade candidates of every zone from one scan, indexed by `DemandUse`
    // (`SIM-02-K`). A building's candidacy reads only the city the pass holds immutably, and the
    // attachment order is total, so each zone's list equals its own scan's. O(B / p), parallel,
    // once instead of once per zone.
    fn collect_downgrades_by_use(
        &self,
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
        economy_tuning: &RuntimeEconomyTuning,
        residential_occupants: &ResidentialOccupantSnapshot,
        home_levels: HomeLevelCounts,
    ) -> [Vec<LevelChangeCandidate>; 3] {
        let mut by_use: [Vec<LevelChangeCandidate>; 3] = Default::default();
        for candidate in self
            .collect_existing_actions(
                allocator,
                catalog,
                economy_tuning,
                residential_occupants,
                home_levels,
                None,
                ExistingActions::ACTIONS_SLOT,
            )
            .downgrades
        {
            let use_kind = match allocator.buildings[candidate.building_idx].zone_type {
                ZoneType::Residential => DemandUse::Residential,
                ZoneType::Commercial => DemandUse::Commercial,
                ZoneType::Industrial => DemandUse::Industrial,
                _ => continue,
            };
            by_use[use_kind as usize].push(candidate);
        }
        // Test builds: each zone's list equals that zone's own scan, as slot 3 ran it.
        #[cfg(any(test, feature = "test-support"))]
        if crate::debug::work::city_checks() {
            for use_kind in [
                DemandUse::Residential,
                DemandUse::Commercial,
                DemandUse::Industrial,
            ] {
                let own = self
                    .collect_existing_actions(
                        allocator,
                        catalog,
                        economy_tuning,
                        residential_occupants,
                        home_levels,
                        Some(use_kind.zone_type()),
                        ExistingActions::ACTIONS_SLOT,
                    )
                    .downgrades;
                let key = |list: &[LevelChangeCandidate]| {
                    list.iter()
                        .map(|candidate| (candidate.action.clone(), candidate.building_idx))
                        .collect::<Vec<_>>()
                };
                assert_eq!(
                    key(&by_use[use_kind as usize]),
                    key(&own),
                    "one downgrade scan must equal {use_kind:?}'s own"
                );
            }
        }
        by_use
    }

    // The `kinds` of existing-building actions of `zone_type`'s buildings, or of every zone's
    // with `None`. O(B / p), parallel.
    #[allow(clippy::too_many_arguments)]
    fn collect_existing_actions(
        &self,
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
        economy_tuning: &RuntimeEconomyTuning,
        residential_occupants: &ResidentialOccupantSnapshot,
        home_levels: HomeLevelCounts,
        zone_type: Option<ZoneType>,
        kinds: ExistingActions,
    ) -> ExistingBuildingCandidates {
        let mut candidates = crate::thread_pools::install(|| {
            allocator
                .buildings
                .par_iter()
                .enumerate()
                .flat_map_iter(|(building_idx, building)| {
                    let mut result = [None, None];
                    if zone_type.is_some_and(|zone_type| building.zone_type != zone_type)
                        || building.broken
                        || building.economy_broken
                        || building.pending_redevelopment
                        || building.is_under_construction()
                    {
                        return result;
                    }
                    let Some(asset_building) = allocator
                        .registry
                        .get(&building.asset_id)
                        .and_then(|entry| entry.manifest.building.as_ref())
                    else {
                        return result;
                    };
                    if !asset_building.is_zoned_private() {
                        return result;
                    }
                    if building.is_deserted {
                        if kinds.despawns && building.occupancy == 0 && building.worker_count == 0 {
                            result[0] = Some(CollectedExistingBuildingCandidate::Despawn(
                                DespawnCandidate {
                                    action: demand_building_action_key(building),
                                    building_idx,
                                },
                            ));
                        }
                        return result;
                    }
                    if kinds.downgrades
                        && let Some(target_asset_id) = allocator.downgrade_target(building)
                        && level_change_is_compatible(
                            allocator,
                            catalog,
                            building_idx,
                            target_asset_id,
                        )
                        && building_is_viable_for_downgrade(
                            allocator,
                            economy_tuning,
                            residential_occupants,
                            &home_levels,
                            building_idx,
                        )
                    {
                        result[0] = Some(CollectedExistingBuildingCandidate::Downgrade(
                            LevelChangeCandidate {
                                action: DemandLevelChangeAction {
                                    building: demand_building_action_key(building),
                                    target_asset_id: target_asset_id.to_owned(),
                                },
                                building_idx,
                            },
                        ));
                    }
                    if kinds.upgrades
                        && let Some(target_asset_id) = allocator.upgrade_target(building)
                        && level_change_is_compatible(
                            allocator,
                            catalog,
                            building_idx,
                            target_asset_id,
                        )
                        && building_is_viable_for_upgrade(
                            allocator,
                            catalog,
                            economy_tuning,
                            residential_occupants,
                            building_idx,
                            target_asset_id,
                        )
                    {
                        result[1] = Some(CollectedExistingBuildingCandidate::Upgrade(
                            LevelChangeCandidate {
                                action: DemandLevelChangeAction {
                                    building: demand_building_action_key(building),
                                    target_asset_id: target_asset_id.to_owned(),
                                },
                                building_idx,
                            },
                        ));
                    }
                    result
                })
                .filter_map(|candidate| candidate)
                .fold(
                    ExistingBuildingCandidates::default,
                    |mut candidates, candidate| {
                        candidates.push(candidate);
                        candidates
                    },
                )
                .reduce(ExistingBuildingCandidates::default, |mut left, right| {
                    left.extend(right);
                    left
                })
        });

        candidates.sort_by_attachment_order();
        candidates.despawns.sort_unstable_by(|left, right| {
            action_attachment_sort_key(&left.action)
                .cmp(&action_attachment_sort_key(&right.action))
                .then(left.action.parcel_id.cmp(&right.action.parcel_id))
                .then(left.building_idx.cmp(&right.building_idx))
        });
        candidates
    }
}

// The goods the contest rounds try on a lot (`ECON-36`, D4): every consumer good by the
// currency of the snapshot's whole consumer demand for it, largest first; no new aggregate.
fn contest_spawn_priorities(
    snapshot: &DailyDemandSnapshot,
    catalog: &RuntimeEconomyCatalog,
) -> Vec<(ResourceRuntimeId, f32)> {
    let mut priorities = snapshot
        .committed_unmet_commercial_consumer_demand_by_resource
        .clone();
    for (resource, priority) in &mut priorities {
        *priority = snapshot.output_absorption.consumer_demand(*resource)
            * catalog.unit_price_for_resource(*resource).unwrap_or(0.0);
    }
    priorities.retain(|(_, demand)| *demand > EPSILON);
    priorities.sort_by(|left, right| {
        right
            .1
            .total_cmp(&left.1)
            .then_with(|| left.0.cmp(&right.0))
    });
    priorities
}

// What every contest proof of a commercial slot shares (`ECON-36`).
#[derive(Clone, Copy)]
struct ContestProof<'a> {
    allocator: &'a BuildingAllocator,
    catalog: &'a RuntimeEconomyCatalog,
    completion_hour: u16,
    prices: OperationPrices,
    exports: f32,
}

impl ContestProof<'_> {
    // One store asset's contest proof on `parcel` in `contest`'s round: the largest size of its
    // good only, the class masks at its door, then today's proof with its quote in the round,
    // any quote when the good is sold out (`ECON-75`). A passing proof leaves its claims staged.
    #[allow(clippy::too_many_arguments)]
    fn prove(
        self,
        parcel: LandId,
        asset: &str,
        mut contest: ContestRound,
        supply: &mut impl ProjectSupply,
        absorption: &OutputAbsorptionContext,
        workforce: &WorkforceReservations,
        store_sizes: &StoreSizes,
    ) -> Option<SpawnRejection> {
        let profile = candidate_economy_profile(self.allocator, self.catalog, asset)?;
        if !super::supply::is_contest_store(ZoneType::Commercial, profile, self.catalog)
            || store_sizes.rank(profile.runtime_id) > 0
            || !supply.contest_open(parcel, asset, contest.round)
        {
            return Some(SpawnRejection::Customers);
        }
        if store_sizes.sold_out(profile) {
            contest.fill_share = 0.0;
        }
        supply.set_contest(Some(contest));
        let rejection = business_spawn_rejection(
            self.allocator,
            self.catalog,
            absorption,
            workforce,
            parcel,
            asset,
            self.completion_hour,
            self.prices,
            self.exports,
            store_sizes,
            SpawnProof::Contest,
            supply,
        );
        supply.set_contest(None);
        rejection
    }
}

// The contest part of a planned store spawn's proofs (`pipeline_proofs`, `ECON-36`): rounds 0, 1,
// ... until one funds it, or none once its workers are short; no fill share, as it was judged when
// the store was selected. A passing proof leaves its claims staged; a refused spawn is left to
// today's proof. O(passes) proofs at most.
fn contest_reproof(
    proof: ContestProof<'_>,
    action: &DemandSpawnAction,
    supply: &mut impl ProjectSupply,
    absorption: &OutputAbsorptionContext,
    workforce: &WorkforceReservations,
    store_sizes: &StoreSizes,
) -> bool {
    for contest in super::supply::pipeline_proofs(supply.contest_passes()).flatten() {
        let rejection = proof.prove(
            action.parcel_id,
            &action.asset_id,
            contest,
            supply,
            absorption,
            workforce,
            store_sizes,
        );
        match rejection {
            None => return true,
            Some(SpawnRejection::Workforce) => return false,
            Some(_) => {}
        }
    }
    false
}

// The commercial slot's contest rounds (`ECON-36`): what every lot's rounds share.
struct ContestSlot<'a> {
    proof: ContestProof<'a>,
    zone_cell_m: f32,
    profiles: &'a ZoningProfileRegistry,
    graph: &'a RegionGraph,
    environment: BuildingSiteEnvironment<'a>,
    spawn_assets: &'a BTreeMap<u16, SpawnProfileAssetCandidates>,
    priorities: &'a [(ResourceRuntimeId, f32)],
}

impl ContestSlot<'_> {
    // The contest rounds over the store lots `lots` today's proof refused for customers or
    // operating income, in candidate order: rounds outside, lots inside, so the lot that funds
    // from the smallest ring opens. A lot is skipped in a round when no door of its store
    // assets reaches a household claimed later than the round (the class masks); else its
    // store assets, the largest size of each good only, in the selection order of the goods'
    // whole demand, each proven with its quote in the round (`ProjectSupply::set_contest`),
    // which must fill `STORE_FILL_SHARE` of the store's daily volume (`ECON-49`) unless the good
    // is sold out (`ECON-75`), and today's proof, the crew retry included. A lot that opens, or is refused for
    // workforce, leaves the rounds. Returns the opened spawns with their rounds, by (round,
    // lot). O(passes × lots × store assets) mask checks plus the proofs of the lots that pass
    // them.
    fn select(
        &self,
        lots: &[LandId],
        supply: &mut impl ProjectSupply,
        absorption: &mut OutputAbsorptionContext,
        workforce: &mut WorkforceReservations,
        store_sizes: &mut StoreSizes,
    ) -> Vec<(DemandSpawnAction, u8)> {
        let mut opened = Vec::new();
        let mut open = vec![true; lots.len()];
        for round in 0..supply.contest_passes() {
            for (lot, &parcel) in lots.iter().enumerate() {
                if !open[lot] {
                    continue;
                }
                let mut short_of_workers = false;
                let contest = ContestRound {
                    round,
                    fill_share: STORE_FILL_SHARE,
                };
                let prove = |asset: &str, supply: &mut _| {
                    self.proof
                        .prove(parcel, asset, contest, supply, absorption, workforce, store_sizes)
                };
                let alternative = self.proof.allocator.select_demand_spawn_alternative(
                    // No asset is excluded: every store asset of the lot may open.
                    &DemandSpawnAction {
                        parcel_id: parcel,
                        asset_id: String::new(),
                    },
                    self.spawn_assets,
                    self.zone_cell_m,
                    self.profiles,
                    self.graph,
                    self.proof.catalog,
                    self.priorities,
                    self.environment,
                    |asset| match prove(asset, &mut *supply) {
                        Some(SpawnRejection::Workforce) => {
                            short_of_workers = true;
                            false
                        }
                        rejection => rejection.is_none(),
                    },
                );
                let Some(action) = alternative else {
                    supply.reject();
                    open[lot] = !short_of_workers;
                    continue;
                };
                // Selection can inspect another asset after finding its winner: the winner is
                // proven again so that only its claims stay staged.
                match prove(&action.asset_id, &mut *supply) {
                    None => {}
                    Some(rejection) => {
                        open[lot] = !matches!(rejection, SpawnRejection::Workforce);
                        continue;
                    }
                }
                open[lot] = false;
                if commit_business_spawn(
                    self.proof.allocator,
                    self.proof.catalog,
                    &action.asset_id,
                    self.proof.completion_hour,
                    false,
                    supply,
                    absorption,
                    workforce,
                    store_sizes,
                ) {
                    crate::debug_log!(
                        "economy",
                        "contest_open parcel={:?} asset={} round={}",
                        parcel,
                        action.asset_id,
                        round
                    );
                    opened.push((action, round));
                }
            }
        }
        opened
    }
}

// The resources a new shop may sell, by the currency of the recurring unreserved sales
// `snapshot` leaves for them, largest first. Pantry replenishment can exceed a shop's daily
// output temporarily, so a new category is selected from recurring unreserved sales, the same
// market entry itself uses; currency rather than raw units makes the order invariant to a
// resource's unit size.
pub(super) fn commercial_spawn_priorities(
    snapshot: &DailyDemandSnapshot,
    catalog: &RuntimeEconomyCatalog,
) -> Vec<(ResourceRuntimeId, f32)> {
    let mut priorities = snapshot
        .committed_unmet_commercial_consumer_demand_by_resource
        .clone();
    for (resource, priority) in &mut priorities {
        *priority = snapshot.output_absorption.unmet_units(*resource)
            * catalog.unit_price_for_resource(*resource).unwrap_or(0.0);
    }
    priorities.retain(|(_, unmet_units)| *unmet_units > EPSILON);
    priorities.sort_by(|left, right| {
        right
            .1
            .total_cmp(&left.1)
            .then_with(|| left.0.cmp(&right.0))
    });
    priorities
}

fn action_attachment_sort_key(
    action: &DemandBuildingActionKey,
) -> (usize, u8, usize, u16, u16, u8, &str) {
    (
        action.edge_idx,
        if action.side > 0 { 0 } else { 1 },
        action.cell_x,
        action.width_cells,
        action.depth_cells,
        action.level,
        action.asset_id.as_str(),
    )
}

fn compare_level_change_candidates(
    left: &LevelChangeCandidate,
    right: &LevelChangeCandidate,
) -> std::cmp::Ordering {
    compare_level_change_actions(&left.action, &right.action)
        .then(left.building_idx.cmp(&right.building_idx))
}

fn compare_level_change_actions(
    left: &DemandLevelChangeAction,
    right: &DemandLevelChangeAction,
) -> std::cmp::Ordering {
    action_attachment_sort_key(&left.building)
        .cmp(&action_attachment_sort_key(&right.building))
        .then(left.building.parcel_id.cmp(&right.building.parcel_id))
}
