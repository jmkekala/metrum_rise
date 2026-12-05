// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the block maker on hand-made road layouts (`docs/parcels.md` section 3.15, row B2).

use super::super::geom::{is_simple, polygons_overlap, twice_area};
use super::super::types::{Block, EdgeKind, NO_SIDE, Point};
use super::keys::{Role, node_key};
use super::{BlockLand, DefectCause, RoadBlock, RoadBlocks, WorldFrame, blocks_from_roads};
use crate::simulation::network::graph::{Edge, RegionGraph, SidewalkSides};
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::network::roadbed::fixtures::{finalize, point, road_edge};
use crate::simulation::network::types::NodeType;

mod closed;
mod thin;

// A world of 4,096 m about the origin: cell lines at multiples of 512 m.
pub(super) fn world() -> WorldFrame {
    WorldFrame::new((-2048.0, -2048.0), (4096.0, 4096.0))
}

/// A road layout under construction: nodes with chosen ids, two-lane roads with sidewalks
/// (chains 5 m from the centre line) between them.
pub(super) struct Layout {
    pub(super) graph: RegionGraph,
}

impl Layout {
    pub(super) fn new() -> Layout {
        Layout {
            graph: RegionGraph::new(),
        }
    }

    /// Adds the node with id `id` at `(x, z)`. Ids not yet used below it become nodes without
    /// roads, far away.
    pub(super) fn node(&mut self, id: u32, x: f32, z: f32) -> u32 {
        while (self.graph.node_count() as u32) < id {
            let filler = self.graph.node_count() as f32;
            self.graph
                .add_node(point(-1900.0, -1900.0 + filler, false), NodeType::Junction);
        }
        let got = self.graph.add_node(point(x, z, false), NodeType::Junction);
        assert_eq!(got, id, "node ids are given in ascending order");
        got
    }

    /// A straight two-lane road with sidewalks from node `a` to node `b`.
    pub(super) fn road(&mut self, a: u32, b: u32) -> usize {
        self.road_with(a, b, |_| {})
    }

    /// [`Self::road`], with `change` applied to the edge before it is added.
    pub(super) fn road_with(&mut self, a: u32, b: u32, change: impl FnOnce(&mut Edge)) -> usize {
        let (pa, pb) = (self.graph.node(a).pos, self.graph.node(b).pos);
        let mut edge = road_edge(a, b, vec![pa, pb], 7.0);
        edge.fwd_lanes = 1;
        edge.bkw_lanes = 1;
        change(&mut edge);
        self.graph.add_edge(edge)
    }

    /// The blocks of the layout as built so far.
    pub(super) fn blocks(&mut self) -> RoadBlocks {
        finalize(&mut self.graph);
        let roadbed = compiled(&self.graph);
        let blocks = blocks_from_roads(&self.graph, &roadbed, &world());
        check(&blocks);
        blocks
    }
}

pub(super) fn compiled(graph: &RegionGraph) -> RoadbedSystem {
    let mut roadbed = RoadbedSystem::new(512.0);
    roadbed.compile_dirty(graph);
    assert!(roadbed.failed_nodes().is_empty(), "every node lays out");
    roadbed
}

/// A side without a sidewalk on the edge's building side `side`.
pub(super) fn without_sidewalk(side: i8) -> impl FnOnce(&mut Edge) {
    move |edge| {
        // building side 1 is the left end of the cross-section
        edge.sidewalks = SidewalkSides::of_ends(side != 1, side != -1);
    }
}

/// A block's outline on the world lattice.
pub(super) fn world_outline(block: &RoadBlock) -> Vec<Point> {
    block
        .input
        .outline
        .iter()
        .map(|p| [p[0] + block.origin[0], p[1] + block.origin[1]])
        .collect()
}

