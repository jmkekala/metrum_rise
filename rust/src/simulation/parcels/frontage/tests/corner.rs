// SPDX-License-Identifier: GPL-3.0-or-later

//! The corner parcel of a run's corner (`docs/parcels.md` section 20.32, round U5): a closed
//! block with a curb return of 1.5 m between two streets meeting at 60 to 150 degrees, one street
//! zoned up to the return and the other not, for the strips and the box split and both ways
//! round the block (bar U5-3); a block with no unzoned curb unchanged; a partly zoned closed
//! block, an L-bend and the side street zoned later.

use super::*;
use crate::simulation::parcels::geom::{Place, point_in_polygon, twice_area};
use crate::simulation::parcels::types::SplitMethod;

const R: f64 = 1_500.0;
const LEN: f64 = 200_000.0;
const ANGLES: [i64; 9] = [60, 75, 90, 105, 120, 130, 134, 140, 150];

// The block of the sweep at interior angle `theta` degrees at the origin: the street `U` comes
// in along the direction `theta`, a curb return of four chords, then the street `S` leaves
// along `x`; two far sides close it. Counter-clockwise; sides 0 `S`, 1 and 2 far, 3 `U`. The
// outline's points: 0 the return's `U` end, 4 its `S` end.
fn corner_block(theta: i64) -> (RoadBlock, [Point; 5]) {
    let th = (theta as f64).to_radians();
    let u = [th.cos(), th.sin()];
    let t = R / (th / 2.0).tan();
    let cd = R / (th / 2.0).sin();
    let c = [cd * (th / 2.0).cos(), cd * (th / 2.0).sin()];
    let (ts, tu) = ([t, 0.0], [t * u[0], t * u[1]]);
    let a0 = (tu[1] - c[1]).atan2(tu[0] - c[0]);
    let mut a1 = (ts[1] - c[1]).atan2(ts[0] - c[0]);
    while a1 < a0 {
        a1 += std::f64::consts::TAU;
    }
    let mut pts = vec![tu];
    for i in 1..4 {
        let a = a0 + (a1 - a0) * i as f64 / 4.0;
        pts.push([c[0] + R * a.cos(), c[1] + R * a.sin()]);
    }
    pts.extend([
        ts,
        [LEN, 0.0],
        [LEN + LEN * u[0], LEN * u[1]],
        [LEN * u[0], LEN * u[1]],
    ]);
    let outline: Vec<Point> = (pts.iter())
        .map(|p| [p[0].round() as i64, p[1].round() as i64])
        .collect();
    let ret = [outline[0], outline[1], outline[2], outline[3], outline[4]];
    let mut edge_kind = vec![EdgeKind::CurbReturn; 4];
    edge_kind.extend([EdgeKind::Street; 4]);
    let mut edge_side = vec![NO_SIDE; 4];
    edge_side.extend([0, 1, 2, 3]);
    let input = BlockInput {
        key: 0xC0 + theta as u64,
        outline,
        edge_kind,
        edge_side,
        sides: (0..4)
            .map(|s| StreetSide {
                start_key: 11 + 7 * s + theta as u64,
                end_key: 1013 + 5 * s + theta as u64,
                dead_end: false,
            })
            .collect(),
        built: Vec::new(),
    };
    let normal = Block::new(&input).unwrap();
    (closed_at(&normal, [0, 0]), ret)
}

// The side of the block in normal form whose first edge starts at `p`.
fn side_from(block: &Block, p: Point) -> usize {
    (block.sides().iter())
        .position(|s| block.outline()[s.first_edge as usize] == p)
        .unwrap()
}

// What one case gave at its corner.
struct Corner {
    parcels: usize,
    area_m2: f64,
    reaches: bool,
    follows: bool,
    square: bool,
    gap_m: i32,
}

