// SPDX-License-Identifier: GPL-3.0-or-later

//! Service-sales pool regressions (`SIM-02-I`): money paid at household phases and drawn at
//! store phases an hour later is conserved, also when a store leaves before its draw.

use super::super::metrics::{OPERATIONAL_HOURS_PER_DAY, service_need_units_per_day};
use super::support::*;
use super::*;
use crate::simulation::economy::definitions::{
    RuntimeEconomyCatalog, compile_test_catalog, fixture_profiles_source, gated_service_town_source,
};
use crate::simulation::economy::fiscal::CityFiscalPolicy;

// One home with a large household and two fully staffed barbers the census funds in full.
fn barber_street() -> (HouseholdSystem, BuildingAllocator) {
    let catalog = load_runtime_economy_catalog().unwrap();
    let profile = catalog.profile_for_id("personal_service_small").unwrap();
    let mut allocator = BuildingAllocator::new();
    let home = register_test_asset(&mut allocator, "test", "pool_home", ZoneClass::Residential);
    allocator
        .buildings
        .push(make_building(0.0, ZoneType::Residential, &home, 0.0));
    let barber = register_test_commercial_asset_with_profile(
        &mut allocator,
        "test",
        "pool_barber",
        "personal_service_small",
    );
    let mut households = HouseholdSystem::new();
    for idx in 1..=2 {
        let mut store = make_building(10.0 * idx as f32, ZoneType::Commercial, &barber, 0.0);
        store.economy_profile_runtime_id = profile.runtime_id;
        store.worker_count = profile.worker_capacity;
        store.operating_budget = 0.0;
        allocator.buildings.push(store);
        households.job_funding.set_activity(idx, 1.0);
    }
    let mut household = make_household(0, 100, 0.0, 0.0);
    household.budget = 1_000.0;
    households.households.push(household);
    (households, allocator)
}

// Household and store cash and the pool between them.
fn city_cash(households: &HouseholdSystem, allocator: &BuildingAllocator) -> f64 {
    let household_cash: f64 = households
        .households
        .iter()
        .map(|household| f64::from(household.budget))
        .sum();
    let building_cash: f64 = allocator
        .buildings
        .iter()
        .map(|building| f64::from(building.operating_budget))
        .sum();
    household_cash + building_cash + households.service_sales.money()
}

// The business services the stores buy this hour, all from outside since no office stands
// (`ECON-41`): each bill as the hour takes it from the store's budget.
fn outside_service_bill(allocator: &BuildingAllocator) -> f64 {
    let catalog = load_runtime_economy_catalog().unwrap();
    let mut bill = 0.0;
    for building in &allocator.buildings {
        let Some(profile) = catalog.profile_by_runtime_id(building.economy_profile_runtime_id)
        else {
            continue;
        };
        for need in &profile.service_inputs {
            let units =
                service_need_units_per_day(building, profile, need) / OPERATIONAL_HOURS_PER_DAY;
            bill += f64::from(units * need.outside_unit_price_currency);
        }
    }
    bill
}

#[test]
fn service_sales_pool_conserves_money_when_a_store_leaves_before_its_draw() {
    let (mut households, mut allocator) = barber_street();
    let initial = city_cash(&households, &allocator);
    // What has left the city for outside business services.
    let mut bought = 0.0;
    // The first hour prices the sales, the second pays into the pool, the third draws it.
    for _ in 0..3 {
        bought += outside_service_bill(&allocator);
        households.run_building_hour_for_test(&mut allocator);
        assert!((city_cash(&households, &allocator) + bought - initial).abs() < 1e-6);
    }
    let first_draw = allocator.buildings[1].revenue;
    assert!(first_draw > 0.0);
    assert_eq!(allocator.buildings[2].revenue, first_draw);

    // The second barber recorded this hour's capacity and leaves before drawing on it; its
    // cash leaves the city with it. Minimal fixture: the store is last.
    let removed = allocator.buildings.pop().unwrap();
    let removed_cash = f64::from(removed.operating_budget);
    let pool = households.service_sales.money();
    bought += outside_service_bill(&allocator);
    households.run_building_hour_for_test(&mut allocator);
    assert!((city_cash(&households, &allocator) + removed_cash + bought - initial).abs() < 1e-6);
    // The remaining barber draws only its own share; the other carries into the next pool.
    let second_draw = allocator.buildings[1].revenue - first_draw;
    assert!((f64::from(second_draw) - pool / 2.0).abs() < 1e-4);

    // As the only store, it then draws the whole pool, the carried share included.
    let carried_and_paid = households.service_sales.money();
    bought += outside_service_bill(&allocator);
    households.run_building_hour_for_test(&mut allocator);
    let third_draw = allocator.buildings[1].revenue - first_draw - second_draw;
    assert!((f64::from(third_draw) - carried_and_paid).abs() < 1e-4);
    assert!((city_cash(&households, &allocator) + removed_cash + bought - initial).abs() < 1e-6);
}

