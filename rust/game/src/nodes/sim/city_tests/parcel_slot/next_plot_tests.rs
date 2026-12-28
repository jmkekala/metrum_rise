// SPDX-License-Identifier: GPL-3.0-or-later

//! The next joined plot (`PARCEL-35`, round NP2, `docs/parcels.md` 19.21 step 1): a factory
//! whose block's first joined plot the site solve refuses walks the block's order of plots and
//! stands on the next one, through the scan, the landing and the lot query alike; a block whose
//! every plot is refused gives nothing and places no plot twice a scan. The refusals are a
//! test's ground (`refuse_sites_at`): a site solve centred on a point refuses. Since round UN2
//! (`PARCEL-42`, `docs/parcels.md` 20.33) the industry grain is sized for the largest factory and
//! the painted town's factories stand on one parcel, so the walk is shown with the row house,
//! which still takes joined plots of the houses' parcels (the rule is the same for every need).

use crate::nodes::sim::city_tests::parcel_book::fixtures::{block_at, fill, grid_city};
use crate::nodes::sim::city_tests::parcel_slot::fixtures::{install_stock, painted_town};
use crate::nodes::sim::city_tests::parcel_slot::growth_fixtures::{execute, scan};
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::{BuildingSiteEnvironment, LandId, LandKind};
use crate::simulation::buildings::allocator::placement::parcel_slot::{
    parcel_need, parcel_pose, plot_of,
};
use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::ROW;
use crate::simulation::buildings::allocator::placement::parcel_slot::growth::joined_request;
use crate::simulation::economy::demand::DemandSpawnAction;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::rect::RectScratch;
use godot::prelude::Vector2;

const LAND: LandUse = LandUse::ResidentialMedium;

// One plot of a factory's order in a block as the landing reads it now: its parcels by key, its
// name's key, the first rung's pose centre, and whether the slot resolves on it.
#[derive(Clone, Debug, PartialEq)]
struct Ordered {
    parcels: Vec<u64>,
    name: Option<u64>,
    centre: Option<Vector2>,
    stands: bool,
}

// `asset`'s order of plots in the block `block` (`ParcelBook::plot_order`), as `Ordered`.
fn order_of(core: &SimCore, asset: &str, block: u64) -> Vec<Ordered> {
    let book = &core.parcels;
    let entry = book.free_block(block).expect("a zoned block");
    let road_block = book.block(block).expect("a block");
    let need = (core.allocator.registry.get(asset))
        .and_then(|entry| parcel_need(entry, LAND))
        .expect("a factory's need");
    let request = joined_request(&need, block);
    let mut scratch = RectScratch::default();
    let order = book.plot_order(block, &request, LAND).expect("an order");
    order
        .map(|o| {
            let plot = book
                .plot_to_build(block, &o.plot, LAND)
                .expect("a plot to build");
            let land = (plot.key, plot.generation);
            let pose = parcel_pose(
                &need,
                &plot_of(&plot),
                land,
                road_block,
                &core.region_graph,
                &mut scratch,
            );
            let stands = (core.allocator)
                .resolve_parcel_slot(
                    asset,
                    &plot,
                    road_block,
                    core.config.zone_cell_m,
                    &core.zone_profiles,
                    &core.region_graph,
                    &core.transit_network.roadbed,
                    &core.heightmap,
                    core.demand.runtime_catalog(),
                )
                .is_ok();
            Ordered {
                parcels: (o.plot.parcels.iter())
                    .map(|&i| entry.keys[i as usize])
                    .collect(),
                name: o.name.map(|i| entry.keys[i as usize]),
                centre: pose.ok().map(|p| p.center),
                stands,
            }
        })
        .collect()
}

