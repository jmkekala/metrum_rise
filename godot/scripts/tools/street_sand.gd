# SPDX-License-Identifier: GPL-3.0-or-later

## The sand construction sites leave on the street before their gates (docs/vehicles.md "Street cleaning"):
## it grows as the building does, and what a finished site left thins out over a day of the city's
## clock. street_sweeper.gd owns it, the shaders draw the nearest few (`street_sand` in
## street_sweep.gdshaderinc) and swept ground is clean of it as of all else. Nothing is saved.
##
## Rust methods called: get_site_mouths(), get_current_day(), get_day_fraction()
extends RefCounted

const REACH_M := 400.0
const EVERY_S := 0.5
const UNIFORMS: Array[StringName] = [&"street_sand_a", &"street_sand_b", &"street_sand_c", &"street_sand_d"]
# As in the shader: how far along the street it is thickest and where it ends, and the same across.
const ALONG_M := Vector2(3.0, 22.0)
const ACROSS_M := Vector2(2.5, 9.0)
# Under this it does not count as dirt.
const LEAST := 0.12


class Mouth:
	var at: Vector2
	# To the street.
	var out: Vector2
	var amount := 0.0
	# Its site is still there, or the day it was not.
	var is_open := true
	var closed_day := 0.0


var _simulation: Object
var _mouths: Dictionary[Vector2i, Mouth] = {}
var _wait_s := 0.0


func _init(simulation_node: Object) -> void:
	_simulation = simulation_node


## Looks at the sites round `at` now and then. O(sites in the city).
func follow(delta: float, at: Vector3) -> void:
	_wait_s -= delta
	if _wait_s > 0.0 or not _simulation.has_method("get_site_mouths"):
		return
	_wait_s = EVERY_S
	var today: float = _simulation.get_current_day() + _simulation.get_day_fraction()
	var rows: PackedFloat32Array = _simulation.get_site_mouths(at, REACH_M)
	var open: Dictionary[Vector2i, bool] = {}
	for i in range(0, rows.size(), 5):
		var where := Vector2(rows[i], rows[i + 1])
		var key := Vector2i(where.round())
		var mouth: Mouth = _mouths.get_or_add(key, Mouth.new())
		mouth.at = where
		mouth.out = Vector2(rows[i + 2], rows[i + 3])
		mouth.amount = amount_at(rows[i + 4])
		mouth.is_open = true
		open[key] = true
	var here := Vector2(at.x, at.z)
	for key: Vector2i in _mouths.keys():
		var mouth := _mouths[key]
		# One further off than the rows reach may be open still.
		if mouth.is_open and not open.has(key) and mouth.at.distance_to(here) < REACH_M - 60.0:
			mouth.is_open = false
			mouth.closed_day = today
		if not mouth.is_open and _left(mouth, today) <= 0.0:
			_mouths.erase(key)
	_show(here, today)


## How much sand lies at `at`, 0 to 1. O(sites near).
func at_point(at: Vector2) -> float:
	var today: float = _simulation.get_current_day() + _simulation.get_day_fraction() if not _mouths.is_empty() else 0.0
	var most := 0.0
	for mouth: Mouth in _mouths.values():
		var off := at - mouth.at
		var along := absf(off.dot(mouth.out.orthogonal()))
		var across := off.dot(mouth.out)
		if along < ALONG_M.y and across > -3.0 and across < ACROSS_M.y:
			most = maxf(most, _left(mouth, today) * (1.0 - smoothstep(ALONG_M.x, ALONG_M.y, along))
				* (1.0 - smoothstep(ACROSS_M.x, ACROSS_M.y, across)))
	return most if most > LEAST else 0.0


## What a site has put there by the time it is `progress` done.
static func amount_at(progress: float) -> float:
	return smoothstep(0.0, 0.7, progress)


func clear() -> void:
	_mouths.clear()
	_wait_s = 0.0
	for uniform in UNIFORMS:
		RenderingServer.global_shader_parameter_set(uniform, Vector4.ZERO)


func _left(mouth: Mouth, today: float) -> float:
	return mouth.amount if mouth.is_open else mouth.amount * clampf(1.0 - (today - mouth.closed_day), 0.0, 1.0)


func _show(here: Vector2, today: float) -> void:
	var near: Array[Mouth] = []
	near.assign(_mouths.values())
	near.sort_custom(func(a: Mouth, b: Mouth) -> bool:
		return a.at.distance_squared_to(here) < b.at.distance_squared_to(here))
	for i in UNIFORMS.size():
		var value := Vector4.ZERO
		if i < near.size():
			value = Vector4(near[i].at.x, near[i].at.y, atan2(near[i].out.x, near[i].out.y), _left(near[i], today))
		RenderingServer.global_shader_parameter_set(UNIFORMS[i], value)
