// SPDX-License-Identifier: GPL-3.0-or-later

//! The painted beaches as a smooth share of sand (`VEG-58`).
//!
//! The brush paints [`Biome::Beach`] on the terrain lattice and never on water, so a beach's
//! samples end in stairs at its back and stop up to a sample short of the waterline. The share
//! rounds the back edge by a Gaussian over the land samples, and carries the sand on under the
//! water as far as [`REACH_M`] from the nearest beach sample, where that is nearer than other
//! land: the shallows of a beach are sandy, those of the forest shore beside it are not.

use super::{Biome, BiomeMap};

/// How far the share reads around a point, and so how far a painted sample carries.
pub(crate) const REACH_M: f32 = 24.0;
// Narrow enough that a single painted sample still shows, wide enough to round the lattice.
const SIGMA_M: f32 = 4.5;
// The sand is whole up to here from the nearest beach sample and gone at the reach.
const FULL_M: f32 = 14.0;

/// The beach samples in reach of a rectangle, copied out of the map for many point reads.
pub(crate) struct BeachField {
    origin: (f32, f32),
    cell_m: f32,
    width: usize,
    height: usize,
    // The sample's class where it says anything about the ground: `Some(is_beach)` on land.
    land: Vec<Option<bool>>,
    // The beach samples' bounding box grown by the reach (min x, min z, max x, max z).
    reach: [f32; 4],
}

impl BeachField {
    /// The field for points in the rectangle `min..max`, or `None` where no beach is in reach,
    /// which is nearly everywhere. O(samples in the padded rectangle).
    pub(crate) fn over(map: &BiomeMap, min: (f32, f32), max: (f32, f32)) -> Option<Self> {
        let centre = ((min.0 + max.0) * 0.5, (min.1 + max.1) * 0.5);
        let half = (max.0 - min.0).max(max.1 - min.1) * 0.5;
        let (xs, zs) = map.sample_range(centre, half + REACH_M)?;
        let beach = |x, z| map.class_at_sample(x, z) == Biome::Beach;
        let mut reach = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for z in zs.clone() {
            for x in xs.clone().filter(|&x| beach(x, z)) {
                let (wx, wz) = map.sample_position(x, z);
                reach[0] = reach[0].min(wx - REACH_M);
                reach[1] = reach[1].min(wz - REACH_M);
                reach[2] = reach[2].max(wx + REACH_M);
                reach[3] = reach[3].max(wz + REACH_M);
            }
        }
        if reach[0] > reach[2] {
            return None;
        }
        let land = zs
            .clone()
            .flat_map(|z| xs.clone().map(move |x| (x, z)))
            .map(|(x, z)| match map.class_at_sample(x, z) {
                Biome::Water => None,
                class => Some(class == Biome::Beach),
            })
            .collect();
        Some(Self {
            origin: map.sample_position(*xs.start(), *zs.start()),
            cell_m: map.cell_m(),
            width: xs.count(),
            height: zs.count(),
            land,
            reach,
        })
    }

    /// The sand's share at a world point, 0 to 1. O(samples within [`REACH_M`]), no allocation;
    /// O(1) outside the beaches' box.
    pub(crate) fn share(&self, x: f32, z: f32) -> f32 {
        let [min_x, min_z, max_x, max_z] = self.reach;
        if x < min_x || x > max_x || z < min_z || z > max_z {
            return 0.0;
        }
        let axis = |at: f32, origin: f32, count: usize| {
            let lo = ((at - REACH_M - origin) / self.cell_m).ceil().max(0.0) as usize;
            let hi = ((at + REACH_M - origin) / self.cell_m).floor();
            lo..if hi < 0.0 {
                0
            } else {
                (hi as usize + 1).min(count)
            }
        };
        let columns = axis(x, self.origin.0, self.width);
        let (mut sand, mut all, mut nearest) = (0.0f32, 0.0f32, f32::INFINITY);
        for j in axis(z, self.origin.1, self.height) {
            let dz = self.origin.1 + j as f32 * self.cell_m - z;
            for i in columns.clone() {
                let Some(beach) = self.land[j * self.width + i] else {
                    continue;
                };
                let dx = self.origin.0 + i as f32 * self.cell_m - x;
                let squared = dx * dx + dz * dz;
                let weight = (-squared / (2.0 * SIGMA_M * SIGMA_M)).exp();
                all += weight;
                if beach {
                    sand += weight;
                    nearest = nearest.min(squared);
                }
            }
        }
        if sand <= 0.0 {
            return 0.0;
        }
        let t = ((REACH_M - nearest.sqrt()) / (REACH_M - FULL_M)).clamp(0.0, 1.0);
        sand / all * t * t * (3.0 - 2.0 * t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::core::config::WorldConfig;

    // Land west of x = 0, lake east of it; the land's middle rows are beach.
    fn shore() -> BiomeMap {
        let config = WorldConfig::new(256.0, 256.0, 40.0, 10.0).with_terrain_resolution(8.0);
        let mut map = BiomeMap::from_world_config(&config);
        let (w, h) = map.grid_dimensions();
        let mut dense = vec![Biome::Meadow as u8; w * h];
        for z in 0..h {
            for x in 0..w {
                let (wx, wz) = map.sample_position(x, z);
                if wx > 0.0 {
                    dense[z * w + x] = Biome::Water as u8;
                } else if wx > -24.0 && wz.abs() < 40.0 {
                    dense[z * w + x] = Biome::Beach as u8;
                }
            }
        }
        map.replace_from_dense(&dense).unwrap();
        map
    }

    #[test]
    fn biome_beach_sand_runs_under_the_shallows_and_ends_with_the_beach() {
        let map = shore();
        let field = BeachField::over(&map, (-64.0, -64.0), (64.0, 64.0)).unwrap();
        assert!(field.share(-8.0, 0.0) > 0.95);
        assert!(field.share(6.0, 0.0) > 0.95, "the waterline");
        assert!(field.share(12.0, 0.0) > 0.9, "the shallows");
        assert_eq!(field.share(32.0, 0.0), 0.0, "open water");
        assert_eq!(field.share(-60.0, 0.0), 0.0, "the meadow behind");
        assert!(
            field.share(8.0, 60.0) < 0.05,
            "off the grass shore beside it"
        );
        let edge = [-32.0, -28.0, -24.0, -20.0, -16.0].map(|x| field.share(x, 0.0));
        assert!(edge.is_sorted(), "one ramp at the back: {edge:?}");
    }

    #[test]
    fn biome_without_a_beach_in_reach_has_no_field() {
        let map = shore();
        assert!(BeachField::over(&map, (-128.0, -64.0), (-64.0, 0.0)).is_none());
        let config = WorldConfig::new(128.0, 128.0, 40.0, 10.0).with_terrain_resolution(8.0);
        let plain = BiomeMap::from_world_config(&config);
        assert!(BeachField::over(&plain, (-32.0, -32.0), (32.0, 32.0)).is_none());
    }
}
