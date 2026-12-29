// SPDX-License-Identifier: GPL-3.0-or-later

//! What the terrain hides from the camera (`RENDER-112`, `docs/terrain.md` "What a hill hides"):
//! from a car most of the map lies behind the nearest rises, and the frustum alone draws it all.
//!
//! [`Occluders`] is the ground as a blocker, one height a [`CELL_M`] cell: no higher than any
//! ground drawn there. It is built off the frame ([`Occluders::build`], a background job) from the
//! source heights and lowered around every road and building pad, whose cuttings and tunnels a
//! view passes through. [`Horizon`] is one eye's view over it: along each of [`RAYS`] directions
//! the steepest slope of the ground up to each distance. A box is hidden where every ray over it
//! has met ground steeper than the box's top before it reaches the box.
//!
//! Both err towards drawing: a cell holds its lowest sample, less [`MARGIN_M`]; the ground nearer
//! than [`FIRST_M`] blocks nothing; and only what is farther than [`HIDE_FROM_M`] is hidden,
//! which lies beyond the sun's shadow range.
//!
//! Bounds: `O(samples + road vertices)` a build; `O(RAYS x steps)` a horizon (about 160,000
//! reads); `O(rays over the box)` a test.

use crate::thread_pools;
use rayon::prelude::*;
use std::f32::consts::TAU;

/// An occluder cell's side, metres: the backdrop's lattice, the coarsest ground drawn near enough
/// to block a view, so no drawn triangle dips under its cell's height.
pub(crate) const CELL_M: f32 = 32.0;
/// Nothing nearer than this is hidden, metres.
pub(crate) const HIDE_FROM_M: f32 = 450.0;
/// The eye's movement that asks for a new horizon, metres.
pub(crate) const MOVE_M: f32 = 2.0;
/// How much farther below the horizon a shown box must lie before it is hidden, metres, so a box
/// at the horizon does not come and go.
pub(crate) const SETTLE_M: f32 = 1.0;
// The ground counts this much lower than it is: over what the eye moves between two horizons.
const MARGIN_M: f32 = 1.0;
// The first ground read along a ray, metres: nearer, a small move changes the slope too much.
const FIRST_M: f32 = 48.0;
// The steps along a ray: this long at least, and this share of the distance.
const STEP_M: f32 = 16.0;
const STEP_SHARE: f32 = 1.0 / 48.0;
// Directions a horizon holds: 12 m apart at 2 km, inside one cell.
const RAYS: usize = 1024;
// Rays a worker takes at once: about 0.1 ms of work, well over a hand-over.
const RAYS_A_JOB: usize = 128;
// Cells around a road or a pad the graded ground may reach, and the rise allowed there: a cell a
// gap away from the road is no higher than the road and this share of the gap.
const REACH: i32 = 2;
const RISE: f32 = 0.5;

/// The ground as a blocker of views, and the highest ground or water of each patch.
pub(crate) struct Occluders {
    // The world it was built for (`FrameQueries::world_epoch`).
    pub(crate) world: u64,
    side: [usize; 2],
    low_corner: [f32; 2],
    heights: Vec<f32>,
    // The highest cell: an eye far above it hides nothing.
    highest: f32,
    /// The highest ground, water, road or pad of each terrain patch, metres, row-major.
    pub(crate) tops: Vec<f32>,
}

/// The sampled map [`Occluders::build`] reads.
pub(crate) struct Ground<'a, H, W> {
    /// Samples across X and Z, and their spacing, metres.
    pub(crate) samples: [usize; 2],
    /// See `samples`.
    pub(crate) spacing: f32,
    /// The world position of sample (0, 0).
    pub(crate) low_corner: [f32; 2],
    /// Patches across X and Z, and the sample intervals each spans.
    pub(crate) patches: [usize; 2],
    /// See `patches`.
    pub(crate) interval: usize,
    /// The ground's height at a sample.
    pub(crate) height: H,
    /// The water's depth at a sample.
    pub(crate) depth: W,
    /// World positions on roads and building pads, no farther apart than a cell.
    pub(crate) graded: &'a [[f32; 3]],
}

