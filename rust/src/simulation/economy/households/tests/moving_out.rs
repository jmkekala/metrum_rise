// SPDX-License-Identifier: GPL-3.0-or-later

//! A grown child moves out of its parents' home (`ECON-69`, `move_out.rs`).

use super::support::*;
use super::*;
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::agents::{
    ACTIVITY_SHOPPING, AGE_ADULT, AGE_CHILD, AGE_ELDER, HouseholdAgeComposition, NO_BIRTH_DAY,
};
use crate::simulation::economy::households::MoveOutTotals;
use crate::simulation::economy::fiscal::CityFiscalPolicy;
use crate::simulation::parking::ParkingSystem;

const DAY: u32 = 100;
// The parents' home, full; a shop; the home to move to.
const OLD_HOME: usize = 0;
const SHOP: usize = 1;
const NEW_HOME: usize = 2;

struct Family {
    allocator: BuildingAllocator,
    agents: AgentSystem,
    households: HouseholdSystem,
    parking: ParkingSystem,
    fiscal: CityFiscalPolicy,
}

impl Family {
    // One household in `OLD_HOME`, a member per `(group, age)`, every adult with a job at the
    // shop and paid; `NEW_HOME` of `free` places at `level`. Money and supplies for a month.
    fn new(members: &[(u8, i32)], free: u32, level: u8) -> Self {
        let mut allocator = BuildingAllocator::new();
        let full = register_test_residential_asset_with_capacity(&mut allocator, "test", "full", 1);
        let next = register_test_residential_asset_with_capacity(
            &mut allocator,
            "test",
            "next",
            free.max(1),
        );
        allocator.buildings.push(make_building(0.0, ZoneType::Residential, &full, 0.0));
        allocator.buildings.push(make_building(50.0, ZoneType::Commercial, "test:shop", 0.0));
        let mut home = make_building(100.0, ZoneType::Residential, &next, 0.0);
        home.level = level;
        home.occupancy = u32::from(free == 0);
        allocator.buildings.push(home);
        allocator.rebuild_zone_index();
        allocator.claim_vacancy(OLD_HOME);
        let mut agents = AgentSystem::new();
        let mut households = HouseholdSystem::new();
        let size = members.len() as u16;
        households.households.push(make_household(OLD_HOME, size, 30.0, 3.3));
        households.handles.register_appended(1);
        for &(group, age) in members {
            let agent = agents.spawn_housed_agent_with_age_group(OLD_HOME, 0.0, 0.0, group);
            agents.agents.birth_day[agent] = DAY as i32 - age;
            agents.assign_household_id(agent, 0);
            if group == AGE_ADULT {
                agents.assign_work_building(agent, SHOP, 0);
            }
        }
        let tuning = load_runtime_economy_tuning().unwrap();
        let mut family = Self {
            allocator,
            agents,
            households,
            parking: ParkingSystem::default(),
            fiscal: CityFiscalPolicy::from_runtime_tuning(&tuning),
        };
        family.households.recount_every_household(&family.agents, &family.allocator);
        family
    }

    // Every member's daily request, then the queue.
    fn ask(&mut self) {
        self.agents.handles.register_appended(self.agents.len());
        for agent in 0..self.agents.len() {
            self.households.request_move_out(agent, &self.agents);
        }
    }

    fn serve(&mut self) -> usize {
        self.households.serve_move_outs(
            8,
            0,
            &mut self.agents,
            &mut self.allocator,
            &self.parking,
            &self.fiscal,
        )
    }

    // The day's counters since the last call, after asking and serving; the member lists and
    // occupied places are whole.
    fn day(&mut self) -> MoveOutTotals {
        self.ask();
        self.serve();
        assert!(self.households.move_outs.is_empty());
        self.agents.assert_household_members_match_rebuild();
        for (index, household) in self.households.households.iter().enumerate() {
            let members = self.agents.household_members(index).count();
            assert_eq!(usize::from(household.member_count), members);
        }
        std::mem::take(&mut self.households.move_outs_day)
    }

