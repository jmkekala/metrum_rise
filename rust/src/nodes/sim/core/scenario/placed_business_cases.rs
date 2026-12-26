// SPDX-License-Identifier: GPL-3.0-or-later

//! A private processor on a site the player places (`ECON-66`): it stands without a zone and
//! without a parcel, as a mine does, and works, trades, pays and fails as a grown factory does.
//! Its test asset is the frozen food factory with the `private_business` key, registered here
//! and never part of the cities' stock.

use super::balance_cases::verify_accounting;
use super::generated_industry_cases::with_food_factory;
use super::save_cases::{assert_same_bytes, run_alike, save, save_and_load};
use super::*;
use crate::assets::asset::PlacementMode;
use crate::nodes::sim::core::frame::EconomyObserver;
use crate::simulation::buildings::allocator::{
    BuildingAllocator, ExplicitPlacementKind, ExplicitServicePlacementRejection,
};
use crate::simulation::economy::definitions::{EconomyProfileRuntimeKind, compile_test_catalog};
use crate::simulation::economy::logistics::{Shipment, ShipmentEndpoint};
use std::path::PathBuf;

const FOOD_FACTORY: &str = "kuopio-test:building.industrial.food_processing_factory_1";
const PLANT: &str = "kuopio-test:building.power.power_plant_1";
const MINE: &str = "kuopio-test:building.industrial.coal_mine_1";
const FARM: &str = "kuopio-test:building.agricultural.grain_farm_1";
const MILL: &str = "test:placed_mill";
const MILL_PROFILE: &str = "food_processor_basic";
// On the trunk between the border and the town, clear of its cross streets.
const SITE: (f32, f32) = (-700.0, 8.0);

// Registers `test:<name>`: the food factory's building on `profile`, placed by the player.
pub(super) fn register_mill(core: &mut SimCore, name: &str, profile: &str) -> String {
    let mut manifest = (core.allocator.registry.get(FOOD_FACTORY).unwrap().manifest).clone();
    manifest.asset_id = name.to_owned();
    let building = manifest.building.as_mut().unwrap();
    building.placement_mode = PlacementMode::Explicit;
    building.zone_type = None;
    building.density = None;
    building.economy_profile = Some(profile.to_owned());
    building.private_business = true;
    manifest.validate().expect("a placed business's manifest");
    (core.allocator.registry).register("test", manifest, String::new());
    core.refresh_after_asset_registry();
    format!("test:{name}")
}

// The starter town with the mill placed on its trunk at founding, and the mill's index.
fn town_with_a_mill() -> (GrowthScenario, usize) {
    let mut town = GrowthScenario::starter_town();
    let core = &mut town.core;
    assert_eq!(register_mill(core, "placed_mill", MILL_PROFILE), MILL);
    let mill = (core.place_industry_building_internal(MILL, SITE.0, SITE.1)).expect("the mill");
    (town, mill)
}

// The one mill: growth never adds another.
fn mill(core: &SimCore) -> usize {
    let mut mills = (core.allocator.buildings.iter().enumerate())
        .filter(|(_, b)| b.asset_id == MILL)
        .map(|(index, _)| index);
    let index = mills.next().expect("the mill stands");
    assert_eq!(mills.next(), None, "growth stood a second mill");
    index
}

// The mill's deliveries in order and its daily settlements.
#[derive(Default)]
struct Books {
    // `true` for an output delivered to a building of the city, `false` for one at the border.
    outputs: Vec<bool>,
    inputs: u32,
    opened: (f64, f64, f32),
    // Property tax, profit tax and the water and sewage bill of each day.
    days: Vec<(f64, f64, f64)>,
    most_workers: u32,
    most_output: f32,
}

fn is_mill(allocator: &BuildingAllocator, end: ShipmentEndpoint) -> bool {
    end.building_id()
        .and_then(|index| allocator.buildings.get(index))
        .is_some_and(|b| b.asset_id == MILL)
}

