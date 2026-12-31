// SPDX-License-Identifier: GPL-3.0-or-later

//! `TERRAIN-83` round W2a acceptance on the Rust side: the walled pad sides of the bake, checked
//! through a port of the shader arithmetic of `terrain_cells.gdshaderinc` `cell_drawn_m` (a
//! marked vertex reads its row from the packed slot and moves to the nearest point of the row's
//! segment; its height is the base plus its texel's delta, as every vertex's). At `GL0` to `GL2`
//! along every walled side: no drawn terrain above a pad inside it, at a tile side too (round
//! W2a2's tile-side rule, and round W2a3's for a corner near a tile side), the drawn bank at the
//! seam within 1 mm of the wall's top (the middle of a ramp's side face within `TERRAIN-83` U1's
//! limit), every face from below the pad to that top, none across a ramp's attachment; the
//! tile-side lattice edge ends and the ends left without a vertex counted; at face middles the
//! drawn bank and the face's top against the true wall's top there (round W2a3), reported.

use super::pad_walls::moved_to;
use super::query::{GradedSurface, QueryScratch};
use super::site_fixtures::{TestSites, rectangle};
use super::fixtures::{assert_exact_pruning, bake_with};
use super::tile::Evaluation;
use super::*;
use crate::simulation::buildings::allocator::SiteRamp;
use crate::simulation::network::roadbed::RoadbedSystem;
use godot::prelude::Vector2;
use std::collections::HashMap;
use std::ops::Range;
use super::pad_wall_fixtures::{
    WallReport, check_walls, drawn, f32s, flat_terrain, ramp_side_limit_m, site, test_pads,
    true_tops,
};

// Pads beside higher neighbours on a level base, every case a wall: a row 2 m apart (a 1 m
// wall), a touching terrace (1.5 m), a turned pair 1 m apart, a lower pad across the tile side
// x = 64 m below a neighbour 1 m away, and a pad with a ramp across its front (rulings at its
// corners, as `resolve_ramps` puts them) beside a higher neighbour: the wall runs on along the
// ramp's side, and none stands across the ramp's attachment.
pub(crate) fn walled_sites() -> TestSites {
    let (s, c) = 23f32.to_radians().sin_cos();
    let ramp = SiteRamp {
        facing: Vector2::new(0.0, -1.0),
        rulings: vec![
            RampRuling {
                pad: Vector2::new(14.0, -36.0),
                road: Vector2::new(14.0, -39.0),
                road_height_m: 0.0,
            },
            RampRuling {
                pad: Vector2::new(26.0, -36.0),
                road: Vector2::new(26.0, -39.0),
                road_height_m: 0.0,
            },
        ],
        eased: false,
    };
    let mut ramped = site(rectangle([20.0, -30.0], [6.0, 6.0], 0.0), 0.6);
    ramped.ramps.push(ramp);
    TestSites(vec![
        site(rectangle([14.0, 20.0], [6.0, 8.0], 0.0), 0.0),
        site(rectangle([28.0, 20.0], [6.0, 8.0], 0.0), 2.0),
        site(rectangle([14.0, 44.0], [6.0, 6.0], 0.0), 0.5),
        site(rectangle([26.0, 44.0], [6.0, 6.0], 0.0), 2.0),
        site(rectangle([44.0, 10.0], [5.0, 7.0], 23.0), 0.0),
        site(
            rectangle([44.0 + 11.0 * c, 10.0 + 11.0 * s], [5.0, 7.0], 23.0),
            1.6,
        ),
        site(rectangle([60.0, 40.0], [8.0, 4.0], 0.0), 0.0),
        site(rectangle([60.0, 47.0], [8.0, 2.0], 0.0), 1.5),
        ramped,
        site(rectangle([34.0, -30.0], [6.0, 6.0], 0.0), 2.4),
    ])
}

pub(crate) fn walled_tiles() -> Vec<TileKey> {
    vec![
        TileKey { x: 0, z: -1 },
        TileKey { x: 0, z: 0 },
        TileKey { x: 1, z: 0 },
        TileKey { x: 0, z: 1 },
    ]
}

// --- The shader's moved vertex, ported (`cell_drawn_m`), from the packed slot. ---

// Every bar of the ported drawing at one level: no terrain above a pad along a walled side, at a
// tile side neither; the bank within 1 mm of the face's top (a ramp's side face middle within
// U1's limit); every face standing, none across a ramp; no unresolved triangle; no sliver above
// a pad at a tile side; at `GL1`/`GL2` the bank at face middles within U5's distance of the true
// wall's top.
fn assert_wall_bars(report: &WallReport, level: Level, what: &str) {
    assert!(
        report.marks > 0 && report.faces > 0,
        "{what} {level:?}: walls"
    );
    assert_eq!(
        report.above, 0,
        "{what} {level:?}: terrain above a pad inside it"
    );
    assert_eq!(
        report.above_at_side, 0,
        "{what} {level:?}: terrain above a pad at a tile side"
    );
    assert!(
        report.bank_max_m <= 0.001,
        "{what} {level:?}: the bank at the seam"
    );
    // `TERRAIN-87`: in the cells beside a tile side too (a tile's corner cell is `TERRAIN-86`'s,
    // reported apart).
    assert!(
        report.bank_side_max_m <= 0.001,
        "{what} {level:?}: the bank at the seam beside a tile side"
    );
    assert!(
        report.bank_ramp_side_max_m <= ramp_side_limit_m(level),
        "{what} {level:?}: the bank along the ramp"
    );
    assert_eq!(report.faces_inverted, 0, "{what} {level:?}: faces stand up");
    assert_eq!(
        report.faces_on_ramps, 0,
        "{what} {level:?}: no face across a ramp"
    );
    assert_eq!(
        report.unresolved, 0,
        "{what} {level:?}: unresolved triangles"
    );
    // `TERRAIN-85`: no vertical triangle in a tile side's plane stands above a pad.
    assert_eq!(report.slivers, 0, "{what} {level:?}: slivers at a tile side");
    // `TERRAIN-83` U5 (a): the drawn bank at face middles against the true wall's top, judged by
    // distance at `GL1`/`GL2` (U1's limits), reported at `GL0`.
    assert!(
        level == Level::Gl0 || report.true_bank_max_m <= ramp_side_limit_m(level),
        "{what} {level:?}: the true wall's top at face middles"
    );
}

