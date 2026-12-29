// SPDX-License-Identifier: GPL-3.0-or-later

//! `TERRAIN-87`: the walled pad sides of a fixed random sequence of walls near tile lines, drawn
//! through the ported shader arithmetic (`pad_wall_tests::check_walls`) at `GL0` to `GL2` and
//! reported per family. The sequence is the analysis of `TERRAIN-84`/`85`'s (2026-12-02): 80
//! walls through a random point within 2 m of a tile corner at a random angle, and 60 pad corners
//! standing 0.05 to 2 m past a tile side, turned 10 to 80 degrees. Its families at each level:
//! a wall crossing a tile side within one lattice cell of the tile's corner, or farther; a turned
//! corner whose two crossings of the tile side hold fewer than two lattice points between them,
//! or two and more. The first of each pair is `TERRAIN-86`'s (reported only); the second carries
//! the bars: no triangle above a pad, no fin, the bank within 1 mm of the wall's top.

use super::pad_wall_fixtures::{WallReport, check_walls, flat_terrain, site, test_pads, true_tops};
use super::site_fixtures::{TestSites, rectangle};
use super::fixtures::bake_with;
use super::tile::Evaluation;
use super::*;
use crate::simulation::network::roadbed::RoadbedSystem;

// The tile line the turned corners stand past, and the first tile index of the sequence: the
// cases stand at the tile sides `128 k` up to 19 km from the origin, within the default 20 km
// world. (The analysis put them at 16 to 34 km; past 32,768 m the `f32` footprint predicate
// rounds the wall's top read 2 mm outside a pad's corner onto the pad, a precision limit of
// larger worlds outside this sequence.)
const TURNED_LINE_M: f64 = 20.0;
const FIRST_K: i32 = 8;

struct Case {
    name: String,
    // A wall through the 2 m about the tile corner `(side, 64)`, else a turned corner past the
    // tile side `x = side`.
    corner_wall: bool,
    side: f64,
    tiles: Vec<TileKey>,
    // The case's lower and upper pads (indices into the sites).
    pads: [usize; 2],
}

impl Case {
    // The family at lattice spacing `s`, from the lower pad's outline `ring`: (corner wall,
    // turned corner) x (`TERRAIN-86`'s, the bars'). `TERRAIN-86`'s where a side of the pad crosses
    // a tile line (`x = side`, `z = 64`) within one cell of the tile corner, or two neighbouring
    // crossings of one tile line by its sides hold fewer than two lattice points between them
    // (one for the pad at each).
    fn family(&self, ring: &[[f64; 2]], s: f64) -> usize {
        let corner = [self.side, 64.0];
        let mut narrow = false;
        for axis in 0..2 {
            // The other coordinate of each crossing of the line `axis = corner[axis]`.
            let mut at = [f64::NAN; 4];
            let mut count = 0;
            for k in 0..ring.len() {
                let (p, q) = (ring[k], ring[(k + 1) % ring.len()]);
                let v = corner[axis];
                if (p[axis] - v) * (q[axis] - v) > 0.0 || p[axis] == q[axis] {
                    continue;
                }
                let t = (v - p[axis]) / (q[axis] - p[axis]);
                if count < at.len() {
                    at[count] = p[1 - axis] + t * (q[1 - axis] - p[1 - axis]);
                    count += 1;
                }
            }
            let at = &mut at[..count];
            narrow |= at
                .iter()
                .any(|&w| (w - corner[1 - axis]).abs() <= s + 1.0e-9);
            at.sort_by(f64::total_cmp);
            narrow |= at.windows(2).any(|pair| {
                let between = ((pair[0] / s).floor() as i64 + 1..)
                    .take_while(|&n| (n as f64) * s < pair[1])
                    .count();
                between < 2
            });
        }
        2 * usize::from(!self.corner_wall) + usize::from(!narrow)
    }
}

const FAMILIES: [&str; 4] = [
    "corner walls, TERRAIN-86's (a crossing within a cell of the tile corner or a narrow pair)",
    "corner walls, crossings farther than a cell, pairs two points apart",
    "turned corners, TERRAIN-86's (fewer than two lattice points between the crossings)",
    "turned corners, two or more lattice points between the crossings",
];

