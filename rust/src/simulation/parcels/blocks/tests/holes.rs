// SPDX-License-Identifier: GPL-3.0-or-later

//! Land that goes round road land (`docs/parcels.md` section 3.6): the hole cut on hand-made
//! rings, islands in closed blocks, holes in large land, and the order of work with holes.

use super::super::super::generate::Rng;
use super::super::super::types::StreetSide;
use super::super::closed::Draft;
use super::super::holes::{Land, LandRing, cut_holes};
use super::super::keys::{closed_block_key, fold, hole_cut_key, hole_piece_key, large_block_key};
use super::*;

// A ring of land in metres, each edge with its side (`None` a land edge).
fn ring(points: &[(i64, i64)], sides: &[Option<u32>]) -> LandRing {
    LandRing {
        points: points.iter().map(|&(x, y)| [x * 1000, y * 1000]).collect(),
        kinds: sides
            .iter()
            .map(|s| s.map_or(EdgeKind::Land, |_| EdgeKind::Street))
            .collect(),
        edge_side: sides.iter().map(|s| s.unwrap_or(NO_SIDE)).collect(),
    }
}

fn side(start_key: u64, end_key: u64) -> StreetSide {
    StreetSide {
        start_key,
        end_key,
        dead_end: false,
        rim: None,
    }
}

// An outline in metres, and its sides in the outline's order, each with its first edge and its
// count of edges.
type Written = (Vec<(i64, i64)>, Vec<(usize, usize, StreetSide)>);

// A draft from its smallest vertex.
fn written(draft: &Draft) -> Written {
    let n = draft.outline.len();
    let start = (0..n).min_by_key(|&i| draft.outline[i]).unwrap();
    let at = |j: usize| (j + start) % n;
    let outline = (0..n)
        .map(|j| {
            let p = draft.outline[at(j)];
            assert!(p[0] % 1000 == 0 && p[1] % 1000 == 0);
            (p[0] / 1000, p[1] / 1000)
        })
        .collect();
    let label = |j: usize| draft.edge_side[at(j % n)];
    let mut sides = Vec::new();
    for j in 0..n {
        assert_eq!(draft.kinds[at(j)] == EdgeKind::Street, label(j) != NO_SIDE);
        if label(j) != NO_SIDE && label(j + n - 1) != label(j) {
            let count = (0..n).take_while(|k| label(j + k) == label(j)).count();
            sides.push((j, count, draft.sides[label(j) as usize]));
        }
    }
    assert_eq!(sides.len(), draft.sides.len(), "every side is one run");
    (outline, sides)
}

const K: u64 = 0xABCD;

// A rectangle of 100 m by 60 m with the street side 0 along its south edge and side 1 along
// its north edge, and a square hole of 20 m in its middle that is one closed side.
fn rectangle_with_a_hole() -> Land {
    Land {
        corners: Vec::new(),
        land: BlockLand::Closed,
        key: K,
        rings: vec![
            ring(
                &[(0, 0), (100, 0), (100, 60), (0, 60)],
                &[Some(0), None, Some(1), None],
            ),
            // clockwise: the land is on the left
            ring(&[(40, 20), (40, 40), (60, 40), (60, 20)], &[Some(2); 4]),
        ],
        sides: vec![side(11, 12), side(21, 22), side(31, 31)],
    }
}

#[test]
fn a_hole_is_cut_through_its_middle_and_the_cut_ends_get_keys_of_their_own() {
    let cut = cut_holes(rectangle_with_a_hole());
    assert!(cut.uncut.is_empty());
    assert_eq!(cut.drafts.len(), 2);
    // the box of the hole is square: the line of constant x through its middle, x = 50
    let (west, east) = (&cut.drafts[0], &cut.drafts[1]);
    assert_eq!(
        (west.key, east.key),
        (hole_piece_key(K, 0), hole_piece_key(K, 1))
    );
    // The four ends of the cut segments lie at y = 0, 20, 40 and 60. At each a side ends in
    // one piece and starts in the other: both have the rank of the place along the cut.
    let (starts, ends) = (
        |rank| hole_cut_key(K, Role::Start, rank),
        |rank| hole_cut_key(K, Role::End, rank),
    );
    assert_eq!(
        written(west),
        (
            vec![
                (0, 0),
                (50, 0),
                (50, 20),
                (40, 20),
                (40, 40),
                (50, 40),
                (50, 60),
                (0, 60)
            ],
            vec![
                // the south side still starts at its own start
                (0, 1, side(11, ends(0))),
                // the hole's closed side is parted: both ends of each stretch are the cut's
                (2, 3, side(starts(1), ends(2))),
                (6, 1, side(starts(3), 22)),
            ]
        )
    );
    assert_eq!(
        written(east),
        (
            vec![
                (50, 0),
                (100, 0),
                (100, 60),
                (50, 60),
                (50, 40),
                (60, 40),
                (60, 20),
                (50, 20)
            ],
            vec![
                (0, 1, side(starts(0), 12)),
                (2, 1, side(21, ends(3))),
                (4, 3, side(starts(2), ends(1))),
            ]
        )
    );
    assert_eq!(
        hole_cut_key(K, Role::End, 2),
        anchor_of(0x0C07, K, (1 << 32) | 2)
    );
}

