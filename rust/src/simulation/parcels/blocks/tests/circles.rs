// SPDX-License-Identifier: GPL-3.0-or-later

//! A turning circle's rim as a street side (`ROAD-149`, `docs/parcels.md` section 3.9, "A turning
//! circle's rim"): the side, its ends, keys and centre in a closed block and on open land, at
//! five sizes and on gravel; the street's lots beside it; and what the two methods make of it.

use super::super::super::check::check_parcels;
use super::super::super::frontage::{
    BlockZoning, FrontageCut, FrontageLines, LineValue, cut_block, side_lengths,
};
use super::super::super::geom::{Place, point_in_polygon};
use super::super::super::land_use::LandUse;
use super::super::super::split_block;
use super::super::super::types::{Parcel, ParcelKind, Profile, StreetSide, UnzonedCurb};
use super::super::store::BlockStore;
use super::super::zoned::ZonedBlocks;
use super::super::{OpenSide, lattice};
use super::*;
use std::f64::consts::{PI, TAU};

/// A circle's diameter in metres, and whether its road is gravel.
pub(super) const CASES: [(f32, bool); 6] = [
    (18.0, false),
    (24.0, false),
    (29.0, false),
    (30.0, false),
    (36.0, false),
    (30.0, true),
];

const HOUSES: LandUse = LandUse::ResidentialLow;

// The stem's two nodes, the circle's the second.
const FOOT: u32 = 40;
const END: u32 = 41;

// Makes `END` a circle's node when `case` is given.
fn with_circle(l: &mut Layout, stem: usize, case: Option<(f32, bool)>) {
    if let Some((diameter_m, gravel)) = case {
        l.graph.edge_mut(stem).gravel = gravel;
        l.graph.set_turning_circle(END, Some(0.5 * diameter_m));
    }
}

/// A closed block of 240 x 200 m and a side street 110 m into it, with the circle at its end.
pub(super) fn in_a_block(case: Option<(f32, bool)>) -> Layout {
    let mut l = Layout::new();
    for (id, x, z) in [
        (10, 100.0, 100.0),
        (11, 340.0, 100.0),
        (12, 340.0, 300.0),
        (13, 100.0, 300.0),
        (FOOT, 220.0, 100.0),
        (END, 220.0, 210.0),
    ] {
        l.node(id, x, z);
    }
    for (a, b) in [(10, FOOT), (FOOT, 11), (11, 12), (12, 13), (13, 10)] {
        l.road(a, b);
    }
    let stem = l.road(FOOT, END);
    with_circle(&mut l, stem, case);
    l
}

/// A street alone on open land with the circle at its end.
fn on_open_land(case: Option<(f32, bool)>) -> Layout {
    on_open_land_at(case, 90.0)
}

// `on_open_land` with the street heading `degrees` from the x axis towards the z axis.
pub(super) fn on_open_land_at(case: Option<(f32, bool)>, degrees: f32) -> Layout {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let mut l = Layout::new();
    l.node(FOOT, 220.0, 100.0);
    l.node(END, 220.0 + 160.0 * cos, 100.0 + 160.0 * sin);
    let stem = l.road(FOOT, END);
    with_circle(&mut l, stem, case);
    l
}

// The circle's node and its two fillet centres in millimetres, and the radius of the lot line.
fn rim_of(l: &Layout) -> ([f64; 2], [[f64; 2]; 2], f64) {
    let roadbed = compiled(&l.graph);
    let layout = roadbed.node_piece(END).expect("a piece").layout();
    let sector = &layout.sectors[0];
    let rim = sector.circle.expect("a circle");
    let walk = &layout.boundaries[sector.boundaries.end - 1];
    let mm = |p: crate::simulation::network::roadbed::RoadVec2| [1000.0 * p.x, 1000.0 * p.y];
    let node = mm(layout.node);
    let first = mm(layout.samples[walk.samples.start + walk.samples.len() / 2]);
    let radius = (first[0] - node[0]).hypot(first[1] - node[1]);
    (node, rim.fillets.map(mm), radius)
}

// The one side of `block` that is a rim, with its index and its centre in the world.
pub(super) fn rim_side(block: &RoadBlock) -> (usize, StreetSide, Point) {
    let mut rims = (block.input.sides.iter().enumerate()).filter(|(_, s)| s.rim.is_some());
    let (index, side) = rims.next().expect("a rim side");
    assert!(rims.next().is_none(), "one rim");
    let c = side.rim.unwrap();
    (index, *side, [c[0] + block.origin[0], c[1] + block.origin[1]])
}

