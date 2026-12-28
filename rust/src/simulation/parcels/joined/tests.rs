// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the joined plots (`docs/parcels.md` sections 10 and 13.4): each condition alone,
//! the prototype's results on the test blocks, joined plots built, the picking rule and both
//! checks on generated blocks.

use super::sites::{parcels_that_fit, sites_with_cap};
use super::tree::{is_free_piece, node_is_sound, rect_fits_node};
use crate::simulation::parcels::geom::twice_area;
use crate::simulation::parcels::rect::RectRule;
use super::*;
use crate::simulation::parcels::box_split::fixtures::{
    BOX_PROFILES, both_checks, rewritten, with_built, write_case,
};
use crate::simulation::parcels::box_split::{BoxSplit, TreeNode, box_split_tree};
use crate::simulation::parcels::check::check_parcels;
use crate::simulation::parcels::fixtures::{RawBlock, TestBlock, generated_key, test_blocks};
use crate::simulation::parcels::generate::{Rng, generated_block};
use crate::simulation::parcels::hash::{Fnv1a, block_hash, list_hash};
use crate::simulation::parcels::slab_check;
use crate::simulation::parcels::strips::strips;
use crate::simulation::parcels::types::{
    Block, BlockInput, BuiltParcel, EdgeKind, NO_SIDE, Parcel, ParcelKind, Point, Profile,
    StreetSide,
};
use rayon::prelude::*;
use std::fmt::Write;

const HOUSES: Profile = Profile::HOUSES;

/// The wanted rectangles of the research's row-house sites (`join9`): 40 x 24 m and 45 x 24 m.
const ROW_HOUSE_RECTS: [(i64, i64); 2] = [(40_000, 24_000), (45_000, 24_000)];

/// The wanted rectangles of the research's trees (`tree`, `SPLIT_RECTS`): the six profile
/// rectangles of its rounds, then the lots of the shipped shop and industry assets.
const TREE_RECTS: [(i64, i64); 12] = [
    (21_100, 27_500),
    (24_700, 37_500),
    (48_450, 55_000),
    (23_350, 32_500),
    (33_300, 32_500),
    (24_710, 15_000),
    (10_000, 10_000),
    (20_000, 20_000),
    (30_000, 40_000),
    (40_000, 50_000),
    (50_000, 40_000),
    (60_000, 40_000),
];

// A test block as the prototype cut it for the strips: normal form, the prototype's keys, its
// guessed dead ends.
fn houses_block(raw: &RawBlock, key: u64) -> Block {
    raw.to_block_with_guessed_dead_ends(key, &HOUSES)
        .expect("a valid block")
}

fn data_rows(text: &'static str) -> Vec<Vec<&'static str>> {
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| l.split_whitespace().collect())
        .collect()
}

fn write_polygon(text: &mut String, polygon: &[Point]) {
    for q in polygon {
        let _ = write!(text, "{},{};", q[0], q[1]);
    }
}

fn fnv_text(text: &str) -> u64 {
    let mut h = Fnv1a::new();
    h.update(text.as_bytes());
    h.finish()
}

// ---------------------------------------------------------------------------------------------
// The prototype's results (`docs/parcels.md` section 13.4): the strips' sites on every test
// block.
// ---------------------------------------------------------------------------------------------

// The text a block's sites are hashed as, the same as the scratch tool made from the
// prototype's dump: the chosen groups and then every group, each list ordered by the groups'
// polygons, one line `count|frontage|x,y;x,y;...;` per group; then the parcels that carry the
// rectangle alone, the windows over the cap and the parcels in which the rectangle fits by
// section 6.
fn sites_text(sites: &StripSites, fitting: &[u32]) -> String {
    let mut text = String::new();
    let mut lines = |head: &str, list: &mut Vec<&StripSite>| {
        list.sort_by(|a, b| a.polygon.cmp(&b.polygon));
        let _ = writeln!(text, "{head}");
        for g in list.iter() {
            let _ = write!(text, "{}|{}|", g.count, g.frontage);
            write_polygon(&mut text, &g.polygon);
            text.push('\n');
        }
    };
    let mut chosen: Vec<&StripSite> = sites
        .chosen
        .iter()
        .map(|&i| &sites.groups[i as usize])
        .collect();
    lines("chosen", &mut chosen);
    lines("all", &mut sites.groups.iter().collect());
    let list = |text: &mut String, head: &str, items: &[u32]| {
        text.push_str(head);
        for i in items {
            let _ = write!(text, "{i},");
        }
        text.push('\n');
    };
    list(&mut text, "single ", &sites.single);
    let _ = writeln!(text, "capped {}", sites.capped);
    list(&mut text, "fit ", fitting);
    text
}

// One block's sites for one rectangle as the stored row states them: chosen groups, every
// group, single parcels, windows over the cap, fitting parcels and the hash of `sites_text`.
fn sites_row(block: &Block, parcels: &[Parcel], rect: (i64, i64)) -> ([u32; 5], u64) {
    let sites = strip_sites(block, &HOUSES, parcels, rect.0, rect.1);
    let mut fitting = Vec::new();
    parcels_that_fit(block, parcels, rect.0, rect.1, &mut fitting);
    (
        [
            sites.chosen.len() as u32,
            sites.groups.len() as u32,
            sites.single.len() as u32,
            sites.capped,
            fitting.len() as u32,
        ],
        fnv_text(&sites_text(&sites, &fitting)),
    )
}

#[test]
fn every_test_block_gives_the_prototypes_sites() {
    let stored = data_rows(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tests/data/parcels/expected_joined_strips.txt"
    )));
    let blocks = test_blocks();
    assert_eq!(stored.len(), blocks.len());
    let mut differing: Vec<String> = Vec::new();
    let mut totals = [[0u32; 5]; 2];
    for (tb, row) in blocks.iter().zip(&stored) {
        assert_eq!(row[0], tb.name);
        let block = houses_block(&tb.raw, tb.key);
        let parcels = strips(&block, &HOUSES);
        for (r, rect) in ROW_HOUSE_RECTS.into_iter().enumerate() {
            let cell = &row[1 + 6 * r..7 + 6 * r];
            let want: Vec<u32> = cell[..5]
                .iter()
                .map(|t| t.parse().expect("a count"))
                .collect();
            let want_hash = u64::from_str_radix(cell[5], 16).expect("a hash");
            let (got, hash) = sites_row(&block, &parcels, rect);
            if got[..] != want[..] || hash != want_hash {
                differing.push(format!(
                    "{} {rect:?}: {got:?} {hash:016x}, the prototype {want:?} {want_hash:016x}",
                    tb.name
                ));
            }
            for k in 0..5 {
                totals[r][k] += got[k];
            }
        }
    }
    assert!(
        differing.is_empty(),
        "{} differ: {differing:#?}",
        differing.len()
    );
    assert_eq!(totals, SITE_TOTALS);
}

/// Over the 299 test blocks, per rectangle: chosen groups, every valid group, parcels that
/// carry the rectangle alone at their side and leg, windows over the cap, parcels in which the
/// rectangle fits by section 6. The prototype's `join9` and `fit9` print the same sums.
const SITE_TOTALS: [[u32; 5]; 2] = [[1_055, 1_775, 2, 51, 24], [906, 1_534, 0, 40, 9]];

// ---------------------------------------------------------------------------------------------
// The prototype's results: the box split's tree on every test block, with twelve wanted
// rectangles in every piece.
// ---------------------------------------------------------------------------------------------

// One block's tree as the stored row states it: the pieces, the hash of one line per piece in
// tree order, `parent|key|leaf|free|parcel|answers|x,y;...;` (the parent's number or -1, the
// key as 16 hexadecimal digits, the marks as 0 or 1, one digit per rectangle of `TREE_RECTS`),
// and per rectangle the free leaves that are parcels and the free pieces above leaf height in
// which it fits.
fn tree_row(block: &Block, split: &BoxSplit) -> (usize, u64, [(u32, u32); 12]) {
    let mut scratch = TreeScratch::default();
    let mut text = String::new();
    let mut counts = [(0u32, 0u32); 12];
    for node in &split.tree {
        let parent = node.parent.map_or(-1, |p| p as i64);
        let _ = write!(
            text,
            "{parent}|{:016x}|{}|{}|{}|",
            node.key,
            node.leaf as u8,
            node.free as u8,
            node.parcel.is_some() as u8
        );
        for (r, rect) in TREE_RECTS.into_iter().enumerate() {
            let fits = rect_fits_node(block, node, rect, RectRule::Street, &mut scratch);
            text.push(if fits { '1' } else { '0' });
            if fits && is_free_piece(node) {
                if node.height == 0 {
                    counts[r].0 += 1;
                } else {
                    counts[r].1 += 1;
                }
            }
        }
        text.push('|');
        write_polygon(&mut text, &node.polygon);
        text.push('\n');
    }
    (split.tree.len(), fnv_text(&text), counts)
}

