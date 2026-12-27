# SPDX-License-Identifier: GPL-3.0-or-later

## The back seat of the driven car, or the one beside the driver in a lorry's cab (docs/vehicles.md
## "Getting in"): one passenger walks to its door
## that opens for them, gets in, sits there on the ride and gets out again. It says where they
## walk and owns the doors; drive_taxi.gd moves them and drive_mode.gd draws the car. The figure's
## clip is made in the seat's own frame, so it follows the car on its springs.
extends RefCounted

const WalkerFigure := preload("res://scripts/tools/walker_figure.gd")

enum Phase { EMPTY, COMING, ENTERING, SEATED, LEAVING }

const ENTER_S := 1.9
const DOOR_S := 0.55
# The seat's middle from the car's, and behind its door's hinge.
const SEAT := Vector2(0.38, 0.627)
# Where the clip begins, from the seat: out to the side and back, clear of the door's edge.
const START := Vector2(0.80, 0.12)
# The same for a lorry, whose passenger climbs up into the cab, always from the right.
const CAB_ENTER_S := 2.6
const CAB_SEAT := Vector2(0.56, 0.76)
const CAB_START := Vector2(1.15, 0.0)
# How far ahead of and behind their middle those who walk round a car or a lorry pass it.
const ROUND_M := 2.7
const CAB_ROUND_M := 4.6
# On foot round the car: this far off its side, and behind the start while the door swings open.
const ROOM_M := 1.05
const BACK_M := 0.45
const OPENS_AT_M := 1.7
# The door shuts from this share of getting in.
const SHUTS_FROM := 0.86

## The back doors' hinges, x and z, the left one first (vehicle_resources.gd); zero without such doors.
## Only a right one is a lorry's.
var hinges := Vector4.ZERO
## The car's body as it was last drawn, its nose along -z.
var frame := Transform3D.IDENTITY
## How far each back door is open, the left one first.
var open := Vector2.ZERO
var phase := Phase.EMPTY
var who: RefCounted

var _side := 1
var _share := 0.0
# The way there in the car's frame.
var _points: Array[Vector2] = []
# How much higher they stood than the car's wheels, on a pavement.
var _raised := 0.0


func has_doors() -> bool:
	return hinges != Vector4.ZERO


func _is_cab() -> bool:
	return hinges.x == 0.0 and hinges.z != 0.0


func _seat() -> Vector2:
	return CAB_SEAT if _is_cab() else SEAT


## Whether they are in the car, or half in.
func is_inside() -> bool:
	return phase in [Phase.ENTERING, Phase.SEATED, Phase.LEAVING]


## `person` makes for the door on their side of the car.
func take(person: RefCounted) -> void:
	who = person
	phase = Phase.COMING
	var at := frame.affine_inverse() * (person.at as Vector3)
	_side = 1 if _is_cab() or at.x >= 0.0 or absf(at.x) < 1.0 else -1
	var start := _start()
	var wide := hinges.z
	var end := (CAB_ROUND_M if _is_cab() else ROUND_M) * (1.0 if at.z > 0.0 else -1.0)
	_points.clear()
	if _is_cab() and at.x < 0.0 and absf(at.z) < absf(end):
		_points.append(Vector2(-(wide + ROOM_M), end))
	if at.x * _side < wide + 0.3:
		_points.append(Vector2(_side * (wide + ROOM_M), end))
	if at.z < start.y + 0.3:
		_points.append(Vector2(_side * (wide + ROOM_M), start.y + BACK_M))
	_points.append(Vector2(_side * (wide + 0.5), start.y + BACK_M))
	_points.append(start)


## They are in at once, as when the car is changed on the way.
func seat(person: RefCounted) -> void:
	who = person
	_side = 1
	_share = 1.0
	phase = Phase.SEATED


## They get out where the car stands, or once it does.
func leave() -> void:
	phase = Phase.LEAVING


func clear() -> void:
	who = null
	phase = Phase.EMPTY


## Where they walk next, at their own height; infinite once they stand at the door.
func next_point() -> Vector3:
	while not _points.is_empty():
		var goal := frame * Vector3(_points[0].x, 0.0, _points[0].y)
		goal.y = who.at.y
		if goal.distance_to(who.at) > (0.03 if _points.size() == 1 else 0.2):
			return goal
		if _points.size() == 1:
			break
		_points.pop_front()
	return Vector3.INF


## At the door at once, for someone who finds no way to it.
func hurry() -> void:
	_points = [_start()]
	var there := frame * Vector3(_points[0].x, 0.0, _points[0].y)
	who.at = Vector3(there.x, who.at.y, there.z)


## Moves the doors and whoever gets in or out; whether they have just got out.
func advance(delta: float, is_moving: bool) -> bool:
	var wide_open := false
	var out := false
	var enter_s := CAB_ENTER_S if _is_cab() else ENTER_S
	match phase:
		Phase.COMING:
			var start := frame * Vector3(_start().x, 0.0, _start().y)
			wide_open = not is_moving and Vector2(start.x - who.at.x, start.z - who.at.z).length() < OPENS_AT_M
			if next_point() == Vector3.INF and _open() >= 0.95:
				phase = Phase.ENTERING
				_share = 0.0
				_raised = who.at.y - (frame * Vector3.ZERO).y
		Phase.ENTERING:
			_share = minf(_share + delta / enter_s, 1.0)
			wide_open = _share < SHUTS_FROM
			if _share >= 1.0:
				phase = Phase.SEATED
		Phase.LEAVING:
			# A car that drives on takes them along.
			var stays := is_moving and _share > 0.4
			wide_open = not stays
			if stays:
				_share = minf(_share + delta / enter_s, 1.0)
			elif _open() >= 0.95:
				_share = maxf(_share - delta / enter_s, 0.0)
				out = _share <= 0.0
	if _side < 0:
		open = Vector2(move_toward(open.x, float(wide_open), delta / DOOR_S), move_toward(open.y, 0.0, delta / DOOR_S))
	else:
		open = Vector2(move_toward(open.x, 0.0, delta / DOOR_S), move_toward(open.y, float(wide_open), delta / DOOR_S))
	if out:
		var there := frame * Vector3(_start().x, 0.0, _start().y)
		who.at = there + Vector3.UP * _raised
		who.facing = atan2(-frame.basis.z.x, -frame.basis.z.z)
		phase = Phase.EMPTY
	return out


## The way from the door out to the open, for `person` who has just got out.
func way_off(person: RefCounted) -> PackedVector3Array:
	var wide := hinges.z
	var out := PackedVector3Array()
	for point: Vector2 in [Vector2(wide + 0.55, _start().y + BACK_M), Vector2(wide + ROOM_M, _start().y + BACK_M)]:
		var at := frame * Vector3(_side * point.x, 0.0, point.y)
		out.append(Vector3(at.x, person.at.y, at.z))
	return out


## Puts the figure where the car is drawn at `car`.
func draw(car: Transform3D) -> void:
	frame = car
	if not is_inside():
		return
	var figure: WalkerFigure = who.figure
	var lift := _raised * (1.0 - smoothstep(0.3, 0.7, _share))
	var at := Vector3(_side * _seat().x, lift, hinges.w + _seat().y)
	figure.global_transform = car * Transform3D(Basis(Vector3.UP, PI), at)
	figure.visible = true
	figure.act("climb" if _is_cab() else "board" if _side > 0 else "board_left", _share)


func _open() -> float:
	return open.x if _side < 0 else open.y


func _start() -> Vector2:
	var start := _seat() + (CAB_START if _is_cab() else START)
	return Vector2(_side * start.x, hinges.w + start.y)
