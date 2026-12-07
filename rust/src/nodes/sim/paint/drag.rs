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
//! on the run's end or a parcel's frontage end within [`SNAP_MM`] (the nearest; the smaller place
//! on a tie). Its line is the one the release writes: preview equals commit, both the cut of the
//! same lines.
//!
//! **The release** ([`ZoningDrag::commit`], under the core): within [`CLICK_MM`] of the press it
//! is a click: on a parcel of a land use that shares a cut with the chosen one, one line per part
//! of the parcel's frontage (a recolouring); on a parcel of another cut, or with erase or keep
//! empty chosen, nothing and [`DRAG_TO_REZONE`]; elsewhere nothing. Otherwise the stretch's line
//! as one undo step ([`SimCore::zone_lines`]), or nothing with [`TOO_SHORT`] when a land use's
//! stretch is shorter than its cut's `W` (erase and keep empty have none). The Block control
//! writes the press's block's lines (one per run of each side not kept empty) as one step. A
//! gesture whose blocks or lines changed under it (a road edit, an undo or a load while the
//! pointer was down) writes nothing ([`CHANGED`]).

use super::run::{Run, block_at, frontage_parts, snap};
use super::words;
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::render::paint_mask::rest::{RestCopy, RestPlan, line_box};
use crate::simulation::parcels::book::{ParcelBook, block_lines};
use crate::simulation::parcels::frontage::{Cut, LineValue, MatchCounters};
use crate::simulation::parcels::paint::holds;
use crate::simulation::parcels::types::Point;
use std::sync::Arc;

#[cfg(test)]
mod face_tests;
#[cfg(test)]
mod tests;

