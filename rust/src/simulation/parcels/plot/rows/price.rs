// SPDX-License-Identifier: GPL-3.0-or-later

//! What the row-house recipe costs in parcels (`PARCEL-13` round P13r1, `docs/parcels.md`
//! section 21.4a): on the kernel's test blocks and the benchmark city's blocks, cut with the
//! houses' profile in force (residential medium shares it, section 5), how many free parcels
//! hold each row house's recipe rectangle alone (`plot_row_on`) and its authored need, how many
//! of the strips' joined plots (section 10.2) hold each and how many stand at once, and the
//! joined plots of the design's other candidates' rectangles. An ignored record on the Kuopio
//! pack (read where it is: `PLOT_PACK` names the pack folder, whose models give the boxes), run
//! once. Test support only.

use super::super::super::blocks::split_input;
use super::super::super::check::frontage_flags;
use super::super::super::fixtures::test_blocks;
use super::super::super::hash::point_key;
use super::super::super::joined::strip_sites;
use super::super::super::land_use::ProfileName;
use super::super::super::place::Plot;
use super::super::super::place::fixtures::check_site;
use super::super::super::price_list_fixtures::city_blocks;
use super::super::super::rect::{RectScratch, rect_fit};
use super::super::super::split_block;
use super::super::super::types::{Block, ParcelKind, Point, Profile};
use super::super::DriveSide;
use super::{RowInputs, RowLayout, plot_row_on};
use crate::assets::AssetRegistry;
use crate::assets::asset::PlotNeed;
use crate::assets::authoring::glb_bounds::glb_bounds;
use crate::assets::scanner::scan_pack;
use rayon::prelude::*;
use std::path::Path;

// A row house of the pack as the record reads it: its id, inputs and authored need.
struct PackRow {
    id: String,
    inputs: RowInputs,
    authored: PlotNeed,
}

// The residential-medium buildings of the pack at `PLOT_PACK`, sorted by id, each part's
// imported bounds read from its first level of detail, as the game's bridge sets them.
fn pack_rows() -> Vec<PackRow> {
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
    let mut rows: Vec<PackRow> = registry
        .buildings_for_zone_density(crate::assets::ZoneClass::Residential, "medium")
        .iter()
        .map(|id| {
            let entry = registry.get(id).expect("a registered asset");
            PackRow {
                id: id.clone(),
                inputs: RowInputs::read(entry).unwrap_or_else(|r| panic!("{id}: {r:?}")),
                authored: entry.plot_need().expect("a need"),
            }
        })
        .collect();
    rows.sort_by(|a, b| a.id.cmp(&b.id));
    rows
}

// The design's candidates other than the one built (21.4a, "The design"), `W x D` in
// millimetres from the row's inputs and its court (`c` columns beside one aisle, `Wc` wide, `Dc`
// deep), each with 2 m of land beyond its paving and behind the box:
// - (a1) the court flush beside the row's end, the row at the least front gap of 6 m: `W = 2,000
//   + w + Wc + 2,000`, `D = max(6,000 + d + 2,000, Dc + 2,000)`;
// - (a2, K = 3 m) the recipe built with the house recipe's rear gap of 3 m: `D` 1,000 more;
// - (a2, the shop's court) the recipe built with the shop recipe's court rule, `c = ceil(m / 5)`
//   columns: `D = Dc' + d + 2,000` (`W` unchanged: both rows are wider than either court);
// - (b) a place before each dwelling off one lane along the front, the lane on the car's approach
//   line 2.5 m in, the places from 5 m to 10 m, 1.25 m of front room: `W = w + 4,000`, `D =
//   11,250 + d + 2,000`;
// - (c) a court behind the row reached by a 6 m lane past its end: `W = w + 10,000`, `D = 6,000 +
//   d + 6,000 + 5,000 + 2,000`.
const CANDIDATES: usize = 5;

