// SPDX-License-Identifier: GPL-3.0-or-later

//! `simulation::parcels::frontage::tests::records` in a whole city.

use crate::nodes::sim::city_tests::parcels::frontage_sweeps_fixtures::game_blocks;
use crate::simulation::parcels::strips;
use crate::simulation::parcels::blocks::{RoadBlock, split_road_block};
use crate::simulation::parcels::fixtures::expected;
use crate::simulation::parcels::frontage::cut::cut_block;
use crate::simulation::parcels::frontage::tests::records_fixtures::{
    best_us, median_and_worst, test_blocks_pinned, whole_is_today,
};
use crate::simulation::parcels::frontage::tests::sweeps_fixtures::{
    PATTERNS, Pattern, test_blocks, zoning_by,
};
use crate::simulation::parcels::types::{Block, Profile, SplitMethod};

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
