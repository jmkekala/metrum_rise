// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the box split (`docs/parcels.md` section 13): the prototype's results on the test
//! blocks, built parcels, both checks on generated blocks, corrupted results, determinism and
//! the split tree.

use super::*;
use crate::simulation::parcels::check::check_parcels;
use crate::simulation::parcels::fixtures::{
    RECORDED_INDUSTRY, RawBlock, TestBlock, TestProfile, expected, generated_key, stored_results,
    test_block, test_blocks,
};
use crate::simulation::parcels::generate::{
    Rng, built_still_inside, edit_block, generated_block, pick_built,
};
use crate::simulation::parcels::hash::{block_hash, list_hash, mix};
use crate::simulation::parcels::slab_check;
use crate::simulation::parcels::types::{BlockInput, BuiltParcel, NO_SIDE, StreetSide};
use rayon::prelude::*;
use std::collections::BTreeSet;
use std::sync::OnceLock;

/// The three box-split profiles the prototype's results are recorded for.
pub(crate) const BOX_PROFILES: [TestProfile; 3] =
    [TestProfile::City, TestProfile::Industry, TestProfile::Shops];

// A test block in normal form with built parcels put in.
fn block_with(raw: &RawBlock, key: u64, built: &[BuiltParcel]) -> Block {
    let mut block = raw.to_block(key).expect("a valid block");
    block.built = built.to_vec();
    block
}

// A result as both checks and the hash read it: the free parcels, then the built ones.
pub(crate) fn with_built(mut free: Vec<Parcel>, built: &[BuiltParcel]) -> Vec<Parcel> {
    free.extend(built.iter().map(Parcel::built));
    free
}

// Both checks on one result; a fault is described in the returned text.
pub(crate) fn both_checks(
    block: &Block,
    profile: &Profile,
    parcels: &[Parcel],
) -> Result<(), String> {
    let v = check_parcels(block, profile, parcels);
    if v.total() != 0 {
        return Err(format!("the checker: {v:?}"));
    }
    let s = slab_check::check_block(block.outline(), parcels.iter().map(|p| &p.polygon[..]));
    if !s.is_clean() {
        return Err(format!("the separate check: {s:?}"));
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The prototype's results (`docs/parcels.md` section 13.1): every test block, three profiles.
// ---------------------------------------------------------------------------------------------

#[test]
fn every_test_block_gives_the_prototypes_count_and_hash() {
    let exp = expected();
    let blocks = test_blocks();
    let mut differing: Vec<String> = Vec::new();
    for tp in BOX_PROFILES {
        let profile = tp.profile();
        let mut hashes = Vec::with_capacity(blocks.len());
        let mut total = 0;
        for (tb, (name, row)) in blocks.iter().zip(&exp.blocks) {
            assert_eq!(&tb.name, name);
            let block = tb.block().expect("a valid block");
            let parcels = box_split(&block, &profile);
            let hash = block_hash(&parcels);
            let want = row[tp as usize];
            if (parcels.len() as u32, hash) != (want.parcels, want.hash) {
                differing.push(format!(
                    "{} {}: {} parcels {hash:016x}, the prototype {} parcels {:016x}",
                    tb.name,
                    tp.name(),
                    parcels.len(),
                    want.parcels,
                    want.hash
                ));
            }
            if let Err(fault) = both_checks(&block, &profile, &parcels) {
                differing.push(format!("{} {}: {fault}", tb.name, tp.name()));
            }
            total += parcels.len() as u32;
            hashes.push(hash);
        }
        let list = exp.lists[tp as usize];
        assert_eq!(
            (total, list_hash(hashes)),
            (list.parcels, list.hash),
            "{}: {differing:#?}",
            tp.name()
        );
    }
    assert!(differing.is_empty(), "{differing:#?}");
}

// ---------------------------------------------------------------------------------------------
// Built parcels (`docs/parcels.md` section 13, item 7): a third of each block's parcels built,
// then each edit of the generator. The prototype's results on the same cases are stored in
// `expected_built.txt`.
// ---------------------------------------------------------------------------------------------

/// The three built cases of a test block, in the order of the stored columns.
pub(crate) const BUILT_CASES: [&str; 3] = ["kept", "moved", "unstreeted"];
/// Seed of the draw that picks the built third; the profile's column number is added.
pub(crate) const BUILT_SEED: u64 = 0xB017;
/// Seed of the draws that pick the edits; the edit's number is added.
pub(crate) const EDIT_SEED: u64 = 0xED17;
/// How many draws are tried for an edit of the wanted kind before the case is left out.
pub(crate) const EDIT_DRAWS: u64 = 64;

pub(crate) struct BuiltCase {
    // the block's outline, kinds and labels after the edit (or as stored, for "kept")
    pub raw: RawBlock,
    // the built parcels that are still inside the land
    pub built: Vec<BuiltParcel>,
}

// The built cases of test block number `index` for one profile, from its free parcels:
//
// - "kept": a third of the parcels built (the generator's draw), nothing else changed;
// - "moved": the same built parcels, and the first edit of the generator's stream that moves
//   an outline vertex;
// - "unstreeted": the same, and the first edit that turns a street edge into no street.
//
// After an edit the built parcels the edit cuts into are dropped, as the game would refuse
// such an edit. A case whose edit does not come up in 64 draws is `None` (a block without a
// street edge has no "unstreeted" case).
pub(crate) fn built_cases(
    index: usize,
    tb: &TestBlock,
    tp: TestProfile,
    free: &[Parcel],
) -> [Option<BuiltCase>; 3] {
    let mut r = Rng::for_case(BUILT_SEED + tp as u64, index as u64);
    let built = pick_built(&mut r, free);
    let edited = |kind: u64| {
        (0..EDIT_DRAWS).find_map(|draw| {
            let mut r = Rng::for_case(EDIT_SEED + kind, index as u64 * EDIT_DRAWS + draw);
            let raw = edit_block(&mut r, &tb.raw);
            let wanted = if kind == 0 {
                raw.outline != tb.raw.outline
            } else {
                raw.kinds != tb.raw.kinds
            };
            wanted.then(|| BuiltCase {
                built: built_still_inside(&raw, built.clone()),
                raw,
            })
        })
    };
    [
        Some(BuiltCase {
            raw: tb.raw.clone(),
            built: built.clone(),
        }),
        edited(0),
        edited(1),
    ]
}

/// The prototype's result on one built case: free parcels, the hash of the free parcels
/// followed by the built ones, and how many built parcels the case carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BuiltExpected {
    pub parcels: u32,
    pub hash: u64,
    pub built: u32,
}

// One block's stored results: per box profile, per built case.
type BuiltRow = [[Option<BuiltExpected>; 3]; 3];

// `expected_built.txt`: per block, in the order of `blocks.txt`, for each box profile and each
// built case "parcels hash built", or "-" for a case that does not exist.
fn expected_built() -> &'static [(String, BuiltRow)] {
    static DATA: OnceLock<Vec<(String, BuiltRow)>> = OnceLock::new();
    DATA.get_or_init(|| {
        let text = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/parcels/expected_built.txt"
        ));
        text.lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .map(|line| {
                let mut tokens = line.split_whitespace();
                let name = tokens.next().expect("a block name").to_string();
                let mut row = [[None; 3]; 3];
                for cell in row.iter_mut().flatten() {
                    let first = tokens.next().expect("a case");
                    if first == "-" {
                        continue;
                    }
                    let hash = tokens.next().expect("a hash");
                    let built = tokens.next().expect("a built count");
                    *cell = Some(BuiltExpected {
                        parcels: first.parse().expect("a parcel count"),
                        hash: u64::from_str_radix(hash, 16).expect("a hash"),
                        built: built.parse().expect("a built count"),
                    });
                }
                (name, row)
            })
            .collect()
    })
}

