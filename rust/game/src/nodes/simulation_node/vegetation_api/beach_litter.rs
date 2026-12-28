// SPDX-License-Identifier: GPL-3.0-or-later

//! What lies on a painted beach (`VEG-58`): pebbles, twigs, cones and needles, gathered where
//! older water left them and along the grass at the back, a few on the open sand between.
//!
//! The old water lines are the ones `beach_sand.gdshaderinc` draws: the same two heights over the
//! lake, bent and broken by the same noise, so the pieces lie on the dark line in the sand.

use super::*;
use crate::simulation::network::roadbed::RoadVec2;
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::water::WaterSystem;

/// Floats a piece packs: x, z, its ground where the terrain splits a source cell from (1, 0) to
/// (0, 1), its ground where it splits it from (0, 0) to (1, 1), the ground's rise along x and
/// along z, yaw, scale, kind.
const PIECE_FLOATS: usize = 9;
/// Spacing of the candidates, each moved within its cell.
const CELL_M: f32 = 0.4;
/// The largest square answered.
const MAX_SPAN_M: f32 = 64.0;
/// Pieces keep this far from a road.
const ROAD_GAP_M: f64 = 1.0;
// Heights over the lake of the shader's two old water lines, and how high a belt the pieces cover.
const LINES_M: [f32; 2] = [0.50, 0.86];
const LINE_HALF_M: f32 = 0.05;
const SALT: u32 = 5801;

/// Kinds in the renderer's order (beach_litter.gd `KINDS`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Pebble,
    Twig,
    Cone,
    Needles,
}

// The shaders' hash12 and noise2d (ground_grass.gdshaderinc).
fn shader_noise(x: f32, z: f32) -> f32 {
    let hash = |x: f32, z: f32| {
        let fract = |v: f32| v - v.floor();
        let (a, b) = (fract(x * 0.1031), fract(z * 0.1031));
        let d = a * (b + 33.33) + b * (a + 33.33) + a * (a + 33.33);
        fract((a + b + 2.0 * d) * (a + d))
    };
    let (i, j) = (x.floor(), z.floor());
    let (f, g) = (x - i, z - j);
    let (u, v) = (f * f * (3.0 - 2.0 * f), g * g * (3.0 - 2.0 * g));
    let near = hash(i, j) + (hash(i + 1.0, j) - hash(i, j)) * u;
    let far = hash(i, j + 1.0) + (hash(i + 1.0, j + 1.0) - hash(i, j + 1.0)) * u;
    near + (far - near) * v
}

