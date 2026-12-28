# SPDX-License-Identifier: GPL-3.0-or-later

## The player on foot (docs/vehicles.md "On foot"): a person seen from
## behind. DriveMode owns the entry, the controls and the vehicles, walker_body.gd the person; this
## steers them and holds the camera. A view only, as the driven car: the simulation does not know of
## them. The stick walks relative to the camera, and the camera is the player's to turn.
extends Node3D

const DriveGround := preload("res://scripts/tools/drive_ground.gd")
const StickLook := preload("res://scripts/tools/stick_look.gd")
const WalkerBody := preload("res://scripts/tools/walker_body.gd")

const EYE_M := 1.45
const NEAR_M := 1.8
# The least the view ever comes to the walker, against a wall.
const CLOSEST_M := 0.6
const FAR_M := 12.0
const START_DISTANCE_M := 4.0
const START_PITCH := -0.22
const PITCHES := Vector2(-1.25, StickLook.MOST_UP)
const VIEW_DEG := 62.0
const CAMERA_CLEARANCE_M := 0.35
const CAMERA_RISE_RATE := 10.0
# A landing harder than x, m/s, dips the view, y metres a second for each m/s above it; a spring brings it back.
const DIPS := Vector2(2.0, 0.55)
const DIP_SPRING := 190.0
const DIP_DAMPING := 24.0
const DIP_MOST_M := 0.14
# How fast a held right stick turns the view in the end, rad/s.
const LOOK_RATE := Vector2(2.9, 1.8)
# Left alone this long, the view comes round behind a walker who turns, at most this fast, rad/s.
const LOOK_REST_S := 1.2
const FOLLOW_RATE := 0.9
# The same on the scooter, 1/s.
const RIDE_REST_S := 0.8
const RIDE_FOLLOW := 3.0

var simulation_node: Node
var obstacles: WalkerBody.DriveObstacles
var body: WalkerBody
var view_yaw := 0.0
var view_pitch := START_PITCH
var distance := START_DISTANCE_M

var _look_ease := StickLook.new()
var _rest_s := 0.0
var _view_y := 0.0
# How far a hard landing has the view down now, metres, and how fast that moves.
var _dip := 0.0
var _dip_mps := 0.0
var _view_room := START_DISTANCE_M


func _init(simulation: Node, solid: WalkerBody.DriveObstacles) -> void:
	simulation_node = simulation
	obstacles = solid
	body = WalkerBody.new(simulation, solid)
	add_child(body)


## Stands `who` at `where`, facing `yaw`.
func begin(where: Vector3, yaw: float, who: int) -> void:
	body.stand(where, yaw, who)
	view_yaw = yaw
	view_pitch = START_PITCH
	_look_ease.reset()
	_rest_s = 0.0
	_view_y = body.at.y
	_dip = 0.0
	_dip_mps = 0.0
	_view_room = distance
	visible = true


func end() -> void:
	visible = false


## Turns the view by hand.
func look_by(yaw: float, pitch: float) -> void:
	view_yaw = wrapf(view_yaw + yaw, -PI, PI)
	view_pitch = clampf(view_pitch + pitch, PITCHES.x, PITCHES.y)
	if yaw != 0.0 or pitch != 0.0:
		_rest_s = 0.0


func zoom(notches: float) -> void:
	distance = clampf(distance / pow(1.15, notches), NEAR_M, FAR_M)


## One step: `stick` is x to the right and y ahead as the camera sees it, up to 1 long; `look` the
## same for the view. O(1) ground reads and the obstacles in the squares round the walker.
func advance(delta: float, stick: Vector2, jog: bool, look := Vector2.ZERO) -> void:
	stick = stick.limit_length(1.0)
	lead(delta, Vector2(-sin(view_yaw), -cos(view_yaw)) * stick.y + Vector2(cos(view_yaw), -sin(view_yaw)) * stick.x,
		jog, look)


## One step along `way` on the ground, up to 1 long, whatever the view.
func lead(delta: float, way: Vector2, jog: bool, look := Vector2.ZERO) -> void:
	_turn_view(delta, look)
	obstacles.see_cars(body.at, delta)
	obstacles.follow(Vector2(body.at.x, body.at.z), body.velocity)
	body.advance(delta, way, WalkerBody.JOG_MPS if jog else WalkerBody.WALK_MPS)
	_hold_camera(delta, way)


