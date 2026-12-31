// SPDX-License-Identifier: GPL-3.0-or-later

//! One town with every service of the test packs goes on from a save as it runs (`CODE-45`):
//! three moments, each with many things under way at once. What a new system has under way joins
//! one of them; it gets no town of its own.

use super::balance_fixtures::assert_growth_continues_after_reload_into;
use super::cemetery_fixtures::{CHURCHYARD, cemetery, hearses, register_church};
use super::school_fixtures::{
    AT, SMALL, TOWN, UNIVERSITY, place, pupils_of, register_schools, run_to_hour,
};
use super::*;
use crate::simulation::economy::agents::{
    ACTIVITY_HOME, ACTIVITY_SCHOOL, AGE_ADULT, AGE_CHILD, AgentHandle, TRANSIT_IN_BUILDING,
};
use crate::simulation::core::scheduler::SLOTS_PER_HOUR;
use crate::simulation::economy::definitions::{TestEconomy, stand_on_test_economy};
use crate::simulation::economy::hiring::removals_allowed;
use crate::simulation::economy::households::household_is_housed;

const CEMETERY: &str = "graves:cemetery";

// The indices of `whole_town`'s services, in the order it places them.
const SMALL_SCHOOL: usize = 0;
const STUDIES: usize = 2;
const HEARSES: usize = 4;

// What must be under way at a save, by name, and whether it is.
type Conditions = Vec<(&'static str, bool)>;

fn missing(conditions: &Conditions) -> Vec<&'static str> {
    conditions.iter().filter(|(_, held)| !held).map(|&(name, _)| name).collect()
}

// The starter town on the economy with schools, cemeteries and jobs of every level together, whose
// registry holds their assets, and a street of its own for the largest of them.
fn whole_land() -> GrowthScenario {
    stand_on_test_economy(TestEconomy::WholeTown);
    let mut town = GrowthScenario::starter_town();
    town.core.allocator.registry.register("graves", cemetery(), String::new());
    register_church(&mut town.core);
    register_schools(&mut town.core);
    commit_road(&mut town.core, (200.0, 400.0), (200.0, 700.0));
    town
}

// `whole_land` with two schools, a university, a church that hands out food aid beside its
// churchyard and a cemetery with two hearses, all from its founding.
fn whole_town() -> GrowthScenario {
    let mut town = whole_land();
    for (n, (asset, at)) in [
        (SMALL, AT[0]),
        (TOWN, (-510.0, 8.0)),
        (UNIVERSITY, AT[1]),
        (CHURCHYARD, (-560.0, 8.0)),
        (CEMETERY, (192.0, 480.0)),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(place(&mut town.core, asset, at), n);
    }
    town
}

// The jobs by level, which no save holds: a load counts them from the residents' own.
fn jobs_filled(core: &SimCore) -> Conditions {
    let cemetery = &core.allocator.buildings[HEARSES];
    let [unschooled, secondary, _] = cemetery.workers_by_level();
    let elsewhere = |level: usize| {
        let businesses = core.allocator.buildings.iter().filter(|b| b.zone_type != ZoneType::None);
        businesses.map(|b| b.workers_by_level()[level]).sum::<u32>() > 0
    };
    vec![
        ("a cemetery job without schooling filled", unschooled > 0),
        ("a schooled cemetery job filled", secondary > 0),
        ("a business's job of secondary schooling filled", elsewhere(1)),
        ("a business's job of higher schooling filled", elsewhere(2)),
    ]
}

