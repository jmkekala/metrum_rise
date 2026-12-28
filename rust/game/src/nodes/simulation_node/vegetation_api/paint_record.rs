// SPDX-License-Identifier: GPL-3.0-or-later

//! The record of `PARCEL-11` round T3 on the 30k benchmark city (`docs/parcels.md` section
//! 19.23, bars T3-1 and T3-5): vegetation patch builds and crown-coverage builds from their
//! snapshots, as the background jobs build them, over a window of the city, unpainted and with
//! every block painted with houses; the products hashed. It reads only what the branch point
//! of the round already had, so the same file builds the control.

use super::land_cover::Coverage;
use super::world::VegetationPatchInputs;
use super::*;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Instant;

// Patches of 64 m, 16 by 16 of them: a kilometre square around the buildings' centre.
const PATCH_M: f32 = 64.0;
const SIDE: usize = 16;

// One pass over the window: the snapshots taken, then every patch's scatter (both layers) and
// crown coverage built sequentially from its snapshot. The milliseconds of the three parts, the
// products' hash and the plants placed.
fn pass(core: &mut SimCore, origins: &[Vector2]) -> ([f64; 3], u64, usize) {
    let t = Instant::now();
    let inputs: Vec<VegetationPatchInputs> = origins
        .iter()
        .map(|&origin| VegetationPatchInputs::take(core, origin, PATCH_M).expect("inputs"))
        .collect();
    let take_ms = t.elapsed().as_secs_f64() * 1000.0;
    let mut h = DefaultHasher::new();
    let mut plants = 0;
    let t = Instant::now();
    for (input, &origin) in inputs.iter().zip(origins) {
        let packed = decorative_tree_patch(input, origin, PATCH_M, true);
        plants += packed.len() / 6;
        for v in &packed {
            v.to_bits().hash(&mut h);
        }
    }
    let scatter_ms = t.elapsed().as_secs_f64() * 1000.0;
    let margin = STAND_RADIUS_TEXELS as f32 * land_cover::TEXEL_M;
    let t = Instant::now();
    for (input, &origin) in inputs.iter().zip(origins) {
        let cover = Coverage::build(
            input,
            origin - Vector2::splat(margin),
            PATCH_M + 2.0 * margin,
        );
        cover.stand_parts(STAND_RADIUS_TEXELS).0.hash(&mut h);
    }
    let cover_ms = t.elapsed().as_secs_f64() * 1000.0;
    ([take_ms, scatter_ms, cover_ms], h.finish(), plants)
}

// Median, least and greatest of each part over the samples, per patch.
fn report(name: &str, samples: &[[f64; 3]], hash: u64, plants: usize) {
    let n = (SIDE * SIDE) as f64;
    let parts = ["take", "scatter", "cover"].map(|part| part.to_string());
    let mut line = format!("RECORD {name}: hash {hash:016x}, plants {plants}; per patch ms");
    for (k, part) in parts.iter().enumerate() {
        let mut v: Vec<f64> = samples.iter().map(|s| s[k] / n).collect();
        v.sort_by(f64::total_cmp);
        line += &format!(
            ", {part} {:.4} ({:.4}, {:.4})",
            v[v.len() / 2],
            v[0],
            v[v.len() - 1]
        );
    }
    eprintln!("{line}");
}

/// Bars T3-1 and T3-5: the window's products and their cost, unpainted and painted. Release,
/// eight workers, run by hand:
/// `VEG_RECORD_SAMPLES=5 $TEST_BINARY ...vegetation_patch_record_on_the_benchmark_city --exact --ignored --nocapture`.
#[test]
#[ignore = "release record of PARCEL-11 round T3 on the 30k benchmark city"]
fn vegetation_patch_record_on_the_benchmark_city() {
    use crate::nodes::sim::core::PopulatedCity;
    use crate::simulation::parcels::book::ParcelBook;
    use crate::simulation::parcels::book::fixtures::inside_point;
    use crate::nodes::sim::city_tests::parcel_book::fixtures::fill;
    use crate::simulation::parcels::land_use::LandUse;
    use crate::simulation::parcels::frontage::LineValue;
    let samples: usize = std::env::var("VEG_RECORD_SAMPLES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(5);
    let t = Instant::now();
    let (mut core, _) = PopulatedCity::build(30_000).into_core();
    core.adopt_book_and_seal_take();
    let world = *core.parcels.world();
    core.parcels = ParcelBook::from_roads(world, &core.region_graph, &core.transit_network.roadbed);
    core.adopt_book_and_seal_take();
    core.transit_network
        .roadbed
        .compile_dirty(&core.region_graph);
    let buildings = &core.allocator.buildings;
    let centre = buildings
        .iter()
        .map(|b| Vector2::new(b.center_x, b.center_y))
        .sum::<Vector2>()
        / buildings.len().max(1) as f32;
    let corner = (centre / PATCH_M).floor() * PATCH_M - Vector2::splat(PATCH_M * SIDE as f32 / 2.0);
    let origins: Vec<Vector2> = (0..SIDE * SIDE)
        .map(|i| corner + Vector2::new((i % SIDE) as f32, (i / SIDE) as f32) * PATCH_M)
        .collect();
    eprintln!(
        "RECORD city: {} buildings, window from {corner:?}, {} patches of {PATCH_M} m, built in {:.1} s",
        core.allocator.buildings.len(),
        origins.len(),
        t.elapsed().as_secs_f64()
    );
    let run = |core: &mut SimCore, name: &str| {
        let (mut times, mut hash, mut plants) = (Vec::new(), None, 0);
        // one pass to warm the site index and the caches, not counted
        pass(core, &origins);
        for _ in 0..samples {
            let (ms, h, p) = pass(core, &origins);
            assert!(
                hash.is_none_or(|known| known == h),
                "a pass changed its products"
            );
            (hash, plants) = (Some(h), p);
            times.push(ms);
        }
        report(name, &times, hash.unwrap(), plants);
    };
    run(&mut core, "unpainted");
    // every block of the block maker with large land, as the store made them before round U4
    let world = *core.parcels.world();
    let blocks = crate::simulation::parcels::blocks::blocks_with_large_land(
        &core.region_graph,
        &core.transit_network.roadbed,
        &world,
    );
    let points: Vec<(f32, f32)> = (blocks.blocks.iter())
        .filter_map(inside_point)
        .map(|p| (p[0] as f32 / 1000.0, p[1] as f32 / 1000.0))
        .collect();
    let t = Instant::now();
    for &(x, z) in &points {
        fill(&mut core, LineValue::Land(LandUse::ResidentialLow), x, z);
    }
    eprintln!(
        "RECORD painted {} blocks of {} in {:.1} ms, {} paint chunks held",
        core.parcels.painted_block_count(),
        points.len(),
        t.elapsed().as_secs_f64() * 1000.0,
        core.parcels.raster().chunks().count()
    );
    run(&mut core, "painted");
}
