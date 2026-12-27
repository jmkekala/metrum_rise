// SPDX-License-Identifier: GPL-3.0-or-later

//! A city's lamps counted without a renderer (`PARCEL-101`; `metrum-game query SAVE lamps`, the
//! town tests): the heads of the lots' lamps as the book reads them from the published lot rows,
//! and the fullest lamp cell with the streets' lamps beside them, [`CAPACITY`] heads its limit.

use super::{CAPACITY, CELL_M, LampBook, SIDE};
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::render::stream::layers::parked::fences::fence_catalogue;

/// The city's lamps, counted.
pub(crate) struct LampCensus {
    /// The lots' heads, as bits, with their kinds, sorted.
    pub(crate) lots: Vec<([u32; 3], u8)>,
    /// The streets' lamps.
    pub(crate) streets: usize,
    /// The heads of the fullest cell and its low corner on the world.
    pub(crate) fullest: (u8, [f32; 2]),
    /// The heads that found no slot in a cell, over the windows read.
    pub(crate) refused: usize,
}

/// The lamps of `core` in a book of their own: the waiting yards published, the settled lot rows' heads beside the streets'.
/// O(rows + lamps), and one grid pack a window of the lit area.
pub(crate) fn census(core: &mut SimCore) -> Result<LampCensus, String> {
    if core.allocator.building_sites.len() != core.allocator.buildings.len() {
        return Err("the building sites wait to be rebuilt".into());
    }
    // a loaded city's lot props wait for the yards' next publication (`YardEvent::Props`)
    crate::nodes::simulation_node::vegetation_api::publish_yards(core);
    loop {
        core.build_lot_edges();
        core.build_lot_fences();
        if !core.lot_edges.has_dirty() && !core.lot_fences.has_dirty() {
            break;
        }
    }
    let mesh = (core.transit_network)
        .try_generate_mesh_data(&core.region_graph, &core.heightmap)
        .ok_or("no current roadbed")?;
    let streets: Vec<[f32; 5]> = (mesh.street_lights.iter())
        .map(|l| [l.position.x, l.position.y, l.position.z, l.yaw, f32::from(l.kind as u8)])
        .collect();
    let mut book = LampBook::default();
    book.set_world_lights(&streets);
    let kinds: Vec<_> = (fence_catalogue(&core.allocator.registry).iter())
        .filter_map(|piece| Some((piece.code, piece.lamp?)))
        .collect();
    book.set_lot_lamps(&kinds, [1.0; 4], &mut []);
    for (&key, chunk) in core.lot_fences.publication().chunks.iter() {
        let mut rows = vec![0.0; chunk.len()];
        chunk.copy_rows(&mut rows);
        book.set_lot_rows(key, &rows, &mut []);
    }
    let lots = book.lot_heads();
    let plan = (lots.iter().map(|(h, _)| [f32::from_bits(h[0]), f32::from_bits(h[2])]))
        .chain(streets.iter().map(|l| [l[0], l[2]]));
    // the windows, side by side over the lit area
    let window = SIDE as f32 * CELL_M;
    let windows: std::collections::BTreeSet<[i32; 2]> =
        plan.map(|p| p.map(|v| (v / window).floor() as i32)).collect();
    let mut cells = vec![0u8; SIDE * SIDE * CAPACITY * 16];
    let (mut fullest, mut refused) = ((0, [0.0; 2]), 0);
    for at in windows {
        let side = SIDE as i32;
        book.recentre_grid(at.map(|w| w * side + side / 2), &mut cells);
        let (most, left) = book.fullest_cell();
        refused += left;
        if most > fullest.0 {
            fullest = (most, book.fullest_at());
        }
    }
    Ok(LampCensus { lots, streets: streets.len(), fullest, refused })
}
