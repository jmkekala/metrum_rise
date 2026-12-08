// SPDX-License-Identifier: GPL-3.0-or-later

//! What the house recipe costs in parcels (`PARCEL-13` round P13a, `docs/parcels.md` section
//! 21.10): on the kernel's test blocks and the benchmark city's blocks, cut with the houses'
//! profile in force, how many free parcels hold each house's recipe rectangle (`plot_on`), its
//! authored need (`PlotNeed`) and the profile's rectangle in force, alone and as a set; the
//! land in parcels and the street parcels no house takes; and the strips' joined plots for each
//! recipe rectangle. Ignored records on the Kuopio pack (read where it is: `PLOT_PACK` names the
//! pack folder, whose models give the boxes), run once in release. Test support only.

use super::super::blocks::split_input;
use super::super::check::frontage_flags;
use super::super::fixtures::test_blocks;
use super::super::geom::twice_area;
use super::super::hash::point_key;
use super::super::joined::strip_sites;
use super::super::land_use::ProfileName;
use super::super::place::Plot;
use super::super::place::tests::check_site;
use super::super::price_list::city_blocks;
use super::super::rect::{RectScratch, rect_fit};
use super::super::split_block;
use super::super::types::{Block, Parcel, ParcelKind, Point, Profile};
use super::{HouseInputs, plot_on};
use crate::assets::AssetRegistry;
use crate::assets::asset::PlotNeed;
use crate::assets::authoring::glb_bounds::glb_bounds;
use crate::assets::scanner::scan_pack;
use rayon::prelude::*;
use std::path::Path;

/// A house of the pack as the record reads it.
pub(super) struct PackHouse {
    pub(super) id: String,
    pub(super) inputs: HouseInputs,
    pub(super) authored: PlotNeed,
}

/// The residential-low houses of the pack at `PLOT_PACK`, sorted by id, with each part's imported
/// bounds read from its first level of detail, as the game's bridge sets them before the
/// registry derives the walls.
pub(super) fn pack_houses() -> Vec<PackHouse> {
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
    let mut houses: Vec<PackHouse> = registry
        .buildings_for_zone_density(crate::assets::ZoneClass::Residential, "low")
        .iter()
        .map(|id| {
            let entry = registry.get(id).expect("a registered asset");
            PackHouse {
                id: id.clone(),
                inputs: HouseInputs::read(entry).unwrap_or_else(|r| panic!("{id}: {r:?}")),
                authored: entry.plot_need().expect("a need"),
            }
        })
        .collect();
    houses.sort_by(|a, b| a.id.cmp(&b.id));
    houses
}

// One list's counts. Per house: parcels holding its recipe rectangle alone and its authored
// need alone, dead-end parcels holding the recipe at the cap, the strips' valid joined plots
// for the recipe and a set of them built at once, and the plots at once (alone, plus the chosen
// groups that hold no parcel taken alone). For the set: parcels that hold any recipe, any
// authored need, the profile's rectangle. For the land: blocks, blocks without a free parcel,
// street parcels that hold no recipe, and twice the area of the blocks and of their free
// parcels.
#[derive(Clone, Debug, Default)]
struct Price {
    parcels: u64,
    dead_ends: u64,
    blocks: u64,
    blocks_without: u64,
    street_without: u64,
    block_area2: i128,
    parcel_area2: i128,
    recipe: Vec<u64>,
    authored: Vec<u64>,
    dead_recipe: Vec<u64>,
    joined: Vec<u64>,
    joined_at_once: Vec<u64>,
    at_once: Vec<u64>,
    any_recipe: u64,
    any_authored: u64,
    profile: u64,
}

impl Price {
    fn new(houses: usize) -> Price {
        let v = vec![0; houses];
        Price {
            recipe: v.clone(),
            authored: v.clone(),
            dead_recipe: v.clone(),
            joined: v.clone(),
            joined_at_once: v.clone(),
            at_once: v,
            ..Price::default()
        }
    }

