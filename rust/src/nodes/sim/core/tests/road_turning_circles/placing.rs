// SPDX-License-Identifier: GPL-3.0-or-later

//! The turning circle edit (`ROAD-149`, round CD3a): the hover's verdict is the commit's on every
//! case tried; a circle's road grows by its mouth with its houses, lots and doors in place, at
//! either end; one undo record gives everything back; the bulldozer takes the disc and leaves the
//! road; every edit after which the node may not hold the circle clears it, undo brings it back,
//! and each result saves and loads; and a new rim is unzoned, its lots stay empty when zoned.

use super::*;
use crate::nodes::sim::core::road_commit::RoadCommitRequest;
use crate::nodes::sim::core::scenario::save_cases::save_and_load;
use crate::nodes::sim::core::tests::road_crosswalks::{arm_towards, products};
use crate::nodes::sim::core::tests::road_over_zoning::preview::tool_context;
use crate::nodes::sim::core::tests::road_over_zoning::{
    assert_references_consistent_on_parcels, parcel_land_state, street_with_parcel_houses,
};
use crate::nodes::sim::core::tests::road_roundabouts::graph_state;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::network::graph::{MedianStyle, RoadMedian};
use crate::simulation::network::pockets::PocketRequest;
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::network::roadbed::{EdgeEnd, sole_edge};
use crate::simulation::network::roundabouts::{RoundaboutRequest, RoundaboutSite};
use crate::simulation::network::turning_circles::{
    circle_lines, outer_radius_m, validate_turning_circle,
};
use crate::simulation::parcels::book::FreeBlock;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::geom::twice_area;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::types::{Block, EdgeKind};
use crate::simulation::water::WaterSystem;

// The state a refused edit and an undone one leave as it was: the graph, the pieces with their
// lanes, the land with its buildings and the money.
fn state(core: &mut SimCore) -> (String, String, Vec<String>, u64) {
    let land = parcel_land_state(core);
    (graph_state(core), products(core), land, core.treasury.balance.to_bits())
}

fn same_state(core: &mut SimCore, before: &(String, String, Vec<String>, u64), what: &str) {
    let now = state(core);
    assert!(now.0 == before.0, "{what}: the graph\n{}\n{}", now.0, before.0);
    if now.1 != before.1 {
        let mut lines = now.1.lines().zip(before.1.lines()).enumerate();
        let (at, (now, was)) = lines.find(|(_, (now, was))| now != was).unwrap_or_default();
        let from = now.bytes().zip(was.bytes()).take_while(|(a, b)| a == b).count().max(60) - 60;
        let cut = |text: &str| text.chars().skip(from).take(300).collect::<String>();
        panic!("{what}: the pieces and lanes, line {at}:\n{}\n{}", cut(now), cut(was));
    }
    assert_eq!(now.2, before.2, "{what}: the land");
    assert_eq!(f64::from_bits(now.3), f64::from_bits(before.3), "{what}: the money");
}

// Places a circle: `""`, or the refusal's reason. The live preview, the road tool's hover and the
// commit give one verdict; the previews and a refusal change nothing; an accepted one costs what
// the verdict says on one undo record.
fn place(core: &mut SimCore, node: u32, diameter_m: f32) -> String {
    let before = state(core);
    let live = core.preview_turning_circle_internal(node, diameter_m);
    let mut context = tool_context(core);
    let hover = (context.road_edit_site().try_turning_circle(node, diameter_m))
        .map(|tried| tried.verdict());
    same_state(core, &before, "a preview changes nothing");
    let undo_records = core.undo_stack.len();
    let applied = core.place_roundabout_internal(RoundaboutRequest {
        site: RoundaboutSite::End(node),
        diameter_m,
    });
    match (live, hover) {
        (Ok(live), Ok(hover)) => {
            assert!(applied, "the preview accepted it: {:?}", core.last_road_rejection);
            assert_eq!((live.cost, &live.rim, &live.walk), (hover.cost, &hover.rim, &hover.walk));
            assert_eq!(live.take.buildings.len(), hover.take.buildings.len());
            assert_eq!(live.rim.first(), live.rim.last(), "a closed outline");
            let built = circle_lines(&core.region_graph, node);
            assert_eq!([live.rim, live.walk], built, "the preview's outline is the built one's");
            assert_eq!(core.undo_stack.len(), undo_records + 1, "one undo record");
            assert!(live.cost > 0.0);
            let charged = f64::from_bits(before.3) - core.treasury.balance;
            let cost = if core.benchmark_mode { 0.0 } else { live.cost };
            assert!((charged - cost).abs() < 1.0e-6, "charged {charged} of {cost}");
            String::new()
        }
        (Err(live), Err(hover)) => {
            assert!(!applied, "the preview refused it: {}", live.reason);
            let committed = core.last_road_rejection.clone().expect("a reason");
            assert_eq!((&live.reason, &live.reason), (&hover.reason, &committed.reason));
            assert_eq!(live.detail, committed.detail);
            same_state(core, &before, &live.reason);
            live.reason
        }
        (live, hover) => panic!("two verdicts: {live:?} and {hover:?}"),
    }
}