/// A release within this of the press is a click, millimetres.
pub(crate) const CLICK_MM: i64 = 1_000;
/// A stretch's end within this of the run's end or a parcel's frontage end is put on it,
/// millimetres.
pub(crate) const SNAP_MM: i64 = 3_000;
/// How far a snap's mark reaches into the land from the curb, millimetres.
pub(crate) const SNAP_MARK_MM: i64 = 4_000;
/// The click's words on a parcel of another cut, or with a value that is no land use.
pub(crate) const DRAG_TO_REZONE: &str = "Drag along the street to rezone";
/// Parks are dropped from zoning (decision 9); the value goes with round F5.
pub(crate) const PARK_REFUSED: &str = "Parks are not zoned along streets";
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
    // the lines of a Block press
    block_lines: Vec<Vec<Point>>,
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
    plan: Arc<RestPlan>,
    line_steps: u64,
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
        core.adopt_pending_cell_lots();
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
                let mut parcels = Vec::new();
                for piece in &run.pieces {
                    let (Some(entry), Some(block)) =
                        (book.free_block(piece.block), store.block(piece.block))
                    else {
                        continue;
                    };
                    let o = block.origin;
                    parcels.extend(entry.cut.parcels.iter().map(|p| {
                        (p.polygon.iter())
                            .map(|q| [q[0] + o[0], q[1] + o[1]])
                            .collect::<Vec<Point>>()
                    }));
                }
                let area = run.area(crate::simulation::parcels::frontage::LINE_TOLERANCE_MM)?;
                let copy = RestCopy::of(book, area)?;
                Some(Press {
                    control,
                    value,
                    press: at,
                    run: Some(run),
                    block_lines: Vec::new(),
                    parcels,
                    copy,
                    line_steps,
                    name: String::new(),
                })
            }
            DragControl::Block => {
                let (_, block) = block_at(store, &world, at)?;
                let lines = block_lines(block, book.lines(), &mut MatchCounters::default());
                let area = (lines.iter().filter_map(|l| line_box(l))).reduce(|a, b| {
                    [
                        a[0].min(b[0]),
                        a[1].min(b[1]),
                        a[2].max(b[2]),
                        a[3].max(b[3]),
                    ]
                })?;
                let copy = RestCopy::of(book, area)?;
                Some(Press {
                    control,
                    value,
                    press: at,
                    run: None,
                    block_lines: lines,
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
            parcels,
            copy,
            line_steps,
            name,
        } = press;
        let mut ends = Vec::new();
        let mut press_place = 0;
        if let Some(run) = &run {
            ends = run.frontage_ends(&parcels);
            ends.extend([0, run.length]);
            ends.sort_unstable();
            ends.dedup();
            press_place = snap(run.place_of(at), &ends, SNAP_MM);
        }
        let lines = block_lines.into_iter().map(|l| (value, l)).collect();
        self.reason = None;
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
            plan: Arc::new(copy.index()),
            line_steps,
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

    /// The stretch's length along the run, millimetres (0 for the Block control).
    pub(crate) fn length(&self) -> i64 {
        self.gesture
            .as_ref()
            .map_or(0, |g| g.stretch.1 - g.stretch.0)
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

    /// The status line of the gesture in progress (`words::drag_status`); empty without one.
    pub(crate) fn status(&self) -> String {
        let Some(g) = &self.gesture else {
            return String::new();
        };
        words::drag_status(
            &g.name,
            g.control,
            g.stretch.1 - g.stretch.0,
            least_of(g.value),
            g.lines.len(),
        )
    }

    /// The marks of the stretch's ends that lie on a snap place (the run's end or a parcel's
    /// frontage end, within [`SNAP_MM`] of the pointer or the press), each a short line across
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

    /// Refuses a press with `reason` (the bridge's park value): any gesture is dropped.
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
        core.adopt_pending_cell_lots();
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
        self.said = words::release_line(
            &g.name,
            g.value,
            g.control,
            click,
            outcome.0,
            self.gave,
            g.stretch.1 - g.stretch.0,
            least_of(g.value),
            outcome.1,
        );
        Committed {
            written: outcome.0,
            click,
            reason: outcome.1,
        }
    }
}

// The free parcels of the lines' land uses in the blocks of the store whose boxes meet the lines'
// boxes grown by `T` that front a line: two of a parcel's vertices on one line (within 5 mm of
// it). What a release says it gave. `O(k (v P + p l))` for the `k` blocks found, their `P` free
// parcels of `p` vertices and the lines' `l` points; at a release only.
fn parcels_fronting(book: &ParcelBook, lines: &[(LineValue, Vec<Point>)]) -> usize {
    let Some(area) = (lines.iter().filter_map(|(_, l)| line_box(l))).reduce(|a, b| {
        [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
    }) else {
        return 0;
    };
    let store = book.store();
    let mut count = 0;
    for key in super::run::blocks_meeting(store, book.world(), area) {
        let (Some(entry), Some(block)) = (book.free_block(key), store.block(key)) else {
            continue;
        };
        let o = block.origin;
        for (parcel, land_use) in entry.free_parcels().iter().zip(&entry.cut.land_use) {
            let fronts = lines.iter().any(|(value, line)| {
                land_use.is_some_and(|u| *value == LineValue::Land(u))
                    && (parcel.polygon.iter())
                        .filter(|q| Run::on_line(line, [q[0] + o[0], q[1] + o[1]]))
                        .nth(1)
                        .is_some()
            });
            count += usize::from(fronts);
        }
    }
    count
}

/// The free parcels of the zoned blocks that front no line of their own land use (two of their
/// vertices on it): parcels standing where no stretch of their land use was marked. The play's
/// check that only the marked stretches are parcelled (round F4, the agent tools' `drag`); 0 on
/// a book cut from lines. `O(B (P v + L p))` for the `B` zoned blocks, their `P` free parcels and
/// the `L` lines of their cells: a tool's check, not a game path.
pub(crate) fn stray_free_parcels(book: &ParcelBook) -> usize {
    let (store, lines) = (book.store(), book.lines());
    let mut ids = Vec::new();
    let mut stray = 0;
    for (key, entry) in book.painted_blocks() {
        let Some(block) = store.block(key) else {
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
        return (0, None);
    }
    if g.control == DragControl::Street && g.stretch.1 - g.stretch.0 < least_of(g.value) {
        return (0, Some(TOO_SHORT));
    }
    let book = &core.parcels;
    let stands = book.counters().line_steps == g.line_steps
        && (g.plan.blocks().iter()).all(|(&key, block)| book.store().block(key) == Some(block));
    if !stands {
        return (0, Some(CHANGED));
    }
    match core.zone_lines(g.lines.clone()) {
        Ok(written) => (written, None),
        Err(_) => (0, Some(CHANGED)),
    }
}

// The click at `at`: the parcel there (free or built, of the block of its world cell that holds
// it) recoloured when its land use shares a cut with `value`.
fn recolour(core: &mut SimCore, value: LineValue, at: Point) -> (usize, Option<&'static str>) {
    let book = &core.parcels;
    let store = book.store();
    let mut keys = Vec::new();
    store.blocks_in_chunk(book.world().cell_of(at), &mut keys);
    let found = keys.iter().find_map(|&key| {
        let block = store.block(key)?;
        let local = [at[0] - block.origin[0], at[1] - block.origin[1]];
        if !holds(&block.input.outline, local) {
            return None;
        }
        let entry = book.free_block(key)?;
        let i = (entry.cut.parcels.iter()).position(|p| holds(&p.polygon, local))?;
        let o = block.origin;
        let polygon: Vec<Point> = (entry.cut.parcels[i].polygon.iter())
            .map(|q| [q[0] + o[0], q[1] + o[1]])
            .collect();
        Some((key, entry.cut.land_use[i], polygon))
    });
    let Some((key, land_use, polygon)) = found else {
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
    let lines: Vec<(LineValue, Vec<Point>)> = (frontage_parts(store, key, &polygon).into_iter())
        .map(|points| (value, points))
        .collect();
    if lines.is_empty() {
        return (0, None);
    }
    match core.zone_lines(lines) {
        Ok(written) => (written, None),
        Err(_) => (0, None),
    }
}
