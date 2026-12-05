// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the strips (`docs/parcels.md` section 13): the prototype's results on the test
//! blocks, both checks, the remainders of section 7.5, dead ends as the block states them and
//! determinism.

use super::mesh::{Mesh, NONE};
use super::skeleton::{SkeletonFault, skeleton};
use super::*;
use crate::simulation::parcels::box_split::box_split;
use crate::simulation::parcels::box_split::tests::{both_checks, rewritten};
use crate::simulation::parcels::fixtures::{RawBlock, TestProfile, expected, test_blocks};
use crate::simulation::parcels::hash::{block_hash, list_hash};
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
    // the prototype's own counters on these blocks, block by block equal when recorded
    assert_eq!(
        all,
        StripsStats {
            skeleton_failed: 0,
            grown_twice: 20,
            no_rear: 0,
            joins: 152,
            flat_rears: 259,
            last_resorts: 1,
            unbuilt: 110,
            not_polygon: 1,
            dropped: 5,
            recut: 25,
            lost: 0,
            regions: 0,
        }
    );
    assert_eq!((dead_end_parcels, box_pieces), DEAD_END_AND_BOX_PARCELS);
}

/// Parcels at a dead end and pieces of re-cut parcels among the 3,348 of the test blocks.
const DEAD_END_AND_BOX_PARCELS: (usize, usize) = (109, 50);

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
const FLAGGED_AND_DIFFERING: (u32, u32) = (50, 50);

#[test]
fn a_flagged_side_gives_parcels_with_drive_width_frontage() {
    // A 60 x 50 m block with a street along its bottom and a 9 m road end let into its top
    // edge: a notch 9 m wide and 12 m deep whose three edges are one street side.
    let outline = vec![
        [0, 0],
        [60_000, 0],
        [60_000, 50_000],
        [34_500, 50_000],
        [34_500, 38_000],
        [25_500, 38_000],
        [25_500, 50_000],
        [0, 50_000],
    ];
    let input = |dead_end: bool| BlockInput {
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
            },
            StreetSide {
                start_key: 21,
                end_key: 22,
                dead_end,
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
        assert_eq!(p.anchor, [34_500, 50_000]);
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
        key: 9,
        outline: vec![[0, 0], [w, 0], [w, h], [0, h]],
        edge_kind: vec![EdgeKind::Street; 4],
        edge_side: vec![0, 1, 2, 3],
        sides: (0..4)
            .map(|i| StreetSide {
                start_key: 100 + i,
                end_key: 200 + i,
                dead_end: false,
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
    let (outline_he, depth) = skeleton(&mut m, &square, &[true; 4], 40_000.0).expect("grows");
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
    let (outline_he, depth) = skeleton(&mut m, &square, &moves, 15_000.0).expect("grows");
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
        skeleton(&mut m, &spiked, &[true; 4], 40_000.0).err(),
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
