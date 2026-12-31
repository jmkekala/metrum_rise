// SPDX-License-Identifier: GPL-3.0-or-later

//! The sweeps of section 20.12 as tests (bars F1-2, F1-4 and F1-7): patterns of stretches on
//! every side of the test blocks, the generated blocks and the block maker's blocks, each cut
//! checked by `cut_and_check`; a sample in the default suite, the whole sweeps ignored and run
//! once in release.

use super::*;
use crate::simulation::parcels::blocks::OVERLAY_SHIFT_BOUND_UM;
use crate::simulation::parcels::book::free_parcel_key;
use crate::simulation::parcels::fixtures::RECORDED_INDUSTRY;
use rayon::prelude::*;
use super::sweeps_fixtures::{PATTERNS, test_blocks, zoning_by};
use super::sweeps_fixtures::{apartment_patterns, beyond, sweep, with_a_third_built};

// The default suite's sample (bars F1-2, F1-4): every 20th test block, two patterns and a
// rezoning, the checks clean.
#[test]
fn a_sample_of_the_sweeps_is_clean() {
    let blocks: Vec<RoadBlock> = test_blocks().into_iter().step_by(20).collect();
    let pick = |name: &str| PATTERNS.iter().copied().find(|p| p.0 == name).unwrap();
    let alternate = pick("alternate sides, houses and shops");
    let (t, b) = sweep("sample of the test blocks", &blocks, &[alternate], &[]);
    assert_eq!(t.faults(), 0, "{}", t.line());
    assert_eq!(b.on_unzoned, 0);
    let tenths = pick("ends at every tenth of a side, cuts in turn");
    let (t, _) = sweep("sample of the test blocks", &blocks, &[tenths], &[]);
    assert_eq!(t.faults(), 0, "{}", t.line());
    assert!(t.parcels[..4].iter().all(|&p| p > 0), "{}", t.line());
    assert!(t.shift_um <= OVERLAY_SHIFT_BOUND_UM, "{}", t.line());
    let (t, b) = sweep("sample of the test blocks", &blocks, &[], &[alternate]);
    assert_eq!(t.faults(), 0, "{}", t.line());
    assert_eq!(b.on_unzoned, 0);
}

/// Two strips cuts in one block (`PARCEL-86`, `docs/parcels.md` section 20.34): on every test
/// block, houses and apartments on alternate sides, in turn on the quarters of every side and
/// with the other three cuts, from nothing and with every third house parcel built before the
/// block is zoned again: both checks clean, no two cuts share area and no free parcel shares
/// area with a built one (a built parcel in the houses' claim is built land to the apartments'
/// rows too). Then with a third of the parcels of both cuts built, no other house parcel changes
/// and few of the apartments' do.
///
/// One pattern of [`apartment_patterns`] on every test block; `cuts`: the cuts it zones, each of
/// which gets parcels; `moved`: the free parcels of houses and of apartments that change.
fn assert_houses_and_apartments_share(pattern: usize, cuts: &[usize], moved: Option<(usize, usize)>) {
    let blocks = test_blocks();
    let one = [apartment_patterns()[pattern]];
    let (t, b) = sweep("the test blocks", &blocks, &one, &one);
    assert_eq!(t.faults(), 0, "{}", t.line());
    assert_eq!(b.on_unzoned, 0, "{}", b.line());
    assert!(cuts.iter().all(|&c| t.parcels[c] > 0), "{}", t.line());
    let Some(moved) = moved else { return };
    // a third of the free parcels built: the houses' others stay as they are; the apartments'
    // stay but for the parcels of a region (section 9: the strips shortened by the houses' land
    // are cut from the region's own shape, which a building in the region changes)
    let mut by = [0usize; CUT_USES.len()];
    for block in &blocks {
        let z = zoning_by(block, one[0].1);
        let Some(cut) = cut_block(block, &z) else { continue };
        let free = &cut.parcels[..cut.free as usize];
        let after = cut_block(&with_a_third_built(block, &cut), &z).unwrap();
        let kept = &after.parcels[..after.free as usize];
        for (i, p) in free.iter().enumerate().filter(|(i, _)| i % 3 != 0) {
            let stands = kept.iter().any(|q| q.polygon == p.polygon);
            by[cut_index(cut.cut_of(i).unwrap())] += usize::from(!stands);
        }
    }
    assert_eq!((by[0], by[4]), moved, "free parcels of houses and of apartments that changed");
}

