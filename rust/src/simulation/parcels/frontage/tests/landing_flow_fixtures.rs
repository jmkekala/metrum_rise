// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `landing_flow` that other test modules use too.

use crate::simulation::parcels::blocks::RoadBlock;
use crate::simulation::parcels::book::free_parcel_key;
use crate::simulation::parcels::frontage::cut::cut_block;
use crate::simulation::parcels::frontage::matching::BlockZoning;
use crate::simulation::parcels::types::{BuiltParcel, Parcel, Point};

// A kiosk's recipe rectangle.
pub(crate) const KIOSK: (i64, i64) = (15_000, 18_350);

// The block's free parcels and keys with `built` built, in the order given.
pub(crate) fn free_with(
    block: &RoadBlock,
    zoning: &BlockZoning,
    built: &[Vec<Point>],
) -> (Vec<Parcel>, Vec<u64>) {
    let mut with = block.clone();
    with.input.built = (built.iter())
        .map(|p| BuiltParcel { polygon: p.clone() })
        .collect();
    let cut = cut_block(&with, zoning).expect("a zoned block");
    let free = cut.parcels[..cut.free as usize].to_vec();
    let keys = free
        .iter()
        .map(|p| free_parcel_key(block.input.key, &p.polygon))
        .collect();
    (free, keys)
}
