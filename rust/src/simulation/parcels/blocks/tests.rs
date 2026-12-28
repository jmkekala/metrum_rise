// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the block maker on hand-made road layouts (`docs/parcels.md` section 3.15, row B2).

use super::super::geom::{is_simple, polygons_overlap, twice_area};
use super::super::types::{Block, EdgeKind, NO_SIDE, Point};
#[cfg(test)]
use super::keys::{Role, node_key};
use super::{
    APRON_DEPTH_MM, BlockLand, RoadBlock, RoadBlocks, WORLD_CELL_MM, WorldFrame,
    blocks_with_large_land,
};
#[cfg(test)]
use super::DefectCause;
use crate::simulation::network::graph::{Edge, RegionGraph};
#[cfg(test)]
use crate::simulation::network::graph::SidewalkSides;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::network::roadbed::fixtures::{finalize, point, road_edge};
use crate::simulation::network::types::NodeType;

#[cfg(test)]
mod circles_fixtures;
#[cfg(test)]
mod circles;
mod closed_fixtures;
#[cfg(test)]
pub(crate) mod closed;
mod holes_fixtures;
#[cfg(test)]
mod holes;
#[cfg(test)]
mod large;
mod paths_fixtures;
#[cfg(test)]
mod paths;
pub mod reach_fixtures;
#[cfg(test)]
pub(crate) mod reach;
pub mod split_fixtures;
#[cfg(test)]
pub(crate) mod split;
pub mod store_fixtures;
#[cfg(test)]
pub(crate) mod store;
#[cfg(test)]
mod thin;
#[cfg(test)]
mod wedges;
#[cfg(test)]
mod zoned;
#[cfg(test)]
mod zoned_window;

// A world of 4,096 m about the origin: cell lines at multiples of 512 m.
pub(crate) fn world() -> WorldFrame {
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

    /// The blocks of the layout as built so far, in [`world`].
    pub(super) fn blocks(&mut self) -> RoadBlocks {
        self.blocks_in(&world())
    }

    /// The blocks of the layout as built so far, in `world`.
    pub(super) fn blocks_in(&mut self, world: &WorldFrame) -> RoadBlocks {
        finalize(&mut self.graph);
        let roadbed = compiled(&self.graph);
        let blocks = blocks_with_large_land(&self.graph, &roadbed, world);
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

#[cfg(test)]
/// A side without a sidewalk on the edge's building side `side`.
pub(super) fn without_sidewalk(side: i8) -> impl FnOnce(&mut Edge) {
    move |edge| {
        // building side 1 is the left end of the cross-section
        edge.sidewalks = SidewalkSides::of_ends(side != 1, side != -1);
    }
}

/// A block's outline on the world lattice.
pub fn world_outline(block: &RoadBlock) -> Vec<Point> {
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
        // a closed block is at most 512 m across; a part of large land lies within the
        // apron's depth (and a millimetre of rounding) of its cell (section 3.5, step 3)
        let most = WORLD_CELL_MM + 2 * (APRON_DEPTH_MM + 1);
        assert!(
            hi[0] - lo[0] <= most && hi[1] - lo[1] <= most,
            "within size"
        );
        // counted from the corner of the cell that holds the smallest vertex: a vertex in the
        // cell below it has a negative y, none is farther than a cell and a block away
        assert!(lo[0] >= 0 && lo[1] > -512_000 && hi[0] <= 1_024_000 && hi[1] <= 1_024_000);
        assert!(
            input.edge_kind.contains(&EdgeKind::Street),
            "has a street edge"
        );
        for (side, got) in normal.sides().iter().enumerate() {
            let given = input.sides[side];
            assert_eq!(
                (got.start_key, got.end_key, got.dead_end, got.rim),
                (given.start_key, given.end_key, given.dead_end, given.rim),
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

#[cfg(test)]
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

/// The products record: with `PARCEL06_RECORD` set to a file's path, every result of blocks
/// from nothing in a test run is appended to that file, one line a list (`L`: the counts and
/// one hash of everything), one a block (`B`: its hash, land and smallest world vertex) and one
/// a defect (`D`). Each line begins with the test's name; a result made on a pool's worker
/// says `worker`. With `PARCEL06_RECORD_FULL` set as well, each block is also written whole
/// (`F`: land, smallest vertex, key, outline on the world lattice, kinds, sides), for
/// measuring a difference. Two runs gave the same products when their files, sorted, are equal: that
/// is how a change that must move no outline, kind, side or key is shown to move none.
pub(super) fn record_products(blocks: &RoadBlocks) {
    use std::hash::{Hash, Hasher};
    use std::io::Write;
    use std::sync::{Mutex, OnceLock};
    static FILE: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
    let file = FILE.get_or_init(|| {
        let path = std::env::var_os("PARCEL06_RECORD")?;
        let mut options = std::fs::OpenOptions::new();
        let file = options.create(true).append(true).open(path);
        Some(Mutex::new(file.expect("the record's file")))
    });
    let Some(file) = file else {
        return;
    };
    // a side without a rim is written as it was before sides had one, so records of the two
    // compare (`ROAD-149`)
    let hash = |text: &str| {
        let text = text.replace(", rim: None", "");
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        text.hash(&mut hasher);
        hasher.finish()
    };
    let full = std::env::var_os("PARCEL06_RECORD_FULL").is_some();
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("worker");
    let mut lines = format!(
        "L {name} blocks={} defects={} {:016x}\n",
        blocks.blocks.len(),
        blocks.defects.len(),
        hash(&format!("{blocks:?}"))
    );
    for block in &blocks.blocks {
        let first = block.input.outline.first().copied().unwrap_or([0, 0]);
        let at = [block.origin[0] + first[0], block.origin[1] + first[1]];
        let hashed = hash(&format!("{block:?}"));
        lines.push_str(&format!("B {name} {hashed:016x} {:?} {at:?}\n", block.land));
        if full {
            let input = &block.input;
            let kinds: Vec<u8> = input.edge_kind.iter().map(|&kind| kind as u8).collect();
            let line = format!(
                "F {name} | {:?} | {at:?} | {:016x} | {:?} | {kinds:?} | {:?} | {:?}\n",
                block.land,
                input.key,
                world_outline(block),
                input.edge_side,
                input.sides
            );
            lines.push_str(&line.replace(", rim: None", ""));
        }
    }
    for defect in &blocks.defects {
        lines.push_str(&format!("D {name} {defect:?}\n"));
    }
    let mut file = file.lock().expect("the record's lock");
    file.write_all(lines.as_bytes())
        .expect("the record written");
}

pub fn closed_blocks(blocks: &RoadBlocks) -> Vec<&RoadBlock> {
    blocks
        .blocks
        .iter()
        .filter(|b| b.land == BlockLand::Closed)
        .collect()
}

#[cfg(test)]
pub(super) fn causes(blocks: &RoadBlocks) -> Vec<DefectCause> {
    blocks.defects.iter().map(|d| d.cause).collect()
}

#[cfg(test)]
pub(super) fn key(node: u32, role: Role, visit: u32) -> u64 {
    node_key(node, role, visit)
}
