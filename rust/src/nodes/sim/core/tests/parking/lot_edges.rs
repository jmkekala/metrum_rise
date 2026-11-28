// SPDX-License-Identifier: GPL-3.0-or-later

//! Paving edges on placed lots (`RENDER-83`): the road clip at every sidewalk width, the rows on
//! the ground, a load, a demolition, and which edits mark which buildings.

use super::*;
use crate::assets::SiteSurfaceEdge;
use crate::simulation::buildings::allocator::edging::{self, EdgeEnd, EdgeStretch, STRIDE};
use crate::simulation::network::graph::SidewalkWidths;
use crate::simulation::network::road_types::RoadAttributes;
use godot::prelude::Vector2;

fn handle(c: &SimCore, index: usize) -> u64 {
    c.allocator.building_handles.handle(index).to_bits()
}

// A 1+1 street along x at z = 0 with sidewalks `width` metres wide on both sides.
fn street(width: f32) -> SimCore {
    let mut c =
        SimCore::new(WorldConfig::new(512.0, 512.0, 16.0, 10.0).with_terrain_resolution(2.0));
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
    c.adopt_pending_cell_lots();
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
        "/../godot/bootstrap/mods/parking/assets/building.parking.small_lot/asset.toml"
    ))
    .replace(
        "[[-8.5, -10.0], [8.5, -10.0], [8.5, 10.0], [-8.5, 10.0]]",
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

// The free ends of `stretches` that lie at a road: each with the unit direction out of its
// stretch there.
fn road_ends(c: &SimCore, stretches: &[EdgeStretch]) -> Vec<(Vector2, Vector2)> {
    stretches
        .iter()
        .flat_map(|s| {
            let d = (v(s.to) - v(s.from)).normalized();
            [(v(s.from), -d, s.ends[0]), (v(s.to), d, s.ends[1])]
        })
        .filter(|&(p, d, end)| end == EdgeEnd::Free && on_road(c, p + d * 0.06))
        .map(|(p, d, _)| (p, d))
        .collect()
}

// The bundled small lot on a street with 1.5, 3 and 4 m sidewalks: a kerb on the back and both
// sides, none along the front where the paving meets the sidewalk, and both sides stop exactly
// at the roadbed's outer seam, wherever the wider sidewalk puts it.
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
            stretches.len(),
            3,
            "back and sides at {width} m: {stretches:#?}"
        );
        assert!(stretches.iter().all(|s| s.kind == SiteSurfaceEdge::Kerb));
        // No stone on the road, sidewalk or its kerb.
        for s in &stretches {
            // Every point at least a centimetre from the ends, which lie on the seam.
            let length = v(s.to).distance_to(v(s.from));
            for t in 0..=20 {
                let along = 0.01 + (length - 0.02) * (t as f32 / 20.0);
                let p = v(s.from) + (v(s.to) - v(s.from)).normalized() * along + v(s.inward) * 0.02;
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
        // The rows publish in the lot's chunk; the two seam ends are tapers.
        let rows: Vec<f32> = c
            .lot_edges
            .publication()
            .chunks
            .values()
            .flat_map(|k| k.rows())
            .collect();
        let tapers = rows
            .chunks(STRIDE)
            .filter(|row| row[14] as u32 & (edging::FLAG_START_LOW | edging::FLAG_END_LOW) != 0)
            .count();
        assert_eq!(tapers, 2);
    }
    // The seam moves out with the sidewalk.
    assert!(
        (seams[1] - seams[0] - 1.5).abs() < 0.02 && (seams[2] - seams[0] - 2.5).abs() < 0.02,
        "{seams:?}"
    );
}

// A placed lot's rows stand on its level pad with no tilt, a load plans them bit for bit again,
// and a demolition clears its chunk.
#[test]
fn a_placed_lots_edges_survive_a_load_and_go_with_the_lot() {
    let mut c = core();
    let id = register_lot(&mut c);
    c.place_service_building_internal(&id, 0.0, -30.0).unwrap();
    built(&mut c);
    let publication = c.lot_edges.publication();
    let rows: Vec<f32> = publication.chunks.values().flat_map(|k| k.rows()).collect();
    assert!(rows.len() >= 3 * STRIDE);
    let support = c.allocator.building_sites[0].support_height_m;
    for row in rows.chunks(STRIDE) {
        if row[14] as u32 & edging::FLAG_ON_PAD != 0 {
            assert!(
                (row[7] - support).abs() < 1e-3 && row[4].abs() < 1e-4,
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
