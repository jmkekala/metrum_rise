// SPDX-License-Identifier: GPL-3.0-or-later

//! A road on the ground sits with its kerb line at the ground (`TERRAIN-77`): a car road drawn on
//! flat ground lays its carriageway one kerb step below the ground, so its sidewalk top, the pads
//! that take their height from it, their drives and the lawns meet level; a footpath stays on the
//! ground and meets the sidewalk without a step.

use super::street_follow_fixtures::hold;
use super::yards_fixtures::register_lawn_yard;
use super::*;
use crate::nodes::sim::editing::TerrainBrushMode;
use crate::nodes::simulation_node::vegetation_api::publish_yards;
use crate::nodes::sim::core::road_commit::RoadCommitRequest;
use crate::simulation::network::roadbed::CURB_STEP_HEIGHT_M;

// One 20 m lot of the 160 m street, as an edge parameter.
const LOT_T: f32 = 20.0 / (2.0 * crate::nodes::sim::core::tests::road_edit_order_fixtures::ARM_M);
// Within this of the ground counts as level: the bar of `TERRAIN-77`.
const LEVEL_M: f32 = 0.01;
// Lot samples nearer the road edge than this may sag (`TERRAIN-79`); farther ones are level.
const EDGE_BAND_M: f32 = 0.5;
// The lot sampling step, metres.
const LOT_STEP_M: f32 = 0.125;

// The street: one two-lane road through the origin `angle_deg` off the x axis (the terrain
// lattice's), drawn by the stroke path on a flat blank world, with lawn-yard houses (front
// paving to the street) on two lots each side. Returns the core, the houses and the street's
// direction.
fn street(angle_deg: f32) -> (SimCore, Vec<usize>, Vector2) {
    let dir = Vector2::from_angle(angle_deg.to_radians());
    let strokes = vec![([-dir * crate::nodes::sim::core::tests::road_edit_order_fixtures::ARM_M, dir * crate::nodes::sim::core::tests::road_edit_order_fixtures::ARM_M], 1)];
    let mut core = crate::nodes::sim::core::tests::road_edit_order_fixtures::committed_with(512.0, &strokes, &[0], |_| {});
    let asset = register_lawn_yard(&mut core);
    let houses = [1.0, -1.0]
        .into_iter()
        .flat_map(|side| [(side, 0.5 - LOT_T), (side, 0.5 + LOT_T)])
        .map(|(side, t)| place_yard_at(&mut core, 0, side, t, &asset).expect("a house"))
        .collect();
    settle(&mut core);
    (core, houses, dir)
}

fn settle(core: &mut SimCore) {
    publish_yards(core);
    core.rebuild_building_entrances_internal();
    core.prepare_site_queries();
}

// How far the street's roadbed reaches from its centreline, at its middle: the first 1 cm step
// out along the normal off every piece.
fn road_edge_m(core: &SimCore, dir: Vector2) -> f32 {
    let normal = Vector2::new(dir.y, -dir.x);
    let roadbed = &core.transit_network.roadbed;
    (0..2000)
        .map(|step| step as f32 * 0.01)
        .find(|&d| {
            [normal, -normal].iter().all(|&n| {
                let p = dir * 20.0 + n * d;
                roadbed.exposed_height_at(p.x, p.y).is_none()
            })
        })
        .expect("the street's edge")
}

// The street, its pads and its lots meet level on flat ground, as `TERRAIN-77`'s bar reads: the
// street's profile is the ground less the kerb step; its carriageway reads there and its sidewalk
// top at the ground, along the street (`seat_m`: the kerb step, or 0 on a gravel road, whose
// carriageway lies at the ground too, `ROAD-148`); each pad stands at the ground; every surface sample of
// each lot (a 0.125 m grid) lies within 1 cm of the ground from 0.5 m behind the road edge, and
// nearer the edge it is never above the edge. Returns the deepest sag in that band.
fn assert_level(core: &mut SimCore, houses: &[usize], dir: Vector2, stage: &str) -> f32 {
    assert_seated(core, houses, dir, CURB_STEP_HEIGHT_M, stage)
}