// Cuts the corner block at `theta` with `value` on 120 m of `S` from the return (`along_s`) or
// of `U` up to it, and reads its corner.
fn cut_corner(theta: i64, value: LandUse, along_s: bool) -> Option<Corner> {
    let (block, ret) = corner_block(theta);
    let normal = Block::new(&block.input).unwrap();
    let lengths = side_lengths(&normal);
    let (s, u) = (
        side_from(&normal, ret[4]),
        side_from(
            &normal,
            [
                (LEN * (theta as f64).to_radians().cos()).round() as i64,
                (LEN * (theta as f64).to_radians().sin()).round() as i64,
            ],
        ),
    );
    let v = LineValue::Land(value);
    let z = if along_s {
        zoning(4, &[(s, 0, 120_000, v)])
    } else {
        zoning(4, &[(u, lengths[u] - 120_000, lengths[u], v)])
    };
    let mut t = Tally::default();
    let cut = cut_and_check(&block, &z, &mut t)?;
    assert_eq!(t.faults(), 0, "{theta} {value:?} {along_s}: {}", t.line());
    // the zoned street's end at the return, the return's far end, and the unzoned curb's
    // direction away from the corner
    let (near, far, away) = if along_s {
        (
            ret[4],
            ret[0],
            [
                (theta as f64).to_radians().cos(),
                (theta as f64).to_radians().sin(),
            ],
        )
    } else {
        (ret[0], ret[4], [1.0, 0.0])
    };
    let away_u = [
        (theta as f64).to_radians().cos(),
        (theta as f64).to_radians().sin(),
    ];
    let free = &cut.parcels[..cut.free as usize];
    let Some(corner) = free.iter().find(|p| p.polygon.contains(&near)) else {
        // the strips' counts on the copy, with the mark and without it (the rule before
        // round U5): a group left unbuilt at the corner either way is the kernel's own
        if std::env::var("CORNER_TABLE").is_ok() {
            let r = &cut.cuts[0];
            let profile = Cut::of(value).profile();
            if profile.method == SplitMethod::Strips {
                let strips = crate::simulation::parcels::strips::strips_beside_unzoned;
                eprintln!(
                    "U5_NO_CORNER {theta} {value:?} {along_s}: {:?}; without the mark {:?}",
                    strips(&r.copy, &profile, &r.unzoned).1,
                    strips(&r.copy, &profile, &[]).1
                );
            } else {
                eprintln!(
                    "U5_NO_CORNER {theta} {value:?} {along_s}: roots {:?}; free {:?}",
                    (cut.parts.iter()).map(|p| p.block.outline()).collect::<Vec<_>>(),
                    free.iter().map(|p| &p.polygon).collect::<Vec<_>>()
                );
            }
        }
        return None;
    };
    let holds = |p: &[Point], q: Point| point_in_polygon(p, q) != Place::Outside;
    // a point on the unzoned curb `d` mm from the return, `inset` mm into the land
    let curb_point = |d: f64, inset: f64| {
        let n = if along_s {
            [away[1], -away[0]]
        } else {
            [-away[1], away[0]]
        };
        let base = [far[0] as f64 + away[0] * d, far[1] as f64 + away[1] * d];
        [
            (base[0] + n[0] * inset).round() as i64,
            (base[1] + n[1] * inset).round() as i64,
        ]
    };
    let reaches = holds(&corner.polygon, curb_point(1_000.0, 20.0));
    let follows = ret.iter().all(|r| corner.polygon.contains(r));
    // square: the corner parcel's edge from the zoned street's end runs square to that street
    let k = corner.polygon.iter().position(|&p| p == near).unwrap();
    let m = corner.polygon.len();
    let side = if along_s {
        corner.polygon[(k + m - 1) % m]
    } else {
        corner.polygon[(k + 1) % m]
    };
    let street = if along_s { [1.0, 0.0] } else { away_u };
    let e = [(side[0] - near[0]) as f64, (side[1] - near[1]) as f64];
    let len = (e[0] * e[0] + e[1] * e[1]).sqrt();
    let square = len > 0.0 && ((e[0] * street[0] + e[1] * street[1]) / len).abs() < 1e-3;
    // land in no parcel along the unzoned curb within the zoned street's reach: the metres of
    // that curb, from 1 m past the return, whose point 0.3 m into the land no free parcel holds
    let reach = match Cut::of(value).profile().method {
        SplitMethod::Strips => Cut::of(value).profile().depth,
        SplitMethod::BoxSplit => crate::simulation::parcels::blocks::APRON_DEPTH_MM,
    } as f64;
    let dir = if along_s { [1.0, 0.0] } else { away_u };
    let mut gap_m = 0;
    for d in 1.. {
        let q = curb_point(1_000.0 * d as f64, 300.0);
        let off = (dir[0] * q[1] as f64 - dir[1] * q[0] as f64).abs();
        if off > reach - 1_000.0 {
            break;
        }
        gap_m += i32::from(!free.iter().any(|p| holds(&p.polygon, q)));
    }
    Some(Corner {
        parcels: free.len(),
        area_m2: twice_area(&corner.polygon) as f64 / 2e6,
        reaches,
        follows,
        square,
        gap_m,
    })
}

