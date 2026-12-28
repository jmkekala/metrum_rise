// SPDX-License-Identifier: GPL-3.0-or-later

//! A parcel cut at a landing in the game's flow (`PARCEL-28`, `docs/parcels.md` section 20.28):
//! on the painted town's two shop blocks, a kiosk's queued spawn lands on a lot cut of the one
//! parcel of each wide enough (the plot, the preview and the placement agree, one cut each), a
//! lot released joins its rest again, both released give the free cuts back byte for byte in
//! either order, a save and load keeps the lots, a level change on a lot follows today's rule,
//! a refused trial lands on the whole parcel, and the hour is the same on one and eight
//! workers. No parcel of the game's fixtures is wide enough for a second lot; the second cut is
//! shown on the user's town (`parcels::frontage::tests::landing_flow`).

use crate::nodes::sim::city_tests::parcel_book::fixtures::block_at;
use crate::nodes::sim::city_tests::parcel_slot::fixtures::painted_town;
use crate::nodes::sim::city_tests::parcel_slot::growth_fixtures::{execute, scan};
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::{DemandSpawnPlacementRejection, LandId, LandKind};
use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::{
    BARBER, HOUSE, HOUSE_LEFT, HOUSE_RIGHT, KIOSK, PHARMACY,
};
use crate::simulation::buildings::allocator::placement::parcel_slot::growth::landing_plot;
use crate::simulation::economy::demand::DemandSpawnAction;
use crate::simulation::parcels::book::PlotToBuild;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::lot::LotScratch;
use crate::simulation::parcels::rect::RectScratch;
use crate::simulation::parcels::types::Point;

// The painted town's two shop blocks.
const SHOPS: [(f32, f32); 2] = [(100.0, -100.0), (100.0, 0.0)];

// A block's free parcels and their keys, in the cut's order.
type FreeState = (Vec<Vec<Point>>, Vec<u64>);

fn free_state(core: &SimCore, block: u64) -> FreeState {
    let entry = core.parcels.free_block(block).expect("a zoned block");
    let parcels = entry
        .free_parcels()
        .iter()
        .map(|p| p.polygon.clone())
        .collect();
    (parcels, entry.keys.clone())
}

// The plot `asset` lands on from the free land `key` now.
fn plot_of(core: &SimCore, key: u64, asset: &str) -> Option<PlotToBuild> {
    let land_use = core.parcels.free_parcel(key)?.land_use?;
    let need = crate::simulation::buildings::allocator::placement::parcel_slot::parcel_need(core.allocator.registry.get(asset)?, land_use)?;
    let (mut lot, mut rect) = (LotScratch::default(), RectScratch::default());
    landing_plot(
        &core.parcels,
        key,
        &need,
        &core.region_graph,
        &mut lot,
        &mut rect,
    )
}

fn spawn(key: u64, asset: &str) -> DemandSpawnAction {
    DemandSpawnAction {
        parcel_id: LandId::free(key),
        asset_id: asset.to_owned(),
    }
}

fn world(plot: &PlotToBuild, points: &[Point]) -> Vec<Point> {
    let o = plot.origin;
    points.iter().map(|p| [p[0] + o[0], p[1] + o[1]]).collect()
}

fn built_id(core: &SimCore, index: usize) -> u64 {
    match core.allocator.buildings[index].parcel_id.kind() {
        LandKind::Built(id) => id,
        land => panic!("a building on a parcel stands on a built parcel, not {land:?}"),
    }
}

// The first shop parcel of the block (in the cut's order) a kiosk lands on as a lot: the fifth
// of the first shop block, the second of the second.
fn first_lot(core: &SimCore, block: u64) -> (u64, PlotToBuild) {
    let entry = core.parcels.free_block(block).unwrap();
    (0..entry.free_parcels().len())
        .filter(|&i| entry.cut.land_use[i] == Some(LandUse::CommercialLow))
        .find_map(|i| {
            let key = entry.keys[i];
            let plot = plot_of(core, key, KIOSK)?;
            plot.rest.is_some().then_some((key, plot))
        })
        .expect("a shop parcel wide enough for a lot")
}

// The free key of the free parcel whose polygon is `polygon`, in the block's frame.
fn key_of_polygon(core: &SimCore, block: u64, polygon: &[Point]) -> u64 {
    let (parcels, keys) = free_state(core, block);
    // a strips parcel begins at its side's curb, the lot function's rest at its smallest vertex
    let same = |p: &Vec<Point>| {
        p.len() == polygon.len()
            && (0..p.len()).any(|k| p[k..].iter().chain(&p[..k]).eq(polygon.iter()))
    };
    let at = (parcels.iter().position(same))
        .unwrap_or_else(|| panic!("the rest {polygon:?} is a free parcel of its own"));
    keys[at]
}

