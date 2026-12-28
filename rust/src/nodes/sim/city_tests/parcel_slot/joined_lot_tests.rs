// SPDX-License-Identifier: GPL-3.0-or-later

//! A lot cut of a joined plot of the box split at a landing (`PARCEL-77`, layer L2,
//! `docs/parcels.md` sections 10 and 20.28 as amended): on the open town's north side zoned
//! industrial low from x = 120 to 330 m, a factory whose need fits no single free parcel lands
//! on the lot the lot function cuts of the joined plot it stands on, the plot's other land comes
//! back as free parcels and every free parcel outside the plot stays as it was; the preview, the
//! scan's candidate and the placement give the same land; released in either order the lots give
//! the free cut back; a save and load keeps them; the hour is the same on one and eight workers.

use crate::nodes::sim::city_tests::parcel_book::fixtures::{check, zone};
use crate::nodes::sim::city_tests::parcel_book::open_fixtures::open_town;
use crate::nodes::sim::city_tests::parcel_slot::fixtures::install_stock;
use crate::nodes::sim::city_tests::parcel_slot::growth_fixtures::{execute, scan};
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::{LandId, LandKind};
use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::{FOOD, MACHINERY};
use crate::simulation::buildings::allocator::placement::parcel_slot::growth::landing_plot;
use crate::simulation::economy::demand::DemandSpawnAction;
use crate::simulation::parcels::book::PlotToBuild;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::geom::twice_area;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::lot::{LotScratch, holds_within_reach, rest_in_parcels};
use crate::simulation::parcels::rect::RectScratch;
use crate::simulation::parcels::types::Point;

// The open town's main street runs along z = 100 m; its north side's land 8 m off the centre.
const NORTH_Z: f32 = 108.0;

// The open town with the stock and its north side zoned industrial low from x = 120 to 330 m:
// one box-split block whose free parcels hold no factory alone.
fn town() -> SimCore {
    town_of(120.0, 330.0)
}

// The open town with the stock and its north side zoned industrial low from x = `from` to `to`.
fn town_of(from: f32, to: f32) -> SimCore {
    let mut core = open_town();
    install_stock(&mut core);
    let industry = LineValue::Land(LandUse::IndustrialLow);
    assert!(zone(&mut core, industry, (from, NORTH_Z), (to, NORTH_Z)));
    core.adopt_book_and_seal_take();
    check(&mut core, "zoned");
    core
}

// The plot `asset` lands on from the free land `key` now.
fn plot_of(core: &SimCore, key: u64, asset: &str) -> Option<PlotToBuild> {
    let land_use = core.parcels.free_parcel(key)?.land_use?;
    let need = crate::simulation::buildings::allocator::placement::parcel_slot::parcel_need(core.allocator.registry.get(asset)?, land_use)?;
    let (mut lot, mut rect) = (LotScratch::default(), RectScratch::default());
    landing_plot(&core.parcels, key, &need, &core.region_graph, &mut lot, &mut rect)
}

fn spawn(key: u64) -> DemandSpawnAction {
    DemandSpawnAction {
        parcel_id: LandId::free(key),
        asset_id: MACHINERY.to_owned(),
    }
}

