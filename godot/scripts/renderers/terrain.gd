# SPDX-License-Identifier: GPL-3.0-or-later

## Terrain patch renderer — uploads chunk-local visual terrain patches and world-edge terrain skirts.
##
## Rust methods called: get_terrain_patch_layout(), get_dirty_terrain_patches(),
##   get_dirty_terrain_patch_payload_states(),
##   request_terrain_patch_payloads(), poll_ready_terrain_patch_payloads(),
##   get_terrain_border_loop(), get_heightmap_size(), get_terrain_world_size(),
##   is_terrain_dirty(), acknowledge_terrain_patches(), intersect_terrain(),
##   get_environment_image(), get_current_day(),
##   get_coal_pit_overlay_revision(),
##   get_agriculture_field_overlay_revision(), get_peat_field_overlay_strip_table(),
##   get_felled_ground_revision(),
##   and the masks' own of terrain_work_area_mask.gd
extends Node3D

# Temporary render clients must restore their saved resources before a patch is changed/recycled
# (a restage, a removal); the water reflection then refreshes its whole copy (`RENDER-75`).
signal patch_render_will_change(key: Vector2i)
# A built patch's material changed in exactly `names` (a level of detail step also gave its node
# another mesh): its render clients follow those alone (`TERRAIN-41` L1b). The water reflection's
# copy takes them at once, inside the unit that changed them, where a whole refresh compared every
# parameter (34 us a patch, three times a level change).
signal patch_parameters_changed(key: Vector2i, names: Array[StringName])
# A built patch's node was shown or hidden (`RENDER-75`): the water reflection keeps its proxies in
# step from these and the signal above, not by walking the built patches.
signal patch_visibility_changed(key: Vector2i)
signal patches_will_reset
# Another map view was opened, or none (the legend, `view_legend.gd`).
signal overlay_mode_changed(mode: int)

const BEDROCK_SHADER := preload("res://assets/materials/bedrock.gdshader")
const TERRAIN_SHADER := preload("res://assets/materials/terrain.gdshader")
# What patch_parameters_changed names for a level of detail step, a water map and a land cover.
const LOD_STEP_PARAMETERS: Array[StringName] = [&"terrain_debug_lod_step"]
# What patch_parameters_changed names when a gameplay stroke's live heights take over a patch.
const LIVE_HEIGHT_PARAMETERS: Array[StringName] = [&"terrain_brush_live_height"]
const WATERMAP_PARAMETERS: Array[StringName] = [
	&"watermap",
	&"watermap_texture_size",
	&"watermap_inner_sample_offset_texels",
	&"watermap_inner_sample_size_texels",
]
const LAND_COVER_PARAMETERS: Array[StringName] = [&"land_cover_texture", &"land_cover_world_bounds", &"grass_care"]
# The patch's biome classes (`VEG-53`, `biome_class.gdshaderinc`) on its land cover's texels.
const BIOME_PARAMETERS: Array[StringName] = [&"biome_texture", &"biome_world_bounds"]
const SceneLightingConfig := preload("res://scripts/core/scene_lighting.gd")
const TreeSpecies := preload("res://scripts/renderers/tree_species.gd")
const PerfDebug := preload("res://scripts/core/perf_debug.gd")
const GameSettings := preload("res://scripts/core/game_settings.gd")
# The payload's sample arrays a built patch drops once uploaded (`TERRAIN-41` B2).
const PAYLOAD_BYTE_FIELDS: Array[String] = ["height_bytes", "mask_bytes", "land_cover"]
# One texel of a 32-bit format: what a trimmed upload image keeps (shared, never written).
static var _trimmed_texel := PackedByteArray([0, 0, 0, 0])
const TerrainWorldNoise := preload("res://scripts/renderers/terrain_world_noise.gd")
const RenderDebug := preload("res://scripts/renderers/render_debug.gd")
const WorldMaterials := preload("res://scripts/renderers/world_materials.gd")
const TerrainGradedTiles := preload("res://scripts/renderers/terrain_graded_tiles.gd")
const PipelineTemplate := preload("res://scripts/renderers/pipeline_template.gd")
const TerrainBiomeDebug := preload("res://scripts/renderers/terrain_biome_debug.gd")
const TerrainBackdrop := preload("res://scripts/renderers/terrain_backdrop.gd")
const BORDER_SKIRT_SHADER := preload("res://scripts/renderers/terrain_border.gdshader")
const TERRAIN_COAL_ALBEDO_PATH := "res://assets/textures/general/coal/dark_rock_diff_2k.jpg"
const TERRAIN_GRAIN_ALBEDO_PATH := "res://assets/textures/general/grain/withered_grass_diff_2k.jpg"
const TERRAIN_PEAT_GROUND_PATH := "res://assets/textures/general/peat/forest_ground_06_peat_2k.png"
# The peat strip table's rows, one a field slot (`get_peat_field_overlay_strip_table`).
const PEAT_STRIP_ROWS := 256
const WorkAreaMask := preload("res://scripts/renderers/terrain_work_area_mask.gd")
const TERRAIN_ROCK_SLOPE_START := 0.15
const TERRAIN_ROCK_SLOPE_END := 0.34
const TERRAIN_RELIEF_START_M := 2.0
const TERRAIN_RELIEF_END_M := 16.0
const TERRAIN_SHORE_BLEND_STRENGTH := 0.15
const TERRAIN_SHORE_LOOKUP_RADIUS_TEXELS := 0.55
# The cliff test's thresholds and radii are mirrored in patch_masks.rs, whose baked cliff reach
# decides where the shader runs the test; change both together.
const CLIFF_SLOPE_START := 0.26
const CLIFF_SLOPE_END := 0.44
const CLIFF_RELIEF_START_M := 4.0
const CLIFF_RELIEF_END_M := 14.0
const CLIFF_SAMPLE_RADIUS_TEXELS := 2.25
const CLIFF_LATERAL_SMOOTHING_TEXELS := 1.2
const CLIFF_FACE_STRENGTH := 0.28
const CLIFF_EDGE_STRENGTH := 0.46
const CLIFF_CONTOUR_FADE := 0.78
const CLIFF_FACE_COLOR := Color(0.35, 0.35, 0.32)
const CLIFF_TOP_EDGE_COLOR := Color(0.27, 0.28, 0.22)
const CLIFF_TOE_EDGE_COLOR := Color(0.19, 0.20, 0.18)
const CONTOUR_MINOR_INTERVAL_M := 5.0
const CONTOUR_MAJOR_INTERVAL_M := 25.0
const CONTOUR_MINOR_THICKNESS := 0.95
const CONTOUR_MAJOR_THICKNESS := 1.25
const CONTOUR_MINOR_STRENGTH := 0.14
const CONTOUR_MAJOR_STRENGTH := 0.34
const CONTOUR_RELIEF_MINOR_BOOST_STRENGTH := 0.10
const CONTOUR_ZERO_ELEVATION_FADE_M := 0.75
const CONTOUR_FLAT_RELIEF_START_M := 0.10
const CONTOUR_FLAT_RELIEF_END_M := 1.25
const TERRAIN_BORDER_DEPTH_M := 120.0
const TERRAIN_BORDER_TOP_COLOR := Color(0.42, 0.40, 0.34)
const TERRAIN_BORDER_MID_COLOR := Color(0.33, 0.31, 0.27)
const TERRAIN_BORDER_DEEP_COLOR := Color(0.24, 0.22, 0.20)
const TERRAIN_BORDER_RIM_COLOR := Color(0.65, 0.63, 0.54)
const TERRAIN_BORDER_TOPSOIL_COLOR := Color(0.17, 0.15, 0.11)
const TERRAIN_BORDER_BOTTOM_COLOR := Color(0.18, 0.17, 0.15)
const TERRAIN_BORDER_BAND_INTERVAL_M := 12.0
const TERRAIN_BORDER_BAND_STRENGTH := 0.08
const TERRAIN_BORDER_STRATA_WARP_M := 3.5
const TERRAIN_BORDER_TOPSOIL_DEPTH_M := 3.0
const TERRAIN_BORDER_TOPSOIL_STRENGTH := 0.74
const TERRAIN_BORDER_NORMAL_STRENGTH := 0.09
const TERRAIN_BORDER_CONTOUR_MINOR_COLOR := Color(0.13, 0.19, 0.16)
const TERRAIN_BORDER_CONTOUR_MAJOR_COLOR := Color(0.10, 0.16, 0.14)
const TERRAIN_BORDER_CONTOUR_MINOR_STRENGTH := 0.14
const TERRAIN_BORDER_CONTOUR_MAJOR_STRENGTH := 0.28
const TERRAIN_DEBUG_LOG_INTERVAL_S := 0.5
const PATCH_EXTRA_CULL_MARGIN_M := 4096.0
const PATCH_CULL_PAD_M := 64.0
# The terrain's least resident half-side (the streaming core's `CULL_FAR_M`): the scene's distance
# fade reads it through get_visibility_cull_far_m.
const PATCH_RESIDENCY_CULL_FAR_M := 8000.0
const PATCH_RESOURCE_POOL_PREWARM_COUNT := 64
# The pool takes what a steady flight returns: the budget's releases (`TERRAIN-41` B1).
const PATCH_RESOURCE_POOL_MAX := 256
const PATCH_PAYLOAD_POLL_BUDGET_PER_FRAME := 64
const PATCH_WATER_TEXTURE_SYNC_BUDGET_PER_FRAME := 128
const PATCH_WATER_TEXTURE_SYNC_BUDGET_MS := 1.0
# A world load's preload (`TERRAIN-59`, the stream node's phases): none, the view's own patches
# first with the fill held, the fill. While it runs the payload poll takes up to what the layers
# request a frame (the stream node's PRELOAD_REQUESTS) and the water texture syncs run under a
# slice like the patch units' (the load shows nothing to keep smooth; the window stays responsive).
const PRELOAD_OFF := 0
const PRELOAD_VIEW := 1
const PRELOAD_FILL := 2
const PRELOAD_PAYLOAD_POLL_BUDGET := 256
const PRELOAD_WATER_TEXTURE_SYNC_BUDGET := 4096
const PRELOAD_WATER_TEXTURE_SYNC_BUDGET_MS := 25.0
# A dirty patch's stage (height and mask images, its land cover from the payload) as the install
# ledger predicts it, microseconds; the first of a frame always stages.
const DIRTY_STAGE_US := 300.0
# A handed-over land cover's upload (its image and texture) as the install ledger predicts it,
# microseconds (`RENDER-40`); the first of a frame always uploads.
const LAND_COVER_STAGE_US := 60.0
# Land covers taken from the land cover jobs a frame at most.
const LAND_COVER_POLL_BUDGET := 32
const FIELD_OVERLAY_TEXTURE_TILE_M := 12.0
const FIELD_OVERLAY_STRENGTH := 0.84
const FIELD_OVERLAY_GRAIN_TINT := Color(0.98, 1.02, 0.90, 1.0)
const FIELD_OVERLAY_GRAIN_BRIGHTNESS := 1.06
const FIELD_OVERLAY_GRAIN_MIX_STRENGTH := 0.38
const FIELD_OVERLAY_GRAIN_MACRO_STRENGTH := 0.12
const FIELD_OVERLAY_FALLBACK_COLOR := Color(0.86, 0.70, 0.34, 1.0)

@onready var simulation_node = $"../SimulationNode"
@onready var water_node = $"../Water"
# The streaming core (`RENDER-32-F`): the vegetation's residency in Rust is told of every resident
# patch, residency revision and surface commit as it happens, instead of asking each frame.
@onready var _stream: Node = get_node_or_null("../StreamNode")

## The map view drawn on the ground: 0 none, 1 smoke, 2 noise, 4 deposits.
var overlay_mode: int = 0:
	set(mode):
		if mode != overlay_mode:
			overlay_mode = mode
			overlay_mode_changed.emit(mode)
## Graded terrain tiles drawn as cells over the plain base-terrain patches.
var graded_tiles: TerrainGradedTiles = null
# The keys whose material parameters the graded cells copy may have changed since the last frame.
# (The graded tiles' resident patches are the streaming core's, handed to their book as the
# patches change, `RENDER-32-K` part 6; this script lends them each patch's node.)
var _graded_materials_changed: Dictionary = {}
var terrain_world_size: Vector2 = Vector2.ZERO
var terrain_cell_m: float = 1.0
var patch_cols: int = 0
var patch_rows: int = 0
var patch_interval_cells: int = 1
# The budget's extras (`TERRAIN-41` B1): bytes of spare textures the built patches hold, a
# running sum kept at every change, and the last totals reported to the stream node.
var _spare_bytes: int = 0
var _extras_sent := Vector2i(-1, -1)
# Baked relief and cliff-reach masks (patch_masks.rs), one array layer per patch slot. Every patch
# material shares a page: one texture per patch material instead added irregular 1-5 ms frames on
# Metal, although the shading work was the same.
const MASK_LAYERS_PER_PAGE := 1024
var _mask_pages: Array[Texture2DArray] = []
var _mask_layer_size := Vector2i.ZERO
var patch_span_m: float = 1.0
var overlay_texture: ImageTexture
# The world rectangle (min_x, min_z, width, height) the smoke or noise image lies over.
var overlay_world_bounds := Vector4.ZERO
var overlay_image: Image
# The drawn work areas (docs/terrain.md, "Cliffs, coal pits, retaining walls").
var coal_pit_mask := WorkAreaMask.new(&"get_coal_pit_overlay", Image.FORMAT_L8,
	&"coal_pit_texture", &"coal_pit_overlay_world_bounds")
var grain_field_mask := WorkAreaMask.new(&"get_agriculture_field_overlay", Image.FORMAT_L8,
	&"field_overlay_texture", &"field_overlay_world_bounds")
var peat_field_mask := WorkAreaMask.new(&"get_peat_field_overlay", Image.FORMAT_RG8,
	&"peat_field_texture", &"peat_field_world_bounds")
# The ground of the forest areas' bare compartments (`ECON-82`, terrain_felled.gdshaderinc).
var felled_ground_mask := WorkAreaMask.new(&"get_felled_ground", Image.FORMAT_RG8,
	&"felled_ground_texture", &"felled_ground_world_bounds")
# The peat fields' strip frames, a row a slot of their mask; null until a field is drawn.
var peat_strip_table: ImageTexture
var empty_water_texture: ImageTexture
# The backdrop's cell mesh and block materials (`TERRAIN-41` D2), handed to the StreamNode.
var _backdrop := TerrainBackdrop.new()
var grass_albedo_texture: Texture2D
var grass_height_texture: Texture2D
var coal_albedo_texture: Texture2D
var grain_albedo_texture: Texture2D
var peat_ground_texture: Texture2D
var patches: Dictionary = {}
var resident_patch_lookup: Dictionary = {}
var patch_payload_requested: Dictionary = {}
var patch_payload_requested_generation: Dictionary = {}
# Patch key -> [render step mm, reason] of a payload request Rust refused by contract: a bug,
# logged once and never asked again (a refusal retried every frame hid TERRAIN-07-D's render
# defect). Tests assert there is none (get_pending_render_work_counts()["refused"]).
var patch_payload_refused: Dictionary = {}
var patch_payload_ready: Dictionary = {}
var patch_payload_road_generation: int = -1
# Keys whose payload was requested for a prewarm build (a subset of patch_payload_requested): a
# settled view does not wait for them.
var _prewarm_requests: Dictionary = {}
# The perf channel's split of this frame's patch builds (_create_patch), microseconds: builds,
# total, resources, height texture, mesh and node, masks, material parameters, land cover.
var _build_us := PackedFloat64Array([0, 0, 0, 0, 0, 0, 0, 0, 0, 0])
var _build_perf := false
# The dirty-patch commit's parts while the perf channel is on (`RENDER-40`): its prepare (stage)
# and commit milliseconds and the patches it committed, since the last perf record.
var _commit_us := PackedFloat64Array([0, 0, 0])
# The dirty patches staged so far (`RENDER-40`, `RENDER-32-Q`): key -> stage, kept across frames
# while the key's payload and spare resources still hold it, so an edit's patches stage a few a
# frame inside the frame's install ledger and commit together.
var _dirty_stages := {}
var pending_terrain_ack_states: PackedInt64Array = PackedInt64Array()
var dirty_patch_payload_generations: Dictionary = {}
var patch_mesh_cache: Dictionary = {}
var patch_resource_pool: Array[Dictionary] = []
# Count of payload commits over all patches. See get_surface_commit_revision.
var _surface_commit_revision := 0
# Land cover epoch at which every built patch whose land cover was stale was last asked for, or
# -1 for none.
var _land_cover_clean_epoch := -1
# The biome map's edit generation the built patches' biome textures were last checked at
# (`VEG-53`), or -1 for none.
var _biome_clean_generation := -1
# Land covers asked of the land cover jobs (`RENDER-40`, built on the background pool): key ->
# true until handed over or cancelled, so a stale patch is asked once while its job is out.
var _land_cover_asked := {}
# Land covers handed over and not yet uploaded: key -> the bridge dictionary, current when it
# was handed over.
var _land_cover_landed := {}
# What a patch built without any land cover draws until its own lands: no coverage.
var _empty_land_cover := {}
# The perf channel's land cover counts since the last record: asked, handed over, frames a dirty
# commit waited for one, built patches drawing the empty one.
var _land_cover_perf := PackedInt64Array([0, 0, 0, 0])
# The perf channel's payload poll counts since the last record (`TERRAIN-41`): Rust's poll answers
# summed (completed jobs' payloads, retries, payloads emitted, stale), its ready queue and requests
# in flight before the last poll, and the payload workers' times (`worker_perf`, summed).
var _poll_perf := {}
# Patches whose water binding waits for a sync (`_queue_water_patch_texture_sync`): the drawn
# ones, which a settled view waits for and which go first, then the background's, built patches
# not drawn (a kept patch's binding follows its water patch's release or rebuild; `TERRAIN-41`).
# The lookup holds each queued key, true while its entry is in the drawn queue.
var water_texture_sync_queue: Array[Vector2i] = []
var water_texture_sync_background: Array[Vector2i] = []
var water_texture_sync_lookup: Dictionary = {}
var cached_overlay_mode: int = -1
var cached_overlay_day: int = -1
var cached_peat_day: int = -1
var border_loop_positions: PackedVector3Array = PackedVector3Array()
var border_revision: int = 0
var border_skirt_instance: MeshInstance3D
var border_bottom_cap_instance: MeshInstance3D
var border_skirt_material: ShaderMaterial
var border_bottom_cap_material: StandardMaterial3D
# Channel switches are read live so the debug console takes effect on the next frame.
var _terrain_debug_enabled: bool:
	get:
		return MetrumDebug.is_enabled("terrain")
var _road_debug_enabled: bool:
	get:
		return MetrumDebug.is_enabled("road")
var _terrain_debug_verbose: bool = false
# Visual debug residency modes, cached because residency and LOD selection read them per patch.
# The debug console changes them through `_on_visual_mode_changed`.
var _terrain_force_full_world: bool = false
var _terrain_force_lod1: bool = false
var _terrain_resource_pool_hit_count: int = 0
var _terrain_resource_pool_miss_count: int = 0
var _terrain_resource_pool_release_count: int = 0
var _terrain_resource_pool_prewarm_count: int = 0
var _terrain_debug_elapsed_s: float = 0.0
var _terrain_debug_frames: int = 0
var _terrain_debug_frame_ms_total: float = 0.0
var _terrain_debug_frame_ms_max: float = 0.0
var _terrain_debug_upload_ms_total: float = 0.0
var _terrain_debug_border_ms_total: float = 0.0
var _terrain_debug_water_sync_ms_total: float = 0.0
# Patch textures written since press, awaiting the release's payload generations.
var _game_brush_keys: Dictionary[Vector2i, bool] = {}
# A held stroke's live change (`TERRAIN-74`, terrain_stroke_change.gdshaderinc), drawn while any
# patch still draws its live heights: the patches that do, and the change's image and texture.
var _stroke_change_live: Dictionary[Vector2i, bool] = {}
var _stroke_change_image: Image
var _stroke_change_texture: Texture2DArray
var _stroke_change_shown := false
# The last strokes' changes, a texture layer and a column each: first sample XZ, spacing and the
# stroke's number, 0 for a free layer (`TERRAIN-105`).
var _stroke_change_strokes := NO_STROKES
## Moves whenever a patch's material, mesh or place may have changed, so that what copies them (grass.gd)
## reads them only then.
var material_revision := 0
## The last stroke's number, counted from 1.
var stroke_number := 0
var _stroke_held := false
var _stroke_released_ms := 0
## The world XZ a held stroke has changed; empty while none is held.
var held_stroke_rect := Rect2()
const STROKE_CHANGE := &"terrain_stroke_change"
const STROKE_CHANGE_GRID := &"terrain_stroke_change_grid"
const STROKE_CHANGE_STROKES := &"terrain_stroke_change_strokes"
const STROKE_CHANGE_LAYERS := 4
const NO_STROKES := Projection(Vector4.ZERO, Vector4.ZERO, Vector4.ZERO, Vector4.ZERO)
# Samples a side of a layer of the change's texture: 1 km at 2 m cells. It is installed once, with the world:
# giving a global another texture rebuilds every material that reads one and tells every instance
# drawn with them (150 ms of a stroke frame in a large forest, `TERRAIN-107`).
const STROKE_CHANGE_SIDE := 512
# How long after a release the floor's rebuilds are surely asked for.
const STROKE_SETTLE_MS := 1000
var _terrain_debug_patch_creates: int = 0
var _terrain_debug_patch_removes: int = 0
var _terrain_debug_patch_uploads: int = 0
var _terrain_debug_dirty_batches: int = 0
var _terrain_debug_dirty_patch_total: int = 0

