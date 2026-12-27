// SPDX-License-Identifier: GPL-3.0-or-later

//! Emission of roadbed piece triangles into the network mesh layers.
//!
//! Band kinds map to layers as the legacy top-surface renderer did: carriageway to the road
//! layer with road-space UVs, curb or shoulder to the curb layer, every other band to the
//! sidewalk layer (the band kind marks footpath asphalt), and curb faces to the
//! raised-step layer. The sidewalk layer's paving lies in world space and its UVs carry the metres
//! in from the outer edge (`outer_edge.rs`), but on a footpath's stretches the road's own and on a
//! split sidewalk its cycling half's. Node pieces' other layers use world UVs, and their
//! carriageway keeps `road_color`'s zero lanes: junction asphalt has no road space. The triangles are the pieces'
//! own, so queries answer from what renders. A kerbed grass median's top goes to the median
//! grass layer (`ROAD-80`), a paved one's to the sidewalk layer. Grounded pieces' skirts
//! (`TERRAIN-07-B`) go to the skirt layer in the curb's colour, and so do a bridge span's
//! abutment faces, emitted with the span's own surfaces so that every layer's owner runs follow
//! piece order (`ROAD-97`: emitted after every piece, they broke the order a spliced publication
//! merges in); a bridge's fascias go with its concrete (`bridge.rs`).
//!
//! A gravel road on the ground (`ROAD-148`, `Edge::lies_level`) and a junction where only such
//! roads meet are one surface: carriageway, curb and sidewalk all go to the road layer in the
//! road's coordinates, with [`gravel_surface`]'s metres in the vertex slot zebra paint uses
//! elsewhere. At a junction with a paved arm the node piece stays asphalt and paving.
//!
//! A side without a sidewalk is drawn as a gravel strip rising from the asphalt to the ground
//! (`shoulder.rs`), not as the raised band the piece holds.

use super::super::{
    MeshLayer, NetworkMeshData, NetworkMeshOwner, cosmetic_road_age, curb_color, footpath_color,
    gravel_junction_color, push_gravel_triangle, push_triangle,
    push_triangle_preserving_winding_with_exact_normal, render_point, road_color, road_space_color,
    shoulder_color, sidewalk_color, split_color,
};
use super::coverage::CompiledSurfaceCoverage;
use super::geometry::{emit_abutment_faces, emit_chain_strips, emit_lining, triangle_is_too_small};
use super::outer_edge::{NO_EDGE, OuterLinks, has_bank, span_edges};
use super::shoulder::ShoulderSlope;
use crate::simulation::network::graph::{CycleHalf, Edge, MedianStyle, RegionGraph, RoadMedian};
use crate::simulation::network::roadbed::{
    BandKind, CURB_BAND_WIDTH_M, PieceMesh, RoadbedSystem, StripKind,
};
use crate::simulation::network::types::TransitType;
use godot::prelude::{Color, Vector2, Vector4};

// Bands other than carriageway and curb draw on the sidewalk layer.
const NON_ROAD_KINDS: [BandKind; 6] = [
    BandKind::Sidewalk,
    BandKind::Footpath,
    BandKind::Median,
    BandKind::Parking,
    BandKind::CycleTrack,
    BandKind::TramReservation,
];

// The bands of a gravel road, drawn as one surface.
const GRAVEL_KINDS: [BandKind; 3] = [
    BandKind::Carriageway,
    BandKind::CurbOrShoulder,
    BandKind::Sidewalk,
];

// Added to the metres to a span's end where no junction piece starts there, so nothing the shader
// fades towards a junction fades where one gravel edge continues in the next.
const NO_JUNCTION_M: f32 = 1000.0;

fn is_grass(median: RoadMedian) -> bool {
    median.style == MedianStyle::KerbedGrass
}

// Whether a side of `edge` ends in a shoulder instead of a sidewalk.
fn has_shoulder(edge: &Edge) -> bool {
    let sides = edge.sidewalk_sides();
    edge.primary_type == TransitType::Road && !(sides.left() && sides.right())
}

// A shoulder is gravel on the ground, and a sloped stone edge on a bridge, in a tunnel and round a
// roundabout's island.
fn is_gravel(piece: &PieceMesh, on_ring: bool) -> bool {
    piece.strip_kind() == Some(StripKind::Skirt) && !on_ring
}

