// SPDX-License-Identifier: GPL-3.0-or-later

//! Focused routing and economy measurements; city setup is outside subsystem timing.

use super::PopulatedCity;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::types::TransitFlags;
use crate::simulation::pathing::cch::{
    CchBucketSource, CchBuckets, CchGraph, CchPathScratch, CchQueryScratch, RouteMetric,
};
use rand::{Rng, SeedableRng, rngs::StdRng};
use std::hint::black_box;
use std::io::Write;
use std::time::Instant;
use super::routing_benchmark_fixtures::{
    branch_poses, commit_city, prepare_graded_sites, profile_commits, profile_control,
    trunk_branch_end, trunk_branch_starts,
};

#[test]
#[ignore = "release populated routing benchmark; builds the requested city outside timing"]
fn benchmark_populated_cch_queries() {
    let residents = std::env::var("METRUM_CCH_BENCH_RESIDENTS")
        .map(|value| value.parse().unwrap())
        .unwrap_or(10_000);
    let city = PopulatedCity::build(residents);
    profile_cch(
        &format!("populated-{residents}"),
        &format!("{:?}", city.record()),
        &city.core.region_graph,
        &city.core.transit_network.cch_graph,
    );
}

#[test]
#[ignore = "release routing benchmark on a saved city's road graph (METRUM_CCH_GRAPH_SAVE)"]
fn benchmark_saved_cch_queries() {
    // Opened read-only; point it at a copy, never at a save in the active game profile.
    let path = std::env::var("METRUM_CCH_GRAPH_SAVE").expect("METRUM_CCH_GRAPH_SAVE");
    let graph = crate::simulation::save::load_road_graph(std::path::Path::new(&path)).unwrap();
    let cch = crate::simulation::pathing::cch::CchGraph::build(&graph);
    let label = std::path::Path::new(&path)
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    profile_cch(&label, "", &graph, &cch);
}

// Hierarchy size/build time, 4,096 mixed point queries and a car bucket batch. The query
// mix and seed are unchanged from the original populated benchmark for comparability.
fn profile_cch(label: &str, header: &str, graph: &RegionGraph, cch: &CchGraph) {
    let mut build_ms = Vec::new();
    for _ in 0..5 {
        let begin = Instant::now();
        black_box(CchGraph::build(graph));
        build_ms.push(begin.elapsed().as_secs_f64() * 1e3);
    }
    let (states, arcs) = cch.size();
    eprintln!(
        "CCH_HIERARCHY {}",
        serde_json::json!({ "label": label, "nodes": graph.node_count(),
            "edges": graph.edge_count(), "states": states, "arcs": arcs, "build_ms": build_ms })
    );
    // The car-congestion customization a quarter-hour job runs (`TRAFFIC-17`), into the
    // displaced metric's storage as the game does; weights built outside timing.
    let customizer = cch.congestion_customizer().unwrap();
    let weights: Vec<f32> = graph
        .edges()
        .iter()
        .enumerate()
        .flat_map(|(id, edge)| [edge.base_cost + (id % 7) as f32, edge.base_cost])
        .collect();
    let (mut spare, mut customize_ms) = (None, Vec::new());
    for _ in 0..21 {
        let weights = weights.clone();
        let begin = Instant::now();
        let metric = black_box(customizer.customize(weights, spare.take()));
        customize_ms.push(begin.elapsed().as_secs_f64() * 1e3);
        spare = Some(metric);
    }
    customize_ms.sort_by(f64::total_cmp);
    eprintln!(
        "CCH_CONGESTION {}",
        serde_json::json!({ "label": label, "customize_ms_median": customize_ms[10],
            "customize_ms_min": customize_ms[0], "customize_ms_max": customize_ms[20] })
    );
    let mut rng = StdRng::seed_from_u64(0x4e45_542d_3032);
    let queries: Vec<_> = (0..4096)
        .map(|i| {
            let start = rng.gen_range(0..graph.node_count() as u32);
            let end = rng.gen_range(0..graph.node_count() as u32);
            let arms = graph.node_adjacency(start);
            let edge = if i % 3 == 0 && !arms.is_empty() {
                arms[rng.gen_range(0..arms.len())]
            } else {
                usize::MAX
            };
            let mode = if i % 2 == 0 {
                TransitFlags::CAR
            } else {
                TransitFlags::FOOT
            };
            (start, end, edge, mode)
        })
        .collect();
    let mut costs = CchQueryScratch::default();
    let mut paths = CchPathScratch::default();
    costs.prepare(cch, graph);
    paths.prepare(cch, graph);
    let mut report = Vec::new();
    writeln!(report, "{header}").unwrap();
    for &(start, end, edge, mode) in &queries {
        let cost = cch.find_cost(start, end, edge, usize::MAX, graph, mode, &mut costs);
        let path = cch.find_path_in(
            start,
            end,
            edge,
            usize::MAX,
            graph,
            mode,
            RouteMetric::FreeFlow,
            &mut paths,
            None,
        );
        assert_eq!(cost.map(f32::to_bits), path.as_ref().map(|p| p.0.to_bits()));
        writeln!(
            report,
            "{start} {end} {edge} {mode} {:?}",
            path.map(|(cost, distance, nodes)| (cost.to_bits(), distance.to_bits(), nodes))
        )
        .unwrap();
    }
    if let Ok(path) = std::env::var("METRUM_CCH_QUERY_REPORT") {
        std::fs::write(path, &report).unwrap();
    }
    for materialize in [false, true] {
        let mut samples = Vec::new();
        for _ in 0..11 {
            let begin = Instant::now();
            for &(start, end, edge, mode) in &queries {
                if materialize {
                    black_box(cch.find_path_in(
                        start,
                        end,
                        edge,
                        usize::MAX,
                        graph,
                        mode,
                        RouteMetric::FreeFlow,
                        &mut paths,
                        None,
                    ));
                } else {
                    black_box(cch.find_cost(start, end, edge, usize::MAX, graph, mode, &mut costs));
                }
            }
            samples.push(begin.elapsed().as_secs_f64() * 1e6 / queries.len() as f64);
        }
        eprintln!(
            "CCH_POPULATED_BENCH {}",
            serde_json::json!({
                "label": label, "nodes": graph.node_count(), "edges": graph.edge_count(),
                "queries": queries.len(), "materialize": materialize, "samples_us": samples,
            })
        );
    }
    // Car buckets: 64 targets, each left on one of its roads, and 256 sources, a third of
    // them with an incoming road edge.
    let mut targets: Vec<_> = (0..64)
        .map(|_| {
            let node = rng.gen_range(0..graph.node_count() as u32);
            let arms = graph.node_adjacency(node);
            let exit = if arms.is_empty() {
                usize::MAX
            } else {
                arms[rng.gen_range(0..arms.len())]
            };
            (node, exit)
        })
        .collect();
    targets.sort_unstable();
    targets.dedup();
    let sources: Vec<_> = (0..256)
        .map(|i| {
            let start = rng.gen_range(0..graph.node_count() as u32);
            let arms = graph.node_adjacency(start);
            let edge = if i % 3 == 0 && !arms.is_empty() {
                arms[rng.gen_range(0..arms.len())]
            } else {
                usize::MAX
            };
            (start, edge)
        })
        .collect();
    let mut bucket_build_us = Vec::new();
    for _ in 0..5 {
        let begin = Instant::now();
        black_box(CchBuckets::build(cch, &targets, TransitFlags::CAR));
        bucket_build_us.push(begin.elapsed().as_secs_f64() * 1e6);
    }
    let buckets = CchBuckets::build(cch, &targets, TransitFlags::CAR);
    let mut source = CchBucketSource::default();
    source.prepare(&buckets, cch);
    let mut samples = Vec::new();
    for _ in 0..11 {
        let begin = Instant::now();
        for &(start, edge) in &sources {
            buckets.query_source(cch, start, edge, &mut source);
            black_box(buckets.cost(0, cch, &source));
        }
        samples.push(begin.elapsed().as_secs_f64() * 1e6 / sources.len() as f64);
    }
    eprintln!(
        "CCH_BUCKET_BENCH {}",
        serde_json::json!({ "label": label, "targets": targets.len(),
            "sources": sources.len(), "build_us": bucket_build_us, "source_us": samples })
    );
}

