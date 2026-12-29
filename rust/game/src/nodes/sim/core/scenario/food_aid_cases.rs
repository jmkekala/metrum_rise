// SPDX-License-Identifier: GPL-3.0-or-later

//! Food aid in a running town (`ECON-62`): the baskets from the shelf to the pantry and their
//! money, a treasury that runs dry, a family that can never come, what a shopper on its way meets,
//! a save on the way, and the town of 2,000 made for the service.

use super::balance_fixtures::assert_growth_continues_after_reload_into;
use super::cemetery_fixtures::{CHURCHYARD, churchyard, with_yards};
use super::*;
use crate::assets::asset::grave_row::fixtures::row_toml;
use crate::nodes::sim::core::PopulatedCity;
use crate::nodes::sim::core::schedule::SimEvent;
use crate::nodes::sim::core::trips::TripEvent;
use crate::nodes::sim::core::day_record::{
    day_fingerprint, food_aid_counts, semantic_fingerprint, watch_food_aid,
};
use crate::nodes::sim::core::populated_city::envelope_fixtures::{MoneyCheck, reference_violations};
use crate::simulation::core::handles::Handle;
use crate::simulation::core::scheduler::SLOTS_PER_MINUTE;
use crate::simulation::core::time::MINUTES_PER_DAY;
use crate::simulation::economy::agents::ages::{ELDER_AGE, age_on};
use crate::simulation::economy::agents::tick::agent_out_for_work;
use crate::simulation::economy::agents::{AgentHandle, TRANSIT_IN_BUILDING, age_group_can_shop};
use crate::simulation::economy::definitions::{
    EconomyProfileRuntimeKind, HOUSEHOLD_SUPPLY_RESOURCE_ID as SUPPLIES,
    load_runtime_economy_catalog, load_runtime_economy_tuning,
};
use crate::simulation::economy::households::{
    FoodAidCard, FoodAidState, Household, REPLENISHMENT_SHOPPING_RETURNING, REPLENISHMENT_SHOPPING_TO_STORE,
    household_is_housed, household_reserve_days,
};
use std::collections::{BTreeMap, HashMap};

mod drawing_fixtures;
mod drawing;
mod street;

// Registers a churchyard that hands out food aid.
fn register_church(core: &mut SimCore) {
    register_yard(core, churchyard(true));
}

// Registers `yard` as the churchyard that hands out food aid.
fn register_yard(core: &mut SimCore, mut yard: AssetManifest) {
    yard.building.as_mut().unwrap().economy_profile = Some("churchyard_basic".to_owned());
    let registry = &mut core.allocator.registry;
    registry.register("graves", row_toml(1).parse().unwrap(), String::new());
    registry.register("graves", yard, String::new());
    core.refresh_after_asset_registry();
}

fn aid_land() -> GrowthScenario {
    let mut town = GrowthScenario::starter_town();
    register_church(&mut town.core);
    town
}

// `aid_land` with two churches after ten days, as a day begins.
fn church_town() -> GrowthScenario {
    let mut town = with_yards(aid_land(), CHURCHYARD);
    town.run_days(10);
    let churches = &town.core.allocator.buildings[..2];
    assert!(churches.iter().any(|church| church.worker_count > 0), "no church has a worker");
    town
}

// `church_town` with no food and no money in any family.
fn poor_town() -> GrowthScenario {
    poor_town_from(0)
}

// `church_town` run to `minute` of the day, when every family loses its food and money.
fn poor_town_from(minute: u16) -> GrowthScenario {
    let mut town = church_town();
    while town.core.time.minute_of_day < minute {
        town.core.step_frame(FRAME_DT_S);
    }
    for household in &mut town.core.households.households {
        household.budget = 0.0;
        household.stock = 0.0;
        household.stock_days = 0.0;
    }
    town
}

fn shelf(core: &SimCore, store: Handle<crate::simulation::buildings::allocator::Building>) -> f32 {
    let supplies = load_runtime_economy_catalog()
        .unwrap()
        .resource_runtime_id_for_id(SUPPLIES)
        .unwrap();
    let store = core.allocator.building_handles.resolve(store).expect("the grocery stands");
    core.allocator.buildings[store].inventory_units(supplies)
}

// One shopper's basket as a frame begins.
struct Bound {
    family: Handle<Household>,
    // Else on its way home, with a basket or a purchase.
    bound_for_church: bool,
    church: usize,
    shopper: AgentHandle,
    // The shopper still waits at home for its paced departure.
    held: bool,
    amount: f32,
    stock: f32,
}

impl Bound {
    // Why family `hid`, bound for its church as the frame began, is not any more and has no
    // basket; `no_money` when the frame counted a hand-out the treasury could not pay.
    fn why_refused(&self, core: &SimCore, hid: usize, no_money: bool) -> &'static str {
        if core.households.households[hid].home_building_id == usize::MAX {
            return "lost its home";
        }
        let Some(agent) = core.agents.resolve_agent(self.shopper) else {
            return "no shopper";
        };
        let church = core.allocator.buildings.get(self.church);
        if church.is_none_or(|church| church.worker_count == 0) {
            "no worker at the church"
        } else if self.held {
            "turned back at its departure"
        } else if no_money {
            "no money"
        } else if core.agents.current_building[agent] != self.church {
            "timed out on its way"
        } else if core.fiscal_policy.food_aid_days == 0 {
            "the service closed"
        } else {
            "no grocery or no way home"
        }
    }
}

// Follows every food aid basket frame by frame.
#[derive(Default)]
struct Baskets {
    // Baskets handed out and not home yet.
    carried: HashMap<Handle<Household>, f32>,
    // Baskets that never came home.
    lost: Vec<(Handle<Household>, f32)>,
    handed: f64,
    delivered: f64,
    paid: f64,
    vat: f64,
    full: u32,
    cut: u32,
    refused: u32,
    // `refused` by cause.
    causes: BTreeMap<&'static str, u32>,
    people: u32,
    // Minute of the last hand-out by family, and the days between two of one family.
    last: HashMap<Handle<Household>, u64>,
    gaps: Vec<f64>,
    // Minutes in line of every family served that a frame saw waiting, and the longest line.
    waits: Vec<f64>,
    longest_line: usize,
    // What each day's lines were, all churches together.
    days: BTreeMap<u32, LineDay>,
}

// The lines of one day.
#[derive(Default)]
struct LineDay {
    longest: usize,
    // People in line as the hand-out begins.
    at_opening: Option<usize>,
    // Families served who came before the hand-out began, and the minute of the last of them.
    morning: u32,
    morning_gone: u16,
    first_served: Option<u16>,
    after_closing: u32,
    longest_wait: f64,
    // Shoppers who left home by the hour, and who came to a line or were served at once.
    departures: BTreeMap<u16, u32>,
    arrivals: BTreeMap<u16, u32>,
}

// The families of a line in order, with the slot each joined at.
type Waiting = Vec<(Handle<Household>, u64)>;

// Every church's line.
fn lines(core: &SimCore) -> Vec<(usize, Waiting)> {
    core.households.aid_lines.iter().map(|line| (line.church, line.line.iter().collect())).collect()
}

// The pending events that serve a line.
fn servings_pending(core: &SimCore) -> usize {
    let pending = core.events.pending();
    let serves = |event: &SimEvent| matches!(event, SimEvent::Trip(TripEvent::AidServe { .. }));
    pending.iter().filter(|timed| serves(&timed.event)).count()
}

// The minutes of the day between which the church of these towns hands out food.
fn church_hours() -> (u16, u16) {
    let catalog = load_runtime_economy_catalog().unwrap();
    let aid = catalog.profile_for_id("churchyard_basic").unwrap().food_aid.unwrap();
    (aid.open_minute, aid.close_minute)
}

impl LineDay {
    fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "longest": self.longest, "at_opening": self.at_opening, "from_morning": self.morning,
            "morning_gone": self.morning_gone, "first_served": self.first_served,
            "after_closing": self.after_closing, "longest_wait": self.longest_wait,
            "departures": self.departures, "arrivals": self.arrivals,
        })
    }
}

impl Baskets {
    fn families(&self) -> u32 {
        self.full + self.cut
    }

    // Families served from the line that stood as the hand-out began.
    fn served_from_mornings(&self) -> u32 {
        self.days.values().map(|day| day.morning).sum()
    }