// Bar U5-3, the sweep of round CN1 on the built rule: at every angle under 135 degrees the
// corner parcel reaches the next curb, follows the return and leaves no land in no parcel along
// that curb within its street's reach, for both methods and both ways round; from 135 degrees
// it ends square at its street's end. `CORNER_TABLE` prints the table.
//
// One case gives no corner parcel, as it did before round U5 (round CN1's failing group): houses
// zoned along `U` at 75 degrees. Its stretch's last piece has 20.4 m of frontage before the
// return; at 75 degrees the unzoned street's line takes 22 m / tan 75 = 5.9 m off the piece's
// width at the house rectangle's depth, so the 18 x 22 m rectangle fits neither the piece with
// the strip (before) nor the piece taken to the curb (now), and the group is left unbuilt (one
// `unbuilt` either way). The pieces' widths are the split's (7.3 step 6), not the corner's rule.
const NO_CORNER: [&str; 1] = ["75 ResidentialLow false: no corner parcel"];
#[test]
fn a_run_s_corner_by_angle() {
    let mut failed = Vec::new();
    for theta in ANGLES {
        for value in [
            LandUse::ResidentialLow,
            LandUse::CommercialLow,
            LandUse::IndustrialLow,
        ] {
            for along_s in [true, false] {
                let open = theta < 135;
                let Some(c) = cut_corner(theta, value, along_s) else {
                    failed.push(format!("{theta} {value:?} {along_s}: no corner parcel"));
                    continue;
                };
                if std::env::var("CORNER_TABLE").is_ok() {
                    eprintln!(
                        "U5_CORNER {theta} {value:?} {} | parcels {} corner {:.0} m2 reaches {} follows {} square {} gap {} m",
                        if along_s { "S" } else { "U" },
                        c.parcels,
                        c.area_m2,
                        c.reaches,
                        c.follows,
                        c.square,
                        c.gap_m
                    );
                }
                let good = if open {
                    c.reaches && c.follows && c.gap_m == 0
                } else {
                    !c.reaches && c.square
                };
                if !good {
                    failed.push(format!(
                        "{theta} {value:?} {along_s}: reaches {} follows {} square {} gap {} m",
                        c.reaches, c.follows, c.square, c.gap_m
                    ));
                }
            }
        }
    }
    assert_eq!(failed, NO_CORNER, "{failed:#?}");
}

const WEST: usize = 0;
const SOUTH: usize = 1;
const EAST: usize = 3;

// The block of the worked examples (section 20.3) and its sides' lengths.
fn example() -> (RoadBlock, Vec<i64>) {
    let block = rounded_block(160_000, 120_000);
    let lengths = side_lengths(&block);
    (closed_at(&block, [0, 0]), lengths)
}

