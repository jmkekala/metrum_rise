# SPDX-License-Identifier: GPL-3.0-or-later

## Water patch renderer — uploads chunk-local visible water patches and world-edge water curtains.
##
## Rust methods called: get_water_patch_debug(), get_water_patch_authored_fill_debug(),
##   get_dirty_water_patch_payload_states(), get_water_border_depths(),
##   request_water_patch_payloads(), poll_ready_water_patch_payloads(),
##   request_water_patch_meshes(), poll_ready_water_patch_meshes(),
##   clear_water_patch_mesh_cache(), drop_unrequested_water_patch_meshes(), is_water_dirty(),
##   acknowledge_water_patches()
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
const WATER_PATCH_PAYLOAD_POLL_BUDGET_PER_FRAME := 64
const WATER_PATCH_MESH_REQUEST_BUDGET_PER_FRAME := 8
const WATER_PATCH_MESH_BUSY_REQUEST_BUDGET_PER_FRAME := 4
const WATER_PATCH_MESH_BACKLOG_REQUEST_THRESHOLD := 96
const WATER_PATCH_MESH_BACKLOG_REQUEST_BUDGET_PER_FRAME := 16
const WATER_PATCH_MESH_SUBMIT_BATCH_SIZE := 8
const WATER_PATCH_MESH_SUBMIT_BUDGET_MS := 1.0
const WATER_PATCH_MESH_REFRESH_SOFT_BUDGET_MS := 2.25
const WATER_PATCH_MESH_PENDING_SOFT_LIMIT := 48
const WATER_PATCH_MESH_PENDING_HARD_LIMIT := 96
const WATER_PATCH_MESH_POLL_BUDGET_PER_FRAME := 2
const WATER_PATCH_MESH_POLL_BACKLOG_BUDGET_PER_FRAME := 8
const WATER_PATCH_MESH_POLL_HEADROOM_BUDGET_PER_FRAME := 12
const WATER_PATCH_MESH_POLL_BACKLOG_THRESHOLD := 16
const WATER_PATCH_MESH_READY_BACKLOG_BOOST_THRESHOLD := 32
const WATER_PATCH_MESH_APPLY_QUEUE_SOFT_LIMIT := 8
const WATER_PATCH_MESH_APPLY_QUEUE_HARD_LIMIT := 16
const WATER_PATCH_MESH_APPLY_MAX_PER_FRAME := 4
const WATER_PATCH_MESH_APPLY_HEADROOM_MAX_PER_FRAME := 6
const WATER_PATCH_MESH_APPLY_BUDGET_MS := 2.5
const WATER_PATCH_MESH_APPLY_HEADROOM_BUDGET_MS := 3.5
const WATER_PATCH_MESH_APPLY_BUDGET_BYTES := 1400000
const WATER_PATCH_MESH_APPLY_HEADROOM_BUDGET_BYTES := 2200000
const WATER_PATCH_MESH_APPLY_QUEUE_SOFT_BYTES := 1600000
const WATER_PATCH_MESH_APPLY_QUEUE_HARD_BYTES := 3200000
const WATER_PATCH_MESH_APPLY_HEADROOM_FRAME_MS := 5.0
const WATER_PATCH_MESH_APPLY_HEADROOM_PREVIOUS_APPLY_MS := 1.4
# `_mesh_need`'s answers (`TERRAIN-41` L2).
const MESH_NEED_NONE := 0
const MESH_NEED_HOLE := 1
const MESH_NEED_UPGRADE := 2
# The detail step of a kept mesh (`TERRAIN-63`; Rust's `kept_meshes::KEPT_WATER_STEP`): the coarsest.
const KEPT_WATER_STEP := 8
# Behind the loading screen (the load's preload, `TERRAIN-63` round W2) no gameplay frame is shown,
# so the mesh pipeline's per-frame counts above, which made its rate the display's, give way to a
# time slice for all three causes (holes, upgrades, kept): applies until PRELOAD_MESH_APPLY_MS of
# the frame (the preload's water texture sync slice, `terrain.gd`), every arrived mesh polled, and
# requests submitted within PRELOAD_MESH_SUBMIT_MS while fewer than PRELOAD_MESH_IN_FLIGHT keys and
# PRELOAD_MESH_IN_FLIGHT_BYTES of their largest meshes are out or waiting for their apply (a step-1
# mesh is up to 786 KB: the bound keeps a near view's arrays from holding hundreds of megabytes).
# The install ledger's room is the gameplay frame's and is not consulted. What is asked for and in
# which order does not change. The cap functions read `_mesh_preload` (set once a frame) and return
# today's numbers outside the preload.
const PRELOAD_MESH_APPLY_MS := 25.0
const PRELOAD_MESH_SUBMIT_MS := 5.0
const PRELOAD_MESH_IN_FLIGHT := 256
const PRELOAD_MESH_IN_FLIGHT_BYTES := 64 * 1024 * 1024

@onready var simulation_node = $"../SimulationNode"
@onready var terrain_node = $"../Terrain"
@onready var _stream: Node = get_node_or_null("../StreamNode")

var patches: Dictionary = {}
# The budget's extras (`TERRAIN-41` B1): bytes of the meshes the built patches' nodes hold (the
# arrays uploaded), a running sum kept at every change, and the last totals reported.
var _mesh_bytes: int = 0
var _extras_sent := Vector2i(-1, -1)
var resident_patch_lookup: Dictionary = {}
# Patches whose own draw the stream node holds (stream_hold_draw).
var _held_draws := {}
var patch_payload_requested: Dictionary = {}
# The prewarm's requests among them (the budget's fill, `TERRAIN-41`): a settled view does not
# wait for them, as terrain.gd's. A key the core wants drawn leaves it.
var _prewarm_requests: Dictionary = {}
var patch_payload_ready: Dictionary = {}
var pending_water_ack_states: PackedInt64Array = PackedInt64Array()
# The mesh requests by cause (`TERRAIN-41` L2): `mesh_refresh_queue` for holes (a wet resident
# patch whose node draws no mesh of its cover and depth), `mesh_upgrade_queue` for upgrades (it
# draws one at another step), which are submitted and applied only inside the install ledger's
# upgrade room. `mesh_refresh_requested_lod` holds every request's step, `mesh_refresh_upgrade`
# the keys whose request is an upgrade; a queue's entry of the other cause is skipped.
var mesh_refresh_queue: Array[Vector2i] = []
var mesh_upgrade_queue: Array[Vector2i] = []
var mesh_refresh_requested_lod: Dictionary = {}
var mesh_refresh_upgrade: Dictionary = {}
var mesh_pending_lod: Dictionary = {}
var mesh_apply_queue: Array[Dictionary] = []
# The kept cause (`TERRAIN-63`): meshes of KEPT_WATER_STEP for built, hidden, wet patches without
# one, asked for by the stream node's book (`stream_request_meshes`), which decides which, how many
# and in which order. Submitted after the holes and upgrades and applied after them, each only
# inside the install ledger's room, to a hidden node. `mesh_kept_requested` holds the keys waiting
# for their submit (queue entries without one are stale), `mesh_pending_kept` those submitted (key
# to step); polled meshes wait in their own apply queue, apart from the view's. A patch whose mesh
# came by this cause and was not shown since carries `kept_mesh`; its bytes are summed apart
# (`_kept_mesh_bytes`), so they never move the budget's places.
var mesh_kept_queue: Array[Vector2i] = []
var mesh_kept_requested: Dictionary = {}
var mesh_pending_kept: Dictionary = {}
var mesh_kept_apply_queue: Array[Dictionary] = []
var _kept_mesh_bytes: int = 0
var _kept_sent: int = -1
var full_water_grid_mesh_cache: Dictionary = {}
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
var _water_mesh_ready_backlog_estimate: int = 0
var _water_mesh_last_frame_elapsed_ms: float = 0.0
var _water_mesh_last_apply_elapsed_ms: float = 0.0
# The view's mesh applies the frame's apply stage processed (the kept stage takes what is left).
var _water_mesh_applies_processed: int = 0
# Where the mesh pipeline's next charge to the install ledger starts (Time ticks, us).
var _mesh_charge_from_us: int = 0
# The load's preload runs this frame (`TERRAIN-63` W2: the preload's caps), and the estimated mesh
# bytes its submits may still put in flight this frame.
var _mesh_preload := false
var _mesh_preload_room_bytes := 0
# Shown patches whose node kept the mesh they need, since the last perf record.
var _water_mesh_reshow_kept_count: int = 0
var _water_resource_pool_hit_count: int = 0
var _water_resource_pool_miss_count: int = 0
var _water_resource_pool_release_count: int = 0
var _water_resource_pool_prewarm_count: int = 0
var _water_full_grid_mesh_cache_hit_count: int = 0
var _water_full_grid_mesh_cache_miss_count: int = 0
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
	_water_mesh_ready_backlog_estimate = 0
	_water_mesh_last_frame_elapsed_ms = 0.0
	_water_mesh_last_apply_elapsed_ms = 0.0
	_reset_water_debug_counters()
	_clear_patches()
	# Residency follows the terrain's resident patches and levels the same rule; both, and the
	# prewarm, are the streaming core's (`RENDER-32-M`), which calls the stream_* units below.
	_stream.reset_water_patches(self)
	_ensure_fallback_height_texture()
	_ensure_water_border_visual()
	_prewarm_water_patch_resource_pool()
	_prewarm_full_water_grid_mesh_variants()
	_rebuild_water_border()
	if _terrain_debug_enabled:
		_water_debug_log("renderer ready visual=%d" % MetrumDebug.visual_mode_index("terrain_visual"))

func _process(delta: float) -> void:
	var frame_start_us := Time.get_ticks_usec()
	var perf_enabled := PerfDebug.is_enabled()
	var payload_poll_start_us := frame_start_us
	# A world load's preload (`TERRAIN-59`) polls up to what the layer requests a frame then, and
	# its mesh pipeline runs on the preload's caps (`TERRAIN-63` W2).
	_mesh_preload = _stream.is_terrain_preloading()
	var payload_poll_count := _poll_ready_water_patch_payloads(
		TerrainRenderer.PRELOAD_PAYLOAD_POLL_BUDGET if _mesh_preload
		else WATER_PATCH_PAYLOAD_POLL_BUDGET_PER_FRAME)
	_report_extras()
	var payload_poll_elapsed_ms := float(Time.get_ticks_usec() - payload_poll_start_us) / 1000.0
	var upload_elapsed_ms := 0.0
	var border_elapsed_ms := 0.0
	var mesh_refresh_elapsed_ms := 0.0
	var mesh_refresh_perf_stats: Dictionary = {}

	var border_changed := _current_terrain_border_revision() != terrain_border_revision
	var water_ack_ready := _retry_pending_water_ack()
	if water_ack_ready and simulation_node.is_water_dirty():
		var upload_start_us := Time.get_ticks_usec()
		update_water_visuals(true)
		upload_elapsed_ms = float(Time.get_ticks_usec() - upload_start_us) / 1000.0
	elif border_changed:
		var border_start_us := Time.get_ticks_usec()
		_rebuild_water_border()
		border_elapsed_ms = float(Time.get_ticks_usec() - border_start_us) / 1000.0

	var mesh_work := (
		not mesh_refresh_queue.is_empty()
		or not mesh_pending_lod.is_empty()
		or not mesh_apply_queue.is_empty()
		or not mesh_kept_queue.is_empty()
		or not mesh_pending_kept.is_empty()
		or not mesh_kept_apply_queue.is_empty()
	)
	var mesh_refresh_start_us := Time.get_ticks_usec()
	_mesh_charge_from_us = mesh_refresh_start_us
	mesh_refresh_perf_stats = _process_mesh_refresh_queue(
		WATER_PATCH_MESH_REQUEST_BUDGET_PER_FRAME,
		perf_enabled
	)
	# The kept meshes' bytes as this frame's applies left them, so the stream node's next frame
	# admits its requests on them (`TERRAIN-63`).
	_report_kept_bytes()
	mesh_refresh_elapsed_ms = float(Time.get_ticks_usec() - mesh_refresh_start_us) / 1000.0
	# The mesh pipeline's and the dirty upload's work, charged to the frame's install ledger
	# (`RENDER-32-Q`); its own request, submit, poll and apply budgets bound it (`WATER-01`). The
	# part before an upgrade's room check was charged there (`_upgrade_room_us`).
	if (mesh_work or upload_elapsed_ms > 0.0) and _stream != null:
		_stream.charge_install(2, float(Time.get_ticks_usec() - _mesh_charge_from_us) + upload_elapsed_ms * 1000.0)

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
			"full_grid_mesh_cache_count": float(full_water_grid_mesh_cache.size()),
			"full_grid_mesh_cache_hit_count": float(_water_full_grid_mesh_cache_hit_count),
			"full_grid_mesh_cache_miss_count": float(_water_full_grid_mesh_cache_miss_count),
			"payload_poll": payload_poll_elapsed_ms,
			"payload_poll_count": float(payload_poll_count),
			"payload_requested_count": float(patch_payload_requested.size()),
			"payload_ready_count": float(patch_payload_ready.size()),
			"upload": upload_elapsed_ms,
			"border": border_elapsed_ms,
			"mesh_refresh": mesh_refresh_elapsed_ms,
		}
		for key_variant in mesh_refresh_perf_stats.keys():
			var perf_key := str(key_variant)
			perf_details[perf_key] = mesh_refresh_perf_stats[key_variant]
		PerfDebug.record(
			"water",
			water_frame_elapsed_ms,
			perf_details
		)
		_reset_water_resource_pool_perf_counters()
		_water_mesh_last_frame_elapsed_ms = water_frame_elapsed_ms
	else:
		_water_mesh_last_frame_elapsed_ms = float(Time.get_ticks_usec() - frame_start_us) / 1000.0

