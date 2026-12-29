// SPDX-License-Identifier: GPL-3.0-or-later

//! A lot of a joined group of apartment parcels (`PARCEL-86`, `docs/parcels.md` section 20.34,
//! the rest of a group): the building takes a lot of its own width, a rest too narrow for a
//! parcel goes to the free parcel beside the group, and with none beside the group is taken
//! whole. In every order of landings and of releases the free cut comes back, and no single
//! release leaves land in no parcel.

use crate::nodes::sim::city_tests::parcel_book::fixtures::{check, commit, fill};
use crate::nodes::sim::city_tests::parcel_slot::growth_fixtures::execute;
use crate::nodes::sim::city_tests::parcel_slot::turn_fixtures::{
    LAND, apartment, free, grow, slabs, town,
};
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::LandId;
use crate::simulation::buildings::allocator::placement::parcel_slot::parcel_need;
use crate::simulation::buildings::allocator::placement::parcel_slot::growth::landing_plot;
use crate::simulation::core::config::WorldConfig;
use crate::simulation::economy::city_books::CityTreasury;
use crate::simulation::economy::demand::DemandSpawnAction;
use crate::simulation::parcels::book::PlotToBuild;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::geom::twice_area;
use crate::simulation::parcels::lot::LotScratch;
use crate::simulation::parcels::rect::RectScratch;
use crate::simulation::parcels::types::Point;

// Twice 10 m2 in square millimetres: what the cuts' rounding may leave off a town's parcels
// (1 mm along every side line, 9 mm along a lot's); a rest that is lost is hundreds of m2.
const ROUNDING: i128 = 20_000_000;

const ORDERS: [[usize; 3]; 6] = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];

// One block of `w` by `d` metres between its streets' middles, every side zoned for apartments.
fn block_town(w: f32, d: f32) -> SimCore {
    let mut core = SimCore {
        treasury: CityTreasury::new(1.0e9),
        ..SimCore::new(WorldConfig::new(1024.0, 1024.0, 40.0, 10.0))
    };
    core.benchmark_mode = false;
    core.precompute_road_mesh_data();
    let (x, z) = (w / 2.0, d / 2.0);
    for (a, b) in [((-x, -z), (x, -z)), ((x, -z), (x, z)), ((x, z), (-x, z)), ((-x, z), (-x, -z))] {
        commit(&mut core, a, b);
    }
    core.adopt_book_and_seal_take();
    slabs(&mut core);
    fill(&mut core, LineValue::Land(LAND), 0.0, 15.0 - z);
    check(&mut core, "zoned");
    core
}

// The open town with a fourth family 80 m wide, for which two parcels of 40 m or less are too
// narrow: it takes three.
fn town_of_threes() -> SimCore {
    let mut core = town();
    (core.allocator.registry).register("fixture", apartment(8), String::new());
    core
}

// The plot a slab of `cells` lands on from the free land `key`.
fn plot_of(core: &SimCore, key: u64, cells: u32) -> Option<PlotToBuild> {
    let need = parcel_need(core.allocator.registry.get(&asset(cells))?, LAND)?;
    let (mut lot, mut rect) = (LotScratch::default(), RectScratch::default());
    landing_plot(&core.parcels, key, &need, &core.region_graph, &mut lot, &mut rect)
}

fn asset(cells: u32) -> String {
    format!("fixture:building.residential.slab_{cells}")
}

fn land(core: &mut SimCore, key: u64, cells: u32) -> bool {
    let action = DemandSpawnAction {
        parcel_id: LandId::free(key),
        asset_id: asset(cells),
    };
    execute(core, &action).is_ok()
}

// The free apartment parcels' keys and polygons, in the book's order.
fn homes(core: &SimCore) -> Vec<(u64, Vec<Point>)> {
    (core.parcels.painted_blocks())
        .flat_map(|(block, e)| {
            (e.free_parcels().iter().zip(&e.keys).zip(&e.cut.land_use))
                .filter(|(_, land_use)| **land_use == Some(LAND))
                .map(move |((p, &key), _)| (key, core.parcels.to_world(block, &p.polygon).unwrap()))
        })
        .collect()
}

