// SPDX-License-Identifier: GPL-3.0-or-later

//! Building-site derivation, grading, and query regression tests.

use super::derive::{
    BUILDING_SITE_ROAD_ACCESS_CLEARANCE_M, frontage_projection, frontage_projection_limit,
    required_flat_support_footprint_local,
};
use super::geometry::{signed_polygon_area, site_radius_m};
use super::grading::{
    BUILDING_SITE_NEAREST_ROAD_SURFACE_MAX_RADIUS_M,
    building_site_raw_tie_in_target_height, building_site_road_connection_lateral_offset_m,
    nearest_building_site_road_surface_sample,
};
use super::model::BuildingSiteSurfaceClient;
use super::{BuildingSiteClient, building_site_support_tie_in_is_valid};
use crate::assets::{Anchor, AnchorType, AssetManifest, MeshPart, SiteSurfaceMaterial};
use crate::simulation::buildings::allocator::SiteRoads;
use crate::simulation::buildings::allocator::{BuildingAllocator, indexed_test_building};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::network::types::{TransitFlags, TransitType};
use crate::simulation::terrain::TerrainSystem;
use godot::prelude::{Vector2, Vector3};

#[test]
fn site_radius_is_measured_from_the_indexed_lot_center() {
    let site = BuildingSiteClient {
        walls: None,
        front_dir: Default::default(),
        ramps: Default::default(),
        yard: Default::default(),
        outline: None,
        placed: false,
        planting_world: Vec::new(),
        footprint_world: vec![
            Vector2::new(18.0, -1.0),
            Vector2::new(20.0, -1.0),
            Vector2::new(20.0, 1.0),
            Vector2::new(18.0, 1.0),
        ],
        lot_footprint_world: [
            Vector2::new(-2.0, -2.0),
            Vector2::new(2.0, -2.0),
            Vector2::new(2.0, 2.0),
            Vector2::new(-2.0, 2.0),
        ],
        support_height_m: 0.0,
        surfaces: Vec::new(),
    };

    assert!(site_radius_m(&site) >= 20.0);
}

#[test]
fn site_radius_tracks_replacement_removal_and_cross_chunk_height_queries() {
    use crate::simulation::economy::agents::AgentSystem;
    use crate::simulation::economy::households::HouseholdSystem;
    use crate::simulation::economy::logistics::ShipmentSystem;
    use crate::simulation::zoning::{ZoneType};

    let mut allocator = BuildingAllocator::new();
    for (x, width) in [(510.0, 1), (1_024.0, 4), (2_048.0, 2)] {
        let mut building = indexed_test_building(String::new(), ZoneType::Residential, 0);
        building.center_x = x;
        building.width_cells = width;
        building.depth_cells = width;
        building.support_height_m = 7.0;
        allocator.buildings.push(building);
    }
    allocator.prepare_building_site_query_index(10.0);
    let assert_radius = |allocator: &BuildingAllocator| {
        let expected = allocator
            .building_sites
            .iter()
            .map(site_radius_m)
            .fold(0.0, f32::max);
        assert_eq!(allocator.max_site_radius_m.to_bits(), expected.to_bits());
        assert_eq!(
            allocator.max_site_radius_count,
            allocator
                .building_sites
                .iter()
                .filter(|site| site_radius_m(site) == expected)
                .count()
        );
    };
    assert_radius(&allocator);
    assert_eq!(
        allocator.sample_building_site_height(Vector2::new(513.0, 0.0)),
        Some(7.0)
    );
    for (width, probe, expected) in [
        (6, 535.0, Some(9.0)),
        (2, 535.0, None),
        (2, 518.0, Some(9.0)),
    ] {
        allocator.buildings[0].width_cells = width;
        allocator.buildings[0].depth_cells = width;
        allocator.buildings[0].support_height_m = 9.0;
        allocator.rebuild_building_site_client(0, 10.0);
        assert_radius(&allocator);
        assert_eq!(
            allocator.sample_building_site_height(Vector2::new(probe, 0.0)),
            expected
        );
    }
    let mut agents = AgentSystem::new();
    let mut households = HouseholdSystem::new();
    let mut logistics = ShipmentSystem::new();
    // Remove a smaller site, then the maximum site; the final removal leaves an empty cache.
    for idx in [0, 1, 0] {
        assert!(allocator.remove_building_for_bulldoze(
            idx,
            &mut agents,
            &mut households,
            &mut logistics,
            &mut 0.0,
            1,
        ));
        assert_radius(&allocator);
    }
    assert_eq!(allocator.max_site_radius_m, 0.0);
}

