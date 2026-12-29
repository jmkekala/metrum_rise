// SPDX-License-Identifier: GPL-3.0-or-later

//! Buildings follow their street (`TERRAIN-75`): with "Roads follow" on, a pad whose front road
//! follows the ground is free to the brush, and at release each building fronting a moved road
//! is re-seated by the placement height rule on the new road and ground, house and paved yard
//! as one level piece; undo restores the old heights bit for bit and redo repeats them.

use super::yards_fixtures::{hedge_modules, pad_centre, register_lawn_yard};
use super::*;
use crate::nodes::sim::editing::TerrainBrushMode;
use crate::nodes::simulation_node::vegetation_api::publish_yards;
use crate::simulation::buildings::allocator::{BuildingSiteEnvironment, site_footprint_contains};
use crate::simulation::parking::{Bay, PlaceSource};
use super::street_follow_fixtures::hold;

// One station of a lawn-yard house on parcels, as an edge parameter: its stroke's 31 m
// (`street_scene::station_width`).
const STATION_T: f32 = 31.0 / (2.0 * crate::nodes::sim::core::tests::road_edit_order_fixtures::ARM_M);

// The reference street (one edge along x through the origin) on ground shaped by `shape`, with
// lawn-yard houses (`register_lawn_yard`, or `asset` when given) on the `(side, t)` slots and
// "Roads follow" on. The houses stand at their stations on parcels.
fn street(
    shape: impl Fn(&mut SimCore),
    slots: &[(f32, f32)],
    asset: Option<fn(&mut SimCore) -> String>,
) -> (SimCore, Vec<usize>) {
    let (_, strokes, _) = crate::nodes::sim::core::tests::road_reference_probe_fixtures::reference_fixtures().swap_remove(0);
    let mut core = crate::nodes::sim::core::tests::road_edit_order_fixtures::committed_with(512.0, &strokes, &[0], shape);
    let asset = asset.unwrap_or(register_lawn_yard)(&mut core);
    let houses = slots
        .iter()
        .map(|&(side, t)| place_yard_at(&mut core, 0, side, t, &asset).expect("a house"))
        .collect();
    publish_yards(&mut core);
    core.rebuild_building_entrances_internal();
    core.prepare_site_queries();
    core.game_terrain_roads_follow = true;
    (core, houses)
}

// The reference harness's 2.5 % slope along the street.
fn along(core: &mut SimCore) {
    core.slope_terrain_internal(
        Vector2::ZERO,
        256.0,
        Vector2::new(-128.0, 0.0),
        0.0,
        Vector2::new(128.0, 0.0),
        6.4,
        20.0,
    );
}

// A 10 % slope across the street, rising to +z: lots on that side climb away from the street,
// lots on the other fall away from it.
fn across(core: &mut SimCore) {
    core.slope_terrain_internal(
        Vector2::ZERO,
        256.0,
        Vector2::new(0.0, -128.0),
        0.0,
        Vector2::new(0.0, 128.0),
        25.6,
        20.0,
    );
}

// What placement would choose for `building` on the roads and ground now.
fn fresh_height(core: &SimCore, building: usize) -> Option<f32> {
    core.allocator
        .reseated_support_height(
            building,
            core.config.zone_cell_m,
            &core.region_graph,
            BuildingSiteEnvironment {
                road_surface: &core.transit_network.roadbed,
                terrain: &core.heightmap,
                parcels: None,
            },
        )
        .map(|(height, _)| height)
}

fn connection_height(core: &SimCore, building: usize) -> f32 {
    core.allocator
        .support_connection_height(
            building,
            core.config.zone_cell_m,
            &core.region_graph,
            &core.transit_network.roadbed,
        )
        .expect("a street connection")
}

fn support(core: &SimCore, building: usize) -> f32 {
    core.allocator.building_sites[building].support_height_m
}

