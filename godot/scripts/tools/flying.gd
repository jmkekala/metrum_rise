# SPDX-License-Identifier: GPL-3.0-or-later

## The player in the helicopter (docs/vehicles.md "Flying"): DriveMode owns the entry and the
## controls, helicopter_body.gd the flight; this steers it and holds the camera behind it. A view
## only, as the driven car.
extends Node3D

const DriveGround := preload("res://scripts/tools/drive_ground.gd")
const HelicopterBody := preload("res://scripts/tools/helicopter_body.gd")

const START_DISTANCE_M := 17.0
const NEAR_M := 10.0
const FAR_M := 60.0
# The view looks down over the machine when slow, and over it at what is ahead when fast.
const PITCH := -0.2
const FAST_PITCH := -0.1
const HIGHEST_PITCH := 0.1
const AIM_M := 2.6
const FAST_AIM_M := 3.9
const VIEW_DEG := 60.0
const WIDE_DEG := 16.0
const WIDE_RATE := 2.0
const TURN_FOLLOW := 3.2
const RISE_RATE := 7.0
const CLEARANCE_M := 1.0

var simulation_node: Node
var obstacles: HelicopterBody.DriveObstacles
var body: HelicopterBody
var distance := START_DISTANCE_M
var look := Vector2.ZERO

var _view_yaw := 0.0
var _view_y := 0.0
var _view_room := START_DISTANCE_M


func _init(simulation: Node, solid: HelicopterBody.DriveObstacles) -> void:
	simulation_node = simulation
	obstacles = solid
	body = HelicopterBody.new(simulation, solid)
	add_child(body)


## Takes the view behind the machine where it is.
func take_seat() -> void:
	body.running = true
	body.seat_pilot(true)
	_view_yaw = body.heading
	_view_y = body.at.y
	_view_room = distance
	look = Vector2.ZERO
	visible = true


func end() -> void:
	visible = false


func zoom(notches: float) -> void:
	distance = clampf(distance / pow(1.15, notches), NEAR_M, FAR_M)


func view_yaw() -> float:
	return _view_yaw


## One step under the player's `command`.
func advance(delta: float, command: HelicopterBody.Command) -> void:
	obstacles.see_cars(body.at, delta)
	body.advance(delta, command)
	_hold_camera(delta)


func _hold_camera(delta: float) -> void:
	var camera := get_viewport().get_camera_3d() as CameraNode
	if camera == null:
		return
	var at := body.at
	var still := delta <= 0.0
	_view_yaw = lerp_angle(_view_yaw, body.heading, 1.0 if still else 1.0 - exp(-TURN_FOLLOW * delta))
	# Moved with the machine, so only a change of climb is smoothed.
	_view_y = at.y if still else lerpf(_view_y + body.velocity.y * delta, at.y, 1.0 - exp(-RISE_RATE * delta))
	var fast := clampf(Vector2(body.velocity.x, body.velocity.z).length() / HelicopterBody.AHEAD_MPS, 0.0, 1.0)
	var yaw := wrapf(_view_yaw + look.x, -PI, PI)
	var pitch := clampf(lerpf(PITCH, FAST_PITCH, fast) + look.y, -1.4, HIGHEST_PITCH)
	var pivot := Vector3(at.x, _view_y + lerpf(AIM_M, FAST_AIM_M, fast), at.z)
	var back := Vector2(sin(yaw), cos(yaw))
	var level := distance * cos(pitch)
	var need := -INF
	for share: float in [0.5, 1.0]:
		var point := Vector2(pivot.x, pivot.z) + back * level * share
		need = maxf(need, (DriveGround.height(simulation_node, point, pivot.y) + CLEARANCE_M - pivot.y) / share)
	pitch = minf(pitch, -asin(clampf(need / distance, -0.95, 0.95)))
	var away := Vector3(back.x * cos(pitch), -sin(pitch), back.y * cos(pitch))
	var room := distance * obstacles.clear_share(pivot, pivot + away * distance)
	room = maxf(room - 0.4, 4.0) if room < distance else distance
	_view_room = room if room < _view_room or still else lerpf(_view_room, room, 1.0 - exp(-3.0 * delta))
	var wide := VIEW_DEG + WIDE_DEG * fast * fast
	camera.fov = wide if still else lerpf(camera.fov, wide, 1.0 - exp(-WIDE_RATE * delta))
	camera.terrain_clearance_enabled = false
	camera.set_view_state(PackedFloat32Array([pivot.x, pivot.y, pivot.z, yaw, pitch, _view_room, 0.0]))
