// SPDX-License-Identifier: GPL-3.0-or-later

//! A demolished building's lot returns to free paint (`ZONE-22`): the bulldoze and the demand's
//! clearance release it and the lot service cuts its cells with the free cells beside them,
//! empty lots elsewhere staying as they are; the bulldoze's undo takes that cut away and puts
//! the house back on its lot, or is refused once a building stands there; a save with the release
//! pending continues as the city it was saved from, and growth with demolitions is the same for
//! any worker count and asset order.

use super::plots::{
    assert_on_its_plot, every_size, front_owners, house_id, painted_street, place, street_lots,
    two_3x3_lots,
};
use super::*;
use crate::simulation::zoning::cells::CellLot;
use crate::simulation::buildings::allocator::LandId;

fn lot_of(core: &SimCore, id: u64) -> CellLot {
    core.zoning
        .parcel_by_raw_id(id)
        .unwrap()
        .cell_lot()
        .unwrap()
}

// A 1x1 house on the street's first 3x3 lot, trimmed to one end cell, the two freed front cells
// free paint (no lot service yet): the core, the old 3x3 lot, the lot's id, the house and the
// id of the 3x3 lot beside it.
fn kiosk_on_3x3() -> (SimCore, CellLot, u64, usize, u64) {
    let mut core = painted_street(&every_size());
    let [(_, _, id), (_, _, neighbour)] = two_3x3_lots(&core);
    let old = lot_of(&core, id);
    let house = place(&mut core, id, house_id(1, 1, 1));
    assert_eq!(assert_on_its_plot(&core, house).cells().count(), 1);
    let owners = front_owners(&core, old);
    assert_eq!(owners.iter().filter(|&&owner| owner == 0).count(), 2);
    (core, old, id, house, neighbour)
}

// Every cell lot's (id, cells) and every building's (parcel, asset, centre): what the tests
// compare.
type Products = (Vec<(u64, Option<CellLot>)>, Vec<(u64, String, u32, u32)>);

fn products(core: &SimCore) -> Products {
    let mut lots: Vec<_> = core
        .zoning
        .parcels()
        .iter()
        .map(|p| (p.id().raw(), p.cell_lot()))
        .collect();
    lots.sort_unstable_by_key(|lot| lot.0);
    let buildings = core
        .allocator
        .buildings
        .iter()
        .map(|b| {
            (
                b.parcel_id.raw(),
                b.asset_id.clone(),
                b.center_x.to_bits(),
                b.center_y.to_bits(),
            )
        })
        .collect();
    (lots, buildings)
}

// The bar of the row: the bulldozed house's cell and the two free cells beside it take one 3x3
// lot at the bulldoze's lot service, the lot beside it unchanged; the undo takes that lot away
// and puts the house back on its plot, the freed cells then cut as a lot service cuts them.
#[test]
fn a_bulldozed_house_and_the_free_cells_beside_it_take_one_lot_and_its_undo_returns_it() {
    let (mut core, old, id, house, neighbour) = kiosk_on_3x3();
    let beside = core.zoning.parcel_by_raw_id(neighbour).unwrap().clone();
    let lots = street_lots(&core).len();
    assert!(core.bulldoze_building(house));
    assert!(
        core.zoning.parcel_by_raw_id(id).is_none(),
        "the plot is released"
    );
    let owners = front_owners(&core, old);
    let merged = owners[0];
    assert!(
        merged != 0 && merged != id && owners.iter().all(|&owner| owner == merged),
        "{owners:?}"
    );
    assert_eq!(lot_of(&core, merged), old, "one 3x3 lot on the three cells");
    assert_eq!(street_lots(&core).len(), lots);
    let after = core.zoning.parcel_by_raw_id(neighbour).unwrap();
    assert_eq!(
        (after.cell_lot(), after.corners()),
        (beside.cell_lot(), beside.corners())
    );

    assert!(core.undo_action_internal());
    assert!(core.zoning.parcel_by_raw_id(merged).is_none());
    let house = core
        .allocator
        .buildings
        .iter()
        .position(|b| b.parcel_id == LandId::from_raw(id))
        .unwrap();
    assert_eq!(assert_on_its_plot(&core, house).cells().count(), 1);
    let owners = front_owners(&core, old);
    let freed: Vec<_> = owners
        .iter()
        .copied()
        .filter(|&owner| owner != id)
        .collect();
    assert!(
        freed.len() == 2 && freed[0] == freed[1] && ![0, id, merged].contains(&freed[0]),
        "the freed cells take one 2x2 lot: {owners:?}"
    );
}

// The undo is refused once a building stands on the lot cut from the released cells, and leaves
// the city as it is.
#[test]
fn a_bulldozes_undo_is_refused_once_a_building_stands_on_its_cells() {
    let (mut core, old, _, house, _) = kiosk_on_3x3();
    assert!(core.bulldoze_building(house));
    let merged = front_owners(&core, old)[0];
    place(&mut core, merged, house_id(3, 3, 1));
    let before = products(&core);
    assert!(!core.undo_action_internal());
    assert_eq!(products(&core), before);
}

