# SPDX-License-Identifier: GPL-3.0-or-later

## The player's way in and out of what they go by (docs/vehicles.md "Getting in"): to the driver's door,
## which opens for them, and into the seat, or out of it again. It says where they walk, owns the door and
## places the figure; drive_mode.gd walks them, draws the vehicle and changes what the player goes by.
extends RefCounted

const WalkerFigure := preload("res://scripts/tools/walker_figure.gd")

enum Phase { AWAY, COMING, ENTERING, LEAVING }

const DOOR_S := 0.4
# The clip's first moments grow out of where and how they stood.
const SETTLED_AT := 0.14
# The door shuts from this share of getting in.
const SHUTS_FROM := 0.78
# On foot round it: this far off its sides and ends, and behind the start while the door swings open.
const ROOM_M := 0.5
const DOOR_ROOM_M := 1.1
const BACK_M := 0.45
const OPENS_AT_M := 1.8
const THERE_M := 0.12
# Near enough to get in for someone the vehicle's side holds off, once they are no closer for this long.
const NEAR_M := 0.6
const HELD_OFF_S := 0.2
# Who has not got to the door by now is let in at once.
const LONGEST_WALK_S := 9.0

## How one gets into each kind: the clip and how long it takes, the door's hinge and the seat's middle in the
## vehicle's frame, the nose along -z, and where the clip begins from the seat, out to the side and back.
const CAR := {"clip": "board_left", "takes_s": 1.5, "hinge": Vector2(-0.865, -0.918), "seat": Vector2(-0.36, -0.02), "start": Vector2(-0.80, 0.12)}
const VAN := {"clip": "van_left", "takes_s": 1.6, "hinge": Vector2(-1.0, -1.812), "seat": Vector2(-0.43, -0.78), "start": Vector2(-0.85, 0.10)}
const SWEEPER := {"clip": "sweeper_left", "takes_s": 1.7, "hinge": Vector2(-0.64, -1.27), "seat": Vector2(0.0, -0.32), "start": Vector2(-1.05, 0.10)}
const LORRY := {"clip": "climb_left", "takes_s": 2.1, "hinge": Vector2(-1.147, -3.5), "seat": Vector2(-0.56, -2.74), "start": Vector2(-1.15, 0.0)}
const HELICOPTER := {"clip": "helicopter", "takes_s": 1.7, "seat": Vector2(0.38, -1.55), "start": Vector2(0.87, 0.10)}
## Without a door that opens they fade by its left side.
const PLAIN := {"clip": "", "takes_s": 0.35, "seat": Vector2.ZERO, "start": Vector2.ZERO}

var phase := Phase.AWAY
## How far the door is open.
var open := 0.0

var _kind := PLAIN
# The vehicle's body as it is drawn, and its width and length.
var _frame := Transform3D.IDENTITY
var _size := Vector2.ONE
var _share := 0.0
var _walked_s := 0.0
# How near the door they have been, and for how long they have come no nearer.
var _nearest := INF
var _held_off_s := 0.0
# The way there in the vehicle's frame.
var _points: Array[Vector2] = []
# Where the figure stood, in the vehicle's frame, as it began to get in.
var _stood := Transform3D.IDENTITY


func is_busy() -> bool:
	return phase != Phase.AWAY


## Whether the figure is held by the seat rather than on its feet.
func holds_figure() -> bool:
	return phase == Phase.ENTERING or phase == Phase.LEAVING


## What they get into or out of next.
func use(kind: Dictionary, frame: Transform3D, size: Vector2) -> void:
	_kind = kind
	_frame = frame
	_size = size


## Beside the door, where they stand before they get in and once they are out.
func beside() -> Vector3:
	var start := _start()
	return _frame * Vector3(start.x, 0.0, start.y)


## Someone at `at` makes for the door.
func come(at: Vector3) -> void:
	phase = Phase.COMING
	_walked_s = 0.0
	_nearest = INF
	_held_off_s = 0.0
	_points.clear()
	var start := _start()
	var side := signf(start.x)
	var from := _frame.affine_inverse() * at
	var wide := _size.x * 0.5
	var end := (_size.y * 0.5 + ROOM_M) * (1.0 if from.z > start.y else -1.0)
	if from.x * side < wide:
		if absf(from.z) < absf(end) - 0.2:
			_points.append(Vector2(-side * (wide + ROOM_M), end))
		_points.append(Vector2(side * (wide + ROOM_M), end))
	if _has_door():
		if from.z < start.y + 0.2:
			_points.append(Vector2(side * (wide + DOOR_ROOM_M), start.y + BACK_M))
		_points.append(Vector2(start.x, start.y + BACK_M))
	_points.append(start)


