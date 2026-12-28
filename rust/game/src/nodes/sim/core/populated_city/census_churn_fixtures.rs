// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `census_churn` that other test modules use too.

use crate::debug::work::{WORK_COUNT, Work, snapshot, window_snapshot};
use crate::nodes::sim::core::frame::FRAME_DT_S;
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::core::scheduler::SLOTS_PER_HOUR;

const COUNTED: [(Work, &str); 15] = [
    (Work::BuildingsPlaced, "buildings_placed"),
    (Work::BuildingsRemoved, "buildings_removed"),
    (Work::HouseholdsRemoved, "households_removed"),
    (Work::StructuralChanges, "structural_changes"),
    (Work::CensusRestarts, "census_restarts"),
    (Work::LiveCensuses, "live_censuses"),
    (Work::PlanningPasses, "planning_passes"),
    (Work::ResidentialPlanningSkips, "residential_planning_skips"),
    (Work::CommercialPlanningSkips, "commercial_planning_skips"),
    (Work::IndustrialPlanningSkips, "industrial_planning_skips"),
    (Work::ActionsPlanningSkips, "actions_planning_skips"),
    (Work::ConstructionEpochs, "construction_epochs"),
    (Work::ConstructionEpochSkips, "construction_epoch_skips"),
    (Work::ReproofDrops, "reproof_drops"),
    (Work::CensusBuildings, "census_buildings"),
];

fn delta(after: &[u64; WORK_COUNT], before: &[u64; WORK_COUNT], work: Work) -> u64 {
    after[work as usize] - before[work as usize]
}

/// Steps `core` frame by frame over `hours` whole hours and prints one `CENSUS_CHURN` JSON line:
/// totals and window totals of each counter, and the hours with any structural change in the
/// window or any planning pass or construction epoch skipped on books not valid for the live
/// city. Returns the skips.
pub(in crate::nodes::sim::core) fn report_census_churn(
    core: &mut SimCore,
    hours: u32,
    label: &str,
) -> u64 {
    let hour = |core: &SimCore| core.time.absolute_slot() / SLOTS_PER_HOUR;
    // Start at an hour boundary so every counted hour is whole.
    let first = hour(core);
    while hour(core) == first {
        core.step_frame(FRAME_DT_S);
    }
    let (start, start_window) = (snapshot(), window_snapshot());
    let mut hours_with = [0_u32; 2];
    let mut current = hour(core);
    let (mut before, mut before_window) = (start, start_window);
    let mut counted = 0;
    while counted < hours {
        core.step_frame(FRAME_DT_S);
        if hour(core) == current {
            continue;
        }
        current = hour(core);
        counted += 1;
        let (after, after_window) = (snapshot(), window_snapshot());
        for (seen, any) in hours_with.iter_mut().zip([
            delta(&after_window, &before_window, Work::StructuralChanges) > 0,
            skips(&after, &before) > 0,
        ]) {
            *seen += u32::from(any);
        }
        (before, before_window) = (after, after_window);
    }
    let (end, end_window) = (snapshot(), window_snapshot());
    let totals: serde_json::Map<_, _> = COUNTED
        .iter()
        .map(|&(work, name)| {
            (
                name.to_string(),
                serde_json::json!([
                    delta(&end, &start, work),
                    delta(&end_window, &start_window, work)
                ]),
            )
        })
        .collect();
    eprintln!(
        "CENSUS_CHURN {}",
        serde_json::json!({
            "label": label,
            "hours": hours,
            "buildings": core.allocator.buildings.len(),
            "households": core.households.households.len(),
            "totals_and_window": totals,
            "hours_with_window_structural_change": hours_with[0],
            "hours_with_skip": hours_with[1],
        })
    );
    skips(&end, &start)
}

// Planning slots and construction epochs skipped between two snapshots.
pub(super) fn skips(after: &[u64; WORK_COUNT], before: &[u64; WORK_COUNT]) -> u64 {
    [
        Work::ResidentialPlanningSkips,
        Work::CommercialPlanningSkips,
        Work::IndustrialPlanningSkips,
        Work::ActionsPlanningSkips,
        Work::ConstructionEpochSkips,
    ]
    .into_iter()
    .map(|work| delta(after, before, work))
    .sum()
}
