// SPDX-License-Identifier: GPL-3.0-or-later

//! Yards under a gameplay stroke (`TERRAIN-74`): the brush reshapes a lot's yard up to its
//! building's pad and the street, and what stands in the yard (its hedge, a parked car, the
//! paving) stands on the new ground after release, undo and redo; untouched buildings keep
//! their bits.

use super::*;
use crate::nodes::sim::editing::TerrainBrushMode;
use crate::nodes::simulation_node::vegetation_api::{CANOPY_SALT, publish_yards, scatter_layer};
use crate::simulation::parking::{Bay, PlaceSource};

// House 1's 20 x 30 m lot: the fixture's house and entrance, a front walk to the street, a lawn
// round the rest, hedged on every side.
pub(super) fn register_lawn_yard(core: &mut SimCore) -> String {
    let mut manifest: AssetManifest = toml::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../benchmarks/fixtures/kuopio-terrain/building-site.toml"
    )))
    .unwrap();
    manifest.asset_id = "building.residential.lawn_yard".to_owned();
    manifest.mesh_parts[0].imported_bounds = Some([[-0.75, 0.0, -0.75], [0.75, 1.0, 0.75]]);
    manifest.site_surfaces[0].vertices =
        vec![[-1.5, -15.0], [1.5, -15.0], [1.5, -3.5], [-1.5, -3.5]];
    let building = manifest.building.as_mut().unwrap();
    building.lot_depth_cells = 3;
    building.yard_hedge = Some(crate::assets::asset::YardHedge {
        hedge: crate::assets::asset::YardHedgeKind::Medium,
        edges: crate::assets::asset::LotEdge::ALL.to_vec(),
    });
    let id = format!("test:{}", manifest.asset_id);
    core.allocator
        .registry
        .register("test", manifest, String::new());
    id
}

pub(super) fn pad_centre(site: &crate::simulation::buildings::allocator::BuildingSiteClient) -> Vector2 {
    site.footprint_world.iter().copied().sum::<Vector2>() / site.footprint_world.len() as f32
}

struct Yards {
    core: SimCore,
    // The lot the strokes reshape, and one across the street they never reach.
    touched: usize,
    untouched: usize,
    // A point of the touched lot's back lawn, clear of its pad.
    lawn: Vector2,
}

// With `cells` the lots are cell lots (`place_yard_on_cell_lot`): the test left on the cell path
// in round p12-P1-1, until round Z1; else the houses stand at their stations on parcels.
fn yards(cells: bool) -> Yards {
    let (_, strokes, _) = road_reference_probe::reference_fixtures().swap_remove(0);
    let mut core = road_edit_order::committed(&strokes, &[0], true);
    let asset = register_lawn_yard(&mut core);
    let place = |core: &mut SimCore, side| {
        if cells {
            place_yard_on_cell_lot(core, 0, side, 0.5, &asset).map_err(|e| format!("{e:?}"))
        } else {
            place_yard(core, 0, side, &asset)
        }
    };
    let touched = place(&mut core, 1.0).expect("touched lawn yard");
    let untouched = place(&mut core, -1.0).expect("untouched lawn yard");
    publish_yards(&mut core);
    core.prepare_site_queries();
    let site = &core.allocator.building_sites[touched];
    let centre = site.lot_footprint_world.iter().copied().sum::<Vector2>() * 0.25;
    // The lot's back half lies away from the street, which runs along x through the origin.
    let back = Vector2::new(0.0, centre.y.signum());
    let lawn = centre + back * 11.0;
    assert!(
        !core.allocator.any_site_pad_at(lawn),
        "the back lawn is free"
    );
    Yards {
        core,
        touched,
        untouched,
        lawn,
    }
}

// The hedge modules of `building`'s lot, in export order: position and drawn height.
pub(super) fn hedge_modules(core: &SimCore, building: usize) -> Vec<(Vector2, f32)> {
    let site = &core.allocator.building_sites[building];
    let (min_x, min_z, max_x, max_z) = site.lot_bounds();
    let origin = Vector2::new(min_x, min_z).floor() - Vector2::splat(2.0);
    let span = (max_x - min_x).max(max_z - min_z).ceil() + 4.0;
    let packed = scatter_layer(
        core,
        origin,
        span,
        core.vegetation.canopy_cell_m,
        CANOPY_SALT,
        true,
    );
    packed
        .as_chunks::<6>()
        .0
        .iter()
        // The three hedge modules' pins (13 to 15, `brush::hedge_index`), not the flowers and
        // garden plants after them (`PARCEL-54`): a garden's apple tree roots 0.25 m deep as a
        // tree does (`plant_sink`) and is no module of the hedge.
        .filter(|plant| plant[5] as u32 & 3 == 2 && (13..=15).contains(&(plant[5] as u32 >> 2)))
        .map(|plant| (Vector2::new(plant[0], plant[2]), plant[1]))
        .filter(|&(pos, _)| {
            (min_x - 1.0..=max_x + 1.0).contains(&pos.x)
                && (min_z - 1.0..=max_z + 1.0).contains(&pos.y)
        })
        .collect()
}

