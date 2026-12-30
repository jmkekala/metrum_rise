// SPDX-License-Identifier: GPL-3.0-or-later

//! A log landing and a sawmill in one city (`ECON-82` round F1): the landing's forest supplies
//! the mill by full truck loads. The landing is the frozen pack's farm on the forestry profile,
//! registered here and never part of the cities' stock.

use super::balance_fixtures::verify_accounting;
use super::placed_business_fixtures::{lay_road, register_mill};
use super::save_fixtures::{assert_same_bytes, save};
use super::*;
use crate::assets::asset::pile_bed::fixtures::register_landing;
use crate::assets::asset::{AnchorType, shown_stacks};
use crate::nodes::sim::core::frame::EconomyObserver;
use crate::nodes::simulation_node::vegetation_api::{CANOPY_SALT, publish_yards, scatter_layer};
use crate::simulation::agriculture::PolygonFootprint;
use crate::simulation::agriculture::felling::FellingCalendar;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::logistics::{Shipment, ShipmentEndpoint};
use crate::simulation::vegetation::edits::pack_patch_key;
use crate::simulation::vegetation::{VegetationConfig, VegetationGenerator};

const FARM: &str = "kuopio-test:building.agricultural.grain_farm_1";
const LANDING: &str = "test:log_landing";
const SAWMILL: &str = "test:sawmill";
const WORLD_M: f32 = 4096.0;
const LANDING_X: f32 = -1900.0;
// Among the works, 600 m from the homes and out of reach of its smoke.
const SAWMILL_X: f32 = 100.0;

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
    register_landing(&mut core.allocator.registry, "test", manifest, 9);
    assert_eq!(register_mill(core, "sawmill", "sawmill_basic"), SAWMILL);
}

// A served town (`CIV-03`) under forest with two forest roads, a landing of 100 ha they cross and a sawmill.
fn forestry_town() -> (GrowthScenario, usize) {
    let mut town = GrowthScenario::starter_town_with_services_in_world(WORLD_M);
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
    core.place_industry_building_internal(SAWMILL, SAWMILL_X, 8.0)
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
    // A load is ten workers' days and only a whole one is sold. The town's hiring sets the crew: one
    // worker alone from the second day on makes the first load by day 12.
    let report = town.run_diagnosed_days(14);
    verify_accounting(&report);
    let trade = report.business_cash_flow("forestry_basic", usize::MAX);
    assert!(trade.sales > 0.0 && trade.payroll > 0.0, "{report}");
    let path = |name: &str| {
        std::env::temp_dir().join(format!("metrum-forest-{name}-{}.sqlite", std::process::id()))
    };
    let (first, second) = (path("first"), path("second"));
    save(&mut town.core, &first);
    let mut loaded = GrowthScenario::starter_town_with_services_in_world(WORLD_M);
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
    // The cut patches are derived: two weeks after the area was opened the loaded town has the
    // saved one's, and its trees (round F3a).
    let forest = cut_forest(&town.core);
    assert!(forest.0 > 10, "{} bare compartments", forest.0);
    assert_eq!(cut_forest(&loaded.core), forest);
    let ground = |core: &SimCore| {
        (core.felled_ground.world_bounds(), core.felled_ground.bytes().to_vec())
    };
    assert!(ground(&town.core).1.contains(&255));
    assert_eq!(ground(&loaded.core), ground(&town.core));
    // So are the machines in the newest cut (round F4b).
    let machines = [&mut town.core, &mut loaded.core].map(|core| {
        for asset in crate::assets::authoring::model_draft::vehicle::fixtures::forest_assets() {
            core.allocator.registry.register("vehicles", asset, String::new());
        }
        core.rebuild_vehicle_catalogue();
        core.show_changed_yards();
        core.parking.standing_vehicles()
    });
    assert_eq!(machines[0].len(), 2);
    assert_eq!(machines[0], machines[1]);
    // Each day's close advanced the patches it changed.
    let (landing, today) = (&town.core.agriculture.sites()[0], town.core.time.day_index);
    let area = PolygonFootprint::new(&landing.polygon_world);
    let mut changes = std::collections::BTreeMap::<i64, u64>::new();
    for day in landing.opened_day + 1..=today {
        let calendar = FellingCalendar::new((WORLD_M, WORLD_M), town.core.vegetation.config.seed, day);
        let patches: std::collections::BTreeSet<_> =
            calendar.changed_in(&area, landing.opened_day).map(FellingCalendar::patch_of).collect();
        for [x, z] in patches {
            *changes.entry(pack_patch_key(x, z)).or_default() += 1;
        }
    }
    assert!(changes.len() > 3);
    for (key, times) in changes {
        assert!(town.core.vegetation_edits.patch_generation(key) >= times, "patch {key:x}");
    }
    crate::nodes::sim::core::scenario::save_fixtures::run_alike(&mut town.core, &mut loaded.core, 600, "forestry");
    for path in [first, second] {
        std::fs::remove_file(path).unwrap();
    }
}

