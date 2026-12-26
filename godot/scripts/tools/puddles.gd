# SPDX-License-Identifier: GPL-3.0-or-later

## Gutter water under the player. The bridge reads the same UVs as road_asphalt.
extends RefCounted

const Lighting := preload("res://scripts/core/scene_lighting.gd")

var simulation: Object
# Seeds of the last positive contact distinguish nearby pools without another lookup.
var contact := Vector2.ZERO


func depth_at(point: Vector2) -> float:
	var fill := Lighting.gutter_fill
	if fill <= 0.0 or simulation == null:
		return 0.0
	var g: Vector4 = simulation.get_gutter(point, false)
	if g.z > 0.31 or g.y < 0.0 or g.y > 1.4 or absf(g.x) >= 3.0:
		return 0.0
	var span := (1.1 + 1.3 * g.w) * (0.6 + 0.4 * fill)
	var u := g.x / span
	var bank := (1.28 - 1.85 * g.z) * (0.4 + 0.6 * fill) * (
		1.0 - u*u + 0.065 * sin(g.x * 6.3 + g.w * 20.0) + 0.032 * sin(g.x * 15.7))
	contact = Vector2(g.z, g.w)
	return fill * smoothstep(0.0, 0.12, bank - g.y)


func nearest_drain(point: Vector2) -> Vector3:
	if simulation == null:
		return Vector3.INF
	var p: Vector4 = simulation.get_gutter(point, true)
	return Vector3(p.x, p.y, p.z)
