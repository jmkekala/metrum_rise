# SPDX-License-Identifier: GPL-3.0-or-later

## Coordinates visual refresh after async network mutations (roads, rails, etc.).
##
## The sim thread adds roads/rails asynchronously. Rust decides what of an edit may be shown: once
## a frame this node takes the road and terrain pair (`take_visual_batch`), has its parts built and,
## if the pair is still current, swaps them in together and acknowledges it.
## Centralising the refresh here means adding a new transport mode (rail, etc.) only
## requires wiring that tool's mesh update call in one place.
##
## Rust methods called: take_visual_batch(), is_visual_batch_current(), acknowledge_visual_batch(),
##   take_accepted_pair(), is_network_dirty(), get_network_render_generation()
extends Node

const PerfDebug := preload("res://scripts/core/perf_debug.gd")
const RoadChunkHydration := preload("res://scripts/renderers/road_chunk_hydration.gd")

@onready var simulation_node = $"../SimulationNode"
@onready var terrain = $"../Terrain"
@onready var water = $"../Water"
@onready var road_tool = $"../RoadTool"
@onready var zoning_overlay = $"../ZoningOverlay"
@onready var _stream: Node = get_node_or_null("../StreamNode")
# @onready var rail_tool = $"../RailTool"  # uncomment when RailTool exists

# Read live so the debug console takes effect on the next refresh.
var _road_debug_enabled: bool:
	get:
		return MetrumDebug.is_enabled("road")
# Startup-only: patch geometry dumps also need the road channel.
var _road_geometry_debug_enabled: bool = false
# The pair's parts of this frame, milliseconds (the perf channel).
var _part_ms := {}
# Where the road tool needs its whole network (a load), its chunks stream in nearest first
# through the streaming core instead of in one frame (RENDER-32-P).
var _hydration: Node

const ROAD_PATCH_DEBUG_MAX_DIRTY_PAIRS := 64

func _ready() -> void:
	_road_geometry_debug_enabled = MetrumDebug.startup_mode("road_geometry_dump")
	_road_hydration()

# The hydration's executor, a child made on first use (a renderer outside a scene, as tests build
# it, has no streaming core: its hydration installs every chunk at once).
func _road_hydration() -> Node:
	if _hydration == null:
		_hydration = RoadChunkHydration.new()
		_hydration.name = "RoadChunkHydration"
		_hydration.simulation_node = simulation_node
		_hydration.chunks = road_tool.chunks
		_hydration.stream_node = get_node_or_null("../StreamNode") if is_inside_tree() else null
		add_child(_hydration)
	return _hydration

func _process(_delta: float) -> void:
	var start_us := Time.get_ticks_usec()
	if not _part_ms.is_empty():
		_part_ms = {}
	# After the terrain's process (the scene order): chunks held for a graded edit swap in the
	# frame its batch installed (T61 (2)).
	road_tool.chunks.release_held()
	var pair: PackedInt64Array = simulation_node.take_visual_batch(true)
	if not pair.is_empty():
		var pair_start_us := Time.get_ticks_usec()
		_show_pair(pair)
		# An edit is never split or put off, but what streams after it in this frame yields to it.
		if _stream != null:
			_stream.charge_install(0, float(Time.get_ticks_usec() - pair_start_us))
	elif road_tool.chunks.needs_hydration() and not simulation_node.is_network_dirty():
		if _road_hydration().prepare(int(simulation_node.get_network_render_generation())):
			_hydration.commit()
			road_tool.mark_network_topology_dirty()
	_follow_accepted_pair()
	if PerfDebug.is_enabled():
		PerfDebug.record("network", float(Time.get_ticks_usec() - start_us) / 1000.0, _part_ms)

# Draws a road edit with the ground under it. Every part is built first and nothing drawn is
# touched; after the one check the swaps cannot fail, and Godot draws nothing between them. Until
# then the last pair stays, and the next frame tries again.
func _show_pair(pair: PackedInt64Array) -> void:
	var generation := pair[0]
	var terrain_start_us := Time.get_ticks_usec()
	var ground: Dictionary = terrain.prepare_terrain_visual_update(pair)
	var road_start_us := Time.get_ticks_usec()
	_part_ms["terrain_visuals"] = float(road_start_us - terrain_start_us) / 1000.0
	if ground.is_empty():
		return
	var chunks: Node = road_tool.chunks
	var hydrates: bool = chunks.needs_hydration()
	var staged: bool = (
		_road_hydration().prepare(generation) if hydrates
		else chunks.update(generation, true) == generation
	)
	if staged and simulation_node.is_visual_batch_current():
		terrain.commit_prepared_terrain_visual_update(ground)
		if hydrates:
			_hydration.commit()
		else:
			chunks.commit_staged(generation)
		# rail_tool.update_main_mesh()  # add when RailTool exists
		simulation_node.acknowledge_visual_batch()
	else:
		chunks.discard_staged()
	_part_ms["road_mesh"] = float(Time.get_ticks_usec() - road_start_us) / 1000.0

