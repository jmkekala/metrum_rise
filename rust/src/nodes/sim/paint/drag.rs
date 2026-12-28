// SPDX-License-Identifier: GPL-3.0-or-later

//! The zoning drag between Godot events (`docs/parcels.md` section 20.6, round F3): the Street
//! control's press, move, release (a drag or a click) and cancel, and the Block control's click.
//! Rust decides every line, end and snap; the bridge passes world points and draws what this
//! returns. The session is no simulation state: it lives on the bridge's node, main thread only,
//! as the road tool's does.
//!
//! **The press** ([`ZoningDrag::press`], under the core) picks the run ([`Run::pick`]) or the
//! block, and copies what the drag's previews read ([`RestCopy::of`]: the blocks near the run or
//! the block, the lines, the built land, the standing chunk lists) and the run's blocks' parcels
//! for the snaps. Everything after it runs off the core ([`ZoningDrag::begin`]): the snaps
//! ([`Run::frontage_ends`]), every move, and each preview's cut ([`RestPlan::cut`]).
//!
//! **A move** ([`ZoningDrag::move_to`]) puts the cursor on the run at its nearest point; the
//! stretch is the curb between the press's place and the cursor's, whichever way, each end put
//! on the run's end, a parcel's frontage end or the foot of a parcel's corner beside the curb
//! within [`SNAP_MM`] (the nearest; the smaller place on a tie). Its line is the one the release writes: preview equals commit, both the cut of the
//! same lines.
//!
//! **The release** ([`ZoningDrag::commit`], under the core): within [`CLICK_MM`] of the press it
//! is a click: on a parcel of a land use that shares a cut with the chosen one, one line per part
//! of the parcel's frontage (a recolouring); on a parcel of another cut, or with erase or keep
//! empty chosen, nothing and [`DRAG_TO_REZONE`]; elsewhere nothing. Otherwise the stretch's line
//! as one undo step ([`SimCore::zone_lines`]), or nothing with [`TOO_SHORT`] when a land use's
//! stretch is shorter than its cut's `W` (erase and keep empty have none). The Block control
//! writes the press's lines ([`block_fill`], round F7: the unzoned run of curb at the place
//! nearest the press, never zoned frontage; with erase every run not kept empty) as one step, or
//! nothing with [`words::BLOCK_ZONED`] when that place is zoned. A
//! gesture whose blocks or lines changed under it (a road edit, an undo or a load while the
//! pointer was down) writes nothing ([`CHANGED`]); a step that would make a defect of open land
//! is taken back and says [`words::NOT_ZONABLE`] (`PARCEL-74` fix (ii)).

use super::StepRefused;
use super::run::{BlockPick, Run, frontage_parts, snap};
use super::words;
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::render::paint_mask::rest::{
    RestCopy, RestCut, RestPlan, boxes_meet, line_box,
};
use crate::simulation::parcels::blocks::BlockLand;
use crate::simulation::parcels::book::{EmptyStretch, FreeBlock, ParcelBook, empty_stretch};
use crate::simulation::parcels::frontage::{Cut, LineValue, NoParcels};
use crate::simulation::parcels::paint::holds;
use crate::simulation::parcels::types::Point;
use std::sync::Arc;

#[cfg(test)]
mod curb_fixtures;
#[cfg(test)]
mod curb_tests;
#[cfg(test)]
mod curve_tests;
#[cfg(test)]
mod empty_tests;
#[cfg(test)]
mod face_tests;
#[cfg(test)]
mod fill_tests;
#[cfg(test)]
mod open_fixtures;
#[cfg(test)]
mod open_tests;
#[cfg(test)]
mod preview_tests;
#[cfg(test)]
mod road_end_fixtures;
#[cfg(test)]
mod road_end_tests;
#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod undo_tests;

