// SPDX-License-Identifier: GPL-3.0-or-later

//! Demand spawn-need accounting and hard spawn gates.

use metrum_rise_sim::simulation::economy::demand::store_volume;
use crate::simulation::zoning::{ZoneType, ZoningProfileRegistry};
use super::actions::{DemandSpawnAction, DemandSpawnCandidate};
use super::admission::HouseholdAdmissionBudget;
use super::snapshot::{DailyDemandSnapshot, HomeLevelCounts};
use super::types::{EPSILON, RESIDENTIAL_SPAWN_VACANT_SLOT_RESERVE_RATIO};
use crate::assets::asset::ZoneClass;
use crate::simulation::buildings::allocator::{
    Building, BuildingAllocator, LandId, SpawnProfileAssetCandidates,
};
use crate::simulation::economy::definitions::{
    EconomyProfileRuntime, EconomyProfileRuntimeKind, ResourceRuntimeId, RuntimeEconomyCatalog,
};
use crate::simulation::economy::fiscal::CityFiscalPolicy;
use std::collections::{BTreeMap, BTreeSet};

use crate::simulation::economy::operation::{
    InputRequirement, InputSupplyCosts, OperatingCosts, OperationPlan, OperationPrices,
    working_capital_assets_at_prices,
};

/// First-level homes still needed after the ready and committed ones and those `freed` by
/// families that move up ([`HomeLevelCounts::first_level_homes_freed`]) are counted; a home
/// above the first level counts only by the home it frees (`ECON-52`).
/// `incoming_households` comes from [`incoming_household_need`].
pub(super) fn residential_missing_household_slots(
    snapshot: &DailyDemandSnapshot,
    incoming_households: u32,
    freed: u32,
) -> u32 {
    let reserve_slots = residential_vacancy_reserve(snapshot.total_household_count);
    homes_lacking(snapshot, incoming_households.saturating_add(reserve_slots), freed)
}

/// The first-level homes the city lacks for its unhoused families and `wanted` more, as
/// [`residential_missing_household_slots`] counts them, which adds the vacancy reserve; the
/// residential bar leaves it out (`UI-21`).
pub(super) fn homes_lacking(snapshot: &DailyDemandSnapshot, wanted: u32, freed: u32) -> u32 {
    snapshot
        .unhoused_household_count
        .saturating_add(wanted)
        .saturating_sub(
            snapshot
                .arrival_household_slots()
                .saturating_add(snapshot.arrival_household_slots_in_building())
                .saturating_add(freed),
        )
}

/// Arriving households whose adults staff the snapshot's open jobs (`DEM-02-C`).
///
/// One home per open job overbuilt housing: admission charges every adult of a household
/// against the jobs. This walks admission's own applicant stream instead. Offers sample the
/// residential vacancies admission will fill (`BuildingAllocator::arrival_vacancy`); with none,
/// this pass's legal first-level home candidates in attachment order stand in for the homes the
/// offers would reach. With neither, a city without room for a home, the first-level homes of
/// `assets`, this pass's prepared ones, stand in, so the need stays while no land is zoned
/// (`UI-21`); nothing is built for it, as there is no candidate. An empty connected town still
/// offers its first home.
/// O(offers walked x log V), and only without a vacancy and a candidate one list of the A home
/// assets: at most 4 offers per open job without schooling, more
/// for a level few arrivals may hold ([`HouseholdAdmissionBudget::households_to_staff`]).
pub(super) fn incoming_household_need(
    snapshot: &DailyDemandSnapshot,
    allocator: &BuildingAllocator,
    budget: &HouseholdAdmissionBudget,
    policy: &CityFiscalPolicy,
    seed: usize,
    candidates: &[DemandSpawnCandidate],
    assets: &BTreeMap<u16, SpawnProfileAssetCandidates>,
) -> u32 {
    if snapshot.connected_border_count == 0 {
        return 0;
    }
    let offered = !allocator.dirty_index && allocator.arrival_vacancy(seed).is_some();
    let households = if offered {
        budget.households_to_staff(policy, seed, |cursor| {
            let (position, home) = allocator.arrival_vacancy(cursor)?;
            let offer = (
                allocator.applicant_seed(home),
                allocator.flat_size_m2(home),
                allocator.buildings[home].level,
            );
            Some((position, offer))
        })
    } else if candidates.is_empty() && !allocator.dirty_index {
        // Offer `k` is a home of its own, keyed by `seed + k`. A stale index does not tell
        // whether homes are vacant, so it asks for none here.
        let flats = first_level_flats(allocator, assets);
        budget.households_to_staff(policy, seed, |cursor| {
            let flat_size_m2 = flats[cursor.checked_rem(flats.len())?];
            Some((cursor, (cursor, flat_size_m2, 1)))
        })
    } else {
        budget.households_to_staff(policy, seed, |cursor| {
            let position = cursor.checked_rem(candidates.len())?;
            let action = &candidates[position].action;
            let level = allocator
                .registry
                .get(&action.asset_id)
                .and_then(|entry| entry.manifest.building.as_ref())
                .map_or(1, |building| building.level);
            let offer = (
                action.parcel_id.raw() as usize,
                allocator.registry.flat_size_m2(&action.asset_id),
                level,
            );
            Some((position, offer))
        })
    };
    households.max(u32::from(snapshot.total_household_count == 0))
}

// The flat sizes of the prepared first-level home assets, by profile in selection order. O(A).
fn first_level_flats(
    allocator: &BuildingAllocator,
    assets: &BTreeMap<u16, SpawnProfileAssetCandidates>,
) -> Vec<f32> {
    let registry = &allocator.registry;
    (assets.values().flat_map(|profile| profile.assets()))
        .filter(|asset_id| {
            registry.household_capacity(asset_id) > 0
                && (registry.get(asset_id))
                    .and_then(|entry| entry.manifest.building.as_ref())
                    .is_some_and(|building| building.zone_type == Some(ZoneClass::Residential))
        })
        .map(|asset_id| registry.flat_size_m2(asset_id))
        .collect()
}

/// Vacant household places retained by both housing construction and downsizing.
pub(super) fn residential_vacancy_reserve(households: u32) -> u32 {
    (households as f32 * RESIDENTIAL_SPAWN_VACANT_SLOT_RESERVE_RATIO).ceil() as u32
}

/// Selects the homes growth builds for the families that wait for a better one (`ECON-52`), from
/// `upper`: the legal homes of the levels above the first, highest level first, each level in
/// attachment order. A home building is taken when the families its level still lacks homes for
/// fill it, one a land; the lands taken are returned, ascending. O(U log U) for the `U` offers.
pub(super) fn select_waiting_home_spawns(
    allocator: &BuildingAllocator,
    upper: impl Iterator<Item = DemandSpawnCandidate>,
    home_levels: &HomeLevelCounts,
    selected: &mut Vec<DemandSpawnAction>,
) -> BTreeSet<LandId> {
    let mut taken = BTreeSet::new();
    let mut at = (0, 0);
    for DemandSpawnCandidate { action } in upper {
        let Some(building) = (allocator.registry.get(&action.asset_id))
            .and_then(|entry| entry.manifest.building.as_ref())
        else {
            continue;
        };
        if at.0 != building.level {
            at = (building.level, home_levels.need(building.level));
        }
        let homes = allocator.registry.household_capacity(&action.asset_id);
        if homes == 0 || homes > at.1 || !taken.insert(action.parcel_id) {
            continue;
        }
        at.1 -= homes;
        selected.push(action);
    }
    taken
}

