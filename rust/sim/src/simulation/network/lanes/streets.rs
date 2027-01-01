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
    /// an edit rebuilt where it was is none; one that a later edit took away again is, so that what
    /// several edits make does not hang on how often this is asked between them. O(those streets).
    pub fn take_new_streets(&mut self) -> BTreeSet<u64> {
        std::mem::take(&mut self.new_streets)
    }

    // The streets of roads `edges` as their lanes are now. O(the roads' lanes).
    pub(super) fn streets_of(&self, edges: &[usize]) -> HashSet<u64> {
        (edges.iter().flat_map(|&edge| [(edge, true), (edge, false)]))
            .filter_map(|(edge, forward)| self.kerb_lane(edge, forward).map(street_key))
            .collect()
    }

    // Notes the streets of the rebuilt roads `edges` that are not among the `old`. O(the roads'
    // lanes).
    pub(super) fn note_new_streets(&mut self, edges: &[usize], old: &HashSet<u64>) {
        let now = self.streets_of(edges);
        self.new_streets.extend(now.difference(old));
    }
}
