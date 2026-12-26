// SPDX-License-Identifier: GPL-3.0-or-later

//! Land taken by a placed building whose corners lie on the back line of a zoned strip
//! (`PARCEL-102`): the block of a played city, by coordinates, and the sweep of such land.

use super::super::cut::off_its_land;
use super::*;
use crate::simulation::parcels::blocks::overlay::{difference, intersection};
use crate::simulation::parcels::types::BuiltParcel;

// The block of the played city: shops zoned along its one straight street, 60.5 m deep. Its
// outline goes round the land a placed service building takes behind the strip (vertices 1 to
// 4), whose corners 1 and 4 lie on the strip's back line. With the standing shop beside it when
// `shop`.
fn case(shop: bool) -> (RoadBlock, BlockZoning) {
    let (l, s, r) = (EdgeKind::Land, EdgeKind::Street, EdgeKind::CurbReturn);
    let side = |start_key, end_key| StreetSide {
        start_key,
        end_key,
        dead_end: false,
    };
    let mut built = Vec::new();
    if shop {
        built.push(BuiltParcel {
            polygon: vec![
                [340501, 128277],
                [349792, 114562],
                [387339, 59130],
                [437430, 93060],
                [399880, 148495],
                [390590, 162208],
            ],
        });
    }
    // the service building's lot, 50 m along the street and 100 m back: 40 m behind the strip
    let lot = vec![
        [453113, -108402],
        [481156, -149798],
        [563948, -93714],
        [535906, -52317],
    ];
    let mut input = BlockInput {
        key: 9031757099491017244,
        outline: vec![
            [340501, 128277],
            [485817, -86248],
            [453113, -108402],
            [481156, -149798],
            [513858, -127645],
            [527859, -148314],
            [576707, -115224],
            [577023, -114937],
            [577314, -114370],
            [577345, -113733],
            [577107, -113141],
            [477723, 33578],
            [399880, 148495],
            [390590, 162208],
        ],
        edge_kind: vec![l, l, l, l, l, s, r, r, r, r, s, s, s, l],
        edge_side: [vec![NO_SIDE; 5], vec![0], vec![NO_SIDE; 4], vec![1; 3], vec![NO_SIDE]].concat(),
        sides: vec![
            side(12240354676811596475, 11123935628475384055),
            side(16361915850970194580, 16957373148802248445),
        ],
        built,
        corners: Vec::new(),
    };
    // cut to the block, as the book gives it (`taken_in_block`)
    let taken = intersection([0, 0], std::slice::from_ref(&input.outline), &[lot]).unwrap();
    (input.built).extend(taken.into_iter().map(|s| BuiltParcel { polygon: s.outer }));
    let block = RoadBlock {
        land: BlockLand::Large { cell: (0, 26) },
        origin: [-9216000, 4096000],
        input,
    };
    let shops = LineValue::Land(LandUse::CommercialLow);
    (block, zoning(2, &[(1, 0, 332575, shops)]))
}

// The land outside `outline` of the ring `land`, in square metres.
fn outside_m2(outline: &[Point], land: &[Point]) -> f64 {
    slab_check::area_outside(outline, land) / 1e6
}

/// The land the shops' cut is given lies in the block, and so does every lot of it; none shares
/// area with another or with the land taken (before `PARCEL-102` the land lost the corners of the
/// strip's back line beside the taken land and ran up to 36 m outside the block, with 4 lots in
/// that land). The shop's own corner lies 0.9 mm outside the outline, so the land is held to
/// less than a tenth of a square metre.
#[test]
fn the_case_block_gives_no_lot_outside_it() {
    for shop in [false, true] {
        let (block, zoning) = case(shop);
        let mut t = Tally::default();
        let cut = cut_and_check(&block, &zoning, &mut t).expect("a zoned block");
        for part in &cut.parts {
            let outside = outside_m2(&block.input.outline, part.block.outline());
            assert!(outside < 0.1, "shop {shop}: {outside} m2 of the land given leaves the block");
        }
        assert!(cut.cuts.iter().all(|r| r.no_parcels.is_none()));
        assert_eq!(t.faults(), 0, "shop {shop}: {}", t.line());
    }
}

