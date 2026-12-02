# SPDX-License-Identifier: GPL-3.0-or-later

## Manages the 3D preview for the building importer.
## Handles the imported GLB mesh, flat lot plane, frontage arrow, authored site surfaces,
## site anchors, lot cell guides, human-scale reference figure, and ghost comparison mesh.
extends Node3D

const PreviewGeometry = preload("res://scripts/editors/asset_editor/preview_geometry.gd")

## Emitted after a GLB mesh is successfully loaded.
## `aabb` is the model-space AABB of the imported scene root.

const WorldMaterials = preload("res://scripts/renderers/world_materials.gd")
const PreviewMaterials = preload("res://scripts/editors/asset_editor/preview_materials.gd")
const PickGeometry = preload("res://scripts/editors/asset_editor/mesh_pick_geometry.gd")
const GroundShader = preload("res://scripts/editors/asset_editor/preview_ground.gdshader")
const TreeSpecies = preload("res://scripts/renderers/tree_species.gd")

# Zone cell size in metres — must match `WorldConfig::editor_sandbox()` (zone_cell_m = 10.0).
const CELL_M := 10.0
const GHOST_TINT := Color(0.80, 0.90, 1.0)
const SELECTED_PART_COLOR := Color(0.05, 0.85, 1.0, 0.88)
const ACTIVE_PART_COLOR := Color(1.0, 0.85, 0.12, 0.92)
const THEME_DARK := "dark"
const THEME_LIGHT := "light"
const LABEL_PIXEL_SIZE := 0.025
const LABEL_HEIGHT_M := 1.15
const ANCHOR_FILL_ALPHA := 0.12
const SELECTED_ANCHOR_FILL_ALPHA := 0.24
const LOT_BORDER_WIDTH_M := 0.07
const ANCHOR_BORDER_WIDTH_M := 0.10
const FRONTAGE_ARROW_LENGTH_M := 2.4
const FRONTAGE_ARROW_WIDTH_M := 1.1
const FRONTAGE_MAX_ARROWS := 3
const SELECTION_BORDER_WIDTH_M := 0.14
const SELECTION_CORNER_FRACTION := 0.22
const SELECTION_CORNER_MIN_M := 0.55
const SELECTION_CORNER_MAX_M := 2.20
const ANCHOR_DASH_M := 0.80
const DOCK_ROUTE_COLOR := Color(0.2, 0.85, 1.0)
# A drive-through's way out, after the stop (`PARK-21`).
const DOCK_WAY_OUT_COLOR := Color(0.35, 1.0, 0.45)
const DOCK_ROUTE_WIDTH_M := 0.3
# A car spot's route (`PARK-24`): the selected spot's, and every spot's when shown, fainter and
# thinner. Automatic routes draw dashed.
const CAR_ROUTE_COLOR := Color(0.55, 0.8, 1.0)
const CAR_ROUTE_FAINT_COLOR := Color(0.55, 0.8, 1.0, 0.45)
const CAR_ROUTE_WIDTH_M := 0.2
const CAR_ROUTE_FAINT_WIDTH_M := 0.1
const CAR_ROUTE_DASH_M := 0.6
const CAR_ROUTE_GAP_M := 0.35
# Foot ways (`PARK-40`): an entrance's paved way to the street, a parking place's ways, and the
# straight line an entrance without a way keeps.
const FOOT_WAY_COLOR := Color(0.2, 0.95, 0.6)
const FOOT_STOP_WAY_COLOR := Color(0.2, 0.95, 0.6, 0.45)
const FOOT_NO_WAY_COLOR := Color(1.0, 0.2, 0.15)
const FOOT_WAY_WIDTH_M := 0.2
const FOOT_STOP_WAY_WIDTH_M := 0.1
const FOOT_WAY_Y_M := 0.2
# Heights above the selected loading bay of its drawn way in and of its waypoint markers, which
# the editor's picker hit-tests at the same heights.
const DOCK_ROUTE_Y_M := 0.16
const WAYPOINT_Y_M := 0.2
const PASSAGE_COLOR := Color(1.0, 0.75, 0.2)
# A part's footprint (`BUILD-06`): its walls as the model states them.
const FOOTPRINT_COLOR := Color(0.85, 0.3, 0.1)
# A corner asset's side street and the stretches where a Driveway may not cut the kerb
# (`ZONE-15`): the street outlined, the sidewalk rounding and the junction stretch hatched.
const SIDE_STREET_COLOR := Color(0.7, 0.75, 0.85)
const CORNER_HATCH_COLOR := Color(1.0, 0.55, 0.2)
const CORNER_Y_M := 0.13
# The truck standing in the selected loading bay (`PARK-23`): the freight proof's body (2.6 m by
# 8 m, `ProofClass::Freight` in `parking/validation.rs`), its cab filled at the nose end, so the
# author sees which end of the bay the tail is at.
const TRUCK_BODY_WIDTH_M := 2.6
const TRUCK_BODY_LENGTH_M := 8.0
const TRUCK_CAB_LENGTH_M := 2.2
const TRUCK_COLOR := Color(0.95, 0.95, 0.95)
const ANCHOR_GAP_M := 0.40
# Every site surface previews on the lot plane: its fill, outline guide and label at fixed heights
# (the authored `y_m` lift is retired; gameplay paving follows the ground).
const SITE_SURFACE_FILL_Y := 0.10
const SITE_SURFACE_GUIDE_Y := 0.115
const SITE_SURFACE_LABEL_Y := 0.09
const LOT_PLANE_Y := -0.025
const LOT_GRID_Y := 0.012
const GUIDE_HALO_ALPHA := 0.38
const GUIDE_HALO_WIDTH_MULT := 1.8
const SCALE_REFERENCE_HEIGHT := 1.8
const SCALE_REFERENCE_COLOR := Color(1.0, 0.85, 0.1)

var _mesh_instance: Node3D
var _authoring_policy := AssetAuthoringPolicy.new()
var _selection_overlay: MeshInstance3D
var _hover_outline: MeshInstance3D
var _lot_plane: MeshInstance3D
var _ground: MeshInstance3D
var _site_surface_fill: MeshInstance3D
var _lot_paint: MultiMeshInstance3D
var _lot_edges: MultiMeshInstance3D
var _site_surface_overlay: MeshInstance3D
var _site_anchor_overlay: MeshInstance3D
var _lot_overlay: MeshInstance3D
var _frontage_arrow: MeshInstance3D
var _ground_grid: MeshInstance3D
# The yard hedge rows a spawned building lays, drawn as the distant hedge boxes.
# Yard planting kinds, which the editor keeps among the site surfaces, and their fill bucket.
const PLANTING_KINDS := ["trees", "bushes", "mixed", "flowers"]
const PLANTING := "planting"
var _planting_fill: StandardMaterial3D
var _yard_hedge: MultiMeshInstance3D
# Share of the light a previewed hedge stops. It stands where planting areas meet the lot edge,
# so it is a translucent preview of what the game lays: a label reaching past it stays readable,
# while the house, which is opaque, still hides the labels behind it.
const YARD_HEDGE_ALPHA := 0.7
# Translucent copies of the hedge run materials, by hedge index.
var _yard_hedge_materials: Dictionary = {}
var _scale_reference: MeshInstance3D
var _scale_reference_pick: RefCounted
var _scale_reference_placed := false
var scale_reference_selected := false
var _frontage_label: Label3D
var _site_surface_label_root: Node3D
var _site_anchor_label_root: Node3D
var _site_anchor_labels: Array[Label3D] = []
var _site_surface_labels: Array[Label3D] = []
var _mesh_parts: Array[Node3D] = []
var _part_lod_cache: Array[Dictionary] = []
var _active_lod_paths: Array[String] = []
## Changes to placement/content invalidate the automatic preview, not the simulation.
var lod_revision := 0
## Invalidates editor hover queries on geometry, active LOD or guide changes.
var pick_revision := 0
## Occluders and fixed site handles changed; moving preview helpers does not invalidate this.
var visibility_revision := 0
## Diagnostic BVH-cache build count, independent of pointer motion and transforms.
var pick_build_count := 0
## Diagnostic import count; warmed LOD switches must not increment this.
var lod_import_count := 0
var _emission_mode := PreviewMaterials.Mode.AUTHORED
var _emission_strength := 1.0
var _emission_clock := Vector2(12, 45)
var _emission_schedule := Vector4(4, 24.5, 6, 1)
var _mesh_part_aabbs: Array[AABB] = []
var _selected_mesh_part_indices: Array[int] = []
var _active_mesh_part_index: int = -1
var _site_anchors: Array[Dictionary] = []
var _parking_rejections: Dictionary = {}
# Rejected anchor index -> the asset-local XZ corners of the swept shape that failed, if any.
var _parking_rejection_shapes: Dictionary = {}
# Loading bay anchor index -> why it would publish no dock, where that does not block export.
var _parking_notes: Dictionary = {}
# Loading bay anchor index -> its dock's proven route, asset-local XZ points from the gate's road
# connection to the bay's centre (`PARK-19`).
var _dock_routes: Dictionary = {}
# Loading bay anchor index -> its drive-through as proven (`PARK-21`): {"route_in", "route_out",
# "envelopes"}, asset-local XZ, the envelopes the 4-corner squares at its bends.
var _dock_ways: Dictionary = {}
# Rejected loading bay anchor index -> the leg of its authored way the reason names, two XZ points.
var _parking_rejection_legs: Dictionary = {}
# Parking anchor index -> its accepted spot (`PARK-24`): {"route" (the gate's road connection to
# the spot's centre, asset-local XZ), "drawn" (the line its car is drawn along, `PARK-29`), "kind"
# (street, straight, auto or yours), "envelopes" (the turn squares its proof checked)}.
var _car_spots: Dictionary = {}
# Rejected parking anchor index -> the drive-line route it was last tried along, four XZ points.
var _parking_rejection_routes: Dictionary = {}
# Whether every accepted spot's route is drawn, faintly; the selected spot's always is.
var _car_routes_visible := false
# The walk plan as Rust derived it (`AssetAuthoringPolicy.foot_ways_json`, `PARK-40`), drawn while
# Foot ways is on; {} while it is off.
var _foot_ways: Dictionary = {}
# Every passage's ground rectangle and ends, as the lot check reports them.
var _passages: Array = []
# Every part's footprint rings (`BUILD-06`), asset-local XZ, as the lot check reports them.
var _footprints: Array = []
# A corner asset's streets from the lot check (`ZONE-15`): {street, rounding, junction, hatch} in
# asset-local XZ, or {} for an ordinary asset.
var _corner: Dictionary = {}
var _side_street_label: Label3D
# The truck drawn standing in the selected loading bay: {"anchor", "nose" (the unit direction
# its cab points, asset-local XZ), "cab" (the cab's centre)}, or {} when none is selected.
var _standing_truck: Dictionary = {}
# The site object under the cursor, whose name shows while hovered (`kind:index`).
var _hovered_label_key := ""
var _site_surfaces: Array[Dictionary] = []
var _selected_site_anchor_indices: Array[int] = []
var _selected_site_anchor_index: int = -1
var _selected_site_surface_index: int = -1

# Ghost: preview-only comparison with source shading and a subtle cool tint.
var _ghost_root: Node3D
var _ghost_lot_width: float = 0.0
var _ghost_lot_depth: float = 0.0
var _ghost_aabb: AABB = AABB()
var _ghost_has_mesh: bool = false
var _ghost_pick: RefCounted
var _ghost_materials: PreviewMaterials

var _width_cells: int = 1
var _depth_cells: int = 1

var frontage_forward: Vector3 = Vector3.FORWARD
var theme_mode: String = THEME_DARK

