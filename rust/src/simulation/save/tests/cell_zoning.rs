// SPDX-License-Identifier: GPL-3.0-or-later

//! Mixed parcel/cell save round trips, grace claims, and malformed cell authority validation.

use crate::simulation::parcels::{blocks::WorldFrame, book::ParcelBook};
use super::*;
use crate::simulation::zoning::cells::{
    CellBounds, CellFrontage, CellLot, CellSelection, CellSelectionShape,
};
use glam::DVec2;
use crate::simulation::buildings::allocator::LandId;

mod curves;

fn fixture(angle: f64, erase: bool) -> (RegionGraph, ZoningSystem, BuildingAllocator) {
    let u = DVec2::new(angle.cos(), angle.sin());
    let v = u.perp();
    let config = WorldConfig::new(512.0, 512.0, 10.0, 10.0);
    let mut graph = RegionGraph::new();
    let points: Vec<_> = [-60.0, 60.0]
        .into_iter()
        .map(|s| Vector3::new((u.x * s) as f32, 0.0, (u.y * s) as f32))
        .collect();
    let start = graph.add_node(points[0], NodeType::Junction);
    let end = graph.add_node(points[1], NodeType::Junction);
    let edge = graph.add_edge(Edge {
        start_node: start,
        end_node: end,
        primary_type: TransitType::Road,
        allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
        sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
        class: EdgeClass::Standard,
        width: 7.0,
        fwd_lanes: 1,
        bkw_lanes: 1,
        speed_limit: DEFAULT_URBAN_ROAD_SPEED_MS,
        base_cost: 120.0,
        physical_length: points[0].distance_to(points[1]),
        geometry: points.clone(),
        physical_geometry: points,
        ..Default::default()
    });
    let mut zoning = ZoningSystem::new(&config);
    let bounds = CellBounds {
        min: DVec2::splat(-200.0),
        max: DVec2::splat(200.0),
    };
    zoning.generate_cells(&graph, bounds, |_| false);
    let seed = u * -45.0 + v * 10.0;
    let selection = zoning.cells.select(CellSelectionShape::Fill, &[seed]);
    zoning.paint_cells(&selection, 1, |_| false).unwrap();
    let origin = zoning.cells.pick(seed).unwrap();
    let lot = CellLot::new(origin, 3, 3, CellFrontage::MinY).unwrap();
    let id = zoning
        .install_prevalidated_cell_lot(lot, edge, -1, 25.0 / 120.0, 1)
        .unwrap();
    zoning.restore_parcel_build_generation(id.raw(), 17);
    let manual_position = -v * 20.0;
    zoning
        .place_or_rezone_parcel_at(
            manual_position.x as f32,
            manual_position.y as f32,
            0,
            20.0,
            20.0,
            &graph,
        )
        .unwrap();
    let mut allocator = BuildingAllocator::new();
    let asset = register_test_asset(&mut allocator, "cell_test", "home", ZoneClass::Residential);
    let mut building = snapshot_test_building(edge, 1, asset);
    building.parcel_id = LandId::from(id);
    building.side = -1;
    building.frontage_t = 25.0 / 120.0;
    building.build_generation = 17;
    building.pending_redevelopment = erase;
    building.rezone_grace_days_remaining = if erase { 11 } else { 0 };
    allocator.buildings.push(building);
    assert!(zoning.occupy_parcel(id.raw(), 0));
    if erase {
        let selection = zoning.cells.select(CellSelectionShape::Cell, &[seed]);
        zoning.paint_cells(&selection, 0, |_| false).unwrap();
    }
    allocator
        .recompute_derived_transforms(&graph, &zoning)
        .unwrap();
    (graph, zoning, allocator)
}