# Per-world bake of the position-only ground noise that terrain.gdshader reads.
var _world_noise := TerrainWorldNoise.new()
var _biome_debug := TerrainBiomeDebug.new()

# The graded cells are the stream backend's `RenderingServer` instances, not nodes under this
# one: they follow its visibility here (`RENDER-32-K`).
func _notification(what: int) -> void:
	if what == NOTIFICATION_VISIBILITY_CHANGED and graded_tiles != null:
		graded_tiles.set_drawn(is_visible_in_tree())

func _ready() -> void:
	add_child(_world_noise)
	_install_stroke_change(STROKE_CHANGE_SIDE)
	var console := get_node_or_null("/root/DebugConsole")
	if console != null:
		console.visual_mode_changed.connect(_on_visual_mode_changed)
	rebuild_from_simulation_state()
	add_to_group("graphics_settings")

## Re-reads the player's Terrain memory after Options applies it: the stream node moves the built
## set to the new target through its units (fill and releases) under the install ledger.
func apply_graphics_settings() -> void:
	apply_terrain_memory()

## The base terrain's memory budget (`TERRAIN-41`): the player's Terrain memory, a target, unless
## METRUM_TERRAIN_BUDGET_MB names one (benchmarks and tests; 0 or less: every patch fits).
## Benchmark runs read the setting's default (Automatic), as they read every graphics default.
func apply_terrain_memory() -> void:
	var forced := OS.get_environment("METRUM_TERRAIN_BUDGET_MB")
	var budget_mb := float(forced) if not forced.is_empty() else GameSettings.get_terrain_memory_budget_mb()
	_stream.set_terrain_budget_mb(budget_mb)

func _exit_tree() -> void:
	if graded_tiles != null:
		if is_instance_valid(_stream):
			_stream.attach_graded_book(null)
		graded_tiles.dispose()
		graded_tiles = null

## The (mesh, material) templates the menu's pipeline prewarm puts into its world
## (`pipeline_prewarm.gd`, `RENDER-43`): a patch's PlaneMesh with the terrain shader and the
## graded tiles' own. The vertex format and the shader are what a pipeline depends on.
static func pipeline_prewarm_surfaces() -> Array:
	var material := ShaderMaterial.new()
	material.shader = TERRAIN_SHADER
	var pairs := [[PlaneMesh.new(), material]]
	pairs.append_array(TerrainGradedTiles.pipeline_prewarm_surfaces())
	return pairs

## The menu's pipeline prewarm template of the world's border skirt (`RENDER-43`): its shader on
## the skirt's vertex format (positions, normals, tangents, UVs).
static func pipeline_prewarm_border() -> Array:
	var format := Mesh.ARRAY_FORMAT_NORMAL | Mesh.ARRAY_FORMAT_TANGENT | Mesh.ARRAY_FORMAT_TEX_UV
	return [[PipelineTemplate.format_mesh(format), PipelineTemplate.bare(BORDER_SKIRT_SHADER)]]

func rebuild_from_simulation_state() -> void:
	terrain_world_size = simulation_node.get_terrain_world_size()
	_world_noise.bake(terrain_world_size)
	var patch_layout: Dictionary = simulation_node.get_terrain_patch_layout()
	patch_cols = int(patch_layout.get("patch_cols", 0))
	patch_rows = int(patch_layout.get("patch_rows", 0))
	patch_interval_cells = max(1, int(patch_layout.get("patch_interval_cells", 1)))
	_rebuild_mask_pages(int(patch_layout.get("patch_border_texels", 0)))
	terrain_cell_m = float(patch_layout.get("terrain_cell_m", 1.0))
	patch_span_m = terrain_cell_m * float(patch_interval_cells)
	_stream.set_terrain_patch_span(patch_span_m)
	_terrain_debug_verbose = MetrumDebug.startup_mode("terrain_verbose")
	_reset_terrain_debug_counters()
	_clear_patches()
	# The streaming core decides residency, levels of detail and prewarm from here on and calls
	# the stream_* units below (`RENDER-32-M`). The water renderer registers itself as it rebuilds
	# (`reset_water_patches`), after this.
	_stream.reset_terrain_patches(
		self, null, patch_cols, patch_rows, patch_interval_cells, terrain_cell_m, terrain_world_size
	)
	apply_terrain_memory()
	_push_debug_modes()
	_biome_debug.sync(simulation_node)
	if graded_tiles != null:
		_stream.attach_graded_book(null)
		graded_tiles.dispose()
		graded_tiles = null
	_prewarm_regular_terrain_mesh_variants()
	for mask: WorkAreaMask in [coal_pit_mask, grain_field_mask, peat_field_mask,
			felled_ground_mask]:
		mask.dirty = true
	_refresh_work_area_masks()
	_ensure_empty_water_texture()
	_ensure_grass_textures()
	_ensure_border_visuals()
	_backdrop.setup(_stream, get_world_3d().scenario, terrain_world_size, patch_cols, patch_rows,
		patch_interval_cells, terrain_cell_m, _configure_backdrop_material)
	# The backdrop's product and textures now, so the load's first frame shows ground everywhere.
	_stream.build_backdrop()
	_prewarm_terrain_patch_resource_pool()
	graded_tiles = TerrainGradedTiles.new()
	graded_tiles.setup(simulation_node, terrain_cell_m, terrain_world_size, patch_span_m)
	# The streaming core hands the terrain's resident entries to the graded book from here on.
	graded_tiles.attach_stream(_stream)
	mark_overlay_dirty()
	var current_day := int(simulation_node.get_current_day())
	_refresh_overlay_texture(current_day)
	_refresh_peat_day(current_day)
	_rebuild_border_skirt()
	_queue_all_water_patch_texture_syncs()
	_process_water_patch_texture_sync_queue(PATCH_WATER_TEXTURE_SYNC_BUDGET_PER_FRAME)
	if _terrain_debug_enabled:
		_terrain_debug_log(
			"renderer ready patch_grid=%dx%d patch_span=%.1fm chunk_span=%.1fm force_full_world=%s force_lod1=%s visual=%d"
			% [
				patch_cols,
				patch_rows,
				patch_span_m,
				float(patch_layout.get("chunk_span_m", 0.0)),
				str(_terrain_force_full_world),
				str(_terrain_force_lod1),
				MetrumDebug.visual_mode_index("terrain_visual"),
			]
		)

# The residency debug modes go to the streaming core: the square becomes the world, or every
# step 1; the next frame loads or drops patches through the frame budget and checks every
# resident patch's step.
func _push_debug_modes() -> void:
	_terrain_force_full_world = MetrumDebug.visual_mode_index("terrain_force_full_world") != 0
	_terrain_force_lod1 = MetrumDebug.visual_mode_index("terrain_force_lod1") != 0
	_stream.set_terrain_modes(_terrain_force_full_world, _terrain_force_lod1)

func _on_visual_mode_changed(mode: String) -> void:
	if mode == "terrain_visual":
		_biome_debug.sync(simulation_node)
		return
	if mode != "terrain_force_full_world" and mode != "terrain_force_lod1":
		return
	_push_debug_modes()
	if _terrain_debug_enabled:
		_terrain_debug_log(
			"residency debug force_full_world=%s force_lod1=%s"
			% [str(_terrain_force_full_world), str(_terrain_force_lod1)]
		)

func _process(delta: float) -> void:
	var frame_start_us := Time.get_ticks_usec()
	var perf_enabled := PerfDebug.is_enabled()
	_build_perf = perf_enabled
	var network_refresh_pending: bool = simulation_node.is_network_dirty()
	var payload_poll_start_us := Time.get_ticks_usec()
	var preloading: bool = _stream.is_terrain_preloading()
	var payload_poll_count := _poll_ready_terrain_patch_payloads(
		PRELOAD_PAYLOAD_POLL_BUDGET if preloading else PATCH_PAYLOAD_POLL_BUDGET_PER_FRAME)
	_report_extras()
	if not _land_cover_asked.is_empty():
		_poll_land_covers()
	var payload_poll_elapsed_ms := float(Time.get_ticks_usec() - payload_poll_start_us) / 1000.0
	network_refresh_pending = network_refresh_pending or simulation_node.is_network_dirty()
	var upload_elapsed_ms := 0.0
	var border_elapsed_ms := 0.0
	var water_sync_elapsed_ms := 0.0
	var water_sync_perf_stats := {}
	var dirty_patch_count := 0
	if not network_refresh_pending and simulation_node.is_terrain_dirty():
		var dirty_start_us := Time.get_ticks_usec()
		var dirty_pairs: PackedInt32Array = simulation_node.get_dirty_terrain_patches()
		dirty_patch_count = int(dirty_pairs.size() / 2)
		_terrain_debug_dirty_batches += 1
		_terrain_debug_dirty_patch_total += int(dirty_pairs.size() / 2)
		_try_commit_standalone_terrain_visual_update()
		upload_elapsed_ms = float(Time.get_ticks_usec() - dirty_start_us) / 1000.0
	var prune_start_us := Time.get_ticks_usec()
	if not simulation_node.is_terrain_dirty():
		_prune_patch_payload_cache()
	var prune_ms := float(Time.get_ticks_usec() - prune_start_us) / 1000.0

	if not network_refresh_pending and not simulation_node.is_terrain_dirty():
		_sync_land_cover()
	_sync_biome_edits()

	var water_sync_start_us := Time.get_ticks_usec()
	water_sync_perf_stats = _process_water_patch_texture_sync_queue(
		PRELOAD_WATER_TEXTURE_SYNC_BUDGET if preloading else PATCH_WATER_TEXTURE_SYNC_BUDGET_PER_FRAME,
		perf_enabled,
		PRELOAD_WATER_TEXTURE_SYNC_BUDGET_MS if preloading else PATCH_WATER_TEXTURE_SYNC_BUDGET_MS
	)
	water_sync_elapsed_ms = float(Time.get_ticks_usec() - water_sync_start_us) / 1000.0

	var current_day := int(simulation_node.get_current_day())
	_refresh_overlay_texture(current_day)
	_refresh_peat_day(current_day)
	_refresh_work_area_masks()

	if graded_tiles != null:
		_process_graded_tiles()

	if _terrain_debug_enabled:
		var frame_elapsed_ms := float(Time.get_ticks_usec() - frame_start_us) / 1000.0
		_record_terrain_debug_frame(
			delta,
			frame_elapsed_ms,
			upload_elapsed_ms,
			border_elapsed_ms,
			water_sync_elapsed_ms
		)

	if perf_enabled:
		var perf_details := {
			"resource_pool_hit_count": float(_terrain_resource_pool_hit_count),
			"resource_pool_miss_count": float(_terrain_resource_pool_miss_count),
			"resource_pool_release_count": float(_terrain_resource_pool_release_count),
			"resource_pool_prewarm_count": float(_terrain_resource_pool_prewarm_count),
			"resource_pool_size": float(patch_resource_pool.size()),
			"payload_poll": payload_poll_elapsed_ms,
			"payload_poll_count": float(payload_poll_count),
			"payload_requested_count": float(patch_payload_requested.size()),
			"payload_ready_count": float(patch_payload_ready.size()),
			"upload": upload_elapsed_ms,
			# The upload's parts (`RENDER-40`): dirty patches asked, the commit's prepare and
			# commit, and the patches committed.
			"upload_dirty_patches": dirty_patch_count,
			"upload_prepare_ms": _commit_us[0] / 1000.0, "upload_commit_ms": _commit_us[1] / 1000.0,
			"upload_committed_patches": int(_commit_us[2]),
			# The land cover jobs (`RENDER-40`): asked, handed over, frames the dirty commit
			# waited for one, patches built drawing none yet, and asked now.
			"land_cover_asked": _land_cover_perf[0], "land_cover_landed": _land_cover_perf[1],
			"land_cover_commit_waits": _land_cover_perf[2], "land_cover_built_empty": _land_cover_perf[3],
			"land_cover_out": _land_cover_asked.size(),
			"border": border_elapsed_ms,
			"water_sync": water_sync_elapsed_ms,
			# `TERRAIN-41`: the held and requested payloads' prune, and the built patches (resident
			# or hidden: a patch that left keeps its node and textures).
			"payload_prune": prune_ms,
			"patches_built": patches.size(),
		}
		perf_details.merge(_poll_perf)
		_poll_perf.clear()
		# The patch builds the streaming core ran since the last record (its units run after
		# this script's frame).
		var build_names := ["build_count", "build_ms", "build_resources_ms", "build_height_ms",
			"build_node_ms", "build_masks_ms", "build_params_ms", "build_land_cover_ms",
			"build_land_cover_query_ms", "build_land_cover_prepared"]
		for part in build_names.size():
			var counted := part == 0 or part == 9
			perf_details[build_names[part]] = _build_us[part] if counted else _build_us[part] / 1000.0
			_build_us[part] = 0.0
		for key_variant in water_sync_perf_stats.keys():
			var perf_key := str(key_variant)
			perf_details[perf_key] = water_sync_perf_stats[key_variant]
		# The frame's own time ends here: the diagnostic count below walks every cell set.
		var elapsed_ms := float(Time.get_ticks_usec() - frame_start_us) / 1000.0
		if graded_tiles != null:
			var graded_parts: Dictionary = graded_tiles.frame_parts()
			graded_tiles.count_submitted_cells(graded_parts)
			for part: String in graded_parts.keys():
				perf_details["graded_" + part] = float(graded_parts[part])
		PerfDebug.record("terrain", elapsed_ms, perf_details)
		_commit_us.fill(0.0)
		_land_cover_perf.fill(0)
		_reset_terrain_resource_pool_perf_counters()

# The graded tile renderer's frame, with the camera's height above the ground under it, from which
# the tiles' levels take their distance (its resident patches are the streaming core's).
func _process_graded_tiles() -> void:
	var camera := get_viewport().get_camera_3d()
	if camera == null:
		return
	var eye := camera.global_position
	# The view's frustum: an unready patch in it counts against the residency margin (T53 (a)).
	graded_tiles.view_planes = camera.get_frustum()
	eye.y -= float(simulation_node.get_world_surface_height(Vector2(eye.x, eye.z)))
	graded_tiles.residency_settling = has_pending_render_work(false)
	graded_tiles.process(eye, _graded_materials_changed)
	_graded_materials_changed.clear()

# A material parameter of patch `key` the graded cells or the grass copy may have changed (`key` null
# for a patch dictionary without one: nothing to sync).
func _graded_material_changed(key: Variant) -> void:
	material_revision += 1
	if graded_tiles != null and key is Vector2i:
		_graded_materials_changed[key] = true

# A built patch's material took new values of `names` (a land cover, a water map): its render
# clients (the water reflection's copy) follow. A patch record without a key (a test's) has none.
func _patch_parameters_changed(patch: Dictionary, names: Array[StringName]) -> void:
	var key: Variant = patch.get("key")
	if key is Vector2i:
		patch_parameters_changed.emit(key, names)

# Lends the graded tiles patch `key`'s node, material and culling box after its residency,
# payload or LOD step changed; a patch that is not resident or has no payload lends none.
func _graded_patch_changed(key: Vector2i) -> void:
	material_revision += 1
	if graded_tiles == null:
		return
	var patch: Dictionary = patches.get(key, {})
	var data: Dictionary = patch.get("last_patch_data", {}) as Dictionary
	if not resident_patch_lookup.has(key) or patch.is_empty() or data.is_empty():
		graded_tiles.set_patch_node(key, null, null, AABB())
		return
	var size := Vector2(float(data["world_size_x"]), float(data["world_size_z"]))
	graded_tiles.set_patch_node(key, patch["node"], patch["material"], patch_cull_aabb(size))

func get_resident_patch_keys() -> Array[Vector2i]:
	var keys: Array[Vector2i] = []
	for key_variant in resident_patch_lookup.keys():
		var key: Vector2i = key_variant
		keys.append(key)
	return keys

# The generation the patch's payload now carries (get_patch_surface_generation), -1 once gone.
func _push_surface_generation(key: Vector2i) -> void:
	_stream.set_terrain_surface_generation(key, get_patch_surface_generation(key))

## The script's queues and the streaming core's patch counts (`terrain_missing`,
## `terrain_leaving`, `terrain_lod_queue`, `terrain_resident` and the water's).
func get_pending_render_work_counts() -> Dictionary:
	var counts := {
		"payload_requested": patch_payload_requested.size(),
		"prewarm_requested": _prewarm_requests.size(),
		"payload_ready": patch_payload_ready.size(),
		"pending_ack": int(pending_terrain_ack_states.size() / 3),
		"water_texture_sync": water_texture_sync_queue.size(),
		"water_texture_sync_background": water_texture_sync_background.size(),
		"refused": patch_payload_refused.size(),
		"land_cover_asked": _land_cover_asked.size(),
		"land_cover_landed": _land_cover_landed.size(),
	}
	counts.merge(_stream.get_terrain_patch_counts())
	return counts

func get_blocked_dirty_patch_failures() -> Array[Dictionary]:
	return []

func has_blocked_dirty_patch_failure() -> bool:
	return false

## Payloads requested (prewarm's only with the background cache), an acknowledgement or a drawn
## patch's water texture sync waiting, land covers asked or handed over and not uploaded, or the
## streaming core's patches missing, leaving or queued for a level check; with the background
## cache also payloads held for a later build and the syncs of patches not drawn.
func has_pending_render_work(include_background_cache: bool = true) -> bool:
	return (
		patch_payload_requested.size() > _prewarm_requests.size()
		or not _land_cover_asked.is_empty()
		or not _land_cover_landed.is_empty()
		or not pending_terrain_ack_states.is_empty()
		or not water_texture_sync_queue.is_empty()
		or _stream.has_terrain_pending_work()
		or (
			include_background_cache
			and (not patch_payload_ready.is_empty() or not _prewarm_requests.is_empty()
				or not water_texture_sync_background.is_empty())
		)
	)

## Whether the renderer has settled: no pending patch work (has_pending_render_work without the
## background cache: what the view draws is in step; the memory budget's fill and its releases
## beyond the view are not waited for, `TERRAIN-41`) and no graded tile work (requests, lists,
## counts, deferred results, an edit batch, cell set builds, a resident patch drawing nothing). A
## capture of what the player sees waits for it. A world load hands the game over earlier, once
## the patches near the camera draw (unready_patches_near_camera, input_manager.gd); until then a
## patch whose graded cells are not ready draws nothing (T53 (a)). O(1).
func is_render_settled() -> bool:
	return not has_pending_render_work(false) and (graded_tiles == null or not graded_tiles.has_pending_work())

## The world's patches within `radius_m` of the camera's ground point that do not yet draw what
## they draw once settled (graded_tiles.unready_near; none before a world is set up, as
## is_render_settled). O(patches within the radius).
func unready_patches_near_camera(radius_m: float) -> int:
	var camera := get_viewport().get_camera_3d()
	if camera == null or graded_tiles == null:
		return 0
	return graded_tiles.unready_near(Vector2(camera.global_position.x, camera.global_position.z), radius_m)

## While a world load waits for is_render_settled() (the load flow holds the game), the graded
## renderer's work and the streaming core's patch units take the whole frame instead of the
## streaming budget's spare time; the frame time does not matter then. The load flow turns it off
## as it hands the game over.
func set_load_settling(settling: bool) -> void:
	_stream.set_terrain_load_settling(settling)
	if graded_tiles != null:
		graded_tiles.unbudgeted = settling

## Asks for the preload of the base terrain within the terrain memory target before the load
## hands the game over (`TERRAIN-59`, a player's load): called after set_load_settling(true);
## the hold's end (set_load_settling(false)) ends it.
func begin_load_preload() -> void:
	_stream.set_terrain_preload(PRELOAD_VIEW)

## The load's preload (`TERRAIN-59`), once a frame while the load holds the game: the stream
## node's status (`phase`, `built`, `left`, `done`; empty when no preload runs) and `pending`,
## whether gameplay must still wait (the fill or the view has work, the backdrop is not ready, or
## a kept patch's water texture sync waits). It moves the preload from its view phase to the fill
## once the view's own patches, their water meshes and syncs are in step, so the places the fill
## follows are counted from the drawn patches' final extras. O(keep rectangle).
func advance_preload() -> Dictionary:
	if not _stream.is_terrain_preloading():
		return {}
	var status: Dictionary = _stream.get_terrain_preload()
	# `in_step`: a frame has set the wanted square (before the load's first frame nothing is
	# pending yet) and no patch unit waits; the scripts' own queues then (the water's meshes).
	if int(status["phase"]) == PRELOAD_VIEW and bool(status["in_step"]) and not has_pending_render_work(false) \
			and (water_node == null or not water_node.has_pending_render_work(false)):
		_stream.set_terrain_preload(PRELOAD_FILL)
	status["pending"] = not bool(status["done"]) or not water_texture_sync_background.is_empty()
	return status

