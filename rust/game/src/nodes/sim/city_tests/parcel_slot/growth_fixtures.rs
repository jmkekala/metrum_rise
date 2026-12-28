// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `growth_tests` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::{
    BuildingSiteEnvironment, DemandSpawnPlacementRejection,
};
use crate::simulation::economy::demand::{DemandSpawnAction, DemandSpawnCandidatesByUse};

// The hour's scan of the town, as a zone slot's setup makes it (every zone at once).
pub(super) fn scan(core: &mut SimCore) -> DemandSpawnCandidatesByUse {
    core.adopt_book_and_seal_take();
    core.transit_network
        .roadbed
        .compile_dirty(&core.region_graph);
    let catalog = core.demand.shared_runtime_catalog();
    core.allocator.collect_demand_spawn_candidates_by_use(
        core.config.zone_cell_m,
        &core.zone_profiles,
        &core.region_graph,
        &catalog,
        &[],
        BuildingSiteEnvironment {
            road_surface: &core.transit_network.roadbed,
            terrain: &core.heightmap,
            parcels: Some(&core.parcels),
        },
    )
}

// A queued spawn at its minute, as the game executes it (`execute_seeded_demand_spawn_action`
// through the book), its applicant stream seeded with its land.
pub(super) fn execute(
    core: &mut SimCore,
    action: &DemandSpawnAction,
) -> Result<usize, DemandSpawnPlacementRejection> {
    core.adopt_book_and_seal_take();
    let result = core.allocator.execute_parcel_spawn(
        &mut core.parcels,
        action,
        Some(action.parcel_id.raw()),
        core.config.zone_cell_m,
        &core.zone_profiles,
        &core.region_graph,
        &core.transit_network.roadbed,
        &core.heightmap,
        core.demand.runtime_catalog(),
        core.demand.runtime_tuning(),
    );
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    core.adopt_book_and_seal_take();
    result
}
