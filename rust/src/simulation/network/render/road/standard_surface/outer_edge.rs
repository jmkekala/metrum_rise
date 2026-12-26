// SPDX-License-Identifier: GPL-3.0-or-later

//! The metres in from a pavement's outer edge (`RENDER-106`), which road_path.gdshader thins into
//! grass. The sidewalk layer's paving lies in world space, so its UVs are free to carry them: each
//! vertex has the distances to the two stretches of the piece's outer chains nearest its triangle,
//! linear over it, and the shader takes the smaller. A chain stops where another surface goes on
//! (a mouth, an attached walkway's ribbon), so no joint, kerb or median counts as an edge; a piece
//! with no bank beside it (a bridge deck, a tunnel, a tunnel's walled approach) has none at all.

use crate::simulation::network::roadbed::{BandKind, PieceMesh, RoadVec3, StripKind};
use godot::prelude::Vector2;

// Metres in from an edge that is not there: far past any grass.
const FAR_M: f32 = 1000.0;
/// The UV of a vertex with no outer edge near it.
pub(super) const NO_EDGE: Vector2 = Vector2::new(FAR_M, FAR_M);

// No neighbour on the chain.
const NONE: u32 = u32::MAX;
// How far a triangle may reach past a stretch's line or a chain's end and still lie beside it, m.
const BESIDE_M: f64 = 0.01;
// How far a band's end may lean past the square to its chain's last stretch, metres a metre in: an
// arc's last chord is up to half a step off the arc's own direction there.
const END_LEAN: f64 = 0.2;
// Cosine of the sharpest turn of an edge that goes on, an arc's step: about 25 degrees.
const GENTLE: f64 = 0.9;

/// Whether grass lies beside the piece's outer chains: it stands on the ground, which no wall
/// retains there.
pub(super) fn has_bank(piece: &PieceMesh) -> bool {
    piece.strip_kind() == Some(StripKind::Skirt) && !piece.retained()
}

/// The lateral offsets of a span's two outer edges, smallest first; no edge beside a span without
/// a bank. `O(1)`.
pub(super) fn span_edges(piece: &PieceMesh) -> [f32; 2] {
    let mut edges = [-FAR_M, FAR_M];
    if has_bank(piece)
        && let [first, second] = piece.outer_chains()
    {
        let lateral = |vertices: &[u32]| piece.road_space()[vertices[0] as usize][1];
        let (a, b) = (lateral(first.vertices()), lateral(second.vertices()));
        edges = [a.min(b), a.max(b)];
    }
    edges
}

/// A node piece's outer chains by vertex.
pub(super) struct OuterLinks {
    // Per vertex the one before and after it on its chain, `NONE` past an end; empty without a
    // bank.
    links: Vec<[u32; 2]>,
    // Whether the stretch from a vertex to the next is a walkway's; empty in a piece without one.
    walkway: Vec<bool>,
}

impl OuterLinks {
    /// Reads the chains of `piece`. `O(vertices + walkway triangles)`, at most two allocations, at
    /// the edit that builds it.
    pub(super) fn of(piece: &PieceMesh) -> Self {
        if !has_bank(piece) {
            return Self { links: Vec::new(), walkway: Vec::new() };
        }
        let mut links = vec![[NONE; 2]; piece.positions().len()];
        for chain in piece.outer_chains() {
            for pair in chain.vertices().windows(2) {
                links[pair[0] as usize][1] = pair[1];
                links[pair[1] as usize][0] = pair[0];
            }
        }
        let ribbons = piece.band_triangles(BandKind::Footpath);
        let mut walkway = vec![false; if ribbons.is_empty() { 0 } else { links.len() }];
        for triangle in ribbons {
            for i in 0..3 {
                let (a, b) = (triangle[i], triangle[(i + 1) % 3]);
                if links[a as usize][1] == b {
                    walkway[a as usize] = true;
                } else if links[b as usize][1] == a {
                    walkway[b as usize] = true;
                }
            }
        }
        Self { links, walkway }
    }

