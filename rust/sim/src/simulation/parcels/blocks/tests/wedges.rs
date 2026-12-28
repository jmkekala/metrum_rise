// SPDX-License-Identifier: GPL-3.0-or-later

//! The wedge lots round a turning circle's rim (`ROAD-149`, `docs/parcels.md` section 7.3, "A
//! turning circle's rim"): their number at every size, in a closed block and on open land, what
//! each holds, the street's last lots beside them, a rim zoned in part, and built lots on it.

use super::super::super::check::check_parcels;
use super::super::super::frontage::{BlockZoning, LineValue, Zoned, cut_block, side_lengths};
use super::super::super::geom::{Place, cross, dot, len2, point_in_polygon, sub};
use super::super::super::joined::sites::{parcels_that_fit, strip_sites};
use super::super::super::land_use::LandUse;
use super::super::super::rect::{RectScratch, rect_fit_rim, rect_fit_room};
use super::super::super::types::{BuiltParcel, Parcel, ParcelKind, Profile, SplitMethod};
use super::super::super::{check::frontage_flags, split_block};
use super::circles_fixtures::{
    CASES, Parts, checked, fillets, in_a_block, on_open_land_at, rim_side, side_points,
    zoned_in_parts, zoned_whole,
};
use super::*;

const HOUSES: LandUse = LandUse::ResidentialLow;
const APARTMENTS: LandUse = LandUse::ResidentialHigh;

// The re-cut limit of the house profile, which a rim lot and a street's last lot keep to.
const MOST_M2: f64 = 1_600.0;

fn area_m2(lot: &Parcel) -> f64 {
    twice_area(&lot.polygon) as f64 / 2.0e6
}

fn holds(lot: &Parcel, p: Point) -> bool {
    point_in_polygon(&lot.polygon, p) != Place::Outside
}

// How many lots a rim `rim` (world vertices) round `centre` is to give for a building `width_m`
// wide: the most equal parts of its angle for which the width stands at a part's middle between
// radial lines. In floating point from the circle, apart from the kernel's chords.
fn lots_expected(rim: &[Point], centre: Point, width_m: f64) -> usize {
    let at = |p: Point| [(p[0] - centre[0]) as f64 / 1000.0, (p[1] - centre[1]) as f64 / 1000.0];
    let radius = at(rim[0])[0].hypot(at(rim[0])[1]);
    let angle = |p: Point| at(p)[1].atan2(at(p)[0]);
    let turn = (angle(rim[0]) - angle(rim[rim.len() - 1])).rem_euclid(std::f64::consts::TAU);
    let wide = |n: usize| 2.0 * radius * (turn / (2 * n) as f64).tan() >= width_m;
    (2..17).take_while(|&n| wide(n)).last().unwrap_or(1)
}

