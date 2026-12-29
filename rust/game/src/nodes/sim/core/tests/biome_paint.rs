// SPDX-License-Identifier: GPL-3.0-or-later

//! The biome brush (`VEG-53`): a stroke writes exactly the samples in its discs, moves the map's
//! revision once, undoes byte for byte, leaves water alone, and the save and the world
//! definition keep what it painted.

use super::super::street_scene::{blank_world, scene_core};
use super::temp_save_path;
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::editing::BiomePaintRefusal;
use crate::nodes::sim::editing::TerrainBrushMode;
use crate::simulation::biome::{BIOME_PAINTED, BIOME_UNKNOWN, Biome, BiomeMap, LandCover, bedrock};
use crate::simulation::vegetation::VegetationConfig;
use godot::prelude::{Vector2, Vector3};

fn world() -> SimCore {
    let mut core = blank_world(|_| {});
    core.resolve_biome_map_internal();
    core
}

// Every sample whose position lies within one of `discs`.
fn inside(core: &SimCore, x: usize, z: usize, discs: &[(Vector2, f32)]) -> bool {
    let (wx, wz) = core.biome_map.sample_position(x, z);
    discs
        .iter()
        .any(|&(c, r)| (wx - c.x).powi(2) + (wz - c.y).powi(2) <= r * r)
}

#[test]
fn a_stroke_paints_exactly_its_discs_moves_the_revision_once_and_undoes_byte_for_byte() {
    let mut core = world();
    let before = core.biome_map.clone_dense();
    let authored_before = core.authored_biomes.clone_dense();
    let revision = core.biome_map.revision();
    let generation = core.biome_map.edit_generation();
    let undo_depth = core.undo_stack.len();
    // Off the 8 m lattice, overlapping.
    let discs = [
        (Vector2::new(-37.0, 11.5), 41.0),
        (Vector2::new(5.25, 30.0), 41.0),
    ];
    let mut changed = 0;
    for &(centre, radius) in &discs {
        let stamp = core
            .paint_biome_internal(centre, radius, Biome::RockyForest as u8, 7)
            .unwrap();
        changed += stamp.changed;
        assert_eq!(
            core.biome_map.revision(),
            revision,
            "no revision inside the stroke"
        );
    }
    assert!(changed > 0);
    assert!(
        core.biome_map.edit_generation() >= generation + 2,
        "every stamp is a live edit"
    );
    // The trees under the stroke regrow: its vegetation patch's revision moved.
    let (px, pz) = core
        .heightmap
        .render_patch_keys_for_world_bounds(-37.0, 11.5, -37.0, 11.5)[0];
    let key = crate::simulation::vegetation::edits::pack_patch_key(px as i32, pz as i32);
    assert!(core.vegetation_edits.patch_generation(key) > 0);
    // Painting the same class again over a painted disc changes nothing.
    let again = core
        .paint_biome_internal(discs[0].0, discs[0].1, Biome::RockyForest as u8, 7)
        .unwrap();
    assert_eq!(again.changed, 0);
    assert!(core.end_biome_stroke_internal());
    assert_eq!(core.biome_map.revision(), revision + 1, "once a stroke");
    assert!(
        !core.end_biome_stroke_internal(),
        "an ended stroke moves nothing"
    );
    assert_eq!(
        core.undo_stack.len(),
        undo_depth + 1,
        "one undo entry a stroke"
    );

    let after = core.biome_map.clone_dense();
    let (w, h) = core.biome_map.grid_dimensions();
    let mut painted = 0;
    for z in 0..h {
        for x in 0..w {
            let i = z * w + x;
            let stored = core.authored_biomes.stored(x, z);
            if inside(&core, x, z, &discs) {
                assert_eq!(
                    after[i],
                    Biome::RockyForest as u8,
                    "sample ({x}, {z}) inside"
                );
                assert_eq!(stored, Biome::RockyForest as u8 | BIOME_PAINTED);
                painted += usize::from(before[i] != after[i]);
            } else {
                assert_eq!(after[i], before[i], "sample ({x}, {z}) outside");
                assert_eq!(stored, authored_before[i]);
            }
        }
    }
    assert_eq!(painted, changed);

    assert!(core.undo_action_internal());
    assert_eq!(
        core.biome_map.clone_dense(),
        before,
        "undo restores the classes"
    );
    assert_eq!(
        core.authored_biomes.clone_dense(),
        authored_before,
        "and the authored layer"
    );
    assert_eq!(
        core.biome_map.revision(),
        revision + 2,
        "an undo moves the revision once"
    );
    assert_eq!(core.undo_stack.len(), undo_depth);
}

