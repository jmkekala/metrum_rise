# SPDX-License-Identifier: GPL-3.0-or-later

## How the right stick turns the view, the same in a car, in the air and on foot: finely near the
## middle, and gathering speed instead of leaping off.
extends RefCounted

# How much finer a small push is, and how fast the view gathers speed, 1/s.
const FINENESS := 2.0
const EASE := 3.2
# Let go, a view that stays where it is stops this fast, 1/s.
const STOP := 25.0
# How far up the view tilts in the end, and how much wider it is there, so a tall house fits.
const MOST_UP := 0.95
const UP_WIDER_DEG := 24.0
# Below this pitch the camera swings round what it follows; above it the eye stays and only tilts.
const TILTS_FROM := -0.1

var _speed := Vector2.ZERO


## A stick's push made finer near the middle, its way kept.
static func bend(stick: Vector2) -> Vector2:
	stick = stick.limit_length(1.0)
	return stick * pow(stick.length(), FINENESS - 1.0)


## The pitch the camera looks at, for a player who asks for `wanted` when the eye behind them can only
## swing to `orbit` before it meets the ground.
static func tilted(wanted: float, orbit: float) -> float:
	return orbit + maxf(wanted - maxf(orbit, TILTS_FROM), 0.0)


## How much wider the view is at `pitch`, degrees.
static func wider(pitch: float) -> float:
	return UP_WIDER_DEG * smoothstep(0.0, 0.8, pitch)


## CameraNode's view from the eye that swings round `pivot` to `orbit`, looking at `pitch` instead.
static func view(pivot: Vector3, yaw: float, orbit: float, pitch: float, distance: float) -> PackedFloat32Array:
	var at := pivot + (_back(yaw, orbit) - _back(yaw, pitch)) * distance
	return PackedFloat32Array([at.x, at.y, at.z, yaw, pitch, distance, 0.0])


static func _back(yaw: float, pitch: float) -> Vector3:
	return Vector3(sin(yaw) * cos(pitch), -sin(pitch), cos(yaw) * cos(pitch))


func reset() -> void:
	_speed = Vector2.ZERO


## The view on its way from `at` to `goal`, starting and arriving gently: a spring at its critical
## damping, exact at any step.
func towards(at: Vector2, goal: Vector2, delta: float) -> Vector2:
	var off := at - goal
	var drift := (_speed + off * EASE) * delta
	var fade := exp(-EASE * delta)
	_speed = (_speed - drift * EASE) * fade
	return goal + (off + drift) * fade


## The turn of one step for a view that goes on turning while the stick is held, at most `rate` rad/s.
func turning(stick: Vector2, rate: Vector2, delta: float) -> Vector2:
	var wanted := bend(stick) * rate
	_speed = _speed.lerp(wanted, 1.0 - exp(-(EASE if wanted.length() > _speed.length() else STOP) * delta))
	return _speed * delta
