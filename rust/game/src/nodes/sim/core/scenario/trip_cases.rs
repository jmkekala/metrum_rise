// SPDX-License-Identifier: GPL-3.0-or-later

//! Trips checked at their arrivals (`PERF-40`): a game saved with trips under way settles every
//! one of them after a load, as the unbroken game does, though no poll of a trip is saved. And a
//! town's commutes on foot, walked and ridden (`ROAD-153`).

use super::GrowthScenario;
use super::census_fixtures::busy_town;
use super::save_fixtures::{differing_tables, save};
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::frame::FRAME_DT_S;
use crate::simulation::core::scheduler::SLOTS_PER_HOUR;
use crate::simulation::economy::agents::tick::agent_arrival_minute;
use crate::simulation::economy::agents::{ACTIVITY_WORK, TRANSIT_IN_BUILDING};
use crate::simulation::economy::definitions::{
    load_runtime_economy_catalog, load_runtime_economy_tuning,
};
use crate::simulation::economy::households::{
    REPLENISHMENT_SHOPPING_RETURNING, REPLENISHMENT_SHOPPING_TO_STORE,
};
use std::collections::BTreeMap;

// The trips under way: shopping households, shipments with a carrier on the road, arrival
// carriers, visitors on their way, by handle bits or shipment id.
#[derive(Debug, Default)]
struct OpenTrips {
    shoppers: Vec<u64>,
    shipments: Vec<u64>,
    carriers: Vec<u64>,
    visitors: Vec<u64>,
}

fn open_trips(core: &SimCore) -> OpenTrips {
    let households = &core.households;
    let agents = &core.agents;
    OpenTrips {
        shoppers: (0..households.households.len())
            .filter(|&hid| {
                matches!(
                    households.households[hid].replenishment_state,
                    REPLENISHMENT_SHOPPING_TO_STORE | REPLENISHMENT_SHOPPING_RETURNING
                )
            })
            .map(|hid| households.handles.handle(hid).to_bits())
            .collect(),
        shipments: core
            .logistics
            .shipments
            .iter()
            .filter(|shipment| shipment.status.is_open() && !shipment.carrier.is_none())
            .map(|shipment| shipment.id)
            .collect(),
        carriers: agents
            .arrival_carriers
            .iter()
            .map(|carrier| carrier.to_bits())
            .collect(),
        visitors: (0..agents.len())
            .filter(|&i| households.visitor_on_its_way(i, agents))
            .map(|i| agents.handles.handle(i).to_bits())
            .collect(),
    }
}

// Marks the trips of `open` that `core` has settled since: a household out of its shopping
// states, a shipment closed, a carrier that brought its household in, a visitor off its way.
fn mark_settled(core: &SimCore, open: &OpenTrips, settled: &mut OpenTrips) {
    use crate::simulation::core::handles::Handle;
    let mark = |list: &[u64], done: &mut Vec<u64>, test: &dyn Fn(u64) -> bool| {
        for &key in list {
            if !done.contains(&key) && test(key) {
                done.push(key);
            }
        }
    };
    let households = &core.households;
    let agents = &core.agents;
    mark(&open.shoppers, &mut settled.shoppers, &|key| {
        households.handles.resolve(Handle::from_bits(key)).is_none_or(|hid| {
            !matches!(
                households.households[hid].replenishment_state,
                REPLENISHMENT_SHOPPING_TO_STORE | REPLENISHMENT_SHOPPING_RETURNING
            )
        })
    });
    mark(&open.shipments, &mut settled.shipments, &|id| {
        core.logistics
            .shipment_index(id)
            .is_none_or(|idx| !core.logistics.shipments[idx].status.is_open())
    });
    mark(&open.carriers, &mut settled.carriers, &|key| {
        agents
            .resolve_agent(Handle::from_bits(key))
            .is_none_or(|i| agents.pending_household_size[i] == 0)
    });
    mark(&open.visitors, &mut settled.visitors, &|key| {
        agents
            .resolve_agent(Handle::from_bits(key))
            .is_none_or(|i| !households.visitor_on_its_way(i, agents))
    });
}

