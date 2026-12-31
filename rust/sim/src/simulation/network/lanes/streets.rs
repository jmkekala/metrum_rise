// SPDX-License-Identifier: GPL-3.0-or-later

//! Streets as a sweeper sees them (`TRAFFIC-61`): one direction of a road between two junctions,
//! known by where its kerb lane is, as ids move when roads are rebuilt. The lanes note the streets
//! that road edits make (`CIV-10`), since every edit rebuilds lanes here.

use std::collections::{BTreeSet, HashSet};

use super::{Lane, LaneSystem, LaneType};

/// A street's name while its road stays: where the middle of its kerb lane `lane` is, to the metre.
pub fn street_key(lane: &Lane) -> u64 {
    let middle = lane.geometry[lane.geometry.len() / 2];
    let (x, z) = (middle.x.round() as i32, middle.z.round() as i32);
    (u64::from(x as u32) << 32) | u64::from(z as u32)
}

impl LaneSystem {
    /// The outermost car lane of road `edge` in one direction. O(lanes of the road).
    pub fn kerb_lane(&self, edge: usize, forward: bool) -> Option<&Lane> {
        (self.edge_lanes.get(&edge)?.iter().map(|&id| &self.lanes[id]))
            .filter(|l| l.lane_type == LaneType::Vehicle && l.is_fwd == forward && l.geometry.len() > 1)
            .max_by_key(|l| if l.lane_idx < 0 { -1 - i32::from(l.lane_idx) } else { i32::from(l.lane_idx) })
    }

    /// The streets that road edits made since the last call, by [`street_key`], ascending. A street
    /// an edit rebuilt where it was is none. O(those streets).
    pub fn take_new_streets(&mut self) -> BTreeSet<u64> {
        std::mem::take(&mut self.new_streets)
    }

    fn streets_of<'a>(&'a self, edges: &'a [usize]) -> impl Iterator<Item = u64> + 'a {
        (edges.iter().flat_map(|&edge| [(edge, true), (edge, false)]))
            .filter_map(|(edge, forward)| self.kerb_lane(edge, forward).map(street_key))
    }

    // The streets of roads `edges` before their lanes are rebuilt, but for those that are new
    // themselves, as an edit may rebuild a road more than once. O(the roads' lanes).
    pub(super) fn retiring_streets(&mut self, edges: &[usize]) -> HashSet<u64> {
        let mut old: HashSet<u64> = self.streets_of(edges).collect();
        old.retain(|street| !self.new_streets.remove(street));
        old
    }

    // Notes the streets of the rebuilt roads `edges` that are not among the `old`. O(the roads'
    // lanes).
    pub(super) fn note_new_streets(&mut self, edges: &[usize], old: &HashSet<u64>) {
        let new: Vec<u64> = self.streets_of(edges).filter(|street| !old.contains(street)).collect();
        self.new_streets.extend(new);
    }
}
