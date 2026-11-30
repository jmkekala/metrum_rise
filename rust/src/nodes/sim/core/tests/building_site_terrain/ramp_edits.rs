// SPDX-License-Identifier: GPL-3.0-or-later

//! The ramp under edits (`TERRAIN-78` round R2): the road tool's preview of a side street beside
//! houses stages the ramps the commit installs, its tiles adopted by the commit, and the undo
//! restores them from tiles kept of the same state; the terrain brush holds a ramp as it holds
//! the pad, and a "Roads follow" release leaves street, ramp and pad joined; the cars, bay paint
//! and kerb rows on a ramp stand on it after placement, a road change and a stroke's release;
//! a corner asset gets a side-street strip; touching houses on a climbing street meet at their
//! shared lot line within the neighbour rule.

use super::ramps::{
    RampReport, assert_fresh, at_s, frame_rulings, houses, measure, ramp_bits, settled_poses,
    slope, straight, street_on,
};
use super::yards::register_lawn_yard;
use super::*;
use crate::nodes::sim::core::road_tool_context::RoadPreviewContext;
use crate::nodes::sim::core::tests::graded_stage::{
    commit, converge_graded, last_tiles, live_fresh, preview, stage_bits,
};
use crate::nodes::sim::editing::TerrainBrushMode;
use crate::simulation::buildings::allocator::edging;
use std::sync::Arc;

const GL0_M: f64 = 0.5;

// One stroke at the ground's heights through `ends`.
fn stroke(core: &SimCore, ends: &[Vector2]) -> Vec<Vector3> {
    ends.iter()
        .map(|&p| Vector3::new(p.x, core.get_world_surface_height_internal(p), p.y))
        .collect()
}

// The street climbing 8 % along x through the origin, houses on its north side about its middle
// and on both sides farther out: a side street from the south into the middle makes a junction
// in front of the north houses.
fn junction_street() -> (SimCore, Vec<usize>) {
    let mut core = street_on(|c| slope(c, Vector2::new(1.0, 0.0), 20.48), &straight(0.0));
    let asset = register_lawn_yard(&mut core);
    let mut placed = Vec::new();
    for t in [0.36, 0.5, 0.64] {
        placed.push(place_yard_at(&mut core, 0, -1.0, t, &asset).expect("a north house"));
    }
    for t in [0.2, 0.8] {
        for side in [1.0, -1.0] {
            placed.push(place_yard_at(&mut core, 0, side, t, &asset).expect("a house"));
        }
    }
    core.prepare_site_queries();
    core.publish_pending_building_site_changes();
    (core, placed)
}

