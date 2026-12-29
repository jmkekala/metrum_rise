// SPDX-License-Identifier: GPL-3.0-or-later

//! Blocks from the road graph (`PARCEL-06`, `docs/parcels.md` section 3): the land between
//! roads as the split's input, made from the roadbed's outer chains.
//!
//! [`blocks_from_roads`] is a pure function of a road graph and its roadbed. It reads the outer
//! chains and wall runs of every grounded piece, follows them corner to corner into loops, puts
//! them on the millimetre lattice, thins them, and gives out one [`RoadBlock`] per closed block
//! with edge kinds, street sides, dead-end marks and stable keys; it keeps nothing between
//! calls. Since round U4 (section 20.32) it makes no block of large land: open land has no block
//! until it is zoned, and the book's zoned blocks are made from the curb (`zoned`), large land's
//! rule per cell serving only rule 7's fall-back.
//!
//! The steps and their files:
//!
//! 1. `chains`: every chain as lattice points, each edge with what it runs along (section 3.8).
//! 2. `loops`: chains linked by their corners into loops, rings told from island loops, closed
//!    blocks from large land (sections 3.2 and 3.4), and the thinning (section 3.3).
//! 3. `closed`: a closed block from its ring and the island loops inside it; `keys`: sides'
//!    and blocks' keys (section 3.9).
//! 4. `curb`: large land's curb by place, the chains inside one world cell cut at the cell's
//!    lines and thinned; `large`: large land's rule per world cell, with `overlay` (section
//!    3.5), read by rule 7's fall-back of zoned blocks (`zoned`) and, whole, by tests only.
//! 5. `holes`: land that goes round road land, cut along a line through each hole (section
//!    3.6), for closed blocks and large land alike.
//!
//! 6. `store`: the closed blocks and the curb kept between edits and brought up to date by
//!    working only the land an edit touches (section 3.11); the parcel book holds one.
//! 7. `reach`: what the split is given for a block (section 3.10): a deep closed block under
//!    the box split is trimmed to its streets' reach ([`split_input`], [`split_road_block`]).
//!    A function of one block; the blocks themselves and the store do not change for it.
//! 8. `open_curb`: open land's street sides read off the store's curb across world cells, for
//!    the zoning tool (section 20.32, round U3): the street edges round a point and a side
//!    followed edge by edge until it ends.
//!
//! [`mod@bench`] is the fixture of that benchmark (`benches/parcel_blocks_benchmark.rs`, section
//! 3.12): the benchmark city's roads, the backgrounds and the edits of the locality check.

pub mod bench;
mod chains;
mod closed;
mod corner;
mod curb;
mod holes;
mod keys;
pub mod large;
pub mod loops;
mod open_curb;
pub(crate) mod overlay;
#[cfg(test)]
mod overlay_tests;
pub mod reach;
mod store;
#[cfg(any(test, feature = "test-support"))]
pub mod tests;
mod zoned;

use super::types::{BlockError, BlockInput, Point};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::{PieceId, RoadbedSystem};
use rayon::prelude::*;

pub use reach::{split_blocks, split_road_block};
pub use reach::split_input;
pub(super) use keys::closed_block_key;
pub(super) use reach::{Given, Taken, claim_shapes, frontage_land, nearest_edge};
#[cfg(any(test, feature = "test-support"))]
pub use large::{holes_dropped, read_every_hole};
#[cfg(test)]
pub(super) use large::needles_dropped;
pub(super) use reach::TAKE_OUT_SEAM_MM;
#[cfg(any(test, feature = "test-support"))]
pub use reach::OVERLAY_SHIFT_BOUND_UM;
pub use open_curb::OpenSide;
pub use open_curb::OpenStreet;
pub use store::{BlockStore, StoreCounters};
pub use zoned::{
    CurbCopy, OpenBlocks, ZONED_BLOCK_BOUND_MM, ZONED_EDIT_REACH_MM, ZonedBlocks, ZonedClass,
    ZonedCounters, ZonedEdit,
};
pub use zoned::{OpenBlock, OpenDefect, ZonedReach, ZonedWindow};