// The case of the painted town: the first block, factory and pair of plots `(a, b)` of its order
// where `a` is the first plot with a name that stands and `b` the next one with a name that
// stands at another centre.
fn case_of(core: &SimCore) -> (u64, &'static str, Vec<Ordered>, usize, usize) {
    for (x, z) in [(0.0, -100.0)] {
        let block = block_at(core, x, z);
        for asset in [ROW] {
            let order = order_of(core, asset, block);
            let standing = |o: &Ordered| o.name.is_some() && o.stands;
            let Some(a) = order.iter().position(standing) else {
                continue;
            };
            let next = (order.iter().enumerate().skip(a + 1))
                .find(|(_, o)| standing(o) && o.centre != order[a].centre);
            if let Some((b, _)) = next {
                return (block, asset, order, a, b);
            }
        }
    }
    panic!("no row-house block of the painted town has two standing joined plots");
}

// The free parcels' keys of the block `block`, in the cut's order.
fn free_keys(core: &SimCore, block: u64) -> Vec<u64> {
    core.parcels
        .free_block(block)
        .map_or(Vec::new(), |e| e.keys.clone())
}

// The scan's candidates of `asset` on free land, by land key.
fn offered(core: &mut SimCore, asset: &str) -> Vec<u64> {
    let found = scan(core);
    let mut lands: Vec<u64> = (found.residential.iter())
        .filter(|c| c.action.asset_id == asset)
        .filter_map(|c| match c.action.parcel_id.kind() {
            LandKind::Free(key) => Some(key),
            _ => None,
        })
        .collect();
    lands.sort_unstable();
    lands
}

/// The pick refused by the site solve: the scan offers the factory at the next standing plot's
/// name, the landing builds it on that plot, the lot query reads the same plot standing; its
/// removal gives the block's free parcels back and its undo takes the same ones again.
#[test]
fn a_refused_pick_passes_the_factory_to_the_next_joined_plot() {
    let mut core = painted_town();
    let (block, asset, before, a, b) = case_of(&core);
    core.allocator
        .refuse_sites_at(before[a].centre.expect("a pose"));
    let order = order_of(&core, asset, block);
    assert!(!order[a].stands && order[b].stands, "{order:?}");
    // every plot before `b` with a name is refused now: `b` is the asset's plot
    assert!(
        (order[..b].iter()).all(|o| o.name.is_none() || !o.stands),
        "{order:?}"
    );
    let name = order[b].name.expect("a name");
    let lands = offered(&mut core, asset);
    assert!(lands.contains(&name), "{lands:?} lacks {name}");
    if order[a].name != Some(name) {
        assert!(!lands.contains(&order[a].name.unwrap()), "{lands:?}");
    }
    // the lot query: the row of the land and the asset is on the same plot and stands
    let catalog = core.demand.shared_runtime_catalog();
    let env = BuildingSiteEnvironment {
        road_surface: &core.transit_network.roadbed,
        terrain: &core.heightmap,
        parcels: Some(&core.parcels),
    };
    let (rows, causes) =
        (core.allocator).lot_causes(core.config.zone_cell_m, &core.zone_profiles, &core.region_graph, &catalog, env);
    let free =
        (rows.iter()).filter(|r| matches!(LandId::from_raw(r.parcel).kind(), LandKind::Free(_)));
    let (row, cause) = (free.zip(&causes))
        .find(|(r, _)| r.parcel == name && r.asset == asset)
        .expect("the land's row");
    assert_eq!(
        (row.refusal.as_deref(), cause.step),
        (None, ""),
        "{cause:?}"
    );
    assert_eq!(cause.parcels.len(), order[b].parcels.len());
    let mut got = cause.parcels.clone();
    let mut want = order[b].parcels.clone();
    got.sort_unstable();
    want.sort_unstable();
    assert_eq!(got, want);
    // the landing, at the land's minute
    let action = DemandSpawnAction {
        parcel_id: LandId::free(name),
        asset_id: asset.to_owned(),
    };
    let free_before = free_keys(&core, block);
    let index = execute(&mut core, &action).expect("the factory lands");
    let free_after = free_keys(&core, block);
    let taken: Vec<u64> = (free_before.iter())
        .filter(|k| !free_after.contains(k))
        .copied()
        .collect();
    let mut taken_sorted = taken.clone();
    taken_sorted.sort_unstable();
    assert_eq!(taken_sorted, want, "the landing took the plot offered");
    assert!(matches!(
        core.allocator.buildings[index].parcel_id.kind(),
        LandKind::Built(_)
    ));
    // its removal gives the parcels back, its undo takes them again
    let count = core.allocator.buildings.len();
    assert!(core.bulldoze_building(index));
    core.adopt_book_and_seal_take();
    assert_eq!(
        free_keys(&core, block),
        free_before,
        "the removal gives the parcels back"
    );
    assert!(core.undo_action_internal());
    core.adopt_book_and_seal_take();
    assert_eq!(core.allocator.buildings.len(), count);
    assert_eq!(
        free_keys(&core, block),
        free_after,
        "the undo takes the same parcels"
    );
}