func get_visibility_cull_far_m(camera: Camera3D) -> float:
	if camera == null:
		return 0.0
	return minf(camera.far, _terrain_patch_cull_far_m(camera))

func get_render_patch_span_m() -> float:
	return patch_span_m

## The patch key under a world point, counted from the world's low corner as Rust counts it.
func patch_key_at(world_xz: Vector2) -> Vector2i:
	var from_edge := world_xz + terrain_world_size * 0.5
	return Vector2i(floori(from_edge.x / patch_span_m), floori(from_edge.y / patch_span_m))

## How patch `key` draws its ungraded ground, for ground cover standing on it (understory_floor.gd):
## `step`, the drawn cell in source samples; `cells`, true when its graded cells draw it (each
## source cell split on its (0, 0)-(1, 1) diagonal) rather than its PlaneMesh (split on (1, 0)-(0, 1));
## `graded`, the tiles (Vector2i, TILE_M from the world edge) its graded levels draw instead, where
## the graded ground query is the drawn ground. A patch not resident answers its finest PlaneMesh.
func drawn_ground(key: Vector2i) -> Dictionary:
	var patch: Dictionary = patches.get(key, {})
	var cells: Dictionary = graded_tiles.drawn_cells(key) if graded_tiles != null else {}
	if not cells.is_empty():
		return {"step": int(cells["step"]), "cells": true, "graded": cells["tiles"]}
	return {"step": int(patch.get("lod_step", 1)), "cells": false, "graded": []}

## Advances whenever any patch commits a payload, so a consumer of get_patch_surface_generation
## can skip its per-patch comparison while this is unchanged. Never reset: an old value can
## only cause one redundant comparison, never a missed one.
func get_surface_commit_revision() -> int:
	return _surface_commit_revision

func get_patch_surface_generation(key: Vector2i) -> int:
	# The generation stamped on the payload this patch last committed. It advances only
	# when a road/terrain edit dirties this patch, so consumers can detect a stale
	# derived product per patch instead of rebuilding every patch on any edit.
	if not patches.has(key):
		return -1
	var last_patch_data: Variant = patches[key].get("last_patch_data", null)
	if not (last_patch_data is Dictionary):
		return -1
	return int((last_patch_data as Dictionary).get("surface_generation", -1))

func get_patch_height_texture(key: Vector2i) -> Texture2D:
	if not patches.has(key):
		return null
	return patches[key].get("live_brush_texture", patches[key]["height_texture"])

func get_border_loop_positions() -> PackedVector3Array:
	return border_loop_positions

func get_border_revision() -> int:
	return border_revision

func refresh_water_patch_bindings() -> void:
	_queue_all_water_patch_texture_syncs()

func refresh_water_patch_binding(key: Vector2i) -> void:
	_queue_water_patch_texture_sync(key)

func update_terrain_visuals() -> bool:
	var prepared := prepare_terrain_visual_update()
	if prepared.is_empty():
		return false
	return commit_prepared_terrain_visual_update(prepared)

func _try_commit_standalone_terrain_visual_update() -> bool:
	if simulation_node.is_network_dirty():
		return false
	var network_generation := _terrain_network_render_generation()
	var prepare_start_us := Time.get_ticks_usec() if _build_perf else 0
	var prepared := _prepare_staged_terrain_visual_update()
	if _build_perf:
		_commit_us[0] += Time.get_ticks_usec() - prepare_start_us
	if prepared.is_empty():
		return false
	# A network edit may arrive while detached resources are being built. Leave those resources
	# inactive so NetworkRenderer can publish the new terrain/road generation as one pair.
	if (
		simulation_node.is_network_dirty()
		or _terrain_network_render_generation() != network_generation
	):
		return false
	# The commit is the batch's atomic unit: accounted in the ledger, never split.
	var commit_start_us := Time.get_ticks_usec()
	var committed := commit_prepared_terrain_visual_update(prepared)
	var commit_us := Time.get_ticks_usec() - commit_start_us
	if committed:
		_dirty_stages.clear()
	if _stream != null:
		_stream.charge_install(0, float(commit_us))
	if _build_perf:
		_commit_us[1] += commit_us
		_commit_us[2] += (prepared["dirty_keys"] as Array).size() if committed else 0
	return committed

# `prepare_terrain_visual_update` for the standalone commit (`RENDER-40`): the dirty patches
# stage a patch a unit while the frame's install ledger has room (the first of a frame always),
# the staged ones kept across frames; ready only once every dirty patch is staged.
func _prepare_staged_terrain_visual_update() -> Dictionary:
	if not _retry_pending_terrain_ack():
		return {}
	var dirty_states: PackedInt64Array = simulation_node.get_dirty_terrain_patch_payload_states()
	var dirty_keys := _dirty_patch_payload_keys_from_states(dirty_states)
	if dirty_keys.is_empty():
		_dirty_stages.clear()
		if simulation_node.is_terrain_dirty():
			return {}
		return {
			"dirty_states": dirty_states,
			"dirty_keys": dirty_keys,
			"patch_stages": {},
			"border_stage": _stage_terrain_border_update(),
		}
	if not _dirty_patch_payloads_ready_for_atomic_upload(dirty_keys):
		return {}
	if not _dirty_patch_payloads_renderable_for_atomic_upload(dirty_keys):
		return {}
	var stages := {}
	var staged_this_frame := 0
	var complete := true
	for key in dirty_keys:
		if not patches.has(key):
			continue
		var patch_data: Dictionary = patch_payload_ready[key] as Dictionary
		var stage: Dictionary = _dirty_stages.get(key, {})
		# A kept stage holds while its payload is the one ready and no other commit took the
		# patch's spare resources since.
		if (
			stage.is_empty()
			or not is_same(stage["patch_data"], patch_data)
			or not is_same(stage["height_texture"], (patches[key] as Dictionary).get("spare_height_texture"))
		):
			if staged_this_frame > 0 and _stream != null and _stream.get_install_room_us() < DIRTY_STAGE_US:
				complete = false
				continue
			var start_us := Time.get_ticks_usec()
			stage = _stage_terrain_patch_update(
				key,
				patch_data,
				int(dirty_patch_payload_generations.get(key, -1)),
				_terrain_patch_payload_render_step_mm(key)
			)
			if _stream != null:
				_stream.charge_install(0, float(Time.get_ticks_usec() - start_us))
			if stage.is_empty():
				_dirty_stages.clear()
				return {}
			staged_this_frame += 1
		# The land cover alone is staged again when it is missing or went stale since (a 3x3
		# revision moved): the batch waits for the land cover jobs' current one (`RENDER-40`),
		# the rest of the stage kept.
		if not _land_cover_current(key, stage["land_cover"]):
			stage["land_cover"] = _stage_patch_land_cover(
				key, patches[key], false, patch_data.get("land_cover", {}) as Dictionary
			)
			if (stage["land_cover"] as Dictionary).is_empty():
				complete = false
		stages[key] = stage
	_dirty_stages = stages
	if not complete and _build_perf:
		_land_cover_perf[2] += 1
	if not complete:
		return {}
	var border_stage: Dictionary = {}
	if _dirty_patch_keys_touch_border(dirty_keys):
		border_stage = _stage_dirty_border_update()
		if not border_stage.is_empty() and not bool(border_stage.get("valid", false)):
			return {}
	return {
		"dirty_states": dirty_states,
		"dirty_keys": dirty_keys,
		"patch_stages": stages,
		"border_stage": border_stage,
	}

func _terrain_network_render_generation() -> int:
	if simulation_node.has_method("get_network_render_generation"):
		return int(simulation_node.get_network_render_generation())
	return int(simulation_node.get_road_tool_surface_generation())

func prepare_terrain_visual_update(poll_ready: bool = true) -> Dictionary:
	if not _retry_pending_terrain_ack():
		return {}
	var dirty_states: PackedInt64Array = simulation_node.get_dirty_terrain_patch_payload_states()
	var dirty_keys := _dirty_patch_payload_keys_from_states(dirty_states)
	if dirty_keys.is_empty():
		if simulation_node.is_terrain_dirty():
			return {}
		return {
			"dirty_states": dirty_states,
			"dirty_keys": dirty_keys,
			"patch_stages": {},
			"border_stage": _stage_terrain_border_update(),
		}

	if poll_ready:
		_poll_ready_terrain_patch_payloads(PATCH_PAYLOAD_POLL_BUDGET_PER_FRAME)
	if not _dirty_patch_payloads_ready_for_atomic_upload(dirty_keys):
		return {}
	if not _dirty_patch_payloads_renderable_for_atomic_upload(dirty_keys):
		return {}
	var staged_result := _stage_dirty_patch_payloads_for_atomic_commit(dirty_keys)
	if not bool(staged_result.get("valid", false)):
		return {}
	var border_stage: Dictionary = {}
	if _dirty_patch_keys_touch_border(dirty_keys):
		border_stage = _stage_dirty_border_update()
		if not border_stage.is_empty() and not bool(border_stage.get("valid", false)):
			return {}
	return {
		"dirty_states": dirty_states,
		"dirty_keys": dirty_keys,
		"patch_stages": staged_result["stages"],
		"border_stage": border_stage,
	}

func commit_prepared_terrain_visual_update(prepared: Dictionary) -> bool:
	if (
		not prepared.has("dirty_states")
		or not prepared.has("dirty_keys")
		or not prepared.has("patch_stages")
		or not prepared.has("border_stage")
	):
		return false
	var dirty_states: PackedInt64Array = prepared["dirty_states"] as PackedInt64Array
	var dirty_keys: Array = prepared["dirty_keys"] as Array
	var patch_stages: Dictionary = prepared["patch_stages"] as Dictionary
	var border_stage: Dictionary = prepared["border_stage"] as Dictionary
	# Verify every detached stage still targets the same resident node before the first scene swap.
	for key in dirty_keys:
		if patches.has(key) and (
			not patch_stages.has(key)
			or typeof(patch_stages[key]) != TYPE_DICTIONARY
			or not _terrain_patch_stage_matches_target(key, patch_stages[key] as Dictionary)
		):
			return false
	if not border_stage.is_empty() and not bool(border_stage.get("valid", false)):
		return false
	for key in dirty_keys:
		if not patches.has(key):
			continue
		patch_payload_ready.erase(key)
		patch_payload_requested.erase(key)
		patch_payload_requested_generation.erase(key)
		_commit_staged_patch_data(key, patch_stages[key] as Dictionary)
		_queue_water_patch_texture_sync(key)
	if not border_stage.is_empty():
		_commit_terrain_border_stage(border_stage)
	# Scene resources now represent this complete terrain batch. A failed exact acknowledgement
	# means a newer patch generation arrived; it remains dirty without invalidating this visual pair.
	_acknowledge_terrain_batch(dirty_states)
	return true

func _terrain_patch_cull_far_m(camera: Camera3D) -> float:
	var camera_height := absf(camera.global_position.y)
	var height_scaled_far := camera_height * 4.0
	return maxf(PATCH_RESIDENCY_CULL_FAR_M, height_scaled_far)

func _create_patch(key: Vector2i, initial_lod_step: int, allow_async: bool = true) -> void:
	_graded_material_changed(key)
	if patches.has(key):
		return
	var patch_data: Dictionary = _terrain_patch_data_for_key(key, false, allow_async)
	if patch_data.is_empty():
		return
	var build_start_us := Time.get_ticks_usec() if _build_perf else 0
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
	var patch_resources: Dictionary = _acquire_terrain_patch_resources()
	var resources_us := Time.get_ticks_usec() if _build_perf else 0
	var height_image: Image = patch_resources["height_image"] as Image
	var height_texture: ImageTexture = _upload_terrain_patch_height_texture(
		patch_resources,
		texture_width,
		texture_height,
		_terrain_patch_height_bytes(patch_data)
	)
	var height_us := Time.get_ticks_usec() if _build_perf else 0
	var patch_mesh: Mesh
	var sample_step_m := world_size_x / float(max(1, sample_width - 1))
	var initial_subdivision_factor := _mesh_subdivision_factor_for_patch(key, sample_step_m)
	patch_mesh = _terrain_patch_mesh_from_data(patch_data, initial_lod_step, initial_subdivision_factor)

	var patch_node: MeshInstance3D = patch_resources["node"] as MeshInstance3D
	patch_node.name = "TerrainPatch_%d_%d" % [key.x, key.y]
	# The heightmap moves vertices in the shader, so the mesh bounds do not hold the surface.
	# A margin on every axis kept patches 4 km behind the camera drawn; only height is unknown.
	patch_node.extra_cull_margin = 0.0
	patch_node.custom_aabb = patch_cull_aabb(Vector2(world_size_x, world_size_z))
	patch_node.mesh = patch_mesh
	patch_node.visible = false
	patch_node.position = Vector3(
		world_origin_x + world_size_x * 0.5,
		0.0,
		world_origin_z + world_size_z * 0.5
	)
	var material: ShaderMaterial = patch_resources["material"] as ShaderMaterial
	material.shader = TERRAIN_SHADER
	material.set_shader_parameter("heightmap", height_texture)
	material.set_shader_parameter("terrain_brush_live_height", false)
	var node_us := Time.get_ticks_usec() if _build_perf else 0
	_apply_patch_masks(key, material, _terrain_patch_mask_image(patch_data), texture_width, texture_height)
	var masks_us := Time.get_ticks_usec() if _build_perf else 0
	_bind_overlay(material)
	_bind_work_areas(material)
	material.set_shader_parameter("watermap", empty_water_texture)
	material.set_shader_parameter("terrain_grass_albedo", grass_albedo_texture)
	material.set_shader_parameter("terrain_grass_height", grass_height_texture)
	material.set_shader_parameter("terrain_coal_albedo", coal_albedo_texture)
	material.set_shader_parameter("terrain_grain_albedo", grain_albedo_texture)
	material.set_shader_parameter("peat_ground_texture", peat_ground_texture)
	material.set_shader_parameter("world_size", terrain_world_size)
	material.set_shader_parameter("terrain_debug_patch_key", Vector2(key.x, key.y))
	material.set_shader_parameter("terrain_debug_lod_step", float(initial_lod_step))
	material.set_shader_parameter(
		"scene_shadow_max_distance_m", SceneLightingConfig.shadow_max_distance_m()
	)
	material.set_shader_parameter(
		"scene_shadow_split_distances_m",
		SceneLightingConfig.shadow_split_distances()
	)
	SceneLightingConfig.apply_canopy_floor_shading(material)
	material.set_shader_parameter("heightmap_texture_size", Vector2(texture_width, texture_height))
	material.set_shader_parameter("inner_sample_offset_texels", Vector2(inner_offset_x, inner_offset_z))
	material.set_shader_parameter("inner_sample_size_texels", Vector2(sample_width, sample_height))
	material.set_shader_parameter("watermap_texture_size", Vector2(2, 2))
	material.set_shader_parameter("watermap_inner_sample_offset_texels", Vector2.ZERO)
	material.set_shader_parameter("watermap_inner_sample_size_texels", Vector2(2, 2))
	material.set_shader_parameter("patch_world_size_m", Vector2(world_size_x, world_size_z))
	material.set_shader_parameter("terrain_cell_m", terrain_cell_m)
	patch_node.material_override = material
	_ensure_patch_node_parent(patch_node)
	_terrain_debug_patch_creates += 1

	patches[key] = {
		"key": key,
		"node": patch_node,
		"material": material,
		"height_image": height_image,
		"height_texture": height_texture,
		"spare_height_image": patch_resources.get("spare_height_image", null),
		"spare_height_texture": patch_resources.get("spare_height_texture", null),
		"spare_height_texture_width": int(
			patch_resources.get("spare_height_texture_width", 0)
		),
		"spare_height_texture_height": int(
			patch_resources.get("spare_height_texture_height", 0)
		),
		"water_texture": empty_water_texture,
		"water_texture_width": 2,
		"water_texture_height": 2,
		"water_inner_offset_x": 0,
		"water_inner_offset_z": 0,
		"water_sample_width": 2,
		"water_sample_height": 2,
		"water_depth_nonzero_count": 0,
		"water_world_origin_x": world_origin_x,
		"water_world_origin_z": world_origin_z,
		"water_world_size_x": world_size_x,
		"water_world_size_z": world_size_z,
		"sample_width": sample_width,
		"sample_height": sample_height,
		"texture_width": texture_width,
		"texture_height": texture_height,
		"world_size_x": world_size_x,
		"world_size_z": world_size_z,
		"sample_step_m": sample_step_m,
		"lod_step": initial_lod_step,
		"subdivision_factor": initial_subdivision_factor,
		"last_patch_data": _payload_metadata(patch_data),
	}
	_surface_commit_revision += 1

	var params_us := Time.get_ticks_usec() if _build_perf else 0
	patches[key]["land_cover"] = patch_resources.get("land_cover", {})
	patches[key]["spare_land_cover"] = patch_resources.get("spare_land_cover", {})
	_commit_patch_land_cover(
		patches[key],
		_stage_patch_land_cover(key, patches[key], true, patch_data.get("land_cover", {}) as Dictionary)
	)
	_commit_patch_biome(key, patches[key])
	# A build draws its payload's land cover even when a revision moved since; the current one
	# is asked for here, as the epoch's walk may have passed before the build (`RENDER-40`).
	if not _land_cover_current(key, patches[key]["land_cover"]):
		_request_land_cover(key)
	if _build_perf:
		var end_us := Time.get_ticks_usec()
		var marks := [build_start_us, resources_us, height_us, node_us, masks_us, params_us, end_us]
		_build_us[0] += 1.0
		_build_us[1] += float(end_us - build_start_us)
		for part in 6:
			_build_us[part + 2] += float(marks[part + 1] - marks[part])

func _upload_patch(key: Vector2i, allow_async: bool = false) -> bool:
	if not patches.has(key):
		return false
	var total_start_us := Time.get_ticks_usec()
	var fetch_start_us := Time.get_ticks_usec()
	var patch_data: Dictionary = _terrain_patch_data_for_key(key, false, allow_async)
	var fetch_ms := float(Time.get_ticks_usec() - fetch_start_us) / 1000.0
	if patch_data.is_empty():
		if allow_async:
			return false
		_remove_patch(key)
		if _road_debug_enabled:
			MetrumDebug.log(
				"road",
				"terrain_upload key=(%d,%d) missing_patch_data=true fetch_ms=%.3f total_ms=%.3f"
				% [
					key.x,
					key.y,
					fetch_ms,
					float(Time.get_ticks_usec() - total_start_us) / 1000.0,
				]
			)
		return false
	var stage := _stage_terrain_patch_update(
		key,
		patch_data,
		int(patch_data.get("surface_generation", -1)),
		_terrain_patch_payload_render_step_mm(key)
	)
	if stage.is_empty():
		return false
	_commit_staged_patch_data(key, stage, total_start_us, fetch_ms)
	return true

## Updates only resident height textures touched by the current frame's gameplay stroke.
## The normal payload commit installs masks, mesh and land cover together on release.
func apply_game_terrain_heights(updates: Array) -> void:
	for update: Dictionary in updates:
		var key: Vector2i = update["key"]
		if not patches.has(key):
			continue
		var patch: Dictionary = patches[key]
		var size: Vector2i = update["size"]
		# Update the installed texture in place. Grass and terrain can both reuse it.
		var height_image: Image = patch.get("live_brush_image", patch["height_image"])
		var height_texture := get_patch_height_texture(key) as ImageTexture
		if height_texture == null or Vector2i(height_texture.get_width(), height_texture.get_height()) != size:
			continue
		var first := not patch.has("live_brush_generation")
		_game_brush_keys[key] = true
		_stroke_change_live[key] = true
		patch["live_brush_generation"] = -1
		height_image.set_data(size.x, size.y, false, Image.FORMAT_RF, update["bytes"])
		height_texture.update(height_image)
		# Uploaded: the patch keeps no height samples (`TERRAIN-41` B2).
		trim_upload_image(height_image, Image.FORMAT_RF)
		if first:
			(patch["material"] as ShaderMaterial).set_shader_parameter("terrain_brush_live_height", true)
			_graded_material_changed(key)
			# The water reflection's copy follows the switch (`RENDER-75`).
			_patch_parameters_changed(patch, LIVE_HEIGHT_PARAMETERS)