/// A release within this of the press is a click, millimetres.
pub(crate) const CLICK_MM: i64 = 1_000;
/// A stretch's end within this of the run's end, a parcel's frontage end or the foot of a
/// parcel's corner beside the curb is put on it, millimetres: the road tool's network snap reach
/// (`NETWORK_SNAP_REACH_M`; round CL2, was 3 m).
pub(crate) const SNAP_MM: i64 = 5_000;
/// How far a snap's mark reaches into the land from the curb, millimetres.
pub(crate) const SNAP_MARK_MM: i64 = 5_500;
/// The click's words on a parcel of another cut, or with a value that is no land use.
pub(crate) const DRAG_TO_REZONE: &str = "Drag along the street to rezone";
/// A gesture whose blocks or lines changed while the pointer was down.
pub(crate) const CHANGED: &str = "The streets or the zoning changed during the drag: nothing zoned";
/// A land use's stretch shorter than its cut's least width.
pub(crate) const TOO_SHORT: &str = "Too short for a parcel of this land use";

/// The tile's two controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DragControl {
    /// The drag along a street side and the recolouring click.
    Street,
    /// A click inside a block zones each of its sides.
    Block,
}

/// What a press copied under the core: given to [`ZoningDrag::begin`] once the core is
/// released.
pub(crate) struct Press {
    control: DragControl,
    value: LineValue,
    press: Point,
    run: Option<Run>,
    // the lines of a Block press, the curb they zone and whether that is every side whole
    block_lines: Vec<Vec<Point>>,
    block_length: i64,
    block_whole: bool,
    // whether a Block press took a street side of open land (its words, round U4)
    block_open: bool,
    // why a Block press writes nothing (the place nearest it is zoned)
    refusal: Option<&'static str>,
    // the run's blocks' parcels, world millimetres, for the snaps
    parcels: Vec<Vec<Point>>,
    copy: RestCopy,
    line_steps: u64,
    name: String,
}

// A gesture in progress.
struct Gesture {
    control: DragControl,
    value: LineValue,
    // the value's name, for the words
    name: String,
    press: Point,
    run: Option<Run>,
    ends: Vec<i64>,
    press_place: i64,
    stretch: (i64, i64),
    lines: Vec<(LineValue, Vec<Point>)>,
    // a Block press's curb zoned, whether every side whole, whether on open land, and why it
    // writes nothing
    block_length: i64,
    block_whole: bool,
    block_open: bool,
    refusal: Option<&'static str>,
    plan: Arc<RestPlan>,
    line_steps: u64,
    // why the last landed preview's stretch gives no parcel (round F6), `None` before one or
    // when it gives some
    empty: Option<EmptyStretch>,
}

impl Gesture {
    // The stretch's length along the run, or the curb a Block press zones.
    fn length(&self) -> i64 {
        match self.control {
            DragControl::Street => self.stretch.1 - self.stretch.0,
            DragControl::Block => self.block_length,
        }
    }
}

/// The release's outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Committed {
    /// The lines the step wrote (0 for none).
    pub(crate) written: usize,
    /// Whether the release was a click.
    pub(crate) click: bool,
    /// Why nothing was written, when that is the player's to know.
    pub(crate) reason: Option<&'static str>,
}

/// The zoning drag on the bridge's node (module documentation). Not simulation state.
#[derive(Default)]
pub(crate) struct ZoningDrag {
    gesture: Option<Gesture>,
    reason: Option<&'static str>,
    // the last release's words and the parcels it gave
    said: String,
    gave: usize,
}

fn dist2(a: Point, b: Point) -> i128 {
    let (dx, dz) = (i128::from(a[0] - b[0]), i128::from(a[1] - b[1]));
    dx * dx + dz * dz
}

