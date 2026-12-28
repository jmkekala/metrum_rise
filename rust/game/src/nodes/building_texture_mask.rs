// SPDX-License-Identifier: GPL-3.0-or-later

//! Import-time encoding of room-glass coverage in building emission maps.

use godot::prelude::*;
use rayon::prelude::*;
use std::sync::LazyLock;

const FULL_GLASS: f32 = 0.05;
const GREY_TOLERANCE: f32 = 0.12;
static LINEAR: LazyLock<[f32; 256]> = LazyLock::new(|| {
    std::array::from_fn(|byte| {
        let srgb = byte as f32 / 255.0;
        if srgb <= 0.04045 {
            srgb / 12.92
        } else {
            ((srgb + 0.055) / 1.055).powf(2.4)
        }
    })
});

/// Bridge for preparing emission maps before the shared texture loader generates mipmaps.
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct BuildingTextureMask;

#[godot_api]
impl BuildingTextureMask {
    /// Replace alpha with linear glass coverage in tightly packed base-level RGBA8 rows.
    #[func]
    pub fn encode_glass_share(mut pixels: PackedByteArray, width: i32) -> PackedByteArray {
        let row_bytes = width.max(0) as usize * 4;
        if row_bytes != 0 && pixels.len().is_multiple_of(row_bytes) {
            encode_rows(pixels.as_mut_slice(), row_bytes);
        }
        pixels
    }
}

fn encode_rows(pixels: &mut [u8], row_bytes: usize) {
    let linear = &*LINEAR;
    crate::thread_pools::install(|| {
        pixels.par_chunks_mut(row_bytes).for_each(|row| {
            for [r, g, b, alpha] in row.as_chunks_mut::<4>().0 {
                let [r, g, b] = [*r, *g, *b].map(|byte| linear[byte as usize]);
                let most = r.max(g).max(b);
                let least = r.min(g).min(b);
                let share = if most - least <= most * GREY_TOLERANCE {
                    (most / FULL_GLASS).min(1.0)
                } else {
                    0.0
                };
                *alpha = (share * 255.0).round() as u8;
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glass_share_uses_linear_light_and_preserves_rgb() {
        let mut pixels = [
            0, 0, 0, 255, 32, 32, 32, 0, 128, 128, 128, 3, 255, 128, 32, 255,
        ];
        encode_rows(&mut pixels, 8);
        assert_eq!(
            pixels,
            [
                0, 0, 0, 0, 32, 32, 32, 74, 128, 128, 128, 255, 255, 128, 32, 0
            ]
        );
    }

    #[test]
    fn srgb_bytes_on_either_side_of_full_glass() {
        // The 0.05 linear-light cutoff falls between sRGB bytes 63 and 64.
        let mut pixels = [63, 63, 63, 0, 64, 64, 64, 0];
        encode_rows(&mut pixels, 8);
        assert_eq!(pixels, [63, 63, 63, 254, 64, 64, 64, 255]);
    }

    #[test]
    fn grey_tolerance_uses_linear_light() {
        let mut pixels = [128, 123, 128, 0, 128, 120, 128, 255];
        encode_rows(&mut pixels, 8);
        assert_eq!(pixels, [128, 123, 128, 255, 128, 120, 128, 0]);
    }
}
