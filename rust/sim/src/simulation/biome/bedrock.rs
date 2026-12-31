// SPDX-License-Identifier: GPL-3.0-or-later

//! Exposed bedrock: how much of the ground at each terrain sample is bare granite (`VEG-48`).
//!
//! A continuous byte per sample (0 none, 255 bare rock), derived from the source terrain, the
//! baseline water, the resolved biome classes and the vegetation seed, never from what grows:
//! clearing or planting trees leaves it. Rocky forest is a growing site with thin soil whose
//! crowns break through; granite also comes out on steep or exposed shores and small islets
//! whatever their class, while a flat meadow beach keeps its grass. Three sources, the largest
//! wins:
//!
//! - inland: rocky forest's share of the 3 x 3 samples around, times a score of elongated noise,
//!   convexity (height above the mean of four samples 16 m away) and grade;
//! - faces: grade from 0.75 to 1.3 on mineral ground;
//! - shore and islet: within about 16 m of water and a few metres above it, on a rising bank
//!   (from the water to the sample, or on from it up its steepest neighbour), a convex point or
//!   ground the water nearly surrounds.
//!
//! A wet sample takes the largest value of its dry neighbours, so the bilinear field reaches the
//! drawn waterline instead of fading out a sample before it; open water stays 0.
//!
//! Every sample depends only on inputs within [`EXPOSURE_REACH_M`], so a window rebuilt with
//! that much margin equals the whole-world build bitwise. Cost: O(samples x 50) reads near water,
//! O(samples x 15) away from it, parallel over rows; no per-frame or per-tick work.

use super::{Biome, BiomeMap};
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::vegetation::value_noise;
use crate::simulation::water::WaterSystem;
use rayon::prelude::*;

/// Baseline depth above which a sample is under water, metres: [`super::derive`]'s.
const WET_DEPTH_M: f32 = 0.001;
/// Distance over which grade is measured (the central difference spans it), metres.
const GRADE_SPAN_M: f32 = 16.0;
/// Distance of the four samples convexity is measured against, and of the near ring of water
/// openness, metres.
const NEAR_RING_M: f32 = 16.0;
/// Far ring of water openness, metres.
const FAR_RING_M: f32 = 32.0;
/// Fixed rotation of the noise axes from the world's, radians: the outcrops run along it.
const GRAIN_ANGLE: f32 = 0.52;
const NOISE_SALT_A: u32 = 0x6772_6e31;
const NOISE_SALT_B: u32 = 0x6772_6e32;

/// How far a sample's exposure reads its inputs, metres: the far openness ring, a sample for
/// the rocky share and a sample for the waterline dilation. A local rebuild margins its window
/// by this much.
pub(crate) const EXPOSURE_REACH_M: f32 = FAR_RING_M + 16.0;

/// The dense row-major inputs of a rectangular window of samples, and the world position of its
/// first sample.
pub(crate) struct ExposureInputs<'a> {
    /// Samples across X.
    pub width: usize,
    /// Samples across Z.
    pub height: usize,
    /// Sample spacing, metres.
    pub cell_m: f32,
    /// World position of the window's sample (0, 0).
    pub origin: (f32, f32),
    /// Source ground heights.
    pub heights: &'a [f32],
    /// Baseline water depths.
    pub depths: &'a [f32],
    /// Resolved class ids.
    pub classes: &'a [u8],
    /// The vegetation seed.
    pub seed: u32,
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn steps(metres: f32, cell_m: f32) -> isize {
    ((metres / cell_m).round() as isize).max(1)
}

// Eight compass directions, as sample offsets of unit steps.
const DIRECTIONS: [(isize, isize); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];

