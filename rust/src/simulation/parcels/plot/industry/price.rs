// SPDX-License-Identifier: GPL-3.0-or-later

//! What the industry recipe costs in parcels (`PARCEL-13` round P13g1, `docs/parcels.md` section
//! 21.14): on the kernel's test blocks and the benchmark city's blocks, cut by the box split with
//! industry's profile, how many free parcels hold each factory's recipe rectangle
//! (`plot_industry_on`) and its authored need (`PlotNeed`, by `rect_fit`), alone, on the split's
//! joined nodes (section 10.1) and at once; and the profile's own rectangle. The method of rounds
//! P13a and P13e1 (`plot/price.rs`, `plot/shops/price.rs`). An ignored record on the Kuopio pack
//! (read where it is: `PLOT_PACK` names the pack folder), run once. Test support only.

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
use super::{IndustryInputs, IndustryLayout, plot_industry_on};
use crate::assets::asset::PlotNeed;
use crate::assets::asset::validation::ZONE_CELL_M;
use crate::assets::authoring::glb_bounds::glb_bounds;
use crate::assets::scanner::scan_pack;
use crate::assets::{AssetRegistry, ZoneClass};
use crate::simulation::buildings::allocator::required_flat_support_footprint_local;
use crate::simulation::economy::definitions::load_runtime_economy_catalog;
use rayon::prelude::*;
use std::path::Path;

/// A factory of the pack as the record reads it.
pub(super) struct PackFactory {
    pub(super) id: String,
    pub(super) inputs: IndustryInputs,
    pub(super) authored: PlotNeed,
    // the authored pad's extent along and across the frontage, metres
    pub(super) authored_pad: [f32; 2],
}

/// The industrial-low factories of the pack at `PLOT_PACK`, sorted by id, each part's bounds
/// from its first level of detail as the game's bridge sets them, the places from the shipped
/// economy catalog's `worker_capacity` of each factory's profile.
pub(super) fn pack_factories() -> Vec<PackFactory> {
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
    let catalog = load_runtime_economy_catalog().expect("the shipped catalog");
    let mut factories: Vec<PackFactory> = registry
        .buildings_for_zone_density(ZoneClass::Industrial, "low")
        .iter()
        .map(|id| {
            let entry = registry.get(id).expect("a registered asset");
            let profile = registry.economy_profile(id).expect("a profile");
            let workers = catalog
                .profile_for_id(profile)
                .expect("a profile")
                .worker_capacity;
            let building = entry.manifest.building.as_ref().expect("a building");
            let (hw, hd) = (
                f32::from(building.lot_width_cells) * ZONE_CELL_M * 0.5,
                f32::from(building.lot_depth_cells) * ZONE_CELL_M * 0.5,
            );
            let pad = required_flat_support_footprint_local(&entry.manifest, hw, hd);
            let extent = |c: usize| {
                let (lo, hi) = pad.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| {
                    let v = if c == 0 { p.x } else { p.y };
                    (lo.min(v), hi.max(v))
                });
                hi - lo
            };
            PackFactory {
                id: id.clone(),
                inputs: IndustryInputs::read(entry, workers)
                    .unwrap_or_else(|r| panic!("{id}: {r:?}")),
                authored: entry.plot_need().expect("a need"),
                authored_pad: [extent(0), extent(1)],
            }
        })
        .collect();
    factories.sort_by(|a, b| a.id.cmp(&b.id));
    factories
}