#[test]
#[ignore = "release bucket/RPHAST comparison on actual populated-city target sets"]
fn benchmark_populated_cch_batches() {
    use crate::simulation::economy::agents::{MODE_CAR, tick::BuildingTripEnds};
    use crate::simulation::economy::logistics::collect_connected_border_nodes;
    use crate::simulation::pathing::cch::{
        CchBucketSource, CchBuckets, RESTRICTED_BATCH_LANES, RestrictedBatchScratch,
        RestrictedScratch, RestrictedTargets,
    };
    use rayon::prelude::*;

    let residents = std::env::var("METRUM_CCH_BENCH_RESIDENTS")
        .map(|value| value.parse().unwrap())
        .unwrap_or(10_000);
    let mut city = PopulatedCity::build(residents);
    let graph = &city.core.region_graph;
    let network = &city.core.transit_network;
    let cch = &network.cch_graph;
    let allocator = &city.core.allocator;
    let capacities = &city.core.households.job_funding.capacities;
    let mut borders = Vec::new();
    collect_connected_border_nodes(graph, &mut borders);
    let mut homes: Vec<_> = (0..allocator.buildings.len())
        .into_par_iter()
        .filter(|&i| allocator.household_capacity(i) > 0)
        .flat_map_iter(|i| {
            BuildingTripEnds::origin(i, allocator, network, graph)
                .network_targets(MODE_CAR)
                .into_iter()
                .flatten()
        })
        .collect();
    homes.sort_unstable();
    homes.dedup();
    // Evenly sample the full city, without allowing its number of homes to dominate setup.
    let homes: Vec<_> = homes
        .iter()
        .step_by(homes.len().div_ceil(512).max(1))
        .copied()
        .collect();
    for workload in ["freight", "open_jobs", "dense_jobs"] {
        let target_collect_start = Instant::now();
        let targets: Vec<_> = allocator
            .buildings
            .par_iter()
            .enumerate()
            .filter(|&(i, building)| {
                if workload == "freight" {
                    return true;
                }
                !building.broken
                    && !building.economy_broken
                    && !building.is_deserted
                    && !building.is_under_construction()
                    && building.edge_idx != usize::MAX
                    && capacities.get(i).copied().unwrap_or(0)
                        > if workload == "open_jobs" {
                            building.worker_count
                        } else {
                            0
                        }
            })
            .flat_map_iter(|(i, _)| {
                // Node-only exits keep the comparison with the node-target RPHAST prototype.
                BuildingTripEnds::destination(i, allocator, network, graph)
                    .network_targets(MODE_CAR)
                    .into_iter()
                    .flatten()
                    .map(|(node, _)| node)
            })
            .collect();
        let target_collect_us = target_collect_start.elapsed().as_secs_f64() * 1e6;
        let sources: Vec<_> = if workload == "freight" {
            borders.iter().map(|&node| (node, usize::MAX)).collect()
        } else {
            homes.clone()
        };
        let begin = Instant::now();
        let bucket_targets: Vec<_> = targets.iter().map(|&node| (node, usize::MAX)).collect();
        let buckets = CchBuckets::build(cch, &bucket_targets, TransitFlags::CAR);
        let bucket_build_us = begin.elapsed().as_secs_f64() * 1e6;
        let begin = Instant::now();
        let restricted = RestrictedTargets::build(cch, &targets);
        let restricted_build_us = begin.elapsed().as_secs_f64() * 1e6;
        assert!(
            buckets
                .targets()
                .map(|(node, _)| node)
                .eq(restricted.targets().iter().copied())
        );
        let chunk_size = sources.len().div_ceil(rayon::current_num_threads()).max(1);
        let chunks: Vec<_> = sources.chunks(chunk_size).collect();
        let begin = Instant::now();
        let mut bucket_scratch: Vec<_> = chunks
            .iter()
            .map(|_| {
                let mut scratch = CchBucketSource::default();
                scratch.prepare(&buckets, cch);
                scratch
            })
            .collect();
        let bucket_scratch_prepare_us = begin.elapsed().as_secs_f64() * 1e6;
        let begin = Instant::now();
        let mut restricted_scratch: Vec<_> = chunks
            .iter()
            .map(|_| {
                let mut scratch = RestrictedScratch::default();
                restricted.prepare(cch, &mut scratch);
                scratch
            })
            .collect();
        let restricted_scratch_prepare_us = begin.elapsed().as_secs_f64() * 1e6;
        let blocked_chunks: Vec<_> = sources
            .chunks(chunk_size.div_ceil(RESTRICTED_BATCH_LANES) * RESTRICTED_BATCH_LANES)
            .collect();
        let begin = Instant::now();
        let mut blocked_scratch: Vec<_> = blocked_chunks
            .iter()
            .map(|_| {
                let mut scratch = RestrictedBatchScratch::default();
                restricted.prepare_batch(cch, &mut scratch);
                scratch
            })
            .collect();
        let blocked_scratch_prepare_us = begin.elapsed().as_secs_f64() * 1e6;
        let mut bits_differ = 0usize;
        let mut ceil_differ = 0usize;
        let mut max_delta = 0.0f32;
        let mut check_bucket = CchBucketSource::default();
        let mut check_restricted = RestrictedScratch::default();
        for &(start, incoming) in &sources {
            buckets.query_source(cch, start, incoming, &mut check_bucket);
            let costs = restricted.query(
                cch,
                start,
                incoming,
                TransitFlags::CAR,
                &mut check_restricted,
            );
            for (index, &cost) in costs.iter().enumerate() {
                let point = buckets.cost(index, cch, &check_bucket).unwrap_or(f32::INFINITY);
                assert_eq!(point.is_finite(), cost.is_finite());
                if point.to_bits() != cost.to_bits() {
                    bits_differ += 1;
                    ceil_differ += usize::from(point.ceil() != cost.ceil());
                    max_delta = max_delta.max((point - cost).abs());
                }
            }
            if incoming == usize::MAX {
                let full = cch.costs_from_each(&[start], graph, TransitFlags::CAR);
                for (&target, &cost) in restricted.targets().iter().zip(costs) {
                    assert_eq!(
                        cost.to_bits(),
                        full[0].cost_to(target).unwrap_or(f32::INFINITY).to_bits()
                    );
                }
            }
        }
        let mut check_blocked = RestrictedBatchScratch::default();
        for starts in sources.chunks(RESTRICTED_BATCH_LANES) {
            let blocked =
                restricted.query_batch(cch, starts, TransitFlags::CAR, &mut check_blocked);
            for (lane, &(start, incoming)) in starts.iter().enumerate() {
                for (target, &cost) in restricted
                    .query(
                        cch,
                        start,
                        incoming,
                        TransitFlags::CAR,
                        &mut check_restricted,
                    )
                    .iter()
                    .enumerate()
                {
                    assert_eq!(blocked[target][lane].to_bits(), cost.to_bits());
                }
            }
        }
        let mut measure = |kind: &str| {
            let mut samples = Vec::new();
            for _ in 0..11 {
                let begin = Instant::now();
                for _ in 0..8 {
                    if kind == "bucket" {
                        bucket_scratch.par_iter_mut().zip(&chunks).for_each(
                            |(scratch, sources)| {
                                for &(start, incoming) in *sources {
                                    buckets.query_source(cch, start, incoming, scratch);
                                    black_box(&*scratch);
                                }
                            },
                        );
                    } else if kind == "blocked" {
                        blocked_scratch
                            .par_iter_mut()
                            .zip(&blocked_chunks)
                            .for_each(|(scratch, sources)| {
                                for starts in sources.chunks(RESTRICTED_BATCH_LANES) {
                                    black_box(restricted.query_batch(
                                        cch,
                                        starts,
                                        TransitFlags::CAR,
                                        scratch,
                                    ));
                                }
                            });
                    } else {
                        restricted_scratch.par_iter_mut().zip(&chunks).for_each(
                            |(scratch, sources)| {
                                for &(start, incoming) in *sources {
                                    black_box(restricted.query(
                                        cch,
                                        start,
                                        incoming,
                                        TransitFlags::CAR,
                                        scratch,
                                    ));
                                }
                            },
                        );
                    }
                }
                samples.push(begin.elapsed().as_secs_f64() * 1e6 / 8.0);
            }
            samples
        };
        let bucket_us = measure("bucket");
        let restricted_us = measure("restricted");
        let blocked_us = measure("blocked");
        let mut point_us = Vec::new();
        if workload == "open_jobs" {
            let mut scratch: Vec<_> = chunks
                .iter()
                .map(|_| {
                    let mut query = CchQueryScratch::default();
                    query.prepare(cch, graph);
                    query
                })
                .collect();
            for _ in 0..11 {
                let begin = Instant::now();
                for _ in 0..8 {
                    scratch
                        .par_iter_mut()
                        .zip(&chunks)
                        .for_each(|(scratch, sources)| {
                            for &(start, incoming) in *sources {
                                for &target in restricted.targets() {
                                    black_box(cch.find_cost(
                                        start,
                                        target,
                                        incoming,
                                        usize::MAX,
                                        graph,
                                        TransitFlags::CAR,
                                        scratch,
                                    ));
                                }
                            }
                        });
                }
                point_us.push(begin.elapsed().as_secs_f64() * 1e6 / 8.0);
            }
        }
        let mut full_us = Vec::new();
        if workload == "freight" {
            for _ in 0..11 {
                let begin = Instant::now();
                black_box(cch.costs_from_each(&borders, graph, TransitFlags::CAR));
                full_us.push(begin.elapsed().as_secs_f64() * 1e6);
            }
        }
        eprintln!(
            "CCH_BATCH_BENCH {}",
            serde_json::json!({
                "residents": residents, "workload": workload, "sources": sources.len(),
                "targets": restricted.targets().len(), "closure": restricted.closure_len(),
                "states": RestrictedTargets::state_count(cch), "bucket_build_us": bucket_build_us,
                "target_collect_us": target_collect_us,
                "restricted_build_us": restricted_build_us, "bucket_us": bucket_us,
                "bucket_scratch_prepare_us": bucket_scratch_prepare_us,
                "restricted_scratch_prepare_us": restricted_scratch_prepare_us,
                "blocked_scratch_prepare_us": blocked_scratch_prepare_us, "blocked_us": blocked_us,
                "restricted_us": restricted_us, "full_us": full_us, "bits_differ": bits_differ,
                "point_us": point_us,
                "ceil_differ": ceil_differ, "max_delta": max_delta,
            })
        );
    }
    // Optional attribution starts after every unprofiled microbenchmark and city setup.
    // It uses existing phase logs; diagnostic times are never acceptance samples.
    if let Ok(hours) = std::env::var("METRUM_CCH_BENCH_DIAGNOSTIC_HOURS") {
        crate::debug::init();
        for _ in 0..hours.parse::<usize>().unwrap() {
            black_box(city.advance_hour());
        }
    }
}