fn anchor_of(tag: u64, a: u64, b: u64) -> u64 {
    super::super::keys::anchor(tag, a, b)
}

#[test]
fn holes_are_cut_one_after_another_from_the_smallest_vertex() {
    // two holes in a rectangle of 200 m: the west one is cut first, and the east piece, which
    // holds the other, is cut again as land of its own with its own key
    let land = Land {
        corners: Vec::new(),
        land: BlockLand::Closed,
        key: K,
        rings: vec![
            ring(
                &[(0, 0), (200, 0), (200, 60), (0, 60)],
                &[Some(0), None, None, None],
            ),
            ring(&[(140, 20), (140, 40), (160, 40), (160, 20)], &[None; 4]),
            ring(&[(40, 20), (40, 40), (60, 40), (60, 20)], &[None; 4]),
        ],
        sides: vec![side(11, 12)],
    };
    let cut = cut_holes(land);
    assert!(cut.uncut.is_empty());
    assert_eq!(cut.drafts.len(), 3);
    let east_key = hole_piece_key(K, 1);
    let keys: Vec<u64> = cut.drafts.iter().map(|d| d.key).collect();
    assert_eq!(
        keys,
        [
            hole_piece_key(K, 0),
            hole_piece_key(east_key, 0),
            hole_piece_key(east_key, 1)
        ]
    );
    // The south side falls in three. The middle stretch starts at the first cut, whose ends
    // are named by the whole land's key, and ends at the second, named by the east piece's.
    let sides: Vec<StreetSide> = cut.drafts.iter().map(|d| written(d).1[0].2).collect();
    assert_eq!(
        sides,
        [
            side(11, hole_cut_key(K, Role::End, 0)),
            side(
                hole_cut_key(K, Role::Start, 0),
                hole_cut_key(east_key, Role::End, 0)
            ),
            side(hole_cut_key(east_key, Role::Start, 0), 12),
        ]
    );
    assert_eq!(written(&cut.drafts[1]).0[0], (50, 0));
    assert_eq!(written(&cut.drafts[2]).0[0], (150, 0));
}

// A rectangle of 100 m by 60 m with a notch in its south edge whose tip (50, 10) lies on the
// line x = 50 with both its neighbours west of it, and a hole 20 m wide and 16 m tall about
// that line. With `east_notch`, a notch in the east edge whose tip (90, 32) lies on the line
// y = 32 with both its neighbours south of it.
fn notched(east_notch: bool) -> Land {
    let mut outer = vec![(0, 0), (40, 0), (50, 10), (45, 0), (100, 0)];
    if east_notch {
        outer.extend([(100, 20), (90, 32), (100, 28)]);
    }
    outer.extend([(100, 60), (0, 60)]);
    let mut sides = vec![None; outer.len()];
    sides[outer.len() - 1] = Some(0);
    Land {
        corners: Vec::new(),
        land: BlockLand::Closed,
        key: K,
        rings: vec![
            ring(&outer, &sides),
            ring(&[(40, 24), (40, 40), (60, 40), (60, 24)], &[None; 4]),
        ],
        sides: vec![side(11, 12)],
    }
}

#[test]
fn a_cut_that_cannot_be_made_is_tried_on_the_other_axis() {
    // the hole's box is the wider: x = 50 first, which only touches the south notch's tip and
    // cannot be cut; then y = 32, the middle of 24 and 40
    let cut = cut_holes(notched(false));
    assert!(cut.uncut.is_empty());
    // the west edge is the one street edge and both pieces have a part of it
    assert_eq!(cut.drafts.len(), 2);
    let (south, north) = (written(&cut.drafts[0]), written(&cut.drafts[1]));
    assert!(south.0.contains(&(0, 32)) && south.0.contains(&(40, 32)));
    assert!(south.0.contains(&(50, 10)) && !south.0.contains(&(0, 60)));
    assert!(north.0.contains(&(60, 32)) && north.0.contains(&(100, 32)));
    // the outline runs counter-clockwise, down the west edge: its north stretch comes first
    assert_eq!(north.1[0].2, side(11, hole_cut_key(K, Role::End, 0)));
    assert_eq!(south.1[0].2, side(hole_cut_key(K, Role::Start, 0), 12));
}

