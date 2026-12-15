// SPDX-License-Identifier: GPL-3.0-or-later

//! The extension's Rayon work never reaches Rayon's global pool (`CODE-17`).
//!
//! The extension disables the global pool when it loads, so work started outside
//! `thread_pools::install`/`spawn` panics where it starts. This test binary keeps its global
//! pool, because most tests call Rayon code from their own thread, and Rayon can disable it
//! only once per process. The check therefore re-runs this binary as a child process that
//! disables the pool first and then drives, from its main thread, the core functions that
//! Godot's main thread calls, the simulation thread and spawned jobs.

use super::*;
use crate::nodes::sim::core::{RoadCommitAck, RoadCommitRequest};
use crate::nodes::sim::render::car_visual::CarVisualSmoother;
use crate::simulation::economy::fiscal::POLICY_COMMERCIAL_PROPERTY_TAX;
use crate::simulation::network::graph::RoadParking;
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::zoning::ZoneType;
use crate::simulation::zoning::profiles::ZoneDensity;
use glam::DVec2;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Duration;

const CHILD: &str = "bridge_entry_points_in_a_process_without_a_global_pool";
const CHILD_MARKER: &str = "METRUM_CODE17_GLOBAL_POOL_CHILD";
const FRAME_DT_S: f64 = 1.0 / 60.0;
const WORLD_M: f32 = 2048.0;
// The trunk starts this far inside the terrain edge, so it connects to the border.
const BORDER_INSET_M: f32 = 1.0;
const CROSS_STREETS_X_M: [f32; 3] = [-200.0, 0.0, 200.0];
const COAL_POWER_PLANT: &str = "kuopio-test:building.power.power_plant_1";
const FARM: &str = "kuopio-test:building.agricultural.grain_farm_1";
const WAIT: Duration = Duration::from_secs(120);

#[test]
fn bridge_entry_points_never_use_the_global_pool() {
    let module = module_path!()
        .split_once("::")
        .map_or(module_path!(), |(_, path)| path);
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            format!("{module}::{CHILD}").as_str(),
            "--exact",
            "--include-ignored",
            "--test-threads=1",
            "--nocapture",
        ])
        .env(CHILD_MARKER, "1")
        .output()
        .expect("the test binary must start a copy of itself");
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.status.success() && log.contains("1 passed"),
        "the child process without a global pool failed:\n{log}"
    );
}

#[test]
#[ignore = "run in its own process by bridge_entry_points_never_use_the_global_pool"]
fn bridge_entry_points_in_a_process_without_a_global_pool() {
    // Disabling lasts for the whole process, so never in the suite's own.
    if std::env::var_os(CHILD_MARKER).is_none() {
        return;
    }
    assert!(
        crate::thread_pools::disable_global_pool(),
        "the global pool started before the test disabled it"
    );
    // The net is armed: any Rayon work outside the shared pool now panics.
    assert!(catch_unwind(rayon::current_num_threads).is_err());

    let mut entries = Entries::default();
    let mut town = starting_a_town(&mut entries);
    editing_a_town(&mut entries, &mut town);
    loading_a_save(&mut entries, &mut town);
    running_the_node_threads(&mut entries, town);
    new_worlds(&mut entries);
    a_benchmark_city(&mut entries);
    assert!(
        entries.failed.is_empty(),
        "entry points that panicked (\"The global thread pool has not been initialized\" above \
         names one that bypassed the shared pool): {:?}",
        entries.failed
    );
}

// Runs each entry point on its own, so one run names every entry point that panicked.
#[derive(Default)]
struct Entries {
    failed: Vec<&'static str>,
}

impl Entries {
    fn run<T>(&mut self, name: &'static str, entry: impl FnOnce() -> T) -> Option<T> {
        let result = catch_unwind(AssertUnwindSafe(entry));
        if result.is_err() {
            self.failed.push(name);
        }
        result.ok()
    }
}

fn assets_installed(core: &mut SimCore) {
    crate::nodes::sim::core::install_town_assets(core);
}

fn committed(core: &mut SimCore, (x0, z0): (f32, f32), (x1, z1): (f32, f32)) {
    let outcome = core.commit_road(
        RoadCommitRequest {
            points: vec![Vector3::new(x0, 0.0, z0), Vector3::new(x1, 0.0, z1)],
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview: None,
        },
        Instant::now(),
        Default::default(),
    );
    assert!(outcome.committed, "{}", outcome.rejection);
}