// Publishes the last edit as the game does after each: the parcel book's job first, whose late
// end nothing in the pool may wait for.
fn publish(core: &mut SimCore) {
    core.adopt_book_and_seal_take();
    core.finalize_network_render_products();
}

// Every circle stands where it may, and the city saves and loads as it is.
fn sound(core: &mut SimCore, what: &str) {
    for node in 0..core.region_graph.node_count() as u32 {
        if let Some(radius_m) = circle_of(core, node) {
            assert_eq!(validate_turning_circle(&core.region_graph, node, radius_m), Ok(()), "{what}");
        }
    }
    products(core);
    publish(core);
    let path = temp_save_path("turning_circle_placing");
    let mut loaded = save_and_load(core, &path);
    let _ = std::fs::remove_file(&path);
    // Pieces and clips of the load are the live ones; the walks and turns with them.
    loaded.precompute_road_mesh_data();
    assert!(loaded.transit_network.roadbed.failed_nodes().is_empty(), "{what}: after a load");
}

// The circle of a live node: a merged or retired one is a hole whose record nothing reads.
fn circle_of(core: &SimCore, node: u32) -> Option<f32> {
    let graph = &core.region_graph;
    let live = graph.get_valid_node(node) == node && !graph.is_retired_node(node);
    graph.node(node).turning_circle.filter(|_| live)
}

// The street with houses, its lanes and doors as the game has them.
fn houses_on_a_street() -> (SimCore, Vec<usize>) {
    let (mut core, houses) = street_with_parcel_houses();
    core.transit_network.lane_system.rebuild(&mut core.region_graph);
    let lanes = &core.transit_network.lane_system;
    core.allocator.rebuild_entrance_cache(&core.region_graph, lanes);
    (core, houses)
}

#[test]
fn a_circle_lengthens_its_road_and_keeps_its_houses() {
    for (end_x, diameter_m) in [(150.0, 18.0), (-150.0, 18.0), (-150.0, 30.0), (150.0, 36.0)] {
        let what = format!("{diameter_m} m at x {end_x}");
        let (mut core, houses) = houses_on_a_street();
        let node = node_at(&core, (end_x, 0.0));
        let street = sole_edge(&core.region_graph, node, None).expect("the street");
        let doors = |core: &SimCore| -> Vec<_> {
            (houses.iter())
                .map(|&house| {
                    let b = &core.allocator.buildings[house];
                    let door = &core.allocator.entrances[house];
                    let at = |t| BuildingAllocator::sample_pos_on_edge(&core.region_graph, street, t);
                    assert_eq!((b.edge_idx, door.edge_idx), (street, street));
                    (at(b.frontage_t), b.clone(), door.clone())
                })
                .collect()
        };
        let before = state(&mut core);
        let old = doors(&core);
        let built = |core: &SimCore| -> Vec<_> {
            core.parcels.built().iter().map(|(id, record)| (id, record.clone())).collect()
        };
        let lots = built(&core);
        assert_eq!(place(&mut core, node, diameter_m), "", "{what}");
        let edge = core.region_graph.edge(street);
        let centre = core.region_graph.node(node).pos;
        let mouth_m = if end_x < 0.0 { edge.start_clip } else { edge.end_clip };
        // The old end is where the mouth lies: the drawn road is as long as it was.
        assert!((centre.x.abs() - 150.0 - mouth_m).abs() < 1.0e-3, "{what}: {centre} {mouth_m}");
        assert!((edge.physical_length - 300.0 - mouth_m).abs() < 1.0e-2, "{what}");
        assert_eq!(built(&core), lots, "{what}: the lots stay");
        for (now, was) in doors(&core).iter().zip(&old) {
            assert!((now.0 - was.0).length() < 1.0e-2, "{what}: a door moved {:?} {:?}", now.0, was.0);
            let kept = |b: &crate::simulation::buildings::allocator::Building| {
                (b.side, b.center_x, b.center_y, b.occupancy, b.parcel_id)
            };
            assert_eq!(kept(&now.1), kept(&was.1), "{what}");
            assert_eq!(now.2.side, was.2.side);
        }
        assert_references_consistent_on_parcels(&mut core, &what);
        sound(&mut core, &what);

        // The bulldozer takes the disc: the road keeps its new length.
        let with_circle = state(&mut core);
        let length_m = core.region_graph.edge(street).physical_length;
        let off_axis = (centre.x + 1.0, 2.0);
        let undo_records = core.undo_stack.len();
        assert_eq!(core.bulldoze_at_for_test(off_axis).as_deref(), Some("Turning circle"));
        assert_eq!(core.undo_stack.len(), undo_records + 1, "{what}: one undo record");
        assert_eq!(core.region_graph.node(node).turning_circle, None);
        assert_eq!(core.region_graph.edge(street).physical_length, length_m);
        assert_eq!(core.region_graph.edge(street).end_clip, 0.0);
        assert_eq!(built(&core), lots, "{what}: the lots stay");
        sound(&mut core, &what);
        assert!(core.undo_action_internal());
        same_state(&mut core, &with_circle, &format!("{what}, the bulldozed disc back"));
        assert!(core.undo_action_internal());
        same_state(&mut core, &before, &format!("{what}, undone"));
        assert_references_consistent_on_parcels(&mut core, &what);
    }
}

