# SPDX-License-Identifier: GPL-3.0-or-later

## What people do at home, heard from the street (`SOUND-01`), a child of `ambience.gd`: now and then a
## dog barks, a door falls to or a mower runs at one of the houses round the camera
## (`world.home.<what>`, `SimulationNode.get_homes_near`).
##
## Each comes from its house, one at a time, more often among many houses. The hour decides what:
## nobody mows at night. Silent from high up, in the rain and while the city is paused.
extends Node

## Events and the hours of the day between which each may be heard.
const HOURS: Dictionary[String, Vector2] = {
	"dog": Vector2(6.0, 23.0), "door": Vector2(6.0, 23.5), "chores": Vector2(9.0, 20.0),
	"mower": Vector2(10.0, 19.0), "yard": Vector2(7.0, 22.0), "magpie": Vector2(5.0, 20.0)}
## Heard this far, and from this near in full, in metres.
const REACH_M := 90.0
const FULL_M := 14.0
## Seconds between two among MANY houses, and this many times as long by a single one.
const REST_S := Vector2(7.0, 20.0)
const MANY := 6
const ALONE := 3.0
## Nothing is heard from a camera higher over the ground than this.
const HIGH_M := 80.0
const RETRY_S := 2.0

var _sound: Node
var _rest := REST_S.x
var _last := ""


func setup(sound: Node) -> void:
	_sound = sound


## One frame with the camera at `eye`, `height` m over the ground, at `hour`; `hushed` in rain or under a rotor.
func live(delta: float, simulation: Node, eye: Vector3, height: float, hour: float, hushed: bool) -> void:
	_rest -= delta
	if _rest > 0.0:
		return
	_rest = RETRY_S
	if hushed or height > HIGH_M or _sound.simulation_paused():
		return
	var choices := heard_at(hour).filter(func(what: String) -> bool: return what != _last and _sound.bank.events.has("world.home." + what))
	if choices.is_empty():
		return
	var homes: PackedVector3Array = simulation.get_homes_near(Vector2(eye.x, eye.z), REACH_M)
	if homes.is_empty():
		return
	_last = choices.pick_random()
	_sound.play_at("world.home." + _last, homes[randi() % homes.size()], 0.0, FULL_M)
	_rest = randf_range(REST_S.x, REST_S.y) * lerpf(ALONE, 1.0, clampf(float(homes.size()) / MANY, 0.0, 1.0))


static func heard_at(hour: float) -> Array:
	return HOURS.keys().filter(func(what: String) -> bool: return hour >= HOURS[what].x and hour < HOURS[what].y)
