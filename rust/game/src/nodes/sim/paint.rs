// SPDX-License-Identifier: GPL-3.0-or-later

//! The zoning tool in the running game (`PARCEL-09`, `docs/parcels.md` sections 19.3, 19.7 and
//! 20): the line steps of zoning by frontage, their place on the shared undo stack, and the drag
//! that writes them (round F3).
//!
//! **Round F2.** The parcel book cuts its free parcels by frontage lines (section 20.2). A line
//! step ([`SimCore::zone_lines`]: a stretch of one street side, [`SimCore::zone_stretch`], or
//! a Block click, [`SimCore::zone_block_at`]) writes the lines in the book, pushes its
//! undo record on the game's one undo stack as a [`PaintStep`] (Ctrl+Z takes back the last edit
//! of any kind, section 19.12) and bumps the vegetation patches whose zoned land came or went.
//!
//! **Round F3.** The drag of section 20.6 ([`ZoningDrag`], `paint/drag.rs`) on the curb a press
//! takes (`paint/run.rs`): Street (the drag and the recolouring click) and Block; its preview is
//! the cut of the lines its release writes, off the core (`render/paint_mask/rest.rs`).
//!
//! **Undo and redo** apply a step backwards or forwards ([`ParcelBook::apply_lines`]): its new
//! lines out and its dropped lines back under their ids, or the reverse.
//!
//! **Round F4.** The tool's face: the hover (`paint/hover.rs`: what a press at the pointer takes,
//! by the press's own pick, and the parcel under it), the snap's marks, and every word the tool
//! shows (`paint/words.rs`); the zoned frontage's curb lines are drawn with the outlines
//! (`render/paint_mask.rs`, from [`zoned_curbs`]).
//!
//! **Why a parcel stays empty** (round X1): with the pointer resting on a zoned free parcel,
//! [`SimCore::empty_parcel_at`] gives the refusal `query lots` gives it (its first candidate's, in
//! selection order) and [`refusal_line`] the player's words for it.
//!
//! [`ParcelBook::apply_lines`]: crate::simulation::parcels::book::ParcelBook::apply_lines

use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::BuildingSiteEnvironment;
use crate::simulation::parcels::blocks::{BlockLand, DefectCause, RoadBlock};
use crate::simulation::parcels::book::{LineStep, stretch_line};
use crate::simulation::parcels::frontage::{LineError, LineValue};
use crate::simulation::parcels::paint::holds;
use crate::simulation::parcels::types::Point;

mod drag;
mod hover;
mod run;
pub(crate) mod words;
#[cfg(test)]
mod tests;

pub(crate) use drag::{Committed, DragControl, ZoningDrag, preview_empty, stray_free_parcels};
use drag::lines_area;
pub(crate) use hover::{Hover, PreviewAsk, ask_preview, preview_stamp, takes_over};
pub(crate) use run::{open_curbs, zoned_curbs};
use run::{BlockPick, open_stretch_line};

/// A line step on the shared undo stack (`docs/parcels.md` section 20.2): the lines it drew and
/// the lines it dropped. `O(points)` memory.
pub(crate) struct PaintStep(LineStep);

impl PaintStep {
    /// The book's undo record of the step.
    pub(crate) fn lines(&self) -> &LineStep {
        &self.0
    }
}

/// Why a line step ([`SimCore::zone_lines`]) wrote nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StepRefused {
    /// The set refused a line.
    Line(LineError),
    /// The step made a defect of open land in its area that was not there before
    /// (`PARCEL-74` fix (ii)): its place (world millimetres) and cause. The step was taken back.
    Defect(Point, DefectCause),
}

