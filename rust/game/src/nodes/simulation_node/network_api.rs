// SPDX-License-Identifier: GPL-3.0-or-later

//! Network, road-tool, and traffic-editing Godot API methods.

use super::*;
use crate::nodes::sim::core::RoadRejection;
use crate::nodes::sim::road_tool::batch::draft_requests;
use crate::nodes::sim::road_tool::height::{DraftSection, draft_batch, segment_draft};
use crate::nodes::sim::zebra::ZebraPreview;
use crate::simulation::network::graph::{Edge, RoadMedian, RoadParking, SidewalkSides, SidewalkWidths};
use crate::simulation::network::road_edit::RoadProfile;
use crate::simulation::network::road_types::{
    RoadAttributes, RoadCrossSection, validate_footpath_width,
};
use crate::simulation::network::types::{EdgeClass, TransitType};

mod road_holds;
pub(super) mod road_tool;
mod road_types;
mod roundabouts;
pub(super) use roundabouts::NodeMarkers;

#[godot_api(secondary)]
impl SimulationNode {
    /// Returns the ID of the edge hovered by the mouse.
    #[func]
    pub fn get_hovered_edge(&self, world_x: f32, world_z: f32) -> i32 {
        self.lock_core().get_hovered_edge_internal(world_x, world_z)
    }

    /// What the select tool's ray points at: `Vector2i(edge, junction)`, the road whose surface it
    /// hits or the junction (three or more roads) whose junction piece it hits, the other -1, both
    /// -1 for neither. Exact: only a road or junction the ray meets on the visible surface, never
    /// the nearest one. A hover (`wait` false) answers `false` while the simulation thread holds
    /// the core, so it keeps its last answer (`CODE-25`); a click waits (`CODE-20`).
    #[func]
    pub fn pick_road_piece(
        &self,
        ray_origin: Vector3,
        ray_dir: Vector3,
        #[opt(default = false)] wait: bool,
    ) -> Variant {
        let Some(mut core) = self.lock_core_if(wait) else {
            return false.to_variant();
        };
        let pick = core.pick_road_piece_internal(ray_origin, ray_dir);
        Vector2i::new(
            pick.edge.map_or(-1, |edge| edge as i32),
            pick.junction.map_or(-1, |node| node as i32),
        )
        .to_variant()
    }

    /// The outline of junction `node_id`'s paved piece (its kerbs, closed across the road mouths),
    /// the area where a select-tool click opens it; empty while the simulation core is busy or
    /// when the node has no piece.
    #[func]
    pub fn get_junction_outline(&self, node_id: i32) -> PackedVector3Array {
        let Some(core) = self.try_lock_core() else {
            return PackedVector3Array::new();
        };
        if node_id < 0 {
            return PackedVector3Array::new();
        }
        PackedVector3Array::from_iter(core.junction_outline_internal(node_id as u32))
    }

    /// Returns the 3D geometry for a road edge.
    #[func]
    pub fn get_edge_geometry_3d(&self, edge_idx: i32) -> PackedVector3Array {
        let core = self.lock_core();
        if edge_idx < 0 || edge_idx as usize >= core.region_graph.edge_count() {
            return PackedVector3Array::new();
        }
        let edge = core.region_graph.edge(edge_idx as usize);
        PackedVector3Array::from_iter(edge.physical_geometry.iter().cloned())
    }

    /// The roads within `radius_m` of `at` that carry vehicles in the open, by edge id: `ids`,
    /// `counts` (each one's points), `points` (their lines, one after the other) and `widths` (each
    /// one's width between the kerbs, then its left and its right sidewalk's). `false` while the
    /// simulation thread holds the core. `O(log roads + the near ones' points)`.
    #[func]
    pub fn get_streets_near(&self, at: Vector3, radius_m: f32) -> Variant {
        let Some(core) = self.try_lock_core() else {
            return false.to_variant();
        };
        let graph = &core.region_graph;
        let mut near = graph.get_edges_near_point(at, radius_m);
        near.sort_unstable();
        let mut ids = PackedInt32Array::new();
        let mut counts = PackedInt32Array::new();
        let mut points = PackedVector3Array::new();
        let mut widths = PackedVector3Array::new();
        for id in near {
            let edge = graph.edge(id);
            if edge.deleted
                || edge.primary_type != TransitType::Road
                || edge.class == EdgeClass::Tunnel
            {
                continue;
            }
            let walks = RoadCrossSection::of_edge(edge).sidewalk_widths;
            ids.push(id as i32);
            counts.push(edge.physical_geometry.len() as i32);
            points.extend_array(&PackedVector3Array::from_iter(edge.physical_geometry.iter().copied()));
            widths.push(Vector3::new(edge.width, walks.on_lateral(false), walks.on_lateral(true)));
        }
        vdict! { "ids": ids, "counts": counts, "points": points, "widths": widths }.to_variant()
    }

    /// What the select tool draws a road's highlight ribbon from, in one core lock: `points` (the
    /// edge's physical polyline), `width` (metres) and `lanes` (as
    /// [`Self::get_edge_cross_section`]'s). Empty for an id that is not a live edge. A hover
    /// (`wait` false) answers `false` while the simulation thread holds the core, so it keeps
    /// its last ribbon and asks again (`CODE-25`); a selection waits (`CODE-20`).
    /// `O(the edge's points + lanes)`.
    #[func]
    pub fn get_edge_ribbon(
        &self,
        edge_id: i32,
        #[opt(default = false)] wait: bool,
    ) -> Variant {
        let Some(core) = self.lock_core_if(wait) else {
            return false.to_variant();
        };
        let graph = &core.region_graph;
        let Some(edge) = usize::try_from(edge_id)
            .ok()
            .and_then(|edge| graph.get_edge(edge))
            .filter(|edge| !edge.deleted)
        else {
            return VarDictionary::new().to_variant();
        };
        vdict! {
            "points": PackedVector3Array::from(edge.physical_geometry.as_slice()),
            "width": edge.width,
            "lanes": lane_rows(edge),
        }
        .to_variant()
    }

    /// Returns the width of a specific road edge.
    #[func]
    pub fn get_edge_width(&self, edge_idx: i32) -> f32 {
        let core = self.lock_core();
        if edge_idx < 0 || edge_idx as usize >= core.region_graph.edge_count() {
            return 6.0;
        }
        core.region_graph.edge(edge_idx as usize).width
    }

    /// Adds a new road segment to the network.
    #[func]
    pub fn add_road(&mut self, points: PackedVector3Array, fwd_lanes: i32, bkw_lanes: i32) {
        self.add_road_with_snap(points, fwd_lanes, bkw_lanes, true);
    }

    /// Queues a road and returns its completion identity; this does not report acceptance.
    /// Only the latest request retains feedback, polled once with `get_road_commit_result`.
    #[func]
    pub fn add_road_with_snap(
        &mut self,
        points: PackedVector3Array,
        fwd_lanes: i32,
        bkw_lanes: i32,
        snap_to_existing_roads: bool,
    ) -> i64 {
        let spec = self.road_tool_spec();
        self.add_road_with_section(
            points,
            (fwd_lanes, bkw_lanes),
            snap_to_existing_roads,
            spec.stroke(),
            spec.pockets,
        )
    }