/// What every result must satisfy: each block passes the split's own check and its exact test
/// of a simple polygon, runs counter-clockwise from its smallest vertex, is within size, keeps
/// its sides in the normal form's order, and shares no area with another block.
pub(super) fn check(blocks: &RoadBlocks) {
    let outlines: Vec<Vec<Point>> = blocks.blocks.iter().map(world_outline).collect();
    for (index, block) in blocks.blocks.iter().enumerate() {
        let input = &block.input;
        let normal = Block::new(input).expect("the split accepts the block");
        assert_eq!(normal.outline(), &input.outline[..], "normal form already");
        assert!(is_simple(&input.outline));
        assert!(twice_area(&input.outline) > 0);
        let (lo, hi) = input
            .outline
            .iter()
            .fold(([i64::MAX; 2], [i64::MIN; 2]), |(lo, hi), p| {
                (
                    [lo[0].min(p[0]), lo[1].min(p[1])],
                    [hi[0].max(p[0]), hi[1].max(p[1])],
                )
            });
        assert!(
            hi[0] - lo[0] <= 512_000 && hi[1] - lo[1] <= 512_000,
            "within size"
        );
        assert!(lo[0] >= 0 && lo[1] >= 0, "counted from its cell's corner");
        assert!(
            input.edge_kind.contains(&EdgeKind::Street),
            "has a street edge"
        );
        for (side, got) in normal.sides().iter().enumerate() {
            let given = input.sides[side];
            assert_eq!(
                (got.start_key, got.end_key, got.dead_end),
                (given.start_key, given.end_key, given.dead_end),
                "sides are in the normal form's order"
            );
        }
        for (edge, &kind) in input.edge_kind.iter().enumerate() {
            assert_eq!(kind == EdgeKind::Street, input.edge_side[edge] != NO_SIDE);
        }
        for other in &outlines[index + 1..] {
            assert!(
                !polygons_overlap(&outlines[index], other),
                "blocks are disjoint"
            );
        }
    }
}

/// One line per block and defect, in metres: for reading a result when a test is written.
pub(super) fn dump(blocks: &RoadBlocks) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for block in &blocks.blocks {
        let _ = write!(
            out,
            "{:?} key {:016x} n {}:",
            block.land,
            block.input.key,
            block.input.outline.len()
        );
        let outline = world_outline(block);
        for (i, p) in outline.iter().enumerate() {
            let kind = match block.input.edge_kind[i] {
                EdgeKind::Land => '-',
                EdgeKind::Street => 's',
                EdgeKind::CurbReturn => 'c',
            };
            let _ = write!(
                out,
                " ({:.3},{:.3}){kind}",
                p[0] as f64 / 1000.0,
                p[1] as f64 / 1000.0
            );
        }
        for side in &block.input.sides {
            let _ = write!(
                out,
                "\n    side {:016x} -> {:016x} dead {}",
                side.start_key, side.end_key, side.dead_end
            );
        }
        out.push('\n');
    }
    for defect in &blocks.defects {
        let _ = writeln!(
            out,
            "defect {:?} at {:?} owners {:?}",
            defect.cause, defect.at, defect.owners
        );
    }
    out
}

/// The kinds of a block's edges as a string: `s` street, `c` curb return, `-` land; runs of one
/// letter are written once with their length.
pub(super) fn kinds(block: &RoadBlock) -> String {
    let mut out = String::new();
    let mut run: Option<(char, usize)> = None;
    let letter = |kind: EdgeKind| match kind {
        EdgeKind::Land => '-',
        EdgeKind::Street => 's',
        EdgeKind::CurbReturn => 'c',
    };
    for &kind in &block.input.edge_kind {
        match run {
            Some((c, count)) if c == letter(kind) => run = Some((c, count + 1)),
            _ => {
                if let Some((c, count)) = run {
                    out.push_str(&format!("{c}{count} "));
                }
                run = Some((letter(kind), 1));
            }
        }
    }
    if let Some((c, count)) = run {
        out.push_str(&format!("{c}{count}"));
    }
    out
}

pub(super) fn closed_blocks(blocks: &RoadBlocks) -> Vec<&RoadBlock> {
    blocks
        .blocks
        .iter()
        .filter(|b| b.land == BlockLand::Closed)
        .collect()
}

pub(super) fn causes(blocks: &RoadBlocks) -> Vec<DefectCause> {
    blocks.defects.iter().map(|d| d.cause).collect()
}

pub(super) fn key(node: u32, role: Role, visit: u32) -> u64 {
    node_key(node, role, visit)
}
