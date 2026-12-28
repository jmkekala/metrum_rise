// SPDX-License-Identifier: GPL-3.0-or-later

//! Both split methods on the blocks the roads give (`docs/parcels.md` section 3.15, rows B3
//! and B4): every block of the hand-made layouts and of a town with bends cut with the three
//! box profiles and with the houses' strips and put through both checks, and the records of the
//! benchmark city and the town.
//!
//! On these blocks nothing is guessed: the dead-end sides and the edge kinds are the road
//! graph's (section 3.9), and the strips read them as the block gives them.

use super::*;
use super::split_fixtures::{BOX_PROFILES, bends_town, split_layouts};
use super::split_fixtures::{HOUSES, record, split_all, spread};

// Per profile (city, industry, shops): parcels, and blocks without a parcel.
type Parcels = [(usize, usize); 3];
// A layout's name, its count of blocks, and what the three profiles made of them.
type Counted = (&'static str, usize, Parcels);

// Every block of `blocks` with the three profiles: no fault in either check. Returns the
// counts of blocks, and per profile of parcels and of blocks without a parcel.
fn assert_clean(name: &str, blocks: &RoadBlocks) -> (usize, Parcels) {
    assert_eq!(causes(blocks), [], "{name}");
    let mut counts = [(0, 0); 3];
    for (index, (profile_name, profile)) in BOX_PROFILES.iter().enumerate() {
        let count = split_all(blocks, profile);
        assert!(
            count.faults.is_empty(),
            "{name}, {profile_name}: {:?}",
            count.faults
        );
        counts[index] = (count.parcels, count.without_parcel);
    }
    (blocks.blocks.len(), counts)
}

#[test]
fn the_box_split_is_clean_on_every_block_of_the_layouts() {
    let layouts = split_layouts();
    let got: Vec<Counted> = layouts
        .iter()
        .map(|(name, blocks)| {
            let (count, parcels) = assert_clean(name, blocks);
            (*name, count, parcels)
        })
        .collect();
    let want: [Counted; 12] = [
        ("four streets", 9, [(26, 0), (20, 0), (18, 0)]),
        ("a lone road in a block", 10, [(27, 0), (21, 0), (19, 0)]),
        ("a ring road alone", 3, [(26, 0), (28, 0), (24, 0)]),
        ("a grid town", 6, [(32, 0), (32, 0), (27, 0)]),
        ("a block of 400 m", 9, [(78, 0), (90, 0), (73, 0)]),
        (
            "a ring road and a road in a block",
            12,
            [(115, 0), (121, 0), (101, 0)],
        ),
        ("two roads in a block", 11, [(27, 0), (20, 0), (18, 0)]),
        ("a tunnel's approach", 2, [(4, 0), (4, 0), (4, 0)]),
        ("a cap at a border node", 9, [(26, 0), (20, 0), (17, 0)]),
        ("a cap with a footpath", 9, [(26, 0), (20, 0), (18, 0)]),
        (
            "a roundabout beside a block",
            5,
            [(26, 0), (24, 0), (23, 0)],
        ),
        ("a town with bends", 42, [(261, 0), (219, 0), (174, 0)]),
    ];
    assert_eq!(got, want);
}

// A layout's name and what the strips made of it: blocks, parcels, blocks without a parcel,
// and parcels at a dead end.
type Housed = (&'static str, [usize; 4]);

// The strips on game blocks for the first time (round B4): every block of the twelve layouts
// cut with the houses' profile through `split_block`, no panic and no fault in either check.
// The dead ends are the road graph's caps; nothing is guessed from an outline's shape.
#[test]
fn the_strips_are_clean_on_every_block_of_the_layouts() {
    let got: Vec<Housed> = split_layouts()
        .iter()
        .map(|(name, blocks)| {
            assert_eq!(causes(blocks), [], "{name}");
            let count = split_all(blocks, &HOUSES.1);
            assert!(count.faults.is_empty(), "{name}: {:?}", count.faults);
            let counted = [
                count.blocks,
                count.parcels,
                count.without_parcel,
                count.dead_end_parcels,
            ];
            (*name, counted)
        })
        .collect();
    // round P80-L4 (`PARCEL-80`): the strips are parted at live outer street corners, the
    // corner's two pieces sharing the fan: the ring road alone 51 to 49 parcels, the grid town
    // 62 to 63, the ring road and a road 202 to 197, the roundabout beside a block 45 to 44
    let want: [Housed; 12] = [
        ("four streets", [9, 34, 0, 0]),
        ("a lone road in a block", [10, 30, 0, 0]),
        ("a ring road alone", [3, 49, 0, 0]),
        ("a grid town", [6, 63, 0, 0]),
        ("a block of 400 m", [9, 133, 0, 0]),
        ("a ring road and a road in a block", [12, 197, 0, 4]),
        ("two roads in a block", [11, 28, 1, 0]),
        ("a tunnel's approach", [2, 13, 0, 0]),
        ("a cap at a border node", [9, 34, 0, 0]),
        ("a cap with a footpath", [9, 34, 0, 0]),
        ("a roundabout beside a block", [5, 44, 0, 0]),
        ("a town with bends", [42, 422, 0, 6]),
    ];
    assert_eq!(got, want);
}

#[test]
fn the_town_with_bends_has_its_blocks_caps_and_round_joins() {
    let blocks = bends_town().blocks();
    assert_eq!(causes(&blocks), []);
    let closed = closed_blocks(&blocks);
    // 36 blocks between the rings and the radial streets, the middle in two pieces (the hole
    // cut through the road that stands alone there), and the land round the town in the four
    // world cells it lies in
    assert_eq!((blocks.blocks.len(), closed.len()), (42, 38));
    for cell in [(3, 3), (3, 4), (4, 3), (4, 4)] {
        let land = BlockLand::Large { cell };
        assert_eq!(blocks.blocks.iter().filter(|b| b.land == land).count(), 1);
    }
    // five dead-end roads and the two ends of the road that stands alone: seven caps
    let dead_ends: usize = closed
        .iter()
        .map(|b| b.input.sides.iter().filter(|s| s.dead_end).count())
        .sum();
    assert_eq!(dead_ends, 7);
    // A block of the outer band beside a kinked street: the ring's arcs inside and outside
    // the bend, and the kink's round join, of which every sample is kept.
    let kinked = closed
        .iter()
        .find(|b| world_outline(b)[0] == [-304_137, -74_445])
        .expect("the block");
    assert_eq!(kinds(kinked), "s15 c4 s1 c4 s33 c5 s8 c5");
    assert_eq!(kinked.input.sides.len(), 4);
    // vertices per block: the median, the 95th percentile, the greatest; and their sum
    let vertices: Vec<usize> = blocks
        .blocks
        .iter()
        .map(|b| b.input.outline.len())
        .collect();
    assert_eq!(spread(&vertices), [75, 162, 183]);
    // one fewer than before round B4b: the part of large land in cell (4, 4) lost a vertex
    // 15 cm beside the cell line `y = 0`, where its curb is now thinned from the line; four
    // more since round C1, where the parts of large land reach across the cell lines
    assert_eq!(vertices.iter().sum::<usize>(), 3425);
}

#[test]
#[ignore = "a timed record; run once in release, pinned, under the timing lock"]
fn the_town_with_bends_split_and_timed() {
    let mut l = bends_town();
    finalize(&mut l.graph);
    let roadbed = compiled(&l.graph);
    let world = world();
    let faults = record("town_with_bends", || {
        blocks_with_large_land(&l.graph, &roadbed, &world)
    });
    assert_eq!(faults, 0);
    let blocks = blocks_with_large_land(&l.graph, &roadbed, &world);
    assert_eq!(crate::simulation::parcels::blocks::tests::reach_fixtures::record_reach("town_with_bends", &blocks), 0);
}
