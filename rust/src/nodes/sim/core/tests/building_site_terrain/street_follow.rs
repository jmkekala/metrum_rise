// SPDX-License-Identifier: GPL-3.0-or-later

//! Buildings follow their street (`TERRAIN-75`): with "Roads follow" on, a pad whose front road
//! follows the ground is free to the brush, and at release each building fronting a moved road
//! is re-seated by the placement height rule on the new road and ground, house and paved yard
//! as one level piece; undo restores the old heights bit for bit and redo repeats them.

use super::yards::{hedge_modules, pad_centre, register_lawn_yard};
use super::*;
use crate::nodes::sim::editing::TerrainBrushMode;
use crate::nodes::simulation_node::vegetation_api::publish_yards;
use crate::simulation::buildings::allocator::BuildingSiteEnvironment;
use crate::simulation::parking::{Bay, PlaceSource};

// One 20 m lot of the 160 m reference street, as an edge parameter.
const LOT_T: f32 = 20.0 / (2.0 * road_edit_order::ARM_M);
// One station of a lawn-yard house on parcels, as an edge parameter: its stroke's 31 m
// (`street_scene::station_width`; round p12-P1-1, in place of `LOT_T`).
const STATION_T: f32 = 31.0 / (2.0 * road_edit_order::ARM_M);

