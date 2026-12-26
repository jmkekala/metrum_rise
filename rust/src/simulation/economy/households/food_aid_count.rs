// SPDX-License-Identifier: GPL-3.0-or-later

//! `ECON-62` measurement: how many families would need food aid. A diagnostic only: the game
//! never asks for these counts, they change nothing, are not saved and are no part of the
//! `SIM-02` day fingerprint. A tool that wants them starts a [`FoodAidWatch`] and reads the
//! counts once a day; without one, an eviction and a departure each cost a `None` test.

use serde::Serialize;

#[cfg(test)]
use super::data::Household;
use super::data::HouseholdSystem;
use super::food_aid::{NEED_PANTRY_DAYS, in_need};
use super::metrics::household_supply_unit_price;
use crate::simulation::economy::definitions::RuntimeEconomyCatalog;
use crate::simulation::economy::fiscal::CityFiscalPolicy;

/// The stricter pantry mark counted beside the service's own.
const LOW_PANTRY_DAYS: f32 = 1.0;

/// Households and the people in them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Tally {
    /// Households counted.
    pub(crate) households: u32,
    /// Members of those households.
    pub(crate) people: u32,
}

impl Tally {
    fn add(&mut self, members: u16) {
        self.households += 1;
        self.people += u32::from(members);
    }
}

/// The households at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct FoodAidState {
    /// Households with at least one member.
    pub(crate) households: Tally,
    /// Under 1.5 days of food in the pantry and less cash than one day of food costs.
    pub(crate) need: Tally,
    /// The same with under 1.0 day of food.
    pub(crate) need_under_one_day: Tally,
    /// At least one adult without work past the last day of unemployment benefit.
    pub(crate) benefit_ended: Tally,
    /// Households without a home.
    pub(crate) homeless: Tally,
    /// Households with at least one adult without work.
    pub(crate) jobless: Tally,
    /// The most days any of the `jobless` has counted towards the end of the benefit.
    pub(crate) jobless_most_days: u32,
    /// Of `need`: no worker, no pension and no unemployment benefit.
    pub(crate) need_no_income: Tally,
    /// Of `need`: every member retired.
    pub(crate) need_retired_only: Tally,
    /// Of `need`: at least one member at work.
    pub(crate) need_with_worker: Tally,
    /// Of `need`: without a home.
    pub(crate) need_homeless: Tally,
    /// Of `need`: children only.
    pub(crate) need_child_only: Tally,
    /// Of `need`: a basket is with a shopper or reserved for one (not in the pantry yet).
    pub(crate) need_basket_coming: Tally,
}

/// What happened since the watch started or was last taken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct FoodAidFlows {
    /// Households evicted by their housing review.
    pub(crate) evicted: Tally,
    /// Of `evicted`: served food aid within the last seven days, or its shopper on the way.
    pub(crate) evicted_served: Tally,
    /// Households that left the city.
    pub(crate) left: Tally,
    /// Of `left`: without a home.
    pub(crate) left_homeless: Tally,
    /// Of `left`: meeting the `need` test as they left.
    pub(crate) left_in_need: Tally,
}

/// The flows a tool asked for, with the price a day's food is judged at.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FoodAidWatch {
    /// One unit of household supplies with VAT.
    unit_cost: f32,
    flows: FoodAidFlows,
}

impl HouseholdSystem {
    /// Starts counting evictions and departures, from empty. O(1) over the small catalog.
    pub(crate) fn watch_food_aid(&mut self, catalog: &RuntimeEconomyCatalog, vat_rate: f32) {
        self.food_aid_watch = Some(FoodAidWatch {
            unit_cost: household_supply_unit_price(catalog) * (1.0 + vat_rate),
            flows: FoodAidFlows::default(),
        });
    }

    /// Whether a watch is running.
    pub(crate) fn food_aid_watched(&self) -> bool {
        self.food_aid_watch.is_some()
    }

