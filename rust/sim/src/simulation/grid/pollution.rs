// SPDX-License-Identifier: GPL-3.0-or-later

//! Smoke of workplaces (`CIV-02`, `docs/economy.md`, "Smoke"): what each gives off by its profile
//! and yesterday's output, within its own reach, building up and clearing by a fifth of the
//! difference a day.

use std::ops::Range;

use super::data_grid::DataGrid;
use crate::simulation::buildings::allocator::Building;
use crate::simulation::core::config::WorldConfig;
use crate::simulation::economy::definitions::{RuntimeEconomyCatalog, SmokeSource};

// Highest smoke of a cell, however many sources reach it.
const MAX_SMOKE: f32 = 100.0;
// A cell goes one part in this many of the way to its target a day.
const PARTS_PER_DAY: f32 = 5.0;

/// The smoke on every environment cell.
pub struct PollutionSystem {
    /// The current smoke grid (0-100), which every reader uses.
    pub grid: DataGrid<f32>,
    /// The next grid being built (`SIM-02-H`): the sources folded so far, then finished rows.
    pub back: DataGrid<f32>,
}

impl PollutionSystem {
    /// Creates a smokeless grid for the world's dimensions.
    pub fn new(config: &WorldConfig) -> Self {
        let (w, h) = config.get_env_grid_size();
        Self {
            grid: DataGrid::new(w, h, 0.0),
            back: DataGrid::new(w, h, 0.0),
        }
    }

    /// Zeroes the back grid before the first source of a day. O(grid).
    pub(crate) fn clear_back(&mut self) {
        self.back.data.fill(0.0);
    }

    /// Adds `building`'s smoke to the back grid, if its profile states any and it worked
    /// yesterday. O(cells within its reach), no allocation.
    pub(crate) fn emit_building(
        &mut self,
        building: &Building,
        catalog: &RuntimeEconomyCatalog,
        config: &WorldConfig,
    ) {
        if building.recent_activity > 0.0
            && let Some(source) = catalog
                .profile_by_runtime_id(building.economy_profile_runtime_id)
                .and_then(|profile| profile.smoke)
        {
            let at = (building.center_x, building.center_y);
            self.add_source(at, source, building.recent_activity, config);
        }
    }

    // Adds `source` at the world point `at`, working at `output` of its full strength: that much
    // at the source, falling evenly to nothing at its reach. Visits only the cells whose centres
    // the circle holds, about 2,827 of 40 m at the longest reach.
    fn add_source(
        &mut self,
        (x, z): (f32, f32),
        source: SmokeSource,
        output: f32,
        config: &WorldConfig,
    ) {
        let (gx, gz) = config.world_to_env_grid(x, z);
        let reach = source.reach_m / config.env_cell_m;
        let at_source = source.strength * output;
        // Cells whose centres lie within `radius` of `centre`, on an axis of `cells`.
        let span = |centre: f32, radius: f32, cells: usize| {
            let first = (centre - radius).ceil().max(0.0) as usize;
            let end = ((centre + radius).floor() + 1.0).max(0.0) as usize;
            first.min(cells)..end.min(cells)
        };
        for row in span(gz, reach, self.back.height) {
            let dz = row as f32 - gz;
            let half_width = (reach * reach - dz * dz).max(0.0).sqrt();
            let columns = span(gx, half_width, self.back.width);
            let first = row * self.back.width + columns.start;
            for (column, cell) in columns.zip(&mut self.back.data[first..]) {
                let dx = column as f32 - gx;
                let distance = (dx * dx + dz * dz).sqrt();
                *cell += at_source * (1.0 - distance / reach).max(0.0);
            }
        }
    }

    /// Turns `rows` of the back grid, which hold the day's sources, into the next day's smoke:
    /// the front moved a fifth of the way to them. O(rows × width).
    pub(crate) fn step_back_rows(&mut self, rows: Range<usize>) {
        let cells = rows.start * self.back.width..rows.end * self.back.width;
        for (back, &front) in self.back.data[cells.clone()]
            .iter_mut()
            .zip(&self.grid.data[cells])
        {
            *back = front + (back.min(MAX_SMOKE) - front) / PARTS_PER_DAY;
        }
    }

