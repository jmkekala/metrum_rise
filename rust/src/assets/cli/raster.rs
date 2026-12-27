// SPDX-License-Identifier: GPL-3.0-or-later

//! A small RGB canvas for the `plan` image (`TOOLS-52`): filled polygons (even-odd scanlines),
//! thick and dashed lines, a 5 x 7 bitmap font and a PNG encoder (zlib through `flate2`, already
//! built for `zip`). O(pixels) per frame; authoring only.

/// An RGB colour.
pub(super) type Rgb = [u8; 3];

/// An RGB canvas, rows top to bottom.
pub(super) struct Canvas {
    pub(super) width: usize,
    pub(super) height: usize,
    pixels: Vec<u8>,
}

impl Canvas {
    pub(super) fn new(width: usize, height: usize, background: Rgb) -> Self {
        Self {
            width,
            height,
            pixels: background.repeat(width * height),
        }
    }

    // Blend `colour` over pixel `(x, y)` with `alpha` in [0, 1].
    fn blend(&mut self, x: i64, y: i64, colour: Rgb, alpha: f32) {
        if x < 0 || y < 0 || x >= self.width as i64 || y >= self.height as i64 {
            return;
        }
        let at = (y as usize * self.width + x as usize) * 3;
        for (channel, value) in colour.iter().enumerate() {
            let old = f32::from(self.pixels[at + channel]);
            self.pixels[at + channel] = (old + (f32::from(*value) - old) * alpha).round() as u8;
        }
    }

    /// Fills `polygon` (pixel coordinates) by the even-odd rule.
    pub(super) fn fill(&mut self, polygon: &[[f64; 2]], colour: Rgb, alpha: f32) {
        if polygon.len() < 3 {
            return;
        }
        let top = polygon.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min).floor().max(0.0) as i64;
        let bottom = polygon
            .iter()
            .map(|p| p[1])
            .fold(f64::NEG_INFINITY, f64::max)
            .ceil()
            .min(self.height as f64) as i64;
        let mut crossings = Vec::new();
        for y in top..bottom {
            let line = y as f64 + 0.5;
            crossings.clear();
            for i in 0..polygon.len() {
                let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
                if (a[1] <= line) != (b[1] <= line) {
                    crossings.push(a[0] + (line - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
                }
            }
            crossings.sort_by(f64::total_cmp);
            for pair in crossings.chunks(2) {
                if let [from, to] = pair {
                    for x in (from - 0.5).ceil() as i64..=(to - 0.5).floor() as i64 {
                        self.blend(x, y, colour, alpha);
                    }
                }
            }
        }
    }

    /// A line `width` pixels thick; `dash` draws `dash` pixels on, `dash` off (0: solid).
    pub(super) fn line(&mut self, a: [f64; 2], b: [f64; 2], colour: Rgb, width: f64, dash: f64) {
        let length = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        let steps = (length * 2.0).ceil().max(1.0) as usize;
        let radius = (width * 0.5).max(0.5);
        for step in 0..=steps {
            let t = step as f64 / steps as f64;
            if dash > 0.0 && ((t * length / dash) as i64) % 2 == 1 {
                continue;
            }
            let (x, y) = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t);
            let r = radius.ceil() as i64;
            for dy in -r..=r {
                for dx in -r..=r {
                    let (px, py) = (x.round() as i64 + dx, y.round() as i64 + dy);
                    let (ex, ey) = (px as f64 - x, py as f64 - y);
                    if ex * ex + ey * ey <= radius * radius + 0.25 {
                        self.blend(px, py, colour, 1.0);
                    }
                }
            }
        }
    }

    /// A closed outline.
    pub(super) fn outline(&mut self, polygon: &[[f64; 2]], colour: Rgb, width: f64, dash: f64) {
        for i in 0..polygon.len() {
            self.line(polygon[i], polygon[(i + 1) % polygon.len()], colour, width, dash);
        }
    }

    /// An open polyline.
    pub(super) fn polyline(&mut self, points: &[[f64; 2]], colour: Rgb, width: f64, dash: f64) {
        for pair in points.windows(2) {
            self.line(pair[0], pair[1], colour, width, dash);
        }
    }

