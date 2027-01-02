# SPDX-License-Identifier: GPL-3.0-or-later

## Leaves and grit along the kerbs, and leaves on the sidewalks and the yards' paving, near the player or what the city view looks at, for the street sweeper to take
## (`street_litter.gdshader`). LitterField keeps what lies where and lays out each draw (`RENDER-165`);
## here are the draws. Each street's pieces follow from its number alone, so they lie where they lay
## when the player comes back; the shader knows which of them have been swept. A stretch of a street or a
## square of yard is laid a frame as they come near, and let go of when far.
##
## Rust methods called: LitterField, get_network_render_generation(), get_streets_near(), get_paved_lot()
extends Node3D

const SHADER := preload("res://scripts/shaders/street_litter.gdshader")
const MOVED_M := 8.0
# A leaf on a yard lies along an edge if bare ground is this near.
const BESIDE_M := 0.7

var _city: Object
var _field := LitterField.new()
# The roads the field was laid out for (get_network_render_generation).
var _roads := -1
var _at := Vector3.INF
# By the field's number.
var _draws: Dictionary[int, MultiMeshInstance3D] = {}
var _piece: ArrayMesh


func _init(simulation_node: Object) -> void:
	name = "StreetLitter"
	_city = simulation_node
	var paint := ShaderMaterial.new()
	paint.shader = SHADER
	_piece = leaf()
	_piece.surface_set_material(0, paint)


func follow(at: Vector3) -> void:
	var roads: int = _city.get_network_render_generation() if _city.has_method("get_network_render_generation") else -1
	if _at.distance_to(at) > MOVED_M or roads != _roads:
		# A busy simulation is asked again in the next frame; what lies there stays until then.
		var streets: Variant = _city.get_streets_near(at, LitterField.REACH_M)
		if streets is Dictionary:
			if roads != _roads:
				clear()
				_roads = roads
			_at = at
			for id in _field.choose(at, streets):
				_draws[id].queue_free()
				_draws.erase(id)
	var laid := _field.lay_stretch()
	if laid.is_empty():
		var points := _field.square_points()
		if not points.is_empty():
			laid = _field.lay_square(_city.get_paved_lot(points, BESIDE_M))
	if not laid.is_empty():
		_draw(laid)


## The leaves lying on the square metre at `at`.
func leaves_at(at: Vector2) -> int:
	return _field.leaves_at(at)


## Forgets what lies about; it is laid again on the next follow(), as after every change of a road.
func clear() -> void:
	for draw: MultiMeshInstance3D in _draws.values():
		draw.queue_free()
	_draws.clear()
	_field.clear()
	_at = Vector3.INF


## The menu's pipeline prewarm templates (`RENDER-43`).
static func pipeline_prewarm_surfaces() -> Array:
	var paint := ShaderMaterial.new()
	paint.shader = SHADER
	return [[leaf(), paint]]


## One leaf of 1 m, curled, its stalk to the back; a stone is the same mesh made small and thick.
static func leaf() -> ArrayMesh:
	var rim: Array[Vector3] = [Vector3(0, 0.10, 0.62), Vector3(0.30, 0.16, 0.26), Vector3(0.42, 0.24, -0.02), Vector3(0.24, 0.12, -0.34), Vector3(0, 0.22, -0.62),
		Vector3(-0.24, 0.09, -0.34), Vector3(-0.42, 0.20, -0.02), Vector3(-0.30, 0.20, 0.26)]
	var tool := SurfaceTool.new()
	tool.begin(Mesh.PRIMITIVE_TRIANGLES)
	for i in rim.size():
		var next := rim[(i + 1) % rim.size()]
		var flat := (next - Vector3.ZERO).cross(rim[i]).normalized()
		for corner: Vector3 in [Vector3.ZERO, rim[i], next]:
			tool.set_normal(flat if flat.y > 0.0 else -flat)
			tool.set_color(Color.WHITE)
			tool.add_vertex(corner)
	return tool.commit()


func _draw(laid: Dictionary) -> void:
	var buffer: PackedFloat32Array = laid.buffer
	var pieces := MultiMesh.new()
	pieces.transform_format = MultiMesh.TRANSFORM_3D
	pieces.use_colors = true
	pieces.use_custom_data = true
	pieces.mesh = _piece
	# Twelve numbers of the pose, four of the colour and four of the shader's chances.
	pieces.instance_count = buffer.size() / 20
	pieces.buffer = buffer
	var node := MultiMeshInstance3D.new()
	node.multimesh = pieces
	node.position = laid.from
	node.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	node.visibility_range_end = 130.0
	# The pieces leave the box while they fly.
	node.extra_cull_margin = 4.0
	add_child(node)
	_draws[laid.id] = node
