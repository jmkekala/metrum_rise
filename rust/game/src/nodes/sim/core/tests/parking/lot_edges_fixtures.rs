// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `lot_edges` that other test modules use too.

use crate::assets::SiteSurfaceEdge;
use crate::simulation::buildings::allocator::edging;
use crate::simulation::buildings::allocator::edging::{EdgeEnd, EdgeStretch};
use godot::prelude::Vector2;

// Whether the piece of `row` lies deep on `pad` (`edging::deep_on_pad` of its outer line).
pub(in crate::nodes::sim::core::tests) fn deep_on_pad(row: &[f32], pad: &[Vector2]) -> bool {
    let half = [row[0] * 0.5, row[8] * 0.5];
    let [from, to] = [-1.0, 1.0].map(|s| [row[3] + half[0] * s, row[11] + half[1] * s]);
    let kind = if row.len() > 12 && row[15] == edging::KIND_FLUSH {
        SiteSurfaceEdge::Flush
    } else if row.len() > 12 {
        SiteSurfaceEdge::Kerb
    } else {
        SiteSurfaceEdge::None
    };
    let inward = if row.len() > 12 { [row[2], row[10]] } else { [0.0, 0.0] };
    let stretch = EdgeStretch { kind, from, to, inward, ends: [EdgeEnd::Free; 2], curve: false };
    edging::deep_on_pad(&stretch, pad)
}
