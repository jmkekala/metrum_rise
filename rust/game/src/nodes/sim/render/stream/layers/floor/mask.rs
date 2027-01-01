// SPDX-License-Identifier: GPL-3.0-or-later

//! The near chunks' cover as one picture around the camera, for the grass to thin under.

use super::{FADE_STEPS, Key};
use crate::nodes::simulation_node::vegetation_api::floor_layout::{CHUNK_M, hash};
use godot::builtin::Vector2;

/// Texels, each a metre, along a chunk.
const PER: usize = CHUNK_M as usize;
/// Texels of a chunk's own cover along a row: its lattice has the far edge too.
const COVER_SIDE: usize = PER + 1;
/// Chunks from the camera's to the mask's edge: the near chunks' 90 m reach and one more.
const REACH: i32 = 5;
/// The mask's side, texels.
pub(crate) const MASK_SIDE: usize = (2 * REACH as usize + 1) * PER;

/// The square the mask's texels cover: its corner and its side, metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MaskBounds {
    pub(crate) corner: Vector2,
    pub(crate) side_m: f32,
}

/// A near chunk as the mask shows it.
pub(super) struct Cover<'a> {
    pub(super) key: Key,
    /// By metre, row by row: 0 for none, 1 to 254 by the cover, 255 for slab.
    pub(super) now: &'a [u8],
    /// While it fades in: its step, and the cover it takes the place of.
    pub(super) fading: Option<(u8, Option<&'a [u8]>)>,
}

#[derive(Default)]
pub(super) struct GrassMask {
    // The chunk in its corner.
    low: Option<Key>,
    dirty: bool,
    // Whether the mask handed over holds no chunk.
    blank: bool,
    texels: Vec<u8>,
}

impl GrassMask {
    /// A chunk's cover changed.
    pub(super) fn touch(&mut self) {
        self.dirty = true;
    }

    /// The bytes, [`MASK_SIDE`] a row.
    pub(super) fn texels(&self) -> &[u8] {
        &self.texels
    }

    /// A texel holds a lattice point, so the picture begins half a texel before the first.
    pub(super) fn bounds(&self) -> MaskBounds {
        let low = self.low.unwrap_or_default();
        MaskBounds {
            corner: super::corner(low, CHUNK_M) - Vector2::splat(0.5),
            side_m: MASK_SIDE as f32,
        }
    }

    /// Follows the camera over chunk `at` and lays the mask anew if anything changed; whether it
    /// did. One without a chunk thins nothing wherever it lies, so the first serves until a chunk is
    /// back. `O(texels)`, and `O(1)` without a change.
    pub(super) fn update<'a>(&mut self, at: Key, chunks: impl Iterator<Item = Cover<'a>>) -> bool {
        let low = (at.0 - REACH, at.1 - REACH);
        if self.low != Some(low) {
            self.low = Some(low);
            self.dirty = true;
        }
        if !self.dirty {
            return false;
        }
        let mut chunks = chunks.peekable();
        let blank = chunks.peek().is_none();
        if blank && self.blank {
            return false;
        }
        (self.dirty, self.blank) = (false, blank);
        self.texels.clear();
        self.texels.resize(MASK_SIDE * MASK_SIDE, 0);
        for chunk in chunks {
            self.lay(low, &chunk);
        }
        true
    }

    fn lay(&mut self, low: Key, chunk: &Cover<'_>) {
        let (x, z) = (chunk.key.0 - low.0, chunk.key.1 - low.1);
        let inside = 0..=2 * REACH;
        if !inside.contains(&x) || !inside.contains(&z) || chunk.now.len() < COVER_SIDE * PER {
            return;
        }
        let (x, z) = (x as usize * PER, z as usize * PER);
        for row in 0..PER {
            let texels = &mut self.texels[(z + row) * MASK_SIDE + x..][..PER];
            let cover = row * COVER_SIDE..row * COVER_SIDE + PER;
            let now = &chunk.now[cover.clone()];
            match chunk.fading {
                None => texels.copy_from_slice(now),
                // The plants' own cut: each metre turns from the old cover to the new at its step.
                Some((step, before)) => {
                    if let Some(before) = before {
                        texels.copy_from_slice(&before[cover]);
                    }
                    for (column, (texel, &now)) in texels.iter_mut().zip(now).enumerate() {
                        if hash(column as i64, row as i64) % i64::from(FADE_STEPS) < i64::from(step) {
                            *texel = now;
                        }
                    }
                }
            }
        }
    }
}