// The fixed random sequence (xorshift64, the analysis' seed), each case at its own tile side
// `128 k`, lower pad then upper.
fn random_wall_sites() -> (TestSites, Vec<Case>) {
    let (mut pads, mut cases) = (Vec::new(), Vec::new());
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut unit = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    // The pads about `pivot` turned `degrees`: the lower one (16 x 8 m) with its side through
    // `pivot` along the turned x axis (its region below it in turned z) at `offset_x`, the upper
    // one (16 x 4 m) 1 m beyond and 1.5 m up (a 1 m wall).
    let mut push = |pivot: [f64; 2], degrees: f64, offset_x: f64| {
        let (s, c) = degrees.to_radians().sin_cos();
        let turned = |offset: [f64; 2], half: [f64; 2], height: f32| {
            let centre = [
                pivot[0] + c * offset[0] - s * offset[1],
                pivot[1] + s * offset[0] + c * offset[1],
            ];
            let (centre, half) = (centre.map(|v| v as f32), half.map(|v| v as f32));
            site(rectangle(centre, half, degrees as f32), height)
        };
        pads.push(turned([offset_x, -4.0], [8.0, 4.0], 0.0));
        pads.push(turned([offset_x, 3.0], [8.0, 2.0], 1.5));
        [pads.len() - 2, pads.len() - 1]
    };
    let mut k = FIRST_K;
    for n in 0..80 {
        let side = 128.0 * f64::from(k);
        let (u, v) = (4.0 * unit() - 2.0, 4.0 * unit() - 2.0);
        let degrees = (180.0 * unit() - 90.0).round();
        let pivot = [
            side + (u * 100.0).round() / 100.0,
            64.0 + (v * 100.0).round() / 100.0,
        ];
        let pair = push(pivot, degrees, 0.0);
        cases.push(Case {
            name: format!(
                "R cut {n} at {:.2} {:.2} deg {degrees}",
                pivot[0] - side,
                pivot[1] - 64.0
            ),
            corner_wall: true,
            side,
            tiles: vec![
                TileKey { x: 2 * k - 1, z: 0 },
                TileKey { x: 2 * k, z: 0 },
                TileKey { x: 2 * k - 1, z: 1 },
                TileKey { x: 2 * k, z: 1 },
            ],
            pads: pair,
        });
        k += 1;
    }
    for n in 0..60 {
        let side = 128.0 * f64::from(k);
        let d = ((0.05 + 1.95 * unit()) * 100.0).round() / 100.0;
        let v = (unit() * 100.0).round() / 100.0;
        let degrees = -(10.0 + 70.0 * unit()).round();
        let corner = [side + d, TURNED_LINE_M + v];
        let pair = push(corner, degrees, -8.0);
        cases.push(Case {
            name: format!("R turned {n} d {d} v {v} deg {degrees}"),
            corner_wall: false,
            side,
            tiles: vec![TileKey { x: 2 * k - 1, z: 0 }, TileKey { x: 2 * k, z: 0 }],
            pads: pair,
        });
        k += 1;
    }
    (TestSites(pads), cases)
}

// What one case shows at one level.
#[derive(Clone, Copy, Debug, Default)]
struct Figures {
    // Drawn triangles above a pad along a walled side, their area over it and volume above it.
    above: usize,
    above_m2: f64,
    above_m3: f64,
    // Vertical triangles in a tile side's plane above a pad, and their area.
    fins: usize,
    fins_m2: f64,
    // The drawn bank off the wall's top at face points, anywhere (tile sides and their corner
    // cells included), metres.
    bank_m: f64,
    unresolved: u32,
    // Drawn triangles above a pad nearer an unwalled side (the soft edge where the ground rises
    // within 1:2, as before the walls), and the grass mask's clearance beyond the walls (square
    // metres): reported, not bars.
    soft: usize,
    bare_m2: f64,
}

impl Figures {
    fn of(report: &WallReport) -> Self {
        Self {
            above: report.above + report.above_at_side + report.above_fixed,
            above_m2: report.above_m2,
            above_m3: report.above_m3,
            fins: report.slivers + report.slivers_at_corner,
            fins_m2: report.fins_m2,
            bank_m: (report.bank_max_m)
                .max(report.bank_side_max_m)
                .max(report.bank_corner_max_m),
            unresolved: report.unresolved,
            soft: report.above_unwalled,
            bare_m2: report.bare_m2,
        }
    }

    fn clean(&self) -> bool {
        self.above == 0 && self.fins == 0 && self.bank_m <= 0.001
    }
}

// A family's figures at one level: cases, clean ones, and the sums and maxima.
#[derive(Debug, Default)]
struct Family {
    cases: usize,
    clean: usize,
    above: usize,
    above_m2: f64,
    above_m3: f64,
    fins: usize,
    fins_m2: f64,
    bank_max_m: f64,
    unresolved: u32,
    soft: usize,
    bare_m2: f64,
    // The cases not clean.
    misses: Vec<String>,
}

