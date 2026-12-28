// SPDX-License-Identifier: GPL-3.0-or-later

//! The gravel roads offered with a forest area too far from a road (`ECON-82` round F5): what is
//! offered is what is built, all of it or nothing, and each refusal is the road tool's.

use super::forest_areas_fixtures::{grow_forest, landing_fixture, lay_road, rectangle};
use super::road_over_zoning_fixtures::{parcel_land_state, street_with_parcel_houses};
use super::*;
use crate::nodes::sim::core::forest_roads::ForestRoadOffer;
use crate::nodes::sim::core::road_batch::JudgedStroke;
use crate::simulation::agriculture::{ForestGround, PolygonFootprint};
use crate::simulation::network::road_types::cost::UPKEEP_PER_M_DAY;
use crate::simulation::water::WaterSystem;
use godot::prelude::Vector2;

// The landing's fixture with the money and the undo records of a game.
fn game() -> (SimCore, usize, usize, f32) {
    let (mut core, farm, landing, back) = landing_fixture();
    core.benchmark_mode = false;
    core.treasury.balance = 1.0e6;
    core.finalize_network_render_products();
    (core, farm, landing, back)
}

fn out_of_reach(core: &SimCore, area: &[Vector2]) -> f32 {
    let ground = ForestGround {
        vegetation: &core.vegetation,
        water: &core.watermap,
        graph: &core.region_graph,
        laid: Some(&[]),
    };
    ground.hectares_out_of_reach(&PolygonFootprint::new(area))
}

// The metres of gravel road on the map, and their upkeep a day.
fn gravel(core: &SimCore) -> (f64, f64) {
    (core.region_graph.edges().iter())
        .filter(|edge| !edge.deleted && edge.gravel)
        .fold((0.0, 0.0), |(length_m, upkeep), edge| {
            let edge_m = f64::from(edge.physical_length);
            (length_m + edge_m, upkeep + edge_m * edge.cost_weight() * UPKEEP_PER_M_DAY)
        })
}

fn sum(offer: &ForestRoadOffer, of: fn(&JudgedStroke) -> f64) -> f64 {
    offer.roads.iter().map(of).sum()
}

// The live roads, the money, the areas and the undo records: what a refusal leaves alone.
fn state(core: &SimCore) -> (Vec<String>, f64, usize, usize) {
    let edges = (core.region_graph.edges().iter())
        .filter(|edge| !edge.deleted)
        .map(|edge| format!("{:?} {:?}", edge.geometry, edge.gravel))
        .collect();
    let areas = core.agriculture.sites().len();
    (edges, core.treasury.balance, areas, core.undo_stack.len())
}

// The offer with its only refusal, which the click then gives too, changing nothing.
fn refused(core: &mut SimCore, landing: usize, area: &[Vector2]) -> (ForestRoadOffer, String) {
    let offer = core.offer_forest_roads(landing, area).expect("an offer");
    assert!(!offer.can_build());
    let reason = (offer.roads.iter().find_map(|road| road.refusal.as_ref()))
        .map(|refusal| refusal.reason.clone())
        .unwrap();
    let before = state(core);
    let why = core
        .commit_forest_area_with_roads(landing, area.to_vec(), &offer)
        .err()
        .expect("a refused road refuses the area");
    assert_eq!(why, offer.text());
    assert_eq!(state(core), before);
    (offer, reason)
}

// One road and several from the landing's own street, the only one: what the offer says is what
// the click builds, and an undo takes the roads back in one step and leaves the area.
#[test]
fn the_roads_offered_are_the_roads_built() {
    // The fixture's street is one segment, whose last tenth at each end cuts at the end's node
    // (`split_edge`): the areas keep to the 800 m between. A drawn road's segments are 6 m long.
    for (west, width, depth, roads) in [(-380.0, 400.0, 700.0, 1..=1), (-390.0, 780.0, 900.0, 2..=8)] {
        let (mut core, _, landing, back) = game();
        let area = rectangle(west, back, width, depth);
        let refusal = core.commit_field_polygon_internal(landing, area.clone()).unwrap_err();
        assert!(refusal.contains("more than 400 m from a road"), "{refusal}");
        let before = state(&core);
        let offer = core.offer_forest_roads(landing, &area).expect("an offer");
        assert_eq!(state(&core), before, "an offer changes nothing");
        let again = core.offer_forest_roads(landing, &area).unwrap();
        assert_eq!(again.roads, offer.roads);
        assert!(roads.contains(&offer.roads.len()), "{} roads", offer.roads.len());
        assert!(offer.can_build(), "{}", offer.text());

        core.commit_forest_area_with_roads(landing, area.clone(), &offer).unwrap();
        let (length_m, upkeep) = gravel(&core);
        eprintln!("{width} x {depth}: {}; built {length_m} m", offer.text());
        assert!((sum(&offer, |road| road.length_m) - length_m).abs() < 0.05);
        assert!((sum(&offer, |road| road.upkeep_per_day) - upkeep).abs() < 0.01);
        let paid = before.1 - core.treasury.balance;
        assert!((paid - offer.build_cost() - offer.area_cost).abs() < 1e-6, "{paid}");
        assert_eq!(out_of_reach(&core, &area), 0.0);
        let site = core.agriculture.site_for_building(landing).unwrap().clone();
        assert_eq!(site.productive_m2, offer.area.productive_m2);
        assert!(core.offer_forest_roads(landing, &area).is_none(), "it needs no road now");

        assert!(core.undo_action_internal());
        assert_eq!(gravel(&core), (0.0, 0.0), "one step takes every road back");
        assert_eq!(core.undo_stack.len(), before.3);
        assert_eq!(core.agriculture.site_for_building(landing).unwrap().area_m2, site.area_m2);
        assert!((before.1 - core.treasury.balance - offer.area_cost).abs() < 1e-6);
    }
}

