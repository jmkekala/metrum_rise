// SPDX-License-Identifier: GPL-3.0-or-later

//! Exposed slabs in a patch's land-cover snapshot. Coordinates stay world locked.

use super::*;

use crate::simulation::biome::BiomeMap;
use crate::simulation::network::roadbed::{RoadVec2, RoadbedSystem};
use crate::simulation::vegetation::value_noise;
pub(in crate::nodes::simulation_node) use picking::pick;

pub(super) mod cut;
mod picking;

struct Profile {
    spacing: f32,
    roundness: f32,
    relief: f32,
    scarp: f32,
}

const LAKE: Profile = Profile {
    spacing: 12.5,
    roundness: 0.62,
    relief: 1.50,
    scarp: 0.32,
};

// Distance inside a joint set, with a steep lee edge and a longer polished back.
fn rib(t: f32, lee: f32) -> f32 {
    let f = t - t.floor();
    let x = (f / lee).min((1.0 - f) / (1.0 - lee));
    x * (2.0 - x)
}

fn rise(map: &BiomeMap, p: Vector2, exposure: f32) -> f32 {
    if exposure < 0.085 {
        return -0.45;
    }
    let u = p.x * 0.868 + p.y * 0.497;
    let v = p.y * 0.868 - p.x * 0.497;
    let fold = value_noise(u / 23.0, v / 17.0, 831);
    let breakage = value_noise(u / 6.0, v / 3.0, 931);
    let shear = value_noise(u / 13.0, v / 9.0, 291);
    let a = rib(
        (v + 10.0 * fold + 1.15 * breakage + 2.8 * shear) / LAKE.spacing,
        LAKE.scarp,
    );
    let b = rib(
        (u + 0.37 * v + 5.0 * fold + 1.8 * shear) / (LAKE.spacing * 1.28),
        0.45,
    );
    let mut dome = a * (0.20 + 0.80 * b);
    // Wide strokes remove the natural interruptions between ribs. Cross
    // them with broader oblique beds and let some panels lie nearly flat.
    let paint = if exposure > 0.65 {
        map.painted_rock_share(p.x, p.y) * ((exposure - 0.65) / 0.35).min(1.0)
    } else {
        0.0
    };
    if paint > 0.0 {
        let grain = value_noise(u / 22.0, v / 26.0, 504);
        let bed = rib((u - 0.62 * v + 8.0 * shear) / (1.85 * LAKE.spacing), 0.58);
        let cross = ((grain - 0.18) * 1.65).clamp(0.0, 1.0);
        let strength = ((fold + 0.4 * grain - 0.42) * 1.9).clamp(0.0, 1.0);
        let panel = (dome + (bed - dome) * cross) * strength;
        dome += (panel - dome) * paint;
    }
    // A transverse fracture leaves an occasional upstanding block at the joint.
    let block = ((shear + breakage - 1.23) * 3.5).clamp(0.0, 1.0);
    let crest = dome + (1.0 - LAKE.roundness) * dome * (1.0 - dome);
    let edge = (exposure * 2.55 + breakage * 0.48 - 0.88).clamp(-0.45, 1.0);
    (LAKE.relief
        * (0.18 + crest * (0.42 + 0.76 * fold) + 0.13 * breakage + 0.34 * block)
        * edge.max(0.0)
        + edge.min(0.0)
        - 0.34
        + 0.14 * breakage)
        .max(-0.45)
}

fn faces<T: Copy>([a, b, c, d]: [T; 4], y: impl Fn(T) -> f32) -> [[T; 3]; 2] {
    if (y(a) - y(d)).abs() < (y(b) - y(c)).abs() {
        [[a, b, d], [a, d, c]]
    } else {
        [[a, b, c], [b, d, c]]
    }
}

fn vertex_xz(q: Vector2) -> Vector2 {
    let jitter = |salt| (unit(q.x as i32, q.y as i32, salt) - 0.5) * 0.48;
    q + Vector2::new(
        if q.x as i32 % 8 == 0 {
            0.0
        } else {
            jitter(381)
        },
        if q.y as i32 % 8 == 0 {
            0.0
        } else {
            jitter(932)
        },
    )
}