impl ExposureInputs<'_> {
    #[inline]
    fn index(&self, x: isize, z: isize) -> usize {
        let x = x.clamp(0, self.width as isize - 1) as usize;
        let z = z.clamp(0, self.height as isize - 1) as usize;
        z * self.width + x
    }

    #[inline]
    fn wet(&self, x: isize, z: isize) -> bool {
        self.depths[self.index(x, z)] > WET_DEPTH_M
    }

    // The ground the rules see: the water surface over water, so a lake bed's slope does not
    // reach the shore.
    #[inline]
    fn surface(&self, x: isize, z: isize) -> f32 {
        let i = self.index(x, z);
        self.heights[i] + self.depths[i].max(0.0)
    }

    #[inline]
    fn rocky(&self, x: isize, z: isize) -> bool {
        self.classes[self.index(x, z)] & !super::ROCK_MASK == Biome::RockyForest as u8
    }

    // Per sample of the window whether `holds` answers for one within `reach` samples of it on
    // either axis, row-major; `None` when it answers for none. Two passes, along the rows and across
    // them: `O(samples)` and `O(samples x reach)` bytes.
    fn within(&self, reach: usize, holds: impl Fn(usize) -> bool + Sync) -> Option<Vec<bool>> {
        crate::thread_pools::install(|| {
            let width = self.width;
            let mut along = vec![false; width * self.height];
            let found = (along.par_chunks_mut(width).enumerate())
                .map(|(z, out)| {
                    let mut found = false;
                    for x in (0..width).filter(|&x| holds(z * width + x)) {
                        out[x.saturating_sub(reach)..(x + reach + 1).min(width)].fill(true);
                        found = true;
                    }
                    found
                })
                .reduce(|| false, |a, b| a | b);
            if !found {
                return None;
            }
            let mut near = vec![false; width * self.height];
            near.par_chunks_mut(width).enumerate().for_each(|(z, out)| {
                let rows = z.saturating_sub(reach)..(z + reach + 1).min(self.height);
                for row in along[rows.start * width..rows.end * width].chunks_exact(width) {
                    for (out, &held) in out.iter_mut().zip(row) {
                        *out |= held;
                    }
                }
            });
            Some(near)
        })
    }

    // [`Self::land`]'s `near`: for each sample whether water lies in the near box round it, and
    // whether rocky forest lies in the 3 x 3 samples round it.
    fn near(&self) -> [Option<Vec<bool>>; 2] {
        let near = steps(NEAR_RING_M, self.cell_m) as usize;
        [
            self.within(near, |i| self.depths[i] > WET_DEPTH_M),
            self.within(1, |i| self.classes[i] & !super::ROCK_MASK == Biome::RockyForest as u8),
        ]
    }

    // Exposure of one dry sample, 0..1; `near` are [`Self::near`]'s answers for it.
    fn land(&self, x: isize, z: isize, [wet_near, rocky_near]: [bool; 2]) -> f32 {
        let sample = self.classes[self.index(x, z)];
        match super::rock_bits(sample) {
            super::ROCK_ADD => return 1.0,
            super::ROCK_ERASE => return 0.0,
            _ => {}
        }
        let class = Biome::from_id(sample & !super::ROCK_MASK).unwrap_or(Biome::MesicForest);
        if class.is_mire() || class == Biome::Water {
            return 0.0;
        }
        let cell = self.cell_m;
        let grade_step = steps(GRADE_SPAN_M * 0.5, cell);
        let run = 2.0 * grade_step as f32 * cell;
        let dx = (self.surface(x + grade_step, z) - self.surface(x - grade_step, z)) / run;
        let dz = (self.surface(x, z + grade_step) - self.surface(x, z - grade_step)) / run;
        let grade = (dx * dx + dz * dz).sqrt();
        let face = smoothstep(0.75, 1.30, grade);
        // Without rocky forest around there is no inland rock, and without water no shore or islet:
        // the noise and the shape of the ground decide nothing, and a face alone is left.
        if !rocky_near && !wet_near {
            return match class {
                Biome::Beach | Biome::Meadow | Biome::Lawn | Biome::KeptLawn => 0.0,
                _ => face,
            };
        }
        let near = steps(NEAR_RING_M, cell);
        let far = steps(FAR_RING_M, cell);
        let here = self.surface(x, z);
        let ring = self.surface(x + near, z)
            + self.surface(x - near, z)
            + self.surface(x, z + near)
            + self.surface(x, z - near);
        let convexity = here - ring * 0.25;
        let mut rocky = 0u32;
        for j in -1..=1 {
            for k in -1..=1 {
                rocky += u32::from(self.rocky(x + k, z + j));
            }
        }
        let rocky = rocky as f32 / 9.0;
        let (world_x, world_z) = (
            self.origin.0 + x as f32 * cell,
            self.origin.1 + z as f32 * cell,
        );
        let (sin, cos) = GRAIN_ANGLE.sin_cos();
        let (u, v) = (world_x * cos + world_z * sin, world_z * cos - world_x * sin);
        let noise = 0.70 * value_noise(u / 36.0, v / 14.0, self.seed ^ NOISE_SALT_A)
            + 0.30 * value_noise(u / 13.0, v / 9.0, self.seed ^ NOISE_SALT_B);

        let score = 0.46 * noise
            + 0.32 * smoothstep(0.20, 1.60, convexity)
            + 0.22 * smoothstep(0.10, 0.38, grade);
        // A flat rocky heath has no convexity or grade. Let the strongest
        // elongated ribs break through there, without lifting the whole biome.
        let flat = smoothstep(0.56, 0.80, noise)
            * (1.0 - smoothstep(0.03, 0.13, grade))
            * smoothstep(-0.75, -0.05, convexity);
        let inland = rocky * smoothstep(0.30, 0.56, score).max(flat);

        // The nearest wet sample in the near box: its distance and its water level. Ties go to
        // the lower level, then the first in row-major order.
        let mut nearest: Option<(f32, f32)> = None;
        let reach = if wet_near { near } else { -1 };
        for j in -reach..=reach {
            for k in -reach..=reach {
                if !self.wet(x + k, z + j) {
                    continue;
                }
                let distance = ((k * k + j * j) as f32).sqrt() * cell;
                let level = self.surface(x + k, z + j);
                if nearest.is_none_or(|(d, l)| distance < d || (distance == d && level < l)) {
                    nearest = Some((distance, level));
                }
            }
        }
        let (shore, islet) = match nearest {
            None => (0.0, 0.0),
            Some((distance, level)) => {
                let mut wet = 0u32;
                for (dx, dz) in DIRECTIONS {
                    wet += 2 * u32::from(self.wet(x + dx * near, z + dz * near));
                    wet += u32::from(self.wet(x + dx * far, z + dz * far));
                }
                let openness = wet as f32 / 24.0;
                let above = (here - level).max(0.0);
                // The bank's rise: from the water to here, or on from here up the steepest dry
                // neighbour (a bank's own waterline sample stands at the water's level).
                let mut rise = above / distance.max(cell);
                for (dx, dz) in DIRECTIONS {
                    if !self.wet(x + dx, z + dz) {
                        let run = if dx != 0 && dz != 0 {
                            cell * std::f32::consts::SQRT_2
                        } else {
                            cell
                        };
                        rise = rise.max((self.surface(x + dx, z + dz) - here) / run);
                    }
                }
                let bank = smoothstep(0.10, 0.28, rise);
                let near_water = 1.0 - smoothstep(5.0, 19.0, distance);
                let low_bank = 1.0 - smoothstep(2.5, 5.5, above);
                let point = smoothstep(0.42, 0.72, openness);
                let open_water = smoothstep(0.22, 0.50, openness);
                let shape = bank
                    .max(point * smoothstep(0.10, 0.85, convexity))
                    .max(0.80 * rocky);
                // Gated by the grain noise, so about half a bank's length shows rock in runs of
                // 15-35 m: most of Kuopio's forest shores rise past the bank ramp, and the
                // design's `0.80 + 0.20 N` drew every one with the same pale band, a beach
                // round every island.
                let shore = near_water
                    * low_bank
                    * shape
                    * (0.25 + 0.75 * open_water)
                    * smoothstep(0.30, 0.62, noise);
                let islet = smoothstep(0.60, 0.86, openness)
                    * (1.0 - smoothstep(2.0, 5.0, above))
                    * rocky.max(smoothstep(0.15, 0.90, convexity)).max(bank);
                (shore, islet)
            }
        };

        match class {
            // Sand covers the rock.
            Biome::Beach => 0.0,
            // Open grassland shows rock only where a bank or a point carries it to the water.
            Biome::Meadow | Biome::Lawn | Biome::KeptLawn => shore.max(islet),
            // Sorted gravel: half the shore, and real faces.
            Biome::Esker => (0.5 * shore).max(face),
            _ => inland.max(face).max(shore).max(islet),
        }
    }

    /// Exposure bytes of the samples `x0..x1` x `z0..z1` of the window, row-major. O(samples x
    /// 50) at most, parallel over rows in the extension's pool: loads, world creation and edits call it
    /// from the main thread (CODE-17).
    pub(crate) fn bytes(&self, (x0, x1): (usize, usize), (z0, z1): (usize, usize)) -> Vec<u8> {
        crate::thread_pools::install(|| {
            let span = x1 - x0;
            // The dry samples' values first, with a sample's margin for the waterline dilation.
            let (mx0, mz0) = (x0.saturating_sub(1), z0.saturating_sub(1));
            let (mx1, mz1) = ((x1 + 1).min(self.width), (z1 + 1).min(self.height));
            let mwidth = mx1 - mx0;
            let near = self.near();
            let mut land = vec![0.0f32; mwidth * (mz1 - mz0)];
            land.par_chunks_mut(mwidth)
                .enumerate()
                .for_each(|(row, out)| {
                    let z = (mz0 + row) as isize;
                    for (col, value) in out.iter_mut().enumerate() {
                        let x = (mx0 + col) as isize;
                        if !self.wet(x, z) {
                            let i = self.index(x, z);
                            let near = near.each_ref().map(|n| n.as_ref().is_some_and(|n| n[i]));
                            *value = self.land(x, z, near);
                        }
                    }
                });
            let at = |x: isize, z: isize| {
                let col = x.clamp(mx0 as isize, mx1 as isize - 1) as usize - mx0;
                let row = z.clamp(mz0 as isize, mz1 as isize - 1) as usize - mz0;
                land[row * mwidth + col]
            };
            let mut out = vec![0u8; span * (z1 - z0)];
            out.par_chunks_mut(span.max(1))
                .enumerate()
                .for_each(|(row, bytes)| {
                    let z = (z0 + row) as isize;
                    for (col, byte) in bytes.iter_mut().enumerate() {
                        let x = (x0 + col) as isize;
                        let value = if self.wet(x, z) {
                            let mut best = 0.0f32;
                            for (dx, dz) in DIRECTIONS {
                                if !self.wet(x + dx, z + dz) {
                                    best = best.max(at(x + dx, z + dz));
                                }
                            }
                            best
                        } else {
                            at(x, z)
                        };
                        *byte = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
                    }
                });
            out
        })
    }
}

