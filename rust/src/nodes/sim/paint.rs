// SPDX-License-Identifier: GPL-3.0-or-later

//! The paint tool in the running game (`PARCEL-09` part 2, `docs/parcels.md` sections 19.3 and
//! 19.7): one gesture on the live paint raster under the core lock, its commit to the raster,
//! the shared undo stack and the parcel book, and the undo and redo of a committed gesture.
//!
//! **The flow.** The bridge holds a [`PaintGesture`] (Godot's main thread, as the road tool's
//! session) and calls it with the locked core: [`PaintGesture::begin`] at the press,
//! [`PaintGesture::move_to`] at each pointer move, [`PaintGesture::commit`] at the release or
//! [`PaintGesture::cancel`]. Each call adopts a road commit's pending book first (the rule of
//! access, section 19.2), reads the raster, the roadbed's land ([`RoadbedLand`]) and, at the
//! press, the blocks of the press's world cell (`PaintBlocks` on the block store), and leaves the
//! preview in the gesture: the texels the commit will write, each with its value before and after.
//!
//! **The commit** writes exactly the preview, pushes it on the game's one undo stack as a
//! [`PaintStep`] (Ctrl+Z takes back the last edit of any kind, section 19.12) and tells the book
//! ([`ParcelBook::note_paint`](crate::simulation::parcels::book::ParcelBook::note_paint)) the
//! texels it changed. The session's own undo history ([`PaintSession::undo`]) is not used in the
//! game: the commit is applied here, so the session keeps no step. The raster must not change
//! between a gesture's press and its commit; nothing but a paint commit, undo or redo writes it,
//! and an undo or redo can come while the pointer is down, so the commit checks every texel's
//! value before against the raster and refuses the gesture when one differs (`O(changes log
//! chunks)`, the commit's own bound).
//!
//! **Undo and redo** apply a step backwards or forwards, byte for byte, and tell the book the
//! texels they changed, with the values the other way round for an undo.
//!
//! **Why a parcel stays empty** (round X1): with the pointer resting on a zoned free parcel,
//! [`SimCore::empty_parcel_at`] gives the refusal `query lots` gives it (its first candidate's, in
//! selection order) and [`refusal_line`] the player's words for it.

use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::BuildingSiteEnvironment;
use crate::simulation::parcels::blocks::RoadBlock;
use crate::simulation::parcels::paint::{
    Paint, PaintSession, PaintTool, RoadbedLand, TexelChange, holds,
};
use crate::simulation::parcels::types::Point;

#[cfg(test)]
mod tests;

/// One paint gesture between Godot events: the parcel paint's session and the press's block
/// keys. Not simulation state: a gesture in progress, held by the bridge; a load or an undo
/// while it runs makes its commit refuse rather than write a stale preview.
#[derive(Default)]
pub(crate) struct PaintGesture {
    session: PaintSession,
    // the keys of the blocks near the press, reused between gestures
    keys: Vec<u64>,
}

/// A committed gesture on the shared undo stack: every texel it wrote, with the value before and
/// after, in the order written. `O(changes)` memory.
pub(crate) struct PaintStep(Box<[TexelChange]>);

impl PaintStep {
    /// The texels the gesture wrote.
    pub(crate) fn changes(&self) -> &[TexelChange] {
        &self.0
    }
}

impl PaintGesture {
    /// Begins a gesture of `tool` painting `value` at the world point `at` (millimetres, `[x,
    /// z]`); a gesture in progress is cancelled. The blocks near the press are those whose
    /// bounding boxes touch the press's world cell, which holds every block that holds the press
    /// (fill and stroke read only that block). Returns the preview. Adopts first. The bounds of
    /// `docs/parcels.md` section 2 plus `O(k log B)` for the `k` blocks of the cell.
    pub(crate) fn begin(
        &mut self,
        core: &mut SimCore,
        tool: PaintTool,
        value: Paint,
        at: Point,
    ) -> &[TexelChange] {
        core.adopt_pending_cell_lots();
        let core = &*core;
        let book = &core.parcels;
        let store = book.store();
        store.blocks_in_chunk(book.world().cell_of(at), &mut self.keys);
        let blocks: Vec<&RoadBlock> = self.keys.iter().filter_map(|&k| store.block(k)).collect();
        let mut roads = RoadbedLand::new(&core.transit_network.roadbed);
        self.session
            .begin(book.raster(), &mut roads, &blocks, tool, value, at);
        self.session.preview()
    }

