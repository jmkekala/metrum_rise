// SPDX-License-Identifier: GPL-3.0-or-later

//! The least land (`PARCEL-77` layer L4, `docs/parcels.md` section 10.1 "The land taken"): an
//! asset whose need fits no single free parcel of its block walks the plots of its need's order
//! by the land each offers (a joined plot of the box split its lot where the lot stands, else
//! itself whole), least first, equal lands in the order. On the open town's south side zoned
//! for shops from x = -500 m, kiosks land one an hour until a grocery fits no single parcel; its
//! order's first standing plot is a joined plot taken whole whose name holds a kiosk's candidate
//! (before the rule the grocery was offered nothing there), and a later plot's lot offers less:
//! the scan offers the grocery at that lot's name, the preview and the landing take that lot.

use crate::nodes::sim::city_tests::parcel_book::fixtures::{check, zone};
use crate::nodes::sim::city_tests::parcel_book::open_fixtures::open_town;
use crate::nodes::sim::city_tests::parcel_slot::fixtures::install_stock;
use crate::nodes::sim::city_tests::parcel_slot::growth_fixtures::{execute, scan};
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::{LandId, LandKind};
use crate::simulation::buildings::allocator::placement::parcel_slot::parcel_need;
use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::{GROCERY, KIOSK};
use crate::simulation::buildings::allocator::placement::parcel_slot::growth::{
    ScanCounts, joined_request, landing_plot,
};
use crate::simulation::economy::demand::DemandSpawnAction;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::geom::twice_area;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::lot::LotScratch;
use crate::simulation::parcels::rect::RectScratch;

const LAND: LandUse = LandUse::CommercialLow;

// The open town's main street runs along z = 100 m; its south side's land 8 m off the centre.
const SOUTH_Z: f32 = 92.0;

// One plot of an asset's order in a block as a landing on its name reads it now: its place in
// the order, its name's key, its parcels, the land it gives (twice its area, mm2: the lot where
// one is cut), and whether the placement stands on it so.
#[derive(Clone, Debug)]
struct Row {
    order: usize,
    name: Option<u64>,
    parcels: usize,
    land: i128,
    lot: bool,
    stands: bool,
}

// `asset`'s order of plots in the block `block`, each read through `landing_plot` on its name.
// For a need that fits no single free parcel of the block, the plot a name gives is the order's
// plot (cut to its lot where the lot stands), as the scan's walk places it.
fn order_of(core: &SimCore, asset: &str, block: u64) -> Vec<Row> {
    let book = &core.parcels;
    let entry = book.free_block(block).expect("a zoned block");
    let road_block = book.block(block).expect("a block");
    let need = (core.allocator.registry.get(asset))
        .and_then(|entry| parcel_need(entry, LAND))
        .expect("a need");
    let order = (book.plot_order(block, &joined_request(&need, block), LAND)).expect("an order");
    let (mut lot, mut rect) = (LotScratch::default(), RectScratch::default());
    order
        .enumerate()
        .map(|(j, o)| {
            let name = o.name.map(|i| entry.keys[i as usize]);
            let plot = name.and_then(|key| {
                landing_plot(book, key, &need, &core.region_graph, &mut lot, &mut rect)
            });
            let stands = plot.as_ref().is_some_and(|plot| {
                (core.allocator)
                    .resolve_parcel_slot(
                        asset,
                        plot,
                        road_block,
                        core.config.zone_cell_m,
                        &core.zone_profiles,
                        &core.region_graph,
                        &core.transit_network.roadbed,
                        &core.heightmap,
                        core.demand.runtime_catalog(),
                    )
                    .is_ok()
            });
            Row {
                order: j,
                name,
                parcels: plot.as_ref().map_or(0, |p| p.parcels.len()),
                land: plot.as_ref().map_or(0, |p| twice_area(&p.polygon)),
                lot: plot.as_ref().is_some_and(|p| p.rest.is_some()),
                stands,
            }
        })
        .collect()
}

fn m2(twice: i128) -> f64 {
    twice as f64 / 2.0e6
}