/// Side of a world cell in millimetres: 512 m, the roadbed's chunk grid.
pub const WORLD_CELL_MM: i64 = 512_000;
/// The closed-block limit in millimetres: a ring whose bounding box is at most this on both
/// axes is a closed block.
pub const CLOSED_BLOCK_LIMIT_MM: i64 = 512_000;
/// The reach in millimetres: how far from a street edge large land counts as block land.
pub const REACH_MM: i64 = 60_000;
/// Depth of an apron in millimetres: the reach and half a metre, so land that is exactly twice
/// the reach across closes without a seam.
pub const APRON_DEPTH_MM: i64 = REACH_MM + 500;
/// The curb sag in millimetres: how far a thinned curb may leave the roadbed's chain towards
/// the land.
pub const CURB_SAG_MM: i64 = 50;
/// The rear sag in millimetres: the same for the rear edges of large land.
pub const REAR_SAG_MM: i64 = 250;

/// The world's rectangle and cell grid on the millimetre lattice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorldFrame {
    /// The corner the world cells are counted from: cell `(i, j)` begins at
    /// `origin + (i, j) * WORLD_CELL_MM`. Also the world's smallest corner.
    pub origin: Point,
    /// The world's largest corner. Large land is cut to the rectangle from `origin` to here.
    pub far: Point,
}

impl WorldFrame {
    /// The frame of a world whose smallest corner is `origin_m` and which is `size_m` across,
    /// both in metres `(x, z)`.
    pub fn new(origin_m: (f64, f64), size_m: (f64, f64)) -> WorldFrame {
        let origin = [lattice(origin_m.0), lattice(origin_m.1)];
        WorldFrame {
            origin,
            far: [origin[0] + lattice(size_m.0), origin[1] + lattice(size_m.1)],
        }
    }

    /// The frame of the game's world: the terrain's origin and the world's two sides.
    pub fn of_world(config: &WorldConfig) -> WorldFrame {
        let (x, z) = config.terrain_world_origin_m();
        WorldFrame::new(
            (f64::from(x), f64::from(z)),
            (f64::from(config.width_m), f64::from(config.height_m)),
        )
    }

    /// The world cell `(i, j)` that holds `point`. A point on a cell line belongs to the cell
    /// that begins there.
    pub fn cell_of(&self, point: Point) -> (i32, i32) {
        (
            (point[0] - self.origin[0]).div_euclid(WORLD_CELL_MM) as i32,
            (point[1] - self.origin[1]).div_euclid(WORLD_CELL_MM) as i32,
        )
    }

    /// The smallest corner of world cell `cell`.
    pub fn cell_corner(&self, cell: (i32, i32)) -> Point {
        [
            self.origin[0] + i64::from(cell.0) * WORLD_CELL_MM,
            self.origin[1] + i64::from(cell.1) * WORLD_CELL_MM,
        ]
    }
}

/// A coordinate in metres on the millimetre lattice: `round(1000 x)`.
pub(super) fn lattice(metres: f64) -> i64 {
    (metres * 1000.0).round() as i64
}

/// Which kind of land a block is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BlockLand {
    /// Land that roads enclose within the closed-block limit. Its outline is the roads' own.
    Closed,
    /// A part of large land of the world cell `(i, j)`: land within the reach of a street edge.
    Large {
        /// The world cell whose curb the part's land is of. The land can reach the apron's
        /// depth into the cells round it (`docs/parcels.md` section 3.5, step 3).
        cell: (i32, i32),
    },
}

/// One block as the roads give it: the split's input and where it lies in the world.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadBlock {
    /// Closed block or large land.
    pub land: BlockLand,
    /// World lattice point that the outline's coordinates are counted from: the corner of the
    /// world cell that holds the outline's smallest vertex.
    pub origin: Point,
    /// The split's input, written in the split's normal form: the outline counter-clockwise
    /// from its smallest vertex, a kind and a side per edge, and the sides with their keys in
    /// the order of their start vertices.
    pub input: BlockInput,
}