# What reads the live network follows a pair once the simulation accepted it, in the frame that drew
# it or a later one: the road tool's topology, the no-build overlay. The water looks itself which
# ground was drawn anew (`take_wet_patches_on_new_ground`).
func _follow_accepted_pair() -> void:
	var patches: Variant = simulation_node.take_accepted_pair()
	if patches == null:
		return
	road_tool.mark_network_topology_dirty()
	if zoning_overlay:
		zoning_overlay.mark_no_build_dirty()
	if _road_debug_enabled:
		MetrumDebug.log("road", "refresh dirty_patches=%d %s" % [patches.size() / 2, _part_ms])
		if _road_geometry_debug_enabled:
			_print_road_geometry_patch_debug(patches)

func _print_road_geometry_patch_debug(dirty_terrain_patch_keys: PackedInt32Array) -> void:
	var diagnostic_start_us := Time.get_ticks_usec()
	var dirty_pair_count := int(dirty_terrain_patch_keys.size() / 2)
	MetrumDebug.log(
		"road",
		"road_geometry_patch_debug dirty_patch_pairs=%d"
		% dirty_pair_count
	)
	if dirty_pair_count > ROAD_PATCH_DEBUG_MAX_DIRTY_PAIRS:
		MetrumDebug.log(
			"road",
			"road_patch_debug_skipped dirty_patch_pairs=%d limit=%d reason=too_many_dirty_patches"
			% [dirty_pair_count, ROAD_PATCH_DEBUG_MAX_DIRTY_PAIRS]
		)
		var skipped_ms := float(Time.get_ticks_usec() - diagnostic_start_us) / 1000.0
		MetrumDebug.log("road", "road_geometry_patch_debug_terrain_ms=0.000")
		MetrumDebug.log("road", "road_geometry_patch_debug_water_ms=0.000")
		MetrumDebug.log("road", "road_geometry_patch_debug_zoning_ms=0.000")
		MetrumDebug.log("road", "road_geometry_patch_debug_ms=%.3f" % skipped_ms)
		return
	if terrain and terrain.has_method("road_geometry_debug_patch_lines"):
		var terrain_start_us := Time.get_ticks_usec()
		var terrain_lines: Array = terrain.road_geometry_debug_patch_lines(dirty_terrain_patch_keys)
		for line_variant in terrain_lines:
			MetrumDebug.log("road", String(line_variant))
		var terrain_ms := float(Time.get_ticks_usec() - terrain_start_us) / 1000.0
		MetrumDebug.log("road", "road_geometry_patch_debug_terrain_ms=%.3f" % terrain_ms)
	else:
		MetrumDebug.log("road", "road_geometry_patch_debug_terrain_ms=0.000")
	if water and water.has_method("road_geometry_debug_patch_lines"):
		var water_start_us := Time.get_ticks_usec()
		var water_lines: Array = water.road_geometry_debug_patch_lines(dirty_terrain_patch_keys)
		for line_variant in water_lines:
			MetrumDebug.log("road", String(line_variant))
		var water_ms := float(Time.get_ticks_usec() - water_start_us) / 1000.0
		MetrumDebug.log("road", "road_geometry_patch_debug_water_ms=%.3f" % water_ms)
	else:
		MetrumDebug.log("road", "road_geometry_patch_debug_water_ms=0.000")
	if zoning_overlay and zoning_overlay.has_method("road_geometry_debug_patch_lines"):
		var zoning_start_us := Time.get_ticks_usec()
		var zoning_lines: Array = zoning_overlay.road_geometry_debug_patch_lines(dirty_terrain_patch_keys)
		for line_variant in zoning_lines:
			MetrumDebug.log("road", String(line_variant))
		var zoning_ms := float(Time.get_ticks_usec() - zoning_start_us) / 1000.0
		MetrumDebug.log("road", "road_geometry_patch_debug_zoning_ms=%.3f" % zoning_ms)
	else:
		MetrumDebug.log("road", "road_geometry_patch_debug_zoning_ms=0.000")
	var diagnostic_ms := float(Time.get_ticks_usec() - diagnostic_start_us) / 1000.0
	MetrumDebug.log("road", "road_geometry_patch_debug_ms=%.3f" % diagnostic_ms)
