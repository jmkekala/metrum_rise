// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the chord kernel (`PARCEL-80`, round P80-L2): the hard cases of the design by their
//! coordinates, the exactness of the parts, and each outline written both ways round and from
//! other starts (turned by quarter turns, which are exact).

use super::*;
use crate::simulation::parcels::geom::{cross, dot};
use crate::simulation::parcels::land_use::LandUse;

pub(in crate::simulation::parcels) const S: bool = true;

fn industry() -> Profile {
    LandUse::IndustrialLow.profile_in_force()
}

fn houses() -> Profile {
    LandUse::ResidentialLow.profile_in_force()
}

// A wrap of land as the design's fixture: the street starts at (0, 0) m
// heading +x, legs `(length in m, street)` joined by right turns in degrees (0: none), each
// rounded at 5 m radius in samples of at most 5 degrees; the land lies on the left, 70 m deep.
// With `back_street` the back edges are a street side of their own. Returns the block maker's
// writing and the roundings the block maker marks (first and last vertex of each rounding of a
// turn of more than 45 degrees by the integer test of rule 1: `cross(a, b) < 0` and not
// `dot > 0` with `-cross <= dot`).
pub(in crate::simulation::parcels) fn wrap(
    legs: &[(f64, bool)],
    turns: &[f64],
    back_street: bool,
) -> (BlockInput, Vec<[Point; 2]>) {
    let (r, deep) = (5.0f64, 70.0f64);
    let mut chain: Vec<([f64; 2], bool)> = Vec::new();
    let mut back: Vec<[f64; 2]> = Vec::new();
    let mut arcs: Vec<(usize, usize)> = Vec::new();
    let (mut p, mut h) = ([0.0f64, 0.0], 0.0f64);
    let dir = |h: f64| [h.to_radians().cos(), -h.to_radians().sin()];
    let left = |h: f64| [h.to_radians().sin(), h.to_radians().cos()];
    for (i, &(len, street)) in legs.iter().enumerate() {
        chain.push((p, street));
        back.push([p[0] + deep * left(h)[0], p[1] + deep * left(h)[1]]);
        p = [p[0] + len * dir(h)[0], p[1] + len * dir(h)[1]];
        let turn = turns.get(i).copied().unwrap_or(0.0);
        if turn > 0.0 {
            let c = [p[0] - r * left(h)[0], p[1] - r * left(h)[1]];
            let steps = (turn / 5.0).ceil() as usize;
            arcs.push((chain.len(), chain.len() + steps));
            for k in 0..steps {
                let a = h + turn * k as f64 / steps as f64;
                chain.push(([c[0] + r * left(a)[0], c[1] + r * left(a)[1]], street));
                back.push([
                    c[0] + (r + deep) * left(a)[0],
                    c[1] + (r + deep) * left(a)[1],
                ]);
            }
            h += turn;
            p = [c[0] + r * left(h)[0], c[1] + r * left(h)[1]];
        }
    }
    chain.push((p, false));
    back.push([p[0] + deep * left(h)[0], p[1] + deep * left(h)[1]]);
    let mm = |q: [f64; 2]| {
        [
            (q[0] * 1000.0).round() as i64,
            (q[1] * 1000.0).round() as i64,
        ]
    };
    let mut input = BlockInput {
        key: 0x80C0,
        sides: vec![StreetSide {
            start_key: 11,
            end_key: 12,
            dead_end: false,
            rim: None,
        }],
        ..BlockInput::default()
    };
    for &(q, street) in &chain {
        input.outline.push(mm(q));
        input.edge_kind.push(if street {
            EdgeKind::Street
        } else {
            EdgeKind::Land
        });
        input.edge_side.push(if street { 0 } else { NO_SIDE });
    }
    let b = back.len();
    for (i, &q) in back.iter().rev().enumerate() {
        let street = back_street && i + 1 < b;
        input.outline.push(mm(q));
        input.edge_kind.push(if street {
            EdgeKind::Street
        } else {
            EdgeKind::Land
        });
        input.edge_side.push(if street { 1 } else { NO_SIDE });
    }
    if back_street {
        input.sides.push(StreetSide {
            start_key: 21,
            end_key: 22,
            dead_end: false,
            rim: None,
        });
    }
    let o = &input.outline;
    let marked = (arcs.iter())
        .filter(|&&(f, l)| {
            let (a, c) = (sub(o[f], o[f - 1]), sub(o[l + 1], o[l]));
            let (x, d) = (cross(a, c), dot(a, c));
            x < 0 && !(d > 0 && -x <= d)
        })
        .map(|&(f, l)| [o[f], o[l]])
        .collect();
    (input, marked)
}

