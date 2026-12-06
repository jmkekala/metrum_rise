# SPDX-License-Identifier: GPL-3.0-or-later

## The outlines of the parcel system's parcels on the ground (`PARCEL-11`, `docs/parcels.md`
## 19.15): free parcels plainly, those not zoned fainter, built ones quiet. Per resident 512 m
## chunk of the zoning ring one mesh of the road tool's depth-tested line quads, a constant width
## on screen, which Rust lays on the graded ground with each line's look; the looks' colours and
## widths are `LOOKS` below. The book's change gates are read each shown frame; chunk revisions
## only when they moved or the ring took chunks; outlines only for chunks whose parcels' or
## ground's revision changed, two started a frame. Rust plans a chunk's outlines under the core
## and lays them on the ground off it, on its background pool (round T2b): the start returns a
## job, polled each frame; the chunk's old mesh stays drawn until the new one lands.
##
## Rust methods called: try_get_parcel_draw_epochs(), try_get_parcel_chunk_states(),
##   try_start_parcel_outlines(), ParcelOutlineJob.try_take(), get_terrain_world_size(),
##   get_zoning_cell_chunk_span()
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
## Chunk meshes built, outlines started in Rust, and revision queries (each over the whole ring).
var uploads := 0
var fetches := 0
var state_queries := 0

var _span := 512.0
var _world := Vector2.ZERO
var _material := ShaderMaterial.new()
var _meshes := {}
var _revisions := {}
var _grounds := {}
var _epoch := PackedInt64Array()
var _ring: Array[Vector2i] = []
var _ring_revision := -1
var _check_ring := true
var _pending: Array[Vector2i] = []
var _pending_revisions := {}
var _pending_grounds := {}
# Chunks being laid: the start's result (`revision`, `ground`, `job`).
var _jobs := {}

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
	_jobs.clear()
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
	var epoch := PackedInt64Array([epochs[0], epochs[2], epochs[3], epochs[4], epochs[5]])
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
		var grounds: PackedInt64Array = result.grounds
		_pending.clear()
		_pending_revisions.clear()
		_pending_grounds.clear()
		for i in range(_ring.size()):
			var key := _ring[i]
			if states[i] != int(_revisions.get(key, 0)) or grounds[i] != int(_grounds.get(key, 0)):
				_pending.append(key)
				_pending_revisions[key] = states[i]
				_pending_grounds[key] = grounds[i]
		# a job laying what the chunk no longer is lands for nothing
		for key: Vector2i in _jobs.keys():
			var job: Dictionary = _jobs[key]
			if not _pending_revisions.has(key) or int(job.revision) != int(_pending_revisions[key]) or int(job.ground) != int(_pending_grounds[key]):
				_jobs.erase(key)
	# A chunk stays pending until its mesh lands: jobs out are polled, and at most
	# `UPLOADS_PER_FRAME` new ones start.
	var started := 0
	var at := 0
	while at < _pending.size():
		var key: Vector2i = _pending[at]
		if _jobs.has(key):
			var laid: Dictionary = _jobs[key].job.try_take()
			if bool(laid.get("ready", false)):
				_replace(key, _jobs[key], laid)
				_jobs.erase(key)
				_pending.remove_at(at)
			else:
				at += 1
			continue
		if int(_pending_revisions[key]) == 0:
			_pending.remove_at(at)
			_remove(key)
			continue
		if started == UPLOADS_PER_FRAME:
			break
		var plan: Dictionary = simulation_node.try_start_parcel_outlines(key.x, key.y)
		if bool(plan.get("busy", true)):
			return
		fetches += 1
		started += 1
		_jobs[key] = plan
		at += 1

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

# The chunk's outline mesh from Rust's arrays, uploaded as they are; `plan` is the start's
# result (its revisions), `laid` the job's mesh.
func _replace(key: Vector2i, plan: Dictionary, laid: Dictionary) -> void:
	var revision := int(plan.revision)
	var indices: PackedInt32Array = laid.indices
	if revision == 0 or indices.is_empty():
		_remove(key)
		return
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = laid.vertices
	arrays[Mesh.ARRAY_TEX_UV] = laid.uv
	arrays[Mesh.ARRAY_TEX_UV2] = laid.uv2
	arrays[Mesh.ARRAY_CUSTOM0] = laid.custom0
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
	_grounds[key] = int(plan.ground)
	uploads += 1

func _remove(key: Vector2i) -> void:
	_revisions.erase(key)
	_grounds.erase(key)
	_jobs.erase(key)
	var instance: MeshInstance3D = _meshes.get(key)
	if instance != null:
		instance.queue_free()
		_meshes.erase(key)

## The chunk meshes resident.
func resident_chunks() -> int:
	return _meshes.size()