// Exposure only gates the triangle query. In particular a high-exposure
// hollow below the soil surface must still admit roots and litter.
pub(super) fn reserved(world: &impl VegetationWorld, p: Vector2) -> bool {
    let map = world.biome_map();
    if map.exposure_at(p.x, p.y) == 0.0 {
        return false;
    }
    let height = |q: Vector2| world.terrain().sample_height_world(q.x, q.y);
    top(world.roadbed(), map, p, height) > height(p)
}

// Reproduce the near mesh's diagonal and barycentric height. Jitter is under
// a quarter metre so only cells touching this 3 x 3 neighbourhood can contain p.
fn top(
    roads: &RoadbedSystem,
    map: &crate::simulation::biome::BiomeMap,
    p: Vector2,
    height: impl Fn(Vector2) -> f32,
) -> f32 {
    let ground = height(p);
    let mut points = [Vector3::ZERO; 16];
    // Skip vertices which cannot belong to a containing cell even
    // under maximum jitter. Most roots need only four heights.
    let anchor = p.floor();
    let min = (p - anchor + Vector2::splat(0.76)).floor();
    let max = (p - anchor + Vector2::splat(1.24)).floor();
    for (i, point) in points.iter_mut().enumerate() {
        let x = (i % 4) as f32;
        let z = (i / 4) as f32;
        if x < min.x || z < min.y || x > max.x + 1.0 || z > max.y + 1.0 {
            continue;
        }
        let q = vertex_xz(anchor + Vector2::new(x - 1.0, z - 1.0));
        *point = Vector3::new(
            q.x,
            height(q) + back_height(roads, map, q, map.exposure_at(q.x, q.y)),
            q.y,
        );
    }
    for k in [0, 1, 2, 4, 5, 6, 8, 9, 10] {
        let x = (k % 4) as f32;
        let z = (k / 4) as f32;
        if x < min.x || z < min.y || x > max.x || z > max.y {
            continue;
        }
        let [a, b, c, d] = [k, k + 1, k + 4, k + 5].map(|i| points[i]);
        for [a, b, c] in faces([a, b, c, d], |v| v.y) {
            let xz = |v: Vector3| Vector2::new(v.x, v.z);
            let u = xz(b - a);
            let v = xz(c - a);
            let w = p - xz(a);
            let x = w.cross(v) / u.cross(v);
            let y = u.cross(w) / u.cross(v);
            if x >= -0.00001 && y >= -0.00001 && x + y <= 1.00001 {
                return ground.max(a.y + x * (b.y - a.y) + y * (c.y - a.y));
            }
        }
    }
    ground
}

/// The top of the open ground at `p` of a published `surface`, with the bedrock `map` lays over it.
pub(super) fn surface_top(
    surface: &crate::nodes::sim::core::SurfaceView,
    map: Option<&crate::simulation::biome::BiomeMap>,
    p: Vector2,
) -> f32 {
    let height = |q| surface.height_at(q);
    match map {
        Some(map) if map.exposure_at(p.x, p.y) > 0.0 => top(surface.roadbed(), map, p, height),
        _ => height(p),
    }
}

impl SimulationNode {
    /// Camera clearance uses the published world even before patch streaming starts.
    pub(crate) fn camera_ground(&self, p: Vector2) -> f32 {
        let snapshot = self.snapshot.read().unwrap();
        let Some(surface) = &snapshot.queries.surface else {
            return 0.0;
        };
        surface_top(surface, snapshot.biome_map.as_deref(), p)
    }

    /// `y`, or the top of the bedrock over it where `y` is the open ground at `p`.
    pub(crate) fn on_bedrock(&self, p: Vector2, y: f32) -> f32 {
        let snapshot = self.snapshot.read().unwrap();
        let (Some(surface), Some(map)) = (&snapshot.queries.surface, &snapshot.biome_map) else {
            return y;
        };
        let height = |q| surface.height_at(q);
        if map.exposure_at(p.x, p.y) == 0.0 || (height(p) - y).abs() > 0.05 {
            return y;
        }
        top(surface.roadbed(), map, p, height).max(y)
    }