#[derive(Clone, Copy)]
enum Uvs<'a> {
    // World XZ metres.
    World,
    // Station along the edge and the signed lateral offset from `centre_m`. The road shader
    // draws a carriageway centred on lateral 0, so a carriageway passes its own centre: a pocket
    // edge's lies `Edge::kerb_shift_m` off the centreline (`ROAD-95`), every other road's on it.
    // `start_m` shifts the station, so that the damage the shader lays out along it falls in other
    // places on every road; whole metres, exact beside any station.
    RoadSpace { centre_m: f32, start_m: f32 },
    // Metres in from the outer edge, on the sidewalk layer (`outer_edge.rs`): from a span's two
    // edges, by their laterals; from a node piece's outer chains; or none near.
    SpanInset([f32; 2]),
    NodeInset { outer: &'a OuterLinks, walkway: bool },
    NoEdge,
    // The road space of a split path (`ROAD-153`): metres along and into the cycling half from
    // the line beside it, so the shader draws every split path in one frame, riders keeping
    // right. Where cycling lies to the left both axes turn round, which keeps the handedness.
    Split(CycleHalf),
}

// Emits a car road's sidewalks when one is split between walking and cycling: a split side in
// its cycling half's road space, the other as every sidewalk. The outer edge lies the walking
// half's width behind the split's line, which `split_color` carries. `O(triangles)`.
fn emit_split_sidewalks(mesh: &mut NetworkMeshData, piece: &PieceMesh, edge: &Edge) {
    let edges = span_edges(piece);
    let halves = [false, true].map(|positive| edge.cycle_half(positive));
    for &triangle in piece.band_triangles(BandKind::Sidewalk) {
        // A sidewalk lies wholly on one side of the centreline.
        let positive = piece.road_space()[triangle[0] as usize][1] > 0.0;
        let (uvs, color) = halves[usize::from(positive)]
            .map_or((Uvs::SpanInset(edges), sidewalk_color()), |half| {
                let outer_m = edges[usize::from(positive)];
                let walking_m = has_bank(piece).then(|| (outer_m - half.line_m).abs());
                (Uvs::Split(half), split_color(sidewalk_color(), half, walking_m))
            });
        emit_triangle(mesh, piece, triangle, MeshLayer::Sidewalk, uvs, color);
    }
}

pub(in crate::simulation::network::render::road) fn emit_piece_surfaces(
    mesh: &mut NetworkMeshData,
    graph: &RegionGraph,
    roadbed: &RoadbedSystem,
    coverage: &CompiledSurfaceCoverage,
) {
    for &edge_idx in &coverage.edge_indices {
        let Some(span) = roadbed.span_piece(edge_idx) else {
            continue;
        };
        mesh.set_owner(NetworkMeshOwner::Edge(edge_idx));
        let edge = graph.edge(edge_idx);
        let piece = span.mesh();
        if edge.lies_level() {
            emit_gravel_span(mesh, graph, roadbed, edge, piece);
            emit_skirts(mesh, piece, None);
            emit_abutment_faces(mesh, piece, curb_color());
            continue;
        }
        let slope = has_shoulder(edge)
            .then(|| ShoulderSlope::of(piece))
            .flatten();
        let gravel = is_gravel(piece, edge.roundabout.is_some());
        emit_kerbs(mesh, piece, slope.as_ref(), gravel);
        for kind in NON_ROAD_KINDS {
            if kind == BandKind::Sidewalk && edge.sidewalk_widths.cycling().any() {
                emit_split_sidewalks(mesh, piece, edge);
                continue;
            }
            let (uvs, color) = match kind {
                BandKind::Footpath if let Some(half) = edge.cycle_half(true) => {
                    let bank = has_bank(piece);
                    let walking_m = bank.then_some(edge.width - half.width_m);
                    let color = footpath_color(Some(edge), bank);
                    (Uvs::Split(half), split_color(color, half, walking_m))
                }
                BandKind::Footpath => (
                    Uvs::RoadSpace {
                        centre_m: 0.0,
                        start_m: 0.0,
                    },
                    footpath_color(Some(edge), has_bank(piece)),
                ),
                BandKind::Sidewalk => (Uvs::SpanInset(span_edges(piece)), sidewalk_color()),
                _ => (Uvs::NoEdge, sidewalk_color()),
            };
            // A kerbed grass median's top draws on the grass layer (`ROAD-80`); paving stays
            // with the sidewalk.
            let (layer, uvs) = if kind == BandKind::Median && edge.median.is_some_and(is_grass) {
                (MeshLayer::MedianGrass, Uvs::World)
            } else {
                (MeshLayer::Sidewalk, uvs)
            };
            emit_band(mesh, piece, kind, layer, uvs, color);
        }
        emit_band(
            mesh,
            piece,
            BandKind::Carriageway,
            MeshLayer::Road,
            Uvs::RoadSpace {
                centre_m: edge.kerb_shift_m(),
                start_m: (cosmetic_road_age(edge) * 4000.0).floor(),
            },
            road_space_color(edge),
        );
        emit_skirts(mesh, piece, slope.as_ref());
        // A bridge span's faces below its slab end at a grounded mouth; none elsewhere.
        emit_abutment_faces(mesh, piece, curb_color());
        emit_lining(mesh, piece);
    }
    for &node in &coverage.node_ids {
        let Some(piece) = roadbed.node_piece(node) else {
            continue;
        };
        mesh.set_owner(NetworkMeshOwner::Node(node));
        let piece = piece.mesh();
        if let Some(side_m) = graph.level_side_m(node) {
            emit_gravel_node(mesh, piece, side_m);
            // A walkway's ribbon keeps its own surface.
            emit_band(
                mesh,
                piece,
                BandKind::Footpath,
                MeshLayer::Sidewalk,
                Uvs::NodeInset { outer: &OuterLinks::of(piece), walkway: true },
                footpath_color(None, true),
            );
            emit_skirts(mesh, piece, None);
            continue;
        }
        let outer = OuterLinks::of(piece);
        let arms = || {
            graph
                .node_adjacency(node)
                .iter()
                .filter_map(|&edge| graph.get_edge(edge))
                .filter(|edge| !edge.deleted)
        };
        let slope = arms()
            .any(has_shoulder)
            .then(|| ShoulderSlope::of(piece))
            .flatten();
        let gravel = is_gravel(piece, arms().any(|edge| edge.roundabout.is_some()));
        emit_kerbs(mesh, piece, slope.as_ref(), gravel);
        for kind in NON_ROAD_KINDS {
            // A lane transition's piece carries a raised median through (`ROAD-95`): a grass
            // one's top draws on the grass layer, as on its spans. Asked only of a piece with a
            // median top, `O(degree)`.
            let grass = kind == BandKind::Median
                && !piece.band_triangles(kind).is_empty()
                && graph.node_adjacency(node).iter().any(|&edge| {
                    graph
                        .get_edge(edge)
                        .is_some_and(|edge| !edge.deleted && edge.median.is_some_and(is_grass))
                });
            let (layer, uvs) = match kind {
                _ if grass => (MeshLayer::MedianGrass, Uvs::World),
                BandKind::Sidewalk | BandKind::Footpath => (
                    MeshLayer::Sidewalk,
                    Uvs::NodeInset { outer: &outer, walkway: kind == BandKind::Footpath },
                ),
                _ => (MeshLayer::Sidewalk, Uvs::NoEdge),
            };
            let color = if kind == BandKind::Footpath {
                footpath_color(None, true)
            } else {
                sidewalk_color()
            };
            emit_band(mesh, piece, kind, layer, uvs, color);
        }
        emit_band(
            mesh,
            piece,
            BandKind::Carriageway,
            MeshLayer::Road,
            Uvs::World,
            road_color(graph, node),
        );
        emit_skirts(mesh, piece, slope.as_ref());
        emit_lining(mesh, piece);
    }
}