// Bar 1: the preview of a side street beside houses stages the ramps the commit installs, so its
// tiles are the commit's, adopted bitwise; the undo restores the tiles from those kept of the
// pre-commit state, adopted; a recommit equals the commit. The commit's tiles hold every tile the
// moved ramps alter.
#[test]
fn a_preview_beside_houses_stages_the_ramps_its_commit_installs() {
    let (mut core, placed) = junction_street();
    core.benchmark_mode = false;
    core.refresh_road_terrain_inputs();
    let mut context =
        RoadPreviewContext::capture(road_tool_snapshot_from_core(&core).expect("current roadbed"));
    let points = stroke(&core, &[Vector2::new(0.0, -60.0), Vector2::new(0.0, 0.0)]);
    let mut pose = preview(&mut context, &points);
    let graded = converge_graded(&mut context).expect("the pose's set lands");
    let posed = graded.stage.clone().expect("the pose's tiles bake");
    pose.pieces
        .as_mut()
        .expect("the side street compiles")
        .graded = graded;
    assert!(!posed.is_empty(), "the pose grades tiles");
    let ramps_before = ramp_bits(&core);
    let before = live_fresh(&mut core, &posed);
    commit(&mut core, &points, Some(Arc::new(pose)));
    core.prepare_site_queries();
    assert_fresh(&core, "side street commit");
    let moved = core.last_road_ramp_changes.len() / 2;
    assert!(moved > 0, "the junction moves the ramps in front of it");
    assert_ne!(
        ramp_bits(&core),
        ramps_before,
        "the ramps followed the road's edge"
    );
    assert!(
        placed.iter().all(|&h| h < core.allocator.buildings.len()),
        "no house's land was taken"
    );
    let committed = last_tiles(&core);
    let metrics = &core.last_road_edit_metrics;
    assert_eq!(
        (metrics.graded_adopted, metrics.graded_baked),
        (committed.len(), 0),
        "the commit adopts every preview tile ({moved} ramps moved)"
    );
    assert_eq!(stage_bits(&committed), stage_bits(&posed), "commit = pose");
    assert_eq!(
        stage_bits(&committed),
        live_fresh(&mut core, &committed),
        "the commit's tiles are the fresh bake of the committed city"
    );
    // Every tile the moved ramps alter is among the commit's (the selection's union).
    let mut ramp_tiles = Vec::new();
    crate::simulation::terrain::graded::dirty_tiles_for_site_changes(
        &core.heightmap,
        &core.transit_network.roadbed,
        &core.allocator,
        &core.last_road_ramp_changes,
        crate::simulation::terrain::graded::Level::Gl0,
        &mut Default::default(),
        &mut ramp_tiles,
    );
    assert!(!ramp_tiles.is_empty());
    for tile in &ramp_tiles {
        assert!(
            committed
                .get(crate::simulation::terrain::graded::Level::Gl0, *tile)
                .is_some(),
            "the commit stages the ramp tile {tile:?}"
        );
    }
    eprintln!(
        "TERRAIN-78 R2 preview: {} tiles, {moved} ramps moved, {} ramp tiles",
        committed.len(),
        ramp_tiles.len()
    );
    // The undo: the kept tiles bake the pre-commit roadbed with its own ramps.
    let kept = core
        .undo_stack
        .back()
        .and_then(|record| record.graded.as_ref())
        .expect("the commit keeps its replaced tiles")
        .wait()
        .expect("the kept tiles bake")
        .clone();
    assert_eq!(
        stage_bits(&kept),
        before,
        "the kept tiles are the pre-commit state's"
    );
    assert!(core.undo_action_internal(), "undo");
    core.prepare_site_queries();
    assert_fresh(&core, "undo");
    assert_eq!(
        ramp_bits(&core),
        ramps_before,
        "the undo restores the ramps"
    );
    let undone = last_tiles(&core);
    assert_eq!(
        (core.last_graded_stats.adopted, core.last_graded_stats.baked),
        (undone.len(), 0),
        "the undo adopts every kept tile"
    );
    assert_eq!(stage_bits(&undone), before, "the undo restores the tiles");
    assert_eq!(stage_bits(&undone), live_fresh(&mut core, &undone));
    // The same stroke again: the commit's tiles and ramps.
    let committed_ramps = {
        commit(&mut core, &points, None);
        core.prepare_site_queries();
        ramp_bits(&core)
    };
    assert_fresh(&core, "recommit");
    assert_eq!(
        stage_bits(&last_tiles(&core)),
        stage_bits(&committed),
        "a recommit equals the commit"
    );
    assert_ne!(committed_ramps, ramps_before);
}

// A point well inside each of the house's ramps: the middle of the quadrilateral between its
// first two rulings.
fn ramp_points(core: &SimCore, house: usize) -> Vec<Vector2> {
    core.allocator.building_sites[house]
        .ramps
        .iter()
        .map(|ramp| {
            let [a, b] = [ramp.rulings[0], ramp.rulings[1]];
            (a.pad + a.road + b.pad + b.road) * 0.25
        })
        .collect()
}

fn ground(core: &SimCore, p: Vector2) -> f64 {
    core.with_graded_surface(|q, scratch| {
        q.ground_height_at(f64::from(p.x), f64::from(p.y), scratch)
    })
}

