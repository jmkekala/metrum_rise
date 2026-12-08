// SPDX-License-Identifier: GPL-3.0-or-later

//! The zoning tool's bridge (`PARCEL-09`, `docs/parcels.md` sections 19.7 and 20.6, round F3):
//! the pointer's press, moves and release in as world points, the drag's answer out as a
//! Dictionary the scripts draw. Godot owns the pointer and decides which events cancel (escape,
//! right-click, a change of tool, control or value, a release over the interface); Rust owns
//! every line, end, snap and parcel (`nodes/sim/paint/drag.rs`). The drag lives on the node (main
//! thread only), as the road tool's session does. The press and the release wait for the core;
//! a move does not take it: the press copied what the moves and their previews read.
//!
//! **The live preview** (20.6, last paragraph): after a move that changed the drag's lines, the
//! parcels its release would give are cut off the core on the background pool from the press's
//! copies (`paint_mask::rest::RestPlan::cut`) and laid on the published ground; one cut is in
//! flight at a time, the newest lines waiting for it; a newer move drops a landed result that is
//! not the newest, and the release or a cancel drops the job. The outlines poll
//! [`SimulationNode::paint_preview`] while the answer says `pending`.
//!
//! **The hover's preview** (round F8, `docs/parcels.md` 20.23): with the Block control in force
//! and no drag, the hover's lines (its click's) are cut the same way, in the same slot, when
//! their key (`paint::ask_preview`: the lines, the value, the book's stamp) changed since the
//! last; a Block press with the same key keeps it (no second cut), and the hover's end, a
//! refusal, the Street control or a cancel drops it.

use super::parcel_draw_api::{OUTLINE_LIFT_M, set_mesh};
use super::*;
use crate::nodes::sim::paint::words::{self, CONTROL_TILES, TOOL_VALUES};
use crate::nodes::sim::paint::{
    Committed, DragControl, Hover, PreviewAsk, ZoningDrag, ask_preview, preview_empty,
    preview_stamp, takes_over,
};
use crate::nodes::sim::render::paint_mask::rest::RestPlan;
use crate::simulation::parcels::book::EmptyStretch;
use crate::nodes::sim::render::paint_mask::{self, OutlineLook, OutlineMesh};
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::types::Point;
use std::hash::{BuildHasher, Hash, Hasher};
use std::sync::PoisonError;

/// A drag's preview as the background pool cut and laid it: the chunks' outline meshes, the
/// blocks touched, why its stretch gives no parcel (`paint::preview_empty`, round F6) and the
/// milliseconds of the cut and the laying.
pub(super) struct PreviewLanded {
    pub(super) chunks: Vec<([i32; 2], OutlineMesh)>,
    pub(super) empty: Option<EmptyStretch>,
    pub(super) touched: usize,
    pub(super) cut_ms: f64,
    pub(super) lay_ms: f64,
}

type PreviewSlot = Arc<Mutex<Option<PreviewLanded>>>;

// The hover's parcel preview (round F8): the key it was cut for, the lines the Block click
// writes and the copies their cut reads.
struct HoverPreview {
    key: u64,
    lines: Vec<(LineValue, Vec<Point>)>,
    plan: Arc<RestPlan>,
}

/// The bridge's zoning drag and its live preview. Main thread only; not simulation state, never
/// saved.
#[derive(Default)]
pub(super) struct PaintBridge {
    drag: ZoningDrag,
    // the preview job in flight, if any: the drag's, or with no drag the hover's
    job: Option<PreviewSlot>,
    // the drag's (or the hover's) lines changed since the last job started
    wanted: bool,
    // the hover's parcel preview, `None` for none (round F8)
    hover_preview: Option<HoverPreview>,
    // previews cut since the node was made (round X1's idle tests count them)
    pub(super) previews: u64,
    // the hover's last answer drawn: a hash of its lines, looks and words, `None` for none
    hover_drawn: Option<u64>,
    // hover questions answered (not busy), and meshes laid for them
    hover_asks: u64,
    hover_meshes: u64,
}