    /// `text` with its top left at `at`, each font pixel `size` pixels, on a pale box.
    pub(super) fn text(&mut self, at: [f64; 2], text: &str, colour: Rgb, size: i64) {
        let (x0, y0) = (at[0].round() as i64, at[1].round() as i64);
        let width = text.chars().count() as i64 * 6 * size;
        for y in y0 - size..y0 + 8 * size {
            for x in x0 - size..x0 + width {
                self.blend(x, y, [255, 255, 255], 0.6);
            }
        }
        for (k, ch) in text.chars().enumerate() {
            let rows = glyph(ch);
            for (row, bits) in rows.iter().enumerate() {
                for column in 0..5 {
                    if bits & (0x10 >> column) != 0 {
                        for dy in 0..size {
                            for dx in 0..size {
                                self.blend(
                                    x0 + (k as i64 * 6 + column) * size + dx,
                                    y0 + row as i64 * size + dy,
                                    colour,
                                    1.0,
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    /// The canvas as a PNG file (8-bit RGB, no interlace).
    pub(super) fn png(&self) -> Result<Vec<u8>, String> {
        rgb_png(self.width, self.height, &self.pixels)
    }
}

/// Encodes `pixels` (8-bit RGB, rows top to bottom, `width * height * 3` bytes) as a PNG file
/// (no interlace). Also the `metrum-game biomes` map image's encoder.
pub(crate) fn rgb_png(width: usize, height: usize, pixels: &[u8]) -> Result<Vec<u8>, String> {
    use std::io::Write;
    if pixels.len() != width * height * 3 {
        return Err(format!("{} RGB bytes for a {width} x {height} image", pixels.len()));
    }
    let mut raw = Vec::with_capacity((width * 3 + 1) * height);
    for row in pixels.chunks(width.max(1) * 3) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&raw).map_err(|e| e.to_string())?;
    let data = encoder.finish().map_err(|e| e.to_string())?;
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend((width as u32).to_be_bytes());
    header.extend((height as u32).to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &header);
    chunk(&mut png, b"IDAT", &data);
    chunk(&mut png, b"IEND", &[]);
    Ok(png)
}

fn chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    png.extend((data.len() as u32).to_be_bytes());
    png.extend(kind);
    png.extend(data);
    png.extend(crc32(kind.iter().chain(data)).to_be_bytes());
}

// The PNG chunk CRC (IEEE 802.3, reflected), bitwise.
fn crc32<'a>(bytes: impl Iterator<Item = &'a u8>) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

// A 5 x 7 glyph, one row per byte, the leftmost column in bit 4; lower case drawn as upper case,
// anything else as '?'.
fn glyph(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        ' ' => [0; 7],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '3' => [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        'A' => [0x0E, 0x11, 0x11, 0x11, 0x1F, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x11, 0x19, 0x15, 0x13, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x15, 0x0A],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x11, 0x0A, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '.' => [0, 0, 0, 0, 0, 0x0C, 0x0C],
        ',' => [0, 0, 0, 0, 0x0C, 0x04, 0x08],
        '-' => [0, 0, 0, 0x1F, 0, 0, 0],
        '_' => [0, 0, 0, 0, 0, 0, 0x1F],
        ':' => [0, 0x0C, 0x0C, 0, 0x0C, 0x0C, 0],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '%' => [0x18, 0x19, 0x02, 0x04, 0x08, 0x13, 0x03],
        '/' => [0, 0x01, 0x02, 0x04, 0x08, 0x10, 0],
        '\'' => [0x0C, 0x04, 0x08, 0, 0, 0, 0],
        '#' => [0x0A, 0x0A, 0x1F, 0x0A, 0x1F, 0x0A, 0x0A],
        '+' => [0, 0x04, 0x04, 0x1F, 0x04, 0x04, 0],
        '>' => [0x08, 0x04, 0x02, 0x01, 0x02, 0x04, 0x08],
        '<' => [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02],
        '=' => [0, 0, 0x1F, 0, 0x1F, 0, 0],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0, 0x04],
        _ => [0x0E, 0x11, 0x01, 0x02, 0x04, 0, 0x04],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_chunks_carry_their_crc_and_a_square_fills_its_pixels() {
        // The CRC of "IEND" with no data is the constant every PNG ends with.
        assert_eq!(crc32(b"IEND".iter()), 0xae42_6082);
        let mut canvas = Canvas::new(4, 4, [0, 0, 0]);
        canvas.fill(&[[1.0, 1.0], [3.0, 1.0], [3.0, 3.0], [1.0, 3.0]], [255, 0, 0], 1.0);
        let lit: Vec<bool> = canvas.pixels.chunks(3).map(|p| p[0] == 255).collect();
        assert_eq!(lit.iter().filter(|&&l| l).count(), 4);
        assert!(lit[5] && lit[6] && lit[9] && lit[10]);
        let png = canvas.png().unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n") && png.ends_with(&[0xae, 0x42, 0x60, 0x82]));
    }
}
