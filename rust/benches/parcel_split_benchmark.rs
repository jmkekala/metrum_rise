// SPDX-License-Identifier: GPL-3.0-or-later

//! Parcel split benchmark (`PARCEL-03`, `PARCEL-04`): the box split and the strips on the 299
//! test blocks of `tests/data/parcels/blocks.txt`, one thread: the three box-split profiles and
//! the houses.
//!
//! `PARCEL-05` added the joined plots on the same blocks, each block's cut made before the
//! clock starts: the strips' sites for a row house of 40 x 24 m, the pieces of the box
//! split's tree a 30 x 40 m building may take, and one pick per block for a 50 x 40 m factory.
//!
//! Two measures. Criterion times one pass over all blocks per profile (divide by 299 for the
//! mean per block), and for the box split one pass that also records the split tree. Before
//! that a plain timing pass prints the median and the worst time per block, each block's time
//! being the best of five runs of twenty repetitions, as the research prototype measured its
//! 47 to 89 us (box split) and 128 us (strips).
//!
//! Cost per block. Box split (`box_split.rs`): `O((A / Amax) (n^2 + f n log n) + k n N)` for
//! a block of area `A` and `N` outline vertices cut into `k` parcels of `n` vertices with `f`
//! frontage edges. Strips (`strips.rs`): the skeleton, `O(N log N)` on real blocks and
//! `O(N^2 log N)` at worst, then `O(k (H + n N + n^2))` for `k` pieces and a mesh of `H`
//! half-edges. Joined plots (`joined/sites.rs`, `joined/tree.rs`): the strips' sites are
//! `O(k (v s + f v log v + v^2))` for `k` parcels of `v` vertices near `s` street edges; the
//! pieces of a tree are one building-rectangle test per tree node, `O(t (n s + f n log n))`
//! for `t` nodes, and the output's exact tests on the nodes above leaf height in which the
//! rectangle fits. The numbers are a record, not a frame budget: nothing in the game calls
//! the split.

use criterion::{Criterion, black_box, criterion_group};
use metrum_rise::simulation::parcels::hash::point_key;
use metrum_rise::simulation::parcels::joined::{
    PlotRequest, TreeScratch, free_pieces, pick_node, strip_sites,
};
use metrum_rise::simulation::parcels::strips::dead_ends::guess_dead_ends;
use metrum_rise::simulation::parcels::{
    Block, BlockInput, EdgeKind, NO_SIDE, Parcel, Point, Profile, StreetSide, box_split,
    box_split_tree, strips,
};
use std::time::Instant;

const PROFILES: [(&str, Profile); 3] = [
    ("city", Profile::CITY),
    ("industry", Profile::INDUSTRY),
    ("shops", Profile::SHOPS),
];

// The test blocks: per line a name, a group, the block key in hexadecimal, a vertex count, then
// x, y, edge kind and street side label per vertex.
//
// For the box split (`for_strips` unset) the sides get keys of zero: it reads no street side.
// For the strips the blocks are prepared as the research prototype cut them: its dead ends
// guessed from the outline's shape, and each side's keys made from the coordinates of its two
// ends (a closed side: of the outline's smallest vertex).
fn test_blocks(for_strips: bool) -> Vec<(String, Block)> {
    let text = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/parcels/blocks.txt"
    ));
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|line| {
            let mut tokens = line.split_whitespace();
            let name = tokens.next().expect("a name").to_string();
            tokens.next().expect("a group");
            let key = u64::from_str_radix(tokens.next().expect("a key"), 16).expect("a key");
            let count: usize = tokens.next().expect("a count").parse().expect("a count");
            let mut input = BlockInput {
                key,
                ..BlockInput::default()
            };
            let mut edge_label: Vec<i32> = Vec::with_capacity(count);
            for _ in 0..count {
                let mut number =
                    || -> i64 { tokens.next().expect("a number").parse().expect("a number") };
                let (x, y, kind, label) = (number(), number(), number(), number());
                input.outline.push([x, y]);
                input
                    .edge_kind
                    .push(EdgeKind::from_code(kind as u8).expect("an edge kind"));
                edge_label.push(label as i32);
            }
            let dead = if for_strips {
                guess_dead_ends(
                    &input.outline,
                    &mut input.edge_kind,
                    &mut edge_label,
                    Profile::HOUSES.rect_width * 3 / 2,
                )
            } else {
                vec![false; count]
            };
            let mut labels: Vec<i32> = Vec::new();
            for e in 0..count {
                if input.edge_kind[e] != EdgeKind::Street {
                    input.edge_side.push(NO_SIDE);
                    continue;
                }
                let side = match labels.iter().position(|&l| l == edge_label[e]) {
                    Some(i) => i,
                    None => {
                        labels.push(edge_label[e]);
                        input.sides.push(StreetSide {
                            start_key: 0,
                            end_key: 0,
                            dead_end: false,
                        });
                        labels.len() - 1
                    }
                };
                input.edge_side.push(side as u32);
                input.sides[side].dead_end |= dead[e];
            }
            if for_strips {
                side_keys_from_coordinates(&mut input);
            }
            let block = Block::new(&input).expect("a valid test block");
            (name, block)
        })
        .collect()
}