// A point 12 m before the centre of `building`'s lot. On a plot it lies before the lot's front
// line, on the street's ground, and Flatten pressed there takes the ground's height (round HF;
// on a cell lot it was a point of the paved front walk, at the floor height).
fn front_walk(core: &SimCore, building: usize) -> Vector2 {
    let lot = &core.allocator.building_sites[building].lot_footprint_world;
    let centre = lot.iter().copied().sum::<Vector2>() * 0.25;
    centre - Vector2::new(0.0, centre.y.signum()) * 12.0
}

// The street's profile, bit for bit.
fn street_bits(core: &SimCore) -> Vec<u32> {
    let edge = core.region_graph.edge(0);
    edge.geometry
        .iter()
        .chain(&edge.physical_geometry)
        .map(|p| p.y.to_bits())
        .collect()
}

// Every site, building height and source sample, bit for bit, with the street's profile.
fn products(core: &SimCore) -> (Vec<String>, Vec<u32>, Vec<u32>) {
    let sites = core
        .allocator
        .building_sites
        .iter()
        .zip(&core.allocator.buildings)
        .map(|(site, building)| {
            format!(
                "{:?} {} {} {:?}",
                site.footprint_world,
                site.support_height_m.to_bits(),
                building.support_height_m.to_bits(),
                site.lot_footprint_world
            )
        })
        .collect();
    let source = core
        .heightmap
        .clone_source_dense()
        .iter()
        .map(|h| h.to_bits())
        .collect();
    (sites, source, street_bits(core))
}

// Whether no pad edge crosses the `GL0` lattice cell (0.5 m) that holds `p`: its four lattice
// points stand in the pad, a convex hull.
fn cell_in_pad(pad: &[Vector2], p: Vector2) -> bool {
    const GL0_M: f32 = 0.5;
    let low = (p / GL0_M).floor() * GL0_M;
    [[0.0, 0.0], [GL0_M, 0.0], [0.0, GL0_M], [GL0_M, GL0_M]]
        .iter()
        .all(|&[x, z]| site_footprint_contains(pad, low + Vector2::new(x, z)))
}

// Each house's pad reads level at its support height: the drawn ground at its centre, its door
// and its corners pulled 5 % in. The drawn ground is the `GL0` lattice's: exact where the
// point's cell lies in the pad, and in a cell a pad edge crosses the interpolation of the pad
// and the 1:2 bank beside it (`docs/terrain.md`, "Sites, pads and paving": the pad's sides grade
// out like a road seam, whose edge sags by up to `GL0`'s 0.18 m across a cell). So a corner
// whose cell an edge crosses reads within that bound, and level at the first further 5 % whose
// cell lies in the pad. Round HF read 4.95 mm at 5 % in from the back corner of a plot with its
// drive on the left: the cell's lattice point 0.17 m outside the slanted back edge stands
// 0.08 m up the bank, at a weight of 0.06.
fn assert_pads_level(core: &mut SimCore, houses: &[usize], stage: &str) {
    core.prepare_site_queries();
    for &house in houses {
        let site = core.allocator.building_sites[house].clone();
        assert_eq!(
            site.support_height_m.to_bits(),
            core.allocator.buildings[house].support_height_m.to_bits(),
            "{stage}: house {house}'s instance stands at its site's height"
        );
        let door = core.allocator.entrances[house].door_pos;
        let (pad, centre) = (&site.footprint_world, pad_centre(&site));
        let off = |p| (core.get_world_surface_height_internal(p) - site.support_height_m).abs();
        for &corner in pad {
            let inwards = |step: usize| corner.lerp(centre, 0.05 * step as f32);
            let step = (1..10)
                .find(|&step| cell_in_pad(pad, inwards(step)))
                .expect("a lattice cell in the pad");
            assert!(
                off(inwards(1)) < 0.18,
                "{stage}: house {house}'s pad edge at {:?} is {} off its support",
                inwards(1),
                off(inwards(1))
            );
            assert!(
                off(inwards(step)) < 1e-3,
                "{stage}: house {house}'s pad at {:?} is {} off its support {}",
                inwards(step),
                off(inwards(step)),
                site.support_height_m
            );
        }
        for p in [centre, door] {
            assert!(
                off(p) < 1e-3,
                "{stage}: house {house}'s pad at {p:?} is {} off its support {}",
                off(p),
                site.support_height_m
            );
        }
    }
}