    // Steps one frame of `core` and books what it did to the baskets under way: each hand-out at
    // the store's price with VAT, each delivery whole into the pantry.
    fn step(&mut self, core: &mut SimCore) {
        core.households.handles.register_appended(core.households.households.len());
        let bound: Vec<Bound> = (core.households.households.iter().enumerate())
            .filter(|(_, family)| {
                family.food_aid.church != usize::MAX
                    || family.replenishment_state == REPLENISHMENT_SHOPPING_RETURNING
            })
            .map(|(hid, family)| Bound {
                family: core.households.handles.handle(hid),
                bound_for_church: family.food_aid.church != usize::MAX,
                church: family.food_aid.church,
                shopper: family.shopping_agent,
                held: (core.agents.resolve_agent(family.shopping_agent))
                    .is_some_and(|agent| core.agents.departure_held(agent)),
                amount: family.reserved_amount,
                stock: family.stock,
            })
            .collect();
        let day = core.time.day_index;
        let (paid, vat) = (core.households.day_totals.food_aid, core.treasury.pending_household_vat);
        let unpaid = core.households.day_totals.food_aid_unserved[4];
        let waiting = lines(core);
        let from = core.time.minute_of_day;
        core.step_frame(FRAME_DT_S);
        let opens = church_hours().0;
        if from < opens && core.time.minute_of_day >= opens {
            let in_line = waiting.iter().map(|(_, line)| line.len()).sum();
            self.days.entry(day).or_default().at_opening = Some(in_line);
        }
        self.follow_lines(core, &waiting);
        let of_day = self.days.entry(day).or_default();
        of_day.longest =
            of_day.longest.max(lines(core).iter().map(|(_, line)| line.len()).max().unwrap_or(0));
        let closed = core.time.day_index != day;
        let totals = if closed {
            core.households.last_day_totals
        } else {
            core.households.day_totals
        };
        let paid = totals.food_aid - paid;
        self.paid += paid;
        let no_money = totals.food_aid_unserved[4] > unpaid;
        let mut kept = 0.0;
        for bound in bound {
            let Bound { family, bound_for_church, amount, stock, held, .. } = bound;
            let Some(hid) = core.households.handles.resolve(family) else {
                continue;
            };
            let now = &core.households.households[hid];
            let served = bound_for_church
                && now.food_aid.church == usize::MAX
                && now.replenishment_state == REPLENISHMENT_SHOPPING_RETURNING;
            let left = bound_for_church
                && held
                && (core.agents.resolve_agent(now.shopping_agent))
                    .is_some_and(|agent| !core.agents.departure_held(agent));
            let of_day = self.days.entry(day).or_default();
            if left {
                // The frame that reaches six o'clock begins at 359.
                let left_by = from.max(core.time.minute_of_day);
                assert!(left_by >= 360, "somebody leaves at {left_by}");
                *of_day.departures.entry(from / 60).or_default() += 1;
            }
            let joined = waiting.iter().flat_map(|(_, line)| line).find(|(waits, _)| *waits == family);
            if joined.is_none() && (served || bound_for_church && now.food_aid.in_line) {
                *of_day.arrivals.entry(from / 60).or_default() += 1;
            }
            if served {
                let (opens, closes) = church_hours();
                assert!(core.time.minute_of_day >= opens || from < 360, "a basket at {from}");
                of_day.first_served.get_or_insert(from);
                of_day.after_closing += u32::from(from >= closes);
                if let Some(&(_, joined)) = joined {
                    let slots = core.time.absolute_slot() - joined;
                    let wait = slots as f64 / SLOTS_PER_MINUTE as f64;
                    of_day.longest_wait = of_day.longest_wait.max(wait);
                    let came = (joined / SLOTS_PER_MINUTE % u64::from(MINUTES_PER_DAY)) as u16;
                    if came < opens {
                        of_day.morning += 1;
                        of_day.morning_gone = from;
                    }
                }
            }
            if let Some(&carried) = self.carried.get(&family) {
                if now.replenishment_state != REPLENISHMENT_SHOPPING_RETURNING {
                    let eaten = f32::from(now.member_count) * now.consumption_rate / 12.0;
                    if now.stock >= stock + carried - eaten {
                        self.delivered += f64::from(carried);
                    } else {
                        eprintln!(
                            "FOOD_AID_LOST family={hid} units={carried} home={} state={} minute={}",
                            now.home_building_id, now.replenishment_state, core.time.minute_of_day
                        );
                        self.lost.push((family, carried));
                    }
                    self.carried.remove(&family);
                }
            } else if now.food_aid.church != usize::MAX {
                assert_eq!(now.replenishment_state, REPLENISHMENT_SHOPPING_TO_STORE);
            } else if now.replenishment_state == REPLENISHMENT_SHOPPING_RETURNING
                && now.food_aid.last_day == Some(day)
                && now.reserved_total_cost == 0.0
            {
                kept += f64::from(now.reserved_amount);
                self.carried.insert(family, now.reserved_amount);
                *(if now.reserved_amount < amount { &mut self.cut } else { &mut self.full }) += 1;
                self.people += u32::from(now.member_count);
                let minute = core.time.absolute_slot() / SLOTS_PER_MINUTE;
                if let Some(before) = self.last.insert(family, minute) {
                    self.gaps.push((minute - before) as f64 / f64::from(MINUTES_PER_DAY));
                }
            } else if bound_for_church {
                self.refused += 1;
                *self.causes.entry(bound.why_refused(core, hid, no_money)).or_default() += 1;
            }
        }
        if kept > 0.0 {
            let price = unit_price(core);
            let rate = f64::from(core.fiscal_policy.household_vat_rate);
            assert!((paid - kept * price * (1.0 + rate)).abs() < 0.01, "{paid} for {kept}");
            self.handed += kept;
            let basket_vat = kept * price * rate;
            self.vat += basket_vat;
            if !closed {
                let rose = core.treasury.pending_household_vat - vat;
                assert!(rose > basket_vat - 0.01, "VAT rose {rose} for {basket_vat}");
            }
        } else {
            assert_eq!(paid, 0.0, "paid without a basket");
        }
    }

    // The lines after a frame that began with `waiting`: whoever was served stood before everyone
    // who still waits, and the lines agree with the families and have an event each.
    fn follow_lines(&mut self, core: &SimCore, waiting: &[(usize, Waiting)]) {
        let households = &core.households;
        households.aid_lines.assert_settled(&households.households, &households.handles);
        for (church, before) in waiting {
            let Some(line) = households.aid_lines.get(*church) else {
                continue;
            };
            self.longest_line = self.longest_line.max(line.line.len());
            let mut someone_waits = false;
            for &(family, joined) in before {
                if line.line.place(family).is_some() {
                    someone_waits = true;
                } else if households.handles.resolve(family).is_some_and(|hid| {
                    households.households[hid].replenishment_state == REPLENISHMENT_SHOPPING_RETURNING
                }) {
                    assert!(!someone_waits, "{family:?} was served before its turn");
                    let slots = core.time.absolute_slot() - joined;
                    self.waits.push(slots as f64 / SLOTS_PER_MINUTE as f64);
                }
            }
        }
    }

    fn until_midnight(&mut self, core: &mut SimCore) {
        let day = core.time.day_index;
        while core.time.day_index == day {
            self.step(core);
        }
    }

    // Everything handed out is in a pantry or on its way there.
    fn assert_all_delivered(&self) {
        let carried: f32 = self.carried.values().sum();
        let missing = self.handed - self.delivered - f64::from(carried);
        assert!(missing.abs() < 0.01, "{missing} units lost of {}", self.handed);
    }
}

// The price of a unit of food without VAT, the same in every grocery of the town.
fn unit_price(core: &SimCore) -> f64 {
    let catalog = load_runtime_economy_catalog().unwrap();
    let supplies = catalog.resource_runtime_id_for_id(SUPPLIES).unwrap();
    let mut prices = (core.allocator.buildings.iter())
        .filter_map(|store| catalog.profile_by_runtime_id(store.economy_profile_runtime_id))
        .filter(|profile| {
            profile.kind == EconomyProfileRuntimeKind::Store
                && profile.output_port(supplies).is_some()
        })
        .map(|profile| profile.unit_price_currency);
    let price = prices.next().expect("a grocery");
    assert!(prices.all(|other| other == price), "one price in every grocery");
    f64::from(price)
}

// The first family whose shopper has left for a church and is on the road.
fn until_a_shopper_walks(town: &mut GrowthScenario, baskets: &mut Baskets) -> usize {
    let day = town.day();
    loop {
        baskets.step(&mut town.core);
        assert_eq!(town.day(), day, "nobody went to a church");
        let core = &town.core;
        let walking = (0..core.households.households.len()).find(|&hid| {
            let family = &core.households.households[hid];
            family.food_aid.church != usize::MAX
                && (core.agents.resolve_agent(family.shopping_agent))
                    .is_some_and(|agent| core.agents.transit[agent] != TRANSIT_IN_BUILDING)
        });
        if let Some(hid) = walking {
            return hid;
        }
    }
}

fn residents(core: &SimCore) -> u32 {
    (core.households.households.iter()).map(|h| u32::from(h.member_count)).sum()
}

fn assert_sound(core: &SimCore) {
    let (violations, examples) = reference_violations(core, true);
    assert!(violations.is_empty(), "{violations:?} {examples:?}");
}

#[test]
fn families_without_food_or_money_are_served_at_a_church() {
    let mut town = poor_town();
    let mut money = MoneyCheck::new(&town.core);
    let mut baskets = Baskets::default();
    for _ in 0..3 {
        baskets.until_midnight(&mut town.core);
        let last = &town.core.households.last_day_totals;
        eprintln!(
            "FOOD_AID day={} families={} people={} paid={:.2} unserved={:?}",
            town.day() - 1, last.food_aid_households, last.food_aid_people, last.food_aid,
            last.food_aid_unserved
        );
        let entry = town.core.budget_history.back().unwrap();
        assert_eq!(entry.food_aid, last.food_aid, "the budget line");
        let parts = entry.unemployment_benefits + entry.pensions + entry.child_support;
        assert!((entry.benefits - parts - entry.food_aid).abs() < 0.01);
    }
    assert!(baskets.families() > 0 && baskets.people >= baskets.families());
    assert_eq!(baskets.cut, 0);
    baskets.assert_all_delivered();
    let (residual, _) = money.advance(&town.core);
    assert!(residual.abs() < 0.5, "{residual} appeared");
    assert_sound(&town.core);
}