## They get out of the seat to stand at `at`, by the door.
func leave(at: Vector3) -> void:
	phase = Phase.LEAVING
	_share = 1.0
	_stood = Transform3D(Basis(Vector3.UP, PI), _frame.affine_inverse() * at)


func cancel() -> void:
	phase = Phase.AWAY


## The door is shut at once, as when another vehicle takes its place.
func clear() -> void:
	phase = Phase.AWAY
	open = 0.0


## The way to walk from `at` while they come, 1 long; zero at the door.
func way(at: Vector3) -> Vector2:
	while not _points.is_empty():
		var goal := _frame * Vector3(_points[0].x, 0.0, _points[0].y)
		var to := Vector2(goal.x - at.x, goal.z - at.z)
		if to.length() > (THERE_M if _points.size() == 1 else 0.35):
			return to.normalized() * (clampf(to.length() / 0.5, 0.35, 1.0) if _points.size() == 1 else 1.0)
		_points.pop_front()
	return Vector2.ZERO


## Moves the door and the one who gets in or out, who stands at `at` with `figure`; whether they have just
## got in or out.
func advance(delta: float, at: Vector3, figure: WalkerFigure) -> bool:
	var wide_open := false
	var done := false
	match phase:
		Phase.COMING:
			_walked_s += delta
			var to := beside() - at
			var off := Vector2(to.x, to.z).length()
			wide_open = off < OPENS_AT_M
			_held_off_s = 0.0 if off < _nearest - 0.005 else _held_off_s + delta
			_nearest = minf(_nearest, off)
			if _points.size() == 1 and off < NEAR_M and _held_off_s > HELD_OFF_S:
				_points.clear()
			var is_there := _points.is_empty() and (not _has_door() or open >= 0.9)
			if is_there or _walked_s > LONGEST_WALK_S:
				phase = Phase.ENTERING
				_share = 0.0
				_stood = _frame.affine_inverse() * figure.global_transform
		Phase.ENTERING:
			_share = minf(_share + delta / float(_kind["takes_s"]), 1.0)
			wide_open = _share < SHUTS_FROM
			done = _share >= 1.0
		Phase.LEAVING:
			wide_open = true
			if open >= 0.8 or not _has_door():
				_share = maxf(_share - delta / float(_kind["takes_s"]), 0.0)
				done = _share <= 0.0
	open = move_toward(open, float(wide_open and _has_door()), delta / DOOR_S)
	if done:
		phase = Phase.AWAY
	return done


## Puts `figure` where they are on the way in or out.
func draw(figure: WalkerFigure) -> void:
	if not holds_figure():
		return
	if not _has_door():
		figure.fade(_share)
		return
	var seat: Vector2 = _kind["seat"]
	var sits := Transform3D(Basis(Vector3.UP, PI), Vector3(seat.x, 0.0, seat.y))
	# The clip begins at the start, so that is what goes over from where they stood.
	var start := Vector3(_start().x, 0.0, _start().y)
	var settled := smoothstep(0.0, SETTLED_AT, _share)
	var off := _stood.origin - start
	sits.origin += Vector3(off.x, 0.0, off.z) * (1.0 - settled)
	# From a pavement they go up less.
	sits.origin.y = off.y * (1.0 - smoothstep(0.3, 0.7, _share))
	sits.basis = Basis(_stood.basis.get_rotation_quaternion().slerp(sits.basis.get_rotation_quaternion(), settled))
	figure.global_transform = _frame * sits
	figure.act(_kind["clip"], _share)


func _has_door() -> bool:
	return _kind["clip"] != ""


func _start() -> Vector2:
	if not _has_door():
		return Vector2(-_size.x * 0.5 - ROOM_M, -0.1 * _size.y)
	return (_kind["seat"] as Vector2) + (_kind["start"] as Vector2)