/// The homes of the second level among the `ordered` ones. O(ordered).
pub(super) fn second_level_homes(
    allocator: &BuildingAllocator,
    ordered: &[DemandSpawnAction],
) -> u32 {
    (ordered.iter())
        .filter(|action| {
            (allocator.registry.get(&action.asset_id))
                .and_then(|entry| entry.manifest.building.as_ref())
                .is_some_and(|building| building.level == 2)
        })
        .map(|action| allocator.registry.household_capacity(&action.asset_id))
        .sum()
}

/// Selects actual homes in attachment order, stopping when their capacity covers the need.
/// Unselected offers remain available for coordinated workforce planning. O(candidates), with
/// buffers reserved before iteration and no per-candidate allocation or city scan.
pub(super) fn select_residential_spawns(
    allocator: &BuildingAllocator,
    candidates: Vec<DemandSpawnCandidate>,
    mut missing_slots: u32,
    optional_homes: &mut Vec<DemandSpawnAction>,
) -> Vec<DemandSpawnAction> {
    let mut selected = Vec::with_capacity(candidates.len().min(missing_slots as usize));
    optional_homes.reserve(candidates.len());
    for candidate in candidates {
        let slots = allocator
            .registry
            .household_capacity(&candidate.action.asset_id);
        if slots == 0 {
            continue;
        }
        if missing_slots > 0 {
            missing_slots = missing_slots.saturating_sub(slots);
            selected.push(candidate.action);
        } else {
            optional_homes.push(candidate.action);
        }
    }
    selected
}

pub(super) fn candidate_economy_profile<'a>(
    allocator: &BuildingAllocator,
    catalog: &'a RuntimeEconomyCatalog,
    asset_id: &str,
) -> Option<&'a EconomyProfileRuntime> {
    let profile_id = allocator.registry.economy_profile(asset_id)?;
    catalog.profile_for_id(profile_id)
}

#[derive(Clone, Debug, Default)]
pub(super) struct OutputAbsorptionContext {
    placed_output_units_by_resource: Vec<f32>,
    demand_units_by_resource: Vec<f32>,
    export_expansion_available: bool,
}

/// Read-only market after optionally releasing the capacity of one replaced building.
/// Rejected proposals do not mutate shared totals or introduce subtract/add rounding drift.
#[derive(Clone, Copy)]
pub(super) struct OutputMarket<'a> {
    context: &'a OutputAbsorptionContext,
    replaced: Option<(&'a EconomyProfileRuntime, f32)>,
}

impl OutputMarket<'_> {
    pub(super) fn unmet_units(&self, resource: ResourceRuntimeId) -> f32 {
        let released = self.replaced.map_or(0.0, |(profile, scale)| {
            profile
                .output_port(resource)
                .map_or(0.0, |port| profile.net_output_units_per_day(port) * scale)
        });
        (self.context.consumer_demand(resource)
            - (self.context.placed_capacity(resource) - released).max(0.0))
        .max(0.0)
    }

    fn export_expansion_available(&self) -> bool {
        self.context.export_expansion_available
    }

    /// Target workforce supported by customers, including the replaced building's customers.
    pub(super) fn candidate_workers(&self, profile: &EconomyProfileRuntime) -> u32 {
        self.context.market_workers(profile, |resource, output| {
            self.unmet_units(resource) / output
        })
    }

    fn attainable_revenue(
        &self,
        resource: ResourceRuntimeId,
        output: f32,
        local_price: f32,
        export_price: f32,
    ) -> f64 {
        let local = output.min(self.unmet_units(resource));
        f64::from(local) * f64::from(local_price)
            + if self.export_expansion_available() {
                f64::from(output - local) * f64::from(export_price)
            } else {
                0.0
            }
    }
}

impl OutputAbsorptionContext {
    /// Copies resource totals into reusable replay storage in O(resources), retaining capacity.
    pub(super) fn copy_from(&mut self, source: &Self) {
        self.placed_output_units_by_resource
            .clone_from(&source.placed_output_units_by_resource);
        self.demand_units_by_resource
            .clone_from(&source.demand_units_by_resource);
        self.export_expansion_available = source.export_expansion_available;
    }

    /// Staffing for the remaining market; factories require their full viable operation.
    pub(super) fn candidate_workers(&self, profile: &EconomyProfileRuntime) -> u32 {
        self.market_workers(profile, |resource, output| {
            self.unmet_units(resource) / output
        })
    }

    /// Staffing for a placed shop's share of demand, including constructing competitors.
    pub(super) fn committed_workers(&self, profile: &EconomyProfileRuntime) -> u32 {
        self.market_workers(profile, |resource, output| {
            self.consumer_demand(resource) / self.placed_capacity(resource).max(output)
        })
    }

    fn market_workers(
        &self,
        profile: &EconomyProfileRuntime,
        share: impl Fn(ResourceRuntimeId, f32) -> f32,
    ) -> u32 {
        if !matches!(
            profile.kind,
            EconomyProfileRuntimeKind::Store | EconomyProfileRuntimeKind::ServiceStore
        ) {
            return profile.worker_capacity;
        }
        let scale = profile
            .outputs
            .iter()
            .filter(|port| port.units_per_day > EPSILON)
            .map(|port| share(port.resource_runtime_id, port.units_per_day).clamp(0.0, 1.0))
            .fold(0.0, f32::max);
        project_crew(profile, scale)
    }

    pub(super) fn empty(resource_count: usize) -> Self {
        Self {
            placed_output_units_by_resource: vec![0.0; resource_count + 1],
            demand_units_by_resource: vec![0.0; resource_count + 1],
            export_expansion_available: false,
        }
    }

    pub(super) fn from_resource_amounts(
        resource_count: usize,
        placed_output_capacity_by_resource: &[(ResourceRuntimeId, f32)],
        resident_demand_rates_by_resource: &[(ResourceRuntimeId, f32)],
        housed_resident_count: u32,
        business_input_need_by_resource: &[(ResourceRuntimeId, f32)],
    ) -> Self {
        let mut context = Self::empty(resource_count);

        for &(resource_runtime_id, capacity) in placed_output_capacity_by_resource {
            context.add_placed_capacity(resource_runtime_id, capacity.max(0.0));
        }

        for &(resource_runtime_id, rate_per_resident) in resident_demand_rates_by_resource {
            context.add_demand_units(
                resource_runtime_id,
                rate_per_resident.max(0.0) * housed_resident_count as f32,
            );
        }

        for &(resource_runtime_id, need_units) in business_input_need_by_resource {
            context.add_demand_units(resource_runtime_id, need_units.max(0.0));
        }

        context
    }

    /// Daily demand remaining after existing and selected output capacity is reserved.
    pub(super) fn unmet_units(&self, resource: ResourceRuntimeId) -> f32 {
        (self.consumer_demand(resource) - self.placed_capacity(resource)).max(0.0)
    }

    /// Whether outside buyers are available independently of existing firms' cash balances.
    /// Outside buyers themselves impose no quantity limit and never enter local demand totals.
    pub(super) fn set_export_expansion_available(&mut self, available: bool) {
        self.export_expansion_available = available;
    }

    /// Whether export-led openings can be considered in this pass.
    #[cfg(test)]
    pub(super) fn export_expansion_available(&self) -> bool {
        self.export_expansion_available
    }