// The block and its marks as vertex indices of the normal form.
fn made(input: &BlockInput, roundings: &[[Point; 2]]) -> (Block, Vec<(u32, u32)>) {
    let block = Block::new(input).unwrap();
    let at = |q: Point| vertex_of(block.outline(), q).unwrap() as u32;
    let marks = roundings.iter().map(|&[f, l]| (at(f), at(l))).collect();
    (block, marks)
}

// The live marks for the industry profile's width and the cut.
fn cut(block: &Block, marks: &[(u32, u32)]) -> (Vec<LiveMark>, CornerParts) {
    let profile = industry();
    let live = live_marks(block, marks, profile.rect_width);
    let parts = corner_parts(block.clone(), &live, &profile);
    (live, parts)
}

fn corner_points(block: &Block, live: &[LiveMark]) -> Vec<Point> {
    live.iter()
        .map(|m| block.outline()[m.at as usize])
        .collect()
}

fn twice_areas(cut: &CornerParts) -> Vec<i128> {
    cut.parts
        .iter()
        .map(|p| twice_area(p.block.outline()))
        .collect()
}

// The proof of a cut, exact: every part simple and of positive area; no two parts overlap;
// every chord edge has its other copy, the same two points the other way round, in another
// part; the parts' areas sum to the land's less, for each chord end that is a new point on an
// outline edge `a b`, the inward rounding's triangle `a b q` (at least 0 and under 2 mm times
// the edge); the built parcels all kept. Returns the triangles' twice areas.
fn assert_exact(land: &Block, cut: &CornerParts) -> i128 {
    let parts = &cut.parts;
    for p in parts {
        assert!(is_simple(p.block.outline()) && twice_area(p.block.outline()) > 0);
    }
    for i in 0..parts.len() {
        for j in i + 1..parts.len() {
            assert!(!polygons_overlap(
                parts[i].block.outline(),
                parts[j].block.outline()
            ));
        }
    }
    for (i, p) in parts.iter().enumerate() {
        for &e in &p.chord_edges {
            assert_eq!(p.block.edge_kinds()[e as usize], EdgeKind::Land);
            let (a, b) = p.block.edge(e as usize);
            let copies: Vec<usize> = (0..parts.len())
                .filter(|&j| {
                    j != i
                        && (parts[j].chord_edges.iter())
                            .any(|&f| parts[j].block.edge(f as usize) == (b, a))
                })
                .collect();
            assert_eq!(copies.len(), 1, "chord edge {a:?} {b:?} has one other copy");
        }
    }
    let land_pts = land.outline();
    let n = land_pts.len();
    let mut new_points: Vec<Point> = Vec::new();
    for p in parts {
        for &q in p.block.outline() {
            if vertex_of(land_pts, q).is_none() && !new_points.contains(&q) {
                new_points.push(q);
            }
        }
    }
    let mut loss = 0i128;
    for &q in &new_points {
        let (mut preds, mut succs) = (Vec::new(), Vec::new());
        for p in parts {
            let o = p.block.outline();
            if let Some(v) = vertex_of(o, q) {
                preds.push(o[(v + o.len() - 1) % o.len()]);
                succs.push(o[(v + 1) % o.len()]);
            }
        }
        if let Some(e) = (0..n).find(|&e| {
            let (a, b) = land.edge(e);
            preds.contains(&a) && succs.contains(&b)
        }) {
            let (a, b) = land.edge(e);
            let t = twice_area(&[a, b, q]);
            assert!(
                t >= 0 && t <= 2 * isqrt_len(sub(b, a)),
                "a rounding's triangle {t}"
            );
            loss += t;
        }
    }
    let sum: i128 = twice_areas(cut).iter().sum();
    assert_eq!(sum + loss, twice_area(land_pts), "the parts keep the land");
    let built: usize = parts.iter().map(|p| p.block.built().len()).sum();
    assert_eq!(built, land.built().len());
    loss
}