func update_water_visuals(allow_async: bool = false) -> bool:
	if not _retry_pending_water_ack():
		return false
	var dirty_states: PackedInt64Array = simulation_node.get_dirty_water_patch_payload_states()
	var dirty_keys := _dirty_water_patch_keys_from_states(dirty_states)
	var dirty_upload_pending := false
	if dirty_keys.is_empty():
		return not simulation_node.is_water_dirty()
	else:
		for index in dirty_keys.size():
			var key := dirty_keys[index]
			# A patch already drawn from this revision's payload is not asked for again while others
			# wait (`RENDER-148`): the payload jobs hand out the newest first, so asking again for
			# the drawn ones could keep the last ones waiting for good.
			if patches.has(key) and _drawn_source_generation(key) < dirty_states[index * 3 + 2]:
				if _upload_patch(key, allow_async):
					_refresh_terrain_patch_binding(key)
				# A payload held since before the revision is drawn, and the patch still waits.
				if _drawn_source_generation(key) < dirty_states[index * 3 + 2]:
					dirty_upload_pending = true
	if dirty_upload_pending:
		return false
	_rebuild_water_border()
	return _acknowledge_water_batch(dirty_states)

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
	return {
		"payload_requested": patch_payload_requested.size(),
		"prewarm_requested": _prewarm_requests.size(),
		"payload_ready": patch_payload_ready.size(),
		"pending_ack": int(pending_water_ack_states.size() / 3),
		"mesh_refresh": mesh_refresh_queue.size(),
		"mesh_requested": mesh_refresh_requested_lod.size(),
		"mesh_pending": mesh_pending_lod.size(),
		"mesh_apply": mesh_apply_queue.size(),
		"mesh_kept_requested": mesh_kept_requested.size(),
		"mesh_kept_pending": mesh_pending_kept.size(),
		"mesh_kept_apply": mesh_kept_apply_queue.size(),
		"kept_mesh_bytes": _kept_mesh_bytes,
		"ready_backlog": _water_mesh_ready_backlog_estimate,
		"stream_pending": 1 if _stream.has_water_pending_work() else 0,
	}

## Payloads requested (the prewarm's only with the background cache), an acknowledgement or mesh
## work waiting, or the streaming core's water patches with work; with the background cache also
## payloads held for a later build.
func has_pending_render_work(include_background_cache: bool = true) -> bool:
	return (
		patch_payload_requested.size() > _prewarm_requests.size()
		or not pending_water_ack_states.is_empty()
		or not mesh_refresh_queue.is_empty()
		or not mesh_refresh_requested_lod.is_empty()
		or not mesh_pending_lod.is_empty()
		or not mesh_apply_queue.is_empty()
		or _water_mesh_ready_backlog_estimate > 0
		or _stream.has_water_pending_work()
		or (include_background_cache and (not patch_payload_ready.is_empty() or not _prewarm_requests.is_empty()))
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

func _create_patch(key: Vector2i, initial_lod_step: int, allow_async: bool = true) -> void:
	if patches.has(key):
		return
	var patch_data: Dictionary = _water_patch_data_for_key(key, allow_async)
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

	var mesh_stats: Dictionary = _empty_water_mesh_stats(initial_lod_step)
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
		"mesh_stats": mesh_stats,
		# The mesh its node draws: step, cover generation, depth signature (empty: none).
		"held_mesh": PackedInt64Array(),
		"cover_generation": _patch_cover_generation(patch_data),
		"last_patch_data": _payload_metadata(patch_data),
	}

func refresh_road_covered_patches(flat_pairs: PackedInt32Array) -> void:
	var dirty_keys: Array[Vector2i] = _dirty_patch_keys(flat_pairs)
	if not dirty_keys.is_empty() and simulation_node.has_method("drop_unrequested_water_patch_meshes"):
		simulation_node.drop_unrequested_water_patch_meshes(flat_pairs)
	for key in dirty_keys:
		if patches.has(key):
			_forget_payload_request(key)
			patch_payload_ready.erase(key)
			_upload_patch(key, true)

func _upload_patch(key: Vector2i, allow_async: bool = false) -> bool:
	if not patches.has(key):
		return false
	var total_start_us := Time.get_ticks_usec()
	var patch: Dictionary = patches[key]
	var fetch_start_us := total_start_us
	var fetch_elapsed_ms := 0.0
	var patch_data: Dictionary = _water_patch_data_for_key(key, allow_async)
	fetch_elapsed_ms += float(Time.get_ticks_usec() - fetch_start_us) / 1000.0
	if patch_data.is_empty():
		if allow_async:
			return false
		_remove_patch(key)
		return false

	patch["last_patch_data"] = _payload_metadata(patch_data)
	var texture_width := int(patch_data["texture_width"])
	var texture_height := int(patch_data["texture_height"])
	var depth_nonzero_count := _patch_visible_depth_count(patch_data)
	var cover_generation := _patch_cover_generation(patch_data)
	var depth_signature: int = int(patch_data.get("depth_signature", 0))
	var signature_changed := int(patch.get("cover_generation", cover_generation - 1)) != cover_generation
	var depth_signature_changed: bool = int(patch.get("depth_signature", depth_signature - 1)) != depth_signature
	var depth_visibility_changed := int(patch.get("depth_nonzero_count", depth_nonzero_count - 1)) != depth_nonzero_count
	var state_before := _water_state(patch)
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
	var lod_step := int(patch.get("lod_step", 1))
	var should_refresh_mesh := signature_changed or depth_signature_changed or depth_visibility_changed
	var mesh_elapsed_ms := 0.0
	var mesh_stats: Dictionary = patch.get("mesh_stats", _empty_water_mesh_stats(lod_step))
	var hidden_stale := should_refresh_mesh and not resident_patch_lookup.has(key)
	if should_refresh_mesh:
		var mesh_start_us := Time.get_ticks_usec()
		mesh_stats = _empty_water_mesh_stats(lod_step)
		if depth_nonzero_count > 0:
			if resident_patch_lookup.has(key):
				# New cover or depth: the node's mesh is not this patch's any more (a hole), nor is
				# one asked for before (dropped at the poll), so it is not waited for (`RENDER-153`).
				mesh_pending_lod.erase(key)
				_queue_patch_mesh_refresh(key, lod_step, true)
			else:
				# Hidden (`TERRAIN-63`): its stale mesh goes now (never drawn, its bytes freed) with
				# any kept request of the old cover and depth; the stream node's book asks again.
				_forget_kept_request(key)
				_set_empty_mesh(patch)
		else:
			_set_empty_mesh(patch)
			mesh_refresh_requested_lod.erase(key)
			mesh_pending_lod.erase(key)
			_forget_kept_request(key)
		mesh_elapsed_ms = float(Time.get_ticks_usec() - mesh_start_us) / 1000.0
		patch["mesh_stats"] = mesh_stats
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
	patch["cover_generation"] = cover_generation
	patch_node.position = Vector3(
		float(patch_data["world_origin_x"]) + world_size_x * 0.5,
		0.0,
		float(patch_data["world_origin_z"]) + world_size_z * 0.5
	)
	# A new mesh above (dry) or a new position.
	patch_bounds_changed.emit(key)
	# The ground's wait for its water (`TERRAIN-58`): a patch that dried has nothing to draw; one
	# that turned wet has no mesh, shown or hidden (an edit's flood, or a payload that lands after its
	# patch was shown with the old one), and its ground waits for the first. Only a shown patch whose
	# mesh no longer matches its cover and depth keeps its ground drawn: its old mesh still draws
	# while the new one comes (no wait under every edit near water).
	# A hidden patch whose mesh went stale reports even an unchanged state: the report ends its kept
	# request in the stream node's book (`TERRAIN-63`).
	var state_after := _water_state(patch)
	if (
		_stream != null and (state_after != state_before or hidden_stale)
		and (state_after != 2 or state_before != 1 or not resident_patch_lookup.has(key))
	):
		_stream.water_patch_state(key, state_after)
	if _terrain_debug_enabled:
		var total_elapsed_ms := float(Time.get_ticks_usec() - total_start_us) / 1000.0
		if total_elapsed_ms >= 2.0:
			_water_debug_log(
				"water_upload key=(%d,%d) depth_nonzero=%d signature_changed=%s mesh_cells=%d full=%d partial=%d conservative=%d dry=%d road_clipped=%d mesh_tris=%d texture_ms=%.3f mesh_ms=%.3f fetch_ms=%.3f total_ms=%.3f"
				% [
					key.x,
					key.y,
					depth_nonzero_count,
					str(signature_changed),
					int(mesh_stats.get("cells_total", 0)),
					int(mesh_stats.get("full_cells", 0)),
					int(mesh_stats.get("partial_cells", 0)),
					int(mesh_stats.get("conservative_cells", 0)),
					int(mesh_stats.get("dry_cells", 0)),
					int(mesh_stats.get("road_clipped_cells", 0)),
					int(mesh_stats.get("emitted_triangles", 0)),
					texture_elapsed_ms,
					mesh_elapsed_ms,
					fetch_elapsed_ms,
					total_elapsed_ms,
				]
			)
	return true

# The streaming core's units (`RENDER-32-M`, `stream/layers/terrain.rs`): the StreamNode makes
# the terrain's resident patches the water's and calls these, one unit at a time under its frame
# budget. None of them calls the StreamNode back (it is mid-frame): what it must know is returned.

## Requests the water payloads of `keys` (flat x, z pairs); `prewarm` marks a prewarm build's
## requests, which a settled view does not wait for. Answers, as flat x, z, news triples, the keys
## whose payload is already held or built (news 1).
func stream_request(keys: PackedInt32Array, prewarm: bool) -> PackedInt32Array:
	var answers := PackedInt32Array()
	var wanted: Array[Vector2i] = []
	for index in range(0, keys.size(), 2):
		var key := Vector2i(keys[index], keys[index + 1])
		if patch_payload_ready.has(key) or patches.has(key):
			answers.append_array(PackedInt32Array([key.x, key.y, 1]))
		else:
			if not prewarm:
				_prewarm_requests.erase(key)
			elif not patch_payload_requested.has(key):
				_prewarm_requests[key] = true
			wanted.append(key)
	_request_water_patch_payloads(wanted, wanted.size())
	return answers

