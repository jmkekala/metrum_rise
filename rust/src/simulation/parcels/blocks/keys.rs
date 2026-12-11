// SPDX-License-Identifier: GPL-3.0-or-later

//! The stable keys of street sides and blocks (`docs/parcels.md` section 3.9).
//!
//! No key holds a coordinate or an edge id: a side's end is named by the node it lies at, the
//! role it has there and, where the outline passes the node more than once, which pass it is;
//! or by the cell line that cuts it.

use super::super::hash::mix;
use super::chains::Pass;

/// `anchor(tag, a, b) = mix(mix(tag ^ mix(a)) ^ b)`: the form of every key made here.
pub(super) fn anchor(tag: u64, a: u64, b: u64) -> u64 {
    mix(mix(tag ^ mix(a)) ^ b)
}

/// What a side does at the place a key names, in the direction of the counter-clockwise
/// outline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Role {
    /// A side starts here.
    Start = 0,
    /// A side ends here.
    End = 1,
    /// A cap starts here.
    CapStart = 2,
    /// A cap ends here.
    CapEnd = 3,
    /// A closed side: both its keys, at the smallest node id on the outline.
    Closed = 4,
}

/// The key of a side end at node `node` (its canonical id): `anchor(0x4E0D, node,
/// role * 2^32 + visit)`.
pub(super) fn node_key(node: u32, role: Role, visit: u32) -> u64 {
    anchor(
        0x4E0D,
        u64::from(node),
        ((role as u64) << 32) | u64::from(visit),
    )
}

/// The key of a side end on a cell line: `anchor(0x11E0 + axis, line * 2^32 + cell,
/// role * 2^32 + rank)`.
///
/// `axis` is 0 for a line of constant x and 1 for a line of constant z; `line` is the line's
/// number from the world's origin and `cell` the cell's number along the line (both as 32 bits,
/// two's complement); `rank` counts this end among the block's ends of that role on that cell
/// edge, by position along the line.
pub(super) fn line_key(axis: u8, line: i32, cell: i32, role: Role, rank: u32) -> u64 {
    anchor(
        0x11E0 + u64::from(axis),
        (u64::from(line as u32) << 32) | u64::from(cell as u32),
        ((role as u64) << 32) | u64::from(rank),
    )
}

/// `f = mix(f ^ key)` from 0 over `keys` in ascending order. Sorts `keys`.
pub(super) fn fold(keys: &mut [u64]) -> u64 {
    keys.sort_unstable();
    keys.iter().fold(0, |f, &key| mix(f ^ key))
}

/// The key of a closed block: `mix(0xB10C ^ fold)` over the keys of its sides' ends.
pub(in crate::simulation::parcels) fn closed_block_key(side_end_keys: &mut [u64]) -> u64 {
    mix(0xB10C ^ fold(side_end_keys))
}

/// The key of a block of large land in world cell `cell`:
/// `mix(anchor(0xCE11, cell x * 2^32 + cell z, fold) ^ tie)`.
pub(super) fn large_block_key(cell: (i32, i32), fold: u64, tie: u64) -> u64 {
    let cell = (u64::from(cell.0 as u32) << 32) | u64::from(cell.1 as u32);
    mix(anchor(0xCE11, cell, fold) ^ tie)
}

/// The key of a side end that a hole cut made: `anchor(0x0C07, the key of the land before the
/// cut, role * 2^32 + rank)`. `rank` counts this end among the ends of that role the cut made,
/// in all its pieces, by position along the cut's line.
pub(super) fn hole_cut_key(land: u64, role: Role, rank: u32) -> u64 {
    anchor(0x0C07, land, ((role as u64) << 32) | u64::from(rank))
}

/// The key of piece `piece` of a hole cut of the land with key `land`, in the cut's order of
/// pieces: `mix(K ^ mix(0xD0 + k))`, as the split numbers the pieces of its own hole cuts.
pub(super) fn hole_piece_key(land: u64, piece: u32) -> u64 {
    mix(land ^ mix(0xD0 + u64::from(piece)))
}

/// The key of root `root` of the closed block with key `block` under the reach rule (section
/// 3.10): `mix(K ^ mix(0x7E1 + k))`, the roots ordered by their smallest side key, then their
/// smallest vertex.
pub(super) fn root_key(block: u64, root: u32) -> u64 {
    mix(block ^ mix(0x7E1 + u64::from(root)))
}

/// The number of `pass` among `passes` at its node: `passes` are the outline's passes, sorted
/// and without repeats. A pass that is not listed (its node's piece is the neighbour's) counts
/// as the first.
pub(super) fn visit(passes: &[Pass], pass: Pass) -> u32 {
    let first = passes.partition_point(|p| p.node < pass.node);
    let at = passes.partition_point(|p| *p < pass);
    at.saturating_sub(first) as u32
}
