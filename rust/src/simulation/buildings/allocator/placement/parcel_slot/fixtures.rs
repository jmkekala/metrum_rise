// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `parcel_slot::tests` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::placement::parcel_slot::ParcelSlotRejection;
use crate::simulation::parcels::book::fixtures::{block_at, fill, grid_city_of};
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::joined::PlotRequest;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::types::Point;
use std::collections::BTreeMap;

pub(crate) const HOUSE: &str = "kuopio-test:building.residential.house_1";

pub(crate) const HOUSE_LEFT: &str = "kuopio-test:building.residential.house_1_left";

pub(crate) const HOUSE_RIGHT: &str = "kuopio-test:building.residential.house_1_right";

pub(crate) const ROW: &str = "kuopio-test:building.residential.rowhouse_1";

pub(crate) const KIOSK: &str = "kuopio-test:building.commercial.kiosk_1";

pub(crate) const BARBER: &str = "kuopio-test:building.commercial.barber_1";

pub(crate) const PHARMACY: &str = "kuopio-test:building.commercial.pharmacy_1";

pub(crate) const GROCERY: &str = "kuopio-test:building.commercial.grocery_store_1";

pub(crate) const MACHINERY: &str = "kuopio-test:building.industrial.machinery_factory_1";

pub(crate) const FOOD: &str = "kuopio-test:building.industrial.food_processing_factory_1";

/// The rectangle `entry` asks of a parcel of `land_use` (`super::parcel_need`): a house's recipe
/// rectangle on residential-low land, else its own need; for the tests of other modules.
pub(crate) fn parcel_need_of(
    entry: &crate::assets::AssetEntry,
    land_use: LandUse,
) -> Option<crate::assets::asset::PlotNeed> {
    super::parcel_need(entry, land_use).map(|need| need.rect())
}

/// The land use each kind of the frozen pack stands on.
pub(crate) fn land_use_of(asset: &str) -> LandUse {
    match asset {
        ROW => LandUse::ResidentialMedium,
        KIOSK | BARBER | PHARMACY | GROCERY => LandUse::CommercialLow,
        MACHINERY | FOOD => LandUse::IndustrialLow,
        _ => LandUse::ResidentialLow,
    }
}

/// Places `asset` on the plot the book picks for its need in the painted block at `(x, z)`,
/// through the allocator's slot and placement, as growth will (round G2): the request keyed by
/// `key`. The building's index, or the refusal (`None` from the book: no plot).
pub(crate) fn place_at(
    core: &mut SimCore,
    asset: &str,
    (x, z): (f32, f32),
    key: u64,
) -> Result<usize, Option<ParcelSlotRejection>> {
    core.adopt_book_and_seal_take();
    let land_use = land_use_of(asset);
    let block = block_at(core, x, z);
    // a house on residential-low land asks its recipe rectangle (`PARCEL-13` round P13c)
    let need = (core.allocator.registry.get(asset))
        .and_then(|entry| super::parcel_need(entry, land_use))
        .expect("a zoned asset with a need")
        .rect();
    let request = PlotRequest::for_rect(need.width, need.depth, key);
    let book = &core.parcels;
    let plot = book.plot_for(block, &request, land_use).ok_or(None)?;
    let plot = book.plot_to_build(block, &plot, land_use).ok_or(None)?;
    let road_block = book.block(block).expect("a block").clone();
    let slot = core.allocator.resolve_parcel_slot(
        asset,
        &plot,
        &road_block,
        core.config.zone_cell_m,
        &core.zone_profiles,
        &core.region_graph,
        &core.transit_network.roadbed,
        &core.heightmap,
        core.demand.runtime_catalog(),
    );
    let slot = slot.map_err(Some)?;
    let index = core.allocator.place_on_parcel(
        &mut core.parcels,
        slot,
        core.demand.runtime_catalog(),
        core.demand.runtime_tuning(),
    );
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    Ok(index)
}

/// Replaces the registry with the frozen test pack's stock and its kiosk (`ZONE-28`).
pub(crate) fn install_stock(core: &mut SimCore) {
    let entries = crate::assets::test_pack::town_entries_with_kiosk()
        .unwrap_or_else(|error| panic!("{error}"));
    core.replace_asset_registry(entries);
}