// Whether the defect `d` (place and cause) is among `before` (sorted by place). `O(log d + k)`
// for the `d` defects and the `k` of `d`'s place.
fn stood(before: &[(Point, DefectCause)], d: &(Point, DefectCause)) -> bool {
    let from = before.partition_point(|b| b.0 < d.0);
    before[from..].iter().take_while(|b| b.0 == d.0).any(|b| b.1 == d.1)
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
    /// zoned free parcel lies (a road, a built parcel, land in no parcel). Adopts first. `O(k (log B + n))` to find it among the `k` painted blocks of the
    /// point's world cell, then one placement per candidate asset of its land use: once per rest
    /// of the pointer, never per frame.
    ///
    /// [`BuildingAllocator::free_parcel_refusal`]:
    /// crate::simulation::buildings::allocator::BuildingAllocator::free_parcel_refusal
    pub(crate) fn empty_parcel_at(&mut self, at: Point) -> Option<EmptyParcel> {
        self.adopt_book_and_seal_take();
        let book = &self.parcels;
        let mut keys = Vec::new();
        book.painted_blocks_in_chunk(book.world().cell_of(at), &mut keys);
        let (key, land_use) = keys.iter().find_map(|&block_key| {
            let block = book.block(block_key)?;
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
            self.config.zone_cell_m,
            &self.zone_profiles,
            &self.region_graph,
            self.demand.runtime_catalog(),
            env,
        );
        Some(EmptyParcel { key, refusal })
    }

    /// Writes the lines `new` (each a value and its points, world millimetres) as one line step
    /// of the parcel book (`docs/parcels.md` section 20.2), pushes its undo record on the shared
    /// stack when it changed a line, and bumps the vegetation patches whose zoned land came or
    /// went. Returns the lines the step kept, or why nothing was written: a line the set
    /// refused, or a defect of open land the step made (`PARCEL-74` fix (ii), section 3): one
    /// listed after the write in a world cell of the step's area (the box of `new`'s lines
    /// grown by the line tolerance, `drag::lines_area`) that was not there before it, by place
    /// and cause. Such a step is taken back by the book's `apply_lines` (the undo's own path),
    /// goes on no stack, and its defect goes to the `events` debug channel. Adopts first. The
    /// book's `write_lines`, plus `O(c log B + d log d)` for the `c` cells of the area and the
    /// `d` defects listed there (none normally, and then no allocation); on a refusal the
    /// step's cost once more.
    pub(crate) fn zone_lines(
        &mut self,
        new: Vec<(LineValue, Vec<Point>)>,
    ) -> Result<usize, StepRefused> {
        self.adopt_book_and_seal_take();
        let area = lines_area(new.iter().map(|(_, points)| points.as_slice()));
        let mut before = Vec::new();
        if let Some(area) = area {
            self.parcels.open_defects_in(area, &mut before);
        }
        let step = self.parcels.write_lines(new).map_err(StepRefused::Line)?;
        if let Some(area) = area {
            let mut after = Vec::new();
            self.parcels.open_defects_in(area, &mut after);
            if let Some(&(at, cause)) = after.iter().find(|d| !stood(&before, d)) {
                self.parcels.apply_lines(&step, false);
                self.tell_vegetation_of_zoned_land();
                crate::debug_log!(
                    "events",
                    "zoning: a line step made a defect of open land ({cause:?} at {at:?}): refused, nothing written"
                );
                return Err(StepRefused::Defect(at, cause));
            }
        }
        self.tell_vegetation_of_zoned_land();
        let added = step.added.len();
        if !step.is_empty() {
            self.push_paint_undo(PaintStep(step));
        }
        Ok(added)
    }

    /// Zones the stretch of one street side from `from` to `to` (world millimetres) with `value`
    /// as one line step: in a closed block holding `from` the book's `stretch_line` (its street
    /// edge nearest `from` and that edge's side, between the places of the two points on it); on
    /// open land the street side of the curb nearest `from` within 60.5 m, node to node and
    /// across cell lines, between the two points' places (`run::open_stretch_line`, round U3).
    /// `None` when neither is found, the side has no street edge, or the stretch has no length;
    /// else [`Self::zone_lines`]'s result. Adopts first. `O(k log B)` to find the closed blocks
    /// of `from`'s world cell, else the curb round `from` and the side, then the step's cost.
    pub(crate) fn zone_stretch(
        &mut self,
        from: Point,
        to: Point,
        value: LineValue,
    ) -> Option<Result<usize, StepRefused>> {
        self.adopt_book_and_seal_take();
        let book = &self.parcels;
        let store = book.store();
        let mut keys = Vec::new();
        store.blocks_in_chunk(book.world().cell_of(from), &mut keys);
        let blocks: Vec<&RoadBlock> = (keys.iter())
            .filter_map(|&k| store.block(k))
            .filter(|b| b.land == BlockLand::Closed)
            .collect();
        let points = match stretch_line(&blocks, from, to) {
            Some((_, points)) => points,
            None if blocks.iter().any(|b| {
                holds(&b.input.outline, [from[0] - b.origin[0], from[1] - b.origin[1]])
            }) =>
            {
                return None;
            }
            None => open_stretch_line(store, from, to)?,
        };
        Some(self.zone_lines(vec![(value, points)]))
    }

    /// The Block click at `at` (world millimetres) with `value`, as one line step: what the
    /// Block control takes there (`run::BlockPick`) and its fill (`docs/parcels.md` 20.6, round
    /// F7: with a land use or keep empty the unzoned run of curb at the place nearest `at`, never
    /// zoned frontage, the whole closed block when nothing is zoned; with erase every run not
    /// kept empty). On open land the unit is the street side under the pointer, node to node
    /// (20.32, decision 6, round U3). The rule of the tool's Block control, which the agent
    /// tools, scenes and fixtures share. `None` when nothing is taken at `at`; else
    /// [`Self::zone_lines`]'s result (0 lines kept, nothing on the undo stack, when the place
    /// nearest `at` is zoned). Adopts first. `BlockPick::at`'s cost, one match, then the step's.
    pub(crate) fn zone_block_at(
        &mut self,
        at: Point,
        value: LineValue,
    ) -> Option<Result<usize, StepRefused>> {
        self.adopt_book_and_seal_take();
        let book = &self.parcels;
        let fill = BlockPick::at(book.store(), book.world(), at)?.fill(book.lines(), value, at);
        Some(self.zone_lines(fill.lines.into_iter().map(|points| (value, points)).collect()))
    }

    /// Takes back (`forward` false) or applies again (`forward` true) a line step: its new lines
    /// out and its dropped lines back under their ids, or the reverse; the blocks of their cells
    /// are cut again and the vegetation told. The lines must stand as the step left them or found
    /// them, which the stack's order guarantees: every line step goes through the stack. Adopts
    /// first. The book's `apply_lines`.
    pub(crate) fn apply_paint_step(&mut self, step: &PaintStep, forward: bool) {
        self.adopt_book_and_seal_take();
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
