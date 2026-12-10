// SPDX-License-Identifier: GPL-3.0-or-later

//! Paths of the block maker that round B2 left without a test (`docs/parcels.md` section 3.15,
//! row B3): a tunnel's approach, a cap at a border node, a cap with a footpath attached, and a
//! roundabout beside a closed block.

use super::super::keys::closed_block_key;
use super::holes::{FOUR_STREETS_NODES, FOUR_STREETS_ROADS, end_keys, layout_of, positive_world};
use super::*;
use crate::simulation::network::roadbed::fixtures::{FOOTPATH_M, converted_ring};
use crate::simulation::network::types::{EdgeClass, TransitFlags, TransitType};

// A road east from [0] (50, 200) through the joints [1] (200, 200) and [2] (350, 200) to
// [3] (480, 200); its last edge is a tunnel.
pub(super) fn tunnel_approach() -> Layout {
    let mut l = layout_of(
        &[
            (0, 50.0, 200.0),
            (1, 200.0, 200.0),
            (2, 350.0, 200.0),
            (3, 480.0, 200.0),
        ],
        &[(0, 1), (1, 2)],
        false,
    );
    l.road_with(2, 3, |edge| edge.class = EdgeClass::Tunnel);
    l
}

#[test]
fn a_tunnels_approach_gives_no_frontage_and_the_side_ends_at_the_joint() {
    // The edge before the tunnel is its approach: the whole span fronts no ground (section
    // 3.8), so only the first edge is a street.
    let blocks = tunnel_approach().blocks_in(&positive_world());
    assert_eq!(causes(&blocks), []);
    assert_eq!(blocks.blocks.len(), 2);
    let (south, north) = (&blocks.blocks[0], &blocks.blocks[1]);
    // Each side of the first edge ends at the joint [1], where the road stops being a street.
    // Its apron ends there, and so does the side, which lays a quarter circle of 60.5 m round
    // the joint over the land beside the approach (section 3.5): nine chords of 10 degrees.
    assert_eq!(
        north.input.outline,
        [
            [50_000, 205_000],
            [200_000, 205_000],
            [260_500, 205_000],
            [259_581, 215_506],
            [256_851, 225_692],
            [252_395, 235_250],
            [246_346, 243_889],
            [238_889, 251_346],
            [230_250, 257_395],
            [220_692, 261_851],
            [210_506, 264_581],
            [200_000, 265_500],
            [50_000, 265_500]
        ]
    );
    assert_eq!(kinds(north), "s1 -12");
    assert_eq!(
        end_keys(north),
        [(key(0, Role::Start, 0), key(1, Role::End, 0), false)]
    );
    // the south block is the north one mirrored in the road's line
    let mut mirrored: Vec<Point> = (north.input.outline.iter())
        .map(|p| [p[0], 400_000 - p[1]])
        .collect();
    let mut south_outline = south.input.outline.clone();
    mirrored.sort_unstable();
    south_outline.sort_unstable();
    assert_eq!(south_outline, mirrored);
    assert_eq!(
        end_keys(south),
        [(key(1, Role::Start, 0), key(0, Role::End, 0), false)]
    );
}

// The four streets of section 3.9 with the south one split at [40] (60, 0) and a road from
// there to [41] (60, 40), which `end` adds to the layout.
fn dead_end_into_the_block(end: impl FnOnce(&mut Layout)) -> Layout {
    let mut nodes = FOUR_STREETS_NODES.to_vec();
    nodes.push((40, 60.0, 0.0));
    let mut roads = vec![(10, 40), (40, 11)];
    roads.extend(FOUR_STREETS_ROADS.iter().filter(|&&r| r != (10, 11)));
    let mut l = layout_of(&nodes, &roads, false);
    end(&mut l);
    l.road(40, 41);
    l
}

// The two sides of the road from [40] to [41] in the block's direction, with the visit numbers
// of their ends at [41]: up its west side, and down its east side. [40]'s west pass is the
// first (section 3.9, example 4).
fn road_sides(west_at_41: u32, east_at_41: u32) -> [(u64, u64, bool); 2] {
    [
        (
            key(40, Role::Start, 0),
            key(41, Role::End, west_at_41),
            false,
        ),
        (
            key(41, Role::Start, east_at_41),
            key(40, Role::End, 1),
            false,
        ),
    ]
}

// The road into the block ends at a border connection: where the road goes on out of the map,
// not a dead end.
pub(super) fn border_cap() -> Layout {
    dead_end_into_the_block(|l| {
        let id = l.graph.add_node(point(60.0, 40.0, false), NodeType::Border);
        assert_eq!(id, 41);
    })
}

#[test]
fn a_cap_at_a_border_node_is_land() {
    let blocks = border_cap().blocks();
    assert_eq!(causes(&blocks), []);
    let closed = closed_blocks(&blocks);
    assert_eq!(closed.len(), 1);
    let block = closed[0];
    // the cap's 32 edges are land edges between the road's two sides
    assert_eq!(kinds(block), "c4 s1 c4 s1 -32 s1 c4 s1 c4 s1 c4 s1 c4 s1");
    assert_eq!(block.input.sides.len(), 7);
    assert!(block.input.sides.iter().all(|s| !s.dead_end));
    // the two sides end at [41] as ordinary sides do
    for side in road_sides(0, 0) {
        assert!(end_keys(block).contains(&side));
    }
}