// The 64 m site cells (`TERRAIN-07-F`, `docs/terrain.md` T40) list each site whose bounds meet
// a rectangle exactly once, through pushes, rebuilds of one site, swap-removals and their undo.
#[test]
fn site_cells_list_every_site_meeting_a_rectangle_once_through_site_changes() {
    use crate::simulation::zoning::ZoneType;
    let mut allocator = BuildingAllocator::new();
    let check = |allocator: &BuildingAllocator, step: &str| {
        let mut met = 0;
        for i in 0..60 {
            let t = i as f32 * 0.618_034;
            let (x, z) = (
                -150.0 + (t.fract() * 300.0),
                -150.0 + ((t * 7.3).fract() * 300.0),
            );
            let half = 1.0 + (t * 3.1).fract() * 90.0;
            let rect = [x - half, z - half, x + half, z + half];
            let mut listed = Vec::new();
            allocator.site_cells.visit(rect, |idx| listed.push(idx));
            listed.sort_unstable();
            let expected: Vec<usize> = (0..allocator.building_sites.len())
                .filter(|&idx| {
                    allocator.building_sites[idx]
                        .overlaps_bounds(rect[0], rect[1], rect[2], rect[3])
                })
                .collect();
            assert_eq!(listed, expected, "{step}: rect {rect:?}");
            met += listed.len();
        }
        assert!(met > 60, "{step}: the rectangles met {met} sites");
    };
    for index in 0..24 {
        let mut building = indexed_test_building(String::new(), ZoneType::Residential, 0);
        // Lots on both sides of cell boundaries, some spanning several cells.
        building.center_x = -140.0 + (index % 6) as f32 * 47.0;
        building.center_y = -130.0 + (index / 6) as f32 * 61.0;
        building.width_cells = 2 + (index % 5) as u16;
        building.depth_cells = 2 + (index % 3) as u16;
        allocator.buildings.push(building);
        allocator.push_building_site_client(index, 10.0);
    }
    check(&allocator, "pushed");
    for (index, width) in [(0, 9), (5, 1), (11, 12), (23, 3)] {
        allocator.buildings[index].width_cells = width;
        allocator.rebuild_building_site_client(index, 10.0);
    }
    check(&allocator, "rebuilt");
    for index in [3, 0, 20, 7] {
        let last = allocator.building_sites.len() - 1;
        let removed = allocator.building_sites[index].clone();
        let moved = (index < last).then(|| allocator.building_sites[last].clone());
        allocator.remove_building_site_client(index);
        allocator.buildings.swap_remove(index);
        check(&allocator, "removed");
        allocator.restore_removed_site_client(index, removed, moved);
        check(&allocator, "restored");
        allocator.remove_building_site_client(index);
        check(&allocator, "removed again");
    }
    allocator.reindex_site_clients();
    check(&allocator, "reindexed");
}

#[test]
fn tied_site_radii_survive_shrinking_growing_and_swap_removal() {
    use crate::simulation::zoning::ZoneType;
    let mut allocator = BuildingAllocator::new();
    let check = |allocator: &BuildingAllocator| {
        let expected = allocator
            .building_sites
            .iter()
            .map(site_radius_m)
            .fold(0.0, f32::max);
        assert_eq!(allocator.max_site_radius_m.to_bits(), expected.to_bits());
        assert_eq!(
            allocator.max_site_radius_count,
            allocator
                .building_sites
                .iter()
                .filter(|site| site_radius_m(site) == expected)
                .count()
        );
    };
    for index in 0..4 {
        let mut building = indexed_test_building(String::new(), ZoneType::Residential, 0);
        building.center_x = index as f32 * 128.0;
        building.width_cells = 4;
        building.depth_cells = 4;
        allocator.buildings.push(building);
        allocator.push_building_site_client(index, 10.0);
        check(&allocator);
        assert_eq!(allocator.max_site_radius_count, index + 1);
    }
    for (index, width) in [(0, 2), (1, 2), (2, 6), (3, 6), (2, 2), (3, 2)] {
        allocator.buildings[index].width_cells = width;
        allocator.buildings[index].depth_cells = width;
        allocator.rebuild_building_site_client(index, 10.0);
        check(&allocator);
    }
    while !allocator.building_sites.is_empty() {
        allocator.remove_building_site_client(0);
        allocator.buildings.swap_remove(0);
        check(&allocator);
    }
    allocator.recompute_max_site_radius_m();
    check(&allocator);
}

#[test]
#[ignore = "manual matched release timing of tied-maximum site removals"]
fn benchmark_tied_site_radius_removal() {
    use crate::simulation::zoning::ZoneType;
    use std::hint::black_box;
    use std::time::Instant;
    for count in [1_024, 16_384, 131_072] {
        let mut allocator = BuildingAllocator::new();
        for index in 0..count {
            let mut building = indexed_test_building(String::new(), ZoneType::Residential, 0);
            building.center_x = (index % 512) as f32 * 32.0;
            building.center_y = (index / 512) as f32 * 32.0;
            building.width_cells = 2;
            building.depth_cells = 2;
            allocator.buildings.push(building);
        }
        allocator.rebuild_building_site_clients(10.0);
        let sites = allocator.building_sites.clone();
        let maximum = allocator.max_site_radius_m;
        for pair in 0..9 {
            for counted in if pair % 2 == 0 {
                [false, true]
            } else {
                [true, false]
            } {
                allocator.building_sites.clone_from(&sites);
                allocator.recompute_max_site_radius_m();
                let start = Instant::now();
                for _ in 0..32 {
                    allocator.remove_building_site_client(black_box(0));
                    if !counted {
                        allocator.recompute_max_site_radius_m();
                    }
                    black_box(allocator.max_site_radius_m);
                }
                let removal_ns = start.elapsed().as_secs_f64() * 1e9 / 32.0;
                assert_eq!(allocator.max_site_radius_m.to_bits(), maximum.to_bits());
                assert_eq!(allocator.max_site_radius_count, count - 32);
                assert_eq!(allocator.building_sites.len(), count - 32);
                eprintln!(
                    "TIED_RADIUS {{\"sites\":{count},\"pair\":{pair},\"counted\":{counted},\"removal_ns\":{removal_ns}}}"
                );
            }
        }
    }
}