    /// The height of the broad shape of the land within `radius` of `p`: the mean of the middle
    /// part of the heights there, so a pit or a mound on less than about a third of the area
    /// does not count (`TERRAIN-102`). Continuous in `p` and `radius`. O(1): 32 height queries.
    pub(crate) fn camera_broad_ground(&self, p: Vector2, radius: f32) -> f32 {
        const POINTS: usize = 32;
        const LEFT_OUT: usize = 11;
        // The golden angle spreads the points evenly over the disc.
        const TURN: f32 = 2.399_963_2;
        let snapshot = self.snapshot.read().unwrap();
        let Some(surface) = &snapshot.queries.surface else {
            return 0.0;
        };
        let mut heights = [0.0; POINTS];
        for (k, height) in heights.iter_mut().enumerate() {
            let away = radius * ((k as f32 + 0.5) / POINTS as f32).sqrt();
            *height = surface.height_at(p + Vector2::from_angle(k as f32 * TURN) * away);
        }
        heights.sort_unstable_by(f32::total_cmp);
        let middle = &heights[LEFT_OUT..POINTS - LEFT_OUT];
        middle.iter().sum::<f32>() / middle.len() as f32
    }
}

#[derive(Default, Debug, PartialEq)]
pub(super) struct Slabs {
    positions: Vec<Vector3>,
    normals: Vec<Vector3>,
    // Signed rise for soil cover and height relative to the nearest wet sample.
    heights: Vec<Vector2>,
    // MultiMesh transforms on dry benches with soil pockets.
    ledges: Vec<f32>,
    near: Vec<i32>,
    far: Vec<i32>,
}

fn natural(class: GroundClass, road: bool, occupied: bool) -> bool {
    matches!(class, GroundClass::Natural | GroundClass::Graded) && !road && !occupied
}

// A blasted lip leaves a broken course of blocks on existing exposed
// backs. Fade it into the natural relief within one biome texel.
fn back_height(roads: &RoadbedSystem, map: &BiomeMap, p: Vector2, exposure: f32) -> f32 {
    let h = rise(map, p, exposure);
    if h <= 0.0 {
        return h;
    }
    let Some(offset) = roads.cut_offset(RoadVec2::new(p.x.into(), p.y.into()), 8.0) else {
        return h;
    };
    let distance = offset.length() as f32;
    let rim = ((8.0 - distance) / 4.0).min(1.0) * (distance - 0.5).clamp(0.0, 1.0);
    let joint = value_noise(p.x * 0.48, p.y * 0.48, 641);
    let blocks = (joint * 4.0).floor() * 0.26;
    h + rim * (h * 0.95).min(1.0) * (0.72 + blocks)
}

// Keep the crest of exposed granite when the grader cuts below it. Fill
// buries the slab. Do not turn buried hollows into rock on an excavated bank.
fn relief(world: &impl VegetationWorld, p: Vector2, ground: f32, exposure: f32) -> f32 {
    let h = back_height(world.roadbed(), world.biome_map(), p, exposure);
    let delta = world.terrain().sample_height_world(p.x, p.y) - ground;
    h + delta.min(0.0) + delta.max(0.0) * (h * 5.0).clamp(0.0, 1.0)
}

fn available(
    world: &impl VegetationWorld,
    surface: &GradedSurface<'_>,
    scratch: &mut QueryScratch,
    p: Vector2,
) -> bool {
    natural(
        surface.mask_near(p.x.into(), p.y.into(), scratch),
        world.roadbed().any_exposed_band_near_disc(
            RoadVec2::new(p.x.into(), p.y.into()),
            cut::setback(p),
            |_| true,
        ),
        world.work_area_covers(p) || world.blocks_yard_plant(p) || world.in_yard_planting(p),
    )
}