#[test]
fn land_that_neither_axis_can_cut_is_given_up() {
    let cut = cut_holes(notched(true));
    assert!(cut.drafts.is_empty());
    assert_eq!(cut.uncut, [[0, 0]]);
}

#[test]
fn a_piece_without_a_street_edge_is_not_made() {
    let mut land = rectangle_with_a_hole();
    // the west edge is the one street edge; the hole is land
    land.rings[0] = ring(
        &[(0, 0), (100, 0), (100, 60), (0, 60)],
        &[None, None, None, Some(0)],
    );
    land.rings[1] = ring(&[(40, 20), (40, 40), (60, 40), (60, 20)], &[None; 4]);
    land.sides = vec![side(11, 12)];
    let cut = cut_holes(land);
    assert!(cut.uncut.is_empty());
    assert_eq!(cut.drafts.len(), 1);
    // the west piece is piece 0 of the cut; the east piece keeps its number and is not made
    assert_eq!(cut.drafts[0].key, hole_piece_key(K, 0));
    assert_eq!(written(&cut.drafts[0]).1, [(7, 1, side(11, 12))]);
}

// A layout from its nodes and roads. With `turned`, every road is drawn the other way and the
// roads are given in the opposite order.
pub(super) fn layout_of(nodes: &[(u32, f32, f32)], roads: &[(u32, u32)], turned: bool) -> Layout {
    let mut l = Layout::new();
    for &(id, x, z) in nodes {
        l.node(id, x, z);
    }
    if turned {
        for &(a, b) in roads.iter().rev() {
            l.road(b, a);
        }
    } else {
        for &(a, b) in roads {
            l.road(a, b);
        }
    }
    l
}

// The four streets of section 3.9, example 1 (corners [10], [11], [13], [14], a block of 120 m
// by 80 m), with their stubs.
pub(super) const FOUR_STREETS_NODES: [(u32, f32, f32); 12] = [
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
];
pub(super) const FOUR_STREETS_ROADS: [(u32, u32); 12] = [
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
];

// The four streets with a lone road standing in the block, from [50] (40, 40) to [51] (80, 40).
pub(super) fn lone_road_in_a_block(turned: bool) -> Layout {
    let mut nodes = FOUR_STREETS_NODES.to_vec();
    nodes.extend([(50, 40.0, 40.0), (51, 80.0, 40.0)]);
    let mut roads = FOUR_STREETS_ROADS.to_vec();
    roads.push((50, 51));
    layout_of(&nodes, &roads, turned)
}

pub(super) fn end_keys(block: &RoadBlock) -> Vec<(u64, u64, bool)> {
    block
        .input
        .sides
        .iter()
        .map(|s| (s.start_key, s.end_key, s.dead_end))
        .collect()
}