fn write_snapshot(
    path: &Path,
    graph: &RegionGraph,
    zoning: &ZoningSystem,
    allocator: &BuildingAllocator,
) {
    let config = &zoning.config;
    save_to_sqlite(
        path,
        SaveGameView {
            parking: &Default::default(),
            camera: None,
            saved_at_unix: 0,
            config,
            graph,
            zoning,
            parcels: &ParcelBook::new(WorldFrame::of_world(config)),
            allocator,
            vegetation: &VegetationConfig::default(),
            vegetation_edits: &VegetationEdits::default(),
            time: &TimeSystem::new(),
            weather: &Default::default(),
            terrain: &TerrainSystem::from_world_config(config),
            water: &WaterSystem::from_world_config(config),
            resource_deposits: &ResourceDepositSystem::from_world_config(config),
            pollution: &PollutionSystem::new(config),
            noise: &NoiseSystem::new(config),
            demand: &DemandSystem::new(),
            pending_demand_spawns: &VecDeque::new(),
            scheduler: crate::simulation::save::SavedScheduler::default(),
            households: &HouseholdSystem::new(),
            logistics: &ShipmentSystem::new(),
            resource_extraction: &ResourceExtractionSystem::new(),
            agriculture: &AgricultureSystem::new(),
            agents: &AgentSystem::new(),
            network: &TransitNetwork::new_for_world(config),
            treasury: &CityTreasury::new(1_000.0),
            service_policy: &CityServicePolicy::default(),
            fiscal_policy: &CityFiscalPolicy::default(),
            budget_history: &VecDeque::new(),
        },
    )
    .unwrap();
}

#[test]
fn mixed_workflows_round_trip_canonical_cells_lots_buildings_and_rezone_grace() {
    for angle in [0.0, 0.35] {
        for erase in [false, true] {
            let (graph, zoning, allocator) = fixture(angle, erase);
            let path = temp_path("cell_zoning_round_trip");
            write_snapshot(&path, &graph, &zoning, &allocator);
            let loaded = load_from_sqlite(&path, &allocator.registry).unwrap();
            fs::remove_file(path).unwrap();
            assert_eq!(
                loaded.zoning.cells.saved_frames().collect::<Vec<_>>(),
                zoning.cells.saved_frames().collect::<Vec<_>>()
            );
            assert_eq!(
                loaded.zoning.cells.saved_cells(),
                zoning.cells.saved_cells()
            );
            assert_eq!(loaded.zoning.parcels().len(), 2);
            for parcel in zoning.parcels() {
                let restored = loaded.zoning.parcel_by_raw_id(parcel.id().raw()).unwrap();
                assert_eq!(restored.cell_lot(), parcel.cell_lot());
                assert_eq!(restored.corners(), parcel.corners());
                assert_eq!(restored.occupied_building(), parcel.occupied_building());
                assert_eq!(
                    restored.zone_profile_runtime_id(),
                    parcel.zone_profile_runtime_id()
                );
                assert_eq!(restored.build_generation(), parcel.build_generation());
                if let Some(lot) = parcel.cell_lot() {
                    assert!(
                        lot.cells()
                            .all(|key| loaded.zoning.cells.lot(key) == Some(parcel.id().raw()))
                    );
                }
            }
            let before = &allocator.buildings[0];
            let after = &loaded.allocator.buildings[0];
            assert_eq!(
                (after.center_x, after.center_y, after.facing_dir),
                (before.center_x, before.center_y, before.facing_dir)
            );
            assert_eq!(after.pending_redevelopment, erase);
            assert_eq!(
                after.rezone_grace_days_remaining,
                before.rezone_grace_days_remaining
            );
            assert_eq!(after.build_generation, 17);
        }
    }
}