    /// Reads the current market without releasing any incumbent capacity.
    pub(super) fn market(&self) -> OutputMarket<'_> {
        OutputMarket {
            context: self,
            replaced: None,
        }
    }

    /// Credits only the incumbent's exact snapshot capacity while assessing a replacement.
    pub(super) fn replacement_market<'a>(
        &'a self,
        previous: &'a EconomyProfileRuntime,
        scale: f32,
    ) -> OutputMarket<'a> {
        OutputMarket {
            context: self,
            replaced: Some((previous, scale)),
        }
    }

    /// Replaces one selected building's commitment without changing any other firm's customers.
    pub(super) fn reserve_replacement(
        &mut self,
        previous: &EconomyProfileRuntime,
        scale: f32,
        target: &EconomyProfileRuntime,
    ) {
        self.release_candidate(previous, scale);
        self.reserve_candidate(target);
    }

    /// Releases a committed capacity in a private replay market before ordered reconstruction.
    /// Ordinary rejected proposals use read-only replacement views and never call this mutator.
    pub(super) fn release_candidate(&mut self, previous: &EconomyProfileRuntime, scale: f32) {
        for port in &previous.outputs {
            let slot = &mut self.placed_output_units_by_resource[port.resource_runtime_id as usize];
            *slot = (*slot - previous.net_output_units_per_day(port) * scale).max(0.0);
        }
    }

    /// Reserve selected output immediately; a new factory cannot justify its own customers.
    pub(super) fn reserve_candidate(&mut self, profile: &EconomyProfileRuntime) {
        self.reserve_scaled_candidate(profile, 1.0);
    }

    /// Restores the exact full output commitment of an existing construction site.
    pub(super) fn reserve_scaled_candidate(&mut self, profile: &EconomyProfileRuntime, scale: f32) {
        for port in &profile.outputs {
            self.add_placed_capacity(
                port.resource_runtime_id,
                profile.net_output_units_per_day(port) * scale,
            );
        }
    }

    /// Adds financed consumer purchases or independent business input demand.
    pub(super) fn add_demand_units(&mut self, resource_runtime_id: ResourceRuntimeId, units: f32) {
        if let Some(slot) = self
            .demand_units_by_resource
            .get_mut(resource_runtime_id as usize)
        {
            *slot += units;
        }
    }

    fn add_placed_capacity(&mut self, resource_runtime_id: ResourceRuntimeId, capacity: f32) {
        if let Some(slot) = self
            .placed_output_units_by_resource
            .get_mut(resource_runtime_id as usize)
        {
            *slot += capacity;
        }
    }

    fn placed_capacity(&self, resource_runtime_id: ResourceRuntimeId) -> f32 {
        self.placed_output_units_by_resource
            .get(resource_runtime_id as usize)
            .copied()
            .unwrap_or(0.0)
    }

    pub(super) fn consumer_demand(&self, resource_runtime_id: ResourceRuntimeId) -> f32 {
        self.demand_units_by_resource
            .get(resource_runtime_id as usize)
            .copied()
            .unwrap_or(0.0)
    }
}

/// Share of a store's full daily volume the unmet demand must fill before a store of that size
/// opens, when the registry can build another size of store for the same resource (`ECON-32`),
/// the share a contest proof's quote must fill before any store opens (`ECON-49`), and the share
/// today's proof must fill beside a store of the same good (`ECON-70`). The last two are not
/// asked for a good whose stores are sold out ([`StoreShelves`], `ECON-75`).
pub(super) const STORE_FILL_SHARE: f32 = 0.5;

/// Which goods are sold out (`ECON-75`): a store sells out when its whole crew is hired and
/// funded and its shelf holds less than one day of that crew's sales. By good, the daily volume
/// of the largest store that sells out and of the largest that does not, or is not open yet.
/// Service stores keep no shelf and are not in it, so a service never sells out. Rebuilt with each
/// planning slot's pass over the buildings; never saved.
#[derive(Clone, Debug, Default)]
pub(super) struct StoreShelves {
    goods: Vec<(ResourceRuntimeId, StoreVolumes)>,
}

#[derive(Clone, Copy, Debug, Default)]
struct StoreVolumes {
    sold_out: f32,
    serving: f32,
}

impl StoreShelves {
    /// Counts `building` when it is a store the market's capacity counts too. O(goods).
    pub(super) fn add_building(&mut self, catalog: &RuntimeEconomyCatalog, building: &Building) {
        if building.zone_type != ZoneType::Commercial
            || building.broken
            || building.economy_broken
            || building.is_deserted
        {
            return;
        }
        let Some(profile) = catalog.profile_by_runtime_id(building.economy_profile_runtime_id)
        else {
            return;
        };
        let Some((resource, units)) = store_volume(profile) else {
            return;
        };
        let crew = profile.worker_capacity;
        let sold_out = !building.is_under_construction()
            && building.worker_count >= crew
            && building.funded_job_capacity >= crew
            && building.inventory_units(resource) < units;
        self.add(resource, units, sold_out);
    }

    /// Counts a store of `profile` queued or planned: it will serve its good. O(goods).
    pub(super) fn add_planned(&mut self, profile: &EconomyProfileRuntime) {
        if let Some((resource, units)) = store_volume(profile) {
            self.add(resource, units, false);
        }
    }

    /// The counts of two parts of the city together, whatever their order.
    pub(super) fn merge(mut self, other: Self) -> Self {
        for (resource, volumes) in other.goods {
            self.add(resource, volumes.sold_out, true);
            self.add(resource, volumes.serving, false);
        }
        self
    }

    fn add(&mut self, resource: ResourceRuntimeId, units: f32, sold_out: bool) {
        let index = (self.goods.iter())
            .position(|&(good, _)| good == resource)
            .unwrap_or_else(|| {
                self.goods.push((resource, StoreVolumes::default()));
                self.goods.len() - 1
            });
        let volumes = &mut self.goods[index].1;
        let largest = if sold_out { &mut volumes.sold_out } else { &mut volumes.serving };
        *largest = largest.max(units);
    }

    /// Whether every store of the good `profile` sells, of its size or larger, sells out, and
    /// there is one: the stores [`StoreSizes::has_store_beside`] counts. O(goods).
    pub(super) fn sold_out(&self, profile: &EconomyProfileRuntime) -> bool {
        store_volume(profile).is_some_and(|(resource, units)| {
            (self.goods.iter()).any(|&(good, volumes)| {
                good == resource && volumes.sold_out >= units && volumes.serving < units
            })
        })
    }
}

// Whether the capacity `market` counts, standing, under construction, queued and planned, holds
// more of `resource` than the `smaller` stores' daily volume (`ECON-70`).
fn has_store_of(
    resource: ResourceRuntimeId,
    smaller: f32,
    market: &OutputAbsorptionContext,
) -> bool {
    market.placed_capacity(resource) - smaller > EPSILON
}

// One buildable store size: a `store` profile with a legal level-one asset, the resource it
// sells and its full daily output of it, with the city's stores of that profile counted in
// full-output units (placed, under construction, queued and committed this pass).
#[derive(Clone, Copy, Debug, PartialEq)]
struct StoreSize {
    profile: u16,
    resource: ResourceRuntimeId,
    units: f32,
    stores: f32,
}

/// A shop the residents miss: what it sells, and how much of it a day (`UI-25`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WantedShop {
    pub good: ResourceRuntimeId,
    pub units: f32,
}

