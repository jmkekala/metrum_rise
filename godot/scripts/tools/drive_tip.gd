# SPDX-License-Identifier: GPL-3.0-or-later

## The driven vehicle tipping over its outer wheels (docs/vehicles.md "Drive mode"). On the level the tyres
## let go before it tips; a slope to that side, or a bank its wheels catch on as it slides sideways, can take
## it past its balance. It then lies on its side a while and rocks back onto its wheels.
extends RefCounted

enum Now {NOTHING, ON_ITS_SIDE, ON_ITS_WHEELS}

const GRAVITY := 9.81
# The weight's height, a share of the vehicle's.
const WEIGHT_UP := 0.42
# The tyres' pull reaches this share of what would tip it on the level.
const TYRES_TIP := 0.8
# Wheels sliding sideways this fast catch on ground that rises this much steeper than what they stood on a
# moment before; at the second steepness they stop dead. Tipped this far they have left the ground.
const TRIPS_FROM_MPS := 5.0
const TRIP_SLOPE := Vector2(0.07, 0.2)
const LEFT_GROUND := 0.2
# Leaning more than this it does not drive, and the ground holds it back, m/s².
const HELPLESS := 0.35
const SCRAPES_MSS := 6.0
const LIES_S := 1.6
const RIGHTS_MSS := 3.2
const RIGHTS_MOST := 2.2

## How far it is tipped, radians: to its right above zero.
var angle := 0.0
var rate := 0.0
## How fast the last fall ended, m/s.
var fell_mps := 0.0

var _side := 1.0
var _lies_s := 0.0
var _rights := false


func reset() -> void:
	angle = 0.0
	rate = 0.0
	_lies_s = 0.0
	_rights = false


## Whether it is too far over to be driven.
func is_helpless() -> bool:
	return absf(angle) > HELPLESS


## The wheels of a vehicle `size` long, wide and high, `slides` m/s to its right, meet ground that rises
## `slope` to the right more than what it stands on.
func trip(size: Vector3, track: float, slides: float, slope: float) -> void:
	var rises := slope * signf(slides)
	if absf(slides) < TRIPS_FROM_MPS or rises < TRIP_SLOPE.x or absf(angle) > LEFT_GROUND \
			or (angle != 0.0 and signf(angle) != signf(slides)):
		return
	var up := size.z * WEIGHT_UP
	_side = signf(slides)
	var caught := absf(slides) * up / _inertia(size, track) * clampf(inverse_lerp(TRIP_SLOPE.x, TRIP_SLOPE.y, rises), 0.0, 1.0)
	rate = maxf(rate * _side, caught) * _side


## `lean` is the ground's to the right, `pull` the tyres' to the left in m/s², `mps` the speed.
func advance(delta: float, size: Vector3, track: float, lean: float, pull: float, mps: float) -> Now:
	var up := size.z * WEIGHT_UP
	var out := track * 0.5
	if angle == 0.0 and rate == 0.0:
		_side = 1.0 if pull >= 0.0 else -1.0
	var tipped := angle * _side
	var turning := rate * _side
	var over := tipped + lean * _side
	if tipped >= PI * 0.5 and not _rights:
		_lies_s += delta
		_rights = _lies_s > LIES_S and absf(mps) < 0.5
		return Now.NOTHING
	var most := TYRES_TIP * GRAVITY * out / up
	var push := clampf(pull * _side, -most, most) * (1.0 - smoothstep(0.3, 0.8, tipped))
	var speeds_up := (push * (up * cos(over) + out * sin(over)) - GRAVITY * (out * cos(over) - up * sin(over))) / _inertia(size, track)
	if _rights and over > atan2(out, up):
		speeds_up = -RIGHTS_MSS
	turning += speeds_up * delta
	if _rights:
		turning = maxf(turning, -RIGHTS_MOST)
	tipped += turning * delta
	var now := Now.NOTHING
	if tipped <= 0.0:
		fell_mps = -turning * track
		if angle != 0.0:
			now = Now.ON_ITS_WHEELS
		reset()
		return now
	if tipped >= PI * 0.5 and not _rights:
		tipped = PI * 0.5
		fell_mps = turning * up * 2.0
		turning = 0.0
		_lies_s = 0.0
		now = Now.ON_ITS_SIDE
	angle = tipped * _side
	rate = turning * _side
	return now


## The place `at` of a vehicle standing on its wheels, tipped.
func tip(at: Transform3D, size: Vector3, track: float) -> Transform3D:
	if angle == 0.0:
		return at
	var edge := Vector3(signf(angle) * track * 0.5, 0.0, 0.0)
	# Its side is wider than its wheels and does not sink into the ground.
	var lift := Vector3.UP * maxf(size.y - track, 0.0) * 0.5 * absf(sin(angle))
	var turned := Basis(Vector3.BACK, -angle)
	return Transform3D(at.basis * turned, at * (edge - turned * edge) + lift)


# What turning it over its outer wheels takes, for each kg.
func _inertia(size: Vector3, track: float) -> float:
	var up := size.z * WEIGHT_UP
	return up * up + track * track * 0.25 + (size.y * size.y + size.z * size.z) / 12.0
