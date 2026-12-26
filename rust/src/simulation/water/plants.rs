// SPDX-License-Identifier: GPL-3.0-or-later

//! Where the shore's water plants grow (`VEG-47`): a reed-bed and a lily-pad density on every
//! water sample, from the water's depth, its shelter and its distance from the shore.
//!
//! Common reed (Phragmites) stands in Finnish lakes as dark belts along the shore wherever the
//! water is shallow and sheltered: bays, inlets and lee shores; it is missing off exposed points
//! and where the bed drops off. In the game the belt keeps to `REED_SHORE_M` of the bank, so a
//! sheltered pond keeps its open water in the middle (`VEG-51`). Water lilies float in the sheltered water just deeper than the
//! reeds and in the gaps between them. Each water sample gets, from the baseline depth alone:
//! - its depth (the sample's own baseline depth);
//! - its open water along 16 compass rays, each capped at [`FETCH_REACH_M`]: the run of water
//!   samples from it to the first land sample or the world's edge. The rays' minimum is its
//!   distance out from the shore; their mean, weighted toward the prevailing south-west wind, is
//!   its exposure (0 a closed pond, 1 open water all round), a fetch proxy for the waves;
//! - a value noise on its world position, so the beds are patchy with clear edges.
//!
//! The depth the bands read is the baseline depth capped by a littoral profile: the shore
//! distance times a bed slope that is gentle in sheltered water and the importer's own in
//! exposed water ([`LITTORAL_SLOPE`]). The world's beds cannot carry the shallows themselves: a
//! laser-scanned DEM is flat at the water, so the importer draws an uncharted bed at a slope of
//! 0.15 (1.5 m deep 10 m out), and a depth chart has no contour shallower than 1.5 m, while a
//! sheltered Finnish bay silts up and stays under 1.5 m for 100 m and more. The cap only makes
//! water shallower, so a steep exposed shore keeps its depth.
//!
//! The field is derived, never saved: [`WaterPlantCache`] builds it in blocks of
//! [`BLOCK_M`] on demand and keeps each block until the water's render patch revisions over
//! the block and the fetch reach around it move (the revisions the forest floor rebuilds by,
//! `VEG-43`), so an edit rebuilds only the blocks within the reach of it.
//!
//! Cost of one block of `B` samples a side on a world of cell `c`: `O((B + 2P)^2 x 16)` for the
//! rays, `P = ceil(FETCH_REACH_M / c)` samples of pad (on an 8 m world, `B = 64`, `P = 64`:
//! about 590,000 steps over a dense window copied from the depth grid by chunk rows), and
//! `O(B^2)` for the field. A block with no water sample costs its copy only. Reads are `O(1)`
//! a sample once the block is cached.

use super::{WATER_DEBUG_VISIBLE_EPSILON, WaterSystem, texel_patches};
use crate::simulation::vegetation::value_noise;
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;

/// How far a sample's open-water rays reach, metres: past it the water counts as open, so the
/// exposure measures fetch up to this length. Also the pad a block reads around itself.
pub(crate) const FETCH_REACH_M: f32 = 512.0;

/// Side of the blocks the field is built and cached in, metres (64 samples on an 8 m world).
pub(crate) const BLOCK_M: f32 = 512.0;

// Blocks the cache keeps; the least recently read goes first. 256 blocks of 64 x 64 samples
// hold 3 MiB, about 11 x 11 km of shore.
const CACHE_BLOCKS: usize = 256;

// The 16 rays as integer sample steps, counter-clockwise from east (+x east, +z south). The
// recurrence f(p) = f(p + d) + |d| walks each exactly; a knight's step can pass a one-sample
// land diagonal, which a fetch proxy tolerates.
const RAYS: [(i32, i32); 16] = [
    (1, 0),
    (2, -1),
    (1, -1),
    (1, -2),
    (0, -1),
    (-1, -2),
    (-1, -1),
    (-2, -1),
    (-1, 0),
    (-2, 1),
    (-1, 1),
    (-1, 2),
    (0, 1),
    (1, 2),
    (1, 1),
    (2, 1),
];

