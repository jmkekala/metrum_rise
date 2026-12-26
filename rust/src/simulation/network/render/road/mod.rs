// SPDX-License-Identifier: GPL-3.0-or-later

//! Compiled roadbed renderer coordinator.

use crate::config::ROAD_DECAL_RENDER_Z_BIAS_M;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::{RoadVec3, RoadbedSystem, SurfaceChunkKey};
use crate::simulation::terrain::render_frame_local;
use crate::simulation::terrain::graded::{NoSites, SiteSource};
use crate::{debug, debug_log};
use godot::prelude::*;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;

use super::{NetworkMeshData, NetworkMeshOwner, RoadChunkMap, TransitRenderer};
use crate::simulation::network::roadbed::PieceId;
use standard_surface::CompiledSurfaceCoverage;

mod chunks;
/// Intersection crosswalk markings.
pub mod crosswalks;
/// Cosmetic Finnish crossing and speed-limit sign placement.
pub(crate) mod road_signs;
/// Roadbed rendering: piece surfaces, bridge structures and lane markings.
pub mod standard_surface;
pub(crate) mod street_lights;
mod verge;
mod preview_parts;

pub(crate) use preview_parts::PreviewOverlayParts;
pub(crate) use standard_surface::lane_line_offsets;

pub(super) const MIN_SEGMENT_LEN: f32 = 0.01;
pub(super) const MARKING_RENDER_Z_BIAS_M: f32 = ROAD_DECAL_RENDER_Z_BIAS_M;

// Discriminants index `NetworkMeshData`'s nine layers.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MeshLayer {
    Skirt = 0,
    Curb = 1,
    RaisedStep = 2,
    Sidewalk = 3,
    Road = 4,
    Marking = 5,
    Concrete = 6,
    Lining = 7,
    MedianGrass = 8,
}

/// Top-surface road renderer built entirely from compiled roadbed ownership.
pub struct RoadRenderer;

impl RoadRenderer {
    /// Generates road mesh data for every published roadbed piece.
    pub fn generate_mesh_data_with_surface(
        &self,
        graph: &RegionGraph,
        terrain: &crate::simulation::terrain::TerrainSystem,
        roadbed: &RoadbedSystem,
    ) -> NetworkMeshData {
        let compiled_surface = standard_surface::build_compiled_surface_coverage(graph, roadbed);
        let mut mesh = NetworkMeshData::new();
        emit_into(
            &mut mesh,
            graph,
            terrain,
            roadbed,
            &NoSites,
            &compiled_surface,
            &compiled_surface,
        );
        mesh
    }

    /// The render chunks, beyond `target_chunks`, whose street lights or signs may change with the
    /// pieces in `target_chunks` built after roadbed generation `built_after` (every covered
    /// piece when `None`): the chunks of the edges [`street_lights::furniture_dependents`] names.
    /// A publication adds them to its targets, so a road whose lanes, family or lights change
    /// re-spaces the lights of its whole street and of the streets meeting it, in every chunk
    /// they cross, as a full emission draws them. `O(pieces in the targets)` for the coverage,
    /// plus that walk and `O(1)` per named edge.
    pub(crate) fn street_furniture_chunks(
        &self,
        graph: &RegionGraph,
        roadbed: &RoadbedSystem,
        target_chunks: &BTreeSet<SurfaceChunkKey>,
        built_after: Option<u64>,
    ) -> BTreeSet<SurfaceChunkKey> {
        let coverage = standard_surface::build_compiled_surface_coverage_for_chunks(
            graph,
            roadbed,
            target_chunks,
            built_after,
        );
        street_lights::furniture_dependents(
            graph,
            &coverage.rebuilt_edges,
            &coverage.rebuilt_nodes,
        )
        .into_iter()
        .flat_map(|edge| roadbed.piece_render_chunks(PieceId::Span(edge)))
        .copied()
        .filter(|chunk| !target_chunks.contains(chunk))
        .collect()
    }