#[test]
fn a_site_at_a_road_end_takes_a_circle() {
    let mut core = test_core();
    plain(&mut core, &[(-100.0, 0.0), (100.0, 0.0)], attributes_of("builtin:road_2l"));
    plain(&mut core, &[(-100.0, 60.0), (100.0, 60.0)], gravel());
    core.precompute_road_mesh_data();
    let site = |core: &SimCore, x: f32, z: f32| {
        core.roundabout_site_at(Vector3::new(x, 0.0, z), 1)
    };
    let end = node_at(&core, (100.0, 0.0));
    let view = site(&core, 101.0, 1.0);
    assert!(matches!(view.site, RoundaboutSite::End(node) if node == end), "{:?}", view.site);
    assert_eq!((view.min_diameter_m, view.default_diameter_m, view.max_diameter_m), (18.0, 18.0, 36.0));
    assert_eq!(site(&core, 100.0, 60.0).default_diameter_m, 30.0, "a truck with a trailer turns");
    assert_eq!(place(&mut core, end, 18.0), "");
    // Anywhere on the disc names it, and it is refused a second one.
    let centre = core.region_graph.node(end).pos;
    let on_disc = site(&core, centre.x + 7.0, 4.0).site;
    assert!(matches!(on_disc, RoundaboutSite::End(node) if node == end), "{on_disc:?}");
    assert_eq!(place(&mut core, end, 20.0), "turning_circle_exists");
    let outside = site(&core, centre.x + 40.0, 0.0).site;
    assert!(matches!(outside, RoundaboutSite::Ground { .. }), "{outside:?}");
}

// Round CW: the wide mouth of 30 m and more takes 9 m more road than a 29 m circle's. Where only the
// smaller one has room, by its road's length or for what stands beyond the end, the range ends at
// 29 m, a gravel road starts there, and 30 m is refused for the room; a metre more road, or the
// other road farther off, gives the whole range again.
#[test]
fn a_site_without_room_for_the_wide_mouth_ends_below_30_m() {
    let paved = attributes_of("builtin:road_2l");
    let avenue = [(-150.0, 0.0), (150.0, 0.0)];
    // The side road's length, what crosses beyond its end, and whether 30 m fits.
    for (length_m, across_z, wide) in [
        (22.0, None, false),
        (29.9, None, false),
        (30.2, None, true),
        (100.0, Some(146.0), false),
        (100.0, Some(156.0), true),
    ] {
        for (kind, start_m) in [(paved, 18.0), (gravel(), 30.0)] {
            let what = format!("{length_m} m, {across_z:?}, starting at {start_m}");
            let mut core = test_core();
            plain(&mut core, &avenue, paved);
            plain(&mut core, &[(0.0, 0.0), (0.0, length_m)], kind);
            if let Some(z) = across_z {
                plain(&mut core, &[(-80.0, z), (80.0, z)], paved);
            }
            let node = node_at(&core, (0.0, length_m));
            // One range wherever the pointer stands on the end, whatever size is shown.
            for x in [-2.0, 0.0, 2.0] {
                let view = core.roundabout_site_at(Vector3::new(x, 0.0, length_m), 1);
                let max_m = if wide { 36.0 } else { 29.0 };
                let sizes = (view.min_diameter_m, view.default_diameter_m, view.max_diameter_m);
                assert_eq!(sizes, (18.0, f32::min(start_m, max_m), max_m), "{what}");
            }
            let verdict = if wide { "" } else { "turning_circle_no_room" };
            assert_eq!(place(&mut core, node, 30.0), verdict, "{what}");
            if !wide {
                assert_eq!(place(&mut core, node, 29.0), "", "{what}");
            }
        }
    }
}