// Twice the area of the apartments' land in parcels, free and built.
fn held(core: &SimCore) -> i128 {
    let built = (core.parcels.built().iter()).filter(|(_, r)| r.land_use == LAND);
    let built: i128 = built.map(|(_, r)| twice_area(&r.polygon)).sum();
    built + homes(core).iter().map(|(_, p)| twice_area(p)).sum::<i128>()
}

/// A lot of a pair and of a group of three: the built parcel is the lot, every free parcel but
/// the group's and the one beside is as it was, and that one holds the rest.
#[test]
fn the_rest_of_a_group_goes_to_the_free_parcel_beside() {
    for (cells, parcels) in [(5, 2), (8, 3)] {
        let mut core = town_of_threes();
        let all = homes(&core);
        let (key, plot) = (all.iter())
            .filter_map(|&(key, _)| Some((key, plot_of(&core, key, cells)?)))
            .find(|(_, plot)| plot.beside.is_some())
            .expect("a group whose rest goes beside");
        assert_eq!(plot.parcels.len(), parcels);
        let rest = twice_area(plot.rest.as_ref().unwrap());
        let entry = core.parcels.free_block(plot.block).unwrap();
        let next = entry.keys[plot.beside.unwrap() as usize];
        let moved: Vec<u64> = (plot.parcels.iter()).map(|&i| entry.keys[i as usize]).collect();
        let lot: Vec<Point> = core.parcels.to_world(plot.block, &plot.polygon).unwrap();
        let (land_before, lots) = (held(&core), core.parcels.land_counters());
        assert!(land(&mut core, key, cells));
        let now = core.parcels.land_counters();
        assert_eq!((now.lots - lots.lots, now.lots_refused - lots.lots_refused), (1, 0));
        assert!(core.parcels.built().iter().any(|(_, r)| r.polygon == lot), "the lot is built");
        let after = homes(&core);
        let mut grown = 0;
        for (k, p) in &all {
            if *k == next {
                grown -= twice_area(p);
            } else if !moved.contains(k) {
                assert!(after.iter().any(|(_, q)| q == p), "a parcel outside the group moved");
            }
        }
        for (_, p) in after.iter().filter(|(_, p)| all.iter().all(|(_, q)| q != p)) {
            grown += twice_area(p);
        }
        assert!((grown - rest).abs() < ROUNDING, "the rest {rest} lies beside: {grown}");
        assert!((held(&core) - land_before).abs() < ROUNDING);
        check(&mut core, "the lot");
    }
}

// The middle of `plot` along the open town's main street.
fn middle(plot: &PlotToBuild) -> i64 {
    let x = |p: &Point| p[0] + plot.origin[0];
    let (lo, hi) = (plot.polygon.iter().map(x).min(), plot.polygon.iter().map(x).max());
    (lo.unwrap() + hi.unwrap()) / 2
}

// The free land on the north side whose plot for a slab of `cells` has its middle nearest to
// `at`, and that plot; with `between` of the groups between two free parcels whose rest is too
// narrow for a parcel.
fn nearest(core: &SimCore, at: i64, cells: u32, between: bool) -> Option<(u64, PlotToBuild)> {
    let narrow = |plot: &PlotToBuild| {
        plot.beside.is_some() && plot.ends.is_some_and(|e| e.beside.iter().all(Option::is_some))
    };
    (homes(core).iter().filter(|(_, p)| p[0][1] > 100_000))
        .filter_map(|&(key, _)| Some((key, plot_of(core, key, cells)?)))
        .filter(|(_, plot)| !between || narrow(plot))
        .min_by_key(|(key, plot)| ((middle(plot) - at).abs(), *key))
}

