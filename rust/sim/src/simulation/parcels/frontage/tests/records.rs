// SPDX-License-Identifier: GPL-3.0-or-later

//! A block zoned whole is today's block (bar F1-1), a sample in the default suite and every
//! block in release; and the cost of the cut with one, two and three cuts (bar F1-8), a record
//! run once in release.

use super::sweeps_fixtures::test_blocks;
use crate::simulation::parcels::fixtures::{TestProfile, expected};
use crate::simulation::parcels::hash::list_hash;

// Bar F1-1, a sample: every 25th test block and the layouts' four streets.
#[test]
fn a_block_zoned_whole_is_todays_block() {
    for block in test_blocks().iter().step_by(25) {
        assert_eq!(whole_is_today(block), [0; 5]);
    }
    let exp = expected();
    let names = crate::simulation::parcels::fixtures::test_blocks();
    // the sample's own pinned hashes, from the prototype's per-block rows
    let rows: Vec<_> = exp.blocks.iter().step_by(25).map(|(_, row)| *row).collect();
    assert_eq!(rows.len(), names.iter().step_by(25).count());
    let (houses, hash, boxes) = test_blocks_pinned(25);
    let pinned = |tp: TestProfile| {
        (
            rows.iter().map(|r| r[tp as usize].parcels).sum::<u32>(),
            list_hash(rows.iter().map(|r| r[tp as usize].hash)),
        )
    };
    assert_eq!((houses, hash), pinned(TestProfile::Houses));
    assert_eq!(
        boxes,
        [
            pinned(TestProfile::City),
            pinned(TestProfile::Industry),
            pinned(TestProfile::Shops)
        ]
    );
}

use super::records_fixtures::{test_blocks_pinned, whole_is_today};
