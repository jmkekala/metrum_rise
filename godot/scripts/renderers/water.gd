# SPDX-License-Identifier: GPL-3.0-or-later

## Water patch renderer — uploads chunk-local visible water patches and world-edge water curtains.
##
## Rust methods called: get_water_patch_debug(), get_water_patch_authored_fill_debug(),
##   take_water_batch(), request_water_patch_payloads(), get_water_border_depths(),
##   take_water_patch_payload(), get_water_patch_payload_counts(), water_patch_drawn(),
##   has_pending_water_meshes(), get_water_mesh_counts(), take_water_mesh_perf(),
##   is_water_dirty(), acknowledge_water_batch()
##
## The patches' meshes are the streaming core's (`RENDER-58`, `async_terrain/water_meshes.rs`): this
## script says what payload a patch draws and hangs the meshes it is given.
extends Node3D

## A patch's part in the water reflection's screen rectangle may have changed (`RENDER-76`): it
## became resident or left, was shown or hidden, moved, took another mesh (its bounds) or was freed.
signal patch_bounds_changed(key: Vector2i)
## Every patch was freed at once (`_clear_patches`).
signal patches_cleared

const WATER_SHADER := preload("res://assets/materials/water.gdshader")
const SceneLightingConfig := preload("res://scripts/core/scene_lighting.gd")
const PerfDebug := preload("res://scripts/core/perf_debug.gd")
const RenderDebug := preload("res://scripts/renderers/render_debug.gd")
const WaterReflection := preload("res://scripts/renderers/water_reflection.gd")
const WaterWaves := preload("res://scripts/renderers/water_waves.gd")
const WaterPlantTint := preload("res://scripts/renderers/water_plant_tint.gd")
const BeachLitter := preload("res://scripts/renderers/beach_litter.gd")
const TerrainRenderer := preload("res://scripts/renderers/terrain.gd")
const PipelineTemplate := preload("res://scripts/renderers/pipeline_template.gd")
const BORDER_CURTAIN_SHADER := preload("res://scripts/renderers/water_border.gdshader")
const SHORE_SOFTNESS_M := 0.16
const SHORE_FOAM_BAND_M := 0.07
# Thin humic water is weak tea over a dark bed. A blue here drew a bright rim along every shore.
const SHALLOW_WATER_COLOR := Color(0.135, 0.125, 0.085, 0.40)
# Boreal lakes are humic and dark. A pale lake reads as a pool and shrinks the sense of
# distance across it; the dark surface also lets the shoreline read as an edge. Seen from above,
# where water reflects 2% of the sky, the lake is this colour: near-black (0.018, 0.066, 0.092)
# drew it a third as bright as the reference views, which show a dark blue-grey (RENDER-89). The blue
# is the sky's, mirrored; the water itself is brown-grey, as peat leaves it.
const DEEP_WATER_COLOR := Color(0.112, 0.122, 0.125, 0.97)
const FOAM_COLOR := Color(0.76, 0.91, 0.96, 0.82)
const SKY_REFLECTION_COLOR := Color(0.22, 0.33, 0.44, 1.0)
const WATER_DEEP_COLOR_DEPTH_M := 1.8
# Metres of humic lake water that absorb about 63% of the light from the bed behind it. At 1.2 m a boat's
# bottom and a swimmer's legs showed as clear as in air.
const WATER_VISIBILITY_M := 0.55
const WATER_FRESNEL_STRENGTH := 1.0
const WATER_FRESNEL_POWER := 5.0
# The engine's own specular now draws the sun glint on the up-facing surface; at full strength
# this broad path spread it into a white blotch.
const WATER_SUN_GLITTER_STRENGTH := 0.1
const WATER_REFRACTION_STRENGTH := 0.06
const WATER_REFRACTION_MIX := 0.13
const WATER_DISPLAY_SURFACE_SMOOTHING := 0.94
const WATER_DISPLAY_SURFACE_BLEND_RADIUS_TEXELS := 1.0
const WATER_MIN_VISIBLE_DEPTH_M := 0.001
const WATER_BORDER_MIN_DEPTH_M := 0.02
const WATER_PATCH_EXTRA_CULL_MARGIN_M := 4096.0
const WATER_DEBUG_LOG_INTERVAL_S := 0.5
const WATER_PATCH_RESOURCE_POOL_PREWARM_COUNT := 64
# The pool takes what a steady flight returns: the budget's releases (`TERRAIN-41` B1).
const WATER_PATCH_RESOURCE_POOL_MAX := 256

@onready var simulation_node = $"../SimulationNode"
@onready var terrain_node = $"../Terrain"
@onready var _stream: Node = get_node_or_null("../StreamNode")

var patches: Dictionary = {}
# The resource sets in the pool as last reported (the budget counts each a place, `TERRAIN-41` B1).
var _pooled_sent: int = -1
var resident_patch_lookup: Dictionary = {}
# Patches whose own draw the stream node holds (stream_hold_draw).
var _held_draws := {}
# Built patches a road commit changed that draw no payload of the new road surface yet.
var _road_redraws := {}
var patch_resource_pool: Array[Dictionary] = []
var terrain_world_size: Vector2 = Vector2.ZERO
var terrain_patch_cols: int = 0
var terrain_patch_rows: int = 0
var terrain_patch_interval_cells: int = 1
var terrain_patch_span_m: float = 1.0
var fallback_height_texture: ImageTexture
var empty_water_mesh: ArrayMesh
var water_border_instance: MeshInstance3D
var water_border_material: ShaderMaterial
var terrain_border_revision: int = -1
# Read live so the debug console takes effect on the next frame.
var _terrain_debug_enabled: bool:
	get:
		return MetrumDebug.is_enabled("terrain")
var _terrain_debug_verbose: bool = false
var _water_resource_pool_hit_count: int = 0
var _water_resource_pool_miss_count: int = 0
var _water_resource_pool_release_count: int = 0
var _water_resource_pool_prewarm_count: int = 0
var _water_debug_elapsed_s: float = 0.0
var _water_debug_frames: int = 0
var _water_debug_frame_ms_total: float = 0.0
var _water_debug_frame_ms_max: float = 0.0
var _water_debug_upload_ms_total: float = 0.0
var _water_debug_border_ms_total: float = 0.0
var _water_debug_patch_creates: int = 0
var _water_debug_patch_removes: int = 0
var _water_debug_patch_uploads: int = 0
var _water_debug_height_rebinds: int = 0
var _water_debug_border_rebuilds: int = 0

