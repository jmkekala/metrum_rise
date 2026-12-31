// SPDX-License-Identifier: GPL-3.0-or-later

//! Food aid (`ECON-62`, `docs/economy.md#food-aid-econ-62`): the one test of who may come, what
//! the city offers, and the church a family's shopper goes to. The trip is the shopping trip of
//! `households/replenishment.rs` with the church as its goal; the family's own grocery holds the
//! basket until the city pays it at the church, where families are served one after another
//! (`households/food_aid_line.rs`). Nothing here runs on a tick: a family asks when its restock is
//! planned, and without a staffed church, or with the slider at 0, nobody does.

use std::cmp::Ordering;

use super::data::Household;
use super::food_aid_line::AidLines;
use super::metrics::{economy_profile_for_building, household_supply_unit_price, stock_days};
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::core::scheduler::{LATEST_PACED_MINUTES, LEVELER_REACH, spread_over};
use crate::simulation::core::time::MINUTES_PER_DAY;
use crate::simulation::economy::definitions::{FoodAidProfile, RuntimeEconomyCatalog};
use crate::simulation::economy::graveyards::Yard;

/// Pantry days under which a family without money may come.
pub(super) const NEED_PANTRY_DAYS: f32 = 1.5;
/// First minute of the day at which a shopper may leave for a church.
pub(super) const FIRST_DEPARTURE_MINUTE: u16 = 6 * 60;
// Minutes before the opening from which people gather in front of the church.
const GATHERING_MINUTES: u32 = 120;
// A morning's shopper is sent at the ask from which it leaves at most this many minutes later: the
// hour to the next ask and, on both sides, the quarter its departure may be levelled by.
const MORNING_AHEAD_MINUTES: u32 = LATEST_PACED_MINUTES + REACH;
const REACH: u32 = LEVELER_REACH as u32;

/// Reasons a family in need was not served ([`CityDayTotals::food_aid_unserved`]), in the order
/// no church, too far, line full, no food in the shops, no money in the treasury, nobody free.
///
/// [`CityDayTotals::food_aid_unserved`]: super::data::CityDayTotals::food_aid_unserved
pub(crate) const FOOD_AID_CAUSES: usize = 6;
/// No church can be reached before it closes, though nobody stood in line.
pub(crate) const UNSERVED_TOO_FAR: usize = 1;
/// A member could go now, but the line at every church in reach lasts until it closes.
pub(crate) const UNSERVED_LINE_FULL: usize = 2;
/// No grocery the family could use has food.
pub(crate) const UNSERVED_NO_FOOD: usize = 3;
/// The treasury was empty at the hand-out.
pub(crate) const UNSERVED_NO_MONEY: usize = 4;
/// A church is in reach now, but no adult or elder is free at home until it has served them.
pub(crate) const UNSERVED_NOBODY_FREE: usize = 5;

/// What a household keeps of its food aid. Saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HouseholdFoodAid {
    /// The church its shopper goes to for the basket reserved at its grocery, or `usize::MAX`.
    pub church: usize,
    /// The day it was last served.
    pub last_day: Option<u32>,
    /// Whether that shopper stands in the church's line. Saved with the line.
    pub in_line: bool,
}

impl Default for HouseholdFoodAid {
    fn default() -> Self {
        Self { church: usize::MAX, last_day: None, in_line: false }
    }
}

impl Household {
    /// Where its shopper is bound on the way out: the church of its food aid, else the store of
    /// its purchase.
    pub fn shopping_goal(&self) -> usize {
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
pub struct RestockTerms {
    /// VAT on what a household buys.
    pub household_vat_rate: f32,
    /// Days of food a visit to the food aid gives; 0 closes it.
    pub food_aid_days: u32,
    /// Whether the treasury holds any money to pay a basket.
    pub funded: bool,
}

#[cfg(any(test, feature = "test-support"))]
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

/// Households `building` serves in an hour by `aid` with its workers who are not ill (`CIV-04`); 0
/// is a closed service. O(1).
pub(super) fn serves_now(aid: &FoodAidProfile, building: &Building) -> u32 {
    aid.serves_per_hour(building.workers_present())
}

/// The food aid `building` hands out: its profile's while it stands and has a worker who is not
/// ill, else none. O(1).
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
        .filter(|aid| serves_now(aid, building) > 0)
}

/// A church as a family about to send its shopper finds it.
#[derive(Clone, Copy, Debug)]
pub(super) struct ChurchService {
    /// Its hours and the rate of a worker.
    pub(super) aid: FoodAidProfile,
    /// Families it serves in an hour with the workers it has; never 0.
    pub(super) an_hour: u32,
    /// Families to be served before this one: those in line and those on their way.
    pub(super) ahead: u32,
}

impl ChurchService {
    /// The service of the building `church` with the lines of `lines`; `None` where nobody hands
    /// anything out ([`staffed_food_aid`]). O(log churches).
    pub(super) fn of(
        church: usize,
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
        lines: &AidLines,
    ) -> Option<Self> {
        let building = allocator.buildings.get(church)?;
        let aid = staffed_food_aid(building, catalog)?;
        let an_hour = serves_now(&aid, building);
        Some(Self { aid, an_hour, ahead: lines.bound(church) })
    }

    /// The same church with nobody before this family.
    pub(super) fn without_line(self) -> Self {
        Self { ahead: 0, ..self }
    }

