// SPDX-License-Identifier: GPL-3.0-or-later

//! Proposed doors kept between planning passes (`PERF-38`).
//!
//! Every hour the commercial plan proves its candidates again on every free lot, and each proof
//! derives the proposed building's door and projects the door's car lanes for its carrier
//! quote. A free lot's door is a function of its parcel and the cells beside its front row, the
//! registry, the network topology and the lanes: exactly the inputs whose revisions rebuild
//! every prepared site row (`supply/site_rows.rs`). The table is kept under those revisions and
//! dropped whole when one moves; an occupied lot's door (a replacement's) is derived each time.
//! Nothing here is saved: a load derives the table again
//! ([`DemandSystem::warm_site_doors`](crate::simulation::economy::demand::DemandSystem::warm_site_doors)).

use super::site_rows::{FULL_FIELDS, site_rows_key};
use crate::simulation::buildings::allocator::{
    BuildingAllocator, BuildingEntrance, FreightEntranceAccess, LandId, LandKind,
    free_land_available,
};
use crate::simulation::network::{TransitNetwork, graph::RegionGraph};
use crate::simulation::parcels::book::ParcelBook;
use crate::simulation::zoning::ZoningSystem;
use std::collections::HashMap;

/// Each free lot's proposed doors with their freight access, under the revisions they follow.
#[derive(Default)]
pub(in crate::simulation::economy::demand) struct SiteDoors {
    // By the lot's land id, the door of each asset proposed on the free lot.
    lots: HashMap<LandId, Vec<KeptDoor>>,
    // The site-row revisions the doors were derived under; a change drops them all, which also
    // bounds the table by the free lots of one revision and their profiles' assets.
    key: [u64; FULL_FIELDS],
    // Free land of the parcel system (round G2): its doors, kept as the lots' are, and also
    // dropped whenever the book's free parcels change (a neighbour built, a repaint), since a
    // free parcel's plot is a preview of the book as it stands.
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
    #[allow(clippy::too_many_arguments)]
    pub(in crate::simulation::economy::demand) fn door(
        &mut self,
        parcel: LandId,
        asset: &str,
        allocator: &BuildingAllocator,
        zoning: &ZoningSystem,
        parcels: Option<&ParcelBook>,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Option<(BuildingEntrance, FreightEntranceAccess)> {
        let key = site_rows_key(allocator, zoning, network, 0);
        let key: [u64; FULL_FIELDS] = key[..FULL_FIELDS].try_into().unwrap();
        if key != self.key {
            self.lots.clear();
            self.free_land.clear();
            self.key = key;
        }
        let read = parcels.map(ParcelBook::free_revision);
        if read != self.free_land_read {
            self.free_land.clear();
            self.free_land_read = read;
        }
        // A free lot, or free land of the parcel system the book holds (round G2); a built
        // parcel's or a lot's that went is derived each time.
        let free = free_land_available(parcel, zoning, parcels);
        let table = match parcel.kind() {
            LandKind::Free(_) => &mut self.free_land,
            _ => &mut self.lots,
        };
        if free
            && let Some(kept) = table
                .get(&parcel)
                .and_then(|doors| doors.iter().find(|door| door.asset == asset))
        {
            return kept.door.clone();
        }
        let door = allocator
            .demand_site_entrance(parcel, asset, zoning, parcels, graph, &network.lane_system)
            .map(|entrance| {
                let access = FreightEntranceAccess::new(&entrance, network, graph);
                (entrance, access)
            });
        if free {
            table.entry(parcel).or_default().push(KeptDoor {
                asset: asset.to_owned(),
                door: door.clone(),
            });
        }
        door
    }
}

impl crate::simulation::economy::demand::DemandSystem {
    /// How many free parcels of the parcel system have a kept door now.
    #[cfg(test)]
    pub(crate) fn kept_free_land_doors_for_test(&self) -> usize {
        self.construction_execution.reservations.doors.free_land.len()
    }

    /// Derives and keeps the door of `asset` on free land `parcel`, as a business plan's probe
    /// of it does (`PERF-38`).
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn keep_free_land_door_for_test(
        &mut self,
        parcel: LandId,
        asset: &str,
        allocator: &BuildingAllocator,
        zoning: &ZoningSystem,
        parcels: &ParcelBook,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        let doors = &mut self.construction_execution.reservations.doors;
        doors.door(parcel, asset, allocator, zoning, Some(parcels), network, graph);
    }

    /// Derives at load the doors the first business plans would derive (`PERF-38`): every
    /// asset of a free commercial or industrial lot's profile, as its proofs probe them. The
    /// table is unsaved, so without this the first commercial plan after a load derives every
    /// lot's doors (about 4 ms at 30k). Kept doors equal derived ones, so this changes no plan.
    /// O(P × A) for P free lots and A assets a lot; load only.
    pub(crate) fn warm_site_doors(
        &mut self,
        allocator: &BuildingAllocator,
        zoning: &ZoningSystem,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        use crate::simulation::zoning::ZoneType;
        let catalog = self.shared_runtime_catalog();
        let assets = allocator.collect_spawn_asset_candidates_by_profile(zoning, &catalog);
        let doors = &mut self.construction_execution.reservations.doors;
        for parcel in zoning
            .parcels()
            .iter()
            .filter(|parcel| parcel.is_available())
        {
            let business = zoning
                .profiles
                .profile_by_runtime_id(parcel.zone_profile_runtime_id())
                .is_some_and(|profile| {
                    matches!(
                        profile.zone_type,
                        ZoneType::Commercial | ZoneType::Industrial
                    )
                });
            let Some(candidates) = assets
                .get(&parcel.zone_profile_runtime_id())
                .filter(|_| business)
            else {
                continue;
            };
            for asset in candidates.assets() {
                doors.door(parcel.id().into(), asset, allocator, zoning, None, network, graph);
            }
        }
    }
}