impl EconomyObserver for Books {
    fn hourly_economy(&mut self, core: &SimCore) {
        let food = (core.demand.runtime_catalog())
            .resource_runtime_id_for_id("packaged_food")
            .unwrap();
        let building = &core.allocator.buildings[mill(core)];
        self.most_workers = self.most_workers.max(building.worker_count);
        self.most_output = self.most_output.max(building.inventory_units(food));
    }

    fn freight_delivered(&mut self, shipment: &Shipment, allocator: &BuildingAllocator) {
        if is_mill(allocator, shipment.destination) {
            self.inputs += 1;
        }
        if is_mill(allocator, shipment.source) {
            (self.outputs).push(shipment.destination.building_id().is_some());
        }
    }

    fn building_day_opened(&mut self, core: &SimCore, index: usize) {
        self.opened = (
            core.treasury.pending_industrial_property_tax,
            core.treasury.pending_business_profit_tax,
            core.allocator.buildings[index].operating_budget,
        );
    }

    fn building_day_closed(&mut self, core: &SimCore, index: usize) {
        let building = &core.allocator.buildings[index];
        if building.asset_id != MILL {
            return;
        }
        let property = core.treasury.pending_industrial_property_tax - self.opened.0;
        let profit = core.treasury.pending_business_profit_tax - self.opened.1;
        let paid = f64::from(self.opened.2) - f64::from(building.operating_budget);
        self.days.push((property, profit, paid - property - profit));
    }
}

#[test]
fn a_placed_processor_opens_on_a_grown_factorys_equity() {
    let mut town = GrowthScenario::starter_town();
    let grown = with_food_factory(&mut town.core);
    let core = &mut town.core;
    register_mill(core, "placed_mill", MILL_PROFILE);
    let handle = core.allocator.building_handles.handle(grown);
    let placed = (core.place_industry_building_internal(MILL, SITE.0, SITE.1)).unwrap();
    let grown = core.allocator.building_handles.resolve(handle).unwrap();
    let [grown, placed] = [grown, placed].map(|index| &core.allocator.buildings[index]);
    assert_eq!(grown.zone_type, ZoneType::Industrial);
    assert_eq!(placed.zone_type, ZoneType::None);
    assert!(placed.parcel_id.is_none());
    assert_eq!(
        grown.economy_profile_runtime_id,
        placed.economy_profile_runtime_id
    );
    assert!(placed.operating_budget > 10_000.0);
    assert_eq!(
        grown.operating_budget.to_bits(),
        placed.operating_budget.to_bits()
    );
}

