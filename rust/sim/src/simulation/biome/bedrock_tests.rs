// SPDX-License-Identifier: GPL-3.0-or-later

//! The exposed bedrock rules on small synthetic worlds (`VEG-48`).

use super::*;

const CELL: f32 = 8.0;
const SIDE: usize = 48;

struct World {
    heights: Vec<f32>,
    depths: Vec<f32>,
    classes: Vec<u8>,
}

impl World {
    // A world of `class` whose ground is `ground(x, z)` (metres, sample units in), with water
    // `water(x, z)` deep over it.
    fn new(
        class: Biome,
        ground: impl Fn(f32, f32) -> f32,
        water: impl Fn(f32, f32) -> f32,
    ) -> Self {
        let mut world = World {
            heights: Vec::with_capacity(SIDE * SIDE),
            depths: Vec::with_capacity(SIDE * SIDE),
            classes: vec![class as u8; SIDE * SIDE],
        };
        for z in 0..SIDE {
            for x in 0..SIDE {
                world.heights.push(ground(x as f32, z as f32));
                let depth = water(x as f32, z as f32);
                world.depths.push(depth);
                if depth > WET_DEPTH_M {
                    world.classes[z * SIDE + x] = Biome::Water as u8;
                }
            }
        }
        world
    }

    fn inputs(&self) -> ExposureInputs<'_> {
        ExposureInputs {
            width: SIDE,
            height: SIDE,
            cell_m: CELL,
            origin: (-100.0, 40.0),
            heights: &self.heights,
            depths: &self.depths,
            classes: &self.classes,
            seed: 7,
        }
    }

    fn exposure(&self) -> Vec<u8> {
        exposure_dense(&self.inputs())
    }
}

// A lake west of x = 20 (its level 80 m, 2 m deep) and a bank rising from its shore at a 0.33
// grade to 4 m.
fn lake(x: f32, _: f32) -> f32 {
    if x < 20.0 { 2.0 } else { 0.0 }
}

fn bank(x: f32, _: f32) -> f32 {
    if x < 20.0 {
        78.0
    } else {
        80.0 + ((x - 20.0) * CELL * 0.33).min(4.0)
    }
}

fn at(bytes: &[u8], x: usize, z: usize) -> u8 {
    bytes[z * SIDE + x]
}

// The largest byte in a box of samples.
fn max_in(bytes: &[u8], xs: std::ops::Range<usize>, zs: std::ops::Range<usize>) -> u8 {
    zs.flat_map(|z| xs.clone().map(move |x| at(bytes, x, z)))
        .max()
        .unwrap()
}

#[test]
fn a_flat_meadow_beach_keeps_its_grass() {
    // A lake west of x = 20, the meadow rising 0.5 m over 30 m behind the water line.
    let world = World::new(
        Biome::Meadow,
        |x, _| 80.0 + (x - 20.0).max(0.0) * 0.13,
        |x, _| if x < 20.0 { 2.0 } else { 0.0 },
    );
    let bytes = world.exposure();
    assert_eq!(max_in(&bytes, 20..SIDE, 4..SIDE - 4), 0);
}

#[test]
fn a_deep_lake_bed_draws_no_rock_ring_on_flat_forest() {
    // The bed falls 12 m under the water; the forest beside it is flat at the water level + 0.4.
    let world = World::new(
        Biome::MesicForest,
        |x, _| if x < 20.0 { 68.0 } else { 80.4 },
        |x, _| if x < 20.0 { 12.4 } else { 0.0 },
    );
    let bytes = world.exposure();
    assert_eq!(max_in(&bytes, 20..SIDE, 4..SIDE - 4), 0);
}

#[test]
fn an_inland_grassy_grade_keeps_its_soil() {
    // A 0.3 grade with no water and no rocky class: neither inland rock nor a face.
    let world = World::new(Biome::MesicForest, |x, _| x * CELL * 0.3, |_, _| 0.0);
    let bytes = world.exposure();
    assert_eq!(max_in(&bytes, 0..SIDE, 0..SIDE), 0);
}

#[test]
fn a_rocky_crown_shows_more_rock_than_a_rocky_hollow() {
    // A dome and a bowl of the same size, both rocky forest.
    let shape = |sign: f32| {
        move |x: f32, z: f32| {
            let r2 = (x - 24.0).powi(2) + (z - 24.0).powi(2);
            80.0 + sign * 12.0 * (-r2 / 60.0).exp()
        }
    };
    let crown = World::new(Biome::RockyForest, shape(1.0), |_, _| 0.0).exposure();
    let hollow = World::new(Biome::RockyForest, shape(-1.0), |_, _| 0.0).exposure();
    let sum = |bytes: &[u8]| -> u32 {
        (18..30)
            .flat_map(|z| (18..30).map(move |x| (x, z)))
            .map(|(x, z)| u32::from(at(bytes, x, z)))
            .sum()
    };
    assert!(
        sum(&crown) > 2 * sum(&hollow).max(1),
        "crown {} hollow {}",
        sum(&crown),
        sum(&hollow)
    );
}

#[test]
fn a_steep_bank_into_the_lake_shows_rock_outside_any_rocky_class() {
    // Mesic forest climbing 4 m over the first 12 m from the water: a granite bank.
    let world = World::new(Biome::MesicForest, bank, lake);
    let bytes = world.exposure();
    assert!(at(&bytes, 20, 24) > 128, "bank {}", at(&bytes, 20, 24));
    // Well back from the water the forest keeps its soil.
    assert_eq!(at(&bytes, 30, 24), 0);
}

