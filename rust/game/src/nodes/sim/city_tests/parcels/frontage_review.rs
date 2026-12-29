// SPDX-License-Identifier: GPL-3.0-or-later

//! `simulation::parcels::frontage::tests::review` in a whole city.

use crate::simulation::parcels::book::free_parcel_key;
use crate::simulation::parcels::frontage::cut::cut_block;
use crate::simulation::parcels::frontage::tests::review_fixtures::{
    Causes, Measures, causes, leaf_of, m, measure, town,
};

/// Round S3's measure by cause: each box-split parcel of the town that lies behind its reach
/// (the sweep's *behind*) with its drawing's number and the rule that put it there, and the
/// counts by cause on the town, the town with bends and the benchmark city (when
/// `PARCEL_CITY_ROADS` names its roads) under city, shops and industry cut whole.
#[test]
#[ignore = "the review's probe (round S3); PARCEL_CITY_ROADS names the benchmark city's roads"]
fn the_causes_of_behind() {
    use crate::nodes::sim::city_tests::parcels::frontage_sweeps_fixtures::game_blocks;
    use crate::simulation::parcels::frontage::tests::sweeps_fixtures::zoning_by;
    use rayon::prelude::*;
    let mut first = 0;
    let mut all = Causes::default();
    for t in town() {
        let cut = cut_block(&t.block, &t.zoning).unwrap();
        let c = causes(&t.block, &cut, |i, why, share, m2| {
            let key = free_parcel_key(t.block.input.key, &cut.parcels[i].polygon);
            let number = (t.keys.iter().position(|&k| k == key))
                .map_or("new".to_string(), |x| (first + x).to_string());
            // the leaf's depth in its tree: 0 for a root (the block, a region or a piece of a
            // hole cut), which no test of a cut's pieces judged
            let (part, key) = leaf_of(&cut, i);
            let tree = &part.tree.as_ref().unwrap().tree;
            let mut at = tree.iter().position(|x| x.key == key).unwrap();
            let mut depth = 0;
            while let Some(p) = tree[at].parent {
                depth += 1;
                at = p as usize;
            }
            eprintln!(
                "S3_CAUSE town block {} parcel {number} ({m2} m2, at {}, depth {depth}): {why}, {share} % behind",
                t.block.input.key,
                m(&t.block, cut.parcels[i].polygon[0])
            );
        });
        all.add(&c);
        first += t.keys.len();
    }
    eprintln!("S3_CAUSE the town: {}", all.line());
    let whole: [(&str, crate::simulation::parcels::frontage::tests::sweeps_fixtures::Pattern); 3] = [
        ("city whole", |_, l| vec![(0, l, 1)]),
        ("shops whole", |_, l| vec![(0, l, 2)]),
        ("industry whole", |_, l| vec![(0, l, 3)]),
    ];
    for (set, blocks) in game_blocks() {
        for &(label, pattern) in &whole {
            let parts: Vec<(Causes, [u32; 4], [u32; 11])> = crate::thread_pools::install(|| {
                (blocks.blocks.par_iter())
                    .filter_map(|b| {
                        let z = zoning_by(b, pattern);
                        let cut = cut_block(b, &z)?;
                        // the box split's counters: cuts, test 7's overlays, cuts taken
                        // although test 7 refused them, candidates made and tested; and the
                        // pieces by the candidates they tried (round B3)
                        let mut counts = [0; 4];
                        let mut tried = [0; 11];
                        for s in cut.parts.iter().filter_map(|p| p.tree.as_ref()) {
                            counts[0] += s.stats.cuts;
                            counts[1] += s.stats.behind_overlays;
                            counts[2] += s.stats.behind_taken;
                            counts[3] += s.stats.tested;
                            (0..11).for_each(|k| tried[k] += s.stats.tried[k]);
                        }
                        Some((causes(b, &cut, |_, _, _, _| {}), counts, tried))
                    })
                    .collect()
            });
            let mut all = Causes::default();
            let mut counts = [0; 4];
            let mut tried = [0u32; 11];
            for (c, n, t) in &parts {
                all.add(c);
                (0..4).for_each(|k| counts[k] += n[k]);
                (0..11).for_each(|k| tried[k] += t[k]);
            }
            // the median, the 95th percentile and the greatest of the candidates a piece tried
            let pieces: u32 = tried.iter().sum();
            let at = |share: u32| {
                let mut seen = 0;
                (0..11)
                    .find(|&k| {
                        seen += tried[k];
                        seen * 100 >= share * pieces
                    })
                    .unwrap_or(0)
            };
            let most = (0..11).rev().find(|&k| tried[k] > 0).unwrap_or(0);
            eprintln!(
                "S3_CAUSE {set}, {label}: {} | cuts {}, test 7's overlays {}, taken refused {} | tested {}, pieces {pieces}, tried median {} 95th {} most {most}, by count {tried:?}",
                all.line(),
                counts[0],
                counts[1],
                counts[2],
                counts[3],
                at(50),
                at(95)
            );
        }
    }
}

/// The sweep of the review on the block maker's sets (the layouts, the town with bends, and the
/// benchmark city when `PARCEL_CITY_ROADS` names its roads): every block zoned whole with each
/// cut's least land use, then alternate sides houses and shops (the patterns of 20.12).
#[test]
#[ignore = "the review's probe (round Q1); PARCEL_CITY_ROADS names the benchmark city's roads"]
fn the_sweep_on_the_game_sets() {
    use crate::nodes::sim::city_tests::parcels::frontage_sweeps_fixtures::game_blocks;
    use crate::simulation::parcels::frontage::tests::sweeps_fixtures::{PATTERNS, zoning_by};
    use rayon::prelude::*;
    let whole: [(&str, crate::simulation::parcels::frontage::tests::sweeps_fixtures::Pattern); 4] = [
        ("houses whole", |_, l| vec![(0, l, 0)]),
        ("city whole", |_, l| vec![(0, l, 1)]),
        ("shops whole", |_, l| vec![(0, l, 2)]),
        ("industry whole", |_, l| vec![(0, l, 3)]),
    ];
    let patterns: Vec<(&str, crate::simulation::parcels::frontage::tests::sweeps_fixtures::Pattern)> =
        whole.into_iter().chain([PATTERNS[3]]).collect();
    for (set, blocks) in game_blocks() {
        for &(label, pattern) in &patterns {
            let parts: Vec<Measures> = crate::thread_pools::install(|| {
                (blocks.blocks.par_iter())
                    .filter_map(|b| {
                        let z = zoning_by(b, pattern);
                        let cut = cut_block(b, &z)?;
                        Some(measure(b, &z, &cut))
                    })
                    .collect()
            });
            let mut all = Measures::default();
            parts.iter().for_each(|x| all.add(x));
            eprintln!(
                "Q1_SWEEP {set} ({} blocks), {label}: {}",
                blocks.blocks.len(),
                all.line()
            );
        }
    }
}
