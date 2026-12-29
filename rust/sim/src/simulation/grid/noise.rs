// SPDX-License-Identifier: GPL-3.0-or-later

//! Noise of the day's traffic and of workplaces (`CIV-02`, `docs/economy.md`, "Noise"): a cell has
//! the level of the loudest source heard there, and a source that stops is gone the day after.

use super::{cells_between, data_grid::DataGrid};
use crate::simulation::buildings::allocator::Building;
use crate::simulation::core::config::WorldConfig;
use crate::simulation::economy::definitions::RuntimeEconomyCatalog;
use crate::simulation::network::graph::Edge;
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::network::types::EdgeClass;

// Units of traffic a day at 50 km/h which are not yet heard: level 0. Every doubling is 10 more.
const QUIET_UNITS: u64 = 20;
// The road's level falls by a point every so many metres.
const METRES_PER_POINT: f32 = 4.0;
// A bent road is heard from chords of at least this length, so that its points' density costs
// nothing. On a curve of 50 m a chord is 4 m off the road, a point.
const CHORD_M: f32 = 40.0;

/// The noise on every environment cell.
pub struct NoiseSystem {
    /// The current noise level grid (0-100), which every reader uses.
    pub grid: DataGrid<f32>,
    /// The next grid being built (`SIM-02-H`): the loudest of the sources folded so far.
    pub back: DataGrid<f32>,
}

impl NoiseSystem {
    /// Creates a silent grid for the world's dimensions.
    pub fn new(config: &WorldConfig) -> Self {
        let (w, h) = config.get_env_grid_size();
        Self {
            grid: DataGrid::new(w, h, 0.0),
            back: DataGrid::new(w, h, 0.0),
        }
    }

    /// Silences the back grid before the first source of a day. O(grid).
    pub(crate) fn clear_back(&mut self) {
        self.back.data.fill(0.0);
    }

    /// Lets `building` be heard in the back grid, if its profile states a noise and it worked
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
                .and_then(|profile| profile.noise)
        {
            let at = config.world_to_env_grid(building.center_x, building.center_y);
            let reach = source.reach_m / config.env_cell_m;
            self.stamp([at, at], source.strength * building.recent_activity, reach);
        }
    }

    /// Lets the road `edge` be heard in the back grid with a day's traffic of `units`. A hole is
    /// silent, and so is a tunnel. O(1) for a quiet road, else O(chords × cells within reach of
    /// one), no allocation.
    pub(crate) fn emit_edge(&mut self, edge: &Edge, units: u32, config: &WorldConfig) {
        let level = traffic_level(units, RoadAttributes::speed_kmh_of(edge.speed_limit));
        if edge.deleted || edge.class == EdgeClass::Tunnel || level == 0 {
            return;
        }
        let level = level as f32;
        let reach = level * METRES_PER_POINT / config.env_cell_m;
        let mut points = edge.physical_geometry.iter().map(|point| (point.x, point.z)).peekable();
        let Some(mut from) = points.next() else {
            return;
        };
        while let Some(to) = points.next() {
            let (dx, dz) = (to.0 - from.0, to.1 - from.1);
            if points.peek().is_none() || dx * dx + dz * dz >= CHORD_M * CHORD_M {
                let ends = [from, to].map(|(x, z)| config.world_to_env_grid(x, z));
                self.stamp(ends, level, reach);
                from = to;
            }
        }
    }

    // Raises the cells near the stretch between two grid points to `level` there, falling evenly
    // to nothing `reach` cells off it. O(cells within reach of the stretch).
    fn stamp(&mut self, [a, b]: [(f32, f32); 2], level: f32, reach: f32) {
        let (dx, dz) = (b.0 - a.0, b.1 - a.1);
        let length_sq = dx * dx + dz * dz;
        let share = |along: f32| (along / dz).clamp(0.0, 1.0);
        for row in cells_between(a.1.min(b.1) - reach, a.1.max(b.1) + reach, self.back.height) {
            let z = row as f32 - a.1;
            // The part of the stretch within reach of the row, by its ends' columns.
            let (first, last) = if dz.abs() > 1e-3 {
                (a.0 + dx * share(z - reach), a.0 + dx * share(z + reach))
            } else {
                (a.0, b.0)
            };
            let columns =
                cells_between(first.min(last) - reach, first.max(last) + reach, self.back.width);
            let start = row * self.back.width + columns.start;
            for (column, cell) in columns.zip(&mut self.back.data[start..]) {
                let x = column as f32 - a.0;
                let t = if length_sq > 0.0 {
                    ((x * dx + z * dz) / length_sq).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let (off_x, off_z) = (x - dx * t, z - dz * t);
                let distance = (off_x * off_x + off_z * off_z).sqrt();
                *cell = cell.max(level * (1.0 - distance / reach));
            }
        }
    }

    /// Makes the finished back grid the front; the old front becomes the next back. O(1).
    pub(crate) fn swap_buffers(&mut self) {
        std::mem::swap(&mut self.grid, &mut self.back);
    }
}