/// The generated pad's extent `[along, back]`, millimetres: the hull of the building box and
/// every surface on the pad (not the setback ramps), as 18.3's rule makes the pad (the entrance
/// landing lies within the front path). Test support.
pub(super) fn generated_pad(layout: &IndustryLayout) -> [i64; 2] {
    let mut rects = Vec::new();
    layout.surfaces(&mut rects);
    let mut hull = layout.building();
    for s in rects.iter().filter(|s| !s.setback) {
        hull = [
            hull[0].min(s.rect[0]),
            hull[1].min(s.rect[1]),
            hull[2].max(s.rect[2]),
            hull[3].max(s.rect[3]),
        ];
    }
    [hull[2] - hull[0], hull[3] - hull[1]]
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

// One list's counts: per factory its recipe and its authored need; for the set, parcels holding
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

// The lowest of a list of tree nodes, those with no listed node under them: a greatest set built
// at once (round 11a's rule). O(nodes x height).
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
fn price_block(
    block: &Block,
    origin: Point,
    profile: &Profile,
    factories: &[PackFactory],
) -> Price {
    let split = box_split_tree(block, profile);
    let mut price = Price {
        recipe: vec![Count::default(); factories.len()],
        authored: vec![Count::default(); factories.len()],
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
        for (s, factory) in factories.iter().enumerate() {
            if plot_industry_on(&plot, &factory.inputs, &mut buf.scratch).is_ok() {
                price.recipe[s].alone += 1;
                any_recipe = true;
            }
            let need = &factory.authored;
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
    for (s, factory) in factories.iter().enumerate() {
        let need = IndustryLayout::make(&factory.inputs).need();
        for (count, (w, d), recipe) in [
            (&mut price.recipe[s], (need.width, need.depth), true),
            (
                &mut price.authored[s],
                (factory.authored.width, factory.authored.depth),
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
                    plot_industry_on(&plot, &factory.inputs, &mut buf.scratch).is_ok()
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

// Every layout placed on a free parcel or a joined node checked by `check_site` with every point
// of its site: `R` and every point inside the plot through the engine's pose. Returns (placed,
// failed). Allocates; a check, not the record.
fn check_block(
    block: &Block,
    origin: Point,
    profile: &Profile,
    factories: &[PackFactory],
) -> (u64, u64) {
    let split = box_split_tree(block, profile);
    let (mut flags, mut scratch) = (Vec::new(), RectScratch::default());
    let (mut placed, mut failed) = (0, 0);
    let polygons = (split.parcels.iter())
        .filter(|p| p.kind != ParcelKind::Built)
        .map(|p| &p.polygon)
        .chain(split.tree.iter().map(|n| &n.polygon));
    for polygon in polygons {
        frontage_flags(block, polygon, &mut flags);
        let plot = Plot {
            origin,
            polygon,
            front: &flags,
        };
        for factory in factories {
            let Ok(on) = plot_industry_on(&plot, &factory.inputs, &mut scratch) else {
                continue;
            };
            placed += 1;
            let points = super::tests::layout_points(&on.layout);
            if let Err(why) = check_site(&plot, &on.layout.need(), &on.placed, &points) {
                failed += 1;
                eprintln!("P13G1_FAILED {} {why}", factory.id);
            }
        }
    }
    (placed, failed)
}

fn print(list: &str, factories: &[PackFactory], p: &Price) {
    eprintln!(
        "P13G1_PRICE {list} free {} dead_ends {} any_recipe {} any_authored {} profile_rect {}",
        p.parcels, p.dead_ends, p.any_recipe, p.any_authored, p.profile
    );
    for (s, factory) in factories.iter().enumerate() {
        let need = IndustryLayout::make(&factory.inputs).need();
        for (what, (w, d), c) in [
            ("recipe", (need.width, need.depth), p.recipe[s]),
            (
                "authored",
                (factory.authored.width, factory.authored.depth),
                p.authored[s],
            ),
        ] {
            eprintln!(
                "P13G1_FACTORY {list} {} {what} {w}x{d}: alone {} joined {} joined_placed {} \
                 joined_at_once {} at_once {}",
                factory.id.split(':').nth(1).unwrap_or(&factory.id),
                c.alone,
                c.joined,
                c.joined_placed,
                c.joined_at_once,
                c.at_once,
            );
        }
    }
}

#[test]
#[ignore = "a record on the Kuopio pack (PLOT_PACK) and the benchmark city's roads \
            (PARCEL_BLOCKS_CITY); run once"]
fn the_industry_recipe_price_list() {
    let factories = pack_factories();
    for f in &factories {
        let (i, layout) = (&f.inputs, IndustryLayout::make(&f.inputs));
        let docks: Vec<_> = layout.docks().collect();
        eprintln!(
            "P13G1_INPUTS {} box {:?} {:?} door {:?} places {} front_dock {:?} sides {:?} need \
             {:?} front_gap {} court {:?} {:?} docks {docks:?} pad {:?} authored {:?} pad {:?}",
            f.id,
            i.main.box_lo,
            i.main.box_hi,
            i.main.door,
            i.places(),
            i.main.dock,
            i.sides,
            (layout.need().width, layout.need().depth),
            layout.front_gap(),
            layout.court_size(),
            layout.court(),
            generated_pad(&layout),
            (f.authored.width, f.authored.depth),
            f.authored_pad,
        );
    }
    super::tests::assert_pack_table(&factories);
    // industry's profile in force; the smallest recipe rectangle by section 5.2's rule (area,
    // then width, then depth) as its building rectangle, with the grain in force and with its own
    // area as the grain (5.2's rule for a box split's grain); and the largest recipe, rounded up
    // to 500 mm on each side, so every parcel holds both factories
    let in_force = ProfileName::Industry.in_force();
    let needs: Vec<(i64, i64)> = (factories.iter())
        .map(|f| {
            let need = IndustryLayout::make(&f.inputs).need();
            (need.width, need.depth)
        })
        .collect();
    let smallest = *needs
        .iter()
        .min_by_key(|&&(w, d)| (w * d, w, d))
        .expect("a factory");
    let round = |v: i64| (v + 499) / 500 * 500;
    let largest = needs
        .iter()
        .fold((0, 0), |(w, d), n| (w.max(n.0), d.max(n.1)));
    let largest = (round(largest.0), round(largest.1));
    eprintln!("P13G1_SMALLEST {smallest:?} LARGEST {largest:?}");
    let recipe = Profile {
        rect_width: smallest.0,
        rect_depth: smallest.1,
        ..in_force
    };
    let grain = Profile {
        greatest_area: smallest.0 * smallest.1,
        ..recipe
    };
    let both = Profile {
        rect_width: largest.0,
        rect_depth: largest.1,
        ..in_force
    };
    let both_grain = Profile {
        greatest_area: largest.0 * largest.1,
        ..both
    };
    let roads = city_blocks("P13G1_CITY");
    let (mut failed, mut unplaced) = (0, 0);
    for (set, profile) in [
        ("in_force", in_force),
        ("recipe", recipe),
        ("recipe_grain", grain),
        ("both", both),
        ("both_grain", both_grain),
    ] {
        let blocks: Vec<(Block, Point)> = test_blocks()
            .iter()
            .map(|tb| (tb.block().expect("a valid test block"), [0, 0]))
            .collect();
        let city: Vec<(Block, Point)> = (roads.iter())
            .flat_map(|rb| {
                split_input(rb, profile.method)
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
                .map(|(b, o)| price_block(b, *o, &profile, &factories))
                .reduce(Price::default, Price::add);
            eprintln!("P13G1_TIME {list} {:.3} s", start.elapsed().as_secs_f64());
            print(&list, &factories, &price);
            for c in price.recipe.iter().chain(&price.authored) {
                // a joined node the kernel's `rect_fit` holds R in (section 10) but whose frontage
                // run turns is not placed by the recipe's fit (round P13u): counted, not failed
                unplaced += c.joined - c.joined_placed;
            }
            let (placed, bad) = given
                .par_iter()
                .map(|(b, o)| check_block(b, *o, &profile, &factories))
                .reduce(|| (0, 0), |x, y| (x.0 + y.0, x.1 + y.1));
            eprintln!("P13G1_CHECK {list} placed {placed} failed {bad}");
            failed += bad;
        }
    }
    eprintln!("P13U_UNPLACED joined nodes the recipe does not place: {unplaced}");
    assert_eq!(
        failed, 0,
        "every layout holds in its plot and every joined node is placed"
    );
}