// A road is straight from the nearest point of the street, so one to forest right behind the
// landing would cross the landing's own lot: refused, as any lot is.
#[test]
fn a_road_straight_behind_the_landing_is_refused_by_its_lot() {
    let (mut core, _, landing, back) = game();
    let (_, reason) = refused(&mut core, landing, &rectangle(-320.0, back, 400.0, 700.0));
    assert_eq!(reason, "plotted_building_overlap");
}

#[test]
fn an_area_in_reach_or_with_another_fault_gets_no_offer() {
    let (mut core, farm, landing, back) = game();
    let near = rectangle(-480.0, back, 960.0, 360.0);
    let far = rectangle(-480.0, back, 960.0, 700.0);
    assert!(core.offer_forest_roads(landing, &near).is_none());
    assert!(core.offer_forest_roads(farm, &far).is_none(), "a field needs no road");
    // Too little forest, and the farm's lot under it.
    assert!(core.offer_forest_roads(landing, &rectangle(-400.0, back, 200.0, 700.0)).is_none());
    assert!(core.offer_forest_roads(landing, &rectangle(-480.0, 1.0, 960.0, 700.0)).is_none());
    grow_forest(&mut core, 0.0);
    assert!(core.offer_forest_roads(landing, &far).is_none());
}

#[test]
fn a_road_over_water_a_lot_or_zoned_land_refuses_the_offer() {
    let deep = |back| rectangle(-380.0, back, 400.0, 700.0);
    let (mut core, _, landing, back) = game();
    let (west, north) = core.watermap.world_to_grid_cell_clamped(-900.0, 100.0);
    let (east, south) = core.watermap.world_to_grid_cell_clamped(900.0, 140.0);
    let width = core.watermap.width;
    let lake: Vec<_> = (north..=south)
        .flat_map(|z| (west..east).map(move |x| (z * width + x, 2.0)))
        .collect();
    core.watermap.write_baseline_depth_samples(&lake);
    let (offer, reason) = refused(&mut core, landing, &deep(back));
    assert_eq!(reason, "water_requires_bridge");
    assert!(offer.text().ends_with("Water crossing requires a bridge"), "{}", offer.text());

    // The street's side where the road would leave it: zoned, then a placed building's lot.
    let (mut core, _, landing, back) = game();
    let start = core.offer_forest_roads(landing, &deep(back)).unwrap().roads[0].points[0];
    let street = (0..core.region_graph.edge_count())
        .find(|&edge| !core.region_graph.edge(edge).deleted)
        .unwrap();
    let at = Vector2::new(start.x, 8.0);
    use crate::nodes::sim::core::street_scene::zone_side_at;
    let homes = crate::simulation::parcels::land_use::LandUse::ResidentialLow;
    let records = core.undo_stack.len();
    zone_side_at(&mut core, street, at, 60.0, homes);
    assert_eq!(refused(&mut core, landing, &deep(back)).1, "offered_road_takes_zoned_land");
    while core.undo_stack.len() > records {
        core.undo_action_internal();
    }
    core.place_industry_building_internal("test:field_test", at.x, at.y).unwrap();
    assert_eq!(refused(&mut core, landing, &deep(back)).1, "plotted_building_overlap");
}

// A home on a zoned lot, which a stroke of the player's would demolish.
#[test]
fn an_offered_road_demolishes_no_home() {
    let (mut core, houses) = street_with_parcel_houses();
    let lot = core.allocator.building_sites[houses[0]].lot_footprint_world;
    let middle = lot.iter().fold(Vector2::ZERO, |sum, &corner| sum + corner) / 4.0;
    let spur = crate::simulation::agriculture::Spur {
        from: Vector2::new(middle.x, 0.0),
        to: Vector2::new(middle.x, middle.y * 6.0),
    };
    let strokes = core.spur_requests(&[spur]);
    let before = parcel_land_state(&mut core);
    let judged = core.judge_road_batch(&strokes);
    let refusal = judged[0].refusal.as_ref().expect("the road crosses the home");
    assert_eq!(refusal.reason, "offered_road_takes_building");
    assert_eq!(parcel_land_state(&mut core), before);
}

