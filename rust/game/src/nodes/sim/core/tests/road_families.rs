// SPDX-License-Identifier: GPL-3.0-or-later

//! The remaining road families on the reference harness (`ROAD-68-F` part 2), flat and on its
//! 2.5% slope: bridge decks and tunnel road pieces where they meet grounded roads at a junction's
//! node piece or a pass-through's span mouth, and roads without sidewalks (shoulders) at a T. The
//! published road chunks, skirts and bridge concrete included, are watertight as `terrain_seams`
//! measures the reference junctions: a bridge's fascias (`TERRAIN-07-B`) close its deck's sides
//! against the deck edge and the slab, a structure's free end is capped and a bridge's mouth
//! shared with a grounded piece is closed below its slab by the abutment face (`TERRAIN-07-C`). The
//! terrain side of structures (abutments and portals) is `TERRAIN-07`'s, so the terrain is not
//! checked here.

use super::road_edit_order_fixtures::{ARM_M, Stroke, committed};
use super::road_mesh_seams_fixtures::open_road_edges_where;
use super::*;
use crate::nodes::sim::core::road_commit::RoadCommitRequest;
use crate::simulation::network::graph::SidewalkSides;
use crate::simulation::network::lanes::LaneType;
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::network::roadbed::{PieceId, RoadVec3};
use crate::simulation::network::types::{EdgeClass, TransitFlags};
use godot::prelude::Vector2;
use std::collections::HashSet;

const THROUGH: Stroke = ([Vector2::new(-ARM_M, 0.0), Vector2::new(ARM_M, 0.0)], 1);
const SIDE: Stroke = ([Vector2::ZERO, Vector2::new(0.0, ARM_M)], 1);
const ON: Stroke = (
    [Vector2::new(ARM_M, 0.0), Vector2::new(2.0 * ARM_M, 0.0)],
    1,
);

// The live edge whose far end, away from the origin, lies at `end`.
fn edge_ending_at(core: &SimCore, end: Vector2) -> usize {
    let graph = &core.region_graph;
    (0..graph.edge_count())
        .find(|&edge| {
            let edge = graph.edge(edge);
            !edge.deleted
                && [edge.start_node, edge.end_node].iter().any(|&node| {
                    let pos = graph.node(graph.get_valid_node(node)).pos;
                    Vector2::new(pos.x, pos.z) == end
                })
        })
        .expect("the stroke's edge")
}

// Makes `edges` roads without sidewalks. No tool authors one (the road tool's strokes always
// carry sidewalks; saves may hold them), so the test changes the graph and recompiles the
// closure as an edit would.
fn without_sidewalks(core: &mut SimCore, edges: &[usize]) {
    let mut nodes = HashSet::new();
    for &edge in edges {
        let edge = core.region_graph.edge_mut(edge);
        edge.allowed_types = TransitFlags::CAR;
        edge.sidewalks = crate::simulation::network::graph::SidewalkSides::NONE;
        nodes.extend([edge.start_node, edge.end_node]);
    }
    let graph = &mut core.region_graph;
    graph.rebuild_intersection_clips();
    graph.finalize_junction_endpoint_profiles(&nodes, Some(&core.heightmap), &mut HashSet::new());
    core.transit_network
        .mark_surface_dirty_for_nodes(&core.region_graph, &nodes);
    core.transit_network
        .roadbed
        .compile_dirty(&core.region_graph);
}

// The XZ points of structure `edge`'s mouth rows where it meets another piece, without its free
// end's (a road end without a piece, which its cap closes), and its collars' and its lining
// shell's outer edges (`ROAD-61`): the edges of one collar or shell face that are no lining
// face's, which meet the terrain (a collar's bottom edges, the shell's feet and its ends in a
// buried end row's plane).
type StructureEnds = (Vec<Vec<(f64, f64)>>, Vec<[RoadVec3; 2]>);