#[test]
#[ignore = "manual matched release timing of local site rebuild and exact radius reduction"]
fn benchmark_site_radius_maintenance() {
    use crate::simulation::zoning::ZoneType;
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::hint::black_box;
    use std::time::Instant;

    for count in [1, 1_024, 65_536, 262_144] {
        let mut allocator = BuildingAllocator::new();
        for idx in 0..count {
            // Isolated site records avoid gameplay placement and routing setup in the measurement.
            let mut building = indexed_test_building(String::new(), ZoneType::Residential, 0);
            if idx > 0 {
                building.center_x = 2_048.0 + (idx % 512) as f32 * 32.0;
                building.center_y = 2_048.0 + (idx / 512) as f32 * 32.0;
            }
            building.width_cells = if idx == 0 {
                1
            } else if idx == 1 {
                4
            } else {
                2
            };
            building.depth_cells = building.width_cells;
            allocator.buildings.push(building);
        }
        allocator.rebuild_building_site_clients(10.0);
        let checksum = |allocator: &BuildingAllocator| {
            let mut hash = DefaultHasher::new();
            allocator.max_site_radius_m.to_bits().hash(&mut hash);
            for site in &allocator.building_sites {
                site.support_height_m.to_bits().hash(&mut hash);
                for point in &site.footprint_world {
                    (point.x.to_bits(), point.y.to_bits()).hash(&mut hash);
                }
            }
            hash.finish()
        };
        let expected = checksum(&allocator);
        for phase in ["local_rebuild", "radius_reduce"] {
            let mut execute = || {
                if phase == "local_rebuild" {
                    allocator.rebuild_building_site_client(black_box(0), black_box(10.0));
                } else {
                    allocator.recompute_max_site_radius_m();
                }
                black_box(allocator.max_site_radius_m);
            };
            for _ in 0..3 {
                execute();
            }
            let mut samples = [0.0; 21];
            for sample in &mut samples {
                let start = Instant::now();
                for _ in 0..4 {
                    execute();
                }
                *sample = start.elapsed().as_secs_f64() * 1_000.0 / 4.0;
            }
            samples.sort_by(f64::total_cmp);
            assert_eq!(checksum(&allocator), expected);
            eprintln!(
                "site_radius_maintenance sites={count} phase={phase} median_ms={:.9} checksum={expected}",
                samples[10]
            );
        }
    }
}

fn road_test_edge(
    start_node: u32,
    end_node: u32,
    points: Vec<Vector3>,
    width: f32,
    class: crate::simulation::network::types::EdgeClass,
) -> crate::simulation::network::graph::Edge {
    let length = points
        .windows(2)
        .map(|segment| segment[0].distance_to(segment[1]))
        .sum();
    crate::simulation::network::graph::Edge {
        sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
        parking: Default::default(),
        start_node,
        end_node,
        primary_type: TransitType::Road,
        allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
        class,
        width,
        fwd_lanes: 1,
        bkw_lanes: 1,
        speed_limit: 50.0,
        base_cost: 0.0,
        physical_length: length,
        start_clip: 0.0,
        end_clip: 0.0,
        geometry: points.clone(),
        physical_geometry: points,
        deleted: false,
        no_building_spawn: false,
        no_street_lights: false,
        gravel: false,
        vehicle_frontage_access:
            crate::simulation::network::types::VehicleFrontageAccess::BothSides,
        median: None,
        pocket: None,
        sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
        roundabout: None,
    }
}

fn square_site_with_surface() -> BuildingSiteClient {
    BuildingSiteClient {
        walls: None,
        front_dir: Default::default(),
        ramps: Default::default(),
        yard: Default::default(),
        outline: None,
        placed: false,
        planting_world: Vec::new(),
        footprint_world: vec![
            Vector2::new(-5.0, -5.0),
            Vector2::new(-5.0, 5.0),
            Vector2::new(5.0, 5.0),
            Vector2::new(5.0, -5.0),
        ],
        lot_footprint_world: [
            Vector2::new(-5.0, -5.0),
            Vector2::new(-5.0, 5.0),
            Vector2::new(5.0, 5.0),
            Vector2::new(5.0, -5.0),
        ],
        support_height_m: 2.0,
        surfaces: vec![BuildingSiteSurfaceClient {
            material: SiteSurfaceMaterial::Asphalt,
            setback: false,
            name: "asphalt".to_owned(),
            vertices_world: vec![
                Vector2::new(-1.0, -1.0),
                Vector2::new(-1.0, 1.0),
                Vector2::new(1.0, 1.0),
                Vector2::new(1.0, -1.0),
            ],
        }],
    }
}