// What the lots of `block`, a street with a circle zoned whole for houses, have wrong.
fn faults(name: &str, block: &RoadBlock, lots: &[Parcel]) -> Vec<String> {
    let profile = Profile::HOUSES;
    let normal = Block::new(&block.input).unwrap();
    let (index, _, centre) = rim_side(block);
    let mut wrong = Vec::new();
    let rim: Vec<&Parcel> = lots.iter().filter(|p| p.kind == ParcelKind::Rim).collect();
    let want = lots_expected(&side_points(block, index), centre, 18.0);
    if rim.len() != want {
        wrong.push(format!("{} rim lots, not {want}", rim.len()));
    }
    let (mut front, mut scratch) = (Vec::new(), RectScratch::default());
    for lot in &rim {
        if area_m2(lot) > MOST_M2 {
            wrong.push(format!("a rim lot of {:.0} m2", area_m2(lot)));
        }
        // the rectangle stands on the chord of the lot's own curb, against the curb's highest
        // vertex, so it touches the rim
        frontage_flags(&normal, &lot.polygon, &mut front);
        let curb = front.iter().take_while(|&&f| f).count();
        let chord = sub(lot.polygon[curb], lot.polygon[0]);
        let top = lot.polygon[..=curb].iter().map(|&p| cross(chord, sub(p, lot.polygon[0])));
        let found = rect_fit_rim(&lot.polygon, &front, profile.rect_width, profile.rect_depth, &mut scratch);
        if found.is_none_or(|(r, _)| r.dir != chord || Some(r.across) != top.max()) {
            wrong.push(format!("the rectangle does not stand at a rim lot's front: {found:?}"));
        }
    }
    // the whole curb is held at both fillets: the street's last lot to the street's end, the rim's
    // from the rim's end, the fillet by the two
    for (k, fillet) in fillets(&normal, index).iter().enumerate() {
        let (inner, outer) = if k == 0 {
            (fillet[1], fillet[fillet.len() - 2])
        } else {
            (fillet[0], fillet[fillet.len() - 1])
        };
        let last = lots.iter().find(|p| p.kind == ParcelKind::Strip && p.polygon.contains(&outer));
        match last {
            None => wrong.push(format!("no street lot at fillet {k}")),
            Some(lot) if area_m2(lot) > MOST_M2 => {
                wrong.push(format!("a last street lot of {:.0} m2", area_m2(lot)));
            }
            Some(_) => {}
        }
        if !rim.iter().any(|p| p.polygon.contains(&inner)) {
            wrong.push(format!("no rim lot at fillet {k}"));
        }
        if fillet.iter().any(|&p| !lots.iter().any(|lot| holds(lot, p))) {
            wrong.push(format!("land at fillet {k} in no lot"));
        }
    }
    // no free curb between the lots of the rim or of the street's two sides beside it, and none at
    // the ends on the circle; at a street's other end the corner may be another street's lot's
    let n = normal.outline().len();
    let mouth: Vec<Point> = fillets(&normal, index).into_iter().flatten().collect();
    for side in normal.sides() {
        let first = side.first_edge as usize;
        let ends = [normal.outline()[first], normal.outline()[(first + side.edge_count as usize) % n]];
        let length = side_lengths(&normal)[normal.edge_sides()[first] as usize];
        let mut held: Vec<(i64, i64)> = (lots.iter().filter(|p| p.anchor == ends[0]))
            .map(|p| (p.front_start, p.front_end))
            .collect();
        held.sort_unstable();
        let free = held.windows(2).any(|w| w[0].1 != w[1].0)
            || mouth.contains(&ends[0]) && held.first().is_none_or(|h| h.0 != 0)
            || mouth.contains(&ends[1]) && held.last().is_none_or(|h| h.1 != length);
        if ends.iter().any(|p| mouth.contains(p)) && free {
            wrong.push(format!("free curb on a side of {length} mm: {held:?}"));
        }
    }
    for w in &mut wrong {
        *w = format!("{name}: {w}");
    }
    wrong
}

// A row of numbers for the record: the rim lots' and the two last street lots' areas and fronts.
fn record(name: &str, block: &RoadBlock, lots: &[Parcel]) {
    let normal = Block::new(&block.input).unwrap();
    let (index, _, _) = rim_side(block);
    let rim: Vec<String> = (lots.iter().filter(|p| p.kind == ParcelKind::Rim))
        .map(|p| format!("{:.0} on {:.1}", area_m2(p), (p.front_end - p.front_start) as f64 / 1e3))
        .collect();
    let last: Vec<String> = (fillets(&normal, index).iter().enumerate())
        .filter_map(|(k, f)| {
            let outer = if k == 0 { f[f.len() - 2] } else { f[f.len() - 1] };
            lots.iter().find(|p| p.kind == ParcelKind::Strip && p.polygon.contains(&outer))
        })
        .map(|p| format!("{:.0} on {:.1}", area_m2(p), (p.front_end - p.front_start) as f64 / 1e3))
        .collect();
    eprintln!("CL2_LOTS {name}: {} rim lots [{}], last street lots [{}]", rim.len(), rim.join(", "), last.join(", "));
}