#[test]
fn apartments_alone_are_cut_in_every_block() {
    assert_houses_and_apartments_share(0, &[4], None);
}

#[test]
fn houses_and_apartments_share_a_block_on_alternate_sides() {
    assert_houses_and_apartments_share(1, &[0, 4], Some((0, 17)));
}

#[test]
fn houses_and_apartments_share_a_block_on_the_quarters_of_its_sides() {
    assert_houses_and_apartments_share(2, &[0, 4], Some((0, 5)));
}

#[test]
fn houses_and_apartments_share_a_block_with_the_other_three_cuts() {
    assert_houses_and_apartments_share(3, &[0, 1, 2, 3, 4], None);
}

// Bar F1-4 on the block of the worked examples: a stretch inside each side, of each cut; no
// parcel fronts on unzoned curb, and none lies beyond the perpendicular to the curb at its
// stretch's ends by more than the lattice rounding (2 mm): the strips end at standing walls
// square to the curb, the box split's reach ends square.
#[test]
fn only_the_marked_stretch_is_parcelled() {
    let block = closed_at(&rounded_block(160_000, 120_000), [0, 0]);
    // sides west, south, north, east
    let z = zoning(
        4,
        &[
            (0, 10_000, 90_000, LineValue::Land(CUT_USES[3])),
            (1, 30_000, 100_000, LineValue::Land(CUT_USES[0])),
            (2, 40_000, 120_000, LineValue::Land(CUT_USES[1])),
            (3, 20_000, 80_000, LineValue::Land(CUT_USES[2])),
        ],
    );
    let mut t = Tally::default();
    let cut = cut_and_check(&block, &z, &mut t).unwrap();
    assert_eq!(t.faults(), 0, "{}", t.line());
    assert!(t.parcels[..4].iter().all(|&p| p > 0), "{}", t.line());
    let b = beyond(&block, &z, &cut);
    assert_eq!(b.on_unzoned, 0);
    assert!(b.strips_mm <= 2.0 && b.box_mm <= 2.0, "{b:?}");
}

// Bar F1-7: the same blocks cut on one worker and on eight, in two orders, give the same
// parcels and keys; an outline turned, reversed and its sides relabelled gives the same cut.
#[test]
fn the_cut_does_not_depend_on_order_workers_or_writing() {
    let blocks: Vec<RoadBlock> = test_blocks().into_iter().step_by(25).collect();
    let pattern = PATTERNS[8].1;
    let cut_all = |threads: usize, reversed: bool| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let mut order: Vec<usize> = (0..blocks.len()).collect();
        if reversed {
            order.reverse();
        }
        let mut cuts: Vec<(usize, Option<FrontageCut>)> = pool.install(|| {
            (order.par_iter())
                .map(|&i| (i, cut_block(&blocks[i], &zoning_by(&blocks[i], pattern))))
                .collect()
        });
        cuts.sort_by_key(|c| c.0);
        cuts
    };
    let one = cut_all(1, false);
    assert_eq!(one, cut_all(8, true));
    let keys = |block: &RoadBlock, cut: &FrontageCut| -> Vec<u64> {
        (cut.parcels[..cut.free as usize].iter())
            .map(|p| free_parcel_key(block.input.key, &p.polygon))
            .collect()
    };
    for (i, block) in blocks.iter().enumerate() {
        let z = zoning_by(block, pattern);
        let Some(cut) = &one[i].1 else {
            continue;
        };
        for variant in rewritten(&block.input) {
            let other = RoadBlock {
                input: variant,
                ..block.clone()
            };
            let again = cut_block(&other, &z).expect("the same cut");
            assert_eq!(&again, cut);
            assert_eq!(keys(&other, &again), keys(block, cut));
        }
    }
}