#[test]
fn site_support_validation_target_uses_visible_road_surface() {
    let terrain = TerrainSystem::with_chunking(65, 65, 1.0, 8, 20.0);
    let mut graph = RegionGraph::new();
    let start = graph.add_node(
        Vector3::new(0.0, 0.0, -16.0),
        crate::simulation::network::types::NodeType::Junction,
    );
    let end = graph.add_node(
        Vector3::new(0.0, 0.0, 16.0),
        crate::simulation::network::types::NodeType::Junction,
    );
    graph.add_edge(road_test_edge(
        start,
        end,
        vec![Vector3::new(0.0, 0.0, -16.0), Vector3::new(0.0, 0.0, 16.0)],
        10.0,
        crate::simulation::network::types::EdgeClass::Bridge,
    ));
    let mut road_surface = RoadbedSystem::new(16.0);
    road_surface.compile_dirty(&graph);

    let pos = Vector2::ZERO;
    let expected_height_m = road_surface
        .height_at(pos.x, pos.y)
        .expect("bridge surface should own the grading sample");
    let graded_height_m = building_site_raw_tie_in_target_height(
        pos,
        100.0,
        &terrain,
        SiteRoads::new(&graph, &road_surface),
    );

    assert!(
        (graded_height_m - expected_height_m).abs() <= 0.001,
        "site grading must use the visible road surface: graded={graded_height_m:.3} expected={expected_height_m:.3}"
    );
}

#[test]
fn site_paving_does_not_offset_physical_support() {
    let site = square_site_with_surface();

    assert_eq!(site.height_at(Vector2::new(0.0, 0.0)), Some(2.0));
    assert_eq!(site.height_at(Vector2::new(4.0, 4.0)), Some(2.0));
}

#[test]
fn site_height_includes_surface_and_footprint_boundaries() {
    let site = square_site_with_surface();

    assert_eq!(site.height_at(Vector2::new(1.0, 0.0)), Some(2.0));
    assert_eq!(site.height_at(Vector2::new(5.0, 0.0)), Some(2.0));
}

#[test]
fn site_raycast_uses_physical_support_not_paving_offset() {
    let site = square_site_with_surface();

    let hit = site
        .raycast(Vector3::new(0.0, 10.0, 0.0), Vector3::DOWN)
        .expect("ray should hit site surface");

    assert!((hit.y - 2.0).abs() <= f32::EPSILON);
}

#[test]
fn support_tie_in_accepts_flat_surroundings() {
    let terrain = TerrainSystem::with_chunking(32, 32, 1.0, 8, 0.0);
    let graph = RegionGraph::new();
    let road_surface = RoadbedSystem::new(RegionGraph::CHUNK_SIZE);

    assert!(building_site_support_tie_in_is_valid(
        &square_site_with_surface().footprint_world,
        0.0,
        &terrain,
        &graph,
        &road_surface,
    ));
}

// A pad more than the cap's tie-in budget (64 m at 1:2) above flat ground cannot grade into it
// (`docs/terrain.md` T12 (a)).
#[test]
fn support_tie_in_rejects_oversteep_surroundings() {
    let terrain = TerrainSystem::with_chunking(32, 32, 1.0, 8, 0.0);
    let graph = RegionGraph::new();
    let road_surface = RoadbedSystem::new(RegionGraph::CHUNK_SIZE);

    assert!(!building_site_support_tie_in_is_valid(
        &square_site_with_surface().footprint_world,
        32.1,
        &terrain,
        &graph,
        &road_surface,
    ));
}

#[test]
fn derived_site_client_uses_required_flat_support_footprint() {
    let allocator = BuildingAllocator::new();
    let mut building = indexed_test_building(
        String::new(),
        crate::simulation::zoning::ZoneType::Residential,
        0,
    );
    building.support_height_m = 7.0;
    building.width_cells = 2;
    building.depth_cells = 2;
    building.frontage_t = 0.0;
    building.operating_budget = 0.0;
    building.profit_tax_budget_baseline = 0.0;

    let site = allocator.derive_building_site_client(&building, 10.0);

    assert!((signed_polygon_area(&site.footprint_world).abs() - 400.0).abs() <= 0.001);
    assert!((signed_polygon_area(&site.lot_footprint_world).abs() - 400.0).abs() <= 0.001);
    assert!(site.contains_point(Vector2::new(9.9, 0.0)));
    assert!(!site.contains_point(Vector2::new(10.1, 0.0)));
    assert_eq!(site.support_height_m, 7.0);
}