// What stands on and around the lots is on a fresh solve: hedge modules 0.05 m into the lawn,
// every parked car's pose, and the lot edges (kerb rows) equal to planning every lot again.
fn assert_fresh(core: &mut SimCore, houses: &[usize], stage: &str) {
    assert_pads_level(core, houses, stage);
    for &house in houses {
        let modules = hedge_modules(core, house);
        assert!(modules.len() > 40, "{stage}: modules {}", modules.len());
        for (pos, y) in modules {
            let lawn = core.get_world_surface_height_internal(pos);
            assert!(
                (y + 0.05 - lawn).abs() < 0.001,
                "{stage}: house {house}'s hedge at {pos:?} y={y} lawn={lawn}"
            );
        }
    }
    core.build_snapshot();
    let poses = core.parking.published_poses();
    for (model, source, position, heading, pose) in poses {
        let fresh = core.parked_ground_pose(model, source, position, heading);
        assert_eq!(
            pose.map(f32::to_bits),
            fresh.map(f32::to_bits),
            "{stage}: the car at {position:?} is stale"
        );
    }
    let drain = |core: &mut SimCore| {
        while core.lot_edges.has_dirty() {
            core.build_lot_edges();
        }
    };
    let bits = |core: &SimCore| -> Vec<((i32, i32), Vec<u32>)> {
        core.lot_edges
            .publication()
            .chunks
            .iter()
            .map(|(k, chunk)| (*k, chunk.rows().iter().map(|f| f.to_bits()).collect()))
            .collect()
    };
    drain(core);
    let incremental = bits(core);
    core.mark_all_lot_edges();
    drain(core);
    assert_eq!(incremental, bits(core), "{stage}: the kerb rows");
}

// A parked car on `building`'s pad and one on its back lawn, 1.5 m inside the lot's back line
// (kerb-sourced bays, as TB2's test places one), so the pad's and the lawn's cars are both
// checked.
fn park_on_lot(core: &mut SimCore, building: usize) {
    let site = core.allocator.building_sites[building].clone();
    let centre = site.lot_footprint_world.iter().copied().sum::<Vector2>() * 0.25;
    // The street runs along x: the lot's depth lies along z.
    let half_depth = (site.lot_footprint_world[0].y - centre.y).abs();
    let lawn = centre + Vector2::new(0.0, centre.y.signum()) * (half_depth - 1.5);
    assert!(!core.allocator.any_site_pad_at(lawn));
    for (k, p) in [pad_centre(&site), lawn].into_iter().enumerate() {
        let y = core.get_world_surface_height_internal(p);
        core.parking.add_place(
            PlaceSource::Kerb {
                edge: u32::MAX,
                right: false,
            },
            Bay {
                identity: [building as u64 + 1, k as u64],
                position: [p.x, y, p.y],
                path: [[p.x, p.y]; 4],
                heading: 0.0,
                width: 2.5,
                length: 5.0,
            },
        );
    }
    core.parking.fill_test_fleet();
}

// Four touching houses, a station apart.
fn four_houses() -> Vec<(f32, f32)> {
    (0..4).map(|i| (1.0, 0.5 + (i as f32 - 1.5) * STATION_T)).collect()
}