// The painted town: the W2 grid of 3 by 3 blocks of 100 m with the frozen pack's stock, a
// block of houses, one of row houses, two of shops, two of industry, and the street side at
// (-180, -100) on the large land west of the grid painted with houses (since round U3 a Block
// click on large land zones the street side under the point between its nodes, not the cell's
// whole block of large land).
pub(crate) fn painted_town() -> SimCore {
    painted_town_of(1024.0)
}

// The painted town on a flat world of `world_m` metres (round PF3).
pub(crate) fn painted_town_of(world_m: f32) -> SimCore {
    let mut core = grid_city_of(world_m);
    install_stock(&mut core);
    for (use_, x, z) in [
        (LandUse::ResidentialLow, -100.0, -100.0),
        (LandUse::ResidentialMedium, 0.0, -100.0),
        (LandUse::CommercialLow, 100.0, -100.0),
        (LandUse::IndustrialLow, -100.0, 0.0),
        (LandUse::IndustrialLow, 0.0, 0.0),
        (LandUse::CommercialLow, 100.0, 0.0),
        (LandUse::ResidentialLow, -180.0, -100.0),
    ] {
        fill(&mut core, LineValue::Land(use_), x, z);
    }
    core.adopt_book_and_seal_take();
    core
}

// The free parcels of every painted block.
pub(super) fn free_parcels(core: &SimCore) -> BTreeMap<u64, Vec<Vec<Point>>> {
    let book = &core.parcels;
    let mut keys = Vec::new();
    let mut out = BTreeMap::new();
    for cell in [(-1, -1), (-1, 0), (0, -1), (0, 0)] {
        book.painted_blocks_in_chunk(cell, &mut keys);
        for &key in &keys {
            let parcels = book.free_parcels(key).iter().map(|p| p.polygon.clone());
            out.insert(key, parcels.collect());
        }
    }
    out
}

// What a building leaves behind in the indices, caches and book, for the comparison before
// its placement and after its removal: the semantic fingerprint's parts but the treasury (a
// demolition pays), the 512 m building index, the entrances, the sites, the book's built
// parcels, taken land and free parcels.
pub(crate) fn left_behind(core: &mut SimCore) -> impl PartialEq + std::fmt::Debug + use<> {
    core.adopt_book_and_seal_take();
    core.allocator.rebuild_zone_index();
    let record = crate::nodes::sim::core::PopulatedCity::record_of(core, 0);
    let parts: Vec<_> = crate::nodes::sim::core::day_record::semantic_fingerprint(core, &record)
        .into_iter()
        .filter(|(name, _)| !matches!(*name, "record" | "treasury"))
        .collect();
    let mut chunks: Vec<_> = (core.allocator.building_chunks.iter())
        .filter(|(_, held)| !held.is_empty())
        .map(|(cell, held)| (*cell, held.clone()))
        .collect();
    chunks.sort();
    (
        parts,
        chunks,
        format!("{:?}", core.allocator.entrances),
        core.allocator.building_sites.len(),
        core.allocator.parcel_buildings.len(),
        core.parcels.built().len(),
        core.parcels.built().taken_len(),
        free_parcels(core),
    )
}

// A blank world of 512 m on a plane climbing `gradient` (along x, the street; along z, across
// it), one straight street along x from -80 to 80 m through it (the `TERRAIN-82` hillside
// fixture's street, `hillside_street`), the land north of it painted with the land use of
// `asset`.
pub(super) fn slope_street(gradient: godot::prelude::Vector2, asset: &str) -> SimCore {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world, plane};
    use godot::prelude::Vector2;
    let mut core = blank_world(|core| plane(core, gradient));
    install_stock(&mut core);
    add_street(
        &mut core,
        &[Vector2::new(-80.0, 0.0), Vector2::new(80.0, 0.0)],
    )
    .expect("the street");
    core.adopt_book_and_seal_take();
    fill(&mut core, LineValue::Land(land_use_of(asset)), 40.0, 30.0);
    core
}
