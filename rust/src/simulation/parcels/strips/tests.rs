// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the strips (`docs/parcels.md` section 13): the prototype's results on the test
//! blocks, both checks, the remainders of section 7.5, dead ends as the block states them and
//! determinism.

use super::mesh::{Mesh, NONE};
use super::skeleton::{SkeletonFault, skeleton};
use super::*;
use crate::simulation::parcels::box_split::box_split;
use crate::simulation::parcels::box_split::tests::{
    BOX_PROFILES, BUILT_CASES, BuiltExpected, both_checks, built_cases, generated_case, rewritten,
    with_built, write_case,
};
use crate::simulation::parcels::check::check_parcels;
use crate::simulation::parcels::fixtures::{
    RawBlock, TestProfile, expected, generated_key, test_blocks,
};
use crate::simulation::parcels::hash::{block_hash, list_hash};
use crate::simulation::parcels::slab_check;
use crate::simulation::parcels::split_block;
use crate::simulation::parcels::types::SplitMethod;
use rayon::prelude::*;

const HOUSES: Profile = Profile::HOUSES;

// A test block as the prototype cut it for the strips: normal form, the prototype's keys, its
// guessed dead ends.
pub(crate) fn houses_block(raw: &RawBlock, key: u64) -> Block {
    raw.to_block_with_guessed_dead_ends(key, &HOUSES)
        .expect("a valid block")
}

fn add(a: &mut StripsStats, b: &StripsStats) {
    a.skeleton_failed += b.skeleton_failed;
    a.grown_twice += b.grown_twice;
    a.no_rear += b.no_rear;
    a.joins += b.joins;
    a.flat_rears += b.flat_rears;
    a.last_resorts += b.last_resorts;
    a.unbuilt += b.unbuilt;
    a.not_polygon += b.not_polygon;
    a.dropped += b.dropped;
    a.recut += b.recut;
    a.lost += b.lost;
    a.regions += b.regions;
}

// ---------------------------------------------------------------------------------------------
// The prototype's results (`docs/parcels.md` section 13.1): every test block, the houses.
// ---------------------------------------------------------------------------------------------

#[test]
fn every_test_block_gives_the_prototypes_count_and_hash() {
    let exp = expected();
    let blocks = test_blocks();
    let tp = TestProfile::Houses;
    let mut differing: Vec<String> = Vec::new();
    let mut hashes = Vec::with_capacity(blocks.len());
    let (mut total, mut dead_end_parcels, mut box_pieces) = (0, 0, 0);
    let mut all = StripsStats::default();
    for (tb, (name, row)) in blocks.iter().zip(&exp.blocks) {
        assert_eq!(&tb.name, name);
        let block = houses_block(&tb.raw, tb.key);
        let (parcels, stats) = strips_with_stats(&block, &HOUSES);
        let hash = block_hash(&parcels);
        let want = row[tp as usize];
        if (parcels.len() as u32, hash) != (want.parcels, want.hash) {
            differing.push(format!(
                "{}: {} parcels {hash:016x}, the prototype {} parcels {:016x}",
                tb.name,
                parcels.len(),
                want.parcels,
                want.hash
            ));
        }
        if let Err(fault) = both_checks(&block, &HOUSES, &parcels) {
            differing.push(format!("{}: {fault}", tb.name));
        }
        // the one slice that fails as a polygon (section 7.5) is on this block
        assert_eq!(stats.not_polygon, (tb.name == "049_060_0127") as u32);
        total += parcels.len() as u32;
        dead_end_parcels += parcels
            .iter()
            .filter(|p| p.kind == ParcelKind::DeadEnd)
            .count();
        box_pieces += parcels.iter().filter(|p| p.kind == ParcelKind::Box).count();
        add(&mut all, &stats);
        hashes.push(hash);
    }
    assert!(
        differing.is_empty(),
        "{} differ: {differing:#?}",
        differing.len()
    );
    let list = exp.lists[tp as usize];
    assert_eq!((total, list_hash(hashes)), (list.parcels, list.hash));
    // the prototype's own counters on these blocks, block by block equal when recorded; the
    // flat rears are the port's since round S1 (fix A: 224 before, 153 of them on a shared wall)
    assert_eq!(
        all,
        StripsStats {
            skeleton_failed: 0,
            grown_twice: 36,
            no_rear: 0,
            joins: 286,
            flat_rears: 71,
            last_resorts: 0,
            unbuilt: 308,
            not_polygon: 1,
            dropped: 6,
            recut: 13,
            lost: 0,
            regions: 0,
            pieces: 0,
        }
    );
    assert_eq!((dead_end_parcels, box_pieces), DEAD_END_AND_BOX_PARCELS);
}