// The walled fixture at `GL0`, `GL1` and `GL2`: every bar of the ported drawing; the true wall's
// top at face middles printed.
#[test]
fn walled_pad_sides_draw_an_exact_edge() {
    let (terrain, roadbed, sites) = (flat_terrain(), RoadbedSystem::new(64.0), walled_sites());
    let pads = test_pads(&sites);
    let reports: Vec<(Level, WallReport)> = [Level::Gl0, Level::Gl1, Level::Gl2]
        .into_iter()
        .map(|level| {
            let payloads = bake_with(
                &terrain,
                &roadbed,
                &sites,
                &walled_tiles(),
                level,
                Evaluation::Lanes,
            );
            let tops = true_tops(&terrain, &roadbed, &sites);
            let report = check_walls(&payloads, 8.0, |_, _| 0.0, &pads, |_, _| false, tops);
            eprintln!("TERRAIN-83 W2a walled fixture {level:?}: {report:?}");
            (level, report)
        })
        .collect();
    for (level, report) in reports {
        assert_wall_bars(&report, level, "walled fixture");
        assert!(
            report.fallback > 0,
            "{level:?}: the fixture crosses a tile side"
        );
    }
    let tiles = walled_tiles();
    assert_exact_pruning(&terrain, &roadbed, &sites, &tiles, &tiles, "walled pads");
}

// Pads whose walled side crosses a tile side with the pad's corner in the second lattice cell
// from it, at each of `GL0`, `GL1` and `GL2` (spacing `s` 0.5, 1 and 2 m; `TERRAIN-83` round
// W2a3): per level one corner off the lattice (1.5 s from the tile side) and one on a lattice
// point (2 s), each pair at its own tile side k (every other one). Along a tile side x = 128 k
// the lower pad's far side meets a neighbour as long, 1 m away and 1.5 m up (the corner's other
// side walled where the neighbour's bank tapers off); along a tile side z = 128 k its west side
// meets one 2 m up reaching 4 m past the corner (the other side walled above the pad past it).
// Returns the sites (lower then upper, pair by pair) and per level index the tiles about its
// pairs.
pub(crate) fn side_corner_sites() -> (TestSites, [Vec<TileKey>; 3]) {
    let mut pads = Vec::new();
    let mut tiles: [Vec<TileKey>; 3] = Default::default();
    let mut pad = |[x0, z0, x1, z1]: [f64; 4], height: f32| {
        let centre = [0.5 * (x0 + x1), 0.5 * (z0 + z1)].map(|v| v as f32);
        let half = [0.5 * (x1 - x0), 0.5 * (z1 - z0)].map(|v| v as f32);
        pads.push(site(rectangle(centre, half, 0.0), height));
    };
    for (l, spacing) in [0.5, 1.0, 2.0].into_iter().enumerate() {
        for (v, (cells, line)) in [(1.5, 20.3), (2.0, 20.0)].into_iter().enumerate() {
            let k = (1 + 2 * l + v) as i32;
            let (side, d) = (128.0 * f64::from(k), cells * spacing);
            // The corner (side + d, line): its far side z = line walled, across x = side.
            pad([side + d - 16.0, line - 8.0, side + d, line], 0.0);
            pad([side + d - 16.0, line + 1.0, side + d, line + 5.0], 1.5);
            // The corner (line, side - d): its west side x = line walled, across z = side.
            pad([line, side - d, line + 8.0, side - d + 16.0], 0.0);
            pad(
                [line - 5.0, side - d - 4.0, line - 1.0, side - d + 16.0],
                2.0,
            );
            tiles[l].extend([
                TileKey { x: 2 * k - 1, z: 0 },
                TileKey { x: 2 * k, z: 0 },
                TileKey { x: 0, z: 2 * k - 1 },
                TileKey { x: 0, z: 2 * k },
            ]);
        }
    }
    (TestSites(pads), tiles)
}

// The corners near a tile side at `GL0`, `GL1` and `GL2`, each level's pairs at that level and
// the finer ones (where they stand three cells or more from the side): the tile-side rule takes
// an end's points at every level, and every bar holds; the true wall's top at face middles
// printed. At the coarser levels a pair's corner stands within one cell of the tile side (no
// lattice point between them), printed apart and not asserted (round W2a3's record).
#[test]
fn corners_near_a_tile_side_draw_an_exact_edge() {
    let (terrain, roadbed) = (flat_terrain(), RoadbedSystem::new(64.0));
    let (sites, by_level) = side_corner_sites();
    let pads = test_pads(&sites);
    let levels = [Level::Gl0, Level::Gl1, Level::Gl2];
    let check = |level: Level, tiles: &[TileKey]| {
        let payloads = bake_with(&terrain, &roadbed, &sites, tiles, level, Evaluation::Lanes);
        let tops = true_tops(&terrain, &roadbed, &sites);
        check_walls(&payloads, 8.0, |_, _| 0.0, &pads, |_, _| false, tops)
    };
    for (l, level) in levels.into_iter().enumerate().skip(1) {
        let tiles: Vec<TileKey> = by_level[..l].concat();
        let report = check(level, &tiles);
        eprintln!("TERRAIN-83 W2a3 corners within a cell of a tile side {level:?}: {report:?}");
    }
    let reports: Vec<(Level, WallReport)> = (levels.into_iter().enumerate())
        .map(|(l, level)| {
            let report = check(level, &by_level[l..].concat());
            eprintln!("TERRAIN-83 W2a3 corners near a tile side {level:?}: {report:?}");
            (level, report)
        })
        .collect();
    for (level, report) in reports {
        assert_wall_bars(&report, level, "corners near a tile side");
        assert!(
            report.ends_at_side >= 4,
            "{level:?}: each corner of the level's pairs near its tile side"
        );
    }
    let tiles = by_level.concat();
    assert_exact_pruning(
        &terrain,
        &roadbed,
        &sites,
        &tiles,
        &tiles,
        "corners near a tile side",
    );
}