impl Occluders {
    /// Builds world `world`'s blockers. `O(samples + graded)`, in the background pool.
    pub(crate) fn build<H, W>(world: u64, ground: &Ground<'_, H, W>) -> Self
    where
        H: Fn(usize, usize) -> f32 + Sync,
        W: Fn(usize, usize) -> f32 + Sync,
    {
        let per_cell = ((CELL_M / ground.spacing).round() as usize).max(1);
        let last = ground.samples.map(|samples| samples.saturating_sub(1));
        let side = last.map(|last| last / per_cell);
        let mut heights = vec![0.0f32; side[0] * side[1]];
        // A cell's own samples, its shared edges included.
        let mut tops = vec![f32::NEG_INFINITY; ground.patches[0] * ground.patches[1]];
        thread_pools::install_background(|| {
            heights
                .par_chunks_mut(side[0].max(1))
                .enumerate()
                .for_each(|(z, row)| {
                    for (x, cell) in row.iter_mut().enumerate() {
                        let mut low = f32::INFINITY;
                        for j in z * per_cell..=(z + 1) * per_cell {
                            for i in x * per_cell..=(x + 1) * per_cell {
                                low = low.min((ground.height)(i, j));
                            }
                        }
                        *cell = low;
                    }
                });
            tops.par_chunks_mut(ground.patches[0].max(1))
                .enumerate()
                .for_each(|(z, row)| {
                    for (x, top) in row.iter_mut().enumerate() {
                        for j in z * ground.interval..=((z + 1) * ground.interval).min(last[1]) {
                            for i in x * ground.interval..=((x + 1) * ground.interval).min(last[0])
                            {
                                *top =
                                    top.max((ground.height)(i, j) + (ground.depth)(i, j).max(0.0));
                            }
                        }
                    }
                });
        });
        let mut out = Self {
            world,
            side,
            low_corner: ground.low_corner,
            heights,
            highest: f32::NEG_INFINITY,
            tops,
        };
        out.grade(ground);
        out.highest = out
            .heights
            .iter()
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        out
    }

    // Lowers the cells around the roads and pads, and raises the patch tops onto them.
    fn grade<H, W>(&mut self, ground: &Ground<'_, H, W>) {
        let mut lowest = vec![f32::INFINITY; self.heights.len()];
        let patch_m = ground.interval as f32 * ground.spacing;
        for &[x, y, z] in ground.graded {
            if let Some(cell) = self.cell(x, z) {
                lowest[cell] = lowest[cell].min(y);
            }
            let at =
                [x - self.low_corner[0], z - self.low_corner[1]].map(|v| (v / patch_m).floor());
            if at[0] >= 0.0 && at[1] >= 0.0 {
                let at = at.map(|v| v as usize);
                if at[0] < ground.patches[0] && at[1] < ground.patches[1] {
                    let top = &mut self.tops[at[1] * ground.patches[0] + at[0]];
                    *top = top.max(y);
                }
            }
        }
        for (index, &low) in lowest.iter().enumerate().filter(|(_, low)| low.is_finite()) {
            let [x, z] = [(index % self.side[0]) as i32, (index / self.side[0]) as i32];
            for dz in -REACH..=REACH {
                for dx in -REACH..=REACH {
                    let [cx, cz] = [x + dx, z + dz];
                    if cx < 0 || cz < 0 || cx >= self.side[0] as i32 || cz >= self.side[1] as i32 {
                        continue;
                    }
                    let gap = (dx.abs().max(dz.abs()) - 1).max(0) as f32 * CELL_M;
                    let cell = &mut self.heights[cz as usize * self.side[0] + cx as usize];
                    *cell = cell.min(low + gap * RISE);
                }
            }
        }
    }

    fn cell(&self, x: f32, z: f32) -> Option<usize> {
        let at = [x - self.low_corner[0], z - self.low_corner[1]].map(|v| (v / CELL_M).floor());
        (at[0] >= 0.0 && at[1] >= 0.0 && at[0] < self.side[0] as f32 && at[1] < self.side[1] as f32)
            .then(|| at[1] as usize * self.side[0] + at[0] as usize)
    }
}

/// One eye's view over the ground: hides boxes behind it.
#[derive(Default)]
pub(crate) struct Horizon {
    eye: [f32; 3],
    // The distances read along every ray, and per ray and distance the steepest slope so far.
    reads: Vec<f32>,
    slopes: Vec<f32>,
}

impl Horizon {
    /// Looks from `eye` as far as `far` metres. Returns whether anything can be hidden: not from
    /// an eye above all ground. `O(RAYS x steps)`, the rays in the shared pool: a moving camera asks
    /// every frame.
    pub(crate) fn look(&mut self, ground: &Occluders, eye: [f32; 3], far: f32) -> bool {
        self.eye = eye;
        self.reads.clear();
        if eye[1] >= ground.highest {
            return false;
        }
        let mut at = FIRST_M;
        while at < far {
            self.reads.push(at);
            at += STEP_M.max(at * STEP_SHARE);
        }
        if self.reads.is_empty() {
            return false;
        }
        self.slopes.resize(RAYS * self.reads.len(), 0.0);
        let reads = &self.reads;
        let cast = |(ray, slopes): (usize, &mut [f32])| {
            let (z, x) = (ray as f32 * TAU / RAYS as f32).sin_cos();
            let mut steepest = f32::NEG_INFINITY;
            for (slope, &at) in slopes.iter_mut().zip(reads) {
                if let Some(cell) = ground.cell(eye[0] + x * at, eye[2] + z * at) {
                    steepest = steepest.max((ground.heights[cell] - MARGIN_M - eye[1]) / at);
                }
                *slope = steepest;
            }
        };
        let slopes = &mut self.slopes;
        thread_pools::install(|| {
            slopes
                .par_chunks_mut(reads.len())
                .enumerate()
                .with_min_len(RAYS_A_JOB)
                .for_each(cast);
        });
        true
    }