#[test]
fn a_refused_circle_changes_nothing() {
    let paved = attributes_of("builtin:road_2l");
    let with = |points: &[(f32, f32)]| {
        let mut core = test_core();
        core.benchmark_mode = false;
        core.treasury.balance = 1.0e9;
        plain(&mut core, points, paved);
        core
    };
    let street = [(-100.0, 0.0), (100.0, 0.0)];
    let at = |core: &SimCore, x: f32| node_at(core, (x, 0.0));

    let mut core = with(&street);
    let end = at(&core, 100.0);
    assert_eq!(place(&mut core, end, 17.0), "turning_circle_size");
    assert_eq!(place(&mut core, end, 37.0), "turning_circle_size");
    let last = core.region_graph.node_count() as u32;
    assert!(!core.place_turning_circle_internal(last, 18.0));
    // Another road 30 m on: an 18 m circle with its walk reaches 27 m from the old end.
    plain(&mut core, &[(124.0, -80.0), (124.0, 80.0)], paved);
    assert_eq!(place(&mut core, end, 18.0), "turning_circle_no_room");
    let junction = with(&street);
    let mut core = junction;
    plain(&mut core, &[(0.0, 0.0), (0.0, 80.0)], paved);
    let middle = at(&core, 0.0);
    assert_eq!(place(&mut core, middle, 18.0), "turning_circle_needs_road_end");
    // The nearest road's sidewalk is under the disc: an avenue beside the end.
    let mut core = with(&street);
    plain(&mut core, &[(40.0, 22.0), (190.0, 22.0)], paved);
    let end = at(&core, 100.0);
    assert_eq!(place(&mut core, end, 36.0), "turning_circle_no_room");
    assert_eq!(place(&mut core, end, 18.0), "", "a smaller one stands beside it");
    // Two circles a disc apart: the second meets the first.
    let mut core = with(&street);
    plain(&mut core, &[(142.0, 0.0), (250.0, 0.0)], paved);
    let ends = [at(&core, 100.0), at(&core, 142.0)];
    assert_eq!(place(&mut core, ends[0], 18.0), "");
    assert_eq!(place(&mut core, ends[1], 18.0), "turning_circle_no_room");

    // One way, a bridge and a wide road.
    let mut core = with(&street);
    let end = at(&core, 100.0);
    let none = RoadParking::NONE;
    assert!(core.set_edge_cross_section_internal(0, 1, 0, None, none, paved));
    assert_eq!(place(&mut core, end, 18.0), "turning_circle_one_way");
    let wide = Some(RoadMedian { style: MedianStyle::KerbedGrass, width_m: 5.0 });
    assert!(core.set_edge_cross_section_internal(0, 4, 4, wide, none, paved));
    assert_eq!(place(&mut core, end, 36.0), "turning_circle_road_too_wide");
    let mut core = with(&street);
    assert!(core.set_edge_class_internal(0, 1));
    let end = at(&core, 100.0);
    assert_eq!(place(&mut core, end, 18.0), "turning_circle_needs_ground");
    let mut core = test_core();
    let walkway = street.map(|(x, z)| Vector3::new(x, 0.0, z)).to_vec();
    assert!(core.add_road_internal(walkway, 0, 0).committed);
    let end = at(&core, 100.0);
    assert_eq!(place(&mut core, end, 18.0), "turning_circle_footpath");

    // A field under the disc.
    let mut core = with(&street);
    let field = [[108.0, 2.0], [116.0, 2.0], [116.0, 8.0], [108.0, 8.0]].map(Vector2::from_array);
    core.allocator.field_clearance_mut().set(0, &field);
    let end = at(&core, 100.0);
    assert_eq!(place(&mut core, end, 18.0), "field_overlap");

    // The map's edge, a slope over 6 % and water.
    let mut core = test_core();
    let edge_x = core.heightmap.half_world_extents().0;
    plain(&mut core, &[(edge_x - 150.0, 0.0), (edge_x - 20.0, 0.0)], paved);
    let end = at(&core, edge_x - 20.0);
    assert_eq!(place(&mut core, end, 18.0), "turning_circle_off_map");
    let mut core = test_core();
    plane(&mut core, Vector2::new(0.065, 0.0));
    plain(&mut core, &street, paved);
    let end = at(&core, 100.0);
    assert_eq!(place(&mut core, end, 18.0), "turning_circle_too_steep");
    let mut core = test_core();
    core.heightmap = TerrainSystem::with_chunking(257, 257, 1.0, 129, 0.0);
    let mut water = WaterSystem::with_chunking(257, 257, 1.0, 129);
    let mut depth = vec![0.0; 257 * 257];
    for z in 100..=156 {
        depth[z * 257 + 204..z * 257 + 220].fill(2.0);
    }
    water.replace_baseline_depth_from_dense(&depth).unwrap();
    core.watermap = water;
    plain(&mut core, &[(-60.0, 0.0), (60.0, 0.0)], paved);
    let end = at(&core, 60.0);
    assert_eq!(place(&mut core, end, 18.0), "water_requires_bridge");
}

// A road's end behind the houses: the disc reaches the lots of some, which go with their families
// as under a stroke, and undo brings them back.
#[test]
fn a_circle_takes_the_houses_under_it() {
    let (mut core, houses) = houses_on_a_street();
    plain(&mut core, &[(0.0, -200.0), (0.0, -62.0)], attributes_of("builtin:road_2l"));
    let end = node_at(&core, (0.0, -62.0));
    let before = state(&mut core);
    // A lot whose rear corners lie nearest the road end's own corners loads (`open_land_at`).
    sound(&mut core, "before");
    let verdict = core.preview_turning_circle_internal(end, 36.0).expect("accepted");
    let taken = verdict.take.buildings.len();
    assert!(taken > 0 && taken < houses.len(), "{taken} of {}", houses.len());
    assert_eq!(verdict.take.built.len(), taken);
    let standing = core.allocator.buildings.len();
    assert_eq!(place(&mut core, end, 36.0), "");
    assert_eq!(core.allocator.buildings.len(), standing - taken);
    for id in verdict.take.built {
        assert!(core.parcels.built().get(id).is_none(), "the lot goes with its house");
    }
    assert_references_consistent_on_parcels(&mut core, "houses taken");
    sound(&mut core, "houses taken");
    assert!(core.undo_action_internal());
    same_state(&mut core, &before, "undone");
    assert_references_consistent_on_parcels(&mut core, "houses back");
}

// What an edit does to the circle.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fate {
    Kept,
    Cleared,
    // The edit is refused and changes nothing.
    Refused,
}