#[test]
#[ignore = "release exact border-quote comparison; populated fixture setup excluded"]
fn benchmark_populated_border_quotes() {
    use crate::simulation::economy::definitions::{
        load_runtime_economy_catalog, load_runtime_economy_tuning,
    };
    use crate::simulation::economy::logistics::{ShipmentSystem, collect_connected_border_nodes};
    use rayon::prelude::*;

    let residents = std::env::var("METRUM_CCH_BENCH_RESIDENTS")
        .map(|value| value.parse().unwrap())
        .unwrap_or(10_000);
    let mut city = PopulatedCity::build(residents);
    let allocator = &city.core.allocator;
    let graph = &city.core.region_graph;
    let network = &mut city.core.transit_network;
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let mut borders = Vec::new();
    collect_connected_border_nodes(graph, &mut borders);
    let costs = network
        .cch_graph
        .costs_from_each(&borders, graph, TransitFlags::CAR);
    let mut quotes = vec![None; allocator.buildings.len()];
    let mut expected = quotes.clone();
    let mut logistics = ShipmentSystem::new();
    let cold = Instant::now();
    logistics.write_border_carrier_quotes(
        allocator,
        network,
        graph,
        &borders,
        &catalog,
        &tuning,
        &mut quotes,
    );
    let cold_us = cold.elapsed().as_secs_f64() * 1e6;
    for revision in 0..2 {
        if revision != 0 {
            for (i, lane) in network.lane_system.lanes.iter_mut().enumerate() {
                lane.live_frontage_delay_s = (i % 7) as f32 * 0.731;
            }
            network.publish_frontage_prices();
        }
        let original = |quotes: &mut [Option<f32>]| {
            quotes
                .par_iter_mut()
                .enumerate()
                .for_each(|(index, quote)| {
                    *quote = None;
                    if !catalog
                        .profile_by_runtime_id(
                            allocator.buildings[index].economy_profile_runtime_id,
                        )
                        .is_some_and(|profile| profile.worker_capacity > 0)
                    {
                        return;
                    }
                    *quote = borders
                        .iter()
                        .zip(&costs)
                        .filter_map(|(&border, costs)| {
                            allocator.freight_car_eta_from_border_costs(
                                border, index, costs, network, graph,
                            )
                        })
                        .min_by(f32::total_cmp)
                        .map(|seconds| {
                            // Original carrier formula, applied after the per-border ETA minimum.
                            let hours = f64::from(seconds) * 48.0
                                / tuning.operational_clock.seconds_per_day;
                            tuning.logistics.dispatch_fee_currency
                                + (hours * f64::from(tuning.logistics.vehicle_hour_cost_currency))
                                    as f32
                        });
                })
        };
        let mut before = Vec::new();
        let mut after = Vec::new();
        for sample in 0..11 {
            // Alternate order so a persistent cache-temperature advantage is not credited.
            for candidate in if sample % 2 == 0 {
                [false, true]
            } else {
                [true, false]
            } {
                let start = Instant::now();
                for _ in 0..4 {
                    if candidate {
                        logistics.write_border_carrier_quotes(
                            allocator,
                            network,
                            graph,
                            &borders,
                            &catalog,
                            &tuning,
                            &mut quotes,
                        );
                        black_box(&quotes);
                    } else {
                        original(&mut expected);
                        black_box(&expected);
                    }
                }
                let elapsed = start.elapsed().as_secs_f64() * 1e6 / 4.0;
                if candidate {
                    after.push(elapsed);
                } else {
                    before.push(elapsed);
                }
            }
        }
        assert!(
            quotes
                .iter()
                .zip(&expected)
                .all(|(a, b)| a.map(f32::to_bits) == b.map(f32::to_bits))
        );
        eprintln!(
            "BORDER_QUOTE_BENCH {}",
            serde_json::json!({"residents":residents,
            "buildings":quotes.len(),"borders":borders.len(),"revision":revision,
            "cold_us":cold_us,"original_us":before,"minimum_us":after,"bits_equal":true})
        );
    }
}

