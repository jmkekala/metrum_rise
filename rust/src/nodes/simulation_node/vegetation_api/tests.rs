// SPDX-License-Identifier: GPL-3.0-or-later

//! Deterministic edit, persistence, patch ownership and bounded-cost regressions.

use super::*;
use crate::nodes::sim::core::RoadCommitRequest;
use crate::simulation::buildings::allocator::yard::YardEvent;
use super::placement::plan_add;
use crate::simulation::vegetation::edits::{CanopyKind, canopy_model};
use crate::simulation::vegetation::site::CanopyMix;
use crate::simulation::vegetation::{VegetationConfig, VegetationGenerator};
use std::collections::HashSet;
use std::time::Instant;

pub(super) fn core() -> SimCore {
    super::super::tests::vegetation_test_core(VegetationConfig::default())
}

// Only a graph edge and its compiled surface: no zoning, lane rebuild or spawning.
pub(super) fn vegetation_test_path(core: &mut SimCore, from: Vector2, to: Vector2, lanes: u8) {
    use crate::simulation::network::graph::Edge;
    use crate::simulation::network::types::{EdgeClass, NodeType, TransitType};
    let y = core.heightmap.sample_height_world(0.0, 0.0);
    let points = [Vector3::new(from.x, y, from.y), Vector3::new(to.x, y, to.y)];
    let start = core.region_graph.add_node(points[0], NodeType::Junction);
    let end = core.region_graph.add_node(points[1], NodeType::Junction);
    let edge = core.region_graph.add_edge(Edge {
        start_node: start,
        end_node: end,
        primary_type: if lanes == 0 {
            TransitType::Foot
        } else {
            TransitType::Road
        },
        allowed_types: crate::simulation::network::types::TransitFlags::FOOT,
        class: EdgeClass::Standard,
        width: if lanes == 0 {
            2.0
        } else {
            f32::from(lanes * 2) * crate::config::LANE_WIDTH
        },
        fwd_lanes: lanes,
        bkw_lanes: lanes,
        physical_length: points[0].distance_to(points[1]),
        physical_geometry: points.to_vec(),
        geometry: points.to_vec(),
        ..Default::default()
    });
    core.region_graph.rebuild_all_indices();
    core.transit_network.roadbed.mark_edge_dirty(edge);
}