/// The sizes of store the registry can build for each resource it sells (`ECON-32`), with the
/// city's stores of each size. With one size per resource (every pack without a second store
/// for a good) it changes nothing; with several, the largest size the unmet demand fills is the
/// one that opens, and the smaller sizes' capacity does not count against a larger one, so small
/// stores cannot keep a large one from ever opening.
#[derive(Clone, Debug, Default)]
pub(crate) struct StoreSizes {
    // Sorted by resource, then by size, largest first, then by profile.
    sizes: Vec<StoreSize>,
    // The goods sold out, the stores in the pipeline counted (`ECON-75`).
    shelves: StoreShelves,
    // The buildable service stores' goods and full daily volumes, which have no size rule.
    services: Vec<(ResourceRuntimeId, f32)>,
}

impl StoreSizes {
    /// The store sizes the prepared spawn assets can build (`ECON-32`). O(assets × sizes).
    pub(crate) fn of_assets(
        assets: &BTreeMap<u16, SpawnProfileAssetCandidates>,
        catalog: &RuntimeEconomyCatalog,
    ) -> Self {
        let mut sizes = Self::default();
        for candidate in assets.values().flat_map(|assets| &assets.candidates) {
            if let Some(profile) = catalog.profile_by_runtime_id(candidate.economy_profile) {
                sizes.add(profile);
            }
        }
        sizes
    }

    /// Adds `profile`'s size when it is a store selling goods, or its volume when it sells a
    /// service. O(sizes).
    pub(crate) fn add(&mut self, profile: &EconomyProfileRuntime) {
        if self.sizes.iter().any(|size| size.profile == profile.runtime_id) {
            return;
        }
        let Some((resource, units)) = store_volume(profile) else {
            if profile.kind == EconomyProfileRuntimeKind::ServiceStore {
                for port in &profile.outputs {
                    let service =
                        (port.resource_runtime_id, profile.net_output_units_per_day(port));
                    if !self.services.contains(&service) {
                        self.services.push(service);
                    }
                }
            }
            return;
        };
        self.sizes.push(StoreSize {
            profile: profile.runtime_id,
            resource,
            units,
            stores: 0.0,
        });
        self.sizes.sort_by(|left, right| {
            left.resource
                .cmp(&right.resource)
                .then(right.units.total_cmp(&left.units))
                .then(left.profile.cmp(&right.profile))
        });
    }

    /// How many buildable stores of the same good are larger than `profile`'s: 0 for the
    /// largest, for a store alone for its good and for any other profile. O(sizes).
    pub(crate) fn rank(&self, profile: u16) -> u32 {
        self.size(profile).map_or(0, |this| {
            self.sizes
                .iter()
                .filter(|size| size.resource == this.resource && size.units > this.units)
                .count() as u32
        })
    }

    /// Whether some good has stores of more than one size, so the choice applies at all.
    pub(super) fn has_choice(&self) -> bool {
        self.sizes
            .windows(2)
            .any(|pair| pair[0].resource == pair[1].resource)
    }

    fn size(&self, profile: u16) -> Option<&StoreSize> {
        self.sizes.iter().find(|size| size.profile == profile)
    }

    /// Counts the city's stores of each size: its buildings (under construction included) and
    /// its active queued projects. One parallel pass over the buildings, run once per planning
    /// slot and only when [`Self::has_choice`]; O(B/p + queued).
    pub(super) fn count_stores(
        &mut self,
        allocator: &BuildingAllocator,
        queued: impl Iterator<Item = u16>,
    ) {
        for size in &mut self.sizes {
            size.stores = 0.0;
        }
        if !self.has_choice() {
            return;
        }
        let sizes = &self.sizes;
        let counts = crate::thread_pools::install(|| {
            use rayon::prelude::*;
            allocator
                .buildings
                .par_iter()
                .fold(
                    || vec![0_u32; sizes.len()],
                    |mut counts, building| {
                        if !building.broken && !building.economy_broken && !building.is_deserted
                            && let Some(index) = sizes
                                .iter()
                                .position(|size| size.profile == building.economy_profile_runtime_id)
                        {
                            counts[index] += 1;
                        }
                        counts
                    },
                )
                .reduce(
                    || vec![0_u32; sizes.len()],
                    |mut left, right| {
                        for (left, right) in left.iter_mut().zip(right) {
                            *left += right;
                        }
                        left
                    },
                )
        });
        for (size, count) in self.sizes.iter_mut().zip(counts) {
            size.stores = count as f32;
        }
        for profile in queued {
            self.commit(profile, 1.0);
        }
    }

    /// Counts a store of `profile` committed by this pass, at `scale` of its full output.
    pub(super) fn commit(&mut self, profile: u16, scale: f32) {
        if let Some(size) = self.sizes.iter_mut().find(|size| size.profile == profile) {
            size.stores += scale;
            self.shelves.add(size.resource, size.units, false);
        }
    }

