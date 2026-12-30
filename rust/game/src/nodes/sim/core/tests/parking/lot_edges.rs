// SPDX-License-Identifier: GPL-3.0-or-later

//! Paving edges on placed lots (`RENDER-83`): the road clip at every sidewalk width, the rows on
//! the ground, a load, a demolition, and which edits mark which buildings.

use super::*;
use crate::assets::SiteSurfaceEdge;
use crate::simulation::buildings::allocator::edging::{self, EdgeEnd, EdgeStretch, STRIDE};
use crate::simulation::network::graph::SidewalkWidths;
use crate::simulation::network::road_types::RoadAttributes;
use godot::prelude::Vector2;
use super::lot_edges_fixtures::deep_on_pad;

mod rounded;

fn handle(c: &SimCore, index: usize) -> u64 {
    c.allocator.building_handles.handle(index).to_bits()
}

// A 1+1 street along x at z = 0 with sidewalks `width` metres wide on both sides.
fn street(width: f32) -> SimCore {
    street_in_world(
        width,
        WorldConfig::new(512.0, 512.0, 16.0, 10.0).with_terrain_resolution(2.0),
    )
}

fn street_in_world(width: f32, config: WorldConfig) -> SimCore {
    let mut c = SimCore::new(config);
    c.treasury.balance = 1_000_000.0;
    c.precompute_road_mesh_data();
    c.allocator
        .prepare_building_site_query_index(c.config.zone_cell_m);
    let outcome = c.commit_road(
        RoadCommitRequest {
            points: vec![
                Vector3::new(-150.0, 0.0, 0.0),
                Vector3::new(150.0, 0.0, 0.0),
            ],
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            preview: None,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: RoadAttributes::DEFAULT
                .with_sidewalk_widths(SidewalkWidths::new(width, width).unwrap()),
        },
        Instant::now(),
        RoadEditMetrics::default(),
    );
    assert!(outcome.committed, "{}", outcome.rejection);
    c.adopt_book_and_seal_take();
    c.transit_network.settle_cch();
    c.publish_deferred_parking_frontages();
    c
}

fn built(c: &mut SimCore) {
    c.publish_pending_building_site_changes();
    c.prepare_site_queries();
    c.build_lot_edges();
}

// The bundled small lot paved to its side lines, as a neighbour's paving meets it; its outer
// two metres lie off the pad, on the graded tie-in.
fn wide_lot(c: &mut SimCore) -> String {
    let toml = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../godot/bootstrap/mods/parking/assets/building.parking.small_lot/asset.toml"
    ))
    .replace(
        "[[-8.65, -10.0], [8.65, -10.0], [8.65, 10.0], [-8.65, 10.0]]",
        "[[-10.0, -10.0], [10.0, -10.0], [10.0, 10.0], [-10.0, 10.0]]",
    );
    register_lot_toml(c, &toml)
}

fn on_road(c: &SimCore, p: Vector2) -> bool {
    c.transit_network
        .roadbed
        .grounded_height_at(p.x, p.y)
        .is_some()
}

fn v(p: [f32; 2]) -> Vector2 {
    Vector2::new(p[0], p[1])
}

// The ends of `stretches` that lie at a road, down at the ground there: each with the unit
// direction out of its stretch.
fn road_ends(c: &SimCore, stretches: &[EdgeStretch]) -> Vec<(Vector2, Vector2)> {
    stretches
        .iter()
        .flat_map(|s| {
            let d = (v(s.to) - v(s.from)).normalized();
            [(v(s.from), -d, s.ends[0]), (v(s.to), d, s.ends[1])]
        })
        .filter(|&(p, d, end)| {
            // An arc runs along the seam at its end.
            let beside = [d, d.orthogonal(), -d.orthogonal()].map(|way| p + way * 0.06);
            let down = matches!(end, EdgeEnd::Joint { sunk_m, .. } if sunk_m > 0.119);
            (end == EdgeEnd::Free || down) && beside.into_iter().any(|p| on_road(c, p))
        })
        .map(|(p, d, _)| (p, d))
        .collect()
}