#[test]
#[ignore = "release populated funding attribution; fixture and frames excluded"]
fn benchmark_populated_funding_preparation() {
    use crate::simulation::economy::definitions::{
        load_runtime_economy_catalog, load_runtime_economy_tuning,
    };

    let residents = std::env::var("METRUM_CCH_BENCH_RESIDENTS")
        .map(|value| value.parse().unwrap())
        .unwrap_or(10_000);
    let repeats = std::env::var("METRUM_ECON_BENCH_REPEATS")
        .map(|value| value.parse().unwrap())
        .unwrap_or(44);
    let mut city = PopulatedCity::build(residents);
    let core = &mut city.core;
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let service = core.service_funding_by_building();
    let mut samples = Vec::with_capacity(repeats);
    let before = core.logistics.node_cache_counts_for_test();
    profile_control("enable");
    for _ in 0..repeats {
        // A new published price revision reproduces the live census's conservative
        // invalidation while keeping the exact household and firm inputs fixed.
        core.transit_network.frontage_delay_revision += 1;
        let start = Instant::now();
        core.households.job_funding.refresh(
            &core.allocator,
            &core.households.households,
            &mut core.logistics,
            &core.transit_network,
            &core.region_graph,
            &catalog,
            &tuning,
            &core.fiscal_policy,
            &service,
            core.treasury.balance,
            60,
        );
        samples.push(start.elapsed().as_secs_f64() * 1000.0);
        black_box(&core.households.job_funding.capacities);
    }
    profile_control("disable");
    let after = core.logistics.node_cache_counts_for_test();
    let counts = std::array::from_fn::<_, 3, _>(|i| after[i] - before[i]);
    eprintln!(
        "FUNDING_PREPARATION_BENCH {}",
        serde_json::json!({
        "residents":residents,"samples_ms":samples,"node_requests_hits_replacement_misses":counts})
    );
}

