// SPDX-License-Identifier: GPL-3.0-or-later

//! The street-level stills of the ramp (`TERRAIN-78` round R3): saves of Kuopio houses beside a
//! street, one a scene, for the rendered comparison of the build before the ramp with the build
//! that has it. Each scene also reports the drawn ground's worst departure from the ramps' line,
//! with the ramps and with them taken away (the ground before `TERRAIN-78`).

use super::ramp_edits::pad_edge;
use super::ramps::{slope, straight, street_on, worst_departure};
use super::*;
use crate::nodes::simulation_node::vegetation_api::publish_yards;
use crate::simulation::buildings::allocator::SiteRamps;
use crate::simulation::buildings::allocator::BuildingSiteEnvironment;
use crate::simulation::zoning::cells::CellSelectionShape;

// House 1's lod0 bounds as Godot's import measures them (`write_the_yard_still_save`).
const HOUSE_BOUNDS: [[f32; 3]; 2] = [[-5.35, 0.0, -7.04], [5.35, 9.56, 7.04]];

// Registers the asset folder `assets/<id>` in pack `kuopio` with house 1's imported bounds.
fn register_house(core: &mut SimCore, assets: &std::path::Path, id: &str) -> String {
    let dir = assets.join(id);
    let text = std::fs::read_to_string(dir.join("asset.toml")).unwrap();
    let mut manifest = AssetManifest::from_str(&text).unwrap();
    manifest.mesh_parts[0].imported_bounds = Some(HOUSE_BOUNDS);
    let qualified = manifest.qualified_id("kuopio");
    core.allocator
        .registry
        .register("kuopio", manifest, dir.to_string_lossy().into_owned());
    qualified
}

// Houses of `asset` on edge 0 at `(side, t)`; a refused place is reported and skipped.
fn place(core: &mut SimCore, asset: &str, at: &[(f32, f32)]) -> Vec<usize> {
    let mut placed = Vec::new();
    for &(side, t) in at {
        match place_yard_at(core, 0, side, t, asset) {
            Ok(b) => placed.push(b),
            Err(error) => eprintln!("R3_STILL no house at {side} {t}: {error:?}"),
        }
    }
    placed
}

// The corner scene: a T across an 8 % slope, the side street from the south climbing it, the
// corner asset grown on the two corner lots by demand (as round R2's bar 4).
fn corner_scene(assets: &std::path::Path) -> (SimCore, Vec<usize>) {
    let mut core = test_core();
    core.benchmark_mode = false;
    core.treasury.balance = 1.0e9;
    core.create_blank_world_internal(512.0, 512.0, 8.0, 0.0)
        .expect("blank world");
    slope(&mut core, Vector2::new(0.0, 1.0), 20.48);
    register_house(&mut core, assets, "building.residential.house_1_level_2_r3corner");
    for ends in [
        [Vector2::new(-150.0, 0.0), Vector2::new(150.0, 0.0)],
        [Vector2::new(0.0, -70.0), Vector2::new(0.0, 0.0)],
    ] {
        let points: Vec<_> = ends
            .iter()
            .map(|&p| Vector3::new(p.x, core.get_world_surface_height_internal(p), p.y))
            .collect();
        crate::nodes::sim::core::tests::graded_stage::commit(&mut core, &points, None);
        core.adopt_pending_cell_lots();
    }
    let cell_m = f64::from(core.config.zone_cell_m);
    let path = [
        glam::DVec2::new(-60.0, -(5.0 + cell_m)),
        glam::DVec2::new(60.0, -(5.0 + cell_m)),
    ];
    let brush = CellSelectionShape::Brush {
        radius_m: 0.6 * cell_m,
    };
    let selection = core.preview_cell_selection_internal(brush, &path);
    assert!(core.apply_cell_selection_internal(&selection, 1));
    core.prepare_cell_lots_internal();
    let candidates = core.allocator.collect_demand_spawn_candidates_by_use(
        &core.zoning,
        &core.region_graph,
        core.demand.runtime_catalog(),
        &[],
        BuildingSiteEnvironment {
            road_surface: &core.transit_network.roadbed,
            terrain: &core.heightmap,
            parcels: None,
        },
    );
    eprintln!(
        "R3_STILL corner: {} residential candidates",
        candidates.residential.len()
    );
    let mut grown = Vec::new();
    for candidate in &candidates.residential {
        match core.allocator.execute_demand_spawn_action(
            &candidate.action,
            &mut core.zoning,
            &core.region_graph,
            &core.transit_network.roadbed,
            &core.heightmap,
            core.demand.runtime_catalog(),
            core.demand.runtime_tuning(),
        ) {
            Ok(index) => grown.push(index),
            Err(error) => eprintln!("R3_STILL corner refused {:?}: {error:?}", candidate.action),
        }
    }
    core.rebuild_building_entrances_internal();
    core.prepare_site_queries();
    core.publish_pending_building_site_changes();
    (core, grown)
}

// One scene's city and its houses.
fn scene(name: &str, assets: &std::path::Path) -> (SimCore, Vec<usize>) {
    let house = "building.residential.house_1_level_2";
    let across = Vector2::new(0.0, 1.0);
    let both = [(1.0, 0.35), (1.0, 0.65), (-1.0, 0.42), (-1.0, 0.58)];
    let (mut core, asset, at): (SimCore, &str, &[(f32, f32)]) = match name {
        "flat" => (
            street_on(|_| {}, &straight(0.0)),
            house,
            &[(1.0, 0.35), (1.0, 0.5), (1.0, 0.65)],
        ),
        "across" => (street_on(|c| slope(c, across, 25.6), &straight(0.0)), house, &both),
        "climb" => (
            street_on(|c| slope(c, Vector2::new(1.0, 0.0), 20.48), &straight(0.0)),
            house,
            &both,
        ),
        "skew" => (street_on(|_| {}, &straight(5.2)), house, &both),
        "landing" => (
            street_on(|c| slope(c, across, 51.2), &straight(0.0)),
            "building.residential.house_1_level_2_r3landing",
            &both,
        ),
        "corner" => return corner_scene(assets),
        _ => panic!("unknown scene {name}"),
    };
    let asset = register_house(&mut core, assets, asset);
    let houses = place(&mut core, &asset, at);
    (core, houses)
}

