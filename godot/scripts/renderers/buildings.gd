# SPDX-License-Identifier: GPL-3.0-or-later

## Building scene coordinator: pack activation, spatial LOD resources and site visuals.
## Rust selects/batches building tiers; building_lods.gd owns mesh resources and GPU uploads.
extends Node3D

const ModPackConfig = preload("res://scripts/core/mod_pack_config.gd")
const BuildingLods := preload("res://scripts/renderers/building_lods.gd")
const WindowMaterials := preload("res://scripts/renderers/window_materials.gd")
const SceneLightingConfig := preload("res://scripts/core/scene_lighting.gd")
const PerfDebug := preload("res://scripts/core/perf_debug.gd")

@onready var simulation_node = $"../SimulationNode"
@onready var _stream: Node = get_node_or_null("../StreamNode")

var lod_renderer: Node3D
signal reflection_batch_changed(source: GeometryInstance3D)
var site_multimeshes := {}
var _site_catalog := -1
var site_rows_generation: int = -1
# Whether this frame's site frame set transforms (the install ledger's charge).
var _sites_worked := false

func reload_asset_packs() -> void:
	_load_enabled_packs()
	if lod_renderer == null:
		_create_lod_renderer()
	else:
		lod_renderer.reload_resources()
	update_all_buildings()

func _create_lod_renderer() -> void:
	lod_renderer = BuildingLods.new()
	add_child(lod_renderer)
	var placeholder := _create_fallback_mesh()
	var material := StandardMaterial3D.new()
	material.albedo_color = Color.MAGENTA
	material.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	placeholder.surface_set_material(0, material)
	lod_renderer.configure(simulation_node, placeholder)

func _load_enabled_packs() -> void:
	var enabled: Array = ModPackConfig.load_enabled_pack_ids()
	var mods_native := ProjectSettings.globalize_path("user://mods/")
	var warnings: String = simulation_node.load_asset_packs(mods_native, PackedStringArray(enabled))
	if warnings != "":
		for w in warnings.split("\n"):
			if w != "":
				push_warning("Asset pack warning: " + w)

func _ready() -> void:
	_load_enabled_packs()

	_create_lod_renderer()
	_install_site_rows(true)

func update_all_buildings() -> void:
	if lod_renderer != null and is_inside_tree():
		lod_renderer.update(get_viewport().get_camera_3d())
		_install_site_rows(true)

func get_building_mesh_for_asset_part(asset_id: String, part_index: int) -> Mesh:
	return lod_renderer.get_source_mesh(asset_id, part_index) if lod_renderer != null else null

func _create_fallback_mesh() -> ArrayMesh:
	var st := SurfaceTool.new()
	st.begin(Mesh.PRIMITIVE_TRIANGLES)
	var w := 0.45; var d := 0.45; var h := 4.0
	var wall_c := Color(0.9, 0.85, 0.7)
	var roof_c := Color(0.2, 0.4, 0.2)
	var add_face := func(pts: Array, normal: Vector3, color: Color) -> void:
		st.set_color(color); st.set_normal(normal)
		st.add_vertex(pts[0]); st.add_vertex(pts[1]); st.add_vertex(pts[2])
		st.add_vertex(pts[0]); st.add_vertex(pts[2]); st.add_vertex(pts[3])
	var bfl := Vector3(-w, 0, -d); var bfr := Vector3(w, 0, -d)
	var bbr := Vector3(w, 0,  d); var bbl := Vector3(-w, 0,  d)
	var tfl := Vector3(-w, h, -d); var tfr := Vector3(w, h, -d)
	var tbr := Vector3(w, h,  d); var tbl := Vector3(-w, h,  d)
	add_face.call([bfl, bfr, tfr, tfl], Vector3(0, 0, -1), wall_c)
	add_face.call([bfr, bbr, tbr, tfr], Vector3(1, 0,  0), wall_c)
	add_face.call([bbr, bbl, tbl, tbr], Vector3(0, 0,  1), wall_c)
	add_face.call([bbl, bfl, tfl, tbl], Vector3(-1, 0, 0), wall_c)
	add_face.call([tfl, tfr, tbr, tbl], Vector3(0, 1,  0), roof_c)
	var mat := StandardMaterial3D.new()
	mat.vertex_color_use_as_albedo = true
	var mesh := st.commit()
	mesh.surface_set_material(0, mat)
	return mesh