// Authored rocks and their ghosts take the same five footprint heights.
pub(super) fn placement_height(world: &impl VegetationWorld, p: Vector2) -> f32 {
    let base = world.surface_height(p);
    let map = world.biome_map();
    if map.exposure_at(p.x, p.y) == 0.0 || world.blocks_yard_plant(p) || world.in_yard_planting(p) {
        return base;
    }
    let natural = world.terrain().sample_height_world(p.x, p.y);
    if base != natural {
        return base;
    }
    top(world.roadbed(), map, p, |q| {
        world.terrain().sample_height_world(q.x, q.y)
    })
}

impl Slabs {
    pub(super) fn publish(&self, data: &mut VarDictionary) {
        if !self.near.is_empty() {
            data.set(
                "slab_normals",
                PackedVector3Array::from(self.normals.as_slice()),
            );
            data.set("slabs", PackedVector3Array::from(self.positions.as_slice()));
            data.set(
                "slab_heights",
                PackedVector2Array::from(self.heights.as_slice()),
            );
            if !self.ledges.is_empty() {
                data.set("heath", PackedFloat32Array::from(self.ledges.as_slice()));
            }
            data.set("slab_near", PackedInt32Array::from(self.near.as_slice()));
            data.set("slab_far", PackedInt32Array::from(self.far.as_slice()));
        }
    }

    // One cheap field rejection per 8 m cell, then a metre lattice only over exposure.
    // Tile border samples are repeated so adjacent jobs need no neighbour mesh.
    pub(super) fn build(
        world: &impl VegetationWorld,
        origin: Vector2,
        span: f32,
    ) -> Self {
        let map = world.biome_map();
        let mut mesh = Self::default();
        let exposure = |p: Vector2| map.exposure_at(p.x, p.y);
        world.with_surface(|surface, scratch| {
            for j in 0..(span / 8.0) as i32 {
                for i in 0..(span / 8.0) as i32 {
                    let tile = origin + Vector2::new(i as f32, j as f32) * 8.0;
                    let at = |x: i32, z: i32| tile + Vector2::new(x as f32, z as f32);
                    if [at(0, 0), at(8, 0), at(0, 8), at(8, 8)]
                        .into_iter()
                        .all(|p| exposure(p) < 0.085)
                    {
                        continue;
                    }
                    surface.gather_near(
                        (tile.x + 4.0).into(),
                        (tile.y + 4.0).into(),
                        18.0,
                        scratch,
                    );
                    let mut lake = f32::NEG_INFINITY;
                    for z in -1..=2 {
                        for x in -1..=2 {
                            let p = at(x * 8, z * 8);
                            let depth = world.water_depth(p);
                            if depth > 0.001 {
                                lake = lake.max(
                                    depth
                                        + surface.ground_height_near(
                                            p.x.into(),
                                            p.y.into(),
                                            scratch,
                                        ) as f32,
                                );
                            }
                        }
                    }
                    let base = mesh.positions.len() as i32;
                    let mut open = [true; 81];
                    let free = |p: Vector2, scratch: &mut QueryScratch| {
                        // Painted parcel land (`docs/parcels.md` 18.4) keeps its ground.
                        !world.painted(p.x, p.y)
                            && available(world, surface, scratch, p)
                    };
                    // A one-sample halo gives identical normals on both sides of every tile.
                    let mut samples = [Vector3::ZERO; 121];
                    for z in -1..=9 {
                        for x in -1..=9 {
                            let q = at(x, z);
                            let p = vertex_xz(q);
                            let px = p.x.into();
                            let pz = p.y.into();
                            let ground = surface.ground_height_near(px, pz, scratch) as f32;
                            let h = relief(world, p, ground, exposure(p));
                            let point = Vector3::new(p.x, ground + h, p.y);
                            samples[((z + 1) * 11 + x + 1) as usize] = point;
                            if !(0..=8).contains(&x) || !(0..=8).contains(&z) {
                                continue;
                            }
                            open[(9 * z + x) as usize] = free(p, scratch);
                            mesh.positions.push(point);
                            mesh.heights
                                .push(Vector2::new(h, (ground + h - lake).clamp(-10.0, 10.0)));
                        }
                    }
                    for z in 1..=9 {
                        for x in 1..=9 {
                            let k = 11 * z + x;
                            let dx = samples[k + 1] - samples[k - 1];
                            let dz = samples[k + 11] - samples[k - 11];
                            mesh.normals.push(dz.cross(dx).normalized());
                        }
                    }
                    if open.contains(&false) {
                        if open.contains(&true) {
                            mesh.clip(world, base, &open, |p| free(p, scratch));
                        }
                    } else {
                        for (step, indices) in [(1, &mut mesh.near), (2, &mut mesh.far)] {
                            for z in (0..8).step_by(step) {
                                for x in (0..8).step_by(step) {
                                    let k = 9 * z + x;
                                    let [a, b, c, d] = [k, k + step, k + 9 * step, k + 10 * step]
                                        .map(|n| base + n as i32);
                                    if [a, b, c, d]
                                        .iter()
                                        .any(|&n| mesh.heights[n as usize].x > 0.0)
                                    {
                                        let tris =
                                            faces([a, b, c, d], |i| mesh.positions[i as usize].y);
                                        indices.extend_from_slice(tris.as_flattened());
                                    }
                                }
                            }
                        }
                    }
                    if mesh.near.last().is_none_or(|&n| n < base) {
                        mesh.normals.truncate(base as usize);
                        mesh.positions.truncate(base as usize);
                        mesh.heights.truncate(base as usize);
                    }
                }
            }
        });
        mesh
    }
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::live_floor_lattice;
    use super::*;
    use crate::simulation::parcels::blocks::WorldFrame;
    use crate::simulation::parcels::book::ParcelBook;
    use crate::simulation::parcels::land_use::LandUse;

