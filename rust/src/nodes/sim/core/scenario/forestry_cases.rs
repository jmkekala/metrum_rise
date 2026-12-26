// SPDX-License-Identifier: GPL-3.0-or-later

//! A log landing and a sawmill in one city (`ECON-82` round F1): the landing's forest supplies
//! the mill by full truck loads. The landing is the frozen pack's farm on the forestry profile,
//! registered here and never part of the cities' stock.

use super::balance_cases::verify_accounting;
use super::placed_business_cases::{lay_road, register_mill};
use super::save_cases::{assert_same_bytes, save};
use super::*;
use crate::assets::asset::AnchorType;
use crate::nodes::sim::core::frame::EconomyObserver;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::logistics::Shipment;
use crate::simulation::vegetation::{VegetationConfig, VegetationGenerator};

const FARM: &str = "kuopio-test:building.agricultural.grain_farm_1";
const LANDING: &str = "test:log_landing";
const SAWMILL: &str = "test:sawmill";
const WORLD_M: f32 = 4096.0;
const LANDING_X: f32 = -1900.0;

// Registers the landing and the sawmill's building on its profile.
fn register_forestry(core: &mut SimCore) {
    let mut manifest = core.allocator.registry.get(FARM).unwrap().manifest.clone();
    manifest.asset_id = "log_landing".to_owned();
    let building = manifest.building.as_mut().unwrap();
    building.economy_profile = Some("forestry_basic".to_owned());
    building.field.as_mut().unwrap().resource = "logs".to_owned();
    // No dock: the truck and trailer loads at the kerb, as at a landing.
    manifest.anchors.retain(|anchor| anchor.anchor_type != AnchorType::LoadingBay);
    for anchor in &mut manifest.anchors {
        if anchor.anchor_type == AnchorType::Driveway {
            anchor.vehicle_class = Some("car".to_owned());
        }
    }
    manifest.validate().expect("the landing's manifest");
    (core.allocator.registry).register("test", manifest, String::new());
    assert_eq!(register_mill(core, "sawmill", "sawmill_basic"), SAWMILL);
}

// A town under forest with two forest roads, a landing of 100 ha they cross and a sawmill.
fn forestry_town() -> (GrowthScenario, usize) {
    let mut town = GrowthScenario::starter_town_in_world(WORLD_M);
    let core = &mut town.core;
    let forest = VegetationConfig {
        coverage: 1.0,
        ..VegetationConfig::default()
    };
    core.vegetation = VegetationGenerator::resolve(forest, &core.config);
    register_forestry(core);
    for x in [LANDING_X + 240.0, LANDING_X + 740.0] {
        lay_road(core, &[(x, 0.0), (x, 850.0)], 1, 1);
    }
    let landing = place_work_area_site(core, LANDING, None, 100.0, LANDING_X);
    core.place_industry_building_internal(SAWMILL, -700.0, 8.0)
        .expect("the sawmill");
    (town, landing)
}

// The landing's loads by the day they arrived, with whether a building of the city took them.
#[derive(Default)]
struct Loads {
    day: u32,
    arrived: Vec<(u32, f32, bool)>,
    // The workers of each of its hours, by the day.
    crew_hours: Vec<u32>,
}

impl EconomyObserver for Loads {
    fn hourly_economy(&mut self, core: &SimCore) {
        self.day = core.time.day_index;
        let landing = (core.allocator.buildings.iter())
            .find(|building| building.asset_id == LANDING)
            .expect("the landing stands");
        self.crew_hours.resize(self.day as usize + 1, 0);
        self.crew_hours[self.day as usize] += landing.worker_count;
    }

    fn freight_delivered(&mut self, shipment: &Shipment, allocator: &BuildingAllocator) {
        let from = shipment.source.building_id();
        if from.is_some_and(|index| allocator.buildings[index].asset_id == LANDING) {
            let local = shipment.destination.building_id().is_some();
            self.arrived.push((self.day, shipment.amount, local));
        }
    }
}

#[test]
fn a_landings_forest_supplies_the_citys_sawmill_by_full_loads() {
    let (mut town, landing) = forestry_town();
    let site = town.core.agriculture.site_for_building(landing).unwrap();
    assert_eq!(site.productive_m2, site.area_m2);
    assert!((site.productive_m2 - 1_000_000.0).abs() < 1.0);
    let mut loads = Loads::default();
    while town.core.time.day_index < 80 {
        town.core.step_frame_observed(FRAME_DT_S, &mut loads);
    }
    let local = loads.arrived.iter().filter(|load| load.2).count();
    let crews: Vec<_> = loads.crew_hours.iter().map(|hours| hours / 24).collect();
    eprintln!(
        "LANDING to day 80: {} loads, {local} in the city, workers by day {crews:?}, loads {:?}",
        loads.arrived.len(),
        loads.arrived
    );
    assert!(local > 0, "the sawmill buys the city's logs");
    assert!(
        loads.arrived.iter().all(|load| (load.1 - 40_000.0).abs() < 1.0),
        "a load is a whole truck and trailer: {:?}",
        loads.arrived
    );
    // Ten workers' day is one load, so in the days of a whole crew about one leaves a day.
    let window = |from: usize| -> (f32, usize) {
        let hours: u32 = loads.crew_hours[from..80].iter().sum();
        let sent = loads.arrived.iter().filter(|load| load.0 as usize >= from).count();
        (hours as f32 / 240.0, sent)
    };
    let (made, sent) = window(50);
    assert!((made - sent as f32).abs() <= 3.0, "{sent} loads sent of {made} made");
    assert!(sent >= 24, "about one load a day: {sent} in 30 days");
}

#[test]
fn a_forestry_town_keeps_its_books_and_saves_the_same_bytes() {
    let (mut town, _) = forestry_town();
    let report = town.run_diagnosed_days(10);
    verify_accounting(&report);
    let trade = report.business_cash_flow("forestry_basic", usize::MAX);
    assert!(trade.sales > 0.0 && trade.payroll > 0.0, "{report}");
    let path = |name: &str| {
        std::env::temp_dir().join(format!("metrum-forest-{name}-{}.sqlite", std::process::id()))
    };
    let (first, second) = (path("first"), path("second"));
    save(&mut town.core, &first);
    let mut loaded = GrowthScenario::starter_town_in_world(WORLD_M);
    register_forestry(&mut loaded.core);
    (loaded.core)
        .load_game_internal(first.to_str().unwrap())
        .unwrap();
    loaded.core.time.speed_multiplier = town.core.time.speed_multiplier;
    save(&mut loaded.core, &second);
    assert_same_bytes(&first, &second, "the save of the forestry town loaded from it");
    let sites = |core: &SimCore| {
        (core.agriculture.sites().iter())
            .map(|site| (site.productive_m2, site.opened_day))
            .collect::<Vec<_>>()
    };
    assert_eq!(sites(&loaded.core), sites(&town.core));
    super::save_cases::run_alike(&mut town.core, &mut loaded.core, 600, "forestry");
    for path in [first, second] {
        std::fs::remove_file(path).unwrap();
    }
}
