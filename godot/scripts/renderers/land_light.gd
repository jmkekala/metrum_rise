# SPDX-License-Identifier: GPL-3.0-or-later

## Marks the building the inspector shows by light: it and the land it holds keep theirs, and all
## around them gets darker. By night, when dark around dark says little, the land is lit up as well.
## There is no line or colour in it, which would shimmer or cover what it marks.
extends MeshInstance3D

const LandLight := preload("res://scripts/shaders/land_light.gdshader")

# What the light is multiplied by, by day and by night.
const AROUND_DAY := 0.45
const AROUND_NIGHT := 0.4
const LAND_NIGHT := 2.4
# Sun elevations, degrees, between which one goes over into the other.
const DAY_SUN_DEG := 5.0
const NIGHT_SUN_DEG := -5.0
const FADE_S := 0.15
# The edges land_light.gdshader takes.
const MOST_EDGES := 96

var _shown := 0.0


func _init() -> void:
	mesh = QuadMesh.new()
	# It covers the view wherever that looks.
	custom_aabb = AABB(Vector3.ONE * -1e5, Vector3.ONE * 2e5)
	cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	var light := ShaderMaterial.new()
	light.shader = LandLight
	# After the water and glass.
	light.render_priority = Material.RENDER_PRIORITY_MAX
	material_override = light
	visible = false


## Lights the land within `polygons`, each a PackedVector2Array of world x and z.
func show_land(polygons: Array) -> void:
	var total := 0
	for corners: PackedVector2Array in polygons:
		total += corners.size()
	# A field drawn by hand may have more corners than the shader takes.
	var step := maxi(ceili(float(total) / (MOST_EDGES - polygons.size())), 1)
	var edges := PackedVector4Array()
	var bounds := Rect2()
	for corners: PackedVector2Array in polygons:
		for i in range(0, corners.size(), step):
			var a := corners[i]
			var b := corners[i + step if i + step < corners.size() else 0]
			bounds = Rect2(a, Vector2.ZERO) if edges.is_empty() else bounds.expand(a)
			edges.append(Vector4(a.x, a.y, b.x, b.y))
	if edges.is_empty():
		hide_land()
		return
	var light: ShaderMaterial = material_override
	light.set_shader_parameter("count", edges.size())
	light.set_shader_parameter("bounds", Vector4(bounds.position.x, bounds.position.y, bounds.end.x, bounds.end.y))
	edges.resize(MOST_EDGES)
	light.set_shader_parameter("edges", edges)
	visible = true
	_process(0.0)


func hide_land() -> void:
	visible = false
	_shown = 0.0


func _process(delta: float) -> void:
	if not visible:
		return
	_shown = move_toward(_shown, 1.0, delta / FADE_S)
	var night := smoothstep(DAY_SUN_DEG, NIGHT_SUN_DEG, SceneLighting.current_sun_elevation_deg)
	var light: ShaderMaterial = material_override
	light.set_shader_parameter("around", lerpf(1.0, lerpf(AROUND_DAY, AROUND_NIGHT, night), _shown))
	light.set_shader_parameter("land", lerpf(1.0, lerpf(1.0, LAND_NIGHT, night), _shown))
