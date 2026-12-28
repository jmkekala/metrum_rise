// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `parcel_life_cases` that other test modules use too.

use crate::nodes::sim::core::state::SimCore;
use crate::simulation::buildings::allocator::LandKind;
use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::HOUSE;

// The built parcel of building `index`.
pub(super) fn built_id(core: &SimCore, index: usize) -> u64 {
    match core.allocator.buildings[index].parcel_id.kind() {
        LandKind::Built(id) => id,
        other => panic!("building {index} stands on {other:?}"),
    }
}

pub(super) fn index_of(core: &SimCore, bits: u64) -> Option<usize> {
    (core.allocator.building_handles)
        .resolve(crate::simulation::core::handles::Handle::from_bits(bits))
}

// The registry of `core` less the asset `left_out`, or with its lot one cell deeper.
pub(super) fn changed_pack(
    core: &SimCore,
    asset: &str,
    deeper: bool,
) -> Vec<(String, crate::assets::AssetManifest, String)> {
    let registry = &core.allocator.registry;
    let mut ids: Vec<&str> = registry.qualified_ids().collect();
    ids.sort_unstable();
    ids.into_iter()
        .filter(|&id| deeper || id != asset)
        .map(|id| {
            let entry = registry.get(id).unwrap();
            let mut manifest = entry.manifest.clone();
            if id == asset {
                manifest.building.as_mut().unwrap().lot_depth_cells += 1;
            }
            (entry.pack_id.clone(), manifest, entry.asset_dir.clone())
        })
        .collect()
}

// A house landed by growth's spawn on every free parcel of the house block that takes one, whole
// or on a lot cut of it. Their handle bits, and whether each stands on a lot.
pub(super) fn landed(core: &mut SimCore) -> Vec<(u64, bool)> {
    use crate::simulation::economy::demand::DemandSpawnAction;
    use crate::simulation::parcels::geom::twice_area;
    core.adopt_book_and_seal_take();
    let block = crate::nodes::sim::city_tests::parcel_book::fixtures::block_at(core, -100.0, -100.0);
    let entry = core.parcels.free_block(block).unwrap();
    let parcels: Vec<_> = (entry.keys.iter().zip(entry.free_parcels()))
        .map(|(&key, parcel)| (key, twice_area(&parcel.polygon)))
        .collect();
    let mut houses = Vec::new();
    for (key, area) in parcels {
        let action = DemandSpawnAction {
            parcel_id: crate::simulation::buildings::allocator::LandId::free(key),
            asset_id: HOUSE.to_owned(),
        };
        let placed = core.allocator.execute_parcel_spawn(
            &mut core.parcels,
            &action,
            Some(action.parcel_id.raw()),
            core.config.zone_cell_m,
            &core.zone_profiles,
            &core.region_graph,
            &core.transit_network.roadbed,
            &core.heightmap,
            core.demand.runtime_catalog(),
            core.demand.runtime_tuning(),
        );
        if let Ok(index) = placed {
            let built = &core.parcels.built().get(built_id(core, index)).unwrap().polygon;
            houses.push((bits(core, index), twice_area(built) < area));
        }
    }
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    core.adopt_book_and_seal_take();
    houses
}

// The handle bits of building `index`.
pub(super) fn bits(core: &SimCore, index: usize) -> u64 {
    core.allocator.building_handles.handle(index).to_bits()
}