#[test]
fn a_placed_processor_works_trades_and_pays_as_a_factory() {
    let (mut town, _) = town_with_a_mill();
    let mut books = Books::default();
    while town.core.time.day_index < 25 {
        town.core.step_frame_observed(FRAME_DT_S, &mut books);
    }
    let core = &town.core;
    let index = mill(core);
    let building = &core.allocator.buildings[index];
    eprintln!(
        "PLACED MILL to day 25: {} workers at most, {} t food at most, {} loads in, {} local and {} exported loads out, cash {:.0}, days {:?}",
        books.most_workers,
        books.most_output / 1000.0,
        books.inputs,
        books.outputs.iter().filter(|&&local| local).count(),
        books.outputs.iter().filter(|&&local| !local).count(),
        building.operating_budget,
        &books.days[books.days.len() - 5..]
    );
    assert!(books.most_workers > 0, "it hires");
    assert!(books.inputs > 0, "it buys its inputs");
    assert!(books.most_output > 0.0, "it stocks its output");
    assert!(books.outputs.contains(&true), "it sells in the city");
    assert!(books.outputs.contains(&false), "it exports");
    assert!(
        books.outputs[0],
        "a local buyer is served before the border: {:?}",
        books.outputs
    );
    for (day, &(property, _, utilities)) in books.days.iter().enumerate() {
        assert!((property - 35.0).abs() < 1e-3, "day {day}: {property}");
        assert!(utilities > 0.0, "day {day}: water and sewage {utilities}");
    }
    assert!(
        books.days.iter().any(|&(_, profit, _)| profit > 0.0),
        "it pays profit tax: {:?}",
        books.days
    );

    // the census reckons with the same property tax as it pays
    let profile = core
        .demand
        .runtime_catalog()
        .profile_for_id(MILL_PROFILE)
        .unwrap();
    let operation = (core.households.job_funding)
        .funded_operation(
            index,
            building,
            profile,
            [0.0; 3],
            core.demand.runtime_tuning(),
            &core.fiscal_policy,
            core.time.minute_of_day,
        )
        .expect("the mill's jobs are funded");
    assert_eq!(operation.prices.property_tax, 35.0);

    // its jobs are industry's in the city's overview
    let jobs = town
        .core
        .daily_city_flow_diagnostics()
        .industrial_job_capacity;
    let zoned: u32 = (town.core.allocator.buildings.iter())
        .filter(|b| b.zone_type == ZoneType::Industrial && !b.is_under_construction())
        .filter_map(|b| {
            (town.core.demand.runtime_catalog())
                .profile_by_runtime_id(b.economy_profile_runtime_id)
                .map(|profile| profile.worker_capacity)
        })
        .sum();
    assert_eq!(jobs, zoned + 24, "the mill's 24 jobs are industry's");

    // the scenario's ledger sees it among the businesses, its accounts closed
    let report = town.run_diagnosed_days(5);
    verify_accounting(&report);
    let firm = (report.business_outcomes())
        .find(|firm| firm.profile_id == MILL_PROFILE && firm.parcel_id == 0)
        .expect("the ledger sees the mill");
    assert!(firm.staffed_worker_hours > 0.0, "{firm:?}");
}

#[test]
fn a_starved_placed_processor_is_deserted_and_stays_until_it_is_bulldozed() {
    let (mut town, index) = town_with_a_mill();
    town.core.benchmark_mode = false;
    let opening = town.core.allocator.buildings[index].operating_budget;

    // bulldozed and undone at once, it returns as it was
    assert!(town.core.bulldoze_building(index));
    assert!(
        town.core
            .allocator
            .buildings
            .iter()
            .all(|b| b.asset_id != MILL)
    );
    assert!(town.core.undo_action_internal());
    let building = &town.core.allocator.buildings[mill(&town.core)];
    assert_eq!(building.zone_type, ZoneType::None);
    assert!(building.parcel_id.is_none());
    assert_eq!(building.operating_budget.to_bits(), opening.to_bits());

    town.run_days(3);
    let index = mill(&town.core);
    let building = &mut town.core.allocator.buildings[index];
    assert!(building.worker_count > 0, "it works before its loss");
    building.operating_budget = -1_000_000.0;
    let centre = (building.center_x, building.center_y);
    // two windows: the first ends in distress, the second deserts it
    town.run_days(1);
    let building = &town.core.allocator.buildings[mill(&town.core)];
    assert!(building.budget_distress && !building.is_deserted);
    town.run_days(1);
    assert!(town.core.allocator.buildings[mill(&town.core)].is_deserted);
    town.run_days(20);
    let building = &town.core.allocator.buildings[mill(&town.core)];
    assert!(building.is_deserted, "no owner takes it");
    assert_eq!((building.center_x, building.center_y), centre);
    assert_eq!(building.worker_count, 0, "its workers left");

    assert!(town.core.bulldoze_building(mill(&town.core)));
    assert!(town.core.undo_action_internal());
    assert!(town.core.allocator.buildings[mill(&town.core)].is_deserted);
}

#[test]
fn a_road_over_a_placed_processors_lot_is_refused() {
    let (mut town, index) = town_with_a_mill();
    let core = &mut town.core;
    core.adopt_book_and_seal_take();
    core.finalize_network_render_products();
    let lot = core.allocator.building_sites[index].lot_footprint_world;
    let x = (lot[0].x + lot[2].x) * 0.5;
    let edges = core.region_graph.edge_count();
    let outcome = core.commit_road(
        RoadCommitRequest {
            points: vec![Vector3::new(x, 0.0, 120.0), Vector3::new(x, 0.0, 0.0)],
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview: None,
        },
        Instant::now(),
        Default::default(),
    );
    assert_eq!(outcome.rejection_reason, "plotted_building_overlap");
    assert_eq!(core.region_graph.edge_count(), edges);
    assert_eq!(mill(core), index);
}