// The first free industrial land (blocks and parcels in the book's order) a machinery factory
// lands on as a lot of a joined plot, or with `joined` false of any plot.
fn first_lot(core: &SimCore, joined: bool) -> Option<(u64, PlotToBuild)> {
    let book = &core.parcels;
    book.painted_blocks().find_map(|(_, entry)| {
        (0..entry.free_parcels().len())
            .filter(|&i| entry.cut.land_use[i] == Some(LandUse::IndustrialLow))
            .find_map(|i| {
                let plot = plot_of(core, entry.keys[i], MACHINERY)?;
                (plot.rest.is_some() && (!joined || plot.parcels.len() > 1))
                    .then_some((entry.keys[i], plot))
            })
    })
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

// Every painted block's free parcels and keys, by block key.
type Free = Vec<(u64, Point, Vec<Vec<Point>>, Vec<u64>)>;

fn free(core: &SimCore) -> Free {
    (core.parcels.painted_blocks())
        .map(|(key, e)| {
            let parcels = e.free_parcels().iter().map(|p| p.polygon.clone()).collect();
            (key, e.origin, parcels, e.keys.clone())
        })
        .collect()
}

/// `PARCEL-77` L2: a machinery factory whose need fits no single free parcel lands on the lot
/// cut of the joined plot of the box split it stands on (its built parcel the lot, its pose the
/// preview's, one lot counted as a joined plot's, no trial refused); every free parcel of the
/// block outside the plot is a free parcel to the bit after, the plot's other land lies in its
/// new free parcels, and the book equals the book from nothing.
#[test]
fn a_factory_on_a_joined_plot_takes_a_lot() {
    let mut core = town();
    let (key, plot) = first_lot(&core, true).expect("a joined plot of the box split with a lot");
    let rest = plot.rest.clone().unwrap();
    let whole = (crate::simulation::buildings::allocator::placement::parcel_slot::growth::free_land_plot)(
        &core.parcels,
        key,
        &crate::simulation::buildings::allocator::placement::parcel_slot::parcel_need(
            core.allocator.registry.get(MACHINERY).unwrap(),
            LandUse::IndustrialLow,
        )
        .unwrap(),
        &mut RectScratch::default(),
    )
    .unwrap();
    assert_eq!(whole.parcels, plot.parcels, "the lot is cut of the plot the land names");
    assert!(twice_area(&plot.polygon) < twice_area(&whole.polygon), "a lot, not the plot");
    let entry = core.parcels.free_block(plot.block).unwrap();
    let outside: Vec<Vec<Point>> = (entry.free_parcels().iter().enumerate())
        .filter(|(i, _)| !plot.parcels.contains(&(*i as u32)))
        .map(|(_, p)| p.polygon.clone())
        .collect();
    let preview = (core.allocator)
        .free_land_pose(&core.parcels, key, MACHINERY, &core.region_graph)
        .expect("a preview");
    let land = core.parcels.land_counters();
    let index = execute(&mut core, &spawn(key)).expect("a factory on the lot");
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
    let now = core.parcels.land_counters();
    assert_eq!(
        (now.lots - land.lots, now.lots_refused - land.lots_refused),
        (1, 0)
    );
    assert_eq!(now.joined_lots - land.joined_lots, 1, "a joined plot's lot");
    let after = core.parcels.free_block(plot.block).expect("the lot's block");
    let after: Vec<&Vec<Point>> = after.free_parcels().iter().map(|p| &p.polygon).collect();
    for p in &outside {
        assert!(after.contains(&p), "a free parcel outside the plot moved: {p:?}");
    }
    let new: i128 = (after.iter())
        .filter(|p| !outside.contains(p))
        .map(|p| twice_area(p))
        .sum();
    assert!(rest_in_parcels(&rest, new), "the rest lies in the new free parcels");
    check(&mut core, "the joined plot's lot");
}

/// `PARCEL-77` L2: two machinery factories on lots of the town's industrial block (the first a
/// joined plot's), released in either order, give the free cut back byte for byte; the book
/// equals the book from nothing after every step.
#[test]
fn the_lots_of_a_joined_plot_released_give_the_free_cut_back() {
    for reverse in [false, true] {
        let mut core = town();
        let before = free(&core);
        let mut placed = Vec::new();
        for (k, joined) in [true, false].into_iter().enumerate() {
            let (key, _) = first_lot(&core, joined).expect("a lot");
            let land = core.parcels.land_counters();
            let index = execute(&mut core, &spawn(key)).expect("a factory on a lot");
            let now = core.parcels.land_counters();
            assert_eq!((now.lots - land.lots, now.lots_refused - land.lots_refused), (1, 0));
            if joined {
                assert_eq!(now.joined_lots - land.joined_lots, 1);
            }
            check(&mut core, &format!("lot {k}"));
            placed.push(core.allocator.building_handles.handle(index));
        }
        if reverse {
            placed.reverse();
        }
        for handle in placed {
            let index = (core.allocator.building_handles.resolve(handle)).expect("standing");
            core.bulldoze_building(index);
            check(&mut core, &format!("reverse {reverse}: released"));
        }
        assert!(free(&core) == before, "reverse {reverse}: the free cut back");
    }
}

/// `PARCEL-77` L2: a town with a joined plot's lot saved and loaded holds the same built parcels
/// (ids, polygons, sites) and the same free parcels and keys in every painted block; the lot
/// released after the load gives the free cut back.
#[test]
fn a_save_and_load_keeps_a_joined_plots_lot() {
    let mut core = town();
    let before = free(&core);
    let (key, _) = first_lot(&core, true).expect("a joined plot's lot");
    let land = core.parcels.land_counters();
    let index = execute(&mut core, &spawn(key)).expect("a factory on the lot");
    assert_eq!(core.parcels.land_counters().joined_lots - land.joined_lots, 1);
    let handle = core.allocator.building_handles.handle(index);
    let state = |core: &SimCore| {
        let built: Vec<_> = (core.parcels.built().iter())
            .map(|(id, r)| (id, r.clone(), core.parcels.built().site(id).cloned()))
            .collect();
        (built, free(core))
    };
    let live = state(&core);
    let path = std::env::temp_dir().join(format!("metrum_joined_lot_{}.sqlite", std::process::id()));
    let path = path.to_str().unwrap().to_owned();
    core.save_game_settled_at(&path, None, 0).expect("saved");
    core.load_game_internal(&path).expect("loaded");
    let _ = std::fs::remove_file(&path);
    core.adopt_book_and_seal_take();
    assert!(state(&core) == live, "the lot loads as it stood");
    check(&mut core, "loaded");
    let index = (core.allocator.building_handles.resolve(handle)).expect("standing");
    core.bulldoze_building(index);
    check(&mut core, "released after the load");
    assert!(free(&core) == before, "the free cut back");
}

// The hours the workers' test runs: until the town's scan offers nothing more.
const HOURS: usize = 3;

// A queued spawn of `action` executed as the game executes it, its built parcel checked against
// the plot its land gave just before (the lot when its trial stood): the plot and the placement
// agree. The placement's index, and whether it took a joined plot's lot.
fn landed(core: &mut SimCore, action: &DemandSpawnAction) -> (Option<usize>, bool) {
    let LandKind::Free(key) = action.parcel_id.kind() else {
        panic!("a spawn names free land");
    };
    let plot = plot_of(core, key, &action.asset_id);
    let land = core.parcels.land_counters();
    let result = execute(core, action).ok();
    let now = core.parcels.land_counters();
    if let (Some(index), Some(plot)) = (result, &plot)
        && now.lots > land.lots
    {
        let id = built_id(core, index);
        let polygon = &core.parcels.built().get(id).unwrap().polygon;
        assert_eq!(polygon, &world(plot, &plot.polygon), "{action:?}");
    }
    (result, now.joined_lots > land.joined_lots)
}

/// `PARCEL-77` L2, workers: on the town, machinery factories queued on the free land of every
/// joined plot's lot in turn (as the seeded sequences queue them: no fixture's scan offers a
/// joined plot of the box split, its single parcels hold its factories), then the scan's
/// industrial candidates of three hours executed in order, give the same spawns, placements,
/// built parcels and free parcels on one worker and on eight, with joined plots' lots among
/// them; each placement's built parcel is the plot its land gave just before.
#[test]
fn the_same_hour_on_1_and_8_workers() {
    let hour = |workers: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .build()
            .expect("a worker pool");
        pool.install(|| {
            let mut core = town();
            let (mut actions, mut placed) = (Vec::new(), Vec::new());
            // each joined plot's lot at most once: a refused one is not asked again
            while let Some((key, _)) = first_lot(&core, true).filter(|_| actions.len() < 8) {
                let (result, joined) = landed(&mut core, &spawn(key));
                actions.push(spawn(key));
                placed.push(result);
                if !joined {
                    break;
                }
            }
            for _ in 0..HOURS {
                let found = scan(&mut core);
                for action in found.industrial.iter().map(|c| c.action.clone()) {
                    placed.push(landed(&mut core, &action).0);
                    actions.push(action);
                }
            }
            let built: Vec<_> = (core.parcels.built().iter())
                .map(|(id, record)| (id, record.clone()))
                .collect();
            let land = core.parcels.land_counters();
            (actions, placed, built, free(&core), land.lots, land.joined_lots)
        })
    };
    let one = hour(1);
    eprintln!("joined lots {}, lots {}, spawns {}", one.5, one.4, one.0.len());
    assert!(one.5 > 0, "a joined plot's lot among the landings: {:?}", one.0);
    assert!(hour(8) == one, "the same hour on eight workers");
}

