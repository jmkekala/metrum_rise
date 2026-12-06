// SPDX-License-Identifier: GPL-3.0-or-later

//! Portable hillside roadside-site and feasibility invalidation regressions.

mod cell_zoning;

use super::*;
use crate::simulation::buildings::allocator::BuildingSiteEnvironment;
use crate::simulation::buildings::allocator::LandId;

#[derive(serde::Deserialize)]
struct Fixture {
    width: usize,
    height: usize,
    cell_m: f32,
    x0: usize,
    z0: usize,
    samples: Vec<Vec<f32>>,
    nodes: Vec<(u32, f32, f32, f32)>,
    edges: Vec<FixtureEdge>,
    parcels: Vec<(u64, usize, i8, f32, f32, f32, u16)>,
    assets: Vec<String>,
}

#[derive(serde::Deserialize)]
struct FixtureEdge {
    id: usize,
    start: u32,
    end: u32,
    width: f32,
    start_clip: f32,
    end_clip: f32,
    // Control polyline and physical profile, as a save holds them.
    points: Vec<[f32; 3]>,
    physical: Vec<[f32; 3]>,
}

fn fixture() -> SimCore {
    let f: Fixture = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../benchmarks/fixtures/kuopio-terrain/residential-buildability.json"
    )))
    .unwrap();
    let mut core = test_core();
    core.config.width_m = (f.width - 1) as f32 * f.cell_m;
    core.config.height_m = (f.height - 1) as f32 * f.cell_m;
    core.config.terrain_cell_m = f.cell_m;
    core.heightmap = TerrainSystem::from_world_config(&core.config);
    core.transit_network = TransitNetwork::new_for_world(&core.config);
    core.zoning = ZoningSystem::new(&core.config);
    for (z, row) in f.samples.iter().enumerate() {
        for (x, &height) in row.iter().enumerate() {
            core.heightmap.set_height(f.x0 + x, f.z0 + z, height);
        }
    }
    for (id, x, y, z) in f.nodes {
        assert_eq!(
            core.region_graph
                .add_node(Vector3::new(x, y, z), NodeType::Junction),
            id
        );
    }
    let points = |points: &[[f32; 3]]| -> Vec<_> {
        points
            .iter()
            .map(|p| Vector3::new(p[0], p[1], p[2]))
            .collect()
    };
    for e in f.edges {
        let mut edge = Edge {
            start_node: e.start,
            end_node: e.end,
            width: e.width,
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
            sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
            fwd_lanes: 1,
            bkw_lanes: 1,
            start_clip: e.start_clip,
            end_clip: e.end_clip,
            geometry: points(&e.points),
            physical_geometry: points(&e.physical),
            ..Default::default()
        };
        (edge.base_cost, edge.physical_length) =
            crate::simulation::pathing::cost::CostCalculator::calculate_costs(&edge);
        assert_eq!(core.region_graph.add_edge(edge), e.id);
        core.transit_network.roadbed.mark_edge_dirty(e.id);
    }
    core.region_graph.rebuild_adjacency_list();
    core.precompute_road_mesh_data();
    // Regenerated with `ROAD-68-E`'s load rebuild (open question 8): every node builds as saved.
    let roadbed = &core.transit_network.roadbed;
    assert!(
        roadbed.is_current() && roadbed.failed_nodes().is_empty(),
        "{:?}",
        roadbed.failed_nodes()
    );
    for (id, edge, side, t, width, depth, profile) in f.parcels {
        core.zoning
            .restore_parcel_from_attachment(
                id,
                edge,
                side,
                t,
                width,
                depth,
                profile,
                &core.region_graph,
            )
            .unwrap();
    }
    register_houses(&mut core, f.assets);
    core
}

fn register_houses(core: &mut SimCore, assets: Vec<String>) {
    for asset in assets {
        let mut manifest: AssetManifest = toml::from_str(&asset).unwrap();
        // Keep this feasibility fixture's structural box geometry explicit and engine-independent.
        for part in &mut manifest.mesh_parts {
            part.imported_bounds = Some([[-0.75, 0.0, -0.75], [0.75, 1.0, 0.75]]);
        }
        core.allocator
            .registry
            .register("fixture", manifest, String::new());
    }
}