## Makes `key` resident at mesh step `step`, building its node from its payload if needed.
## Answers Vector2i(status, state): status 0 resident, 1 no payload (requested again); state its
## water as `_water_state` (the backdrop holds its ground until its water draws, `TERRAIN-58`).
func stream_activate(key: Vector2i, step: int) -> Vector2i:
	if resident_patch_lookup.has(key):
		return Vector2i(0, _water_state(patches.get(key, {})))
	if not patches.has(key):
		_create_patch(key, step)
	var patch: Dictionary = patches.get(key, {})
	if patch.is_empty():
		return Vector2i(1, -1)
	# Shown (`TERRAIN-63`): a kept request ends (the show asks for its own step if it must) and a
	# kept mesh becomes the patch's ordinary mesh, drawn now; its own step follows as an upgrade.
	_forget_kept_request(key)
	_clear_kept_mark(patch)
	_set_patch_mesh_lod(key, step)
	var patch_node: MeshInstance3D = patch["node"]
	patch_node.visible = true
	resident_patch_lookup[key] = true
	patch_bounds_changed.emit(key)
	# A wet patch asks for a mesh only when its node does not hold the one for its step, cover
	# and depth (`TERRAIN-41` L2): a kept node shown again draws at once.
	if _mesh_need(patch) != MESH_NEED_NONE:
		_queue_patch_mesh_refresh(key, int(patch.get("lod_step", 1)))
	elif int(patch.get("depth_nonzero_count", 0)) > 0:
		_water_mesh_reshow_kept_count += 1
	# In the show itself (`TERRAIN-66`): the stream node shows after this script's _process, so a
	# bind queued for it came a frame late, and a patch built before its ground drew that frame on
	# the 2 x 2 zero fallback, its surface near 0 m under its own lake bed. O(1).
	bind_patch_height_texture(key)
	_refresh_terrain_patch_binding(key)
	return Vector2i(0, _water_state(patch))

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
	mesh_refresh_requested_lod.erase(key)
	mesh_pending_lod.erase(key)
	if patches.has(key):
		var patch_node: MeshInstance3D = patches[key]["node"]
		patch_node.visible = false
		_refresh_terrain_patch_binding(key)
	patch_bounds_changed.emit(key)

## Builds `key`'s node hidden at mesh step `step` (prewarm). Answers its water as
## `_water_state`, or -2 when nothing was built (its payload went).
func stream_build(key: Vector2i, step: int) -> int:
	if not patches.has(key):
		_create_patch(key, step)
	if not patches.has(key):
		return -2
	(patches[key]["node"] as MeshInstance3D).visible = false
	patch_bounds_changed.emit(key)
	return _water_state(patches[key])

## Gives resident `key` the mesh of step `step`.
func stream_set_lod(key: Vector2i, step: int) -> void:
	_set_patch_mesh_lod(key, step)

## Asks for a kept mesh (KEPT_WATER_STEP) of each of `keys` (flat x, z pairs), the stream node's
## kept meshes' book's choice (`TERRAIN-63`): queued by the kept cause, behind the view's holes and
## upgrades. Answers, as flat x, z, state triples, the keys it did not take: not built (state -1),
## shown, or not wet without a mesh (state as `_water_state`). Calls the stream node nothing. O(keys).
func stream_request_meshes(keys: PackedInt32Array) -> PackedInt32Array:
	var refused := PackedInt32Array()
	for index in range(0, keys.size(), 2):
		var key := Vector2i(keys[index], keys[index + 1])
		var patch: Dictionary = patches.get(key, {})
		var state := -1 if patch.is_empty() else _water_state(patch)
		if state != 2 or resident_patch_lookup.has(key):
			refused.append_array(PackedInt32Array([key.x, key.y, state]))
			continue
		if mesh_kept_requested.has(key) or mesh_pending_kept.has(key):
			continue
		mesh_kept_requested[key] = true
		mesh_kept_queue.append(key)
	return refused

## Drops hidden `key`'s kept mesh (`TERRAIN-63`: the base terrain's memory target was passed): its
## node draws none and its bytes are freed. Answers the bytes freed, or -1 when it holds no kept
## mesh. Calls the stream node nothing. O(1).
func stream_drop_mesh(key: Vector2i) -> int:
	var patch: Dictionary = patches.get(key, {})
	if patch.is_empty() or resident_patch_lookup.has(key) or not bool(patch.get("kept_mesh", false)):
		return -1
	_forget_kept_request(key)
	var freed := int(patch.get("mesh_bytes", 0))
	_set_empty_mesh(patch)
	_clear_kept_mark(patch)
	patch["mesh_stats"] = _empty_water_mesh_stats(int(patch.get("lod_step", 1)))
	patch_bounds_changed.emit(key)
	return freed

## Releases built, hidden `key` (`TERRAIN-41` B1: beyond the budget's release rectangle): its
## node, material and depth texture go back to the pool and its baked meshes leave the mesh
## cache. Answers 0 released, 1 nothing built, 3 busy (still drawn, or its kept mesh's job is
## submitted: `TERRAIN-63`, so no job finishes for a released patch; a kept request not yet
## submitted is dropped with it).
func stream_release(key: Vector2i) -> int:
	if not patches.has(key):
		return 1
	if resident_patch_lookup.has(key) or mesh_pending_kept.has(key):
		return 3
	_free_patch(key)
	if simulation_node.has_method("clear_water_patch_mesh_cache"):
		simulation_node.clear_water_patch_mesh_cache(PackedInt32Array([key.x, key.y]))
	return 0

func _remove_patch(key: Vector2i) -> void:
	if not patches.has(key):
		return
	_free_patch(key)
	# The streaming core wants it again while its terrain patch is resident.
	_stream.water_patch_removed(key)

# Frees built `key`'s node back to the pool. Calls the stream node nothing (a release runs
# inside its frame).
func _free_patch(key: Vector2i) -> void:
	var patch: Dictionary = patches[key]
	_set_mesh_bytes(patch, 0)
	_clear_kept_mark(patch)
	_forget_kept_request(key)
	_release_water_patch_resources(patch)
	patches.erase(key)
	resident_patch_lookup.erase(key)
	mesh_refresh_requested_lod.erase(key)
	mesh_pending_lod.erase(key)
	_refresh_terrain_patch_binding(key)
	patch_bounds_changed.emit(key)
	_water_debug_patch_removes += 1

func _clear_patches() -> void:
	for key in patches.keys():
		var patch: Dictionary = patches[key]
		_release_water_patch_resources(patch)
	patches.clear()
	_mesh_bytes = 0
	_kept_mesh_bytes = 0
	mesh_kept_queue.clear()
	mesh_kept_requested.clear()
	mesh_pending_kept.clear()
	mesh_kept_apply_queue.clear()
	resident_patch_lookup.clear()
	_held_draws.clear()
	patches_cleared.emit()
	patch_payload_requested.clear()
	_prewarm_requests.clear()
	patch_payload_ready.clear()
	pending_water_ack_states = PackedInt64Array()
	mesh_refresh_queue.clear()
	mesh_upgrade_queue.clear()
	mesh_refresh_requested_lod.clear()
	mesh_refresh_upgrade.clear()
	mesh_pending_lod.clear()
	mesh_apply_queue.clear()
	_water_mesh_ready_backlog_estimate = 0
	_water_mesh_last_frame_elapsed_ms = 0.0
	_water_mesh_last_apply_elapsed_ms = 0.0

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

func _prewarm_full_water_grid_mesh_variants() -> void:
	if terrain_patch_interval_cells <= 0 or terrain_patch_span_m <= 0.0:
		return
	var sample_count: int = terrain_patch_interval_cells + 1
	var lod_steps: Array[int] = [1, 2, 4, 8]
	for lod_step: int in lod_steps:
		var interval_count: int = _water_mesh_interval_count_for_sample_count(
			sample_count,
			lod_step
		)
		var vertex_count: int = (interval_count + 1) * (interval_count + 1)
		var index_count: int = interval_count * interval_count * 6
		var mesh_cells: int = interval_count * interval_count
		var cache_key: String = _full_water_grid_mesh_cache_key_from_values(
			lod_step,
			mesh_cells,
			vertex_count,
			index_count,
			terrain_patch_span_m,
			terrain_patch_span_m
		)
		if full_water_grid_mesh_cache.has(cache_key):
			continue
		full_water_grid_mesh_cache[cache_key] = _build_full_water_grid_mesh(
			interval_count,
			interval_count,
			terrain_patch_span_m,
			terrain_patch_span_m
		)

func _water_mesh_interval_count_for_sample_count(sample_count: int, lod_step: int) -> int:
	var interval_count: int = max(0, sample_count - 1)
	var lod_vertex_count: int = max(
		2,
		int(ceili(float(interval_count) / float(max(1, lod_step)))) + 1
	)
	return max(1, lod_vertex_count - 1)

func _build_full_water_grid_mesh(
	x_interval_count: int,
	z_interval_count: int,
	world_size_x: float,
	world_size_z: float
) -> ArrayMesh:
	var mesh := ArrayMesh.new()
	var vertices := PackedVector3Array()
	var normals := PackedVector3Array()
	var uvs := PackedVector2Array()
	var indices := PackedInt32Array()
	for z_index in range(z_interval_count + 1):
		var z_t: float = float(z_index) / float(max(1, z_interval_count))
		var local_z: float = (z_t - 0.5) * world_size_z
		for x_index in range(x_interval_count + 1):
			var x_t: float = float(x_index) / float(max(1, x_interval_count))
			var local_x: float = (x_t - 0.5) * world_size_x
			vertices.append(Vector3(local_x, 0.0, local_z))
			normals.append(Vector3.UP)
			uvs.append(Vector2(x_t, z_t))
	var vertex_cols: int = x_interval_count + 1
	for z_index in range(z_interval_count):
		for x_index in range(x_interval_count):
			var top_left: int = z_index * vertex_cols + x_index
			var top_right: int = top_left + 1
			var bottom_left: int = top_left + vertex_cols
			var bottom_right: int = bottom_left + 1
			indices.append(top_left)
			indices.append(bottom_right)
			indices.append(top_right)
			indices.append(top_left)
			indices.append(bottom_left)
			indices.append(bottom_right)
	var arrays: Array = []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = vertices
	arrays[Mesh.ARRAY_NORMAL] = normals
	arrays[Mesh.ARRAY_TEX_UV] = uvs
	arrays[Mesh.ARRAY_INDEX] = indices
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	return mesh

func _reset_water_resource_pool_perf_counters() -> void:
	_water_resource_pool_hit_count = 0
	_water_resource_pool_miss_count = 0
	_water_resource_pool_release_count = 0
	_water_resource_pool_prewarm_count = 0
	_water_full_grid_mesh_cache_hit_count = 0
	_water_full_grid_mesh_cache_miss_count = 0

func _time_budget_exhausted(start_us: int, budget_ms: float, completed_count: int) -> bool:
	if completed_count <= 0:
		return false
	return float(Time.get_ticks_usec() - start_us) / 1000.0 >= budget_ms

func _sort_patch_keys_by_camera_priority(keys: Array[Vector2i]) -> void:
	sort_patch_keys_by_distance(keys, _current_camera_patch_key())

## Sorts patch keys in place by Manhattan distance to `origin`, then row, then column.
## O(n log n) in a native sort: each key packs (distance, z, x) into one int, 20 bits per field,
## so patch coordinates must lie in [0, 2^20).
static func sort_patch_keys_by_distance(keys: Array[Vector2i], origin: Vector2i) -> void:
	if keys.size() <= 1:
		return
	var packed := PackedInt64Array()
	packed.resize(keys.size())
	for i in keys.size():
		var key: Vector2i = keys[i]
		var distance: int = absi(key.x - origin.x) + absi(key.y - origin.y)
		packed[i] = (distance << 40) | (key.y << 20) | key.x
	packed.sort()
	for i in packed.size():
		var value: int = packed[i]
		keys[i] = Vector2i(value & 0xFFFFF, (value >> 20) & 0xFFFFF)

