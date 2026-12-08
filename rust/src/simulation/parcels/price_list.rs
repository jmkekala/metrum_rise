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
//!
//! `PARCEL-11` round 11a adds a second record, `the_shipped_assets_sites_alone_and_joined`: each
//! shipped need placed by the pose function ([`place_site`]) on the cut in force, on single
//! parcels, on dead-end parcels and on the joined plots of both methods (`docs/parcels.md`
//! sections 10 and 18.1), every pose checked.

use super::blocks::bench::{CityRoads, lay_out};
use super::blocks::{RoadBlock, blocks_from_roads, split_input, split_road_block};
use super::box_split::box_split_tree;
use super::check::frontage_flags;
use super::fixtures::test_blocks;
use super::joined::{TreeScratch, free_pieces, joined_nodes, strip_sites};
use super::land_use::{LandUse, ProfileName, profiles_from_assets};
use super::place::tests::{SiteCheck, centred, check_site};
use super::place::{Plot, place_site, side_frontage};
use super::rect::{RectScratch, rect_any, rect_fit};
use super::split_block;
use super::types::{Block, Parcel, ParcelKind, Point, Profile, SplitMethod};
use crate::assets::AssetRegistry;
use crate::assets::asset::PlotNeed;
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

    let city = city_blocks("PARCEL07_CITY");
    for &(set, name, profile) in &sets {
        // each block as the split is given it: a deep closed block's roots under the box split
        // (`docs/parcels.md` section 3.10); the count of blocks stays the count of blocks
        let given: Vec<Block> = (city.iter())
            .flat_map(|b| split_input(b, profile.method).into_owned())
            .map(|b| Block::new(&b.input).expect("a valid game block"))
            .collect();
        let mut t = given
            .par_iter()
            .map(|block| tally(block, name, &profile, &needs))
            .reduce(Tally::default, Tally::add);
        t.blocks = city.len() as u64;
        print("city", set, name, &profile, &t);
    }
}

// The benchmark city's blocks (`PARCEL_BLOCKS_CITY`) from nothing, as the block store's
// benchmark makes them; their count and defects printed under `tag`.
pub(super) fn city_blocks(tag: &str) -> Vec<RoadBlock> {
    let city = std::env::var_os("PARCEL_BLOCKS_CITY").expect("PARCEL_BLOCKS_CITY names a file");
    let city = CityRoads::read(Path::new(&city)).expect("the file of city roads");
    let mut graph = city.graph.clone();
    lay_out(&mut graph);
    let mut roadbed = RoadbedSystem::new(512.0);
    roadbed.compile_dirty(&graph);
    let made = blocks_from_roads(&graph, &roadbed, &city.world);
    eprintln!(
        "{tag} blocks {} defects {}",
        made.blocks.len(),
        made.defects.len()
    );
    made.blocks
}

// ---------------------------------------------------------------------------------------------
// `PARCEL-11` round 11a: the shipped needs placed on parcels and joined plots.
// ---------------------------------------------------------------------------------------------

// One need's counts on one list of blocks, on the cut in force of its land use's profile.
#[derive(Clone, Copy, Debug, Default)]
struct Sites {
    // free parcels of the cut, and those a pose is found on alone
    parcels: u64,
    alone: u64,
    // dead-end parcels: all, placed at their cap, and those the need fits only away from the
    // street (`rect_any` finds it, the frontage does not)
    dead_ends: u64,
    dead_taken: u64,
    dead_away: u64,
    // valid joined plots (strips groups, box-split nodes above leaf height), those a pose is
    // found on (all of them, by condition 7 and section 10.1), and a set of them that share no
    // parcel: the strips' chosen groups, the box split's lowest joined nodes
    joined: u64,
    joined_posed: u64,
    joined_at_once: u64,
    // plots built at once, alone or joined: the parcels placed alone, plus the plots of a
    // greatest set of joined plots that hold no such parcel (strips: the chosen groups without
    // one; box split: the lowest free pieces, leaves included)
    at_once: u64,
    // poses checked by `check_site`, failures, and the greatest distances it measured
    checked: u64,
    failed: u64,
    worst: [f64; 3],
}

impl Sites {
    fn add(mut self, o: Sites) -> Sites {
        self.parcels += o.parcels;
        self.alone += o.alone;
        self.dead_ends += o.dead_ends;
        self.dead_taken += o.dead_taken;
        self.dead_away += o.dead_away;
        self.joined += o.joined;
        self.joined_posed += o.joined_posed;
        self.joined_at_once += o.joined_at_once;
        self.at_once += o.at_once;
        self.checked += o.checked;
        self.failed += o.failed;
        for (a, b) in self.worst.iter_mut().zip(o.worst) {
            *a = a.max(b);
        }
        self
    }