// Bar 2: a ramp is held ground under the terrain brush. Its points are the allocator's held
// ground (the graded terrain's ramp predicate) though not the pad's; a base sample in a ramp is
// reserved with "Roads follow" off and free with it on, as the pad's; a stroke with "Roads
// follow" off keeps the ramp's drawn height; a "Roads follow" release leaves street, ramp and pad
// joined (round R1's bar 1 again).
#[test]
fn a_ramp_is_held_under_the_brush_and_follows_a_roads_follow_release() {
    // The street 5 m north of the 8 m base grid's line, houses every 24 m: the north houses'
    // ramps (from 10 to 12 m off the street's centre line) hold base samples.
    let across = Vector2::new(0.0, 1.0);
    let ends = [Vector2::new(-80.0, 5.0), Vector2::new(80.0, 5.0)];
    let mut core = street_on(|c| slope(c, across, 25.6), &ends);
    let placed = houses(&mut core, &[0.35, 0.5, 0.65]);
    core.publish_pending_building_site_changes();
    for &house in &placed {
        for p in ramp_points(&core, house) {
            assert!(
                core.allocator.any_site_hold_at(p),
                "a ramp point is held ground"
            );
            assert!(
                !core.allocator.any_site_pad_at(p),
                "a ramp point is not the pad"
            );
        }
    }
    // The base samples in a ramp, from the brush's protection mask over the houses.
    let centre = Vector2::new(0.0, 0.0);
    let in_ramps = |core: &mut SimCore, follow: bool| {
        core.game_terrain_roads_follow = follow;
        core.game_terrain_brush_status(centre, 40.0, false);
        let mask = &core.terrain_brush_protection;
        let mut kinds = Vec::new();
        for (k, &kind) in mask.samples.iter().enumerate() {
            let x = (mask.origin[0] + (k % mask.side) as i32) as usize;
            let z = (mask.origin[1] + (k / mask.side) as i32) as usize;
            let (wx, wz) = core.heightmap.grid_to_world_coords(x, z);
            let p = Vector2::new(wx, wz);
            let ramp = placed
                .iter()
                .any(|&h| core.allocator.building_sites[h].ramp_holds(p));
            if ramp && !core.allocator.any_site_pad_at(p) {
                kinds.push(kind);
            }
        }
        kinds
    };
    let held = in_ramps(&mut core, false);
    assert!(!held.is_empty(), "a base sample lies in a ramp");
    assert!(
        held.iter().all(|&kind| kind & 2 != 0),
        "ramp samples are reserved: {held:?}"
    );
    let freed = in_ramps(&mut core, true);
    assert!(
        freed.iter().all(|&kind| kind & 2 == 0),
        "with Roads follow they are free: {freed:?}"
    );
    eprintln!("TERRAIN-78 R2 brush: {} base samples in ramps", held.len());
    // With Roads follow off a Raise over the houses keeps every ramp's drawn height.
    let points: Vec<Vector2> = placed.iter().flat_map(|&h| ramp_points(&core, h)).collect();
    let heights = |core: &SimCore| -> Vec<u64> {
        points.iter().map(|&p| ground(core, p).to_bits()).collect()
    };
    let kept = heights(&core);
    core.game_terrain_roads_follow = false;
    assert!(super::street_follow::hold(
        &mut core,
        TerrainBrushMode::Raise,
        centre,
        40.0,
        1.0,
        0.5,
    ));
    core.prepare_site_queries();
    assert_fresh(&core, "a held Raise");
    // Drawn as the base plus an `f32` delta, so a moved base rounds the delta again.
    for (now, was) in heights(&core).iter().zip(&kept) {
        let (now, was) = (f64::from_bits(*now), f64::from_bits(*was));
        assert!(
            (now - was).abs() < 1e-5,
            "a ramp keeps its drawn height: {was} -> {now}"
        );
    }
    // With Roads follow on the street follows a Lower and re-seats the houses; the ramps join
    // street and pad again.
    core.game_terrain_roads_follow = true;
    let before = ramp_bits(&core);
    assert!(super::street_follow::hold(
        &mut core,
        TerrainBrushMode::Lower,
        centre,
        40.0,
        1.0,
        0.5,
    ));
    core.prepare_site_queries();
    assert_fresh(&core, "a Roads follow release");
    assert_ne!(ramp_bits(&core), before, "the ramps followed the street");
    let report: RampReport = measure(&core, &placed, "after a Roads follow Lower");
    let _ = report;
}