#[test]
fn every_test_block_gives_the_prototypes_tree() {
    let stored = data_rows(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tests/data/parcels/expected_joined_box.txt"
    )));
    let blocks = test_blocks();
    assert_eq!(stored.len(), blocks.len());
    let rows: Vec<Vec<String>> = blocks
        .par_iter()
        .zip(&stored)
        .map(|(tb, row)| {
            assert_eq!(row[0], tb.name);
            let block = tb.block().expect("a valid block");
            let mut differing = Vec::new();
            for (k, tp) in BOX_PROFILES.into_iter().enumerate() {
                let cell = &row[1 + 14 * k..15 + 14 * k];
                let split = box_split_tree(&block, &tp.profile());
                let (pieces, hash, counts) = tree_row(&block, &split);
                let got = format!(
                    "{pieces} {hash:016x} {}",
                    counts.map(|c| format!("{}/{}", c.0, c.1)).join(" ")
                );
                if got != cell.join(" ") {
                    differing.push(format!(
                        "{} {}: {got}, the prototype {}",
                        tb.name,
                        tp.name(),
                        cell.join(" ")
                    ));
                }
                // the output's exact tests refuse no piece above leaf height on these blocks
                for node in &split.tree {
                    assert!(
                        node.height == 0 || node_is_sound(&block, node),
                        "{}",
                        tb.name
                    );
                }
            }
            differing
        })
        .collect();
    let differing: Vec<&String> = rows.iter().flatten().collect();
    assert!(
        differing.is_empty(),
        "{} differ: {differing:#?}",
        differing.len()
    );
}

// ---------------------------------------------------------------------------------------------
// The strips' joined plots built (`docs/parcels.md` sections 9.1 and 13.4): the chosen groups
// of a block all at once, as the prototype's `join9` built them, and every valid group alone.
// The prototype's cuts of the same cases are stored in `expected_joined_built.txt`.
// ---------------------------------------------------------------------------------------------

// The built cases of one block for one rectangle: first the chosen groups all at once (absent
// when the block has no group), then every valid group alone. Groups are taken in the order
// of their polygons, so a case does not depend on how the sites are listed.
fn built_site_cases(sites: &StripSites) -> (Option<Vec<&StripSite>>, Vec<&StripSite>) {
    let mut chosen: Vec<&StripSite> = sites
        .chosen
        .iter()
        .map(|&i| &sites.groups[i as usize])
        .collect();
    chosen.sort_by(|a, b| a.polygon.cmp(&b.polygon));
    let mut alone: Vec<&StripSite> = sites.groups.iter().collect();
    alone.sort_by(|a, b| a.polygon.cmp(&b.polygon));
    ((!chosen.is_empty()).then_some(chosen), alone)
}

fn built_of(groups: &[&StripSite]) -> Vec<BuiltParcel> {
    groups
        .iter()
        .map(|g| BuiltParcel {
            polygon: g.polygon.clone(),
        })
        .collect()
}

/// What one cut with joined plots built gave.
struct BuiltSites {
    // free parcels after, and the hash of them followed by the built plots
    free: u32,
    hash: u64,
    // parcels of the free cut outside the built groups; those of them that are still there,
    // byte for byte; parcels after that were not there before
    others: u32,
    unchanged: u32,
    new: u32,
    fault: Option<String>,
}

// A block cut again by the strips with the given groups built as joined plots.
fn cut_with_sites_built(tb: &TestBlock, before: &[Parcel], groups: &[&StripSite]) -> BuiltSites {
    let mut block = houses_block(&tb.raw, tb.key);
    block.built = built_of(groups);
    let after = strips(&block, &HOUSES);
    let listed = with_built(after.clone(), block.built());
    // the joined plots come out as they went in
    for (b, g) in listed[after.len()..].iter().zip(groups) {
        assert_eq!(b.polygon, g.polygon);
    }
    let mut used = vec![false; before.len()];
    for g in groups {
        for &i in g.members() {
            used[i as usize] = true;
        }
    }
    let others: Vec<&Parcel> = (0..before.len())
        .filter(|&i| !used[i])
        .map(|i| &before[i])
        .collect();
    let unchanged = others.iter().filter(|p| after.contains(p)).count();
    let new = after.iter().filter(|p| !others.contains(p)).count();
    BuiltSites {
        free: after.len() as u32,
        hash: block_hash(&listed),
        others: others.len() as u32,
        unchanged: unchanged as u32,
        new: new as u32,
        fault: both_checks(&block, &HOUSES, &listed).err(),
    }
}

#[test]
fn joined_plots_of_the_strips_built_give_the_prototypes_cut() {
    let stored = data_rows(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tests/data/parcels/expected_joined_built.txt"
    )));
    let blocks = test_blocks();
    assert_eq!(stored.len(), blocks.len());
    // per rectangle, the chosen groups at once: cases, plots built, other parcels, unchanged,
    // new; then every group alone: the same five
    pub type Counts = [[u32; 10]; 2];
    let per_block: Vec<(Vec<String>, Counts)> = blocks
        .par_iter()
        .zip(&stored)
        .map(|(tb, row)| {
            assert_eq!(row[0], tb.name);
            let block = houses_block(&tb.raw, tb.key);
            let before = strips(&block, &HOUSES);
            let mut faults = Vec::new();
            let mut counts: Counts = [[0; 10]; 2];
            for (r, rect) in ROW_HOUSE_RECTS.into_iter().enumerate() {
                let cell = &row[1 + 5 * r..6 + 5 * r];
                let sites = strip_sites(&block, &HOUSES, &before, rect.0, rect.1);
                let (at_once, alone) = built_site_cases(&sites);
                let mut tally = |c: &mut [u32], built: usize, b: &BuiltSites, label: String| {
                    c[0] += 1;
                    c[1] += built as u32;
                    c[2] += b.others;
                    c[3] += b.unchanged;
                    c[4] += b.new;
                    if let Some(fault) = &b.fault {
                        faults.push(format!("{label}: {fault}"));
                    }
                };
                let got_at_once = match &at_once {
                    Some(groups) => {
                        let b = cut_with_sites_built(tb, &before, groups);
                        let label = format!("{} {rect:?} the chosen groups", tb.name);
                        tally(&mut counts[r][..5], groups.len(), &b, label);
                        format!("{} {:016x}", b.free, b.hash)
                    }
                    None => "- -".to_string(),
                };
                let mut free_sum = 0;
                let mut hashes = Vec::with_capacity(alone.len());
                for (k, g) in alone.iter().enumerate() {
                    let b = cut_with_sites_built(tb, &before, std::slice::from_ref(g));
                    let label = format!("{} {rect:?} group {k}", tb.name);
                    tally(&mut counts[r][5..], 1, &b, label);
                    free_sum += b.free;
                    hashes.push(b.hash);
                }
                let got = format!(
                    "{got_at_once} {} {free_sum} {:016x}",
                    alone.len(),
                    list_hash(hashes)
                );
                if got != cell.join(" ") {
                    faults.push(format!(
                        "{} {rect:?}: {got}, the prototype {}",
                        tb.name,
                        cell.join(" ")
                    ));
                }
            }
            (faults, counts)
        })
        .collect();
    let faults: Vec<&String> = per_block.iter().flat_map(|b| &b.0).collect();
    assert!(faults.is_empty(), "{} faults: {faults:#?}", faults.len());
    let mut total: Counts = [[0; 10]; 2];
    for (_, c) in &per_block {
        for r in 0..2 {
            for k in 0..10 {
                total[r][k] += c[r][k];
            }
        }
    }
    assert_eq!(total, BUILT_SITE_COUNTS);
}

/// Per rectangle over the 299 test blocks. The chosen groups of a block built at once: blocks
/// with a group, plots built, other parcels of the free cut, those of them unchanged, parcels
/// that are new. Then every valid group built alone: cases, plots, and the same three.
const BUILT_SITE_COUNTS: [[u32; 10]; 2] = [
    [256, 1_055, 699, 699, 0, 1_775, 1_775, 27_646, 27_646, 0],
    [254, 906, 846, 846, 0, 1_534, 1_534, 23_836, 23_836, 0],
];

// Writes the cases of `joined_plots_of_the_strips_built_give_the_prototypes_cut` for the
// prototype, in the form of `write_case`. Its `hash` command on the fixtures made from them
// gives `expected_joined_built.txt`.
#[test]
#[ignore = "writes the built cases to the file named by PARCEL_CASES_OUT, for the prototype"]
fn write_the_joined_cases_for_the_prototype() {
    let path = std::env::var("PARCEL_CASES_OUT").expect("PARCEL_CASES_OUT names the file");
    let mut text = String::new();
    for (index, tb) in test_blocks().iter().enumerate() {
        let block = houses_block(&tb.raw, tb.key);
        let before = strips(&block, &HOUSES);
        for (r, rect) in ROW_HOUSE_RECTS.into_iter().enumerate() {
            let sites = strip_sites(&block, &HOUSES, &before, rect.0, rect.1);
            let (at_once, alone) = built_site_cases(&sites);
            if let Some(groups) = at_once {
                let head = format_args!("{index} {} houses r{r}c", tb.name);
                write_case(&mut text, head, &tb.raw, &built_of(&groups));
            }
            for (k, g) in alone.iter().enumerate() {
                let head = format_args!("{index} {} houses r{r}g{k}", tb.name);
                write_case(&mut text, head, &tb.raw, &built_of(std::slice::from_ref(g)));
            }
        }
    }
    std::fs::write(path, text).expect("the file can be written");
}