// By eight the pupils and students are on their way, people gather at the church, and a hearse is
// out. A quarter of the families begins each day tried without food or money.
#[test]
fn a_town_saved_in_the_morning_continues_identically() {
    let mut town = whole_town();
    town.run_days(8);
    let end = town.day() + 20;
    let conditions = |core: &SimCore| -> Conditions {
        let a = &core.agents;
        let outdoors = |i: usize| a.transit[i] != TRANSIT_IN_BUILDING;
        let day = core.time.day_index as i32;
        let walks = |ages: std::ops::RangeInclusive<i32>| {
            (0..a.len()).any(|i| {
                a.age_group[i] == AGE_CHILD
                    && a.activity[i] == ACTIVITY_SCHOOL
                    && a.school_building[i] != usize::MAX
                    && outdoors(i)
                    && ages.contains(&(day - a.birth_day[i]))
            })
        };
        let studies = |age: i32| {
            pupils_of(core, STUDIES).into_iter().any(|i| day - a.birth_day[i] == age)
        };
        let shopper_walks = core.households.households.iter().any(|family| {
            family.food_aid.church != usize::MAX
                && a.resolve_agent(family.shopping_agent).is_some_and(outdoors)
        });
        let mut held = vec![
            ("a pupil walks to school", walks(7..=17)),
            ("a student walks to the university", walks(18..=21)),
            ("a student of 18", studies(18)),
            ("a student of 19", studies(19)),
            ("a student of 20", studies(20)),
            ("a student of 21", studies(21)),
            (
                "a hearse drives",
                hearses(core).iter().any(|&i| a.current_lane_id[i] != usize::MAX),
            ),
            ("a shopper walks to the church", shopper_walks),
        ];
        held.extend(jobs_filled(core));
        held
    };
    let mut fewest = missing(&conditions(&town.core));
    while !fewest.is_empty() {
        assert!(town.day() < end, "within twenty days, at best without {fewest:?}");
        for family in town.core.households.households.iter_mut().step_by(4) {
            (family.budget, family.stock, family.stock_days) = (0.0, 0.0, 0.0);
        }
        let day = town.day();
        run_to_hour(&mut town.core, day, 7);
        while town.core.time.minute_of_day < 600 && !fewest.is_empty() {
            town.core.step_frame(FRAME_DT_S);
            let now = missing(&conditions(&town.core));
            if now.len() < fewest.len() {
                fewest = now;
            }
        }
        if !fewest.is_empty() {
            run_to_hour(&mut town.core, day + 1, 0);
        }
    }
    eprintln!("WHOLE_MORNING day {} minute {}", town.day(), town.core.time.minute_of_day);
    assert_eq!(missing(&conditions(&town.core)), Vec::<&str>::new(), "at the save");
    assert_growth_continues_after_reload_into(town, whole_land);
}

// The first family with a home, a child inside its school and somebody else away leaves the city
// unhappy, through the queue. Returns whether there was one, gone now.
fn an_unhappy_family_leaves(core: &mut SimCore) -> bool {
    let a = &core.agents;
    let away = |i: usize| a.current_building[i] != a.home_building[i];
    let Some(id) = (0..core.households.households.len()).find(|&id| {
        household_is_housed(&core.households.households[id], &core.allocator)
            && a.household_members(id).any(|i| {
                a.activity[i] == ACTIVITY_SCHOOL && a.current_building[i] == a.school_building[i]
            })
            && a.household_members(id).any(|i| a.age_group[i] != AGE_CHILD && away(i))
    }) else {
        return false;
    };
    let family = core.households.handles.handle(id);
    core.households.households[id].happiness.score = 19;
    core.households.queue_exit(id);
    core.serve_departure_queue(8);
    assert!(core.households.handles.resolve(family).is_none(), "the unhappy family is gone");
    true
}

const A_DEATH_WAITS: &str = "a death waits";
// The last slots of the hour's removal window: a frame serves about two.
const WINDOW_END: u64 = 8;

// Whether a household holds a grown child who may ask to move out: more than two adults.
fn grown_child_may_ask(core: &SimCore) -> bool {
    let homes = &core.households.households;
    (0..core.agents.len()).any(|i| {
        core.agents.age_group[i] == AGE_ADULT
            && core.agents.work_building[i] != usize::MAX
            && homes.get(core.agents.household_id[i]).is_some_and(|home| home.adult_count > 2)
    })
}