// Bar 3: the yard items on a ramp. A bay on each house's ramp with a car on it, the bay paint
// and the kerb rows stand on the ramp's ground after placement, after a road change (a side
// street whose junction moves the ramps) and after a "Roads follow" stroke's release: every
// parked pose equals a fresh solve on the ground then (its centre height reported: a car spans
// pad, ramp and road), no bay paint waits, and the kerb rows on a ramp lie within 1 cm of it.
#[test]
fn yard_items_on_a_ramp_stand_on_it_through_road_changes_and_strokes() {
    use crate::simulation::parking::{Bay, PlaceSource};
    let (mut core, placed) = junction_street();
    // A bay on each house's ramp, between its first two rulings, facing the street.
    let add_bays = |core: &mut SimCore, anchor: u32| {
        for (n, &h) in placed.iter().enumerate() {
            let Some(ramp) = core.allocator.building_sites[h].ramps.iter().next() else {
                continue;
            };
            let [a, b] = [ramp.rulings[0], ramp.rulings[1]];
            let at = (a.pad + a.road + b.pad + b.road) * 0.25;
            let y = core.get_world_surface_height_internal(at);
            let building = core.allocator.building_handles.handle(h).to_bits();
            core.parking.add_place(
                PlaceSource::Building {
                    building,
                    anchor: anchor + n as u32,
                },
                Bay {
                    identity: [building, u64::from(anchor) + n as u64],
                    position: [at.x, y, at.y],
                    path: [[at.x, at.y]; 4],
                    heading: ramp.facing.y.atan2(ramp.facing.x),
                    width: 2.5,
                    length: 5.0,
                },
            );
        }
        core.parking.fill_test_fleet();
    };
    add_bays(&mut core, 1_000);
    core.record_graded_reset();
    let check = |core: &mut SimCore, stage: &str| {
        let poses = settled_poses(core, stage);
        let mut on_ramps = 0;
        let mut worst = 0.0f64;
        for (_, _, position, _, pose) in core.parking.published_poses() {
            let p = Vector2::new(position[0], position[2]);
            if !placed
                .iter()
                .any(|&h| core.allocator.building_sites[h].ramp_holds(p))
            {
                continue;
            }
            on_ramps += 1;
            // Reported: the car spans pad, ramp and road, its plane fit rests on its contacts.
            let at = Vector2::new(pose[3], pose[11]);
            worst = worst.max((f64::from(pose[7]) - ground(core, at)).abs());
        }
        assert!(on_ramps > 0, "{stage}: cars on ramps");
        // The kerb rows standing on a ramp: their height is the ramp's surface.
        let publication = core.lot_edges.publication();
        let (mut rows, mut worst_row) = (0, 0.0f64);
        for chunk in publication.chunks.values() {
            for row in chunk.rows().as_chunks::<{ edging::STRIDE }>().0 {
                // The row's ends on its centre line (`edging::push_instance`): the origin lies
                // half the row's width outward of the centre line's middle, x spans the piece.
                let half = if row[15] == edging::KIND_FLUSH {
                    edging::FLUSH_WIDTH_M
                } else {
                    edging::KERB_WIDTH_M
                } * 0.5;
                let middle = Vector2::new(row[3] + row[2] * half, row[11] + row[10] * half);
                let along = Vector2::new(row[0], row[8]) * 0.5;
                for (end, y) in [
                    (middle - along, row[7] - row[4] * 0.5),
                    (middle + along, row[7] + row[4] * 0.5),
                ] {
                    if !placed
                        .iter()
                        .any(|&h| core.allocator.building_sites[h].ramp_holds(end))
                    {
                        continue;
                    }
                    rows += 1;
                    let surface = f64::from(core.get_world_surface_height_internal(end));
                    let d = f64::from(y) - surface;
                    worst_row = worst_row.max(d.abs());
                    assert!(
                        d.abs() <= 0.01,
                        "{stage}: a kerb row's end on a ramp lies {d:.4} m off it"
                    );
                }
            }
        }
        eprintln!(
            "TERRAIN-78 R2 yard items {stage}: {on_ramps} cars on ramps (each its fresh solve), centre \
             above the ground at most {worst:.5} m; \
             {rows} kerb row ends on ramps, worst {worst_row:.5} m; {} poses",
            poses.len()
        );
        assert!(core.parking.paint_marked().is_empty());
    };
    check(&mut core, "placement");
    // A road change: the side street's junction moves the ramps in front of it.
    let points = stroke(&core, &[Vector2::new(0.0, -60.0), Vector2::new(0.0, 0.0)]);
    commit(&mut core, &points, None);
    core.prepare_site_queries();
    assert!(
        !core.last_road_ramp_changes.is_empty(),
        "the junction moves ramps"
    );
    check(&mut core, "a road change");
    // A stroke's release with Roads follow.
    core.game_terrain_roads_follow = true;
    assert!(super::street_follow::hold(
        &mut core,
        TerrainBrushMode::Raise,
        Vector2::new(40.0, 0.0),
        30.0,
        1.0,
        0.5,
    ));
    core.prepare_site_queries();
    assert_fresh(&core, "a Roads follow release");
    // The re-seated houses' lot proofs drop the bays the test made; it makes them again on the
    // ramps the release resolved.
    add_bays(&mut core, 2_000);
    check(&mut core, "a stroke's release");
}