impl ZoningDrag {
    /// The press of `control` with `value` at `at` (world millimetres), under the core: adopts,
    /// picks the run or the block, and copies what the previews read. `None` where a press
    /// takes nothing (no street edge within reach; no block under a Block press). `O(c log B +
    /// k n)` for the run's pick and the blocks copied, the copy of the lines and the run blocks'
    /// parcels.
    pub(crate) fn press(
        core: &mut SimCore,
        control: DragControl,
        value: LineValue,
        at: Point,
    ) -> Option<Press> {
        core.adopt_book_and_seal_take();
        let mut press = Self::press_on(&core.parcels, control, value, at)?;
        press.name = words::value_name(core, value);
        Some(press)
    }

    // The press's work on an adopted book: what the core is held for.
    fn press_on(
        book: &ParcelBook,
        control: DragControl,
        value: LineValue,
        at: Point,
    ) -> Option<Press> {
        let store = book.store();
        let world = *book.world();
        let line_steps = book.counters().line_steps;
        match control {
            DragControl::Street => {
                let run = Run::pick(store, &world, at)?;
                let area = run.area(crate::simulation::parcels::frontage::LINE_TOLERANCE_MM)?;
                // the snap's parcels: those of the entries, closed and open, that meet the run's
                // area (section 20.32, "Amendment: round SU2", item 2)
                let mut parcels = Vec::new();
                for key in book.entries_meeting(area) {
                    let (Some(entry), Some(block)) = (book.free_block(key), book.block(key)) else {
                        continue;
                    };
                    let o = block.origin;
                    parcels.extend(entry.cut.parcels.iter().map(|p| {
                        (p.polygon.iter())
                            .map(|q| [q[0] + o[0], q[1] + o[1]])
                            .collect::<Vec<Point>>()
                    }));
                }
                let copy = RestCopy::of(book, area)?;
                Some(Press {
                    control,
                    value,
                    press: at,
                    run: Some(run),
                    block_lines: Vec::new(),
                    block_length: 0,
                    block_whole: false,
                    block_open: false,
                    refusal: None,
                    parcels,
                    copy,
                    line_steps,
                    name: String::new(),
                })
            }
            DragControl::Block => {
                let pick = BlockPick::at(store, &world, at)?;
                let fill = pick.fill(book.lines(), value, at);
                // a refused click copies its block (or its side) alone: nothing is cut, the
                // release checks it
                let area = lines_area(fill.lines.iter().map(Vec::as_slice))
                    .or_else(|| if fill.zoned { pick.area() } else { None })?;
                let copy = RestCopy::of(book, area)?;
                Some(Press {
                    control,
                    value,
                    press: at,
                    run: None,
                    block_lines: fill.lines,
                    block_length: fill.length,
                    block_whole: fill.whole,
                    block_open: matches!(pick, BlockPick::Open(_)),
                    refusal: fill.zoned.then_some(words::BLOCK_ZONED),
                    parcels: Vec::new(),
                    copy,
                    line_steps,
                    name: String::new(),
                })
            }
        }
    }

    /// Begins the gesture `press` made, off the core (a gesture in progress is dropped): the
    /// built land indexed, the snaps found, the press's place on the run. A Block press's lines
    /// stand from here. `O(b log b + V e)` for the built land and the run blocks' parcel
    /// vertices against the run's edges.
    pub(crate) fn begin(&mut self, press: Press) {
        let Press {
            control,
            value,
            press: at,
            run,
            block_lines,
            block_length,
            block_whole,
            block_open,
            refusal,
            parcels,
            copy,
            line_steps,
            name,
        } = press;
        let mut ends = Vec::new();
        let mut press_place = 0;
        if let Some(run) = &run {
            ends = run.frontage_ends(&parcels, SNAP_MM);
            ends.extend([0, run.length]);
            ends.sort_unstable();
            ends.dedup();
            press_place = snap(run.place_of(at), &ends, SNAP_MM);
        }
        let lines = block_lines.into_iter().map(|l| (value, l)).collect();
        self.reason = refusal;
        self.gesture = Some(Gesture {
            control,
            value,
            name,
            press: at,
            run,
            ends,
            press_place,
            stretch: (press_place, press_place),
            lines,
            block_length,
            block_whole,
            block_open,
            refusal,
            plan: Arc::new(copy.index()),
            line_steps,
            empty: None,
        });
    }

