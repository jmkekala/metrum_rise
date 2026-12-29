// SPDX-License-Identifier: GPL-3.0-or-later

//! Recurring power margin with imported fuel, fixed staffed upkeep and amortized freight.
//! This worksheet is independent of physical trips, startup capital and construction costs.

use super::*;
use crate::simulation::economy::definitions::RuntimeResourcePort;
use crate::simulation::economy::households::load_staffed_positions;

// Goods and amortized freight of `quantity` a day of one input, imported by a plant at `staffing`.
fn imported_input_cost(
    catalog: &RuntimeEconomyCatalog,
    tuning: &RuntimeEconomyTuning,
    plant: &EconomyProfileRuntime,
    port: &RuntimeResourcePort,
    quantity: f32,
    staffing: f32,
) -> (f32, f32) {
    let goods = quantity
        * catalog
            .unit_price_for_resource(port.resource_runtime_id)
            .unwrap()
        * tuning.owa_import_price_multiplier;
    let (target, reorder, _) = plant.input_inventory_targets(port, staffing);
    let batch = port.shipment_batch_kg;
    let lot = ((target - reorder)
        .max(batch)
        .min(port.payload_kg)
        / batch)
        .floor()
        * batch;
    // Half-hour each way: one vehicle-hour per dispatch.
    let freight = quantity / lot
        * (tuning.logistics.dispatch_fee_currency + tuning.logistics.vehicle_hour_cost_currency);
    (goods, freight)
}

fn daily_margin(workers: u32, external_kwh: f32) -> f32 {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let plant = catalog.profile_for_id("power_plant_basic").unwrap();
    let staffing = workers as f32 / plant.worker_capacity as f32;
    let own_kwh = plant.electricity_demand_kwh_per_day(0.0, staffing, 0);
    let generation = (external_kwh + own_kwh).min(plant.power_capacity_kw * 24.0 * staffing);
    let revenue = (generation - own_kwh).max(0.0) * plant.unit_price_currency;
    let fuel = catalog.resource_runtime_id_for_id("coal").unwrap();
    let mut inputs = 0.0;
    let mut freight = 0.0;
    for port in &plant.inputs {
        // Coal follows dispatch; machinery upkeep follows staffed capacity even at low sales.
        let quantity = if port.resource_runtime_id == fuel {
            generation / plant.base_rate_units_per_day * port.units_per_day
        } else {
            port.units_per_day * staffing
        };
        let (goods, carriage) =
            imported_input_cost(&catalog, &tuning, plant, port, quantity, staffing);
        inputs += goods;
        freight += carriage;
    }
    let water_sewage: f32 = ["water_plant_basic", "wastewater_treatment_basic"]
        .iter()
        .map(|id| {
            catalog.profile_for_id(id).unwrap().unit_price_currency
                * tuning.owa_import_price_multiplier
        })
        .sum();
    revenue - inputs - freight - plant.daily_payroll(workers) as f32 - water_sewage
}

#[test]
fn reference_towns_cover_staffed_power_without_startup_capital() {
    // 170 residents * 5 + 85 occupied homes * 1 + 65 workplace kWh = 1,000 kWh/day.
    // `ECON-35`: 13.0125, 35.62 and 58.2125 before the job shares and the 80-100 band, then
    // 38.0125, 58.62 and 79.2125 with 10 % higher and 60 % secondary jobs.
    for (workers, expected_margin) in [(1, 38.0125), (2, 85.62), (3, 133.2125)] {
        let margin = daily_margin(workers, workers as f32 * 1000.0);
        assert!(
            (margin - expected_margin).abs() < 0.01,
            "{workers} workers: {margin}"
        );
    }
    assert!(
        daily_margin(2, 1000.0) < 0.0,
        "spare capacity alone cannot fund a second worker"
    );
    let catalog = load_runtime_economy_catalog().unwrap();
    let wage = catalog.profile_for_id("power_plant_basic").unwrap().average_daily_wage();
    assert!(
        daily_margin(1, 0.0) < -wage,
        "idle plants still pay upkeep and wages"
    );
}

// Wages and running costs a day of a water and a wastewater plant with `crews` of `full` workers.
// Electricity is imported; the plants' own water and sewage fees return to the city.
fn plant_pair_cost(crews: [u32; 2], full: [u32; 2]) -> (f32, f32) {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let price = catalog
        .profile_for_id("power_plant_basic")
        .unwrap()
        .unit_price_currency
        * tuning.owa_import_price_multiplier;
    let (mut wages, mut running) = (0.0, 0.0);
    for (service, id) in ["water_plant_basic", "wastewater_treatment_basic"]
        .into_iter()
        .enumerate()
    {
        let plant = catalog.profile_for_id(id).unwrap();
        let staffing = crews[service] as f32 / full[service] as f32;
        wages += plant.daily_payroll(crews[service]) as f32;
        running += plant.electricity_demand_kwh_per_day(0.0, staffing, 0) * price;
        for port in &plant.inputs {
            let quantity = port.units_per_day * staffing;
            let (goods, freight) =
                imported_input_cost(&catalog, &tuning, plant, port, quantity, staffing);
            running += goods + freight;
        }
    }
    (wages, running)
}

#[test]
fn water_and_wastewater_plants_staffed_by_load_pay_for_themselves_from_600_residents() {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let plants = ["water_plant_basic", "wastewater_treatment_basic"]
        .map(|id| catalog.profile_for_id(id).unwrap());
    let full = plants.map(|plant| plant.worker_capacity);
    // The crews of 3 and 3 before `ECON-44`, at full operation.
    let (wages, running) = plant_pair_cost([3, 3], [3, 3]);
    let before = wages + running;
    let net = |residents: u32| {
        let crews = plants.map(|plant| {
            load_staffed_positions(
                plant,
                plant.full_crew_residents.unwrap(),
                u64::from(residents),
                1,
            )
        });
        let (wages, running) = plant_pair_cost(crews, full);
        let income = residents as f32 * tuning.households.water_sewage_cost_per_member_per_day;
        (wages + running, income)
    };
    for residents in [100, 300] {
        let (cost, _) = net(residents);
        assert!(cost <= before + plants[0].average_daily_wage(), "{residents}: {cost}");
    }
    for residents in [600, 1_200, 1_400, 2_400] {
        let (cost, income) = net(residents);
        assert!(income >= cost, "{residents}: {income} against {cost}");
    }
}

#[test]
fn electricity_profiles_preserve_standby_area_and_resident_demand() {
    let catalog = load_runtime_economy_catalog().unwrap();
    let home = catalog.profile_for_id("basic_household_demand").unwrap();
    assert_eq!(home.electricity_demand_kwh_per_day(0.0, 0.0, 2), 11.0);
    let mine = catalog.profile_for_id("coal_mine_basic").unwrap();
    assert_eq!(mine.electricity_demand_kwh_per_day(1.0, 0.0, 0), 62.0);
    assert_eq!(mine.electricity_demand_kwh_per_day(1.0, 1.0, 0), 602.0);
    assert_eq!(mine.electricity_demand_kwh_per_day(2.0, 0.5, 0), 662.0);
    let plant = catalog.profile_for_id("power_plant_basic").unwrap();
    assert_eq!(
        plant.base_rate_units_per_day,
        plant.power_capacity_kw * 24.0
    );
    assert_eq!(plant.utility_quantity_unit.unwrap().symbol(), "kWh");
}
