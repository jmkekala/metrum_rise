// SPDX-License-Identifier: GPL-3.0-or-later

//! `simulation::parcels::frontage::tests::turns` in a whole city.

use crate::simulation::parcels::blocks::WorldFrame;
use crate::simulation::parcels::frontage::cut::cut_block;
use crate::simulation::parcels::frontage::matching::{MatchCounters, match_block};
use crate::simulation::parcels::frontage::tests::review_fixtures::{Measures, measure};
use crate::simulation::parcels::frontage::tests::turns_fixtures::parse_lines;
use crate::simulation::parcels::types::{Block, EdgeKind, Point};

/// The sweep's "alternate sides, houses and shops" like for like (round B): the pattern zones
/// a side by its index, and a side parted in two shifts the indices after it, so the same
/// pattern is other zoning on the two block makers. Here the zoning is frontage lines, as a
/// player paints it: with `PARCEL_ALT_LINES_WRITE` set, each set's blocks are zoned by the
/// pattern and a line drawn along each zoned side's street edges, written to
/// `PARCEL_ALT_LINES/<set>.lines`; without it, those lines are read. Either way every block is
/// zoned by the lines (20.2), cut and measured; with `PARCEL_ALT_BLOCKS` set, each block with
/// land in no parcel beside a zoned street is printed by its least vertex. `PARCEL_CITY_ROADS`
/// adds the benchmark city.
#[test]
#[ignore = "the review's probe (round B); PARCEL_ALT_LINES names a folder"]
fn the_alternate_sides_by_lines() {
    use crate::nodes::sim::city_tests::parcels::frontage_sweeps_fixtures::game_blocks;
    use crate::simulation::parcels::frontage::tests::sweeps_fixtures::{PATTERNS, zoning_by};
    use rayon::prelude::*;
    let dir = std::path::PathBuf::from(std::env::var("PARCEL_ALT_LINES").unwrap());
    let write = std::env::var("PARCEL_ALT_LINES_WRITE").is_ok();
    let blocks_too = std::env::var("PARCEL_ALT_BLOCKS").is_ok();
    let world = WorldFrame::new((-60_000.0, -60_000.0), (120_000.0, 120_000.0));
    let pattern = PATTERNS[3].1;
    for (i, (set, blocks)) in game_blocks().into_iter().enumerate() {
        let path = dir.join(format!("{i}.lines"));
        let text = if write {
            let mut text = String::from("metrum-rise frontage lines 1\n");
            let mut id = 0;
            for b in &blocks.blocks {
                let z = zoning_by(b, pattern);
                let n = b.input.outline.len();
                for (s, pieces) in z.sides.iter().enumerate() {
                    let Some(piece) = pieces.first() else {
                        continue;
                    };
                    // the side's street edges are one run of the outline: from the edge whose
                    // predecessor is not on the side, round to the last on it
                    let on = |e: usize| {
                        b.input.edge_kind[e] == EdgeKind::Street
                            && b.input.edge_side[e] as usize == s
                    };
                    let first = (0..n).find(|&e| on(e) && !on((e + n - 1) % n)).unwrap_or(0);
                    let count = (0..n).take_while(|&k| on((first + k) % n)).count();
                    let o = b.origin;
                    let points: Vec<Point> = (0..=count)
                        .map(|k| b.input.outline[(first + k) % n])
                        .map(|p| [p[0] + o[0], p[1] + o[1]])
                        .collect();
                    id += 1;
                    let xs: Vec<String> = points.iter().flatten().map(|v| v.to_string()).collect();
                    let code = piece.value.code();
                    let row = format!("l {id} {code} {} {}\n", points.len(), xs.join(" "));
                    text.push_str(&row);
                }
            }
            std::fs::write(&path, &text).unwrap();
            text
        } else {
            std::fs::read_to_string(&path).unwrap()
        };
        let lines = parse_lines(&text, world);
        let parts: Vec<Measures> = crate::thread_pools::install(|| {
            (blocks.blocks.par_iter())
                .filter_map(|b| {
                    let normal = Block::new(&b.input).ok()?;
                    let z = match_block(b, &normal, &lines, &mut MatchCounters::default());
                    let cut = cut_block(b, &z)?;
                    let ms = measure(b, &z, &cut);
                    if blocks_too && ms.beside_zoned.0 > 0 {
                        let o = b.input.outline[0];
                        let at = [b.origin[0] + o[0], b.origin[1] + o[1]];
                        eprintln!(
                            "B_ALT_BLOCK {i} at {at:?} sides {}: {}",
                            b.input.sides.len(),
                            ms.line()
                        );
                    }
                    Some(ms)
                })
                .collect()
        });
        let mut all = Measures::default();
        parts.iter().for_each(|x| all.add(x));
        eprintln!(
            "B_ALT {set} ({} blocks, {} lines), alternate sides by lines: {}",
            blocks.blocks.len(),
            lines.len(),
            all.line()
        );
    }
}