#[test]
fn an_undo_ends_an_open_stroke_and_another_strokes_stamp_ends_it_too() {
    let mut core = world();
    let revision = core.biome_map.revision();
    let centre = Vector2::new(0.0, 0.0);
    core.paint_biome_internal(centre, 20.0, Biome::SpruceMire as u8, 1)
        .unwrap();
    core.paint_biome_internal(
        centre + Vector2::new(100.0, 0.0),
        20.0,
        Biome::Esker as u8,
        2,
    )
    .unwrap();
    assert_eq!(
        core.biome_map.revision(),
        revision + 1,
        "stroke 1 ended by stroke 2"
    );
    assert!(core.undo_action_internal());
    // Stroke 2 ended before its undo restored it: one each.
    assert_eq!(core.biome_map.revision(), revision + 3);
    assert_eq!(
        core.biome_map.class_at(centre.x, centre.y),
        Biome::SpruceMire,
        "stroke 1 is still there"
    );
    // A standalone stamp moves the revision at once.
    core.paint_biome_internal(centre, 20.0, Biome::Clearcut as u8, 0)
        .unwrap();
    assert_eq!(core.biome_map.revision(), revision + 4);
    assert!(core.open_biome_stroke.is_none());
}

#[test]
fn the_brush_leaves_water_alone_and_says_why_it_painted_nothing() {
    let mut core = world();
    // A pond: the samples within 30 m of (100, 100) become water.
    let (w, h) = core.biome_map.grid_dimensions();
    let mut dense = core.biome_map.clone_dense();
    let pond = (Vector2::new(100.0, 100.0), 30.0);
    for z in 0..h {
        for x in 0..w {
            if inside(&core, x, z, &[pond]) {
                dense[z * w + x] = Biome::Water as u8;
            }
        }
    }
    let mut map = (*core.biome_map).clone();
    map.replace_from_dense(&dense).unwrap();
    core.biome_map = std::sync::Arc::new(map);

    let stamp = core
        .paint_biome_internal(
            Vector2::new(130.0, 100.0),
            40.0,
            Biome::HerbRichForest as u8,
            3,
        )
        .unwrap();
    assert!(stamp.changed > 0);
    let after = core.biome_map.clone_dense();
    for (i, (&old, &new)) in dense.iter().zip(&after).enumerate() {
        if old == Biome::Water as u8 {
            assert_eq!(new, old, "sample {i} stays water");
            assert_eq!(core.authored_biomes.stored(i % w, i / w), BIOME_UNKNOWN);
        }
    }
    let refuse = |core: &mut SimCore, centre: Vector2, radius: f32, class: u8| {
        core.paint_biome_internal(centre, radius, class, 3)
            .unwrap_err()
    };
    assert_eq!(
        refuse(&mut core, pond.0, 20.0, Biome::Meadow as u8),
        BiomePaintRefusal::Water
    );
    assert_eq!(
        refuse(
            &mut core,
            Vector2::new(5000.0, 0.0),
            20.0,
            Biome::Meadow as u8
        ),
        BiomePaintRefusal::OutsideWorld
    );
    assert_eq!(
        refuse(&mut core, Vector2::ZERO, 257.0, Biome::Meadow as u8),
        BiomePaintRefusal::OutsideWorld
    );
    assert_eq!(
        refuse(&mut core, Vector2::ZERO, 20.0, Biome::Water as u8),
        BiomePaintRefusal::Class
    );
    assert_eq!(
        refuse(
            &mut core,
            Vector2::ZERO,
            20.0,
            crate::simulation::biome::BIOME_COUNT as u8
        ),
        BiomePaintRefusal::Class
    );
}

