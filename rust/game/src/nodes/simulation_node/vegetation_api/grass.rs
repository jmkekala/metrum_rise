// SPDX-License-Identifier: GPL-3.0-or-later

//! Grass maintenance from saved paint, occupied lots and exposed road bands, and the painted
//! beaches' sand.

use super::{VegetationWorld, land_cover, world::VegetationPatchInputs};
use crate::simulation::biome::Biome;
use crate::simulation::biome::beach::BeachField;
use crate::simulation::network::roadbed::RoadVec2;
use crate::simulation::vegetation::value_noise;
use godot::prelude::Vector2;
use rayon::prelude::*;

// Four two-metre samples per crown texel, including its shared patch border.
const N: usize = 4;
const STEP: f32 = land_cover::TEXEL_M / N as f32;
const STRIP: f64 = 2.0;
// Less care and a higher cut than a yard, even under roadside crowns.
const VERGE: [u8; 2] = [106, 22];
// The paint is stored on an 8 m lattice. Reading it a few metres off, by smooth noise of about
// 11 m wavelength, turns the lattice's stair steps along a stroke into an uneven mown edge.
const EDGE_WARP_M: f32 = 3.2;
const EDGE_WAVE_M: f32 = 11.0;

/// Four bytes a sample: care, height in centimetres, forest exclusion, and the ground that is not
/// beach sand (255 everywhere but on a beach, so the renderer's opaque default texture means no
/// sand). Empty where nothing maintains the ground, no road runs and no beach is in reach.
pub(super) fn bake(world: &VegetationPatchInputs, origin: Vector2, span: f32) -> Vec<u8> {
    let (first, end) = land_cover::texel_span(origin, span);
    let width = (end.x - first.x) as usize;
    let height = (end.y - first.y) as usize;
    let low = first * land_cover::TEXEL_M;
    let high = end * land_cover::TEXEL_M;
    let map = world.biome_map();
    let centre = (low + high) * 0.5;
    let radius = (high.x - low.x).max(high.y - low.y) * 0.5;
    let painted = map
        .sample_range((centre.x, centre.y), radius + land_cover::TEXEL_M)
        .is_some_and(|(xs, mut zs)| {
            zs.any(|z| {
                xs.clone()
                    .any(|x| map.class_at_sample(x, z).grass_care()[0] > 0)
            })
        });
    let lots = world.lots();
    let roads = world.roadbed();
    let paved = roads.any_exposed_top_triangle_points_in_bounds(
        [
            low.x as f64 - STRIP,
            low.y as f64 - STRIP,
            high.x as f64 + STRIP,
            high.y as f64 + STRIP,
        ],
        |_| true,
    );
    let beach = BeachField::over(map, (low.x, low.y), (high.x, high.y));
    if !painted && lots.is_empty() && !world.has_shed_lawns() && !paved && beach.is_none() {
        return Vec::new();
    }
    let stride = width * N * 4;
    let mut field = vec![0; stride * height * N];
    crate::thread_pools::install(|| {
        field
            .par_chunks_mut(stride * N)
            .enumerate()
            .for_each(|(z, rows)| {
                for x in 0..width {
                    let corner = low + Vector2::new(x as f32, z as f32) * land_cover::TEXEL_M;
                    let road = paved
                        && roads.any_exposed_band_near_disc(
                            RoadVec2::new(corner.x as f64 + 4.0, corner.y as f64 + 4.0),
                            STRIP + 6.0,
                            |_| true,
                        );
                    for j in 0..N {
                        for i in 0..N {
                            let p = corner
                                + (Vector2::new(i as f32, j as f32) + Vector2::splat(0.5)) * STEP;
                            let mut care = if painted {
                                let (u, v) = (p.x / EDGE_WAVE_M, p.y / EDGE_WAVE_M);
                                let warp = Vector2::new(
                                    value_noise(u, v, 617) - 0.5,
                                    value_noise(u, v, 619) - 0.5,
                                ) * (2.0 * EDGE_WARP_M);
                                let site = map.biome_at(p.x + warp.x, p.y + warp.y);
                                let a = site.primary.grass_care();
                                let b = site.secondary.grass_care();
                                // Preserve the brush blend across sample boundaries.
                                let t = site.blend;
                                std::array::from_fn(|k| {
                                    let start = f32::from(a[k]);
                                    (start + (f32::from(b[k]) - start) * t).round() as u8
                                })
                            } else {
                                Biome::Meadow.grass_care()
                            };
                            let verge = road
                                && roads.any_exposed_band_near_disc(
                                    RoadVec2::new(p.x.into(), p.y.into()),
                                    STRIP,
                                    |_| true,
                                );
                            if care[0] == 0 && (verge || world.on_lot(p) || world.on_shed_lawn(p)) {
                                care = if verge { VERGE } else { Biome::Lawn.grass_care() };
                            }
                            let k = j * stride + 4 * (x * N + i);
                            rows[k..k + 2].copy_from_slice(&care);
                            rows[k + 2] = if verge { 255 } else { 255 - lots.share(p) };
                            let sand = beach.as_ref().map_or(0.0, |field| field.share(p.x, p.y));
                            rows[k + 3] = 255 - (sand * 255.0).round() as u8;
                        }
                    }
                }
            });
    });
    field
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{commit_vegetation_test_road, core};
    use super::*;
    use godot::prelude::Vector3;

    #[test]
    fn grass_care_rebuilds_after_strokes_roads_and_undo() {
        let mut core = core();
        core.precompute_road_mesh_data();
        let origin = Vector2::splat(-32.0);
        let build = |core: &mut crate::nodes::sim::core::SimCore| {
            let inputs = VegetationPatchInputs::take(core, origin, 64.0).unwrap();
            bake(&inputs, origin, 64.0)
        };
        let before = build(&mut core);
        core.paint_biome_internal(Vector2::ZERO, 16.0, Biome::Lawn as u8, 0)
            .unwrap();
        let lawn = build(&mut core);
        let lawn_texels = lawn.as_chunks::<4>().0;
        assert!(lawn_texels.iter().any(|t| t[..2] == Biome::Lawn.grass_care()));
        assert!(lawn_texels.iter().all(|t| t[2] == 0 && t[3] == 255));
        assert_eq!(lawn, build(&mut core));
        assert!(core.undo_action_internal());
        assert_eq!(before, build(&mut core));
        // A beach bakes sand and no mown grass, and its undo leaves nothing.
        core.paint_biome_internal(Vector2::ZERO, 16.0, Biome::Beach as u8, 0)
            .unwrap();
        let beach = build(&mut core);
        let beach_texels = beach.as_chunks::<4>().0;
        assert!(beach_texels.iter().any(|t| t[3] < 10));
        assert!(beach_texels.iter().any(|t| t[3] == 255));
        assert!(beach_texels.iter().all(|t| t[0] == 0));
        assert!(core.undo_action_internal());
        assert_eq!(before, build(&mut core));
        commit_vegetation_test_road(
            &mut core,
            [
                Vector3::new(-90.0, 400.0, 0.0),
                Vector3::new(90.0, 400.0, 0.0),
            ],
        );
        core.precompute_road_mesh_data();
        let verge = build(&mut core);
        let texels = verge.as_chunks::<4>().0;
        assert!(texels.iter().any(|t| t[..2] == VERGE && t[2] == 255));
        assert!(texels.iter().any(|t| t[..2] == Biome::Meadow.grass_care() && t[2] == 0));
        assert!(core.undo_action_internal());
        core.precompute_road_mesh_data();
        assert_eq!(before, build(&mut core));
    }
}
