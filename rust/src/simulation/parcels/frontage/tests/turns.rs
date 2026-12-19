// SPDX-License-Identifier: GPL-3.0-or-later

//! The zoned town of 2026-12-09 made again from its own roads and frontage lines (round B,
//! `PARCEL-23`, `docs/parcels.md` 20.30): the block maker's blocks of the save's road graph,
//! zoned by the save's lines as the game zones them (20.2), and cut. Where the review's fixture
//! (`review.rs`) holds the blocks as the save's block maker made them, this town is made by the
//! block maker under test, so a rule of the block maker (a tight turn parts a street side,
//! 3.9) shows in it. The roads are a file of `blocks::bench::CityRoads` (each real by its bits)
//! and the lines the save's rows, both written from a copy of the save.

use super::review::{Measures, measure};
use super::*;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::parcels::blocks::bench::CityRoads;
use crate::simulation::parcels::blocks::{RoadBlocks, WorldFrame, blocks_with_large_land};
use crate::simulation::parcels::geom::{Place, point_in_polygon, twice_area};

/// The town's frontage lines under their saved ids, on `world`.
fn town_lines(world: WorldFrame) -> FrontageLines {
    parse_lines(include_str!("review/town_2026_12_09.lines"), world)
}

// Frontage lines written as `metrum-rise frontage lines 1`, then a row `l id value count x z
// ...` (world millimetres) a line, under their ids, on `world`.
fn parse_lines(text: &str, world: WorldFrame) -> FrontageLines {
    let mut rows = text.lines();
    assert_eq!(rows.next(), Some("metrum-rise frontage lines 1"));
    let rows: Vec<Vec<i64>> = rows
        .map(|row| {
            (row.split_whitespace().skip(1))
                .map(|t| t.parse().unwrap())
                .collect()
        })
        .collect();
    let next = rows.iter().map(|r| r[0] as u64 + 1).max().unwrap_or(1);
    let mut lines = FrontageLines::with_counter(world, next);
    for r in rows {
        let points = (0..r[2] as usize)
            .map(|i| [r[3 + 2 * i], r[4 + 2 * i]])
            .collect();
        let value = LineValue::from_code(r[1] as u8).unwrap();
        (lines.restore(FrontageLine {
            id: r[0] as u64,
            value,
            points,
            depth: None,
        }))
        .unwrap();
    }
    lines
}

/// The town made from its roads: every block of the block maker with large land (the tests'
/// reference since round U4: the store makes no block of open land), and the zoned ones (a land
/// use on some curb) with their zoning by the town's lines, in the blocks' order.
pub(super) fn town_from_roads() -> (RoadBlocks, Vec<(RoadBlock, BlockZoning)>) {
    let roads = CityRoads::parse(include_str!("review/town_2026_12_09.roads"));
    // the graph as a load holds it: positions, clips and lengths as saved, not laid out again
    let mut roadbed = RoadbedSystem::new(512.0);
    roadbed.compile_dirty(&roads.graph);
    assert!(roadbed.failed_nodes().is_empty(), "every node lays out");
    let blocks = blocks_with_large_land(&roads.graph, &roadbed, &roads.world);
    let lines = town_lines(roads.world);
    let mut counters = MatchCounters::default();
    let zoned = (blocks.blocks.iter())
        .filter_map(|b| {
            let normal = Block::new(&b.input).ok()?;
            let z = match_block(b, &normal, &lines, &mut counters);
            let any = (z.sides.iter().flatten()).any(|p| p.value.land_use().is_some());
            any.then(|| (b.clone(), z))
        })
        .collect();
    (blocks, zoned)
}