impl PaintBridge {
    // Drops the preview: the job in flight lands for nothing.
    fn drop_preview(&mut self) {
        self.job = None;
        self.wanted = false;
    }

    // Ends the hover's parcel preview; with no drag its job in flight lands for nothing.
    fn end_hover_preview(&mut self) {
        self.hover_preview = None;
        if !self.drag.is_active() {
            self.drop_preview();
        }
    }

    // Whether a preview is in flight or waiting for one.
    pub(super) fn pending(&self) -> bool {
        self.job.is_some() || self.wanted
    }

    // Whether a drag is in progress: a landed preview is then the drag's, else the hover's.
    pub(super) fn drag_active(&self) -> bool {
        self.drag.is_active()
    }

    // The drag's status line as the last landed preview left it (`ZoningDrag::status`): what
    // `paint_preview`'s ready answer carries, so the words follow a preview that lands while
    // the pointer is still. `O(1)` beside the words' own.
    pub(super) fn drag_status(&self) -> String {
        self.drag.status()
    }

    // Starts the cut of the drag's lines (with no drag, the hover's) on the background pool when
    // none is in flight and the lines changed since the last started; `queries` gives the
    // published ground to lay on.
    fn start_preview(&mut self, queries: &crate::nodes::sim::core::FrameQueries) {
        if self.job.is_some() || !self.wanted || queries.surface.is_none() {
            return;
        }
        // the hover's cut marks the parcels its click adds or changes (round F8)
        let hover = !self.drag.is_active();
        let source = if !hover {
            (self.drag.plan())
                .map(|plan| (plan, self.drag.lines().to_vec(), self.drag.stretch_blocks()))
        } else {
            (self.hover_preview.as_ref())
                .map(|h| (Arc::clone(&h.plan), h.lines.clone(), Vec::new()))
        };
        let Some((plan, lines, keys)) = source else {
            self.wanted = false;
            return;
        };
        self.wanted = false;
        self.previews += 1;
        let queries = queries.clone();
        let landed: PreviewSlot = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&landed);
        crate::thread_pools::spawn(move || {
            // a newer gesture, the release or a cancel dropped the handle: nothing to draw
            let dropped = |slot: &PreviewSlot| Arc::strong_count(slot) == 1;
            if dropped(&slot) {
                return;
            }
            let start = Instant::now();
            let cut = if hover {
                plan.cut_hover(&lines)
            } else {
                plan.cut(&lines)
            };
            let cut_ms = start.elapsed().as_secs_f64() * 1000.0;
            if dropped(&slot) {
                return;
            }
            let start = Instant::now();
            let touched = cut.entries.len();
            let empty = preview_empty(&lines, &keys, &cut.entries);
            let chunks: Vec<([i32; 2], OutlineMesh)> = (cut.chunks.into_iter())
                .map(|chunk| (chunk.chunk, chunk.lay(&queries, OUTLINE_LIFT_M)))
                .collect();
            let landed = PreviewLanded {
                chunks,
                empty,
                touched,
                cut_ms,
                lay_ms: start.elapsed().as_secs_f64() * 1000.0,
            };
            *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(landed);
        });
        self.job = Some(landed);
    }

    // The landed preview, once (and the next cut started when the lines moved on meanwhile).
    pub(super) fn take_preview(
        &mut self,
        queries: &crate::nodes::sim::core::FrameQueries,
    ) -> Option<PreviewLanded> {
        let landed = (self.job.as_ref())
            .and_then(|slot| slot.lock().unwrap_or_else(PoisonError::into_inner).take());
        if landed.is_some() {
            self.job = None;
        }
        self.start_preview(queries);
        // a result the lines moved on from is not drawn: the newer cut follows
        let landed = landed.filter(|_| !self.wanted && self.job.is_none());
        if let Some(landed) = &landed {
            self.drag.landed(landed.empty);
        }
        landed
    }

    // The drag's answer: `active`, `control` (0 Street, 1 Block), `length_m` (the stretch along
    // the run), `least_m` (the chosen value's least stretch, 0 for erase and keep empty),
    // `long_enough` (the release would write), `lines` (how many), `reason` (the press's or the
    // release's words, empty for none), `status` (the drag's status line,
    // `words::drag_status`), `pending` (a preview in flight or waiting), `snaps` (the stretch's
    // ends on a snap place) and the stretch's curb lines with the snaps' marks laid on the
    // published ground as the outlines' triangle list (`curb`: `vertices`, `uv`, `uv2`,
    // `custom0`, `indices`; looks 3, or 16 while too short, and 15).
    fn answer(&self, queries: &crate::nodes::sim::core::FrameQueries) -> VarDictionary {
        let mut result = VarDictionary::new();
        result.set("busy", false);
        result.set("active", self.drag.is_active());
        result.set(
            "control",
            match self.drag.control() {
                Some(DragControl::Block) => 1i64,
                _ => 0,
            },
        );
        result.set("length_m", self.drag.length() as f64 / 1000.0);
        result.set("least_m", self.drag.least() as f64 / 1000.0);
        result.set("long_enough", self.drag.long_enough());
        result.set("lines", self.drag.lines().len() as i64);
        result.set("reason", self.drag.reason().unwrap_or_default());
        result.set("status", GString::from(self.drag.status().as_str()));
        result.set("pending", self.pending());
        let marks = self.drag.marks();
        result.set("snaps", marks.len() as i64);
        // a stretch too short for a parcel of its land use is drawn hollow (round V1)
        let stretch = if self.drag.long_enough() {
            OutlineLook::Stretch
        } else {
            OutlineLook::StretchShort
        };
        let lines: Vec<(&[Point], OutlineLook)> = (self.drag.lines().iter())
            .map(|(_, l)| (l.as_slice(), stretch))
            .chain(marks.iter().map(|m| (m.as_slice(), OutlineLook::Snap)))
            .collect();
        let mesh = paint_mask::curb_mesh(&lines, queries, OUTLINE_LIFT_M);
        let mut curb = VarDictionary::new();
        set_mesh(&mut curb, &mesh);
        result.set("curb", curb);
        result
    }
}

