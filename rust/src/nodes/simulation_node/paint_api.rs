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

use super::parcel_draw_api::{OUTLINE_LIFT_M, set_mesh};
use super::*;
use crate::nodes::sim::paint::{Committed, DragControl, PARK_REFUSED, ZoningDrag};
use crate::nodes::sim::render::paint_mask::{self, OutlineMesh};
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::paint::{PAINT_VALUES, Paint};
use crate::simulation::parcels::types::Point;
use crate::simulation::zoning::profiles::ZoneProfileRuntime;
use std::sync::PoisonError;

/// A drag's preview as the background pool cut and laid it: the chunks' outline meshes, the
/// blocks touched, and the milliseconds of the cut and the laying.
pub(super) struct PreviewLanded {
    pub(super) chunks: Vec<([i32; 2], OutlineMesh)>,
    pub(super) touched: usize,
    pub(super) cut_ms: f64,
    pub(super) lay_ms: f64,
}

type PreviewSlot = Arc<Mutex<Option<PreviewLanded>>>;

/// The bridge's zoning drag and its live preview. Main thread only; not simulation state, never
/// saved.
#[derive(Default)]
pub(super) struct PaintBridge {
    drag: ZoningDrag,
    // the preview job in flight, if any
    job: Option<PreviewSlot>,
    // the drag's lines changed since the last job started
    wanted: bool,
    // previews cut since the node was made (round X1's idle tests count them)
    pub(super) previews: u64,
}

impl PaintBridge {
    // Drops the preview: the job in flight lands for nothing.
    fn drop_preview(&mut self) {
        self.job = None;
        self.wanted = false;
    }

    // Whether a preview is in flight or waiting for one.
    pub(super) fn pending(&self) -> bool {
        self.job.is_some() || self.wanted
    }