// The bare compartments of the landing's side of the town, and every tree there as bits.
fn cut_forest(core: &SimCore) -> (usize, Vec<u32>) {
    let corner = Vector2::new(-WORLD_M * 0.5, 0.0);
    let bare = (0..24 * 24)
        .map(|i| corner + (Vector2::new((i % 24) as f32, (i / 24) as f32) + Vector2::splat(0.5)) * 64.0)
        .filter(|&at| core.felled_days_ago(at).is_some())
        .count();
    let cell = core.vegetation.canopy_cell_m;
    let trees = scatter_layer(core, corner, 1536.0, cell, CANOPY_SALT, true);
    (bare, trees.into_iter().map(f32::to_bits).collect())
}

// What a snapshot draws of the piles: every published row of the lot layer, as bits.
fn drawn_piles(core: &mut SimCore) -> Vec<u32> {
    core.publish_pending_building_site_changes();
    core.prepare_site_queries();
    publish_yards(core);
    core.show_changed_yards();
    core.build_lot_fences();
    let published = core.lot_fences.publication();
    let rows = published.chunks.values().flat_map(|chunk| chunk.rows());
    rows.map(f32::to_bits).collect()
}

// The stacks of the landing's pile that stand, and whether the last one is low.
fn standing(core: &SimCore, landing: usize) -> (usize, bool) {
    let key = core.allocator.yard_key(landing).unwrap();
    let plot = &core.lot_fences.graves[&key.0];
    (plot.shown, plot.last_low)
}

// The bar of a fortnight: every load that leaves the landing is a whole truck and trailer, and at
// each day's end the pile shows the day's stock.
#[test]
fn a_landings_pile_shows_its_stock_for_a_fortnight() {
    let (mut town, landing) = forestry_town();
    let logs = town.core.demand.runtime_catalog().resource_runtime_id_for_id("logs").unwrap();
    let (mut left, mut most, mut days) = (std::collections::BTreeMap::new(), 0, Vec::new());
    while town.core.time.day_index < 14 {
        let day = town.core.time.day_index;
        town.core.step_frame_observed(FRAME_DT_S, &mut Loads::default());
        for shipment in &town.core.logistics.shipments {
            if shipment.source == ShipmentEndpoint::Building(landing) && shipment.cargo_loaded {
                left.insert(shipment.id, shipment.amount);
            }
        }
        if town.core.time.day_index != day {
            drawn_piles(&mut town.core);
            let stock = town.core.allocator.buildings[landing].inventory_units(logs);
            let stands = standing(&town.core, landing);
            assert_eq!(stands, shown_stacks(stock, 9), "day {day}: {stock} kg");
            most = most.max(stands.0);
            days.push((stock.round(), stands));
        }
    }
    eprintln!("PILE by day {days:?}, loads left {left:?}");
    assert!(!left.is_empty() && most > 0);
    assert!(left.values().all(|kg| (kg - 40_000.0).abs() < 1.0), "{left:?}");
}

// A pile is derived: a town loaded from a save draws the bits the saved one drew, for a low, a
// middle and a full bed.
#[test]
fn a_pile_is_the_same_after_a_load() {
    let (mut town, landing) = forestry_town();
    let logs = town.core.demand.runtime_catalog().resource_runtime_id_for_id("logs").unwrap();
    for (tonnes, stands) in [(15.0, (1, true)), (130.0, (4, true)), (150.0, (4, false)), (400.0, (9, false))] {
        let stock = town.core.allocator.buildings[landing].inventory_units(logs);
        (town.core.allocator).change_stock(landing, logs, tonnes * 1_000.0 - stock);
        let drawn = drawn_piles(&mut town.core);
        assert_eq!(standing(&town.core, landing), stands, "{tonnes} t");
        let path = std::env::temp_dir()
            .join(format!("metrum-pile-{tonnes}-{}.sqlite", std::process::id()));
        save(&mut town.core, &path);
        let mut loaded = GrowthScenario::starter_town_with_services_in_world(WORLD_M);
        register_forestry(&mut loaded.core);
        loaded.core.load_game_internal(path.to_str().unwrap()).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(drawn_piles(&mut loaded.core), drawn, "{tonnes} t after a load");
        assert_eq!(standing(&loaded.core, landing), stands);
    }
}

// Round F5: the roads offered with an area are planned on the live roads and put back, so a town
// asked for offers runs on as its twin that was not.
#[test]
fn an_offer_of_roads_leaves_no_trace_in_the_run() {
    let path = |name: &str| {
        std::env::temp_dir().join(format!("metrum-offer-{name}-{}.sqlite", std::process::id()))
    };
    let run = |asked: bool| {
        let (mut town, landing) = forestry_town();
        for _ in 0..2 {
            let own = &town.core.agriculture.site_for_building(landing).unwrap().polygon_world;
            let back = own.iter().map(|corner| corner.y).fold(f32::MAX, f32::min);
            // West of the forest roads and down to 1.7 km, both out of their reach.
            let far = [(-2000.0, back), (-1000.0, back), (-1000.0, 1700.0), (-2000.0, 1700.0)]
                .map(|(x, z)| Vector2::new(x, z));
            if asked {
                let offer = town.core.offer_forest_roads(landing, &far).expect("an offer");
                assert!(!offer.roads.is_empty());
            }
            town.run_diagnosed_days(1);
        }
        let file = path(if asked { "asked" } else { "quiet" });
        save(&mut town.core, &file);
        file
    };
    assert_same_bytes(&run(true), &run(false), "the save of the town asked for roads");
}