## Installs a held stroke's live change (`game_terrain_stroke_frame`'s "change": the first
## sample's world XZ, the spacing, the size and the R32F rows), which the graded pads, the
## vegetation, the parked cars and the bay paint read until the last live patch commits, or,
## when no patch draws the live heights, until the release (`TERRAIN-81`).
## The rows go into one corner of the stroke's layer, zeros around them. O(a layer's texels): one
## upload.
func apply_game_terrain_change(change: Dictionary) -> void:
	var size: Vector2i = change["size"]
	var side := _stroke_change_image.get_width()
	if not _stroke_held:
		_stroke_held = true
		stroke_number += 1
	var layer := stroke_number % STROKE_CHANGE_LAYERS
	if maxi(size.x, size.y) > side:
		_install_stroke_change(nearest_po2(maxi(size.x, size.y)))
	else:
		_stroke_change_image.fill(Color(0.0, 0.0, 0.0))
	_stroke_change_image.blit_rect(
		Image.create_from_data(size.x, size.y, false, Image.FORMAT_RF, change["bytes"]),
		Rect2i(Vector2i.ZERO, size), Vector2i.ZERO)
	_stroke_change_texture.update_layer(_stroke_change_image, layer)
	var origin: Vector2 = change["origin"]
	var cell_m := float(change["cell_m"])
	RenderingServer.global_shader_parameter_set(STROKE_CHANGE_GRID,
		Vector4(origin.x, origin.y, cell_m, layer + 1.0))
	_stroke_change_strokes[layer] = Vector4(origin.x, origin.y, cell_m, stroke_number)
	RenderingServer.global_shader_parameter_set(STROKE_CHANGE_STROKES, _stroke_change_strokes)
	held_stroke_rect = Rect2(origin, Vector2(size - Vector2i.ONE) * cell_m)
	_stroke_change_shown = true

## The strokes released so far: ground read now has them, and none of one still held outside
## held_stroke_rect.
func released_strokes() -> int:
	return stroke_number - int(_stroke_held)

## Lets the released strokes' changes go, once every floor draw stands on ground that has them.
## False while a stroke is held, or one was released so lately that its rebuilds may not be asked
## for yet. O(1).
func drop_released_strokes() -> bool:
	if _stroke_held or Time.get_ticks_msec() - _stroke_released_ms < STROKE_SETTLE_MS:
		return false
	if _stroke_change_strokes != NO_STROKES:
		_stroke_change_strokes = NO_STROKES
		RenderingServer.global_shader_parameter_set(STROKE_CHANGE_STROKES, NO_STROKES)
	return true

func _install_stroke_change(side: int) -> void:
	_stroke_change_image = Image.create_empty(side, side, false, Image.FORMAT_RF)
	var layers: Array[Image] = []
	layers.resize(STROKE_CHANGE_LAYERS)
	layers.fill(_stroke_change_image)
	_stroke_change_texture = Texture2DArray.new()
	_stroke_change_texture.create_from_images(layers)
	_stroke_change_strokes = NO_STROKES
	RenderingServer.global_shader_parameter_set(STROKE_CHANGE, _stroke_change_texture)

# The live patch `key` committed or left: the change stops once no patch draws live heights.
func _stroke_change_patch_done(key: Vector2i) -> void:
	_stroke_change_live.erase(key)
	_end_stroke_change_if_none_live()

# Stops the change when no patch draws live heights, so that no commit is left to stop it. O(1).
func _end_stroke_change_if_none_live() -> void:
	if _stroke_change_shown and _stroke_change_live.is_empty():
		_stroke_change_shown = false
		RenderingServer.global_shader_parameter_set(STROKE_CHANGE_GRID, Vector4.ZERO)

## A staged payload from a previous stroke must not replace a newer live texture.
func finish_game_terrain_heights() -> void:
	for key: Vector2i in _game_brush_keys:
		if patches.has(key):
			patches[key]["live_brush_generation"] = simulation_node.game_terrain_patch_generation(key)
	_game_brush_keys.clear()
	# A stroke none of whose patches drew its live heights (none resident yet, or the last one
	# freed while it was held) has no commit to wait for: its change ends with it (`TERRAIN-81`).
	_end_stroke_change_if_none_live()
	_stroke_held = false
	_stroke_released_ms = Time.get_ticks_msec()
	held_stroke_rect = Rect2()

## `land_cover`: the patch's land cover stage when the caller staged it already; else it is
## staged here, and is `{}` while the land cover jobs build it (`RENDER-40`).
func _stage_terrain_patch_update(
	key: Vector2i,
	patch_data: Dictionary,
	expected_generation: int,
	expected_render_step_mm: int,
	land_cover: Dictionary = {}
) -> Dictionary:
	if not _terrain_patch_payload_is_stageable(
		key,
		patch_data,
		expected_generation,
		expected_render_step_mm
	):
		return {}
	var patch: Dictionary = patches[key]
	var texture_width := int(patch_data["texture_width"])
	var texture_height := int(patch_data["texture_height"])
	var texture_start_us := Time.get_ticks_usec()
	var height_image: Image = patch.get("spare_height_image", null) as Image
	if height_image == null:
		height_image = Image.new()
	height_image.set_data(
		texture_width,
		texture_height,
		false,
		Image.FORMAT_RF,
		_terrain_patch_height_bytes(patch_data)
	)
	if height_image.is_empty():
		return {}
	var height_texture: ImageTexture = patch.get("spare_height_texture", null) as ImageTexture
	var spare_texture_width := int(patch.get("spare_height_texture_width", 0))
	var spare_texture_height := int(patch.get("spare_height_texture_height", 0))
	if (
		height_texture != null
		and spare_texture_width == texture_width
		and spare_texture_height == texture_height
	):
		height_texture.update(height_image)
	else:
		height_texture = ImageTexture.create_from_image(height_image)
	if height_texture == null:
		return {}
	patch["spare_height_image"] = height_image
	patch["spare_height_texture"] = height_texture
	patch["spare_height_texture_width"] = texture_width
	patch["spare_height_texture_height"] = texture_height
	_note_spares(patch)
	var mask_image := _terrain_patch_mask_image(patch_data)
	var texture_ms := float(Time.get_ticks_usec() - texture_start_us) / 1000.0

	var sample_width := int(patch_data["sample_width"])
	var world_size_x := float(patch_data["world_size_x"])
	var world_size_z := float(patch_data["world_size_z"])
	var sample_step_m := world_size_x / float(sample_width - 1)
	var center_x := float(patch_data["world_origin_x"]) + world_size_x * 0.5
	var center_z := float(patch_data["world_origin_z"]) + world_size_z * 0.5
	# The streaming core owns the step: an edit keeps the installed one.
	var lod_step := int(patch.get("lod_step", 1))
	var subdivision_factor := _mesh_subdivision_factor_for_patch(key, sample_step_m)
	var mesh_start_us := Time.get_ticks_usec()
	var terrain_mesh := _terrain_patch_mesh_from_data(
		patch_data,
		lod_step,
		subdivision_factor
	)
	if terrain_mesh == null:
		return {}
	var mesh_ms := float(Time.get_ticks_usec() - mesh_start_us) / 1000.0
	if land_cover.is_empty():
		land_cover = _stage_patch_land_cover(key, patch, false, patch_data.get("land_cover", {}) as Dictionary)
	return {
		"valid": true,
		"patch_node_id": (patch["node"] as MeshInstance3D).get_instance_id(),
		"patch_data": patch_data,
		# The payload's land cover (built on the payload worker) when it is current, else the land
		# cover jobs' (`RENDER-40`): never a query of the core.
		"land_cover": land_cover,
		"height_image": height_image,
		"height_texture": height_texture,
		"mask_image": mask_image,
		"terrain_mesh": terrain_mesh,
		"position": Vector3(center_x, 0.0, center_z),
		"sample_width": sample_width,
		"sample_height": int(patch_data["sample_height"]),
		"texture_width": texture_width,
		"texture_height": texture_height,
		"world_size_x": world_size_x,
		"world_size_z": world_size_z,
		"sample_step_m": sample_step_m,
		"lod_step": lod_step,
		"subdivision_factor": subdivision_factor,
		"texture_ms": texture_ms,
		"mesh_ms": mesh_ms,
	}

func _commit_staged_patch_data(
	key: Vector2i,
	stage: Dictionary,
	total_start_us: int = 0,
	fetch_ms: float = 0.0
) -> void:
	_graded_material_changed(key)
	patch_render_will_change.emit(key)
	if total_start_us <= 0:
		total_start_us = Time.get_ticks_usec()
	var patch: Dictionary = patches[key]
	var patch_data: Dictionary = stage["patch_data"] as Dictionary
	var old_height_image: Image = patch["height_image"] as Image
	var old_height_texture: ImageTexture = patch["height_texture"] as ImageTexture
	var old_texture_width := int(patch.get("texture_width", 0))
	var old_texture_height := int(patch.get("texture_height", 0))
	patch["height_image"] = stage["height_image"]
	patch["height_texture"] = stage["height_texture"]
	patch["spare_height_image"] = old_height_image
	patch["spare_height_texture"] = old_height_texture
	patch["spare_height_texture_width"] = old_texture_width
	patch["spare_height_texture_height"] = old_texture_height
	_note_spares(patch)
	patch["last_patch_data"] = _payload_metadata(patch_data)
	# Uploaded at the stage: the patch keeps no height samples (`TERRAIN-41` B2).
	trim_upload_image(stage["height_image"] as Image, Image.FORMAT_RF)
	_surface_commit_revision += 1
	_push_surface_generation(key)
	_commit_patch_land_cover(patch, stage["land_cover"])
	_commit_patch_biome(key, patch)

	var material: ShaderMaterial = patch["material"] as ShaderMaterial
	var live_generation: int = patch.get("live_brush_generation", 0)
	if live_generation == -1 or int(patch_data["surface_generation"]) < live_generation:
		# Keep the displayed texture out of the staging pool until the new payload lands.
		if not patch.has("live_brush_texture"):
			patch["live_brush_texture"] = old_height_texture
			patch["live_brush_image"] = old_height_image
			patch["spare_height_texture"] = null
			patch["spare_height_image"] = null
			_note_spares(patch)
	else:
		if patch.erase("live_brush_generation"):
			patch.erase("live_brush_texture")
			patch.erase("live_brush_image")
			material.set_shader_parameter("terrain_brush_live_height", false)
			_stroke_change_patch_done(key)
		material.set_shader_parameter("heightmap", stage["height_texture"])
	# The water over the patch reads its ground from the shown texture (the live brush texture
	# while a stroke's payload has not landed): bound to it in the same frame, not left on one
	# that is now the spare the next stage writes into (`TERRAIN-66`). O(1).
	if water_node != null and water_node.has_method("bind_patch_height_texture"):
		water_node.bind_patch_height_texture(key)
	# The layer is written here, with the heightmap swap, so the masks never lead the heights.
	_apply_patch_masks(key, material, stage["mask_image"],
		int(stage["texture_width"]), int(stage["texture_height"]))
	material.set_shader_parameter(
		"heightmap_texture_size",
		Vector2(int(stage["texture_width"]), int(stage["texture_height"]))
	)
	material.set_shader_parameter(
		"inner_sample_offset_texels",
		Vector2(float(patch_data["inner_offset_x"]), float(patch_data["inner_offset_z"]))
	)
	material.set_shader_parameter(
		"inner_sample_size_texels",
		Vector2(int(stage["sample_width"]), int(stage["sample_height"]))
	)
	material.set_shader_parameter(
		"patch_world_size_m",
		Vector2(float(stage["world_size_x"]), float(stage["world_size_z"]))
	)
	material.set_shader_parameter("terrain_debug_lod_step", float(stage["lod_step"]))

	patch["sample_width"] = int(stage["sample_width"])
	patch["sample_height"] = int(stage["sample_height"])
	patch["texture_width"] = int(stage["texture_width"])
	patch["texture_height"] = int(stage["texture_height"])
	patch["world_size_x"] = float(stage["world_size_x"])
	patch["world_size_z"] = float(stage["world_size_z"])
	patch["sample_step_m"] = float(stage["sample_step_m"])
	patch["lod_step"] = int(stage["lod_step"])
	_graded_patch_changed(key)
	patch["subdivision_factor"] = int(stage["subdivision_factor"])

	var patch_node: MeshInstance3D = patch["node"] as MeshInstance3D
	patch_node.mesh = stage["terrain_mesh"] as Mesh
	patch_node.position = stage["position"] as Vector3
	_apply_patch_visibility_for_residency(key, patch, patch_data)
	_terrain_debug_patch_uploads += 1

	if _road_debug_enabled:
		MetrumDebug.log(
			"road",
			"terrain_upload key=(%d,%d) fetch_ms=%.3f texture_ms=%.3f mesh_ms=%.3f total_ms=%.3f"
			% [
				key.x,
				key.y,
				fetch_ms,
				float(stage["texture_ms"]),
				float(stage["mesh_ms"]),
				float(Time.get_ticks_usec() - total_start_us) / 1000.0,
			]
		)

func _apply_patch_visibility_for_residency(
	key: Vector2i,
	patch: Dictionary,
	patch_data: Dictionary
) -> void:
	var patch_node: MeshInstance3D = patch.get("node", null) as MeshInstance3D
	if patch_node != null:
		_set_patch_node_visible(key, patch_node, resident_patch_lookup.has(key))

# Shows or hides built patch `key`'s node, telling the listeners of patch_visibility_changed.
func _set_patch_node_visible(key: Vector2i, patch_node: MeshInstance3D, shown: bool) -> void:
	if patch_node.visible == shown:
		return
	patch_node.visible = shown
	patch_visibility_changed.emit(key)

# The streaming core's units (`RENDER-32-M`, `stream/layers/terrain.rs`): the StreamNode decides
# residency, levels of detail and prewarm after the camera moved and calls these, one unit at a
# time under its frame budget. None of them calls the StreamNode back (it is mid-frame): what it
# must know is returned.

## Requests the payloads of `keys` (flat x, z pairs); `prewarm` marks a prewarm build's requests,
## which a settled view does not wait for. Answers, as flat x, z, news triples, the keys whose
## payload is already held or built (news 1) or was refused (2).
func stream_request(keys: PackedInt32Array, prewarm: bool) -> PackedInt32Array:
	var answers := PackedInt32Array()
	var wanted: Array[Vector2i] = []
	for index in range(0, keys.size(), 2):
		var key := Vector2i(keys[index], keys[index + 1])
		if patch_payload_ready.has(key) or patches.has(key):
			answers.append_array(PackedInt32Array([key.x, key.y, 1]))
		elif patch_payload_refused.has(key):
			answers.append_array(PackedInt32Array([key.x, key.y, 2]))
		else:
			wanted.append(key)
			if prewarm:
				_prewarm_requests[key] = true
	_request_terrain_patch_payloads(wanted, wanted.size())
	return answers

## Makes `key` resident at mesh step `step`, building its node from its payload if needed.
## Answers Vector2i(status, surface generation): status 0 resident, 1 no payload (requested
## again), 2 a network publication is pending (no activation this frame).
func stream_activate(key: Vector2i, step: int) -> Vector2i:
	if simulation_node.is_network_dirty():
		return Vector2i(2, -1)
	if resident_patch_lookup.has(key):
		return Vector2i(0, get_patch_surface_generation(key))
	var network_generation := _terrain_network_render_generation()
	if not patches.has(key):
		_create_patch(key, step)
	var patch: Dictionary = patches.get(key, {})
	if patch.is_empty():
		return Vector2i(1, -1)
	_set_patch_mesh_lod(key, step)
	# Creation can build hidden resources, but a concurrent network generation owns their first
	# visible publication together with its road chunks.
	if (
		simulation_node.is_network_dirty()
		or _terrain_network_render_generation() != network_generation
	):
		return Vector2i(2, -1)
	resident_patch_lookup[key] = true
	_graded_patch_changed(key)
	_apply_patch_visibility_for_residency(key, patch, patch.get("last_patch_data", {}) as Dictionary)
	_queue_water_patch_texture_sync(key)
	return Vector2i(0, get_patch_surface_generation(key))

## Hides resident `key`, which left the wanted square.
func stream_deactivate(key: Vector2i) -> void:
	if not resident_patch_lookup.has(key):
		return
	resident_patch_lookup.erase(key)
	if patches.has(key):
		var patch_node: MeshInstance3D = patches[key]["node"]
		_set_patch_node_visible(key, patch_node, false)
		if graded_tiles != null:
			graded_tiles.release_patch(key, patch_node)
		# A kept patch holds no spare (`TERRAIN-41` B1): a staged commit of a hidden patch is
		# never needed, a kept patch that turns dirty is released instead.
		_drop_spares(patches[key])
	_graded_patch_changed(key)

## Releases built, hidden `key` (`TERRAIN-41` B1: it lies beyond the budget's release rectangle):
## its node, material and textures go back to the pool. Answers 0 released, 1 nothing built,
## 2 a network publication is pending (no release this frame), 3 busy (its own commit is staged
## or its own payload request is in flight).
func stream_release(key: Vector2i) -> int:
	if not patches.has(key):
		return 1
	if simulation_node.is_network_dirty():
		return 2
	if resident_patch_lookup.has(key) or _dirty_stages.has(key) or patch_payload_requested.has(key):
		return 3
	_free_patch(key)
	return 0

## Builds `key`'s node hidden at mesh step `step` (prewarm). Answers its surface generation, -2
## when nothing was built (its payload went).
func stream_build(key: Vector2i, step: int) -> int:
	_prewarm_requests.erase(key)
	if not patches.has(key):
		_create_patch(key, step)
	if not patches.has(key):
		return -2
	_set_patch_node_visible(key, patches[key]["node"] as MeshInstance3D, false)
	return get_patch_surface_generation(key)

## Gives resident `key` the mesh of step `step`.
func stream_set_lod(key: Vector2i, step: int) -> void:
	_set_patch_mesh_lod(key, step)

func _set_patch_mesh_lod(key: Vector2i, step: int) -> void:
	var patch: Dictionary = patches.get(key, {})
	if patch.is_empty() or int(patch.get("lod_step", 1)) == step:
		return
	var patch_data: Dictionary = patch.get("last_patch_data", {})
	if patch_data.is_empty():
		return
	patch["lod_step"] = step
	_graded_patch_changed(key)
	var material: ShaderMaterial = patch["material"]
	material.set_shader_parameter("terrain_debug_lod_step", float(step))
	(patch["node"] as MeshInstance3D).mesh = _terrain_patch_mesh_from_data(
		patch_data,
		step,
		int(patch.get("subdivision_factor", 1))
	)
	patch_parameters_changed.emit(key, LOD_STEP_PARAMETERS)

func _remove_patch(key: Vector2i) -> void:
	if not patches.has(key):
		return
	_free_patch(key)
	_push_surface_generation(key)
	# The streaming core wants it again as a hole when it was resident.
	_stream.terrain_patch_removed(key)

# Frees built `key`: its node, material and textures back to the pool, its reflection copy and
# graded hold gone. Calls the stream node nothing (a release runs inside its frame).
func _free_patch(key: Vector2i) -> void:
	patch_render_will_change.emit(key)
	var patch: Dictionary = patches[key]
	if graded_tiles != null:
		graded_tiles.release_patch(key, patch["node"])
	_drop_spares(patch)
	_release_terrain_patch_resources(patch)
	patches.erase(key)
	_stroke_change_patch_done(key)
	resident_patch_lookup.erase(key)
	_dirty_stages.erase(key)
	_land_cover_landed.erase(key)
	if _land_cover_asked.erase(key):
		simulation_node.cancel_vegetation_land_cover(key)
	_graded_patch_changed(key)
	_terrain_debug_patch_removes += 1

func _clear_patches() -> void:
	_game_brush_keys.clear()
	# The patches that drew live heights go without a commit: the change ends here (`TERRAIN-81`).
	_stroke_change_live.clear()
	_end_stroke_change_if_none_live()
	patches_will_reset.emit()
	if graded_tiles != null:
		graded_tiles.clear()
	for key in patches.keys():
		var patch: Dictionary = patches[key]
		_drop_spares(patch)
		_release_terrain_patch_resources(patch)
	patches.clear()
	resident_patch_lookup.clear()
	_stream.clear_terrain_patches()
	if graded_tiles != null and not graded_tiles.resident_keys().is_empty():
		graded_tiles.forget_patches()
	patch_payload_requested.clear()
	patch_payload_requested_generation.clear()
	patch_payload_ready.clear()
	dirty_patch_payload_generations.clear()
	patch_payload_refused.clear()
	patch_payload_road_generation = -1
	pending_terrain_ack_states = PackedInt64Array()
	_prewarm_requests.clear()
	# A load restarts both epoch counters, so an old value could match a new world.
	_land_cover_clean_epoch = -1
	_biome_clean_generation = -1
	_land_cover_asked.clear()
	_land_cover_landed.clear()
	simulation_node.clear_vegetation_land_covers()
	water_texture_sync_queue.clear()
	water_texture_sync_background.clear()
	water_texture_sync_lookup.clear()
	_stream.revise_terrain_residency()

func _prewarm_terrain_patch_resource_pool() -> void:
	while patch_resource_pool.size() < PATCH_RESOURCE_POOL_PREWARM_COUNT:
		patch_resource_pool.append(_new_terrain_patch_resources())
		_terrain_resource_pool_prewarm_count += 1

func _acquire_terrain_patch_resources() -> Dictionary:
	var resources: Dictionary
	if patch_resource_pool.is_empty():
		resources = _new_terrain_patch_resources()
		_terrain_resource_pool_miss_count += 1
	else:
		resources = patch_resource_pool.pop_back() as Dictionary
		_terrain_resource_pool_hit_count += 1
	var patch_node: MeshInstance3D = resources["node"] as MeshInstance3D
	patch_node.visible = false
	patch_node.mesh = null
	patch_node.position = Vector3.ZERO
	_ensure_patch_node_parent(patch_node)
	return resources

