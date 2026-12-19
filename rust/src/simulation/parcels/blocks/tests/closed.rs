// SPDX-License-Identifier: GPL-3.0-or-later

//! Closed blocks on hand-made layouts: counts, kinds, sides, dead-end marks and keys, and the
//! worked examples of `docs/parcels.md` section 3.9.

use super::super::super::generate::Rng;
use super::super::super::geom::{cross, len2, sub};
use super::super::super::types::StreetSide;
use super::super::keys::{anchor, closed_block_key};
use super::*;
use crate::simulation::network::roadbed::fixtures::converted_ring;
use crate::simulation::network::types::EdgeClass;

/// The block of four streets of section 3.9, example 1: corners at nodes [10] (0, 0),
/// [11] (120, 0), [13] (0, 80) and [14] (120, 80), every street running 60 m on past its two
/// corners to a road end (nodes 20 to 27).
pub(in super::super) fn four_streets() -> Layout {
    let mut l = Layout::new();
    l.node(10, 0.0, 0.0);
    l.node(11, 120.0, 0.0);
    l.node(13, 0.0, 80.0);
    l.node(14, 120.0, 80.0);
    for (id, x, z) in [
        (20, -60.0, 0.0),
        (21, 180.0, 0.0),
        (22, -60.0, 80.0),
        (23, 180.0, 80.0),
        (24, 0.0, -60.0),
        (25, 0.0, 140.0),
        (26, 120.0, -60.0),
        (27, 120.0, 140.0),
    ] {
        l.node(id, x, z);
    }
    for (a, b) in [
        (20, 10),
        (10, 11),
        (11, 21),
        (22, 13),
        (13, 14),
        (14, 23),
        (24, 10),
        (10, 13),
        (13, 25),
        (26, 11),
        (11, 14),
        (14, 27),
    ] {
        l.road(a, b);
    }
    l
}

// The layout of [`four_streets`] with its roads given by `roads`, in that order.
fn four_streets_with(roads: &[(u32, u32)]) -> Layout {
    let mut l = Layout::new();
    for (id, x, z) in [
        (10, 0.0, 0.0),
        (11, 120.0, 0.0),
        (13, 0.0, 80.0),
        (14, 120.0, 80.0),
        (20, -60.0, 0.0),
        (21, 180.0, 0.0),
        (22, -60.0, 80.0),
        (23, 180.0, 80.0),
        (24, 0.0, -60.0),
        (25, 0.0, 140.0),
        (26, 120.0, -60.0),
        (27, 120.0, 140.0),
        (30, 60.0, 0.0),
        (31, 60.0, 80.0),
        (32, 60.0, -60.0),
        (40, 60.0, 0.0),
        (41, 60.0, 40.0),
    ] {
        // nodes 30 and 40 stand at one place: a layout uses one of them
        if roads.iter().any(|&(a, b)| a == id || b == id) {
            l.node(id, x, z);
        }
    }
    for &(a, b) in roads {
        l.road(a, b);
    }
    l
}

const OUTER: [(u32, u32); 11] = [
    (20, 10),
    (11, 21),
    (22, 13),
    (13, 14),
    (14, 23),
    (24, 10),
    (10, 13),
    (13, 25),
    (26, 11),
    (11, 14),
    (14, 27),
];

fn side(block: &RoadBlock, start_key: u64) -> &StreetSide {
    block
        .input
        .sides
        .iter()
        .find(|s| s.start_key == start_key)
        .unwrap_or_else(|| panic!("no side starts with key {start_key:016x}"))
}

fn block_key(block: &RoadBlock) -> u64 {
    let mut keys: Vec<u64> = block
        .input
        .sides
        .iter()
        .flat_map(|s| [s.start_key, s.end_key])
        .collect();
    closed_block_key(&mut keys)
}

#[test]
fn a_block_of_four_streets_has_four_sides_between_its_corner_nodes() {
    let blocks = four_streets().blocks();
    assert_eq!(causes(&blocks), []);
    let closed = closed_blocks(&blocks);
    assert_eq!(closed.len(), 1);
    let block = closed[0];
    // four curb returns of four chords and four straight curbs: 20 vertices
    assert_eq!(kinds(block), "c4 s1 c4 s1 c4 s1 c4 s1");
    assert_eq!(block.origin, [0, 0]);
    let outline = &block.input.outline;
    assert_eq!(outline[0], [5_000, 7_000]);
    // the south curb runs 5 m from the street's centre line, between the corners' returns
    assert_eq!((outline[4], outline[5]), ([7_000, 5_000], [113_000, 5_000]));
    assert_eq!(
        (outline[9], outline[10]),
        ([115_000, 7_000], [115_000, 73_000])
    );
    assert_eq!(
        (outline[14], outline[15]),
        ([113_000, 75_000], [7_000, 75_000])
    );
    assert_eq!((outline[19], outline[0]), ([5_000, 73_000], [5_000, 7_000]));

    // section 3.9, example 1: the south side runs from [10] to [11]
    assert_eq!(block.input.sides.len(), 4);
    for (from, to) in [(10, 11), (11, 14), (14, 13), (13, 10)] {
        let s = side(block, key(from, Role::Start, 0));
        assert_eq!(s.end_key, key(to, Role::End, 0));
        assert!(!s.dead_end);
    }
    assert_eq!(key(10, Role::Start, 0), anchor(0x4E0D, 10, 0));
    assert_eq!(key(11, Role::End, 0), anchor(0x4E0D, 11, 1 << 32));
    let south = side(block, key(10, Role::Start, 0));
    let first = block.input.sides.iter().position(|s| s == south).unwrap() as u32;
    assert_eq!(block.input.edge_side[4], first);
    assert_eq!(block.input.key, block_key(block));
}