// The bundled small lot on a street with 1.5, 3 and 4 m sidewalks: a kerb on the back and both
// sides, none along the front where the paving meets the sidewalk, and both sides go round the
// lot's flares and stop exactly at the roadbed's outer seam, wherever the wider sidewalk puts it.
#[test]
fn a_lot_kerb_stops_at_the_roads_outer_seam_at_every_sidewalk_width() {
    let mut seams = Vec::new();
    for width in [1.5, 3.0, 4.0] {
        let mut c = street(width);
        let id = register_lot(&mut c);
        c.place_service_building_internal(&id, 0.0, -30.0).unwrap();
        built(&mut c);
        let stretches = c.lot_edge_stretches(handle(&c, 0));
        assert_eq!(
            stretches.iter().filter(|s| !s.curve).count(),
            3,
            "back and sides at {width} m: {stretches:#?}"
        );
        assert!(stretches.iter().all(|s| s.kind == SiteSurfaceEdge::Kerb));
        // No stone on the road, sidewalk or its kerb. A flare's runs out along the seam: there the
        // line it stands by is off the road, and its body goes down into the ground over the seam.
        for s in &stretches {
            // Every point at least a centimetre from the ends, which lie on the seam.
            let length = v(s.to).distance_to(v(s.from));
            let depth = if s.curve { 0.0 } else { 0.02 };
            for t in 0..=20 {
                let along = 0.01 + (length - 0.02) * (t as f32 / 20.0);
                let p = v(s.from) + (v(s.to) - v(s.from)).normalized() * along + v(s.inward) * depth;
                assert!(!on_road(&c, p), "a kerb on the road at {p:?}, {width} m");
            }
        }
        let ends = road_ends(&c, &stretches);
        assert_eq!(
            ends.len(),
            2,
            "both sides end free at the road, {width} m: {stretches:#?}"
        );
        for &(p, d) in &ends {
            assert!(
                !on_road(&c, p - d * 0.01),
                "the end lies at the seam, {width} m"
            );
        }
        seams.push(ends[0].0.y.abs());
        // The rows publish in the lot's chunk, each arc's piece by its flag.
        let rows: Vec<f32> = c
            .lot_edges
            .publication()
            .chunks
            .values()
            .flat_map(|k| k.rows())
            .collect();
        let arcs = rows
            .chunks(STRIDE)
            .filter(|row| row[15] < edging::KIND_GRAVEL)
            .filter(|row| row[14] as u32 & edging::FLAG_ARC != 0)
            .count();
        assert!(arcs > 0 && arcs == stretches.iter().filter(|s| s.curve).count());
    }
    // The seam moves out with the sidewalk.
    assert!(
        (seams[1] - seams[0] - 1.5).abs() < 0.02 && (seams[2] - seams[0] - 2.5).abs() < 0.02,
        "{seams:?}"
    );
}

// A placed lot's rows deep on its level pad stand at its height with no tilt (its paving's outer
// two metres lie on the graded tie-in since round K2: the pack's kerb mesh, whose bounds took
// the pad to the lot line, is gone), a load plans them bit for bit again, and a demolition
// clears its chunk.
#[test]
fn a_placed_lots_edges_survive_a_load_and_go_with_the_lot() {
    let mut c = core();
    let id = register_lot(&mut c);
    c.place_service_building_internal(&id, 0.0, -30.0).unwrap();
    built(&mut c);
    let publication = c.lot_edges.publication();
    let rows: Vec<f32> = publication.chunks.values().flat_map(|k| k.rows()).collect();
    assert!(rows.len() >= 3 * STRIDE);
    let site = &c.allocator.building_sites[0];
    for row in rows.chunks(STRIDE) {
        // A piece deep on the pad stands on it.
        if deep_on_pad(row, &site.footprint_world) {
            assert!(
                (row[7] - site.support_height_m).abs() < 1e-3 && row[4].abs() < 1e-4,
                "{row:?}"
            );
        }
    }
    let bits = |p: &crate::simulation::buildings::lot_rows::RowsPublication| {
        p.chunks
            .iter()
            .map(|(k, chunk)| {
                (
                    *k,
                    chunk.rows().iter().map(|f| f.to_bits()).collect::<Vec<_>>(),
                )
            })
            .collect::<Vec<_>>()
    };
    let path = temp_save_path("lot-edges");
    c.save_game_settled_at(path.to_str().unwrap(), None, 0)
        .unwrap();
    c.load_game_internal(path.to_str().unwrap()).unwrap();
    c.prepare_site_queries();
    c.build_lot_edges();
    assert_eq!(
        bits(&c.lot_edges.publication()),
        bits(&publication),
        "a load plans the same edges"
    );
    std::fs::remove_file(path).unwrap();
    assert!(c.bulldoze_building(0));
    built(&mut c);
    assert!(
        c.lot_edges
            .publication()
            .chunks
            .values()
            .all(|chunk| chunk.is_empty())
    );
}

