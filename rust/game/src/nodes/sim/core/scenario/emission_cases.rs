// SPDX-License-Identifier: GPL-3.0-or-later

//! Smoke and noise in a living city (`CIV-02`): the same grids and traffic counts on any worker
//! count and across a save in either half of the day's sweep, and what the baseline cities give
//! off.

use super::super::populated_city::PopulatedCity;
use super::generated_plot_fixtures::in_pool;
use super::save_fixtures::save;
use super::*;
use crate::simulation::economy::definitions::load_runtime_economy_catalog;
use crate::simulation::grid::data_grid::DataGrid;
use crate::simulation::grid::noise::traffic_level;
use crate::simulation::network::road_types::RoadAttributes;

// The grids of smoke and noise, bit for bit, the day's traffic and the sweep's place in its day.
fn emission_state(core: &SimCore) -> ([Vec<u32>; 5], String) {
    let bits = |grid: &DataGrid<f32>| grid.data.iter().map(|cell| cell.to_bits()).collect();
    let grids = [
        bits(&core.pollution.grid),
        bits(&core.pollution.back),
        bits(&core.noise.grid),
        bits(&core.noise.back),
        core.region_graph.traffic_counts().collect(),
    ];
    (grids, format!("{:?}", core.environment_sweep))
}

fn run_until(core: &mut SimCore, day: u32, hour: u16) {
    while (core.time.day_index, core.time.minute_of_day) < (day, hour * 60) {
        core.step_frame(0.05);
    }
}

// Buildings that gave off smoke yesterday.
fn working_sources(core: &SimCore) -> usize {
    let catalog = load_runtime_economy_catalog().unwrap();
    core.allocator
        .buildings
        .iter()
        .filter(|building| {
            building.recent_activity > 0.0
                && catalog
                    .profile_by_runtime_id(building.economy_profile_runtime_id)
                    .is_some_and(|profile| profile.smoke.is_some())
        })
        .count()
}

// Saved at 06:00, while the sources are folded, and at 18:00, while the rows are finished, the
// loaded city has the unbroken one's smoke and noise at the end of the next day; on 1 and on 6 workers.
#[test]
fn smoke_and_noise_are_the_same_on_any_pool_and_across_a_save_mid_sweep() {
    let run = |workers: usize| {
        in_pool(workers, || {
            let (mut core, _) = PopulatedCity::build(500).into_core();
            let speed = core.time.speed_multiplier;
            let day = core.time.day_index + 1;
            let saves = [6, 18].map(|hour| {
                run_until(&mut core, day, hour);
                assert!(core.environment_sweep.frozen.is_some(), "a sweep in progress");
                let path = std::env::temp_dir().join(format!(
                    "metrum-emission-{workers}-{hour}-{}.sqlite",
                    std::process::id()
                ));
                save(&mut core, &path);
                path
            });
            run_until(&mut core, day + 2, 1);
            let unbroken = emission_state(&core);
            assert!(working_sources(&core) > 0, "a city without a working source");
            assert!(core.pollution.grid.data.iter().any(|&cell| cell > 0.0));
            // By 01:00 the last day's traffic is heard and the new one's is being counted.
            assert!(core.noise.grid.data.iter().any(|&cell| cell > 0.0));
            assert!(core.region_graph.traffic_counts().any(|units| units > 0));
            for path in saves {
                core.load_game_internal(path.to_str().unwrap()).unwrap();
                std::fs::remove_file(&path).unwrap();
                core.time.speed_multiplier = speed;
                run_until(&mut core, day + 2, 1);
                assert!(emission_state(&core) == unbroken, "{} {workers}", path.display());
            }
            unbroken
        })
    };
    assert!(run(1) == run(6), "the worker count moved the smoke or the noise");
}