func _current_camera_patch_key() -> Vector2i:
	if terrain_patch_cols <= 0 or terrain_patch_rows <= 0 or terrain_patch_span_m <= 0.0:
		return Vector2i.ZERO
	var camera := get_viewport().get_camera_3d()
	if camera == null:
		return Vector2i(int(terrain_patch_cols / 2), int(terrain_patch_rows / 2))
	var half_world := terrain_world_size * 0.5
	return Vector2i(
		clampi(
			int(floor((camera.global_position.x + half_world.x) / terrain_patch_span_m)),
			0,
			terrain_patch_cols - 1
		),
		clampi(
			int(floor((camera.global_position.z + half_world.y) / terrain_patch_span_m)),
			0,
			terrain_patch_rows - 1
		)
	)

func _dirty_patch_keys(flat_pairs: PackedInt32Array) -> Array[Vector2i]:
	var keys: Array[Vector2i] = []
	var pair_count := flat_pairs.size() / 2
	for index in range(pair_count):
		keys.append(Vector2i(flat_pairs[index * 2], flat_pairs[index * 2 + 1]))
	return keys

func _dirty_water_patch_keys_from_states(
	flat_states: PackedInt64Array
) -> Array[Vector2i]:
	var keys: Array[Vector2i] = []
	var state_count := flat_states.size() / 3
	for index in range(state_count):
		keys.append(Vector2i(
			int(flat_states[index * 3]),
			int(flat_states[index * 3 + 1])
		))
	return keys

func _acknowledge_water_batch(flat_states: PackedInt64Array) -> bool:
	if flat_states.is_empty():
		return true
	if simulation_node.acknowledge_water_patches(flat_states):
		pending_water_ack_states = PackedInt64Array()
		return true
	pending_water_ack_states = flat_states.duplicate()
	return false

func _retry_pending_water_ack() -> bool:
	if pending_water_ack_states.is_empty():
		return true
	if not simulation_node.acknowledge_water_patches(pending_water_ack_states):
		return false
	pending_water_ack_states = PackedInt64Array()
	return true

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

# A payload request ended (answered, failed or dropped).
func _forget_payload_request(key: Vector2i) -> void:
	patch_payload_requested.erase(key)
	_prewarm_requests.erase(key)

func _request_water_patch_payload(key: Vector2i, include_existing: bool = false) -> bool:
	var keys: Array[Vector2i] = []
	keys.append(key)
	return _request_water_patch_payloads(keys, 1, include_existing) > 0

func _request_water_patch_payloads(
	keys: Array[Vector2i],
	budget: int,
	include_existing: bool = false
) -> int:
	if budget <= 0 or not simulation_node.has_method("request_water_patch_payloads"):
		return 0
	var flat_requests := PackedInt32Array()
	var requested_count := 0
	for key in keys:
		if requested_count >= budget:
			break
		if (
			(not include_existing and patches.has(key))
			or patch_payload_ready.has(key)
			or patch_payload_requested.has(key)
		):
			continue
		flat_requests.push_back(key.x)
		flat_requests.push_back(key.y)
		patch_payload_requested[key] = true
		requested_count += 1
	if not flat_requests.is_empty():
		simulation_node.request_water_patch_payloads(flat_requests)
	return requested_count

func _poll_ready_water_patch_payloads(budget: int) -> int:
	if budget <= 0 or not simulation_node.has_method("poll_ready_water_patch_payloads"):
		return 0
	var result: Dictionary = simulation_node.poll_ready_water_patch_payloads(budget) as Dictionary
	var failed_patch_keys: PackedInt32Array = result.get(
		"failed_patch_keys", PackedInt32Array()
	) as PackedInt32Array
	for pair_index in range(failed_patch_keys.size() >> 1):
		var offset := pair_index * 2
		var failed_key := Vector2i(failed_patch_keys[offset], failed_patch_keys[offset + 1])
		_forget_payload_request(failed_key)
		_stream.water_payload(failed_key, 0)
	var payloads: Array = result.get("patches", []) as Array
	var accepted_count := 0
	for payload_variant in payloads:
		var patch_data: Dictionary = payload_variant as Dictionary
		var key := Vector2i(
			int(patch_data.get("patch_x", -1)),
			int(patch_data.get("patch_z", -1))
		)
		if key.x < 0 or key.y < 0:
			continue
		if not patch_payload_requested.has(key):
			continue
		patch_payload_ready[key] = patch_data
		_forget_payload_request(key)
		_stream.water_payload(key, 1)
		accepted_count += 1
	# The request books agree (`TERRAIN-35`, as terrain.gd's poll). Debug builds only; O(1).
	assert(_stream.get_patch_requests().y <= patch_payload_requested.size(),
		"TERRAIN-35: the streaming core waits on a water payload request no longer tracked")
	assert(patch_payload_requested.size() <= int(result.get("requested_after_count", patch_payload_requested.size())),
		"TERRAIN-35: a tracked water payload request the payload jobs no longer hold")
	return accepted_count

func _water_patch_data_for_key(key: Vector2i, _allow_async: bool = false) -> Dictionary:
	if patch_payload_ready.has(key):
		var ready_patch_data: Dictionary = patch_payload_ready[key] as Dictionary
		patch_payload_ready.erase(key)
		_forget_payload_request(key)
		return ready_patch_data
	_request_water_patch_payload(key, patches.has(key))
	return {}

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

# The patch's terrain payload generation: the roads and sites that drop water cells change only
# with it, so a new one refreshes the mesh.
func _patch_cover_generation(patch_data: Dictionary) -> int:
	return int(patch_data.get("cover_generation", 0))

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

func _set_patch_mesh_lod(key: Vector2i, target_lod_step: int) -> void:
	var patch: Dictionary = patches.get(key, {})
	if patch.is_empty() or int(patch.get("lod_step", 1)) == target_lod_step:
		return
	patch["lod_step"] = target_lod_step
	var material: ShaderMaterial = patch["material"]
	material.set_shader_parameter("water_debug_lod_step", float(target_lod_step))
	var mesh_stats := _empty_water_mesh_stats(target_lod_step)
	var need := _mesh_need(patch)
	if need != MESH_NEED_NONE:
		_queue_patch_mesh_refresh(key, target_lod_step)
	elif int(patch.get("depth_nonzero_count", 0)) > 0:
		# Back at the step its node draws (`TERRAIN-41` L2): no mesh, and none other in flight.
		mesh_refresh_requested_lod.erase(key)
		mesh_pending_lod.erase(key)
		mesh_stats = patch.get("held_mesh_stats", mesh_stats)
	else:
		_set_empty_mesh(patch)
		patch_bounds_changed.emit(key)
	patch["mesh_stats"] = mesh_stats

## Built `patch`'s water as the backdrop's holds read it (`TERRAIN-58`): 0 nothing to draw (dry),
## 1 its node holds a mesh of its cover and depth (at any step), 2 wet without one (`_mesh_need`'s
## hole). O(1).
func _water_state(patch: Dictionary) -> int:
	if int(patch.get("depth_nonzero_count", 0)) <= 0:
		return 0
	return 2 if _mesh_need(patch) == MESH_NEED_HOLE else 1

## What resident `patch`'s node lacks (`TERRAIN-41` L2): MESH_NEED_NONE when it is dry or draws
## the mesh of its step, cover generation and depth signature; MESH_NEED_HOLE when it draws none
## of its cover and depth; MESH_NEED_UPGRADE when it draws one at another step. O(1).
func _mesh_need(patch: Dictionary) -> int:
	if int(patch.get("depth_nonzero_count", 0)) <= 0:
		return MESH_NEED_NONE
	var held: PackedInt64Array = patch.get("held_mesh", PackedInt64Array())
	if (
		held.size() != 3
		or held[1] != int(patch.get("cover_generation", 0))
		or held[2] != int(patch.get("depth_signature", 0))
	):
		return MESH_NEED_HOLE
	return MESH_NEED_NONE if held[0] == maxi(1, int(patch.get("lod_step", 1))) else MESH_NEED_UPGRADE

func _set_empty_mesh(patch: Dictionary) -> void:
	(patch["node"] as MeshInstance3D).mesh = _empty_water_mesh_resource()
	patch["held_mesh"] = PackedInt64Array()
	_set_mesh_bytes(patch, 0)
	# An empty node holds no kept mesh (`TERRAIN-63`).
	_clear_kept_mark(patch)

# Keeps the running sums of mesh bytes as `patch`'s node takes a mesh of `bytes`: every mesh's,
# and the kept meshes' (`TERRAIN-63`). O(1).
func _set_mesh_bytes(patch: Dictionary, bytes: int) -> void:
	var change := bytes - int(patch.get("mesh_bytes", 0))
	_mesh_bytes += change
	if bool(patch.get("kept_mesh", false)):
		_kept_mesh_bytes += change
	patch["mesh_bytes"] = bytes

# `patch`'s mesh is no longer a kept one (shown, dropped or freed): its bytes count as an ordinary
# mesh's from now on. O(1).
func _clear_kept_mark(patch: Dictionary) -> void:
	if bool(patch.get("kept_mesh", false)):
		_kept_mesh_bytes -= int(patch.get("mesh_bytes", 0))
		patch["kept_mesh"] = false

# Ends `key`'s kept request, waiting or submitted (its queue entry, if any, is stale from now on;
# a submitted job's mesh is dropped at the poll). O(1).
func _forget_kept_request(key: Vector2i) -> void:
	mesh_kept_requested.erase(key)
	mesh_pending_kept.erase(key)

# Reports the extras' totals to the stream node when they changed: the mesh bytes and the
# resource sets in the pool; the kept meshes' bytes apart (`TERRAIN-63`: they take only the room
# the places leave, so they are not extras). O(1).
func _report_extras() -> void:
	var extras := Vector2i(_mesh_bytes - _kept_mesh_bytes, patch_resource_pool.size())
	if extras != _extras_sent and _stream != null:
		_extras_sent = extras
		_stream.set_patch_extras(1, extras.x, extras.y)
	_report_kept_bytes()

# Reports the kept meshes' bytes to the stream node when they changed (`TERRAIN-63`). O(1).
func _report_kept_bytes() -> void:
	if _kept_mesh_bytes != _kept_sent and _stream != null:
		_kept_sent = _kept_mesh_bytes
		_stream.set_kept_water_mesh_bytes(_kept_mesh_bytes)

## Queues `key`'s mesh at `lod_step` by its cause: a hole (`hole`, or its node draws no mesh of
## its cover and depth) or an upgrade. O(1).
func _queue_patch_mesh_refresh(key: Vector2i, lod_step: int, hole: bool = false) -> void:
	var safe_lod_step: int = max(1, lod_step)
	if (
		int(mesh_pending_lod.get(key, 0)) == safe_lod_step
		and not mesh_refresh_requested_lod.has(key)
	):
		return
	var upgrade := not hole and _mesh_need(patches.get(key, {})) == MESH_NEED_UPGRADE
	if not mesh_refresh_requested_lod.has(key) or mesh_refresh_upgrade.has(key) != upgrade:
		(mesh_upgrade_queue if upgrade else mesh_refresh_queue).append(key)
	mesh_refresh_requested_lod[key] = safe_lod_step
	if upgrade:
		mesh_refresh_upgrade[key] = true
	else:
		mesh_refresh_upgrade.erase(key)

## The install ledger's upgrade room left now (`StreamNode.get_install_room_us`), after charging
## the mesh pipeline's work since the last charge, so each upgrade submitted or applied is
## charged before the next is admitted. Unbounded without a stream node. O(1).
func _upgrade_room_us() -> float:
	if _stream == null:
		return INF
	var now_us := Time.get_ticks_usec()
	_stream.charge_install(2, float(now_us - _mesh_charge_from_us))
	_mesh_charge_from_us = now_us
	return _stream.get_install_room_us()