/// The guard (`off_its_land`): the lot the played city's fault gave, over the block's back line,
/// is refused, and so is one on built land; a lot of the block, and one that leaves it by the
/// rounding, stand.
#[test]
fn the_guard_refuses_a_lot_off_its_land() {
    let (block, _) = case(true);
    let outline = &block.input.outline;
    let built: Vec<Vec<Point>> = block.input.built.iter().map(|b| b.polygon.clone()).collect();
    let faulty = [[430926, -14316], [446801, -81633], [521492, -31038], [485243, 22476]];
    assert!(off_its_land(&faulty, outline, &[]));
    let sound = [[485817, -86247], [535906, -52317], [521492, -31038], [471403, -64968]];
    assert!(!off_its_land(&sound, outline, &built));
    let rounded = [[485816, -86249], [535906, -52317], [521492, -31038], [471403, -64968]];
    assert!(!inside_land(outline, &rounded));
    assert!(!off_its_land(&rounded, outline, &built));
    let on_the_shop = [[387341, 59131], [437430, 93060], [399880, 148495], [349793, 114563]];
    assert!(!off_its_land(&on_the_shop, outline, &[]));
    assert!(off_its_land(&on_the_shop, outline, &built));
}

// One case of the sweep: a strip 200 m long and 60.5 m deep behind a straight curb, and a
// placed building's land (`size` in millimetres) with its corner on the strip's back line at
// 80 m (`side` false) or on its side line half way back, `off` millimetres past the line, turned
// by `turn` eighths of a circle from the strip. The land is cut at the curb. `behind`: the block
// goes round the land the building takes behind the strip, as open land's blocks do; else it
// is the strip alone. `shop`: a standing shop over the strip's first 45 m, 40 m past its back line.
// `whole`: the curb zoned whole, else but its first 10 m.
#[derive(Clone, Copy, Debug)]
struct Swept {
    size: [f64; 2],
    side: bool,
    off: i64,
    turn: usize,
    behind: bool,
    shop: bool,
    whole: bool,
}

const LONG: f64 = 200_000.0;
const DEEP: f64 = 60_500.0;

// The point `x` along the curb and `y` back from it, on the lattice, in the played city's
// direction.
fn at(x: f64, y: f64) -> Point {
    let (s, c) = (-0.982_4_f64).sin_cos();
    [(x * c - y * s).round() as i64, (x * s + y * c).round() as i64]
}