// Placing and removing a lot marks it, the lots touching it and those with an edge off their
// pad within the graded change's reach (`GRADED_CHANGE_REACH_M`), not a lot beyond; a road edit
// marks the lots its pieces meet and the ground's reach around them, not the city.
#[test]
fn edits_mark_only_the_lots_they_touch() {
    let mut c = core();
    let id = wide_lot(&mut c);
    // Two lots paved to their shared line at x = -30; one beyond the graded reach of anything
    // placed at x = 0.
    for x in [-40.0, -20.0, 100.0] {
        c.place_service_building_internal(&id, x, -30.0).unwrap();
    }
    built(&mut c);
    assert!(!c.lot_edges.has_dirty());
    let [west, middle, far] = [0, 1, 2].map(|i| handle(&c, i));
    c.place_service_building_internal(&id, 0.0, -30.0).unwrap();
    c.publish_pending_building_site_changes();
    let placed = handle(&c, 3);
    let marked = c.lot_edges.marked();
    assert!(
        marked.contains(&placed) && marked.contains(&middle),
        "{marked:?}"
    );
    assert!(!marked.contains(&far), "{marked:?}");
    c.prepare_site_queries();
    c.build_lot_edges();
    assert!(c.bulldoze_building(3));
    c.publish_pending_building_site_changes();
    let marked = c.lot_edges.marked();
    assert!(
        marked.contains(&placed) && marked.contains(&middle),
        "{marked:?}"
    );
    assert!(!marked.contains(&far), "{marked:?}");
    c.prepare_site_queries();
    c.build_lot_edges();
    // A road of its own behind the west lot meets it, and is beyond the far lot's reach.
    commit(&mut c, (-60.0, -45.0), (-60.0, -120.0));
    let marked = c.lot_edges.marked();
    assert!(
        marked.contains(&west) && !marked.contains(&far),
        "{marked:?}"
    );
    c.prepare_site_queries();
    c.build_lot_edges();
    // A road far from every lot marks none of them.
    commit(&mut c, (-100.0, -220.0), (100.0, -220.0));
    let marked = c.lot_edges.marked();
    assert!(
        ![west, middle, far].iter().any(|b| marked.contains(b)),
        "{marked:?}"
    );
}

// The order lots are placed in changes none of their edges, and two lots whose paving meets on a
// shared line have none between them.
#[test]
fn lots_paved_to_a_shared_line_have_no_kerb_between_them_in_either_order() {
    let plan = |order: [f32; 2]| {
        let mut c = core();
        let id = wide_lot(&mut c);
        for x in order {
            c.place_service_building_internal(&id, x, -30.0).unwrap();
        }
        built(&mut c);
        let mut by_place: Vec<(i64, Vec<EdgeStretch>)> = (0..2)
            .map(|i| {
                let x = c.allocator.buildings[i].center_x;
                (x.round() as i64, c.lot_edge_stretches(handle(&c, i)))
            })
            .collect();
        by_place.sort_by_key(|(x, _)| *x);
        // The shared line lies between the two centres.
        let line = (by_place[0].0 + by_place[1].0) as f32 * 0.5;
        for (_, stretches) in &by_place {
            for s in stretches {
                let shared = (s.from[0] - line).abs() < 0.05 && (s.to[0] - line).abs() < 0.05;
                assert!(!shared, "a kerb on the shared line: {s:?}");
            }
        }
        format!("{by_place:?}")
    };
    assert_eq!(plan([-20.0, 0.0]), plan([0.0, -20.0]));
}

