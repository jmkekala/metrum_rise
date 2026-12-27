# SPDX-License-Identifier: GPL-3.0-or-later

## Grit, dust and water round a street sweeper's brushes (docs/vehicles.md "Street sweeper"): one
## small mesh whose pieces the shader moves (street_spray.gdshader).
extends MeshInstance3D

const SPRAY := preload("res://scripts/shaders/street_spray.gdshader")
const GRIT := 1100
const DUST := 60
const WATER := 150
const REACH := AABB(Vector3(-6, -1, -8), Vector3(12, 4, 16))
# How fast the clouds follow what lies on the street, 1/s.
const RATE := 5.0

var _paint := ShaderMaterial.new()
var _dirt := 0.0
var _water := 0.0


func _init() -> void:
	name = "StreetSpray"
	_paint.shader = SPRAY
	mesh = pieces()
	material_override = _paint
	custom_aabb = REACH
	cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	visible = false


## `dirt`: the share of the ground under the brushes that is dirty still, times how dirty; `wet`: the
## water is on.
func follow(delta: float, at: Transform3D, velocity: Vector3, dirt: float, wet: bool) -> void:
	var blend := 1.0 - exp(-RATE * delta)
	_dirt = lerpf(_dirt, dirt, blend)
	_water = lerpf(_water, float(wet), blend)
	visible = _dirt > 0.01 or _water > 0.01
	if not visible:
		return
	global_position = at.origin
	_paint.set_shader_parameter("machine", at)
	_paint.set_shader_parameter("velocity", velocity)
	_paint.set_shader_parameter("dirt", _dirt)
	_paint.set_shader_parameter("water", _water)


func stop() -> void:
	_dirt = 0.0
	_water = 0.0
	visible = false


## The menu's pipeline prewarm templates (`RENDER-43`).
static func pipeline_prewarm_surfaces() -> Array:
	var paint := ShaderMaterial.new()
	paint.shader = SPRAY
	return [[pieces(), paint]]


static func pieces() -> ArrayMesh:
	var dice := RandomNumberGenerator.new()
	dice.seed = 5
	var tool := SurfaceTool.new()
	tool.begin(Mesh.PRIMITIVE_TRIANGLES)
	for i in GRIT + DUST + WATER:
		tool.set_color(Color(0.0 if i < GRIT else 0.5 if i < GRIT + DUST else 1.0, 0.0, 0.0))
		tool.set_uv(Vector2(dice.randf(), dice.randf()))
		for corner: Vector2 in [Vector2(-1, -1), Vector2(1, -1), Vector2(1, 1), Vector2(-1, -1), Vector2(1, 1), Vector2(-1, 1)]:
			tool.add_vertex(Vector3(corner.x, corner.y, 0.0))
	return tool.commit()