// From 14:45 the morning is over, and a walk of up to 75 minutes still fits before the doors close,
// but not after the 75 minutes the paced departure may take: nobody is sent out to be turned back,
// and the families are served the next day.
#[test]
fn a_family_too_late_for_its_paced_departure_is_served_the_next_day() {
    let mut town = poor_town_from(14 * 60 + 45);
    let mut baskets = Baskets::default();
    let day = town.day();
    while town.day() == day {
        baskets.step(&mut town.core);
        let sent = town.core.households.households.iter()
            .any(|family| family.food_aid.church != usize::MAX);
        assert!(!sent, "a shopper sent at {}", town.core.time.minute_of_day);
    }
    baskets.until_midnight(&mut town.core);
    eprintln!("FOOD_AID_LATE families={} causes={:?}", baskets.families(), baskets.causes);
    assert!(baskets.families() > 0);
    assert_eq!(baskets.causes.get("turned back at its departure"), None);
}

// A shopper sent in time and held up on the road until the doors have closed gets its basket as it
// arrives and takes it home, also after midnight, hours before the doors open again. With the
// slider at 0 by then it comes home without one, and the basket is back on its shelf. It sets out
// after noon: a trip of the early morning would time out by then.
#[test]
fn a_shopper_who_comes_after_closing_is_served() {
    for (slider, after_midnight) in [(3.0, false), (3.0, true), (0.0, false)] {
        let mut town = poor_town_from(12 * 60);
        let mut money = MoneyCheck::new(&town.core);
        let mut baskets = Baskets::default();
        let hid = until_a_shopper_walks(&mut town, &mut baskets);
        let core = &mut town.core;
        let day = core.time.day_index;
        let family = core.households.handles.handle(hid);
        let household = &core.households.households[hid];
        let (church, shopper) = (household.food_aid.church, household.shopping_agent);
        let amount = household.reserved_amount;
        let store = core.allocator.building_handles.handle(household.reserved_store_building_id);
        let close = church_hours().1;
        while core.time.day_index == day && (after_midnight || core.time.minute_of_day < close) {
            let place = |core: &SimCore| {
                let agent = core.agents.resolve_agent(shopper).expect("the shopper lives");
                (agent, core.agents.current_lane_id[agent], core.agents.lane_distance[agent])
            };
            let (_, lane, at) = place(core);
            baskets.step(core);
            let (agent, now, _) = place(core);
            if now == lane && lane != usize::MAX {
                core.agents.lane_distance[agent] = at;
                core.agents.lane_bucket_snapshot_valid = false;
            }
            let hid = core.households.handles.resolve(family).expect("the family stays");
            assert_eq!(core.households.households[hid].food_aid.church, church, "still on its way");
            // The hold is longer than any delay its trip allows for.
            core.households.households[hid].shopping_timeout_hours_remaining = 9;
        }
        let hid = core.households.handles.resolve(family).expect("the family stays");
        let day = core.time.day_index;
        assert_eq!(core.time.minute_of_day < church_hours().0, after_midnight);
        assert!(core.fiscal_policy.set_value("food_aid_days", slider));
        let (families, paid, mut before) = (baskets.families(), baskets.paid, shelf(core, store));
        while core.households.households[hid].food_aid.church != usize::MAX {
            before = shelf(core, store);
            baskets.step(core);
            assert_eq!(core.time.day_index, day, "it never arrived");
        }
        let arrived = core.time.minute_of_day;
        assert!(!after_midnight || arrived < 360, "served at {arrived}");
        let household = &core.households.households[hid];
        let resolved = core.agents.resolve_agent(shopper).expect("the shopper lives");
        assert_eq!(core.agents.current_building[resolved], church, "it is at the church");
        if slider > 0.0 {
            assert_eq!(household.food_aid.last_day, Some(day));
            assert_eq!((baskets.families(), household.reserved_amount), (families + 1, amount));
            assert!(baskets.paid > paid);
        } else {
            assert_eq!(household.food_aid.last_day, None);
            assert_eq!((baskets.families(), baskets.paid), (families, paid));
            assert!((shelf(core, store) - before - amount).abs() < 1.0e-2);
        }
        // Home before midnight; one who works at night leaves again.
        let mut home_again = false;
        while core.time.day_index == day {
            baskets.step(core);
            let hid = core.households.handles.resolve(family).expect("the family stays");
            let agent = core.agents.resolve_agent(shopper).expect("the shopper lives");
            home_again |= core.agents.transit[agent] == TRANSIT_IN_BUILDING
                && core.agents.current_building[agent] == core.households.households[hid].home_building_id;
        }
        assert!(home_again, "home again");
        let hid = core.households.handles.resolve(family).expect("the family stays");
        let household = &core.households.households[hid];
        assert_ne!(household.replenishment_state, REPLENISHMENT_SHOPPING_RETURNING);
        eprintln!(
            "FOOD_AID_AFTER_CLOSING slider={slider} night={after_midnight} arrived={arrived} units={amount} causes={:?}",
            baskets.causes
        );
        baskets.assert_all_delivered();
        let (residual, _) = money.advance(core);
        assert!(residual.abs() < 0.5, "{residual} appeared");
        assert_sound(core);
    }
}

// A treasury with money for the largest basket and a half: baskets paid whole while it lasts, one cut to
// what was left with the rest back on its shelf, and nothing after it, never below 0. What it pays
// in a frame can hold the VAT that came back from the frame's hand-outs before.
#[test]
fn a_treasury_that_runs_dry_cuts_the_basket_and_never_owes() {
    let mut town = poor_town();
    let mut baskets = Baskets::default();
    let first = until_a_shopper_walks(&mut town, &mut baskets);
    let households = &town.core.households.households;
    assert!(households[first].reserved_amount > 0.0);
    let largest = (households.iter())
        .filter(|family| family.food_aid.church != usize::MAX)
        .fold(0.0_f32, |largest, family| largest.max(family.reserved_amount));
    let rate = f64::from(town.core.fiscal_policy.household_vat_rate);
    let held = 1.5 * f64::from(largest) * unit_price(&town.core) * (1.0 + rate);
    assert_eq!(baskets.families(), 0);
    let day = town.day();
    let mut shelves_checked = 0;
    // Taxes that came in within the frames that paid.
    let mut earned = 0.0;
    while town.day() == day {
        let core = &mut town.core;
        // Nothing else the city earns or pays that day.
        let left = (held - baskets.paid).max(0.0);
        core.treasury.balance = left;
        let paid = baskets.paid;
        let bound: Vec<_> = (core.households.households.iter())
            .filter(|family| family.food_aid.church != usize::MAX)
            .map(|family| {
                let store = core.allocator.building_handles.handle(family.reserved_store_building_id);
                (family.shopping_agent, store, shelf(core, store), family.reserved_amount)
            })
            .collect();
        let (cut, refused) = (baskets.cut, baskets.refused);
        let taxes = core.treasury.lifetime_tax_revenue;
        baskets.step(core);
        let taxes = core.treasury.lifetime_tax_revenue - taxes;
        if baskets.paid > paid {
            earned += taxes;
        }
        if baskets.cut + baskets.refused != cut + refused {
            for (shopper, store, before, amount) in bound {
                let left = (core.households.households.iter())
                    .find(|family| family.shopping_agent == shopper)
                    .map_or(0.0, |family| family.reserved_amount);
                if left < amount {
                    let rose = shelf(core, store) - before;
                    // Another purchase of the frame may take some of it again.
                    shelves_checked += u32::from((rose - (amount - left)).abs() < 1.0e-2);
                }
            }
        }
        assert!(baskets.paid - paid <= left + taxes + 0.01, "{} of {left} + {taxes}", baskets.paid - paid);
        assert!(baskets.paid == paid || town.core.treasury.balance >= 0.0);
    }
    eprintln!(
        "FOOD_AID_DRY held={held:.2} earned={earned:.2} paid={:.2} full={} cut={} refused={} shelves={shelves_checked}",
        baskets.paid, baskets.full, baskets.cut, baskets.refused
    );
    assert!(baskets.paid > held - 0.01 && baskets.paid < held + earned + 0.01);
    assert!(baskets.full >= 1 && baskets.cut >= 1 && baskets.refused >= 1);
    assert!(shelves_checked >= 1, "no basket seen back on its shelf");
    baskets.assert_all_delivered();
}