pub(super) fn commit_vegetation_test_road(core: &mut SimCore, points: [Vector3; 2]) {
    core.precompute_road_mesh_data();
    let outcome = core.commit_road(
        RoadCommitRequest {
            points: points.to_vec(),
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

fn assert_terrain_query_index_fresh(core: &SimCore, stage: &str) {
    let mut fresh = crate::simulation::terrain::graded::TerrainQueryIndex::default();
    fresh.rebuild_all(&core.transit_network.roadbed, &core.allocator);
    assert!(
        core.terrain_query_index.same_inputs(&fresh),
        "{stage}: incremental inputs differ from rebuild: {}",
        core.terrain_query_index.difference(&fresh)
    );
}

#[test]
fn vegetation_gather_after_a_road_edit_and_undo_reads_only_live_pieces() {
    let mut core = core();
    let cell_m = core.config.zone_cell_m;
    core.allocator.prepare_building_site_query_index(cell_m);
    let y = 20.0;
    commit_vegetation_test_road(
        &mut core,
        [Vector3::new(-120.0, y, 10.0), Vector3::new(120.0, y, 10.0)],
    );
    assert_terrain_query_index_fresh(&core, "first road commit");
    commit_vegetation_test_road(
        &mut core,
        [Vector3::new(0.0, y, 10.0), Vector3::new(0.0, y, 130.0)],
    );
    assert_terrain_query_index_fresh(&core, "second road commit");
    commit_vegetation_test_road(
        &mut core,
        [Vector3::new(-120.0, y, 70.0), Vector3::new(-10.0, y, 70.0)],
    );
    assert_terrain_query_index_fresh(&core, "third road commit");
    commit_vegetation_test_road(
        &mut core,
        [Vector3::new(60.0, y, 10.0), Vector3::new(60.0, y, 80.0)],
    );
    assert_terrain_query_index_fresh(&core, "renderer-shaped road commit");
    let _ = clear_site(&core, -10.0, 70.0, CANOPY_CLEAR_RADIUS_M, 3.0, false);
    let side = core.get_hovered_edge_internal(0.0, 100.0);
    assert!(side >= 0);
    let index_generation = core.terrain_query_index.generation();
    // The roads are grounded (`ROAD-61` round R8f: drawn 380 m under the terrain without the
    // tunnel intent, they were tunnels before, which this edit made bridges); the class edit
    // makes the side road a tunnel. A grounded road made a bridge splices a chunk that differs
    // from a full emission (found by round R8f, `ROAD-97`).
    core.set_edge_class_internal(side, 2);
    core.precompute_road_mesh_data();
    assert_ne!(
        core.terrain_query_index.generation(),
        index_generation,
        "the canonical roadbed publication must advance its derived query index"
    );
    let _ = clear_site(&core, -10.0, 70.0, CANOPY_CLEAR_RADIUS_M, 3.0, false);
    assert_terrain_query_index_fresh(&core, "road class edit");
    core.sculpt_terrain_internal(Vector2::new(0.0, 42.0), 26.0, -5.0);
    assert_terrain_query_index_fresh(&core, "road regrade after base edit");
    assert!(core.undo_action_internal());
    assert_terrain_query_index_fresh(&core, "base edit undo");

    // This is the vegetation path that used to pass an index-retained, removed PieceId to
    // `RoadbedSystem::wall_seams_in_bounds` after the undo.
    let _ = clear_site(&core, -10.0, 70.0, CANOPY_CLEAR_RADIUS_M, 3.0, false);
}

#[test]
fn vegetation_footpath_clearance_catches_gaps_between_footprint_samples() {
    let mut core = core();
    // The 2.1 m path spans z 2.45..4.55.
    vegetation_test_path(
        &mut core,
        Vector2::new(-60.0, 3.5),
        Vector2::new(60.0, 3.5),
        0,
    );
    core.transit_network
        .roadbed
        .compile_dirty(&core.region_graph);
    assert!(core.transit_network.roadbed.is_current());
    // Neither the old centre row nor its +/-6 m rows touch the paving.
    assert!(clear_site(
        &core,
        0.0,
        0.0,
        CANOPY_CLEAR_RADIUS_M,
        3.0,
        false
    ));
    for z in [0.0, 7.4] {
        assert!(!placement_clear(&core, 0.0, z, VegetationLayer::Canopy));
    }
    assert!(placement_clear(&core, 0.0, 7.7, VegetationLayer::Canopy));
    // Tree-only: ground cover keeps its sampled clearance; brushed trees share the rule.
    assert!(placement_clear(
        &core,
        0.0,
        -0.1,
        VegetationLayer::Understory
    ));
    let tree = Plant {
        x: 0.0,
        z: 7.4,
        yaw: 0.0,
        scale: 1.0,
        species: 0,
        variant: VARIANT_FROM_SEED,
    };
    assert!(!placement::authored_clear(&core, &tree));
    assert!(placement::authored_clear(&core, &Plant { z: 7.7, ..tree }));
}

#[test]
fn vegetation_later_footpath_edit_clears_trees_by_the_same_rule() {
    let mut core = core();
    let p = first_candidate(&core, true);
    let pos = Vector2::new(p.x, p.z);
    let key = PatchLayout::new(&core).key(p.x, p.z);
    let generation = core.vegetation_edits.patch_generation(key);
    vegetation_test_path(
        &mut core,
        pos + Vector2::new(-60.0, 2.0),
        pos + Vector2::new(60.0, 2.0),
        0,
    );
    core.rebuild_network_surface_terrain_internal_with_entrance_rebuild(false);
    // Paving starts 0.95 m off the candidate, between its footprint rows.
    assert!(core.vegetation_edits.patch_generation(key) > generation);
    assert!(!placement_clear(&core, p.x, p.z, VegetationLayer::Canopy));
}

#[test]
fn vegetation_lamp_clearance_uses_local_poles_across_offset_chunk_boundaries() {
    use crate::simulation::network::render::NetworkMeshData;
    use crate::simulation::network::render::road::street_lights::{StreetLight, StreetLightKind};
    use crate::simulation::network::roadbed::RoadbedSystem;
    use std::sync::Arc;
    let mut core = core();
    core.transit_network.roadbed = RoadbedSystem::new_with_chunk_grid(512.0, 37.0, -20.0);
    // Footpath paving spans z -7.05..-4.95; its post-top light stands 0.5 m beyond.
    vegetation_test_path(
        &mut core,
        Vector2::new(-60.0, -6.0),
        Vector2::new(60.0, -6.0),
        0,
    );
    core.transit_network
        .roadbed
        .compile_dirty(&core.region_graph);
    assert!(core.transit_network.roadbed.is_current());
    let mut mesh = NetworkMeshData::new();
    // World position (36, -4.45), one metre before a shifted chunk boundary, local to the
    // centre (-219, 236) of chunk (-1, 0).
    mesh.street_lights.push(StreetLight {
        position: Vector3::new(255.0, 0.0, -240.45),
        yaw: 0.0,
        kind: StreetLightKind::Path,
    });
    let mesh = Arc::new(mesh);
    core.cached_road_mesh_chunks
        .insert((-1, 0), Arc::clone(&mesh));
    let check = |core: &SimCore| {
        // 3.87 m from the pole across the chunk boundary, 3.45 m from the paving.
        assert!(clear_site(
            core,
            38.5,
            -1.5,
            CANOPY_CLEAR_RADIUS_M,
            3.0,
            false
        ));
        assert!(!placement_clear(core, 38.5, -1.5, VegetationLayer::Canopy));
        assert!(placement_clear(core, 39.5, -1.5, VegetationLayer::Canopy));
        assert!(placement_clear(
            core,
            38.5,
            -1.5,
            VegetationLayer::Understory
        ));
    };
    check(&core);
    // Unrelated background chunks never enter the local pole loop.
    for x in 100..1100 {
        core.cached_road_mesh_chunks
            .insert((x, 100), Arc::clone(&mesh));
    }
    check(&core);
}

fn scatter(core: &SimCore, canopy: bool) -> Vec<f32> {
    let layer = if canopy {
        VegetationLayer::Canopy
    } else {
        VegetationLayer::Understory
    };
    let (cell_m, _) = grid(core, layer);
    let origin = Vector2::new(-255.0, -255.0);
    // Relative to the patch, which is what every assertion here was written against. The
    // f32 subtraction is the one the packing itself did before it packed world positions.
    let mut records = scatter_layer(
        core,
        origin,
        510.0,
        cell_m,
        if canopy { CANOPY_SALT } else { UNDERSTORY_SALT },
        canopy,
    );
    for record in records.as_chunks_mut::<6>().0 {
        record[0] -= origin.x;
        record[2] -= origin.y;
    }
    records
}

fn first_candidate(core: &SimCore, accepted: bool) -> Plant {
    let (cell_m, salt) = grid(core, VegetationLayer::Canopy);
    crate::thread_pools::install(|| {
        disc_cells(Vector2::ZERO, 128.0, cell_m, VegetationLayer::Canopy)
            .find_first(|cell| evaluate_cell(core, *cell, cell_m, salt).is_some() == accepted)
    })
    .map(|cell| {
        // An accepted cell reports the species the generator picked, so a caller can paint
        // that same species back. A rejected cell holds no plant and has no species.
        evaluate_cell(core, cell, cell_m, salt).unwrap_or_else(|| {
            let [x, z, yaw, scale] = candidate(cell.x, cell.z, cell_m, salt);
            Plant {
                x,
                z,
                yaw,
                scale,
                species: 0,
                variant: VARIANT_FROM_SEED,
            }
        })
    })
    .unwrap()
}

#[test]
fn bulldoze_plant_lookup_is_bounded_and_removes_one_coincident_plant() {
    let mut core = core();
    core.vegetation.config.enabled = false;
    assert!(add_at(&mut core, Vector2::new(1.0, 1.0), 2));
    assert!(add_at(&mut core, Vector2::new(3.0, 1.0), 3));
    let picked = plant_at(&core, Vector2::new(2.0, 1.0)).unwrap();
    assert_eq!(
        (picked.0.plant.x, picked.0.plant.z, picked.0.plant.species),
        (1.0, 1.0, 2)
    );
    assert!(picked.1 > 0.0);
    assert_eq!(plant_at(&core, Vector2::new(2.0, 1.0)), Some(picked));
    assert_eq!(plant_at(&core, Vector2::new(1.0, 1.0)), Some(picked));
    assert!(plant_at(&core, Vector2::new(1.0, 5.01)).is_none());
    assert!(plant_at(&core, Vector2::new(f32::NAN, 1.0)).is_none());
    assert!(add_at(&mut core, Vector2::new(1.0, 1.0), 0));
    assert_eq!(plant_at(&core, Vector2::new(1.0, 1.0)), Some(picked));
    assert!(remove_target(&mut core, picked.0));
    assert!(!remove_target(&mut core, picked.0));
    assert_eq!(
        plant_at(&core, Vector2::new(1.0, 1.0))
            .unwrap()
            .0
            .plant
            .species,
        0
    );
    assert!(core.undo_action_internal());
    // Area clear still removes both classes at the same position.
    assert_eq!(remove_at(&mut core, Vector2::new(1.0, 1.0), 0.0, 0), 2);
    assert_eq!(
        plant_at(&core, Vector2::new(3.0, 1.0))
            .unwrap()
            .0
            .plant
            .species,
        3
    );
}

#[test]
fn vegetation_removal_matches_scatter_disc_in_both_layers() {
    let mut core = core();
    assert!(add_at(&mut core, Vector2::ZERO, 0));
    let before = [scatter(&core, true), scatter(&core, false)];
    let pos = Vector2::new(9.0, -7.0);
    let radius = 63.0;
    let expected = before.each_ref().map(|records| {
        records
            .as_chunks::<6>()
            .0
            .iter()
            .filter(|r| {
                Vector2::new(r[0] - 255.0, r[2] - 255.0).distance_squared_to(pos) > radius * radius
            })
            .flatten()
            .copied()
            .collect::<Vec<_>>()
    });
    let count = remove_at(&mut core, pos, radius, 0);
    assert!(count > 1);
    assert_eq!(
        count * 6,
        before.iter().map(Vec::len).sum::<usize>() - expected.iter().map(Vec::len).sum::<usize>()
    );
    assert_eq!([scatter(&core, true), scatter(&core, false)], expected);
    assert_eq!(remove_at(&mut core, pos, radius, 0), 0);
}

#[test]
fn vegetation_point_and_brush_respect_visible_generated_stems() {
    let mut core = core();
    let generated = first_candidate(&core, true);
    let pos = Vector2::new(generated.x, generated.z);
    assert!(!add_at(&mut core, pos + Vector2::new(1.0, 0.0), 1));
    assert!(add_at(&mut core, pos, 2));
    paint_at(&mut core, pos, 32.0, 4, 0, usize::MAX);
    for p in authored(&core).into_iter().filter(|p| p.species < 2) {
        assert!((p.x - generated.x).powi(2) + (p.z - generated.z).powi(2) >= 2.5 * 2.5);
    }
}

#[test]
fn vegetation_point_plan_matches_stored_plant() {
    let mut core = super::super::tests::vegetation_test_core(VegetationConfig {
        enabled: false,
        ..Default::default()
    });
    prepare_sites(&mut core);
    for (i, option) in [3, 4, 6, 8, 11, 20].into_iter().enumerate() {
        let pos = Vector2::new(0.625 + i as f32 * 20.0, -1.25);
        let request = PointAdd::new(&core, pos, option).unwrap();
        let (cell, planned) = plan_add(&core, request).unwrap();
        assert_eq!(planned.variant & FIXED_LOOK, 0);
        assert_eq!(core.vegetation_edits.cell(cell).1, &[]);
        assert!(add_at(&mut core, pos, option));
        assert_eq!(core.vegetation_edits.cell(cell).1, &[planned]);
    }
}

#[test]
fn vegetation_held_pick_is_pure_across_positions_and_size_steps() {
    use brush::DEFAULT_SCALE;

    let mut core = super::super::tests::vegetation_test_core(VegetationConfig {
        enabled: false,
        ..Default::default()
    });
    prepare_sites(&mut core);
    let pos = Vector2::new(0.625, -1.25);
    let other_pos = Vector2::new(20.625, 10.75);
    let before = core.vegetation_edits.epoch();
    for (option, preset) in brush::PRESETS.iter().enumerate() {
        if preset.is_hedge() {
            continue;
        }
        let option = option as i64;
        let plan = |pos, step| {
            let request = PointAdd::for_pick(&core, pos, option).unwrap();
            plan_add_pick(&core, request, 0xABCD_1234, step).unwrap()
        };
        let (_, smallest) = plan(pos, 0);
        let mut previous = f64::NEG_INFINITY;
        for step in 0..=4 {
            let (cell, held) = plan(pos, step);
            assert_eq!((cell, held), plan(pos, step));
            let (other_cell, moved) = plan(other_pos, step);
            assert_ne!(cell, other_cell);
            assert_eq!(
                moved,
                Plant {
                    x: other_pos.x,
                    z: other_pos.y,
                    ..held
                }
            );
            assert_eq!(held.species, smallest.species);
            assert_eq!(held.yaw.to_bits(), smallest.yaw.to_bits());
            assert_ne!(held.variant & !FIXED_LOOK, VARIANT_FROM_SEED);
            let model = held_canopy_model(&held);
            if !matches!(model, Some((CanopyKind::Pine | CanopyKind::Spruce, _))) {
                assert_eq!(held.variant, smallest.variant);
            }
            let drawn_height = f64::from(held.scale) * model.map_or(1.0, |(_, height)| height);
            assert!(drawn_height > previous);
            if held.species >= SPECIES_BUSH as u8 {
                let fraction = step as f32 / 4.0;
                let legacy = DEFAULT_SCALE.0 + fraction * (DEFAULT_SCALE.1 - DEFAULT_SCALE.0);
                assert_eq!(held.scale, preset.size(legacy));
            }
            previous = drawn_height;
        }
        assert_eq!(plan(pos, i64::MIN), plan(pos, 0));
        assert_eq!(plan(pos, i64::MAX), plan(pos, 4));
    }
    assert_eq!(core.vegetation_edits.epoch(), before);
}

fn held_canopy_model(plant: &Plant) -> Option<(CanopyKind, f64)> {
    let pin = usize::from((plant.variant & !FIXED_LOOK) - 1);
    canopy_model(usize::from(plant.species), pin).map(|(kind, height)| (kind, f64::from(height)))
}

#[test]
fn vegetation_held_pick_canopy_bands_cover_every_preset_variant() {
    let mut core = super::super::tests::vegetation_test_core(VegetationConfig {
        enabled: false,
        ..Default::default()
    });
    prepare_sites(&mut core);
    let pos = Vector2::ZERO;
    for (option, variant_count) in [
        (0, 9),
        (1, 12),
        (4, 5),
        (5, 4),
        (6, 8),
        (7, 4),
        (8, 21),
        (9, 21),
        (10, 13),
        (31, 3),
        (32, 3),
    ] {
        let mut seen = HashSet::new();
        let plan = |pick, step| {
            let request = PointAdd::for_pick(&core, pos, option).unwrap();
            plan_add_pick(&core, request, pick, step).unwrap().1
        };
        for pick in 0..2048 {
            let plants = std::array::from_fn::<_, 5, _>(|step| plan(pick, step as i64));
            let conifer = plants[0].species == SPECIES_CONIFER as u8;
            let band: [f64; 5] = if conifer {
                [4.0, 10.0, 16.0, 22.0, 28.0]
            } else if option == 31 {
                [4.0, 7.0, 10.0, 13.0, 16.0]
            } else if option == 32 {
                [4.0, 6.0, 8.0, 10.0, 12.0]
            } else {
                [4.0, 9.0, 14.0, 19.0, 24.0]
            };
            let mut previous = 0.0;
            for (step, (plant, nominal)) in plants.iter().zip(band).enumerate() {
                seen.insert((plant.species, plant.variant));
                let (kind, model_height) = held_canopy_model(plant).unwrap();
                let scale = f64::from(plant.scale);
                let target = if conifer {
                    // The smallest spruce may use a mature mesh at 4 m. Pine uses a young form.
                    assert!((0.15..=1.3).contains(&scale));
                    nominal.min(1.3 * model_height)
                } else {
                    nominal
                };
                let drawn = scale * model_height;
                assert!(
                    (drawn - target).abs() < 0.000_004,
                    "{option}/{pick}/{step}: {drawn}"
                );
                assert!(drawn > previous && drawn <= band[4]);
                if kind == CanopyKind::Pine {
                    let expected = if nominal <= 12.5 {
                        plants[0]
                    } else {
                        plants[2]
                    };
                    assert_eq!(plant.variant, expected.variant);
                    assert_eq!(model_height < 10.0, nominal <= 12.5);
                } else if kind == CanopyKind::Spruce
                    && nominal > 1.3 * held_canopy_model(&plants[0]).unwrap().1
                {
                    // A smaller spruce cannot stretch this far: the tall one stands in.
                    assert!(model_height > 21.0);
                } else {
                    assert_eq!(plant.variant, plants[0].variant);
                }
                previous = drawn;
            }
        }
        assert_eq!(seen.len(), variant_count, "preset {option}");
    }
}

#[test]
fn vegetation_held_pick_plan_matches_storage_and_uses_size_for_occupancy() {
    let mut core = super::super::tests::vegetation_test_core(VegetationConfig {
        enabled: false,
        ..Default::default()
    });
    prepare_sites(&mut core);
    for (i, option) in [2, 3, 4, 6, 8, 11, 20].into_iter().enumerate() {
        let pos = Vector2::new(i as f32 * 20.0, 0.0);
        let pick = i as u32;
        let request = PointAdd::for_pick(&core, pos, option).unwrap();
        let (cell, planned) = plan_add_pick(&core, request, pick, 3).unwrap();
        assert_eq!(planned.variant & FIXED_LOOK, FIXED_LOOK);
        assert_eq!(core.vegetation_edits.cell(cell).1, &[]);
        assert!(add_pick_at(&mut core, pos, option, pick, 3));
        assert_eq!(core.vegetation_edits.cell(cell).1, &[planned]);
    }
    // A birch stands 2.5 m away. A small held tree fits, but the largest step needs more room.
    let pos = Vector2::new(62.5, 0.0);
    let request = || PointAdd::for_pick(&core, pos, 8).unwrap();
    assert!(plan_add_pick(&core, request(), 53, 0).is_ok());
    let (reason, blocked) = plan_add_pick(&core, request(), 53, 4).unwrap_err();
    assert_eq!(reason, AddRefusal::Occupied);
    assert!(blocked.scale > 1.0);
    assert!(!add_pick_at(&mut core, pos, 8, 53, 4));
}

#[test]
fn vegetation_point_plan_reports_each_refusal_without_planting() {
    let mut core = super::super::tests::vegetation_test_core(VegetationConfig {
        enabled: false,
        ..Default::default()
    });
    prepare_sites(&mut core);
    let check = |core: &mut SimCore, pos, option, expected| {
        let reason = PointAdd::new(core, pos, option)
            .and_then(|request| plan_add(core, request).map_err(|(reason, _)| reason))
            .unwrap_err();
        assert_eq!(reason, expected);
        let before = core.vegetation_edits.epoch();
        assert!(!add_at(core, pos, option));
        assert_eq!(core.vegetation_edits.epoch(), before);
    };
    check(&mut core, Vector2::ZERO, 99, AddRefusal::InvalidPreset);
    for x in [1279.0, 1281.0] {
        check(&mut core, Vector2::new(x, 0.0), 6, AddRefusal::OutsideMap);
    }
    assert!(add_at(&mut core, Vector2::ZERO, 6));
    check(&mut core, Vector2::new(1.0, 0.0), 4, AddRefusal::Occupied);

    vegetation_test_path(
        &mut core,
        Vector2::new(-60.0, 3.5),
        Vector2::new(60.0, 3.5),
        0,
    );
    core.transit_network
        .roadbed
        .compile_dirty(&core.region_graph);
    core.terrain_query_index
        .rebuild_all(&core.transit_network.roadbed, &core.allocator);
    check(
        &mut core,
        Vector2::new(15.0, 3.5),
        6,
        AddRefusal::BuiltSurface,
    );
    check(
        &mut core,
        Vector2::new(15.0, 7.4),
        6,
        AddRefusal::TreeSetback,
    );

    // Sample (172, 172) of the 8 m grid lies at (96, 96).
    core.heightmap.set_height(172, 172, 800.0);
    check(
        &mut core,
        Vector2::new(96.0, 96.0),
        6,
        AddRefusal::UnevenGround,
    );
    let mut depth = core.watermap.clone_baseline_depth_dense();
    depth.fill(1.0);
    core.watermap
        .replace_baseline_depth_from_dense(&depth)
        .unwrap();
    check(
        &mut core,
        Vector2::new(-100.0, -100.0),
        6,
        AddRefusal::Water,
    );
}

#[test]
fn vegetation_repaint_restores_generated_tree_and_prunes_tombstone() {
    let mut core = core();
    let before = scatter(&core, true);
    let p = first_candidate(&core, true);
    let pos = Vector2::new(p.x, p.z);
    assert_eq!(remove_at(&mut core, pos, 0.01, 0), 1);
    assert_eq!(core.vegetation_edits.len(), 1);
    // Painting the species that was cleared reproduces the identical plant, so the edit
    // collapses back to nothing rather than authoring a copy of what the generator already has.
    assert_eq!(
        paint_at(&mut core, pos, 0.01, i64::from(p.species), 0, usize::MAX),
        1
    );
    assert_eq!(core.vegetation_edits.len(), 0);
    assert_eq!(scatter(&core, true), before);
}

#[test]
fn vegetation_repaint_with_another_species_does_not_regrow_the_cleared_plant() {
    let mut core = core();
    let p = first_candidate(&core, true);
    let pos = Vector2::new(p.x, p.z);
    assert_eq!(remove_at(&mut core, pos, 0.01, 0), 1);
    // The canopy grid carries every painted species, so a rock brush over cleared forest
    // must leave a rock standing there and no tree at all.
    let painted = SPECIES_ROCK as u8;
    assert_ne!(p.species, painted);
    assert_eq!(
        paint_at(&mut core, pos, 0.01, i64::from(painted), 0, usize::MAX),
        1
    );
    let standing: Vec<_> = scatter(&core, true)
        .as_chunks::<6>()
        .0
        .iter()
        .filter(|r| r[0] == p.x + 255.0 && r[2] == p.z + 255.0)
        .map(|r| r[5] as u8)
        .collect();
    assert_eq!(standing, vec![painted]);
    // The brush is idempotent: a second pass must not stack a second rock on the same cell.
    assert_eq!(
        paint_at(&mut core, pos, 0.01, i64::from(painted), 0, usize::MAX),
        0
    );
}

#[test]
fn vegetation_authored_boundary_plant_belongs_to_exactly_one_patch_even_when_disabled() {
    let mut core = core();
    core.vegetation = VegetationGenerator::resolve(
        VegetationConfig {
            enabled: false,
            ..Default::default()
        },
        &core.config,
    );
    let left = Vector2::new(-124.25, -124.25);
    let right = Vector2::new(3.25, -124.25);
    assert!(add_at(&mut core, Vector2::new(3.25, -32.0), 2));
    let query = |origin| {
        scatter_layer(
            &core,
            origin,
            127.5,
            core.vegetation.canopy_cell_m,
            CANOPY_SALT,
            true,
        )
    };
    assert!(query(left).is_empty());
    let records = query(right);
    assert_eq!(records.len(), 6);
    assert_eq!(records[0], 3.25);
    // Preset 2 names the scattered juniper or sapling: the record carries that pin.
    assert_eq!(authored(&core).len(), 1);
    let plant = authored(&core)[0];
    assert!(plant.species == SPECIES_BUSH as u8 && [5, 6].contains(&plant.variant));
    assert_eq!(records[5], pack_species_variant(plant.species, plant.variant));
}

#[test]
fn vegetation_authored_plants_clear_under_a_surface_placed_later() {
    let mut core = core();
    // Generator off, so the patch payload is the two authored plants and nothing else. Water
    // stands in for a road deck, a building pad or a terraform: all four reach a plant through
    // the one placement_clear predicate, and only water can be authored without a road fixture.
    core.vegetation = VegetationGenerator::resolve(
        VegetationConfig {
            enabled: false,
            ..Default::default()
        },
        &core.config,
    );
    let drowned = Vector2::new(-100.0, 0.0);
    let dry = Vector2::new(100.0, 0.0);
    assert!(add_at(&mut core, drowned, 0));
    assert!(add_at(&mut core, dry, 1));
    let before = scatter(&core, true);
    assert_eq!(before.len(), 12);

    // Clamping at a position past the far edge reports the last grid cell, which is the row
    // stride the dense baseline buffer is written in.
    let (last_x, last_z) = core.watermap.world_to_grid_cell_clamped(1.0e6, 1.0e6);
    let (gx, gz) = core
        .watermap
        .world_to_grid_cell_clamped(drowned.x, drowned.y);
    let drained = core.watermap.clone_baseline_depth_dense();
    let mut flooded = drained.clone();
    // Wider than the 6 m canopy footprint the plant is tested over, and far short of the
    // second plant 200 m away.
    for z in gz.saturating_sub(2)..=(gz + 2).min(last_z) {
        for x in gx.saturating_sub(2)..=(gx + 2).min(last_x) {
            flooded[z * (last_x + 1) + x] = 1.0;
        }
    }
    core.watermap
        .replace_baseline_depth_from_dense(&flooded)
        .unwrap();

    // Only the submerged plant leaves the payload, and the delta still stores both cells.
    let after = scatter(&core, true);
    assert_eq!(after.len(), 6);
    assert_eq!(after[5], 1.0);
    assert_eq!(core.vegetation_edits.len(), 2);

    // Clearance is re-evaluated rather than destructive, so removing the surface restores the
    // plant bit for bit, which is already how a generated candidate behaves.
    core.watermap
        .replace_baseline_depth_from_dense(&drained)
        .unwrap();
    assert_eq!(scatter(&core, true), before);
}

#[test]
fn vegetation_clears_under_a_committed_field_and_returns_when_it_is_removed() {
    clears_under_a_work_area(
        |core, polygon| core.allocator.field_clearance_mut().set(0, polygon),
        |core| core.allocator.field_clearance_mut().clear(),
    );
}

// `ECON-51` round PT-4c: a mine's extraction area hides plants exactly as a farm's field.
#[test]
fn vegetation_clears_under_an_extraction_area_and_returns_when_it_is_removed() {
    clears_under_a_work_area(
        |core, polygon| core.allocator.extraction_clearance_mut().set(0, polygon),
        |core| core.allocator.extraction_clearance_mut().clear(),
    );
}

// Two authored plants, one inside the polygon `index` writes as a commit does, one outside;
// `clear` drops it.
fn clears_under_a_work_area(index: fn(&mut SimCore, &[Vector2]), clear: fn(&mut SimCore)) {
    let mut core = core();
    // Generator off, so the patch payload is exactly the two authored plants below.
    core.vegetation = VegetationGenerator::resolve(
        VegetationConfig {
            enabled: false,
            ..Default::default()
        },
        &core.config,
    );
    let ploughed = Vector2::new(-100.0, 0.0);
    let untouched = Vector2::new(100.0, 0.0);
    assert!(add_at(&mut core, ploughed, 0));
    assert!(add_at(&mut core, untouched, 1));
    let before = scatter(&core, true);
    assert_eq!(before.len(), 12);

    // The committed area, indexed the way agriculture and extraction index one on commit.
    index(
        &mut core,
        &[
            Vector2::new(-120.0, -20.0),
            Vector2::new(-80.0, -20.0),
            Vector2::new(-80.0, 20.0),
            Vector2::new(-120.0, 20.0),
        ],
    );
    let after = scatter(&core, true);
    assert_eq!(after.len(), 6);
    assert_eq!(after[5], 1.0);

    // The patch the area covers is restaled so the change reaches the renderer this session,
    // and a patch the area does not reach keeps its revision.
    let layout = PatchLayout::new(&core);
    let covered = layout.key(ploughed.x, ploughed.y);
    let remote = layout.key(layout.span * 2.0, layout.span * 2.0);
    let covered_before = core.vegetation_edits.patch_generation(covered);
    let remote_before = core.vegetation_edits.patch_generation(remote);
    core.invalidate_vegetation_over((Vector2::new(-120.0, -20.0), Vector2::new(-80.0, 20.0)));
    assert_eq!(
        core.vegetation_edits.patch_generation(covered),
        covered_before + 1
    );
    assert_eq!(
        core.vegetation_edits.patch_generation(remote),
        remote_before
    );

    // Clearance is re-evaluated rather than destructive, so removing the area restores the
    // plant bit for bit, exactly as removing a road deck or a building pad does.
    clear(&mut core);
    assert_eq!(scatter(&core, true), before);
}

#[test]
fn vegetation_patch_revisions_touch_only_changed_plants() {
    let mut core = core();
    let layout = PatchLayout::new(&core);
    // A render boundary: the 2,560 m world's 512 m patches meet at x = 256 m.
    let at = |x: f32, z: f32| Vector2::new(256.0 + x, z);
    let key = layout.key(at(1.0, 1.0).x, 1.0);
    let neighbor = layout.key(at(layout.span + 1.0, 1.0).x, 1.0);
    let terrain_generation = core.heightmap.source_generation();
    assert!(add_at(&mut core, at(1.0, 1.0), 0));
    assert_eq!(core.vegetation_edits.patch_generation(key), 1);
    assert_eq!(core.vegetation_edits.patch_generation(neighbor), 0);
    assert_eq!(remove_at(&mut core, at(1.0, 1.0), 0.01, 0), 1);
    assert_eq!(core.vegetation_edits.patch_generation(key), 2);
    assert_eq!(core.vegetation_edits.patch_generation(neighbor), 0);
    assert_eq!(core.heightmap.source_generation(), terrain_generation);
    // A disc straddling a render boundary touches both patches, not a third one.
    assert!(add_at(&mut core, at(-1.5, 1.0), 1));
    assert!(add_at(&mut core, at(1.0, 1.0), 0));
    let other = layout.key(at(-1.0, 1.0).x, 1.0);
    assert_eq!(remove_at(&mut core, at(0.0, 0.0), 2.0, 0), 2);
    assert_eq!(core.vegetation_edits.patch_generation(other), 2);
    assert_eq!(core.vegetation_edits.patch_generation(key), 4);
    assert_eq!(core.vegetation_edits.patch_generation(neighbor), 0);
}

#[test]
fn vegetation_invalid_inputs_store_nothing_and_empty_removal_is_sparse() {
    let mut core = core();
    for pos in [
        Vector2::splat(f32::INFINITY),
        Vector2::new(f32::NAN, 0.0),
        Vector2::new(1280.0, 0.0),
    ] {
        assert!(!add_at(&mut core, pos, 0));
    }
    // One below the preset table and one past its end, so neither names a preset.
    for option in [-1, brush::PRESETS.len() as i64] {
        assert!(!add_at(&mut core, Vector2::ZERO, option));
        assert_eq!(
            paint_at(&mut core, Vector2::ZERO, 8.0, option, 0, usize::MAX),
            0
        );
    }
    for radius in [-1.0, f32::NAN, f32::INFINITY, 1025.0] {
        assert_eq!(remove_at(&mut core, Vector2::ZERO, radius, 0), 0);
        assert_eq!(
            paint_at(&mut core, Vector2::ZERO, radius, 0, 0, usize::MAX),
            0
        );
    }
    let p = first_candidate(&core, false);
    assert_eq!(remove_at(&mut core, Vector2::new(p.x, p.z), 0.0, 0), 0);
    assert_eq!(core.vegetation_edits.len(), 0);
    let mut depth = core.watermap.clone_baseline_depth_dense();
    depth.fill(1.0);
    core.watermap
        .replace_baseline_depth_from_dense(&depth)
        .unwrap();
    assert!(!add_at(&mut core, Vector2::ZERO, 0));
    assert_eq!(
        paint_at(&mut core, Vector2::ZERO, 32.0, 0, 0, usize::MAX),
        0
    );
    assert_eq!(core.vegetation_edits.len(), 0);
}

#[test]
fn vegetation_save_round_trip_reproduces_scatter() {
    let mut core = core();
    // Full world setup belongs here because this test exercises the actual save bridge.
    core.create_blank_world_internal(2560.0, 2560.0, 8.0, 400.0)
        .unwrap();
    let p = first_candidate(&core, true);
    assert_eq!(remove_at(&mut core, Vector2::new(p.x, p.z), 0.01, 0), 1);
    assert!(add_at(&mut core, Vector2::new(3.25, -32.0), 3));
    assert!(paint_at(&mut core, Vector2::ZERO, 45.0, 1, 0, usize::MAX) > 0);
    assert!(paint_at(&mut core, Vector2::ZERO, 45.0, 2, 0, usize::MAX) > 0);
    let before = [scatter(&core, true), scatter(&core, false)];
    let path =
        std::env::temp_dir().join(format!("metrum-vegetation-{}.sqlite", std::process::id()));
    core.save_game_internal(path.to_str().unwrap(), None)
        .unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    let ordered_rows = |table: &str| {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT layer, cell_z, cell_x FROM {table} ORDER BY rowid"
            ))
            .unwrap();
        stmt.query_map([], |r| {
            Ok((
                r.get::<_, i32>(0)?,
                r.get::<_, i32>(1)?,
                r.get::<_, i32>(2)?,
            ))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
    };
    for table in ["vegetation_removals", "vegetation_additions"] {
        assert!(
            ordered_rows(table)
                .windows(2)
                .all(|pair| pair[0] <= pair[1])
        );
    }
    core.load_game_internal(path.to_str().unwrap()).unwrap();
    assert_eq!([scatter(&core, true), scatter(&core, false)], before);
    drop(conn);
    std::fs::remove_file(path).unwrap();
}

#[test]
#[ignore = "targeted Criterion vegetation locality benchmark"]
fn vegetation_edit_benchmark() {
    use criterion::Criterion;
    use std::hint::black_box;
    // A canopy patch is only ~1024 cells, so Rayon scheduling variance there is larger than any
    // per-cell effect worth measuring. The understory arm below carries ~50x the cells at the
    // same span, which is what actually resolves per-cell cost; both get a longer measurement.
    let mut criterion = Criterion::default()
        .sample_size(50)
        .warm_up_time(std::time::Duration::from_secs(2))
        .measurement_time(std::time::Duration::from_secs(6));
    let mut group = criterion.benchmark_group("VegetationEdits");
    for background in [0, 100_000] {
        let mut core = core();
        let mut edits = crate::simulation::vegetation::edits::VegetationEdits::default();
        edits.reserve(background, 0);
        for i in 0..background {
            edits.set_removed(
                VegetationCell {
                    layer: VegetationLayer::Canopy,
                    x: i as i32 + 1000,
                    z: 1000,
                },
                true,
            );
        }
        core.vegetation_edits = edits;
        prepare_sites(&mut core);
        group.bench_function(format!("scatter_{background}"), |b| {
            b.iter(|| black_box(scatter(black_box(&core), true)))
        });
        group.bench_function(format!("coverage_{background}"), |b| {
            b.iter(|| {
                black_box(land_cover::Coverage::build(
                    black_box(&core),
                    Vector2::splat(-255.0),
                    510.0,
                ))
            })
        });
        group.bench_function(format!("understory_{background}"), |b| {
            b.iter(|| black_box(scatter(black_box(&core), false)))
        });
        // Reset only the affected neighborhood outside each timing interval. Cloning the
        // background map here would evict its local buckets and measure setup cache churn.
        let center = Vector2::ZERO;
        remove_at(&mut core, center, 64.0, 0);
        let expected_added = paint_at(&mut core, center, 64.0, 0, 0, usize::MAX);
        group.bench_function(format!("paint_{background}"), |b| {
            b.iter_custom(|iterations| {
                let mut elapsed = std::time::Duration::ZERO;
                for _ in 0..iterations {
                    remove_at(&mut core, center, 64.0, 0);
                    let start = std::time::Instant::now();
                    let added = black_box(paint_at(&mut core, center, 64.0, 0, 0, usize::MAX));
                    elapsed += start.elapsed();
                    assert_eq!(added, expected_added);
                }
                elapsed
            })
        });
        // Matched control for the block index: one edit inside the measured rectangle puts the
        // per-cell store lookups back on, which is what an untouched patch now skips entirely.
        for layer in [VegetationLayer::Canopy, VegetationLayer::Understory] {
            core.vegetation_edits
                .set_removed(VegetationCell { layer, x: 0, z: 0 }, true);
        }
        group.bench_function(format!("scatter_edited_{background}"), |b| {
            b.iter(|| black_box(scatter(black_box(&core), true)))
        });
        group.bench_function(format!("understory_edited_{background}"), |b| {
            b.iter(|| black_box(scatter(black_box(&core), false)))
        });
        // Worst case for the authored clearance pass: a stroke covering the whole measured
        // patch, so every cell the generator rejected carries an authored plant that has to be
        // re-tested against the current surface on every fetch.
        let painted = paint_at(&mut core, center, 255.0, 0, 0, usize::MAX);
        assert!(
            painted > 100,
            "the painted arm must fill the measured patch"
        );
        group.bench_function(format!("scatter_painted_{background}"), |b| {
            b.iter(|| black_box(scatter(black_box(&core), true)))
        });
        group.bench_function(format!("coverage_painted_{background}"), |b| {
            b.iter(|| {
                black_box(land_cover::Coverage::build(
                    black_box(&core),
                    Vector2::splat(-255.0),
                    510.0,
                ))
            })
        });
    }
    group.finish();
}

#[test]
fn vegetation_footprint_rejects_water_built_surfaces_and_steep_ground() {
    assert!(clear_footprint(0.0, 0.0, 10.0, 6.0, 3.0, |_, _| Some(10.0)));
    assert!(!clear_footprint(0.0, 0.0, 10.0, 6.0, 3.0, |_, _| None));
    // Dry roots are insufficient if one shoreline/canopy sample is blocked.
    assert!(!clear_footprint(0.0, 0.0, 10.0, 6.0, 3.0, |x, z| {
        if x == 6.0 && z == 6.0 {
            None
        } else {
            Some(10.0)
        }
    }));
    assert!(!clear_footprint(0.0, 0.0, 10.0, 6.0, 3.0, |x, _| Some(
        10.0 + x
    )));
    assert!(!clear_footprint(0.0, 0.0, 10.0, 6.0, 3.0, |_, _| Some(
        f32::NAN
    )));
    // The understory radius accepts relief that would reject a canopy tree.
    assert!(clear_footprint(0.0, 0.0, 10.0, 2.5, 1.6, |x, _| Some(
        10.0 + x * 0.5
    )));
    assert!(!clear_footprint(0.0, 0.0, 10.0, 6.0, 3.0, |x, _| Some(
        10.0 + x * 0.6
    )));
}

#[test]
fn vegetation_candidates_are_stable_bounded_and_order_independent() {
    let cell = VegetationGenerator::default().canopy_cell_m;
    let expected: Vec<_> = (-100..100)
        .map(|x| candidate(x, -7, cell, CANOPY_SALT))
        .collect();
    let parallel: Vec<_> = (-100..100)
        .into_par_iter()
        .map(|x| candidate(x, -7, cell, CANOPY_SALT))
        .collect();
    assert_eq!(expected, parallel);
    for (x, c) in (-100..100).zip(expected) {
        assert!(c[0] >= x as f32 * cell && c[0] < (x + 1) as f32 * cell);
        assert!(c[1] >= -8.0 * cell && c[1] < -6.0 * cell);
        assert!((0.75..1.35).contains(&c[3]));
    }
}

#[test]
fn vegetation_understory_grid_is_denser_and_independent_of_the_canopy_grid() {
    let g = VegetationGenerator::default();
    let canopy = candidate(
        3,
        5,
        g.canopy_cell_m,
        layer_base(CANOPY_SALT, g.config.seed),
    );
    let understory = candidate(
        3,
        5,
        g.understory_cell_m,
        layer_base(UNDERSTORY_SALT, g.config.seed),
    );
    // A shared salt would place the understory at a scaled copy of the canopy offsets.
    assert!((canopy[0] / g.canopy_cell_m - understory[0] / g.understory_cell_m).abs() > 1e-4);
    assert!(understory[0] >= 3.0 * g.understory_cell_m);
    assert!(understory[0] < 4.0 * g.understory_cell_m);
}

#[test]
#[ignore = "matched release brush timing"]
fn vegetation_brush_benchmark() {
    use criterion::Criterion;
    let mut core = core();
    prepare_sites(&mut core);
    let mut criterion = Criterion::default()
        .sample_size(20)
        .warm_up_time(std::time::Duration::from_secs(1))
        .measurement_time(std::time::Duration::from_secs(3));
    remove_at(&mut core, Vector2::ZERO, 64.0, 0);
    let expected = paint_at(&mut core, Vector2::ZERO, 64.0, 0, 0, usize::MAX);
    eprintln!(
        "brush radius=64m plants={expected} workers={}",
        rayon::current_num_threads()
    );
    criterion.bench_function("VegetationBrush/paint_64m", |b| {
        b.iter_custom(|iterations| {
            let mut elapsed = std::time::Duration::ZERO;
            for _ in 0..iterations {
                remove_at(&mut core, Vector2::ZERO, 64.0, 0);
                let start = std::time::Instant::now();
                let added = paint_at(&mut core, Vector2::ZERO, 64.0, 0, 0, usize::MAX);
                elapsed += start.elapsed();
                assert_eq!(added, expected);
            }
            elapsed
        })
    });
    // A held stamp repeats about ten times a second. Its worst case is the largest tree disc
    // over a stand already at density: every proposal is ranked and checked, and none is added.
    remove_at(&mut core, Vector2::ZERO, 256.0, 0);
    let full = paint_at(&mut core, Vector2::ZERO, 256.0, 8, 0, usize::MAX);
    let limit = stamp_limit(8, 256.0);
    eprintln!("held radius=256m stand={full} limit={limit}");
    criterion.bench_function("VegetationBrush/held_full_256m", |b| {
        b.iter(|| assert_eq!(paint_at(&mut core, Vector2::ZERO, 256.0, 8, 0, limit), 0))
    });
    criterion.final_summary();
}

#[test]
#[ignore = "release class, overlap and dense-cell brush costs"]
fn vegetation_brush_class_benchmark() {
    use criterion::Criterion;
    let mut criterion = Criterion::default()
        .sample_size(20)
        .warm_up_time(std::time::Duration::from_secs(1))
        .measurement_time(std::time::Duration::from_secs(3));
    let mut group = criterion.benchmark_group("VegetationBrushClasses");
    for background in [0, 100_000] {
        for option in [4, 2, 3] {
            let mut core = core();
            core.vegetation.config.enabled = false;
            core.vegetation_edits.reserve(background, 0);
            for i in 0..background {
                core.vegetation_edits.set_removed(
                    VegetationCell {
                        layer: VegetationLayer::Canopy,
                        x: i as i32 + 1000,
                        z: 1000,
                    },
                    true,
                );
            }
            prepare_sites(&mut core);
            let expected = paint_at(&mut core, Vector2::ZERO, 64.0, option, 0, usize::MAX);
            assert!(core.undo_action_internal());
            eprintln!("class preset={option} background={background} plants={expected}");
            group.bench_function(format!("fresh_{option}_{background}"), |b| {
                b.iter_custom(|iterations| {
                    let mut elapsed = std::time::Duration::ZERO;
                    for _ in 0..iterations {
                        let start = std::time::Instant::now();
                        let count = paint_at(&mut core, Vector2::ZERO, 64.0, option, 0, usize::MAX);
                        elapsed += start.elapsed();
                        assert_eq!(count, expected);
                        assert!(core.undo_action_internal());
                    }
                    elapsed
                })
            });
            paint_at(&mut core, Vector2::ZERO, 64.0, option, 0, usize::MAX);
            paint_at(
                &mut core,
                Vector2::new(8.0, 0.0),
                64.0,
                option,
                0,
                usize::MAX,
            );
            group.bench_function(format!("overlap_repeat_{option}_{background}"), |b| {
                b.iter(|| {
                    assert_eq!(
                        paint_at(&mut core, Vector2::ZERO, 64.0, option, 0, usize::MAX),
                        0
                    )
                })
            });
        }
    }
    // Dense legacy vectors are permitted by old saves: report their local cost explicitly.
    let mut core = core();
    core.vegetation.config.enabled = false;
    prepare_sites(&mut core);
    let cell = cell_at(
        Vector2::ONE,
        VegetationLayer::Canopy,
        core.vegetation.canopy_cell_m,
    );
    for i in 0..4000 {
        core.vegetation_edits.add(
            cell,
            Plant {
                x: 1.0 + i as f32 * 0.0001,
                z: 1.0,
                yaw: 0.0,
                scale: 1.0,
                species: 0,
                variant: 0,
            },
        );
    }
    let expected = paint_at(&mut core, Vector2::ZERO, 64.0, 4, 0, usize::MAX);
    assert!(core.undo_action_internal());
    eprintln!("dense local legacy=4000 plants={expected}");
    group.bench_function("dense_local_4000", |b| {
        b.iter_custom(|iterations| {
            let mut elapsed = std::time::Duration::ZERO;
            for _ in 0..iterations {
                let start = std::time::Instant::now();
                let count = paint_at(&mut core, Vector2::ZERO, 64.0, 4, 0, usize::MAX);
                elapsed += start.elapsed();
                assert_eq!(count, expected);
                assert!(core.undo_action_internal());
            }
            elapsed
        })
    });
    group.finish();
}

fn authored(core: &SimCore) -> Vec<Plant> {
    core.vegetation_edits
        .sorted_cells()
        .into_iter()
        .flat_map(|cell| core.vegetation_edits.cell(cell).1.iter().copied())
        .collect()
}

fn assert_spacing(plants: &[Plant]) {
    for (i, a) in plants.iter().enumerate() {
        let class = brush::PlantClass::of(a.species, a.variant);
        for b in &plants[i + 1..] {
            if brush::PlantClass::of(b.species, b.variant) == class {
                assert!(
                    (a.x - b.x).powi(2) + (a.z - b.z).powi(2) >= class.spacing().powi(2),
                    "{a:?} conflicts with {b:?}"
                );
            }
        }
    }
}

#[test]
fn vegetation_brush_spacing_repeat_and_cross_class_coexistence() {
    for order in [[2, 4], [4, 2], [3, 4]] {
        let mut core = core();
        core.vegetation.config.enabled = false;
        for option in order {
            assert!(paint_at(&mut core, Vector2::ZERO, 32.0, option, 17, usize::MAX) > 0);
            assert_eq!(
                paint_at(&mut core, Vector2::ZERO, 32.0, option, 17, usize::MAX),
                0
            );
        }
        let plants = authored(&core);
        assert_spacing(&plants);
        assert!(plants.iter().any(|p| p.species < 2));
        assert!(plants.iter().any(|p| p.species >= 2));
        // Nearby cross-class pairs prove independent occupancy, beyond merely sharing a disc.
        assert!(plants.iter().any(|a| {
            a.species < 2
                && plants.iter().any(|b| {
                    b.species >= 2 && (a.x - b.x).powi(2) + (a.z - b.z).powi(2) < 0.8 * 0.8
                })
        }));
        assert!(core.undo_action_internal());
        assert!(authored(&core).is_empty());
    }
    for order in [[2, 4], [4, 2]] {
        let mut core = core();
        core.vegetation.config.enabled = false;
        for option in order {
            assert!(add_at(&mut core, Vector2::ZERO, option));
        }
        assert!(!add_at(&mut core, Vector2::new(0.1, 0.0), 2));
        assert!(!add_at(&mut core, Vector2::new(2.49, 0.0), 0));
        assert_eq!(remove_at(&mut core, Vector2::ZERO, 0.0, 0), 2);
    }
}

#[test]
fn vegetation_brush_spacing_is_independent_and_parallel_order_is_stable() {
    let mut reference = None;
    for workers in [1, 4] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .build()
            .unwrap();
        let mut core = core();
        pool.install(|| {
            paint_at(&mut core, Vector2::new(-20.0, 15.0), 64.0, 2, 0, usize::MAX);
            paint_at(&mut core, Vector2::new(-5.0, 15.0), 64.0, 4, 0, usize::MAX);
        });
        let records = authored(&core);
        if let Some(expected) = &reference {
            assert_eq!(&records, expected);
        }
        reference = Some(records);
    }
    let mut reference = None;
    for canopy_m in [8.0, 16.0, 32.0] {
        let mut core = core();
        core.vegetation.config.enabled = false;
        core.vegetation.canopy_cell_m = canopy_m;
        paint_at(&mut core, Vector2::ZERO, 32.0, 1, 0, usize::MAX);
        let mut records = authored(&core);
        records.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.z.total_cmp(&b.z)));
        if let Some(expected) = &reference {
            assert_eq!(&records, expected);
        }
        reference = Some(records);
    }
}