/// The level at a road (0 to 100) whose vehicles of a day weigh `units` at a limit of
/// `limit_kmh`: `10 log2(U / 20)` to the nearest whole, with `U = units (limit / 50)²`. In whole
/// numbers, the same on every machine. O(1).
pub fn traffic_level(units: u32, limit_kmh: u16) -> u32 {
    // Thousandths of an octave's start from which the level is 1, 2 … 10 above it.
    const POINTS: [u64; 10] = [1035, 1110, 1189, 1275, 1366, 1464, 1569, 1682, 1803, 1932];
    let quiet = QUIET_UNITS * 50 * 50;
    let loudness = u64::from(units) * u64::from(limit_kmh) * u64::from(limit_kmh);
    let Some(octaves) = (loudness / quiet).checked_ilog2() else {
        return 0;
    };
    // Past ten octaves the level is 100 whatever the rest.
    if octaves >= 10 {
        return 100;
    }
    let rest = loudness * 1000 / (quiet << octaves);
    10 * octaves + POINTS.iter().filter(|&&from| rest >= from).count() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::KMH_TO_MPS;
    use godot::prelude::Vector3;

    // 41 × 41 cells of 40 m; the middle cell's centre is the world's origin.
    fn world() -> (WorldConfig, NoiseSystem) {
        let config = WorldConfig {
            width_m: 1_640.0,
            height_m: 1_640.0,
            env_cell_m: 40.0,
            ..WorldConfig::default()
        };
        let noise = NoiseSystem::new(&config);
        (config, noise)
    }

    fn at(noise: &NoiseSystem, x: i32, z: i32) -> f32 {
        *noise.back.get((x / 40 + 20) as usize, (z / 40 + 20) as usize).unwrap()
    }

    fn road(points: &[(f32, f32)], limit_kmh: f32) -> Edge {
        Edge {
            speed_limit: limit_kmh * KMH_TO_MPS,
            physical_geometry: points.iter().map(|&(x, z)| Vector3::new(x, 0.0, z)).collect(),
            ..Edge::default()
        }
    }

    // Every count up to 200,000 units at the limits in use, against the ladder's formula.
    #[test]
    fn the_level_is_the_ladders_to_the_nearest_whole() {
        for limit in [20_u16, 30, 40, 50, 60, 80, 100, 120] {
            for units in (0..2_000).chain((2_000..200_000).step_by(37)) {
                let heard = f64::from(units) * (f64::from(limit) / 50.0).powi(2);
                let exact = (10.0 * (heard / 20.0).log2()).clamp(0.0, 100.0);
                let level = f64::from(traffic_level(units, limit));
                assert!((level - exact).abs() < 0.52, "{units} at {limit}: {level}, {exact}");
            }
        }
        assert_eq!(traffic_level(u32::MAX, u16::MAX), 100);
    }

    #[test]
    fn a_road_is_heard_ten_points_less_every_forty_metres() {
        let (config, mut noise) = world();
        // 2,560 units at 50 km/h: seven doublings of 20.
        let ends = [(-200.0, 0.0), (200.0, 0.0)];
        noise.emit_edge(&road(&ends, 50.0), 2_560, &config);
        for x in [-200, -40, 0, 200] {
            for (z, level) in [(0, 70.0), (40, 60.0), (-80, 50.0), (240, 10.0), (280, 0.0)] {
                assert!((at(&noise, x, z) - level).abs() < 1e-3, "{x} {z}: {}", at(&noise, x, z));
            }
        }
        // Past its end it falls the same way, along a slant too (3-4-5).
        assert!((at(&noise, 320, 160) - 20.0).abs() < 1e-3);

        // The same road given point by point, or the other way round, is heard the same.
        let (_, mut dense) = world();
        let points: Vec<(f32, f32)> = (0..=160).map(|i| (200.0 - 2.5 * i as f32, 0.0)).collect();
        dense.emit_edge(&road(&points, 50.0), 2_560, &config);
        for (dense, plain) in dense.back.data.iter().zip(&noise.back.data) {
            assert!((dense - plain).abs() < 1e-3);
        }
    }

    // Each cell against the distance to the nearest of closely set points of the road.
    #[test]
    fn a_slanted_and_a_bent_road_are_heard_from_their_nearest_place() {
        let slant = vec![(-610.0, -330.0), (450.0, 390.0)];
        let steep = vec![(30.0, -500.0), (-10.0, 520.0)];
        let bend: Vec<(f32, f32)> = (0..=90)
            .map(|i| (i as f32).to_radians())
            .map(|angle| (150.0 * angle.cos(), 150.0 * angle.sin()))
            .collect();
        for (points, tolerance) in [(slant, 0.02), (steep, 0.02), (bend, 0.5)] {
            let (config, mut noise) = world();
            noise.emit_edge(&road(&points, 50.0), 2_560, &config);
            for (index, &level) in noise.back.data.iter().enumerate() {
                let (x, z) = ((index % 41) as f32 * 40.0 - 800.0, (index / 41) as f32 * 40.0 - 800.0);
                let nearest = points
                    .windows(2)
                    .flat_map(|ends| (0..=2_000).map(move |i| (ends[0], ends[1], i as f32 / 2_000.0)))
                    .map(|(a, b, t)| (a.0 + (b.0 - a.0) * t - x).hypot(a.1 + (b.1 - a.1) * t - z))
                    .fold(f32::MAX, f32::min);
                let expected = (70.0 - nearest / 4.0).max(0.0);
                assert!((level - expected).abs() < tolerance, "{x} {z}: {level}, {expected}");
            }
        }
    }

    #[test]
    fn the_louder_of_two_streets_wins() {
        let (config, mut noise) = world();
        noise.emit_edge(&road(&[(-400.0, 0.0), (400.0, 0.0)], 50.0), 2_560, &config);
        noise.emit_edge(&road(&[(0.0, -400.0), (0.0, 400.0)], 50.0), 320, &config);
        // 70 and 40 at the crossing; far along the quieter street its own 40 is left.
        assert!((at(&noise, 0, 0) - 70.0).abs() < 1e-3);
        assert!((at(&noise, 0, 200) - 40.0).abs() < 1e-3);
        let heard = noise.back.data.clone();
        // A hole, a tunnel and a street too quiet to be heard add nothing.
        let ends = [(-400.0, 200.0), (400.0, 200.0)];
        noise.emit_edge(&Edge { deleted: true, ..road(&ends, 50.0) }, 9_999, &config);
        noise.emit_edge(&Edge { class: EdgeClass::Tunnel, ..road(&ends, 50.0) }, 9_999, &config);
        noise.emit_edge(&road(&ends, 50.0), 20, &config);
        assert_eq!(noise.back.data, heard);
    }
}
