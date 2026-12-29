// SPDX-License-Identifier: GPL-3.0-or-later

//! A town whose workplaces have jobs of several schooling levels (`ECON-35`).

use super::GrowthScenario;
use super::balance_fixtures::assert_growth_continues_after_reload_into;
use super::census_fixtures::busy_town;
use crate::debug::work::Work;
use crate::nodes::sim::core::populated_city::envelope_fixtures::MoneyCheck;
use crate::simulation::economy::definitions::{
    EducationTier, TestEconomy, load_runtime_economy_catalog, stand_on_test_economy,
};
use crate::simulation::economy::households::{
    assert_worker_counts_match_assignments, job_search_work,
};

// A hundred days of the starter town with mixed workplaces: every workplace's workers by level
// are a recount's on every day, nobody works above its schooling, no money appears, and people of
// every schooling live and work there. Prints what the job searches of each level cost.
#[test]
fn a_town_with_mixed_jobs_keeps_its_counts_for_a_hundred_days() {
    stand_on_test_economy(TestEconomy::MixedJobs);
    let mut town = busy_town();
    let mut money = MoneyCheck::new(&town.core);
    let start = job_search_work();
    let walks = || {
        let work = crate::debug::work::snapshot();
        [Work::PlanningPasses, Work::HousingNeedOffers, Work::HousingNeedBoundHits]
            .map(|counter| work[counter as usize])
    };
    let walked = walks();
    // Days on which a worker below its schooling stood beside an open job of a higher level it
    // may hold, in a row, and the longest such row.
    let mut below: std::collections::HashMap<u64, u32> = Default::default();
    let mut longest = 0;
    let mut tiers = [[0_u32; 3]; 3];
    // Open jobs of each level, summed over the days' ends.
    let mut open_days = [0_u32; 3];
    let mut last_open = [0_u32; 3];
    let catalog = load_runtime_economy_catalog().unwrap();
    for day in 0..100 {
        town.run_days(1);
        let core = &town.core;
        let (residual, _) = money.advance(core);
        assert!(residual.abs() < 0.5, "day {}: {residual} appeared", core.time.day_index);
        assert_worker_counts_match_assignments(&core.agents, &core.allocator, &core.households);
        let mut open = [0_u32; 3];
        for building in &core.allocator.buildings {
            if let Some(profile) = catalog.profile_by_runtime_id(building.economy_profile_runtime_id)
                && building.funded_job_capacity > 0
            {
                let free = building.free_jobs_by_level(profile, building.funded_job_capacity);
                open.iter_mut().zip(free).for_each(|(open, free)| *open += free);
            }
        }
        open_days.iter_mut().zip(open).for_each(|(sum, open)| *sum += open);
        if day >= 70 {
            last_open.iter_mut().zip(open).for_each(|(sum, open)| *sum += open);
        }
        let a = &core.agents;
        let mut waiting = std::collections::HashMap::new();
        for i in (0..a.len()).filter(|&i| a.work_building[i] != usize::MAX) {
            let (job, tier) = (usize::from(a.job_level[i]), usize::from(a.education[i]));
            tiers[tier][job] += 1;
            if open[job + 1..=tier].iter().any(|&jobs| jobs > 0) {
                let handle = a.handles.handle(i).to_bits();
                let days = below.get(&handle).copied().unwrap_or(0) + 1;
                longest = longest.max(days);
                waiting.insert(handle, days);
            }
        }
        below = waiting;
    }
    let hours = 100.0 * 24.0;
    for level in EducationTier::ALL {
        let [keys, visits, commutes] = std::array::from_fn(|kind| {
            (job_search_work()[level as usize][kind] - start[level as usize][kind]) as f64
        });
        eprintln!(
            "MIXED_JOBS {level:?}: {:.2} keys an hour, {:.1} board members and {:.1} commutes a key",
            keys / hours,
            visits / keys.max(1.0),
            commutes / keys.max(1.0)
        );
    }
    eprintln!(
        "MIXED_JOBS worker days by schooling and job level {tiers:?}, open job days by level {open_days:?}, longest row of days below an open job {longest}, last {:?}",
        town.record()
    );
    let [passes, offers, bound_hits] = std::array::from_fn(|i| walks()[i] - walked[i]);
    eprintln!(
        "MIXED_JOBS housing need: {offers} offers in {passes} planning passes, {bound_hits} walks \
         ended at their bound; open jobs by level over the last 30 days {last_open:?}"
    );
    assert!(tiers[1][1] > 0 && tiers[2][2] > 0, "{tiers:?}");
}

// The workers by level are not saved: a load counts them from the residents' job levels, and the
// town goes on for thirty days as the running one.
#[test]
fn a_saved_town_with_mixed_jobs_continues_identically() {
    stand_on_test_economy(TestEconomy::MixedJobs);
    let town = busy_town();
    let workers = |town: &GrowthScenario| {
        let buildings = &town.core.allocator.buildings;
        buildings.iter().map(|b| b.schooled_workers).fold([0; 2], |a, b| [a[0] + b[0], a[1] + b[1]])
    };
    assert!(workers(&town)[0] > 0, "{:?}", workers(&town));
    assert_growth_continues_after_reload_into(town, GrowthScenario::starter_town);
}