    /// The flows counted so far, leaving the watch empty; `None` without a watch. O(1).
    pub(crate) fn take_food_aid_flows(&mut self) -> Option<FoodAidFlows> {
        self.food_aid_watch
            .as_mut()
            .map(|watch| std::mem::take(&mut watch.flows))
    }

    /// The flows counted so far; `None` without a watch.
    pub(crate) fn food_aid_flows(&self) -> Option<FoodAidFlows> {
        self.food_aid_watch.map(|watch| watch.flows)
    }

    // Household `household_id` was just evicted. O(1).
    pub(super) fn watch_eviction(&mut self, household_id: usize) {
        if let Some(watch) = &mut self.food_aid_watch {
            let household = &self.households[household_id];
            watch.flows.evicted.add(household.member_count);
            if household.food_aid.last_day.is_some() {
                watch.flows.evicted_served.add(household.member_count);
            }
        }
    }

    // The households `ids` are about to leave the city. O(ids).
    pub(super) fn watch_departures(&mut self, ids: &[usize], buildings: usize) {
        let Some(watch) = &mut self.food_aid_watch else {
            return;
        };
        for household in ids.iter().map(|&id| &self.households[id]) {
            let members = household.member_count;
            watch.flows.left.add(members);
            if household.home_building_id >= buildings {
                watch.flows.left_homeless.add(members);
            }
            if in_need(household, watch.unit_cost, NEED_PANTRY_DAYS) {
                watch.flows.left_in_need.add(members);
            }
        }
    }

