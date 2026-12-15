// SPDX-License-Identifier: GPL-3.0-or-later

//! Zoned yard coverage on sloping roads, using production placement and terrain compilation.

use super::*;
use crate::simulation::terrain::graded::{
    GradedSurface, GroundClass, QueryScratch, TerrainQueryIndex,
};
use godot::prelude::Vector2;
use crate::simulation::buildings::allocator::LandId;

mod followed_street_save;
mod hillside_kinds;
mod hillside_neighbours;
mod level_yards;
mod ramp_edits;
mod ramp_stills;
mod ramps;
mod setback_ramps;
mod walked_ways;
mod yard_walks;
mod street_follow;
mod yards;

fn register_yard(core: &mut SimCore) -> String {
    let mut manifest: AssetManifest = toml::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../benchmarks/fixtures/kuopio-terrain/building-site.toml"
    )))
    .unwrap();
    // Portable box geometry; production obtains these bounds from the model importer.
    manifest.mesh_parts[0].imported_bounds = Some([[-0.75, 0.0, -0.75], [0.75, 1.0, 0.75]]);
    let id = format!("test:{}", manifest.asset_id);
    core.allocator
        .registry
        .register("test", manifest, String::new());
    id
}

// `register_yard`'s copy made an explicit asset (`PARCEL-12` round EX): a building on a parcel
// takes a generated plot, so the tests whose subject is the authored asphalt yard place this
// copy through the explicit tool (`place_kind_at`'s explicit branch), which keeps it. An
// explicit building lays no authored hedge or planting (`queue_yard`: no land of its own).
fn register_explicit_yard(core: &mut SimCore) -> String {
    let id = register_yard(core);
    let mut manifest = core.allocator.registry.get(&id).unwrap().manifest.clone();
    make_explicit(&mut manifest);
    core.allocator.registry.register("test", manifest, String::new());
    id
}

// A test asset's manifest made an explicit service building: no zone type, no households, the
// `police` class, which the allocator gives no behaviour of its own (no utility profile, no
// parking lot rules) (`PARCEL-12` round EX).
fn make_explicit(manifest: &mut AssetManifest) {
    use crate::assets::asset::PlacementMode;
    let building = manifest.building.as_mut().unwrap();
    building.placement_mode = PlacementMode::Explicit;
    building.zone_type = None;
    building.household_capacity = None;
    building.service_class = Some("police".to_owned());
}

fn place_yard(core: &mut SimCore, edge: usize, side: f32, asset: &str) -> Result<usize, String> {
    place_yard_at(core, edge, side, 0.5, asset)
}

// `asset` at the station of side `side` of `edge` at parameter `t`, on parcels (`PARCEL-12`
// round p12-P1-1): the street scene's station (`place_kind_at`: a Street stroke of the asset's
// land use, then the asset built on the free parcel there, or on growth's joined plot), the
// station's point in plan as far from the edge's middle as the point at `t`. The building, or
// the refusal.
fn place_yard_at(
    core: &mut SimCore,
    edge: usize,
    side: f32,
    t: f32,
    asset: &str,
) -> Result<usize, String> {
    let at = |t| BuildingAllocator::sample_pos_on_edge(&core.region_graph, edge, t);
    // `street_scene::station`'s measure: in plan along the chord from the edge's middle
    let along_m = (at(t) - at(0.5)).dot((at(1.0) - at(0.0)).normalized());
    crate::nodes::sim::core::street_scene::place_kind_at(core, asset, edge, along_m, side, None)
}

// `place_yard_at`'s station with the building left a construction site, as growth leaves one
// between its placement and its completion (`PARCEL-12` round p12-P1-1b; the scene's station
// builds at once): the station's Street stroke (`zone_station`) where no free parcel holds the
// station's point yet, then growth's own execution on that parcel (`execute_parcel_spawn`), its
// site change published. The building, or the refusal.
fn place_yard_site_at(
    core: &mut SimCore,
    edge: usize,
    side: f32,
    t: f32,
    asset: &str,
) -> Result<usize, String> {
    use crate::nodes::sim::core::street_scene::{
        free_parcel_at, kind_land_use, kind_point, zone_station,
    };
    let at = |t| BuildingAllocator::sample_pos_on_edge(&core.region_graph, edge, t);
    let along_m = (at(t) - at(0.5)).dot((at(1.0) - at(0.0)).normalized());
    let point = kind_point(core, asset, edge, along_m, side, None);
    if free_parcel_at(core, point).is_none() {
        let land_use = kind_land_use(core, asset).expect("a zoned asset");
        zone_station(core, asset, land_use, edge, along_m, side)?;
    }
    let key = free_parcel_at(core, point).ok_or("no free parcel holds the station")?;
    let action = DemandSpawnAction {
        parcel_id: LandId::free(key),
        asset_id: asset.to_owned(),
    };
    let building = core
        .allocator
        .execute_parcel_spawn(
            &mut core.parcels,
            &action,
            Some(key),
            &core.zoning,
            &core.region_graph,
            &core.transit_network.roadbed,
            &core.heightmap,
            core.demand.runtime_catalog(),
            core.demand.runtime_tuning(),
        )
        .map_err(|e| format!("{e:?}"))?;
    assert!(
        !core.allocator.building_site_dirty_bounds.is_empty(),
        "zoned placement must publish its own site change, just like explicit placement"
    );
    core.publish_pending_building_site_changes();
    core.adopt_pending_cell_lots();
    Ok(building)
}

// The cell-lot body of `place_yard_at` before round p12-P1-1: the asset's own lot rectangle by
// the old parcel tool. Kept for the one test of class delete that calls it
// (`followed_street_save::side_by_side_lots_survive_a_save_after_their_street_followed_the_ground`)
// and the tests round p12-P1-1 left on the cell path: authored yard content a recipe's site
// lacks (`docs/parcels.md` 22, for round ZA) and the ports that stopped, each with its reason in
// the round's record. It goes in round Z1.
fn place_yard_on_cell_lot(
    core: &mut SimCore,
    edge: usize,
    side: f32,
    t: f32,
    asset: &str,
) -> Result<usize, crate::simulation::buildings::allocator::DemandSpawnPlacementRejection> {
    let building = core
        .allocator
        .registry
        .get(asset)
        .unwrap()
        .manifest
        .building
        .as_ref()
        .unwrap();
    let width = building.lot_width_cells as f32 * core.config.zone_cell_m;
    let depth = building.lot_depth_cells as f32 * core.config.zone_cell_m;
    let zone = crate::simulation::buildings::allocator::zone_class_to_zone_type(
        building.zone_type.unwrap(),
    );
    let midpoint = BuildingAllocator::sample_pos_on_edge(&core.region_graph, edge, t);
    let tangent = BuildingAllocator::sample_tangent_on_edge(&core.region_graph, edge, t);
    let point = midpoint + Vector2::new(tangent.y, -tangent.x) * side * (10.0 + depth * 0.5);
    let profile = core
        .zoning
        .profiles
        .default_runtime_id_for_zone_type(zone)
        .unwrap();
    let parcel = core
        .zoning
        .place_or_rezone_parcel_at(point.x, point.y, profile, width, depth, &core.region_graph)
        .unwrap();
    assert_eq!(
        core.zoning
            .parcel_by_raw_id(parcel.raw())
            .unwrap()
            .edge_idx(),
        edge
    );
    let catalog = load_runtime_economy_catalog().unwrap();
    let building = core.allocator.execute_demand_spawn_action(
        &DemandSpawnAction {
            parcel_id: LandId::from(parcel),
            asset_id: asset.to_owned(),
        },
        &mut core.zoning,
        &core.region_graph,
        &core.transit_network.roadbed,
        &core.heightmap,
        &catalog,
        core.demand.runtime_tuning(),
    )?;
    assert!(
        !core.allocator.building_site_dirty_bounds.is_empty(),
        "zoned placement must publish its own site change, just like explicit placement"
    );
    core.publish_pending_building_site_changes();
    Ok(building)
}

#[test]
fn gameplay_terrain_keeps_building_pad_height_when_free_ground_moves() {
    use crate::nodes::sim::editing::TerrainBrushMode;

    let (_, strokes, _) = road_reference_probe::reference_fixtures().swap_remove(0);
    let mut core = road_edit_order::committed(&strokes, &[0], true);
    let asset = register_yard(&mut core);
    let building = place_yard_at(&mut core, 0, 1.0, 0.5, &asset).expect("terrain protection fixture");
    core.prepare_site_queries();
    let site = &core.allocator.building_sites[building];
    let pad =
        site.footprint_world.iter().copied().sum::<Vector2>() / site.footprint_world.len() as f32;
    let original_pad = site.support_height_m.to_bits();
    let surface = core.get_world_surface_height_internal(pad).to_bits();
    let terrain = core.heightmap.clone_source_dense();
    assert_ne!(core.game_terrain_brush_status(pad, 100.0, false) & 2, 0);
    // A base sample the pad holds (`PARCEL-12` round p12-P1-1b): on a parcel the recipe's pad is
    // the house's own and does not hold the four 8 m samples round its centre, as the cell lot's
    // pad (the house and its asphalt yard) did; the source is read at a sample it holds.
    let mask = &core.terrain_brush_protection;
    let held = (0..mask.samples.len())
        .map(|k| {
            let x = (mask.origin[0] + (k % mask.side) as i32) as usize;
            let z = (mask.origin[1] + (k / mask.side) as i32) as usize;
            let (wx, wz) = core.heightmap.grid_to_world_coords(x, z);
            Vector2::new(wx, wz)
        })
        .find(|&p| core.allocator.building_sites[building].contains_point(p))
        .expect("a base sample in the pad");
    let source = core.get_height_at_internal(held).to_bits();
    core.begin_game_terrain_stroke(
        TerrainBrushMode::Raise,
        pad,
        100.0,
        1.0,
        Vector3::ZERO,
        Vector3::ZERO,
    );
    assert_eq!(core.game_terrain_stroke_step(pad, 0.5), 0);
    assert!(core.finish_game_terrain_stroke());
    assert_eq!(
        core.allocator.building_sites[building]
            .support_height_m
            .to_bits(),
        original_pad
    );
    assert_eq!(core.get_height_at_internal(held).to_bits(), source);
    assert_eq!(
        core.get_world_surface_height_internal(pad).to_bits(),
        surface
    );
    assert_ne!(core.heightmap.clone_source_dense(), terrain);
}

