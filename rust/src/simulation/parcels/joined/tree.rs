// SPDX-License-Identifier: GPL-3.0-or-later

//! Joined plots of the box split (`docs/parcels.md` section 10.1): the pieces of the split
//! tree a building may take, and the pick among them.
//!
//! The tree is the one [`box_split_tree`](crate::simulation::parcels::box_split_tree) made
//! for the block as it stands, built parcels included. In such a tree a taken node (a built
//! parcel that is a piece of the tree) is a leaf that is not free, every piece over it is not
//! free either, and no piece lies under it: the split stopped there. So "free, with no taken
//! node under it or over it" is the node's own free mark.

use super::{Candidate, PlotRequest, pick_plot};
use crate::simulation::parcels::box_split::{BoxSplit, TreeNode};
use crate::simulation::parcels::check::frontage_flags;
use crate::simulation::parcels::geom::{inside_land, is_simple, polygons_overlap, twice_area};
use crate::simulation::parcels::rect::{RectRule, RectScratch};
use crate::simulation::parcels::types::Block;

/// Buffers of the tests of a tree node, kept by the caller so that a run of them allocates
/// once.
#[derive(Clone, Debug, Default)]
pub struct TreeScratch {
    front: Vec<bool>,
    rect: RectScratch,
}

/// Whether a node is a piece a building may take at all: free (no built parcel and no hole in
/// it), and either above leaf height or a leaf that became a parcel. A leaf the output's exact
/// tests dropped is no piece to build on; a piece over it still is.
pub fn is_free_piece(node: &TreeNode) -> bool {
    node.free && (node.height > 0 || node.parcel.is_some())
}

/// Whether a rectangle of `width` by `depth` millimetres fits in a tree node at its street
/// frontage by `rule` (`docs/parcels.md` section 6; a building's pick asks the test of its
/// placement, round NP2). The frontage is found by geometry against the block's street edges,
/// as the checker finds a parcel's: the node's own edge tags are not read, so the answer is the
/// one a built parcel of this polygon would get.
///
/// `O(n s + f n log n)` for `n` vertices, `s` street edges of the block near the node and `f`
/// frontage edges. No allocation once `scratch` has grown.
pub fn rect_fits_node(
    block: &Block,
    node: &TreeNode,
    (width, depth): (i64, i64),
    rule: RectRule,
    scratch: &mut TreeScratch,
) -> bool {
    frontage_flags(block, &node.polygon, &mut scratch.front);
    rule.fits(&node.polygon, &scratch.front, width, depth, &mut scratch.rect)
}

/// The exact tests of a node above leaf height before it may become a built parcel: a simple
/// polygon of positive area, inside the land, sharing area with no built parcel of the block.
///
/// A leaf that became a parcel passed these at the output. A piece higher up was tested when
/// it was cut (frontage, area, the building rectangle by its edge tags) but never as a whole
/// against the land: its cut points were rounded to the lattice, each against one edge. A
/// joined plot is saved, so it gets the output's tests first (section 12: integers decide).
///
/// `O(n^2 + n N + n b)` for `n` vertices, an outline of `N` and `b` built vertices near it.
pub fn node_is_sound(block: &Block, node: &TreeNode) -> bool {
    let p = &node.polygon;
    p.len() >= 3
        && is_simple(p)
        && twice_area(p) > 0
        && inside_land(block.outline(), p)
        && !block
            .built()
            .iter()
            .any(|b| polygons_overlap(p, &b.polygon))
}

// Whether a building asking for `width` by `depth` may take this node.
fn may_take(block: &Block, node: &TreeNode, width: i64, depth: i64, s: &mut TreeScratch) -> bool {
    is_free_piece(node)
        && rect_fits_node(block, node, (width, depth), RectRule::Street, s)
        && (node.height == 0 || node_is_sound(block, node))
}

/// Every piece of the tree a building asking for a rectangle of `width` by `depth` may take,
/// as node numbers in tree order: the free leaves that are parcels and the joined plots, in
/// which the rectangle fits. `out` is cleared first.
///
/// `split` must be the tree of `block` as it stands ([`box_split_tree`] with the block's
/// built parcels): then a listed node has no taken node under it or over it.
///
/// The cost of finding the pieces of a block: `O(t (n s + f n log n))` for the rectangle in
/// each of `t` tree nodes of `n` vertices, plus [`node_is_sound`] for each node above leaf
/// height in which it fits. A tree has about twice as many nodes as the block has parcels.
///
/// [`box_split_tree`]: crate::simulation::parcels::box_split_tree
pub fn free_pieces(
    block: &Block,
    split: &BoxSplit,
    width: i64,
    depth: i64,
    scratch: &mut TreeScratch,
    out: &mut Vec<u32>,
) {
    out.clear();
    for (i, node) in split.tree.iter().enumerate() {
        if may_take(block, node, width, depth, scratch) {
            out.push(i as u32);
        }
    }
}

/// The joined plots for a rectangle of `width` by `depth`: the nodes of [`free_pieces`] above
/// leaf height (`docs/parcels.md` section 10.1). `out` is cleared first. The cost is that of
/// [`free_pieces`] without the leaves.
pub fn joined_nodes(
    block: &Block,
    split: &BoxSplit,
    width: i64,
    depth: i64,
    scratch: &mut TreeScratch,
    out: &mut Vec<u32>,
) {
    out.clear();
    for (i, node) in split.tree.iter().enumerate() {
        if node.height > 0 && may_take(block, node, width, depth, scratch) {
            out.push(i as u32);
        }
    }
}

/// The piece of the tree a request takes, as a node number, or `None` when no piece will do:
/// [`pick_plot`] over [`free_pieces`], each node with its area and its own key. The picked
/// node is a parcel (height 0) or a joined plot; either way the caller builds its polygon and
/// cuts the block again, and the next split stops at that piece.
///
/// A pure function of the block, its tree and the request. The answer is the pick among
/// [`free_pieces`], found at less cost: the rule first picks among the free pieces in which
/// the rectangle fits, and only the picked node is put through [`node_is_sound`]; a node
/// that fails it is struck from the list and the rule picks again. Striking a piece changes
/// no order among the others, so the result is the same. `O(t (n s + f n log n))` for the
/// rectangle in `t` nodes, plus one [`node_is_sound`] per pick tried. `pieces` is a buffer
/// kept by the caller.
pub fn pick_node(
    block: &Block,
    split: &BoxSplit,
    request: &PlotRequest,
    scratch: &mut TreeScratch,
    pieces: &mut Vec<u32>,
) -> Option<u32> {
    let (width, depth) = (request.rect_width, request.rect_depth);
    pieces.clear();
    for (i, node) in split.tree.iter().enumerate() {
        if is_free_piece(node) && rect_fits_node(block, node, (width, depth), request.rule, scratch)
        {
            pieces.push(i as u32);
        }
    }
    loop {
        let candidates = pieces.iter().map(|&i| {
            let node = &split.tree[i as usize];
            Candidate {
                twice_area: twice_area(&node.polygon),
                key: node.key,
            }
        });
        let at = pick_plot(request, candidates)?;
        let node = &split.tree[pieces[at] as usize];
        if node.height == 0 || node_is_sound(block, node) {
            return Some(pieces[at]);
        }
        pieces.remove(at);
    }
}