## Whether an upgrade or a kept mesh may be submitted or applied now: inside the install ledger's
## upgrade room, or always during the load's preload (`TERRAIN-63` W2: no gameplay frame is shown).
## O(1).
func _mesh_room_for_upgrade() -> bool:
	return _mesh_preload or _upgrade_room_us() > 0.0

## Whether the preload's in-flight bytes admit one more request of any step (the largest mesh is
## step 1's); always outside the preload. O(1).
func _mesh_preload_admits() -> bool:
	return not _mesh_preload or _mesh_preload_room_bytes >= _mesh_bytes_max(1)

## Requests out or polled and waiting for their apply, of every cause. O(1).
func _mesh_in_flight_count() -> int:
	return (mesh_pending_lod.size() + mesh_apply_queue.size()
		+ mesh_pending_kept.size() + mesh_kept_apply_queue.size())

## The estimated mesh bytes of what is out (the largest mesh of each request's step) or polled
## (its arrays). O(in flight), at most PRELOAD_MESH_IN_FLIGHT; read once a preload frame.
func _mesh_in_flight_bytes() -> int:
	var bytes := _water_mesh_apply_queue_estimated_bytes()
	for step: int in mesh_pending_lod.values():
		bytes += _mesh_bytes_max(step)
	for mesh_data: Dictionary in mesh_kept_apply_queue:
		bytes += _water_mesh_data_estimated_bytes(mesh_data)
	return bytes + mesh_pending_kept.size() * _mesh_bytes_max(KEPT_WATER_STEP)

## The largest mesh of `lod_step` on this grid, bytes as the meshes' `mesh_estimated_bytes` count
## them: every mesh cell drawn on its own, two triangles of 32-byte vertices (Rust's
## `kept_mesh_bytes_max` at the kept step). O(1).
func _mesh_bytes_max(lod_step: int) -> int:
	var intervals := _water_mesh_interval_count_for_sample_count(
		maxi(2, terrain_patch_interval_cells + 1), lod_step)
	return intervals * intervals * 6 * 32

func _process_mesh_refresh_queue(budget: int, collect_perf_stats: bool = false) -> Dictionary:
	var perf_stats: Dictionary = {}
	if collect_perf_stats:
		perf_stats = {
			"mesh_queue_count": float(mesh_refresh_queue.size()),
			"mesh_requested_count": float(mesh_refresh_requested_lod.size()),
			"mesh_pending_count": float(mesh_pending_lod.size()),
			"mesh_apply_queue_count": float(mesh_apply_queue.size()),
			"mesh_submit": 0.0,
			"mesh_poll": 0.0,
			"mesh_apply": 0.0,
			"mesh_refresh_stage_deferred_count": 0.0,
			"mesh_queue_compact": 0.0,
			"mesh_queue_compact_removed_count": 0.0,
			"mesh_submit_budget_count": float(budget),
			"mesh_submit_backlog_active_count": 0.0,
			"mesh_submit_inspected_count": 0.0,
			"mesh_submit_stale_count": 0.0,
			"mesh_submit_dry_count": 0.0,
			"mesh_submit_request_sent_count": 0.0,
			"mesh_submitted_count": 0.0,
			"mesh_request_raw_count": 0.0,
			"mesh_request_accepted_count": 0.0,
			"mesh_request_invalid_count": 0.0,
			"mesh_request_duplicate_count": 0.0,
			"mesh_request_cache_hit_count": 0.0,
			"mesh_request_in_flight_count": 0.0,
			"mesh_request_build_queued_count": 0.0,
			"mesh_poll_return_budget_count": 0.0,
			"mesh_poll_backlog_active_count": 0.0,
			"mesh_poll_headroom_active_count": 0.0,
			"mesh_poll_apply_queue_room_count": 0.0,
			"mesh_ready_backlog_estimate_count": float(_water_mesh_ready_backlog_estimate),
			"mesh_poll_requested_count": 0.0,
			"mesh_poll_ready_returned_count": 0.0,
			"mesh_poll_local_stale_count": 0.0,
			"mesh_ready_completed_count": 0.0,
			"mesh_ready_before_count": 0.0,
			"mesh_ready_emitted_count": 0.0,
			"mesh_ready_stale_count": 0.0,
			"mesh_ready_missing_count": 0.0,
			"mesh_ready_requested_before_count": 0.0,
			"mesh_ready_requested_after_count": 0.0,
			"mesh_polled_count": 0.0,
			"mesh_submit_batch_count": 0.0,
			"mesh_apply_processed_count": 0.0,
			"mesh_apply_limit_count": 0.0,
			"mesh_apply_budget_ms": 0.0,
			"mesh_apply_budget_bytes": 0.0,
			"mesh_apply_processed_bytes": 0.0,
			"mesh_apply_queue_bytes": float(_water_mesh_apply_queue_estimated_bytes()),
			"mesh_apply_boost_active_count": 0.0,
			"mesh_apply_headroom_frame_ms": _water_mesh_last_frame_elapsed_ms,
			"mesh_apply_previous_ms": _water_mesh_last_apply_elapsed_ms,
			"mesh_apply_stale_count": 0.0,
			"mesh_apply_queue_sort_count": 0.0,
			"mesh_applied_count": 0.0,
			"mesh_queue_after_count": 0.0,
			"mesh_upgrade_queue_count": float(mesh_upgrade_queue.size()),
			"mesh_hole_submitted_count": 0.0,
			"mesh_upgrade_submitted_count": 0.0,
			"mesh_upgrade_submit_held_count": 0.0,
			"mesh_hole_applied_count": 0.0,
			"mesh_upgrade_applied_count": 0.0,
			"mesh_upgrade_returned_count": 0.0,
			"mesh_reshow_kept_count": float(_water_mesh_reshow_kept_count),
			# The kept cause (`TERRAIN-63`): requests waiting and submitted, meshes waiting for
			# their apply, submitted and applied this frame, their applies' time (sum and longest,
			# microseconds), meshes dropped stale at the poll, and a submit the core's lock refused.
			"mesh_kept_requested_count": float(mesh_kept_requested.size()),
			"mesh_kept_pending_count": float(mesh_pending_kept.size()),
			"mesh_kept_apply_queue_count": float(mesh_kept_apply_queue.size()),
			"mesh_kept_submitted_count": 0.0,
			"mesh_kept_applied_count": 0.0,
			"mesh_kept_apply_us": 0.0,
			"mesh_kept_apply_max_us": 0.0,
			"mesh_kept_stale_count": 0.0,
			"mesh_kept_core_busy_count": 0.0,
			"kept_mesh_bytes": float(_kept_mesh_bytes),
			"mesh_pending_after_count": 0.0,
			"mesh_apply_queue_after_count": 0.0,
		}
	if collect_perf_stats:
		_water_mesh_reshow_kept_count = 0
	if simulation_node == null:
		return perf_stats

	var compact_start_us := Time.get_ticks_usec()
	var compact_removed_count: int = 0
	if _water_patch_mesh_queue_compaction_needed():
		compact_removed_count = _compact_water_patch_mesh_refresh_queue()
	if collect_perf_stats:
		perf_stats["mesh_queue_compact"] = float(Time.get_ticks_usec() - compact_start_us) / 1000.0
		perf_stats["mesh_queue_compact_removed_count"] = float(compact_removed_count)

	var refresh_work_start_us: int = Time.get_ticks_usec()
	var deferred_stage_count := 0
	var completed_stage_count := 0
	var polled_count := 0
	var poll_start_us := Time.get_ticks_usec()
	polled_count = _poll_water_patch_mesh_results(perf_stats)
	if polled_count > 0:
		completed_stage_count += 1
	if collect_perf_stats:
		perf_stats["mesh_poll"] = float(Time.get_ticks_usec() - poll_start_us) / 1000.0
		perf_stats["mesh_polled_count"] = float(polled_count)

	var apply_start_us := Time.get_ticks_usec()
	var previous_apply_elapsed_ms: float = _water_mesh_last_apply_elapsed_ms
	var apply_boost_active: bool = _water_patch_mesh_apply_boost_active()
	var apply_limit: int = _water_patch_mesh_apply_limit(apply_boost_active)
	var apply_budget_ms: float = _water_patch_mesh_apply_budget_ms(apply_boost_active)
	var apply_budget_bytes: int = _water_patch_mesh_apply_budget_bytes(apply_boost_active)
	var apply_queue_before: int = mesh_apply_queue.size()
	var applied_count: int = _apply_ready_water_patch_meshes(
		apply_budget_ms,
		apply_budget_bytes,
		apply_limit,
		perf_stats
	)
	# The kept meshes after the view's, in what is left of the frame's apply limits.
	applied_count += _apply_kept_water_patch_meshes(
		apply_start_us,
		apply_budget_ms,
		apply_limit - _water_mesh_applies_processed,
		perf_stats
	)
	var apply_elapsed_ms := float(Time.get_ticks_usec() - apply_start_us) / 1000.0
	_water_mesh_last_apply_elapsed_ms = apply_elapsed_ms
	if apply_queue_before != mesh_apply_queue.size():
		completed_stage_count += 1
	if collect_perf_stats:
		perf_stats["mesh_apply"] = apply_elapsed_ms
		perf_stats["mesh_applied_count"] = float(applied_count)
		perf_stats["mesh_apply_limit_count"] = float(apply_limit)
		perf_stats["mesh_apply_budget_ms"] = apply_budget_ms
		perf_stats["mesh_apply_budget_bytes"] = float(apply_budget_bytes)
		perf_stats["mesh_apply_boost_active_count"] = 1.0 if apply_boost_active else 0.0
		perf_stats["mesh_apply_headroom_frame_ms"] = _water_mesh_last_frame_elapsed_ms
		perf_stats["mesh_apply_previous_ms"] = previous_apply_elapsed_ms

	var submit_backlog_active := false
	var submit_budget := 0
	var submitted_count := 0
	if _water_mesh_refresh_stage_budget_exhausted(refresh_work_start_us, completed_stage_count):
		if not mesh_refresh_queue.is_empty() or not mesh_upgrade_queue.is_empty() or not mesh_kept_queue.is_empty():
			deferred_stage_count += 1
	else:
		var submit_start_us := Time.get_ticks_usec()
		submit_backlog_active = _water_patch_mesh_backlog_active()
		submit_budget = _water_patch_mesh_submit_budget(budget, submit_backlog_active)
		submitted_count = _submit_water_patch_mesh_requests(
			submit_budget,
			PRELOAD_MESH_SUBMIT_MS if _mesh_preload else WATER_PATCH_MESH_SUBMIT_BUDGET_MS,
			perf_stats,
			submit_backlog_active
		)
		if collect_perf_stats:
			perf_stats["mesh_submit"] = float(Time.get_ticks_usec() - submit_start_us) / 1000.0
			perf_stats["mesh_submit_budget_count"] = float(submit_budget)
			perf_stats["mesh_submitted_count"] = float(submitted_count)

	if collect_perf_stats:
		perf_stats["mesh_refresh_stage_deferred_count"] = float(deferred_stage_count)
		perf_stats["mesh_submit_budget_count"] = float(submit_budget)
		perf_stats["mesh_submitted_count"] = float(submitted_count)
		perf_stats["mesh_queue_after_count"] = float(mesh_refresh_queue.size())
		perf_stats["mesh_pending_after_count"] = float(mesh_pending_lod.size())
		perf_stats["mesh_apply_queue_after_count"] = float(mesh_apply_queue.size())
		perf_stats["mesh_apply_queue_bytes"] = float(_water_mesh_apply_queue_estimated_bytes())
	return perf_stats

func _water_patch_mesh_queue_compaction_needed() -> bool:
	var queue_count: int = mesh_refresh_queue.size() + mesh_upgrade_queue.size()
	if queue_count == 0:
		return false
	var requested_count: int = mesh_refresh_requested_lod.size()
	if requested_count == 0:
		return true
	return queue_count >= 256 or queue_count >= requested_count * 2 + 32

