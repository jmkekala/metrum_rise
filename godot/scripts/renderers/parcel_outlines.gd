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
## The parcels of the land being zoned (round F3, `docs/parcels.md` 20.6): while the zoning tool
## drags, Rust cuts the blocks its lines touch as the release will and lays the whole outline mesh
## of each chunk that draws one; the tool hands them on (`parcels_previewed`) and they stand in
## place of the chunks' standing ones until the next preview lands or the drag ends, when the
## standing meshes, kept hidden meanwhile, come back as they were. The stretch itself is a line
## along the curb in the value's colour (`preview_changed`'s `curb`, look 3).
##
## Rust methods called: try_get_parcel_draw_epochs(), try_get_parcel_chunk_states(),
##   try_start_parcel_outlines(), ParcelOutlineJob.try_take(), paint_values(),
##   get_terrain_world_size(), get_zoning_cell_chunk_span()
extends Node3D

const LineDepthShader := preload("res://scripts/shaders/road_tool_line_depth.gdshader")
# The looks by the number Rust gives each outline: colour, width in pixels. The visual choice of
# the early look (19.15): a free parcel plain white, one not zoned fainter, a built one quiet; the
# drag's stretch (round F3) in the value's colour, set per drag.
const LOOKS := [
	[Color(1.0, 1.0, 1.0, 0.85), 2.0],
	[Color(1.0, 1.0, 1.0, 0.4), 1.5],
	[Color(0.1, 0.1, 0.1, 0.3), 1.5],
	[Color(1.0, 1.0, 1.0, 1.0), 4.0],
]
const STRETCH_LOOK := 3
# The shader's palette size (`road_tool_line.gdshaderinc`).
const SHADER_LOOKS := 16
const UPLOADS_PER_FRAME := 2

var simulation_node: Node
## The streaming core holding the zoning ring; found beside the outlines when left unset.
var stream_node: Node
## The zoning tool whose drags show the parcels of the land being zoned; found beside the
## outlines when left unset.
var paint_tool: Node
## Whether the outlines are drawn: the tool that shows them sets it (round X0: the paint tool).
var shown := false
## Chunk meshes built, outlines started in Rust, and revision queries (each over the whole ring).
var uploads := 0
var fetches := 0
var state_queries := 0
## Drag previews shown, and their chunk meshes built (round F3).
var preview_shows := 0
var preview_uploads := 0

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
# The drag's preview: the chunk meshes shown in place of the standing ones, by chunk; the
# stretch's curb line; the values' colours by code.
var _rest_meshes := {}
var _curb: MeshInstance3D = null
var _colours := {}
var _colors := PackedColorArray()

func _ready() -> void:
	top_level = true
	if stream_node == null:
		stream_node = get_node_or_null("../StreamNode")
	if paint_tool == null:
		paint_tool = get_node_or_null("../PaintTool")
	if paint_tool != null:
		paint_tool.parcels_previewed.connect(_on_parcels_previewed)
		paint_tool.preview_changed.connect(_on_drag_answer)
	_span = simulation_node.get_zoning_cell_chunk_span()
	_world = simulation_node.get_terrain_world_size()
	var colors := PackedColorArray()
	var widths := PackedFloat32Array()
	colors.resize(SHADER_LOOKS)
	widths.resize(SHADER_LOOKS)
	for look in range(LOOKS.size()):
		colors[look] = LOOKS[look][0]
		widths[look] = LOOKS[look][1]
	_colors = colors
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
	clear_rest_preview()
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
# result (its revisions), `laid` the job's mesh. Kept hidden while a rest preview stands in its
# place.
func _replace(key: Vector2i, plan: Dictionary, laid: Dictionary) -> void:
	var revision := int(plan.revision)
	var indices: PackedInt32Array = laid.indices
	if revision == 0 or indices.is_empty():
		_remove(key)
		return
	var instance: MeshInstance3D = _meshes.get(key)
	if instance == null:
		instance = _new_instance()
		_meshes[key] = instance
	instance.mesh = _mesh_of(laid)
	instance.visible = not _rest_meshes.has(key)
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