// With nothing in the treasury a city with the service runs as one without: nobody is paid or
// sent, and families without money lose their homes.
#[test]
fn an_empty_treasury_and_a_closed_service_change_nothing() {
    let run = |days: f32, funded: bool| {
        let mut town = poor_town();
        let core = &mut town.core;
        assert!(core.fiscal_policy.set_value("food_aid_days", days));
        watch_food_aid(core);
        let paupers: Vec<_> = (0..core.households.households.len())
            .step_by(7)
            .map(|hid| core.households.handles.handle(hid))
            .collect();
        let end = town.day() + 6;
        while town.day() < end {
            let core = &mut town.core;
            if !funded {
                // In debt deeper than the taxes of a frame.
                core.treasury.balance = -1.0e5;
            }
            for hid in paupers.iter().filter_map(|&family| core.households.handles.resolve(family)) {
                core.households.households[hid].budget = 0.0;
            }
            core.step_frame(FRAME_DT_S);
            let (today, last) = (&core.households.day_totals, &core.households.last_day_totals);
            assert_eq!((today.food_aid, last.food_aid), (0.0, 0.0));
            assert_eq!(today.food_aid_unserved, [0; 6]);
        }
        let flows = town.core.households.food_aid_flows().unwrap();
        let record = town.record();
        (day_fingerprint(&semantic_fingerprint(&town.core, &record)), flows)
    };
    let (closed, flows) = run(0.0, false);
    eprintln!("FOOD_AID_EMPTY {flows:?}");
    assert!(flows.evicted.households > 0, "somebody loses the home");
    assert_eq!((closed, flows), run(3.0, false));
    // A closed service in a city with money.
    run(0.0, true);
}

// A family whose adults work in the church's hours never waits for a basket it cannot fetch: with
// less cash than a day's food for ten days it buys as in a city without the service.
#[test]
fn a_family_at_work_in_the_churchs_hours_buys_what_it_can() {
    let run = |days: f32| {
        let mut town = church_town();
        let core = &mut town.core;
        assert!(core.fiscal_policy.set_value("food_aid_days", days));
        let catalog = load_runtime_economy_catalog().unwrap();
        let tuning = load_runtime_economy_tuning().unwrap();
        let clock = &tuning.operational_clock;
        let away = |core: &SimCore, hid: usize| {
            let mut adults = (core.agents.household_members(hid))
                .filter(|&member| age_group_can_shop(core.agents.age_group[member]));
            adults.all(|member| {
                core.agents.work_building[member] != core.agents.home_building[member]
                    && [540, 720, 959].into_iter().all(|minute| {
                        agent_out_for_work(
                            &core.agents, member, &core.allocator, clock, &catalog, minute,
                        )
                    })
            })
        };
        let end = core.time.day_index + 10;
        // Who turns 65 on the way stops working, and may come (`ECON-69`).
        let stays_at_work = |core: &SimCore, hid: usize| {
            core.agents.household_members(hid).all(|member| {
                age_on(core.agents.birth_day[member], end).is_some_and(|age| age < ELDER_AGE)
            })
        };
        let hid = (0..core.households.households.len())
            .filter(|&hid| away(core, hid) && stays_at_work(core, hid))
            .min_by_key(|&hid| core.households.households[hid].member_count)
            .expect("a family at work all day");
        let family = core.households.handles.handle(hid);
        let price = unit_price(core) as f32 * (1.0 + core.fiscal_policy.household_vat_rate);
        let (mut bought, mut hungry_frames) = (0.0_f64, 0_u32);
        while town.day() < end {
            let core = &mut town.core;
            let hid = core.households.handles.resolve(family).expect("the family stays");
            let household = &mut core.households.households[hid];
            let day_cost = f32::from(household.member_count) * household.consumption_rate * price;
            household.budget = household.budget.min(0.9 * day_cost);
            let before = household.stock;
            core.step_frame(FRAME_DT_S);
            let hid = core.households.handles.resolve(family).expect("the family stays");
            let household = &core.households.households[hid];
            bought += f64::from((household.stock - before).max(0.0));
            hungry_frames += u32::from(household.stock <= 0.0);
            assert_eq!(household.food_aid.church, usize::MAX);
            assert_eq!(core.households.day_totals.food_aid_households, 0, "another family came");
        }
        let hid = town.core.households.handles.resolve(family).unwrap();
        let members = town.core.households.households[hid].member_count;
        eprintln!("FOOD_AID_AT_WORK slider={days} members={members} bought={bought:.2} hungry={hungry_frames}");
        (members, bought, hungry_frames)
    };
    let without = run(0.0);
    assert!(without.1 > 0.0, "the family buys");
    assert_eq!(run(3.0), without);
}

// Bulldozes the church, then the grocery, of a shopper on its way: the basket is back on its
// shelf, or gone with it, no failure is counted, and no person, money or food is lost.
#[test]
fn a_church_or_grocery_removed_under_a_shopper_loses_nothing() {
    for church_goes in [true, false] {
        let mut town = poor_town();
        let mut baskets = Baskets::default();
        let hid = until_a_shopper_walks(&mut town, &mut baskets);
        let core = &mut town.core;
        let family = core.households.handles.handle(hid);
        let household = &core.households.households[hid];
        let (church, grocery) = (household.food_aid.church, household.reserved_store_building_id);
        let store = core.allocator.building_handles.handle(grocery);
        let failures = household.replenishment_failure_count;
        // Every basket the removal gives back to this shelf.
        let back: f32 = (core.households.households.iter())
            .filter(|h| h.food_aid.church == church && h.reserved_store_building_id == grocery)
            .map(|h| h.reserved_amount)
            .sum();
        let (people, before) = (residents(core), shelf(core, store));
        let mut money = MoneyCheck::new(core);
        assert!(core.bulldoze_building(if church_goes { church } else { grocery }));
        let hid = core.households.handles.resolve(family).unwrap();
        let household = &core.households.households[hid];
        assert_eq!(residents(core), people);
        assert_eq!(household.replenishment_failure_count, failures);
        if church_goes {
            assert_eq!(household.food_aid.church, usize::MAX);
            assert!((shelf(core, store) - before - back).abs() < 1.0e-2);
        } else {
            assert_eq!(household.reserved_amount, 0.0);
        }
        assert_sound(core);
        // What the bulldozer paid or refunded is the edit's own.
        money.advance(core);
        // Baskets of the grocery that went are nobody's; the watch starts again.
        let mut baskets = Baskets { carried: std::mem::take(&mut baskets.carried), ..Default::default() };
        baskets.handed = baskets.carried.values().map(|&units| f64::from(units)).sum();
        baskets.until_midnight(core);
        baskets.until_midnight(core);
        let served = core.households.handles.resolve(family)
            .and_then(|hid| core.households.households[hid].food_aid.last_day);
        eprintln!("FOOD_AID_REMOVED church={church_goes} served={served:?} families={}", baskets.families());
        baskets.assert_all_delivered();
        let (residual, _) = money.advance(core);
        assert!(residual.abs() < 0.5, "{residual} appeared");
        assert_sound(core);
    }
}

// Bulldozes the road under a shopper on its way to a church: one with no way home left gets no
// basket, and it stays on the shelf.
#[test]
fn a_road_cut_under_a_shopper_loses_nothing() {
    let mut town = poor_town();
    let mut baskets = Baskets::default();
    let (family, edge) = loop {
        let hid = until_a_shopper_walks(&mut town, &mut baskets);
        let core = &town.core;
        let household = &core.households.households[hid];
        let agent = core.agents.resolve_agent(household.shopping_agent).unwrap();
        let edge = core.agents.current_edge[agent];
        let ends = [
            household.home_building_id,
            household.food_aid.church,
            household.reserved_store_building_id,
        ];
        let stands_there = ends.iter().any(|&b| core.allocator.buildings[b].edge_idx == edge);
        if edge < core.region_graph.edge_count() && !stands_there {
            break (core.households.handles.handle(hid), edge);
        }
    };
    let core = &mut town.core;
    let people = residents(core);
    assert!(core.bulldoze_road_edge_for_test(edge));
    assert_eq!(residents(core), people);
    let mut money = MoneyCheck::new(core);
    let failures = |core: &SimCore| {
        let hid = core.households.handles.resolve(family)?;
        Some(core.households.households[hid].replenishment_failure_count)
    };
    eprintln!("FOOD_AID_CUT edge={edge} failures={:?}", failures(core));
    // Whoever carries a basket home as the road goes loses it with the way home, as any purchase.
    let carrying = baskets.carried.clone();
    baskets.until_midnight(core);
    baskets.until_midnight(core);
    let hid = core.households.handles.resolve(family).expect("the family stays");
    let household = &core.households.households[hid];
    eprintln!("FOOD_AID_CUT after: aid={:?} families={}", household.food_aid, baskets.families());
    assert_ne!(household.replenishment_state, REPLENISHMENT_SHOPPING_TO_STORE, "still on its way");
    for (family, units) in std::mem::take(&mut baskets.lost) {
        assert_eq!(carrying.get(&family), Some(&units), "a basket handed out after the cut is lost");
        baskets.handed -= f64::from(units);
    }
    baskets.assert_all_delivered();
    let (residual, _) = money.advance(core);
    assert!(residual.abs() < 0.5, "{residual} appeared");
    assert_sound(core);
}

// A town out of food: people gather in the two hours before the hand-out, the first basket is handed
// out as it begins, and most are served from the line that stands then. The others work in the
// morning, live too far away or are about to lose their homes.
#[test]
fn people_gather_from_eight_and_are_served_from_ten() {
    let mut town = poor_town();
    let mut baskets = Baskets::default();
    let day = town.day();
    baskets.until_midnight(&mut town.core);
    let of_day = &baskets.days[&day];
    eprintln!("FOOD_AID_MORNING served={} {}", baskets.families(), of_day.json());
    let in_hours = |hours: std::ops::Range<u16>| -> u32 {
        of_day.arrivals.iter().filter(|(hour, _)| hours.contains(hour)).map(|(_, &came)| came).sum()
    };
    // The plan counts the mean walk, so a quick walker or a rider may be there a little early.
    assert_eq!(in_hours(0..7), 0, "nobody comes long before the two hours");
    assert!(in_hours(7..8) * 20 <= in_hours(8..10), "only a few come before the two hours");
    assert!(in_hours(8..9) > 0 && in_hours(9..10) > 0);
    assert!(in_hours(8..10) * 2 > in_hours(0..24), "most come in the two hours before ten");
    assert!(of_day.first_served.is_some_and(|minute| (599..=601).contains(&minute)));
    assert!(of_day.at_opening >= Some(of_day.longest), "the line is longest as the hand-out begins");
    assert!(of_day.morning * 2 >= baskets.families());
}