#[test]
fn a_town_with_a_placed_processor_saves_the_same_bytes_and_continues_alike() {
    let (mut town, _) = town_with_a_mill();
    town.run_days(12);
    let core = &mut town.core;
    assert!(core.allocator.buildings[mill(core)].worker_count > 0);
    let path = |name: &str| -> PathBuf {
        std::env::temp_dir().join(format!(
            "metrum-placed-mill-{name}-{}.sqlite",
            std::process::id()
        ))
    };
    let (first, second) = (path("first"), path("second"));
    let mut loaded = save_and_load(core, &first);
    save(&mut loaded, &second);
    assert_same_bytes(
        &first,
        &second,
        "the save of the mill's town loaded from it",
    );
    run_alike(core, &mut loaded, 600, "placed-mill");
    for path in [first, second] {
        std::fs::remove_file(path).unwrap();
    }
}

// The Industry menu's assets: the farms and mines with their area as before, and the mill, which
// draws none.
#[test]
fn the_industry_menu_adds_the_placed_processor_alone() {
    let mut town = GrowthScenario::starter_town();
    let core = &mut town.core;
    let menu = |core: &SimCore| -> Vec<(String, String, String)> {
        let registry = &core.allocator.registry;
        let mut menu: Vec<_> = (registry.qualified_ids())
            .filter_map(|id| {
                let (kind, resource) = registry.industry_area_kind(id)?;
                Some((id.to_owned(), kind.to_owned(), resource.to_owned()))
            })
            .collect();
        menu.sort_unstable();
        menu
    };
    let before = menu(core);
    let registry = &core.allocator.registry;
    let areas = (registry.qualified_ids()).filter(|id| registry.is_industry_area_asset(id));
    assert_eq!(before.len(), areas.count());
    for (id, kind, resource) in &before {
        let drawn = match kind.as_str() {
            "extractor" => registry.extractor_resource(id),
            "field" => registry.field_resource(id),
            other => panic!("{id}: {other}"),
        };
        assert_eq!(drawn, Some(resource.as_str()), "{id}");
    }
    assert!(before.iter().any(|(_, kind, _)| kind == "extractor"));
    assert!(before.iter().any(|(_, kind, _)| kind == "field"));
    register_mill(core, "placed_mill", MILL_PROFILE);
    let mut after = before;
    after.push((MILL.to_owned(), "none".to_owned(), String::new()));
    after.sort_unstable();
    assert_eq!(menu(core), after);
}