#[test]
#[ignore = "release hourly boundary-frame attribution with ordinary intervening simulation"]
fn benchmark_populated_hour_boundaries() {
    profile_populated_boundaries(false);
}

#[test]
#[ignore = "release midnight boundary-frame attribution with ordinary intervening simulation"]
fn benchmark_populated_midnight_boundaries() {
    profile_populated_boundaries(true);
}

fn profile_populated_boundaries(midnight: bool) {
    use super::super::frame::FRAME_DT_S;
    use crate::simulation::core::time::TimeSystem;

    struct DailyProfile {
        armed: bool,
    }
    impl super::super::frame::EconomyObserver for DailyProfile {
        fn hourly_economy(&mut self, _core: &super::SimCore) {
            // At midnight the existing observer fires after the operational hour and
            // immediately before daily settlement. Leave fixture/intervening hours off.
            if self.armed {
                profile_control("enable");
            }
        }
    }
    let daily_only = midnight && std::env::var_os("METRUM_ECON_PROFILE_DAILY_ONLY").is_some();

    let residents = std::env::var("METRUM_CCH_BENCH_RESIDENTS")
        .map(|value| value.parse().unwrap())
        .unwrap_or(30_000);
    let mut city = PopulatedCity::build(residents);
    crate::debug::init();
    // Debug channels stay quiet outside the sampled boundary frames.
    let diagnostics = crate::debug::mask();
    crate::debug::set_mask(0);
    let count = std::env::var("METRUM_ECON_BENCH_REPEATS")
        .map(|value| value.parse().unwrap())
        .unwrap_or(if midnight { 3 } else { 23 });
    let mut samples = Vec::with_capacity(count);
    let before = city.core.logistics.node_cache_counts_for_test();
    let building_before = city.core.logistics.building_cache_counts_for_test();
    let customer_before = city
        .core
        .households
        .job_funding
        .customers
        .refresh_counts_for_test();
    let business_before = city
        .core
        .households
        .job_funding
        .business
        .quote_counts_for_test();
    let causes_before = city
        .core
        .households
        .job_funding
        .business
        .rejection_causes_for_test();
    let supply_before = city
        .core
        .households
        .job_funding
        .input_supply
        .search_counts_for_test();
    let access_before = city
        .core
        .households
        .job_funding
        .customers
        .access_resamples_for_test();
    while samples.len() < count {
        let time = &city.core.time;
        // Preview the exact clock calculation without changing the actual simulation.
        let mut preview = TimeSystem {
            time_elapsed: time.time_elapsed,
            speed_multiplier: time.speed_multiplier,
            day_index: time.day_index,
            minute_of_day: time.minute_of_day,
            seconds_per_day: time.seconds_per_day,
        };
        let boundary = preview
            .process_delta(FRAME_DT_S)
            .iter_elapsed_minutes()
            .any(|(_, minute)| {
                if midnight {
                    minute == 0
                } else {
                    minute != 0 && minute % 60 == 0
                }
            });
        if boundary {
            crate::debug::set_mask(diagnostics);
            if !daily_only {
                profile_control("enable");
            }
        }
        let frame = if daily_only {
            city.core
                .step_frame_observed(FRAME_DT_S, &mut DailyProfile { armed: boundary })
        } else {
            city.core.step_frame(FRAME_DT_S)
        };
        if boundary {
            profile_control("disable");
            crate::debug::set_mask(0);
            assert_eq!(frame.hourly_ticks, 1);
            assert_eq!(frame.daily_ticks, usize::from(midnight));
            samples.push(if midnight {
                frame.daily_ms
            } else {
                frame.hourly_ms
            });
        }
    }
    // Sampling includes the one agent frame immediately before each hourly tick; the other
    // movement frames and fixture setup are excluded. Midnight also samples its preceding
    // operational hour unless DAILY_ONLY arms from the existing end-of-hour observer.
    // These are diagnostic timings, not unprofiled acceptance runs.
    let after = city.core.logistics.node_cache_counts_for_test();
    let counts = std::array::from_fn::<_, 3, _>(|i| after[i] - before[i]);
    let building_after = city.core.logistics.building_cache_counts_for_test();
    let building_counts =
        std::array::from_fn::<_, 4, _>(|i| building_after[i] - building_before[i]);
    let customer_after = city
        .core
        .households
        .job_funding
        .customers
        .refresh_counts_for_test();
    let customer_counts =
        std::array::from_fn::<_, 7, _>(|i| customer_after[i] - customer_before[i]);
    let business_after = city
        .core
        .households
        .job_funding
        .business
        .quote_counts_for_test();
    let business_counts =
        std::array::from_fn::<_, 3, _>(|i| business_after[i] - business_before[i]);
    let causes_after = city
        .core
        .households
        .job_funding
        .business
        .rejection_causes_for_test();
    let rejection_causes = std::array::from_fn::<_, 5, _>(|i| causes_after[i] - causes_before[i]);
    let supply_after = city
        .core
        .households
        .job_funding
        .input_supply
        .search_counts_for_test();
    let supply_counts = std::array::from_fn::<_, 6, _>(|i| supply_after[i] - supply_before[i]);
    eprintln!(
        "BOUNDARY_BENCH {}",
        serde_json::json!({
        "residents":residents,"midnight":midnight,"daily_only_profile":daily_only,"samples_ms":samples,
        "node_requests_hits_replacement_misses_all_intervening_frames":counts,
        "building_requests_hits_replacement_misses_stale_all_intervening_frames":building_counts,
        "business_prechecks_rejected_added_rejects_all_intervening_frames":business_counts,
        "business_rejected_accounts_quantity_finance_free_carrier_all_intervening_frames":rejection_causes,
        "supply_nearest_candidates_routes_regions_reused_retries_all_intervening_frames":supply_counts,
        "customer_access_resamples_all_intervening_frames":city.core.households.job_funding.customers.access_resamples_for_test() - access_before,
        "customer_refreshes_retained_budget_network_home_geometry_price_all_intervening_frames":customer_counts})
    );
    eprintln!("boundary final {:?}", city.record());
}