// After the morning a family without work waits for the next one, whatever its pantry holds, unless
// it has failed a daily review and would lose its home at the next: that one goes the same day.
#[test]
fn only_a_family_about_to_lose_its_home_goes_after_the_morning() {
    let mut town = poor_town_from(10 * 60);
    let mut baskets = Baskets::default();
    let core = &mut town.core;
    let idle: Vec<_> = (0..core.households.households.len())
        .filter(|&hid| {
            let family = &core.households.households[hid];
            family.home_building_id != usize::MAX
                && family.adult_count + family.elder_count > 0
                && core.agents.household_members(hid)
                    .all(|member| core.agents.work_building[member] == usize::MAX)
        })
        .collect();
    let day = core.time.day_index;
    let mut sent = HashMap::new();
    for (i, &hid) in idle.iter().enumerate() {
        core.households.households[hid].stay_failure_days = (i % 2) as u32;
    }
    let idle: Vec<_> = idle.iter().map(|&hid| core.households.handles.handle(hid)).collect();
    while core.time.day_index < day + 2 {
        let of = |core: &SimCore, family| {
            let hid = core.households.handles.resolve(family)?;
            let household = &core.households.households[hid];
            Some((household.food_aid.church != usize::MAX, household.stay_failure_days))
        };
        let before: Vec<_> = idle.iter().map(|&family| of(core, family)).collect();
        baskets.step(core);
        for (&family, before) in idle.iter().zip(before) {
            if let (Some((false, failed)), Some((true, _))) = (before, of(core, family)) {
                let at = (core.time.day_index - day, core.time.minute_of_day);
                sent.entry(family).or_insert((at, failed));
            }
        }
    }
    let same_day = sent.values().filter(|((days, _), _)| *days == 0).count();
    eprintln!("FOOD_AID_URGENT idle={} sent={} same_day={same_day}", idle.len(), sent.len());
    assert!(same_day > 0 && same_day < sent.len());
    for ((days, minute), failed) in sent.values() {
        assert!(*days > 0 && *minute < 585 || *failed > 0, "sent at {minute}, {failed} failed");
    }
}

// The day records and the residents stay equal for 30 days, and the whole state for the first 3.
#[test]
fn a_town_saved_with_a_shopper_bound_for_a_church_continues_identically() {
    let mut town = poor_town();
    until_a_shopper_walks(&mut town, &mut Baskets::default());
    assert_growth_continues_after_reload_into(town, aid_land);
}

// The populated city's lot nearest the middle becomes a church, with the buildings beside it gone.
fn place_church(core: &mut SimCore) {
    place_church_near(core, (0.0, 0.0));
}

// As `place_church`, for the lot nearest `spot`.
fn place_church_near(core: &mut SimCore, spot: (f32, f32)) {
    register_church(core);
    let at = |core: &SimCore, i: usize| {
        let building = &core.allocator.buildings[i];
        (building.center_x, building.center_y)
    };
    let (x, z) = (0..core.allocator.buildings.len())
        .filter(|&i| core.allocator.buildings[i].asset_id.ends_with("small_lot"))
        .map(|i| at(core, i))
        .min_by(|a, b| {
            let far = |at: &(f32, f32)| (at.0 - spot.0).hypot(at.1 - spot.1);
            far(a).total_cmp(&far(b))
        })
        .expect("a lot");
    while let Some(building) = (0..core.allocator.buildings.len()).find(|&i| {
        let (bx, bz) = at(core, i);
        (bx - x).abs() < 36.0 && (bz - z).abs() < 18.0
    }) {
        assert!(core.bulldoze_building(building));
    }
    core.place_service_building_internal(CHURCHYARD, x, z)
        .unwrap_or_else(|error| panic!("church at ({x}, {z}): {error:?}"));
    core.publish_pending_building_site_changes();
}

// A city of 2,000 with a church near each of `spots`, as a day begins: no family has food or money
// and the groceries are full. Returns the churches.
fn poor_city(spots: &[(f32, f32)]) -> (SimCore, Vec<usize>) {
    let (mut core, _) = PopulatedCity::build(2_000).into_core();
    spots.iter().for_each(|&spot| place_church_near(&mut core, spot));
    for _ in 0..2 {
        let day = core.time.day_index;
        while core.time.day_index == day {
            core.step_frame(FRAME_DT_S);
        }
    }
    let catalog = load_runtime_economy_catalog().unwrap();
    let supplies = catalog.resource_runtime_id_for_id(SUPPLIES).unwrap();
    for store in &mut core.allocator.buildings {
        let sells = catalog
            .profile_by_runtime_id(store.economy_profile_runtime_id)
            .is_some_and(|profile| profile.output_port(supplies).is_some());
        if sells {
            store.add_inventory_units(supplies, 5_000.0);
        }
    }
    for household in &mut core.households.households {
        household.budget = 0.0;
        household.stock = 0.0;
        household.stock_days = 0.0;
    }
    let churches: Vec<_> = (0..core.allocator.buildings.len())
        .filter(|&i| core.allocator.buildings[i].asset_id == CHURCHYARD)
        .collect();
    assert_eq!(churches.len(), spots.len());
    for &church in &churches {
        assert_eq!(core.allocator.buildings[church].worker_count, 5, "a church is fully staffed");
    }
    (core, churches)
}

// Dismisses all but `crew` of the church's workers and lets it hire no more, for a frame.
fn keep_crew(core: &mut SimCore, church: usize, crew: u32) {
    while core.allocator.buildings[church].worker_count > crew {
        let worker = (0..core.agents.len())
            .find(|&agent| core.agents.work_building[agent] == church)
            .expect("a worker");
        let hid = core.agents.household_id[worker];
        core.households.dismiss_household_for_test(hid, &mut core.agents, &mut core.allocator);
    }
    core.allocator.buildings[church].funded_job_capacity = crew;
}

// The most families a church of `crew` workers may have to serve from its opening on.
fn full_line(crew: u32) -> u32 {
    6 * 12 * crew - 1
}

// A whole city out of food: the line forms before the doors open, the first is served as they do,
// every full hour serves 12 families a worker, in the order they came, and nobody is sent whose
// turn would come after closing. The one event of the church ends with its line.
#[test]
fn a_long_line_is_served_in_order_at_the_speed_of_its_workers() {
    for crew in [5, 3, 1] {
        let (mut core, churches) = poor_city(&[(0.0, 0.0)]);
        let church = churches[0];
        let mut baskets = Baskets::default();
        let day = core.time.day_index;
        // Of each hour whether somebody waited all the time, and the families served.
        let mut hours = BTreeMap::<u16, (bool, u32)>::new();
        let (mut most, mut line_full, mut sent) = (0, 0, 0);
        while core.time.day_index == day {
            keep_crew(&mut core, church, crew);
            let bound = core.households.aid_lines.bound(church);
            let (served, from) = (baskets.families(), core.time.minute_of_day);
            baskets.step(&mut core);
            let served = baskets.families() - served;
            let now = core.households.aid_lines.bound(church);
            if now + served > bound {
                sent += now + served - bound;
                // All of them take an interval each from the opening on.
                let begins = u32::from(from).max(600);
                assert!((960 - begins) * 12 * crew > now * 60, "{now} bound at {from}");
            }
            most = most.max(now);
            line_full = line_full.max(core.households.day_totals.food_aid_unserved[2]);
            let waiting = core.households.aid_lines.get(church).map_or(0, |line| line.line.len());
            assert_eq!(servings_pending(&core), usize::from(waiting > 0));
            if core.time.day_index == day {
                let hour = hours.entry(core.time.minute_of_day / 60).or_insert((true, 0));
                hour.0 &= waiting > 0;
                hour.1 += served;
            }
        }
        let longest = baskets.waits.iter().copied().fold(0.0, f64::max);
        eprintln!(
            "FOOD_AID_LINE crew={crew} sent={sent} served={} most_bound={most} of {} longest_line={} \
             longest_wait={longest:.1} line_full={line_full} causes={:?} hours={hours:?}",
            baskets.families(), full_line(crew), baskets.longest_line, baskets.causes
        );
        assert!(hours.iter().all(|(&hour, &(_, served))| hour >= 10 || served == 0));
        let full: Vec<_> = (hours.iter())
            .filter(|&(&hour, &(waiting, _))| hour >= 10 && waiting)
            .map(|(_, &(_, served))| served)
            .collect();
        assert!(full.len() >= 2, "a line of more than an hour");
        assert!(full.iter().all(|&served| served == 12 * crew), "{full:?}");
        assert!(most <= full_line(crew));
        assert!(line_full > 0, "the line stops the sending");
        baskets.assert_all_delivered();
        assert_sound(&core);
    }
}

