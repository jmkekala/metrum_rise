// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `price` that other test modules use too.

#[cfg(test)]
use crate::assets::AssetRegistry;
#[cfg(test)]
use crate::assets::asset::PlotNeed;
#[cfg(test)]
use crate::assets::authoring::glb_bounds::glb_bounds;
#[cfg(test)]
use crate::assets::scanner::scan_pack;
#[cfg(test)]
use crate::simulation::parcels::blocks::split_input;
#[cfg(test)]
use crate::simulation::parcels::box_split::box_split_tree;
#[cfg(test)]
use crate::simulation::parcels::check::frontage_flags;
#[cfg(test)]
use crate::simulation::parcels::fixtures::test_blocks;
#[cfg(test)]
use crate::simulation::parcels::joined::{TreeScratch, free_pieces, joined_nodes};
#[cfg(test)]
use crate::simulation::parcels::place::Plot;
#[cfg(test)]
use crate::simulation::parcels::plot::shops::{ShopInputs, plot_shop_on};
#[cfg(test)]
use crate::simulation::parcels::price_list_fixtures::city_blocks;
#[cfg(test)]
use crate::simulation::parcels::rect::{RectScratch, rect_fit};
#[cfg(test)]
use crate::simulation::parcels::types::{Block, ParcelKind, Point, Profile};
#[cfg(test)]
use rayon::prelude::*;
#[cfg(test)]
use std::path::Path;

#[cfg(test)]
/// A shop of the pack as the record reads it.
pub(super) struct PackShop {
    pub(super) id: String,
    pub(super) inputs: ShopInputs,
    pub(super) authored: PlotNeed,
}

#[cfg(test)]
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

#[cfg(test)]
// One size's counts on one list: free parcels holding it alone, valid joined nodes above leaf
// height, those placed, a set of them built at once (the lowest), and plots at once alone or
// joined (the lowest free pieces, leaves included).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Count {
    alone: u64,
    pub(super) joined: u64,
    pub(super) joined_placed: u64,
    joined_at_once: u64,
    at_once: u64,
}

#[cfg(test)]
impl Count {
    #[cfg(test)]
    pub(super) fn add(mut self, o: Count) -> Count {
        self.alone += o.alone;
        self.joined += o.joined;
        self.joined_placed += o.joined_placed;
        self.joined_at_once += o.joined_at_once;
        self.at_once += o.at_once;
        self
    }
}

#[cfg(test)]
// One list's counts: per shop its recipe and its authored need; for the set, parcels holding
// any recipe, any authored need, the profile's rectangle; free parcels, dead ends.
#[derive(Clone, Debug, Default)]
pub(super) struct Price {
    pub(super) parcels: u64,
    dead_ends: u64,
    pub(super) recipe: Vec<Count>,
    pub(super) authored: Vec<Count>,
    any_recipe: u64,
    any_authored: u64,
    pub(super) profile: u64,
}

#[cfg(test)]
impl Price {
    #[cfg(test)]
    pub(super) fn add(mut self, o: Price) -> Price {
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

#[cfg(test)]
// The reused buffers of one block's count: no allocation per parcel once grown.
#[derive(Default)]
struct Buffers {
    pub(super) flags: Vec<bool>,
    pub(super) scratch: RectScratch,
    tree: TreeScratch,
    nodes: Vec<u32>,
    below: Vec<bool>,
}

#[cfg(test)]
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

#[cfg(test)]
// One block (or root) cut by the box split, its origin `origin`.
pub(super) fn price_block(block: &Block, origin: Point, profile: &Profile, shops: &[PackShop]) -> Price {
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

#[cfg(test)]
pub(super) fn print(list: &str, shops: &[PackShop], p: &Price) {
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

#[cfg(test)]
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