/// Why a piece of land gave no block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefectCause {
    /// A chain ends at a corner where no chain begins.
    ChainWithoutSuccessor,
    /// Two chains begin at one corner, or two end there.
    CornerSharedByChains,
    /// A node piece's chains are not the ones its layout describes, so its edges have no kinds.
    ChainsUnlikeLayout,
    /// A loop has fewer than three lattice points, or no area.
    DegenerateLoop,
    /// A closed block with road land inside it, or a piece of one, that the hole cut could not
    /// part: no line through the middle of the hole could be cut on either axis, or an island
    /// loop inside the block gave no loop.
    RoadInsideClosedBlock,
    /// A part of large land that goes round road land or round land out of reach, or a piece
    /// of one, that the hole cut could not part on either axis.
    LargeLandWithHole,
    /// The outline fails the split's exact test of a simple polygon.
    OutlineNotSimple,
    /// A street side of large land ends neither at a node nor on a cell line.
    SideEndUnanchored,
    /// The split's own check of the input refused the block.
    Refused(BlockError),
    /// An apron or a loop reaches farther from its world cell than the overlay's 32-bit
    /// coordinates hold (536 km).
    LandOutOfRange,
    /// A lot cut of the land would lie outside its block or on built land (`PARCEL-102`).
    LotOffItsLand,
}

impl DefectCause {
    // The cause's place in the order of the defects: the order of the variants.
    fn rank(self) -> u8 {
        match self {
            DefectCause::ChainWithoutSuccessor => 0,
            DefectCause::CornerSharedByChains => 1,
            DefectCause::ChainsUnlikeLayout => 2,
            DefectCause::DegenerateLoop => 3,
            DefectCause::RoadInsideClosedBlock => 4,
            DefectCause::LargeLandWithHole => 5,
            DefectCause::OutlineNotSimple => 6,
            DefectCause::SideEndUnanchored => 7,
            DefectCause::Refused(_) => 8,
            DefectCause::LandOutOfRange => 9,
            DefectCause::LotOffItsLand => 10,
        }
    }
}

/// Land that gave no block, with where and which pieces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defect {
    /// Why.
    pub cause: DefectCause,
    /// A world lattice point of the land: the smallest vertex of the loop, outline or piece at
    /// fault.
    pub at: Point,
    /// The owners of the pieces whose chains bound the land, ascending and without repeats.
    pub owners: Vec<PieceId>,
}

/// Every block of a road graph, and the land that gave none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoadBlocks {
    /// The blocks, ordered by the world position of their smallest vertex (x, then z), closed
    /// blocks before large land where two share it, then by their outlines (two pieces of a
    /// hole cut can share a cut end as their smallest vertex). The order does not depend on
    /// piece, node or edge ids.
    pub blocks: Vec<RoadBlock>,
    /// The defects, ordered by place, then cause, then owners.
    pub defects: Vec<Defect>,
}

/// Makes every block of `graph` from nothing.
///
/// `roadbed` must be compiled from `graph`. The same graph and roadbed give the same blocks,
/// bit for bit, whatever the thread count: pieces, loops and cells are worked in parallel and
/// their results are put in a fixed order. The parallel work runs in the extension's shared
/// pool, or in the caller's own pool when the caller is a pool's worker.
///
/// `O(V log V)` for the `V` chain vertices of the grounded pieces (the link by corners), the
/// thinning (`O(k^2)` at worst for a run of `k` vertices in one line), the exact simple-polygon
/// test of each outline (`O(n^2)` for `n` outline vertices), per world cell with large land
/// the costs stated at `curb::cell_curb` and `large::cell_blocks`, and per hole the cost
/// stated at `holes::cut_holes`.
pub fn blocks_from_roads(
    graph: &RegionGraph,
    roadbed: &RoadbedSystem,
    world: &WorldFrame,
) -> RoadBlocks {
    let mut defects = Vec::new();
    let gathered = chains::gather(graph, roadbed, &mut defects);
    blocks_of_chains(&gathered, world, defects)
}