    /// The UVs of `triangle` of a walkway (`walkway`) or a sidewalk: the distances to its sides on
    /// a chain, and at a corner that only touches one to the stretches of its own kind it lies
    /// beside there, the nearest two. `O(1)`.
    pub(super) fn insets(
        &self,
        positions: &[RoadVec3],
        triangle: [u32; 3],
        walkway: bool,
    ) -> [Vector2; 3] {
        let mut uvs = [NO_EDGE; 3];
        if self.links.is_empty() {
            return uvs;
        }
        let at = |vertex: u32| {
            let point = positions[vertex as usize];
            [point.x, point.z]
        };
        let corners = triangle.map(at);
        let mut lines: [Option<[f64; 3]>; 9] = [None; 9];
        let mut on_side = [false; 3];
        for i in 0..3 {
            let j = (i + 1) % 3;
            let (a, b) = (triangle[i], triangle[j]);
            // The road lies left of a chain, whichever way the triangle winds.
            let side = if self.links[a as usize][1] == b {
                [a, b]
            } else if self.links[b as usize][1] == a {
                [b, a]
            } else {
                continue;
            };
            on_side[i] = true;
            on_side[j] = true;
            lines[i] = inward(at(side[0]), at(side[1]))
                .and_then(|normal| distances(at(side[0]), normal, corners));
        }
        for i in 0..3 {
            let vertex = triangle[i];
            let [before, after] = self.links[vertex as usize];
            if on_side[i] || (before == NONE && after == NONE) {
                continue;
            }
            let here = corners[i];
            let own = |from: u32| self.walkway.get(from as usize).is_some_and(|&w| w) == walkway;
            let normals = [
                (before != NONE && own(before)).then(|| inward(at(before), here)).flatten(),
                (after != NONE && own(vertex)).then(|| inward(here, at(after))).flatten(),
            ];
            // Only a triangle beside a stretch counts: past its end the edge turns into the road
            // or stops, at a joint. One past both stretches of an edge that goes on with a gentle
            // turn lies in the turn, beside both.
            let goes_on =
                matches!(normals, [Some(a), Some(b)] if a[0] * b[0] + a[1] * b[1] > GENTLE);
            let beside = |side: usize| {
                normals[side].is_some_and(|normal| {
                    let out = if side == 0 { 1.0 } else { -1.0 };
                    let along = [normal[1] * out, -normal[0] * out];
                    corners.iter().all(|p| {
                        let [x, z] = [p[0] - here[0], p[1] - here[1]];
                        let inside = (x * normal[0] + z * normal[1]).max(0.0);
                        x * along[0] + z * along[1] <= BESIDE_M + inside * END_LEAN
                    })
                })
            };
            let beside = [beside(0), beside(1)];
            for side in 0..2 {
                if (beside[side] || (goes_on && !beside[1 - side]))
                    && let Some(normal) = normals[side]
                {
                    lines[3 + 3 * side + i] = distances(here, normal, corners);
                }
            }
        }
        // The two nearest over the triangle, the first found of equals.
        let mut nearest: [Option<[f64; 3]>; 2] = [None; 2];
        let sum = |line: Option<[f64; 3]>| line.map_or(f64::INFINITY, |d| d.iter().sum());
        for line in lines.into_iter().flatten() {
            if sum(Some(line)) < sum(nearest[0]) {
                nearest = [Some(line), nearest[0]];
            } else if sum(Some(line)) < sum(nearest[1]) {
                nearest[1] = Some(line);
            }
        }
        for (i, uv) in uvs.iter_mut().enumerate() {
            let metres = |line: Option<[f64; 3]>| line.map_or(FAR_M, |d| d[i] as f32);
            *uv = Vector2::new(metres(nearest[0]), metres(nearest[1]));
        }
        uvs
    }
}

fn unit([x, z]: [f64; 2]) -> Option<[f64; 2]> {
    let length = x.hypot(z);
    (length > 1.0e-6).then(|| [x / length, z / length])
}

// The unit normal of a chain's stretch from `a` to `b` into the road, on its left.
fn inward(a: [f64; 2], b: [f64; 2]) -> Option<[f64; 2]> {
    unit([a[1] - b[1], b[0] - a[0]])
}

