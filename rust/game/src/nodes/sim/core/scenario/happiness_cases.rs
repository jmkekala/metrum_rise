// SPDX-License-Identifier: GPL-3.0-or-later

//! Households' happiness in a living city (`CIV-03`, `docs/happiness.md`): the same scores on any
//! worker count and across a save, and what a family's own people give its causes.

use super::super::populated_city::PopulatedCity;
use super::generated_plot_fixtures::in_pool;
use super::save_fixtures::save;
use super::*;
use crate::simulation::economy::agents::AGE_CHILD;
use crate::simulation::economy::definitions::{
    EducationTier, load_runtime_economy_catalog, load_runtime_economy_tuning,
};
use crate::simulation::economy::households::happiness::CauseInputs;

// Each household's score, services and money.
fn scores(core: &SimCore) -> Vec<(u8, u16, u32)> {
    (core.households.households.iter())
        .map(|h| (h.happiness.score, h.happiness.services_served, h.budget.to_bits()))
        .collect()
}

fn run_until(core: &mut SimCore, day: u32, hour: u16) {
    while (core.time.day_index, core.time.minute_of_day) < (day, hour * 60) {
        core.step_frame(0.05);
    }
}

// Saved at noon and loaded, the city has the unbroken one's scores a day later; on 1 and on 6
// workers.
#[test]
fn scores_are_the_same_on_any_pool_and_across_a_save_at_noon() {
    let run = |workers: usize| {
        in_pool(workers, || {
            let (mut core, _) = PopulatedCity::build(500).into_core();
            let speed = core.time.speed_multiplier;
            let day = core.time.day_index + 1;
            run_until(&mut core, day, 12);
            let path = std::env::temp_dir()
                .join(format!("metrum-happiness-{workers}-{}.sqlite", std::process::id()));
            save(&mut core, &path);
            let at_noon = scores(&core);
            run_until(&mut core, day + 1, 13);
            let unbroken = scores(&core);
            assert_ne!(at_noon, unbroken);
            core.load_game_internal(path.to_str().unwrap()).unwrap();
            std::fs::remove_file(&path).unwrap();
            assert_eq!(scores(&core), at_noon, "as saved");
            core.time.speed_multiplier = speed;
            run_until(&mut core, day + 1, 13);
            assert!(scores(&core) == unbroken, "the load moved a score, {workers} workers");
            unbroken
        })
    };
    let alone = run(1);
    assert!(alone.iter().any(|row| row.0 > 50) && alone.iter().any(|row| row.1 != 0));
    assert!(alone == run(6), "the worker count moved a score");
}

// Who works at home, as on a farm, has a short trip; a student at a university is no adult
// without work and lacks no school, while a child of 10 without a place does; a family that lost
// its home feels that and none of the home's own causes.
#[test]
fn a_familys_people_give_its_causes() {
    let (mut core, _) = PopulatedCity::build(500).into_core();
    let day = core.time.day_index + 1;
    run_until(&mut core, day, 0);
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let read = |core: &SimCore, id: usize| -> CauseInputs { core.cause_inputs(id, &catalog, &tuning) };

    // A household whose one worker walks to work, and no child.
    let id = (0..core.households.households.len())
        .find(|&id| {
            let h = &core.households.households[id];
            h.employed_adults == 1 && h.adult_count == 1 && h.member_count == 1
                && read(&core, id).home.is_some_and(|home| home.trip_minutes.is_some())
        })
        .expect("a worker who lives alone");
    let worker = core.agents.household_members(id).next().unwrap();
    let home = core.agents.home_building[worker];
    core.agents.cached_commute_minutes[worker] = 0;
    assert_eq!(read(&core, id).home.unwrap().trip_minutes, None, "not estimated yet");
    core.agents.work_building[worker] = home;
    assert_eq!(read(&core, id).home.unwrap().trip_minutes, Some(0), "a farmer");

    // As the lifecycle counts it, a student is in the child group.
    let today = core.time.day_index as i32;
    let schooled = |core: &mut SimCore, age: i32, school: usize, education: EducationTier| {
        core.agents.age_group[worker] = AGE_CHILD;
        core.agents.birth_day[worker] = today - age;
        core.agents.school_building[worker] = school;
        core.agents.education[worker] = education as u8;
        let household = &mut core.households.households[id];
        (household.adult_count, household.employed_adults, household.child_count) = (0, 0, 1);
        // Housed as with an elder at home.
        household.elder_count = 1;
        let inputs = read(core, id);
        (inputs.jobless, inputs.home.unwrap().lacks_school)
    };
    assert_eq!(schooled(&mut core, 20, 0, EducationTier::Secondary), (0, false), "a student");
    assert_eq!(schooled(&mut core, 10, usize::MAX, EducationTier::None), (0, true));
    assert_eq!(schooled(&mut core, 10, 0, EducationTier::None), (0, false));
    assert_eq!(schooled(&mut core, 5, usize::MAX, EducationTier::None), (0, false));

    core.households.households[id].home_building_id = usize::MAX;
    assert_eq!(read(&core, id).home, None);
}