// `PARCEL-106`: the test block whose cut took a minute in the test build and half a minute in the
// game: five cuts in turn on the fifths of its sides, a third of its houses' lots built. In each of
// the three later cuts' land one crossing of two claims moved on 2 mm at a time, 4,401 times over,
// and at each of them the overlay tested all 85,000 pairs of its 10,000 segments again: over a
// thousand million tests. Only the pairs with a segment that changed are tested now, 11 million.
#[test]
fn a_crossing_that_moves_on_is_followed_alone() {
    use crate::simulation::parcels::blocks::overlay::split::pairs_tested;
    let block = (test_blocks().into_iter())
        .find(|b| b.input.key == 0x3b14_3140_43ba_dc9b)
        .unwrap();
    let houses = zoning_by(&block, |_, l| vec![(0, l, 0)]);
    let built = with_a_third_built(&block, &cut_block(&block, &houses).unwrap());
    let zoning = zoning_by(&built, PATTERNS[12].1);
    let before = pairs_tested();
    cut_block(&built, &zoning).unwrap();
    let tested = pairs_tested() - before;
    assert!((10_000..20_000_000).contains(&tested), "{tested} pairs");
}

// The input written three other ways: turned to start at another vertex; turned and written
// clockwise; and with its sides listed in reverse order.
fn rewritten(input: &BlockInput) -> Vec<BlockInput> {
    let n = input.outline.len();
    let turn = |k: usize| {
        let mut x = input.clone();
        x.outline.rotate_left(k);
        x.edge_kind.rotate_left(k);
        x.edge_side.rotate_left(k);
        x
    };
    let turned = turn(n / 3);
    let mut reversed = turn(n / 2);
    // clockwise: vertex i becomes vertex n - 1 - i, edge j edge n - 2 - j, and each side's
    // keys change places
    reversed.outline.reverse();
    let kinds = reversed.edge_kind.clone();
    let sides = reversed.edge_side.clone();
    for j in 0..n {
        reversed.edge_kind[j] = kinds[(2 * n - 2 - j) % n];
        reversed.edge_side[j] = sides[(2 * n - 2 - j) % n];
    }
    for s in &mut reversed.sides {
        std::mem::swap(&mut s.start_key, &mut s.end_key);
    }
    let mut relabelled = input.clone();
    let count = relabelled.sides.len() as u32;
    relabelled.sides.reverse();
    for s in &mut relabelled.edge_side {
        if *s != NO_SIDE {
            *s = count - 1 - *s;
        }
    }
    vec![turned, reversed, relabelled]
}

// The smallest failing case of section 20.4's "no overlap between cuts" that round F1's sweeps
// found (bar F1b-1): a survey block zoned on the quarters of every side with four cuts. With the
// 2 mm seam of section 3.5 the overlay moved the crossing of the shops' land's rear with the
// seam's hull of a houses parcel's rear 2.3 mm along that rear, from (35049.7, 111017.8) onto
// the crossing with the parcel's own edge at (35052, 111018), and a shops parcel shared 50 mm2
// with the houses parcel. With the take-out seam no two cuts share area, and no part moved
// farther than the bound.
#[test]
fn two_cuts_share_area_on_one_survey_block() {
    let block = (test_blocks().into_iter())
        .find(|b| b.input.key == 0x253a_4ba9_5c1c_159f)
        .unwrap();
    let mut t = Tally::default();
    cut_and_check(&block, &zoning_by(&block, PATTERNS[7].1), &mut t);
    assert_eq!(t.faults(), 0, "{}", t.line());
    assert!(t.shift_um <= OVERLAY_SHIFT_BOUND_UM, "{}", t.line());
}