#[test]
fn required_support_footprint_keeps_driveway_clear_of_road_boundary() {
    use crate::assets::BuildingData;
    use crate::assets::asset::PlacementMode;

    let mut mesh_part = MeshPart::single_lod0("main", "main.glb");
    mesh_part.position = [7.0, 0.0, 0.0];
    mesh_part.scale = 2.0;
    mesh_part.imported_bounds = Some([[-0.75, 0.0, -0.75], [0.75, 1.0, 0.75]]);
    let manifest = AssetManifest {
        asset_id: "building.test.site".to_owned(),
        display_name: "Site Test".to_owned(),
        asset_set: None,
        tags: Vec::new(),
        thumbnail: None,
        icon: None,
        lods: Vec::new(),
        mesh_parts: vec![mesh_part],
        anchors: vec![
            Anchor {
                anchor_type: AnchorType::Entrance,
                name: "main".to_owned(),
                position: [4.0, 0.0, -2.0],
                forward: [0.0, 0.0, -1.0],
                width_m: None,
                length_m: None,
                vehicle_class: None,
                exit: None,
                route_in: Vec::new(),
                route_out: Vec::new(),
                stand: None,
                street: None,
                steps: Vec::new(),
            },
            Anchor {
                anchor_type: AnchorType::Driveway,
                name: String::new(),
                position: [0.0, 0.0, -15.0],
                forward: [0.0, 0.0, 1.0],
                width_m: Some(3.0),
                length_m: None,
                vehicle_class: Some("car".to_owned()),
                exit: None,
                route_in: Vec::new(),
                route_out: Vec::new(),
                stand: None,
                street: None,
                steps: Vec::new(),
            },
        ],
        site_surfaces: Vec::new(),
        building: Some(BuildingData {
            window_brightness: 3.0,
            appearance: None,
            placement_mode: PlacementMode::Explicit,
            zone_type: None,
            density: None,
            lot_width_cells: 4,
            lot_depth_cells: 3,
            frontage_forward: None,
            min_zone_width_cells: None,
            min_zone_depth_cells: None,
            level: 1,
            household_capacity: None,
            worker_capacity: Some(1),
            flat_size_m2: None,
            service_class: None,
            economy_profile: None,
            extractor: None,
            field: None,
            yard_hedge: None,
            yard_planting: Vec::new(),
            private_business: false,
            yard_set: None,
            grave_beds: Vec::new(),
            pile_bed: None,
            pull_over: None,
            corner_side: None,
        }),
        prop: None,
        vehicle: None,
        character: None,
    };

    let support = required_flat_support_footprint_local(&manifest, 20.0, 15.0);
    let frontage_dir = Vector2::new(0.0, -1.0);
    let frontage_limit = frontage_projection_limit(frontage_dir, 20.0, 15.0);
    let support_limit = frontage_limit - BUILDING_SITE_ROAD_ACCESS_CLEARANCE_M;
    let max_frontage_projection = support
        .iter()
        .map(|point| frontage_projection(*point, frontage_dir))
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        max_frontage_projection <= support_limit + 0.001,
        "access support must stay behind the road boundary: {support:?}"
    );
    assert!(
        max_frontage_projection < support_limit - 0.001,
        "driveway must not extend the flat foundation to the frontage: {support:?}"
    );
    assert!(
        signed_polygon_area(&support).abs() < 40.0 * 30.0,
        "required support must not silently become the full lot"
    );
}

#[test]
fn site_grading_nearest_road_sample_uses_visible_surface_edge() {
    // With sidewalks, then without (`ROAD-101`): the probe sits on the 0.75 m shoulder's outer
    // edge, never inside the carriageway.
    for sidewalks in [true, false] {
        nearest_road_sample_on_a_road(sidewalks);
    }
}

fn nearest_road_sample_on_a_road(sidewalks: bool) {
    use crate::simulation::core::config::WorldConfig;
    use crate::simulation::network::TransitNetwork;
    use crate::simulation::network::types::EdgeClass;

    let mut network = TransitNetwork::new();
    let mut graph = RegionGraph::new();
    let zone_config = WorldConfig::default();
    let mut allocator = BuildingAllocator::new();
    network.add_road(
        &mut graph,
        vec![Vector3::new(0.0, 6.0, 20.0), Vector3::new(60.0, 6.0, 20.0)],
        1,
        1,
        EdgeClass::Standard,
        zone_config.zone_cell_m,
        &mut allocator,
    );
    let edge_idx = graph.edge_count() - 1;
    if !sidewalks {
        graph.edge_mut(edge_idx).allowed_types = crate::simulation::network::types::TransitFlags::CAR;
        graph.edge_mut(edge_idx).sidewalks = crate::simulation::network::graph::SidewalkSides::NONE;
        network.roadbed.mark_edge_dirty(edge_idx);
    }
    network.roadbed.compile_dirty(&graph);

    let edge = graph.edge(edge_idx);
    let offset_m = building_site_road_connection_lateral_offset_m(edge, 1);
    let band_m = if sidewalks { crate::config::SIDEWALK_WIDTH } else { 0.75 };
    assert!(
        (offset_m - (edge.width * 0.5 + band_m - 0.05)).abs() < 1e-5,
        "sidewalks {sidewalks}: offset {offset_m}"
    );
    assert!(offset_m > edge.width * 0.5, "the probe is outside the carriageway");
    let center = BuildingAllocator::sample_pos_on_edge(&graph, edge_idx, 0.5);
    let tangent = BuildingAllocator::sample_tangent_on_edge(&graph, edge_idx, 0.5);
    let normal = Vector2::new(tangent.y, -tangent.x).normalized();
    let road_edge_probe = center + normal * building_site_road_connection_lateral_offset_m(edge, 1);
    let apron_probe = road_edge_probe + normal * 0.5;
    let expected_height_m = network
        .roadbed
        .height_at(road_edge_probe.x, road_edge_probe.y)
        .expect("road surface edge should be queryable");

    let (probe, height_m) = nearest_building_site_road_surface_sample(
        SiteRoads::new(&graph, &network.roadbed),
        apron_probe,
        BUILDING_SITE_NEAREST_ROAD_SURFACE_MAX_RADIUS_M,
    )
    .expect("nearby apron guide should find the road surface edge");

    assert!(probe.distance_to(road_edge_probe) <= 0.001);
    assert!((height_m - expected_height_m).abs() <= 0.001);
}

