// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const SAMPLES: usize = 513;
const SPACING: f32 = 8.0;
const HALF: f32 = 2048.0;

fn occluders(height: impl Fn(f32, f32) -> f32 + Sync, graded: &[[f32; 3]]) -> Occluders {
    Occluders::build(
        1,
        &Ground {
            samples: [SAMPLES; 2],
            spacing: SPACING,
            low_corner: [-HALF; 2],
            patches: [8; 2],
            interval: 64,
            height: |x, z| height(x as f32 * SPACING - HALF, z as f32 * SPACING - HALF),
            depth: |_, _| 0.0,
            graded,
        },
    )
}

// A ridge 40 m high across the map, 300-364 m east of the middle.
fn ridge(x: f32, _: f32) -> f32 {
    if (300.0..=364.0).contains(&x) {
        40.0
    } else {
        0.0
    }
}

fn tree(x: f32, z: f32, top: f32) -> ([f32; 3], [f32; 3]) {
    ([x, 0.0, z], [x + 64.0, top, z + 64.0])
}

fn look(ground: &Occluders, eye: [f32; 3]) -> Horizon {
    let mut horizon = Horizon::default();
    horizon.look(ground, eye, 4000.0);
    horizon
}

#[test]
fn a_ridge_hides_what_lies_below_its_line_and_nothing_else() {
    let horizon = look(&occluders(ridge, &[]), [0.0, 3.0, 0.0]);
    let hides = |x, z, top| {
        let (low, high) = tree(x, z, top);
        horizon.hides(low, high)
    };
    assert!(hides(800.0, 0.0, 25.0));
    // The line over the ridge is about 85 m up at 800 m.
    assert!(!hides(800.0, 0.0, 120.0));
    // Before the ridge, and on the other side of the eye.
    assert!(!hides(200.0, 0.0, 5.0));
    assert!(!hides(-800.0, 0.0, 5.0));
    // Nearer than the least distance, behind the ridge or not.
    assert!(!hides(400.0, 0.0, 1.0));
}

#[test]
fn a_gap_in_the_ridge_shows_what_is_behind_it() {
    let gap = |x: f32, z: f32| {
        if (-40.0..=40.0).contains(&z) {
            0.0
        } else {
            ridge(x, z)
        }
    };
    let horizon = look(&occluders(gap, &[]), [0.0, 3.0, 0.0]);
    let (low, high) = tree(800.0, -32.0, 25.0);
    assert!(!horizon.hides(low, high));
    let (low, high) = tree(800.0, 500.0, 25.0);
    assert!(horizon.hides(low, high));
}

#[test]
fn a_road_through_a_hill_hides_nothing_behind_its_cutting() {
    // The source ground still holds the hill over the road's cutting or bore.
    let road: Vec<[f32; 3]> = (0..100)
        .map(|step| [step as f32 * 16.0, 1.0, 0.0])
        .collect();
    let horizon = look(&occluders(ridge, &road), [0.0, 3.0, 0.0]);
    let (low, high) = tree(800.0, -32.0, 25.0);
    assert!(!horizon.hides(low, high));
    let (low, high) = tree(800.0, 500.0, 25.0);
    assert!(horizon.hides(low, high));
}

#[test]
fn a_high_eye_hides_nothing_behind_the_ridge() {
    let ground = occluders(ridge, &[]);
    let mut horizon = Horizon::default();
    assert!(!horizon.look(&ground, [0.0, 500.0, 0.0], 4000.0));
    let (low, high) = tree(800.0, 0.0, 25.0);
    assert!(!horizon.hides(low, high));
}

// Every point of a hidden box, seen by a fine march over the drawn ground, is behind the ground:
// also from an eye a move away from the one the horizon looked from.
#[test]
fn a_hidden_box_is_out_of_sight_on_rough_ground() {
    let height = |x: f32, z: f32| {
        30.0 * (x * 0.011).sin() * (z * 0.013).cos() + 12.0 * (x * 0.037 + z * 0.029).sin()
    };
    let sample = |x: f32, z: f32| {
        let at = [x, z].map(|v| (v + HALF) / SPACING);
        let base = at.map(f32::floor);
        let part = [at[0] - base[0], at[1] - base[1]];
        let h = |i: f32, j: f32| {
            height(
                (base[0] + i) * SPACING - HALF,
                (base[1] + j) * SPACING - HALF,
            )
        };
        (h(0.0, 0.0) * (1.0 - part[0]) + h(1.0, 0.0) * part[0]) * (1.0 - part[1])
            + (h(0.0, 1.0) * (1.0 - part[0]) + h(1.0, 1.0) * part[0]) * part[1]
    };
    let ground = occluders(height, &[]);
    let mut hidden = 0;
    for seat in 0..6 {
        let [ex, ez] = [seat as f32 * 97.0 - 300.0, seat as f32 * 61.0 - 200.0];
        let eye = [ex, sample(ex, ez) + 3.0, ez];
        let horizon = look(&ground, eye);
        for x in (-1900..1800).step_by(148) {
            for z in (-1900..1800).step_by(148) {
                let [x, z] = [x as f32, z as f32];
                let top = height(x, z) + 10.0;
                let (low, high) = ([x, top - 20.0, z], [x + 128.0, top, z + 128.0]);
                if !horizon.hides(low, high) {
                    continue;
                }
                hidden += 1;
                let moved = [ex + 1.4, sample(ex + 1.4, ez + 1.4) + 3.0, ez + 1.4];
                for eye in [eye, moved] {
                    for corner in [
                        [x, z],
                        [x + 128.0, z],
                        [x, z + 128.0],
                        [x + 128.0, z + 128.0],
                        [x + 64.0, z + 64.0],
                    ] {
                        let blocked = (1..2000).any(|step| {
                            let t = step as f32 / 2000.0;
                            let point = [
                                eye[0] + (corner[0] - eye[0]) * t,
                                eye[2] + (corner[1] - eye[2]) * t,
                            ];
                            sample(point[0], point[1]) > eye[1] + (top - eye[1]) * t
                        });
                        assert!(blocked, "box {x} {z} seen from {eye:?}");
                    }
                }
            }
        }
    }
    assert!(hidden > 100, "only {hidden} boxes hidden");
}

#[test]
fn the_tops_hold_water_roads_and_pads() {
    let ground = Occluders::build(
        1,
        &Ground {
            samples: [129; 2],
            spacing: SPACING,
            low_corner: [0.0; 2],
            patches: [2; 2],
            interval: 64,
            height: |_, _| 5.0,
            depth: |x, _| if x > 100 { 4.0 } else { -1.0 },
            graded: &[[10.0, 12.0, 600.0]],
        },
    );
    assert_eq!(ground.tops, [5.0, 9.0, 12.0, 9.0]);
}