// The world vertices of side `side` of `block`, in the outline's direction.
pub(super) fn side_points(block: &RoadBlock, side: usize) -> Vec<Point> {
    let normal = Block::new(&block.input).unwrap();
    let s = normal.sides()[side];
    let outline = world_outline(block);
    let n = outline.len();
    (0..=s.edge_count as usize)
        .map(|k| outline[(s.first_edge as usize + k) % n])
        .collect()
}

// The rim runs from the ray through one fillet's centre to the ray through the other's, on the
// lot line's circle, both within the lattice rounding. Returns its angle at the centre in
// degrees and its length in metres.
fn check_rim(name: &str, l: &Layout, rim: &[Point]) -> (f64, f64) {
    let (node, fillets, radius) = rim_of(l);
    let angle = |p: [f64; 2]| (p[1] - node[1]).atan2(p[0] - node[0]);
    let to = |p: Point| [p[0] as f64, p[1] as f64];
    let (first, last) = (to(rim[0]), to(rim[rim.len() - 1]));
    for end in [first, last] {
        let gap = |f: &[f64; 2]| {
            let d = [f[0] - node[0], f[1] - node[1]];
            let reach = radius / d[0].hypot(d[1]);
            (end[0] - node[0] - d[0] * reach).hypot(end[1] - node[1] - d[1] * reach)
        };
        let gap = gap(&fillets[0]).min(gap(&fillets[1]));
        assert!(gap <= 1.0, "{name}: {end:?} lies {gap} mm off the rays");
    }
    for &p in rim {
        let out = (to(p)[0] - node[0]).hypot(to(p)[1] - node[1]) - radius;
        assert!(out.abs() <= 1.0, "{name}: {p:?} lies {out} mm off the lot line's circle");
    }
    // the outline runs with the land on its left, so clockwise round the disc
    let turn = (angle(first) - angle(last)).rem_euclid(TAU);
    let length: f64 = (rim.windows(2))
        .map(|w| ((w[1][0] - w[0][0]) as f64).hypot((w[1][1] - w[0][1]) as f64))
        .sum();
    (turn.to_degrees(), length / 1000.0)
}

fn sum_kinds(block: &RoadBlock) -> Vec<char> {
    kinds(block).split(' ').map(|run| run.chars().next().unwrap()).collect()
}

// Way B's lots of a rim of `degrees` and lot line radius `radius_m` for houses: the most equal
// pieces for which 18 m stand at a piece's middle between radial side lines (the design's rule 2),
// with each one's front, its width at the building line, its area uncut and cut at 28 m.
fn wedge_row(degrees: f64, radius_m: f64) -> String {
    let turn = degrees * PI / 180.0;
    let width = |n: u32| 2.0 * radius_m * (turn / f64::from(2 * n)).tan();
    let n = (1..16).take_while(|&n| turn / f64::from(n) >= PI || width(n) >= 18.0).last();
    let n = n.expect("a lot");
    let each = turn / f64::from(n);
    let uncut = 0.5 * each * ((radius_m + 40.0).powi(2) - radius_m.powi(2));
    let half = (0.5 * each).tan();
    let cut = (radius_m + 28.0).powi(2) * half - 0.5 * each * radius_m.powi(2);
    format!(
        "rim {degrees:.1} deg {:.1} m | lots {n} | front {:.1} m ({:.1} deg) | width {:.2} m | \
         uncut {uncut:.0} m2 | cut {cut:.0} m2 | rear {:.0} m",
        turn * radius_m,
        each * radius_m,
        each.to_degrees(),
        width(n),
        2.0 * (radius_m + 28.0) * half
    )
}