    // Starts the cut of the drag's lines on the background pool when none is in flight and the
    // lines changed since the last started; `queries` gives the published ground to lay on.
    fn start_preview(&mut self, queries: &crate::nodes::sim::core::FrameQueries) {
        if self.job.is_some() || !self.wanted || queries.surface.is_none() {
            return;
        }
        let Some(plan) = self.drag.plan() else {
            self.wanted = false;
            return;
        };
        self.wanted = false;
        self.previews += 1;
        let lines = self.drag.lines().to_vec();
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
            let cut = plan.cut(&lines);
            let cut_ms = start.elapsed().as_secs_f64() * 1000.0;
            if dropped(&slot) {
                return;
            }
            let start = Instant::now();
            let touched = cut.entries.len();
            let chunks: Vec<([i32; 2], OutlineMesh)> = (cut.chunks.into_iter())
                .map(|chunk| (chunk.chunk, chunk.lay(&queries, OUTLINE_LIFT_M)))
                .collect();
            let landed = PreviewLanded {
                chunks,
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
        landed.filter(|_| !self.wanted && self.job.is_none())
    }

    // The drag's answer: `active`, `control` (0 Street, 1 Block), `length_m` (the stretch along
    // the run), `least_m` (the chosen value's least stretch, 0 for erase and keep empty),
    // `long_enough` (the release would write), `lines` (how many), `reason` (the press's or the
    // release's words, empty for none), `pending` (a preview in flight or waiting) and the
    // stretch's curb lines laid on the published ground as the outlines' triangle list
    // (`curb`: `vertices`, `uv`, `uv2`, `custom0`, `indices`; look 3).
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
        result.set("pending", self.pending());
        let lines: Vec<&[Point]> = self.drag.lines().iter().map(|(_, l)| l.as_slice()).collect();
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
    /// `lines`, `reason`, `pending`, `curb`); a drag in progress is dropped first. `control`: 0
    /// Street (the drag along the street side nearest the press, and the recolouring click), 1
    /// Block (the press's block, every side but those kept empty); `value`: 0 erase, 1 to 9 the
    /// land uses, 10 keep empty; 11 (park) is refused with its reason. An unknown control or
    /// value, a point that is not finite, a press with no street within 50 m or a Block press in
    /// no block begins nothing: an inactive answer. Waits for the core and holds it only to pick
    /// the run or block and copy what the drag reads; the rest runs after it is released.
    #[func]
    pub fn paint_begin(&mut self, control: i32, value: i32, at: Vector2) -> VarDictionary {
        self.paint.drop_preview();
        self.paint.drag.cancel();
        let queries = self.frame_queries();
        let control = match control {
            0 => Some(DragControl::Street),
            1 => Some(DragControl::Block),
            _ => None,
        };
        if value == i32::from(Paint::Park.code()) {
            self.paint.drag.refuse(PARK_REFUSED);
            return self.paint.answer(&queries);
        }
        let value = u8::try_from(value).ok().and_then(LineValue::from_code);
        let (Some(control), Some(value), Some(at)) = (control, value, point_mm(at)) else {
            return self.paint.answer(&queries);
        };
        let press = {
            let mut core = CoreGuard::new(
                Self::wait_for_shared_core(&self.core_turnstile, &self.core),
                &self.snapshot,
            );
            ZoningDrag::press(&mut core, control, value, at)
        };
        if let Some(press) = press {
            self.paint.drag.begin(press);
            self.paint.wanted = !self.paint.drag.lines().is_empty();
            self.paint.start_preview(&queries);
        }
        self.paint.answer(&queries)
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
        result.set("written", outcome.written as i64);
        result.set("click", outcome.click);
        result.set("reason", outcome.reason.unwrap_or_default());
        result
    }

    /// Ends the drag in progress without an edit and drops its preview. Never takes the core.
    #[func]
    pub fn paint_cancel(&mut self) {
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

    /// The twelve paint values in code order, each a Dictionary: `code` (0 to 11), `name`,
    /// `color`, `icon` (a HUD icon name), `zones` (true for the nine land uses) and `stocked` (false for a land use whose
    /// zoning profile no enabled pack has a building for, which the palette greys as it greys
    /// such a profile today; it stays paintable). A land use's name and colour are its zoning
    /// profile's. `O(values + profiles)`.
    #[func]
    pub fn paint_values(&self) -> VarArray {
        let core = self.lock_core();
        let mut values = VarArray::new();
        for code in 0..PAINT_VALUES as u8 {
            let Some(paint) = Paint::from_code(code) else {
                continue;
            };
            let (name, stocked, icon) = match paint {
                Paint::None => ("Erase".to_owned(), true, "erase"),
                Paint::KeepEmpty => ("Keep empty".to_owned(), true, "free_lots"),
                Paint::Park => ("Park".to_owned(), true, "parks"),
                Paint::Land(land_use) => land_use_entry(&core, land_use),
            };
            let [r, g, b] = paint_colour(&core, paint);
            let color = Color::from_rgb(r, g, b);
            let mut entry = VarDictionary::new();
            entry.set("code", i64::from(code));
            entry.set("name", GString::from(name.as_str()));
            entry.set("icon", GString::from(icon));
            entry.set("color", color);
            entry.set("zones", paint.land_use().is_some());
            entry.set("stocked", stocked);
            values.push(&entry.to_variant());
        }
        values
    }
}

// The colours of the three values that zone nothing, sRGB.
const ERASE_COLOUR: [f32; 3] = [0.92, 0.92, 0.92];
const KEEP_EMPTY_COLOUR: [f32; 3] = [0.55, 0.55, 0.6];
const PARK_COLOUR: [f32; 3] = [0.3, 0.68, 0.32];

/// A paint value's colour, sRGB: the one definition that the paint tool's palette
/// (`paint_values`) and the ground's tint (`get_parcel_paint_palette`, round T2) both read. A land
/// use's is its zoning profile's, keep empty's when no profile is loaded for it. `O(1)` lookups.
pub(super) fn paint_colour(core: &SimCore, paint: Paint) -> [f32; 3] {
    match paint {
        Paint::None => ERASE_COLOUR,
        Paint::KeepEmpty => KEEP_EMPTY_COLOUR,
        Paint::Park => PARK_COLOUR,
        Paint::Land(land_use) => land_use_profile(core, land_use)
            .map_or(KEEP_EMPTY_COLOUR, |profile| {
                profile.ui_color_rgb.map(|c| f32::from(c) / 255.0)
            }),
    }
}

// The zoning profile of a land use's zone type and density, when one is loaded.
fn land_use_profile(core: &SimCore, land_use: LandUse) -> Option<&ZoneProfileRuntime> {
    let (zone, density) = land_use.zoning();
    (core
        .zoning
        .profiles
        .runtime_id_for_zone_density(zone, density))
    .and_then(|id| core.zoning.profiles.profile_by_runtime_id(id))
}

// A land use's name, stock and icon: the first two from the zoning profile of its zone type and
// density, the icon the palette's for that zone type and density.
fn land_use_entry(core: &SimCore, land_use: LandUse) -> (String, bool, &'static str) {
    let icon = LAND_USE_ICONS[usize::from(land_use.id() - 1)];
    let Some(profile) = land_use_profile(core, land_use) else {
        return (format!("{land_use:?}"), false, icon);
    };
    let stocked = core
        .stocked_zone_profiles
        .binary_search(&profile.runtime_id)
        .is_ok();
    (profile.display_name.clone(), stocked, icon)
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