fn structure_ends(core: &SimCore, edge: usize) -> StructureEnds {
    let graph = &core.region_graph;
    let roadbed = &core.transit_network.roadbed;
    let span = roadbed.span_piece(edge).expect("the structure's span");
    let record = graph.edge(edge);
    let free = |node: u32| {
        let node = graph.get_valid_node(node);
        graph.node_adjacency(node).len() == 1 && roadbed.node_piece(node).is_none()
    };
    let rows = [
        (record.start_node, span.start_mouth()),
        (record.end_node, span.end_mouth()),
    ]
    .iter()
    .filter(|(node, _)| !free(*node))
    .map(|(_, mouth)| mouth.vertices.iter().map(|p| (p.x, p.z)).collect())
    .collect();
    let mesh = span.mesh();
    let mut uses = std::collections::BTreeMap::new();
    for (list, structure) in [
        (mesh.collar_triangles(), true),
        (mesh.shell_triangles(), true),
        (mesh.lining_triangles(), false),
    ] {
        for triangle in list {
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                let edge = [triangle[a], triangle[b]];
                let entry = uses.entry([edge[0].min(edge[1]), edge[0].max(edge[1])]);
                let (faces, lining) = entry.or_insert((0, false));
                *faces += u32::from(structure);
                *lining |= !structure;
            }
        }
    }
    let outer = uses
        .into_iter()
        .filter(|&(_, (faces, lining))| faces == 1 && !lining)
        .map(|(edge, _)| edge.map(|v| mesh.lining_point(v)))
        .collect();
    (rows, outer)
}

