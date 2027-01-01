// SPDX-License-Identifier: GPL-3.0-or-later

//! The rules at single points, and that the shaders hold the same constants.

use super::super::fixtures::{catalogue, land, water};
use super::super::{
    CARD, CHUNK_M, Draw, DrawnPatch, FAR_CHUNK_M, FAR_STEP_M, FULL, FloorCatalogue, REDUCED,
    WATER_CARD,
};
use super::*;
use crate::nodes::simulation_node::vegetation_api::floor_readings::FloorReading;
use godot::prelude::Vector4;

const WATER: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../godot/assets/materials/water.gdshader"
));
const SHARE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../godot/scripts/shaders/understory_share.gdshaderinc"
));

const SCRIPT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../godot/scripts/renderers/understory_floor.gd"
));

fn near(value: f64, expected: f64, what: &str) {
    assert!((value - expected).abs() < 1e-4, "{what}: {value}, expected {expected}");
}

fn nothing() -> FloorCatalogue {
    catalogue(Vec::new(), FULL)
}

fn site<'a>(catalogue: &'a FloorCatalogue, reading: &'a FloorReading) -> FloorSite<'a> {
    FloorSite::new(catalogue, reading, Vector2::ZERO, GROUND_STEP_M)
}

// A cell whose far corner alone stands 4 m high: the plane mesh's near triangle stays flat, the
// graded cells' diagonal climbs, and the source between them is bilinear.
#[test]
fn the_drape_takes_the_triangles_the_terrain_draws() {
    let mut reading = land(3, [255, 0, 0, 0]);
    let base = &mut reading.base;
    (base.first, base.size) = (Vector2i::new(2, 2), Vector2i::new(3, 3));
    base.heights = vec![0.0, 0.0, 0.0, 0.0, 4.0, 0.0, 0.0, 0.0, 0.0];
    let at = |x: f32, z: f32| Vector2::new(2.0 + x, 2.0 + z);
    near(base.bilinear(at(0.5, 0.5)).unwrap(), 1.0, "the source");
    for (x, z, cells, expected) in [
        (0.25, 0.25, false, 0.0),
        (0.5, 0.5, false, 0.0),
        (0.75, 0.75, false, 2.0),
        (0.5, 0.5, true, 2.0),
        (0.75, 0.25, true, 1.0),
        (0.25, 0.75, true, 1.0),
    ] {
        let height = base.triangle(at(x, z), 1, cells).unwrap();
        near(height, expected, &format!("{x} {z} {cells}"));
    }
    near(base.triangle(at(1.0, 1.0), 2, false).unwrap(), 0.0, "a step of 2 skips the middle");
    assert!(base.triangle(Vector2::new(4.5, 2.5), 1, false).is_none(), "past the samples");
    assert!(base.bilinear(Vector2::new(1.5, 2.5)).is_none(), "before the samples");

    // The same cell under a lattice of half metres that holds the source's heights: its middle
    // point moves onto the triangles, unless nothing draws the patch or graded levels do.
    reading.lattice.heights[4] = 1.0;
    let nothing = nothing();
    for (key, cells, graded, expected) in [
        (Vector2i::ZERO, false, vec![], 0.0),
        (Vector2i::ZERO, true, vec![], 2.0),
        (Vector2i::ZERO, true, vec![Vector2i::ZERO], 1.0),
        (Vector2i::ONE, true, vec![], 1.0),
    ] {
        let patches = vec![DrawnPatch { key, step: 1, cells, graded }];
        let drawn = Drawn { half: Vector2::ZERO, span: 512.0, patches };
        let mut site = FloorSite::new(&nothing, &reading, Vector2::new(2.0, 2.0), 0.5);
        site.drape(&drawn, false);
        near(site.heights[4].into(), expected, &format!("draped {drawn:?}"));
    }
}

// From the shaders' 32-bit arithmetic, worked by hand: a mismatch parts the floor's plants from
// the ground the terrain and the grass draw.
#[test]
fn the_noises_are_the_shaders() {
    for (x, z, expected) in [
        (0.0, 0.0, -1.0),
        (2.25, 1.1, -0.329_419),
        (-1165.3, 3160.7, -0.966_238),
        (8123.9, -2040.2, -0.561_752),
    ] {
        near(wander(Vector2::new(x, z)), expected, &format!("wander {x} {z}"));
    }
    near(bed_hash(0, 0), 53_706.0 / 65_535.0, "the bed lattice's hash");
    assert_ne!(bed_hash(-3, 5), bed_hash(3, 5), "the hash tells signs apart");
}