# ──────────────────────────────────────────────────────────────────────────────

func _ready() -> void:
	# Two static triangles cover the editor camera's range, below the lot and guides.
	_ground = MeshInstance3D.new()
	_ground.name = "PreviewGround"
	_ground.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	var ground_mesh := PlaneMesh.new()
	ground_mesh.size = Vector2(10000.0, 10000.0)
	_ground.mesh = ground_mesh
	_ground.position.y = LOT_PLANE_Y - 0.025
	_ground.material_override = WorldMaterials.editor_ground_material()
	var grid_material := ShaderMaterial.new()
	grid_material.shader = GroundShader
	grid_material.set_shader_parameter("cell_m", CELL_M)
	_ground.material_overlay = grid_material
	add_child(_ground)

	_lot_plane = MeshInstance3D.new()
	_lot_plane.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	add_child(_lot_plane)

	_ground_grid = MeshInstance3D.new()
	_ground_grid.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	add_child(_ground_grid)

	_yard_hedge = MultiMeshInstance3D.new()
	_yard_hedge.multimesh = MultiMesh.new()
	_yard_hedge.multimesh.transform_format = MultiMesh.TRANSFORM_3D
	add_child(_yard_hedge)

	_ghost_root = Node3D.new()
	add_child(_ghost_root)

	_mesh_instance = Node3D.new()
	add_child(_mesh_instance)

	_selection_overlay = MeshInstance3D.new()
	add_child(_selection_overlay)
	_hover_outline = MeshInstance3D.new()
	_hover_outline.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	add_child(_hover_outline)

	_site_surface_fill = MeshInstance3D.new()
	_site_surface_fill.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	add_child(_site_surface_fill)

	_site_surface_overlay = MeshInstance3D.new()
	add_child(_site_surface_overlay)

	_lot_paint = MultiMeshInstance3D.new()
	_lot_paint.name = "LotPaint"
	_lot_paint.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_lot_paint.multimesh = MultiMesh.new()
	_lot_paint.multimesh.transform_format = MultiMesh.TRANSFORM_3D
	_lot_paint.multimesh.mesh = WorldMaterials.lot_paint_mesh()
	add_child(_lot_paint)

	_lot_edges = MultiMeshInstance3D.new()
	_lot_edges.name = "LotEdges"
	_lot_edges.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_lot_edges.multimesh = MultiMesh.new()
	_lot_edges.multimesh.transform_format = MultiMesh.TRANSFORM_3D
	_lot_edges.multimesh.use_custom_data = true
	_lot_edges.multimesh.mesh = WorldMaterials.lot_edge_mesh()
	add_child(_lot_edges)

	_site_anchor_overlay = MeshInstance3D.new()
	add_child(_site_anchor_overlay)

	_lot_overlay = MeshInstance3D.new()
	add_child(_lot_overlay)

	_frontage_arrow = MeshInstance3D.new()
	add_child(_frontage_arrow)

	_build_scale_reference()

	_frontage_label = _new_overlay_label("Frontage")
	add_child(_frontage_label)
	_side_street_label = _new_overlay_label("Side street")
	add_child(_side_street_label)
	_side_street_label.visible = false

	_site_surface_label_root = Node3D.new()
	add_child(_site_surface_label_root)

	_site_anchor_label_root = Node3D.new()
	add_child(_site_anchor_label_root)

	_rebuild_overlays()

# ──────────────────────────────────────────────────────────────────────────────
# Public API
# ──────────────────────────────────────────────────────────────────────────────

## Draws the yard hedge rows Rust planned for the document (`[{from: [x, z], to: [x, z]}]` in
## asset-local metres), as boxes of the given hedge (0 low, 1 medium, 2 tall); none for -1.
func set_yard_hedge(rows: Array, hedge: int) -> void:
	var mm := _yard_hedge.multimesh
	if hedge < 0 or rows.is_empty():
		mm.instance_count = 0
		return
	mm.instance_count = 0
	mm.mesh = TreeSpecies.hedge_run_mesh(hedge)
	_yard_hedge.material_override = _yard_hedge_material(hedge)
	mm.instance_count = rows.size()
	var size: Vector2 = TreeSpecies.HEDGE_RUN_SIZES[hedge]
	var height := size.x
	for i in rows.size():
		var from := Vector3(rows[i]["from"][0], 0.0, rows[i]["from"][1])
		var to := Vector3(rows[i]["to"][0], 0.0, rows[i]["to"][1])
		var dir := (to - from).normalized() if from.distance_to(to) > 0.001 else Vector3.RIGHT
		# A lot corner is closed in game by the row that meets it running on by half the
		# hedge's width; both rows run on here, which overlaps unseen inside the corner.
		if bool(rows[i].get("join_from", false)):
			from -= dir * size.y * 0.5
		if bool(rows[i].get("join_to", false)):
			to += dir * size.y * 0.5
		var along := to - from
		mm.set_instance_transform(i, Transform3D(
			Basis(along if along.length() > 0.001 else Vector3.RIGHT, Vector3.UP, dir.cross(Vector3.UP)),
			(from + to) * 0.5 + Vector3.UP * (LOT_PLANE_Y + height * 0.5)))

func _yard_hedge_material(hedge: int) -> StandardMaterial3D:
	if not _yard_hedge_materials.has(hedge):
		var material := TreeSpecies.hedge_run_source_material(hedge).duplicate()
		material.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
		material.albedo_color.a = YARD_HEDGE_ALPHA
		_yard_hedge_materials[hedge] = material
	return _yard_hedge_materials[hedge]

## Temporarily hide editor-only visuals; fixed helper roots avoid walking every anchor/mesh.
func begin_thumbnail_capture() -> Dictionary:
	var visibility := {}
	for helper in [_selection_overlay, _hover_outline, _site_surface_overlay,
		_site_anchor_overlay, _lot_overlay, _frontage_arrow, _ground_grid,
		_scale_reference, _frontage_label, _side_street_label, _site_surface_label_root,
		_site_anchor_label_root, _ghost_root]:
		visibility[helper] = helper.visible
		helper.hide()
	var grid := _ground.material_overlay
	_ground.material_overlay = null
	return {"visibility": visibility, "grid": grid}

## Restore exactly the visibility and grid material present before capture.
func end_thumbnail_capture(state: Dictionary) -> void:
	for helper: Node3D in state.visibility:
		helper.visible = state.visibility[helper]
	_ground.material_overlay = state.grid

## Hide authoring guides and planting washes while preserving the exact editing resources.
func begin_yard_preview() -> Dictionary:
	var state := begin_thumbnail_capture()
	state["hedge_visible"] = _yard_hedge.visible
	state["surface_mesh"] = _site_surface_fill.mesh
	_yard_hedge.hide()
	_build_site_surface_fill(false)
	return state

## Restore the meshes, labels, guides and their previous visibility without rebuilding them.
func end_yard_preview(state: Dictionary) -> void:
	end_thumbnail_capture(state)
	_yard_hedge.visible = state.hedge_visible
	_site_surface_fill.mesh = state.surface_mesh

## Add a GLB, GLTF, or FBX as another building mesh part and return its local AABB.
func add_mesh_part(native_path: String) -> AABB:
	var scene := _load_part_scene(native_path)
	if scene == null:
		return AABB()
	return _append_part(scene, native_path)

## Keep document/preview indices aligned when an authored source cannot be loaded.
func add_missing_mesh_part() -> AABB:
	return _append_part(Node3D.new(), "")

func _append_part(scene: Node3D, native_path: String) -> AABB:
	var part_root := Node3D.new()
	_mesh_instance.add_child(part_root)
	part_root.add_child(scene)
	_mesh_parts.append(part_root)
	var materials := PreviewMaterials.new()
	materials.capture(scene)
	materials.apply(_emission_mode, _emission_strength, _emission_clock, _emission_schedule)
	_part_lod_cache.append({native_path: {"scene": scene, "materials": materials, "triangles": _triangle_count(scene), "picking": _build_pick_geometry(scene)}})
	_active_lod_paths.append(native_path)
	lod_revision += 1
	pick_revision += 1
	visibility_revision += 1
	var aabb := _compute_aabb(scene as Node3D) if scene is Node3D else AABB()
	_mesh_part_aabbs.append(aabb)
	_rebuild_overlays()
	return aabb

## Swap a selected part's preview tier without recentering, rescaling or moving the camera.
## Placement/selection bounds remain those of LOD0, not the simplified tier.
func set_mesh_part_lod(part_index: int, native_path: String) -> bool:
	if part_index < 0 or part_index >= _mesh_parts.size():
		return false
	if _active_lod_paths[part_index] == native_path:
		return true
	if not _cache_lod(part_index, native_path):
		return false
	var cache := _part_lod_cache[part_index]
	if cache.has(_active_lod_paths[part_index]):
		cache[_active_lod_paths[part_index]]["scene"].visible = false
	var tier: Dictionary = cache[native_path]
	tier["scene"].visible = true
	var materials: PreviewMaterials = tier["materials"]
	materials.apply(_emission_mode, _emission_strength, _emission_clock, _emission_schedule)
	_active_lod_paths[part_index] = native_path
	pick_revision += 1
	visibility_revision += 1
	return true

## Preload on document/chain changes, never from the automatic camera-update path.
## Return failed filenames for explicit UI reporting; invalid tiers are not substituted.
func prepare_mesh_part_lods(part_index: int, paths: Array[String]) -> Array[String]:
	var failed: Array[String] = []
	var cache := _part_lod_cache[part_index]
	for path in paths:
		if not _cache_lod(part_index, path):
			failed.append(path)
	for path: String in cache.keys():
		if not paths.has(path):
			cache[path]["scene"].queue_free()
			cache.erase(path)
	lod_revision += 1
	pick_revision += 1
	visibility_revision += 1
	return failed

func _cache_lod(part_index: int, path: String) -> bool:
	if _part_lod_cache[part_index].has(path):
		return true
	var scene := _load_part_scene(path) as Node3D
	if scene == null:
		return false
	scene.visible = false
	scene.process_mode = Node.PROCESS_MODE_DISABLED
	_mesh_parts[part_index].add_child(scene)
	var materials := PreviewMaterials.new()
	materials.capture(scene)
	_part_lod_cache[part_index][path] = {"scene": scene, "materials": materials, "triangles": _triangle_count(scene), "picking": _build_pick_geometry(scene)}
	return true

func _build_pick_geometry(scene: Node) -> RefCounted:
	var picking := PickGeometry.new()
	picking.build(scene)
	pick_build_count += 1
	return picking

## Exact hits against only each part's visible imported LOD, retaining nested node transforms.
func pick_mesh_parts(begin: Vector3, end: Vector3) -> Array[Dictionary]:
	var hits: Array[Dictionary] = []
	for index in _mesh_parts.size():
		var cache := _part_lod_cache[index]
		if not cache.has(_active_lod_paths[index]):
			continue
		var hit: Dictionary = cache[_active_lod_paths[index]]["picking"].intersect(begin, end)
		if not hit.is_empty():
			hit["kind"] = "mesh"
			hit["index"] = index
			hits.append(hit)
	return hits

func pick_ghost(begin: Vector3, end: Vector3) -> Dictionary:
	return _ghost_pick.intersect(begin, end) if _ghost_has_mesh and _ghost_pick != null else {}

## Draw world-space hover segments so the depth buffer clips them behind imported geometry.
func set_hover_outline(points: PackedVector3Array) -> void:
	if points.is_empty():
		_hover_outline.mesh = null
		return
	var mesh := ImmediateMesh.new()
	mesh.surface_begin(Mesh.PRIMITIVE_LINES)
	mesh.surface_set_color(Color(0.2, 0.95, 1.0))
	for point in points:
		mesh.surface_add_vertex(to_local(point))
	mesh.surface_end()
	mesh.surface_set_material(0, _new_overlay_material())
	_hover_outline.mesh = mesh