// ---------------------------------------------------------------------------------------------
// The conditions of section 10.2, each alone, on hand-made rows of parcels.
// ---------------------------------------------------------------------------------------------

fn street_side(key: u64) -> StreetSide {
    StreetSide {
        start_key: key,
        end_key: key + 1,
        dead_end: false,
        rim: None,
    }
}

// A 200 x 60 m block with a street along its bottom (side 0, from the origin) and one along
// its left edge (side 1, from the top left corner down).
fn row_block() -> Block {
    Block::new(&BlockInput {
        corners: Vec::new(),
        key: 7,
        outline: vec![[0, 0], [200_000, 0], [200_000, 60_000], [0, 60_000]],
        edge_kind: vec![
            EdgeKind::Street,
            EdgeKind::Land,
            EdgeKind::Land,
            EdgeKind::Street,
        ],
        edge_side: vec![0, NO_SIDE, NO_SIDE, 1],
        sides: vec![street_side(10), street_side(20)],
        built: Vec::new(),
    })
    .expect("a valid block")
}

// A parcel of the bottom row: `x0..x1` metres along the street, `depth` metres deep, stated
// as the strips state a parcel (the side's start as anchor, the frontage interval along it).
fn row_parcel(x0: i64, x1: i64, depth: i64) -> Parcel {
    let (x0, x1, depth) = (x0 * 1_000, x1 * 1_000, depth * 1_000);
    Parcel {
        polygon: vec![[x0, 0], [x1, 0], [x1, depth], [x0, depth]],
        kind: ParcelKind::Strip,
        anchor: [0, 0],
        front_start: x0,
        front_end: x1,
        pieces: 1,
    }
}

// The groups found for a rectangle in metres, each as its members.
fn groups_of(block: &Block, parcels: &[Parcel], w: i64, d: i64) -> Vec<Vec<u32>> {
    strip_sites(block, &HOUSES, parcels, w * 1_000, d * 1_000)
        .groups
        .iter()
        .map(|g| g.members().to_vec())
        .collect()
}

#[test]
fn two_neighbours_join_when_neither_carries_the_rectangle_alone() {
    // the case every condition below is taken away from: two parcels 20 m wide and 30 m deep
    // side by side, and a wanted rectangle of 30 x 20 m
    let block = row_block();
    let parcels = [row_parcel(60, 80, 30), row_parcel(80, 100, 30)];
    let sites = strip_sites(&block, &HOUSES, &parcels, 30_000, 20_000);
    assert_eq!(sites.groups.len(), 1);
    let g = &sites.groups[0];
    assert_eq!(g.members(), &[0, 1]);
    assert_eq!((g.side, g.front_start, g.front_end), (0, 60_000, 100_000));
    assert_eq!(g.frontage, 40_000);
    // the union starts at its smallest vertex and keeps the point where the two met
    assert_eq!(
        g.polygon,
        vec![
            [60_000, 0],
            [80_000, 0],
            [100_000, 0],
            [100_000, 30_000],
            [80_000, 30_000],
            [60_000, 30_000]
        ]
    );
    assert_eq!(sites.chosen, vec![0]);
    assert_eq!((sites.single.len(), sites.capped), (0, 0));
    // the parcels may be listed in any order, with built parcels among them
    let mut mixed = vec![
        row_parcel(80, 100, 30),
        Parcel::built(&BuiltParcel {
            polygon: vec![[0, 0], [10_000, 0], [10_000, 10_000], [0, 10_000]],
        }),
        row_parcel(60, 80, 30),
    ];
    assert_eq!(groups_of(&block, &mixed, 30, 20), vec![vec![2, 0]]);
    // a built parcel never joins, whatever it states
    mixed[0].kind = ParcelKind::Built;
    assert!(groups_of(&block, &mixed, 30, 20).is_empty());
}

#[test]
fn condition_1_no_parcel_at_a_dead_end() {
    let block = row_block();
    let mut parcels = [row_parcel(60, 80, 30), row_parcel(80, 100, 30)];
    parcels[1].kind = ParcelKind::DeadEnd;
    assert!(groups_of(&block, &parcels, 30, 20).is_empty());
    // a piece of a re-cut parcel is no dead end: where its anchor is its side's start, as for
    // the first parcel of a side, it joins as any parcel does
    let mut first = [row_parcel(0, 20, 30), row_parcel(20, 40, 30)];
    first[0].kind = ParcelKind::Box;
    assert_eq!(groups_of(&block, &first, 30, 20), vec![vec![0, 1]]);
}

#[test]
fn condition_2_one_side_each_beginning_where_the_one_before_ends() {
    let block = row_block();
    // the second parcel states a start one millimetre past the first one's end; the polygons
    // still share their whole side line
    let mut parcels = [row_parcel(60, 80, 30), row_parcel(80, 100, 30)];
    parcels[1].front_start += 1;
    assert!(groups_of(&block, &parcels, 30, 20).is_empty());
    // an anchor that is no side's start: the parcel has no place on a side
    let mut parcels = [row_parcel(60, 80, 30), row_parcel(80, 100, 30)];
    parcels[1].anchor = [80_000, 0];
    assert!(groups_of(&block, &parcels, 30, 20).is_empty());
    // the other street's side: the parcel has no frontage edge there
    parcels[1].anchor = [0, 60_000];
    assert!(groups_of(&block, &parcels, 30, 20).is_empty());
}

// A block whose one street side goes round a cut-off corner: 100 m along the bottom, a 7 m
// edge across the corner, 55 m up the right edge. With `round_the_corner` unset only the
// bottom edge is street.
fn bend_block(round_the_corner: bool) -> Block {
    let turn = if round_the_corner {
        EdgeKind::Street
    } else {
        EdgeKind::Land
    };
    Block::new(&BlockInput {
        corners: Vec::new(),
        key: 8,
        outline: vec![
            [0, 0],
            [100_000, 0],
            [105_000, 5_000],
            [105_000, 60_000],
            [0, 60_000],
        ],
        edge_kind: vec![EdgeKind::Street, turn, turn, EdgeKind::Land, EdgeKind::Land],
        edge_side: vec![0, 0, 0, NO_SIDE, NO_SIDE],
        sides: vec![street_side(30)],
        built: Vec::new(),
    })
    .expect("a valid block")
}

#[test]
fn condition_3_every_frontage_edge_on_one_leg() {
    let bent = bend_block(true);
    // the corner parts the side into two legs with a bend edge between them
    assert_eq!(
        crate::simulation::parcels::strips::legs(&bent, &HOUSES),
        vec![0, -1, 1, -1, -1]
    );
    // two parcels on the first leg join
    let on_leg = [row_parcel(60, 80, 30), row_parcel(80, 100, 30)];
    assert_eq!(groups_of(&bent, &on_leg, 30, 20), vec![vec![0, 1]]);
    // the second parcel goes round the corner: it fronts on the first leg, the bend edge and
    // the second leg, and is out
    let mut round = on_leg.clone();
    round[1].polygon = vec![
        [80_000, 0],
        [100_000, 0],
        [105_000, 5_000],
        [105_000, 30_000],
        [80_000, 30_000],
    ];
    round[1].front_end = 132_071;
    assert!(groups_of(&bent, &round, 30, 20).is_empty());
    // the same two polygons where the corner is no street: one leg, and they join
    let straight = bend_block(false);
    round[1].front_end = 100_000;
    assert_eq!(groups_of(&straight, &round, 30, 20), vec![vec![0, 1]]);
    // two parcels on different legs are no neighbours, whatever intervals they state
    let mut legs_apart = [
        row_parcel(80, 100, 4),
        Parcel {
            polygon: vec![
                [105_000, 5_000],
                [105_000, 45_000],
                [75_000, 45_000],
                [75_000, 5_000],
            ],
            ..row_parcel(100, 140, 0)
        },
    ];
    assert!(groups_of(&bent, &legs_apart, 30, 20).is_empty());
    // a parcel wholly on the second leg is found alone there
    legs_apart[1].front_start = 107_071;
    let sites = strip_sites(&bent, &HOUSES, &legs_apart, 30_000, 20_000);
    assert_eq!(sites.single, vec![1]);
}