#[test]
fn a_lone_road_inside_a_block_parts_it_in_two_along_a_line_through_the_road() {
    let blocks = lone_road_in_a_block(false).blocks();
    assert_eq!(causes(&blocks), []);
    let closed = closed_blocks(&blocks);
    assert_eq!(closed.len(), 2);
    let (west, east) = (closed[0], closed[1]);
    // The road's land is 50 m long between its caps' ends (x = 35 to 85) and 10 m wide: the
    // cut runs square to it through its middle, on the line x = 60, from the south curb to
    // the road and from the road to the north curb.
    assert_eq!(kinds(west), "c4 s1 -1 s34 -1 s1 c4 s1");
    assert_eq!(kinds(east), "s1 c4 s1 c4 s1 -1 s34 -1");
    let w = world_outline(west);
    assert_eq!(w[0], [5_000, 7_000]);
    assert_eq!(
        w[4..8],
        [
            [7_000, 5_000],
            [60_000, 5_000],
            [60_000, 35_000],
            [40_000, 35_000]
        ]
    );
    // the cap of 5 m radius keeps its 32 edges; then the road's north side, the cut, the curb
    assert_eq!(
        w[39..43],
        [
            [40_000, 45_000],
            [60_000, 45_000],
            [60_000, 75_000],
            [7_000, 75_000]
        ]
    );
    let e = world_outline(east);
    assert_eq!(e[0], [60_000, 5_000]);
    assert_eq!(e[1], [113_000, 5_000]);
    assert_eq!(
        e[11..14],
        [[60_000, 75_000], [60_000, 45_000], [80_000, 45_000]]
    );
    assert_eq!(e[45..], [[80_000, 35_000], [60_000, 35_000]]);

    // The land before the cut: the block's four sides, and the road's two sides and two caps.
    let node = |n, role| key(n, role, 0);
    let mut all = Vec::new();
    for (from, to) in [(10, 11), (11, 14), (14, 13), (13, 10), (51, 50), (50, 51)] {
        all.extend([node(from, Role::Start), node(to, Role::End)]);
    }
    for cap in [50, 51] {
        all.extend([node(cap, Role::CapStart), node(cap, Role::CapEnd)]);
    }
    let land = closed_block_key(&mut all);
    assert_eq!(
        (west.input.key, east.input.key),
        (hole_piece_key(land, 0), hole_piece_key(land, 1))
    );
    let (starts, ends) = (
        |rank| hole_cut_key(land, Role::Start, rank),
        |rank| hole_cut_key(land, Role::End, rank),
    );
    // sides in the order of their start vertices; the cut's ends rank from south to north
    assert_eq!(
        end_keys(west),
        [
            (node(13, Role::Start), node(10, Role::End), false),
            (node(10, Role::Start), ends(0), false),
            (node(50, Role::CapStart), node(50, Role::CapEnd), true),
            (node(50, Role::Start), ends(2), false),
            (starts(1), node(50, Role::End), false),
            (starts(3), node(13, Role::End), false),
        ]
    );
    assert_eq!(
        end_keys(east),
        [
            (starts(0), node(11, Role::End), false),
            (starts(2), node(51, Role::End), false),
            (node(51, Role::Start), ends(1), false),
            (node(51, Role::CapStart), node(51, Role::CapEnd), true),
            (node(14, Role::Start), ends(3), false),
            (node(11, Role::Start), node(14, Role::End), false),
        ]
    );
}

// Blocks of `layout` made on a pool of `threads` workers.
fn blocks_on(layout: &mut Layout, world: &WorldFrame, threads: usize) -> RoadBlocks {
    finalize(&mut layout.graph);
    let roadbed = compiled(&layout.graph);
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .expect("a worker pool")
        .install(|| blocks_with_large_land(&layout.graph, &roadbed, world))
}

// The same blocks from chains in eight shuffled orders, and on one worker and on eight.
pub(super) fn assert_order_free(layout: &mut Layout, world: &WorldFrame, seed: u64) -> RoadBlocks {
    finalize(&mut layout.graph);
    let roadbed = compiled(&layout.graph);
    let want = blocks_with_large_land(&layout.graph, &roadbed, world);
    check(&want);
    let mut defects = Vec::new();
    let mut gathered = super::super::chains::gather(&layout.graph, &roadbed, &mut defects);
    assert!(defects.is_empty());
    let mut r = Rng::for_case(seed, 0);
    for _ in 0..8 {
        for i in (1..gathered.chains.len()).rev() {
            gathered.chains.swap(i, r.below(i as u64 + 1) as usize);
        }
        let got = super::super::blocks_of_chains_with_large_land(&gathered, world, Vec::new());
        assert_eq!(got, want);
    }
    assert_eq!(blocks_on(layout, world, 1), want);
    assert_eq!(blocks_on(layout, world, 8), want);
    want
}

#[test]
fn the_order_of_work_does_not_matter_for_a_block_with_a_hole() {
    let world = world();
    let want = assert_order_free(&mut lone_road_in_a_block(false), &world, 0xB3_01);
    assert_eq!(closed_blocks(&want).len(), 2);
    // every road drawn the other way, the roads in the opposite order
    assert_eq!(lone_road_in_a_block(true).blocks(), want);
}

pub(super) fn positive_world() -> WorldFrame {
    WorldFrame::new((0.0, 0.0), (4096.0, 4096.0))
}

// A ring road alone: four streets round a rectangle of 200 m by 150 m whose corners [0] to [3]
// are bends, inside one world cell.
pub(super) fn ring_road(turned: bool) -> Layout {
    layout_of(
        &[
            (0, 100.0, 100.0),
            (1, 300.0, 100.0),
            (2, 300.0, 250.0),
            (3, 100.0, 250.0),
        ],
        &[(0, 1), (1, 2), (2, 3), (3, 0)],
        turned,
    )
}