fn flat_fixture() -> SimCore {
    let mut core = test_core();
    road_terrain_plan::commit_ready(
        &mut core,
        vec![Vector3::new(-96.0, 0.0, 0.0), Vector3::new(96.0, 0.0, 0.0)],
    );
    let f: Fixture = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../benchmarks/fixtures/kuopio-terrain/residential-buildability.json"
    )))
    .unwrap();
    register_houses(&mut core, f.assets);
    core.zoning
        .restore_parcel_from_attachment(7, 0, -1, 0.5, 20.0, 20.0, 1, &core.region_graph)
        .unwrap();
    core
}

fn environment(core: &SimCore) -> BuildingSiteEnvironment<'_> {
    BuildingSiteEnvironment {
        road_surface: &core.transit_network.roadbed,
        terrain: &core.heightmap,
        parcels: None,
    }
}

#[test]
fn missing_assets_allow_zoning_and_growth_waits_for_a_compatible_initial_asset() {
    let mut core = flat_fixture();
    let mut house = core
        .allocator
        .registry
        .get("fixture:building.residential.family_single_house")
        .unwrap()
        .manifest
        .clone();
    let parcel = core.zoning.parcel_by_raw_id(7).unwrap();
    let geometry = core
        .zoning
        .parcel_geometry_at(parcel.center().x, parcel.center().y)
        .unwrap();
    core.allocator.registry.clear();
    for profile in core.zoning.profiles.profiles() {
        assert_eq!(
            core.allocator.zoning_site_feasibility(
                &geometry,
                profile.runtime_id,
                &core.zoning,
                &core.region_graph,
                environment(&core),
            ),
            Ok(()),
            "missing assets must not block {}",
            profile.id
        );
    }
    core.zoning
        .place_or_rezone_parcel_at(
            geometry.center.x,
            geometry.center.y,
            2,
            geometry.frontage_m,
            geometry.depth_m,
            &core.region_graph,
        )
        .unwrap();
    let candidates = |core: &SimCore| {
        core.allocator.collect_demand_spawn_candidates_by_use(
            &core.zoning,
            &core.region_graph,
            core.demand.runtime_catalog(),
            &[],
            environment(core),
        )
    };
    let empty = candidates(&core);
    assert!(
        empty.residential.is_empty() && empty.commercial.is_empty() && empty.industrial.is_empty()
    );
    for (density, level, width, can_grow) in [
        ("low", 1, 2, false),
        ("medium", 2, 2, false),
        ("medium", 1, 20, false),
        ("medium", 1, 2, true),
    ] {
        let data = house.building.as_mut().unwrap();
        data.density = Some(density.to_owned());
        data.level = level;
        data.lot_width_cells = width;
        core.allocator.registry.clear();
        core.allocator
            .registry
            .register("fixture", house.clone(), String::new());
        let solves = core.allocator.site_feasibility_solve_count();
        assert_eq!(
            core.allocator.zoning_site_feasibility(
                &geometry,
                2,
                &core.zoning,
                &core.region_graph,
                environment(&core),
            ),
            Ok(())
        );
        assert_eq!(
            core.allocator.site_feasibility_solve_count(),
            solves,
            "asset changes cannot change the parcel terrain calculation"
        );
        assert_eq!(
            candidates(&core)
                .residential
                .iter()
                .any(|c| c.action.parcel_id == LandId::from_raw(7)),
            can_grow,
            "density={density}, level={level}, width={width}"
        );
        assert_eq!(
            core.zoning
                .parcel_by_raw_id(7)
                .unwrap()
                .zone_profile_runtime_id(),
            2
        );
        assert!(core.allocator.buildings.is_empty());
    }
}

#[test]
fn hillside_residential_sites_select_constructible_houses() {
    hillside_houses();
}