    /// The households as they stand, in a city of `buildings`. O(households).
    pub(crate) fn food_aid_state(
        &self,
        buildings: usize,
        catalog: &RuntimeEconomyCatalog,
        policy: &CityFiscalPolicy,
    ) -> FoodAidState {
        let unit_cost =
            household_supply_unit_price(catalog) * (1.0 + policy.household_vat_rate);
        let mut state = FoodAidState::default();
        for household in &self.households {
            let members = household.member_count;
            if members == 0 {
                continue;
            }
            let homeless = household.home_building_id >= buildings;
            let unemployed = household.adult_count > household.employed_adults;
            let benefit_over = household.unemployment_days_elapsed >= policy.unemployment_max_days;
            state.households.add(members);
            if unemployed {
                state.jobless.add(members);
                state.jobless_most_days = state
                    .jobless_most_days
                    .max(household.unemployment_days_elapsed);
            }
            if unemployed && benefit_over {
                state.benefit_ended.add(members);
            }
            if homeless {
                state.homeless.add(members);
            }
            if !in_need(household, unit_cost, NEED_PANTRY_DAYS) {
                continue;
            }
            state.need.add(members);
            if in_need(household, unit_cost, LOW_PANTRY_DAYS) {
                state.need_under_one_day.add(members);
            }
            let worker = household.employed_adults > 0;
            let pension = household.elder_count > 0 && policy.pension_per_elder_per_day > 0.0;
            // A family without a home draws no benefit.
            let benefit = unemployed && !benefit_over && !homeless;
            if !worker && !pension && !benefit {
                state.need_no_income.add(members);
            }
            if household.elder_count == members {
                state.need_retired_only.add(members);
            }
            if worker {
                state.need_with_worker.add(members);
            }
            if homeless {
                state.need_homeless.add(members);
            }
            if household.child_count == members {
                state.need_child_only.add(members);
            }
            if household.reserved_amount > 0.0 {
                state.need_basket_coming.add(members);
            }
        }
        state
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::economy::agents::AgentHandle;
    use crate::simulation::economy::definitions::load_runtime_economy_catalog;

    fn family(adults: u16, children: u16, elders: u16) -> Household {
        Household {
            home_building_id: 0,
            power_arrears: Default::default(),
            budget: 0.0,
            stock: 0.0,
            member_count: adults + children + elders,
            child_count: children,
            adult_count: adults,
            employed_adults: 0,
            unemployed_schooled: [0; 2],
            gross_daily_wages: 0.0,
            shopping_has_car: false,
            elder_count: elders,
            consumption_rate: 1.0,
            stock_days: 0.0,
            replenishment_state: 0,
            cooldown_hours: 0,
            replenishment_failure_count: 0,
            reserved_store_building_id: usize::MAX,
            reserved_amount: 0.0,
            reserved_total_cost: 0.0,
            shopping_agent: AgentHandle::NONE,
            shopping_timeout_hours_remaining: 0,
            supply_store: usize::MAX,
            stay_failure_days: 0,
            unhoused_days_elapsed: 0,
            replenishment_offset_hours: 0,
            unemployment_days_elapsed: 0,
            food_aid: Default::default(),
        }
    }

    fn one(households: u32, people: u32) -> Tally {
        Tally { households, people }
    }

    #[test]
    fn counts_each_kind_of_family() {
        let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
        let policy = CityFiscalPolicy::default();
        let unit_cost = household_supply_unit_price(&catalog) * (1.0 + policy.household_vat_rate);

        // Jobless couple past the benefit, served before: needs aid, no income.
        let mut ended = family(2, 0, 0);
        ended.unemployment_days_elapsed = policy.unemployment_max_days;
        ended.food_aid.last_day = Some(3);
        // Jobless adult still on benefit, 1.2 days of food: needs aid, not under one day.
        let mut on_benefit = family(1, 0, 0);
        on_benefit.stock = 1.2;
        // Lone pensioner.
        let retired = family(0, 0, 1);
        // Worker with one child.
        let mut working = family(1, 1, 0);
        working.employed_adults = 1;
        // Homeless adult with a basket on the way.
        let mut homeless = family(1, 0, 0);
        homeless.home_building_id = usize::MAX;
        homeless.reserved_amount = 1.0;
        // Children alone.
        let children = family(0, 2, 0);
        // Not in need: cash for a day of food, or 1.5 days in the pantry.
        let mut rich = family(1, 0, 0);
        rich.budget = unit_cost;
        let mut stocked = family(1, 0, 0);
        stocked.stock = 1.5;

        let mut system = HouseholdSystem::new();
        system.households = vec![
            ended, on_benefit, retired, working, homeless, children, rich, stocked,
        ];
        let state = system.food_aid_state(1, &catalog, &policy);
        assert_eq!(state.households, one(8, 11));
        assert_eq!(state.need, one(6, 9));
        assert_eq!(state.need_under_one_day, one(5, 8));
        assert_eq!(state.benefit_ended, one(1, 2));
        assert_eq!(state.homeless, one(1, 1));
        // All but the pensioner, the worker and the children have an adult without work.
        assert_eq!(state.jobless, one(5, 6));
        assert_eq!(state.jobless_most_days, policy.unemployment_max_days);
        assert_eq!(state.need_no_income, one(3, 5));
        assert_eq!(state.need_retired_only, one(1, 1));
        assert_eq!(state.need_with_worker, one(1, 2));
        assert_eq!(state.need_homeless, one(1, 1));
        assert_eq!(state.need_child_only, one(1, 2));
        assert_eq!(state.need_basket_coming, one(1, 1));

        assert_eq!(system.take_food_aid_flows(), None);
        system.watch_food_aid(&catalog, policy.household_vat_rate);
        system.watch_eviction(0);
        system.watch_eviction(1);
        system.watch_departures(&[4, 6], 1);
        let flows = system.take_food_aid_flows().expect("watched");
        assert_eq!(flows.evicted, one(2, 3));
        assert_eq!(flows.evicted_served, one(1, 2));
        assert_eq!(flows.left, one(2, 2));
        assert_eq!(flows.left_homeless, one(1, 1));
        assert_eq!(flows.left_in_need, one(1, 1));
        assert_eq!(system.food_aid_flows(), Some(FoodAidFlows::default()));
    }
}