    /// Whether a gesture is in progress.
    pub(crate) fn is_active(&self) -> bool {
        self.gesture.is_some()
    }

    /// The gesture's control, `None` without one.
    pub(crate) fn control(&self) -> Option<DragControl> {
        self.gesture.as_ref().map(|g| g.control)
    }

    /// Moves the cursor to `at` (world millimetres); returns whether the gesture's lines
    /// changed. The Block control's lines stay as pressed. No core: `O(e + log m)` for the run's
    /// `e` edges and `m` snap places, and the stretch's points.
    pub(crate) fn move_to(&mut self, at: Point) -> bool {
        let Some(g) = &mut self.gesture else {
            return false;
        };
        let Some(run) = &g.run else {
            return false;
        };
        let cursor = snap(run.place_of(at), &g.ends, SNAP_MM);
        let stretch = (g.press_place.min(cursor), g.press_place.max(cursor));
        if stretch == g.stretch {
            return false;
        }
        g.stretch = stretch;
        g.lines.clear();
        if stretch.0 < stretch.1 {
            g.lines.push((g.value, run.stretch(stretch.0, stretch.1)));
        }
        true
    }

    /// The lines the release would write: the stretch's (none while it has no length), or the
    /// pressed block's.
    pub(crate) fn lines(&self) -> &[(LineValue, Vec<Point>)] {
        self.gesture.as_ref().map_or(&[], |g| g.lines.as_slice())
    }

    /// The stretch's length along the run, or the curb a Block press zones, millimetres.
    pub(crate) fn length(&self) -> i64 {
        self.gesture.as_ref().map_or(0, Gesture::length)
    }

    /// The least stretch of the chosen value: its cut's least width for a land use, 0 for erase
    /// and keep empty.
    pub(crate) fn least(&self) -> i64 {
        self.gesture.as_ref().map_or(0, |g| least_of(g.value))
    }

    /// Whether the release would write: a stretch with length and at least [`Self::least`], or
    /// a Block press with a line.
    pub(crate) fn long_enough(&self) -> bool {
        let Some(g) = &self.gesture else {
            return false;
        };
        match g.control {
            DragControl::Street => {
                let length = g.stretch.1 - g.stretch.0;
                length > 0 && length >= least_of(g.value)
            }
            DragControl::Block => !g.lines.is_empty(),
        }
    }

    /// The preview's copies, shared with the jobs that cut it.
    pub(crate) fn plan(&self) -> Option<Arc<RestPlan>> {
        self.gesture.as_ref().map(|g| Arc::clone(&g.plan))
    }