    /// Generates complete replacement meshes for a bounded set of render chunks.
    ///
    /// First lifts the lanes of the covered pieces a compile built after roadbed generation
    /// `lanes_built_after` onto their surface, or of every covered piece when `None`: a piece
    /// that did not change since the last publication left its lanes where they were, so a
    /// local publication re-lifts only the edit's owners, `O(their lane points)`.
    ///
    /// With `lanes_built_after`, `published` holds every chunk of that publication: a target
    /// chunk keeps its unchanged owners' published triangles and only the rebuilt pieces are
    /// emitted again; street lights and signs, placed along whole streets, are placed again for
    /// every covered edge. That is `O(rebuilt pieces + chunk vertices)` instead of
    /// `O(pieces in the chunks)`, and test builds check it equals emitting every piece.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn generate_mesh_chunks_with_surface(
        &self,
        graph: &RegionGraph,
        lane_system: &mut crate::simulation::network::lanes::LaneSystem,
        terrain: &crate::simulation::terrain::TerrainSystem,
        sites: &dyn SiteSource,
        roadbed: &RoadbedSystem,
        target_chunks: &BTreeSet<SurfaceChunkKey>,
        lanes_built_after: Option<u64>,
        published: &RoadChunkMap,
    ) -> BTreeMap<SurfaceChunkKey, NetworkMeshData> {
        let road_debug = debug::Channel::Road.enabled();
        let total_start = road_debug.then(Instant::now);
        let compiled_surface = standard_surface::build_compiled_surface_coverage_for_chunks(
            graph,
            roadbed,
            target_chunks,
            lanes_built_after,
        );
        lane_system.sync_heights_to_visible_surface_for_owners(
            graph,
            roadbed,
            &compiled_surface.rebuilt_edges,
            &compiled_surface.rebuilt_nodes,
        );
        let emit = |pieces: &CompiledSurfaceCoverage| {
            emit_chunks(
                graph,
                terrain,
                roadbed,
                sites,
                target_chunks,
                pieces,
                &compiled_surface,
            )
        };
        let spliced = lanes_built_after.and_then(|_| {
            let mut fresh = emit(&compiled_surface.rebuilt());
            splice_chunks(target_chunks, published, &mut fresh, |owner| {
                compiled_surface.keeps(owner)
            })
        });
        let was_spliced = spliced.is_some();
        let chunks = match spliced {
            Some(chunks) => {
                #[cfg(debug_assertions)]
                assert_same_chunks(&chunks, &emit(&compiled_surface));
                chunks
            }
            None => emit(&compiled_surface),
        };
        if road_debug {
            debug_log!(
                "road",
                "road_mesh_generate target_chunks={} covered_edges={} covered_nodes={} rebuilt_edges={} rebuilt_nodes={} spliced={} output_chunks={} vertices={} total_ms={:.3}",
                target_chunks.len(),
                compiled_surface.edge_indices.len(),
                compiled_surface.node_ids.len(),
                compiled_surface.rebuilt_edges.len(),
                compiled_surface.rebuilt_nodes.len(),
                was_spliced,
                chunks.len(),
                chunks
                    .values()
                    .map(NetworkMeshData::vertex_count)
                    .sum::<usize>(),
                total_start
                    .map(|start| start.elapsed().as_secs_f64() * 1000.0)
                    .unwrap_or(0.0)
            );
        }
        chunks
    }
}

/// One render chunk of a road-tool preview, below the chunk (`ROAD-68-H` round 3, open question
/// 63 (b)): what Godot draws over the resident published chunk and which of its runs it
/// collapses meanwhile. The published chunk with those runs dropped and the overlay merged is the
/// chunk the commit publishes from the same pieces, lights and signs aside.
#[derive(Debug)]
pub(crate) struct PreviewChunk {
    /// The rebuilt pieces' triangles in the chunk's frame, sealed, without street lights or
    /// signs: the commit's own emission of exactly those pieces.
    pub(crate) overlay: Arc<NetworkMeshData>,
    /// `[layer, start, end]` vertex ranges of the published chunk's runs the overlay replaces,
    /// by layer, ascending; empty where nothing is published.
    pub(crate) hidden: Vec<[u32; 3]>,
    /// The published chunk's positions in `hidden`'s ranges, in their order: what Godot puts
    /// back when a run is shown again.
    pub(crate) hidden_positions: Vec<Vector3>,
}

#[cfg(test)]
impl PreviewChunk {
    // Whether two previews of a chunk are the same bit for bit: the overlay's payload and its
    // seal, the hidden runs and their positions.
    pub(crate) fn same_preview(&self, other: &Self) -> bool {
        let bits = |positions: &[Vector3]| -> Vec<[u32; 3]> {
            positions
                .iter()
                .map(|p| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()])
                .collect()
        };
        self.overlay.same_payload(&other.overlay)
            && self.overlay.render_payload_validated() == other.overlay.render_payload_validated()
            && self.hidden == other.hidden
            && bits(&self.hidden_positions) == bits(&other.hidden_positions)
    }
}

