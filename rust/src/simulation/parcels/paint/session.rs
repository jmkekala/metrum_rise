// SPDX-License-Identifier: GPL-3.0-or-later

//! The paint tool's session (`docs/parcels.md` section 2): one gesture at a time, its preview,
//! its commit as one undo step, and the undo and redo of whole gestures.
//!
//! A gesture is begun at a press, moved with the cursor, and committed at the release or
//! cancelled (escape, right-click, a change of tool or setting, a release over the interface:
//! the bridge decides which events cancel; the session only applies no edit). The preview is
//! the list of texel changes the commit applies, made by the same code: the brush fed sample by
//! sample ([`Brush`]), block fill at the press ([`fill_changes`]), the stroke from the press to
//! the cursor ([`Stroke`]). The commit journals what it overwrote, so undo and redo restore the
//! raster byte for byte. Nothing here knows Godot.

use super::super::blocks::RoadBlock;
use super::super::types::Point;
use super::brush::Brush;
use super::change::TexelChange;
use super::fill::fill_changes;
use super::raster::PaintRaster;
use super::roads::RoadLand;
use super::scan::ScanScratch;
use super::stroke::Stroke;
use super::value::Paint;

/// The gesture a press begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintTool {
    /// The brush of this radius in millimetres (held to 5 to 100 m).
    Brush {
        /// The disc's radius.
        radius: i64,
    },
    /// Block fill: the press is the click.
    Fill,
    /// The stroke along a road side.
    Stroke,
}

// The gesture in progress. The brush's state lives in the session's own brush, whose buffers
// are kept between gestures.
#[derive(Clone, Debug)]
enum Active {
    Brush,
    Fill,
    // `None`: pressed in no block, or in a block without a street edge
    Stroke(Option<Stroke>),
}

/// The paint tool's state between Godot events: the gesture in progress and the undo history.
#[derive(Clone, Debug)]
pub struct PaintSession {
    active: Option<Active>,
    brush: Brush,
    // the preview of a fill or a stroke
    changes: Vec<TexelChange>,
    scan: ScanScratch,
    // each step: the texels a commit wrote, with the values it overwrote
    undo: Vec<Vec<TexelChange>>,
    redo: Vec<Vec<TexelChange>>,
}

impl Default for PaintSession {
    fn default() -> PaintSession {
        PaintSession::new()
    }
}

impl PaintSession {
    /// A session with no gesture and no history.
    pub fn new() -> PaintSession {
        PaintSession {
            active: None,
            brush: Brush::new(0, Paint::None),
            changes: Vec::new(),
            scan: ScanScratch::default(),
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    /// Begins a gesture of `tool` painting `value` at the world point `at`; a gesture in
    /// progress is cancelled first. `roads` is road land (the brush's); `blocks` are the blocks
    /// near `at` (the block store's entries of its chunk; fill and stroke). The raster must
    /// stay as it is until the gesture is committed or cancelled.
    pub fn begin(
        &mut self,
        raster: &PaintRaster,
        roads: &mut dyn RoadLand,
        blocks: &[&RoadBlock],
        tool: PaintTool,
        value: Paint,
        at: Point,
    ) {
        self.cancel();
        self.active = Some(match tool {
            PaintTool::Brush { radius } => {
                self.brush.reset(radius, value);
                self.brush.extend(raster, roads, at);
                Active::Brush
            }
            PaintTool::Fill => {
                fill_changes(raster, blocks, at, value, &mut self.scan, &mut self.changes);
                Active::Fill
            }
            PaintTool::Stroke => {
                let stroke = Stroke::begin(blocks, at, value);
                if let Some(s) = &stroke {
                    s.changes(raster, at, &mut self.scan, &mut self.changes);
                }
                Active::Stroke(stroke)
            }
        });
    }

    /// Moves the gesture's cursor to the world point `at`: the brush stamps the way there, the
    /// stroke's stretch ends there, block fill stays as clicked. Nothing without a gesture.
    pub fn move_to(&mut self, raster: &PaintRaster, roads: &mut dyn RoadLand, at: Point) {
        match &self.active {
            Some(Active::Brush) => self.brush.extend(raster, roads, at),
            Some(Active::Stroke(Some(s))) => {
                s.changes(raster, at, &mut self.scan, &mut self.changes)
            }
            _ => {}
        }
    }

    /// Whether a gesture is in progress.
    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    /// The changes the gesture in progress would commit, as the commit will apply them; empty
    /// without a gesture.
    pub fn preview(&self) -> &[TexelChange] {
        match self.active {
            Some(Active::Brush) => self.brush.changes(),
            Some(_) => &self.changes,
            None => &[],
        }
    }

    /// Ends the gesture in progress without an edit.
    pub fn cancel(&mut self) {
        self.active = None;
        self.changes.clear();
    }

    /// Applies the gesture's preview to `raster` as one undo step and ends the gesture; returns
    /// the count of texels written. A gesture that changes nothing makes no step. A step clears
    /// the redo history. `O(changes x log chunks)`.
    pub fn commit(&mut self, raster: &mut PaintRaster) -> usize {
        let mut step = Vec::with_capacity(self.preview().len());
        for change in self.preview() {
            // the value overwritten is read again, so undo restores what was there
            if let Some(old) = raster.set(change.texel, change.new) {
                step.push(TexelChange { old, ..*change });
            }
        }
        self.cancel();
        let written = step.len();
        if written > 0 {
            self.undo.push(step);
            self.redo.clear();
        }
        written
    }

    /// The step the last commit, undo or redo left at the top of the undo history: the texels
    /// it wrote with the values it overwrote, in the order written.
    pub fn last_step(&self) -> Option<&[TexelChange]> {
        self.undo.last().map(Vec::as_slice)
    }

    /// Steps that [`undo`](PaintSession::undo) can take back, and that
    /// [`redo`](PaintSession::redo) can apply again.
    pub fn history(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }

    /// Takes back the last step: writes the overwritten values in reverse order. Cancels a
    /// gesture in progress. Whether there was a step. `O(step x log chunks)`.
    pub fn undo(&mut self, raster: &mut PaintRaster) -> bool {
        self.cancel();
        let Some(step) = self.undo.pop() else {
            return false;
        };
        for change in step.iter().rev() {
            raster.set(change.texel, change.old);
        }
        self.redo.push(step);
        true
    }

    /// Applies the last step taken back again. Cancels a gesture in progress. Whether there was
    /// a step. `O(step x log chunks)`.
    pub fn redo(&mut self, raster: &mut PaintRaster) -> bool {
        self.cancel();
        let Some(step) = self.redo.pop() else {
            return false;
        };
        for change in &step {
            raster.set(change.texel, change.new);
        }
        self.undo.push(step);
        true
    }
}