func _compact_water_patch_mesh_refresh_queue() -> int:
	var removed := _compact_mesh_queue(mesh_refresh_queue, false)
	return removed + _compact_mesh_queue(mesh_upgrade_queue, true)

# Drops `queue`'s stale entries (no request, a request of the other cause, a repeat) in place and
# sorts the rest by camera priority. Returns the entries dropped. O(queue log queue).
func _compact_mesh_queue(queue: Array[Vector2i], upgrade: bool) -> int:
	var removed_count: int = 0
	var compacted_queue: Array[Vector2i] = []
	var retained_lookup: Dictionary = {}
	for key in queue:
		if (
			not mesh_refresh_requested_lod.has(key)
			or mesh_refresh_upgrade.has(key) != upgrade
			or retained_lookup.has(key)
		):
			removed_count += 1
			continue
		retained_lookup[key] = true
		compacted_queue.append(key)
	_sort_patch_keys_by_camera_priority(compacted_queue)
	queue.assign(compacted_queue)
	return removed_count

func _water_patch_mesh_submit_budget(base_budget: int, backlog_active: bool) -> int:
	if _mesh_preload:
		_mesh_preload_room_bytes = PRELOAD_MESH_IN_FLIGHT_BYTES - _mesh_in_flight_bytes()
		return maxi(0, PRELOAD_MESH_IN_FLIGHT - _mesh_in_flight_count())
	var pending_count: int = mesh_pending_lod.size()
	if pending_count >= WATER_PATCH_MESH_PENDING_HARD_LIMIT:
		return 0
	if pending_count >= WATER_PATCH_MESH_PENDING_SOFT_LIMIT:
		return mini(base_budget, 2)
	if _water_patch_mesh_ready_backlog_active():
		return mini(base_budget, WATER_PATCH_MESH_BUSY_REQUEST_BUDGET_PER_FRAME)
	if backlog_active:
		return maxi(base_budget, WATER_PATCH_MESH_BACKLOG_REQUEST_BUDGET_PER_FRAME)
	return base_budget

func _water_mesh_refresh_stage_budget_exhausted(start_us: int, completed_stage_count: int) -> bool:
	# The preload's submits keep the jobs fed; their own slice and in-flight bounds limit them.
	if completed_stage_count <= 0 or _mesh_preload:
		return false
	return float(Time.get_ticks_usec() - start_us) / 1000.0 >= WATER_PATCH_MESH_REFRESH_SOFT_BUDGET_MS

func _water_patch_mesh_backlog_active() -> bool:
	return (
		mesh_pending_lod.size() < WATER_PATCH_MESH_PENDING_SOFT_LIMIT
		and mesh_refresh_requested_lod.size() >= WATER_PATCH_MESH_BACKLOG_REQUEST_THRESHOLD
	)

func _submit_water_patch_mesh_requests(
	budget: int,
	submit_budget_ms: float,
	perf_stats: Dictionary = {},
	backlog_active: bool = false
) -> int:
	if not simulation_node.has_method("request_water_patch_meshes"):
		return 0
	if budget <= 0:
		return 0
	var submit_start_us: int = Time.get_ticks_usec()
	var submitted_count := 0
	var inspected_count := 0
	var stale_count := 0
	var dry_count := 0
	var request_sent_count := 0
	var request_raw_count := 0
	var request_accepted_count := 0
	var request_invalid_count := 0
	var request_duplicate_count := 0
	var request_cache_hit_count := 0
	var request_in_flight_count := 0
	var request_build_queued_count := 0
	var batch_count := 0
	var submitted_by_cause := [0, 0]
	var upgrades_held := 0
	var core_busy := false
	# Holes first, then upgrades while the ledger's upgrade room lasts (`TERRAIN-41` L2).
	for upgrade: bool in [false, true]:
		var queue: Array[Vector2i] = mesh_upgrade_queue if upgrade else mesh_refresh_queue
		while not core_busy and submitted_count < budget and not queue.is_empty() and _mesh_preload_admits():
			if _time_budget_exhausted(submit_start_us, submit_budget_ms, inspected_count):
				break
			if upgrade and not _mesh_room_for_upgrade():
				upgrades_held = queue.size()
				break
			var requests := PackedInt32Array()
			var batch_remaining: int = mini(WATER_PATCH_MESH_SUBMIT_BATCH_SIZE, budget - submitted_count)
			while batch_remaining > 0 and not queue.is_empty() and _mesh_preload_admits():
				if _time_budget_exhausted(submit_start_us, submit_budget_ms, inspected_count):
					break
				var key: Vector2i = queue.pop_front()
				inspected_count += 1
				if not mesh_refresh_requested_lod.has(key) or mesh_refresh_upgrade.has(key) != upgrade:
					# No request, or one of the other cause (it has its own entry there).
					stale_count += 1
					continue
				var lod_step := int(mesh_refresh_requested_lod[key])
				mesh_refresh_requested_lod.erase(key)
				mesh_refresh_upgrade.erase(key)
				var patch: Dictionary = patches.get(key, {})
				if patch.is_empty() or not resident_patch_lookup.has(key):
					mesh_pending_lod.erase(key)
					stale_count += 1
					continue
				if int(patch.get("depth_nonzero_count", 0)) <= 0:
					_set_empty_mesh(patch)
					patch_bounds_changed.emit(key)
					patch["mesh_stats"] = _empty_water_mesh_stats(int(patch.get("lod_step", 1)))
					mesh_pending_lod.erase(key)
					dry_count += 1
					continue
				if int(patch.get("lod_step", 1)) != lod_step:
					stale_count += 1
					continue
				requests.push_back(key.x)
				requests.push_back(key.y)
				requests.push_back(lod_step)
				mesh_pending_lod[key] = lod_step
				_mesh_preload_room_bytes -= _mesh_bytes_max(lod_step)
				batch_remaining -= 1
			if requests.is_empty():
				continue
			var request_result: Dictionary = simulation_node.request_water_patch_meshes(requests) as Dictionary
			if bool(request_result.get("core_busy", false)):
				for request_index in range(requests.size() / 3):
					var request_key := Vector2i(
						requests[request_index * 3],
						requests[request_index * 3 + 1]
					)
					var request_lod := int(requests[request_index * 3 + 2])
					mesh_pending_lod.erase(request_key)
					_queue_patch_mesh_refresh(request_key, request_lod)
				core_busy = true
				break
			var batch_submitted_count: int = int(request_result.get("accepted_count", 0))
			request_sent_count += requests.size() / 3
			request_raw_count += int(request_result.get("raw_count", requests.size() / 3))
			request_accepted_count += batch_submitted_count
			request_invalid_count += int(request_result.get("invalid_count", 0))
			request_duplicate_count += int(request_result.get("duplicate_count", 0))
			request_cache_hit_count += int(request_result.get("cache_hit_count", 0))
			request_in_flight_count += int(request_result.get("in_flight_count", 0))
			request_build_queued_count += int(request_result.get("build_queued_count", 0))
			submitted_count += batch_submitted_count
			submitted_by_cause[1 if upgrade else 0] += batch_submitted_count
			batch_count += 1
	# The kept meshes last (`TERRAIN-63`), while the ledger's upgrade room lasts. A request whose
	# patch was shown, released or changed since it was asked for has no entry any more (stale).
	var kept_submitted := 0
	while (not core_busy and submitted_count < budget and not mesh_kept_queue.is_empty()
			and _mesh_preload_admits()):
		if _time_budget_exhausted(submit_start_us, submit_budget_ms, inspected_count):
			break
		if not _mesh_room_for_upgrade():
			break
		var kept_requests := PackedInt32Array()
		var kept_remaining: int = mini(WATER_PATCH_MESH_SUBMIT_BATCH_SIZE, budget - submitted_count)
		while kept_remaining > 0 and not mesh_kept_queue.is_empty() and _mesh_preload_admits():
			var key: Vector2i = mesh_kept_queue.pop_front()
			inspected_count += 1
			if not mesh_kept_requested.has(key):
				stale_count += 1
				continue
			mesh_kept_requested.erase(key)
			kept_requests.append_array(PackedInt32Array([key.x, key.y, KEPT_WATER_STEP]))
			mesh_pending_kept[key] = KEPT_WATER_STEP
			_mesh_preload_room_bytes -= _mesh_bytes_max(KEPT_WATER_STEP)
			kept_remaining -= 1
		if kept_requests.is_empty():
			continue
		var kept_result: Dictionary = simulation_node.request_water_patch_meshes(kept_requests) as Dictionary
		if bool(kept_result.get("core_busy", false)):
			for request_index in range(kept_requests.size() / 3):
				var request_key := Vector2i(kept_requests[request_index * 3], kept_requests[request_index * 3 + 1])
				mesh_pending_kept.erase(request_key)
				mesh_kept_requested[request_key] = true
				mesh_kept_queue.append(request_key)
			core_busy = true
			if not perf_stats.is_empty():
				perf_stats["mesh_kept_core_busy_count"] = 1.0
			break
		var kept_accepted := int(kept_result.get("accepted_count", 0))
		request_sent_count += kept_requests.size() / 3
		request_accepted_count += kept_accepted
		request_cache_hit_count += int(kept_result.get("cache_hit_count", 0))
		request_build_queued_count += int(kept_result.get("build_queued_count", 0))
		submitted_count += kept_accepted
		kept_submitted += kept_accepted
		batch_count += 1
	if not perf_stats.is_empty():
		perf_stats["mesh_kept_submitted_count"] = float(kept_submitted)
		perf_stats["mesh_submit_backlog_active_count"] = 1.0 if backlog_active else 0.0
		perf_stats["mesh_submit_inspected_count"] = float(inspected_count)
		perf_stats["mesh_submit_stale_count"] = float(stale_count)
		perf_stats["mesh_submit_dry_count"] = float(dry_count)
		perf_stats["mesh_submit_request_sent_count"] = float(request_sent_count)
		perf_stats["mesh_request_raw_count"] = float(request_raw_count)
		perf_stats["mesh_request_accepted_count"] = float(request_accepted_count)
		perf_stats["mesh_request_invalid_count"] = float(request_invalid_count)
		perf_stats["mesh_request_duplicate_count"] = float(request_duplicate_count)
		perf_stats["mesh_request_cache_hit_count"] = float(request_cache_hit_count)
		perf_stats["mesh_request_in_flight_count"] = float(request_in_flight_count)
		perf_stats["mesh_request_build_queued_count"] = float(request_build_queued_count)
		perf_stats["mesh_submit_batch_count"] = float(batch_count)
		perf_stats["mesh_hole_submitted_count"] = float(submitted_by_cause[0])
		perf_stats["mesh_upgrade_submitted_count"] = float(submitted_by_cause[1])
		perf_stats["mesh_upgrade_submit_held_count"] = float(upgrades_held)
	return submitted_count

func _water_patch_mesh_poll_budget() -> int:
	# The preload's: every mesh asked for (what is out or polled is bounded at the submit).
	if _mesh_preload:
		return mesh_pending_lod.size() + mesh_pending_kept.size()
	var apply_queue_count: int = mesh_apply_queue.size()
	if apply_queue_count >= WATER_PATCH_MESH_APPLY_QUEUE_HARD_LIMIT:
		return 0
	var apply_queue_bytes: int = _water_mesh_apply_queue_estimated_bytes()
	if apply_queue_bytes >= WATER_PATCH_MESH_APPLY_QUEUE_HARD_BYTES:
		return 0
	var apply_queue_room: int = WATER_PATCH_MESH_APPLY_QUEUE_HARD_LIMIT - apply_queue_count
	var pending_count: int = mesh_pending_lod.size() + mesh_pending_kept.size()
	if pending_count <= 0:
		return 0
	var backlog_active: bool = (
		pending_count >= WATER_PATCH_MESH_POLL_BACKLOG_THRESHOLD
		or _water_mesh_ready_backlog_estimate >= WATER_PATCH_MESH_POLL_BACKLOG_THRESHOLD
	)
	var target_budget := WATER_PATCH_MESH_POLL_BUDGET_PER_FRAME
	if backlog_active and _water_patch_mesh_apply_boost_active():
		target_budget = WATER_PATCH_MESH_POLL_HEADROOM_BUDGET_PER_FRAME
	elif (
		backlog_active
		and apply_queue_count < WATER_PATCH_MESH_APPLY_QUEUE_SOFT_LIMIT
		and apply_queue_bytes < WATER_PATCH_MESH_APPLY_QUEUE_SOFT_BYTES
	):
		target_budget = WATER_PATCH_MESH_POLL_BACKLOG_BUDGET_PER_FRAME
	return mini(pending_count, mini(apply_queue_room, target_budget))