## Current visible site label, without stale nodes awaiting queue_free after a guide rebuild.
func site_label(kind: String, index: int) -> Label3D:
	var labels := _site_anchor_labels if kind == "anchor" else _site_surface_labels
	return labels[index] if index >= 0 and index < labels.size() else null

func _site_labels_ready() -> void:
	# Label3D computes glyph bounds deferred; refresh hover once those bounds are available.
	pick_revision += 1

func mesh_part_lod_path(index: int) -> String:
	return _active_lod_paths[index]

func mesh_part_materials(index: int) -> PreviewMaterials:
	return _part_lod_cache[index].get(_active_lod_paths[index], {}).get("materials")

## Apply resolved scheme bindings to every cached tier without touching geometry or picking.
func set_colour_scheme(key: String, bindings: Array, textures: Dictionary, invalidate: bool = false) -> void:
	var grouped := {}
	for binding: Dictionary in bindings:
		var target := int(binding["part"])
		var path := str(binding["path"])
		if not grouped.has(target):
			grouped[target] = {}
		if not grouped[target].has(path):
			grouped[target][path] = {}
		var channels := {}
		for channel: String in binding["textures"]:
			channels[channel] = textures[str(binding["textures"][channel])]
		grouped[target][path][str(binding["material"])] = channels
	for index in _part_lod_cache.size():
		for path: String in _part_lod_cache[index]:
			var materials: PreviewMaterials = _part_lod_cache[index][path]["materials"]
			if invalidate:
				materials.clear_schemes()
			materials.set_scheme(key, grouped.get(index, {}).get(path, {}))
			materials.apply(_emission_mode, _emission_strength, _emission_clock, _emission_schedule)

func mesh_part_triangles(index: int) -> int:
	var cache := _part_lod_cache[index]
	return int(cache[_active_lod_paths[index]]["triangles"]) if cache.has(_active_lod_paths[index]) else 0

func mesh_part_transform(index: int) -> Transform3D:
	return _mesh_parts[index].global_transform

func _triangle_count(node: Node) -> int:
	var count := 0
	# Runtime GLTF/FBX imports produce ArrayMesh surfaces; no vertex-array copies needed.
	if node is MeshInstance3D and node.mesh is ArrayMesh:
		var mesh: ArrayMesh = node.mesh
		for surface in mesh.get_surface_count():
			var vertices := mesh.surface_get_array_index_len(surface)
			if vertices == 0:
				vertices = mesh.surface_get_array_len(surface)
			match mesh.surface_get_primitive_type(surface):
				Mesh.PRIMITIVE_TRIANGLES:
					count += vertices / 3
				Mesh.PRIMITIVE_TRIANGLE_STRIP:
					count += maxi(0, vertices - 2)
	for child in node.get_children():
		count += _triangle_count(child)
	return count

## Override emission on preview-owned materials only, including subsequently loaded tiers.
func set_preview_emission(mode: int, strength: float, clock: Vector2 = Vector2(12, 45), schedule: Vector4 = Vector4(4, 24.5, 6, 1)) -> void:
	_emission_mode = mode
	_emission_strength = strength
	_emission_clock = clock
	_emission_schedule = schedule
	for index in _mesh_parts.size():
		var materials := mesh_part_materials(index)
		if materials != null:
			materials.apply(mode, strength, clock, schedule)
	if _ghost_materials != null:
		_ghost_materials.apply(mode, strength, clock, schedule)

func mesh_part_count() -> int:
	return _mesh_parts.size()

func _load_part_scene(native_path: String) -> Node:
	lod_import_count += 1
	if not FileAccess.file_exists(native_path):
		return null
	var ext := native_path.get_extension().to_lower()
	var doc: GLTFDocument
	var state: GLTFState
	if ext == "fbx":
		doc = FBXDocument.new()
		state = FBXState.new()
	else:
		doc = GLTFDocument.new()
		state = GLTFState.new()
	var err := doc.append_from_file(native_path, state)
	if err != OK:
		push_warning("BuildingPreview: failed to load '%s' (error %d)" % [native_path, err])
		return null
	return doc.generate_scene(state)

## Update one mesh part's local transform; batches rebuild selection once after all members.
func set_mesh_part_transform(
	part_index: int,
	position: Vector3,
	yaw_degrees: float,
	scale_value: float,
	pivot_offset: Vector3 = Vector3.ZERO,
	refresh_selection: bool = true
) -> void:
	if part_index < 0 or part_index >= _mesh_parts.size():
		return
	var root := _mesh_parts[part_index]
	root.rotation_degrees = Vector3(0.0, yaw_degrees, 0.0)
	var scale := maxf(0.001, scale_value)
	root.scale = Vector3.ONE * scale
	var pivot := Basis(Vector3.UP, deg_to_rad(yaw_degrees)) * (pivot_offset * scale)
	root.position = position + pivot
	lod_revision += 1
	pick_revision += 1
	visibility_revision += 1
	if refresh_selection:
		_build_selection_overlay()

## Mark the selected mesh parts with corner handles in the preview.
func set_selected_mesh_parts(indices: Array, active_index: int = -1) -> void:
	_selected_mesh_part_indices.clear()
	for raw_index in indices:
		var index := int(raw_index)
		if index >= 0 and index < _mesh_parts.size() and not _selected_mesh_part_indices.has(index):
			_selected_mesh_part_indices.append(index)
	_selected_mesh_part_indices.sort()
	_active_mesh_part_index = active_index if _selected_mesh_part_indices.has(active_index) else -1
	_build_selection_overlay()

## Why the validator rejects parking anchor `index`, or "" when it is accepted.
func parking_rejection(index: int) -> String:
	return str(_parking_rejections.get(index, ""))

## Why loading bay `index` publishes no dock where that does not block export, or "".
func parking_note(index: int) -> String:
	return str(_parking_notes.get(index, ""))

## Replace the lot check's results the site overlay draws: rejected spots and loading bays with
## their failed shapes, notes, dock routes and passages.
func set_parking_diagnostics(payload: Dictionary) -> void:
	_parking_rejections.clear()
	_parking_rejection_shapes.clear()
	_parking_notes.clear()
	_dock_routes.clear()
	_dock_ways.clear()
	_parking_rejection_legs.clear()
	_car_spots.clear()
	_parking_rejection_routes.clear()
	for issue: Dictionary in payload.get("rejected", []) + payload.get("dock_rejected", []):
		if not bool(issue.get("blocks", true)):
			_parking_notes[int(issue["anchor"])] = str(issue["reason"])
			continue
		_parking_rejections[int(issue["anchor"])] = str(issue["reason"])
		if issue.get("shape") is Array:
			_parking_rejection_shapes[int(issue["anchor"])] = issue["shape"]
		if issue.get("leg") is Array:
			_parking_rejection_legs[int(issue["anchor"])] = issue["leg"]
		if issue.get("route") is Array:
			_parking_rejection_routes[int(issue["anchor"])] = issue["route"]
	for spot: Dictionary in payload.get("spots", []):
		_car_spots[int(spot["anchor"])] = spot
	for dock: Dictionary in payload.get("docks", []):
		_dock_routes[int(dock["anchor"])] = dock["route"]
		if dock.has("route_in"):
			_dock_ways[int(dock["anchor"])] = dock
	_passages = payload.get("passages", [])
	_footprints = payload.get("footprints", [])
	_corner = payload.get("corner", {})
	_set_lot_paint(PackedFloat32Array(payload.get("paint_rows", [])))
	_set_lot_edges(PackedFloat32Array(payload.get("edge_rows", [])))

# The game's bay paint of the accepted spots and docks (`PARK-30`): the placed lots' own instance
# rows, built in Rust for the flat lot, raised onto the paving's preview fill.
func _set_lot_paint(rows: PackedFloat32Array) -> void:
	var count := rows.size() / 12
	_lot_paint.multimesh.instance_count = count
	if count > 0:
		_lot_paint.multimesh.buffer = rows
	_lot_paint.position.y = SITE_SURFACE_FILL_Y

# The game's paving edges of the lot (`RENDER-83`): the placed lots' own planner and rows (16
# floats a piece: the pose, then the mitres, flags and kind), built in Rust for the flat lot
# with the assumed street as its road, standing on the paving's preview fill as the paint does.
func _set_lot_edges(rows: PackedFloat32Array) -> void:
	var count := rows.size() / 16
	_lot_edges.multimesh.instance_count = count
	if count > 0:
		_lot_edges.multimesh.buffer = rows
	_lot_edges.position.y = _lot_paint.position.y

## Parking anchor `index`'s accepted spot as last proven (`PARK-24`): {"route", "kind",
## "envelopes"} in asset-local XZ, or {} when it is rejected.
func car_spot(index: int) -> Dictionary:
	return _car_spots.get(index, {})

## Draws every accepted car spot's route faintly, or only the selected spot's (`PARK-24`).
func set_car_routes_visible(visible: bool) -> void:
	_car_routes_visible = visible
	_build_site_anchor_overlay()

## Replaces the drawn walk plan (`PARK-40`): the payload of `AssetAuthoringPolicy.foot_ways_json`,
## or {} to draw none.
func set_foot_ways(payload: Dictionary) -> void:
	_foot_ways = payload
	_build_site_anchor_overlay()

## The walk plan last drawn (`PARK-40`), {} when Foot ways is off.
func foot_ways() -> Dictionary:
	return _foot_ways

## Parking anchor `index`'s drawn route (`PARK-26`): its spot's route, or the route a rejected spot
## was last tried along, or [].
func car_way(index: int) -> Array:
	return _car_spots.get(index, {}).get("route", _parking_rejection_routes.get(index, []))

## Loading bay `index`'s drive-through as last proven, {"route_in", "route_out", "envelopes"} in
## asset-local XZ, or {} when it has none or is rejected.
func dock_way(index: int) -> Dictionary:
	return _dock_ways.get(index, {})

## Shows the name of the site object under the cursor; other names show only when selected or
## rejected. `kind` is "anchor" or "surface", or "" for none.
func set_label_hover(kind: String, index: int) -> void:
	var key := "%s:%d" % [kind, index] if not kind.is_empty() else ""
	if key == _hovered_label_key:
		return
	_hovered_label_key = key
	_apply_site_label_visibility()

func _apply_site_label_visibility() -> void:
	for index in _site_anchor_labels.size():
		var shown := _selected_site_anchor_indices.has(index) or _parking_rejections.has(index) or _hovered_label_key == "anchor:%d" % index
		_site_anchor_labels[index].visible = shown
	for index in _site_surface_labels.size():
		if _site_surface_labels[index] != null:
			_site_surface_labels[index].visible = index == _selected_site_surface_index or _hovered_label_key == "surface:%d" % index

func set_site_anchors(anchors: Array, selected_indices: Array = [], active_index: int = -1) -> void:
	pick_revision += 1
	visibility_revision += 1
	_site_anchors.clear()
	for anchor in anchors:
		if anchor is Dictionary:
			_site_anchors.append((anchor as Dictionary).duplicate(true))
	_selected_site_anchor_indices.clear()
	for raw_index in selected_indices:
		var index := int(raw_index)
		if index >= 0 and index < _site_anchors.size() and not _selected_site_anchor_indices.has(index):
			_selected_site_anchor_indices.append(index)
	_selected_site_anchor_indices.sort()
	_selected_site_anchor_index = (
		active_index
		if _selected_site_anchor_indices.has(active_index)
		else (-1 if _selected_site_anchor_indices.is_empty() else int(_selected_site_anchor_indices[0]))
	)
	_build_site_anchor_overlay()