#[test]
fn a_side_street_across_the_road_changes_no_key_and_no_vertex() {
    // section 3.9, example 2: node [30] splits the south street, a street leaves it southward
    let before = four_streets().blocks();
    let mut roads = OUTER.to_vec();
    roads.extend([(10, 30), (30, 11), (30, 32)]);
    let after = four_streets_with(&roads).blocks();
    assert_eq!(causes(&after), []);
    let (was, is) = (closed_blocks(&before), closed_blocks(&after));
    // the two blocks south of the street are large land; the block of four streets is the same
    assert_eq!((was.len(), is.len()), (1, 1));
    assert_eq!(was[0], is[0]);
}

#[test]
fn a_street_through_the_block_makes_two_blocks_with_new_keys() {
    // section 3.9, example 3: a street from [30] (60, 0) to [31] (60, 80)
    let before = four_streets().blocks();
    let mut roads: Vec<(u32, u32)> = OUTER.iter().copied().filter(|&r| r != (13, 14)).collect();
    roads.extend([(10, 30), (30, 11), (13, 31), (31, 14), (30, 31)]);
    let after = four_streets_with(&roads).blocks();
    assert_eq!(causes(&after), []);
    let closed = closed_blocks(&after);
    assert_eq!(closed.len(), 2);
    let (west, east) = (closed[0], closed[1]);
    assert_eq!(kinds(west), "c4 s1 c4 s1 c4 s1 c4 s1");
    assert_eq!(kinds(east), "c4 s1 c4 s1 c4 s1 c4 s1");
    assert_eq!(west.input.outline[5], [53_000, 5_000]);
    assert_eq!(east.input.outline[0], [65_000, 7_000]);
    // the west block's south side still starts at [10]; its end is the new corner
    let south = side(west, key(10, Role::Start, 0));
    assert_eq!(south.end_key, key(30, Role::End, 0));
    let old = closed_blocks(&before)[0].input.key;
    assert!(west.input.key != old && east.input.key != old && west.input.key != east.input.key);
    assert_eq!(west.input.key, block_key(west));
}

// The roads of section 3.9, example 4: a dead-end road from [40] (60, 0) to its end [41]
// (60, 40). The south street's west half is given before its east half when `west_first`.
fn dead_end_roads(west_first: bool) -> Vec<(u32, u32)> {
    let mut roads = if west_first {
        vec![(10, 40), (40, 11)]
    } else {
        vec![(40, 11), (10, 40)]
    };
    roads.extend(OUTER);
    roads.push((40, 41));
    roads
}

// The five sides of example 4 as (start, end) keys, with `west` and `east` the visit numbers of
// the two passes through [40].
fn dead_end_sides(west: u32, east: u32) -> [(u64, u64); 5] {
    [
        // [10] to [40]
        (key(10, Role::Start, 0), key(40, Role::End, west)),
        // up the road's west side from [40] to [41]
        (key(40, Role::Start, west), key(41, Role::End, 0)),
        // the cap
        (key(41, Role::CapStart, 0), key(41, Role::CapEnd, 0)),
        // down its east side from [41] to [40]
        (key(41, Role::Start, 0), key(40, Role::End, east)),
        // [40] to [11]
        (key(40, Role::Start, east), key(11, Role::End, 0)),
    ]
}

#[test]
fn a_dead_end_road_into_the_block_gives_five_sides_and_a_cap() {
    let blocks = four_streets_with(&dead_end_roads(true)).blocks();
    assert_eq!(causes(&blocks), []);
    let closed = closed_blocks(&blocks);
    assert_eq!(closed.len(), 1);
    let block = closed[0];
    // the cap's half circle of 5 m keeps every sample: 32 edges of half a metre
    assert_eq!(
        kinds(block),
        "c4 s1 c4 s1 s32 s1 c4 s1 c4 s1 c4 s1 c4 s1".replace("s1 s32 s1", "s34")
    );
    assert_eq!(block.input.outline.len(), 63);
    // the three sides of the block that the road does not touch, and the five of example 4;
    // [40]'s arm with the smallest edge id is the west one, which puts the west pass first
    assert_eq!(block.input.sides.len(), 8);
    for (index, (start, end)) in dead_end_sides(0, 1).into_iter().enumerate() {
        let s = side(block, start);
        assert_eq!(s.end_key, end, "side {index}");
        assert_eq!(s.dead_end, index == 2, "side {index}");
    }
    // the cap is a side of its own: the 1 m arm runs before and after it belong to the road's
    // two ordinary sides
    let cap = side(block, key(41, Role::CapStart, 0));
    let cap_index = block.input.sides.iter().position(|s| s == cap).unwrap() as u32;
    let cap_edges = block
        .input
        .edge_side
        .iter()
        .filter(|&&s| s == cap_index)
        .count();
    assert_eq!(cap_edges, 32);
    assert_eq!(block.input.key, block_key(block));
}

#[test]
fn the_visit_numbers_follow_the_arm_with_the_smallest_edge_id() {
    // the same roads with the south street's east half given first: the east arm of [40] now
    // has the smallest edge id, the east pass is the first, and nothing else changes
    let west_first = four_streets_with(&dead_end_roads(true)).blocks();
    let east_first = four_streets_with(&dead_end_roads(false)).blocks();
    let (a, b) = (closed_blocks(&west_first)[0], closed_blocks(&east_first)[0]);
    assert_eq!(a.input.outline, b.input.outline);
    assert_eq!(a.input.edge_kind, b.input.edge_kind);
    for (start, end) in dead_end_sides(1, 0) {
        assert_eq!(side(b, start).end_key, end);
    }
    // the block's key folds the same eight keys of [40] either way
    assert_eq!(a.input.key, b.input.key);
}

