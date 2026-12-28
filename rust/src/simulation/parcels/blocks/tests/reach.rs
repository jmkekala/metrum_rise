// SPDX-License-Identifier: GPL-3.0-or-later

//! The reach rule (`docs/parcels.md` section 3.10, round C2): what the box split is given for a
//! deep closed block, by coordinates on hand-made blocks, on every block of the layouts, with
//! built parcels, and under edits.

use super::super::super::check::check_parcels;
use super::super::super::geom::{Place, inside_land, point_in_polygon, polygons_overlap};
use super::super::super::hash::block_hash;
use super::super::super::slab_check;
use super::super::super::split_block;
use super::super::super::types::{
    BlockInput, BuiltParcel, Parcel, Profile, StreetSide,
};
use super::super::lattice;
use crate::simulation::parcels::fixtures::RECORDED_INDUSTRY;
use super::super::reach::{ReachCounters, roots_of, split_input, split_road_block};
use super::holes_fixtures::{FOUR_STREETS_ROADS, assert_order_free, layout_of, square_block};
use super::split_fixtures::{BOX_PROFILES, split_layouts};
use super::*;
use std::borrow::Cow;
use super::reach_fixtures::{
    THIN, best_us, check_roots, deepest, depth_of, game_block_sets, record_reach,
};

// The one closed block of a layout.
fn the_closed_block(blocks: &RoadBlocks) -> RoadBlock {
    let closed = closed_blocks(blocks);
    assert_eq!(closed.len(), 1);
    closed[0].clone()
}

// The square block of `side` metres (section 3.9's four streets drawn larger), with `change`
// applied to its nodes and roads before they are laid out.
fn square(
    side: f32,
    change: impl FnOnce(&mut Vec<(u32, f32, f32)>, &mut Vec<(u32, u32)>),
) -> Layout {
    let (mut nodes, mut roads) = square_block(side);
    change(&mut nodes, &mut roads);
    layout_of(&nodes, &roads, false)
}

// Whether the world point `(x, z)` in metres lies strictly inside one of `roots`.
fn in_roots(roots: &[RoadBlock], x: f64, z: f64) -> bool {
    roots.iter().any(|root| {
        let p = [lattice(x) - root.origin[0], lattice(z) - root.origin[1]];
        point_in_polygon(&root.input.outline, p) == Place::Inside
    })
}

// The parcels `profile` cuts from the blocks `split_input` gives for `block`, put through both
// checks; returns them in the block's frame.
fn cut_and_checked(block: &RoadBlock, profile: &Profile) -> Vec<Parcel> {
    let mut all = Vec::new();
    for given in split_input(block, profile).iter() {
        let b = Block::new(&given.input).expect("the split accepts the block");
        let parcels = split_block(&b, profile);
        let v = check_parcels(&b, profile, &parcels);
        assert_eq!(v.total(), 0, "{v:?}");
        let s = slab_check::check_block(b.outline(), parcels.iter().map(|p| &p.polygon[..]));
        assert_eq!((s.overlapping_pairs, s.outside, s.invalid), (0, 0, 0));
        all.extend(parcels);
    }
    assert_eq!(all, split_road_block(block, profile));
    all
}

// Bar C2-1: a block of 100 m (90 m between its curbs) is given as it is, the same bytes, and
// makes no overlay.
#[test]
fn a_block_of_100_m_is_given_whole_without_an_overlay() {
    let block = the_closed_block(&square(100.0, |_, _| {}).blocks());
    assert_eq!(kinds(&block), "c4 s1 c4 s1 c4 s1 c4 s1");
    let mut counters = ReachCounters::default();
    assert_eq!(roots_of(&block, THIN, &mut counters), None);
    assert_eq!(
        counters,
        ReachCounters {
            early_exits: 1,
            ..ReachCounters::default()
        }
    );
    for (_, profile) in BOX_PROFILES {
        let given = split_input(&block, &profile);
        assert!(matches!(given, Cow::Borrowed(_)));
        assert!(std::ptr::eq(&given[0], &block));
        let whole = split_block(&Block::new(&block.input).unwrap(), &profile);
        assert_eq!(
            block_hash(&cut_and_checked(&block, &profile)),
            block_hash(&whole)
        );
    }
}