## Replace the editor-only authored site surface preview list.
func set_site_surfaces(surfaces: Array, active_index: int = -1) -> void:
	pick_revision += 1
	visibility_revision += 1
	_site_surfaces.clear()
	for surface in surfaces:
		if surface is Dictionary:
			_site_surfaces.append((surface as Dictionary).duplicate(true))
	_selected_site_surface_index = active_index if active_index >= 0 and active_index < _site_surfaces.size() else -1
	_build_site_surface_overlay()

## Switch overlay colours for the editor preview theme.
func set_theme_mode(mode: String) -> void:
	var resolved := mode.strip_edges().to_lower()
	theme_mode = THEME_LIGHT if resolved == THEME_LIGHT else THEME_DARK
	_rebuild_overlays()
	_build_selection_overlay()
	_build_site_surface_overlay()
	_build_site_anchor_overlay()

## Return the eight world-space corners of a mesh part's transformed local AABB.
func mesh_part_world_corners(part_index: int) -> Array[Vector3]:
	var corners: Array[Vector3] = []
	if part_index < 0 or part_index >= _mesh_parts.size() or part_index >= _mesh_part_aabbs.size():
		return corners
	var aabb := _mesh_part_aabbs[part_index]
	if aabb.size.length() < 0.001:
		return corners
	var root := _mesh_parts[part_index]
	for local_corner in _aabb_corners(aabb):
		corners.append(root.to_global(local_corner))
	return corners

## Remove mesh parts by index. Indices may be unsorted; invalid entries are ignored.
func remove_mesh_parts(indices: Array) -> void:
	pick_revision += 1
	visibility_revision += 1
	var resolved: Array[int] = []
	for raw_index in indices:
		var index := int(raw_index)
		if index >= 0 and index < _mesh_parts.size() and not resolved.has(index):
			resolved.append(index)
	resolved.sort()
	for i in range(resolved.size() - 1, -1, -1):
		var index := resolved[i]
		var part := _mesh_parts[index]
		_mesh_parts.remove_at(index)
		_part_lod_cache.remove_at(index)
		_active_lod_paths.remove_at(index)
		_mesh_part_aabbs.remove_at(index)
		if is_instance_valid(part):
			part.queue_free()
	set_selected_mesh_parts([], -1)
	lod_revision += 1

## Update lot dimensions and rebuild overlays.
func set_lot_size(width_cells: int, depth_cells: int) -> void:
	_width_cells = maxi(1, width_cells)
	_depth_cells = maxi(1, depth_cells)
	_rebuild_overlays()

## Update frontage forward vector and rebuild the arrow.
func set_frontage_forward(fwd: Vector3) -> void:
	frontage_forward = fwd.normalized()
	_rebuild_overlays()

## Preview-only reference; visibility changes never discard its placement or pick cache.
func set_scale_reference_visible(shown: bool) -> void:
	if shown and not _scale_reference_placed:
		_place_scale_reference()
		_scale_reference_placed = true
	_scale_reference.visible = shown
	if not shown:
		set_scale_reference_selected(false)
	pick_revision += 1

func has_scale_reference() -> bool:
	return _scale_reference.is_visible_in_tree()

func set_scale_reference_selected(selected: bool) -> void:
	if scale_reference_selected == selected:
		return
	scale_reference_selected = selected
	_scale_reference.material_override.albedo_color = Color(0.2, 0.95, 1.0) if selected else SCALE_REFERENCE_COLOR
	pick_revision += 1

## The capsule centre is also the origin of its screen-sized selection handle.
func scale_reference_world_position() -> Vector3:
	return _scale_reference.global_position

## Free XZ movement, grounded at a fixed height; no lot bounds or authored-geometry snapping.
func set_scale_reference_world_position(world_pos: Vector3) -> void:
	var local := to_local(world_pos)
	_scale_reference.position = Vector3(local.x, SCALE_REFERENCE_HEIGHT * 0.5, local.z)
	pick_revision += 1

func pick_scale_reference(begin: Vector3, end: Vector3) -> Dictionary:
	return _scale_reference_pick.intersect(begin, end)

## Clear authored geometry and guides, retaining preview-only comparison/reference helpers.
func clear() -> void:
	clear_mesh_parts()
	clear_site_surfaces()
	clear_site_anchors()
	_frontage_arrow.mesh = null
	_frontage_label.visible = false
	_corner = {}
	_side_street_label.visible = false

## Clear only active mesh parts. The explicit comparison ghost remains loaded.
func clear_mesh_parts() -> void:
	pick_revision += 1
	visibility_revision += 1
	_hover_outline.mesh = null
	for child in _mesh_instance.get_children():
		child.queue_free()
	_mesh_parts.clear()
	_part_lod_cache.clear()
	_active_lod_paths.clear()
	lod_revision += 1
	_mesh_part_aabbs.clear()
	_selected_mesh_part_indices.clear()
	_active_mesh_part_index = -1
	if _selection_overlay:
		_selection_overlay.mesh = null

## Clear only editor-only authored site surfaces and their overlay.
func clear_site_surfaces() -> void:
	pick_revision += 1
	visibility_revision += 1
	_site_surfaces.clear()
	_selected_site_surface_index = -1
	if _site_surface_fill:
		_site_surface_fill.mesh = null
	if _site_surface_overlay:
		_site_surface_overlay.mesh = null
	_clear_site_surface_labels()

## Clear only editor-only site anchors and their overlay.
func clear_site_anchors() -> void:
	pick_revision += 1
	visibility_revision += 1
	_site_anchors.clear()
	_selected_site_anchor_indices.clear()
	_selected_site_anchor_index = -1
	if _site_anchor_overlay:
		_site_anchor_overlay.mesh = null
	_clear_site_anchor_labels()

## Load an explicit comparison ghost without changing the active preview mesh.
func load_ghost(native_path: String, scale_value: float, width_cells: int, depth_cells: int) -> bool:
	var ext := native_path.get_extension().to_lower()
	var doc: GLTFDocument
	var state: GLTFState
	if ext == "fbx":
		doc = FBXDocument.new()
		state = FBXState.new()
	else:
		doc = GLTFDocument.new()
		state = GLTFState.new()
	var err := doc.append_from_file(native_path, state)
	if err != OK:
		push_warning("BuildingPreview: failed to load ghost '%s' (error %d)" % [native_path, err])
		return false

	var scene: Node = doc.generate_scene(state)
	if not scene:
		return false
	clear_ghost()
	_ghost_root.add_child(scene)
	_ghost_root.scale = Vector3.ONE * maxf(0.001, scale_value)
	_ghost_lot_width = maxi(1, width_cells) * CELL_M
	_ghost_lot_depth = maxi(1, depth_cells) * CELL_M
	if scene is Node3D:
		_ghost_aabb = _compute_aabb(scene as Node3D)
	else:
		_ghost_aabb = AABB(
			Vector3(-_ghost_lot_width * 0.5, 0.0, -_ghost_lot_depth * 0.5),
			Vector3(_ghost_lot_width, CELL_M, _ghost_lot_depth)
		)
	if _ghost_aabb.size.length() < 0.001:
		_ghost_aabb = AABB(
			Vector3(-_ghost_lot_width * 0.5, 0.0, -_ghost_lot_depth * 0.5),
			Vector3(_ghost_lot_width, CELL_M, _ghost_lot_depth)
		)
	_ghost_has_mesh = true
	_ghost_pick = _build_pick_geometry(scene)
	pick_revision += 1
	_apply_ghost_material(scene)
	_ghost_materials = PreviewMaterials.new()
	_ghost_materials.capture(scene)
	_ghost_materials.apply(_emission_mode, _emission_strength, _emission_clock, _emission_schedule)
	_position_ghost()
	return true

## Current ghost root position in world space.
func get_ghost_world_position() -> Vector3:
	return _ghost_root.global_position

## Move the ghost root on the XZ plane while keeping it grounded.
func set_ghost_world_position(world_pos: Vector3) -> void:
	pick_revision += 1
	var local := to_local(world_pos)
	_ghost_root.position = Vector3(local.x, 0.0, local.z)

## Returns whether an explicit comparison ghost is loaded.
func has_ghost() -> bool:
	return _ghost_has_mesh

## Clear the explicit comparison ghost.
func clear_ghost() -> void:
	_ghost_pick = null
	_ghost_materials = null
	pick_revision += 1
	for child in _ghost_root.get_children():
		child.queue_free()
	_ghost_lot_width = 0.0
	_ghost_lot_depth = 0.0
	_ghost_aabb = AABB()
	_ghost_has_mesh = false

func _position_ghost() -> void:
	if not _ghost_has_mesh:
		return
	var gap := CELL_M
	var offset_x := -(_ghost_lot_width * 0.5 + gap + _width_cells * CELL_M * 0.5)
	_ghost_root.position = Vector3(offset_x, 0.0, 0.0)

# Tint preview-owned copies; keep textures, lighting, depth and authored glass/cutouts.
# Multiplication preserves albedo contrast and alpha instead of adding a translucent veil.
func _apply_ghost_material(node: Node) -> void:
	if node is MeshInstance3D:
		var mi := node as MeshInstance3D
		for surf in mi.get_surface_override_material_count():
			var orig: Material = mi.get_active_material(surf)
			if orig != null and not orig is BaseMaterial3D:
				continue
			var mat: BaseMaterial3D = orig.duplicate() if orig != null else StandardMaterial3D.new()
			mat.albedo_color *= GHOST_TINT
			mi.set_surface_override_material(surf, mat)
	for child in node.get_children():
		_apply_ghost_material(child)

# ──────────────────────────────────────────────────────────────────────────────
# Scale reference: constructed once, independent of authored overlay rebuilds.
# ──────────────────────────────────────────────────────────────────────────────

func _build_scale_reference() -> void:
	var capsule := CapsuleMesh.new()
	capsule.radius = 0.2
	capsule.height = SCALE_REFERENCE_HEIGHT
	capsule.radial_segments = 16
	capsule.rings = 4

	var mat := StandardMaterial3D.new()
	mat.albedo_color = SCALE_REFERENCE_COLOR
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	_scale_reference = MeshInstance3D.new()
	_scale_reference.mesh = capsule
	_scale_reference.material_override = mat
	_scale_reference.position.y = SCALE_REFERENCE_HEIGHT * 0.5
	_scale_reference.visible = false
	add_child(_scale_reference)
	_scale_reference_pick = _build_pick_geometry(_scale_reference)

func _place_scale_reference() -> void:
	# Place at the right corner of the frontage edge, just outside the lot.
	var w := _width_cells * CELL_M
	var d := _depth_cells * CELL_M
	var fwd := frontage_forward

	var edge_center: Vector3
	var along_edge: Vector3
	var edge_half: float

	if abs(fwd.x) >= abs(fwd.z):
		edge_center = Vector3(sign(fwd.x) * w * 0.5, 0.0, 0.0)
		along_edge  = Vector3(0.0, 0.0, 1.0)
		edge_half   = d * 0.5
	else:
		edge_center = Vector3(0.0, 0.0, sign(fwd.z) * d * 0.5)
		along_edge  = Vector3(1.0, 0.0, 0.0)
		edge_half   = w * 0.5

	# Right corner of the frontage edge, one step outside the lot.
	var corner := edge_center + along_edge * (edge_half + 1.5)
	_scale_reference.position = Vector3(corner.x, SCALE_REFERENCE_HEIGHT * 0.5, corner.z)

# ──────────────────────────────────────────────────────────────────────────────
# Overlay builders
# ──────────────────────────────────────────────────────────────────────────────