/// The table of `docs/parcels.md` 3.9: the lots of each circle, in a closed block and on open land.
#[test]
fn the_rim_is_cut_into_equal_wedge_lots() {
    for ((diameter_m, gravel), lots) in CASES.into_iter().zip([3, 4, 4, 4, 5, 4]) {
        let case = Some((diameter_m, gravel));
        let blocks = in_a_block(case).blocks();
        let closed = closed_blocks(&blocks)[0].clone();
        let whole = Parts { stem: true, rim: true };
        let (made, _) = zoned_in_parts(&mut on_open_land_at(case, 90.0), &whole, HOUSES);
        assert_eq!((made.blocks.len(), &made.defects[..]), (1, &[][..]));
        for (place, block) in [("block", &closed), ("open land", &made.blocks[0])] {
            let name = format!("{diameter_m} m, gravel {gravel}, {place}");
            let cut = checked(&name, block, &zoned_whole(block, HOUSES));
            record(&name, block, &cut);
            assert_eq!(faults(&name, block, &cut), [""; 0]);
            let on_rim = cut.iter().filter(|p| p.kind == ParcelKind::Rim);
            assert_eq!(on_rim.count(), lots, "{name}");
        }
        // the kernel given the block itself gives the same rim lots
        let normal = Block::new(&closed.input).unwrap();
        let alone = split_block(&normal, &Profile::HOUSES);
        assert_eq!(check_parcels(&normal, &Profile::HOUSES, &alone).total(), 0);
        assert_eq!(alone.iter().filter(|p| p.kind == ParcelKind::Rim).count(), lots);
    }
}

/// Every diameter from 18 to 36 m by a metre, paved and gravel, in 12 directions on open land.
#[test]
fn a_rim_of_any_size_and_direction_is_cut_whole() {
    use rayon::prelude::*;
    let cases: Vec<(u32, u32, bool)> = (0..12)
        .flat_map(|h| (18..=36).flat_map(move |d| [(h, d, false), (h, d, true)]))
        .collect();
    let mut wrong: Vec<String> = (cases.par_iter())
        .flat_map_iter(|&(h, d, gravel)| {
            let degrees = (h * 30) as f32 + if h % 3 == 0 { 0.0 } else { 1.7 };
            let mut l = on_open_land_at(Some((d as f32, gravel)), degrees);
            let (made, _) = zoned_in_parts(&mut l, &Parts { stem: true, rim: true }, HOUSES);
            let name = format!("{d} m, {degrees} degrees, gravel {gravel}");
            let block = &made.blocks[0];
            let cut = checked(&name, block, &zoned_whole(block, HOUSES));
            if h == 3 {
                record(&name, block, &cut);
            }
            faults(&name, block, &cut)
        })
        .collect();
    wrong.sort();
    let some = &wrong[..wrong.len().min(20)];
    assert!(wrong.is_empty(), "{} in {} cases: {some:#?}", wrong.len(), cases.len());
}

// The cut of a closed block with a circle whose rim is zoned by `pieces` (from, to in tenths of
// its length, value), its other sides whole for houses when `streets`.
fn rim_in_parts(
    diameter_m: f32,
    streets: bool,
    pieces: &[(i64, i64, LineValue)],
) -> (Vec<Parcel>, Vec<Option<LandUse>>) {
    let blocks = in_a_block(Some((diameter_m, false))).blocks();
    let block = closed_blocks(&blocks)[0].clone();
    let normal = Block::new(&block.input).unwrap();
    let lengths = side_lengths(&normal);
    let mut zoning = if streets {
        BlockZoning::whole(&lengths, HOUSES)
    } else {
        BlockZoning::unzoned(lengths.len())
    };
    let (index, _, _) = rim_side(&block);
    let at = |tenths: i64| lengths[index] * tenths / 10;
    zoning.sides[index] = (pieces.iter())
        .map(|&(a, b, value)| Zoned { start: at(a), end: at(b), value })
        .collect();
    let cut = cut_block(&block, &zoning).expect("zoned");
    let lots = checked(&format!("{diameter_m} m, {pieces:?}"), &block, &cut);
    (lots, cut.land_use)
}

