// SPDX-License-Identifier: GPL-3.0-or-later

//! The box split given the parts of a cut at an outer street corner (`PARCEL-80`, rule 5 of
//! design P80-D; round P80-L3) on the user's case of 2026-12-19, by coordinates: the open block
//! `14062960780346297071` (its input, zoning and corner mark as `metrum-game query SAVE parcels`
//! wrote them), industrial land of 22,407.7 m2 along one street that turns by 129.4 degrees, cut
//! whole into one parcel before the corner cut. Its built parcel is the machinery factory's as
//! saved (the whole land, in the block's frame), bulldozed in the case.

use super::*;
use crate::simulation::parcels::geom::twice_area;
use crate::simulation::parcels::types::BuiltParcel;
use serde_json::Value;

// The case's block, with the factory's built parcel when `built`, and its zoning.
fn case(built: bool) -> (RoadBlock, BlockZoning) {
    let v: Value =
        serde_json::from_str(include_str!("outer_corner/case_2026_12_19.json")).unwrap();
    let point = |p: &Value| [p[0].as_i64().unwrap(), p[1].as_i64().unwrap()];
    let list = |k: &str| v[k].as_array().unwrap().clone();
    let polygon = |p: &Value| p.as_array().unwrap().iter().map(point).collect::<Vec<_>>();
    let input = BlockInput {
        key: v["block"].as_u64().unwrap(),
        outline: polygon(&v["outline"]),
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
            .filter(|_| built)
            .map(|p| BuiltParcel {
                polygon: polygon(p),
            })
            .collect(),
        corners: (list("corners").iter())
            .map(|m| [point(&m[0]), point(&m[1])])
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

// The block with its corner mark dropped: the cut of before round P80-L3.
fn unmarked(block: &RoadBlock) -> RoadBlock {
    let mut b = block.clone();
    b.input.corners.clear();
    b
}

fn m2(twice: i128) -> String {
    format!("{:.1}", twice as f64 / 2.0e6)
}

/// Rule 5 of `PARCEL-80` on the user's case, the factory bulldozed: the industrial land is cut
/// at its outer street corner into two parts of 11,292.0 and 11,115.7 m2 (the design's
/// prototype, with its own corner point and bisector, had 11,322.0 and 11,085.7), each a root
/// with one chord edge and with no parcel over the grain of 8,000 m2: five free parcels, the
/// greatest 5,798.4 m2 (the prototype's 5,782.0), the land in parcels the same to the m2
/// (22,407.6 of 22,407.7: the chord's and the cuts' roundings). The
/// kernel's check finds nothing on either part. Without the mark the land is one parcel of
/// 22,407.7 m2, as before.
#[test]
fn the_case_block_comes_under_its_grain() {
    let (block, zoning) = case(false);
    let before = cut_block(&unmarked(&block), &zoning).expect("a zoned block");
    // the land the box split is given: the reach's root, 0.002 m2 less than the block
    assert_eq!(before.parts.len(), 1);
    let land = twice_area(before.parts[0].block.outline());
    assert_eq!(m2(land), "22407.7");
    let areas = |cut: &FrontageCut| -> Vec<i128> {
        (cut.parcels[..cut.free as usize].iter())
            .map(|p| twice_area(&p.polygon))
            .collect()
    };
    assert_eq!(areas(&before).iter().map(|&a| m2(a)).collect::<Vec<_>>(), ["22407.7"]);
    assert!(before.parts.iter().all(|p| p.chords.is_empty()));

    let cut = cut_block(&block, &zoning).expect("a zoned block");
    let parts: Vec<String> = (cut.parts.iter())
        .map(|p| m2(twice_area(p.block.outline())))
        .collect();
    assert_eq!(parts, ["11292.0", "11115.7"]);
    let part_sum: i128 = cut.parts.iter().map(|p| twice_area(p.block.outline())).sum();
    // the parts keep the land but a notch under one rounding along the hit edge: the chord's
    // far end is the hit rounded inward onto the lattice (0.002 m2 here)
    assert!((0..10_000).contains(&(land - part_sum)), "{}", land - part_sum);
    assert!(cut.parts.iter().all(|p| p.chords.len() == 1), "one chord edge each");
    let profile = Cut::of(LandUse::IndustrialLow).profile();
    let mut sorted = areas(&cut);
    sorted.sort_unstable();
    let shown: Vec<String> = sorted.iter().map(|&a| m2(a)).collect();
    assert_eq!(shown, ["2850.3", "4008.8", "4432.8", "5317.3", "5798.4"]);
    assert!(sorted.iter().all(|&a| a <= 2 * profile.greatest_area as i128));
    let in_parcels: i128 = sorted.iter().sum();
    assert!(land - in_parcels < 2_000_000, "{}", m2(land - in_parcels));
    for (k, part) in cut.parts.iter().enumerate() {
        let end = cut.parts.get(k + 1).map_or(cut.free, |p| p.first) as usize;
        let mine = &cut.parcels[part.first as usize..end];
        assert_eq!(check_parcels(&part.block, &profile, mine).total(), 0, "part {k}");
    }
}

/// Rule 5's built parcel on the chord: on the case as saved the factory's built parcel is the
/// whole land, so it shares area with both parts; the chord is not made and the land stays
/// whole while it stands, cut as without the mark. The cut comes back when it is bulldozed
/// ([`the_case_block_comes_under_its_grain`]).
#[test]
fn a_built_parcel_on_the_chord_keeps_the_land_whole() {
    let (block, zoning) = case(true);
    let marked = cut_block(&block, &zoning).expect("a zoned block");
    let plain = cut_block(&unmarked(&block), &zoning).expect("a zoned block");
    assert_eq!(marked.parts.len(), 1);
    assert!(marked.parts[0].chords.is_empty());
    assert_eq!(marked.parts[0].block.outline(), plain.parts[0].block.outline());
    assert_eq!(marked.parcels, plain.parcels);
    assert_eq!((marked.free, plain.free), (0, 0), "the factory holds the land");
}