// Two churches with a worker each: a family goes to the nearer one while its line allows it, else
// on to the other, and only when both are full nobody is sent and the line is the cause. A shift
// that begins before its turn at the nearer one sends a family on as well.
#[test]
fn a_family_goes_on_to_the_next_church_when_the_line_is_full() {
    let (mut core, churches) = poor_city(&[(-150.0, 0.0), (150.0, 0.0)]);
    let far = |core: &SimCore, home: usize, church: usize| {
        let at = |i: usize| (core.allocator.buildings[i].center_x, core.allocator.buildings[i].center_y);
        (at(home).0 - at(church).0).hypot(at(home).1 - at(church).1)
    };
    let mut baskets = Baskets::default();
    let day = core.time.day_index;
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let (mut passed_on, mut first_full) = (0, None);
    // Until the first servings: whoever is sent by then would be there before the doors open.
    while core.time.minute_of_day < 600 {
        churches.iter().for_each(|&church| keep_crew(&mut core, church, 1));
        let before: Vec<_> = core.households.households.iter().map(|h| h.food_aid.church).collect();
        baskets.step(&mut core);
        assert_eq!(core.time.day_index, day);
        let bound = |church| core.households.aid_lines.bound(church);
        for (hid, family) in core.households.households.iter().enumerate() {
            let church = family.food_aid.church;
            if church == usize::MAX || before.get(hid) == Some(&church) {
                continue;
            }
            let other = churches[usize::from(church == churches[0])];
            let home = family.home_building_id;
            if far(&core, home, other) < far(&core, home, church) {
                // On foot, 4 m a minute along the grid's streets, it would be served too late there.
                let on_foot = (1.42 * far(&core, home, other) + 200.0) / 4.0;
                let arrives = (390 + on_foot as u32).max(600);
                let served = arrives.max(600 + 5 * bound(other)) + 5;
                let works = |minute: u32| {
                    core.agents.household_members(hid).any(|member| {
                        let clock = &tuning.operational_clock;
                        let minute = minute as u16;
                        agent_out_for_work(&core.agents, member, &core.allocator, clock, &catalog, minute)
                    })
                };
                // For the line alone: without it the nearer one would do.
                passed_on += u32::from(served >= 960 && arrives + 5 < 960);
                assert!(
                    served >= 960 || (u32::from(core.time.minute_of_day)..=served).any(works),
                    "sent on past a line of {}, {on_foot} minutes away", bound(other)
                );
            }
        }
        if core.households.day_totals.food_aid_unserved[2] > 0 && first_full.is_none() {
            first_full = Some((core.time.minute_of_day, bound(churches[0]), bound(churches[1])));
        }
    }
    let most = churches.iter().map(|&church| core.households.aid_lines.bound(church)).collect::<Vec<_>>();
    eprintln!("FOOD_AID_NEXT passed_on={passed_on} first_full={first_full:?} at_opening={most:?}");
    assert!(passed_on > 0);
    assert!(most.iter().all(|&most| most <= full_line(1)));
    let (_, first, second) = first_full.expect("in the end both lines are too long");
    assert!(first > 0 && second > 0);
}

// Saved with a long line, families on their way and one worker, so that the line is served until
// after closing: the loaded city runs three days as the unbroken one, day by day.
#[test]
fn a_city_saved_with_a_line_continues_identically() {
    let (mut core, churches) = poor_city(&[(0.0, 0.0)]);
    let church = churches[0];
    let mut baskets = Baskets::default();
    while core.time.minute_of_day < 8 * 60 + 45 {
        baskets.step(&mut core);
    }
    // Four of five workers leave: the line of the morning lasts into the evening.
    while core.time.minute_of_day < 9 * 60 + 15 {
        keep_crew(&mut core, church, 1);
        baskets.step(&mut core);
    }
    // Somebody is on the way when the game is saved.
    let on_the_way = |core: &SimCore| {
        let line = core.households.aid_lines.get(church).unwrap();
        (line.line.len(), core.households.aid_lines.bound(church) as usize - line.line.len())
    };
    while on_the_way(&core).1 == 0 {
        assert!(core.time.minute_of_day < 600, "nobody on the way before the hand-out");
        keep_crew(&mut core, church, 1);
        baskets.step(&mut core);
    }
    let (in_line, coming) = on_the_way(&core);
    let at = core.time.minute_of_day;
    assert!(in_line > 0 && servings_pending(&core) == 1);
    assert!(at < 600 && baskets.families() == 0, "the line stands before the hand-out");
    let path = std::env::temp_dir().join(format!("metrum-aid-line-{}.sqlite", std::process::id()));
    core.save_game_internal(path.to_str().unwrap(), None).unwrap();
    let (mut loaded, _) = PopulatedCity::build(2_000).into_core();
    register_church(&mut loaded);
    loaded.load_game_internal(path.to_str().unwrap()).unwrap();
    std::fs::remove_file(path).unwrap();
    loaded.time.speed_multiplier = core.time.speed_multiplier;
    assert_eq!(loaded.households.aid_lines, core.households.aid_lines);
    let mut late = 0;
    let state = |core: &SimCore| {
        let record = PopulatedCity::record_of(core, 0);
        let totals = core.households.last_day_totals;
        (
            semantic_fingerprint(core, &record),
            core.households.aid_lines.clone(),
            (totals.food_aid.to_bits(), totals.food_aid_households, totals.food_aid_unserved),
        )
    };
    for days in 1..=3 {
        let day = core.time.day_index;
        while core.time.day_index == day {
            let served = core.households.day_totals.food_aid_households;
            for core in [&mut core, &mut loaded] {
                if days == 1 {
                    keep_crew(core, church, 1);
                }
                core.step_frame(FRAME_DT_S);
            }
            if core.time.day_index == day && core.time.minute_of_day >= 960 {
                late += core.households.day_totals.food_aid_households - served;
            }
            assert_eq!(loaded.households.aid_lines, core.households.aid_lines);
        }
        assert_eq!(state(&loaded), state(&core), "day {days} after the load");
        eprintln!(
            "FOOD_AID_SAVED at={at} in_line={in_line} coming={coming} day={days} late={late} fingerprint={}",
            day_fingerprint(&state(&core).0)
        );
    }
    assert!(late > 0, "nobody was served after closing");
}

// The worst case of a served family (`ECON-62`): without income or cash, it falls under 1.5 days of
// food just after the last ask of a morning, is sent the next morning, at most a day after that ask,
// is served as the last one near closing and brings its basket home as late as the longest way
// allows, 568 minutes on. Whatever minute the daily reviews fall on, at most one of them finds the
// reserve under the mark: it is there for less than a day, as the basket counts once it is reserved.
#[test]
fn the_longest_wait_for_food_aid_keeps_the_home() {
    const LONGEST_WAY: u64 = 568;
    // First and last minute of something.
    type Span = Option<(u64, u64)>;
    let extend = |span: &mut Span, now: u64| *span = Some((span.map_or(now, |(first, _)| first), now));
    let minutes = |span: Span| span.map_or(0, |(first, last)| last - first);
    #[derive(Clone, Copy, Debug, Default)]
    struct Course {
        members: u16,
        // The reserve under the mark, and the pantry empty.
        low: Span,
        hungry: Span,
        sent: Option<u64>,
        served: Option<u64>,
        home: Option<u64>,
        // Daily reviews failed in a row.
        failed: u32,
    }
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let mark = tuning.households.residential_stay_min_reserve_days_by_level[0];
    let mut town = church_town();
    let core = &mut town.core;
    // Nobody can come any more in the two hours before the hand-out.
    while core.time.minute_of_day < 585 {
        core.step_frame(FRAME_DT_S);
    }
    let minute = |core: &SimCore| core.time.absolute_slot() / SLOTS_PER_MINUTE;
    let start = minute(core);
    let mut courses: Vec<(Handle<Household>, Course)> = Vec::new();
    for members in 1..=6 {
        let hid = (0..core.households.households.len()).find(|&hid| {
            let family = &core.households.households[hid];
            let level = core.allocator.buildings.get(family.home_building_id).map(|home| home.level);
            family.member_count == members
                && family.adult_count > 0
                && family.elder_count == 0
                && family.reserved_amount == 0.0
                && level == Some(1)
        });
        if let Some(hid) = hid {
            let family = &mut core.households.households[hid];
            family.stock = 1.5 * f32::from(members) * family.consumption_rate;
            family.stay_failure_days = 0;
            let course = Course { members, ..Default::default() };
            courses.push((core.households.handles.handle(hid), course));
        }
    }
    assert!(courses.len() >= 2, "families of different sizes");
    while courses.iter().any(|(_, course)| course.home.is_none()) {
        let now = minute(core);
        assert!(now < start + 3 * u64::from(MINUTES_PER_DAY), "{courses:?}");
        let mut held = Vec::new();
        for (family, course) in &courses {
            let hid = core.households.handles.resolve(*family).expect("the family stays");
            core.households.dismiss_household_for_test(hid, &mut core.agents, &mut core.allocator);
            let household = &mut core.households.households[hid];
            household.budget = 0.0;
            household.unemployment_days_elapsed = core.fiscal_policy.unemployment_max_days;
            // Held on its lane until near closing, and as long as the way takes on its way back,
            // within the time a way of that length is given.
            let on_its_way = match course.served {
                None => core.time.minute_of_day < 955,
                Some(served) => now < served + LONGEST_WAY,
            };
            if on_its_way && let Some(agent) = core.agents.resolve_agent(household.shopping_agent) {
                household.shopping_timeout_hours_remaining = 9;
                let place = (core.agents.current_lane_id[agent], core.agents.lane_distance[agent]);
                held.push((household.shopping_agent, place));
            }
        }
        core.step_frame(FRAME_DT_S);
        for (shopper, (lane, at)) in held {
            let agent = core.agents.resolve_agent(shopper).expect("the shopper lives");
            if lane != usize::MAX && core.agents.current_lane_id[agent] == lane {
                core.agents.lane_distance[agent] = at;
                core.agents.lane_bucket_snapshot_valid = false;
            }
        }
        let now = minute(core);
        for (family, course) in &mut courses {
            let hid = core.households.handles.resolve(*family).expect("the family stays");
            let household = &core.households.households[hid];
            assert_ne!(household.home_building_id, usize::MAX, "a home lost: {course:?}");
            course.failed = course.failed.max(household.stay_failure_days);
            if course.home.is_some() {
                continue;
            }
            if household_reserve_days(&catalog, &tuning, household) < mark {
                extend(&mut course.low, now);
            }
            if household.stock <= 0.0 {
                extend(&mut course.hungry, now);
            }
            if household.food_aid.church != usize::MAX {
                course.sent.get_or_insert(now);
            }
            if household.food_aid.last_day.is_some() {
                course.served.get_or_insert(now);
                if household.replenishment_state != REPLENISHMENT_SHOPPING_RETURNING {
                    course.home = Some(now);
                    assert!(household.stock > 0.0, "the basket is in the pantry");
                }
            }
        }
    }
    for (_, course) in &courses {
        let after = |minute: Option<u64>| minute.map_or(0, |minute| minute - start);
        eprintln!(
            "FOOD_AID_WORST members={} sent={} served={} home={} minutes after it could come, \
             under the mark {} minutes, hungry {}, reviews failed in a row {}",
            course.members, after(course.sent), after(course.served), after(course.home),
            minutes(course.low), minutes(course.hungry), course.failed
        );
        let day = u64::from(MINUTES_PER_DAY);
        let (sent, home) = (after(course.sent), after(course.home));
        assert!(sent > day - 585 + 285 && sent <= day, "not the next morning: {course:?}");
        assert!(home >= day - 585 + 955 + LONGEST_WAY);
        // Also for the family whose place is the last of the morning, sent a whole day later.
        assert!(minutes(course.low) + day - sent < day);
        assert!(course.failed <= 1);
    }
    assert_sound(core);
}