// The hillside's five empty lots, checked for terrain-neutral feasibility across all profiles and
// built, the small house on parcel 7: with the tie-in rays at the graded terrain's 64 m cap
// (`docs/terrain.md` T12 (a)) it grades into the slope that refused it at the exact cut's 20 m
// margin, where the family house was the constructible one. Lots 8 and 16 face the street where
// it climbs about 20 %, along which both designs' pads meet the front strip 7 to 15 m wide:
// no level pad meets the road's edge within 1:2 there (`TERRAIN-82`), so neither builds.
fn hillside_houses() -> SimCore {
    let mut core = fixture();
    let before = (
        core.zoning.parcels().len(),
        core.allocator.buildings.len(),
        core.heightmap.source_generation(),
        core.heightmap.source_generation(),
    );
    for id in [6, 7, 8, 9, 16] {
        let p = core.zoning.parcel_by_raw_id(id).unwrap();
        let geometry = core
            .zoning
            .parcel_geometry_at(p.center().x, p.center().y)
            .unwrap();
        let verdict = core.allocator.zoning_site_feasibility(
            &geometry,
            1,
            &core.zoning,
            &core.region_graph,
            environment(&core),
        );
        for profile in core.zoning.profiles.profiles() {
            assert_eq!(
                core.allocator.zoning_site_feasibility(
                    &geometry,
                    profile.runtime_id,
                    &core.zoning,
                    &core.region_graph,
                    environment(&core)
                ),
                verdict,
                "parcel {id}, profile {}",
                profile.id
            );
        }
    }
    assert_eq!(
        before,
        (
            core.zoning.parcels().len(),
            core.allocator.buildings.len(),
            core.heightmap.source_generation(),
            core.heightmap.source_generation()
        ),
        "zoning must not engineer the ground"
    );
    let mut refused = Vec::new();
    for id in [6, 7, 8, 9, 16] {
        let candidates = core.allocator.collect_demand_spawn_candidates_by_use(
            &core.zoning,
            &core.region_graph,
            core.demand.runtime_catalog(),
            &[],
            environment(&core),
        );
        let Some(candidate) = candidates
            .residential
            .iter()
            .find(|c| c.action.parcel_id == LandId::from_raw(id))
        else {
            refused.push(id);
            continue;
        };
        let action = &candidate.action;
        if id == 7 {
            assert_eq!(
                action.asset_id,
                "fixture:building.residential.small_single_family_house"
            );
        }
        let result = core.allocator.execute_demand_spawn_action(
            action,
            &mut core.zoning,
            &core.region_graph,
            &core.transit_network.roadbed,
            &core.heightmap,
            core.demand.runtime_catalog(),
            core.demand.runtime_tuning(),
        );
        assert!(result.is_ok(), "parcel {id}: {result:?}");
        core.publish_pending_building_site_changes();
    }
    assert_eq!(refused, [8, 16]);
    for id in refused {
        for asset in [
            "fixture:building.residential.family_single_house",
            "fixture:building.residential.small_single_family_house",
        ] {
            let result = core.allocator.execute_demand_spawn_action(
                &DemandSpawnAction {
                    parcel_id: LandId::from_raw(id),
                    asset_id: asset.into(),
                },
                &mut core.zoning,
                &core.region_graph,
                &core.transit_network.roadbed,
                &core.heightmap,
                core.demand.runtime_catalog(),
                core.demand.runtime_tuning(),
            );
            assert_eq!(
                result.err(),
                Some(
                    crate::simulation::buildings::allocator::DemandSpawnPlacementRejection::SiteSupportTieInInvalid
                ),
                "parcel {id}, {asset}"
            );
        }
    }
    assert_eq!(core.allocator.buildings.len(), 3);
    core
}

// The graded terrain after the hillside houses (`TERRAIN-07-C`, re-pointed from the refined CDT
// patches): every site's tiles bake without errors at every level, the pads hold their support
// heights bitwise and the yards take the partition's materials.
#[test]
fn hillside_houses_terrain_builds_clean() {
    let mut core = hillside_houses();
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    use crate::simulation::terrain::graded::site_tests::assert_allocator_sites_bake;
    let (baked, pads, _) = assert_allocator_sites_bake(
        &core.heightmap,
        &core.transit_network.roadbed,
        &core.allocator,
    );
    assert!(baked > 0 && pads > 1_000, "{baked} tiles, {pads} pad samples");
}