#[test]
#[ignore = "release populated work-count attribution; compares 10k/30k growth"]
fn benchmark_populated_work_counts() {
    use crate::debug::work::{WORK_COUNT, WORK_NAMES, snapshot};

    let residents = std::env::var("METRUM_CCH_BENCH_RESIDENTS")
        .map(|value| value.parse().unwrap())
        .unwrap_or(10_000);
    // One demand-hour day plus the benchmark's ten settlement days.
    let days = std::env::var("METRUM_ECON_WORK_DAYS")
        .map(|value| value.parse().unwrap())
        .unwrap_or(11);
    // Each live planning pass is checked against a full book fingerprint unless skipped.
    if std::env::var_os("METRUM_SKIP_PASS_VERIFY").is_some() {
        crate::simulation::economy::demand::VERIFY_LIVE_PASSES
            .store(false, std::sync::atomic::Ordering::Relaxed);
    }
    let mut city = PopulatedCity::build(residents);
    // METRUM_DEBUG_FILTER=economy_phases adds aggregate phase timings after the build.
    crate::debug::init();
    let scale = |city: &PopulatedCity| {
        serde_json::json!({
        "buildings":city.core.allocator.buildings.len(),
        "households":city.core.households.households.len()})
    };
    let initial = scale(&city);
    let mut totals = [0u64; WORK_COUNT];
    for day in 0..days {
        let before = snapshot();
        let mut hourly_ms = 0.0;
        let daily_ms = loop {
            let hour = city.advance_hour();
            hourly_ms += hour.hourly.as_secs_f64() * 1000.0;
            if let Some(daily) = hour.daily {
                break daily.as_secs_f64() * 1000.0;
            }
        };
        let after = snapshot();
        let counts: serde_json::Map<_, _> = WORK_NAMES
            .iter()
            .zip(before.iter().zip(after))
            .map(|(name, (before, after))| (name.to_string(), (after - before).into()))
            .collect();
        for (total, (before, after)) in totals.iter_mut().zip(before.iter().zip(after)) {
            *total += after - before;
        }
        eprintln!(
            "WORK_DAY {}",
            serde_json::json!({"residents":residents,"day":day,
            "hourly_ms":hourly_ms,"daily_ms":daily_ms,"counts":counts})
        );
    }
    let totals: serde_json::Map<_, _> = WORK_NAMES
        .iter()
        .zip(totals)
        .map(|(name, total)| (name.to_string(), total.into()))
        .collect();
    eprintln!(
        "WORK_TOTAL {}",
        serde_json::json!({"residents":residents,"days":days,
        "initial":initial,"final":scale(&city),"counts":totals})
    );
    eprintln!("work final {:?}", city.record());
}