// A 2 x 2 house (20 m lots, local -z its front) declaring its side street on `hand` (or none),
// its one mesh part imported with `walls`.
fn walled_house(id: &str, hand: Option<&str>) -> String {
    let corner = hand.map_or(String::new(), |hand| format!("corner_side = \"{hand}\"\n"));
    format!(
        r#"
asset_id = "building.residential.{id}"
display_name = "Walled House"

[building]
placement_mode = "zoned_private"
zone_type = "residential"
density = "low"
lot_width_cells = 2
lot_depth_cells = 2
frontage_forward = [0, 0, -1]
level = 1
household_capacity = 1
flat_size_m2 = 100.0
{corner}
[[mesh_parts]]
name = "walls"
position = [0, 0, 0]
rotation_degrees = [0, 0, 0]
scale = 1

[[mesh_parts.lods]]
file = "building-type-b.glb"
distance_min_m = 0

[[anchors]]
type = "entrance"
name = "main"
position = [0, 0, -10]
forward = [0, 0, -1]
"#
    )
}

fn register_walled(core: &mut SimCore, house: &str, walls: [[f32; 3]; 2]) -> String {
    let mut manifest: AssetManifest = toml::from_str(house).unwrap();
    manifest.validate().unwrap();
    manifest.mesh_parts[0].imported_bounds = Some(walls);
    let id = format!("kenney:{}", manifest.asset_id);
    core.allocator
        .registry
        .register("kenney", manifest, String::new());
    id
}

