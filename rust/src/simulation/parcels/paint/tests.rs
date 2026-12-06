// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the paint (`docs/parcels.md` section 2, `PARCEL-09` bars P9a-1 to P9a-7): the
//! gestures by coordinates, the session, the two-land-use rule and the paint on real blocks.

use super::super::blocks::{
    BlockLand, Frontage, RoadBlock, RoadBlocks, WorldFrame, blocks_from_roads,
};
use super::super::types::{Block, BlockInput, BuiltParcel, EdgeKind, NO_SIDE, Point, StreetSide};
use super::{
    ChunkKey, PaintBlocks, PaintRaster, ScanScratch, TEXEL_MM, Texel, TexelChange, outline_spans,
};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::network::roadbed::fixtures::{finalize, point, road_edge};
use crate::simulation::network::types::NodeType;
use std::collections::{BTreeMap, BTreeSet};

mod gestures;
mod session;
mod town;
mod zoning;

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

/// Four streets round a block of 120 m by 80 m with corners [10] (100, 100) to [14], and
/// stubs of 60 m beyond each corner: the block of `docs/parcels.md` section 3.9.
pub(super) fn four_streets() -> Layout {
    let nodes = [
        (10, 100.0, 100.0),
        (11, 220.0, 100.0),
        (13, 100.0, 180.0),
        (14, 220.0, 180.0),
        (20, 40.0, 100.0),
        (21, 280.0, 100.0),
        (22, 40.0, 180.0),
        (23, 280.0, 180.0),
        (24, 100.0, 40.0),
        (25, 100.0, 240.0),
        (26, 220.0, 40.0),
        (27, 220.0, 240.0),
    ];
    let roads = [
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
    layout_of(&nodes, &roads)
}

/// The four streets with a lone road standing in the block, from (140, 140) to (180, 140): a
/// closed block with a hole, cut in two.
pub(super) fn lone_road_in_a_block() -> Layout {
    let mut l = four_streets();
    l.node(50, 140.0, 140.0);
    l.node(51, 180.0, 140.0);
    l.road(50, 51);
    l
}

/// A town of one row of `n` blocks of 100 m by 80 m along x from (100, 100), with the streets
/// round them: nodes `1 + k` on z = 100 and `1 + (n + 1) + k` on z = 180.
pub(super) fn row_town(n: u32) -> Layout {
    let mut nodes = Vec::new();
    let mut roads = Vec::new();
    for row in 0..2 {
        for k in 0..=n {
            let id = 1 + row * (n + 1) + k;
            nodes.push((id, 100.0 + 100.0 * k as f32, 100.0 + 80.0 * row as f32));
            if k < n {
                roads.push((id, id + 1));
            }
            if row == 0 {
                roads.push((id, id + n + 1));
            }
        }
    }
    layout_of(&nodes, &roads)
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
    let frontage = own_roads(&input.edge_kind);
    RoadBlock {
        land: BlockLand::Closed,
        origin,
        input,
        frontage,
    }
}

// Each street edge on a road of its own: the edge's index, side 1.
fn own_roads(kinds: &[EdgeKind]) -> Vec<Option<Frontage>> {
    let road = |(e, &kind): (usize, &EdgeKind)| {
        (kind == EdgeKind::Street).then_some(Frontage {
            edge: e as u32,
            side: 1,
        })
    };
    kinds.iter().enumerate().map(road).collect()
}

/// A block of the kernel's tests as a block on the roads at `origin`, with `built` parcels. It
/// is written as large land, which the split is given whole under both methods (section
/// 3.10): the paint's cut then cuts it as the kernel's own tests do.
pub(super) fn road_block_of(block: &Block, origin: Point, built: Vec<BuiltParcel>) -> RoadBlock {
    RoadBlock {
        land: BlockLand::Large { cell: (0, 0) },
        origin,
        input: BlockInput {
            key: block.key(),
            outline: block.outline().to_vec(),
            edge_kind: block.edge_kinds().to_vec(),
            edge_side: block.edge_sides().to_vec(),
            sides: (block.sides().iter())
                .map(|s| StreetSide {
                    start_key: s.start_key,
                    end_key: s.end_key,
                    dead_end: s.dead_end,
                })
                .collect(),
            built,
        },
        frontage: own_roads(block.edge_kinds()),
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

/// The block store's chunk lookup as the paint needs it, made from a list of blocks: per world
/// cell the blocks whose bounding boxes touch it.
pub(super) struct ChunkIndex<'a> {
    by_chunk: BTreeMap<ChunkKey, Vec<u64>>,
    by_key: BTreeMap<u64, &'a RoadBlock>,
}

impl<'a> ChunkIndex<'a> {
    pub(super) fn new(world: &WorldFrame, blocks: &'a [RoadBlock]) -> ChunkIndex<'a> {
        let mut by_chunk: BTreeMap<ChunkKey, Vec<u64>> = BTreeMap::new();
        let mut by_key = BTreeMap::new();
        for b in blocks {
            assert!(
                by_key.insert(b.input.key, b).is_none(),
                "block keys are unique"
            );
            let (mut lo, mut hi) = ([i64::MAX; 2], [i64::MIN; 2]);
            for p in &b.input.outline {
                for c in 0..2 {
                    lo[c] = lo[c].min(p[c] + b.origin[c]);
                    hi[c] = hi[c].max(p[c] + b.origin[c]);
                }
            }
            let (c0, c1) = (world.cell_of(lo), world.cell_of(hi));
            for i in c0.0..=c1.0 {
                for j in c0.1..=c1.1 {
                    by_chunk.entry((i, j)).or_default().push(b.input.key);
                }
            }
        }
        for keys in by_chunk.values_mut() {
            keys.sort_unstable();
        }
        ChunkIndex { by_chunk, by_key }
    }
}

impl PaintBlocks for ChunkIndex<'_> {
    fn blocks_in_chunk(&self, chunk: ChunkKey, out: &mut Vec<u64>) {
        out.clear();
        if let Some(keys) = self.by_chunk.get(&chunk) {
            out.extend_from_slice(keys);
        }
    }

    fn block(&self, key: u64) -> Option<&RoadBlock> {
        self.by_key.get(&key).copied()
    }
}

#[test]
fn texel_centres_never_lie_on_a_world_cell_line() {
    // large land is cut at the cell lines; no texel centre can be counted in two cells' blocks
    assert_eq!((512_000 - TEXEL_MM / 2) % TEXEL_MM, TEXEL_MM / 2);
}