#[test]
fn a_ring_road_alone_has_a_closed_block_inside_and_two_blocks_round_it() {
    let world = positive_world();
    let blocks = ring_road(false).blocks_in(&world);
    assert_eq!(causes(&blocks), []);
    let closed = closed_blocks(&blocks);
    assert_eq!(closed.len(), 1);
    // inside: the ring's inner curb turns 90 degrees at each of its four bends, so each bend
    // is a street corner (section 3.9, "A tight turn", round B): four sides from bend to bend,
    // keyed by the bends' nodes, and a curb return at each bend
    let inside = closed[0];
    let mut want: Vec<(u64, u64, bool)> = [(0, 1), (1, 2), (2, 3), (3, 0)]
        .iter()
        .map(|&(a, b)| (key(a, Role::Start, 0), key(b, Role::End, 0), false))
        .collect();
    let mut got = end_keys(inside);
    want.sort_unstable();
    got.sort_unstable();
    assert_eq!(got, want);
    let mut ends: Vec<u64> = want.iter().flat_map(|&(a, b, _)| [a, b]).collect();
    assert_eq!(inside.input.key, closed_block_key(&mut ends));
    let returns = |b: &RoadBlock| {
        let n = b.input.edge_kind.len();
        (0..n)
            .filter(|&e| {
                b.input.edge_kind[e] == EdgeKind::CurbReturn
                    && b.input.edge_kind[(e + n - 1) % n] != EdgeKind::CurbReturn
            })
            .count()
    };
    assert_eq!(returns(inside), 4);
    let closed_side = key(0, Role::Closed, 0);

    // Outside, the land within reach goes all round the ring: its hole is the ring's outer
    // curb, a closed side. Its box is 210 m wide and 160 m tall, so the cut is the line
    // x = 200 through the whole part: two blocks, west and east.
    assert_eq!(blocks.blocks.len(), 3);
    let (west, east) = (&blocks.blocks[0], &blocks.blocks[2]);
    for block in [west, east] {
        assert_eq!(block.land, BlockLand::Large { cell: (0, 0) });
    }
    let land = large_block_key((0, 0), fold(&mut [closed_side; 2]), 0);
    assert_eq!(
        (west.input.key, east.input.key),
        (hole_piece_key(land, 0), hole_piece_key(land, 1))
    );
    // each has one stretch of the curb between the cut's two segments, at y = 95 and y = 255
    assert_eq!(
        end_keys(west),
        [(
            hole_cut_key(land, Role::Start, 0),
            hole_cut_key(land, Role::End, 1),
            false
        )]
    );
    assert_eq!(
        end_keys(east),
        [(
            hole_cut_key(land, Role::Start, 1),
            hole_cut_key(land, Role::End, 0),
            false
        )]
    );
    let (w, e) = (world_outline(west), world_outline(east));
    for on_the_curb in [[200_000, 95_000], [200_000, 255_000]] {
        assert!(w.contains(&on_the_curb) && e.contains(&on_the_curb));
    }
    // The rear is thinned into chords that give up to 25 cm of land (section 3.5, step 6), so
    // the cut meets it a few centimetres inside the aprons' 60.5 m: the same point in both.
    let on_the_rear = |outline: &[Point]| -> Vec<Point> {
        let mut ends: Vec<Point> = outline
            .iter()
            .copied()
            .filter(|p| p[0] == 200_000 && (p[1] < 90_000 || p[1] > 260_000))
            .collect();
        ends.sort_unstable();
        ends
    };
    let rear = on_the_rear(&w);
    assert_eq!(rear, on_the_rear(&e));
    assert_eq!(rear.len(), 2);
    assert!((34_500..34_750).contains(&rear[0][1]) && (315_250..=315_500).contains(&rear[1][1]));
    assert!(w.iter().all(|p| p[0] <= 200_000) && e.iter().all(|p| p[0] >= 200_000));
    // each piece: its stretch of the curb, with every sample of two round corners, a cut edge,
    // the rear, a cut edge
    for block in [west, east] {
        let count = |kind| block.input.edge_kind.iter().filter(|&&k| k == kind).count();
        assert_eq!(count(EdgeKind::CurbReturn), 0);
        assert!(count(EdgeKind::Street) > 30 && count(EdgeKind::Land) > 4);
    }
}

