// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared household economy metrics; the rules of one building are below, in `sim`.

use super::building_economy::utility_plant_operates;
use super::home_level::home_level_index;
use super::{Household, REPLENISHMENT_SHOPPING_RETURNING, REPLENISHMENT_SHOPPING_TO_STORE};
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::economy::definitions::{
    EconomyProfileRuntime, EconomyProfileRuntimeKind, HOME_LEVELS, ResourceRuntimeId,
    RuntimeEconomyCatalog, RuntimeEconomyTuning, RuntimeServiceNeed,
};
use crate::simulation::economy::reduction::ordered_fold;
use crate::simulation::zoning::ZoneType;
use rayon::prelude::*;

pub use metrum_rise_sim::simulation::economy::households::metrics::*;

pub(super) const ACTIVITY_CHUNK_SIZE: usize = 1024;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CommercialActivitySignal {
    pub(crate) household_supply_resource_runtime_id: ResourceRuntimeId,
    pub(crate) demand_units_per_day: f32,
}

/// Household-sized baskets financed by wages and the transfers the treasury pays, the
/// unemployment benefit while it lasts among them (`ECON-25`), or by savings that pay the
/// difference for `customer_savings_days` (`ECON-73`). Each family's desired category shares
/// scale together within its own budget. By home class: entry `c` counts homes of level `c + 1`
/// or higher.
/// O(households + profile ports), allocation-free. The ordered pass is deliberate: households
/// share a finite treasury in the same unemployment/pension/child-support order as settlement.
pub(crate) fn affordable_consumer_residents(
    households: &[Household],
    allocator: &BuildingAllocator,
    catalog: &RuntimeEconomyCatalog,
    tuning: &RuntimeEconomyTuning,
    policy: &crate::simulation::economy::fiscal::CityFiscalPolicy,
    treasury_balance: f64,
) -> [f64; HOME_LEVELS] {
    let terms = ConsumerBudgetTerms::new(catalog, tuning, policy);
    let mut treasury = treasury_balance.max(0.0);
    let mut equivalent_residents = [0.0; HOME_LEVELS];
    for household in households {
        terms.add_affordable_residents(
            household,
            allocator,
            policy,
            &mut treasury,
            &mut equivalent_residents,
        );
    }
    equivalent_residents
}

/// Catalog and policy terms of one consumer budget walk: the gross basket and the imported
/// utility bills. A rolling snapshot builds them per chunk and walks its households a chunk at
/// a time with its own running treasury (`SIM-02-I`). O(profile ports), allocation-free.
#[derive(Clone, Copy)]
pub(crate) struct ConsumerBudgetTerms {
    basket: [f64; HOME_LEVELS],
    base_utility: f32,
    member_utility: f32,
    savings_days: f64,
}

impl ConsumerBudgetTerms {
    /// Terms at the current catalog, tuning and policy.
    pub(crate) fn new(
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
        policy: &crate::simulation::economy::fiscal::CityFiscalPolicy,
    ) -> Self {
        let base_utility = household_daily_utility_allowance(catalog, tuning, 0.0)
            * tuning.owa_import_price_multiplier;
        let member_utility = household_daily_utility_allowance(catalog, tuning, 1.0)
            * tuning.owa_import_price_multiplier
            - base_utility;
        Self {
            basket: consumer_basket_cost(catalog, policy.household_vat_rate),
            base_utility,
            member_utility,
            savings_days: f64::from(tuning.households.customer_savings_days),
        }
    }

    /// Adds one household's residents whose basket its daily budget pays for to its home
    /// class and every class below, after it claims its transfers from `treasury` in settlement
    /// order. A household without members or a home adds none; its claims still draw on
    /// `treasury`. O(1).
    pub(crate) fn add_affordable_residents(
        &self,
        household: &Household,
        allocator: &BuildingAllocator,
        policy: &crate::simulation::economy::fiscal::CityFiscalPolicy,
        treasury: &mut f64,
        residents_by_class: &mut [f64; HOME_LEVELS],
    ) {
        let Some((home_class, spending)) = self.budget(household, allocator, policy, treasury)
        else {
            return;
        };
        let members = f64::from(household.member_count);
        let basket = self.basket[home_class];
        let affordable = if basket > 0.0 {
            (spending / basket).min(members)
        } else {
            members
        };
        for residents in &mut residents_by_class[..=home_class] {
            *residents += affordable;
        }
    }

