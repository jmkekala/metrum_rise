# SPDX-License-Identifier: GPL-3.0-or-later

## What the driven vehicle's wheels roll over (docs/sound.md "The driven vehicle"): kerbs, found as
## steps in the ground's height, and the painted lines and zebras near the car.
##
## Rust methods called: get_road_paint()
extends RefCounted

## An axle goes up or down a kerb at `pace` m/s, or a wheel over paint.
signal kerb(pace: float)
signal paint(pace: float)

# Steeper than a slope and lower than a drop: what counts as a kerb.
const LEAST_STEP_M := 0.05
const MOST_STEP_M := 0.4
# An axle's two wheels climb as one within this time.
const AXLE_REST_S := 0.12
# The paint is asked for this far round the car, anew each time it has moved so far.
const PAINT_NEAR_M := 14.0
const PAINT_AGAIN_M := 6.0
# A zebra answers once for each metre across it.
const ZEBRA_STEP_M := 1.0
# Farther in one step the car was put somewhere, not driven.
const JUMP_M := 3.0

var _was := PackedVector3Array()
var _rest := [0.0, 0.0]
var _asked_at := Vector2.INF
var _lines := PackedVector2Array()
var _zebras := PackedVector2Array()
var _zebra_half := 0.0


## Forgets where the wheels were, for a car that is put somewhere or flies.
func lift() -> void:
	_was.clear()


## The wheels' next places: front left and right, then rear. `slope` is the ground's rise for each
## metre ahead.
func roll(delta: float, simulation: Object, wheels: PackedVector3Array, ahead: Vector2, slope: float) -> void:
	for axle in 2:
		_rest[axle] = maxf(_rest[axle] - delta, 0.0)
	var had := _was
	_was = wheels
	if had.is_empty() or delta <= 0.0 or had[0].distance_to(wheels[0]) > JUMP_M:
		return
	var step := Vector2(wheels[0].x - had[0].x, wheels[0].z - had[0].z)
	if step.length_squared() < 1e-6:
		return
	var pace := step.length() / delta
	var rise := slope * step.dot(ahead)
	_ask(simulation, Vector2(wheels[0].x, wheels[0].z))
	for i in 4:
		var jump := absf(wheels[i].y - had[i].y - rise)
		if jump > LEAST_STEP_M and jump < MOST_STEP_M and _rest[i / 2] <= 0.0:
			_rest[i / 2] = AXLE_REST_S
			kerb.emit(pace)
		var from := Vector2(had[i].x, had[i].z)
		var to := Vector2(wheels[i].x, wheels[i].z)
		for k in range(0, _lines.size(), 2):
			if Geometry2D.segment_intersects_segment(from, to, _lines[k], _lines[k + 1]) != null:
				paint.emit(pace)
	for axle in 2:
		var middle := (wheels[axle * 2] + wheels[axle * 2 + 1]) * 0.5
		var before := (had[axle * 2] + had[axle * 2 + 1]) * 0.5
		for k in range(0, _zebras.size(), 2):
			if _bar(Vector2(before.x, before.z), k) != _bar(Vector2(middle.x, middle.z), k):
				paint.emit(pace)


# Which metre across zebra `k` a point is on, -1 beside it.
func _bar(at: Vector2, k: int) -> int:
	var along := _zebras[k + 1] - _zebras[k]
	var off := at - _zebras[k]
	var share := off.dot(along) / maxf(along.length_squared(), 0.01)
	var across := off.cross(along.normalized()) + _zebra_half
	if share < 0.0 or share > 1.0 or across < 0.0 or across > _zebra_half * 2.0:
		return -1
	return int(across / ZEBRA_STEP_M)


func _ask(simulation: Object, at: Vector2) -> void:
	if _asked_at.distance_to(at) < PAINT_AGAIN_M:
		return
	var near: Variant = simulation.get_road_paint(at, PAINT_NEAR_M)
	if near is bool:
		return
	_asked_at = at
	_lines = near["lines"]
	_zebras = near["zebras"]
	_zebra_half = near["zebra_m"] * 0.5