fn swept(case: Swept) -> (RoadBlock, BlockZoning) {
    let rect = |x0: f64, y0: f64, x1: f64, y1: f64| vec![at(x0, y0), at(x1, y0), at(x1, y1), at(x0, y1)];
    let (corner, base) = if case.side {
        ([LONG + case.off as f64, DEEP / 2.0], 0.0)
    } else {
        ([80_000.0, DEEP + case.off as f64], 0.0)
    };
    let (s, c) = (base + case.turn as f64 * std::f64::consts::FRAC_PI_4).sin_cos();
    let turned = |x: f64, y: f64| at(corner[0] + x * c - y * s, corner[1] + x * s + y * c);
    let [w, d] = case.size;
    let land = vec![turned(0.0, 0.0), turned(w, 0.0), turned(w, d), turned(0.0, d)];
    let shop = rect(0.0, 0.0, 45_000.0, DEEP + 40_000.0);
    let strip = rect(0.0, 0.0, LONG, DEEP);
    // everything behind the curb's line
    let back = vec![at(-400_000.0, 0.0), at(600_000.0, 0.0), at(600_000.0, 500_000.0), at(-400_000.0, 500_000.0)];
    let mut parts = vec![strip];
    if case.behind {
        parts.push(land.clone());
    }
    if case.shop {
        parts.push(shop.clone());
    }
    // the part with the strip, the largest: land past the line by a millimetre lies apart
    let outline = (intersection([0, 0], &[back], &parts).unwrap().into_iter())
        .map(|s| s.outer)
        .max_by_key(|p| crate::simulation::parcels::geom::twice_area(p))
        .unwrap();
    let taken = intersection([0, 0], std::slice::from_ref(&outline), &[land]).unwrap();
    let mut built = Vec::new();
    let mut free = Vec::new();
    if case.shop {
        built.push(BuiltParcel { polygon: shop.clone() });
        free.push(shop);
    }
    let subject: Vec<Vec<Point>> = taken.into_iter().map(|s| s.outer).collect();
    let pieces = difference([0, 0], &subject, &free).unwrap();
    built.extend(pieces.into_iter().map(|s| BuiltParcel { polygon: s.outer }));
    let n = outline.len();
    // the curb's edges: both ends on its line within the rounding
    let near = |p: Point| {
        let (a, b) = (at(0.0, 0.0), at(LONG, 0.0));
        let d = crate::simulation::parcels::geom::sub(b, a);
        let o = crate::simulation::parcels::geom::sub(p, a);
        let x = crate::simulation::parcels::geom::cross(d, o);
        x * x <= 2 * crate::simulation::parcels::geom::len2(d)
    };
    let street: Vec<bool> = (0..n).map(|i| near(outline[i]) && near(outline[(i + 1) % n])).collect();
    let input = BlockInput {
        key: 0x102,
        edge_kind: street.iter().map(|&s| if s { EdgeKind::Street } else { EdgeKind::Land }).collect(),
        edge_side: street.iter().map(|&s| if s { 0 } else { NO_SIDE }).collect(),
        outline,
        sides: vec![StreetSide {
            start_key: 1,
            end_key: 2,
            dead_end: false,
        }],
        built,
        corners: Vec::new(),
    };
    let block = RoadBlock {
        land: BlockLand::Large { cell: (0, 0) },
        origin: [0, 0],
        input,
    };
    let normal = Block::new(&block.input).unwrap();
    let length = side_lengths(&normal)[0];
    let from = if case.whole { 0 } else { 10_000 };
    let shops = LineValue::Land(LandUse::CommercialLow);
    (block, zoning(1, &[(0, from, length, shops)]))
}

/// The sweep of a placed building's land against a zoned strip (`PARCEL-102`): three sizes, a
/// corner on the back line and on the side line, 0 to 5 mm either side of it, at 8 turns, with
/// the block round that land and without it, with a standing shop and without, the curb zoned
/// whole and in part: 4,224 cuts, no lot outside its block and no two of a cut, or a lot and
/// built land, sharing area.
#[test]
fn placed_land_against_a_zoned_strip_gives_no_lot_off_its_land() {
    use rayon::prelude::*;
    let mut cases = Vec::new();
    for size in [[20_000.0, 20_000.0], [50_000.0, 40_000.0], [50_000.0, 100_000.0]] {
        for side in [false, true] {
            for off in -5..=5 {
                for turn in 0..8 {
                    for flags in 0..8 {
                        cases.push(Swept {
                            size,
                            side,
                            off,
                            turn,
                            behind: flags & 1 != 0,
                            shop: flags & 2 != 0,
                            whole: flags & 4 != 0,
                        });
                    }
                }
            }
        }
    }
    let made: Vec<(Tally, bool, Swept)> = crate::thread_pools::install(|| {
        (cases.par_iter())
            .map(|&case| {
                let (block, zoning) = swept(case);
                let mut t = Tally::default();
                let cut = cut_and_check(&block, &zoning, &mut t);
                let refused = cut.is_none_or(|c| {
                    (c.cuts.iter()).any(|r| matches!(r.no_parcels, Some(NoParcels::Failed(_))))
                });
                (t, refused, case)
            })
            .collect()
    });
    let wrong: Vec<_> = made.iter().filter(|m| m.0.faults() > 0).collect();
    let off = made.iter().filter(|m| m.0.outside + m.0.cross_overlap > 0).count();
    let refused: Vec<_> = made.iter().filter(|m| m.1).collect();
    for m in wrong.iter().chain(&refused).take(12) {
        eprintln!("{:?}: {}", m.2, m.0.line());
    }
    eprintln!("{} cuts: {} wrong ({off} off their land), {} refused", made.len(), wrong.len(), refused.len());
    assert!(wrong.is_empty() && refused.is_empty());
}
