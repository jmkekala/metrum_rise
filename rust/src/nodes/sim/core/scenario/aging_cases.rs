// SPDX-License-Identifier: GPL-3.0-or-later

//! Residents are born, come of age, move out, retire and die in a running town (`ECON-69`).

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
use crate::simulation::economy::households::{
    BirthTotals, CityDayTotals, MoveOutTotals, assert_worker_counts_match_assignments,
    household_is_housed,
};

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

// Children, adults and elders of the city's households, with a home or without.
pub(super) fn residents_by_group(core: &SimCore) -> [u32; 3] {
    let a = &core.agents;
    [AGE_CHILD, AGE_ADULT, AGE_ELDER].map(|group| {
        (0..a.len())
            .filter(|&i| a.household_id[i] != usize::MAX && a.age_group[i] == group)
            .count() as u32
    })
}

// The population page's groups and mean age are a serial recount's over the members of the
// housed households, and with the unhoused ones make every resident. Returns the unhoused.
pub(super) fn assert_population_page_matches_recount(core: &SimCore) -> u32 {
    let day = core.time.day_index;
    let page = core.households.population_overview(&core.agents, &core.allocator, day, 3);
    let (mut groups, mut ages, mut unhoused) = ([0_u32; 3], 0_i64, 0);
    for (h, household) in core.households.households.iter().enumerate() {
        for member in core.agents.household_members(h) {
            if !household_is_housed(household, &core.allocator) {
                unhoused += 1;
                continue;
            }
            groups[usize::from(core.agents.age_group[member])] += 1;
            ages += i64::from(day as i32 - core.agents.birth_day[member]);
        }
    }
    let housed: u32 = groups.iter().sum();
    let shown = [AGE_CHILD, AGE_ADULT, AGE_ELDER].map(|group| groups[usize::from(group)]);
    assert_eq!([page.children, page.adults, page.elders], shown, "day {day}");
    assert_eq!(page.mean_age(), ages as f64 / f64::from(housed), "day {day}");
    assert_eq!(housed + unhoused, residents_by_group(core).iter().sum::<u32>(), "day {day}");
    unhoused
}

// The change of the city's residents that `totals` counts.
pub(super) fn joined(totals: &CityDayTotals) -> i64 {
    i64::from(totals.born) + i64::from(totals.arrived)
        - i64::from(totals.died)
        - i64::from(totals.departed)
}