func _ready() -> void:
	rebuild_from_simulation_state()
	# The waves and the lakes' shelter from the wind (`RENDER-94`).
	var waves := WaterWaves.new()
	waves.name = "WaterWaves"
	waves.simulation_node = simulation_node
	add_child(waves)
	# The reed beds' tint past the floor's water plants (`VEG-47`).
	var tint := WaterPlantTint.new()
	tint.name = "WaterPlantTint"
	tint.simulation_node = simulation_node
	add_child(tint)
	# The pebbles, twigs and needles of the painted beaches (`VEG-58`).
	var litter := BeachLitter.new()
	litter.name = "BeachLitter"
	litter.simulation_node = simulation_node
	litter.terrain = get_node_or_null("../Terrain")
	add_child(litter)

## The menu's pipeline prewarm template (`RENDER-43`): a patch mesh's vertex format (positions,
## normals, UVs, indices; `_baked_water_patch_mesh`) with the water shader.
static func pipeline_prewarm_surfaces() -> Array:
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = PackedVector3Array([Vector3.ZERO, Vector3.RIGHT, Vector3.BACK])
	arrays[Mesh.ARRAY_NORMAL] = PackedVector3Array([Vector3.UP, Vector3.UP, Vector3.UP])
	arrays[Mesh.ARRAY_TEX_UV] = PackedVector2Array([Vector2.ZERO, Vector2.RIGHT, Vector2.DOWN])
	arrays[Mesh.ARRAY_INDEX] = PackedInt32Array([0, 1, 2])
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	var material := ShaderMaterial.new()
	material.shader = WATER_SHADER
	return [[mesh, material]]

## The menu's pipeline prewarm template of the world's border curtain (`RENDER-43`): its shader
## on the curtain's vertex format (positions, normals, tangents, colours, UVs).
static func pipeline_prewarm_border() -> Array:
	var format := (Mesh.ARRAY_FORMAT_NORMAL | Mesh.ARRAY_FORMAT_TANGENT | Mesh.ARRAY_FORMAT_COLOR
		| Mesh.ARRAY_FORMAT_TEX_UV)
	return [[PipelineTemplate.format_mesh(format), PipelineTemplate.bare(BORDER_CURTAIN_SHADER)]]

func rebuild_from_simulation_state() -> void:
	var patch_layout: Dictionary = simulation_node.get_terrain_patch_layout()
	terrain_world_size = simulation_node.get_terrain_world_size()
	terrain_patch_cols = int(patch_layout.get("patch_cols", 0))
	terrain_patch_rows = int(patch_layout.get("patch_rows", 0))
	terrain_patch_interval_cells = max(1, int(patch_layout.get("patch_interval_cells", 1)))
	var terrain_cell_m: float = float(patch_layout.get("terrain_cell_m", 1.0))
	terrain_patch_span_m = terrain_cell_m * float(terrain_patch_interval_cells)
	_terrain_debug_verbose = MetrumDebug.startup_mode("terrain_verbose")
	_reset_water_debug_counters()
	_clear_patches()
	# Residency follows the terrain's resident patches and levels the same rule; both, and the
	# prewarm, are the streaming core's (`RENDER-32-M`), which calls the stream_* units below.
	_stream.reset_water_patches(self)
	_ensure_fallback_height_texture()
	_ensure_water_border_visual()
	_prewarm_water_patch_resource_pool()
	_rebuild_water_border()
	if _terrain_debug_enabled:
		_water_debug_log("renderer ready visual=%d" % MetrumDebug.visual_mode_index("terrain_visual"))

func _process(delta: float) -> void:
	var frame_start_us := Time.get_ticks_usec()
	var perf_enabled := PerfDebug.is_enabled()
	if patch_resource_pool.size() != _pooled_sent:
		_pooled_sent = patch_resource_pool.size()
		_stream.set_patch_extras(1, 0, _pooled_sent)
	var upload_elapsed_ms := 0.0
	var border_elapsed_ms := 0.0

	var border_changed := _current_terrain_border_revision() != terrain_border_revision
	var batch: PackedInt64Array = simulation_node.take_water_batch()
	if not batch.is_empty():
		var upload_start_us := Time.get_ticks_usec()
		_show_water_batch(batch)
		upload_elapsed_ms = float(Time.get_ticks_usec() - upload_start_us) / 1000.0
	elif border_changed:
		var border_start_us := Time.get_ticks_usec()
		_rebuild_water_border()
		border_elapsed_ms = float(Time.get_ticks_usec() - border_start_us) / 1000.0
	for key: Vector2i in _road_redraws.keys():
		_upload_patch(key)

	# The changed patches' work, charged to the frame's install ledger (`RENDER-32-Q`).
	if upload_elapsed_ms > 0.0:
		_stream.charge_install(2, upload_elapsed_ms * 1000.0)

	if _terrain_debug_enabled:
		var frame_elapsed_ms := float(Time.get_ticks_usec() - frame_start_us) / 1000.0
		_record_water_debug_frame(
			delta,
			frame_elapsed_ms,
			upload_elapsed_ms,
			border_elapsed_ms
		)
	if perf_enabled:
		var water_frame_elapsed_ms := float(Time.get_ticks_usec() - frame_start_us) / 1000.0
		var perf_details := {
			"resource_pool_hit_count": float(_water_resource_pool_hit_count),
			"resource_pool_miss_count": float(_water_resource_pool_miss_count),
			"resource_pool_release_count": float(_water_resource_pool_release_count),
			"resource_pool_prewarm_count": float(_water_resource_pool_prewarm_count),
			"resource_pool_size": float(patch_resource_pool.size()),
			"upload": upload_elapsed_ms,
			"border": border_elapsed_ms,
		}
		perf_details.merge(simulation_node.take_water_mesh_perf())
		PerfDebug.record(
			"water",
			water_frame_elapsed_ms,
			perf_details
		)
		_reset_water_resource_pool_perf_counters()

# Draws the patches a water edit changed from its payloads, those asked for together, and
# acknowledges the edit once every one is drawn.
func _show_water_batch(batch: PackedInt64Array) -> void:
	var undrawn := PackedInt32Array()
	for at in range(0, batch.size(), 3):
		var key := Vector2i(batch[at], batch[at + 1])
		# A patch already drawn from this revision's payload is not asked for again while others
		# wait (`RENDER-148`).
		if patches.has(key) and _drawn_source_generation(key) < batch[at + 2]:
			undrawn.append_array([key.x, key.y])
	if not undrawn.is_empty():
		simulation_node.request_water_patch_payloads(undrawn)
	var complete := true
	for key in _dirty_patch_keys(undrawn):
		if _upload_patch(key):
			_refresh_terrain_patch_binding(key)
		else:
			complete = false
	if complete:
		_rebuild_water_border()
		simulation_node.acknowledge_water_batch()

# The water source revision of the payload a built patch draws; -1 for none.
func _drawn_source_generation(key: Vector2i) -> int:
	var drawn: Dictionary = (patches[key] as Dictionary).get("last_patch_data", {})
	return int(drawn.get("source_generation", -1))

func get_resident_patch_keys() -> Array[Vector2i]:
	var keys: Array[Vector2i] = []
	for key_variant in resident_patch_lookup.keys():
		var key: Vector2i = key_variant
		keys.append(key)
	return keys