fn isqrt_len(d: Point) -> i128 {
    round_len(len2(d)) as i128
}

// Each hard case that a chord cuts: (name, block maker's writing, roundings).
fn cut_cases() -> Vec<(&'static str, BlockInput, Vec<[Point; 2]>)> {
    let case = |name, legs: &[(f64, bool)], turns: &[f64]| {
        let (input, roundings) = wrap(legs, turns, false);
        (name, input, roundings)
    };
    vec![
        case("130", &[(140.0, S), (140.0, S)], &[130.0]),
        case("90", &[(140.0, S), (140.0, S)], &[90.0]),
        case("50", &[(140.0, S), (140.0, S)], &[50.0]),
        case(
            "twins 40 m",
            &[(140.0, S), (40.0, S), (140.0, S)],
            &[90.0, 90.0],
        ),
        case(
            "twins 10 m",
            &[(140.0, S), (10.0, S), (140.0, S)],
            &[90.0, 90.0],
        ),
        ("facing", facing().0, facing().1),
    ]
}

#[test]
fn a_corner_of_130_degrees_is_cut_at_its_middle() {
    let (input, roundings) = wrap(&[(140.0, S), (140.0, S)], &[130.0], false);
    let (block, marks) = made(&input, &roundings);
    let (live, parts) = cut(&block, &marks);
    assert_eq!(corner_points(&block, &live), [[144_532, -2_887]]);
    // 12,972.349 and 12,972.545 m2 (the design's prototype: 12,972.4 and 12,972.5 of 25,944.9)
    assert_eq!(twice_areas(&parts), [25_944_698_541, 25_945_089_430]);
    assert!(parts.refused.is_empty());
}

#[test]
fn a_right_angle_is_cut_at_its_middle() {
    let (input, roundings) = wrap(&[(140.0, S), (140.0, S)], &[90.0], false);
    let (block, marks) = made(&input, &roundings);
    let (live, parts) = cut(&block, &marks);
    assert_eq!(corner_points(&block, &live), [[143_536, -1_464]]);
    // 11,996.322 m2 twice (the design's prototype: 11,996.3 twice)
    assert_eq!(twice_areas(&parts), [23_992_644_589, 23_992_644_589]);
}

#[test]
fn a_corner_of_50_degrees_is_cut() {
    let (input, roundings) = wrap(&[(140.0, S), (140.0, S)], &[50.0], false);
    let (block, marks) = made(&input, &roundings);
    let (live, parts) = cut(&block, &marks);
    assert_eq!(corner_points(&block, &live), [[142_113, -468]]);
    // 11,020.210 and 11,020.163 m2 (the design's prototype: 11,020.2 twice)
    assert_eq!(twice_areas(&parts), [22_040_420_220, 22_040_326_630]);
}

#[test]
fn a_turn_of_40_degrees_is_no_mark_and_the_block_comes_back_whole() {
    let (input, roundings) = wrap(&[(140.0, S), (140.0, S)], &[40.0], false);
    assert!(roundings.is_empty(), "45 degrees is the least turn");
    let (block, marks) = made(&input, &roundings);
    let (live, parts) = cut(&block, &marks);
    assert!(live.is_empty());
    assert_eq!(parts.parts.len(), 1);
    assert_eq!(parts.parts[0].block, block);
    assert!(parts.parts[0].chord_edges.is_empty());
}