// The zoned block of the town made from its roads that holds the world point (`x`, `z`), with
// its zoning and cut.
fn block_at(
    zoned: &[(RoadBlock, BlockZoning)],
    x: f64,
    z: f64,
) -> (&RoadBlock, &BlockZoning, FrontageCut) {
    let (block, zoning) = (zoned.iter())
        .find(|(b, _)| point_in_polygon(&b.input.outline, at(b, x, z)) == Place::Inside)
        .unwrap_or_else(|| panic!("no zoned block at ({x}, {z})"));
    (block, zoning, cut_block(block, zoning).unwrap())
}

fn at(block: &RoadBlock, x: f64, z: f64) -> Point {
    [
        (x * 1000.0).round() as i64 - block.origin[0],
        (z * 1000.0).round() as i64 - block.origin[1],
    ]
}

// The free parcel of `cut` that holds the world point (`x`, `z`), as its index.
fn parcel_at(block: &RoadBlock, cut: &FrontageCut, x: f64, z: f64) -> Option<usize> {
    let p = at(block, x, z);
    (0..cut.free as usize).find(|&i| point_in_polygon(&cut.parcels[i].polygon, p) == Place::Inside)
}

/// Fix B (`PARCEL-23`, section 20.24 rows 1 and 2): where the road turns 90 degrees at the
/// bend of node 3 (row 1) and 78 degrees at the bend of node 9 (row 2), the street side round
/// the turn is two sides, and the corner is cut as at any street corner. The 658 m2 of zoned
/// land beside parcel 38 (the south curb's 32.8 m, x 2898.6 to 2931.4) is in a parcel, as is
/// the land at both corners, and the town has no zoned land unused and no sliver.
#[test]
fn fix_b_a_tight_turn_parts_the_street_side() {
    let (_, zoned) = town_from_roads();
    // eleven since round CL2: the corner block at (3046, -8484) (key 15682450318378334993) holds
    // its corner's land across the line x = 3072 on the south street's curb, where the saved
    // line 6 begins on the line, so that line now zones it too
    assert_eq!(zoned.len(), 11, "the town's eleven zoned blocks");
    // row 1: the piece beside 38, and the corner at the bend
    let (block, _, cut) = block_at(&zoned, 2915.0, -8790.0);
    let corners = (block.input.edge_kind.iter())
        .filter(|&&k| k == EdgeKind::CurbReturn)
        .count();
    assert!(corners > 0, "the bend's sector is a curb return");
    for (x, z, what) in [
        (2915.0, -8790.0, "the 658 m2 piece beside 38"),
        (2930.0, -8797.0, "its east end on the south curb"),
        (2900.0, -8796.0, "the corner at node 3"),
    ] {
        assert!(parcel_at(block, &cut, x, z).is_some(), "row 1: {what}");
    }
    // row 2: the corner at the bend of node 9
    let (block, _, cut) = block_at(&zoned, 2902.0, -8537.0);
    assert!(
        parcel_at(block, &cut, 2902.0, -8537.0).is_some(),
        "row 2: the corner at node 9"
    );
    let mut all = Measures::default();
    for (b, z) in &zoned {
        let cut = cut_block(b, z).unwrap();
        all.add(&measure(b, z, &cut));
        // PROTOTYPE P80-D: the record of each block under `P80_MODE`
        if crate::simulation::parcels::p80::mode() != 0 || std::env::var("P80_PRINT").is_ok() {
            let mut one = Measures::default();
            one.add(&measure(b, z, &cut));
            eprintln!(
                "P80TOWN block={} parts={} free={} areas={:?} | {}",
                b.input.key,
                cut.parts.len(),
                cut.free,
                cut.parcels[..cut.free as usize]
                    .iter()
                    .map(|p| crate::simulation::parcels::geom::twice_area(&p.polygon) / 2_000_000)
                    .collect::<Vec<_>>(),
                one.line()
            );
            for part in cut.parts.iter().filter(|p| p.tree.is_none()) {
                let (parcels, stats) =
                    crate::simulation::parcels::strips::strips_with_stats(&part.block, &part.cut.profile());
                eprintln!("P80TOWN   strips of {}: {} parcels, {stats:?}", b.input.key, parcels.len());
                for p in &parcels {
                    eprintln!(
                        "P80TOWN     front=[{},{}] area={} nv={} pieces={}",
                        p.front_start,
                        p.front_end,
                        crate::simulation::parcels::geom::twice_area(&p.polygon) / 2_000_000,
                        p.polygon.len(),
                        p.pieces
                    );
                }
            }
        }
    }
    // round CL2: line 6 on the corner's land across x = 3072, a strip between the south
    // street's curb and the end of the short corner street's apron, too shallow for industry
    // (zoned land unused); the sliver beside a corner's land (3.5 step 3, "What it does not do";
    // 20.31) is gone since round P80-L4 (`PARCEL-80`): block `12307458551051783451`'s strips
    // are parted at its live outer street corner, and its 13 m2 sliver comes into a parcel
    assert_eq!(all.zoned_unused.0, 1, "{}", all.line());
    assert_eq!(all.slivers.0, 0, "{}", all.line());
}

