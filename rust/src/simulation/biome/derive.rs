// SPDX-License-Identifier: GPL-3.0-or-later

//! Resolves a world's [`BiomeMap`] from its authored biomes, terrain and water (`VEG-53`).
//!
//! Runs once when a world is created or loaded from a world definition, never per frame or
//! tick; the result is saved, so later terrain edits do not move it. Precedence per sample:
//!
//! 1. under water (baseline depth above [`WET_DEPTH_M`]): [`Biome::Water`];
//! 2. a class the biome brush painted ([`BIOME_PAINTED`](super::BIOME_PAINTED));
//! 3. the shore band, land within [`SHORE_BAND_M`] of water and at most [`SHORE_RISE_M`] above
//!    its level: [`Biome::Lakeshore`], unless the authored class is a mire or a meadow (open
//!    grassland keeps its grass to the water, where the shore's sedge-and-willow floor drew a
//!    dark belt between the meadow and the lake);
//! 4. the authored class, where the world definition has one;
//! 5. terrain rules from slope and local relief (the sample's height above the mean within
//!    [`RELIEF_RADIUS_M`]). On a world with surveyed biomes every mire, field and meadow is
//!    already authored (the topographic database maps them all), so a gap there is forest
//!    whose site type the rules choose. On a world without them, ground outside the generated
//!    tree stands is meadow and flat hollows are mire.
//!
//! A world is surveyed when its definition holds an open-data class; painting alone does not
//! make one. A world with surveyed biomes takes its forest and open land from the map
//! ([`LandCover::Surveyed`]); one without keeps the stand field's ([`LandCover::StandField`]).
//!
//! The exposed bedrock ([`super::bedrock`]) is derived from the same buffers and the resolved
//! classes once they stand.
//!
//! Cost: O(samples x (relief window side + shore band)), all passes parallel over rows with
//! Rayon, and a few dense row-major buffers of the world's sample count (about 5.3 million on
//! the shipped Kuopio) that live only for the call. Every sample's value depends only on fixed
//! inputs, so the result does not depend on scheduling.

use super::bedrock::{ExposureInputs, exposure_dense};
use super::{AuthoredBiomes, BIOME_COUNT, Biome, BiomeMap, LandCover, decode_authored};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::vegetation::{VegetationGenerator, value_noise};
use crate::simulation::water::WaterSystem;
use rayon::prelude::*;

/// Baseline water depth above which a sample is under water, in metres: the water system's
/// own visibility threshold.
const WET_DEPTH_M: f32 = 0.001;
/// Width of the shore band measured from the nearest water sample, in metres.
const SHORE_BAND_M: f32 = 16.0;
/// Highest a shore sample may stand above the water beside it, in metres: a low bank is shore,
/// a cliff above the lake is not.
const SHORE_RISE_M: f32 = 2.0;
/// Radius of the window whose mean height local relief is measured against, in metres.
const RELIEF_RADIUS_M: f32 = 48.0;
/// Rise over run at and above which ground is bedrock (about 35 degrees).
const ROCK_SLOPE: f32 = 0.7;
/// Relief above which a hilltop with some slope is bedrock, in metres.
const ROCK_RELIEF_M: f32 = 6.0;
/// Slope a bedrock hilltop must have at least; a flat raised plateau keeps its soil.
const ROCK_RELIEF_MIN_SLOPE: f32 = 0.2;
/// Relief above which forest is dry heath (upper slopes and ridges), in metres.
const DRY_RELIEF_M: f32 = 2.5;
/// Relief below which forest is herb-rich (lower slopes and hollows), in metres.
const HERB_RELIEF_M: f32 = -2.0;
/// Below this slope and relief, ground on a world without surveyed biomes is mire.
const MIRE_MAX_SLOPE: f32 = 0.02;
const MIRE_MAX_RELIEF_M: f32 = -0.75;
/// Wavelength of the noise choosing spruce or pine mire in a generated stand, in metres.
const MIRE_KIND_WAVELENGTH_M: f32 = 160.0;
const MIRE_KIND_SALT: u32 = 0xb10e_0001;