// A street from x -150 to 150 and a side road from its middle to z 100, whose end holds a circle of
// `diameter_m` the tool placed. The circle's node and the side road.
fn side_road_circle(diameter_m: f32) -> (SimCore, u32, usize) {
    let mut core = test_core();
    core.benchmark_mode = false;
    core.treasury.balance = 1.0e9;
    let paved = attributes_of("builtin:road_2l");
    plain(&mut core, &[(-150.0, 0.0), (150.0, 0.0)], paved);
    plain(&mut core, &[(0.0, 0.0), (0.0, 100.0)], paved);
    let node = node_at(&core, (0.0, 100.0));
    assert_eq!(place(&mut core, node, diameter_m), "");
    let side = sole_edge(&core.region_graph, node, None).expect("the side road");
    (core, node, side)
}

type Edit = fn(&mut SimCore, u32, usize) -> bool;

// A paved stroke with the circle's middle at `(0, 0)`, whose hover gives the commit's verdict; the
// one refusal met here is a covered disc's.
fn stroke(core: &mut SimCore, node: u32, points: &[(f32, f32)], lanes: i32) -> bool {
    let centre = core.region_graph.node(node).pos;
    let points: Vec<_> = (points.iter())
        .map(|&(x, z)| Vector3::new(centre.x + x, 0.0, centre.z + z))
        .collect();
    let mut context = tool_context(core);
    let request = RoadPreviewRequest {
        surface_generation: context.view.surface_generation,
        points: points.clone(),
        fwd_lanes: lanes,
        bkw_lanes: lanes,
        snap_to_existing_roads: true,
        profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
        median: None,
        parking: RoadParking::NONE,
        attributes: RoadAttributes::DEFAULT,
    };
    let hover = context.preview_road(request).validation;
    let outcome = core.commit_road(
        RoadCommitRequest {
            points,
            fwd_lanes: lanes,
            bkw_lanes: lanes,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: RoadParking::NONE,
            attributes: RoadAttributes::DEFAULT,
            preview: None,
        },
        std::time::Instant::now(),
        Default::default(),
    );
    assert_eq!(outcome.committed, hover.is_valid, "the hover is the commit");
    if !outcome.committed {
        assert_eq!(outcome.rejection_reason, "roads_overlap");
        assert_eq!(hover.invalid_reason, "roads_overlap");
    }
    outcome.committed
}

fn section(core: &mut SimCore, edge: usize, (fwd, bkw): (u8, u8), median: Option<RoadMedian>) -> bool {
    let attributes = RoadAttributes::of_edge(core.region_graph.edge(edge));
    core.set_edge_cross_section_internal(edge as i32, fwd, bkw, median, RoadParking::NONE, attributes)
}

fn far_node(core: &SimCore) -> u32 {
    node_at(core, (0.0, 0.0))
}