    /// Takes the city's `shelves` and counts its `queued` stores in them (`ECON-75`).
    pub(super) fn add_shelves<'a>(
        &mut self,
        shelves: StoreShelves,
        queued: impl Iterator<Item = &'a EconomyProfileRuntime>,
    ) {
        self.shelves = std::mem::take(&mut self.shelves).merge(shelves);
        queued.for_each(|profile| self.shelves.add_planned(profile));
    }

    /// The share of its volume a new store of `profile` must fill in today's proof:
    /// [`STORE_FILL_SHARE`] beside another store of its good (`ECON-70`), none for the good's first
    /// store or when the good is sold out (`ECON-75`). O(outputs + sizes + goods).
    pub(super) fn opening_fill_share(
        &self,
        profile: &EconomyProfileRuntime,
        market: &OutputAbsorptionContext,
    ) -> f32 {
        if self.has_store_beside(profile, market) && !self.sold_out(profile) {
            STORE_FILL_SHARE
        } else {
            0.0
        }
    }

    /// Whether the good `profile` sells is sold out ([`StoreShelves`]): a further store of it
    /// need not fill [`STORE_FILL_SHARE`] of its volume and claims no workers (`ECON-75`). O(goods).
    pub(super) fn sold_out(&self, profile: &EconomyProfileRuntime) -> bool {
        self.shelves.sold_out(profile)
    }

    /// Whether a store of `profile` should leave the demand to a store of another size: a larger
    /// size of store for its good that the unmet demand fills opens instead (the demand waits for
    /// its lot), and with another size beside it, this one opens only when the demand fills it.
    /// "Fills" is [`STORE_FILL_SHARE`] of the size's daily volume, judged on the demand left
    /// after every store of that size or larger: smaller stores' capacity does not count.
    /// A store alone for its good, and any other profile, never defers. O(sizes).
    pub(super) fn defers(&self, profile: u16, market: &OutputAbsorptionContext) -> bool {
        let Some(this) = self.size(profile) else {
            return false;
        };
        let same_good = || self.sizes.iter().filter(|size| size.resource == this.resource);
        let fills = |store: &StoreSize| {
            let smaller = self.smaller_units(store);
            let unmet = (market.consumer_demand(store.resource)
                - (market.placed_capacity(store.resource) - smaller).max(0.0))
            .max(0.0);
            unmet >= STORE_FILL_SHARE * store.units
        };
        same_good().any(|size| size.units > this.units && fills(size))
            || (same_good().nth(1).is_some() && !fills(this))
    }

    /// The shops the city lacks for the growth bar (`UI-21`): the sum over the household `goods`
    /// of the demand `market` leaves unmet, which new stores are planned by, over the daily volume
    /// of the store that would open for it: the largest size it fills, the smaller stores'
    /// capacity not counted against it, as [`Self::defers`] chooses. A lack below
    /// [`STORE_FILL_SHARE`] of every buildable store's volume counts only while no store sells the
    /// good (`ECON-70`), as its share of the smallest one's; a good no asset sells counts
    /// nothing. Reads the stores [`Self::count_stores`] counted. O(goods × sizes).
    pub(super) fn shops_lacking(
        &self,
        goods: impl Iterator<Item = ResourceRuntimeId>,
        market: &OutputAbsorptionContext,
    ) -> f32 {
        self.lacking(goods, market)
            .fold(0.0, |sum, (_, shops)| sum + shops)
    }

    /// The shop the city lacks most of, of those it could fill to [`STORE_FILL_SHARE`]; of equals
    /// the first good. For the phone's wish only: nothing is planned by it. O(goods × sizes).
    pub(super) fn wanted_shop(
        &self,
        goods: impl Iterator<Item = ResourceRuntimeId>,
        market: &OutputAbsorptionContext,
    ) -> Option<WantedShop> {
        self.lacking(goods, market)
            .filter(|&(_, shops)| shops >= STORE_FILL_SHARE)
            .reduce(|most, next| if next.1 > most.1 { next } else { most })
            .map(|(shop, _)| shop)
    }

    // Each good with a lack, the store that would open for it and how many of them it fills.
    fn lacking<'a>(
        &'a self,
        goods: impl Iterator<Item = ResourceRuntimeId> + 'a,
        market: &'a OutputAbsorptionContext,
    ) -> impl Iterator<Item = (WantedShop, f32)> + 'a {
        let volume = move |resource: ResourceRuntimeId, lack: f32| {
            let sizes = || self.sizes.iter().filter(move |size| size.resource == resource);
            let services = || {
                (self.services.iter())
                    .filter(move |&&(good, units)| good == resource && units > EPSILON)
                    .map(|&(_, units)| units)
            };
            let filled = sizes()
                .find(|size| lack + self.smaller_units(size) >= STORE_FILL_SHARE * size.units)
                .map(|size| size.units)
                .or_else(|| {
                    services()
                        .filter(|units| lack >= STORE_FILL_SHARE * units)
                        .max_by(f32::total_cmp)
                });
            if filled.is_some() || has_store_of(resource, 0.0, market) {
                return filled;
            }
            sizes().map(|size| size.units).chain(services()).min_by(f32::total_cmp)
        };
        goods
            .map(move |resource| (resource, market.unmet_units(resource)))
            .filter(|&(_, lack)| lack > EPSILON)
            .filter_map(move |(good, lack)| {
                let units = volume(good, lack)?;
                Some((WantedShop { good, units }, lack / units))
            })
    }

    /// Whether the city already has a store of a good `profile` sells, of its size or larger:
    /// standing and not deserted, under construction, queued or planned this pass, as the capacity
    /// in `market` counts them (`ECON-70`). Smaller stores do not count, as in [`Self::defers`]:
    /// they hold customers of a larger one and open no more once its case is filled, so counting
    /// them would leave a small town with neither. O(outputs + sizes).
    fn has_store_beside(
        &self,
        profile: &EconomyProfileRuntime,
        market: &OutputAbsorptionContext,
    ) -> bool {
        let smaller = self.size(profile.runtime_id).map_or(0.0, |size| self.smaller_units(size));
        (profile.outputs.iter())
            .any(|port| has_store_of(port.resource_runtime_id, smaller, market))
    }

    // The daily volume of the city's stores of `store`'s good smaller than it. O(sizes).
    fn smaller_units(&self, store: &StoreSize) -> f32 {
        (self.sizes.iter())
            .filter(|size| size.resource == store.resource && size.units < store.units)
            .map(|size| size.stores * size.units)
            .sum()
    }

    /// The size rule for a city filled without economic proofs (the populated test cities'
    /// setup, `ECON-32`): of one round of `spawns`, each lot's preferred asset, the stores of the
    /// largest size of their good are kept and counted first, then each smaller size in turn,
    /// a store kept only where [`Self::defers`] lets it open against the demand of `residents`
    /// (the population the setup admits) and the stores counted so far. Every other spawn is
    /// kept. With one size per good it returns at once, so such a fill is unchanged.
    /// `profile_of` resolves a spawn's asset. O(spawns × sizes); setup only.
    pub(crate) fn retain_filled_spawns<'a>(
        &mut self,
        catalog: &RuntimeEconomyCatalog,
        residents: u32,
        spawns: &mut Vec<DemandSpawnAction>,
        profile_of: impl Fn(&str) -> Option<&'a EconomyProfileRuntime>,
    ) {
        if !self.has_choice() {
            return;
        }
        let placed: Vec<_> = self
            .sizes
            .iter()
            .map(|size| (size.resource, size.stores * size.units))
            .collect();
        // The admitted population's home levels are not known here: it counts for what every
        // home buys only.
        let mut rates = super::snapshot::demand_sink_rates_by_resource(catalog);
        rates.retain(|&(resource, _)| catalog.home_class_min(resource) == 0);
        let mut market = OutputAbsorptionContext::from_resource_amounts(
            catalog.resource_count(),
            &placed,
            &rates,
            residents,
            &[],
        );
        // The store size of each spawn: its profile and rank, `None` for any other building.
        let stores: Vec<_> = spawns
            .iter()
            .map(|spawn| {
                profile_of(&spawn.asset_id)
                    .filter(|profile| self.size(profile.runtime_id).is_some())
                    .map(|profile| (profile, self.rank(profile.runtime_id)))
            })
            .collect();
        let smallest = stores.iter().flatten().map(|&(_, rank)| rank).max().unwrap_or(0);
        let mut keep = vec![true; spawns.len()];
        for rank in 0..=smallest {
            for (k, (profile, _)) in stores
                .iter()
                .enumerate()
                .filter_map(|(k, store)| store.filter(|&(_, r)| r == rank).map(|store| (k, store)))
            {
                if rank > 0 && self.defers(profile.runtime_id, &market) {
                    keep[k] = false;
                    continue;
                }
                market.reserve_candidate(profile);
                self.commit(profile.runtime_id, 1.0);
            }
        }
        let mut keep = keep.into_iter();
        spawns.retain(|_| keep.next().unwrap_or(true));
    }
}

/// The populated test cities' setup fill applies the store size rule (`ECON-32`) to one round of
/// commercial `spawns`, each lot's preferred asset, as [`StoreSizes::retain_filled_spawns`]
/// describes, with the sizes the zoned assets can build and the city's stores of each counted
/// first. A registry with one store size per good leaves the spawns untouched. Setup only:
/// O(assets × sizes + B/p + spawns × sizes) when a good has several sizes.
pub fn retain_setup_store_spawns(
    allocator: &BuildingAllocator,
    profiles: &ZoningProfileRegistry,
    catalog: &RuntimeEconomyCatalog,
    residents: u32,
    spawns: &mut Vec<DemandSpawnAction>,
) {
    let assets = allocator.collect_spawn_asset_candidates_by_profile(profiles, catalog);
    let mut sizes = StoreSizes::of_assets(&assets, catalog);
    if !sizes.has_choice() {
        return;
    }
    sizes.count_stores(allocator, std::iter::empty());
    sizes.retain_filled_spawns(catalog, residents, spawns, |asset| {
        candidate_economy_profile(allocator, catalog, asset)
    });
}

