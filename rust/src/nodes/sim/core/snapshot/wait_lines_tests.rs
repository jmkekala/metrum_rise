// SPDX-License-Identifier: GPL-3.0-or-later

//! The geometry of a waiting line's places and of the walks to and past it.

use super::*;

// A way straight to the street with a bend: 5 m out, then 10 m to the side.
fn bent() -> LineWay {
    LineWay::from_points(&[Vector2::ZERO, Vector2::new(0.0, 5.0), Vector2::new(10.0, 5.0)])
}

fn line(way: LineWay, waiting: usize, behind: f32) -> LineInView {
    LineInView { building: 0, way, street: None, waiting, behind }
}

#[test]
fn places_stand_a_spacing_apart_along_the_way_and_end_with_it() {
    let line = line(bent(), 30, 0.0);
    let places: Vec<_> = (0..30).filter(|&k| line.way.holds(line.place_m(k))).collect();
    assert_eq!(places, (0..19).collect::<Vec<_>>(), "15 m hold the head and 18 behind it");
    for &k in &places {
        let (at, _) = point_at(line.way.points(), line.place_m(k));
        let (d, off) = project(line.way.points(), at);
        assert!((d - k as f32 * PLACE_SPACING_M).abs() < 1e-4 && off.abs() < 1e-4, "place {k}");
    }
}

// The two churches of the Kuopio pack, whose doors face the street: their straight ways' lengths,
// read from a town's save.
#[test]
fn the_churches_ways_hold_23_and_18() {
    for (metres, places) in [(18.165, 23), (13.71, 18)] {
        let line = line(LineWay::from_points(&[Vector2::ZERO, Vector2::new(0.0, metres)]), 40, 0.0);
        assert_eq!((0..40).filter(|&k| line.way.holds(line.place_m(k))).count(), places);
    }
}

#[test]
fn a_step_forward_joins_the_poses_of_two_places() {
    let way = bent();
    for k in 0..4 {
        // Just served, each still stands where it did, in the pose it had; then it walks.
        let (before, after) = (line(way, 9, 0.0), line(way, 8, 1.0));
        assert_eq!(after.place_m(k), before.place_m(k + 1));
        assert!((after.step(k) - before.step(k + 1)).abs() < 1e-5);
        assert_eq!(before.step(k).floor(), STAND_PARTS);
        assert!(line(way, 8, 0.5).step(k) < 1.0, "in mid step it walks");
    }
}

#[test]
fn a_walk_over_the_yard_ends_at_the_place_without_a_jump() {
    let way = LineWay::from_points(&[Vector2::ZERO, Vector2::new(0.0, 17.0)]);
    // From a place at the side to the door over the paving before it.
    let yard = [Vector2::new(14.0, -4.0), Vector2::new(14.0, 2.0), Vector2::new(1.0, 2.0), Vector2::ZERO];
    let total = way_length(&yard);
    for places in [0, 1, 3, 12] {
        let place = places as f32 * PLACE_SPACING_M;
        let steps = 2_000;
        let mut last: Option<Vector2> = None;
        for step in 0..=steps {
            let left = total * (1.0 - step as f32 / steps as f32);
            let (at, _) = yard_detour(&yard, &way, place, left).expect("the place is on the way");
            if let Some(last) = last {
                assert!(at.distance_to(last) < 0.05, "{last} to {at} at {left}");
            }
            let (d, off) = project(way.points(), at);
            // Beside whoever stands there, but for the last spacing to its own place.
            if places > 0 && at.y > 0.1 && d <= place - PLACE_SPACING_M {
                assert!(off.abs() >= CLEAR_M - 1e-3, "{at} walks through the line to {place}");
            }
            last = Some(at);
        }
        assert!(last.unwrap().distance_to(Vector2::new(0.0, place)) < 0.02);
    }
    // No place left on the way: gone at its end.
    assert!(yard_detour(&yard, &way, 20.0, 0.0).is_none());
    assert!(yard_detour(&yard, &way, 20.0, total).is_some());
}
