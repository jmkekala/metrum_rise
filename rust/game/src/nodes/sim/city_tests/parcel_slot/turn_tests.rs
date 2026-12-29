// SPDX-License-Identifier: GPL-3.0-or-later

//! Every family gets its turn (`PARCEL-86`, `docs/parcels.md` section 20.34): on the open town
//! zoned residential high, three apartment families 30, 50 and 70 m wide: each free land's
//! candidate is the least selection key among all that stand at it, alone or on the joined plot
//! it names; the hours of growth place all three families, the book from nothing after each
//! building, and the free cut comes back when they are released, in either order.

use crate::nodes::sim::city_tests::parcel_book::fixtures::check;
use crate::nodes::sim::city_tests::parcel_slot::turn_fixtures::{
    LAND, cells_of, free, grow, offered, town,
};
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::LandId;
use crate::simulation::buildings::allocator::placement::spawn_selection_key;
use crate::simulation::buildings::allocator::placement::parcel_slot::parcel_need;
use crate::simulation::buildings::allocator::placement::parcel_slot::growth::{
    ScanCounts, landing_plot,
};
use crate::simulation::parcels::lot::LotScratch;
use crate::simulation::parcels::rect::RectScratch;
use std::collections::BTreeMap;

// By its key, each free land zoned residential high: the asset of the least selection key among
// those whose placement stands on the plot a landing gives them there now, and its parcels.
fn best_by_land(core: &SimCore) -> BTreeMap<u64, (String, usize)> {
    let catalog = core.demand.shared_runtime_catalog();
    let assets =
        (core.allocator).collect_spawn_asset_candidates_by_profile(&core.zone_profiles, &catalog);
    let (zone_type, density) = LAND.zoning();
    let profile = (core.zone_profiles)
        .runtime_id_for_zone_density(zone_type, density)
        .unwrap();
    let book = &core.parcels;
    let (mut lot, mut rect) = (LotScratch::default(), RectScratch::default());
    let mut out = BTreeMap::new();
    for (block, entry) in book.painted_blocks() {
        let generation = book.built().releases(block);
        for (i, &key) in entry.keys.iter().enumerate() {
            if entry.cut.land_use[i] != Some(LAND) {
                continue;
            }
            let best = (assets[&profile].candidates.iter())
                .filter_map(|candidate| {
                    let id = &candidate.qualified_id;
                    let need = parcel_need(core.allocator.registry.get(id)?, LAND)?;
                    let plot = landing_plot(book, key, &need, &core.region_graph, &mut lot, &mut rect)?;
                    (core.allocator)
                        .resolve_parcel_slot(
                            id,
                            &plot,
                            book.block(block)?,
                            core.config.zone_cell_m,
                            &core.zone_profiles,
                            &core.region_graph,
                            &core.transit_network.roadbed,
                            &core.heightmap,
                            &catalog,
                        )
                        .ok()?;
                    let order = spawn_selection_key(0, candidate, profile, key, generation);
                    Some((order, id.clone(), plot.parcels.len()))
                })
                .min();
            if let Some((_, asset, parcels)) = best {
                out.insert(key, (asset, parcels));
            }
        }
    }
    out
}

/// Each land's candidate is the least selection key among all that stand at it, so the plot a
/// landing reads is the one the scan weighed; the three families are offered in one hour, the
/// wider two on two or three neighbours; the placements are at most six per free parcel and
/// need; one worker and eight offer the same.
#[test]
fn each_land_offers_the_least_key_of_all_that_stand_at_it() {
    let mut core = town();
    let want = best_by_land(&core);
    ScanCounts::start();
    let found = offered(&mut core);
    let counts = ScanCounts::stop();
    let raw = |key: u64| LandId::free(key).raw();
    let expected: BTreeMap<u64, String> =
        (want.iter()).map(|(&key, (asset, _))| (raw(key), asset.clone())).collect();
    assert_eq!(found, expected);
    let mut by_family: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (asset, parcels) in want.values() {
        by_family.entry(cells_of(asset)).or_default().push(*parcels);
    }
    assert!(by_family[&3].iter().all(|&n| n == 1), "{by_family:?}");
    assert!(by_family[&5].contains(&2) && by_family[&7].iter().all(|&n| n > 1), "{by_family:?}");
    let homes = want.len() as u64;
    // the houses' stretch has no asset here: its parcels take no placement
    assert!(counts.poses + counts.joined <= 6 * homes * 3, "{counts:?} on {homes} parcels");
    let on = |workers: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .build()
            .unwrap();
        pool.install(|| offered(&mut town()))
    };
    assert!(on(1) == found && on(8) == found, "the same on one worker and on eight");
}

/// Hour after hour of growth until none is placed: all three families stand, the book from
/// nothing after each; released in either order the free cut comes back.
#[test]
fn the_hours_place_every_family_and_give_the_free_cut_back() {
    for reverse in [false, true] {
        let mut core = town();
        let before = free(&core);
        let placed = grow(&mut core);
        assert!([3, 5, 7].iter().all(|w| placed.contains_key(w)), "{placed:?}");
        while !core.allocator.buildings.is_empty() {
            let last = core.allocator.buildings.len() - 1;
            assert!(core.bulldoze_building(if reverse { last } else { 0 }));
            core.adopt_book_and_seal_take();
            check(&mut core, "released");
        }
        assert_eq!(free(&core), before, "the free cut again");
    }
}