    // Queues one follow-ground stroke with `stroke`'s median, parking and attributes and the
    // road type's `pockets` (the road tool's, or a replayed record's) and returns its completion identity. Sent to the
    // background thread so the Godot main thread is never blocked by lane rebuilding and zoning
    // work: the command wakes the existing simulation thread without waiting for, or advancing,
    // its next movement tick.
    fn add_road_with_section(
        &mut self,
        points: PackedVector3Array,
        lanes: (i32, i32),
        snap_to_existing_roads: bool,
        stroke: (Option<RoadMedian>, RoadParking, RoadAttributes),
        pockets: crate::simulation::network::road_types::RoadTypePockets,
    ) -> i64 {
        let ((fwd_lanes, bkw_lanes), (median, parking, attributes)) = (lanes, stroke);
        let road_debug = crate::debug::Channel::Road.enabled();
        let total_start = road_debug.then(Instant::now);
        let point_count = points.len();
        let clone_start = road_debug.then(Instant::now);
        let points = points.to_vec();
        let clone_ms = clone_start
            .map(|start| start.elapsed().as_secs_f64() * 1000.0)
            .unwrap_or(0.0);
        let preview = self.road_tool.preview_for(
            &points,
            fwd_lanes,
            bkw_lanes,
            snap_to_existing_roads,
            RoadProfile::FollowGround,
            (median, parking, attributes),
        );
        let send_start = road_debug.then(Instant::now);
        let (completion, result) = std::sync::mpsc::sync_channel(1);
        self.road_commit_request_id = self.road_commit_request_id.wrapping_add(1).max(1);
        self.road_commit_result = Some(result);
        let send_ok = self
            .cmd_tx
            .send(crate::nodes::sim::core::SimCommand::AddRoad {
                points,
                fwd_lanes,
                bkw_lanes,
                snap_to_existing_roads,
                profile: RoadProfile::FollowGround,
                median,
                parking,
                attributes,
                pockets,
                enqueued_at: Instant::now(),
                completion,
                preview,
            })
            .is_ok();
        let send_ms = send_start
            .map(|start| start.elapsed().as_secs_f64() * 1000.0)
            .unwrap_or(0.0);
        if road_debug {
            debug_log!(
                "road",
                "add_road_bridge points={} fwd_lanes={} bkw_lanes={} clone_ms={:.3} send_ms={:.3} send_ok={} total_ms={:.3}",
                point_count,
                fwd_lanes,
                bkw_lanes,
                clone_ms,
                send_ms,
                send_ok,
                total_start
                    .map(|start| start.elapsed().as_secs_f64() * 1000.0)
                    .unwrap_or(0.0)
            );
        }
        self.road_commit_request_id
    }

    /// Queues `strokes` (each a `PackedVector3Array` polyline, in commit order) as one road
    /// transaction with the road tool's current lanes and options (`ROAD-112` round F): all
    /// strokes commit or none does, no land is taken before every stroke's verdict, and one undo
    /// takes back the whole batch. Returns the completion identity, polled with
    /// `get_road_commit_result` like a single stroke's, whose `stroke` names the refusing
    /// stroke's index (-1 when none). An element that is not a polyline is an empty stroke,
    /// which refuses the batch.
    #[func]
    pub fn add_road_batch(
        &mut self,
        strokes: VarArray,
        fwd_lanes: i32,
        bkw_lanes: i32,
        snap_to_existing_roads: bool,
    ) -> i64 {
        let spec = self.road_tool_spec();
        let strokes = strokes
            .iter_shared()
            .map(|stroke| crate::nodes::sim::core::RoadCommitRequest {
                points: stroke
                    .try_to::<PackedVector3Array>()
                    .map(|points| points.to_vec())
                    .unwrap_or_default(),
                fwd_lanes,
                bkw_lanes,
                snap_to_existing_roads,
                profile: RoadProfile::FollowGround,
                median: spec.median,
                parking: spec.parking,
                attributes: spec.attributes,
                preview: None,
            })
            .collect();
        self.send_road_batch(crate::nodes::sim::core::RoadBatchRequest {
            strokes,
            preview: None,
        })
    }

    /// Queues one stroke with the stroke profile `profile` (`ROAD-112` round H,
    /// `RoadProfile::code`: 0 follow ground, 1 held ground, 2 bridge, 3 tunnel) and the road
    /// tool's other options, as a batch of one (which commits exactly as a single stroke). The
    /// replay of a refused stroke's record uses it for every profile but the tool's own. Returns
    /// the completion identity for `get_road_commit_result`; 0 for a profile out of range.
    #[func]
    pub fn add_road_with_profile(
        &mut self,
        points: PackedVector3Array,
        fwd_lanes: i32,
        bkw_lanes: i32,
        snap_to_existing_roads: bool,
        profile: i32,
    ) -> i64 {
        let Some(profile) = RoadProfile::from_code(profile) else {
            return 0;
        };
        let stroke = crate::nodes::sim::road_tool::height::DraftStroke {
            points: points.to_vec(),
            profile,
        };
        let section = self.road_draft_section(fwd_lanes, bkw_lanes, snap_to_existing_roads);
        self.send_road_batch(draft_batch(vec![stroke], section))
    }

    /// Segments a draft along `path` whose grade line runs from `start_m` to `end_m` (world
    /// heights at its first and last point) into ground, bridge and tunnel strokes on the road
    /// tool's published view (`ROAD-112` round H, `docs/roads.md` "Heights and automatic bridges
    /// and tunnels") and queues them as one batch: one undo step. Returns `request_id` (0 when
    /// refused before sending), `reason` (empty, or the segmentation's refusal such as
    /// `cut_too_deep`), `strokes` (one dictionary per stroke: `points`, `profile` as
    /// `RoadProfile::code`) and `previewed` (whether a finished batch preview of exactly these
    /// strokes, `preview_road_draft`, planned them for the commit). Round I's height handles
    /// call the same segmentation per pose.
    #[func]
    pub fn add_road_draft(
        &mut self,
        path: PackedVector3Array,
        start_m: f32,
        end_m: f32,
        fwd_lanes: i32,
        bkw_lanes: i32,
        snap_to_existing_roads: bool,
    ) -> VarDictionary {
        let section = self.road_draft_section(fwd_lanes, bkw_lanes, snap_to_existing_roads);
        let (segmented, surface_generation) = {
            let view = self.road_tool.view.read().unwrap();
            let segmented = segment_draft(
                &path.to_vec(),
                [start_m, end_m],
                section,
                &view.terrain,
                &view.region_graph,
                &view.roadbed,
                &view.water,
            );
            (segmented, view.surface_generation)
        };
        let mut result = VarDictionary::new();
        match segmented {
            Ok(strokes) => {
                let mut listed = VarArray::new();
                for stroke in &strokes {
                    listed.push(&vdict! {
                        "points": PackedVector3Array::from(stroke.points.as_slice()),
                        "profile": stroke.profile.code(),
                    }.to_variant());
                }
                result.set("strokes", listed);
                result.set("reason", "");
                // A finished tier 2 of exactly these strokes hands its plans and pieces to the
                // commit (`ROAD-112` round G1); otherwise the commit's dry run plans them.
                let requests = draft_requests(&strokes, section, surface_generation);
                let preview = self
                    .road_tool
                    .context
                    .lock()
                    .expect("road tool context lock poisoned")
                    .take_batch_products(&requests);
                result.set("previewed", preview.is_some());
                let mut batch = draft_batch(strokes, section);
                batch.preview = preview;
                result.set("request_id", self.send_road_batch(batch));
            }
            Err(reason) => {
                result.set("strokes", VarArray::new());
                result.set("reason", reason);
                result.set("request_id", 0_i64);
            }
        }
        result
    }