// Walled pad corners within one lattice cell of a tile side (`TERRAIN-84`), each case at its own
// tile side 128 k (k from 7), lower pad then upper, with the tiles about it:
// - axis-aligned corners 0.375, 0.5, 0.75, 1, 1.5 and 2 m from the tile side (0.75 and 1 cell at
//   `GL0`, `GL1` and `GL2`, and every finer fraction at the coarser levels), the corner's far
//   side on a lattice line at every level and 0.3 m off it, the lower pad
//   16 x 8 m crossing the tile side and its far side walled by a neighbour as long, 1 m away and
//   1.5 m up, the corner's other side (along the tile side) walled where that bank tapers off;
//   in both orientations to the mesh diagonal (the pad on the diagonal's side of the corner, and
//   across it), along a tile side in x and in z, near the tile's low side and its high side;
// - the same pairs turned 23 degrees either way about the corner (a slanted lot: the side along
//   the tile side leaves it, or crosses it a few metres on), 0.375, 0.75 and 1.5 m from it;
// - a walled side crossing a tile side 8 m from its pad's corners, at 23 and 67 degrees to it;
// - a pad over a tile corner whose walled side runs along one tile side within 0.75 m and leaves
//   the tile through the other (no corner of its own in the tile), its neighbour beside it.
// Returns the sites and per case its name and tiles.
pub(crate) fn strip_corner_sites() -> (TestSites, Vec<(String, Vec<TileKey>)>) {
    let mut pads = Vec::new();
    let mut tiles = Vec::new();
    let mut k = 7;
    let mut next = || {
        k += 1;
        (k - 1, 128.0 * f64::from(k - 1))
    };
    let rect = |[x0, z0, x1, z1]: [f64; 4], height: f32| {
        let centre = [0.5 * (x0 + x1), 0.5 * (z0 + z1)].map(|v| v as f32);
        let half = [0.5 * (x1 - x0), 0.5 * (z1 - z0)].map(|v| v as f32);
        site(rectangle(centre, half, 0.0), height)
    };
    // The far side on a lattice line at every level (as on the 8 m world grid) and off it.
    for (d, line) in [0.375, 0.5, 0.75, 1.0, 1.5, 2.0]
        .into_iter()
        .flat_map(|d| [(d, 20.0), (d, 20.3)])
    {
        // Along x = side: the pad west of its corner (side + d, line), below it (orientation 1,
        // the diagonal's side) and above it (orientation 2).
        for below in [true, false] {
            let (k, side) = next();
            let (z0, z1, n0, n1) = if below {
                (line - 8.0, line, line + 1.0, line + 5.0)
            } else {
                (line, line + 8.0, line - 5.0, line - 1.0)
            };
            pads.push(rect([side + d - 16.0, z0, side + d, z1], 0.0));
            pads.push(rect([side + d - 16.0, n0, side + d, n1], 1.5));
            let name = format!("x {} d {d} line {line}", if below { "below" } else { "above" });
            tiles.push((name, vec![TileKey { x: 2 * k - 1, z: 0 }, TileKey { x: 2 * k, z: 0 }]));
        }
        // Along z = side: the pad north of its corner (line, side - d), east of it (orientation
        // 1) and west of it (orientation 2), at the tile's high side.
        for east in [true, false] {
            let (k, side) = next();
            let (x0, x1, n0, n1) = if east {
                (line, line + 8.0, line - 5.0, line - 1.0)
            } else {
                (line - 8.0, line, line + 1.0, line + 5.0)
            };
            pads.push(rect([x0, side - d, x1, side - d + 16.0], 0.0));
            pads.push(rect([n0, side - d - 4.0, n1, side - d + 16.0], 1.5));
            let name = format!("z {} d {d} line {line}", if east { "east" } else { "west" });
            tiles.push((name, vec![TileKey { x: 0, z: 2 * k - 1 }, TileKey { x: 0, z: 2 * k }]));
        }
    }
    // Slanted lots: the first pair along x turned about its corner.
    let line = 20.0;
    for d in [0.375, 0.75, 1.5] {
        for degrees in [23.0f64, -23.0] {
            let (k, side) = next();
            let corner = [side + d, line];
            let (s, c) = degrees.to_radians().sin_cos();
            let turned = |offset: [f64; 2], half: [f64; 2], height: f32| {
                let centre = [
                    corner[0] + c * offset[0] - s * offset[1],
                    corner[1] + s * offset[0] + c * offset[1],
                ];
                let (centre, half) = (centre.map(|v| v as f32), half.map(|v| v as f32));
                site(rectangle(centre, half, degrees as f32), height)
            };
            pads.push(turned([-8.0, -4.0], [8.0, 4.0], 0.0));
            pads.push(turned([-8.0, 3.0], [8.0, 2.0], 1.5));
            let name = format!("turned {degrees} d {d}");
            tiles.push((name, vec![TileKey { x: 2 * k - 1, z: 0 }, TileKey { x: 2 * k, z: 0 }]));
        }
    }
    // A walled side crossing a tile side far from its corners, at 23 and 67 degrees to it either
    // way: the first pair along x 8 m from the tile side, turned about the crossing.
    for degrees in [67.0f64, -67.0, 23.0, -23.0] {
        let (k, side) = next();
        let pivot = [side, line];
        let (s, c) = degrees.to_radians().sin_cos();
        let turned = |offset: [f64; 2], half: [f64; 2], height: f32| {
            let centre = [
                pivot[0] + c * offset[0] - s * offset[1],
                pivot[1] + s * offset[0] + c * offset[1],
            ];
            let (centre, half) = (centre.map(|v| v as f32), half.map(|v| v as f32));
            site(rectangle(centre, half, degrees as f32), height)
        };
        pads.push(turned([0.0, -4.0], [8.0, 4.0], 0.0));
        pads.push(turned([0.0, 3.0], [8.0, 2.0], 1.5));
        let name = format!("crossing at {degrees}");
        tiles.push((name, vec![TileKey { x: 2 * k - 1, z: 0 }, TileKey { x: 2 * k, z: 0 }]));
    }
    // Over a tile corner (side, 64): the east side x = side + 0.75 crosses z = 64.
    let (k, side) = next();
    pads.push(rect([side - 8.0, 56.0, side + 0.75, 72.0], 0.0));
    pads.push(rect([side + 1.75, 56.0, side + 5.75, 72.0], 1.5));
    tiles.push((
        "over a tile corner".into(),
        vec![
            TileKey { x: 2 * k - 1, z: 0 },
            TileKey { x: 2 * k, z: 0 },
            TileKey { x: 2 * k - 1, z: 1 },
            TileKey { x: 2 * k, z: 1 },
        ],
    ));
    (TestSites(pads), tiles)
}