// A house bulldozed beside an empty lot that was never built on: its cell takes a lot of its own
// and the empty lot stays as it was.
#[test]
fn a_bulldozed_house_leaves_the_empty_lot_beside_it_as_it_was() {
    let (mut core, old, id, house, _) = kiosk_on_3x3();
    core.prepare_cell_lots_internal();
    let empty = front_owners(&core, old)
        .into_iter()
        .find(|&owner| owner != id)
        .unwrap();
    let before = core.zoning.parcel_by_raw_id(empty).unwrap().clone();
    assert!(core.bulldoze_building(house));
    let after = core.zoning.parcel_by_raw_id(empty).unwrap();
    assert_eq!(
        (after.cell_lot(), after.corners()),
        (before.cell_lot(), before.corners())
    );
    let owners = front_owners(&core, old);
    let own = owners
        .iter()
        .copied()
        .find(|&owner| owner != empty)
        .unwrap();
    assert!(own != 0 && own != id);
    assert_eq!(
        lot_of(&core, own).cells().count(),
        1,
        "one cell between two lots"
    );
}

// The demand's clearance of a deserted house releases its lot as the bulldoze does; a save with
// the release pending loads as the city it was saved from, and both cut the released cells
// alike: one 3x3 lot.
#[test]
fn a_cleared_house_releases_its_lot_and_a_save_with_the_release_pending_continues_alike() {
    let (mut core, old, id, house, _) = kiosk_on_3x3();
    core.allocator.complete_construction(house);
    core.allocator
        .building_handles
        .register_appended(core.allocator.buildings.len());
    core.allocator.mark_building_deserted(house);
    assert!(core.allocator.remove_cleared_building(
        house,
        &mut core.zoning,
        &mut core.agents,
        &mut core.households,
        &mut core.logistics,
        &mut core.treasury.balance,
        &core.region_graph,
        &core.transit_network,
    ));
    assert!(core.zoning.parcel_by_raw_id(id).is_none());
    assert_eq!(front_owners(&core, old), [0, 0, 0]);
    assert!(core.zoning.has_dirty_cell_lots());

    let save = temp_save_path("zone22_release");
    core.save_game_settled_at(save.to_str().unwrap(), None, 0)
        .unwrap();
    let mut loaded = test_core();
    loaded.allocator.registry = core.allocator.registry.clone();
    let result = loaded.load_game_internal(save.to_str().unwrap());
    let _ = std::fs::remove_file(&save);
    result.unwrap();
    assert_eq!(products(&loaded), products(&core));
    assert_eq!(
        loaded.zoning.cells.saved_cells(),
        core.zoning.cells.saved_cells()
    );
    assert!(
        loaded.zoning.has_dirty_cell_lots(),
        "the release is pending"
    );
    core.prepare_cell_lots_internal();
    loaded.prepare_cell_lots_internal();
    assert_eq!(products(&loaded), products(&core));
    let merged = front_owners(&core, old)[0];
    assert_eq!(lot_of(&core, merged), old);
}

// The street grown, every second house demolished, a save taken with the releases pending, then
// both cities grown again: the loaded city continues as the one it was saved from, and the whole
// is the same for one and four workers and either asset order.
#[test]
fn growth_with_demolitions_is_deterministic_and_a_save_continues_alike() {
    let grow = |core: &mut SimCore| {
        core.prepare_cell_lots_internal();
        let candidates = core.allocator.collect_demand_spawn_candidates_by_use(
            &core.zoning,
            &core.region_graph,
            core.demand.runtime_catalog(),
            &[],
            BuildingSiteEnvironment {
                road_surface: &core.transit_network.roadbed,
                terrain: &core.heightmap,
                parcels: None,
            },
        );
        for candidate in &candidates.residential {
            let _ = core.allocator.execute_demand_spawn_action(
                &candidate.action,
                &mut core.zoning,
                &core.region_graph,
                &core.transit_network.roadbed,
                &core.heightmap,
                core.demand.runtime_catalog(),
                core.demand.runtime_tuning(),
            );
        }
        core.prepare_cell_lots_internal();
    };
    let mut previous = None;
    for workers in [1, 4] {
        let mut houses = every_size();
        if workers == 4 {
            houses.reverse();
        }
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .build()
            .unwrap();
        let products = pool.install(|| {
            let mut core = painted_street(&houses);
            grow(&mut core);
            let built = core.allocator.buildings.len();
            assert!(built >= 2, "the street grew");
            for index in (0..built).rev().step_by(2) {
                assert!(core.allocator.remove_building_for_bulldoze(
                    index,
                    &mut core.zoning,
                    &mut core.agents,
                    &mut core.households,
                    &mut core.logistics,
                    &mut core.treasury.balance,
                ));
            }
            assert!(
                core.zoning.has_dirty_cell_lots(),
                "the releases are pending"
            );
            let save = temp_save_path(&format!("zone22_growth_{workers}"));
            core.save_game_settled_at(save.to_str().unwrap(), None, 0)
                .unwrap();
            let mut loaded = test_core();
            loaded.allocator.registry = core.allocator.registry.clone();
            let result = loaded.load_game_internal(save.to_str().unwrap());
            let _ = std::fs::remove_file(&save);
            result.unwrap();
            assert_eq!(products(&loaded), products(&core));
            grow(&mut core);
            grow(&mut loaded);
            assert_eq!(products(&loaded), products(&core));
            assert_eq!(
                loaded.zoning.cells.saved_cells(),
                core.zoning.cells.saved_cells()
            );
            for index in 0..core.allocator.buildings.len() {
                assert_on_its_plot(&core, index);
            }
            (products(&core), core.zoning.cells.saved_cells())
        });
        if let Some(previous) = &previous {
            assert_eq!(&products, previous, "{workers} workers");
        }
        previous = Some(products);
    }
}
