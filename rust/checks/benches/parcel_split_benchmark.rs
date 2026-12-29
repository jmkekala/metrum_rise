// SPDX-License-Identifier: GPL-3.0-or-later

//! Parcel split benchmark (`PARCEL-03`, `PARCEL-04`): the box split and the strips on the 299
//! test blocks of `sim/tests/data/parcels/blocks.txt`, one thread: the three box-split profiles and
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
//! frontage edges. Strips (`strips.rs`): the skeleton, `O(N^2)` and `O(N^2 log N)` at worst,
//! then `O(k (H + n N + n^2))` for `k` pieces and a mesh of `H` half-edges. Joined plots (`joined/sites.rs`, `joined/tree.rs`): the strips' sites are
//! `O(k (v s + f v log v + v^2))` for `k` parcels of `v` vertices near `s` street edges; the
//! pieces of a tree are one building-rectangle test per tree node, `O(t (n s + f n log n))`
//! for `t` nodes, and the output's exact tests on the nodes above leaf height in which the
//! rectangle fits. The numbers are a record, not a frame budget: nothing in the game calls
//! the split.
//!
//! The kernel's cost (`docs/parcels.md` section 13.5) added the same cuts with a third of each block's parcels built
//! (the parcels whose `mix(block key ^ mix(number))` is a multiple of three, taken from the
//! block's own free cut), and two modes for the tools that look inside a cut. Both leave
//! Criterion out:
//!
//! - `--per-block` prints one line per block and row (outline vertices, built parcels, parcels,
//!   best time), for the growth of time with a block's size;
//! - `--passes ROW N [BLOCK]` loads the blocks, runs `N` passes of one row over all of them
//!   (or over the one named block) and exits. Under `heaptrack --record-only` two runs with
//!   different `N` give the allocations of one pass by their difference, the loading apart;
//!   under `perf record` a large `N` shows the routines of the cut. Rows: `houses`, `city`,
//!   `industry`, `shops`, each also with `_built`; `strip_sites`; `free_pieces_city`,
//!   `free_pieces_industry`, `free_pieces_shops`; `pick`.

use criterion::{Criterion, black_box, criterion_group};
use metrum_rise::simulation::parcels::hash::point_key;
use metrum_rise::simulation::parcels::joined::{
    PlotRequest, TreeScratch, free_pieces, pick_node, strip_sites,
};
use metrum_rise::simulation::parcels::strips::dead_ends::guess_dead_ends;
use metrum_rise::simulation::parcels::{
    Block, BlockInput, BuiltParcel, EdgeKind, NO_SIDE, Parcel, Point, Profile, StreetSide,
    box_split, box_split_tree, mix, strips,
};
use std::time::Instant;

// One cut of a block: the box split or the strips.
type Cut = fn(&Block, &Profile) -> Vec<Parcel>;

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
fn test_inputs(for_strips: bool) -> Vec<(String, BlockInput)> {
    let text = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../sim/tests/data/parcels/blocks.txt"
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
                corners: Vec::new(),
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
                            rim: None,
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
            (name, input)
        })
        .collect()
}

fn blocks_of(inputs: &[(String, BlockInput)]) -> Vec<(String, Block)> {
    inputs
        .iter()
        .map(|(name, input)| {
            let block = Block::new(input).expect("a valid test block");
            (name.clone(), block)
        })
        .collect()
}

fn test_blocks(for_strips: bool) -> Vec<(String, Block)> {
    blocks_of(&test_inputs(for_strips))
}