// Everything after the chains are read: loops, thinning, closed blocks. The result does not
// depend on the order of `gathered.chains`. Large land is made by no one here since round U4
// (section 20.32): open land has no block until it is zoned, and the book's zoned blocks are
// made by the window rule from the store's curb.
fn blocks_of_chains(
    gathered: &chains::Gathered,
    world: &WorldFrame,
    mut defects: Vec<Defect>,
) -> RoadBlocks {
    let traced = loops::trace(gathered, world, &mut defects);
    let blocks = closed_of(&traced, gathered, world, &mut defects);
    let made = in_order(blocks, defects);
    #[cfg(any(test, feature = "test-support"))]
    tests::record_products(&made);
    made
}

// The closed blocks of the traced loops, in parallel; their defects appended to `defects`.
fn closed_of(
    traced: &loops::Traced,
    gathered: &chains::Gathered,
    world: &WorldFrame,
    defects: &mut Vec<Defect>,
) -> Vec<RoadBlock> {
    let closed: Vec<(Vec<RoadBlock>, Vec<Defect>)> = crate::thread_pools::install(|| {
        traced
            .loops
            .par_iter()
            .filter(|l| l.class == loops::LoopClass::ClosedBlock)
            .map(|l| {
                let islands: Vec<&loops::Loop> = (l.islands.iter())
                    .map(|&island| &traced.loops[island as usize])
                    .collect();
                closed::closed_block(l, &islands, l.island_lost, gathered, world)
            })
            .collect()
    });
    let mut blocks = Vec::new();
    for (made, faults) in closed {
        blocks.extend(made);
        defects.extend(faults);
    }
    blocks
}

/// Test only: [`blocks_from_roads`] with the blocks of large land of every world cell besides,
/// as the store made them before round U4 (`docs/parcels.md` section 3.5): the reference that
/// large land's rule, which rule 7's fall-back of zoned blocks reads per cell, is held to by its
/// tests. Nothing in the game makes these blocks.
#[cfg(any(test, feature = "test-support"))]
pub fn blocks_with_large_land(
    graph: &RegionGraph,
    roadbed: &RoadbedSystem,
    world: &WorldFrame,
) -> RoadBlocks {
    let mut defects = Vec::new();
    let gathered = chains::gather(graph, roadbed, &mut defects);
    blocks_of_chains_with_large_land(&gathered, world, defects)
}

// Test only: [`blocks_of_chains`] with the blocks of large land besides
// ([`blocks_with_large_land`]).
#[cfg(any(test, feature = "test-support"))]
fn blocks_of_chains_with_large_land(
    gathered: &chains::Gathered,
    world: &WorldFrame,
    mut defects: Vec<Defect>,
) -> RoadBlocks {
    let traced = loops::trace(gathered, world, &mut defects);
    let mut blocks = closed_of(&traced, gathered, world, &mut defects);
    let (large, large_defects) = large::large_land(&traced, gathered, world);
    blocks.extend(large);
    defects.extend(large_defects);
    let made = in_order(blocks, defects);
    tests::record_products(&made);
    made
}

// The blocks and defects in the one order they are given out in (see `RoadBlocks`).
fn in_order(mut blocks: Vec<RoadBlock>, mut defects: Vec<Defect>) -> RoadBlocks {
    let place = |block: &RoadBlock| {
        let first = block.input.outline.first().copied().unwrap_or([0, 0]);
        (
            [block.origin[0] + first[0], block.origin[1] + first[1]],
            block.land,
        )
    };
    // two blocks at one place have one origin, so their outlines compare as they lie
    blocks.sort_by(|a, b| {
        place(a)
            .cmp(&place(b))
            .then_with(|| a.input.outline.cmp(&b.input.outline))
    });
    defects
        .sort_by(|a, b| (a.at, a.cause.rank(), &a.owners).cmp(&(b.at, b.cause.rank(), &b.owners)));
    RoadBlocks { blocks, defects }
}