// A held Flatten with "Roads follow" pressed on a house's pad, at the house's own height, on the
// sloping street: the pads are free, the street follows, and each house stands as the placement
// height rule leaves it on the moved road (re-seated, kept by `TERRAIN-75` D3, or untouched;
// each stated below); every free sample of the inner disc is within 1 cm of the floor height;
// one undo restores terrain, street and sites bitwise, redo repeats them, and the yards' items
// are on a fresh solve throughout. On parcels since round HF (`PARCEL-12`).
#[test]
fn a_held_flatten_with_roads_follow_reseats_the_houses_on_a_sloping_street() {
    let (mut core, houses) = street(along, &four_houses(), None);
    park_on_lot(&mut core, houses[1]);
    // Pressed on the pad itself, where Flatten's target is the house's floor height.
    let at = pad_centre(&core.allocator.building_sites[houses[1]]);
    let radius = 40.0;
    let target = core.game_terrain_flatten_height_m(at);
    assert_eq!(target.to_bits(), support(&core, houses[1]).to_bits());
    // With Roads follow off the pads and the street are reserved; on, neither is.
    core.game_terrain_roads_follow = false;
    assert_eq!(core.game_terrain_brush_status(at, radius, false) & 3, 3);
    core.game_terrain_roads_follow = true;
    assert_eq!(core.game_terrain_brush_status(at, radius, false) & 3, 0);
    assert!(core.terrain_brush_protection.samples.iter().all(|&k| k & 2 == 0));
    assert_fresh(&mut core, &houses, "before");
    let before = products(&core);
    let heights: Vec<f32> = houses.iter().map(|&h| support(&core, h)).collect();
    let records = core.undo_stack.len();

    assert!(hold(&mut core, TerrainBrushMode::Flatten, at, radius, 1.0, 1.0));
    assert_eq!(core.game_terrain_rejection, None);
    assert_ne!(street_bits(&core), before.2, "the street followed");
    assert_eq!(core.undo_stack.len(), records + 3, "roads, buildings, terrain");
    let group = core.undo_stack.back().unwrap().group;
    assert!(core.undo_stack.iter().rev().take(3).all(|r| r.group == group));
    // The stations are 31 m apart: the disc holds the pressed house and its two neighbours,
    // and the last house stands outside it. Per house: its move, its height over its street
    // connection, and whether it stands at the height placement chooses now.
    let outcome: Vec<(f32, f32, bool)> = houses
        .iter()
        .zip(&heights)
        .map(|(&house, &old)| {
            let now = support(&core, house);
            let fresh = fresh_height(&core, house).map(f32::to_bits);
            (now - old, now - connection_height(&core, house), fresh == Some(now.to_bits()))
        })
        .collect();
    // House 0, in the disc's rim: the street rose under its drive and hardly under its walk,
    // and the walk's eased ramp caps the pad over its road edge (`BUILD-05`, 12 %;
    // `setback_support_band`). Re-seated at the placement height, the highest the cap allows:
    // 0.12 m up, 0.25 m under its drive's connection.
    let (moved, over, placed) = outcome[0];
    assert!(placed && moved > 0.1 && over < -0.01, "house 0: {:?}", outcome[0]);
    // House 1, pressed at its own height: it keeps it to the bit, and the street came to it.
    let (moved, over, placed) = outcome[1];
    assert!(placed && moved == 0.0 && over.abs() < 0.01, "house 1: {:?}", outcome[1]);
    // House 2: the street fell under its walk and not under its drive's far end, more than the
    // ramps' cap spans, so no height is allowed; its drives still join the street within 1:2, so
    // it keeps its own (`TERRAIN-94`): 0.31 m over its connection.
    let (moved, over, _) = outcome[2];
    assert_eq!(fresh_height(&core, houses[2]), None, "house 2 has no allowed height");
    assert!(moved == 0.0 && over > 0.01, "house 2: {:?}", outcome[2]);
    // House 3, outside the disc: untouched, at its connection.
    let (moved, over, placed) = outcome[3];
    assert!(placed && moved == 0.0 && over.abs() < 0.01, "house 3: {:?}", outcome[3]);
    // Every free sample of the inner disc reached the floor height.
    core.game_terrain_brush_status(at, radius, false);
    let inner = (radius + 0.5 * core.heightmap.cell_size_m()) * 0.6;
    let mask = &core.terrain_brush_protection;
    let mut free = 0;
    for (k, &kind) in mask.samples.iter().enumerate() {
        let x = (mask.origin[0] + (k % mask.side) as i32) as usize;
        let z = (mask.origin[1] + (k / mask.side) as i32) as usize;
        let (wx, wz) = core.heightmap.grid_to_world_coords(x, z);
        if kind == 0 && Vector2::new(wx, wz).distance_to(at) <= inner {
            let height = core.heightmap.get_height(x, z);
            assert!((height - target).abs() < 0.01, "sample {x},{z}: {height}");
            free += 1;
        }
    }
    assert!(free > 20, "free samples {free}");
    assert_fresh(&mut core, &houses, "release");
    let released = products(&core);

    assert!(core.undo_action_internal());
    assert_eq!(core.undo_stack.len(), records);
    assert_eq!(products(&core), before, "one undo restores everything");
    assert_fresh(&mut core, &houses, "undo");
    assert!(core.redo_terrain_action_internal());
    assert_eq!(products(&core), released, "redo repeats the re-seat");
    assert_fresh(&mut core, &houses, "redo");
}