// Bar 4: a corner asset's side-street strip (`ZONE-15`). On a T across an 8 % slope (the side
// street climbing it), the corner houses' walls run to the strips' inner lines: each gets a
// front ramp and a side ramp, both meeting round R1's bar 1; the corner square between them,
// graded ground, steps between neighbouring lattice points by at most the 1:2 tie-in slope.
#[test]
fn a_corner_asset_ramps_down_to_its_side_street() {
    use crate::simulation::buildings::allocator::BuildingSiteEnvironment;
    use crate::simulation::zoning::cells::CellSelectionShape;
    let mut core = test_core();
    core.benchmark_mode = false;
    core.treasury.balance = 1.0e9;
    core.create_blank_world_internal(512.0, 512.0, 8.0, 0.0)
        .expect("blank world");
    slope(&mut core, Vector2::new(0.0, 1.0), 20.48);
    register_walled(
        &mut core,
        &walled_house("corner_walled_right", Some("right")),
        [[-8.0, 0.0, -9.0], [8.0, 6.0, 8.0]],
    );
    for ends in [
        [Vector2::new(-150.0, 0.0), Vector2::new(150.0, 0.0)],
        [Vector2::new(0.0, -70.0), Vector2::new(0.0, 0.0)],
    ] {
        let points = stroke(&core, &ends);
        commit(&mut core, &points, None);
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
        },
    );
    let mut grown = Vec::new();
    for candidate in &candidates.residential {
        if let Ok(index) = core.allocator.execute_demand_spawn_action(
            &candidate.action,
            &mut core.zoning,
            &core.region_graph,
            &core.transit_network.roadbed,
            &core.heightmap,
            core.demand.runtime_catalog(),
            core.demand.runtime_tuning(),
        ) {
            grown.push(index);
        }
    }
    core.rebuild_building_entrances_internal();
    core.prepare_site_queries();
    core.publish_pending_building_site_changes();
    assert_eq!(grown.len(), 2, "a corner house on each corner lot");
    assert_fresh(&core, "corner growth");
    for &house in &grown {
        let site = &core.allocator.building_sites[house];
        let side_dir = site.ramp_inputs().side_dir;
        assert!(
            side_dir.length_squared() > 0.5,
            "the corner asset has a side street"
        );
        let ramps: Vec<_> = site.ramps.iter().collect();
        assert_eq!(ramps.len(), 2, "a front ramp and a side ramp: {ramps:?}");
        assert!(ramps[0].facing.dot(site.front_dir) > 0.99);
        assert!(ramps[1].facing.dot(side_dir) > 0.99);
    }
    measure(&core, &grown, "corner lots");
    // The corner square: the lattice points between the two ramps' outer side lines and the
    // streets, under no road.
    let mut worst = 0.0f64;
    let mut points = 0;
    for &house in &grown {
        let site = &core.allocator.building_sites[house];
        let ramps: Vec<_> = site.ramps.iter().collect();
        let (front, side) = (ramps[0], ramps[1]);
        // The front ramp's ruling nearest the side street and the side ramp's nearest the front.
        let near_side = |ramp: crate::simulation::buildings::allocator::RampView, dir: Vector2| {
            *ramp
                .rulings
                .iter()
                .max_by(|a, b| a.pad.dot(dir).total_cmp(&b.pad.dot(dir)))
                .unwrap()
        };
        let a = near_side(front, site.ramp_inputs().side_dir);
        let b = near_side(side, site.front_dir);
        // The square's corners: the pad corner, the two rulings' road ends, and beyond.
        let corners = [a.pad, a.road, b.road, b.pad];
        let (min, max) = corners.iter().fold(
            (Vector2::splat(f32::MAX), Vector2::splat(f32::MIN)),
            |(lo, hi), &p| {
                (
                    Vector2::new(lo.x.min(p.x), lo.y.min(p.y)),
                    Vector2::new(hi.x.max(p.x), hi.y.max(p.y)),
                )
            },
        );
        let (min, max) = (min - Vector2::splat(2.0), max + Vector2::splat(2.0));
        let free = |p: Vector2| {
            core.transit_network
                .roadbed
                .exposed_height_at(p.x, p.y)
                .is_none()
                && !core.allocator.any_site_hold_at(p)
        };
        let mut x = (f64::from(min.x) / GL0_M).ceil() * GL0_M;
        while x <= f64::from(max.x) {
            let mut z = (f64::from(min.y) / GL0_M).ceil() * GL0_M;
            while z <= f64::from(max.y) {
                let p = Vector2::new(x as f32, z as f32);
                for q in [
                    Vector2::new((x + GL0_M) as f32, z as f32),
                    Vector2::new(x as f32, (z + GL0_M) as f32),
                ] {
                    if free(p) && free(q) {
                        let step = (ground(&core, p) - ground(&core, q)).abs();
                        worst = worst.max(step);
                        points += 1;
                    }
                }
                z += GL0_M;
            }
            x += GL0_M;
        }
    }
    eprintln!("TERRAIN-78 R2 corner square: {points} lattice steps, worst {worst:.4} m");
    assert!(points > 0);
    assert!(
        worst <= 0.5 * GL0_M + 1e-4,
        "the corner square steps {worst:.4} m between lattice neighbours"
    );
}