#[test]
fn built_parcels_stay_and_every_built_case_gives_the_prototypes_result() {
    let blocks = test_blocks();
    let stored = expected_built();
    assert_eq!(stored.len(), blocks.len());
    let mut faults: Vec<String> = Vec::new();
    // cases, built parcels carried, free parcels, other parcels of the "kept" cases
    let mut counts = [0u32; 4];
    for (index, tb) in blocks.iter().enumerate() {
        assert_eq!(stored[index].0, tb.name);
        let plain = tb.block().expect("a valid block");
        for (column, tp) in BOX_PROFILES.into_iter().enumerate() {
            let profile = tp.profile();
            let free = box_split(&plain, &profile);
            let cases = built_cases(index, tb, tp, &free);
            for (c, case) in cases.iter().enumerate() {
                let label = format!("{} {} {}", tb.name, tp.name(), BUILT_CASES[c]);
                let want = stored[index].1[column][c];
                let Some(case) = case else {
                    assert_eq!(want, None, "{label}");
                    continue;
                };
                let block = block_with(&case.raw, tb.key, &case.built);
                let after = box_split(&block, &profile);
                // built parcels come out as they went in, byte for byte
                let listed = with_built(after.clone(), block.built());
                let built_out: Vec<&Vec<Point>> =
                    listed[after.len()..].iter().map(|p| &p.polygon).collect();
                let built_in: Vec<&Vec<Point>> = case.built.iter().map(|b| &b.polygon).collect();
                assert_eq!(built_out, built_in, "{label}");
                let got = BuiltExpected {
                    parcels: after.len() as u32,
                    hash: block_hash(&listed),
                    built: case.built.len() as u32,
                };
                if Some(got) != want {
                    faults.push(format!("{label}: {got:x?}, the prototype {want:x?}"));
                }
                if let Err(fault) = both_checks(&block, &profile, &listed) {
                    faults.push(format!("{label}: {fault}"));
                }
                counts[0] += 1;
                counts[1] += case.built.len() as u32;
                counts[2] += after.len() as u32;
                if c == 0 {
                    // nothing else changed: every other parcel is the polygon it was, and
                    // nothing new appears
                    let others: Vec<&Parcel> = free
                        .iter()
                        .filter(|p| !case.built.iter().any(|b| b.polygon == p.polygon))
                        .collect();
                    counts[3] += others.len() as u32;
                    if others != after.iter().collect::<Vec<_>>() {
                        faults.push(format!("{label}: the other parcels changed"));
                    }
                }
            }
        }
    }
    assert!(faults.is_empty(), "{} faults: {faults:#?}", faults.len());
    // 299 blocks, three profiles, three cases, less the cases that do not exist
    assert_eq!(counts, BUILT_COUNTS);
}