fn assert_seated(
    core: &mut SimCore,
    houses: &[usize],
    dir: Vector2,
    seat_m: f32,
    stage: &str,
) -> f32 {
    core.prepare_site_queries();
    let edge = core.region_graph.edge(0);
    for p in edge.geometry.iter().chain(&edge.physical_geometry) {
        assert!(
            (p.y + seat_m).abs() < 1e-4,
            "{stage}: the street's profile at {p:?}"
        );
    }
    let normal = Vector2::new(dir.y, -dir.x);
    let edge_m = road_edge_m(core, dir);
    let surface = |core: &SimCore, p: Vector2| core.get_world_surface_height_internal(p);
    for step in -60..=60 {
        let along = dir * step as f32;
        let carriageway = surface(core, along);
        assert!(
            (carriageway + seat_m).abs() < LEVEL_M,
            "{stage}: carriageway at {along:?} reads {carriageway}"
        );
        for n in [normal, -normal] {
            let p = along + n * (edge_m - 0.3);
            let sidewalk = surface(core, p);
            assert!(sidewalk.abs() < LEVEL_M, "{stage}: sidewalk at {p:?} reads {sidewalk}");
        }
    }
    let mut sag = 0.0_f32;
    for &house in houses {
        let site = &core.allocator.building_sites[house];
        assert!(
            site.support_height_m.abs() < LEVEL_M,
            "{stage}: house {house}'s pad stands at {}",
            site.support_height_m
        );
        let [a, b, _, d] = site.lot_footprint_world[..] else {
            panic!("a four-cornered lot");
        };
        let (u_m, v_m) = (a.distance_to(b), a.distance_to(d));
        let (nu, nv) = ((u_m / LOT_STEP_M) as usize, (v_m / LOT_STEP_M) as usize);
        core.with_graded_surface(|graded, scratch| {
            for i in 0..=nu {
                for j in 0..=nv {
                    let p = a + (b - a) * (i as f32 / nu as f32) + (d - a) * (j as f32 / nv as f32);
                    let behind_m = p.dot(normal).abs() - edge_m;
                    if behind_m < 0.0 {
                        continue;
                    }
                    let h = graded.surface_height_at(f64::from(p.x), f64::from(p.y), scratch)
                        as f32;
                    if behind_m >= EDGE_BAND_M {
                        assert!(
                            h.abs() < LEVEL_M,
                            "{stage}: house {house}'s lot at {p:?} ({behind_m} m behind the \
                             road edge) reads {h}"
                        );
                    } else {
                        assert!(
                            h < 1e-3,
                            "{stage}: house {house}'s lot at {p:?} stands above the road edge: {h}"
                        );
                        sag = sag.max(-h);
                    }
                }
            }
        });
    }
    sag
}

// Bar 1 (`TERRAIN-77`): a new street on flat ground, on the terrain lattice, meets its four
// houses' pads, drives and lawns level. Its kerb line lies at the ground, so the only departure is
// the drawn ground's sag in the last 0.5 m before the road edge (`TERRAIN-79`); here, on the
// lattice, there is none.
#[test]
fn a_new_flat_street_meets_its_yards_level() {
    let (mut core, houses, dir) = street(0.0);
    let sag = assert_level(&mut core, &houses, dir, "lattice");
    assert!(sag < LEVEL_M, "sag {sag} on the lattice");
}

// Bar 2: the same on a street 5.2 degrees off the lattice, as the found dump's street lies. The
// drawn ground's sag before the road edge was 6.2 cm here; the hidden samples beside the edge
// continue the level ground through it (`TERRAIN-79` bar 2): at most 0.5 cm.
#[test]
fn a_new_flat_street_off_the_lattice_meets_its_yards_level() {
    let (mut core, houses, dir) = street(5.2);
    let sag = assert_level(&mut core, &houses, dir, "off the lattice");
    assert!(sag <= 0.005, "sag {sag} at the road edge");
}

// `ROAD-148`: a new gravel road on flat ground lies on it, carriageway and walking room alike, and
// meets its four houses' pads, drives and lawns by the street's bars, on the lattice and off it.
#[test]
fn a_new_flat_gravel_road_meets_its_yards_level() {
    use crate::simulation::network::road_types::{BUILTIN_ROAD_TYPES, RoadType};
    let gravel = (BUILTIN_ROAD_TYPES.iter())
        .find(|ty| ty.gravel)
        .map(|ty| crate::nodes::sim::road_tool::intent::type_spec(&RoadType::from_builtin(ty)))
        .expect("the gravel road")
        .expect("usable")
        .attributes;
    for (angle_deg, most_m) in [(0.0, LEVEL_M), (5.2, 0.005)] {
        let dir = Vector2::from_angle(f32::to_radians(angle_deg));
        let ends = [-dir * crate::nodes::sim::core::tests::road_edit_order_fixtures::ARM_M, dir * crate::nodes::sim::core::tests::road_edit_order_fixtures::ARM_M];
        let mut core = crate::nodes::sim::core::tests::building_site_terrain::ramps_fixtures::road_on(|_| {}, &ends, gravel);
        assert!(core.region_graph.edge(0).gravel);
        let asset = register_lawn_yard(&mut core);
        let houses: Vec<usize> = [1.0, -1.0]
            .into_iter()
            .flat_map(|side| [(side, 0.5 - LOT_T), (side, 0.5 + LOT_T)])
            .map(|(side, t)| place_yard_at(&mut core, 0, side, t, &asset).expect("a house"))
            .collect();
        settle(&mut core);
        let sag = assert_seated(&mut core, &houses, dir, 0.0, "gravel");
        assert!(sag <= most_m, "sag {sag} at the road edge, {angle_deg} degrees");
    }
}