#[godot_api(secondary)]
impl SimulationNode {
    /// Presses the zoning tool at the world point `at` (`x`, `z` metres) and returns the drag's
    /// answer (`PaintBridge::answer`: `active`, `control`, `length_m`, `least_m`, `long_enough`,
    /// `lines`, `reason`, `pending`, `curb`, and `hover_kept`: the press took the hover's parcel
    /// preview over, round F8); a drag in progress is dropped first. `control`: 0
    /// Street (the drag along the street side nearest the press, and the recolouring click), 1
    /// Block (the press's block, every side but those kept empty); `value`: 0 erase, 1 to 9 the
    /// land uses, 10 keep empty. An unknown control or value, a point that is not finite, a press with no street within 50 m or a Block press in
    /// no block begins nothing: an inactive answer. Waits for the core and holds it only to pick
    /// the run or block and copy what the drag reads; the rest runs after it is released. A
    /// Block press whose lines, value and book stamp are the hover's parcel preview's keeps that
    /// preview, landed or in flight, and cuts nothing (`paint::takes_over`); any other press
    /// drops it.
    #[func]
    pub fn paint_begin(&mut self, control: i32, value: i32, at: Vector2) -> VarDictionary {
        let hover = self.paint.hover_preview.take();
        self.paint.drag.cancel();
        let queries = self.frame_queries();
        let control = match control {
            0 => Some(DragControl::Street),
            1 => Some(DragControl::Block),
            _ => None,
        };
        let value = u8::try_from(value).ok().and_then(LineValue::from_code);
        let (Some(control), Some(value), Some(at)) = (control, value, point_mm(at)) else {
            self.paint.drop_preview();
            return self.paint.answer(&queries);
        };
        let (press, stamp) = {
            let mut core = CoreGuard::new(
                Self::wait_for_shared_core(&self.core_turnstile, &self.core),
                &self.snapshot,
            );
            let press = ZoningDrag::press(&mut core, control, value, at);
            (press, preview_stamp(&core.parcels))
        };
        let mut kept = false;
        match press {
            Some(press) => {
                self.paint.drag.begin(press);
                let lines = self.paint.drag.lines();
                kept = takes_over(hover.map(|h| h.key), lines, stamp);
                let wanted = !lines.is_empty();
                if !kept {
                    self.paint.drop_preview();
                    self.paint.wanted = wanted;
                }
                self.paint.start_preview(&queries);
            }
            None => {
                self.paint.drop_preview();
                self.paint.drag.refuse(match control {
                    DragControl::Street => words::NO_STREET,
                    DragControl::Block => words::NOT_IN_BLOCK,
                });
            }
        }
        self.paint.hover_drawn = None;
        let mut answer = self.paint.answer(&queries);
        answer.set("hover_kept", kept);
        answer
    }