#[test]
fn condition_4_no_smaller_part_carries_the_rectangle() {
    let block = row_block();
    let three = [
        row_parcel(40, 60, 30),
        row_parcel(60, 80, 30),
        row_parcel(80, 100, 30),
    ];
    // 30 x 20 m: both pairs carry it, so the three together are not least
    let sites = strip_sites(&block, &HOUSES, &three, 30_000, 20_000);
    let members: Vec<&[u32]> = sites.groups.iter().map(|g| g.members()).collect();
    assert_eq!(members, vec![&[0, 1][..], &[1, 2][..]]);
    // only one of the two overlapping pairs can be built: the one that ends first
    assert_eq!(sites.chosen, vec![0]);
    // 45 x 20 m: no pair carries it (40 m), the three do (60 m)
    assert_eq!(groups_of(&block, &three, 45, 20), vec![vec![0, 1, 2]]);
    // 15 x 20 m: every parcel carries it alone, and nothing is joined
    let sites = strip_sites(&block, &HOUSES, &three, 15_000, 20_000);
    assert!(sites.groups.is_empty());
    assert_eq!(sites.single, vec![0, 1, 2]);
    // one wide parcel carries 30 x 20 m alone: no group holds it, its neighbours still join
    let wide = [
        row_parcel(0, 20, 30),
        row_parcel(20, 40, 30),
        row_parcel(40, 75, 30),
        row_parcel(75, 95, 30),
    ];
    let sites = strip_sites(&block, &HOUSES, &wide, 30_000, 20_000);
    assert_eq!(sites.single, vec![2]);
    let members: Vec<&[u32]> = sites.groups.iter().map(|g| g.members()).collect();
    assert_eq!(members, vec![&[0, 1][..]]);
}

#[test]
fn condition_5_summed_frontage_under_the_cap() {
    let block = row_block();
    // wanted 50 x 20 m with the houses' greatest width of 40 m: the cap is 90 m
    let under = [row_parcel(0, 44, 30), row_parcel(44, 88, 30)];
    let sites = strip_sites(&block, &HOUSES, &under, 50_000, 20_000);
    assert_eq!((sites.groups.len(), sites.capped), (1, 0));
    let over = [row_parcel(0, 46, 30), row_parcel(46, 92, 30)];
    let sites = strip_sites(&block, &HOUSES, &over, 50_000, 20_000);
    assert_eq!((sites.groups.len(), sites.capped), (0, 1));
    // to the millimetre
    let pair = [row_parcel(60, 80, 30), row_parcel(80, 100, 30)];
    let at = sites_with_cap(&block, &HOUSES, &pair, 30_000, 20_000, 40_000);
    assert_eq!((at.groups.len(), at.capped), (1, 0));
    let past = sites_with_cap(&block, &HOUSES, &pair, 30_000, 20_000, 39_999);
    assert_eq!((past.groups.len(), past.capped), (0, 1));
    // a pair over the cap still carries the rectangle, so the three round it are not least
    let three = [
        row_parcel(40, 60, 30),
        row_parcel(60, 80, 30),
        row_parcel(80, 100, 30),
    ];
    let past = sites_with_cap(&block, &HOUSES, &three, 30_000, 20_000, 39_999);
    assert_eq!((past.groups.len(), past.capped), (0, 2));
}

#[test]
fn condition_6_the_union_is_one_simple_polygon() {
    let block = row_block();
    // the second polygon starts one millimetre past the first one's side line; the stated
    // intervals still meet
    let mut gap = [row_parcel(60, 80, 30), row_parcel(80, 100, 30)];
    gap[1].polygon[0][0] += 1;
    gap[1].polygon[3][0] += 1;
    let sites = strip_sites(&block, &HOUSES, &gap, 30_000, 20_000);
    assert_eq!((sites.groups.len(), sites.capped), (0, 0));
    // the two meet again at a point behind a gap in their side line: the union would touch
    // itself there
    let mut pinched = [row_parcel(60, 80, 30), row_parcel(80, 100, 30)];
    pinched[0].polygon = vec![
        [60_000, 0],
        [80_000, 0],
        [80_000, 10_000],
        [78_000, 15_000],
        [80_000, 20_000],
        [80_000, 30_000],
        [60_000, 30_000],
    ];
    assert!(groups_of(&block, &pinched, 30, 20).is_empty());
}

#[test]
fn condition_7_the_rectangle_fits_at_the_groups_own_side_and_leg() {
    let block = row_block();
    // two parcels 15 m wide and 40 m deep at the corner of the two streets; the first also
    // fronts on the left street
    let corner = [row_parcel(0, 15, 40), row_parcel(15, 30, 40)];
    // 25 x 35 m stands at the bottom street in their union of 30 x 40 m
    assert_eq!(groups_of(&block, &corner, 25, 35), vec![vec![0, 1]]);
    // 35 x 25 m does not: 30 m of frontage on the group's side. It would stand at the left
    // street, where the union has 40 m, and that frontage does not count
    assert!(groups_of(&block, &corner, 35, 25).is_empty());
    let union = Parcel {
        polygon: vec![[0, 0], [30_000, 0], [30_000, 40_000], [0, 40_000]],
        ..row_parcel(0, 30, 40)
    };
    let mut fitting = Vec::new();
    parcels_that_fit(&block, &[union], 35_000, 25_000, &mut fitting);
    assert_eq!(fitting, vec![0]);
    // too shallow a union fails as well
    let shallow = [row_parcel(60, 80, 15), row_parcel(80, 100, 15)];
    assert!(groups_of(&block, &shallow, 30, 20).is_empty());
}

// ---------------------------------------------------------------------------------------------
// The node rule of section 10.1, each part alone.
// ---------------------------------------------------------------------------------------------

// A 120 x 80 m block with a street on every edge.
fn street_block(built: Vec<BuiltParcel>) -> Block {
    Block::new(&BlockInput {
        corners: Vec::new(),
        key: 21,
        outline: vec![[0, 0], [120_000, 0], [120_000, 80_000], [0, 80_000]],
        edge_kind: vec![EdgeKind::Street; 4],
        edge_side: vec![0, 1, 2, 3],
        sides: (0..4).map(|i| street_side(100 + 10 * i)).collect(),
        built,
    })
    .expect("a valid block")
}

fn joined_of(block: &Block, split: &BoxSplit, rect: (i64, i64)) -> Vec<u32> {
    let mut out = Vec::new();
    joined_nodes(
        block,
        split,
        rect.0,
        rect.1,
        &mut TreeScratch::default(),
        &mut out,
    );
    out
}

fn pieces_of(block: &Block, split: &BoxSplit, rect: (i64, i64)) -> Vec<u32> {
    let mut out = Vec::new();
    free_pieces(
        block,
        split,
        rect.0,
        rect.1,
        &mut TreeScratch::default(),
        &mut out,
    );
    out
}

// Whether node `i` lies under node `over` in the tree.
fn is_under(tree: &[TreeNode], mut i: u32, over: u32) -> bool {
    while let Some(p) = tree[i as usize].parent {
        if p == over {
            return true;
        }
        i = p;
    }
    false
}

#[test]
fn a_joined_plot_is_a_free_node_above_leaf_height_in_which_the_rectangle_fits() {
    let profile = Profile::CITY;
    let rect = (profile.rect_width, profile.rect_depth);
    let block = street_block(Vec::new());
    let split = box_split_tree(&block, &profile);
    let tree = &split.tree;
    assert!(tree[0].height >= 3 && split.parcels.len() >= 6);
    // with the profile's own rectangle every piece above leaf height is a joined plot, and
    // the free pieces are those and the parcels
    let above: Vec<u32> = (0..tree.len() as u32)
        .filter(|&i| tree[i as usize].height > 0)
        .collect();
    assert_eq!(joined_of(&block, &split, rect), above);
    let all: Vec<u32> = (0..tree.len() as u32).collect();
    assert_eq!(pieces_of(&block, &split, rect), all);

    // leaf height only: a parcel is a free piece and no joined plot
    let leaf = tree.iter().position(|n| n.height == 0).expect("a leaf") as u32;
    assert!(pieces_of(&block, &split, rect).contains(&leaf));
    assert!(!joined_of(&block, &split, rect).contains(&leaf));
    // a leaf the output dropped is no piece at all; the piece over it still is
    let mut dropped = split.clone();
    dropped.tree[leaf as usize].parcel = None;
    let over = tree[leaf as usize].parent.expect("a parent");
    assert!(!pieces_of(&block, &dropped, rect).contains(&leaf));
    assert!(joined_of(&block, &dropped, rect).contains(&over));

    // the rectangle only: 110 x 70 m fits in the whole block and in nothing under it
    assert_eq!(joined_of(&block, &split, (110_000, 70_000)), vec![0]);
    assert!(joined_of(&block, &split, (121_000, 70_000)).is_empty());

    // the free mark only: a hole or a built parcel in a piece takes it out
    let node = above[above.len() / 2];
    let mut marked = split.clone();
    marked.tree[node as usize].free = false;
    let expect: Vec<u32> = above.iter().copied().filter(|&i| i != node).collect();
    assert_eq!(joined_of(&block, &marked, rect), expect);

    // the output's exact tests only: the whole block with one corner pushed a metre out of
    // the land still carries the rectangle at its other streets, and is refused
    let mut outside = split.clone();
    let corner = outside.tree[0]
        .polygon
        .iter()
        .position(|q| *q == [120_000, 80_000])
        .expect("the corner");
    outside.tree[0].polygon[corner] = [121_000, 80_000];
    assert!(rect_fits_node(
        &block,
        &outside.tree[0],
        rect,
        RectRule::Street,
        &mut TreeScratch::default()
    ));
    assert!(!node_is_sound(&block, &outside.tree[0]));
    assert_eq!(joined_of(&block, &outside, rect), above[1..].to_vec());
}

