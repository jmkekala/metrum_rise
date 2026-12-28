// SPDX-License-Identifier: GPL-3.0-or-later

//! Land taken by a placed building whose corners lie on the back line of a zoned strip
//! (`PARCEL-102`): the block of a played city, by coordinates, and the sweep of such land.

use super::super::cut::off_its_land;
use super::*;
use crate::simulation::parcels::blocks::TAKE_OUT_SEAM_MM;
use crate::simulation::parcels::blocks::overlay::{difference, intersection};
use crate::simulation::parcels::geom::{cross, len2, sub, twice_area};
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
        rim: None,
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

// How far a lot may stand outside its block by the lattice, in millimetres: a lot beside built land
// takes that land's corner on the curb, a point rounded to the lattice against a curb between two
// rounded points. Measured at lots never wrong (`ordinary_lots_stand_out_by_the_rounding`): 0.652.
const ROUNDING_MM: f64 = 0.66;

// How far `lot` stands outside `outline`, in millimetres: the mean width of its land there, the
// area over the length of the lot's edges that run outside (by more than a thousandth of a
// millimetre). In floats, `O(v n^2)`.
fn stands_out_mm(outline: &[Point], lot: &[Point]) -> f64 {
    let float = |p: Point| [p[0] as f64, p[1] as f64];
    let ring: Vec<[[f64; 2]; 2]> = (0..outline.len())
        .map(|i| [float(outline[i]), float(outline[(i + 1) % outline.len()])])
        .collect();
    let outside = |p: [f64; 2]| {
        let (mut inside, mut nearest) = (false, f64::MAX);
        for [a, b] in &ring {
            let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
            let [x, y] = [p[0] - a[0], p[1] - a[1]];
            inside ^= (a[1] > p[1]) != (b[1] > p[1]) && x < y * dx / dy;
            let t = ((x * dx + y * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            nearest = nearest.min((x - t * dx).hypot(y - t * dy));
        }
        !inside && nearest > 1e-3
    };
    let mut length = 0.0;
    for i in 0..lot.len() {
        let (p, q) = (float(lot[i]), float(lot[(i + 1) % lot.len()]));
        let r = [q[0] - p[0], q[1] - p[1]];
        // the edge cut where it meets the outline's edges
        let mut at = vec![0.0, 1.0];
        for [a, b] in &ring {
            let s = [b[0] - a[0], b[1] - a[1]];
            let w = [a[0] - p[0], a[1] - p[1]];
            let den = r[0] * s[1] - r[1] * s[0];
            if den != 0.0 {
                let t = (w[0] * s[1] - w[1] * s[0]) / den;
                let u = (w[0] * r[1] - w[1] * r[0]) / den;
                if t > 0.0 && t < 1.0 && (0.0..=1.0).contains(&u) {
                    at.push(t);
                }
            }
        }
        at.sort_by(f64::total_cmp);
        for part in at.windows(2) {
            let middle = (part[0] + part[1]) / 2.0;
            if outside([p[0] + middle * r[0], p[1] + middle * r[1]]) {
                length += (part[1] - part[0]) * r[0].hypot(r[1]);
            }
        }
    }
    let area = slab_check::area_outside(outline, lot);
    if length > 0.0 { area / length } else { 0.0 }
}

// The faults of a cut's lots (`t`, of `cut_and_check`), by kind: those the kernel's check finds in
// the land given, lots and built land that share area, built land moved, a land use not zoned,
// pairs of lots that share area, and lots that stand more than `most` millimetres outside the
// block. The kernel's exact test of a polygon outside its land is measured too, with `most`: the
// overlay gives a block its built and taken land rounded to the lattice, so a standing shop beside
// land taken behind it stands outside the land given by a part of a millimetre. The separate
// check's count is left out for the same reason.
fn wrong(block: &RoadBlock, cut: &FrontageCut, t: &Tally, most: f64) -> [u64; 6] {
    let lots = &cut.parcels[..cut.free as usize];
    let shared = (lots.iter().enumerate())
        .flat_map(|(i, a)| lots[..i].iter().map(move |b| (a, b)))
        .filter(|(a, b)| polygons_overlap(&a.polygon, &b.polygon))
        .count();
    let outside = (lots.iter())
        .filter(|p| stands_out_mm(&block.input.outline, &p.polygon) > most)
        .count();
    let kernel: u64 = (cut.parts.iter().enumerate())
        .map(|(i, part)| {
            let end = cut.parts.get(i + 1).map_or(lots.len(), |p| p.first as usize);
            let mut list = lots[part.first as usize..end].to_vec();
            list.extend(part.block.built().iter().map(Parcel::built));
            let v = check_parcels(&part.block, &part.cut.profile(), &list);
            let off = |p: &&Parcel| stands_out_mm(part.block.outline(), &p.polygon) > most;
            u64::from(v.total() - v.outside) + list.iter().filter(off).count() as u64
        })
        .sum();
    [kernel, t.cross_overlap, t.built_moved, t.unzoned_use, shared as u64, outside as u64]
}

/// The land the shops' cut is given lies in the block, and so does every lot of it but for the
/// lattice's rounding; none shares area with another or with the land taken (before `PARCEL-102`
/// the land lost the corners of the strip's back line beside the taken land and ran up to 36 m
/// outside the block, with 4 lots in that land). One lot takes the corner of the taken land on the
/// curb, which stands 0.33 mm outside.
#[test]
fn the_case_block_gives_no_lot_outside_it() {
    for shop in [false, true] {
        let (block, zoning) = case(shop);
        let mut t = Tally::default();
        let cut = cut_and_check(&block, &zoning, &mut t).expect("a zoned block");
        for part in &cut.parts {
            let out = stands_out_mm(&block.input.outline, part.block.outline());
            assert!(out <= ROUNDING_MM, "shop {shop}: the land given leaves the block by {out} mm");
        }
        assert!(cut.cuts.iter().all(|r| r.no_parcels.is_none()));
        assert_eq!(wrong(&block, &cut, &t, ROUNDING_MM), [0; 6], "shop {shop}: {}", t.line());
    }
}

/// Lots that were never wrong: a street strip zoned whole with two standing shops on it, their
/// corners rounded to the lattice, at 720 directions. What the lots beside them stand outside the
/// block is the lattice's rounding, `ROUNDING_MM` at most, and none shares area with a shop.
#[test]
fn ordinary_lots_stand_out_by_the_rounding() {
    let mut most: f64 = 0.0;
    let mut out = 0;
    for step in 0..720 {
        let heading = f64::from(step) * std::f64::consts::PI / 360.0 + 0.001;
        let rect = |x0: f64, x1: f64| {
            [(x0, 0.0), (x1, 0.0), (x1, DEEP), (x0, DEEP)].map(|(x, y)| place(heading, x, y)).to_vec()
        };
        let built = [(50_300.0, 95_700.0), (131_200.0, 162_900.0)]
            .map(|(a, b)| BuiltParcel { polygon: rect(a, b) });
        let edge_side = vec![0, NO_SIDE, NO_SIDE, NO_SIDE];
        let (block, zoning) = strip_block(rect(0.0, LONG), edge_side, built.to_vec(), true);
        let mut t = Tally::default();
        let cut = cut_and_check(&block, &zoning, &mut t).expect("a zoned block");
        for p in &cut.parcels[..cut.free as usize] {
            most = most.max(stands_out_mm(&block.input.outline, &p.polygon));
        }
        out += t.outside;
        assert!(cut.cuts.iter().all(|r| r.no_parcels.is_none()), "{step}");
        assert_eq!(t.cross_overlap, 0, "{step}");
    }
    eprintln!("ordinary lots: {out} stand outside, the greatest by {most:.3} mm");
    assert!(out > 0 && most <= ROUNDING_MM);
}

/// The guard (`off_its_land`): the lot the played city's fault gave, over the block's back line,
/// is refused, and so is one on built land, by a millimetre too; a lot of the block, and one that
/// leaves it by the rounding, stand.
#[test]
fn the_guard_refuses_a_lot_off_its_land() {
    let (block, _) = case(true);
    let outline = &block.input.outline;
    let built: Vec<Vec<Point>> = block.input.built.iter().map(|b| b.polygon.clone()).collect();
    let faulty = [[430926, -14316], [446801, -81633], [521492, -31038], [485243, 22476]];
    assert!(off_its_land(&faulty, outline, &[]));
    let sound = [[485817, -86247], [535906, -52317], [521492, -31038], [471403, -64968]];
    assert!(!off_its_land(&sound, outline, &built));
    // off the back line by a millimetre, clear of the built land there
    let rounded = [[471402, -64969], [485240, -84850], [521492, -31038], [500_000, -20_000]];
    assert!(!inside_land(outline, &rounded));
    assert!(!off_its_land(&rounded, outline, &built));
    let on_the_shop = [[387341, 59131], [437430, 93060], [399880, 148495], [349793, 114563]];
    assert!(!off_its_land(&on_the_shop, outline, &[]));
    assert!(off_its_land(&on_the_shop, outline, &built));
    // 1 mm over the shop's side: a load finds the two sharing land
    let beside = [[437431, 93060], [477723, 33578], [500_000, 50_000], [399881, 148495]];
    let over = [[437429, 93060], [477723, 33578], [500_000, 50_000], [399879, 148495]];
    assert!(!off_its_land(&beside, &beside, &built));
    assert!(off_its_land(&over, &over, &built));
}

// One case of the sweep: a strip 200 m long and 60.5 m deep behind a straight curb, and a
// placed building's land (`size` in millimetres) with its corner on the line `on`, `off`
// millimetres past it, turned by `turn` eighths of a circle from the strip. The land is cut at the
// curb. `behind`: the block goes round the land the building takes behind the strip, as open
// land's blocks do; else it is the strip alone. `shop`: a standing shop over the strip's first
// 45 m, 40 m past its back line. `whole`: the curb zoned whole, else but its first 10 m.
#[derive(Clone, Copy, Debug)]
struct Swept {
    size: [f64; 2],
    on: Line,
    off: i64,
    turn: usize,
    behind: bool,
    shop: bool,
    whole: bool,
}

// The strip's back line at 80 m, its side line half way back, or its curb at 80 m: land from the
// curb 100 m back runs through the strip and 39.5 m behind it, as the played city's did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Line {
    Back,
    Side,
    Curb,
}

const LONG: f64 = 200_000.0;
const DEEP: f64 = 60_500.0;

// The point `x` along a curb that runs at the angle `heading` and `y` back from it, on the lattice.
fn place(heading: f64, x: f64, y: f64) -> Point {
    let (s, c) = heading.sin_cos();
    [(x * c - y * s).round() as i64, (x * s + y * c).round() as i64]
}

// `place` in the played city's direction.
fn at(x: f64, y: f64) -> Point {
    place(-0.982_4, x, y)
}

// A block of `outline` with the street sides `edge_side` (by edge, each one unbroken run) and the
// built land `built`, side 0 zoned for shops: `whole`, else but its first 10 m.
fn strip_block(
    outline: Vec<Point>,
    edge_side: Vec<u32>,
    built: Vec<BuiltParcel>,
    whole: bool,
) -> (RoadBlock, BlockZoning) {
    let sides = edge_side.iter().filter(|&&s| s != NO_SIDE).max().unwrap() + 1;
    let kind = |&s: &u32| if s == NO_SIDE { EdgeKind::Land } else { EdgeKind::Street };
    let block = RoadBlock {
        land: BlockLand::Large { cell: (0, 0) },
        origin: [0, 0],
        input: BlockInput {
            key: 0x102,
            edge_kind: edge_side.iter().map(kind).collect(),
            edge_side,
            outline,
            sides: (0..u64::from(sides))
                .map(|s| StreetSide {
                    start_key: 2 * s + 1,
                    end_key: 2 * s + 2,
                    dead_end: false,
                    rim: None,
                })
                .collect(),
            built,
            corners: Vec::new(),
        },
    };
    let normal = Block::new(&block.input).unwrap();
    let zoned = normal.sides().iter().position(|s| s.start_key == 1).unwrap();
    let from = if whole { 0 } else { 10_000 };
    let shops = LineValue::Land(LandUse::CommercialLow);
    let zoning = zoning(sides as usize, &[(zoned, from, side_lengths(&normal)[zoned], shops)]);
    (block, zoning)
}

fn swept(case: Swept) -> (RoadBlock, BlockZoning) {
    let rect = |x0: f64, y0: f64, x1: f64, y1: f64| vec![at(x0, y0), at(x1, y0), at(x1, y1), at(x0, y1)];
    let corner = match case.on {
        Line::Back => [80_000.0, DEEP + case.off as f64],
        Line::Side => [LONG + case.off as f64, DEEP / 2.0],
        Line::Curb => [80_000.0, case.off as f64],
    };
    let (s, c) = (case.turn as f64 * std::f64::consts::FRAC_PI_4).sin_cos();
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
        .max_by_key(|p| twice_area(p))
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
        let d = sub(b, a);
        let x = cross(d, sub(p, a));
        x * x <= 2 * len2(d)
    };
    let street: Vec<bool> = (0..n).map(|i| near(outline[i]) && near(outline[(i + 1) % n])).collect();
    // each unbroken run of the curb is a side, the strip's own (from the corner at 0) the first:
    // the land beyond the strip's side line can meet the curb again past a gap
    let start = outline.iter().position(|&p| p == at(0.0, 0.0)).unwrap();
    let mut edge_side = vec![NO_SIDE; n];
    let mut side = 0;
    for k in 0..n {
        let i = (start + k) % n;
        if street[i] {
            edge_side[i] = side;
        } else if edge_side[(i + n - 1) % n] != NO_SIDE {
            side += 1;
        }
    }
    strip_block(outline, edge_side, built, case.whole)
}