// Bar C2-1: a block of 400 m gives one root round a core out of reach, cut in two through the
// core (section 3.6), and no parcel deeper than the reach.
#[test]
fn a_block_of_400_m_gives_roots_that_reach_60_5_m_from_every_street() {
    let block = the_closed_block(&square(400.0, |_, _| {}).blocks());
    let mut counters = ReachCounters::default();
    let roots = roots_of(&block, THIN, &mut counters).expect("a deep block is trimmed");
    assert_eq!(
        counters,
        ReachCounters {
            trimmed: 1,
            roots: 2,
            overlays: 1,
            ..ReachCounters::default()
        }
    );
    check_roots(&block, &roots);
    // the curbs are 5 m from the roads' lines: the reach ends 65.5 m from them, the core
    // between 65.5 and 334.5 m is in no root
    for (x, z, inside) in [
        (150.0, 30.0, true),
        (150.0, 65.4, true),
        (150.0, 65.6, false),
        (30.0, 200.0, true),
        (334.6, 200.0, true),
        (150.0, 370.0, true),
        (150.0, 200.0, false),
        (100.0, 100.0, false),
    ] {
        assert_eq!(in_roots(&roots, x, z), inside, "({x}, {z})");
    }
    for root in &roots {
        for &v in &root.input.outline {
            assert!(depth_of(&block, v) <= 60_501.0, "{v:?}");
        }
        assert_eq!(root.input.sides.len(), 3, "{}", kinds(root));
    }
    // the cut through the core is the line of constant x through its middle
    let xs: Vec<i64> = roots.iter().map(|r| r.input.outline[0][0]).collect();
    assert_eq!(xs, [5_000, 200_000]);

    // per box profile: parcels and the deepest of them, before (the block whole) and after
    let whole = Block::new(&block.input).unwrap();
    let got: Vec<(usize, i64, usize, i64)> = BOX_PROFILES
        .iter()
        .map(|(_, profile)| {
            let before = split_block(&whole, profile);
            let after = cut_and_checked(&block, profile);
            let depth = |parcels: &[Parcel]| (deepest(&block, parcels) / 1000.0).round() as i64;
            assert!(deepest(&block, &after) <= 60_501.0);
            (before.len(), depth(&before), after.len(), depth(&after))
        })
        .collect();
    // city, industry, shops: parcels 171 m deep before, at most the reach after
    assert_eq!(
        got,
        [(34, 171, 34, 61), (41, 171, 36, 61), (31, 171, 34, 61)]
    );
}

// Bar C2-1: a deep block with a dead-end road inside it: the reach goes round the road and its
// cap (a dead-end side), and the rest of the core stays out.
#[test]
fn a_deep_block_with_a_dead_end_road_reaches_round_the_road() {
    let block = the_closed_block(
        &square(400.0, |nodes, roads| {
            nodes.extend([(40, 200.0, 0.0), (41, 200.0, 150.0)]);
            let south = roads.iter().position(|&r| r == (10, 11)).unwrap();
            roads.remove(south);
            roads.extend([(10, 40), (40, 11), (40, 41)]);
        })
        .blocks(),
    );
    assert!(block.input.sides.iter().any(|s| s.dead_end));
    let mut counters = ReachCounters::default();
    let roots = roots_of(&block, THIN, &mut counters).expect("trimmed");
    check_roots(&block, &roots);
    assert!(
        roots
            .iter()
            .any(|r| r.input.sides.iter().any(|s| s.dead_end))
    );
    for (x, z, inside) in [
        (260.0, 100.0, true),
        (140.0, 100.0, true),
        (201.0, 210.0, true),
        (201.0, 225.0, false),
        (300.0, 300.0, false),
        (100.0, 300.0, false),
    ] {
        assert_eq!(in_roots(&roots, x, z), inside, "({x}, {z})");
    }
    for (_, profile) in BOX_PROFILES {
        assert!(deepest(&block, &cut_and_checked(&block, &profile)) <= 60_501.0);
    }
}

// Bar C2-1: a deep block one of whose sides is no street (the north road takes no buildings):
// no reach from that side. Its corners are curb returns beside a land edge, cut to their one
// street's strip, each by an overlay of its own.
#[test]
fn a_side_that_is_no_street_gives_no_reach() {
    let mut l = square(400.0, |_, _| {});
    let north = FOUR_STREETS_ROADS
        .iter()
        .position(|&r| r == (13, 14))
        .unwrap();
    l.graph.edge_mut(north).no_building_spawn = true;
    let block = the_closed_block(&l.blocks());
    assert_eq!(block.input.sides.len(), 3, "{}", kinds(&block));
    let mut counters = ReachCounters::default();
    let roots = roots_of(&block, THIN, &mut counters).expect("trimmed");
    check_roots(&block, &roots);
    // the union, and one overlay for each of the eight chords of the two curb returns
    assert_eq!((counters.trimmed, counters.overlays), (1, 9));
    for (x, z, inside) in [
        (200.0, 380.0, false),
        (200.0, 330.0, false),
        (30.0, 380.0, true),
        (370.0, 380.0, true),
        (150.0, 30.0, true),
    ] {
        assert_eq!(in_roots(&roots, x, z), inside, "({x}, {z})");
    }
    for (_, profile) in BOX_PROFILES {
        assert!(deepest(&block, &cut_and_checked(&block, &profile)) <= 60_501.0);
    }
}