#[test]
fn the_shaders_hold_the_same_constants() {
    let one = |v: f64| ("float", vec![v]);
    let two = |v: [f32; 2]| ("vec2", v.map(f64::from).to_vec());
    for (shader, name, (kind, values)) in [
        (WATER, "WATER_SURFACE_LIFT_M", one(WATER_SURFACE_LIFT_M)),
        (WATER, "BED_STEP_M", one(BED_STEP_M.into())),
        (WATER, "BED_JITTER", one(BED_JITTER.into())),
        (WATER, "BED_NOISE_M", two(BED_NOISE_M)),
        (WATER, "BED_NOISE_WEIGHTS", two(BED_NOISE_WEIGHTS)),
        (WATER, "BED_CONTRAST", one(BED_CONTRAST)),
        (WATER, "BED_GRAIN", one(BED_GRAIN)),
        (WATER, "BED_FILL", two(BED_FILL)),
        (WATER, "BED_RUSH_M", one(BED_RUSH_M.into())),
        (WATER, "BED_RUSH", one(BED_RUSH)),
        (WATER, "BED_SEDGE", one(BED_SEDGE)),
        (SHARE, "UNDERSTORY_STAND_RAMP", two(STAND_RAMP)),
        (SHARE, "UNDERSTORY_WANDER_M", one(WANDER_M.into())),
        (SHARE, "UNDERSTORY_WANDER", one(WANDER)),
        (SHARE, "UNDERSTORY_ROCK_WANDER", one(ROCK_WANDER)),
        (SHARE, "UNDERSTORY_SHORE_STRETCH", one(SHORE_STRETCH.into())),
        (SHARE, "UNDERSTORY_SHORE_WANDER", two(SHORE_WANDER)),
        (SHARE, "UNDERSTORY_SHORE_RAMP", two(SHORE_RAMP)),
    ] {
        let (_, rest) = shader.split_once(&format!("const {kind} {name} = ")).expect(name);
        let held = rest.split(';').next().unwrap();
        let held = held.trim_start_matches("vec2(").trim_end_matches(')');
        let held: Vec<f64> = held.split(',').map(|v| v.trim().parse().unwrap()).collect();
        assert_eq!(held.len(), values.len(), "{name}");
        for (held, value) in held.into_iter().zip(values) {
            assert!((held - value).abs() < 1e-6, "{name}: {held}, here {value}");
        }
    }
}

// The script bakes the patches and groups, looks up the stones and numbers the levels and sets by
// its own copies.
#[test]
fn the_script_holds_the_same_constants() {
    use super::super::{far, near};
    for (name, value) in [
        ("CHUNK_M", CHUNK_M),
        ("TILE_M", TILE_M),
        ("FAR_CHUNK_M", FAR_CHUNK_M),
        ("FAR_STEP_M", FAR_STEP_M),
        ("BED_STEP_M", BED_STEP_M),
        ("BORDER_JITTER_M", BORDER_JITTER_M),
        ("SMALL_SWITCH_M", near::DETAIL_END_M),
        ("SOLID_CELL_M", near::SOLID_CELL_M),
        ("PATCH_M", far::PATCH_M),
        ("PATCH_STEP_M", far::PATCH_STEP_M),
        ("GROUP_M", far::GROUP_M),
        ("FULL", FULL.into()),
        ("REDUCED", REDUCED.into()),
        ("CARD", CARD.into()),
        ("WATER_CARD", WATER_CARD.into()),
        ("WATER_CARDS", Draw::WaterCard.number() as f32),
    ] {
        let (_, rest) = SCRIPT.split_once(&format!("\nconst {name} := ")).expect(name);
        let held: f32 = rest.lines().next().unwrap().trim().parse().expect(name);
        assert_eq!(held, value, "{name}");
    }
    let (_, sets) = SCRIPT.split_once("\nconst SET_NAMES := [").unwrap();
    let sets: Vec<_> = sets.split(']').next().unwrap().split(", ").collect();
    for (set, name) in
        [(Set::Mesic, "mesic"), (Set::DryHeath, "dry_heath"), (Set::Lakeshore, "lakeshore")]
    {
        assert_eq!(sets[set as usize].trim_matches('"'), name);
    }
}