// What the baseline cities on the frozen Kuopio stock give off at the start of day 12.
#[test]
#[ignore = "manual report, release build: prints the smoke of the 10,000 and 30,000 cities"]
fn print_smoke_of_the_baseline_cities() {
    let catalog = load_runtime_economy_catalog().unwrap();
    for residents in [10_000, 30_000] {
        let (mut core, _) = PopulatedCity::build(residents).into_core();
        run_until(&mut core, 12, 0);
        let mut sources = std::collections::BTreeMap::<&str, (u32, f32)>::new();
        let (mut households, mut over) = (0, [0_u32; 3]);
        for building in &core.allocator.buildings {
            if let Some(profile) =
                catalog.profile_by_runtime_id(building.economy_profile_runtime_id)
                && profile.smoke.is_some()
            {
                let row = sources.entry(&profile.id).or_default();
                row.0 += 1;
                row.1 += building.recent_activity;
            }
            if building.occupancy > 0 {
                let (gx, gz) = core
                    .config
                    .world_to_env_grid(building.center_x, building.center_y);
                let smoke = core
                    .pollution
                    .grid
                    .get(gx.round() as usize, gz.round() as usize)
                    .copied()
                    .unwrap_or(0.0);
                households += building.occupancy;
                for (count, level) in over.iter_mut().zip([0.0, 20.0, 60.0]) {
                    if smoke > level {
                        *count += building.occupancy;
                    }
                }
            }
        }
        let highest = core.pollution.grid.data.iter().copied().fold(0.0, f32::max);
        let share = over.map(|count| 100.0 * f64::from(count) / f64::from(households));
        eprintln!(
            "SMOKE residents={residents} buildings={} handles={} working_sources={} \
             highest={highest:.1} households={households} \
             over_0={:.1}% over_20={:.1}% over_60={:.1}%",
            core.allocator.buildings.len(),
            core.allocator.building_handles.capacity(),
            working_sources(&core),
            share[0],
            share[1],
            share[2]
        );
        for (profile, (count, activity)) in sources {
            let mean = activity / count as f32;
            eprintln!("SMOKE   {profile}: {count}, mean output {mean:.2}");
        }
    }
}