impl RoadRenderer {
    /// The road-tool preview's sub-chunk payload (`ROAD-68-H` round 3): for each target chunk
    /// with anything to change, the rebuilt pieces' triangles (`closure`'s owners with a piece,
    /// emitted as the commit emits them) and the runs of the `published` chunk that `closure`'s
    /// owners hold, which are exactly what the commit's splice drops (test builds check both
    /// against the splice). `closure` holds every owner the preview's delta covers, with whether
    /// it built a piece. `None` if a searched run has no owner.
    /// `O(rebuilt pieces' triangles + closure * layers * log runs + hidden vertices)`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn generate_preview_overlay(
        &self,
        graph: &RegionGraph,
        terrain: &crate::simulation::terrain::TerrainSystem,
        sites: &dyn SiteSource,
        roadbed: &RoadbedSystem,
        target_chunks: &BTreeSet<SurfaceChunkKey>,
        closure: &[(PieceId, bool)],
        built_after: u64,
        published: &RoadChunkMap,
    ) -> Option<BTreeMap<SurfaceChunkKey, PreviewChunk>> {
        let rebuilt = standard_surface::coverage_of_pieces(
            graph,
            closure.iter().filter(|(_, built)| *built).map(|(id, _)| *id),
        );
        let mut overlay = emit_chunks(
            graph,
            terrain,
            roadbed,
            sites,
            target_chunks,
            &rebuilt,
            &standard_surface::coverage_of_pieces(graph, []),
        );
        let mut owners: Vec<_> = closure
            .iter()
            .map(|(id, _)| match *id {
                PieceId::Span(edge) => NetworkMeshOwner::Edge(edge),
                PieceId::Node(node) => NetworkMeshOwner::Node(node),
            })
            .collect();
        owners.sort_unstable_by_key(|&owner| super::ownership::owner_order(owner));
        owners.dedup();
        #[cfg(debug_assertions)]
        let splice = standard_surface::build_compiled_surface_coverage_for_chunks(
            graph,
            roadbed,
            target_chunks,
            Some(built_after),
        );
        #[cfg(debug_assertions)]
        assert!(
            splice.rebuilt_edges == rebuilt.edge_indices
                && splice.rebuilt_nodes == rebuilt.node_ids,
            "the overlay emits exactly the splice's fresh pieces"
        );
        #[cfg(not(debug_assertions))]
        let _ = built_after;
        let mut chunks = BTreeMap::new();
        for &chunk in target_chunks {
            let overlay = overlay.remove(&chunk).unwrap_or_default();
            let mut hidden_positions = Vec::new();
            let hidden = match published.get(&chunk) {
                Some(mesh) => {
                    let hidden = mesh.owner_vertex_ranges(&owners, &mut hidden_positions)?;
                    #[cfg(debug_assertions)]
                    assert_eq!(
                        hidden,
                        mesh.vertex_ranges_dropped(|owner| splice.keeps(owner)),
                        "chunk {chunk:?}: the hidden runs are the runs the splice drops"
                    );
                    hidden
                }
                None => Vec::new(),
            };
            if overlay.is_empty() && hidden.is_empty() {
                continue;
            }
            chunks.insert(
                chunk,
                PreviewChunk {
                    overlay: overlay.seal(),
                    hidden,
                    hidden_positions,
                },
            );
        }
        Some(chunks)
    }
}

// Emits `pieces` (surfaces, bridges, markings and the zebras they carry) and the street lights
// and signs of every `covered` edge into the target chunks.
fn emit_chunks(
    graph: &RegionGraph,
    terrain: &crate::simulation::terrain::TerrainSystem,
    roadbed: &RoadbedSystem,
    sites: &dyn SiteSource,
    target_chunks: &BTreeSet<SurfaceChunkKey>,
    pieces: &CompiledSurfaceCoverage,
    covered: &CompiledSurfaceCoverage,
) -> BTreeMap<SurfaceChunkKey, NetworkMeshData> {
    let (chunk_origin_x_m, chunk_origin_z_m) = roadbed.chunk_origin_m();
    let mut mesh = NetworkMeshData::new_chunk_partitioned(
        roadbed.chunk_span_m(),
        chunk_origin_x_m,
        chunk_origin_z_m,
        target_chunks.clone(),
    );
    emit_into(&mut mesh, graph, terrain, roadbed, sites, pieces, covered);
    mesh.into_partitioned_chunks()
}

// Emits `pieces` and the street lights and signs of every `covered` edge into `mesh`. It reads
// only the graph, the pieces and the terrain, never lanes, so a preview's pieces emit the chunks
// the commit publishes from the same pieces (`ROAD-68-F`).
fn emit_into(
    mesh: &mut NetworkMeshData,
    graph: &RegionGraph,
    terrain: &crate::simulation::terrain::TerrainSystem,
    roadbed: &RoadbedSystem,
    sites: &dyn SiteSource,
    pieces: &CompiledSurfaceCoverage,
    covered: &CompiledSurfaceCoverage,
) {
    // Lights and signs read only the graph, roadbed and terrain (signs keep clear of the
    // lights), so they are placed while the pieces are emitted, then pushed after them as the
    // serial passes pushed them: each chunk's payload is the same.
    let (lights, signs) = crate::thread_pools::install(|| {
        rayon::join(
            || {
                crosswalks::prepare_crosswalks(mesh, graph, roadbed, pieces);
                standard_surface::emit_piece_surfaces(mesh, graph, roadbed, pieces);
                standard_surface::emit_bridge_structures(
                    mesh, graph, roadbed, terrain, sites, pieces,
                );
                standard_surface::emit_compiled_lane_markings(mesh, graph, roadbed, pieces);
            },
            || {
                let mut ground = verge::VergeGround::new(terrain, roadbed);
                let lights =
                    street_lights::place_street_lights(graph, roadbed, &mut ground, covered);
                let signs = road_signs::place_road_signs(
                    graph,
                    roadbed,
                    &mut ground,
                    covered,
                    &lights,
                );
                (lights, signs)
            },
        )
        .1
    });
    debug_assert!(mesh.street_lights.is_empty() && mesh.road_signs.is_empty());
    for light in lights {
        mesh.push_street_light(light);
    }
    for sign in signs {
        mesh.push_road_sign(sign);
    }
}