    /// Moves the drag's cursor to `at` (`x`, `z` metres) and returns its answer, as
    /// `paint_begin` does: the stretch ends there (put on the run at its nearest point, each end
    /// snapped within 3 m), the Block control stays as pressed. A move whose lines changed
    /// starts the preview's cut when none is in flight. Never takes the core.
    #[func]
    pub fn paint_move(&mut self, at: Vector2) -> VarDictionary {
        let queries = self.frame_queries();
        if let Some(at) = point_mm(at)
            && self.paint.drag.move_to(at)
        {
            self.paint.wanted = true;
            self.paint.start_preview(&queries);
        }
        self.paint.answer(&queries)
    }

    /// Releases the drag at `at` (`x`, `z` metres): a release within 1 m of the press is a click
    /// (the Street control's recolouring), else the stretch's line or the Block press's lines as
    /// one step of the game's undo history. Returns `written` (the lines the step wrote, 0 for
    /// none), `click` and `reason` (why nothing was written, empty when there is nothing to
    /// say). Without a drag, or for a point that is not finite, nothing is written and the core is
    /// not taken. The preview is dropped. Waits for the core.
    #[func]
    pub fn paint_commit(&mut self, at: Vector2) -> VarDictionary {
        self.paint.drop_preview();
        let mut result = VarDictionary::new();
        let outcome = match point_mm(at) {
            Some(at) if self.paint.drag.is_active() => {
                let mut core = CoreGuard::new(
                    Self::wait_for_shared_core(&self.core_turnstile, &self.core),
                    &self.snapshot,
                );
                self.paint.drag.commit(&mut core, at)
            }
            _ => {
                self.paint.drag.cancel();
                Committed {
                    written: 0,
                    click: false,
                    reason: None,
                }
            }
        };
        let (line, parcels) = self.paint.drag.said();
        result.set("written", outcome.written as i64);
        result.set("click", outcome.click);
        result.set("reason", outcome.reason.unwrap_or_default());
        result.set("line", GString::from(line));
        result.set("parcels", parcels as i64);
        result
    }

