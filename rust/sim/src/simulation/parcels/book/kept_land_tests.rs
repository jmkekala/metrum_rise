// SPDX-License-Identifier: GPL-3.0-or-later

//! The kept land of a joined plot's lot (`PARCEL-77` layer L3, option T; `docs/parcels.md`
//! section 20.28, rule 6 as amended) on the user's case of 2026-12-17, by coordinates: the
//! industrial strip of the open block `7130870248789982073` (its input and zoning as `metrum-game
//! query SAVE parcels --bulldoze 2` wrote them, the factory bulldozed, with the two row houses'
//! built parcels in the block's frame), whose four industrial
//! free parcels are one box-split tree. A food factory's lot cut of the tree's root (the need's
//! rectangle 65,075 by 52,250 mm) crosses the root's own first cut; the block cut with the lot
//! leaves a band of the plot in no parcel, so the kernel's first trial refuses, and the land
//! stays with the building: the cut's leaf round the lot is the built parcel, and the block cut
//! with it keeps every free parcel outside the plot and holds the rest of the plot.

use super::free::{KeptRefusal, kept_land};
use crate::simulation::parcels::blocks::{BlockLand, RoadBlock};
use crate::simulation::parcels::check::frontage_flags;
use crate::simulation::parcels::frontage::{
    BlockZoning, Cut, FrontageCut, LineValue, Zoned, cut_block,
};
use crate::simulation::parcels::geom::twice_area;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::lot::{LotScratch, landing_lot, plot_cut_stands};
use crate::simulation::parcels::types::{
    BlockInput, BuiltParcel, EdgeKind, Parcel, Point, StreetSide,
};
use serde_json::Value;

// The food factory's rectangle on the case's packs (`ParcelNeed::rect`).
const FOOD: (i64, i64) = (65_075, 52_250);

// The case's block and zoning.
fn case() -> (RoadBlock, BlockZoning) {
    let v: Value = serde_json::from_str(include_str!("kept_land_tests/case_2026_12_17.json"))
        .unwrap();
    let point = |p: &Value| [p[0].as_i64().unwrap(), p[1].as_i64().unwrap()];
    let list = |k: &str| v[k].as_array().unwrap().clone();
    let input = BlockInput {
        corners: Vec::new(),
        key: v["block"].as_u64().unwrap(),
        outline: list("outline").iter().map(point).collect(),
        edge_kind: (list("kinds").iter())
            .map(|k| EdgeKind::from_code(k.as_u64().unwrap() as u8).unwrap())
            .collect(),
        edge_side: list("edge_sides").iter().map(|s| s.as_u64().unwrap() as u32).collect(),
        sides: (list("sides").iter())
            .map(|s| StreetSide {
                start_key: s[0].as_u64().unwrap(),
                end_key: s[1].as_u64().unwrap(),
                dead_end: s[2].as_bool().unwrap(),
                rim: None,
            })
            .collect(),
        built: (list("built").iter())
            .map(|p| BuiltParcel {
                polygon: p.as_array().unwrap().iter().map(point).collect(),
            })
            .collect(),
    };
    let large = &v["land"]["large"];
    let land = BlockLand::Large {
        cell: (large[0].as_i64().unwrap() as i32, large[1].as_i64().unwrap() as i32),
    };
    let zoning = BlockZoning {
        sides: (list("zoning").iter())
            .map(|side| {
                (side.as_array().unwrap().iter())
                    .map(|z| Zoned {
                        start: z[0].as_i64().unwrap(),
                        end: z[1].as_i64().unwrap(),
                        value: LineValue::from_code(z[2].as_u64().unwrap() as u8).unwrap(),
                    })
                    .collect()
            })
            .collect(),
    };
    let block = RoadBlock {
        land,
        origin: point(&v["origin"]),
        input,
    };
    (block, zoning)
}

fn m2(p: &[Point]) -> String {
    format!("{:.1}", twice_area(p) as f64 / 2.0e6)
}

fn free(cut: &FrontageCut) -> &[Parcel] {
    &cut.parcels[..cut.free as usize]
}

// The block with `built` built after its row houses.
fn with(block: &RoadBlock, built: &[Point]) -> RoadBlock {
    let mut with = block.clone();
    with.input.built.push(BuiltParcel {
        polygon: built.to_vec(),
    });
    with
}