// A kiosk on a lot in each shop block: the town, the blocks, their free cuts before, and the
// two buildings' handles (indices move when a building is removed).
type Handle =
    crate::simulation::core::handles::Handle<crate::simulation::buildings::allocator::Building>;
type TwoLots = (SimCore, [u64; 2], [FreeState; 2], [Handle; 2]);

fn two_lots() -> TwoLots {
    let mut core = painted_town();
    let blocks = SHOPS.map(|(x, z)| block_at(&core, x, z));
    let before = blocks.map(|block| free_state(&core, block));
    let placed = blocks.map(|block| {
        let (key, _) = first_lot(&core, block);
        let index = execute(&mut core, &spawn(key, KIOSK)).expect("a kiosk on a lot");
        core.allocator.building_handles.handle(index)
    });
    (core, blocks, before, placed)
}

// The index of the building `handle` names now.
fn index_of(core: &SimCore, handle: Handle) -> usize {
    core.allocator
        .building_handles
        .resolve(handle)
        .expect("a standing building")
}

/// Bar P28-1, the cut in the game: a kiosk's spawn on the wide shop parcel stands on the lot the
/// plot gives (its built parcel the lot, its pose the preview's), with the one cut a landing
/// costs; the rest is a free parcel to the bit, too narrow for another lot.
#[test]
fn a_kiosk_lands_on_a_lot_cut_of_its_parcel() {
    let mut core = painted_town();
    let block = block_at(&core, SHOPS[0].0, SHOPS[0].1);
    let (key, plot) = first_lot(&core, block);
    let rest = plot.rest.clone().unwrap();
    let preview = (core.allocator)
        .free_land_pose(&core.parcels, key, KIOSK, &core.region_graph)
        .expect("a preview");
    let (cuts, land) = (
        core.parcels.free_counters().cuts,
        core.parcels.land_counters(),
    );
    let index = execute(&mut core, &spawn(key, KIOSK)).expect("placed");
    let id = built_id(&core, index);
    assert_eq!(
        core.parcels.built().get(id).unwrap().polygon,
        world(&plot, &plot.polygon),
        "the built parcel is the lot"
    );
    let b = &core.allocator.buildings[index];
    assert_eq!(
        (b.center_x, b.center_y, b.facing_dir),
        (preview.0.x, preview.0.y, preview.1),
        "the placement stands where the preview stood it"
    );
    assert_eq!(core.parcels.free_counters().cuts - cuts, 1, "one cut");
    let now = core.parcels.land_counters();
    assert_eq!(
        (now.lots - land.lots, now.lots_refused - land.lots_refused),
        (1, 0)
    );
    // by coordinates (the block's frame): the lot 23.352 m along the street and as deep as the
    // parcel, the rest the parcel's other 37.0 m. Round B2 (`PARCEL-23`): the grid's outer bend
    // at the block's east end is a street corner, so the block's parcels are cut otherwise (the
    // wide parcel 60.4 m along the street and 62.4 m deep, was 65.7 m and 59.8 m). Round BG2:
    // the corner parcel is zoned on both its streets and faces its longer frontage, the west
    // street's 60.4 m (the north street's is 58.4 m), so the lot is cut at that street's corner
    // end and holds the curb return (it was cut at the north street's far end, the rest holding
    // the return)
    assert_eq!(
        plot.polygon,
        vec![
            [55_000, 431_648],
            [115_388, 431_648],
            [115_388, 457_000],
            [57_000, 457_000],
            [56_437, 456_919],
            [55_690, 456_511],
            [55_181, 455_831],
            [55_000, 455_000]
        ]
    );
    assert_eq!(
        rest,
        vec![
            [55_000, 394_590],
            [115_388, 394_590],
            [115_388, 431_648],
            [55_000, 431_648]
        ]
    );
    let rest_key = key_of_polygon(&core, block, &rest);
    assert!(
        plot_of(&core, rest_key, KIOSK).unwrap().rest.is_none(),
        "no second lot"
    );
}