// Gives every side the keys the research prototype made for survey blocks: the point key of
// the side's first vertex and of the vertex after its last edge, in the direction the outline
// is written (a closed side: the outline's smallest vertex, twice).
fn side_keys_from_coordinates(input: &mut BlockInput) {
    let n = input.outline.len();
    let smallest = input.outline.iter().min().copied().unwrap_or([0, 0]);
    for s in 0..input.sides.len() {
        let on = |e: usize| input.edge_side[e] == s as u32;
        let (first, last): (Point, Point) = match (0..n).find(|&e| on(e) && !on((e + n - 1) % n)) {
            Some(start) => {
                let mut end = start;
                while on((end + 1) % n) {
                    end = (end + 1) % n;
                }
                (input.outline[start], input.outline[(end + 1) % n])
            }
            None => (smallest, smallest),
        };
        input.sides[s].start_key = point_key(first);
        input.sides[s].end_key = point_key(last);
    }
}

// Median and worst time per block, in microseconds, of one profile's cut: each block's time is
// the best of five runs of twenty repetitions.
fn per_block_line(
    name: &str,
    blocks: &[(String, Block)],
    profile: &Profile,
    cut: fn(&Block, &Profile) -> Vec<Parcel>,
) {
    const RUNS: usize = 5;
    const REPEATS: u32 = 20;
    let mut times: Vec<(f64, &str, usize)> = Vec::with_capacity(blocks.len());
    let mut parcels = 0;
    for (block_name, block) in blocks {
        let mut best = f64::INFINITY;
        let mut count = 0;
        for _ in 0..RUNS {
            let start = Instant::now();
            for _ in 0..REPEATS {
                count = black_box(cut(black_box(block), profile)).len();
            }
            best = best.min(start.elapsed().as_secs_f64() * 1e6 / REPEATS as f64);
        }
        parcels += count;
        times.push((best, block_name, count));
    }
    times.sort_by(|a, b| a.0.total_cmp(&b.0));
    let median = times[times.len() / 2].0;
    let p95 = times[times.len() * 95 / 100].0;
    let (worst, worst_name, worst_parcels) = times[times.len() - 1];
    let total: f64 = times.iter().map(|t| t.0).sum();
    println!(
        "  {name}: median {median:.1} us, 95th {p95:.1} us, worst {worst:.1} us ({worst_name}, {worst_parcels} parcels), \
         mean {:.1} us, {parcels} parcels, {:.1} us per parcel",
        total / times.len() as f64,
        total / parcels as f64
    );
}

fn per_block_record(blocks: &[(String, Block)], strips_blocks: &[(String, Block)]) {
    println!(
        "time per block on {} test blocks (one thread, best of 5 x 20):",
        blocks.len()
    );
    for (name, profile) in PROFILES {
        per_block_line(name, blocks, &profile, box_split);
    }
    per_block_line("houses (strips)", strips_blocks, &Profile::HOUSES, strips);
}