// The prevailing wind over Finnish lakes comes from the south-west: a ray toward it measures
// the fetch the waves arrive over, so it weighs up to 1 + WIND_BIAS and the ray away from it
// 1 - WIND_BIAS.
const WIND_FROM: (f32, f32) = (
    -std::f32::consts::FRAC_1_SQRT_2,
    std::f32::consts::FRAC_1_SQRT_2,
);
const WIND_BIAS: f32 = 0.5;

// Depth bands, metres: (zero below, full from, full to, zero past). Reeds stand on the bed from
// the waterline to 1.3 m and are densest in 0.1-0.9 m (a sheltered bed reaches 0.1 m 10 m out);
// yellow and white water lilies root from about 0.2 m to 2.2 m, so on a sheltered bed they start
// 15 m out, right behind the reed belt. From 0.6 m they first stood 60 m out, past an empty
// band behind the reeds, and most bays showed no lilies at all.
const REED_DEPTH_M: [f32; 4] = [0.0, 0.1, 0.9, 1.3];
const LILY_DEPTH_M: [f32; 4] = [0.15, 0.30, 1.8, 2.2];
// The littoral profile's bed slope (depth per metre out) by exposure: the first below the first
// exposure, the importer's synthetic slope (`tools/dem_water.py`, 0.15) past the second.
const LITTORAL_SLOPE: (f32, f32) = (0.01, 0.15);
const LITTORAL_EXPOSURE: (f32, f32) = (0.40, 0.70);
// Distance out from the shore, metres: full to the first, none past the second. Lilies keep to
// a fringe 35-75 m wide where the water stays shallow: with lilies from 0.25 m, a 110-150 m reach
// filled half of a sheltered pond with pads and left little open water to read as a lake. Reeds
// keep to a belt along the bank: a reach as wide as the lilies' filled a sheltered pond with reed
// bed from shore to shore, its open water left as gaps between beds (`VEG-51`).
const SHORE_REACH_M: (f32, f32) = (35.0, 75.0);
const REED_SHORE_M: (f32, f32) = (12.0, 32.0);
// Exposure: full shelter below the first, none past the second. On Kuopio a closed bay reads
// about 0.2-0.4, the water within 150 m of a shore has its median at 0.5, and a point or the
// open side of an island reads 0.7 and more. Lilies want calmer water, but an island's lee
// still holds some.
const REED_EXPOSURE: (f32, f32) = (0.42, 0.62);
const LILY_EXPOSURE: (f32, f32) = (0.40, 0.60);
// The patch noise: two octaves of value noise on the world position, metres per lattice cell.
const NOISE_M: (f32, f32) = (64.0, 24.0);
const NOISE_WEIGHTS: (f32, f32) = (0.65, 0.35);
const REED_SALT: u32 = 0x5eed_0047;
const LILY_SALT: u32 = 0x1117_0047;
// A sample's bed value is its suitability times (lift + noise); the bed starts at EDGE.0 and is
// full by EDGE.1, so its edge is about one sample wide. The lift sets how much of the best
// water a bed covers: about two thirds for reeds, under half for lilies, whose
// patches the renderer thins further (understory_floor.gd BED_FILL).
const REED_LIFT: f32 = 0.1;
const LILY_LIFT: f32 = 0.0;
const EDGE: (f32, f32) = (0.5, 0.58);

/// One block's densities, row-major over its samples: `reed` and `lily`, 0 none to 255 full.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WaterPlantBlock {
    /// Samples across X (fewer than the block side only at the world's east edge).
    pub width: usize,
    /// Samples across Z (fewer than the block side only at the world's south edge).
    pub height: usize,
    /// Reed-bed density per sample.
    pub reed: Vec<u8>,
    /// Lily-pad density per sample.
    pub lily: Vec<u8>,
    /// Exposure per sample, 1 a closed pond to 255 open water all round; 0 on land.
    pub exposure: Vec<u8>,
}

