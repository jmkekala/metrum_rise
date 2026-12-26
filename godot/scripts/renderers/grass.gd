# SPDX-License-Identifier: GPL-3.0-or-later

## Cosmetic GPU grass window. Reuses resident terrain textures and mesh coverage; never places
## simulation vegetation. CPU work is bounded by the four patches touching the 140 m window, each
## drawn by a far layer and a denser near layer. Each cell draws three alpha-tested cards of thin
## blades (`VEG-38`, grass.gdshader), over the turf the terrain draws (ground_grass.gdshaderinc).
extends Node3D

const GameSettings := preload("res://scripts/core/game_settings.gd")
const GRASS_SHADER := preload("res://scripts/shaders/grass.gdshader")
const MASK_SHADER := preload("res://scripts/shaders/grass_surface_mask.gdshader")
const GRADED_MASK_SHADER := preload("res://scripts/shaders/grass_graded_mask.gdshader")
const GradedTiles := preload("res://scripts/renderers/terrain_graded_tiles.gd")
const PipelineTemplate := preload("res://scripts/renderers/pipeline_template.gd")
const CELL_M := 0.8
# Farthest a card draws (grain; meadow shrinks into the ground by 60 m, see grass.gdshader). The
# vertex shader runs for every cell of the window whether its cards draw or not, so the window is no larger
# than the fade, and it shrinks as the camera rises: a camera RADIUS_M above the ground draws
# none, and the terrain's wind waves (grass_wind.gdshaderinc) carry the wind from there.
const RADIUS_M := 70.0
const WINDOW_CELLS := 177
# Near layer: a second grid of cards at a finer spacing, between the far layer's, so the sward is
# dense where the camera can see single blades. It fades out
# over NEAR_FADE_M, inside its window, and costs only its own few thousand instances.
const NEAR_CELL_M := 0.5
const NEAR_RADIUS_M := 24.0
const NEAR_FADE_M := Vector2(14.0, 22.0)
const NEAR_WINDOW_CELLS := 97
const NEAR_LAYER_SALT := 1
const MASK_SIZE := 1024
const PATCH_SLOTS := 4
# Copy bindings, never images. Changes include water uploads, crown edits and pooled materials.
const TERRAIN_PARAMETERS := [
	&"heightmap", &"heightmap_texture_size", &"inner_sample_offset_texels",
	&"inner_sample_size_texels", &"patch_world_size_m", &"terrain_cell_m",
	&"watermap", &"watermap_texture_size", &"watermap_inner_sample_offset_texels",
	&"watermap_inner_sample_size_texels", &"land_cover_texture", &"land_cover_world_bounds",
	&"field_overlay_texture", &"field_overlay_world_bounds", &"coal_pit_texture",
	&"coal_pit_overlay_world_bounds", &"peat_field_texture", &"peat_field_world_bounds",
	&"felled_ground_texture", &"felled_ground_world_bounds",
	&"terrain_grain_albedo", &"terrain_grain_detail_scale",
	&"terrain_grain_tint", &"terrain_grain_brightness", &"terrain_grain_mix_strength",
	&"terrain_grain_macro_strength", &"terrain_grass_albedo", &"terrain_grass_height",
	&"ground_shadow_ambient", &"canopy_floor_sky_transmission",
	&"ground_shadow_sun_strength", &"ground_shadow_min_visibility",
]

@onready var _terrain = $"../Terrain"
@onready var _simulation = get_node_or_null("../SimulationNode")
var _draws: Array[MultiMeshInstance3D] = []
# Per slot, the near layer's draw over the same patch; index-aligned with _draws.
var _near_draws: Array[MultiMeshInstance3D] = []
var _masks: Array[SubViewport] = []
var _mask_meshes: Array[MeshInstance3D] = []
# Per mask slot, mirrors of the graded renderer's cell MultiMeshes (`RenderingServer` instances of
# the book's MultiMeshes in the mask world, by RID: [instance, material, base RID id]). They share
# the cell buffers and bind only the grading textures needed to classify grass roots.
var _graded_mask_cells: Array[Array] = []
var _graded_mask_revisions: Array[int] = []
var _bindings: Array[Dictionary] = []
var _keys: Array[Vector2i] = []
# Private mask renders scheduled since setup. The renderer and idle-frame regression read this
# monotonic counter; steady frames only compare revisions and do not advance it.
var mask_renders := 0
# Mirror visibility, buffers and bindings synchronized after a patch revision changed.
var mask_mirror_syncs := 0