fn candidates(row: &RowInputs) -> [(&'static str, i64, i64); CANDIDATES] {
    let (w, d) = (row.box_hi[0] - row.box_lo[0], row.box_hi[1] - row.box_lo[1]);
    let (_, _, court_w, court_d) = row.court();
    let (rw, rd) = row.recipe_size();
    let (c, r) = super::super::court::court_size(row.places);
    let shop_d = super::super::court::court_extent(c, r).1;
    [
        ("a1", 4_000 + w + court_w, (8_000 + d).max(court_d + 2_000)),
        ("a2_rear_3m", rw, rd + 1_000),
        ("a2_shop_court", rw, shop_d + d + 2_000),
        ("b", 4_000 + w, 13_250 + d),
        ("c", 10_000 + w, 19_000 + d),
    ]
}

// One list's counts, per row house: free parcels holding its recipe rectangle alone and its
// authored need alone; the strips' valid joined plots for the recipe, those the recipe places
// (`plot_row_on` on the union), a set of them built at once, and the plots at once (alone, plus
// the chosen groups that hold no parcel taken alone); the same joined counts for the authored
// need; and per candidate rectangle its valid groups and a set at once.
#[derive(Clone, Debug, Default)]
struct Price {
    parcels: u64,
    recipe: Vec<u64>,
    authored: Vec<u64>,
    joined: Vec<u64>,
    joined_placed: Vec<u64>,
    joined_at_once: Vec<u64>,
    at_once: Vec<u64>,
    authored_joined: Vec<u64>,
    authored_at_once: Vec<u64>,
    candidate_joined: Vec<u64>,
    candidate_at_once: Vec<u64>,
}

impl Price {
    fn new(rows: usize) -> Price {
        let v = vec![0; rows];
        Price {
            recipe: v.clone(),
            authored: v.clone(),
            joined: v.clone(),
            joined_placed: v.clone(),
            joined_at_once: v.clone(),
            at_once: v.clone(),
            authored_joined: v.clone(),
            authored_at_once: v,
            candidate_joined: vec![0; CANDIDATES * rows],
            candidate_at_once: vec![0; CANDIDATES * rows],
            ..Price::default()
        }
    }

    fn add(mut self, o: Price) -> Price {
        if self.recipe.is_empty() {
            return o;
        }
        self.parcels += o.parcels;
        for (a, b) in [
            (&mut self.recipe, &o.recipe),
            (&mut self.authored, &o.authored),
            (&mut self.joined, &o.joined),
            (&mut self.joined_placed, &o.joined_placed),
            (&mut self.joined_at_once, &o.joined_at_once),
            (&mut self.at_once, &o.at_once),
            (&mut self.authored_joined, &o.authored_joined),
            (&mut self.authored_at_once, &o.authored_at_once),
            (&mut self.candidate_joined, &o.candidate_joined),
            (&mut self.candidate_at_once, &o.candidate_at_once),
        ] {
            for (x, y) in a.iter_mut().zip(b) {
                *x += y;
            }
        }
        self
    }
}

// The reused buffers of one block's count: no allocation per parcel once grown.
#[derive(Default)]
struct Buffers {
    flags: Vec<bool>,
    scratch: RectScratch,
    taken: Vec<bool>,
}

// One block cut by the houses' strips, the block's origin `origin`. Per parcel: one
// `plot_row_on` and one `rect_fit` a row house into the reused buffers; per block the strips'
// joined plots (their lists are the outputs).
fn price_block(block: &Block, origin: Point, profile: &Profile, rows: &[PackRow]) -> Price {
    let parcels = split_block(block, profile);
    let mut price = Price::new(rows.len());
    let mut buf = Buffers::default();
    buf.taken.resize(parcels.len() * rows.len(), false);
    for (i, p) in parcels.iter().enumerate() {
        if p.kind == ParcelKind::Built {
            continue;
        }
        price.parcels += 1;
        frontage_flags(block, &p.polygon, &mut buf.flags);
        let plot = Plot {
            origin,
            polygon: &p.polygon,
            front: &buf.flags,
        };
        let key = point_key(p.polygon[0]);
        for (h, row) in rows.iter().enumerate() {
            if plot_row_on(&plot, key, 0, &row.inputs, &mut buf.scratch).is_ok() {
                price.recipe[h] += 1;
                buf.taken[h * parcels.len() + i] = true;
            }
            let need = &row.authored;
            let fits = rect_fit(
                &p.polygon,
                &buf.flags,
                need.width,
                need.depth,
                &mut buf.scratch,
            );
            price.authored[h] += u64::from(fits.is_some());
        }
    }
    for (h, row) in rows.iter().enumerate() {
        let (w, d) = row.inputs.recipe_size();
        let sites = strip_sites(block, profile, &parcels, w, d);
        price.joined[h] += sites.groups.len() as u64;
        price.joined_at_once[h] += sites.chosen.len() as u64;
        for group in &sites.groups {
            frontage_flags(block, &group.polygon, &mut buf.flags);
            let plot = Plot {
                origin,
                polygon: &group.polygon,
                front: &buf.flags,
            };
            let key = point_key(group.polygon[0]);
            let placed = plot_row_on(&plot, key, 0, &row.inputs, &mut buf.scratch).is_ok();
            price.joined_placed[h] += u64::from(placed);
        }
        let taken = &buf.taken[h * parcels.len()..(h + 1) * parcels.len()];
        let free = (sites.chosen.iter())
            .filter(|&&c| (sites.groups[c as usize].members().iter()).all(|&m| !taken[m as usize]))
            .count();
        price.at_once[h] += price.recipe[h] + free as u64;
        let need = &row.authored;
        let sites = strip_sites(block, profile, &parcels, need.width, need.depth);
        price.authored_joined[h] += sites.groups.len() as u64;
        price.authored_at_once[h] += sites.chosen.len() as u64;
        for (k, (_, w, d)) in candidates(&row.inputs).into_iter().enumerate() {
            let sites = strip_sites(block, profile, &parcels, w, d);
            price.candidate_joined[CANDIDATES * h + k] += sites.groups.len() as u64;
            price.candidate_at_once[CANDIDATES * h + k] += sites.chosen.len() as u64;
        }
    }
    price
}

// Every layout placed on a free parcel or a joined plot checked (`check_site`): `R` inside the
// plot, every surface corner, anchor and way point inside it through the engine's pose. Returns
// (placed, failed). Allocates; a check, not the record.
fn check_block(block: &Block, origin: Point, profile: &Profile, rows: &[PackRow]) -> (u64, u64) {
    let parcels = split_block(block, profile);
    let (mut flags, mut scratch) = (Vec::new(), RectScratch::default());
    let (mut placed, mut failed) = (0, 0);
    let mut polygons: Vec<Vec<Point>> = (parcels.iter())
        .filter(|p| p.kind != ParcelKind::Built)
        .map(|p| p.polygon.clone())
        .collect();
    for row in rows {
        let (w, d) = row.inputs.recipe_size();
        polygons.extend(
            (strip_sites(block, profile, &parcels, w, d)
                .groups
                .into_iter())
            .map(|g| g.polygon),
        );
    }
    for polygon in &polygons {
        frontage_flags(block, polygon, &mut flags);
        let plot = Plot {
            origin,
            polygon,
            front: &flags,
        };
        for row in rows {
            let Ok(on) = plot_row_on(&plot, point_key(polygon[0]), 0, &row.inputs, &mut scratch)
            else {
                continue;
            };
            placed += 1;
            let layout = &on.layout;
            let points = crate::simulation::parcels::plot::rows::fixtures::site_points(layout, &row.inputs);
            if let Err(why) = check_site(&plot, &layout.need(), &on.placed, &points) {
                failed += 1;
                eprintln!("P13R1_FAILED {} {why}", row.id);
            }
        }
    }
    (placed, failed)
}

fn print(list: &str, rows: &[PackRow], p: &Price) {
    eprintln!("P13R1_PRICE {list} free {}", p.parcels);
    for (h, row) in rows.iter().enumerate() {
        let (w, d) = row.inputs.recipe_size();
        eprintln!(
            "P13R1_ROW {list} {} recipe {w}x{d} authored {}x{}: recipe {} authored {} joined {} \
             placed {} joined_at_once {} at_once {} authored_joined {} authored_at_once {}",
            row.id.split(':').nth(1).unwrap_or(&row.id),
            row.authored.width,
            row.authored.depth,
            p.recipe[h],
            p.authored[h],
            p.joined[h],
            p.joined_placed[h],
            p.joined_at_once[h],
            p.at_once[h],
            p.authored_joined[h],
            p.authored_at_once[h],
        );
        for (k, (name, w, d)) in candidates(&row.inputs).into_iter().enumerate() {
            eprintln!(
                "P13R1_CANDIDATE {list} {} {name} {w}x{d}: joined {} joined_at_once {}",
                row.id.split(':').nth(1).unwrap_or(&row.id),
                p.candidate_joined[CANDIDATES * h + k],
                p.candidate_at_once[CANDIDATES * h + k],
            );
        }
    }
}

#[test]
#[ignore = "a record on the Kuopio pack (PLOT_PACK) and the benchmark city's roads \
            (PARCEL_BLOCKS_CITY); run once"]
fn the_row_house_recipe_price_list() {
    let rows = pack_rows();
    for r in &rows {
        let i = &r.inputs;
        let layout = RowLayout::make(i, DriveSide::Right);
        eprintln!(
            "P13R1_INPUTS {} box {:?} {:?} doors {:?} places {} recipe {:?} court {:?} front_gap {} \
             authored {}x{}",
            r.id,
            i.box_lo,
            i.box_hi,
            i.doors,
            i.places,
            i.recipe_size(),
            layout.court_size(),
            layout.front_gap(),
            r.authored.width,
            r.authored.depth,
        );
    }
    let table: Vec<(String, RowInputs)> = (rows.iter())
        .map(|r| (r.id.clone(), r.inputs.clone()))
        .collect();
    crate::simulation::parcels::plot::rows::fixtures::assert_pack_table(&table);
    let profile = ProfileName::Houses.in_force();
    let roads = city_blocks("P13R1_CITY");
    let blocks: Vec<(Block, Point)> = test_blocks()
        .iter()
        .map(|tb| {
            let block = tb.raw.to_block_with_guessed_dead_ends(tb.key, &profile);
            (block.expect("a valid test block"), [0, 0])
        })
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
    let mut failed = 0;
    for (list, given) in [("test_blocks", &blocks), ("city", &city)] {
        let start = std::time::Instant::now();
        let price = given
            .par_iter()
            .map(|(b, o)| price_block(b, *o, &profile, &rows))
            .reduce(|| Price::new(0), Price::add);
        eprintln!("P13R1_TIME {list} {:.3} s", start.elapsed().as_secs_f64());
        print(list, &rows, &price);
        // every joined plot placed but those whose frontage run turns round a street corner:
        // the strips' joined plots hold R by the kernel's `rect_fit` (section 10), which stands a
        // rectangle on such a run's chord; the recipe's fit does not (round P13u)
        for h in 0..rows.len() {
            assert!(price.joined[h] >= price.joined_placed[h], "every joined plot placed");
            eprintln!(
                "P13U_ROW_JOINED {list} {}: joined {} placed {}",
                rows[h].id, price.joined[h], price.joined_placed[h]
            );
        }
        let (placed, bad) = given
            .par_iter()
            .map(|(b, o)| check_block(b, *o, &profile, &rows))
            .reduce(|| (0, 0), |x, y| (x.0 + y.0, x.1 + y.1));
        eprintln!("P13R1_CHECK {list} placed {placed} failed {bad}");
        failed += bad;
    }
    assert_eq!(failed, 0, "every layout holds in its plot");
}