// A food factory placed on the lot of a joined plot of `town_of(200.0, 450.0)` that keeps land
// beside the lot, and the plot its land gave: one lot, counted as kept, no trial refused.
fn factory_with_kept_land(core: &mut SimCore) -> (usize, PlotToBuild) {
    let (key, plot) = (core.parcels.painted_blocks())
        .flat_map(|(_, e)| e.keys[..e.free_parcels().len()].to_vec())
        .find_map(|key| {
            let plot = plot_of(core, key, FOOD)?;
            (plot.rest.is_some() && plot.parcels.len() > 1).then_some((key, plot))
        })
        .expect("a joined plot's lot of a food factory");
    let land = core.parcels.land_counters();
    let action = DemandSpawnAction {
        parcel_id: LandId::free(key),
        asset_id: FOOD.to_owned(),
    };
    let index = execute(core, &action).expect("a food factory on the lot");
    let now = core.parcels.land_counters();
    assert_eq!(
        (now.lots - land.lots, now.lots_refused - land.lots_refused),
        (1, 0)
    );
    assert_eq!((now.kept_lots - land.kept_lots, now.kept_refused - land.kept_refused), (1, 0));
    (index, plot)
}

/// `PARCEL-99`: a building whose built parcel is the leaf kept round its lot, wider than the
/// lot, stands after a load and after an asset reload: not broken, on its plot choice, where it
/// stood. (The load asked for the lot's street corners among the parcel's, and broke it.)
#[test]
fn a_building_with_kept_land_stands_after_a_load_and_a_reload() {
    let mut core = town_of(200.0, 450.0);
    let (index, _) = factory_with_kept_land(&mut core);
    let handle = core.allocator.building_handles.handle(index);
    let state = |core: &SimCore| {
        let index = core.allocator.building_handles.resolve(handle).expect("standing");
        let b = &core.allocator.buildings[index];
        (b.broken, b.plot_choice, b.center_x, b.center_y, b.facing_dir)
    };
    let live = state(&core);
    assert!(!live.0 && live.1.is_some());
    core.refresh_after_asset_registry();
    assert_eq!(state(&core), live, "after an asset reload");
    let path = std::env::temp_dir().join(format!("metrum_kept_land_{}.sqlite", std::process::id()));
    let path = path.to_str().unwrap().to_owned();
    core.save_game_settled_at(&path, None, 0).expect("saved");
    core.load_game_internal(&path).expect("loaded");
    let _ = std::fs::remove_file(&path);
    core.adopt_book_and_seal_take();
    assert_eq!(state(&core), live, "after a load");
}

