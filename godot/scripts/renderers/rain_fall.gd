# SPDX-License-Identifier: GPL-3.0-or-later

## The falling rain round the camera (docs/terrain.md "Weather"): three boxes of drops, near, middle
## and far, one mesh each, that the shader moves (rain_fall.gdshader). [SceneLighting] hands it the rain,
## the wind and the light once a frame; without rain it draws nothing. Seen from high over the city the
## drops fade out and the haze alone shows the rain.
extends Node3D

const FALL := preload("res://scripts/shaders/rain_fall.gdshader")
## A layer's box in metres, its drops, how fast they fall, how wide and how strong they are drawn.
const LAYERS := [
	{"box": Vector3(16, 9, 16), "drops": 5200, "falls": 7.6, "width": 0.0032, "most": 0.36},
	{"box": Vector3(26, 16, 26), "drops": 13000, "falls": 8.4, "width": 0.0052, "most": 0.50},
	{"box": Vector3(76, 34, 76), "drops": 16000, "falls": 9.2, "width": 0.0110, "most": 0.62},
]
## Heights of the eye over the ground between which the drops fade out.
const FADE_HEIGHTS_M := Vector2(30.0, 110.0)
## The wind carries drops this fast in fair weather's wind, and never faster than the cap.
const WIND_MS := 1.7
const MOST_WIND_MS := 6.0
## Drops fall over the ground alone: with the eye this far under it there are none.
const UNDER_M := -0.5

var _materials: Array[ShaderMaterial] = []
# How far each layer has fallen, wrapped at its box; in doubles, as a float forgets a long rain's metres.
var _fallen: Array[PackedFloat64Array] = []


func _init() -> void:
	visible = false
	top_level = true
	for layer: Dictionary in LAYERS:
		var draw := MeshInstance3D.new()
		draw.mesh = _drops(layer["drops"])
		draw.material_override = _paint(layer)
		draw.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		draw.custom_aabb = AABB(layer["box"] * -0.5, layer["box"])
		add_child(draw)
		_materials.append(draw.material_override)
		_fallen.append(PackedFloat64Array([0.0, 0.0, 0.0]))


## The menu's pipeline prewarm templates (`RENDER-43`).
static func pipeline_prewarm_surfaces() -> Array:
	return [[_drops(4), _paint(LAYERS[0])]]


## Moves the rain on. `rain` from 0 to 1, `wind` the way it blows times its strength, `light` the sky's,
## linear, `height_m` the eye's over the ground and `passed_s` of the wind's clock.
func fall(rain: float, wind: Vector2, light: Color, eye: Vector3, height_m: float, passed_s: float) -> void:
	var shown := (1.0 - smoothstep(FADE_HEIGHTS_M.x, FADE_HEIGHTS_M.y, height_m)) if height_m > UNDER_M else 0.0
	visible = rain > 0.0 and shown > 0.0
	if not visible:
		return
	global_position = eye
	var blown := (wind * WIND_MS).limit_length(MOST_WIND_MS)
	for i in LAYERS.size():
		var box: Vector3 = LAYERS[i]["box"]
		var velocity := Vector3(blown.x, -LAYERS[i]["falls"], blown.y)
		for axis in 3:
			_fallen[i][axis] = fposmod(_fallen[i][axis] + velocity[axis] * passed_s, box[axis])
		var paint := _materials[i]
		paint.set_shader_parameter("fallen", Vector3(_fallen[i][0], _fallen[i][1], _fallen[i][2]))
		paint.set_shader_parameter("velocity", velocity)
		paint.set_shader_parameter("sky_light", Vector3(light.r, light.g, light.b))
		paint.set_shader_parameter("shown", shown)


static func _paint(layer: Dictionary) -> ShaderMaterial:
	var paint := ShaderMaterial.new()
	paint.shader = FALL
	paint.set_shader_parameter("box", layer["box"])
	paint.set_shader_parameter("width_m", layer["width"])
	paint.set_shader_parameter("most", layer["most"])
	return paint


static func _drops(count: int) -> ArrayMesh:
	var corners := PackedVector3Array()
	var places := PackedVector2Array()
	var numbers := PackedVector2Array()
	var normals := PackedVector3Array()
	var order := PackedInt32Array()
	var random := RandomNumberGenerator.new()
	random.seed = 41
	for drop in count:
		var place := Vector2(random.randf(), random.randf())
		# A quarter of the drops falls in the lightest rain, all of them in a downpour.
		var number := Vector2(random.randf(), maxf(random.randf() * 1.2 - 0.3, 0.0))
		for corner: Vector2 in [Vector2(-1, 0), Vector2(1, 0), Vector2(1, 1), Vector2(-1, 1)]:
			corners.append(Vector3(corner.x, corner.y, 0.0))
			places.append(place)
			numbers.append(number)
			normals.append(Vector3.UP)
		for index: int in [0, 1, 2, 0, 2, 3]:
			order.append(drop * 4 + index)
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = corners
	arrays[Mesh.ARRAY_NORMAL] = normals
	arrays[Mesh.ARRAY_TEX_UV] = places
	arrays[Mesh.ARRAY_TEX_UV2] = numbers
	arrays[Mesh.ARRAY_INDEX] = order
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	return mesh