#[test]
fn corrupted_cell_authority_is_rejected_before_publishing_the_loaded_world() {
    let (graph, zoning, allocator) = fixture(0.35, true);
    let path = temp_path("invalid_cell_zoning");
    write_snapshot(&path, &graph, &zoning, &allocator);
    let valid = fs::read(&path).unwrap();
    for sql in [
        "UPDATE zoning_cell_frames SET frame_json = '{}'",
        "UPDATE zoning_cells SET profile_runtime_id = 65535",
        "UPDATE zoning_cells SET profile_runtime_id = 0 WHERE x = (SELECT MAX(x) FROM zoning_cells)",
        "DELETE FROM zoning_cells",
        "UPDATE zoning_cell_lots SET parcel_id = 999999",
        "UPDATE zoning_cell_lots SET coverage_json = '{}'",
        "UPDATE zoning_parcels SET frontage_m = 20 WHERE parcel_id = 1",
    ] {
        fs::write(&path, &valid).unwrap();
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(sql).unwrap();
        drop(conn);
        assert!(
            load_from_sqlite(&path, &allocator.registry).is_err(),
            "accepted {sql}"
        );
    }
    fs::remove_file(path).unwrap();
}

#[test]
fn pending_cell_lot_regions_round_trip_in_service_order() {
    let (graph, mut zoning, allocator) = fixture(0.35, false);
    let chunk = |x: f64, y: f64| CellBounds {
        min: DVec2::new(x * 512.0 + 1.0, y * 512.0 + 1.0),
        max: DVec2::new(x * 512.0 + 2.0, y * 512.0 + 2.0),
    };
    // The fixture's paint plus one more chunk form the first batch; one service queues it.
    zoning.mark_cell_lots_dirty(chunk(3.0, 2.0));
    assert!(zoning.pop_dirty_cell_lot_region().is_some());
    // Marked after that service, so still unqueued and served after the queued chunks.
    zoning.mark_cell_lots_dirty(chunk(1.0, -3.0));
    zoning.mark_cell_lots_dirty(chunk(-3.0, 0.0));
    let saved = zoning.saved_cell_lot_queue();
    assert!(saved.iter().any(|&(_, queued)| queued));
    assert_eq!(
        &saved[saved.len() - 2..],
        &[((-3, 0), false), ((1, -3), false)]
    );

    let path = temp_path("cell_lot_queue");
    write_snapshot(&path, &graph, &zoning, &allocator);
    let mut loaded = load_from_sqlite(&path, &allocator.registry).unwrap().zoning;
    assert_eq!(loaded.saved_cell_lot_queue(), saved);
    let order = |zoning: &mut ZoningSystem| {
        std::iter::from_fn(|| zoning.pop_dirty_cell_lot_region()).collect::<Vec<_>>()
    };
    assert_eq!(order(&mut loaded), order(&mut zoning));

    let valid = fs::read(&path).unwrap();
    for sql in [
        "UPDATE zoning_cell_lot_queue SET queued = 2",
        "INSERT INTO zoning_cell_lot_queue SELECT position + 1000, chunk_x, chunk_y, queued FROM zoning_cell_lot_queue",
    ] {
        fs::write(&path, &valid).unwrap();
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(sql).unwrap();
        drop(conn);
        assert!(
            load_from_sqlite(&path, &allocator.registry).is_err(),
            "accepted {sql}"
        );
    }
    fs::remove_file(path).unwrap();
}

#[test]
fn saved_road_frames_validate_sources() {
    let (graph, mut zoning, allocator) = fixture(0.35, false);
    zoning
        .cells
        .refresh_road_alignments(&graph, &zoning.config, 0..graph.edge_count());
    let path = temp_path("road_grid_authority");
    write_snapshot(&path, &graph, &zoning, &allocator);
    let valid = fs::read(&path).unwrap();
    let restored = load_from_sqlite(&path, &allocator.registry).unwrap();
    assert_eq!(
        restored.zoning.cells.saved_road_alignments(),
        zoning.cells.saved_road_alignments()
    );
    for sql in [
        "UPDATE zoning_cell_road_alignments SET edge_id = 999999",
        "UPDATE zoning_cell_road_alignments SET alignment_json = '{}'",
        "UPDATE zoning_cell_road_alignments SET alignment_json = json_set(alignment_json, '$.source[0]', 0)",
        "UPDATE zoning_cell_road_alignments SET alignment_json = json_set(alignment_json, '$.frames[0].key.phase[1]', 0)",
    ] {
        fs::write(&path, &valid).unwrap();
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(sql).unwrap();
        drop(conn);
        assert!(
            load_from_sqlite(&path, &allocator.registry).is_err(),
            "accepted {sql}"
        );
    }
    fs::remove_file(path).unwrap();
}