func _release_terrain_patch_resources(patch: Dictionary) -> void:
	var patch_node: MeshInstance3D = patch.get("node", null) as MeshInstance3D
	if patch_node == null:
		return
	var material: ShaderMaterial = patch.get("material", null) as ShaderMaterial
	var height_image: Image = patch.get("height_image", null) as Image
	var height_texture: ImageTexture = patch.get("height_texture", null) as ImageTexture
	var spare_height_image: Image = patch.get("spare_height_image", null) as Image
	var spare_height_texture: ImageTexture = patch.get("spare_height_texture", null) as ImageTexture
	patch_node.visible = false
	patch_node.mesh = null
	patch_node.position = Vector3.ZERO
	patch_node.name = "TerrainPatchPool"
	if material != null:
		material.shader = TERRAIN_SHADER
		patch_node.material_override = material
	if patch_resource_pool.size() >= PATCH_RESOURCE_POOL_MAX:
		patch_node.queue_free()
		return
	patch_resource_pool.append({
		"node": patch_node,
		"material": material,
		"height_image": height_image,
		"height_texture": height_texture,
		"land_cover": patch.get("land_cover", {}),
		"spare_land_cover": patch.get("spare_land_cover", {}),
		"height_texture_width": int(patch.get("texture_width", 0)),
		"height_texture_height": int(patch.get("texture_height", 0)),
		"spare_height_image": spare_height_image,
		"spare_height_texture": spare_height_texture,
		"spare_height_texture_width": int(patch.get("spare_height_texture_width", 0)),
		"spare_height_texture_height": int(patch.get("spare_height_texture_height", 0)),
	})
	_terrain_resource_pool_release_count += 1

## Culling bounds for a patch centred on its node: its own footprint with a small pad for
## skirts, and the full height margin, because a sculpted height has no cached range.
static func patch_cull_aabb(size_xz: Vector2) -> AABB:
	var half := size_xz * 0.5 + Vector2.ONE * PATCH_CULL_PAD_M
	return AABB(
		Vector3(-half.x, -PATCH_EXTRA_CULL_MARGIN_M, -half.y),
		Vector3(half.x * 2.0, PATCH_EXTRA_CULL_MARGIN_M * 2.0, half.y * 2.0)
	)

# The patch material's parameters that no patch, world or setting changes (`RENDER-32-M`): set
# once when the pooled material is made, so a build sets only its own (a material keeps them
# through the pool). The shadow distances and the canopy floor shading follow a setting and stay
# per build, as before. (A template duplicated per material cost 0.31 ms a material.)
func _apply_constant_patch_parameters(material: ShaderMaterial) -> void:
	WorldMaterials.apply_terrain_paving_parameters(material)
	SceneLightingConfig.apply_ground_shadow_parameters(material)
	TreeSpecies.apply_far_canopy(material)
	material.set_shader_parameter("terrain_grain_detail_scale", 1.0 / FIELD_OVERLAY_TEXTURE_TILE_M)
	material.set_shader_parameter("terrain_field_strength", FIELD_OVERLAY_STRENGTH)
	material.set_shader_parameter("terrain_grain_tint", FIELD_OVERLAY_GRAIN_TINT)
	material.set_shader_parameter("terrain_grain_brightness", FIELD_OVERLAY_GRAIN_BRIGHTNESS)
	material.set_shader_parameter("terrain_grain_mix_strength", FIELD_OVERLAY_GRAIN_MIX_STRENGTH)
	material.set_shader_parameter("terrain_grain_macro_strength", FIELD_OVERLAY_GRAIN_MACRO_STRENGTH)
	material.set_shader_parameter("terrain_rock_slope_start", TERRAIN_ROCK_SLOPE_START)
	material.set_shader_parameter("terrain_rock_slope_end", TERRAIN_ROCK_SLOPE_END)
	material.set_shader_parameter("terrain_relief_start_m", TERRAIN_RELIEF_START_M)
	material.set_shader_parameter("terrain_relief_end_m", TERRAIN_RELIEF_END_M)
	material.set_shader_parameter("terrain_shore_blend_strength", TERRAIN_SHORE_BLEND_STRENGTH)
	material.set_shader_parameter("terrain_shore_lookup_radius_texels", TERRAIN_SHORE_LOOKUP_RADIUS_TEXELS)
	material.set_shader_parameter("cliff_slope_start", CLIFF_SLOPE_START)
	material.set_shader_parameter("cliff_slope_end", CLIFF_SLOPE_END)
	material.set_shader_parameter("cliff_relief_start_m", CLIFF_RELIEF_START_M)
	material.set_shader_parameter("cliff_relief_end_m", CLIFF_RELIEF_END_M)
	material.set_shader_parameter("cliff_sample_radius_texels", CLIFF_SAMPLE_RADIUS_TEXELS)
	material.set_shader_parameter("cliff_lateral_smoothing_texels", CLIFF_LATERAL_SMOOTHING_TEXELS)
	material.set_shader_parameter("cliff_face_strength", CLIFF_FACE_STRENGTH)
	material.set_shader_parameter("cliff_edge_strength", CLIFF_EDGE_STRENGTH)
	material.set_shader_parameter("cliff_contour_fade", CLIFF_CONTOUR_FADE)
	material.set_shader_parameter("cliff_face_color", CLIFF_FACE_COLOR)
	material.set_shader_parameter("cliff_top_edge_color", CLIFF_TOP_EDGE_COLOR)
	material.set_shader_parameter("cliff_toe_edge_color", CLIFF_TOE_EDGE_COLOR)
	material.set_shader_parameter("contour_minor_interval_m", CONTOUR_MINOR_INTERVAL_M)
	material.set_shader_parameter("contour_major_interval_m", CONTOUR_MAJOR_INTERVAL_M)
	material.set_shader_parameter("contour_minor_thickness", CONTOUR_MINOR_THICKNESS)
	material.set_shader_parameter("contour_major_thickness", CONTOUR_MAJOR_THICKNESS)
	material.set_shader_parameter("contour_minor_strength", CONTOUR_MINOR_STRENGTH)
	material.set_shader_parameter("contour_major_strength", CONTOUR_MAJOR_STRENGTH)
	material.set_shader_parameter(
		"contour_relief_minor_boost_strength",
		CONTOUR_RELIEF_MINOR_BOOST_STRENGTH
	)
	material.set_shader_parameter("contour_zero_elevation_fade_m", CONTOUR_ZERO_ELEVATION_FADE_M)
	material.set_shader_parameter("contour_flat_relief_start_m", CONTOUR_FLAT_RELIEF_START_M)
	material.set_shader_parameter("contour_flat_relief_end_m", CONTOUR_FLAT_RELIEF_END_M)

# A backdrop block material's parameters that a patch material shares (`TERRAIN-41` D2): the
# constants, the world's textures and overlays, and the setting-driven shadow and canopy terms
# (taken at a world's setup, as a patch takes them at its build). The block's own layout is
# `TerrainBackdrop`'s.
func _configure_backdrop_material(material: ShaderMaterial) -> void:
	_apply_constant_patch_parameters(material)
	_bind_overlay(material)
	_bind_work_areas(material)
	material.set_shader_parameter("terrain_grass_albedo", grass_albedo_texture)
	material.set_shader_parameter("terrain_grass_height", grass_height_texture)
	material.set_shader_parameter("terrain_coal_albedo", coal_albedo_texture)
	material.set_shader_parameter("terrain_grain_albedo", grain_albedo_texture)
	material.set_shader_parameter("peat_ground_texture", peat_ground_texture)
	material.set_shader_parameter("world_size", terrain_world_size)
	material.set_shader_parameter(
		"scene_shadow_max_distance_m", SceneLightingConfig.shadow_max_distance_m()
	)
	material.set_shader_parameter(
		"scene_shadow_split_distances_m", SceneLightingConfig.shadow_split_distances()
	)
	SceneLightingConfig.apply_canopy_floor_shading(material)

func _new_terrain_patch_resources() -> Dictionary:
	var patch_node := MeshInstance3D.new()
	patch_node.name = "TerrainPatchPool"
	SceneLightingConfig.apply_shadow_policy(
		patch_node,
		SceneLightingConfig.SHADOW_RECEIVER_ONLY,
		"terrain"
	)
	patch_node.extra_cull_margin = PATCH_EXTRA_CULL_MARGIN_M
	patch_node.visible = false

	var material := ShaderMaterial.new()
	material.shader = TERRAIN_SHADER
	_apply_constant_patch_parameters(material)
	patch_node.material_override = material

	var texture_size: Vector2i = _terrain_default_patch_texture_size()
	var height_image := Image.create(texture_size.x, texture_size.y, false, Image.FORMAT_RF)
	height_image.fill(Color.BLACK)
	var height_texture := ImageTexture.create_from_image(height_image)

	add_child(patch_node)
	return {
		"node": patch_node,
		"material": material,
		"height_image": height_image,
		"height_texture": height_texture,
		"height_texture_width": texture_size.x,
		"height_texture_height": texture_size.y,
		"spare_height_image": null,
		"spare_height_texture": null,
		"spare_height_texture_width": 0,
		"spare_height_texture_height": 0,
	}

func _terrain_default_patch_texture_size() -> Vector2i:
	var sample_count: int = max(2, patch_interval_cells + 1)
	return Vector2i(sample_count + 2, sample_count + 2)

# A patch's spare textures, bytes: a spare height texture and a spare land cover with its own
# image (`TERRAIN-41` B1's extras).
static func _patch_spare_bytes(patch: Dictionary) -> int:
	var bytes := 0
	if patch.get("spare_height_texture", null) != null:
		bytes += int(patch.get("spare_height_texture_width", 0)) * int(patch.get("spare_height_texture_height", 0)) * 4
	var image: Image = (patch.get("spare_land_cover", {}) as Dictionary).get("image", null) as Image
	if image != null:
		bytes += image.get_data_size()
	return bytes

# Keeps the running sum of spare bytes after `patch`'s spares may have changed. O(1).
func _note_spares(patch: Dictionary) -> void:
	var bytes := _patch_spare_bytes(patch)
	_spare_bytes += bytes - int(patch.get("spare_bytes", 0))
	patch["spare_bytes"] = bytes

# Drops `patch`'s spare textures (a hidden or released patch keeps none). O(1).
func _drop_spares(patch: Dictionary) -> void:
	patch["spare_height_image"] = null
	patch["spare_height_texture"] = null
	patch["spare_height_texture_width"] = 0
	patch["spare_height_texture_height"] = 0
	patch["spare_land_cover"] = {}
	_note_spares(patch)

# Reports the extras' totals to the stream node when they changed: the spare bytes and the
# resource sets in the pool. O(1).
func _report_extras() -> void:
	var extras := Vector2i(_spare_bytes, patch_resource_pool.size())
	if extras != _extras_sent:
		_extras_sent = extras
		_stream.set_patch_extras(0, extras.x, extras.y)

# A coverage upload uses the same active/spare ownership as the height texture. Building a
# terrain stage cannot mutate the currently displayed texture; commit swaps both products.
## The patch's land cover stage: its current one while current; else `prepared`, the land cover
## its payload carried (`RENDER-32-M`: built on the payload worker), while current or when
## `force`d (a build); else one the land cover jobs handed over, while current; else `{}` after
## asking the jobs for it once (`RENDER-40`), or for a forced build the empty land cover. Never
## a query of the core: the main thread does not wait for it.
func _stage_patch_land_cover(
	key: Vector2i, patch: Dictionary, force: bool = false, prepared: Dictionary = {}
) -> Dictionary:
	var current: Dictionary = patch.get("land_cover", {})
	if not force and _land_cover_current(key, current):
		return current
	var stage_us := Time.get_ticks_usec() if _build_perf else 0
	var data: Dictionary = prepared
	if data.is_empty() or (not force and not _land_cover_current(key, data)):
		data = _land_cover_landed.get(key, {})
		if not _land_cover_current(key, data):
			_land_cover_landed.erase(key)
			_request_land_cover(key)
			if not force:
				return {}
			if _build_perf:
				_land_cover_perf[3] += 1
			return _empty_land_cover_stage()
	var spare: Dictionary = patch.get("spare_land_cover", {})
	var image: Image = spare.get("image", null) as Image
	var owned := image != null
	if not owned:
		image = Image.new()
	# R crown cover, G and B the forest floor's stand and open-ground shares (understory_share), A
	# reserved: RGBA8 as the device stores it, so nothing converts it on upload.
	image.set_data(int(data["width"]), int(data["height"]), false, Image.FORMAT_RGBA8, data["bytes"])
	# The empty land cover's texture is shared: only a spare with its own image is written.
	var texture: ImageTexture = spare.get("texture", null) as ImageTexture if owned else null
	if texture != null and texture.get_width() == image.get_width() and texture.get_height() == image.get_height():
		texture.update(image)
	else:
		texture = ImageTexture.create_from_image(image)
	# RGBA8: maintenance, height (cm), forest exclusion and what is not beach sand, four samples
	# per land-cover axis.
	var care: ImageTexture
	if data.has("grass"):
		var field := Image.create_from_data(image.get_width() * 4, image.get_height() * 4,
			false, Image.FORMAT_RGBA8, data["grass"])
		care = spare.get("grass")
		if care != null and care.get_width() == field.get_width() and care.get_height() == field.get_height():
			care.update(field)
		else:
			care = ImageTexture.create_from_image(field)
	spare = {"image": image, "texture": texture, "grass": care, "slabs": _slab_mesh(data),
		"heath": _shelf_plants(data),
		"world_bounds": data["world_bounds"], "generations": data["generations"]}
	patch["spare_land_cover"] = spare
	_note_spares(patch)
	if _build_perf:
		_build_us[8] += float(Time.get_ticks_usec() - stage_us)
		_build_us[9] += 0.0 if prepared.is_empty() else 1.0
	return spare

# Whether a land cover stage or bridge dictionary carries the published revisions. O(1).
func _land_cover_current(key: Vector2i, cover: Dictionary) -> bool:
	return cover.has("generations") and simulation_node.is_vegetation_land_cover_current(key, cover["generations"])

# Asks the land cover jobs for `key`'s land cover once while it is out (`RENDER-40`).
func _request_land_cover(key: Vector2i) -> void:
	if _land_cover_asked.has(key):
		return
	_land_cover_asked[key] = true
	simulation_node.request_vegetation_land_cover(key)
	_land_cover_perf[0] += 1

# Takes the land covers the jobs built that are current, for the built patches. O(handed over).
func _poll_land_covers() -> void:
	for data: Dictionary in simulation_node.poll_vegetation_land_covers(LAND_COVER_POLL_BUDGET):
		var key: Vector2i = data["key"]
		_land_cover_asked.erase(key)
		_land_cover_perf[1] += 1
		if patches.has(key):
			_land_cover_landed[key] = data

# A patch built without any land cover draws none (a 1x1 black texture shared by every such
# patch, never written) until its own lands; its empty revisions are never current. Its empty
# bounds mark the cover as pending: the forest floor's classes draw a closed stand meanwhile
# (understory_share.gdshaderinc understory_stand), not a meadow with grass on it.
func _empty_land_cover_stage() -> Dictionary:
	if _empty_land_cover.is_empty():
		var image := Image.create_from_data(1, 1, false, Image.FORMAT_RGBA8, PackedByteArray([0, 0, 0, 0]))
		_empty_land_cover = {"texture": ImageTexture.create_from_image(image),
			"world_bounds": Vector4.ZERO, "generations": PackedInt64Array()}
	return _empty_land_cover

# Mesh data arrives with the same revision as the floor. Keep the node with its pooled patch.
func _slab_mesh(data: Dictionary) -> ArrayMesh:
	if not data.has("slabs"):
		return null
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = data["slabs"]
	arrays[Mesh.ARRAY_NORMAL] = data["slab_normals"]
	arrays[Mesh.ARRAY_TEX_UV] = data["slab_heights"]
	arrays[Mesh.ARRAY_INDEX] = data["slab_near"]
	var mesh := ArrayMesh.new()
	var far: PackedInt32Array = data["slab_far"]
	var lods := {}
	if not far.is_empty() and far.size() < (data["slab_near"] as PackedInt32Array).size():
		lods[0.55] = far
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays, [], lods)
	return mesh

# How far the bedrock slabs draw (`RENDER-154`): past it one is a pixel or two of grey on ground that
# has the rock's colour itself, and those slabs took 0.9 ms of a turn over Kuopio.
const SLAB_RANGE_M := 4000.0
# The band over which the heath on them fades out.
const SHELF_HEATH_FADE_M := Vector2(90.0, 150.0)

# The reduced heath normally fades out at close range. Cut shelves keep
# that model throughout, without changing the forest floor's materials.
var _shelf_heath: ArrayMesh

func _shelf_heath_mesh() -> ArrayMesh:
	if _shelf_heath == null:
		var source := TreeSpecies._authored_mesh(TreeSpecies.UNDERSTORY_MODEL_DIR,
			"understory.json", "crowberry_0_lod1", TreeSpecies.SHRUB_SWAY_PER_M)
		_shelf_heath = source.duplicate() as ArrayMesh
		for surface in _shelf_heath.get_surface_count():
			var material := source.surface_get_material(surface) as ShaderMaterial
			if material != null:
				var own := material.duplicate() as ShaderMaterial
				own.set_shader_parameter("floor_fade_in_m", Vector2(-2, -1))
				own.set_shader_parameter("floor_fade_m", SHELF_HEATH_FADE_M)
				_shelf_heath.surface_set_material(surface, own)
	return _shelf_heath

# One optional batch per cut patch. Rust seats the transforms on the
# shelf triangles, so replacing the mesh also replaces every rooted plant.
func _shelf_plants(data: Dictionary) -> MultiMesh:
	if not data.has("heath"):
		return null
	var transforms: PackedFloat32Array = data["heath"]
	var batch := MultiMesh.new()
	batch.transform_format = MultiMesh.TRANSFORM_3D
	batch.mesh = _shelf_heath_mesh()
	batch.instance_count = transforms.size() / 12
	batch.buffer = transforms
	return batch

func _commit_slabs(parent: MeshInstance3D, stage: Dictionary) -> void:
	var mesh: ArrayMesh = stage.get("slabs")
	var slabs := parent.get_node_or_null(^"Bedrock") as MeshInstance3D
	if slabs == null:
		if mesh == null:
			return
		slabs = MeshInstance3D.new()
		slabs.name = "Bedrock"
		var material := ShaderMaterial.new()
		material.shader = BEDROCK_SHADER
		slabs.material_override = material
		parent.add_child(slabs)
	slabs.position = -parent.position
	if slabs.mesh == mesh:
		return
	slabs.mesh = mesh
	# Measured to the middle of the slabs' bounds, as the engine does.
	var reach := 0.5 * mesh.get_aabb().size.length() if mesh != null else 0.0
	slabs.visibility_range_end = SLAB_RANGE_M + reach
	var plants := slabs.get_node_or_null(^"Heath") as MultiMeshInstance3D
	var batch: MultiMesh = stage.get("heath")
	if plants == null:
		if batch == null:
			return
		plants = MultiMeshInstance3D.new()
		plants.name = "Heath"
		slabs.add_child(plants)
	plants.multimesh = batch
	plants.visibility_range_end = SHELF_HEATH_FADE_M.y + reach

func _commit_patch_land_cover(patch: Dictionary, stage: Dictionary) -> void:
	_graded_material_changed(patch.get("key"))
	_commit_slabs(patch["node"], stage)
	if stage == patch.get("land_cover", {}):
		return
	patch["spare_land_cover"] = patch.get("land_cover", {})
	patch["land_cover"] = stage
	_note_spares(patch)
	var material: ShaderMaterial = patch["material"] as ShaderMaterial
	material.set_shader_parameter("land_cover_texture", stage["texture"])
	material.set_shader_parameter("grass_care", stage.get("grass"))
	material.set_shader_parameter("land_cover_world_bounds", stage["world_bounds"])
	_patch_parameters_changed(patch, LAND_COVER_PARAMETERS)

# The patch's biome texture (`VEG-53`): native floor weights from the render snapshot, rebuilt at a
# build only when the map's revision moved since the patch took it (a world was replaced or a
# brush stroke ended), so a payload that only changed the ground costs one revision read; the
# brush's own stamps reach built patches through `_sync_biome_edits`. A patch without one reads
# zero cover. `force` rebuilds it whatever the revision.
func _commit_patch_biome(key: Vector2i, patch: Dictionary, force := false) -> void:
	var revision: int = simulation_node.get_biome_map_revision()
	if not force and int(patch.get("biome_revision", -1)) == revision:
		return
	var data: Dictionary = simulation_node.get_biome_patch(key)
	if data.is_empty():
		return
	var image := Image.create_from_data(int(data["width"]), int(data["height"]), false,
		Image.FORMAT_RGBA8, data["bytes"])
	var material: ShaderMaterial = patch["material"] as ShaderMaterial
	material.set_shader_parameter("biome_texture", ImageTexture.create_from_image(image))
	material.set_shader_parameter("biome_world_bounds", data["world_bounds"])
	patch["biome_revision"] = int(data["revision"])
	patch["biome_generation"] = int(data["generation"])
	_graded_material_changed(key)
	_patch_parameters_changed(patch, BIOME_PARAMETERS)

