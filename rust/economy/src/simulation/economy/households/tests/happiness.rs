// SPDX-License-Identifier: GPL-3.0-or-later

//! The causes of happiness and the score's walk (`CIV-03`, `docs/happiness.md`).

use super::super::happiness::{
    CAUSES, CauseInputs, Felt, HomeHappiness, HomeInputs, Surroundings, step, target,
};
use crate::simulation::economy::definitions::{
    HappinessRuntimeTuning, load_runtime_economy_tuning,
};

fn tuning() -> HappinessRuntimeTuning {
    load_runtime_economy_tuning().unwrap().happiness.clone()
}

// A couple and a child at school in a home of level 2 with 14 days saved, 15 minutes from work,
// 300 m from a grocery store and with 4 of 6 services.
const HOME: HomeInputs = HomeInputs {
    stay_days: 3.0,
    power_owed: 0.0,
    trip_minutes: Some(15),
    store_m: Some(300.0),
    lacks_school: false,
    services: [4, 6],
    around: Surroundings { smoke: 0.0, noise: 0.0, garbage_left: false },
};
const WELL: CauseInputs = CauseInputs {
    no_food: false,
    on_food_aid: false,
    reserve_days: 14.0,
    adults: 2,
    jobless: 0,
    dead: [0, 0],
    home: Some(HOME),
};

fn at(home: HomeInputs) -> CauseInputs {
    CauseInputs { home: Some(home), ..WELL }
}

fn felt(inputs: &CauseInputs, cause: &str) -> Felt {
    let (_, points) = CAUSES.iter().find(|(name, _)| *name == cause).unwrap();
    points(inputs, &tuning())
}

// The score on each of the first `days` days from the start.
fn course(target: u8, days: usize) -> Vec<u8> {
    let tuning = tuning();
    let mut score = tuning.start;
    (0..days)
        .map(|_| {
            score = step(score, target, &tuning);
            score
        })
        .collect()
}

#[test]
fn five_households_reach_their_targets_three_points_a_day() {
    let t = tuning();
    let goes = |inputs: &CauseInputs| target(inputs, &t);
    assert_eq!(goes(&WELL), 50 + 4 + 4 + 5 + 8);
    assert_eq!(course(71, 8), [53, 56, 59, 62, 65, 68, 71, 71]);

    // 300 m from a pulp mill at full output, where both work.
    let mill = Surroundings { smoke: 67.5, ..HOME.around };
    let mill = at(HomeInputs { around: mill, store_m: Some(900.0), services: [2, 6], ..HOME });
    assert_eq!(goes(&mill), 50 - 25 + 4 + 4 + 4);
    assert_eq!(course(37, 5), [47, 44, 41, 38, 37]);

    let poor = HomeInputs {
        stay_days: 0.5, trip_minutes: None, store_m: Some(900.0), services: [0, 2], ..HOME
    };
    let poor = CauseInputs { adults: 1, jobless: 1, reserve_days: 0.3, ..at(poor) };
    assert_eq!(goes(&poor), 50 - 16 - 10);
    assert_eq!(course(24, 9)[7..], [26, 24]);
    let owing = |power_owed| {
        CauseInputs { home: poor.home.map(|home| HomeInputs { power_owed, ..home }), ..poor }
    };
    assert_eq!((goes(&owing(3.0)), goes(&owing(0.01)), goes(&owing(1e-4))), (18, 18, 24));
    assert_eq!(course(18, 11)[9..], [20, 18]);

    // A very long trip, and 40 m from a road of noise level 83.
    let loud = Surroundings { noise: 73.0, ..HOME.around };
    let far = HomeInputs { trip_minutes: Some(310), around: loud, services: [2, 6], ..HOME };
    let far = CauseInputs { reserve_days: 5.0, ..at(far) };
    assert_eq!(goes(&far), 50 - 12 - 9 + 5 + 4);

    // Beside a grocery store, on its street of noise level 47, at an ordinary way from work.
    let shop = Surroundings { noise: 47.0, ..HOME.around };
    let shop = HomeInputs { trip_minutes: Some(90), around: shop, services: [2, 6], ..HOME };
    let shop = CauseInputs { reserve_days: 5.0, ..at(shop) };
    assert_eq!(goes(&shop), 50 + 5 + 4);
    assert_eq!(course(59, 3), [53, 56, 59]);
}