#[test]
fn feasibility_invalidates_changed_terrain_and_assets() {
    let mut core = flat_fixture();
    let p = core.zoning.parcel_by_raw_id(7).unwrap();
    let geometry = core
        .zoning
        .parcel_geometry_at(p.center().x, p.center().y)
        .unwrap();
    let check = |core: &SimCore| {
        core.allocator.zoning_site_feasibility(
            &geometry,
            1,
            &core.zoning,
            &core.region_graph,
            environment(core),
        )
    };
    assert!(check(&core).is_ok());
    let solves = core.allocator.site_feasibility_solve_count();
    assert!(check(&core).is_ok());
    assert_eq!(core.allocator.site_feasibility_solve_count(), solves);
    core.allocator.clear();
    assert_eq!(core.allocator.site_feasibility_solve_count(), 0);
    assert!(check(&core).is_ok());
    assert!(
        core.allocator.site_feasibility_solve_count() > 0,
        "reset must discard even empty-city cached verdicts"
    );
    let deeper = crate::simulation::zoning::parcels::geometry_from_attachment(
        &core.region_graph,
        geometry.edge_idx,
        geometry.side,
        geometry.frontage_center_t,
        20.0,
        30.0,
    );
    let solves = core.allocator.site_feasibility_solve_count();
    assert!(
        core.allocator
            .zoning_site_feasibility(
                &deeper,
                2,
                &core.zoning,
                &core.region_graph,
                environment(&core)
            )
            .is_ok()
    );
    assert_eq!(
        core.allocator.site_feasibility_solve_count(),
        solves + 1,
        "changed lot dimensions must use their own terrain footprint"
    );
    core.zoning.clear();
    core.allocator.prune_site_feasibility(&core.zoning, &core.region_graph);
    core.zoning
        .restore_parcel_from_attachment(
            7,
            geometry.edge_idx,
            geometry.side,
            geometry.frontage_center_t,
            geometry.frontage_m,
            geometry.depth_m,
            1,
            &core.region_graph,
        )
        .unwrap();
    let solves = core.allocator.site_feasibility_solve_count();
    assert!(check(&core).is_ok());
    assert_eq!(
        core.allocator.site_feasibility_solve_count(),
        solves + 1,
        "removed parcel cache entries must be pruned"
    );
    // A changed road generation must not reuse a cached success from retained old products.
    core.transit_network
        .roadbed
        .mark_edge_dirty(geometry.edge_idx);
    assert!(check(&core).is_err());
    core.precompute_road_mesh_data();
    assert!(check(&core).is_ok());
    let solves = core.allocator.site_feasibility_solve_count();
    // The road is at the world center; the corner sample is outside its local dependency chunks.
    core.heightmap.set_height(0, 0, 600.0);
    assert!(check(&core).is_ok());
    assert_eq!(
        core.allocator.site_feasibility_solve_count(),
        solves,
        "remote terrain must reuse local feasibility"
    );
    // Past the tie-in reach (the graded terrain's 64 m cap, `docs/terrain.md` T12 (a)), so no ray
    // reaches the unedited ground.
    let grid = core
        .heightmap
        .grid_rect_for_world_bounds(
            geometry.aabb_min.x - 75.0,
            geometry.aabb_min.y - 75.0,
            geometry.aabb_max.x + 75.0,
            geometry.aabb_max.y + 75.0,
        )
        .unwrap();
    for z in grid.2..=grid.3 {
        for x in grid.0..=grid.1 {
            core.heightmap.set_height(x, z, 4000.0);
        }
    }
    assert!(
        check(&core).is_err(),
        "cached buildability must not survive a local terrain edit"
    );
    let before = core.allocator.buildings.len();
    assert!(
        core.allocator
            .execute_demand_spawn_action(
                &DemandSpawnAction {
                    parcel_id: LandId::from_raw(7),
                    asset_id: "fixture:building.residential.family_single_house".into()
                },
                &mut core.zoning,
                &core.region_graph,
                &core.transit_network.roadbed,
                &core.heightmap,
                core.demand.runtime_catalog(),
                core.demand.runtime_tuning()
            )
            .is_err(),
        "a stale queued action must revalidate before insertion"
    );
    assert_eq!(core.allocator.buildings.len(), before);
    assert!(core.zoning.parcel_by_raw_id(7).unwrap().is_available());
    core.allocator.registry.clear();
    let solves = core.allocator.site_feasibility_solve_count();
    assert!(
        check(&core).is_err(),
        "missing assets cannot bypass the common terrain rule"
    );
    for profile in core.zoning.profiles.profiles() {
        assert_eq!(
            core.allocator.zoning_site_feasibility(
                &geometry,
                profile.runtime_id,
                &core.zoning,
                &core.region_graph,
                environment(&core)
            ),
            check(&core),
            "profile {}",
            profile.id
        );
    }
    assert_eq!(
        core.allocator.site_feasibility_solve_count(),
        solves,
        "profiles and asset removal reuse one terrain verdict"
    );
    assert!(
        core.allocator
            .zoning_site_feasibility(
                &geometry,
                0,
                &core.zoning,
                &core.region_graph,
                environment(&core)
            )
            .is_ok(),
        "unzoning must remain possible"
    );
}