#[test]
fn vegetation_brush_bounds_and_full_cell_darts() {
    use brush::PlantClass;
    for (option, class) in [
        (4, PlantClass::Tree),
        (2, PlantClass::Ground),
        (3, PlantClass::Rock),
    ] {
        let mut core = core();
        assert_eq!(
            paint_at(
                &mut core,
                Vector2::ZERO,
                class.max_radius() + 0.01,
                option,
                0,
                usize::MAX,
            ),
            0
        );
        assert_eq!(core.vegetation_edits.len(), 0);
        let step = class.spacing() * std::f32::consts::FRAC_1_SQRT_2;
        let axis_bound = (2.0 * class.max_radius() / step).ceil() as usize + 1;
        assert!(2 * axis_bound * axis_bound <= 169_362);
    }
}

#[test]
fn vegetation_named_preset_density_on_clear_ground() {
    let mut valid = true;
    for (option, low, high) in [
        (4, 550.0, 700.0),
        (5, 550.0, 700.0),
        (6, 550.0, 700.0),
        (7, 550.0, 700.0),
        (8, 460.0, 600.0),
        (9, 50.0, 75.0),
        (10, 185.0, 255.0),
    ] {
        let mut total = 0;
        for seed in [0, 7, 99] {
            let mut core = core();
            core.vegetation.config.enabled = false;
            core.vegetation.config.seed = seed;
            total += paint_at(&mut core, Vector2::ZERO, 192.0, option, 0, usize::MAX);
        }
        let density = total as f32 / (3.0 * std::f32::consts::PI * 192.0 * 192.0 / 10_000.0);
        eprintln!("preset={option} density={density:.2} stems/ha band={low}..{high}");
        valid &= (low..=high).contains(&density);
    }
    assert!(valid, "preset density outside its documented band");
}