// A hundred days of the starter town, longer than any arriving adult lives: everyone who lived
// there at the start dies, children are born in the homes and move out of them grown, and the
// border refills the free ones.
// Each day no money appeared or vanished, the residents changed by the day's born, arrived, died
// and departed, the population page shows a recount, every newborn has an adult in a home of at most six,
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
    let (mut born, mut arrived, mut departed) = (0, 0, 0);
    let mut refused = BirthTotals::default();
    let mut residents = residents_by_group(&town.core).iter().sum::<u32>();
    // The change of the residents in the open day, as of the last reading.
    let mut after_close = joined(&town.core.households.day_totals);
    let mut unhoused_days = 0;
    let mut moves = MoveOutTotals::default();
    // Homes, vacant homes, households and those of three adults or more, summed over the days.
    let mut homes = [0; 4];
    for _ in 0..100 {
        let record = town.run_days(1).pop().unwrap();
        let core = &town.core;
        let day = core.time.day_index;
        let (residual, flows) = money.advance(core);
        assert!(residual.abs() < 0.5, "day {day}: {residual} appeared");
        departed_cash -= flows[MoneyFlow::DepartedHouseholdCash as usize];
        assert_worker_counts_match_assignments(&core.agents, &core.allocator, &core.households);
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
        let day_births = &core.households.last_births;
        refused.unhoused += day_births.unhoused;
        refused.third_adult += day_births.third_adult;
        refused.full += day_births.full;
        let day_moves = &core.households.last_move_outs;
        moves.asked += day_moves.asked;
        moves.moved += day_moves.moved;
        moves.no_job += day_moves.no_job;
        moves.busy += day_moves.busy;
        moves.no_home += day_moves.no_home;
        moves.unaffordable += day_moves.unaffordable;
        moves.lapsed += day_moves.lapsed;
        let crowded = (core.households.households.iter()).filter(|h| h.adult_count > 2).count();
        for (sum, now) in homes.iter_mut().zip([
            record.vacant_homes as usize + record.households as usize,
            record.vacant_homes as usize,
            record.households as usize,
            crowded,
        ]) {
            *sum += now;
        }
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
        born += totals.born;
        arrived += totals.arrived;
        departed += totals.departed;
        // Everybody who joined or left the city since the last reading is in one of the four counts.
        // The books close inside the midnight tick and the residents are counted after its whole
        // frame, so those of the frame's rest are in the new day's open counts already.
        let now = residents_by_group(core).iter().sum::<u32>();
        let open = joined(&core.households.day_totals);
        assert_eq!(
            i64::from(now) - i64::from(residents),
            joined(totals) + open - after_close,
            "day {day}: {residents} residents became {now}, {open} of them after the close: {totals:?}"
        );
        residents = now;
        after_close = open;
        unhoused_days += assert_population_page_matches_recount(core);
        most_waiting = most_waiting.max(core.households.deaths.len());
    }
    let groups = residents_by_group(&town.core);
    eprintln!(
        "AGING_TOWN births={born} refused={refused:?} arrived={arrived} departed={departed} unhoused_days={unhoused_days} moves={moves:?} homes/vacant/households/crowded sums={homes:?} came_of_age={came_of_age} retired={retired} died={died} most_waiting={most_waiting} departed_cash={departed_cash:.0} groups={groups:?} last={:?}",
        town.record()
    );
    assert!(born > 50 && arrived > 0 && came_of_age > 0 && retired > 0 && died > 50);
    assert!(moves.moved > 20, "{moves:?}");
    assert_eq!(
        moves.asked,
        moves.moved
            + moves.no_job
            + moves.busy
            + moves.no_home
            + moves.unaffordable
            + moves.lapsed
            + town.core.households.move_outs.len() as u32,
        "every request is answered: {moves:?}"
    );
    assert!(departed_cash > 0.0, "a dead last member's money leaves the city");
}

// Saved in mid-day, on a day with a birth, with residents waiting to die, the town goes on for thirty days as the
// running one: the same lives on the same days, the same queue.
#[test]
fn a_town_saved_with_deaths_waiting_continues_identically() {
    let mut town = busy_town();
    let end = town.day() + 20;
    while town.core.households.deaths.is_empty()
        || town.core.households.day_totals.born == 0
        || town.core.time.minute_of_day < 120
    {
        assert!(town.day() < end, "a birth and a waiting death on one of twenty days");
        town.core.step_frame(FRAME_DT_S);
    }
    assert_growth_continues_after_reload_into(town, GrowthScenario::starter_town);
}

// Saved in mid-day with a grown child's request to move out in the queue, the town goes on for
// thirty days as the running one: the next slot serves it in both, and everyone lives in the same
// household and home on every frame.
#[test]
fn a_town_saved_with_a_move_out_waiting_continues_identically() {
    let mut town = busy_town();
    let end = town.day() + 60;
    // The queue empties in the slot that fills it unless that slot is kept free of queues, so the
    // requests are asked here, between two frames.
    loop {
        assert!(town.day() < end, "somebody may move out within sixty days");
        town.core.step_frame(FRAME_DT_S);
        let core = &mut town.core;
        if core.time.minute_of_day < 600 || core.allocator.arrival_vacancy(0).is_none() {
            continue;
        }
        for agent in 0..core.agents.len() {
            core.households.request_move_out(agent, &core.agents);
        }
        if core.households.move_outs.is_empty() {
            continue;
        }
        break;
    }
    let asked = town.core.households.move_outs.len();
    eprintln!("MOVE_OUT_SAVE day={} asked={asked}", town.day());
    assert_growth_continues_after_reload_into(town, GrowthScenario::starter_town);
}
