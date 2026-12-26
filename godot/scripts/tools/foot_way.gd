# SPDX-License-Identifier: GPL-3.0-or-later

## A way for someone on foot over open ground or a roof (docs/vehicles.md "Medical flights"): never
## through a wall, hedge, fence, tree or deep water, up a steep step, or through `keep_off`. Searched
## a little at a time: O(squares of STEP_M reached), each one test of DriveObstacles.
##
## Rust methods called: get_surface_below(), get_camera_water_surface_at()
extends RefCounted

const DriveGround := preload("res://scripts/tools/drive_ground.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")

const STEP_M := 0.7
const SHOULDER_M := 0.35
const WADE_M := 0.25
# A higher step between two squares is a wall.
const CLIMB_M := 0.55
const ARRIVED_M := 0.75
# A surface this far over the ground is a building's, where only its own triangles are walls.
const ROOF_M := 1.5
const CHEST_M := 0.9
# The search is given up at a way this much longer than straight, and `detour` more.
const DETOUR := 2.0


## Somewhere not to walk: `rect` in the frame of a machine at `at` turned by `yaw`, its nose to -y.
class KeepOff:
	var at := Vector2.ZERO
	var yaw := 0.0
	var rect := Rect2()


	func holds(point: Vector2) -> bool:
		return rect.has_point((point - at).rotated(yaw))


var done := false
## From the start to the goal reached; empty when there is no way.
var points := PackedVector3Array()

var _simulation: Node
var _obstacles: DriveObstacles
var _goals: PackedVector3Array
var _keep_off: Array[KeepOff] = []
var _start: Vector3
var _most := 0.0
# Squares to look at next, by the length of the way through them, in steps of half a square.
var _open: Array[Array] = []
var _at := 0
var _length: Dictionary[Vector2i, float] = {}
var _from: Dictionary[Vector2i, Vector2i] = {}
var _y: Dictionary[Vector2i, float] = {}
# The floor of every square tested; INF where nobody can stand.
var _floors: Dictionary[Vector2i, float] = {}
var _closed: Dictionary[Vector2i, bool] = {}
# Whether _floors came from an earlier search, so that a way over them is tested again.
var _is_known := false
# The way found, square by square, and how far it is tested again and straightened.
var _raw := PackedVector3Array()
var _tested := 1
var _next := 1
var _step := 0
# How many squares further the line is tried, twice as many each time until it is blocked.
var _jump := 1
var _is_blocked := false
var _here := Vector3.ZERO


func _init(simulation: Node, obstacles: DriveObstacles, from: Vector3, goals: PackedVector3Array,
		keep_off: Array[KeepOff] = [], detour := 15.0) -> void:
	_simulation = simulation
	_obstacles = obstacles
	_start = from
	_goals = goals
	_keep_off = keep_off
	_most = _guess(from) * DETOUR + detour
	_length[Vector2i.ZERO] = 0.0
	_y[Vector2i.ZERO] = from.y
	_push(Vector2i.ZERO, _guess(from))


## The search that only gets to know the ground within `reach` of `from`, for know().
static func survey(simulation: Node, obstacles: DriveObstacles, from: Vector3, reach: float) -> RefCounted:
	# Its goal is overhead, never reached and nowhere nearer than here.
	return new(simulation, obstacles, from, PackedVector3Array([from + Vector3.UP * 1000.0]), [], reach * 2.0)


## Starts with the ground that `other`, from the same place, has tested.
func know(other: RefCounted) -> void:
	if other != null and other._start == _start:
		_floors = other._floors.duplicate()
		_is_known = true


## Goes on for about so many microseconds; whether it is done.
func search(budget_us: int) -> bool:
	var until := Time.get_ticks_usec() + budget_us
	while not done and Time.get_ticks_usec() < until:
		if _raw.is_empty():
			_look()
		elif _is_known and _tested < _raw.size() - 1:
			_test_again()
		else:
			_straighten()
	return done


func _guess(at: Vector3) -> float:
	var least := INF
	for goal in _goals:
		least = minf(least, Vector2(goal.x - at.x, goal.z - at.z).length())
	return least


func _push(square: Vector2i, whole: float) -> void:
	var slot := maxi(int(whole / (STEP_M * 0.5)), _at)
	while _open.size() <= slot:
		_open.append([])
	_open[slot].append(square)


func _point(square: Vector2i) -> Vector3:
	return Vector3(_start.x + square.x * STEP_M, _y[square], _start.z + square.y * STEP_M)


