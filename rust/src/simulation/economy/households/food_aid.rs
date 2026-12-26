// SPDX-License-Identifier: GPL-3.0-or-later

//! Food aid (`ECON-62`, `docs/economy.md#food-aid-econ-62`): the one test of who may come, what
//! the city offers, and the church a family's shopper goes to. The trip is the shopping trip of
//! `households/replenishment.rs` with the church as its goal; the family's own grocery holds the
//! basket until the city pays it at the church. Nothing here runs on a tick: a family asks when
//! its restock is planned, and without a staffed church, or with the slider at 0, nobody does.

use std::cmp::Ordering;

use super::data::Household;
use super::metrics::{economy_profile_for_building, household_supply_unit_price, stock_days};
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::core::time::MINUTES_PER_DAY;
use crate::simulation::economy::definitions::{FoodAidProfile, RuntimeEconomyCatalog};
use crate::simulation::economy::graveyards::Yard;

/// Pantry days under which a family without money may come.
pub(super) const NEED_PANTRY_DAYS: f32 = 1.5;
/// First minute of the day at which a shopper may leave for a church.
pub(super) const FIRST_DEPARTURE_MINUTE: u16 = 6 * 60;

/// Reasons a family in need was not served ([`CityDayTotals::food_aid_unserved`]), in the order
/// no church, too far, line full, no food in the shops, no money in the treasury, nobody free.
///
/// [`CityDayTotals::food_aid_unserved`]: super::data::CityDayTotals::food_aid_unserved
pub(crate) const FOOD_AID_CAUSES: usize = 6;
/// No church can be reached before it closes.
pub(crate) const UNSERVED_TOO_FAR: usize = 1;
/// No grocery the family could use has food.
pub(crate) const UNSERVED_NO_FOOD: usize = 3;
/// The treasury was empty at the hand-out.
pub(crate) const UNSERVED_NO_MONEY: usize = 4;
/// A church is in reach now, but no adult or elder is free at home until it has served them.
pub(crate) const UNSERVED_NOBODY_FREE: usize = 5;

/// What a household keeps of its food aid. Saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HouseholdFoodAid {
    /// The church its shopper goes to for the basket reserved at its grocery, or `usize::MAX`.
    pub(crate) church: usize,
    /// The day it was last served.
    pub(crate) last_day: Option<u32>,
}

impl Default for HouseholdFoodAid {
    fn default() -> Self {
        Self { church: usize::MAX, last_day: None }
    }
}

impl Household {
    /// Where its shopper is bound on the way out: the church of its food aid, else the store of
    /// its purchase.
    pub(crate) fn shopping_goal(&self) -> usize {
        if self.food_aid.church == usize::MAX {
            self.reserved_store_building_id
        } else {
            self.food_aid.church
        }
    }

    /// Every building it names: home, reserved store, supply store and church.
    pub(super) fn building_refs(&self) -> [usize; 4] {
        [
            self.home_building_id,
            self.reserved_store_building_id,
            self.supply_store,
            self.food_aid.church,
        ]
    }

    /// [`Self::building_refs`] to change, for a remap.
    pub(super) fn building_refs_mut(&mut self) -> [&mut usize; 4] {
        [
            &mut self.home_building_id,
            &mut self.reserved_store_building_id,
            &mut self.supply_store,
            &mut self.food_aid.church,
        ]
    }
}

/// The city's terms for the restocks of one slot.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RestockTerms {
    /// VAT on what a household buys.
    pub(crate) household_vat_rate: f32,
    /// Days of food a visit to the food aid gives; 0 closes it.
    pub(crate) food_aid_days: u32,
    /// Whether the treasury holds any money to pay a basket.
    pub(crate) funded: bool,
}

#[cfg(test)]
impl From<f32> for RestockTerms {
    // Purchases at a VAT rate in a city without food aid.
    fn from(household_vat_rate: f32) -> Self {
        Self { household_vat_rate, food_aid_days: 0, funded: false }
    }
}

// Whether the family has less cash than one day of its food costs.
fn lacks_cash(household: &Household, unit_cost: f32) -> bool {
    household.budget < f32::from(household.member_count) * household.consumption_rate * unit_cost
}