    /// Moves the gesture's cursor to `at`: the brush stamps the way there, the stroke's stretch
    /// ends there, a fill stays as clicked. Returns the preview, empty without a gesture. Adopts
    /// first. The brush's bound per stamp and the stroke's per move (section 2).
    pub(crate) fn move_to(&mut self, core: &mut SimCore, at: Point) -> &[TexelChange] {
        if self.session.is_active() {
            core.adopt_pending_cell_lots();
            let core = &*core;
            let mut roads = RoadbedLand::new(&core.transit_network.roadbed);
            self.session.move_to(core.parcels.raster(), &mut roads, at);
        }
        self.session.preview()
    }

    /// The changes the gesture in progress would commit; empty without one.
    pub(crate) fn preview(&self) -> &[TexelChange] {
        self.session.preview()
    }

    /// Whether a gesture is in progress.
    pub(crate) fn is_active(&self) -> bool {
        self.session.is_active()
    }

    /// Ends the gesture in progress without an edit.
    pub(crate) fn cancel(&mut self) {
        self.session.cancel();
    }

    /// Writes the preview to the raster, pushes it on the shared undo stack and tells the book,
    /// then ends the gesture. Returns the texels written (0 for a gesture that changes nothing,
    /// which makes no undo step), or `None` when the raster no longer holds the values the
    /// preview was made on (an undo, a redo or a load came while the pointer was down): nothing
    /// is written then. Adopts first. `O(changes log chunks)`.
    pub(crate) fn commit(&mut self, core: &mut SimCore) -> Option<usize> {
        if !self.session.is_active() {
            return Some(0);
        }
        core.adopt_pending_cell_lots();
        let raster = core.parcels.raster();
        if (self.session.preview().iter()).any(|change| raster.get(change.texel) != change.old) {
            self.session.cancel();
            return None;
        }
        let raster = core.parcels.raster_mut();
        let step: Box<[TexelChange]> = (self.session.preview().iter())
            .map(|&change| {
                raster.set(change.texel, change.new);
                change
            })
            .collect();
        self.session.cancel();
        if step.is_empty() {
            return Some(0);
        }
        core.tell_book_of_paint(&step);
        let written = step.len();
        core.push_paint_undo(PaintStep(step));
        Some(written)
    }
}

/// The zoned free parcel under a point and why it stays empty (round X1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EmptyParcel {
    /// The free parcel's key, as `query lots` names it.
    pub(crate) key: u64,
    /// Its lot verdict as `query lots` gives it: `None` when some building of its land use can
    /// take it, else its first candidate's refusal (`noplot`, or the placement's refusal by name).
    pub(crate) refusal: Option<String>,
}

/// The player's words for a free parcel's refusal (`EmptyParcel::refusal`, the names of
/// `ParcelSlotRejection` and of the site support's refusals): the one place they are decided.
pub(crate) fn refusal_line(refusal: &str) -> String {
    let line = match refusal {
        "noplot" | "NoFit" => "Too small for any building of this land use",
        "NoStreet" => "No street frontage for a building of this land use",
        "NoSidewalk" => "No sidewalk on this side of the street",
        "DrivewayOffStreet" => "A driveway here would miss the street",
        "Overlaps" => "Another building or a field stands in the way",
        "NotLegal" | "AssetUnavailable" => "No building of this land use is available",
        "Site(SiteSupportTieInInvalid)"
        | "Site(SetbackRampTooSteep)"
        | "Site(NeighborSiteHeightConflict)" => "Too steep for any building of this land use",
        "Site(WallsOnRoad)" => "A building here would stand on the road",
        "Site(DrivewayAtJunction)" => "A driveway here would reach into a junction",
        other => return format!("No building of this land use can stand here ({other})"),
    };
    line.to_owned()
}