fn insert_saved_field(conn: &Connection, corners: &[Vector2; 4]) {
    let area = crate::simulation::agriculture::validate_field_polygon_world(corners).unwrap();
    conn.execute(
        "INSERT INTO agriculture_field_sites VALUES (0, 0, 'grain', ?1)",
        [area],
    )
    .unwrap();
    for (index, point) in corners.iter().enumerate() {
        conn.execute(
            "INSERT INTO agriculture_field_site_points VALUES (0, ?1, ?2, ?3)",
            params![index, point.x, point.y],
        )
        .unwrap();
    }
}

#[test]
fn loaded_field_cannot_overlap_painted_or_erased_occupied_cells() {
    for angle in [0.0, 0.35] {
        for erase_all in [false, true] {
            let (graph, mut zoning, allocator) = fixture(angle, false);
            let parcel = zoning
                .parcel_by_raw_id(allocator.buildings[0].parcel_id.raw())
                .unwrap();
            let corners = parcel.corners();
            if erase_all {
                let selection = CellSelection {
                    revision: zoning.cells.revision(),
                    cells: zoning
                        .cells
                        .saved_cells()
                        .into_iter()
                        .map(|(key, _)| key)
                        .collect(),
                };
                zoning.paint_cells(&selection, 0, |_| false).unwrap();
                assert!(
                    zoning
                        .cells
                        .saved_cells()
                        .iter()
                        .all(|(_, profile)| *profile == 0)
                );
            }
            let path = temp_path("cell_field_conflict");
            write_snapshot(&path, &graph, &zoning, &allocator);
            // Erased occupied lots themselves remain valid saved authority.
            assert!(load_from_sqlite(&path, &allocator.registry).is_ok());
            let conn = Connection::open(&path).unwrap();
            insert_saved_field(&conn, &corners);
            drop(conn);
            let error = load_from_sqlite(&path, &allocator.registry).err().unwrap();
            assert!(
                error
                    .to_string()
                    .contains("saved field overlaps reserved zoning cells"),
                "{error}"
            );
            fs::remove_file(path).unwrap();
        }
    }
}

#[test]
fn loaded_field_may_touch_cells_but_cannot_intrude_into_their_interiors() {
    let (graph, zoning, allocator) = fixture(0.0, false);
    let outer_z = zoning
        .cells
        .saved_cells()
        .iter()
        .flat_map(|(key, _)| zoning.cells.frame(key.grid).unwrap().corners(key.x, key.y))
        .map(|point| point.y)
        .fold(f64::NEG_INFINITY, f64::max) as f32;
    for offset in [0.0, 1.0, -0.001] {
        let path = temp_path("cell_field_shared_edge");
        write_snapshot(&path, &graph, &zoning, &allocator);
        let z = outer_z + offset;
        let corners = [
            Vector2::new(0.0, z),
            Vector2::new(20.0, z),
            Vector2::new(20.0, z + 20.0),
            Vector2::new(0.0, z + 20.0),
        ];
        let conn = Connection::open(&path).unwrap();
        insert_saved_field(&conn, &corners);
        drop(conn);
        assert_eq!(
            load_from_sqlite(&path, &allocator.registry).is_ok(),
            offset >= 0.0
        );
        fs::remove_file(path).unwrap();
    }
}

