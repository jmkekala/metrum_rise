// SPDX-License-Identifier: GPL-3.0-or-later

//! What the player reads about food aid (`ECON-62`, `docs/economy.md#food-aid-econ-62`): a
//! church's line, its day and why it hands nothing out, and whether a household is on food aid.
//! Reads only, for an open window.

use super::data::{Household, HouseholdSystem};
use super::destinations::store_sells_supplies;
use super::metrics::{economy_profile_for_building, household_supply_resource_runtime_id};
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::definitions::RuntimeEconomyCatalog;

/// Whether a church hands out food aid, or the first reason in this order why it does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FoodAidState {
    /// The policy slider stands at 0.
    ClosedByPolicy,
    /// Nobody works at the church.
    NoWorkers,
    /// The treasury holds nothing to pay a basket.
    NoMoney,
    /// No grocery of the city has food on its shelf.
    NoFood,
    /// None of the others: it hands out baskets in its hours.
    Open,
}

impl FoodAidState {
    /// The name the inspector chooses its words by.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::ClosedByPolicy => "closed_by_policy",
            Self::NoWorkers => "no_workers",
            Self::NoMoney => "no_money",
            Self::NoFood => "no_food",
            Self::Open => "open",
        }
    }
}

/// One church's food aid as its inspector shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FoodAidCard {
    /// Families standing in its line.
    pub(crate) in_line: u32,
    /// Families whose basket is reserved and whose shopper is not in the line yet: on the way, or
    /// about to leave.
    pub(crate) on_way: u32,
    /// Households served today at every church of the city: the day total, not kept by church.
    pub(crate) served_today: u32,
    /// Buildings of the city with the service, this one included.
    pub(crate) churches: u32,
    /// Minute of the day from which it hands out.
    pub(crate) open_minute: u16,
    /// Minute of the day at which it closes.
    pub(crate) close_minute: u16,
    /// Whether it hands out, and if not why.
    pub(crate) state: FoodAidState,
}

impl Household {
    /// The one rule of who is on food aid on `day` with the policy at `policy_days` days of food:
    /// its shopper is bound for a church, or its last basket is of today or one of the
    /// `policy_days - 1` days before, the days that basket is for. O(1).
    pub(crate) fn is_on_food_aid(&self, day: u32, policy_days: u32) -> bool {
        self.food_aid.church != usize::MAX
            || self.food_aid.last_day.is_some_and(|last| day.saturating_sub(last) < policy_days)
    }
}

impl HouseholdSystem {
    /// The food aid of `building` for its inspector; `None` for one without the service or out of
    /// use. `policy_days` is the slider and `treasury` the city's money. O(cemeteries), and in an
    /// open church the buildings up to the first grocery with food.
    pub(crate) fn food_aid_card(
        &self,
        building: usize,
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
        policy_days: u32,
        treasury: f64,
    ) -> Option<FoodAidCard> {
        let service = |building: usize| {
            let building = allocator.buildings.get(building)?;
            economy_profile_for_building(catalog, building)?.food_aid
        };
        let aid = service(building)?;
        let church = &allocator.buildings[building];
        if church.broken
            || church.economy_broken
            || church.is_deserted
            || church.is_under_construction()
        {
            return None;
        }
        let supplies = household_supply_resource_runtime_id(catalog);
        let state = if policy_days == 0 {
            FoodAidState::ClosedByPolicy
        } else if aid.serves_per_hour(church.worker_count) == 0 {
            FoodAidState::NoWorkers
        } else if treasury <= 0.0 {
            FoodAidState::NoMoney
        } else if !allocator.buildings.iter().any(|b| store_sells_supplies(catalog, b, supplies)) {
            FoodAidState::NoFood
        } else {
            FoodAidState::Open
        };
        let in_line = self.aid_lines.get(building).map_or(0, |line| line.line.len() as u32);
        let yards = self.graveyards.yards();
        Some(FoodAidCard {
            in_line,
            on_way: self.aid_lines.bound(building).saturating_sub(in_line),
            served_today: self.day_totals.food_aid_households,
            churches: yards.iter().filter(|yard| service(yard.building).is_some()).count() as u32,
            open_minute: aid.open_minute,
            close_minute: aid.close_minute,
            state,
        })
    }
}