/// Applies recurring profitability and quoted working-capital valuation to a replacement.
#[allow(clippy::too_many_arguments)]
pub(super) fn replacement_market_covers_operation(
    profile: &EconomyProfileRuntime,
    catalog: &RuntimeEconomyCatalog,
    market: OutputMarket<'_>,
    prices: OperationPrices,
    exports: f32,
    building: &Building,
    paid_cargo: f64,
    supply: &mut impl super::supply::ProjectSupply,
) -> bool {
    let Some(costs) = project_operation_costs(
        profile,
        catalog,
        market,
        prices,
        exports,
        building.worker_count,
        &|_| true,
        supply,
    ) else {
        return false;
    };
    let capital = working_capital_assets_at_prices(
        building,
        profile,
        paid_cargo,
        |resource| supply.input_price(resource, catalog, prices),
        |resource| {
            if let Some(price) = supply.output_price(resource) {
                return price;
            }
            let output = profile
                .output_port(resource)
                .map_or(0.0, |port| profile.net_output_units_per_day(port));
            if output <= EPSILON {
                return 0.0;
            }
            let exports = if matches!(
                profile.kind,
                EconomyProfileRuntimeKind::Processor | EconomyProfileRuntimeKind::Producer
            ) {
                exports
            } else {
                0.0
            };
            market.attainable_revenue(
                resource,
                output,
                profile.unit_price_currency,
                catalog.unit_price_for_resource(resource).unwrap_or(0.0) * exports,
            ) / f64::from(output)
        },
    );
    supply.fund(profile, prices, costs, capital, market)
}

/// Evaluates one candidate against source-specific finite quotes without committing its claims.
/// The caller commits only after customer, workforce, and placement checks also succeed.
/// A candidate whose customers need a crew that is not `claimable` is refused before its inputs
/// are priced, with its crew left in `supply`.
pub(super) fn project_covers_operation(
    profile: &EconomyProfileRuntime,
    catalog: &RuntimeEconomyCatalog,
    market: OutputMarket<'_>,
    prices: OperationPrices,
    exports: f32,
    claimable: &dyn Fn(u32) -> bool,
    supply: &mut impl super::supply::ProjectSupply,
) -> bool {
    let capital = supply.startup_capital(profile, catalog, prices);
    project_operation_costs(
        profile, catalog, market, prices, exports, 0, claimable, supply,
    )
    .is_some_and(|costs| supply.fund(profile, prices, costs, capital, market))
}

// A planned operation's crew at `activity`, as its census will fund it: a sales store's
// includes its refill worker (`ECON-24`), any other rounds its activity up. O(1).
fn project_crew(profile: &EconomyProfileRuntime, activity: f32) -> u32 {
    if profile.kind == EconomyProfileRuntimeKind::Store {
        crate::simulation::economy::households::sales_store_crew(profile.worker_capacity, activity)
    } else {
        (profile.worker_capacity as f32 * activity).ceil() as u32
    }
}

#[allow(clippy::too_many_arguments)]
fn project_operation_costs(
    profile: &EconomyProfileRuntime,
    catalog: &RuntimeEconomyCatalog,
    market: OutputMarket<'_>,
    prices: OperationPrices,
    exports: f32,
    minimum_workers: u32,
    claimable: &dyn Fn(u32) -> bool,
    supply: &mut impl super::supply::ProjectSupply,
) -> Option<OperatingCosts> {
    // A replacement retains incumbents only within the target's physical job slots.
    let minimum_workers = minimum_workers.min(profile.worker_capacity);
    // A business whose full crew cannot be housed may plan for the crew that can (`DEM-02-C`,
    // `ECON-44`): it claims only the share of its output that crew makes, so the remaining
    // customers stay available to another business.
    let crew_cap = supply.crew_cap();
    let share = if crew_cap < profile.worker_capacity {
        crew_cap as f32 / profile.worker_capacity as f32
    } else {
        1.0
    };
    if let Some(customers) = supply.customers(profile, share, prices, exports, market) {
        let activity = customers.activity * share;
        let workers = project_crew(profile, activity);
        let workers = workers.max(minimum_workers).min(crew_cap);
        let plan = OperationPlan {
            workers,
            activity,
            area: 1.0,
        };
        supply.set_supported_plan(plan);
        // The inputs are the proof's costly part: suppliers searched along the roads.
        if workers == 0 || !claimable(workers) {
            return None;
        }
        let mut costs = OperatingCosts::for_plan_with_input_quotes(
            profile,
            plan,
            prices,
            |_, _| 0.0,
            |input| supply.quote(input, catalog, prices),
        );
        costs.freight += customers.export_freight;
        costs.working_capital += customers.export_freight;
        return (customers.revenue > costs.total()).then_some(costs);
    }
    market_operation_costs(
        profile,
        catalog,
        market,
        prices,
        exports,
        minimum_workers,
        |input| supply.quote(input, catalog, prices),
    )
}

/// Isolated tariff fixture; runtime project quotes also claim reachable customers.
#[cfg(test)]
pub(super) fn market_covers_operation_with_input_quotes(
    profile: &EconomyProfileRuntime,
    catalog: &RuntimeEconomyCatalog,
    market: OutputMarket<'_>,
    prices: OperationPrices,
    exports: f32,
    input_quote: impl FnMut(InputRequirement) -> InputSupplyCosts,
) -> bool {
    // Opening equity pays inventory and settlement timing; it never enters sales.
    market_operation_costs(profile, catalog, market, prices, exports, 0, input_quote).is_some_and(
        |costs| {
            f64::from(profile.zoned_startup_budget(catalog, prices.imports))
                >= costs.working_capital
        },
    )
}

fn market_operation_costs(
    profile: &EconomyProfileRuntime,
    catalog: &RuntimeEconomyCatalog,
    market: OutputMarket<'_>,
    prices: OperationPrices,
    exports: f32,
    minimum_workers: u32,
    input_quote: impl FnMut(InputRequirement) -> InputSupplyCosts,
) -> Option<OperatingCosts> {
    match profile.kind {
        EconomyProfileRuntimeKind::Store | EconomyProfileRuntimeKind::ServiceStore => {
            commercial_operation_in_market(profile, market, prices, minimum_workers, input_quote)
        }
        EconomyProfileRuntimeKind::Processor | EconomyProfileRuntimeKind::Producer => {
            industrial_operation_in_market(profile, catalog, market, prices, exports, input_quote)
        }
        _ => Some(OperatingCosts::default()),
    }
}

#[cfg(test)]
pub(super) fn commercial_market_covers_operation(
    profile: &EconomyProfileRuntime,
    catalog: &RuntimeEconomyCatalog,
    absorption: &OutputAbsorptionContext,
    prices: OperationPrices,
) -> bool {
    commercial_operation_in_market(profile, absorption.market(), prices, 0, |input| {
        input.imported(catalog, prices)
    })
    .is_some()
}