#[test]
fn frontage_paving_has_a_flat_yard_and_separate_boundary_tie_ins() {
    let mut manifest: AssetManifest = toml::from_str(
        r#"
asset_id = "building.test.graded_frontage"
display_name = "Graded frontage"
[building]
placement_mode = "zoned_private"
zone_type = "residential"
lot_width_cells = 2
lot_depth_cells = 2
frontage_forward = [0, 0, -1]
[[mesh_parts]]
name = "house"
position = [0, 0, 2]
scale = 7
[[site_surfaces]]
material = "asphalt"
y_m = 0.01
vertices = [[-10, -10], [10, -10], [10, -3.5], [-10, -3.5]]
"#,
    )
    .unwrap();
    manifest.mesh_parts[0].imported_bounds = Some([[-0.75, 0.0, -0.75], [0.75, 1.0, 0.75]]);
    let support = required_flat_support_footprint_local(&manifest, 10.0, 10.0);
    assert!(
        support.iter().all(|p| p.y > -9.0),
        "paving forced a flat road-edge seam: {support:?}"
    );
    assert!(super::geometry::point_in_polygon_slice(
        Vector2::new(0.0, 2.0),
        &support
    ));
    for point in [Vector2::new(0.0, -6.0), Vector2::new(7.0, -6.0)] {
        assert!(
            super::geometry::point_in_polygon_slice(point, &support),
            "usable yard must share the flat support: {point:?} outside {support:?}"
        );
    }
    for point in [Vector2::new(0.0, -9.0), Vector2::new(9.0, -6.0)] {
        assert!(
            !super::geometry::point_in_polygon_slice(point, &support),
            "lot-edge tie-in must remain outside the flat pad: {point:?}"
        );
    }
}

#[test]
fn imported_support_bounds_apply_scale_yaw_and_pivot_without_padding() {
    let mut manifest: AssetManifest = toml::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../benchmarks/fixtures/kuopio-terrain/building-site.toml"
    )))
    .unwrap();
    manifest.anchors.clear();
    manifest.site_surfaces.clear();
    let part = &mut manifest.mesh_parts[0];
    part.imported_bounds = Some([[-1.0, 0.0, -2.0], [3.0, 1.0, 1.0]]);
    part.position = [2.0, 0.0, -1.0];
    part.rotation_degrees = [0.0, 90.0, 0.0];
    part.pivot_offset = Some([0.5, 0.0, -0.25]);
    part.scale = 2.0;
    let support = required_flat_support_footprint_local(&manifest, 20.0, 20.0);
    assert_eq!(support.len(), 4);
    for point in [
        Vector2::new(-2.5, -8.0),
        Vector2::new(3.5, -8.0),
        Vector2::new(3.5, 0.0),
        Vector2::new(-2.5, 0.0),
    ] {
        assert!(
            support.iter().any(|p| p.distance_to(point) < 0.001),
            "{support:?}"
        );
    }
    assert!((signed_polygon_area(&support).abs() - 48.0).abs() < 0.001);
}

// A click picks the building whose footprint holds the point, never the nearest one beside it
// (`building_idx_containing`), unlike the 30 m nearest-center lookup.
#[test]
fn building_pick_needs_a_direct_hit_on_the_footprint() {
    use crate::simulation::zoning::ZoneType;
    let mut allocator = BuildingAllocator::new();
    for (index, x) in [0.0, 40.0].into_iter().enumerate() {
        let mut building = indexed_test_building(String::new(), ZoneType::Industrial, 0);
        building.center_x = x;
        building.center_y = 0.0;
        building.width_cells = 2;
        building.depth_cells = 2;
        allocator.buildings.push(building);
        allocator.push_building_site_client(index, 10.0);
    }
    assert_eq!(allocator.building_idx_containing(0.0, 0.0, 10.0), Some(0));
    assert_eq!(allocator.building_idx_containing(40.0, 0.0, 10.0), Some(1));
    // Between the lots: the nearest-center lookup still answers, a click picks nothing.
    assert!(!allocator.building_sites[0].contains_point(Vector2::new(22.0, 0.0)));
    assert_eq!(allocator.nearest_building_idx_at(22.0, 0.0, 10.0), Some(1));
    assert_eq!(allocator.building_idx_containing(22.0, 0.0, 10.0), None);
    assert_eq!(allocator.building_idx_containing(0.0, 25.0, 10.0), None);
    assert_eq!(allocator.building_idx_containing(f32::NAN, 0.0, 10.0), None);
}

// `BUILD-05`: a setback surface stays out of the level pad; the same surface unmarked joins it.
#[test]
fn a_setback_surface_stays_out_of_the_pad() {
    let toml = r#"
asset_id = "building.residential.setback"
display_name = "setback"

[building]
placement_mode = "zoned_private"
zone_type = "residential"
density = "medium"
lot_width_cells = 2
lot_depth_cells = 3
household_capacity = 1

[[anchors]]
type = "entrance"
name = "main"
position = [0.0, 0.0, -6.0]
forward = [0.0, 0.0, 1.0]

[[site_surfaces]]
material = "asphalt"
vertices = [[-6.0, -10.0], [6.0, -10.0], [6.0, -2.0], [-6.0, -2.0]]

[[site_surfaces]]
material = "concrete"
setback = true
vertices = [[-1.0, -2.0], [1.0, -2.0], [1.0, 15.0], [-1.0, 15.0]]
"#;
    let manifest: AssetManifest = toml::from_str(toml).unwrap();
    let front = |manifest: &AssetManifest| {
        required_flat_support_footprint_local(manifest, 10.0, 15.0)
            .iter()
            .map(|p| p.y)
            .fold(f32::NEG_INFINITY, f32::max)
    };
    assert_eq!(front(&manifest), -2.0, "the pad ends where the drive starts");
    let mut unmarked = manifest.clone();
    unmarked.site_surfaces[1].setback = false;
    assert_eq!(front(&unmarked), 13.0, "unmarked paving levels to the front strip");
}