    // Places `need` in `plot`, checks the pose and counts it; whether a pose was found.
    fn place(&mut self, plot: &Plot<'_>, need: &PlotNeed, scratch: &mut RectScratch) -> bool {
        let Some(site) = place_site(plot, need, scratch) else {
            return false;
        };
        self.checked += 1;
        match check_site(plot, need, &site, &[]) {
            Ok(SiteCheck {
                reading_mm,
                origin_mm,
                outside_mm,
            }) => {
                for (a, b) in self
                    .worst
                    .iter_mut()
                    .zip([reading_mm, origin_mm, outside_mm])
                {
                    *a = a.max(b);
                }
            }
            Err(why) => {
                self.failed += 1;
                eprintln!("PARCEL11A_FAILED {why}");
            }
        }
        true
    }
}

// The needs of the cut of one profile: the land uses it cuts and each of their sizes.
fn sizes_of(needs: &Needs, name: ProfileName) -> Vec<(i64, i64)> {
    let mut sizes: Vec<(i64, i64)> = (needs.iter())
        .filter(|(u, _)| u.profile() == name)
        .flat_map(|(_, s)| s.iter().copied())
        .collect();
    sizes.sort_unstable();
    sizes.dedup();
    sizes
}

// The free parcels of one cut, alone: per size, in `sizes` order. Returns, per size, which
// parcels (by index) took it.
fn sites_alone(
    block: &Block,
    origin: Point,
    parcels: &[Parcel],
    sizes: &[(i64, i64)],
    out: &mut [Sites],
) -> Vec<Vec<bool>> {
    let (mut flags, mut scratch) = (Vec::new(), RectScratch::default());
    let mut taken = vec![vec![false; parcels.len()]; sizes.len()];
    for (i, p) in parcels.iter().enumerate() {
        if p.kind == ParcelKind::Built {
            continue;
        }
        frontage_flags(block, &p.polygon, &mut flags);
        let plot = Plot {
            origin,
            polygon: &p.polygon,
            front: &flags,
        };
        for (k, &(w, d)) in sizes.iter().enumerate() {
            let s = &mut out[k];
            s.parcels += 1;
            let dead = p.kind == ParcelKind::DeadEnd;
            s.dead_ends += u64::from(dead);
            if s.place(&plot, &centred(w, d), &mut scratch) {
                taken[k][i] = true;
                s.alone += 1;
                s.dead_taken += u64::from(dead);
            } else if dead && rect_any(&p.polygon, w, d, &mut scratch).is_some() {
                s.dead_away += 1;
            }
        }
    }
    taken
}

// One block cut by the strips: alone, and the groups of two or three parcels.
fn strips_sites(
    block: &Block,
    origin: Point,
    profile: &Profile,
    sizes: &[(i64, i64)],
) -> Vec<Sites> {
    let parcels = split_block(block, profile);
    let mut out = vec![Sites::default(); sizes.len()];
    let taken = sites_alone(block, origin, &parcels, sizes, &mut out);
    let (mut flags, mut scratch) = (Vec::new(), RectScratch::default());
    for (k, &(w, d)) in sizes.iter().enumerate() {
        let s = &mut out[k];
        let sites = strip_sites(block, profile, &parcels, w, d);
        s.joined += sites.groups.len() as u64;
        s.joined_at_once += sites.chosen.len() as u64;
        for g in &sites.groups {
            side_frontage(block, &g.polygon, g.side, &mut flags);
            let plot = Plot {
                origin,
                polygon: &g.polygon,
                front: &flags,
            };
            s.joined_posed += u64::from(s.place(&plot, &centred(w, d), &mut scratch));
        }
        let free_of_alone = (sites.chosen.iter())
            .filter(|&&c| {
                let g = &sites.groups[c as usize];
                g.members().iter().all(|&m| !taken[k][m as usize])
            })
            .count();
        s.at_once += s.alone + free_of_alone as u64;
    }
    out
}