#[test]
fn a_small_low_islet_is_mostly_rock() {
    // A 24 m islet a metre and a half above a lake.
    let islet = |x: f32, z: f32| (x - 24.0).powi(2) + (z - 24.0).powi(2) <= 2.5;
    let world = World::new(
        Biome::MesicForest,
        move |x, z| if islet(x, z) { 81.5 } else { 77.0 },
        move |x, z| if islet(x, z) { 0.0 } else { 3.0 },
    );
    let bytes = world.exposure();
    assert!(at(&bytes, 24, 24) > 200, "islet {}", at(&bytes, 24, 24));
}

#[test]
fn mires_show_no_rock() {
    let world = World::new(Biome::OpenMire, bank, lake);
    let bytes = world.exposure();
    assert_eq!(max_in(&bytes, 20..SIDE, 0..SIDE), 0);
}

#[test]
fn water_carries_the_bank_to_the_line_and_open_water_stays_bare() {
    let world = World::new(Biome::MesicForest, bank, lake);
    let bytes = world.exposure();
    // The wet sample beside the bank takes the bank's exposure.
    assert_eq!(
        at(&bytes, 19, 24),
        at(&bytes, 20, 24).max(at(&bytes, 20, 23))
    );
    assert!(at(&bytes, 19, 24) > 0);
    assert_eq!(max_in(&bytes, 0..18, 0..SIDE), 0);
}

#[test]
fn a_window_with_the_reach_as_margin_equals_the_whole_world_bitwise() {
    // Rocky ground over noise-free hills, a lake and a shore: every rule takes part.
    let world = World::new(
        Biome::RockyForest,
        |x, z| 80.0 + 6.0 * (x * 0.31).sin() * (z * 0.23).cos() + x * 0.4,
        |x, z| if x + 0.4 * z < 16.0 { 3.0 } else { 0.0 },
    );
    let whole = world.exposure();
    let reach = (EXPOSURE_REACH_M / CELL).ceil() as usize;
    let (out_x, out_z) = ((14, 26), (17, 31));
    let (ix0, iz0) = (out_x.0 - reach, out_z.0 - reach);
    let (ix1, iz1) = (out_x.1 + reach, out_z.1 + reach);
    let cut = |values: &[f32]| -> Vec<f32> {
        (iz0..iz1)
            .flat_map(|z| (ix0..ix1).map(move |x| values[z * SIDE + x]))
            .collect()
    };
    let classes: Vec<u8> = (iz0..iz1)
        .flat_map(|z| (ix0..ix1).map(move |x| (z, x)))
        .map(|(z, x)| world.classes[z * SIDE + x])
        .collect();
    let (heights, depths) = (cut(&world.heights), cut(&world.depths));
    let inputs = ExposureInputs {
        width: ix1 - ix0,
        height: iz1 - iz0,
        cell_m: CELL,
        origin: (-100.0 + ix0 as f32 * CELL, 40.0 + iz0 as f32 * CELL),
        heights: &heights,
        depths: &depths,
        classes: &classes,
        seed: 7,
    };
    let window = inputs.bytes(
        (out_x.0 - ix0, out_x.1 - ix0),
        (out_z.0 - iz0, out_z.1 - iz0),
    );
    let expected: Vec<u8> = (out_z.0..out_z.1)
        .flat_map(|z| (out_x.0..out_x.1).map(move |x| (x, z)))
        .map(|(x, z)| at(&whole, x, z))
        .collect();
    assert_eq!(window, expected);
    assert!(expected.iter().any(|&b| b > 0) && expected.contains(&0));
}

#[test]
fn a_sample_away_from_rock_and_water_has_the_full_rules_value() {
    // Classes in strips of six samples over hills with faces, and a lake with a bay: a sample the
    // short rule answers beside one it does not, for every class.
    let mut world = World::new(
        Biome::MesicForest,
        |x, z| 80.0 + 9.0 * (x * 0.9).sin() * (z * 0.7).cos(),
        |x, z| if x + 0.4 * z < 12.0 || (x > 40.0 && z > 41.0) { 3.0 } else { 0.0 },
    );
    let classes = [
        Biome::MesicForest,
        Biome::RockyForest,
        Biome::Esker,
        Biome::Meadow,
        Biome::Beach,
        Biome::KeptLawn,
        Biome::MesicForest,
        Biome::Esker,
    ];
    for (i, class) in world.classes.iter_mut().enumerate() {
        if *class != Biome::Water as u8 {
            *class = classes[(i % SIDE) / 6] as u8;
        }
    }
    let inputs = world.inputs();
    let near = inputs.near().map(|near| near.expect("a lake and rocky forest"));
    assert!(near.iter().all(|near| near.contains(&true) && near.contains(&false)));
    let bytes = world.exposure();
    let mut short = 0;
    for z in 0..SIDE as isize {
        for x in 0..SIDE as isize {
            let i = inputs.index(x, z);
            if !inputs.wet(x, z) {
                // Told that both may be near, a sample looks for them and reads every rule.
                let full = inputs.land(x, z, [true; 2]);
                let near = [near[0][i], near[1][i]];
                assert_eq!(inputs.land(x, z, near).to_bits(), full.to_bits(), "({x}, {z})");
                assert_eq!(bytes[i], (full.clamp(0.0, 1.0) * 255.0).round() as u8);
                short += usize::from(near == [false; 2] && full > 0.0);
            }
        }
    }
    assert!(short > 50, "{short} samples away from water show rock");
}

#[test]
fn flat_rocky_forest_has_outcrops_and_soil() {
    let bytes = World::new(Biome::RockyForest, |_, _| 80.0, |_, _| 0.0).exposure();
    let backs = bytes.iter().filter(|&&b| b > 110).count();
    assert!(
        backs > bytes.len() / 20 && backs < bytes.len() / 2,
        "{backs}"
    );
}