# An outline mesh from Rust's arrays (`vertices`, `uv`, `uv2`, `custom0`, `indices`).
func _mesh_of(laid: Dictionary) -> ArrayMesh:
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = laid.vertices
	arrays[Mesh.ARRAY_TEX_UV] = laid.uv
	arrays[Mesh.ARRAY_TEX_UV2] = laid.uv2
	arrays[Mesh.ARRAY_CUSTOM0] = laid.custom0
	arrays[Mesh.ARRAY_INDEX] = laid.indices
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays, [], {}, Mesh.ARRAY_CUSTOM_R_FLOAT << Mesh.ARRAY_FORMAT_CUSTOM0_SHIFT)
	return mesh

func _new_instance() -> MeshInstance3D:
	var instance := MeshInstance3D.new()
	instance.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	instance.material_override = _material
	add_child(instance)
	return instance

# The drag's answer: its stretch's curb line in the value's colour; a drag that ended shows the
# standing outlines again.
func _on_drag_answer(answer: Dictionary) -> void:
	if not bool(answer.get("active", false)):
		clear_rest_preview()
		return
	if not shown:
		return
	var curb: Dictionary = answer.get("curb", {})
	if _curb == null:
		_curb = _new_instance()
	var indices: PackedInt32Array = curb.get("indices", PackedInt32Array())
	_curb.mesh = null if indices.is_empty() else _mesh_of(curb)
	_set_stretch_colour()

# The value's colour for the stretch's look, from Rust's list of values (read once).
func _set_stretch_colour() -> void:
	if _colours.is_empty():
		for entry in simulation_node.paint_values():
			_colours[int(entry["code"])] = entry["color"]
	var colour: Color = _colours.get(int(paint_tool.value), Color.WHITE)
	if _colors[STRETCH_LOOK] != colour:
		_colors[STRETCH_LOOK] = colour
		_material.set_shader_parameter("colors", _colors)

# The drag's previewed chunk meshes in place of the standing ones, the last preview's dropped. A
# chunk with no parcel left draws an empty mesh: the standing one stays hidden all the same.
func _on_parcels_previewed(laid: Dictionary) -> void:
	if not shown or not paint_tool.preview.get("active", false):
		return
	_clear_preview_meshes()
	preview_shows += 1
	var chunks: PackedInt32Array = laid.chunks
	var meshes: Array = laid.meshes
	for i in range(meshes.size()):
		var key := Vector2i(chunks[2 * i], chunks[2 * i + 1])
		var instance := _new_instance()
		var arrays: Dictionary = meshes[i]
		if not (arrays.indices as PackedInt32Array).is_empty():
			instance.mesh = _mesh_of(arrays)
		_rest_meshes[key] = instance
		var standing: MeshInstance3D = _meshes.get(key)
		if standing != null:
			standing.visible = false
		preview_uploads += 1

## Ends the drag's preview: the standing meshes come back and the curb line goes.
func clear_rest_preview() -> void:
	_clear_preview_meshes()
	if _curb != null:
		_curb.queue_free()
		_curb = null

func _clear_preview_meshes() -> void:
	for key: Vector2i in _rest_meshes.keys():
		_rest_meshes[key].queue_free()
		var standing: MeshInstance3D = _meshes.get(key)
		if standing != null:
			standing.visible = true
	_rest_meshes.clear()

## Whether every ring chunk's outlines have landed: the ring asked, no chunk left to lay and no
## job out (the stills' wait, `docs/agent_tools.md` "Stills"). False while hidden.
func settled() -> bool:
	return shown and _ring_revision != -1 and not _check_ring and _pending.is_empty() and _jobs.is_empty()

## The chunk meshes resident.
func resident_chunks() -> int:
	return _meshes.size()

## The chunks whose drag preview is shown in place of their standing meshes.
func preview_chunks() -> Array:
	return _rest_meshes.keys()

## The drag's curb line mesh, null for none.
func curb_mesh() -> Mesh:
	return _curb.mesh if _curb != null else null

## The mesh drawn for `key`: the drag preview's while one is shown there, else the standing one,
## null for none.
func drawn_mesh(key: Vector2i) -> Mesh:
	var instance: MeshInstance3D = _rest_meshes.get(key, _meshes.get(key))
	return instance.mesh if instance != null else null