    /// Consumes the latest placement's acceptance or rejection without locking the simulation:
    /// `committed`, `reason` (the stable key the `events` report uses) and `detail`. Nil means
    /// pending/already consumed; a superseded id or disconnected worker is rejected.
    #[func]
    pub fn get_road_commit_result(&mut self, request_id: i64) -> Variant {
        match self.take_road_commit_answer(request_id) {
            None => Variant::nil(),
            Some(Ok(ack)) => {
                let pocket_refusals = pocket_refusals_array(&ack);
                vdict! {
                    "committed": ack.committed,
                    "reason": ack.reason,
                    "detail": ack.detail,
                    "generation": i64::try_from(ack.generation).unwrap_or(i64::MAX),
                    "stroke": ack.refused_stroke.map_or(-1, |stroke| stroke as i64),
                    "pocket_refusals": pocket_refusals,
                }
                .to_variant()
            }
            Some(Err(reason)) => vdict! {
                "committed": false,
                "reason": reason,
                "detail": reason,
            }
            .to_variant(),
        }
    }

    // The answer to commit `request_id`, consumed: `None` while it is pending or once taken,
    // `Err` with the refusal key when a later request superseded it or the worker is gone
    // (`get_road_commit_result`'s rules; the road tool's commit sequence reads it typed).
    fn take_road_commit_answer(
        &mut self,
        request_id: i64,
    ) -> Option<Result<crate::nodes::sim::core::RoadCommitAck, &'static str>> {
        if request_id != self.road_commit_request_id {
            return Some(Err("road_request_replaced"));
        }
        let answer = match self.road_commit_result.as_ref()?.try_recv() {
            Ok(ack) => Ok(ack),
            Err(std::sync::mpsc::TryRecvError::Empty) => return None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("road_command_unavailable"),
        };
        self.road_commit_result = None;
        Some(answer)
    }

    /// Returns the node ID of the nearest graph node near the border, or -1.
    #[func]
    pub fn check_border_candidate(&self, pos: Vector3) -> i64 {
        // Almost every road endpoint is far from the world edge. Reject those against the
        // immutable render snapshot so an in-progress surface compile cannot stall the main
        // thread merely to repeat this bounds check under the authoritative core lock.
        let terrain_world_size = self.snapshot.read().unwrap().terrain_world_size;
        let snapshot_has_extents = terrain_world_size.x > 0.0 && terrain_world_size.y > 0.0;
        if snapshot_has_extents
            && !Self::road_tool_is_near_border(
                pos,
                terrain_world_size.x * 0.5,
                terrain_world_size.y * 0.5,
                config::BORDER_DETECTION_THRESHOLD,
            )
        {
            debug_log!(
                "economy",
                "border candidate rejected at pos=({:.1}, {:.1}, {:.1}) because it is not near the map boundary",
                pos.x,
                pos.y,
                pos.z
            );
            return -1;
        }
        self.lock_core().check_border_candidate_internal(pos)
    }

    /// Marks the node at `node_id` as an external border connection. A dead end's lengthened
    /// road publishes at once with a new render generation (`ROAD-121`).
    #[func]
    pub fn set_border_connection(&mut self, node_id: i32) {
        self.publish_road_edit(|core| {
            core.set_border_connection_internal(node_id);
            true
        });
    }

    /// Returns the world-space positions of all active border nodes as a flat float array.
    #[func]
    pub fn get_border_nodes(&self) -> PackedFloat32Array {
        self.lock_core().get_border_nodes_internal()
    }

    /// Returns the classification of an edge as an integer (0=Standard, 1=Bridge, 2=Tunnel).
    /// Returns 0 if the edge index is invalid.
    #[func]
    pub fn get_edge_class(&self, edge_idx: i32) -> u8 {
        let core = self.lock_core();
        if edge_idx < 0 || edge_idx as usize >= core.region_graph.edge_count() {
            return 0;
        }
        match core.region_graph.edge(edge_idx as usize).class {
            crate::simulation::network::types::EdgeClass::Bridge => 1,
            crate::simulation::network::types::EdgeClass::Tunnel => 2,
            _ => 0,
        }
    }

    /// Sets the classification of an edge (0 Standard, 1 Bridge, 2 Tunnel), with an undo record,
    /// and returns whether it was applied: a refused change changes nothing. The road's rebuilt
    /// pieces publish at once with a new render generation, as a crossing toggle's do
    /// (`ROAD-121`).
    #[func]
    pub fn set_edge_class(&mut self, edge_idx: i32, class_int: u8) -> bool {
        self.publish_road_edit(|core| core.set_edge_class_internal(edge_idx, class_int))
    }

    /// Sets or clears the no-building-spawn flag on an edge. When true the building
    /// allocator skips this edge. Player-toggleable; also auto-set for speed ≥ 80 km/h.
    #[func]
    pub fn set_no_building_spawn(&mut self, edge_idx: i32, enabled: bool) {
        self.lock_core()
            .set_no_building_spawn_internal(edge_idx, enabled);
    }

    /// Sets the vehicle frontage-access policy on an edge.
    ///
    /// `0 = SameSideOnly`, `1 = BothSides`. Invalid values are ignored.
    #[func]
    pub fn set_vehicle_frontage_access(&mut self, edge_idx: i32, access_int: u8) {
        self.lock_core()
            .set_vehicle_frontage_access_internal(edge_idx, access_int);
    }

    /// Returns true if the given edge has the no-building-spawn flag set.
    #[func]
    pub fn get_no_building_spawn(&self, edge_idx: i32) -> bool {
        let core = self.lock_core();
        if edge_idx < 0 || edge_idx as usize >= core.region_graph.edge_count() {
            return false;
        }
        core.region_graph.edge(edge_idx as usize).no_building_spawn
    }

    /// Returns the vehicle frontage-access policy on an edge.
    ///
    /// Returns `1` (`BothSides`) if the edge index is invalid.
    #[func]
    pub fn get_vehicle_frontage_access(&self, edge_idx: i32) -> u8 {
        let core = self.lock_core();
        if edge_idx < 0 || edge_idx as usize >= core.region_graph.edge_count() {
            return 1;
        }
        match core
            .region_graph
            .edge(edge_idx as usize)
            .vehicle_frontage_access
        {
            crate::simulation::network::types::VehicleFrontageAccess::SameSideOnly => 0,
            crate::simulation::network::types::VehicleFrontageAccess::BothSides => 1,
        }
    }

    /// Returns the start and end node indices of an edge as `Vector2i(start, end)`.
    /// Returns `(-1, -1)` if the edge index is invalid.
    #[func]
    pub fn get_edge_nodes(&self, edge_idx: i32) -> Vector2i {
        let core = self.lock_core();
        if edge_idx < 0 || edge_idx as usize >= core.region_graph.edge_count() {
            return Vector2i::new(-1, -1);
        }
        let e = core.region_graph.edge(edge_idx as usize);
        Vector2i::new(e.start_node as i32, e.end_node as i32)
    }

    /// Returns no-build road line segments without waiting when the simulation is busy.
    #[func]
    pub fn try_get_no_building_spawn_lines(&self) -> VarDictionary {
        let mut dict = VarDictionary::new();
        dict.set("busy", true);
        let Some(core) = self.try_lock_core() else {
            return dict;
        };
        let mut lines = PackedVector3Array::new();
        for edge in core.region_graph.edges() {
            if edge.deleted || !edge.no_building_spawn {
                continue;
            }
            for segment in edge.physical_geometry.windows(2) {
                lines.push(segment[0]);
                lines.push(segment[1]);
            }
        }
        dict.set("busy", false);
        dict.set("line_vertices", lines);
        dict
    }

    /// Returns a generation-stamped road-mesh batch for the Godot chunk renderer.
    ///
    /// A full snapshot contains every occupied chunk and costs `O(total chunks + total vertices)`.
    /// An incremental response contains only accumulated upserts and removal tombstones since the
    /// last exact-generation acknowledgement. Each response also identifies whether it replaces
    /// all resident chunks and supplies the world-space chunk span and origin used by its local
    /// vertices.
    #[func]
    pub fn get_road_mesh_data(&self, full_snapshot: bool) -> VarDictionary {
        if full_snapshot {
            // A renderer rebuild is rare and necessarily uploads the whole network. Share the
            // persistent chunk map under the sim lock, then pack Godot arrays after releasing it.
            let (chunks, generation, chunk_span_m, chunk_origin_x_m, chunk_origin_z_m) = {
                let core = self.lock_core();
                let (chunk_origin_x_m, chunk_origin_z_m) =
                    core.transit_network.roadbed.chunk_origin_m();
                (
                    core.cached_road_mesh_chunks.clone(),
                    core.cached_road_mesh_generation,
                    core.transit_network.roadbed.chunk_span_m(),
                    chunk_origin_x_m,
                    chunk_origin_z_m,
                )
            };
            return SimCore::road_mesh_chunks_dict(
                &chunks.into_iter().collect(),
                &BTreeSet::new(),
                true,
                generation,
                chunk_span_m,
                chunk_origin_x_m,
                chunk_origin_z_m,
            );
        }
        let (
            chunks,
            pending_chunks,
            full_replace,
            generation,
            chunk_span_m,
            chunk_origin_x_m,
            chunk_origin_z_m,
        ) = {
            let snapshot = self.snapshot.read().unwrap();
            (
                Arc::clone(&snapshot.road_mesh_chunks),
                Arc::clone(&snapshot.pending_road_mesh_chunks),
                snapshot.road_mesh_full_replace,
                snapshot.network_generation,
                snapshot.road_mesh_chunk_span_m,
                snapshot.road_mesh_chunk_origin_x_m,
                snapshot.road_mesh_chunk_origin_z_m,
            )
        };
        SimCore::road_mesh_chunks_dict(
            &chunks,
            &pending_chunks,
            full_replace,
            generation,
            chunk_span_m,
            chunk_origin_x_m,
            chunk_origin_z_m,
        )
    }

    /// Returns the ID of the closest network node.
    #[func]
    pub fn get_closest_node(&self, world_pos: Vector3, max_dist: f32) -> i32 {
        self.lock_core()
            .get_closest_node_internal(world_pos, max_dist)
    }

    /// The junctions (three or more roads) in the XZ square of half size `half_extent_m` around
    /// `center`, for the select tool's markers: `ids` (PackedInt32Array) and `positions`, in
    /// ascending id order. Empty while the simulation core is busy, so the caller keeps its last
    /// markers.
    #[func]
    pub fn get_junction_markers(&self, center: Vector3, half_extent_m: f32) -> VarDictionary {
        let half = Vector3::new(half_extent_m, 0.0, half_extent_m);
        let Some(core) = self.try_lock_core() else {
            return VarDictionary::new();
        };
        let markers = core.junction_markers_internal(center - half, center + half);
        drop(core);
        let ids: PackedInt32Array = markers.iter().map(|&(id, _)| id as i32).collect();
        let positions: PackedVector3Array = markers.iter().map(|&(_, pos)| pos).collect();
        vdict! { "ids": ids, "positions": positions }
    }

    /// Returns the number of road connections for a node.
    #[func]
    pub fn get_node_connection_count(&self, node_id: i32) -> i32 {
        self.lock_core().get_node_connection_count_internal(node_id)
    }

    /// Returns the positions of every live canonical node, in node id order. For benchmark
    /// setup only (`road_preview_replay.gd` finds its populated site): it waits for the core
    /// and is `O(nodes)`, so no tool calls it (`ROAD-112` R2-8).
    #[func]
    pub fn get_network_nodes(&self) -> PackedVector3Array {
        self.lock_core().get_network_nodes_internal()
    }

    /// Configures a lane connection rule at a junction, with an undo record. Its node's repainted
    /// arms (turn arrows, solid approach zones) publish at once with a new render generation, as
    /// a crossing toggle's do (`ROAD-120`).
    #[func]
    pub fn set_lane_connection(
        &mut self,
        node_id: u32,
        from_edge: i32,
        from_lane: i32,
        to_edge: i32,
        to_lane: i32,
    ) {
        self.publish_road_edit(|core| {
            core.set_lane_connection_internal(node_id, from_edge, from_lane, to_edge, to_lane);
            true
        });
    }

    /// Clears all lane rules at a junction node, with an undo record; its arms' paint publishes
    /// at once, as [`Self::set_lane_connection`]'s does.
    #[func]
    pub fn clear_lane_connections(&mut self, node_id: u32) {
        self.publish_road_edit(|core| {
            core.clear_lane_connections_internal(node_id);
            true
        });
    }

    /// Turns the crossing of road arm `edge_id` at `node_id` on or off (`ROAD-74`), with an undo
    /// record; off removes its zebra, strip, crossing lanes and signs. Returns whether it was
    /// applied: a refused toggle (see [`Self::preview_crosswalk`]) changes nothing.
    #[func]
    pub fn set_crosswalk_override(&mut self, node_id: u32, edge_id: i32, enabled: bool) -> bool {
        // The toggle's pieces publish now, as a removal's do on the simulation thread, so the
        // renderer's next poll sees the new generation with its chunks (`ROAD-74`).
        self.publish_road_edit(|core| {
            core.set_crosswalk_override_internal(node_id, edge_id, enabled)
        })
    }

    /// The commit's verdict on turning arm `edge_id`'s crossing at `node_id` on or off, without
    /// applying it: `is_valid`, and when refused `invalid_reason` (stable key) and `detail`.
    /// The same check as [`Self::set_crosswalk_override`], so the preview is the commit.
    #[func]
    pub fn preview_crosswalk(&mut self, node_id: u32, edge_id: i32, enabled: bool) -> VarDictionary {
        match self
            .lock_core()
            .preview_crosswalk_override_internal(node_id, edge_id, enabled)
        {
            None => vdict! { "is_valid": true },
            Some(rejection) => vdict! {
                "is_valid": false,
                "invalid_reason": rejection.reason,
                "detail": rejection.detail,
            },
        }
    }

    /// Finds and validates a Zebra click on the published road view without waiting for the core.
    #[func]
    pub fn preview_zebra(&self, point: Vector3) -> VarDictionary {
        let land = self.road_tool.land();
        let mut context = self
            .road_tool
            .context
            .lock()
            .expect("road tool context lock poisoned");
        context.land = land;
        let ZebraPreview {
            pose,
            removing,
            rejection,
        } = context.road_edit_site().preview_zebra(point);
        let mut output = zebra_verdict(rejection);
        output.set("removing", removing);
        if let Some((kerbs, slope)) = pose {
            output.set("kerbs", PackedVector3Array::from_iter(kerbs));
            output.set("slope", slope);
        }
        output
    }

    /// Revalidates and applies one Zebra click, returning a player-facing verdict.
    #[func]
    pub fn edit_zebra(&mut self, point: Vector3) -> VarDictionary {
        let mut rejection = None;
        self.publish_road_edit(|core| match core.edit_zebra(point) {
            Ok(()) => true,
            Err(error) => {
                debug_log!(
                    "road",
                    "zebra_edit_rejected point={point:?} reason={} detail={}",
                    error.reason,
                    error.detail
                );
                rejection = Some(error);
                false
            }
        });
        zebra_verdict(rejection)
    }

    /// Road `edge_id`'s cross-section for the Road Properties window (`ROAD-80`): `fwd_lanes`,
    /// `bkw_lanes`, `width` (carriageway metres), `class`, `median_style`, `median_width`,
    /// `parking` (`PARK-05`: bit 0 left kerb, bit 1 right),
    /// `editable` (a live road with vehicle lanes, which [`Self::set_edge_cross_section`] can
    /// change), `sidewalks` (`ROAD-107`: the sides with one in the road's forward direction, 0
    /// none, 1 left, 2 right, 3 both; 0 for a walkway),
    /// `sidewalk_left_m` and `sidewalk_right_m` (widths including the kerb),
    /// `footpath_width_m` on a walkway,
    /// `speed_kmh` (the speed limit in whole km/h), `zoning` (lots and buildings along it) and
    /// `street_lights`, `gravel` (`ROAD-148`), and `road_type` (the id of the first usable road
    /// type, built-ins first,
    /// whose layout builds exactly this cross-section, sidewalks included, at this speed with
    /// these street lights and this surface, else empty; zoning is not matched), and `lanes` (a
    /// `PackedVector2Array`, one entry per vehicle lane: its centre's lateral offset in metres,
    /// positive to the right looking along the road's drawn direction, and its travel direction,
    /// 1 forward or -1 backward). Empty for an id that is not a live edge.
    #[func]
    pub fn get_edge_cross_section(&self, edge_id: i32) -> VarDictionary {
        let (mut result, section) = {
            let core = self.lock_core();
            let graph = &core.region_graph;
            let Some(edge) = usize::try_from(edge_id)
                .ok()
                .and_then(|edge| graph.get_edge(edge))
                .filter(|edge| !edge.deleted)
            else {
                return VarDictionary::new();
            };
            let mut result = vdict! {
                "fwd_lanes": i64::from(edge.fwd_lanes),
                "bkw_lanes": i64::from(edge.bkw_lanes),
                "width": edge.width,
                "class": edge.class as i64,
                "median_style": i64::from(RoadMedian::style_code(edge.median)),
                "median_width": edge.median.map_or(0.0, |median| median.width_m),
                "parking": i64::from(edge.parking.code()),
                "editable": edge.primary_type == TransitType::Road && edge
                    .validate_cross_section(
                        edge.fwd_lanes,
                        edge.bkw_lanes,
                        edge.median,
                        edge.parking,
                        edge.sidewalk_sides(),
                    )
                    .is_ok(),
            };
            let section =
                crate::simulation::network::road_types::RoadCrossSection::of_edge(edge);
            let speed_kmh = RoadAttributes::speed_kmh_of(edge.speed_limit);
            result.set("sidewalks", i64::from(section.sidewalks.bits()));
            result.set("sidewalk_left_m", section.sidewalk_widths.on_lateral(false));
            result.set("sidewalk_right_m", section.sidewalk_widths.on_lateral(true));
            result.set("cycling", i64::from(section.sidewalk_widths.cycling().bits()));
            result.set("speed_kmh", i64::from(speed_kmh));
            if edge.primary_type == TransitType::Foot {
                result.set("footpath_width_m", edge.width);
            }
            result.set("zoning", !edge.no_building_spawn);
            result.set("street_lights", !edge.no_street_lights);
            result.set("gravel", edge.gravel);
            result.set("lanes", lane_rows(edge));
            (result, (section, speed_kmh, !edge.no_street_lights, edge.gravel))
        };
        // The library is matched without the core lock.
        result.set(
            "road_type",
            self.road_type_of(section.0, section.1, section.2, section.3),
        );
        result
    }

    /// The commit's verdict on giving road `edge_id` `fwd` forward and `bkw` backward lanes, the
    /// median `median_style` (0 none, 1 painted, 2 kerbed grass, 3 kerbed paving) of
    /// `median_width` metres, kerbside `parking` (`PARK-05`: bit 0 left kerb, bit 1 right), and
    /// a road type's `speed_kmh` (one of `road_types::SPEEDS_KMH`),
    /// `sidewalks` (`ROAD-107`: the road's forward frame, codes as in
    /// [`Self::set_road_tool_attributes`]), `zoning` and `street_lights` in place (`ROAD-80`,
    /// `ROAD-101`; pass the road's own values from
    /// [`Self::get_edge_cross_section`] for what stays), without applying it: `is_valid`; when
    /// valid `buildings_removed` (the buildings on the road that zoning off demolishes and those
    /// on the lots a widening takes, `ZONE-10`, for a confirmation), `demolition_permanent`
    /// (true with any `buildings_removed`: undo restores the road and its empty parcels, never
    /// the buildings), `cost_delta` (what Apply charges: the build-cost difference over the
    /// road's length, never negative), `demolish_count`, `demolish_parcels` and
    /// `demolish_parcel_lines` (the widening's land take: its buildings and built parcels, as
    /// the road preview's); when refused
    /// `invalid_reason` (stable key) and `detail`.
    /// The same check as [`Self::set_edge_cross_section`]. `sidewalk_widths` is
    /// a two-element array in metres, left then right. Omit it to keep both widths.
    /// A walkway can receive one width in metres in `footpath_width`. Omit it to keep the stored width.
    /// `cycling` (`ROAD-153`) is the sides split between walking and cycling (0 none, 1 left, 2
    /// right, 3 both; a walkway takes one side at most), or -1 to keep the road's own.
    /// `gravel` 1 makes the road gravel and 0 paves it (`ROAD-148`). Omit it to keep its surface.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub fn preview_edge_cross_section(
        &mut self,
        edge_id: i32,
        fwd: i32,
        bkw: i32,
        median_style: i32,
        median_width: f32,
        parking: i32,
        speed_kmh: i32,
        sidewalks: i32,
        zoning: bool,
        street_lights: bool,
        #[opt(default = &PackedFloat32Array::new())] sidewalk_widths: PackedFloat32Array,
        #[opt(default = &PackedFloat32Array::new())] footpath_width: PackedFloat32Array,
        #[opt(default = -1)] cycling: i32,
        #[opt(default = -1)] gravel: i32,
    ) -> VarDictionary {
        let attributes = (
            speed_kmh,
            sidewalks,
            zoning,
            street_lights,
            sidewalk_widths.as_slice(),
        );
        let mut core = self.lock_core();
        let current = usize::try_from(edge_id)
            .ok()
            .and_then(|id| core.region_graph.get_edge(id));
        let verdict = cross_section_spec(
            median_style,
            median_width,
            parking,
            attributes,
            current,
            footpath_width.as_slice(),
            cycling,
            gravel,
        )
        .and_then(|(median, parking, attributes)| {
            core.preview_edge_cross_section_internal(
                edge_id,
                lanes_u8(fwd),
                lanes_u8(bkw),
                median,
                parking,
                attributes,
            )
        });
        match verdict {
            Ok(verdict) => {
                let (parcels, lines) = road_tool::core_parcel_highlight(&core, &verdict.take);
                vdict! {
                    "is_valid": true,
                    "buildings_removed": verdict.buildings_removed as i64,
                    "demolition_permanent": verdict.demolition_permanent,
                    "cost_delta": verdict.cost_delta,
                    "demolish_count": verdict.take.buildings.len() as i64,
                    "demolish_parcels": parcels,
                    "demolish_parcel_lines": lines,
                }
            }
            Err(rejection) => vdict! {
                "is_valid": false,
                "invalid_reason": rejection.reason,
                "detail": rejection.detail,
            },
        }
    }

    /// Gives road `edge_id` `fwd` forward and `bkw` backward lanes, the median `median_style` of
    /// `median_width` metres, kerbside `parking` (`PARK-05`) and a road type's `speed_kmh`,
    /// `sidewalks`, `zoning` and `street_lights` in place
    /// (`ROAD-80`, `ROAD-101`), with an undo record that restores the whole road (buildings that
    /// zoning off demolished stay demolished, as with the "No buildings" checkbox); its pieces
    /// publish now, as a crossing toggle's do, and the verdict's `cost_delta` is charged.
    /// Returns whether it was applied: a refused edit (see [`Self::preview_edge_cross_section`])
    /// changes nothing. Pass `footpath_width` to resize a walkway and `gravel` (1 or 0) to change
    /// the road's surface.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub fn set_edge_cross_section(
        &mut self,
        edge_id: i32,
        fwd: i32,
        bkw: i32,
        median_style: i32,
        median_width: f32,
        parking: i32,
        speed_kmh: i32,
        sidewalks: i32,
        zoning: bool,
        street_lights: bool,
        #[opt(default = &PackedFloat32Array::new())] sidewalk_widths: PackedFloat32Array,
        #[opt(default = &PackedFloat32Array::new())] footpath_width: PackedFloat32Array,
        #[opt(default = -1)] cycling: i32,
        #[opt(default = -1)] gravel: i32,
    ) -> bool {
        let attributes = (
            speed_kmh,
            sidewalks,
            zoning,
            street_lights,
            sidewalk_widths.as_slice(),
        );
        self.publish_road_edit(|core| {
            let current = usize::try_from(edge_id)
                .ok()
                .and_then(|id| core.region_graph.get_edge(id));
            let Ok((median, parking, attributes)) = cross_section_spec(
                median_style,
                median_width,
                parking,
                attributes,
                current,
                footpath_width.as_slice(),
                cycling,
                gravel,
            ) else {
                return false;
            };
            core.set_edge_cross_section_internal(
                edge_id,
                lanes_u8(fwd),
                lanes_u8(bkw),
                median,
                parking,
                attributes,
            )
        })
    }

    /// The turn pocket at end `end` (0 start, 1 end) of road `edge_id`, or reached through its
    /// lane transition there (`ROAD-95`): `has_pocket`, and with one `left`, `right`,
    /// `length_m` (its body from the junction, D7) and `pocket_edge`. For the Junction window's
    /// Turn pockets rows: `junction` (the node at this end), `road` (the road's polyline from
    /// the junction outwards, the pocket and its base road joined), `width_m` (its widest
    /// edge), `left_offered` / `right_offered` (whether the road can carry a pocket lane on
    /// that side at all: the edit's role checks, without the length, the junction's turns and
    /// the compile) with `left_refusal` / `right_refusal` (the key, empty when offered), and the
    /// length range `min_length_m`, `max_length_m`, `step_m`, `default_length_m`. Empty for an
    /// id that is not a live edge.
    #[func]
    pub fn get_road_pocket(&self, edge_id: i32, end: i32) -> VarDictionary {
        use crate::simulation::network::pockets::PocketEndView;
        let core = self.lock_core();
        usize::try_from(edge_id)
            .ok()
            .and_then(|edge| PocketEndView::of(&core.region_graph, edge, pocket_end(end)))
            .map_or_else(VarDictionary::new, |view| {
                pocket_end_dictionary(&core, &view, edge_id, pocket_end(end))
            })
    }

    /// The Junction window's Turn pockets rows at node `node_id` (`ROAD-95`, round R5c2): one
    /// dictionary per car road arm with a lane into the junction, clockwise from north by the
    /// direction it comes from (ties by edge id), each [`Self::get_road_pocket`]'s for that end
    /// plus `edge`, `end` (0 start, 1 end; a pocket edge's pocket end), `bearing_deg` (from the
    /// junction to the arm's point 20 m out, clockwise from north = -Z), `road_type` (the name of
    /// the road type its road without the pocket matches, as [`Self::get_edge_cross_section`]'s
    /// `road_type`; empty for a custom layout) and that road's `fwd_lanes`, `bkw_lanes`,
    /// `median_style` and `median_width`. Empty for a lane transition node, a node without
    /// such an arm, or an id that is not a node. `O(degree + arm points)`.
    #[func]
    pub fn get_junction_pockets(&self, node_id: u32) -> VarArray {
        let rows: Vec<_> = {
            let core = self.lock_core();
            core.junction_pocket_arms_internal(node_id)
                .into_iter()
                .map(|arm| {
                    let edge_id = arm.edge as i32;
                    let mut row = pocket_end_dictionary(&core, &arm.view, edge_id, arm.end);
                    let (section, ..) = arm.base;
                    row.set("edge", i64::from(edge_id));
                    row.set(
                        "end",
                        i64::from(arm.end == crate::simulation::network::roadbed::EdgeEnd::End),
                    );
                    row.set("bearing_deg", arm.bearing_deg);
                    row.set("fwd_lanes", i64::from(section.fwd_lanes));
                    row.set("bkw_lanes", i64::from(section.bkw_lanes));
                    row.set(
                        "median_style",
                        i64::from(RoadMedian::style_code(section.median)),
                    );
                    row.set(
                        "median_width",
                        section.median.map_or(0.0, |median| median.width_m),
                    );
                    (row, arm.base)
                })
                .collect()
        };
        // The library is matched without the core lock.
        let mut result = VarArray::new();
        for (mut row, (section, speed_kmh, street_lights, gravel)) in rows {
            row.set(
                "road_type",
                self.road_type_name_of(section, speed_kmh, street_lights, gravel),
            );
            result.push(&row.to_variant());
        }
        result
    }

    /// The commit's verdict on a turn pocket at end `end` (0 start, 1 end) of road `edge_id`
    /// with lanes on the drivers' `left` and `right` and a `length_m` body from the junction
    /// (20-300 m by 10; both off removes the pocket) (`ROAD-95`), without applying it:
    /// `is_valid`; when valid `cost_delta` (what Apply charges, never negative),
    /// `demolish_count`, `demolish_parcels` and `demolish_parcel_lines` (the zoned land the
    /// pocket takes, `ZONE-10`: its buildings and built parcels); when refused `invalid_reason` (stable key) and
    /// `detail`. The same check as [`Self::set_road_pocket`]
    /// (D11: no geometry preview).
    #[func]
    pub fn preview_road_pocket(
        &mut self,
        edge_id: i32,
        end: i32,
        left: bool,
        right: bool,
        length_m: f32,
    ) -> VarDictionary {
        let Some(request) = pocket_request(edge_id, end, left, right, length_m) else {
            return vdict! {
                "is_valid": false,
                "invalid_reason": "invalid_road",
                "detail": format!("edge {edge_id} is not a road"),
            };
        };
        let mut core = self.lock_core();
        match core.preview_road_pocket_internal(request) {
            Ok(verdict) => {
                let (parcels, lines) = road_tool::core_parcel_highlight(&core, &verdict.take);
                vdict! {
                    "is_valid": true,
                    "cost_delta": verdict.cost_delta,
                    "demolish_count": verdict.take.buildings.len() as i64,
                    "demolish_parcels": parcels,
                    "demolish_parcel_lines": lines,
                }
            }
            Err(rejection) => vdict! {
                "is_valid": false,
                "invalid_reason": rejection.reason,
                "detail": rejection.detail,
            },
        }
    }

    /// Gives end `end` of road `edge_id` the turn pocket [`Self::preview_road_pocket`] checks,
    /// resizes or changes its pocket, or removes it, with an undo record (`ROAD-95`); its pieces
    /// publish now, as a crossing toggle's do, and the verdict's `cost_delta` is charged.
    /// Returns whether it was applied: a refused edit changes nothing.
    #[func]
    pub fn set_road_pocket(
        &mut self,
        edge_id: i32,
        end: i32,
        left: bool,
        right: bool,
        length_m: f32,
    ) -> bool {
        let Some(request) = pocket_request(edge_id, end, left, right, length_m) else {
            return false;
        };
        self.publish_road_edit(|core| core.set_road_pocket_internal(request))
    }

    /// Whether road arm `edge_id` at `node_id` can cross, so the select tool offers its
    /// crossing toggle (`ROAD-74`).
    #[func]
    pub fn can_toggle_crosswalk(&self, node_id: u32, edge_id: i32) -> bool {
        self.lock_core().can_toggle_crosswalk_internal(node_id, edge_id)
    }

    /// Whether the lanes carry a crossing on road arm `edge_id` at `node_id`: the zebra the
    /// roadbed paints there.
    #[func]
    pub fn has_crosswalk(&self, node_id: u32, edge_id: i32) -> bool {
        self.lock_core().has_crosswalk_internal(node_id, edge_id)
    }

    /// Returns the world-space position of a node.
    #[func]
    pub fn get_node_pos(&self, node_id: u32) -> Vector3 {
        self.lock_core().get_node_pos_internal(node_id)
    }

    /// Returns information about all lanes entering/leaving a junction.
    #[func]
    pub fn get_node_lanes(&self, node_id: u32) -> VarArray {
        self.lock_core().get_node_lanes_internal(node_id)
    }

    /// Returns an array of current lane turn restrictions at a node.
    #[func]
    pub fn get_lane_connections_array(&self, node_id: u32) -> VarArray {
        self.lock_core()
            .get_lane_connections_array_internal(node_id)
    }

    /// Clears lane rules for a specific source lane, with an undo record; its arms' paint
    /// publishes at once, as [`Self::set_lane_connection`]'s does.
    #[func]
    pub fn clear_lane_source(&mut self, node_id: u32, from_edge: i32, from_lane: i32) {
        self.publish_road_edit(|core| {
            core.clear_lane_source_internal(node_id, from_edge, from_lane);
            true
        });
    }
}