// A closed stand at three exposures: loose stones give way to the slab by its share, and the soil
// in its joints keeps its plants.
#[test]
fn bedrock_takes_its_share_of_the_stones() {
    for wander in [-1.0, 0.0, 1.0] {
        near(rock_share(0.0, wander), 0.0, "no rock at no exposure");
        near(rock_share(1.0, wander), 1.0, "all rock at full exposure");
    }
    near(rock_share(0.5, 1.0), 0.66, "half exposure wanders by its 0.16");
    let (nothing, mut reading) = (nothing(), land(2, [255, 0, 0, 0]));
    let p = Vector2::new(2.25, 1.1);
    for exposure in [0, 128, 255] {
        reading.field_bytes = vec![0, 255, 0, exposure];
        let site = site(&nothing, &reading);
        let rock = rock_share(f64::from(exposure) / 255.0, wander(p));
        near(site.floor_share(p, true), 1.0 - rock, &format!("stones at {exposure}"));
        near(site.floor_share(p, false), 1.0, &format!("plants at {exposure}"));
    }
}

// Land, half a metre of water and two metres of it, a row each.
#[test]
fn water_plants_float_on_the_drawn_surface_or_root_under_it() {
    let (nothing, mut reading) = (nothing(), water(3, 0, 0));
    let lattice = &mut reading.lattice;
    lattice.heights = vec![5.0, 5.0, 5.0, 4.5, 4.5, 4.5, 3.0, 3.0, 3.0];
    lattice.water_depth = vec![0.0, 0.0, 0.0, 0.5, 0.5, 0.5, 2.0, 2.0, 2.0];
    let shallow = site(&nothing, &reading);
    let height = |x, z, floating| shallow.water_height(Vector2::new(x, z), floating);
    near(height(1.2, 1.1, false).unwrap(), 4.5, "a reed on the bed");
    near(height(1.0, 2.0, false).unwrap(), 5.0 - WATER_ROOT_M, "a reed over deep water");
    assert!(height(1.0, 0.2, true).is_none() && height(1.0, 0.2, false).is_none(), "on land");

    let reading = water(13, 0, 0);
    let (site, drawn, mut sunk) = (site(&nothing, &reading), 5.0 + WATER_SURFACE_LIFT_M, 0);
    for (i, j) in (0..1600).map(|at| (at % 40, at / 40)) {
        let p = Vector2::new(i as f32, j as f32) * 0.3 + Vector2::new(0.37, 0.11);
        let pad = site.water_height(p, true).unwrap();
        if (pad - (drawn - SUNK_M)).abs() < 1e-4 {
            sunk += 1;
        } else {
            near(pad, drawn + FLOAT_M, &format!("a pad at {p}"));
        }
    }
    let share = f64::from(sunk) / 1600.0;
    assert!((share - SUNK_SHARE).abs() < 0.05, "{share} of the pads lie under the surface");
}

// Two water texels beside a forest one: the water's dry rim grows the shore. And a tile's land
// plants need one open point, its far corner's among them.
#[test]
fn a_shore_grows_on_its_waters_rim_and_a_tile_by_its_most_open_point() {
    let (nothing, mut reading) = (nothing(), land(13, [0; 4]));
    let row = [[0, 0, 255, 11], [0, 0, 255, 11], [255, 0, 0, 0]];
    let bounds = Vector4::new(0.0, -4.0, 24.0, 16.0);
    let blend = crate::nodes::simulation_node::biome_api::floor::FloorBlend::of;
    reading.blend = Some(blend(bounds, 3, [row, row].concat()));
    assert_eq!(site(&nothing, &reading).set_at(Vector2::new(8.0, 4.0)), Some(Set::Lakeshore));
    for (corner, expected) in [(0, 0), (2, 2), (1, 1)] {
        reading.lattice.open = vec![0; 169];
        reading.lattice.open[168] = corner;
        assert_eq!(site(&nothing, &reading).tile_ground(Vector2::ZERO), expected);
    }
}