/// Cases, built parcels carried, free parcels and other parcels of the "kept" cases over the
/// test blocks, as recorded with the prototype's results.
const BUILT_COUNTS: [u32; 4] = [2_643, 4_178, 9_019, 2_990];

// One case for the prototype, as one line: number, name, profile, case, then "outline" with
// x y kind label per vertex and one "built" list per built parcel. A scratch tool turns such
// lines into the prototype's fixtures.
pub(crate) fn write_case(
    text: &mut String,
    head: std::fmt::Arguments,
    raw: &RawBlock,
    built: &[BuiltParcel],
) {
    use std::fmt::Write;
    let _ = write!(text, "{head} outline");
    for i in 0..raw.outline.len() {
        let p = raw.outline[i];
        let _ = write!(
            text,
            " {} {} {} {}",
            p[0], p[1], raw.kinds[i] as u8, raw.labels[i]
        );
    }
    for b in built {
        text.push_str(" built");
        for p in &b.polygon {
            let _ = write!(text, " {} {}", p[0], p[1]);
        }
    }
    text.push('\n');
}

// Writes the built cases of the test blocks for the prototype. Its `hash` command on the
// fixtures made from them gives `expected_built.txt`.
#[test]
#[ignore = "writes the built cases to the file named by PARCEL_CASES_OUT, for the prototype"]
fn write_the_built_cases_for_the_prototype() {
    let path = std::env::var("PARCEL_CASES_OUT").expect("PARCEL_CASES_OUT names the file");
    let mut text = String::new();
    for (index, tb) in test_blocks().iter().enumerate() {
        let plain = tb.block().expect("a valid block");
        for tp in BOX_PROFILES {
            let free = box_split(&plain, &tp.profile());
            for (c, case) in built_cases(index, tb, tp, &free).iter().enumerate() {
                let Some(case) = case else { continue };
                let head = format_args!("{index} {} {} {}", tb.name, tp.name(), BUILT_CASES[c]);
                write_case(&mut text, head, &case.raw, &case.built);
            }
        }
    }
    std::fs::write(path, text).expect("the file can be written");
}

// Writes generated cases for the prototype, in the same form, and beside them (the same path
// with ".port") this split's parcel count and hash for each. The comparison with the
// prototype's `hash` output is recorded in `docs/parcels.md` section 13.2.
#[test]
#[ignore = "writes generated cases to the file named by PARCEL_CASES_OUT, for the prototype"]
fn write_generated_cases_for_the_prototype() {
    use std::fmt::Write;
    let path = std::env::var("PARCEL_CASES_OUT").expect("PARCEL_CASES_OUT names the file");
    let number = |name: &str, default: u64| {
        std::env::var(name).map_or(default, |v| v.parse().expect("a number"))
    };
    let seed = number("PARCEL_CASES_SEED", 71);
    let count = number("PARCEL_CASES_COUNT", 1_000);
    let (mut text, mut port) = (String::new(), String::new());
    for tp in BOX_PROFILES {
        let profile = tp.profile();
        for case in 0..count {
            generated_case(seed, case, |raw, built, letter| {
                let block = block_with(raw, generated_key(), built);
                let free = box_split(&block, &profile);
                let head = format_args!("{case} g{seed} {} {letter}", tp.name());
                write_case(&mut text, head, raw, built);
                let hash = block_hash(&with_built(free.clone(), block.built()));
                let _ = writeln!(
                    port,
                    "{case} g{seed} {} {letter} {} {hash:016x}",
                    tp.name(),
                    free.len()
                );
                free
            });
        }
    }
    std::fs::write(format!("{path}.port"), port).expect("the file can be written");
    std::fs::write(path, text).expect("the file can be written");
}

