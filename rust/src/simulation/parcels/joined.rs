// SPDX-License-Identifier: GPL-3.0-or-later

//! Joined plots (`docs/parcels.md` section 10): a building that needs more room than one free
//! parcel has may take several neighbouring free parcels as one plot.
//!
//! - Box split ([`tree`]): a joined plot is a piece higher up the split tree, so no geometry is
//!   made for it. Built as one parcel, it ends its branch of the next split.
//! - Strips ([`sites`]): two or three neighbouring parcels along one street side and leg,
//!   joined into the exact union of their polygons ([`union`]).
//!
//! Both list the pieces a wanted building rectangle fits in, and both hand them to one picking
//! rule, [`pick_plot`]. The rule is the research prototype's and a starting point: the final
//! rule belongs to growth (`PARCEL-08`), which replaces that one function.
//!
//! Everything here is a pure function of the block, its cut and the request, in integers only.
//! Nothing here saves a plot or changes a block: the caller builds the picked polygon as a
//! [`BuiltParcel`](super::types::BuiltParcel) and cuts the block again.

pub mod sites;
#[cfg(test)]
mod tests;
pub mod tree;
pub mod union;

use super::hash::mix;
use super::rect::RectRule;

pub use sites::strip_sites;
pub use sites::{StripPlot, StripSite, StripSites, pick_strip_plot};
pub use tree::{TreeScratch, free_pieces, pick_node};
pub use tree::joined_nodes;
pub use union::{UnionScratch, union_of};

/// What a building asks of a plot.
///
/// The smallest thing that makes a pick stable: the wanted rectangle, the wanted area, a key of
/// the caller's and the rectangle's test. Two requests with the same values get the same plot
/// from the same cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlotRequest {
    /// Width of the wanted building rectangle, along the street, in millimetres.
    pub rect_width: i64,
    /// Depth of the wanted building rectangle, in millimetres.
    pub rect_depth: i64,
    /// The wanted plot area in square millimetres. A piece of less than 0.8 of it is not
    /// taken. An area at or under the rectangle's own asks for nothing more than the rectangle.
    pub area: i64,
    /// The caller's stable key for this request: a building's or an arrival's. It only parts
    /// pieces of equal area, so that equal requests of different callers do not all go for the
    /// same piece.
    pub key: u64,
    /// The test the rectangle must pass in a box-split piece: the one the building's placement
    /// uses (round NP2). The strips' groups keep their own tests (section 10.2).
    pub rule: RectRule,
}

impl PlotRequest {
    /// A request for a rectangle and no area beyond it, tested at the street (`rect_fit`).
    pub const fn for_rect(rect_width: i64, rect_depth: i64, key: u64) -> PlotRequest {
        PlotRequest {
            rect_width,
            rect_depth,
            area: rect_width * rect_depth,
            key,
            rule: RectRule::Street,
        }
    }
}

/// One piece a request may take, as the picking rule reads it. The wanted rectangle fits in
/// every candidate: the lists of [`tree`] and [`sites`] see to that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// Twice the piece's area in square millimetres.
    pub twice_area: i128,
    /// The piece's stable key: a tree node's own key, or the key of a parcel or group of the
    /// strips ([`sites::plot_key`]).
    pub key: u64,
}

/// The picking rule (`docs/parcels.md` section 10.1): among the candidates with at least 0.8
/// of the wanted area, the one of smallest area; pieces of equal area are parted by
/// `mix(candidate key ^ mix(request key))`, smallest first, and then by their order in the
/// list. Returns the candidate's place in the list, or `None` when no candidate is large
/// enough.
///
/// A stable hash, not chance: the pick depends on the candidates' areas and keys and on the
/// request, never on the order in which blocks are cut or on a random stream.
///
/// This one function is the rule. Growth and the allocator (`PARCEL-08`) decide the final
/// rule by replacing it. `O(c)` for `c` candidates, no allocation.
pub fn pick_plot(
    request: &PlotRequest,
    candidates: impl IntoIterator<Item = Candidate>,
) -> Option<usize> {
    let salt = mix(request.key);
    let mut best: Option<(i128, u64, usize)> = None;
    for (index, c) in candidates.into_iter().enumerate() {
        // area >= 0.8 x wanted, in whole numbers: twice_area / 2 >= 4 / 5 x wanted
        if 5 * c.twice_area < 8 * request.area as i128 {
            continue;
        }
        let rank = (c.twice_area, mix(c.key ^ salt), index);
        if best.is_none_or(|b| rank < b) {
            best = Some(rank);
        }
    }
    best.map(|b| b.2)
}