    /// The reason line of the last press or release, `None` when there is nothing to say.
    pub(crate) fn reason(&self) -> Option<&'static str> {
        self.reason
    }

    /// The status line of the gesture in progress (`words::drag_status`), with why the stretch
    /// gives no parcel once the last landed preview said so ([`Self::landed`]); a Block press's
    /// (`words::block_status`); empty without a gesture.
    pub(crate) fn status(&self) -> String {
        let Some(g) = &self.gesture else {
            return String::new();
        };
        if g.control == DragControl::Block {
            return words::block_status(
                &g.name,
                g.block_length,
                g.block_whole,
                g.block_open,
                g.refusal,
            );
        }
        let empty = (g.empty)
            .zip(g.value.land_use())
            .map(|(why, u)| words::no_parcel_words(why, u));
        words::drag_status(
            &g.name,
            g.stretch.1 - g.stretch.0,
            least_of(g.value),
            empty.as_deref(),
        )
    }

    /// The blocks whose sides the stretch zones ([`StretchKeys`]): the closed blocks of the
    /// run's pieces that share a length with it, and whether it lies on open land. Empty for the
    /// Block control, a value that is no land use or a stretch without length. What the
    /// preview's job reads its reason from ([`preview_empty`]). `O(s log s)` for the run's `s`
    /// sides.
    pub(crate) fn stretch_blocks(&self) -> StretchKeys {
        let Some(g) = &self.gesture else {
            return StretchKeys::default();
        };
        match (&g.run, g.value.land_use()) {
            (Some(run), Some(_)) => StretchKeys::along(run, g.stretch),
            _ => StretchKeys::default(),
        }
    }

    /// The landed preview's word on the stretch ([`preview_empty`] of the lines the drag holds
    /// now): the status says why from here until the next preview lands. `O(1)`.
    pub(crate) fn landed(&mut self, empty: Option<EmptyStretch>) {
        if let Some(g) = &mut self.gesture {
            g.empty = empty;
        }
    }

    /// The marks of the stretch's ends that lie on a snap place (the run's end, a parcel's
    /// frontage end or a parcel corner's foot, within [`SNAP_MM`] of the pointer or the press), each a short line across
    /// the curb into the land ([`Run::tick`]); none while the stretch has no length. `O(e + log
    /// m)`.
    pub(crate) fn marks(&self) -> Vec<Vec<Point>> {
        let Some(g) = &self.gesture else {
            return Vec::new();
        };
        let Some(run) = &g.run else {
            return Vec::new();
        };
        if g.stretch.0 >= g.stretch.1 {
            return Vec::new();
        }
        [g.stretch.0, g.stretch.1]
            .into_iter()
            .filter(|place| g.ends.binary_search(place).is_ok())
            .map(|place| run.tick(place, SNAP_MARK_MM))
            .collect()
    }

    /// The last release's words (`words::release_line`) and the parcels of its value its lines
    /// front after it; empty and 0 before one.
    pub(crate) fn said(&self) -> (&str, usize) {
        (&self.said, self.gave)
    }

    /// Refuses a press with `reason` (the bridge's: no street within reach, or not in a block):
    /// any gesture is dropped.
    pub(crate) fn refuse(&mut self, reason: &'static str) {
        self.gesture = None;
        self.reason = Some(reason);
        self.said = reason.to_owned();
        self.gave = 0;
    }

    /// Ends the gesture without an edit. `O(1)`, no core.
    pub(crate) fn cancel(&mut self) {
        self.gesture = None;
    }

    /// Ends the gesture at the release point `at` (world millimetres), under the core
    /// (module documentation). Adopts first. A drag's cost is [`SimCore::zone_lines`]' plus the
    /// check that the gesture's blocks stand as copied (`O(k n)`); a click's is the parcel's
    /// lookup among the blocks of its world cell and its frontage, then the step's.
    pub(crate) fn commit(&mut self, core: &mut SimCore, at: Point) -> Committed {
        let Some(g) = self.gesture.take() else {
            self.said.clear();
            self.gave = 0;
            return Committed {
                written: 0,
                click: false,
                reason: None,
            };
        };
        core.adopt_book_and_seal_take();
        let click = g.control == DragControl::Street
            && dist2(at, g.press) <= i128::from(CLICK_MM) * i128::from(CLICK_MM);
        let mut g = g;
        let outcome = if click {
            recolour(core, g.value, g.press)
        } else {
            if g.control == DragControl::Street {
                self.gesture = Some(g);
                self.move_to(at);
                g = self.gesture.take().expect("put back above");
            }
            drag(core, &g)
        };
        self.reason = outcome.1;
        self.gave = if outcome.0 > 0 && !click {
            parcels_fronting(&core.parcels, &g.lines)
        } else {
            0
        };
        // why a land use's stretch gave no parcel, from the cache's entries of the blocks it zones
        let empty = match g.value.land_use() {
            Some(u) if outcome.0 > 0 && !click && self.gave == 0 => {
                let book = &core.parcels;
                // a Block release has no run: it zoned the closed block pressed, or a street
                // side of open land
                let (mut keys, open) = match &g.run {
                    Some(run) => (
                        StretchKeys::along(run, g.stretch).closed,
                        run.pieces.iter().any(|p| p.block.is_none()),
                    ),
                    None if g.block_open => (Vec::new(), true),
                    None => (book.block_at(g.press).map(|(k, _)| k).into_iter().collect(), false),
                };
                // on open land the open entries whose boxes meet the lines' area
                if open && let Some(area) = lines_area(g.lines.iter().map(|(_, l)| l.as_slice()))
                {
                    keys.extend((book.entries_meeting(area).into_iter())
                        .filter(|&k| book.free_block(k).is_some_and(|e| e.open)));
                }
                keys.sort_unstable();
                keys.dedup();
                let why = empty_stretch(keys.iter().filter_map(|&k| book.free_block(k)), u);
                log_failed(why, &g.name, &keys);
                Some(words::no_parcel_words(why, u))
            }
            _ => None,
        };
        self.said = words::release_line(
            &g.name,
            g.value,
            g.control,
            click,
            outcome.0,
            self.gave,
            g.length(),
            g.control == DragControl::Block && g.block_whole,
            g.control == DragControl::Block && g.block_open,
            least_of(g.value),
            outcome.1,
            empty.as_deref(),
            (g.value.land_use()).is_none_or(|u| words::land_use_stocked(core, u)),
        );
        Committed {
            written: outcome.0,
            click,
            reason: outcome.1,
        }
    }
}

