// SPDX-License-Identifier: GPL-3.0-or-later

//! What the city's schools (`ECON-78`) and hospitals (`CIV-04`) share: a resident takes the free
//! place or bed that is the quickest on foot from its home, and a day there counts only while the
//! building has half the workers those it looks after fund.

use std::cell::Cell;

use super::HouseholdSystem;
use super::candidate_visits::CandidateVisits;
use super::destinations::DestinationIndex;
use super::metrics::{
    economy_profile_for_building, physical_worker_capacity_for_profile, positions_for_people_served,
};
use super::replenishment::{
    ModeBounds, QuickestScanCounts, QuickestSearch, ShoppingRoutes, ShoppingShortlist,
    prepare_walking_access, scan_quickest,
};
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::economy::agents::AgentSystem;
use crate::simulation::economy::definitions::RuntimeEconomyCatalog;
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::types::TransitFlags;

/// Whether `building` has at least half the workers its pupils or patients fund; `None` for a
/// building that has neither. Read from the jobs held, not from who is there. O(1).
pub(super) fn has_half_its_staff(
    catalog: &RuntimeEconomyCatalog,
    building: &Building,
) -> Option<bool> {
    let profile = economy_profile_for_building(catalog, building)?;
    let funded = positions_for_people_served(building, profile)?
        .min(physical_worker_capacity_for_profile(building, profile));
    Some(building.worker_count * 2 >= funded)
}

impl HouseholdSystem {
    /// The building of `index` with a free place, by `free_places` (`None` for one that takes
    /// nobody), that is the quickest on foot from building `home`, ties to the lower building index,
    /// by [`scan_quickest`] with `bounds`; no distance limit. `own`, the place held now or
    /// `usize::MAX`, is the time to beat. Also whether a quicker building than `own` is full.
    /// O(inspected buildings) and one trip estimate per building inside the scan's bound,
    /// allocation-free.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn quickest_place(
        &self,
        home: usize,
        own: usize,
        index: &DestinationIndex,
        bounds: ModeBounds,
        free_places: impl Fn(usize) -> Option<u32>,
        agents: &AgentSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> (Option<usize>, bool) {
        let has_place = own != usize::MAX;
        let walking = self.job_funding.customers.walking_proofs(network);
        let access =
            walking.map(|walking| prepare_walking_access(home, allocator, network, graph, walking));
        let routes = ShoppingRoutes {
            mobility: None,
            origin_idx: home,
            home_idx: home,
            has_car: false,
            walking,
            origin: access,
            home: access,
            allocator,
            transit_network: network,
            graph,
            pathfind_count: &agents.pathfind_count,
        };
        let has_free = |building| free_places(building).is_some_and(|free| free > 0);
        let mut quickest = ShoppingShortlist::<1>::default();
        let own_time = has_place.then(|| routes.seconds(own)).flatten();
        if let Some(time) = own_time {
            quickest.insert(0, own, f32::from(time));
        }
        let quicker_full = Cell::new(false);
        let search = QuickestSearch::new(allocator, home, home, false, bounds);
        CandidateVisits::with(|visits| {
            visits.begin_query(index.entries.len());
            let foot = self.destination_topology.foot();
            scan_quickest(
                &index.foot_buckets,
                foot.building_components(allocator, graph, home, TransitFlags::FOOT),
                &search,
                allocator,
                usize::MAX,
                &mut quickest,
                visits,
                &mut [0; 2],
                &mut QuickestScanCounts::default(),
                |position| {
                    let building = allocator
                        .building_handles
                        .resolve(index.entries.get(position)?.building)?;
                    // A full one is timed only for who may go on asking for it.
                    let free = free_places(building)?;
                    (free > 0 || has_place).then_some(building)
                },
                |building| {
                    let time = routes.seconds(building)?;
                    if building != own
                        && !has_free(building)
                        && own_time.is_none_or(|own_time| (time, building) < (own_time, own))
                    {
                        quicker_full.set(true);
                    }
                    Some(time)
                },
                |building| has_free(building) && routes.feasible(building),
            );
        });
        (quickest.first(), quicker_full.get())
    }
}