impl WaterPlantBlock {
    fn empty(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            reed: vec![0; width * height],
            lily: vec![0; width * height],
            exposure: vec![0; width * height],
        }
    }
}

// The sample lattice a field is built on, read once from the water.
#[derive(Clone, Copy)]
struct Lattice {
    width: usize,
    height: usize,
    cell_m: f32,
    // Samples a block spans and the rays' pad, both at least 1.
    block: usize,
    pad: usize,
}

impl Lattice {
    fn of(water: &WaterSystem) -> Self {
        let cell_m = water.cell_size;
        Self {
            width: water.width,
            height: water.height,
            cell_m,
            block: ((BLOCK_M / cell_m).round() as usize).max(1),
            pad: ((FETCH_REACH_M / cell_m).ceil() as usize).max(1),
        }
    }

    fn blocks(&self) -> (usize, usize) {
        (
            self.width.div_ceil(self.block),
            self.height.div_ceil(self.block),
        )
    }

    // The samples block (bx, bz) holds, `x0..x1` and `z0..z1`.
    fn block_samples(&self, bx: usize, bz: usize) -> (usize, usize, usize, usize) {
        let (x0, z0) = (bx * self.block, bz * self.block);
        (
            x0,
            (x0 + self.block).min(self.width),
            z0,
            (z0 + self.block).min(self.height),
        )
    }
}

/// Samples a side of the blocks the field is built in on `water`'s lattice ([`BLOCK_M`]).
pub(crate) fn block_side(water: &WaterSystem) -> usize {
    Lattice::of(water).block
}

/// Builds block `(bx, bz)` of the field from the water's baseline depth; see the module header
/// for the rule and the cost. Equal to the same samples of a whole-world build: the pad holds
/// every ray to its reach. Empty (0 by 0) for a block outside the world.
pub(crate) fn build_block(water: &WaterSystem, bx: usize, bz: usize) -> WaterPlantBlock {
    let lattice = Lattice::of(water);
    let (cols, rows) = lattice.blocks();
    if bx >= cols || bz >= rows {
        return WaterPlantBlock::empty(0, 0);
    }
    let (x0, x1, z0, z1) = lattice.block_samples(bx, bz);
    let (bw, bh) = (x1 - x0, z1 - z0);
    let depth = water.baseline_depth_grid();
    let mut core = vec![0.0f32; bw * bh];
    depth.copy_rect_into(x0, x1 - 1, z0, z1 - 1, &mut core, bw, 0, 0);
    if core.iter().all(|&d| d <= WATER_DEBUG_VISIBLE_EPSILON) {
        return WaterPlantBlock::empty(bw, bh);
    }
    // The window: the block and its pad, clamped to the world.
    let wx0 = x0.saturating_sub(lattice.pad);
    let wz0 = z0.saturating_sub(lattice.pad);
    let wx1 = (x1 + lattice.pad).min(lattice.width);
    let wz1 = (z1 + lattice.pad).min(lattice.height);
    let (ww, wh) = (wx1 - wx0, wz1 - wz0);
    let mut window = vec![0.0f32; ww * wh];
    depth.copy_rect_into(wx0, wx1 - 1, wz0, wz1 - 1, &mut window, ww, 0, 0);
    let wet: Vec<bool> = window
        .iter()
        .map(|&d| d > WATER_DEBUG_VISIBLE_EPSILON)
        .collect();
    let window_at = Window {
        x0: wx0,
        z0: wz0,
        width: ww,
        height: wh,
        world: (lattice.width, lattice.height),
    };
    let (exposure, shore) = rays(&wet, window_at, (x0, x1, z0, z1), lattice.cell_m);
    let (world_w, world_h) = water.world_size();
    let mut block = WaterPlantBlock::empty(bw, bh);
    for j in 0..bh {
        for i in 0..bw {
            let c = j * bw + i;
            let world = (
                (x0 + i) as f32 * lattice.cell_m - world_w * 0.5,
                (z0 + j) as f32 * lattice.cell_m - world_h * 0.5,
            );
            let (reed, lily) = sample_densities(core[c], exposure[c], shore[c], world);
            block.reed[c] = reed;
            block.lily[c] = lily;
            if core[c] > WATER_DEBUG_VISIBLE_EPSILON {
                block.exposure[c] = 1 + (exposure[c] * 254.0).round() as u8;
            }
        }
    }
    block
}

