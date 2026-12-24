// SPDX-License-Identifier: GPL-3.0-or-later

//! Residents are born, come of age, retire and die in a running town (`ECON-69`).

use super::GrowthScenario;
use super::balance_cases::assert_growth_continues_after_reload_into;
use super::census_cases::busy_town;
use crate::debug::money::MoneyFlow;
use crate::nodes::sim::core::frame::FRAME_DT_S;
use crate::nodes::sim::core::populated_city::envelope::MoneyCheck;
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::economy::agents::ages::death_age;
use crate::simulation::economy::agents::{
    ACTIVITY_WORK, AGE_ADULT, AGE_CHILD, AGE_ELDER, NO_BIRTH_DAY, TRANSIT_IN_BUILDING,
};
use crate::simulation::economy::households::{BirthTotals, assert_worker_counts_match_assignments};

// Residents who stand in a workplace without a job: only on the day their job ended.
fn left_at_work(core: &SimCore) -> Vec<u64> {
    let a = &core.agents;
    (0..a.len())
        .filter(|&i| {
            a.household_id[i] != usize::MAX
                && a.transit[i] == TRANSIT_IN_BUILDING
                && a.activity[i] == ACTIVITY_WORK
                && a.work_building[i] == usize::MAX
                && a.home_building[i] != usize::MAX
        })
        .map(|i| a.handles.handle(i).to_bits())
        .collect()
}

// A hundred days of the starter town, longer than any arriving adult lives: everyone who lived
// there at the start dies, children are born in the homes and the border refills the free ones.
// Each day no money appeared or vanished, every newborn has an adult in a home of at most six,
// the workplaces' counts are their workers, the member lists are a rebuild's, every resident
// stands in the group of its age, no household is children only and nobody who retired is left
// at work. A death waits for its resident to be home, a day at most.
#[test]
fn a_town_ages_for_a_hundred_days_and_its_books_stay_whole() {
    let mut town = busy_town();
    let mut money = MoneyCheck::new(&town.core);
    let mut left = left_at_work(&town.core);
    let (mut came_of_age, mut retired, mut died) = (0, 0, 0);
    let mut most_waiting = 0;
    let mut departed_cash = 0.0;
    let mut births = BirthTotals::default();
    for _ in 0..100 {
        town.run_days(1);
        let core = &town.core;
        let day = core.time.day_index;
        let (residual, flows) = money.advance(core);
        assert!(residual.abs() < 0.5, "day {day}: {residual} appeared");
        departed_cash -= flows[MoneyFlow::DepartedHouseholdCash as usize];
        assert_worker_counts_match_assignments(&core.agents, &core.allocator);
        core.agents.assert_household_members_match_rebuild();
        let a = &core.agents;
        for i in 0..a.len() {
            if a.birth_day[i] == NO_BIRTH_DAY {
                continue;
            }
            // Its daily phase of the day that just began is still to come.
            let age = day as i32 - a.birth_day[i];
            let group = match a.age_group[i] {
                AGE_CHILD => 0..=18,
                AGE_ADULT => 18..=65,
                _ => 65..=death_age(a.schedule_seed[i]) + 1,
            };
            assert!(group.contains(&age), "day {day}: {i} aged {age}: {group:?}");
        }
        // Yesterday's newborns, those who arrived at age 0 among them. Their homes' adults are not
        // counted here: a third may have come of age since the birth.
        let newborn = |i: &usize| a.birth_day[*i] == day as i32 - 1 && a.age_group[*i] == AGE_CHILD;
        for i in (0..a.len()).filter(newborn) {
            let household = &core.households.households[a.household_id[i]];
            assert!(household.member_count <= 6, "day {day}: {} members", household.member_count);
            assert!(household.adult_count > 0, "day {day}: a newborn without a parent");
        }
        let born = &core.households.last_births;
        births.born += born.born;
        births.unhoused += born.unhoused;
        births.third_adult += born.third_adult;
        births.full += born.full;
        for h in 0..core.households.households.len() {
            let mut members = a.household_members(h).peekable();
            assert!(members.peek().is_some(), "day {day}: household {h} is empty");
            assert!(members.any(|i| a.age_group[i] != AGE_CHILD), "day {day}: household {h}");
        }
        let now = left_at_work(core);
        assert!(!now.iter().any(|agent| left.contains(agent)), "day {day}: left at work");
        left = now;
        let totals = &core.households.last_day_totals;
        came_of_age += totals.came_of_age;
        retired += totals.retired;
        died += totals.died;
        most_waiting = most_waiting.max(core.households.deaths.len());
    }
    let groups = [AGE_CHILD, AGE_ADULT, AGE_ELDER].map(|group| {
        let a = &town.core.agents;
        (0..a.len())
            .filter(|&i| a.household_id[i] != usize::MAX && a.age_group[i] == group)
            .count()
    });
    eprintln!(
        "AGING_TOWN births={births:?} came_of_age={came_of_age} retired={retired} died={died} most_waiting={most_waiting} departed_cash={departed_cash:.0} groups={groups:?} last={:?}",
        town.record()
    );
    assert!(births.born > 50 && came_of_age > 0 && retired > 0 && died > 50);
    assert!(departed_cash > 0.0, "a dead last member's money leaves the city");
}

// Saved in mid-day, on a day with a birth, with residents waiting to die, the town goes on for thirty days as the
// running one: the same lives on the same days, the same queue.
#[test]
fn a_town_saved_with_deaths_waiting_continues_identically() {
    let mut town = busy_town();
    let end = town.day() + 20;
    while town.core.households.deaths.is_empty()
        || town.core.households.births.born == 0
        || town.core.time.minute_of_day < 120
    {
        assert!(town.day() < end, "a birth and a waiting death on one of twenty days");
        town.core.step_frame(FRAME_DT_S);
    }
    assert_growth_continues_after_reload_into(town, GrowthScenario::starter_town);
}