// A grid town of four blocks without a dead end, inside one world cell: nodes 1 to 9 at
// x = 150, 250, 350 and z = 150, 230, 310. The corners of the grid are bends.
pub(super) fn grid_town(turned: bool) -> Layout {
    let mut nodes = Vec::new();
    let mut roads = Vec::new();
    for j in 0..3u32 {
        for i in 0..3u32 {
            let id = 1 + i + 3 * j;
            nodes.push((id, 150.0 + 100.0 * i as f32, 150.0 + 80.0 * j as f32));
            if i < 2 {
                roads.push((id, id + 1));
            }
            if j < 2 {
                roads.push((id, id + 3));
            }
        }
    }
    layout_of(&nodes, &roads, turned)
}

#[test]
fn a_grid_town_inside_one_cell_has_the_land_round_it_cut_in_two() {
    let world = positive_world();
    let blocks = assert_order_free(&mut grid_town(false), &world, 0xB3_03);
    assert_eq!(causes(&blocks), []);
    assert_eq!(grid_town(true).blocks_in(&world), blocks);
    let closed = closed_blocks(&blocks);
    assert_eq!(closed.len(), 4);
    // each block has four sides: its corner at the town's bend turns 90 degrees, a street
    // corner (section 3.9, "A tight turn", round B; three sides and 19 vertices before)
    for block in &closed {
        assert_eq!(block.input.sides.len(), 4);
        assert_eq!(block.input.outline.len(), 20);
    }
    // The town's outer curb runs through the far side of four T junctions and round four
    // bends: one closed side, named by the smallest node on it. The land round the town is
    // within reach all round, and its hole (210 m by 170 m) is cut on the line x = 250, the
    // middle street's own line: the cut meets the curb on the far side of two T junctions.
    let large: Vec<&RoadBlock> = blocks
        .blocks
        .iter()
        .filter(|b| b.land == BlockLand::Large { cell: (0, 0) })
        .collect();
    assert_eq!(large.len(), 2);
    assert_eq!(blocks.blocks.len(), 6);
    let closed_side = key(1, Role::Closed, 0);
    let land = large_block_key((0, 0), fold(&mut [closed_side; 2]), 0);
    let (west, east) = (large[0], large[1]);
    assert_eq!(
        (west.input.key, east.input.key),
        (hole_piece_key(land, 0), hole_piece_key(land, 1))
    );
    assert_eq!(
        end_keys(west),
        [(
            hole_cut_key(land, Role::Start, 0),
            hole_cut_key(land, Role::End, 1),
            false
        )]
    );
    assert_eq!(
        end_keys(east),
        [(
            hole_cut_key(land, Role::Start, 1),
            hole_cut_key(land, Role::End, 0),
            false
        )]
    );
    for on_the_curb in [[250_000, 145_000], [250_000, 315_000]] {
        assert!(world_outline(west).contains(&on_the_curb));
        assert!(world_outline(east).contains(&on_the_curb));
    }
}

/// The nodes of a layout (id, x, z) and its roads (from, to).
pub(super) type Plan = (Vec<(u32, f32, f32)>, Vec<(u32, u32)>);

// Four streets round a block of `side` metres with corners [10], [11], [13], [14] and stubs of
// 60 m, as the block of section 3.9 is drawn.
pub(super) fn square_block(side: f32) -> Plan {
    let nodes = FOUR_STREETS_NODES
        .iter()
        .map(|&(id, x, z)| {
            // the far corners stand at 120 and 80, the far stubs' ends at 180 and 140
            let far = |v: f32, corner: f32| match v {
                v if v > corner => side + 60.0,
                v if v == corner => side,
                v => v,
            };
            (id, far(x, 120.0), far(z, 80.0))
        })
        .collect();
    (nodes, FOUR_STREETS_ROADS.to_vec())
}

#[test]
fn a_block_of_400_m_is_given_whole() {
    // a deep block is one block: the reach rule of section 3.10 only chooses what the box split
    // is given of it (`tests/reach.rs`)
    let (nodes, roads) = square_block(400.0);
    let blocks = layout_of(&nodes, &roads, false).blocks();
    assert_eq!(causes(&blocks), []);
    let closed = closed_blocks(&blocks);
    assert_eq!(closed.len(), 1);
    let block = closed[0];
    assert_eq!(kinds(block), "c4 s1 c4 s1 c4 s1 c4 s1");
    assert_eq!(block.origin, [0, 0]);
    let outline = &block.input.outline;
    assert_eq!(outline[0], [5_000, 7_000]);
    assert_eq!((outline[4], outline[5]), ([7_000, 5_000], [393_000, 5_000]));
    assert_eq!(
        (outline[14], outline[15]),
        ([393_000, 395_000], [7_000, 395_000])
    );
    for (from, to) in [(10, 11), (11, 14), (14, 13), (13, 10)] {
        assert!(end_keys(block).contains(&(
            key(from, Role::Start, 0),
            key(to, Role::End, 0),
            false
        )));
    }
}

