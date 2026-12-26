// SPDX-License-Identifier: GPL-3.0-or-later

//! Planting on zoned land (`PARCEL-11` round T3, `docs/parcels.md` sections 18.4 and 20.8).
//!
//! **The one rule, with no state.** Where the zoned-land raster holds a land use (the texel's
//! centre lies in a zoned parcel, free or built: round F2's derived raster), the generator reads
//! "not in a stand" (`generated_candidate`): a parcel's yard outside its building's site shows
//! the open planting, each plant still a hash of its grid cell and the saved seed. Land in no
//! zoned parcel keeps its stands bit for bit, but for the lot of a building the player placed, which
//! reads the same way from its site (`VEG-44`, `on_placed_lot`). Nothing here is saved: the raster is derived from
//! the parcels, which are.
//!
//! **Its reads.** [`painted_at`] reads the texel that holds a candidate's exact position, once a
//! candidate and only inside a stand. The core reads its live raster; a patch snapshot copies
//! the paint chunks its window meets ([`paint_window`]).
//!
//! **Its invalidation.** A paint commit, its undo and its redo bump the vegetation revision of
//! the patches whose candidates changed ([`bump_painted_patches`]); a crown coverage reads its
//! nine patches' revisions, so it follows them. A load starts the vegetation over (the
//! renderer's reset), so it bumps nothing.
//! A placed lot bumps nothing either: its site change's bounds hold the whole lot, so every patch
//! it meets takes a new terrain payload generation, which the vegetation follows (`VEG-44`).
//!
//! **The book's rule of access.** A road commit's job holds the paint until the next tick frame
//! adopts it. Edits and the synchronous queries adopt first; a snapshot and the yards adopt when
//! their thread may wait for the job, and on a pool worker, which may not, the snapshot is
//! refused (asked again) and the yards wait for the next publication ([`paint_readable`]).

use super::*;
use crate::simulation::parcels::paint::{PaintRaster, TEXEL_MM, Texel, TexelChange};

// A texel's side in metres.
const TEXEL_M: f32 = (TEXEL_MM / 1000) as f32;

// The exact millimetre at or below a world coordinate in metres. An `f32` times 1000 is exact
// in `f64` (24 and 7 significant bits), so the floor is that of the point itself and a texel
// found from it is the one whose half-open square holds the point.
fn millimetre(v: f32) -> i64 {
    (f64::from(v) * 1000.0).floor() as i64
}

// The texel, counted from the world's corner and not clamped to the world, that holds the
// world point `(x, z)` metres.
pub(super) fn texel_of(raster: &PaintRaster, x: f32, z: f32) -> Texel {
    let origin = raster.world().origin;
    [
        (millimetre(x) - origin[0]).div_euclid(TEXEL_MM) as i32,
        (millimetre(z) - origin[1]).div_euclid(TEXEL_MM) as i32,
    ]
}

/// Whether the generator can read the paint now: the parcel book adopted when a road commit's
/// job holds it and the caller may wait for that job (a thread outside the extension's pools:
/// Godot's main thread, the simulation thread outside its pools, a test). On a pool worker, which
/// must never wait for a job (`pure_job`), a held book is not readable: a patch snapshot is then
/// refused and Godot asks again, and the yards wait for the next publication. `O(1)` without a
/// job; the adoption's cost with one (the frame would pay it at its next tick).
pub(super) fn paint_readable(core: &mut SimCore) -> bool {
    if core.parcels.in_job() && !crate::thread_pools::on_pool_worker() {
        core.adopt_parcel_book();
    }
    !core.parcels.in_job()
}

/// Whether the texel that holds the world point `(x, z)` metres holds a land use; false outside
/// the world. `O(log C)` for `C` held chunks; allocates nothing.
pub(super) fn painted_at(raster: &PaintRaster, x: f32, z: f32) -> bool {
    raster.get(texel_of(raster, x, z)).is_some()
}

/// The paint chunks a snapshot window from `low` to `high` (world metres) meets: inside the
/// window the copy reads as `raster`. `O(columns log C)` and 32 KiB a chunk held; nothing
/// allocated where nothing is painted.
pub(super) fn paint_window(raster: &PaintRaster, low: Vector2, high: Vector2) -> PaintRaster {
    raster.window(
        texel_of(raster, low.x, low.y),
        texel_of(raster, high.x, high.y),
    )
}

/// Bumps the vegetation revision of every patch a changed texel's square touches, for the texels
/// that went from no land use to one or back: the generator's answers changed there and nowhere
/// else (one land use over another moves no plant). Called at every line step, its undo and its
/// redo with the texels the book netted (`take_zoned_changes`), after the raster holds them.
/// `O(c log c)` for the `c` changes; nothing when no texel's land use came or went.
pub(crate) fn bump_painted_patches(core: &mut SimCore, changes: &[TexelChange]) {
    let layout = PatchLayout::new(core);
    let origin = core.parcels.world().origin;
    let mut keys = Vec::new();
    let flipped = changes
        .iter()
        .filter(|change| change.old.is_none() != change.new.is_none());
    for change in flipped {
        // The square's least corner in metres (whole metres: exact), and the last f32 inside it.
        // A patch key grows with each coordinate, so these corners' keys bound every candidate's.
        let low = [0, 1]
            .map(|a| ((origin[a] + i64::from(change.texel[a]) * TEXEL_MM) as f64 / 1000.0) as f32);
        let high = low.map(|v| (v + TEXEL_M).next_down());
        for z in [low[1], high[1]] {
            for x in [low[0], high[0]] {
                keys.push(layout.key(x, z));
            }
        }
    }
    keys.sort_unstable();
    keys.dedup();
    for key in keys {
        core.vegetation_edits.bump_patch(key);
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod yard_tests;