// The corners within one cell of a tile side (`TERRAIN-84`) at `GL0`, `GL1` and `GL2`: every bar
// of the ported drawing, the tile-side one included; the strip rule drew them; pruned equals
// unpruned. Each case's misses are printed apart.
#[test]
fn corners_within_a_cell_of_a_tile_side_draw_an_exact_edge() {
    let (terrain, roadbed) = (flat_terrain(), RoadbedSystem::new(64.0));
    let (sites, cases) = strip_corner_sites();
    let pads = test_pads(&sites);
    let reports: Vec<(Level, WallReport)> = [Level::Gl0, Level::Gl1, Level::Gl2]
        .into_iter()
        .map(|level| {
            let (mut report, mut narrow) = (WallReport::default(), 0);
            for (name, tiles) in &cases {
                let payloads =
                    bake_with(&terrain, &roadbed, &sites, tiles, level, Evaluation::Lanes);
                let tops = true_tops(&terrain, &roadbed, &sites);
                let mut case = check_walls(&payloads, 8.0, |_, _| 0.0, &pads, |_, _| false, tops);
                // The turned corner standing 0.375 m into the tile: its sides cross the tile side
                // 1.04 m apart, so at `GL1`/`GL2` one lattice point lies between the crossings and
                // cannot be the pad's point at both (`TERRAIN-85`): reported, not asserted.
                if level != Level::Gl0 && name == "turned -23 d 0.375" {
                    narrow += case.slivers;
                    case.slivers = 0;
                }
                if !case.misses.is_empty() {
                    let worst = case.misses.iter().map(|m| m.1[2]).fold(0.0, f64::max);
                    eprintln!(
                        "TERRAIN-84 {level:?} {name}: {} misses, at most {worst:.3} m: {:?}",
                        case.misses.len(),
                        case.misses
                    );
                }
                report.add(&case);
            }
            report.misses.clear();
            eprintln!("TERRAIN-84 corners within a cell of a tile side {level:?}: {report:?}");
            eprintln!("TERRAIN-85 {level:?}: {narrow} slivers between crossings within a cell");
            assert!(narrow <= 2, "{level:?}: only the narrow turned corner's slivers");
            (level, report)
        })
        .collect();
    let tiles: Vec<TileKey> = cases.iter().flat_map(|case| case.1.clone()).collect();
    for (level, report) in reports {
        assert_wall_bars(&report, level, "corners within a cell of a tile side");
        assert!(report.strips > 0, "{level:?}: the strip rule drew them");
    }
    assert_exact_pruning(
        &terrain,
        &roadbed,
        &sites,
        &tiles,
        &tiles,
        "corners within a cell of a tile side",
    );
}

// Each tile bake of the walled fixture, the corners near a tile side and those within a cell of
// one at `GL0` to `GL2`, by its payload digest, as JSON lines to the file
// `METRUM_PAD_WALL_DIGESTS` names: two builds' bakes compared tile by tile (`tools/game.py
// compare test`; `TERRAIN-84`).
#[test]
#[ignore = "a product: METRUM_PAD_WALL_DIGESTS=FILE cargo test --lib pad_wall_fixture_digests -- --ignored"]
fn pad_wall_fixture_digests() {
    use std::fmt::Write;
    let out = std::env::var("METRUM_PAD_WALL_DIGESTS").expect("METRUM_PAD_WALL_DIGESTS");
    let (terrain, roadbed) = (flat_terrain(), RoadbedSystem::new(64.0));
    let (corners, by_level) = side_corner_sites();
    let (strips, cases) = strip_corner_sites();
    let fixtures: [(&str, &TestSites, Vec<TileKey>); 3] = [
        ("walled", &walled_sites(), walled_tiles()),
        ("corners", &corners, by_level.concat()),
        ("strips", &strips, cases.into_iter().flat_map(|case| case.1).collect()),
    ];
    let mut text = String::new();
    for (name, sites, tiles) in &fixtures {
        for level in [Level::Gl0, Level::Gl1, Level::Gl2] {
            for payload in bake_with(&terrain, &roadbed, *sites, tiles, level, Evaluation::Lanes) {
                let digest = crate::simulation::terrain::graded::fixtures::payload_digest([&payload]);
                let tile = payload.tile;
                writeln!(
                    text,
                    "{{\"fixture\":\"{name}\",\"level\":\"{level:?}\",\"tile\":[{},{}],\"digest\":\"{digest:016x}\"}}",
                    tile.x, tile.z
                )
                .expect("text");
            }
        }
    }
    std::fs::write(&out, text).expect("digests written");
}

// --- The exact tile sides (`TERRAIN-85`): the border a tile draws beside a neighbour. ---

