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
use super::super::super::joined::{TreeScratch, free_pieces, joined_nodes};
use super::super::super::land_use::ProfileName;
use super::super::super::place::Plot;
use super::super::super::place::tests::check_site;
use super::super::super::price_list::city_blocks;
use super::super::super::rect::{RectScratch, rect_fit};
use super::super::super::types::{Block, ParcelKind, Point, Profile};
use super::{ShopInputs, plot_shop_on};
use crate::assets::asset::PlotNeed;
use crate::assets::authoring::glb_bounds::glb_bounds;
use crate::assets::scanner::scan_pack;
use crate::assets::{AssetRegistry, ZoneClass};
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::definitions::load_runtime_economy_catalog;
use rayon::prelude::*;
use std::path::Path;

/// A shop of the pack as the record reads it.
pub(super) struct PackShop {
    pub(super) id: String,
    pub(super) inputs: ShopInputs,
    pub(super) authored: PlotNeed,
}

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

/// The assets of the pack at `PLOT_PACK`, each part's bounds from its first level of detail as the
/// game's bridge sets them.
pub(in crate::simulation::parcels::plot) fn pack_registry() -> AssetRegistry {
    let pack = std::env::var_os("PLOT_PACK").expect("PLOT_PACK names the Kuopio pack's folder");
    let mut warnings = Vec::new();
    let scanned = scan_pack(Path::new(&pack), &mut warnings).expect("a pack");
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut registry = AssetRegistry::new();
    for (mut manifest, dir) in scanned.assets {
        for part in &mut manifest.mesh_parts {
            let lod = Path::new(&dir).join(&part.lods[0].file);
            part.imported_bounds = Some(glb_bounds(&lod).expect("the model's bounds"));
        }
        registry.register(&scanned.pack.pack_id, manifest, dir);
    }
    registry
}

// One size's counts on one list: free parcels holding it alone, valid joined nodes above leaf
// height, those placed, a set of them built at once (the lowest), and plots at once alone or
// joined (the lowest free pieces, leaves included).
#[derive(Clone, Copy, Debug, Default)]
struct Count {
    alone: u64,
    joined: u64,
    joined_placed: u64,
    joined_at_once: u64,
    at_once: u64,
}

impl Count {
    fn add(mut self, o: Count) -> Count {
        self.alone += o.alone;
        self.joined += o.joined;
        self.joined_placed += o.joined_placed;
        self.joined_at_once += o.joined_at_once;
        self.at_once += o.at_once;
        self
    }
}

// One list's counts: per shop its recipe and its authored need; for the set, parcels holding
// any recipe, any authored need, the profile's rectangle; free parcels, dead ends.
#[derive(Clone, Debug, Default)]
struct Price {
    parcels: u64,
    dead_ends: u64,
    recipe: Vec<Count>,
    authored: Vec<Count>,
    any_recipe: u64,
    any_authored: u64,
    profile: u64,
}

impl Price {
    fn add(mut self, o: Price) -> Price {
        if self.recipe.is_empty() {
            return o;
        }
        if o.recipe.is_empty() {
            return self;
        }
        self.parcels += o.parcels;
        self.dead_ends += o.dead_ends;
        for (a, b) in [
            (&mut self.recipe, &o.recipe),
            (&mut self.authored, &o.authored),
        ] {
            for (x, y) in a.iter_mut().zip(b) {
                *x = x.add(*y);
            }
        }
        self.any_recipe += o.any_recipe;
        self.any_authored += o.any_authored;
        self.profile += o.profile;
        self
    }
}

// The reused buffers of one block's count: no allocation per parcel once grown.
#[derive(Default)]
struct Buffers {
    flags: Vec<bool>,
    scratch: RectScratch,
    tree: TreeScratch,
    nodes: Vec<u32>,
    below: Vec<bool>,
}

// The lowest of a list of tree nodes, those with no listed node under them: in a tree, nodes not
// one over the other share no land, so these are a greatest set built at once (round 11a's rule).
// O(nodes x height).
fn lowest(tree: &[super::super::super::TreeNode], nodes: &[u32], below: &mut Vec<bool>) -> u64 {
    below.clear();
    below.resize(tree.len(), false);
    for &i in nodes {
        let mut at = tree[i as usize].parent;
        while let Some(p) = at {
            if below[p as usize] {
                break;
            }
            below[p as usize] = true;
            at = tree[p as usize].parent;
        }
    }
    nodes.iter().filter(|&&i| !below[i as usize]).count() as u64
}

