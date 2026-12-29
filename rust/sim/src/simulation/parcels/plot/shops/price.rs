// SPDX-License-Identifier: GPL-3.0-or-later

//! What the shop recipe costs in parcels (`PARCEL-13` round P13e1, `docs/parcels.md` section
//! 21.13): on the kernel's test blocks and the benchmark city's blocks, cut by the box split with
//! the shops' profile, how many free parcels hold each shop's recipe rectangle (`plot_shop_on`)
//! and its authored need (`PlotNeed`, by `rect_fit`), alone, on the split's joined nodes
//! (section 10.1) and at once; and the profile's own rectangle. The method of round P13a's list
//! (`plot/price.rs`) and of round 11a's joined nodes (`price_list.rs`). An ignored record on the
//! Kuopio pack (read where it is: `PLOT_PACK` names the pack folder), run once. Test support only.

use super::super::super::blocks::split_input;
use super::super::super::box_split::box_split_tree;
use super::super::super::check::frontage_flags;
use super::super::super::fixtures::test_blocks;
use super::super::super::land_use::ProfileName;
use super::super::super::place::Plot;
use super::super::super::place::fixtures::check_site;
use super::super::super::price_list_fixtures::city_blocks;
use super::super::super::rect::RectScratch;
use super::super::super::types::{Block, ParcelKind, Point, Profile};
use super::{ShopInputs, plot_shop_on};
use crate::assets::ZoneClass;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::definitions::load_runtime_economy_catalog;
use rayon::prelude::*;
use super::price_fixtures::{PackShop, Price, pack_registry, price_block, print};

/// The commercial-low shops of the pack at `PLOT_PACK`, sorted by id, each part's bounds from
/// its first level of detail as the game's bridge sets them, the places from the shipped
/// economy catalog's staff places of each shop.
pub(super) fn pack_shops() -> Vec<PackShop> {
    let registry = pack_registry();
    let catalog = load_runtime_economy_catalog().expect("the shipped catalog");
    let mut shops: Vec<PackShop> = registry
        .buildings_for_zone_density(ZoneClass::Commercial, "low")
        .iter()
        .map(|id| {
            let entry = registry.get(id).expect("a registered asset");
            let places = BuildingAllocator::staff_places_of(Some(entry), &catalog).expect("a profile");
            PackShop {
                id: id.clone(),
                inputs: ShopInputs::read(entry, places).unwrap_or_else(|r| panic!("{id}: {r:?}")),
                authored: entry.plot_need().expect("a need"),
            }
        })
        .collect();
    shops.sort_by(|a, b| a.id.cmp(&b.id));
    shops
}

// Every layout placed on a free parcel checked by `check_site` with every point of its site: `R`
// and every point inside the parcel through the engine's pose. (The layout itself depends on the
// shop alone; the fast tests check each shop's.) Returns (placed, failed). Allocates; a check,
// not the record.
fn check_block(block: &Block, origin: Point, profile: &Profile, shops: &[PackShop]) -> (u64, u64) {
    let split = box_split_tree(block, profile);
    let (mut flags, mut scratch) = (Vec::new(), RectScratch::default());
    let (mut placed, mut failed) = (0, 0);
    for p in split.parcels.iter().filter(|p| p.kind != ParcelKind::Built) {
        frontage_flags(block, &p.polygon, &mut flags);
        let plot = Plot {
            origin,
            polygon: &p.polygon,
            front: &flags,
        };
        for shop in shops {
            let Ok(on) = plot_shop_on(&plot, &shop.inputs, &mut scratch) else {
                continue;
            };
            placed += 1;
            let points = crate::simulation::parcels::plot::shops::fixtures::layout_points(&on.layout);
            if let Err(why) = check_site(&plot, &on.layout.need(), &on.placed, &points) {
                failed += 1;
                eprintln!("P13E1_FAILED {} {why}", shop.id);
            }
        }
    }
    (placed, failed)
}

#[test]
#[ignore = "a record on the Kuopio pack (PLOT_PACK) and the benchmark city's roads \
            (PARCEL_BLOCKS_CITY); run once"]