// The free parcels of the lines' land uses in the entries (closed and open, `entries_meeting`)
// whose boxes meet the lines' boxes grown by `T` that front a line ([`fronting`]). What a release says it gave. `O(k (v P +
// p l))` for the `k` blocks found, their `P` free parcels of `p` vertices and the lines' `l`
// points; at a release only.
fn parcels_fronting(book: &ParcelBook, lines: &[(LineValue, Vec<Point>)]) -> usize {
    let Some(area) = lines_area(lines.iter().map(|(_, l)| l.as_slice())) else {
        return 0;
    };
    (book.entries_meeting(area).into_iter())
        .filter_map(|key| book.free_block(key))
        .map(|entry| fronting(entry, lines).count())
        .sum()
}

/// The box holding every line of `lines` grown by `T` ([`line_box`]'s union), world
/// millimetres: what a Block press and the hover's parcel preview copy the blocks of (round F8:
/// the same area, so the same copies). `None` for no point. `O(points)`.
pub(crate) fn lines_area<'a>(lines: impl IntoIterator<Item = &'a [Point]>) -> Option<[i64; 4]> {
    (lines.into_iter().filter_map(line_box))
        .reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
}

/// The free parcels of `entry` (a zoned block's) of the lines' land uses that front a line: two
/// of a parcel's vertices on one line (within 5 mm of it, [`Run::on_line`]), in the cut's order.
/// What a release and the drag's preview count and the hover asks for one of. `O(P (v + p l))`
/// for the `P` free parcels of `p` vertices and the lines' `l` points, lazily; no allocation.
pub(crate) fn fronting<'a>(
    entry: &'a FreeBlock,
    lines: &'a [(LineValue, Vec<Point>)],
) -> impl Iterator<Item = usize> + 'a {
    let o = entry.origin;
    (entry.free_parcels().iter().zip(&entry.cut.land_use).enumerate())
        .filter(move |(_, (parcel, land_use))| {
            lines.iter().any(|(value, line)| {
                land_use.is_some_and(|u| *value == LineValue::Land(u))
                    && (parcel.polygon.iter())
                        .filter(|q| Run::on_line(line, [q[0] + o[0], q[1] + o[1]]))
                        .nth(1)
                        .is_some()
            })
        })
        .map(|(i, _)| i)
}