func get_pending_render_work_counts() -> Dictionary:
	var payloads: Vector4i = simulation_node.get_water_patch_payload_counts()
	var counts := {
		"payload_requested": payloads.y,
		"prewarm_requested": payloads.y - payloads.x,
		"payload_ready": payloads.z,
		"edit_waits": int(simulation_node.is_water_dirty()),
		"stream_pending": int(_stream.has_water_pending_work()),
	}
	counts.merge(simulation_node.get_water_mesh_counts())
	return counts

## Payloads requested (the prewarm's only with the background cache), an edit not drawn and
## acknowledged yet, a road commit not drawn yet, a mesh a shown patch waits for, or the streaming
## core's water patches with work; with the background cache also payloads held for a later build.
func has_pending_render_work(include_background_cache: bool = true) -> bool:
	var payloads: Vector4i = simulation_node.get_water_patch_payload_counts()
	return (
		payloads.x > 0
		or simulation_node.is_water_dirty()
		or not _road_redraws.is_empty()
		or simulation_node.has_pending_water_meshes()
		or _stream.has_water_pending_work()
		or (include_background_cache and (payloads.y > 0 or payloads.z > 0))
	)

func get_water_patch_texture_binding(key: Vector2i) -> Dictionary:
	if not patches.has(key) or not resident_patch_lookup.has(key):
		return {}
	var patch: Dictionary = patches[key]
	var texture: Texture2D = patch.get("depth_texture", null) as Texture2D
	if texture == null:
		return {}
	return {
		"texture": texture,
		"texture_width": int(patch.get("texture_width", 0)),
		"texture_height": int(patch.get("texture_height", 0)),
		"inner_offset_x": int(patch.get("inner_offset_x", 0)),
		"inner_offset_z": int(patch.get("inner_offset_z", 0)),
		"sample_width": int(patch.get("sample_width", 0)),
		"sample_height": int(patch.get("sample_height", 0)),
		"depth_nonzero_count": int(patch.get("depth_nonzero_count", 0)),
		"world_origin_x": float(patch.get("world_origin_x", 0.0)),
		"world_origin_z": float(patch.get("world_origin_z", 0.0)),
		"world_size_x": float(patch.get("world_size_x", 0.0)),
		"world_size_z": float(patch.get("world_size_z", 0.0)),
	}

func _create_patch(key: Vector2i, initial_lod_step: int) -> void:
	if patches.has(key):
		return
	var patch_data: Dictionary = simulation_node.take_water_patch_payload(key)
	if patch_data.is_empty():
		return

	var sample_width := int(patch_data["sample_width"])
	var sample_height := int(patch_data["sample_height"])
	var texture_width := int(patch_data["texture_width"])
	var texture_height := int(patch_data["texture_height"])
	var world_size_x := float(patch_data["world_size_x"])
	var world_size_z := float(patch_data["world_size_z"])
	var world_origin_x := float(patch_data["world_origin_x"])
	var world_origin_z := float(patch_data["world_origin_z"])
	var inner_offset_x := float(patch_data["inner_offset_x"])
	var inner_offset_z := float(patch_data["inner_offset_z"])

	var patch_resources: Dictionary = _acquire_water_patch_resources()
	var depth_image: Image = patch_resources["depth_image"] as Image
	var depth_texture: ImageTexture = _upload_water_patch_depth_texture(
		patch_resources,
		texture_width,
		texture_height,
		_water_patch_depth_bytes(patch_data)
	)

	var depth_signature: int = int(patch_data.get("depth_signature", 0))

	var patch_node: MeshInstance3D = patch_resources["node"] as MeshInstance3D
	patch_node.name = "WaterPatch_%d_%d" % [key.x, key.y]
	patch_node.layers = 0 if _held_draws.has(key) else WaterReflection.WATER_LAYER
	# Same bounds as the terrain patch under it: a margin on every axis drew patches far
	# behind the camera.
	patch_node.extra_cull_margin = 0.0
	patch_node.custom_aabb = TerrainRenderer.patch_cull_aabb(Vector2(world_size_x, world_size_z))
	patch_node.mesh = _empty_water_mesh_resource()
	patch_node.visible = false
	patch_node.position = Vector3(
		world_origin_x + world_size_x * 0.5,
		0.0,
		world_origin_z + world_size_z * 0.5
	)

	var material: ShaderMaterial = patch_resources["material"] as ShaderMaterial
	material.shader = WATER_SHADER
	var height_texture := _terrain_height_texture(key)
	material.set_shader_parameter("heightmap", height_texture)
	material.set_shader_parameter("watermap", depth_texture)
	material.set_shader_parameter("shore_softness_m", SHORE_SOFTNESS_M)
	material.set_shader_parameter("shore_foam_band_m", SHORE_FOAM_BAND_M)
	material.set_shader_parameter("shallow_water_color", SHALLOW_WATER_COLOR)
	material.set_shader_parameter("deep_water_color", DEEP_WATER_COLOR)
	material.set_shader_parameter("foam_color", FOAM_COLOR)
	material.set_shader_parameter("sky_reflection_color", SKY_REFLECTION_COLOR)
	material.set_shader_parameter("water_deep_color_depth_m", WATER_DEEP_COLOR_DEPTH_M)
	material.set_shader_parameter("water_visibility_m", WATER_VISIBILITY_M)
	material.set_shader_parameter("water_fresnel_strength", WATER_FRESNEL_STRENGTH)
	material.set_shader_parameter("water_fresnel_power", WATER_FRESNEL_POWER)
	material.set_shader_parameter("water_sun_glitter_strength", WATER_SUN_GLITTER_STRENGTH)
	material.set_shader_parameter("water_refraction_strength", WATER_REFRACTION_STRENGTH)
	material.set_shader_parameter("water_refraction_mix", WATER_REFRACTION_MIX)
	material.set_shader_parameter(
		"scene_shadow_max_distance_m", SceneLightingConfig.shadow_max_distance_m()
	)
	material.set_shader_parameter(
		"scene_shadow_split_distances_m",
		SceneLightingConfig.shadow_split_distances()
	)
	material.set_shader_parameter("water_surface_smoothing", WATER_DISPLAY_SURFACE_SMOOTHING)
	material.set_shader_parameter("water_surface_blend_radius_texels", WATER_DISPLAY_SURFACE_BLEND_RADIUS_TEXELS)
	material.set_shader_parameter("water_debug_patch_key", Vector2(key.x, key.y))
	material.set_shader_parameter("water_debug_lod_step", float(initial_lod_step))
	material.set_shader_parameter("watermap_texture_size", Vector2(texture_width, texture_height))
	material.set_shader_parameter("inner_sample_offset_texels", Vector2(inner_offset_x, inner_offset_z))
	material.set_shader_parameter("inner_sample_size_texels", Vector2(sample_width, sample_height))
	patch_node.material_override = material
	_ensure_patch_node_parent(patch_node)
	_water_debug_patch_creates += 1

	patches[key] = {
		"node": patch_node,
		"material": material,
		"depth_image": depth_image,
		"depth_texture": depth_texture,
		"height_texture": height_texture,
		"sample_width": sample_width,
		"sample_height": sample_height,
		"texture_width": texture_width,
		"texture_height": texture_height,
		"inner_offset_x": int(inner_offset_x),
		"inner_offset_z": int(inner_offset_z),
		"world_size_x": world_size_x,
		"world_size_z": world_size_z,
		"world_origin_x": world_origin_x,
		"world_origin_z": world_origin_z,
		"lod_step": initial_lod_step,
		"depth_nonzero_count": _patch_visible_depth_count(patch_data),
		"depth_signature": depth_signature,
		"mesh_stats": _empty_water_mesh_stats(initial_lod_step),
		"last_patch_data": _payload_metadata(patch_data),
	}
	_tell_payload_drawn(key, patch_data)