#[test]
fn load_checks_explicit_sites_and_compiled_roads_against_cell_reservations() {
    let (graph, zoning, allocator) = fixture(0.0, false);
    let path = temp_path("cell_external_reservations");
    write_snapshot(&path, &graph, &zoning, &allocator);
    let valid = fs::read(&path).unwrap();
    for (sql, expected) in [
        (
            "UPDATE buildings SET parcel_id = 0, profile_runtime_id = 0, frontage_t = 0.8, width = 1, depth = 1",
            "saved explicit site overlaps reserved zoning cells",
        ),
        (
            "DELETE FROM building_inventories; DELETE FROM buildings;
             DELETE FROM entity_handle_slots WHERE kind = 0;
             DELETE FROM zoning_cell_lots; DELETE FROM zoning_parcels;
             UPDATE network_edges SET width = width + 10",
            "saved road overlaps reserved zoning cells",
        ),
    ] {
        fs::write(&path, &valid).unwrap();
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(sql).unwrap();
        drop(conn);
        let error = load_from_sqlite(&path, &allocator.registry).err().unwrap();
        assert!(error.to_string().contains(expected), "{error}");
    }
    // Disabling growth removes frontage eligibility, not the player's saved paint.
    fs::write(&path, &valid).unwrap();
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch("UPDATE network_edges SET no_building_spawn = 1")
        .unwrap();
    drop(conn);
    let loaded = load_from_sqlite(&path, &allocator.registry).unwrap();
    assert_eq!(
        loaded.zoning.cells.saved_cells(),
        zoning.cells.saved_cells()
    );
    assert_eq!(loaded.zoning.parcels().len(), zoning.parcels().len());
    assert_eq!(loaded.allocator.buildings.len(), allocator.buildings.len());
    fs::remove_file(path).unwrap();
}

#[test]
fn road_piece_reservation_check_matches_the_triangle_walk() {
    use crate::simulation::zoning::cells::{CellKey, GridFrame};

    let (graph, zoning, allocator) = fixture(0.0, false);
    let path = temp_path("cell_road_piece_check");
    write_snapshot(&path, &graph, &zoning, &allocator);
    let loaded = load_from_sqlite(&path, &allocator.registry).unwrap();
    fs::remove_file(path).unwrap();
    let roads = &loaded.transit_network.roadbed;
    // The check before `PERF-26`: one cell query per visible top triangle.
    let world = [
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::INFINITY,
    ];
    let by_triangle = |zoning: &ZoningSystem| {
        roads.any_exposed_top_triangle_in_bounds(world, |triangle, _| {
            zoning.cells_overlap_road_points_world(&triangle)
        })
    };
    let by_piece = |zoning: &ZoningSystem| {
        roads
            .exposed_pieces()
            .any(|mesh| zoning.cells_overlap_road_piece(mesh))
    };
    assert!(!by_triangle(&loaded.zoning));
    assert!(!by_piece(&loaded.zoning));
    // The road's +z edge away from its end pieces: cells beside it touch it, cells past it
    // intrude (`docs/zoning.md`, loaded reservations and boundary precision).
    let edge = roads
        .exposed_pieces()
        .flat_map(|mesh| (0..mesh.top_triangle_count()).flat_map(|t| mesh.triangle_points(t)))
        .filter(|point| point.x.abs() <= 40.0)
        .map(|point| point.z)
        .fold(f64::NEG_INFINITY, f64::max);
    let mut outcomes = [0; 2];
    for angle in [0.0_f64, 0.35, -0.55, 1.2] {
        for x in [-20.0, 55.0] {
            for offset in [-2.0, -0.01, -0.001, 0.0, 0.001, 0.5] {
                let origin = DVec2::new(x, edge + offset);
                let frame =
                    GridFrame::new(origin, DVec2::new(angle.cos(), angle.sin()), 10.0).unwrap();
                let base = frame.local(origin).floor();
                for (dx, dy) in [(0, 0), (-1, 0), (0, -1), (-1, -1)] {
                    let mut zoning = ZoningSystem::new(&WorldConfig::default());
                    let grid = zoning.cells.register_frame(frame);
                    let key = CellKey {
                        grid,
                        x: base.x as i32 + dx,
                        y: base.y as i32 + dy,
                    };
                    assert!(zoning.cells.restore_saved_cell(key, 1));
                    let expected = by_triangle(&zoning);
                    assert_eq!(
                        by_piece(&zoning),
                        expected,
                        "angle {angle} x {x} offset {offset} cell ({dx}, {dy})"
                    );
                    if angle == 0.0 && x < 0.0 && dy == 0 {
                        // A cell on the edge touches it; a millimetre across, it intrudes.
                        assert_eq!(expected, offset < 0.0, "offset {offset} cell ({dx}, 0)");
                    }
                    outcomes[usize::from(expected)] += 1;
                }
            }
        }
    }
    // Both answers occur, the exact boundary cases among them.
    assert!(outcomes.iter().all(|&count| count > 0), "{outcomes:?}");
}