    /// The zoning tool's hover at the world point `at` (`x`, `z` metres) with no drag in progress
    /// (round F4, `docs/parcels.md` 20.6): what a press of `control` (0 Street, 1 Block) with
    /// `value` (as `paint_begin`'s) there would take, by the press's own pick, and the parcel
    /// under it (round F7: the Block control's lines are its click's, which hang on the value).
    /// Takes the core only when it is free: `busy` true while it is held or a road commit's job
    /// holds the book, and the tool asks again on the next frame. Else `busy` false, `ms` (the time the core was held) and
    /// `changed`: false when the answer is the last one drawn (nothing else is given then, and
    /// nothing is laid); true with `found` (a press here takes a run or a block), `parcel` (a
    /// parcel lies under the pointer), `status` (the words: the parcel's land use and "built" or
    /// "free", or why a press takes nothing; `words::hover_status`) and `curb` (the run's curb or
    /// the block's lines and the parcel's outline in look 4, as `paint_begin`'s `curb`). An
    /// unknown control or value, or a point that is not finite, answers `changed` with nothing
    /// found. `O(c log B + k n)` under the core for the pick and the parcel's lookup (`Hover::at`).
    ///
    /// The parcels the click gives (round F8): with the Block control and lines to write, the
    /// hover's parcel preview is cut on the background pool when its key changed
    /// (`paint::ask_preview`: the copies under the core, as a Block press makes them; one cut in
    /// flight, as the drag's), polled through [`Self::paint_preview`]; with no lines it ends.
    /// Every answer that is not busy gives `previewing` (the hover has a parcel preview, landed or
    /// not) and `pending` (its cut in flight or waiting).
    #[func]
    pub fn paint_hover(&mut self, control: i32, value: i32, at: Vector2) -> VarDictionary {
        let mut result = VarDictionary::new();
        let control = match control {
            0 => Some(DragControl::Street),
            1 => Some(DragControl::Block),
            _ => None,
        };
        let value = u8::try_from(value).ok().and_then(LineValue::from_code);
        let standing = self.paint.hover_preview.as_ref().map(|h| h.key);
        let start = Instant::now();
        let (asked, preview) = match (control, value, point_mm(at)) {
            (Some(control), Some(value), Some(at)) => {
                let Some(core) = self.try_lock_core() else {
                    result.set("busy", true);
                    return result;
                };
                if core.parcels.in_job() {
                    result.set("busy", true);
                    return result;
                }
                let hover = Hover::at(&core.parcels, control, value, at);
                let status = hover.status(&core, control);
                let preview = ask_preview(&hover, value, &core.parcels, standing);
                (Some((hover, status)), preview)
            }
            _ => (None, PreviewAsk::End),
        };
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        match preview {
            PreviewAsk::Keep => {}
            PreviewAsk::End => self.paint.end_hover_preview(),
            PreviewAsk::Cut { key, lines, copy } => {
                // indexed off the core, as a press's copy is (`ZoningDrag::begin`)
                self.paint.hover_preview = Some(HoverPreview {
                    key,
                    lines,
                    plan: Arc::new((*copy).index()),
                });
                // a cut in flight lands first and is passed over: one in flight at a time
                self.paint.wanted = true;
                let queries = self.frame_queries();
                self.paint.start_preview(&queries);
            }
        }
        result.set("previewing", self.paint.hover_preview.is_some());
        result.set("pending", self.paint.pending());
        self.paint.hover_asks += 1;
        let (lines, status, found, parcel) = match &asked {
            Some((hover, status)) => (
                hover.lines(),
                status.clone(),
                hover.found(),
                hover.parcel.is_some(),
            ),
            None => (Vec::new(), String::new(), false, false),
        };
        let mut h = foldhash::fast::FixedState::with_seed(0x484f_5645_525f_4634).build_hasher();
        for (points, look) in &lines {
            points.hash(&mut h);
            h.write_u8(look.number());
        }
        status.hash(&mut h);
        let key = h.finish();
        result.set("busy", false);
        result.set("ms", ms);
        let changed = self.paint.hover_drawn != Some(key);
        result.set("changed", changed);
        if !changed {
            return result;
        }
        self.paint.hover_drawn = Some(key);
        self.paint.hover_meshes += 1;
        let queries = self.frame_queries();
        let lines: Vec<(&[Point], OutlineLook)> =
            lines.iter().map(|(p, look)| (p.as_slice(), *look)).collect();
        let mesh = paint_mask::curb_mesh(&lines, &queries, OUTLINE_LIFT_M);
        let mut curb = VarDictionary::new();
        set_mesh(&mut curb, &mesh);
        result.set("found", found);
        result.set("parcel", parcel);
        result.set("status", GString::from(status.as_str()));
        result.set("curb", curb);
        result
    }

    /// Forgets the hover's last answer, so the next `paint_hover` is drawn whatever it holds:
    /// the tool calls it when it hides the hover (a press, the tool's end). Never takes the core.
    /// The hover's parcel preview stays: a press may take it over (`paint_begin`).
    #[func]
    pub fn paint_hover_clear(&mut self) {
        self.paint.hover_drawn = None;
    }

