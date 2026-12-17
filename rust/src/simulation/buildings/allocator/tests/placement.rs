// SPDX-License-Identifier: GPL-3.0-or-later

//! Explicit-site and zoning-overlap validation tests.

use super::support::*;
use super::*;

#[test]
fn sloped_frontage_projection_round_trips_the_shared_attachment() {
    let mut graph = RegionGraph::new();
    let mut network = TransitNetwork::new();
    let mut zoning = ZoningSystem::new(&WorldConfig::default());
    let mut allocator = BuildingAllocator::new();
    network.add_road(
        &mut graph,
        vec![
            Vector3::new(0.0, 10.0, 0.0),
            Vector3::new(40.0, 30.0, 0.0),
            Vector3::new(80.0, 10.0, 20.0),
            Vector3::new(120.0, 25.0, 20.0),
        ],
        1,
        1,
        crate::simulation::network::types::EdgeClass::Standard,
        &mut zoning,
        &mut allocator,
    );
    for t in [0.1, 0.4, 0.6, 0.9] {
        for side in [-1.0, 1.0] {
            let point = BuildingAllocator::sample_pos_on_edge(&graph, 0, t);
            let tangent = BuildingAllocator::sample_tangent_on_edge(&graph, 0, t);
            let offset = point + Vector2::new(tangent.y, -tangent.x) * side * 5.0;
            let projection =
                BuildingAllocator::project_point_to_edge_centerline(0, graph.edge(0), offset)
                    .unwrap();
            assert!(
                (projection.t - t).abs() < 0.00001,
                "slope changed frontage: {projection:?}, expected {t}"
            );
            assert_eq!(projection.side, side as i8);
            assert!(
                BuildingAllocator::sample_pos_on_edge(&graph, 0, projection.t).distance_to(point)
                    < 0.001
            );
        }
    }
}

#[test]
fn explicit_roadside_site_rejects_missing_surface_without_raw_terrain_fallback() {
    let config = WorldConfig::default();
    let mut zoning = ZoningSystem::new(&config);
    let mut graph = RegionGraph::new();
    let mut network = TransitNetwork::new();
    let mut allocator = BuildingAllocator::new();
    let asset = register_test_power_service_asset(&mut allocator, "test", "power");
    network.add_road(
        &mut graph,
        vec![Vector3::ZERO, Vector3::new(100.0, 0.0, 0.0)],
        1,
        1,
        crate::simulation::network::types::EdgeClass::Standard,
        &mut zoning,
        &mut allocator,
    );
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = crate::simulation::economy::definitions::load_runtime_economy_tuning().unwrap();
    let terrain = flat_test_terrain();
    let revision = allocator.building_ref_revision();
    let result = allocator.execute_explicit_service_placement(
        &asset,
        Vector2::new(50.0, 20.0),
        &zoning,
        &graph,
        &network.roadbed,
        &terrain,
        &catalog,
        &tuning,
    );
    assert_eq!(
        result,
        Err(ExplicitServicePlacementRejection::FrontageRoadSurfaceMissing)
    );
    assert!(allocator.buildings.is_empty() && allocator.building_sites.is_empty());
    assert_eq!(allocator.building_ref_revision(), revision);
    assert!(allocator.take_pending_site_dirty_bounds().is_empty());
}

// `ROAD-109`: a placed building stands on a side with a sidewalk. The preview keeps the pose and
// says why; the commit refuses the same site and changes nothing. A road with none refuses both
// sides, and a sidewalk given to the side lets the same site through.
#[test]
fn explicit_placement_needs_a_sidewalk_on_its_side() {
    use crate::simulation::network::graph::SidewalkSides;
    let config = WorldConfig::default();
    let mut zoning = ZoningSystem::new(&config);
    let mut graph = RegionGraph::new();
    let mut network = TransitNetwork::new();
    let mut allocator = BuildingAllocator::new();
    let asset_id = register_test_power_service_asset(&mut allocator, "base", "building.power.test");
    network.add_road(
        &mut graph,
        vec![Vector3::ZERO, Vector3::new(200.0, 0.0, 0.0)],
        1,
        1,
        crate::simulation::network::types::EdgeClass::Standard,
        &mut zoning,
        &mut allocator,
    );
    let terrain = compiled_flat_test_terrain(&mut network, &graph);
    let catalog = load_runtime_economy_catalog().expect("catalog");
    let tuning =
        crate::simulation::economy::definitions::load_runtime_economy_tuning().expect("tuning");
    // The left of a road running +x is -z.
    for (sides, left, right) in [
        (SidewalkSides::LEFT, true, false),
        (SidewalkSides::RIGHT, false, true),
        (SidewalkSides::NONE, false, false),
    ] {
        graph.edge_mut(0).set_sidewalks(sides);
        for (z, allowed) in [(-8.0, left), (8.0, right)] {
            let point = Vector2::new(170.0, z);
            let preview = allocator
                .preview_explicit_service_placement(
                    &asset_id,
                    point,
                    &zoning,
                    &graph,
                    &network.roadbed,
                    &terrain,
                    &catalog,
                )
                .expect("a resolved pose");
            assert_eq!(preview.valid, allowed, "{sides:?} at z {z}");
            if !allowed {
                assert_eq!(preview.rejection, Some(ExplicitServicePlacementRejection::NoSidewalk));
                let count = allocator.buildings.len();
                assert_eq!(
                    allocator.execute_explicit_service_placement(
                        &asset_id,
                        point,
                        &zoning,
                        &graph,
                        &network.roadbed,
                        &terrain,
                        &catalog,
                        &tuning,
                    ),
                    Err(ExplicitServicePlacementRejection::NoSidewalk)
                );
                assert_eq!(allocator.buildings.len(), count, "nothing is built");
            }
        }
    }
    graph.edge_mut(0).set_sidewalks(SidewalkSides::RIGHT);
    allocator
        .execute_explicit_service_placement(
            &asset_id,
            Vector2::new(170.0, 8.0),
            &zoning,
            &graph,
            &network.roadbed,
            &terrain,
            &catalog,
            &tuning,
        )
        .expect("the sidewalk side builds");
}