    // One household's step of the walk: its transfer claims on `treasury`, then, when housed,
    // its goods budget including VAT: net wages and the transfers the walk pays it, the
    // unemployment benefit among them, less its bills. When that is short of its members' whole
    // basket and its cash, as it stands before those transfers, pays the gap for `savings_days`,
    // the budget is the whole basket (`ECON-73`): the family buys all of it at the till, and a
    // store staffed for less runs empty. The gap includes the bills the income leaves open.
    // Returned with the home's class.
    fn budget(
        &self,
        household: &Household,
        allocator: &BuildingAllocator,
        policy: &crate::simulation::economy::fiscal::CityFiscalPolicy,
        treasury: &mut f64,
    ) -> Option<(usize, f64)> {
        use crate::simulation::economy::fiscal::{daily_property_tax, tax_amount};
        if household.member_count == 0 {
            return None;
        }
        let housed = household_is_housed(household, allocator);
        let unemployed = household
            .adult_count
            .saturating_sub(household.employed_adults);
        // The unemployment benefit the walk pays is income while it lasts (`ECON-25`): a short
        // treasury pays less, and the budget counts what it pays.
        let unemployment =
            if housed && household.unemployment_days_elapsed < policy.unemployment_max_days {
                super::benefits::pay_transfer_claim(
                    treasury,
                    f32::from(unemployed) * policy.unemployment_benefit_per_adult_per_day.max(0.0),
                )
            } else {
                0.0
            };
        let pension = super::benefits::pay_transfer_claim(
            treasury,
            f32::from(household.elder_count) * policy.pension_per_elder_per_day.max(0.0),
        );
        let child_support = super::benefits::pay_transfer_claim(
            treasury,
            f32::from(household.child_count) * policy.child_support_per_child_per_day.max(0.0),
        );
        if !housed {
            return None;
        }
        let members = f64::from(household.member_count);
        let gross = household.gross_daily_wages.max(0.0);
        let income = f64::from(gross - tax_amount(gross, policy.income_tax_rate))
            + f64::from(unemployment)
            + f64::from(pension)
            + f64::from(child_support);
        let home = &allocator.buildings[household.home_building_id];
        let bills = f64::from(self.base_utility)
            + members * f64::from(self.member_utility)
            + f64::from(daily_property_tax(
                ZoneType::Residential,
                home.level,
                policy,
            ));
        let home_class = home_level_index(home.level);
        let left = income - bills;
        let basket = members * self.basket[home_class];
        let gap = basket - left;
        let saved = gap > 0.0 && f64::from(household.budget) >= self.savings_days * gap;
        Some((home_class, if saved { basket } else { left.max(0.0) }))
    }
}

/// Gross cost of one resident's authored daily consumer basket at catalog prices, by the class
/// of its home: a class's basket holds what homes of its level buy.
/// The value includes household VAT and excludes utilities and property taxes.
pub(crate) fn consumer_basket_cost(
    catalog: &RuntimeEconomyCatalog,
    vat: f32,
) -> [f64; HOME_LEVELS] {
    let mut baskets = [0.0_f64; HOME_LEVELS];
    for profile in catalog.all_profiles() {
        if profile.kind == EconomyProfileRuntimeKind::DemandSink {
            for input in &profile.inputs {
                let cost = f64::from(profile.consumption_rate_per_resident)
                    * f64::from(
                        catalog
                            .unit_price_for_resource(input.resource_runtime_id)
                            .unwrap_or(0.0),
                    );
                for basket in &mut baskets[home_level_index(profile.home_level_min)..] {
                    *basket += cost;
                }
            }
        }
    }
    baskets.map(|basket| basket * f64::from(1.0 + vat))
}