// One entry per vehicle lane of `edge`: its centre's lateral offset in metres, positive to the
// right looking along the drawn direction, and 1 forward or -1 backward; forward lanes 0..,
// backward lanes -1.. (`vehicle_lane_offset`'s numbering).
fn lane_rows(edge: &crate::simulation::network::graph::Edge) -> PackedVector2Array {
    let lane_offset = crate::simulation::network::lanes::rebuild::vehicle_lane_offset;
    (0..edge.fwd_lanes as i8)
        .map(|lane| Vector2::new(lane_offset(edge, lane), 1.0))
        .chain((1..=edge.bkw_lanes as i8).map(|lane| Vector2::new(lane_offset(edge, -lane), -1.0)))
        .collect()
}

// The pockets a committed stroke's road type asked for and could not get, one dictionary each
// (`position`, `edge`, `bearing_deg`, `junction`, `invalid_reason`), as the commit answers hand
// them to the tool's notice.
fn pocket_refusals_array(ack: &crate::nodes::sim::core::RoadCommitAck) -> VarArray {
    ack.pocket_refusals
        .iter()
        .map(|refusal| {
            vdict! {
                "position": refusal.position,
                "edge": refusal.edge as i64,
                "bearing_deg": refusal.bearing_deg,
                "junction": i64::from(refusal.node),
                "invalid_reason": refusal.reason.as_str(),
            }
            .to_variant()
        })
        .collect()
}