    /// Whether the ground hides the whole box `low..high` from the eye. `O(rays over the box)`.
    pub(crate) fn hides(&self, low: [f32; 3], high: [f32; 3]) -> bool {
        let [ex, ey, ez] = self.eye;
        let near = [
            (low[0] - ex).max(ex - high[0]).max(0.0),
            (low[2] - ez).max(ez - high[2]).max(0.0),
        ];
        let near = near[0].hypot(near[1]);
        if near < HIDE_FROM_M {
            return false;
        }
        // The last ground read before the box.
        let Some(read) = self.reads.partition_point(|&at| at <= near).checked_sub(1) else {
            return false;
        };
        let far = (ex - low[0])
            .abs()
            .max((high[0] - ex).abs())
            .hypot((ez - low[2]).abs().max((high[2] - ez).abs()));
        let rise = high[1] - ey;
        let slope = rise / if rise > 0.0 { near } else { far };
        // The rays over the box, from the eye's direction to its middle: less than half a turn, as
        // the box does not hold the eye.
        let middle = ((low[2] + high[2]) * 0.5 - ez).atan2((low[0] + high[0]) * 0.5 - ex);
        let mut half = 0.0f32;
        for [x, z] in [
            [low[0], low[2]],
            [high[0], low[2]],
            [low[0], high[2]],
            [high[0], high[2]],
        ] {
            let turn = (z - ez).atan2(x - ex) - middle;
            half = half.max((turn - TAU * (turn / TAU).round()).abs());
        }
        let ray = |angle: f32| angle * RAYS as f32 / TAU;
        let [first, last] = [
            ray(middle - half).floor() as i32,
            ray(middle + half).ceil() as i32,
        ];
        (first..=last).all(|ray| {
            let ray = ray.rem_euclid(RAYS as i32) as usize;
            self.slopes[ray * self.reads.len() + read] > slope
        })
    }
}

#[cfg(test)]
mod tests;