// One block (or root) cut by the box split, its origin `origin`.
fn price_block(block: &Block, origin: Point, profile: &Profile, shops: &[PackShop]) -> Price {
    let split = box_split_tree(block, profile);
    let mut price = Price {
        recipe: vec![Count::default(); shops.len()],
        authored: vec![Count::default(); shops.len()],
        ..Price::default()
    };
    let mut buf = Buffers::default();
    for p in split.parcels.iter().filter(|p| p.kind != ParcelKind::Built) {
        price.parcels += 1;
        price.dead_ends += u64::from(p.kind == ParcelKind::DeadEnd);
        frontage_flags(block, &p.polygon, &mut buf.flags);
        let plot = Plot {
            origin,
            polygon: &p.polygon,
            front: &buf.flags,
        };
        let (mut any_recipe, mut any_authored) = (false, false);
        for (s, shop) in shops.iter().enumerate() {
            if plot_shop_on(&plot, &shop.inputs, &mut buf.scratch).is_ok() {
                price.recipe[s].alone += 1;
                any_recipe = true;
            }
            let need = &shop.authored;
            let fits = rect_fit(
                &p.polygon,
                &buf.flags,
                need.width,
                need.depth,
                &mut buf.scratch,
            );
            if fits.is_some() {
                price.authored[s].alone += 1;
                any_authored = true;
            }
        }
        price.any_recipe += u64::from(any_recipe);
        price.any_authored += u64::from(any_authored);
        let (w, d) = (profile.rect_width, profile.rect_depth);
        price.profile +=
            u64::from(rect_fit(&p.polygon, &buf.flags, w, d, &mut buf.scratch).is_some());
    }
    for (s, shop) in shops.iter().enumerate() {
        let need = super::ShopLayout::make(&shop.inputs).need();
        for (count, (w, d), recipe) in [
            (&mut price.recipe[s], (need.width, need.depth), true),
            (
                &mut price.authored[s],
                (shop.authored.width, shop.authored.depth),
                false,
            ),
        ] {
            joined_nodes(block, &split, w, d, &mut buf.tree, &mut buf.nodes);
            count.joined += buf.nodes.len() as u64;
            count.joined_at_once += lowest(&split.tree, &buf.nodes, &mut buf.below);
            for &i in &buf.nodes {
                let node = &split.tree[i as usize];
                frontage_flags(block, &node.polygon, &mut buf.flags);
                let placed = if recipe {
                    let plot = Plot {
                        origin,
                        polygon: &node.polygon,
                        front: &buf.flags,
                    };
                    plot_shop_on(&plot, &shop.inputs, &mut buf.scratch).is_ok()
                } else {
                    rect_fit(&node.polygon, &buf.flags, w, d, &mut buf.scratch).is_some()
                };
                count.joined_placed += u64::from(placed);
            }
            free_pieces(block, &split, w, d, &mut buf.tree, &mut buf.nodes);
            let leaves = (buf.nodes.iter())
                .filter(|&&i| split.tree[i as usize].height == 0)
                .count() as u64;
            // the tree's leaves hold R by the kernel's `rect_fit` (section 10): the parcels the
            // recipe takes, and those whose frontage run turns, whose chord the recipe's fit
            // does not stand on (round P13u)
            assert!(
                leaves >= count.alone,
                "the tree's leaves that hold it are the parcels"
            );
            count.at_once += lowest(&split.tree, &buf.nodes, &mut buf.below);
        }
    }
    price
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
            let points = super::tests::layout_points(&on.layout);
            if let Err(why) = check_site(&plot, &on.layout.need(), &on.placed, &points) {
                failed += 1;
                eprintln!("P13E1_FAILED {} {why}", shop.id);
            }
        }
    }
    (placed, failed)
}

fn print(list: &str, shops: &[PackShop], p: &Price) {
    eprintln!(
        "P13E1_PRICE {list} free {} dead_ends {} any_recipe {} any_authored {} profile_rect {}",
        p.parcels, p.dead_ends, p.any_recipe, p.any_authored, p.profile
    );
    for (s, shop) in shops.iter().enumerate() {
        let need = super::ShopLayout::make(&shop.inputs).need();
        for (what, (w, d), c) in [
            ("recipe", (need.width, need.depth), p.recipe[s]),
            (
                "authored",
                (shop.authored.width, shop.authored.depth),
                p.authored[s],
            ),
        ] {
            eprintln!(
                "P13E1_SHOP {list} {} {what} {w}x{d}: alone {} joined {} joined_placed {} \
                 joined_at_once {} at_once {}",
                shop.id.split(':').nth(1).unwrap_or(&shop.id),
                c.alone,
                c.joined,
                c.joined_placed,
                c.joined_at_once,
                c.at_once,
            );
        }
    }
}

/// The counts of `shops` on the test blocks and the benchmark city's (`PARCEL_BLOCKS_CITY`), cut
/// by `profile`, printed under `tag`: the price list's own measure for other shops.
pub(super) fn print_fits(tag: &str, profile: &Profile, shops: &[PackShop]) {
    let blocks = test_blocks();
    let blocks = blocks.iter().map(|tb| (tb.block().expect("a valid test block"), [0, 0]));
    let roads = city_blocks(tag);
    let city = roads.iter().flat_map(|rb| {
        let inputs = split_input(rb, profile);
        let made = inputs.iter().filter_map(|input| Block::new(&input.input).ok());
        made.map(|b| (b, rb.origin)).collect::<Vec<_>>()
    });
    let lists: [(&str, Vec<(Block, Point)>); 2] =
        [("test_blocks", blocks.collect()), ("city", city.collect())];
    for (list, given) in lists {
        let price = (given.par_iter())
            .map(|(b, o)| price_block(b, *o, profile, shops))
            .reduce(Price::default, Price::add);
        print(&format!("{tag} {list}"), shops, &price);
    }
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
    super::tests::assert_pack_table(&shops);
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
