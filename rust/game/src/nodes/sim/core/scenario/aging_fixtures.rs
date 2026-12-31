// SPDX-License-Identifier: GPL-3.0-or-later

//! Recounts of the city's residents and of what their page shows (`ECON-69`).

use crate::nodes::sim::core::state::SimCore;
use crate::simulation::economy::agents::{AGE_ADULT, AGE_CHILD, AGE_ELDER};
use crate::simulation::economy::households::{CityDayTotals, household_is_housed};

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
// housed households, and with the unhoused ones make every resident; its happiness is one over
// the households. Returns the unhoused.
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
    assert_happiness_matches_recount(core);
    unhoused
}

// The page's happiness is of the last finished hour, so a few families have had their daily step,
// come or gone since: the mean is within 1 point of a recount's and the unhappy families within 3 of
// a hundred. Those who left are counted as they go.
fn assert_happiness_matches_recount(core: &SimCore) {
    let day = core.time.day_index;
    let city = core.demand.city_happiness(&core.households);
    let left: u32 = core.households.left_by_day.iter().sum();
    let (mut families, mut scores, mut unhappy) = (0.0_f64, 0.0, 0.0);
    for household in core.households.households.iter().filter(|h| h.member_count > 0) {
        families += 1.0;
        scores += f64::from(household.happiness.score);
        unhappy += f64::from(u8::from(household.happiness.score < 40));
    }
    let [mean, unhappy_percent] = city.shown().expect("families live here").map(f64::from);
    assert_eq!(city.left, left, "day {day}");
    assert!((mean - scores / (families + f64::from(left))).abs() <= 1.0, "day {day}: {city:?}");
    assert!((unhappy_percent - 100.0 * unhappy / families).abs() <= 3.0, "day {day}: {city:?}");
}

// The change of the city's residents that `totals` counts.
pub(super) fn joined(totals: &CityDayTotals) -> i64 {
    i64::from(totals.born) + i64::from(totals.arrived)
        - i64::from(totals.died)
        - i64::from(totals.departed)
}
