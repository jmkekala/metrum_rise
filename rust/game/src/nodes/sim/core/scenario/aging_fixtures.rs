// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `aging_cases` that other test modules use too.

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