func _rebuild_overlays() -> void:
	_build_lot_plane()
	_build_ground_grid()
	_build_lot_wireframe()
	_build_frontage_arrow()
	_build_site_surface_overlay()

func _is_light_theme() -> bool:
	return theme_mode == THEME_LIGHT

func _grid_color() -> Color:
	return Color(0.43, 0.47, 0.51, 0.20) if _is_light_theme() else Color(0.56, 0.60, 0.66, 0.18)

func _lot_color() -> Color:
	return Color(0.35, 0.43, 0.49, 0.9) if _is_light_theme() else Color(0.64, 0.73, 0.79, 0.85)

func _frontage_color() -> Color:
	return Color(0.47, 0.32, 0.72) if _is_light_theme() else Color(0.77, 0.64, 1.0)

func _entrance_color() -> Color:
	return Color(0.10, 0.46, 0.33) if _is_light_theme() else Color(0.46, 0.88, 0.68)

func _driveway_color() -> Color:
	return Color(0.08, 0.44, 0.52) if _is_light_theme() else Color(0.44, 0.82, 0.89)

func _parking_color() -> Color:
	return Color(0.25, 0.40, 0.73) if _is_light_theme() else Color(0.56, 0.73, 1.0)

func _loading_color() -> Color:
	return Color(0.62, 0.35, 0.10) if _is_light_theme() else Color(0.96, 0.71, 0.40)

func _selected_anchor_color() -> Color:
	return Color(0.68, 0.40, 0.06) if _is_light_theme() else Color(1.0, 0.84, 0.40)

# A planting area is lawn, not paving: a translucent green wash over the preview ground.
func _planting_fill_material() -> StandardMaterial3D:
	if _planting_fill == null:
		_planting_fill = StandardMaterial3D.new()
		_planting_fill.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
		_planting_fill.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
		# Authored outlines may wind either way, so their triangles may face down.
		_planting_fill.cull_mode = BaseMaterial3D.CULL_DISABLED
		_planting_fill.albedo_color = Color(0.45, 0.8, 0.3, 0.35)
	return _planting_fill

func _site_surface_color(material: String) -> Color:
	if material in PLANTING_KINDS:
		return Color(0.18, 0.42, 0.14) if _is_light_theme() else Color(0.55, 0.85, 0.45)
	match material:
		"asphalt":
			return Color(0.38, 0.45, 0.49) if _is_light_theme() else Color(0.63, 0.70, 0.75)
		"concrete":
			return Color(0.46, 0.50, 0.51) if _is_light_theme() else Color(0.76, 0.79, 0.79)
		_:
			return Color(0.45, 0.45, 0.42, 1.0)

## A planting area's label sits on the lawn it tints, so it takes a near-white (dark theme) or
## near-black (light theme) tone of the green instead of the green itself.
func _site_surface_label_color(material: String, area_color: Color) -> Color:
	if material in PLANTING_KINDS:
		return Color(0.08, 0.20, 0.06) if _is_light_theme() else Color(0.92, 1.0, 0.86)
	return area_color

func _label_outline_color() -> Color:
	return Color(1.0, 1.0, 1.0, 1.0) if _is_light_theme() else Color(0.0, 0.0, 0.0, 1.0)

func _guide_halo_color() -> Color:
	return Color(0.03, 0.04, 0.06, GUIDE_HALO_ALPHA)

func _new_overlay_label(text: String) -> Label3D:
	var label := Label3D.new()
	label.text = text
	label.font_size = 28
	label.pixel_size = LABEL_PIXEL_SIZE
	# Wide enough to read as a halo over the grass, not just an edge.
	label.outline_size = 10
	# Labels draw after the translucent hedge preview, which writes no depth, so it never hides
	# them; opaque geometry such as the house still does through the depth test.
	label.render_priority = 2
	label.outline_render_priority = 1
	label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
	label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	label.visible = false
	return label

func _new_overlay_material(alpha: bool = true) -> StandardMaterial3D:
	var mat := StandardMaterial3D.new()
	if alpha:
		mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	mat.vertex_color_use_as_albedo = true
	mat.cull_mode = BaseMaterial3D.CULL_DISABLED
	return mat

func _style_overlay_label(label: Label3D, text: String, color: Color, position: Vector3) -> void:
	label.text = text
	label.modulate = color
	label.outline_modulate = _label_outline_color()
	label.position = position
	label.visible = true

func _build_lot_plane() -> void:
	if not _lot_plane:
		return
	var w := _width_cells * CELL_M
	var d := _depth_cells * CELL_M
	var vertices := PackedVector3Array([
		Vector3(-w * 0.5, LOT_PLANE_Y, -d * 0.5),
		Vector3(w * 0.5, LOT_PLANE_Y, -d * 0.5),
		Vector3(w * 0.5, LOT_PLANE_Y, d * 0.5),
		Vector3(-w * 0.5, LOT_PLANE_Y, -d * 0.5),
		Vector3(w * 0.5, LOT_PLANE_Y, d * 0.5),
		Vector3(-w * 0.5, LOT_PLANE_Y, d * 0.5),
	])
	var normals := PackedVector3Array()
	normals.resize(vertices.size())
	for i in normals.size():
		normals[i] = Vector3.UP
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = vertices
	arrays[Mesh.ARRAY_NORMAL] = normals
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	# Unpainted lot areas match the surrounding ground; authored yards render above it.
	mesh.surface_set_material(0, WorldMaterials.editor_ground_material())
	_lot_plane.mesh = mesh

func _build_ground_grid() -> void:
	var lot_half_w := _width_cells * CELL_M * 0.5
	var lot_half_d := _depth_cells * CELL_M * 0.5
	_ground.material_overlay.set_shader_parameter("grid_origin", Vector2(-lot_half_w, -lot_half_d))
	var start_x := -lot_half_w
	var start_z := -lot_half_d
	var end_x := lot_half_w
	var end_z := lot_half_d

	var im := ImmediateMesh.new()
	im.surface_begin(Mesh.PRIMITIVE_LINES)
	var color := _grid_color()
	for ix in range(_width_cells + 1):
		var x := start_x + float(ix) * CELL_M
		im.surface_set_color(color)
		im.surface_add_vertex(Vector3(x, LOT_GRID_Y, start_z))
		im.surface_set_color(color)
		im.surface_add_vertex(Vector3(x, LOT_GRID_Y, end_z))
	for iz in range(_depth_cells + 1):
		var z := start_z + float(iz) * CELL_M
		im.surface_set_color(color)
		im.surface_add_vertex(Vector3(start_x, LOT_GRID_Y, z))
		im.surface_set_color(color)
		im.surface_add_vertex(Vector3(end_x, LOT_GRID_Y, z))
	im.surface_end()
	var mat := StandardMaterial3D.new()
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	mat.vertex_color_use_as_albedo = true
	mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	im.surface_set_material(0, mat)
	_ground_grid.mesh = im

func _build_lot_wireframe() -> void:
	var w := _width_cells * CELL_M
	var d := _depth_cells * CELL_M
	var corners := [
		Vector3(-w * 0.5, 0.0,  d * 0.5),
		Vector3( w * 0.5, 0.0,  d * 0.5),
		Vector3( w * 0.5, 0.0, -d * 0.5),
		Vector3(-w * 0.5, 0.0, -d * 0.5),
	]
	var im := ImmediateMesh.new()
	im.surface_begin(Mesh.PRIMITIVE_TRIANGLES)
	var color := _lot_color()
	for i in 4:
		var a: Vector3 = corners[i]
		var b: Vector3 = corners[(i + 1) % 4]
		var direction := (b - a).normalized()
		_draw_editor_line(im, a, b, color, LOT_BORDER_WIDTH_M)
		# Corner brackets identify the lot without competing with its frontage accent.
		_draw_editor_line(im, a, a + direction * 1.0, color, 0.18)
		_draw_editor_line(im, b, b - direction * 1.0, color, 0.18)
	im.surface_end()
	im.surface_set_material(0, _new_overlay_material())
	_lot_overlay.mesh = im

func _build_selection_overlay() -> void:
	if not _selection_overlay:
		return
	if _selected_mesh_part_indices.is_empty():
		_selection_overlay.mesh = null
		return

	var im := ImmediateMesh.new()
	var started := false
	for part_index in _selected_mesh_part_indices:
		var corners := mesh_part_world_corners(part_index)
		if corners.size() != 8:
			continue
		if corners[0].is_equal_approx(corners[7]):
			continue
		if not started:
			im.surface_begin(Mesh.PRIMITIVE_TRIANGLES)
			started = true
		var color := ACTIVE_PART_COLOR if part_index == _active_mesh_part_index else SELECTED_PART_COLOR
		var local_corners: Array[Vector3] = []
		for corner in corners:
			local_corners.append(to_local(corner))
		_draw_selection_corners(im, local_corners, color)
	if not started:
		_selection_overlay.mesh = null
		return
	im.surface_end()

	im.surface_set_material(0, _new_overlay_material())
	_selection_overlay.mesh = im

func _build_site_surface_overlay() -> void:
	if not _site_surface_overlay:
		return
	_clear_site_surface_labels()
	if _site_surfaces.is_empty():
		if _site_surface_fill:
			_site_surface_fill.mesh = null
		_site_surface_overlay.mesh = null
		return

	_build_site_surface_fill()
	_site_surface_labels.resize(_site_surfaces.size())

	var im := ImmediateMesh.new()
	var has_geometry := false
	var material_counts := {}
	for index in _site_surfaces.size():
		var surface := _site_surfaces[index]
		var material := str(surface.get("material", "asphalt"))
		material_counts[material] = int(material_counts.get(material, 0)) + 1
		var vertices := _site_surface_vertices(surface, SITE_SURFACE_GUIDE_Y)
		if vertices.size() < 3:
			continue
		if not has_geometry:
			im.surface_begin(Mesh.PRIMITIVE_TRIANGLES)
			has_geometry = true
		var selected := index == _selected_site_surface_index
		var color := _selected_anchor_color() if selected else _site_surface_color(material)
		for edge in vertices.size():
			if selected:
				_draw_editor_line(im, vertices[edge], vertices[(edge + 1) % vertices.size()], color, ANCHOR_BORDER_WIDTH_M)
			else:
				_draw_dashed_line(
					im,
					vertices[edge],
					vertices[(edge + 1) % vertices.size()],
					color,
					ANCHOR_BORDER_WIDTH_M,
					ANCHOR_DASH_M,
					ANCHOR_GAP_M
				)
		var label := _new_overlay_label(_site_surface_label(surface, material_counts[material]))
		_site_surface_label_root.add_child(label)
		_site_surface_labels[index] = label
		var label_pos := _site_surface_label_position(surface)
		label_pos.y += LABEL_HEIGHT_M
		_style_overlay_label(label, label.text, _site_surface_label_color(material, color), label_pos)
	if not has_geometry:
		_site_surface_overlay.mesh = null
		return
	im.surface_end()

	im.surface_set_material(0, _new_overlay_material())
	_site_surface_overlay.mesh = im
	_apply_site_label_visibility()
	_site_labels_ready.call_deferred()