// Section 13, item 7, the half this method can run: parcels cut by the strips (the prototype's
// stored results) are built, and the block is then cut by the box split, as when the block's
// majority paint changes (`docs/parcels.md` section 2).
#[test]
fn built_strips_parcels_stand_in_a_block_cut_by_the_box_split() {
    // results, built parcels, free parcels, regions, built parcels that were pieces of the tree
    let mut counts = [0u32; 5];
    for result in stored_results() {
        if result.profile != TestProfile::Houses {
            continue;
        }
        let tb = test_block(&result.block);
        let built: Vec<BuiltParcel> = result
            .parcels
            .iter()
            .enumerate()
            .filter(|(i, _)| mix(tb.key ^ *i as u64).is_multiple_of(3))
            .map(|(_, p)| BuiltParcel {
                polygon: p.polygon.clone(),
            })
            .collect();
        let block = block_with(&tb.raw, tb.key, &built);
        for tp in BOX_PROFILES {
            let profile = tp.profile();
            let split = box_split_tree(&block, &profile);
            let listed = with_built(split.parcels.clone(), block.built());
            assert_eq!(
                both_checks(&block, &profile, &listed),
                Ok(()),
                "{} {}",
                tb.name,
                tp.name()
            );
            counts[0] += 1;
            counts[1] += built.len() as u32;
            counts[2] += split.parcels.len() as u32;
            counts[3] += split.stats.regions;
            counts[4] += split.stats.built_leaves;
        }
    }
    // 40 blocks, three box profiles: 130 built strips parcels in each cut, none of them a piece
    // of the box split's tree, so every one goes through the region step
    assert_eq!(counts, [120, 390, 406, 226, 0]);
}

// ---------------------------------------------------------------------------------------------
// Generated blocks (`docs/parcels.md` section 13, item 3): each case cut free, then with a
// third of its parcels built and an edit, every result through both checks.
// ---------------------------------------------------------------------------------------------

/// Counts of a sweep over generated cases.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SweepCounts {
    cases: u64,
    // cases the generator gave up on (the outline was not simple)
    skipped: u64,
    cuts: u64,
    parcels: u64,
    // built parcels carried over an edit
    built: u64,
    // cuts in which the kernel's checker found a fault, the rectangle included
    checker_faults: u64,
    // cuts in which the separate check found a fault
    slab_faults: u64,
    // cuts whose built parcels overlap each other: a fault of the case, not of the split
    built_pairs: u64,
    // regions made round built parcels, regions that went to the hole step, built parcels that
    // were a piece of the tree, candidates dropped by the final tests
    regions: u64,
    hole_steps: u64,
    built_leaves: u64,
    dropped: u64,
}

impl SweepCounts {
    fn add(mut self, o: SweepCounts) -> SweepCounts {
        self.cases += o.cases;
        self.skipped += o.skipped;
        self.cuts += o.cuts;
        self.parcels += o.parcels;
        self.built += o.built;
        self.checker_faults += o.checker_faults;
        self.slab_faults += o.slab_faults;
        self.built_pairs += o.built_pairs;
        self.regions += o.regions;
        self.hole_steps += o.hole_steps;
        self.built_leaves += o.built_leaves;
        self.dropped += o.dropped;
        self
    }
}

// One generated case, as the prototype ran it: the block cut free; a third of the parcels
// built; an edit; the built parcels the edit cuts into dropped; and a second cut when anything
// is built or the edit changed the block. `cut` is called for each cut with the block as
// written, its built parcels and the cut's letter (`a` free, `b` built and edited), and returns
// the free parcels. Returns the count of built parcels carried over the edit, or `None` when
// the generator gave the case up.
pub(crate) fn generated_case(
    seed: u64,
    case: u64,
    mut cut: impl FnMut(&RawBlock, &[BuiltParcel], char) -> Vec<Parcel>,
) -> Option<usize> {
    let mut r = Rng::for_case(seed, case);
    let raw = generated_block(&mut r)?;
    let free = cut(&raw, &[], 'a');
    let built = pick_built(&mut r, &free);
    let edited = edit_block(&mut r, &raw);
    let built = built_still_inside(&edited, built);
    if !built.is_empty() || edited.outline != raw.outline || edited.kinds != raw.kinds {
        cut(&edited, &built, 'b');
    }
    Some(built.len())
}

