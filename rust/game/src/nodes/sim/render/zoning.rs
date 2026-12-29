// SPDX-License-Identifier: GPL-3.0-or-later

//! The smoke and noise map views (`CIV-02`): each view's words, limits and colours, which the
//! terrain shader and the legend both take from here, and its image, a texel a cell.

use crate::nodes::sim::core::SimCore;
use crate::simulation::core::config::WorldConfig;
use crate::simulation::grid::data_grid::DataGrid;
use godot::prelude::*;

// The level a texel holds is in half points, so that every limit is an exact step.
const STEPS_PER_POINT: f32 = 2.0;
// Colours of a view, one for each half point from 0 to 100.
const COLOURS: usize = 201;
// Rows of the image above the cells: the colours, and the first row of cells once more, so that
// filtering at the world's edge never reaches the colours.
const ROWS_ABOVE: usize = 2;

/// One environmental map view: what the legend says and how the ground is coloured.
struct EnvironmentView {
    name: &'static str,
    // The words of the legend, each from a level on; the first is where the drawing begins.
    words: [(f32, &'static str); 2],
    // sRGB colour and opacity at a level, blended between neighbours. Two stops of one level are
    // the step at the view's limit: the first ends the levels under it, the second begins it.
    stops: &'static [(f32, [u8; 4])],
}

// Both views fall in lightness from first to last, so that they read without telling red from
// green. Smoke bothers evenly more up to 60 and no more past it, so it has no step: the full red is
// reached there. Noise bothers from 50 on, a step.
const SMOKE: EnvironmentView = EnvironmentView {
    name: "Smoke",
    words: [(1.0, "Light"), (60.0, "Heavy")],
    stops: &[
        (1.0, [255, 244, 176, 45]),
        (20.0, [253, 224, 120, 130]),
        (40.0, [240, 140, 60, 190]),
        (60.0, [165, 25, 45, 225]),
        (100.0, [60, 5, 45, 235]),
    ],
};
const NOISE: EnvironmentView = EnvironmentView {
    name: "Noise",
    words: [(20.0, "Heard"), (50.0, "Bothers people")],
    stops: &[
        (20.0, [224, 243, 219, 60]),
        (50.0, [90, 180, 196, 200]),
        (50.0, [35, 60, 150, 225]),
        (100.0, [15, 10, 70, 235]),
    ],
};

// The view of a terrain overlay mode (`terrain.gd`); `None` for every other mode.
fn environment_view(mode: i32) -> Option<&'static EnvironmentView> {
    match mode {
        1 => Some(&SMOKE),
        2 => Some(&NOISE),
        _ => None,
    }
}

impl EnvironmentView {
    // The drawn colour of a level: transparent under the first limit, in the first colour so that
    // filtering toward it does not darken the edge.
    fn colour_at(&self, level: f32) -> [u8; 4] {
        let next = self.stops.partition_point(|stop| stop.0 <= level);
        let Some(&(from, low)) = next.checked_sub(1).and_then(|at| self.stops.get(at)) else {
            let [r, g, b, _] = self.stops[0].1;
            return [r, g, b, 0];
        };
        let Some(&(to, high)) = self.stops.get(next) else {
            return low;
        };
        let share = (level - from) / (to - from);
        std::array::from_fn(|channel| {
            let (low, high) = (f32::from(low[channel]), f32::from(high[channel]));
            (low + (high - low) * share).round() as u8
        })
    }