// A terrain stroke's ground change (its graded base record, `record_graded_base_edit`) marks
// the lots with an edge off their pad in its rectangle only. (The stroke's end then re-grades
// every road, `finish_terrain_authoring_edit`, whose records mark every lot along them: a
// finding of round K1, not this rule.)
#[test]
fn a_terrain_strokes_ground_change_marks_the_lots_in_its_rectangle() {
    let mut c = core();
    let id = wide_lot(&mut c);
    for x in [-60.0, 60.0] {
        c.place_service_building_internal(&id, x, -30.0).unwrap();
    }
    built(&mut c);
    let [west, east] = [0, 1].map(|i| handle(&c, i));
    assert!(!c.lot_edges.has_dirty());
    // Behind the west lot, whose back edge is off its pad.
    let back = c.allocator.building_sites[0].bounds();
    c.record_graded_base_edit([
        -75.0,
        f64::from(back.1) - 10.0,
        -45.0,
        f64::from(back.1) + 1.0,
    ]);
    let marked = c.lot_edges.marked();
    assert_eq!(marked, vec![west], "east {east}");
    // A change on neither lot's ground marks neither.
    c.prepare_site_queries();
    c.build_lot_edges();
    c.record_graded_base_edit([-20.0, -200.0, 20.0, -150.0]);
    assert!(c.lot_edges.marked().is_empty());
}

// Each building's rows as the K1 store laid them: every stretch read from the visible surface
// through one gather over all of them, the pad deep or not. The store's rows must equal these
// bit for bit (`RENDER-83` round K2: a stretch deep on the pad stands at its support height).
fn rows_read_everywhere(c: &SimCore, id: u64) -> Vec<u32> {
    // The mouths' rows stand on the road, read from no surface.
    let mut mouths = Vec::new();
    edging::mouths::mouth_rows(&c.lot_mouths(id), &mut mouths);
    let stretches = c.lot_edge_stretches(id);
    let Some(([x, z], reach)) = edging::edge_gather_square(&stretches) else {
        return mouths.iter().map(|f| f.to_bits()).collect();
    };
    let index = c
        .allocator
        .building_handles
        .resolve(crate::simulation::core::handles::Handle::from_bits(id))
        .unwrap();
    let pad = &c.allocator.building_sites[index].footprint_world;
    let on_pad = |[x, z]: [f32; 2]| {
        let p = Vector2::new(x, z);
        crate::simulation::buildings::allocator::site_footprint_contains(pad, p)
            || c.allocator.any_site_hold_at(p)
    };
    let mut rows = Vec::new();
    c.with_graded_surface(|surface, scratch| {
        surface.gather_near(x, z, reach, scratch);
        let height = |_: usize, x: f32, z: f32| {
            surface.surface_height_near(f64::from(x), f64::from(z), scratch) as f32
        };
        edging::edge_rows(&stretches, height, on_pad, &mut rows);
    });
    rows.extend(mouths);
    rows.iter().map(|f| f.to_bits()).collect()
}

fn publication_bits(c: &SimCore) -> Vec<((i32, i32), Vec<u32>)> {
    c.lot_edges
        .publication()
        .chunks
        .iter()
        .map(|(k, chunk)| (*k, chunk.rows().iter().map(|f| f.to_bits()).collect()))
        .collect()
}

