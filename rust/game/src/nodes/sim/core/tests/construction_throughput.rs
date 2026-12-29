// SPDX-License-Identifier: GPL-3.0-or-later

//! Successful queued entry throughput, including physical placement and owner funding.

use super::*;
use std::time::Instant;

fn fixture(districts: usize) -> (SimCore, Vec<DemandSpawnAction>) {
    let mut core = test_core();
    add_test_border_road(&mut core);
    let template = core.region_graph.edges()[0].clone();
    // Each district has its own real outside connection. Increasing this workload grows
    // both placed homes and border routing; it is not a fixed-neighborhood locality test.
    for district in 1..districts {
        let x = (district % 32) as f32 * 256.0;
        let z = (district / 32) as f32 * 64.0;
        let start = Vector3::new(x, 0.0, z);
        let end = Vector3::new(x + 180.0, 0.0, z);
        let mut edge = template.clone();
        edge.start_node = core.region_graph.add_node(start, NodeType::Border);
        edge.end_node = core.region_graph.add_node(end, NodeType::Junction);
        edge.geometry = vec![start, end];
        edge.physical_geometry.clone_from(&edge.geometry);
        core.region_graph.add_edge(edge);
    }
    core.transit_network
        .lane_system
        .rebuild(&mut core.region_graph);
    core.transit_network
        .rebuild_cch_and_check(&core.region_graph);
    let home = register_parcel_test_asset(
        &mut core.allocator,
        "throughput_home",
        ZoneType::Residential,
    );
    let factory = register_parcel_test_asset(
        &mut core.allocator,
        "throughput_factory",
        ZoneType::Industrial,
    );
    // Each district's Street strokes on both sides of its street (`PARCEL-12` round p12-P1-3,
    // as `construction_execution_fixture`); its new free parcels that give the asset a plot are
    // the free land before and after them told apart, the first two factories of each kept.
    let mut homes = Vec::new();
    let mut factories = Vec::new();
    for district in 0..districts {
        let x = (district % 32) as f32 * 256.0;
        let z = (district / 32) as f32 * 64.0;
        for (zone, asset, start, end, keep) in [
            (ZoneType::Residential, &home, 10.0, 90.0, usize::MAX),
            (ZoneType::Industrial, &factory, 110.0, 170.0, 2),
        ] {
            let before: HashSet<LandId> = test_free_land(&core, zone, asset).into_iter().collect();
            for side in [-20.0, 20.0] {
                place_test_parcel_run_at(&mut core, zone, start + x, end + x, z + side);
            }
            let new = (test_free_land(&core, zone, asset).into_iter())
                .filter(|id| !before.contains(id))
                .take(keep)
                .map(|parcel_id| DemandSpawnAction {
                    parcel_id,
                    asset_id: asset.clone(),
                });
            if zone == ZoneType::Residential {
                homes.extend(new);
            } else {
                factories.extend(new);
            }
        }
    }
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    assert_eq!(factories.len(), districts * 2);
    for action in &homes {
        let before = core.allocator.buildings.len();
        execute_test_construction(&mut core, action, ZoneType::Residential, 1);
        assert_eq!(core.allocator.buildings.len(), before + 1);
    }
    (core, factories)
}

#[test]
#[ignore = "manual release throughput of successful physical projects; setup and planning slot separate"]
fn benchmark_successful_project_placement() {
    for districts in [1, 8, 64, 512] {
        let mut samples = [[0.0_f64; 3]; 5];
        let mut owner_equity = 0.0;
        for sample in &mut samples {
            let start = Instant::now();
            let (mut core, factories) = fixture(districts);
            sample[0] = start.elapsed().as_secs_f64() * 1_000.0;
            let homes = core.allocator.buildings.len();
            // One planning slot proves every queued factory's permit; each start then places.
            for (index, action) in factories.iter().enumerate() {
                core.pending_demand_spawns.push_back(
                    crate::simulation::economy::city_books::PendingDemandSpawnAction {
                        id: 0,
                        due_minute: 2 + index as u64,
                        zone_type: ZoneType::Industrial,
                        action: action.clone(),
                        planned_day_index: 1,
                        planned_minute_of_day: 0,
                        permit: Default::default(),
                        counted: false,
                    },
                );
            }
            let start = Instant::now();
            core.prove_construction_permits_for_test(1, 1);
            sample[1] = start.elapsed().as_secs_f64() * 1_000.0;
            assert!(
                core.pending_demand_spawns
                    .iter()
                    .all(|pending| pending.permit.granted().is_some())
            );
            let start = Instant::now();
            for index in 0..factories.len() {
                let minute = 2 + index as u16;
                assert_eq!(core.execute_pending_demand_spawns_for_minute(1, minute), 1);
                assert_eq!(core.allocator.buildings.len(), homes + index + 1);
            }
            sample[2] = start.elapsed().as_secs_f64() * 1_000.0;
            let placed = &core.allocator.buildings[homes..];
            assert!(placed.iter().all(|b| b.is_under_construction()
                && b.worker_count == 0
                && b.revenue == 0.0
                && b.operating_budget > 0.0));
            let catalog = core.demand.runtime_catalog();
            let profile = catalog.profile_for_id("food_processor_basic").unwrap();
            owner_equity = placed.iter().map(|b| f64::from(b.operating_budget)).sum();
            assert_eq!(
                owner_equity,
                placed.len() as f64
                    * f64::from(profile.zoned_startup_budget(
                        catalog,
                        core.demand.runtime_tuning().owa_import_price_multiplier
                    ))
            );
        }
        let median = |column| {
            let mut values = samples.map(|sample| sample[column]);
            values.sort_by(f64::total_cmp);
            values[2]
        };
        eprintln!(
            "successful_project_placement districts={districts} placed={} owner_equity={owner_equity:.2} setup_ms={:.3} planning_slot_ms={:.3} placement_ms={:.3}",
            districts * 2,
            median(0),
            median(1),
            median(2)
        );
    }
}