#[test]
fn vegetation_occupancy_queries_both_layers_across_owner_boundaries() {
    let mut core = core();
    core.vegetation.config.enabled = false;
    let pos = Vector2::new(-0.1, 0.0);
    let owner = cell_at(
        pos,
        VegetationLayer::Understory,
        core.vegetation.understory_cell_m,
    );
    core.vegetation_edits.add(
        owner,
        Plant {
            x: pos.x,
            z: pos.y,
            yaw: 0.0,
            scale: 1.0,
            species: 3,
            variant: 0,
        },
    );
    assert!(!add_at(&mut core, Vector2::new(0.1, 0.0), 3));
    assert!(add_at(&mut core, Vector2::new(0.1, 0.0), 4));
}

#[test]
fn vegetation_restore_cannot_violate_new_spacing() {
    let mut core = core();
    let plant = first_candidate(&core, true);
    let pos = Vector2::new(plant.x, plant.z);
    remove_at(&mut core, pos, 0.01, 0);
    assert!(add_at(&mut core, pos + Vector2::new(1.0, 0.0), 4));
    assert_eq!(
        paint_at(&mut core, pos, 0.01, plant.species as i64, 0, usize::MAX),
        0
    );
}

#[test]
fn undo_restores_the_scatter_a_brush_stroke_replaced() {
    let mut core = core();
    let before = [scatter(&core, true), scatter(&core, false)];
    let standing = first_candidate(&core, true);
    let center = Vector2::new(standing.x, standing.z);
    assert!(remove_at(&mut core, center, 48.0, 0) > 0);
    assert_ne!(
        scatter(&core, true),
        before[0],
        "the fixture must lose canopy for this to prove anything"
    );
    assert!(core.undo_action_internal());
    assert_eq!(
        [scatter(&core, true), scatter(&core, false)],
        before,
        "undoing a clear-cut must reproduce every generated plant bit"
    );

    // Painting over the cleared ground and undoing that must not resurrect the clear-cut:
    // each journal holds only the state its own stroke found.
    assert!(paint_at(&mut core, center, 48.0, 1, 0, usize::MAX) > 0);
    let painted = scatter(&core, true);
    assert!(add_at(&mut core, Vector2::new(-64.0, 64.0), 3));
    assert!(core.undo_action_internal());
    assert_eq!(scatter(&core, true), painted, "a point plant undoes alone");
    assert!(core.undo_action_internal());
    assert_eq!(scatter(&core, true), before[0], "the stroke undoes as one");
}

#[test]
fn a_dragged_stroke_costs_one_undo_entry() {
    let mut core = core();
    let before = [true, false].map(|canopy| scatter(&core, canopy));
    let depth = core.undo_stack.len();
    // Cover enough of the sparse middle layer for every stamp to remove plants.
    for offset in [-32.0, -16.0, 0.0, 16.0, 32.0] {
        assert!(remove_at(&mut core, Vector2::new(offset, 0.0), 48.0, 7) > 0);
    }
    assert_eq!(
        core.undo_stack.len(),
        depth + 1,
        "a held drag must not fill the history with its own stamps"
    );
    assert!(core.undo_action_internal());
    assert_eq!(
        [true, false].map(|canopy| scatter(&core, canopy)),
        before,
        "one undo must reverse the whole drag"
    );
}