/// Slabs of 30, 50 and 80 m landing side by side round one place in every order, on a free
/// street and between buildings that stand on both parcels beside the first group: pairs and
/// threes, with a free parcel beside and with none. In every order of releases no land is lost
/// at any step and the free cut comes back.
#[test]
fn every_order_of_landings_and_releases_gives_the_free_cut_back() {
    // landings on a group of two and of three, whose rest went beside, was a parcel, and stayed
    let mut seen = [[0; 3]; 2];
    let mut refused = 0;
    let places = [
        (-385_000, None),
        (-210_000, None),
        (-210_000, Some(5)),
        (-210_000, Some(8)),
        (-310_000, Some(8)),
    ];
    for (at, closed) in places {
        for order in ORDERS {
            let mut at = at;
            let mut core = town_of_threes();
            let (before, whole) = (free(&core), held(&core));
            if let Some(cells) = closed {
                let (_, plot) = nearest(&core, at, cells, true).expect("a group");
                at = middle(&plot);
                let entry = core.parcels.free_block(plot.block).unwrap();
                let beside = plot.ends.unwrap().beside.map(|i| entry.keys[i.unwrap() as usize]);
                assert!(beside.iter().all(|&key| land(&mut core, key, 3)));
            }
            for place in order {
                let cells = [3, 5, 8][place];
                let Some((key, plot)) = nearest(&core, at, cells, false) else {
                    // the buildings before left no land for it
                    continue;
                };
                let lots = core.parcels.land_counters();
                assert!(land(&mut core, key, cells));
                let now = core.parcels.land_counters();
                refused += now.lots_refused - lots.lots_refused;
                if let n @ 2.. = plot.parcels.len() {
                    let lot = now.lots > lots.lots;
                    seen[n - 2][if !lot { 2 } else { usize::from(plot.beside.is_none()) }] += 1;
                }
                assert!((held(&core) - whole).abs() < ROUNDING, "{order:?}: land lost");
                check(&mut core, "landed");
            }
            let ids: Vec<u64> = core.parcels.built().iter().map(|(id, _)| id).collect();
            let (closing, ids) = ids.split_at(if closed.is_some() { 2 } else { 0 });
            let full = core.parcels.clone_for_test();
            for release in ORDERS {
                core.parcels = full.clone_for_test();
                for &id in release.iter().filter_map(|&i| ids.get(i)).chain(closing) {
                    core.parcels.release_built(id).unwrap();
                    let lost = whole - held(&core);
                    assert!(lost.abs() < ROUNDING, "{at} {order:?} {release:?}: {lost} lost");
                    check(&mut core, "released");
                }
                assert_eq!(free(&core), before, "{at} {order:?} {release:?}: the free cut");
            }
        }
    }
    eprintln!("pairs and threes, the rest [beside, a parcel, kept]: {seen:?}, refused {refused}");
    assert!(seen.iter().all(|s| s[0] > 0 && s[2] > 0), "{seen:?}");
}

/// The open street and two blocks grown full: every building released alone leaves all its land
/// in parcels, the book as from nothing.
#[test]
fn no_single_release_of_a_full_town_leaves_land_in_no_parcel() {
    for (name, mut core) in [
        ("street", town()),
        ("200 x 150", block_town(200.0, 150.0)),
        ("300 x 90", block_town(300.0, 90.0)),
    ] {
        let whole = held(&core);
        let placed = grow(&mut core);
        assert!(placed.values().sum::<u32>() > 5, "{name}: {placed:?}");
        assert!((held(&core) - whole).abs() < ROUNDING, "{name}: land lost when full");
        let full = core.parcels.clone_for_test();
        let ids: Vec<u64> = full.built().iter().map(|(id, _)| id).collect();
        let c = full.land_counters();
        eprintln!("{name}: {placed:?}, lots {} refused {}", c.lots, c.lots_refused);
        for id in ids {
            core.parcels = full.clone_for_test();
            core.parcels.release_built(id).unwrap();
            let lost = whole - held(&core);
            assert!(lost.abs() < ROUNDING, "{name}: {lost} lost when {id} goes");
            check(&mut core, name);
        }
    }
}