const LIFE: [(&str, f32, Fate, Edit); 28] = [
    ("the road drawn on", 18.0, Fate::Cleared, |core, node, _| {
        stroke(core, node, &[(0.0, 0.0), (0.0, 80.0)], 1)
    }),
    ("the road drawn on in a turn", 18.0, Fate::Cleared, |core, node, _| {
        stroke(core, node, &[(0.0, 0.0), (80.0, 0.0)], 1)
    }),
    ("a stroke ending on the disc's side", 18.0, Fate::Cleared, |core, node, _| {
        stroke(core, node, &[(-80.0, 0.0), (-5.0, 0.0)], 1)
    }),
    ("a stroke ending on the disc from beyond", 30.0, Fate::Cleared, |core, node, _| {
        stroke(core, node, &[(60.0, 60.0), (6.0, 6.0)], 1)
    }),
    ("a stroke ending on the rim", 30.0, Fate::Cleared, |core, node, _| {
        stroke(core, node, &[(80.0, 0.0), (14.5, 0.0)], 1)
    }),
    ("a stroke onto the stem inside the mouth", 30.0, Fate::Cleared, |core, node, _| {
        stroke(core, node, &[(-80.0, -10.0), (0.0, -10.0)], 1)
    }),
    // Past the 9 m within which the road's end grows on to a stroke and the circle goes.
    ("a stroke through the disc", 30.0, Fate::Refused, |core, node, _| {
        stroke(core, node, &[(-80.0, 9.5), (80.0, 9.5)], 1)
    }),
    ("a stroke through the disc's middle", 18.0, Fate::Cleared, |core, node, _| {
        stroke(core, node, &[(-80.0, 0.0), (80.0, 0.0)], 1)
    }),
    ("a stroke over the walk beyond the rim", 30.0, Fate::Refused, |core, node, _| {
        stroke(core, node, &[(-80.0, 19.0), (80.0, 19.0)], 1)
    }),
    ("a stroke clear of the disc", 30.0, Fate::Kept, |core, node, _| {
        stroke(core, node, &[(-80.0, 40.0), (80.0, 40.0)], 1)
    }),
    ("a stroke across the stem", 18.0, Fate::Kept, |core, node, _| {
        stroke(core, node, &[(-80.0, -60.0), (80.0, -60.0)], 1)
    }),
    ("a stroke onto the stem", 18.0, Fate::Kept, |core, node, _| {
        stroke(core, node, &[(-80.0, -60.0), (0.0, -60.0)], 1)
    }),
    ("a walkway to the middle", 18.0, Fate::Cleared, |core, node, _| {
        stroke(core, node, &[(-80.0, 0.0), (0.0, 0.0)], 0)
    }),
    // A walkway joins what it is drawn onto, a node or a road's line; it has no lead-in.
    ("a walkway ending on the disc short of it", 18.0, Fate::Refused, |core, node, _| {
        stroke(core, node, &[(-80.0, 0.0), (-5.0, 0.0)], 0)
    }),
    ("one way out", 18.0, Fate::Cleared, |core, _, side| section(core, side, (1, 0), None)),
    ("one way in", 18.0, Fate::Cleared, |core, _, side| section(core, side, (0, 1), None)),
    ("widened past the size", 18.0, Fate::Cleared, |core, _, side| {
        section(core, side, (2, 2), None)
    }),
    ("widened within the size", 30.0, Fate::Kept, |core, _, side| {
        section(core, side, (2, 2), None)
    }),
    ("without sidewalks", 18.0, Fate::Kept, |core, _, side| {
        let attributes = gravel();
        core.set_edge_cross_section_internal(side as i32, 1, 1, None, RoadParking::NONE, attributes)
    }),
    ("a bridge", 18.0, Fate::Cleared, |core, _, side| core.set_edge_class_internal(side as i32, 1)),
    ("a border connection", 18.0, Fate::Cleared, |core, node, _| {
        core.set_border_connection_internal(node as i32);
        true
    }),
    ("a zebra on the stem", 18.0, Fate::Kept, |core, _, _| {
        core.edit_zebra(Vector3::new(0.0, 0.0, 60.0)).is_ok()
    }),
    ("a turn pocket at the far end", 18.0, Fate::Kept, |core, _, side| {
        let at_start = core.region_graph.edge(side).start_node == far_node(core);
        core.set_road_pocket_internal(PocketRequest {
            edge: side,
            end: if at_start { EdgeEnd::Start } else { EdgeEnd::End },
            left: false,
            right: true,
            body_m: 40.0,
        })
    }),
    ("a ring at the far end", 18.0, Fate::Kept, |core, _, _| {
        let site = RoundaboutSite::Junction(far_node(core));
        core.place_roundabout_internal(RoundaboutRequest { site, diameter_m: 36.0 })
    }),
    ("the road bulldozed", 18.0, Fate::Cleared, |core, _, side| {
        core.bulldoze_road_edge_for_test(side)
    }),
    ("a street arm bulldozed", 18.0, Fate::Kept, |core, _, _| {
        let west = arm_towards(core, far_node(core), Vector3::new(-150.0, 0.0, 0.0));
        core.bulldoze_road_edge_for_test(west)
    }),
    ("the disc bulldozed", 18.0, Fate::Cleared, |core, node, _| {
        let at = core.region_graph.node(node).pos;
        core.bulldoze_at_for_test((at.x + 5.0, at.z + 5.0)).as_deref() == Some("Turning circle")
    }),
    ("a second circle", 18.0, Fate::Kept, |core, _, _| {
        let west = node_at(core, (-150.0, 0.0));
        place(core, west, 24.0).is_empty()
    }),
];