// ROAD-68-G: one player road commit on a populated city, stage by stage. Tiers are residents
// (`METRUM_COMMIT_TIERS`, default 0,1300,13000); 0 is the street grid of a 1,300-resident side
// without lots (the populated 1,300 city is one block wider, `ROAD-68-K24`). Each sample
// branches a 120 m road off a border trunk west of the grid, splitting the trunk into a T
// junction, which changes the routing topology. City setup is never timed.
// `ROAD-68-K22`: each populated tier loads its city from this binary's saved snapshot
// (`commit_city`); `COMMIT_FIXTURE` says where each city came from, `COMMIT_SETUP` where the
// untimed setup went, and `COMMIT_PRODUCTS` lists the products two runs must share bitwise.
// `ROAD-68-K24` (open question 50): the test-only checks are off, as in the economy runners, so
// the reported stages and frames hold no verification work. `ROAD-68-G` part 8: the first frame
// after the commit starts at once, or with `METRUM_COMMIT_NEXT_TICK=frame` one frame after the
// commit returned, as the sim thread steps it (question 58); `jobs` lists each background job
// that ran in the sample (spawn site, start, end, ms since the click).
#[test]
#[ignore = "release ROAD-68-G commit breakdown; loads or builds the requested cities outside timing"]
fn benchmark_populated_commit_breakdown() {
    crate::nodes::sim::core::populated_city::contract_fixtures::timing_mode();
    for residents in commit_tiers() {
        let started = Instant::now();
        let (mut core, mut fixture) = commit_city(residents);
        fixture["city_s"] = started.elapsed().as_secs_f64().into();
        eprintln!("COMMIT_FIXTURE {fixture}");
        let products = profile_commits(residents, &mut core, true);
        eprintln!("COMMIT_PRODUCTS {products}");
    }
}

// `TERRAIN-07-E`'s populated frame paths (`terrain.md` T21, T27 (d)): each tier's
// commit-breakdown edits (the 120 m branches off the border trunk, `commit_trunk_branch`)
// replayed as drags of eight poses on the road tool's preview, a frame a pose, as
// `drag_and_click` runs them: clicked at once and undone, then dragged again, converged, clicked
// and undone; per frame its graded terrain work, then the commits' (the shown tiles adopted by
// inputs, the rest baked) and the undos' (the kept tiles), each the stage's wall clock. The stroke is then committed again, untimed,
// and the next sample follows on that city. Cities as the breakdown loads them
// (`METRUM_PERF_CACHE`, `METRUM_COMMIT_TIERS`). Set the workers with RAYON_NUM_THREADS. Round 3:
// every timed call's span and, per tier, the spawned background jobs' spans on the same clock
// (`GRADED_POPULATED_JOBS`, `thread_pools::spans`), to place a stall against the work beside it.
#[test]
#[ignore = "release TERRAIN-07-E populated drags; loads or builds the requested cities outside timing"]
fn benchmark_populated_graded_drags() {
    // As the breakdown (question 50 (a)): no test-only checks in the timed frames.
    crate::nodes::sim::core::populated_city::contract_fixtures::timing_mode();
    for residents in commit_tiers() {
        let started = Instant::now();
        let (mut core, mut fixture) = commit_city(residents);
        fixture["city_s"] = started.elapsed().as_secs_f64().into();
        eprintln!("COMMIT_FIXTURE {fixture}");
        core.precompute_road_mesh_data();
        prepare_graded_sites(&mut core);
        crate::thread_pools::spans::start();
        for (sample, start) in trunk_branch_starts(&core).into_iter().enumerate() {
            let end = trunk_branch_end(&core, start);
            let mut record = graded_drag(&mut core, start, end);
            record["residents"] = residents.into();
            record["sample"] = sample.into();
            record["buildings"] = core.allocator.buildings.len().into();
            record["workers"] = crate::thread_pools::install(rayon::current_num_threads).into();
            eprintln!("GRADED_POPULATED_DRAG {record}");
        }
        // Untimed: the last rebuild ends before its span is taken.
        core.transit_network.settle_cch();
        let jobs: Vec<_> = crate::thread_pools::spans::take()
            .into_iter()
            .map(|(at, start, end)| {
                use crate::thread_pools::spans::ms;
                serde_json::json!([format!("{}:{}", at.file(), at.line()), ms(start), ms(end)])
            })
            .collect();
        eprintln!(
            "GRADED_POPULATED_JOBS {}",
            serde_json::json!({"residents": residents, "jobs": jobs})
        );
    }
}