// `TERRAIN-82`'s timing row (level R, run release and ignored): the hourly lot scan over the
// hillside's sixteen lots, uncached (every candidate's support solved afresh, the road rule's
// seams among its reads) and cached, and the uncached solve per candidate.
#[test]
#[ignore = "timing; run release: cargo test --release --lib -- --ignored hillside_lot_scan_timing"]
fn hillside_lot_scan_timing() {
    let mut core = fixture();
    let scan = |core: &SimCore| {
        core.allocator.collect_demand_spawn_candidates_by_use(
            &core.zoning,
            &core.region_graph,
            core.demand.runtime_catalog(),
            &[],
            environment(core),
        )
    };
    let median = |mut samples: Vec<f64>| {
        samples.sort_by(f64::total_cmp);
        samples[samples.len() / 2]
    };
    let (mut uncached, mut cached, mut solves) = (Vec::new(), Vec::new(), 0);
    for _ in 0..40 {
        core.allocator.clear();
        let before = core.allocator.site_feasibility_solve_count();
        let start = std::time::Instant::now();
        std::hint::black_box(scan(&core));
        uncached.push(start.elapsed().as_secs_f64() * 1e6);
        solves = core.allocator.site_feasibility_solve_count() - before;
        let start = std::time::Instant::now();
        std::hint::black_box(scan(&core));
        cached.push(start.elapsed().as_secs_f64() * 1e6);
    }
    let uncached = median(uncached);
    eprintln!(
        "TERRAIN82_LOT_SCAN solves={solves} lot_scan_uncached_us={uncached:.1} \
         lot_scan_cached_us={:.1} solve_us={:.1}",
        median(cached),
        uncached / solves.max(1) as f64
    );
}

// `TERRAIN-83`'s timing row (run release and ignored): the hillside's lots with every second
// legal one built, so each free lot's solve reads standing neighbours. The hourly lot scan
// uncached (a cloned allocator starts with an empty cache), cached, and revalidating after the
// building revision moved with no site near them changed (what a placement elsewhere in the city
// costs every cached lot: its neighbour inputs compared again), and the uncached solve per
// candidate. `resolves` counts the revalidating scan's solves (none expected).
#[test]
#[ignore = "timing; run release: cargo test --release --lib -- --ignored hillside_neighbour_scan_timing"]
fn hillside_neighbour_scan_timing() {
    let mut core = fixture();
    let scan = |core: &SimCore| {
        core.allocator.collect_demand_spawn_candidates_by_use(
            &core.zoning,
            &core.region_graph,
            core.demand.runtime_catalog(),
            &[],
            environment(core),
        )
    };
    let actions: Vec<_> = scan(&core)
        .residential
        .iter()
        .map(|c| c.action.clone())
        .collect();
    let mut parcels = std::collections::BTreeSet::new();
    let mut built = 0;
    for action in actions.iter().filter(|a| parcels.insert(a.parcel_id)).step_by(2) {
        let placed = core.allocator.execute_demand_spawn_action(
            action,
            &mut core.zoning,
            &core.region_graph,
            &core.transit_network.roadbed,
            &core.heightmap,
            core.demand.runtime_catalog(),
            core.demand.runtime_tuning(),
        );
        built += usize::from(placed.is_ok());
    }
    core.rebuild_building_entrances_internal();
    core.prepare_site_queries();
    core.publish_pending_building_site_changes();
    let median = |mut samples: Vec<f64>| {
        samples.sort_by(f64::total_cmp);
        samples[samples.len() / 2]
    };
    let (mut uncached, mut cached, mut revalidate) = (Vec::new(), Vec::new(), Vec::new());
    let (mut solves, mut resolves) = (0, 0);
    for _ in 0..40 {
        core.allocator = core.allocator.clone();
        let before = core.allocator.site_feasibility_solve_count();
        let start = std::time::Instant::now();
        std::hint::black_box(scan(&core));
        uncached.push(start.elapsed().as_secs_f64() * 1e6);
        solves = core.allocator.site_feasibility_solve_count() - before;
        let start = std::time::Instant::now();
        std::hint::black_box(scan(&core));
        cached.push(start.elapsed().as_secs_f64() * 1e6);
        core.allocator.bump_building_ref_revision();
        let before = core.allocator.site_feasibility_solve_count();
        let start = std::time::Instant::now();
        std::hint::black_box(scan(&core));
        revalidate.push(start.elapsed().as_secs_f64() * 1e6);
        resolves = core.allocator.site_feasibility_solve_count() - before;
    }
    let uncached = median(uncached);
    eprintln!(
        "TERRAIN83_NEIGHBOUR_SCAN buildings={built} solves={solves} resolves={resolves} \
         scan_uncached_us={uncached:.1} scan_cached_us={:.1} scan_revalidate_us={:.1} \
         solve_us={:.1}",
        median(cached),
        median(revalidate),
        uncached / solves.max(1) as f64
    );
}