/// Resolves every sample of the world's biome map; see the module docs for the rules. The
/// returned map is at revision 0; the caller stamps it.
pub(crate) fn resolve_biome_map(
    config: &WorldConfig,
    terrain: &TerrainSystem,
    water: &WaterSystem,
    vegetation: &VegetationGenerator,
    authored: &AuthoredBiomes,
) -> BiomeMap {
    let authored_dense = authored.clone_dense();
    // Open data stores plain class ids; painting and gaps leave none.
    let surveyed = authored_dense
        .iter()
        .any(|&byte| usize::from(byte & !super::ROCK_MASK) < BIOME_COUNT);
    let land_cover = if surveyed {
        LandCover::Surveyed
    } else {
        LandCover::StandField
    };
    let mut map = BiomeMap::from_world_config(config).with_land_cover(land_cover);
    let (width, height) = map.grid_dimensions();
    let heights = terrain.clone_source_dense();
    let depths = water.clone_baseline_depth_dense();
    let (origin_x, origin_z) = map.origin();
    let grid = Grid {
        width,
        height,
        cell_m: map.cell_m(),
        origin_x,
        origin_z,
    };
    let classes = resolve_classes(
        &grid,
        &heights,
        &depths,
        &authored_dense,
        surveyed,
        vegetation,
    );
    map.replace_from_dense(&classes)
        .expect("resolved biome classes are valid ids");
    let exposure = exposure_dense(&ExposureInputs {
        width,
        height,
        cell_m: grid.cell_m,
        origin: (origin_x, origin_z),
        heights: &heights,
        depths: &depths,
        classes: &classes,
        seed: vegetation.config.seed,
    });
    map.replace_exposure_from_dense(&exposure)
        .expect("exposure covers the biome lattice");
    map
}

// The sample lattice the dense buffers are laid out on.
struct Grid {
    width: usize,
    height: usize,
    cell_m: f32,
    origin_x: f32,
    origin_z: f32,
}

// The rules on dense row-major buffers; `authored` holds `BIOME_UNKNOWN` for gaps and painted
// classes flagged `BIOME_PAINTED`.
fn resolve_classes(
    grid: &Grid,
    heights: &[f32],
    depths: &[f32],
    authored: &[u8],
    surveyed: bool,
    vegetation: &VegetationGenerator,
) -> Vec<u8> {
    let (w, h) = (grid.width, grid.height);
    assert!(heights.len() == w * h && depths.len() == w * h && authored.len() == w * h);
    // Loads and world creation run on the main thread, outside any pool (CODE-17).
    crate::thread_pools::install(|| {
        // The ground the rules see: the water surface over water, so a lake bed's slope does not
        // reach the shore's relief.
        let surface: Vec<f32> = heights
            .par_iter()
            .zip(depths.par_iter())
            .map(|(&ground, &depth)| ground + depth.max(0.0))
            .collect();
        let shore_level = shore_levels(grid, &surface, depths);
        let mean = window_mean(grid, &surface, radius_samples(RELIEF_RADIUS_M, grid.cell_m));
        let mire_kind_salt = MIRE_KIND_SALT ^ vegetation.config.seed;

        let mut classes = vec![0u8; w * h];
        classes.par_chunks_mut(w).enumerate().for_each(|(z, row)| {
            for (x, out) in row.iter_mut().enumerate() {
                let i = z * w + x;
                let rock = super::rock_bits(authored[i]);
                let authored = decode_authored(authored[i]);
                let authored_class = authored.map(|(class, _)| class);
                let biome = if depths[i] > WET_DEPTH_M {
                    Biome::Water
                } else if let Some((class, true)) = authored {
                    class
                } else if shore_level[i].is_finite()
                    && surface[i] <= shore_level[i] + SHORE_RISE_M
                    && !authored_class
                        .is_some_and(|class| class.is_mire() || class == Biome::Meadow)
                {
                    Biome::Lakeshore
                } else if let Some(class) = authored_class {
                    class
                } else {
                    let slope = slope_at(grid, &surface, x, z);
                    let relief = surface[i] - mean[i];
                    let world_x = grid.origin_x + x as f32 * grid.cell_m;
                    let world_z = grid.origin_z + z as f32 * grid.cell_m;
                    rule_class(
                        slope,
                        relief,
                        surveyed,
                        || vegetation.in_stand(world_x, world_z),
                        || {
                            value_noise(
                                world_x / MIRE_KIND_WAVELENGTH_M,
                                world_z / MIRE_KIND_WAVELENGTH_M,
                                mire_kind_salt,
                            ) < 0.5
                        },
                    )
                };
                *out = drawn_class(biome) as u8 | rock;
            }
        });
        classes
    })
}