#[test]
fn two_orders_of_edits_give_the_same_blocks() {
    let want = four_streets().blocks();
    // every road drawn the other way, the roads in the opposite order
    let mut l = Layout::new();
    for (id, x, z) in [
        (10, 0.0, 0.0),
        (11, 120.0, 0.0),
        (13, 0.0, 80.0),
        (14, 120.0, 80.0),
        (20, -60.0, 0.0),
        (21, 180.0, 0.0),
        (22, -60.0, 80.0),
        (23, 180.0, 80.0),
        (24, 0.0, -60.0),
        (25, 0.0, 140.0),
        (26, 120.0, -60.0),
        (27, 120.0, 140.0),
    ] {
        l.node(id, x, z);
    }
    let mut roads = OUTER.to_vec();
    roads.push((10, 11));
    for &(a, b) in roads.iter().rev() {
        l.road(b, a);
    }
    let got = l.blocks();
    assert_eq!(got, want);
    assert!(!want.blocks.is_empty());
}

#[test]
fn the_order_of_the_chains_does_not_matter() {
    let mut l = four_streets_with(&dead_end_roads(true));
    finalize(&mut l.graph);
    let roadbed = compiled(&l.graph);
    let want = blocks_with_large_land(&l.graph, &roadbed, &world());
    let mut defects = Vec::new();
    let mut gathered = super::super::chains::gather(&l.graph, &roadbed, &mut defects);
    assert!(defects.is_empty());
    let mut r = Rng::for_case(0xB2_C4, 0);
    for _ in 0..8 {
        for i in (1..gathered.chains.len()).rev() {
            gathered.chains.swap(i, r.below(i as u64 + 1) as usize);
        }
        let got = super::super::blocks_of_chains_with_large_land(&gathered, &world(), Vec::new());
        assert_eq!(got, want);
    }
}

#[test]
fn a_side_without_a_sidewalk_is_a_land_edge() {
    // the street from [10] to [11] runs east; the block lies on the side buildings call -1
    let layout = |side: i8| {
        let mut l = four_streets_with(&OUTER);
        l.road_with(10, 11, without_sidewalk(side));
        l.blocks()
    };
    // the far side loses its sidewalk: this block is as it was
    let far = layout(1);
    assert_eq!(causes(&far), []);
    let base = four_streets_with(&{
        let mut roads = OUTER.to_vec();
        roads.push((10, 11));
        roads
    })
    .blocks();
    let (was, is) = (closed_blocks(&base)[0], closed_blocks(&far)[0]);
    assert_eq!(is.input, was.input);

    // this side loses it: the south edge is a land edge on the shoulder's line, the two corners
    // beside it are still curb returns (one street is enough), and three sides are left
    let near = layout(-1);
    assert_eq!(causes(&near), []);
    let block = closed_blocks(&near)[0];
    assert_eq!(block.input.sides.len(), 3);
    let south: Vec<usize> = (0..block.input.outline.len())
        .filter(|&e| block.input.edge_kind[e] == EdgeKind::Land)
        .collect();
    assert_eq!(south.len(), 1, "{}", kinds(block));
    let (a, b) = Block::new(&block.input).unwrap().edge(south[0]);
    assert_eq!(a[1], b[1]);
    assert!(
        a[1] < 5_000 && a[1] > 3_500,
        "the shoulder ends nearer the road: {}",
        a[1]
    );
    // the west side now ends at [10] where the street it met is no street: still at the corner
    assert_eq!(
        side(block, key(13, Role::Start, 0)).end_key,
        key(10, Role::End, 0)
    );
    assert_eq!(
        side(block, key(11, Role::Start, 0)).end_key,
        key(14, Role::End, 0)
    );
}

#[test]
fn corners_between_two_roads_without_sidewalks_are_land() {
    // both streets at [10] lose the sidewalk on the block's side: the corner is no curb return
    let mut l = four_streets_with(&OUTER);
    l.road_with(10, 11, without_sidewalk(-1));
    // the street from [10] to [13] runs north (+z): the block lies on its side 1
    l.graph.edge_mut(6).sidewalks = SidewalkSides::of_ends(false, true);
    let blocks = l.blocks();
    assert_eq!(causes(&blocks), []);
    let block = closed_blocks(&blocks)[0];
    assert_eq!(block.input.sides.len(), 2);
    assert_eq!(
        block
            .input
            .edge_kind
            .iter()
            .filter(|&&k| k == EdgeKind::CurbReturn)
            .count(),
        12,
        "{}",
        kinds(block)
    );
}

#[test]
fn a_grid_of_four_blocks_turns_its_sides_at_the_outer_bends() {
    // nodes 1 to 9 at x = 0, 100, 200 and z = 0, 80, 160; the corners of the grid are bends
    let mut l = Layout::new();
    for j in 0..3 {
        for i in 0..3 {
            l.node(1 + i + 3 * j, 100.0 * i as f32, 80.0 * j as f32);
        }
    }
    for j in 0..3 {
        for i in 0..3 {
            let id = 1 + i + 3 * j;
            if i < 2 {
                l.road(id, id + 1);
            }
            if j < 2 {
                l.road(id, id + 3);
            }
        }
    }
    let blocks = l.blocks();
    assert_eq!(causes(&blocks), []);
    let closed = closed_blocks(&blocks);
    assert_eq!(closed.len(), 4);
    // ordered by smallest vertex: south-west, north-west, south-east, north-east
    let south_west = closed[0];
    // The bend at node 1 turns 90 degrees: a street corner (section 3.9, "A tight turn", round
    // B), its inside rounded as a curb return. Four curb returns (the bend, the two T
    // junctions and the crossing) and four sides, as a block of four streets: the west street
    // from the T at node 4 down to the bend, the south street from the bend to the T at node
    // 2. Before round B the bend was no corner, and one side ran round it from node 4 to
    // node 2.
    assert_eq!(south_west.input.outline[0], [5_000, 7_000]);
    assert_eq!(south_west.input.outline[1], [5_081, 6_437]);
    assert_eq!(south_west.input.sides.len(), 4);
    assert_eq!(kinds(south_west), "c4 s1 c4 s1 c4 s1 c4 s1");
    for (from, to) in [(4, 1), (1, 2), (2, 5), (5, 4)] {
        assert_eq!(side(south_west, key(from, Role::Start, 0)).end_key, key(to, Role::End, 0));
    }
    for block in &closed {
        assert_eq!(block.input.sides.len(), 4);
        assert_eq!(block.input.outline.len(), 20);
    }
    // four blocks, four keys
    let mut keys: Vec<u64> = closed.iter().map(|b| b.input.key).collect();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), 4);
}