// Where a window of samples lies on the world's lattice.
#[derive(Clone, Copy)]
struct Window {
    x0: usize,
    z0: usize,
    width: usize,
    height: usize,
    world: (usize, usize),
}

// The exposure (weighted mean of the capped rays over FETCH_REACH_M) and the shore distance
// (their minimum, metres) of every sample of the block `x0..x1, z0..z1`, from the window's wet
// mask. A ray stepping out of the world meets land; one stepping out of the window, inside the
// world, has run at least the pad and so the full reach. O(window x 16).
fn rays(
    wet: &[bool],
    window: Window,
    (x0, x1, z0, z1): (usize, usize, usize, usize),
    cell_m: f32,
) -> (Vec<f32>, Vec<f32>) {
    let (ww, wh) = (window.width, window.height);
    let (bw, bh) = (x1 - x0, z1 - z0);
    let mut exposure = vec![0.0f32; bw * bh];
    let mut shore = vec![FETCH_REACH_M; bw * bh];
    let mut run = vec![0.0f32; ww * wh];
    let mut weight_sum = 0.0;
    for (dx, dz) in RAYS {
        let length = ((dx * dx + dz * dz) as f32).sqrt();
        let step_m = length * cell_m;
        let weight = 1.0 + WIND_BIAS * (dx as f32 * WIND_FROM.0 + dz as f32 * WIND_FROM.1) / length;
        weight_sum += weight;
        // p + d is visited before p: rows against dz, and within a row against dx when dz is 0.
        for zi in 0..wh {
            let z = if dz > 0 { wh - 1 - zi } else { zi };
            for xi in 0..ww {
                let x = if dx > 0 { ww - 1 - xi } else { xi };
                let index = z * ww + x;
                if !wet[index] {
                    run[index] = 0.0;
                    continue;
                }
                let (nx, nz) = (x as i64 + i64::from(dx), z as i64 + i64::from(dz));
                let next = if (0..ww as i64).contains(&nx) && (0..wh as i64).contains(&nz) {
                    run[nz as usize * ww + nx as usize]
                } else {
                    let gx = window.x0 as i64 + nx;
                    let gz = window.z0 as i64 + nz;
                    let inside = (0..window.world.0 as i64).contains(&gx)
                        && (0..window.world.1 as i64).contains(&gz);
                    if inside { FETCH_REACH_M } else { 0.0 }
                };
                run[index] = (next + step_m).min(FETCH_REACH_M);
            }
        }
        for j in 0..bh {
            let row = (z0 - window.z0 + j) * ww + (x0 - window.x0);
            for i in 0..bw {
                let f = run[row + i];
                exposure[j * bw + i] += weight * f;
                shore[j * bw + i] = shore[j * bw + i].min(f);
            }
        }
    }
    let scale = 1.0 / (weight_sum * FETCH_REACH_M);
    exposure.iter_mut().for_each(|e| *e *= scale);
    (exposure, shore)
}