// One block (or root) cut by the box split: alone, and the joined nodes of its tree.
fn box_sites(block: &Block, origin: Point, profile: &Profile, sizes: &[(i64, i64)]) -> Vec<Sites> {
    let split = box_split_tree(block, profile);
    let mut out = vec![Sites::default(); sizes.len()];
    sites_alone(block, origin, &split.parcels, sizes, &mut out);
    let (mut flags, mut scratch) = (Vec::new(), RectScratch::default());
    let mut tree_scratch = TreeScratch::default();
    let (mut nodes, mut below) = (Vec::new(), Vec::new());
    // the lowest of a list of nodes: those with no listed node under them. In a tree, nodes
    // that are not one over the other share no land, so these are a greatest set built at once.
    let lowest = |nodes: &[u32], below: &mut Vec<bool>| {
        below.clear();
        below.resize(split.tree.len(), false);
        for &i in nodes {
            let mut at = split.tree[i as usize].parent;
            while let Some(p) = at {
                if below[p as usize] {
                    break;
                }
                below[p as usize] = true;
                at = split.tree[p as usize].parent;
            }
        }
        nodes.iter().filter(|&&i| !below[i as usize]).count() as u64
    };
    for (k, &(w, d)) in sizes.iter().enumerate() {
        let s = &mut out[k];
        joined_nodes(block, &split, w, d, &mut tree_scratch, &mut nodes);
        s.joined += nodes.len() as u64;
        s.joined_at_once += lowest(&nodes, &mut below);
        for &i in &nodes {
            let node = &split.tree[i as usize];
            frontage_flags(block, &node.polygon, &mut flags);
            let plot = Plot {
                origin,
                polygon: &node.polygon,
                front: &flags,
            };
            s.joined_posed += u64::from(s.place(&plot, &centred(w, d), &mut scratch));
        }
        free_pieces(block, &split, w, d, &mut tree_scratch, &mut nodes);
        let leaves = nodes
            .iter()
            .filter(|&&i| split.tree[i as usize].height == 0)
            .count() as u64;
        assert_eq!(
            leaves, s.alone,
            "the tree's leaves that hold it are the parcels"
        );
        s.at_once += lowest(&nodes, &mut below);
    }
    out
}

fn add_all(a: Vec<Sites>, b: Vec<Sites>) -> Vec<Sites> {
    if a.is_empty() {
        return b;
    }
    if b.is_empty() {
        return a;
    }
    a.into_iter().zip(b).map(|(x, y)| x.add(y)).collect()
}

fn print_sites(list: &str, name: ProfileName, sizes: &[(i64, i64)], sites: &[Sites]) {
    for (&(w, d), s) in sizes.iter().zip(sites) {
        eprintln!(
            "PARCEL11A {list} {} {w}x{d}: free {} alone {} dead_ends {} dead_taken {} dead_away {} \
             joined {} joined_posed {} joined_at_once {} at_once {} checked {} failed {} \
             worst reading {:.4} origin {:.4} outside {:.4} mm",
            name.name().replace(' ', "_"),
            s.parcels,
            s.alone,
            s.dead_ends,
            s.dead_taken,
            s.dead_away,
            s.joined,
            s.joined_posed,
            s.joined_at_once,
            s.at_once,
            s.checked,
            s.failed,
            s.worst[0],
            s.worst[1],
            s.worst[2],
        );
    }
}

// The sites of one block (or a root of one) cut by `profile`.
fn sites_of(block: &Block, origin: Point, profile: &Profile, sizes: &[(i64, i64)]) -> Vec<Sites> {
    match profile.method {
        SplitMethod::Strips => strips_sites(block, origin, profile, sizes),
        SplitMethod::BoxSplit => box_sites(block, origin, profile, sizes),
    }
}

#[test]
#[ignore = "a record on a copy of the shipped pack (PARCEL07_PACK) and the benchmark city's roads \
            (PARCEL_BLOCKS_CITY); run once in release"]
fn the_shipped_assets_sites_alone_and_joined() {
    let pack = std::env::var_os("PARCEL07_PACK").expect("PARCEL07_PACK names a pack copy");
    let needs = needs_of(&registry_of(Path::new(&pack)));
    let city = city_blocks("PARCEL11A_CITY");
    let mut failed = 0;
    for name in [
        ProfileName::Houses,
        ProfileName::Shops,
        ProfileName::Industry,
    ] {
        let profile = name.in_force();
        let sizes = sizes_of(&needs, name);
        // the test blocks, cut as their recorded results were (the strips with the guessed
        // dead ends); their coordinates are their own, origin 0
        let t = test_blocks()
            .par_iter()
            .map(|tb| {
                let block = if profile.method == SplitMethod::Strips {
                    tb.raw.to_block_with_guessed_dead_ends(tb.key, &profile)
                } else {
                    tb.block()
                };
                sites_of(
                    &block.expect("a valid test block"),
                    [0, 0],
                    &profile,
                    &sizes,
                )
            })
            .reduce(Vec::new, add_all);
        print_sites("test_blocks", name, &sizes, &t);
        // the city's blocks as `split_road_block` cuts them: each root in the block's frame
        let c = city
            .par_iter()
            .map(|road_block| {
                let mut sites = Vec::new();
                let mut parcels = Vec::new();
                for input in split_input(road_block, profile.method).iter() {
                    let Ok(block) = Block::new(&input.input) else {
                        continue;
                    };
                    parcels.extend(split_block(&block, &profile));
                    let root = sites_of(&block, road_block.origin, &profile, &sizes);
                    sites = add_all(sites, root);
                }
                assert_eq!(parcels, split_road_block(road_block, &profile));
                sites
            })
            .reduce(Vec::new, add_all);
        print_sites("city", name, &sizes, &c);
        for s in t.iter().chain(&c) {
            failed += s.failed + (s.joined - s.joined_posed);
        }
    }
    assert_eq!(
        failed, 0,
        "every pose holds and every joined plot is placed"
    );
}