#[test]
fn twin_corners_40_m_apart_are_cut_twice() {
    let (input, roundings) = wrap(&[(140.0, S), (40.0, S), (140.0, S)], &[90.0, 90.0], false);
    let (block, marks) = made(&input, &roundings);
    let (live, parts) = cut(&block, &marks);
    let mut at = corner_points(&block, &live);
    at.sort_unstable();
    assert_eq!(at, [[143_536, -48_536], [143_536, -1_464]]);
    // the two chords run apart to the back edge
    // 11,996.322, 7,192.645 and 11,996.322 m2 (the design's prototype: 11,996.3, 7,192.6 and
    // 11,996.3)
    assert_eq!(
        twice_areas(&parts),
        [23_992_644_589, 14_385_289_178, 23_992_644_589]
    );
    assert!(parts.refused.is_empty());
}

#[test]
fn twin_corners_10_m_apart_are_one_mark() {
    let (input, roundings) = wrap(&[(140.0, S), (10.0, S), (140.0, S)], &[90.0, 90.0], false);
    let (block, marks) = made(&input, &roundings);
    assert_eq!(marks.len(), 2);
    let (live, parts) = cut(&block, &marks);
    assert_eq!(corner_points(&block, &live), [[145_000, -5_000]]);
    assert_eq!(block.outline()[live[0].first as usize], roundings[0][0]);
    assert_eq!(block.outline()[live[0].last as usize], roundings[1][1]);
    // 14,892.645 and 14,192.645 m2 (the design's prototype: 14,892.6 and 14,192.6)
    assert_eq!(twice_areas(&parts), [29_785_289_178, 28_385_289_178]);
}

#[test]
fn a_stub_of_15_m_round_the_corner_is_not_live() {
    let legs = [(140.0, S), (15.0, S), (100.0, false)];
    let (input, roundings) = wrap(&legs, &[90.0, 0.0], false);
    let (block, marks) = made(&input, &roundings);
    assert_eq!(marks.len(), 1);
    assert!(live_marks(&block, &marks, industry().rect_width).is_empty());
    assert!(live_marks(&block, &marks, houses().rect_width).is_empty());
    let (_, parts) = cut(&block, &marks);
    assert_eq!(parts.parts.len(), 1);
    assert_eq!(parts.parts[0].block, block);
}

#[test]
fn one_leg_zoned_is_not_live() {
    let (input, roundings) = wrap(&[(140.0, S), (140.0, false)], &[90.0], false);
    let (block, marks) = made(&input, &roundings);
    assert_eq!(marks.len(), 1, "the road turns between two streets");
    assert!(live_marks(&block, &marks, industry().rect_width).is_empty());
    assert!(live_marks(&block, &marks, houses().rect_width).is_empty());
}

#[test]
fn a_chord_that_would_end_on_a_street_is_not_made() {
    let (input, roundings) = wrap(&[(140.0, S), (140.0, S)], &[90.0], true);
    let (block, marks) = made(&input, &roundings);
    let (live, parts) = cut(&block, &marks);
    assert_eq!(live.len(), 1);
    assert_eq!(
        chord(&block, &live[0]),
        Err(ChordRefusal::EndsOn(EdgeKind::Street))
    );
    assert_eq!(
        parts.refused,
        [([143_536, -1_464], ChordRefusal::EndsOn(EdgeKind::Street))]
    );
    assert_eq!(parts.parts.len(), 1);
    assert_eq!(parts.parts[0].block, block);
}

// A square of 10 m round `c`, counter-clockwise.
fn square(c: Point) -> BuiltParcel {
    let h = 5_000;
    BuiltParcel {
        polygon: vec![
            [c[0] - h, c[1] - h],
            [c[0] + h, c[1] - h],
            [c[0] + h, c[1] + h],
            [c[0] - h, c[1] + h],
        ],
    }
}