# Tells the meshes' book what payload `key` draws now. True: its node's mesh is none of its own any
# more and goes now. O(1).
func _tell_payload_drawn(key: Vector2i, patch_data: Dictionary) -> bool:
	return simulation_node.water_patch_drawn(key, int(patch_data.get("cover_generation", 0)),
		int(patch_data.get("depth_signature", 0)), _patch_visible_depth_count(patch_data) > 0)

## Draws the built ones of `flat_pairs` anew after a road commit, whose surface cuts the water: at
## once if the payload is there, else in the frame it arrives.
func refresh_road_covered_patches(flat_pairs: PackedInt32Array) -> void:
	var built := PackedInt32Array()
	for key in _dirty_patch_keys(flat_pairs):
		if patches.has(key):
			_road_redraws[key] = true
			built.append_array([key.x, key.y])
	if not built.is_empty():
		simulation_node.request_water_patch_payloads(built)
	for key in _dirty_patch_keys(built):
		_upload_patch(key)

# Draws built `key` from its current payload; false while there is none (it is asked for then).
func _upload_patch(key: Vector2i) -> bool:
	if not patches.has(key):
		return false
	var total_start_us := Time.get_ticks_usec()
	var patch: Dictionary = patches[key]
	var fetch_start_us := total_start_us
	var fetch_elapsed_ms := 0.0
	var patch_data: Dictionary = simulation_node.take_water_patch_payload(key)
	fetch_elapsed_ms += float(Time.get_ticks_usec() - fetch_start_us) / 1000.0
	if patch_data.is_empty():
		return false
	_road_redraws.erase(key)

	patch["last_patch_data"] = _payload_metadata(patch_data)
	var texture_width := int(patch_data["texture_width"])
	var texture_height := int(patch_data["texture_height"])
	var depth_nonzero_count := _patch_visible_depth_count(patch_data)
	var depth_signature: int = int(patch_data.get("depth_signature", 0))
	var depth_signature_changed: bool = int(patch.get("depth_signature", depth_signature - 1)) != depth_signature
	var texture_shape_changed := int(patch.get("texture_width", texture_width)) != texture_width or int(patch.get("texture_height", texture_height)) != texture_height
	var should_upload_textures := depth_signature_changed or texture_shape_changed
	var texture_elapsed_ms := 0.0
	if should_upload_textures:
		var texture_start_us := Time.get_ticks_usec()
		var depth_image: Image = patch["depth_image"]
		var depth_texture: ImageTexture = patch["depth_texture"]
		depth_image.set_data(
			texture_width,
			texture_height,
			false,
			Image.FORMAT_RF,
			_water_patch_depth_bytes(patch_data)
		)
		if texture_shape_changed:
			depth_texture = ImageTexture.create_from_image(depth_image)
			patch["depth_texture"] = depth_texture
			var texture_material: ShaderMaterial = patch["material"]
			texture_material.set_shader_parameter("watermap", depth_texture)
		else:
			depth_texture.update(depth_image)
		TerrainRenderer.trim_upload_image(depth_image, Image.FORMAT_RF)
		texture_elapsed_ms = float(Time.get_ticks_usec() - texture_start_us) / 1000.0
		_water_debug_patch_uploads += 1

	var material: ShaderMaterial = patch["material"]
	material.set_shader_parameter("watermap_texture_size", Vector2(texture_width, texture_height))
	material.set_shader_parameter(
		"inner_sample_offset_texels",
		Vector2(float(patch_data["inner_offset_x"]), float(patch_data["inner_offset_z"]))
	)
	material.set_shader_parameter(
		"inner_sample_size_texels",
		Vector2(int(patch_data["sample_width"]), int(patch_data["sample_height"]))
	)
	var patch_node: MeshInstance3D = patch["node"]
	var world_size_x := float(patch_data["world_size_x"])
	var world_size_z := float(patch_data["world_size_z"])
	# The stream node hears from the book what this changes for the patch's ground (`TERRAIN-58`).
	if _tell_payload_drawn(key, patch_data):
		_set_patch_mesh(patch, null, {})
	patch["sample_width"] = int(patch_data["sample_width"])
	patch["sample_height"] = int(patch_data["sample_height"])
	patch["texture_width"] = texture_width
	patch["texture_height"] = texture_height
	patch["inner_offset_x"] = int(patch_data["inner_offset_x"])
	patch["inner_offset_z"] = int(patch_data["inner_offset_z"])
	patch["world_size_x"] = world_size_x
	patch["world_size_z"] = world_size_z
	patch["world_origin_x"] = float(patch_data["world_origin_x"])
	patch["world_origin_z"] = float(patch_data["world_origin_z"])
	patch["depth_nonzero_count"] = depth_nonzero_count
	patch["depth_signature"] = depth_signature
	patch_node.position = Vector3(
		float(patch_data["world_origin_x"]) + world_size_x * 0.5,
		0.0,
		float(patch_data["world_origin_z"]) + world_size_z * 0.5
	)
	patch_bounds_changed.emit(key)
	if _terrain_debug_enabled:
		var total_elapsed_ms := float(Time.get_ticks_usec() - total_start_us) / 1000.0
		if total_elapsed_ms >= 2.0:
			var mesh_stats: Dictionary = patch["mesh_stats"]
			_water_debug_log(
				"water_upload key=(%d,%d) depth_nonzero=%d depth_changed=%s mesh_cells=%d full=%d partial=%d conservative=%d dry=%d road_clipped=%d mesh_tris=%d texture_ms=%.3f fetch_ms=%.3f total_ms=%.3f"
				% [
					key.x,
					key.y,
					depth_nonzero_count,
					str(depth_signature_changed),
					int(mesh_stats.get("cells_total", 0)),
					int(mesh_stats.get("full_cells", 0)),
					int(mesh_stats.get("partial_cells", 0)),
					int(mesh_stats.get("conservative_cells", 0)),
					int(mesh_stats.get("dry_cells", 0)),
					int(mesh_stats.get("road_clipped_cells", 0)),
					int(mesh_stats.get("emitted_triangles", 0)),
					texture_elapsed_ms,
					fetch_elapsed_ms,
					total_elapsed_ms,
				]
			)
	return true

