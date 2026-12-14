# SPDX-License-Identifier: GPL-3.0-or-later

## The no-build lines (`ROAD-110`), shown while the Zoning tool is open.
##
## Rust methods called: try_get_no_building_spawn_lines()
extends MeshInstance3D

const PerfDebug := preload("res://scripts/core/perf_debug.gd")

@onready var simulation_node = $"../SimulationNode"

var _tool_active: float = 0.0
var _tool_active_target: float = 0.0
const FADE_SPEED: float = 6.0

var _no_build_dirty: bool = true

var _no_build_mesh_instance: MeshInstance3D = null

func _ready():
	cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	position = Vector3.ZERO
	visible = false

func _process(delta):
	var frame_start_us := Time.get_ticks_usec() if PerfDebug.is_enabled() else 0
	if abs(_tool_active - _tool_active_target) > 0.001:
		_tool_active = move_toward(_tool_active, _tool_active_target, FADE_SPEED * delta)
	visible = _tool_active > 0.001 or _tool_active_target > 0.0
	var overlay_requested := _overlay_requested()
	var no_build_start_us := Time.get_ticks_usec() if PerfDebug.is_enabled() else 0
	if overlay_requested and _no_build_dirty:
		_no_build_dirty = not _rebuild_no_build_overlay()
	elif _no_build_mesh_instance and not overlay_requested:
		_no_build_mesh_instance.visible = false
	if PerfDebug.is_enabled():
		var now_us := Time.get_ticks_usec()
		PerfDebug.record(
			"zoning",
			float(now_us - frame_start_us) / 1000.0,
			{"no_build": float(now_us - no_build_start_us) / 1000.0}
		)

func mark_no_build_dirty():
	_no_build_dirty = true

func set_tool_active(active: bool):
	_tool_active_target = 1.0 if active else 0.0
	if active:
		visible = true
		_no_build_dirty = true
	elif _no_build_mesh_instance:
		_no_build_mesh_instance.visible = false

func full_refresh():
	_no_build_dirty = true

func _overlay_requested() -> bool:
	return _tool_active > 0.001 or _tool_active_target > 0.0

func road_geometry_debug_patch_lines(_flat_pairs: PackedInt32Array) -> Array[String]:
	return [
		"zoning_overlay visible=%s tool_active=%.3f target=%.3f"
		% [str(visible), _tool_active, _tool_active_target]
	]

func _rebuild_no_build_overlay() -> bool:
	if not _no_build_mesh_instance:
		_no_build_mesh_instance = MeshInstance3D.new()
		_no_build_mesh_instance.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		var mat := ShaderMaterial.new()
		mat.shader = preload("res://scripts/shaders/zoning_lines.gdshader")
		_no_build_mesh_instance.material_override = mat
		add_sibling(_no_build_mesh_instance)

	_no_build_mesh_instance.visible = _tool_active_target > 0.5

	var payload: Dictionary = simulation_node.try_get_no_building_spawn_lines()
	if bool(payload.get("busy", true)):
		return false
	var line_vertices := payload.get("line_vertices", PackedVector3Array()) as PackedVector3Array
	if line_vertices.is_empty():
		_no_build_mesh_instance.mesh = null
		return true

	var im := ImmediateMesh.new()
	im.surface_begin(Mesh.PRIMITIVE_LINES)
	for point in line_vertices:
		im.surface_add_vertex(point)
	im.surface_end()
	_no_build_mesh_instance.mesh = im
	return true
