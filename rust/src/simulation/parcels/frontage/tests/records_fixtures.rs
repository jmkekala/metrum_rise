// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `records` that other test modules use too.

use crate::simulation::parcels::strips;
use crate::simulation::parcels::blocks::{RoadBlock, split_road_block};
use crate::simulation::parcels::box_split::box_split;
use crate::simulation::parcels::fixtures::TestProfile;
use crate::simulation::parcels::frontage::cut::{Cut, cut_block};
use crate::simulation::parcels::frontage::matching::{BlockZoning, side_lengths};
use crate::simulation::parcels::frontage::tests::{CUT_USES, closed_at};
use crate::simulation::parcels::hash::{block_hash, list_hash};
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::types::{Block, Profile, SplitMethod};
use std::time::Instant;

// One block zoned whole with each cut's land use: the copy is the block's input byte for byte,
// and the cut's free parcels are today's: the strips' on the block, the reach rule's
// (`split_road_block`) under the box split. Returns the blocks whose cut differs, by cut.
pub(crate) fn whole_is_today(block: &RoadBlock) -> [u32; 5] {
    let normal = Block::new(&block.input).unwrap();
    let lengths = side_lengths(&normal);
    let mut differ = [0; 5];
    for (k, &u) in CUT_USES.iter().enumerate() {
        let profile = Cut::of(u).profile();
        let today = match profile.method {
            SplitMethod::Strips => strips(&normal, &profile),
            SplitMethod::BoxSplit => split_road_block(block, &profile),
        };
        // a block with no street side has nothing to zone: today's cut must give nothing too
        let Some(cut) = cut_block(block, &BlockZoning::whole(&lengths, u)) else {
            differ[k] += u32::from(!today.is_empty());
            continue;
        };
        assert_eq!(cut.cuts.len(), 1);
        assert_eq!(
            super::super::cut::input_of(&cut.cuts[0].copy),
            super::super::cut::input_of(&normal),
            "the copy of a block zoned whole is the block"
        );
        differ[k] += u32::from(cut.parcels[..cut.free as usize] != today[..]);
    }
    differ
}

// The test blocks zoned whole: for the houses on the block the prototype's strips were pinned
// on (its guessed dead ends), the cut's list hash is the pinned one; for the box profiles the
// copy is the block, so the box split of the copy gives the pinned list hashes.
pub(crate) fn test_blocks_pinned(step: usize) -> (u32, u64, [(u32, u64); 3]) {
    let blocks = crate::simulation::parcels::fixtures::test_blocks();
    let (mut houses, mut hashes) = (0u32, Vec::new());
    let mut boxes = [(0u32, Vec::new()), (0u32, Vec::new()), (0u32, Vec::new())];
    for tb in blocks.iter().step_by(step) {
        let guessed = tb
            .raw
            .to_block_with_guessed_dead_ends(tb.key, &Profile::HOUSES)
            .unwrap();
        let block = closed_at(&guessed, [0, 0]);
        let lengths = side_lengths(&guessed);
        // a block with no street side has nothing to zone: no cut, no parcels
        let cut = cut_block(
            &block,
            &BlockZoning::whole(&lengths, LandUse::ResidentialLow),
        );
        let free = cut
            .as_ref()
            .map_or(&[][..], |c| &c.parcels[..c.free as usize]);
        houses += free.len() as u32;
        hashes.push(block_hash(free));
        let plain = tb.block().unwrap();
        for (k, tp) in [TestProfile::City, TestProfile::Industry, TestProfile::Shops]
            .into_iter()
            .enumerate()
        {
            let u = [CUT_USES[1], CUT_USES[3], CUT_USES[2]][k];
            let lengths = side_lengths(&plain);
            let cut = cut_block(&closed_at(&plain, [0, 0]), &BlockZoning::whole(&lengths, u));
            let parcels = cut.map_or(Vec::new(), |c| box_split(&c.cuts[0].copy, &tp.profile()));
            boxes[k].0 += parcels.len() as u32;
            boxes[k].1.push(block_hash(&parcels));
        }
    }
    (
        houses,
        list_hash(hashes),
        boxes.map(|(count, hashes)| (count, list_hash(hashes))),
    )
}

// The least time of three runs of `f`, in microseconds.
pub(crate) fn best_us(mut f: impl FnMut()) -> f64 {
    (0..3)
        .map(|_| {
            let started = Instant::now();
            f();
            started.elapsed().as_secs_f64() * 1e6
        })
        .fold(f64::MAX, f64::min)
}

pub(crate) fn median_and_worst(mut v: Vec<f64>) -> (f64, f64) {
    v.sort_by(f64::total_cmp);
    (v[v.len() / 2], v[v.len() - 1])
}