func _water_patch_mesh_ready_backlog_active() -> bool:
	return (
		_water_mesh_ready_backlog_estimate >= WATER_PATCH_MESH_READY_BACKLOG_BOOST_THRESHOLD
		or mesh_apply_queue.size() >= WATER_PATCH_MESH_APPLY_QUEUE_SOFT_LIMIT
		or _water_mesh_apply_queue_estimated_bytes() >= WATER_PATCH_MESH_APPLY_QUEUE_SOFT_BYTES
	)

func _water_patch_mesh_apply_boost_active() -> bool:
	return (
		_water_patch_mesh_ready_backlog_active()
		and _water_mesh_last_frame_elapsed_ms > 0.0
		and _water_mesh_last_frame_elapsed_ms <= WATER_PATCH_MESH_APPLY_HEADROOM_FRAME_MS
		and _water_mesh_last_apply_elapsed_ms <= WATER_PATCH_MESH_APPLY_HEADROOM_PREVIOUS_APPLY_MS
	)

func _water_patch_mesh_apply_limit(boost_active: bool) -> int:
	if _mesh_preload:
		return PRELOAD_MESH_IN_FLIGHT
	if boost_active:
		return WATER_PATCH_MESH_APPLY_HEADROOM_MAX_PER_FRAME
	return WATER_PATCH_MESH_APPLY_MAX_PER_FRAME

func _water_patch_mesh_apply_budget_ms(boost_active: bool) -> float:
	if _mesh_preload:
		return PRELOAD_MESH_APPLY_MS
	if boost_active:
		return WATER_PATCH_MESH_APPLY_HEADROOM_BUDGET_MS
	return WATER_PATCH_MESH_APPLY_BUDGET_MS

func _water_patch_mesh_apply_budget_bytes(boost_active: bool) -> int:
	if _mesh_preload:
		return PRELOAD_MESH_IN_FLIGHT_BYTES
	if boost_active:
		return WATER_PATCH_MESH_APPLY_HEADROOM_BUDGET_BYTES
	return WATER_PATCH_MESH_APPLY_BUDGET_BYTES

func _poll_water_patch_mesh_results(perf_stats: Dictionary) -> int:
	if (
		not simulation_node.has_method("poll_ready_water_patch_meshes")
		or (mesh_pending_lod.is_empty() and mesh_pending_kept.is_empty())
	):
		_water_mesh_ready_backlog_estimate = 0
		return 0

	var poll_budget: int = _water_patch_mesh_poll_budget()
	var apply_queue_room: int = max(0, WATER_PATCH_MESH_APPLY_QUEUE_HARD_LIMIT - mesh_apply_queue.size())
	if not perf_stats.is_empty():
		var headroom_active: bool = _water_patch_mesh_apply_boost_active()
		perf_stats["mesh_poll_requested_count"] = float(mesh_pending_lod.size())
		perf_stats["mesh_poll_return_budget_count"] = float(poll_budget)
		perf_stats["mesh_poll_apply_queue_bytes"] = float(_water_mesh_apply_queue_estimated_bytes())
		perf_stats["mesh_poll_backlog_active_count"] = (
			1.0
			if (
				mesh_pending_lod.size() >= WATER_PATCH_MESH_POLL_BACKLOG_THRESHOLD
				or _water_mesh_ready_backlog_estimate >= WATER_PATCH_MESH_POLL_BACKLOG_THRESHOLD
			)
			else 0.0
		)
		perf_stats["mesh_poll_headroom_active_count"] = 1.0 if headroom_active else 0.0
		perf_stats["mesh_poll_apply_queue_room_count"] = float(apply_queue_room)
		perf_stats["mesh_ready_backlog_estimate_count"] = float(_water_mesh_ready_backlog_estimate)
	if poll_budget <= 0:
		return 0

	var poll_result: Dictionary = simulation_node.poll_ready_water_patch_meshes(
		poll_budget
	) as Dictionary
	var meshes: Array = poll_result.get("meshes", []) as Array
	var polled_count: int = 0
	var local_stale_count: int = 0
	for mesh_variant in meshes:
		var mesh_data: Dictionary = mesh_variant as Dictionary
		var key: Vector2i = Vector2i(
			int(mesh_data.get("patch_x", -1)),
			int(mesh_data.get("patch_z", -1))
		)
		var lod_step: int = int(mesh_data.get("lod_step", 1))
		if int(mesh_pending_lod.get(key, 0)) != lod_step and int(mesh_pending_kept.get(key, 0)) == lod_step:
			# A kept mesh (`TERRAIN-63`): to its own apply queue, behind the view's.
			mesh_pending_kept.erase(key)
			if _kept_mesh_data_matches_patch(key, mesh_data):
				mesh_kept_apply_queue.append(mesh_data)
				polled_count += 1
			else:
				local_stale_count += 1
				_kept_mesh_stale(key, perf_stats)
			continue
		if int(mesh_pending_lod.get(key, 0)) != lod_step:
			local_stale_count += 1
			continue
		if not _water_patch_mesh_data_matches_patch(key, lod_step, mesh_data):
			local_stale_count += 1
			continue
		mesh_pending_lod.erase(key)
		# Its cause when polled: holes apply first (`TERRAIN-41` L2).
		mesh_data["upgrade"] = _mesh_need(patches[key]) == MESH_NEED_UPGRADE
		mesh_apply_queue.append(mesh_data)
		polled_count += 1
	var sorted_apply_queue_count := 0
	if polled_count > 0 and mesh_apply_queue.size() > 1:
		_sort_mesh_apply_queue_by_camera_priority()
		sorted_apply_queue_count = mesh_apply_queue.size()
	var ready_before_count: int = int(poll_result.get("ready_before_count", meshes.size()))
	var emitted_count: int = int(poll_result.get("emitted_count", meshes.size()))
	var requested_after_count: int = int(poll_result.get("requested_after_count", mesh_pending_lod.size()))
	# The kept requests are not what a settled view waits for (`TERRAIN-63`): left out.
	_water_mesh_ready_backlog_estimate = max(0,
		max(ready_before_count - emitted_count, requested_after_count) - mesh_pending_kept.size())
	if not perf_stats.is_empty():
		perf_stats["mesh_poll_ready_returned_count"] = float(meshes.size())
		perf_stats["mesh_poll_local_stale_count"] = float(local_stale_count)
		perf_stats["mesh_apply_queue_sort_count"] = float(sorted_apply_queue_count)
		perf_stats["mesh_ready_completed_count"] = float(poll_result.get("completed_count", 0))
		perf_stats["mesh_ready_before_count"] = float(ready_before_count)
		perf_stats["mesh_ready_emitted_count"] = float(emitted_count)
		perf_stats["mesh_ready_stale_count"] = float(poll_result.get("stale_ready_count", 0))
		perf_stats["mesh_ready_missing_count"] = float(poll_result.get("missing_ready_count", 0))
		perf_stats["mesh_ready_requested_before_count"] = float(
			poll_result.get("requested_before_count", 0)
		)
		perf_stats["mesh_ready_requested_after_count"] = float(requested_after_count)
		perf_stats["mesh_ready_backlog_estimate_count"] = float(_water_mesh_ready_backlog_estimate)
	return polled_count

func _sort_mesh_apply_queue_by_camera_priority() -> void:
	var origin: Vector2i = _current_camera_patch_key()
	mesh_apply_queue.sort_custom(func(a: Dictionary, b: Dictionary):
		# Holes before upgrades, then nearest first.
		var upgrade_a := bool(a.get("upgrade", false))
		if upgrade_a != bool(b.get("upgrade", false)):
			return not upgrade_a
		var ax: int = int(a.get("patch_x", -1))
		var ay: int = int(a.get("patch_z", -1))
		var bx: int = int(b.get("patch_x", -1))
		var by: int = int(b.get("patch_z", -1))
		var distance_a: int = absi(ax - origin.x) + absi(ay - origin.y)
		var distance_b: int = absi(bx - origin.x) + absi(by - origin.y)
		if distance_a == distance_b:
			if ay == by:
				return ax < bx
			return ay < by
		return distance_a < distance_b
	)

func _apply_ready_water_patch_meshes(
	apply_budget_ms: float,
	apply_budget_bytes: int,
	max_patches: int,
	perf_stats: Dictionary
) -> int:
	_water_mesh_applies_processed = 0
	if mesh_apply_queue.is_empty():
		return 0
	var apply_start_us := Time.get_ticks_usec()
	var processed_count: int = 0
	var applied_count: int = 0
	var processed_bytes: int = 0
	var applied_by_cause := [0, 0]
	var returned_count := 0
	_water_mesh_applies_processed = 0
	while processed_count < max_patches and not mesh_apply_queue.is_empty():
		var mesh_data: Dictionary = mesh_apply_queue.front()
		var upgrade := _mesh_data_is_upgrade(mesh_data)
		if upgrade and not _mesh_room_for_upgrade():
			# No upgrade room: the queue's upgrades (holes sort first) go back to their requests
			# (the bake cache answers them again), so they never hold a hole's mesh back.
			returned_count += _return_upgrade_meshes()
			continue
		mesh_apply_queue.pop_front()
		processed_bytes += _water_mesh_data_estimated_bytes(mesh_data)
		if _apply_water_patch_mesh_data(mesh_data):
			applied_count += 1
			applied_by_cause[1 if upgrade else 0] += 1
		processed_count += 1
		var elapsed_ms := float(Time.get_ticks_usec() - apply_start_us) / 1000.0
		if processed_count > 0 and elapsed_ms >= apply_budget_ms:
			break
		if processed_count > 0 and processed_bytes >= apply_budget_bytes:
			break
	_water_mesh_applies_processed = processed_count
	if not perf_stats.is_empty():
		perf_stats["mesh_apply_processed_count"] = float(processed_count)
		perf_stats["mesh_apply_processed_bytes"] = float(processed_bytes)
		perf_stats["mesh_apply_stale_count"] = float(processed_count - applied_count)
		perf_stats["mesh_hole_applied_count"] = float(applied_by_cause[0])
		perf_stats["mesh_upgrade_applied_count"] = float(applied_by_cause[1])
		perf_stats["mesh_upgrade_returned_count"] = float(returned_count)
	return applied_count

# Whether a polled mesh replaces one its patch's node draws at another step (an upgrade). O(1).
func _mesh_data_is_upgrade(mesh_data: Dictionary) -> bool:
	var key := Vector2i(int(mesh_data.get("patch_x", -1)), int(mesh_data.get("patch_z", -1)))
	return _mesh_need(patches.get(key, {})) == MESH_NEED_UPGRADE

# Puts the apply queue's upgrades back as upgrade requests, keeping its holes in order. Returns
# how many went back. O(apply queue), at most its hard limit.
func _return_upgrade_meshes() -> int:
	var kept: Array[Dictionary] = []
	var returned := 0
	for mesh_data: Dictionary in mesh_apply_queue:
		if not _mesh_data_is_upgrade(mesh_data):
			kept.append(mesh_data)
			continue
		var key := Vector2i(int(mesh_data.get("patch_x", -1)), int(mesh_data.get("patch_z", -1)))
		var lod_step := int(mesh_data.get("lod_step", 1))
		# A mesh of a step its patch left is dropped: the level change that moved the patch queued
		# its own step, which asking again for this one would overwrite (the patch then kept an
		# older step's mesh with nothing in flight).
		if not _water_patch_mesh_data_matches_patch(key, lod_step, mesh_data):
			continue
		_queue_patch_mesh_refresh(key, lod_step)
		returned += 1
	mesh_apply_queue.assign(kept)
	return returned

