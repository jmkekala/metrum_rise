# SPDX-License-Identifier: GPL-3.0-or-later

## The smoke over the city's chimneys (docs/economy.md "Chimney smoke", `CIV-07`). Which chimneys smoke,
## how strongly and in what colour comes from the simulation, a 512 m building chunk at a time; the
## shader moves and shades it from the wind and day clocks that are published anyway. At most two draws a
## chunk: the works' plumes, seen from afar, and the thin smoke of homes and small workplaces, seen near.
## A frame without a changed chunk is one question to Rust.
##
## Rust methods called: update_chimney_smoke(), take_chimney_smoke(), get_home_smoke_hours()
extends Node3D

const SHADER := preload("res://scripts/shaders/chimney_smoke.gdshader")
const CHUNK_M := 512.0
## Floats an instance, as Rust packs them.
const STRIDE := 16

## A chunk's draws. By each: the mesh's puffs, the metres from the camera over which the smoke fades out,
## and the furthest a plume reaches from its chimney (a storm at the widest opening).
enum Draw { WORKS, THIN }
const PUFFS: Array[int] = [20, 5]
const FAR_FADE_M: Array[Vector2] = [Vector2(3500.0, 4000.0), Vector2(300.0, 400.0)]
const REACH_M: Array[float] = [1000.0, 20.0]

var simulation_node: Node
# By chunk, a batch a draw; null for one with nothing to draw.
var _chunks: Dictionary[Vector2i, Array] = {}
var _meshes: Array[ArrayMesh] = []


func _init(simulation: Node) -> void:
	name = "ChimneySmoke"
	simulation_node = simulation
	for draw: Draw in Draw.values():
		_meshes.append(_strip(draw))


## What the first smoke draws (pipeline_prewarm.gd).
static func pipeline_prewarm_surfaces() -> Array:
	return [[_strip(Draw.THIN), null]]


func _process(_delta: float) -> void:
	if not simulation_node.update_chimney_smoke():
		return
	for change: Dictionary in simulation_node.take_chimney_smoke():
		_replace(change["chunk"], change["buffer"], change["works"])


# The chunk's smoke from now on: its first `works` instances are works' plumes.
func _replace(chunk: Vector2i, rows: PackedFloat32Array, works: int) -> void:
	var batches: Array = _chunks.get_or_add(chunk, [null, null])
	_fill(batches, Draw.WORKS, rows.slice(0, works * STRIDE))
	_fill(batches, Draw.THIN, rows.slice(works * STRIDE))
	if rows.is_empty():
		_chunks.erase(chunk)


func _fill(batches: Array, draw: Draw, rows: PackedFloat32Array) -> void:
	var batch: MultiMeshInstance3D = batches[draw]
	if rows.is_empty():
		if batch != null:
			batch.free()
		batches[draw] = null
		return
	if batch == null:
		batch = _batch(draw)
		batches[draw] = batch
	batch.multimesh.instance_count = rows.size() / STRIDE
	batch.multimesh.buffer = rows


func _batch(draw: Draw) -> MultiMeshInstance3D:
	var batch := MultiMeshInstance3D.new()
	batch.multimesh = MultiMesh.new()
	batch.multimesh.transform_format = MultiMesh.TRANSFORM_3D
	batch.multimesh.use_custom_data = true
	batch.multimesh.mesh = _meshes[draw]
	batch.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	# The engine knows the chimneys' box, not the plumes'.
	batch.extra_cull_margin = REACH_M[draw]
	# Measured to the middle of that box, which is at most this far from its chimneys.
	batch.visibility_range_end = FAR_FADE_M[draw].y + CHUNK_M * 0.75
	add_child(batch)
	return batch


# A strip of puffs, a quad each: x the side, y the end, z the puff's number (chimney_smoke.gdshader).
static func _strip(draw: Draw) -> ArrayMesh:
	var vertices := PackedVector3Array()
	var indices := PackedInt32Array()
	for puff in PUFFS[draw]:
		for corner: Vector2 in [Vector2(-1, 0), Vector2(1, 0), Vector2(1, 1), Vector2(-1, 1)]:
			vertices.append(Vector3(corner.x, corner.y, puff))
		for corner: int in [0, 1, 2, 0, 2, 3]:
			indices.append(puff * 4 + corner)
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = vertices
	arrays[Mesh.ARRAY_INDEX] = indices
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	mesh.custom_aabb = AABB(-Vector3.ONE, Vector3.ONE * 2.0)
	mesh.surface_set_material(0, _material(draw))
	return mesh


static func _material(draw: Draw) -> ShaderMaterial:
	var material := ShaderMaterial.new()
	material.shader = SHADER
	material.set_shader_parameter("puffs", float(PUFFS[draw]))
	material.set_shader_parameter("far_fade_m", FAR_FADE_M[draw])
	set_hours(material)
	return material


## Gives `material` the homes' rule (chimney_smoke_hours.gdshaderinc).
static func set_hours(material: ShaderMaterial) -> void:
	var hours := SimulationNode.get_home_smoke_hours()
	material.set_shader_parameter("home_days", int(hours[0]))
	material.set_shader_parameter("home_hours", Vector4(hours[1], hours[2], hours[3], hours[4]))
