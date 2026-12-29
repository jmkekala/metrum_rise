// SPDX-License-Identifier: GPL-3.0-or-later

//! `BUILD-06` round F1's timing: placed sites' walls derived from the registry's per-asset walls
//! (`rebuild_building_site_clients`), and lot proofs against them (`structure_collision`, a
//! car's and a truck's 2.6 m by 6 m sweep beside and over the hall), on a grid of sites, and
//! (round F3) the yard-plant test over the first site's lot (`blocks_yard_plant`). A hall
//! with a passage keeps its box (the shipped form); with a footprint it is an L ring less the
//! passage (round F1's form, skipped where the build does not read the key). Release, one
//! worker: `cargo test --release --lib benchmark_site_walls_and_lot_proofs -- --ignored
//! --nocapture`.

use crate::assets::AssetManifest;
use crate::simulation::buildings::allocator::{BuildingAllocator, indexed_test_building};
use crate::simulation::parking::geometry::structure_collision;
use crate::simulation::parking::validation::ProofClass;
use crate::simulation::zoning::ZoneType;
use godot::prelude::Vector2;
use std::hint::black_box;
use std::time::Instant;

// A 20 m by 20 m lot facing +z; its hall 16 m by 12 m at the back, a 4 m truck lane through it.
fn hall(footprint: &str) -> String {
    format!(
        r#"
asset_id = "building.test.walls_bench"
display_name = "Walls bench"
[building]
placement_mode = "zoned_private"
zone_type = "industrial"
lot_width_cells = 2
lot_depth_cells = 2
frontage_forward = [0, 0, 1]
[[mesh_parts]]
name = "hall"
position = [0, 0, -3]
{footprint}
[[mesh_parts.passages]]
name = "lane"
position = [0, 0, 6]
forward = [0, 0, -1]
width_m = 4
length_m = 12
clear_height_m = 4.5
through = true
"#
    )
}

const L_RING: &str = "footprint = [[[-8, -6], [8, -6], [8, 1], [2, 1], [2, 6], [-8, 6]]]";

fn city(footprint: &str, sites: usize) -> Option<BuildingAllocator> {
    let mut manifest: AssetManifest = toml::from_str(&hall(footprint)).ok()?;
    manifest.mesh_parts[0].imported_bounds = Some([[-8.0, 0.0, -6.0], [8.0, 7.0, 6.0]]);
    let mut allocator = BuildingAllocator::new();
    let id = manifest.qualified_id("bench");
    allocator.registry.register("bench", manifest, String::new());
    let side = (sites as f32).sqrt().ceil() as usize;
    for index in 0..sites {
        let mut building = indexed_test_building(id.clone(), ZoneType::None, index as i32);
        building.center_x = (index % side) as f32 * 40.0;
        building.center_y = (index / side) as f32 * 40.0;
        building.width_cells = 2;
        building.depth_cells = 2;
        allocator.buildings.push(building);
    }
    allocator.rebuild_building_site_clients(10.0);
    allocator.prepare_building_site_query_index(10.0);
    Some(allocator)
}

fn median(mut samples: Vec<f64>) -> f64 {
    samples.sort_unstable_by(f64::total_cmp);
    samples[samples.len() / 2]
}

#[test]
#[ignore = "matched release timing of site walls and lot proofs"]
fn benchmark_site_walls_and_lot_proofs() {
    for (label, footprint) in [("box", ""), ("footprint", L_RING)] {
        for sites in [1_000, 10_000] {
            let Some(mut allocator) = city(footprint, sites) else {
                println!("SITE_WALLS form={label} unsupported");
                continue;
            };
            let derive = median(
                (0..5)
                    .map(|_| {
                        let start = Instant::now();
                        allocator.rebuild_building_site_clients(10.0);
                        start.elapsed().as_secs_f64() * 1e6 / sites as f64
                    })
                    .collect(),
            );
            allocator.prepare_building_site_query_index(10.0);
            // Sweeps at the first site (centre at the origin, the hall's walls at z -9..3):
            // across the lane, over the hall's open corner and in the yard in front.
            let sweeps: Vec<[Vector2; 4]> = [(0.0, -3.0), (5.0, 1.0), (-5.0, 6.0), (6.0, -6.0)]
                .map(|(x, z)| {
                    [(-1.3, -3.0), (1.3, -3.0), (1.3, 3.0), (-1.3, 3.0)]
                        .map(|(dx, dz)| Vector2::new(x + dx, z + dz))
                })
                .to_vec();
            let mut hits = 0;
            let proof = median(
                (0..21)
                    .map(|_| {
                        let start = Instant::now();
                        for _ in 0..64 {
                            for class in ProofClass::ALL {
                                for sweep in &sweeps {
                                    hits += usize::from(structure_collision(
                                        black_box(&allocator),
                                        class,
                                        black_box(sweep),
                                    ));
                                }
                            }
                        }
                        start.elapsed().as_secs_f64() * 1e6 / (64 * 2 * sweeps.len()) as f64
                    })
                    .collect(),
            );
            // `BUILD-06` F3: the yard-plant test at 400 points over the first site's lot, a
            // metre apart (what a plant's nine samples ask).
            let site = &allocator.building_sites[0];
            let points: Vec<Vector2> = (0..400)
                .map(|k| Vector2::new(-9.5 + (k % 20) as f32, -9.5 + (k / 20) as f32))
                .collect();
            let mut blocked = 0;
            let plant = median(
                (0..21)
                    .map(|_| {
                        let start = Instant::now();
                        for _ in 0..16 {
                            for &p in &points {
                                blocked += usize::from(site.blocks_yard_plant(black_box(p)));
                            }
                        }
                        start.elapsed().as_secs_f64() * 1e9 / (16 * points.len()) as f64
                    })
                    .collect(),
            );
            println!(
                "SITE_WALLS form={label} sites={sites} derive_us_per_site={derive:.3} proof_us={proof:.3} hits_per_round={} plant_ns={plant:.1} plant_blocked={}",
                hits / 21 / 64,
                blocked / 21 / 16
            );
        }
    }
}
