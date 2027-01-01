// SPDX-License-Identifier: GPL-3.0-or-later

//! Network-specific rendering logic for Godot interaction.
//!
//! Handles road chunk generation, publication and debug exports.

use crate::nodes::sim::core::SimCore;
use crate::simulation::network::render::NetworkMeshData;
use crate::simulation::network::roadbed::SurfaceChunkKey;
use crate::{debug, debug_log};
use godot::prelude::*;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;

impl SimCore {
    // ── Network Renderer ──

    /// Regenerates only dirty road mesh chunks after a network edit on the sim thread.
    pub(crate) fn precompute_road_mesh_data(&mut self) {
        let road_debug = debug::Channel::Road.enabled();
        let total_start = road_debug.then(Instant::now);
        self.transit_network
            .roadbed
            .compile_dirty(&self.region_graph);
        // This is also a canonical roadbed publisher (terrain syncs and property edits reach it
        // without `publish_network_surface`). Publish the derived query index and terrain journal
        // from the same old/new piece changes before any consumer can observe the new piece map.
        self.publish_roadbed_terrain_changes();
        let roadbed = &self.transit_network.roadbed;
        if !roadbed.is_current() {
            return;
        }
        // A failed node has no piece, so it publishes as a gap; never hold its previous mesh
        // (roads.md open question 11).
        if let Some(&node) = roadbed.failed_nodes().first() {
            debug_log!(
                "road",
                "road_node_failed failed_nodes={} first_node={} error={:?}",
                roadbed.failed_nodes().len(),
                node,
                roadbed.node_error(node)
            );
        }
        self.transit_network
            .sync_new_lane_heights(&self.region_graph);
        // Pieces unchanged since the last publication keep their lanes' heights; a generation
        // ahead of the roadbed's belongs to a replaced roadbed, whose lanes all follow it anew.
        let roadbed_generation = self.transit_network.roadbed.generation();
        let lanes_built_after = self
            .road_mesh_lane_generation
            .filter(|&generation| generation <= roadbed_generation);
        let mut target_chunks = BTreeSet::new();
        if self.road_mesh_full_replace {
            target_chunks.extend(self.transit_network.roadbed.occupied_chunks());
            target_chunks.extend(self.cached_road_mesh_chunks.keys().copied());
        } else {
            target_chunks.extend(self.transit_network.roadbed.changed_chunks());
            // Lights and signs are spaced along whole streets: also the chunks of the streets
            // the rebuilt pieces re-space, wherever they run (`ROAD-59`).
            let streets = self.transit_network.street_furniture_chunks(
                &self.region_graph,
                &target_chunks,
                lanes_built_after,
            );
            target_chunks.extend(streets);
        }
        let mut rebuilt_vertex_count = 0;
        if let Some(generated_chunks) = self.transit_network.try_generate_mesh_chunks(
            &self.region_graph,
            &self.heightmap,
            &self.allocator,
            &target_chunks,
            lanes_built_after,
            &self.cached_road_mesh_chunks,
        ) {
            // Each chunk's certificate scans only its own buffers, so the pool seals them; an
            // empty chunk is unpublished.
            let mut sealed: BTreeMap<_, _> = crate::thread_pools::install(|| {
                generated_chunks
                    .into_par_iter()
                    .map(|(chunk, mesh)| {
                        let vertices = mesh.vertex_count();
                        (chunk, (!mesh.is_empty()).then(|| (vertices, mesh.seal())))
                    })
                    .collect()
            });
            let published_chunks = Arc::make_mut(&mut self.published_road_mesh_chunks);
            if self.road_mesh_full_replace {
                published_chunks.clear();
            }
            for chunk in &target_chunks {
                if let Some((vertices, mesh)) = sealed.remove(chunk).flatten() {
                    rebuilt_vertex_count += vertices;
                    self.cached_road_mesh_chunks
                        .insert(*chunk, Arc::clone(&mesh));
                    published_chunks.insert(*chunk, mesh);
                } else {
                    self.cached_road_mesh_chunks.remove(chunk);
                    published_chunks.remove(chunk);
                }
            }
            Arc::make_mut(&mut self.pending_road_mesh_chunks).extend(target_chunks.iter().copied());
            self.transit_network.roadbed.clear_changed_chunks();
            self.cached_road_mesh_generation = self.road_tool_surface_generation;
            if !target_chunks.is_empty() {
                self.road_mesh_change_generation = self.cached_road_mesh_generation;
            }
            self.road_mesh_lane_generation = Some(self.transit_network.roadbed.generation());
        }
        if road_debug {
            debug_log!(
                "road",
                "road_mesh_precompute dirty_chunks={} cached_chunks={} rebuilt_vertices={} total_ms={:.3}",
                target_chunks.len(),
                self.cached_road_mesh_chunks.len(),
                rebuilt_vertex_count,
                total_start
                    .map(|start| start.elapsed().as_secs_f64() * 1000.0)
                    .unwrap_or(0.0)
            );
        }
    }