// The four streets with the north one an arc of `radius` metres through its two corners,
// bulging north, drawn in steps of about 4 m. Returns the layout, the arc's edge and its centre.
fn curved_north(radius: f64) -> (Layout, usize, [f64; 2]) {
    let mut l = four_streets_with(
        &OUTER
            .iter()
            .copied()
            .filter(|&r| r != (13, 14))
            .chain([(10, 11)])
            .collect::<Vec<_>>(),
    );
    let centre = [60.0, 80.0 - (radius * radius - 3600.0).sqrt()];
    let half = (60.0 / radius).asin();
    let steps = (2.0 * half * radius / 4.0).ceil() as u32;
    let arc: Vec<_> = (0..=steps)
        .map(|i| {
            let angle =
                std::f64::consts::FRAC_PI_2 + half - 2.0 * half * f64::from(i) / f64::from(steps);
            match i {
                0 => l.graph.node(13).pos,
                _ if i == steps => l.graph.node(14).pos,
                _ => point(
                    (centre[0] + radius * angle.cos()) as f32,
                    (centre[1] + radius * angle.sin()) as f32,
                    false,
                ),
            }
        })
        .collect();
    let mut edge = road_edge(13, 14, arc, 7.0);
    edge.fwd_lanes = 1;
    edge.bkw_lanes = 1;
    let edge = l.graph.add_edge(edge);
    (l, edge, centre)
}

#[test]
fn a_curved_street_keeps_the_roads_own_points_thinned_by_the_sag() {
    // A block 300 m wide whose north street swings 20 m north and back between x = 70 and
    // x = 230, drawn in steps of 4 m: the block lies outside the bend where the swing begins
    // and ends, and inside it in the middle. The curve keeps 70 m from the junctions, clear of
    // the knots their height profiles add (see the next test).
    let mut l = Layout::new();
    for (id, x, z) in [
        (10, 0.0, 0.0),
        (11, 300.0, 0.0),
        (13, 0.0, 80.0),
        (14, 300.0, 80.0),
    ] {
        l.node(id, x, z);
    }
    for (id, x, z) in [
        (20, -60.0, 0.0),
        (21, 360.0, 0.0),
        (22, -60.0, 80.0),
        (23, 360.0, 80.0),
        (24, 0.0, -60.0),
        (25, 0.0, 140.0),
        (26, 300.0, -60.0),
        (27, 300.0, 140.0),
    ] {
        l.node(id, x, z);
    }
    for &(a, b) in OUTER.iter().filter(|&&r| r != (13, 14)).chain(&[(10, 11)]) {
        l.road(a, b);
    }
    let mut line = vec![l.graph.node(13).pos];
    line.extend((0..=40).map(|i| {
        let t = f64::from(i) / 40.0;
        let swing = 20.0 * (std::f64::consts::PI * t).sin().powi(2);
        point(70.0 + 160.0 * t as f32, 80.0 + swing as f32, false)
    }));
    line.push(l.graph.node(14).pos);
    let mut edge = road_edge(13, 14, line, 7.0);
    edge.fwd_lanes = 1;
    edge.bkw_lanes = 1;
    let edge = l.graph.add_edge(edge);
    let blocks = l.blocks();
    assert_eq!(causes(&blocks), []);
    let closed = closed_blocks(&blocks);
    assert_eq!(closed.len(), 1);
    let block = closed[0];
    assert_eq!(block.input.sides.len(), 4);
    let north = side(block, key(14, Role::Start, 0));
    assert_eq!(north.end_key, key(13, Role::End, 0));
    let index = block.input.sides.iter().position(|s| s == north).unwrap() as u32;
    let n = block.input.outline.len();
    // the side's vertices, in the block's direction: from east to west
    let mut kept: Vec<Point> = Vec::new();
    for e in (0..n).filter(|&e| block.input.edge_side[e] == index) {
        kept.extend([block.input.outline[e], block.input.outline[(e + 1) % n]]);
    }
    kept.dedup();

    // The span's chain on this side: it runs east along the first slot, the road to its north.
    let roadbed = compiled(&l.graph);
    let mesh = roadbed.span_piece(edge).unwrap().mesh();
    let raw: Vec<Point> = mesh.outer_chains()[0]
        .vertices()
        .iter()
        .map(|&v| {
            let p = mesh.positions()[v as usize];
            [super::super::lattice(p.x), super::super::lattice(p.z)]
        })
        .collect();
    // every kept vertex between the span's ends is one of the chain's own
    let inside: Vec<Point> = kept
        .iter()
        .copied()
        .filter(|p| p[0] > raw[0][0] && p[0] < raw[raw.len() - 1][0])
        .collect();
    assert!(inside.iter().all(|p| raw.contains(p)));
    // every chain vertex lies on the thinned curb, or north of it (on the road's side) by at
    // most the curb sag, or south of it within the lattice rounding
    let mut greatest: f64 = 0.0;
    for p in &raw {
        let chord = kept
            .windows(2)
            .find(|w| w[1][0] <= p[0] && p[0] <= w[0][0])
            .unwrap();
        // the block's direction is westward here: the road is on the chord's right
        let off = cross(sub(chord[1], chord[0]), sub(*p, chord[0])) as f64
            / (len2(sub(chord[1], chord[0])) as f64).sqrt();
        assert!(
            (-50.0..=1.5).contains(&off),
            "{p:?} is {off} mm off {chord:?}"
        );
        greatest = greatest.max(-off);
    }
    // the rule is used to its limit somewhere, and thins: fewer vertices than the chain has
    assert!(greatest > 25.0, "greatest sag {greatest} mm");
    assert!(
        inside.len() < raw.len() - 2,
        "{} of {}",
        inside.len(),
        raw.len()
    );
    // outside the bend nothing can be thinned: there the kept vertices are the chain's, one for
    // one. The swing begins concave towards the block, between x = 70 and x = 110.
    let outside = |p: &&Point| p[0] > 74_000 && p[0] < 106_000;
    assert_eq!(
        inside.iter().filter(outside).count(),
        raw.iter().filter(outside).count()
    );
    assert!(raw.iter().filter(outside).count() >= 6);
}