# Negative keys are shared pieces. Positive keys select a catalog part, tier and scheme.
const PIECE_COLORS := ["", "a6a49e", "353437", "c4a070", "969a9e", "967c58", "96ac9e", "a48b69", "ab906a"]
# The heap of earth, the models counted down from the first, and the vehicles by bucket (`draw.rs`).
const HEAP := -9
const FIRST_MODEL := -20
const VEHICLE := -100
const MODELS := "res://assets/models/construction/%s.glb"

static var _site_paint: Material

static func _piece(kind: int) -> BoxMesh:
	var mat := StandardMaterial3D.new()
	mat.albedo_color = Color(PIECE_COLORS[-kind])
	mat.roughness = 0.86
	if kind == -4:
		mat.metallic = 0.6
		mat.roughness = 0.45
	if kind == -6 or kind == -8:
		mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
		mat.albedo_color.a = 0.42 if kind == -6 else 0.25
	var mesh := BoxMesh.new()
	mesh.size = Vector3.ONE
	var shader := WindowMaterials.create(mat)
	mesh.material = WindowMaterials.site_variant(shader, true) if kind == -7 else shader
	return mesh

static func pipeline_prewarm_surfaces() -> Array:
	var net := _piece(-6)
	var sand := _piece(-7)
	return [[net, net.material], [sand, sand.material],
		[BoxMesh.new(), WindowMaterials.site_variant(WindowMaterials.create_building(StandardMaterial3D.new()))]]

# Model `index` of the things on a site, the simple one from further away where there is one.
static func _thing(index: int, tier: int) -> Mesh:
	var path := SimulationNode.get_site_models()[index].split("/")
	var file := path[0] + "_low" if tier > 0 and ResourceLoader.exists(MODELS % (path[0] + "_low")) else path[0]
	var scene: Node = (load(MODELS % file) as PackedScene).instantiate()
	var parts := scene.find_children(path[1] if path.size() > 1 else "*", "MeshInstance3D", true, false)
	var mesh: Mesh = (parts[0] as MeshInstance3D).mesh.duplicate()
	scene.free()
	if _site_paint == null:
		var paint: BaseMaterial3D = mesh.surface_get_material(0)
		paint.vertex_color_use_as_albedo = true
		_site_paint = WindowMaterials.create(paint)
	mesh.surface_set_material(0, _site_paint)
	return mesh

# A heap one metre in radius, uneven round its foot.
static func _heap() -> ArrayMesh:
	const SIDE := 16
	var tool := SurfaceTool.new()
	tool.begin(Mesh.PRIMITIVE_TRIANGLES)
	for z in SIDE + 1:
		for x in SIDE + 1:
			var at := Vector2(x, z) / SIDE * 2.0 - Vector2.ONE
			var foot := 1.0 + 0.12 * sin(at.angle() * 3.0)
			var rough := 0.022 * fposmod(sin(x * 12.99 + z * 78.23) * 43758.5, 1.0) - 0.013
			tool.add_vertex(Vector3(at.x, maxf(0.0, (1.0 - at.length() * foot) * 0.62) + rough, at.y))
	for z in SIDE:
		for x in SIDE:
			var i := z * (SIDE + 1) + x
			for corner in [i, i + 1, i + SIDE + 1, i + 1, i + SIDE + 2, i + SIDE + 1]:
				tool.add_index(corner)
	tool.generate_normals()
	var earth := StandardMaterial3D.new()
	earth.albedo_color = Color(PIECE_COLORS[7])
	earth.roughness = 0.95
	tool.set_material(WindowMaterials.create(earth))
	return tool.commit()