// The price every placed building follows, 2,500 a lot cell, as the hover shows it and the
// treasury pays it, once: the sawmill's lot and the pulp mill's.
#[test]
fn a_mills_price_is_its_lots_cells_shown_and_charged_alike() {
    for (width, depth, price) in [(8, 7, 140_000.0), (12, 7, 210_000.0)] {
        let mut town = GrowthScenario::starter_town();
        let core = &mut town.core;
        core.benchmark_mode = false;
        register_mill(core, "placed_mill", MILL_PROFILE);
        let mut manifest = core.allocator.registry.get(MILL).unwrap().manifest.clone();
        let building = manifest.building.as_mut().unwrap();
        (building.lot_width_cells, building.lot_depth_cells) = (width, depth);
        // the larger lot's street edge has no driveway or paving of the smaller one
        manifest.anchors.retain(|anchor| anchor.name == "main");
        manifest.site_surfaces.clear();
        (core.allocator.registry).register("test", manifest, String::new());
        core.refresh_after_asset_registry();
        let hover = (core.get_industry_building_placement_preview_internal(MILL, SITE.0, SITE.1))
            .expect("the hover");
        assert!(hover.preview.valid, "{:?}", hover.preview.rejection);
        assert_eq!(core.explicit_building_build_cost(MILL), price);
        let (balance, spent) = (core.treasury.balance, core.treasury.lifetime_build_cost);
        (core.place_industry_building_internal(MILL, SITE.0, SITE.1)).expect("the mill");
        assert_eq!(balance - core.treasury.balance, price);
        assert_eq!(core.treasury.lifetime_build_cost - spent, price);
    }
    // the power plant's, the mine's and the farm's are as they were
    for (id, price) in [(PLANT, 135_000.0), (MINE, 62_500.0), (FARM, 30_000.0)] {
        let mut town = GrowthScenario::starter_town();
        let core = &mut town.core;
        core.benchmark_mode = false;
        assert_eq!(core.explicit_building_build_cost(id), price);
        let balance = core.treasury.balance;
        if id == PLANT {
            core.place_service_building_internal(id, SITE.0, SITE.1)
        } else {
            core.place_industry_building_internal(id, SITE.0, SITE.1)
        }
        .expect(id);
        assert_eq!(balance - core.treasury.balance, price, "{id}");
    }
}

// The note under the price names the profile's jobs while fewer people are without work, for a
// mill, a mine and a service building alike, and refuses nothing. A parking lot has no jobs.
#[test]
fn a_hover_notes_more_jobs_than_people_without_work() {
    let mut town = GrowthScenario::starter_town();
    let core = &mut town.core;
    register_mill(core, "placed_mill", MILL_PROFILE);
    let workers = |core: &SimCore, id: &str| {
        let catalog = core.demand.runtime_catalog();
        (core.allocator.worker_capacity_for_asset_with_catalog(id, catalog)).unwrap()
    };
    assert_eq!(workers(core, MILL), 24);
    let hover = |core: &mut SimCore, id: &str| {
        let hover = if core.allocator.registry.is_city_service_asset(id) {
            core.get_service_building_placement_preview_internal(id, SITE.0, SITE.1)
        } else {
            core.get_industry_building_placement_preview_internal(id, SITE.0, SITE.1)
        }
        .unwrap();
        assert!(hover.preview.valid, "{id}: {:?}", hover.preview.rejection);
        hover.warnings
    };
    for id in [MILL, PLANT, MINE] {
        let jobs = workers(core, id);
        for (unemployed, noted) in [(0, true), (jobs - 1, true), (jobs, false), (500, false)] {
            core.demand.set_unemployed_for_test(unemployed);
            let expected: Vec<String> = noted
                .then(|| format!("{jobs} jobs, {unemployed} people without work"))
                .into_iter()
                .collect();
            assert_eq!(hover(core, id), expected, "{id}");
        }
    }
    core.demand.set_unemployed_for_test(0);
    core.place_industry_building_internal(MILL, SITE.0, SITE.1)
        .expect("a note refuses nothing");
    let refused = (core.get_industry_building_placement_preview_internal(MILL, SITE.0, SITE.1))
        .unwrap();
    assert!(!refused.preview.valid && refused.warnings.is_empty());
}

// A road of the given lanes through `points`, joined to what it meets.
pub(super) fn lay_road(
    core: &mut SimCore,
    points: &[(f32, f32)],
    fwd_lanes: i32,
    bkw_lanes: i32,
) {
    let outcome = core.commit_road(
        RoadCommitRequest {
            points: (points.iter())
                .map(|&(x, z)| Vector3::new(x, 0.0, z))
                .collect(),
            fwd_lanes,
            bkw_lanes,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview: None,
        },
        Instant::now(),
        Default::default(),
    );
    assert!(outcome.rejection_reason.is_empty(), "{}", outcome.rejection_reason);
    // The parcel book's job is finished outside the pool, as the frame does.
    if let Some(completion) = core.parcel_book_completion() {
        completion.wait();
    }
    core.finalize_network_render_products();
}

