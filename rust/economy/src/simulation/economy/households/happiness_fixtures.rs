// SPDX-License-Identifier: GPL-3.0-or-later

//! Smoke and noise over a small world, for the tests that move or judge households by them.

use super::happiness::CityAir;
use crate::simulation::core::config::WorldConfig;
use crate::simulation::grid::{noise::NoiseSystem, pollution::PollutionSystem};

/// A world's smoke and noise, as the city keeps them.
pub(crate) struct Air {
    config: WorldConfig,
    pub(crate) smoke: PollutionSystem,
    pub(crate) noise: NoiseSystem,
}

impl Air {
    /// Neither smoke nor noise anywhere.
    pub(crate) fn clear() -> Self {
        let config = WorldConfig::new(8_192.0, 8_192.0, 40.0, 10.0);
        let (smoke, noise) = (PollutionSystem::new(&config), NoiseSystem::new(&config));
        Self { config, smoke, noise }
    }

    /// Smoke `level` at every place west of `x`.
    pub(crate) fn smoke_west_of(&mut self, x: f32, level: f32) {
        let edge = self.config.world_to_env_grid(x, 0.0).0.round() as usize;
        for row in 0..self.smoke.grid.height {
            for column in 0..edge {
                self.smoke.grid.set(column, row, level);
            }
        }
    }

    pub(crate) fn view(&self) -> CityAir<'_> {
        CityAir { config: &self.config, smoke: &self.smoke, noise: &self.noise }
    }
}
