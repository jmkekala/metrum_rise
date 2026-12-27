# SPDX-License-Identifier: GPL-3.0-or-later

## What the driven car's own body is heard doing (docs/sound.md "The driven vehicle"): springs that take a
## bump and let go, creaks as it twists, and the floor that strikes the ground or drags over it. Read from
## how the body moves on its springs and what stands under its floor; it changes nothing in the drive.
extends RefCounted

# A bump is over where the springs turn: this deep, in metres, is heard, and this deep is a firm one.
const SOFT_M := 0.018
const FIRM_M := 0.06
# As deep as they go. Meeting that stop faster than this, m/s, the floor strikes the ground.
const FULL_M := 0.11
const STRIKES_MPS := 0.5
# The same spring is not heard again within this time, nor another creak.
const SPRING_REST_S := 0.16
const CREAK_REST_S := 1.1
# A lean or a dive that turns back from this far, in radians, creaks.
const CREAKS_FROM := 0.035
# The floor drags this deep in the ground before it is heard, and this deep in full, in metres.
const RUBS_M := Vector2(0.01, 0.06)
# From this pace on, m/s, and in full from this one.
const RUBS_MPS := Vector2(0.4, 7.0)

## What was heard in the last step: an event's name and its strength, 0 to 1.
var heard: Array[Array] = []
## How hard the floor drags over the ground, 0 to 1.
var rub := 0.0

var _before := Vector3.ZERO
var _speed := Vector3.ZERO
var _spring_rest := 0.0
var _creak_rest := 0.0
var _at_stop := false
var _was_deep := 0.0


## Forgets the last vehicle.
func reset() -> void:
	heard.clear()
	rub = 0.0
	_before = Vector3.ZERO
	_speed = Vector3.ZERO
	_spring_rest = 0.0
	_creak_rest = 0.0
	_at_stop = false
	_was_deep = 0.0


## One step: the body's height, pitch and lean on its `springs`, how deep its floor is `buried` in the
## ground in metres (below zero is clear of it), and the car's `pace` in m/s.
func advance(delta: float, springs: Vector3, buried: float, pace: float) -> void:
	heard.clear()
	if delta <= 0.0:
		_before = springs
		return
	_spring_rest = maxf(_spring_rest - delta, 0.0)
	_creak_rest = maxf(_creak_rest - delta, 0.0)
	var speed := (springs - _before) / delta
	_feel_springs(springs, speed)
	_feel_twist(speed)
	rub = smoothstep(RUBS_M.x, RUBS_M.y, buried) * smoothstep(RUBS_MPS.x, RUBS_MPS.y, pace)
	_before = springs
	_speed = speed


func _feel_springs(springs: Vector3, speed: Vector3) -> void:
	var at_stop := springs.x <= -FULL_M + 0.002
	if at_stop and not _at_stop and -speed.x > STRIKES_MPS:
		heard.append(["body_bottom_out", clampf(-speed.x / 2.5, 0.3, 1.0)])
	_at_stop = at_stop
	# They turn at the bottom of a bump, and at the top after a deep one.
	if _speed.x < 0.0 and speed.x >= 0.0:
		var deep := -_before.x
		if deep > SOFT_M and _spring_rest == 0.0:
			_spring_rest = SPRING_REST_S
			heard.append(["body_spring_firm" if deep > FIRM_M else "body_spring_soft", clampf(deep / (FULL_M if deep > FIRM_M else FIRM_M), 0.2, 1.0)])
		_was_deep = maxf(deep, 0.0)
	elif _speed.x > 0.0 and speed.x <= 0.0:
		if _was_deep > FIRM_M:
			heard.append(["body_rebound", clampf(_was_deep / FULL_M, 0.3, 1.0)])
		_was_deep = 0.0


func _feel_twist(speed: Vector3) -> void:
	if _creak_rest > 0.0:
		return
	for axis: int in [1, 2]:
		if _speed[axis] * speed[axis] < 0.0 and absf(_before[axis]) > CREAKS_FROM:
			_creak_rest = CREAK_REST_S
			heard.append(["body_creak", clampf(absf(_before[axis]) / 0.1, 0.3, 1.0)])
			return