// One generated case with every cut put through both checks.
fn sweep_case(seed: u64, case: u64, profile: &Profile) -> SweepCounts {
    let mut t = SweepCounts {
        cases: 1,
        ..SweepCounts::default()
    };
    let carried = generated_case(seed, case, |raw, built, _| {
        let block = block_with(raw, generated_key(), built);
        let mut split = Split::new(&block, profile, false);
        split.run();
        let BoxSplit {
            parcels: free,
            stats,
            ..
        } = split.finish();
        t.regions += stats.regions as u64;
        t.hole_steps += stats.hole_steps as u64;
        t.built_leaves += stats.built_leaves as u64;
        t.dropped += stats.dropped as u64;
        let listed = with_built(free.clone(), block.built());
        let v = check_parcels(&block, profile, &listed);
        // the separate check: the free parcels against the land and each other, then against
        // the built parcels
        let s = slab_check::check_block(block.outline(), free.iter().map(|p| &p.polygon[..]));
        let built_shared = free.iter().any(|p| {
            block.built().iter().any(|b| {
                slab_check::shared_area(&p.polygon, &b.polygon) > slab_check::TOLERANCE_MM2
            })
        });
        t.cuts += 1;
        t.parcels += free.len() as u64;
        t.checker_faults += (v.total() > 0) as u64;
        t.slab_faults += (!s.is_clean() || built_shared) as u64;
        t.built_pairs += (v.built_pairs > 0) as u64;
        free
    });
    match carried {
        Some(built) => t.built += built as u64,
        None => t.skipped = 1,
    }
    t
}

// `cases` generated cases of one seed for one profile, on every core.
fn sweep(seed: u64, cases: u64, profile: &Profile) -> SweepCounts {
    (0..cases)
        .into_par_iter()
        .map(|case| sweep_case(seed, case, profile))
        .reduce(SweepCounts::default, SweepCounts::add)
}

#[test]
fn generated_blocks_pass_both_checks_free_built_and_edited() {
    let mut all = SweepCounts::default();
    for (k, tp) in BOX_PROFILES.into_iter().enumerate() {
        all = all.add(sweep(301 + k as u64, 250, &tp.profile()));
    }
    assert_eq!(
        (all.checker_faults, all.slab_faults, all.built_pairs),
        (0, 0, 0),
        "{all:?}"
    );
    assert_eq!(all.cases, 750);
    assert!(
        all.cuts > 1_200 && all.parcels > 10_000 && all.built > 1_000,
        "{all:?}"
    );
    // the tree kept (built parcels that were pieces of it) and the region step both took part
    assert!(all.built_leaves > 500 && all.regions > 100, "{all:?}");
}

/// The full sweep: 110,000 cases for each of the three box profiles, seeds 311 to 313.
/// Recorded 2026-12-05 in `docs/parcels.md` section 13.2.
#[test]
#[ignore = "long sweep (minutes in release); run by hand when the box split changes"]
fn generated_sweep_full() {
    let mut all = SweepCounts::default();
    for (k, tp) in BOX_PROFILES.into_iter().enumerate() {
        let one = sweep(311 + k as u64, 110_000, &tp.profile());
        eprintln!("{}: {one:?}", tp.name());
        all = all.add(one);
    }
    eprintln!("all: {all:?}");
    assert_eq!(
        (all.checker_faults, all.slab_faults, all.built_pairs),
        (0, 0, 0),
        "{all:?}"
    );
    assert_eq!(all, SWEEP_FULL, "{all:?}");
}

/// The full sweep's counts, as recorded.
const SWEEP_FULL: SweepCounts = SweepCounts {
    cases: 330_000,
    skipped: 2_927,
    cuts: 618_297,
    parcels: 4_658_991,
    built: 895_213,
    checker_faults: 0,
    slab_faults: 0,
    built_pairs: 0,
    regions: 124_645,
    hole_steps: 3_222,
    built_leaves: 697_398,
    dropped: 84,
};

// ---------------------------------------------------------------------------------------------
// Corrupted results (`docs/parcels.md` section 13, item 4): a real result with one parcel
// spoiled must be caught by each check that can see the fault.
// ---------------------------------------------------------------------------------------------

pub(crate) fn slab_report(block: &Block, parcels: &[Parcel]) -> slab_check::SlabReport {
    slab_check::check_block(block.outline(), parcels.iter().map(|p| &p.polygon[..]))
}

#[test]
fn a_parcel_moved_onto_its_neighbour_is_caught_by_both_checks() {
    let block = test_block("297_025_0035").block().expect("a valid block");
    let profile = RECORDED_INDUSTRY;
    let mut parcels = box_split(&block, &profile);
    assert!(parcels.len() >= 2);
    assert_eq!(both_checks(&block, &profile, &parcels), Ok(()));
    // the first parcel now lies on the second, a metre off
    parcels[0].polygon = parcels[1]
        .polygon
        .iter()
        .map(|p| [p[0] + 700, p[1] + 700])
        .collect();
    let v = check_parcels(&block, &profile, &parcels);
    assert!(v.overlap >= 1 && v.total() >= 1, "{v:?}");
    assert_eq!(v.first_overlap, Some((0, 1)));
    let s = slab_report(&block, &parcels);
    assert!(s.overlapping_pairs >= 1, "{s:?}");
}

