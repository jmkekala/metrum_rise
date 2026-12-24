// SPDX-License-Identifier: GPL-3.0-or-later

//! Commute bounds and shared network legs used by job search must never change an exhaustive
//! commute estimate.

use super::super::SimCore;
use super::super::populated_city::zoned_city;
use crate::config::MIN_ROUTE_SPEED_MS;
use crate::simulation::core::scheduler::SLOTS_PER_HOUR;
use crate::simulation::economy::accessibility::max_speed_for_modes;
use crate::simulation::economy::agents::tick::{
    BuildingTripEnds, SharedNetworkQuotes, TripEstimate, estimate_building_origin_trip_seconds,
    estimate_trip_seconds_between,
};
use crate::simulation::economy::households::TARGET_SEARCHES_PER_SLOT;
use crate::simulation::network::types::TransitFlags;
use crate::simulation::zoning::ZoneType;
use std::sync::atomic::{AtomicU32, Ordering};

// 1,200 m since the city is zoned on parcels (`PARCEL-12` round F2): its plots are fewer and
// larger than the cells' lots, and the 800 m city held 84 workplaces.
const CITY_SIDE_M: f32 = 1_200.0;
// Every home would take minutes at test optimization; a stride still covers every row and column
// (`TOOLS-57` TP3: the stock's rowhouses hold six homes a building, so fewer buildings).
const HOME_STRIDE: usize = 3;

#[test]
fn bounded_commute_estimates_match_exhaustive_estimates() {
    let mut core = zoned_city(CITY_SIDE_M);
    core.transit_network
        .rebuild_pathing_if_dirty(&mut core.region_graph);
    let allocator = &core.allocator;
    let network = &core.transit_network;
    let graph = &core.region_graph;
    let speed_bound =
        max_speed_for_modes(graph, TransitFlags::FOOT | TransitFlags::CAR).max(MIN_ROUTE_SPEED_MS);
    let pathfinds = AtomicU32::new(0);
    // Bounded estimates read legs priced for earlier homes and budgets; exact ones never do.
    let mut shared = SharedNetworkQuotes::default();
    shared.sync(network);

    let buildings_of = |zone: fn(ZoneType) -> bool| -> Vec<usize> {
        (0..allocator.buildings.len())
            .filter(|&idx| zone(allocator.buildings[idx].zone_type))
            .collect()
    };
    let homes = buildings_of(|zone| zone == ZoneType::Residential);
    let jobs = buildings_of(|zone| matches!(zone, ZoneType::Commercial | ZoneType::Industrial));
    assert!(
        homes.len() > 100 && jobs.len() > 100,
        "{} homes, {} jobs",
        homes.len(),
        jobs.len()
    );

    let job_ends: Vec<_> = jobs
        .iter()
        .map(|&job| BuildingTripEnds::destination(job, allocator, network, graph))
        .collect();
    let node_slack_m = jobs
        .iter()
        .zip(&job_ends)
        .map(|(&job, ends)| {
            let building = &allocator.buildings[job];
            ends.max_node_distance(building.center_x, building.center_y)
        })
        .fold(0.0, f32::max);

    let mut routed = 0;
    let mut over_budget = 0;
    for &home in homes.iter().step_by(HOME_STRIDE) {
        let home_ends = BuildingTripEnds::origin(home, allocator, network, graph);
        let home_building = &allocator.buildings[home];
        for (&job, ends) in jobs.iter().zip(&job_ends) {
            for has_car in [false, true] {
                let exact = estimate_building_origin_trip_seconds(
                    home, job, has_car, allocator, network, graph, &pathfinds, None,
                );
                let Some(exact_s) = exact else {
                    continue;
                };
                routed += 1;
                let job_building = &allocator.buildings[job];
                let distance_m = (job_building.center_x - home_building.center_x)
                    .hypot(job_building.center_y - home_building.center_y);
                let ring_bound_s = home_ends.lower_bound_seconds_to_distance(
                    has_car,
                    home_building.center_x,
                    home_building.center_y,
                    distance_m,
                    node_slack_m,
                    speed_bound,
                );
                assert!(
                    ring_bound_s <= f32::from(exact_s),
                    "home {home} -> job {job} (car {has_car}): ring bound {ring_bound_s} s \
                     exceeds the {exact_s} s commute"
                );
                for budget_s in [
                    f32::INFINITY,
                    f32::from(exact_s) + 1.0,
                    f32::from(exact_s),
                    f32::from(exact_s) * 0.5,
                ] {
                    match estimate_trip_seconds_between(
                        &home_ends,
                        ends,
                        has_car,
                        network,
                        graph,
                        &pathfinds,
                        speed_bound,
                        budget_s,
                        Some(&shared),
                    ) {
                        TripEstimate::Seconds(seconds) => assert_eq!(
                            seconds, exact,
                            "home {home} -> job {job} (car {has_car}, budget {budget_s} s)"
                        ),
                        TripEstimate::OverBudget => {
                            over_budget += 1;
                            assert!(
                                f32::from(exact_s) > budget_s,
                                "home {home} -> job {job} (car {has_car}): {exact_s} s commute \
                                 reported over the {budget_s} s budget"
                            );
                        }
                    }
                }
            }
        }
    }
    assert!(routed > 10_000, "only {routed} reachable pairs checked");
    assert!(over_budget > 0, "no budget ever pruned a pair");
    assert!(
        shared.len() > 0,
        "no bounded estimate retained a network leg"
    );
}