#[test]
fn a_game_saved_with_trips_under_way_settles_every_trip_as_the_unbroken_game_does() {
    let path = |name: &str| {
        std::env::temp_dir().join(format!("metrum-trip-arrivals-{name}-{}.sqlite", std::process::id()))
    };
    let mut town = busy_town();
    let open = open_trips(&town.core);
    assert!(
        !open.shoppers.is_empty() && !open.shipments.is_empty(),
        "the town has shopping and freight under way: {open:?}"
    );
    let saved = path("saved");
    save(&mut town.core, &saved);
    let mut loaded = GrowthScenario::starter_town();
    loaded.core.load_game_internal(saved.to_str().unwrap()).unwrap();
    loaded.core.time.speed_multiplier = town.core.time.speed_multiplier;
    // The visits that ran their hour on the way are derived, and rebuilt as the live list.
    assert_eq!(loaded.core.agents.overdue_visits, town.core.agents.overdue_visits);
    // Every shopping and freight leg times out within a day: each trip settles in it.
    let end = town.core.time.absolute_slot() + 24 * SLOTS_PER_HOUR;
    let mut settled = [OpenTrips::default(), OpenTrips::default()];
    while town.core.time.absolute_slot() < end {
        town.core.step_frame(FRAME_DT_S);
        loaded.core.step_frame(FRAME_DT_S);
        mark_settled(&town.core, &open, &mut settled[0]);
        mark_settled(&loaded.core, &open, &mut settled[1]);
    }
    for (game, settled) in ["unbroken", "loaded"].iter().zip(&settled) {
        assert_eq!(
            (
                settled.shoppers.len(),
                settled.shipments.len(),
                settled.carriers.len(),
                settled.visitors.len()
            ),
            (
                open.shoppers.len(),
                open.shipments.len(),
                open.carriers.len(),
                open.visitors.len()
            ),
            "the {game} game left trips open: {open:?} settled {settled:?}"
        );
    }
    let (first, second) = (path("unbroken"), path("loaded"));
    save(&mut town.core, &first);
    save(&mut loaded.core, &second);
    assert!(
        std::fs::read(&first).unwrap() == std::fs::read(&second).unwrap(),
        "tables differing: {:?}",
        differing_tables(&first, &second)
    );
    for path in [saved, first, second] {
        std::fs::remove_file(path).unwrap();
    }
}

// Four days of a town's ways to work on foot from homes without a car, whose schedule plans no
// drive: everyone who sets off gets there, and those who ride are late no more often than those
// who walk.
#[test]
fn riders_reach_their_jobs_and_are_late_no_more_often_than_walkers() {
    let mut town = GrowthScenario::starter_town();
    town.run_days(12);
    let core = &mut town.core;
    let tuning = load_runtime_economy_tuning().unwrap();
    let catalog = load_runtime_economy_catalog().unwrap();
    let end = core.time.day_index + 4;
    // By resident: its job, whether it rides, the minute it is due, and whether it left in time.
    let mut under_way: BTreeMap<u64, (usize, bool, u16, bool)> = BTreeMap::new();
    let mut indoors = Vec::new();
    // Minutes past the due one of those who left in time, walked and ridden.
    let mut slips = [Vec::new(), Vec::new()];
    let mut turned_back = 0;
    let past = |minute: u16, due: u16| {
        (i32::from(minute) - i32::from(due) + 720).rem_euclid(1_440) - 720
    };
    while core.time.day_index < end {
        core.step_frame(FRAME_DT_S);
        let a = &core.agents;
        let minute = core.time.minute_of_day;
        for i in 0..a.len() {
            let handle = a.handles.handle(i).to_bits();
            let work = a.work_building[i];
            if a.transit[i] == TRANSIT_IN_BUILDING {
                let Some((job, rides, due, in_time)) = under_way.remove(&handle) else {
                    continue;
                };
                if a.current_building[i] != job {
                    turned_back += usize::from(work == job);
                } else if in_time {
                    slips[usize::from(rides)].push(past(minute, due));
                }
            } else if indoors.get(i) == Some(&true)
                && a.activity[i] == ACTIVITY_WORK
                && a.target_building[i] == work
                && a.parking_trip[i].vehicle.is_none()
                && let Some(due) =
                    agent_arrival_minute(a, i, &core.allocator, &tuning.operational_clock, &catalog)
            {
                let in_time = past(minute, due) + i32::from(a.cached_commute_minutes[i]) <= 0;
                under_way.insert(handle, (work, a.cycling[i], due, in_time));
            }
        }
        indoors = (0..a.len()).map(|i| a.transit[i] == TRANSIT_IN_BUILDING).collect();
    }
    let late = slips.each_ref().map(|slips| slips.iter().filter(|&&slip| slip > 0).count());
    for (way, slips) in ["walked", "ridden"].into_iter().zip(&mut slips) {
        slips.sort_unstable();
        eprintln!("RIDES {way} {} minutes past the due one {slips:?}", slips.len());
    }
    assert!(slips[0].len() > 40 && slips[1].len() > 40);
    assert_eq!(turned_back, 0, "everyone who keeps its job gets there");
    assert!(late[1] * slips[0].len() <= late[0] * slips[1].len(), "late: {late:?}");
    assert!(slips[1].last() <= slips[0].last(), "the latest rider and the latest walker");
}