# The biome brush's stamps and their undo (`VEG-53`): O(1) while the map's edit generation stands;
# when it moved, one walk over the built patches rebuilds the textures of those whose samples a
# stamp changed (`get_biome_patch_generation`, a few chunk reads each), and the debug view follows.
func _sync_biome_edits() -> void:
	var generation: int = simulation_node.get_biome_edit_generation()
	if generation != _biome_clean_generation:
		_biome_clean_generation = generation
		for key: Vector2i in patches:
			var patch: Dictionary = patches[key]
			if not patch.has("biome_generation"):
				continue
			if simulation_node.get_biome_patch_generation(key) != int(patch["biome_generation"]):
				_commit_patch_biome(key, patch, true)
	_backdrop.sync_floor(simulation_node)
	_biome_debug.follow(simulation_node)

func _sync_land_cover() -> void:
	# O(1) while no revision moved: the epoch advances with either stream. When it moved, one walk
	# over the built patches, nine pairs of existing revisions each, asks the land cover jobs for
	# every stale one once (`RENDER-40`); a patch built later asked at its build.
	var epoch: int = simulation_node.get_land_cover_epoch()
	if epoch != _land_cover_clean_epoch:
		for key: Vector2i in patches:
			if not _land_cover_current(key, patches[key]["land_cover"]):
				_request_land_cover(key)
		# Read before the walk, so a revision that moved during it is walked again next frame.
		_land_cover_clean_epoch = epoch
	# The handed-over land covers upload under the frame's install ledger, the first always.
	# O(handed over) a frame.
	if _land_cover_landed.is_empty():
		return
	# A replacement for a visible cover precedes the first upload to a
	# placeholder. Keep the same install ledger across both passes.
	var uploaded := 0
	var keys := _land_cover_landed.keys()
	for pass_index in 2:
		for key: Vector2i in keys:
			if not _land_cover_landed.has(key):
				continue
			var patch: Dictionary = patches.get(key, {})
			if pass_index == 0 and (patch.is_empty() or patch.land_cover.world_bounds == Vector4.ZERO):
				continue
			if uploaded > 0 and _stream != null and _stream.get_install_room_us() < LAND_COVER_STAGE_US:
				return
			var start_us := Time.get_ticks_usec()
			if not patch.is_empty():
				# A stale one is asked for again and nothing changes.
				var stage := _stage_patch_land_cover(key, patch)
				if not stage.is_empty():
					_commit_patch_land_cover(patch, stage)
			_land_cover_landed.erase(key)
			uploaded += 1
			if _stream != null:
				_stream.charge_install(0, float(Time.get_ticks_usec() - start_us))

func _upload_terrain_patch_height_texture(
	resources: Dictionary,
	texture_width: int,
	texture_height: int,
	height_bytes: PackedByteArray
) -> ImageTexture:
	var height_image: Image = resources["height_image"] as Image
	height_image.set_data(texture_width, texture_height, false, Image.FORMAT_RF, height_bytes)
	# A built patch's height texture is made from its payload, never updated in place, also when a
	# recycled set's texture has the size: Godot's rendering device tracks a texture written after
	# its creation at every draw that binds it, and the base terrain draws hundreds of patches a
	# frame (an in-place write of every fresh build read +0.04 ms render CPU on the shipped Kuopio,
	# `TERRAIN-41` B1b). An edit's staged texture (the spare) is still written in place.
	var height_texture := ImageTexture.create_from_image(height_image)
	trim_upload_image(height_image, Image.FORMAT_RF)
	resources["height_texture"] = height_texture
	resources["height_texture_width"] = texture_width
	resources["height_texture_height"] = texture_height
	return height_texture

func _ensure_patch_node_parent(patch_node: MeshInstance3D) -> void:
	if patch_node.get_parent() == null:
		add_child(patch_node)

func _reset_terrain_resource_pool_perf_counters() -> void:
	_terrain_resource_pool_hit_count = 0
	_terrain_resource_pool_miss_count = 0
	_terrain_resource_pool_release_count = 0
	_terrain_resource_pool_prewarm_count = 0

func _time_budget_exhausted(start_us: int, budget_ms: float, completed_count: int) -> bool:
	if completed_count <= 0:
		return false
	return float(Time.get_ticks_usec() - start_us) / 1000.0 >= budget_ms

func _dirty_patch_keys(flat_pairs: PackedInt32Array) -> Array[Vector2i]:
	var keys: Array[Vector2i] = []
	var pair_count := flat_pairs.size() / 2
	for index in range(pair_count):
		keys.append(Vector2i(flat_pairs[index * 2], flat_pairs[index * 2 + 1]))
	return keys

func _dirty_patch_payload_keys_from_states(
	flat_states: PackedInt64Array
) -> Array[Vector2i]:
	var keys: Array[Vector2i] = []
	dirty_patch_payload_generations.clear()
	var state_count := flat_states.size() / 3
	for index in range(state_count):
		var key := Vector2i(
			int(flat_states[index * 3]),
			int(flat_states[index * 3 + 1])
		)
		var generation := int(flat_states[index * 3 + 2])
		var render_step_mm := _terrain_patch_payload_render_step_mm(key)
		# A kept (built, hidden) patch that turns dirty is released, not restaged (`TERRAIN-41`
		# B1): only drawn patches are staged, so the commit never waits for hidden ones; the
		# budget's fill builds it again from a current payload. From here its requests are the
		# streaming core's (`TERRAIN-35`).
		if patches.has(key) and not resident_patch_lookup.has(key):
			_remove_patch(key)
		var built := patches.has(key)
		keys.append(key)
		dirty_patch_payload_generations[key] = generation
		# A built patch's request is this commit's own: retired here, asked again at the new
		# generation. A patch without a node was asked for by the streaming core, which keeps it
		# requested until it hears the request's end (`TERRAIN-35`): that request stays tracked,
		# and the payload jobs (Rust), which check each payload's generation, answer it as a retry
		# on arrival, relayed to the core as Dropped news by the poll.
		if built and patch_payload_requested.has(key) and (
			int(patch_payload_requested.get(key, -1)) != render_step_mm
			or int(patch_payload_requested_generation.get(key, -1)) != generation
		):
			patch_payload_requested.erase(key)
			patch_payload_requested_generation.erase(key)
		if patch_payload_ready.has(key):
			var ready_patch_data: Dictionary = patch_payload_ready[key] as Dictionary
			if (
				int(ready_patch_data.get("render_step_mm", -1)) != render_step_mm
				or int(ready_patch_data.get("surface_generation", -1)) != generation
			):
				patch_payload_ready.erase(key)
				# The core counted on this payload for a patch without a node: ask again.
				if not built:
					_stream.terrain_payload(key, 0)
	return keys

func _acknowledge_terrain_batch(flat_states: PackedInt64Array) -> bool:
	if flat_states.is_empty():
		return true
	if simulation_node.acknowledge_terrain_patches(flat_states):
		pending_terrain_ack_states = PackedInt64Array()
		return true
	# Failed acks may be stale generations; refetch authoritative dirty states next frame.
	pending_terrain_ack_states = PackedInt64Array()
	return false

func _retry_pending_terrain_ack() -> bool:
	if pending_terrain_ack_states.is_empty():
		return true
	if not simulation_node.acknowledge_terrain_patches(pending_terrain_ack_states):
		pending_terrain_ack_states = PackedInt64Array()
		return false
	pending_terrain_ack_states = PackedInt64Array()
	return true

func _dirty_patch_keys_touch_border(keys: Array[Vector2i]) -> bool:
	for key in keys:
		if key.x <= 0 or key.y <= 0 or key.x >= patch_cols - 1 or key.y >= patch_rows - 1:
			return true
	return false

func road_geometry_debug_patch_lines(flat_pairs: PackedInt32Array) -> Array[String]:
	var lines: Array[String] = []
	for index in range(flat_pairs.size() / 2):
		var key := Vector2i(flat_pairs[index * 2], flat_pairs[index * 2 + 1])
		# The patch's cached payload: a diagnostic never requests one (as on road before the deletion).
		var patch: Dictionary = patches.get(key, {})
		var patch_data: Dictionary = patch.get("last_patch_data", {})
		if patch_data.is_empty():
			lines.append("terrain_patch key=(%d,%d) missing_cached_patch_data=true" % [key.x, key.y])
			continue
		var node: MeshInstance3D = patch.get("node", null) as MeshInstance3D
		var mesh: Mesh = node.mesh if node != null else null
		var height_stats := _terrain_patch_texture_height_stats(patch)
		lines.append(
			"terrain_patch key=(%d,%d) resident=%s mesh=\"%s\" sample=%dx%d texture=%dx%d height_min=%.3f height_max=%.3f"
			% [
				key.x, key.y, str(resident_patch_lookup.has(key)), RenderDebug.mesh_label(mesh),
				int(patch_data["sample_width"]), int(patch_data["sample_height"]),
				int(patch_data["texture_width"]), int(patch_data["texture_height"]),
				float(height_stats.get("min", 0.0)), float(height_stats.get("max", 0.0)),
			]
		)
	return lines

func _terrain_patch_payload_render_step_mm(_key: Vector2i) -> int:
	return 0

func _road_surface_payload_generation() -> int:
	if simulation_node.has_method("get_road_tool_surface_generation"):
		return int(simulation_node.get_road_tool_surface_generation())
	return 0

func _sync_patch_payload_road_generation() -> void:
	# Terrain payload validity is patch-local. Dirty-state generations below
	# retire only affected requests; the road-tool revision is diagnostic here.
	patch_payload_road_generation = _road_surface_payload_generation()

func _request_terrain_patch_payload(key: Vector2i, include_existing: bool = false) -> bool:
	var keys: Array[Vector2i] = []
	keys.append(key)
	return _request_terrain_patch_payloads(keys, 1, include_existing) > 0

func _request_terrain_patch_payloads(
	keys: Array[Vector2i],
	budget: int,
	include_existing: bool = false
) -> int:
	if budget <= 0 or not simulation_node.has_method("request_terrain_patch_payloads"):
		return 0
	var flat_requests := PackedInt32Array()
	var requested_count := 0
	_sync_patch_payload_road_generation()
	for key in keys:
		if requested_count >= budget:
			break
		if not include_existing and patches.has(key):
			continue
		var render_step_mm := _terrain_patch_payload_render_step_mm(key)
		if patch_payload_ready.has(key):
			var ready_patch_data: Dictionary = patch_payload_ready[key] as Dictionary
			if int(ready_patch_data.get("render_step_mm", -1)) == render_step_mm:
				continue
			patch_payload_ready.erase(key)
		if int(patch_payload_requested.get(key, -1)) == render_step_mm:
			continue
		if patch_payload_refused.has(key) and int(patch_payload_refused[key][0]) == render_step_mm:
			continue
		flat_requests.push_back(key.x)
		flat_requests.push_back(key.y)
		flat_requests.push_back(render_step_mm)
		requested_count += 1
	if not flat_requests.is_empty():
		var result: Dictionary = simulation_node.request_terrain_patch_payloads(flat_requests)
		var tracked_requests: PackedInt64Array = result.get(
			"tracked_requests",
			PackedInt64Array()
		) as PackedInt64Array
		var tracked_count := tracked_requests.size() / 4
		for index in range(tracked_count):
			var key := Vector2i(
				int(tracked_requests[index * 4]),
				int(tracked_requests[index * 4 + 1])
			)
			patch_payload_requested[key] = int(tracked_requests[index * 4 + 2])
			patch_payload_requested_generation[key] = int(tracked_requests[index * 4 + 3])
	return requested_count

func _poll_ready_terrain_patch_payloads(budget: int) -> int:
	if budget <= 0 or not simulation_node.has_method("poll_ready_terrain_patch_payloads"):
		return 0
	var call_start_us := Time.get_ticks_usec() if _build_perf else 0
	var result: Dictionary = simulation_node.poll_ready_terrain_patch_payloads(budget) as Dictionary
	if _build_perf:
		# The Rust call alone (its payloads' dictionaries included), the rest is this loop's.
		_poll_perf["poll_call_ms"] = (float(_poll_perf.get("poll_call_ms", 0.0))
			+ float(Time.get_ticks_usec() - call_start_us) / 1000.0)
		_note_poll_perf(result)
	var payloads: Array = result.get("patches", []) as Array
	var accepted_count := 0
	_sync_patch_payload_road_generation()
	var retry_requests: PackedInt64Array = result.get(
		"retry_requests",
		PackedInt64Array()
	) as PackedInt64Array
	var retry_count := retry_requests.size() / 4
	for index in range(retry_count):
		var retry_key := Vector2i(
			int(retry_requests[index * 4]),
			int(retry_requests[index * 4 + 1])
		)
		var retry_render_step_mm := int(retry_requests[index * 4 + 2])
		var retry_generation := int(retry_requests[index * 4 + 3])
		if (
			int(patch_payload_requested.get(retry_key, -1)) == retry_render_step_mm
			and int(patch_payload_requested_generation.get(retry_key, -1)) == retry_generation
		):
			patch_payload_requested.erase(retry_key)
			patch_payload_requested_generation.erase(retry_key)
			_prewarm_requests.erase(retry_key)
			_stream.terrain_payload(retry_key, 0)
	var refused_requests: PackedInt64Array = result.get(
		"refused_requests",
		PackedInt64Array()
	) as PackedInt64Array
	var refused_reasons: PackedStringArray = result.get("refused_reasons", PackedStringArray()) as PackedStringArray
	for index in range(refused_requests.size() / 4):
		var refused_key := Vector2i(int(refused_requests[index * 4]), int(refused_requests[index * 4 + 1]))
		var refused_step := int(refused_requests[index * 4 + 2])
		var reason := refused_reasons[index] if index < refused_reasons.size() else "unknown"
		if int(patch_payload_requested.get(refused_key, -1)) == refused_step:
			patch_payload_requested.erase(refused_key)
			patch_payload_requested_generation.erase(refused_key)
			_prewarm_requests.erase(refused_key)
			_stream.terrain_payload(refused_key, 2)
		if not patch_payload_refused.has(refused_key):
			MetrumDebug.log(
				"terrain",
				"terrain payload refused key=(%d,%d) step_mm=%d reason=%s"
				% [refused_key.x, refused_key.y, refused_step, reason]
			)
		patch_payload_refused[refused_key] = [refused_step, reason]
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
		var payload_generation := int(patch_data.get("surface_generation", -1))
		var requested_generation := int(patch_payload_requested_generation.get(key, -1))
		if payload_generation != requested_generation:
			continue
		var render_step_mm := int(patch_data.get("render_step_mm", _terrain_patch_payload_render_step_mm(key)))
		if int(patch_payload_requested.get(key, -1)) != render_step_mm:
			continue
		_prewarm_requests.erase(key)
		if bool(patch_data.get("retry", false)):
			patch_payload_requested.erase(key)
			patch_payload_requested_generation.erase(key)
			_stream.terrain_payload(key, 0)
			accepted_count += 1
			continue
		patch_payload_ready[key] = patch_data
		patch_payload_requested.erase(key)
		patch_payload_requested_generation.erase(key)
		_stream.terrain_payload(key, 1)
		accepted_count += 1
	# The request books agree (`TERRAIN-35`): each patch the streaming core marks requested is a
	# request tracked here, and each request tracked here one the payload jobs still hold. A
	# request dropped here without news to the core breaks the first (the patch is never asked
	# for again), one the jobs end unreported the second. Debug builds only: an assert is not
	# evaluated in a release export. O(1).
	assert(_stream.get_patch_requests().x <= patch_payload_requested.size(),
		"TERRAIN-35: the streaming core waits on a terrain payload request no longer tracked")
	assert(patch_payload_requested.size() <= int(result.get("requested_after_count", patch_payload_requested.size())),
		"TERRAIN-35: a tracked terrain payload request the payload jobs no longer hold")
	return accepted_count

# Sums one poll's answer into the perf channel's counts (`TERRAIN-41`).
func _note_poll_perf(result: Dictionary) -> void:
	for key: String in ["completed_count", "failed_count", "emitted_count", "stale_ready_count"]:
		_poll_perf["poll_" + key] = int(_poll_perf.get("poll_" + key, 0)) + int(result.get(key, 0))
	_poll_perf["poll_ready_before"] = int(result.get("ready_before_count", 0))
	_poll_perf["poll_requested_before"] = int(result.get("requested_before_count", 0))
	var worker: Dictionary = result.get("worker_perf", {})
	for key: String in worker:
		# The job counts are the latest poll's; the times are summed, the longest run kept.
		var value: float = float(worker[key])
		if key == "run_max_ms":
			value = maxf(value, float(_poll_perf.get("worker_" + key, 0.0)))
		elif not key.begins_with("jobs_"):
			value += float(_poll_perf.get("worker_" + key, 0.0))
		_poll_perf["worker_" + key] = value

# Drops held and requested payloads the streaming core no longer wants: outside its prewarm
# square (the wanted square), and held payloads of built patches. O(held +
# requested payloads), none on a settled frame.
func _prune_patch_payload_cache() -> void:
	_sync_patch_payload_road_generation()
	if patch_payload_ready.is_empty() and patch_payload_requested.is_empty():
		return
	var halo: Vector4i = _stream.get_terrain_halo()
	var outside := func(key: Vector2i) -> bool:
		return key.x < halo.x or key.y < halo.y or key.x > halo.z or key.y > halo.w
	for key_variant in patch_payload_ready.keys():
		var key: Vector2i = key_variant
		if patches.has(key):
			patch_payload_ready.erase(key)
			continue
		if outside.call(key):
			patch_payload_ready.erase(key)
			_stream.terrain_payload(key, 0)
	for key_variant in patch_payload_requested.keys():
		var key: Vector2i = key_variant
		if not patches.has(key) and not resident_patch_lookup.has(key) and outside.call(key):
			patch_payload_requested.erase(key)
			patch_payload_requested_generation.erase(key)
			_prewarm_requests.erase(key)
			_stream.terrain_payload(key, 0)

func _dirty_patch_payloads_ready_for_atomic_upload(keys: Array[Vector2i]) -> bool:
	var all_ready := true
	for key in keys:
		if not patches.has(key):
			continue
		if not _patch_payload_ready_for_key(key):
			all_ready = false
	return all_ready

func _dirty_patch_payloads_renderable_for_atomic_upload(keys: Array[Vector2i]) -> bool:
	for key in keys:
		if not patches.has(key):
			continue
		var patch_data: Dictionary = patch_payload_ready.get(key, {}) as Dictionary
		if patch_data.is_empty():
			return false
	return true

func _stage_dirty_patch_payloads_for_atomic_commit(keys: Array[Vector2i]) -> Dictionary:
	# The land covers first: while one waits for the land cover jobs (`RENDER-40`) nothing else is
	# staged, so a retry next frame stages no height twice.
	var land_covers: Dictionary = {}
	var waiting := false
	for key in keys:
		if not patches.has(key):
			continue
		var prepared: Dictionary = (patch_payload_ready[key] as Dictionary).get("land_cover", {})
		land_covers[key] = _stage_patch_land_cover(key, patches[key], false, prepared)
		waiting = waiting or (land_covers[key] as Dictionary).is_empty()
	if waiting:
		if _build_perf:
			_land_cover_perf[2] += 1
		return {"valid": false, "stages": {}}
	var stages: Dictionary = {}
	for key in keys:
		if not patches.has(key):
			continue
		var patch_data: Dictionary = patch_payload_ready[key] as Dictionary
		var expected_generation := int(dirty_patch_payload_generations.get(key, -1))
		var stage := _stage_terrain_patch_update(
			key,
			patch_data,
			expected_generation,
			_terrain_patch_payload_render_step_mm(key),
			land_covers[key]
		)
		if stage.is_empty():
			return {"valid": false, "stages": {}}
		stages[key] = stage
	return {"valid": true, "stages": stages}

func _terrain_patch_stage_matches_target(key: Vector2i, stage: Dictionary) -> bool:
	if not bool(stage.get("valid", false)) or not patches.has(key):
		return false
	var patch: Dictionary = patches[key]
	var patch_node: MeshInstance3D = patch.get("node", null) as MeshInstance3D
	return (
		patch_node != null
		and is_instance_valid(patch_node)
		and int(stage.get("patch_node_id", 0)) == patch_node.get_instance_id()
		and typeof(stage.get("patch_data", null)) == TYPE_DICTIONARY
		and stage.get("height_image", null) is Image
		and stage.get("height_texture", null) is ImageTexture
		and stage.has("mask_image")
		and typeof(stage.get("land_cover", null)) == TYPE_DICTIONARY
		and simulation_node.is_vegetation_land_cover_current(key, stage["land_cover"]["generations"])
		and stage.get("terrain_mesh", null) is Mesh
	)