/// Visits each housed family's daily goods budget after taxes, utilities and property, for
/// the households in `range`. The callback receives household index, desired resident count, home
/// class and gross spending including VAT. The benefits the walk pays enter the budget, and savings
/// that pay the open part of the basket for `customer_savings_days` fill it up (`ECON-73`);
/// finite benefit claims draw on the walk's running `treasury` (start it at the balance clamped to
/// zero) in settlement's deterministic household order, so consecutive ranges visited in order
/// visit exactly what one walk over every household does, bit for bit (`SIM-02-K`).
/// O(range + profile ports), allocation-free.
#[allow(clippy::too_many_arguments)]
pub(crate) fn visit_consumer_budgets_in(
    households: &[Household],
    range: std::ops::Range<usize>,
    allocator: &BuildingAllocator,
    catalog: &RuntimeEconomyCatalog,
    tuning: &RuntimeEconomyTuning,
    policy: &crate::simulation::economy::fiscal::CityFiscalPolicy,
    treasury: &mut f64,
    mut visitor: impl FnMut(usize, u16, usize, f64),
) {
    let terms = ConsumerBudgetTerms::new(catalog, tuning, policy);
    let first = range.start;
    for (offset, household) in households[range].iter().enumerate() {
        if let Some((home_class, spending)) = terms.budget(household, allocator, policy, treasury)
        {
            visitor(first + offset, household.member_count, home_class, spending);
        }
    }
}

#[cfg(test)]
pub(crate) fn commercial_activity_signal_for_city(
    catalog: &RuntimeEconomyCatalog,
    households: &[Household],
    allocator: &BuildingAllocator,
) -> CommercialActivitySignal {
    let terms = CommercialActivityTerms::new(catalog);
    commercial_activity_sums_for_city(catalog, terms, households, allocator).signal(terms)
}

/// The sums of [`commercial_activity_signal_for_city`] in fixed parallel chunks and ordered
/// merges, households and buildings each in dense order. O(households + buildings).
pub(crate) fn commercial_activity_sums_for_city(
    catalog: &RuntimeEconomyCatalog,
    terms: CommercialActivityTerms,
    households: &[Household],
    allocator: &BuildingAllocator,
) -> CommercialActivitySums {
    let merge =
        |left: CommercialActivitySums, right: CommercialActivitySums| CommercialActivitySums {
            daily_consumption: left.daily_consumption + right.daily_consumption,
            stock_gap: left.stock_gap + right.stock_gap,
            retail_stock: left.retail_stock + right.retail_stock,
        };
    let housed = ordered_fold(
        households,
        ACTIVITY_CHUNK_SIZE,
        CommercialActivitySums::default,
        |sums, _, household| sums.add_household(terms, household, allocator),
        merge,
    );
    let retail = ordered_fold(
        &allocator.buildings,
        ACTIVITY_CHUNK_SIZE,
        CommercialActivitySums::default,
        |sums, _, building| sums.add_building(terms, catalog, building),
        merge,
    );
    CommercialActivitySums {
        retail_stock: retail.retail_stock,
        ..housed
    }
}

/// Catalog terms of the commercial activity signal, looked up once per fold.
#[derive(Clone, Copy)]
pub(crate) struct CommercialActivityTerms {
    stock_target_days: f32,
    household_supply: ResourceRuntimeId,
}

impl CommercialActivityTerms {
    /// The household demand profile's stock target and the household supply resource.
    pub(crate) fn new(catalog: &RuntimeEconomyCatalog) -> Self {
        Self {
            stock_target_days: household_demand_profile(catalog).stock_target_days,
            household_supply: household_supply_resource_runtime_id(catalog),
        }
    }
}

/// Sums behind [`commercial_activity_signal_for_city`], which a rolling snapshot folds entity
/// by entity (`SIM-02-I`): housed households' daily supply consumption and their stock gap net
/// of shoppers' reservations, and the household supplies stocked at operating sales-scaled
/// stores.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct CommercialActivitySums {
    pub(crate) daily_consumption: f32,
    pub(crate) stock_gap: f32,
    pub(crate) retail_stock: f32,
}

impl CommercialActivitySums {
    /// Adds a household; one without an operational home adds nothing. O(1).
    pub(crate) fn add_household(
        &mut self,
        terms: CommercialActivityTerms,
        household: &Household,
        allocator: &BuildingAllocator,
    ) {
        if !household_is_housed(household, allocator) {
            return;
        }
        let daily_consumption = household.member_count as f32 * household.consumption_rate.max(0.0);
        let target_stock = daily_consumption * terms.stock_target_days.max(0.0);
        let incoming = if matches!(
            household.replenishment_state,
            REPLENISHMENT_SHOPPING_TO_STORE | REPLENISHMENT_SHOPPING_RETURNING
        ) {
            household.reserved_amount.max(0.0)
        } else {
            0.0
        };
        let stock_gap = (target_stock - household.stock.max(0.0) - incoming).max(0.0);
        self.daily_consumption += daily_consumption;
        self.stock_gap += stock_gap;
    }