// A house whose new street and ground leave no allowed height, not even by a drive of 1:2, and
// that would hang at its own, is not left there: the stroke is undone whole, with its reason
// (`TERRAIN-94`). A Strong Raise behind it lifts the ground behind its lot far above the street,
// and "Roads follow" lifts the street 2.8 to 3.2 m over the pad at the end of a walk 4.75 m long,
// where 1:2 reaches 2.4 m. A tenth less of the hold (2.2 s) it still follows.
#[test]
fn a_house_with_no_allowed_height_that_would_hang_undoes_the_stroke() {
    let (mut core, houses) = street(along, &[(1.0, 0.5)], None);
    let house = houses[0];
    let site = core.allocator.building_sites[house].clone();
    let centre = site.lot_footprint_world.iter().copied().sum::<Vector2>() * 0.25;
    // The pad's back rays reach 64 m (the graded cap) at the slope limit: the ground there,
    // about 94 m from the street, is raised past what any height within the driveway's grade of
    // the street can tie into.
    let behind = centre + Vector2::new(0.0, centre.y.signum()) * 69.0;
    let before = products(&core);
    let source = core.heightmap.clone_source_dense();
    let records = core.undo_stack.len();
    assert!(hold(&mut core, TerrainBrushMode::Raise, behind, 100.0, 2.0, 2.5));
    let reason = core.game_terrain_rejection.take();
    assert_eq!(reason, Some("A building can't follow this ground"));
    assert_eq!(products(&core), before, "the street and the house as they were");
    assert_eq!(core.heightmap.clone_source_dense(), source);
    assert_eq!(core.undo_stack.len(), records);
    assert!(hold(&mut core, TerrainBrushMode::Raise, behind, 100.0, 2.0, 2.2));
    assert_eq!(core.game_terrain_rejection, None, "the stroke stands");
    assert_ne!(products(&core), before, "the house followed");
    assert_pads_level(&mut core, &houses, "release");
}

// The release resolves the ramps of every site in front of the roads it moved, re-seated or
// not (`TERRAIN-92`): house 2 of the held Flatten above keeps its height, yet its street moved
// under its ramps, which are a fresh resolve at once, before any roadbed publication.
#[test]
fn a_kept_house_has_fresh_ramps_after_a_roads_follow_release() {
    let (mut core, houses) = street(along, &four_houses(), None);
    let house = houses[2];
    let (old, site) = (support(&core, house), core.allocator.building_sites[house].clone());
    assert!(!site.ramps.is_empty(), "the house has ramps");
    let at = pad_centre(&core.allocator.building_sites[houses[1]]);
    let street = street_bits(&core);
    assert!(hold(&mut core, TerrainBrushMode::Flatten, at, 40.0, 1.0, 1.0));
    assert_eq!(core.game_terrain_rejection, None, "the stroke stands");
    assert_ne!(street_bits(&core), street, "the street followed");
    assert_eq!(fresh_height(&core, house), None, "no height is allowed");
    assert_eq!(support(&core, house).to_bits(), old.to_bits(), "not re-seated");
    assert_ne!(core.allocator.building_sites[house].ramps, site.ramps, "its ramps follow");
    assert_eq!(
        core.allocator
            .stale_site_ramps(&core.transit_network.roadbed),
        Vec::<usize>::new(),
        "no ramp is stale after the release"
    );
}