// The target chunks assembled from the `published` meshes and `fresh` (the rebuilt pieces'
// triangles with every covered edge's lights and signs), keeping the published triangles of
// the owners `keep` admits; `None` if a published chunk holds a run without an owner.
fn splice_chunks(
    target_chunks: &BTreeSet<SurfaceChunkKey>,
    published: &RoadChunkMap,
    fresh: &mut BTreeMap<SurfaceChunkKey, NetworkMeshData>,
    keep: impl Fn(NetworkMeshOwner) -> bool + Sync,
) -> Option<BTreeMap<SurfaceChunkKey, NetworkMeshData>> {
    // Each chunk is spliced from its own published and fresh meshes alone, so on a pool worker
    // (the commit's publication) the chunks are spliced in parallel and collected in chunk
    // order (`ROAD-68-G` part 7). Outside the pools (the road tool's preview, a few chunks)
    // they are spliced here: entering the pool cost the preview more than it saved. The chunks
    // are the same either way. O(chunks) setup.
    let chunks: Vec<_> = target_chunks
        .iter()
        .map(|&chunk| (chunk, fresh.remove(&chunk).unwrap_or_default()))
        .collect();
    let splice = |(chunk, fresh_chunk): (SurfaceChunkKey, NetworkMeshData)| {
        let mesh = match published.get(&chunk) {
            Some(old) => NetworkMeshData::splice_owners(old, &fresh_chunk, &keep)?,
            None => fresh_chunk,
        };
        Some((chunk, mesh))
    };
    let spliced: Option<Vec<_>> = if rayon::current_thread_index().is_some() {
        chunks.into_par_iter().map(splice).collect()
    } else {
        chunks.into_iter().map(splice).collect()
    };
    Some(
        spliced?
            .into_iter()
            .filter(|(_, mesh)| !mesh.is_empty())
            .collect(),
    )
}

// Test builds: a spliced publication equals emitting every covered piece, chunk for chunk.
#[cfg(debug_assertions)]
fn assert_same_chunks(
    spliced: &BTreeMap<SurfaceChunkKey, NetworkMeshData>,
    full: &BTreeMap<SurfaceChunkKey, NetworkMeshData>,
) {
    let filled = |chunks: &BTreeMap<SurfaceChunkKey, NetworkMeshData>| {
        chunks
            .iter()
            .filter(|(_, mesh)| !mesh.is_empty())
            .map(|(&chunk, _)| chunk)
            .collect::<Vec<_>>()
    };
    assert_eq!(filled(spliced), filled(full), "spliced road chunks differ");
    for (chunk, mesh) in spliced {
        assert!(
            mesh.same_payload(&full[chunk]),
            "spliced road chunk {chunk:?} differs from emitting every piece"
        );
    }
}

impl TransitRenderer for RoadRenderer {
    fn generate_mesh_data(
        &self,
        graph: &RegionGraph,
        terrain: &crate::simulation::terrain::TerrainSystem,
    ) -> NetworkMeshData {
        let mut temporary_roadbed = RoadbedSystem::new(RegionGraph::CHUNK_SIZE);
        temporary_roadbed.compile_dirty(graph);
        self.generate_mesh_data_with_surface(graph, terrain, &temporary_roadbed)
    }
}

#[cfg(test)]
pub(super) fn push_quad(
    mesh: &mut NetworkMeshData,
    layer: MeshLayer,
    vertices: [Vector3; 4],
    uvs: [Vector2; 4],
    color: Color,
) {
    let vertices = vertices.map(world_point);
    push_triangle(
        mesh,
        layer,
        [vertices[0], vertices[1], vertices[2]],
        [uvs[0], uvs[1], uvs[2]],
        color,
    );
    push_triangle(
        mesh,
        layer,
        [vertices[0], vertices[2], vertices[3]],
        [uvs[0], uvs[2], uvs[3]],
        color,
    );
}

// World metres of an f32 render vertex, exactly.
pub(super) fn world_point(vertex: Vector3) -> RoadVec3 {
    RoadVec3::new(f64::from(vertex.x), f64::from(vertex.y), f64::from(vertex.z))
}

// The f32 world vertex of a world point, for winding, normals and paint frames.
pub(super) fn render_point(point: RoadVec3) -> Vector3 {
    Vector3::new(point.x as f32, point.y as f32, point.z as f32)
}

pub(super) fn push_triangle(
    mesh: &mut NetworkMeshData,
    layer: MeshLayer,
    mut vertices: [RoadVec3; 3],
    mut uvs: [Vector2; 3],
    color: Color,
) {
    if winds_backwards(vertices) {
        vertices.swap(1, 2);
        uvs.swap(1, 2);
    }

    push_triangle_preserving_winding(mesh, layer, vertices, uvs, color);
}

// Whether a top triangle's render vertices run against the layers' winding.
fn winds_backwards(vertices: [RoadVec3; 3]) -> bool {
    let points = vertices.map(render_point);
    (points[1].x - points[0].x) * (points[2].z - points[0].z)
        - (points[1].z - points[0].z) * (points[2].x - points[0].x)
        < 0.0
}

// A triangle of a gravel road's surface (`ROAD-148`), on the road layer. Gravel carries no zebra
// paint, so its `CUSTOM0` holds `surface` instead (`top_surface.rs`), with a zero where the shader
// reads the paint's mark.
pub(super) fn push_gravel_triangle(
    mesh: &mut NetworkMeshData,
    mut vertices: [RoadVec3; 3],
    mut uvs: [Vector2; 3],
    color: Color,
    mut surface: [Vector4; 3],
) {
    if winds_backwards(vertices) {
        vertices.swap(1, 2);
        uvs.swap(1, 2);
        surface.swap(1, 2);
    }
    let normal = top_normal(vertices);
    push_triangle_to_layer_with_crossing(
        mesh,
        MeshLayer::Road,
        vertices,
        uvs,
        color,
        normal,
        surface,
    );
}