#[test]
fn the_rim_is_a_street_side_between_the_fillets_in_a_closed_block() {
    let plain = in_a_block(None).blocks();
    let plain = closed_blocks(&plain)[0].clone();
    for case in CASES {
        let name = format!("{case:?}");
        let mut l = in_a_block(Some(case));
        let blocks = l.blocks();
        assert_eq!(causes(&blocks), [], "{name}");
        let closed = closed_blocks(&blocks);
        assert_eq!(closed.len(), 1, "{name}");
        let block = closed[0];
        let (index, rim, centre) = rim_side(block);
        let node = l.graph.node(END).pos;
        assert_eq!(centre, [lattice(f64::from(node.x)), lattice(f64::from(node.z))], "{name}");
        let (degrees, _) = check_rim(&name, &l, &side_points(block, index));
        let (_, _, radius) = rim_of(&l);
        eprintln!("CL1_RIM {name}: {}", wedge_row(degrees, radius / 1000.0));
        // up the stem, a fillet, the rim, the other fillet, down the stem, among the block's
        // four streets with a return at every corner
        assert_eq!(sum_kinds(block), ['c', 's'].repeat(8), "{name}: {}", kinds(block));
        assert!(!rim.dead_end, "{name}");
        // every key as the plain road end gives it, the cap's two at the rim's ends
        assert_eq!(rim.start_key, key(END, Role::CapStart, 0), "{name}");
        assert_eq!(rim.end_key, key(END, Role::CapEnd, 0), "{name}");
        let keys = |b: &RoadBlock| {
            let mut keys: Vec<(u64, u64)> =
                b.input.sides.iter().map(|s| (s.start_key, s.end_key)).collect();
            keys.sort_unstable();
            keys
        };
        assert_eq!(keys(block), keys(&plain), "{name}");
        assert_eq!(block.input.key, plain.input.key, "{name}");
    }
}

// The block maker's old answer stays where a rim is no frontage: a road with one walk and a
// circle with a footpath on it are land all round.
#[test]
fn a_rim_beside_a_side_that_is_no_street_is_land() {
    let mut l = in_a_block(None);
    let stem = l.graph.edges().len() - 1;
    without_sidewalk(1)(l.graph.edge_mut(stem));
    with_circle(&mut l, stem, Some((24.0, false)));
    let blocks = l.blocks();
    let block = closed_blocks(&blocks)[0];
    assert!(block.input.sides.iter().all(|s| s.rim.is_none() && !s.dead_end));
    let from = world_outline(block);
    let node = l.graph.node(END).pos;
    let near = |p: Point| {
        (p[0] as f64 - 1000.0 * f64::from(node.x)).hypot(p[1] as f64 - 1000.0 * f64::from(node.z))
            < 13_600.0
    };
    let n = from.len();
    let round: Vec<EdgeKind> = (0..n)
        .filter(|&e| near(from[e]) && near(from[(e + 1) % n]))
        .map(|e| block.input.edge_kind[e])
        .collect();
    assert!(round.len() > 20 && round.iter().all(|&k| k == EdgeKind::Land), "{round:?}");
}

pub(super) fn zoned_whole(block: &RoadBlock, land_use: LandUse) -> FrontageCut {
    let normal = Block::new(&block.input).unwrap();
    let zoning = BlockZoning::whole(&side_lengths(&normal), land_use);
    cut_block(block, &zoning).expect("zoned")
}

// Each part of a cut through the split's checker; the free parcels of kind `Rim` are those of the
// rim side. Returns the free parcels.
pub(super) fn checked(name: &str, block: &RoadBlock, cut: &FrontageCut) -> Vec<Parcel> {
    for (i, part) in cut.parts.iter().enumerate() {
        let end = cut.parts.get(i + 1).map_or(cut.free, |p| p.first) as usize;
        let mine = &cut.parcels[part.first as usize..end];
        let faults = check_parcels(&part.block, &part.cut.profile(), mine);
        assert_eq!(faults.total(), 0, "{name}: {faults:?}");
    }
    let (index, _, _) = rim_side(block);
    let o = block.origin;
    let rim = side_points(block, index);
    let start = [rim[0][0] - o[0], rim[0][1] - o[1]];
    let free = &cut.parcels[..cut.free as usize];
    for p in free {
        // a whole rim's lots are anchored at its start, a part's at their run's
        let on_rim = p.anchor == start;
        assert!(!on_rim || p.kind == ParcelKind::Rim, "{name}: a rim lot of kind {:?}", p.kind);
    }
    free.to_vec()
}

// The points of the two fillets beside side `rim` of `block`: the runs of returns next to it.
pub(super) fn fillets(block: &Block, rim: usize) -> [Vec<Point>; 2] {
    let n = block.outline().len();
    let side = block.sides()[rim];
    let returns = |from: usize, step: usize| -> Vec<Point> {
        (0..n)
            .map(|k| (from + k * step) % n)
            .take_while(|&e| block.edge_kinds()[e] == EdgeKind::CurbReturn)
            .flat_map(|e| [block.edge(e).0, block.edge(e).1])
            .collect()
    };
    let first = side.first_edge as usize;
    [
        returns(first + n - 1, n - 1),
        returns(first + side.edge_count as usize, 1),
    ]
}