/// The sweep of a placed building's land against a zoned strip (`PARCEL-102`): three sizes, a
/// corner on the back line, on the side line and on the curb, 0 to 5 mm either side of it, at 8
/// turns, with the block round that land and without it, with a standing shop and without, the
/// curb zoned whole and in part: 6,336 cuts, no two lots of a cut, or a lot and built land, sharing
/// area, and no lot outside its block by more than the seam a cut may leave (`off_its_land`).
/// Pinned: 22 lots stand outside by over the rounding and under the seam, all where land 1 to 5 mm
/// past a line gives the outline a step as small; and 10 cuts whose land cannot be made give no
/// lots.
#[test]
fn placed_land_against_a_zoned_strip_gives_no_lot_off_its_land() {
    use rayon::prelude::*;
    let mut cases = Vec::new();
    for size in [[20_000.0, 20_000.0], [50_000.0, 40_000.0], [50_000.0, 100_000.0]] {
        for on in [Line::Back, Line::Side, Line::Curb] {
            for off in -5..=5 {
                for turn in 0..8 {
                    for flags in 0..8 {
                        cases.push(Swept {
                            size,
                            on,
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
    // each case with its faults, its lots past the rounding, and why its cut could not be made
    let made: Vec<(Swept, [u64; 6], u64, Option<NoParcels>)> = crate::thread_pools::install(|| {
        (cases.par_iter())
            .map(|&case| {
                let (block, zoning) = swept(case);
                let mut t = Tally::default();
                let cut = cut_and_check(&block, &zoning, &mut t).expect("a zoned block");
                let failed = |r: &CutRecord| r.no_parcels.filter(|n| matches!(n, NoParcels::Failed(_)));
                let bad = wrong(&block, &cut, &t, TAKE_OUT_SEAM_MM as f64);
                let past = wrong(&block, &cut, &t, ROUNDING_MM)[5];
                (case, bad, past, cut.cuts.iter().find_map(failed))
            })
            .collect()
    });
    for m in made.iter().filter(|m| m.1 != [0; 6] || m.2 > 0 || m.3.is_some()) {
        eprintln!("{m:?}");
    }
    let bad: [u64; 6] = std::array::from_fn(|k| made.iter().map(|m| m.1[k]).sum());
    let past: u64 = made.iter().map(|m| m.2).sum();
    let failed = made.iter().filter(|m| m.3.is_some()).count();
    assert_eq!((made.len(), bad, past, failed), (6_336, [0; 6], 22, 10));
}
