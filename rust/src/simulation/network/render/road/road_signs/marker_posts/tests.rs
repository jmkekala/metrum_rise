// SPDX-License-Identifier: GPL-3.0-or-later

//! Marker post placement: which roads take them, their rhythm and what they keep clear of.

use super::super::fixtures::{Fixture, assert_chunk_output, fixture, generate, junction};
use super::*;

// Every edge an 80 km/h road without sidewalks or street lights, after `change`.
fn country(mut f: Fixture, change: impl Fn(usize, &mut Edge)) -> Fixture {
    for id in 0..f.0.edges().len() {
        let edge = f.0.edge_mut(id);
        edge.set_sidewalks(SidewalkSides::NONE);
        edge.speed_limit = 80.0 / 3.6;
        edge.no_street_lights = true;
        change(id, edge);
    }
    f.2.clear();
    f.2.compile_dirty(&f.0);
    f.1.rebuild(&mut f.0);
    f
}

fn straight(change: impl Fn(usize, &mut Edge)) -> Fixture {
    let ends = [
        Vector3::new(-120.0, 0.0, 0.0),
        Vector3::new(120.0, 0.0, 0.0),
    ];
    country(fixture(&ends, &[(0, 1, 1, 1)]), change)
}

// A road along a circle of `radius_m` about the origin.
fn curve(radius_m: f32) -> Fixture {
    let point = |step: i32| {
        let angle = 1.0 / radius_m * step as f32;
        Vector3::new(angle.sin(), 0.0, angle.cos()) * radius_m - Vector3::new(0.0, 0.0, radius_m)
    };
    let points: Vec<_> = (-100..=100).step_by(2).map(point).collect();
    country(
        fixture(&[points[0], *points.last().unwrap()], &[(0, 1, 1, 1)]),
        |_, edge| {
            edge.physical_length = points.windows(2).map(|p| p[0].distance_to(p[1])).sum();
            edge.physical_geometry = points.clone();
            edge.geometry = points.clone();
        },
    )
}

fn posts(f: &Fixture) -> Vec<RoadSign> {
    generate(f)
        .road_signs
        .into_iter()
        .filter(|sign| sign.kind == RoadSignKind::MarkerPost)
        .collect()
}

fn gap(a: Vector3, b: Vector3) -> f32 {
    (a.x - b.x).hypot(a.z - b.z)
}

#[test]
fn a_country_road_has_pairs_every_fifty_metres_just_outside_its_shoulders() {
    let posts = posts(&straight(|_, _| {}));
    for side in [1.0, -1.0] {
        let mut xs: Vec<_> = posts
            .iter()
            .filter(|post| post.position.z * side > 0.0)
            .map(|post| post.position.x)
            .collect();
        xs.sort_by(f32::total_cmp);
        assert_eq!(xs.len(), 5, "{xs:?}");
        for (x, expected) in xs.iter().zip([-95.0, -45.0, 5.0, 55.0, 105.0]) {
            assert!((x - expected).abs() < 0.01, "{xs:?}");
        }
    }
    let shoulder_m = crate::config::LANE_WIDTH + 0.75;
    for post in &posts {
        let out = post.position.z.abs() - shoulder_m;
        assert!((out - SHOULDER_OFFSET_M).abs() < 1e-3, "{post:?}");
        // The front meets the traffic that has the post on its right: +x drives with +z there.
        assert!(
            (post.yaw.sin() + post.position.z.signum()).abs() < 1e-3,
            "{post:?}"
        );
    }
}

#[test]
fn streets_and_structures_have_no_posts() {
    type Change = fn(&mut Edge);
    let cases: [(&str, Change); 6] = [
        ("60 km/h", |edge| edge.speed_limit = 60.0 / 3.6),
        ("sidewalks", |edge| edge.set_sidewalks(SidewalkSides::BOTH)),
        ("one sidewalk", |edge| {
            edge.set_sidewalks(SidewalkSides::RIGHT)
        }),
        ("bridge", |edge| edge.class = EdgeClass::Bridge),
        ("tunnel", |edge| edge.class = EdgeClass::Tunnel),
        ("walkway", |edge| edge.primary_type = TransitType::Foot),
    ];
    for (name, change) in cases {
        assert!(
            posts(&straight(|_, edge| change(edge))).is_empty(),
            "{name}"
        );
    }
    let hundred = posts(&straight(|_, edge| edge.speed_limit = 100.0 / 3.6));
    assert_eq!(hundred.len(), 10);
}

#[test]
fn only_a_tight_curve_halves_the_spacing() {
    for (radius_m, expected_m) in [(120.0, 25.0), (500.0, 50.0)] {
        let posts = posts(&curve(radius_m));
        let outer: Vec<_> = posts
            .iter()
            .filter(|post| gap(post.position, Vector3::new(0.0, 0.0, -radius_m)) > radius_m)
            .collect();
        assert!(outer.len() >= 3, "{radius_m}: {posts:?}");
        for post in &outer {
            let nearest = outer
                .iter()
                .filter(|other| !std::ptr::eq(**other, *post))
                .map(|other| gap(post.position, other.position))
                .min_by(f32::total_cmp)
                .unwrap();
            // The outer edge is a little longer than the centreline the spacing runs along.
            assert!(
                (nearest - expected_m).abs() < expected_m * 0.06,
                "{radius_m}: {nearest}"
            );
        }
    }
}