#[test]
fn no_taken_node_lies_under_or_over_a_joined_plot() {
    let profile = Profile::CITY;
    let rect = (profile.rect_width, profile.rect_depth);
    let plain = street_block(Vec::new());
    let split = box_split_tree(&plain, &profile);
    let tree = &split.tree;
    // a node one cut above two parcels, itself under the root's child
    let node = (0..tree.len() as u32)
        .find(|&i| {
            let n = &tree[i as usize];
            n.height == 1 && n.parent.is_some_and(|p| tree[p as usize].parent.is_some())
        })
        .expect("a node of height 1 two cuts down");
    let polygon_of = |i: u32| tree[i as usize].polygon.clone();
    let listed = |block: &Block, split: &BoxSplit| -> Vec<Vec<Point>> {
        joined_of(block, split, rect)
            .iter()
            .map(|&i| split.tree[i as usize].polygon.clone())
            .collect()
    };
    let before = listed(&plain, &split);
    assert!(before.contains(&polygon_of(node)));

    // a taken node under: one parcel of the node is built. The node and every piece over it
    // hold a built parcel and are no joined plots; every other joined plot stays
    let leaf = (0..tree.len() as u32)
        .find(|&i| tree[i as usize].parent == Some(node))
        .expect("a leaf under the node");
    let block = street_block(vec![BuiltParcel {
        polygon: polygon_of(leaf),
    }]);
    let again = box_split_tree(&block, &profile);
    let over_leaf: Vec<Vec<Point>> = (0..tree.len() as u32)
        .filter(|&i| is_under(tree, leaf, i))
        .map(polygon_of)
        .collect();
    assert!(over_leaf.contains(&polygon_of(node)) && over_leaf.contains(&polygon_of(0)));
    let expect: Vec<Vec<Point>> = before
        .iter()
        .filter(|p| !over_leaf.contains(p))
        .cloned()
        .collect();
    assert_eq!(listed(&block, &again), expect);

    // a taken node over: the node itself is built. The tree stops there: the node is a leaf
    // that is not free, nothing lies under it, and no piece over it is a joined plot
    let block = street_block(vec![BuiltParcel {
        polygon: polygon_of(node),
    }]);
    let again = box_split_tree(&block, &profile);
    let taken = again
        .tree
        .iter()
        .position(|n| n.polygon == polygon_of(node))
        .expect("the taken node");
    assert!(again.tree[taken].leaf && !again.tree[taken].free);
    assert!(again.tree.iter().all(|n| n.parent != Some(taken as u32)));
    let over_node: Vec<Vec<Point>> = (0..tree.len() as u32)
        .filter(|&i| i == node || is_under(tree, node, i))
        .map(polygon_of)
        .collect();
    let expect: Vec<Vec<Point>> = before
        .iter()
        .filter(|p| !over_node.contains(p))
        .cloned()
        .collect();
    assert_eq!(listed(&block, &again), expect);
    // and the parcels that were under it are gone from the free pieces
    let under: Vec<Vec<Point>> = (0..tree.len() as u32)
        .filter(|&i| is_under(tree, i, node))
        .map(polygon_of)
        .collect();
    assert!(
        pieces_of(&block, &again, rect)
            .iter()
            .all(|&i| !under.contains(&again.tree[i as usize].polygon))
    );
}

// ---------------------------------------------------------------------------------------------
// The box split's joined plots built (`docs/parcels.md` sections 9.2 and 13.4): every joined
// plot of every test block in turn.
// ---------------------------------------------------------------------------------------------

fn box_block_with(raw: &RawBlock, key: u64, built: &[BuiltParcel]) -> Block {
    let mut block = raw.to_block(key).expect("a valid block");
    block.built = built.to_vec();
    block
}

// The parcels of a split that do not lie under node `node`, in output order.
fn parcels_outside(split: &BoxSplit, node: u32) -> Vec<&Parcel> {
    let mut under = vec![false; split.parcels.len()];
    for (i, n) in split.tree.iter().enumerate() {
        if let Some(p) = n.parcel
            && (i as u32 == node || is_under(&split.tree, i as u32, node))
        {
            under[p as usize] = true;
        }
    }
    (0..split.parcels.len())
        .filter(|&p| !under[p])
        .map(|p| &split.parcels[p])
        .collect()
}

#[test]
fn every_joined_plot_built_ends_its_branch_and_moves_no_other_parcel() {
    // per profile: joined plots built, parcels outside them, blocks with a joined plot
    let per_block: Vec<(Vec<String>, [[u32; 3]; 3])> = test_blocks()
        .par_iter()
        .map(|tb| {
            let plain = tb.block().expect("a valid block");
            let mut faults = Vec::new();
            let mut counts = [[0u32; 3]; 3];
            for (k, tp) in BOX_PROFILES.into_iter().enumerate() {
                let profile = tp.profile();
                let split = box_split_tree(&plain, &profile);
                let rect = (profile.rect_width, profile.rect_depth);
                let joined = joined_of(&plain, &split, rect);
                counts[k][2] += !joined.is_empty() as u32;
                for node in joined {
                    let label = format!("{} {} node {node}", tb.name, tp.name());
                    let polygon = &split.tree[node as usize].polygon;
                    let plot = BuiltParcel {
                        polygon: polygon.clone(),
                    };
                    let block = box_block_with(&tb.raw, tb.key, std::slice::from_ref(&plot));
                    let again = box_split_tree(&block, &profile);
                    // every parcel outside the node is the parcel it was, in the same order,
                    // and nothing new appears
                    let others = parcels_outside(&split, node);
                    if others != again.parcels.iter().collect::<Vec<_>>() {
                        faults.push(format!("{label}: the other parcels changed"));
                    }
                    // the tree stops at the node: it is a leaf that is not free, nothing
                    // hangs under it, and it was met as a piece (no region was made)
                    let stops = again.tree.iter().enumerate().any(|(i, n)| {
                        n.polygon == *polygon
                            && n.leaf
                            && !n.free
                            && again.tree.iter().all(|c| c.parent != Some(i as u32))
                    });
                    if !stops || again.stats.built_leaves != 1 || again.stats.regions != 0 {
                        faults.push(format!("{label}: the tree does not stop at the node"));
                    }
                    let listed = with_built(again.parcels.clone(), block.built());
                    assert_eq!(listed[again.parcels.len()].polygon, *polygon);
                    if let Err(fault) = both_checks(&block, &profile, &listed) {
                        faults.push(format!("{label}: {fault}"));
                    }
                    counts[k][0] += 1;
                    counts[k][1] += others.len() as u32;
                }
            }
            (faults, counts)
        })
        .collect();
    let faults: Vec<&String> = per_block.iter().flat_map(|b| &b.0).collect();
    assert!(faults.is_empty(), "{} faults: {faults:#?}", faults.len());
    let mut total = [[0u32; 3]; 3];
    for (_, c) in &per_block {
        for k in 0..3 {
            for j in 0..3 {
                total[k][j] += c[k][j];
            }
        }
    }
    assert_eq!(total, BUILT_NODE_COUNTS);
}

/// Per box profile (city, industry, shops) over the 299 test blocks: joined plots for the
/// profile's own rectangle, each built in turn; the parcels outside them, summed over those
/// cuts, every one unchanged; blocks with a joined plot.
const BUILT_NODE_COUNTS: [[u32; 3]; 3] =
    [[1_415, 8_600, 263], [1_214, 7_328, 250], [963, 4_810, 226]];

// ---------------------------------------------------------------------------------------------
// The picking rule (`docs/parcels.md` section 10.1): a stable hash.
// ---------------------------------------------------------------------------------------------