    // The agents who live in the new home.
    fn moved(&self) -> Vec<usize> {
        (0..self.agents.len())
            .filter(|&agent| self.agents.home_building[agent] == NEW_HOME)
            .collect()
    }
}

const ASKED: MoveOutTotals = MoveOutTotals {
    asked: 1,
    moved: 0,
    no_job: 0,
    busy: 0,
    no_home: 0,
    unaffordable: 0,
    lapsed: 0,
};
const MOVED: MoveOutTotals = MoveOutTotals { moved: 1, ..ASKED };

#[test]
fn the_youngest_adult_beyond_two_moves_out_and_nobody_else() {
    let (c, a, e) = (AGE_CHILD, AGE_ADULT, AGE_ELDER);
    // Two adults stay, whatever else lives there; an elder is no adult.
    for members in [&[(a, 40), (a, 18)][..], &[(a, 64), (a, 20), (e, 70), (e, 66), (c, 3)]] {
        let mut family = Family::new(members, 4, 1);
        assert_eq!(family.day(), MoveOutTotals::default());
        assert!(family.moved().is_empty());
    }
    let mut family = Family::new(&[(a, 45), (c, 3), (a, 20), (a, 19), (e, 80), (a, 44)], 4, 1);
    assert_eq!(family.day(), MOVED);
    assert_eq!(family.moved(), [3]);
    assert_eq!(family.agents.work_building[3], SHOP, "it keeps its job");
    assert_eq!(family.agents.birth_day[3], DAY as i32 - 19);
    assert_eq!((family.agents.household_id[3], family.agents.current_building[3]), (1, NEW_HOME));
    // Three adults are left: the next youngest goes the next day, then two stay.
    assert_eq!(family.day(), MOVED);
    assert_eq!(family.moved(), [2, 3]);
    assert_eq!(family.day(), MoveOutTotals::default());
    assert_eq!(family.allocator.buildings[NEW_HOME].occupancy, 2);
    // Twins: the lower handle first.
    let mut family = Family::new(&[(a, 45), (a, 44), (a, 18), (a, 18)], 4, 1);
    assert_eq!(family.day(), MOVED);
    assert_eq!(family.moved(), [2]);
    // Nobody without a birth day ever goes.
    let mut family = Family::new(&[(a, 45), (a, 44), (a, 18)], 4, 1);
    family.agents.agents.birth_day.fill(NO_BIRTH_DAY);
    assert_eq!(family.day(), MoveOutTotals::default());
}