pub(super) fn push_triangle_preserving_winding(
    mesh: &mut NetworkMeshData,
    layer: MeshLayer,
    vertices: [RoadVec3; 3],
    uvs: [Vector2; 3],
    color: Color,
) {
    push_triangle_to_layer(mesh, layer, vertices, uvs, color, top_normal(vertices));
}

// The upward unit normal of a triangle's render vertices.
fn top_normal(vertices: [RoadVec3; 3]) -> Vector3 {
    let points = vertices.map(render_point);
    let normal = (points[1] - points[0]).cross(points[2] - points[0]);
    if normal.length_squared() <= 1e-8 {
        Vector3::UP
    } else if normal.y < 0.0 {
        (-normal).normalized()
    } else {
        normal.normalized()
    }
}

pub(super) fn push_triangle_preserving_winding_with_exact_normal(
    mesh: &mut NetworkMeshData,
    layer: MeshLayer,
    vertices: [RoadVec3; 3],
    uvs: [Vector2; 3],
    color: Color,
    mut normal: Vector3,
) {
    if normal.length_squared() <= 1e-8 {
        normal = Vector3::UP;
    } else {
        normal = normal.normalized();
    }

    push_triangle_to_layer(mesh, layer, vertices, uvs, color, normal);
}

impl NetworkMeshData {
    // Signs use the same chunk ownership and local-coordinate contract as pole instances.
    fn push_road_sign(&mut self, mut sign: road_signs::RoadSign) {
        if let Some(partition) = self.chunk_partition.as_mut() {
            let span = f64::from(partition.chunk_span_m);
            let chunk = (
                ((f64::from(sign.position.x) - f64::from(partition.chunk_origin_x_m)) / span)
                    .floor() as i32,
                ((f64::from(sign.position.z) - f64::from(partition.chunk_origin_z_m)) / span)
                    .floor() as i32,
            );
            if !partition.target_chunks.contains(&chunk) {
                return;
            }
            let (centre_x, centre_z) = partition.frame_centre(chunk);
            sign.position.x = render_frame_local(f64::from(sign.position.x), centre_x);
            sign.position.z = render_frame_local(f64::from(sign.position.z), centre_z);
            partition
                .chunks
                .entry(chunk)
                .or_insert_with(NetworkMeshData::new)
                .road_signs
                .push(sign);
            return;
        }
        self.road_signs.push(sign);
    }

    // Routes a light to the chunk holding its pole, in that chunk's frame; lights outside the
    // target chunks belong to another rebuild and are dropped.
    fn push_street_light(&mut self, mut light: street_lights::StreetLight) {
        if let Some(partition) = self.chunk_partition.as_mut() {
            // Keep world-space poles for sign clearance, including poles outside target chunks.
            self.street_lights.push(light);
            let chunk_span_m = f64::from(partition.chunk_span_m);
            let chunk = (
                ((f64::from(light.position.x) - f64::from(partition.chunk_origin_x_m))
                    / chunk_span_m)
                    .floor() as i32,
                ((f64::from(light.position.z) - f64::from(partition.chunk_origin_z_m))
                    / chunk_span_m)
                    .floor() as i32,
            );
            if !partition.target_chunks.contains(&chunk) {
                return;
            }
            let (centre_x, centre_z) = partition.frame_centre(chunk);
            light.position.x = render_frame_local(f64::from(light.position.x), centre_x);
            light.position.z = render_frame_local(f64::from(light.position.z), centre_z);
            partition
                .chunks
                .entry(chunk)
                .or_insert_with(NetworkMeshData::new)
                .street_lights
                .push(light);
            return;
        }
        self.street_lights.push(light);
    }
}

fn push_triangle_to_layer(
    mesh: &mut NetworkMeshData,
    layer: MeshLayer,
    vertices: [RoadVec3; 3],
    uvs: [Vector2; 3],
    color: Color,
    normal: Vector3,
) {
    if matches!(layer, MeshLayer::Road) {
        crosswalks::emit_triangle(mesh, vertices, uvs, color, normal);
    } else {
        push_triangle_to_layer_with_crossing(
            mesh,
            layer,
            vertices,
            uvs,
            color,
            normal,
            [Vector4::ZERO; 3],
        );
    }
}

// A partitioned mesh routes the triangle into its chunks' frames (`chunks.rs`); a plain mesh
// keeps it in f32 world space.
#[allow(clippy::too_many_arguments)]
fn push_triangle_to_layer_with_crossing(
    mesh: &mut NetworkMeshData,
    layer: MeshLayer,
    vertices: [RoadVec3; 3],
    uvs: [Vector2; 3],
    color: Color,
    normal: Vector3,
    crossing: [Vector4; 3],
) {
    if let Some(partition) = mesh.chunk_partition.as_mut() {
        let owner = mesh.current_owner;
        let triangle = chunks::WorldTriangle {
            points: &vertices,
            uvs: &uvs,
            paint: &crossing,
        };
        partition.route(&triangle, |chunk_mesh, local, uvs, paint| {
            chunk_mesh.current_owner = owner;
            chunk_mesh.push_layer_triangle(layer, local, uvs, color, normal, paint);
        });
        return;
    }
    mesh.push_layer_triangle(layer, vertices.map(render_point), uvs, color, normal, crossing);
}