// A road end from Godot: 0 the start, anything else the end.
fn pocket_end(end: i32) -> crate::simulation::network::roadbed::EdgeEnd {
    use crate::simulation::network::roadbed::EdgeEnd;
    if end == 0 {
        EdgeEnd::Start
    } else {
        EdgeEnd::End
    }
}

// `get_road_pocket`'s dictionary for end `end` of road `edge_id`, whose pocket view is `view`.
fn pocket_end_dictionary(
    core: &crate::nodes::sim::core::SimCore,
    view: &crate::simulation::network::pockets::PocketEndView,
    edge_id: i32,
    end: crate::simulation::network::roadbed::EdgeEnd,
) -> VarDictionary {
    use crate::simulation::network::pockets::{
        POCKET_BODY_DEFAULT_M, POCKET_BODY_MAX_M, POCKET_BODY_MIN_M, POCKET_BODY_STEP_M,
    };
    let refusal = |role: Result<(), &'static str>| role.err().unwrap_or("");
    let mut result = vdict! {
        "has_pocket": false,
        "junction": i64::from(view.junction),
        "road": PackedVector3Array::from_iter(view.road.iter().copied()),
        "width_m": view.width_m,
        "left_offered": view.left.is_ok(),
        "right_offered": view.right.is_ok(),
        "left_refusal": refusal(view.left),
        "right_refusal": refusal(view.right),
        "min_length_m": POCKET_BODY_MIN_M,
        "max_length_m": POCKET_BODY_MAX_M,
        "step_m": POCKET_BODY_STEP_M,
        "default_length_m": POCKET_BODY_DEFAULT_M,
    };
    if let Some(state) = core.get_road_pocket_internal(edge_id, end) {
        result.set("has_pocket", true);
        result.set("left", state.pocket.left());
        result.set("right", state.pocket.right());
        result.set("length_m", state.body_m);
        result.set("pocket_edge", state.edge as i64);
    }
    result
}