// The reed and lily densities of one sample from its baseline depth (capped by the littoral
// profile), exposure, shore distance and world
// position. 0 on land. O(1).
fn sample_densities(depth: f32, exposure: f32, shore_m: f32, (x, z): (f32, f32)) -> (u8, u8) {
    if depth <= WATER_DEBUG_VISIBLE_EPSILON {
        return (0, 0);
    }
    let slope = LITTORAL_SLOPE.0
        + (LITTORAL_SLOPE.1 - LITTORAL_SLOPE.0)
            * smoothstep(LITTORAL_EXPOSURE.0, LITTORAL_EXPOSURE.1, exposure);
    let depth = depth.min(shore_m * slope);
    let near = 1.0 - smoothstep(SHORE_REACH_M.0, SHORE_REACH_M.1, shore_m);
    let reed_suit = band(depth, REED_DEPTH_M)
        * (1.0 - smoothstep(REED_SHORE_M.0, REED_SHORE_M.1, shore_m))
        * (1.0 - smoothstep(REED_EXPOSURE.0, REED_EXPOSURE.1, exposure));
    let lily_suit = band(depth, LILY_DEPTH_M)
        * near
        * (1.0 - smoothstep(LILY_EXPOSURE.0, LILY_EXPOSURE.1, exposure));
    let reed = bed(reed_suit, REED_LIFT, x, z, REED_SALT);
    // Lilies keep to the water around and between the reeds.
    let lily = bed(lily_suit, LILY_LIFT, x, z, LILY_SALT) * (1.0 - reed);
    let byte = |v: f32| (v * 255.0).round() as u8;
    (byte(reed), byte(lily))
}

// A bed's density at a point of suitability `suit`: 0 where suit x (lift + noise) is under the
// edge, rising over one edge width to the suitability's own share. O(1).
fn bed(suit: f32, lift: f32, x: f32, z: f32, salt: u32) -> f32 {
    if suit <= 0.0 {
        return 0.0;
    }
    let noise = NOISE_WEIGHTS.0 * value_noise(x / NOISE_M.0, z / NOISE_M.0, salt)
        + NOISE_WEIGHTS.1 * value_noise(x / NOISE_M.1, z / NOISE_M.1, salt ^ 0x9e37_79b9);
    smoothstep(EDGE.0, EDGE.1, suit * (lift + noise)) * (0.5 + 0.5 * suit)
}

