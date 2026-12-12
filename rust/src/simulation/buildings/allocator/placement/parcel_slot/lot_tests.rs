// SPDX-License-Identifier: GPL-3.0-or-later

//! A parcel cut at a landing in the game's flow (`PARCEL-28`, `docs/parcels.md` section 20.28):
//! on the painted town's two shop blocks, a kiosk's queued spawn lands on a lot cut of the one
//! parcel of each wide enough (the plot, the preview and the placement agree, one cut each), a
//! lot released joins its rest again, both released give the free cuts back byte for byte in
//! either order, a save and load keeps the lots, a level change on a lot follows today's rule,
//! a refused trial lands on the whole parcel, and the hour is the same on one and eight
//! workers. No parcel of the game's fixtures is wide enough for a second lot; the second cut is
//! shown on the user's town (`parcels::frontage::tests::landing_flow`).

use super::growth::landing_plot;
use super::growth_tests::{execute, scan};
use super::tests::{BARBER, KIOSK, PHARMACY, painted_town};
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::{DemandSpawnPlacementRejection, LandId, LandKind};
use crate::simulation::economy::demand::DemandSpawnAction;
use crate::simulation::parcels::book::PlotToBuild;
use crate::simulation::parcels::book::tests::block_at;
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
    let need = super::parcel_need(core.allocator.registry.get(asset)?, land_use)?;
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
    let at = (parcels.iter().position(|p| p == polygon))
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
            core.adopt_pending_cell_lots();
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
    core.adopt_pending_cell_lots();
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
    core.adopt_pending_cell_lots();
    assert_eq!(state(&core), live);
}

/// Today's level change on a lot: a target that stands in the saved rectangle inside the built
/// parcel (the barber, as wide as the kiosk) is laid there; one wider than the lot (the
/// pharmacy, 31.03 m against the lot's 23.35 m) is refused. On the second shop block's lot:
/// since round BG2 the first block's lot is cut at its corner parcel's longer frontage and holds
/// the north street's whole 58.4 m as well, so its kiosk faces that street on a lot 25.35 m
/// deep, where the barber's layout does not stand.
#[test]
fn a_level_change_on_a_lot_follows_todays_rule() {
    let (core, _, _, placed) = two_lots();
    let registry = &core.allocator.registry;
    let index = index_of(&core, placed[1]);
    let pose = |target: &str| {
        let target = registry.get(target).unwrap();
        (core.allocator).level_change_pose(index, target, Some(&core.parcels))
    };
    assert!(
        pose(BARBER).is_some(),
        "the barber stands on the kiosk's lot"
    );
    assert!(
        pose(PHARMACY).is_none(),
        "the pharmacy is wider than the lot"
    );
    // the first block's corner lot: its kiosk faces the north street (+z), the barber refused
    let corner = index_of(&core, placed[0]);
    let facing = core.allocator.buildings[corner].facing_dir;
    assert!(facing.y > 0.99, "{facing:?}");
    let barber = registry.get(BARBER).unwrap();
    let on_corner = (core.allocator).level_change_pose(corner, barber, Some(&core.parcels));
    assert!(on_corner.is_none());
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
