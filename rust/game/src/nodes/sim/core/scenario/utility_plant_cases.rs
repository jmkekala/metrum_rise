// SPDX-License-Identifier: GPL-3.0-or-later

//! A water plant staffed by load in a played town (`ECON-44`): it hires one shift's crew for a
//! small town and releases the workers over its positions, the same for any worker count and
//! across a save in the middle of the release.

use super::generated_plot_fixtures::in_pool;
use super::save_fixtures::{differing_tables, save};
use super::*;
use crate::simulation::core::scheduler::SLOTS_PER_HOUR;
use crate::simulation::economy::agents::ages::{ELDER_AGE, age_on};
use crate::simulation::economy::definitions::{EducationTier, TestEconomy, stand_on_test_economy};
use crate::simulation::economy::households::ServiceFunding;
use std::path::PathBuf;

const WATER_PLANT: &str = "test:water";

fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "metrum-utility-plant-{name}-{}.sqlite",
        std::process::id()
    ))
}

fn assert_same_saves(first: &Path, second: &Path, what: &str) {
    assert!(
        std::fs::read(first).unwrap() == std::fs::read(second).unwrap(),
        "{what}: tables differing in storage order: {:?}",
        differing_tables(first, second)
    );
}

// The test pack has no water plant: its power plant's building with the water profile.
fn register_water_plant(core: &mut SimCore) {
    let entry = core
        .allocator
        .registry
        .get("kuopio-test:building.power.power_plant_1")
        .unwrap();
    let (mut manifest, asset_dir) = (entry.manifest.clone(), entry.asset_dir.clone());
    manifest.asset_id = "water".to_owned();
    let building = manifest.building.as_mut().unwrap();
    building.service_class = Some("water".to_owned());
    building.economy_profile = Some("water_plant_basic".to_owned());
    core.allocator.registry.register("test", manifest, asset_dir);
    core.refresh_after_asset_registry();
}

fn run_hours(core: &mut SimCore, hours: u64) {
    let end = core.time.absolute_slot() + hours * SLOTS_PER_HOUR;
    while core.time.absolute_slot() < end {
        core.step_frame(FRAME_DT_S);
    }
}

// A starter town whose water plant, placed at founding, hired one shift's crew, and then holds a
// full crew, a day after its six workers over the funded positions came: they went unpaid once.
fn town_releasing_workers() -> (SimCore, usize) {
    let mut town = GrowthScenario::starter_town();
    let core = &mut town.core;
    register_water_plant(core);
    let plant = core
        .place_service_building_internal(WATER_PLANT, -700.0, 8.0)
        .unwrap();
    assert_eq!(core.households.job_funding.service_capacities[plant], 3);
    let handle = core.allocator.building_handles.handle(plant);
    run_hours(core, 15 * 24);
    let plant = core.allocator.building_handles.resolve(handle).unwrap();
    let building = &core.allocator.buildings[plant];
    assert_eq!((building.funded_job_capacity, building.worker_count), (3, 3));
    assert_eq!(
        core.service_funding_by_building()[plant],
        ServiceFunding::Positions(3)
    );
    let extra: Vec<usize> = (0..core.agents.len())
        .filter(|&agent| {
            let work = core.agents.work_building[agent];
            // Nobody who retires before the release ends (`ECON-69`).
            let age = age_on(core.agents.birth_day[agent], core.time.day_index);
            work < core.allocator.buildings.len()
                && work != plant
                && age.is_some_and(|age| age < ELDER_AGE - 5)
        })
        .take(6)
        .collect();
    assert_eq!(extra.len(), 6);
    let moved: Vec<_> = extra.iter().map(|&agent| core.agents.handles.handle(agent)).collect();
    for agent in extra {
        let (old, ill) = (core.agents.work_building[agent], core.agents.ill[agent] > 0);
        core.allocator.remove_worker(old, EducationTier::None, ill);
        core.allocator.add_worker(plant, EducationTier::None, ill);
        core.agents.assign_work_building(agent, plant, 3);
    }
    run_hours(core, 24);
    let plant = core.allocator.building_handles.resolve(handle).unwrap();
    // One of its first three may have taken another job that day.
    for worker in moved {
        let worker = core.agents.handles.resolve(worker).unwrap();
        assert_eq!(core.agents.work_building[worker], plant);
    }
    assert!(core.allocator.buildings[plant].worker_count > 3);
    (town.core, plant)
}

#[test]
fn a_plant_releases_workers_identically_on_one_and_three_workers_and_after_a_reload() {
    // The town of 3 funded positions, whose jobs ask for no schooling (`ECON-35`).
    stand_on_test_economy(TestEconomy::PlainJobs);
    let runs = [1, 3].map(|workers| {
        in_pool(workers, || {
            let (mut core, plant) = town_releasing_workers();
            let handle = core.allocator.building_handles.handle(plant);
            let mid = temp(&format!("mid-{workers}"));
            save(&mut core, &mid);
            run_hours(&mut core, 72);
            let plant = core.allocator.building_handles.resolve(handle).unwrap();
            let plant = &core.allocator.buildings[plant];
            assert_eq!((plant.funded_job_capacity, plant.worker_count), (3, 3));
            let end = temp(&format!("end-{workers}"));
            save(&mut core, &end);
            (mid, end, core.time.speed_multiplier)
        })
    });
    assert_same_saves(&runs[0].0, &runs[1].0, "1 and 3 workers, mid-release");
    assert_same_saves(&runs[0].1, &runs[1].1, "1 and 3 workers, released");
    let mut loaded = GrowthScenario::starter_town();
    register_water_plant(&mut loaded.core);
    loaded
        .core
        .load_game_internal(runs[0].0.to_str().unwrap())
        .unwrap();
    loaded.core.time.speed_multiplier = runs[0].2;
    run_hours(&mut loaded.core, 72);
    let continued = temp("continued");
    save(&mut loaded.core, &continued);
    assert_same_saves(&runs[0].1, &continued, "the unbroken and the loaded game");
    for (mid, end, _) in &runs {
        std::fs::remove_file(mid).unwrap();
        std::fs::remove_file(end).unwrap();
    }
    std::fs::remove_file(continued).unwrap();
}