// 0 below `lo`, 1 over `full_lo..=full_hi`, 0 past `hi`, smooth between.
fn band(value: f32, [lo, full_lo, full_hi, hi]: [f32; 4]) -> f32 {
    smoothstep(lo, full_lo, value) * (1.0 - smoothstep(full_hi, hi, value))
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The water's revision over the samples a block reads: the sum of the render patch revisions
/// over the block and its fetch pad. Render patch revisions only grow and a depth write moves
/// every patch whose texture holds it, so the sum moves exactly when a sample the block reads
/// changed, or one in a patch it shares. `O(patches under the window)`.
fn block_revision(water: &WaterSystem, lattice: Lattice, bx: usize, bz: usize) -> u64 {
    let (x0, x1, z0, z1) = lattice.block_samples(bx, bz);
    let wx0 = x0.saturating_sub(lattice.pad);
    let wz0 = z0.saturating_sub(lattice.pad);
    let wx1 = (x1 + lattice.pad).min(lattice.width) - 1;
    let wz1 = (z1 + lattice.pad).min(lattice.height) - 1;
    let interval = water.render_patch_interval_cells;
    let (cols, rows) = (water.render_patch_cols(), water.render_patch_rows());
    let px =
        *texel_patches(wx0, interval, cols).start()..=*texel_patches(wx1, interval, cols).end();
    let pz =
        *texel_patches(wz0, interval, rows).start()..=*texel_patches(wz1, interval, rows).end();
    let mut sum = 0u64;
    for patch_z in pz {
        for patch_x in px.clone() {
            sum = sum.wrapping_add(water.render_patch_generation(patch_x, patch_z));
        }
    }
    sum
}

/// The water's revision under the field inside the world rectangle `min..max`: it moves when the
/// water of any block with a texel there would rebuild it. O(blocks under the rectangle x the
/// render patches each reads).
pub(crate) fn revision_over(water: &WaterSystem, min: (f32, f32), max: (f32, f32)) -> u64 {
    let lattice = Lattice::of(water);
    let (world_w, world_h) = water.world_size();
    let block = |at: f32, extent: f32, samples: usize| {
        let sample = ((at + extent * 0.5) / lattice.cell_m).max(0.0) as usize;
        sample.min(samples - 1) / lattice.block
    };
    let mut sum = 0u64;
    for bz in block(min.1, world_h, lattice.height)..=block(max.1, world_h, lattice.height) {
        for bx in block(min.0, world_w, lattice.width)..=block(max.0, world_w, lattice.width) {
            sum = sum.wrapping_add(block_revision(water, lattice, bx, bz));
        }
    }
    sum
}

struct CachedBlock {
    // The world's epoch and the block's water revision it was built at.
    key: (u64, u64),
    used: u64,
    block: Arc<WaterPlantBlock>,
}

/// The field's blocks as last read, each rebuilt when its water revision or the world moves.
/// Derived, never saved. At most 256 blocks; the least recently read is dropped first.
#[derive(Default)]
pub(crate) struct WaterPlantCache {
    blocks: HashMap<(usize, usize), CachedBlock>,
    clock: u64,
}

impl WaterPlantCache {
    /// Block `(bx, bz)` of `water`'s field and its water revision, `world_epoch` telling worlds
    /// apart (a new world's water restarts its revisions). `O(patches under the window)` when
    /// cached, else [`build_block`]'s cost and, at the cap, `O(cached blocks)` to drop the
    /// oldest.
    pub(crate) fn block(
        &mut self,
        water: &WaterSystem,
        world_epoch: u64,
        bx: usize,
        bz: usize,
    ) -> (Arc<WaterPlantBlock>, u64) {
        self.clock += 1;
        let revision = block_revision(water, Lattice::of(water), bx, bz);
        let key = (world_epoch, revision);
        if let Some(cached) = self.blocks.get_mut(&(bx, bz))
            && cached.key == key
        {
            cached.used = self.clock;
            return (Arc::clone(&cached.block), revision);
        }
        let block = Arc::new(build_block(water, bx, bz));
        self.insert((bx, bz), key, Arc::clone(&block));
        (block, revision)
    }

    // Keeps `block` as `at`'s, built at `key`; at the cap the least recently read block goes
    // first, `O(cached blocks)`.
    fn insert(&mut self, at: (usize, usize), key: (u64, u64), block: Arc<WaterPlantBlock>) {
        if self.blocks.len() >= CACHE_BLOCKS && !self.blocks.contains_key(&at) {
            let oldest = self
                .blocks
                .iter()
                .min_by_key(|(_, cached)| cached.used)
                .map(|(&at, _)| at);
            if let Some(oldest) = oldest {
                self.blocks.remove(&oldest);
            }
        }
        self.blocks.insert(
            at,
            CachedBlock {
                key,
                used: self.clock,
                block,
            },
        );
    }

    // Builds the blocks `xs` x `zs` that are missing or stale, in parallel: a camera arriving
    // over new water reads a few dozen blocks at once, each `build_block`'s cost. The blocks
    // kept are the same as one by one ([`Self::block`]), so reads stay deterministic.
    fn refresh(
        &mut self,
        water: &WaterSystem,
        world_epoch: u64,
        xs: std::ops::RangeInclusive<usize>,
        zs: std::ops::RangeInclusive<usize>,
    ) {
        let lattice = Lattice::of(water);
        let stale: Vec<((usize, usize), (u64, u64))> = zs
            .flat_map(|bz| xs.clone().map(move |bx| (bx, bz)))
            .filter_map(|at| {
                let key = (world_epoch, block_revision(water, lattice, at.0, at.1));
                (self.blocks.get(&at).map(|cached| cached.key) != Some(key)).then_some((at, key))
            })
            .collect();
        if stale.len() < 2 {
            return;
        }
        // Godot's main thread reads it: the work enters the extension's shared pool (`CODE-17`).
        let built: Vec<_> = crate::thread_pools::install(|| {
            stale
                .into_par_iter()
                .map(|(at, key)| (at, key, Arc::new(build_block(water, at.0, at.1))))
                .collect()
        });
        for (at, key, block) in built {
            self.clock += 1;
            self.insert(at, key, block);
        }
    }

    /// Fills `reed` and `lily` (`width` x `height`, row-major) with the field at the centres of
    /// square texels `texel_m` a side from the world point `origin`: the bilinear mix of the
    /// four samples around each centre, 0 outside the world. Returns the sum of the water
    /// revisions of the blocks read (each time a row enters one), which moves when any of them
    /// would rebuild. `O(texels + blocks read)`
    /// beyond the blocks built.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fill_texels(
        &mut self,
        water: &WaterSystem,
        world_epoch: u64,
        origin: (f32, f32),
        texel_m: f32,
        (width, height): (usize, usize),
        reed: &mut [u8],
        lily: &mut [u8],
    ) -> u64 {
        let lattice = Lattice::of(water);
        let (world_w, world_h) = water.world_size();
        let max = (lattice.width as f32 - 1.0, lattice.height as f32 - 1.0);
        // The blocks under the texels' samples, built up front in parallel.
        let block_of = |at: f32, extent: f32, samples: usize| {
            let g = (at + extent * 0.5) / lattice.cell_m;
            (g.max(0.0) as usize).min(samples - 1) / lattice.block
        };
        let (x0, x1) = (origin.0, origin.0 + width as f32 * texel_m);
        let (z0, z1) = (origin.1, origin.1 + height as f32 * texel_m);
        if width > 0 && height > 0 {
            self.refresh(
                water,
                world_epoch,
                block_of(x0, world_w, lattice.width)..=block_of(x1, world_w, lattice.width),
                block_of(z0, world_h, lattice.height)..=block_of(z1, world_h, lattice.height),
            );
        }
        let mut revision = 0u64;
        // The block last read: a row of texels stays inside one block for up to 64 texels.
        let mut held: Option<((usize, usize), Arc<WaterPlantBlock>)> = None;
        for j in 0..height {
            let gz = (origin.1 + (j as f32 + 0.5) * texel_m + world_h * 0.5) / lattice.cell_m;
            for i in 0..width {
                let gx = (origin.0 + (i as f32 + 0.5) * texel_m + world_w * 0.5) / lattice.cell_m;
                let at = j * width + i;
                if !(0.0..=max.0).contains(&gx) || !(0.0..=max.1).contains(&gz) {
                    reed[at] = 0;
                    lily[at] = 0;
                    continue;
                }
                let (sx, sz) = (gx.floor() as usize, gz.floor() as usize);
                let (fx, fz) = (gx - sx as f32, gz - sz as f32);
                let mut mix = [0.0f32; 2];
                for (dx, dz, w) in [
                    (0, 0, (1.0 - fx) * (1.0 - fz)),
                    (1, 0, fx * (1.0 - fz)),
                    (0, 1, (1.0 - fx) * fz),
                    (1, 1, fx * fz),
                ] {
                    let (x, z) = (
                        (sx + dx).min(lattice.width - 1),
                        (sz + dz).min(lattice.height - 1),
                    );
                    if w == 0.0 {
                        continue;
                    }
                    let key = (x / lattice.block, z / lattice.block);
                    let block = match &held {
                        Some((held_key, block)) if *held_key == key => block,
                        _ => {
                            let (block, block_revision) =
                                self.block(water, world_epoch, key.0, key.1);
                            revision = revision.wrapping_add(block_revision);
                            &held.insert((key, block)).1
                        }
                    };
                    let local = (z % lattice.block) * block.width + x % lattice.block;
                    mix[0] += w * f32::from(block.reed[local]);
                    mix[1] += w * f32::from(block.lily[local]);
                }
                reed[at] = mix[0].round() as u8;
                lily[at] = mix[1].round() as u8;
            }
        }
        revision
    }
}

#[cfg(test)]
mod tests;