// The class a world is created with. Dry heath and esker are parked: their pale lichen and sand
// floor drew cream patches through continuous forest that no reference view of Kuopio shows,
// so a new world grows mesic forest on that ground until they read right. The authored layer
// keeps them, and the biome brush can still paint them.
fn drawn_class(biome: Biome) -> Biome {
    match biome {
        Biome::DryHeathForest | Biome::Esker => Biome::MesicForest,
        other => other,
    }
}

// The terrain rules for a sample no source classified. `in_stand` and `spruce` are evaluated
// only when the rule needs them.
fn rule_class(
    slope: f32,
    relief: f32,
    surveyed: bool,
    in_stand: impl FnOnce() -> bool,
    spruce: impl FnOnce() -> bool,
) -> Biome {
    if slope >= ROCK_SLOPE || (relief >= ROCK_RELIEF_M && slope >= ROCK_RELIEF_MIN_SLOPE) {
        return Biome::RockyForest;
    }
    if !surveyed {
        let hollow = slope < MIRE_MAX_SLOPE && relief < MIRE_MAX_RELIEF_M;
        let stand = in_stand();
        if hollow {
            return match (stand, spruce()) {
                (false, _) => Biome::OpenMire,
                (true, true) => Biome::SpruceMire,
                (true, false) => Biome::PineMire,
            };
        }
        if !stand {
            return Biome::Meadow;
        }
    }
    if relief >= DRY_RELIEF_M {
        Biome::DryHeathForest
    } else if relief <= HERB_RELIEF_M {
        Biome::HerbRichForest
    } else {
        Biome::MesicForest
    }
}

fn radius_samples(radius_m: f32, cell_m: f32) -> usize {
    (radius_m / cell_m.max(f32::EPSILON)).round().max(1.0) as usize
}

// Rise over run from central differences, one-sided at the grid edge.
fn slope_at(grid: &Grid, surface: &[f32], x: usize, z: usize) -> f32 {
    let w = grid.width;
    let (xl, xr) = (x.saturating_sub(1), (x + 1).min(w - 1));
    let (zu, zd) = (z.saturating_sub(1), (z + 1).min(grid.height - 1));
    let dx = if xr > xl {
        (surface[z * w + xr] - surface[z * w + xl]) / ((xr - xl) as f32 * grid.cell_m)
    } else {
        0.0
    };
    let dz = if zd > zu {
        (surface[zd * w + x] - surface[zu * w + x]) / ((zd - zu) as f32 * grid.cell_m)
    } else {
        0.0
    };
    (dx * dx + dz * dz).sqrt()
}

// For every land sample within the shore band, the lowest water level among the water samples
// it reaches in the fewest 8-neighbour steps; `INFINITY` elsewhere and NaN never. Water samples
// carry their own level. One parallel dilation pass per band sample.
fn shore_levels(grid: &Grid, surface: &[f32], depths: &[f32]) -> Vec<f32> {
    let (w, h) = (grid.width, grid.height);
    crate::thread_pools::install(|| {
        let mut level: Vec<f32> = surface
            .par_iter()
            .zip(depths.par_iter())
            .map(|(&s, &d)| if d > WET_DEPTH_M { s } else { f32::INFINITY })
            .collect();
        for _ in 0..radius_samples(SHORE_BAND_M, grid.cell_m) {
            let previous = level.clone();
            level.par_chunks_mut(w).enumerate().for_each(|(z, row)| {
                for (x, out) in row.iter_mut().enumerate() {
                    if out.is_finite() {
                        continue;
                    }
                    let mut lowest = f32::INFINITY;
                    for nz in z.saturating_sub(1)..=(z + 1).min(h - 1) {
                        for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                            lowest = lowest.min(previous[nz * w + nx]);
                        }
                    }
                    *out = lowest;
                }
            });
        }
        level
    })
}