// The free parcel of `cut` with vertex `corner`, if it holds `q`.
fn corner_holds(cut: &FrontageCut, corner: Point, q: Point) -> bool {
    (cut.parcels[..cut.free as usize].iter())
        .any(|p| p.polygon.contains(&corner) && point_in_polygon(&p.polygon, q) != Place::Outside)
}

// A partly zoned closed block (item 2 of round U5): the south street alone zoned, with houses
// (the strips) or shops (the box split). Both corner parcels follow their curb returns and
// reach the west and the east curb; nothing else of the block is zoned.
#[test]
fn a_partly_zoned_closed_block_s_corners() {
    let (block, lengths) = example();
    for value in [LandUse::ResidentialLow, LandUse::CommercialLow] {
        let z = zoning(4, &[(SOUTH, 0, lengths[SOUTH], LineValue::Land(value))]);
        let mut t = Tally::default();
        let cut = cut_and_check(&block, &z, &mut t).unwrap();
        assert_eq!(t.faults(), 0, "{}", t.line());
        // the south side runs from (7, 5) to (153, 5); the returns end at (5, 7) and (155, 7)
        for (corner, far, along) in [
            ([7_000, 5_000], [5_000, 7_000], [5_020, 20_000]),
            ([153_000, 5_000], [155_000, 7_000], [154_980, 20_000]),
        ] {
            assert!(corner_holds(&cut, corner, along), "{value:?} {corner:?}");
            assert!(corner_holds(&cut, corner, far), "{value:?} {far:?}");
        }
    }
}

// The side street zoned later (item 2 of round U5): with the same cut the corner becomes a
// corner of two sides, cut by 7.3 step 5 as any block zoned whole there; with a later cut the
// corner parcel does not move. Either way the result is a function of the zoned curb alone:
// the zoning has no order of painting.
#[test]
fn the_side_street_zoned_later() {
    let (block, lengths) = example();
    let houses = LineValue::Land(LandUse::ResidentialLow);
    let shops = LineValue::Land(LandUse::CommercialLow);
    let alone = cut_block(&block, &zoning(4, &[(SOUTH, 0, lengths[SOUTH], houses)])).unwrap();
    // the houses' east corner parcel runs 40 m up the east curb
    assert!(corner_holds(&alone, [153_000, 5_000], [154_980, 40_000]));
    let same = cut_block(
        &block,
        &zoning(
            4,
            &[
                (SOUTH, 0, lengths[SOUTH], houses),
                (EAST, 0, lengths[EAST], houses),
            ],
        ),
    )
    .unwrap();
    // one cut on both streets: no run's corner, the east corner parcel is cut again
    assert_ne!(
        alone.parcels[..alone.free as usize],
        same.parcels[..same.free as usize]
    );
    let later = cut_block(
        &block,
        &zoning(
            4,
            &[
                (SOUTH, 0, lengths[SOUTH], houses),
                (EAST, 0, lengths[EAST], shops),
            ],
        ),
    )
    .unwrap();
    // a later cut: the houses' parcels stand as they were
    let of = |c: &FrontageCut, u: LandUse| -> Vec<Parcel> {
        (0..c.free as usize)
            .filter(|&i| c.cut_of(i) == Some(Cut::of(u)))
            .map(|i| c.parcels[i].clone())
            .collect()
    };
    assert_eq!(
        of(&later, LandUse::ResidentialLow),
        of(&alone, LandUse::ResidentialLow)
    );
    let _ = WEST;
}

// An L-bend (item 2 of round U5): one street turning a right angle round a curb return, a tight
// turn that parts its side (3.9), the two legs' sides keyed as one street's. Zoned on the one
// leg only, the corner parcel follows the return and reaches the other leg's curb, as at a
// junction: the rule reads the copy's outline, not which street the curb belongs to.
#[test]
fn an_l_bend_s_corner() {
    let (mut block, ret) = corner_block(90);
    let normal = Block::new(&block.input).unwrap();
    let s = side_from(&normal, ret[4]);
    let u = side_from(&normal, [0, LEN as i64]);
    // the leg along `U` ends where the leg along `S` starts: one street's keys
    block.input.sides[u].end_key = block.input.sides[s].start_key;
    let z = zoning(
        4,
        &[(s, 0, 120_000, LineValue::Land(LandUse::ResidentialLow))],
    );
    let mut t = Tally::default();
    let cut = cut_and_check(&block, &z, &mut t).unwrap();
    assert_eq!(t.faults(), 0, "{}", t.line());
    assert!(ret.iter().all(|r| corner_holds(&cut, ret[4], *r)));
    assert!(corner_holds(&cut, ret[4], [20, 20_000]));
}