// `BUILD-06` F3: a 10 m by 14 m part, its box x -5..5, z -2..12; its outer wall z -2..8, so
// z 8..12 is its canopy, porch and steps and the lawn beyond them; a pillar at x 3..4, z
// 10.5..11.5. A site placed at the origin, unrotated, with no paving.
fn yard_site(footprint: Vec<Vec<[f32; 2]>>) -> BuildingSiteClient {
    let mut part = MeshPart::single_lod0("hall", "hall.glb");
    part.imported_bounds = Some([[-5.0, 0.0, -2.0], [5.0, 6.0, 12.0]]);
    part.footprint = footprint;
    let walls = crate::assets::asset::walls::asset_walls(&[part], [2.0, 4.0, 4.5]).unwrap();
    let square = |h: f32| vec![Vector2::new(-h, -h), Vector2::new(h, -h), Vector2::new(h, h), Vector2::new(-h, h)];
    BuildingSiteClient {
        walls: Some(Box::new(walls.placed(|[x, z]| Vector2::new(x, z)))),
        front_dir: Default::default(),
        ramps: Default::default(),
        yard: Default::default(),
        outline: None,
        placed: false,
        planting_world: Vec::new(),
        footprint_world: square(20.0),
        lot_footprint_world: [Vector2::new(-20.0, -20.0), Vector2::new(20.0, -20.0), Vector2::new(20.0, 20.0), Vector2::new(-20.0, 20.0)],
        support_height_m: 0.0,
        surfaces: Vec::new(),
    }
}

#[test]
fn a_yard_plant_keeps_off_the_outer_wall_inside_the_box_and_off_solids() {
    let at = |x: f32, z: f32| Vector2::new(x, z);
    let boxed = yard_site(Vec::new());
    let walled = yard_site(vec![
        vec![[-5.0, -2.0], [5.0, -2.0], [5.0, 8.0], [-5.0, 8.0]],
        vec![[3.0, 10.5], [4.0, 10.5], [4.0, 11.5], [3.0, 11.5]],
    ]);
    // The box: everything inside it is wall.
    assert!(boxed.blocks_yard_plant(at(0.0, 11.0)));
    assert!(!boxed.blocks_yard_plant(at(0.0, 12.5)));
    // Inside the wall; under the canopy and on the porch, within 3 m of the wall; the lawn
    // inside the box beyond that strip; the pillar; outside the box.
    assert!(walled.blocks_yard_plant(at(0.0, 5.0)));
    assert!(walled.blocks_yard_plant(at(0.0, 9.0)));
    assert!(walled.blocks_yard_plant(at(-4.9, 10.9)));
    assert!(!walled.blocks_yard_plant(at(0.0, 11.1)));
    assert!(!walled.blocks_yard_plant(at(-4.0, 11.5)));
    assert!(walled.blocks_yard_plant(at(3.5, 11.2)));
    assert!(!walled.blocks_yard_plant(at(4.5, 11.3)));
    assert!(!walled.blocks_yard_plant(at(0.0, 12.5)));
    // Kerbs stop at the walls themselves: the outer ring and the pillar, no clearance.
    let yard: Vec<Vec<Vector2>> = walled.yard_walls().map(<[_]>::to_vec).collect();
    assert_eq!(yard.len(), 2);
    assert_eq!(boxed.yard_walls().count(), 1);
}

#[test]
fn a_kerb_runs_to_the_wall_not_to_the_eave_line() {
    use super::edging::{EdgeSite, plan_edges};
    use crate::assets::SiteSurfaceEdge;
    // A walk from the wall (z 8) out past the box's edge (z 12, the canopy's eave line) to z 14.
    let walk = BuildingSiteSurfaceClient {
        material: SiteSurfaceMaterial::Asphalt,
        setback: false,
        name: String::new(),
        vertices_world: vec![Vector2::new(-1.0, 8.0), Vector2::new(1.0, 8.0), Vector2::new(1.0, 14.0), Vector2::new(-1.0, 14.0)],
    };
    let side_kerb = |site: &BuildingSiteClient| {
        let walls: Vec<&[Vector2]> = site.yard_walls().collect();
        let stretches = plan_edges(&EdgeSite {
            surfaces: std::slice::from_ref(&walk),
            kinds: &[SiteSurfaceEdge::Kerb],
            other_paving: &[],
            walls: &walls,
            driveways: &[],
            entrance_walk: None,
            road_seams: &[],
            on_road: &|_| false,
        });
        // No kerb where the walk meets the wall, at z 8.
        assert!(stretches.iter().all(|s| s.from[1].max(s.to[1]) > 8.2), "{stretches:?}");
        stretches
            .iter()
            .filter(|s| s.from[0] > 0.9 && s.to[0] > 0.9)
            .map(|s| (s.from[1] - s.to[1]).abs())
            .sum::<f32>()
    };
    // On the box the kerb along the walk's side stops at the eave line; on the footprint it runs
    // on under the canopy to the wall.
    let boxed = side_kerb(&yard_site(Vec::new()));
    let walled = side_kerb(&yard_site(vec![vec![[-5.0, -2.0], [5.0, -2.0], [5.0, 8.0], [-5.0, 8.0]]]));
    assert!((1.9..2.3).contains(&boxed), "{boxed}");
    assert!((5.9..6.3).contains(&walled), "{walled}");
}