// Every module stands 0.05 m into the lawn under it, and the car on the visible ground, as a
// fresh solve puts it. Returns the modules' heights and the car's.
fn assert_standing(core: &mut SimCore, building: usize, bay: Vector2, stage: &str) -> (Vec<f32>, f32) {
    core.prepare_site_queries();
    let modules = hedge_modules(core, building);
    assert!(modules.len() > 40, "{stage}: modules {}", modules.len());
    for &(pos, y) in &modules {
        let lawn = core.get_world_surface_height_internal(pos);
        assert!(
            (y + 0.05 - lawn).abs() < 0.001,
            "{stage}: module at {pos:?} y={y} lawn={lawn}"
        );
    }
    core.build_snapshot();
    // The car on the test's own bay: a house on a parcel has its recipe's places too, whose cars
    // are published as well (`PARCEL-12` round M1).
    let poses: Vec<_> = (core.parking.published_poses().into_iter())
        .filter(|(_, _, position, _, _)| [position[0], position[2]] == [bay.x, bay.y])
        .collect();
    assert_eq!(poses.len(), 1, "{stage}");
    let (model, source, position, heading, pose) = poses[0];
    let fresh = core.parked_ground_pose(model, source, position, heading);
    assert_eq!(
        pose.map(f32::to_bits),
        fresh.map(f32::to_bits),
        "{stage}: the parked car's pose is stale"
    );
    (modules.into_iter().map(|(_, y)| y).collect(), pose[7])
}

// The untouched lot's products, bit for bit: its site, its hedge's drawn heights.
fn untouched_bits(core: &SimCore, building: usize) -> (String, Vec<u32>) {
    let site = &core.allocator.building_sites[building];
    (
        format!(
            "{:?}",
            (
                &site.footprint_world,
                site.support_height_m.to_bits(),
                &site.lot_footprint_world
            )
        ),
        hedge_modules(core, building)
            .into_iter()
            .map(|(_, y)| y.to_bits())
            .collect(),
    )
}

#[test]
fn a_gameplay_stroke_carries_the_yard_hedge_and_parked_car_with_the_ground() {
    for mode in [TerrainBrushMode::Raise, TerrainBrushMode::Lower] {
        let Yards {
            mut core,
            touched,
            untouched,
            lawn,
        } = yards(false);
        let y = core.get_world_surface_height_internal(lawn);
        core.parking.add_place(
            PlaceSource::Kerb {
                edge: u32::MAX,
                right: false,
            },
            Bay {
                identity: [1, 0],
                position: [lawn.x, y, lawn.y],
                path: [[lawn.x, lawn.y]; 4],
                heading: 0.0,
                width: 2.5,
                length: 5.0,
            },
        );
        core.parking.fill_test_fleet();
        let site = core.allocator.building_sites[touched].clone();
        let pad_point = pad_centre(&site);
        let pad_surface = core.get_world_surface_height_internal(pad_point).to_bits();
        let (hedge_before, car_before) = assert_standing(&mut core, touched, lawn, "before");
        let far = untouched_bits(&core, untouched);

        core.begin_game_terrain_stroke(mode, lawn, 20.0, 2.0, Vector3::ZERO, Vector3::ZERO);
        for _ in 0..30 {
            core.game_terrain_stroke_step(lawn, 1.0 / 30.0);
        }
        assert!(core.finish_game_terrain_stroke());
        let (hedge_after, car_after) = assert_standing(&mut core, touched, lawn, "release");
        let sign = if matches!(mode, TerrainBrushMode::Raise) {
            1.0
        } else {
            -1.0
        };
        assert!(
            sign * (car_after - car_before) > 0.5,
            "the car moves: {car_before} {car_after}"
        );
        let moved = hedge_before
            .iter()
            .zip(&hedge_after)
            .filter(|(a, b)| sign * (*b - *a) > 0.05)
            .count();
        assert!(moved > 10, "the back hedge moves with the lawn: {moved}");
        // The building's pad is not ground: its site and drawn surface keep their bits.
        let after = &core.allocator.building_sites[touched];
        assert_eq!(
            after.support_height_m.to_bits(),
            site.support_height_m.to_bits()
        );
        assert_eq!(after.footprint_world, site.footprint_world);
        assert_eq!(
            core.get_world_surface_height_internal(pad_point).to_bits(),
            pad_surface
        );
        assert_eq!(untouched_bits(&core, untouched), far);

        assert!(core.undo_action_internal());
        let (hedge_undone, car_undone) = assert_standing(&mut core, touched, lawn, "undo");
        assert_eq!(car_undone.to_bits(), car_before.to_bits());
        assert_eq!(
            hedge_undone.iter().map(|y| y.to_bits()).collect::<Vec<_>>(),
            hedge_before.iter().map(|y| y.to_bits()).collect::<Vec<_>>()
        );
        assert!(core.redo_terrain_action_internal());
        let (hedge_redone, car_redone) = assert_standing(&mut core, touched, lawn, "redo");
        assert_eq!(car_redone.to_bits(), car_after.to_bits());
        assert_eq!(
            hedge_redone.iter().map(|y| y.to_bits()).collect::<Vec<_>>(),
            hedge_after.iter().map(|y| y.to_bits()).collect::<Vec<_>>()
        );
        assert_eq!(untouched_bits(&core, untouched), far);
    }
}