# The streaming core's units (`RENDER-32-M`, `stream/layers/terrain.rs`): the StreamNode makes
# the terrain's resident patches the water's and calls these, one unit at a time under its frame
# budget. None of them calls the StreamNode back (it is mid-frame): what it must know is returned,
# and it tells the meshes' book (`RENDER-58`) what each did.

## Makes `key` resident at mesh step `step`, building its node from its payload if needed.
## Answers Vector2i(status, -1): status 0 resident, 1 no payload (requested again).
func stream_activate(key: Vector2i, step: int) -> Vector2i:
	if resident_patch_lookup.has(key):
		return Vector2i(0, -1)
	if not patches.has(key):
		_create_patch(key, step)
	var patch: Dictionary = patches.get(key, {})
	if patch.is_empty():
		return Vector2i(1, -1)
	stream_set_lod(key, step)
	var patch_node: MeshInstance3D = patch["node"]
	patch_node.visible = true
	resident_patch_lookup[key] = true
	patch_bounds_changed.emit(key)
	# In the show itself (`TERRAIN-66`): the stream node shows after this script's _process, so a
	# bind queued for it came a frame late, and a patch built before its ground drew that frame on
	# the 2 x 2 zero fallback, its surface near 0 m under its own lake bed. O(1).
	bind_patch_height_texture(key)
	_refresh_terrain_patch_binding(key)
	return Vector2i(0, -1)

## Holds `key`'s own draw while its ground's backdrop cell draws flat water (`RENDER-128`), or lets
## it go. The node's visibility stays the streaming core's. O(1).
func stream_hold_draw(key: Vector2i, held: bool) -> void:
	if held:
		_held_draws[key] = true
	else:
		_held_draws.erase(key)
	if patches.has(key):
		(patches[key]["node"] as MeshInstance3D).layers = 0 if held else WaterReflection.WATER_LAYER

## Hides resident `key`, whose terrain patch left.
func stream_deactivate(key: Vector2i) -> void:
	if not resident_patch_lookup.has(key):
		return
	resident_patch_lookup.erase(key)
	if patches.has(key):
		var patch_node: MeshInstance3D = patches[key]["node"]
		patch_node.visible = false
		_refresh_terrain_patch_binding(key)
	patch_bounds_changed.emit(key)

## Builds `key`'s node hidden at mesh step `step` (prewarm). Answers -1, or -2 when nothing was
## built (its payload went).
func stream_build(key: Vector2i, step: int) -> int:
	if not patches.has(key):
		_create_patch(key, step)
	if not patches.has(key):
		return -2
	(patches[key]["node"] as MeshInstance3D).visible = false
	patch_bounds_changed.emit(key)
	return -1

## Built `key` draws at mesh step `step` from now on; the mesh follows (`stream_set_mesh`).
func stream_set_lod(key: Vector2i, step: int) -> void:
	var patch: Dictionary = patches.get(key, {})
	if patch.is_empty() or int(patch["lod_step"]) == step:
		return
	patch["lod_step"] = step
	(patch["material"] as ShaderMaterial).set_shader_parameter("water_debug_lod_step", float(step))

## Hangs `mesh` on built `key`'s node, or no mesh (null). `stats` are its counters for the debug
## lines. O(1).
func stream_set_mesh(key: Vector2i, mesh: ArrayMesh, stats: Dictionary) -> void:
	var patch: Dictionary = patches.get(key, {})
	if patch.is_empty():
		return
	_set_patch_mesh(patch, mesh, stats)
	patch_bounds_changed.emit(key)

func _set_patch_mesh(patch: Dictionary, mesh: ArrayMesh, stats: Dictionary) -> void:
	(patch["node"] as MeshInstance3D).mesh = mesh if mesh != null else _empty_water_mesh_resource()
	patch["mesh_stats"] = stats if mesh != null else _empty_water_mesh_stats(int(patch["lod_step"]))

## Releases built, hidden `key` (`TERRAIN-41` B1: beyond the budget's release rectangle): its
## node, material and depth texture go back to the pool. Answers 0 released, 1 nothing built, 3 busy
## (still drawn).
func stream_release(key: Vector2i) -> int:
	if not patches.has(key):
		return 1
	if resident_patch_lookup.has(key):
		return 3
	_free_patch(key)
	return 0

# Frees built `key`'s node back to the pool. Calls the stream node nothing (a release runs
# inside its frame).
func _free_patch(key: Vector2i) -> void:
	var patch: Dictionary = patches[key]
	_release_water_patch_resources(patch)
	patches.erase(key)
	resident_patch_lookup.erase(key)
	_road_redraws.erase(key)
	_refresh_terrain_patch_binding(key)
	patch_bounds_changed.emit(key)
	_water_debug_patch_removes += 1

func _clear_patches() -> void:
	for key in patches.keys():
		var patch: Dictionary = patches[key]
		_release_water_patch_resources(patch)
	patches.clear()
	resident_patch_lookup.clear()
	_held_draws.clear()
	_road_redraws.clear()
	patches_cleared.emit()

func _prewarm_water_patch_resource_pool() -> void:
	while patch_resource_pool.size() < WATER_PATCH_RESOURCE_POOL_PREWARM_COUNT:
		patch_resource_pool.append(_new_water_patch_resources())
		_water_resource_pool_prewarm_count += 1

func _acquire_water_patch_resources() -> Dictionary:
	var resources: Dictionary
	if patch_resource_pool.is_empty():
		resources = _new_water_patch_resources()
		_water_resource_pool_miss_count += 1
	else:
		resources = patch_resource_pool.pop_back() as Dictionary
		_water_resource_pool_hit_count += 1
	var patch_node: MeshInstance3D = resources["node"] as MeshInstance3D
	patch_node.visible = false
	patch_node.mesh = _empty_water_mesh_resource()
	patch_node.position = Vector3.ZERO
	_ensure_patch_node_parent(patch_node)
	return resources