/// `PARCEL-77` L4: the grocery that fits no single shop parcel is offered on the plot of its
/// order that offers the least land, a joined plot's lot, not on the order's first standing plot
/// (taken whole, more land); the preview stands it where the landing does, and the landing takes
/// that lot (one joined plot's lot, no trial refused), the book equal to the book from nothing.
#[test]
fn the_walk_takes_the_least_land() {
    let mut core = open_town();
    install_stock(&mut core);
    let shops = LineValue::Land(LAND);
    assert!(zone(&mut core, shops, (-500.0, SOUTH_Z), (500.0, SOUTH_Z)));
    core.adopt_book_and_seal_take();
    let (mut lots, mut on_lots, mut joined) = (0, 0, 0);
    for hour in 0..40 {
        ScanCounts::start();
        let found = scan(&mut core);
        let counts = ScanCounts::stop();
        lots += counts.lots;
        on_lots += counts.on_lots;
        joined += counts.joined;
        let grocery = (found.commercial.iter())
            .filter(|c| c.action.asset_id == GROCERY)
            .find_map(|c| {
                let LandKind::Free(key) = c.action.parcel_id.kind() else {
                    return None;
                };
                let need = parcel_need(core.allocator.registry.get(GROCERY)?, LAND)?;
                let (mut lot, mut rect) = (LotScratch::default(), RectScratch::default());
                let plot = landing_plot(
                    &core.parcels,
                    key,
                    &need,
                    &core.region_graph,
                    &mut lot,
                    &mut rect,
                )?;
                (plot.parcels.len() > 1 && plot.rest.is_some()).then_some((key, plot))
            });
        let Some((key, plot)) = grocery else {
            let pick = (found.commercial.iter())
                .find(|c| c.action.asset_id == KIOSK)
                .or(found.commercial.first())
                .map(|c| c.action.clone());
            let Some(pick) = pick else {
                break;
            };
            let _ = execute(&mut core, &pick);
            continue;
        };
        eprintln!(
            "scans {}: lots asked {lots} (posed on the lot {on_lots}), joined plots walked {joined}",
            hour + 1
        );
        let order = order_of(&core, GROCERY, plot.block);
        let standing = || order.iter().filter(|r| r.name.is_some() && r.stands);
        let first = standing().next().expect("a standing plot");
        let least = standing().min_by_key(|r| (r.land, r.order)).unwrap();
        eprintln!("the grocery's order: {order:?}");
        assert_eq!(
            least.name,
            Some(key),
            "offered on the least land: {order:?}"
        );
        assert!(
            least.lot && least.parcels > 1,
            "a joined plot's lot: {least:?}"
        );
        assert!(
            first.order < least.order && first.land > least.land && !first.lot,
            "the order's first standing plot is taken whole and offers more land: {first:?}"
        );
        eprintln!(
            "first standing plot {} whole {:.1} m2; least land plot {} lot {:.1} m2",
            first.order,
            m2(first.land),
            least.order,
            m2(least.land)
        );
        let preview = (core.allocator)
            .free_land_pose(&core.parcels, key, GROCERY, &core.region_graph)
            .expect("a preview");
        let land = core.parcels.land_counters();
        let action = DemandSpawnAction {
            parcel_id: LandId::free(key),
            asset_id: GROCERY.to_owned(),
        };
        let index = execute(&mut core, &action).expect("the grocery lands");
        let now = core.parcels.land_counters();
        assert_eq!(
            (
                now.joined_lots - land.joined_lots,
                now.lots_refused - land.lots_refused
            ),
            (1, 0),
            "one joined plot's lot, no trial refused"
        );
        let LandKind::Built(id) = core.allocator.buildings[index].parcel_id.kind() else {
            panic!("the grocery stands on a built parcel");
        };
        let built = &core.parcels.built().get(id).unwrap().polygon;
        let o = plot.origin;
        let lot: Vec<_> = plot
            .polygon
            .iter()
            .map(|p| [p[0] + o[0], p[1] + o[1]])
            .collect();
        if now.kept_lots == land.kept_lots {
            assert_eq!(built, &lot, "the built parcel is the lot offered");
        }
        let b = &core.allocator.buildings[index];
        assert_eq!(
            (b.center_x, b.center_y, b.facing_dir),
            (preview.0.x, preview.0.y, preview.1),
            "the placement stands where the preview stood it"
        );
        check(&mut core, "the least land's lot");
        return;
    }
    panic!("no grocery offered on a joined plot's lot");
}