#[test]
fn a_parcel_pushed_out_of_the_land_is_caught_by_both_checks() {
    let block = test_block("297_025_0035").block().expect("a valid block");
    let profile = RECORDED_INDUSTRY;
    let mut parcels = box_split(&block, &profile);
    // the first parcel is pushed 3 m to the west: it starts at the block's smallest vertex, so
    // it now reaches out of the land
    for p in parcels[0].polygon.iter_mut() {
        p[0] -= 3_000;
    }
    let v = check_parcels(&block, &profile, &parcels);
    assert!(v.outside == 1, "{v:?}");
    let s = slab_report(&block, &parcels);
    assert_eq!(s.outside, 1, "{s:?}");
    assert!(s.largest_outside > 1_000_000.0, "{s:?}");
}

#[test]
fn a_parcel_too_small_for_the_rectangle_is_caught_by_the_checker() {
    // a 100 x 60 m block with a street along its bottom: the city split gives upright
    // rectangles from street to rear
    let block = Block::new(&BlockInput {
        corners: Vec::new(),
        key: 3,
        outline: vec![[0, 0], [100_000, 0], [100_000, 60_000], [0, 60_000]],
        edge_kind: vec![
            EdgeKind::Street,
            EdgeKind::Land,
            EdgeKind::Land,
            EdgeKind::Land,
        ],
        edge_side: vec![0, NO_SIDE, NO_SIDE, NO_SIDE],
        sides: vec![StreetSide {
            start_key: 1,
            end_key: 2,
            dead_end: false,
            rim: None,
        }],
        built: vec![],
    })
    .expect("a valid block");
    let profile = Profile::CITY;
    let mut parcels = box_split(&block, &profile);
    assert!(parcels.len() >= 2);
    assert_eq!(both_checks(&block, &profile, &parcels), Ok(()));
    // the first parcel keeps its whole frontage and is cut down to a millimetre under the
    // rectangle's depth
    let short = profile.rect_depth - 1;
    assert!(
        parcels[0]
            .polygon
            .iter()
            .all(|p| p[1] == 0 || p[1] == 60_000)
    );
    for p in parcels[0].polygon.iter_mut() {
        if p[1] == 60_000 {
            p[1] = short;
        }
    }
    let v = check_parcels(&block, &profile, &parcels);
    assert_eq!((v.rectangle, v.frontage, v.total()), (1, 0, 1), "{v:?}");
    // the same parcel a millimetre deeper holds the rectangle
    for p in parcels[0].polygon.iter_mut() {
        if p[1] == short {
            p[1] = short + 1;
        }
    }
    assert_eq!(check_parcels(&block, &profile, &parcels).total(), 0);
    // no area is at fault, so the separate check has nothing to see
    assert!(slab_report(&block, &parcels).is_clean());
}

// ---------------------------------------------------------------------------------------------
// Determinism (`docs/parcels.md` section 13, item 6).
// ---------------------------------------------------------------------------------------------

// The same block written from vertex `rot` on, the other way round when `reverse`, with other
// side labels.
pub(crate) fn rewritten(raw: &RawBlock, rot: usize, reverse: bool, salt: i32) -> RawBlock {
    let n = raw.outline.len();
    let mut out = raw.clone();
    for j in 0..n {
        // vertex j of the reversed ring is vertex n - 1 - j; its edge j is edge n - 2 - j
        let (v, e) = if reverse {
            ((2 * n - 1 - j - rot % n) % n, (3 * n - 2 - j - rot % n) % n)
        } else {
            ((j + rot) % n, (j + rot) % n)
        };
        out.outline[j] = raw.outline[v];
        out.kinds[j] = raw.kinds[e];
        out.labels[j] = if raw.labels[e] < 0 {
            -1
        } else {
            raw.labels[e] * 7 + salt
        };
    }
    out
}