// The route searches of the job board's workplaces (`PERF-47`): however many workplaces have an
// open job, a slot searches at most its fixed number, the board is ready before the hour that
// reads it, a board of the same workplaces searches nothing, and a new metric is caught up with
// at the same rate. With no job search in the hour, `pathfind_count` counts only these.
#[test]
fn a_slot_prepares_a_fixed_number_of_workplace_targets() {
    let mut core = zoned_city(CITY_SIDE_M);
    core.transit_network
        .rebuild_pathing_if_dirty(&mut core.region_graph);
    for building in &mut core.allocator.buildings {
        building.funded_job_capacity = building.worker_count + 1;
    }
    core.households.discard_job_search_scratch_for_test();
    core.households.job_board = Default::default();
    // The searches of one hour's slots and, when it had any, its slots until the last of them.
    let hour = |core: &mut SimCore, hour: u64| {
        let (mut total, mut busy_slots) = (0, 0);
        for chunk in 0..SLOTS_PER_HOUR {
            let before = core.agents.pathfind_count.load(Ordering::Relaxed);
            core.advance_job_board(hour * SLOTS_PER_HOUR + chunk);
            let searches = core.agents.pathfind_count.load(Ordering::Relaxed) - before;
            assert!(
                searches as usize <= TARGET_SEARCHES_PER_SLOT,
                "slot {chunk} of hour {hour} ran {searches} searches"
            );
            total += searches as usize;
            if searches > 0 {
                busy_slots = chunk as usize + 1;
            }
        }
        (total, busy_slots)
    };
    let (first, _) = hour(&mut core, 0);
    let (kept, unsearched) = core.households.job_target_counts_for_test();
    // 160 in this city since a car parks only on its own destination's lot (`PARK-56`), 172 before.
    assert!(
        first > 4 * TARGET_SEARCHES_PER_SLOT,
        "{first} targets are too few to show a bound"
    );
    assert_eq!((kept, unsearched), (first, 0), "ready before the board is read");
    assert_eq!(hour(&mut core, 1), (0, 0), "the same workplaces under one metric");
    core.transit_network.cch_graph.customize(&core.region_graph);
    let (again, slots) = hour(&mut core, 2);
    assert_eq!(again, first, "a new metric searches every target once");
    assert!(slots >= first.div_ceil(TARGET_SEARCHES_PER_SLOT), "{slots} slots");
    // A slot also looks at no more members than that, and some bring no target of their own.
    assert!(slots <= 2 * first.div_ceil(TARGET_SEARCHES_PER_SLOT) + 1, "{slots} slots");
}
