// SPDX-License-Identifier: GPL-3.0-or-later

//! The book's built parcels (`docs/parcels.md` section 19.2): the land a building took, kept
//! byte for byte from its placement to its removal, and the counters that name them.
//!
//! No placement records one in the game yet (round G1) and nothing saves them (round S1). Round
//! W2 adds the calls that record and release one, which its tests make with hand-made parcels,
//! and an index by world cell that finds the built parcels of a block.

use super::super::blocks::WorldFrame;
use super::super::land_use::LandUse;
use super::super::types::Point;
use std::collections::{BTreeMap, BTreeSet};

/// One built parcel: the land one building stands on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltRecord {
    /// The parcel's polygon in world millimetres, counter-clockwise from its smallest vertex.
    pub polygon: Vec<Point>,
    /// The land use it was built under.
    pub land_use: LandUse,
    /// The release count of its block when it was built (section 19.5).
    pub build_generation: u32,
}

/// Every built parcel by id, the next id, and per block key the count of its releases.
///
/// Ids are never given out twice; ascending id is the order of building. An id is the book's
/// counter, from 0; the building's land names it as `LandId::built(id)`, the counter under
/// `LandId::BUILT_BIT` (section 19.5). `O(1)` to make.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuiltParcels {
    records: BTreeMap<u64, BuiltRecord>,
    next_id: u64,
    releases: BTreeMap<u64, u32>,
    // derived: every built parcel by each world cell its bounding box touches
    by_cell: BTreeSet<((i32, i32), u64)>,
}

impl BuiltParcels {
    /// The built parcel `id`, if one stands. `O(log n)`.
    pub fn get(&self, id: u64) -> Option<&BuiltRecord> {
        self.records.get(&id)
    }

    /// Every built parcel with its id, by ascending id.
    pub fn iter(&self) -> impl Iterator<Item = (u64, &BuiltRecord)> + '_ {
        self.records.iter().map(|(&id, record)| (id, record))
    }

    /// How many built parcels stand.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Whether none stands.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// The id the next built parcel takes.
    pub fn next_id(&self) -> u64 {
        self.next_id
    }

    /// How many buildings were released from the block `key`: its free parcels' generation
    /// (section 19.5). 0 for a block never built on. `O(log n)`.
    pub fn releases(&self, key: u64) -> u32 {
        self.releases.get(&key).copied().unwrap_or(0)
    }

    /// Records `record` under the next id and returns the id. `O(c log n)` for the `c` world
    /// cells its box touches (one to four for a parcel).
    pub(super) fn insert(&mut self, world: &WorldFrame, record: BuiltRecord) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        for cell in cells(world, &record.polygon) {
            self.by_cell.insert((cell, id));
        }
        self.records.insert(id, record);
        id
    }

    /// Takes out the built parcel `id`, if one stands. `O(c log n)`.
    pub(super) fn remove(&mut self, world: &WorldFrame, id: u64) -> Option<BuiltRecord> {
        let record = self.records.remove(&id)?;
        for cell in cells(world, &record.polygon) {
            self.by_cell.remove(&(cell, id));
        }
        Some(record)
    }

    /// Counts one more release of the block `key`. `O(log n)`.
    pub(super) fn release_from(&mut self, key: u64) {
        *self.releases.entry(key).or_insert(0) += 1;
    }

    /// Puts into `out` (cleared first) the ids of the built parcels whose bounding boxes touch a
    /// world cell that the box `b` (`[least x, least y, greatest x, greatest y]`, world
    /// millimetres) touches, ascending and each once: the built parcels a block's cut or a
    /// chunk's drawing (`nodes/sim/render/paint_mask.rs`) reads. `O(c log n + k)` for the `c`
    /// cells and the `k` parcels found.
    pub fn in_box(&self, world: &WorldFrame, b: [i64; 4], out: &mut Vec<u64>) {
        out.clear();
        let (lo, hi) = (world.cell_of([b[0], b[1]]), world.cell_of([b[2], b[3]]));
        for i in lo.0..=hi.0 {
            for j in lo.1..=hi.1 {
                let from = ((i, j), 0);
                let held = self.by_cell.range(from..).take_while(|at| at.0 == (i, j));
                out.extend(held.map(|at| at.1));
            }
        }
        out.sort_unstable();
        out.dedup();
    }
}

// The world cells a polygon's bounding box touches.
fn cells(world: &WorldFrame, polygon: &[Point]) -> impl Iterator<Item = (i32, i32)> {
    let mut b = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    for p in polygon {
        b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
    }
    let (lo, hi) = (world.cell_of([b[0], b[1]]), world.cell_of([b[2], b[3]]));
    (lo.0..=hi.0).flat_map(move |i| (lo.1..=hi.1).map(move |j| (i, j)))
}

#[cfg(test)]
mod tests {
    use super::*;

    // The read by box finds every built parcel whose box touches a world cell the box touches,
    // once each and by ascending id, and forgets a removed one.
    #[test]
    fn in_box_finds_the_built_parcels_of_the_cells_a_box_touches() {
        let world = WorldFrame::new((0.0, 0.0), (2048.0, 2048.0));
        let square = |x: i64, y: i64, side: i64| BuiltRecord {
            polygon: vec![[x, y], [x + side, y], [x + side, y + side], [x, y + side]],
            land_use: LandUse::ResidentialLow,
            build_generation: 0,
        };
        let mut built = BuiltParcels::default();
        let a = built.insert(&world, square(10_000, 10_000, 20_000));
        // across the line between cells (0, 0) and (1, 0)
        let b = built.insert(&world, square(500_000, 20_000, 30_000));
        let c = built.insert(&world, square(1_100_000, 1_100_000, 20_000));
        let mut out = Vec::new();
        built.in_box(&world, [0, 0, 511_999, 511_999], &mut out);
        assert_eq!(out, [a, b]);
        built.in_box(&world, [512_000, 0, 1_023_999, 511_999], &mut out);
        assert_eq!(out, [b]);
        built.in_box(&world, [0, 0, 2_047_999, 2_047_999], &mut out);
        assert_eq!(out, [a, b, c]);
        built.remove(&world, b);
        built.in_box(&world, [0, 0, 1_023_999, 511_999], &mut out);
        assert_eq!(out, [a]);
    }
}
