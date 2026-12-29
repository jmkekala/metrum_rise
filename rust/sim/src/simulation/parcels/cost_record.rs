// SPDX-License-Identifier: GPL-3.0-or-later

//! The kernel's cost on large generated blocks (`docs/parcels.md` section 13.5): a record made
//! by hand in a release build, on one thread. Nothing here judges a result; the sweeps do that.
//!
//! The sample: the generated cases of one seed whose outline has at least
//! [`LEAST_VERTICES`] vertices (ring sectors and wavy streets sampled every 0.5 to 4 m, and
//! the large convex, star and rectangular blocks with inserted vertices). Each case is cut as
//! the sweeps cut it: free, and again with a third of its parcels built and the generator's
//! edit applied. A row is one profile on the free cuts or on the built ones.
//!
//! Three uses, by environment variable:
//!
//! - none: the time of every row, each block's time the best of three cuts;
//! - `PARCEL_COST_BLOCKS=1`: one line per block as well (vertices, built parcels, parcels,
//!   time), for the growth of time with a block's size;
//! - `PARCEL_COST_ROW=<row>` and `PARCEL_COST_PASSES=<n>`: `n` passes of one row with nothing
//!   timed, for `heaptrack --record-only` (two runs with different `n` give the allocations of
//!   one pass by their difference, the making of the blocks apart) and for `perf record`.

use crate::simulation::parcels::box_split::fixtures::generated_case;
use super::fixtures::{RawBlock, TestProfile, generated_key};
use super::split_block;
use super::types::{Block, BuiltParcel, Profile, SplitMethod};
use std::hint::black_box;
use std::time::Instant;

/// The generator's seed of the sample: the one the comparisons with the prototype used.
const SEED: u64 = 71;
/// Cases looked at.
const CASES: u64 = 3_000;
/// Fewest outline vertices of a sampled block.
const LEAST_VERTICES: usize = 150;

// A generated block in normal form for `profile` (the strips' blocks with the prototype's
// guessed dead ends, as the sweeps prepare them), with built parcels put in.
fn block_for(raw: &RawBlock, profile: &Profile, built: &[BuiltParcel]) -> Block {
    let mut block = match profile.method {
        SplitMethod::Strips => raw.to_block_with_guessed_dead_ends(generated_key(), profile),
        SplitMethod::BoxSplit => raw.to_block(generated_key()),
    }
    .expect("a valid block");
    block.built = built.to_vec();
    block
}

// The sample for one profile: the large blocks of the free cuts, and of the cuts with built
// parcels (a case whose edit changed nothing and that has nothing built has no second cut).
fn sample(profile: &Profile) -> (Vec<Block>, Vec<Block>) {
    let (mut free, mut with_built) = (Vec::new(), Vec::new());
    for case in 0..CASES {
        generated_case(SEED, case, |raw, built, letter| {
            let block = block_for(raw, profile, built);
            let parcels = split_block(&block, profile);
            if raw.outline.len() >= LEAST_VERTICES {
                if letter == 'a' {
                    free.push(block);
                } else if !built.is_empty() {
                    with_built.push(block);
                }
            }
            parcels
        });
    }
    (free, with_built)
}

// One row's times: per block the best of three cuts, in microseconds.
fn time_row(name: &str, blocks: &[Block], profile: &Profile, every_block: bool) {
    let mut times: Vec<f64> = Vec::with_capacity(blocks.len());
    let (mut parcels, mut vertices, mut built) = (0, 0, 0);
    for block in blocks {
        let mut best = f64::INFINITY;
        let mut count = 0;
        for _ in 0..3 {
            let start = Instant::now();
            count = black_box(split_block(black_box(block), profile)).len();
            best = best.min(start.elapsed().as_secs_f64() * 1e6);
        }
        parcels += count;
        vertices += block.outline().len();
        built += block.built().len();
        times.push(best);
        if every_block {
            eprintln!(
                "    block {name} | {} vertices | {} built | {count} parcels | {best:.1} us",
                block.outline().len(),
                block.built().len()
            );
        }
    }
    if times.is_empty() {
        eprintln!("  {name}: no block");
        return;
    }
    let total: f64 = times.iter().sum();
    times.sort_by(|a, b| a.total_cmp(b));
    eprintln!(
        "  {name}: {} blocks, {vertices} vertices, {built} built parcels, {parcels} parcels: \
         median {:.0} us, 95th {:.0} us, worst {:.0} us, mean {:.0} us, {:.1} us per parcel",
        times.len(),
        times[times.len() / 2],
        times[times.len() * 95 / 100],
        times[times.len() - 1],
        total / times.len() as f64,
        total / parcels.max(1) as f64
    );
}

/// The record of `docs/parcels.md` section 13.5 on large generated blocks. Run alone, in a
/// release build:
/// `cargo test --release --lib simulation::parcels::cost_record -- --ignored --nocapture`.
#[test]
#[ignore = "a record of times, run by hand in a release build"]
fn cost_on_large_generated_blocks() {
    let only = std::env::var("PARCEL_COST_ROW").ok();
    let passes: Option<usize> = std::env::var("PARCEL_COST_PASSES")
        .ok()
        .map(|n| n.parse().expect("a number of passes"));
    let every_block = std::env::var("PARCEL_COST_BLOCKS").is_ok();
    eprintln!(
        "generated blocks of seed {SEED}, cases 0 to {}, with {LEAST_VERTICES} vertices or more:",
        CASES - 1
    );
    for tp in TestProfile::ALL {
        let profile = tp.profile();
        let rows = [tp.name().to_string(), format!("{}_built", tp.name())];
        if only.as_ref().is_some_and(|o| !rows.contains(o)) {
            continue;
        }
        let (free, with_built) = sample(&profile);
        for (name, blocks) in rows.iter().zip([&free, &with_built]) {
            if only.as_ref().is_some_and(|o| o != name) {
                continue;
            }
            match passes {
                Some(passes) => {
                    let mut done = 0;
                    for _ in 0..passes {
                        for block in blocks {
                            done += black_box(split_block(black_box(block), &profile)).len();
                        }
                    }
                    eprintln!("  {name}: {passes} passes, {done} parcels");
                }
                None => time_row(name, blocks, &profile, every_block),
            }
        }
    }
}