#[test]
fn a_road_too_steep_refuses_the_offer() {
    let (mut core, _, landing, back) = game();
    let area = rectangle(-380.0, back, 400.0, 700.0);
    let at = |z| Vector2::new(-200.0, z);
    core.slope_terrain_internal(at(200.0), 300.0, at(60.0), 0.0, at(180.0), 90.0, 200.0);
    let (offer, reason) = refused(&mut core, landing, &area);
    assert_eq!(reason, "road_too_steep");
    assert!(offer.text().contains("Road too steep"), "{}", offer.text());
}

#[test]
fn too_little_money_or_a_changed_offer_builds_nothing() {
    let (mut core, _, landing, back) = game();
    let area = rectangle(-380.0, back, 400.0, 700.0);
    let offer = core.offer_forest_roads(landing, &area).unwrap();
    core.treasury.balance = offer.build_cost() + offer.area_cost - 1.0;
    let before = state(&core);
    let click = |core: &mut SimCore| {
        core.commit_forest_area_with_roads(landing, area.clone(), &offer).err().unwrap()
    };
    let why = click(&mut core);
    assert!(why.starts_with("too little money: the roads and the area cost $"), "{why}");
    assert_eq!(state(&core), before);
    core.treasury.balance = 1.0e6;
    lay_road(&mut core, (-300.0, 200.0), (-100.0, 200.0), EdgeClass::Standard);
    core.finalize_network_render_products();
    let before = state(&core);
    assert!(click(&mut core).contains("have changed"));
    assert_eq!(state(&core), before);
}

// The pure rule on 10 km of forest with one road along its northern edge: the farthest compartment
// first, the same strokes each time, and no offer once eight are not enough.
#[test]
fn the_strokes_go_to_the_farthest_forest_and_end_at_eight() {
    let world = crate::simulation::core::config::WorldConfig {
        width_m: 10_240.0,
        height_m: 10_240.0,
        ..Default::default()
    };
    let vegetation = crate::simulation::vegetation::VegetationGenerator::resolve(
        crate::simulation::vegetation::VegetationConfig { coverage: 1.0, ..Default::default() },
        &world,
    );
    let water = WaterSystem::new(16, 16);
    let mut core = test_core();
    lay_road(&mut core, (-400.0, 0.0), (400.0, 0.0), EdgeClass::Standard);
    let ground = ForestGround {
        vegetation: &vegetation,
        water: &water,
        graph: &core.region_graph,
        laid: Some(&[]),
    };
    let strokes = |width: f32, depth: f32| {
        let footprint = rectangle(-width * 0.5, 10.0, width, depth);
        let footprint = PolygonFootprint::new(&footprint);
        let strokes = ground.spurs(&footprint);
        assert_eq!(strokes, ground.spurs(&footprint));
        if let Some(strokes) = &strokes {
            let laid = ForestGround { laid: Some(strokes), ..ground };
            assert_eq!(laid.hectares_out_of_reach(&footprint), 0.0);
        }
        strokes
    };
    assert_eq!(strokes(640.0, 380.0), Some(Vec::new()));
    let one = strokes(192.0, 1_000.0).unwrap();
    assert_eq!(one.len(), 1);
    // The row at z 992 lies farthest, its western end first: 993 m away less 399 of reach.
    assert!(one[0].from.y.abs() < 0.01 && (one[0].to.y - 593.0).abs() < 40.0, "{one:?}");
    let counts: Vec<_> = (1..=7)
        .map(|km| strokes(km as f32 * 1_000.0, 2_000.0).map(|strokes| strokes.len()))
        .collect();
    eprintln!("strokes by width in km: {counts:?}");
    assert!(counts.iter().flatten().all(|&count| count <= 8));
    assert!(counts[0].is_some_and(|count| count > 1) && counts[6].is_none(), "{counts:?}");
}

// The Godot test's fixture (`godot/tests/forest_roads_tool_test.gd`): the landing's street under
// forest with nothing on it, saved to `METRUM_FOREST_ROADS_FIXTURE`; the test places a landing of
// its own pack.
#[test]
#[ignore = "writes the Godot forest road offer test's fixture"]
fn record_forest_roads_fixture() {
    let path = std::env::var("METRUM_FOREST_ROADS_FIXTURE")
        .expect("METRUM_FOREST_ROADS_FIXTURE: path of the fixture save to write");
    let mut core = test_core();
    lay_road(&mut core, (-500.0, 0.0), (500.0, 0.0), EdgeClass::Standard);
    grow_forest(&mut core, 1.0);
    core.treasury.balance = 1.0e6;
    core.save_game_settled_at(&path, None, 0).unwrap();
}