/// Every sample's exposure, row-major, from whole-world dense inputs.
pub(crate) fn exposure_dense(inputs: &ExposureInputs<'_>) -> Vec<u8> {
    inputs.bytes((0, inputs.width), (0, inputs.height))
}

/// Rebuilds the map's exposure from the current source terrain, baseline water and classes.
/// O(samples x 50), parallel.
pub fn rebuild_all(
    map: &mut BiomeMap,
    terrain: &TerrainSystem,
    water: &WaterSystem,
    seed: u32,
) {
    let (width, height) = map.grid_dimensions();
    let heights = terrain.clone_source_dense();
    let depths = water.clone_baseline_depth_dense();
    let classes = map.packed_dense();
    let inputs = ExposureInputs {
        width,
        height,
        cell_m: map.cell_m(),
        origin: map.origin(),
        heights: &heights,
        depths: &depths,
        classes: &classes,
        seed,
    };
    let bytes = exposure_dense(&inputs);
    map.replace_exposure_from_dense(&bytes)
        .expect("exposure covers the biome lattice");
}

/// Rebuilds the exposure of the samples whose inputs a change to the samples `x0..=x1` x
/// `z0..=z1` reached, from the current terrain, water and classes, and returns the world
/// rectangle `[min_x, min_z, max_x, max_z]` of samples it wrote, or `None` when none changed.
/// O(window samples x 50), no work outside the window.
pub fn rebuild_around(
    map: &mut BiomeMap,
    terrain: &TerrainSystem,
    water: &WaterSystem,
    seed: u32,
    (x0, x1): (usize, usize),
    (z0, z1): (usize, usize),
) -> Option<[f32; 4]> {
    let (width, height) = map.grid_dimensions();
    let reach = (EXPOSURE_REACH_M / map.cell_m()).ceil() as usize;
    // The outputs the change reached, and the inputs they read.
    let (ox0, oz0) = (x0.saturating_sub(reach), z0.saturating_sub(reach));
    let (ox1, oz1) = ((x1 + reach + 1).min(width), (z1 + reach + 1).min(height));
    let (ix0, iz0) = (ox0.saturating_sub(reach), oz0.saturating_sub(reach));
    let (ix1, iz1) = ((ox1 + reach).min(width), (oz1 + reach).min(height));
    let (iw, ih) = (ix1 - ix0, iz1 - iz0);
    let mut heights = Vec::with_capacity(iw * ih);
    let mut depths = Vec::with_capacity(iw * ih);
    let mut classes = Vec::with_capacity(iw * ih);
    let depth_grid = water.baseline_depth_grid();
    for z in iz0..iz1 {
        for x in ix0..ix1 {
            heights.push(terrain.get_height(x, z));
            depths.push(depth_grid.get(x, z));
            classes.push(map.packed_at(x, z));
        }
    }
    let (origin_x, origin_z) = map.sample_position(ix0, iz0);
    let inputs = ExposureInputs {
        width: iw,
        height: ih,
        cell_m: map.cell_m(),
        origin: (origin_x, origin_z),
        heights: &heights,
        depths: &depths,
        classes: &classes,
        seed,
    };
    let bytes = inputs.bytes((ox0 - ix0, ox1 - ix0), (oz0 - iz0, oz1 - iz0));
    map.write_exposure_rect((ox0, oz0), ox1 - ox0, &bytes)
}

#[cfg(test)]
#[path = "bedrock_tests.rs"]
mod tests;
