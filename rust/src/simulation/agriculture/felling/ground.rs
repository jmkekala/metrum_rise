// SPDX-License-Identifier: GPL-3.0-or-later

//! The ground of the bare compartments as a texture (`ECON-82` round F3b): what the terrain and the
//! grass shaders read of [`FellingCalendar`], in 16 m texels, the cells the forest is counted in.
//!
//! A texel is two bytes: 255 where the compartment stands bare and the forest stood on the cell,
//! and the day of the cut. The day and not its age: the texels then change only when a compartment
//! is cut or grows back, and the shader takes the age from the day it shows.

use super::{COMPARTMENT_M, Compartment, FellingCalendar};
use crate::simulation::agriculture::forest::FOREST_CELL_M;
use godot::prelude::{Vector2, Vector4};
use std::ops::RangeInclusive;

/// Texels along a compartment's side.
pub(crate) const COMPARTMENT_TEXELS: usize = (COMPARTMENT_M / FOREST_CELL_M) as usize;
/// The day of the cut is kept modulo this, in the second byte's lower bits.
pub(crate) const FELLED_DAY_CYCLE: u32 = 128;
// Texels round the outermost compartments, always 0: the coverage's filter ends inside the mask.
const RING: usize = 1;
// The side of the texture without a forest area.
const EMPTY_SIDE: usize = 2;

/// One compartment's texels, row by row.
pub(crate) type CompartmentTexels = [[u8; 2]; COMPARTMENT_TEXELS * COMPARTMENT_TEXELS];
/// The columns and rows of the compartments that the forest areas' bounds touch.
pub(crate) type CompartmentBounds = [RangeInclusive<i32>; 2];

/// The mask over all forest areas' compartments.
#[derive(Clone, Debug, Default)]
pub(crate) struct FelledGround {
    bounds: Option<CompartmentBounds>,
    // The world position of the first texel's outer corner.
    corner: Vector2,
    // Columns and rows, texels.
    size: [usize; 2],
    texels: Vec<[u8; 2]>,
    revision: u64,
}

impl FelledGround {
    /// The mask over `bounds` with no compartment bare. `O(texels)`.
    pub(crate) fn over(
        calendar: &FellingCalendar,
        bounds: Option<CompartmentBounds>,
        revision: u64,
    ) -> Self {
        let Some([columns, rows]) = &bounds else {
            return Self { revision, ..Self::default() };
        };
        let side = |range: &RangeInclusive<i32>| {
            (range.end() - range.start() + 1) as usize * COMPARTMENT_TEXELS + 2 * RING
        };
        let size = [side(columns), side(rows)];
        let margin = COMPARTMENT_M * 0.5 + RING as f32 * FOREST_CELL_M;
        Self {
            corner: calendar.centre([*columns.start(), *rows.start()]) - Vector2::splat(margin),
            texels: vec![[0; 2]; size[0] * size[1]],
            size,
            bounds,
            revision,
        }
    }

    /// The compartments held.
    pub(crate) fn bounds(&self) -> &Option<CompartmentBounds> {
        &self.bounds
    }

    /// Moves with every change of the texels or the bounds.
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// Writes compartments of the bounds; one new revision if a texel differs. O(their texels).
    pub(crate) fn write(&mut self, filled: &[(Compartment, CompartmentTexels)]) {
        let Some([columns, rows]) = &self.bounds else {
            return;
        };
        let mut moved = false;
        for ([x, z], texels) in filled {
            let first = |i: i32, range: &RangeInclusive<i32>| {
                (i - range.start()) as usize * COMPARTMENT_TEXELS + RING
            };
            let (column, row) = (first(*x, columns), first(*z, rows));
            for (line, new) in texels.as_chunks::<COMPARTMENT_TEXELS>().0.iter().enumerate() {
                let start = (row + line) * self.size[0] + column;
                let old = &mut self.texels[start..start + COMPARTMENT_TEXELS];
                moved |= old != new;
                old.copy_from_slice(new);
            }
        }
        self.revision += u64::from(moved);
    }

    /// The texture's columns and rows, 2 x 2 without a forest area.
    pub(crate) fn size(&self) -> [usize; 2] {
        if self.bounds.is_none() { [EMPTY_SIDE; 2] } else { self.size }
    }

    /// The texels' bytes, row by row; none without a forest area.
    pub(crate) fn bytes(&self) -> &[u8] {
        self.texels.as_flattened()
    }

    /// `(min_x, min_z, width, depth)` in world metres, zeros without a forest area.
    pub(crate) fn world_bounds(&self) -> Vector4 {
        let [width, depth] = self.size.map(|side| side as f32 * FOREST_CELL_M);
        Vector4::new(self.corner.x, self.corner.y, width, depth)
    }
}