impl NetworkMeshData {
    // Appends a triangle in this mesh's own coordinates; one exactly degenerate in f32 is skipped.
    fn push_layer_triangle(
        &mut self,
        layer: MeshLayer,
        vertices: [Vector3; 3],
        uvs: [Vector2; 3],
        color: Color,
        normal: Vector3,
        crossing: [Vector4; 3],
    ) {
        if (vertices[1] - vertices[0])
            .cross(vertices[2] - vertices[0])
            .length_squared()
            == 0.0
        {
            return;
        }
        if matches!(layer, MeshLayer::Road) {
            self.road_crossings.extend_from_slice(&crossing);
        }
        let target = match layer {
            MeshLayer::Skirt => (
                &mut self.skirt_vertices,
                &mut self.skirt_normals,
                &mut self.skirt_uvs,
                &mut self.skirt_colors,
            ),
            MeshLayer::Curb => (
                &mut self.curb_vertices,
                &mut self.curb_normals,
                &mut self.curb_uvs,
                &mut self.curb_colors,
            ),
            MeshLayer::RaisedStep => (
                &mut self.raised_step_vertices,
                &mut self.raised_step_normals,
                &mut self.raised_step_uvs,
                &mut self.raised_step_colors,
            ),
            MeshLayer::Sidewalk => (
                &mut self.sidewalk_vertices,
                &mut self.sidewalk_normals,
                &mut self.sidewalk_uvs,
                &mut self.sidewalk_colors,
            ),
            MeshLayer::Road => (
                &mut self.road_vertices,
                &mut self.road_normals,
                &mut self.road_uvs,
                &mut self.road_colors,
            ),
            MeshLayer::Marking => (
                &mut self.marking_vertices,
                &mut self.marking_normals,
                &mut self.marking_uvs,
                &mut self.marking_colors,
            ),
            MeshLayer::Concrete => (
                &mut self.concrete_vertices,
                &mut self.concrete_normals,
                &mut self.concrete_uvs,
                &mut self.concrete_colors,
            ),
            MeshLayer::Lining => (
                &mut self.lining_vertices,
                &mut self.lining_normals,
                &mut self.lining_uvs,
                &mut self.lining_colors,
            ),
            MeshLayer::MedianGrass => (
                &mut self.median_grass_vertices,
                &mut self.median_grass_normals,
                &mut self.median_grass_uvs,
                &mut self.median_grass_colors,
            ),
        };
        for index in 0..3 {
            target.0.push(vertices[index]);
            target.1.push(normal);
            target.2.push(uvs[index]);
            target.3.push(color);
        }
        let end = target.0.len();
        self.record_owner_triangle(layer as usize, end);
    }
}

// The road shader's gravel flag in the blue channel (`ROAD-148`), over the speed limit.
const GRAVEL_BIT: u8 = 1 << 7;

// Per-vertex road description for the asphalt shader (road_asphalt.gdshader), in 8-bit
// channels. Red: forward lanes (bits 0-2), parking lanes on the left (bit 3) and right (bit 4)
// kerb (`PARK-05`), left-hand traffic (bit 5), a shoulder instead of a sidewalk on the left (bit 6)
// and right (bit 7). Green: backward lanes (bits 0-2) and the median's
// width in half metres (bits 3-7), so the shader knows the carriageway is wider than its lanes.
// Blue: the speed limit in km/h (bits 0-6) and gravel (bit 7, `ROAD-148`). Alpha: the stretch's `road_condition` in its upper half.
pub(super) fn road_space_color(edge: &crate::simulation::network::graph::Edge) -> Color {
    let channel = |value: f32| value.round().clamp(0.0, 255.0) / 255.0;
    let red = edge.fwd_lanes.min(7)
        | (u8::from(edge.parking.left) << 3)
        | (u8::from(edge.parking.right) << 4)
        | (u8::from(crate::config::DRIVE_ON_LEFT) << 5)
        | (u8::from(!edge.sidewalk_sides().left()) << 6)
        | (u8::from(!edge.sidewalk_sides().right()) << 7);
    let median_halves = (edge.median_half_width() * 4.0).round().min(31.0) as u8;
    let green = edge.bkw_lanes.min(7) | (median_halves << 3);
    Color::from_rgba(
        channel(f32::from(red)),
        channel(f32::from(green)),
        channel(
            (edge.speed_limit * 3.6).round().min(127.0)
                + f32::from(if edge.lies_level() { GRAVEL_BIT } else { 0 }),
        ),
        channel(128.0 + 127.0 * road_condition(edge)),
    )
}

// Per-vertex footpath description for road_path.gdshader: half-width in steps of 5 cm (exact on the
// walkways' width grid), a full green channel marking the vertex as footpath (roadside sidewalks keep
// `sidewalk_color`'s zero), the surface kind (0 asphalt) with its high bit set where no bank lies
// beside the stretch (`RENDER-106`), and the wear, `road_condition` turned round.
pub(super) fn footpath_color(
    edge: Option<&crate::simulation::network::graph::Edge>,
    bank: bool,
) -> Color {
    let channel = |value: f32| value.round().clamp(0.0, 255.0) / 255.0;
    Color::from_rgba(
        // A zero width is the world-space marker for joints and attached ribbons.
        edge.map_or(0.0, |edge| channel(edge.width * 0.5 * 20.0)),
        1.0,
        if bank { 0.0 } else { 128.0 / 255.0 },
        edge.map_or(128.0 / 255.0, |edge| {
            channel(128.0 + 127.0 * (1.0 - road_condition(edge)))
        }),
    )
}

