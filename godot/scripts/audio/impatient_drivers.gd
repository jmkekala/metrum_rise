# SPDX-License-Identifier: GPL-3.0-or-later

## Drivers whom the player's standing car holds up (docs/traffic.md "Road bodies"): soon the one
## behind it gives a short toot, then two or a longer one, with pauses that differ each time.
## They pass by themselves when the other side is free. drive_mode.gd owns it.
##
## Rust methods called: get_driver_held_up()
extends AudioStreamPlayer3D

const SOUND := "world.drive.car_horn"
const HEAVY_SOUND := "world.drive.truck_horn"
const LEVEL_DB := -6.0
const HEAR_M := 12.0
const ASK_S := 0.25
# The patience before the first toot, and the pause to the next.
const PATIENCE_S := Vector2(1.5, 3.0)
const PAUSE_S := Vector2(3.0, 6.0)
const TOOT_S := 0.22
const LONG_S := 0.7
const GAP_S := 0.16

var toots := 0

var _simulation: Object
# The horn that is loaded.
var _loaded := ""
var _heavy := false
var _ask_s := 0.0
var _until_s := 0.0
# What is left of the call: seconds of horn and of silence in turn, the horn first.
var _call: Array[float] = []


func _init(simulation: Object) -> void:
	name = "ImpatientDrivers"
	bus = &"World"
	unit_size = HEAR_M
	attenuation_model = AudioStreamPlayer3D.ATTENUATION_INVERSE_DISTANCE
	_simulation = simulation
	calm()


## Nobody waits any more.
func calm() -> void:
	toots = 0
	_until_s = randf_range(PATIENCE_S.x, PATIENCE_S.y)
	_call.clear()
	if playing:
		stop()


## `patient` while the player's vehicle has work where it stands.
func advance(delta: float, patient: bool) -> void:
	_sound(delta)
	_ask_s -= delta
	if _ask_s > 0.0:
		return
	_ask_s = ASK_S
	if patient:
		calm()
		return
	var held: Variant = _simulation.get_driver_held_up()
	if held is bool:
		return
	if held.is_empty():
		if _call.is_empty():
			calm()
		return
	hear(held)


## Someone at the first three of `held` has waited for the fourth, in seconds; the last is 1 in a lorry.
func hear(held: PackedFloat32Array) -> void:
	position = Vector3(held[0], held[1] + 1.0, held[2])
	if held[3] < _until_s or not _call.is_empty():
		return
	_heavy = held.size() > 4 and held[4] > 0.5
	_until_s = held[3] + randf_range(PAUSE_S.x, PAUSE_S.y)
	if toots == 0:
		_call = [TOOT_S]
	elif randf() < 0.6:
		_call = [TOOT_S, GAP_S, TOOT_S * 1.4]
	else:
		_call = [LONG_S]
	toots += 1


## Somebody at `at` was run into: one long call at once.
func protest(at: Vector3, heavy: bool) -> void:
	position = at + Vector3.UP
	_heavy = heavy
	if playing:
		stop()
	_call = [LONG_S]


func _sound(delta: float) -> void:
	if _call.is_empty():
		return
	var horn := _call.size() % 2 == 1
	if horn and not playing:
		var wanted := HEAVY_SOUND if _heavy else SOUND
		if _loaded != wanted:
			var sound := get_node_or_null(^"/root/Sound")
			stream = sound.loop_stream(wanted) if sound != null else null
			_loaded = wanted if stream != null else ""
		volume_db = LEVEL_DB
		if stream != null:
			play()
	_call[0] -= delta
	if _call[0] <= 0.0:
		_call.pop_front()
		if playing:
			stop()