// On a 1:8 rise: a placement and a demolition mark only the lots whose edges the change can
// move (touching sites, pieces off pad within the graded selection's reach of the change), and
// planning just those publishes what planning every lot again does; the rows of every lot equal
// those read from the surface everywhere, the pad's deep stretches included.
#[test]
fn a_site_change_replans_exactly_the_lots_whose_edges_it_can_move() {
    let mut c =
        SimCore::new(WorldConfig::new(512.0, 512.0, 16.0, 10.0).with_terrain_resolution(2.0));
    c.treasury.balance = 1_000_000.0;
    for _ in 0..12 {
        c.slope_terrain_internal(
            Vector2::new(0.0, 30.0),
            140.0,
            Vector2::new(0.0, -5.0),
            0.0,
            Vector2::new(0.0, 65.0),
            9.0,
            20.0,
        );
    }
    commit(&mut c, (-150.0, 0.0), (150.0, 0.0));
    let id = wide_lot(&mut c);
    for x in [-80.0, -40.0, -20.0, 20.0, 40.0, 80.0] {
        c.place_service_building_internal(&id, x, 30.0).unwrap();
    }
    built(&mut c);
    let drain = |c: &mut SimCore| {
        while c.lot_edges.has_dirty() {
            c.build_lot_edges();
        }
    };
    drain(&mut c);
    for i in 0..c.allocator.buildings.len() {
        let id = handle(&c, i);
        let stored: Vec<u32> = c
            .plan_lot_edges(vec![id])
            .remove(0)
            .0
            .2
            .iter()
            .map(|f| f.to_bits())
            .collect();
        assert_eq!(stored, rows_read_everywhere(&c, id), "building {i}");
    }
    for step in ["place", "remove"] {
        if step == "place" {
            c.place_service_building_internal(&id, 0.0, 30.0).unwrap();
        } else {
            assert!(c.bulldoze_building(c.allocator.buildings.len() - 1));
        }
        c.publish_pending_building_site_changes();
        let marked = c.lot_edges.marked().len();
        assert!(marked <= 4, "{step}: the lot and its two neighbours, {marked} marked");
        c.prepare_site_queries();
        drain(&mut c);
        let incremental = publication_bits(&c);
        c.mark_all_lot_edges();
        drain(&mut c);
        assert_eq!(incremental, publication_bits(&c), "{step}");
    }
}

// The asset editor's preview (`editor_lot_payload`'s `edge_rows`) is the game's: the bundled
// small and medium lots placed on a street plan the same stretches, in the lot's own frame, as
// the editor plans on the flat lot with its assumed street, and the editor's rows are those
// stretches laid on level ground. (The placed lots stand on a graded tie-in at their back, so
// their pieces there follow the ground; the stretches are what a flat lot shares.)
#[test]
fn the_editor_previews_the_edges_a_placed_lot_plans() {
    use crate::simulation::buildings::allocator::building_local_xz_pos;
    for toml in [
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../godot/bootstrap/mods/parking/assets/building.parking.small_lot/asset.toml"
        )),
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../godot/bootstrap/mods/parking/assets/building.parking.medium_lot/asset.toml"
        )),
    ] {
        let mut c = street(1.5);
        let id = register_lot_toml(&mut c, toml);
        c.place_service_building_internal(&id, 0.0, -30.0).unwrap();
        built(&mut c);
        let building = c.allocator.buildings[0].clone();
        let manifest = c.allocator.registry.get(&id).unwrap().manifest.clone();
        let forward = manifest.building_frontage_forward();
        let params = crate::simulation::parking::validation::editor_params(&manifest).unwrap();
        let bounds: Vec<f32> = (manifest.mesh_parts.iter())
            .flat_map(|p| p.imported_bounds.unwrap_or_default().into_iter().flatten())
            .collect();
        let at = |x: f32, z: f32| building_local_xz_pos(&building, [x, 0.0, z], forward);
        let (o, x_axis, z_axis) = (at(0.0, 0.0), at(1.0, 0.0) - at(0.0, 0.0), at(0.0, 1.0) - at(0.0, 0.0));
        let local = |p: [f32; 2]| {
            let d = v(p) - o;
            [d.dot(x_axis), d.dot(z_axis)]
        };
        // Each stretch's ends in the asset's frame, how each is cut and how far it is down.
        let look = |s: &EdgeStretch, world: bool| {
            let ends = [s.from, s.to].map(|p| if world { local(p) } else { p });
            let cut = s.ends.map(|end| match end {
                EdgeEnd::Free => [9.0, 9.0],
                EdgeEnd::Corner { mitre_m } => [mitre_m, 9.0],
                EdgeEnd::Joint { mitre_m, sunk_m, .. } => [mitre_m, sunk_m],
            });
            [ends[0], ends[1], cut[0], cut[1]]
        };
        let game: Vec<_> = c.lot_edge_stretches(handle(&c, 0)).iter().map(|s| look(s, true)).collect();
        let stretches = crate::simulation::parking::validation::editor_lot_edges(&params, &bounds);
        let editor: Vec<_> = stretches.iter().map(|s| look(s, false)).collect();
        assert!(!editor.is_empty() && stretches.iter().any(|s| s.curve));
        assert_eq!(game.len(), editor.len());
        for theirs in &editor {
            let off = |ours: &[[f32; 2]; 4]| {
                let pairs = ours.iter().flatten().zip(theirs.iter().flatten());
                pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
            };
            assert!(game.iter().any(|ours| off(ours) < 5.0e-3), "{theirs:?} is not in {game:?}");
        }
        let payload = crate::simulation::parking::validation::editor_lot_payload(&params, &bounds);
        let mut level = Vec::new();
        edging::edge_rows(&stretches, |_, _, _| 0.0, |_| true, &mut level);
        let rows: Vec<f32> = (payload["edge_rows"].as_array().unwrap().iter())
            .map(|v| v.as_f64().unwrap() as f32)
            .collect();
        assert_eq!(rows, level);
    }
}

