// SPDX-License-Identifier: GPL-3.0-or-later

//! The paint tool in the running game (`PARCEL-09` part 2, `docs/parcels.md` sections 19.3, 19.7
//! and 20): the line steps of zoning by frontage, their place on the shared undo stack, and the
//! paint gesture's bridge calls, refused until round F3 builds the drag.
//!
//! **Round F2.** The parcel book cuts its free parcels by frontage lines (section 20.2). A line
//! step ([`SimCore::zone_lines`]: a stretch of one street side, [`SimCore::zone_stretch`], or
//! every side of a block, [`SimCore::zone_block_at`]) writes the lines in the book, pushes its
//! undo record on the game's one undo stack as a [`PaintStep`] (Ctrl+Z takes back the last edit
//! of any kind, section 19.12) and bumps the vegetation patches whose zoned land came or went.
//! The paint's three gestures ([`PaintGesture`]) are refused with one reason,
//! [`GESTURE_REFUSED`]: the bridge's calls keep their shapes and answer with an inactive, empty
//! preview, so the scripts run without errors until round F3 rewrites the session.
//!
//! **Undo and redo** apply a step backwards or forwards ([`ParcelBook::apply_lines`]): its new
//! lines out and its dropped lines back under their ids, or the reverse.
//!
//! **Why a parcel stays empty** (round X1): with the pointer resting on a zoned free parcel,
//! [`SimCore::empty_parcel_at`] gives the refusal `query lots` gives it (its first candidate's, in
//! selection order) and [`refusal_line`] the player's words for it.
//!
//! [`ParcelBook::apply_lines`]: crate::simulation::parcels::book::ParcelBook::apply_lines

use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::BuildingSiteEnvironment;
use crate::simulation::parcels::blocks::RoadBlock;
use crate::simulation::parcels::book::{LineStep, block_lines, stretch_line};
use crate::simulation::parcels::frontage::{LineError, LineValue, MatchCounters};
use crate::simulation::parcels::paint::{Paint, PaintTool, TexelChange, holds};
use crate::simulation::parcels::types::Point;

#[cfg(test)]
mod tests;

/// Why a paint gesture is refused (round F2): zoning is by frontage lines, and the drag that
/// writes them comes with round F3.
pub(crate) const GESTURE_REFUSED: &str =
    "zoning is by street frontage now: the drag along a street comes in the next round";

/// A paint gesture between Godot events. Round F2 refuses every gesture ([`GESTURE_REFUSED`]):
/// nothing begins, the preview is empty and a commit writes nothing. Not simulation state.
#[derive(Default)]
pub(crate) struct PaintGesture {
    // the reason the last press was refused
    refused: Option<&'static str>,
}

/// A line step on the shared undo stack (`docs/parcels.md` section 20.2): the lines it drew and
/// the lines it dropped. `O(points)` memory.
pub(crate) struct PaintStep(LineStep);

impl PaintStep {
    /// The book's undo record of the step.
    pub(crate) fn lines(&self) -> &LineStep {
        &self.0
    }
}

impl PaintGesture {
    /// A press of `tool` painting `value` at `at`: refused ([`GESTURE_REFUSED`], logged on the
    /// buildings channel); a gesture in progress is cancelled. Returns the empty preview. `O(1)`.
    pub(crate) fn begin(
        &mut self,
        _core: &mut SimCore,
        tool: PaintTool,
        value: Paint,
        _at: Point,
    ) -> &[TexelChange] {
        self.refused = Some(GESTURE_REFUSED);
        crate::debug_log!(
            "buildings",
            "paint_gesture refused tool={tool:?} value={value:?}: {GESTURE_REFUSED}"
        );
        &[]
    }

    /// The preview after a move: empty, no gesture runs.
    pub(crate) fn move_to(&mut self, _core: &mut SimCore, _at: Point) -> &[TexelChange] {
        &[]
    }

    /// The changes the gesture in progress would commit: none.
    pub(crate) fn preview(&self) -> &[TexelChange] {
        &[]
    }

    /// Whether a gesture is in progress: never.
    pub(crate) fn is_active(&self) -> bool {
        false
    }