// Bar 5: touching houses on a climbing street. Two houses whose walls run to their shared lot
// line: on a street climbing 2.5 % (0.5 m a 20 m lot) the neighbour rule refuses the second; on
// one climbing 0.4 % both stand, their ramps abut on the line, and there the two ramps' heights
// differ by at most the neighbour rule's 0.10 m (their pads' at most that, the road's not at all).
#[test]
fn touching_houses_meet_at_their_shared_line_within_the_neighbour_rule() {
    use crate::simulation::buildings::allocator::DemandSpawnPlacementRejection;
    let walls = [[-10.0, 0.0, -8.0], [10.0, 6.0, 6.0]];
    let length = 160.0;
    let mut steep = street_on(|c| slope(c, Vector2::new(1.0, 0.0), 6.4), &straight(0.0));
    let asset = register_walled(&mut steep, &walled_house("terraced", None), walls);
    place_yard_at(&mut steep, 0, 1.0, 0.5 - 10.0 / length, &asset).expect("the first house");
    assert!(matches!(
        place_yard_at(&mut steep, 0, 1.0, 0.5 + 10.0 / length, &asset),
        Err(DemandSpawnPlacementRejection::NeighborSiteHeightConflict)
    ));
    let mut core = street_on(|c| slope(c, Vector2::new(1.0, 0.0), 1.024), &straight(0.0));
    let asset = register_walled(&mut core, &walled_house("terraced", None), walls);
    let mut pairs = Vec::new();
    for side in [1.0, -1.0] {
        let a = place_yard_at(&mut core, 0, side, 0.5 - 10.0 / length, &asset);
        let b = place_yard_at(&mut core, 0, side, 0.5 + 10.0 / length, &asset);
        match (a, b) {
            (Ok(a), Ok(b)) => pairs.push((a, b)),
            other => panic!("touching houses on side {side}: {other:?}"),
        }
    }
    core.prepare_site_queries();
    core.publish_pending_building_site_changes();
    assert_fresh(&core, "touching houses");
    let mut worst = 0.0f64;
    let mut worst_drawn = 0.0f64;
    for &(a, b) in &pairs {
        let houses = [a, b];
        measure(&core, &houses, "touching houses");
        let sites = houses.map(|h| &core.allocator.building_sites[h]);
        let pads = sites.map(|site| f64::from(site.support_height_m));
        // Each ramp in its frame; the shared line is the ruling end nearest the other house.
        let frames = sites.map(|site| frame_rulings(site.ramps.iter().next().expect("a ramp")));
        let line = |k: usize, s: f64, t: f64| {
            let (_, _, rulings) = &frames[k];
            let [p, r, h] = at_s(rulings, s)?;
            let v = if r > p {
                ((t - p) / (r - p)).clamp(0.0, 1.0)
            } else {
                1.0
            };
            Some(pads[k] + v * (h - pads[k]))
        };
        // The shared line in house a's frame: its ramp's ruling nearest house b.
        let (frame, origin, rulings) = &frames[0];
        let centre_b = sites[1].footprint_world.iter().copied().sum::<Vector2>();
        let towards_b = {
            let (dx, dz) = (
                f64::from(centre_b.x) / sites[1].footprint_world.len() as f64 - origin[0],
                f64::from(centre_b.y) / sites[1].footprint_world.len() as f64 - origin[1],
            );
            dx * frame[2] + dz * frame[3]
        };
        let edge = if towards_b > 0.0 {
            rulings[rulings.len() - 1]
        } else {
            rulings[0]
        };
        let [s, p, r, _] = edge;
        let world = |s: f64, t: f64| {
            [
                origin[0] + s * frame[2] + t * frame[0],
                origin[1] + s * frame[3] + t * frame[1],
            ]
        };
        // The same points in house b's frame.
        let (frame_b, origin_b, _) = &frames[1];
        let local_b = |q: [f64; 2]| {
            let (dx, dz) = (q[0] - origin_b[0], q[1] - origin_b[1]);
            [
                dx * frame_b[2] + dz * frame_b[3],
                dx * frame_b[0] + dz * frame_b[1],
            ]
        };
        let mut t = p;
        while t <= r + 1e-9 {
            let q = world(s, t.min(r));
            let [sb, tb] = local_b(q);
            if let (Some(ha), Some(hb)) = (line(0, s, t.min(r)), line(1, sb, tb)) {
                worst = worst.max((ha - hb).abs());
            }
            // The drawn ground across the line, half a lattice step to either side.
            let side = [frame[2] * 0.25, frame[3] * 0.25];
            let pa = Vector2::new((q[0] - side[0]) as f32, (q[1] - side[1]) as f32);
            let pb = Vector2::new((q[0] + side[0]) as f32, (q[1] + side[1]) as f32);
            worst_drawn = worst_drawn.max((ground(&core, pa) - ground(&core, pb)).abs());
            t += 0.125;
        }
        eprintln!(
            "TERRAIN-78 R2 touching houses: pads {:.4} / {:.4} m",
            pads[0], pads[1]
        );
    }
    eprintln!(
        "TERRAIN-78 R2 touching houses: worst step at the shared line {worst:.4} m, drawn ground \
         across it (0.5 m apart) {worst_drawn:.4} m"
    );
    assert!(worst <= 0.10 + 1e-4, "the shared line steps {worst:.4} m");
}
