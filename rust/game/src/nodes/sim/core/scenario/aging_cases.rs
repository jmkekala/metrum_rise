// SPDX-License-Identifier: GPL-3.0-or-later

//! Residents are born, come of age, move out, retire and die in a running town (`ECON-69`).

use super::census_fixtures::busy_town;
use crate::debug::money::MoneyFlow;
use crate::nodes::sim::core::populated_city::envelope_fixtures::MoneyCheck;
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::economy::agents::ages::death_age;
use crate::simulation::economy::agents::{
    ACTIVITY_WORK, AGE_ADULT, AGE_CHILD, NO_BIRTH_DAY, TRANSIT_IN_BUILDING,
};
use crate::simulation::economy::households::{
    BirthTotals, MoveOutTotals, assert_worker_counts_match_assignments,
};
use super::aging_fixtures::{assert_population_page_matches_recount, joined, residents_by_group};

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
