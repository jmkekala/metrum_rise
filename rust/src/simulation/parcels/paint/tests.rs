// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the paint (`docs/parcels.md` section 2, `PARCEL-09` bars P9a-1 to P9a-7): the
//! gestures by coordinates and the session. Round F2 removed the tests of what paint zoned (the
//! count, the majority, each parcel's land use at its rectangle's centre, the blocks to count
//! again): zoning is by frontage lines (`frontage`, section 20).

use super::super::blocks::{BlockLand, RoadBlock, RoadBlocks, WorldFrame, blocks_from_roads};
use super::super::types::{Block, BlockInput, EdgeKind, NO_SIDE, Point, StreetSide};
use super::{PaintRaster, ScanScratch, TEXEL_MM, Texel, TexelChange, outline_spans};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::network::roadbed::fixtures::{finalize, point, road_edge};
use crate::simulation::network::types::NodeType;
use std::collections::BTreeSet;

mod gestures;
mod session;

/// A world of 4,096 m from the origin: cell lines at multiples of 512 m.
pub(super) fn world() -> WorldFrame {
    WorldFrame::new((0.0, 0.0), (4096.0, 4096.0))
}

/// A road layout built through the road graph's own edits, as the block maker's tests build
/// theirs: nodes with chosen ids, two-lane roads with sidewalks (road land 5 m each side of the
/// centre line).
pub(super) struct Layout {
    pub(super) graph: RegionGraph,
}

impl Layout {
    pub(super) fn new() -> Layout {
        Layout {
            graph: RegionGraph::new(),
        }
    }

    /// Adds the node with id `id` at `(x, z)` metres; ids below it not yet used become nodes
    /// without roads far away.
    pub(super) fn node(&mut self, id: u32, x: f32, z: f32) -> u32 {
        while (self.graph.node_count() as u32) < id {
            let filler = self.graph.node_count() as f32;
            self.graph.add_node(
                point(3900.0, 3900.0 + filler * 0.1, false),
                NodeType::Junction,
            );
        }
        let got = self.graph.add_node(point(x, z, false), NodeType::Junction);
        assert_eq!(got, id, "node ids are given in ascending order");
        got
    }

    /// A two-lane road with sidewalks from node `a` to node `b` through `between` (metres).
    pub(super) fn road_through(&mut self, a: u32, b: u32, between: &[(f64, f64)]) -> usize {
        let mut line = vec![self.graph.node(a).pos];
        line.extend(
            between
                .iter()
                .map(|&(x, z)| point(x as f32, z as f32, false)),
        );
        line.push(self.graph.node(b).pos);
        let mut edge = road_edge(a, b, line, 7.0);
        edge.fwd_lanes = 1;
        edge.bkw_lanes = 1;
        self.graph.add_edge(edge)
    }

    /// A straight two-lane road with sidewalks from node `a` to node `b`.
    pub(super) fn road(&mut self, a: u32, b: u32) -> usize {
        self.road_through(a, b, &[])
    }

    /// The layout laid out, its roadbed compiled and its blocks made in [`world`].
    pub(super) fn build(mut self) -> Built {
        finalize(&mut self.graph);
        let mut roadbed = RoadbedSystem::new(512.0);
        roadbed.compile_dirty(&self.graph);
        assert!(roadbed.failed_nodes().is_empty(), "every node lays out");
        let blocks = blocks_from_roads(&self.graph, &roadbed, &world());
        assert!(blocks.defects.is_empty(), "{:?}", blocks.defects);
        Built { roadbed, blocks }
    }
}

/// A layout's roadbed and blocks.
pub(super) struct Built {
    pub(super) roadbed: RoadbedSystem,
    pub(super) blocks: RoadBlocks,
}

impl Built {
    pub(super) fn refs(&self) -> Vec<&RoadBlock> {
        self.blocks.blocks.iter().collect()
    }
}

/// A layout from its nodes `(id, x, z)` and straight roads `(from, to)`.
pub(super) fn layout_of(nodes: &[(u32, f32, f32)], roads: &[(u32, u32)]) -> Layout {
    let mut l = Layout::new();
    for &(id, x, z) in nodes {
        l.node(id, x, z);
    }
    for &(a, b) in roads {
        l.road(a, b);
    }
    l
}

/// A grid town of four blocks: nodes 1 to 9 at x = 150, 250, 350 and z = 150, 230, 310.
pub(super) fn grid_town() -> Layout {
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
    layout_of(&nodes, &roads)
}

/// A block written by hand: `outline` counter-clockwise from its smallest vertex, the edges in
/// `streets` street edges (each run its own side), the others land.
pub(super) fn hand_block(
    key: u64,
    origin: Point,
    outline: &[Point],
    streets: &[usize],
) -> RoadBlock {
    let n = outline.len();
    let mut edge_kind = vec![EdgeKind::Land; n];
    let mut edge_side = vec![NO_SIDE; n];
    let mut sides = Vec::new();
    for e in 0..n {
        if streets.contains(&e) {
            edge_kind[e] = EdgeKind::Street;
            // a street edge after a street edge continues its side
            if e > 0 && streets.contains(&(e - 1)) {
                edge_side[e] = sides.len() as u32 - 1;
            } else {
                edge_side[e] = sides.len() as u32;
                sides.push(StreetSide {
                    start_key: key * 100 + e as u64,
                    end_key: key * 100 + e as u64 + 50,
                    dead_end: false,
                });
            }
        }
    }
    let input = BlockInput {
        key,
        outline: outline.to_vec(),
        edge_kind,
        edge_side,
        sides,
        built: vec![],
    };
    assert_eq!(
        Block::new(&input).map(|b| b.outline().to_vec()),
        Ok(outline.to_vec())
    );
    RoadBlock {
        land: BlockLand::Closed,
        origin,
        input,
    }
}

/// Every texel whose centre `block`'s outline holds, by the row scan.
pub(super) fn texels_of(raster: &PaintRaster, block: &RoadBlock) -> BTreeSet<Texel> {
    let mut out = BTreeSet::new();
    outline_spans(
        raster,
        block.origin,
        &block.input.outline,
        (0, i32::MAX),
        &mut ScanScratch::default(),
        |j, i0, i1| out.extend((i0..=i1).map(|i| [i, j])),
    );
    out
}

/// A world point inside `block`: the centre of its first texel in row order.
pub(super) fn inside(raster: &PaintRaster, block: &RoadBlock) -> Point {
    let first = *texels_of(raster, block)
        .iter()
        .min_by_key(|t| (t[1], t[0]))
        .expect("the block holds a texel centre");
    raster.centre(first)
}

/// The texels of a change list, as a set.
pub(super) fn texel_set(changes: &[TexelChange]) -> BTreeSet<Texel> {
    changes.iter().map(|c| c.texel).collect()
}

/// A world point in millimetres from metres.
pub(super) fn mm(x: f64, z: f64) -> Point {
    [(x * 1000.0).round() as i64, (z * 1000.0).round() as i64]
}

#[test]
fn texel_centres_never_lie_on_a_world_cell_line() {
    // large land is cut at the cell lines; no texel centre can be counted in two cells' blocks
    assert_eq!((512_000 - TEXEL_MM / 2) % TEXEL_MM, TEXEL_MM / 2);
}
