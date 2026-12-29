// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `generated_shop_cases` that other test modules use too.

use crate::nodes::sim::core::state::SimCore;
use crate::simulation::parcels::joined::PlotRequest;
use crate::simulation::parcels::land_use::LandUse;

/// Every shop of the frozen pack and its kiosk (the pack has no hair salon).
pub(super) const SHOPS: [&str; 4] = [
    "kuopio-test:building.commercial.kiosk_1",
    "kuopio-test:building.commercial.barber_1",
    "kuopio-test:building.commercial.pharmacy_1",
    "kuopio-test:building.commercial.grocery_store_1",
];

// Sets `asset` on the first block of commercial-low land (in the book's order) whose free land
// takes it: the plot the book gives its recipe rectangle there, through the allocator's slot and
// placement, as a queued spawn would stand it. The building's index.
pub(super) fn force_shop(core: &mut SimCore, asset: &str) -> usize {
    force_on(core, asset, LandUse::CommercialLow)
}

// `force_shop` on `land_use`'s land (round P13g2: the factories on industrial land).
pub(super) fn force_on(core: &mut SimCore, asset: &str, land_use: LandUse) -> usize {
    force_in(core, asset, land_use, None)
}

// `force_on` with the court plot's form `form` (its gates' walk and its run's step) tried alone
// in place of its ladder, when given (round P13t): the first block whose land holds that form.
pub(super) fn force_in(
    core: &mut SimCore,
    asset: &str,
    land_use: LandUse,
    form: Option<(crate::simulation::parcels::plot::Walk, u8)>,
) -> usize {
    core.adopt_book_and_seal_take();
    let need = (core.allocator.registry.get(asset))
        .and_then(|entry| Some(entry.plots.as_ref()?.as_ref().ok()?.need()))
        .expect("an asset a recipe serves");
    let blocks: Vec<u64> = core.parcels.painted_blocks().map(|(key, _)| key).collect();
    for block in blocks {
        let book = &core.parcels;
        let Some(plot) = book
            .plot_for(
                block,
                &PlotRequest::for_rect(need.width, need.depth, block),
                land_use,
            )
            .and_then(|plot| book.plot_to_build(block, &plot, land_use))
        else {
            continue;
        };
        let road_block = book.block(block).unwrap().clone();
        let resolved = match form {
            None => core.allocator.resolve_parcel_slot(
                asset,
                &plot,
                &road_block,
                core.config.zone_cell_m,
                &core.zone_profiles,
                &core.region_graph,
                &core.transit_network.roadbed,
                &core.heightmap,
                core.demand.runtime_catalog(),
            ),
            Some(form) => core.allocator.resolve_parcel_slot_in_form(
                asset,
                &plot,
                &road_block,
                core.config.zone_cell_m,
                &core.zone_profiles,
                &core.region_graph,
                &core.transit_network.roadbed,
                &core.heightmap,
                core.demand.runtime_catalog(),
                form,
            ),
        };
        let Ok(slot) = resolved else {
            continue;
        };
        let index = core.allocator.place_on_parcel(
            &mut core.parcels,
            slot,
            core.demand.runtime_catalog(),
            core.demand.runtime_tuning(),
        );
        core.adopt_book_and_seal_take();
        return index;
    }
    panic!("{asset}: no land of {land_use:?} takes it");
}