#[test]
fn a_stroke_that_starts_over_nothing_does_not_merge_into_the_previous_action() {
    let mut core = core();
    let standing = first_candidate(&core, true);
    let center = Vector2::new(standing.x, standing.z);
    assert!(paint_at(&mut core, center, 48.0, 1, 0, usize::MAX) > 0);

    // One earlier action of its own, so there is a vegetation entry for a later stroke to
    // wrongly fold into.
    assert_eq!(remove_at(&mut core, center, 0.01, 11), 1);
    let before_clear = scatter(&core, true);

    // The press of the next stroke lands where that action already cleared the ground, so
    // the stamp changes nothing and journals nothing. The stamps after it still belong to
    // their own stroke and must not attach to the entry underneath.
    assert_eq!(
        remove_at(&mut core, center, 0.01, 12),
        0,
        "the opening stamp of this stroke must change nothing"
    );
    assert!(remove_at(&mut core, center, 48.0, 12) > 0);
    assert!(core.undo_action_internal());
    assert_eq!(
        scatter(&core, true),
        before_clear,
        "undoing a clear must not also undo the action beneath it"
    );
}

#[test]
fn lane_five_carries_a_pinned_variant_without_disturbing_the_species_under_it() {
    // The renderer reads this lane back as `packed & 3` and `packed >> 2`; see the constants
    // of the same name in vegetation.gd. An unpinned plant must still pack to a bare ordinal,
    // because that is what every save and every generated plant written so far contains.
    for species in 0..4u8 {
        assert_eq!(
            pack_species_variant(species, VARIANT_FROM_SEED),
            f32::from(species),
            "an unpinned plant must pack exactly as it did before pinning existed"
        );
        for variant in 0..=12u8 {
            let packed = pack_species_variant(species, variant) as u32;
            assert_eq!(packed & 3, u32::from(species));
            assert_eq!(packed >> 2, u32::from(variant));
        }
    }
}

// Preset ordinals under test, matching the table in brush.rs.
const CONIFER: i64 = 0;
const PINE: i64 = 4;
const SPRUCE: i64 = 5;
const MIXED_FOREST: i64 = 8;
const MEADOW: i64 = 9;
const NORTHERN_DWARF: i64 = 10;

// Every packed placement of the canopy layer as (species, biased variant, scale).
fn planted(core: &SimCore) -> Vec<(u8, u8, f32)> {
    scatter(core, true)
        .as_chunks::<6>()
        .0
        .iter()
        .map(|record| {
            let packed = record[5] as u32;
            ((packed & 3) as u8, (packed >> 2) as u8, record[4])
        })
        .collect()
}

#[test]
fn a_named_tree_plants_only_the_meshes_that_are_that_tree() {
    let mut spruce_core = core();
    let before = planted(&spruce_core).len();
    assert!(paint_at(&mut spruce_core, Vector2::ZERO, 64.0, SPRUCE, 0, usize::MAX) > 0);
    let pinned: Vec<_> = planted(&spruce_core)
        .into_iter()
        .filter(|p| p.1 != 0)
        .collect();
    assert!(
        pinned.len() > before / 4,
        "the stroke must actually pin most of what it planted"
    );
    for (species, variant, _) in &pinned {
        assert_eq!(*species, 0, "spruce is a conifer");
        // tree_species.gd reads the unbiased variant, where every third one is a spruce.
        assert_eq!(
            (variant - 1) % 3,
            2,
            "a spruce brush must never plant a pine mesh"
        );
    }

    let mut pine_core = core();
    assert!(paint_at(&mut pine_core, Vector2::ZERO, 64.0, PINE, 0, usize::MAX) > 0);
    let pines: Vec<_> = planted(&pine_core)
        .into_iter()
        .filter(|p| p.1 != 0)
        .collect();
    assert!(!pines.is_empty());
    for (species, variant, _) in &pines {
        assert_eq!(*species, 0);
        assert_ne!(
            (variant - 1) % 3,
            2,
            "a pine brush must never plant a spruce mesh"
        );
    }
    assert!(
        pines.iter().map(|p| p.1).collect::<HashSet<_>>().len() > 1,
        "one named tree still spans its own meshes, or a stand is a row of clones"
    );
}

#[test]
fn an_unpinned_preset_preserves_seeded_variants_and_scale_band() {
    let mut core = core();
    assert!(paint_at(&mut core, Vector2::ZERO, 64.0, CONIFER, 0, usize::MAX) > 0);
    for (_, variant, scale) in planted(&core) {
        assert_eq!(variant, 0, "conifer leaves the mesh to the appearance seed");
        assert!((0.75..=1.35).contains(&scale));
    }
}

#[test]
fn a_thinned_preset_plants_fewer_trees_and_thins_to_the_same_ones_every_time() {
    let mut dense = core();
    let mut sparse = core();
    let planted_dense = paint_at(&mut dense, Vector2::ZERO, 64.0, CONIFER, 0, usize::MAX);
    let planted_sparse = paint_at(&mut sparse, Vector2::ZERO, 64.0, MEADOW, 0, usize::MAX);
    assert!(planted_dense > 0 && planted_sparse > 0);
    assert!(
        (planted_sparse as f32) < planted_dense as f32 * 0.35,
        "the meadow preset must remain substantially sparser: {planted_sparse} of {planted_dense}"
    );

    // Thinning is a pure function of the cell, so a repeat finds every point already taken.
    assert_eq!(
        paint_at(&mut sparse, Vector2::ZERO, 64.0, MEADOW, 0, usize::MAX),
        0,
        "a repeated stroke must not thin to a different set and fill the gaps"
    );
    let mut repeat = core();
    assert_eq!(
        paint_at(&mut repeat, Vector2::ZERO, 64.0, MEADOW, 0, usize::MAX),
        planted_sparse
    );
    assert_eq!(planted(&repeat), planted(&sparse));
}

#[test]
fn held_stamps_thicken_a_stand_step_by_step_to_the_single_stamp_stand() {
    let mut full = core();
    let planted_full = paint_at(&mut full, Vector2::ZERO, 64.0, MIXED_FOREST, 0, usize::MAX);
    let limit = stamp_limit(MIXED_FOREST, 64.0);
    // 1.29 ha at 10 stems/ha per stamp.
    assert_eq!(limit, 13);
    let mut held = core();
    let mut total = 0;
    loop {
        let added = paint_at(&mut held, Vector2::ZERO, 64.0, MIXED_FOREST, 3, limit);
        assert!(added <= limit);
        total += added;
        if added < limit {
            break;
        }
    }
    assert!(total / limit > 20);
    assert_eq!(total, planted_full);
    assert_eq!(authored(&held), authored(&full));
    assert_eq!(
        paint_at(&mut held, Vector2::ZERO, 64.0, MIXED_FOREST, 3, limit),
        0
    );
    assert!(held.undo_action_internal());
    assert!(authored(&held).is_empty());
}

#[test]
fn a_dwarfing_preset_moves_every_plant_into_its_own_scale_band() {
    let mut core = core();
    let untouched: HashSet<_> = planted(&core)
        .into_iter()
        .map(|p| (p.0, p.1, p.2.to_bits()))
        .collect();
    assert!(
        paint_at(
            &mut core,
            Vector2::ZERO,
            64.0,
            NORTHERN_DWARF,
            0,
            usize::MAX
        ) > 0
    );
    let dwarfed: Vec<_> = planted(&core)
        .into_iter()
        .filter(|p| !untouched.contains(&(p.0, p.1, p.2.to_bits())))
        .collect();
    assert!(!dwarfed.is_empty(), "the stroke must add plants of its own");
    for (_, _, scale) in &dwarfed {
        assert!(
            (0.45..=0.75).contains(scale),
            "a dwarfed tree must not keep the generator's scale band: {scale}"
        );
    }
}

#[test]
fn a_mix_preset_plants_more_than_one_tree() {
    let mut core = core();
    assert!(paint_at(&mut core, Vector2::ZERO, 64.0, MIXED_FOREST, 0, usize::MAX) > 0);
    let kinds: HashSet<_> = planted(&core)
        .into_iter()
        .filter(|p| p.1 != 0)
        .map(|p| (p.0, (p.1 - 1) % 3 == 2))
        .collect();
    assert_eq!(
        kinds.len(),
        4,
        "a mixed forest must reach pine, spruce, birch and aspen: {kinds:?}"
    );
}

#[test]
fn painting_a_named_tree_over_a_cleared_one_authors_it_instead_of_regrowing_the_old_one() {
    let mut core = core();
    let standing = first_candidate(&core, true);
    let pos = Vector2::new(standing.x, standing.z);
    assert_eq!(remove_at(&mut core, pos, 0.01, 0), 1);
    // The generator chose this cell's species itself, so an unpinned brush of that same
    // species is the same edit and collapses back to no stored edit at all.
    assert_eq!(
        paint_at(
            &mut core,
            pos,
            0.01,
            i64::from(standing.species),
            0,
            usize::MAX
        ),
        1
    );
    assert_eq!(core.vegetation_edits.len(), 0);

    assert_eq!(remove_at(&mut core, pos, 0.01, 0), 1);
    let named = if standing.species == 0 { SPRUCE } else { PINE };
    assert_eq!(paint_at(&mut core, pos, 0.01, named, 0, usize::MAX), 1);
    assert_eq!(
        core.vegetation_edits.len(),
        1,
        "a player who named the tree must get that tree authored over the tombstone"
    );
}

#[test]
fn a_hedge_line_lays_facing_modules_once_and_only_along_a_line() {
    let mut core = core();
    core.vegetation.config.enabled = false;
    let (from, to) = (Vector2::new(-4.0, 3.0), Vector2::new(5.0, 3.0));
    // Nine metres close with nine modules, each facing along the row at full size.
    assert_eq!(line_at(&mut core, from, to, 17, 1), 9);
    let records = scatter(&core, true);
    let hedge: Vec<_> = records
        .as_chunks::<6>()
        .0
        .iter()
        .filter(|r| r[5] != 0.0)
        .collect();
    assert_eq!(hedge.len(), 9);
    for record in &hedge {
        // Level ground: no rise along the row.
        assert_eq!((record[3], record[4]), (0.0, 0.0));
        assert_eq!(record[5], f32::from((13_u8 << SPECIES_BITS) | 2));
    }
    // Redrawing the row stacks nothing, and neither a brush nor a tree preset lays a line.
    assert_eq!(line_at(&mut core, from, to, 17, 2), 0);
    assert_eq!(line_at(&mut core, from, to, 4, 3), 0);
    assert_eq!(
        paint_at(&mut core, Vector2::new(0.0, -20.0), 8.0, 17, 4, usize::MAX),
        0
    );
}

#[test]
fn a_hedge_row_ends_flush_and_joins_the_hedge_it_is_drawn_onto() {
    let mut core = core();
    core.vegetation.config.enabled = false;
    // World centres of every hedge module, so a row is what one stroke added to them.
    let centres = |core: &SimCore| -> Vec<(f32, f32)> {
        let records = scatter(core, true);
        let hedge = records.as_chunks::<6>().0.iter().filter(|r| r[5] != 0.0);
        hedge.map(|r| (r[0] - 255.0, r[2] - 255.0)).collect()
    };
    let mut before = Vec::new();
    let mut row = |core: &SimCore| -> Vec<(f32, f32)> {
        let after = centres(core);
        let added = after
            .iter()
            .filter(|p| !before.contains(*p))
            .copied()
            .collect();
        before = after;
        added
    };
    let lay = |core: &mut SimCore, from: (f32, f32), to: (f32, f32), stroke: i64| {
        line_at(
            core,
            Vector2::new(from.0, from.1),
            Vector2::new(to.0, to.1),
            17,
            stroke,
        )
    };
    // 9.5 m lays ten modules whose outer faces sit exactly on the drawn ends.
    assert_eq!(lay(&mut core, (0.0, 0.0), (9.5, 0.0), 1), 10);
    let a = row(&core);
    assert!(a.iter().any(|&(x, _)| (x - 0.5).abs() < 1e-4));
    assert!(a.iter().any(|&(x, _)| (x - 9.0).abs() < 1e-4));
    // A corner drawn 0.5 m off the row's end moves onto it and runs on by half the hedge's
    // 0.6 m width, so its first module's back face is flush with the first row's outer side.
    assert_eq!(
        hedge_end_at(&core, Vector2::new(9.8, 0.4)),
        Vector2::new(9.5, 0.0)
    );
    assert_eq!(lay(&mut core, (9.8, 0.4), (9.5, 6.0), 2), 7);
    let b = row(&core);
    assert!(b.iter().all(|&(x, _)| (x - 9.5).abs() < 1e-4), "{b:?}");
    let z_min = b.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
    assert!((z_min - (-0.3 + 0.5)).abs() < 1e-4, "{b:?}");
    // The buried corner is no longer an end: an end drawn beside the row's inner faces lands on
    // its side, not on the nearest face, and a T-junction runs on into the row it meets.
    assert_eq!(
        hedge_end_at(&core, Vector2::new(3.4, 0.5)),
        Vector2::new(3.4, 0.0)
    );
    assert_eq!(lay(&mut core, (3.4, 5.0), (3.4, 0.5), 3), 6);
    let c = row(&core);
    let z_min = c.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
    assert!((z_min - 0.2).abs() < 1e-4, "{c:?}");
    // Redrawing the first row snaps onto its own ends and stacks nothing.
    assert_eq!(lay(&mut core, (0.2, 0.3), (9.3, -0.2), 4), 0);
}

#[test]
fn hedge_rows_merge_into_runs_that_stop_at_their_ends_and_at_sixteen_metres() {
    let mut core = core();
    core.vegetation.config.enabled = false;
    // A 20 m row and a crossing 5 m row; the crossing row is its own run.
    assert_eq!(
        line_at(
            &mut core,
            Vector2::new(0.0, 0.0),
            Vector2::new(20.0, 0.0),
            17,
            1
        ),
        20
    );
    assert_eq!(
        line_at(
            &mut core,
            Vector2::new(30.0, 2.0),
            Vector2::new(30.0, 7.0),
            18,
            2
        ),
        5
    );
    let runs = hedge_runs::hedge_runs(&core, Vector2::new(-64.0, -64.0), 128.0);
    let mut runs: Vec<_> = runs.as_chunks::<6>().0.iter().map(|r| r.to_vec()).collect();
    runs.sort_by(|a, b| a[0].total_cmp(&b[0]));
    // The long row splits at 16 m and the two pieces cover exactly the drawn 20 m.
    assert_eq!(runs.len(), 3, "{runs:?}");
    assert!(
        (runs[0][4] - 16.0).abs() < 1e-4 && (runs[0][0] - 8.0).abs() < 1e-4,
        "{runs:?}"
    );
    assert!(
        (runs[1][4] - 4.0).abs() < 1e-4 && (runs[1][0] - 18.0).abs() < 1e-4,
        "{runs:?}"
    );
    assert!(
        (runs[2][4] - 5.0).abs() < 1e-4 && (runs[2][2] - 4.5).abs() < 1e-4,
        "{runs:?}"
    );
    // A patch only draws the modules whose centres it contains.
    let left = hedge_runs::hedge_runs(&core, Vector2::new(-64.0, -64.0), 74.0);
    assert_eq!(
        left.as_chunks::<6>().0.iter().map(|r| r[4]).sum::<f32>(),
        10.0
    );
}