// The random sequence at `GL0`, `GL1` and `GL2`, per family; each case's figures as JSON lines to
// the file `METRUM_PAD_WALL_RANDOM` names when set (two builds compared case by case with
// `tools/game.py compare test`). Returns per level the four families.
fn measure_random_walls() -> Vec<(Level, [Family; 4])> {
    use std::fmt::Write;
    let (terrain, roadbed) = (flat_terrain(), RoadbedSystem::new(64.0));
    let (sites, cases) = random_wall_sites();
    let pads = test_pads(&sites);
    let mut rows = String::new();
    let levels = [Level::Gl0, Level::Gl1, Level::Gl2];
    let out = levels
        .into_iter()
        .map(|level| {
            let spacing = level.spacing_m(8.0);
            let mut families: [Family; 4] = Default::default();
            for case in &cases {
                let payloads =
                    bake_with(&terrain, &roadbed, &sites, &case.tiles, level, Evaluation::Lanes);
                let own = [pads[case.pads[0]].clone(), pads[case.pads[1]].clone()];
                let tops = true_tops(&terrain, &roadbed, &sites);
                let report = check_walls(&payloads, 8.0, |_, _| 0.0, &own, |_, _| false, tops);
                let f = Figures::of(&report);
                let ring: Vec<[f64; 2]> = (sites.0[case.pads[0]].footprint.iter())
                    .map(|p| [f64::from(p.x), f64::from(p.y)])
                    .collect();
                let family = case.family(&ring, spacing);
                let total = &mut families[family];
                total.cases += 1;
                total.clean += usize::from(f.clean());
                total.above += f.above;
                total.above_m2 += f.above_m2;
                total.above_m3 += f.above_m3;
                total.fins += f.fins;
                total.fins_m2 += f.fins_m2;
                total.bank_max_m = total.bank_max_m.max(f.bank_m);
                total.unresolved += f.unresolved;
                total.soft += f.soft;
                total.bare_m2 += f.bare_m2;
                if !f.clean() {
                    total.misses.push(format!("{}: {f:?} {:?}", case.name, report.misses));
                }
                writeln!(
                    rows,
                    "{{\"case\":\"{}\",\"level\":\"{level:?}\",\"family\":{family},\"above\":{},\"above_m2\":{:.4},\"above_m3\":{:.4},\"fins\":{},\"fins_m2\":{:.4},\"bank_m\":{:.4},\"unresolved\":{},\"soft\":{},\"bare_m2\":{:.4}}}",
                    case.name, f.above, f.above_m2, f.above_m3, f.fins, f.fins_m2, f.bank_m, f.unresolved,
                    f.soft, f.bare_m2
                )
                .expect("text");
            }
            (level, families)
        })
        .collect();
    if let Ok(file) = std::env::var("METRUM_PAD_WALL_RANDOM") {
        std::fs::write(file, rows).expect("rows written");
    }
    out
}

fn print_families(levels: &[(Level, [Family; 4])]) {
    for (level, families) in levels {
        for (name, f) in FAMILIES.iter().zip(families) {
            eprintln!(
                "TERRAIN-87 {level:?} {name}: {} of {} clean; {} triangles above a pad, {:.3} m2, \
                 {:.3} m3; {} fins, {:.3} m2; bank off the top at most {:.4} m; {} unresolved; \
                 {} soft-edge triangles; {:.3} m2 bare beyond the walls",
                f.clean,
                f.cases,
                f.above,
                f.above_m2,
                f.above_m3,
                f.fins,
                f.fins_m2,
                f.bank_max_m,
                f.unresolved,
                f.soft,
                f.bare_m2
            );
        }
    }
    for (level, families) in levels {
        for (name, f) in FAMILIES.iter().zip(families).skip(1).step_by(2) {
            for miss in &f.misses {
                eprintln!("TERRAIN-87 {level:?} {name} miss: {miss}");
            }
        }
    }
}

// The random sequence per family at `GL0` to `GL2`, printed (with each bar family's misses):
// the bar families draw no triangle above a pad and no fin, the bank within 1 mm of the face's
// top, but one case named in the record (`TERRAIN-87`): at `GL2` the 45 degree wall `R cut 40`
// crosses the tile side 1.41 m before its neighbour pad's side does, and no `GL2` lattice point
// of the tile side lies in the bank between, so its crossing has no point for the wall's top.
#[test]
fn random_walls_near_tile_lines_draw_an_exact_edge() {
    let levels = measure_random_walls();
    print_families(&levels);
    for (level, families) in &levels {
        assert_eq!(families.iter().map(|f| f.cases).sum::<usize>(), 140);
        for (name, f) in FAMILIES.iter().zip(families).skip(1).step_by(2) {
            let misses: Vec<&String> = (f.misses.iter())
                .filter(|miss| !(*level == Level::Gl2 && miss.starts_with("R cut 40 at ")))
                .collect();
            assert!(misses.is_empty(), "{level:?} {name}: {misses:#?}");
        }
    }
}

// Each case's figures at `GL0` to `GL2` as JSON lines to the file `METRUM_PAD_WALL_RANDOM` names:
// two builds compared case by case (`tools/game.py compare test ... --key case,level --worse
// above_m2,fins,fins_m2,bank_m`).
#[test]
#[ignore = "a product: METRUM_PAD_WALL_RANDOM=FILE cargo test --lib pad_wall_random_figures -- --ignored"]
fn pad_wall_random_figures() {
    std::env::var("METRUM_PAD_WALL_RANDOM").expect("METRUM_PAD_WALL_RANDOM");
    measure_random_walls();
}