/// Bar P28-1, the join and the free cut given back: the second lot released joins its rest
/// again (the free parcels as after the first landing, to the bit); both released, in either
/// order, give the block's free parcels and keys as before any landing, byte for byte; no land
/// is left in no parcel after any single release.
#[test]
fn released_lots_join_and_give_the_free_cut_back_in_either_order() {
    for order in [[0, 1], [1, 0]] {
        let (mut core, blocks, before, placed) = two_lots();
        for which in order {
            let lots = core.parcels.land_counters().lots;
            assert!(
                core.bulldoze_building(index_of(&core, placed[which])),
                "removed"
            );
            core.adopt_book_and_seal_take();
            assert_eq!(
                core.parcels.land_counters().lots,
                lots,
                "a release cuts no lot"
            );
            // its rest joined again: the block's free cut as before its landing
            assert_eq!(
                free_state(&core, blocks[which]),
                before[which],
                "order {order:?}"
            );
        }
        for k in 0..2 {
            assert_eq!(free_state(&core, blocks[k]), before[k], "order {order:?}");
        }
    }
}

/// Bar P28-4, the save: a town with two lots saved and loaded holds the same built parcels
/// (ids, polygons, sites) and the same free parcels and keys in every painted block.
#[test]
fn a_town_with_lots_loads_as_it_stood() {
    let (mut core, _, _, _) = two_lots();
    core.adopt_book_and_seal_take();
    let state = |core: &SimCore| {
        let built: Vec<_> = (core.parcels.built().iter())
            .map(|(id, r)| (id, r.clone(), core.parcels.built().site(id).cloned()))
            .collect();
        let free: Vec<_> = (core.parcels.painted_blocks())
            .map(|(key, e)| (key, e.free_parcels().to_vec(), e.keys.clone()))
            .collect();
        (built, free)
    };
    let live = state(&core);
    let path = std::env::temp_dir().join(format!("metrum_p28_lots_{}.sqlite", std::process::id()));
    let path = path.to_str().unwrap().to_owned();
    core.save_game_settled_at(&path, None, 0).expect("saved");
    core.load_game_internal(&path).expect("loaded");
    let _ = std::fs::remove_file(&path);
    core.adopt_book_and_seal_take();
    assert_eq!(state(&core), live);
}

/// Today's level change on a lot: a target that stands in the saved rectangle inside the built
/// parcel is laid there; one that does not is refused. Since round UN3 both shop lots stand at
/// their corner parcels' corners (20.33 point 3) and hold the north street's whole frontage, so
/// each kiosk faces that street on a lot 25.35 m deep, where neither the barber (27.48 m deep)
/// nor the pharmacy (31.03 m wide against the lot's 23.35 m along the east street) stands; a
/// house on a lot of the house block takes the mirrored house's layout (the same 21.08 m by
/// 19.70 m need) in its rectangle.
#[test]
fn a_level_change_on_a_lot_follows_todays_rule() {
    let (mut core, _, _, placed) = two_lots();
    for handle in placed {
        let index = index_of(&core, handle);
        let facing = core.allocator.buildings[index].facing_dir;
        assert!(facing.y > 0.99, "{facing:?}");
        let registry = &core.allocator.registry;
        for target in [BARBER, PHARMACY] {
            let target = registry.get(target).unwrap();
            let pose = (core.allocator).level_change_pose(index, target, Some(&core.parcels));
            assert!(pose.is_none(), "{target:?} on the corner lot");
        }
    }
    let block = block_at(&core, HOUSES.0, HOUSES.1);
    let (key, _) = first_lot_of(&core, block, LandUse::ResidentialLow, HOUSE_LEFT);
    let index = execute(&mut core, &spawn(key, HOUSE_LEFT)).expect("a house on a lot");
    let house = core.allocator.registry.get(HOUSE_RIGHT).unwrap();
    let pose = (core.allocator).level_change_pose(index, house, Some(&core.parcels));
    assert!(pose.is_some(), "the house's layout stands on the house's lot");
}