#[test]
fn junction_mouths_crossings_and_road_surfaces_stay_clear() {
    // Edge 0's zebra at the junction, and one more at its far, open end.
    let mut f = country(junction(), |_, _| {});
    f.0.set_crosswalk_override(1, 0, true);
    f.2.clear();
    f.2.compile_dirty(&f.0);
    let posts = posts(&f);
    assert!(posts.len() >= 8, "{posts:?}");
    for post in &posts {
        assert!(
            gap(post.position, Vector3::ZERO) > JUNCTION_MARGIN_M,
            "{post:?}"
        );
        assert!(
            f.2.grounded_height_at(post.position.x, post.position.z)
                .is_none(),
            "{post:?}"
        );
        for node in 0..4 {
            super::super::super::crosswalks::for_each_marking(&f.0, &f.2, node, |marking| {
                let centre = (marking.start + marking.end) * 0.5;
                assert!(
                    gap(post.position, centre) >= CROSSING_CLEARANCE_M,
                    "{post:?}"
                );
            });
        }
    }
}

#[test]
fn posts_stand_clear_of_lamps_and_signs() {
    // Whatever the lamps' phase along the street, each length moves them against the posts.
    let mut dropped = false;
    for length in 200..240 {
        let ends = [
            Vector3::new(-120.0, 0.0, 0.0),
            Vector3::new(length as f32 - 120.0, 0.0, 0.0),
        ];
        let f = country(fixture(&ends, &[(0, 1, 1, 1)]), |_, edge| {
            edge.no_street_lights = false;
        });
        let mesh = generate(&f);
        assert!(!mesh.street_lights.is_empty());
        let posts = posts(&f);
        dropped |= posts.len() % 2 == 1;
        for post in &posts {
            for lamp in &mesh.street_lights {
                assert!(
                    gap(post.position, lamp.position) >= CLEARANCE_M,
                    "{post:?} {lamp:?}"
                );
            }
        }
    }
    assert!(dropped, "no lamp ever stood at a post's place");
    // The junction's side road is slower: speed signs stand on every arm.
    let f = country(junction(), |id, edge| {
        if id == 2 {
            edge.speed_limit = 50.0 / 3.6;
        }
    });
    let (posts, signs): (Vec<_>, Vec<_>) = generate(&f)
        .road_signs
        .into_iter()
        .partition(|sign| sign.kind == RoadSignKind::MarkerPost);
    assert!(!posts.is_empty() && signs.len() >= 3);
    for post in &posts {
        for sign in &signs {
            assert!(
                gap(post.position, sign.position) >= CLEARANCE_M,
                "{post:?} {sign:?}"
            );
        }
    }
}

#[test]
fn posts_keep_clear_of_a_sign_facing_either_way() {
    let mut spacing = SignSpacing::new(2);
    let span = ChainSpan {
        chain_id: 0,
        edge_id: 0,
        start: 0.0,
        end: 200.0,
        forward: true,
        loop_length: None,
    };
    spacing.insert(&span, 40.0, 1.0, -1.0);
    spacing.insert(&span, 52.0, 1.0, -1.0);
    assert!(!spacing.is_clear(&span, 50.5, 1.0, CLEARANCE_M));
    assert!(!spacing.is_clear(&span, 41.5, 1.0, CLEARANCE_M));
    assert!(spacing.is_clear(&span, 46.0, 1.0, CLEARANCE_M));
    assert!(spacing.is_clear(&span, 52.0, -1.0, CLEARANCE_M));
}

#[test]
fn a_split_road_keeps_its_posts_and_a_sidewalk_removes_them() {
    let whole = posts(&straight(|_, _| {}));
    let points = [
        Vector3::new(-120.0, 0.0, 0.0),
        Vector3::new(-20.0, 0.0, 0.0),
        Vector3::new(120.0, 0.0, 0.0),
    ];
    // The second half drawn the other way round.
    let split = || country(fixture(&points, &[(0, 1, 1, 1), (2, 1, 1, 1)]), |_, _| {});
    let halves = posts(&split());
    assert_eq!(whole.len(), halves.len());
    for post in &whole {
        assert!(
            halves
                .iter()
                .any(|other| gap(post.position, other.position) < 0.05
                    && (post.yaw - other.yaw).sin().abs() < 1e-3),
            "{post:?} moved: {halves:?}"
        );
    }
    let town = country(split(), |id, edge| {
        if id == 1 {
            edge.set_sidewalks(SidewalkSides::BOTH);
        }
    });
    let left = posts(&town);
    assert!(!left.is_empty() && left.iter().all(|post| post.position.x < -20.0));
}

#[test]
fn chunk_rebuilds_place_the_full_mesh_posts() {
    assert_chunk_output(&mut country(junction(), |_, _| {}));
    assert_chunk_output(&mut curve(120.0));
}