// One held Flatten pressed on a 20 m lot's lawn levels the lot itself: every free sample of the
// brush's inner disc inside the lot ends within 1 cm of the lawn's height at press, the
// building's pad and the street's beds keep their samples, and the pad its drawn surface.
// Before `TERRAIN-74` the pad's and the street's one-sample margins reserved the whole lot at
// 8 m cells, so the stroke levelled only the ground around it.
#[test]
fn a_held_flatten_levels_a_small_lot_up_to_its_pad_and_street() {
    let Yards {
        mut core,
        touched,
        lawn,
        ..
    } = yards(false);
    let site = core.allocator.building_sites[touched].clone();
    let support = site.support_height_m;
    let target = core.game_terrain_flatten_height_m(lawn);
    let (min_x, min_z, max_x, max_z) = site.lot_bounds();
    let in_lot = |p: Vector2| (min_x..=max_x).contains(&p.x) && (min_z..=max_z).contains(&p.y);
    let radius = 40.0;
    let inner = (radius + 0.5 * core.heightmap.cell_size_m()) * 0.6;
    let reserved = |core: &SimCore, kind: u8| -> Vec<(usize, usize, u32)> {
        let mask = &core.terrain_brush_protection;
        mask.samples
            .iter()
            .enumerate()
            .filter(|&(_, &k)| k & kind != 0)
            .map(|(k, _)| {
                let x = (mask.origin[0] + (k % mask.side) as i32) as usize;
                let z = (mask.origin[1] + (k / mask.side) as i32) as usize;
                (x, z, core.heightmap.get_height(x, z).to_bits())
            })
            .collect()
    };
    let lot_samples = |core: &SimCore| -> Vec<f32> {
        let mask = &core.terrain_brush_protection;
        let mut free = Vec::new();
        for (k, &kind) in mask.samples.iter().enumerate() {
            let x = (mask.origin[0] + (k % mask.side) as i32) as usize;
            let z = (mask.origin[1] + (k / mask.side) as i32) as usize;
            let (wx, wz) = core.heightmap.grid_to_world_coords(x, z);
            let at = Vector2::new(wx, wz);
            if kind == 0 && in_lot(at) && at.distance_to(lawn) <= inner {
                free.push(core.heightmap.get_height(x, z) - target);
            }
        }
        free
    };
    let status = core.game_terrain_brush_status(lawn, radius, false);
    assert_eq!(
        status & 3,
        3,
        "the footprint holds the pad and the street: {status}"
    );
    let before = lot_samples(&core);
    assert!(before.len() >= 3, "the lot has free samples: {before:?}");
    assert!(before.iter().any(|d| d.abs() > 0.05), "{before:?}");
    let pads = reserved(&core, 2);
    let beds = reserved(&core, 1);
    assert!(!pads.is_empty() && !beds.is_empty());
    let probes: Vec<_> = site
        .footprint_world
        .iter()
        .map(|&corner| corner.lerp(pad_centre(&site), 0.05))
        .chain([pad_centre(&site)])
        .map(|p| (p, core.get_world_surface_height_internal(p).to_bits()))
        .collect();
    let street = Vector2::new(lawn.x, 0.0);
    let street_top = core.transit_network.roadbed.height_at(street.x, street.y);
    assert!(street_top.is_some());

    core.begin_game_terrain_stroke(
        TerrainBrushMode::Flatten,
        lawn,
        radius,
        1.0,
        Vector3::ZERO,
        Vector3::ZERO,
    );
    for _ in 0..60 {
        core.game_terrain_stroke_step(lawn, 1.0 / 60.0);
    }
    assert!(core.finish_game_terrain_stroke());
    core.game_terrain_brush_status(lawn, radius, false);
    let after = lot_samples(&core);
    assert_eq!(after.len(), before.len());
    assert!(after.iter().all(|d| d.abs() < 0.01), "{after:?}");
    assert_eq!(reserved(&core, 2), pads, "the pad's samples");
    assert_eq!(reserved(&core, 1), beds, "the street's samples");
    core.prepare_site_queries();
    for (p, bits) in probes {
        assert_eq!(
            core.get_world_surface_height_internal(p).to_bits(),
            bits,
            "pad at {p:?}"
        );
    }
    assert_eq!(
        core.transit_network.roadbed.height_at(street.x, street.y),
        street_top
    );
    let after = &core.allocator.building_sites[touched];
    assert_eq!(after.support_height_m.to_bits(), support.to_bits());
}

