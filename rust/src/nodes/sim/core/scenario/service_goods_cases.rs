// SPDX-License-Identifier: GPL-3.0-or-later

//! A service store that needs goods (`ECON-81`) in a growing town: a barber that uses packaged
//! food opens empty, buys it, gets it by van at its kerb and uses it for what it sells. The
//! goods are the test catalog's (`TestEconomy::GoodsBarber`); no shipped service store has any.
//! See `docs/economy.md#services`.

use super::generated_industry_cases::with_food_factory;
use super::*;
use crate::nodes::sim::core::frame::EconomyObserver;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::agents::VEHICLE_FREIGHT_VAN;
use crate::simulation::economy::definitions::{TestEconomy, stand_on_test_economy};
use crate::simulation::economy::logistics::{Shipment, ShipmentEndpoint};
use crate::simulation::parking::ParkingTripPhase;
use std::collections::BTreeMap;

const BARBER: &str = "kuopio-test:building.commercial.barber_1";

// One barber's books since it was placed, by parcel.
#[derive(Default)]
struct Books {
    opening_stock: Option<f32>,
    // Its deliveries: whether from a building of the city, and the kilograms.
    deliveries: Vec<(bool, f32)>,
    // Sales of its closed days, in money.
    sales: f32,
    most_workers: u32,
    van_at_kerb: bool,
}

#[derive(Default)]
struct Barbers(BTreeMap<u64, Books>);

impl EconomyObserver for Barbers {
    fn freight_delivered(&mut self, shipment: &Shipment, allocator: &BuildingAllocator) {
        let ShipmentEndpoint::Building(index) = shipment.destination else {
            return;
        };
        let building = &allocator.buildings[index];
        if building.asset_id == BARBER {
            let local = shipment.source.building_id().is_some();
            let books = self.0.entry(building.parcel_id.raw()).or_default();
            books.deliveries.push((local, shipment.amount));
        }
    }

    fn building_day_closed(&mut self, core: &SimCore, index: usize) {
        let building = &core.allocator.buildings[index];
        if building.asset_id == BARBER {
            let books = self.0.entry(building.parcel_id.raw()).or_default();
            books.sales += building.daily_household_sales_value;
        }
    }
}

#[test]
fn a_barber_that_needs_goods_buys_them_and_uses_them_for_its_sales() {
    stand_on_test_economy(TestEconomy::GoodsBarber);
    let mut town = GrowthScenario::starter_town();
    with_food_factory(&mut town.core);
    let food = (town.core.demand.runtime_catalog())
        .resource_runtime_id_for_id("packaged_food")
        .unwrap();
    let mut barbers = Barbers::default();
    while town.core.time.day_index < 15 {
        town.core.step_frame_observed(FRAME_DT_S, &mut barbers);
        let core = &town.core;
        for (index, building) in core.allocator.buildings.iter().enumerate() {
            if building.asset_id != BARBER {
                continue;
            }
            let books = barbers.0.entry(building.parcel_id.raw()).or_default();
            books.opening_stock.get_or_insert(building.inventory_units(food));
            books.most_workers = books.most_workers.max(building.worker_count);
            if !books.van_at_kerb {
                let handle = core.allocator.building_handles.handle(index).to_bits();
                let agents = &core.agents.agents;
                books.van_at_kerb = (0..core.agents.len()).any(|agent| {
                    agents.vehicle_type[agent] == VEHICLE_FREIGHT_VAN
                        && agents.parking_trip[agent].target == handle
                        && agents.parking_trip[agent].phase == ParkingTripPhase::AtKerb
                });
            }
        }
    }
    let core = &town.core;
    let mut standing = 0;
    for building in core.allocator.buildings.iter().filter(|b| b.asset_id == BARBER) {
        let books = &barbers.0[&building.parcel_id.raw()];
        let delivered: f32 = books.deliveries.iter().map(|&(_, amount)| amount).sum();
        let used = delivered - building.inventory_units(food);
        let sold = (books.sales + building.daily_household_sales_value) / 20.0;
        eprintln!(
            "GOODS BARBER {}: opening stock {:?}, {} workers at most, {:?} delivered, {used:.2} kg used for {sold:.2} sales, cash {:.0}, van at the kerb {}",
            building.parcel_id.raw(),
            books.opening_stock,
            books.most_workers,
            books.deliveries,
            building.operating_budget,
            books.van_at_kerb
        );
        assert_eq!(books.opening_stock, Some(0.0), "it opens without goods");
        // Half a kilogram a sale, to within one hour's use at full sale.
        assert!((used - 0.5 * sold).abs() < 40.0 / 24.0, "{used} kg for {sold} sales");
        if books.deliveries.is_empty() {
            continue;
        }
        standing += 1;
        assert!(books.van_at_kerb, "a van stands at its kerb");
        assert!(building.funded_job_capacity > 0 && books.most_workers > 0, "the census funds it");
        assert!(sold > 0.0, "it sells");
    }
    assert!(standing > 0, "a barber opened and was supplied");
    let local = barbers.0.values().flat_map(|books| &books.deliveries).any(|&(local, _)| local);
    assert!(local, "the city's factory supplies a barber");
}