/// The blocks a Street drag's stretch zones, for why it gives no parcel (round F6): the closed
/// blocks of the run's pieces along it, and whether it lies on open land, where the zoned blocks
/// it zones are the open entries whose boxes meet its lines' area (round U3).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StretchKeys {
    /// The closed blocks' store keys, ascending.
    pub(crate) closed: Vec<u64>,
    /// Whether the stretch runs on open land.
    pub(crate) open: bool,
}

impl StretchKeys {
    // The keys of the stretch `(lo, hi)` along `run`, empty for a stretch with no length.
    fn along(run: &Run, (lo, hi): (i64, i64)) -> StretchKeys {
        if lo >= hi {
            return StretchKeys::default();
        }
        StretchKeys {
            closed: run.blocks_along(lo, hi),
            open: (run.pieces.iter()).any(|p| p.block.is_none() && p.from < hi && lo < p.to),
        }
    }
}

/// Why a Street drag's stretch gives no parcel, read off its preview's cut (round F6), off the
/// core: `None` when the preview's lines front a free parcel of their land use in the cut's
/// entries (the touched blocks as the release will cut them) or `keys` holds nothing
/// ([`ZoningDrag::stretch_blocks`] at the preview's start); else [`empty_stretch`] of the
/// entries of the closed keys and, on open land, of the open entries the cut made or kept whose
/// boxes meet the lines' area (as the release reads them, `entries_meeting`). No cut is made:
/// the preview's is read. `O(k P (v + p l))` for the `k` touched blocks.
pub(crate) fn preview_empty(
    lines: &[(LineValue, Vec<Point>)],
    keys: &StretchKeys,
    cut: &RestCut,
) -> Option<EmptyStretch> {
    let land_use = lines.first()?.0.land_use()?;
    let entries = &cut.entries;
    if (keys.closed.is_empty() && !keys.open)
        || (entries.values().flatten()).any(|e| fronting(e, lines).next().is_some())
    {
        return None;
    }
    let area = lines_area(lines.iter().map(|(_, l)| l.as_slice()));
    let open = (cut.open_boxes.iter())
        .filter(|(_, b)| keys.open && area.is_some_and(|a| boxes_meet(**b, a)))
        .map(|(k, _)| k);
    let mut all: Vec<u64> = keys.closed.iter().chain(open).copied().collect();
    all.sort_unstable();
    all.dedup();
    let zoned = all.iter().filter_map(|k| entries.get(k)?.as_ref());
    Some(empty_stretch(zoned, land_use))
}

// A fault of the cut, the reason a released stretch gave no parcel: its cause on the `events`
// debug channel (`docs/debug.md`), never in the player's words.
fn log_failed(why: EmptyStretch, name: &str, keys: &[u64]) {
    if let EmptyStretch::Cut(NoParcels::Failed(cause)) = why {
        crate::debug_log!(
            "events",
            "zoning: a {name} stretch gave no parcel, its cut failed ({cause:?}) in blocks {keys:x?}"
        );
    }
}

/// The free parcels of the zoned blocks that front no line of their own land use (two of their
/// vertices on it): parcels standing where no stretch of their land use was marked. The play's
/// check that only the marked stretches are parcelled (round F4, the agent tools' `drag`); 0 on
/// a book cut from lines. `O(B (P v + L p))` for the `B` zoned blocks, their `P` free parcels and
/// the `L` lines of their cells: a tool's check, not a game path.
pub(crate) fn stray_free_parcels(book: &ParcelBook) -> usize {
    let lines = book.lines();
    let mut ids = Vec::new();
    let mut stray = 0;
    for (key, entry) in book.painted_blocks() {
        let Some(block) = book.block(key) else {
            continue;
        };
        let o = block.origin;
        for (parcel, land_use) in entry.free_parcels().iter().zip(&entry.cut.land_use) {
            let Some(land_use) = land_use else {
                continue;
            };
            let world: Vec<Point> = (parcel.polygon.iter())
                .map(|q| [q[0] + o[0], q[1] + o[1]])
                .collect();
            let Some(area) = line_box(&world) else {
                continue;
            };
            lines.in_box(area, &mut ids);
            let fronts = ids.iter().filter_map(|&id| lines.get(id)).any(|line| {
                line.value == LineValue::Land(*land_use)
                    && world.iter().filter(|&&q| Run::on_line(&line.points, q)).nth(1).is_some()
            });
            stray += usize::from(!fronts);
        }
    }
    stray
}