// During a stroke beside a lot the renderer draws the live base under the pre-stroke graded
// delta, and the graded cells' pad vertices take away the stroke's exported live change
// (`TERRAIN-74`), so the drawn pad keeps its height until release while the lawn beside it, and
// what stands there, follow the live ground. Without the change, a one-second Strong Raise beside
// the lot moved the drawn pad by up to 6.8 m (686 of 738 probe points over 5 cm).
#[test]
fn a_strokes_live_change_holds_the_drawn_pad_and_carries_the_lawn() {
    let Yards {
        mut core,
        touched,
        lawn,
        ..
    } = yards(false);
    let site = core.allocator.building_sites[touched].clone();
    let (min_x, min_z, max_x, max_z) = site.bounds();
    let mut pad = Vec::new();
    for j in 0..=((max_z - min_z) * 2.0) as i32 {
        for i in 0..=((max_x - min_x) * 2.0) as i32 {
            let p = Vector2::new(min_x + i as f32 * 0.5, min_z + j as f32 * 0.5);
            if crate::simulation::buildings::allocator::site_footprint_contains(
                &site.footprint_world,
                p,
            ) {
                pad.push((p, core.get_height_at_internal(p)));
            }
        }
    }
    assert!(pad.len() > 100);
    let lawn_before = core.get_height_at_internal(lawn);
    let far = Vector2::new(lawn.x + 300.0, lawn.y);
    let far_before = core.get_height_at_internal(far);
    core.begin_game_terrain_stroke(
        TerrainBrushMode::Raise,
        lawn,
        20.0,
        2.0,
        Vector3::ZERO,
        Vector3::ZERO,
    );
    assert!(core.game_terrain_stroke_change().is_none(), "nothing changed yet");
    for _ in 0..30 {
        core.game_terrain_stroke_step(lawn, 1.0 / 30.0);
    }
    // The change as the shader reads it: bilinear over the samples, zero off the rectangle.
    let change = core.game_terrain_stroke_change().expect("a live change");
    let (origin, cell, size) = (change.origin, change.cell_m, change.size);
    let samples = change.samples.to_vec();
    assert_eq!(samples.len(), size[0] * size[1]);
    let border = (0..size[0])
        .flat_map(|i| [i, (size[1] - 1) * size[0] + i])
        .chain((0..size[1]).flat_map(|j| [j * size[0], j * size[0] + size[0] - 1]));
    assert!(
        border.clone().all(|k| samples[k] == 0.0),
        "a sample of zeros rings the change"
    );
    let change_at = |p: Vector2| {
        let s = ((p.x - origin[0]) / cell, (p.y - origin[1]) / cell);
        let last = ((size[0] - 1) as f32, (size[1] - 1) as f32);
        if s.0 < 0.0 || s.1 < 0.0 || s.0 > last.0 || s.1 > last.1 {
            return 0.0;
        }
        let t0 = (
            (s.0.floor() as usize).min(size[0] - 2),
            (s.1.floor() as usize).min(size[1] - 2),
        );
        let f = (s.0 - t0.0 as f32, s.1 - t0.1 as f32);
        let h = |i: usize, j: usize| samples[j * size[0] + i];
        let row = |j| h(t0.0, j) * (1.0 - f.0) + h(t0.0 + 1, j) * f.0;
        row(t0.1) * (1.0 - f.1) + row(t0.1 + 1) * f.1
    };
    let worst = pad
        .iter()
        .map(|&(p, before)| (core.get_height_at_internal(p) - change_at(p) - before).abs())
        .fold(0.0f32, f32::max);
    assert!(worst < 1e-3, "the drawn pad moved by {worst} m");
    let moved = pad
        .iter()
        .filter(|&&(p, before)| (core.get_height_at_internal(p) - before).abs() > 0.05)
        .count();
    assert!(moved > 100, "the live base under the pad moved: {moved}");
    // The lawn's items add the change at their origin and stand on the live ground.
    let live = core.get_height_at_internal(lawn);
    assert!(live - lawn_before > 1.0, "the stroke raised the lawn");
    assert!(
        (lawn_before + change_at(lawn) - live).abs() < 1e-3,
        "the lawn's change is the live rise"
    );
    assert_eq!(change_at(far), 0.0);
    assert_eq!(core.get_height_at_internal(far).to_bits(), far_before.to_bits());
    assert!(core.finish_game_terrain_stroke());
    assert!(core.game_terrain_stroke_change().is_none(), "released");
}