// The reference street (one edge along x through the origin) on ground shaped by `shape`, with
// lawn-yard houses (`register_lawn_yard`, or `asset` when given) on the `(side, t)` slots and
// "Roads follow" on. The houses stand at their stations on parcels, or with `cells` on their
// cell lots (the tests left on the cell path in round p12-P1-1, until round Z1).
fn street(
    shape: impl Fn(&mut SimCore),
    slots: &[(f32, f32)],
    asset: Option<fn(&mut SimCore) -> String>,
    cells: bool,
) -> (SimCore, Vec<usize>) {
    let (_, strokes, _) = road_reference_probe::reference_fixtures().swap_remove(0);
    let mut core = road_edit_order::committed_with(512.0, &strokes, &[0], shape);
    let asset = asset.unwrap_or(register_lawn_yard)(&mut core);
    let houses = slots
        .iter()
        .map(|&(side, t)| {
            if cells {
                place_yard_on_cell_lot(&mut core, 0, side, t, &asset).expect("a house")
            } else {
                place_yard_at(&mut core, 0, side, t, &asset).expect("a house")
            }
        })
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

// A point on `building`'s front walk, which the placement paves from the street to the door:
// Flatten pressed there takes the building's floor height.
fn front_walk(core: &SimCore, building: usize) -> Vector2 {
    let lot = &core.allocator.building_sites[building].lot_footprint_world;
    let centre = lot.iter().copied().sum::<Vector2>() * 0.25;
    centre - Vector2::new(0.0, centre.y.signum()) * 12.0
}

// Holds a stroke at `at` for `seconds` in 60 Hz frames and releases it.
pub(super) fn hold(
    core: &mut SimCore,
    mode: TerrainBrushMode,
    at: Vector2,
    radius: f32,
    strength: f32,
    seconds: f64,
) -> bool {
    core.begin_game_terrain_stroke(mode, at, radius, strength, Vector3::ZERO, Vector3::ZERO);
    for _ in 0..(seconds * 60.0).round() as usize {
        core.game_terrain_stroke_step(at, 1.0 / 60.0);
    }
    core.finish_game_terrain_stroke()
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

// Each house's pad reads level at its support height: the drawn ground at its corners (pulled
// 5 % in) and centre, and its door.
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
        for p in site
            .footprint_world
            .iter()
            .map(|&corner| corner.lerp(pad_centre(&site), 0.05))
            .chain([pad_centre(&site), door])
        {
            let drawn = core.get_world_surface_height_internal(p);
            assert!(
                (drawn - site.support_height_m).abs() < 1e-3,
                "{stage}: house {house}'s pad at {p:?} reads {drawn}, support {}",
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

// A parked car on `building`'s pad and one on its back lawn (kerb-sourced bays, as TB2's test
// places one), so the pad's and the lawn's cars are both checked.
fn park_on_lot(core: &mut SimCore, building: usize) {
    let site = core.allocator.building_sites[building].clone();
    let centre = site.lot_footprint_world.iter().copied().sum::<Vector2>() * 0.25;
    let lawn = centre + Vector2::new(0.0, centre.y.signum()) * 11.0;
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

// Four touching houses `lot_t` apart (`LOT_T` on cell lots, `STATION_T` on parcels).
fn four_houses(lot_t: f32) -> Vec<(f32, f32)> {
    (0..4).map(|i| (1.0, 0.5 + (i as f32 - 1.5) * lot_t)).collect()
}

// A held Flatten with "Roads follow" pressed on a house's front walk on the sloping street: the
// pads are free, the street and the four houses settle together, each at the height placement
// chooses on the moved road (within 1 cm of its connection where the ground allows), every free
// sample of the inner disc within 1 cm of the floor height; one undo restores terrain, street
// and sites bitwise, redo repeats them, and the yards' items are on a fresh solve throughout.
#[test]
fn a_held_flatten_with_roads_follow_reseats_the_houses_on_a_sloping_street() {
    let (mut core, houses) = street(along, &four_houses(LOT_T), None, true);
    park_on_lot(&mut core, houses[1]);
    let at = front_walk(&core, houses[1]);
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
    let mut moved = 0;
    for (&house, &old) in houses.iter().zip(&heights) {
        let now = support(&core, house);
        assert_eq!(
            Some(now.to_bits()),
            fresh_height(&core, house).map(f32::to_bits),
            "house {house} stands at the placement height"
        );
        let connection = connection_height(&core, house);
        assert!(
            (now - connection).abs() < 0.01,
            "house {house}: support {now} connection {connection} (was {old})"
        );
        moved += usize::from((now - old).abs() > 0.1);
    }
    assert!(moved >= 2, "the houses moved with the street: {moved}");
    // The street keeps its cut or fill over the levelled ground (Roads follow's rule), so the
    // pressed house, at its street, ends that far off the floor height it was pressed at: here
    // 3.19 m over 3.07 m, the bed's fill at its driveway.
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

// On a street across a 10 % slope a house whose lot climbs from the street and one whose lot
// falls away both take their street's new height after a Raise with "Roads follow", as
// placement would put them there.
#[test]
fn uphill_and_downhill_lots_reseat_with_their_street() {
    let (mut core, houses) = street(across, &[(-1.0, 0.5), (1.0, 0.5)], None, true);
    let lots: Vec<f32> = houses
        .iter()
        .map(|&h| {
            let site = &core.allocator.building_sites[h];
            site.lot_footprint_world.iter().map(|p| p.y).sum::<f32>() * 0.25
        })
        .collect();
    let ground = |core: &SimCore, z: f32| core.get_height_at_internal(Vector2::new(0.0, z));
    assert!(ground(&core, lots[0]) > support(&core, houses[0]) + 0.5, "uphill lot");
    assert!(ground(&core, lots[1]) < support(&core, houses[1]) - 0.5, "downhill lot");
    let before = products(&core);
    let heights: Vec<f32> = houses.iter().map(|&h| support(&core, h)).collect();
    let at = Vector2::new(core.allocator.buildings[houses[0]].center_x, 0.0);
    assert!(hold(&mut core, TerrainBrushMode::Raise, at, 30.0, 1.0, 0.5));
    assert_eq!(core.game_terrain_rejection, None);
    for (&house, &old) in houses.iter().zip(&heights) {
        let now = support(&core, house);
        assert_eq!(
            Some(now.to_bits()),
            fresh_height(&core, house).map(f32::to_bits)
        );
        let connection = connection_height(&core, house);
        assert!(
            (now - connection).abs() < 0.01,
            "house {house}: support {now} connection {connection} (was {old})"
        );
        assert!(now > old + 0.5, "house {house} rose with its street: {old} -> {now}");
    }
    assert_pads_level(&mut core, &houses, "release");
    assert!(core.undo_action_internal());
    assert_eq!(products(&core), before);
}

// House 1's yard with a house as wide as its lot, so neighbours' pads touch.
fn register_terrace(core: &mut SimCore) -> String {
    let mut manifest: AssetManifest = toml::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../benchmarks/fixtures/kuopio-terrain/building-site.toml"
    )))
    .unwrap();
    manifest.asset_id = "building.residential.terrace".to_owned();
    // 19.96 m wide at the fixture's scale of 7: a 4 cm gap between neighbours' pads, within the
    // neighbour rule's contact tolerance.
    manifest.mesh_parts[0].imported_bounds = Some([[-1.4257, 0.0, -0.75], [1.4257, 1.0, 0.75]]);
    let id = format!("test:{}", manifest.asset_id);
    core.allocator
        .registry
        .register("test", manifest, String::new());
    id
}

// Two touching houses on a level street re-seat together after a Raise between them: neither is
// a fixed neighbour of the other, though each new height is metres off the other's old one. A
// house re-seated beside a neighbour that keeps its height still holds the 0.10 m rule: it
// keeps its own.
#[test]
fn touching_houses_reseat_together_and_a_kept_neighbour_holds_the_rule() {
    let slots = [(1.0, 0.5 - 0.5 * LOT_T), (1.0, 0.5 + 0.5 * LOT_T)];
    let (mut core, houses) = street(|_| {}, &slots, Some(register_terrace), true);
    let [a, b] = [houses[0], houses[1]];
    let cell = core.config.zone_cell_m;
    let pads = |core: &SimCore, i: usize| core.allocator.building_sites[i].footprint_world.clone();
    // The pads touch: the neighbour rule binds them.
    let far = core.allocator.building_sites[b].support_height_m + 2.1;
    assert!(!core.allocator.support_height_fits_neighbours(a, &pads(&core, a), far, &[]));
    let old = [a, b].map(|h| support(&core, h));
    assert!(hold(&mut core, TerrainBrushMode::Raise, Vector2::ZERO, 30.0, 1.0, 0.5));
    assert_eq!(core.game_terrain_rejection, None);
    let new = [a, b].map(|h| support(&core, h));
    for i in 0..2 {
        assert!(new[i] > old[1 - i] + 0.5, "house {i} rose: {old:?} -> {new:?}");
        assert_eq!(Some(new[i].to_bits()), fresh_height(&core, houses[i]).map(f32::to_bits));
    }

    // The same move with house B kept at its old height: house A keeps its own.
    core.allocator
        .set_support_heights(&[(a, old[0]), (b, old[1])], cell);
    let SimCore {
        allocator,
        region_graph,
        transit_network,
        heightmap,
        ..
    } = &mut core;
    let environment = BuildingSiteEnvironment {
        road_surface: &transit_network.roadbed,
        terrain: heightmap,
        parcels: None,
    };
    let kept = allocator.reseat_support_heights(&[a], cell, region_graph, environment);
    assert!(kept.is_empty(), "house A keeps its height beside a kept neighbour");
    assert_eq!(allocator.building_sites[a].support_height_m.to_bits(), old[0].to_bits());
    let both = allocator.reseat_support_heights(&[a, b], cell, region_graph, environment);
    assert_eq!(both, vec![(a, old[0]), (b, old[1])]);
    assert_eq!(
        [a, b].map(|h| allocator.building_sites[h].support_height_m.to_bits()),
        new.map(f32::to_bits)
    );
}

// A house whose new street and ground leave no allowed height keeps its own, and the stroke
// stands (`TERRAIN-75`, decision D3): a Strong Raise behind it lifts the ground behind its lot
// far above the street, which "Roads follow" lifts a little.
#[test]
fn a_house_with_no_allowed_height_keeps_it_and_the_stroke_stands() {
    let (mut core, houses) = street(along, &[(1.0, 0.5)], None, false);
    let house = houses[0];
    let old = support(&core, house);
    let site = core.allocator.building_sites[house].clone();
    let centre = site.lot_footprint_world.iter().copied().sum::<Vector2>() * 0.25;
    // The pad's back rays reach 64 m (the graded cap) at the slope limit: the ground there,
    // about 94 m from the street, is raised past what any height within the driveway's grade of
    // the street can tie into.
    let behind = centre + Vector2::new(0.0, centre.y.signum()) * 69.0;
    let street = street_bits(&core);
    let source = core.heightmap.clone_source_dense();
    assert!(hold(&mut core, TerrainBrushMode::Raise, behind, 100.0, 2.0, 0.6667));
    assert_eq!(core.game_terrain_rejection, None, "the stroke stands");
    assert_ne!(street_bits(&core), street, "the street followed");
    assert_ne!(core.heightmap.clone_source_dense(), source);
    assert_eq!(fresh_height(&core, house), None, "no height is allowed");
    assert_eq!(support(&core, house).to_bits(), old.to_bits());
    assert_pads_level(&mut core, &houses, "release");
}

// The release resolves the ramps of every site in front of the roads it moved, re-seated or
// not (`TERRAIN-92`): the house above keeps its height, yet its street moved under its ramps,
// which are a fresh resolve at once, before any roadbed publication.
#[test]
fn a_kept_house_has_fresh_ramps_after_a_roads_follow_release() {
    let (mut core, houses) = street(along, &[(1.0, 0.5)], None, false);
    let house = houses[0];
    let (old, site) = (support(&core, house), core.allocator.building_sites[house].clone());
    assert!(!site.ramps.is_empty(), "the house has ramps");
    let centre = site.lot_footprint_world.iter().copied().sum::<Vector2>() * 0.25;
    let behind = centre + Vector2::new(0.0, centre.y.signum()) * 69.0;
    let street = street_bits(&core);
    assert!(hold(&mut core, TerrainBrushMode::Raise, behind, 100.0, 2.0, 0.6667));
    assert_ne!(street_bits(&core), street, "the street followed");
    assert_eq!(support(&core, house).to_bits(), old.to_bits(), "not re-seated");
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
    let (mut core, houses) = street(along, &four_houses(STATION_T), None, false);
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
    use crate::nodes::sim::core::tests::road_pockets::buildings::register_frozen_houses;
    let path = std::env::var("METRUM_TERRAIN_BRUSH_FIXTURE")
        .expect("METRUM_TERRAIN_BRUSH_FIXTURE: path of the fixture save to write");
    let (mut core, houses) =
        street(across, &[(-1.0, 0.5), (1.0, 0.5)], Some(register_frozen_houses), false);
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