// `ECON-67`: a street with one family in a home of each level, a barber every home visits and a
// shop for homes of level 2 and higher, both fully staffed.
fn gated_street() -> (RuntimeEconomyCatalog, HouseholdSystem, BuildingAllocator) {
    let catalog = compile_test_catalog(&gated_service_town_source()).unwrap();
    let mut allocator = BuildingAllocator::new();
    let home = register_test_asset(&mut allocator, "test", "gated_home", ZoneClass::Residential);
    let shop = register_test_asset(&mut allocator, "test", "gated_shop", ZoneClass::Commercial);
    let mut households = HouseholdSystem::new();
    for level in 1..=3 {
        let mut building = make_building(0.0, ZoneType::Residential, &home, 0.0);
        building.level = level;
        allocator.buildings.push(building);
        let mut family = make_household(usize::from(level) - 1, 8 * u16::from(level), 0.0, 0.0);
        family.budget = 1_000.0;
        households.households.push(family);
        households.daily_ledgers.push(Default::default());
    }
    for id in ["personal_service_small", "leisure_shop"] {
        let profile = catalog.profile_for_id(id).unwrap();
        let mut store = make_building(10.0, ZoneType::Commercial, &shop, 0.0);
        store.economy_profile_runtime_id = profile.runtime_id;
        store.worker_count = profile.worker_capacity;
        store.commercial_activity_floor_scale = 1.0;
        store.operating_budget = 0.0;
        allocator.buildings.push(store);
    }
    (catalog, households, allocator)
}

// One hour of household and store phases, then the hour's end; what each household paid.
fn gated_hour(
    catalog: &RuntimeEconomyCatalog,
    households: &mut HouseholdSystem,
    allocator: &mut BuildingAllocator,
) -> [f32; 3] {
    let before: Vec<f32> = households.households.iter().map(|h| h.budget).collect();
    for id in 0..households.households.len() {
        households.buy_household_services(id, allocator);
    }
    for building in &mut allocator.buildings[3..] {
        households.settle_store_service_sales(catalog, building);
    }
    households.service_sales.close_hour(catalog);
    std::array::from_fn(|id| before[id] - households.households[id].budget)
}

