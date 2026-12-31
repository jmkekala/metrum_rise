// SPDX-License-Identifier: GPL-3.0-or-later

//! Households' happiness in a living city (`CIV-03`, `docs/happiness.md`): the same scores on any
//! worker count and across a save, what a family's own people give its causes, and what the city's
//! happiness does to its newcomers.

use super::super::populated_city::PopulatedCity;
use super::generated_plot_fixtures::in_pool;
use super::save_fixtures::save;
use super::*;
use crate::simulation::economy::agents::AGE_CHILD;
use crate::simulation::economy::definitions::{
    EducationTier, load_runtime_economy_catalog, load_runtime_economy_tuning,
};
use crate::simulation::economy::households::happiness::{
    CauseInputs, CityHappiness, HomeHappiness, LEFT_DAYS,
};

// Each household's score, services, money and home.
fn scores(core: &SimCore) -> Vec<(u8, u16, u32, usize)> {
    (core.households.households.iter())
        .map(|h| {
            let happiness = h.happiness;
            (happiness.score, happiness.services_served, h.budget.to_bits(), h.home_building_id)
        })
        .collect()
}

fn run_until(core: &mut SimCore, day: u32, hour: u16) {
    while (core.time.day_index, core.time.minute_of_day) < (day, hour * 60) {
        core.step_frame(0.05);
    }
}

// What a day after a save shows: the scores, who left by day and how happy the city is.
type Seen = (Vec<(u8, u16, u32, usize)>, [u32; LEFT_DAYS], CityHappiness);

// Saved at noon after `trouble` and loaded, the city has the unbroken one's scores a day later; on 1
// and on 6 workers. What the day after shows, and the housing reviews that waited at the save.
fn same_on_any_pool_and_across_a_save_at_noon(trouble: fn(&mut SimCore)) -> (Seen, usize) {
    let seen = |core: &SimCore| -> Seen {
        let city = core.demand.city_happiness(&core.households);
        (scores(core), core.households.left_by_day, city)
    };
    let run = |workers: usize| {
        in_pool(workers, || {
            let (mut core, _) = PopulatedCity::build(500).into_core();
            let speed = core.time.speed_multiplier;
            let day = core.time.day_index + 1;
            run_until(&mut core, day, 12);
            trouble(&mut core);
            let waiting = core.households.housing_reviews.len();
            let path = std::env::temp_dir()
                .join(format!("metrum-happiness-{workers}-{}.sqlite", std::process::id()));
            save(&mut core, &path);
            let at_noon = seen(&core);
            run_until(&mut core, day + 1, 13);
            let unbroken = seen(&core);
            assert_ne!(at_noon, unbroken);
            core.load_game_internal(path.to_str().unwrap()).unwrap();
            std::fs::remove_file(&path).unwrap();
            assert_eq!(seen(&core), at_noon, "as saved");
            core.time.speed_multiplier = speed;
            run_until(&mut core, day + 1, 13);
            assert!(seen(&core) == unbroken, "the load moved a score, {workers} workers");
            (unbroken, waiting)
        })
    };
    let alone = run(1);
    assert!(alone == run(6), "the worker count moved a score");
    alone
}

#[test]
fn scores_are_the_same_on_any_pool_and_across_a_save_at_noon() {
    let ((scores, ..), _) = same_on_any_pool_and_across_a_save_at_noon(|_| {});
    assert!(scores.iter().any(|row| row.0 > 50) && scores.iter().any(|row| row.1 != 0));
}

// The same with heavy smoke over half the city, most families unhappy, some very, families that
// left on five of the last ten days, and a housing review waiting as the city is saved.
#[test]
fn an_unhappy_city_goes_on_from_a_save_as_it_runs() {
    let ((after, left, city), waiting) = same_on_any_pool_and_across_a_save_at_noon(|core| {
        core.households.left_by_day = [4, 0, 2, 0, 1, 0, 3, 0, 0, 5];
        for (id, household) in core.households.households.iter_mut().enumerate() {
            household.happiness.score = (id % 5 * 10) as u8;
        }
        let width = core.pollution.grid.width;
        for (cell, smoke) in core.pollution.grid.data.iter_mut().enumerate() {
            *smoke = if cell % width < width / 2 { 90.0 } else { 0.0 };
        }
        let slot = core.time.absolute_slot();
        for id in 0..core.households.households.len() {
            core.households.request_housing_review(id, slot);
        }
    });
    assert!(waiting > 0, "no review waited at the save");
    assert!(left[0] > 0 && left[1..] == [left[1], 0, 2, 0, 1, 0, 3, 0, 0], "{left:?}");
    assert!(city.left > 0 && city.unhappy > 0 && city.households as usize <= after.len());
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
    // Its illness is felt from the second day on (`CIV-04`).
    for (ill, felt) in [(0, false), (1, false), (2, true), (5, true)] {
        core.agents.ill[worker] = ill;
        assert_eq!(read(&core, id).ill_untreated, felt, "day {ill}");
    }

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

    // A home says what it lacks to rise, only while its families' mean lacks it, and an empty one,
    // a shop or a home without a better model never (`CIV-09`).
    let lacking = |core: &mut SimCore, building: usize, score: u8| {
        for household in &mut core.households.households {
            if household.home_building_id == building {
                household.happiness.score = score;
            }
        }
        core.happiness_to_rise(building, &core.home_happiness(building))
    };
    let building = (core.households.households.iter())
        .find(|h| h.member_count > 0 && h.home_building_id < core.allocator.buildings.len())
        .map(|h| h.home_building_id)
        .expect("a family with a home");
    assert_eq!(lacking(&mut core, building, 0), None, "this pack has no better model");
    // Its own model again as level 2 and 3; the home stands as level 1, then as level 2.
    let own = core.allocator.buildings[building].asset_id.clone();
    let mut twin = core.allocator.registry.get(&own).unwrap().manifest.clone();
    assert_eq!(twin.building.as_ref().unwrap().level, 1);
    for (level, limit) in [(2, 40), (3, 50)] {
        twin.asset_id = format!("happier-home-{level}");
        twin.building.as_mut().unwrap().level = level;
        core.allocator.registry.register("test", twin.clone(), String::new());
        assert_eq!(lacking(&mut core, building, limit - 1), Some(limit));
        assert_eq!(lacking(&mut core, building, limit), None);
        assert_eq!(core.happiness_to_rise(building, &HomeHappiness::default()), None);
        core.allocator.buildings[building].asset_id = format!("test:happier-home-{level}");
    }
    let shop = (0..core.allocator.buildings.len())
        .find(|&b| core.allocator.buildings[b].zone_type == ZoneType::Commercial)
        .expect("a shop");
    assert_eq!(lacking(&mut core, shop, 0), None);
}
