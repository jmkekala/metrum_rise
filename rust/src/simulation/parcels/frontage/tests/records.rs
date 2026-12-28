// SPDX-License-Identifier: GPL-3.0-or-later

//! A block zoned whole is today's block (bar F1-1), a sample in the default suite and every
//! block in release; and the cost of the cut with one, two and three cuts (bar F1-8), a record
//! run once in release.

use super::sweeps_fixtures::{PATTERNS, game_blocks, test_blocks, zoning_by};
use super::*;
use crate::simulation::parcels::blocks::split_road_block;
use crate::simulation::parcels::box_split::box_split;
use crate::simulation::parcels::fixtures::{TestProfile, expected};
use crate::simulation::parcels::hash::{block_hash, list_hash};
use crate::simulation::parcels::strips;
use crate::simulation::parcels::types::{Profile, SplitMethod};
use std::time::Instant;

// One block zoned whole with each cut's land use: the copy is the block's input byte for byte,
// and the cut's free parcels are today's: the strips' on the block, the reach rule's
// (`split_road_block`) under the box split. Returns the blocks whose cut differs, by cut.
fn whole_is_today(block: &RoadBlock) -> [u32; 5] {
    let normal = Block::new(&block.input).unwrap();
    let lengths = side_lengths(&normal);
    let mut differ = [0; 5];
    for (k, &u) in CUT_USES.iter().enumerate() {
        let profile = Cut::of(u).profile();
        let today = match profile.method {
            SplitMethod::Strips => strips(&normal, &profile),
            SplitMethod::BoxSplit => split_road_block(block, &profile),
        };
        // a block with no street side has nothing to zone: today's cut must give nothing too
        let Some(cut) = cut_block(block, &BlockZoning::whole(&lengths, u)) else {
            differ[k] += u32::from(!today.is_empty());
            continue;
        };
        assert_eq!(cut.cuts.len(), 1);
        assert_eq!(
            super::super::cut::input_of(&cut.cuts[0].copy),
            super::super::cut::input_of(&normal),
            "the copy of a block zoned whole is the block"
        );
        differ[k] += u32::from(cut.parcels[..cut.free as usize] != today[..]);
    }
    differ
}

// The test blocks zoned whole: for the houses on the block the prototype's strips were pinned
// on (its guessed dead ends), the cut's list hash is the pinned one; for the box profiles the
// copy is the block, so the box split of the copy gives the pinned list hashes.
fn test_blocks_pinned(step: usize) -> (u32, u64, [(u32, u64); 3]) {
    let blocks = crate::simulation::parcels::fixtures::test_blocks();
    let (mut houses, mut hashes) = (0u32, Vec::new());
    let mut boxes = [(0u32, Vec::new()), (0u32, Vec::new()), (0u32, Vec::new())];
    for tb in blocks.iter().step_by(step) {
        let guessed = tb
            .raw
            .to_block_with_guessed_dead_ends(tb.key, &Profile::HOUSES)
            .unwrap();
        let block = closed_at(&guessed, [0, 0]);
        let lengths = side_lengths(&guessed);
        // a block with no street side has nothing to zone: no cut, no parcels
        let cut = cut_block(
            &block,
            &BlockZoning::whole(&lengths, LandUse::ResidentialLow),
        );
        let free = cut
            .as_ref()
            .map_or(&[][..], |c| &c.parcels[..c.free as usize]);
        houses += free.len() as u32;
        hashes.push(block_hash(free));
        let plain = tb.block().unwrap();
        for (k, tp) in [TestProfile::City, TestProfile::Industry, TestProfile::Shops]
            .into_iter()
            .enumerate()
        {
            let u = [CUT_USES[1], CUT_USES[3], CUT_USES[2]][k];
            let lengths = side_lengths(&plain);
            let cut = cut_block(&closed_at(&plain, [0, 0]), &BlockZoning::whole(&lengths, u));
            let parcels = cut.map_or(Vec::new(), |c| box_split(&c.cuts[0].copy, &tp.profile()));
            boxes[k].0 += parcels.len() as u32;
            boxes[k].1.push(block_hash(&parcels));
        }
    }
    (
        houses,
        list_hash(hashes),
        boxes.map(|(count, hashes)| (count, list_hash(hashes))),
    )
}