    #[test]
    fn bedrock_yields_to_engineered_ground() {
        assert!(natural(GroundClass::Natural, false, false));
        for class in [GroundClass::Road, GroundClass::Pad] {
            assert!(!natural(class, false, false));
        }
        assert!(!natural(GroundClass::Natural, true, false));
        assert!(!natural(GroundClass::Natural, false, true));
    }

    #[test]
    fn bedrock_mesh_after_strokes_and_undo_matches_fresh_exposure() {
        use crate::nodes::sim::editing::TerrainBrushMode;
        use crate::simulation::biome::{Biome, BiomeMap, bedrock::rebuild_all};
        use std::sync::Arc;

        let mut core = crate::nodes::simulation_node::vegetation_api::fixtures::core();
        core.biome_map = Arc::new(BiomeMap::from_world_config(&core.config));
        prepare_sites(&mut core);
        let fresh = |core: &SimCore| {
            let mut map = (*core.biome_map).clone();
            rebuild_all(
                &mut map,
                &core.heightmap,
                &core.watermap,
                core.vegetation.config.seed,
            );
            Arc::new(map)
        };
        core.biome_map = fresh(&core);
        let compare = |core: &mut SimCore| {
            let build = |core: &SimCore| Slabs::build(core, Vector2::splat(-32.0), 64.0);
            let local = build(core);
            let saved = core.biome_map.clone();
            core.biome_map = fresh(core);
            assert_eq!(build(core), local);
            core.biome_map = saved;
            local
        };
        let flat = compare(&mut core);
        let paint = crate::simulation::biome::ROCK_ADD;
        core.paint_biome_internal(Vector2::ZERO, 48.0, paint, 8)
            .unwrap();
        assert!(core.end_biome_stroke_internal());
        assert_eq!(core.biome_map.painted_rock_share(0.0, 0.0), 1.0);
        assert!(!compare(&mut core).near.is_empty());
        assert!(core.undo_action_internal());
        assert_eq!(compare(&mut core), flat);
        core.begin_game_terrain_stroke(
            TerrainBrushMode::Raise,
            Vector2::ZERO,
            50.0,
            2.0,
            Vector3::ZERO,
            Vector3::ZERO,
        );
        for _ in 0..60 {
            core.game_terrain_stroke_step(Vector2::ZERO, 1.0 / 30.0);
        }
        assert!(core.finish_game_terrain_stroke());
        let raised = compare(&mut core);
        core.paint_biome_internal(Vector2::ZERO, 70.0, Biome::RockyForest as u8, 9)
            .unwrap();
        assert!(core.end_biome_stroke_internal());
        assert!(!compare(&mut core).near.is_empty());
        assert!(core.undo_action_internal());
        assert_eq!(compare(&mut core), raised);
        assert!(core.undo_action_internal());
        assert_eq!(compare(&mut core), flat);
    }