// A pocket edit from Godot's arguments; `None` for a negative edge id.
fn pocket_request(
    edge_id: i32,
    end: i32,
    left: bool,
    right: bool,
    length_m: f32,
) -> Option<crate::simulation::network::pockets::PocketRequest> {
    Some(crate::simulation::network::pockets::PocketRequest {
        edge: usize::try_from(edge_id).ok()?,
        end: pocket_end(end),
        left,
        right,
        body_m: length_m,
    })
}

// A lane count from Godot; out of range saturates, so the edit's check refuses it.
fn lanes_u8(count: i32) -> u8 {
    u8::try_from(count).unwrap_or(u8::MAX)
}

// An in-place edit's median, kerbside parking code and road-type attributes (speed in km/h,
// sidewalk sides, zoning, street lights; the surface, the road's own for a negative `gravel`)
// from Godot's arguments, or the refusal
// (`unknown_median_style`, `median_width_out_of_range`, `parking_code_out_of_range`,
// `speed_out_of_range`, `sidewalks_out_of_range`).
fn cross_section_spec(
    median_style: i32,
    median_width: f32,
    parking: i32,
    (speed_kmh, sidewalks, zoning, street_lights, widths): (i32, i32, bool, bool, &[f32]),
    current: Option<&Edge>,
    footpath_width: &[f32],
    cycling: i32,
    gravel: i32,
) -> Result<(Option<RoadMedian>, RoadParking, RoadAttributes), RoadRejection> {
    let median = RoadMedian::from_tool(median_style, median_width)
        .map_err(|reason| RoadRejection::new(reason, "the median's style or width"))?;
    let parking = RoadParking::from_code(parking).ok_or_else(|| {
        RoadRejection::new("parking_code_out_of_range", format!("parking code {parking}"))
    })?;
    // A saved road can still have a formerly posted limit. Width and parking edits keep it.
    let existing_speed = current
        .map(|edge| edge.speed_limit)
        .filter(|&speed| i32::from(RoadAttributes::speed_kmh_of(speed)) == speed_kmh);
    let checked_speed = if existing_speed.is_some() {
        i64::from(crate::simulation::network::road_types::DEFAULT_SPEED_KMH)
    } else {
        i64::from(speed_kmh)
    };
    let mut attributes =
        RoadAttributes::from_tool(checked_speed, sidewalks.into(), zoning, street_lights)
            .map_err(|reason| {
                RoadRejection::new(reason, format!("{speed_kmh} km/h, sidewalks {sidewalks}"))
            })?;
    if let Some(speed) = existing_speed {
        attributes.speed_ms = speed;
    }
    attributes.gravel = if gravel < 0 {
        current.is_some_and(|edge| edge.gravel)
    } else {
        gravel != 0
    };
    let widths = match widths {
        [] => current.map_or(SidewalkWidths::DEFAULT, |edge| edge.sidewalk_widths),
        &[left_m, right_m] => SidewalkWidths::new(left_m, right_m).map_err(|reason| {
            RoadRejection::new(reason, format!("sidewalk widths ({left_m}, {right_m})"))
        })?,
        _ => {
            return Err(RoadRejection::new(
                "sidewalk_width_out_of_range",
                "expected two sidewalk widths",
            ));
        }
    };
    if let Some(edge) = current.filter(|edge| edge.primary_type == TransitType::Foot) {
        let refusal = |reason| RoadRejection::new(reason, "the walkway's width");
        attributes.footpath_width_m = match footpath_width {
            [] => edge.width,
            &[width] => {
                validate_footpath_width(width).map_err(refusal)?;
                width
            }
            _ => return Err(refusal("footpath_width_out_of_range")),
        };
        // A walkway has its own pedestrian lanes, independent of the sidewalk mask.
        attributes.sidewalks = SidewalkSides::NONE;
        attributes.speed_ms = edge.speed_limit;
    }
    let walkway_m = current
        .filter(|edge| edge.primary_type == TransitType::Foot)
        .map(|_| attributes.footpath_width_m);
    let cycling = match cycling {
        -1 => current.map_or(SidewalkSides::NONE, |edge| edge.sidewalk_widths.cycling()),
        code => SidewalkSides::from_bits(code.into()).ok_or_else(|| {
            RoadRejection::new("cycling_side_invalid", format!("cycling code {code}"))
        })?,
    };
    let attributes = attributes
        .with_sidewalk_widths(widths)
        .with_cycling(cycling);
    attributes
        .sidewalk_widths
        .validate_cycling(walkway_m, attributes.sidewalks)
        .map_err(|reason| {
            RoadRejection::new(reason, format!("cycling {cycling:?}, {attributes:?}"))
        })?;
    Ok((median, parking, attributes))
}