func _ready() -> void:
	if not GameSettings.GRASS_ENABLED:
		set_process(false)
		return
	var mesh := _card_mesh()
	for slot in PATCH_SLOTS:
		_create_mask()
		var draw := _create_draw(mesh, RADIUS_M, WINDOW_CELLS, slot)
		_draws.append(draw)
		var near := _create_draw(mesh, NEAR_RADIUS_M, NEAR_WINDOW_CELLS, slot)
		var near_material := near.material_override as ShaderMaterial
		near_material.set_shader_parameter("cell_m", NEAR_CELL_M)
		near_material.set_shader_parameter("layer_salt", NEAR_LAYER_SALT)
		near_material.set_shader_parameter("near_fade_m", NEAR_FADE_M)
		_near_draws.append(near)
		_keys.append(Vector2i(-1, -1))
		_graded_mask_revisions.append(-1)
	_bindings.resize(PATCH_SLOTS * 2)
	for index in _bindings.size():
		_bindings[index] = {}

func _create_draw(
	mesh: Mesh, radius_m: float, window_cells: int, slot: int
) -> MultiMeshInstance3D:
	var draw := MultiMeshInstance3D.new()
	draw.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	# Shader height is not represented in the small source mesh.
	draw.custom_aabb = AABB(Vector3(-radius_m - 2.0, -1200, -radius_m - 2.0),
		Vector3(2.0 * radius_m + 4.0, 4400, 2.0 * radius_m + 4.0))
	draw.multimesh = MultiMesh.new()
	draw.multimesh.transform_format = MultiMesh.TRANSFORM_3D
	draw.multimesh.mesh = mesh
	draw.multimesh.instance_count = window_cells * window_cells
	draw.multimesh.visible_instance_count = 0
	# Static identity buffers only; the vertex shader owns every instance position.
	var buffer := PackedFloat32Array()
	buffer.resize(window_cells * window_cells * 12)
	for instance in window_cells * window_cells:
		buffer[instance * 12] = 1.0
		buffer[instance * 12 + 5] = 1.0
		buffer[instance * 12 + 10] = 1.0
	draw.multimesh.buffer = buffer
	var material := ShaderMaterial.new()
	material.shader = GRASS_SHADER
	material.set_shader_parameter("surface_mask", _masks[slot].get_texture())
	draw.material_override = material
	add_child(draw)
	return draw

