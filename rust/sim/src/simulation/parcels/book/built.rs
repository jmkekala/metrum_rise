// SPDX-License-Identifier: GPL-3.0-or-later

//! The book's built parcels (`docs/parcels.md` section 19.2): the land a building took, kept
//! byte for byte from its placement to its removal, and the counters that name them.
//!
//! Round W2 adds the calls that record and release one and an index by world cell that finds
//! the built parcels of a block; round G1b records one when the allocator places a building on
//! a parcel, with the rectangle that placed it ([`SavedSite`]), and keeps the land of every
//! other building (cell lots, explicit sites, fields, extraction areas) as taken land: built
//! land with no built id (section 19.5, "id 0"), keyed by its owner. Round S1 saves the built
//! parcels with their rectangles, the next id and the release counts (section 19.6); taken land
//! and the cell index are derived from them and the buildings, and never saved.

use super::super::blocks::WorldFrame;
use super::super::land_use::LandUse;
use super::super::place::SavedSite;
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
    // the rectangle that placed each built parcel's building (section 18.1, step 5)
    sites: BTreeMap<u64, SavedSite>,
    // the land of every building not on a built parcel, by its owner (the allocator's building
    // handle bits): its polygons in world millimetres, counter-clockwise
    taken: BTreeMap<u64, Vec<Vec<Point>>>,
    // derived: every taken land's owner by each world cell one of its boxes touches
    taken_by_cell: BTreeSet<((i32, i32), u64)>,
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

    /// Every block key whose release count is above zero, with the count, by ascending key: what
    /// the save keeps of the releases (section 19.6). A count that went back to zero (an undo)
    /// is not held.
    pub fn release_counts(&self) -> impl Iterator<Item = (u64, u32)> + '_ {
        self.releases.iter().map(|(&key, &count)| (key, count))
    }

    /// No built parcel yet, the next id `next_id` and the release counts `releases`, each above
    /// zero: a load's start, before its built parcels are put back under their ids
    /// ([`Self::restore`]). `O(1)` and the map moved.
    pub(super) fn loaded(next_id: u64, releases: BTreeMap<u64, u32>) -> BuiltParcels {
        debug_assert!(releases.values().all(|&count| count > 0));
        BuiltParcels {
            next_id,
            releases,
            ..BuiltParcels::default()
        }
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
        self.sites.remove(&id);
        Some(record)
    }

    /// Counts one more release of the block `key`. `O(log n)`.
    pub(super) fn release_from(&mut self, key: u64) {
        *self.releases.entry(key).or_insert(0) += 1;
    }

    /// Takes back one release of the block `key`: an undo that restores a released built
    /// parcel. `O(log n)`.
    pub(super) fn unrelease_from(&mut self, key: u64) {
        if let Some(count) = self.releases.get_mut(&key) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.releases.remove(&key);
            }
        }
    }

    /// Records `record` under the id `id` it was released from: an undo that restores it, or a
    /// load that puts it back. The id must be free and below the next id. `O(c log n)`.
    pub(super) fn restore(&mut self, world: &WorldFrame, id: u64, record: BuiltRecord) {
        debug_assert!(id < self.next_id && !self.records.contains_key(&id));
        for cell in cells(world, &record.polygon) {
            self.by_cell.insert((cell, id));
        }
        self.records.insert(id, record);
    }

    /// A copy of the built parcels (under their ids) and the taken land polygons whose bounding
    /// boxes meet the box `b` (world millimetres): what a cut of a block inside `b` reads.
    /// `free::with_built` finds a block's built parcels and taken land by the world cells of its
    /// box ([`Self::in_box`], `taken_in_box`) and keeps those that share area with its outline,
    /// which lie in its box; so the cut on the copy, once indexed ([`NearBuilt::index`]), equals
    /// the cut on the whole (the paint tool's preview, `docs/parcels.md` section 2). No sites, no
    /// release counts, and no index: the copy is made under the core and indexed off it.
    /// `O(c log n + k v)` for the `c` cells of the box and the `k` polygons of `v` vertices
    /// found there.
    pub fn near(&self, world: &WorldFrame, b: [i64; 4]) -> NearBuilt {
        let meets = |polygon: &[Point]| {
            let (mut lo, mut hi) = ([i64::MAX; 2], [i64::MIN; 2]);
            for p in polygon {
                lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                hi = [hi[0].max(p[0]), hi[1].max(p[1])];
            }
            lo[0] <= b[2] && hi[0] >= b[0] && lo[1] <= b[3] && hi[1] >= b[1]
        };
        let mut found = Vec::new();
        self.in_box(world, b, &mut found);
        let records = (found.iter())
            .filter_map(|&id| Some((id, self.records.get(&id)?)))
            .filter(|(_, record)| meets(&record.polygon))
            .map(|(id, record)| (id, record.clone()))
            .collect();
        self.taken_in_box(world, b, &mut found);
        let taken = (found.iter())
            .map(|&owner| {
                let land = self.taken(owner).iter();
                (owner, land.filter(|p| meets(p)).cloned().collect::<Vec<_>>())
            })
            .filter(|(_, land)| !land.is_empty())
            .collect();
        NearBuilt {
            next_id: self.next_id,
            records,
            taken,
        }
    }

    /// The rectangle the building of the built parcel `id` stands on (section 18.1, step 5): the
    /// one that placed it, moved by its level changes (`BUILD-09`); what round S1 saves with it. `None` for a built parcel recorded without one (the tests'
    /// hand-made parcels). `O(log n)`.
    pub fn site(&self, id: u64) -> Option<&SavedSite> {
        self.sites.get(&id)
    }

    /// Keeps `site` as the rectangle the building of the built parcel `id` stands on, or
    /// forgets it. `O(log n)`.
    pub(super) fn set_site(&mut self, id: u64, site: Option<SavedSite>) {
        match site {
            Some(site) => self.sites.insert(id, site),
            None => self.sites.remove(&id),
        };
    }

    /// The taken land of `owner`: the polygons of a building that stands on no built parcel.
    /// Empty for an owner without one. `O(log n)`.
    pub fn taken(&self, owner: u64) -> &[Vec<Point>] {
        self.taken.get(&owner).map_or(&[], Vec::as_slice)
    }

    /// How many owners hold taken land.
    pub fn taken_len(&self) -> usize {
        self.taken.len()
    }

    /// Every owner's taken land, by ascending owner.
    pub fn taken_iter(&self) -> impl Iterator<Item = (u64, &[Vec<Point>])> + '_ {
        self.taken.iter().map(|(&owner, land)| (owner, land.as_slice()))
    }

    /// Replaces the taken land of `owner` with `land` (none: the owner holds none) and returns
    /// what it held. `O((c + c') log n)` for the cells of the old and new polygons' boxes.
    pub(super) fn set_taken(
        &mut self,
        world: &WorldFrame,
        owner: u64,
        land: Vec<Vec<Point>>,
    ) -> Vec<Vec<Point>> {
        let old = self.taken.remove(&owner).unwrap_or_default();
        for polygon in &old {
            for cell in cells(world, polygon) {
                self.taken_by_cell.remove(&(cell, owner));
            }
        }
        if !land.is_empty() {
            for polygon in &land {
                for cell in cells(world, polygon) {
                    self.taken_by_cell.insert((cell, owner));
                }
            }
            self.taken.insert(owner, land);
        }
        old
    }

    /// Puts into `out` (cleared first) the owners whose taken land's boxes touch a world cell
    /// that the box `b` touches, ascending and each once. As [`Self::in_box`].
    pub(super) fn taken_in_box(&self, world: &WorldFrame, b: [i64; 4], out: &mut Vec<u64>) {
        out.clear();
        let (lo, hi) = (world.cell_of([b[0], b[1]]), world.cell_of([b[2], b[3]]));
        for i in lo.0..=hi.0 {
            for j in lo.1..=hi.1 {
                let from = ((i, j), 0);
                let held = self.taken_by_cell.range(from..).take_while(|at| at.0 == (i, j));
                out.extend(held.map(|at| at.1));
            }
        }
        out.sort_unstable();
        out.dedup();
    }

    /// The polygons of the built parcels (by ascending id) and then of the taken land (by
    /// ascending owner) whose bounding boxes meet the box `b`, world millimetres: the built land
    /// the window rule of zoned open land reads (`docs/parcels.md` section 20.32, rule 4; every
    /// built parcel and taken land is zoned land of its own). `O(c log n + k v)` for the `c`
    /// cells of the box and the `k` polygons of `v` vertices found there.
    pub fn land_meeting(&self, world: &WorldFrame, b: [i64; 4]) -> Vec<Vec<Point>> {
        let meets = |polygon: &[Point]| {
            let (mut lo, mut hi) = ([i64::MAX; 2], [i64::MIN; 2]);
            for p in polygon {
                lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                hi = [hi[0].max(p[0]), hi[1].max(p[1])];
            }
            lo[0] <= b[2] && hi[0] >= b[0] && lo[1] <= b[3] && hi[1] >= b[1]
        };
        let mut found = Vec::new();
        self.in_box(world, b, &mut found);
        let mut out: Vec<Vec<Point>> = (found.iter())
            .filter_map(|id| self.records.get(id))
            .filter(|record| meets(&record.polygon))
            .map(|record| record.polygon.clone())
            .collect();
        self.taken_in_box(world, b, &mut found);
        for &owner in &found {
            out.extend(self.taken(owner).iter().filter(|p| meets(p)).cloned());
        }
        out
    }

    /// Every built parcel's polygon and every taken land polygon: the built land of the book
    /// from nothing (test builds' check). `O(n)`.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn all_land(&self) -> Vec<Vec<Point>> {
        let parcels = self.records.values().map(|record| record.polygon.clone());
        parcels.chain(self.taken.values().flatten().cloned()).collect()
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