#[test]
fn a_built_parcel_across_the_chord_refuses_it_and_one_beside_it_goes_to_its_part() {
    let (mut input, roundings) = wrap(&[(140.0, S), (140.0, S)], &[90.0], false);
    let (block, marks) = made(&input, &roundings);
    let live = live_marks(&block, &marks, industry().rect_width);
    let c = chord(&block, &live[0]).unwrap();
    let p = block.outline()[c.at as usize];
    let middle = [(p[0] + c.end[0]) / 2, (p[1] + c.end[1]) / 2];

    // beside the chord, on the first leg's land: it goes to the part that holds that leg
    input.built = vec![square([30_000, 30_000])];
    let (block, marks) = made(&input, &roundings);
    let (_, parts) = cut(&block, &marks);
    assert_eq!(parts.parts.len(), 2);
    let homes: Vec<usize> = parts.parts.iter().map(|p| p.block.built().len()).collect();
    let leg = parts
        .parts
        .iter()
        .position(|p| vertex_of(p.block.outline(), [0, 0]).is_some());
    assert_eq!(homes.iter().sum::<usize>(), 1);
    assert_eq!(leg.map(|i| homes[i]), Some(1));
    assert_exact(&block, &parts);

    // across the chord: the land stays whole while it stands
    input.built.push(square(middle));
    let (block, marks) = made(&input, &roundings);
    let (_, parts) = cut(&block, &marks);
    assert_eq!(parts.refused, [(p, ChordRefusal::BuiltOnChord)]);
    assert_eq!(parts.parts.len(), 1);
    assert_eq!(parts.parts[0].block, block);
}

// Land of 400 x 200 m with two street corners that face each other, each rounding one edge
// of 2 m: a notch at the bottom left (street side 0, corner (99, 60) m, its chord rising 2 in
// 3 to the land's top edge at (309, 200) m) and a V notch in the right edge (street side 1,
// corner (342, 129.001) m, its ray running -x). The second chord ends on the first, at
// x = 202,501.5 mm: not a lattice point.
fn facing() -> (BlockInput, Vec<[Point; 2]>) {
    let outline: Vec<Point> = vec![
        [0, 60_000],
        [99_000, 60_000],
        [101_000, 57_000],
        [101_000, 0],
        [400_000, 0],
        [400_000, 100_000],
        [342_000, 129_001],
        [342_000, 131_001],
        [400_000, 160_000],
        [400_000, 200_000],
        [0, 200_000],
    ];
    let street = |s: u32| (EdgeKind::Street, s);
    let land = (EdgeKind::Land, NO_SIDE);
    let edges = [
        street(0),
        street(0),
        street(0),
        land,
        land,
        street(1),
        street(1),
        street(1),
        land,
        land,
        land,
    ];
    let side = |k| StreetSide {
        start_key: k,
        end_key: k + 1,
        dead_end: false,
        rim: None,
    };
    let input = BlockInput {
        key: 0xFACE,
        outline,
        edge_kind: edges.iter().map(|e| e.0).collect(),
        edge_side: edges.iter().map(|e| e.1).collect(),
        sides: vec![side(31), side(41)],
        built: Vec::new(),
        corners: Vec::new(),
    };
    let roundings = vec![
        [[99_000, 60_000], [101_000, 57_000]],
        [[342_000, 129_001], [342_000, 131_001]],
    ];
    (input, roundings)
}