// Junction asphalt: no lanes, so the asphalt shader draws it without road space, in the condition
// of the best kept road that meets there, whose paving runs through; a worse side road ends at a
// paving joint. `O(degree)`.
pub(super) fn road_color(
    graph: &crate::simulation::network::graph::RegionGraph,
    node: u32,
) -> Color {
    let condition = graph
        .node_adjacency(node)
        .iter()
        .filter_map(|&edge| graph.get_edge(edge))
        .filter(|edge| !edge.deleted && edge.fwd_lanes + edge.bkw_lanes > 0)
        .map(road_condition)
        .fold(0.0, f32::max);
    Color::from_rgba(0.0, 0.0, 0.0, (128.0 + 127.0 * condition).round() / 255.0)
}

// A junction where only gravel meets: the gravel flag and, as junction asphalt, no road space.
pub(super) fn gravel_junction_color() -> Color {
    Color::from_rgba(0.0, 0.0, f32::from(GRAVEL_BIT) / 255.0, 0.0)
}

pub(super) fn curb_color() -> Color {
    Color::from_rgba(0.56, 0.55, 0.53, 1.0)
}

// The kerb layer's gravel: alpha 0 tells the shader that the UVs are a shoulder's
// (`ShoulderSlope::gravel_uv`).
pub(super) fn shoulder_color() -> Color {
    Color::from_rgba(0.56, 0.55, 0.53, 0.0)
}

pub(super) fn sidewalk_color() -> Color {
    Color::from_rgba(0.0, 0.0, 0.0, 1.0)
}

// The state of a stretch's surface and paint, 0 worn out to 1 newly surfaced: the only source of
// it, so another rule can replace this body without touching the shaders. Cosmetic today: a field
// that drifts over kilometres, as districts are paved in one contract, so neighbouring stretches
// match. Half of the network lies within 0.34..0.56, middle-aged grey asphalt; one stretch in thirty
// is nearly new and one in twenty worn out. Nothing in the simulation reads it.
fn road_condition(edge: &crate::simulation::network::graph::Edge) -> f32 {
    use crate::simulation::vegetation::value_noise;
    let (Some(first), Some(last)) = (edge.geometry.first(), edge.geometry.last()) else {
        return 0.45;
    };
    let (x, z) = ((first.x + last.x) * 0.5, (first.z + last.z) * 0.5);
    let n = 0.7 * value_noise(x / 1500.0, z / 1500.0, 0x5ead_0001)
        + 0.3 * value_noise(x / 600.0, z / 600.0, 0x5ead_0002);
    let d = 2.0 * n - 1.0;
    (0.45 + 0.45 * d + 0.5 * d * d * d).clamp(0.0, 1.0)
}