func _apply_water_patch_mesh_data(mesh_data: Dictionary) -> bool:
	var key: Vector2i = Vector2i(
		int(mesh_data.get("patch_x", -1)),
		int(mesh_data.get("patch_z", -1))
	)
	var lod_step: int = int(mesh_data.get("lod_step", 1))
	if not _water_patch_mesh_data_matches_patch(key, lod_step, mesh_data):
		return false
	var patch: Dictionary = patches[key]
	var patch_node: MeshInstance3D = patch["node"]
	var first_mesh := _water_state(patch) == 2
	patch_node.mesh = _baked_water_patch_mesh(mesh_data)
	_set_mesh_bytes(patch, _water_mesh_data_estimated_bytes(mesh_data))
	patch["held_mesh"] = PackedInt64Array([lod_step, int(patch.get("cover_generation", 0)),
		int(patch.get("depth_signature", 0))])
	patch_bounds_changed.emit(key)
	patch["mesh_stats"] = _water_mesh_stats_from_baked_data(mesh_data)
	patch["held_mesh_stats"] = patch["mesh_stats"]
	# A shown patch's first mesh: its ground, held for it, draws from the next pass (`TERRAIN-58`).
	if first_mesh and _stream != null:
		_stream.water_patch_state(key, 1)
	return true

# The kept meshes waiting for their apply (`TERRAIN-63`), after the view's: each a unit charged
# to the install ledger and admitted only inside its upgrade room, within the frame's apply budget
# (started at `start_us`) and `max_patches`. Returns how many were applied. O(applied).
func _apply_kept_water_patch_meshes(
	start_us: int,
	apply_budget_ms: float,
	max_patches: int,
	perf_stats: Dictionary
) -> int:
	var applied := 0
	var processed := 0
	var spent_us := 0.0
	var longest_us := 0.0
	while processed < max_patches and not mesh_kept_apply_queue.is_empty():
		if float(Time.get_ticks_usec() - start_us) / 1000.0 >= apply_budget_ms:
			break
		if not _mesh_room_for_upgrade():
			break
		var unit_start_us := Time.get_ticks_usec()
		var mesh_data: Dictionary = mesh_kept_apply_queue.pop_front()
		processed += 1
		if _apply_kept_water_patch_mesh_data(mesh_data):
			applied += 1
			var unit_us := float(Time.get_ticks_usec() - unit_start_us)
			spent_us += unit_us
			longest_us = maxf(longest_us, unit_us)
	if not perf_stats.is_empty():
		perf_stats["mesh_kept_applied_count"] = float(applied)
		perf_stats["mesh_kept_apply_us"] = spent_us
		perf_stats["mesh_kept_apply_max_us"] = longest_us
	return applied

# Applies a kept mesh to its hidden patch's node (no `visible` change) and marks it kept; reports
# the patch's first mesh to the stream node (its book: the request answered). False when the mesh
# is no longer its patch's. O(1) beyond the mesh's upload.
func _apply_kept_water_patch_mesh_data(mesh_data: Dictionary) -> bool:
	var key := Vector2i(int(mesh_data.get("patch_x", -1)), int(mesh_data.get("patch_z", -1)))
	if not _kept_mesh_data_matches_patch(key, mesh_data):
		_kept_mesh_stale(key, {})
		return false
	var patch: Dictionary = patches[key]
	_set_mesh_bytes(patch, 0)
	patch["kept_mesh"] = true
	(patch["node"] as MeshInstance3D).mesh = _baked_water_patch_mesh(mesh_data)
	_set_mesh_bytes(patch, _water_mesh_data_estimated_bytes(mesh_data))
	patch["held_mesh"] = PackedInt64Array([KEPT_WATER_STEP, int(patch.get("cover_generation", 0)),
		int(patch.get("depth_signature", 0))])
	patch["mesh_stats"] = _water_mesh_stats_from_baked_data(mesh_data)
	patch["held_mesh_stats"] = patch["mesh_stats"]
	# Hidden: the reflection's books take no patch that is not shown (`RENDER-76`).
	patch_bounds_changed.emit(key)
	if _stream != null:
		_stream.water_patch_state(key, 1)
	return true

# Whether a kept mesh is still its patch's: built, hidden, wet without a mesh of its cover and
# depth (`_mesh_need`'s hole), and the mesh of that cover and depth at KEPT_WATER_STEP. O(1).
func _kept_mesh_data_matches_patch(key: Vector2i, mesh_data: Dictionary) -> bool:
	var patch: Dictionary = patches.get(key, {})
	if patch.is_empty() or resident_patch_lookup.has(key) or _water_state(patch) != 2:
		return false
	return (
		int(mesh_data.get("lod_step", 0)) == KEPT_WATER_STEP
		and int(mesh_data.get("cover_generation", -1)) == int(patch.get("cover_generation", 0))
		and int(mesh_data.get("depth_signature", -1)) == int(patch.get("depth_signature", 0))
	)

# A kept mesh found not its patch's: a hidden patch's state goes to the stream node again, so its
# book ends the request and may ask anew (a show, a release or a change reported it already).
func _kept_mesh_stale(key: Vector2i, perf_stats: Dictionary) -> void:
	if not perf_stats.is_empty():
		perf_stats["mesh_kept_stale_count"] = float(perf_stats.get("mesh_kept_stale_count", 0.0)) + 1.0
	var patch: Dictionary = patches.get(key, {})
	if not patch.is_empty() and not resident_patch_lookup.has(key) and _stream != null:
		_stream.water_patch_state(key, _water_state(patch))

func _water_patch_mesh_data_matches_patch(
	key: Vector2i,
	lod_step: int,
	mesh_data: Dictionary
) -> bool:
	var patch: Dictionary = patches.get(key, {})
	if patch.is_empty() or not resident_patch_lookup.has(key):
		return false
	if lod_step <= 0 or int(patch.get("lod_step", 1)) != lod_step:
		return false
	if int(patch.get("depth_nonzero_count", 0)) <= 0:
		return false
	var expected_cover_generation: int = int(patch.get("cover_generation", 0))
	var mesh_cover_generation: int = int(
		mesh_data.get("cover_generation", expected_cover_generation - 1)
	)
	if mesh_cover_generation != expected_cover_generation:
		return false
	var expected_depth_signature: int = int(patch.get("depth_signature", 0))
	var mesh_depth_signature: int = int(mesh_data.get("depth_signature", expected_depth_signature - 1))
	return mesh_depth_signature == expected_depth_signature

func _baked_water_patch_mesh(mesh_data: Dictionary) -> ArrayMesh:
	var mesh := ArrayMesh.new()
	var vertices: PackedVector3Array = mesh_data.get("vertices", PackedVector3Array()) as PackedVector3Array
	if vertices.size() < 3:
		return mesh
	var normals: PackedVector3Array = mesh_data.get("normals", PackedVector3Array()) as PackedVector3Array
	var uvs: PackedVector2Array = mesh_data.get("uvs", PackedVector2Array()) as PackedVector2Array
	var indices: PackedInt32Array = mesh_data.get("indices", PackedInt32Array()) as PackedInt32Array
	var full_grid_cache_key: String = _full_water_grid_mesh_cache_key(mesh_data, vertices, indices)
	if not full_grid_cache_key.is_empty():
		if full_water_grid_mesh_cache.has(full_grid_cache_key):
			_water_full_grid_mesh_cache_hit_count += 1
			return full_water_grid_mesh_cache[full_grid_cache_key] as ArrayMesh
		_water_full_grid_mesh_cache_miss_count += 1
	var arrays: Array = []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = vertices
	if normals.size() == vertices.size():
		arrays[Mesh.ARRAY_NORMAL] = normals
	if uvs.size() == vertices.size():
		arrays[Mesh.ARRAY_TEX_UV] = uvs
	if indices.size() >= 3:
		arrays[Mesh.ARRAY_INDEX] = indices
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	if not full_grid_cache_key.is_empty():
		full_water_grid_mesh_cache[full_grid_cache_key] = mesh
	return mesh

func _full_water_grid_mesh_cache_key(
	mesh_data: Dictionary,
	vertices: PackedVector3Array,
	indices: PackedInt32Array
) -> String:
	var mesh_cells: int = int(mesh_data.get("mesh_cells", 0))
	if mesh_cells <= 0:
		return ""
	if int(mesh_data.get("mesh_full_cells", 0)) != mesh_cells:
		return ""
	if int(mesh_data.get("mesh_partial_cells", 0)) != 0:
		return ""
	if int(mesh_data.get("mesh_conservative_cells", 0)) != 0:
		return ""
	if int(mesh_data.get("mesh_dry_cells", 0)) != 0:
		return ""
	if int(mesh_data.get("mesh_road_clipped_cells", 0)) != 0:
		return ""
	if indices.size() < 3 or vertices.size() < 3:
		return ""
	var width: float = float(mesh_data.get("mesh_world_size_x", 0.0))
	var depth: float = float(mesh_data.get("mesh_world_size_z", 0.0))
	if width <= 0.0 or depth <= 0.0:
		return ""
	var lod_step: int = int(mesh_data.get("lod_step", 1))
	return _full_water_grid_mesh_cache_key_from_values(
		lod_step,
		mesh_cells,
		vertices.size(),
		indices.size(),
		width,
		depth
	)

func _full_water_grid_mesh_cache_key_from_values(
	lod_step: int,
	mesh_cells: int,
	vertex_count: int,
	index_count: int,
	width: float,
	depth: float
) -> String:
	return "%d:%d:%d:%d:%.3f:%.3f" % [
		lod_step,
		mesh_cells,
		vertex_count,
		index_count,
		width,
		depth,
	]

func _water_mesh_data_estimated_bytes(mesh_data: Dictionary) -> int:
	var estimated_bytes: int = int(mesh_data.get("mesh_estimated_bytes", 0))
	if estimated_bytes > 0:
		return estimated_bytes
	var vertices: PackedVector3Array = mesh_data.get("vertices", PackedVector3Array()) as PackedVector3Array
	var normals: PackedVector3Array = mesh_data.get("normals", PackedVector3Array()) as PackedVector3Array
	var uvs: PackedVector2Array = mesh_data.get("uvs", PackedVector2Array()) as PackedVector2Array
	var indices: PackedInt32Array = mesh_data.get("indices", PackedInt32Array()) as PackedInt32Array
	return vertices.size() * 12 + normals.size() * 12 + uvs.size() * 8 + indices.size() * 4

func _water_mesh_apply_queue_estimated_bytes() -> int:
	var total_bytes: int = 0
	for mesh_data: Dictionary in mesh_apply_queue:
		total_bytes += _water_mesh_data_estimated_bytes(mesh_data)
	return total_bytes

func _water_mesh_stats_from_baked_data(mesh_data: Dictionary) -> Dictionary:
	return {
		"lod_step": int(mesh_data.get("lod_step", 1)),
		"cells_total": int(mesh_data.get("mesh_cells", 0)),
		"full_cells": int(mesh_data.get("mesh_full_cells", 0)),
		"partial_cells": int(mesh_data.get("mesh_partial_cells", 0)),
		"conservative_cells": int(mesh_data.get("mesh_conservative_cells", 0)),
		"dry_cells": int(mesh_data.get("mesh_dry_cells", 0)),
		"road_clipped_cells": int(mesh_data.get("mesh_road_clipped_cells", 0)),
		"emitted_vertices": int(mesh_data.get("mesh_emitted_vertices", 0)),
		"emitted_triangles": int(mesh_data.get("mesh_emitted_triangles", 0)),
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