#[test]
fn the_rule_takes_the_smallest_piece_large_enough_and_parts_ties_by_hash() {
    let piece = |twice_area: i128, key: u64| Candidate { twice_area, key };
    // the wanted area is 1,000 m2: a piece needs 800 m2, to the square millimetre
    let request = PlotRequest {
        rect_width: 20_000,
        rect_depth: 20_000,
        area: 1_000_000_000,
        key: 5,
        rule: RectRule::Street,
    };
    let enough = 2 * 800_000_000;
    assert_eq!(pick_plot(&request, [piece(enough - 1, 1)]), None);
    assert_eq!(pick_plot(&request, [piece(enough, 1)]), Some(0));
    assert_eq!(pick_plot(&request, []), None);
    // the smallest of those that are large enough, wherever it stands in the list
    let list = [
        piece(enough + 50, 1),
        piece(enough - 2, 2),
        piece(enough + 7, 3),
        piece(enough + 9, 4),
    ];
    assert_eq!(pick_plot(&request, list), Some(2));
    // equal areas: the smaller `mix(piece key ^ mix(request key))`
    let ties = [piece(enough, 11), piece(enough, 12), piece(enough, 13)];
    let by_hash = |key: u64| {
        let salt = mix(key);
        (0..3)
            .min_by_key(|&i| mix(ties[i].key ^ salt))
            .expect("three pieces")
    };
    let mut picked = [false; 3];
    for key in 0..64 {
        let request = PlotRequest { key, ..request };
        let got = pick_plot(&request, ties).expect("a pick");
        assert_eq!(got, by_hash(key));
        // the same request, the same pick
        assert_eq!(pick_plot(&request, ties), Some(got));
        picked[got] = true;
    }
    // another request key may take another of the equal pieces
    assert_eq!(picked, [true; 3]);
    // equal areas and equal keys: the first in the list
    assert_eq!(
        pick_plot(&request, [piece(enough, 9), piece(enough, 9)]),
        Some(0)
    );
    // a request for a rectangle alone asks for the rectangle's area
    let plain = PlotRequest::for_rect(20_000, 30_000, 1);
    assert_eq!(plain.area, 600_000_000);
}

/// Round NP2 (O6): a request asks a node its placement's fit (`PlotRequest::rule`). Asked
/// along one street (`RectRule::OneStreet`, a generated plot's `rect_fit_room`), the pick is
/// the first piece of the street fit's order (`rect_fit`) that the placement's fit holds: a node
/// that passes `rect_fit` and fails `rect_fit_room` (a frontage run round a street corner) is
/// not picked, and the next is. Such nodes occur on the test blocks.
#[test]
fn a_node_the_placements_fit_refuses_is_not_picked_and_the_next_is() {
    let parted: usize = test_blocks()
        .par_iter()
        .map(|tb| {
            let block = tb.block().expect("a valid block");
            let (mut scratch, mut pieces) = (TreeScratch::default(), Vec::new());
            let mut parted = 0;
            for tp in BOX_PROFILES {
                let split = box_split_tree(&block, &tp.profile());
                for street in requests_for(tb.key, &TREE_RECTS) {
                    let rect = (street.rect_width, street.rect_depth);
                    let room = PlotRequest {
                        rule: RectRule::OneStreet,
                        ..street
                    };
                    let picked = pick_node(&block, &split, &room, &mut scratch, &mut pieces);
                    // the street fit's order, struck as the rule strikes, until a node the
                    // placement's fit holds
                    let mut left: Vec<u32> = (0..split.tree.len() as u32)
                        .filter(|&i| {
                            let node = &split.tree[i as usize];
                            is_free_piece(node)
                                && rect_fits_node(&block, node, rect, RectRule::Street, &mut scratch)
                        })
                        .collect();
                    let mut passed_over = false;
                    let want = loop {
                        let candidates = left.iter().map(|&i| {
                            let node = &split.tree[i as usize];
                            Candidate {
                                twice_area: twice_area(&node.polygon),
                                key: node.key,
                            }
                        });
                        let Some(at) = pick_plot(&street, candidates) else {
                            break None;
                        };
                        let i = left.remove(at);
                        let node = &split.tree[i as usize];
                        if node.height > 0 && !node_is_sound(&block, node) {
                            continue;
                        }
                        if rect_fits_node(&block, node, rect, RectRule::OneStreet, &mut scratch) {
                            break Some(i);
                        }
                        passed_over = true;
                    };
                    assert_eq!(picked, want, "{} {:?}", tb.name, street);
                    parted += usize::from(passed_over);
                }
            }
            parted
        })
        .sum();
    assert!(parted > 0, "no node the street fit holds and the placement's fit refuses");
}

#[test]
fn equal_pieces_of_a_tree_go_to_different_requests() {
    // a 100 x 40 m block on one street, cut by hand into two equal parcels
    let block = Block::new(&BlockInput {
        corners: Vec::new(),
        key: 3,
        outline: vec![[0, 0], [100_000, 0], [100_000, 40_000], [0, 40_000]],
        edge_kind: vec![
            EdgeKind::Street,
            EdgeKind::Land,
            EdgeKind::Land,
            EdgeKind::Land,
        ],
        edge_side: vec![0, NO_SIDE, NO_SIDE, NO_SIDE],
        sides: vec![street_side(40)],
        built: Vec::new(),
    })
    .expect("a valid block");
    let half = |x0: i64| {
        vec![
            [x0, 0],
            [x0 + 50_000, 0],
            [x0 + 50_000, 40_000],
            [x0, 40_000],
        ]
    };
    let node = |parent, key, polygon: Vec<Point>, parcel: Option<u32>| TreeNode {
        parent,
        key,
        polygon,
        leaf: parcel.is_some(),
        free: true,
        height: parcel.is_none() as u32,
        parcel,
    };
    let parcel = |polygon: Vec<Point>| Parcel {
        anchor: polygon[0],
        polygon,
        kind: ParcelKind::Box,
        front_start: 0,
        front_end: 50_000,
        pieces: 1,
    };
    let split = BoxSplit {
        parcels: vec![parcel(half(0)), parcel(half(50_000))],
        tree: vec![
            node(None, 70, block.outline().to_vec(), None),
            node(Some(0), 71, half(0), Some(0)),
            node(Some(0), 72, half(50_000), Some(1)),
        ],
        ..BoxSplit::default()
    };
    let pick = |request: &PlotRequest| {
        pick_node(
            &block,
            &split,
            request,
            &mut TreeScratch::default(),
            &mut Vec::new(),
        )
    };
    // 30 x 20 m fits in both halves: they tie on area, and the request's key decides
    let mut picked = [0u32; 3];
    for key in 0..64 {
        let node = pick(&PlotRequest::for_rect(30_000, 20_000, key)).expect("a pick");
        picked[node as usize] += 1;
    }
    assert!(
        picked[0] == 0 && picked[1] > 0 && picked[2] > 0,
        "{picked:?}"
    );
    // 60 x 20 m fits in neither half: the joined plot, whatever the key
    for key in 0..8 {
        assert_eq!(pick(&PlotRequest::for_rect(60_000, 20_000, key)), Some(0));
    }
    // a wanted area of 2,600 m2 passes over the halves of 2,000 m2 (2,080 m2 is needed)
    let large = PlotRequest {
        area: 2_600_000_000,
        ..PlotRequest::for_rect(30_000, 20_000, 1)
    };
    assert_eq!(pick(&large), Some(0));
    // and nothing is large enough for 5,100 m2 (the block has 4,000 m2; 4,080 m2 is needed)
    let too_large = PlotRequest {
        area: 5_100_000_000,
        ..large
    };
    assert_eq!(pick(&too_large), None);
}

// The requests of the determinism test for one block: a few rectangles, areas and keys made
// from the block's key.
fn requests_for(key: u64, rects: &[(i64, i64)]) -> Vec<PlotRequest> {
    (0..3u64)
        .map(|k| {
            let h = mix(key ^ mix(0x9A11 + k));
            let (w, d) = rects[(h % rects.len() as u64) as usize];
            PlotRequest {
                rect_width: w,
                rect_depth: d,
                // one to three times the rectangle's area, in halves
                area: w * d * (2 + (h >> 8) as i64 % 5) / 2,
                key: h >> 16,
                rule: RectRule::Street,
            }
        })
        .collect()
}

// What the requests of a block pick from its tree, for each box profile: node and polygon.
fn box_picks(raw: &RawBlock, key: u64) -> Vec<Option<(u32, Vec<Point>)>> {
    let block = raw.to_block(key).expect("a valid block");
    let mut scratch = TreeScratch::default();
    let mut pieces = Vec::new();
    let mut out = Vec::new();
    for tp in BOX_PROFILES {
        let split = box_split_tree(&block, &tp.profile());
        for request in requests_for(key, &TREE_RECTS) {
            let node = pick_node(&block, &split, &request, &mut scratch, &mut pieces);
            out.push(node.map(|i| (i, split.tree[i as usize].polygon.clone())));
        }
    }
    out
}

/// The rectangles the strips' picks are tried with: the houses' own, two between, and the
/// research's two row-house rectangles.
const STRIP_RECTS: [(i64, i64); 5] = [
    (HOUSES.rect_width, HOUSES.rect_depth),
    (25_000, 20_000),
    (32_000, 22_000),
    (40_000, 24_000),
    (45_000, 24_000),
];