// Zones both sides of the street from `from` to `to` with the zone's low land use: one Street
// stroke a side 12 m off the centreline through the paint's line step (`SimCore::zone_stretch`),
// the parcel form of the cell brush this town used before `PARCEL-12` round p12-P1-7.
fn zoned(core: &mut SimCore, zone_type: ZoneType, from: DVec2, to: DVec2) {
    use crate::simulation::parcels::frontage::LineValue;
    use crate::simulation::parcels::land_use::LandUse;
    let land_use = LandUse::of_zoning(zone_type, ZoneDensity::Low).unwrap();
    let along = (to - from).normalize();
    let across = DVec2::new(-along.y, along.x) * 12.0;
    let mm = |p: DVec2| [(p.x * 1000.0).round() as i64, (p.y * 1000.0).round() as i64];
    for side in [across, -across] {
        let written = core.zone_stretch(mm(from + side), mm(to + side), LineValue::Land(land_use));
        assert!(matches!(written, Some(Ok(_))), "{zone_type:?} beside the street: {written:?}");
    }
}

fn new_core() -> SimCore {
    SimCore::new(WorldConfig::new(WORLD_M, WORLD_M, 40.0, 10.0))
}

// SimulationNode::init's sequence, then the player's first tools and a day of growth: road
// commits, the border connection, parcel paint, a funded service building and policy changes.
fn starting_a_town(e: &mut Entries) -> SimCore {
    let mut core = new_core();
    e.run("init", || {
        core.precompute_road_mesh_data();
        core.build_snapshot();
        core.publish_road_tool_view().unwrap();
    });
    e.run("asset packs", || assets_installed(&mut core));

    let border_x = BORDER_INSET_M - core.heightmap.half_world_extents().0;
    e.run("road commits", || {
        committed(&mut core, (border_x, 0.0), (300.0, 0.0));
        for x in CROSS_STREETS_X_M {
            committed(&mut core, (x, -250.0), (x, 250.0));
        }
    });
    e.run("border connection", || {
        let border_y = core.heightmap.sample_height_world(border_x, 0.0);
        let border = core.check_border_candidate_internal(Vector3::new(border_x, border_y, 0.0));
        core.set_border_connection_internal(border as i32);
        // The bridge publishes the lengthened road at once (`ROAD-121`).
        core.finalize_network_render_products();
        core.fit_lanes_to_road_surface();
    });
    e.run("parcel paint", || {
        // the publication brings the book up to the roads
        core.adopt_pending_cell_lots();
        core.finalize_network_render_products();
        for (x, zone_type) in CROSS_STREETS_X_M.into_iter().zip([
            ZoneType::Residential,
            ZoneType::Residential,
            ZoneType::Industrial,
        ]) {
            for (start, end) in [(-210.0, -30.0), (30.0, 210.0)] {
                let x = f64::from(x);
                zoned(
                    &mut core,
                    zone_type,
                    DVec2::new(x, start),
                    DVec2::new(x, end),
                );
            }
        }
        zoned(
            &mut core,
            ZoneType::Commercial,
            DVec2::new(30.0, 0.0),
            DVec2::new(170.0, 0.0),
        );
    });
    e.run("service building and funding", || {
        let plant = core
            .place_service_building_internal(COAL_POWER_PLANT, -560.0, 8.0)
            .expect("power plant placement");
        let building = &core.allocator.buildings[plant];
        let (x, z) = (building.center_x, building.center_y);
        assert!(core.set_building_service_funding_override_at(x, z, "electricity", 0.1));
        assert!(core.set_service_funding(SERVICE_POLICY_ELECTRICITY, 0.8));
    });
    e.run("fiscal policy and cheat", || {
        assert!(core.set_fiscal_policy_value(POLICY_COMMERCIAL_PROPERTY_TAX, 12.0));
        core.apply_money_and_max_demand_cheat(1.0e6);
    });
    e.run("explicit industry", || {
        let farm = core
            .place_industry_building_internal(FARM, -900.0, 8.0)
            .expect("farm placement");
        let back = core.allocator.building_sites[farm]
            .lot_footprint_world
            .iter()
            .map(|point| point.y)
            .fold(f32::NEG_INFINITY, f32::max);
        let origin = Vector2::new(-910.0, back + 1.0);
        let field = [(0.0, 0.0), (200.0, 0.0), (200.0, 200.0), (0.0, 200.0)]
            .map(|(x, z)| origin + Vector2::new(x, z));
        core.commit_field_polygon_internal(farm, field.to_vec())
            .expect("grain field");
        let pending = core
            .place_industry_building_internal(FARM, -900.0, -40.0)
            .expect("second farm placement");
        assert!(core.cancel_pending_industry_building_internal(pending));
    });
    e.run("snapshot", || core.build_snapshot());

    e.run("a day of frames", || {
        core.time.speed_multiplier = 32.0;
        let day = core.time.day_index;
        for _ in 0..20_000 {
            if core.time.day_index > day {
                break;
            }
            core.step_frame(FRAME_DT_S);
        }
        assert!(core.time.day_index > day);
        assert!(!core.allocator.buildings.is_empty() && !core.agents.is_empty());
    });
    core
}

