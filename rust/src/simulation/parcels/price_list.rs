// SPDX-License-Identifier: GPL-3.0-or-later

//! What the shipped assets' plot needs buy (`PARCEL-07` part 1, `docs/parcels.md` section 5):
//! how many free parcels of the test blocks and of the benchmark city's blocks take at least one
//! asset of each land use, per profile, with the assets' cell lots as their needs. A record, run
//! once in release on a copy of the shipped pack; test support only.
//!
//! Each block is cut by `split_block` with the profile, once with the values in force and once
//! with the values computed from the assets ([`profiles_from_assets`]). A free parcel takes an
//! asset when the asset's need fits it by the kernel's building-rectangle test: `rect_fit` at the
//! parcel's frontage found by geometry, or `rect_any` at a dead end, as the kernel's checker tests
//! a parcel ([`check_parcels`](super::check::check_parcels)). The row houses' lots are also tried
//! as joined plots of the houses' cut ([`strip_sites`]).

use super::blocks::bench::{CityRoads, lay_out};
use super::blocks::{blocks_from_roads, split_input};
use super::check::frontage_flags;
use super::fixtures::test_blocks;
use super::joined::strip_sites;
use super::land_use::{LandUse, ProfileName, profiles_from_assets};
use super::rect::{RectScratch, rect_any, rect_fit};
use super::split_block;
use super::types::{Block, Parcel, ParcelKind, Profile, SplitMethod};
use crate::assets::AssetRegistry;
use crate::assets::scanner::{scan_pack, scan_pack_dir};
use crate::simulation::network::roadbed::RoadbedSystem;
use rayon::prelude::*;
use std::path::Path;

// The needs `(width, depth)` of each land use's assets, distinct and sorted.
type Needs = Vec<(LandUse, Vec<(i64, i64)>)>;

fn registry_of(path: &Path) -> AssetRegistry {
    let mut warnings = Vec::new();
    let packs = if path.join("pack.toml").is_file() {
        scan_pack(path, &mut warnings).into_iter().collect()
    } else {
        scan_pack_dir(path).packs
    };
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut registry = AssetRegistry::new();
    for pack in packs {
        for (manifest, dir) in pack.assets {
            registry.register(&pack.pack.pack_id, manifest, dir);
        }
    }
    registry
}

fn needs_of(registry: &AssetRegistry) -> Needs {
    LandUse::ALL
        .into_iter()
        .map(|use_| {
            let mut sizes: Vec<(i64, i64)> = registry
                .buildings_for_zone_density(use_.zone(), use_.density().as_str())
                .iter()
                .filter_map(|id| registry.get(id)?.plot_need())
                .map(|need| (need.width, need.depth))
                .collect();
            sizes.sort_unstable();
            sizes.dedup();
            (use_, sizes)
        })
        .collect()
}

// A land use's place in `LandUse::ALL`, and in `Needs` and `Tally::takes`: its id less one.
fn slot(u: LandUse) -> usize {
    usize::from(u.id() - 1)
}

// One profile's counts on a list of blocks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Tally {
    blocks: u64,
    parcels: u64,
    // per land use of the profile, in `LandUse::ALL` order: parcels that take one of its assets
    takes: [u64; 9],
    // parcels that take an asset of any land use of the profile
    any: u64,
    // the row houses' lots on the houses' cut: valid groups, a disjoint set of them, and single
    // parcels that hold the lot alone
    groups: u64,
    chosen: u64,
    single: u64,
}

impl Tally {
    fn add(mut self, other: Tally) -> Tally {
        self.blocks += other.blocks;
        self.parcels += other.parcels;
        for (a, b) in self.takes.iter_mut().zip(other.takes) {
            *a += b;
        }
        self.any += other.any;
        self.groups += other.groups;
        self.chosen += other.chosen;
        self.single += other.single;
        self
    }
}

// Whether a `w` x `d` rectangle fits the free parcel `p` of `block`, by the checker's test.
fn fits(p: &Parcel, flags: &[bool], (w, d): (i64, i64), scratch: &mut RectScratch) -> bool {
    if p.kind == ParcelKind::DeadEnd {
        rect_any(&p.polygon, w, d, scratch).is_some()
    } else {
        rect_fit(&p.polygon, flags, w, d, scratch).is_some()
    }
}