func _release_water_patch_resources(patch: Dictionary) -> void:
	var patch_node: MeshInstance3D = patch.get("node", null) as MeshInstance3D
	if patch_node == null:
		return
	var material: ShaderMaterial = patch.get("material", null) as ShaderMaterial
	var depth_image: Image = patch.get("depth_image", null) as Image
	var depth_texture: ImageTexture = patch.get("depth_texture", null) as ImageTexture
	patch_node.visible = false
	patch_node.mesh = _empty_water_mesh_resource()
	patch_node.position = Vector3.ZERO
	patch_node.name = "WaterPatchPool"
	patch_node.layers = WaterReflection.WATER_LAYER
	if material != null:
		material.shader = WATER_SHADER
		patch_node.material_override = material
	if patch_resource_pool.size() >= WATER_PATCH_RESOURCE_POOL_MAX:
		patch_node.queue_free()
		return
	patch_resource_pool.append({
		"node": patch_node,
		"material": material,
		"depth_image": depth_image,
		"depth_texture": depth_texture,
		"depth_texture_width": int(patch.get("texture_width", 0)),
		"depth_texture_height": int(patch.get("texture_height", 0)),
	})
	_water_resource_pool_release_count += 1

func _new_water_patch_resources() -> Dictionary:
	var patch_node := MeshInstance3D.new()
	patch_node.name = "WaterPatchPool"
	patch_node.layers = WaterReflection.WATER_LAYER
	SceneLightingConfig.apply_shadow_policy(
		patch_node,
		SceneLightingConfig.SHADOW_RECEIVER_ONLY,
		"water"
	)
	patch_node.extra_cull_margin = WATER_PATCH_EXTRA_CULL_MARGIN_M
	patch_node.mesh = _empty_water_mesh_resource()
	patch_node.visible = false

	var material := ShaderMaterial.new()
	material.shader = WATER_SHADER
	patch_node.material_override = material

	var texture_size: Vector2i = _water_default_patch_texture_size()
	var depth_image := Image.create(texture_size.x, texture_size.y, false, Image.FORMAT_RF)
	depth_image.fill(Color.BLACK)
	var depth_texture := ImageTexture.create_from_image(depth_image)

	add_child(patch_node)
	return {
		"node": patch_node,
		"material": material,
		"depth_image": depth_image,
		"depth_texture": depth_texture,
		"depth_texture_width": texture_size.x,
		"depth_texture_height": texture_size.y,
	}

func _water_default_patch_texture_size() -> Vector2i:
	var sample_count: int = max(2, terrain_patch_interval_cells + 1)
	return Vector2i(sample_count + 2, sample_count + 2)

func _upload_water_patch_depth_texture(
	resources: Dictionary,
	texture_width: int,
	texture_height: int,
	depth_bytes: PackedByteArray
) -> ImageTexture:
	var depth_image: Image = resources["depth_image"] as Image
	depth_image.set_data(texture_width, texture_height, false, Image.FORMAT_RF, depth_bytes)
	var depth_texture: ImageTexture = resources.get("depth_texture", null) as ImageTexture
	var old_width: int = int(resources.get("depth_texture_width", 0))
	var old_height: int = int(resources.get("depth_texture_height", 0))
	if depth_texture != null and old_width == texture_width and old_height == texture_height:
		depth_texture.update(depth_image)
	else:
		depth_texture = ImageTexture.create_from_image(depth_image)
		resources["depth_texture"] = depth_texture
	# The patch keeps no depth samples once uploaded (`TERRAIN-41` B2).
	TerrainRenderer.trim_upload_image(depth_image, Image.FORMAT_RF)
	resources["depth_texture_width"] = texture_width
	resources["depth_texture_height"] = texture_height
	return depth_texture

func _empty_water_mesh_resource() -> ArrayMesh:
	if empty_water_mesh == null:
		empty_water_mesh = ArrayMesh.new()
	return empty_water_mesh

func _ensure_patch_node_parent(patch_node: MeshInstance3D) -> void:
	if patch_node.get_parent() == null:
		add_child(patch_node)

func _reset_water_resource_pool_perf_counters() -> void:
	_water_resource_pool_hit_count = 0
	_water_resource_pool_miss_count = 0
	_water_resource_pool_release_count = 0
	_water_resource_pool_prewarm_count = 0

func _dirty_patch_keys(flat_pairs: PackedInt32Array) -> Array[Vector2i]:
	var keys: Array[Vector2i] = []
	var pair_count := flat_pairs.size() / 2
	for index in range(pair_count):
		keys.append(Vector2i(flat_pairs[index * 2], flat_pairs[index * 2 + 1]))
	return keys

func road_geometry_debug_patch_lines(flat_pairs: PackedInt32Array) -> Array[String]:
	var lines: Array[String] = []
	lines.append(_road_geometry_water_border_line())
	var keys: Array[Vector2i] = _dirty_patch_keys(flat_pairs)
	if keys.is_empty():
		lines.append("water_patch none")
		return lines
	for key in keys:
		var patch: Dictionary = patches.get(key, {})
		var patch_data: Dictionary = patch.get("last_patch_data", {})
		if patch_data.is_empty():
			lines.append("water_patch key=(%d,%d) missing_cached_patch_data=true" % [key.x, key.y])
			continue
		var patch_node: MeshInstance3D = patch.get("node", null) as MeshInstance3D
		var mesh: Mesh = null
		if patch_node != null:
			mesh = patch_node.mesh
		# The patch keeps no depth samples (`TERRAIN-41` B2): read back from its texture.
		var depth_texture: Texture2D = patch.get("depth_texture", null) as Texture2D
		var depth_image: Image = depth_texture.get_image() if depth_texture != null else null
		var depth_payload := {"depth_bytes": depth_image.get_data() if depth_image != null else PackedByteArray()}
		var depth_stats: Dictionary = _water_patch_depth_stats(depth_payload)
		var baseline_stats: Dictionary = {}
		if simulation_node.has_method("get_water_patch_debug"):
			baseline_stats = simulation_node.get_water_patch_debug(key.x, key.y) as Dictionary
		var depth_sample_count: int = _water_patch_depth_sample_count(depth_payload)
		var baseline_sample_count: int = int(baseline_stats.get("total_samples", depth_sample_count))
		var baseline_nonzero_count: int = int(baseline_stats.get("baseline_nonzero", -1))
		var mesh_stats: Dictionary = patch.get(
			"mesh_stats",
			_empty_water_mesh_stats(int(patch.get("lod_step", 1)))
		)
		lines.append(
			"water_patch key=(%d,%d) resident=%s mesh=\"%s\" sample=%dx%d texture=%dx%d world_origin=(%.3f,%.3f) world_size=(%.3f,%.3f) depth_nonzero=%d/%d depth_min=%.3f depth_max=%.3f depth_sum=%.3f baseline_nonzero=%d/%d baseline_max=%.3f baseline_sum=%.3f mesh_lod=%d mesh_cells=%d mesh_full=%d mesh_partial=%d mesh_conservative=%d mesh_dry=%d mesh_road_clipped=%d mesh_tris=%d"
			% [
				key.x,
				key.y,
				str(resident_patch_lookup.has(key)),
				RenderDebug.mesh_label(mesh),
				int(patch_data["sample_width"]),
				int(patch_data["sample_height"]),
				int(patch_data["texture_width"]),
				int(patch_data["texture_height"]),
				float(patch_data["world_origin_x"]),
				float(patch_data["world_origin_z"]),
				float(patch_data["world_size_x"]),
				float(patch_data["world_size_z"]),
				int(depth_stats.get("nonzero", 0)),
				depth_sample_count,
				float(depth_stats.get("min", 0.0)),
				float(depth_stats.get("max", 0.0)),
				float(depth_stats.get("sum", 0.0)),
				baseline_nonzero_count,
				baseline_sample_count,
				float(baseline_stats.get("baseline_max", -1.0)),
				float(baseline_stats.get("baseline_sum", -1.0)),
				int(mesh_stats.get("lod_step", patch.get("lod_step", 1))),
				int(mesh_stats.get("cells_total", 0)),
				int(mesh_stats.get("full_cells", 0)),
				int(mesh_stats.get("partial_cells", 0)),
				int(mesh_stats.get("conservative_cells", 0)),
				int(mesh_stats.get("dry_cells", 0)),
				int(mesh_stats.get("road_clipped_cells", 0)),
				int(mesh_stats.get("emitted_triangles", 0)),
			]
		)
		if baseline_nonzero_count > 0 and simulation_node.has_method("get_water_patch_authored_fill_debug"):
			var fill_debug: Array = simulation_node.get_water_patch_authored_fill_debug(key.x, key.y) as Array
			if fill_debug.is_empty():
				lines.append(
					"water_patch_baseline_fill key=(%d,%d) contributors=0 warning=baseline_without_authored_contributor"
					% [key.x, key.y]
				)
			for fill_variant in fill_debug:
				var fill: Dictionary = fill_variant as Dictionary
				lines.append(
					"water_patch_baseline_fill key=(%d,%d) kind=%s index=%d preview=%s seed=(%.1f,%.1f) surface=%.3f filled_cells=%d touches_edge=%s patch_nonzero=%d patch_max=%.3f patch_sum=%.3f"
					% [
						key.x,
						key.y,
						str(fill.get("kind", "unknown")),
						int(fill.get("fill_index", -999)),
						str(bool(fill.get("preview", false))),
						float(fill.get("world_x", 0.0)),
						float(fill.get("world_z", 0.0)),
						float(fill.get("surface_elevation_m", 0.0)),
						int(fill.get("filled_cells", 0)),
						str(bool(fill.get("touches_world_edge", false))),
						int(fill.get("patch_nonzero_samples", 0)),
						float(fill.get("patch_max_depth_m", 0.0)),
						float(fill.get("patch_sum_depth_m", 0.0)),
					]
				)
	return lines

