// SPDX-License-Identifier: GPL-3.0-or-later

//! Proposed doors kept between planning passes (`PERF-38`).
//!
//! Every hour the commercial plan proves its candidates again on every free parcel, and each
//! proof derives the proposed building's door and projects the door's car lanes for its carrier
//! quote. A free parcel's door is a function of its plot in the book, the registry, the network
//! topology and the lanes: the inputs whose revisions rebuild every prepared site row
//! (`supply/site_rows.rs`), and the book's free parcels. The table is kept under those and
//! dropped whole when one moves; any other land's door (a replacement's) is derived each time.
//! Nothing here is saved: a load derives the doors of the assets its first plans propose
//! ([`DemandSystem::warm_free_land_doors`](crate::simulation::economy::demand::DemandSystem),
//! `PERF-45`). The zoning lots' table went with the lots (`PARCEL-12` round Z2a1).

use super::site_rows::{FULL_FIELDS, site_rows_key};
use crate::simulation::buildings::allocator::{
    BuildingAllocator, BuildingEntrance, FreightEntranceAccess, LandId, free_land_available,
};
use crate::simulation::economy::demand::actions::DemandSpawnCandidatesByUse;
use crate::simulation::network::{TransitNetwork, graph::RegionGraph};
use crate::simulation::parcels::book::ParcelBook;
use std::collections::HashMap;

/// Each free parcel's proposed doors with their freight access, under the revisions they follow.
#[derive(Default)]
pub(in crate::simulation::economy::demand) struct SiteDoors {
    // The site-row revisions the doors were derived under; a change drops them all, which also
    // bounds the table by the free parcels of one revision and their land uses' assets.
    key: [u64; FULL_FIELDS],
    // Free land of the parcel system (round G2): by its land id, the door of each asset
    // proposed on it, also dropped whenever the book's free parcels change (a neighbour built,
    // a repaint), since a free parcel's plot is a preview of the book as it stands.
    free_land: HashMap<LandId, Vec<KeptDoor>>,
    free_land_read: Option<u64>,
}

struct KeptDoor {
    asset: String,
    // `None` where the allocator derives no door (the asset's plot does not stand on the lot).
    door: Option<(BuildingEntrance, FreightEntranceAccess)>,
}

impl SiteDoors {
    /// The door of `asset` on lot `parcel` and its freight access, as
    /// [`BuildingAllocator::demand_site_entrance`] and [`FreightEntranceAccess::new`] derive
    /// them now; `None` where the allocator derives no door. A free lot's kept answer, a door
    /// or none, is returned without deriving or projecting: O(assets on the lot) after one
    /// parcel lookup. Otherwise the door is derived and its lanes projected, and a free lot's
    /// answer is kept, which alone allocates.
    pub(in crate::simulation::economy::demand) fn door(
        &mut self,
        parcel: LandId,
        asset: &str,
        allocator: &BuildingAllocator,
        parcels: Option<&ParcelBook>,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Option<(BuildingEntrance, FreightEntranceAccess)> {
        let key = site_rows_key(allocator, network, 0);
        let key: [u64; FULL_FIELDS] = key[..FULL_FIELDS].try_into().unwrap();
        if key != self.key {
            self.free_land.clear();
            self.key = key;
        }
        let read = parcels.map(ParcelBook::free_revision);
        if read != self.free_land_read {
            self.free_land.clear();
            self.free_land_read = read;
        }
        // Free land of the parcel system the book holds (round G2); any other land's door is
        // derived each time.
        let free = free_land_available(parcel, parcels);
        if free
            && let Some(kept) = (self.free_land)
                .get(&parcel)
                .and_then(|doors| doors.iter().find(|door| door.asset == asset))
        {
            return kept.door.clone();
        }
        let door = derive_door(parcel, asset, allocator, parcels, network, graph);
        if free {
            self.free_land.entry(parcel).or_default().push(KeptDoor {
                asset: asset.to_owned(),
                door: door.clone(),
            });
        }
        door
    }
}

// The door of `asset` on `parcel` and its freight access, derived and projected now.
fn derive_door(
    parcel: LandId,
    asset: &str,
    allocator: &BuildingAllocator,
    parcels: Option<&ParcelBook>,
    network: &TransitNetwork,
    graph: &RegionGraph,
) -> Option<(BuildingEntrance, FreightEntranceAccess)> {
    allocator
        .demand_site_entrance(parcel, asset, parcels, graph, &network.lane_system)
        .map(|entrance| {
            let access = FreightEntranceAccess::new(&entrance, network, graph);
            (entrance, access)
        })
}

/// Test builds: the doors one planning pass derived itself, which every probe of the pass compares
/// its kept door with. It lives and dies with the pass's [`SiteSupply`](super::SiteSupply), which
/// borrows every input of a door for as long, so a second derivation in one pass could only repeat
/// the first.
#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub(super) struct FreshDoors(HashMap<LandId, Vec<KeptDoor>>);

#[cfg(any(test, feature = "test-support"))]
impl FreshDoors {
    /// The door of `asset` on `parcel`, derived without reading a kept one. O(assets asked on the
    /// parcel) once the pass has it.
    pub(super) fn door(
        &mut self,
        parcel: LandId,
        asset: &str,
        allocator: &BuildingAllocator,
        parcels: Option<&ParcelBook>,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Option<&(BuildingEntrance, FreightEntranceAccess)> {
        let doors = self.0.entry(parcel).or_default();
        let at = doors.iter().position(|door| door.asset == asset).unwrap_or_else(|| {
            doors.push(KeptDoor {
                asset: asset.to_owned(),
                door: derive_door(parcel, asset, allocator, parcels, network, graph),
            });
            doors.len() - 1
        });
        doors[at].door.as_ref()
    }
}

impl crate::simulation::economy::demand::DemandSystem {
    /// Derives and keeps the door of each free business lot's preferred asset, as the first
    /// commercial and industrial plans after a load will ask for them (`PERF-45`). Load only:
    /// O(candidates), each one derivation and its lane projection.
    pub fn warm_free_land_doors(
        &mut self,
        candidates: &DemandSpawnCandidatesByUse,
        allocator: &BuildingAllocator,
        parcels: Option<&ParcelBook>,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        let doors = &mut self.construction_execution.reservations.doors;
        for candidate in candidates.commercial.iter().chain(&candidates.industrial) {
            let action = &candidate.action;
            doors.door(
                action.parcel_id, &action.asset_id, allocator, parcels, network, graph,
            );
        }
    }

    /// How many free parcels of the parcel system have a kept door now.
    #[cfg(any(test, feature = "test-support"))]
    pub fn kept_free_land_doors_for_test(&self) -> usize {
        self.construction_execution.reservations.doors.free_land.len()
    }

    /// Derives and keeps the door of `asset` on free land `parcel`, as a business plan's probe
    /// of it does (`PERF-38`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn keep_free_land_door_for_test(
        &mut self,
        parcel: LandId,
        asset: &str,
        allocator: &BuildingAllocator,
        parcels: &ParcelBook,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        let doors = &mut self.construction_execution.reservations.doors;
        doors.door(parcel, asset, allocator, Some(parcels), network, graph);
    }
}