fn box_split_benchmark(c: &mut Criterion) {
    let blocks = test_blocks(false);
    let mut group = c.benchmark_group("parcel_box_split");
    for (name, profile) in PROFILES {
        group.bench_function(format!("all_blocks/{name}"), |bencher| {
            bencher.iter(|| {
                blocks
                    .iter()
                    .map(|(_, block)| box_split(black_box(block), &profile).len())
                    .sum::<usize>()
            })
        });
    }
    group.bench_function("all_blocks_with_tree/industry", |bencher| {
        bencher.iter(|| {
            blocks
                .iter()
                .map(|(_, block)| {
                    box_split_tree(black_box(block), &Profile::INDUSTRY)
                        .tree
                        .len()
                })
                .sum::<usize>()
        })
    });
    group.finish();
}

fn strips_benchmark(c: &mut Criterion) {
    let blocks = test_blocks(true);
    let mut group = c.benchmark_group("parcel_strips");
    group.bench_function("all_blocks/houses", |bencher| {
        bencher.iter(|| {
            blocks
                .iter()
                .map(|(_, block)| strips(black_box(block), &Profile::HOUSES).len())
                .sum::<usize>()
        })
    });
    group.finish();
}

// Joined plots (`docs/parcels.md` section 10): what it costs to find them on a block that is
// already cut.
fn joined_benchmark(c: &mut Criterion) {
    let mut group = c.benchmark_group("parcel_joined");
    // the strips' groups for a row house of 40 x 24 m
    let cut: Vec<(Block, Vec<Parcel>)> = test_blocks(true)
        .into_iter()
        .map(|(_, block)| {
            let parcels = strips(&block, &Profile::HOUSES);
            (block, parcels)
        })
        .collect();
    group.bench_function("strip_sites_all_blocks/houses_40x24", |bencher| {
        bencher.iter(|| {
            cut.iter()
                .map(|(block, parcels)| {
                    strip_sites(black_box(block), &Profile::HOUSES, parcels, 40_000, 24_000)
                        .groups
                        .len()
                })
                .sum::<usize>()
        })
    });
    // the pieces of the box split's tree a building of 30 x 40 m may take
    let blocks = test_blocks(false);
    let mut scratch = TreeScratch::default();
    let mut pieces = Vec::new();
    for (name, profile) in PROFILES {
        let trees: Vec<_> = blocks
            .iter()
            .map(|(_, block)| box_split_tree(block, &profile))
            .collect();
        group.bench_function(format!("free_pieces_all_blocks/{name}_30x40"), |bencher| {
            bencher.iter(|| {
                let mut found = 0;
                for ((_, block), split) in blocks.iter().zip(&trees) {
                    free_pieces(
                        black_box(block),
                        split,
                        30_000,
                        40_000,
                        &mut scratch,
                        &mut pieces,
                    );
                    found += pieces.len();
                }
                found
            })
        });
        if name != "industry" {
            continue;
        }
        // one pick per block: a factory of 50 x 40 m
        let request = PlotRequest::for_rect(50_000, 40_000, 1);
        group.bench_function("pick_all_blocks/industry_50x40", |bencher| {
            bencher.iter(|| {
                blocks
                    .iter()
                    .zip(&trees)
                    .filter(|((_, block), split)| {
                        pick_node(black_box(block), split, &request, &mut scratch, &mut pieces)
                            .is_some()
                    })
                    .count()
            })
        });
    }
    group.finish();
}

criterion_group!(
    benches,
    box_split_benchmark,
    strips_benchmark,
    joined_benchmark
);

fn main() {
    // the plain record is skipped when the harness only lists or smoke-tests the benchmarks
    if !std::env::args().any(|a| a == "--list" || a == "--test") {
        per_block_record(&test_blocks(false), &test_blocks(true));
    }
    benches();
    Criterion::default().configure_from_args().final_summary();
}