// What the requests of a block pick from its strips: the plot and its polygon.
fn strip_picks(raw: &RawBlock, key: u64) -> Vec<Option<(StripPlot, Vec<Point>)>> {
    let block = houses_block(raw, key);
    let parcels = strips(&block, &HOUSES);
    requests_for(key, &STRIP_RECTS)
        .iter()
        .map(|request| {
            let sites = strip_sites(
                &block,
                &HOUSES,
                &parcels,
                request.rect_width,
                request.rect_depth,
            );
            pick_strip_plot(&block, &parcels, &sites, request).map(|plot| {
                let polygon = match plot {
                    StripPlot::Parcel(i) => parcels[i as usize].polygon.clone(),
                    StripPlot::Group(g) => sites.groups[g as usize].polygon.clone(),
                };
                (plot, polygon)
            })
        })
        .collect()
}

#[test]
fn a_pick_does_not_depend_on_order_threads_or_how_the_outline_is_written() {
    let blocks = test_blocks();
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(4)
        .build()
        .expect("a thread pool");
    let picks = |raw: &RawBlock, key: u64| (box_picks(raw, key), strip_picks(raw, key));
    let want: Vec<_> = blocks.iter().map(|tb| picks(&tb.raw, tb.key)).collect();
    // the picks are worth comparing: plots were found, parcels and joined ones, and some
    // requests found none
    let (mut found, mut none, mut groups) = (0, 0, 0);
    for (boxes, rows) in &want {
        found += boxes.iter().flatten().count() + rows.iter().flatten().count();
        none += boxes.iter().filter(|p| p.is_none()).count();
        none += rows.iter().filter(|p| p.is_none()).count();
        groups += rows
            .iter()
            .flatten()
            .filter(|p| matches!(p.0, StripPlot::Group(_)))
            .count();
    }
    assert!(
        found > 1_500 && none > 250 && groups > 100,
        "{found} {none} {groups}"
    );
    // once more, one block after another (every third block)
    for (tb, want) in blocks.iter().zip(&want).step_by(3) {
        assert!(picks(&tb.raw, tb.key) == *want, "{}", tb.name);
    }
    // on four threads, and on four threads in reverse order
    let threaded: Vec<_> =
        pool.install(|| blocks.par_iter().map(|tb| picks(&tb.raw, tb.key)).collect());
    assert!(threaded == want);
    let mut reversed: Vec<_> = pool.install(|| {
        blocks
            .par_iter()
            .rev()
            .map(|tb| picks(&tb.raw, tb.key))
            .collect()
    });
    reversed.reverse();
    assert!(reversed == want);
    // the outline rotated, reversed and relabelled
    for (rot, reverse, salt) in [(1, false, 3), (usize::MAX, true, 11), (7, true, 5)] {
        let scrambled: Vec<_> = pool.install(|| {
            blocks
                .par_iter()
                .map(|tb| {
                    let rot = if rot == usize::MAX {
                        tb.raw.outline.len() / 2
                    } else {
                        rot
                    };
                    let raw = rewritten(&tb.raw, rot, reverse, salt);
                    picks(&raw, tb.key)
                })
                .collect()
        });
        assert!(scrambled == want, "rot {rot} reverse {reverse}");
    }
}

// ---------------------------------------------------------------------------------------------
// Generated blocks (`docs/parcels.md` section 13, item 3): requests arrive one after another,
// each picked plot is built and the block cut again, every cut through both checks.
// ---------------------------------------------------------------------------------------------

/// How many requests arrive at one generated block.
const SWEEP_REQUESTS: u64 = 12;

/// Counts of a sweep over generated cases with picked plots built.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct JoinSweep {
    cases: u64,
    // cases the generator gave up on (the outline was not simple)
    skipped: u64,
    // requests made; those that found a single parcel, a joined plot, nothing
    requests: u64,
    took_parcel: u64,
    took_joined: u64,
    turned_away: u64,
    // of the joined plots: more than one cut above the leaves (box split), three parcels
    // (strips)
    took_large: u64,
    // cuts made (the free cut and one after each plot built), and their free parcels
    cuts: u64,
    parcels: u64,
    // cuts in which the kernel's checker found a fault (two built plots sharing area
    // included), and in which the separate check did
    checker_faults: u64,
    slab_faults: u64,
    // cuts after which a parcel outside the built plot was no longer there, and how many
    // such parcels
    cuts_with_a_change: u64,
    parcels_changed: u64,
    // cases that ended with no free parcel left
    filled: u64,
    // box split, over every tree of the sweep: free pieces above leaf height in which the
    // profile's own rectangle fits, and those of them the output's exact tests refuse
    joined_pieces: u64,
    unsound: u64,
}

impl JoinSweep {
    fn add(mut self, o: JoinSweep) -> JoinSweep {
        self.cases += o.cases;
        self.skipped += o.skipped;
        self.requests += o.requests;
        self.took_parcel += o.took_parcel;
        self.took_joined += o.took_joined;
        self.turned_away += o.turned_away;
        self.took_large += o.took_large;
        self.cuts += o.cuts;
        self.parcels += o.parcels;
        self.checker_faults += o.checker_faults;
        self.slab_faults += o.slab_faults;
        self.cuts_with_a_change += o.cuts_with_a_change;
        self.parcels_changed += o.parcels_changed;
        self.filled += o.filled;
        self.joined_pieces += o.joined_pieces;
        self.unsound += o.unsound;
        self
    }

    // One cut through both checks: the free parcels with the built plots listed after them.
    fn check(&mut self, block: &Block, profile: &Profile, free: &[Parcel]) {
        let listed = with_built(free.to_vec(), block.built());
        let v = check_parcels(block, profile, &listed);
        let s = slab_check::check_block(block.outline(), listed.iter().map(|p| &p.polygon[..]));
        self.cuts += 1;
        self.parcels += free.len() as u64;
        self.checker_faults += (v.total() > 0 || v.built_pairs > 0) as u64;
        self.slab_faults += !s.is_clean() as u64;
    }

    fn faults(&self) -> (u64, u64) {
        (self.checker_faults, self.slab_faults)
    }

    // The pieces above leaf height of one tree, and how many the output's exact tests refuse.
    fn count_joined(&mut self, block: &Block, profile: &Profile, split: &BoxSplit) {
        let mut scratch = TreeScratch::default();
        for node in &split.tree {
            if node.height > 0
                && is_free_piece(node)
                && rect_fits_node(
                    block,
                    node,
                    (profile.rect_width, profile.rect_depth),
                    RectRule::Street,
                    &mut scratch,
                )
            {
                self.joined_pieces += 1;
                self.unsound += !node_is_sound(block, node) as u64;
            }
        }
    }
}

// Request `k` of a generated case: a rectangle of the list, one to three times its area, a key.
fn sweep_request(seed: u64, case: u64, k: u64, rects: &[(i64, i64)]) -> PlotRequest {
    let h = mix(mix(seed ^ mix(case)) ^ mix(0x9A11 + k));
    let (w, d) = rects[(h % rects.len() as u64) as usize];
    PlotRequest {
        rect_width: w,
        rect_depth: d,
        area: w * d * (2 + (h >> 8) as i64 % 5) / 2,
        key: h >> 16,
        rule: RectRule::Street,
    }
}

// One generated block cut by the box split; then requests arrive, and each picked piece of
// the tree is built and the block cut again.
fn box_sweep_case(seed: u64, case: u64, profile: &Profile) -> JoinSweep {
    let mut t = JoinSweep {
        cases: 1,
        ..JoinSweep::default()
    };
    let mut r = Rng::for_case(seed, case);
    let Some(raw) = generated_block(&mut r) else {
        t.skipped = 1;
        return t;
    };
    let mut block = box_block_with(&raw, generated_key(), &[]);
    let mut split = box_split_tree(&block, profile);
    t.check(&block, profile, &split.parcels);
    t.count_joined(&block, profile, &split);
    let mut scratch = TreeScratch::default();
    let mut pieces = Vec::new();
    for k in 0..SWEEP_REQUESTS {
        if split.parcels.is_empty() {
            t.filled += 1;
            break;
        }
        let request = sweep_request(seed, case, k, &TREE_RECTS);
        t.requests += 1;
        let Some(node) = pick_node(&block, &split, &request, &mut scratch, &mut pieces) else {
            t.turned_away += 1;
            continue;
        };
        let height = split.tree[node as usize].height;
        t.took_parcel += (height == 0) as u64;
        t.took_joined += (height > 0) as u64;
        t.took_large += (height > 1) as u64;
        block.built.push(BuiltParcel {
            polygon: split.tree[node as usize].polygon.clone(),
        });
        let again = box_split_tree(&block, profile);
        t.check(&block, profile, &again.parcels);
        t.count_joined(&block, profile, &again);
        let gone = parcels_outside(&split, node)
            .iter()
            .filter(|p| !again.parcels.contains(p))
            .count() as u64;
        t.cuts_with_a_change += (gone > 0) as u64;
        t.parcels_changed += gone;
        split = again;
    }
    t
}