// The distances of `corners` from the line through `from` square to `normal`; none where the
// triangle reaches across it, which is then not an edge beside the triangle.
fn distances(from: [f64; 2], normal: [f64; 2], corners: [[f64; 2]; 3]) -> Option<[f64; 3]> {
    let d = corners.map(|p| (p[0] - from[0]) * normal[0] + (p[1] - from[1]) * normal[1]);
    (d.iter().all(|&d| d >= -BESIDE_M)).then(|| d.map(|d| d.max(0.0)))
}

#[cfg(test)]
mod tests {
    use super::super::super::RoadRenderer;
    use super::*;
    use crate::simulation::network::graph::{RegionGraph, SidewalkSides};
    use crate::simulation::network::roadbed::{PieceId, RoadbedSystem};
    use crate::simulation::network::roadbed::fixtures::{
        STREET, bend, cul_de_sac, footpath_fixtures, mixed_profiles, t_junction,
        t_right_pocket_one_sided,
    };
    use crate::simulation::network::types::EdgeClass;
    use crate::simulation::terrain::TerrainSystem;

    fn compiled(graph: &RegionGraph) -> RoadbedSystem {
        let mut roadbed = RoadbedSystem::new_with_chunk_grid(512.0, -256.0, -256.0);
        roadbed.compile_dirty(graph);
        assert!(roadbed.failed_nodes().is_empty());
        roadbed
    }

    // The sidewalk layer's points, several a triangle, with the metres in from the outer edge the
    // shader reads there (road_path.gdshader).
    fn drawn(graph: &RegionGraph, roadbed: &RoadbedSystem) -> Vec<([f64; 2], f64, bool)> {
        let terrain = TerrainSystem::with_chunking(256, 256, 1.0, 8, 0.0);
        let mesh = RoadRenderer.generate_mesh_data_with_surface(graph, &terrain, roadbed);
        let mut points = Vec::new();
        for (index, triangle) in mesh.sidewalk_vertices.as_chunks::<3>().0.iter().enumerate() {
            let uvs = &mesh.sidewalk_uvs[index * 3..index * 3 + 3];
            let colour = mesh.sidewalk_colors[index * 3];
            let half_m = f64::from((colour.r * 255.0).round()) * 0.05;
            for weights in [
                [1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0],
                [0.9, 0.05, 0.05],
                [0.05, 0.9, 0.05],
                [0.05, 0.05, 0.9],
                [0.48, 0.48, 0.04],
                [0.48, 0.04, 0.48],
                [0.04, 0.48, 0.48],
            ] {
                let mix = |value: &dyn Fn(usize) -> f32| -> f64 {
                    (0..3).map(|i| f64::from(value(i)) * weights[i]).sum()
                };
                let (u, v) = (mix(&|i| uvs[i].x), mix(&|i| uvs[i].y));
                let stretch = colour.g > 0.5 && half_m > 0.0;
                let inset_m = match stretch {
                    // Bit 6 of a walkway's blue: no bank beside it.
                    true if (colour.b * 255.0).round() >= 64.0 => f64::from(FAR_M),
                    true => half_m - v.abs(),
                    false => u.min(v),
                };
                let p = [mix(&|i| triangle[i].x), mix(&|i| triangle[i].z)];
                points.push((p, inset_m, colour.g > 0.5));
            }
        }
        points
    }