#[test]
fn the_save_and_the_world_definition_keep_the_painting() {
    let mut core = world();
    assert_eq!(core.biome_map.land_cover(), LandCover::StandField);
    core.paint_biome_internal(Vector2::new(-60.0, 40.0), 50.0, Biome::RockyForest as u8, 4)
        .unwrap();
    core.paint_biome_internal(Vector2::new(80.0, -20.0), 50.0, Biome::SpruceMire as u8, 4)
        .unwrap();
    core.paint_biome_internal(Vector2::ZERO, 16.0, Biome::Lawn as u8, 4)
        .unwrap();
    core.end_biome_stroke_internal();
    let painted = core.biome_map.clone_dense();

    let path = temp_save_path("biome_paint_save");
    core.save_game_settled_at(path.to_str().unwrap(), None, 0)
        .expect("save");
    let mut loaded = scene_core();
    loaded.load_game_internal(path.to_str().unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(
        loaded.biome_map.clone_dense(),
        painted,
        "the save keeps the map"
    );

    // The world definition keeps the painted layer, and resolving it again gives the painting
    // back over the rules; painting alone does not make the world surveyed.
    let path = temp_save_path("biome_paint_world");
    core.save_world_definition_internal(path.to_str().unwrap(), "painted")
        .expect("save world");
    let mut reloaded = scene_core();
    reloaded
        .load_world_definition_internal(path.to_str().unwrap(), VegetationConfig::default())
        .expect("load world");
    let _ = std::fs::remove_file(&path);
    assert_eq!(
        reloaded.authored_biomes.clone_dense(),
        core.authored_biomes.clone_dense()
    );
    assert_eq!(reloaded.biome_map.land_cover(), LandCover::StandField);
    assert_eq!(reloaded.biome_map.clone_dense(), painted);
}

// The forest floor restamps only what a stroke reached (`VEG-53`): the generation over a square
// moves for a stroke inside it and stands for one far off, and the installed revision stands
// through paint and undo and moves when the map is rederived.
#[test]
fn a_stroke_moves_the_generation_only_where_it_painted_and_keeps_the_installed_revision() {
    let mut core = world();
    let installed = core.biome_map.installed_revision();
    let at = |core: &SimCore, x: f32, z: f32| {
        core.biome_map
            .generation_over((x - 12.0, z - 12.0), (x + 12.0, z + 12.0))
    };
    let (here, far) = (at(&core, 0.0, 0.0), at(&core, 400.0, 400.0));
    core.paint_biome_internal(Vector2::ZERO, 20.0, Biome::RockyForest as u8, 0)
        .unwrap();
    assert_ne!(at(&core, 0.0, 0.0), here, "the painted square moved");
    assert_eq!(at(&core, 400.0, 400.0), far, "a square 400 m off did not");
    let painted = at(&core, 0.0, 0.0);
    assert!(core.undo_action_internal());
    assert_ne!(at(&core, 0.0, 0.0), painted, "the undo moved it again");
    assert_eq!(core.biome_map.installed_revision(), installed);
    core.resolve_biome_map_internal();
    assert_ne!(core.biome_map.installed_revision(), installed, "a new map");
}

// A stroke's trees regrow in its vegetation patches, but the forest floor follows those by the
// biome map's generations (`VEG-53`): the floor revision of a chunk across the same patch
// keeps still through the stroke and its undo, and so does its biome generation, so the chunk is
// not rebuilt. A vegetation edit there still moves it.
#[test]
fn a_stroke_leaves_the_floor_revision_of_a_chunk_it_did_not_reach() {
    let mut core = world();
    core.refresh_frame_queries();
    let (min_x, min_z, max_x, max_z) = core.heightmap.render_patch_world_bounds(0, 0).unwrap();
    assert!(max_x - min_x >= 256.0, "a patch wide enough for both");
    // The stroke near one corner, the chunk at the other, in other generation blocks.
    let stroke = Vector2::new(min_x + 40.0, min_z + 40.0);
    let chunk = (
        Vector2::new(max_x - 64.0, max_z - 64.0),
        Vector2::new(max_x - 40.0, max_z - 40.0),
    );
    // The floor pads a chunk's biome generation by 39.5 m (understory_floor.gd).
    let generation = |core: &SimCore| {
        core.biome_map.generation_over(
            (chunk.0.x - 39.5, chunk.0.y - 39.5),
            (chunk.1.x + 39.5, chunk.1.y + 39.5),
        )
    };
    let floor = |core: &SimCore| core.frame_queries().floor_revision(chunk.0, chunk.1);
    let (revision, biome) = (floor(&core), generation(&core));
    for step in [0.0, 10.0] {
        let at = stroke + Vector2::new(step, 0.0);
        core.paint_biome_internal(at, 20.0, Biome::RockyForest as u8, 0)
            .unwrap();
    }
    core.refresh_frame_queries();
    assert_eq!(floor(&core), revision, "the stroke's stamps");
    assert_eq!(generation(&core), biome);
    assert!(core.undo_action_internal());
    core.refresh_frame_queries();
    assert_eq!(floor(&core), revision, "the undo");
    core.invalidate_vegetation_over(chunk);
    core.refresh_frame_queries();
    assert_ne!(floor(&core), revision, "a vegetation edit under the chunk");
}

// The exposed bedrock (`VEG-48`) that a terrain stroke, a biome stroke and their undos leave
// equals what a load derives from the same terrain, water and classes.
#[test]
fn the_bedrock_after_strokes_and_their_undos_equals_a_fresh_derivation() {
    let mut core = world();
    let bytes = |map: &BiomeMap| -> Vec<u8> {
        let (w, h) = map.grid_dimensions();
        (0..h)
            .flat_map(|z| (0..w).map(move |x| (x, z)))
            .map(|(x, z)| map.exposure_byte(x, z))
            .collect()
    };
    let fresh = |core: &SimCore| {
        let mut map = (*core.biome_map).clone();
        let seed = core.vegetation.config.seed;
        bedrock::rebuild_all(&mut map, &core.heightmap, &core.watermap, seed);
        bytes(&map)
    };
    let flat = bytes(&core.biome_map);
    assert_eq!(flat, fresh(&core));
    // A knoll, then rocky forest over it: rock shows on its crown and flanks.
    let hill = Vector2::new(-20.0, 15.0);
    core.begin_game_terrain_stroke(
        TerrainBrushMode::Raise,
        hill,
        50.0,
        2.0,
        Vector3::ZERO,
        Vector3::ZERO,
    );
    for _ in 0..60 {
        core.game_terrain_stroke_step(hill, 1.0 / 30.0);
    }
    assert!(core.finish_game_terrain_stroke());
    let raised = bytes(&core.biome_map);
    assert_eq!(raised, fresh(&core), "after the terrain stroke");
    // The floor textures read the classes alone, which the stroke left (`TERRAIN-104`).
    let classes = |core: &SimCore| {
        core.biome_map
            .class_generation_over((-60.0, -60.0), (60.0, 60.0))
    };
    assert_eq!(classes(&core), 0, "a terrain stroke moves no class");
    core.paint_biome_internal(hill, 70.0, Biome::RockyForest as u8, 9)
        .unwrap();
    assert!(core.end_biome_stroke_internal());
    let painted = bytes(&core.biome_map);
    assert_ne!(painted, raised, "rocky forest on a knoll shows rock");
    assert_ne!(classes(&core), 0, "a biome stroke does");
    assert_eq!(painted, fresh(&core), "after the biome stroke");
    assert!(core.undo_action_internal());
    assert_eq!(bytes(&core.biome_map), raised, "the biome undo");
    assert!(core.undo_action_internal());
    assert_eq!(bytes(&core.biome_map), flat, "the terrain undo");
}

#[test]
fn bedrock_paint_survives_reload_and_undo_preserves_land_type() {
    use crate::simulation::biome::{ROCK_ADD, ROCK_ERASE};

    let mut core = world();
    let before = core.biome_map.packed_dense();
    let classes = core.biome_map.clone_dense();
    let far = |core: &SimCore| {
        core.biome_map
            .generation_over((380.0, 380.0), (410.0, 410.0))
    };
    let untouched = far(&core);
    let stamp = |core: &mut SimCore, id| {
        assert!(
            core.paint_biome_internal(Vector2::ZERO, 24.0, id, 0)
                .unwrap()
                .changed
                > 0
        );
    };
    stamp(&mut core, ROCK_ADD);
    assert_eq!(core.biome_map.exposure_at(0.0, 0.0), 1.0);
    assert_eq!(core.biome_map.clone_dense(), classes);
    let painted = core.biome_map.packed_dense();
    let path = temp_save_path("bedrock_paint");
    core.save_game_settled_at(path.to_str().unwrap(), None, 0)
        .unwrap();
    let mut loaded = scene_core();
    loaded.load_game_internal(path.to_str().unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(loaded.biome_map.packed_dense(), painted);
    assert_eq!(loaded.biome_map.exposure_at(0.0, 0.0), 1.0);
    stamp(&mut core, ROCK_ERASE);
    assert_eq!(core.biome_map.exposure_at(0.0, 0.0), 0.0);
    core.save_world_definition_internal(path.to_str().unwrap(), "covered")
        .unwrap();
    loaded
        .load_world_definition_internal(path.to_str().unwrap(), VegetationConfig::default())
        .unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(
        loaded.biome_map.packed_dense(),
        core.biome_map.packed_dense()
    );
    assert!(core.undo_action_internal());
    assert_eq!(core.biome_map.packed_dense(), painted);
    assert!(core.undo_action_internal());
    assert_eq!(core.biome_map.packed_dense(), before);
    assert_eq!(far(&core), untouched);
}
