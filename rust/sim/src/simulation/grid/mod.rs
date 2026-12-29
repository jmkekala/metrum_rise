// SPDX-License-Identifier: GPL-3.0-or-later

//! Spatial grid subsystems: smoke, noise and the generic grid primitive.
//!
//! All grids use [`data_grid::DataGrid<T>`] as their storage primitive — a flat `Vec<T>`
//! with row-major indexing.
//!
//! The simulation runs smoke and noise as one rolling sweep per day ([`sweep`]).

// Diffuses rows `$rows` of `$target`, which holds their emissions, from the whole `$previous`
// grid, with Rayon over the rows.
macro_rules! diffuse_emissions {
    (
        $target:expr,
        $previous:expr,
        $rows:expr,
        $own_weight:expr,
        $neighbor_weight:expr,
        $retention:expr
    ) => {{
        let target = &mut $target;
        let previous = &$previous;
        let rows: std::ops::Range<usize> = $rows;
        use rayon::prelude::*;
        let w = target.width;
        let h = target.height;
        let first = rows.start;
        if !rows.is_empty() {
            crate::thread_pools::install(|| {
                target.data[rows.start * w..rows.end * w]
                    .par_chunks_mut(w)
                    .enumerate()
                    .for_each(|(offset, row)| {
                        let y = first + offset;
                        for x in 0..w {
                            let current = *previous.get(x, y).unwrap_or(&0.0);
                            let mut neighbor_sum = 0.0;
                            let mut count = 0.0;
                            if x > 0 {
                                neighbor_sum += *previous.get(x - 1, y).unwrap_or(&0.0);
                                count += 1.0;
                            }
                            if x < w - 1 {
                                neighbor_sum += *previous.get(x + 1, y).unwrap_or(&0.0);
                                count += 1.0;
                            }
                            if y > 0 {
                                neighbor_sum += *previous.get(x, y - 1).unwrap_or(&0.0);
                                count += 1.0;
                            }
                            if y < h - 1 {
                                neighbor_sum += *previous.get(x, y + 1).unwrap_or(&0.0);
                                count += 1.0;
                            }
                            let average = if count > 0.0 {
                                neighbor_sum / count
                            } else {
                                0.0
                            };
                            let propagated =
                                (current * $own_weight + average * $neighbor_weight) * $retention;
                            row[x] = (row[x] + propagated).min(100.0).max(0.0);
                        }
                    });
            });
        }
    }};
}

/// Generic 2D data grid primitive.
pub mod data_grid;
/// Traffic and industrial noise simulation.
pub mod noise;
/// Smoke of workplaces.
pub mod pollution;
/// The day-long rolling sweep of smoke and noise.
pub mod sweep;

#[cfg(test)]
mod tests {
    use super::noise::NoiseSystem;
    use crate::simulation::buildings::allocator::BuildingAllocator;
    use crate::simulation::core::config::WorldConfig;
    use crate::simulation::network::graph::RegionGraph;

    fn grid_config(width: usize, height: usize) -> WorldConfig {
        // Only environmental buffers are constructed; no full gameplay world is needed.
        WorldConfig {
            width_m: width as f32 * 40.0,
            height_m: height as f32 * 40.0,
            env_cell_m: 40.0,
            ..WorldConfig::default()
        }
    }

    #[test]
    fn noise_diffusion_retains_its_weights_and_edge_neighbors() {
        let allocator = BuildingAllocator::new();
        let graph = RegionGraph::new();
        for (width, height, source, expected) in [
            (
                3,
                2,
                vec![10.0, 20.0, 30.0, 40.0, 50.0, 60.0],
                vec![18.0, 22.5, 31.5, 31.5, 40.5, 45.0],
            ),
            (1, 1, vec![10.0], vec![4.5]),
            (1, 2, vec![10.0, 20.0], vec![13.5, 13.5]),
            (2, 1, vec![10.0, 20.0], vec![13.5, 13.5]),
        ] {
            let config = grid_config(width, height);
            let mut noise = NoiseSystem::new(&config);
            noise.grid.data.copy_from_slice(&source);
            noise.tick(&allocator, &graph, &config);
            for (actual, expected) in noise.grid.data.iter().zip(expected) {
                assert!(
                    (actual - expected).abs() < 0.00001,
                    "{width}x{height}: {actual} != {expected}"
                );
            }
        }
    }

    #[test]
    #[ignore = "manual matched release timing of the noise diffusion pass"]
    fn benchmark_environmental_diffusion() {
        use std::{hint::black_box, time::Instant};
        let allocator = BuildingAllocator::new();
        let graph = RegionGraph::new();
        for size in [32, 256, 512] {
            let config = grid_config(size, size);
            let mut noise = NoiseSystem::new(&config);
            let initial: Vec<f32> = (0..size * size).map(|i| (i % 101) as f32).collect();
            let mut samples = [0.0; 25];
            for sample in &mut samples {
                noise.grid.data.copy_from_slice(&initial);
                let start = Instant::now();
                for _ in 0..8 {
                    noise.tick(black_box(&allocator), black_box(&graph), black_box(&config));
                }
                *sample = start.elapsed().as_secs_f64() * 1_000.0 / 8.0;
            }
            let checksum = noise.grid.data.iter().fold(0_u64, |hash, value| {
                hash.wrapping_mul(31)
                    .wrapping_add(u64::from(value.to_bits()))
            });
            samples.sort_by(f64::total_cmp);
            eprintln!(
                "environmental_diffusion size={size} median_ms={:.6} checksum={checksum}",
                samples[12]
            );
        }
    }
}
