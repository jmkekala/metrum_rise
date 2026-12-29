// SPDX-License-Identifier: GPL-3.0-or-later

//! Business-service pool (`ECON-41`): ten buyers pay their staffed need at the last finished
//! hour's local share into the pool and the rest outside; the office draws the pool an hour
//! later. Every figure is exact in f32 (the L5a addendum's synthetic town).

use super::support::*;
use super::*;
use crate::simulation::economy::definitions::{
    RuntimeEconomyCatalog, business_service_town_source, compile_test_catalog,
};

const BUYERS: usize = 10;

// One office with `crew` of its 20 workers (none: no office) and ten fully staffed buyers.
fn town(crew: Option<u32>) -> (RuntimeEconomyCatalog, HouseholdSystem, BuildingAllocator) {
    let catalog = compile_test_catalog(&business_service_town_source()).unwrap();
    let mut allocator = BuildingAllocator::new();
    let asset = register_test_asset(&mut allocator, "test", "svc_site", ZoneClass::Commercial);
    if let Some(crew) = crew {
        let mut office = make_building(0.0, ZoneType::Commercial, &asset, 0.0);
        office.economy_profile_runtime_id =
            catalog.profile_for_id("svc_office").unwrap().runtime_id;
        office.worker_count = crew;
        office.commercial_activity_floor_scale = 1.0;
        office.operating_budget = 0.0;
        allocator.buildings.push(office);
    }
    let buyer = catalog.profile_for_id("svc_buyer").unwrap();
    for index in 0..BUYERS {
        let mut building = make_building(10.0 + index as f32, ZoneType::Industrial, &asset, 0.0);
        building.economy_profile_runtime_id = buyer.runtime_id;
        building.worker_count = buyer.worker_capacity;
        building.operating_budget = 1_000.0;
        allocator.buildings.push(building);
    }
    (catalog, HouseholdSystem::new(), allocator)
}

// One hour of building phases in dense order, then the hour's end.
fn hour(
    catalog: &RuntimeEconomyCatalog,
    sales: &mut HouseholdSystem,
    allocator: &mut BuildingAllocator,
) {
    for building in &mut allocator.buildings {
        sales.buy_business_services(catalog, building);
        sales.settle_store_service_sales(catalog, building);
    }
    sales.service_sales.close_hour(catalog);
}

fn cash(allocator: &BuildingAllocator) -> f64 {
    allocator
        .buildings
        .iter()
        .map(|building| f64::from(building.operating_budget))
        .sum()
}

// Cases A, B and C of the addendum: (crew, each buyer's local and outside payment an hour, the
// pool at each close, the office's draw and activity).
#[test]
fn buyers_pay_need_times_price_split_by_local_office_capacity() {
    for (crew, local, outside, pool, activity) in [
        (Some(10), 10.0_f32, 0.0_f32, 100.0, 0.5),
        (Some(5), 5.0, 6.25, 50.0, 0.25),
        (None, 0.0, 12.5, 0.0, 0.0),
    ] {
        let (catalog, mut sales, mut allocator) = town(crew);
        let first_buyer = usize::from(crew.is_some());
        let initial = cash(&allocator);
        let mut outside_paid = 0.0_f64;
        // Hour 0 has no finished hour behind it: everything is bought outside.
        hour(&catalog, &mut sales, &mut allocator);
        outside_paid += BUYERS as f64 * 12.5;
        for buyer in &allocator.buildings[first_buyer..] {
            assert_eq!(buyer.operating_budget, 1_000.0 - 12.5);
        }
        assert_eq!(sales.service_sales.money(), 0.0);
        // Hour 1 pays by the table; the pool closes holding the local payments.
        hour(&catalog, &mut sales, &mut allocator);
        outside_paid += BUYERS as f64 * f64::from(outside);
        for buyer in &allocator.buildings[first_buyer..] {
            assert_eq!(buyer.operating_budget, 1_000.0 - 12.5 - local - outside);
        }
        assert_eq!(sales.service_sales.money(), pool);
        // A day of steady hours: the office draws the last hour's pool, the buyers refill it.
        let before = allocator.buildings[first_buyer].operating_budget;
        for _ in 0..24 {
            hour(&catalog, &mut sales, &mut allocator);
            outside_paid += BUYERS as f64 * f64::from(outside);
            assert_eq!(sales.service_sales.money(), pool);
            if crew.is_some() {
                assert_eq!(allocator.buildings[0].hourly_economy_activity, activity);
            }
            assert_eq!(
                cash(&allocator) + sales.service_sales.money() + outside_paid,
                initial
            );
        }
        // Need x price: 6 a day at the local share of 40 and the rest at 50.
        let day = before - allocator.buildings[first_buyer].operating_budget;
        assert_eq!(day, 24.0 * (local + outside));
        if crew.is_some() {
            assert_eq!(allocator.buildings[0].revenue, 24.0 * pool as f32);
        }
    }
    // Case B's day for the ten buyers: 60 x (0.5 x 40 + 0.5 x 50).
    assert_eq!(BUYERS as f32 * 24.0 * (5.0 + 6.25), 2_700.0);
}

// A buyer short of cash pays the local share in proportion and goes into deficit for the rest,
// as for electricity; the pool gains only what it paid.
#[test]
fn a_buyer_short_of_cash_is_billed_into_deficit() {
    let (catalog, mut sales, mut allocator) = town(Some(5));
    hour(&catalog, &mut sales, &mut allocator);
    allocator.buildings[1].operating_budget = 5.625;
    hour(&catalog, &mut sales, &mut allocator);
    assert_eq!(allocator.buildings[1].operating_budget, -5.625);
    assert_eq!(sales.service_sales.money(), 9.0 * 5.0 + 2.5);
}

// The pool's money counts in conservation across an hour's end (`money()` covers it).
#[test]
fn the_business_service_pool_holds_money_across_the_hour_end() {
    let (catalog, mut sales, mut allocator) = town(Some(5));
    hour(&catalog, &mut sales, &mut allocator);
    // Mid-hour: the buyers have paid, the hour has not closed.
    for building in &mut allocator.buildings {
        sales.buy_business_services(&catalog, building);
    }
    let collected: f64 = sales
        .service_sales
        .hour_business_collected_by_resource
        .iter()
        .sum();
    assert_eq!(collected, 50.0);
    assert_eq!(sales.service_sales.money(), 50.0);
    sales.service_sales.close_hour(&catalog);
    assert_eq!(sales.service_sales.money(), 50.0);
    assert!(sales.service_sales.is_valid());
}
