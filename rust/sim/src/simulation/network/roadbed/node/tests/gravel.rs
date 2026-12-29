// SPDX-License-Identifier: GPL-3.0-or-later

//! Gravel arms (`ROAD-148`) in the node fixtures: where only gravel meets, one level surface
//! without a face; where a kerbed arm meets it, the raised corner runs up to the gravel arm's
//! mouth and closes there with one 12 cm face across the walking room.

use super::*;
use crate::simulation::network::graph::SidewalkWidths;
use crate::simulation::network::roadbed::CURB_STEP_HEIGHT_M;
use crate::simulation::network::roadbed::fixtures::{finalize, footpath_fixtures};
use crate::simulation::network::types::{EdgeClass, TransitType};

// Every node fixture, and the footpaths' (D5), with the roads `gravel` picks (by their place
// among node 0's roads) laid as gravel.
fn on_gravel(sloped: bool, gravel: impl Fn(usize) -> bool) -> Vec<(String, RegionGraph)> {
    let mut set = fixtures(sloped);
    set.extend(footpath_fixtures(sloped));
    for (_, graph) in &mut set {
        let roads: Vec<usize> = (0..graph.edge_count())
            .filter(|&edge| graph.edge(edge).primary_type == TransitType::Road)
            .collect();
        for (index, &edge) in roads.iter().enumerate() {
            graph.edge_mut(edge).gravel = gravel(index);
        }
        finalize(graph);
    }
    set
}

fn is_level(piece: &NodePiece, key: ArmKey) -> bool {
    piece.mouth(key).expect("a mouth").profile.is_level()
}

// The area of the piece's vertical faces whose points all lie in the vertical plane of arm
// `key`'s mouth row, square metres.
fn mouth_face_m2(piece: &NodePiece, key: ArmKey) -> f64 {
    let mesh = piece.mesh();
    let row = &piece.mouth(key).expect("a mouth").vertices;
    let columns: BTreeSet<[u64; 2]> = row.iter().map(|p| [p.x.to_bits(), p.z.to_bits()]).collect();
    mesh.curb_face_triangles()
        .iter()
        .map(|triangle| triangle.map(|vertex| mesh.positions()[vertex as usize]))
        .filter(|points| {
            points
                .iter()
                .all(|p| columns.contains(&[p.x.to_bits(), p.z.to_bits()]))
        })
        .map(|[a, b, c]| (b - a).cross(c - a).length() * 0.5)
        .sum()
}

// The two sectors beside road arm `key`, right one first: whether the arm across each is kerbed.
fn kerbed_neighbours(piece: &NodePiece, key: ArmKey) -> [bool; 2] {
    let layout = piece.layout();
    let at = layout
        .arms
        .iter()
        .position(|arm| arm.key == key)
        .expect("a road arm");
    let of = |arm: usize| !is_level(piece, layout.arms[arm].key);
    let count = layout.arms.len();
    [of((at + count - 1) % count), of((at + 1) % count)]
}

#[test]
fn gravel_meets_gravel_level_and_a_kerbed_corner_ends_in_one_face() {
    type Pick = fn(usize) -> bool;
    let picks: [(&str, Pick); 4] = [
        ("all", |_| true),
        ("first", |index| index == 0),
        ("rest", |index| index > 0),
        ("even", |index| index % 2 == 0),
    ];
    let (mut level_nodes, mut faces) = (0, 0);
    for sloped in [false, true] {
        for (pick, gravel) in picks {
            for (name, graph) in on_gravel(sloped, gravel) {
                let name = format!("{name} {pick} sloped {sloped}");
                let roadbed = compiled(&graph);
                assert!(roadbed.failed_nodes().is_empty(), "{name}: a node failed");
                for piece in node_pieces(&roadbed, &graph) {
                    check_strips(&name, piece);
                    check_on_plane(&name, piece);
                    check_watertight(&name, &roadbed, piece);
                    let roads: Vec<ArmKey> = (piece.layout().arms.iter())
                        .map(|arm| arm.key)
                        .filter(|key| graph.edge(key.edge).primary_type == TransitType::Road)
                        .collect();
                    if !roads.is_empty() && roads.iter().all(|&key| is_level(piece, key)) {
                        level_nodes += 1;
                        assert!(
                            piece.mesh().curb_face_triangles().is_empty(),
                            "{name}: a face"
                        );
                        for p in piece.mesh().positions() {
                            let xz = RoadVec2::new(p.x, p.z);
                            let ground = piece.surface_height_m(xz, Level::Ground);
                            assert_eq!(p.y, f64::from(ground), "{name}: {p:?} is not level");
                        }
                    }
                    for key in roads {
                        let walk = SidewalkWidths::DEFAULT.on_lateral(true);
                        let sides = if is_level(piece, key) {
                            kerbed_neighbours(piece, key)
                                .into_iter()
                                .filter(|&on| on)
                                .count()
                        } else {
                            0
                        };
                        faces += sides;
                        let wanted = f64::from(sides as f32 * walk * CURB_STEP_HEIGHT_M);
                        let found = mouth_face_m2(piece, key);
                        assert!(
                            (found - wanted).abs() < 1e-4,
                            "{name} node {} arm {key:?}: faces of {found} m2 at its mouth, not \
                             {wanted}",
                            piece.node()
                        );
                    }
                }
                for edge in 0..graph.edge_count() {
                    let span = roadbed.span_piece(edge).expect("a span").mesh();
                    if graph.edge(edge).gravel {
                        assert!(span.curb_face_triangles().is_empty(), "{name}: a span face");
                    }
                }
            }
        }
    }
    assert!(
        level_nodes > 100 && faces > 100,
        "{level_nodes} level nodes, {faces} faces"
    );
}

/// Between structures a gravel road keeps the paved section (`Edge::lies_level`): its bridge and
/// tunnel spans are kerbed, and at the abutment the ground's gravel meets the raised corner's
/// face, on a piece with a wall run across the structure's mouth.
#[test]
fn a_gravel_road_is_kerbed_on_its_deck_and_ends_there_in_a_face() {
    for class in [EdgeClass::Bridge, EdgeClass::Tunnel] {
        let mut graph = star((0.0, 0.0), &equal(&[0.0, 180.0]), false);
        for edge in 0..2 {
            graph.edge_mut(edge).gravel = true;
        }
        graph.edge_mut(1).class = class;
        finalize(&mut graph);
        let roadbed = compiled(&graph);
        assert!(roadbed.failed_nodes().is_empty(), "{class:?}");
        assert!(
            roadbed
                .span_piece(0)
                .unwrap()
                .mesh()
                .curb_face_triangles()
                .is_empty()
        );
        assert!(
            !roadbed
                .span_piece(1)
                .unwrap()
                .mesh()
                .curb_face_triangles()
                .is_empty()
        );
        let piece = roadbed.node_piece(0).expect("the abutment's piece");
        let ground = ArmKey {
            edge: 0,
            end: EdgeEnd::Start,
        };
        let walk = SidewalkWidths::DEFAULT.on_lateral(true);
        let wanted = f64::from(2.0 * walk * CURB_STEP_HEIGHT_M);
        assert!(
            (mouth_face_m2(piece, ground) - wanted).abs() < 1e-4,
            "{class:?}"
        );
        assert_eq!(piece.mesh().wall_runs().len(), 1, "{class:?}");
    }
}