    #[test]
    #[ignore = "writes the three road-cut stills worlds into METRUM_CUT_DIR"]
    fn bedrock_cut_stills() {
        use crate::nodes::sim::editing::TerrainBrushMode;
        use crate::simulation::biome::Biome;

        let dir = std::path::PathBuf::from(std::env::var_os("METRUM_CUT_DIR").unwrap());
        let save = |core: &mut SimCore, name: &str| {
            let path = dir.join(format!("{name}.sqlite"));
            core.save_game_settled(path.to_str().unwrap(), None)
                .unwrap();
        };
        let mut core = crate::nodes::simulation_node::vegetation_api::fixtures::core();
        core.create_blank_world_internal(2560.0, 2560.0, 8.0, 400.0)
            .unwrap();
        core.begin_game_terrain_stroke(
            TerrainBrushMode::Raise,
            Vector2::ZERO,
            48.0,
            2.0,
            Vector3::ZERO,
            Vector3::ZERO,
        );
        for _ in 0..3 {
            core.game_terrain_stroke_step(Vector2::ZERO, 1.0 / 30.0);
        }
        assert!(core.finish_game_terrain_stroke());
        core.paint_biome_internal(Vector2::ZERO, 70.0, Biome::RockyForest as u8, 9)
            .unwrap();
        assert!(core.end_biome_stroke_internal());
        let build = |core: &SimCore| Slabs::build(core, Vector2::splat(-32.0), 64.0);
        let before = build(&core);
        assert!(!before.near.is_empty());
        save(&mut core, "before");
        crate::nodes::simulation_node::vegetation_api::fixtures::commit_vegetation_test_road(
            &mut core,
            [
                Vector3::new(-90.0, 400.0, -18.0),
                Vector3::new(90.0, 400.0, 18.0),
            ],
        );
        assert_ne!(build(&core), before);
        save(&mut core, "built");
        assert!(core.undo_action_internal());
        core.precompute_road_mesh_data();
        assert_eq!(build(&core), before);
        save(&mut core, "removed");
    }