// The family cases: strokes, the stroke ends whose edges change, and the class they take
// (`set_edge_class_internal`'s code), or `None` for roads without sidewalks (with no end, the
// strokes alone).
type Case = (&'static str, Vec<Stroke>, Vec<Vector2>, Option<u8>);

fn cases() -> Vec<Case> {
    let (west, east) = (THROUGH.0[0], THROUGH.0[1]);
    let (side, on) = (SIDE.0[1], ON.0[1]);
    vec![
        ("bridge_t", vec![THROUGH, SIDE], vec![side], Some(1)),
        ("bridge_continuation", vec![THROUGH, ON], vec![on], Some(1)),
        ("tunnel_t", vec![THROUGH, SIDE], vec![side], Some(2)),
        ("tunnel_continuation", vec![THROUGH, ON], vec![on], Some(2)),
        ("rural_side_road", vec![THROUGH, SIDE], vec![side], None),
        ("rural_t", vec![THROUGH, SIDE], vec![west, east, side], None),
        // A two-lane road end continued straight by a four-lane road: a layout with D4 tapers.
        ("widening", vec![THROUGH, (ON.0, 2)], vec![], None),
    ]
}

#[test]
fn structure_and_rural_road_chunks_are_watertight() {
    let mut failures = Vec::new();
    for sloped in [false, true] {
        for (name, strokes, ends, class) in cases() {
            let order: Vec<usize> = (0..strokes.len()).collect();
            let mut core = committed(&strokes, &order, sloped);
            let edges: Vec<_> = ends.iter().map(|&end| edge_ending_at(&core, end)).collect();
            match class {
                Some(class) => {
                    core.set_edge_class_internal(edges[0] as i32, class);
                    let want = if class == 1 {
                        EdgeClass::Bridge
                    } else {
                        EdgeClass::Tunnel
                    };
                    assert_eq!(core.region_graph.edge(edges[0]).class, want, "{name}");
                }
                None if !edges.is_empty() => without_sidewalks(&mut core, &edges),
                None => {}
            }
            // Publish the edit's pieces, as the frame after it does.
            core.precompute_road_mesh_data();
            let roadbed = &core.transit_network.roadbed;
            assert!(roadbed.is_current(), "{name}/{sloped}");
            assert!(roadbed.failed_nodes().is_empty(), "{name}/{sloped}");
            // A structure that ends without a continuation is capped there (`TERRAIN-07-C`). At
            // a mouth row it shares with a grounded piece, a bridge's slab end edge is closed by
            // its abutment face, whose bottom edge is a skirt bottom across the row that the
            // terrain's abutment wall continues to the graded ground; the fascias, the abutment
            // face and the grounded piece's skirts end in vertical edges on the row's corner
            // lines, of different depths (T-vertices on one line, no gap). A tunnel is lined, its
            // walls on its deck's sides (`ROAD-61`), and its collar's bottom edges meet the
            // terrain, as do its lining shell's feet and ends (round R8b). Everything else is
            // watertight.
            let (rows, outer_edges) = match class {
                Some(_) => structure_ends(&core, edges[0]),
                None => Default::default(),
            };
            let problems = open_road_edges_where(&mut core, |skirt_bottom, a, b| {
                // Chunk vertices are the pieces' f64 positions rounded to f32 in the chunk frame.
                let near = |p: (f64, f64, f64), (x, z): (f64, f64)| {
                    (x - p.0).abs() < 1e-4 && (z - p.2).abs() < 1e-4
                };
                let on_row = |row: &Vec<(f64, f64)>, p| row.iter().any(|&q| near(p, q));
                let on_both = |row: &Vec<(f64, f64)>| on_row(row, a) && on_row(row, b);
                let vertical = (a.0, a.2) == (b.0, b.2);
                // On a collar's or the shell's outer edge, which chunk lines may split.
                let on_outer = |p: (f64, f64, f64)| {
                    outer_edges.iter().any(|&[s, t]| {
                        let d = t - s;
                        let along = ((p.0 - s.x) * d.x + (p.1 - s.y) * d.y + (p.2 - s.z) * d.z)
                            / d.length_squared();
                        let closest = s + d * along.clamp(0.0, 1.0);
                        near(p, (closest.x, closest.z)) && (p.1 - closest.y).abs() < 1e-3
                    })
                };
                ((skirt_bottom || vertical) && rows.iter().any(on_both))
                    || (on_outer(a) && on_outer(b))
            });
            if !problems.is_empty() {
                failures.push(format!(
                    "{name}/{sloped}: {} problems\n  {}",
                    problems.len(),
                    problems[..problems.len().min(12)].join("\n  ")
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// Every published piece's vertices by owner: what an undo must put back bitwise.
fn piece_positions(core: &SimCore) -> Vec<(PieceId, Vec<[u64; 3]>)> {
    let roadbed = &core.transit_network.roadbed;
    let graph = &core.region_graph;
    let spans = (0..graph.edge_count()).map(PieceId::Span);
    let nodes = (0..graph.node_count() as u32).map(PieceId::Node);
    spans
        .chain(nodes)
        .filter_map(|id| {
            let mesh = roadbed.piece_mesh(id)?;
            let bits = mesh
                .positions()
                .iter()
                .map(|p| [p.x, p.y, p.z].map(f64::to_bits));
            Some((id, bits.collect()))
        })
        .collect()
}

// `TERRAIN-07-C` structure-end acceptance (T22 3 (a)): a bridge and a tunnel drawn in play from a
// road, at a T's side road end (a node piece's mouth) and straight on from the through road's end
// (a pass-through's shared mouth row), flat and sloped, commit through the player's path: the
// grounded piece closes its chains across the structure's mouth with a wall run, so the exact
// cut's loops join and question 19's `roadbed_chain_open_end` rejection is gone. Undo puts the
// graph and every piece back.
#[test]
fn a_bridge_and_a_tunnel_drawn_from_a_road_commit_and_undo() {
    let cases = [
        (
            "side_road_end",
            vec![THROUGH, SIDE],
            SIDE.0[1],
            Vector2::new(0.0, 2.0 * ARM_M),
        ),
        ("straight_on", vec![THROUGH], THROUGH.0[1], ON.0[1]),
    ];
    for sloped in [false, true] {
        for (rise, class) in [(6.0, EdgeClass::Bridge), (-6.0, EdgeClass::Tunnel)] {
            for (name, strokes, from, to) in &cases {
                let case = format!("{name}/{class:?}/{sloped}");
                let order: Vec<usize> = (0..strokes.len()).collect();
                let mut core = committed(strokes, &order, sloped);
                core.benchmark_mode = false;
                core.precompute_road_mesh_data();
                let (edges, pieces) = (core.region_graph.edge_count(), piece_positions(&core));
                let at = |core: &SimCore, point: Vector2, rise: f32| {
                    Vector3::new(
                        point.x,
                        core.get_world_surface_height_internal(point) + rise,
                        point.y,
                    )
                };
                let points = vec![at(&core, *from, 0.0), at(&core, *to, rise)];
                let outcome = core.commit_road(
                    RoadCommitRequest {
                        points,
                        fwd_lanes: 1,
                        bkw_lanes: 1,
                        snap_to_existing_roads: true,
                        // Only the tunnel intent makes a tunnel (`ROAD-61` round R8f).
                        profile: crate::simulation::network::road_edit::RoadProfile::from_tunnel(class == EdgeClass::Tunnel),
                        median: None,
                        parking: crate::simulation::network::graph::RoadParking::NONE,
                        attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
                        preview: None,
                    },
                    std::time::Instant::now(),
                    Default::default(),
                );
                assert!(outcome.committed, "{case}: {}", outcome.rejection);
                let structure = edge_ending_at(&core, *to);
                assert_eq!(core.region_graph.edge(structure).class, class, "{case}");
                core.precompute_road_mesh_data();
                let roadbed = &core.transit_network.roadbed;
                assert!(
                    roadbed.is_current() && roadbed.failed_nodes().is_empty(),
                    "{case}"
                );
                let walls = (0..core.region_graph.edge_count())
                    .map(PieceId::Span)
                    .chain((0..core.region_graph.node_count() as u32).map(PieceId::Node))
                    .filter_map(|id| roadbed.piece_mesh(id))
                    .map(|mesh| mesh.wall_runs().len())
                    .sum::<usize>();
                assert_eq!(
                    walls, 1,
                    "{case}: one wall run closes the structure's mouth"
                );
                assert!(core.undo_action_internal(), "{case}");
                core.precompute_road_mesh_data();
                assert_eq!(core.region_graph.edge_count(), edges, "{case}");
                assert!(structure >= edges || core.region_graph.edge(structure).deleted);
                assert!(
                    piece_positions(&core) == pieces,
                    "{case}: undo restores every piece"
                );
            }
        }
    }
}

// A rural road type's attributes (`ROAD-101`): 100 km/h, no sidewalks, zoning off.
fn rural() -> RoadAttributes {
    RoadAttributes::from_tool(100, 0, false, true).unwrap()
}

// Commits one 1 + 1 stroke between `ends` through the road tool's path with `attributes`.
fn commit_with(core: &mut SimCore, ends: [Vector2; 2], attributes: RoadAttributes) {
    let points = ends
        .map(|point| Vector3::new(point.x, core.get_world_surface_height_internal(point), point.y))
        .to_vec();
    let outcome = core.commit_road(
        RoadCommitRequest {
            points,
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes,
            preview: None,
        },
        std::time::Instant::now(),
        Default::default(),
    );
    assert!(outcome.committed, "{}", outcome.rejection);
}

// `ROAD-107`: left and right are the stroke's, however it is drawn: the left sidewalk's lane lies
// left of the drawn direction (north of an eastward stroke, -z), and the mask reads back as drawn.
#[test]
fn a_left_sidewalk_is_on_the_left_of_the_stroke_either_way_it_is_drawn() {
    for (from, to) in [(-60.0, 60.0), (60.0, -60.0)] {
        let mut core = test_core();
        core.treasury.balance = 1.0e7;
        core.precompute_road_mesh_data();
        let left_only = RoadAttributes::new(50, SidewalkSides::LEFT, true);
        commit_with(&mut core, [Vector2::new(from, 0.0), Vector2::new(to, 0.0)], left_only);
        let edge = core.get_hovered_edge_internal(0.0, 0.0) as usize;
        assert_eq!(core.region_graph.edge(edge).sidewalk_sides(), SidewalkSides::LEFT);
        let lanes = &core.transit_network.lane_system;
        let sidewalks: Vec<_> = lanes.edge_lanes[&edge]
            .iter()
            .map(|&id| &lanes.lanes[id])
            .filter(|lane| lane.lane_type == LaneType::Foot)
            .collect();
        assert_eq!(sidewalks.len(), 2, "one sidewalk, a lane each way");
        for lane in sidewalks {
            let north_of_road = lane.geometry[0].z < 0.0;
            assert_eq!(north_of_road, to > from, "drawn from {from} to {to}");
        }
    }
}

// The live edges with a node at `x` = 0 off the through road: the cross stroke's pieces.
fn cross_pieces(core: &SimCore) -> Vec<usize> {
    let graph = &core.region_graph;
    (0..graph.edge_count())
        .filter(|&id| {
            let edge = graph.edge(id);
            !edge.deleted
                && [edge.start_node, edge.end_node].iter().all(|&node| {
                    graph.node(graph.get_valid_node(node)).pos.x.abs() < 1e-3
                })
        })
        .collect()
}

// `ROAD-101` (risk 2 of its design): a stroke drawn with a road type's attributes carries them
// on its edge, and on every piece when an existing road splits it at a crossing, never a split
// default; the crossed road's pieces keep their own. FOOT clear means no sidewalk lane.
#[test]
fn a_split_stroke_keeps_its_road_type_attributes_on_every_piece() {
    let mut core = committed(&[THROUGH], &[0], false);
    let cross = [Vector2::new(0.0, -ARM_M), Vector2::new(0.0, ARM_M)];
    commit_with(&mut core, cross, rural().lit(false));
    let pieces = cross_pieces(&core);
    assert_eq!(pieces.len(), 2, "the through road splits the stroke");
    let speed = (100.0_f32 * crate::config::KMH_TO_MPS).to_bits();
    let lanes = &core.transit_network.lane_system;
    for &piece in &pieces {
        let edge = core.region_graph.edge(piece);
        assert_eq!(edge.allowed_types, TransitFlags::CAR, "piece {piece}");
        assert_eq!(edge.speed_limit.to_bits(), speed, "piece {piece}");
        assert!(edge.no_building_spawn, "piece {piece}");
        assert!(edge.no_street_lights, "piece {piece}");
        let foot = lanes.edge_lanes[&piece]
            .iter()
            .filter(|&&lane| lanes.lanes[lane].lane_type == LaneType::Foot)
            .count();
        assert_eq!(foot, 0, "piece {piece} has no sidewalk lane");
        assert!(lanes.edge_lanes[&piece].len() >= 2, "piece {piece} keeps its car lanes");
    }
    let graph = &core.region_graph;
    let through: Vec<_> = (0..graph.edge_count())
        .filter(|&id| !graph.edge(id).deleted && !pieces.contains(&id))
        .collect();
    assert_eq!(through.len(), 2, "the stroke splits the through road");
    for id in through {
        let edge = graph.edge(id);
        assert_ne!(edge.allowed_types & TransitFlags::FOOT, 0);
        assert_eq!(
            edge.speed_limit.to_bits(),
            crate::config::DEFAULT_URBAN_ROAD_SPEED_MS.to_bits()
        );
        assert!(!edge.no_building_spawn);
        assert!(!edge.no_street_lights);
    }
}

// `ROAD-101` cost rule: a stroke is charged its road type's weight per metre on its prepared
// class, the 2-Lane Road exactly the old 15 / m; the rural type (1 + 1 at 100 km/h, no sidewalks)
// weighs 0.8 x 2.0 = 1.6, so 24 / m, with or without street lights (they cost nothing).
#[test]
fn a_stroke_is_charged_its_road_types_cost() {
    use crate::simulation::network::road_types::cost::{BUILD_COST_PER_M, stroke_weight};
    for (attributes, per_m) in [
        (RoadAttributes::DEFAULT, 15.0),
        (rural(), 24.0),
        (rural().lit(false), 24.0),
    ] {
        let mut core = committed(&[THROUGH], &[0], false);
        core.benchmark_mode = false;
        let before = core.treasury.lifetime_build_cost;
        commit_with(&mut core, SIDE.0, attributes);
        let side = core.region_graph.edge(edge_ending_at(&core, SIDE.0[1]));
        let weight = stroke_weight(
            (1, 1),
            None,
            crate::simulation::network::graph::RoadParking::NONE,
            attributes,
            EdgeClass::Standard,
        );
        assert!((BUILD_COST_PER_M * weight - per_m).abs() < 1e-9);
        assert_eq!(side.cost_weight().to_bits(), weight.to_bits());
        // The charge is the stroke's polyline length at that rate (the edge is clipped at the
        // through road's mouth, so it is no longer than the stroke).
        let charged = core.treasury.lifetime_build_cost - before;
        assert!(
            (charged - ARM_M as f64 * per_m).abs() < 1e-3 * per_m,
            "{attributes:?}: charged {charged}"
        );
    }
}

// `ROAD-68` open question 17, roads without sidewalks (`ROAD-101`): the walking planner's
// whole-network proof checks the edges walkers can cross, so a T whose side road has no
// sidewalks keeps it, as the T with sidewalks does.
#[test]
fn a_road_without_sidewalks_keeps_the_walking_proof() {
    use crate::simulation::economy::agents::tick::TripQueryScratch;
    for side in [RoadAttributes::DEFAULT, rural()] {
        let mut core = committed(&[THROUGH], &[0], false);
        commit_with(&mut core, SIDE.0, side);
        let side_edge = edge_ending_at(&core, SIDE.0[1]);
        assert_eq!(
            core.region_graph.edge(side_edge).allowed_types & TransitFlags::FOOT != 0,
            side.sidewalks.any()
        );
        let mut graph = core.region_graph.clone();
        core.transit_network.lane_system.rebuild(&mut graph);
        let mut scratch = TripQueryScratch::default();
        scratch.prepare(&core.transit_network, &graph);
        assert!(scratch.walking_proof_complete_for_test(), "{side:?}");
    }
}
