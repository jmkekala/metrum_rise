// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `road_over_tunnels` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::tests::road_tunnels_fixtures::cone_hill;
use crate::simulation::network::roadbed::{PieceId, PieceMesh};
use std::collections::BTreeMap;

// Every published piece's vertex bits and triangles.
pub(super) type PieceBits = BTreeMap<PieceId, (Vec<[u64; 3]>, Vec<[u32; 3]>)>;

pub(super) fn pieces(core: &SimCore) -> PieceBits {
    let roadbed = &core.transit_network.roadbed;
    roadbed
        .pieces_in_bounds([f64::MIN, f64::MIN, f64::MAX, f64::MAX])
        .map(|(id, _)| {
            let mesh: &PieceMesh = roadbed.piece_mesh(id).expect("listed pieces are published");
            let positions = (mesh.positions().iter())
                .map(|p| [p.x, p.y, p.z].map(f64::to_bits))
                .collect();
            (id, (positions, mesh.triangles().to_vec()))
        })
        .collect()
}

// Lowers the source terrain to `height_m` along the strip `x0 <= x <= x1` of the 256 m world,
// where the hill stands higher: a cut dug across the hill.
pub(super) fn dig(core: &mut SimCore, x0: f32, x1: f32, height_m: f32) {
    for z in 0..257 {
        for x in 0..257 {
            let wx = x as f32 - 128.0;
            if wx >= x0 && wx <= x1 {
                let natural = cone_hill(100.0, 0.25, wx, z as f32 - 128.0);
                core.heightmap.set_height(
                    x,
                    z,
                    natural.min(height_m),
                );
            }
        }
    }
}

// The hill restored along the strip `dig` lowered.
pub(super) fn refill(core: &mut SimCore, x0: f32, x1: f32) {
    dig(core, x0, x1, f32::INFINITY);
}