func _road_geometry_water_border_line() -> String:
	var border_depths: PackedFloat32Array = simulation_node.get_water_border_depths()
	var depth_stats: Dictionary = RenderDebug.float_stats(border_depths)
	var border_mesh: Mesh = null
	if water_border_instance != null:
		border_mesh = water_border_instance.mesh
	var terrain_revision: int = _current_terrain_border_revision()
	return (
		"water_border mesh=\"%s\" terrain_border_revision=%d depth_nonzero=%d/%d depth_min=%.3f depth_max=%.3f depth_sum=%.3f"
		% [
			RenderDebug.mesh_label(border_mesh),
			terrain_revision,
			int(depth_stats.get("nonzero", 0)),
			border_depths.size(),
			float(depth_stats.get("min", 0.0)),
			float(depth_stats.get("max", 0.0)),
			float(depth_stats.get("sum", 0.0)),
		]
	)

func _patch_visible_depth_count(patch_data: Dictionary) -> int:
	return int(patch_data.get("depth_nonzero_count", 1))

# What a built patch keeps of its payload (`TERRAIN-41` B2): the metadata, without the depth
# samples, which live on in its texture. A shallow copy. O(fields).
static func _payload_metadata(patch_data: Dictionary) -> Dictionary:
	var kept := patch_data.duplicate()
	kept.erase("depth_bytes")
	return kept

func _water_patch_depth_bytes(patch_data: Dictionary) -> PackedByteArray:
	return patch_data["depth_bytes"] as PackedByteArray

func _water_patch_depth_stats(patch_data: Dictionary) -> Dictionary:
	# Decode the same native f32 byte payload used by the depth texture upload.
	return RenderDebug.float_stats(_water_patch_depth_bytes(patch_data).to_float32_array())

func _water_patch_depth_sample_count(patch_data: Dictionary) -> int:
	return _water_patch_depth_bytes(patch_data).size() >> 2

func _empty_water_mesh_stats(lod_step: int) -> Dictionary:
	return {
		"lod_step": lod_step,
		"cells_total": 0,
		"full_cells": 0,
		"partial_cells": 0,
		"conservative_cells": 0,
		"dry_cells": 0,
		"road_clipped_cells": 0,
		"emitted_vertices": 0,
		"emitted_triangles": 0,
	}

func _ensure_fallback_height_texture() -> void:
	if fallback_height_texture != null:
		return
	var image := Image.create(2, 2, false, Image.FORMAT_RF)
	image.fill(Color.BLACK)
	fallback_height_texture = ImageTexture.create_from_image(image)

func _terrain_height_texture(key: Vector2i) -> Texture2D:
	if terrain_node != null and terrain_node.has_method("get_patch_height_texture"):
		var texture: Texture2D = terrain_node.get_patch_height_texture(key)
		if texture != null:
			return texture
	return fallback_height_texture

## Binds built `key`'s material to its terrain patch's current height texture (the 2 x 2 zero
## fallback while the terrain has none): at the show, and from the terrain's commit, which
## replaces that texture (`TERRAIN-66`). Calls nothing back, so a stream unit may call it. O(1).
func bind_patch_height_texture(key: Vector2i) -> void:
	var patch: Dictionary = patches.get(key, {})
	if patch.is_empty():
		return
	var material: ShaderMaterial = patch["material"]
	var next_texture := _terrain_height_texture(key)
	if patch.get("height_texture") == next_texture:
		return
	patch["height_texture"] = next_texture
	material.set_shader_parameter("heightmap", next_texture)
	_water_debug_height_rebinds += 1

# Tells the terrain `key`'s water texture changed: terrain.gd queues the sync (drawn patches
# first; it dedupes and budgets them) and calls nothing back, so a stream unit may call it. O(1).
func _refresh_terrain_patch_binding(key: Vector2i) -> void:
	if terrain_node == null:
		return
	if terrain_node.has_method("refresh_water_patch_binding"):
		terrain_node.refresh_water_patch_binding(key)
	elif terrain_node.has_method("refresh_water_patch_bindings"):
		terrain_node.refresh_water_patch_bindings()

