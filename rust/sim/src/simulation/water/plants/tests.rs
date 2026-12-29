// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the water plants' field (`VEG-47`).

use super::*;

const SIDE: usize = 257;
const CELL_M: f32 = 8.0;

// A 2 km world on 8 m samples: a lake over the south half, 5 m deep with a deep straight north
// shore; a 320 m pond 0.6 m deep in the north-west, joined to the lake by a narrow channel; a
// peninsula into the lake with a 0.6 m shelf round its tip.
fn lake_world() -> (WaterSystem, Vec<f32>) {
    let mut depth = vec![0.0f32; SIDE * SIDE];
    for z in 0..SIDE {
        for x in 0..SIDE {
            let lake = z >= 128;
            let pond = (30..70).contains(&x) && (40..80).contains(&z);
            let channel = (48..52).contains(&x) && (80..128).contains(&z);
            let peninsula = (180..190).contains(&x) && (128..170).contains(&z);
            let shelf = (176..194).contains(&x) && (128..174).contains(&z);
            depth[z * SIDE + x] = if peninsula {
                0.0
            } else if pond || channel || (lake && shelf) {
                0.6
            } else if lake {
                5.0
            } else {
                0.0
            };
        }
    }
    let mut water =
        WaterSystem::with_chunking(SIDE, SIDE, CELL_M, 65).with_render_chunk_span(512.0);
    water.replace_baseline_depth_from_dense(&depth).unwrap();
    (water, depth)
}

// Every sample's densities, block by block.
fn whole_field(water: &WaterSystem) -> (Vec<u8>, Vec<u8>) {
    let lattice = Lattice::of(water);
    let (cols, rows) = lattice.blocks();
    let mut reed = vec![0u8; SIDE * SIDE];
    let mut lily = vec![0u8; SIDE * SIDE];
    for bz in 0..rows {
        for bx in 0..cols {
            let (x0, _, z0, _) = lattice.block_samples(bx, bz);
            let block = build_block(water, bx, bz);
            for j in 0..block.height {
                for i in 0..block.width {
                    let at = (z0 + j) * SIDE + x0 + i;
                    reed[at] = block.reed[j * block.width + i];
                    lily[at] = block.lily[j * block.width + i];
                }
            }
        }
    }
    (reed, lily)
}

// Mean reed density over samples `x0..x1, z0..z1` that are water.
fn mean_reed(reed: &[u8], depth: &[f32], (x0, x1, z0, z1): (usize, usize, usize, usize)) -> f32 {
    let (mut sum, mut count) = (0.0, 0.0);
    for z in z0..z1 {
        for x in x0..x1 {
            if depth[z * SIDE + x] > 0.0 {
                sum += f32::from(reed[z * SIDE + x]) / 255.0;
                count += 1.0;
            }
        }
    }
    sum / count
}

#[test]
fn reeds_line_a_sheltered_shallow_bay_and_not_an_exposed_or_deep_shore() {
    let (water, depth) = lake_world();
    let (reed, lily) = whole_field(&water);
    // The pond's west belt, within two samples (16 m) of its bank, and its middle, 80 m out.
    let pond = mean_reed(&reed, &depth, (30, 32, 40, 80));
    let middle = mean_reed(&reed, &depth, (40, 60, 50, 70));
    // The lake's open shore, facing the wind, away from the world's edge (which shelters as land).
    let deep_shore = mean_reed(&reed, &depth, (96, 160, 128, 140));
    let point = mean_reed(&reed, &depth, (176, 194, 170, 174));
    assert!(pond > 0.25, "pond {pond}");
    // A belt along the bank, not a bed across the pond (VEG-51).
    assert!(middle == 0.0, "middle {middle}");
    assert!(deep_shore < 0.02, "deep shore {deep_shore}");
    assert!(point < 0.02, "point {point}");
    // Patchy, not uniform: the belt has bare water and full bed both.
    let pond_samples: Vec<u8> = (40..80)
        .flat_map(|z| (30..33).map(move |x| z * SIDE + x))
        .map(|at| reed[at])
        .collect();
    assert!(pond_samples.contains(&0));
    assert!(pond_samples.iter().any(|&r| r > 200));
    // Nothing on land, and no lily where a reed bed is full.
    for at in 0..SIDE * SIDE {
        if depth[at] == 0.0 {
            assert_eq!((reed[at], lily[at]), (0, 0));
        }
        if reed[at] == 255 {
            assert_eq!(lily[at], 0);
        }
    }
}

