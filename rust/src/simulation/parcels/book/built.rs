// SPDX-License-Identifier: GPL-3.0-or-later

//! The book's built parcels (`docs/parcels.md` section 19.2): the land a building took, kept
//! byte for byte from its placement to its removal, and the counters that name them.
//!
//! Round W1 keeps the book's place for them and nothing more: no placement records one yet
//! (round G1) and nothing saves them (round S1), so a book always holds none.

use super::super::land_use::LandUse;
use super::super::types::Point;
use std::collections::BTreeMap;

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
/// Ids are never given out twice; ascending id is the order of building. `O(1)` to make.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuiltParcels {
    records: BTreeMap<u64, BuiltRecord>,
    next_id: u64,
    releases: BTreeMap<u64, u32>,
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
}