// Two lake texels, a reed bed beside open water.
#[test]
fn beds_blend_between_their_texels() {
    let bounds = Vector4::new(0.0, 0.0, 16.0, 8.0);
    let grid = WaterPlantGrid::of(bounds, vec![0, 255], vec![255, 0]);
    for (x, reed) in [(4.0, 0.0), (8.0, 0.5), (12.0, 1.0), (99.0, 1.0)] {
        let [reeds, lilies] = grid.densities_at(Vector2::new(x, 4.0));
        near(reeds, reed, &format!("reeds at {x}"));
        near(lilies, 1.0 - reed, &format!("lilies at {x}"));
    }
    assert!(grid.bed_in(Vector2::ZERO, 4.0));
    let open = WaterPlantGrid::of(bounds, vec![0, 0], vec![0, 0]);
    assert!(!open.bed_in(Vector2::ZERO, 16.0), "no bed in open water");
}

// The lakeshore's tiles come in runs of a kind along the shore; other sets take any.
#[test]
fn a_shore_keeps_one_kind_of_tile_for_a_stretch() {
    let at = |x: f32, h| tile_index(Set::Lakeshore, 9, h, Vector2::new(x, 6.0));
    let mut kinds = Vec::new();
    for x in 0..200 {
        let x = 6.0 + 12.0 * x as f32;
        let kind = at(x, 0) / 3;
        assert!((0..30).all(|h| at(x, h) / 3 == kind && at(x, h) % 3 == h as usize % 3));
        if kinds.last() != Some(&kind) {
            kinds.push(kind);
        }
    }
    assert!((0..3).all(|kind| kinds.contains(&kind)) && kinds.len() < 120, "{kinds:?}");
    assert_eq!(tile_index(Set::Lakeshore, 8, 13, Vector2::ZERO), 5, "no runs in an odd number");
    assert_eq!(tile_index(Set::Mesic, 9, 13, Vector2::ZERO), 4);
}

// A bank on a slope of one in two with a stone's side at x 4, three metres up: a bank plant
// beside it roots on the soil and closes up, and what lies flat takes the slope.
#[test]
fn a_bank_plant_roots_on_the_soil_beside_a_stone() {
    let (nothing, mut reading) = (nothing(), land(13, [0, 0, 255, 7]));
    for k in 0..169 {
        reading.lattice.heights[k] = (k % 13) as f32 * 0.5;
        if k % 13 == 4 {
            (reading.lattice.heights[k], reading.lattice.open[k]) = (5.0, 2);
        }
    }
    let mut site = site(&nothing, &reading);
    site.cover = vec![64; 169];
    let beside = Vector2::new(3.25, 6.0);
    near(site.height_at(beside), 1.5 + 3.5 * 0.25, "the lattice climbs the stone");
    near(site.bank_height(beside), 1.5, "the bank plant does not");
    near(site.bank_share(beside), SHORE_STONE_SHARE, "it closes up against the stone");
    let open = Vector2::new(8.5, 6.0);
    near(site.bank_height(open), 4.25, "open ground");
    near(site.bank_share(open), (64.0_f64 / 255.0).sqrt(), "thins later than the soil");
    near(site.bank_share(Vector2::new(4.1, 6.0)), 0.0, "none on the stone");
    let up = site.tilt_at(Vector2::new(8.5, 6.0)).col_b();
    assert!((up - Vector3::new(-0.5, 1.0, 0.0).normalized()).length() < 1e-5, "{up}");
}

#[test]
fn a_hull_feels_the_beds_it_runs_through() {
    let bounds = Vector4::new(-16.0, -16.0, 32.0, 32.0);
    let under = |reed, lily, at| {
        let grid = WaterPlantGrid::even(bounds, reed, lily);
        beds_under(&grid, at, Vector2::UP, Vector2::new(0.6, 1.6))
    };
    assert_eq!(under(0, 0, Vector2::ZERO), Vector2::ZERO, "open water holds nothing");
    let most = (0..12).fold(Vector2::ZERO, |most, i| {
        let at = Vector2::new(i as f32 - 6.0, i as f32 * 0.5);
        let (reeds, pads) = (under(255, 0, at), under(0, 255, at));
        assert_eq!(reeds.y, 0.0, "a reed bed has no pads");
        most.coord_max(Vector2::new(reeds.x, pads.y))
    });
    assert!(most.x > 0.5 && most.x <= 1.0, "a stand of reeds: {most}");
    assert!(most.y > 0.2 && most.y <= 1.0, "pads: {most}");
}