fn assert_query_index_fresh(core: &SimCore, stage: &str, strict_inputs: bool) {
    let mut fresh = TerrainQueryIndex::default();
    fresh.rebuild_all(&core.transit_network.roadbed, &core.allocator);
    if strict_inputs {
        assert!(
            core.terrain_query_index.same_inputs(&fresh),
            "{stage}: incremental inputs differ from rebuild: {}",
            core.terrain_query_index.difference(&fresh)
        );
    }
    let (tiles, bytes) = core.terrain_query_index.memory();
    assert!(tiles > 0 && bytes > 0, "a road or site fixture has indexed inputs");
    let indexed = core.graded_surface();
    let gathered = GradedSurface {
        terrain: &core.heightmap,
        roadbed: &core.transit_network.roadbed,
        sites: &core.allocator,
        query_index: None,
    };
    let (mut a_scratch, mut b_scratch) = (QueryScratch::default(), QueryScratch::default());
    let cached = indexed.ground_height_at(0.37, 0.19, &mut a_scratch);
    indexed.base_height_at(180.0, 180.0, &mut a_scratch);
    assert_eq!(
        indexed
            .ground_height_at(0.37, 0.19, &mut a_scratch)
            .to_bits(),
        cached.to_bits(),
        "an authored-base lookup must invalidate the prepared query's base window"
    );
    let (x, z) = (-65.690_895_080_566_4, 36.011_367_797_851_56);
    indexed.gather_near(x, z, 2.5, &mut a_scratch);
    assert_eq!(
        indexed.ground_height_near(x, z, &mut a_scratch).to_bits(),
        gathered.ground_height_at(x, z, &mut b_scratch).to_bits(),
        "a diagonal seam outside the cap must not disable a gathered tile's base shortcut"
    );
    for (dx, dz) in [(2.5, -2.5), (-2.4, 1.3), (0.7, 2.5)] {
        let (cx, cz) = (x + dx, z + dz);
        assert_eq!(
            indexed.surface_height_near(cx, cz, &mut a_scratch).to_bits(),
            gathered.surface_height_at(cx, cz, &mut b_scratch).to_bits(),
            "indexed gathered contact at ({cx}, {cz})"
        );
    }
    for z in (-220..=220).step_by(11) {
        for x in (-220..=220).step_by(13) {
            let (x, z) = (f64::from(x) + 0.37, f64::from(z) + 0.19);
            let a = indexed.surface_height_at(x, z, &mut a_scratch);
            let b = gathered.surface_height_at(x, z, &mut b_scratch);
            assert_eq!(a.to_bits(), b.to_bits(), "height at ({x}, {z})");
            let expected_height = a.to_bits();
            assert_eq!(indexed.mask_at(x, z, &mut a_scratch), gathered.mask_at(x, z, &mut b_scratch));
            let a = indexed.normal_at(x, z, &mut a_scratch);
            let b = gathered.normal_at(x, z, &mut b_scratch);
            assert_eq!(a.map(f64::to_bits), b.map(f64::to_bits), "normal at ({x}, {z})");
            let expected_normal = a.map(f64::to_bits);
            let a = indexed.surface_height_and_normal_at(x, z, &mut a_scratch);
            let b = gathered.surface_height_and_normal_at(x, z, &mut b_scratch);
            assert_eq!(
                (a.0.to_bits(), a.1.map(f64::to_bits)),
                (b.0.to_bits(), b.1.map(f64::to_bits)),
                "surface pose at ({x}, {z})"
            );
            assert_eq!(a.0.to_bits(), expected_height);
            if core.transit_network.roadbed.height_at(x as f32, z as f32).is_none() {
                assert_eq!(a.1.map(f64::to_bits), expected_normal);
            }
        }
    }
}

#[test]
fn terrain_query_index_stays_fresh_across_road_load_site_and_base_mutations() {
    let (_, strokes, _) = road_reference_probe::reference_fixtures().swap_remove(0);
    let mut core = road_edit_order::committed(&strokes, &[0], true);
    assert_query_index_fresh(&core, "initial road", true);
    core.benchmark_mode = false;
    graded_edits::commit_stroke(&mut core, strokes[1]);
    let commit_us = core.terrain_query_index_update_us;
    assert_query_index_fresh(&core, "road commit", true);
    assert!(core.undo_action_internal());
    let undo_us = core.terrain_query_index_update_us;
    assert_query_index_fresh(&core, "road undo", true);

    let path = temp_save_path("terrain_query_index_mutations");
    core.save_game_settled(path.to_str().unwrap(), None).unwrap();
    core.load_game_internal(path.to_str().unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    core.precompute_road_mesh_data();
    assert_query_index_fresh(&core, "load", true);

    let asset = register_yard(&mut core);
    let first = place_yard_at(&mut core, 0, 1.0, 0.25, &asset).expect("first site placement");
    place_yard_at(&mut core, 0, -1.0, 0.75, &asset).expect("second site placement");
    let site_us = core.terrain_query_index_update_us;
    assert_query_index_fresh(&core, "sites", true);
    assert!(core.bulldoze_building(first));
    assert_query_index_fresh(&core, "site swap-remove", true);

    core.slope_terrain_internal(
        Vector2::new(48.0, 48.0), 24.0, Vector2::new(24.0, 48.0), 1.0,
        Vector2::new(72.0, 48.0), 8.0, 20.0,
    );
    let base_us = core.terrain_query_index_update_us;
    assert_query_index_fresh(&core, "base", true);
    eprintln!(
        "TERRAIN_QUERY_INDEX_UPDATES commit_us={commit_us} undo_us={undo_us} site_us={site_us} base_us={base_us}"
    );
}

// The published per-frame values (`CODE-26`) after an edit equal the core's: the surface and
// terrain heights on a grid over roads, sites and graded ground, the land cover revisions of
// every patch, the coal pit revision and the growth summary. A refresh with nothing changed
// publishes nothing.
fn assert_frame_queries_current(core: &mut SimCore, stage: &str) {
    let before = core.frame_queries().sequence;
    assert!(core.refresh_frame_queries().is_some(), "{stage}: the edit republishes");
    assert!(core.frame_queries().sequence > before, "{stage}: sequence");
    assert!(core.refresh_frame_queries().is_none(), "{stage}: a second refresh publishes");
    let queries = core.frame_queries().clone();
    let surface = queries.surface.as_ref().expect("a publication has a surface");
    core.prepare_site_queries();
    for z in (-220..=220).step_by(11) {
        for x in (-220..=220).step_by(13) {
            let pos = Vector2::new(x as f32 + 0.37, z as f32 + 0.19);
            assert_eq!(
                surface.surface_height_at(pos).to_bits(),
                core.get_world_surface_height_internal(pos).to_bits(),
                "{stage}: surface at {pos:?}"
            );
            assert_eq!(
                surface.height_at(pos).to_bits(),
                core.get_height_at_internal(pos).to_bits(),
                "{stage}: terrain at {pos:?}"
            );
            // `get_camera_water_surface_at` as it read the core.
            let level = crate::nodes::sim::render::water_reflection::display_water_surface(
                &core.watermap,
                &core.heightmap,
                pos.x,
                pos.y,
            );
            let ground = core.with_graded_surface(|surface, scratch| {
                surface.ground_height_at(f64::from(pos.x), f64::from(pos.y), scratch) as f32
            });
            let water = if level > ground { level + 0.05 } else { f32::NAN };
            assert_eq!(
                surface.camera_water_surface_at(pos).to_bits(),
                water.to_bits(),
                "{stage}: camera water at {pos:?}"
            );
        }
    }
    let epoch = core
        .terrain_payload_generation_counter
        .wrapping_add(core.vegetation_edits.epoch());
    assert_eq!(queries.land_cover_epoch, epoch, "{stage}: land cover epoch");
    for pz in 0..core.heightmap.render_patch_rows() as i32 {
        for px in 0..core.heightmap.render_patch_cols() as i32 {
            let mut expected = [0i64; 18];
            for (i, pair) in expected.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let (x, z) = (px + i as i32 % 3 - 1, pz + i as i32 / 3 - 1);
                if x >= 0 && z >= 0 {
                    pair[0] = core.terrain_payload_generation_for_patch(x as usize, z as usize) as i64;
                    pair[1] = core.vegetation_edits.patch_generation(
                        crate::simulation::vegetation::edits::pack_patch_key(x, z),
                    ) as i64;
                }
            }
            let key = godot::prelude::Vector2i::new(px, pz);
            assert_eq!(queries.land_cover_generations(key), expected, "{stage}: patch {key:?}");
        }
    }
    assert_eq!(
        queries.coal_pit_overlay_revision,
        core.get_coal_pit_overlay_revision_internal(),
        "{stage}: coal pit revision"
    );
    assert_eq!(*queries.growth, core.demand.growth_display(), "{stage}: growth summary");
    crate::nodes::sim::render::building_sites::assert_site_rows_match_scans(core, stage);
}