func _look() -> void:
	while _at < _open.size() and _open[_at].is_empty():
		_at += 1
	if _at >= _open.size() or _at * STEP_M * 0.5 > _most:
		done = true
		return
	var square: Vector2i = _open[_at].pop_back()
	if _closed.has(square):
		return
	_closed[square] = true
	var here := _point(square)
	for goal in _goals:
		if Vector2(goal.x - here.x, goal.z - here.z).length() < ARRIVED_M and absf(goal.y - here.y) < 1.2:
			_trace(square, Vector3(goal.x, here.y, goal.z))
			return
	for x in range(-1, 2):
		for z in range(-1, 2):
			var beside := square + Vector2i(x, z)
			if beside == square or _closed.has(beside):
				continue
			var length := _length[square] + STEP_M * (1.0 if x == 0 or z == 0 else 1.4142)
			if length >= _length.get(beside, INF):
				continue
			var there := Vector3(_start.x + beside.x * STEP_M, here.y, _start.z + beside.y * STEP_M)
			# Tested once, from the first square that reaches it.
			if not _floors.has(beside):
				there.y = floor_at(there)
				_floors[beside] = there.y if _can_stand(there) else INF
			var y := _floors[beside]
			if _is_kept_off(Vector2(there.x, there.z)):
				continue
			if not _can_climb(here, Vector3(there.x, y, there.z)):
				continue
			_length[beside] = length
			_from[beside] = square
			_y[beside] = y
			_push(beside, length + _guess(there))


func _trace(square: Vector2i, goal: Vector3) -> void:
	_raw.append(goal)
	while square != Vector2i.ZERO:
		_raw.append(_point(square))
		square = _from[square]
	_raw.append(_start)
	_raw.reverse()
	points.append(_start)


# One square of the way: what lies loose on the ground is only there from near by. When nobody can
# stand on it any more, the search starts over and tests everything itself.
func _test_again() -> void:
	var at := _raw[_tested]
	_tested += 1
	if _can_stand(at):
		return
	_is_known = false
	for kept: Dictionary in [_floors, _length, _from, _y, _closed]:
		kept.clear()
	_raw.clear()
	points.clear()
	_open.clear()
	_at = 0
	_length[Vector2i.ZERO] = 0.0
	_y[Vector2i.ZERO] = _start.y
	_push(Vector2i.ZERO, _guess(_start))


# One step along a straight line from the last corner to a square further on. The squares between are
# left out when one can walk that line; else a nearer one is tried, down to the next.
func _straighten() -> void:
	if _next >= _raw.size() - 1:
		points.append(_raw[-1])
		done = true
		return
	var from := points[-1]
	var further := mini(_next + _jump, _raw.size() - 1)
	var to := _raw[further]
	if _step == 0:
		_here = from
	_step += 1
	var steps := ceili(Vector2(to.x - from.x, to.z - from.z).length() / (STEP_M * 0.6))
	var next := from.lerp(to, minf(float(_step) / steps, 1.0))
	next.y = floor_at(Vector3(next.x, _here.y, next.z))
	if not _can_stand(next) or not _can_climb(_here, next):
		_is_blocked = true
		if further > _next + 1:
			_jump = maxi((further - _next) >> 1, 1)
		else:
			points.append(_raw[_next])
			_next += 1
			_jump = 1
			_is_blocked = false
	elif _step < steps:
		_here = next
		return
	else:
		_next = further
		if not _is_blocked:
			_jump *= 2
	_step = 0


## The ground, step or roof under someone about as high as `at`.
func floor_at(at: Vector3) -> float:
	return maxf(DriveGround.height(_simulation, Vector2(at.x, at.z), at.y),
		_obstacles.roof_below(at + Vector3.UP * DriveGround.STEP_UP_M))


func _is_kept_off(at: Vector2) -> bool:
	for place in _keep_off:
		if place.holds(at):
			return true
	return false


func _can_stand(at: Vector3) -> bool:
	var flat := Vector2(at.x, at.z)
	if _is_kept_off(flat):
		return false
	var contact := _obstacles.hit(flat, SHOULDER_M, at.y)
	if not contact.is_empty() and not contact.shape.is_car:
		return false
	var water: float = _simulation.get_camera_water_surface_at(flat)
	return not is_finite(water) or water <= at.y + WADE_M


# Whether no steep step, nor a wall on a roof, is between two places one can stand.
func _can_climb(from: Vector3, to: Vector3) -> bool:
	if absf(to.y - from.y) > CLIMB_M:
		return false
	if to.y < DriveGround.height(_simulation, Vector2(to.x, to.z), to.y) + ROOF_M:
		return true
	return _obstacles.clear_share(from + Vector3.UP * CHEST_M, to + Vector3.UP * CHEST_M) >= 1.0
