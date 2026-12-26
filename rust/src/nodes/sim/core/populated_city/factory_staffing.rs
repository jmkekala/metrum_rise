// SPDX-License-Identifier: GPL-3.0-or-later

//! The factories a prepared city holds (`ECON-44`): the fill keeps those its homes can staff, and
//! a town built with more, the shortage test, still staffs its groceries first.

use super::*;
use crate::simulation::economy::definitions::EconomyProfileRuntimeKind;

// The jobs of the factories' whole crews.
fn factory_places(core: &SimCore) -> u32 {
    let catalog = core.demand.runtime_catalog();
    (core.allocator.buildings.iter())
        .filter(|building| building.zone_type == ZoneType::Industrial)
        .filter_map(|building| catalog.profile_by_runtime_id(building.economy_profile_runtime_id))
        .map(|profile| profile.worker_capacity)
        .sum()
}

// The adults of every home's applicants, as the workforce calendar counts them.
fn home_adults(core: &SimCore) -> u32 {
    use crate::simulation::economy::households::applicant_workers;
    let allocator = &core.allocator;
    (allocator.buildings.iter().enumerate())
        .map(|(idx, building)| {
            applicant_workers(
                allocator.registry.flat_size_m2(&building.asset_id),
                allocator.applicant_seed(idx),
                0..allocator.registry.household_capacity(&building.asset_id),
            )
        })
        .sum()
}

#[test]
fn a_fill_places_the_factories_its_homes_can_staff() {
    let side = side_m_for(1_500);
    let core = zoned_city(side);
    let (places, adults) = (factory_places(&core), home_adults(&core));
    assert!(places <= adults, "{places} factory places for {adults} adults");
    // The shops' workers and less than one crew are what the factories leave.
    assert!(4 * places >= 3 * adults, "{places} factory places for {adults} adults");
    // The refused factories' land stays free.
    let free = (core.parcels.painted_blocks())
        .flat_map(|(_, free)| free.keys.iter())
        .filter_map(|&key| core.parcels.free_parcel(key)?.land_use)
        .filter(|land_use| land_use.zoning().0 == ZoneType::Industrial)
        .count();
    assert!(free > 0, "no factory parcel left free");
}

// The shortage rule on a town with about twice the factory jobs it has workers for: its
// groceries' funded jobs are all taken by day 2 (`ECON-44`). Release:
// `$TEST_BINARY nodes::sim::core::populated_city::factory_staffing::an_over_built_town_staffs_its_groceries_first --exact --ignored --nocapture`
#[test]
#[ignore = "city scenario; run explicitly"]
fn an_over_built_town_staffs_its_groceries_first() {
    let (city, _) = PopulatedCity::build_with(1_500, Factories::OnEveryParcel);
    let core = &city.core;
    let employed = city.record().employed;
    let places = factory_places(core);
    let catalog = core.demand.runtime_catalog();
    let groceries: Vec<(u32, u32)> = (core.allocator.buildings.iter())
        .filter(|building| {
            catalog
                .profile_by_runtime_id(building.economy_profile_runtime_id)
                .is_some_and(|profile| profile.kind == EconomyProfileRuntimeKind::Store)
        })
        .map(|building| (building.funded_job_capacity, building.worker_count))
        .collect();
    let funded: u32 = groceries.iter().map(|&(funded, _)| funded).sum();
    let taken: u32 = groceries.iter().map(|&(_, workers)| workers).sum();
    println!(
        "over-built town, day {}: {places} factory places, {employed} employed, groceries {taken} of {funded}",
        core.time.day_index
    );
    assert!(places > employed, "the town is not short of workers");
    assert!(funded > 0);
    assert!(
        groceries.iter().all(|&(funded, workers)| workers >= funded),
        "groceries' (funded, workers): {groceries:?}"
    );
}