func _build_site_surface_fill(include_planting: bool = true) -> void:
	if not _site_surface_fill:
		return

	var triangles_by_material := {
		WorldMaterials.MATERIAL_ASPHALT: PackedVector3Array(),
		WorldMaterials.MATERIAL_CONCRETE: PackedVector3Array(),
		PLANTING: PackedVector3Array(),
	}

	for surface in _site_surfaces:
		var material := str(surface.get("material", WorldMaterials.MATERIAL_ASPHALT))
		if material in PLANTING_KINDS:
			if not include_planting:
				continue
			material = PLANTING
		elif not triangles_by_material.has(material):
			material = WorldMaterials.MATERIAL_ASPHALT
		var vertices := _site_surface_vertices(surface, SITE_SURFACE_FILL_Y)
		if vertices.size() < 3:
			continue
		var material_triangles: PackedVector3Array = triangles_by_material[material]
		_append_polygon_triangles(material_triangles, vertices)
		triangles_by_material[material] = material_triangles

	var mesh := ArrayMesh.new()
	for material in [WorldMaterials.MATERIAL_ASPHALT, WorldMaterials.MATERIAL_CONCRETE, PLANTING]:
		var vertices: PackedVector3Array = triangles_by_material[material]
		if vertices.is_empty():
			continue
		var normals := PackedVector3Array()
		normals.resize(vertices.size())
		for i in normals.size():
			normals[i] = Vector3.UP
		var arrays := []
		arrays.resize(Mesh.ARRAY_MAX)
		arrays[Mesh.ARRAY_VERTEX] = vertices
		arrays[Mesh.ARRAY_NORMAL] = normals
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
		mesh.surface_set_material(mesh.get_surface_count() - 1, _planting_fill_material() if material == PLANTING else WorldMaterials.site_surface_material(material))

	_site_surface_fill.mesh = mesh if mesh.get_surface_count() > 0 else null

func _append_polygon_triangles(out: PackedVector3Array, vertices: Array) -> void:
	var indices := _polygon_triangles(vertices)
	for index in range(0, indices.size(), 3):
		# Godot triangulates counterclockwise in XZ; reverse for upward-facing 3D triangles.
		out.append(vertices[indices[index]])
		out.append(vertices[indices[index + 2]])
		out.append(vertices[indices[index + 1]])

func _site_surface_vertices(surface: Dictionary, y: float) -> Array:
	var result := []
	for vertex in PreviewGeometry.surface_vertices(surface):
		result.append(Vector3(vertex.x, y, vertex.y))
	return result

func _site_surface_label_position(surface: Dictionary) -> Vector3:
	var vertices := _site_surface_vertices(surface, SITE_SURFACE_LABEL_Y)
	if vertices.is_empty():
		return Vector3.ZERO
	var center := Vector3.ZERO
	for vertex in vertices:
		center += vertex
	return center / float(vertices.size())

func _site_surface_label(surface: Dictionary, material_index: int) -> String:
	var name := str(surface.get("name", "")).strip_edges()
	var material := _site_surface_label_prefix(str(surface.get("material", "")))
	if not name.is_empty():
		return "%s: %s" % [material, name]
	return "%s %d" % [material, material_index]

func _site_surface_label_prefix(material: String) -> String:
	if material in PLANTING_KINDS:
		return "Planting: " + material
	match material:
		"asphalt":
			return "Asphalt"
		"concrete":
			return "Concrete"
		_:
			return "Surface"

func _build_site_anchor_overlay() -> void:
	if not _site_anchor_overlay:
		return
	_clear_site_anchor_labels()
	_place_side_street_label()
	if _site_anchors.is_empty() and _passages.is_empty() and _corner.is_empty() and _footprints.is_empty():
		_site_anchor_overlay.mesh = null
		return

	var im := ImmediateMesh.new()
	im.surface_begin(Mesh.PRIMITIVE_TRIANGLES)
	var type_counts := {}
	for index in _site_anchors.size():
		var anchor := _site_anchors[index]
		var anchor_type := str(anchor.get("anchor_type", ""))
		var pos := _preview_anchor_position(anchor)
		var forward := _preview_anchor_forward(anchor)
		var side := Vector3(-forward.z, 0.0, forward.x)
		var width := maxf(0.1, _preview_anchor_number(anchor, "width_m", 2.0))
		var length := maxf(0.0, _preview_anchor_number(anchor, "length_m", 0.0))
		var y := pos.y + 0.12
		var base := Vector3(pos.x, y, pos.z)
		var color := Color(1.0, 0.2, 0.15) if _parking_rejections.has(index) else _site_anchor_color(anchor_type)
		var selected := _selected_site_anchor_indices.has(index)
		var fill_alpha := SELECTED_ANCHOR_FILL_ALPHA if selected else ANCHOR_FILL_ALPHA
		if selected:
			color = _selected_anchor_color()
		var fill_color := Color(color.r, color.g, color.b, fill_alpha)
		if anchor_type == "parking" or anchor_type == "loading_bay":
			var half_w := width * 0.5
			var half_l := maxf(0.5, length) * 0.5
			var center := base + forward * half_l
			var corners := [
				center - side * half_w - forward * half_l,
				center + side * half_w - forward * half_l,
				center + side * half_w + forward * half_l,
				center - side * half_w + forward * half_l,
			]
			_draw_quad_fill(im, corners, fill_color)
		elif anchor_type == "driveway":
			var half_w := width * 0.5
			var length_m := maxf(1.5, width * 1.4)
			_draw_quad_fill(im, [
				base - side * half_w,
				base + side * half_w,
				base + side * half_w + forward * length_m,
				base - side * half_w + forward * length_m,
			], fill_color)

	for index in _site_anchors.size():
		var anchor := _site_anchors[index]
		var anchor_type := str(anchor.get("anchor_type", ""))
		type_counts[anchor_type] = int(type_counts.get(anchor_type, 0)) + 1
		var pos := _preview_anchor_position(anchor)
		var forward := _preview_anchor_forward(anchor)
		var side := Vector3(-forward.z, 0.0, forward.x)
		var width := maxf(0.1, _preview_anchor_number(anchor, "width_m", 2.0))
		var length := maxf(0.0, _preview_anchor_number(anchor, "length_m", 0.0))
		var y := pos.y + 0.12
		var base := Vector3(pos.x, y, pos.z)
		var color := Color(1.0, 0.2, 0.15) if _parking_rejections.has(index) else _site_anchor_color(anchor_type)
		var selected := _selected_site_anchor_indices.has(index)
		if selected:
			color = _selected_anchor_color()

		var extent := maxf(0.5, length) if anchor_type in ["parking", "loading_bay"] else maxf(1.5, width * 1.4)
		var arrow_length := minf(clampf(width * 0.7, 0.9, 2.2), extent * 0.7)
		_draw_direction_arrow(im, base + forward * extent * 0.12, forward, arrow_length, minf(width * 0.4, 0.9), color)

		if anchor_type == "parking" or anchor_type == "loading_bay":
			var half_w := width * 0.5
			var half_l := maxf(0.5, length) * 0.5
			var center := base + forward * half_l
			var corners := [
				center - side * half_w - forward * half_l,
				center + side * half_w - forward * half_l,
				center + side * half_w + forward * half_l,
				center - side * half_w + forward * half_l,
			]
			for edge in 4:
				_draw_site_anchor_edge(
					im,
					corners[edge],
					corners[(edge + 1) % 4],
					color,
					selected
				)
		elif anchor_type == "driveway":
			var half_w := width * 0.5
			var length_m := maxf(1.5, width * 1.4)
			_draw_site_anchor_edge(
				im,
				base - side * half_w,
				base - side * half_w + forward * length_m,
				color,
				selected
			)
			_draw_site_anchor_edge(
				im,
				base + side * half_w,
				base + side * half_w + forward * length_m,
				color,
				selected
			)
			_draw_site_anchor_edge(
				im,
				base - side * half_w + forward * length_m,
				base + side * half_w + forward * length_m,
				color,
				selected
			)
		var label := _new_overlay_label(_site_anchor_label(anchor, type_counts[anchor_type]))
		# The full reason is in the hover line and the inspector; a long one here overlaps
		# and hides the neighbouring spots.
		if _parking_rejections.has(index):
			label.text += " · rejected"
		elif anchor_type == "loading_bay" and str(anchor.get("stand", "")) == "tail_in":
			label.text += " · backs in"
		_site_anchor_label_root.add_child(label)
		_site_anchor_labels.append(label)
		var label_pos := base + forward * maxf(1.25, width * 0.6) + Vector3(0.0, LABEL_HEIGHT_M, 0.0)
		_style_overlay_label(label, label.text, color, label_pos)
	# The selected spot's failed drive-in shape, so the rejection shows where it fails.
	var failed = _parking_rejection_shapes.get(_selected_site_anchor_index)
	if failed is Array and failed.size() == 4:
		var y := _preview_anchor_position(_site_anchors[_selected_site_anchor_index]).y + 0.14
		for corner in 4:
			var a: Array = failed[corner]
			var b: Array = failed[(corner + 1) % 4]
			_draw_dashed_line(im, Vector3(a[0], y, a[1]), Vector3(b[0], y, b[1]), Color(1.0, 0.2, 0.15), ANCHOR_BORDER_WIDTH_M, ANCHOR_DASH_M, ANCHOR_GAP_M)
	_draw_car_routes(im)
	_draw_foot_ways(im)
	# The selected loading bay's proven route, from its gate's road connection to its centre, or
	# its whole drive-through: the way in, the way out and the truck's envelope at each bend.
	var route = _dock_routes.get(_selected_site_anchor_index)
	var way: Dictionary = _dock_ways.get(_selected_site_anchor_index, {})
	if route is Array:
		var y := _preview_anchor_position(_site_anchors[_selected_site_anchor_index]).y + DOCK_ROUTE_Y_M
		_draw_polyline(im, way.get("route_in", route), y, DOCK_ROUTE_COLOR)
		_draw_polyline(im, way.get("route_out", []), y + 0.01, DOCK_WAY_OUT_COLOR)
		for envelope: Array in way.get("envelopes", []):
			for corner in 4:
				var a: Array = envelope[corner]
				var b: Array = envelope[(corner + 1) % 4]
				_draw_dashed_line(im, Vector3(a[0], y, a[1]), Vector3(b[0], y, b[1]), DOCK_ROUTE_COLOR, ANCHOR_BORDER_WIDTH_M, ANCHOR_DASH_M, ANCHOR_GAP_M)
	# The leg of a rejected way the reason names.
	var leg = _parking_rejection_legs.get(_selected_site_anchor_index)
	if leg is Array:
		var y := _preview_anchor_position(_site_anchors[_selected_site_anchor_index]).y + 0.18
		_draw_thick_line(im, Vector3(leg[0][0], y, leg[0][1]), Vector3(leg[1][0], y, leg[1][1]), Color(1.0, 0.2, 0.15), DOCK_ROUTE_WIDTH_M)
	_draw_waypoints(im)
	_draw_standing_truck(im)
	_draw_passages(im)
	_draw_footprints(im)
	_draw_corner(im)
	im.surface_end()

	im.surface_set_material(0, _new_overlay_material())
	_site_anchor_overlay.mesh = im
	_apply_site_label_visibility()
	_site_labels_ready.call_deferred()

# Car spots' routes (`PARK-24`), from the gate's road connection to the spot's centre, dashed as
# every automatic route is and solid when the spot has its own (`PARK-26`): every spot's faintly
# when shown, the selected spot's bold with the turn squares its proof checked, and a rejected
# selected spot's last tried route in red.
func _draw_car_routes(im: ImmediateMesh) -> void:
	var selected := _selected_site_anchor_index
	if _car_routes_visible:
		for index: int in _car_spots:
			if index != selected and index < _site_anchors.size():
				var y := _preview_anchor_position(_site_anchors[index]).y + DOCK_ROUTE_Y_M
				_draw_car_route(im, _car_spots[index], y, CAR_ROUTE_FAINT_COLOR, CAR_ROUTE_FAINT_WIDTH_M)
	if selected < 0 or selected >= _site_anchors.size():
		return
	var y := _preview_anchor_position(_site_anchors[selected]).y + DOCK_ROUTE_Y_M
	var spot: Dictionary = _car_spots.get(selected, {})
	if not spot.is_empty():
		_draw_car_route(im, spot, y, CAR_ROUTE_COLOR, CAR_ROUTE_WIDTH_M)
		for envelope: Array in spot.get("envelopes", []):
			for corner in 4:
				var a: Array = envelope[corner]
				var b: Array = envelope[(corner + 1) % 4]
				_draw_dashed_line(im, Vector3(a[0], y, a[1]), Vector3(b[0], y, b[1]), CAR_ROUTE_COLOR, ANCHOR_BORDER_WIDTH_M, ANCHOR_DASH_M, ANCHOR_GAP_M)
	var tried = _parking_rejection_routes.get(selected)
	if tried is Array:
		_draw_dashed_polyline(im, tried, y, Color(1.0, 0.2, 0.15), CAR_ROUTE_WIDTH_M)