    /// The reason the last press was refused, `None` before any press.
    pub(crate) fn refusal(&self) -> Option<&'static str> {
        self.refused
    }

    /// Ends the gesture in progress without an edit: there is none.
    pub(crate) fn cancel(&mut self) {}

    /// Commits nothing: returns 0 texels written, as for a gesture that changes nothing.
    pub(crate) fn commit(&mut self, _core: &mut SimCore) -> Option<usize> {
        Some(0)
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
            Some((entry.keys[at], entry.cut.land_use[at]))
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

    /// Writes the lines `new` (each a value and its points, world millimetres) as one line step
    /// of the parcel book (`docs/parcels.md` section 20.2), pushes its undo record on the shared
    /// stack when it changed a line, and bumps the vegetation patches whose zoned land came or
    /// went. Returns the lines the step kept, or the reason a line was refused (nothing is
    /// written then). Adopts first. The book's `write_lines`.
    pub(crate) fn zone_lines(
        &mut self,
        new: Vec<(LineValue, Vec<Point>)>,
    ) -> Result<usize, LineError> {
        self.adopt_pending_cell_lots();
        let step = self.parcels.write_lines(new)?;
        self.tell_vegetation_of_zoned_land();
        let added = step.added.len();
        if !step.is_empty() {
            self.push_paint_undo(PaintStep(step));
        }
        Ok(added)
    }

    /// Zones the stretch of one street side from `from` to `to` (world millimetres) with `value`
    /// (the book's `stretch_line`: the block holding `from`, its street edge nearest to it and
    /// that edge's side, between the places of the two points on it), as one line step. `None`
    /// when no block holds `from`, it has no street edge, or the stretch has no length; else
    /// [`Self::zone_lines`]'s result. Adopts first. `O(k log B)` to find the blocks of `from`'s
    /// world cell, then the step's cost.
    pub(crate) fn zone_stretch(
        &mut self,
        from: Point,
        to: Point,
        value: LineValue,
    ) -> Option<Result<usize, LineError>> {
        self.adopt_pending_cell_lots();
        let book = &self.parcels;
        let store = book.store();
        let mut keys = Vec::new();
        store.blocks_in_chunk(book.world().cell_of(from), &mut keys);
        let blocks: Vec<&RoadBlock> = keys.iter().filter_map(|&k| store.block(k)).collect();
        let (_, points) = stretch_line(&blocks, from, to)?;
        Some(self.zone_lines(vec![(value, points)]))
    }

    /// Zones every street side of the block holding `at` (world millimetres) with `value`, but
    /// its runs kept empty (the block gesture of section 20.6: the book's `block_lines`), as one
    /// line step. `None` when no block holds `at`; else [`Self::zone_lines`]'s result. Adopts
    /// first. `O(k log B)` to find the block, one match, then the step's cost.
    pub(crate) fn zone_block_at(
        &mut self,
        at: Point,
        value: LineValue,
    ) -> Option<Result<usize, LineError>> {
        self.adopt_pending_cell_lots();
        let book = &self.parcels;
        let store = book.store();
        let mut keys = Vec::new();
        store.blocks_in_chunk(book.world().cell_of(at), &mut keys);
        let block = (keys.iter().filter_map(|&k| store.block(k)))
            .find(|b| holds(&b.input.outline, [at[0] - b.origin[0], at[1] - b.origin[1]]))?;
        let lines = block_lines(block, book.lines(), &mut MatchCounters::default());
        Some(self.zone_lines(lines.into_iter().map(|points| (value, points)).collect()))
    }

    /// Takes back (`forward` false) or applies again (`forward` true) a line step: its new lines
    /// out and its dropped lines back under their ids, or the reverse; the blocks of their cells
    /// are cut again and the vegetation told. The lines must stand as the step left them or found
    /// them, which the stack's order guarantees: every line step goes through the stack. Adopts
    /// first. The book's `apply_lines`.
    pub(crate) fn apply_paint_step(&mut self, step: &PaintStep, forward: bool) {
        self.adopt_pending_cell_lots();
        self.parcels.apply_lines(step.lines(), forward);
        self.tell_vegetation_of_zoned_land();
    }

    /// Bumps the vegetation patches whose zoned land came or went since the book last gave its
    /// changes (`docs/parcels.md` section 20.8): after a line step, its undo and redo, and at
    /// every adoption of the book (a road edit's or a building's re-cut). `O(1)` with none.
    pub(crate) fn tell_vegetation_of_zoned_land(&mut self) {
        if self.parcels.in_job() {
            return;
        }
        let changes = self.parcels.take_zoned_changes();
        if !changes.is_empty() {
            crate::nodes::simulation_node::vegetation_api::bump_painted_patches(self, &changes);
        }
    }
}