/// A part of a rim, two land uses on one rim and a stretch kept empty: the lots stand on their
/// own stretch, share no area and keep to the greatest size.
#[test]
fn a_rim_zoned_in_part_gives_lots_on_its_zoned_curb() {
    let (houses, flats) = (LineValue::Land(HOUSES), LineValue::Land(APARTMENTS));
    let zonings: [&[(i64, i64, LineValue)]; 7] = [
        &[(0, 10, houses)],
        &[(0, 5, houses)],
        &[(3, 8, houses)],
        &[(4, 6, houses)],
        &[(0, 5, houses), (5, 10, flats)],
        &[(0, 4, flats), (4, 10, houses)],
        &[(0, 4, houses), (4, 6, LineValue::KeepEmpty), (6, 10, houses)],
    ];
    for diameter_m in [18.0, 24.0, 30.0, 36.0] {
        for pieces in zonings {
            for streets in [true, false] {
                let (lots, uses) = rim_in_parts(diameter_m, streets, pieces);
                let name = format!("{diameter_m} m, streets {streets}, {pieces:?}");
                let mut listed = Vec::new();
                for (lot, land_use) in lots.iter().zip(&uses).filter(|(p, _)| p.kind == ParcelKind::Rim) {
                    let land_use = land_use.expect("a rim lot is zoned");
                    listed.push(format!("{land_use:?} {:.0}", area_m2(lot)));
                    // an apartment lot round half a rim may pass its limit of 2,400 m2: recorded
                    let within = land_use != HOUSES || area_m2(lot) <= MOST_M2;
                    assert!(within, "{name}: {listed:?}");
                }
                eprintln!("CL2_PARTS {name}: {listed:?}");
                for (i, a) in lots.iter().enumerate() {
                    for b in &lots[i + 1..] {
                        assert!(!polygons_overlap(&a.polygon, &b.polygon), "{name}: two lots overlap");
                    }
                }
                if pieces.len() == 1 && pieces[0].0 == 0 {
                    assert!(!listed.is_empty(), "{name}: no rim lot");
                }
            }
        }
    }
}

/// Apartment blocks round a rim: their count, for the record, and the checker's word.
#[test]
fn apartments_round_a_rim_pass_the_checker() {
    for (diameter_m, gravel) in CASES {
        let blocks = in_a_block(Some((diameter_m, gravel))).blocks();
        let block = closed_blocks(&blocks)[0];
        let name = format!("apartments, {diameter_m} m, gravel {gravel}");
        assert_eq!(APARTMENTS.method(), SplitMethod::Strips);
        let lots = checked(&name, block, &zoned_whole(block, APARTMENTS));
        record(&name, block, &lots);
        assert!(lots.iter().any(|p| p.kind == ParcelKind::Rim), "{name}");
    }
}