// What follows a held stroke's live change on screen (`TERRAIN-74`): a lot bay's car and bay
// paint on the lawn do, a kerb bay's car and a line on the pad do not.
#[test]
fn lawn_cars_and_paint_follow_a_stroke_and_pad_and_kerb_ones_hold() {
    let Yards {
        core,
        touched,
        lawn,
        ..
    } = yards(false);
    let pad = pad_centre(&core.allocator.building_sites[touched]);
    let lot = PlaceSource::Building {
        building: 0,
        anchor: 0,
    };
    let kerb = PlaceSource::Kerb {
        edge: 0,
        right: false,
    };
    let at = |p: Vector2| [p.x, 0.0, p.y];
    assert!(core.parked_follows_stroke(lot, at(lawn)));
    assert!(!core.parked_follows_stroke(lot, at(pad)));
    assert!(!core.parked_follows_stroke(kerb, at(lawn)));
    let line = |p: Vector2| [2.0, 0.0, 0.0, p.x, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.1, p.y];
    let mut rows: Vec<f32> = [line(lawn), line(pad)].concat();
    core.mark_paint_on_pads(&mut rows);
    assert_eq!(&rows[..12], &line(lawn)[..], "the lawn's line keeps a unit normal");
    assert_eq!(rows[12 + 5], 2.0, "the pad's line is marked");
}

// A save after a stroke over a yard loads to the same ground, sites and hedge heights, and so
// does a save of the loaded game (`TERRAIN-74`).
#[test]
fn a_reshaped_yard_round_trips_through_a_save() {
    let Yards {
        mut core,
        touched,
        lawn,
        ..
    } = yards(false);
    core.begin_game_terrain_stroke(
        TerrainBrushMode::Raise,
        lawn,
        20.0,
        2.0,
        Vector3::ZERO,
        Vector3::ZERO,
    );
    for _ in 0..30 {
        core.game_terrain_stroke_step(lawn, 1.0 / 30.0);
    }
    assert!(core.finish_game_terrain_stroke());
    core.prepare_site_queries();
    let products = |core: &SimCore| {
        let sites: Vec<_> = core
            .allocator
            .building_sites
            .iter()
            .map(|site| {
                format!(
                    "{:?} {}",
                    site.footprint_world,
                    site.support_height_m.to_bits()
                )
            })
            .collect();
        let hedge: Vec<_> = hedge_modules(core, touched)
            .into_iter()
            .map(|(p, y)| [p.x, y, p.y].map(f32::to_bits))
            .collect();
        let source: Vec<_> = core
            .heightmap
            .clone_source_dense()
            .iter()
            .map(|h| h.to_bits())
            .collect();
        (sites, hedge, source)
    };
    let before = products(&core);
    let path = temp_save_path("reshaped_yard");
    let again = temp_save_path("reshaped_yard_again");
    core.save_game_settled(path.to_str().unwrap(), None)
        .unwrap();
    core.load_game_internal(path.to_str().unwrap()).unwrap();
    core.precompute_road_mesh_data();
    core.prepare_site_queries();
    assert_eq!(products(&core), before);
    core.save_game_settled(again.to_str().unwrap(), None)
        .unwrap();
    core.load_game_internal(again.to_str().unwrap()).unwrap();
    core.precompute_road_mesh_data();
    core.prepare_site_queries();
    assert_eq!(products(&core), before);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&again);
}

