// SPDX-License-Identifier: GPL-3.0-or-later

//! Smoke of workplaces in a living city (`CIV-02`): the same grids on any worker count and across
//! a save in either half of the day's sweep, and what the baseline cities give off.

use super::super::populated_city::PopulatedCity;
use super::generated_plot_fixtures::in_pool;
use super::save_fixtures::save;
use super::*;
use crate::simulation::economy::definitions::load_runtime_economy_catalog;

// Both smoke grids and the sweep's place in its day, bit for bit.
fn smoke_state(core: &SimCore) -> (Vec<u32>, Vec<u32>, String) {
    let bits = |cells: &[f32]| cells.iter().map(|cell| cell.to_bits()).collect();
    (
        bits(&core.pollution.grid.data),
        bits(&core.pollution.back.data),
        format!("{:?}", core.environment_sweep),
    )
}

fn run_until(core: &mut SimCore, day: u32, hour: u16) {
    while (core.time.day_index, core.time.minute_of_day) < (day, hour * 60) {
        core.step_frame(0.05);
    }
}

// Buildings that gave off smoke yesterday.
fn working_sources(core: &SimCore) -> usize {
    let catalog = load_runtime_economy_catalog().unwrap();
    core.allocator
        .buildings
        .iter()
        .filter(|building| {
            building.recent_activity > 0.0
                && catalog
                    .profile_by_runtime_id(building.economy_profile_runtime_id)
                    .is_some_and(|profile| profile.smoke.is_some())
        })
        .count()
}

// Saved at 06:00, while the sources are folded, and at 18:00, while the rows are finished, the
// loaded city has the unbroken one's smoke at the end of the next day; on 1 and on 6 workers.
#[test]
fn smoke_is_the_same_on_any_pool_and_across_a_save_mid_sweep() {
    let run = |workers: usize| {
        in_pool(workers, || {
            let (mut core, _) = PopulatedCity::build(500).into_core();
            let speed = core.time.speed_multiplier;
            let day = core.time.day_index + 1;
            let saves = [6, 18].map(|hour| {
                run_until(&mut core, day, hour);
                assert!(core.environment_sweep.frozen.is_some(), "a sweep in progress");
                let path = std::env::temp_dir().join(format!(
                    "metrum-smoke-{workers}-{hour}-{}.sqlite",
                    std::process::id()
                ));
                save(&mut core, &path);
                path
            });
            run_until(&mut core, day + 2, 1);
            let unbroken = smoke_state(&core);
            assert!(working_sources(&core) > 0, "a city without a working source");
            assert!(core.pollution.grid.data.iter().any(|&cell| cell > 0.0));
            for path in saves {
                core.load_game_internal(path.to_str().unwrap()).unwrap();
                std::fs::remove_file(&path).unwrap();
                core.time.speed_multiplier = speed;
                run_until(&mut core, day + 2, 1);
                assert!(smoke_state(&core) == unbroken, "{} {workers}", path.display());
            }
            unbroken
        })
    };
    assert!(run(1) == run(6), "the worker count moved the smoke");
}

// What the baseline cities on the frozen Kuopio stock give off at the start of day 12.
#[test]
#[ignore = "manual report, release build: prints the smoke of the 10,000 and 30,000 cities"]
fn print_smoke_of_the_baseline_cities() {
    let catalog = load_runtime_economy_catalog().unwrap();
    for residents in [10_000, 30_000] {
        let (mut core, _) = PopulatedCity::build(residents).into_core();
        run_until(&mut core, 12, 0);
        let mut sources = std::collections::BTreeMap::<&str, (u32, f32)>::new();
        let (mut households, mut over) = (0, [0_u32; 3]);
        for building in &core.allocator.buildings {
            if let Some(profile) =
                catalog.profile_by_runtime_id(building.economy_profile_runtime_id)
                && profile.smoke.is_some()
            {
                let row = sources.entry(&profile.id).or_default();
                row.0 += 1;
                row.1 += building.recent_activity;
            }
            if building.occupancy > 0 {
                let (gx, gz) = core
                    .config
                    .world_to_env_grid(building.center_x, building.center_y);
                let smoke = core
                    .pollution
                    .grid
                    .get(gx.round() as usize, gz.round() as usize)
                    .copied()
                    .unwrap_or(0.0);
                households += building.occupancy;
                for (count, level) in over.iter_mut().zip([0.0, 20.0, 60.0]) {
                    if smoke > level {
                        *count += building.occupancy;
                    }
                }
            }
        }
        let highest = core.pollution.grid.data.iter().copied().fold(0.0, f32::max);
        let share = over.map(|count| 100.0 * f64::from(count) / f64::from(households));
        eprintln!(
            "SMOKE residents={residents} buildings={} handles={} working_sources={} \
             highest={highest:.1} households={households} \
             over_0={:.1}% over_20={:.1}% over_60={:.1}%",
            core.allocator.buildings.len(),
            core.allocator.building_handles.capacity(),
            working_sources(&core),
            share[0],
            share[1],
            share[2]
        );
        for (profile, (count, activity)) in sources {
            let mean = activity / count as f32;
            eprintln!("SMOKE   {profile}: {count}, mean output {mean:.2}");
        }
    }
}