// What the reach rule made of one layout: blocks the early exit gave whole, blocks the overlay
// found whole, blocks trimmed, roots; and per box profile the parcels before and after.
type Reached = (&'static str, [u64; 4], [(usize, usize); 3]);

// Bars C2-2 to C2-4 on every block of the twelve layouts: the roots pass their checks, both
// checks are clean on every root with the three box profiles, a block given whole gives the
// parcels it gave before (hash for hash), and the strips are given every block as it is.
#[test]
fn every_block_of_the_layouts_through_the_reach_rule() {
    let got: Vec<Reached> = split_layouts()
        .into_iter()
        .map(|(name, blocks)| {
            let mut counters = ReachCounters::default();
            let mut parcels = [(0, 0); 3];
            for block in &blocks.blocks {
                let whole = Block::new(&block.input).unwrap();
                if block.land == BlockLand::Closed
                    && let Some(roots) = roots_of(block, THIN, &mut counters)
                {
                    check_roots(block, &roots);
                }
                for (index, (_, profile)) in BOX_PROFILES.iter().enumerate() {
                    let before = split_block(&whole, profile);
                    let after = cut_and_checked(block, profile);
                    if matches!(split_input(block, profile), Cow::Borrowed(_)) {
                        assert_eq!(block_hash(&after), block_hash(&before), "{name}");
                    }
                    parcels[index].0 += before.len();
                    parcels[index].1 += after.len();
                }
                // the strips: the block as it is
                let houses = Profile::HOUSES;
                assert!(matches!(
                    split_input(block, &Profile::HOUSES),
                    Cow::Borrowed(_)
                ));
                assert_eq!(
                    block_hash(&split_road_block(block, &houses)),
                    block_hash(&split_block(&whole, &houses))
                );
            }
            let c = counters;
            (name, [c.early_exits, c.whole, c.trimmed, c.roots], parcels)
        })
        .collect();
    // blocks: early exit, whole by the overlay, trimmed, roots; parcels before and after
    let want: [Reached; 12] = [
        ("four streets", [1, 0, 0, 0], [(26, 26), (20, 20), (18, 18)]),
        (
            "a lone road in a block",
            [0, 2, 0, 0],
            [(27, 27), (21, 21), (19, 19)],
        ),
        (
            "a ring road alone",
            [0, 1, 0, 0],
            [(26, 27), (28, 28), (24, 24)],
        ),
        ("a grid town", [4, 0, 0, 0], [(32, 32), (32, 32), (27, 27)]),
        (
            "a block of 400 m",
            [0, 0, 1, 2],
            [(78, 78), (90, 85), (73, 76)],
        ),
        (
            "a ring road and a road in a block",
            [0, 4, 0, 0],
            [(115, 115), (121, 121), (101, 101)],
        ),
        (
            "two roads in a block",
            [0, 3, 0, 0],
            [(27, 27), (20, 20), (18, 18)],
        ),
        ("a tunnel's approach", [0; 4], [(4, 4), (4, 4), (4, 4)]),
        (
            "a cap at a border node",
            [0, 1, 0, 0],
            [(26, 26), (20, 20), (17, 17)],
        ),
        (
            "a cap with a footpath",
            [0, 1, 0, 0],
            [(26, 26), (20, 20), (18, 18)],
        ),
        (
            "a roundabout beside a block",
            [0, 1, 0, 0],
            [(26, 26), (24, 24), (23, 23)],
        ),
        (
            "a town with bends",
            [20, 17, 1, 1],
            [(261, 260), (219, 220), (174, 171)],
        ),
    ];
    assert_eq!(got, want);
}

// The block of 400 m with a lone road standing in its middle, from [40] (180, 200) to [41]
// (220, 200): its land is cut through the road into two pieces 195 m wide, each deep.
fn road_in_a_deep_block(turned: bool) -> Layout {
    let (mut nodes, mut roads) = square_block(400.0);
    nodes.extend([(40, 180.0, 200.0), (41, 220.0, 200.0)]);
    roads.push((40, 41));
    layout_of(&nodes, &roads, turned)
}

// Bar C2-3: the roots of deep blocks with holes do not depend on the order of the chains, the
// thread count or the direction and order in which the roads were drawn.
#[test]
fn the_roots_do_not_depend_on_the_order_of_work() {
    let world = world();
    for (seed, layout) in [
        (0xC2_01, road_in_a_deep_block as fn(bool) -> Layout),
        (0xC2_02, |turned| {
            let (nodes, roads) = square_block(400.0);
            layout_of(&nodes, &roads, turned)
        }),
    ] {
        let roots = |blocks: &RoadBlocks| -> Vec<Vec<RoadBlock>> {
            closed_blocks(blocks)
                .into_iter()
                .filter_map(|b| roots_of(b, THIN, &mut ReachCounters::default()))
                .collect()
        };
        let want = roots(&assert_order_free(&mut layout(false), &world, seed));
        assert!(!want.is_empty());
        assert_eq!(roots(&layout(true).blocks()), want);
        for threads in [1, 8] {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap();
            let blocks = layout(false).blocks();
            assert_eq!(pool.install(|| roots(&blocks)), want);
        }
    }
}

// A built parcel as a rectangle of world metres, in the block's frame.
fn built(block: &RoadBlock, x0: f64, z0: f64, x1: f64, z1: f64) -> BuiltParcel {
    let at = |x: f64, z: f64| [lattice(x) - block.origin[0], lattice(z) - block.origin[1]];
    BuiltParcel {
        polygon: vec![at(x0, z0), at(x1, z0), at(x1, z1), at(x0, z1)],
    }
}

// Section 9 with the reach rule: a built parcel that reaches past the reach is in its root
// whole, one in the core with no street is in no root, and one within the reach changes no
// root's outline.
#[test]
fn built_parcels_beyond_the_reach_join_the_land_of_their_root() {
    let block = the_closed_block(&square(400.0, |_, _| {}).blocks());
    let bare = roots_of(&block, THIN, &mut ReachCounters::default()).unwrap();

    // within the reach: the same roots, the parcel given to the one it lies in
    let mut within = block.clone();
    within.input.built = vec![built(&block, 300.0, 5.0, 320.0, 40.0)];
    let roots = roots_of(&within, THIN, &mut ReachCounters::default()).unwrap();
    assert_eq!(roots.len(), bare.len());
    for (got, was) in roots.iter().zip(&bare) {
        assert_eq!(got.input.outline, was.input.outline);
        assert_eq!(got.input.key, was.input.key);
    }
    assert_eq!(roots.iter().map(|r| r.input.built.len()).sum::<usize>(), 1);

    // past the reach, 100 m deep from the south curb, and in the core
    let mut beyond = block.clone();
    let deep = built(&block, 100.0, 5.0, 125.0, 105.0);
    let core = built(&block, 250.0, 250.0, 270.0, 270.0);
    beyond.input.built = vec![deep.clone(), core.clone()];
    let mut counters = ReachCounters::default();
    let roots = roots_of(&beyond, THIN, &mut counters).unwrap();
    assert_eq!(counters.overlays, 2);
    check_roots(&beyond, &roots);
    let holding: Vec<&RoadBlock> = roots
        .iter()
        .filter(|r| r.input.built.contains(&deep))
        .collect();
    assert_eq!(holding.len(), 1);
    assert!(inside_land(&holding[0].input.outline, &deep.polygon));
    assert!(roots.iter().all(|r| !r.input.built.contains(&core)));
    // the free parcels keep off both, and every check is clean on every root
    for (_, profile) in BOX_PROFILES {
        let parcels = cut_and_checked(&beyond, &profile);
        for p in &parcels {
            assert!(!polygons_overlap(&p.polygon, &deep.polygon));
            assert!(!polygons_overlap(&p.polygon, &core.polygon));
        }
    }
}

// The free parcels of `block` with each box profile, as world polygons, hashed one by one.
fn parcel_hashes(blocks: &[&RoadBlock]) -> Vec<u64> {
    let mut hashes = Vec::new();
    for block in blocks {
        for (_, profile) in BOX_PROFILES {
            for mut parcel in split_road_block(block, &profile) {
                for v in &mut parcel.polygon {
                    *v = [v[0] + block.origin[0], v[1] + block.origin[1]];
                }
                hashes.push(block_hash(std::slice::from_ref(&parcel)));
            }
        }
    }
    hashes.sort_unstable();
    hashes
}

// Stability (section 3.10): an edit that leaves the block's keys and outline as they were (a
// side street across the road, section 3.9, example 2) leaves its roots and parcels as they
// were. Closing a loop of roads round large land gives roots of the same depth; how many of
// the land's parcels stay, and why the rest are cut again, is the record below.
#[test]
fn the_roots_and_parcels_stay_where_the_keys_stay() {
    let block = the_closed_block(&square(400.0, |_, _| {}).blocks());
    let crossed = the_closed_block(
        &square(400.0, |nodes, roads| {
            nodes.extend([(40, 200.0, 0.0), (41, 200.0, -60.0)]);
            let south = roads.iter().position(|&r| r == (10, 11)).unwrap();
            roads.remove(south);
            roads.extend([(10, 40), (40, 11), (40, 41)]);
        })
        .blocks(),
    );
    assert_eq!(crossed, block);
    assert_eq!(parcel_hashes(&[&crossed]), parcel_hashes(&[&block]));

    // three sides of the square, open to the north, then the fourth drawn
    let open = square(400.0, |_, roads| roads.retain(|&r| r != (13, 14))).blocks();
    let inner: Vec<&RoadBlock> = open
        .blocks
        .iter()
        .filter(|b| {
            let p = [lattice(200.0) - b.origin[0], lattice(30.0) - b.origin[1]];
            point_in_polygon(&b.input.outline, p) == Place::Inside
        })
        .collect();
    assert_eq!(inner.len(), 1);
    assert!(matches!(inner[0].land, BlockLand::Large { .. }));
    let before = parcel_hashes(&inner);
    let after = parcel_hashes(&[&block]);
    let kept = before
        .iter()
        .filter(|h| after.binary_search(h).is_ok())
        .count();
    // No parcel stays: the land's key changes (a part of large land's, folded with its cell,
    // becomes the closed block's root key, folded with the new street's corner nodes), and so
    // does its shape (the U of three streets' reach becomes a ring round the core, cut in two
    // through it). What stays is the depth: no parcel deeper than the reach, before or after.
    assert_eq!((before.len(), after.len(), kept), (84, 104, 0));
    for (_, profile) in BOX_PROFILES {
        let parcels = split_road_block(inner[0], &profile);
        assert!(deepest(inner[0], &parcels) <= 60_501.0);
    }
}

// The reach rule's cost on the hand-made deep blocks, and their record: a timed record, run
// once in release.
#[test]
#[ignore = "a timed record; run once in release, pinned, under the timing lock"]
fn the_reach_rule_on_the_deep_blocks_timed() {
    for (name, layout) in [
        ("a block of 400 m", square(400.0, |_, _| {})),
        (
            "a block of 400 m with a road in it",
            road_in_a_deep_block(false),
        ),
        ("a block of 100 m", square(100.0, |_, _| {})),
    ] {
        let mut layout = layout;
        let blocks = layout.blocks();
        // the block with a road in it is two closed blocks, the two pieces of its hole cut
        for block in closed_blocks(&blocks) {
            let us = best_us(|| {
                std::hint::black_box(roots_of(block, THIN, &mut ReachCounters::default()));
            });
            eprintln!(
                "PARCEL06_REACH_BLOCK {name}: {} vertices, roots of the block {us:.1} us",
                block.input.outline.len()
            );
        }
        assert_eq!(record_reach(name, &blocks), 0);
    }
}

// ---------------------------------------------------------------------------------------------
// Round F1 (`docs/parcels.md` section 20.12, 2): the roots' crossings on the outline rounded
// inward. What the reach rule gives every block with each box profile is written to a file and
// compared with a file written before the fix: the blocks whose parcels moved, and by how much
// their roots' vertices moved; and every parcel against the block's own outline by the exact
// inside test.
// ---------------------------------------------------------------------------------------------

/// A block of the split as a closed block of the block maker at the origin: the test blocks.
fn closed_at_origin(block: &Block) -> RoadBlock {
    RoadBlock {
        land: BlockLand::Closed,
        origin: [0, 0],
        input: input_of(block),
    }
}

/// The input a normalised block was made from, in its normal form.
fn input_of(block: &Block) -> BlockInput {
    BlockInput {
        corners: Vec::new(),
        key: block.key(),
        outline: block.outline().to_vec(),
        edge_kind: block.edge_kinds().to_vec(),
        edge_side: block.edge_sides().to_vec(),
        sides: (block.sides().iter())
            .map(|s| StreetSide {
                start_key: s.start_key,
                end_key: s.end_key,
                dead_end: s.dead_end,
                rim: s.rim,
            })
            .collect(),
        built: block.built().to_vec(),
    }
}

#[test]
#[ignore = "a record: PARCEL_REACH_RECORD names the file written, PARCEL_REACH_BEFORE one to compare"]
fn the_reach_rules_products_recorded() {
    use std::fmt::Write as _;
    let mut sets: Vec<(String, Vec<RoadBlock>)> = vec![(
        "test blocks".to_string(),
        (crate::simulation::parcels::fixtures::test_blocks().iter())
            .filter_map(|tb| tb.block().ok())
            .map(|b| closed_at_origin(&b))
            .collect(),
    )];
    sets.extend(game_block_sets().into_iter().map(|(n, b)| (n, b.blocks)));
    let mut text = String::new();
    for (set, blocks) in &sets {
        let (mut parcels, mut outside) = ([0usize; 3], [0usize; 3]);
        for (index, block) in blocks.iter().enumerate() {
            let land = block.input.outline.clone();
            let roots = match split_input(block, &RECORDED_INDUSTRY) {
                Cow::Owned(roots) => roots,
                Cow::Borrowed(_) => Vec::new(),
            };
            let mut vertices = String::new();
            for root in &roots {
                for p in &root.input.outline {
                    let _ = write!(vertices, "{},{};", p[0], p[1]);
                }
                vertices.push('|');
            }
            for (k, (name, profile)) in BOX_PROFILES.iter().enumerate() {
                let cut = split_road_block(block, profile);
                parcels[k] += cut.len();
                for p in cut.iter().filter(|p| !inside_land(&land, &p.polygon)) {
                    outside[k] += 1;
                    eprintln!(
                        "F1_REACH_OUTSIDE {set} block {index} {name}: {:.1} mm2 outside, parcel {:?}, roots {vertices}, land {land:?}",
                        slab_check::area_outside(&land, &p.polygon),
                        p.polygon
                    );
                }
                let _ = writeln!(
                    text,
                    "{set}\t{index}\t{name}\t{:016x}\t{:016x}\t{}\t{vertices}",
                    block.input.key,
                    block_hash(&cut),
                    cut.len()
                );
            }
        }
        eprintln!("F1_REACH {set}: parcels {parcels:?}, outside the block's land {outside:?}");
    }
    if let Ok(path) = std::env::var("PARCEL_REACH_RECORD") {
        std::fs::write(&path, &text).expect("the record written");
    }
    let Ok(path) = std::env::var("PARCEL_REACH_BEFORE") else {
        return;
    };
    let before = std::fs::read_to_string(&path).expect("the record before");
    let (mut same, mut moved) = (0, 0);
    for (old, new) in before.lines().zip(text.lines()) {
        let (o, n): (Vec<&str>, Vec<&str>) = (old.split('\t').collect(), new.split('\t').collect());
        assert_eq!(o[..4], n[..4], "the same blocks in the same order");
        if o[4] == n[4] {
            same += 1;
            continue;
        }
        moved += 1;
        let points = |s: &str| -> Vec<Vec<Point>> {
            (s.split('|').filter(|r| !r.is_empty()))
                .map(|r| {
                    (r.split(';').filter(|p| !p.is_empty()))
                        .map(|p| {
                            let (x, y) = p.split_once(',').unwrap();
                            [x.parse().unwrap(), y.parse().unwrap()]
                        })
                        .collect()
                })
                .collect()
        };
        let (a, b) = (points(o[6]), points(n[6]));
        let shift = if a.len() == b.len() && a.iter().zip(&b).all(|(x, y)| x.len() == y.len()) {
            let d = (a.iter().flatten().zip(b.iter().flatten()))
                .map(|(p, q)| (((p[0] - q[0]).pow(2) + (p[1] - q[1]).pow(2)) as f64).sqrt())
                .fold(0.0f64, f64::max);
            format!("greatest root vertex shift {d:.2} mm")
        } else {
            "the roots' vertex counts differ".to_string()
        };
        eprintln!(
            "F1_REACH_MOVED {} block {} {} key {}: parcels {} -> {}, {shift}",
            n[0], n[1], n[2], n[3], o[5], n[5]
        );
    }
    eprintln!("F1_REACH_COMPARED same {same}, moved {moved}");
}