// The land in no parcel at a run's closed corner (item 2 of round U5, `leftover.rs`): the
// strips end square at their street's end and the wedge past it, before the return and the
// unzoned curb, is said to front unzoned curb, not to be a group the strips left.
#[test]
fn the_land_past_a_closed_corner_fronts_unzoned_curb() {
    let (block, ret) = corner_block(140);
    let normal = Block::new(&block.input).unwrap();
    let s = side_from(&normal, ret[4]);
    let z = zoning(
        4,
        &[(s, 0, 120_000, LineValue::Land(LandUse::ResidentialLow))],
    );
    let cut = cut_block(&block, &z).unwrap();
    let pieces = unparcelled(&block, &z, &cut).unwrap();
    let at_corner: Vec<&Unparcelled> = (pieces.iter())
        .filter(|u| u.outer.contains(&ret[0]))
        .collect();
    assert!(!at_corner.is_empty());
    assert!(
        at_corner.iter().all(|u| u.why == Leftover::Unzoned),
        "{:?}",
        at_corner
            .iter()
            .map(|u| (u.why, u.fronts))
            .collect::<Vec<_>>()
    );
}

// The south-west industry corner of the town of 2026-12-11 (its block of open land as the
// record test reads it): industry along the west street's south curb up to the return, the
// south street's west curb beside it unzoned. The industry's land reaches that curb: no strip
// in no parcel along it (43 m2 before round U5).
#[test]
fn the_town_s_industry_corner_reaches_the_side_street() {
    let input = BlockInput {
        key: 11486511962206468140,
        outline: vec![
            [277173, 287739],
            [278601, 227256],
            [445488, 231196],
            [445608, 290176],
            [445491, 290759],
            [445157, 291251],
            [444658, 291574],
            [444073, 291679],
        ],
        edge_kind: [0u8, 0, 1, 2, 2, 2, 2, 1]
            .map(|k| EdgeKind::from_code(k).unwrap())
            .to_vec(),
        edge_side: vec![NO_SIDE, NO_SIDE, 1, NO_SIDE, NO_SIDE, NO_SIDE, NO_SIDE, 0],
        sides: (0..2)
            .map(|s| StreetSide {
                start_key: 0x51DE + s,
                end_key: 0xE4D + s,
                dead_end: false,
            })
            .collect(),
        built: Vec::new(),
    };
    let block = RoadBlock {
        land: BlockLand::Large { cell: (23, 0) },
        origin: [2_560_000, -9_216_000],
        input,
    };
    let normal = Block::new(&block.input).unwrap();
    let lengths = side_lengths(&normal);
    let s = side_from(&normal, [444073, 291679]);
    let z = zoning(
        2,
        &[(s, 0, lengths[s], LineValue::Land(LandUse::IndustrialLow))],
    );
    let mut t = Tally::default();
    let cut = cut_and_check(&block, &z, &mut t).unwrap();
    assert_eq!(t.faults(), 0, "{}", t.line());
    let free = &cut.parcels[..cut.free as usize];
    for q in [[445_300, 266_000], [445_400, 289_000], [445_200, 240_000]] {
        assert!(
            free.iter()
                .any(|p| point_in_polygon(&p.polygon, q) != Place::Outside),
            "{q:?}: {:?}",
            cut.parts
                .iter()
                .map(|p| p.block.outline())
                .collect::<Vec<_>>()
        );
    }
}
