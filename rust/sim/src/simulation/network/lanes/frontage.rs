// SPDX-License-Identifier: GPL-3.0-or-later

//! The lanes each road's frontage uses, kept by road and side: every car and walker on a parking
//! leg looks its entrance's lanes up each tick (`PERF-33`), and they follow from the road's lanes
//! alone.

use super::{LaneSystem, LaneType};
use crate::simulation::network::graph::{Edge, RegionGraph};
use crate::simulation::network::types::TransitType;
use rayon::prelude::*;

const NO_LANE: usize = usize::MAX;

/// The frontage lane ids of one edge, `[forward, backward]`, from one pass over its lanes
/// (`LaneSystem::frontage_lanes`); `usize::MAX` for none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FrontageLanes {
    /// Each direction's foot lane at the scanned index, where it is the only one there.
    pub(crate) foot: [usize; 2],
    /// Each direction's outermost vehicle lane ([`vehicle_lane_better`]).
    pub(crate) car: [usize; 2],
}

/// Every edge's frontage lanes on its sides -1 and 1 as last built, with the lane revision, lane
/// count and edge count they were built for.
#[derive(Default)]
pub(super) struct FrontageTable {
    built_for: Option<(u64, usize, usize)>,
    // The foot lanes on side -1, on side 1, then the vehicle lanes; `u32::MAX` for none.
    rows: Vec<[[u32; 2]; 3]>,
}

impl LaneSystem {
    /// Rebuilds the frontage lanes when the lanes changed since the last build: O(lanes) on the
    /// shared pool, else O(1).
    pub(crate) fn refresh_frontage_lanes(&mut self, graph: &RegionGraph) {
        let key = (self.revision, self.lanes.len(), graph.edge_count());
        if self.frontage.built_for == Some(key) {
            return;
        }
        let short = |ids: [usize; 2]| ids.map(|id| u32::try_from(id).unwrap_or(u32::MAX));
        let mut rows = std::mem::take(&mut self.frontage.rows);
        crate::thread_pools::install(|| {
            (0..graph.edge_count())
                .into_par_iter()
                .with_min_len(1_024)
                .map(|id| {
                    let [left, right] =
                        [-1, 1].map(|side| self.scan_frontage_lanes(id, graph.edge(id), side));
                    [short(left.foot), short(right.foot), short(left.car)]
                })
                .collect_into_vec(&mut rows);
        });
        self.frontage = FrontageTable { built_for: Some(key), rows };
    }

    /// The lanes a frontage on side `side` of `edge`, numbered `edge_idx`, uses: a foot lane where
    /// it is the only one of its direction at the sidewalk index (0 on a footpath, `side x 100`
    /// beside a road), a vehicle lane by [`vehicle_lane_better`]'s order. O(1) while the lanes are
    /// those of the last tick, else O(lanes on the edge); allocation-free.
    #[inline]
    pub(crate) fn frontage_lanes(&self, edge_idx: usize, edge: &Edge, side: i8) -> FrontageLanes {
        let current = self
            .frontage
            .built_for
            .is_some_and(|(revision, lanes, _)| (revision, lanes) == (self.revision, self.lanes.len()));
        if current
            && side.abs() == 1
            && let Some(row) = self.frontage.rows.get(edge_idx)
        {
            let long = |ids: [u32; 2]| ids.map(|id| if id == u32::MAX { NO_LANE } else { id as usize });
            let found = FrontageLanes {
                foot: long(row[usize::from(side == 1)]),
                car: long(row[2]),
            };
            #[cfg(any(test, feature = "test-support"))]
            debug_assert_eq!(found, self.scan_frontage_lanes(edge_idx, edge, side));
            return found;
        }
        self.scan_frontage_lanes(edge_idx, edge, side)
    }

    fn scan_frontage_lanes(&self, edge_idx: usize, edge: &Edge, side: i8) -> FrontageLanes {
        let mut found = FrontageLanes {
            foot: [NO_LANE; 2],
            car: [NO_LANE; 2],
        };
        let Some(edge_lanes) = self.edge_lanes.get(&edge_idx) else {
            return found;
        };
        let foot_idx = if edge.primary_type == TransitType::Foot {
            0
        } else {
            side.wrapping_mul(100)
        };
        let mut foot_count = [0u32; 2];
        let mut best_idx = [i8::MIN, i8::MAX];
        for &lane_id in edge_lanes {
            let lane = &self.lanes[lane_id];
            let dir = usize::from(!lane.is_fwd);
            if lane.lane_type == LaneType::Foot && lane.lane_idx == foot_idx {
                foot_count[dir] += 1;
                found.foot[dir] = lane_id;
            } else if lane.lane_type == LaneType::Vehicle
                && vehicle_lane_better(
                    lane.is_fwd,
                    lane.lane_idx,
                    lane_id,
                    best_idx[dir],
                    found.car[dir],
                )
            {
                best_idx[dir] = lane.lane_idx;
                found.car[dir] = lane_id;
            }
        }
        for (foot, count) in found.foot.iter_mut().zip(foot_count) {
            if count != 1 {
                *foot = NO_LANE;
            }
        }
        found
    }
}

/// Whether vehicle lane `lane_id` at index `lane_idx` beats the best so far (`best_idx`,
/// `best_lane`) in its direction: the outermost index, then the lowest id.
pub(crate) fn vehicle_lane_better(
    is_fwd: bool,
    lane_idx: i8,
    lane_id: usize,
    best_idx: i8,
    best_lane: usize,
) -> bool {
    if is_fwd {
        lane_idx > best_idx || (lane_idx == best_idx && lane_id < best_lane)
    } else {
        lane_idx < best_idx || (lane_idx == best_idx && lane_id < best_lane)
    }
}