// Mean of `values` over the (2r+1)^2 window around each sample, clipped to the grid: a
// horizontal then a vertical window sum, each parallel over rows, in a fixed order.
fn window_mean(grid: &Grid, values: &[f32], radius: usize) -> Vec<f32> {
    let (w, h) = (grid.width, grid.height);
    crate::thread_pools::install(|| {
        let mut horizontal = vec![0.0f32; w * h];
        horizontal
            .par_chunks_mut(w)
            .enumerate()
            .for_each(|(z, row)| {
                let source = &values[z * w..(z + 1) * w];
                for (x, out) in row.iter_mut().enumerate() {
                    let (lo, hi) = (x.saturating_sub(radius), (x + radius).min(w - 1));
                    *out = source[lo..=hi].iter().sum();
                }
            });
        let mut mean = vec![0.0f32; w * h];
        mean.par_chunks_mut(w).enumerate().for_each(|(z, row)| {
            let (lo, hi) = (z.saturating_sub(radius), (z + radius).min(h - 1));
            for nz in lo..=hi {
                for (out, &value) in row.iter_mut().zip(&horizontal[nz * w..(nz + 1) * w]) {
                    *out += value;
                }
            }
            let rows = (hi - lo + 1) as f32;
            for (x, out) in row.iter_mut().enumerate() {
                let columns = ((x + radius).min(w - 1) - x.saturating_sub(radius) + 1) as f32;
                *out /= rows * columns;
            }
        });
        mean
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::biome::BIOME_UNKNOWN;
    use crate::simulation::vegetation::VegetationConfig;

    fn grid(w: usize, h: usize) -> Grid {
        Grid {
            width: w,
            height: h,
            cell_m: 8.0,
            origin_x: 0.0,
            origin_z: 0.0,
        }
    }

    fn generator(enabled: bool, coverage: f32) -> VegetationGenerator {
        VegetationGenerator::resolve(
            VegetationConfig {
                enabled,
                coverage,
                ..Default::default()
            },
            &WorldConfig::new(512.0, 512.0, 40.0, 10.0),
        )
    }

    // A 32 x 32 world: a lake in the west columns at 100 m, land rising east from 100.5 m.
    fn lake_world() -> (Grid, Vec<f32>, Vec<f32>) {
        let (w, h) = (32, 32);
        let mut heights = vec![0.0; w * h];
        let mut depths = vec![0.0; w * h];
        for z in 0..h {
            for x in 0..w {
                let i = z * w + x;
                if x < 8 {
                    heights[i] = 96.0;
                    depths[i] = 4.0;
                } else {
                    heights[i] = 100.5 + (x - 8) as f32 * 0.5;
                }
            }
        }
        (grid(w, h), heights, depths)
    }

    #[test]
    fn biome_water_and_shore_take_precedence_except_over_mires_and_meadows() {
        let (grid, heights, depths) = lake_world();
        let w = grid.width;
        let mut authored = vec![BIOME_UNKNOWN; w * grid.height];
        // Row 0 authored meadow across, row 1 authored open mire across.
        for x in 0..w {
            authored[x] = Biome::Meadow as u8;
            authored[w + x] = Biome::OpenMire as u8;
        }
        let classes = resolve_classes(
            &grid,
            &heights,
            &depths,
            &authored,
            true,
            &generator(true, 1.0),
        );
        let at = |x: usize, z: usize| Biome::from_id(classes[z * w + x]).unwrap();
        for z in 0..grid.height {
            assert_eq!(at(0, z), Biome::Water);
            assert_eq!(at(7, z), Biome::Water);
        }
        // Two samples (16 m) of low bank are shore; the third is beyond the band.
        assert_eq!(at(8, 5), Biome::Lakeshore);
        assert_eq!(at(9, 5), Biome::Lakeshore);
        assert_ne!(at(10, 5), Biome::Lakeshore);
        assert_eq!(at(8, 0), Biome::Meadow);
        assert_eq!(at(20, 0), Biome::Meadow);
        assert_eq!(at(8, 1), Biome::OpenMire);
        assert_eq!(at(20, 1), Biome::OpenMire);
    }

    #[test]
    fn biome_shore_band_needs_a_low_bank() {
        let (grid, mut heights, depths) = lake_world();
        let w = grid.width;
        // Raise row 10's bank 3 m above the lake: a cliff, not a shore.
        for x in 8..w {
            heights[10 * w + x] += 3.0;
        }
        let authored = vec![BIOME_UNKNOWN; w * grid.height];
        let classes = resolve_classes(
            &grid,
            &heights,
            &depths,
            &authored,
            true,
            &generator(true, 1.0),
        );
        assert_eq!(classes[10 * w + 8], Biome::MesicForest as u8);
        assert_eq!(classes[20 * w + 8], Biome::Lakeshore as u8);
    }

    #[test]
    fn biome_resolution_parks_dry_heath_and_esker() {
        assert_eq!(drawn_class(Biome::DryHeathForest), Biome::MesicForest);
        assert_eq!(drawn_class(Biome::Esker), Biome::MesicForest);
        for biome in Biome::ALL {
            if !matches!(biome, Biome::DryHeathForest | Biome::Esker) {
                assert_eq!(drawn_class(biome), biome);
            }
        }
    }

    #[test]
    fn biome_rules_follow_slope_relief_and_survey() {
        let stand = || true;
        let open = || false;
        let spruce = || true;
        assert_eq!(
            rule_class(0.8, 0.0, true, stand, spruce),
            Biome::RockyForest
        );
        assert_eq!(
            rule_class(0.3, 7.0, true, stand, spruce),
            Biome::RockyForest
        );
        assert_eq!(
            rule_class(0.05, 7.0, true, stand, spruce),
            Biome::DryHeathForest
        );
        assert_eq!(
            rule_class(0.1, 3.0, true, stand, spruce),
            Biome::DryHeathForest
        );
        assert_eq!(
            rule_class(0.1, -3.0, true, stand, spruce),
            Biome::HerbRichForest
        );
        assert_eq!(
            rule_class(0.1, 0.0, true, stand, spruce),
            Biome::MesicForest
        );
        // Surveyed worlds author every mire and meadow: a gap is forest even off-stand.
        assert_eq!(
            rule_class(0.0, -1.0, true, open, spruce),
            Biome::MesicForest
        );
        assert_eq!(rule_class(0.0, -1.0, false, open, spruce), Biome::OpenMire);
        assert_eq!(
            rule_class(0.0, -1.0, false, stand, spruce),
            Biome::SpruceMire
        );
        assert_eq!(
            rule_class(0.0, -1.0, false, stand, || false),
            Biome::PineMire
        );
        assert_eq!(rule_class(0.1, 0.0, false, open, spruce), Biome::Meadow);
        assert_eq!(
            rule_class(0.1, 0.0, false, stand, spruce),
            Biome::MesicForest
        );
    }

    #[test]
    fn biome_window_mean_matches_a_direct_sum() {
        let g = grid(13, 9);
        let values: Vec<f32> = (0..13 * 9).map(|i| ((i * 37) % 11) as f32).collect();
        let mean = window_mean(&g, &values, 2);
        for z in 0..9usize {
            for x in 0..13usize {
                let mut sum = 0.0;
                let mut count = 0.0;
                for nz in z.saturating_sub(2)..=(z + 2).min(8) {
                    for nx in x.saturating_sub(2)..=(x + 2).min(12) {
                        sum += values[nz * 13 + nx];
                        count += 1.0;
                    }
                }
                assert!((mean[z * 13 + x] - sum / count).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn biome_resolution_is_deterministic() {
        let (grid, heights, depths) = lake_world();
        let authored = vec![BIOME_UNKNOWN; grid.width * grid.height];
        let veg = generator(true, 0.5);
        let a = resolve_classes(&grid, &heights, &depths, &authored, false, &veg);
        let b = resolve_classes(&grid, &heights, &depths, &authored, false, &veg);
        assert_eq!(a, b);
    }
}