// `ECON-67`: 8, 16 and 24 residents at levels 1, 2 and 3. The barber (0.10 x 20 = 2 a day) sells
// to all 48, the gated shop (0.2 x 12 = 2.4 a day) to the 40 at level 2 or higher, so a member
// pays 2 / 24 an hour at level 1 and 4.4 / 24 above.
#[test]
fn only_homes_of_the_level_pay_for_a_gated_service() {
    let (catalog, mut households, mut allocator) = gated_street();
    let initial = city_cash(&households, &allocator);
    let conserved = |households: &HouseholdSystem, allocator: &BuildingAllocator| {
        assert!((city_cash(households, allocator) - initial).abs() < 1e-3);
        assert!(households.service_sales.is_valid());
    };
    let close = |paid: [f32; 3], expected: [f32; 3]| {
        for (paid, expected) in paid.into_iter().zip(expected) {
            assert!((paid - expected).abs() < 5e-3, "{paid} {expected}");
        }
    };
    // The first hour only counts residents.
    assert_eq!(gated_hour(&catalog, &mut households, &mut allocator), [0.0; 3]);
    assert_eq!(households.service_sales.residents, [48, 40, 24]);
    for _ in 0..24 {
        let paid = gated_hour(&catalog, &mut households, &mut allocator);
        close(paid, [8.0 * 2.0 / 24.0, 16.0 * 4.4 / 24.0, 24.0 * 4.4 / 24.0]);
        conserved(&households, &allocator);
    }
    // Each shop drew the hours before the last one's collections: 23 hours.
    let drawn = [allocator.buildings[3].revenue, allocator.buildings[4].revenue];
    assert!((drawn[0] - 23.0 * 48.0 * 2.0 / 24.0).abs() < 0.05, "{drawn:?}");
    assert!((drawn[1] - 23.0 * 40.0 * 2.4 / 24.0).abs() < 0.05, "{drawn:?}");

    // A family that moves to a level 1 home pays the barber alone from its next phase on; the
    // price it left behind is the last hour's until the hour closes.
    households.households[1].home_building_id = 0;
    let paid = gated_hour(&catalog, &mut households, &mut allocator);
    close(paid, [8.0 * 2.0 / 24.0, 16.0 * 2.0 / 24.0, 24.0 * 4.4 / 24.0]);
    assert_eq!(households.service_sales.residents, [48, 24, 24]);
    // With no home of the level left, nobody is priced for the gated shop.
    households.households[2].home_building_id = 0;
    gated_hour(&catalog, &mut households, &mut allocator);
    assert_eq!(households.service_sales.residents, [48, 0, 0]);
    assert_eq!(households.service_sales.gross_by_class[1..], [0.0; 2]);
    let paid = gated_hour(&catalog, &mut households, &mut allocator);
    close(paid, [8.0, 16.0, 24.0].map(|members| members * 2.0 / 24.0));
    for _ in 0..2 {
        gated_hour(&catalog, &mut households, &mut allocator);
        conserved(&households, &allocator);
    }
}

// `ECON-67`: a gated service is no essential. Every test of what a family can afford reads the
// same bits with and without it, over the eleven households of the `ECON-40` table.
#[test]
fn a_gated_service_moves_no_test_of_what_a_family_can_afford() {
    let shipped = compile_test_catalog(&fixture_profiles_source()).unwrap();
    let gated = compile_test_catalog(&gated_service_town_source()).unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let fiscal = CityFiscalPolicy::from_runtime_tuning(&tuning);
    let vat = fiscal.household_vat_rate;
    let essentials = [&shipped, &gated].map(|catalog| {
        let essentials = HouseholdEssentials::new(catalog, &tuning, vat);
        [essentials.per_member, essentials.per_home].map(f32::to_bits)
    });
    assert_eq!(essentials[0], essentials[1]);
    for (adults, children, gross) in [
        (1, 0, 90.0),
        (1, 0, 60.0),
        (2, 0, 180.0),
        (2, 0, 90.0),
        (2, 2, 180.0),
        (1, 0, 125.0),
        (2, 2, 250.0),
        (1, 0, 180.0),
        (2, 0, 270.0),
        (2, 0, 360.0),
        (2, 2, 360.0),
    ] {
        let mut family = make_household(usize::MAX, adults + children, 1_000.0, 3.0);
        family.adult_count = adults;
        family.child_count = children;
        family.gross_daily_wages = gross;
        let read = [&shipped, &gated].map(|catalog| {
            let terms = HomeLevelTerms::new(catalog, &tuning, &fiscal);
            let costs = [1, 2, 3].map(|level| terms.essential_cost(&family, level).to_bits());
            let reserve = household_reserve_days(catalog, &tuning, &family).to_bits();
            (costs, reserve, terms.income_levels(&family))
        });
        assert_eq!(read[0], read[1], "{adults} adults, {children} children, wages {gross}");
    }
    // The consumer basket grows only from level 2 on.
    let [plain, with] = [&shipped, &gated].map(|catalog| consumer_basket_cost(catalog, 0.0));
    assert_eq!(with[0].to_bits(), plain[0].to_bits());
    assert!((with[1] - plain[1] - 2.4).abs() < 1e-6 && with[1] == with[2]);
}