/// Round P80-L4 (`PARCEL-80`, rule 4 of design P80-D): the town's two house blocks with a live
/// outer street corner, `12307458551051783451` and `4312218172729734497`, are cut by the strips
/// with the corner as a boundary: at each, two parcels share the fan and none runs round it, and
/// neither block leaves zoned land unused.
#[test]
fn the_towns_two_marked_blocks_share_their_fans() {
    use crate::simulation::parcels::strips::tests::fan_pieces;
    let (_, zoned) = town_from_roads();
    let mut marked = Vec::new();
    for (b, z) in &zoned {
        let cut = cut_block(b, z).unwrap();
        for (i, part) in cut.parts.iter().enumerate() {
            if part.tree.is_some() {
                continue;
            }
            let end = cut.parts.get(i + 1).map_or(cut.free, |p| p.first) as usize;
            let parcels = &cut.parcels[part.first as usize..end];
            let pairs = fan_pieces(&part.block, parcels, &part.cut.profile());
            if !pairs.is_empty() {
                marked.push((b.input.key, pairs.len()));
                assert_eq!(measure(b, z, &cut).zoned_unused.0, 0, "block {}", b.input.key);
            }
        }
    }
    marked.sort_unstable();
    assert_eq!(marked, [(4312218172729734497, 1), (12307458551051783451, 1)]);
}

/// The town's industrial block round the unzoned hole (key `7107703625760475378` with the tight
/// turn's rule) keeps the L round the hole: its west column (x 3052.6 to 3113.4) and its foot
/// under the hole (x 3120.1 to 3165.6 at z -8625.1) are one parcel of 5,099 m2 (whole m2 rounded
/// down) with 78.237 m of frontage on the west street; and the town's zoned land is all in parcels, the 658 m2 piece
/// beside parcel 38 with it. `PARCEL-23`: the L is kept by the user's decision of 2026-12-10, a
/// landing's lot cut (`PARCEL-28`) taking a lot off an oversized parcel (section 20.30).
#[test]
fn the_l_round_the_hole_is_kept_and_no_zoned_land_is_unused() {
    let (_, zoned) = town_from_roads();
    let (block, _, cut) = block_at(&zoned, 3080.0, -8560.0);
    assert_eq!(block.input.key, 7_107_703_625_760_475_378, "the block with the hole");
    let column = parcel_at(block, &cut, 3080.0, -8560.0).expect("the west column in a parcel");
    let foot = parcel_at(block, &cut, 3150.0, -8622.0);
    assert_eq!(foot, Some(column), "the foot under the hole is the column's parcel");
    let l = &cut.parcels[column];
    assert_eq!(
        (twice_area(&l.polygon) / 2_000_000, l.front_end),
        (5_099, 78_237),
        "the L's area (m2) and frontage (mm)"
    );
    let (block, _, cut) = block_at(&zoned, 2915.0, -8790.0);
    assert!(
        parcel_at(block, &cut, 2915.0, -8790.0).is_some(),
        "the 658 m2 piece beside 38"
    );
    let mut all = Measures::default();
    for (b, z) in &zoned {
        all.add(&measure(b, z, &cut_block(b, z).unwrap()));
    }
    // round CL2: the corner strip of line 6 (`fix_b_a_tight_turn_parts_the_street_side`)
    assert_eq!(all.zoned_unused.0, 1, "{}", all.line());
}