// A level's lattice code, as the renderer gives it (`render_tests.rs` `level_code`).
fn lattice_code(level: Level) -> i32 {
    match level {
        Level::Gl0 => 0,
        Level::Gl1 => 1,
        Level::Gl2 => 2,
        Level::Gl3 { step } => 3 + i32::from(step).trailing_zeros() as i32,
    }
}

// A code's lattice spacing, half-metres (the shader's `cell_code_spacing_hm`).
fn code_spacing_hm(code: i32, cell_hm: i32) -> i32 {
    if code < 3 {
        1 << code
    } else {
        cell_hm << (code - 3)
    }
}

// The vertices a baked tile draws along one of its sides (0 west, x = 0; 1 east; 2 south,
// z = 0; 3 north) beside a neighbour of lattice code `side_code` (its own or coarser): every
// lattice point of the side snapped to the neighbour's lattice at or before it
// (`cell_vertex_position_hm`), the texel read there and a marked point moved by its row
// (`cell_drawn_m`). Per vertex its world position (the tile's origin plus the `f32` tile-local
// metres), its height's bits over a flat base (the delta) and whether it moved. Sorted, without
// repeats.
fn drawn_side(
    payload: &TilePayload,
    cell_m: f64,
    side: usize,
    side_code: i32,
) -> Vec<([u64; 2], u32, bool)> {
    let slot = slot_side(payload.level, cell_m);
    let (mut texels, mut rows) = (Vec::new(), Vec::new());
    pack_slot(payload, slot, &mut texels, &mut rows);
    let (texels, rows) = (f32s(&texels), f32s(&rows));
    let header = texels[slot * slot];
    let pads_at = header[2] as i32 + header[1] as i32;
    let cell_hm = (cell_m * 2.0).round() as i32;
    let own = code_spacing_hm(lattice_code(payload.level), cell_hm);
    let snap = code_spacing_hm(side_code, cell_hm);
    let origin = payload.tile.origin();
    let mut out: Vec<([u64; 2], u32, bool)> = (0..=128 / own)
        .map(|k| {
            let along = k * own / snap * snap;
            let fixed = if side.is_multiple_of(2) { 0 } else { 128 };
            let p_hm = if side < 2 { [fixed, along] } else { [along, fixed] };
            let index = p_hm.map(|v| (1 + v / own) as usize);
            let texel = texels[index[1] * slot + index[0]];
            let mut p = p_hm.map(|v| v as f32 * 0.5);
            let mark = (texel[3] as i32 >> 13) - 1;
            if mark >= 0 {
                p = moved_to(rows[(pads_at + mark) as usize], p);
            }
            let world = [origin[0] + f64::from(p[0]), origin[1] + f64::from(p[1])];
            (world.map(f64::to_bits), texel[0].to_bits(), mark >= 0)
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

// Pads crossing tile sides with their walled far side (a neighbour 1 m away, 1.5 m up) at places
// along the side that put a `GL3` lattice point (16 m) in the crossing's span, a `GL1` or `GL2`
// point on the crossing, a tile's corner in the span, and between those (`TERRAIN-85`); along a
// tile side in x and in z. Returns the sites and per pad pair its two tiles.
pub(crate) fn crossing_sites() -> (TestSites, Vec<[TileKey; 2]>) {
    let (mut pads, mut tiles) = (Vec::new(), Vec::new());
    let rect = |[x0, z0, x1, z1]: [f64; 4], height: f32| {
        let centre = [0.5 * (x0 + x1), 0.5 * (z0 + z1)].map(|v| v as f32);
        let half = [0.5 * (x1 - x0), 0.5 * (z1 - z0)].map(|v| v as f32);
        site(rectangle(centre, half, 0.0), height)
    };
    for (n, line) in [32.6, 47.3, 20.3, 21.0, 22.0, 63.4, 1.2].into_iter().enumerate() {
        let k = 20 + n as i32;
        let side = 128.0 * f64::from(k);
        // Across x = side, the far side z = line walled.
        pads.push(rect([side - 8.0, line - 8.0, side + 8.0, line], 0.0));
        pads.push(rect([side - 8.0, line + 1.0, side + 8.0, line + 5.0], 1.5));
        tiles.push([TileKey { x: 2 * k - 1, z: 0 }, TileKey { x: 2 * k, z: 0 }]);
        // Across z = side, the far side x = line walled.
        pads.push(rect([line - 8.0, side - 8.0, line, side + 8.0], 0.0));
        pads.push(rect([line + 1.0, side - 8.0, line + 5.0, side + 8.0], 1.5));
        tiles.push([TileKey { x: 0, z: 2 * k - 1 }, TileKey { x: 0, z: 2 * k }]);
    }
    (TestSites(pads), tiles)
}

// The exact tile sides (`TERRAIN-85`): two tiles sharing a side a walled pad side crosses draw
// the same border vertices there, bitwise in place and height, beside a neighbour at their own
// level and at every coarser one (`GL0` to `GL2` and `GL3`), the finer stitched to the coarser,
// both ways round: no pinhole and no crack. On the pad wall fixtures, the corners within a cell
// of a tile side and pads crossing tile sides at places whose span holds a `GL3` lattice point,
// a coarser level's point or a tile's corner. Some border vertices moved at every level.
#[test]
fn exact_tile_sides_share_their_border_vertices() {
    let (terrain, roadbed) = (flat_terrain(), RoadbedSystem::new(64.0));
    let levels = [Level::Gl0, Level::Gl1, Level::Gl2, Level::Gl3 { step: 2 }];
    let (corners, by_level) = side_corner_sites();
    let (strips, cases) = strip_corner_sites();
    let (crossings, pairs) = crossing_sites();
    let fixtures: [(&str, TestSites, Vec<TileKey>); 4] = [
        ("walled", walled_sites(), walled_tiles()),
        ("corners", corners, by_level.concat()),
        ("strips", strips, cases.into_iter().flat_map(|case| case.1).collect()),
        ("crossings", crossings, pairs.concat()),
    ];
    let (mut shared, mut moved) = (0, [0usize; 4]);
    for (name, sites, tiles) in &fixtures {
        let baked: Vec<Vec<TilePayload>> = (levels.iter())
            .map(|&level| bake_with(&terrain, &roadbed, sites, tiles, level, Evaluation::Lanes))
            .collect();
        for (a, ta) in tiles.iter().enumerate() {
            for (b, tb) in tiles.iter().enumerate() {
                // `a`'s east or north side is `b`'s west or south.
                let (side_a, side_b) = if (tb.x, tb.z) == (ta.x + 1, ta.z) {
                    (1, 0)
                } else if (tb.x, tb.z) == (ta.x, ta.z + 1) {
                    (3, 2)
                } else {
                    continue;
                };
                for (la, level_a) in levels.iter().enumerate() {
                    for (lb, level_b) in levels.iter().enumerate() {
                        let code = lattice_code(*level_a).max(lattice_code(*level_b));
                        let pa = drawn_side(&baked[la][a], 8.0, side_a, code);
                        let pb = drawn_side(&baked[lb][b], 8.0, side_b, code);
                        assert_eq!(
                            pa, pb,
                            "{name} {ta:?} {level_a:?} | {tb:?} {level_b:?}: the shared side"
                        );
                        shared += pa.len();
                        if la == lb {
                            moved[la] += pa.iter().filter(|v| v.2).count();
                        }
                    }
                }
            }
        }
    }
    eprintln!("TERRAIN-85 exact tile sides: {shared} border vertices shared, moved per level {moved:?}");
    assert!(moved.iter().all(|&n| n > 0), "every level moves border vertices: {moved:?}");
}

// Without a wall nothing moves: a level row of pads at one height, and pads that step down
// within 1:2 of each other.
#[test]
fn pads_within_their_banks_move_nothing() {
    let (terrain, roadbed) = (flat_terrain(), RoadbedSystem::new(64.0));
    let sites = TestSites(vec![
        site(rectangle([14.0, 20.0], [6.0, 8.0], 0.0), 1.0),
        site(rectangle([28.0, 20.0], [6.0, 8.0], 0.0), 1.0),
        site(rectangle([14.0, 44.0], [6.0, 6.0], 0.0), 0.5),
        site(rectangle([28.0, 44.0], [6.0, 6.0], 0.0), 1.5),
    ]);
    for level in [Level::Gl0, Level::Gl1, Level::Gl2] {
        for payload in bake_with(
            &terrain,
            &roadbed,
            &sites,
            &walled_tiles(),
            level,
            Evaluation::Lanes,
        ) {
            assert!(payload.pad_rows.is_empty() && payload.pad_walls.is_empty());
            assert_eq!(payload.stats.pad_marks, 0);
            assert!(payload.texels.iter().all(|t| t[3] < 8192.0));
        }
    }
}

// The `GL0` lattice answer the queries gave before round W2a at `(x, z)`: the `GL0` triangle
// under the point over its vertices' values (`query.rs` `Cell`), each a lattice point's query,
// asked once and kept in `values`.
fn lattice_answer(
    surface: &GradedSurface<'_>,
    x: f64,
    z: f64,
    (scratch, values): &mut (QueryScratch, HashMap<[i64; 2], f64>),
) -> f64 {
    let index = [x, z].map(|v| (v / 0.5).floor() as i64);
    let [fx, fz] = [
        (x - index[0] as f64 * 0.5) / 0.5,
        (z - index[1] as f64 * 0.5) / 0.5,
    ];
    let [i, j] = index;
    let (vertices, weights) = if fx >= fz {
        (
            [[i, j], [i + 1, j], [i + 1, j + 1]],
            [1.0 - fx, fx - fz, fz],
        )
    } else {
        (
            [[i, j], [i, j + 1], [i + 1, j + 1]],
            [1.0 - fz, fz - fx, fx],
        )
    };
    let v = vertices.map(|at| {
        *values.entry(at).or_insert_with(|| {
            surface.ground_height_at(at[0] as f64 * 0.5, at[1] as f64 * 0.5, scratch)
        })
    });
    weights[0] * v[0] + weights[1] * v[1] + weights[2] * v[2]
}

// The queries beside the walled fixture's sides at `GL0`: every point answers the old lattice
// value bitwise or lies within three cells of a walled side (a pad row); within one cell of one the
// answer is within 5 cm of the ported drawing, on a pad its height. Left out: points within a
// cell of the tile's side (the stretched cell kept there) or of a ramp's road edge (the fixture
// has no road there; in a town the road's seam owns that edge). The points of
// `rows_of_points` (of 1..640) on `tiles`.
fn assert_queries_answer_the_drawing(tiles: &[TileKey], rows_of_points: Range<i32>) {
    let (terrain, roadbed, sites) = (flat_terrain(), RoadbedSystem::new(64.0), walled_sites());
    let payloads = bake_with(
        &terrain,
        &roadbed,
        &sites,
        tiles,
        Level::Gl0,
        Evaluation::Lanes,
    );
    let surface = GradedSurface {
        terrain: &terrain,
        roadbed: &roadbed,
        sites: &sites,
        query_index: None,
    };
    let (mut scratch, mut lattice) = (QueryScratch::default(), Default::default());
    let mut buffer = SiteBuffer::default();
    let road_edges: Vec<[f64; 4]> = sites
        .0
        .iter()
        .flat_map(|s| &s.ramps)
        .flat_map(|ramp| ramp.rulings.windows(2).map(|w| [w[0].road, w[1].road]))
        .map(|[a, b]| [a.x, a.y, b.x, b.y].map(f64::from))
        .collect();
    let to_segment = |p: [f64; 2], r: [f64; 4]| {
        let (dx, dz) = (r[2] - r[0], r[3] - r[1]);
        let t = (((p[0] - r[0]) * dx + (p[1] - r[1]) * dz) / (dx * dx + dz * dz)).clamp(0.0, 1.0);
        (p[0] - r[0] - dx * t).hypot(p[1] - r[1] - dz * t)
    };
    let cell = 0.5 * 2f64.sqrt() + 1e-6;
    let (mut same, mut changed, mut near, mut held, mut worst) = (0, 0, 0, 0, 0.0f64);
    for payload in &payloads {
        let mesh = drawn(payload, 8.0, |_, _| 0.0);
        let origin = payload.tile.origin();
        buffer.gather(
            &sites,
            [origin[0], origin[1], origin[0] + TILE_M, origin[1] + TILE_M],
        );
        let rows: Vec<[f64; 4]> = (payload.pad_rows.iter())
            .filter(|r| r[0] != r[2] || r[1] != r[3])
            .map(|r| r.map(f64::from))
            .collect();
        // Every 10 cm within 1.5 m of a walled side, every 70 cm elsewhere (each index-free
        // query beside a pad's edge finds its tile's walled sides again).
        for kz in rows_of_points.clone() {
            for kx in 1..640 {
                let (lx, lz) = (kx as f64 * 0.1 + 0.013, kz as f64 * 0.1 + 0.007);
                let walled = rows
                    .iter()
                    .map(|&r| to_segment([lx, lz], r))
                    .fold(f64::INFINITY, f64::min);
                if walled > 1.5 && (kx % 7 != 0 || kz % 7 != 0) {
                    continue;
                }
                let (x, z) = (origin[0] + lx, origin[1] + lz);
                let answer = surface.ground_height_at(x, z, &mut scratch);
                if answer.to_bits() == lattice_answer(&surface, x, z, &mut lattice).to_bits() {
                    same += 1;
                } else {
                    changed += 1;
                    // A moved point lies within a cell of its side (or a spacing past its end),
                    // and the drawing is read where one lies within a cell of the point's.
                    assert!(
                        walled <= 3.0 * cell,
                        "({x}, {z}) answers anew {walled} m from a walled side"
                    );
                }
                let edge = road_edges
                    .iter()
                    .map(|&r| to_segment([x, z], r))
                    .fold(f64::INFINITY, f64::min);
                let at_side = lx.min(lz).min(TILE_M - lx).min(TILE_M - lz);
                if walled > cell || edge <= cell || at_side <= cell {
                    continue;
                }
                near += 1;
                // On a pad or ramp (2 cm inside its edge, past the predicates' tolerance).
                let inside = [[0.02, 0.0], [-0.02, 0.0], [0.0, 0.02], [0.0, -0.02]]
                    .iter()
                    .all(|[dx, dz]| buffer.hold_at(x + dx, z + dz).is_some());
                if let Some(hold) = buffer.hold_at(x, z).filter(|_| inside) {
                    held += 1;
                    assert!(
                        (answer - hold).abs() < 1e-5,
                        "({x}, {z}): {answer} on a hold of {hold}"
                    );
                }
                if let Some((t, _)) = mesh.holding([lx, lz]) {
                    let error = (mesh.plane(t, [lx, lz]) - answer).abs();
                    // Within the predicate's millimetre of a side the wall itself stands.
                    if walled > 0.002 {
                        worst = worst.max(error);
                    }
                }
            }
        }
    }
    eprintln!(
        "TERRAIN-83 W2a queries {tiles:?} {rows_of_points:?}: {same} points as before, {changed} answered anew; {near} within a \
         cell of a walled side ({held} on a pad or ramp), within {worst:.4} m of the drawing"
    );
    assert!(changed > 0 && held > 0);
    assert!(
        worst <= 0.05,
        "the near-wall answer within 5 cm of the drawing: {worst}"
    );
}

#[test]
fn queries_answer_the_drawing_beside_the_ramped_pads_walls() {
    assert_queries_answer_the_drawing(&walled_tiles()[..1], 1..640);
}

#[test]
fn queries_answer_the_drawing_past_the_tile_sides() {
    assert_queries_answer_the_drawing(&walled_tiles()[2..], 1..640);
}

// The tile of the rows, the terraces and the turned pair, in four bands of its rows of points.
#[test]
fn queries_answer_the_drawing_beside_the_pads_in_the_first_16_m() {
    assert_queries_answer_the_drawing(&walled_tiles()[1..2], 1..160);
}

#[test]
fn queries_answer_the_drawing_beside_the_pads_from_16_to_32_m() {
    assert_queries_answer_the_drawing(&walled_tiles()[1..2], 160..320);
}

#[test]
fn queries_answer_the_drawing_beside_the_pads_from_32_to_48_m() {
    assert_queries_answer_the_drawing(&walled_tiles()[1..2], 320..480);
}

#[test]
fn queries_answer_the_drawing_beside_the_pads_from_48_m_on() {
    assert_queries_answer_the_drawing(&walled_tiles()[1..2], 480..640);
}

// A placement that walls a neighbour's side, and its removal: at `GL0` to `GL2` the tiles the
// site selection marks hold every tile whose bake changes (pad rows, moved points and faces
// included), so a selected rebuild equals a full one bitwise; on the walled fixture, on the
// corners near a tile side and on those within a cell of one (`TERRAIN-84`).
#[test]
fn a_walling_placement_selects_every_tile_it_changes() {
    let near = |r: std::ops::Range<i32>| {
        r.clone()
            .flat_map(|x| r.clone().map(move |z| TileKey { x, z }))
            .collect::<Vec<_>>()
    };
    // Each upper neighbour in turn, placed and removed, over the tiles about it.
    let walled: Vec<(usize, Vec<TileKey>)> =
        [1, 3, 5, 7, 9].map(|upper| (upper, near(-3..4))).into();
    assert_selects_walling_placements(&walled_sites(), &walled);
    // The corners' pairs: per level and lattice variant one along x then one along z, each pair's
    // two tiles and the ring about them.
    let about = |tiles: &[TileKey]| {
        let mut about: Vec<TileKey> = (tiles.iter())
            .flat_map(|t| (-1..2).flat_map(move |x| (-1..2).map(move |z| (t.x + x, t.z + z))))
            .map(|(x, z)| TileKey { x, z })
            .collect();
        about.sort_by_key(|t| (t.x, t.z));
        about.dedup();
        about
    };
    let (corners, by_level) = side_corner_sites();
    let pairs = by_level.iter().flat_map(|tiles| tiles.chunks(2));
    let uppers: Vec<(usize, Vec<TileKey>)> = pairs
        .enumerate()
        .map(|(pair, tiles)| (2 * pair + 1, about(tiles)))
        .collect();
    assert_selects_walling_placements(&corners, &uppers);
    // Within a cell: each case's upper neighbour (pads lower then upper, case by case; the tile
    // corner's pad last).
    let (strips, cases) = strip_corner_sites();
    let uppers: Vec<(usize, Vec<TileKey>)> = (cases.iter().enumerate())
        .map(|(case, (_, tiles))| (2 * case + 1, about(tiles)))
        .collect();
    assert_selects_walling_placements(&strips, &uppers);
}

fn assert_selects_walling_placements(full: &TestSites, uppers: &[(usize, Vec<TileKey>)]) {
    use crate::simulation::buildings::allocator::SiteChange;
    let (terrain, roadbed) = (flat_terrain(), RoadbedSystem::new(64.0));
    for (upper, tiles) in uppers {
        let (upper, tiles) = (*upper, &tiles[..]);
        let mut without = full.clone();
        let placed = without.0.remove(upper);
        let change: SiteChange = placed.change();
        for level in [Level::Gl0, Level::Gl1, Level::Gl2] {
            let before = bake_with(
                &terrain,
                &roadbed,
                &without,
                tiles,
                level,
                Evaluation::Lanes,
            );
            let after = bake_with(&terrain, &roadbed, full, tiles, level, Evaluation::Lanes);
            for (sites, label) in [(full, "place"), (&without, "remove")] {
                let (mut scratch, mut selected) = (SelectScratch::default(), Vec::new());
                dirty_tiles_for_site_changes(
                    &terrain,
                    &roadbed,
                    sites,
                    &[change],
                    level,
                    &mut scratch,
                    &mut selected,
                );
                for (a, b) in before.iter().zip(&after) {
                    let moved = a
                        .texels
                        .iter()
                        .zip(&b.texels)
                        .any(|(p, q)| p.map(f32::to_bits) != q.map(f32::to_bits))
                        || a.pad_rows != b.pad_rows
                        || a.pad_walls != b.pad_walls
                        || a.walls != b.walls;
                    assert!(
                        !moved || selected.contains(&a.tile),
                        "site {upper} {label} {level:?}: {:?} changed but is not selected",
                        a.tile
                    );
                }
            }
        }
    }
}

// The near-wall answer without a query index (`TERRAIN-83` round W2c, the analysis F7's note):
// ground, surface and four-contact queries on the calling thread over the walled fixture's
// tiles, and over the same pads all level (no wall). Away from a pad's seams a point answers in
// `O(sites in the window)`; within 4 m of one, the tile's walled sides are found again for each
// prepared window, walls or none. Median of 5 runs over 2,000 points.
#[test]
#[ignore = "controlled release timing: cargo test --release --lib benchmark_walled_point_queries_without_an_index -- --ignored --nocapture"]
fn benchmark_walled_point_queries_without_an_index() {
    use std::time::Instant;
    let (terrain, roadbed) = (flat_terrain(), RoadbedSystem::new(64.0));
    let walled = walled_sites();
    let mut level = walled.clone();
    for site in &mut level.0 {
        site.height = 0.0;
        for ramp in &mut site.ramps {
            for ruling in &mut ramp.rulings {
                ruling.road_height_m = 0.0;
            }
        }
    }
    let points: Vec<(f64, f64)> = (0..2_000)
        .map(|i| {
            let t = i as f64 * 0.618_033_988_75;
            (2.0 + t.fract() * 60.0, -38.0 + (t * 7.3).fract() * 100.0)
        })
        .collect();
    for (name, sites) in [("walled", &walled), ("level", &level)] {
        let surface = GradedSurface {
            terrain: &terrain,
            roadbed: &roadbed,
            sites,
            query_index: None,
        };
        let mut scratch = QueryScratch::default();
        let mut buffer = SiteBuffer::default();
        buffer.gather(sites, [-64.0, -64.0, 128.0, 128.0]);
        let near = points
            .iter()
            .filter(|&&(x, z)| buffer.seams_near(x, z, 4.0))
            .count();
        let mut record =
            serde_json::json!({ "fixture": name, "points": points.len(), "near": near });
        let mut time = |label: &str, run: &mut dyn FnMut(f64, f64) -> f64| {
            let mut runs = Vec::new();
            let mut sum = 0.0;
            for _ in 0..5 {
                let start = Instant::now();
                for &(x, z) in &points {
                    sum += run(x, z);
                }
                runs.push(start.elapsed().as_secs_f64() * 1e6 / points.len() as f64);
            }
            runs.sort_by(f64::total_cmp);
            record[format!("{label}_us")] = runs[2].into();
            std::hint::black_box(sum);
        };
        time("ground", &mut |x, z| surface.ground_height_at(x, z, &mut scratch));
        time("surface", &mut |x, z| surface.surface_height_at(x, z, &mut scratch));
        time("near4", &mut |x, z| {
            surface.gather_near(x, z, 2.5, &mut scratch);
            [(2.5, 1.0), (2.5, -1.0), (-2.5, 1.0), (-2.5, -1.0)]
                .iter()
                .map(|(dx, dz)| surface.surface_height_near(x + dx, z + dz, &mut scratch))
                .sum::<f64>()
                / 4.0
        });
        eprintln!("WALLED_QUERIES {record}");
    }
}