// `ECON-81`: a street with one family of `members` in a level 2 home and `shops` fully staffed
// leisure shops (120 a day at 12, five an hour), each using a kilogram of packaged food a unit
// sold, with four days of it as its target, and holding `stock`.
fn goods_street(
    members: u16,
    shops: usize,
    stock: f32,
) -> (RuntimeEconomyCatalog, HouseholdSystem, BuildingAllocator) {
    let outputs = "[[profiles.outputs]]\nresource = \"leisure\"\n";
    let source = gated_service_town_source();
    assert_eq!(source.matches(outputs).count(), 1);
    let goods = format!(
        "stock_target_days = 4.0\n\n[[profiles.inputs]]\nresource = \"packaged_food\"\nunits_per_day = 120.0\n\n{outputs}"
    );
    let catalog = compile_test_catalog(&source.replace(outputs, &goods)).unwrap();
    let mut allocator = BuildingAllocator::new();
    let home = register_test_asset(&mut allocator, "test", "goods_home", ZoneClass::Residential);
    let shop = register_test_asset(&mut allocator, "test", "goods_shop", ZoneClass::Commercial);
    let mut building = make_building(0.0, ZoneType::Residential, &home, 0.0);
    building.level = 2;
    allocator.buildings.push(building);
    let mut households = HouseholdSystem::new();
    let mut family = make_household(0, members, 0.0, 0.0);
    family.budget = 100_000.0;
    households.households.push(family);
    households.daily_ledgers.push(Default::default());
    let profile = catalog.profile_for_id("leisure_shop").unwrap();
    let food = catalog.resource_runtime_id_for_id("packaged_food").unwrap();
    for _ in 0..shops {
        let mut store = make_building(10.0, ZoneType::Commercial, &shop, 0.0);
        store.economy_profile_runtime_id = profile.runtime_id;
        store.worker_count = profile.worker_capacity;
        store.commercial_activity_floor_scale = 1.0;
        store.operating_budget = 0.0;
        store.set_inventory_units(food, stock);
        allocator.buildings.push(store);
    }
    (catalog, households, allocator)
}

// One hour of the street in slot order; each shop's units sold and goods left.
fn goods_hour(
    catalog: &RuntimeEconomyCatalog,
    households: &mut HouseholdSystem,
    allocator: &mut BuildingAllocator,
) -> Vec<(f32, f32)> {
    let food = catalog.resource_runtime_id_for_id("packaged_food").unwrap();
    households.buy_household_services(0, allocator);
    let shops = allocator.buildings[1..].iter_mut().map(|building| {
        produce_building_hour(catalog, building);
        households.settle_store_service_sales(catalog, building);
        (building.revenue / 12.0, building.inventory_units(food))
    });
    let shops = shops.collect();
    households.service_sales.close_hour(catalog);
    shops
}

// `ECON-81`: 40 residents buy a third of a unit an hour of a crew that could sell five. The shop
// uses goods for what it sold: the crew's capacity would have used 5 kg an hour.
#[test]
fn a_service_store_uses_goods_for_what_it_sold() {
    let (catalog, mut households, mut allocator) = goods_street(40, 1, 200.0);
    let mut last = (0.0, 200.0);
    for _ in 0..26 {
        last = goods_hour(&catalog, &mut households, &mut allocator)[0];
        assert!((last.0 + last.1 - 200.0).abs() < 1e-3, "{last:?}");
    }
    assert!((last.0 - 8.0).abs() < 1e-3, "24 hours of 40 x 0.2 a day: {last:?}");
}