// Each fillet lies on one lot, the street's last or the rim's first or last, as their sides rank.
#[test]
fn each_fillet_of_a_zoned_circle_lies_on_one_lot() {
    for case in CASES {
        let name = format!("{case:?}");
        let blocks = in_a_block(Some(case)).blocks();
        let block = closed_blocks(&blocks)[0];
        let normal = Block::new(&block.input).unwrap();
        let cut = zoned_whole(block, HOUSES);
        let lots = checked(&name, block, &cut);
        // the kernel given the block itself, without a zoning
        let straight = split_block(&normal, &Profile::HOUSES);
        assert_eq!(check_parcels(&normal, &Profile::HOUSES, &straight).total(), 0, "{name}");
        let (index, _, _) = rim_side(block);
        let fillets = fillets(&normal, index);
        for (k, fillet) in fillets.iter().enumerate() {
            assert!(fillet.len() >= 4, "{name}: a fillet of {} points", fillet.len());
            for (what, lots) in [("zoned", &lots), ("alone", &straight)] {
                let holds = |lot: &&Parcel| {
                    let on = |&p: &Point| point_in_polygon(&lot.polygon, p) != Place::Outside;
                    fillet.iter().all(on)
                };
                let holders: Vec<&Parcel> = lots.iter().filter(holds).collect();
                assert_eq!(holders.len(), 1, "{name} {what}: fillet {k} lies on one lot");
            }
        }
    }
}

// The lots at the two fillets of the circle `END` of `l` with its street zoned for `land_use` and its
// rim as `rim_zoned` says, in each of `blocks`: the area in square metres of the lot that holds each
// fillet's street end, and how many of the fillet's points it holds; and the largest lot's area.
// Every part passes the checker.
fn last_lots(
    name: &str,
    l: &Layout,
    blocks: &[RoadBlock],
    land_use: LandUse,
    rim_zoned: bool,
) -> (Vec<(f64, usize)>, f64) {
    let pos = l.graph.node(END).pos;
    let node = [pos.x, pos.z].map(|m| lattice(f64::from(m)));
    let (mut found, mut largest) = (Vec::new(), 0.0);
    for block in blocks {
        let normal = Block::new(&block.input).unwrap();
        let mut zoning = BlockZoning::whole(&side_lengths(&normal), land_use);
        for (side, pieces) in normal.sides().iter().zip(&mut zoning.sides) {
            if side.rim.is_some() && !rim_zoned {
                pieces.clear();
            }
        }
        let cut = cut_block(block, &zoning).expect("zoned");
        for (i, part) in cut.parts.iter().enumerate() {
            let end = cut.parts.get(i + 1).map_or(cut.free, |p| p.first) as usize;
            let mine = &cut.parcels[part.first as usize..end];
            let profile = part.cut.profile();
            assert_eq!(check_parcels(&part.block, &profile, mine).total(), 0, "{name}");
            let areas = mine.iter().map(|lot| twice_area(&lot.polygon) as f64 / 2.0e6);
            largest = areas.fold(largest, f64::max);
        }
        // the fillets: the runs of curb returns near the disc, each with its street's edge
        let (n, kinds) = (normal.outline().len(), normal.edge_kinds());
        let returns = |e: usize| kinds[e % n] == EdgeKind::CurbReturn;
        for first in (0..n).filter(|&e| returns(e) && !returns(e + n - 1)) {
            let count = (0..n).take_while(|k| returns(first + k)).count();
            let points: Vec<Point> =
                (first..=first + count).map(|e| normal.outline()[e % n]).collect();
            let near = |p: &Point| {
                let at = [p[0] + block.origin[0] - node[0], p[1] + block.origin[1] - node[1]];
                (at[0] as f64).hypot(at[1] as f64) < 45_000.0
            };
            let on_street = |e: usize| {
                let side = normal.sides().get(normal.edge_sides()[e % n] as usize);
                side.is_some_and(|s| s.rim.is_none())
            };
            if !points.iter().all(near) {
                continue;
            }
            let end = if on_street(first + n - 1) { points[0] } else { points[count] };
            let free = &cut.parcels[..cut.free as usize];
            let on = |lot: &Parcel, p: Point| point_in_polygon(&lot.polygon, p) != Place::Outside;
            let last = free.iter().find(|lot| on(lot, end)).expect("the street's last lot");
            let held = points.iter().filter(|&&p| on(last, p)).count();
            found.push((twice_area(&last.polygon) as f64 / 2.0e6, held));
        }
    }
    (found, largest)
}