#[test]
fn the_split_does_not_depend_on_order_threads_or_how_the_outline_is_written() {
    let blocks = test_blocks();
    let exp = expected();
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(4)
        .build()
        .expect("a thread pool");
    for tp in BOX_PROFILES {
        let profile = tp.profile();
        let hash_of = |raw: &RawBlock, key: u64| {
            block_hash(&box_split(
                &raw.to_block(key).expect("a valid block"),
                &profile,
            ))
        };
        let want: Vec<u64> = exp
            .blocks
            .iter()
            .map(|(_, row)| row[tp as usize].hash)
            .collect();
        // cut twice, one block after another
        for _ in 0..2 {
            let serial: Vec<u64> = blocks.iter().map(|tb| hash_of(&tb.raw, tb.key)).collect();
            assert_eq!(serial, want, "{}", tp.name());
        }
        // on four threads, and on four threads in reverse order
        let threaded: Vec<u64> = pool.install(|| {
            blocks
                .par_iter()
                .map(|tb| hash_of(&tb.raw, tb.key))
                .collect()
        });
        assert_eq!(threaded, want, "{}", tp.name());
        let mut reversed: Vec<u64> = pool.install(|| {
            blocks
                .par_iter()
                .rev()
                .map(|tb| hash_of(&tb.raw, tb.key))
                .collect()
        });
        reversed.reverse();
        assert_eq!(reversed, want, "{}", tp.name());
        // the outline rotated, reversed and relabelled
        for (rot, reverse, salt) in [(1, false, 3), (usize::MAX, true, 11), (7, true, 5)] {
            let scrambled: Vec<u64> = pool.install(|| {
                blocks
                    .par_iter()
                    .map(|tb| {
                        let rot = if rot == usize::MAX {
                            tb.raw.outline.len() / 2
                        } else {
                            rot
                        };
                        hash_of(&rewritten(&tb.raw, rot, reverse, salt), tb.key)
                    })
                    .collect()
            });
            assert_eq!(scrambled, want, "{} rot {rot} reverse {reverse}", tp.name());
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The split tree (`docs/parcels.md` section 10.1).
// ---------------------------------------------------------------------------------------------

#[test]
fn the_tree_lists_every_piece_and_its_free_leaves_are_the_parcels() {
    let (mut nodes, mut leaves, mut tallest) = (0, 0, 0);
    for tb in test_blocks() {
        let block = tb.block().expect("a valid block");
        for tp in BOX_PROFILES {
            let profile = tp.profile();
            let split = box_split_tree(&block, &profile);
            assert_eq!(split.parcels, box_split(&block, &profile), "{}", tb.name);
            let tree = &split.tree;
            let mut children = vec![0u32; tree.len()];
            let mut tallest_child = vec![None::<u32>; tree.len()];
            let mut parcel_nodes = 0;
            for (i, node) in tree.iter().enumerate() {
                assert_eq!(node.polygon.iter().min(), node.polygon.first());
                if let Some(p) = node.parent {
                    // parents come first, and are no leaves
                    assert!((p as usize) < i && !tree[p as usize].leaf);
                    children[p as usize] += 1;
                    let t = &mut tallest_child[p as usize];
                    *t = Some(t.map_or(node.height, |h| h.max(node.height)));
                }
                // without built parcels every piece is free
                assert!(node.free);
                if let Some(k) = node.parcel {
                    assert!(node.leaf);
                    assert_eq!(split.parcels[k as usize].polygon, node.polygon);
                    parcel_nodes += 1;
                }
            }
            for (i, node) in tree.iter().enumerate() {
                assert_eq!(node.leaf, children[i] == 0);
                assert!(node.leaf || children[i] >= 2);
                assert_eq!(node.height, tallest_child[i].map_or(0, |h| h + 1));
                tallest = tallest.max(node.height);
            }
            assert_eq!(parcel_nodes, split.parcels.len());
            assert_eq!(
                split.stats.cuts as usize,
                tree.iter().filter(|n| !n.leaf).count()
            );
            nodes += tree.len();
            leaves += parcel_nodes;
        }
    }
    // the parcels of the three lists: 1,712 + 1,503 + 1,239
    assert_eq!(leaves, 4_454);
    assert!(
        nodes > leaves && tallest >= 4,
        "{nodes} nodes, height {tallest}"
    );
}

#[test]
fn a_node_taken_as_a_joined_plot_ends_its_branch_and_moves_no_other_parcel() {
    // every free node one cut above two parcels is built in turn, as a joined plot would be
    let (mut taken, mut blocks_used) = (0, 0);
    for tb in test_blocks().iter().step_by(3) {
        let plain = tb.block().expect("a valid block");
        let profile = Profile::SHOPS;
        let split = box_split_tree(&plain, &profile);
        let tree = &split.tree;
        let mut used = false;
        for (i, node) in tree.iter().enumerate() {
            if node.height != 1 || !node.free {
                continue;
            }
            let under: Vec<&TreeNode> =
                tree.iter().filter(|n| n.parent == Some(i as u32)).collect();
            if under.iter().any(|n| n.parcel.is_none()) {
                continue;
            }
            let joined = BuiltParcel {
                polygon: node.polygon.clone(),
            };
            let block = block_with(&tb.raw, tb.key, std::slice::from_ref(&joined));
            let again = box_split_tree(&block, &profile);
            assert_eq!(again.stats.built_leaves, 1, "{}", tb.name);
            let gone: BTreeSet<&Vec<Point>> = under.iter().map(|n| &n.polygon).collect();
            let others: Vec<&Parcel> = split
                .parcels
                .iter()
                .filter(|p| !gone.contains(&p.polygon))
                .collect();
            assert_eq!(
                others,
                again.parcels.iter().collect::<Vec<_>>(),
                "{}",
                tb.name
            );
            let listed = with_built(again.parcels.clone(), block.built());
            assert_eq!(
                both_checks(&block, &profile, &listed),
                Ok(()),
                "{}",
                tb.name
            );
            // the taken node is in the new tree as a leaf that is not free
            assert!(
                again
                    .tree
                    .iter()
                    .any(|n| n.polygon == node.polygon && n.leaf && !n.free)
            );
            taken += 1;
            used = true;
        }
        blocks_used += used as u32;
    }
    // every third test block, shops: 152 such nodes on 76 of the 100 blocks
    assert_eq!((taken, blocks_used), (152, 76));
}

#[test]
fn a_built_parcel_off_the_tree_goes_through_the_region_step_and_the_hole_step() {
    // a 120 x 80 m block with streets all round
    let outline = vec![[0, 0], [120_000, 0], [120_000, 80_000], [0, 80_000]];
    let input = |built: Vec<Vec<Point>>| BlockInput {
        corners: Vec::new(),
        key: 9,
        outline: outline.clone(),
        edge_kind: vec![EdgeKind::Street; 4],
        edge_side: vec![0, 1, 2, 3],
        sides: vec![
            StreetSide {
                start_key: 1,
                end_key: 2,
                dead_end: false,
                rim: None
            };
            4
        ],
        built: built
            .into_iter()
            .map(|polygon| BuiltParcel { polygon })
            .collect(),
    };
    let profile = Profile::CITY;
    // a building plot in the block's south-west corner that no cut of the tree made
    let corner = vec![[0, 0], [31_000, 0], [31_000, 27_000], [0, 27_000]];
    let block = Block::new(&input(vec![corner.clone()])).expect("a valid block");
    let split = box_split_tree(&block, &profile);
    assert!(
        split.stats.regions >= 1 && split.stats.built_leaves == 0,
        "{:?}",
        split.stats
    );
    assert!(!split.parcels.is_empty());
    let listed = with_built(split.parcels.clone(), block.built());
    assert_eq!(both_checks(&block, &profile, &listed), Ok(()));
    // a piece with the built parcel in it is in the tree and is not free
    assert!(split.tree.iter().any(|n| !n.free));
    // a plot in the middle of the block touches nothing: its region has a hole, and the
    // split's own cuts part it
    let island = vec![
        [50_000, 30_000],
        [70_000, 30_000],
        [70_000, 50_000],
        [50_000, 50_000],
    ];
    let block = Block::new(&input(vec![island])).expect("a valid block");
    let split = box_split_tree(&block, &profile);
    assert!(split.stats.regions >= 1, "{:?}", split.stats);
    assert!(split.parcels.len() >= 4);
    let listed = with_built(split.parcels.clone(), block.built());
    assert_eq!(both_checks(&block, &profile, &listed), Ok(()));
}

#[test]
fn a_hole_no_cut_can_part_goes_to_the_hole_step() {
    // a 40 x 40 m block with one street, along its bottom, and a 5 x 5 m built plot in its
    // middle. No cut passes: a cut across the street leaves one side under 24.71 m of
    // frontage, a cut along it leaves the rear without a street. So the region keeps its hole
    // and the hole step cuts through it; the two halves have 20 m of frontage each and are
    // left unbuilt.
    let island = vec![
        [17_500, 17_500],
        [22_500, 17_500],
        [22_500, 22_500],
        [17_500, 22_500],
    ];
    let block = Block::new(&BlockInput {
        corners: Vec::new(),
        key: 4,
        outline: vec![[0, 0], [40_000, 0], [40_000, 40_000], [0, 40_000]],
        edge_kind: vec![
            EdgeKind::Street,
            EdgeKind::Land,
            EdgeKind::Land,
            EdgeKind::Land,
        ],
        edge_side: vec![0, NO_SIDE, NO_SIDE, NO_SIDE],
        sides: vec![StreetSide {
            start_key: 1,
            end_key: 2,
            dead_end: false,
            rim: None,
        }],
        built: vec![BuiltParcel { polygon: island }],
    })
    .expect("a valid block");
    let split = box_split_tree(&block, &Profile::CITY);
    assert_eq!(
        split.stats,
        BoxStats {
            cuts: 0,
            unbuilt_roots: 2,
            dropped: 0,
            regions: 1,
            hole_steps: 1,
            built_leaves: 0,
            street_frames: 0,
            behind_overlays: 0,
            behind_taken: 0,
            // two pieces tried candidates, two and four of them, and none passed
            tested: 6,
            tried: [0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0],
        }
    );
    assert!(split.parcels.is_empty());
    // the block and its one region are the tree: two roots, the first not free
    assert_eq!(split.tree.len(), 2);
    assert!(!split.tree[0].free && split.tree[0].leaf && split.tree[0].parent.is_none());
    assert!(!split.tree[1].free && split.tree[1].parent.is_none());
    // without the plot the block is one parcel
    let mut empty = block.clone();
    empty.built.clear();
    assert_eq!(box_split(&empty, &Profile::CITY).len(), 1);
}