/// Parcels at a dead end and pieces of re-cut parcels among the 2,913 of the test blocks.
const DEAD_END_AND_BOX_PARCELS: (usize, usize) = (73, 26);

// ---------------------------------------------------------------------------------------------
// Dead ends: the split reads what the block says and guesses nothing.
// ---------------------------------------------------------------------------------------------

#[test]
fn a_dead_end_is_what_the_block_says_never_a_guess() {
    let (mut flagged_blocks, mut differing) = (0, 0);
    for tb in test_blocks() {
        // as stored: no side is flagged, so no parcel is at a dead end whatever the shape
        let plain = tb.block().expect("a valid block");
        assert!(plain.sides().iter().all(|s| !s.dead_end));
        let unflagged = strips(&plain, &HOUSES);
        assert!(
            unflagged.iter().all(|p| p.kind != ParcelKind::DeadEnd),
            "{}",
            tb.name
        );
        assert_eq!(
            both_checks(&plain, &HOUSES, &unflagged),
            Ok(()),
            "{}",
            tb.name
        );
        let guessed = houses_block(&tb.raw, tb.key);
        if guessed.sides().iter().any(|s| s.dead_end) {
            flagged_blocks += 1;
            differing += (strips(&guessed, &HOUSES) != unflagged) as u32;
        }
    }
    assert_eq!((flagged_blocks, differing), FLAGGED_AND_DIFFERING);
}

/// Test blocks on which the prototype's guess flags a side, and those of them whose parcels
/// differ from the unflagged block's.
const FLAGGED_AND_DIFFERING: (u32, u32) = (52, 44);

#[test]
fn a_flagged_side_gives_parcels_with_drive_width_frontage() {
    // A 60 x 60 m block with a street along its bottom and a 9 m road end let into its top
    // edge: a notch 9 m wide and 12 m deep whose three edges are one street side. (60 x 50 m
    // until round P7b: with that round's larger house rectangle such a block leaves the road end
    // no parcel.)
    let outline = vec![
        [0, 0],
        [60_000, 0],
        [60_000, 60_000],
        [34_500, 60_000],
        [34_500, 48_000],
        [25_500, 48_000],
        [25_500, 60_000],
        [0, 60_000],
    ];
    let input = |dead_end: bool| BlockInput {
        corners: Vec::new(),
        key: 5,
        outline: outline.clone(),
        edge_kind: vec![
            EdgeKind::Street,
            EdgeKind::Land,
            EdgeKind::Land,
            EdgeKind::Street,
            EdgeKind::Street,
            EdgeKind::Street,
            EdgeKind::Land,
            EdgeKind::Land,
        ],
        edge_side: vec![0, NO_SIDE, NO_SIDE, 1, 1, 1, NO_SIDE, NO_SIDE],
        sides: vec![
            StreetSide {
                start_key: 11,
                end_key: 12,
                dead_end: false,
                rim: None,
            },
            StreetSide {
                start_key: 21,
                end_key: 22,
                dead_end,
                rim: None,
            },
        ],
        built: Vec::new(),
    };
    let flagged = Block::new(&input(true)).expect("a valid block");
    let parcels = strips(&flagged, &HOUSES);
    assert_eq!(both_checks(&flagged, &HOUSES, &parcels), Ok(()));
    let at_dead_end: Vec<&Parcel> = parcels
        .iter()
        .filter(|p| p.kind == ParcelKind::DeadEnd)
        .collect();
    // the road end's 33 m of curb is halved: two parcels, each with the drive width or more
    assert_eq!(at_dead_end.len(), 2, "{parcels:#?}");
    for p in &at_dead_end {
        assert!(p.front_end - p.front_start >= HOUSES.drive_width);
        assert_eq!(p.anchor, [34_500, 60_000]);
    }
    // the same block without the flag: the same curb is ordinary frontage
    let plain = Block::new(&input(false)).expect("a valid block");
    let unflagged = strips(&plain, &HOUSES);
    assert!(unflagged.iter().all(|p| p.kind != ParcelKind::DeadEnd));
    assert_eq!(both_checks(&plain, &HOUSES, &unflagged), Ok(()));
    assert_ne!(parcels, unflagged);
}

// ---------------------------------------------------------------------------------------------
// Hand-made blocks.
// ---------------------------------------------------------------------------------------------

// A rectangle with a street on every edge, each edge a side of its own.
fn street_rectangle(w: i64, h: i64) -> Block {
    Block::new(&BlockInput {
        corners: Vec::new(),
        key: 9,
        outline: vec![[0, 0], [w, 0], [w, h], [0, h]],
        edge_kind: vec![EdgeKind::Street; 4],
        edge_side: vec![0, 1, 2, 3],
        sides: (0..4)
            .map(|i| StreetSide {
                start_key: 100 + i,
                end_key: 200 + i,
                dead_end: false,
                rim: None,
            })
            .collect(),
        built: Vec::new(),
    })
    .expect("a valid block")
}