fn zebra_verdict(rejection: Option<RoadRejection>) -> VarDictionary {
    match rejection {
        Some(error) => vdict! { "is_valid": false, "invalid_reason": error.reason },
        None => vdict! { "is_valid": true },
    }
}

impl SimulationNode {
    // Runs a road edit Godot's main thread applies directly (`edit`: whether it applied) and
    // publishes its rebuilt pieces at once: the dirty roadbed closure's chunks, the road tool's
    // view and a snapshot carrying the new render generation, as the simulation thread does
    // after its own commands. A refused edit publishes nothing. O(the edit's closure) plus the
    // publication's graph copy when the graph changed.
    fn publish_road_edit(&mut self, edit: impl FnOnce(&mut SimCore) -> bool) -> bool {
        let (snapshot, publication) = {
            let mut core = self.lock_core();
            if !edit(&mut core) {
                return false;
            }
            let publication = core.finalize_network_render_products();
            (core.build_snapshot(), publication)
        };
        snapshot.install(&self.snapshot);
        if let Some(publication) = publication {
            self.road_tool.publish(publication);
        }
        true
    }

    // The road tool's options as a draft's shared section (`ROAD-112` round H).
    fn road_draft_section(
        &self,
        fwd_lanes: i32,
        bkw_lanes: i32,
        snap_to_existing_roads: bool,
    ) -> DraftSection {
        let spec = self.road_tool_spec();
        DraftSection {
            fwd_lanes,
            bkw_lanes,
            snap_to_existing_roads,
            median: spec.median,
            parking: spec.parking,
            attributes: spec.attributes,
        }
    }