// `ECON-81`: the capacity a shop records is limited by its scarcest hour of goods, as a
// factory's is, and is 0 without them.
#[test]
fn a_service_store_without_goods_has_no_capacity() {
    for (stock, capacity) in [(200.0, 1.0), (5.0, 1.0), (2.5, 0.5), (0.0, 0.0)] {
        let (catalog, mut households, mut allocator) = goods_street(40, 1, stock);
        goods_hour(&catalog, &mut households, &mut allocator);
        assert_eq!(allocator.buildings[1].service_sales_capacity, capacity, "{stock} kg");
    }
}

// `ECON-81`: a street of 1,000 residents buys all the shops can sell. A lone shop with 7.5 kg
// sells 7.5 units: the pool still holds an hour priced on its full capacity when half an hour of
// goods is left, and that rest waits for the next delivery. No money is lost or paid twice.
#[test]
fn a_shop_short_of_goods_sells_what_its_stock_covers() {
    let (catalog, mut households, mut allocator) = goods_street(1_000, 1, 7.5);
    let initial = city_cash(&households, &allocator);
    let mut hours = Vec::new();
    for hour in 1..=9 {
        if hour == 8 {
            let food = catalog.resource_runtime_id_for_id("packaged_food").unwrap();
            allocator.buildings[1].add_inventory_units(food, 100.0);
        }
        hours.push(goods_hour(&catalog, &mut households, &mut allocator)[0]);
        assert!((city_cash(&households, &allocator) - initial).abs() < 0.02, "hour {hour}");
        assert!(households.service_sales.is_valid());
    }
    assert_eq!(hours[2..7], [(5.0, 2.5), (7.5, 0.0), (7.5, 0.0), (7.5, 0.0), (7.5, 0.0)]);
    // The delivery is counted at hour 8 and the waiting money, five units', drawn at hour 9.
    assert_eq!(hours[7..], [(7.5, 100.0), (12.5, 95.0)]);
}

// `ECON-81`: of two shops one runs out. The other sells five units an hour, its own capacity, and
// not the share of the first as well; the order of the two does not change what each draws.
#[test]
fn a_shop_draws_no_more_than_its_capacity_when_another_runs_out() {
    let sold = |short: usize| {
        let (catalog, mut households, mut allocator) = goods_street(1_000, 2, 100.0);
        let food = catalog.resource_runtime_id_for_id("packaged_food").unwrap();
        allocator.buildings[1 + short].set_inventory_units(food, 7.5);
        let initial = city_cash(&households, &allocator);
        let mut before = 0.0;
        let hours: Vec<_> = (0..9)
            .map(|_| {
                let shops = goods_hour(&catalog, &mut households, &mut allocator);
                assert!((city_cash(&households, &allocator) - initial).abs() < 0.05);
                let (other, own) = (shops[1 - short], shops[short]);
                assert!((other.0 + other.1 - 100.0).abs() < 1e-3, "{other:?}");
                assert!((own.0 + own.1 - 7.5).abs() < 1e-3 && own.1 >= 0.0, "{own:?}");
                let hour = other.0 - before;
                before = other.0;
                assert!(hour <= 5.0 + 1e-4, "{hour} units in an hour of five");
                (other.0.to_bits(), own.0.to_bits())
            })
            .collect();
        assert!((f32::from_bits(hours[8].1) - 7.5).abs() < 1e-3, "it sells all it holds");
        hours
    };
    assert_eq!(sold(0), sold(1));
}

// `ECON-81`: a service store's stock is its goods, never its service units; one without goods
// has none to show.
#[test]
fn a_service_stores_fill_counts_its_goods_alone() {
    let (catalog, _, allocator) = goods_street(40, 1, 240.0);
    let shop = &allocator.buildings[1];
    let profile = catalog.profile_for_id("leisure_shop").unwrap();
    assert_eq!(building_inventory_fill_ratio(&catalog, shop, profile), Some(0.5));
    let barber = catalog.profile_for_id("personal_service_small").unwrap();
    assert_eq!(building_inventory_fill_ratio(&catalog, shop, barber), None);
}