    pub(crate) fn road_mesh_chunks_dict(
        chunks: &BTreeMap<SurfaceChunkKey, Arc<NetworkMeshData>>,
        pending_chunks: &BTreeSet<SurfaceChunkKey>,
        full_replace: bool,
        generation: u64,
        chunk_span_m: f32,
        chunk_origin_x_m: f32,
        chunk_origin_z_m: f32,
    ) -> VarDictionary {
        let mut dict = VarDictionary::new();
        dict.set(
            "surface_generation",
            i64::try_from(generation).unwrap_or(i64::MAX),
        );
        dict.set("full_replace", full_replace);
        dict.set("chunk_span_m", chunk_span_m);
        dict.set("chunk_origin_x_m", chunk_origin_x_m);
        dict.set("chunk_origin_z_m", chunk_origin_z_m);

        let mut updates = VarArray::new();
        if full_replace {
            for (&chunk, mesh) in chunks {
                updates.push(&Self::road_mesh_chunk_dict(chunk, mesh).to_variant());
            }
        } else {
            for &chunk in pending_chunks {
                let update = chunks
                    .get(&chunk)
                    .map(|mesh| Self::road_mesh_chunk_dict(chunk, mesh))
                    .unwrap_or_else(|| {
                        let mut removed = VarDictionary::new();
                        removed.set("chunk_x", chunk.0);
                        removed.set("chunk_z", chunk.1);
                        removed.set("removed", true);
                        removed
                    });
                updates.push(&update.to_variant());
            }
        }
        dict.set("chunks", updates);
        dict
    }

    fn road_mesh_chunk_dict(chunk: SurfaceChunkKey, mesh_data: &NetworkMeshData) -> VarDictionary {
        let mut dict = Self::network_mesh_data_dict(mesh_data);
        dict.set("chunk_x", chunk.0);
        dict.set("chunk_z", chunk.1);
        dict.set("removed", false);
        dict
    }

    pub(crate) fn network_mesh_data_dict(mesh_data: &NetworkMeshData) -> VarDictionary {
        let mut dict = VarDictionary::new();
        // Certified off the Godot main thread; Godot still checks Variant types and counts.
        dict.set(
            "road_mesh_payload_validated",
            mesh_data.render_payload_validated(),
        );
        dict.set(
            "skirt_vertices",
            PackedVector3Array::from_iter(mesh_data.skirt_vertices.iter().copied()),
        );
        dict.set(
            "skirt_normals",
            PackedVector3Array::from_iter(mesh_data.skirt_normals.iter().copied()),
        );
        dict.set(
            "skirt_uvs",
            PackedVector2Array::from_iter(mesh_data.skirt_uvs.iter().copied()),
        );
        dict.set(
            "skirt_colors",
            PackedColorArray::from_iter(mesh_data.skirt_colors.iter().copied()),
        );
        dict.set(
            "curb_vertices",
            PackedVector3Array::from_iter(mesh_data.curb_vertices.iter().copied()),
        );
        dict.set(
            "curb_normals",
            PackedVector3Array::from_iter(mesh_data.curb_normals.iter().copied()),
        );
        dict.set(
            "curb_uvs",
            PackedVector2Array::from_iter(mesh_data.curb_uvs.iter().copied()),
        );
        dict.set(
            "curb_colors",
            PackedColorArray::from_iter(mesh_data.curb_colors.iter().copied()),
        );
        dict.set(
            "raised_step_vertices",
            PackedVector3Array::from_iter(mesh_data.raised_step_vertices.iter().copied()),
        );
        dict.set(
            "raised_step_normals",
            PackedVector3Array::from_iter(mesh_data.raised_step_normals.iter().copied()),
        );
        dict.set(
            "raised_step_uvs",
            PackedVector2Array::from_iter(mesh_data.raised_step_uvs.iter().copied()),
        );
        dict.set(
            "raised_step_colors",
            PackedColorArray::from_iter(mesh_data.raised_step_colors.iter().copied()),
        );
        dict.set(
            "sidewalk_vertices",
            PackedVector3Array::from_iter(mesh_data.sidewalk_vertices.iter().copied()),
        );
        dict.set(
            "sidewalk_normals",
            PackedVector3Array::from_iter(mesh_data.sidewalk_normals.iter().copied()),
        );
        dict.set(
            "sidewalk_uvs",
            PackedVector2Array::from_iter(mesh_data.sidewalk_uvs.iter().copied()),
        );
        dict.set(
            "sidewalk_colors",
            PackedColorArray::from_iter(mesh_data.sidewalk_colors.iter().copied()),
        );
        dict.set(
            "road_vertices",
            PackedVector3Array::from_iter(mesh_data.road_vertices.iter().copied()),
        );
        dict.set(
            "road_normals",
            PackedVector3Array::from_iter(mesh_data.road_normals.iter().copied()),
        );
        dict.set(
            "road_uvs",
            PackedVector2Array::from_iter(mesh_data.road_uvs.iter().copied()),
        );
        dict.set(
            "road_crossings",
            PackedFloat32Array::from_iter(
                mesh_data
                    .road_crossings
                    .iter()
                    .flat_map(|v| [v.x, v.y, v.z, v.w]),
            ),
        );
        dict.set(
            "road_colors",
            PackedColorArray::from_iter(mesh_data.road_colors.iter().copied()),
        );

        dict.set(
            "marking_vertices",
            PackedVector3Array::from_iter(mesh_data.marking_vertices.iter().copied()),
        );
        dict.set(
            "marking_normals",
            PackedVector3Array::from_iter(mesh_data.marking_normals.iter().copied()),
        );
        dict.set(
            "marking_uvs",
            PackedVector2Array::from_iter(mesh_data.marking_uvs.iter().copied()),
        );
        dict.set(
            "marking_colors",
            PackedColorArray::from_iter(mesh_data.marking_colors.iter().copied()),
        );

        dict.set(
            "concrete_vertices",
            PackedVector3Array::from_iter(mesh_data.concrete_vertices.iter().copied()),
        );
        dict.set(
            "concrete_normals",
            PackedVector3Array::from_iter(mesh_data.concrete_normals.iter().copied()),
        );
        dict.set(
            "concrete_uvs",
            PackedVector2Array::from_iter(mesh_data.concrete_uvs.iter().copied()),
        );
        dict.set(
            "concrete_colors",
            PackedColorArray::from_iter(mesh_data.concrete_colors.iter().copied()),
        );
        // A tunnel's lining (`ROAD-61`), its own layer: empty arrays in a chunk without one.
        dict.set(
            "lining_vertices",
            PackedVector3Array::from_iter(mesh_data.lining_vertices.iter().copied()),
        );
        dict.set(
            "lining_normals",
            PackedVector3Array::from_iter(mesh_data.lining_normals.iter().copied()),
        );
        dict.set(
            "lining_uvs",
            PackedVector2Array::from_iter(mesh_data.lining_uvs.iter().copied()),
        );
        dict.set(
            "lining_colors",
            PackedColorArray::from_iter(mesh_data.lining_colors.iter().copied()),
        );
        // A kerbed grass median's top (`ROAD-80`), its own layer, sent only by a chunk that has
        // one: every other chunk's payload is unchanged, and Godot reads a missing layer as empty.
        if !mesh_data.median_grass_vertices.is_empty() {
            dict.set(
                "median_grass_vertices",
                PackedVector3Array::from_iter(mesh_data.median_grass_vertices.iter().copied()),
            );
            dict.set(
                "median_grass_normals",
                PackedVector3Array::from_iter(mesh_data.median_grass_normals.iter().copied()),
            );
            dict.set(
                "median_grass_uvs",
                PackedVector2Array::from_iter(mesh_data.median_grass_uvs.iter().copied()),
            );
            dict.set(
                "median_grass_colors",
                PackedColorArray::from_iter(mesh_data.median_grass_colors.iter().copied()),
            );
        }
        dict.set("street_lights", Self::road_mesh_lights(mesh_data));
        dict.set("road_signs", Self::road_mesh_signs(mesh_data));
        dict
    }