// The save's free parcels' areas in the book's order, in square metres to 0.1.
fn saved_areas() -> Vec<String> {
    let v: Value = serde_json::from_str(include_str!("kept_land_tests/case_2026_12_17.json"))
        .unwrap();
    (v["free"].as_array().unwrap().iter())
        .map(|f| format!("{:.1}", f["area"].as_f64().unwrap()))
        .collect()
}

/// `PARCEL-77` L3 on the user's case: the factory's lot of the joined plot (the industrial
/// tree's root, 20,403.2 m2 of four free parcels) is 3,934.6 m2; the block cut with it leaves
/// a band in no parcel and the first trial refuses; the kept land's built parcel is the cut's
/// leaf round the lot, 4,078.5 m2, every free parcel outside the plot is the same, the plot's
/// rest lies in three free parcels of 7,716.0, 5,494.5 and 3,114.0 m2; cut again with the leaf
/// (a load) the block gives the same cut, and with the leaf released the free cut of before.
#[test]
fn land_the_cut_leaves_in_no_parcel_stays_with_the_building() {
    let (block, zoning) = case();
    let cut0 = cut_block(&block, &zoning).expect("a zoned block");
    let before = free(&cut0);
    let areas: Vec<String> = before.iter().map(|p| m2(&p.polygon)).collect();
    assert_eq!(areas, saved_areas(), "the fixture cut again is the save's free cut");
    let industry = Cut::of(LandUse::IndustrialLow);
    let part = (cut0.parts.iter())
        .find(|p| p.cut == industry && p.tree.is_some())
        .expect("the industrial strip's box split");
    let tree = part.tree.as_ref().unwrap();
    let root = (tree.tree.iter()).find(|n| n.parent.is_none()).unwrap();
    let mut plot: Vec<u32> = (tree.tree.iter())
        .filter_map(|n| n.parcel.map(|p| part.first + p))
        .collect();
    plot.sort_unstable();
    assert_eq!(plot.len(), 4, "the root holds the four industrial parcels");
    assert_eq!(m2(&root.polygon), "20403.2");
    let given = cut0.given_block(plot[0] as usize).unwrap();
    let mut front = Vec::new();
    frontage_flags(given, &root.polygon, &mut front);
    let profile = industry.profile();
    let mut s = LotScratch::default();
    let high = landing_lot(given, &root.polygon, &front, &profile, FOOD, &mut s).expect("a lot");
    assert!(!high, "the low end");
    let (lot, rest) = (s.lot.clone(), s.rest.clone());
    assert_eq!((m2(&lot), m2(&rest)), ("3934.6".into(), "16468.6".into()));
    // the first trial: the cut with the lot leaves a band of the plot in no parcel
    let with_lot = with(&block, &lot);
    let cut1 = cut_block(&with_lot, &zoning).unwrap();
    assert!(!plot_cut_stands(before, &plot, free(&cut1), &rest), "the first trial refuses");
    // the kept land
    let width = profile.rect_width;
    let (cut2, leaf) = kept_land(&with_lot, &zoning, (before, &plot), (&cut1, &lot), width)
        .expect("the land stays with the building");
    assert_eq!(m2(&leaf), "4078.5", "the built parcel: the lot and its band");
    let after = free(&cut2);
    for (i, p) in before.iter().enumerate() {
        if !plot.contains(&(i as u32)) {
            assert!(after.iter().any(|q| q.polygon == p.polygon), "free parcel {i} moved");
        }
    }
    let mut new: Vec<String> = (after.iter())
        .filter(|q| !before.iter().any(|p| p.polygon == q.polygon))
        .map(|q| m2(&q.polygon))
        .collect();
    new.sort_by(|a, b| b.len().cmp(&a.len()).then(b.cmp(a)));
    assert_eq!(new, ["7716.0", "5494.5", "3114.0"], "the plot's rest");
    // a load cuts the block again with the built parcel: the same cut
    assert_eq!(cut_block(&with(&block, &leaf), &zoning).as_ref(), Some(&cut2));
    // the building released: the free cut of before
    assert_eq!(free(&cut_block(&block, &zoning).unwrap()), before);
    // a profile's width narrower than the band refuses the kept land: the whole plot
    let narrow = kept_land(&with_lot, &zoning, (before, &plot), (&cut1, &lot), 2_000);
    assert_eq!(narrow.err(), Some(KeptRefusal::TooWide));
}