#[test]
fn a_chord_that_ends_on_an_earlier_chord_puts_its_end_into_both_copies() {
    let (input, roundings) = facing();
    let (block, marks) = made(&input, &roundings);
    let (live, parts) = cut(&block, &marks);
    assert_eq!(
        corner_points(&block, &live),
        [[99_000, 60_000], [342_000, 129_001]]
    );
    assert!(parts.refused.is_empty());
    assert_eq!(parts.parts.len(), 3);
    // the first chord's far end is a lattice point of the top edge; the second's is rounded
    // inward off the first chord, and all three parts hold it
    let first_end = [309_000, 200_000];
    let holding = |q: Point| {
        (parts.parts.iter())
            .filter(|p| vertex_of(p.block.outline(), q).is_some())
            .count()
    };
    assert_eq!(holding(first_end), 2);
    let second = (parts.parts.iter())
        .flat_map(|p| p.block.outline().iter().copied())
        .find(|q| q[1] == 129_001 && q[0] < 300_000)
        .unwrap();
    assert!((202_501..=202_503).contains(&second[0]), "{second:?}");
    assert_eq!(holding(second), 3);
    assert_eq!(assert_exact(&block, &parts), 0);
}

// An L of land with one street all round it (a closed side) and its inner corner rounded by
// one edge of 2 m at (80, 80) m.
fn closed_l() -> (BlockInput, Vec<[Point; 2]>) {
    let outline: Vec<Point> = vec![
        [0, 0],
        [200_000, 0],
        [200_000, 80_000],
        [82_000, 80_000],
        [80_000, 82_000],
        [80_000, 200_000],
        [0, 200_000],
    ];
    let n = outline.len();
    let input = BlockInput {
        key: 0x10,
        outline,
        edge_kind: vec![EdgeKind::Street; n],
        edge_side: vec![0; n],
        sides: vec![StreetSide {
            start_key: 51,
            end_key: 51,
            dead_end: false,
            rim: None,
        }],
        built: Vec::new(),
        corners: Vec::new(),
    };
    (input, vec![[[82_000, 80_000], [80_000, 82_000]]])
}

#[test]
fn a_closed_side_has_a_live_mark_but_no_chord() {
    let (input, roundings) = closed_l();
    let (block, marks) = made(&input, &roundings);
    assert!(block.sides()[0].closed);
    let (live, parts) = cut(&block, &marks);
    assert_eq!(corner_points(&block, &live), [[82_000, 80_000]]);
    assert_eq!(
        parts.refused,
        [([82_000, 80_000], ChordRefusal::EndsOn(EdgeKind::Street))]
    );
    assert_eq!(parts.parts[0].block, block);
}

#[test]
fn the_parts_share_the_chord_and_keep_the_land() {
    for (name, input, roundings) in cut_cases() {
        let (block, marks) = made(&input, &roundings);
        let (live, parts) = cut(&block, &marks);
        assert!(parts.parts.len() >= 2, "{name}: cut");
        let chords: usize = parts.parts.iter().map(|p| p.chord_edges.len()).sum();
        assert!(
            chords >= 2 * live.len(),
            "{name}: every chord has two copies"
        );
        let loss = assert_exact(&block, &parts);
        eprintln!(
            "P80L2 {name}: parts {:?}, rounding loss {loss}",
            twice_areas(&parts)
        );
    }
}

// Quarter turns (exact) of a point, counter-clockwise.
fn turn(q: Point, quarters: u32) -> Point {
    (0..quarters % 4).fold(q, |p, _| [-p[1], p[0]])
}

// The block maker's writing turned by `quarters`, written clockwise when `reversed` (edge `j`
// of the reversed outline is edge `n - 2 - j` of the given one, the sides' keys change places)
// and started a third of the way round.
fn rewritten(input: &BlockInput, quarters: u32, reversed: bool) -> BlockInput {
    let n = input.outline.len();
    let mut out = input.clone();
    out.outline = input.outline.iter().map(|&q| turn(q, quarters)).collect();
    for b in &mut out.built {
        b.polygon = b.polygon.iter().map(|&q| turn(q, quarters)).collect();
    }
    if reversed {
        out.outline.reverse();
        out.edge_kind = (0..n)
            .map(|j| input.edge_kind[(2 * n - 2 - j) % n])
            .collect();
        out.edge_side = (0..n)
            .map(|j| input.edge_side[(2 * n - 2 - j) % n])
            .collect();
        for s in &mut out.sides {
            std::mem::swap(&mut s.start_key, &mut s.end_key);
        }
    }
    out.outline.rotate_left(n / 3);
    out.edge_kind.rotate_left(n / 3);
    out.edge_side.rotate_left(n / 3);
    out
}