fn commercial_operation_in_market(
    profile: &EconomyProfileRuntime,
    absorption: OutputMarket<'_>,
    prices: OperationPrices,
    minimum_workers: u32,
    input_quote: impl FnMut(InputRequirement) -> InputSupplyCosts,
) -> Option<OperatingCosts> {
    if !matches!(
        profile.kind,
        EconomyProfileRuntimeKind::Store | EconomyProfileRuntimeKind::ServiceStore
    ) {
        return Some(OperatingCosts::default());
    }
    let workers = absorption.candidate_workers(profile).max(minimum_workers);
    if workers == 0 {
        return None;
    }
    let activity = profile
        .outputs
        .iter()
        .filter(|port| port.units_per_day > EPSILON)
        .map(|port| {
            (absorption.unmet_units(port.resource_runtime_id) / port.units_per_day).clamp(0.0, 1.0)
        })
        .fold(0.0, f32::max);
    let revenue: f64 = profile
        .outputs
        .iter()
        .map(|port| {
            f64::from(
                absorption
                    .unmet_units(port.resource_runtime_id)
                    .min(profile.net_output_units_per_day(port) * activity),
            ) * f64::from(profile.unit_price_currency)
        })
        .sum();
    let costs = OperatingCosts::for_plan_with_input_quotes(
        profile,
        OperationPlan {
            workers,
            activity,
            area: 1.0,
        },
        prices,
        |_, _| 0.0,
        input_quote,
    );
    (revenue > costs.total()).then_some(costs)
}

#[cfg(test)]
pub(super) fn industrial_market_covers_operation(
    profile: &EconomyProfileRuntime,
    catalog: &RuntimeEconomyCatalog,
    absorption: &OutputAbsorptionContext,
    prices: OperationPrices,
    exports: f32,
) -> bool {
    industrial_operation_in_market(
        profile,
        catalog,
        absorption.market(),
        prices,
        exports,
        |input| input.imported(catalog, prices),
    )
    .is_some()
}

fn industrial_operation_in_market(
    profile: &EconomyProfileRuntime,
    catalog: &RuntimeEconomyCatalog,
    absorption: OutputMarket<'_>,
    prices: OperationPrices,
    exports: f32,
    input_quote: impl FnMut(InputRequirement) -> InputSupplyCosts,
) -> Option<OperatingCosts> {
    if !matches!(
        profile.kind,
        EconomyProfileRuntimeKind::Processor | EconomyProfileRuntimeKind::Producer
    ) {
        return Some(OperatingCosts::default());
    }
    industrial_operation_for_plan(
        profile,
        catalog,
        absorption,
        OperationPlan {
            workers: profile.worker_capacity,
            activity: 1.0,
            area: 1.0,
        },
        prices,
        exports,
        input_quote,
    )
}

/// Reserves a placed explicit producer's full operation using its actual area and capital.
/// O(recipe ports² + source queries); no per-site storage or citywide lookup is needed.
#[allow(clippy::too_many_arguments)]
pub(super) fn constructing_area_covers_operation(
    building: &Building,
    profile: &EconomyProfileRuntime,
    catalog: &RuntimeEconomyCatalog,
    market: OutputMarket<'_>,
    prices: OperationPrices,
    exports: f32,
    paid_cargo: f64,
    supply: &mut impl super::supply::ProjectSupply,
) -> bool {
    let area =
        crate::simulation::economy::households::output_area_scale_for_building(building, profile);
    let workers = crate::simulation::economy::households::physical_worker_capacity_for_profile(
        building, profile,
    );
    if workers == 0 || area <= 0.0 {
        supply.set_supported_plan(OperationPlan {
            workers: 0,
            activity: 0.0,
            area,
        });
        return false;
    }
    let costs = if let Some(customers) = supply.customers(profile, area, prices, exports, market)
    {
        let workers = (workers as f32 * customers.activity).ceil() as u32;
        let plan = OperationPlan {
            workers,
            activity: customers.activity,
            area,
        };
        supply.set_supported_plan(plan);
        if workers == 0 {
            return false;
        }
        let mut costs = OperatingCosts::for_plan_with_input_quotes(
            profile,
            plan,
            prices,
            |_, _| 0.0,
            |input| supply.quote(input, catalog, prices),
        );
        costs.freight += customers.export_freight;
        costs.working_capital += customers.export_freight;
        (customers.revenue > costs.total()).then_some(costs)
    } else {
        supply.set_supported_plan(OperationPlan {
            workers,
            activity: 1.0,
            area,
        });
        industrial_operation_for_plan(
            profile,
            catalog,
            market,
            OperationPlan {
                workers,
                activity: 1.0,
                area,
            },
            prices,
            exports,
            |input| supply.quote(input, catalog, prices),
        )
    };
    let Some(costs) = costs else {
        return false;
    };
    let capital = working_capital_assets_at_prices(
        building,
        profile,
        paid_cargo,
        |resource| supply.input_price(resource, catalog, prices),
        |resource| {
            if let Some(price) = supply.output_price(resource) {
                return price;
            }
            let units = profile
                .output_port(resource)
                .map_or(0.0, |port| profile.net_output_units_per_day(port) * area);
            if units <= EPSILON {
                return 0.0;
            }
            market.attainable_revenue(
                resource,
                units,
                profile.unit_price_currency,
                catalog.unit_price_for_resource(resource).unwrap_or(0.0) * exports,
            ) / f64::from(units)
        },
    );
    supply.fund(profile, prices, costs, capital, market)
}

fn industrial_operation_for_plan(
    profile: &EconomyProfileRuntime,
    catalog: &RuntimeEconomyCatalog,
    absorption: OutputMarket<'_>,
    plan: OperationPlan,
    prices: OperationPrices,
    exports: f32,
    input_quote: impl FnMut(InputRequirement) -> InputSupplyCosts,
) -> Option<OperatingCosts> {
    let revenue: f64 = profile
        .outputs
        .iter()
        .map(|port| {
            absorption.attainable_revenue(
                port.resource_runtime_id,
                profile.net_output_units_per_day(port) * plan.area * plan.activity,
                profile.unit_price_currency,
                exports
                    * catalog
                        .unit_price_for_resource(port.resource_runtime_id)
                        .unwrap_or(0.0),
            )
        })
        .sum();
    let costs = OperatingCosts::for_plan_with_input_quotes(
        profile,
        plan,
        prices,
        |resource, units| {
            if absorption.export_expansion_available() {
                (units - absorption.unmet_units(resource)).max(0.0)
            } else {
                0.0
            }
        },
        input_quote,
    );
    (revenue > costs.total()).then_some(costs)
}

#[cfg(test)]
pub(super) fn nonresidential_passes_absorption_gate(
    allocator: &BuildingAllocator,
    catalog: &RuntimeEconomyCatalog,
    absorption: &OutputAbsorptionContext,
    asset_id: &str,
) -> bool {
    let Some(profile_id) = allocator.registry.economy_profile(asset_id) else {
        return false;
    };
    let Some(candidate_profile) = catalog.profile_for_id(profile_id) else {
        return false;
    };
    candidate_profile.outputs.iter().any(|port| {
        candidate_profile.net_output_units_per_day(port) > EPSILON
            && (absorption.unmet_units(port.resource_runtime_id) > EPSILON
                || (absorption.export_expansion_available()
                    && matches!(
                        candidate_profile.kind,
                        EconomyProfileRuntimeKind::Processor | EconomyProfileRuntimeKind::Producer
                    )))
    })
}

#[cfg(test)]
mod replacement_tests {
    use super::*;
    use crate::simulation::economy::definitions::load_runtime_economy_catalog;