# A spot's car route: the line its car is drawn along, each bend an arc (`drawn`, `PARK-29`),
# dashed for an automatic route and solid for the spot's own, over its stored route as a fainter
# thin guide where the two differ.
func _draw_car_route(im: ImmediateMesh, spot: Dictionary, y: float, color: Color, width_m: float) -> void:
	var drawn: Array = spot.get("drawn", spot["route"])
	if drawn.size() != spot["route"].size():
		_draw_polyline_width(im, spot["route"], y, Color(color, color.a * 0.4), width_m * 0.5)
	if str(spot.get("kind", "")) != "yours":
		_draw_dashed_polyline(im, drawn, y, color, width_m)
		return
	_draw_polyline_width(im, drawn, y, color, width_m)

# The walk plan (`PARK-40`), as Rust returned it: each entrance's way bold, each parking place's
# ways faint (dashed to the door), and the straight line in red where an entrance has no way.
func _draw_foot_ways(im: ImmediateMesh) -> void:
	for stop: Dictionary in _foot_ways.get("stops", []):
		var street = stop.get("street")
		if street is Dictionary:
			_draw_polyline_width(im, street["points"], FOOT_WAY_Y_M, FOOT_STOP_WAY_COLOR, FOOT_STOP_WAY_WIDTH_M)
		for owner: Dictionary in stop.get("owners", []):
			_draw_dashed_polyline(im, owner["points"], FOOT_WAY_Y_M, FOOT_STOP_WAY_COLOR, FOOT_STOP_WAY_WIDTH_M)
	for entry: Dictionary in _foot_ways.get("entry_points", []):
		var way = entry.get("way")
		if way is Dictionary:
			_draw_polyline_width(im, way["points"], FOOT_WAY_Y_M, FOOT_WAY_COLOR, FOOT_WAY_WIDTH_M)
		else:
			_draw_polyline_width(im, [entry["door"], entry["station"]], FOOT_WAY_Y_M, FOOT_NO_WAY_COLOR, FOOT_WAY_WIDTH_M)

func _draw_polyline_width(im: ImmediateMesh, points: Array, y: float, color: Color, width_m: float) -> void:
	for point in points.size() - 1:
		var a: Array = points[point]
		var b: Array = points[point + 1]
		_draw_thick_line(im, Vector3(a[0], y, a[1]), Vector3(b[0], y, b[1]), color, width_m)

func _draw_dashed_polyline(im: ImmediateMesh, points: Array, y: float, color: Color, width_m: float) -> void:
	for point in points.size() - 1:
		var a: Array = points[point]
		var b: Array = points[point + 1]
		_draw_dashed_line(im, Vector3(a[0], y, a[1]), Vector3(b[0], y, b[1]), color, width_m, CAR_ROUTE_DASH_M, CAR_ROUTE_GAP_M)

func _draw_polyline(im: ImmediateMesh, points: Array, y: float, color: Color) -> void:
	for point in points.size() - 1:
		var a: Array = points[point]
		var b: Array = points[point + 1]
		_draw_thick_line(im, Vector3(a[0], y, a[1]), Vector3(b[0], y, b[1]), color, DOCK_ROUTE_WIDTH_M)

# The truck standing in the selected loading bay, centred in it as the dock's stop is: its body's
# outline and its cab at the bay's far end (nose in) or at its entry (tail in, `PARK-23`).
func _draw_standing_truck(im: ImmediateMesh) -> void:
	_standing_truck = {}
	if _selected_site_anchor_index < 0 or _selected_site_anchor_index >= _site_anchors.size():
		return
	var anchor := _site_anchors[_selected_site_anchor_index]
	if str(anchor.get("anchor_type", "")) != "loading_bay":
		return
	var forward := _preview_anchor_forward(anchor)
	var nose := -forward if str(anchor.get("stand", "")) == "tail_in" else forward
	var side := Vector3(-nose.z, 0.0, nose.x)
	var pos := _preview_anchor_position(anchor)
	var y := pos.y + DOCK_ROUTE_Y_M + 0.02
	var center := Vector3(pos.x, y, pos.z) + forward * maxf(0.5, _preview_anchor_number(anchor, "length_m", 0.0)) * 0.5
	var half_w := TRUCK_BODY_WIDTH_M * 0.5
	var front := center + nose * TRUCK_BODY_LENGTH_M * 0.5
	var back := center - nose * TRUCK_BODY_LENGTH_M * 0.5
	var corners := [back - side * half_w, back + side * half_w, front + side * half_w, front - side * half_w]
	for edge in 4:
		_draw_thick_line(im, corners[edge], corners[(edge + 1) % 4], TRUCK_COLOR, ANCHOR_BORDER_WIDTH_M)
	var cab_back := front - nose * TRUCK_CAB_LENGTH_M
	_draw_quad_fill(im, [cab_back - side * half_w, cab_back + side * half_w, front + side * half_w, front - side * half_w], Color(TRUCK_COLOR, 0.55))
	var cab := (cab_back + front) * 0.5
	_standing_truck = {"anchor": _selected_site_anchor_index, "nose": Vector2(nose.x, nose.z), "cab": Vector2(cab.x, cab.z)}

# The selected loading bay's authored waypoints as small squares, the way in's in the route
# colour and the way out's in its own, so a way shows where it is even while it is rejected.
func _draw_waypoints(im: ImmediateMesh) -> void:
	if _selected_site_anchor_index < 0 or _selected_site_anchor_index >= _site_anchors.size():
		return
	var anchor := _site_anchors[_selected_site_anchor_index]
	var y := _preview_anchor_position(anchor).y + WAYPOINT_Y_M
	for key in ["route_in", "route_out"]:
		var color := DOCK_ROUTE_COLOR if key == "route_in" else DOCK_WAY_OUT_COLOR
		for point in anchor.get(key, []):
			var c := Vector3(float(point[0]), y, float(point[1]))
			var h := 0.35
			_draw_quad_fill(im, [c + Vector3(-h, 0, -h), c + Vector3(h, 0, -h), c + Vector3(h, 0, h), c + Vector3(-h, 0, h)], color)

# Each passage as its dashed ground rectangle with a solid mouth, and a solid far end when it is
# open there too.
func _draw_passages(im: ImmediateMesh) -> void:
	for passage: Dictionary in _passages:
		var corners: Array = passage["corners"]
		var y := 0.14
		for corner in 4:
			var a: Array = corners[corner]
			var b: Array = corners[(corner + 1) % 4]
			_draw_dashed_line(im, Vector3(a[0], y, a[1]), Vector3(b[0], y, b[1]), PASSAGE_COLOR, ANCHOR_BORDER_WIDTH_M, ANCHOR_DASH_M, ANCHOR_GAP_M)
		var mouth := Vector3(float(passage["mouth"][0]), y, float(passage["mouth"][1]))
		var far := Vector3(float(passage["far"][0]), y, float(passage["far"][1]))
		var along := far - mouth
		var across := Vector3(-along.z, 0.0, along.x).normalized()
		# The rectangle's extent across the lane: its diagonal projected on the across axis.
		var diagonal := Vector3(float(corners[2][0]) - float(corners[0][0]), 0.0, float(corners[2][1]) - float(corners[0][1]))
		var half := 0.5 * absf(diagonal.dot(across))
		for end in [mouth, far] if bool(passage.get("through", false)) else [mouth]:
			_draw_thick_line(im, end - across * half, end + across * half, PASSAGE_COLOR, DOCK_ROUTE_WIDTH_M)

# Each part's footprint rings as solid closed outlines: what the lot check and walkers meet.
func _draw_footprints(im: ImmediateMesh) -> void:
	for footprint: Dictionary in _footprints:
		for ring: Array in footprint["rings"]:
			for index in ring.size():
				var a: Array = ring[index]
				var b: Array = ring[(index + 1) % ring.size()]
				_draw_thick_line(im, Vector3(a[0], 0.12, a[1]), Vector3(b[0], 0.12, b[1]), FOOTPRINT_COLOR, ANCHOR_BORDER_WIDTH_M)

# A corner asset's side street, outlined, and the sidewalk's corner rounding and the junction
# stretches, filled faintly and hatched (`ZONE-15`); Rust lays every line.
func _draw_corner(im: ImmediateMesh) -> void:
	if _corner.is_empty():
		return
	var street: Array = _corner["street"]
	for corner in 4:
		var a: Array = street[corner]
		var b: Array = street[(corner + 1) % 4]
		_draw_dashed_line(im, Vector3(a[0], CORNER_Y_M, a[1]), Vector3(b[0], CORNER_Y_M, b[1]), SIDE_STREET_COLOR, ANCHOR_BORDER_WIDTH_M, ANCHOR_DASH_M, ANCHOR_GAP_M)
	var fill := Color(CORNER_HATCH_COLOR, 0.18)
	for quad: Array in _corner["junction"]:
		_draw_quad_fill(im, quad.map(func(p): return Vector3(p[0], CORNER_Y_M, p[1])), fill)
	_draw_polygon_fill(im, (_corner["rounding"] as Array).map(func(p): return Vector3(p[0], CORNER_Y_M, p[1])), fill)
	for line: Array in _corner["hatch"]:
		_draw_thick_line(im, Vector3(line[0][0], CORNER_Y_M, line[0][1]), Vector3(line[1][0], CORNER_Y_M, line[1][1]), CORNER_HATCH_COLOR, LOT_BORDER_WIDTH_M)

func _place_side_street_label() -> void:
	_side_street_label.visible = not _corner.is_empty()
	if _corner.is_empty():
		return
	var street: Array = _corner["street"]
	var centre := Vector3.ZERO
	for p: Array in street:
		centre += Vector3(p[0], 0.0, p[1]) * 0.25
	_style_overlay_label(_side_street_label, "Side street", SIDE_STREET_COLOR, centre + Vector3(0.0, LABEL_HEIGHT_M, 0.0))

func _draw_quad_fill(im: ImmediateMesh, corners: Array, color: Color) -> void:
	if corners.size() != 4:
		return
	im.surface_set_color(color)
	im.surface_add_vertex(corners[0])
	im.surface_set_color(color)
	im.surface_add_vertex(corners[1])
	im.surface_set_color(color)
	im.surface_add_vertex(corners[2])
	im.surface_set_color(color)
	im.surface_add_vertex(corners[0])
	im.surface_set_color(color)
	im.surface_add_vertex(corners[2])
	im.surface_set_color(color)
	im.surface_add_vertex(corners[3])

func _draw_polygon_fill(im: ImmediateMesh, vertices: Array, color: Color) -> void:
	im.surface_set_color(color)
	for index in _polygon_triangles(vertices):
		im.surface_add_vertex(vertices[index])