// Round F1c's two pinned blocks with a third built (bars F1c-1 and F1c-3): the test block whose
// rezoning on four cuts side by side shared area beside a kept built parcel in round F1b (a
// crossing on the built parcel's edge, rounded towards the houses parcel along that edge), now
// clean; and a test block whose hole no line clear of the built parcels cut, then cut with a
// divided built parcel joined whole to one piece, its roots holding every built parcel whole and
// the kernel's check clean (since round S1, fix E, the hole is land of one root).
#[test]
fn the_pinned_blocks_with_a_third_built() {
    use crate::simulation::parcels::blocks::split_blocks;
    use crate::simulation::parcels::types::Profile;
    let blocks = test_blocks();
    let find = |key: u64| blocks.iter().find(|b| b.input.key == key).unwrap();
    let houses = |b: &RoadBlock| {
        let z = zoning_by(b, |_, l| vec![(0, l, 0)]);
        with_a_third_built(b, &cut_block(b, &z).unwrap())
    };
    let shared = houses(find(0xcad6_2d0b_6816_680f));
    let mut t = Tally::default();
    cut_and_check(&shared, &zoning_by(&shared, PATTERNS[6].1), &mut t);
    assert_eq!(t.faults(), 0, "{}", t.line());
    let holed = find(0x2b24_3f64_0ef0_963c);
    let with = houses(holed);
    // since round S1 (fix E) the hole is thinner than industry's building depth: land of the
    // root, one root holding every built parcel whole
    let given = split_blocks(&with, &RECORDED_INDUSTRY);
    assert_eq!(given.len(), 1);
    for g in &given {
        assert!(g.built().iter().all(|b| inside_land(g.outline(), &b.polygon)));
        let mut list = crate::simulation::parcels::split_block(g, &Profile::SHOPS);
        list.extend(g.built().iter().map(Parcel::built));
        assert_eq!(check_parcels(g, &Profile::SHOPS, &list).total(), 0);
    }
}

// Round F1d's mended roots (bar F1d-1): four test blocks whose later cut's land F1c could not
// make, by cause: a root the rounding left as two vertices (`8a477bc155c95fe0`, city on three
// cuts side by side), a needle along the curb (`f7faeef7e50334ba`, the same), a needle with the
// curb beside it labelled a land edge, a street side in two runs (`ac2ed74b93f1ca86`, shops on
// three cuts side by side), and a side whose frontage the houses' claim cut in two with the land
// behind joining it (`8557aaee4b181fb3`, the same). Each cut now gives parcels, both checks clean.
#[test]
fn the_mended_roots_give_parcels() {
    let blocks = test_blocks();
    for (key, pattern) in [
        (0x8a47_7bc1_55c9_5fe0, 5),
        (0xf7fa_eef7_e503_34ba, 5),
        (0xac2e_d74b_93f1_ca86, 5),
        (0x8557_aaee_4b18_1fb3, 5),
    ] {
        let block = blocks.iter().find(|b| b.input.key == key).unwrap();
        let mut t = Tally::default();
        let cut = cut_and_check(block, &zoning_by(block, PATTERNS[pattern].1), &mut t).unwrap();
        assert_eq!(t.faults(), 0, "{key:016x}: {}", t.line());
        assert!(
            cut.cuts.iter().all(|r| !r.failed),
            "{key:016x}: {:?}",
            cut.cuts.iter().map(|r| r.no_parcels).collect::<Vec<_>>()
        );
    }
}

// The two test blocks the reach rule gave whole with a third built (bar F1d-4: the outcome
// recorded, F1c's options not taken): `8557aaee4b181fb3`, whose hole lies between two arms of
// one built parcel joined beyond the reach, and `8c01c0b3091e7234`, whose join at a parcel on a
// corner's curb return gives a ring that is not simple. Both were the hole cut's (section 3.6);
// a cut of them by frontage gave no parcels for that cut (`NoParcels::Failed`). Since round S1
// (fix E) both holes are thinner than industry's building depth and are land of the root, which
// is made: one root each, not the block whole.
#[test]
fn two_test_blocks_are_given_whole_with_a_third_built() {
    use crate::simulation::parcels::blocks::split_blocks;
    let blocks = test_blocks();
    for key in [0x8557_aaee_4b18_1fb3, 0x8c01_c0b3_091e_7234] {
        let block = blocks.iter().find(|b| b.input.key == key).unwrap();
        let houses = zoning_by(block, |_, l| vec![(0, l, 0)]);
        let with = with_a_third_built(block, &cut_block(block, &houses).unwrap());
        let given = split_blocks(&with, &RECORDED_INDUSTRY);
        let whole = Block::new(&with.input).unwrap();
        assert_eq!(given.len(), 1, "{key:016x}");
        assert_ne!(given[0].outline(), whole.outline(), "{key:016x}");
    }
}