// Hedge modules standing anywhere in the edit store.
fn hedge_modules(core: &SimCore) -> Vec<Plant> {
    core.vegetation_edits
        .sorted_cells()
        .into_iter()
        .flat_map(|cell| core.vegetation_edits.cell(cell).1.to_vec())
        .filter(|plant| brush::is_hedge(plant.species, plant.variant))
        .collect()
}

// A yard event lining the square lot from `min` to `max` on all four sides.
pub(super) fn square_yard(key: (u64, u32), min: Vector2, max: Vector2) -> YardEvent {
    use crate::simulation::buildings::allocator::yard::YardHedgeRowWorld;
    let corners = [
        min,
        Vector2::new(max.x, min.y),
        max,
        Vector2::new(min.x, max.y),
    ];
    YardEvent::Placed {
        key,
        hedge: Some(crate::assets::asset::YardHedgeKind::Clipped),
        rows: (0..4)
            .map(|i| YardHedgeRowWorld {
                from: corners[i],
                to: corners[(i + 1) % 4],
                join_from: true,
                join_to: true,
            })
            .collect(),
        planting: Vec::new(),
    }
}

#[test]
fn a_yard_hedge_shares_its_neighbours_line_and_leaves_with_its_building_unless_edited() {
    use crate::simulation::buildings::allocator::yard::YardEvent as Event;
    let mut core = core();
    core.vegetation.config.enabled = false;
    // Two 20 m yards one metre apart: the second shares the first's hedge on the line between.
    core.allocator.pending_yards.push(square_yard(
        (1, 0),
        Vector2::new(0.0, 0.0),
        Vector2::new(20.0, 20.0),
    ));
    core.allocator.pending_yards.push(square_yard(
        (2, 0),
        Vector2::new(21.0, 0.0),
        Vector2::new(41.0, 20.0),
    ));
    publish_yards(&mut core);
    let both = hedge_modules(&core);
    let first = core.vegetation_edits.take_yard_hedge((1, 0)).unwrap();
    let second = core.vegetation_edits.take_yard_hedge((2, 0)).unwrap();
    assert_eq!(both.len(), first.len() + second.len());
    // Its own side on that line was the first yard's hedge, so it laid none there; its front and
    // back rows ran on to the first yard's corners instead, joining the two yards' hedges.
    let on_shared_line = |plant: &Plant| plant.yaw.sin().abs() > 0.9 && plant.x < 21.6;
    assert!(
        !second.iter().any(|(_, plant)| on_shared_line(plant)),
        "{second:?}"
    );
    assert!(
        second
            .iter()
            .any(|(_, plant)| plant.yaw.sin().abs() < 0.1 && plant.x < 21.0)
    );
    assert!(
        second.len() < first.len() - 15,
        "{} {}",
        first.len(),
        second.len()
    );
    core.vegetation_edits
        .record_yard_hedge((1, 0), first.clone());
    core.vegetation_edits
        .record_yard_hedge((2, 0), second.clone());
    // The first yard goes whole; the second keeps every module it laid.
    core.allocator.pending_yards.push(Event::Removed((1, 0)));
    publish_yards(&mut core);
    assert_eq!(hedge_modules(&core).len(), second.len());
    // A yard whose hedge the player cut keeps the rest when its building goes, and forgets it.
    let (cell, cut) = second[3];
    core.vegetation_edits
        .remove_added(cell, |plant| (*plant == cut).then_some(0));
    core.allocator.pending_yards.push(Event::Removed((2, 0)));
    publish_yards(&mut core);
    assert_eq!(hedge_modules(&core).len(), second.len() - 1);
    assert!(core.vegetation_edits.take_yard_hedge((2, 0)).is_none());
}

#[test]
fn a_yard_row_stays_on_its_line_where_a_neighbours_corner_juts_past_it() {
    use crate::simulation::buildings::allocator::yard::YardHedgeRowWorld;
    let mut core = core();
    core.vegetation.config.enabled = false;
    // A neighbour's side hedge on the lot line x = 20 whose corner runs 0.4 m past the front
    // line z = 29.25, as one does after joining its own front row; here its tip is a free end.
    let (side_from, side_to) = (Vector2::new(20.0, 22.0), Vector2::new(20.0, 29.65));
    assert_eq!(line_at(&mut core, side_from, side_to, 18, 1), 8);
    let before = hedge_modules(&core).len();
    core.allocator.pending_yards.push(YardEvent::Placed {
        key: (2, 0),
        hedge: Some(crate::assets::asset::YardHedgeKind::Clipped),
        rows: vec![YardHedgeRowWorld {
            from: Vector2::new(20.0, 29.25),
            to: Vector2::new(30.0, 29.25),
            join_from: true,
            join_to: true,
        }],
        planting: Vec::new(),
    });
    publish_yards(&mut core);
    let all = hedge_modules(&core);
    let row: Vec<_> = all
        .iter()
        .filter(|plant| plant.yaw.sin().abs() < 0.5)
        .collect();
    assert_eq!(all.len() - before, row.len());
    // The row joins where its line crosses the side hedge, not at that hedge's tip off the line,
    // so it lies straight on its line and runs on across the side hedge to close the corner.
    let on_line = |plant: &&Plant| (plant.z - 29.25).abs() < 1e-4 && plant.yaw.sin() == 0.0;
    assert!(row.iter().all(on_line), "{row:?}");
    let first = row
        .iter()
        .map(|plant| plant.x)
        .fold(f32::INFINITY, f32::min);
    assert!((first - (20.0 - 0.3 + 0.5)).abs() < 1e-4, "{row:?}");
}

#[test]
fn an_authored_plant_takes_a_yards_lawn_but_not_its_walls_or_paving() {
    use crate::simulation::buildings::allocator::{
        BuildingSiteClient, SiteWalls, indexed_test_building,
    };
    use crate::simulation::zoning::ZoneType;
    let mut core = core();
    core.vegetation.config.enabled = false;
    let square = |a: f32, b: f32| {
        vec![
            Vector2::new(a, a),
            Vector2::new(a, b),
            Vector2::new(b, b),
            Vector2::new(b, a),
        ]
    };
    let house = square(2.0, 10.0);
    let lot = square(0.0, 20.0);
    // The site comes with its building, which the allocator's site index is built from: the
    // graded surface reads sites through that index (`TERRAIN-07-F`).
    let mut building = indexed_test_building(String::new(), ZoneType::None, 0);
    (building.center_x, building.center_y) = (10.0, 10.0);
    core.allocator.buildings.push(building);
    core.allocator.push_site_client(BuildingSiteClient {
        walls: Some(Box::new(SiteWalls::from_boxes([&house[..4]]))),
        front_dir: Default::default(),
        ramps: Default::default(),
        yard: Default::default(),
        outline: None,
        placed: false,
        planting_world: Vec::new(),
        footprint_world: lot.clone(),
        lot_footprint_world: [lot[0], lot[1], lot[2], lot[3]],
        support_height_m: 0.0,
        surfaces: vec![
            crate::simulation::buildings::allocator::BuildingSiteSurfaceClient {
                material: crate::assets::SiteSurfaceMaterial::Asphalt,
                setback: false,
                name: String::new(),
                vertices_world: square(12.0, 14.0),
            },
        ],
    });
    core.allocator.recompute_max_site_radius_m();
    let cell_m = core.config.zone_cell_m;
    core.allocator.prepare_building_site_query_index(cell_m);
    core.terrain_query_index
        .rebuild_all(&core.transit_network.roadbed, &core.allocator);
    let shrub = |x: f32, z: f32| Plant {
        x,
        z,
        yaw: 0.0,
        scale: 1.0,
        species: SPECIES_BUSH as u8,
        variant: brush::LANDSCAPE_FIRST_VARIANT + 1,
    };
    assert!(
        placement::authored_clear(&core, &shrub(15.0, 15.0)),
        "the lawn takes a shrub"
    );
    assert!(
        !placement::authored_clear(&core, &shrub(6.0, 6.0)),
        "the house does not"
    );
    assert!(
        !placement::authored_clear(&core, &shrub(13.0, 13.0)),
        "nor its paving"
    );
    // Wild vegetation still keeps off the whole flat support.
    assert!(!placement_clear(
        &core,
        15.0,
        15.0,
        VegetationLayer::Understory
    ));
}

#[test]
fn preset_samples_show_what_each_preset_plants() {
    let pine = preset(4).unwrap().sample();
    assert_eq!(pine.len(), 1);
    assert_eq!(pine[0].species, 0);
    assert!(brush_variant_is_pine(pine[0].variant));
    let hedge = preset(brush::HEDGE_PRESET).unwrap().sample();
    assert_eq!(hedge.len(), 4);
    assert!(
        hedge
            .iter()
            .all(|p| brush::is_hedge(p.species, p.variant) && p.z == 0.0)
    );
    let forest = preset(8).unwrap().sample();
    assert_eq!(forest.len(), 7);
    assert!(forest.iter().all(|p| p.species < 2));
    assert_eq!(forest, preset(8).unwrap().sample());
    assert!(preset(99).is_none());
}

// Pine is the conifer variants the brush's pine set pins, biased by one.
fn brush_variant_is_pine(variant: u8) -> bool {
    variant > 0 && [0, 1, 3, 4, 6, 7, 9, 10].contains(&(variant - 1))
}

// `VEG-03`: a named mix pins the tree it names, of the species it names; the generic mix pins
// nothing.
#[test]
fn canopy_mixes_pin_the_trees_they_name() {
    let named = |conifer, spruce, aspen, alder, rowan| CanopyMix::Named {
        conifer,
        spruce,
        aspen,
        alder,
        rowan,
    };
    let cases = [
        (named(1.0, 1.0, 0.0, 1.0, 1.0), CanopyKind::Spruce, 4),
        (named(1.0, 0.0, 0.0, 1.0, 1.0), CanopyKind::Pine, 8),
        (named(0.0, 0.0, 1.0, 0.0, 0.0), CanopyKind::Aspen, 4),
        (named(0.0, 0.0, 0.0, 0.0, 0.0), CanopyKind::Birch, 8),
        (named(0.0, 0.0, 1.0, 1.0, 1.0), CanopyKind::Alder, 3),
    ];
    for (mix, kind, models) in cases {
        let mut variants = HashSet::new();
        for cell in 0..400 {
            let (species, pin) = canopy_tree(mix, cell % 20, cell / 20, 77);
            assert!(pin != VARIANT_FROM_SEED, "{mix:?}");
            let (drawn, _) = canopy_model(species as usize, usize::from(pin) - 1).unwrap();
            assert_eq!(drawn, kind, "{mix:?} pin {pin}");
            variants.insert(pin);
        }
        // Every model of the kind is drawn, not one repeated tree.
        assert_eq!(variants.len(), models);
    }
    // The rowan gathers in groups: every model of it is drawn, between the birches and aspens.
    let mut rowans = HashSet::new();
    for cell in 0..400 {
        let (_, pin) = canopy_tree(named(0.0, 0.0, 1.0, 0.0, 1.0), cell % 20, cell / 20, 77);
        match canopy_model(1, usize::from(pin) - 1).unwrap().0 {
            CanopyKind::Rowan => drop(rowans.insert(pin)),
            kind => assert_eq!(kind, CanopyKind::Aspen),
        }
    }
    assert_eq!(rowans.len(), 3);
    for cell in 0..100 {
        let (species, pin) = canopy_tree(CanopyMix::Generic, cell, 3, 77);
        assert_eq!(pin, VARIANT_FROM_SEED);
        assert!(species == SPECIES_CONIFER || species == SPECIES_BROADLEAF);
    }
}

// The tree pick as it was before the grey alder and the rowan, kept here word for word.
fn canopy_tree_before_named(
    [conifer, spruce, aspen]: [f32; 3],
    cx: i32,
    cz: i32,
    salt: u32,
) -> (f32, u8) {
    let is_conifer = unit(cx, cz, salt.wrapping_add(5)) < conifer;
    let (species, second_share) = if is_conifer {
        (SPECIES_CONIFER, spruce)
    } else {
        (SPECIES_BROADLEAF, aspen)
    };
    let slot = if unit(cx, cz, salt.wrapping_add(11)) < second_share {
        2
    } else {
        hash(cx, cz, salt.wrapping_add(13)) % 2
    };
    let variant = (hash(cx, cz, salt.wrapping_add(12)) % 4) * 3 + slot;
    (species, variant as u8 + 1)
}

// The grey alder and the rowan change no other seeded tree (`VEG-59`, `VEG-60`): on every biome a
// candidate is the tree it was, or a broadleaf that turned alder or rowan at about its share; the
// rowan takes none of the alders.
#[test]
fn alder_and_rowan_leave_every_other_seeded_tree_as_it_was() {
    use crate::simulation::biome::{Biome, BiomeSample, LandCover};
    let generator = VegetationGenerator::default();
    let open = generator.stand_profile(Biome::Meadow, LandCover::Surveyed, false);
    let fringe = open.meadow_fringe(BiomeSample {
        primary: Biome::Meadow,
        secondary: Biome::MesicForest,
        blend: 0.4,
    });
    let forests = Biome::ALL.map(|b| generator.stand_profile(b, LandCover::Surveyed, true).mix);
    let (mut with_alder, mut with_rowan) = (0, 0);
    for mix in forests.into_iter().chain([fringe.mix]) {
        let CanopyMix::Named {
            conifer,
            spruce,
            aspen,
            alder,
            rowan,
        } = mix
        else {
            continue;
        };
        let alder_only = CanopyMix::Named {
            conifer,
            spruce,
            aspen,
            alder,
            rowan: 0.0,
        };
        let (mut alders, mut rowans, mut broadleaves) = (0, 0, 0);
        for cell in 0..40_000 {
            let (cx, cz) = (cell % 200 - 100, cell / 200 - 100);
            let before = canopy_tree_before_named([conifer, spruce, aspen], cx, cz, 0x51);
            let without = canopy_tree(alder_only, cx, cz, 0x51);
            let now = canopy_tree(mix, cx, cz, 0x51);
            broadleaves += u32::from(before.0 == SPECIES_BROADLEAF);
            if now.1 > ROWAN_FIRST_VARIANT {
                assert_eq!((before.0, now.0), (SPECIES_BROADLEAF, SPECIES_BROADLEAF));
                assert_eq!(without, before, "{mix:?} at {cx}, {cz}: a rowan for an alder");
                rowans += 1;
                continue;
            }
            assert_eq!(now, without, "{mix:?} at {cx}, {cz}");
            if now.1 > ALDER_FIRST_VARIANT {
                assert_eq!((before.0, now.0), (SPECIES_BROADLEAF, SPECIES_BROADLEAF));
                alders += 1;
            } else {
                assert_eq!(now, before, "{mix:?} at {cx}, {cz}");
            }
        }
        assert_eq!((alders == 0, rowans == 0), (alder == 0.0, rowan == 0.0), "{mix:?}");
        with_alder += u32::from(alders > 0);
        with_rowan += u32::from(rowans > 0);
        // Eskers and heaths grow no broadleaf at all.
        let share = alders as f32 / broadleaves.max(1) as f32;
        assert!((share - alder).abs() < 0.02, "{mix:?}: {share}");
        let share = rowans as f32 / (broadleaves - alders).max(1) as f32;
        assert!((share - rowan).abs() < 0.02, "{mix:?}: {share}");
    }
    assert_eq!(with_alder, 6, "five biomes and the meadow edge");
    assert_eq!(with_rowan, 5, "four dry biomes and the meadow edge");
}

