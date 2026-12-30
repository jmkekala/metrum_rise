// SPDX-License-Identifier: GPL-3.0-or-later

//! A family with a home that leaves the city because it is unhappy (`CIV-03`,
//! `docs/happiness.md`) leaves whole, whatever its members are doing.

use super::*;
use crate::simulation::core::handles::Handle;
use crate::simulation::core::scheduler::SLOTS_PER_HOUR;
use crate::simulation::economy::hiring::removals_allowed;
use crate::simulation::economy::households::{Household, REPLENISHMENT_SHOPPING_TO_STORE};

// What a family leaves behind, as it stands.
struct Family {
    handle: Handle<Household>,
    members: Vec<AgentHandle>,
    home: usize,
}

fn family(core: &SimCore, id: usize) -> Family {
    Family {
        handle: core.households.handles.handle(id),
        members: core.agents.household_members(id).map(|i| core.agents.handles.handle(i)).collect(),
        home: core.households.households[id].home_building_id,
    }
}

fn car_is_out(core: &SimCore, id: usize) -> bool {
    let car = core.parking.household_car(core.households.handles.handle(id).to_bits());
    core.parking.borrowed_by(car).is_some()
}

// By day, a family with a child in school and a parent at work, one whose shopper is on the way to
// a reserved basket and one whose car is out leave through the queue in the same slot; one that
// is content again stays. Jobs, school places, homes, the basket and the cars go back, and no
// bin and no grave moves. The town goes on from a save as it runs.
#[test]
fn an_unhappy_family_with_a_home_leaves_whole() {
    let (mut core, schools) = two_schools();
    for child in of_school_age(&core) {
        ask(&mut core, child);
    }
    let day = core.time.day_index;
    run_to_hour(&mut core, day, 9);
    let housed = |core: &SimCore, id: usize| {
        household_is_housed(&core.households.households[id], &core.allocator)
    };
    let [school, basket, car] = loop {
        assert!(core.time.day_index == day, "no minute of the day had all three families");
        core.step_frame(FRAME_DT_S);
        if !removals_allowed(core.events.next_slot() % SLOTS_PER_HOUR) {
            continue;
        }
        let count = core.households.households.len();
        let pick = |test: &dyn Fn(usize) -> bool| {
            (0..count).filter(|&id| housed(&core, id) && test(id)).collect::<Vec<_>>()
        };
        let pupils = pick(&|id| {
            let members = || core.agents.household_members(id);
            members().any(|i| {
                core.agents.activity[i] == crate::simulation::economy::agents::ACTIVITY_SCHOOL
                    && schools.contains(&core.agents.current_building[i])
            }) && members().any(|i| core.agents.activity[i] == ACTIVITY_WORK)
        });
        let baskets = pick(&|id| {
            let household = &core.households.households[id];
            household.replenishment_state == REPLENISHMENT_SHOPPING_TO_STORE
        });
        let cars = pick(&|id| car_is_out(&core, id));
        let found = pupils.iter().find_map(|&a| {
            let b = *baskets.iter().find(|&&b| b != a)?;
            let c = *cars.iter().find(|&&c| c != a && c != b)?;
            Some([a, b, c])
        });
        if let Some(found) = found {
            break found;
        }
    };
    let leaving = [school, basket, car];
    let content = (0..core.households.households.len())
        .find(|&id| housed(&core, id) && !leaving.contains(&id))
        .unwrap();
    for id in leaving.into_iter().chain([content]) {
        core.households.households[id].happiness.score = 19;
        core.households.queue_exit(id);
    }
    core.households.households[content].happiness.score = 20;
    let families = leaving.map(|id| family(&core, id));
    let stays = family(&core, content);
    let supplies = load_runtime_economy_catalog()
        .unwrap()
        .resource_runtime_id_for_id("household_supplies")
        .unwrap();
    let reserved = &core.households.households[basket];
    let (store, amount) = (reserved.reserved_store_building_id, reserved.reserved_amount);
    assert!(amount > 0.0);
    let before = |core: &SimCore| {
        let buildings = &core.allocator.buildings;
        (
            buildings.iter().map(|b| b.occupancy).collect::<Vec<_>>(),
            buildings[store].inventory_units(supplies),
            core.saved_garbage(),
            core.households.graveyards.outside_full,
            (core.households.households.len(), core.agents.len()),
        )
    };
    let (homes, stock, garbage, graves, (households, residents)) = before(&core);

    core.serve_departure_queue(8);

    let (homes_after, stock_after, garbage_after, graves_after, left) = before(&core);
    let members: usize = families.iter().map(|family| family.members.len()).sum();
    assert_eq!(left, (households - 3, residents - members));
    for family in &families {
        assert!(core.households.handles.resolve(family.handle).is_none(), "it left");
        assert!(family.members.iter().all(|&m| core.agents.resolve_agent(m).is_none()));
    }
    let mut expected = homes;
    for family in &families {
        expected[family.home] -= 1;
    }
    assert_eq!(homes_after, expected, "their homes are free");
    assert!((stock_after - stock - amount).abs() < 1e-3, "the basket is back in the store");
    assert!(garbage_after == garbage && graves_after == graves);
    assert_pupils_match_recount(&core);
    assert_worker_counts_match_assignments(&core.agents, &core.allocator, &core.households);
    assert_eq!(core.households.left_by_day[0], 3);
    assert!(core.households.exits.is_empty());
    let id = core.households.handles.resolve(stays.handle).expect("content again, it stays");
    assert_eq!(core.agents.household_members(id).count(), stays.members.len());

    // Their cars go with the next frames.
    for _ in 0..4 {
        core.step_frame(FRAME_DT_S);
    }
    for family in &families {
        assert!(core.parking.household_car(family.handle.to_bits()).is_none(), "no car stays");
    }
    assert_growth_continues_after_reload_into(GrowthScenario { core, departures: 0 }, town);
}