    fn colours(&self) -> Vec<u8> {
        (0..COLOURS)
            .flat_map(|step| self.colour_at(step as f32 / STEPS_PER_POINT))
            .collect()
    }
}

/// The legend of the view of terrain overlay `mode`, empty for a mode without one: `name`,
/// `colours` (RGBA8, the levels 0 to 100, both ends included) and `words`, rows of `at` (the
/// share of the colours where the word begins) and `word`.
pub(crate) fn environment_legend(mode: i32) -> VarDictionary {
    let mut legend = VarDictionary::new();
    let Some(view) = environment_view(mode) else {
        return legend;
    };
    let mut words = VarArray::new();
    for (level, word) in view.words {
        let mut row = VarDictionary::new();
        row.set("at", level / 100.0);
        row.set("word", word);
        words.push(&row.to_variant());
    }
    legend.set("name", view.name);
    legend.set("colours", PackedByteArray::from(view.colours()));
    legend.set("words", words);
    legend
}

impl SimCore {
    /// The image of the view of terrain overlay `mode` (`width`, `height`, `pixels`, and `bounds`
    /// in world metres), empty for a mode without a view or a world without cells.
    pub(crate) fn environment_image(&self, mode: i32) -> VarDictionary {
        let mut image = VarDictionary::new();
        let Some(view) = environment_view(mode) else {
            return image;
        };
        let grid = match mode {
            1 => &self.pollution.grid,
            _ => &self.noise.grid,
        };
        if grid.data.is_empty() {
            return image;
        }
        let (width, height) = image_size(grid);
        let [x, z, across, down] = image_bounds(grid, &self.config);
        image.set("width", width as i64);
        image.set("height", height as i64);
        image.set("pixels", PackedByteArray::from(image_pixels(view, grid)));
        image.set("bounds", Vector4::new(x, z, across, down));
        image
    }
}

// A small world's rows of cells are widened to hold the colours.
fn image_size(grid: &DataGrid<f32>) -> (usize, usize) {
    (grid.width.max(COLOURS), grid.height + ROWS_ABOVE)
}

// O(cells), one pass: under a megabyte on an 18 km map, too little for the pool. A level is rounded
// down, so that no cell shows a limit it has not reached; past the last cell of a widened row
// that cell goes on.
fn image_pixels(view: &EnvironmentView, grid: &DataGrid<f32>) -> Vec<u8> {
    let (width, height) = image_size(grid);
    let mut pixels = vec![0; width * height * 4];
    let mut rows = pixels.chunks_exact_mut(width * 4);
    if let Some(row) = rows.next() {
        row[..COLOURS * 4].copy_from_slice(&view.colours());
    }
    let cells = grid.data.chunks_exact(grid.width);
    for (row, cells) in rows.zip(cells.clone().take(1).chain(cells)) {
        let last = cells[grid.width - 1];
        let values = cells.iter().copied().chain(std::iter::repeat(last));
        for (pixel, value) in row.as_chunks_mut::<4>().0.iter_mut().zip(values) {
            pixel[0] = (value.clamp(0.0, 100.0) * STEPS_PER_POINT) as u8;
        }
    }
    pixels
}

// The image's world rectangle. The cells keep their own spacing from the world's corner: their
// whole number need not cover the world exactly.
fn image_bounds(grid: &DataGrid<f32>, config: &WorldConfig) -> [f32; 4] {
    let (width, height) = image_size(grid);
    let cell_m = config.env_cell_m;
    [
        -config.width_m * 0.5,
        -config.height_m * 0.5 - ROWS_ABOVE as f32 * cell_m,
        width as f32 * cell_m,
        height as f32 * cell_m,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEWS: [&EnvironmentView; 2] = [&SMOKE, &NOISE];

    // The colour the shader gives a cell of `value`: the texel of row 0 its red byte names.
    fn drawn(view: &EnvironmentView, value: f32) -> [u8; 4] {
        let pixels = image_pixels(view, &DataGrid::new(1, 1, value));
        let texels = pixels.as_chunks::<4>().0;
        texels[texels[ROWS_ABOVE * COLOURS][0] as usize]
    }

    // CIE lightness, 0 to 100.
    fn lightness([r, g, b, _]: [u8; 4]) -> f32 {
        let linear = |c: u8| (f32::from(c) / 255.0).powf(2.2);
        let luminance = 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
        116.0 * luminance.cbrt() - 16.0
    }

    #[test]
    fn a_cell_at_each_limit_has_its_colour_and_under_the_first_none() {
        for (view, limits) in VIEWS.into_iter().zip([[1.0, 60.0], [20.0, 50.0]]) {
            assert_eq!(view.words.map(|word| word.0), limits);
            let [first, limit] = limits;
            for value in [f32::NAN, -10.0, 0.0, first - 0.01] {
                assert_eq!(drawn(view, value)[3], 0, "{} at {value}", view.name);
            }
            let under = view.stops.iter().position(|stop| stop.0 == limit).unwrap();
            let last = view.stops.len() - 1;
            let from = view.stops.iter().rposition(|stop| stop.0 == limit).unwrap();
            for (value, stop) in [(first, 0), (limit, from), (100.0, last), (150.0, last)] {
                assert_eq!(drawn(view, value), view.stops[stop].1, "{} at {value}", view.name);
            }
            // Just under the limit a cell is still drawn as the levels under it.
            let near = lightness(drawn(view, limit - 0.01)) - lightness(view.stops[under].1);
            assert!(near.abs() < 1.0, "{} under its limit: {near}", view.name);
        }
    }

    #[test]
    fn a_view_darkens_with_the_level_and_noise_steps_at_its_limit() {
        for view in VIEWS {
            let colours = view.colours();
            let [first, limit] = view.words.map(|word| (word.0 * STEPS_PER_POINT) as usize);
            for (step, pair) in colours.as_chunks::<4>().0.windows(2).enumerate().skip(first) {
                let fall = lightness(pair[0]) - lightness(pair[1]);
                if step + 1 == limit && view.name == NOISE.name {
                    assert!(fall > 20.0, "{} steps by {fall}", view.name);
                } else {
                    assert!((-0.5..2.0).contains(&fall), "{} at {step}: {fall}", view.name);
                }
            }
        }
    }

    #[test]
    fn the_image_lies_on_the_cells_of_the_world() {
        // Rounded grid dimensions must not stretch the 20 m cells to fit the 45 by 35 m world.
        let config = WorldConfig::new(45.0, 35.0, 20.0, 10.0);
        let mut grid = DataGrid::new(config.env_grid_width(), config.env_grid_height(), 0.0);
        grid.data.copy_from_slice(&[0.4, 20.0, 49.9, 100.0]);
        let (width, height) = image_size(&grid);
        assert_eq!((width, height), (COLOURS, 4));
        let pixels = image_pixels(&NOISE, &grid);
        assert_eq!(pixels.len(), width * height * 4);
        assert_eq!(pixels[..COLOURS * 4], NOISE.colours());
        let red = |column: usize, row: usize| pixels[(row * width + column) * 4];
        // The first row twice, then the second; the last cell goes on to the image's edge.
        for (row, levels) in [(1, [0, 40]), (2, [0, 40]), (3, [99, 200])] {
            assert_eq!([red(0, row), red(1, row)], levels);
            assert_eq!(red(width - 1, row), levels[1]);
        }
        // A texel's centre lies where the grid has that cell's centre.
        let [x, z, across, down] = image_bounds(&grid, &config);
        for (column, row) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let world_x = x + (column as f32 + 0.5) / width as f32 * across;
            let world_z = z + ((row + ROWS_ABOVE) as f32 + 0.5) / height as f32 * down;
            let (at_x, at_z) = config.world_to_env_grid(world_x, world_z);
            assert!((at_x - column as f32).abs() < 1.0e-3 && (at_z - row as f32).abs() < 1.0e-3);
        }
    }
}