func _ensure_water_border_visual() -> void:
	if water_border_instance == null:
		water_border_instance = MeshInstance3D.new()
		water_border_instance.name = "WaterBorderCurtain"
		water_border_instance.layers = WaterReflection.WATER_LAYER
		SceneLightingConfig.apply_shadow_policy(
			water_border_instance,
			SceneLightingConfig.SHADOW_RECEIVER_ONLY,
			"water"
		)
		water_border_instance.extra_cull_margin = WATER_PATCH_EXTRA_CULL_MARGIN_M
		add_child(water_border_instance)
	if water_border_material == null:
		water_border_material = ShaderMaterial.new()
		water_border_material.shader = BORDER_CURTAIN_SHADER
		water_border_material.set_shader_parameter("shallow_water_color", SHALLOW_WATER_COLOR)
		water_border_material.set_shader_parameter("deep_water_color", DEEP_WATER_COLOR)
	water_border_instance.material_override = water_border_material

func _rebuild_water_border() -> void:
	_ensure_water_border_visual()
	if terrain_node == null or not terrain_node.has_method("get_border_loop_positions"):
		water_border_instance.mesh = null
		return

	var border_loop_positions: PackedVector3Array = terrain_node.get_border_loop_positions()
	var border_depths: PackedFloat32Array = simulation_node.get_water_border_depths()
	if border_loop_positions.size() < 4 or border_loop_positions.size() != border_depths.size():
		water_border_instance.mesh = null
		terrain_border_revision = _current_terrain_border_revision()
		return

	var surface_tool := SurfaceTool.new()
	surface_tool.begin(Mesh.PRIMITIVE_TRIANGLES)
	var segment_count := 0
	for index in range(border_loop_positions.size()):
		var next_index := (index + 1) % border_loop_positions.size()
		segment_count += _add_water_border_segment(
			surface_tool,
			border_loop_positions[index],
			border_loop_positions[next_index],
			float(border_depths[index]),
			float(border_depths[next_index])
		)

	if segment_count == 0:
		water_border_instance.mesh = null
	else:
		water_border_instance.mesh = surface_tool.commit()
		water_border_instance.material_override = water_border_material
	_water_debug_border_rebuilds += 1

	terrain_border_revision = _current_terrain_border_revision()

func _add_water_border_segment(
	surface_tool: SurfaceTool,
	terrain_top_a: Vector3,
	terrain_top_b: Vector3,
	depth_a: float,
	depth_b: float
) -> int:
	if depth_a <= WATER_BORDER_MIN_DEPTH_M and depth_b <= WATER_BORDER_MIN_DEPTH_M:
		return 0

	var top_a: Vector3 = terrain_top_a + Vector3(0.0, depth_a + 0.02, 0.0)
	var top_b: Vector3 = terrain_top_b + Vector3(0.0, depth_b + 0.02, 0.0)
	var max_depth: float = max(depth_a, depth_b)
	_add_water_border_quad(surface_tool, top_a, top_b, terrain_top_b, terrain_top_a, depth_a, depth_b, max_depth)
	return 1

func _add_water_border_quad(
	surface_tool: SurfaceTool,
	top0: Vector3,
	top1: Vector3,
	bottom1: Vector3,
	bottom0: Vector3,
	depth0: float,
	depth1: float,
	max_depth: float
) -> void:
	var normal := (top1 - top0).cross(bottom0 - top0).normalized()
	_add_water_border_vertex(surface_tool, top0, normal, Vector2(0.0, 0.0), depth0, max_depth)
	_add_water_border_vertex(surface_tool, top1, normal, Vector2(1.0, 0.0), depth1, max_depth)
	_add_water_border_vertex(surface_tool, bottom1, normal, Vector2(1.0, 1.0), depth1, max_depth)
	_add_water_border_vertex(surface_tool, top0, normal, Vector2(0.0, 0.0), depth0, max_depth)
	_add_water_border_vertex(surface_tool, bottom1, normal, Vector2(1.0, 1.0), depth1, max_depth)
	_add_water_border_vertex(surface_tool, bottom0, normal, Vector2(0.0, 1.0), depth0, max_depth)

func _add_water_border_vertex(
	surface_tool: SurfaceTool,
	position: Vector3,
	normal: Vector3,
	uv: Vector2,
	local_depth_m: float,
	max_depth_m: float
) -> void:
	var encoded_depth := 0.0
	if max_depth_m > 0.001:
		encoded_depth = clamp(local_depth_m / max_depth_m, 0.0, 1.0)
	surface_tool.set_normal(normal)
	surface_tool.set_uv(uv)
	surface_tool.set_color(Color(encoded_depth, 0.0, 0.0, clamp(local_depth_m / 10.0, 0.0, 1.0)))
	surface_tool.add_vertex(position)

func _current_terrain_border_revision() -> int:
	if terrain_node != null and terrain_node.has_method("get_border_revision"):
		return int(terrain_node.get_border_revision())
	return -1

func _record_water_debug_frame(
	delta: float,
	frame_elapsed_ms: float,
	upload_elapsed_ms: float,
	border_elapsed_ms: float
) -> void:
	_water_debug_elapsed_s += delta
	_water_debug_frames += 1
	_water_debug_frame_ms_total += frame_elapsed_ms
	_water_debug_frame_ms_max = maxf(_water_debug_frame_ms_max, frame_elapsed_ms)
	_water_debug_upload_ms_total += upload_elapsed_ms
	_water_debug_border_ms_total += border_elapsed_ms
	if _water_debug_elapsed_s < WATER_DEBUG_LOG_INTERVAL_S:
		return

	var frames := maxf(1.0, float(_water_debug_frames))
	_water_debug_log(
		"water resident=%d creates=%d removes=%d uploads=%d rebinds=%d border_rebuilds=%d avg_ms=%.3f max_ms=%.3f upload_ms=%.3f border_ms=%.3f visual=%d"
		% [
			resident_patch_lookup.size(),
			_water_debug_patch_creates,
			_water_debug_patch_removes,
			_water_debug_patch_uploads,
			_water_debug_height_rebinds,
			_water_debug_border_rebuilds,
			_water_debug_frame_ms_total / frames,
			_water_debug_frame_ms_max,
			_water_debug_upload_ms_total / frames,
			_water_debug_border_ms_total / frames,
			MetrumDebug.visual_mode_index("terrain_visual"),
		]
	)
	_reset_water_debug_counters()

func _reset_water_debug_counters() -> void:
	_water_debug_elapsed_s = 0.0
	_water_debug_frames = 0
	_water_debug_frame_ms_total = 0.0
	_water_debug_frame_ms_max = 0.0
	_water_debug_upload_ms_total = 0.0
	_water_debug_border_ms_total = 0.0
	_water_debug_patch_creates = 0
	_water_debug_patch_removes = 0
	_water_debug_patch_uploads = 0
	_water_debug_height_rebinds = 0
	_water_debug_border_rebuilds = 0

func _water_debug_log(message: String) -> void:
	if _terrain_debug_enabled:
		MetrumDebug.log("terrain", message)