func _process(_delta: float) -> void:
	var camera := get_viewport().get_camera_3d()
	if camera == null:
		return
	var world_size: Vector2 = _terrain.terrain_world_size
	var span: float = _terrain.patch_span_m
	# Current terrain patches span >= 255 m. Smaller layouts need more binding slots.
	if span < RADIUS_M * 2.0 + CELL_M * 2.0:
		visible = false
		return
	visible = _terrain.overlay_mode == 0
	var center := Vector2(camera.global_position.x, camera.global_position.z)
	var ground_y := 0.0
	if _simulation != null:
		ground_y = float(_simulation.get_world_surface_height(center))
	var height := camera.global_position.y - ground_y
	var reach := sqrt(maxf(RADIUS_M * RADIUS_M - height * height, 0.0))
	if reach <= CELL_M:
		for draw in _draws + _near_draws:
			draw.visible = false
		return
	var half_cells := mini(int(ceil(reach / CELL_M)), (WINDOW_CELLS - 1) / 2)
	var first_cell := Vector2i((center / CELL_M).floor()) - Vector2i(half_cells, half_cells)
	var first_key := Vector2i(((Vector2(first_cell) * CELL_M + world_size * 0.5) / span).floor())
	var near_reach := sqrt(maxf(NEAR_RADIUS_M * NEAR_RADIUS_M - height * height, 0.0))
	var near_half_cells := mini(int(ceil(near_reach / NEAR_CELL_M)), (NEAR_WINDOW_CELLS - 1) / 2)
	for slot in PATCH_SLOTS:
		var key := first_key + Vector2i(slot % 2, slot / 2)
		var patch: Dictionary = _terrain.patches.get(key, {})
		var source := patch.get("node") as MeshInstance3D
		var shown := source != null and source.visible and source.mesh != null
		_draws[slot].visible = shown
		_near_draws[slot].visible = shown and near_reach > NEAR_CELL_M
		if not shown:
			continue
		var terrain_material := patch["material"] as ShaderMaterial
		var patch_size: Vector2 = terrain_material.get_shader_parameter("patch_world_size_m")
		var patch_min := Vector2(source.position.x, source.position.z) - patch_size * 0.5
		var mask_mesh := _mask_meshes[slot]
		var graded_cells := PackedInt64Array()
		if _terrain.graded_tiles != null:
			graded_cells = _terrain.graded_tiles.mask_sources(key)
		_sync_graded_mask(slot, source, graded_cells, key)
		mask_mesh.visible = graded_cells.is_empty()
		if _keys[slot] != key or mask_mesh.mesh != source.mesh:
			_keys[slot] = key
			mask_mesh.mesh = source.mesh
			mask_mesh.position = source.position
			var mask_material := mask_mesh.material_override as ShaderMaterial
			mask_material.set_shader_parameter("patch_origin", patch_min)
			for parameter in [&"heightmap", &"heightmap_texture_size",
					&"inner_sample_offset_texels", &"inner_sample_size_texels", &"patch_world_size_m"]:
				mask_material.set_shader_parameter(parameter, terrain_material.get_shader_parameter(parameter))
			var mask_camera := _masks[slot].get_node("Camera") as Camera3D
			mask_camera.position = Vector3(source.position.x, 10.0, source.position.z)
			mask_camera.size = maxf(patch_size.x, patch_size.y)
			_render_mask_once(slot)
		var mask_size := (_masks[slot].get_node("Camera") as Camera3D).size
		var mask_bounds := Vector4(source.position.x - mask_size * 0.5,
			source.position.z - mask_size * 0.5, mask_size, mask_size)
		_place_layer(slot, source, terrain_material, patch_min, patch_size, mask_bounds,
			center, CELL_M, half_cells)
		if _near_draws[slot].visible:
			_place_layer(PATCH_SLOTS + slot, source, terrain_material, patch_min, patch_size,
				mask_bounds, center, NEAR_CELL_M, near_half_cells)

# Binds one layer's draw (index into _draws then _near_draws) to the part of its window over a
# patch. Both patches submit a cell straddling their seam; the shader's half-open root test
# chooses exactly one owner after jitter, so crossing a seam cannot move a card.
func _place_layer(
	index: int, source: MeshInstance3D, terrain_material: ShaderMaterial, patch_min: Vector2,
	patch_size: Vector2, mask_bounds: Vector4, center: Vector2, cell_m: float, half_cells: int
) -> void:
	var draw := _draw_at(index)
	var first_cell := Vector2i((center / cell_m).floor()) - Vector2i(half_cells, half_cells)
	var end_cell := first_cell + Vector2i(2 * half_cells + 1, 2 * half_cells + 1)
	var begin := first_cell.max(Vector2i((patch_min / cell_m).floor()))
	var end := end_cell.min(Vector2i(((patch_min + patch_size) / cell_m).ceil()))
	var counts := (end - begin).max(Vector2i.ZERO)
	draw.multimesh.visible_instance_count = counts.x * counts.y
	if counts.x == 0 or counts.y == 0:
		return
	var snapped_center := Vector2(first_cell + Vector2i(half_cells, half_cells)) * cell_m
	draw.position = Vector3(snapped_center.x, 0.0, snapped_center.y)
	_set_binding(index, &"window_cell", Vector2(begin))
	_set_binding(index, &"window_columns", counts.x)
	_set_binding(index, &"patch_origin", patch_min)
	_set_binding(index, &"mask_world_bounds", mask_bounds)
	var plane := source.mesh as PlaneMesh
	_set_binding(index, &"terrain_mesh_cells", Vector2(
		plane.subdivide_width + 1, plane.subdivide_depth + 1) if plane != null else Vector2.ZERO)
	for parameter in TERRAIN_PARAMETERS:
		_set_binding(index, parameter, terrain_material.get_shader_parameter(parameter))

