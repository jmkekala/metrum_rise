// SPDX-License-Identifier: GPL-3.0-or-later

//! `simulation::parcels::frontage::tests::sweeps` in a whole city.

use crate::nodes::sim::city_tests::parcels::frontage_sweeps_fixtures::game_blocks;
use crate::simulation::parcels::blocks::{OVERLAY_SHIFT_BOUND_UM, RoadBlock};
use crate::simulation::parcels::check::check_parcels;
use crate::simulation::parcels::fixtures::RECORDED_INDUSTRY;
use crate::simulation::parcels::frontage::cut::cut_block;
use crate::simulation::parcels::frontage::tests::Tally;
use crate::simulation::parcels::frontage::tests::sweeps_fixtures::{
    Beyond, GIVEN_WHOLE_WITH_A_THIRD_BUILT, PATTERNS, apartment_patterns, generated, sweep,
    test_blocks, with_a_third_built, zoning_by,
};
use crate::simulation::parcels::geom::inside_land;
use crate::simulation::parcels::types::{Block, Parcel};
use rayon::prelude::*;

/// The sweeps of [`houses_and_apartments_share_a_block`] on the game's own blocks: the block
/// maker's layouts with the town with bends, and the benchmark city's when `PARCEL_CITY_ROADS`
/// names the file of its roads.
#[test]
#[ignore = "PARCEL-86's sweep of the game's blocks; PARCEL_CITY_ROADS names the benchmark city's roads"]
fn houses_and_apartments_share_the_games_blocks() {
    let all = apartment_patterns();
    for (name, made) in game_blocks() {
        let (t, b) = sweep(&name, &made.blocks, &all, &all);
        assert_eq!(t.faults(), 0, "{name}: {}", t.line());
        assert_eq!(b.on_unzoned, 0, "{name}: {}", b.line());
    }
}

// The full sweeps of section 20.12 (bar F1-2), in release: the test blocks, the generated
// blocks, the block maker's layouts (with the town with bends), and the benchmark city and the
// Kuopio reference save when `PARCEL_CITY_ROADS` and `PARCEL_KUOPIO` are set.
#[test]
#[ignore = "the full sweeps; run once in release"]
fn the_sweeps_of_section_20_12() {
    let rezone = [PATTERNS[3], PATTERNS[6], PATTERNS[8]];
    let mut sets: Vec<(String, Vec<RoadBlock>)> = vec![
        ("the 299 test blocks".to_string(), test_blocks()),
        ("1,000 generated blocks".to_string(), generated(1_000)),
    ];
    sets.extend(game_blocks().into_iter().map(|(n, b)| (n, b.blocks)));
    let (mut all, mut far) = (Tally::default(), Beyond::default());
    let mut game = Beyond::default();
    for (k, (name, blocks)) in sets.iter().enumerate() {
        let (t, b) = sweep(name, blocks, &PATTERNS, &rezone);
        all.add(&t);
        far.add(&b);
        // the game's own sets: the layouts, the town with bends, the city and Kuopio
        if k >= 2 {
            game.add(&b);
        }
    }
    eprintln!("F1_SWEEP all: {} | {}", all.line(), far.line());
    eprintln!("F1_SWEEP the game's sets: {}", game.line());
    // bar F1d-2: on the game's sets no parcel lies past its stretch's end outside its cut's land
    // of step 2 (the strips' claim with its mitred caps, the box split's reach) and the strips'
    // slide at a sharp turn, by more than the lattice rounding
    assert!(game.strips_mm <= 2.0 && game.box_mm <= 2.0, "{}", game.line());
    assert_eq!(all.faults(), 0, "{}", all.line());
    assert!(all.shift_um <= OVERLAY_SHIFT_BOUND_UM, "{}", all.line());
    // bar F1c-4: curb no line of a parcel's cut zones is fronted on nowhere; (a) and (b) are
    // recorded in the lines above
    assert_eq!(far.on_unzoned, 0, "{}", far.line());
}

#[test]
#[ignore = "the reach rule with built parcels on every set; run once in release"]
fn the_reach_rule_with_a_third_built() {
    use crate::simulation::parcels::blocks::split_blocks;
    use crate::simulation::parcels::types::Profile;
    let mut sets: Vec<(String, Vec<RoadBlock>)> = vec![("the 299 test blocks".to_string(), test_blocks())];
    sets.extend(game_blocks().into_iter().map(|(n, b)| (n, b.blocks)));
    let (mut all_partial, mut all_faults) = (0, 0);
    let mut given_whole: Vec<u64> = Vec::new();
    for (name, blocks) in &sets {
        let counts: Vec<([usize; 5], u64)> = crate::thread_pools::install(|| {
            (blocks.par_iter())
                .map(|block| {
                    let key = block.input.key;
                    let houses = zoning_by(block, |_, l| vec![(0, l, 0)]);
                    let Some(first) = cut_block(block, &houses) else {
                        return ([0; 5], key);
                    };
                    let with = with_a_third_built(block, &first);
                    let given = split_blocks(&with, &RECORDED_INDUSTRY);
                    let without = split_blocks(block, &RECORDED_INDUSTRY);
                    let whole = |g: &[Block], b: &RoadBlock| {
                        g.len() == 1 && g[0].outline() == Block::new(&b.input).unwrap().outline()
                    };
                    let failed = usize::from(whole(&given, &with) && !whole(&without, block));
                    let (mut partial, mut faults) = (0, 0);
                    for g in &given {
                        partial += (g.built().iter())
                            .filter(|b| !inside_land(g.outline(), &b.polygon))
                            .count();
                        let mut list = crate::simulation::parcels::split_block(g, &Profile::SHOPS);
                        list.extend(g.built().iter().map(Parcel::built));
                        let v = check_parcels(g, &Profile::SHOPS, &list);
                        if v.total() > 0 {
                            faults += 1;
                            eprintln!("F1_REACH_BUILT fault {:016x}: {v:?}", block.input.key);
                        }
                    }
                    ([with.input.built.len(), given.len(), partial, faults, failed], key)
                })
                .collect()
        });
        let sum = |k: usize| counts.iter().map(|c| c.0[k]).sum::<usize>();
        eprintln!(
            "F1_REACH_BUILT {name}, shops, {} built: {} blocks given, {} built parcels held in part, {} with a fault, {} blocks whose roots could not be made",
            sum(0),
            sum(1),
            sum(2),
            sum(3),
            sum(4)
        );
        all_partial += sum(2);
        all_faults += sum(3);
        given_whole.extend(counts.iter().filter(|c| c.0[4] > 0).map(|c| c.1));
    }
    given_whole.sort_unstable();
    assert_eq!((all_partial, all_faults), (0, 0));
    assert_eq!(given_whole, GIVEN_WHOLE_WITH_A_THIRD_BUILT, "{given_whole:016x?}");
}