#[test]
#[ignore = "isolated release timing of load reservation checks, excluding hydration and index setup"]
fn benchmark_cell_load_reservations() {
    use crate::simulation::zoning::cells::{CellKey, GridFrame};
    use std::hint::black_box;
    use std::time::Instant;

    let (graph, zoning, allocator) = fixture(0.0, false);
    let path = temp_path("cell_load_reservations_benchmark");
    write_snapshot(&path, &graph, &zoning, &allocator);
    let mut loaded = load_from_sqlite(&path, &allocator.registry).unwrap();
    fs::remove_file(path).unwrap();
    let grid = loaded
        .zoning
        .cells
        .register_frame(GridFrame::new(DVec2::ZERO, DVec2::X, 10.0).unwrap());
    let mut previous_cells = 0;
    for remote_cells in [0, 16_384, 131_072] {
        for index in previous_cells..remote_cells {
            assert!(loaded.zoning.cells.restore_saved_cell(
                CellKey {
                    grid,
                    x: 500 + index % 512,
                    y: 500 + index / 512,
                },
                1
            ));
        }
        previous_cells = remote_cells;
        for owners in [0, 1_000, 10_000] {
            // Build only the arrays read by this validator. Hydration, site derivation and
            // road compilation are separate load costs, excluded from repeated measurements.
            let mut allocator = loaded.allocator.clone();
            let mut fields = Vec::with_capacity(owners);
            for index in 0..owners {
                let mut building = allocator.buildings[0].clone();
                building.parcel_id = LandId::NONE;
                building.zone_profile_runtime_id = 0;
                building.zone_type = ZoneType::None;
                let mut site = allocator.building_sites[0].clone();
                let offset = Vector2::new(
                    -10_000.0 + (index % 100) as f32 * 40.0,
                    -((index / 100) as f32) * 40.0,
                );
                for point in &mut site.lot_footprint_world {
                    *point += offset;
                }
                fields.push(FieldSite {
                    building_idx: allocator.buildings.len(),
                    resource_id: "grain".to_owned(),
                    polygon_world: site.lot_footprint_world.to_vec(),
                    area_m2: 900.0,
                });
                allocator.buildings.push(building);
                allocator.push_site_client(site);
            }
            let agriculture = AgricultureSystem::from_sites(fields);
            let run = || {
                super::super::cell_zoning::validate_reservations(
                    black_box(&loaded.zoning),
                    black_box(&allocator),
                    black_box(&agriculture),
                    black_box(&loaded.transit_network.roadbed),
                )
                .unwrap()
            };
            for _ in 0..3 {
                run();
            }
            let mut samples = [0.0_f64; 21];
            for sample in &mut samples {
                let start = Instant::now();
                for _ in 0..8 {
                    run();
                }
                *sample = start.elapsed().as_secs_f64() * 1e6 / 8.0;
            }
            samples.sort_unstable_by(f64::total_cmp);
            println!(
                "remote_cells={remote_cells} fields={owners} explicit_sites={owners} validation_us={:.3} p95_us={:.3}",
                samples[10], samples[19]
            );
        }
    }
}