/// A built lot on the rim is kept and its neighbours stand; growth is offered every rim lot for a
/// building of its own that fits it, and none for a joined plot of the strips.
#[test]
fn built_rim_lots_stay_and_each_is_offered_to_one_building() {
    for (diameter_m, gravel) in CASES {
        let blocks = in_a_block(Some((diameter_m, gravel))).blocks();
        let block = closed_blocks(&blocks)[0];
        let normal = Block::new(&block.input).unwrap();
        let free = split_block(&normal, &Profile::HOUSES);
        let rim: Vec<usize> = (0..free.len()).filter(|&i| free[i].kind == ParcelKind::Rim).collect();
        let mut fitting = Vec::new();
        parcels_that_fit(&normal, &free, 1_000, 1_000, &mut fitting);
        assert!(rim.iter().all(|&i| fitting.contains(&(i as u32))));
        parcels_that_fit(&normal, &free, 60_000, 1_000, &mut fitting);
        assert!(rim.iter().all(|&i| !fitting.contains(&(i as u32))), "wider than any lot");
        let sites = strip_sites(&normal, &Profile::HOUSES, &free, 1_000, 1_000);
        assert!(sites.single.iter().all(|&i| !rim.contains(&(i as usize))));
        for group in &sites.groups {
            assert!(group.members().iter().all(|&i| !rim.contains(&(i as usize))));
        }
        for &at in &rim {
            let mut input = block.input.clone();
            input.built.push(BuiltParcel { polygon: free[at].polygon.clone() });
            let with = Block::new(&input).unwrap();
            let lots = split_block(&with, &Profile::HOUSES);
            let name = format!("{diameter_m} m, gravel {gravel}, lot {at} built");
            assert_eq!(check_parcels(&with, &Profile::HOUSES, &lots).total(), 0, "{name}");
            let others = |lots: &[Parcel]| -> Vec<Parcel> {
                lots.iter().filter(|p| p.kind != ParcelKind::Built && p.polygon != free[at].polygon).cloned().collect()
            };
            assert_eq!(others(&lots), others(&free), "{name}: the lots beside it");
        }
    }
}

/// A rim parcel offers its chord however far its curb turns; the plain test of a generated plot
/// refuses the same polygon. The common house plots stand on every whole rim's lots.
#[test]
fn a_rim_lot_offers_its_chord_to_a_generated_house() {
    let mut scratch = RectScratch::default();
    let mut front = Vec::new();
    for (diameter_m, gravel) in CASES {
        let blocks = in_a_block(Some((diameter_m, gravel))).blocks();
        let block = closed_blocks(&blocks)[0];
        let normal = Block::new(&block.input).unwrap();
        assert!(split_block(&normal, &Profile::HOUSES).iter().any(|p| p.kind == ParcelKind::Rim));
        for lot in split_block(&normal, &Profile::HOUSES).iter().filter(|p| p.kind == ParcelKind::Rim) {
            frontage_flags(&normal, &lot.polygon, &mut front);
            for (w, d) in [(16_080, 23_980), (17_700, 23_080), (17_700, 21_440)] {
                let name = format!("{diameter_m} m, gravel {gravel}, {w} x {d}");
                let found = rect_fit_rim(&lot.polygon, &front, w, d, &mut scratch);
                assert!(found.is_some_and(|(r, room)| room >= r.along), "{name}");
                assert_eq!(rect_fit_room(&lot.polygon, &front, w, d, &mut scratch), None, "{name}");
            }
        }
    }
}

/// The lattice's word on a side line: it runs from the curb away from the disc's centre.
#[test]
fn the_side_lines_between_rim_lots_are_radial() {
    let blocks = in_a_block(Some((30.0, false))).blocks();
    let block = closed_blocks(&blocks)[0];
    let normal = Block::new(&block.input).unwrap();
    let centre = block.input.sides[rim_side(block).0].rim.unwrap();
    let lots = split_block(&normal, &Profile::HOUSES);
    let rim: Vec<&Parcel> = lots.iter().filter(|p| p.kind == ParcelKind::Rim).collect();
    for pair in rim.windows(2) {
        assert_eq!(pair[0].front_end, pair[1].front_start);
        let from = pair[1].polygon[0];
        let to = pair[1].polygon[pair[1].polygon.len() - 1];
        let (u, line) = (sub(from, centre), sub(to, from));
        // off the ray by at most 3 mm at the far end
        assert!(dot(u, line) > 0 && cross(u, line).pow(2) <= 9 * len2(u), "{from:?} {to:?}");
    }
}