// The rendered stills' streets (`TERRAIN-78` round R3). `METRUM_R3_ASSETS` names a copy of the
// kuopio pack's `assets` folder holding house 1 and its `_r3landing` (entrance landing in the
// front strip, no drive) and `_r3corner` (20 m lot, side street on the right) variants;
// `METRUM_R3_OUT` the output folder, `METRUM_R3_SCENES` a comma list of scenes (default all):
// `flat` (three houses on one side), `across` (10 % across, both sides), `climb` (climbing 8 %),
// `skew` (5.2 degrees off the lattice), `landing` (20 % across, as analysis F4's item 3, the
// landing houses) and `corner` (a T across 8 %, corner houses). Writes `<scene>.sqlite` and
// `<scene>.json`: each house's pad centre and its ramps' middle rulings, and the scene's
// departures. The asset variants are the round's local copies, not shipped assets: a save loads
// only with a pack holding them.
#[test]
#[ignore = "manual fixture for the ramp's rendered stills; requires METRUM_R3_ASSETS and METRUM_R3_OUT"]
fn write_the_ramp_still_saves() {
    let var = |name| std::env::var(name).unwrap_or_else(|_| panic!("{name} is required"));
    let (assets, out) = (var("METRUM_R3_ASSETS"), var("METRUM_R3_OUT"));
    let (assets, out) = (std::path::Path::new(&assets), std::path::Path::new(&out));
    std::fs::create_dir_all(out).unwrap();
    let scenes = std::env::var("METRUM_R3_SCENES")
        .unwrap_or_else(|_| "flat,across,climb,skew,landing,corner".to_owned());
    for name in scenes.split(',') {
        let (mut core, houses) = scene(name, assets);
        assert!(!houses.is_empty(), "{name}: no house placed");
        for &building in &houses {
            core.complete_construction_site(building);
        }
        publish_yards(&mut core);
        core.prepare_site_queries();
        core.publish_pending_building_site_changes();
        core.build_snapshot();
        let cars = core.parking.fill_test_fleet();
        core.save_game_settled_at(out.join(format!("{name}.sqlite")).to_str().unwrap(), None, 0)
            .expect("the still street saves");
        let rows: Vec<_> = houses
            .iter()
            .map(|&b| {
                let site = &core.allocator.building_sites[b];
                let pad = site.footprint_world.iter().copied().sum::<Vector2>()
                    / site.footprint_world.len() as f32;
                let ramps: Vec<_> = site
                    .ramps
                    .iter()
                    .map(|ramp| {
                        let r = ramp.rulings[ramp.rulings.len() / 2];
                        let mid = (ramp.rulings[0].pad + ramp.rulings[ramp.rulings.len() - 1].pad)
                            * 0.5;
                        serde_json::json!({ "facing": [ramp.facing.x, ramp.facing.y],
                            "pad": [r.pad.x, r.pad.y], "road": [r.road.x, r.road.y],
                            "mid": [mid.x, mid.y], "road_height": r.road_height_m,
                            "rulings": ramp.rulings.len() })
                    })
                    .collect();
                serde_json::json!({ "pad": [pad.x, pad.y], "support": site.support_height_m,
                    "ramps": ramps })
            })
            .collect();
        let ramps: Vec<SiteRamps> = houses
            .iter()
            .map(|&h| core.allocator.building_sites[h].ramps.clone())
            .collect();
        let with = worst_departure(&core, &houses, &ramps);
        // Round R1's bar 1 inside the ramps (cells with every corner in a ramp), asserted; the
        // cells a pad's edge crosses reported with the grade there (analysis F4's item 3).
        let cells = pad_edge(&core, &houses);
        assert!(cells.inner <= 0.01, "{name}: inner cells {cells:?}");
        for &h in &houses {
            core.allocator.building_sites[h].ramps = SiteRamps::default();
        }
        core.allocator.reindex_site_clients();
        core.record_graded_reset();
        let without = worst_departure(&core, &houses, &ramps);
        eprintln!(
            "R3_STILL {name}: {} houses, {} ramps, {cars} cars; worst departure from the ramp \
             line {:.1} mm with the ramps, {:.1} mm without; inside the ramps {:.2} mm ({} \
             samples), in the pad edge's cells {:.2} mm at {:.1} % ({} samples), ramps to {:.1} %",
            houses.len(),
            ramps.iter().map(|r| r.iter().count()).sum::<usize>(),
            with * 1e3,
            without * 1e3,
            cells.inner * 1e3,
            cells.inner_samples,
            cells.edge * 1e3,
            cells.edge_grade * 100.0,
            cells.edge_samples,
            cells.steepest * 100.0
        );
        std::fs::write(
            out.join(format!("{name}.json")),
            serde_json::json!({ "houses": rows, "departure_with_m": with,
                "departure_without_m": without, "inner_m": cells.inner, "edge_m": cells.edge,
                "edge_grade": cells.edge_grade, "steepest": cells.steepest })
            .to_string(),
        )
        .unwrap();
    }
}
