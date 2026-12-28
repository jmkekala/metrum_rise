// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `generated_industry_cases` that other test modules use too.

use crate::nodes::sim::core::scenario::border_fixtures::{
    assert_hedges_equal, check_borders, hedges,
};
use crate::nodes::sim::core::scenario::generated_shop_fixtures::force_on;
use crate::nodes::sim::core::scenario::save_fixtures::save_and_load;
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::buildings::allocator::ParcelSlot;
use crate::simulation::parcels::book::PlotToBuild;
use crate::simulation::parcels::joined::PlotRequest;
use crate::simulation::parcels::land_use::LandUse;
use godot::prelude::Vector2;

/// The two factories the plot tests place and supply: the frozen pack's first two.
pub(super) const FACTORIES: [&str; 2] = [
    "kuopio-test:building.industrial.machinery_factory_1",
    "kuopio-test:building.industrial.food_processing_factory_1",
];

/// Sets the food factory on the painted town's industrial land before it grows (round P13g2).
/// On generated plots each of the town's four industrial strips holds one factory, and growth's
/// deterministic draw gives all four to the machinery factory (4 workers each): the town then
/// stops at 16 jobs before a shop grows. The tests that need the town's food and its jobs set the
/// food factory (10 workers) first, as a queued spawn would stand it. Its building's index.
pub(super) fn with_food_factory(core: &mut SimCore) -> usize {
    force_on(core, FACTORIES[1], LandUse::IndustrialLow)
}

// Resolves `asset` on `plot` (not placed): the slot and the plot's polygon in world millimetres.
pub(super) fn slot_on(core: &SimCore, asset: &str, plot: PlotToBuild) -> Option<(ParcelSlot, Vec<[i64; 2]>)> {
    let block = core.parcels.block(plot.block)?;
    let slot = core.allocator.resolve_parcel_slot(
        asset,
        &plot,
        block,
        core.config.zone_cell_m,
        &core.zone_profiles,
        &core.region_graph,
        &core.transit_network.roadbed,
        &core.heightmap,
        core.demand.runtime_catalog(),
    );
    let polygon = (plot.polygon.iter())
        .map(|p| [p[0] + plot.origin[0], p[1] + plot.origin[1]])
        .collect();
    Some((slot.ok()?, polygon))
}

// The plot the book gives `asset`'s recipe rectangle on `land_use` in the block holding `at`, as
// growth's joined request asks it (keyed by the block), resolved and not placed.
pub(super) fn picked(
    core: &SimCore,
    asset: &str,
    land_use: LandUse,
    at: [f32; 2],
) -> Option<(ParcelSlot, Vec<[i64; 2]>)> {
    let need = (core.allocator.registry.get(asset))
        .and_then(|entry| Some(entry.plots.as_ref()?.as_ref().ok()?.need()))?;
    let block = crate::simulation::parcels::book::fixtures::block_at(core, at[0], at[1]);
    let request = PlotRequest::for_rect(need.width, need.depth, block);
    let book = &core.parcels;
    let plot = book.plot_for(block, &request, land_use)?;
    slot_on(core, asset, book.plot_to_build(block, &plot, land_use)?)
}

// Places a resolved slot, publishes it and checks every border; its handle's bits and the
// modules on shared lines.
pub(super) fn build(core: &mut SimCore, slot: ParcelSlot, name: &str) -> (u64, usize) {
    let index = core.allocator.place_on_parcel(
        &mut core.parcels,
        slot,
        core.demand.runtime_catalog(),
        core.demand.runtime_tuning(),
    );
    let handle = core.allocator.building_handles.handle(index).to_bits();
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    let (openings, shared) = check_borders(core, name);
    eprintln!("P13G2 border {name}: street openings {openings}, modules on shared lines {shared}");
    (handle, shared)
}

// The yard records and the standing hedge the same after a save and a load; then the buildings
// of `handles` removed in their order, every border checked after each; no hedge left.
pub(super) fn save_and_remove(core: &mut SimCore, handles: &[u64], name: &str) {
    let path = std::env::temp_dir().join(format!(
        "metrum-p13g2-border-{}-{}.sqlite",
        name.replace(' ', "-"),
        std::process::id()
    ));
    let loaded = save_and_load(core, &path);
    std::fs::remove_file(path).unwrap();
    assert_hedges_equal(core, &loaded, name);
    for (k, &handle) in handles.iter().enumerate() {
        let index = (0..core.allocator.buildings.len())
            .find(|&i| core.allocator.building_handles.handle(i).to_bits() == handle)
            .expect("standing");
        assert!(core.bulldoze_building(index));
        core.adopt_book_and_seal_take();
        core.publish_pending_building_site_changes();
        check_borders(core, &format!("{name} removed {k}"));
    }
    assert_eq!(hedges(core).1.len(), 0, "{name}: no hedge left");
}

// Whether the polygons `a` and `b` share a stretch of their borders (round P13d's border test).
pub(super) fn shares(a: &[[i64; 2]], b: &[[i64; 2]]) -> bool {
    let mut out = Vec::new();
    let n = [crate::simulation::parcels::plot::border::Neighbour { id: 0, polygon: b, fenced: false }];
    let front = vec![false; a.len()];
    crate::simulation::parcels::plot::border::border_stretches(
        a,
        &front,
        1,
        &n,
        &mut Default::default(),
        &mut out,
    );
    out.len() != a.len()
}

// A blank world with one street along x from -80 to 80 m, its north side zoned by frontage
// lines 12 m off the centreline: `lands`, each a land use from and to an `x`, metres.
pub(super) fn street_zoned(lands: &[(LandUse, f32, f32)]) -> SimCore {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world, plane};
    use crate::simulation::parcels::frontage::LineValue;
    let mut core = blank_world(|core| plane(core, Vector2::ZERO));
    crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::install_stock(&mut core);
    add_street(
        &mut core,
        &[Vector2::new(-80.0, 0.0), Vector2::new(80.0, 0.0)],
    )
    .expect("the street");
    core.adopt_book_and_seal_take();
    for &(land_use, from, to) in lands {
        let mm = |x: f32| [(x * 1000.0) as i64, 12_000];
        let done = core.zone_stretch(mm(from), mm(to), LineValue::Land(land_use));
        assert!(matches!(done, Some(Ok(_))), "{land_use:?}: {done:?}");
    }
    core.adopt_book_and_seal_take();
    core
}

// `shop_at_the_seam` on `land_use`'s land east of the seam (round P13r2: a house beside a row).
pub(super) fn at_the_seam(
    core: &SimCore,
    asset: &str,
    land_use: LandUse,
) -> Option<(ParcelSlot, Vec<[i64; 2]>)> {
    let block = crate::simulation::parcels::book::fixtures::block_at(core, 30.0, 30.0);
    let entry = core.parcels.free_block(block)?;
    let mut keys: Vec<(i64, u64)> = (entry.free_parcels().iter().enumerate())
        .filter(|&(i, _)| entry.cut.land_use[i] == Some(land_use))
        .map(|(i, parcel)| {
            let lo = parcel.polygon.iter().map(|q| q[0] + entry.origin[0]).min();
            (lo.unwrap_or(i64::MAX), entry.keys[i])
        })
        .collect();
    keys.sort_unstable();
    keys.into_iter()
        .find_map(|(_, key)| slot_on(core, asset, core.parcels.free_parcel_to_build(key)?))
}