#[test]
fn a_block_between_four_streets_is_two_rows_back_to_back() {
    // 200 x 80 m: each long street gets a row 40 m deep, and the rows meet on the middle line
    let block = street_rectangle(200_000, 80_000);
    let (parcels, stats) = strips_with_stats(&block, &HOUSES);
    assert_eq!(both_checks(&block, &HOUSES, &parcels), Ok(()));
    assert_eq!(stats.skeleton_failed, 0);
    assert!(parcels.len() >= 14, "{}", parcels.len());
    // every parcel starts with its curb: its first vertex is on the outline
    let on_outline = |p: Point| p[0] == 0 || p[0] == 200_000 || p[1] == 0 || p[1] == 80_000;
    assert!(parcels.iter().all(|p| on_outline(p.polygon[0])));
    // no parcel crosses the middle line
    for p in &parcels {
        let low = p.polygon.iter().all(|q| q[1] <= 40_000);
        let high = p.polygon.iter().all(|q| q[1] >= 40_000);
        assert!(low || high, "{:?}", p.polygon);
    }
    // all the land within 40 m of a street is in parcels here: the whole block
    let area: i128 = parcels.iter().map(|p| twice_area(&p.polygon)).sum();
    assert_eq!(area, 2 * 200_000 * 80_000);
}

#[test]
fn a_block_cut_by_its_profiles_method() {
    let block = street_rectangle(120_000, 80_000);
    assert_eq!(HOUSES.method, SplitMethod::Strips);
    assert_eq!(split_block(&block, &HOUSES), strips(&block, &HOUSES));
    let shops = Profile::SHOPS;
    assert_eq!(split_block(&block, &shops), box_split(&block, &shops));
    assert_ne!(split_block(&block, &HOUSES), split_block(&block, &shops));
}

#[test]
fn a_block_without_a_street_gets_no_parcels() {
    let block = Block::new(&BlockInput {
        corners: Vec::new(),
        key: 1,
        outline: vec![[0, 0], [50_000, 0], [50_000, 50_000], [0, 50_000]],
        edge_kind: vec![EdgeKind::Land; 4],
        edge_side: vec![NO_SIDE; 4],
        sides: Vec::new(),
        built: Vec::new(),
    })
    .expect("a valid block");
    assert_eq!(
        strips_with_stats(&block, &HOUSES),
        (Vec::new(), StripsStats::default())
    );
}

#[test]
fn the_skeleton_of_a_square_meets_at_its_centre() {
    // four moving edges of a 40 m square meet at its centre after 20 m
    let square = [[0, 0], [40_000, 0], [40_000, 40_000], [0, 40_000]];
    let mut m = Mesh::default();
    let (outline_he, depth) = skeleton(&mut m, &square, &[true; 4], &[], 40_000.0).expect("grows");
    assert_eq!(depth, vec![20_000.0; 4]);
    let mut poly = Vec::new();
    for (e, &h) in outline_he.iter().enumerate() {
        // each face is a triangle: its edge and the centre
        assert!(m.cycle_poly(h, &square, &mut poly));
        assert_eq!(poly, vec![square[e], square[(e + 1) % 4], [20_000, 20_000]]);
    }
    // with one moving edge the face is the strip up to the growth limit; the land beyond is
    // a face of no edge
    let mut m = Mesh::default();
    let moves = [true, false, false, false];
    let (outline_he, depth) = skeleton(&mut m, &square, &moves, &[], 15_000.0).expect("grows");
    assert_eq!(depth[0], 15_000.0);
    assert!(m.cycle_poly(outline_he[0], &square, &mut poly));
    assert_eq!(
        poly,
        vec![[0, 0], [40_000, 0], [40_000, 15_000], [0, 15_000]]
    );
    assert!((0..m.len()).any(|h| m.face[h] == NONE));
    // an edge without length fails the growth
    let mut m = Mesh::default();
    let spiked = [[0, 0], [40_000, 0], [40_000, 0], [0, 40_000]];
    assert_eq!(
        skeleton(&mut m, &spiked, &[true; 4], &[], 40_000.0).err(),
        Some(SkeletonFault::EdgeWithoutLength)
    );
}

// ---------------------------------------------------------------------------------------------
// Determinism (`docs/parcels.md` section 13, item 6).
// ---------------------------------------------------------------------------------------------