// `TERRAIN-93`: one site facing `facing` with its lot centred at `centre`, in the lot's frame
// (across, towards the street): a 20 m by 20 m lot, a level pad across -8..8 from the back to
// 4 m, two setback drives 3 m wide from the pad's front edge to the lot's front line, each
// along one side of the pad (so its outer shoulder is cut at the pad's extent), and a level
// street 17 m in front of the centre. The corners are `f32` sums as placement makes them.
fn setback_site_facing(facing: Vector2, centre: Vector2) -> (BuildingSiteClient, RoadbedSystem) {
    let across = Vector2::new(-facing.y, facing.x);
    let at = |s: f32, t: f32| centre + across * s + facing * t;
    let rect = |s0: f32, s1: f32, t0: f32, t1: f32| [at(s0, t0), at(s1, t0), at(s1, t1), at(s0, t1)];
    let drive = |s0: f32, s1: f32| BuildingSiteSurfaceClient {
        material: SiteSurfaceMaterial::Asphalt,
        setback: true,
        name: "drive".to_owned(),
        vertices_world: rect(s0, s1, 4.0, 9.9).to_vec(),
    };
    let mut graph = RegionGraph::new();
    let ends = [at(-60.0, 17.0), at(60.0, 17.0)].map(|p| Vector3::new(p.x, 1.0, p.y));
    let nodes = ends.map(|p| graph.add_node(p, crate::simulation::network::types::NodeType::Junction));
    graph.add_edge(road_test_edge(
        nodes[0],
        nodes[1],
        ends.to_vec(),
        10.0,
        crate::simulation::network::types::EdgeClass::Standard,
    ));
    let mut roadbed = RoadbedSystem::new(RegionGraph::CHUNK_SIZE);
    roadbed.compile_dirty(&graph);
    let mut site = BuildingSiteClient {
        front_dir: facing,
        footprint_world: rect(-8.0, 8.0, -8.0, 4.0).to_vec(),
        lot_footprint_world: rect(-10.0, 10.0, -10.0, 10.0),
        support_height_m: 1.0,
        surfaces: vec![drive(-8.0, -5.0), drive(5.0, 8.0)],
        ..square_site_with_surface()
    };
    site.ramps = super::resolve_ramps(&site, &roadbed);
    (site, roadbed)
}

// `TERRAIN-93`: on a street off the axes a setback ramp leaves the pad's front edge, like on
// the axes: every ruling's pad end lies on the drive's own stretch of the front edge (the
// paving and its shoulders, within the pad's extent), and no point inside the pad lies in a
// ramp. The pad's side runs along the facing only within the rounding of its `f32` corners, so
// the far corner of a side can be the pad's extreme across.
#[test]
fn a_setback_ramp_leaves_the_pads_front_edge_on_a_skewed_street() {
    let kuopio = Vector2::new(-0.998_318_5, -0.057_967_503);
    let turned = |degrees: f32| Vector2::from_angle(degrees.to_radians());
    let facings = [kuopio, -kuopio]
        .into_iter()
        .chain([0.0, 90.0, 180.0, 270.0, 3.0, 5.0, 17.0, 45.0, 135.0, 225.0, 315.0, 61.0].map(turned));
    for facing in facings {
        for centre in [Vector2::new(80.37, -983.11), Vector2::new(-412.6, 655.9)] {
            let (site, _) = setback_site_facing(facing, centre);
            let across = Vector2::new(-facing.y, facing.x);
            let eased: Vec<_> = site.ramps.iter().filter(|ramp| ramp.eased).collect();
            assert_eq!(eased.len(), 2, "facing {facing:?}: a ramp a drive");
            for (ramp, stretch) in eased.iter().zip([[-8.0, -4.25], [4.25, 8.0]]) {
                for ruling in ramp.rulings {
                    let (s, t) = ((ruling.pad - centre).dot(across), (ruling.pad - centre).dot(facing));
                    assert!(
                        (t - 4.0).abs() <= 0.001 && s >= stretch[0] - 0.001 && s <= stretch[1] + 0.001,
                        "facing {facing:?} centre {centre:?}: a ruling's pad end at {s} across, \
                         {t} deep, off the front edge (4 deep) over {stretch:?}"
                    );
                }
            }
            // A quarter metre lattice over the pad, 2 cm inside its sides.
            for i in 0..=64 {
                for j in 0..=48 {
                    let (s, t) = (i as f32 * 0.25 - 8.0, j as f32 * 0.25 - 8.0);
                    let p = centre + across * s.clamp(-7.98, 7.98) + facing * t.clamp(-7.98, 3.98);
                    assert!(site.contains_point(p), "facing {facing:?}: pad point {p:?}");
                    assert!(
                        !site.ramp_holds(p),
                        "facing {facing:?} centre {centre:?}: the pad point {s} across, {t} deep \
                         lies in a ramp"
                    );
                }
            }
        }
    }
}
