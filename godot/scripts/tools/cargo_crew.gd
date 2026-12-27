# SPDX-License-Identifier: GPL-3.0-or-later

## The worker who loads a lorry (docs/vehicles.md "Loading goods"): they wait at the kerb with a roll
## cage, push it to the lorry's rear, ride up with it on the tail lift, roll it in and go home. Never
## through the lorry, a wall or a hedge.
extends Node3D

const DriveGround := preload("res://scripts/tools/drive_ground.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const FootWay := preload("res://scripts/tools/foot_way.gd")
const WalkerBody := preload("res://scripts/tools/walker_body.gd")
const WalkerFigure := preload("res://scripts/tools/walker_figure.gd")
const WindowMaterials := preload("res://scripts/renderers/window_materials.gd")
const Cargo := preload("res://assets/models/cargo/cargo.glb")

enum Step { WAITING, SEARCHING, COMING, RISING, IN, OUT, LOWERING, OFF, HOME }

const SEARCH_US := 4000
const PUSH_MPS := 1.7
const WALK_MPS := 1.9
const LIFT_S := 1.3
# The lift slides out from under the floor in the first share of its opening and comes down in the rest.
const UNFOLD_S := 1.4
const SLIDE := 0.35
const SHUTTER_S := 0.9
# How far ahead of whoever pushes it the middle of the cage is.
const CAGE_M := 0.74
const TURN_RATE := 7.0
const CLIMB_MPS := 0.9
# The big lorry, in its own frame, its nose to -z: its floor, its rear, where whoever pushes stands on
# the lift, at the end inside and where the way on foot ends, and how high the lift lies on the ground.
const FLOOR_M := 1.285
const REAR_Z := 3.96
const ON_LIFT_Z := 5.32
const INSIDE_Z := 3.1
const BEHIND_Z := 6.7
const LIFT_LOW_M := 0.05
const ARM_X := 0.86
const ARM_AT := Vector2(0.72, 3.5)
const LORRY := Rect2(-1.65, -4.4, 3.3, 9.6)
# The room looked for behind it.
const ROOM_M := 0.6
const CLOTHES: Dictionary[String, Color] = {"top": Color(0.86, 0.36, 0.10), "layer": Color(0.86, 0.36, 0.10),
	"trousers": Color(0.17, 0.19, 0.24)}

var step := Step.WAITING
## They could not get to the lorry where it stands, and whether that is because of what is behind it.
var no_way := false
var no_room := false
## The lorry as it is drawn, by its owner.
var lorry := Transform3D.IDENTITY
## How far its shutter is up.
var shutter := 0.0

var _simulation: Node
var _obstacles: DriveObstacles
var _figure: WalkerFigure
var _cage: Node3D
var _lift: Node3D
var _arms: Array[Node3D] = []
var _home: PackedVector3Array
var _way: FootWay
# The way on foot, and which of its points is next.
var _line := PackedVector3Array()
var _next := 0
# Where they came by, so that they go home the same way.
var _trail := PackedVector3Array()
var _at := Vector3.ZERO
var _yaw := 0.0
var _phase := 0.0
var _pace := 0.0
# Over the lorry's middle line once they are at its rear, and how far the lift is up and out.
var _z := BEHIND_Z
var _up := 0.0
var _out := 0.0
var _wants_lift := false
var _is_gone := false
# The cage: with them, or in the lorry.
var _has_cage := true


## `home` leads from the kerb where they wait to their door.
func _init(simulation: Node, obstacles: DriveObstacles, home: PackedVector3Array) -> void:
	_simulation = simulation
	_obstacles = obstacles
	_home = home
	_at = home[0]
	_trail.append(_at)
	if home.size() > 1:
		# The cage stands along the kerb, not on the road.
		_yaw = _yaw_of((home[0] - home[1]).cross(Vector3.UP))


func _ready() -> void:
	var models: Node3D = Cargo.instantiate()
	add_child(models)
	_cage = models.find_child("roll_cage*", true, false)
	_lift = models.find_child("tail_lift*", true, false)
	_arms = [models.find_child("lift_arm*", true, false)]
	_arms.append(_arms[0].duplicate())
	_arms[0].get_parent().add_child(_arms[1])
	for thing: MeshInstance3D in [_cage, _lift] + _arms:
		for i in thing.mesh.get_surface_count():
			thing.set_surface_override_material(i, WindowMaterials.create(thing.mesh.surface_get_material(i)))
	_figure = WalkerFigure.new("man", CLOTHES)
	add_child(_figure)
	_draw_all(0.0)


## The lorry stands: they set out for its rear.
func load_up() -> void:
	no_way = false
	no_room = false
	var goal := lorry * Vector3(0.0, 0.0, BEHIND_Z)
	var place := FootWay.KeepOff.new()
	place.at = Vector2(lorry.origin.x, lorry.origin.z)
	place.yaw = lorry.basis.get_euler().y
	place.rect = LORRY
	var around: Array[FootWay.KeepOff] = [place]
	_way = FootWay.new(_simulation, _obstacles, _at, PackedVector3Array([goal]), around, 15.0)
	step = Step.SEARCHING


## The lorry left before the cage was on its lift: they wait where they are.
func wait_here() -> void:
	_way = null
	_wants_lift = false
	_pace = 0.0
	step = Step.WAITING


## The job is off: home with the cage, or without it.
func go_home() -> void:
	_way = null
	_wants_lift = false
	_line = _trail.duplicate()
	_line.reverse()
	_line.append_array(_home.slice(1))
	_next = 0
	step = Step.HOME


## Whether the lorry must stand still for them.
func holds_lorry() -> bool:
	return step >= Step.RISING and step <= Step.OFF


## Whether the goods are in and they are off the lift.
func is_loaded() -> bool:
	return not _has_cage and step == Step.HOME


## Whether they are gone and the lorry is shut.
func is_done() -> bool:
	return _is_gone and _out <= 0.0 and shutter <= 0.0


func position_now() -> Vector3:
	return _at


func advance(delta: float) -> void:
	_move_lorry(delta)
	var pace := 0.0
	match step:
		Step.SEARCHING:
			_search()
		Step.COMING:
			pace = _follow(delta, PUSH_MPS)
			_wants_lift = _wants_lift or _line_left() < 7.0
			if _next >= _line.size() and _out >= 1.0:
				pace = _roll(delta, ON_LIFT_Z, PUSH_MPS)
				if _z <= ON_LIFT_Z:
					step = Step.RISING
		Step.RISING:
			_up = minf(_up + delta / LIFT_S, 1.0)
			_stand_on_line()
			if _up >= 1.0 and shutter >= 1.0:
				step = Step.IN
		Step.IN:
			pace = _roll(delta, INSIDE_Z, PUSH_MPS)
			if _z <= INSIDE_Z:
				_has_cage = false
				step = Step.OUT
		Step.OUT:
			pace = _roll(delta, ON_LIFT_Z - 0.3, WALK_MPS)
			if _z >= ON_LIFT_Z - 0.3:
				step = Step.LOWERING
		Step.LOWERING:
			_up = maxf(_up - delta / LIFT_S, 0.0)
			_stand_on_line()
			if _up <= 0.0:
				step = Step.OFF
		Step.OFF:
			pace = _roll(delta, BEHIND_Z, WALK_MPS)
			if _z >= BEHIND_Z:
				go_home()
		Step.HOME:
			pace = _follow(delta, PUSH_MPS if _has_cage else WALK_MPS)
			_is_gone = _is_gone or _next >= _line.size()
	_pace = pace
	_draw_all(delta)


func _search() -> void:
	var goal := lorry * Vector3(0.0, 0.0, BEHIND_Z)
	var middle := _at.lerp(goal, 0.5)
	if not _obstacles.read_round(Vector2(middle.x, middle.z), _at.distance_to(goal) * 0.5 + 12.0):
		return
	if not _has_room():
		no_room = true
	elif not _way.search(SEARCH_US):
		return
	elif not _way.points.is_empty():
		_line = _way.points
		_next = 1
		_z = BEHIND_Z
		_way = null
		step = Step.COMING
		return
	no_way = true
	_way = null
	step = Step.WAITING


# Whether the lift can come down. Traffic drives on by itself.
func _has_room() -> bool:
	for x: float in [-0.6, 0.6]:
		for z: float in [4.7, 5.6, BEHIND_Z]:
			var place := lorry * Vector3(x, 0.0, z)
			var contact := _obstacles.hit(Vector2(place.x, place.z), ROOM_M, place.y)
			if not contact.is_empty() and not contact.shape.is_car:
				return false
	return true


# --- Moving ----------------------------------------------------------------------------------

func _move_lorry(delta: float) -> void:
	_out = move_toward(_out, 1.0 if _wants_lift else 0.0, delta / UNFOLD_S)
	shutter = move_toward(shutter, 1.0 if _wants_lift else 0.0, delta / SHUTTER_S)


# On along the way on foot; the pace.
func _follow(delta: float, pace: float) -> float:
	if _next >= _line.size():
		return 0.0
	var to := _line[_next]
	var off := Vector2(to.x - _at.x, to.z - _at.z)
	var going := off.normalized() * minf(pace * delta, off.length())
	_at += Vector3(going.x, 0.0, going.y)
	_at.y = move_toward(_at.y, _ground(_at), CLIMB_MPS * delta)
	if off.length() > 0.05:
		_face(_yaw_of(Vector3(off.x, 0.0, off.y)), delta)
	if off.length() <= pace * delta + 0.02:
		_next += 1
		if step == Step.COMING:
			_trail.append(to)
	return pace


func _line_left() -> float:
	var left := 0.0
	var from := _at
	for i in range(_next, _line.size()):
		left += from.distance_to(_line[i])
		from = _line[i]
	return left


# Along the lorry's middle line to `until`; the pace.
func _roll(delta: float, until: float, pace: float) -> float:
	var was := _z
	_z = move_toward(_z, until, pace * delta)
	_stand_on_line()
	_face(_yaw_of(lorry.basis.z * signf(until - was if until != was else -1.0)), delta)
	return pace


func _stand_on_line() -> void:
	_at = _on_line(_z)


# The middle line at `z`: the ground, the lift or the lorry's floor.
func _on_line(z: float) -> Vector3:
	var place := lorry * Vector3(0.0, 0.0, z)
	if z < REAR_Z:
		return lorry * Vector3(0.0, FLOOR_M, z)
	place.y = _ground(place)
	if z < REAR_Z + 1.66 and _out >= 1.0:
		var raised := (lorry * Vector3(0.0, _lift_height(), z)).y
		var ramp := 1.0 if _up > 0.0 else smoothstep(REAR_Z + 1.66, REAR_Z + 1.4, z)
		place.y = lerpf(place.y, raised, ramp)
	return place


# How high the lift's plate is over the lorry's own ground.
func _lift_height() -> float:
	var low := (lorry.affine_inverse() * _ground_behind()).y + LIFT_LOW_M
	var down := smoothstep(SLIDE, 1.0, _out)
	return lerpf(FLOOR_M - 0.01, low, down * (1.0 - smoothstep(0.0, 1.0, _up)))


func _ground_behind() -> Vector3:
	var place := lorry * Vector3(0.0, 0.0, REAR_Z + 0.9)
	place.y = _ground(place)
	return place


func _ground(at: Vector3) -> float:
	return maxf(DriveGround.height(_simulation, Vector2(at.x, at.z), at.y),
		_obstacles.roof_below(Vector3(at.x, at.y + DriveGround.STEP_UP_M, at.z)))


func _face(yaw: float, delta: float) -> void:
	_yaw = lerp_angle(_yaw, yaw, 1.0 - exp(-TURN_RATE * delta))


# The figures face +Z.
static func _yaw_of(way: Vector3) -> float:
	return atan2(way.x, way.z)


# --- Drawing ---------------------------------------------------------------------------------

func _draw_all(delta: float) -> void:
	_figure.visible = not _is_gone
	var walking := minf(_pace / WalkerBody.WALK_MPS, 1.0)
	_phase = fposmod(_phase + _pace * delta / _figure.stride_m(maxf(walking, WalkerBody.SLOW_REACH), 0.0), 1.0)
	_figure.transform = Transform3D(Basis(Vector3.UP, _yaw), _at)
	_figure.pose(delta, _phase, walking, 0.0, 0.0, 0.0, 1 if _has_cage else 0)
	_draw_cage()
	_draw_lift()


func _draw_cage() -> void:
	if not _has_cage:
		# Behind the shut shutter nobody sees it.
		_cage.visible = shutter > 0.0
		_cage.global_transform = lorry * Transform3D(Basis.IDENTITY, Vector3(0.0, FLOOR_M, INSIDE_Z - CAGE_M))
		return
	_cage.visible = not _is_gone
	var ahead := Vector3(sin(_yaw), 0.0, cos(_yaw))
	var place := _at + ahead * CAGE_M
	place.y = _at.y
	if step in [Step.RISING, Step.IN] or (step == Step.COMING and _next >= _line.size()):
		place.y = _on_line(_z - CAGE_M).y
	# It is pushed towards its own -Z.
	_cage.global_transform = Transform3D(Basis(Vector3.UP, _yaw + PI), place)


func _draw_lift() -> void:
	_lift.visible = _out > 0.0
	for arm in _arms:
		arm.visible = _out > SLIDE
	if _out <= 0.0:
		return
	var height := _lift_height()
	var slid := lerpf(REAR_Z - 1.7, REAR_Z, smoothstep(0.0, SLIDE, _out))
	_lift.global_transform = lorry * Transform3D(Basis.IDENTITY, Vector3(0.0, height, slid))
	for i in 2:
		var x := ARM_X if i == 0 else -ARM_X
		var from := Vector3(x, ARM_AT.x, ARM_AT.y)
		var to := Vector3(x, height - 0.09, REAR_Z + 0.12)
		var way := to - from
		# The arm's own length runs towards +Z.
		_arms[i].global_transform = lorry * Transform3D(Basis.looking_at(-way.normalized())
			* Basis.from_scale(Vector3(1.0, 1.0, way.length())), from)