    /// Adds a building's household supplies when it is an operating sales-scaled store. O(1).
    pub(crate) fn add_building(
        &mut self,
        terms: CommercialActivityTerms,
        catalog: &RuntimeEconomyCatalog,
        building: &Building,
    ) {
        if building.broken
            || building.economy_broken
            || building.is_deserted
            || building.is_under_construction()
        {
            return;
        }
        let Some(profile) = economy_profile_for_building(catalog, building) else {
            return;
        };
        if !is_sales_scaled_commercial_store(building, profile) {
            return;
        }
        self.retail_stock += building.inventory_units(terms.household_supply);
    }

    /// Daily consumption plus the stock gap that retail stock does not cover, recovered over
    /// the stock target. O(1).
    pub(crate) fn signal(&self, terms: CommercialActivityTerms) -> CommercialActivitySignal {
        // A household shortage is not new production demand when its goods already
        // exist at a shop or in a shopper's reservation. Recover only the remaining gap.
        let demand_units_per_day = self.daily_consumption
            + (self.stock_gap - self.retail_stock).max(0.0) / terms.stock_target_days.max(1.0);
        CommercialActivitySignal {
            household_supply_resource_runtime_id: terms.household_supply,
            demand_units_per_day,
        }
    }
}

/// A business's daily need of one service (`ECON-41`): the authored need at full staffing scaled
/// by its staffed share of physical jobs, as the census scales staffed buyers' goods; 0 unless
/// the building is live. The census, the demand snapshot and the hourly pool read this one
/// value. O(1).
pub(crate) fn service_need_units_per_day(
    building: &Building,
    profile: &EconomyProfileRuntime,
    need: &RuntimeServiceNeed,
) -> f32 {
    if !crate::simulation::economy::hiring::live(building) {
        return 0.0;
    }
    let physical = physical_worker_capacity_for_profile(building, profile);
    need.units_per_day
        * (building.worker_count as f32 / physical.max(1) as f32).min(1.0)
        * output_area_scale_for_building(building, profile)
}

/// What the city's service funding is counted from: the electricity funding and, for the plants
/// staffed by load, the housed residents and the operating plants of each utility service.
#[derive(Clone, Copy, Debug)]
pub struct ServiceFundingBasis {
    electricity: f32,
    residents: u64,
    operating: [u64; UTILITY_SERVICES.len()],
}

impl ServiceFundingBasis {
    /// Counts the basis of one state of the city: one parallel pass over the buildings and, when
    /// a plant is staffed by load, one over the households. O(B + H), allocation-free.
    pub fn new(
        buildings: &[Building],
        households: &[Household],
        catalog: &RuntimeEconomyCatalog,
        electricity: f32,
    ) -> Self {
        // Main-thread funding changes reach here outside any pool (CODE-17).
        crate::thread_pools::install(|| {
            let (load_staffed, operating) = buildings
                .par_iter()
                .map(|building| {
                    let mut operating = [0; UTILITY_SERVICES.len()];
                    let service = load_staffed_service(catalog, building);
                    if let Some((service, profile)) = service {
                        operating[service] =
                            u64::from(utility_plant_operates(catalog, building, profile));
                    }
                    (service.is_some(), operating)
                })
                .reduce(
                    || (false, [0; UTILITY_SERVICES.len()]),
                    |left, right| {
                        (
                            left.0 || right.0,
                            std::array::from_fn(|service| left.1[service] + right.1[service]),
                        )
                    },
                );
            let residents = if load_staffed {
                households
                    .par_iter()
                    .filter(|household| household.home_building_id < buildings.len())
                    .map(|household| u64::from(household.member_count))
                    .sum()
            } else {
                0
            };
            Self {
                electricity,
                residents,
                operating,
            }
        })
    }