// The block of 400 m with a ring road standing in it (bends [30] to [33], 200 m across) and a
// lone road inside the ring, from [40] (170, 200) to [41] (230, 200).
pub(super) fn ring_and_road_in_a_block(turned: bool) -> Layout {
    let (mut nodes, mut roads) = square_block(400.0);
    nodes.extend([
        (30, 100.0, 100.0),
        (31, 300.0, 100.0),
        (32, 300.0, 300.0),
        (33, 100.0, 300.0),
        (40, 170.0, 200.0),
        (41, 230.0, 200.0),
    ]);
    roads.extend([(30, 31), (31, 32), (32, 33), (33, 30), (40, 41)]);
    layout_of(&nodes, &roads, turned)
}

#[test]
fn a_road_inside_a_ring_road_inside_a_block_belongs_to_the_innermost_block() {
    let world = world();
    let blocks = assert_order_free(&mut ring_and_road_in_a_block(false), &world, 0xB3_04);
    assert_eq!(causes(&blocks), []);
    assert_eq!(ring_and_road_in_a_block(true).blocks(), blocks);
    let closed = closed_blocks(&blocks);
    // The block of 400 m goes round the ring road and is cut on x = 200 (the ring's box is
    // square): two pieces. The land inside the ring goes round the lone road and is cut on
    // x = 200 too: two pieces. Both rings hold the lone road; it is a hole of the inner one.
    assert_eq!(closed.len(), 4);
    let ring_side = key(30, Role::Closed, 0);
    let node = |n, role| key(n, role, 0);
    let mut outer = vec![ring_side; 2];
    for (from, to) in [(10, 11), (11, 14), (14, 13), (13, 10)] {
        outer.extend([node(from, Role::Start), node(to, Role::End)]);
    }
    let outer = closed_block_key(&mut outer);
    // the ring's inner curb turns 90 degrees at each bend: four sides, one a bend to the next
    // (section 3.9, "A tight turn", round B); its outer curb stays one closed side
    let mut inner = Vec::new();
    for (from, to) in [(30, 31), (31, 32), (32, 33), (33, 30), (41, 40), (40, 41)] {
        inner.extend([node(from, Role::Start), node(to, Role::End)]);
    }
    for cap in [40, 41] {
        inner.extend([node(cap, Role::CapStart), node(cap, Role::CapEnd)]);
    }
    let inner = closed_block_key(&mut inner);
    let keys: Vec<u64> = closed.iter().map(|b| b.input.key).collect();
    // by smallest vertex: the outer west piece, the inner west piece, and the two east pieces,
    // whose smallest vertices lie on the cut (the outer one's farther south)
    assert_eq!(
        keys,
        [
            hole_piece_key(outer, 0),
            hole_piece_key(inner, 0),
            hole_piece_key(outer, 1),
            hole_piece_key(inner, 1)
        ]
    );
    for (index, block) in closed.iter().enumerate() {
        let outline = world_outline(block);
        let inside_ring = outline
            .iter()
            .all(|p| p.iter().all(|&v| (105_000..=295_000).contains(&v)));
        assert_eq!(inside_ring, index % 2 == 1);
        // the lone road's caps are dead-end sides of the inner pieces only
        let dead_ends = block.input.sides.iter().filter(|s| s.dead_end).count();
        assert_eq!(dead_ends, index % 2);
    }
    // the inner west piece: the ring's inner curb from the cut to bend [33], from [33] to bend
    // [30] and from [30] to the cut, and the road's west half with its cap
    let mut got = end_keys(closed[1]);
    let mut want = vec![
        (node(40, Role::CapStart), node(40, Role::CapEnd), true),
        (
            node(40, Role::Start),
            hole_cut_key(inner, Role::End, 2),
            false,
        ),
        (
            hole_cut_key(inner, Role::Start, 1),
            node(40, Role::End),
            false,
        ),
        (
            hole_cut_key(inner, Role::Start, 3),
            node(33, Role::End),
            false,
        ),
        (node(33, Role::Start), node(30, Role::End), false),
        (
            node(30, Role::Start),
            hole_cut_key(inner, Role::End, 0),
            false,
        ),
    ];
    got.sort_unstable();
    want.sort_unstable();
    assert_eq!(got, want);
}