// The town as people stand before the doors: at least three in the line of the church returned.
fn waiting_town() -> (GrowthScenario, Baskets, usize) {
    let mut town = poor_town();
    let mut baskets = Baskets::default();
    while town.core.time.minute_of_day < 9 * 60 + 45 {
        baskets.step(&mut town.core);
    }
    let longest = lines(&town.core).into_iter().max_by_key(|(_, line)| line.len());
    let (church, line) = longest.expect("a line");
    assert!(line.len() >= 3, "{line:?}");
    assert_eq!(baskets.families(), 0, "nobody is served before the opening");
    (town, baskets, church)
}

// The card of `building` as its inspector asks for it.
fn card(core: &SimCore, building: usize) -> Option<FoodAidCard> {
    let catalog = load_runtime_economy_catalog().unwrap();
    let days = core.fiscal_policy.food_aid_days;
    core.households.food_aid_card(building, &core.allocator, &catalog, days, core.treasury.balance)
}

// What the windows say is what the town does: a church's line, those on their way and the day's
// households, with the first reason that stops the hand-out; and the page counts the housed
// households bound for a church or with a basket of the slider's last days.
#[test]
fn the_windows_show_the_line_the_day_and_why_a_church_hands_nothing_out() {
    let (mut town, mut baskets, church) = waiting_town();
    let page_agrees = |core: &SimCore| {
        let (day, days) = (core.time.day_index, core.fiscal_policy.food_aid_days);
        let page = core.households.population_overview(&core.agents, &core.allocator, day, days);
        let housed: Vec<_> = (core.households.households.iter())
            .filter(|family| household_is_housed(family, &core.allocator))
            .collect();
        let aided = housed.iter().filter(|family| {
            let aid = &family.food_aid;
            aid.church != usize::MAX || aid.last_day.is_some_and(|last| last + days > day)
        });
        let aided = aided.count() as u32;
        assert_eq!((page.households, page.on_food_aid), (housed.len() as u32, aided), "day {day}");
        aided
    };
    assert!(page_agrees(&town.core) >= 3);
    let core = &town.core;
    let bound = |in_line| {
        let families = core.households.households.iter();
        let here = families.filter(|family| family.food_aid.church == church);
        here.filter(|family| family.food_aid.in_line == in_line).count() as u32
    };
    let (opens, closes) = church_hours();
    let open = FoodAidCard {
        in_line: bound(true),
        on_way: bound(false),
        served_today: 0,
        churches: 2,
        open_minute: opens,
        close_minute: closes,
        state: FoodAidState::Open,
    };
    assert!(open.in_line >= 3);
    assert_eq!(card(core, church), Some(open));
    let home = core.households.households[0].home_building_id;
    assert_eq!(card(core, home), None, "a home has no such service");

    // The causes one on top of another, the least first: each hides those before it.
    let core = &mut town.core;
    let says = |core: &SimCore, state| assert_eq!(card(core, church), Some(FoodAidCard { state, ..open }));
    let supplies = load_runtime_economy_catalog().unwrap().resource_runtime_id_for_id(SUPPLIES).unwrap();
    let shelves: Vec<f32> =
        core.allocator.buildings.iter().map(|store| store.inventory_units(supplies)).collect();
    for store in &mut core.allocator.buildings {
        store.add_inventory_units(supplies, -store.inventory_units(supplies));
    }
    says(core, FoodAidState::NoFood);
    let balance = std::mem::replace(&mut core.treasury.balance, 0.0);
    says(core, FoodAidState::NoMoney);
    let crew = std::mem::replace(&mut core.allocator.buildings[church].worker_count, 0);
    says(core, FoodAidState::NoWorkers);
    assert!(core.fiscal_policy.set_value("food_aid_days", 0.0));
    says(core, FoodAidState::ClosedByPolicy);
    core.allocator.buildings[church].is_deserted = true;
    assert_eq!(card(core, church), None, "a deserted church says only that");
    core.allocator.buildings[church].is_deserted = false;
    core.allocator.buildings[church].worker_count = crew;
    core.treasury.balance = balance;
    for (store, units) in core.allocator.buildings.iter_mut().zip(shelves) {
        store.add_inventory_units(supplies, units);
    }
    assert!(core.fiscal_policy.set_value("food_aid_days", 3.0));
    says(core, FoodAidState::Open);

    while core.time.minute_of_day < 13 * 60 {
        baskets.step(core);
    }
    assert!(baskets.families() >= 3);
    assert_eq!(card(core, church).unwrap().served_today, baskets.families());
    for _ in 0..4 {
        baskets.until_midnight(core);
        assert_eq!(card(core, church).unwrap().served_today, 0, "a new day");
        page_agrees(core);
    }
    a_basket_counts_for_its_days(core.households.households[0].clone());
}

// Who counts as on food aid: the days the basket is for, from the day it was handed out, or a
// shopper bound for a church; a slider at 0 leaves only the latter.
fn a_basket_counts_for_its_days(mut family: Household) {
    family.food_aid = Default::default();
    let counted = |family: &Household, days| {
        (41..46).filter(|&day| family.is_on_food_aid(day, days)).collect::<Vec<_>>()
    };
    assert!(counted(&family, 3).is_empty(), "never served");
    family.food_aid.last_day = Some(41);
    assert_eq!(counted(&family, 3), [41, 42, 43]);
    assert_eq!(counted(&family, 1), [41]);
    assert!(counted(&family, 0).is_empty());
    family.food_aid = Default::default();
    family.food_aid.church = 7;
    assert_eq!(counted(&family, 0).len(), 5, "on its way");
}

