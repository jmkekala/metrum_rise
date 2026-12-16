// SPDX-License-Identifier: GPL-3.0-or-later

//! Asset-independent parcel terrain checks using the shared grading solver and local cache.

use super::*;
use crate::simulation::buildings::allocator::site::zoning_support_footprint;
use crate::simulation::zoning::parcels::geometry_for_parcel;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ZoningSiteKey {
    parcel: u64,
    edge: usize,
    side: i8,
    replaced_building: Option<usize>,
    attachment: u32,
    cell_size: u32,
    footprint: [[u32; 2]; 4],
}

impl ZoningSiteKey {
    fn new(geometry: &ParcelGeometry, existing: Option<&ZoningParcel>, cell_size: f32) -> Self {
        Self {
            parcel: existing.map_or(0, |p| p.id().raw()),
            edge: geometry.edge_idx,
            side: geometry.side,
            replaced_building: existing.and_then(ZoningParcel::occupied_building),
            attachment: geometry.frontage_center_t.to_bits(),
            cell_size: cell_size.to_bits(),
            footprint: zoning_support_footprint(geometry).map(|p| [p.x.to_bits(), p.y.to_bits()]),
        }
    }
}

/// Parcel poses share terrain results across all profiles and installed asset selections.
#[derive(Default)]
pub(super) struct ZoningSiteCache {
    entries: Mutex<HashMap<ZoningSiteKey, CachedSite>>,
}

impl ZoningSiteCache {
    /// Removes obsolete stored-parcel poses during the existing hourly cache maintenance pass.
    pub(super) fn prune(&self, zoning: &ZoningSystem) {
        self.entries.lock().unwrap().retain(|key, _| {
            zoning.parcel_by_raw_id(key.parcel).is_some_and(|p| {
                *key == ZoningSiteKey::new(
                    &geometry_for_parcel(p),
                    Some(p),
                    zoning.config.zone_cell_m,
                )
            })
        });
    }
}