// Each reason to stay counts once a day, changes nothing in the household, and once it is gone
// the next day's request moves the person out.
#[test]
fn who_may_not_move_stays_and_asks_again() {
    let members = [(AGE_ADULT, 45), (AGE_ADULT, 44), (AGE_ADULT, 19)];
    type Change = fn(&mut Family);
    let cases: [(&str, u32, u8, Change, Change, MoveOutTotals); 8] = [
        (
            "no job",
            1,
            1,
            |f| f.agents.assign_work_building(2, usize::MAX, 0),
            |f| f.agents.assign_work_building(2, SHOP, 0),
            MoveOutTotals { no_job: 1, ..ASKED },
        ),
        (
            "no home",
            0,
            1,
            |_| {},
            |f| f.allocator.release_vacancy(NEW_HOME),
            MoveOutTotals { no_home: 1, ..ASKED },
        ),
        (
            "a level 2 home only",
            1,
            2,
            |_| {},
            |f| {
                f.allocator.buildings[NEW_HOME].level = 1;
                f.allocator.rebuild_zone_index();
            },
            MoveOutTotals { no_home: 1, ..ASKED },
        ),
        (
            "too little to take along",
            1,
            1,
            |f| {
                f.households.households[0].budget = 3.0;
                f.households.households[0].stock = 0.0;
            },
            |f| f.households.households[0].budget = 300.0,
            MoveOutTotals { unaffordable: 1, ..ASKED },
        ),
        (
            "visiting or shopping",
            1,
            1,
            |f| f.agents.agents.activity[2] = ACTIVITY_SHOPPING,
            |f| f.agents.agents.activity[2] = 0,
            MoveOutTotals { busy: 1, ..ASKED },
        ),
        (
            "reserved to shop",
            1,
            1,
            |f| {
                let shopper = f.agents.agent_handle(2);
                f.households.households[0].shopping_agent = shopper;
                f.households.households[0].replenishment_state = REPLENISHMENT_SHOPPING_TO_STORE;
            },
            |f| f.households.households[0].replenishment_state = 0,
            MoveOutTotals { busy: 1, ..ASKED },
        ),
        (
            "held for a trip",
            1,
            1,
            |f| f.agents.hold_departure(2),
            |f| f.agents.agents.next_replan_time[2] = 0.0,
            MoveOutTotals { busy: 1, ..ASKED },
        ),
        (
            "in a household without a home",
            1,
            1,
            |f| f.households.households[0].home_building_id = usize::MAX,
            |f| f.households.households[0].home_building_id = OLD_HOME,
            MoveOutTotals { busy: 1, ..ASKED },
        ),
    ];
    for (what, free, level, spoil, mend, refused) in cases {
        let mut family = Family::new(&members, free, level);
        spoil(&mut family);
        let before = format!("{:?}", family.households.households);
        for _ in 0..2 {
            assert_eq!(family.day(), refused, "{what}");
        }
        assert_eq!(format!("{:?}", family.households.households), before, "{what}");
        assert!(family.moved().is_empty(), "{what}");
        mend(&mut family);
        assert_eq!(family.day(), MOVED, "{what} mended");
        assert_eq!(family.moved(), [2], "{what} mended");
    }
}

// The request is tested again when served, and served only with the quota it is given.
#[test]
fn a_waiting_request_is_tested_again() {
    let members = [(AGE_ADULT, 45), (AGE_ADULT, 44), (AGE_ADULT, 19)];
    let mut family = Family::new(&members, 1, 1);
    family.ask();
    let (parking, fiscal) = (&family.parking, &family.fiscal);
    let none = family.households.serve_move_outs(
        0,
        0,
        &mut family.agents,
        &mut family.allocator,
        parking,
        fiscal,
    );
    assert_eq!((none, family.households.move_outs.len()), (0, 1));
    // A parent retires before it is served: two adults are left.
    family.agents.agents.age_group[0] = AGE_ELDER;
    family.households.recount_every_household(&family.agents, &family.allocator);
    assert_eq!(family.serve(), 1);
    assert_eq!(family.households.move_outs_day, MoveOutTotals { lapsed: 1, ..ASKED });
    // One who left the city meanwhile resolves to nobody.
    family.households.move_outs.push_back(Handle::from_parts(99, 0));
    assert_eq!(family.serve(), 1);
    assert_eq!(family.households.move_outs_day.lapsed, 2);
    assert!(family.moved().is_empty());
}

