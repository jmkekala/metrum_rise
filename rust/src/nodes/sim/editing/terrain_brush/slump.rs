// SPDX-License-Identifier: GPL-3.0-or-later

//! The slope a gameplay stroke may leave: ground steeper than loose earth stands slumps outwards.

use super::{GridRect, include, union};
use crate::nodes::sim::core::SimCore;
use crate::simulation::terrain::TerrainSystem;
use godot::prelude::Vector2;

/// The steepest side a stroke leaves, rise over run (about 31 degrees).
pub(super) const MAX_SLOPE: f32 = 0.6;
/// The share of [`MAX_SLOPE`] at the outer edge of the changed ground, so the foot of a mound
/// and the lip of a pit run out softly.
const EDGE_SHARE: f32 = 0.3;
/// The change, metres, at which a side reaches the full slope.
const EDGE_CHANGE_M: f32 = 5.0;
/// A slope within this many metres of its limit is settled.
const SETTLED_M: f32 = 0.002;

const NEIGHBOURS: [(i32, i32, f32); 8] = [
    (-1, 0, 1.0),
    (1, 0, 1.0),
    (0, -1, 1.0),
    (0, 1, 1.0),
    (-1, -1, std::f32::consts::SQRT_2),
    (1, -1, std::f32::consts::SQRT_2),
    (-1, 1, std::f32::consts::SQRT_2),
    (1, 1, std::f32::consts::SQRT_2),
];

/// Settles the ground around `rect`, the samples a stroke just moved, and returns the rectangle
/// of the samples it moved itself.
///
/// Two neighbours may differ by the slope limit, or by what they differed before the stroke
/// (`original`), so natural cliffs and banks stay. First the change spreads: a raised sample
/// lifts the untouched or raised ground beside it, a lowered one draws it down. What is still too
/// steep, beside a reserved sample (a road bed, a pad) or between a raised and a lowered one, is
/// drawn back towards the original. Each pass moves every sample one way only, so both end.
/// `reserved`: the kinds of protection found within the reach of the stroke, tested sample by
/// sample. O(moved samples times their neighbours); `queue` is reused.
pub(super) fn settle(
    core: &mut SimCore,
    original: &TerrainSystem,
    reserved: u8,
    rect: GridRect,
    queue: &mut Vec<[usize; 2]>,
) -> Option<GridRect> {
    let cell = core.heightmap.cell_size_m();
    let mut moved = None;
    let mut reach = rect;
    for spread in [true, false] {
        queue.clear();
        let [x0, z0, x1, z1] = reach;
        queue.extend((z0..=z1).flat_map(|z| (x0..=x1).map(move |x| [x, z])));
        let mut next = 0;
        while next < queue.len() {
            let [x, z] = queue[next];
            next += 1;
            // Drop the visited front now and then: a long settling keeps the buffer small.
            if next == 1 << 16 {
                queue.drain(..next);
                next = 0;
            }
            for (dx, dz, run) in NEIGHBOURS {
                let (i, j) = (x as i32 + dx, z as i32 + dz);
                let terrain = &core.heightmap;
                if i < 0 || j < 0 || i as usize >= terrain.width || j as usize >= terrain.height {
                    continue;
                }
                let there = [i as usize, j as usize];
                let (here_m, there_m) = (
                    terrain.get_height(x, z),
                    terrain.get_height(there[0], there[1]),
                );
                let (high, low) = if here_m >= there_m {
                    ([x, z], there)
                } else {
                    (there, [x, z])
                };
                let (high_m, low_m) = (here_m.max(there_m), here_m.min(there_m));
                let (high_was, low_was) = (
                    original.get_height(high[0], high[1]),
                    original.get_height(low[0], low[1]),
                );
                let (filled, cut) = (high_m - high_was, low_was - low_m);
                let limit = |change: f32| {
                    let share = EDGE_SHARE + (1.0 - EDGE_SHARE) * (change / EDGE_CHANGE_M).min(1.0);
                    (MAX_SLOPE * share * run * cell).max((high_was - low_was).abs())
                };
                let excess = high_m - low_m - limit(filled.max(cut).max(0.0));
                if excess <= SETTLED_M {
                    continue;
                }
                let (raise_low, lower_high) = if spread {
                    (filled > 0.0 && cut <= 0.0, cut > 0.0 && filled <= 0.0)
                } else {
                    (cut > 0.0 && filled <= 0.0, filled > 0.0)
                };
                let (at, to) = if lower_high {
                    let to = high_m - excess;
                    (high, if spread { to } else { to.max(high_was) })
                } else if raise_low {
                    let to = low_m + excess;
                    (low, if spread { to } else { to.min(low_was) })
                } else {
                    continue;
                };
                if to == terrain.get_height(at[0], at[1]) {
                    continue;
                }
                if reserved != 0 {
                    let (wx, wz) = terrain.grid_to_world_coords(at[0], at[1]);
                    let margin = Vector2::new(cell, cell);
                    if core.protection_at(Vector2::new(wx, wz), margin, reserved) != 0 {
                        continue;
                    }
                }
                core.heightmap.set_source_sample(at[0], at[1], to);
                include(&mut moved, [at[0], at[1], at[0], at[1]]);
                reach = union(reach, [at[0], at[1], at[0], at[1]]);
                queue.push(at);
            }
        }
    }
    moved
}
