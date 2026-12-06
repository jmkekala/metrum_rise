# SPDX-License-Identifier: GPL-3.0-or-later

## The outlines of the parcel system's parcels on the ground (`PARCEL-11`, `docs/parcels.md`
## 19.15): free parcels plainly, those not zoned fainter, built ones quiet. Per resident 512 m
## chunk of the zoning ring one mesh of the road tool's depth-tested line quads, a constant width
## on screen, which Rust lays on the graded ground with each line's look; the looks' colours and
## widths are `LOOKS` below. The book's change gates are read each shown frame; chunk revisions
## only when they moved or the ring took chunks; outlines only for chunks whose revision changed,
## two a frame.
##
## Rust methods called: try_get_parcel_draw_epochs(), try_get_parcel_chunk_states(),
##   try_get_parcels_in_chunk(), get_terrain_world_size(), get_zoning_cell_chunk_span()
extends Node3D

const LineDepthShader := preload("res://scripts/shaders/road_tool_line_depth.gdshader")
# The looks by the number Rust gives each outline: colour, width in pixels. The visual choice of
# the early look (19.15): a free parcel plain white, one not zoned fainter, a built one quiet.
const LOOKS := [
	[Color(1.0, 1.0, 1.0, 0.85), 2.0],
	[Color(1.0, 1.0, 1.0, 0.4), 1.5],
	[Color(0.1, 0.1, 0.1, 0.3), 1.5],
]
# The shader's palette size (`road_tool_line.gdshaderinc`).
const SHADER_LOOKS := 16
const UPLOADS_PER_FRAME := 2

var simulation_node: Node
## The streaming core holding the zoning ring; found beside the outlines when left unset.
var stream_node: Node
## Whether the outlines are drawn: the tool that shows them sets it (round X0: the paint tool).
var shown := false
## Chunk meshes built, outlines asked of Rust, and revision queries (each over the whole ring).
var uploads := 0
var fetches := 0
var state_queries := 0

var _span := 512.0
var _world := Vector2.ZERO
var _material := ShaderMaterial.new()
var _meshes := {}
var _revisions := {}
var _epoch := PackedInt64Array()
var _ring: Array[Vector2i] = []
var _ring_revision := -1
var _check_ring := true
var _pending: Array[Vector2i] = []
var _pending_revisions := {}

func _ready() -> void:
	top_level = true
	if stream_node == null:
		stream_node = get_node_or_null("../StreamNode")
	_span = simulation_node.get_zoning_cell_chunk_span()
	_world = simulation_node.get_terrain_world_size()
	var colors := PackedColorArray()
	var widths := PackedFloat32Array()
	colors.resize(SHADER_LOOKS)
	widths.resize(SHADER_LOOKS)
	for look in range(LOOKS.size()):
		colors[look] = LOOKS[look][0]
		widths[look] = LOOKS[look][1]
	var none := PackedFloat32Array()
	none.resize(SHADER_LOOKS)
	_material.shader = LineDepthShader
	_material.set_shader_parameter("colors", colors)
	_material.set_shader_parameter("widths_px", widths)
	_material.set_shader_parameter("dashes_px", none)
	_material.set_shader_parameter("gaps_px", none)
	# As the road tool's depth-tested lines.
	_material.render_priority = 8

## Drops every outline and starts again for the current world (a load or a new world).
func full_refresh() -> void:
	for key: Vector2i in _meshes.keys():
		_remove(key)
	_epoch = PackedInt64Array()
	_pending.clear()
	_check_ring = true
	_world = simulation_node.get_terrain_world_size()

func _process(_delta: float) -> void:
	visible = shown
	if not shown:
		return
	_follow_ring()
	var epochs: PackedInt64Array = simulation_node.try_get_parcel_draw_epochs()
	if epochs.is_empty():
		return
	var epoch := PackedInt64Array([epochs[0], epochs[2], epochs[3], epochs[4]])
	if epoch != _epoch or _check_ring:
		var packed := PackedInt32Array()
		for key in _ring:
			packed.append(key.x)
			packed.append(key.y)
		var result: Dictionary = simulation_node.try_get_parcel_chunk_states(packed)
		if bool(result.get("busy", true)):
			return
		state_queries += 1
		_epoch = epoch
		_check_ring = false
		var states: PackedInt64Array = result.states
		_pending.clear()
		_pending_revisions.clear()
		for i in range(_ring.size()):
			if states[i] != int(_revisions.get(_ring[i], 0)):
				_pending.append(_ring[i])
				_pending_revisions[_ring[i]] = states[i]
	var done := 0
	while not _pending.is_empty() and done < UPLOADS_PER_FRAME:
		var key: Vector2i = _pending[0]
		if int(_pending_revisions[key]) == 0:
			_pending.pop_front()
			_remove(key)
			continue
		var payload: Dictionary = simulation_node.try_get_parcels_in_chunk(key.x, key.y)
		if bool(payload.get("busy", true)):
			return
		fetches += 1
		_pending.pop_front()
		done += 1
		_replace(key, payload)

func _follow_ring() -> void:
	var camera := get_viewport().get_camera_3d()
	if stream_node == null or camera == null:
		return
	var revision: int = stream_node.update_zoning_ring(camera.global_position, _span, _world)
	if revision == _ring_revision:
		return
	_ring_revision = revision
	_ring = []
	var pairs: PackedInt32Array = stream_node.get_zoning_ring()
	var resident := {}
	for at in range(0, pairs.size(), 2):
		var key := Vector2i(pairs[at], pairs[at + 1])
		_ring.append(key)
		resident[key] = true
	for key: Vector2i in _meshes.keys():
		if not resident.has(key):
			_remove(key)
	_check_ring = true

# The chunk's outline mesh from Rust's arrays, uploaded as they are.
func _replace(key: Vector2i, payload: Dictionary) -> void:
	var revision := int(payload.revision)
	var indices: PackedInt32Array = payload.indices
	if revision == 0 or indices.is_empty():
		_remove(key)
		return
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = payload.vertices
	arrays[Mesh.ARRAY_TEX_UV] = payload.uv
	arrays[Mesh.ARRAY_TEX_UV2] = payload.uv2
	arrays[Mesh.ARRAY_CUSTOM0] = payload.custom0
	arrays[Mesh.ARRAY_INDEX] = indices
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays, [], {}, Mesh.ARRAY_CUSTOM_R_FLOAT << Mesh.ARRAY_FORMAT_CUSTOM0_SHIFT)
	var instance: MeshInstance3D = _meshes.get(key)
	if instance == null:
		instance = MeshInstance3D.new()
		instance.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		instance.material_override = _material
		add_child(instance)
		_meshes[key] = instance
	instance.mesh = mesh
	_revisions[key] = revision
	uploads += 1

func _remove(key: Vector2i) -> void:
	_revisions.erase(key)
	var instance: MeshInstance3D = _meshes.get(key)
	if instance != null:
		instance.queue_free()
		_meshes.erase(key)

## The chunk meshes resident.
func resident_chunks() -> int:
	return _meshes.size()
