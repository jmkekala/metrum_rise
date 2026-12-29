// SPDX-License-Identifier: GPL-3.0-or-later

//! The builder's admission pass over carriers the game's own admission queue has created.

use super::*;
use crate::simulation::core::scheduler::SLOTS_PER_HOUR;
use crate::simulation::economy::agents::{TRANSIT_IN_BUILDING, TRANSIT_NETWORK};
use crate::simulation::economy::building_lifecycle::BuildingLifecycle as _;
use crate::simulation::parking::ParkingTripPhase;

// A small built city with no residents and `carriers` arrival carriers at its borders, their
// departures paced over the next hour as `serve_admission_queue` leaves them.
fn city_with_carriers(carriers: u32) -> PopulatedCity {
    let mut core = zoned_city(2.0 * CROSS_SPACING_M);
    core.time.speed_multiplier = SIMULATION_SPEED_STEPS[SIMULATION_SPEED_STEPS.len() - 1];
    core.transit_network
        .rebuild_pathing_if_dirty(&mut core.region_graph);
    core.step_frame(FRAME_DT_S);
    let launched = core
        .allocator
        .execute_demand_household_admission_with_income(
            carriers,
            0,
            &mut core.agents,
            &core.transit_network,
            &core.region_graph,
            |_, _, _| true,
        );
    assert_eq!(launched, carriers);
    let slot = core.time.absolute_slot();
    core.schedule_arrival_departures(slot);
    PopulatedCity { core, departures: 0 }
}

// The arrival carriers still bringing their household in, as (agent handle, held at the border).
fn carriers(core: &SimCore) -> Vec<(crate::simulation::economy::agents::AgentHandle, bool)> {
    (0..core.agents.len())
        .filter(|&i| core.agents.pending_household_size[i] > 0)
        .map(|i| (core.agents.handles.handle(i), core.agents.departure_held(i)))
        .collect()
}

// A carrier the game has sent off when the builder's pass runs stays on the road and moves in at
// the end of its drive; before, it was put indoors in phase `Drive` and never left again.
#[test]
fn a_carrier_already_driving_in_finishes_its_drive() {
    let mut city = city_with_carriers(6);
    let driving = loop {
        city.core.step_frame(FRAME_DT_S);
        let found = carriers(&city.core).into_iter().find(|&(handle, held)| {
            let i = city.core.agents.resolve_agent(handle).unwrap();
            let trip = city.core.agents.agents.parking_trip[i];
            !held && trip.phase == ParkingTripPhase::Drive && !trip.drop_off
        });
        if let Some((handle, _)) = found {
            break handle;
        }
    };
    assert!(carriers(&city.core).iter().any(|&(_, held)| held), "one still waits at its border");

    city.place_held_carriers();
    assert!(carriers(&city.core).iter().all(|&(_, held)| !held), "the waiting ones moved in");
    let core = &city.core;
    let i = core.agents.resolve_agent(driving).unwrap();
    assert_eq!(core.agents.transit[i], TRANSIT_NETWORK);
    assert_eq!(core.agents.agents.parking_trip[i].phase, ParkingTripPhase::Drive);
    assert!(core.agents.pending_household_size[i] > 0);

    for _ in 0..4 {
        city.advance_hour();
    }
    let core = &city.core;
    let i = core.agents.resolve_agent(driving).unwrap();
    assert_eq!(core.agents.pending_household_size[i], 0, "it has moved in");
    let car = core.agents.agents.parking_trip[i].vehicle;
    assert!(core.agents.household_id[i] < core.households.households.len());
    assert!(core.parking.vehicle_place(car).is_some(), "its car stands in a bay");
    for i in 0..core.agents.len() {
        assert!(
            core.agents.transit[i] != TRANSIT_IN_BUILDING
                || matches!(
                    core.agents.agents.parking_trip[i].phase,
                    ParkingTripPhase::None | ParkingTripPhase::WalkToDoor
                )
        );
    }
}

// A carrier placed at home leaves its departure event behind. Its household's shopper, held for a
// paced trip of its own when that event fires, keeps its hold, its car and its last journey.
#[test]
fn the_departure_event_of_a_carrier_placed_at_home_does_nothing() {
    let mut city = city_with_carriers(1);
    let (carrier, held) = carriers(&city.core)[0];
    assert!(held);
    city.place_held_carriers();
    let core = &mut city.core;
    let i = core.agents.resolve_agent(carrier).unwrap();
    assert_eq!(core.agents.pending_household_size[i], 0);
    core.agents.hold_departure(i);
    let row = |core: &SimCore| {
        let i = core.agents.handles.resolve(carrier).unwrap();
        let a = &core.agents.agents;
        (a.parking_trip[i].vehicle, a.parking_trip[i].arrival_ownership, a.journey_start_time[i])
    };
    // A start no simulation time gives, so a new journey shows.
    core.agents.agents.journey_start_time[i] = -1.0;
    let before = row(core);
    let last = core.time.absolute_slot() + SLOTS_PER_HOUR / 4;
    core.run_slots_through_for_test(last);
    assert_eq!(row(core), before);
    let i = core.agents.resolve_agent(carrier).unwrap();
    assert!(core.agents.departure_held(i), "the shopper's hold stands");
    assert_eq!(core.agents.transit[i], TRANSIT_IN_BUILDING);
    assert_eq!(core.agents.agents.parking_trip[i].phase, ParkingTripPhase::None);
}