#[test]
fn a_step_back_of_the_roadbeds_chain_is_taken_out() {
    // On a bend of 100 m radius the roadbed's own inner chain runs backwards for a few
    // decimetres: near a junction the height profile adds knots every 2 m, and where one falls
    // a few centimetres beside a knot of the line, the two rows cross on the inside of the bend.
    // The chain then crosses itself. The block maker cuts the two rows' edges at their crossing
    // (section 3.3), and the block is made.
    let (mut l, edge, _) = curved_north(100.0);
    let blocks = l.blocks();
    let roadbed = compiled(&l.graph);
    let mesh = roadbed.span_piece(edge).unwrap().mesh();
    // the arc runs east and so does its inner chain, the first slot's: a step west is a fold
    let raw: Vec<Point> = mesh.outer_chains()[0]
        .vertices()
        .iter()
        .map(|&v| {
            let p = mesh.positions()[v as usize];
            [super::super::lattice(p.x), super::super::lattice(p.z)]
        })
        .collect();
    let folds = raw
        .windows(2)
        .filter(|pair| pair[1][0] < pair[0][0])
        .count();
    // this layout folds four times today; if the roadbed stops folding, the block is made all
    // the same and only this count needs a new look
    assert_eq!(folds, 4);
    assert_eq!(causes(&blocks), []);
    let closed = closed_blocks(&blocks);
    assert_eq!(closed.len(), 1);
    let block = closed[0];
    let north = side(block, key(14, Role::Start, 0));
    assert_eq!(north.end_key, key(13, Role::End, 0));
    // The curb still follows the chain: no chain vertex is more than the rounding on the
    // land's side of it, or more than the curb sag on the road's side, but for the vertices of
    // a step, which lie up to 8 mm inside the road themselves.
    let index = block.input.sides.iter().position(|s| s == north).unwrap() as u32;
    let n = block.input.outline.len();
    let mut kept: Vec<Point> = Vec::new();
    for e in (0..n).filter(|&e| block.input.edge_side[e] == index) {
        kept.extend([block.input.outline[e], block.input.outline[(e + 1) % n]]);
    }
    kept.dedup();
    for p in &raw {
        let chord = kept
            .windows(2)
            .find(|w| w[1][0] <= p[0] && p[0] <= w[0][0])
            .unwrap();
        let off = cross(sub(chord[1], chord[0]), sub(*p, chord[0])) as f64
            / (len2(sub(chord[1], chord[0])) as f64).sqrt();
        assert!(
            (-58.0..=1.5).contains(&off),
            "{p:?} is {off} mm off {chord:?}"
        );
    }
}

#[test]
fn a_bridge_takes_no_land_and_closes_no_block() {
    // the north street of the four is a bridge: the land under its deck is one with the land
    // north of it, so the four streets enclose nothing. The grounded pieces close their
    // outlines across the bridge's two mouths with wall runs, and every chain finds its next.
    let mut l = four_streets_with(
        &OUTER
            .iter()
            .copied()
            .filter(|&r| r != (13, 14))
            .chain([(10, 11)])
            .collect::<Vec<_>>(),
    );
    l.road_with(13, 14, |edge| edge.class = EdgeClass::Bridge);
    let blocks = l.blocks();
    assert_eq!(causes(&blocks), []);
    assert_eq!(closed_blocks(&blocks).len(), 0);
}

#[test]
fn a_roundabouts_island_is_no_block() {
    // four arms on a ring of 40 m: the ring is closed to buildings, so its island has no
    // street edge; the land between the arms is large land
    let (graph, _) = converted_ring(40.0, &[0.0, 90.0, 180.0, 270.0], (1, 1), false).unwrap();
    let roadbed = compiled(&graph);
    let blocks = blocks_with_large_land(&graph, &roadbed, &world());
    check(&blocks);
    assert_eq!(causes(&blocks), []);
    assert_eq!(closed_blocks(&blocks).len(), 0);
}