    /// Makes the finished back grid the front; the old front becomes the next back. O(1).
    pub(crate) fn swap_buffers(&mut self) {
        std::mem::swap(&mut self.grid, &mut self.back);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 21 × 21 cells of 40 m; the middle cell's centre is the world's origin.
    fn world() -> (WorldConfig, PollutionSystem) {
        let config = WorldConfig {
            width_m: 840.0,
            height_m: 840.0,
            env_cell_m: 40.0,
            ..WorldConfig::default()
        };
        let smoke = PollutionSystem::new(&config);
        (config, smoke)
    }

    const MILL: SmokeSource = SmokeSource {
        strength: 80.0,
        reach_m: 240.0,
    };

    // The day's sources at the world point `(x, z)`, a cell's centre.
    fn sources(smoke: &PollutionSystem, x: i32, z: i32) -> f32 {
        *smoke
            .back
            .get((x / 40 + 10) as usize, (z / 40 + 10) as usize)
            .unwrap()
    }

    #[test]
    fn a_source_falls_evenly_to_nothing_at_its_reach() {
        let (config, mut smoke) = world();
        smoke.add_source((0.0, 0.0), MILL, 1.0, &config);
        assert_eq!(sources(&smoke, 0, 0), 80.0);
        for (x, z) in [(120, 0), (-120, 0), (0, 120), (0, -120)] {
            assert_eq!(sources(&smoke, x, z), 40.0);
        }
        for (x, z) in [(240, 0), (-240, 0), (0, 240), (0, -240), (280, 0), (200, 200)] {
            assert_eq!(sources(&smoke, x, z), 0.0);
        }
        // 200 m away along a slant (3-4-5): a sixth of the strength is left.
        assert!((sources(&smoke, 120, 160) - 80.0 / 6.0).abs() < 1e-4);

        // Half the output is half the smoke everywhere, over the same reach.
        let (_, mut half) = world();
        half.add_source((0.0, 0.0), MILL, 0.5, &config);
        for (half, full) in half.back.data.iter().zip(&smoke.back.data) {
            assert!((half * 2.0 - full).abs() < 1e-4);
        }

        // A source on the map's edge, or off the map, touches only the cells it reaches.
        let (_, mut edge) = world();
        edge.add_source((-400.0, -400.0), MILL, 1.0, &config);
        assert_eq!(edge.back.data[0], 80.0);
        let before = edge.back.data.clone();
        for off in [(2_000.0, 0.0), (-2_000.0, 0.0), (0.0, 2_000.0), (0.0, -2_000.0)] {
            edge.add_source(off, MILL, 1.0, &config);
        }
        assert_eq!(edge.back.data, before);
    }

    #[test]
    fn sources_add_up_to_the_limit_and_build_up_by_a_fifth_a_day() {
        let (config, mut smoke) = world();
        smoke.add_source((-120.0, 0.0), MILL, 1.0, &config);
        smoke.add_source((120.0, 0.0), MILL, 0.5, &config);
        assert_eq!(sources(&smoke, 0, 0), 60.0);
        smoke.add_source((-120.0, 0.0), MILL, 1.0, &config);
        smoke.step_back_rows(0..21);
        smoke.swap_buffers();
        // 100 between them, and 160 over the west source, held at 100: a fifth of the way.
        assert_eq!(*smoke.grid.get(10, 10).unwrap(), 20.0);
        assert_eq!(*smoke.grid.get(7, 10).unwrap(), 20.0);
    }

    #[test]
    fn land_clears_by_a_fifth_a_day_once_its_source_is_gone() {
        let (_, mut smoke) = world();
        smoke.grid.data.fill(90.0);
        for day in 1..=20 {
            smoke.clear_back();
            smoke.step_back_rows(0..21);
            smoke.swap_buffers();
            let expected = 90.0 * 0.8_f64.powi(day);
            for &cell in &smoke.grid.data {
                assert!((f64::from(cell) - expected).abs() < 1e-4, "day {day}: {cell}");
            }
        }
    }
}