// The note names a door no truck from a border reaches: a street of its own, until it is joined
// to the town's; and on a one-way road the lot across the lanes, for a profile whose goods go by
// truck and trailer, which never crosses a lane to a door (`PARK-49`), and for no other. While the
// border tables are not of the present roads the hover notes nothing and sweeps nothing.
#[test]
fn a_hover_notes_a_door_no_truck_reaches() {
    const NOTE: &str = "no truck route to a border";
    let mut town = GrowthScenario::starter_town();
    register_mill(&mut town.core, "placed_mill", MILL_PROFILE);
    let sawmill = register_mill(&mut town.core, "placed_sawmill", "sawmill_basic");
    let noted = |town: &mut GrowthScenario, id: &str, (x, z): (f32, f32)| {
        let core = &mut town.core;
        let hover = core
            .get_industry_building_placement_preview_internal(id, x, z)
            .unwrap();
        assert!(hover.preview.valid, "{:?}", hover.preview.rejection);
        hover.warnings.iter().any(|note| note == NOTE)
    };
    lay_road(&mut town.core, &[(-900.0, 600.0), (-600.0, 600.0)], 1, 1);
    let island = (-750.0, 608.0);
    assert!(!noted(&mut town, MILL, island), "the tables are not of these roads");
    town.run_days(1);
    assert!(!noted(&mut town, MILL, SITE));
    assert!(noted(&mut town, MILL, island) && noted(&mut town, &sawmill, island));
    let handles = town.core.allocator.buildings.len();
    town.core
        .place_industry_building_internal(MILL, island.0, island.1)
        .expect("a note refuses nothing");
    assert_eq!(town.core.allocator.buildings.len(), handles + 1);
    assert!(town.core.bulldoze_building(handles));

    lay_road(&mut town.core, &[(-900.0, 600.0), (-900.0, 0.0)], 1, 1);
    // a one-way way round from the trunk and back to it
    let round = [(-500.0, 0.0), (-500.0, 300.0), (-250.0, 300.0), (-250.0, 200.0), (-400.0, 200.0), (-400.0, 0.0)];
    lay_road(&mut town.core, &round, 1, 0);
    town.run_days(1);
    assert!(!noted(&mut town, MILL, island) && !noted(&mut town, &sawmill, island));
    let sides = [(-375.0, 308.0), (-375.0, 292.0)];
    assert_eq!(sides.map(|at| noted(&mut town, MILL, at)), [false, false]);
    let far = sides.map(|at| noted(&mut town, &sawmill, at));
    assert_eq!(far.iter().filter(|&&note| note).count(), 1, "{far:?}");
}

#[test]
fn growth_never_offers_a_placed_processor() {
    use crate::assets::ZoneClass;
    let mut town = GrowthScenario::starter_town();
    let core = &mut town.core;
    register_mill(core, "placed_mill", MILL_PROFILE);
    let registry = &core.allocator.registry;
    assert!(registry.is_placed_business_asset(MILL));
    assert!(!registry.is_industry_area_asset(MILL));
    assert!(!registry.is_city_service_asset(MILL));
    for zone in [
        ZoneClass::Residential,
        ZoneClass::Commercial,
        ZoneClass::Industrial,
    ] {
        assert!(
            registry
                .buildings_for_zone(zone)
                .iter()
                .all(|id| id != MILL)
        );
        assert!((["low", "medium", "high"].iter()).all(|density| {
            (registry.buildings_for_zone_density(zone, density).iter()).all(|id| id != MILL)
        }));
    }
    let ids: Vec<&str> = registry.qualified_ids().collect();
    for id in ids {
        for selection in 0..8 {
            assert_ne!(registry.next_level(id, selection), Some(MILL), "{id}");
            assert_ne!(registry.prev_level(id, selection), Some(MILL), "{id}");
        }
    }
    assert_eq!(registry.next_level(MILL, 0), None);
    assert_eq!(registry.prev_level(MILL, 0), None);
    // nor does a town that grows stand one
    town.run_days(20);
    assert!(
        town.core
            .allocator
            .buildings
            .iter()
            .all(|b| b.asset_id != MILL)
    );
}