    #[test]
    fn replacement_reuses_only_its_own_customers_without_mutating_rejected_quotes() {
        let catalog = load_runtime_economy_catalog().unwrap();
        let profile = catalog.profile_for_id("grocery_basic").unwrap();
        let port = &profile.outputs[0];
        let units = port.units_per_day;
        let mut market = OutputAbsorptionContext::from_resource_amounts(
            catalog.resource_count(),
            &[(port.resource_runtime_id, units * 1.5)],
            &[(port.resource_runtime_id, units * 1.75)],
            1,
            &[],
        );
        let before = market.placed_output_units_by_resource.clone();
        // This shop accounts for half a unit of capacity; its competitor owns the rest.
        for _ in 0..100 {
            let quote = market.replacement_market(profile, 0.5);
            assert_eq!(quote.unmet_units(port.resource_runtime_id), units * 0.75);
        }
        assert_eq!(market.placed_output_units_by_resource, before);
        market.reserve_replacement(profile, 0.5, profile);
        assert_eq!(market.unmet_units(port.resource_runtime_id), 0.0);
        assert_eq!(
            market
                .replacement_market(profile, 1.0)
                .unmet_units(port.resource_runtime_id),
            units * 0.75,
            "the next replacement cannot reuse the first one's new capacity"
        );
    }
}

#[cfg(test)]
mod store_size_tests {
    use super::*;
    use crate::simulation::economy::definitions::load_runtime_economy_catalog;

    // The shipped grocery and kiosk, `demand` units a day of household supplies, and `kiosks`
    // kiosks (`stores` placed beside them, counted at full output).
    fn city(demand: f32, kiosks: f32, groceries: f32) -> (StoreSizes, OutputAbsorptionContext, [u16; 2]) {
        let catalog = load_runtime_economy_catalog().unwrap();
        let grocery = catalog.profile_for_id("grocery_basic").unwrap();
        let kiosk = catalog.profile_for_id("grocery_kiosk").unwrap();
        let supplies = grocery.outputs[0].resource_runtime_id;
        let mut sizes = StoreSizes::default();
        sizes.add(kiosk);
        sizes.add(grocery);
        sizes.commit(kiosk.runtime_id, kiosks);
        sizes.commit(grocery.runtime_id, groceries);
        let placed = kiosks * 25.0 + groceries * 200.0;
        let context = OutputAbsorptionContext::from_resource_amounts(
            catalog.resource_count(),
            &[(supplies, placed)],
            &[(supplies, demand)],
            1,
            &[],
        );
        (sizes, context, [grocery.runtime_id, kiosk.runtime_id])
    }

    #[test]
    fn a_demand_that_fills_a_grocery_gets_a_grocery_and_no_kiosk() {
        let (sizes, market, [grocery, kiosk]) = city(150.0, 0.0, 0.0);
        assert!(sizes.has_choice());
        assert_eq!((sizes.rank(grocery), sizes.rank(kiosk)), (0, 1));
        assert!(!sizes.defers(grocery, &market));
        // A free kiosk lot is no reason: the demand waits for a grocery's lot.
        assert!(sizes.defers(kiosk, &market));
    }

    #[test]
    fn a_small_demand_gets_a_kiosk_and_no_grocery() {
        let (sizes, market, [grocery, kiosk]) = city(20.0, 0.0, 0.0);
        assert!(sizes.defers(grocery, &market));
        assert!(!sizes.defers(kiosk, &market));
        // Less than half a kiosk's volume opens neither.
        let (sizes, market, [grocery, kiosk]) = city(10.0, 0.0, 0.0);
        assert!(sizes.defers(grocery, &market) && sizes.defers(kiosk, &market));
    }

    #[test]
    fn kiosks_do_not_keep_a_grocery_from_opening() {
        // Four kiosks serve 100 of 110 units: 10 unmet, but the grocery's case ignores them.
        let (sizes, market, [grocery, kiosk]) = city(110.0, 4.0, 0.0);
        assert!(!sizes.defers(grocery, &market));
        assert!(sizes.defers(kiosk, &market));
        // A grocery already serving the town counts against a second grocery's case.
        let (sizes, market, [grocery, _]) = city(290.0, 0.0, 1.0);
        assert!(sizes.defers(grocery, &market));
    }

    // The populated cities' setup fill (`ECON-32`): one round of lots, each with its preferred
    // asset, counts the groceries first and keeps a kiosk only for the demand they leave.
    #[test]
    fn the_setup_fill_places_kiosks_only_for_demand_the_groceries_leave() {
        let catalog = load_runtime_economy_catalog().unwrap();
        let grocery = catalog.profile_for_id("grocery_basic").unwrap();
        let kiosk = catalog.profile_for_id("grocery_kiosk").unwrap();
        let supplies = grocery.outputs[0].resource_runtime_id;
        let rate = super::super::snapshot::demand_sink_rates_by_resource(&catalog)
            .into_iter()
            .find(|&(resource, _)| resource == supplies)
            .unwrap()
            .1;
        let profile_of = |asset: &str| match asset {
            "grocery" => Some(grocery),
            "kiosk" => Some(kiosk),
            _ => None,
        };
        let lots = ["kiosk", "grocery", "kiosk", "home", "kiosk"];
        let fill = |demand: f32, sizes: &mut StoreSizes| {
            let mut spawns: Vec<_> = lots
                .iter()
                .enumerate()
                .map(|(parcel_id, asset)| DemandSpawnAction {
                    parcel_id: crate::simulation::buildings::allocator::LandId::from_raw(
                        parcel_id as u64,
                    ),
                    asset_id: (*asset).to_owned(),
                })
                .collect();
            sizes.retain_filled_spawns(&catalog, (demand / rate) as u32, &mut spawns, profile_of);
            spawns.iter().map(|spawn| spawn.parcel_id.raw()).collect::<Vec<_>>()
        };
        let both = || {
            let mut sizes = StoreSizes::default();
            sizes.add(kiosk);
            sizes.add(grocery);
            sizes
        };
        // 250 kg: the grocery serves 200 and its case is not filled again (50 < 100); kiosks
        // open while 12.5 kg is left: two of the three, in lot order. The home is kept.
        assert_eq!(fill(250.0, &mut both()), [0, 1, 2, 3]);
        // 500 kg: the grocery leaves 300, a second grocery's case: no kiosk; the demand waits
        // for a grocery's lot.
        assert_eq!(fill(500.0, &mut both()), [1, 3]);
        // Kiosks the city has already count: two of them leave 0 of 250 kg.
        let mut sizes = both();
        sizes.commit(kiosk.runtime_id, 2.0);
        assert_eq!(fill(250.0, &mut sizes), [1, 3]);
        // One store size: the fill is untouched.
        let mut sizes = StoreSizes::default();
        sizes.add(grocery);
        assert_eq!(fill(0.0, &mut sizes), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn a_store_alone_for_its_good_never_defers() {
        let catalog = load_runtime_economy_catalog().unwrap();
        let grocery = catalog.profile_for_id("grocery_basic").unwrap();
        let mut sizes = StoreSizes::default();
        sizes.add(grocery);
        let market = OutputAbsorptionContext::from_resource_amounts(
            catalog.resource_count(),
            &[],
            &[(grocery.outputs[0].resource_runtime_id, 1.0)],
            1,
            &[],
        );
        assert!(!sizes.has_choice());
        assert!(!sizes.defers(grocery.runtime_id, &market));
        assert_eq!(sizes.rank(grocery.runtime_id), 0);
    }
}