// The same blocks with a third of their parcels built: each block is cut free by `cut`, and
// the parcels whose `mix(block key ^ mix(number in output order))` is a multiple of three go
// into the block as built parcels. No edit is made, so every built parcel is a parcel of the
// block's own cut.
fn blocks_with_a_third_built(
    inputs: &[(String, BlockInput)],
    profile: &Profile,
    cut: Cut,
) -> Vec<(String, Block)> {
    inputs
        .iter()
        .map(|(name, input)| {
            let free = cut(&Block::new(input).expect("a valid test block"), profile);
            let mut with_built = input.clone();
            with_built.built = free
                .into_iter()
                .enumerate()
                .filter(|(i, _)| mix(input.key ^ mix(*i as u64)).is_multiple_of(3))
                .map(|(_, p)| BuiltParcel { polygon: p.polygon })
                .collect();
            let block = Block::new(&with_built).expect("a valid test block");
            (name.clone(), block)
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
    cut: Cut,
    every_block: bool,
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
        if every_block {
            println!(
                "    block {name} | {block_name} | {} vertices | {} built | {count} parcels | {best:.1} us",
                block.outline().len(),
                block.built().len()
            );
        }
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

// The plain record: every profile on the free blocks, then with a third of the parcels built.
fn per_block_record(every_block: bool) {
    let (inputs, strips_inputs) = (test_inputs(false), test_inputs(true));
    let (blocks, strips_blocks) = (blocks_of(&inputs), blocks_of(&strips_inputs));
    println!(
        "time per block on {} test blocks (one thread, best of 5 x 20):",
        blocks.len()
    );
    for (name, profile) in PROFILES {
        per_block_line(name, &blocks, &profile, box_split, every_block);
    }
    let houses = Profile::HOUSES;
    per_block_line(
        "houses (strips)",
        &strips_blocks,
        &houses,
        strips,
        every_block,
    );
    println!("the same with a third of each block's parcels built:");
    for (name, profile) in PROFILES {
        let built = blocks_with_a_third_built(&inputs, &profile, box_split);
        per_block_line(
            &format!("{name}, built"),
            &built,
            &profile,
            box_split,
            every_block,
        );
    }
    let built = blocks_with_a_third_built(&strips_inputs, &houses, strips);
    per_block_line(
        "houses (strips), built",
        &built,
        &houses,
        strips,
        every_block,
    );
}

// `--passes ROW N [BLOCK]`: `passes` passes of one row over the test blocks (over the one named
// block when `only` is set), with nothing timed and nothing else run. `None` for a row that
// does not exist.
fn run_passes(row: &str, passes: usize, only: Option<&str>) -> Option<usize> {
    let kept = |blocks: Vec<(String, Block)>| -> Vec<(String, Block)> {
        blocks
            .into_iter()
            .filter(|(name, _)| only.is_none_or(|o| o == name))
            .collect()
    };
    let mut done = 0;
    if let Some(name) = row
        .strip_prefix("free_pieces_")
        .or((row == "pick").then_some("industry"))
    {
        let profile = PROFILES.iter().find(|p| p.0 == name)?.1;
        let blocks = kept(test_blocks(false));
        let trees: Vec<_> = blocks
            .iter()
            .map(|(_, block)| box_split_tree(block, &profile))
            .collect();
        let mut scratch = TreeScratch::default();
        let mut pieces = Vec::new();
        let request = PlotRequest::for_rect(50_000, 40_000, 1);
        for _ in 0..passes {
            for ((_, block), split) in blocks.iter().zip(&trees) {
                if row == "pick" {
                    let picked = pick_node(block, split, &request, &mut scratch, &mut pieces);
                    done += picked.is_some() as usize;
                } else {
                    free_pieces(block, split, 30_000, 40_000, &mut scratch, &mut pieces);
                    done += pieces.len();
                }
            }
        }
        return Some(done);
    }
    if row == "strip_sites" {
        let houses = Profile::HOUSES;
        let cut: Vec<(Block, Vec<Parcel>)> = kept(test_blocks(true))
            .into_iter()
            .map(|(_, block)| {
                let parcels = strips(&block, &houses);
                (block, parcels)
            })
            .collect();
        for _ in 0..passes {
            for (block, parcels) in &cut {
                done += strip_sites(black_box(block), &houses, parcels, 40_000, 24_000)
                    .groups
                    .len();
            }
        }
        return Some(done);
    }
    let (name, built) = match row.strip_suffix("_built") {
        Some(name) => (name, true),
        None => (row, false),
    };
    let (profile, cut): (Profile, Cut) = if name == "houses" {
        (Profile::HOUSES, strips)
    } else {
        (PROFILES.iter().find(|p| p.0 == name)?.1, box_split)
    };
    let inputs = test_inputs(name == "houses");
    let blocks = kept(if built {
        blocks_with_a_third_built(&inputs, &profile, cut)
    } else {
        blocks_of(&inputs)
    });
    for _ in 0..passes {
        for (_, block) in &blocks {
            done += black_box(cut(black_box(block), &profile)).len();
        }
    }
    Some(done)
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
    let args: Vec<String> = std::env::args().collect();
    if let Some(at) = args.iter().position(|a| a == "--passes") {
        let row = args.get(at + 1).expect("--passes ROW N [BLOCK]");
        let passes: usize = args
            .get(at + 2)
            .and_then(|n| n.parse().ok())
            .expect("--passes ROW N [BLOCK]");
        let only = args.get(at + 3).map(String::as_str);
        match run_passes(row, passes, only) {
            Some(done) => println!("{row}: {passes} passes, {done} parcels or pieces"),
            None => println!("no row {row}"),
        }
        return;
    }
    if args.iter().any(|a| a == "--per-block") {
        per_block_record(true);
        return;
    }
    // the plain record is skipped when the harness only lists or smoke-tests the benchmarks
    if !args.iter().any(|a| a == "--list" || a == "--test") {
        per_block_record(false);
    }
    benches();
    Criterion::default().configure_from_args().final_summary();
}
