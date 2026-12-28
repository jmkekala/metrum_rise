# SPDX-License-Identifier: GPL-3.0-or-later

## What people do at home, heard from the street (`SOUND-01`), a child of `ambience.gd`: now and then a
## dog barks, a door falls to or a mower runs at one of the houses round the camera
## (`world.home.<what>`, `SimulationNode.get_homes_near`).
##
## Each comes from its house, one at a time, more often among many houses. The hour decides what:
## nobody mows at night. Silent from high up, in the rain and while the city is paused.
## Right by a house for one household its lamps are heard switched off (`lamp_off`) as its windows go
## dark, the nearest house's alone.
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
## A lamp is heard this far, in metres, and the next one no sooner than so many seconds later.
const LAMP_REACH_M := 30.0
const LAMP_REST_S := 2.5
## The hours from noon on between which lamps go out, and the most the clock moves on in a frame.
const LAMP_HOURS := Vector2(21.4, 26.6)
const MOST_STEP_H := 0.25

var _sound: Node
var _rest := REST_S.x
var _last := ""
# Where and when lamps go out near by (`get_home_lamps_near`), when they are asked for again, the
# rest after one, and the hour from noon on of the last frame.
var _lamps := PackedVector4Array()
var _ask_lamps_s := 0.0
var _lamp_rest_s := 0.0
var _past_hour := 0.0


func setup(sound: Node) -> void:
	_sound = sound


## One frame with the camera at `eye`, `height` m over the ground, at `hour` with the sun `sun_deg` up; `hushed` in rain or under a rotor.
func live(delta: float, simulation: Node, eye: Vector3, height: float, hour: float, sun_deg: float, hushed: bool) -> void:
	_switch_lamps(delta, simulation, eye, height, hour, sun_deg, hushed)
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


func _switch_lamps(delta: float, simulation: Node, eye: Vector3, height: float, hour: float, sun_deg: float, hushed: bool) -> void:
	var now := hour + 24.0 if hour < 12.0 else hour
	var past := _past_hour
	_past_hour = now
	_lamp_rest_s -= delta
	_ask_lamps_s -= delta
	if hushed or height > LAMP_REACH_M or now < LAMP_HOURS.x or now > LAMP_HOURS.y:
		_lamps.clear()
		return
	if _ask_lamps_s <= 0.0:
		_lamps = simulation.get_home_lamps_near(Vector2(eye.x, eye.z), LAMP_REACH_M, sun_deg)
		_ask_lamps_s = 1.0 if not _lamps.is_empty() else 0.25
	if _lamp_rest_s > 0.0:
		return
	var lamp := lamp_out(_lamps, past, now, eye)
	if lamp.is_finite():
		_lamp_rest_s = LAMP_REST_S
		_sound.play_at("world.home.lamp_off", lamp, linear_to_db(1.0 - lamp.distance_to(eye) / LAMP_REACH_M), FULL_M)


## The nearest of `lamps` to `eye` that went out after `past` and by `now`; infinite for none, and when
## the clock was set.
static func lamp_out(lamps: PackedVector4Array, past: float, now: float, eye: Vector3) -> Vector3:
	var nearest := Vector3.INF
	if now <= past or now - past > MOST_STEP_H:
		return nearest
	var reach := LAMP_REACH_M
	for lamp in lamps:
		var at := Vector3(lamp.x, lamp.y, lamp.z)
		if lamp.w > past and lamp.w <= now and at.distance_to(eye) < reach:
			reach = at.distance_to(eye)
			nearest = at
	return nearest


static func heard_at(hour: float) -> Array:
	return HOURS.keys().filter(func(what: String) -> bool: return hour >= HOURS[what].x and hour < HOURS[what].y)