    /// Ends the hover's parcel preview (round F8): the tool calls it when the hover clears (the
    /// pointer over the interface or off the ground, the tool, control or value changed) and its
    /// cut in flight lands for nothing; the next hover with lines cuts again. A drag in progress
    /// keeps its own preview. Never takes the core; `O(1)`.
    #[func]
    pub fn paint_hover_preview_end(&mut self) {
        self.paint.end_hover_preview();
    }

    /// The hover's counters since the node was made: `[questions answered, meshes laid]` (the
    /// idle and cost tests' count). `O(1)`.
    #[func]
    pub fn get_paint_hover_counts(&self) -> PackedInt64Array {
        PackedInt64Array::from(&[self.paint.hover_asks as i64, self.paint.hover_meshes as i64][..])
    }

    /// Ends the drag in progress without an edit and drops its preview (and the hover's, round
    /// F8). Never takes the core.
    #[func]
    pub fn paint_cancel(&mut self) {
        self.paint.hover_preview = None;
        self.paint.drop_preview();
        self.paint.drag.cancel();
    }

    /// Why the zoned free parcel under the world point `at` (`x`, `z` metres) stays empty (round
    /// X1, `docs/parcels.md` 19.27), for the paint tool's controls once the pointer rests: `found`
    /// (a zoned free parcel lies there), `key` (its free key, as `query lots` names it), `refusal`
    /// (its lot verdict as `query lots` gives it: its first candidate's refusal, empty when a
    /// building of its land use can take it), `reason` (the player's words for it, empty for
    /// none) and `ms` (the time the core was held). Waits for the core: the parcel's lookup and
    /// one placement per candidate asset of its land use. Once per rest, never per frame.
    #[func]
    pub fn paint_refusal_at(&mut self, at: Vector2) -> VarDictionary {
        let mut result = VarDictionary::new();
        let start = Instant::now();
        let empty = point_mm(at).and_then(|at| {
            let mut core = CoreGuard::new(
                Self::wait_for_shared_core(&self.core_turnstile, &self.core),
                &self.snapshot,
            );
            core.empty_parcel_at(at)
        });
        let refusal = (empty.as_ref()).and_then(|e| e.refusal.clone()).unwrap_or_default();
        let reason = if refusal.is_empty() {
            String::new()
        } else {
            crate::nodes::sim::paint::refusal_line(&refusal)
        };
        result.set("found", empty.is_some());
        result.set("key", empty.map_or(0, |e| e.key as i64));
        result.set("refusal", GString::from(refusal.as_str()));
        result.set("reason", GString::from(reason.as_str()));
        result.set("ms", start.elapsed().as_secs_f64() * 1000.0);
        result
    }

    /// The zoning tool's values in the order of its tiles (round F4: the nine land uses by id,
    /// keep empty, erase; `words::TOOL_VALUES`; no park), each a Dictionary: `code` (the
    /// bridge's value code: 0 erase, 1 to 9 the land uses, 10 keep empty), `name`, `color`,
    /// `icon` (a HUD icon name), `tooltip` (one line, `words::value_tooltip`), `zones` (true for
    /// the land uses) and `stocked` (false for a land use whose zoning profile no enabled pack has
    /// a building for, which the palette greys as it greys such a profile today; it stays
    /// zonable). A land use's name and colour are its zoning profile's. `O(values + profiles)`.
    #[func]
    pub fn paint_values(&self) -> VarArray {
        let core = self.lock_core();
        let mut values = VarArray::new();
        for value in TOOL_VALUES {
            let (stocked, icon) = match value {
                LineValue::Erase => (true, "erase"),
                LineValue::KeepEmpty => (true, "free_lots"),
                LineValue::Land(land_use) => land_use_entry(&core, land_use),
            };
            let [r, g, b] = paint_colour(&core, value);
            let name = words::value_name(&core, value);
            let mut entry = VarDictionary::new();
            entry.set("code", i64::from(value.code()));
            entry.set("name", GString::from(name.as_str()));
            entry.set("icon", GString::from(icon));
            let tooltip = words::value_tooltip(value, stocked);
            entry.set("tooltip", GString::from(tooltip.as_str()));
            entry.set("color", Color::from_rgb(r, g, b));
            entry.set("zones", value.land_use().is_some());
            entry.set("stocked", stocked);
            values.push(&entry.to_variant());
        }
        values
    }