fn tally(block: &Block, name: ProfileName, profile: &Profile, needs: &Needs) -> Tally {
    let parcels = split_block(block, profile);
    let mut t = Tally {
        blocks: 1,
        ..Tally::default()
    };
    let (mut flags, mut scratch) = (Vec::new(), RectScratch::default());
    for p in parcels.iter().filter(|p| p.kind != ParcelKind::Built) {
        t.parcels += 1;
        if p.kind != ParcelKind::DeadEnd {
            frontage_flags(block, &p.polygon, &mut flags);
        }
        let mut any = false;
        for (use_, sizes) in needs.iter().filter(|(u, _)| u.profile() == name) {
            if sizes.iter().any(|&size| fits(p, &flags, size, &mut scratch)) {
                t.takes[slot(*use_)] += 1;
                any = true;
            }
        }
        t.any += u64::from(any);
    }
    if profile.method == SplitMethod::Strips {
        let rows = &needs[slot(LandUse::ResidentialMedium)].1;
        for &(w, d) in rows {
            let sites = strip_sites(block, profile, &parcels, w, d);
            t.groups += sites.groups.len() as u64;
            t.chosen += sites.chosen.len() as u64;
            t.single += sites.single.len() as u64;
        }
    }
    t
}

fn print(list: &str, set: &str, name: ProfileName, profile: &Profile, t: &Tally) {
    let takes: Vec<String> = name
        .land_uses()
        .map(|u| format!("{:?}={}", u, t.takes[slot(u)]))
        .collect();
    eprintln!(
        "PARCEL07_PRICE {list} {set} {} W {} D {} Amax {} m2: blocks {} free parcels {} any {} [{}] row-house lots: single {} groups {} chosen {}",
        name.name(),
        profile.rect_width,
        profile.rect_depth,
        profile.greatest_area / 1_000_000,
        t.blocks,
        t.parcels,
        t.any,
        takes.join(" "),
        t.single,
        t.groups,
        t.chosen,
    );
}

// The two sets of values: in force, and computed from the assets.
fn profile_sets(registry: &AssetRegistry) -> Vec<(&'static str, ProfileName, Profile)> {
    let computed = profiles_from_assets(registry);
    let mut sets = Vec::new();
    for p in computed.iter().filter(|p| p.smallest.is_some()) {
        sets.push(("in_force", p.name, p.name.in_force()));
        sets.push(("from_assets", p.name, p.profile));
    }
    sets
}

#[test]
#[ignore = "a record on a copy of the shipped pack (PARCEL07_PACK) and the benchmark city's roads \
            (PARCEL_BLOCKS_CITY); run once in release"]
fn the_shipped_assets_price_list() {
    let pack = std::env::var_os("PARCEL07_PACK").expect("PARCEL07_PACK names a pack copy");
    let registry = registry_of(Path::new(&pack));
    let needs = needs_of(&registry);
    for (use_, sizes) in &needs {
        eprintln!("PARCEL07_NEEDS {use_:?} {sizes:?}");
    }
    let sets = profile_sets(&registry);

    // the 299 test blocks: the strips on the blocks with the prototype's guessed dead ends, as
    // their recorded results were cut
    for &(set, name, profile) in &sets {
        let t = test_blocks()
            .par_iter()
            .map(|tb| {
                let block = if profile.method == SplitMethod::Strips {
                    tb.raw.to_block_with_guessed_dead_ends(tb.key, &profile)
                } else {
                    tb.block()
                };
                tally(&block.expect("a valid test block"), name, &profile, &needs)
            })
            .reduce(Tally::default, Tally::add);
        print("test_blocks", set, name, &profile, &t);
    }

    // the benchmark city's blocks from nothing, as the block store's benchmark makes them
    let city = std::env::var_os("PARCEL_BLOCKS_CITY").expect("PARCEL_BLOCKS_CITY names a file");
    let city = CityRoads::read(Path::new(&city)).expect("the file of city roads");
    let mut graph = city.graph.clone();
    lay_out(&mut graph);
    let mut roadbed = RoadbedSystem::new(512.0);
    roadbed.compile_dirty(&graph);
    let made = blocks_from_roads(&graph, &roadbed, &city.world);
    eprintln!(
        "PARCEL07_CITY blocks {} defects {}",
        made.blocks.len(),
        made.defects.len()
    );
    for &(set, name, profile) in &sets {
        // each block as the split is given it: a deep closed block's roots under the box split
        // (`docs/parcels.md` section 3.10); the count of blocks stays the count of blocks
        let given: Vec<Block> = (made.blocks.iter())
            .flat_map(|b| split_input(b, profile.method).into_owned())
            .map(|b| Block::new(&b.input).expect("a valid game block"))
            .collect();
        let mut t = given
            .par_iter()
            .map(|block| tally(block, name, &profile, &needs))
            .reduce(Tally::default, Tally::add);
        t.blocks = made.blocks.len() as u64;
        print("city", set, name, &profile, &t);
    }
}
