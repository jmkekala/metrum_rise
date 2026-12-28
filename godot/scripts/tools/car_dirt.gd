# SPDX-License-Identifier: GPL-3.0-or-later
## How dirty each driven vehicle is, 0 to 1, and with what. Roads dirty it slowly, soft ground fast.
## It never fades by itself: only `wash` takes it off. Kept per vehicle, in the settings too, so a car is
## as dirty the next day as it was left.
extends RefCounted

const GameSettings := preload("res://scripts/core/game_settings.gd")

## Ground (get_drive_ground) to how dirty it can make a car, the metres that take a clean one there,
## and the colour, linear.
const EARTH := Color(0.165, 0.112, 0.062)
const MUD := Color(0.095, 0.060, 0.034)
const SAND := Color(0.340, 0.265, 0.175)
const DUST := Color(0.170, 0.145, 0.115)
const GROUNDS: Dictionary[String, Array] = {
	"road": [0.45, 12000.0, DUST], "yard": [0.45, 6000.0, DUST], "gravel": [0.55, 2500.0, DUST],
	"verge": [0.6, 200.0, EARTH], "kept_lawn": [0.6, 200.0, EARTH], "lawn": [0.6, 160.0, EARTH],
	"meadow": [0.65, 60.0, EARTH], "clearcut": [1.0, 20.0, MUD], "beach": [1.0, 35.0, SAND],
	"lakeshore": [1.0, 12.0, MUD], "water": [1.0, 8.0, MUD]}
## Every forest and mire.
const WILD := [1.0, 12.0, MUD]
const FRESH := 0.15
## How much faster than a middling street the dirtiest one soils a car, and how much slower a swept one.
const DIRTY_STREET := 2.0
const SWEPT_STREET := 0.25

var _levels: Dictionary[String, float] = {}
var _tints: Dictionary[String, Color] = {}


## As they were left.
func recall() -> void:
	var kept: Dictionary = GameSettings.get_value("drive", "dirt", {})
	for id: String in kept:
		_levels[id] = kept[id][0]
		_tints[id] = kept[id][1]


## Writes them down.
func keep() -> void:
	var kept := {}
	for id in _levels:
		kept[id] = [_levels[id], tint(id)]
	GameSettings.set_value("drive", "dirt", kept)


func level(id: String) -> float:
	return _levels.get(id, FRESH)


func tint(id: String) -> Color:
	return _tints.get(id, DUST)


## Vehicle `id` rolled `metres` over `ground`; a street is itself dirty by `street`, 0 swept to 1.
func roll(id: String, ground: String, metres: float, street := 0.5) -> void:
	if ground == "road":
		metres *= lerpf(SWEPT_STREET, 1.0, street * 2.0) if street < 0.5 else lerpf(1.0, DIRTY_STREET, street * 2.0 - 1.0)
	var made: Array = GROUNDS.get(ground, WILD)
	var now := level(id)
	var gain := minf(absf(metres) * made[0] / made[1], made[0] - now)
	if gain <= 0.0:
		return
	_levels[id] = now + gain
	# New dirt lies over the old.
	_tints[id] = tint(id).lerp(made[2], minf(2.0 * gain / (now + gain), 1.0))


## Takes `share` of all dirt off vehicle `id`; at 1 it is clean.
func wash(id: String, share: float) -> void:
	_levels[id] = level(id) * (1.0 - clampf(share, 0.0, 1.0))


## Shows it on the vehicle's own mesh, clean up to its Z `washed_to`; a model without a close-up takes no notice.
func show(id: String, mesh: Mesh, washed_to := -INF) -> void:
	for i in mesh.get_surface_count():
		var material := mesh.surface_get_material(i) as ShaderMaterial
		if material != null:
			material.set_shader_parameter("car_dirt", level(id))
			material.set_shader_parameter("car_dirt_tint", tint(id))
			material.set_shader_parameter("car_washed_to", clampf(washed_to, -100.0, 100.0))
