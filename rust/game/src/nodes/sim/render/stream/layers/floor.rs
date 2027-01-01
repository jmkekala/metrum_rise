// SPDX-License-Identifier: GPL-3.0-or-later

//! The forest floor's chunks around the camera (`RENDER-161`): which the camera wants, which to ask
//! the background for, which results still stand, and how a new draw takes an old one's place.
//!
//! - [`FloorBook`] decides, once a frame. **Near** chunks (24 m) hold single plants to the ring's
//!   end, at the level their nearest point needs; **far** chunks (96 m) hold patches, whole squares
//!   of plants in one picture, and give way under each near chunk by its fade.
//! - [`FloorDraws`] keeps what draws a chunk, through the backend's pools.
//! - [`GrassMask`] holds the near chunks' cover, which thins the grass over them.
//!
//! The book reads only published values ([`FloorWorld`]) and never waits: a chunk is read and laid
//! out on the background pool ([`FloorJobs`]), and an edit made meanwhile shows as a moved revision,
//! which sends the result away. An edited chunk keeps its old draw until the new one is there.

mod book;
mod draws;
mod mask;

pub(crate) use book::{FloorBook, FloorView};
pub(crate) use draws::{FloorLook, ModelLook, PARAMETERS};
pub(crate) use mask::MASK_SIDE;

use crate::nodes::simulation_node::vegetation_api::floor_layout::{FAR_CHUNK_M, FloorLevel};
use crate::nodes::simulation_node::vegetation_api::floor_readings::Taken;
use draws::FloorDraws;
use godot::builtin::{Rect2, Vector2};
use mask::GrassMask;

/// A chunk: its column and row on its grid.
pub(crate) type Key = (i32, i32);

/// Steps a new draw takes an old one's place in, one a frame. A far chunk's card shader reads four
/// bits a near chunk, so that a step fits three of them.
const FADE_STEPS: u8 = 4;

/// The published state's numbers; each moves when what it stands for changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Revisions {
    /// The biome map's drawn content.
    pub(crate) biome: i64,
    /// Its edits.
    pub(crate) edit: i64,
    /// The map itself: a world load or a rederivation.
    pub(crate) installed: i64,
    /// The terrain's heights.
    pub(crate) heights: i64,
    /// Roads, pads, fields, gradings and trees.
    pub(crate) land_cover: i64,
}

/// What the floor reads of the published world, never on the core lock.
pub(crate) trait FloorWorld {
    /// The state's numbers. `O(1)`.
    fn revisions(&self) -> Revisions;
    /// A height that no ground in the square passes. `O(tiles it meets)`.
    fn ceiling(&self, origin: Vector2, span: f32) -> f32;
    /// The same of the whole map. `O(1)`.
    fn map_ceiling(&self) -> f32;
    /// The sum of the square's land cover revisions. `O(patches it meets)`.
    fn ground_revision(&self, origin: Vector2, span: f32) -> i64;
    /// The sum of its biome edits. `O(generation blocks it meets)`.
    fn biome_generation(&self, origin: Vector2, span: f32) -> i64;
}

/// The background's side of a chunk.
pub(crate) trait FloorJobs {
    /// Asks for a chunk, on the ground as it is drawn now; the number to take it by.
    fn ask(&mut self, key: Key, level: FloorLevel) -> i64;
    /// Hands the chunk over once it is made.
    fn take(&mut self, serial: i64) -> Taken;
    /// Gives a chunk up.
    fn cancel(&mut self, serial: i64);
    /// Tells the terrain that the draws stand on its released strokes; whether none is held.
    fn settle_strokes(&mut self) -> bool;
}

/// The terrain brush's strokes, which the drawn ground follows before any chunk is built anew.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Strokes {
    /// Counts the strokes begun.
    pub(crate) number: i64,
    /// Counts those released, whose ground is published.
    pub(crate) released: i64,
    /// What the strokes not released yet change.
    pub(crate) held: Option<Rect2>,
}

/// How far the floor's levels reach, as the script's materials fade them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FloorReach {
    /// The switches between levels, ascending; a near chunk's level counts those its nearest point
    /// has passed. The first ends the full models of the low cover, the last the single plants.
    pub(crate) bands_m: Vec<f32>,
    /// Where the plants' cards take over from their reduced models.
    pub(crate) cards_m: f32,
    /// The near chunks' reach.
    pub(crate) near_m: f32,
    /// The far chunks' reach.
    pub(crate) far_m: f32,
    /// Whether the pack holds patches: without them there are no far chunks.
    pub(crate) has_patches: bool,
}

impl FloorReach {
    /// Whether it makes a floor: switches in order, all distances above zero, and no more chunks
    /// than a frame can look over.
    pub(crate) fn is_whole(&self) -> bool {
        let ordered = self.bands_m.windows(2).all(|pair| pair[0] < pair[1]);
        let good = |m: f32| m > 0.0 && m <= 20.0 * FAR_CHUNK_M;
        ordered
            && !self.bands_m.is_empty()
            && self.bands_m.iter().copied().all(good)
            && [self.cards_m, self.near_m, self.far_m].into_iter().all(good)
    }

    // The level of a chunk `d` metres away.
    fn band(&self, d: f32) -> u8 {
        self.bands_m.iter().filter(|&&limit| d >= limit).count() as u8
    }

    // The nearest a chunk of `level` is.
    fn nearest_m(&self, level: u8) -> f32 {
        if level == 0 { 0.0 } else { self.bands_m[usize::from(level) - 1] }
    }

    // Where single plants give way to patches.
    fn patches_m(&self) -> f32 {
        self.bands_m[self.bands_m.len() - 1]
    }
}

/// What a frame of the floor did.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct FloorFrame {
    /// Whether there was anything to look at; else the frame cost one comparison.
    pub(crate) worked: bool,
    /// Whether the grass's mask changed.
    pub(crate) mask: bool,
    /// Chunks published.
    pub(crate) published: u32,
    /// Main-thread time of the asking and of the publishing, microseconds.
    pub(crate) ask_us: f64,
    pub(crate) publish_us: f64,
}

// The lower corner of chunk `key` on a grid of `size` metres.
fn corner(key: Key, size: f32) -> Vector2 {
    Vector2::new(key.0 as f32, key.1 as f32) * size
}