// The placing's own refusals, before any road is looked at: a profile that is no processor, and
// a processor without one of the two timing profiles a site without a zone needs.
#[test]
fn a_placed_processor_needs_a_processor_profile_with_both_timing_profiles() {
    const AUTHORED: &str = include_str!("../../../../../../economy/profiles.toml");
    let mut town = GrowthScenario::starter_town();
    let core = &mut town.core;
    let mill = register_mill(core, "placed_mill", MILL_PROFILE);
    let store = register_mill(core, "placed_store", "grocery_basic");
    let unknown = register_mill(core, "placed_unknown", "no_such_profile");
    let refusal = |asset: &str, source: &str| {
        let catalog = compile_test_catalog(source).unwrap();
        (core.allocator)
            .prepare_explicit_placement(
                ExplicitPlacementKind::Industry,
                asset,
                Vector2::new(SITE.0, SITE.1),
                core.config.zone_cell_m,
                &core.region_graph,
                &core.transit_network.roadbed,
                &core.heightmap,
                &catalog,
                |_| Ok(Vec::new()),
            )
            .err()
    };
    let unavailable = Some(ExplicitServicePlacementRejection::ProcessorProfileUnavailable);
    assert_eq!(refusal(&mill, AUTHORED), None);
    assert_eq!(refusal(&store, AUTHORED), unavailable, "a store's profile");
    assert_eq!(refusal(&unknown, AUTHORED), unavailable, "no profile");
    let start = AUTHORED.find("id = \"food_processor_basic\"").unwrap();
    for line in [
        "freight_timing_profile = \"always_open\"\n",
        "work_schedule_profile = \"three_shift_work\"\n",
    ] {
        let at = start + AUTHORED[start..].find(line).unwrap();
        let source = format!("{}{}", &AUTHORED[..at], &AUTHORED[at + line.len()..]);
        assert_eq!(refusal(&mill, &source), unavailable, "without {line}");
    }
    // an explicit processor without the key is no industry building, as before
    let mut manifest = core.allocator.registry.get(MILL).unwrap().manifest.clone();
    manifest.building.as_mut().unwrap().private_business = false;
    (core.allocator.registry).register("test", manifest, String::new());
    assert_eq!(
        core.place_industry_building_internal(MILL, SITE.0, SITE.1),
        Err(ExplicitServicePlacementRejection::NotIndustryBuilding)
    );
}

// A placed building is known by its zone and its profile's kind, so an explicit asset on a
// processor's profile without the key would start to work as a business: none ships.
#[test]
fn no_explicit_asset_binds_a_processor_without_the_key() {
    let catalog = crate::simulation::economy::definitions::load_runtime_economy_catalog().unwrap();
    let mut explicit = 0;
    for folder in ["godot/bootstrap/mods", "godot/tests/mods"] {
        for pack in std::fs::read_dir(fixture_repository().join(folder)).unwrap() {
            let pack = pack.unwrap().path();
            if !pack.is_dir() {
                continue;
            }
            let mut warnings = Vec::new();
            let Some(scanned) = crate::assets::scanner::scan_pack(&pack, &mut warnings) else {
                panic!("{}: {warnings:?}", pack.display());
            };
            for (manifest, _) in scanned.assets {
                let Some(building) = &manifest.building else {
                    continue;
                };
                if building.placement_mode != PlacementMode::Explicit {
                    continue;
                }
                explicit += 1;
                let processor = (building.economy_profile.as_deref())
                    .and_then(|id| catalog.profile_for_id(id))
                    .is_some_and(|p| p.kind == EconomyProfileRuntimeKind::Processor);
                assert_eq!(
                    processor, building.private_business,
                    "{}: {}",
                    scanned.pack.pack_id, manifest.asset_id
                );
            }
        }
    }
    assert!(explicit >= 5, "{explicit} explicit assets read");
}