// Bar F1-1, a sample: every 25th test block and the layouts' four streets.
#[test]
fn a_block_zoned_whole_is_todays_block() {
    for block in test_blocks().iter().step_by(25) {
        assert_eq!(whole_is_today(block), [0; 5]);
    }
    let exp = expected();
    let names = crate::simulation::parcels::fixtures::test_blocks();
    // the sample's own pinned hashes, from the prototype's per-block rows
    let rows: Vec<_> = exp.blocks.iter().step_by(25).map(|(_, row)| *row).collect();
    assert_eq!(rows.len(), names.iter().step_by(25).count());
    let (houses, hash, boxes) = test_blocks_pinned(25);
    let pinned = |tp: TestProfile| {
        (
            rows.iter().map(|r| r[tp as usize].parcels).sum::<u32>(),
            list_hash(rows.iter().map(|r| r[tp as usize].hash)),
        )
    };
    assert_eq!((houses, hash), pinned(TestProfile::Houses));
    assert_eq!(
        boxes,
        [
            pinned(TestProfile::City),
            pinned(TestProfile::Industry),
            pinned(TestProfile::Shops)
        ]
    );
}

// Bar F1-1, whole: every test block against the four pinned list hashes, and every block of
// the layouts (the town with bends among them), of the benchmark city and of Kuopio when their
// variables are set, hash for hash against today's cut.
#[test]
#[ignore = "every block zoned whole; run once in release"]
fn every_block_zoned_whole_is_todays_block() {
    let (houses, hash, boxes) = test_blocks_pinned(1);
    let lists: Vec<(u32, u64)> = expected()
        .lists
        .iter()
        .map(|l| (l.parcels, l.hash))
        .collect();
    assert_eq!(
        [(houses, hash), boxes[0], boxes[1], boxes[2]],
        [lists[0], lists[1], lists[2], lists[3]]
    );
    let mut sets: Vec<(String, Vec<RoadBlock>)> =
        vec![("the 299 test blocks".to_string(), test_blocks())];
    sets.extend(game_blocks().into_iter().map(|(n, b)| (n, b.blocks)));
    for (name, blocks) in &sets {
        let differ = blocks.iter().map(whole_is_today).fold([0; 5], |a, d| {
            std::array::from_fn(|k| a[k] + d[k])
        });
        eprintln!(
            "F1_WHOLE {name}: {} blocks, cuts differing from today's {differ:?}",
            blocks.len()
        );
        assert_eq!(differ, [0; 5], "{name}");
    }
}

// The least time of three runs of `f`, in microseconds.
fn best_us(mut f: impl FnMut()) -> f64 {
    (0..3)
        .map(|_| {
            let started = Instant::now();
            f();
            started.elapsed().as_secs_f64() * 1e6
        })
        .fold(f64::MAX, f64::min)
}

fn median_and_worst(mut v: Vec<f64>) -> (f64, f64) {
    v.sort_by(f64::total_cmp);
    (v[v.len() / 2], v[v.len() - 1])
}

// Bar F1-8: the cut of a block with one, two and three cuts, one thread, beside today's cut of
// one profile (the strips for houses, the reach rule and the box split for shops). Every side
// zoned: one cut, shops; two, houses and shops on alternate sides; three, houses, city and shops
// side by side.
#[test]
#[ignore = "a timed record; run once in release, pinned, under the timing lock"]
fn the_cost_of_one_two_and_three_cuts() {
    let one: Pattern = |_, l| vec![(0, l, 2)];
    let cases: [(&str, Pattern); 3] = [
        ("one cut (shops)", one),
        ("two cuts (houses, shops)", PATTERNS[3].1),
        ("three cuts (houses, city, shops)", PATTERNS[5].1),
    ];
    let mut sets: Vec<(String, Vec<RoadBlock>)> =
        vec![("the 299 test blocks".to_string(), test_blocks())];
    sets.extend(game_blocks().into_iter().map(|(n, b)| (n, b.blocks)));
    for (name, blocks) in &sets {
        let mut line = format!("F1_COST {name} ({} blocks):", blocks.len());
        for (label, profile) in [
            ("today houses", Profile::HOUSES),
            ("today shops", Profile::SHOPS),
        ] {
            let times: Vec<f64> = (blocks.iter())
                .map(|b| {
                    best_us(|| {
                        let normal = Block::new(&b.input).unwrap();
                        std::hint::black_box(match profile.method {
                            SplitMethod::Strips => strips(&normal, &profile),
                            SplitMethod::BoxSplit => split_road_block(b, &profile),
                        });
                    })
                })
                .collect();
            let (m, w) = median_and_worst(times);
            line += &format!(" {label} median {m:.0} us worst {w:.0} us;");
        }
        for (label, pattern) in cases {
            let times: Vec<f64> = (blocks.iter())
                .map(|b| {
                    let z = zoning_by(b, pattern);
                    best_us(|| {
                        std::hint::black_box(cut_block(b, &z));
                    })
                })
                .collect();
            let (m, w) = median_and_worst(times);
            line += &format!(" {label} median {m:.0} us worst {w:.0} us;");
        }
        eprintln!("{line}");
    }
}

use super::sweeps_fixtures::Pattern;