#[test]
fn explicit_placement_survives_transform_rebuild_on_both_road_sides() {
    let config = WorldConfig::default();
    let mut zoning = ZoningSystem::new(&config);
    let mut graph = RegionGraph::new();
    let mut network = TransitNetwork::new();
    let mut allocator = BuildingAllocator::new();
    let asset_id = register_test_power_service_asset(&mut allocator, "base", "building.power.test");
    network.add_road(
        &mut graph,
        vec![Vector3::ZERO, Vector3::new(200.0, 0.0, 0.0)],
        1,
        1,
        crate::simulation::network::types::EdgeClass::Standard,
        &mut zoning,
        &mut allocator,
    );
    let terrain = compiled_flat_test_terrain(&mut network, &graph);
    let catalog = load_runtime_economy_catalog().expect("catalog");
    let tuning =
        crate::simulation::economy::definitions::load_runtime_economy_tuning().expect("tuning");
    for z in [-8.0, 8.0] {
        allocator
            .execute_explicit_service_placement(
                &asset_id,
                Vector2::new(170.0, z),
                &zoning,
                &graph,
                &network.roadbed,
                &terrain,
                &catalog,
                &tuning,
            )
            .expect("explicit placement");
    }
    let placed = allocator.buildings.clone();
    let sites = allocator.building_sites.clone();
    for building in &mut allocator.buildings {
        assert_eq!(building.parcel_id, LandId::NONE);
        assert_eq!(building.cell_x, 0);
        assert!(building.frontage_t > 0.8);
        // SQL stores the attachment and support plane, but reconstructs these fields.
        building.center_x = 0.0;
        building.center_y = 0.0;
        building.facing_dir = Vector2::ZERO;
        building.side_offset = 0.0;
    }
    allocator
        .recompute_derived_transforms(&graph, &zoning)
        .unwrap();
    for (idx, expected) in placed.iter().enumerate() {
        let actual = &allocator.buildings[idx];
        assert_eq!(
            (actual.center_x, actual.center_y),
            (expected.center_x, expected.center_y)
        );
        assert_eq!(actual.facing_dir, expected.facing_dir);
        assert_eq!(actual.side_offset, expected.side_offset);
        assert_eq!(actual.support_height_m, expected.support_height_m);
        assert_eq!(
            allocator.building_sites[idx].footprint_world,
            sites[idx].footprint_world
        );
        assert_eq!(
            allocator.building_sites[idx].lot_footprint_world,
            sites[idx].lot_footprint_world
        );
        assert_eq!(
            allocator.building_sites[idx].support_height_m,
            sites[idx].support_height_m
        );
    }
}

#[test]
fn explicit_service_preview_rejects_site_overlapping_nearby_road() {
    let map_cfg = WorldConfig::default();
    let mut zoning = ZoningSystem::new(&map_cfg);
    let mut graph = RegionGraph::new();
    let mut network = TransitNetwork::new();
    let mut allocator = BuildingAllocator::new();
    let asset_id = register_test_power_service_asset(&mut allocator, "base", "building.power.test");

    network.add_road(
        &mut graph,
        vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)],
        1,
        1,
        crate::simulation::network::types::EdgeClass::Standard,
        &mut zoning,
        &mut allocator,
    );
    network.add_road(
        &mut graph,
        vec![Vector3::new(0.0, 0.0, 20.0), Vector3::new(100.0, 0.0, 20.0)],
        1,
        1,
        crate::simulation::network::types::EdgeClass::Standard,
        &mut zoning,
        &mut allocator,
    );
    let terrain = compiled_flat_test_terrain(&mut network, &graph);
    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");

    let preview = allocator
        .preview_explicit_service_placement(
            &asset_id,
            Vector2::new(50.0, 8.0),
            &zoning,
            &graph,
            &network.roadbed,
            &terrain,
            &catalog,
        )
        .expect("service placement should resolve to the nearest frontage");

    assert!(!preview.valid);
    assert_eq!(
        preview.rejection,
        Some(ExplicitServicePlacementRejection::RoadOverlap)
    );
}

// A zoning profile has stock when the spawn filter finds a building for it: an empty registry
// stocks none, and a low-density house stocks residential low but not residential medium.
#[test]
fn stocked_zone_profiles_follow_the_spawn_filter() {
    use crate::simulation::zoning::{ZoneDensity, load_builtin_profile_registry};
    let profiles = load_builtin_profile_registry().unwrap();
    let catalog = load_runtime_economy_catalog().unwrap();
    let mut allocator = BuildingAllocator::new();
    assert!(
        allocator
            .stocked_zone_profiles(&profiles, &catalog)
            .is_empty()
    );
    register_test_asset(&mut allocator, "test", "house", ZoneClass::Residential);
    let id = |density| {
        profiles
            .runtime_id_for_zone_density(ZoneType::Residential, density)
            .unwrap()
    };
    assert_eq!(
        allocator.stocked_zone_profiles(&profiles, &catalog),
        vec![id(ZoneDensity::Low)]
    );
    assert_ne!(id(ZoneDensity::Low), id(ZoneDensity::Medium));
}