#[test]
fn each_cause_turns_at_its_limits() {
    let home = |change: fn(&mut HomeInputs)| {
        let mut home = HOME;
        change(&mut home);
        at(home)
    };
    for (minutes, points) in
        [(None, 0), (Some(0), 4), (Some(60), 4), (Some(61), 0), (Some(180), 0), (Some(181), -6),
         (Some(300), -6), (Some(301), -12)]
    {
        let inputs = at(HomeInputs { trip_minutes: minutes, ..HOME });
        assert_eq!(felt(&inputs, "trip").points, points, "{minutes:?}");
    }
    for (metres, points) in
        [(Some(400.0), 5), (Some(401.0), 0), (Some(1_500.0), 0), (Some(1_501.0), -5), (None, -8)]
    {
        let inputs = at(HomeInputs { store_m: metres, ..HOME });
        assert_eq!(felt(&inputs, "grocery").points, points, "{metres:?}");
    }
    assert_eq!(felt(&home(|h| h.around.smoke = 30.0), "smoke").points, -13);
    assert_eq!(felt(&home(|h| h.around.smoke = 100.0), "smoke").points, -25);
    assert_eq!(felt(&home(|h| h.around.noise = 50.0), "noise").points, 0);
    assert_eq!(felt(&home(|h| h.around.noise = 95.0), "noise").points, -15);
    assert_eq!(felt(&home(|h| h.around.garbage_left = true), "garbage").points, -5);
    assert_eq!(felt(&home(|h| h.lacks_school = true), "school").points, -8);
    let one = CauseInputs { jobless: 1, no_food: true, on_food_aid: true, ..WELL };
    assert_eq!(["work", "food", "food_aid"].map(|cause| felt(&one, cause).points), [-8, -15, -6]);

    // Yesterday's dead: nobody died, none outside, one of many, half and all outside.
    for (dead, points) in
        [([0, 0], 0), ([0, 7], 0), ([1, 100], -1), ([1, 2], -3), ([5, 10], -3), ([4, 4], -5)]
    {
        assert_eq!(felt(&CauseInputs { dead, ..WELL }, "the_dead").points, points, "{dead:?}");
    }
}

// The homeless have the causes that need no home and "no home" itself, none of the home's own.
#[test]
fn a_homeless_family_feels_no_cause_of_a_home() {
    let lost = CauseInputs {
        no_food: true, on_food_aid: true, jobless: 2, dead: [1, 1], home: None, ..WELL
    };
    let felt: Vec<_> = (CAUSES.iter())
        .map(|(_, cause)| cause(&lost, &tuning()))
        .filter(|felt| felt.points != 0)
        .map(|felt| (felt.word, felt.points))
        .collect();
    assert_eq!(
        felt,
        [("no_food", -15), ("food_aid", -6), ("savings_good", 4), ("no_work", -16),
         ("no_home", -30), ("dead_outside", -5)]
    );
    assert_eq!(target(&lost, &tuning()), 0);
}

// One home shows its six largest causes, the largest first; several their means.
#[test]
fn a_building_shows_the_mean_of_its_households() {
    let t = tuning();
    let mut alone = HomeHappiness::default();
    assert_eq!(alone.score(), None);
    let bad = HomeInputs {
        lacks_school: true,
        around: Surroundings { smoke: 24.0, noise: 0.0, garbage_left: true },
        ..HOME
    };
    let bad = CauseInputs { dead: [1, 5], ..at(bad) };
    alone.add(60, &bad, &t);
    let words = |home: &HomeHappiness| -> Vec<(&str, i8)> {
        home.causes().iter().map(|felt| (felt.word, felt.points)).collect()
    };
    assert_eq!(
        words(&alone),
        [("smoke", -10), ("no_school_place", -8), ("services_near", 8), ("store_near", 5),
         ("garbage_left", -5), ("savings_good", 4)]
    );
    assert_eq!((alone.score(), alone.direction(), alone.services()), (Some(60), -1, Some([4, 6])));

    let mut flats = HomeHappiness::default();
    flats.add(50, &WELL, &t);
    flats.add(61, &CauseInputs { jobless: 2, reserve_days: 1.0, ..WELL }, &t);
    assert_eq!((flats.score(), flats.direction(), flats.services()), (Some(56), 1, None));
    assert_eq!(
        words(&flats),
        [("services_near", 8), ("no_work", -8), ("store_near", 5), ("savings_low", -5),
         ("trip_short", 4), ("savings_good", 2)]
    );
}
