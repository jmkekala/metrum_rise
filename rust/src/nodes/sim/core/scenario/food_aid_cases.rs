// SPDX-License-Identifier: GPL-3.0-or-later

//! Food aid in a running town (`ECON-62`): the baskets from the shelf to the pantry and their
//! money, a treasury that runs dry, a family that can never come, what a shopper on its way meets,
//! a save on the way, and the town of 2,000 made for the service.

use super::balance_cases::assert_growth_continues_after_reload_into;
use super::cemetery_cases::{CHURCHYARD, churchyard, with_yards};
use super::*;
use crate::assets::asset::grave_row::tests::row_toml;
use crate::nodes::sim::core::PopulatedCity;
use crate::nodes::sim::core::day_record::{
    day_fingerprint, food_aid_counts, semantic_fingerprint, watch_food_aid,
};
use crate::nodes::sim::core::populated_city::envelope::{MoneyCheck, reference_violations};
use crate::simulation::core::handles::Handle;
use crate::simulation::core::time::MINUTES_PER_DAY;
use crate::simulation::economy::agents::ages::{ELDER_AGE, age_on};
use crate::simulation::economy::agents::tick::agent_out_for_work;
use crate::simulation::economy::agents::{AgentHandle, TRANSIT_IN_BUILDING, age_group_can_shop};
use crate::simulation::economy::definitions::{
    EconomyProfileRuntimeKind, HOUSEHOLD_SUPPLY_RESOURCE_ID as SUPPLIES,
    load_runtime_economy_catalog, load_runtime_economy_tuning,
};
use crate::simulation::economy::households::{
    Household, REPLENISHMENT_SHOPPING_RETURNING, REPLENISHMENT_SHOPPING_TO_STORE,
};
use std::collections::{BTreeMap, HashMap};

// Registers a churchyard that hands out food aid.
fn register_church(core: &mut SimCore) {
    let mut yard = churchyard(true);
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
}

impl Baskets {
    fn families(&self) -> u32 {
        self.full + self.cut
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
        core.step_frame(FRAME_DT_S);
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
            let Bound { family, bound_for_church, amount, stock, .. } = bound;
            let Some(hid) = core.households.handles.resolve(family) else {
                continue;
            };
            let now = &core.households.households[hid];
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
                let minute = core.time.absolute_slot()
                    / crate::simulation::core::scheduler::SLOTS_PER_MINUTE;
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

// From 14:45 a walk of up to 75 minutes still fits before the doors close, but not after the 75
// minutes the paced departure may take: nobody is sent out to be turned back, and the families are
// served the next day.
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
// arrives and takes it home. With the slider at 0 by then it comes home without one, and the basket
// is back on its shelf. It sets out after noon: a trip of the early morning would time out by then.
#[test]
fn a_shopper_who_comes_after_closing_is_served() {
    for slider in [3.0, 0.0] {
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
        let catalog = load_runtime_economy_catalog().unwrap();
        let close = catalog.profile_for_id("churchyard_basic").unwrap().food_aid.unwrap().close_minute;
        while core.time.minute_of_day < close {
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
            assert_eq!(core.households.households[hid].food_aid.church, church, "still on its way");
        }
        assert!(core.fiscal_policy.set_value("food_aid_days", slider));
        let (families, paid, mut before) = (baskets.families(), baskets.paid, shelf(core, store));
        while core.households.households[hid].food_aid.church != usize::MAX {
            before = shelf(core, store);
            baskets.step(core);
            assert_eq!(core.time.day_index, day, "it never arrived");
        }
        let arrived = core.time.minute_of_day;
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
        baskets.until_midnight(core);
        let hid = core.households.handles.resolve(family).expect("the family stays");
        let household = &core.households.households[hid];
        let agent = core.agents.resolve_agent(shopper).expect("the shopper lives");
        assert_ne!(household.replenishment_state, REPLENISHMENT_SHOPPING_RETURNING);
        assert_eq!(core.agents.transit[agent], TRANSIT_IN_BUILDING);
        assert_eq!(core.agents.current_building[agent], household.home_building_id, "home again");
        eprintln!(
            "FOOD_AID_AFTER_CLOSING slider={slider} arrived={arrived} units={amount} causes={:?}",
            baskets.causes
        );
        baskets.assert_all_delivered();
        let (residual, _) = money.advance(core);
        assert!(residual.abs() < 0.5, "{residual} appeared");
        assert_sound(core);
    }
}

// A treasury with money for one basket and a half: baskets paid whole while it lasts, one cut to
// what was left with the rest back on its shelf, and nothing after it, never below 0. What it pays
// in a frame can hold the VAT that came back from the frame's hand-outs before.
#[test]
fn a_treasury_that_runs_dry_cuts_the_basket_and_never_owes() {
    let mut town = poor_town();
    let mut baskets = Baskets::default();
    let first = until_a_shopper_walks(&mut town, &mut baskets);
    let family = &town.core.households.households[first];
    let rate = f64::from(town.core.fiscal_policy.household_vat_rate);
    let held = 1.5 * f64::from(family.reserved_amount) * unit_price(&town.core) * (1.0 + rate);
    assert_eq!(baskets.families(), 0);
    let day = town.day();
    let mut shelves_checked = 0;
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
        baskets.step(core);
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
        assert!(baskets.paid - paid <= left * (1.0 + rate) + 0.5, "{} of {left}", baskets.paid - paid);
        assert!(baskets.paid == paid || town.core.treasury.balance >= 0.0);
    }
    eprintln!(
        "FOOD_AID_DRY held={held:.2} paid={:.2} full={} cut={} refused={} shelves={shelves_checked}",
        baskets.paid, baskets.full, baskets.cut, baskets.refused
    );
    assert!(baskets.paid > held - 0.01 && baskets.paid < held * (1.0 + rate) + 1.0);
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

// The day records and the residents stay equal for 30 days, and the whole state for the first 3.
#[test]
fn a_town_saved_with_a_shopper_bound_for_a_church_continues_identically() {
    let mut town = poor_town();
    until_a_shopper_walks(&mut town, &mut Baskets::default());
    assert_growth_continues_after_reload_into(town, aid_land);
}

// The populated city's lot nearest the middle becomes a church, with the buildings beside it gone.
fn place_church(core: &mut SimCore) {
    register_church(core);
    let at = |core: &SimCore, i: usize| {
        let building = &core.allocator.buildings[i];
        (building.center_x, building.center_y)
    };
    let (x, z) = (0..core.allocator.buildings.len())
        .filter(|&i| core.allocator.buildings[i].asset_id.ends_with("small_lot"))
        .map(|i| at(core, i))
        .min_by(|a, b| a.0.hypot(a.1).total_cmp(&b.0.hypot(b.1)))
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
            "refused": baskets.refused, "refused_by_cause": baskets.causes, "distinct_families": baskets.last.len(),
            "poor_families": poor.len(), "poor_left_in_city": stayed,
            "gap_days_min_median_max": [gap(0.0), gap(0.5), gap(1.0)],
            "evicted": evicted[0], "evicted_served": evicted[1],
        })
    );
    if with_church {
        assert_eq!(evicted[1], 0, "a served family lost its home");
    }
}