// A save after a re-seat loads to the same sites, twice (`TERRAIN-75`; the support height is
// already saved, format 133): four touching houses on the followed street, every one of them
// back at its support height and plan place, bit for bit. Before `SAVE-13` the first load
// rebuilt each parcel from its frontage measured along the street's new 3D length, about 2 cm
// off, and quarantined a lot that then overlapped its neighbour with its house.
#[test]
fn a_reseated_street_round_trips_through_a_save() {
    let (mut core, houses) = street(along, &four_houses(), None);
    let at = front_walk(&core, houses[1]);
    let heights: Vec<f32> = houses.iter().map(|&h| support(&core, h)).collect();
    assert!(hold(&mut core, TerrainBrushMode::Flatten, at, 40.0, 1.0, 1.0));
    assert!(houses.iter().zip(&heights).any(|(&h, &old)| support(&core, h) != old));
    core.prepare_site_queries();
    let before = products(&core);
    let path = temp_save_path("reseated_street");
    let again = temp_save_path("reseated_street_again");
    let load = |core: &mut SimCore, path: &std::path::Path| {
        core.save_game_settled(path.to_str().unwrap(), None).unwrap();
        core.load_game_internal(path.to_str().unwrap()).unwrap();
        core.precompute_road_mesh_data();
        core.prepare_site_queries();
    };
    load(&mut core, &path);
    assert_eq!(core.allocator.buildings.len(), houses.len(), "every house loads");
    assert_eq!(products(&core), before, "the sites load where they stood");
    load(&mut core, &again);
    assert_eq!(products(&core), before);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&again);
}

// The rendered `terrain_brush_tool_test`'s street (`TERRAIN-75`): the reference street across
// the 10 % slope with a frozen test pack house on each side (`TOOLS-57` TP2; one lot climbing
// from the street, one falling away), built. Writes the save to `METRUM_TERRAIN_BRUSH_FIXTURE`
// and, beside it as `.json`, each house's centre, pad centre and support height, and a point of
// its ramp with the middles of the ramp's pad and road ends (`TERRAIN-78`).
#[test]
#[ignore = "fixture generator for the rendered terrain brush test; requires METRUM_TERRAIN_BRUSH_FIXTURE"]
fn record_terrain_brush_street_fixture() {
    use crate::nodes::sim::core::tests::road_pockets::buildings_fixtures::register_frozen_houses;
    let path = std::env::var("METRUM_TERRAIN_BRUSH_FIXTURE")
        .expect("METRUM_TERRAIN_BRUSH_FIXTURE: path of the fixture save to write");
    let (mut core, houses) =
        street(across, &[(-1.0, 0.5), (1.0, 0.5)], Some(register_frozen_houses));
    for &house in &houses {
        core.complete_construction_site(house);
    }
    core.prepare_site_queries();
    core.publish_pending_building_site_changes();
    core.save_game_settled_at(&path, None, 0).unwrap();
    let rows: Vec<_> = houses
        .iter()
        .map(|&house| {
            let building = &core.allocator.buildings[house];
            let site = &core.allocator.building_sites[house];
            let pad = pad_centre(site);
            // A point in the middle of the ramp's first quadrilateral (`TERRAIN-78`), with the
            // middles of its pad and road ends: on the ramp it lies halfway between them.
            let ramp = site.ramps.iter().next().expect("the house has a ramp");
            let [a, b] = [ramp.rulings[0], ramp.rulings[1]];
            let (ramp_pad, ramp_road) = ((a.pad + b.pad) * 0.5, (a.road + b.road) * 0.5);
            let middle = (ramp_pad + ramp_road) * 0.5;
            serde_json::json!({"centre": [building.center_x, building.center_y],
                "pad": [pad.x, pad.y], "support": support(&core, house),
                "ramp": [middle.x, middle.y], "ramp_pad": [ramp_pad.x, ramp_pad.y],
                "ramp_road": [ramp_road.x, ramp_road.y]})
        })
        .collect();
    std::fs::write(
        format!("{path}.json"),
        serde_json::json!({ "houses": rows }).to_string(),
    )
    .unwrap();
}