    fn add(mut self, o: Price) -> Price {
        if self.recipe.is_empty() {
            return o;
        }
        self.parcels += o.parcels;
        self.dead_ends += o.dead_ends;
        self.blocks += o.blocks;
        self.blocks_without += o.blocks_without;
        self.street_without += o.street_without;
        self.block_area2 += o.block_area2;
        self.parcel_area2 += o.parcel_area2;
        for (a, b) in [
            (&mut self.recipe, &o.recipe),
            (&mut self.authored, &o.authored),
            (&mut self.dead_recipe, &o.dead_recipe),
            (&mut self.joined, &o.joined),
            (&mut self.joined_at_once, &o.joined_at_once),
            (&mut self.at_once, &o.at_once),
        ] {
            for (x, y) in a.iter_mut().zip(b) {
                *x += y;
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
    taken: Vec<bool>,
    streets: super::super::types::BlockInput,
}

// One block cut by the houses' strips, the block's origin `origin`.
fn price_block(block: &Block, origin: Point, profile: &Profile, houses: &[PackHouse]) -> Price {
    let parcels = split_block(block, profile);
    let mut price = Price::new(houses.len());
    let mut buf = Buffers {
        streets: super::tests::streets_of(block),
        ..Buffers::default()
    };
    // per house, which parcels took the recipe alone: one flag a parcel, house by house
    buf.taken.resize(parcels.len() * houses.len(), false);
    price.blocks = 1;
    price.block_area2 = twice_area(block.outline());
    for (i, p) in parcels.iter().enumerate() {
        if p.kind == ParcelKind::Built {
            continue;
        }
        price.parcels += 1;
        price.parcel_area2 += twice_area(&p.polygon);
        let dead = p.kind == ParcelKind::DeadEnd;
        price.dead_ends += u64::from(dead);
        frontage_flags(block, &p.polygon, &mut buf.flags);
        let plot = Plot {
            origin,
            polygon: &p.polygon,
            front: &buf.flags,
        };
        let key = point_key(p.polygon[0]);
        let (mut any_recipe, mut any_authored) = (false, false);
        for (h, house) in houses.iter().enumerate() {
            // whether a parcel holds the house is the least rectangle's answer alone: the
            // street's line and the depth's room only place it (round P13s)
            if plot_on(&plot, &buf.streets, key, 0, &house.inputs, &mut buf.scratch).is_ok() {
                price.recipe[h] += 1;
                price.dead_recipe[h] += u64::from(dead);
                buf.taken[h * parcels.len() + i] = true;
                any_recipe = true;
            }
            let need = &house.authored;
            if rect_fit(
                &p.polygon,
                &buf.flags,
                need.width,
                need.depth,
                &mut buf.scratch,
            )
            .is_some()
            {
                price.authored[h] += 1;
                any_authored = true;
            }
        }
        price.any_recipe += u64::from(any_recipe);
        price.street_without += u64::from(!any_recipe && !dead);
        price.any_authored += u64::from(any_authored);
        let (w, d) = (profile.rect_width, profile.rect_depth);
        price.profile +=
            u64::from(rect_fit(&p.polygon, &buf.flags, w, d, &mut buf.scratch).is_some());
    }
    price.blocks_without = u64::from(price.parcels == 0);
    for (h, house) in houses.iter().enumerate() {
        let (w, d) = house.inputs.recipe_size();
        let sites = strip_sites(block, profile, &parcels, w, d);
        price.joined[h] += sites.groups.len() as u64;
        price.joined_at_once[h] += sites.chosen.len() as u64;
        let taken = &buf.taken[h * parcels.len()..(h + 1) * parcels.len()];
        let free = (sites.chosen.iter())
            .filter(|&&c| (sites.groups[c as usize].members().iter()).all(|&m| !taken[m as usize]))
            .count();
        price.at_once[h] += price.recipe[h] + free as u64;
    }
    price
}

// Every layout placed on a free parcel checked (`check_site`): `R` inside the parcel, every
// surface corner, anchor and way point of `to_site`'s inside the parcel through the engine's
// pose. Returns (placed, failed). Allocates; a check, not the record.
fn check_block(
    block: &Block,
    origin: Point,
    profile: &Profile,
    houses: &[PackHouse],
) -> (u64, u64) {
    let parcels: Vec<Parcel> = split_block(block, profile);
    let (mut flags, mut scratch) = (Vec::new(), RectScratch::default());
    let streets = super::tests::streets_of(block);
    let (mut placed, mut failed) = (0, 0);
    for p in parcels.iter().filter(|p| p.kind != ParcelKind::Built) {
        frontage_flags(block, &p.polygon, &mut flags);
        let plot = Plot {
            origin,
            polygon: &p.polygon,
            front: &flags,
        };
        for house in houses {
            let Ok(on) = plot_on(
                &plot,
                &streets,
                point_key(p.polygon[0]),
                0,
                &house.inputs,
                &mut scratch,
            ) else {
                continue;
            };
            placed += 1;
            let points = super::tests::layout_points(&on.layout);
            if let Err(why) = check_site(&plot, &on.layout.need(), &on.placed, &points) {
                failed += 1;
                eprintln!("P13A_FAILED {} {why}", house.id);
            }
        }
    }
    (placed, failed)
}

fn print(list: &str, houses: &[PackHouse], p: &Price) {
    eprintln!(
        "P13A_PRICE {list} free {} dead_ends {} any_recipe {} any_authored {} profile_rect {}",
        p.parcels, p.dead_ends, p.any_recipe, p.any_authored, p.profile
    );
    eprintln!(
        "P13A_LAND {list} blocks {} without_parcel {} street_parcels_without_house {} \
         land_in_parcels {:.4}",
        p.blocks,
        p.blocks_without,
        p.street_without,
        p.parcel_area2 as f64 / p.block_area2 as f64
    );
    for (h, house) in houses.iter().enumerate() {
        let (w, d) = house.inputs.recipe_size();
        eprintln!(
            "P13A_HOUSE {list} {} recipe {w}x{d} authored {}x{}: recipe {} authored {} \
             dead_recipe {} joined {} joined_at_once {} at_once {}",
            house.id.split(':').nth(1).unwrap_or(&house.id),
            house.authored.width,
            house.authored.depth,
            p.recipe[h],
            p.authored[h],
            p.dead_recipe[h],
            p.joined[h],
            p.joined_at_once[h],
            p.at_once[h],
        );
    }
}

#[test]
#[ignore = "a record on the Kuopio pack (PLOT_PACK) and the benchmark city's roads \
            (PARCEL_BLOCKS_CITY); run once in release"]
fn the_house_recipe_price_list() {
    let houses = pack_houses();
    for h in &houses {
        let i = &h.inputs;
        eprintln!(
            "P13A_INPUTS {} box {:?} {:?} door {:?} {:?} places {} recipe {:?}",
            h.id,
            i.box_lo,
            i.box_hi,
            i.door,
            i.face,
            i.places,
            i.recipe_size()
        );
    }
    super::tests::assert_pack_table(&houses);
    // the houses' profile in force (`Profile::HOUSES`), and the same with the smallest recipe
    // rectangle
    // as its building rectangle (by area, then width, then depth: section 5.2's rule), the strips'
    // widths kept, as section 5.2's record tried the authored needs
    let in_force = ProfileName::Houses.in_force();
    let smallest = (houses.iter())
        .map(|h| h.inputs.recipe_size())
        .min_by_key(|&(w, d)| (w * d, w, d))
        .expect("a house");
    let recipe = Profile {
        rect_width: smallest.0,
        rect_depth: smallest.1,
        ..in_force
    };
    eprintln!("P13A_SMALLEST {smallest:?}");
    let roads = city_blocks("P13A_CITY");
    let mut failed = 0;
    for (set, profile) in [("in_force", in_force), ("recipe", recipe)] {
        let blocks: Vec<(Block, Point)> = test_blocks()
            .iter()
            .map(|tb| {
                let block = tb.raw.to_block_with_guessed_dead_ends(tb.key, &profile);
                (block.expect("a valid test block"), [0, 0])
            })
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
                .map(|(b, o)| price_block(b, *o, &profile, &houses))
                .reduce(|| Price::new(0), Price::add);
            eprintln!("P13A_TIME {list} {:.3} s", start.elapsed().as_secs_f64());
            print(&list, &houses, &price);
            let (placed, bad) = given
                .par_iter()
                .map(|(b, o)| check_block(b, *o, &profile, &houses))
                .reduce(|| (0, 0), |x, y| (x.0 + y.0, x.1 + y.1));
            eprintln!("P13A_CHECK {list} placed {placed} failed {bad}");
            failed += bad;
        }
    }
    assert_eq!(failed, 0, "every layout holds in its parcel");
}