// Bar 3: a held Flatten with "Roads follow" pressed on a house's front walk on that street takes
// the pad's height, the ground's own; the street, pads and lots end level by the same bar.
#[test]
fn a_held_flatten_with_roads_follow_keeps_the_street_and_yards_level() {
    let (mut core, houses, dir) = street(5.2);
    core.game_terrain_roads_follow = true;
    let normal = Vector2::new(dir.y, -dir.x);
    let lot = &core.allocator.building_sites[houses[0]].lot_footprint_world;
    let centre = lot.iter().copied().sum::<Vector2>() * 0.25;
    let at = centre - normal * centre.dot(normal).signum() * 12.0;
    let target = core.game_terrain_flatten_height_m(at);
    assert!(target.abs() < LEVEL_M, "Flatten's target {target}");
    hold(&mut core, TerrainBrushMode::Flatten, at, 40.0, 1.0, 2.0);
    assert_eq!(core.game_terrain_rejection, None);
    let sag = assert_level(&mut core, &houses, dir, "flatten");
    assert!(sag <= 0.005, "sag {sag} at the road edge");
}

// Bar 4: a footpath drawn on flat ground to the street's centreline lies on the ground and meets
// the sidewalk without a step: its centre line reads the ground from the sidewalk's back edge
// out, and the joined sidewalk the same.
#[test]
fn a_footpath_meets_the_sidewalk_level() {
    let (mut core, _, dir) = street(0.0);
    let edge_m = road_edge_m(&core, dir);
    core.precompute_road_mesh_data();
    let outcome = core.commit_road(
        RoadCommitRequest {
            points: vec![Vector3::new(50.0, 0.0, 40.0), Vector3::new(50.0, 0.0, 0.0)],
            fwd_lanes: 0,
            bkw_lanes: 0,
            snap_to_existing_roads: true,
            preview: None,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
        },
        std::time::Instant::now(),
        Default::default(),
    );
    assert!(outcome.committed, "{}", outcome.rejection);
    let footpath = (0..core.region_graph.edge_count())
        .find(|&e| {
            let edge = core.region_graph.edge(e);
            !edge.deleted && edge.fwd_lanes == 0 && edge.bkw_lanes == 0
        })
        .expect("the footpath");
    let far = core.region_graph.edge(footpath).geometry.iter().filter(|p| p.z > 10.0);
    for p in far {
        assert!(p.y.abs() < LEVEL_M, "the footpath's profile at {p:?} lies on the ground");
    }
    let mut z = edge_m - 0.3;
    while z <= 30.0 {
        let p = Vector2::new(50.0, z);
        let h = core.get_world_surface_height_internal(p);
        assert!(h.abs() < LEVEL_M, "the footpath's join at {p:?} reads {h}");
        z += 0.05;
    }
}

// `TERRAIN-79` round E stills: the street 5.2 degrees off the lattice drawn by the stroke path on
// a flat blank world (the found dump's layout, seated as a new street lies), or, with
// `METRUM_EDGE_STILL_ACROSS=1`, on ground sloping 10 % across it (a cut on +z, a fill on -z),
// saved to `METRUM_EDGE_STILL_OUT`, for the reference renders' save fixtures.
#[test]
#[ignore = "manual fixture for rendered edge stills; requires METRUM_EDGE_STILL_OUT"]
fn write_the_seated_street_still_save() {
    let out = std::env::var("METRUM_EDGE_STILL_OUT").expect("METRUM_EDGE_STILL_OUT");
    let across = std::env::var("METRUM_EDGE_STILL_ACROSS").is_ok_and(|v| v == "1");
    let dir = Vector2::from_angle(5.2_f32.to_radians());
    let strokes = vec![([-dir * crate::nodes::sim::core::tests::road_edit_order_fixtures::ARM_M, dir * crate::nodes::sim::core::tests::road_edit_order_fixtures::ARM_M], 1)];
    let mut core = crate::nodes::sim::core::tests::road_edit_order_fixtures::committed_with(512.0, &strokes, &[0], |core| {
        if across {
            core.slope_terrain_internal(
                Vector2::ZERO,
                256.0,
                Vector2::new(0.0, -128.0),
                0.0,
                Vector2::new(0.0, 128.0),
                25.6,
                20.0,
            );
        }
    });
    core.treasury.balance = 10_000_000.0;
    core.save_game_settled_at(&out, None, 0)
        .expect("the still street saves");
}