func _terrain_patch_payload_is_stageable(
	key: Vector2i,
	patch_data: Dictionary,
	expected_generation: int,
	expected_render_step_mm: int
) -> bool:
	if not patches.has(key):
		return false
	var patch: Dictionary = patches[key]
	if (
		not (patch.get("node", null) is MeshInstance3D)
		or not (patch.get("material", null) is ShaderMaterial)
		or not (patch.get("height_image", null) is Image)
		or not (patch.get("height_texture", null) is ImageTexture)
	):
		return false
	if (
		typeof(patch_data.get("patch_x", null)) != TYPE_INT
		or typeof(patch_data.get("patch_z", null)) != TYPE_INT
		or int(patch_data["patch_x"]) != key.x
		or int(patch_data["patch_z"]) != key.y
		or typeof(patch_data.get("surface_generation", null)) != TYPE_INT
		or int(patch_data["surface_generation"]) != expected_generation
		or typeof(patch_data.get("render_step_mm", null)) != TYPE_INT
		or int(patch_data["render_step_mm"]) != expected_render_step_mm
	):
		return false
	for field in [
		"sample_width",
		"sample_height",
		"texture_width",
		"texture_height",
		"inner_offset_x",
		"inner_offset_z",
	]:
		if typeof(patch_data.get(field, null)) != TYPE_INT:
			return false
	var sample_width := int(patch_data["sample_width"])
	var sample_height := int(patch_data["sample_height"])
	var texture_width := int(patch_data["texture_width"])
	var texture_height := int(patch_data["texture_height"])
	var inner_offset_x := int(patch_data["inner_offset_x"])
	var inner_offset_z := int(patch_data["inner_offset_z"])
	if (
		sample_width < 2
		or sample_height < 2
		or texture_width <= 0
		or texture_height <= 0
		or inner_offset_x < 0
		or inner_offset_z < 0
		or inner_offset_x + sample_width > texture_width
		or inner_offset_z + sample_height > texture_height
	):
		return false
	for field in ["world_origin_x", "world_origin_z", "world_size_x", "world_size_z"]:
		if not _terrain_numeric_field_is_finite(patch_data, field):
			return false
	if float(patch_data["world_size_x"]) <= 0.0 or float(patch_data["world_size_z"]) <= 0.0:
		return false
	var expected_height_bytes := texture_width * texture_height * 4
	if expected_height_bytes <= 0:
		return false
	if (
		typeof(patch_data.get("height_bytes", null)) != TYPE_PACKED_BYTE_ARRAY
		or (patch_data["height_bytes"] as PackedByteArray).size() != expected_height_bytes
	):
		return false
	return true

func _terrain_numeric_field_is_finite(patch_data: Dictionary, field: String) -> bool:
	var value = patch_data.get(field, null)
	return (typeof(value) == TYPE_FLOAT or typeof(value) == TYPE_INT) and is_finite(float(value))

func _patch_payload_ready_for_key(key: Vector2i) -> bool:
	var expected_render_step_mm := _terrain_patch_payload_render_step_mm(key)
	_sync_patch_payload_road_generation()
	if patch_payload_ready.has(key):
		var ready_patch_data: Dictionary = patch_payload_ready[key] as Dictionary
		if int(ready_patch_data.get("render_step_mm", expected_render_step_mm)) == expected_render_step_mm:
			return true
		patch_payload_ready.erase(key)
	_request_terrain_patch_payload(key, true)
	return false

func _terrain_patch_data_for_key(
	key: Vector2i,
	_include_debug: bool = false,
	_allow_async: bool = false
) -> Dictionary:
	var expected_render_step_mm := _terrain_patch_payload_render_step_mm(key)
	_sync_patch_payload_road_generation()
	if patch_payload_ready.has(key):
		var ready_patch_data: Dictionary = patch_payload_ready[key] as Dictionary
		if int(ready_patch_data.get("render_step_mm", expected_render_step_mm)) == expected_render_step_mm:
			patch_payload_ready.erase(key)
			patch_payload_requested.erase(key)
			patch_payload_requested_generation.erase(key)
			_prewarm_requests.erase(key)
			return ready_patch_data
		patch_payload_ready.erase(key)
	_request_terrain_patch_payload(key, patches.has(key))
	return {}

func _terrain_patch_height_bytes(patch_data: Dictionary) -> PackedByteArray:
	return patch_data["height_bytes"] as PackedByteArray

## The mask pages' bytes (`TERRAIN-41` B2's debug view: a layer for every patch of the world,
## allocated at the load, beside the memory target and not counted in it).
func mask_page_bytes() -> int:
	return patch_cols * patch_rows * _mask_layer_size.x * _mask_layer_size.y * 2

func _rebuild_mask_pages(border_texels: int) -> void:
	_mask_pages.clear()
	_mask_layer_size = Vector2i.ONE * (patch_interval_cells + 1 + 2 * border_texels)
	var blank := Image.create(_mask_layer_size.x, _mask_layer_size.y, false, Image.FORMAT_RG8)
	var slots := patch_cols * patch_rows
	for first in range(0, slots, MASK_LAYERS_PER_PAGE):
		var layers: Array[Image] = []
		layers.resize(mini(MASK_LAYERS_PER_PAGE, slots - first))
		layers.fill(blank)
		var page := Texture2DArray.new()
		page.create_from_images(layers)
		_mask_pages.append(page)

## The relief and cliff-reach masks Rust baked from this payload's height samples, one texel per
## heightmap texel. Null for a payload without them (a test fixture built outside the simulation).
func _terrain_patch_mask_image(patch_data: Dictionary) -> Image:
	var width := int(patch_data["texture_width"])
	var height := int(patch_data["texture_height"])
	var bytes: PackedByteArray = patch_data.get("mask_bytes", PackedByteArray())
	if width <= 0 or height <= 0 or bytes.size() != width * height * 2:
		return null
	return Image.create_from_data(width, height, false, Image.FORMAT_RG8, bytes)

# Writes the patch's mask layer and points its material at it; without masks the shader treats the
# patch as flat ground with no cliff.
func _apply_patch_masks(
	key: Vector2i, material: ShaderMaterial, image: Image, texture_width: int, texture_height: int
) -> void:
	_graded_material_changed(key)
	var slot := key.y * patch_cols + key.x
	if (
		image == null or key.x < 0 or key.x >= patch_cols or slot < 0 or slot >= patch_cols * patch_rows
		or image.get_width() > _mask_layer_size.x or image.get_height() > _mask_layer_size.y
	):
		material.set_shader_parameter("terrain_mask_layer", -1.0)
		return
	if image.get_size() != _mask_layer_size:
		# A world-edge patch has fewer samples. Its UVs never reach the padding: the shader samples
		# only the inner samples, inside the border ring.
		var padded := Image.create(_mask_layer_size.x, _mask_layer_size.y, false, Image.FORMAT_RG8)
		padded.blit_rect(image, Rect2i(Vector2i.ZERO, image.get_size()), Vector2i.ZERO)
		image = padded
	var page: Texture2DArray = _mask_pages[slot / MASK_LAYERS_PER_PAGE]
	page.update_layer(image, slot % MASK_LAYERS_PER_PAGE)
	material.set_shader_parameter("terrain_masks", page)
	material.set_shader_parameter("terrain_mask_layer", float(slot % MASK_LAYERS_PER_PAGE))
	material.set_shader_parameter(
		"terrain_mask_uv_scale", Vector2(texture_width, texture_height) / Vector2(_mask_layer_size))

func _terrain_patch_height_stats(patch_data: Dictionary) -> Dictionary:
	var bytes: PackedByteArray = patch_data.get("height_bytes", PackedByteArray())
	return RenderDebug.float_stats(bytes.to_float32_array())

# A built patch's height statistics read back from its texture: the patch keeps no samples
# (`TERRAIN-41` B2). A debug path: the read back waits for the render thread.
func _terrain_patch_texture_height_stats(patch: Dictionary) -> Dictionary:
	var texture: Texture2D = patch.get("height_texture", null) as Texture2D
	var image: Image = texture.get_image() if texture != null else null
	var bytes := image.get_data() if image != null else PackedByteArray()
	return RenderDebug.float_stats(bytes.to_float32_array())

## What a built patch keeps of its payload (`TERRAIN-41` B2): the metadata, without the height,
## mask and land cover bytes, which live on in its textures and mask layer once uploaded. A
## shallow copy: the payload's arrays are shared, never copied. O(fields).
static func _payload_metadata(patch_data: Dictionary) -> Dictionary:
	var kept := patch_data.duplicate()
	for field: String in PAYLOAD_BYTE_FIELDS:
		kept.erase(field)
	return kept

## Drops `image`'s samples once its texture holds them, keeping the object for reuse as an upload
## scratch (a pool's set, a patch's spare): one texel of `format`, the array shared, not allocated.
static func trim_upload_image(image: Image, format: Image.Format) -> void:
	if image != null and not image.is_empty() and image.get_width() * image.get_height() > 1:
		image.set_data(1, 1, false, format, _trimmed_texel)

func _terrain_patch_mesh_from_data(
	patch_data: Dictionary,
	lod_step: int,
	subdivision_factor: int
) -> Mesh:
	return _patch_mesh(
		int(patch_data["sample_width"]),
		int(patch_data["sample_height"]),
		float(patch_data["world_size_x"]),
		float(patch_data["world_size_z"]),
		lod_step,
		subdivision_factor
	)

func _prewarm_regular_terrain_mesh_variants() -> void:
	if patch_interval_cells <= 0 or patch_span_m <= 0.0:
		return
	var sample_count: int = patch_interval_cells + 1
	var lod_steps: Array[int] = [1, 2, 4, 8]
	for lod_step: int in lod_steps:
		_patch_mesh(sample_count, sample_count, patch_span_m, patch_span_m, lod_step, 1)

func _patch_mesh(
	sample_width: int,
	sample_height: int,
	world_size_x: float,
	world_size_z: float,
	lod_step: int,
	subdivision_factor: int
) -> PlaneMesh:
	var mesh_cache_key := _patch_mesh_cache_key(
		sample_width,
		sample_height,
		world_size_x,
		world_size_z,
		lod_step,
		subdivision_factor
	)
	var patch_mesh: PlaneMesh
	if patch_mesh_cache.has(mesh_cache_key):
		patch_mesh = patch_mesh_cache[mesh_cache_key]
	else:
		patch_mesh = PlaneMesh.new()
		patch_mesh.size = Vector2(world_size_x, world_size_z)
		patch_mesh.subdivide_width = _mesh_subdivisions_for_sample_count(
			sample_width,
			lod_step,
			subdivision_factor
		)
		patch_mesh.subdivide_depth = _mesh_subdivisions_for_sample_count(
			sample_height,
			lod_step,
			subdivision_factor
		)
		patch_mesh_cache[mesh_cache_key] = patch_mesh
	return patch_mesh

func _patch_mesh_cache_key(
	sample_width: int,
	sample_height: int,
	world_size_x: float,
	world_size_z: float,
	lod_step: int,
	subdivision_factor: int
) -> String:
	return "%d:%d:%.3f:%.3f:%d:%d" % [
		sample_width,
		sample_height,
		world_size_x,
		world_size_z,
		lod_step,
		subdivision_factor,
	]

func _mesh_subdivisions_for_sample_count(
	sample_count: int,
	lod_step: int,
	subdivision_factor: int
) -> int:
	var interval_count: int = max(0, sample_count - 1)
	var effective_interval_count: int = interval_count * max(1, subdivision_factor)
	var lod_vertex_count: int = max(
		2,
		int(ceili(float(effective_interval_count) / float(max(1, lod_step)))) + 1
	)
	return max(0, lod_vertex_count - 2)

func _mesh_subdivision_factor_for_patch(_key: Vector2i, _sample_step_m: float) -> int:
	# Graded terrain draws a road's patch with its cells, and its PlaneMesh samples the plain base:
	# a finer grid adds only vertices (the water reflection mirrored them, 5.8 M extra primitives on
	# the saved Kuopio paths, TERRAIN-07-D round 8).
	return 1

func _ensure_overlay_texture() -> bool:
	var dims: Vector2 = simulation_node.get_heightmap_size()
	var width := int(dims.x)
	var height := int(dims.y)
	if width <= 0 or height <= 0:
		overlay_image = null
		overlay_texture = null
		return false
	if (
		overlay_image != null
		and overlay_texture != null
		and overlay_image.get_width() == width
		and overlay_image.get_height() == height
	):
		return true

	var image := Image.create(width, height, false, Image.FORMAT_RGBA8)
	if image == null or image.is_empty():
		overlay_image = null
		overlay_texture = null
		return false
	var texture := ImageTexture.create_from_image(image)
	if texture == null:
		overlay_image = null
		overlay_texture = null
		return false
	overlay_image = image
	overlay_texture = texture
	return true

# The image of the view that is open; none is made or held while no view is.
func _update_overlay_texture() -> bool:
	if overlay_mode == 1 or overlay_mode == 2:
		return _update_environment_texture()
	if overlay_mode == 0:
		overlay_image = null
		overlay_texture = null
		return true
	if not _ensure_overlay_texture():
		return false
	var width := overlay_image.get_width()
	var height := overlay_image.get_height()
	var overlay_bytes: PackedByteArray = simulation_node.get_world_deposit_overlay_data()
	if overlay_bytes.is_empty():
		overlay_image.fill(Color(0.0, 0.0, 0.0, 0.0))
	else:
		if overlay_bytes.size() != width * height * 4:
			return false
		overlay_image.set_data(width, height, false, Image.FORMAT_RGBA8, overlay_bytes)
	overlay_texture.update(overlay_image)
	return true

# Smoke or noise (`CIV-02`): a texel a 40 m cell under the view's row of colours, which the shader
# filters between the cells and then colours.
func _update_environment_texture() -> bool:
	var cells: Dictionary = simulation_node.get_environment_image(overlay_mode)
	if cells.is_empty():
		return false
	overlay_image = Image.create_from_data(
		cells["width"], cells["height"], false, Image.FORMAT_RGBA8, cells["pixels"])
	# A day's new levels go into the bound texture; another view or world binds its own.
	if overlay_mode == cached_overlay_mode and overlay_texture != null \
			and Vector2i(overlay_texture.get_size()) == overlay_image.get_size():
		overlay_texture.update(overlay_image)
		return true
	overlay_texture = ImageTexture.create_from_image(overlay_image)
	overlay_world_bounds = cells["bounds"]
	return true

func _bind_overlay(material: ShaderMaterial) -> void:
	material.set_shader_parameter("overlay_mode", overlay_mode)
	material.set_shader_parameter("overlay_texture", overlay_texture)
	material.set_shader_parameter("overlay_world_bounds", overlay_world_bounds)

# Takes the work area masks whose sites changed and binds them everywhere; three revision reads and
# compares a frame otherwise. Pits and peat fields share the extractors' revision.
func _refresh_work_area_masks() -> void:
	var extractors := int(simulation_node.get_coal_pit_overlay_revision())
	var pits: bool = coal_pit_mask.refresh(simulation_node, extractors)
	var peat: bool = peat_field_mask.refresh(simulation_node, extractors)
	if peat:
		_update_peat_strip_table()
	var fields: bool = grain_field_mask.refresh(
		simulation_node, int(simulation_node.get_agriculture_field_overlay_revision()))
	var felled: bool = felled_ground_mask.refresh(
		simulation_node, int(simulation_node.get_felled_ground_revision()))
	if pits or peat or fields or felled:
		_rebind_work_areas()

func _rebind_work_areas() -> void:
	material_revision += 1
	for key in patches.keys():
		_bind_work_areas(patches[key]["material"])
	for material in _backdrop.materials:
		_bind_work_areas(material)

# A render-only grain field (the idle frame benchmark's), shown until a real field changes.
func show_grain_field(texture: ImageTexture, bounds: Vector4) -> void:
	grain_field_mask.texture = texture
	grain_field_mask.world_bounds = bounds
	_rebind_work_areas()

func _bind_work_areas(material: ShaderMaterial) -> void:
	coal_pit_mask.bind(material)
	grain_field_mask.bind(material)
	peat_field_mask.bind(material)
	felled_ground_mask.bind(material)
	material.set_shader_parameter("peat_strip_table", peat_strip_table)

func _update_peat_strip_table() -> void:
	var rows: PackedFloat32Array = simulation_node.get_peat_field_overlay_strip_table()
	var image := Image.create_from_data(
		PEAT_STRIP_ROWS, 1, false, Image.FORMAT_RGBAF, rows.to_byte_array())
	if peat_strip_table == null:
		peat_strip_table = ImageTexture.create_from_image(image)
	else:
		peat_strip_table.update(image)

# The peat strips show another state each game day (terrain_peat.gdshaderinc), and the cut forest
# ground its age (terrain_felled_mask.gdshaderinc).
func _refresh_peat_day(current_day: int) -> void:
	if current_day == cached_peat_day:
		return
	cached_peat_day = current_day
	RenderingServer.global_shader_parameter_set(&"peat_game_day", current_day)

func _refresh_overlay_texture(current_day: int) -> void:
	# Smoke and noise are renewed in the day's last slot, so the new day's first frame shows them;
	# resource deposits use explicit invalidation.
	var environment_day_changed := (
		overlay_mode >= 1 and overlay_mode <= 2 and current_day != cached_overlay_day
	)
	if overlay_mode == cached_overlay_mode and not environment_day_changed:
		return
	var previous_texture := overlay_texture
	if not _update_overlay_texture():
		cached_overlay_mode = -1
		return
	# Updating an existing ImageTexture already updates every material that references it.
	if overlay_mode != cached_overlay_mode or overlay_texture != previous_texture:
		_apply_overlay_mode()
	cached_overlay_mode = overlay_mode
	cached_overlay_day = current_day

func mark_overlay_dirty() -> void:
	cached_overlay_mode = -1

func mark_coal_pit_overlay_dirty() -> void:
	coal_pit_mask.dirty = true

func mark_field_overlay_dirty() -> void:
	grain_field_mask.dirty = true

func _apply_overlay_mode() -> void:
	if graded_tiles != null:
		for key in graded_tiles.resident_keys():
			_graded_material_changed(key)
	for key in patches.keys():
		_bind_overlay(patches[key]["material"])
	for material in _backdrop.materials:
		_bind_overlay(material)

func _ensure_empty_water_texture() -> void:
	if empty_water_texture != null:
		return
	var image := Image.create(2, 2, false, Image.FORMAT_RF)
	image.fill(Color.BLACK)
	empty_water_texture = ImageTexture.create_from_image(image)

func _ensure_grass_textures() -> void:
	if grass_albedo_texture == null:
		grass_albedo_texture = WorldMaterials.load_texture_or_solid(WorldMaterials.GRASS_ALBEDO, Color(0.5, 0.5, 0.5, 1.0))
	if grass_height_texture == null:
		grass_height_texture = WorldMaterials.load_texture_or_solid(WorldMaterials.GRASS_HEIGHT, Color(0.5, 0.5, 0.5, 1.0))
	if coal_albedo_texture == null:
		coal_albedo_texture = WorldMaterials.load_texture_or_solid(TERRAIN_COAL_ALBEDO_PATH, Color(0.04, 0.04, 0.04, 1.0))
	if grain_albedo_texture == null:
		grain_albedo_texture = WorldMaterials.load_texture_or_solid(TERRAIN_GRAIN_ALBEDO_PATH, FIELD_OVERLAY_FALLBACK_COLOR)
	if peat_ground_texture == null:
		peat_ground_texture = WorldMaterials.load_texture_or_solid(TERRAIN_PEAT_GROUND_PATH, Color(0.5, 0.5, 0.5, 1.0))

func _bind_empty_water_texture(patch: Dictionary, material: ShaderMaterial) -> void:
	_graded_material_changed(patch.get("key"))
	var changed: bool = (patch.get("water_texture", null) != empty_water_texture
			or int(patch.get("water_texture_width", 0)) != 2 or int(patch.get("water_texture_height", 0)) != 2
			or int(patch.get("water_inner_offset_x", 0)) != 0 or int(patch.get("water_inner_offset_z", 0)) != 0
			or int(patch.get("water_sample_width", 0)) != 2 or int(patch.get("water_sample_height", 0)) != 2)
	if patch.get("water_texture", null) != empty_water_texture:
		material.set_shader_parameter("watermap", empty_water_texture)
	material.set_shader_parameter("watermap_texture_size", Vector2(2, 2))
	material.set_shader_parameter("watermap_inner_sample_offset_texels", Vector2.ZERO)
	material.set_shader_parameter("watermap_inner_sample_size_texels", Vector2(2, 2))
	patch["water_texture"] = empty_water_texture
	patch["water_texture_width"] = 2
	patch["water_texture_height"] = 2
	patch["water_inner_offset_x"] = 0
	patch["water_inner_offset_z"] = 0
	patch["water_sample_width"] = 2
	patch["water_sample_height"] = 2
	patch["water_depth_nonzero_count"] = 0
	if changed:
		_patch_parameters_changed(patch, WATERMAP_PARAMETERS)

func _queue_all_water_patch_texture_syncs() -> void:
	for key_variant in resident_patch_lookup.keys():
		_queue_water_patch_texture_sync(key_variant as Vector2i)