// People in line whose service ends, by the slider or with the last worker, leave within the hour,
// each basket back on its shelf and no failure counted. When it opens again each is served, but
// for those whose wages came first: without food and money before, they have bought some.
#[test]
fn a_line_goes_home_when_the_service_ends() {
    for slider in [true, false] {
        let (mut town, mut baskets, church) = waiting_town();
        let mut money = MoneyCheck::new(&town.core);
        let line: Vec<_> = lines(&town.core).into_iter().find(|(c, _)| *c == church).unwrap().1;
        let until = town.core.time.minute_of_day + 65;
        // The failures of a family in line; once it has left, it may fail to shop without money.
        let failures = |core: &SimCore, family| {
            let hid = core.households.handles.resolve(family).expect("the family stays");
            let household = &core.households.households[hid];
            (household.food_aid.in_line, household.replenishment_failure_count)
        };
        while town.core.time.minute_of_day < until {
            let before: Vec<_> = line.iter().map(|&(family, _)| failures(&town.core, family)).collect();
            if slider {
                assert!(town.core.fiscal_policy.set_value("food_aid_days", 0.0));
            } else {
                keep_crew(&mut town.core, church, 0);
            }
            baskets.step(&mut town.core);
            for (&(family, _), before) in line.iter().zip(before) {
                let counted = failures(&town.core, family).1 != before.1;
                assert!(!before.0 || !counted, "a failure counted for {family:?} in line");
            }
        }
        let core = &mut town.core;
        assert_eq!(core.households.aid_lines.get(church).unwrap().line.len(), 0);
        assert!(!slider || servings_pending(core) == 0);
        for &(family, _) in &line {
            let hid = core.households.handles.resolve(family).expect("the family stays");
            let household = &core.households.households[hid];
            assert_eq!(household.food_aid.last_day, None);
        }
        assert!(core.fiscal_policy.set_value("food_aid_days", 3.0));
        baskets.until_midnight(core);
        baskets.until_midnight(core);
        let mut served = 0;
        for &(family, _) in &line {
            let hid = core.households.handles.resolve(family).expect("the family stays");
            let household = &core.households.households[hid];
            served += usize::from(household.food_aid.last_day.is_some());
            assert!(household.food_aid.last_day.is_some() || household.stock > 0.0);
        }
        eprintln!("FOOD_AID_ENDS slider={slider} line={} served={served} {:?}", line.len(), baskets.causes);
        assert!(served > 0);
        baskets.assert_all_delivered();
        let (residual, _) = money.advance(core);
        assert!(residual.abs() < 0.5, "{residual} appeared");
        assert_sound(core);
    }
}

// A family that leaves the city leaves the line, and those behind it move up; a church bulldozed
// and put back by an undo has its line again in the same order; another building removed under
// the line's church changes nothing.
#[test]
fn a_line_keeps_its_order_when_a_family_or_a_building_goes() {
    let (mut town, mut baskets, church) = waiting_town();
    let core = &mut town.core;
    let line_of = |core: &SimCore, church: usize| -> Vec<Handle<Household>> {
        let line = core.households.aid_lines.get(church).expect("the church has a line");
        line.line.iter().map(|(family, _)| family).collect()
    };
    let settled = |core: &SimCore| {
        let households = &core.households;
        households.aid_lines.assert_settled(&households.households, &households.handles);
    };
    let mut line = line_of(core, church);
    let bound = core.households.aid_lines.bound(church);
    let hid = core.households.handles.resolve(line.remove(0)).unwrap();
    core.households.remove_households(&mut vec![hid], &mut core.agents, &mut core.allocator);
    assert_eq!(line_of(core, church), line);
    assert_eq!(core.households.aid_lines.bound(church), bound - 1);
    settled(core);

    let before = lines(core);
    assert!(core.bulldoze_building(church));
    settled(core);
    assert!(core.undo_action_internal());
    baskets.carried.clear();
    assert_eq!(lines(core), before, "the undo brings the line back");
    baskets.step(core);

    // The last building moves to the index of the removed one.
    let handle = core.allocator.building_handles.handle(church);
    let removed = (0..core.allocator.buildings.len()).find(|&i| {
        i != church
            && core.households.households.iter().all(|h| {
                h.home_building_id != i
                    && h.reserved_store_building_id != i
                    && h.food_aid.church != i
            })
    });
    assert!(core.bulldoze_building(removed.expect("a building nobody in line needs")));
    let church = core.allocator.building_handles.resolve(handle).expect("the church stands");
    settled(core);
    assert_eq!(line_of(core, church)[..line.len()], line);
    baskets.until_midnight(core);
    for family in line {
        let hid = core.households.handles.resolve(family).expect("the family stays");
        assert!(core.households.households[hid].food_aid.last_day.is_some(), "served in the end");
    }
    baskets.assert_all_delivered();
    assert_sound(core);
}

/// A populated city of `METRUM_AID_RESIDENTS` (2,000) for `METRUM_AID_DAYS` (30): with a church
/// unless `METRUM_AID_CHURCH` is 0, the slider at `METRUM_AID_SLIDER` (3), and
/// `METRUM_AID_JOBLESS` percent (2) of the adults without work past the end of their benefit, in
/// families of their own without a pension. Prints a line a day.
#[test]
#[ignore = "ECON-62: a populated city with food aid for 30 days"]
fn food_aid_city() {
    let number = |name: &str, default: f32| {
        std::env::var(name).map_or(default, |value| value.parse().expect("a number"))
    };
    let with_church = number("METRUM_AID_CHURCH", 1.0) != 0.0;
    let (mut core, _) = PopulatedCity::build(number("METRUM_AID_RESIDENTS", 2_000.0) as u32).into_core();
    if with_church {
        place_church(&mut core);
    }
    assert!(core.fiscal_policy.set_value("food_aid_days", number("METRUM_AID_SLIDER", 3.0)));
    // A day for the church to find its workers.
    let start = core.time.day_index + 1;
    while core.time.day_index < start {
        core.step_frame(FRAME_DT_S);
    }
    let households = &mut core.households;
    let adults: u32 = households.households.iter().map(|h| u32::from(h.adult_count)).sum();
    let wanted = (f64::from(adults) * f64::from(number("METRUM_AID_JOBLESS", 2.0)) / 100.0).ceil() as u32;
    let mut poor = Vec::new();
    let mut jobless = 0;
    // Spread over the city, whole families.
    for hid in (0..households.households.len()).step_by(17) {
        let family = &mut households.households[hid];
        let housed = family.home_building_id != usize::MAX;
        if jobless >= wanted || !housed || family.adult_count == 0 || family.elder_count > 0 {
            continue;
        }
        jobless += u32::from(family.adult_count);
        family.budget = 0.0;
        family.unemployment_days_elapsed = core.fiscal_policy.unemployment_max_days;
        poor.push(households.handles.handle(hid));
    }
    eprintln!("AID_CITY adults={adults} jobless={jobless} families={} church={with_church}", poor.len());
    watch_food_aid(&mut core);
    let mut baskets = Baskets::default();
    let mut money = MoneyCheck::new(&core);
    let mut evicted = [0_u32; 2];
    for _ in 0..number("METRUM_AID_DAYS", 30.0) as u32 {
        let day = core.time.day_index;
        while core.time.day_index == day {
            // Hired within the frame, dismissed at its end.
            for &family in &poor {
                let Some(hid) = core.households.handles.resolve(family) else {
                    continue;
                };
                core.households.dismiss_household_for_test(hid, &mut core.agents, &mut core.allocator);
            }
            baskets.step(&mut core);
        }
        let last = core.households.last_day_totals;
        let entry = core.budget_history.back().unwrap();
        let (residual, _) = money.advance(&core);
        let flows = core.households.take_food_aid_flows().unwrap();
        evicted[0] += flows.evicted.households;
        evicted[1] += flows.evicted_served.households;
        let record = PopulatedCity::record_of(&core, 0);
        let mut counts = food_aid_counts(&core);
        counts["flows"] = serde_json::json!(flows);
        eprintln!(
            "AID_DAY {}",
            serde_json::json!({
                "day": day, "households": record.households, "residents": record.residents,
                "treasury": record.treasury, "families": last.food_aid_households,
                "people": last.food_aid_people, "paid": last.food_aid,
                "budget_line": entry.food_aid, "household_vat": entry.household_vat,
                "unserved": last.food_aid_unserved, "residual": residual, "need": counts,
                "line": baskets.days.get(&day).map(LineDay::json),
                "fingerprint": day_fingerprint(&semantic_fingerprint(&core, &record)),
            })
        );
        assert_eq!(entry.food_aid, last.food_aid);
        // The rounding of a day's bookings grows with their number: up to 0.35 a day in the
        // recorded city of 30,000 without a church.
        let rounding = 0.5 * (f64::from(record.residents) / 10_000.0).max(1.0);
        assert!(residual.abs() < rounding, "{residual} appeared");
        assert_sound(&core);
    }
    baskets.assert_all_delivered();
    let stayed = poor.iter().filter(|&&family| core.households.handles.resolve(family).is_some()).count();
    let mut gaps = baskets.gaps.clone();
    gaps.sort_by(f64::total_cmp);
    let gap = |share: f64| gaps.get(((gaps.len() as f64 - 1.0) * share) as usize).copied();
    eprintln!(
        "AID_CITY_SUM {}",
        serde_json::json!({
            "families_served": baskets.families(), "people": baskets.people, "paid": baskets.paid,
            "baskets_units": baskets.handed, "basket_vat": baskets.vat, "cut": baskets.cut,
            "refused": baskets.refused, "refused_by_cause": baskets.causes,
            "longest_line": baskets.longest_line, "served_from_a_line": baskets.waits.len(),
            "served_from_the_mornings_line": baskets.served_from_mornings(),
            "served_after_closing": baskets.days.values().map(|day| day.after_closing).sum::<u32>(),
            "longest_wait_minutes": baskets.waits.iter().copied().fold(0.0, f64::max), "distinct_families": baskets.last.len(),
            "poor_families": poor.len(), "poor_left_in_city": stayed,
            "gap_days_min_median_max": [gap(0.0), gap(0.5), gap(1.0)],
            "evicted": evicted[0], "evicted_served": evicted[1],
        })
    );
    if with_church {
        assert_eq!(evicted[1], 0, "a served family lost its home");
    }
}