// `CUSTOM0` of a gravel vertex: metres along the road to the junctions at its start and at its
// end, zero (no zebra paint), and metres in from the surface's outer edge, counted over the walking
// room alone, so it is linear over every band. The shader fades the wheel tracks by the first two
// and thins the gravel by the last.
fn gravel_surface(to_start_m: f32, to_end_m: f32, inset_m: f32) -> Vector4 {
    Vector4::new(to_start_m, to_end_m, 0.0, inset_m)
}

fn emit_gravel_span(
    mesh: &mut NetworkMeshData,
    graph: &RegionGraph,
    roadbed: &RoadbedSystem,
    edge: &Edge,
    piece: &PieceMesh,
) {
    let road_space = piece.road_space();
    // The first and last row's stations; a span's rows run from its start to its end.
    let (Some(&[start_m, _]), Some(&[end_m, _])) = (road_space.first(), road_space.last()) else {
        return;
    };
    let clear_m = |node: u32| {
        let junction = roadbed.node_piece(graph.get_valid_node(node)).is_some();
        if junction { 0.0 } else { NO_JUNCTION_M }
    };
    let (before_m, after_m) = (clear_m(edge.start_node), clear_m(edge.end_node));
    let half_m = edge.width * 0.5;
    let color = road_space_color(edge);
    for kind in GRAVEL_KINDS {
        emit_gravel_band(mesh, piece, kind, color, |vertex| {
            let [s_m, lateral_m] = road_space[vertex];
            let side_m = edge.sidewalk_widths.on_lateral(lateral_m > 0.0);
            let outside_m = (lateral_m.abs() - half_m).max(0.0);
            (
                Vector2::new(s_m, lateral_m),
                gravel_surface(s_m - start_m + before_m, end_m - s_m + after_m, side_m - outside_m),
            )
        });
    }
}