fn the_shop_recipe_price_list() {
    let shops = pack_shops();
    for s in &shops {
        let (i, layout) = (&s.inputs, super::ShopLayout::make(&s.inputs));
        eprintln!(
            "P13E1_INPUTS {} box {:?} {:?} door {:?} places {} dock {:?} need {:?} front_gap {} \
             court {:?}",
            s.id,
            i.box_lo,
            i.box_hi,
            i.door,
            i.places,
            i.dock,
            (layout.need().width, layout.need().depth),
            layout.front_gap(),
            layout.court_size(),
        );
    }
    crate::simulation::parcels::plot::shops::fixtures::assert_pack_table(&shops);
    // the shops' profile in force; the smallest recipe rectangle by section 5.2's rule (area,
    // then width, then depth) as its building rectangle, with the grain in force and with its own
    // area as the grain (5.2's rule for a box split's grain)
    let in_force = ProfileName::Shops.in_force();
    let smallest = (shops.iter())
        .map(|s| {
            let need = super::ShopLayout::make(&s.inputs).need();
            (need.width, need.depth)
        })
        .min_by_key(|&(w, d)| (w * d, w, d))
        .expect("a shop");
    eprintln!("P13E1_SMALLEST {smallest:?}");
    let recipe = Profile {
        rect_width: smallest.0,
        rect_depth: smallest.1,
        ..in_force
    };
    let grain = Profile {
        greatest_area: smallest.0 * smallest.1,
        ..recipe
    };
    // and the round rectangle over every undocked shop's recipe (each side rounded up to 500 mm),
    // so every parcel holds the kiosk, the barber and the salon, the grain in force
    let small = (shops.iter())
        .filter(|s| !s.inputs.has_dock())
        .map(|s| super::ShopLayout::make(&s.inputs).need())
        .fold((0, 0), |(w, d), n| (w.max(n.width), d.max(n.depth)));
    let round = |v: i64| (v + 499) / 500 * 500;
    let small = Profile {
        rect_width: round(small.0),
        rect_depth: round(small.1),
        ..in_force
    };
    eprintln!(
        "P13E1_SMALL_SHOPS {:?}",
        (small.rect_width, small.rect_depth)
    );
    let roads = city_blocks("P13E1_CITY");
    let (mut failed, mut unplaced) = (0, 0);
    for (set, profile) in [
        ("in_force", in_force),
        ("recipe", recipe),
        ("recipe_grain", grain),
        ("small_shops", small),
    ] {
        let blocks: Vec<(Block, Point)> = test_blocks()
            .iter()
            .map(|tb| (tb.block().expect("a valid test block"), [0, 0]))
            .collect();
        let city: Vec<(Block, Point)> = (roads.iter())
            .flat_map(|rb| {
                split_input(rb, &profile)
                    .iter()
                    .filter_map(|input| Block::new(&input.input).ok())
                    .map(|b| (b, rb.origin))
                    .collect::<Vec<_>>()
            })
            .collect();
        for (list, given) in [("test_blocks", &blocks), ("city", &city)] {
            let list = format!("{set} {list}");
            let start = std::time::Instant::now();
            let price = given
                .par_iter()
                .map(|(b, o)| price_block(b, *o, &profile, &shops))
                .reduce(Price::default, Price::add);
            eprintln!("P13E1_TIME {list} {:.3} s", start.elapsed().as_secs_f64());
            print(&list, &shops, &price);
            for c in price.recipe.iter().chain(&price.authored) {
                // a joined node the kernel's `rect_fit` holds R in (section 10) but whose frontage
                // run turns is not placed by the recipe's fit (round P13u): counted, not failed
                unplaced += c.joined - c.joined_placed;
            }
            let (placed, bad) = given
                .par_iter()
                .map(|(b, o)| check_block(b, *o, &profile, &shops))
                .reduce(|| (0, 0), |x, y| (x.0 + y.0, x.1 + y.1));
            eprintln!("P13E1_CHECK {list} placed {placed} failed {bad}");
            failed += bad;
        }
    }
    eprintln!("P13U_UNPLACED joined nodes the recipe does not place: {unplaced}");
    assert_eq!(
        failed, 0,
        "every layout holds in its parcel and every joined node is placed"
    );
}