// The same for the strips: each picked parcel or group is built and the block cut again
// under section 9.1.
fn strip_sweep_case(seed: u64, case: u64) -> JoinSweep {
    let mut t = JoinSweep {
        cases: 1,
        ..JoinSweep::default()
    };
    let mut r = Rng::for_case(seed, case);
    let Some(raw) = generated_block(&mut r) else {
        t.skipped = 1;
        return t;
    };
    let mut block = houses_block(&raw, generated_key());
    let mut free = strips(&block, &HOUSES);
    t.check(&block, &HOUSES, &free);
    for k in 0..SWEEP_REQUESTS {
        if free.is_empty() {
            t.filled += 1;
            break;
        }
        let request = sweep_request(seed, case, k, &STRIP_RECTS);
        t.requests += 1;
        let sites = strip_sites(
            &block,
            &HOUSES,
            &free,
            request.rect_width,
            request.rect_depth,
        );
        let Some(plot) = pick_strip_plot(&block, &free, &sites, &request) else {
            t.turned_away += 1;
            continue;
        };
        let (polygon, members): (Vec<Point>, &[u32]) = match plot {
            StripPlot::Parcel(i) => {
                t.took_parcel += 1;
                (free[i as usize].polygon.clone(), &[i][..])
            }
            StripPlot::Group(g) => {
                let g = &sites.groups[g as usize];
                t.took_joined += 1;
                t.took_large += (g.count == 3) as u64;
                (g.polygon.clone(), g.members())
            }
        };
        block.built.push(BuiltParcel { polygon });
        let after = strips(&block, &HOUSES);
        t.check(&block, &HOUSES, &after);
        let gone = (0..free.len() as u32)
            .filter(|i| !members.contains(i) && !after.contains(&free[*i as usize]))
            .count() as u64;
        t.cuts_with_a_change += (gone > 0) as u64;
        t.parcels_changed += gone;
        free = after;
    }
    t
}

fn box_sweep(seed: u64, cases: u64, profile: &Profile) -> JoinSweep {
    (0..cases)
        .into_par_iter()
        .map(|case| box_sweep_case(seed, case, profile))
        .reduce(JoinSweep::default, JoinSweep::add)
}

fn strip_sweep(seed: u64, cases: u64) -> JoinSweep {
    (0..cases)
        .into_par_iter()
        .map(|case| strip_sweep_case(seed, case))
        .reduce(JoinSweep::default, JoinSweep::add)
}

#[test]
fn generated_blocks_pass_both_checks_with_picked_plots_built() {
    let mut boxes = JoinSweep::default();
    for (k, tp) in BOX_PROFILES.into_iter().enumerate() {
        boxes = boxes.add(box_sweep(501 + k as u64, 24, &tp.profile()));
    }
    assert_eq!(boxes.faults(), (0, 0), "{boxes:?}");
    assert_eq!(boxes.cases, 72);
    // plots were found, single parcels and joined ones, and some requests were turned away
    assert!(
        boxes.took_parcel > 200 && boxes.took_joined > 30 && boxes.turned_away > 50,
        "{boxes:?}"
    );
    // every built plot was a piece of the tree: nothing else moved
    assert_eq!(boxes.parcels_changed, 0, "{boxes:?}");

    let rows = strip_sweep(511, 16);
    assert_eq!(rows.faults(), (0, 0), "{rows:?}");
    assert_eq!(rows.cases, 16);
    assert!(
        rows.took_parcel > 30 && rows.took_joined > 40 && rows.took_large > 5,
        "{rows:?}"
    );
}

/// The full sweep of the box split: 40,000 cases for each of the three profiles (seeds 521 to
/// 523). Recorded 2026-12-06 in `docs/parcels.md` section 13.4.
#[test]
#[ignore = "long sweep (minutes in release); run by hand when the joined plots change"]
fn generated_sweep_full_box() {
    let mut boxes = JoinSweep::default();
    for (k, tp) in BOX_PROFILES.into_iter().enumerate() {
        let one = box_sweep(521 + k as u64, 40_000, &tp.profile());
        eprintln!("box split, {}: {one:?}", tp.name());
        boxes = boxes.add(one);
    }
    eprintln!("box split: {boxes:?}");
    assert_eq!(boxes.faults(), (0, 0), "{boxes:?}");
    assert_eq!(boxes, SWEEP_FULL_BOX);
}

/// The full sweep of the strips: 100,000 cases (seed 531). Recorded 2026-12-06 in
/// `docs/parcels.md` section 13.4.
#[test]
#[ignore = "long sweep (minutes in release); run by hand when the joined plots change"]
fn generated_sweep_full_strips() {
    let rows = strip_sweep(531, 100_000);
    eprintln!("strips: {rows:?}");
    assert_eq!(rows.faults(), (0, 0), "{rows:?}");
    assert_eq!(rows, SWEEP_FULL_STRIPS);
}

/// The box split's full sweep, as recorded.
const SWEEP_FULL_BOX: JoinSweep = JoinSweep {
    cases: 120_000,
    skipped: 1_089,
    requests: 761_628,
    took_parcel: 535_724,
    took_joined: 85_308,
    turned_away: 140_596,
    took_large: 18_576,
    cuts: 739_943,
    parcels: 7_266_997,
    checker_faults: 0,
    slab_faults: 0,
    cuts_with_a_change: 0,
    parcels_changed: 0,
    filled: 83_357,
    joined_pieces: 4_211_299,
    unsound: 0,
};

/// The strips' full sweep, as recorded: on the houses' rectangle of 18 x 22 m since round P7c
/// (2026-12-09; the counts of 14 x 18 m were 734,402 cuts and 15,305,811 parcels).
const SWEEP_FULL_STRIPS: JoinSweep = JoinSweep {
    cases: 100_000,
    skipped: 871,
    requests: 839_870,
    took_parcel: 352_532,
    took_joined: 253_430,
    turned_away: 233_908,
    took_large: 16_847,
    cuts: 705_091,
    parcels: 14_048_410,
    checker_faults: 0,
    slab_faults: 0,
    cuts_with_a_change: 0,
    parcels_changed: 0,
    filled: 43_405,
    joined_pieces: 0,
    unsound: 0,
};

/// Round P80-L4 (`PARCEL-80`, rule 4 of design P80-D): a live outer street corner parts its leg
/// at the corner point, so the two parcels that share the fan never join round the corner. The
/// right angle of the design's fixtures, cut by the strips; the same parcels on the block with no
/// mark are on one leg.
#[test]
fn no_group_runs_round_a_mark() {
    use crate::simulation::parcels::corner_cut::fixtures::{S, wrap};
    use crate::simulation::parcels::land_use::LandUse;
    use crate::simulation::parcels::strips::{legs, strips};
    use crate::simulation::parcels::strips::fixtures::fan_pieces;
    let houses = LandUse::ResidentialLow.profile_in_force();
    let (mut input, roundings) = wrap(&[(140.0, S), (140.0, S)], &[90.0], false);
    let plain = Block::new(&input).expect("a valid block");
    input.corners = roundings;
    let marked = Block::new(&input).expect("a valid block");
    let parcels = strips(&marked, &houses);
    let [[a, b]] = fan_pieces(&marked, &parcels, &houses)[..] else {
        panic!("one live mark");
    };
    // the leg is parted once inside the rounding, and not on the block with no mark: the
    // edges from the one before the rounding to the one after it, in outline order
    let n = marked.outline().len();
    let [f, l] = marked.corners()[0].map(|v| v as usize);
    let run: Vec<usize> = (0..=(l + n - f) % n + 1).map(|k| (f + n - 1 + k) % n).collect();
    let (with, without) = (legs(&marked, &houses), legs(&plain, &houses));
    let parted = |legs: &[i32]| run.windows(2).filter(|w| legs[w[0]] != legs[w[1]]).count();
    assert_eq!((parted(&with), parted(&without)), (1, 0));
    assert!(run.iter().all(|&e| with[e] >= 0 && without[e] >= 0), "no bend edge");
    // no group holds both pieces at the corner, for any rectangle the two could hold together
    let joined_round = |block: &Block, w: i64, d: i64| {
        (strip_sites(block, &houses, &parcels, w, d).groups.iter())
            .any(|g| g.members().contains(&(a as u32)) && g.members().contains(&(b as u32)))
    };
    let mut on_one_leg = Vec::new();
    for w in [20_000, 30_000, 40_000, 50_000] {
        for d in [20_000, 30_000] {
            assert!(!joined_round(&marked, w, d), "a group runs round the mark at {w} x {d}");
            on_one_leg.push(joined_round(&plain, w, d));
        }
    }
    // with no mark the same two parcels lie on one leg and join round the corner for a
    // rectangle of 50 m: the mark is what keeps them apart
    assert_eq!(on_one_leg, [false, false, false, false, false, false, true, true]);
}