// A footpath goes on from the road's end [41] to [42] (60, 60).
pub(super) fn footpath_cap() -> Layout {
    dead_end_into_the_block(|l| {
        l.node(41, 60.0, 40.0);
        l.node(42, 60.0, 60.0);
        l.road_with(41, 42, |edge| {
            edge.primary_type = TransitType::Foot;
            edge.allowed_types = TransitFlags::FOOT;
            edge.sidewalks = SidewalkSides::NONE;
            edge.width = FOOTPATH_M;
            edge.fwd_lanes = 0;
            edge.bkw_lanes = 0;
        });
    })
}

#[test]
fn a_cap_with_a_footpath_attached_is_land_and_its_two_passes_are_numbered() {
    let blocks = footpath_cap().blocks();
    assert_eq!(causes(&blocks), []);
    let closed = closed_blocks(&blocks);
    assert_eq!(closed.len(), 1);
    let block = closed[0];
    // The path parts the cap in two, and two dead-end sides at one road end would share their
    // keys: the cap is land (section 3.14, 11), and so are the path's own edges. Seven sides,
    // none a dead end.
    assert_eq!(block.input.sides.len(), 7);
    assert!(block.input.sides.iter().all(|s| !s.dead_end));
    // between the road's two sides: the cap's two parts and the path's own edges, 48 land
    // edges after thinning
    let letters = kinds(block);
    assert_eq!(letters, "c4 s1 c4 s1 -48 s1 c4 s1 c4 s1 c4 s1 c4 s1");
    // The outline passes [41] twice: the cap's sector is parted into two chains, numbered
    // along the sector. The sector runs from the arm's left side (the arm points away from the
    // node, south: its left is the east side) round the cap to its right side, so the east
    // side's chain is the first pass and the west side's the second.
    let sides = end_keys(block);
    for side in road_sides(1, 0) {
        assert!(sides.contains(&side), "{letters}");
    }
    let mut all: Vec<u64> = sides.iter().flat_map(|s| [s.0, s.1]).collect();
    assert_eq!(block.input.key, closed_block_key(&mut all));
}

// A ring of 40 m with four arms of 120 m; the ends of the east arm [1] (120, 0) and of the
// south arm [2] (0, 120) are joined through a new corner at (120, 120).
pub(super) fn roundabout_beside_a_block() -> Layout {
    let (mut graph, _) = converted_ring(40.0, &[0.0, 90.0, 180.0, 270.0], (1, 1), false).unwrap();
    let corner = graph.add_node(point(120.0, 120.0, false), NodeType::Junction);
    let mut l = Layout { graph };
    l.road(1, corner);
    l.road(corner, 2);
    l
}

#[test]
fn a_roundabout_beside_a_closed_block_bounds_it_with_a_land_edge() {
    // The block between the two arms is closed: two arms, two streets, and the ring's outer
    // curb between the arms.
    let mut l = roundabout_beside_a_block();
    let blocks = l.blocks();
    assert_eq!(causes(&blocks), []);
    let closed = closed_blocks(&blocks);
    assert_eq!(closed.len(), 1);
    let block = closed[0];
    // The three bends ([1], the corner and [2]) turn 90 degrees: each is a street corner with
    // a curb return (section 3.9, "A tight turn", round B), so four street sides: from the
    // east arm's junction on the ring out along the arm to [1], on to the corner, on to [2]
    // and back along the south arm to its junction on the ring (one side round the three
    // bends before). Then a curb return (the arm is a street, the ring is not), the ring's
    // curb as land edges, a curb return.
    // the corner at (120, 120) is the last node added
    let corner = l.graph.node_count() as u32 - 1;
    let on_ring = |arm: usize| {
        let edge = l.graph.edge(arm);
        let ends = [edge.start_node, edge.end_node].map(|n| l.graph.get_valid_node(n));
        ends[usize::from(ends[0] == 1 || ends[0] == 2)]
    };
    let mut want: Vec<(u64, u64, bool)> = [
        (on_ring(0), 1),
        (1, corner),
        (corner, 2),
        (2, on_ring(1)),
    ]
    .iter()
    .map(|&(a, b)| (key(a, Role::Start, 0), key(b, Role::End, 0), false))
    .collect();
    let mut got = end_keys(block);
    want.sort_unstable();
    got.sort_unstable();
    assert_eq!(got, want);
    // from the smallest vertex, where the south arm's curb return begins: the return, the
    // ring's curb, the east arm's return, and the four sides with the bends' returns between
    assert_eq!(kinds(block), "c3 -18 c3 s1 c4 s1 c4 s1 c4 s1");
    let mut ends: Vec<u64> = want.iter().flat_map(|&(a, b, _)| [a, b]).collect();
    assert_eq!(block.input.key, closed_block_key(&mut ends));
}