/// The one test of who needs food aid: under `days` of food and less cash than one day of food
/// costs at `unit_cost`, one unit of supplies with VAT. O(1).
pub(super) fn in_need(household: &Household, unit_cost: f32, days: f32) -> bool {
    stock_days(household.stock, household.member_count, household.consumption_rate) < days
        && lacks_cash(household, unit_cost)
}

/// The food aid `building` hands out: its profile's while it stands and has a worker, else none.
/// O(1).
pub(super) fn staffed_food_aid(
    building: &Building,
    catalog: &RuntimeEconomyCatalog,
) -> Option<FoodAidProfile> {
    if building.broken
        || building.economy_broken
        || building.is_deserted
        || building.is_under_construction()
    {
        return None;
    }
    economy_profile_for_building(catalog, building)?
        .food_aid
        .filter(|aid| aid.serves_per_hour(building.worker_count) > 0)
}

/// Minutes of the day a trip of `seconds`, as the trip estimates count them, takes.
pub(super) fn trip_minutes(seconds: u16, seconds_per_day: f64) -> u32 {
    (f64::from(seconds) * f64::from(MINUTES_PER_DAY) / seconds_per_day).ceil() as u32
}

/// The service as one batch of restocks finds it.
#[derive(Clone, Copy)]
pub(super) struct FoodAidService<'a> {
    yards: &'a [Yard],
    allocator: &'a BuildingAllocator,
    catalog: &'a RuntimeEconomyCatalog,
    /// Days of food a visit gives.
    pub(super) days: f32,
    unit_cost: f32,
}

impl<'a> FoodAidService<'a> {
    /// The service on `terms`; `None` while the slider is at 0, the treasury is empty or no
    /// church has a worker, when every family shops as if there were none. O(yards), and O(1)
    /// with the slider at 0 or no yard.
    pub(super) fn open(
        terms: &RestockTerms,
        yards: &'a [Yard],
        allocator: &'a BuildingAllocator,
        catalog: &'a RuntimeEconomyCatalog,
    ) -> Option<Self> {
        if terms.food_aid_days == 0 || !terms.funded || yards.is_empty() {
            return None;
        }
        let service = Self {
            yards,
            allocator,
            catalog,
            days: terms.food_aid_days as f32,
            unit_cost: household_supply_unit_price(catalog) * (1.0 + terms.household_vat_rate),
        };
        service.churches().next().is_some().then_some(service)
    }

    /// Whether `household` may ever come: it lacks the money and someone in it can shop. O(1).
    pub(super) fn is_for(&self, household: &Household) -> bool {
        household.child_count < household.member_count && lacks_cash(household, self.unit_cost)
    }

    /// Whether `household` may come now ([`in_need`]). O(1).
    pub(super) fn needs(&self, household: &Household) -> bool {
        in_need(household, self.unit_cost, NEED_PANTRY_DAYS)
    }

    // The staffed churches in building index order.
    fn churches(&self) -> impl Iterator<Item = (usize, FoodAidProfile)> + '_ {
        self.yards.iter().filter_map(|yard| {
            let building = self.allocator.buildings.get(yard.building)?;
            Some((yard.building, staffed_food_aid(building, self.catalog)?))
        })
    }

    /// The staffed church nearest `home` after `last`, in order of straight-line distance, ties
    /// to the lower building index: `(squared distance, building)` and its hours. O(yards).
    pub(super) fn next_church(
        &self,
        home: usize,
        last: Option<(f32, usize)>,
    ) -> Option<((f32, usize), FoodAidProfile)> {
        let order = |a: &(f32, usize), b: &(f32, usize)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
        let buildings = &self.allocator.buildings;
        let from = &buildings[home];
        self.churches()
            .map(|(church, aid)| {
                let to = &buildings[church];
                let line = (to.center_x - from.center_x, to.center_y - from.center_y);
                ((line.0 * line.0 + line.1 * line.1, church), aid)
            })
            .filter(|(key, _)| last.is_none_or(|last| order(key, &last) == Ordering::Greater))
            .min_by(|(a, _), (b, _)| order(a, b))
    }
}