// The mover's equal share of money and supplies leaves the old household to the bit, its wage of
// the open window goes with it, and both are counted at once.
#[test]
fn a_move_out_takes_its_share_and_creates_nothing() {
    for (budget, stock) in [(1_000.0_f32, 17.3_f32), (0.1, 23.7), (12_345.678, 0.0), (77.77, 9.1)] {
        let members =
            [(AGE_ADULT, 45), (AGE_ADULT, 44), (AGE_ADULT, 19), (AGE_CHILD, 9), (AGE_CHILD, 2)];
        let mut family = Family::new(&members, 1, 1);
        family.households.households[0].budget = budget;
        family.households.households[0].stock = stock;
        family.households.reset_daily_ledgers();
        family.households.restore_paid_workers(0, 3);
        assert_eq!(family.day(), MOVED);
        let [old, new] = &family.households.households[..] else {
            panic!("two households");
        };
        assert_eq!(f64::from(old.budget) + f64::from(new.budget), f64::from(budget));
        assert_eq!(f64::from(old.stock) + f64::from(new.stock), f64::from(stock));
        assert!((new.budget - budget / 5.0).abs() <= budget * 1e-6);
        assert!((new.stock - stock / 5.0).abs() <= stock * 1e-6);
        let counts = |h: &Household| (h.member_count, h.adult_count, h.child_count, h.employed_adults);
        assert_eq!((counts(old), counts(new)), ((4, 2, 2, 2), (1, 1, 0, 1)));
        assert_eq!(old.gross_daily_wages, 2.0 * new.gross_daily_wages);
        assert_eq!((new.unemployment_days_elapsed, new.stay_failure_days), (0, 0));
        assert_eq!(new.home_building_id, NEW_HOME);
        let ledgers = family.households.daily_ledgers();
        assert_eq!((ledgers[0].paid_workers, ledgers[1].paid_workers), (2, 1));
        assert_eq!(ledgers[1].budget_before, new.budget);
        assert!((ledgers[0].budget_before - old.budget).abs() <= budget * 1e-6);
        // The parking publication gives it a car as to every new household.
        let new_handle = family.households.handles.handle(1);
        assert!(family.households.parking_changes.contains(&new_handle));
    }
}

// Two hundred days of twenty couples, everyone employed and homes free: children are born, grow
// up and move out, and no child is ever in another household than a parent still living, nor in
// one without a grown-up.
#[test]
fn no_parent_moves_away_from_its_child() {
    let catalog = load_runtime_economy_catalog().unwrap();
    let mut family = Family::new(&[(AGE_ADULT, 25), (AGE_ADULT, 30)], 400, 1);
    for _ in 0..20 {
        family.allocator.claim_vacancy(NEW_HOME);
        let couple = HouseholdAgeComposition {
            adult_count: 2,
            ..Default::default()
        };
        let carrier =
            family.agents.spawn_household_arrival_carrier(NEW_HOME, 2, couple, 0, 0.0, 0.0);
        family.agents.current_building[carrier] = NEW_HOME;
        family.agents.transit[carrier] = TRANSIT_IN_BUILDING;
        assert!(family.households.materialize_arrival_carrier(
            carrier,
            &mut family.agents,
            &family.allocator,
            DAY,
        ));
    }
    let mut parent_of = std::collections::HashMap::new();
    let mut moved = 0;
    for day in DAY..DAY + 200 {
        for household in &mut family.households.households {
            household.budget = 1_000.0;
        }
        for agent in 0..family.agents.len() {
            if family.agents.age_group[agent] == AGE_ADULT {
                family.agents.assign_work_building(agent, SHOP, 0);
            }
            let Family { allocator, agents, households, .. } = &mut family;
            households.age_resident(agent, day, agents, allocator, &catalog);
            if households.bear_child(agent, day, agents, allocator, &catalog) {
                let child = agents.agent_handle(agents.len() - 1);
                parent_of.insert(child.to_bits(), agents.agent_handle(agent));
            }
            agents.handles.register_appended(agents.len());
            households.request_move_out(agent, agents);
        }
        family.serve();
        moved += std::mem::take(&mut family.households.move_outs_day).moved;
        let Family { allocator, agents, households, parking, .. } = &mut family;
        households.serve_deaths(usize::MAX, day, agents, allocator, parking);
        for child in (0..agents.len()).filter(|&i| agents.age_group[i] == AGE_CHILD) {
            let household = agents.household_id[child];
            let handle = agents.handles.handle(child).to_bits();
            if let Some(parent) = parent_of.get(&handle)
                && let Some(parent) = agents.resolve_agent(*parent)
            {
                assert_eq!(agents.household_id[parent], household, "day {day}: child {child}");
            }
            let mut members = agents.household_members(household);
            assert!(members.any(|i| agents.age_group[i] != AGE_CHILD), "day {day}");
        }
    }
    assert!(moved > 10 && !parent_of.is_empty(), "{moved} moved, {} born", parent_of.len());
}
