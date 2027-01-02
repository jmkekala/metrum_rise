# SPDX-License-Identifier: GPL-3.0-or-later

## Cosmetic GPU grass window. Reuses resident terrain textures and mesh coverage; never places
## simulation vegetation. Four patch slots cover up to 300 m. Each slot shares its mask
## between three grids with six, three and one card per cell from near to far.
extends Node3D

const TerrainBiomeDebug := preload("res://scripts/renderers/terrain_biome_debug.gd")

const GameSettings := preload("res://scripts/core/game_settings.gd")
const GraphicsLevels := preload("res://scripts/core/graphics_levels.gd")
const GRASS_SHADER := preload("res://scripts/shaders/grass.gdshader")
const MASK_SHADER := preload("res://scripts/shaders/grass_surface_mask.gdshader")
const GRADED_MASK_SHADER := preload("res://scripts/shaders/grass_graded_mask.gdshader")
const GradedTiles := preload("res://scripts/renderers/terrain_graded_tiles.gd")
const PipelineTemplate := preload("res://scripts/renderers/pipeline_template.gd")
const CELL_M := 0.8
# Main layer (including grain). The
# vertex shader runs for every cell of the window whether its cards draw or not, so the window is no larger
# than the fade, and it shrinks as the camera rises: a camera RADIUS_M above the ground draws
# none, and the terrain's wind waves (grass_wind.gdshaderinc) carry the wind from there.
const RADIUS_M := 70.0
const WINDOW_CELLS := 177
# Near layer: a second grid of cards at a finer spacing, between the far layer's, so the sward is
# dense where the camera can see single blades. It fades out
# over NEAR_FADE_M, inside its window, and costs only its own few thousand instances.
const NEAR_CELL_M := 0.65
const NEAR_RADIUS_M := 24.0
const NEAR_FADE_M := Vector2(14.0, 22.0)
const NEAR_WINDOW_CELLS := 75
const NEAR_LAYER_SALT := 1
# One quad per outer cell. Limit the diameter to two overlapping patches per axis.
const FAR_CELL_M := 2.0
# The detail level says how far it reaches (graphics_levels.gd).
# Kept round the cells the view can show: a card's own reach and the camera's move in a frame.
const VIEW_MARGIN_M := 6.0
const MASK_SIZE := 1024
# The mask of a patch whose ground tiles change is drawn again this much later at the soonest.
const MASK_REST_MS := 50
const PATCH_SLOTS := 4
# Copy bindings, never images, when `material_revision` of the terrain says that one may have changed:
# water uploads, crown edits and pooled materials among them.
const TERRAIN_PARAMETERS := [
	&"heightmap", &"heightmap_texture_size", &"inner_sample_offset_texels",
	&"inner_sample_size_texels", &"patch_world_size_m", &"terrain_cell_m",
	&"watermap", &"watermap_texture_size", &"watermap_inner_sample_offset_texels",
	&"watermap_inner_sample_size_texels", &"land_cover_texture", &"land_cover_world_bounds", &"grass_care",
	&"biome_texture", &"biome_world_bounds",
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
var _far_draws: Array[MultiMeshInstance3D] = []
# The outer layer's reach in effect, 0 without one.
var _far_radius_m := -1.0
var _masks: Array[SubViewport] = []
var _mask_meshes: Array[MeshInstance3D] = []
# Per mask slot, mirrors of the graded renderer's cell MultiMeshes (`RenderingServer` instances of
# the book's MultiMeshes in the mask world, by RID: [instance, material, base RID id]). They share
# the cell buffers and bind only the grading textures needed to classify grass roots.
var _graded_mask_cells: Array[Array] = []
var _graded_mask_revisions: Array[int] = []
# Per mask slot, until when a change of the same patch's ground waits.
var _mask_rests_until: Array[int] = []
var _bindings: Array[Dictionary] = []
# Per draw, the shader's `card_window` it was told last.
var _windows: Array[Vector3i] = []
# Per draw, the patch its `_bindings` were last copied from (_process `source_state`).
var _bound: Array[Array] = []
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
	var tufts := _card_mesh(1, 6)
	var sparse := _card_mesh(1, 1)
	for slot in PATCH_SLOTS:
		_create_mask()
		var draw := _create_draw(mesh, RADIUS_M, WINDOW_CELLS, slot)
		_draws.append(draw)
		var near := _create_draw(tufts, NEAR_RADIUS_M, NEAR_WINDOW_CELLS, slot)
		var near_material := near.material_override as ShaderMaterial
		near_material.set_shader_parameter("cell_m", NEAR_CELL_M)
		near_material.set_shader_parameter("layer_salt", NEAR_LAYER_SALT)
		near_material.set_shader_parameter("near_fade_m", NEAR_FADE_M)
		_near_draws.append(near)
		var outer := _create_draw(sparse, RADIUS_M, 1, slot)
		var outer_material := outer.material_override as ShaderMaterial
		outer_material.set_shader_parameter("cell_m", FAR_CELL_M)
		outer_material.set_shader_parameter("layer_salt", 2)
		_far_draws.append(outer)
		_keys.append(Vector2i(-1, -1))
		_graded_mask_revisions.append(-1)
		_mask_rests_until.append(0)
	apply_graphics_settings()
	add_to_group("graphics_settings")
	_windows.resize(PATCH_SLOTS * 3)
	_bindings.resize(PATCH_SLOTS * 3)
	for index in _bindings.size():
		_bindings[index] = {}
		_bound.append([])

func _create_draw(
	mesh: Mesh, radius_m: float, window_cells: int, slot: int
) -> MultiMeshInstance3D:
	var draw := MultiMeshInstance3D.new()
	draw.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	draw.multimesh = MultiMesh.new()
	draw.multimesh.transform_format = MultiMesh.TRANSFORM_3D
	draw.multimesh.mesh = mesh
	_size_window(draw, radius_m, window_cells)
	var material := ShaderMaterial.new()
	material.shader = GRASS_SHADER
	material.set_shader_parameter("surface_mask", _masks[slot].get_texture())
	draw.material_override = material
	add_child(draw)
	return draw

## Draws the outer grass as far as the player chose, or none.
func apply_graphics_settings() -> void:
	var radius_m := GraphicsLevels.grass_range_m()
	if radius_m == _far_radius_m:
		return
	_far_radius_m = radius_m
	# The outer layer's binding also says whose mask a slot holds (_process); without outer grass none
	# is made, and the last one would keep a patch's mask after the slot drew another's.
	for index in range(2 * PATCH_SLOTS, _bound.size()):
		_bound[index].clear()
	for draw in _far_draws:
		_size_window(draw, radius_m, 2 * ceili(radius_m / FAR_CELL_M) + 1)

func _size_window(draw: MultiMeshInstance3D, radius_m: float, window_cells: int) -> void:
	# Shader height is not represented in the small source mesh.
	draw.custom_aabb = AABB(Vector3(-radius_m - 2.0, -1200, -radius_m - 2.0),
		Vector3(2.0 * radius_m + 4.0, 4400, 2.0 * radius_m + 4.0))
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

# Graded cell revision numbers and RIDs may be reused after loading a save.
func rebuild_from_simulation_state() -> void:
	for slot in _keys.size():
		_keys[slot] = Vector2i(-1, -1)
		_graded_mask_revisions[slot] = -1
		_mask_meshes[slot].mesh = null
		for mirror: Array in _graded_mask_cells[slot]:
			RenderingServer.instance_set_visible(mirror[0], false)
			mirror[2] = -1
	for index in _bindings.size():
		_bindings[index].clear()
		_bound[index].clear()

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
	visible = _terrain.overlay_mode == 0 and not TerrainBiomeDebug.active()
	var center := Vector2(camera.global_position.x, camera.global_position.z)
	var ground_y := 0.0
	if _simulation != null:
		ground_y = float(_simulation.get_world_surface_height(center))
	var height := camera.global_position.y - ground_y
	var reach := sqrt(maxf(RADIUS_M * RADIUS_M - height * height, 0.0))
	# Without outer grass the main layer's reach says which patches show any.
	var far_radius := maxf(minf(_far_radius_m, span * 0.5 - FAR_CELL_M), RADIUS_M)
	var far_reach := sqrt(maxf(far_radius * far_radius - height * height, 0.0))
	if far_reach <= FAR_CELL_M:
		for slot in PATCH_SLOTS:
			_draws[slot].visible = false
			_near_draws[slot].visible = false
			_far_draws[slot].visible = false
		return
	var half_cells := mini(int(ceil(reach / CELL_M)), (WINDOW_CELLS - 1) / 2)
	var far_half := int(ceil(far_reach / FAR_CELL_M))
	var first_key := Vector2i(((center - Vector2.ONE * far_reach + world_size * 0.5) / span).floor())
	var near_reach := sqrt(maxf(NEAR_RADIUS_M * NEAR_RADIUS_M - height * height, 0.0))
	var near_half_cells := mini(int(ceil(near_reach / NEAR_CELL_M)), (NEAR_WINDOW_CELLS - 1) / 2)
	var view := _view_extent(camera)
	for slot in PATCH_SLOTS:
		# A patch keeps its slot, and so its mask, while the window moves on over the patch lines.
		var key := first_key + Vector2i(
			posmod(slot % 2 - first_key.x, 2), posmod(slot / 2 - first_key.y, 2))
		var patch: Dictionary = _terrain.patches.get(key, {})
		var source := patch.get("node") as MeshInstance3D
		var shown := source != null and source.visible and source.mesh != null
		var terrain_material: ShaderMaterial = null
		var patch_size := Vector2.ZERO
		var patch_min := Vector2.ZERO
		if shown:
			terrain_material = patch["material"] as ShaderMaterial
			patch_size = terrain_material.get_shader_parameter("patch_world_size_m")
			patch_min = Vector2(source.position.x, source.position.z) - patch_size * 0.5
			# Without a cell of the widest layer in view the patch shows no blade, and its mask, dear
			# beside yards, waits until it does (`RENDER-108`).
			shown = _layer_cells(patch_min, patch_size, center, FAR_CELL_M, far_half, view, far_reach).has_area()
		_draws[slot].visible = shown and reach > CELL_M
		_far_draws[slot].visible = shown and _far_radius_m > 0.0
		_near_draws[slot].visible = shown and near_reach > NEAR_CELL_M
		if not shown:
			continue
		var mask_mesh := _mask_meshes[slot]
		var graded_cells := PackedInt64Array()
		if _terrain.graded_tiles != null:
			graded_cells = _terrain.graded_tiles.mask_sources(key)
		_sync_graded_mask(slot, source, graded_cells, key)
		mask_mesh.visible = graded_cells.is_empty()
		var mask_material := mask_mesh.material_override as ShaderMaterial
		var outer_index := 2 * PATCH_SLOTS + slot
		var source_state := [key, terrain_material, source.mesh, source.position, _terrain.material_revision]
		if _bound[outer_index] != source_state and (_keys[slot] != key or mask_mesh.mesh != source.mesh
				or mask_material.get_shader_parameter(&"heightmap") != terrain_material.get_shader_parameter(&"heightmap")):
			_keys[slot] = key
			mask_mesh.mesh = source.mesh
			mask_mesh.position = source.position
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
		if _far_draws[slot].visible:
			_set_binding(outer_index, &"far_radius_m", far_radius)
			_place_layer(outer_index, source_state, source, terrain_material, patch_min, patch_size, mask_bounds,
				center, FAR_CELL_M, far_half, view, far_reach)
		if _draws[slot].visible:
			_place_layer(slot, source_state, source, terrain_material, patch_min, patch_size, mask_bounds,
				center, CELL_M, half_cells, view, reach)
		if _near_draws[slot].visible:
			_place_layer(PATCH_SLOTS + slot, source_state, source, terrain_material, patch_min, patch_size,
				mask_bounds, center, NEAR_CELL_M, near_half_cells, view, near_reach)

# The box, in ground directions times a layer's reach, around what `camera` can see of the ground
# about it: x and y (world x and z) from -1 to 1. The window runs all round the camera, and a cell
# outside the view costs its vertices all the same. The whole box where the view holds the point
# straight below or above, whose corners' directions do not bound it.
static func _view_extent(camera: Camera3D) -> Rect2:
	var whole := Rect2(-1.0, -1.0, 2.0, 2.0)
	if camera.projection != Camera3D.PROJECTION_PERSPECTIVE:
		return whole
	var size := camera.get_viewport().get_visible_rect().size
	var forward := -camera.global_basis.z
	var heading := Vector2(forward.x, forward.z)
	if heading.length_squared() < 1.0e-4:
		return whole
	heading = heading.normalized()
	var left := 0.0
	var right := 0.0
	for corner: Vector2 in [Vector2.ZERO, Vector2(size.x, 0.0), Vector2(0.0, size.y), size]:
		var ray := camera.project_ray_normal(corner)
		var along := Vector2(ray.x, ray.z)
		# A corner past the vertical, or near it, may put the point straight below in the view.
		if along.dot(heading) <= 0.05:
			return whole
		var turn := heading.angle_to(along)
		left = minf(left, turn)
		right = maxf(right, turn)
	# Between the two outermost directions the reach is a full circle's: an axis inside the wedge
	# reaches its end, the others their nearest edge's.
	var box := Rect2(Vector2.ZERO, Vector2.ZERO).expand(heading.rotated(left)).expand(heading.rotated(right))
	for axis: Vector2 in [Vector2.RIGHT, Vector2.DOWN, Vector2.LEFT, Vector2.UP]:
		var turn := heading.angle_to(axis)
		if turn >= left and turn <= right:
			box = box.expand(axis)
	return box

# The cells of a layer's window that the view can show over a patch.
static func _layer_cells(
	patch_min: Vector2, patch_size: Vector2, center: Vector2, cell_m: float, half_cells: int,
	view: Rect2, reach: float
) -> Rect2i:
	var first_cell := Vector2i((center / cell_m).floor()) - Vector2i(half_cells, half_cells)
	var end_cell := first_cell + Vector2i(2 * half_cells + 1, 2 * half_cells + 1)
	var margin := Vector2.ONE * (VIEW_MARGIN_M + cell_m)
	first_cell = first_cell.max(Vector2i(((center + view.position * reach - margin) / cell_m).floor()))
	end_cell = end_cell.min(Vector2i(((center + view.end * reach + margin) / cell_m).ceil()))
	var begin := first_cell.max(Vector2i((patch_min / cell_m).floor()))
	var end := end_cell.min(Vector2i(((patch_min + patch_size) / cell_m).ceil()))
	return Rect2i(begin, (end - begin).max(Vector2i.ZERO))

# Binds one layer's draw (index into _draws then _near_draws and _far_draws) to the part of its window over a
# patch. Both patches submit a cell straddling their seam; the shader's half-open root test
# chooses exactly one owner after jitter, so crossing a seam cannot move a card.
func _place_layer(
	index: int, source_state: Array, source: MeshInstance3D, terrain_material: ShaderMaterial, patch_min: Vector2,
	patch_size: Vector2, mask_bounds: Vector4, center: Vector2, cell_m: float, half_cells: int,
	view: Rect2, reach: float
) -> void:
	var draw := _draw_at(index)
	# The cells the view can show. The draw's place and the cells' identities stay the window's.
	var cells := _layer_cells(patch_min, patch_size, center, cell_m, half_cells, view, reach)
	var counts := cells.size
	var snapped_center := (center / cell_m).floor() * cell_m
	draw.multimesh.visible_instance_count = counts.x * counts.y
	if counts.x == 0 or counts.y == 0:
		return
	draw.position = Vector3(snapped_center.x, 0.0, snapped_center.y)
	var window := Vector3i(cells.position.x, cells.position.y, counts.x)
	if _windows[index] != window:
		_windows[index] = window
		draw.set_instance_shader_parameter(&"card_window", Vector3(window))
	if _bound[index] == source_state:
		return
	_bound[index] = source_state
	_set_binding(index, &"patch_origin", patch_min)
	_set_binding(index, &"mask_world_bounds", mask_bounds)
	var plane := source.mesh as PlaneMesh
	_set_binding(index, &"terrain_mesh_cells", Vector2(
		plane.subdivide_width + 1, plane.subdivide_depth + 1) if plane != null else Vector2.ZERO)
	for parameter in TERRAIN_PARAMETERS:
		_set_binding(index, parameter, terrain_material.get_shader_parameter(parameter))

func _draw_at(index: int) -> MultiMeshInstance3D:
	if index >= 2 * PATCH_SLOTS:
		return _far_draws[index - 2 * PATCH_SLOTS]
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
	# RGBA16F, linear: the masks hold signed metres (grass_mask.gdshaderinc).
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
	# Under a moving camera the ground's tiles change nearly every frame: the same patch's mask waits
	# for the next ones of MASK_REST_MS. A patch new to the slot does not, nor one without a mask yet.
	var now := Time.get_ticks_msec()
	if _keys[slot] == key and _graded_mask_revisions[slot] >= 0 and now < _mask_rests_until[slot]:
		return
	_mask_rests_until[slot] = now + MASK_REST_MS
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
# Twelve triangles either way. Up close, spend the second segment on another
# independent root. Each near quad still fans out towards the tips.
static func _card_mesh(segments: int = 2, cards: int = 3) -> ArrayMesh:
	var vertices := PackedVector3Array()
	var normals := PackedVector3Array()
	var uvs := PackedVector2Array()
	var uv2s := PackedVector2Array()
	var indices := PackedInt32Array()
	for card in cards:
		var angle := float(card) * PI / 3.0 + 0.2
		var across := Vector3(cos(angle), 0.0, sin(angle))
		var base := vertices.size()
		for row in range(segments + 1):
			for side in 2:
				var offset := float(side) - 0.5
				vertices.append(across * offset + Vector3.UP * (float(row) / segments))
				normals.append(Vector3.UP)
				uvs.append(Vector2(float(card), float(row) / segments))
				uv2s.append(Vector2(offset, float(side)))
		for row in segments:
			for index in [0, 2, 1, 1, 2, 3]:
				indices.append(base + row * 2 + index)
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