// The rendered stills' street (`RENDER-83` round K2): a level street with a cross street, the
// bundled small and medium lots side by side, a small lot on the corner, the Kuopio houses 1
// and 2 with their drives and the setback grocery (`BUILD-07`; asset folders under `METRUM_K2_KUOPIO`, registered
// in pack `kuopio` with their lod0 bounds), and across the street a 1:8 rise with a house and a
// small lot on it. Writes `edges.sqlite` and `edges.json` (each building's asset, lot centre and
// facing) into `METRUM_K2_OUT`.
#[test]
#[ignore = "manual fixture for rendered paving edge stills; requires METRUM_K2_KUOPIO and METRUM_K2_OUT"]
fn write_the_edge_still_save() {
    let var = |name| std::env::var(name).unwrap_or_else(|_| panic!("{name} is required"));
    let (kuopio, out) = (var("METRUM_K2_KUOPIO"), var("METRUM_K2_OUT"));
    let mut c =
        SimCore::new(WorldConfig::new(1024.0, 1024.0, 16.0, 10.0).with_terrain_resolution(2.0));
    c.treasury.balance = 100_000_000.0;
    // A 1:8 rise north of the street's west half.
    for _ in 0..12 {
        c.slope_terrain_internal(
            Vector2::new(-150.0, 35.0),
            80.0,
            Vector2::new(-150.0, -5.0),
            0.0,
            Vector2::new(-150.0, 75.0),
            10.0,
            20.0,
        );
    }
    commit(&mut c, (-260.0, 0.0), (220.0, 0.0));
    commit(&mut c, (120.0, -160.0), (120.0, 160.0));
    let mut kuopio_ids = Vec::new();
    for (asset, bounds) in [
        ("building.residential.house_1", [[-5.35, 0.0, -7.04], [5.35, 9.562, 7.04]]),
        ("building.residential.house_2", [[-4.54, 0.0, -7.49], [4.54, 9.562, 7.49]]),
        ("building.commercial.grocery_store_1", [[-17.5, 0.0, -10.59], [17.5, 5.719, 10.59]]),
    ] {
        let dir = std::path::Path::new(&kuopio).join(asset);
        let text = std::fs::read_to_string(dir.join("asset.toml")).unwrap();
        let mut manifest = crate::assets::AssetManifest::from_str(&text).unwrap();
        manifest.mesh_parts[0].imported_bounds = Some(bounds);
        let id = manifest.qualified_id("kuopio");
        c.allocator
            .registry
            .register("kuopio", manifest, dir.to_string_lossy().into_owned());
        kuopio_ids.push(id);
    }
    let small = register_lot(&mut c);
    let medium = register_lot_toml(
        &mut c,
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../godot/bootstrap/mods/parking/assets/building.parking.medium_lot/asset.toml"
        )),
    );
    // The road edge whose middle lies nearest `at`.
    let edge_near = |c: &SimCore, at: Vector2| {
        (0..c.region_graph.edge_count())
            .min_by(|&a, &b| {
                let d = |e| {
                    crate::simulation::buildings::allocator::BuildingAllocator::sample_pos_on_edge(
                        &c.region_graph,
                        e,
                        0.5,
                    )
                    .distance_to(at)
                };
                d(a).total_cmp(&d(b))
            })
            .unwrap()
    };
    let main_west = edge_near(&c, Vector2::new(-70.0, 0.0));
    // A zoned asset on the free parcel holding `at` of a Street stroke of its land use on the
    // side of `edge` holding `at`, one station's frontage long (`street_scene::zone_side_at`;
    // the cells' authored parcel of its lot size before `PARCEL-12` round p12-P1-7).
    let zoned = |c: &mut SimCore, edge: usize, at: Vector2, asset: &str| -> Result<(), String> {
        use crate::nodes::sim::core::street_scene::{
            free_parcel_at, kind_land_use, place_on_free_parcel, station_width, zone_side_at,
        };
        let land_use = kind_land_use(c, asset).ok_or("not a zoned asset")?;
        let width = station_width(c, asset);
        zone_side_at(c, edge, at, width, land_use);
        let key = free_parcel_at(c, at).ok_or("no free parcel holds the point")?;
        place_on_free_parcel(c, asset, key).map_err(|e| format!("spawn: {e}"))?;
        c.publish_pending_building_site_changes();
        Ok(())
    };
    for (asset, x, z) in [
        (kuopio_ids[0].clone(), 0.0, -25.0),
        (kuopio_ids[1].clone(), 22.0, -25.0),
        (kuopio_ids[2].clone(), 70.0, -30.0),
        (kuopio_ids[1].clone(), -150.0, 25.0),
    ] {
        if let Err(error) = zoned(&mut c, main_west, Vector2::new(x, z), &asset) {
            eprintln!("K2_STILL no {asset} at {x} {z}: {error}");
        }
    }
    for (asset, x, z) in [
        (&small, -60.0, -30.0),
        (&medium, -39.0, -35.0),
        (&small, 100.0, -30.0),
        (&small, -110.0, 30.0),
    ] {
        if let Err(error) = c.place_service_building_internal(asset, x, z) {
            eprintln!("K2_STILL no {asset} at {x} {z}: {error:?}");
        }
    }
    for b in 0..c.allocator.buildings.len() {
        c.complete_construction_site(b);
    }
    crate::nodes::simulation_node::vegetation_api::publish_yards(&mut c);
    c.prepare_site_queries();
    c.publish_pending_building_site_changes();
    c.build_snapshot();
    eprintln!("K2_STILL cars {}", c.parking.fill_test_fleet());
    let out = std::path::Path::new(&out);
    std::fs::create_dir_all(out).unwrap();
    c.save_game_settled_at(out.join("edges.sqlite").to_str().unwrap(), None, 0)
        .expect("the still street saves");
    let rows: Vec<_> = (0..c.allocator.buildings.len())
        .map(|b| {
            let building = &c.allocator.buildings[b];
            serde_json::json!({ "asset": building.asset_id, "centre": [building.center_x, building.center_y],
                "facing": [building.facing_dir.x, building.facing_dir.y],
                "support": c.allocator.building_sites[b].support_height_m })
        })
        .collect();
    eprintln!("K2_STILL buildings {rows:?}");
    std::fs::write(out.join("edges.json"), serde_json::json!({ "buildings": rows }).to_string())
        .unwrap();
}