    /// The zoning tool's own tile in the Zoning palette: `name` and `tooltip`
    /// (`words::TOOL_TILE`). `O(1)`.
    #[func]
    pub fn paint_tool_tile(&self) -> VarDictionary {
        let mut tile = VarDictionary::new();
        tile.set("name", words::TOOL_TILE.0);
        tile.set("tooltip", words::TOOL_TILE.1);
        tile
    }

    /// The zoning tool's two control tiles in the bridge's control codes (0 Street, 1 Block),
    /// each a Dictionary: `code`, `icon`, `name` and `tooltip` (what a drag and a click do;
    /// `words::CONTROL_TILES`). `O(1)`.
    #[func]
    pub fn paint_control_tiles(&self) -> VarArray {
        let mut tiles = VarArray::new();
        for (code, (icon, name, tooltip)) in CONTROL_TILES.iter().enumerate() {
            let mut entry = VarDictionary::new();
            entry.set("code", code as i64);
            entry.set("icon", *icon);
            entry.set("name", *name);
            entry.set("tooltip", *tooltip);
            tiles.push(&entry.to_variant());
        }
        tiles
    }
}

// The colours of the two values that zone nothing, sRGB.
const ERASE_COLOUR: [f32; 3] = [0.86, 0.3, 0.27];
const KEEP_EMPTY_COLOUR: [f32; 3] = [0.55, 0.55, 0.6];

/// A line value's colour, sRGB: the one definition that the zoning tool's values read
/// (`paint_values`: the tiles, and the drawing's stretch, curb bands and the parcels' fills,
/// round V1). A land use's is its zoning profile's, keep empty's when no profile is loaded for
/// it. `O(1)` lookups.
pub(super) fn paint_colour(core: &SimCore, value: LineValue) -> [f32; 3] {
    match value {
        LineValue::Erase => ERASE_COLOUR,
        LineValue::KeepEmpty => KEEP_EMPTY_COLOUR,
        LineValue::Land(land_use) => words::land_use_profile(core, land_use)
            .map_or(KEEP_EMPTY_COLOUR, |profile| {
                profile.ui_color_rgb.map(|c| f32::from(c) / 255.0)
            }),
    }
}

// A land use's stock and icon: the stock from the zoning profile of its zone type and density,
// the icon the palette's for that zone type and density.
fn land_use_entry(core: &SimCore, land_use: LandUse) -> (bool, &'static str) {
    let icon = LAND_USE_ICONS[usize::from(land_use.id() - 1)];
    (words::land_use_stocked(core, land_use), icon)
}

// The palette's icon of each land use, by id: the zone type's, with its density's silhouette
// above low density (`zoning_panel.gd`'s rule).
const LAND_USE_ICONS: [&str; 9] = [
    "residential",
    "residential_medium",
    "residential_high",
    "commercial",
    "commercial_medium",
    "commercial_high",
    "industrial",
    "industrial_medium",
    "industrial_high",
];

// A world point in millimetres from Godot's `(x, z)` in metres, rounded as the block maker
// rounds; `None` when not finite.
fn point_mm(at: Vector2) -> Option<Point> {
    let mm = |m: f32| {
        f64::from(m)
            .is_finite()
            .then(|| (f64::from(m) * 1000.0).round() as i64)
    };
    Some([mm(at.x)?, mm(at.y)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_are_checked() {
        assert_eq!(point_mm(Vector2::new(1.5, -0.0004)), Some([1_500, 0]));
        assert_eq!(point_mm(Vector2::new(f32::NAN, 0.0)), None);
    }
}
