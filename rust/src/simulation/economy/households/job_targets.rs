// SPDX-License-Identifier: GPL-3.0-or-later

//! The route targets of the job board's workplaces, searched ahead of the job searches that
//! quote them (`PERF-47`, `docs/simulation.md#snapshots`).
//!
//! A commute quote needs one backward search from each arrival end of the workplace. Those are
//! kept in [`SharedNetworkQuotes`] while the network's metric holds, so a new board searches only
//! the ends it adds. Every slot walks the members of the board in use and of the one being swept
//! that it has not seen under this metric, and searches at most [`TARGET_SEARCHES_PER_SLOT`] ends
//! still missing. A job search that comes first to an end searches it itself, with the same
//! answer, so nothing here changes a result and nothing is saved: a load prepares the boards
//! before its first slot.

use super::HouseholdSystem;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::agents::MODE_CAR;
use crate::simulation::economy::agents::tick::{BuildingTripEnds, SharedNetworkQuotes};
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::parking::ParkingSystem;

/// Backward searches a slot runs ahead of the job searches, and board members it looks at. A
/// search takes about 20 µs at 30,000 residents, so a slot spends at most 0.6 ms of one worker;
/// an hour's 960 slots reach 30,720 ends, twelve times what that city's 490 open workplaces
/// have, and a new metric is caught up with in five game minutes there.
pub(crate) const TARGET_SEARCHES_PER_SLOT: usize = 32;

/// How far the boards' members were walked under one metric; derived, never saved.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct JobTargetCursor {
    // CCH build and metric revision the walked members' ends were kept under.
    metric: Option<(u32, u64)>,
    // Members walked of the boards of these absolute hours.
    walked: [(u64, usize); 2],
}

impl JobTargetCursor {
    fn walked(&self, hour: u64) -> usize {
        self.walked
            .iter()
            .find(|(walked_hour, _)| *walked_hour == hour)
            .map_or(0, |&(_, members)| members)
    }
}

/// Keeps the arrival ends of workplace `building` (a handle's bits), whose trips end at `ends`,
/// as targets for the board of hour `hour`: its walking ends, and where cars park for it or,
/// without parking, its driving ends. O(ends).
pub(super) fn keep_workplace_targets(
    building: u64,
    ends: &BuildingTripEnds,
    hour: u64,
    quotes: &mut SharedNetworkQuotes,
    network: &TransitNetwork,
    parking: Option<&ParkingSystem>,
) {
    for mode in 0..2 {
        if mode == MODE_CAR
            && let Some(parking) = parking
        {
            if let Some(ends) = parking.economy_ends(building) {
                quotes.add_targets(mode, ends.targets.iter().copied(), hour, network);
            }
        } else {
            quotes.add_targets(
                mode,
                ends.network_targets(mode).into_iter().flatten(),
                hour,
                network,
            );
        }
    }
}

impl HouseholdSystem {
    /// Looks at up to `limit` members of the two job boards not walked under this metric yet and
    /// searches up to `limit` of the ends still missing; returns the searches. A slot passes
    /// [`TARGET_SEARCHES_PER_SLOT`], a load everything. O(limit), and O(1) once both boards are
    /// walked and their ends searched.
    pub(crate) fn prepare_job_targets(
        &mut self,
        limit: usize,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
        parking: Option<&ParkingSystem>,
    ) -> usize {
        let quotes = &mut self.workplace_network_quotes;
        quotes.sync(network);
        let metric = Some((
            network.cch_graph.build_generation,
            network.cch_graph.metric_revision,
        ));
        let cursor = if self.job_targets.metric == metric {
            self.job_targets
        } else {
            JobTargetCursor::default()
        };
        let mut looked = 0;
        self.job_targets = JobTargetCursor {
            metric,
            walked: self.job_board.boards().map(|(hour, members)| {
                let mut walked = cursor.walked(hour).min(members.len());
                while walked < members.len()
                    && looked < limit
                    && quotes.unsearched_targets() < limit
                {
                    let building = members[walked];
                    if let Some(idx) = allocator.building_handles.resolve(building) {
                        let ends = BuildingTripEnds::destination(idx, allocator, network, graph);
                        keep_workplace_targets(
                            building.to_bits(),
                            &ends,
                            hour,
                            quotes,
                            network,
                            parking,
                        );
                    }
                    walked += 1;
                    looked += 1;
                }
                (hour, walked)
            }),
        };
        quotes.search_targets(network, limit)
    }
}