## The view behind them while they ride, `turned` by their way since the last step and drawn out by `out`.
func carry(delta: float, turned: float, out: float, look := Vector2.ZERO) -> void:
	_turn_view(delta, look)
	if _rest_s > RIDE_REST_S:
		view_yaw = lerp_angle(view_yaw, body.heading, 1.0 - exp(-RIDE_FOLLOW * delta))
	else:
		view_yaw = wrapf(view_yaw + turned, -PI, PI)
	var near := distance
	distance *= out
	_hold_camera(delta, Vector2.ZERO)
	distance = near


## What they ride came down at `mps`: a hard landing dips the view for a moment.
func landed(mps: float) -> void:
	_dip_mps += maxf(mps - DIPS.x, 0.0) * DIPS.y


## The view alone, while something else moves them.
func watch(delta: float, look := Vector2.ZERO) -> void:
	_turn_view(delta, look)
	_hold_camera(delta, Vector2.ZERO)


func _turn_view(delta: float, look: Vector2) -> void:
	var turned := _look_ease.turning(look, LOOK_RATE, delta)
	if turned.length() > 1e-6:
		look_by(-turned.x, turned.y)


# Behind the walker, nearer where a wall, the rock or the ground would come between.
func _hold_camera(delta: float, way: Vector2) -> void:
	var at := body.at
	var camera := get_viewport().get_camera_3d() as CameraNode
	if camera == null:
		return
	_rest_s += delta
	if _rest_s > LOOK_REST_S and way != Vector2.ZERO:
		# Walking towards the camera leaves it be.
		view_yaw = wrapf(view_yaw + sin(angle_difference(view_yaw, body.heading)) * FOLLOW_RATE * delta, -PI, PI)
	_view_y = at.y if delta <= 0.0 else lerpf(_view_y, at.y, 1.0 - exp(-CAMERA_RISE_RATE * delta))
	_dip_mps -= (_dip * DIP_SPRING + _dip_mps * DIP_DAMPING) * minf(delta, 0.03)
	_dip = clampf(_dip + _dip_mps * minf(delta, 0.03), 0.0, DIP_MOST_M)
	var pivot := Vector3(at.x, _view_y + EYE_M - _dip, at.z)
	var pitch := view_pitch
	var back := Vector2(sin(view_yaw), cos(view_yaw))
	var level := distance * cos(pitch)
	var need := -INF
	for share: float in [0.5, 1.0]:
		need = maxf(need, (_ground(_flat(pivot) + back * level * share, pivot.y) + CAMERA_CLEARANCE_M - pivot.y) / share)
	pitch = minf(pitch, -asin(clampf(need / distance, -0.95, 0.95)))
	var away := Vector3(back.x * cos(pitch), -sin(pitch), back.y * cos(pitch))
	var room := distance * obstacles.clear_share(pivot, pivot + away * distance)
	for i in range(1, 9):
		var point := _flat(pivot) + back * cos(pitch) * distance * i / 8.0
		if is_nan(simulation_node.get_surface_below(point, at.y + DriveGround.STEP_UP_M)):
			room = minf(room, distance * (i - 1) / 8.0)
			break
	room = maxf(room - 0.25, CLOSEST_M) if room < distance else distance
	# In at once, so no wall shows its back, and out slowly.
	_view_room = room if room < _view_room or delta <= 0.0 else lerpf(_view_room, room, 1.0 - exp(-4.0 * delta))
	var tilt := StickLook.tilted(view_pitch, pitch)
	camera.fov = VIEW_DEG + StickLook.wider(tilt)
	camera.terrain_clearance_enabled = false
	camera.set_view_state(StickLook.view(pivot, view_yaw, pitch, tilt, _view_room))


# The ground, or the water over it: the view stays above both.
func _ground(point: Vector2, from_y: float) -> float:
	var ground := DriveGround.height(simulation_node, point, from_y)
	var water: float = simulation_node.get_camera_water_surface_at(point)
	return maxf(ground, water + body.lifted) if is_finite(water) else ground


static func _flat(point: Vector3) -> Vector2:
	return Vector2(point.x, point.z)
