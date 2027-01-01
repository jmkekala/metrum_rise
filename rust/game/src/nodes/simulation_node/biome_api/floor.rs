// SPDX-License-Identifier: GPL-3.0-or-later

//! Sample-centred floor weights shared by terrain, grass and the plant placement grids.

use crate::simulation::biome::beach::BeachField;
use crate::simulation::biome::{Biome, BiomeMap};
use godot::prelude::*;
use rayon::prelude::*;

// Forest-to-open follows the native lattice. Smooth only the dry fraction within
// forest, so a heath beside a lawn cannot leak mesic plants into the lawn.
fn texel(map: &BiomeMap, beach: Option<&BeachField>, x: f32, z: f32) -> [u8; 4] {
    use Biome::*;
    let id = map.class_at(x, z);
    match id {
        // The water off a beach has sand for its shore, not the lakeshore floor.
        Water if beach.is_some_and(|field| field.share(x, z) > 0.25) => {
            return [0, 0, 0, id as u8];
        }
        Water | Lakeshore => return [0, 0, 255, id as u8],
        Meadow | OpenMire | Lawn | KeptLawn | Beach => return [0, 0, 0, id as u8],
        _ => {}
    }
    let mut forest = 0;
    let mut dry = 0;
    for (dz, wz) in [(-8., 1), (0., 2), (8., 1)] {
        for (dx, wx) in [(-8., 1), (0., 2), (8., 1)] {
            let weight = wx * wz;
            match map.class_at(x + dx, z + dz) {
                Water | Lakeshore | Meadow | OpenMire | Lawn | KeptLawn | Beach => continue,
                DryHeathForest | Esker => dry += weight,
                _ => {}
            }
            forest += weight;
        }
    }
    [255, ((dry * 255 + forest / 2) / forest) as u8, 0, id as u8]
}

/// The floor weights over a rectangle, RGBA8 a native sample: R forest, G dry share within
/// forest, B shore, A class id.
#[derive(Debug, PartialEq)]
pub(crate) struct FloorBlend {
    pixels: Vec<[u8; 4]>,
    width: usize,
    height: usize,
    bounds: Vector4,
}

pub(super) fn grid(map: &BiomeMap, rect: Vector4) -> VarDictionary {
    FloorBlend::read(map, rect).map_or_else(VarDictionary::new, |blend| blend.to_dictionary())
}

impl FloorBlend {
    /// Reads `rect` of `map`, with the lattice samples bracketing it; the caller already included
    /// the several metres of domain warp on every side. `None` over 4096 samples a side.
    /// `O(samples)`.
    pub(crate) fn read(map: &BiomeMap, rect: Vector4) -> Option<Self> {
        let (ox, oz) = map.origin();
        let cell = map.cell_m();
        let x = ox + ((rect.x - ox) / cell).floor() * cell;
        let z = oz + ((rect.y - oz) / cell).floor() * cell;
        let w = ((rect.x + rect.z - x) / cell).ceil() as usize + 1;
        let h = ((rect.y + rect.w - z) / cell).ceil() as usize + 1;
        if w > 4096 || h > 4096 {
            return None;
        }
        let (east, south) = (x + (w - 1) as f32 * cell, z + (h - 1) as f32 * cell);
        let beach = BeachField::over(map, (x, z), (east, south));
        let mut pixels = vec![[0u8; 4]; w * h];
        let row = |(j, row): (usize, &mut [[u8; 4]])| {
            for (i, p) in row.iter_mut().enumerate() {
                *p = texel(map, beach.as_ref(), x + i as f32 * cell, z + j as f32 * cell);
            }
        };
        // Small stamp grids cost less than dispatching a pool job.
        if pixels.len() < 1024 {
            pixels.chunks_mut(w).enumerate().for_each(row);
        } else {
            crate::thread_pools::install(|| pixels.par_chunks_mut(w).enumerate().for_each(row));
        }
        Some(Self {
            pixels,
            width: w,
            height: h,
            bounds: Vector4::new(
                x - cell * 0.5,
                z - cell * 0.5,
                w as f32 * cell,
                h as f32 * cell,
            ),
        })
    }

    /// A grid of given samples over `bounds` (tests).
    #[cfg(test)]
    pub(crate) fn of(bounds: Vector4, width: usize, pixels: Vec<[u8; 4]>) -> Self {
        Self { height: pixels.len() / width, pixels, width, bounds }
    }

    /// The samples, row by row: RGBA as [`super::SimulationNode::get_floor_blend`] says.
    pub(crate) fn pixels(&self) -> &[[u8; 4]] {
        &self.pixels
    }

    /// The square they cover (corner and sides) and the samples a side.
    pub(crate) fn extent(&self) -> (Vector4, usize, usize) {
        (self.bounds, self.width, self.height)
    }

    /// Whether a sample is water. `O(samples)`.
    pub(crate) fn wet(&self) -> bool {
        self.pixels.iter().any(|p| p[3] == Biome::Water as u8)
    }

    /// The script's dictionary. `O(samples)` copied.
    pub(crate) fn to_dictionary(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        out.set("wet", self.wet());
        out.set("bytes", PackedByteArray::from(self.pixels.as_flattened()));
        out.set("width", self.width as i64);
        out.set("height", self.height as i64);
        out.set("world_bounds", self.bounds);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::core::config::WorldConfig;

    #[test]
    fn biome_floor_blends_only_forest_and_tracks_edits() {
        let config = WorldConfig::new(128., 128., 40., 10.).with_terrain_resolution(8.);
        let mut map = BiomeMap::from_world_config(&config);
        let (w, h) = map.grid_dimensions();
        let mut dense = vec![0; w * h];
        for row in dense.chunks_mut(w) {
            row[8..].fill(Biome::DryHeathForest as u8);
        }
        map.replace_from_dense(&dense).unwrap();
        let sample = |map: &BiomeMap| [-16., -8., 0., 8.].map(|x| texel(map, None, x, 0.)[1]);
        assert_eq!(sample(&map), [0, 64, 191, 255]);
        for row in dense.chunks_mut(w) {
            row[..8].fill(Biome::Lawn as u8);
        }
        map.replace_from_dense(&dense).unwrap();
        assert_eq!(sample(&map), [0, 0, 255, 255]);
        assert_eq!(texel(&map, None, -8., 0.), [0, 0, 0, 12]);
    }
}