// A town of one row-house block (the painted town's grid, its row-house block at (0, -100)):
// every joined plot's work of a scan is that block's.
fn one_block_town() -> (SimCore, u64) {
    let mut core = grid_city();
    install_stock(&mut core);
    fill(&mut core, LineValue::Land(LAND), 0.0, -100.0);
    core.adopt_book_and_seal_take();
    let block = block_at(&core, 0.0, -100.0);
    (core, block)
}

/// Every plot refused: the block offers no row house (factories before round UN2), each plot of
/// its order is placed once a scan and solved once, and the next hour on the same land solves
/// none again (the shared cache keeps the refusals).
#[test]
fn a_block_whose_every_plot_is_refused_gives_nothing_and_asks_no_plot_twice() {
    use crate::simulation::buildings::allocator::placement::parcel_slot::growth::ScanCounts;
    let (mut core, block) = one_block_town();
    let mut plots = 0;
    let mut named = 0;
    for asset in [ROW] {
        let order = order_of(&core, asset, block);
        assert!(
            order.iter().any(|o| o.stands),
            "{asset}: something stands to refuse"
        );
        for o in &order {
            if let Some(centre) = o.centre {
                core.allocator.refuse_sites_at(centre);
            }
            named += usize::from(o.name.is_some() && o.centre.is_some());
        }
        plots += order.len() as u64;
    }
    let solves = core.allocator.site_feasibility_solve_count();
    ScanCounts::start();
    let first = (offered(&mut core, ROW), offered(&mut core, ROW));
    let counts = ScanCounts::stop();
    assert_eq!(first, (Vec::new(), Vec::new()));
    // `offered` scans twice: each scan places every plot of both orders once
    assert_eq!(counts.joined, 2 * plots, "{counts:?}");
    let solved = core.allocator.site_feasibility_solve_count() - solves;
    assert!(
        solved as usize <= named,
        "{solved} solves for {named} plots with a pose"
    );
    let again = core.allocator.site_feasibility_solve_count();
    assert_eq!(offered(&mut core, ROW), Vec::<u64>::new());
    assert_eq!(
        core.allocator.site_feasibility_solve_count(),
        again,
        "the next hour solves no refused plot again"
    );
}

/// The same town twice and on 1 and 8 workers: the same candidates, the same landing.
#[test]
fn the_next_plot_is_the_same_on_any_worker_count() {
    let run = |workers: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .build()
            .expect("a pool");
        pool.install(|| {
            let mut core = painted_town();
            let (block, asset, before, a, b) = case_of(&core);
            core.allocator
                .refuse_sites_at(before[a].centre.expect("a pose"));
            let found = scan(&mut core);
            let candidates: Vec<(u64, String)> = (found.residential.iter())
                .map(|c| (c.action.parcel_id.raw(), c.action.asset_id.clone()))
                .collect();
            let name = before[b].name.expect("a name");
            let action = DemandSpawnAction {
                parcel_id: LandId::free(name),
                asset_id: asset.to_owned(),
            };
            let index = execute(&mut core, &action).expect("the factory lands");
            let building = &core.allocator.buildings[index];
            let pose = [building.center_x, building.center_y].map(f32::to_bits);
            (candidates, free_keys(&core, block), pose)
        })
    };
    let one = run(1);
    assert_eq!(run(1), one, "the same town twice");
    assert_eq!(run(8), one, "on eight workers");
}