    /// A chunk's street lights in its payload's `street_lights` form: five floats per light,
    /// chunk-local pole base x, y, z, yaw and model kind.
    pub(crate) fn road_mesh_lights(mesh_data: &NetworkMeshData) -> PackedFloat32Array {
        PackedFloat32Array::from_iter(mesh_data.street_lights.iter().flat_map(|light| {
            [
                light.position.x,
                light.position.y,
                light.position.z,
                light.yaw,
                f32::from(light.kind as u8),
            ]
        }))
    }

    /// A chunk's road signs in its payload's `road_signs` form: the street lights' five-float
    /// pose contract, with `RoadSignKind` indices.
    pub(crate) fn road_mesh_signs(mesh_data: &NetworkMeshData) -> PackedFloat32Array {
        PackedFloat32Array::from_iter(mesh_data.road_signs.iter().flat_map(|sign| {
            [
                sign.position.x,
                sign.position.y,
                sign.position.z,
                sign.yaw,
                f32::from(sign.kind as u8),
            ]
        }))
    }

    /// Returns road-surface debug line data for editor visualization. `ROAD-68-A` has no pieces,
    /// so every line list is empty.
    pub fn get_road_surface_debug_data_internal(&mut self) -> VarDictionary {
        let mut dict = VarDictionary::new();
        for key in [
            "section_lines",
            "band_lines",
            "piece_boundary_lines",
            "earthwork_chunk_lines",
        ] {
            dict.set(key, PackedVector3Array::new());
        }
        dict
    }

    /// Returns a JSON debug dump of final road-surface triangles at one world-space probe point.
    /// `ROAD-68-A` has no pieces, so the dump lists none.
    pub fn get_road_surface_probe_debug_internal(&mut self, world_pos: Vector3) -> GString {
        GString::from(
            format!(
                "{{\"probe\":[{},{},{}],\"triangles\":[]}}",
                world_pos.x, world_pos.y, world_pos.z
            )
            .as_str(),
        )
    }
}