fn smoothstep(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How likely a candidate holds a piece, and the running shares of the kinds there: pebble, twig,
/// cone, the rest needles. `above` is the ground's height over the lake beside it, if there is one.
fn chance(share: f32, above: Option<f32>, x: f32, z: f32) -> (f32, [f32; 3]) {
    // beach_sand's `mid` and `fine`.
    let mid = shader_noise(
        (0.80 * x - 0.60 * z) * 0.24 + 7.0,
        (0.60 * x + 0.80 * z) * 0.24 + 31.0,
    );
    let fine = shader_noise((0.28 * x - 0.96 * z) * 1.7, (0.96 * x + 0.28 * z) * 1.7);
    let mut line = 0.0f32;
    if let Some(above) = above {
        if above < 0.03 {
            return (0.0, [0.0; 3]);
        }
        let above = above + 0.30 * (mid - 0.5) + 0.10 * (fine - 0.5);
        for (height, broken) in LINES_M.into_iter().zip([fine, mid]) {
            let off = (above - height) / LINE_HALF_M;
            line = line.max((-off * off).exp() * smoothstep(0.35, 0.62, broken));
        }
    }
    // The sand's edge wanders about a half share (beach_edge); past it the grass hides a piece.
    let edge = smoothstep(0.30, 0.48, share) * (1.0 - smoothstep(0.62, 0.88, share));
    let open = 0.010 * smoothstep(0.5, 0.8, share);
    let at_line = 0.42 * line * smoothstep(0.4, 0.7, share);
    let at_edge = 0.16 * edge * smoothstep(0.35, 0.65, mid);
    if at_line > at_edge.max(open) {
        (at_line, [0.10, 0.34, 0.40])
    } else if at_edge > open {
        (at_edge, [0.14, 0.40, 0.58])
    } else {
        (open, [0.62, 0.88, 0.94])
    }
}

/// The ground at a point as the terrain draws it, by each of its two splits of a source cell.
fn drawn_heights(terrain: &TerrainSystem, x: f32, z: f32) -> [f32; 2] {
    let (gx, gz) = terrain.world_to_grid_coords(x, z);
    let (x0, z0) = (gx.floor(), gz.floor());
    let (f, g) = (gx - x0, gz - z0);
    let at = |i: f32, j: f32| terrain.get_height_interpolated(x0 + i, z0 + j);
    let (a, b, c, d) = (at(0.0, 0.0), at(1.0, 0.0), at(0.0, 1.0), at(1.0, 1.0));
    [
        if f + g <= 1.0 {
            a + (b - a) * f + (c - a) * g
        } else {
            d + (c - d) * (1.0 - f) + (b - d) * (1.0 - g)
        },
        if f >= g {
            a + (b - a) * f + (d - b) * g
        } else {
            a + (d - c) * f + (c - a) * g
        },
    ]
}

/// The pieces on the `span` metre square at `origin`, [`PIECE_FLOATS`] each. The same square gives
/// the same pieces, and touching squares share none. O(candidates x samples in a beach's reach)
/// near a beach, one box read of the land types elsewhere.
fn pieces(
    map: &crate::simulation::biome::BiomeMap,
    terrain: &TerrainSystem,
    water: &WaterSystem,
    blocked: impl Fn(f32, f32) -> bool,
    origin: Vector2,
    span: f32,
) -> Vec<f32> {
    let mut packed = Vec::new();
    let max = (origin.x + span, origin.y + span);
    let Some(field) = BeachField::over(map, (origin.x, origin.y), max) else {
        return packed;
    };
    let sample = |x, z| {
        let (wx, wz) = terrain.grid_to_world_coords(x, z);
        terrain.sample_height_world(wx, wz)
    };
    let cells = |low: f32| (low / CELL_M).floor() as i32..=((low + span) / CELL_M).floor() as i32;
    for j in cells(origin.y) {
        for i in cells(origin.x) {
            let x = (i as f32 + unit(i, j, SALT)) * CELL_M;
            let z = (j as f32 + unit(i, j, SALT + 1)) * CELL_M;
            if x < origin.x || x >= max.0 || z < origin.y || z >= max.1 {
                continue;
            }
            let share = field.share(x, z);
            if share < 0.3 {
                continue;
            }
            let heights = drawn_heights(terrain, x, z);
            let above = water
                .visible_surface_world(x, z, sample)
                .map(|level| heights[0] - level);
            let (chance, kinds) = chance(share, above, x, z);
            if unit(i, j, SALT + 2) >= chance || blocked(x, z) {
                continue;
            }
            let pick = unit(i, j, SALT + 3);
            let kind = [Kind::Pebble, Kind::Twig, Kind::Cone]
                .into_iter()
                .zip(kinds)
                .find(|&(_, upto)| pick < upto)
                .map_or(Kind::Needles, |(kind, _)| kind);
            let size = unit(i, j, SALT + 4);
            let rise = |dx: f32, dz: f32| {
                terrain.sample_height_world(x + dx, z + dz)
                    - terrain.sample_height_world(x - dx, z - dz)
            };
            let piece: [f32; PIECE_FLOATS] = [
                x,
                z,
                heights[0],
                heights[1],
                rise(0.5, 0.0),
                rise(0.0, 0.5),
                unit(i, j, SALT + 5) * std::f32::consts::TAU,
                // Many small, a few large.
                0.6 + 0.9 * size * size,
                kind as u8 as f32,
            ];
            packed.extend(piece);
        }
    }
    packed
}

#[godot_api(secondary)]
impl SimulationNode {
    /// The litter of the painted beaches on the `span` metre square at `origin` (`VEG-58`), nine
    /// floats a piece: x, z, the ground there on a patch the terrain draws as its plane mesh, the
    /// ground on one it draws as graded cells (terrain.gd `drawn_ground`), its rise along x and
    /// along z, yaw, scale and kind (0 pebble, 1 twig, 2 cone, 3 needles). Empty for a bad square,
    /// over 64 m or without a beach in reach. From the per-frame publication, never the core
    /// lock; a 32 m square is 6,400 candidates.
    #[func]
    pub fn get_beach_litter(&self, origin: Vector2, span: f32) -> PackedFloat32Array {
        if !origin.is_finite() || !(0.0..=MAX_SPAN_M).contains(&span) || span == 0.0 {
            return PackedFloat32Array::new();
        }
        let Some(view) = self.frame_queries().surface else {
            return PackedFloat32Array::new();
        };
        let road = |x: f32, z: f32| {
            view.roadbed().any_exposed_band_near_disc(
                RoadVec2::new(x.into(), z.into()),
                ROAD_GAP_M,
                |_| true,
            )
        };
        let map = self.biome_map();
        let packed = pieces(&map, view.terrain(), view.water(), road, origin, span);
        PackedFloat32Array::from(packed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::biome::{Biome, BiomeMap};

    // `VEG-58`: litter lies on a beach alone, the same however it is asked for, on drawn ground.
    #[test]
    fn a_beach_has_litter_and_the_meadow_beside_it_none() {
        let core = crate::nodes::simulation_node::fixtures::vegetation_test_core(Default::default());
        let mut map = BiomeMap::from_world_config(&core.config);
        let ask = |map: &BiomeMap, x: f32, span: f32| {
            let origin = Vector2::new(x, 0.0);
            pieces(
                map,
                &core.heightmap,
                &core.watermap,
                |_, _| false,
                origin,
                span,
            )
        };
        let (w, h) = map.grid_dimensions();
        let dense = |beach: bool| -> Vec<u8> {
            (0..w * h)
                .map(
                    |i| match beach && map.sample_position(i % w, i / w).0 < 0.0 {
                        true => Biome::Beach as u8,
                        false => Biome::Meadow as u8,
                    },
                )
                .collect()
        };
        let (meadow, beach) = (dense(false), dense(true));
        map.replace_from_dense(&meadow).unwrap();
        assert!(ask(&map, -32.0, 32.0).is_empty(), "no beach");
        map.replace_from_dense(&beach).unwrap();
        let whole = ask(&map, -32.0, 64.0);
        let rows = whole.as_chunks::<PIECE_FLOATS>().0;
        assert!((20..400).contains(&rows.len()), "{} pieces", rows.len());
        for row in rows {
            assert!(row[0] < 8.0, "on the meadow at {}", row[0]);
            assert!((row[2] - 400.0).abs() < 0.01 && (row[3] - 400.0).abs() < 0.01);
            assert!((0.6..=1.5).contains(&row[7]) && (0.0..=3.0).contains(&row[8]));
        }
        // Two halves hold what the whole does.
        let mut halves = 0;
        for (x, z) in [(-32.0, 0.0), (0.0, 0.0), (-32.0, 32.0), (0.0, 32.0)] {
            let origin = Vector2::new(x, z);
            halves += pieces(
                &map,
                &core.heightmap,
                &core.watermap,
                |_, _| false,
                origin,
                32.0,
            )
            .len();
        }
        assert_eq!(halves, whole.len());
        // A road keeps its gap.
        let origin = Vector2::new(-32.0, 0.0);
        assert!(
            pieces(
                &map,
                &core.heightmap,
                &core.watermap,
                |_, _| true,
                origin,
                32.0
            )
            .is_empty()
        );
    }

    #[test]
    fn beach_litter_gathers_on_the_old_water_lines() {
        // Averaged over the noise that bends and breaks the lines.
        let mean = |above: f32| {
            (0..400)
                .map(|i| chance(1.0, Some(above), i as f32 * 1.7, i as f32 * 0.9).0)
                .sum::<f32>()
                / 400.0
        };
        assert_eq!(mean(-0.2), 0.0, "in the water");
        assert!(mean(0.5) > 3.0 * mean(1.6), "{} {}", mean(0.5), mean(1.6));
    }
}