// The rendered stills' street (`TERRAIN-74` round TB3): the reference street with Kuopio houses
// (the asset folder `METRUM_TB3_HOUSE`, registered in pack `kuopio`) on both sides, their yards
// planted and a car on every place. Writes `yards.sqlite` and `yards.json` (each house's lot
// centre, pad centre and back lawn point) into `METRUM_TB3_OUT`. With `METRUM_TB3_ACROSS=1` the
// ground slopes 10 % across the street instead (`TERRAIN-75` round Y2), rising to +z: the lots
// on +z climb from the street, those on -z fall away from it.
#[test]
#[ignore = "manual fixture for rendered yard stills; requires METRUM_TB3_HOUSE and METRUM_TB3_OUT"]
fn write_the_yard_still_save() {
    let var = |name| std::env::var(name).unwrap_or_else(|_| panic!("{name} is required"));
    let (house, out) = (var("METRUM_TB3_HOUSE"), var("METRUM_TB3_OUT"));
    let (_, strokes, _) = road_reference_probe::reference_fixtures().swap_remove(0);
    let mut core = if std::env::var("METRUM_TB3_ACROSS").is_ok_and(|v| v == "1") {
        road_edit_order::committed_with(512.0, &strokes, &[0], |core| {
            core.slope_terrain_internal(
                Vector2::ZERO,
                256.0,
                Vector2::new(0.0, -128.0),
                0.0,
                Vector2::new(0.0, 128.0),
                25.6,
                20.0,
            )
        })
    } else {
        road_edit_order::committed(&strokes, &[0], true)
    };
    core.treasury.balance = 10_000_000.0;
    let dir = std::path::Path::new(&house);
    let text = std::fs::read_to_string(dir.join("asset.toml")).unwrap();
    let mut manifest = AssetManifest::from_str(&text).unwrap();
    // The mesh's bounds as Godot's import measures them (house 1's lod0: 10.7 x 9.56 x 14.08 m);
    // without them the support footprint would be the whole lot.
    manifest.mesh_parts[0].imported_bounds = Some([[-5.35, 0.0, -7.04], [5.35, 9.56, 7.04]]);
    let id = manifest.qualified_id("kuopio");
    core.allocator
        .registry
        .register("kuopio", manifest, dir.to_string_lossy().into_owned());
    let mut houses = Vec::new();
    for (side, t) in [(1.0, 0.35), (1.0, 0.5), (1.0, 0.65), (-1.0, 0.42), (-1.0, 0.58)] {
        match place_yard_at(&mut core, 0, side, t, &id) {
            Ok(building) => houses.push(building),
            Err(error) => eprintln!("TB3_STILL no house at {side} {t}: {error:?}"),
        }
    }
    assert!(houses.len() >= 2, "houses placed: {}", houses.len());
    for &building in &houses {
        core.complete_construction_site(building);
    }
    publish_yards(&mut core);
    core.prepare_site_queries();
    core.publish_pending_building_site_changes();
    core.build_snapshot();
    eprintln!(
        "TB3_STILL places {:?} cars {} diagnostics {:?}",
        core.parking.counts(),
        core.parking.fill_test_fleet(),
        core.parking.diagnostics
    );
    let out = std::path::Path::new(&out);
    std::fs::create_dir_all(out).unwrap();
    core.save_game_settled_at(out.join("yards.sqlite").to_str().unwrap(), None, 0)
        .expect("the still street saves");
    let rows: Vec<_> = houses
        .iter()
        .map(|&b| {
            let site = &core.allocator.building_sites[b];
            let lot = site.lot_footprint_world.iter().copied().sum::<Vector2>() * 0.25;
            let pad = pad_centre(site);
            let back = lot + Vector2::new(0.0, lot.y.signum()) * 11.0;
            serde_json::json!({ "lot": [lot.x, lot.y], "pad": [pad.x, pad.y],
                "lawn": [back.x, back.y], "support": site.support_height_m })
        })
        .collect();
    std::fs::write(out.join("yards.json"), serde_json::json!({ "houses": rows }).to_string())
        .unwrap();
}