    /// `building`'s funding on this basis. A plant staffed by load serves an equal part of the
    /// housed residents with the operating plants of its service; one that does not operate yet
    /// counts itself, so it hires for the part it will take over. O(output and input ports).
    pub fn funding(
        &self,
        catalog: &RuntimeEconomyCatalog,
        building: &Building,
    ) -> ServiceFunding {
        let Some(profile) = catalog.profile_by_runtime_id(building.economy_profile_runtime_id)
        else {
            return ServiceFunding::Full;
        };
        if let Some(positions) = positions_for_people_served(building, profile) {
            return ServiceFunding::Positions(positions);
        }
        if profile.utility_service.as_deref() == Some(UTILITY_SERVICE_POWER) {
            return ServiceFunding::Share(effective_service_funding(
                building.service_funding_override,
                self.electricity,
            ));
        }
        let Some((service, profile)) = load_staffed_service(catalog, building) else {
            return ServiceFunding::Full;
        };
        let joins = u64::from(!utility_plant_operates(catalog, building, profile));
        ServiceFunding::Positions(load_staffed_positions(
            profile,
            profile.full_crew_residents.unwrap_or(1),
            self.residents,
            self.operating[service] + joins,
        ))
    }
}

// The service index and profile of a plant staffed by load; `None` for every other building. O(1).
fn load_staffed_service<'a>(
    catalog: &'a RuntimeEconomyCatalog,
    building: &Building,
) -> Option<(usize, &'a EconomyProfileRuntime)> {
    let profile = catalog.profile_by_runtime_id(building.economy_profile_runtime_id)?;
    profile.full_crew_residents?;
    let service = utility_service_index(profile.utility_service.as_deref())?;
    Some((service, profile))
}

/// Writes each building's service funding into `out` ([`ServiceFundingBasis::funding`]).
/// O(B + H), parallel, and allocation-free once `out` has grown.
pub fn write_service_funding_by_building(
    buildings: &[Building],
    households: &[Household],
    catalog: &RuntimeEconomyCatalog,
    city_electricity_funding: f32,
    out: &mut Vec<ServiceFunding>,
) {
    let basis =
        ServiceFundingBasis::new(buildings, households, catalog, city_electricity_funding);
    out.clear();
    out.resize(buildings.len(), ServiceFunding::Full);
    crate::thread_pools::install(|| {
        out.par_iter_mut()
            .zip(buildings)
            .for_each(|(value, building)| *value = basis.funding(catalog, building));
    });
}

/// Days of essentials household `household` can cover: its cash net of power arrears plus the
/// supplies it has paid for (its pantry and a shopper's paid basket, at the catalog price),
/// over its daily essential cost. Buying supplies turns cash into pantry at that price, so a
/// purchase leaves the reserve unchanged (`ECON-31`). O(1) over the small catalog.
pub fn household_reserve_days(
    catalog: &RuntimeEconomyCatalog,
    tuning: &RuntimeEconomyTuning,
    household: &Household,
) -> f32 {
    let members = household.member_count.max(1) as f32;
    let household_supply_resource = household_supply_resource_runtime_id(catalog);
    let supply_unit_price = household_supply_unit_price(catalog);
    let daily_supply_cost = members * household.consumption_rate.max(0.0) * supply_unit_price;
    let daily_cash_demand_sink_cost = members
        * demand_sink_cash_cost_per_resident_excluding_resource(catalog, household_supply_resource);
    let daily_utility_cost = household_daily_utility_allowance(catalog, tuning, members);
    let daily_essential_cost = daily_supply_cost + daily_cash_demand_sink_cost + daily_utility_cost;
    if daily_essential_cost <= 0.0 {
        0.0
    } else {
        let cash = (household.budget - household.power_arrears.total()).max(0.0);
        let paid_supplies =
            (household.stock + household.reserved_amount).max(0.0) * supply_unit_price;
        ((cash + paid_supplies) / daily_essential_cost).max(0.0)
    }
}

/// Whether a household with an independent adult or elder has an operational home.
pub fn household_is_housed(household: &Household, allocator: &BuildingAllocator) -> bool {
    household_has_independent_member(household)
        && household.home_building_id < allocator.buildings.len()
        && !allocator.buildings[household.home_building_id].broken
        && !allocator.buildings[household.home_building_id].economy_broken
        && !allocator.buildings[household.home_building_id].is_deserted
        && allocator.buildings[household.home_building_id].is_operational()
}