// The traffic each street of the baseline cities on the frozen Kuopio stock was heard with on day
// 12, and the noise of that day at their homes. A street is a road between two junctions; a
// shopping street has mostly shops, a home street mostly homes.
#[test]
#[ignore = "manual report, release build: prints the noise of the 10,000 and 30,000 cities"]
fn print_noise_of_the_baseline_cities() {
    for residents in [10_000, 30_000] {
        let (mut core, _) = PopulatedCity::build(residents).into_core();
        run_until(&mut core, 12, 0);
        // The sweep takes each road's count at its slot of the first half of the day: the day's
        // units are the last ones seen before that.
        let edges = core.region_graph.edge_count();
        let mut units: Vec<u32> = core.region_graph.traffic_counts().collect();
        let mut taken = vec![false; edges];
        while (core.time.day_index, core.time.minute_of_day) < (12, 12 * 60) {
            core.step_frame(0.05);
            for (edge, now) in core.region_graph.traffic_counts().enumerate() {
                taken[edge] |= now < units[edge];
                if !taken[edge] {
                    units[edge] = now;
                }
            }
        }
        run_until(&mut core, 13, 0);

        let limit = |edge: usize| RoadAttributes::speed_kmh_of(core.region_graph.edge(edge).speed_limit);
        let level = |edge: usize| traffic_level(units[edge], limit(edge));
        let live: Vec<usize> =
            (0..edges).filter(|&edge| !core.region_graph.edge(edge).deleted).collect();
        // The level of the streets alone at a point: only one of 50 or more can bother there.
        let loud: Vec<usize> = live.iter().copied().filter(|&edge| level(edge) > 50).collect();
        let from_streets = |at: Vector2| {
            let heard = |&edge: &usize| {
                let line = &core.region_graph.edge(edge).physical_geometry;
                let off = line.windows(2).map(|ends| {
                    let [a, b] = [ends[0], ends[1]].map(|point| Vector2::new(point.x, point.z));
                    let share = (at - a).dot(b - a) / (b - a).length_squared().max(1e-6);
                    at.distance_to(a + (b - a) * share.clamp(0.0, 1.0))
                });
                level(edge) as f32 - off.fold(f32::MAX, f32::min) / 4.0
            };
            loud.iter().map(heard).fold(0.0, f32::max)
        };
        let mut fronts = vec![[0_u32; 3]; edges];
        let (mut households, mut over, mut streets_over) = (0, [0_u32; 3], 0);
        for building in &core.allocator.buildings {
            let kind = match building.zone_type {
                ZoneType::Residential => 0,
                ZoneType::Commercial => 1,
                _ => 2,
            };
            fronts[building.edge_idx][kind] += 1;
            if building.occupancy > 0 {
                let (gx, gz) = core.config.world_to_env_grid(building.center_x, building.center_y);
                let cell = core.noise.grid.get(gx.round() as usize, gz.round() as usize);
                let noise = cell.copied().unwrap_or(0.0);
                households += building.occupancy;
                if from_streets(Vector2::new(building.center_x, building.center_y)) > 50.0 {
                    streets_over += building.occupancy;
                }
                for (count, level) in over.iter_mut().zip([0.0, 50.0, 70.0]) {
                    if noise > level {
                        *count += building.occupancy;
                    }
                }
            }
        }
        let mut loudest = live.clone();
        loudest.sort_by_key(|&edge| (std::cmp::Reverse(level(edge)), std::cmp::Reverse(units[edge]), edge));
        let share = over.map(|count| 100.0 * f64::from(count) / f64::from(households));
        eprintln!(
            "NOISE residents={residents} roads={} units={} households={households} \
             over_0={:.1}% over_50={:.1}% over_70={:.1}% by_streets_over_50={:.1}%",
            loudest.len(),
            units.iter().map(|&units| u64::from(units)).sum::<u64>(),
            share[0],
            share[1],
            share[2],
            100.0 * f64::from(streets_over) / f64::from(households)
        );
        for &edge in &loudest[..10] {
            let [homes, shops, works] = fronts[edge];
            eprintln!(
                "NOISE   road {edge}: {} units, {} km/h, level {}, {:.0} m; homes {homes}, shops {shops}, other {works}",
                units[edge],
                limit(edge),
                level(edge),
                core.region_graph.edge(edge).physical_length
            );
        }
        // The cells a slot visits for one road: the box of its level's reach round each chord.
        let cells = |edge: usize| {
            let reach = f64::from(level(edge)) / 10.0;
            let chords = (f64::from(core.region_graph.edge(edge).physical_length) / 40.0).ceil();
            (2.0 * reach + 1.0) * (2.0 * reach + 2.0) * chords
        };
        let costliest = loudest.iter().copied().max_by(|&a, &b| cells(a).total_cmp(&cells(b))).unwrap();
        eprintln!("NOISE   largest slot: road {costliest}, about {:.0} cells", cells(costliest));
        for (what, kind) in [("home", 0), ("shopping", 1), ("works", 2)] {
            let mut streets: Vec<usize> = (0..edges)
                .filter(|&edge| fronts[edge][kind] * 2 > fronts[edge].iter().sum::<u32>())
                .collect();
            streets.sort_by_key(|&edge| (units[edge], edge));
            let at = |share: usize| streets[(streets.len() - 1) * share / 100];
            let of = |edge: usize| format!("{} units, level {}", units[edge], level(edge));
            let bothered = streets.iter().filter(|&&edge| level(edge) >= 50).count();
            let heavy = streets.iter().filter(|&&edge| units[edge] > 1_000).count();
            eprintln!(
                "NOISE   {what} streets: {}; quarter {}; middle {}; three quarters {}; nine tenths {}; \
                 most {}; {bothered} at 50 or more, {heavy} over 1,000 units",
                streets.len(),
                of(at(25)),
                of(at(50)),
                of(at(75)),
                of(at(90)),
                of(at(100))
            );
        }
    }
}