/// The built parcels and taken land near a box, copied from the book ([`BuiltParcels::near`])
/// and not yet indexed by cell.
#[derive(Clone, Debug, Default)]
pub struct NearBuilt {
    next_id: u64,
    records: Vec<(u64, BuiltRecord)>,
    taken: Vec<(u64, Vec<Vec<Point>>)>,
}

impl NearBuilt {
    /// The polygons copied: the built parcels and every piece of taken land.
    pub fn polygons(&self) -> usize {
        self.records.len() + self.taken.iter().map(|(_, land)| land.len()).sum::<usize>()
    }

    /// The copy as built parcels with their cell indices, under the book's ids. `O(k log k)` for
    /// the `k` polygons.
    pub fn index(self, world: &WorldFrame) -> BuiltParcels {
        let mut out = BuiltParcels {
            next_id: self.next_id,
            ..BuiltParcels::default()
        };
        for (id, record) in self.records {
            out.restore(world, id, record);
        }
        for (owner, land) in self.taken {
            out.set_taken(world, owner, land);
        }
        out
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

    // The copy near a box holds, under their ids, the built parcels and the taken land polygons
    // whose boxes meet it, so reads by a box inside it answer as the whole does for the land that
    // meets that box: what a block's cut keeps.
    #[test]
    fn the_copy_near_a_box_holds_the_land_that_meets_it() {
        let world = WorldFrame::new((0.0, 0.0), (2048.0, 2048.0));
        let square = |x: i64, y: i64, side: i64| BuiltRecord {
            polygon: vec![[x, y], [x + side, y], [x + side, y + side], [x, y + side]],
            land_use: LandUse::ResidentialLow,
            build_generation: 0,
        };
        let mut built = BuiltParcels::default();
        let a = built.insert(&world, square(10_000, 10_000, 20_000));
        // in the box's world cell, outside the box
        let b = built.insert(&world, square(300_000, 20_000, 30_000));
        let c = built.insert(&world, square(1_100_000, 1_100_000, 20_000));
        let land = |x: i64| vec![square(x, 40_000, 10_000).polygon];
        built.set_taken(&world, 7, land(60_000));
        built.set_taken(&world, 8, land(400_000));
        built.set_taken(&world, 9, land(1_500_000));
        let near = built.near(&world, [0, 0, 100_000, 100_000]).index(&world);
        assert_eq!(near.next_id(), built.next_id());
        let ids: Vec<u64> = near.iter().map(|(id, _)| id).collect();
        assert_eq!(ids, [a]);
        assert_eq!(near.get(a), built.get(a));
        assert!(near.get(b).is_none() && near.get(c).is_none());
        assert_eq!(near.taken(7), built.taken(7));
        assert!(near.taken(8).is_empty() && near.taken(9).is_empty());
        let mut found = Vec::new();
        near.in_box(&world, [20_000, 20_000, 90_000, 90_000], &mut found);
        assert_eq!(found, [a]);
        near.taken_in_box(&world, [20_000, 20_000, 90_000, 90_000], &mut found);
        assert_eq!(found, [7]);
    }
}