// A timed call's span on the benchmark clock (`thread_pools::spans::ms`).
fn span_ms(start: Instant) -> serde_json::Value {
    use crate::thread_pools::spans::ms;
    serde_json::json!([ms(start), ms(Instant::now())])
}

// One 1 + 1 stroke from `start` to `end` as the timed drags and clicks of `drag_and_click`
// (T27 (d)), then committed again untimed (see `benchmark_populated_graded_drags`); the poses
// are `branch_poses`'.
fn graded_drag(
    core: &mut crate::nodes::sim::core::state::SimCore,
    start: godot::prelude::Vector3,
    end: godot::prelude::Vector3,
) -> serde_json::Value {
    use crate::nodes::sim::core::road_commit::RoadCommitRequest;
    use crate::nodes::sim::core::tests::graded_stage_fixtures::drag_and_click;
    let poses = branch_poses(core, start, end);
    let mut record = drag_and_click(core, &poses, [1, 1]);
    core.benchmark_mode = true;
    let called = Instant::now();
    let outcome = core.commit_road(
        RoadCommitRequest {
            points: poses[poses.len() - 1].clone(),
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview: None,
        },
        called,
        Default::default(),
    );
    record["recommit_span_ms"] = span_ms(called);
    assert!(outcome.committed, "{}", outcome.rejection);
    record
}

// `ROAD-68-K22`: generates and checks this binary's saved commit-breakdown cities for
// `METRUM_COMMIT_TIERS` in `METRUM_PERF_CACHE`, so a timing session only loads them.
#[test]
#[ignore = "release ROAD-68-K22 commit breakdown city snapshots; generation and exact continuation"]
fn benchmark_populated_commit_prepare() {
    crate::nodes::sim::core::populated_city::contract_fixtures::timing_mode();
    for residents in commit_tiers()
        .into_iter()
        .filter(|&residents| residents > 0)
    {
        let (prepared, key) =
            crate::nodes::sim::core::populated_city::snapshot_fixtures::ensure_commit_snapshot(residents, &crate::nodes::sim::core::populated_city::contract_fixtures::cache_dir());
        eprintln!(
            "COMMIT_PREPARE {}",
            serde_json::json!({"residents": residents, "key": key,
                "land": super::LAND_NAME,
                "generation_s": prepared.generation.map(|value| value.as_secs_f64()),
                "generator": prepared.generator})
        );
    }
}

// `ROAD-68-K22`: the breakdown on a city loaded from its snapshot has the products of the
// breakdown on the city built in the run, bitwise, on the 2,000-resident city.
#[test]
#[ignore = "release ROAD-68-K22 snapshot equivalence; builds the city twice and loads it"]
// Runtime guard: the ignored check must still compile in a debug test build.
#[allow(clippy::assertions_on_constants)]
fn commit_breakdown_products_survive_the_snapshot() {
    assert!(
        !cfg!(debug_assertions),
        "run the snapshot equivalence check in a release test build"
    );
    let residents = 2_000;
    // Beside the other snapshots, not on the tmpfs temp directory.
    let cache_dir = crate::nodes::sim::core::populated_city::contract_fixtures::cache_dir().join(format!(
        "commit_snapshot_check_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock must be after Unix epoch")
            .as_nanos()
    ));
    let built = profile_commits(
        residents,
        &mut PopulatedCity::build(residents).core,
        true,
    );
    let (prepared, _) = crate::nodes::sim::core::populated_city::snapshot_fixtures::ensure_commit_snapshot(residents, &cache_dir);
    assert!(prepared.generation.is_some());
    let mut loaded = crate::nodes::sim::core::populated_city::snapshot_fixtures::load_commit_snapshot(residents, &cache_dir).core;
    std::fs::remove_dir_all(&cache_dir).expect("remove the temporary snapshot directory");
    assert_eq!(built, profile_commits(residents, &mut loaded, true));
}

fn commit_tiers() -> Vec<u32> {
    std::env::var("METRUM_COMMIT_TIERS")
        .map(|value| {
            value
                .split(',')
                .map(|t| t.trim().parse().unwrap())
                .collect()
        })
        .unwrap_or_else(|_| vec![0, 1_300, 13_000])
}