impl SimCore {
    /// The zoned free parcel under the world point `at` (millimetres) and its lot verdict as
    /// `query lots` computes it ([`BuildingAllocator::free_parcel_refusal`]); `None` where no
    /// zoned free parcel lies (a road, a built parcel, land in no parcel, a parcel on keep empty
    /// or park). Adopts first. `O(k (log B + n))` to find it among the `k` painted blocks of the
    /// point's world cell, then one placement per candidate asset of its land use: once per rest
    /// of the pointer, never per frame.
    ///
    /// [`BuildingAllocator::free_parcel_refusal`]:
    /// crate::simulation::buildings::allocator::BuildingAllocator::free_parcel_refusal
    pub(crate) fn empty_parcel_at(&mut self, at: Point) -> Option<EmptyParcel> {
        self.adopt_pending_cell_lots();
        let book = &self.parcels;
        let mut keys = Vec::new();
        book.painted_blocks_in_chunk(book.world().cell_of(at), &mut keys);
        let (key, land_use) = keys.iter().find_map(|&block_key| {
            let block = book.store().block(block_key)?;
            let local = [at[0] - block.origin[0], at[1] - block.origin[1]];
            if !holds(&block.input.outline, local) {
                return None;
            }
            let entry = book.free_block(block_key)?;
            let at = (entry.free_parcels().iter()).position(|p| holds(&p.polygon, local))?;
            Some((entry.keys[at], entry.cut.zoned[at]))
        })?;
        let land_use = land_use?;
        let env = BuildingSiteEnvironment {
            road_surface: &self.transit_network.roadbed,
            terrain: &self.heightmap,
            parcels: Some(&self.parcels),
        };
        let refusal = self.allocator.free_parcel_refusal(
            key,
            land_use,
            &self.zoning,
            &self.region_graph,
            self.demand.runtime_catalog(),
            env,
        );
        Some(EmptyParcel { key, refusal })
    }

    /// Takes back (`forward` false) or applies again (`forward` true) a committed gesture: the
    /// values before in reverse order, or the values after in order, so the raster comes back
    /// byte for byte; then tells the book the texels it changed. The raster must hold the step's
    /// other side, which the stack's order guarantees: nothing but paint commits, their undo and
    /// redo write it, and each of them goes through the stack. Adopts first.
    /// `O(changes log chunks)`; an undo allocates the reversed list for the book.
    pub(crate) fn apply_paint_step(&mut self, step: &PaintStep, forward: bool) {
        self.adopt_pending_cell_lots();
        let raster = self.parcels.raster_mut();
        if forward {
            for change in step.changes() {
                debug_assert_eq!(raster.get(change.texel), change.old);
                raster.set(change.texel, change.new);
            }
            self.tell_book_of_paint(step.changes());
        } else {
            for change in step.changes().iter().rev() {
                debug_assert_eq!(raster.get(change.texel), change.new);
                raster.set(change.texel, change.old);
            }
            // in the order written, as a commit's
            let reverse: Vec<TexelChange> = (step.changes().iter().rev())
                .map(|change| TexelChange {
                    texel: change.texel,
                    old: change.new,
                    new: change.old,
                })
                .collect();
            self.tell_book_of_paint(&reverse);
        }
    }

    // The one place the game tells the book of written paint: a commit, an undo, a redo; and
    // the vegetation, whose generator reads the paint (`docs/parcels.md` section 18.4). Test
    // builds keep the lists told, so the tests can hold them against the raster.
    fn tell_book_of_paint(&mut self, changes: &[TexelChange]) {
        self.parcels.note_paint(changes);
        crate::nodes::simulation_node::vegetation_api::bump_painted_patches(self, changes);
        #[cfg(test)]
        (tests::TOLD
            .lock()
            .unwrap()
            .entry(tests::key(self))
            .or_default())
        .push(changes.to_vec());
    }
}
