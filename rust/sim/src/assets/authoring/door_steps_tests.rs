// SPDX-License-Identifier: GPL-3.0-or-later

//! The steps before a door on small made-up models: boxes before a door at `[0, 0]`, the way out
//! along `+z` (`RENDER-149`).

use super::*;
use crate::assets::asset::door_steps::height_at;

// The top faces of boxes `[x0, z0, x1, z1, top]`; a wall's side has no plan area and counts nothing.
fn tops(boxes: &[[f32; 5]]) -> Vec<[[f32; 3]; 3]> {
    boxes
        .iter()
        .flat_map(|&[x0, z0, x1, z1, y]| {
            [
                [[x0, y, z0], [x1, y, z0], [x1, y, z1]],
                [[x0, y, z0], [x1, y, z1], [x0, y, z1]],
            ]
        })
        .collect()
}

const OUT: [[f32; 2]; 2] = [[0.0, 0.0], [0.0, 1.0]];

// A landing 0.6 m high to 1 m out and a flight of three steps to the ground 1.9 m out, 2 m wide.
const FLIGHT: [[f32; 5]; 4] = [
    [-1.0, -0.1, 1.0, 1.0, 0.6],
    [-1.0, 1.0, 1.0, 1.3, 0.45],
    [-1.0, 1.3, 1.0, 1.6, 0.3],
    [-1.0, 1.6, 1.0, 1.9, 0.15],
];

fn measured(way: &[[f32; 2]], boxes: &[[f32; 5]]) -> Vec<[f32; 2]> {
    let found = steps_along(way, &tops(boxes));
    assert_eq!(found.note, None);
    found.steps
}

// Whether `steps` are `expected` within the reading's own two centimetres.
fn assert_near(steps: &[[f32; 2]], expected: &[[f32; 2]]) {
    let near = steps.len() == expected.len()
        && steps.iter().zip(expected).all(|(a, b)| (a[0] - b[0]).abs() < 0.03 && (a[1] - b[1]).abs() < 0.011);
    assert!(near, "{steps:?}, expected {expected:?}");
}

#[test]
fn one_flight_is_one_slope_within_half_a_step_of_its_treads() {
    let found = steps_along(&OUT, &tops(&FLIGHT));
    assert_near(&found.steps, &[[0.0, 0.6], [0.85, 0.6], [2.05, 0.0]]);
    for [d, h] in found.surface {
        assert!((height_at(&found.steps, d) - h).abs() <= 0.075 + 0.012, "{d} m: {h}");
    }
}

#[test]
fn two_flights_keep_the_landing_between_them_level() {
    let two = [
        [-1.0, 0.0, 1.0, 0.8, 0.3],
        [-1.0, 0.8, 1.0, 2.0, 0.15],
    ];
    assert_near(&measured(&OUT, &two), &[[0.0, 0.3], [0.65, 0.3], [0.95, 0.15], [1.85, 0.15], [2.15, 0.0]]);
}

#[test]
fn canopies_railings_posts_and_side_walls_are_no_steps() {
    let plain = measured(&OUT, &FLIGHT);
    let mut dressed = FLIGHT.to_vec();
    dressed.extend([
        [-1.5, 0.0, 1.5, 1.8, 2.4],    // a canopy over the door
        [-0.03, 1.4, 0.03, 1.46, 0.9], // a post in the middle of it
        [-1.0, 0.9, 1.0, 0.94, 0.95],  // a bar across it
        [-0.4, 0.0, -0.12, 3.0, 0.8],  // a wall beside it, under one of the three readings
    ]);
    assert_eq!(measured(&OUT, &dressed), plain);
}

#[test]
fn a_way_that_bends_off_the_landing_is_measured_round_the_bend() {
    // The landing goes on to the front; the steps go down from its side, where the way does.
    let boxes = [
        [-1.0, 0.0, 1.0, 4.0, 0.3],
        [1.0, 0.0, 1.3, 4.0, 0.15],
    ];
    let steps = measured(&[[0.0, 0.0], [0.0, 0.5], [6.0, 0.5]], &boxes);
    // Straight from the door the way's risers at x 1.0 and 1.3 lie 1.12 and 1.39 m off.
    assert_near(&steps, &[[0.0, 0.3], [0.98, 0.3], [1.53, 0.0]]);
}

#[test]
fn a_door_point_in_the_wall_or_on_a_high_threshold_takes_the_height_before_it() {
    let mut set_back = FLIGHT;
    set_back[0][1] = 0.3;
    assert_near(&measured(&OUT, &set_back), &measured(&OUT, &FLIGHT));
    let threshold = [&FLIGHT[..], &[[-1.0, -0.1, 1.0, 0.14, 0.95]]].concat();
    assert_near(&measured(&OUT, &threshold), &measured(&OUT, &FLIGHT));
}

#[test]
fn a_door_at_the_ground_has_no_value_and_an_unwalkable_one_says_why() {
    let none = steps_along(&OUT, &tops(&[[-1.0, -0.1, 1.0, 1.0, 0.04]]));
    assert_eq!((none.steps, none.note), (Vec::new(), None));
    let high = steps_along(&OUT, &tops(&[[-1.0, -0.1, 1.0, 1.0, 0.57]]));
    assert!(high.steps.is_empty());
    assert!(high.note.unwrap().contains("a rise of 0.57 m at once"));
    let endless = steps_along(&OUT, &tops(&[[-1.0, -0.1, 1.0, 9.0, 0.2]]));
    assert!(endless.note.unwrap().contains("does not reach the ground"));
}