// Edits Godot's main thread makes under the core lock, each followed by the snapshot refresh
// the node does after it, and the per-frame render calls.
fn editing_a_town(e: &mut Entries, core: &mut SimCore) {
    e.run("water reflection bridge", || {
        let directions = [
            Vector3::new(-0.25, -1.0, 0.0).normalized(),
            Vector3::new(0.25, -1.0, 0.0).normalized(),
        ];
        let levels = super::super::water_api::first_water_surfaces_for_rays(
            core,
            Vector3::new(0.0, 500.0, 0.0),
            &directions,
            1_000.0,
        );
        assert_eq!(levels.len(), directions.len());
    });
    e.run("cell chunks", || {
        core.prepare_stale_cell_chunks_internal();
        core.prepare_requested_cell_chunk((0, 0), core.terrain_payload_global_generation);
    });
    e.run("surface ray", || {
        core.intersect_world_surface_internal(
            Vector3::new(0.0, 500.0, 50.0),
            Vector3::new(0.0, -1.0, 0.0),
        )
    });
    e.run("edge flags", || {
        let edge = (0..core.region_graph.edge_count())
            .find(|&edge| {
                core.region_graph
                    .get_edge(edge)
                    .is_some_and(|edge| !edge.deleted)
            })
            .unwrap() as i32;
        core.set_no_building_spawn_internal(edge, true);
        core.set_no_building_spawn_internal(edge, false);
        core.set_vehicle_frontage_access_internal(edge, 1);
        // Each class change publishes its road's pieces at once (`ROAD-121`).
        core.set_edge_class_internal(edge, 1);
        core.finalize_network_render_products();
        core.set_edge_class_internal(edge, 0);
        core.finalize_network_render_products();
        core.build_snapshot();
    });
    // The junction lane editor: each rule edit publishes its arms' paint at once (`ROAD-120`).
    e.run("lane rules", || {
        let graph = &core.region_graph;
        let live_arms = |node: u32| -> Vec<i32> {
            let arms = graph.node_adjacency(node).iter();
            arms.filter(|&&edge| !graph.edge(edge).deleted)
                .map(|&edge| edge as i32)
                .collect()
        };
        let (node, arms) = (0..graph.node_count() as u32)
            .map(|node| (node, live_arms(node)))
            .find(|(_, arms)| arms.len() >= 3)
            .unwrap();
        core.set_lane_connection_internal(node, arms[0], 0, arms[1], 0);
        core.finalize_network_render_products();
        core.clear_lane_source_internal(node, arms[0], 0);
        core.finalize_network_render_products();
        core.set_lane_connection_internal(node, arms[0], 0, arms[2], 0);
        core.clear_lane_connections_internal(node);
        core.finalize_network_render_products();
        core.build_snapshot();
    });
    // The Road properties window's parking toggle: a widening whose take demolishes the
    // buildings its new kerbs cover. A taken shipment endpoint removes the shipment's carrier,
    // and the agent remap after it scans every agent in parallel.
    e.run("parking widening that takes a shipment endpoint", || {
        let carried = |core: &SimCore| {
            let agents = &core.agents;
            core.logistics
                .shipments
                .iter()
                .filter(|shipment| {
                    agents
                        .resolve_agent(shipment.carrier)
                        .is_some_and(|carrier| agents.freight_carrier_matches(carrier, shipment.id))
                })
                .count()
        };
        let before = carried(core);
        let mut edges: Vec<usize> = core
            .logistics
            .shipments
            .iter()
            .flat_map(|shipment| [shipment.source, shipment.destination])
            .filter_map(|endpoint| endpoint.building_id())
            .map(|building| core.allocator.buildings[building].edge_idx)
            .collect();
        edges.sort_unstable();
        edges.dedup();
        let took = edges.into_iter().any(|edge| {
            let road = core.region_graph.edge(edge);
            let (fwd, bkw, median) = (road.fwd_lanes, road.bkw_lanes, road.median);
            let attributes = RoadAttributes::of_edge(road);
            let both = RoadParking::from_code(3).unwrap();
            core.set_edge_cross_section_internal(edge as i32, fwd, bkw, median, both, attributes)
                && carried(core) < before
        });
        assert!(took, "a parking widening took a carried shipment's endpoint");
        core.finalize_network_render_products();
        core.build_snapshot();
    });
    e.run("terrain tools", || {
        core.start_terrain_stroke_internal();
        core.sculpt_terrain_internal(Vector2::new(700.0, 700.0), 30.0, 40.0);
        core.end_terrain_stroke_internal();
        core.build_snapshot();
        let at = Vector2::new(-100.0, 120.0);
        core.level_terrain_internal(at, 20.0, 2.0, 20.0);
        core.smooth_terrain_internal(at, 20.0, 20.0);
        let (from, to) = (at - Vector2::new(10.0, 0.0), at + Vector2::new(10.0, 0.0));
        core.slope_terrain_internal(at, 20.0, from, 0.0, to, 2.0, 20.0);
        core.build_snapshot();
    });
    e.run("world tools", || {
        let at = Vector2::new(600.0, -600.0);
        core.paint_world_coal_deposit_internal(at, 40.0, 80.0);
        let _ = core.begin_world_lake_fill_preview_internal(at, 3.0);
        let _ = core.update_world_lake_fill_preview_internal(4.0);
        let _ = core.commit_world_lake_fill_preview_internal();
        core.remove_world_lake_fill_near_internal(at, 50.0);
        let _ = core.begin_world_open_water_fill_preview_internal(at, 3.0);
        core.cancel_world_water_fill_preview_internal();
        core.build_snapshot();
    });
    e.run("vegetation", || {
        let pos = Vector2::new(-600.0, 400.0);
        super::super::vegetation_api::plant_at(core, pos);
        super::super::vegetation_api::scatter_layer(core, pos, 64.0, 8.0, 1, true);
        super::super::vegetation_api::remove_at(core, pos, 20.0, 0);
    });
    e.run("car grounding and smoothing", || {
        let mut cars = core.build_snapshot();
        for (&key, transforms) in cars.car_transforms.iter_mut() {
            let flags = &cars.car_ground_flags[&key];
            core.ground_vehicle_transforms(0, transforms, flags, None);
            let ids = &cars.car_render_ids[&key];
            let mut smoother = CarVisualSmoother::default();
            smoother.begin_frame(Default::default());
            smoother.smooth_bucket(key, transforms, &vec![0.0; ids.len() * 4], ids, flags, 0.5);
            smoother.solve_pending(|_, poses, solve| {
                core.ground_vehicle_transforms(0, poses, solve, None)
            });
            smoother.finish_frame();
        }
    });
}