pub(super) fn household_has_independent_member(household: &Household) -> bool {
    household.adult_count > 0 || household.elder_count > 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::economy::definitions::load_runtime_economy_tuning;

    #[test]
    fn flat_size_capacity_counts_children_more_lightly_than_adults() {
        assert_eq!(
            candidate_immigrant_household_size_from_flat_size(65.5),
            Some(2)
        );
        assert_eq!(
            candidate_immigrant_household_size_from_flat_size(100.0),
            Some(4)
        );
    }

    #[test]
    fn flat_size_capacity_stays_bounded_for_large_homes() {
        assert_eq!(
            candidate_immigrant_household_size_from_flat_size(200.0),
            Some(MAX_STARTER_IMMIGRANT_HOUSEHOLD_SIZE)
        );
    }

    #[test]
    fn flat_size_capacity_rejects_missing_area() {
        assert_eq!(candidate_immigrant_household_size_from_flat_size(0.0), None);
        assert_eq!(candidate_immigrant_household_size_from_flat_size(1.0), None);
    }

    #[test]
    fn vacancy_candidate_uses_starter_mix_capped_by_flat_capacity() {
        assert_eq!(
            candidate_immigrant_household_size_for_vacancy(65.5, 0, 0),
            Some(1)
        );

        let mut saw_single = false;
        let mut saw_two_person = false;
        for home_building_id in 0..64 {
            let size = candidate_immigrant_household_size_for_vacancy(65.5, home_building_id, 0)
                .expect("starter flat admits a household");
            assert!(size <= 2);
            saw_single |= size == 1;
            saw_two_person |= size == 2;
        }

        assert!(saw_single);
        assert!(saw_two_person);
        assert_eq!(
            candidate_immigrant_household_size_for_vacancy(200.0, 14, 0),
            Some(MAX_STARTER_IMMIGRANT_HOUSEHOLD_SIZE)
        );
    }

    #[test]
    fn household_reserve_days_include_aggregate_service_cash_costs() {
        let catalog = crate::simulation::economy::definitions::load_runtime_economy_catalog()
            .expect("runtime economy catalog");
        let tuning = load_runtime_economy_tuning().expect("runtime economy tuning");
        let household_supply_resource = household_supply_resource_runtime_id(catalog.as_ref());
        let service_cost_per_resident = demand_sink_cash_cost_per_resident_excluding_resource(
            catalog.as_ref(),
            household_supply_resource,
        );
        assert!(service_cost_per_resident > 0.0);

        let household = Household {
            home_building_id: 0,
            power_arrears: Default::default(),
            budget: 1_000.0,
            stock: 0.0,
            member_count: 2,
            child_count: 0,
            adult_count: 2,
            employed_adults: 0,
            unemployed_schooled: [0; 2],
            gross_daily_wages: 0.0,
            shopping_has_car: false,
            elder_count: 0,
            consumption_rate: 1.0,
            stock_days: 0.0,
            replenishment_state: 0,
            cooldown_hours: 0,
            replenishment_failure_count: 0,
            reserved_store_building_id: usize::MAX,
            reserved_amount: 0.0,
            reserved_total_cost: 0.0,
            shopping_agent: crate::simulation::economy::agents::AgentHandle::NONE,
            shopping_timeout_hours_remaining: 0,
            supply_store: usize::MAX,
            stay_failure_days: 0,
            unhoused_days_elapsed: 0,
            replenishment_offset_hours: 0,
            unemployment_days_elapsed: 0,
            food_aid: Default::default(),
            happiness: Default::default(),
        };

        let expected_daily_cost = household.member_count as f32
            * (household_supply_unit_price(catalog.as_ref()) + service_cost_per_resident)
            + household_daily_utility_allowance(
                catalog.as_ref(),
                tuning.as_ref(),
                household.member_count as f32,
            );
        let reserve_days = household_reserve_days(catalog.as_ref(), tuning.as_ref(), &household);
        assert!((reserve_days - household.budget / expected_daily_cost).abs() < 0.001);
    }
}