// `VEG-03`: on a surveyed world the map decides forest and open land, whatever the stand field
// says; on a stand-field world the stand field does, and an all-mesic map grows what it grew
// before biomes.
#[test]
fn surveyed_land_cover_puts_forest_where_the_map_has_it() {
    use crate::simulation::biome::{Biome, BiomeMap, LandCover};
    let mut core = super::super::tests::vegetation_test_core(Default::default());
    // Canopy records of one 510 m patch away from the world edge, six floats each.
    let canopy = |core: &SimCore| {
        let cell_m = core.vegetation.canopy_cell_m;
        scatter_layer(core, Vector2::new(-255.0, -255.0), 510.0, cell_m, 0, true).len() / 6
    };
    let control = canopy(&core);
    let mut counts = Vec::new();
    for (biome, land_cover) in [
        (Biome::MesicForest, LandCover::StandField),
        (Biome::MesicForest, LandCover::Surveyed),
        (Biome::Meadow, LandCover::Surveyed),
        (Biome::OpenMire, LandCover::StandField),
    ] {
        let mut map = BiomeMap::from_world_config(&core.config).with_land_cover(land_cover);
        let (w, h) = map.grid_dimensions();
        map.replace_from_dense(&vec![biome as u8; w * h]).unwrap();
        core.biome_map = std::sync::Arc::new(map);
        counts.push(canopy(&core));
    }
    let cells = (510.0f32 / core.vegetation.canopy_cell_m).powi(2);
    let share = |count: usize| count as f32 / cells;
    assert_eq!(counts[0], control, "an all-mesic stand-field map grows the generic forest");
    assert!(share(counts[1]) > 0.7, "surveyed mesic is closed forest: {}", share(counts[1]));
    assert!(share(counts[2]) < 0.1, "a surveyed meadow is open: {}", share(counts[2]));
    assert!(share(counts[3]) < 0.05, "open mire is open in a stand: {}", share(counts[3]));
}

// `VEG-61`: beside a road most of the empty slots grow a tree of the forest's edge, broadleaves
// among them; inside, a mesic stand grows more young spruce than another forest.
#[test]
fn a_forest_closes_its_edge_toward_a_road() {
    use crate::simulation::biome::{Biome, LandCover};
    let generator = VegetationGenerator::default();
    let grown = |biome: Biome, edge: bool| {
        let mix = generator
            .stand_profile(biome, LandCover::Surveyed, true)
            .mix;
        (0..10_000)
            .filter_map(|c| undergrowth_tree(biome, mix, 0.5, || edge, c % 100, c / 100, 0x51))
            .collect::<Vec<_>>()
    };
    let inside = grown(Biome::MesicForest, false);
    let edge = grown(Biome::MesicForest, true);
    assert!((6_800..7_200).contains(&edge.len()), "{}", edge.len());
    assert!(inside.len() * 3 < edge.len(), "{}", inside.len());
    assert!(inside.len() > 2 * grown(Biome::HerbRichForest, false).len());
    let broadleaf = |trees: &[(u8, u8, f32)]| {
        let count = trees
            .iter()
            .filter(|t| f32::from(t.0) == SPECIES_BROADLEAF)
            .count();
        count as f32 / trees.len() as f32
    };
    assert!(broadleaf(&edge) > broadleaf(&inside) + 0.2);
    // Where pine leads, the edge keeps the mix of the undergrowth inside.
    assert!(broadleaf(&grown(Biome::Esker, true)) < 0.4);
}

// A surveyed forest has trees of every size: some canopy stems stand under the others, undergrowth
// trees fill the 2-8 m the canopy leaves empty, and a stand-field world keeps its one storey.
#[test]
fn surveyed_forest_grows_a_lower_storey_and_undergrowth() {
    use crate::simulation::biome::{Biome, BiomeMap, LandCover};
    let mut core = super::super::tests::vegetation_test_core(Default::default());
    // Unjittered model heights of every tree candidate, by layer.
    let trees = |core: &SimCore, layer: VegetationLayer| {
        let (cell_m, salt) = grid(core, layer);
        let reach = (400.0 / cell_m) as i32;
        let mut heights = Vec::new();
        for x in -reach..reach {
            for z in -reach..reach {
                let cell = VegetationCell { layer, x, z };
                if let Some(plant) = generated_candidate(core, cell, cell_m, salt)
                    && f32::from(plant.species) < SPECIES_BUSH
                {
                    let model = usize::from(plant.variant).checked_sub(1).and_then(|variant| {
                        canopy_model_height_m(usize::from(plant.species), variant)
                    });
                    heights.push(model.unwrap_or(20.0) * plant.scale);
                }
            }
        }
        heights
    };
    let paint = |core: &mut SimCore, land_cover| {
        let mut map = BiomeMap::from_world_config(&core.config).with_land_cover(land_cover);
        let (w, h) = map.grid_dimensions();
        map.replace_from_dense(&vec![Biome::MesicForest as u8; w * h]).unwrap();
        core.biome_map = std::sync::Arc::new(map);
    };
    paint(&mut core, LandCover::StandField);
    assert!(trees(&core, VegetationLayer::Understory).is_empty());

    paint(&mut core, LandCover::Surveyed);
    let canopy = trees(&core, VegetationLayer::Canopy);
    let low = canopy.iter().filter(|&&h| h < 11.0).count() as f32 / canopy.len() as f32;
    assert!((0.2..0.45).contains(&low), "share of the canopy under 11 m: {low}");
    let undergrowth = trees(&core, VegetationLayer::Understory);
    // The groves' slender stems stand over the undergrowth.
    assert!(undergrowth.iter().all(|h| (2.1..14.1).contains(h)));
    let slender = undergrowth.iter().filter(|&&h| h > 6.6).count() as f32;
    let share = slender / canopy.len() as f32;
    assert!((0.3..1.8).contains(&share), "slender stems a canopy stem: {share}");
    let share = undergrowth.len() as f32 / canopy.len() as f32;
    assert!((0.1..2.2).contains(&share), "undergrowth trees a canopy stem: {share}");
}

// `VEG-53`: a patch's biome texture lies on its land cover's texels, and each byte is the primary
// class `BiomeMap::sample_grid` gives at that texel's centre.
#[test]
fn a_patch_biome_texture_matches_sample_grid_on_the_land_cover_texels() {
    use crate::simulation::biome::{BIOME_COUNT, BiomeMap, BiomeSample, Biome};
    let mut core = super::super::tests::vegetation_test_core(Default::default());
    let mut map = BiomeMap::from_world_config(&core.config);
    let (w, h) = map.grid_dimensions();
    // Stripes of every class a few samples wide, so texels straddle class edges.
    let dense: Vec<u8> = (0..w * h)
        .map(|i| (((i % w) / 3 + (i / w) / 5) % BIOME_COUNT) as u8)
        .collect();
    map.replace_from_dense(&dense).unwrap();
    core.biome_map = std::sync::Arc::new(map);
    let key = Vector2i::new(2, 1);
    let layout = PatchLayout::new(&core);
    let world_size = Vector2::new(layout.half_w * 2.0, layout.half_h * 2.0);
    let (bounds, width, height) = patch_texel_grid(world_size, layout.span, key).unwrap();
    let (_, cover_width, cover_height, cover_bounds) =
        land_cover::Coverage::build(&core, layout.origin(key).unwrap(), layout.span)
            .stand_parts(STAND_RADIUS_TEXELS);
    assert_eq!((width, height), (cover_width, cover_height));
    assert_eq!([bounds.x, bounds.y, bounds.z, bounds.w], cover_bounds);
    let bytes = biome_texels(&core.biome_map, bounds, width, height);
    let texel = bounds.z / width as f32;
    let mut expected = vec![BiomeSample::pure(Biome::MesicForest); width * height];
    core.biome_map.sample_grid(
        bounds.x + 0.5 * texel,
        bounds.y + 0.5 * texel,
        texel,
        width,
        height,
        &mut expected,
    );
    assert_eq!(bytes.len(), width * height);
    for (i, (byte, sample)) in bytes.iter().zip(&expected).enumerate() {
        assert_eq!(*byte, sample.primary as u8, "texel {i}");
    }
    // The stripes reach the patch: more than one class.
    assert!(bytes.iter().any(|&b| b != bytes[0]));
}

// `VEG-58`: a painted beach takes the reeds and lilies off the water beside it and no others.
#[test]
fn a_beach_clears_the_water_plants_beside_it_only() {
    use crate::simulation::biome::{Biome, BiomeMap};
    let core = super::super::tests::vegetation_test_core(Default::default());
    let mut map = BiomeMap::from_world_config(&core.config);
    let bounds = Vector4::new(-64.0, -64.0, 128.0, 128.0);
    let full = || (vec![200u8; 256], vec![90u8; 256]);
    let (mut reed, mut lily) = full();
    let sand = beach_water(&map, bounds, 16, &mut reed, &mut lily);
    assert_eq!((reed, lily), full(), "no beach");
    assert_eq!(sand, [0; 256]);
    let (w, h) = map.grid_dimensions();
    // Water everywhere but a beach west of x = -48.
    let dense: Vec<u8> = (0..w * h)
        .map(|i| match map.sample_position(i % w, i / w).0 < -48.0 {
            true => Biome::Beach as u8,
            false => Biome::Water as u8,
        })
        .collect();
    map.replace_from_dense(&dense).unwrap();
    let (mut reed, mut lily) = full();
    let sand = beach_water(&map, bounds, 16, &mut reed, &mut lily);
    assert!(sand.chunks(16).all(|row| row[0] > 200 && row[8..] == [0; 8]));
    for row in reed.chunks(16).chain(lily.chunks(16)) {
        assert_eq!(row[..3], [0, 0, 0], "beside the beach");
        assert_eq!(row[8..], [row[15]; 8], "open water keeps its beds");
        assert!(row[15] > 0);
    }
}

// `VEG-53`: the CPU biome grid on a world without imported biomes gives the rules' classes (an
// independent `resolve_biome_map` with no authored layer), each byte `sample_grid`'s primary at
// its texel's centre; over a patch's texture it is that texture, texel for texel.
#[test]
fn the_cpu_biome_grid_gives_the_rules_classes_on_the_textures_texels() {
    use crate::simulation::biome::derive::resolve_biome_map;
    use crate::simulation::biome::{AuthoredBiomes, Biome, BiomeSample, LandCover};
    let mut core = super::super::tests::vegetation_test_core(Default::default());
    core.authored_biomes = AuthoredBiomes::from_world_config(&core.config);
    core.resolve_biome_map_internal();
    let rules = resolve_biome_map(
        &core.config,
        &core.heightmap,
        &core.watermap,
        &core.vegetation,
        &AuthoredBiomes::from_world_config(&core.config),
    );
    assert_eq!(core.biome_map.land_cover(), LandCover::StandField);

    // A rect off the lattice on every side.
    let rect = Rect2::new(Vector2::new(-301.5, -97.0), Vector2::new(610.0, 395.25));
    let (bounds, width, height) = rect_texel_grid(rect).unwrap();
    assert_eq!([bounds.x, bounds.y], [-304.0, -104.0]);
    assert_eq!((width, height), (77, 51));
    assert!(bounds.x + bounds.z >= rect.position.x + rect.size.x);
    assert!(bounds.y + bounds.w >= rect.position.y + rect.size.y);
    let bytes = biome_texels(&core.biome_map, bounds, width, height);
    let mut expected = vec![BiomeSample::pure(Biome::MesicForest); width * height];
    rules.sample_grid(bounds.x + 4.0, bounds.y + 4.0, 8.0, width, height, &mut expected);
    for (i, (byte, sample)) in bytes.iter().zip(&expected).enumerate() {
        assert_eq!(*byte, sample.primary as u8, "texel {i}");
    }
    // The stand field leaves meadow between the forest.
    assert!(bytes.contains(&(Biome::Meadow as u8)));
    assert!(bytes.contains(&(Biome::MesicForest as u8)));

    // A rect just inside a patch's texture takes exactly its texels.
    let layout = PatchLayout::new(&core);
    let world_size = Vector2::new(layout.half_w * 2.0, layout.half_h * 2.0);
    let key = Vector2i::new(2, 1);
    let (patch_bounds, patch_w, patch_h) = patch_texel_grid(world_size, layout.span, key).unwrap();
    let inside = Rect2::new(
        Vector2::new(patch_bounds.x + 0.5, patch_bounds.y + 0.5),
        Vector2::new(patch_bounds.z - 1.0, patch_bounds.w - 1.0),
    );
    assert_eq!(rect_texel_grid(inside), Some((patch_bounds, patch_w, patch_h)));
    // Nothing for an empty, inverted, unbounded or over-large rect.
    for bad in [
        Rect2::new(Vector2::ZERO, Vector2::ZERO),
        Rect2::new(Vector2::ZERO, Vector2::new(-8.0, 8.0)),
        Rect2::new(Vector2::ZERO, Vector2::new(f32::INFINITY, 8.0)),
        Rect2::new(Vector2::ZERO, Vector2::new(8.0 * 4097.0, 8.0)),
    ] {
        assert_eq!(rect_texel_grid(bad), None, "{bad:?}");
    }
}

