# SPDX-License-Identifier: GPL-3.0-or-later

## The rider thrown off the e-scooter (docs/vehicles.md "E-scooter"): they fly over the bars, slide on
## their stomach, get up, jog back and step on again, unharmed. scooter.gd starts it and lays the
## scooter down by `lying`. The poses are the figure's own (`WalkerFigure.tumble`).
extends RefCounted

const DriveGround := preload("res://scripts/tools/drive_ground.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const WalkerFigure := preload("res://scripts/tools/walker_figure.gd")

# How far they are thrown, metres: always, and for each m/s; and until when they slide, seconds.
const THROWN_M := 0.9
const THROWN_PER_MPS := 0.2
const SLIDE_S := 0.95
# The ways tried for a clear one, from straight on, and how far the hands reach past the hips.
const WAYS: Array[float] = [0.0, 0.5, -0.5, 1.1, -1.1, 1.7, -1.7, 2.4, -2.4, PI]
const REACH_M := 0.85
const LEAST_M := 0.5
const BODY_M := 0.25
# Nobody is thrown up or down more than this.
const STEP_M := 0.7
const BACK_MPS := 2.4
const MOUNT_S := 0.4
const TIP_S := 0.35
# Beside the deck they step on.
const BESIDE_M := 0.45

var _simulation: Node
var _obstacles: DriveObstacles
var _from := Vector3.ZERO
var _way := Vector2.ZERO
var _thrown := 0.0
var _seconds := 0.0
var _back_s := 0.0
var _y := 0.0
var _held := 0


func _init(simulation: Node, solid: DriveObstacles) -> void:
	_simulation = simulation
	_obstacles = solid


## Throws the rider off at `at`, on along `way` at `speed` m/s, or the nearest way with room.
func begin(at: Vector3, way: Vector2, speed: float) -> void:
	_from = at
	_y = at.y
	_seconds = 0.0
	_held = 0
	_way = way
	_thrown = 0.0
	var wanted := THROWN_M + THROWN_PER_MPS * absf(speed)
	for turned in WAYS:
		var room := _room(way.rotated(turned), wanted)
		if room > _thrown:
			_way = way.rotated(turned)
			_thrown = room
		if _thrown >= LEAST_M:
			break
	_back_s = maxf(_thrown - BESIDE_M, 0.0) / BACK_MPS


## Whether they are back on it after `delta` more seconds.
func advance(delta: float) -> bool:
	_seconds += delta
	return _seconds >= WalkerFigure.TUMBLE_S + _back_s + MOUNT_S


## How far down the scooter lies, 0 to 1: it tips at once and is picked up again.
func lying() -> float:
	var up := WalkerFigure.TUMBLE_S + _back_s
	return smoothstep(0.0, TIP_S, _seconds) * (1.0 - smoothstep(up - TIP_S, up + MOUNT_S * 0.3, _seconds))


## Puts `figure` where the fall has them; `ride` seats them on the scooter, whose place is `deck`.
func place(figure: WalkerFigure, deck: Transform3D, delta: float, ride: Callable) -> void:
	var there := _thrown * (1.0 - pow(1.0 - minf(_seconds / SLIDE_S, 1.0), 2.0))
	var facing := atan2(_way.x, _way.y)
	var back := _seconds - WalkerFigure.TUMBLE_S
	if back < 0.0:
		_hold(figure, 1)
		figure.tumble(_seconds)
		figure.ease_from_held(smoothstep(0.0, 0.2, _seconds))
		var place := _standing(there, facing, delta)
		figure.global_transform = deck.interpolate_with(place, smoothstep(0.0, 0.25, _seconds)) if _seconds < 0.25 else place
		return
	facing += PI * smoothstep(0.0, 0.35, back)
	if back < _back_s:
		_hold(figure, 2)
		there -= back * BACK_MPS
		figure.pose(delta, fposmod(back * BACK_MPS / figure.stride_m(1.0, 0.3), 1.0), 1.0, 0.3)
		figure.ease_from_held(smoothstep(0.0, 0.2, back))
		figure.global_transform = _standing(there, facing, delta)
		return
	_hold(figure, 3)
	var on := smoothstep(0.0, MOUNT_S, back - _back_s)
	ride.call()
	figure.ease_from_held(on)
	figure.global_transform = _standing(minf(_thrown, BESIDE_M), facing, delta).interpolate_with(deck, on)


# The pose the next part grows out of, taken once as it begins.
func _hold(figure: WalkerFigure, part: int) -> void:
	if _held < part:
		_held = part
		figure.hold_pose()


func _standing(along: float, facing: float, delta: float) -> Transform3D:
	var here := Vector2(_from.x, _from.z) + _way * along
	var floor_y := DriveGround.height(_simulation, here, _y)
	_y = lerpf(_y, floor_y, 1.0 - exp(-14.0 * delta))
	return Transform3D(Basis(Vector3.UP, facing), Vector3(here.x, _y, here.y))


# How much of `wanted` metres is clear along `way`.
func _room(way: Vector2, wanted: float) -> float:
	var here := Vector2(_from.x, _from.z)
	var along := 0.3
	var y := _from.y
	while along < wanted + REACH_M:
		var next := here + way * along
		var floor_y: float = _simulation.get_surface_below(next, y + DriveGround.STEP_UP_M)
		var water: float = _simulation.get_camera_water_surface_at(next)
		if not is_finite(floor_y) or absf(floor_y - y) > STEP_M or (is_finite(water) and water > floor_y + 0.1) \
				or not _obstacles.hit(next, BODY_M, floor_y).is_empty():
			break
		y = floor_y
		along += 0.3
	return clampf(along - 0.3 - REACH_M, 0.0, wanted)