#[test]
fn published_frame_queries_follow_every_kind_of_edit() {
    let (_, strokes, _) = road_reference_probe::reference_fixtures().swap_remove(0);
    let mut core = road_edit_order::committed(&strokes, &[0], true);
    assert_frame_queries_current(&mut core, "initial road");
    core.benchmark_mode = false;
    graded_edits::commit_stroke(&mut core, strokes[1]);
    assert_frame_queries_current(&mut core, "road commit");
    assert!(core.undo_action_internal());
    assert_frame_queries_current(&mut core, "road undo");

    let path = temp_save_path("frame_queries_mutations");
    core.save_game_settled(path.to_str().unwrap(), None).unwrap();
    core.load_game_internal(path.to_str().unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    core.precompute_road_mesh_data();
    assert_frame_queries_current(&mut core, "load");

    let asset = register_yard(&mut core);
    let rows = core.frame_queries().site_rows.clone();
    let first = place_yard_site_at(&mut core, 0, 1.0, 0.25, &asset).expect("first site placement");
    assert_frame_queries_current(&mut core, "site");
    // The residential site's three buffers take the new generation; the other six keep theirs.
    let placed = core.frame_queries().site_rows.clone();
    for (i, (before, after)) in rows.buffers.iter().zip(&placed.buffers).enumerate() {
        assert_eq!(after.generation != before.generation, i < 3, "site rows buffer {i}");
    }
    place_yard_site_at(&mut core, 0, -1.0, 0.75, &asset).expect("second site placement");
    // Another rebuild (the road tool's, a payload drain's) takes the noted patches first.
    core.refresh_road_terrain_inputs();
    assert_frame_queries_current(&mut core, "second site");
    assert!(core.bulldoze_building(first));
    assert_frame_queries_current(&mut core, "site swap-remove");
    // A site's removal undone: the site returns with a new handle through the pending list.
    let third = place_yard_site_at(&mut core, 0, 1.0, 0.25, &asset).expect("third site placement");
    assert_frame_queries_current(&mut core, "third site");
    assert!(core.bulldoze_building(third));
    assert_frame_queries_current(&mut core, "third site removal");
    assert!(core.undo_action_internal());
    assert_frame_queries_current(&mut core, "site removal undone");
    // A completion, then the clock set directly: the roster refills from one scan.
    let site = core
        .allocator
        .buildings
        .iter()
        .position(|b| b.is_under_construction())
        .expect("a site under construction");
    core.complete_construction_site(site);
    assert_frame_queries_current(&mut core, "site completion");
    assert!(
        core.allocator.buildings.iter().any(|b| b.is_under_construction()),
        "a site remains for the clock step"
    );
    let passes = core.site_rows.full_passes();
    core.time.minute_of_day += 90;
    core.align_events_to_clock();
    core.refresh_frame_queries();
    // The roster refills at the next moved building revision, here a placement.
    place_yard_site_at(&mut core, 0, -1.0, 0.25, &asset).expect("site after the clock step");
    assert_frame_queries_current(&mut core, "clock set directly");
    assert_eq!(core.site_rows.full_passes(), passes + 1, "the clock step refills the roster");

    core.slope_terrain_internal(
        Vector2::new(48.0, 48.0), 24.0, Vector2::new(24.0, 48.0), 1.0,
        Vector2::new(72.0, 48.0), 8.0, 20.0,
    );
    assert_frame_queries_current(&mut core, "slope");
    let centre = Vector2::new(-40.0, 30.0);
    let published = core.frame_queries().surface.clone().expect("published surface");
    core.sculpt_terrain_internal(centre, 18.0, 40.0);
    // The check is not vacuous: the publication before the sculpt no longer matches the core.
    assert_ne!(published.height_at(centre), core.get_height_at_internal(centre));
    assert_frame_queries_current(&mut core, "sculpt");
    let epoch = core.vegetation_edits.epoch();
    let removed = crate::nodes::simulation_node::vegetation_api::remove_at(
        &mut core,
        Vector2::new(100.0, -100.0),
        30.0,
        0,
    );
    assert!(removed > 0 && core.vegetation_edits.epoch() != epoch, "the edit removed plants");
    assert_frame_queries_current(&mut core, "vegetation");
    core.apply_money_and_max_demand_cheat(1.0);
    assert_frame_queries_current(&mut core, "growth cheat");
    // A pond: the camera's water level follows a water edit.
    let pond = Vector2::new(150.0, 150.0);
    core.level_terrain_internal(pond, 30.0, -3.0, 20.0);
    core.begin_world_lake_fill_preview_internal(pond, -1.0)
        .expect("lake fill preview");
    core.commit_world_lake_fill_preview_internal()
        .expect("lake fill commit");
    assert_frame_queries_current(&mut core, "pond");
    let surface = core.frame_queries().surface.clone().expect("published surface");
    assert!(!surface.camera_water_surface_at(pond).is_nan(), "the pond is wet");
}

#[test]
#[ignore = "manual release query-index Kuopio memory and rebuild benchmark"]
fn benchmark_kuopio_terrain_query_index() {
    let mut core = test_core();
    core.load_game_internal(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../benchmarks/fixtures/kuopio-terrain/kuopio-terrain-map.sqlite"
    ))
    .unwrap();
    let started = std::time::Instant::now();
    let mut rebuilt = TerrainQueryIndex::default();
    rebuilt.rebuild_all(&core.transit_network.roadbed, &core.allocator);
    let rebuild_ms = started.elapsed().as_secs_f64() * 1000.0;
    assert!(core.terrain_query_index.same_inputs(&rebuilt));
    let (tiles, bytes) = core.terrain_query_index.memory();
    eprintln!("TERRAIN_QUERY_INDEX fixture=kuopio tiles={tiles} bytes={bytes} rebuild_ms={rebuild_ms:.3}");
}

// The roads the Kuopio yard tests build on, by place rather than edge id, so a re-recorded or
// replaced reference save keeps them (`ROAD-68` open question 38): each road's midpoint and
// direction on the network recorded 2026-09-08, whose edges 3, 9, 15 and 18 they were.
const KUOPIO_YARD_ROADS: [([f32; 2], [f32; 2]); 4] = [
    ([68.694, -106.08], [-0.8815, 0.4722]),
    ([558.77, 196.18], [-0.4818, 0.8763]),
    ([390.827, -398.329], [-0.042, -0.9991]),
    ([67.467, -979.44], [0.0579, -0.9983]),
];

// The live road whose midpoint lies nearest yard road `road`, and the side of it that `side` of
// the recorded road is: flipped where the edge runs the other way. Test-only linear scan.
fn kuopio_yard_edge(core: &SimCore, road: usize, side: f32) -> (usize, f32) {
    let ([x, z], [dx, dz]) = KUOPIO_YARD_ROADS[road];
    let graph = &core.region_graph;
    let midpoint = |id: usize| BuildingAllocator::sample_pos_on_edge(graph, id, 0.5);
    let edge = (0..graph.edge_count())
        .filter(|&id| {
            let edge = graph.edge(id);
            !edge.deleted && edge.primary_type == TransitType::Road
        })
        .min_by(|&a, &b| {
            let target = Vector2::new(x, z);
            midpoint(a)
                .distance_to(target)
                .total_cmp(&midpoint(b).distance_to(target))
        })
        .unwrap();
    let tangent = BuildingAllocator::sample_tangent_on_edge(graph, edge, 0.5);
    let along = tangent.dot(Vector2::new(dx, dz));
    (edge, if along < 0.0 { -side } else { side })
}

// Places a yard beside yard road `road` (`KUOPIO_YARD_ROADS`), on its recorded `side`.
fn place_kuopio_yard(
    core: &mut SimCore,
    road: usize,
    side: f32,
    asset: &str,
) -> Result<usize, String> {
    let (edge, side) = kuopio_yard_edge(core, road, side);
    place_yard(core, edge, side, asset)
}

// `place_kuopio_yard` on the asset's cell lot (`place_yard_on_cell_lot`): the tests left on the
// cell path in round p12-P1-1, until round Z1.
fn place_kuopio_yard_on_cell_lot(
    core: &mut SimCore,
    road: usize,
    side: f32,
    asset: &str,
) -> Result<usize, crate::simulation::buildings::allocator::DemandSpawnPlacementRejection> {
    let (edge, side) = kuopio_yard_edge(core, road, side);
    place_yard_on_cell_lot(core, edge, side, 0.5, asset)
}

fn kuopio_yard_fixture(explicit: bool) -> SimCore {
    let mut core = kuopio_yard_core(explicit);
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    core
}

fn graded_surface_pose(core: &SimCore, point: Vector2) -> (f32, Vector3) {
    core.with_graded_surface(|surface, scratch| {
        let (height, normal) = surface.surface_height_and_normal_at(
            f64::from(point.x),
            f64::from(point.y),
            scratch,
        );
        (
            height as f32,
            Vector3::from_array(normal.map(|value| value as f32)),
        )
    })
}

// The Kuopio yards placed on the reference save, before any terrain is built: at their stations
// on parcels, or with `explicit` the explicit copy (`register_explicit_yard`) through its tool,
// which keeps the authored asphalt yard (`PARCEL-12` round EX).
fn kuopio_yard_core(explicit: bool) -> SimCore {
    let mut core = test_core();
    core.load_game_internal(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../benchmarks/fixtures/kuopio-terrain/kuopio-terrain-map.sqlite"
    ))
    .unwrap();
    core.precompute_road_mesh_data();
    let asset = if explicit {
        register_explicit_yard(&mut core)
    } else {
        register_yard(&mut core)
    };
    let mut rejected = Vec::new();
    for road in 0..KUOPIO_YARD_ROADS.len() {
        for side in [-1.0, 1.0] {
            let placed = place_kuopio_yard(&mut core, road, side, &asset);
            if let Err(reason) = placed {
                rejected.push((road, side, reason));
            }
        }
    }
    // The first and fourth roads' yards on their +1 sides, refused while the tie-in rays reached
    // the exact cut's 20 m margin, grade into the hillside within the graded terrain's 64 m cap
    // (`docs/terrain.md` T12 (a), `TERRAIN-07-F`). The third road climbs 33 % past its yards,
    // whose pads meet the front strip 16 m wide: no level pad meets its edge within 1:2 along
    // that front (`TERRAIN-82`), so both are refused.
    use crate::simulation::buildings::allocator::DemandSpawnPlacementRejection as Rejection;
    use crate::simulation::buildings::allocator::{
        ExplicitServicePlacementRejection, ParcelSlotRejection,
    };
    // on parcels the station's refusal is the slot's, which carries the site solve's; the
    // explicit tool's is its own of the same reason
    let steep = if explicit {
        format!("{:?}", ExplicitServicePlacementRejection::SiteSupportTieInInvalid)
    } else {
        format!("{:?}", ParcelSlotRejection::Site(Rejection::SiteSupportTieInInvalid))
    };
    assert_eq!(rejected, [(2, -1.0, steep.clone()), (2, 1.0, steep)]);
    assert_eq!(core.allocator.buildings.len(), 6);
    core
}

// A `GL0` lattice cell's diagonal: the graded surface's triangle under a point lies within it.
const GL0_DIAGONAL_M: f32 = 0.5 * std::f32::consts::SQRT_2 + 0.01;

