# SPDX-License-Identifier: GPL-3.0-or-later

## People on the treadmills of the gyms near the camera (docs/buildings.md "Life inside"). How many and
## who goes by the shown hour and the gym's own key, so they are the same when the camera comes back
## within the hour. Only to be looked at: nobody of the simulation is meant. Nothing is done while no
## gym is near but a look round twice a second.
##
## Rust methods called: get_buildings_near()
extends Node3D

const WalkerFigure := preload("res://scripts/tools/walker_figure.gd")
const SceneLighting := preload("res://scripts/core/scene_lighting.gd")

const GYMS: PackedStringArray = ["leisure:building.parks.leposyke"]
## They are there this near the camera, and faded out over the last part of it.
const REACH_M := 90.0
const FADE_M := 15.0
const LOOK_S := 0.5
## The treadmills in the gym's own frame: where the walker's feet are, facing +Z to the windows.
const TREADMILLS: Array[Vector3] = [
	Vector3(-12.3, 0.25, 3.32), Vector3(-11.15, 0.25, 3.32), Vector3(-10.0, 0.25, 3.32)]
## The most of them in use from each hour on.
const BUSY := {0: 0, 6: 1, 7: 2, 10: 1, 16: 3, 20: 2, 22: 1, 23: 0}
const FIGURES: Array[String] = ["man", "woman"]
const TOPS: Array[Color] = [Color(0.62, 0.16, 0.14), Color(0.16, 0.28, 0.44), Color(0.72, 0.71, 0.68),
	Color(0.12, 0.13, 0.14), Color(0.24, 0.42, 0.36), Color(0.70, 0.52, 0.16)]
const TROUSERS: Array[Color] = [Color(0.10, 0.11, 0.13), Color(0.16, 0.19, 0.28), Color(0.34, 0.35, 0.36)]
const HAIR: Array[Color] = [Color(0.50, 0.40, 0.28), Color(0.25, 0.17, 0.12), Color(0.70, 0.58, 0.40)]
const WALK_MPS := Vector2(1.15, 1.6)

var simulation_node: Node


# One of them on a treadmill; the belt runs as fast as the legs go.
class Walker:
	var figure: WalkerFigure
	var speed_mps := 0.0
	var phase := 0.0


# By the gym's key and treadmill, and what was last asked for there.
var _walkers: Dictionary[Vector2i, Walker] = {}
var _who: Dictionary[Vector2i, int] = {}
var _wait := 0.0


func _init(simulation: Node) -> void:
	name = "GymPeople"
	simulation_node = simulation


## Who walks on treadmill `place` of the gym `key` at `hour`: a number that is theirs alone, or -1 for
## nobody.
static func who(key: int, place: int, hour: int) -> int:
	var most := 0
	for from: int in BUSY:
		if hour >= from:
			most = BUSY[from]
	# The places are taken in an order of the hour's own.
	var first := absi(hash([key, hour])) % TREADMILLS.size()
	if posmod(place - first, TREADMILLS.size()) >= most:
		return -1
	return absi(hash([key, place, hour]))


## How many walk now, for tests.
func count() -> int:
	return _walkers.size()


func _process(delta: float) -> void:
	var camera := get_viewport().get_camera_3d()
	if camera == null:
		return
	_wait -= delta
	if _wait <= 0.0:
		_wait = LOOK_S
		_look(camera.global_position)
	for walker: Walker in _walkers.values():
		var far := walker.figure.global_position.distance_to(camera.global_position)
		walker.figure.visible = far < REACH_M
		if not walker.figure.visible:
			continue
		walker.figure.fade(smoothstep(REACH_M - FADE_M, REACH_M, far))
		walker.phase = fposmod(walker.phase + walker.speed_mps * delta / walker.figure.stride_m(1.0, 0.0), 1.0)
		walker.figure.pose(delta, walker.phase, 1.0, 0.0)


# Sets the people of the gyms near `eye` going, and lets the others go.
func _look(eye: Vector3) -> void:
	var gyms: Variant = simulation_node.get_buildings_near(eye, REACH_M, GYMS)
	# The simulation is busy: the next look tells.
	if not gyms is Array:
		return
	var wanted := {}
	for gym: Dictionary in gyms:
		for place in TREADMILLS.size():
			var id := who(gym["key"], place, int(SceneLighting.current_hour))
			if id < 0:
				continue
			var at := Vector2i(hash(gym["key"]), place)
			wanted[at] = true
			if _who.get(at, -1) != id:
				_drop(at)
				_who[at] = id
				_walkers[at] = _make(id)
			_walkers[at].figure.transform = _pose(gym["pose"]) * Transform3D(Basis.IDENTITY, TREADMILLS[place])
	for at: Vector2i in _walkers.keys():
		if not wanted.has(at):
			_drop(at)


func _make(id: int) -> Walker:
	var walker := Walker.new()
	walker.figure = WalkerFigure.new(FIGURES[id % 2], {"top": TOPS[id / 2 % TOPS.size()],
		"trousers": TROUSERS[id / 16 % TROUSERS.size()], "hair": HAIR[id / 64 % HAIR.size()]})
	walker.speed_mps = lerpf(WALK_MPS.x, WALK_MPS.y, float(id / 256 % 100) / 100.0)
	walker.phase = float(id / 1024 % 100) / 100.0
	add_child(walker.figure)
	return walker


func _drop(at: Vector2i) -> void:
	if _walkers.has(at):
		_walkers[at].figure.queue_free()
	_walkers.erase(at)
	_who.erase(at)


static func _pose(rows: PackedFloat32Array) -> Transform3D:
	return Transform3D(Vector3(rows[0], rows[4], rows[8]), Vector3(rows[1], rows[5], rows[9]),
		Vector3(rows[2], rows[6], rows[10]), Vector3(rows[3], rows[7], rows[11]))