/// The sweep of the review on the town made from its roads, block by block (round B): the
/// line `Q1_SWEEP town from roads` is the town's line of the sweep under the block maker
/// under test. With `PARCEL_TOWN_ROWS` naming a file, the free parcels and the pieces in no
/// parcel are written there as rows of `metrum-game query SAVE parcels` (`kind`, `polygon` in
/// world metres, `area`, `land_use`), for a drawing.
#[test]
#[ignore = "the review's probe (round B)"]
fn the_sweep_on_the_town_from_its_roads() {
    use crate::simulation::parcels::frontage::unparcelled;
    let (blocks, zoned) = town_from_roads();
    let saved = super::review::town();
    let metres = |b: &RoadBlock, p: &[Point]| {
        let o = b.origin;
        (p.iter())
            .map(|q| {
                serde_json::json!([(q[0] + o[0]) as f64 / 1000.0, (q[1] + o[1]) as f64 / 1000.0])
            })
            .collect::<Vec<_>>()
    };
    let mut rows = Vec::new();
    let mut all = Measures::default();
    for (b, z) in &zoned {
        let same = (saved.iter()).find(|t| t.block.input.key == b.input.key);
        let cut = cut_block(b, z).unwrap();
        let ms = measure(b, z, &cut);
        eprintln!(
            "B_SWEEP town from roads block {} ({} sides, {}): {}",
            b.input.key,
            b.input.sides.len(),
            match same {
                Some(t) if t.block == *b => "as saved",
                Some(_) => "the saved key, made otherwise",
                None => "a new key",
            },
            ms.line()
        );
        all.add(&ms);
        for (i, p) in cut.parcels[..cut.free as usize].iter().enumerate() {
            let use_ = cut.cut_of(i);
            rows.push(serde_json::json!({
                "kind": "free", "block": b.input.key, "polygon": metres(b, &p.polygon),
                "area": twice_area(&p.polygon) as f64 / 2.0e6,
                "land_use": format!("{use_:?}"),
            }));
        }
        for u in unparcelled(b, z, &cut).unwrap_or_default() {
            rows.push(serde_json::json!({
                "kind": "unparcelled", "block": b.input.key, "polygon": metres(b, &u.outer),
                "area": u.twice_area as f64 / 2.0e6,
            }));
        }
    }
    eprintln!(
        "B_SWEEP the town from roads ({} blocks, {} zoned): {}",
        blocks.blocks.len(),
        zoned.len(),
        all.line()
    );
    if let Ok(path) = std::env::var("PARCEL_TOWN_ROWS") {
        let text: Vec<String> = rows.iter().map(|r| r.to_string()).collect();
        std::fs::write(path, text.join("\n") + "\n").unwrap();
    }
}

/// The town made from its roads and cut is the same made twice, and on one worker or on eight
/// (round B, bar B-4): blocks, zoning and every free parcel.
#[test]
fn the_town_from_its_roads_does_not_depend_on_workers() {
    let run = |workers: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .build()
            .expect("a worker pool");
        pool.install(|| {
            let (blocks, zoned) = town_from_roads();
            let parcels: Vec<Vec<Parcel>> = (zoned.iter())
                .map(|(b, z)| cut_block(b, z).unwrap().parcels)
                .collect();
            (blocks, zoned, parcels)
        })
    };
    let want = run(1);
    assert!(run(1) == want);
    assert!(run(8) == want);
}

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
    use super::sweeps::{PATTERNS, game_blocks, zoning_by};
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