func _draw_at(index: int) -> MultiMeshInstance3D:
	return _draws[index] if index < PATCH_SLOTS else _near_draws[index - PATCH_SLOTS]

func _set_binding(index: int, parameter: StringName, value: Variant) -> void:
	if _bindings[index].get(parameter) != value:
		(_draw_at(index).material_override as ShaderMaterial).set_shader_parameter(parameter, value)
		_bindings[index][parameter] = value

## The menu's pipeline prewarm template of the cards (`RENDER-43`): their shader on the card
## mesh's vertex format (positions, normals, tangents, UVs, UV2s).
static func pipeline_prewarm_cards() -> Array:
	if not GameSettings.GRASS_ENABLED:
		return []
	var format := Mesh.ARRAY_FORMAT_NORMAL | Mesh.ARRAY_FORMAT_TANGENT | Mesh.ARRAY_FORMAT_TEX_UV \
		| Mesh.ARRAY_FORMAT_TEX_UV2
	return [[PipelineTemplate.format_mesh(format), PipelineTemplate.bare(GRASS_SHADER)]]

## The menu's pipeline prewarm templates (`RENDER-43`): the masks' surface shader on a terrain
## patch's PlaneMesh and their graded cells' shader on the cells' vertex format. The masks first
## draw when a patch comes into a slot, which on a cold driver cache cost a turn a 48 ms frame.
static func pipeline_prewarm_surfaces() -> Array:
	if not GameSettings.GRASS_ENABLED:
		return []
	var surface := ShaderMaterial.new()
	surface.shader = MASK_SHADER
	var cells := ShaderMaterial.new()
	cells.shader = GRADED_MASK_SHADER
	return [[PlaneMesh.new(), surface], [GradedTiles.pipeline_prewarm_surfaces()[0][0], cells]]

func _create_mask() -> void:
	var viewport := SubViewport.new()
	viewport.size = Vector2i(MASK_SIZE, MASK_SIZE)
	# RGBA16F, linear: the graded masks write the ground's rise and cut in metres (G, B).
	viewport.use_hdr_2d = true
	viewport.world_3d = World3D.new()
	viewport.render_target_update_mode = SubViewport.UPDATE_DISABLED
	var environment := Environment.new()
	environment.background_mode = Environment.BG_COLOR
	environment.background_color = Color.BLACK
	environment.ambient_light_source = Environment.AMBIENT_SOURCE_DISABLED
	viewport.world_3d.environment = environment
	var camera := Camera3D.new()
	camera.name = "Camera"
	camera.projection = Camera3D.PROJECTION_ORTHOGONAL
	camera.rotation.x = -PI * 0.5
	camera.near = 0.1
	camera.far = 20.0
	viewport.add_child(camera)
	var mesh := MeshInstance3D.new()
	mesh.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	# The mask shader flattens the mesh, so baked mountain bounds cannot cull its draw.
	mesh.extra_cull_margin = 4096.0
	var material := ShaderMaterial.new()
	material.shader = MASK_SHADER
	mesh.material_override = material
	viewport.add_child(mesh)
	add_child(viewport)
	_masks.append(viewport)
	_mask_meshes.append(mesh)
	var cells: Array = []
	for index in GradedTiles.CELL_MESHES:
		var cell := RenderingServer.instance_create()
		RenderingServer.instance_set_scenario(cell, viewport.world_3d.scenario)
		RenderingServer.instance_geometry_set_cast_shadows_setting(cell, RenderingServer.SHADOW_CASTING_SETTING_OFF)
		RenderingServer.instance_set_visible(cell, false)
		var cell_material := ShaderMaterial.new()
		cell_material.shader = GRADED_MASK_SHADER
		RenderingServer.instance_geometry_set_material_override(cell, cell_material.get_rid())
		cells.append([cell, cell_material, 0])
	_graded_mask_cells.append(cells)

func _exit_tree() -> void:
	for cells: Array in _graded_mask_cells:
		for mirror: Array in cells:
			RenderingServer.free_rid(mirror[0])
	_graded_mask_cells.clear()