## Native triangulation is shared by the physical surface and its selection highlight.
## Invalid polygons produce no triangles; never substitute a fan over a concave outline.
func _polygon_triangles(vertices: Array) -> PackedInt32Array:
	var points := PackedVector2Array()
	for vertex: Vector3 in vertices:
		points.append(Vector2(vertex.x, vertex.z))
	return Geometry2D.triangulate_polygon(points) if _authoring_policy.is_valid_site_polygon(points) else PackedInt32Array()

func _draw_thick_line(im: ImmediateMesh, a: Vector3, b: Vector3, color: Color, width_m: float) -> void:
	var dir := b - a
	var side := Vector3(-dir.z, 0.0, dir.x)
	if side.length_squared() < 0.0001:
		side = Vector3.RIGHT
	else:
		side = side.normalized()
	var offset := side * maxf(0.01, width_m) * 0.5
	_draw_quad_fill(im, [
		a - offset,
		a + offset,
		b + offset,
		b - offset,
	], color)

func _draw_direction_arrow(im: ImmediateMesh, base: Vector3, forward: Vector3, length_m: float, width_m: float, color: Color) -> void:
	# Two fixed-size silhouettes: soft dark keyline, then a tapered shaft and split-tone head.
	# Eight triangles total; no outline tessellation, textures or per-frame geometry updates.
	var side := Vector3(-forward.z, 0.0, forward.x)
	_draw_arrow_silhouette(im, base - forward * length_m * 0.025, forward, side, length_m * 1.05, width_m * 1.18, Color(0.03, 0.04, 0.06, 0.65), false)
	_draw_arrow_silhouette(im, base, forward, side, length_m, width_m, color, true)

func _draw_arrow_silhouette(im: ImmediateMesh, base: Vector3, forward: Vector3, side: Vector3, length_m: float, width_m: float, color: Color, shaded: bool) -> void:
	var neck := base + forward * length_m * 0.56
	var tip := base + forward * length_m
	_draw_quad_fill(im, [base - side * width_m * 0.12, base + side * width_m * 0.12,
		neck + side * width_m * 0.17, neck - side * width_m * 0.17], color)
	for sign_value in [-1.0, 1.0]:
		im.surface_set_color(color.lightened(0.14) if shaded and sign_value > 0 else color)
		im.surface_add_vertex(neck)
		im.surface_add_vertex(neck + side * width_m * 0.5 * sign_value)
		im.surface_add_vertex(tip)

func _draw_selection_corners(im: ImmediateMesh, corners: Array[Vector3], color: Color) -> void:
	if corners.size() != 8:
		return
	_draw_selection_corner_segment(im, corners[0], corners[1], color)
	_draw_selection_corner_segment(im, corners[0], corners[2], color)
	_draw_selection_corner_segment(im, corners[0], corners[4], color)
	_draw_selection_corner_segment(im, corners[1], corners[0], color)
	_draw_selection_corner_segment(im, corners[1], corners[3], color)
	_draw_selection_corner_segment(im, corners[1], corners[5], color)
	_draw_selection_corner_segment(im, corners[2], corners[0], color)
	_draw_selection_corner_segment(im, corners[2], corners[3], color)
	_draw_selection_corner_segment(im, corners[2], corners[6], color)
	_draw_selection_corner_segment(im, corners[3], corners[1], color)
	_draw_selection_corner_segment(im, corners[3], corners[2], color)
	_draw_selection_corner_segment(im, corners[3], corners[7], color)
	_draw_selection_corner_segment(im, corners[4], corners[0], color)
	_draw_selection_corner_segment(im, corners[4], corners[5], color)
	_draw_selection_corner_segment(im, corners[4], corners[6], color)
	_draw_selection_corner_segment(im, corners[5], corners[1], color)
	_draw_selection_corner_segment(im, corners[5], corners[4], color)
	_draw_selection_corner_segment(im, corners[5], corners[7], color)
	_draw_selection_corner_segment(im, corners[6], corners[2], color)
	_draw_selection_corner_segment(im, corners[6], corners[4], color)
	_draw_selection_corner_segment(im, corners[6], corners[7], color)
	_draw_selection_corner_segment(im, corners[7], corners[3], color)
	_draw_selection_corner_segment(im, corners[7], corners[5], color)
	_draw_selection_corner_segment(im, corners[7], corners[6], color)

func _draw_selection_corner_segment(
	im: ImmediateMesh,
	corner: Vector3,
	neighbor: Vector3,
	color: Color
) -> void:
	var edge := neighbor - corner
	var length := edge.length()
	if length <= 0.001:
		return
	var target_len := clampf(
		length * SELECTION_CORNER_FRACTION,
		SELECTION_CORNER_MIN_M,
		SELECTION_CORNER_MAX_M
	)
	var segment_len := minf(target_len, length * 0.45)
	_draw_editor_line(
		im,
		corner,
		corner + edge.normalized() * segment_len,
		color,
		SELECTION_BORDER_WIDTH_M,
		false
	)

func _draw_editor_line(
	im: ImmediateMesh,
	a: Vector3,
	b: Vector3,
	color: Color,
	width_m: float,
	with_halo: bool = true
) -> void:
	if with_halo:
		_draw_thick_line(im, a, b, _guide_halo_color(), width_m * GUIDE_HALO_WIDTH_MULT)
	_draw_thick_line(im, a, b, color, width_m)

func _draw_dashed_line(
	im: ImmediateMesh,
	a: Vector3,
	b: Vector3,
	color: Color,
	width_m: float,
	dash_m: float,
	gap_m: float
) -> void:
	var length := a.distance_to(b)
	if length <= 0.001:
		return
	var dir := (b - a) / length
	var cursor := 0.0
	var dash := maxf(0.05, dash_m)
	var gap := maxf(0.02, gap_m)
	while cursor < length:
		var end_distance := minf(cursor + dash, length)
		if end_distance > cursor:
			_draw_editor_line(
				im,
				a + dir * cursor,
				a + dir * end_distance,
				color,
				width_m
			)
		cursor = end_distance + gap

func _draw_site_anchor_edge(
	im: ImmediateMesh,
	a: Vector3,
	b: Vector3,
	color: Color,
	selected: bool
) -> void:
	if selected:
		_draw_editor_line(im, a, b, color, ANCHOR_BORDER_WIDTH_M)
	else:
		_draw_dashed_line(
			im,
			a,
			b,
			color,
			ANCHOR_BORDER_WIDTH_M,
			ANCHOR_DASH_M,
			ANCHOR_GAP_M
		)

func _clear_site_anchor_labels() -> void:
	_site_anchor_labels.clear()
	if not _site_anchor_label_root:
		return
	for child in _site_anchor_label_root.get_children():
		child.queue_free()

func _clear_site_surface_labels() -> void:
	_site_surface_labels.clear()
	if not _site_surface_label_root:
		return
	for child in _site_surface_label_root.get_children():
		child.queue_free()

func _preview_anchor_position(anchor: Dictionary) -> Vector3:
	return PreviewGeometry.vector3(anchor.get("position"))

func _preview_anchor_forward(anchor: Dictionary) -> Vector3:
	return PreviewGeometry.forward(anchor)

func _preview_anchor_number(anchor: Dictionary, key: String, fallback: float) -> float:
	return PreviewGeometry.number(anchor, key, fallback)

func _site_anchor_color(anchor_type: String) -> Color:
	match anchor_type:
		"entrance":
			return _entrance_color()
		"parking":
			return _parking_color()
		"loading_bay":
			return _loading_color()
		"driveway":
			return _driveway_color()
		_:
			return _driveway_color()

func _site_anchor_label(anchor: Dictionary, type_index: int) -> String:
	var name := str(anchor.get("name", "")).strip_edges()
	if not name.is_empty():
		return "%s: %s" % [_site_anchor_label_prefix(str(anchor.get("anchor_type", ""))), name]
	return "%s %d" % [_site_anchor_label_prefix(str(anchor.get("anchor_type", ""))), type_index]

func _site_anchor_label_prefix(anchor_type: String) -> String:
	match anchor_type:
		"entrance":
			return "Entrance"
		"parking":
			return "Parking"
		"loading_bay":
			return "Loading"
		"driveway":
			return "Driveway"
		_:
			return "Anchor"

func _aabb_corners(aabb: AABB) -> Array[Vector3]:
	var p := aabb.position
	var s := aabb.size
	return [
		Vector3(p.x, p.y, p.z),
		Vector3(p.x + s.x, p.y, p.z),
		Vector3(p.x, p.y + s.y, p.z),
		Vector3(p.x + s.x, p.y + s.y, p.z),
		Vector3(p.x, p.y, p.z + s.z),
		Vector3(p.x + s.x, p.y, p.z + s.z),
		Vector3(p.x, p.y + s.y, p.z + s.z),
		Vector3(p.x + s.x, p.y + s.y, p.z + s.z),
	]

func _compute_aabb(node: Node3D) -> AABB:
	var result := AABB()
	var first := true
	for child in node.find_children("*", "MeshInstance3D", true, false):
		var mi := child as MeshInstance3D
		if not mi or not mi.mesh:
			continue
		var rel := Transform3D.IDENTITY
		var cur: Node = mi
		while cur != node and cur != null:
			if cur is Node3D:
				rel = (cur as Node3D).transform * rel
			cur = cur.get_parent()
		var node_aabb := rel * mi.get_aabb()
		if first:
			result = node_aabb
			first = false
		else:
			result = result.merge(node_aabb)
	return result

func _build_frontage_arrow() -> void:
	var w := _width_cells  * CELL_M
	var d := _depth_cells * CELL_M
	var fwd := frontage_forward

	var edge_center: Vector3
	var along_edge: Vector3
	var edge_half: float
	var num_arrows: int

	if abs(fwd.x) >= abs(fwd.z):
		edge_center = Vector3(sign(fwd.x) * w * 0.5, 0.0, 0.0)
		along_edge  = Vector3(0.0, 0.0, 1.0)
		edge_half   = d * 0.5
		num_arrows  = _depth_cells
	else:
		edge_center = Vector3(0.0, 0.0, sign(fwd.z) * d * 0.5)
		along_edge  = Vector3(1.0, 0.0, 0.0)
		edge_half   = w * 0.5
		num_arrows  = _width_cells

	var y         := 0.06
	var color := _frontage_color()

	var im := ImmediateMesh.new()
	im.surface_begin(Mesh.PRIMITIVE_TRIANGLES)
	var a := edge_center - along_edge * edge_half + Vector3(0, y, 0)
	var b := edge_center + along_edge * edge_half + Vector3(0, y, 0)
	_draw_quad_fill(im, [a, b, b + fwd * 0.4, a + fwd * 0.4], Color(color, 0.15))
	_draw_editor_line(im, a, b, color, 0.18)
	# Preserve cell divisions on the edge, but keep the directional glyphs bounded on large lots.
	for i in num_arrows + 1:
		var tick := a + along_edge * CELL_M * i
		_draw_editor_line(im, tick, tick + fwd * 0.38, color, 0.10)
	var arrow_count := mini(num_arrows, FRONTAGE_MAX_ARROWS)
	for i in arrow_count:
		var t := -edge_half + edge_half * 2.0 * (i + 0.5) / arrow_count
		var base := edge_center + along_edge * t + fwd * 0.65 + Vector3(0, y, 0)
		_draw_direction_arrow(im, base, fwd, FRONTAGE_ARROW_LENGTH_M, FRONTAGE_ARROW_WIDTH_M, color)
	im.surface_end()

	im.surface_set_material(0, _new_overlay_material())
	_frontage_arrow.mesh = im
	_style_overlay_label(
		_frontage_label,
		"Frontage",
		color,
		edge_center + fwd * 4.2 + Vector3(0.0, LABEL_HEIGHT_M, 0.0)
	)