// The capped rays by direct marching, for checking the blocked recurrence and its pad.
fn marched(depth: &[f32], x: usize, z: usize) -> (f32, f32) {
    let (mut exposure, mut shore, mut weights) = (0.0, FETCH_REACH_M, 0.0);
    for (dx, dz) in RAYS {
        let length = ((dx * dx + dz * dz) as f32).sqrt();
        let weight = 1.0 + WIND_BIAS * (dx as f32 * WIND_FROM.0 + dz as f32 * WIND_FROM.1) / length;
        let (mut px, mut pz, mut run) = (x as i64, z as i64, 0.0f32);
        loop {
            if run >= FETCH_REACH_M {
                break;
            }
            px += i64::from(dx);
            pz += i64::from(dz);
            run += length * CELL_M;
            let inside = (0..SIDE as i64).contains(&px) && (0..SIDE as i64).contains(&pz);
            if !inside || depth[pz as usize * SIDE + px as usize] <= WATER_DEBUG_VISIBLE_EPSILON {
                break;
            }
        }
        let run = run.min(FETCH_REACH_M);
        exposure += weight * run;
        shore = shore.min(run);
        weights += weight;
    }
    (exposure / (weights * FETCH_REACH_M), shore)
}

#[test]
fn blocks_match_marched_rays_across_their_seams() {
    let (water, depth) = lake_world();
    let (reed, lily) = whole_field(&water);
    let mut checked = 0;
    for z in (0..SIDE).step_by(3) {
        for x in (0..SIDE).step_by(3) {
            let at = z * SIDE + x;
            if depth[at] == 0.0 {
                continue;
            }
            let (exposure, shore) = marched(&depth, x, z);
            let world = (x as f32 * CELL_M - 1024.0, z as f32 * CELL_M - 1024.0);
            let (r, l) = sample_densities(depth[at], exposure, shore, world);
            // Summation order differs, so allow a step of rounding.
            assert!(
                r.abs_diff(reed[at]) <= 1 && l.abs_diff(lily[at]) <= 1,
                "({x}, {z})"
            );
            checked += 1;
        }
    }
    assert!(checked > 2_000, "{checked}");
}

#[test]
fn the_field_is_deterministic() {
    let (water, _) = lake_world();
    let (again, _) = lake_world();
    assert_eq!(whole_field(&water), whole_field(&again));
    let mut cache = WaterPlantCache::default();
    let (cached, _) = cache.block(&water, 1, 0, 1);
    assert_eq!(*cached, build_block(&again, 0, 1));
}

#[test]
fn an_edit_rebuilds_only_the_blocks_within_reach() {
    let (mut water, _) = lake_world();
    let mut cache = WaterPlantCache::default();
    let (near, near_revision) = cache.block(&water, 1, 0, 0);
    let (far, far_revision) = cache.block(&water, 1, 4, 4);
    // The same over a rectangle, without the blocks.
    let revision = |water: &WaterSystem, at: f32| {
        revision_over(water, (at - 100.0, at - 100.0), (at + 100.0, at + 100.0))
    };
    let (near_over, far_over) = (revision(&water, -900.0), revision(&water, 900.0));
    // A cached block is handed out again unchanged.
    assert!(Arc::ptr_eq(&near, &cache.block(&water, 1, 0, 0).0));

    // Fill the pond's north-west corner with land: block (0, 0) and its neighbours read it,
    // block (4, 4), over 1.5 km away, does not.
    water.write_baseline_depth_samples(&[(40 * SIDE + 30, 0.0), (41 * SIDE + 30, 0.0)]);
    let (near_after, near_revision_after) = cache.block(&water, 1, 0, 0);
    let (far_after, far_revision_after) = cache.block(&water, 1, 4, 4);
    assert_ne!(near_revision_after, near_revision);
    assert!(!Arc::ptr_eq(&near, &near_after));
    assert_eq!(far_revision_after, far_revision);
    assert!(Arc::ptr_eq(&far, &far_after));
    assert_ne!(revision(&water, -900.0), near_over);
    assert_eq!(revision(&water, 900.0), far_over);

    // A new world restarts the revisions; its epoch keeps its blocks apart.
    let (other, _) = lake_world();
    assert!(!Arc::ptr_eq(&far, &cache.block(&other, 2, 4, 4).0));
}

#[test]
fn texels_mix_the_samples_around_their_centres() {
    let (water, _) = lake_world();
    let (reed, _) = whole_field(&water);
    let mut cache = WaterPlantCache::default();
    // Texels 8 m a side on the samples' lattice offset by half a cell: each centre lies on a
    // sample, so a texel reads that sample alone.
    let (w, h) = (40, 40);
    let mut texel_reed = vec![0u8; w * h];
    let mut texel_lily = vec![0u8; w * h];
    let origin = (30.0 * CELL_M - 1024.0 - 4.0, 40.0 * CELL_M - 1024.0 - 4.0);
    cache.fill_texels(
        &water,
        1,
        origin,
        CELL_M,
        (w, h),
        &mut texel_reed,
        &mut texel_lily,
    );
    for j in 0..h {
        for i in 0..w {
            assert_eq!(texel_reed[j * w + i], reed[(40 + j) * SIDE + 30 + i]);
        }
    }
    // Outside the world, nothing.
    let mut one = [7u8];
    let mut other = [7u8];
    cache.fill_texels(&water, 1, (-5000.0, 0.0), 8.0, (1, 1), &mut one, &mut other);
    assert_eq!((one[0], other[0]), (0, 0));
}