// The four streets with two roads standing in the block: road A from [50] (30, 25) to [51]
// (50, 25), road B from [52] (70, 55) to [53] (90, 55).
pub(super) fn two_roads_in_a_block(turned: bool) -> Layout {
    let mut nodes = FOUR_STREETS_NODES.to_vec();
    nodes.extend([
        (50, 30.0, 25.0),
        (51, 50.0, 25.0),
        (52, 70.0, 55.0),
        (53, 90.0, 55.0),
    ]);
    let mut roads = FOUR_STREETS_ROADS.to_vec();
    roads.extend([(50, 51), (52, 53)]);
    layout_of(&nodes, &roads, turned)
}

#[test]
fn two_roads_inside_a_block_are_cut_one_after_the_other() {
    let layout = two_roads_in_a_block;
    let blocks = assert_order_free(&mut layout(false), &world(), 0xB3_05);
    assert_eq!(causes(&blocks), []);
    assert_eq!(layout(true).blocks(), blocks);
    let closed = closed_blocks(&blocks);
    // Road A has the smaller vertex: the block is cut on x = 40 first, and the piece east of
    // it, which holds road B, on x = 80.
    assert_eq!(closed.len(), 3);
    let node = |n, role| key(n, role, 0);
    let mut all = Vec::new();
    for (from, to) in [
        (10, 11),
        (11, 14),
        (14, 13),
        (13, 10),
        (51, 50),
        (50, 51),
        (53, 52),
        (52, 53),
    ] {
        all.extend([node(from, Role::Start), node(to, Role::End)]);
    }
    for cap in [50, 51, 52, 53] {
        all.extend([node(cap, Role::CapStart), node(cap, Role::CapEnd)]);
    }
    let land = closed_block_key(&mut all);
    let east = hole_piece_key(land, 1);
    let keys: Vec<u64> = closed.iter().map(|b| b.input.key).collect();
    assert_eq!(
        keys,
        [
            hole_piece_key(land, 0),
            hole_piece_key(east, 0),
            hole_piece_key(east, 1)
        ]
    );
    // the middle block's south curb runs from the first cut to the second
    assert!(end_keys(closed[1]).contains(&(
        hole_cut_key(land, Role::Start, 0),
        hole_cut_key(east, Role::End, 0),
        false
    )));
    let middle = world_outline(closed[1]);
    assert_eq!((middle[0], middle[1]), ([40_000, 5_000], [80_000, 5_000]));
}

#[test]
fn the_order_of_work_does_not_matter_for_large_land_with_a_hole() {
    let world = positive_world();
    let want = assert_order_free(&mut ring_road(false), &world, 0xB3_02);
    assert_eq!(want.blocks.len(), 3);
    assert_eq!(ring_road(true).blocks_in(&world), want);
}

// Round P74-B1 (`PARCEL-74`): the hole the integer overlay left on the inner side of a curve of
// 60 m zoned node to node (round P74's case: three vertices, 90 mm2, mean width 0.16 mm) is the
// overlay's rounding and is not read; a hole of 1 m2 is land the part goes round and stays.
#[test]
fn a_hole_of_the_overlays_rounding_is_no_hole() {
    use super::super::large::{Lookup, Part};
    use super::super::overlay::Shape;
    let everywhere = [i64::MIN, i64::MIN, i64::MAX, i64::MAX];
    let lookup = Lookup::new([0, 0], &[]);
    let outer = vec![[40_000, -50_000], [60_000, -50_000], [60_000, -40_000], [40_000, -40_000]];
    let sliver = vec![[47_936, -45_885], [48_493, -45_775], [48_444, -45_785]];
    let square = vec![[45_000, -46_000], [45_000, -45_000], [46_000, -45_000], [46_000, -46_000]];
    assert_eq!((twice_area(&sliver), twice_area(&square)), (-180, -2_000_000), "both clockwise");
    let read = |holes: Vec<Vec<Point>>| {
        let part = Part::read(&Shape { outer: outer.clone(), holes }, &[], &lookup, everywhere);
        part.rings.iter().map(|r| r.points.len()).collect::<Vec<_>>()
    };
    assert_eq!(read(vec![]), [4]);
    assert_eq!(read(vec![sliver.clone()]), [4], "the sliver is no hole");
    assert_eq!(read(vec![square.clone()]), [4, 4], "a hole of 1 m2 stays a ring");
    assert_eq!(read(vec![square, sliver]), [4, 4], "only the sliver goes");
}