// The least stretch of `value`: its cut's least width (section 5's `W`) for a land use.
fn least_of(value: LineValue) -> i64 {
    match value {
        LineValue::Land(u) => Cut::of(u).profile().rect_width,
        _ => 0,
    }
}

// A drag's or a Block click's release: its lines as one step, when it may write.
fn drag(core: &mut SimCore, g: &Gesture) -> (usize, Option<&'static str>) {
    if g.lines.is_empty() {
        return (0, g.refusal);
    }
    if g.control == DragControl::Street && g.stretch.1 - g.stretch.0 < least_of(g.value) {
        return (0, Some(TOO_SHORT));
    }
    let book = &core.parcels;
    // the closed blocks copied, and the curb of open land the window read (the store's update
    // count at the press, section 20.32 round U2b)
    let stands = book.counters().line_steps == g.line_steps
        && book.store().counters().updates == g.plan.store_updates()
        && (g.plan.blocks().iter())
            .filter(|(_, block)| block.land == BlockLand::Closed)
            .all(|(&key, block)| book.store().block(key) == Some(block));
    if !stands {
        return (0, Some(CHANGED));
    }
    match core.zone_lines(g.lines.clone()) {
        Ok(written) => (written, None),
        Err(StepRefused::Defect(..)) => (0, Some(words::NOT_ZONABLE)),
        Err(StepRefused::Line(_)) => (0, Some(CHANGED)),
    }
}

// The click at `at`: the parcel there (free or built, of the block of its world cell that holds
// it) recoloured when its land use shares a cut with `value`.
fn recolour(core: &mut SimCore, value: LineValue, at: Point) -> (usize, Option<&'static str>) {
    let book = &core.parcels;
    // the book's block at the click, closed or zoned open land (section 20.32, round U2b)
    let found = book.block_at(at).and_then(|(key, block)| {
        let local = [at[0] - block.origin[0], at[1] - block.origin[1]];
        let entry = book.free_block(key)?;
        let i = (entry.cut.parcels.iter()).position(|p| holds(&p.polygon, local))?;
        let o = block.origin;
        let polygon: Vec<Point> = (entry.cut.parcels[i].polygon.iter())
            .map(|q| [q[0] + o[0], q[1] + o[1]])
            .collect();
        // a free parcel's lines run along its own cut's zoned curb only (round U5)
        let own = entry.cut.own_frontage(i);
        Some((key, block.clone(), entry.cut.land_use[i], polygon, own))
    });
    let Some((key, block, land_use, polygon, own)) = found else {
        return (0, None);
    };
    let (LineValue::Land(chosen), Some(standing)) = (value, land_use) else {
        return (0, Some(DRAG_TO_REZONE));
    };
    if Cut::of(chosen) != Cut::of(standing) {
        return (0, Some(DRAG_TO_REZONE));
    }
    if chosen == standing {
        return (0, None);
    }
    let parts = frontage_parts(&block, key, &polygon, own.as_deref());
    let lines: Vec<(LineValue, Vec<Point>)> =
        parts.into_iter().map(|points| (value, points)).collect();
    if lines.is_empty() {
        return (0, None);
    }
    match core.zone_lines(lines) {
        Ok(written) => (written, None),
        Err(StepRefused::Defect(..)) => (0, Some(words::NOT_ZONABLE)),
        Err(StepRefused::Line(_)) => (0, None),
    }
}