#[test]
fn the_strips_do_not_depend_on_order_threads_or_how_the_outline_is_written() {
    let blocks = test_blocks();
    let exp = expected();
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(4)
        .build()
        .expect("a thread pool");
    let hash_of = |raw: &RawBlock, key: u64| block_hash(&strips(&houses_block(raw, key), &HOUSES));
    let want: Vec<u64> = exp
        .blocks
        .iter()
        .map(|(_, row)| row[TestProfile::Houses as usize].hash)
        .collect();
    // cut twice, one block after another
    for _ in 0..2 {
        let serial: Vec<u64> = blocks.iter().map(|tb| hash_of(&tb.raw, tb.key)).collect();
        assert_eq!(serial, want);
    }
    // on four threads, and on four threads in reverse order
    let threaded: Vec<u64> = pool.install(|| {
        blocks
            .par_iter()
            .map(|tb| hash_of(&tb.raw, tb.key))
            .collect()
    });
    assert_eq!(threaded, want);
    let mut reversed: Vec<u64> = pool.install(|| {
        blocks
            .par_iter()
            .rev()
            .map(|tb| hash_of(&tb.raw, tb.key))
            .collect()
    });
    reversed.reverse();
    assert_eq!(reversed, want);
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
        assert_eq!(scrambled, want, "rot {rot} reverse {reverse}");
    }
}

// ---------------------------------------------------------------------------------------------
// Built parcels (`docs/parcels.md` sections 9.1 and 13, item 7): a third of each block's
// parcels built, then each edit of the generator. The prototype's results on the same cases
// are stored in `expected_built_strips.txt`.
// ---------------------------------------------------------------------------------------------

// A block as the prototype cut it for the strips, with built parcels put in.
fn houses_block_with(raw: &RawBlock, key: u64, built: &[BuiltParcel]) -> Block {
    let mut block = houses_block(raw, key);
    block.built = built.to_vec();
    block
}