    // The distance of `p` on a walkway or a sidewalk from the outer chains of the same with a bank
    // beside them (a sidewalk's joint with a walkway is not beside the walkway's edges), and
    // whether it is taken at a chain's corner.
    fn distance_to_edge(
        graph: &RegionGraph,
        roadbed: &RoadbedSystem,
        p: [f64; 2],
        walkway: bool,
    ) -> (f64, bool) {
        let spans = (0..graph.edge_count())
            .filter_map(|edge| Some((PieceId::Span(edge), roadbed.span_piece(edge)?.mesh())));
        let nodes = (0..graph.node_count() as u32)
            .filter_map(|node| Some((PieceId::Node(node), roadbed.node_piece(node)?.mesh())));
        let mut best = (f64::from(FAR_M), false);
        for (id, piece) in spans.chain(nodes).filter(|(_, piece)| has_bank(piece)) {
            for chain in piece.outer_chains() {
                for pair in chain.vertices().windows(2) {
                    let [a, b] = [pair[0], pair[1]].map(|v| piece.positions()[v as usize]);
                    let (dx, dz) = (b.x - a.x, b.z - a.z);
                    let inside = 0.01 / dx.hypot(dz);
                    let x = (a.x + b.x) * 0.5 - dz * inside;
                    let z = (a.z + b.z) * 0.5 + dx * inside;
                    let band = roadbed.piece_band_at(id, x, z);
                    if (band == Some(BandKind::Footpath)) != walkway {
                        continue;
                    }
                    let t = ((p[0] - a.x) * dx + (p[1] - a.z) * dz) / (dx * dx + dz * dz);
                    let at = t.clamp(0.0, 1.0);
                    let d = (p[0] - a.x - dx * at).hypot(p[1] - a.z - dz * at);
                    if d < best.0 {
                        best = (d, at != t);
                    }
                }
            }
        }
        best
    }

    // Within the widest grass the drawn metres are the true ones, on spans, corners, caps, bends,
    // turning circles and where a path meets a street, on one or both sides; at a turn into the
    // road, where the nearest point is a corner, they may count a little less. Farther in none
    // reads as an edge: kerbs, medians, mouths and joints are none.
    #[test]
    fn the_drawn_metres_are_those_to_the_outer_edge() {
        let mut graphs = vec![
            ("t".to_string(), t_junction(true)),
            ("bend".to_string(), bend(80.0, 60.0, true)),
            ("mixed".to_string(), mixed_profiles(true)),
            ("left".to_string(), t_right_pocket_one_sided(SidewalkSides::LEFT)),
            ("right".to_string(), t_right_pocket_one_sided(SidewalkSides::RIGHT)),
            ("circle".to_string(), cul_de_sac(STREET, Some(24.0), (30.0, 0.02, 80.0), true)),
        ];
        graphs.extend(footpath_fixtures(false));
        graphs.extend(footpath_fixtures(true));
        for (name, graph) in graphs {
            let roadbed = compiled(&graph);
            let (mut edge, mut inner) = (0, 0);
            for (p, inset_m, walkway) in drawn(&graph, &roadbed) {
                let (true_m, corner) = distance_to_edge(&graph, &roadbed, p, walkway);
                if true_m > 0.5 {
                    assert!(inset_m > 0.34, "{name} at {p:?}: {inset_m}, {true_m} m in");
                    inner += 1;
                } else if corner {
                    assert!(inset_m > true_m * 0.65 - 0.02, "{name} at {p:?}: {inset_m} {true_m}");
                } else {
                    let slack = 0.02 + true_m * 0.12;
                    assert!((inset_m - true_m).abs() < slack, "{name} at {p:?}: {inset_m} {true_m}");
                    edge += 1;
                }
            }
            assert!(edge > 40 && inner > 40, "{name}: {edge} {inner}");
        }
    }

    // A bridge's deck and a tunnel's floor have no edge, sidewalk or walkway; the same roads on the
    // ground do.
    #[test]
    fn a_deck_and_a_tunnel_have_no_grass() {
        for class in [EdgeClass::Standard, EdgeClass::Bridge, EdgeClass::Tunnel] {
            let mut graph = mixed_profiles(false);
            for edge in 0..graph.edge_count() {
                graph.edge_mut(edge).class = class;
            }
            graph.rebuild_intersection_clips();
            let roadbed = compiled(&graph);
            let points = drawn(&graph, &roadbed);
            let edges = points.iter().filter(|(_, inset_m, _)| *inset_m < 0.3).count();
            assert_eq!(edges > 0, class == EdgeClass::Standard, "{class:?}: {edges}");
            assert!(points.len() > 1000);
        }
    }
}