// Distance from `point` to the footprint polygon's sides.
fn pad_depth(footprint: &[Vector2], point: Vector2) -> f32 {
    (0..footprint.len())
        .map(|i| {
            let (a, b) = (footprint[i], footprint[(i + 1) % footprint.len()]);
            let t = ((point - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
            point.distance_to(a + (b - a) * t)
        })
        .fold(f32::INFINITY, f32::min)
}

// The graded checks of the yard tests `TERRAIN-07-G` round 1 deleted with their exact-cut paving
// (`settle_and_check_yards`), against the graded surface: a large yard's surface query is its
// pad's support height wherever the `GL0` triangle under the point lies inside the footprint,
// picking from above meets the surface query, and a relief the pad cannot tie into within the
// tie-in reach (the graded terrain's 64 m cap at 1:2, `docs/terrain.md` T12 (a)) refuses it.
#[test]
fn large_paved_yards_remain_flat_over_hills_and_depressions() {
    for (grade, max_relief, accepted) in [
        (-0.35_f32, 3.0, true),
        (0.35, 3.0, true),
        (-0.35, 40.0, false),
        (0.35, 40.0, false),
    ] {
        let mut core = test_core();
        core.heightmap = TerrainSystem::with_chunking(257, 257, 1.0, 64, 0.0);
        core.transit_network = TransitNetwork::new_with_surface_chunk_span(64.0);
        for z in 0..257 {
            for x in 0..257 {
                let hill = (((z as f32 - 128.0).abs() - 10.0).max(0.0) * grade.abs())
                    .min(max_relief)
                    * grade.signum();
                core.heightmap
                    .set_height(x, z, 20.0 + hill);
            }
        }
        road_terrain_plan::commit_ready(
            &mut core,
            vec![
                Vector3::new(-96.0, 20.0, 0.0),
                Vector3::new(96.0, 20.0, 0.0),
            ],
        );
        let asset = register_explicit_yard(&mut core);
        let mut manifest = core
            .allocator
            .registry
            .get(&asset)
            .unwrap()
            .manifest
            .clone();
        let building = manifest.building.as_mut().unwrap();
        building.lot_width_cells = 4;
        building.lot_depth_cells = 4;
        manifest.mesh_parts[0].position = [-10.0, 0.0, -10.0];
        manifest.anchors[0].position = [-10.0, 0.0, -15.0];
        manifest.anchors[1].position[2] = -20.0;
        manifest.site_surfaces[0].vertices =
            vec![[-20.0, -20.0], [20.0, -20.0], [20.0, 20.0], [-20.0, 20.0]];
        core.allocator
            .registry
            .register("test", manifest, String::new());
        for side in [-1.0, 1.0] {
            let result = place_yard(&mut core, 0, side, &asset);
            if accepted {
                result.unwrap();
            } else {
                // the explicit tool's refusal of the site solve's reason
                let steep = crate::simulation::buildings::allocator::ExplicitServicePlacementRejection::SiteSupportTieInInvalid;
                assert_eq!(result, Err(format!("{steep:?}")));
            }
        }
        if !accepted {
            assert!(core.allocator.buildings.is_empty());
            continue;
        }
        core.allocator
            .prepare_building_site_query_index(core.config.zone_cell_m);
        let mut checked = 0;
        for site in &core.allocator.building_sites {
            let [a, b, c, d] =
                <[Vector2; 4]>::try_from(site.surfaces[0].vertices_world.as_slice()).unwrap();
            for x in 0..11 {
                for z in 0..11 {
                    let u = (3.0 + x as f32 * 3.4) / 40.0;
                    let v = (3.0 + z as f32 * 3.4) / 40.0;
                    let p = a.lerp(b, u).lerp(d.lerp(c, u), v);
                    if !site.contains_point(p)
                        || pad_depth(&site.footprint_world, p) <= GL0_DIAGONAL_M
                    {
                        continue;
                    }
                    let queried = core.get_world_surface_height_internal(p);
                    assert!(
                        (queried - site.support_height_m).abs() < 1e-5,
                        "yard query {queried} != pad {} at {p:?}",
                        site.support_height_m
                    );
                    let hit = core
                        .intersect_world_surface_internal(
                            Vector3::new(p.x, queried + 10.0, p.y),
                            Vector3::DOWN,
                        )
                        .unwrap();
                    assert!(
                        (hit.y - queried).abs() < 1e-5,
                        "yard picking {hit:?} != surface query {queried}"
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked > 100, "{checked} yard points checked");
    }
}

// `TERRAIN-07-C`: the Kuopio yards as graded terrain clients. Their tiles bake without errors at
// every level, each pad's samples hold its support height bitwise, and every lattice point
// near the yards takes the material class the legacy paving partition gives it.
#[test]
fn kuopio_yards_bake_as_pads_with_the_partition_materials() {
    let mut core = kuopio_yard_core(false);
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    use crate::simulation::terrain::graded::site_tests::assert_allocator_sites_bake;
    let (baked, pads, paved) = assert_allocator_sites_bake(
        &core.heightmap,
        &core.transit_network.roadbed,
        &core.allocator,
    );
    assert!(
        baked > 0 && pads > 1_000 && paved > 1_000,
        "{baked} tiles, {pads} pad and {paved} paved samples"
    );
    // Pruned equals unpruned bitwise around the first yard, on the hills.
    use crate::simulation::terrain::graded::TileKey;
    let (x, z) = {
        let b = core.allocator.building_sites[0].bounds();
        (f64::from(b.0 + b.2) * 0.5, f64::from(b.1 + b.3) * 0.5)
    };
    let centre = TileKey::at(x, z);
    let tiles: Vec<TileKey> = (-2..2)
        .flat_map(|dx| (-2..2).map(move |dz| TileKey { x: centre.x + dx, z: centre.z + dz }))
        .collect();
    crate::simulation::terrain::graded::tests::assert_exact_pruning(
        &core.heightmap,
        &core.transit_network.roadbed,
        &core.allocator,
        &tiles,
        &[centre],
        "kuopio yards",
    );
}

// `TERRAIN-07-C`: the graded terrain stage of each Kuopio yard placement on the reference save
// (dirty tile selection from the placement's site change, then the `GL0` bake), on the hills.
#[test]
#[ignore = "controlled release timing: cargo test --release --lib benchmark_kuopio_yard_placements \
            -- --ignored --nocapture"]
fn benchmark_kuopio_yard_placements() {
    let mut core = test_core();
    core.load_game_internal(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../benchmarks/fixtures/kuopio-terrain/kuopio-terrain-map.sqlite"
    ))
    .unwrap();
    core.precompute_road_mesh_data();
    let asset = register_yard(&mut core);
    for road in 0..KUOPIO_YARD_ROADS.len() {
        for side in [-1.0, 1.0] {
            if place_kuopio_yard(&mut core, road, side, &asset).is_err() {
                continue;
            }
            core.allocator
                .prepare_building_site_query_index(core.config.zone_cell_m);
            let mut record = crate::simulation::terrain::graded::site_tests::site_stage(
                &core.heightmap,
                &core.transit_network.roadbed,
                &core.allocator,
                &core.last_site_terrain_changes,
            );
            record["road"] = road.into();
            record["side"] = side.into();
            record["sites"] = core.allocator.buildings.len().into();
            eprintln!("GRADED_KUOPIO_YARD {record}");
        }
    }
}

#[test]
#[ignore = "unprofiled query measurement; run alone with --release --ignored --nocapture"]
fn graded_yard_height_query_benchmark() {
    let core = kuopio_yard_fixture(false); // Placement, compilation and coverage checks are not timed.
    let points: Vec<_> = core
        .allocator
        .building_sites
        .iter()
        .flat_map(|site| {
            let p = &site.surfaces[0].vertices_world;
            (1..20).map(move |i| {
                p[0].lerp(p[1], i as f32 / 20.0)
                    .lerp(p[3].lerp(p[2], i as f32 / 20.0), 0.25)
            })
        })
        .collect();
    assert!(
        points
            .iter()
            .all(|p| core.get_world_surface_height_internal(*p).is_finite())
    );
    let count = 100_000;
    let mut samples = Vec::new();
    for _ in 0..10 {
        let start = std::time::Instant::now();
        for i in 0..count {
            std::hint::black_box(
                core.get_world_surface_height_internal(std::hint::black_box(
                    points[i % points.len()],
                )),
            );
        }
        samples.push(start.elapsed().as_secs_f64() * 1e9 / count as f64);
    }
    samples.sort_by(f64::total_cmp);
    eprintln!(
        "graded_yard_height_query: samples=10 queries_per_sample={count} points={} p50_ns={:.1} p90_ns={:.1}",
        points.len(),
        samples[5],
        samples[9]
    );
}

fn spawn_yard_access_agent(
    core: &mut SimCore,
    building: usize,
    point: Vector2,
    mode: u8,
    phase: u8,
) {
    let id = core.agents.spawn_housed_agent(building, point.x, point.y);
    core.agents.transit_mode[id] = mode;
    core.agents.transit[id] = phase;
    core.agents.target_building[id] = building;
}

#[test]
fn cars_and_walkers_enter_and_exit_on_compiled_yards() {
    let mut core = kuopio_yard_fixture(true);
    let mut points = Vec::new();
    let mut cut = 0;
    let mut fill = 0;
    let mut graded = 0;
    for (building, site) in core.allocator.building_sites.iter().enumerate() {
        let p = &site.surfaces[0].vertices_world;
        for u in [0.1, 0.3, 0.5, 0.7, 0.9] {
            for v in [0.05, 0.25, 0.5, 0.9] {
                let point = p[0].lerp(p[1], u).lerp(p[3].lerp(p[2], u), v);
                // The yard surface is paved where the graded terrain draws it: the pad inside
                // the support footprint, the paved frontage over the apron beyond it.
                let class = core.with_graded_surface(|surface, scratch| {
                    surface.mask_at(f64::from(point.x), f64::from(point.y), scratch)
                });
                assert!(
                    matches!(class, GroundClass::Pad | GroundClass::Paved(_)),
                    "building {building} yard ({u}, {v}) at {point:?} is not paved: {class:?}"
                );
                // Agents stand on the visible graded surface (`TERRAIN-07-F`).
                let height = core.get_world_surface_height_internal(point);
                let source = core.get_height_at_internal(point);
                cut += usize::from(source - height > 0.1);
                fill += usize::from(height - source > 0.1);
                graded += usize::from((height - site.support_height_m).abs() > 0.05);
                points.push((building, point, height));
            }
        }
        // Include the sidewalk and carriageway portions of the same off-network access.
        let frontage = p[0].lerp(p[1], 0.5);
        let toward_road = (p[0] - p[3]).normalized();
        for distance in [0.5, 3.5] {
            let point = frontage + toward_road * distance;
            let height = core
                .transit_network
                .roadbed
                .height_at(point.x, point.y)
                .unwrap();
            points.push((building, point, height));
        }
    }
    assert!(
        cut > 0 && fill > 0 && graded > 0,
        "fixture must cover cut, fill and aprons"
    );
    check_access_snapshot_heights(&mut core, &points);
}

#[test]
fn cars_pitch_and_roll_on_compiled_yards_in_both_access_directions() {
    use crate::simulation::economy::agents::MODE_CAR;

    let mut core = kuopio_yard_fixture(true);
    core.allocator
        .rebuild_entrance_cache(&core.region_graph, &core.transit_network.lane_system);
    let mut points = Vec::new();
    for (building, site) in core.allocator.building_sites.iter().enumerate() {
        let p = &site.surfaces[0].vertices_world;
        for u in [0.13, 0.37, 0.61, 0.83] {
            for v in [0.11, 0.29, 0.53, 0.87] {
                let point = p[0].lerp(p[1], u).lerp(p[3].lerp(p[2], u), v);
                let surface = graded_surface_pose(&core, point);
                points.push((building, point, surface));
            }
        }
    }
    assert!(points.iter().any(|(_, _, (_, n))| n.y < 0.99));
    // Some contacts stand on a pad, which the graded terrain holds at its support height
    // bitwise (its rendered normal sums the base and grading gradients, so it is level only to
    // rounding; the exact cut's flat pad face was exactly up).
    assert!(points.iter().any(|&(building, _, (h, _))| {
        h.to_bits() == core.allocator.building_sites[building].support_height_m.to_bits()
    }));
    for phase in [TRANSIT_ACCESS_INGRESS, TRANSIT_ACCESS_EGRESS] {
        core.agents = AgentSystem::new();
        for &(building, point, _) in &points {
            spawn_yard_access_agent(&mut core, building, point, MODE_CAR, phase);
            let id = core.agents.len() - 1;
            let entrance = &core.allocator.entrances[building];
            let lane_id = if entrance.car_lane_fwd != usize::MAX {
                entrance.car_lane_fwd
            } else {
                entrance.car_lane_bkw
            };
            assert!(lane_id < core.transit_network.lane_system.lanes.len());
            core.agents.planned_attach_lane_id[id] = lane_id as u32;
            core.agents.planned_attach_lane_d[id] = 10.0;
        }
        let snapshot = core.build_snapshot();
        let mut count = 0;
        for transform in snapshot
            .car_transforms
            .values()
            .flat_map(|buffer| buffer.as_chunks::<12>().0)
        {
            let point = Vector2::new(transform[3], transform[11]);
            let &(building, _, _) = points.iter().find(|(_, p, _)| *p == point).unwrap();
            let up = Vector3::new(transform[1], transform[5], transform[9]);
            let back = Vector3::new(transform[2], transform[6], transform[10]);
            check_vehicle_contacts(&core, transform);
            assert!(up.cross(back).length() > 0.999);
            let entrance = &core.allocator.entrances[building];
            let target = if phase == TRANSIT_ACCESS_INGRESS {
                entrance.door_pos
            } else {
                let lane_id = if entrance.car_lane_fwd != usize::MAX {
                    entrance.car_lane_fwd
                } else {
                    entrance.car_lane_bkw
                };
                BuildingAllocator::sample_pos_on_lane(
                    &core.transit_network.lane_system.lanes[lane_id],
                    10.0,
                )
            };
            assert!(
                Vector2::new(-back.x, -back.z)
                    .normalized()
                    .distance_to((target - point).normalized())
                    < 1e-5
            );
            count += 1;
        }
        assert_eq!(count, points.len());
    }
}

fn check_access_snapshot_heights(core: &mut SimCore, points: &[(usize, Vector2, f32)]) {
    use crate::simulation::economy::agents::{MODE_CAR, MODE_WALK};

    for mode in [MODE_CAR, MODE_WALK] {
        for phase in [TRANSIT_ACCESS_INGRESS, TRANSIT_ACCESS_EGRESS] {
            core.agents = AgentSystem::new();
            for &(building, point, _) in points {
                spawn_yard_access_agent(core, building, point, mode, phase);
            }
            let snapshot = core.build_snapshot();
            let (buffers, stride) = if mode == MODE_CAR {
                (&snapshot.car_transforms, 12)
            } else {
                (&snapshot.pedestrian_transforms, 16)
            };
            let mut count = 0;
            for transform in buffers
                .values()
                .flat_map(|buffer| buffer.chunks_exact(stride))
            {
                let point = Vector2::new(transform[3], transform[11]);
                let (_, _, height) = points.iter().find(|(_, p, _)| *p == point).unwrap();
                if mode == MODE_CAR {
                    check_vehicle_contacts(core, transform);
                    count += 1;
                    continue;
                }
                assert!(
                    (transform[7] - height - 0.02).abs() < 0.003,
                    "mode={mode} phase={phase} point={point:?}: rendered agent y={} != ground {height} + clearance; road={:?} site={:?}",
                    transform[7],
                    core.transit_network.roadbed.height_at(point.x, point.y),
                    core.allocator.sample_building_site_height(point),
                );
                count += 1;
            }
            assert_eq!(count, points.len());
        }
    }
}

fn check_vehicle_contacts(core: &SimCore, transform: &[f32]) {
    let origin = Vector3::new(transform[3], transform[7], transform[11]);
    let x = Vector3::new(transform[0], transform[4], transform[8]);
    let y = Vector3::new(transform[1], transform[5], transform[9]);
    let z = Vector3::new(transform[2], transform[6], transform[10]);
    let mut closest = f32::INFINITY;
    for contact in core.vehicle_ground_support[0].contacts() {
        let p = origin + x * contact.x + y * contact.y + z * contact.z;
        let point = Vector2::new(p.x, p.z);
        // The visible surface the contacts stand on: the graded surface (`TERRAIN-07-F`).
        let ground = core.get_world_surface_height_internal(point);
        assert!(p.y - ground >= 0.017, "contact={p:?}, ground={ground}");
        closest = closest.min(p.y - ground);
    }
    assert!(
        (closest - 0.02).abs() < 0.003,
        "support must be tight, clearance={closest}"
    );
}

#[test]
#[ignore = "unprofiled snapshot measurement; run alone with --release --ignored --nocapture"]
fn graded_yard_access_snapshot_benchmark() {
    use crate::simulation::economy::agents::{MODE_CAR, MODE_WALK};

    let mut core = kuopio_yard_fixture(false); // Setup/compilation are outside the measurement.
    let points: Vec<_> = core
        .allocator
        .building_sites
        .iter()
        .enumerate()
        .flat_map(|(id, site)| {
            let p = &site.surfaces[0].vertices_world;
            (1..20).map(move |i| {
                (
                    id,
                    p[0].lerp(p[1], i as f32 / 20.0)
                        .lerp(p[3].lerp(p[2], i as f32 / 20.0), 0.25),
                )
            })
        })
        .collect();
    for count in [100, 1_000, 10_000] {
        core.agents = AgentSystem::new();
        for i in 0..count {
            let (building, point) = points[i % points.len()];
            let mode = if i % 2 == 0 { MODE_CAR } else { MODE_WALK };
            let phase = if i % 4 < 2 {
                TRANSIT_ACCESS_INGRESS
            } else {
                TRANSIT_ACCESS_EGRESS
            };
            spawn_yard_access_agent(&mut core, building, point, mode, phase);
        }
        let mut snapshot = core.build_snapshot();
        for _ in 0..10 {
            snapshot = core.build_snapshot_reusing(snapshot);
        }
        let mut samples = Vec::with_capacity(100);
        for _ in 0..100 {
            let start = std::time::Instant::now();
            snapshot = std::hint::black_box(core.build_snapshot_reusing(snapshot));
            samples.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        samples.sort_by(f64::total_cmp);
        eprintln!(
            "graded_yard_access_snapshot: agents={count} samples=100 p50_ms={:.4} p90_ms={:.4}",
            samples[50], samples[90]
        );
    }
}

#[test]
fn interpolated_vehicle_batch_keeps_lane_poses_and_supports_changed_xz() {
    use crate::simulation::economy::agents::MODE_CAR;

    let mut core = kuopio_yard_fixture(false);
    let site = &core.allocator.building_sites[0];
    let p = &site.surfaces[0].vertices_world;
    let point = p[0].lerp(p[1], 0.43).lerp(p[3].lerp(p[2], 0.43), 0.2);
    let original = [
        1.0, 0.0, 0.0, point.x, 0.0, 1.0, 0.0, -100.0, 0.0, 0.0, 1.0, point.y,
    ];
    let mut transforms = original.repeat(2);
    assert!(core.ground_vehicle_transforms(0, &mut transforms, &[1, 0], None));
    check_vehicle_contacts(&core, &transforms[..12]);
    assert_eq!(&transforms[12..], &original);
    assert_eq!(transforms[3], original[3]);
    assert_eq!(transforms[11], original[11]);
    // Input failures are atomic, including malformed model IDs and nonfinite lane entries.
    for (vehicle, flags) in [(5, vec![1, 0]), (0, vec![1])] {
        let before = transforms.clone();
        assert!(!core.ground_vehicle_transforms(vehicle, &mut transforms, &flags, None));
        assert_eq!(transforms, before);
    }
    transforms[19] = f32::INFINITY;
    let before = transforms.clone();
    assert!(!core.ground_vehicle_transforms(0, &mut transforms, &[1, 0], None));
    assert_eq!(transforms, before);

    spawn_yard_access_agent(&mut core, 0, point, MODE_CAR, TRANSIT_ACCESS_INGRESS);
    let snapshot = core.build_snapshot();
    for (&key, buffer) in &snapshot.car_transforms {
        assert_eq!(buffer.len(), snapshot.car_render_ids[&key].len() * 12);
        assert_eq!(snapshot.car_ground_flags[&key], vec![1; buffer.len() / 12]);
    }
    core.agents = AgentSystem::new();
    let recycled = core.build_snapshot_reusing(snapshot);
    assert!(recycled.car_transforms.values().all(Vec::is_empty));
    assert!(recycled.car_render_ids.values().all(Vec::is_empty));
    assert!(recycled.car_ground_flags.values().all(Vec::is_empty));
}

#[test]
fn vehicle_ground_lod_keeps_boundary_exact_and_shares_the_far_pose() {
    use crate::nodes::sim::render::vehicle_ground::ground_vehicle_basis;

    let core = kuopio_yard_fixture(false);
    let site = &core.allocator.building_sites[0];
    let p = &site.surfaces[0].vertices_world;
    let point = p[0].lerp(p[1], 0.43).lerp(p[3].lerp(p[2], 0.43), 0.2);
    let heading = Vector3::BACK;
    let bits = |(height, basis): (f32, [Vector3; 3])| {
        let mut answer = vec![height.to_bits()];
        for axis in basis {
            answer.extend(axis.to_array().map(f32::to_bits));
        }
        answer
    };
    let exact = core.vehicle_ground_pose_exact(0, point, heading);
    let boundary = point + Vector2::new(core.vehicle_ground_full_detail_m, 0.0);
    assert_eq!(
        bits(core.vehicle_ground_pose(0, point, heading, Some(boundary))),
        bits(exact),
        "the full-detail boundary is inclusive"
    );

    let camera = boundary + Vector2::new(0.25, 0.0);
    let (centre_height, expected_basis) = core.with_graded_surface(|surface, scratch| {
        let (height, normal) =
            surface.surface_height_and_normal_at(f64::from(point.x), f64::from(point.y), scratch);
        (
            height as f32,
            ground_vehicle_basis(heading, Vector3::from_array(normal.map(|v| v as f32))),
        )
    });
    let mut support_y = centre_height;
    for contact in core.vehicle_ground_support[0].contacts() {
        let offset = expected_basis[0] * contact.x
            + expected_basis[1] * contact.y
            + expected_basis[2] * contact.z;
        support_y = support_y.max(
            core.get_world_surface_height_internal(point + Vector2::new(offset.x, offset.z))
                - offset.y,
        );
    }
    let expected = (support_y + 0.02, expected_basis);
    let far = core.vehicle_ground_pose(0, point, heading, Some(camera));
    assert_eq!(bits(far), bits(expected));
    for contact in core.vehicle_ground_support[0].contacts() {
        let offset = far.1[0] * contact.x + far.1[1] * contact.y + far.1[2] * contact.z;
        let ground =
            core.get_world_surface_height_internal(point + Vector2::new(offset.x, offset.z));
        assert!(far.0 + offset.y - ground >= 0.019_999);
    }

    let mut transform = vec![
        1.0, 0.0, 0.0, point.x, 0.0, 1.0, 0.0, -100.0, 0.0, 0.0, 1.0, point.y,
    ];
    assert!(core.ground_vehicle_transforms(0, &mut transform, &[1], Some(camera)));
    let (height, [x, y, z]) = far;
    assert_eq!(
        transform
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        [
            x.x, y.x, z.x, point.x, x.y, y.y, z.y, height, x.z, y.z, z.z, point.y,
        ]
        .map(f32::to_bits)
    );
}

// A drawn off-lane car at rest keeps the solve that grounded it, bit for bit what a fresh solve
// of the same input gives, and solves again once the ground under it changes (`RENDER-28`).
#[test]
fn a_resting_car_keeps_a_fresh_solve_until_the_ground_under_it_changes() {
    use crate::nodes::sim::render::car_visual::{CarVisualSmoother, GroundView};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let mut core = kuopio_yard_fixture(false);
    let site = &core.allocator.building_sites[0];
    let p = &site.surfaces[0].vertices_world;
    let point = p[0].lerp(p[1], 0.43).lerp(p[3].lerp(p[2], 0.43), 0.2);
    let ground = |core: &SimCore| GroundView {
        key: [
            core.world_epoch,
            core.vehicle_ground_generation,
            u64::from(core.vehicle_ground_full_detail_m.to_bits()),
        ],
        camera: None,
    };
    let bits = |values: &[f32]| {
        values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>()
    };
    // The snapshot's pose, grounded as the snapshot grounds it; the car is drawn first 1.6 m off.
    let (s, c) = 0.6f32.sin_cos();
    let mut target = vec![c, 0.0, s, point.x, 0.0, 1.0, 0.0, 0.0, -s, 0.0, c, point.y];
    assert!(core.ground_vehicle_transforms(0, &mut target, &[1], None));
    let mut start = target.clone();
    start[3] += 1.5;
    start[11] -= 0.5;
    assert!(core.ground_vehicle_transforms(0, &mut start, &[1], None));

    let (input, calls) = (Mutex::new(Vec::new()), AtomicUsize::new(0));
    // One frame; whether it uploaded and how many solves it ran.
    let draw = |smoother: &mut CarVisualSmoother, core: &SimCore, poses: &[f32], alpha| {
        smoother.begin_frame(ground(core));
        let before = calls.load(Ordering::Relaxed);
        smoother.smooth_bucket(0, poses, &[0.0; 4], &[9], &[1], alpha);
        smoother.solve_pending(|_, poses, mask| {
            calls.fetch_add(1, Ordering::Relaxed);
            *input.lock().unwrap() = poses.to_vec();
            core.ground_vehicle_transforms(0, poses, mask, None)
        });
        smoother.finish_frame();
        let uploaded = smoother.changed().contains(&0);
        (uploaded, calls.load(Ordering::Relaxed) - before)
    };
    let fresh = |core: &SimCore| {
        let mut fresh = input.lock().unwrap().clone();
        assert!(core.ground_vehicle_transforms(0, &mut fresh, &[1], None));
        bits(&fresh)
    };

    let mut smoother = CarVisualSmoother::default();
    draw(&mut smoother, &core, &start, 1.0);
    let rested = (0..400).any(|frame| {
        let alpha = 0.15 + 0.3 * (frame as f32 * 0.618_034).fract();
        draw(&mut smoother, &core, &target, alpha) == (false, 0)
    });
    assert!(rested, "a still car comes to rest");
    assert_eq!(bits(&smoother.drawn_bucket(0)[..12]), fresh(&core));
    for _ in 0..30 {
        assert_eq!(draw(&mut smoother, &core, &target, 0.3), (false, 0));
    }

    // Each record of the graded edit journal counts as a change of the ground.
    let generation = core.vehicle_ground_generation;
    core.record_graded_road_edit(&Default::default(), &[]);
    core.record_graded_site_edit(&[], false);
    assert_eq!(core.vehicle_ground_generation, generation + 2);
    // A terrain edit under the car: it is solved again, against the new ground.
    let at = Vector2::new(point.x, point.y);
    core.slope_terrain_internal(
        at,
        30.0,
        at - Vector2::new(15.0, 0.0),
        0.0,
        at + Vector2::new(15.0, 0.0),
        2.0,
        20.0,
    );
    assert!(core.vehicle_ground_generation > generation + 2);
    core.prepare_site_queries();
    assert_eq!(draw(&mut smoother, &core, &target, 0.3).1, 1);
    assert_eq!(bits(&smoother.drawn_bucket(0)[..12]), fresh(&core));
}

// The render snapshot keeps an off-lane car's ground solve while its pose and the ground stay
// as they were, bit for bit what a fresh solve gives, and solves it again once the ground under
// it changes (`PERF-33`): one car stands on its yard, one moves.
#[test]
fn a_standing_car_keeps_its_snapshot_ground_solve_until_the_ground_under_it_changes() {
    use crate::nodes::sim::core::snapshot::RenderSnapshot;
    use crate::simulation::economy::agents::MODE_CAR;
    use std::collections::BTreeMap;

    let mut core = kuopio_yard_fixture(true);
    core.agents = AgentSystem::new();
    let p = core.allocator.building_sites[0].surfaces[0].vertices_world.clone();
    let standing = p[0].lerp(p[1], 0.43).lerp(p[3].lerp(p[2], 0.43), 0.2);
    let moving = p[0].lerp(p[1], 0.61).lerp(p[3].lerp(p[2], 0.61), 0.53);
    for point in [standing, moving] {
        spawn_yard_access_agent(&mut core, 0, point, MODE_CAR, TRANSIT_ACCESS_EGRESS);
    }
    let cars = |snapshot: &RenderSnapshot| {
        snapshot
            .car_transforms
            .iter()
            .map(|(&key, rows)| (key, rows.iter().map(|v| v.to_bits()).collect::<Vec<_>>()))
            .collect::<BTreeMap<_, _>>()
    };
    let (mut culled, mut full) = (RenderSnapshot::default(), RenderSnapshot::default());
    // One snapshot, against the reference that solves every car: (cars drawn, solved afresh),
    // and the standing car's row.
    let mut frame = |core: &mut SimCore| {
        core.agent_instances_both_ways(&mut culled, &mut full);
        assert_eq!(cars(&culled), cars(&full));
        let row = culled
            .car_transforms
            .values()
            .flat_map(|rows| rows.as_chunks::<12>().0)
            .find(|t| Vector2::new(t[3], t[11]) == standing)
            .map(|t| t.map(f32::to_bits))
            .expect("the standing car is drawn");
        (core.snapshot_ground_solves(), row)
    };
    let (solves, first) = frame(&mut core);
    assert_eq!(solves, (2, 2), "both cars solved on the first snapshot");
    for step in 1..4 {
        core.agents.pos_x[1] = moving.x + 0.25 * step as f32;
        let (solves, row) = frame(&mut core);
        assert_eq!(solves, (2, 1), "only the moving car solved again");
        assert_eq!(row, first, "the standing car keeps its pose");
    }
    // A terrain edit under the standing car: both solved again, against the new ground.
    let generation = core.vehicle_ground_generation;
    let at = Vector2::new(standing.x, standing.y);
    core.slope_terrain_internal(
        at,
        30.0,
        at - Vector2::new(15.0, 0.0),
        0.0,
        at + Vector2::new(15.0, 0.0),
        2.0,
        20.0,
    );
    assert!(core.vehicle_ground_generation > generation);
    let (solves, row) = frame(&mut core);
    assert_eq!(solves, (2, 2), "the ground changed: every car solved again");
    assert_ne!(row, first, "the ground under the standing car moved");
}

#[test]
#[ignore = "unprofiled support-batch measurement; run alone with --release --ignored --nocapture"]
fn graded_yard_vehicle_support_batch_benchmark() {
    let core = kuopio_yard_fixture(false);
    for count in [100, 1_000, 10_000] {
        let mut transforms = Vec::with_capacity(count * 12);
        let flags = vec![1; count];
        for i in 0..count {
            let site = &core.allocator.building_sites[i % core.allocator.building_sites.len()];
            let p = &site.surfaces[0].vertices_world;
            let t = (1 + i % 19) as f32 / 20.0;
            let point = p[0].lerp(p[1], t).lerp(p[3].lerp(p[2], t), 0.25);
            transforms.extend_from_slice(&[
                1.0, 0.0, 0.0, point.x, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, point.y,
            ]);
        }
        for _ in 0..10 {
            assert!(core.ground_vehicle_transforms(0, &mut transforms, &flags, None));
        }
        let mut samples = Vec::with_capacity(100);
        for _ in 0..100 {
            let start = std::time::Instant::now();
            assert!(std::hint::black_box(core.ground_vehicle_transforms(
                0,
                &mut transforms,
                &flags,
                None,
            )));
            samples.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        samples.sort_by(f64::total_cmp);
        eprintln!(
            "graded_yard_vehicle_support_batch: cars={count} samples=100 p50_ms={:.4} p90_ms={:.4}",
            samples[50], samples[90]
        );
    }
}

// Hedge modules standing in the vegetation edit store, and with them the bush pins after the
// hedges': on a parcel the garden's plants (two on the yard road's first parcel).
fn yard_hedge_count(core: &SimCore) -> usize {
    core.vegetation_edits
        .sorted_cells()
        .into_iter()
        .flat_map(|cell| core.vegetation_edits.cell(cell).1.to_vec())
        .filter(|plant| plant.species == 2 && plant.variant > 12)
        .count()
}

#[test]
fn a_spawned_house_lays_its_yard_hedge_which_bulldozing_takes_and_undo_returns() {
    let mut core = test_core();
    core.load_game_internal(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../benchmarks/fixtures/kuopio-terrain/kuopio-terrain-map.sqlite"
    ))
    .unwrap();
    core.precompute_road_mesh_data();
    let asset = register_yard(&mut core);
    let mut manifest = core
        .allocator
        .registry
        .get(&asset)
        .unwrap()
        .manifest
        .clone();
    manifest.building.as_mut().unwrap().yard_hedge = Some(crate::assets::asset::YardHedge {
        hedge: crate::assets::asset::YardHedgeKind::Medium,
        edges: crate::assets::asset::LotEdge::ALL.to_vec(),
    });
    core.allocator
        .registry
        .register("test", manifest, String::new());
    assert_eq!(yard_hedge_count(&core), 0);
    // On a parcel (`PARCEL-53`, round P53): the house's generated plot lays the border of its
    // parcel, whatever its asset authors, and plants its garden.
    let building = place_kuopio_yard(&mut core, 0, -1.0, &asset).unwrap();
    let laid = yard_hedge_count(&core);
    // Most of the parcel's border, less its gaps and anything the site rejects.
    assert!(laid > 40, "laid {laid}");
    // The record survives a save and load.
    let path = temp_save_path("yard_hedge");
    core.save_game_internal(path.to_str().unwrap(), None)
        .unwrap();
    core.load_game_internal(path.to_str().unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    core.precompute_road_mesh_data();
    assert_eq!(yard_hedge_count(&core), laid);
    assert!(core.bulldoze_building(building));
    assert_eq!(
        yard_hedge_count(&core),
        0,
        "an untouched yard hedge goes with its house"
    );
    assert!(core.undo_action_internal());
    assert_eq!(
        yard_hedge_count(&core),
        laid,
        "undo puts the house back with its hedge"
    );
}

// `PARCEL-53`: a house given back by an undo whose stored front verges are not those its roads
// give (written here as a load before `PARCEL-52` left them) has its border queued by the
// entrance rebuild's attachment rederive and by the undo itself. The undo queues its removal
// first, so one border stands: laid over its own record it stood twice on the rear edge (163
// modules for 128).
#[test]
fn an_undo_lays_one_border_on_a_house_whose_front_verges_it_derives_again() {
    let mut core = test_core();
    core.load_game_internal(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../benchmarks/fixtures/kuopio-terrain/kuopio-terrain-map.sqlite"
    ))
    .unwrap();
    core.precompute_road_mesh_data();
    let asset = register_yard(&mut core);
    let building = place_kuopio_yard(&mut core, 0, -1.0, &asset).unwrap();
    let laid = yard_hedge_count(&core);
    assert!(laid > 40, "laid {laid}");
    let verges = core.allocator.buildings[building].front_gap_m;
    core.allocator.buildings[building].front_gap_m = verges.map(|gap| gap + 1.25);
    assert!(core.bulldoze_building(building));
    assert_eq!(yard_hedge_count(&core), 0);
    assert!(core.undo_action_internal());
    // the building returns to its old dense slot
    assert_eq!(
        core.allocator.buildings[building].front_gap_m.map(f32::to_bits),
        verges.map(f32::to_bits),
        "the undo derived the verges again"
    );
    assert_eq!(yard_hedge_count(&core), laid, "one border, as laid");
}

#[test]
fn a_house_reaching_its_back_line_lays_every_planned_module() {
    let mut core = test_core();
    core.load_game_internal(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../benchmarks/fixtures/kuopio-terrain/kuopio-terrain-map.sqlite"
    ))
    .unwrap();
    core.precompute_road_mesh_data();
    let asset = register_yard(&mut core);
    let mut manifest = core
        .allocator
        .registry
        .get(&asset)
        .unwrap()
        .manifest
        .clone();
    // The fixture's 10.5 m house box moved back until its eaves reach the back lot line (+z).
    manifest.mesh_parts[0].position = [0.0, 0.0, 4.75];
    manifest.building.as_mut().unwrap().yard_hedge = Some(crate::assets::asset::YardHedge {
        hedge: crate::assets::asset::YardHedgeKind::Medium,
        edges: vec![
            crate::assets::asset::LotEdge::Back,
            crate::assets::asset::LotEdge::Left,
            crate::assets::asset::LotEdge::Right,
        ],
    });
    let structures: Vec<_> = manifest
        .mesh_parts
        .iter()
        .filter_map(crate::assets::asset::structure_footprint)
        .collect();
    let surfaces: Vec<_> = manifest
        .site_surfaces
        .iter()
        .map(|s| s.vertices.clone())
        .collect();
    let lot = crate::assets::asset::YardLot {
        half_width_m: 10.0,
        half_depth_m: 10.0,
        frontage: [0.0, -1.0],
        surfaces: &surfaces,
        entrance: None,
        structures: &structures,
        outer_rings: &[],
        solids: &[],
        street_edges: &[],
    };
    let edges = manifest
        .building
        .as_ref()
        .unwrap()
        .yard_hedge
        .as_ref()
        .unwrap()
        .edges
        .clone();
    let rows = crate::assets::asset::plan_yard_hedge(&lot, &edges);
    // The back row opens behind the house instead of running under its eaves.
    assert_eq!(
        rows.iter()
            .filter(|row| row.from[1] == 10.0 && row.to[1] == 10.0)
            .count(),
        2
    );
    core.allocator
        .registry
        .register("test", manifest, String::new());
    place_kuopio_yard_on_cell_lot(&mut core, 0, -1.0, &asset).unwrap();
    // Every planned module is laid: none is refused on the house's own lawn. A joined corner
    // runs a row on by half the hedge's width, which can add one module per end.
    let lengths: Vec<f32> = rows
        .iter()
        .map(|row| ((row.to[0] - row.from[0]).powi(2) + (row.to[1] - row.from[1]).powi(2)).sqrt())
        .collect();
    let least: usize = lengths.iter().map(|l| l.ceil() as usize).sum();
    let most: usize = lengths.iter().map(|l| (l + 0.9).ceil() as usize).sum();
    let laid = yard_hedge_count(&core);
    assert!(
        (least..=most).contains(&laid),
        "laid {laid}, planned {least}..={most}: {rows:?}"
    );
}

// Every recorded yard planting plant, in record order.
fn yard_planting(core: &SimCore) -> Vec<crate::simulation::vegetation::edits::AuthoredPlant> {
    core.vegetation_edits
        .yard_planting()
        .flat_map(|(_, plants)| plants.iter().map(|(_, plant)| *plant))
        .collect()
}

#[test]
fn spawned_houses_plant_their_own_yards_which_go_with_them_and_return_on_undo() {
    use crate::assets::asset::{YardPlantKind, YardPlanting};
    let mut core = test_core();
    core.load_game_internal(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../benchmarks/fixtures/kuopio-terrain/kuopio-terrain-map.sqlite"
    ))
    .unwrap();
    core.precompute_road_mesh_data();
    let asset = register_yard(&mut core);
    let mut manifest = core
        .allocator
        .registry
        .get(&asset)
        .unwrap()
        .manifest
        .clone();
    // The strips beside the fixture's 10.5 m house: trees on one side, within a wild tree's 6 m
    // of the wall, and shrubs on the other.
    manifest.building.as_mut().unwrap().yard_planting = vec![
        YardPlanting {
            plants: YardPlantKind::Trees,
            name: String::new(),
            vertices: vec![[6.0, -3.0], [9.5, -3.0], [9.5, 9.5], [6.0, 9.5]],
        },
        YardPlanting {
            plants: YardPlantKind::Bushes,
            name: String::new(),
            vertices: vec![[-9.5, -3.0], [-6.0, -3.0], [-6.0, 9.5], [-9.5, 9.5]],
        },
    ];
    core.allocator
        .registry
        .register("test", manifest, String::new());
    let first = place_kuopio_yard_on_cell_lot(&mut core, 0, -1.0, &asset).unwrap();
    let first_plants = yard_planting(&core);
    let trees = first_plants
        .iter()
        .filter(|plant| plant.species < 2)
        .count();
    assert!(trees > 0 && first_plants.len() > trees, "{first_plants:?}");
    let second = place_kuopio_yard_on_cell_lot(&mut core, 1, -1.0, &asset).unwrap();
    let both = yard_planting(&core);
    // The same asset grows a different yard: compare each yard's plants in its own lot frame.
    let local = |building: usize,
                 plants: &[crate::simulation::vegetation::edits::AuthoredPlant]| {
        let b = &core.allocator.buildings[building];
        let front = core
            .allocator
            .registry
            .get(&b.asset_id)
            .unwrap()
            .manifest
            .building_frontage_forward();
        let (bx, bz) =
            crate::simulation::buildings::allocator::building_local_xz_basis(b.facing_dir, front);
        let centre = Vector2::new(b.center_x, b.center_y);
        let mut out: Vec<_> = plants
            .iter()
            .map(|p| {
                let d = Vector2::new(p.x, p.z) - centre;
                (
                    (d.dot(bx) * 10.0).round() as i32,
                    (d.dot(bz) * 10.0).round() as i32,
                )
            })
            .collect();
        out.sort_unstable();
        out
    };
    let second_plants = both[first_plants.len()..].to_vec();
    assert!(!second_plants.is_empty());
    assert_ne!(local(first, &first_plants), local(second, &second_plants));
    // A save and load keeps the yards as they grew.
    let path = temp_save_path("yard_planting");
    core.save_game_internal(path.to_str().unwrap(), None)
        .unwrap();
    core.load_game_internal(path.to_str().unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    core.precompute_road_mesh_data();
    assert_eq!(yard_planting(&core), both);
    // Bulldozing takes the first yard's plants only; undo plants the same ones again.
    assert!(core.bulldoze_building(first));
    let standing = |core: &SimCore, plant: &crate::simulation::vegetation::edits::AuthoredPlant| {
        core.vegetation_edits
            .sorted_cells()
            .into_iter()
            .any(|cell| core.vegetation_edits.cell(cell).1.contains(plant))
    };
    assert!(!first_plants.iter().any(|plant| standing(&core, plant)));
    assert!(second_plants.iter().all(|plant| standing(&core, plant)));
    assert!(core.undo_action_internal());
    assert!(first_plants.iter().all(|plant| standing(&core, plant)));
}

#[test]
fn a_flower_bed_grows_drifts_of_flowers_that_keep_their_room() {
    use crate::assets::asset::{YardPlantKind, YardPlanting};
    let mut core = test_core();
    core.load_game_internal(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../benchmarks/fixtures/kuopio-terrain/kuopio-terrain-map.sqlite"
    ))
    .unwrap();
    core.precompute_road_mesh_data();
    let asset = register_yard(&mut core);
    let mut manifest = core
        .allocator
        .registry
        .get(&asset)
        .unwrap()
        .manifest
        .clone();
    manifest.building.as_mut().unwrap().yard_planting = vec![YardPlanting {
        plants: YardPlantKind::Flowers,
        name: String::new(),
        vertices: vec![[6.0, -3.0], [9.5, -3.0], [9.5, 9.5], [6.0, 9.5]],
    }];
    core.allocator
        .registry
        .register("test", manifest, String::new());
    place_kuopio_yard_on_cell_lot(&mut core, 0, -1.0, &asset).unwrap();
    let plants = yard_planting(&core);
    // Flower variants are bush pins 16 to 21: the six flowers past the hedges.
    assert!(plants.len() >= 10, "{plants:?}");
    assert!(
        plants
            .iter()
            .all(|plant| plant.species == 2 && (16..=21).contains(&plant.variant))
    );
    let kinds: std::collections::HashSet<_> = plants.iter().map(|plant| plant.variant).collect();
    assert!(kinds.len() >= 2, "{kinds:?}");
    // Perennials keep 0.7 m between them and a flowering shrub 1.05 m to anything else.
    for (i, a) in plants.iter().enumerate() {
        for b in &plants[i + 1..] {
            let room = |plant: &crate::simulation::vegetation::edits::AuthoredPlant| {
                if plant.variant >= 19 && plant.variant <= 20 {
                    0.7
                } else {
                    0.35
                }
            };
            let gap = Vector2::new(a.x - b.x, a.z - b.z).length();
            assert!(gap + 1e-3 >= room(a) + room(b), "{a:?} {b:?}");
        }
    }
}

#[test]
fn yard_hedges_stand_on_the_graded_lawn_of_a_sloping_yard() {
    use crate::nodes::simulation_node::vegetation_api::{CANOPY_SALT, hedge_runs, scatter_layer};
    let mut core = test_core();
    core.load_game_internal(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../benchmarks/fixtures/kuopio-terrain/kuopio-terrain-map.sqlite"
    ))
    .unwrap();
    core.precompute_road_mesh_data();
    let asset = register_yard(&mut core);
    let mut manifest = core
        .allocator
        .registry
        .get(&asset)
        .unwrap()
        .manifest
        .clone();
    manifest.building.as_mut().unwrap().yard_hedge = Some(crate::assets::asset::YardHedge {
        hedge: crate::assets::asset::YardHedgeKind::Medium,
        edges: crate::assets::asset::LotEdge::ALL.to_vec(),
    });
    core.allocator
        .registry
        .register("test", manifest, String::new());
    // The first yard road's yards are graded up to 2.7 m below the heightmap under their hedges.
    for side in [-1.0, 1.0] {
        place_kuopio_yard_on_cell_lot(&mut core, 0, side, &asset).unwrap();
    }
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let (mut min, mut max) = (Vector2::splat(f32::MAX), Vector2::splat(f32::MIN));
    for cell in core.vegetation_edits.sorted_cells() {
        for plant in core.vegetation_edits.cell(cell).1 {
            min = Vector2::new(min.x.min(plant.x), min.y.min(plant.z));
            max = Vector2::new(max.x.max(plant.x), max.y.max(plant.z));
        }
    }
    let origin = min.floor();
    let span = (max - origin).x.max((max - origin).y).ceil() + 1.0;
    let packed = scatter_layer(
        &core,
        origin,
        span,
        core.vegetation.canopy_cell_m,
        CANOPY_SALT,
        true,
    );
    let mut modules = 0;
    for plant in packed.as_chunks::<6>().0 {
        let (species, variant) = (plant[5] as u32 & 3, plant[5] as u32 >> 2);
        if !(species == 2 && variant > 12) {
            continue;
        }
        let pos = Vector2::new(plant[0], plant[2]);
        let lawn = core.get_world_surface_height_internal(pos);
        // A module settles 0.05 m into the lawn and no further.
        assert!(
            (plant[1] + 0.05 - lawn).abs() < 0.001,
            "module at {pos:?} y={} lawn={lawn}",
            plant[1]
        );
        modules += 1;
    }
    assert!(modules > 40, "modules {modules}");
    let runs = hedge_runs(&core, origin, span);
    assert!(!runs.is_empty());
    for run in runs.as_chunks::<7>().0 {
        let pos = Vector2::new(run[0], run[2]);
        let lawn = core.get_world_surface_height_internal(pos);
        assert!(
            (run[1] - lawn).abs() < 0.001,
            "run at {pos:?} y={} lawn={lawn}",
            run[1]
        );
    }
    // A distant run is one sheared box, so it is cut wherever the graded lawn bends under it.
    for run in runs.as_chunks::<7>().0 {
        let along = Vector2::new(run[3].cos(), -run[3].sin());
        for k in 0..=16 {
            let t = k as f32 / 16.0 - 0.5;
            let p = Vector2::new(run[0], run[2]) + along * run[4] * t;
            let lawn = core.get_world_surface_height_internal(p);
            assert!(
                (run[1] + run[5] * t - lawn).abs() < 0.2,
                "run {run:?} leaves the lawn at {p:?}"
            );
        }
    }
}


#[test]
fn gameplay_terrain_frees_the_yard_and_flattens_it_to_the_floor() {
    use crate::nodes::sim::editing::TerrainBrushMode;

    let (_, strokes, _) = road_reference_probe::reference_fixtures().swap_remove(0);
    let mut core = road_edit_order::committed(&strokes, &[0], true);
    let asset = register_yard(&mut core);
    let building = place_yard(&mut core, 0, 1.0, &asset).expect("terrain protection fixture");
    core.prepare_site_queries();
    let site = &core.allocator.building_sites[building];
    let support = site.support_height_m;
    let pad =
        site.footprint_world.iter().copied().sum::<Vector2>() / site.footprint_world.len() as f32;
    // The fixture's front yard is paved from the lot edge to inside the pad; this strip is
    // paved yard but not pad.
    let yard = Vector2::new(pad.x, site.lot_bounds().3 - 1.0);
    let near = |at: Vector2| [at.x - 0.5, at.y - 0.5, at.x + 0.5, at.y + 0.5].map(f64::from);
    assert!(core.allocator.any_site_pad_in_bounds(near(pad)));
    assert!(!core.allocator.any_site_pad_in_bounds(near(yard)));
    let outside = Vector2::new(pad.x, site.lot_bounds().3 + 30.0);
    assert_eq!(core.game_terrain_flatten_height_m(pad).to_bits(), support.to_bits());
    assert_eq!(core.game_terrain_flatten_height_m(yard).to_bits(), support.to_bits());
    assert_eq!(
        core.game_terrain_flatten_height_m(outside).to_bits(),
        core.get_height_at_internal(outside).to_bits()
    );

    // One held Flatten pressed on the yard levels the free ground around the building flush
    // with its floor across the brush's inner disc (`TERRAIN-67` D1); the pad's and the street's
    // own samples stay protected (`TERRAIN-74`).
    let radius = 50.0;
    let off_floor = |core: &SimCore| {
        let mask = &core.terrain_brush_protection;
        let inner = (radius + 0.5 * core.heightmap.cell_size_m()) * 0.6;
        let mut free = Vec::new();
        for (k, &kind) in mask.samples.iter().enumerate() {
            let x = mask.origin[0] + (k % mask.side) as i32;
            let z = mask.origin[1] + (k / mask.side) as i32;
            let (x, z) = (x as usize, z as usize);
            let (wx, wz) = core.heightmap.grid_to_world_coords(x, z);
            if kind == 0 && Vector2::new(wx, wz).distance_to(yard) <= inner {
                free.push((core.heightmap.get_height(x, z) - support).abs());
            }
        }
        free
    };
    core.game_terrain_brush_status(yard, radius, false);
    let before = off_floor(&core);
    assert!(before.len() > 4 && before.iter().any(|&d| d > 0.05), "{before:?}");
    core.begin_game_terrain_stroke(
        TerrainBrushMode::Flatten,
        yard,
        radius,
        1.0,
        Vector3::ZERO,
        Vector3::ZERO,
    );
    for _ in 0..60 {
        core.game_terrain_stroke_step(yard, 1.0 / 60.0);
    }
    assert!(core.finish_game_terrain_stroke());
    core.game_terrain_brush_status(yard, radius, false);
    let after = off_floor(&core);
    assert!(after.iter().all(|&d| d < 0.01), "{after:?}");
}