/// A wider target in the game (`BUILD-09`): `house_1` to its left-hand form, 3.38 m wider,
/// stands on a parcel taken whole with the middle kept or as near to it as the parcel holds it,
/// and nowhere on a lot, which is the narrower house's own width; a save and a load give the
/// moved rectangle and its pose back to the bit.
#[test]
fn a_wider_target_stands_round_the_middle_and_not_on_a_lot() {
    let mut core = painted_town();
    let block = block_at(&core, HOUSES.0, HOUSES.1);
    let (_, keys) = free_state(&core, block);
    let (mut wholes, mut lots) = (Vec::new(), 0);
    for key in keys {
        let Some(plot) = plot_of(&core, key, HOUSE) else {
            continue;
        };
        let Ok(index) = execute(&mut core, &spawn(key, HOUSE)) else {
            continue;
        };
        let left = core.allocator.registry.get(HOUSE_LEFT).unwrap();
        let change = (core.allocator).level_change_pose(index, left, Some(&core.parcels));
        // a landing whose lot the book's trial refuses takes the parcel whole
        let built = &core.parcels.built().get(built_id(&core, index)).unwrap().polygon;
        if plot.rest.is_some() && *built == world(&plot, &plot.polygon) {
            assert!(change.is_none(), "a lot takes no wider house");
            lots += 1;
            continue;
        }
        let Some((site, _)) = change else {
            continue;
        };
        let choice = core.allocator.buildings[index].plot_choice.unwrap();
        let need_of = |asset| {
            let plots = core.allocator.registry.get(asset).unwrap().plots.as_ref();
            plots.unwrap().as_ref().unwrap().layout_need(choice).unwrap()
        };
        let id = built_id(&core, index);
        let saved = *core.parcels.built().site(id).unwrap();
        let (old, new) = (saved.rect(&need_of(HOUSE)), site.rect(&need_of(HOUSE_LEFT)));
        assert!(new.width > old.width);
        // over the whole standing width, and the middle kept but where a side line is met
        assert!(new.along <= old.along && old.along + old.width <= new.along + new.width);
        let middle = 2 * old.along + old.width - 2 * new.along - new.width;
        wholes.push((core.allocator.building_handles.handle(index), id, site, middle));
    }
    assert!(lots > 0, "a lot of the block");
    assert!(wholes.iter().any(|w| (0..2).contains(&w.3)), "centred: {wholes:?}");
    // one changed as the queue's change leaves it, but for its yard and caches: saved and loaded
    let &(handle, id, site, _) = (wholes.iter().find(|w| (0..2).contains(&w.3))).unwrap();
    let index = index_of(&core, handle);
    let left = core.allocator.registry.get(HOUSE_LEFT).unwrap().clone();
    let (_, (center, facing)) =
        (core.allocator).level_change_pose(index, &left, Some(&core.parcels)).unwrap();
    let lot = left.manifest.building.as_ref().unwrap();
    let building = &mut core.allocator.buildings[index];
    building.asset_id = HOUSE_LEFT.to_owned();
    (building.width_cells, building.depth_cells) = (lot.lot_width_cells, lot.lot_depth_cells);
    (building.center_x, building.center_y, building.facing_dir) = (center.x, center.y, facing);
    core.parcels.move_built_site(id, site);
    let pose = |core: &SimCore| {
        let b = &core.allocator.buildings[index_of(core, handle)];
        assert!(!b.broken);
        [b.center_x, b.center_y, b.facing_dir.x, b.facing_dir.y].map(f32::to_bits)
    };
    let live = pose(&core);
    let path = std::env::temp_dir().join(format!("metrum_b9_{}.sqlite", std::process::id()));
    let path = path.to_str().unwrap().to_owned();
    core.save_game_settled_at(&path, None, 0).expect("saved");
    core.load_game_internal(&path).expect("loaded");
    let _ = std::fs::remove_file(&path);
    core.adopt_book_and_seal_take();
    assert_eq!(core.parcels.built().site(id), Some(&site));
    assert_eq!(pose(&core), live);
}

// The painted town's house block.
const HOUSES: (f32, f32) = (-100.0, -100.0);

// The first parcel of `land_use` in the block (in the cut's order) `asset` lands on as a lot.
fn first_lot_of(core: &SimCore, block: u64, land_use: LandUse, asset: &str) -> (u64, PlotToBuild) {
    let entry = core.parcels.free_block(block).unwrap();
    (0..entry.free_parcels().len())
        .filter(|&i| entry.cut.land_use[i] == Some(land_use))
        .find_map(|i| {
            let key = entry.keys[i];
            let plot = plot_of(core, key, asset)?;
            plot.rest.is_some().then_some((key, plot))
        })
        .expect("a parcel wide enough for a lot")
}