// The block of four streets with its south street kinked at node [30] (60, -`dip`): the road
// turns there by `2 atan(dip / 60)` towards the block. With `side_street`, node [32] stands
// half way from [10] to [30] and a street leaves it south to [33] (30, -60), on the far
// side of the road. With `reversed`, the roads are given in the opposite order and each drawn
// the other way.
fn kinked(dip: f32, side_street: bool, reversed: bool) -> Layout {
    let mut l = Layout::new();
    let mut nodes = vec![
        (10, 0.0, 0.0),
        (11, 120.0, 0.0),
        (13, 0.0, 80.0),
        (14, 120.0, 80.0),
        (20, -60.0, 0.0),
        (21, 180.0, 0.0),
        (22, -60.0, 80.0),
        (23, 180.0, 80.0),
        (24, 0.0, -60.0),
        (25, 0.0, 140.0),
        (26, 120.0, -60.0),
        (27, 120.0, 140.0),
        (30, 60.0, -dip),
    ];
    let mut roads = OUTER.to_vec();
    if side_street {
        nodes.extend([(32, 30.0, -dip / 2.0), (33, 30.0, -60.0)]);
        roads.extend([(10, 32), (32, 30), (32, 33)]);
    } else {
        roads.push((10, 30));
    }
    roads.push((30, 11));
    for (id, x, z) in nodes {
        l.node(id, x, z);
    }
    if reversed {
        roads.reverse();
    }
    for (a, b) in roads {
        if reversed {
            l.road(b, a);
        } else {
            l.road(a, b);
        }
    }
    l
}

// The south sides of the kinked block, as (start key, end key), in the block's order.
fn south_sides(block: &RoadBlock) -> Vec<(u64, u64)> {
    let ends = [key(10, Role::Start, 0), key(30, Role::Start, 0)];
    (block.input.sides.iter())
        .filter(|s| ends.contains(&s.start_key))
        .map(|s| (s.start_key, s.end_key))
        .collect()
}

/// Section 3.9, "A tight turn" (round B, `PARCEL-23`): where the road turns by more than 45
/// degrees at a bend towards the block, the bend's sector is a curb return and the side ends
/// and starts again at the bend's node, keyed as at any street corner; a turn of 45 degrees or
/// less leaves one side round the bend.
#[test]
fn a_tight_turn_parts_the_street_side_and_a_gentle_one_does_not() {
    // 50 and 40 degrees
    for (dip, tight) in [(27.98, true), (21.84, false)] {
        let blocks = kinked(dip, false, false).blocks();
        assert_eq!(causes(&blocks), []);
        let closed = closed_blocks(&blocks);
        assert_eq!(closed.len(), 1, "{dip}");
        let block = closed[0];
        let want = if tight {
            vec![
                (key(10, Role::Start, 0), key(30, Role::End, 0)),
                (key(30, Role::Start, 0), key(11, Role::End, 0)),
            ]
        } else {
            vec![(key(10, Role::Start, 0), key(11, Role::End, 0))]
        };
        assert_eq!(south_sides(block), want, "{dip}");
        assert_eq!(block.input.sides.len(), 4 + usize::from(tight), "{dip}");
        let returns = (block.input.edge_kind.iter())
            .filter(|&&k| k == EdgeKind::CurbReturn)
            .count();
        // the four corners' returns, and the bend's when it is tight
        assert_eq!(returns > 16, tight, "{dip}: {}", kinds(block));
        assert_eq!(block.input.key, block_key(block));
    }
}

// A block's key and its sides' (start key, end key, dead end), the sides sorted.
type BlockKeys = (u64, Vec<(u64, u64, bool)>);

// The keys of `blocks`, in key order.
fn sorted_keys<'a>(blocks: impl IntoIterator<Item = &'a RoadBlock>) -> Vec<BlockKeys> {
    let mut keys: Vec<BlockKeys> = (blocks.into_iter())
        .map(|b| {
            let mut sides: Vec<(u64, u64, bool)> = (b.input.sides.iter())
                .map(|s| (s.start_key, s.end_key, s.dead_end))
                .collect();
            sides.sort_unstable();
            (b.input.key, sides)
        })
        .collect();
    keys.sort_unstable();
    keys
}

/// The two sides of a tight turn do not depend on the order the roads were drawn in or the
/// way each was drawn (the keys: a slanted road drawn the other way may round its curb's
/// vertices to other millimetres, at the branch point too), nor on the order of the chains
/// (where each loop's walk begins: the blocks whole).
#[test]
fn a_tight_turns_sides_do_not_depend_on_the_order_of_roads_or_chains() {
    let want = kinked(27.98, false, false).blocks();
    // each closed block's key and its sides' keys, in key order (the blocks are ordered by their
    // least vertex and the sides by their first vertex, which a millimetre can move); the large
    // land round the layout is left out: with every road drawn the other way one of its parts
    // pairs its side ends otherwise, at the branch point too (round B, 20.30; `PARCEL-32`)
    let keys = |blocks: &RoadBlocks| sorted_keys(closed_blocks(blocks));
    let reversed = kinked(27.98, false, true).blocks();
    assert_eq!(keys(&reversed), keys(&want));
    assert_eq!(south_sides(closed_blocks(&want)[0]).len(), 2);
    let mut l = kinked(27.98, false, false);
    finalize(&mut l.graph);
    let roadbed = compiled(&l.graph);
    let mut defects = Vec::new();
    let mut gathered = super::super::chains::gather(&l.graph, &roadbed, &mut defects);
    assert!(defects.is_empty());
    let mut r = Rng::for_case(0xB2_C5, 0);
    for _ in 0..8 {
        for i in (1..gathered.chains.len()).rev() {
            gathered.chains.swap(i, r.below(i as u64 + 1) as usize);
        }
        let got = super::super::blocks_of_chains_with_large_land(&gathered, &world(), Vec::new());
        assert_eq!(got, want);
    }
}