    // Queues a batch (`ROAD-112` round F) and returns its completion identity for
    // `get_road_commit_result`.
    fn send_road_batch(&mut self, request: crate::nodes::sim::core::RoadBatchRequest) -> i64 {
        let (completion, result) = std::sync::mpsc::sync_channel(1);
        self.road_commit_request_id = self.road_commit_request_id.wrapping_add(1).max(1);
        self.road_commit_result = Some(result);
        let _ = self
            .cmd_tx
            .send(crate::nodes::sim::core::SimCommand::AddRoadBatch {
                request,
                enqueued_at: Instant::now(),
                completion,
            });
        self.road_commit_request_id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::KMH_TO_MPS;

    // L4 of the walkways merge (`ROAD-129`): a saved road at a speed off the menu's list (90 or
    // 110 km/h) keeps it, bitwise, through a width edit that sends that speed back; a different
    // speed off the list is still refused.
    #[test]
    fn a_width_edit_keeps_a_saved_road_speed_off_the_list() {
        for kmh in [90, 110] {
            let edge = Edge {
                primary_type: TransitType::Road,
                speed_limit: f32::from(kmh as u16) * KMH_TO_MPS,
                ..Edge::default()
            };
            let spec = |speed_kmh| {
                cross_section_spec(
                    0,
                    0.0,
                    0,
                    (speed_kmh, 3, true, true, &[3.0, 2.5]),
                    Some(&edge),
                    &[],
                    -1,
                    -1,
                )
            };
            let (_, _, attributes) = spec(kmh).unwrap();
            assert_eq!(attributes.speed_ms.to_bits(), edge.speed_limit.to_bits());
            assert_eq!(
                attributes.sidewalk_widths,
                SidewalkWidths::new(3.0, 2.5).unwrap()
            );
            assert_eq!(spec(kmh - 5).unwrap_err().reason, "speed_out_of_range");
        }
    }
}
