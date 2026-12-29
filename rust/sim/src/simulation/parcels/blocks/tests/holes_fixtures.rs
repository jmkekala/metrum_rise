// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `holes` that other test modules use too.

#[cfg(test)]
use crate::simulation::network::roadbed::fixtures::finalize;
use crate::simulation::parcels::blocks::WorldFrame;
#[cfg(test)]
use crate::simulation::parcels::blocks::{RoadBlock, RoadBlocks, blocks_with_large_land};
use crate::simulation::parcels::blocks::tests::Layout;
#[cfg(test)]
use crate::simulation::parcels::blocks::tests::{check, compiled};
#[cfg(test)]
use crate::simulation::parcels::generate::Rng;
#[cfg(test)]
use crate::simulation::parcels::types::StreetSide;

#[cfg(test)]
pub(super) fn side(start_key: u64, end_key: u64) -> StreetSide {
    StreetSide {
        start_key,
        end_key,
        dead_end: false,
        rim: None,
    }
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

#[cfg(test)]
pub(super) fn end_keys(block: &RoadBlock) -> Vec<(u64, u64, bool)> {
    block
        .input
        .sides
        .iter()
        .map(|s| (s.start_key, s.end_key, s.dead_end))
        .collect()
}

#[cfg(test)]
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

#[cfg(test)]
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

/// The nodes of a layout (id, x, z) and its roads (from, to).
pub type Plan = (Vec<(u32, f32, f32)>, Vec<(u32, u32)>);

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