/// An edit on the road away from a tight turn (a street leaving the kinked road on its far
/// side, half way between [10] and the turn) changes neither side's keys, nor the block, nor its
/// parcels.
#[test]
fn an_edit_away_from_a_tight_turn_keeps_its_sides_and_parcels() {
    use super::super::super::types::Profile;
    use super::super::split_road_block;
    use crate::simulation::parcels::fixtures::RECORDED_INDUSTRY;
    let before = kinked(27.98, false, false).blocks();
    let after = kinked(27.98, true, false).blocks();
    assert_eq!(causes(&after), []);
    let (was, is) = (closed_blocks(&before), closed_blocks(&after));
    assert_eq!((was.len(), is.len()), (1, 1));
    assert_eq!(south_sides(is[0]), south_sides(was[0]));
    assert_eq!(is[0], was[0]);
    for profile in [Profile::HOUSES, RECORDED_INDUSTRY] {
        assert_eq!(
            split_road_block(is[0], &profile),
            split_road_block(was[0], &profile)
        );
    }
}

// The outer street corners `block` carries, each as its first and last vertex on the world
// lattice.
fn world_marks(block: &RoadBlock) -> Vec<[Point; 2]> {
    let o = block.origin;
    (block.input.corners.iter())
        .map(|c| c.map(|p| [p[0] + o[0], p[1] + o[1]]))
        .collect()
}

/// Section 3.9, "An outer street corner" (round P80-L1, `PARCEL-80`): where the road turns by
/// more than 45 degrees at a bend away from the block (the kinked road bent into it), the block
/// carries one mark: the first and the last vertex of the bend's rounding, about the bend's node
/// at the chains' 5 m, every edge from the one to the other and the edge before and after them
/// street edges of the one side that runs on round the bend. Nothing else changes: the four
/// sides, no curb return at the bend. A turn of 40 degrees carries none; at the tight turn of 50
/// degrees the block inside it carries none, and the large land outside it carries the mark.
#[test]
fn an_outer_turn_marks_its_rounding() {
    let near = |p: Point, at: Point, lo: i128, hi: i128| {
        let d2 = len2(sub(p, at));
        lo * lo <= d2 && d2 <= hi * hi
    };
    for (dip, marked) in [(-27.98, true), (-21.84, false)] {
        let blocks = kinked(dip, false, false).blocks();
        assert_eq!(causes(&blocks), []);
        let closed = closed_blocks(&blocks);
        assert_eq!(closed.len(), 1, "{dip}");
        let block = closed[0];
        assert_eq!(block.input.sides.len(), 4, "{dip}: the side runs on round the bend");
        let normal = Block::new(&block.input).unwrap();
        assert_eq!(normal.corners().len(), usize::from(marked), "{dip}");
        assert_eq!(world_marks(block).len(), usize::from(marked), "{dip}");
        let Some(&[first, last]) = normal.corners().first() else {
            continue;
        };
        let (first, last) = (first as usize, last as usize);
        let n = normal.outline().len();
        let node = [60_000 - block.origin[0], 27_980 - block.origin[1]];
        let side = normal.edge_sides()[first];
        assert_ne!(side, NO_SIDE);
        // the edge before the rounding, its edges and the edge after it
        let mut e = (first + n - 1) % n;
        let mut vertices = 0;
        loop {
            assert_eq!(normal.edge_kinds()[e], EdgeKind::Street, "edge {e}");
            assert_eq!(normal.edge_sides()[e], side, "edge {e}");
            if e == last {
                break;
            }
            e = (e + 1) % n;
            assert!(near(normal.outline()[e], node, 4_900, 5_100), "vertex {e}");
            vertices += 1;
        }
        assert!(vertices >= 3, "{vertices} vertices on the rounding");
        // written the other way round, the mark too, the block is the same
        let input = &block.input;
        let m = input.outline.len();
        let edge = |j: usize| (2 * m - 2 - j) % m;
        let reversed = super::super::super::types::BlockInput {
            outline: input.outline.iter().rev().copied().collect(),
            edge_kind: (0..m).map(|j| input.edge_kind[edge(j)]).collect(),
            edge_side: (0..m).map(|j| input.edge_side[edge(j)]).collect(),
            sides: (input.sides.iter())
                .map(|s| StreetSide {
                    start_key: s.end_key,
                    end_key: s.start_key,
                    ..*s
                })
                .collect(),
            corners: input.corners.iter().map(|&[f, l]| [l, f]).collect(),
            ..input.clone()
        };
        assert_eq!(Block::new(&reversed).unwrap(), normal);
        // the legs' vertices before and after it lie away from the bend
        assert!(!near(normal.outline()[(first + n - 1) % n], node, 0, 6_000));
        assert!(!near(normal.outline()[(last + 1) % n], node, 0, 6_000));
    }
    let blocks = kinked(27.98, false, false).blocks();
    assert_eq!(causes(&blocks), []);
    assert!(world_marks(closed_blocks(&blocks)[0]).is_empty());
    let marks: Vec<[Point; 2]> = blocks.blocks.iter().flat_map(world_marks).collect();
    assert_eq!(marks.len(), 1, "{marks:?}");
    for p in marks[0] {
        assert!(near(p, [60_000, -27_980], 4_900, 5_100), "{p:?}");
    }
}