/// P28-1 for houses (round UN3, 20.33 point 3 and the amendment of 9.1 step 5): a house lands
/// on a lot at the corner of the house block's wide corner parcel; its rest is a free parcel to
/// the bit, too narrow for another lot, and takes a house whole; the lot's house removed, its
/// land is one free parcel again between the street and the built rest (it was land in no parcel
/// before the amendment); the rest's house removed too, the block's free cut is as before any
/// landing, byte for byte. The other order ends there too.
#[test]
fn a_house_lot_freed_alone_is_a_parcel_again_and_both_give_the_free_cut_back() {
    for first_gone in [0, 1] {
        let mut core = painted_town();
        let block = block_at(&core, HOUSES.0, HOUSES.1);
        let before = free_state(&core, block);
        let (key, plot) = first_lot_of(&core, block, LandUse::ResidentialLow, HOUSE_LEFT);
        let rest = plot.rest.clone().unwrap();
        let lot = execute(&mut core, &spawn(key, HOUSE_LEFT)).expect("a house on the lot");
        assert_eq!(
            core.parcels.built().get(built_id(&core, lot)).unwrap().polygon,
            world(&plot, &plot.polygon),
            "the built parcel is the lot"
        );
        let rest_key = key_of_polygon(&core, block, &rest);
        let on_rest = plot_of(&core, rest_key, HOUSE_LEFT).expect("the rest takes a house");
        assert!(on_rest.rest.is_none(), "no second lot");
        let second = execute(&mut core, &spawn(rest_key, HOUSE_LEFT)).expect("a house on the rest");
        let handles = [lot, second].map(|i| core.allocator.building_handles.handle(i));
        let freed = [plot.polygon.clone(), rest.clone()];
        let gone = index_of(&core, handles[first_gone]);
        assert!(core.bulldoze_building(gone), "removed");
        core.adopt_book_and_seal_take();
        let (now, _) = free_state(&core, block);
        let new: Vec<&Vec<Point>> = now.iter().filter(|p| !before.0.contains(p)).collect();
        assert_eq!(new.len(), 1, "one free parcel for the freed land: {new:?}");
        assert!(
            crate::simulation::parcels::lot::rest_in_parcels(
                &freed[first_gone],
                crate::simulation::parcels::geom::twice_area(new[0])
            ),
            "the freed land is that parcel"
        );
        let other = index_of(&core, handles[1 - first_gone]);
        assert!(core.bulldoze_building(other), "removed");
        core.adopt_book_and_seal_take();
        assert_eq!(free_state(&core, block), before, "the free cut back");
    }
}

/// Rule 6's fall-back: when the kernel's trial refuses the lot, the spawn lands on the whole
/// parcel as today, resolved again there, and nothing of the lot is written.
#[test]
fn a_refused_trial_lands_on_the_whole_parcel() {
    let mut core = painted_town();
    let block = block_at(&core, SHOPS[0].0, SHOPS[0].1);
    let (key, _) = first_lot(&core, block);
    let whole = core.parcels.free_parcel_to_build(key).unwrap();
    core.parcels.hooks.refuse_lots = true;
    let land = core.parcels.land_counters();
    let index = execute(&mut core, &spawn(key, KIOSK)).expect("placed");
    assert_eq!(
        core.parcels
            .built()
            .get(built_id(&core, index))
            .unwrap()
            .polygon,
        world(&whole, &whole.polygon),
        "the whole parcel"
    );
    let now = core.parcels.land_counters();
    assert_eq!(
        (now.lots - land.lots, now.lots_refused - land.lots_refused),
        (0, 1)
    );
    // a land that is gone is refused as before
    assert_eq!(
        execute(&mut core, &spawn(key, KIOSK)),
        Err(DemandSpawnPlacementRejection::ParcelUnavailable)
    );
}

/// Bar P28-4, workers: the hour's scan of the painted town and its shop and factory candidates
/// executed in order give the same candidates, placements, built parcels and free parcels on one
/// worker and on eight, with lots among them.
#[test]
fn the_hour_is_the_same_on_one_and_eight_workers() {
    let hour = |workers: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .build()
            .expect("a worker pool");
        pool.install(|| {
            let mut core = painted_town();
            let found = scan(&mut core);
            let actions: Vec<DemandSpawnAction> = (found.commercial.iter())
                .chain(&found.industrial)
                .map(|c| c.action.clone())
                .collect();
            let placed: Vec<_> = (actions.iter())
                .map(|action| execute(&mut core, action).ok())
                .collect();
            let built: Vec<_> = (core.parcels.built().iter())
                .map(|(id, record)| (id, record.clone()))
                .collect();
            let free: Vec<_> = (core.parcels.painted_blocks())
                .map(|(key, e)| (key, e.free_parcels().to_vec(), e.keys.clone()))
                .collect();
            let lots = core.parcels.land_counters().lots;
            (actions, placed, built, free, lots)
        })
    };
    let one = hour(1);
    assert!(one.4 > 0, "lots among the hour's landings");
    assert!(hour(8) == one, "the same hour on eight workers");
}
