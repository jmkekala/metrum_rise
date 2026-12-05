// SPDX-License-Identifier: GPL-3.0-or-later

//! Parcel split benchmark (`PARCEL-03`): the box split on the 299 test blocks of
//! `tests/data/parcels/blocks.txt`, one thread, for the three box-split profiles.
//!
//! Two measures. Criterion times one pass over all blocks per profile (divide by 299 for the
//! mean per block), and one pass that also records the split tree. Before that a plain timing
//! pass prints the median and the worst time per block, each block's time being the best of
//! five runs of twenty repetitions, as the research prototype measured its 47 to 89 us.
//!
//! Cost per block (`box_split.rs`): `O((A / Amax) (n^2 + f n log n) + k n N)` for a block of
//! area `A` and `N` outline vertices cut into `k` parcels of `n` vertices with `f` frontage
//! edges. The numbers are a record, not a frame budget: nothing in the game calls the split.

use criterion::{Criterion, black_box, criterion_group};
use metrum_rise::simulation::parcels::{
    Block, BlockInput, EdgeKind, NO_SIDE, Profile, StreetSide, box_split, box_split_tree,
};
use std::time::Instant;

const PROFILES: [(&str, Profile); 3] = [
    ("city", Profile::CITY),
    ("industry", Profile::INDUSTRY),
    ("shops", Profile::SHOPS),
];

// The test blocks: per line a name, a group, the block key in hexadecimal, a vertex count, then
// x, y, edge kind and street side label per vertex. The box split reads no street side, so the
// sides get keys of zero.
fn test_blocks() -> Vec<(String, Block)> {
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
            let mut labels: Vec<i32> = Vec::new();
            for _ in 0..count {
                let mut number =
                    || -> i64 { tokens.next().expect("a number").parse().expect("a number") };
                let (x, y, kind, label) = (number(), number(), number(), number());
                let kind = EdgeKind::from_code(kind as u8).expect("an edge kind");
                input.outline.push([x, y]);
                input.edge_kind.push(kind);
                let side = if kind != EdgeKind::Street {
                    NO_SIDE
                } else {
                    let label = label as i32;
                    match labels.iter().position(|&l| l == label) {
                        Some(i) => i as u32,
                        None => {
                            labels.push(label);
                            (labels.len() - 1) as u32
                        }
                    }
                };
                input.edge_side.push(side);
            }
            input.sides = vec![
                StreetSide {
                    start_key: 0,
                    end_key: 0,
                    dead_end: false,
                };
                labels.len()
            ];
            let block = Block::new(&input).expect("a valid test block");
            (name, block)
        })
        .collect()
}

// Median and worst time per block, in microseconds: each block's time is the best of five runs
// of twenty repetitions.
fn per_block_record(blocks: &[(String, Block)]) {
    const RUNS: usize = 5;
    const REPEATS: u32 = 20;
    println!(
        "box split, time per block on {} test blocks (one thread, best of {RUNS} x {REPEATS}):",
        blocks.len()
    );
    for (name, profile) in PROFILES {
        let mut times: Vec<(f64, &str, usize)> = Vec::with_capacity(blocks.len());
        let mut parcels = 0;
        for (block_name, block) in blocks {
            let mut best = f64::INFINITY;
            let mut count = 0;
            for _ in 0..RUNS {
                let start = Instant::now();
                for _ in 0..REPEATS {
                    count = black_box(box_split(black_box(block), &profile)).len();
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
}

fn box_split_benchmark(c: &mut Criterion) {
    let blocks = test_blocks();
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

criterion_group!(benches, box_split_benchmark);

fn main() {
    // the plain record is skipped when the harness only lists or smoke-tests the benchmarks
    if !std::env::args().any(|a| a == "--list" || a == "--test") {
        per_block_record(&test_blocks());
    }
    benches();
    Criterion::default().configure_from_args().final_summary();
}