// A junction where only gravel meets: world coordinates, as junction asphalt has, and the metres in
// from the outer edge by band. Allocates one float a vertex, at the edit that builds the piece.
fn emit_gravel_node(mesh: &mut NetworkMeshData, piece: &PieceMesh, side_m: f32) {
    let mut inset_m = vec![side_m - CURB_BAND_WIDTH_M; piece.positions().len()];
    for chain in piece.outer_chains() {
        for &vertex in chain.vertices() {
            inset_m[vertex as usize] = 0.0;
        }
    }
    for triangle in piece.band_triangles(BandKind::Carriageway) {
        for &vertex in triangle {
            inset_m[vertex as usize] = side_m;
        }
    }
    for kind in GRAVEL_KINDS {
        emit_gravel_band(mesh, piece, kind, gravel_junction_color(), |vertex| {
            let point = piece.positions()[vertex];
            (
                Vector2::new(point.x as f32, point.z as f32),
                gravel_surface(0.0, 0.0, inset_m[vertex]),
            )
        });
    }
}

fn emit_gravel_band(
    mesh: &mut NetworkMeshData,
    piece: &PieceMesh,
    kind: BandKind,
    color: Color,
    vertex: impl Fn(usize) -> (Vector2, Vector4),
) {
    for triangle in piece.band_triangles(kind) {
        let positions = triangle.map(|vertex| piece.positions()[vertex as usize]);
        let [a, b, c] = triangle.map(|index| vertex(index as usize));
        push_gravel_triangle(mesh, positions, [a.0, b.0, c.0], color, [a.1, b.1, c.1]);
    }
}

// Skirts, and a tunnel's free-end cap at the skirt depth (`TERRAIN-07-C`; a bridge's cap goes
// with its fascias). A piece has one or the other.
fn emit_skirts(mesh: &mut NetworkMeshData, piece: &PieceMesh, slope: Option<&ShoulderSlope>) {
    if piece.strip_kind() == Some(StripKind::Skirt) || piece.cap_kind() == Some(StripKind::Skirt) {
        emit_chain_strips(mesh, piece, MeshLayer::Skirt, curb_color(), slope);
    }
}

fn emit_band(
    mesh: &mut NetworkMeshData,
    piece: &PieceMesh,
    kind: BandKind,
    layer: MeshLayer,
    uvs: Uvs<'_>,
    color: Color,
) {
    for &triangle in piece.band_triangles(kind) {
        emit_triangle(mesh, piece, triangle, layer, uvs, color);
    }
}

fn emit_triangle(
    mesh: &mut NetworkMeshData,
    piece: &PieceMesh,
    triangle: [u32; 3],
    layer: MeshLayer,
    uvs: Uvs<'_>,
    color: Color,
) {
    let vertices = triangle.map(|vertex| piece.positions()[vertex as usize]);
    let uvs = match uvs {
        Uvs::World => vertices.map(|vertex| Vector2::new(vertex.x as f32, vertex.z as f32)),
        Uvs::RoadSpace { centre_m, start_m } => triangle.map(|vertex| {
            let [s_m, lateral_m] = piece.road_space()[vertex as usize];
            Vector2::new(s_m + start_m, lateral_m - centre_m)
        }),
        Uvs::Split(half) => triangle.map(|vertex| {
            let [s_m, lateral_m] = piece.road_space()[vertex as usize];
            Vector2::new(s_m, lateral_m - half.line_m) * half.towards
        }),
        Uvs::SpanInset([low_m, high_m]) => triangle.map(|vertex| {
            let lateral_m = piece.road_space()[vertex as usize][1];
            Vector2::new(lateral_m - low_m, high_m - lateral_m)
        }),
        Uvs::NodeInset { outer, walkway } => outer.insets(piece.positions(), triangle, walkway),
        Uvs::NoEdge => [NO_EDGE; 3],
    };
    push_triangle(mesh, layer, vertices, uvs, color);
}

// The kerbs' tops and faces, and the shoulders in their place on a side without a sidewalk.
fn emit_kerbs(
    mesh: &mut NetworkMeshData,
    piece: &PieceMesh,
    slope: Option<&ShoulderSlope>,
    gravel: bool,
) {
    let kind = BandKind::CurbOrShoulder;
    let Some(slope) = slope else {
        emit_band(mesh, piece, kind, MeshLayer::Curb, Uvs::World, curb_color());
        emit_curb_faces(mesh, piece, None);
        return;
    };
    for triangle in piece.band_triangles(kind) {
        let vertices = triangle.map(|vertex| piece.positions()[vertex as usize]);
        let uvs = vertices.map(|vertex| slope.gravel_uv(vertex));
        let (uvs, color) = if gravel && uvs.iter().any(|uv| uv.x > 0.0) {
            (uvs, shoulder_color())
        } else {
            (
                vertices.map(|vertex| Vector2::new(vertex.x as f32, vertex.z as f32)),
                curb_color(),
            )
        };
        push_triangle(
            mesh,
            MeshLayer::Curb,
            vertices.map(|vertex| slope.top(vertex)),
            uvs,
            color,
        );
    }
    emit_curb_faces(mesh, piece, Some(slope));
}