/// `PARCEL-77` L3 in the game's flow: on the town's north side zoned industrial low from x =
/// 200 to 450 m, a food factory's lot of a joined plot crosses a cut of the plot, so the block
/// cut with it leaves land in no parcel; that land stays with the building (one lot, counted as
/// kept, no trial refused): its built parcel holds the lot and is larger, the building's land
/// (its border and paved yard) is the book's record, the site the lot's, and the book equals
/// the book from nothing; released, the free cut is back.
#[test]
fn a_joined_plots_kept_land_is_the_buildings_land() {
    let mut core = town_of(200.0, 450.0);
    let before = free(&core);
    let (index, plot) = factory_with_kept_land(&mut core);
    let id = built_id(&core, index);
    let polygon = core.parcels.built().get(id).unwrap().polygon.clone();
    let lot = world(&plot, &plot.polygon);
    assert!(twice_area(&polygon) > twice_area(&lot), "the lot and the land kept with it");
    assert!(holds_within_reach(&polygon, &lot), "the built parcel holds the lot");
    assert_eq!(core.allocator.built_land_drift(&core.parcels), None, "the building's land");
    check(&mut core, "the kept land");
    core.bulldoze_building(index);
    check(&mut core, "released");
    assert!(free(&core) == before, "the free cut back");
}