# Queues `key`'s sync, in the drawn queue when its patch is drawn, else in the background's. A
# queued background entry of a patch drawn since moves ahead into the drawn queue (its old entry
# is skipped when popped), so a shown patch's sync holds the settle. O(1).
func _queue_water_patch_texture_sync(key: Vector2i) -> void:
	var drawn := resident_patch_lookup.has(key)
	if water_texture_sync_lookup.has(key) and (bool(water_texture_sync_lookup[key]) or not drawn):
		return
	water_texture_sync_lookup[key] = drawn
	if drawn:
		water_texture_sync_queue.append(key)
	else:
		water_texture_sync_background.append(key)

func _process_water_patch_texture_sync_queue(
	budget: int,
	collect_perf_stats: bool = false,
	budget_ms: float = PATCH_WATER_TEXTURE_SYNC_BUDGET_MS
) -> Dictionary:
	var perf_stats := _new_water_sync_perf_stats() if collect_perf_stats else {}
	var sync_start_us := Time.get_ticks_usec()
	var processed_count := 0
	var updated_count := 0
	var missing_count := 0
	var depth_nonzero_total := 0
	var remaining_budget := budget
	# The drawn queue first, then the background's, under one count and time budget.
	while remaining_budget > 0 and not (water_texture_sync_queue.is_empty() and water_texture_sync_background.is_empty()):
		if _time_budget_exhausted(sync_start_us, budget_ms, processed_count):
			break
		var drawn := not water_texture_sync_queue.is_empty()
		var key: Vector2i = water_texture_sync_queue.pop_front() if drawn else water_texture_sync_background.pop_front()
		# A background entry whose key moved to the drawn queue, or was synced from there.
		if not drawn and water_texture_sync_lookup.get(key, true):
			continue
		water_texture_sync_lookup.erase(key)
		var depth_nonzero_count := _sync_one_water_patch_texture(key, perf_stats)
		processed_count += 1
		if depth_nonzero_count >= 0:
			updated_count += 1
			depth_nonzero_total += depth_nonzero_count
		else:
			missing_count += 1
		remaining_budget -= 1

	if processed_count > 0 and _terrain_debug_enabled and (_terrain_debug_verbose or MetrumDebug.visual_mode_index("terrain_visual") >= 6):
		_terrain_debug_log(
			"watermap_sync source=water_renderer_texture processed=%d updated=%d missing=%d queued=%d depth_nonzero=%d elapsed_ms=%.3f"
			% [
				processed_count,
				updated_count,
				missing_count,
				water_texture_sync_queue.size() + water_texture_sync_background.size(),
				depth_nonzero_total,
				float(Time.get_ticks_usec() - sync_start_us) / 1000.0,
			]
		)
	if collect_perf_stats:
		perf_stats["water_sync_processed_count"] = float(processed_count)
		perf_stats["water_sync_updated_count"] = float(updated_count)
		perf_stats["water_sync_missing_count"] = float(missing_count)
		perf_stats["water_sync_queued_count"] = float(water_texture_sync_queue.size() + water_texture_sync_background.size())
	return perf_stats

func _new_water_sync_perf_stats() -> Dictionary:
	return {
		"water_sync_fetch": 0.0,
		"water_sync_bytes": 0.0,
		"water_sync_image": 0.0,
		"water_sync_texture": 0.0,
		"water_sync_bind": 0.0,
		"water_sync_metadata": 0.0,
		"water_sync_processed_count": 0.0,
		"water_sync_updated_count": 0.0,
		"water_sync_missing_count": 0.0,
		"water_sync_queued_count": 0.0,
	}

func _sync_one_water_patch_texture(key: Vector2i, perf_stats: Dictionary = {}) -> int:
	var patch: Dictionary = patches.get(key, {})
	if patch.is_empty():
		return -1
	var material: ShaderMaterial = patch["material"]
	var collect_perf_stats := perf_stats.has("water_sync_fetch")
	if water_node == null or not water_node.has_method("get_water_patch_texture_binding"):
		if collect_perf_stats:
			var bind_missing_node_start_us := Time.get_ticks_usec()
			_bind_empty_water_texture(patch, material)
			perf_stats["water_sync_bind"] = (
				float(perf_stats["water_sync_bind"])
				+ float(Time.get_ticks_usec() - bind_missing_node_start_us) / 1000.0
			)
		else:
			_bind_empty_water_texture(patch, material)
		return -1

	var water_binding: Dictionary
	if collect_perf_stats:
		var fetch_start_us := Time.get_ticks_usec()
		water_binding = water_node.get_water_patch_texture_binding(key)
		perf_stats["water_sync_fetch"] = (
			float(perf_stats["water_sync_fetch"])
			+ float(Time.get_ticks_usec() - fetch_start_us) / 1000.0
		)
	else:
		water_binding = water_node.get_water_patch_texture_binding(key)
	if water_binding.is_empty():
		if collect_perf_stats:
			var bind_empty_start_us := Time.get_ticks_usec()
			_bind_empty_water_texture(patch, material)
			perf_stats["water_sync_bind"] = (
				float(perf_stats["water_sync_bind"])
				+ float(Time.get_ticks_usec() - bind_empty_start_us) / 1000.0
			)
		else:
			_bind_empty_water_texture(patch, material)
		return -1

	var water_texture: Texture2D = water_binding.get("texture", null) as Texture2D
	var texture_width := int(water_binding.get("texture_width", 0))
	var texture_height := int(water_binding.get("texture_height", 0))
	var inner_offset_x := int(water_binding.get("inner_offset_x", 0))
	var inner_offset_z := int(water_binding.get("inner_offset_z", 0))
	var sample_width := int(water_binding.get("sample_width", 0))
	var sample_height := int(water_binding.get("sample_height", 0))
	if (
		water_texture == null
		or texture_width <= 0
		or texture_height <= 0
		or sample_width <= 0
		or sample_height <= 0
	):
		if collect_perf_stats:
			var bind_invalid_start_us := Time.get_ticks_usec()
			_bind_empty_water_texture(patch, material)
			perf_stats["water_sync_bind"] = (
				float(perf_stats["water_sync_bind"])
				+ float(Time.get_ticks_usec() - bind_invalid_start_us) / 1000.0
			)
		else:
			_bind_empty_water_texture(patch, material)
		return -1

	if collect_perf_stats:
		var bind_start_us := Time.get_ticks_usec()
		_bind_water_texture_from_binding(
			patch,
			material,
			water_texture,
			texture_width,
			texture_height,
			inner_offset_x,
			inner_offset_z,
			sample_width,
			sample_height
		)
		perf_stats["water_sync_bind"] = (
			float(perf_stats["water_sync_bind"])
			+ float(Time.get_ticks_usec() - bind_start_us) / 1000.0
		)
	else:
		_bind_water_texture_from_binding(
			patch,
			material,
			water_texture,
			texture_width,
			texture_height,
			inner_offset_x,
			inner_offset_z,
			sample_width,
			sample_height
		)

	var depth_nonzero_count := int(water_binding.get("depth_nonzero_count", 0))
	if collect_perf_stats:
		var metadata_start_us := Time.get_ticks_usec()
		patch["water_depth_nonzero_count"] = depth_nonzero_count
		patch["water_world_origin_x"] = float(water_binding.get("world_origin_x", 0.0))
		patch["water_world_origin_z"] = float(water_binding.get("world_origin_z", 0.0))
		patch["water_world_size_x"] = float(water_binding.get("world_size_x", 0.0))
		patch["water_world_size_z"] = float(water_binding.get("world_size_z", 0.0))
		perf_stats["water_sync_metadata"] = (
			float(perf_stats["water_sync_metadata"])
			+ float(Time.get_ticks_usec() - metadata_start_us) / 1000.0
		)
	else:
		patch["water_depth_nonzero_count"] = depth_nonzero_count
		patch["water_world_origin_x"] = float(water_binding.get("world_origin_x", 0.0))
		patch["water_world_origin_z"] = float(water_binding.get("world_origin_z", 0.0))
		patch["water_world_size_x"] = float(water_binding.get("world_size_x", 0.0))
		patch["water_world_size_z"] = float(water_binding.get("world_size_z", 0.0))
	return depth_nonzero_count

func _bind_water_texture_from_binding(
	patch: Dictionary,
	material: ShaderMaterial,
	water_texture: Texture2D,
	texture_width: int,
	texture_height: int,
	inner_offset_x: int,
	inner_offset_z: int,
	sample_width: int,
	sample_height: int
) -> void:
	_graded_material_changed(patch.get("key"))
	var texture_changed: bool = patch.get("water_texture", null) != water_texture
	var texture_layout_changed: bool = (
		int(patch.get("water_texture_width", 0)) != texture_width
		or int(patch.get("water_texture_height", 0)) != texture_height
		or int(patch.get("water_inner_offset_x", 0)) != inner_offset_x
		or int(patch.get("water_inner_offset_z", 0)) != inner_offset_z
		or int(patch.get("water_sample_width", 0)) != sample_width
		or int(patch.get("water_sample_height", 0)) != sample_height
	)
	if texture_changed:
		material.set_shader_parameter("watermap", water_texture)
	if texture_layout_changed:
		material.set_shader_parameter("watermap_texture_size", Vector2(texture_width, texture_height))
		material.set_shader_parameter(
			"watermap_inner_sample_offset_texels",
			Vector2(inner_offset_x, inner_offset_z)
		)
		material.set_shader_parameter(
			"watermap_inner_sample_size_texels",
			Vector2(sample_width, sample_height)
		)
	patch["water_texture"] = water_texture
	patch["water_texture_width"] = texture_width
	patch["water_texture_height"] = texture_height
	patch["water_inner_offset_x"] = inner_offset_x
	patch["water_inner_offset_z"] = inner_offset_z
	patch["water_sample_width"] = sample_width
	patch["water_sample_height"] = sample_height
	if texture_changed or texture_layout_changed:
		_patch_parameters_changed(patch, WATERMAP_PARAMETERS)

func _ensure_border_visuals() -> void:
	if border_skirt_instance == null:
		border_skirt_instance = MeshInstance3D.new()
		border_skirt_instance.name = "TerrainBorderSkirt"
		SceneLightingConfig.apply_shadow_policy(
			border_skirt_instance,
			SceneLightingConfig.SHADOW_NON_RECEIVER,
			"terrain"
		)
		border_skirt_instance.extra_cull_margin = PATCH_EXTRA_CULL_MARGIN_M
		add_child(border_skirt_instance)
	if border_bottom_cap_instance == null:
		border_bottom_cap_instance = MeshInstance3D.new()
		border_bottom_cap_instance.name = "TerrainBorderBottomCap"
		SceneLightingConfig.apply_shadow_policy(
			border_bottom_cap_instance,
			SceneLightingConfig.SHADOW_NON_RECEIVER,
			"terrain"
		)
		border_bottom_cap_instance.extra_cull_margin = PATCH_EXTRA_CULL_MARGIN_M
		add_child(border_bottom_cap_instance)
	if border_skirt_material == null:
		border_skirt_material = ShaderMaterial.new()
		border_skirt_material.shader = BORDER_SKIRT_SHADER
		border_skirt_material.set_shader_parameter("skirt_depth_m", TERRAIN_BORDER_DEPTH_M)
		border_skirt_material.set_shader_parameter("top_color", TERRAIN_BORDER_TOP_COLOR)
		border_skirt_material.set_shader_parameter("mid_color", TERRAIN_BORDER_MID_COLOR)
		border_skirt_material.set_shader_parameter("deep_color", TERRAIN_BORDER_DEEP_COLOR)
		border_skirt_material.set_shader_parameter("rim_color", TERRAIN_BORDER_RIM_COLOR)
		border_skirt_material.set_shader_parameter("topsoil_color", TERRAIN_BORDER_TOPSOIL_COLOR)
		border_skirt_material.set_shader_parameter("band_interval_m", TERRAIN_BORDER_BAND_INTERVAL_M)
		border_skirt_material.set_shader_parameter("band_strength", TERRAIN_BORDER_BAND_STRENGTH)
		border_skirt_material.set_shader_parameter("strata_warp_m", TERRAIN_BORDER_STRATA_WARP_M)
		border_skirt_material.set_shader_parameter("topsoil_depth_m", TERRAIN_BORDER_TOPSOIL_DEPTH_M)
		border_skirt_material.set_shader_parameter("topsoil_strength", TERRAIN_BORDER_TOPSOIL_STRENGTH)
		border_skirt_material.set_shader_parameter("normal_strength", TERRAIN_BORDER_NORMAL_STRENGTH)
		border_skirt_material.set_shader_parameter("contour_minor_interval_m", CONTOUR_MINOR_INTERVAL_M)
		border_skirt_material.set_shader_parameter("contour_major_interval_m", CONTOUR_MAJOR_INTERVAL_M)
		border_skirt_material.set_shader_parameter("contour_minor_color", TERRAIN_BORDER_CONTOUR_MINOR_COLOR)
		border_skirt_material.set_shader_parameter("contour_major_color", TERRAIN_BORDER_CONTOUR_MAJOR_COLOR)
		border_skirt_material.set_shader_parameter("contour_minor_strength", TERRAIN_BORDER_CONTOUR_MINOR_STRENGTH)
		border_skirt_material.set_shader_parameter("contour_major_strength", TERRAIN_BORDER_CONTOUR_MAJOR_STRENGTH)
	if border_bottom_cap_material == null:
		border_bottom_cap_material = StandardMaterial3D.new()
		border_bottom_cap_material.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
		border_bottom_cap_material.disable_receive_shadows = true
		border_bottom_cap_material.albedo_color = TERRAIN_BORDER_BOTTOM_COLOR
		border_bottom_cap_material.cull_mode = BaseMaterial3D.CULL_FRONT
	border_skirt_instance.material_override = border_skirt_material
	border_bottom_cap_instance.material_override = border_bottom_cap_material

func _rebuild_border_skirt() -> void:
	var stage := _stage_terrain_border_update()
	if bool(stage.get("valid", false)):
		_commit_terrain_border_stage(stage)

# The border stage of a dirty batch with a patch on the world's border: none while the border loop
# is the committed one, as an edit inside a border patch leaves it (`RENDER-40`: rebuilding the
# whole skirt then, its validation walk and tangents, cost 5.2-5.6 ms a batch at 30k, and the
# water's border followed the revision). The loop's compare is native, O(border samples).
func _stage_dirty_border_update() -> Dictionary:
	var positions: PackedVector3Array = simulation_node.get_terrain_border_loop()
	if border_skirt_instance != null and positions == border_loop_positions:
		return {}
	return _stage_terrain_border_update(positions)

func _stage_terrain_border_update(positions: PackedVector3Array = PackedVector3Array()) -> Dictionary:
	if positions.is_empty():
		positions = simulation_node.get_terrain_border_loop()
	for position in positions:
		if not is_finite(position.x) or not is_finite(position.y) or not is_finite(position.z):
			return {"valid": false}
	if positions.size() < 4:
		return {
			"valid": true,
			"positions": positions,
			"skirt_mesh": null,
			"bottom_mesh": null,
			"bottom_position": Vector3.ZERO,
			"increment_revision": false,
		}

	var min_edge_y := INF
	for position in positions:
		min_edge_y = min(min_edge_y, position.y)

	var bottom_y := min_edge_y - TERRAIN_BORDER_DEPTH_M
	var surface_tool := SurfaceTool.new()
	surface_tool.begin(Mesh.PRIMITIVE_TRIANGLES)
	var perimeter_u := 0.0
	for index in range(positions.size()):
		var next_index := (index + 1) % positions.size()
		var top_a: Vector3 = positions[index]
		var top_b: Vector3 = positions[next_index]
		var bottom_a := Vector3(top_a.x, bottom_y, top_a.z)
		var bottom_b := Vector3(top_b.x, bottom_y, top_b.z)
		var segment_length := top_a.distance_to(top_b)
		_add_skirt_quad(surface_tool, top_a, top_b, bottom_b, bottom_a, perimeter_u, perimeter_u + segment_length)
		perimeter_u += segment_length

	surface_tool.generate_tangents()
	var skirt_mesh := surface_tool.commit()
	if skirt_mesh == null:
		return {"valid": false}
	var bottom_cap := PlaneMesh.new()
	bottom_cap.size = terrain_world_size
	return {
		"valid": true,
		"positions": positions,
		"skirt_mesh": skirt_mesh,
		"bottom_mesh": bottom_cap,
		"bottom_position": Vector3(0.0, bottom_y, 0.0),
		"increment_revision": true,
	}

func _commit_terrain_border_stage(stage: Dictionary) -> void:
	_ensure_border_visuals()
	border_loop_positions = stage["positions"] as PackedVector3Array
	border_skirt_instance.mesh = stage.get("skirt_mesh", null) as Mesh
	border_skirt_instance.material_override = border_skirt_material
	border_bottom_cap_instance.mesh = stage.get("bottom_mesh", null) as Mesh
	border_bottom_cap_instance.position = stage["bottom_position"] as Vector3
	border_bottom_cap_instance.material_override = border_bottom_cap_material
	if bool(stage.get("increment_revision", false)):
		border_revision += 1

func _add_skirt_quad(
	surface_tool: SurfaceTool,
	top_a: Vector3,
	top_b: Vector3,
	bottom_b: Vector3,
	bottom_a: Vector3,
	u0: float,
	u1: float
) -> void:
	var normal := (top_b - top_a).cross(bottom_a - top_a).normalized()
	_add_skirt_vertex(surface_tool, top_a, normal, Vector2(u0, 0.0))
	_add_skirt_vertex(surface_tool, top_b, normal, Vector2(u1, 0.0))
	_add_skirt_vertex(surface_tool, bottom_b, normal, Vector2(u1, 1.0))
	_add_skirt_vertex(surface_tool, top_a, normal, Vector2(u0, 0.0))
	_add_skirt_vertex(surface_tool, bottom_b, normal, Vector2(u1, 1.0))
	_add_skirt_vertex(surface_tool, bottom_a, normal, Vector2(u0, 1.0))

func _add_skirt_vertex(surface_tool: SurfaceTool, position: Vector3, normal: Vector3, uv: Vector2) -> void:
	surface_tool.set_normal(normal)
	surface_tool.set_uv(uv)
	surface_tool.add_vertex(position)

func _record_terrain_debug_frame(
	delta: float,
	frame_elapsed_ms: float,
	upload_elapsed_ms: float,
	border_elapsed_ms: float,
	water_sync_elapsed_ms: float
) -> void:
	_terrain_debug_elapsed_s += delta
	_terrain_debug_frames += 1
	_terrain_debug_frame_ms_total += frame_elapsed_ms
	_terrain_debug_frame_ms_max = maxf(_terrain_debug_frame_ms_max, frame_elapsed_ms)
	_terrain_debug_upload_ms_total += upload_elapsed_ms
	_terrain_debug_border_ms_total += border_elapsed_ms
	_terrain_debug_water_sync_ms_total += water_sync_elapsed_ms
	if _terrain_debug_elapsed_s < TERRAIN_DEBUG_LOG_INTERVAL_S:
		return

	var frames := maxf(1.0, float(_terrain_debug_frames))
	var camera := get_viewport().get_camera_3d()
	var camera_label := "none"
	if camera != null:
		camera_label = "(%.1f, %.1f, %.1f)" % [
			camera.global_position.x,
			camera.global_position.y,
			camera.global_position.z,
		]
	# Residency and levels are the streaming core's: its counts stand for the old bounds.
	_terrain_debug_log(
		"fps=%d cam=%s resident=%d/%d stream=%s creates=%d removes=%d uploads=%d dirty_batches=%d dirty_patches=%d avg_ms=%.3f max_ms=%.3f upload_ms=%.3f border_ms=%.3f water_sync_ms=%.3f force_full_world=%s force_lod1=%s visual=%d"
		% [
			Engine.get_frames_per_second(),
			camera_label,
			resident_patch_lookup.size(),
			patch_cols * patch_rows,
			str(_stream.get_terrain_patch_counts()),
			_terrain_debug_patch_creates,
			_terrain_debug_patch_removes,
			_terrain_debug_patch_uploads,
			_terrain_debug_dirty_batches,
			_terrain_debug_dirty_patch_total,
			_terrain_debug_frame_ms_total / frames,
			_terrain_debug_frame_ms_max,
			_terrain_debug_upload_ms_total / frames,
			_terrain_debug_border_ms_total / frames,
			_terrain_debug_water_sync_ms_total / frames,
			str(_terrain_force_full_world),
			str(_terrain_force_lod1),
			MetrumDebug.visual_mode_index("terrain_visual"),
		]
	)
	_reset_terrain_debug_counters()

func _reset_terrain_debug_counters() -> void:
	_terrain_debug_elapsed_s = 0.0
	_terrain_debug_frames = 0
	_terrain_debug_frame_ms_total = 0.0
	_terrain_debug_frame_ms_max = 0.0
	_terrain_debug_upload_ms_total = 0.0
	_terrain_debug_border_ms_total = 0.0
	_terrain_debug_water_sync_ms_total = 0.0
	_terrain_debug_patch_creates = 0
	_terrain_debug_patch_removes = 0
	_terrain_debug_patch_uploads = 0
	_terrain_debug_dirty_batches = 0
	_terrain_debug_dirty_patch_total = 0

func _terrain_debug_log(message: String) -> void:
	if _terrain_debug_enabled:
		MetrumDebug.log("terrain", message)
