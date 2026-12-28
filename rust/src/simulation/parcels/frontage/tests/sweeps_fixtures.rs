// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `sweeps` that other test modules use too.

use crate::simulation::parcels::blocks::{RoadBlock, RoadBlocks};
use crate::simulation::parcels::frontage::lines::LineValue;
use crate::simulation::parcels::frontage::matching::{BlockZoning, Zoned, side_lengths};
use crate::simulation::parcels::frontage::tests::{CUT_USES, test_road_blocks};
use crate::simulation::parcels::types::Block;
use rayon::prelude::*;

/// A pattern: for a side's index and length, its stretches `(start, end, cut index)`.
pub(super) type Pattern = fn(usize, i64) -> Vec<(i64, i64, usize)>;

/// The sweeps: a name and a pattern, each cut index naming [`CUT_USES`]' land use.
pub(super) const PATTERNS: [(&str, Pattern); 13] = [
    ("houses, the middle half of every side", |_, l| {
        vec![(l / 4, 3 * l / 4, 0)]
    }),
    ("shops, the middle half of every side", |_, l| {
        vec![(l / 4, 3 * l / 4, 2)]
    }),
    ("city, the middle half of every side", |_, l| {
        vec![(l / 4, 3 * l / 4, 1)]
    }),
    ("alternate sides, houses and shops", |s, l| {
        vec![(0, l, 2 * (s % 2))]
    }),
    ("alternate sides, city and industry", |s, l| {
        vec![(0, l, 1 + 2 * (s % 2))]
    }),
    ("three cuts, side by side", |s, l| vec![(0, l, s % 3)]),
    ("four cuts, side by side", |s, l| vec![(0, l, s % 4)]),
    ("four cuts on the quarters of every side", |s, l| {
        (0..4usize)
            .map(|k| (k as i64 * l / 4, (k as i64 + 1) * l / 4, (k + s) % 4))
            .collect()
    }),
    ("ends at every tenth of a side, cuts in turn", |s, l| {
        (0..10usize)
            .map(|k| {
                (
                    k as i64 * l / 10,
                    (k as i64 + 1) * l / 10,
                    [0, 2, 1, 3][(k + s) % 4],
                )
            })
            .collect()
    }),
    // the two strips cuts (`PARCEL-86`): the apartments' rows after the houses'
    ("alternate sides, houses and apartments", |s, l| {
        vec![(0, l, 4 * (s % 2))]
    }),
    ("five cuts, side by side", |s, l| vec![(0, l, s % 5)]),
    ("houses and apartments in turn on the quarters of every side", |s, l| {
        (0..4usize)
            .map(|k| (k as i64 * l / 4, (k as i64 + 1) * l / 4, 4 * ((k + s) % 2)))
            .collect()
    }),
    ("ends at every fifth of a side, five cuts in turn", |s, l| {
        (0..5usize)
            .map(|k| (k as i64 * l / 5, (k as i64 + 1) * l / 5, [0, 4, 2, 1, 3][(k + s) % 5]))
            .collect()
    }),
];

/// The zoning of `block` by `pattern`.
pub(super) fn zoning_by(block: &RoadBlock, pattern: Pattern) -> BlockZoning {
    let normal = Block::new(&block.input).unwrap();
    let lengths = side_lengths(&normal);
    let mut z = BlockZoning::unzoned(lengths.len());
    for (side, &l) in lengths.iter().enumerate() {
        for (start, end, k) in pattern(side, l) {
            if end > start {
                z.sides[side].push(Zoned {
                    start,
                    end,
                    value: LineValue::Land(CUT_USES[k]),
                });
            }
        }
    }
    z
}

/// The test blocks, those the split accepts, as closed blocks at the origin.
pub(super) fn test_blocks() -> Vec<RoadBlock> {
    test_road_blocks().into_iter().map(|(_, b)| b).collect()
}

/// The block maker's blocks of the layouts, and of the city and Kuopio when their variables
/// are set (`game_block_sets`).
pub(super) fn game_blocks() -> Vec<(String, RoadBlocks)> {
    crate::simulation::parcels::blocks::tests::reach_fixtures::game_block_sets()
}