    /// The one test of time: the minute of the day at which a shopper arriving at minute
    /// `arrives` is served, estimated at minute `now`: its turn comes when it is there, the hand-out
    /// has begun and the families ahead are done, who take an interval each from now or the opening
    /// on; its own takes one more. `None` unless that is before the church closes. O(1).
    pub(super) fn served_at(&self, now: u32, arrives: u32) -> Option<u32> {
        let open = u32::from(self.aid.open_minute);
        let take = |families: u32| (families * MINUTES_PER_HOUR).div_ceil(self.an_hour);
        let turn = arrives.max(now.max(open) + take(self.ahead));
        let served = turn + take(1);
        (served < u32::from(self.aid.close_minute)).then_some(served)
    }

    /// The one rule of when the shopper of the family with the stable key `family` leaves for this
    /// church, `trip` minutes away, if the family asks at minute `asks`; `None` when it does not
    /// leave at this ask. On a `morning` it leaves at [`Self::morning_departure`], else within the
    /// hour, as for any purchase. O(1).
    pub(super) fn leaves(&self, asks: u16, trip: u32, family: u64, morning: bool) -> Option<Leaves> {
        if morning {
            let minute = self.morning_departure(asks, trip, family)?;
            (minute <= u32::from(asks) + MORNING_AHEAD_MINUTES)
                .then_some(Leaves { morning: Some(minute), latest: minute + REACH })
        } else {
            (asks >= FIRST_DEPARTURE_MINUTE)
                .then(|| Leaves { morning: None, latest: u32::from(asks) + LATEST_PACED_MINUTES })
        }
    }

    /// The minute at which that shopper leaves home to gather with the others: spread by the key so
    /// that it arrives, levelled by a quarter of an hour either way, within the two hours before
    /// the opening. One whose way is too long for that leaves as the day's first. An ask at `asks`
    /// too late for the family's minute gets one of those left; `None` with none left today. O(1).
    pub(super) fn morning_departure(&self, asks: u16, trip: u32, family: u64) -> Option<u32> {
        let open = u32::from(self.aid.open_minute);
        let day_begins = u32::from(FIRST_DEPARTURE_MINUTE) + REACH;
        let last = open.saturating_sub(REACH + 1 + trip).max(day_begins);
        let spread_from = |first: u32| {
            (first <= last).then(|| first + spread_over(family, u64::from(last + 1 - first)) as u32)
        };
        let soonest = u32::from(asks) + REACH + 1;
        let first = (open + REACH).saturating_sub(GATHERING_MINUTES + trip).max(day_begins);
        spread_from(first).filter(|&minute| minute >= soonest).or_else(|| spread_from(first.max(soonest)))
    }

    /// Whether the way of `trip` minutes is short enough for the day's first shopper. O(1).
    pub(super) fn in_reach(&self, trip: u32) -> bool {
        let leaves = u32::from(FIRST_DEPARTURE_MINUTE) + 2 * REACH;
        self.served_at(leaves, leaves + trip).is_some()
    }
}

/// When a shopper leaves for a church ([`ChurchService::leaves`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Leaves {
    /// The minute of the day of a morning's departure, before it is levelled; `None` for one that
    /// is paced within the hour as any purchase's.
    pub(super) morning: Option<u32>,
    /// The last minute at which it may leave.
    pub(super) latest: u32,
}

const MINUTES_PER_HOUR: u32 = 60;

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
    lines: &'a AidLines,
    /// Days of food a visit gives.
    pub(super) days: f32,
    unit_cost: f32,
    // Daily reviews failed in a row that cost a family its home.
    evicting_failures: u32,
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
        lines: &'a AidLines,
        evicting_failures: u32,
    ) -> Option<Self> {
        if terms.food_aid_days == 0 || !terms.funded || yards.is_empty() {
            return None;
        }
        let service = Self {
            yards,
            allocator,
            catalog,
            lines,
            days: terms.food_aid_days as f32,
            unit_cost: household_supply_unit_price(catalog) * (1.0 + terms.household_vat_rate),
            evicting_failures,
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

    /// Whether `household` cannot wait for the next morning: it would lose its home at its next
    /// daily review. At most one review lies before the next morning's basket is reserved, which
    /// counts as its food from then on, so a family without a failed review can wait. O(1).
    pub(super) fn is_urgent(&self, household: &Household) -> bool {
        household.stay_failure_days + 1 >= self.evicting_failures
    }

    // The staffed churches in building index order.
    fn churches(&self) -> impl Iterator<Item = (usize, ChurchService)> + '_ {
        self.yards.iter().filter_map(|&Yard { building, .. }| {
            let service = ChurchService::of(building, self.allocator, self.catalog, self.lines)?;
            Some((building, service))
        })
    }

    /// The staffed church nearest `home` after `last`, in order of straight-line distance, ties
    /// to the lower building index: `(squared distance, building)` and its service. O(yards x log
    /// churches).
    pub(super) fn next_church(
        &self,
        home: usize,
        last: Option<(f32, usize)>,
    ) -> Option<((f32, usize), ChurchService)> {
        let order = |a: &(f32, usize), b: &(f32, usize)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
        let buildings = &self.allocator.buildings;
        let from = &buildings[home];
        self.churches()
            .map(|(church, service)| {
                let to = &buildings[church];
                let line = (to.center_x - from.center_x, to.center_y - from.center_y);
                ((line.0 * line.0 + line.1 * line.1, church), service)
            })
            .filter(|(key, _)| last.is_none_or(|last| order(key, &last) == Ordering::Greater))
            .min_by(|(a, _), (b, _)| order(a, b))
    }
}