// Every edit that touches a circle's road or its disc: the circle goes or stays as `LIFE` says,
// the city saves and loads after it, and its one undo brings back the city with the circle.
#[test]
fn an_edit_that_ends_a_circle_clears_it_and_undo_brings_it_back() {
    let mut wrong = Vec::new();
    for (what, diameter_m, fate, edit) in LIFE {
        let (mut core, node, side) = side_road_circle(diameter_m);
        let before = state(&mut core);
        let undo_records = core.undo_stack.len();
        let applied = edit(&mut core, node, side);
        let got = match (applied, circle_of(&core, node).is_some()) {
            (false, _) => Fate::Refused,
            (true, true) => Fate::Kept,
            (true, false) => Fate::Cleared,
        };
        if got != fate {
            wrong.push(format!("{what}: {got:?}, not {fate:?} ({:?})", core.last_road_rejection));
        }
        if applied {
            assert_eq!(core.undo_stack.len(), undo_records + 1, "{what}: one undo record");
            sound(&mut core, what);
            assert_references_consistent_on_parcels(&mut core, what);
            assert!(core.undo_action_internal(), "{what}");
        }
        same_state(&mut core, &before, what);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

// A closed block with a side street into it, and the side street's end.
fn block_with_a_side_street() -> (SimCore, u32) {
    let mut core = test_core();
    core.benchmark_mode = false;
    core.treasury.balance = 1.0e9;
    let paved = attributes_of("builtin:road_2l");
    for points in [
        [(-120.0, 0.0), (120.0, 0.0)],
        [(120.0, 0.0), (120.0, 200.0)],
        [(120.0, 200.0), (-120.0, 200.0)],
        [(-120.0, 200.0), (-120.0, 0.0)],
        [(0.0, 0.0), (0.0, 80.0)],
    ] {
        plain(&mut core, &points, paved);
    }
    let node = node_at(&core, (0.0, 80.0));
    (core, node)
}

// The rim zoned as well as the street: wedge lots stand on it, and growth fills the block's other
// lots and leaves each of them free (no house for them yet).
#[test]
fn growth_leaves_the_lots_on_a_rim_empty() {
    use crate::nodes::sim::core::street_scene::grow_full;
    use crate::nodes::sim::core::tests::road_pockets::buildings::register_houses;
    use crate::simulation::parcels::types::ParcelKind;
    for (diameter_m, lots) in [(18.0, 3), (30.0, 4)] {
        let (mut core, node) = block_with_a_side_street();
        register_houses(&mut core);
        assert_eq!(place(&mut core, node, diameter_m), "");
        publish(&mut core);
        let zoned = core.zone_block_at([30_000, 40_000], LineValue::Land(LandUse::ResidentialLow));
        assert!(matches!(zoned, Some(Ok(lines)) if lines > 0), "{zoned:?}");
        publish(&mut core);
        let on_rim = |core: &SimCore| -> Vec<_> {
            let parcels = core.parcels.painted_blocks().flat_map(|(_, held)| held.free_parcels());
            let rim = parcels.filter(|parcel| parcel.kind == ParcelKind::Rim);
            rim.map(|parcel| parcel.polygon.clone()).collect()
        };
        let before = on_rim(&core);
        assert_eq!(before.len(), lots, "{diameter_m} m");
        let (placed, _) = grow_full(&mut core);
        assert!(placed >= 10, "{placed} buildings");
        publish(&mut core);
        assert_eq!(on_rim(&core), before, "{diameter_m} m: a building took a rim's lot");
        assert_references_consistent_on_parcels(&mut core, "the grown block");
    }
}

// A side street with a circle placed on zoned land: the block's edge round the disc is a street
// side of its own between two curb returns, unzoned until the player zones it, so no lot stands
// on it, and none is grown past the plain end's largest.
#[test]
fn a_new_circles_rim_is_unzoned_curb() {
    let (mut core, node) = block_with_a_side_street();
    let largest_m2 = |core: &mut SimCore| -> f64 {
        publish(core);
        let parcels = core.parcels.painted_blocks().flat_map(|(_, held)| held.free_parcels());
        parcels.map(|parcel| twice_area(&parcel.polygon) as f64 / 2.0e6).fold(0.0, f64::max)
    };
    // The kinds of the block's edges with a corner within `reach_m` of `at`.
    let kinds = |core: &SimCore, at: Vector3, reach_m: f32| -> Vec<EdgeKind> {
        let mm = |m: f32| (f64::from(m) * 1000.0).round() as i64;
        let (_, block) = core.parcels.block_at([30_000, 40_000]).expect("the closed block");
        let outline = &block.input.outline;
        (0..outline.len())
            .filter(|&edge| {
                [edge, (edge + 1) % outline.len()].iter().all(|&i| {
                    let [x, z] = [0, 1].map(|axis| outline[i][axis] + block.origin[axis]);
                    ((x - mm(at.x)) as f64).hypot((z - mm(at.z)) as f64) <= f64::from(reach_m) * 1000.0
                })
            })
            .map(|edge| block.input.edge_kind[edge])
            .collect()
    };
    let zoned = core.zone_block_at([30_000, 40_000], LineValue::Land(LandUse::ResidentialLow));
    assert!(matches!(zoned, Some(Ok(lines)) if lines > 0), "{zoned:?}");
    let plain_end_m2 = largest_m2(&mut core);
    assert!(kinds(&core, core.region_graph.node(node).pos, 6.0).contains(&EdgeKind::Street));
    for diameter_m in [18.0, 30.0] {
        assert_eq!(place(&mut core, node, diameter_m), "");
        let largest = largest_m2(&mut core);
        assert!(largest > 0.0 && largest <= plain_end_m2, "{largest} m2 beside {plain_end_m2} m2");
        let side = sole_edge(&core.region_graph, node, None).expect("the side street");
        let outer_m = outer_radius_m(core.region_graph.edge(side), 0.5 * diameter_m);
        let rim = kinds(&core, core.region_graph.node(node).pos, outer_m + 0.05);
        assert!(rim.len() > 20, "{} edges round the disc", rim.len());
        // the rim's street edges between the two fillets' returns, no land among them
        assert!(rim.iter().filter(|&&kind| kind == EdgeKind::Street).count() > 20, "{rim:?}");
        assert!(rim.iter().all(|&kind| kind != EdgeKind::Land), "{rim:?}");
        let (_, block) = core.parcels.block_at([30_000, 40_000]).expect("the closed block");
        let normal = Block::new(&block.input).expect("a normal form");
        let on_rim: Vec<_> = (0..normal.outline().len())
            .filter(|&edge| normal.on_rim(edge))
            .map(|edge| normal.edge(edge).0)
            .collect();
        assert!(on_rim.len() > 20, "{} edges of the rim's side", on_rim.len());
        for (_, held) in core.parcels.painted_blocks() {
            for parcel in held.free_parcels() {
                assert!(!on_rim.contains(&parcel.anchor), "a lot stands on the rim");
            }
        }
        assert_references_consistent_on_parcels(&mut core, "the rim");
        sound(&mut core, "the rim");
        assert!(core.undo_action_internal());
        publish(&mut core);
    }
}

// A block with a side street into it and a block beside it, their outer curb, and two streets
// standing alone, all zoned for houses: a circle placed, resized, bulldozed and each undone changes
// the zoned lots of its own street's block only. Test builds hold every step's store and lots
// to those from nothing (`ParcelBook::after_update`); this holds the rest to be left alone.
#[test]
fn a_circle_remakes_the_lots_of_its_own_streets_block_only() {
    let mut core = test_core();
    core.benchmark_mode = false;
    core.treasury.balance = 1.0e9;
    let paved = attributes_of("builtin:road_2l");
    for points in [
        [(-120.0, 0.0), (0.0, 0.0)],
        [(0.0, 0.0), (120.0, 0.0)],
        [(120.0, 0.0), (120.0, 260.0)],
        [(120.0, 260.0), (-120.0, 260.0)],
        [(-120.0, 260.0), (-120.0, 0.0)],
        [(120.0, 0.0), (220.0, 0.0)],
        [(220.0, 0.0), (220.0, 260.0)],
        [(220.0, 260.0), (120.0, 260.0)],
        [(0.0, 0.0), (0.0, 80.0)],
        [(-100.0, -360.0), (60.0, -360.0)],
        [(-100.0, -160.0), (60.0, -160.0)],
    ] {
        plain(&mut core, &points, paved);
    }
    publish(&mut core);
    for at in [
        [-60_000, 40_000],
        [170_000, 80_000],
        [-60_000, -15_000],
        [0, -175_000],
        [0, -375_000],
        [0, -345_000],
    ] {
        let zoned = core.zone_block_at(at, LineValue::Land(LandUse::ResidentialLow));
        assert!(matches!(zoned, Some(Ok(lines)) if lines > 0), "{at:?}: {zoned:?}");
    }
    publish(&mut core);
    type Entries = std::collections::BTreeMap<u64, (FreeBlock, u64)>;
    let entries = |core: &SimCore| -> Entries {
        (core.parcels.painted_blocks_stamped())
            .map(|(key, entry, stamp)| (key, (entry.clone(), stamp)))
            .collect()
    };
    // the circle at the end of the side street in the block, then at one of a street alone
    let in_the_block = vec![[-20_000, 60_000]];
    let alone = vec![[0, -375_000], [0, -345_000]];
    for (end, on_land) in [((0.0, 80.0), in_the_block), ((60.0, -360.0), alone)] {
        let node = node_at(&core, end);
        let own = |core: &SimCore| -> Vec<u64> {
            let at = |&at: &[i64; 2]| core.parcels.block_at(at).expect("the street's block").0;
            on_land.iter().map(at).collect()
        };
        let first = entries(&core);
        assert!(first.len() >= 5, "{} zoned blocks", first.len());
        let mut before = entries(&core);
        let mut undone = Vec::new();
        // Another size is the last one undone and the circle placed again (a second one on it is
        // `turning_circle_exists`), so that every size stands at the zoned road's own end.
        for step in ["18", "undone", "24", "undone", "32", "bulldozed", "undone", "undone"] {
            let was_own = own(&core);
            match step {
                "bulldozed" => {
                    let at = core.region_graph.node(node).pos;
                    let hit = core.bulldoze_at_for_test((at.x + 5.0, at.z + 5.0));
                    assert_eq!(hit.as_deref(), Some("Turning circle"));
                }
                "undone" => assert!(core.undo_action_internal()),
                size => assert_eq!(place(&mut core, node, size.parse().expect("metres")), ""),
            }
            publish(&mut core);
            let now = entries(&core);
            let own = own(&core);
            let others = |entries: &Entries, own: &[u64]| -> Entries {
                entries.iter().filter(|e| !own.contains(e.0)).map(|(k, e)| (*k, e.clone())).collect()
            };
            assert!(others(&now, &own) == others(&before, &was_own), "{step} at {end:?}: a block beside it");
            if step == "undone" {
                let back: Entries = undone.pop().expect("a step to undo");
                for key in &own {
                    assert!(now[key].0 == back[key].0, "{step} at {end:?}: the street's own lots");
                }
            } else {
                let same = now[&own[0]].0 == before[&was_own[0]].0;
                assert!(!same || step == "bulldozed", "{step} at {end:?}: a new mouth");
                undone.push(before);
            }
            // the street's lots that the edit left as they were, for the record
            let lots = |entries: &Entries, own: &[u64]| -> Vec<Vec<[i64; 2]>> {
                (own.iter().map(|key| &entries[key].0))
                    .flat_map(|entry| {
                        let o = entry.origin;
                        let world = move |p: &[i64; 2]| [p[0] + o[0], p[1] + o[1]];
                        (entry.free_parcels().iter())
                            .map(move |lot| lot.polygon.iter().map(world).collect())
                    })
                    .collect()
            };
            if let Some(last) = undone.last().filter(|_| step != "undone") {
                let (old, new) = (lots(last, &was_own), lots(&now, &own));
                let same = new.iter().filter(|lot| old.contains(lot)).count();
                eprintln!("CL1B_LOTS {end:?} {step}: {} lots, {same} of {} kept", new.len(), old.len());
            }
            before = now;
        }
        assert!(undone.is_empty());
    }
}