func _site_mesh(key: Vector3i) -> Mesh:
	if key.x >= 0:
		return lod_renderer.site_mesh(key)
	if key.x == VEHICLE:
		return get_node("../ParkedCars").mesh_of(key.y)
	if key.x <= FIRST_MODEL:
		return _thing(FIRST_MODEL - key.x, key.y)
	return _heap() if key.x == HEAP else _piece(key.x)

func _batch(key: Vector3i) -> MultiMeshInstance3D:
	var source := MultiMeshInstance3D.new()
	var mm := MultiMesh.new()
	mm.transform_format = MultiMesh.TRANSFORM_3D
	mm.use_custom_data = true
	mm.mesh = _site_mesh(key)
	source.multimesh = mm
	source.set_meta("reflection_source", key.x != -7)
	var casts := key.x not in [-6, -7, -8]
	SceneLightingConfig.apply_shadow_policy(source,
		SceneLightingConfig.SHADOW_DYNAMIC_CASTER if casts else SceneLightingConfig.SHADOW_DEBUG_OVERLAY,
		"buildings")
	add_child(source)
	site_multimeshes[key] = source
	return source

func _process(_delta: float) -> void:
	var frame_start_us := Time.get_ticks_usec() if PerfDebug.is_enabled() else 0
	var lod_busy := false
	if lod_renderer != null:
		lod_renderer.update(get_viewport().get_camera_3d())
		lod_busy = lod_renderer.core_busy
	var sites_start_us := Time.get_ticks_usec()
	_sites_worked = false
	# Sites change in the frame their buildings do: the rows wait while the LOD update finds the
	# core busy (`RENDER-30`).
	if not lod_busy:
		_install_site_rows()
	var end_us := Time.get_ticks_usec()
	# A frame that set the sites' transforms charges the install ledger (`RENDER-30`, `RENDER-32-Q`).
	if _sites_worked and is_instance_valid(_stream):
		_stream.charge_install(4, float(end_us - sites_start_us))
	if PerfDebug.is_enabled():
		var elapsed_ms := float(end_us - frame_start_us) / 1000.0
		var details := {
			# The construction sites' frame (`RENDER-30`), apart from the LOD batches.
			"sites_ms": float(end_us - sites_start_us) / 1000.0,
			"lod_parts": lod_renderer.evaluated_parts if lod_renderer else 0,
			"lod_chunks": lod_renderer.queried_chunks if lod_renderer else 0,
			"upload_bytes": lod_renderer.uploaded_bytes if lod_renderer else 0,
		}
		# The batches' churn through the stream backend's pool (`RENDER-32-L`).
		if lod_renderer != null:
			details.merge(simulation_node.get_building_lod_work())
			details.merge(lod_renderer.timing)
		# The site rows' publisher (`RENDER-30`): refreshes, their time and the roster's scans.
		details.merge(simulation_node.get_building_site_row_work())
		PerfDebug.record("buildings", elapsed_ms, details)

func _install_site_rows(_force: bool = false) -> bool:
	if _site_catalog != lod_renderer.generation:
		for node: MultiMeshInstance3D in site_multimeshes.values():
			node.free()
		site_multimeshes.clear()
		_site_catalog = lod_renderer.generation
	site_rows_generation = lod_renderer.site_generation
	var changes: Dictionary = lod_renderer.site_changes
	if changes.is_empty():
		return false
	for key: Vector3i in changes:
		var source: MultiMeshInstance3D = site_multimeshes.get(key)
		if source == null:
			source = _batch(key)
		var data: PackedFloat32Array = changes[key]
		var count := data.size() >> 4
		if source.multimesh.instance_count != count:
			source.multimesh.instance_count = count
			reflection_batch_changed.emit(source)
		if count > 0:
			source.multimesh.buffer = data
	changes.clear()
	_sites_worked = true
	return true