// A floor chunk wholly past the map's far edge (a zoomed-out camera over a small map) asked for a
// start past the clamped end, and the sample count wrapped to a capacity overflow.
#[test]
fn the_floor_keeps_a_verge_off_roads() {
    // A 9-point lattice at 1 m widened by the widest verge's 6 points a side, a road with the
    // default 4 m verge along the widened lattice's third row, 4 m outside the square, and a
    // pond inside it.
    let (n, step) = (9, 1.0);
    let k = 6;
    let side = n + 2 * k;
    let mut verge = vec![0.0; side * side];
    verge[2 * side..3 * side].fill(super::FLOOR_VERGE_M);
    let mut blocked: Vec<bool> = verge.iter().map(|&v| v > 0.0).collect();
    blocked[(k + 6) * side + k + 6] = true;
    let (open, margin) = super::floor_open(&blocked, &verge, n, k, step);
    assert_eq!(margin[0], 0);
    assert!(margin[n] > 0 && margin[n] < margin[2 * n]);
    // The road lies 4 m off the square's first row: within the verge.
    assert!(open[..n].iter().all(|&o| o == 0));
    assert!(
        open[n..]
            .iter()
            .enumerate()
            .all(|(at, &o)| (o == 0) == (at + n == 6 * n + 6))
    );
    // Without the road only the pond is closed.
    blocked[2 * side..3 * side].fill(false);
    let (open, _) = super::floor_open(&blocked, &vec![0.0; side * side], n, k, step);
    assert_eq!(open.iter().filter(|&&o| o == 0).count(), 1);
}

// A wide road clears a wider verge than a street, and a footpath the narrowest (`VEG-66`).
#[test]
fn the_floor_verge_grows_with_the_road() {
    let (footpath, street, trunk) = (
        super::floor_verge_m(2.0),
        super::floor_verge_m(7.0),
        super::floor_verge_m(14.0),
    );
    assert!(
        footpath < street && street < trunk,
        "{footpath} {street} {trunk}"
    );
    assert!(
        (1.5..=2.0).contains(&footpath) && trunk <= 6.0,
        "{footpath} {trunk}"
    );
    // On the lattice: a road one row outside the square closes as many rows as its verge.
    let (n, step, k) = (9, 1.0, 6);
    let side = n + 2 * k;
    let closed_rows = |metres: f32| {
        let mut verge = vec![0.0; side * side];
        verge[(k - 1) * side..k * side].fill(metres);
        let (open, _) = super::floor_open(&vec![false; side * side], &verge, n, k, step);
        (0..n)
            .filter(|row| open[row * n..(row + 1) * n].iter().all(|&o| o == 0))
            .count()
    };
    assert_eq!(closed_rows(street), (street.floor() as usize));
    assert_eq!(closed_rows(trunk), (trunk.floor() as usize).min(n));
    assert!(closed_rows(street) < closed_rows(trunk));
}

// The floor lattice reads its points in blocks over the pool; each answers as a query of its own
// does, across the blocks' edges and a road's graded banks.
#[test]
fn the_floor_lattice_equals_single_point_queries() {
    let mut core = core();
    let y = core.heightmap.sample_height_world(0.0, 0.0);
    commit_vegetation_test_road(
        &mut core,
        [Vector3::new(-40.0, y, -31.0), Vector3::new(40.0, y, 23.0)],
    );
    core.prepare_site_queries();
    let origin = Vector2::splat(-48.0);
    let mut closed = 0;
    for (span, step) in [(96.0, 1.5), (24.0, 1.0)] {
        let lattice = super::floor_lattice(&core, origin, span, step);
        for at in 0..lattice.n * lattice.n {
            let p = origin + Vector2::new((at % lattice.n) as f32, (at / lattice.n) as f32) * step;
            let (x, z) = (f64::from(p.x), f64::from(p.y));
            let (height, class) = core.with_graded_surface(|surface, scratch| {
                (surface.ground_height_at(x, z, scratch) as f32, surface.mask_at(x, z, scratch))
            });
            assert_eq!(lattice.heights[at].to_bits(), height.to_bits(), "{p}");
            if matches!(class, GroundClass::Road) {
                closed += 1;
                assert_eq!(lattice.open[at], 0, "{p}");
            }
        }
    }
    assert!(closed > 0, "the road crosses the lattice");
}

// The floor lattice reports the visible water's depth and surface over a pond, for the shore's
// water plants, and leaves every land point's ground and open flag as it was.
#[test]
fn the_floor_lattice_reports_shallow_water_and_keeps_the_land() {
    let mut core = core();
    core.prepare_site_queries();
    let (origin, span, step) = (Vector2::new(-24.0, -24.0), 48.0, 1.0);
    let dry = super::floor_lattice(&core, origin, span, step);
    assert!(dry.water_depth.iter().chain(&dry.water_level).all(|&d| d == 0.0));

    let (last_x, last_z) = core.watermap.world_to_grid_cell_clamped(1.0e6, 1.0e6);
    let (gx, gz) = core.watermap.world_to_grid_cell_clamped(0.0, 0.0);
    let mut flooded = core.watermap.clone_baseline_depth_dense();
    for z in gz.saturating_sub(1)..=(gz + 1).min(last_z) {
        for x in gx.saturating_sub(1)..=(gx + 1).min(last_x) {
            flooded[z * (last_x + 1) + x] = 0.6;
        }
    }
    core.watermap
        .replace_baseline_depth_from_dense(&flooded)
        .unwrap();
    core.prepare_site_queries();
    let wet = super::floor_lattice(&core, origin, span, step);
    assert_eq!(wet.n, dry.n);
    let centre = (dry.n / 2) * dry.n + dry.n / 2;
    assert!(wet.water_depth[centre] > 0.5, "{}", wet.water_depth[centre]);
    let mut water = 0;
    for at in 0..wet.n * wet.n {
        let depth = wet.water_depth[at];
        assert_eq!(wet.heights[at].to_bits(), dry.heights[at].to_bits(), "point {at}");
        if depth > 0.0 {
            water += 1;
            assert_eq!(wet.open[at], 0, "water is closed to land plants at {at}");
            assert_eq!(wet.water_level[at], wet.heights[at] + depth);
        } else {
            assert_eq!(wet.open[at], dry.open[at], "land point {at}");
            assert_eq!(wet.water_level[at], 0.0);
        }
    }
    // The pond covers part of the square, not all of it.
    assert!(water > 0 && water < wet.n * wet.n, "{water}");
}

// A shore cell's bank: the bilinear depth stays positive across the cell to its dry corner, but
// the drawn water stands only where its wet sample's level is above the ground, so the bank above
// the waterline stays open to land plants (`VEG-47`).
#[test]
fn the_floor_lattice_opens_the_bank_above_the_drawn_waterline() {
    let mut core = core();
    // World (0, 0) is a sample of the 8 m grid; its neighbour at x = 8 becomes a 2 m bank.
    let (gx, gz) = core.watermap.world_to_grid_cell_clamped(0.0, 0.0);
    let ground = core.heightmap.get_height(gx, gz);
    for z in gz - 1..=gz + 1 {
        core.heightmap.set_height(gx + 1, z, ground + 2.0);
    }
    let (last_x, _) = core.watermap.world_to_grid_cell_clamped(1.0e6, 1.0e6);
    let mut depth = core.watermap.clone_baseline_depth_dense();
    depth[gz * (last_x + 1) + gx] = 0.6;
    core.watermap.replace_baseline_depth_from_dense(&depth).unwrap();
    core.prepare_site_queries();
    // A row of points along z = 0 from the wet sample to the bank's sample, 1 m apart.
    let lattice = super::floor_lattice(&core, Vector2::new(0.0, -4.0), 8.0, 1.0);
    let row = 4 * lattice.n;
    assert!(core.watermap.visible_depth_world(6.0, 0.0) > 0.1, "the bilinear depth reaches the bank");
    assert!(lattice.water_depth[row + 1] > 0.3, "{}", lattice.water_depth[row + 1]);
    assert_eq!(lattice.open[row + 1], 0, "the shallows stay closed");
    // At x = 6 the ground has risen 1.5 m, above the 0.6 m water level.
    assert_eq!(lattice.water_depth[row + 6], 0.0);
    assert_eq!(lattice.open[row + 6], 1, "the bank above the waterline is open");
}

#[test]
fn floor_ceiling_includes_an_interior_ridge_but_excludes_distant_peaks() {
    let mut terrain = crate::simulation::terrain::TerrainSystem::new(129, 129);
    terrain.set_height(72, 75, 35.0);
    terrain.set_height(110, 110, 99.0);
    assert_eq!(floor_ceiling(&terrain, Vector2::ZERO, 24.0), 35.0);
    assert_eq!(floor_ceiling(&terrain, Vector2::ZERO, 96.0), 99.0);
    terrain.set_height(72, 75, 1.0);
    assert_eq!(floor_ceiling(&terrain, Vector2::ZERO, 24.0), 1.0);
}

#[test]
fn floor_base_range_stays_on_the_map() {
    // 16 samples a tile, a 101-sample axis: inside, straddling the edge, wholly past it, before it.
    assert_eq!(super::floor_base_range(20.0, 40.0, 16, 101), (16, 48));
    assert_eq!(super::floor_base_range(90.0, 130.0, 16, 101), (80, 100));
    assert_eq!(super::floor_base_range(150.0, 190.0, 16, 101), (100, 100));
    assert_eq!(super::floor_base_range(-60.0, -20.0, 16, 101), (0, 16));
}

// Rocks are geology: their rate is per area, so a forest density dial that coarsens the
// understory grid four times in area keeps the rocks per hectare (it had cut them to a quarter).
#[test]
fn vegetation_rocks_per_area_do_not_follow_the_density_dial() {
    let rocks = |stems_per_ha: f32| {
        let core = super::super::tests::vegetation_test_core(VegetationConfig {
            canopy_stems_per_ha: stems_per_ha,
            ..VegetationConfig::default()
        });
        let (cell_m, _) = grid(&core, VegetationLayer::Understory);
        let count = scatter(&core, false)
            .as_chunks::<6>()
            .0
            .iter()
            .filter(|record| record[5] as u16 & ((1 << SPECIES_BITS) - 1) == SPECIES_ROCK as u16)
            .count();
        (cell_m, count as f32)
    };
    let (fine_cell, fine) = rocks(VegetationConfig::DEFAULT_CANOPY_STEMS_PER_HA);
    let (coarse_cell, coarse) = rocks(VegetationConfig::DEFAULT_CANOPY_STEMS_PER_HA / 4.0);
    assert!(
        (coarse_cell / fine_cell - 2.0).abs() < 0.01,
        "{fine_cell} {coarse_cell}"
    );
    assert!(fine >= 15.0, "enough rocks to compare: {fine}");
    let ratio = coarse / fine;
    assert!((0.6..1.6).contains(&ratio), "{coarse} rocks against {fine}");
}

// A rock on a slope beds on the downhill side of its footprint, wherever its yaw points.
#[test]
fn rock_seat_takes_the_lowest_ground_under_the_footprint() {
    let slope = |x: f32, z: f32| 0.3 * x + 0.1 * z;
    for yaw in [0.0, 0.7, 2.0] {
        let seat = super::rock_seat(&slope, 0.0, 0.0, yaw, 2.0);
        // On a plane the four points at radius r reach at least r * |gradient| / sqrt 2 below
        // the centre, and never further than the circle's lowest point, r * |gradient|.
        let drop = super::ROCK_SEAT_RADIUS_M * 2.0 * 0.3f32.hypot(0.1);
        assert!(
            seat <= -drop * std::f32::consts::FRAC_1_SQRT_2 + 1e-4,
            "{yaw} {seat}"
        );
        assert!(seat >= -drop - 1e-4, "{yaw} {seat}");
    }
    assert_eq!(super::rock_seat(&|_, _| 5.0, 1.0, 2.0, 0.3, 1.0), 5.0);
}

// The preview and the render product share one root height: a rock seats on its footprint's
// lowest ground, any other plant on its centre, both then sunk by their class.
#[test]
fn root_height_seats_rocks_on_the_footprint_and_plants_on_their_centre() {
    let slope = |x: f32, _z: f32| 0.4 * x;
    let plant = |species: f32| Plant {
        x: 0.0,
        z: 0.0,
        yaw: 0.0,
        scale: 1.0,
        species: species as u8,
        variant: 1,
    };
    let rock = plant(SPECIES_ROCK);
    let expected =
        super::rock_seat(&slope, 0.0, 0.0, 0.0, 1.0) - super::plant_sink(rock.species, 1);
    assert_eq!(super::root_height(&slope, &rock), expected);
    assert!(expected < -super::plant_sink(rock.species, 1));
    let bush = plant(SPECIES_BUSH);
    assert_eq!(
        super::root_height(&slope, &bush),
        -super::plant_sink(bush.species, 1)
    );
}

#[test]
fn wild_bush_candidates_only_pin_juniper_and_spruce() {
    let mut core = core();
    let mut specimen = None;
    let layer = VegetationLayer::Understory;
    let (size, salt) = grid(&core, layer);
    let mut pins = HashSet::new();
    for x in -64..64 {
        for z in -64..64 {
            let cell = VegetationCell { layer, x, z };
            if let Some(plant) = generated_candidate(&core, cell, size, salt)
                && plant.species == SPECIES_BUSH as u8
            {
                pins.insert(plant.variant);
                specimen = Some((cell, Vector2::new(plant.x, plant.z)));
            }
        }
    }
    assert_eq!(pins, HashSet::from([5, 6]));
    let (cell, pos) = specimen.unwrap();
    let lawn = crate::simulation::biome::Biome::Lawn;
    core.paint_biome_internal(pos, 16.0, lawn as u8, 0).unwrap();
    assert!(generated_candidate(&core, cell, size, salt).is_none());
    assert!(core.undo_action_internal());
    assert!(generated_candidate(&core, cell, size, salt).is_some());
}

#[test]
fn no_plant_in_a_roadside_ditch() {
    use crate::simulation::network::graph::{SidewalkSides, SidewalkWidths};
    use crate::simulation::network::types::TransitFlags;

    let mut core = core();
    vegetation_test_path(&mut core, Vector2::new(-60., 0.), Vector2::new(60., 0.), 1);
    let edge = core.region_graph.edge_mut(0);
    edge.allowed_types |= TransitFlags::CAR;
    edge.set_sidewalks(SidewalkSides::BOTH);
    edge.sidewalk_widths = SidewalkWidths::new(2., 2.).unwrap();
    edge.gravel = true;
    core.transit_network.roadbed.compile_dirty(&core.region_graph);
    core.terrain_query_index.rebuild_all(&core.transit_network.roadbed, &core.allocator);
    for side in [-1., 1.] {
        assert!(!clear_site(&core, 0., side * 7., 0.1, 3., false));
        assert!(clear_site(&core, 0., side * 10., 0.1, 3., false));
    }
}