    #[test]
    fn bedrock_rebuild_is_repeatable() {
        let mut core = crate::nodes::simulation_node::vegetation_api::fixtures::core();
        core.biome_map = std::sync::Arc::new(
            crate::simulation::biome::BiomeMap::from_world_config(&core.config),
        );
        prepare_sites(&mut core);
        let build = |core: &SimCore| Slabs::build(core, Vector2::ZERO, 32.0);
        let before = build(&core);
        let map = core.biome_map.clone();
        let (w, h) = map.grid_dimensions();
        // This fringe exceeded the old 10% cutoff but cannot lift any vertex.
        std::sync::Arc::make_mut(&mut core.biome_map)
            .replace_exposure_from_dense(&vec![32; w * h])
            .unwrap();
        let soil = live_floor_lattice(&core, Vector2::ZERO, 16.0, 1.0);
        assert!(soil.open.contains(&1));
        assert!(!soil.open.contains(&2));
        std::sync::Arc::make_mut(&mut core.biome_map)
            .replace_exposure_from_dense(&vec![255; w * h])
            .unwrap();
        let exposed = build(&core);
        assert!(!exposed.near.is_empty());
        assert_eq!(build(&core), exposed);
        for face in exposed.near.as_chunks::<3>().0 {
            let [a, b, c] = face.map(|i| exposed.positions[i as usize]);
            let centre = (a + b + c) / 3.0;
            let p = Vector2::new(centre.x, centre.z);
            let floor = top(core.roadbed(), core.biome_map(), p, |q| {
                core.heightmap.sample_height_world(q.x, q.y)
            });
            assert!(floor >= centre.y - 0.001);
            let ground = core.heightmap.sample_height_world(p.x, p.y);
            if (centre.y - ground).abs() > 0.001 {
                assert_eq!(reserved(&core, p), centre.y > ground);
            }
        }
        let floor = live_floor_lattice(&core, Vector2::ZERO, 16.0, 1.0);
        assert!(!floor.open.contains(&1));
        assert!(floor.open.contains(&2));
        let p = Vector2::new(4.5, 5.5);
        let y = top(core.roadbed(), core.biome_map(), p, |q| {
            core.heightmap.sample_height_world(q.x, q.y)
        });
        let target = Vector3::new(p.x, y, p.y);
        for dir in [Vector3::DOWN, Vector3::new(0.2, -1.0, 0.1)] {
            let eye = target - dir * 8.0;
            let hit = pick(&core, eye, dir, None).unwrap();
            assert!(hit.distance_to(target) < 0.001);
            let nearer = eye + dir;
            assert_eq!(pick(&core, eye, dir, Some(nearer)), Some(nearer));
        }
        // A painted lot over [8, 24) keeps its ground: no rock there.
        core.parcels = ParcelBook::new(WorldFrame::of_world(&core.config));
        let raster = core.parcels.raster_mut_for_test();
        let (a, b) = (
            super::painted_land::texel_of(raster, 8.0, 8.0),
            super::painted_land::texel_of(raster, 23.9, 23.9),
        );
        for j in a[1]..=b[1] {
            for i in a[0]..=b[0] {
                raster.set([i, j], Some(LandUse::ResidentialLow)).unwrap();
            }
        }
        let vacant = Slabs::build(&core, Vector2::ZERO, 32.0);
        assert!(vacant.near.len() < exposed.near.len());
        assert!(vacant.near.iter().chain(&vacant.far).all(|&i| {
            let p = vacant.positions[i as usize];
            // The paint is half-open: the metre sample at 24 lies outside the lot.
            !(8.0..24.0).contains(&p.x) || !(8.0..24.0).contains(&p.z)
        }));
        // Unpaint: the hand-written texels have no frontage lines, which the road commit checks.
        let raster = core.parcels.raster_mut_for_test();
        for j in a[1]..=b[1] {
            for i in a[0]..=b[0] {
                raster.set([i, j], None).unwrap();
            }
        }
        crate::nodes::simulation_node::vegetation_api::fixtures::commit_vegetation_test_road(
            &mut core,
            [
                Vector3::new(-80.0, 400.0, 16.0),
                Vector3::new(80.0, 400.0, 16.0),
            ],
        );
        let cut = build(&core);
        let eye = Vector3::new(4.5, 500.0, 16.0);
        assert!(pick(&core, eye, Vector3::DOWN, None).is_none());
        assert!(cut.heights.iter().any(|uv| (-11.0..-10.0).contains(&uv.x)));
        for indices in [&cut.near, &cut.far] {
            assert!(indices.as_chunks::<3>().0.iter().any(|tri| {
                let a = cut.positions[tri[0] as usize];
                let b = cut.positions[tri[2] as usize];
                let normal = cut.normals[tri[0] as usize];
                normal.y.abs() < 0.55 && a.distance_to(b) > 0.1
            }));
        }
        assert!(
            cut.near
                .iter()
                .chain(&cut.far)
                .all(|&i| (cut.positions[i as usize].z - 16.0).abs() > 2.0)
        );
        assert!(core.undo_action_internal());
        core.precompute_road_mesh_data();
        assert_eq!(build(&core), exposed);
        core.biome_map = map;
        assert_eq!(build(&core), before);
    }
}