// `load_game`: the save replaces a fresh node's world, which then runs.
fn loading_a_save(e: &mut Entries, core: &mut SimCore) {
    let path = std::env::temp_dir().join(format!("metrum-code17-{}.sav", std::process::id()));
    let path = path.to_str().unwrap();
    // The edits above scheduled routing rebuilds (D7); a save installs them first, as the game's.
    core.save_game_settled(path, None).unwrap();
    let mut loaded = new_core();
    assets_installed(&mut loaded);
    e.run("load", || {
        loaded.load_game_internal(path).unwrap();
        loaded.precompute_road_mesh_data();
        loaded.build_snapshot();
        loaded.step_frame(FRAME_DT_S);
    });
    std::fs::remove_file(path).unwrap();
}

// The node's threads and jobs while Godot's main thread sends commands, stopped and joined as
// freeing the node does.
fn running_the_node_threads(e: &mut Entries, core: SimCore) {
    let query = Arc::new(RoadToolShared::new(
        road_tool_snapshot_from_core(&core).unwrap(),
    ));
    let generation = core.terrain_payload_global_generation;
    let snapshot = Arc::new(RwLock::new(RenderSnapshot::default()));
    let core = Arc::new(Mutex::new(core));
    let (commands, command_rx) = std::sync::mpsc::channel();
    let sim_thread = {
        let (core, snapshot) = (Arc::clone(&core), Arc::clone(&snapshot));
        std::thread::spawn(move || {
            run_sim_thread(core, Default::default(), snapshot, query, command_rx);
        })
    };
    // A job that panics aborts this process, which fails the parent test.
    let jobs = Arc::new(async_jobs::AsyncJobs::default());
    jobs.spawn(|| {
        assert_eq!(
            (0..4_096_u64).into_par_iter().sum::<u64>(),
            4_096 * 4_095 / 2
        );
    });

    let points = vec![
        Vector3::new(-300.0, 0.0, 150.0),
        Vector3::new(-300.0, 0.0, 400.0),
    ];
    let (cell_done, cell_done_rx) = std::sync::mpsc::sync_channel(1);
    let (road_done, road_done_rx) = std::sync::mpsc::sync_channel::<RoadCommitAck>(1);
    for command in [
        SimCommand::SetSpeed(32.0),
        SimCommand::SetCameraAabb {
            bounds: (-1_000.0, 1_000.0, -1_000.0, 1_000.0),
            camera: Some(Vector2::ZERO),
            eye: None,
        },
        SimCommand::SetCellOverlayVisible(true),
        SimCommand::PrepareCellChunk {
            chunk: (0, 0),
            world_generation: generation,
            completion: cell_done,
        },
        SimCommand::AddRoad {
            points,
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            pockets: Default::default(),
            enqueued_at: Instant::now(),
            completion: road_done,
            preview: None,
        },
        SimCommand::Undo {
            answer: std::sync::mpsc::sync_channel(1).0,
        },
    ] {
        commands.send(command).unwrap();
    }
    e.run("simulation thread commands", || {
        cell_done_rx.recv_timeout(WAIT).unwrap();
        let road = road_done_rx.recv_timeout(WAIT).unwrap();
        assert!(road.committed, "{}: {}", road.reason, road.detail);
    });
    // The simulation thread publishes frames whose clock moves.
    e.run("published frames", || {
        let started = Instant::now();
        let minute = || snapshot.read().unwrap().current_minute_of_day;
        let first = minute();
        while minute() == first {
            assert!(!sim_thread.is_finished());
            assert!(started.elapsed() < WAIT);
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    e.run("main thread under the lock", || {
        let mut core = core.lock().unwrap();
        core.build_snapshot();
    });

    commands.send(SimCommand::Stop).unwrap();
    e.run("simulation thread", || sim_thread.join().unwrap());
    jobs.wait();
}

// New game and world-editor resets: a blank world, then a saved world definition loaded back.
fn new_worlds(e: &mut Entries) {
    let mut core = new_core();
    let path = std::env::temp_dir().join(format!("metrum-code17-{}.world", std::process::id()));
    let path = path.to_str().unwrap();
    e.run("blank world", || {
        core.create_blank_world_internal(WORLD_M, WORLD_M, 8.0, 0.0)
            .unwrap();
        core.build_snapshot();
    });
    core.save_world_definition_internal(path, "code17").unwrap();
    e.run("world definition", || {
        core.load_world_definition_internal(path, VegetationConfig::default())
            .unwrap();
        core.build_snapshot();
    });
    std::fs::remove_file(path).unwrap();
}

// What `setup_benchmark_city` and `--generate-benchmark` run, without their Godot logging: a
// bulk-loaded street grid, then the routing hierarchy.
fn a_benchmark_city(e: &mut Entries) {
    let mut core = new_core();
    e.run("benchmark city", || {
        core.transit_network.bulk_load = true;
        for i in 0..=6 {
            let offset = -600.0 + 200.0 * i as f32;
            core.add_road_internal(
                vec![
                    Vector3::new(-600.0, 0.0, offset),
                    Vector3::new(600.0, 0.0, offset),
                ],
                2,
                2,
            );
            core.add_road_internal(
                vec![
                    Vector3::new(offset, 0.0, -600.0),
                    Vector3::new(offset, 0.0, 600.0),
                ],
                2,
                2,
            );
        }
        core.transit_network
            .finalize_bulk_load(&mut core.region_graph, &mut core.allocator);
        core.transit_network.rebuild_pathing(&mut core.region_graph);
        core.precompute_road_mesh_data();
        core.build_snapshot();
    });
}