// The products of a cut turned back by `quarters`, in a form that does not depend on where an
// outline starts: per part its outline from its smallest vertex with each edge's kind and
// chord flag, and the built parcels; the parts sorted; the corner points and the refusals.
type Ring = Vec<(Point, EdgeKind, bool)>;
type Products = (Vec<(Ring, usize)>, Vec<Point>, Vec<(Point, ChordRefusal)>);

fn products(block: &Block, live: &[LiveMark], cut: &CornerParts, quarters: u32) -> Products {
    let back = |q: Point| turn(q, 4 - quarters % 4);
    let mut parts: Vec<(Ring, usize)> = (cut.parts.iter())
        .map(|p| {
            let o = p.block.outline();
            let mut ring: Ring = (0..o.len())
                .map(|e| {
                    (
                        back(o[e]),
                        p.block.edge_kinds()[e],
                        p.chord_edges.contains(&(e as u32)),
                    )
                })
                .collect();
            let m = (0..ring.len()).min_by_key(|&i| ring[i].0).unwrap();
            ring.rotate_left(m);
            (ring, p.block.built().len())
        })
        .collect();
    parts.sort_unstable_by(|a, b| a.0.iter().map(|r| r.0).cmp(b.0.iter().map(|r| r.0)));
    let mut at: Vec<Point> = corner_points(block, live).into_iter().map(back).collect();
    at.sort_unstable();
    let refused = cut.refused.iter().map(|&(q, why)| (back(q), why)).collect();
    (parts, at, refused)
}

#[test]
fn each_outline_written_both_ways_round_and_from_other_starts_gives_the_same_parts() {
    let mut cases = cut_cases();
    let (built, roundings) = wrap(&[(140.0, S), (140.0, S)], &[90.0], false);
    let mut built = built;
    built.built = vec![square([30_000, 30_000])];
    cases.push(("90, built", built, roundings));
    for legs in [
        vec![(140.0, S), (15.0, S), (100.0, false)],
        vec![(140.0, S), (140.0, false)],
    ] {
        let (input, roundings) = wrap(&legs, &[90.0, 0.0], false);
        cases.push(("not live", input, roundings));
    }
    let (input, roundings) = wrap(&[(140.0, S), (140.0, S)], &[90.0], true);
    cases.push(("ends on a street", input, roundings));
    let (input, roundings) = closed_l();
    cases.push(("closed", input, roundings));
    let mut starts_in_a_side = 0;
    for (name, input, roundings) in cases {
        let (block, marks) = made(&input, &roundings);
        let (live, parts) = cut(&block, &marks);
        let first = products(&block, &live, &parts, 0);
        // marks are cut in the outline's order from its smallest vertex, so where two chords
        // meet a turned land may cut them the other way round: such a land is only rewritten
        // (the parts then depend on its coordinates alone, never on how it was written)
        let turns = if name == "facing" { 1 } else { 4 };
        for quarters in 0..turns {
            for reversed in [false, true] {
                let written = rewritten(&input, quarters, reversed);
                let turned: Vec<[Point; 2]> = roundings
                    .iter()
                    .map(|r| r.map(|q| turn(q, quarters)))
                    .collect();
                let (b, m) = made(&written, &turned);
                // the normal form starts inside a street side: its run passes vertex 0
                if (b.sides().iter())
                    .any(|s| s.first_edge as usize + s.edge_count as usize > b.outline().len())
                {
                    starts_in_a_side += 1;
                }
                let (l, p) = cut(&b, &m);
                assert_eq!(
                    products(&b, &l, &p, quarters),
                    first,
                    "{name}, {quarters} quarters, reversed {reversed}"
                );
            }
        }
    }
    assert!(
        starts_in_a_side > 0,
        "some writing starts the normal form inside a side"
    );
}