/// Round P80-L1 (`PARCEL-80`): a mark goes with the block wherever the block's land goes whole
/// round its rounding: into each cut's copy (step 2.1 of 20.3: the split curb holds every vertex
/// of the block), into the reach rule's roots (3.10) and into the box split's given land of a
/// copy (the roots of `frontage_land`), in the block's frame. Since round P80-L3 the box split
/// reads it: the root that holds it is cut there, and its parts carry none.
#[test]
fn a_mark_follows_the_copy_and_the_roots() {
    use super::super::super::fixtures::RECORDED_INDUSTRY;
    use super::super::super::frontage::{BlockZoning, side_lengths};
    use super::super::super::land_use::LandUse;
    use super::super::split_input;
    // the kinked block made 360 m x 300 m, its south road bent into it by 54 degrees at node
    // [30] (120, 84), so that land beyond the reach is left in its middle and the reach rule
    // gives it as its roots (the hole's cut, through the hole's middle, misses the rounding)
    let mut l = Layout::new();
    for (id, x, z) in [
        (10, 0.0, 0.0),
        (11, 360.0, 0.0),
        (13, 0.0, 300.0),
        (14, 360.0, 300.0),
        (20, -60.0, 0.0),
        (21, 420.0, 0.0),
        (22, -60.0, 300.0),
        (23, 420.0, 300.0),
        (24, 0.0, -60.0),
        (25, 0.0, 360.0),
        (26, 360.0, -60.0),
        (27, 360.0, 360.0),
        (30, 120.0, 84.0),
    ] {
        l.node(id, x, z);
    }
    for (a, b) in OUTER.into_iter().chain([(10, 30), (30, 11)]) {
        l.road(a, b);
    }
    let blocks = l.blocks();
    assert_eq!(causes(&blocks), []);
    let block = closed_blocks(&blocks)[0];
    let marks = block.input.corners.clone();
    assert_eq!(marks.len(), 1);
    let holds = |input: &super::super::super::types::BlockInput| {
        marks[0].iter().all(|p| input.outline.contains(p))
    };
    // the reach rule's roots: the root that holds the rounding carries its mark
    let roots = split_input(block, &RECORDED_INDUSTRY);
    assert!(
        matches!(roots, std::borrow::Cow::Owned(_)),
        "the block is given as its roots"
    );
    let holding: Vec<_> = roots.iter().filter(|r| holds(&r.input)).collect();
    assert_eq!(holding.len(), 1);
    assert_eq!(holding[0].origin, block.origin);
    assert_eq!(holding[0].input.corners, marks);
    for root in roots.iter().filter(|r| !holds(&r.input)) {
        assert!(root.input.corners.is_empty());
    }
    // the copies of a zoning of two cuts: industry on the side round the bend, houses on the rest
    let normal = Block::new(&block.input).unwrap();
    let side = normal.edge_sides()[normal.corners()[0][0] as usize] as usize;
    let mut zoning = BlockZoning::whole(&side_lengths(&normal), LandUse::ResidentialLow);
    zoning.sides[side] = BlockZoning::whole(&side_lengths(&normal), LandUse::IndustrialLow)
        .sides
        .swap_remove(side);
    let cut = crate::simulation::parcels::frontage::cut_block(block, &zoning).unwrap();
    assert_eq!(cut.cuts.len(), 2);
    for record in &cut.cuts {
        assert_eq!(record.copy.corner_points(), marks, "{:?}", record.cut);
    }
    let industry: Vec<_> = (cut.parts.iter())
        .filter(|p| p.cut.least() == LandUse::IndustrialLow)
        .collect();
    // since round P80-L3 the root that holds the rounding is cut at its mark (`PARCEL-80`, rule
    // 5): no part holds the whole rounding, two parts hold the chord, and no part carries a mark
    let given = (industry.iter())
        .filter(|p| marks[0].iter().all(|q| p.block.outline().contains(q)))
        .count();
    assert_eq!(given, 0, "{} parts of industry", industry.len());
    assert_eq!(industry.iter().filter(|p| !p.chords.is_empty()).count(), 2);
    assert!(industry.iter().all(|p| p.block.corners().is_empty()));
}

/// An edit on the road away from an outer turn (a street leaving the kinked road on its far
/// side, half way between [10] and the turn) keeps the block, its mark included (round P80-L1,
/// `PARCEL-80`), and its parcels.
#[test]
fn an_edit_away_from_an_outer_turn_keeps_its_mark() {
    use super::super::super::types::Profile;
    use super::super::split_road_block;
    use crate::simulation::parcels::fixtures::RECORDED_INDUSTRY;
    let before = kinked(-27.98, false, false).blocks();
    let after = kinked(-27.98, true, false).blocks();
    assert_eq!(causes(&after), []);
    let (was, is) = (closed_blocks(&before), closed_blocks(&after));
    assert_eq!((was.len(), is.len()), (1, 1));
    assert_eq!(world_marks(is[0]).len(), 1);
    assert_eq!(world_marks(is[0]), world_marks(was[0]));
    assert_eq!(is[0], was[0]);
    for profile in [Profile::HOUSES, RECORDED_INDUSTRY] {
        assert_eq!(
            split_road_block(is[0], &profile),
            split_road_block(was[0], &profile)
        );
    }
}

/// Round B2 (`PARCEL-32`, `docs/parcels.md` 20.30): every block of the kinked layout, the large
/// land round it included, has the same key and the same sides (start key, end key, dead end)
/// with every road drawn the other way and the roads in the opposite order. Fails on the block
/// maker with and without the tight turn's rule: one part of the large land pairs its side ends'
/// keys otherwise (the same start keys and end keys, joined differently), so a side's keys, and
/// the parcels keyed from them, depend on the way its roads were drawn.
#[test]
#[ignore = "PARCEL-32: a large land part's sides pair their end keys by the way its roads were drawn"]
fn every_blocks_sides_do_not_depend_on_the_way_its_roads_were_drawn() {
    let keys = |blocks: &RoadBlocks| sorted_keys(&blocks.blocks);
    for dip in [27.98, 21.84] {
        let (drawn, turned) = (
            kinked(dip, false, false).blocks(),
            kinked(dip, false, true).blocks(),
        );
        let (a, b) = (keys(&drawn), keys(&turned));
        let differing: Vec<_> = (a.iter().zip(&b)).filter(|(x, y)| x != y).collect();
        assert!(a == b, "{dip}: {} blocks, differing {differing:?}", a.len());
    }
}