// The street zoned and the rim not, and both, in a closed block and on open land: with the wide
// mouth the street's last lot ends where the fillet begins, however far the fillet turns, and no
// house lot is over the re-cut limit; with the narrow one it takes the fillet's pocket. The sizes
// stand in `docs/parcels.md` 3.9.
#[test]
fn the_last_lot_beside_an_unzoned_wide_rim_ends_at_the_fillet() {
    let mut wrong = Vec::new();
    for land_use in [HOUSES, LandUse::CommercialLow, LandUse::IndustrialLow] {
        for diameter_m in [18.0, 24.0, 29.0, 30.0, 32.0, 34.0, 35.0, 36.0] {
            for (open, rim_zoned) in [(false, false), (false, true), (true, false), (true, true)] {
                let case = Some((diameter_m, false));
                let name = format!("{land_use:?} {diameter_m} m, open {open}, rim zoned {rim_zoned}");
                let (l, blocks) = if open {
                    let mut l = on_open_land(case);
                    let zoned = Parts { stem: true, rim: rim_zoned };
                    let (made, _) = zoned_in_parts(&mut l, &zoned, land_use);
                    assert_eq!(made.defects, [], "{name}");
                    (l, made.blocks)
                } else {
                    let mut l = in_a_block(case);
                    let block = closed_blocks(&l.blocks())[0].clone();
                    (l, vec![block])
                };
                let (lots, largest) = last_lots(&name, &l, &blocks, land_use, rim_zoned);
                eprintln!("LAST_LOT {name}: {lots:.0?}, the largest {largest:.0} m2");
                let wide = diameter_m >= 30.0;
                if wide && land_use == HOUSES && largest > 1_600.0 {
                    wrong.push(format!("{name}: a lot of {largest:.0} m2"));
                }
                if lots.len() != 2 {
                    wrong.push(format!("{name}: {} fillets", lots.len()));
                }
                // shops and industry have no lot on a rim: zoned or not it is unzoned curb
                let beside_unzoned = !rim_zoned || land_use != HOUSES;
                for (area, held) in lots {
                    if wide && land_use == HOUSES && !rim_zoned && area >= 1_450.0 {
                        wrong.push(format!("{name}: {area:.0} m2"));
                    }
                    if (held == 1) != (wide && beside_unzoned) {
                        wrong.push(format!("{name}: {held} points of the fillet"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

// The mark of an unzoned rim is the wide mouth's exactly from 30 m on, whatever the walks' widths,
// on a street and on gravel; the unzoned curb of a block without a circle never has it.
#[test]
fn an_unzoned_rim_is_marked_wide_from_30_m_on() {
    use crate::simulation::network::graph::SidewalkWidths;
    let marks = |l: &mut Layout| {
        let block = closed_blocks(&l.blocks())[0].clone();
        let normal = Block::new(&block.input).unwrap();
        let mut zoning = BlockZoning::whole(&side_lengths(&normal), HOUSES);
        // the first side is left unzoned too: a street's
        for (k, side) in normal.sides().iter().enumerate() {
            if k == 0 || side.rim.is_some() {
                zoning.sides[k].clear();
            }
        }
        let cut = cut_block(&block, &zoning).expect("zoned");
        let count = |mark| cut.cuts[0].unzoned.iter().filter(|&&u| u == mark).count();
        (count(UnzonedCurb::Street), count(UnzonedCurb::WideRim))
    };
    let (street, wide) = marks(&mut in_a_block(None));
    assert!(street > 0 && wide == 0, "a plain end: {street} {wide}");
    for walks in [(1.5, 1.5), (4.0, 4.0), (1.5, 4.0)] {
        for (diameter_m, gravel) in (18..=36).flat_map(|d| [(d, false), (d, true)]) {
            let mut l = in_a_block(Some((diameter_m as f32, gravel)));
            let stem = (0..l.graph.edges().len())
                .find(|&e| l.graph.edge(e).end_node == END)
                .expect("the stem");
            l.graph.edge_mut(stem).sidewalk_widths = SidewalkWidths::new(walks.0, walks.1).unwrap();
            let (street, wide) = marks(&mut l);
            let name = format!("{diameter_m} m, gravel {gravel}, walks {walks:?}: {street} {wide}");
            assert!(street > 0, "{name}");
            assert_eq!(wide > 10, diameter_m >= 30, "{name}");
            assert!(diameter_m >= 30 || wide == 0, "{name}");
        }
    }
}

// Shops and industry take the rim as unzoned curb: a rim zoned with them alone makes no cut.
#[test]
fn a_box_split_cut_takes_the_rim_as_unzoned_curb() {
    for land_use in [LandUse::CommercialLow, LandUse::IndustrialLow] {
        for case in CASES {
            let name = format!("{land_use:?} {case:?}");
            let blocks = in_a_block(Some(case)).blocks();
            let block = closed_blocks(&blocks)[0];
            let cut = zoned_whole(block, land_use);
            assert!(cut.free > 0, "{name}");
            checked(&name, block, &cut);
            let (index, _, _) = rim_side(block);
            assert_eq!(cut.cuts.len(), 1, "{name}");
            assert!(cut.cuts[0].copy.sides().iter().all(|s| s.rim.is_none()), "{name}");
            let normal = Block::new(&block.input).unwrap();
            let whole = BlockZoning::whole(&side_lengths(&normal), land_use);
            let mut alone = BlockZoning::unzoned(normal.sides().len());
            alone.sides[index] = whole.sides[index].clone();
            let cut = cut_block(block, &alone).expect("a zoned block");
            assert_eq!((cut.free, cut.cuts.len()), (0, 0), "{name}: the rim alone");
        }
    }
}

// The store of `l` and the open side its stem's west curb is on.
fn open_side(l: &mut Layout) -> (BlockStore, OpenSide) {
    finalize(&mut l.graph);
    let mut roadbed = compiled(&l.graph);
    let mut store = BlockStore::new(world());
    let rebuilt = roadbed.take_rebuilt_owners();
    store.note_rebuilt(&l.graph, &rebuilt);
    store.update(&l.graph, &roadbed);
    let (street, _) = (store.open_street_near([214_000, 150_000], 5_000, &mut Vec::new()))
        .expect("the stem's west curb");
    let side = store.open_side(street).expect("its side").canonical();
    (store, side)
}

#[test]
fn a_side_of_open_land_runs_round_the_rim_and_breaks_at_its_fillets() {
    let ends = |side: &OpenSide| -> Vec<(Point, Point)> {
        (side.pieces().into_iter())
            .map(|r| (side.edges[r.start][0], side.edges[r.end - 1][1]))
            .collect()
    };
    for case in CASES {
        let name = format!("{case:?}");
        let mut l = on_open_land(Some(case));
        let (store, side) = open_side(&mut l);
        // stem, rim, stem: the walk came back to its first edge round the plain end at the foot
        let pieces = ends(&side);
        assert_eq!(pieces.len(), 3, "{name}: {pieces:?}");
        let range = (side.pieces().into_iter())
            .find(|r| r.len() > 5)
            .expect("the rim's piece");
        let mut rim: Vec<Point> = side.edges[range.clone()].iter().map(|e| e[0]).collect();
        rim.push(side.edges[range.end - 1][1]);
        let (degrees, _) = check_rim(&name, &l, &rim);
        // the same curb as in a closed block, to the lattice
        let (closed, _) = {
            let mut l = in_a_block(Some(case));
            let blocks = l.blocks();
            let block = closed_blocks(&blocks)[0];
            check_rim(&name, &l, &side_points(block, rim_side(block).0))
        };
        assert!((degrees - closed).abs() < 0.02, "{name}: {degrees} and {closed}");

        // one line along the side zones stem, rim and stem, and gives one block of land whose
        // rim side has the centre and the cap's keys
        let line: Vec<Point> = {
            // from the foot of one stem side round the rim to the foot of the other
            let west = pieces.iter().position(|p| *p == (rim[0], rim[rim.len() - 1])).unwrap();
            let before = side.pieces()[(west + 2) % 3].clone();
            let after = side.pieces()[(west + 1) % 3].clone();
            [before, range.clone(), after]
                .into_iter()
                .flat_map(|r| {
                    let mut points: Vec<Point> =
                        side.edges[r.clone()].iter().map(|e| e[0]).collect();
                    points.push(side.edges[r.end - 1][1]);
                    points
                })
                .collect()
        };
        let mut lines = FrontageLines::new(world());
        lines.draw(LineValue::Land(HOUSES), line, None).expect("a valid line");
        let made = store.zoned_blocks(&lines, &[]);
        assert_eq!(made.defects, [], "{name}");
        check(&RoadBlocks {
            blocks: made.blocks.clone(),
            defects: Vec::new(),
        });
        assert_eq!(made.blocks.len(), 1, "{name}");
        let block = &made.blocks[0];
        let (index, zoned, centre) = rim_side(block);
        let node = l.graph.node(END).pos;
        assert_eq!(centre, [lattice(f64::from(node.x)), lattice(f64::from(node.z))], "{name}");
        assert_eq!(side_points(block, index), rim, "{name}: the curb's own vertices");
        assert_eq!(zoned.start_key, key(END, Role::CapStart, 0), "{name}");
        assert_eq!(zoned.end_key, key(END, Role::CapEnd, 0), "{name}");
        let mut keys: Vec<u64> = (block.input.sides.iter())
            .flat_map(|s| [s.start_key, s.end_key])
            .collect();
        for key in [key(END, Role::End, 0), key(END, Role::Start, 0)] {
            assert!(keys.contains(&key), "{name}: the stem's sides end at the circle's node");
        }
        keys.sort_unstable();
        let all = keys.len();
        keys.dedup();
        assert_eq!(keys.len(), all, "{name}: no two ends of one name");
        let lots = checked(&name, block, &zoned_whole(block, HOUSES));
        assert!(lots.len() >= 4, "{name}: {} lots", lots.len());
        // the street's two sides alone, as a Block click on each zones them
        let mut lines = FrontageLines::new(world());
        for r in side.pieces().into_iter().filter(|r| *r != range) {
            let mut points: Vec<Point> = side.edges[r.clone()].iter().map(|e| e[0]).collect();
            points.push(side.edges[r.end - 1][1]);
            lines.draw(LineValue::Land(HOUSES), points, None).expect("a valid line");
        }
        let made = store.zoned_blocks(&lines, &[]);
        assert_eq!(made.defects, [], "{name}: the stem alone");
        for block in &made.blocks {
            let cut = zoned_whole(block, HOUSES);
            for part in &cut.parts {
                let faults = check_parcels(&part.block, &part.cut.profile(), &cut.parcels);
                assert_eq!(faults.total(), 0, "{name}: the stem alone, {faults:?}");
            }
            assert!(cut.free > 0, "{name}: the stem alone");
        }
    }
}

// Which parts of the curb of a street with a circle at its end are zoned: the street's own two
// sides (`stem`), the rim (`rim`).
pub(super) struct Parts {
    pub(super) stem: bool,
    pub(super) rim: bool,
}

// The blocks of a street with a circle on open land with `zoned` of its curb zoned for `land_use`,
// and the rim's curb.
pub(super) fn zoned_in_parts(
    l: &mut Layout,
    zoned: &Parts,
    land_use: LandUse,
) -> (ZonedBlocks, Vec<Point>) {
    let node = l.graph.node(END).pos;
    let foot = l.graph.node(FOOT).pos;
    finalize(&mut l.graph);
    let mut roadbed = compiled(&l.graph);
    let mut store = BlockStore::new(world());
    let rebuilt = roadbed.take_rebuilt_owners();
    store.note_rebuilt(&l.graph, &rebuilt);
    store.update(&l.graph, &roadbed);
    let middle = [0.5 * (node.x + foot.x), 0.5 * (node.z + foot.z)].map(|m| lattice(f64::from(m)));
    let (street, _) = (store.open_street_near(middle, 9_000, &mut Vec::new())).expect("a curb");
    let side = store.open_side(street).expect("its side").canonical();
    let mut curb: Vec<Point> = Vec::new();
    let mut lines = FrontageLines::new(world());
    let pieces = side.pieces();
    let longest = pieces.iter().map(|r| r.len()).max();
    for r in pieces {
        let is_rim = Some(r.len()) == longest;
        let mut points: Vec<Point> = side.edges[r.clone()].iter().map(|e| e[0]).collect();
        points.push(side.edges[r.end - 1][1]);
        if is_rim {
            curb = points.clone();
        }
        if if is_rim { zoned.rim } else { zoned.stem } {
            lines.draw(LineValue::Land(land_use), points, None).expect("a valid line");
        }
    }
    (store.zoned_blocks(&lines, &[]), curb)
}

// Every way in which the zoned land of a street with a circle on open land leaves the curb: a
// side's end that no node names, a rim that is not the curb's vertex for vertex. Empty when the
// land keeps to it.
fn off_the_curb(l: &mut Layout, zoned: &Parts) -> Vec<String> {
    let (made, mut curb) = zoned_in_parts(l, zoned, HOUSES);
    let mut wrong = Vec::new();
    if !made.defects.is_empty() {
        wrong.push(format!("{:?}", made.defects));
    }
    // the ends of the zoned sides, each by its node; a side not zoned beside them ends where their
    // land does
    let mut want = Vec::new();
    if zoned.stem {
        for id in [FOOT, END] {
            want.extend([key(id, Role::Start, 0), key(id, Role::End, 0)]);
        }
    }
    if zoned.rim {
        want.extend([key(END, Role::CapStart, 0), key(END, Role::CapEnd, 0)]);
    }
    let sides = made.blocks.iter().flat_map(|b| b.input.sides.iter().map(move |s| (b, s)));
    let sides = sides.filter(|(_, s)| if s.rim.is_some() { zoned.rim } else { zoned.stem });
    for (block, s) in sides.clone() {
        for (what, held) in [("start", s.start_key), ("end", s.end_key)] {
            if !want.contains(&held) {
                wrong.push(format!("{what} of a side (rim: {}) of {:?}", s.rim.is_some(), block.origin));
            }
        }
    }
    let count = 2 * usize::from(zoned.stem) + usize::from(zoned.rim);
    if sides.count() != count {
        wrong.push(format!("not {count} sides"));
    }
    if zoned.rim && wrong.is_empty() {
        let block = made.blocks.iter().find(|b| b.input.sides.iter().any(|s| s.rim.is_some()));
        let block = block.expect("the rim's block");
        let points = side_points(block, rim_side(block).0);
        // the curb is cut where it crosses a world cell's line; a zoned block runs through it
        curb.retain(|p| points.contains(p) || p.iter().all(|v| v.rem_euclid(WORLD_CELL_MM) != 0));
        if points != curb {
            wrong.push("the rim is not the curb's".into());
        }
    }
    wrong
}

// `off_the_curb` for every diameter from 18 to 36 m by a metre, paved and gravel, with the street, the
// rim or both zoned, in `headings` directions, a third of them on a whole step from the x axis.
fn sweep(headings: u32) {
    use rayon::prelude::*;
    let cases: Vec<(u32, u32, bool)> = (0..headings)
        .flat_map(|h| (18..=36).flat_map(move |d| [(h, d, false), (h, d, true)]))
        .collect();
    let mut wrong: Vec<String> = (cases.par_iter())
        .flat_map_iter(|&(h, d, gravel)| {
            let degrees = (h * 360) as f32 / headings as f32 + if h % 3 == 0 { 0.0 } else { 1.7 };
            let zonings = [(true, true), (true, false), (false, true)];
            zonings.into_iter().flat_map(move |(stem, rim)| {
                let mut l = on_open_land_at(Some((d as f32, gravel)), degrees);
                let wrong = off_the_curb(&mut l, &Parts { stem, rim });
                let case = format!("{d} m, {degrees} degrees, gravel {gravel}, stem {stem}, rim {rim}");
                wrong.into_iter().map(move |w| format!("{case}: {w}"))
            })
        })
        .collect();
    wrong.sort();
    let some = &wrong[..wrong.len().min(20)];
    assert!(wrong.is_empty(), "{} in {} cases: {some:#?}", wrong.len(), 3 * cases.len());
}

/// `ROAD-149`, round CL1b: the zoned land of a street with a turning circle keeps the curb's own
/// vertices at the rim, whatever is zoned: every zoned side's end is its node's and the rim is the
/// curb's vertex for vertex. 1,368 cases.
#[test]
fn zoned_land_keeps_the_curbs_vertices_at_a_rim_of_any_size_and_direction() {
    sweep(12);
}

/// The same at every degree: 41,040 cases.
#[test]
#[ignore = "half a minute in debug; for a change of the zoned land's shapes"]
fn zoned_land_keeps_the_curbs_vertices_at_every_degree() {
    sweep(360);
}