// `expected_built_strips.txt`: per block, in the order of `blocks.txt`, for each built case
// "parcels hash built", or "-" for a case that does not exist.
fn expected_built_strips() -> Vec<(String, [Option<BuiltExpected>; 3])> {
    let text = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/parcels/expected_built_strips.txt"
    ));
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|line| {
            let mut tokens = line.split_whitespace();
            let name = tokens.next().expect("a block name").to_string();
            let mut row = [None; 3];
            for cell in row.iter_mut() {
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
}

#[test]
fn built_parcels_stay_and_every_built_case_gives_the_prototypes_result() {
    let blocks = test_blocks();
    let stored = expected_built_strips();
    assert_eq!(stored.len(), blocks.len());
    let tp = TestProfile::Houses;
    let mut faults: Vec<String> = Vec::new();
    // cases, built parcels carried, free parcels, other parcels of the "kept" cases, parcels
    // of the free cut kept in an edited case, parcels given up, regions cut, parcels given up
    // though they share no built land
    let mut counts = [0u32; 8];
    // the cases the amendment changes, the regions it takes whole in them, and their free
    // parcels with it and without it
    let mut amendment = [0u32; 4];
    for (index, tb) in blocks.iter().enumerate() {
        assert_eq!(stored[index].0, tb.name);
        let free = strips(&houses_block(&tb.raw, tb.key), &HOUSES);
        let cases = built_cases(index, tb, tp, &free);
        for (c, case) in cases.iter().enumerate() {
            let label = format!("{} {}", tb.name, BUILT_CASES[c]);
            let want = stored[index].1[c];
            let Some(case) = case else {
                assert_eq!(want, None, "{label}");
                continue;
            };
            let block = houses_block_with(&case.raw, tb.key, &case.built);
            // the prototype's result is the strips' before the amendment of section 9.1 step 5
            // (2026-12-12); with it a region that is one piece of one parcel of the free cut is
            // that parcel, and the case passes both checks all the same
            let (after, stats) = super::without_amendment(|| strips_with_stats(&block, &HOUSES));
            let (amended, amended_stats) = strips_with_stats(&block, &HOUSES);
            if amended != after {
                amendment[0] += 1;
                amendment[1] += amended_stats.pieces;
                amendment[2] += amended.len() as u32;
                amendment[3] += after.len() as u32;
                let listed = with_built(amended.clone(), block.built());
                if let Err(fault) = both_checks(&block, &HOUSES, &listed) {
                    faults.push(format!("{label}, amended: {fault}"));
                }
            }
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
            if let Err(fault) = both_checks(&block, &HOUSES, &listed) {
                faults.push(format!("{label}: {fault}"));
            }
            // every parcel that section 9.1 keeps is byte for byte the parcel of the cut with
            // no built parcel: the kept ones lead the output, in the free cut's order
            let mut plain = block.clone();
            plain.built.clear();
            let before = strips(&plain, &HOUSES);
            let kept = before.len() - stats.lost as usize;
            let shares_built = |p: &Parcel| {
                case.built
                    .iter()
                    .any(|b| polygons_overlap(&p.polygon, &b.polygon))
            };
            let mut k = 0;
            for p in &before {
                if k < kept && after[k] == *p {
                    k += 1;
                    if shares_built(p) {
                        faults.push(format!("{label}: a parcel on built land was kept"));
                    }
                } else if !shares_built(p) {
                    // given up by step 3 of section 9.1: its lost neighbour would leave a
                    // strip of frontage under `W` beside a built parcel
                    counts[7] += 1;
                }
            }
            if k != kept {
                faults.push(format!(
                    "{label}: {k} of {kept} kept parcels are as they were"
                ));
            }
            counts[0] += 1;
            counts[1] += case.built.len() as u32;
            counts[2] += after.len() as u32;
            counts[4] += if c == 0 { 0 } else { kept as u32 };
            counts[5] += stats.lost;
            counts[6] += stats.regions;
            if c == 0 {
                // nothing else changed: every other parcel is the polygon it was, and nothing
                // new appears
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
    assert!(faults.is_empty(), "{} faults: {faults:#?}", faults.len());
    assert_eq!(counts, BUILT_COUNTS);
    assert_eq!(amendment, AMENDED_BUILT_CASES);
}

/// The built cases the amendment of section 9.1 step 5 changes (round UN3, 2026-12-12), the
/// regions it takes whole as one parcel in them, and their free parcels with the amendment and
/// before it.
const AMENDED_BUILT_CASES: [u32; 4] = [16, 17, 79, 79];

/// Cases, built parcels carried, free parcels, other parcels of the "kept" cases, parcels of
/// the free cut kept in the edited cases, parcels given up, regions cut and parcels given up
/// though they share no built land (section 9.1, step 3) over the test blocks, as recorded
/// with the prototype's results.
const BUILT_COUNTS: [u32; 8] = [881, 2_848, 5_742, 1_942, 3_268, 3_321, 413, 114];

// Writes the built cases of the test blocks for the prototype. Its `hash` command on the
// fixtures made from them gives `expected_built_strips.txt`.
#[test]
#[ignore = "writes the built cases to the file named by PARCEL_CASES_OUT, for the prototype"]
fn write_the_built_cases_for_the_prototype() {
    let path = std::env::var("PARCEL_CASES_OUT").expect("PARCEL_CASES_OUT names the file");
    let mut text = String::new();
    for (index, tb) in test_blocks().iter().enumerate() {
        let free = strips(&houses_block(&tb.raw, tb.key), &HOUSES);
        let cases = built_cases(index, tb, TestProfile::Houses, &free);
        for (c, case) in cases.iter().enumerate() {
            let Some(case) = case else { continue };
            let head = format_args!("{index} {} houses {}", tb.name, BUILT_CASES[c]);
            write_case(&mut text, head, &case.raw, &case.built);
        }
    }
    std::fs::write(path, text).expect("the file can be written");
}

// Section 13, item 7: a block cut by one method, a third of its parcels built, then cut by the
// other method, as when a block's majority paint changes (`docs/parcels.md` section 2).
#[test]
fn parcels_built_by_one_method_stand_in_a_block_cut_by_the_other() {
    let hashed_third = |parcels: &[Parcel], key: u64| -> Vec<BuiltParcel> {
        parcels
            .iter()
            .enumerate()
            .filter(|(i, _)| mix(key ^ *i as u64).is_multiple_of(3))
            .map(|(_, p)| BuiltParcel {
                polygon: p.polygon.clone(),
            })
            .collect()
    };
    // cuts, built parcels, free parcels; then parcels given up, regions cut and regions taken
    // whole (strips only)
    let mut box_in_strips = [0u32; 6];
    let mut strips_in_box = [0u32; 3];
    for tb in test_blocks().iter().step_by(2) {
        let plain = tb.block().expect("a valid block");
        // box-split parcels built, the block then cut by the strips
        for tp in BOX_PROFILES {
            let built = hashed_third(&box_split(&plain, &tp.profile()), tb.key);
            let block = houses_block_with(&tb.raw, tb.key, &built);
            let (free, stats) = strips_with_stats(&block, &HOUSES);
            let listed = with_built(free.clone(), block.built());
            assert_eq!(
                both_checks(&block, &HOUSES, &listed),
                Ok(()),
                "{} {} built, strips",
                tb.name,
                tp.name()
            );
            box_in_strips[0] += 1;
            box_in_strips[1] += built.len() as u32;
            box_in_strips[2] += free.len() as u32;
            box_in_strips[3] += stats.lost;
            box_in_strips[4] += stats.regions;
            box_in_strips[5] += stats.pieces;
        }
        // strips parcels built, the block then cut by the box split
        let built = hashed_third(&strips(&houses_block(&tb.raw, tb.key), &HOUSES), tb.key);
        let mut block = plain.clone();
        block.built = built.clone();
        for tp in BOX_PROFILES {
            let profile = tp.profile();
            let free = box_split(&block, &profile);
            let listed = with_built(free.clone(), block.built());
            assert_eq!(
                both_checks(&block, &profile, &listed),
                Ok(()),
                "{} strips built, {}",
                tb.name,
                tp.name()
            );
            strips_in_box[0] += 1;
            strips_in_box[1] += built.len() as u32;
            strips_in_box[2] += free.len() as u32;
        }
    }
    assert_eq!((box_in_strips, strips_in_box), MIXED_COUNTS);
}

/// Every second test block, each box profile: cuts, built parcels, free parcels, parcels given
/// up, regions cut and regions taken whole (the amendment of section 9.1 step 5) with box-split
/// parcels built and the strips cutting; cuts, built parcels and free parcels the other way
/// round. Before the amendment (round UN3, 2026-12-12): 2,825 free parcels and 400 regions cut.
const MIXED_COUNTS: ([u32; 6], [u32; 3]) =
    ([450, 673, 2_828, 2_200, 390, 10], [450, 1_368, 1_296]);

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
    // cuts in which a skeleton failed, cuts with a side flagged as a dead end, parcels at a
    // dead end, parcels given up round built parcels, regions cut, parcels dropped at the
    // output, large parcels cut again
    skeleton_failed: u64,
    flagged: u64,
    dead_end_parcels: u64,
    lost: u64,
    regions: u64,
    dropped: u64,
    recut: u64,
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
        self.skeleton_failed += o.skeleton_failed;
        self.flagged += o.flagged;
        self.dead_end_parcels += o.dead_end_parcels;
        self.lost += o.lost;
        self.regions += o.regions;
        self.dropped += o.dropped;
        self.recut += o.recut;
        self
    }
}

// One generated case with every cut put through both checks. The blocks are prepared as the
// prototype's were (its guessed dead ends), so both flagged and plain sides are cut.
fn sweep_case(seed: u64, case: u64) -> SweepCounts {
    let mut t = SweepCounts {
        cases: 1,
        ..SweepCounts::default()
    };
    let carried = generated_case(seed, case, |raw, built, _| {
        let block = houses_block_with(raw, generated_key(), built);
        let (free, stats) = strips_with_stats(&block, &HOUSES);
        let listed = with_built(free.clone(), block.built());
        let v = check_parcels(&block, &HOUSES, &listed);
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
        t.skeleton_failed += (stats.skeleton_failed > 0) as u64;
        t.flagged += block.sides().iter().any(|s| s.dead_end) as u64;
        t.dead_end_parcels += free
            .iter()
            .filter(|p| p.kind == ParcelKind::DeadEnd)
            .count() as u64;
        t.lost += stats.lost as u64;
        t.regions += stats.regions as u64;
        t.dropped += stats.dropped as u64;
        t.recut += stats.recut as u64;
        free
    });
    match carried {
        Some(built) => t.built += built as u64,
        None => t.skipped = 1,
    }
    t
}

// `cases` generated cases of one seed, on every core.
fn sweep(seed: u64, cases: u64) -> SweepCounts {
    (0..cases)
        .into_par_iter()
        .map(|case| sweep_case(seed, case))
        .reduce(SweepCounts::default, SweepCounts::add)
}

#[test]
fn generated_blocks_pass_both_checks_free_built_and_edited() {
    let all = sweep(401, 500);
    assert_eq!(
        (all.checker_faults, all.slab_faults, all.built_pairs),
        (0, 0, 0),
        "{all:?}"
    );
    assert_eq!(all.cases, 500);
    assert!(
        all.cuts > 800 && all.parcels > 8_000 && all.built > 1_000,
        "{all:?}"
    );
    // the free cut was kept round built parcels and regions were cut again
    assert!(all.lost > 500 && all.regions > 100, "{all:?}");
}

/// The full sweep: 100,000 cases for each of the seeds 411 to 413. Recorded 2026-12-06 in
/// `docs/parcels.md` section 13.3.
#[test]
#[ignore = "long sweep (minutes in release); run by hand when the strips change"]
fn generated_sweep_full() {
    let mut all = SweepCounts::default();
    for seed in 411..414 {
        let one = sweep(seed, 100_000);
        eprintln!("seed {seed}: {one:?}");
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

/// The full sweep's counts, as recorded: on the houses' rectangle of 18 x 22 m since round P7c
/// (2026-12-09; the counts of 14 x 18 m were 573,875 cuts and 9,065,561 parcels).
const SWEEP_FULL: SweepCounts = SweepCounts {
    cases: 300_000,
    skipped: 2_777,
    cuts: 567_550,
    parcels: 8_152_506,
    built: 1_584_087,
    checker_faults: 0,
    slab_faults: 0,
    built_pairs: 0,
    skeleton_failed: 0,
    flagged: 756,
    dead_end_parcels: 75,
    lost: 1_828_678,
    regions: 145_200,
    dropped: 37_482,
    recut: 17_110,
};

// Writes generated cases for the prototype, in the form of `write_case`, and beside them (the
// same path with ".port") this split's parcel count and hash for each. The comparison with the
// prototype's `hash` output is recorded in `docs/parcels.md` section 13.3.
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
    for case in 0..count {
        generated_case(seed, case, |raw, built, letter| {
            let block = houses_block_with(raw, generated_key(), built);
            let free = strips(&block, &HOUSES);
            let head = format_args!("{case} g{seed} houses {letter}");
            write_case(&mut text, head, raw, built);
            let hash = block_hash(&with_built(free.clone(), block.built()));
            let _ = writeln!(
                port,
                "{case} g{seed} houses {letter} {} {hash:016x}",
                free.len()
            );
            free
        });
    }
    std::fs::write(format!("{path}.port"), port).expect("the file can be written");
    std::fs::write(path, text).expect("the file can be written");
}

/// The walls of the strips' first growth on `block` under `profile`, for the review of
/// 2026-12-09 (`docs/parcels.md` 20.24, round Q1): each wall once, its two ends in the block's
/// millimetres and the outline edges whose faces lie on either side of it (`NONE` for none).
/// Every street edge moves, and every run of curb returns beside one, as `rows::cut_rows`
/// grows the skeleton before any shallow stretch gives up. A probe's reader only.
pub(in crate::simulation::parcels) fn skeleton_walls(
    block: &Block,
    profile: &Profile,
) -> Vec<([f64; 2], [f64; 2], usize, usize)> {
    use super::mesh::{K_ARC, to_f64};
    let pts = block.outline();
    let n = pts.len();
    let kinds = block.edge_kinds();
    let moves: Vec<bool> = (0..n)
        .map(|j| match kinds[j] {
            EdgeKind::Street => true,
            EdgeKind::CurbReturn => {
                // a run of curb returns moves when a street edge stands at either end of it
                let mut a = j;
                while kinds[a] == EdgeKind::CurbReturn && (a + n - 1) % n != j {
                    a = (a + n - 1) % n;
                }
                let mut b = j;
                while kinds[b] == EdgeKind::CurbReturn && (b + 1) % n != j {
                    b = (b + 1) % n;
                }
                kinds[a] == EdgeKind::Street || kinds[b] == EdgeKind::Street
            }
            EdgeKind::Land => false,
        })
        .collect();
    let mut m = Mesh::with_room(3 * n + 32, 8 * n + 64);
    if skeleton(&mut m, pts, &moves, &[], to_f64(profile.depth)).is_err() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for h in 0..m.from.len() {
        if m.kind[h] != K_ARC || m.dead[h] {
            continue;
        }
        let t = m.twin[h];
        if t != NONE && t < h {
            continue;
        }
        let other = if t == NONE { NONE } else { m.face[t] };
        out.push((
            m.pos[m.find(m.from[h])],
            m.pos[m.find(m.to[h])],
            m.face[h],
            other,
        ));
    }
    out
}

// Round P80-L4 (`PARCEL-80`, rule 4 of design P80-D): a live outer street corner is a boundary
// of its side, as a built parcel's corner of no width.

// Twice the area of each parcel, and twice their sum.
fn twice_areas_of(parcels: &[Parcel]) -> (Vec<i128>, i128) {
    let each: Vec<i128> = parcels.iter().map(|p| twice_area(&p.polygon)).collect();
    let sum = each.iter().sum();
    (each, sum)
}

/// The two parcels at each live mark of `block` (`PARCEL-80`, rule 4), as indices into
/// `parcels`: the one before the corner point, then the one after. Asserts the rule on each:
/// the corner point is a vertex of exactly two parcels, the first holds the rounding from its
/// first vertex to the corner point, the second from the corner point to its last vertex, and
/// no parcel holds both ends of the rounding (none runs round the corner).
pub(in crate::simulation::parcels) fn fan_pieces(
    block: &Block,
    parcels: &[Parcel],
    profile: &Profile,
) -> Vec<[usize; 2]> {
    use crate::simulation::parcels::corner_cut::live_marks;
    let pts = block.outline();
    let n = pts.len();
    let given: Vec<(u32, u32)> = block.corners().iter().map(|&[f, l]| (f, l)).collect();
    let holds = |i: usize, v: usize| parcels[i].polygon.contains(&pts[v]);
    let run = |from: usize, to: usize| {
        let mut out = vec![from];
        let mut v = from;
        while v != to {
            v = (v + 1) % n;
            out.push(v);
        }
        out
    };
    let mut out = Vec::new();
    for m in live_marks(block, &given, profile.rect_width) {
        let (f, a, l) = (m.first as usize, m.at as usize, m.last as usize);
        let at: Vec<usize> = (0..parcels.len()).filter(|&i| holds(i, a)).collect();
        assert_eq!(at.len(), 2, "two parcels meet at the corner point {:?}", pts[a]);
        let before = run(f, a);
        let (b, c) = if before.iter().all(|&v| holds(at[0], v)) {
            (at[0], at[1])
        } else {
            (at[1], at[0])
        };
        assert!(before.iter().all(|&v| holds(b, v)), "the rounding up to the corner point");
        assert!(run(a, l).iter().all(|&v| holds(c, v)), "the rounding from the corner point");
        assert!(
            !(0..parcels.len()).any(|i| holds(i, f) && holds(i, l)),
            "no parcel runs round the corner at {:?}",
            pts[a]
        );
        out.push([b, c]);
    }
    out
}

#[test]
fn a_mark_parts_the_frontage_and_the_fan() {
    use crate::simulation::parcels::corner_cut::tests::{S, wrap};
    use crate::simulation::parcels::land_use::LandUse;
    let houses = LandUse::ResidentialLow.profile_in_force();
    let mut got = Vec::new();
    for turn in [130.0, 90.0, 50.0] {
        let (mut input, roundings) = wrap(&[(140.0, S), (140.0, S)], &[turn], false);
        let plain = Block::new(&input).expect("a valid block");
        input.corners = roundings.clone();
        let marked = Block::new(&input).expect("a valid block");
        let (before, after) = (strips(&plain, &houses), strips(&marked, &houses));
        // before the mark: one parcel holds the whole rounding
        let [f, l] = roundings[0];
        assert!(before.iter().any(|p| p.polygon.contains(&f) && p.polygon.contains(&l)));
        // with it: two parcels share the fan, and the cut is clean
        let pair = fan_pieces(&marked, &after, &houses);
        assert_eq!(pair.len(), 1, "{turn} degrees: one live mark");
        assert_eq!(check_parcels(&marked, &houses, &after).total(), 0);
        let (was, land_was) = twice_areas_of(&before);
        let (now, land) = twice_areas_of(&after);
        got.push((
            turn as i64,
            (before.len(), was.iter().copied().max().unwrap(), land_was),
            (after.len(), now[pair[0][0]], now[pair[0][1]], land),
        ));
    }
    // twice the m2: (turn, (parcels, greatest, land) unmarked, (parcels, the corner's two
    // pieces, land) marked). 130 degrees: 3,049.0 to 2,022.9 and 2,038.2 m2, the land the same
    // but for 0.02 m2 of the slanted side line's rounding; 90 degrees: 2,350.5 to 1,563.1 and
    // 1,843.0, the land the same; 50 degrees: 1,652.1 to 1,190.5 and 1,238.4 (the design's
    // prototype: 3,049 to 2,023 + 2,038; 2,351 to 1,563 + 1,843; 1,652 to 1,190 + 1,238). The
    // 50 degree corner's strips hold 114.6 m2 less land (12,072.9 to 11,958.3 m2; the design's
    // 114.5): the two pieces' rears now bulge by under 3 m and step 12 (flat rears) cuts them
    // straight; the land beyond is the fixture's land past the profile's depth, in no strip's
    // claim. Where the rear meets another row step 12 does not cut.
    let want = [
        (130, (12, 6_097_947_192, 26_939_682_787), (12, 4_045_795_708, 4_076_401_983, 26_939_633_702)),
        (90, (12, 4_701_080_980, 25_542_920_980), (12, 3_126_180_490, 3_685_940_490, 25_542_920_980)),
        (50, (12, 3_304_224_887, 24_145_858_165), (12, 2_380_946_226, 2_476_728_842, 23_916_632_288)),
    ];
    assert_eq!(got, want);

    // a mark that is not live (a stub of 15 m after the rounding) changes nothing: byte for byte
    let legs = [(140.0, S), (15.0, S), (100.0, false)];
    let (mut input, roundings) = wrap(&legs, &[90.0, 0.0], false);
    let plain = Block::new(&input).expect("a valid block");
    input.corners = roundings;
    let marked = Block::new(&input).expect("a valid block");
    assert_eq!(marked.corners().len(), 1);
    assert!(fan_pieces(&marked, &[], &houses).is_empty());
    assert_eq!(strips(&marked, &houses), strips(&plain, &houses));
}