# Mirrors one patch's current cell buffers into the private mask world. The source MultiMeshes
# own all tile movement and counts, so steady frames only compare references and bindings.
# `cells` is the graded renderer's mask_sources(): per cell mesh its MultiMesh's RID id, whether
# it has instances and the page its material binds (empty: the patch has no set).
func _sync_graded_mask(
	slot: int, source: MeshInstance3D, cells: PackedInt64Array, key: Vector2i
) -> void:
	var mirrors: Array = _graded_mask_cells[slot]
	if cells.is_empty():
		if _graded_mask_revisions[slot] < 0:
			return
		mask_mirror_syncs += 1
		for mirror: Array in mirrors:
			RenderingServer.instance_set_visible(mirror[0], false)
		_graded_mask_revisions[slot] = -1
		_render_mask_once(slot)
		return
	var revision: int = _terrain.graded_tiles.mask_revision(key)
	if _graded_mask_revisions[slot] == revision:
		return
	mask_mirror_syncs += 1
	_graded_mask_revisions[slot] = revision
	_render_mask_once(slot)
	var rect: Rect2 = _terrain.graded_tiles.patch_rect(key)
	var rect_hm := Vector4i(
		int(round(rect.position.x * 2.0)), int(round(rect.position.y * 2.0)),
		int(round(rect.end.x * 2.0)), int(round(rect.end.y * 2.0))
	)
	var pages: Dictionary = _terrain.graded_tiles.page_store.by_id
	for index in mirrors.size():
		var mirror: Array = mirrors[index]
		var instance: RID = mirror[0]
		# A set without the behind-the-road variant has no cells to mirror there.
		if index * 3 >= cells.size():
			RenderingServer.instance_set_visible(instance, false)
			continue
		if int(mirror[2]) != cells[index * 3]:
			mirror[2] = cells[index * 3]
			RenderingServer.instance_set_base(instance, rid_from_int64(cells[index * 3]))
		RenderingServer.instance_set_transform(instance, Transform3D(Basis.IDENTITY, source.position))
		RenderingServer.instance_set_visible(instance, cells[index * 3 + 1] == 1)
		RenderingServer.instance_geometry_set_shader_parameter(instance, "cell_patch_rect_hm", rect_hm)
		RenderingServer.instance_geometry_set_shader_parameter(
			instance, "cell_lattice_anchor_hm", _terrain.graded_tiles.lattice_anchor_hm
		)
		var material: ShaderMaterial = mirror[1]
		material.set_shader_parameter("terrain_cell_m", _terrain.terrain_cell_m)
		if index != GradedTiles.CELL_BASE:
			var page: Dictionary = pages.get(int(cells[index * 3 + 2]), {})
			material.set_shader_parameter(&"graded_texels", page.get("texels", null))
			material.set_shader_parameter(&"graded_atlas", page.get("atlas", null))

func _render_mask_once(slot: int) -> void:
	mask_renders += 1
	_masks[slot].render_target_update_mode = SubViewport.UPDATE_ONCE

# Three cards a cell crossing at 60 degrees, each a quad of unit width in two segments (so it bends
# with the wind): 18 vertices / 12 triangles. The shader sizes a card to its layer's cell, stands
# a meadow card on its own root and draws its row of thin blades (grass.gdshader's mesh contract).
static func _card_mesh() -> ArrayMesh:
	var vertices := PackedVector3Array()
	var normals := PackedVector3Array()
	var uvs := PackedVector2Array()
	var uv2s := PackedVector2Array()
	var indices := PackedInt32Array()
	for card in 3:
		var angle := float(card) * PI / 3.0 + 0.2
		var across := Vector3(cos(angle), 0.0, sin(angle))
		var base := vertices.size()
		for row in 3:
			for side in 2:
				var offset := float(side) - 0.5
				vertices.append(across * offset + Vector3.UP * (float(row) * 0.5))
				normals.append(Vector3.UP)
				uvs.append(Vector2(float(card), float(row) * 0.5))
				uv2s.append(Vector2(offset, float(side)))
		for index in [0, 2, 1, 1, 2, 3, 2, 4, 3, 3, 4, 5]:
			indices.append(base + index)
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = vertices
	arrays[Mesh.ARRAY_NORMAL] = normals
	arrays[Mesh.ARRAY_TEX_UV] = uvs
	arrays[Mesh.ARRAY_TEX_UV2] = uv2s
	arrays[Mesh.ARRAY_INDEX] = indices
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	return mesh