// A stable 0..1 random number from where the edge lies, so a road keeps its look across saves,
// splits of other roads and edge-id compaction. It places damage and picks lamp posts; how worn a road is
// comes from `road_condition`. Cosmetic only: nothing in the simulation reads it.
fn cosmetic_road_age(edge: &crate::simulation::network::graph::Edge) -> f32 {
    let (Some(first), Some(last)) = (edge.geometry.first(), edge.geometry.last()) else {
        return 0.5;
    };
    // Direction-independent: the same road drawn either way ages alike.
    let key = |p: &Vector3| ((p.x * 2.0).round() as i64, (p.z * 2.0).round() as i64);
    let (a, b) = (key(first).min(key(last)), key(first).max(key(last)));
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for value in [a.0, a.1, b.0, b.1] {
        hash = (hash ^ value as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    (hash >> 40) as f32 / (1u64 << 24) as f32
}

// `color` of a sidewalk split between walking and cycling (`ROAD-150`): blue is 128 plus the
// cycling half's width in decimetres, which tells road_path.gdshader that the UVs are metres from
// the line between the halves, and red the walking half's width (`walking_m`) in steps of 5 cm,
// zero where no bank lies beside it, from which the shader has the metres in from the outer edge
// (`RENDER-106`).
pub(super) fn split_color(
    color: Color,
    half: crate::simulation::network::graph::CycleHalf,
    walking_m: Option<f32>,
) -> Color {
    Color {
        r: walking_m.map_or(0.0, |m| (m * 20.0).round().min(255.0) / 255.0),
        b: (128.0 + (half.width_m * 10.0).round()) / 255.0,
        ..color
    }
}

pub(super) fn concrete_color() -> Color {
    Color::from_rgba(0.75, 0.75, 0.75, 1.0)
}

// A tunnel lining's concrete (`ROAD-61`): the concrete's colour, with alpha 0 marking the faces
// the concrete shader keeps out of the sun and the sky and lights with the lamp strips.
pub(super) fn lining_color() -> Color {
    Color::from_rgba(0.75, 0.75, 0.75, 0.0)
}

pub(super) fn marking_dash_color() -> Color {
    Color::from_rgba(1.0, 1.0, 1.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::{marking_dash_color, road_space_color};
    use crate::simulation::network::graph::{Edge, RoadMedian, RoadParking, SidewalkSides};
    use crate::simulation::network::types::TransitFlags;
    use godot::prelude::Color;

    #[test]
    fn lane_marking_colors_are_visible() {
        assert!(marking_dash_color().a > 0.0);
    }

    // F5 / D6, measured on real meshes: what `road_space_color` wrote before the repack (red the
    // forward lanes, green the backward), against what it writes now, vertex by vertex. A road
    // with no median and no parking stays bit for bit; a divided road moves green alone, on every
    // carriageway vertex of its spans, by the median's width in half metres, and nothing else in
    // the colour moves. Junction asphalt (no lanes) is left out.
    #[test]
    fn the_repack_moves_only_a_divided_roads_green_channel() {
        use crate::simulation::network::render::road::RoadRenderer;
        use crate::simulation::network::roadbed::RoadbedSystem;
        use crate::simulation::network::roadbed::fixtures::{divided, grass, straight_pair};
        use crate::simulation::terrain::TerrainSystem;
        let channel = |value: f32| value.round().clamp(0.0, 255.0) / 255.0;
        let before = |edge: &Edge| {
            Color::from_rgba(
                channel(f32::from(edge.fwd_lanes)),
                channel(f32::from(edge.bkw_lanes)),
                // The top bit is the gravel flag's.
                channel((edge.speed_limit * 3.6).round().min(127.0)),
                channel(128.0 + 127.0 * super::road_condition(edge)),
            )
        };
        let bits = |color: Color| [color.r, color.g, color.b, color.a].map(f32::to_bits);
        let vertices = |graph: &crate::simulation::network::graph::RegionGraph| {
            let mut roadbed = RoadbedSystem::new(64.0);
            roadbed.compile_dirty(graph);
            let terrain = TerrainSystem::with_chunking(256, 256, 1.0, 8, 0.0);
            let mesh = RoadRenderer.generate_mesh_data_with_surface(graph, &terrain, &roadbed);
            mesh.road_colors
        };
        // Every vertex's colour against the two edges' old colours: (span vertices, moved).
        let compare = |graph: &crate::simulation::network::graph::RegionGraph, median_bits: u8| {
            let old: Vec<_> = (0..2).map(|e| before(graph.edge(e))).collect();
            let (mut spans, mut moved) = (0, 0);
            for color in vertices(graph) {
                if color.r == 0.0 && color.g == 0.0 {
                    continue;
                }
                spans += 1;
                let same = old.iter().any(|&was| bits(was) == bits(color));
                let shifted = old.iter().any(|&was| {
                    let green = channel(f32::from(
                        (was.g * 255.0).round() as u8 | (median_bits << 3),
                    ));
                    bits(was)[0] == bits(color)[0]
                        && green.to_bits() == color.g.to_bits()
                        && bits(was)[2..] == bits(color)[2..]
                });
                assert!(same || shifted, "unexpected colour {color:?}");
                moved += usize::from(!same);
            }
            (spans, moved)
        };
        let plain = straight_pair(|edge| divided(edge, 1, 1, None), |edge| divided(edge, 1, 1, None), false, false);
        let (spans, moved) = compare(&plain, 0);
        assert!(spans > 0);
        assert_eq!(moved, 0, "no median, no parking: bitwise unchanged");
        // 2 + 2 on a 3 m grass median: 6 half metres.
        let median = |edge| divided(edge, 2, 2, grass(3.0));
        let graph = straight_pair(median, median, false, false);
        let (spans, moved) = compare(&graph, 6);
        assert!(spans > 0);
        assert_eq!(moved, spans, "every span vertex of a divided road moves its green");
    }

    // road_asphalt.gdshader widens the carriageway past its lanes by these bits; without them
    // it paints a parking lane or the far side of a median as gravel shoulder.
    #[test]
    fn road_space_color_packs_parking_lanes_and_median_width_beside_the_lane_counts() {
        let byte = |channel: f32| (channel * 255.0).round() as u8;
        let mut edge = Edge {
            fwd_lanes: 2,
            bkw_lanes: 1,
            allowed_types: TransitFlags::CAR,
            ..Default::default()
        };
        let plain = road_space_color(&edge);
        // Without sidewalks both sides are gravel shoulders.
        assert_eq!((byte(plain.r), byte(plain.g)), (2 | 64 | 128, 1));
        edge.set_sidewalks(SidewalkSides::from_bits(1).unwrap());
        let left = byte(road_space_color(&edge).r);
        edge.set_sidewalks(SidewalkSides::from_bits(3).unwrap());
        let both = byte(road_space_color(&edge).r);
        assert_eq!((left, both), (2 | 128, 2));
        edge.parking = RoadParking {
            left: false,
            right: true,
        };
        edge.median = Some(RoadMedian::from_tool(2, 3.0).unwrap().unwrap());
        let color = road_space_color(&edge);
        assert_eq!((byte(color.r), byte(color.g)), (2 | 16, 1 | (6 << 3)));
        assert_eq!((color.b, color.a), (plain.b, plain.a));
    }
}