// Between ten and one: graves taken today and before, a resident waiting to die, a birth, an
// unhappy family gone within the hour, a grown child's request to move out in the queue, and a school
// demolished in this minute with its pupils inside.
#[test]
fn a_town_saved_at_mid_day_continues_identically() {
    let mut town = whole_town();
    town.run_days(8);
    let end = town.day() + 30;
    let conditions = |core: &SimCore| -> Conditions {
        let day = core.time.day_index as usize;
        let yards = core.households.graveyards.yards();
        let today: u32 = yards.iter().map(|yard| u32::from(yard.ring[day % 25])).sum();
        let used: u32 = yards.iter().map(|yard| yard.used()).sum();
        let mut held = vec![
            ("a grave taken today", today > 0),
            ("a grave taken before", used > today),
            (A_DEATH_WAITS, !core.households.deaths.is_empty()),
            ("a birth today", core.households.day_totals.born > 0),
        ];
        held.extend(jobs_filled(core));
        held
    };
    let inside = |core: &SimCore| -> Vec<usize> {
        let a = &core.agents;
        (pupils_of(core, SMALL_SCHOOL).into_iter())
            .filter(|&i| {
                a.transit[i] == TRANSIT_IN_BUILDING && a.current_building[i] == SMALL_SCHOOL
            })
            .collect()
    };
    let mut fewest = missing(&conditions(&town.core));
    let mut left_at = None;
    loop {
        assert!(town.day() < end, "within thirty days, at best without {fewest:?}");
        town.core.step_frame(FRAME_DT_S);
        let core = &mut town.core;
        if !(600..780).contains(&core.time.minute_of_day) {
            continue;
        }
        let now = missing(&conditions(core));
        if now.len() < fewest.len() {
            fewest = now.clone();
        }
        // Families leave and the dead are fetched in one window of the hour, so the family goes at
        // the window's end and the next death, which waits for the next window, comes after it.
        let slot = core.events.next_slot();
        let just_left = left_at.is_some_and(|left| slot < left + SLOTS_PER_HOUR - WINDOW_END);
        if !just_left {
            let ends = removals_allowed(slot) && !removals_allowed(slot + WINDOW_END);
            let ready = now.iter().all(|&name| name == A_DEATH_WAITS) && grown_child_may_ask(core);
            left_at = (ends && ready && an_unhappy_family_leaves(core)).then_some(slot);
            continue;
        }
        if !now.is_empty()
            || inside(core).len() < 6
            || core.allocator.arrival_vacancy(0).is_none()
        {
            continue;
        }
        // The queue empties in the slot that fills it unless that slot is kept free of queues, so
        // the requests are asked here, between two frames.
        for agent in 0..core.agents.len() {
            core.households.request_move_out(agent, &core.agents);
        }
        if !core.households.move_outs.is_empty() {
            break;
        }
    }
    let core = &mut town.core;
    let pupils: Vec<AgentHandle> =
        inside(core).into_iter().map(|i| core.agents.handles.handle(i)).collect();
    assert!(pupils.len() >= 6, "pupils inside the school");
    assert_eq!(core.allocator.buildings[SMALL_SCHOOL].asset_id, SMALL);
    let buildings = core.allocator.buildings.len();
    assert!(core.bulldoze_building(SMALL_SCHOOL));
    // As the game's own save and its next frame do first (`TRAFFIC-66`).
    core.settle_displaced_cars();
    assert_eq!(core.allocator.buildings.len(), buildings - 1);
    let sent_home = pupils.iter().all(|&pupil| {
        let i = core.agents.resolve_agent(pupil).unwrap();
        core.agents.school_building[i] == usize::MAX
            && core.agents.activity[i] == ACTIVITY_HOME
            && core.agents.transit[i] != TRANSIT_IN_BUILDING
    });
    let without_place = (0..core.agents.len())
        .filter(|&i| {
            core.agents.age_group[i] == AGE_CHILD
                && core.agents.home_building[i] != usize::MAX
                && core.agents.school_building[i] == usize::MAX
                && (7..=17).contains(&(core.time.day_index as i32 - core.agents.birth_day[i]))
        })
        .count();
    let mut held = conditions(core);
    held.extend([
        (
            "an unhappy family left within the hour",
            left_at.is_some() && core.households.left_by_day[0] > 0,
        ),
        ("a move-out waits", !core.households.move_outs.is_empty()),
        ("a home is free for it", core.allocator.arrival_vacancy(0).is_some()),
        ("the demolished school's pupils are on their way home", sent_home),
        ("children without a place, who ask again", without_place > 0),
    ]);
    eprintln!("WHOLE_MID_DAY day {} minute {}", core.time.day_index, core.time.minute_of_day);
    assert_eq!(missing(&held), Vec::<&str>::new(), "at the save");
    assert_growth_continues_after_reload_into(town, whole_land);
}

// `ECON-36`: on the second evening the founded town still grows: buildings under construction,
// others queued, and among those a store that a contest round opened. Its next proofs contest the
// same budget again from the queue order alone, which is all a save keeps of it, so the loaded
// town places it. No later moment of the town has such a store: once the shops stand, they serve
// everybody.
#[test]
fn a_town_saved_while_it_grows_continues_identically() {
    let mut town = whole_town();
    let conditions = |core: &SimCore| -> Conditions {
        let queued = &core.pending_demand_spawns;
        let contested = |parcel| {
            core.demand.contest_openings.iter().any(|(opened, _)| opened.parcel_id == parcel)
        };
        vec![
            (
                "a building under construction",
                core.allocator.buildings.iter().any(|building| building.is_under_construction()),
            ),
            ("growth queued", queued.iter().any(|spawn| !contested(spawn.action.parcel_id))),
            ("a contest store queued", queued.iter().any(|spawn| contested(spawn.action.parcel_id))),
        ]
    };
    while !missing(&conditions(&town.core)).is_empty() {
        assert!(town.day() < 4, "within three days: without {:?}", missing(&conditions(&town.core)));
        town.core.step_frame(FRAME_DT_S);
    }
    eprintln!("WHOLE_GROWTH day {} minute {}", town.day(), town.core.time.minute_of_day);
    assert_growth_continues_after_reload_into(town, whole_land);
}