// Vertical faces keep their winding; `-(b - a) x (c - a)` faces the carriageway. A face below a
// shoulder's lowered edge has no height left and is dropped.
fn emit_curb_faces(mesh: &mut NetworkMeshData, piece: &PieceMesh, slope: Option<&ShoulderSlope>) {
    for triangle in piece.curb_face_triangles() {
        let world = triangle.map(|vertex| {
            let point = piece.positions()[vertex as usize];
            slope.map_or(point, |slope| slope.top(point))
        });
        let [a, b, c] = world.map(render_point);
        if triangle_is_too_small(a, b, c) {
            continue;
        }
        push_triangle_preserving_winding_with_exact_normal(
            mesh,
            MeshLayer::RaisedStep,
            world,
            [
                Vector2::ZERO,
                Vector2::new(1.0, 0.0),
                Vector2::new(1.0, 1.0),
            ],
            curb_color(),
            -((b - a).cross(c - a)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::RoadRenderer;
    use super::ShoulderSlope;
    use crate::simulation::network::lanes::LaneSystem;
    use crate::simulation::network::roadbed::fixtures::{mixed_profiles, t_right_pocket};
    use crate::simulation::network::roadbed::{RoadbedSystem, SurfaceChunkKey};
    use crate::simulation::terrain::{TerrainSystem, render_frame_centre, render_frame_local};
    use godot::prelude::Vector3;
    use std::collections::{BTreeMap, BTreeSet};

    type Triangle = [[u32; 3]; 3];

    // Vertex order is not part of the payload contract: the renderer may flip top windings.
    fn key(vertices: [Vector3; 3]) -> Triangle {
        let mut key = vertices.map(|v| [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]);
        key.sort_unstable();
        key
    }

    // Every piece triangle inside one chunk comes out whole in that chunk's frame, bitwise; one
    // crossing chunk lines comes out clipped at them, covering the same plan area. Shoulders come out
    // sloped, without the faces that closes.
    #[test]
    fn chunk_partition_keeps_whole_triangles_and_clips_at_chunk_lines() {
        let graph = mixed_profiles(true);
        let mut roadbed = RoadbedSystem::new_with_chunk_grid(32.0, -7.0, 3.0);
        roadbed.compile_dirty(&graph);
        let targets: BTreeSet<SurfaceChunkKey> = roadbed.occupied_chunks().collect();
        let chunks = RoadRenderer.generate_mesh_chunks_with_surface(
            &graph,
            &mut LaneSystem::new(),
            &TerrainSystem::new(4, 4),
            &crate::simulation::terrain::graded::NoSites,
            &roadbed,
            &targets,
            None,
            &Default::default(),
        );

        let (span_m, (origin_x, origin_z)) = (roadbed.chunk_span_m(), roadbed.chunk_origin_m());
        let centre = |chunk: SurfaceChunkKey| {
            (
                render_frame_centre(origin_x + chunk.0 as f32 * span_m, span_m),
                render_frame_centre(origin_z + chunk.1 as f32 * span_m, span_m),
            )
        };
        let plan_area = |[a, b, c]: [[f64; 2]; 3]| {
            ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() * 0.5
        };
        let mut expected: BTreeMap<SurfaceChunkKey, Vec<Triangle>> = BTreeMap::new();
        let mut piece_area = 0.0;
        let mut clipped = 0;
        let spans = (0..graph.edge_count()).map(|edge| roadbed.span_piece(edge).unwrap().mesh());
        let nodes = (0..graph.node_count() as u32)
            .filter_map(|node| roadbed.node_piece(node).map(|piece| piece.mesh()));
        for piece in spans.chain(nodes) {
            let slope = ShoulderSlope::of(piece);
            for triangle in piece.triangles() {
                let world = triangle.map(|vertex| {
                    let point = piece.positions()[vertex as usize];
                    slope.as_ref().map_or(point, |slope| slope.top(point))
                });
                let area = plan_area(world.map(|p| [p.x, p.z]));
                if area == 0.0
                    && world
                        .iter()
                        .any(|a| world.iter().filter(|b| *b == a).count() > 1)
                {
                    continue;
                }
                piece_area += plan_area(world.map(|p| [p.x, p.z]));
                let keys = world.map(|p| roadbed.chunk_key_at(p.x, p.z));
                if keys.iter().any(|&key| key != keys[0]) {
                    clipped += 1;
                    continue;
                }
                let (cx, cz) = centre(keys[0]);
                let local = world.map(|p| {
                    Vector3::new(
                        render_frame_local(p.x, cx),
                        p.y as f32,
                        render_frame_local(p.z, cz),
                    )
                });
                expected.entry(keys[0]).or_default().push(key(local));
            }
        }
        let mut emitted_area = 0.0;
        for (&chunk, mesh) in &chunks {
            let (cx, cz) = centre(chunk);
            for layer in [
                &mesh.curb_vertices,
                &mesh.raised_step_vertices,
                &mesh.sidewalk_vertices,
                &mesh.road_vertices,
            ] {
                for triangle in layer.as_chunks::<3>().0 {
                    let triangle_key = key(*triangle);
                    if let Some(whole) = expected.get_mut(&chunk)
                        && let Some(index) = whole.iter().position(|t| *t == triangle_key)
                    {
                        whole.swap_remove(index);
                    }
                    emitted_area += plan_area(triangle.map(|v| {
                        [f64::from(v.x) + f64::from(cx), f64::from(v.z) + f64::from(cz)]
                    }));
                }
            }
        }
        assert!(
            expected.values().all(Vec::is_empty),
            "whole triangles missing from their chunk: {:?}",
            expected
                .iter()
                .filter(|(_, left)| !left.is_empty())
                .map(|(chunk, left)| (chunk, left.len()))
                .collect::<Vec<_>>()
        );
        assert!(
            (emitted_area - piece_area).abs() <= piece_area * 1e-6,
            "plan area {emitted_area} emitted for {piece_area}"
        );
        assert!(
            clipped > 10 && chunks.len() > 10,
            "{clipped} clipped triangles in {} chunks",
            chunks.len()
        );
    }

    // A road without sidewalks: its gravel meets the asphalt's edge bitwise and rises to the ground
    // a kerb's height above, on its span and round its ends, and no kerb face is left. A road with
    // sidewalks has no gravel.
    #[test]
    fn a_shoulder_slopes_from_the_asphalt_to_the_ground() {
        use crate::simulation::network::graph::SidewalkSides;
        use crate::simulation::network::render::NetworkMeshData;
        use crate::simulation::network::roadbed::fixtures::{finalize, t_junction};
        for sides in [
            SidewalkSides::NONE,
            SidewalkSides::RIGHT,
            SidewalkSides::BOTH,
        ] {
            let mut graph = t_junction(false);
            for edge in 0..graph.edge_count() {
                graph.edge_mut(edge).set_sidewalks(sides);
            }
            finalize(&mut graph);
            let mut roadbed = RoadbedSystem::new_with_chunk_grid(512.0, -256.0, -256.0);
            roadbed.compile_dirty(&graph);
            let mut mesh = NetworkMeshData::default();
            let coverage = super::super::build_compiled_surface_coverage(&graph, &roadbed);
            super::emit_piece_surfaces(&mut mesh, &graph, &roadbed, &coverage);
            let bits = |v: &Vector3| [v.x, v.y, v.z].map(f32::to_bits);
            let asphalt: BTreeSet<_> = mesh.road_vertices.iter().map(bits).collect();
            let (mut inner, mut outer) = (0, 0);
            let curb = mesh.curb_vertices.iter().zip(&mesh.curb_uvs);
            for ((vertex, uv), colour) in curb.zip(&mesh.curb_colors) {
                if colour.a != 0.0 || uv.x < 1.0 {
                    continue;
                }
                if uv.y == 0.0 {
                    assert!(asphalt.contains(&bits(vertex)), "{sides:?}: {vertex:?}");
                    inner += 1;
                } else {
                    assert_eq!(uv.y, 1.0);
                    outer += 1;
                }
            }
            assert_eq!(
                inner > 100 && outer > 100,
                sides != SidewalkSides::BOTH,
                "{sides:?}"
            );
            assert_eq!(
                mesh.raised_step_vertices.is_empty(),
                sides == SidewalkSides::NONE,
                "{sides:?}"
            );
        }
    }

    // `ROAD-148`: a gravel T is one surface on the road layer, seen by the shader as gravel by its
    // blue channel, with the metres to the junction and to the outer edge in the paint's slot and
    // no paint mark. With one paved arm the junction is asphalt again and only the gravel spans
    // carry the flag. A gravel road's turning circle (`ROAD-149`) is one surface with it too.
    #[test]
    fn gravel_draws_as_one_surface_and_a_mixed_junction_stays_asphalt() {
        use crate::simulation::network::roadbed::fixtures::{finalize, t_junction};
        for (paved_arms, sloped, circle_m) in [
            (0, false, None),
            (0, true, None),
            // The largest circle half of a 60 m arm holds.
            (0, true, Some(14.5)),
            (1, false, None),
        ] {
            let mut graph = t_junction(sloped);
            graph.set_turning_circle(graph.edge(2).start_node, circle_m);
            for edge in paved_arms..graph.edge_count() {
                graph.edge_mut(edge).gravel = true;
            }
            finalize(&mut graph);
            let mut roadbed = RoadbedSystem::new(64.0);
            roadbed.compile_dirty(&graph);
            assert!(roadbed.failed_nodes().is_empty());
            let terrain = TerrainSystem::with_chunking(256, 256, 1.0, 8, 0.0);
            let mesh = RoadRenderer.generate_mesh_data_with_surface(&graph, &terrain, &roadbed);
            let all_gravel = paved_arms == 0;
            assert_eq!(mesh.sidewalk_vertices.is_empty(), all_gravel);
            assert_eq!(mesh.curb_vertices.is_empty(), all_gravel);
            assert_eq!(mesh.raised_step_vertices.is_empty(), all_gravel);
            // The circle's middle, and the road's way out of it: behind the middle the gravel thins
            // by the distance from the rim's outer edge, as beside a road.
            let end = graph.edge(2);
            let (centre, along) = (graph.node(end.start_node).pos, graph.node(end.end_node).pos);
            let (mut rim, mut disc) = (0, 0);
            let (mut junction, mut outer, mut inner, mut mouth) = (0, 0, 0, 0);
            for (index, ((color, uv), slot)) in (mesh.road_colors.iter().zip(&mesh.road_uvs))
                .zip(&mesh.road_crossings)
                .enumerate()
            {
                let gravel = (color.b * 255.0).round() as u8 & super::super::super::GRAVEL_BIT != 0;
                if !gravel {
                    assert!(!all_gravel);
                    continue;
                }
                assert_eq!(slot.z, 0.0, "no paint mark");
                assert!((0.0..=1.5).contains(&slot.w), "{slot:?}");
                if color.a == 0.0 {
                    // The T at the origin; the arms' far ends are node pieces of one arm.
                    let p = mesh.road_vertices[index];
                    junction += usize::from(p.x.hypot(p.z) < 30.0);
                    let from = Vector3::new(p.x - centre.x, 0.0, p.z - centre.z);
                    if let Some(radius_m) = circle_m
                        && from.length() < radius_m + 2.0
                        && from.dot(along - centre) < 0.0
                    {
                        let inset_m = radius_m + 1.5 - from.length();
                        assert!((slot.w - inset_m.min(1.5)).abs() < 1.0e-3, "{from} {slot:?}");
                        assert_eq!((slot.x, slot.y), (0.0, 0.0), "no wheel tracks");
                        rim += usize::from(slot.w == 0.0);
                        disc += 1;
                    }
                    continue;
                }
                // 1.5 m of walking room beside 3.5 m of lane.
                let expected = 1.5 - (uv.y.abs() - 3.5).max(0.0);
                assert!((slot.w - expected).abs() < 1.0e-3, "{uv} {slot:?}");
                assert!(slot.x >= 0.0 && slot.y >= 0.0);
                outer += usize::from(slot.w < 1.0e-3);
                inner += usize::from(slot.w == 1.5);
                mouth += usize::from(slot.x.min(slot.y) == 0.0);
            }
            assert_eq!(junction > 0, all_gravel);
            assert_eq!(rim > 20 && disc > rim, circle_m.is_some(), "{rim} {disc}");
            assert!(outer > 0 && inner > 0 && mouth > 0, "{outer} {inner} {mouth}");
        }
    }

    #[test]
    fn footpath_material_reaches_the_shared_sidewalk_edge() {
        use crate::simulation::network::roadbed::fixtures::{finalize, footpath_fixtures};
        use crate::simulation::network::types::TransitType;

        let mut graph = footpath_fixtures(false)
            .into_iter()
            .find(|(name, _)| name == "through_road/false")
            .unwrap()
            .1;
        let path = (0..graph.edge_count())
            .find(|&id| graph.edge(id).primary_type == TransitType::Foot)
            .unwrap();
        graph.edge_mut(path).width = 5.0;
        finalize(&mut graph);
        let mut roadbed = RoadbedSystem::new_with_chunk_grid(512.0, -256.0, -256.0);
        roadbed.compile_dirty(&graph);
        let node = roadbed.node_piece(0).unwrap();
        let target = node.layout().attachments[0].edges[0].point;
        let targets = roadbed.occupied_chunks().collect();
        let chunks = RoadRenderer.generate_mesh_chunks_with_surface(
            &graph,
            &mut LaneSystem::new(),
            &TerrainSystem::new(4, 4),
            &crate::simulation::terrain::graded::NoSites,
            &roadbed,
            &targets,
            None,
            &Default::default(),
        );
        let mesh = chunks.values().next().unwrap();
        assert_eq!(chunks.len(), 1);
        let mut seam = [false; 2];
        for (p, colour) in mesh.sidewalk_vertices.iter().zip(&mesh.sidewalk_colors) {
            if p.x == target.x as f32 && p.z == target.y as f32 {
                if colour.g == 1.0 {
                    assert_eq!(colour.r, 0.0, "the footpath ribbon is in world space");
                    seam[0] = true;
                } else {
                    seam[1] = true;
                }
            }
        }
        assert_eq!(
            seam,
            [true, true],
            "the asphalt ribbon and paving share the seam"
        );
        assert!(
            mesh.sidewalk_colors
                .iter()
                .any(|colour| colour.g == 1.0 && colour.r > 0.0)
        );
    }

    // `ROAD-153`: a split sidewalk passes metres from the line between its halves, the cycling
    // half's to 1.85 m at the kerb and the walking half's negative; the other side stays plain.
    #[test]
    fn a_split_sidewalk_passes_its_cycling_half() {
        use crate::simulation::network::graph::{SidewalkSides, SidewalkWidths};
        let mut graph = crate::simulation::network::roadbed::fixtures::t_junction(false);
        for id in 0..graph.edge_count() {
            graph.edge_mut(id).sidewalk_widths = SidewalkWidths::new(2.0, 4.0)
                .unwrap()
                .with_cycling(SidewalkSides::RIGHT);
        }
        crate::simulation::network::roadbed::fixtures::finalize(&mut graph);
        let mut roadbed = RoadbedSystem::new_with_chunk_grid(512.0, -256.0, -256.0);
        roadbed.compile_dirty(&graph);
        let targets: BTreeSet<SurfaceChunkKey> = roadbed.occupied_chunks().collect();
        let chunks = RoadRenderer.generate_mesh_chunks_with_surface(
            &graph,
            &mut LaneSystem::new(),
            &TerrainSystem::new(4, 4),
            &crate::simulation::terrain::graded::NoSites,
            &roadbed,
            &targets,
            None,
            &Default::default(),
        );
        let (mut low, mut high, mut plain) = (f32::MAX, f32::MIN, 0);
        for mesh in chunks.values() {
            for (uv, colour) in mesh.sidewalk_uvs.iter().zip(&mesh.sidewalk_colors) {
                if colour.b > 0.5 {
                    assert_eq!((colour.b * 255.0).round(), 128.0 + 19.0);
                    (low, high) = (low.min(uv.y), high.max(uv.y));
                } else {
                    plain += 1;
                }
            }
        }
        assert!(
            (low + 2.0).abs() < 1e-3 && (high - 1.85).abs() < 1e-3,
            "{low}..{high}"
        );
        assert!(plain > 0);
    }

    // `ROAD-95`: the road shader draws `fwd + bkw` lanes centred on road-space lateral 0, so a
    // pocket edge's carriageway, `kerb_shift_m` off its centreline, passes laterals from its own
    // centre: the 1+2 pocket edge's asphalt spans -5.25..5.25, not -3.5..7.0 (whose last 1.75 m
    // the shader drew as the gravel shoulder). Every other span keeps its centreline laterals.
    #[test]
    fn a_pocket_carriageway_passes_road_space_from_its_own_centre() {
        let graph = t_right_pocket();
        let mut roadbed = RoadbedSystem::new_with_chunk_grid(512.0, -256.0, -256.0);
        roadbed.compile_dirty(&graph);
        let targets: BTreeSet<SurfaceChunkKey> = roadbed.occupied_chunks().collect();
        let chunks = RoadRenderer.generate_mesh_chunks_with_surface(
            &graph,
            &mut LaneSystem::new(),
            &TerrainSystem::new(4, 4),
            &crate::simulation::terrain::graded::NoSites,
            &roadbed,
            &targets,
            None,
            &Default::default(),
        );
        // The pocket edge (2 forward, 1 backward lanes) and the 1+1 roads, by their road-space
        // colour's lane counts; node pieces carry no road space (zero lanes).
        let (mut pocket, mut plain) = ((f32::MAX, f32::MIN), (f32::MAX, f32::MIN));
        for mesh in chunks.values() {
            for (uv, colour) in mesh.road_uvs.iter().zip(&mesh.road_colors) {
                if colour.r == 0.0 && colour.g == 0.0 {
                    continue;
                }
                let range = if (colour.r * 255.0).round() == 2.0 {
                    &mut pocket
                } else {
                    &mut plain
                };
                *range = (range.0.min(uv.y), range.1.max(uv.y));
            }
        }
        let close = |(low, high): (f32, f32), half: f32| {
            (low + half).abs() < 1.0e-3 && (high - half).abs() < 1.0e-3
        };
        assert!(close(pocket, 5.25), "pocket edge laterals {pocket:?}");
        assert!(close(plain, 3.5), "1+1 laterals {plain:?}");
    }
}
